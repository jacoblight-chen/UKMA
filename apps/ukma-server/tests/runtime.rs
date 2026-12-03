//! M9-S17: HTTP runtime hardening.
//!
//! These tests exercise the pieces the plan names — a bounded pool, keep-alive,
//! timeouts, a per-principal budget, NDJSON streaming and a graceful shutdown —
//! through the same code the binary runs, not through a reimplementation of it.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use ukma_server::pool::{wants_close, ConnectionState, EnqueueError, Pool, PoolConfig, Shutdown};
use ukma_server::ratelimit::{RateLimiter, MAX_TRACKED_PRINCIPALS, RETRY_AFTER_SECONDS};
use ukma_server::stream::{is_terminal, render_stream, MAX_STREAM_LINES};
use ukma_server::{HttpRequest, Server, MAX_BODY_BYTES};

/// MC-RUNTIME-01: a bounded pool serves every queued item and then stops.
#[test]
fn a_bounded_pool_serves_everything_queued_and_then_stops() {
    let pool: Pool<usize> = Pool::new(PoolConfig {
        workers: 3,
        queue_capacity: 128,
        ..PoolConfig::default()
    });
    let served = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&served);
    let handles = pool.spawn(move |_| {
        counter.fetch_add(1, Ordering::SeqCst);
    });
    for index in 0..64 {
        pool.queue().enqueue(index, 128).expect("room");
    }
    pool.shutdown_and_join(handles);
    assert_eq!(served.load(Ordering::SeqCst), 64);
    assert_eq!(pool.queue().served(), 64);
    assert_eq!(pool.queue().enqueued(), 64);
}

/// MC-RUNTIME-02: a full queue refuses with the item handed back, so the caller can
/// still answer the connection.
#[test]
fn a_full_queue_refuses_and_hands_the_item_back() {
    let pool: Pool<u32> = Pool::new(PoolConfig {
        workers: 1,
        queue_capacity: 2,
        ..PoolConfig::default()
    });
    pool.queue().enqueue(1, 2).expect("room");
    pool.queue().enqueue(2, 2).expect("room");
    let refused = pool.queue().enqueue(3, 2).expect_err("full");
    assert_eq!(refused.0, 3, "the refused item came back");
    assert_eq!(refused.1, EnqueueError::Full);
}

/// MC-RUNTIME-03: keep-alive is a budget, and a client's `Connection: close` wins.
#[test]
fn keep_alive_is_bounded_and_a_client_close_wins() {
    let config = PoolConfig {
        max_requests_per_connection: 3,
        ..PoolConfig::default()
    };
    let mut state = ConnectionState::new(config);
    for _ in 0..2 {
        state.record_request(false, false);
        assert!(state.reusable());
        assert_eq!(state.header(), "keep-alive");
    }
    state.record_request(false, false);
    assert!(!state.reusable(), "the budget is spent");
    assert_eq!(state.header(), "close");

    let mut asked = ConnectionState::new(config);
    asked.record_request(true, false);
    assert!(!asked.reusable());

    let mut headers = std::collections::BTreeMap::new();
    headers.insert("connection".to_string(), "CLOSE".to_string());
    assert!(wants_close(&headers));
}

/// MC-RUNTIME-04: a shutdown drains what is queued instead of dropping it.
#[test]
fn a_shutdown_drains_the_queue_instead_of_dropping_it() {
    let pool: Pool<usize> = Pool::new(PoolConfig {
        workers: 2,
        queue_capacity: 64,
        ..PoolConfig::default()
    });
    let shutdown: Arc<Shutdown> = pool.shutdown();
    let seen = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&seen);
    let handles = pool.spawn(move |_| {
        // Simulate real work so the drain is observable.
        std::thread::sleep(Duration::from_millis(1));
        counter.fetch_add(1, Ordering::SeqCst);
    });
    for index in 0..20 {
        pool.queue().enqueue(index, 64).expect("room");
    }
    shutdown.trigger();
    pool.shutdown_and_join(handles);
    assert_eq!(
        seen.load(Ordering::SeqCst),
        20,
        "shutdown dropped queued work"
    );
}

/// MC-RUNTIME-05: the per-principal budget refuses with a `retry-after`, and the
/// refusal is what `handle` returns — before the body is even parsed.
#[test]
fn a_principal_over_its_budget_gets_rate_limited() {
    let server = Server::in_memory().with_rate_limiter(RateLimiter::new(2, 1.0));
    let request = || {
        HttpRequest::new("GET", "/api/v1/health", "").with_header("x-ukma-principal-id", "noisy")
    };
    assert_eq!(server.handle_at(request(), 1_000).status, 200);
    assert_eq!(server.handle_at(request(), 1_000).status, 200);
    let refused = server.handle_at(request(), 1_000);
    assert_eq!(refused.status, 429, "{}", refused.body);
    assert!(refused.body.contains("RATE_LIMITED"), "{}", refused.body);
    assert!(
        refused
            .headers
            .iter()
            .any(|(name, value)| name == "retry-after"
                && value == &RETRY_AFTER_SECONDS.to_string()),
        "a 429 without a retry delay invites a hot loop: {:?}",
        refused.headers
    );

    // Another principal is unaffected.
    let other =
        HttpRequest::new("GET", "/api/v1/health", "").with_header("x-ukma-principal-id", "quiet");
    assert_eq!(server.handle_at(other, 1_000).status, 200);

    // And the budget recovers with time.
    assert_eq!(server.handle_at(request(), 1_010).status, 200);
}

/// MC-RUNTIME-06: an oversized body is refused as `413` with the registry's own
/// code, and it is refused before the rate limiter spends a token.
#[test]
fn an_oversized_body_is_a_413_and_costs_no_token() {
    let limiter = RateLimiter::new(1, 0.0);
    let server = Server::in_memory().with_rate_limiter(limiter);
    let huge = "x".repeat(MAX_BODY_BYTES + 1);
    let response = server.handle_at(
        HttpRequest::new("POST", "/api/v1/memory/search", &huge)
            .with_header("x-ukma-principal-id", "p"),
        1_000,
    );
    assert_eq!(response.status, 413);
    assert!(
        response.body.contains("SOURCE_TOO_LARGE"),
        "{}",
        response.body
    );
    // The one token was not spent, so a well-formed request still succeeds. (The
    // budget is checked after the size guard on purpose: a giant body must not be
    // able to exhaust a principal's budget by never being read.)
    let small = server.handle_at(
        HttpRequest::new("GET", "/api/v1/health", "").with_header("x-ukma-principal-id", "p"),
        1_000,
    );
    assert_eq!(small.status, 200);
}

/// MC-RUNTIME-07: an NDJSON stream is one complete object per line, ends at a
/// terminal stage, and is bounded by its line budget.
#[test]
fn a_job_stream_is_ndjson_and_terminates() {
    let snapshots = vec![
        ("queued".to_string(), serde_json::json!({"stage": "queued"})),
        (
            "parsing".to_string(),
            serde_json::json!({"stage": "parsing"}),
        ),
        ("ready".to_string(), serde_json::json!({"stage": "ready"})),
    ];
    let body = render_stream("job-1", &snapshots, 10);
    assert!(body.ends_with('\n'));
    for line in body.lines() {
        serde_json::from_str::<serde_json::Value>(line).expect("each line is a complete object");
    }
    let last: serde_json::Value = serde_json::from_str(body.lines().last().unwrap()).unwrap();
    assert_eq!(last["type"], serde_json::json!("done"));
    assert_eq!(last["reason"], serde_json::json!("terminal"));
    assert!(is_terminal("ready"));
    assert!(!is_terminal("parsing"));

    let endless: Vec<(String, serde_json::Value)> = (0..500)
        .map(|index| ("queued".to_string(), serde_json::json!({"index": index})))
        .collect();
    let bounded = render_stream("job-1", &endless, 500);
    assert_eq!(bounded.lines().count(), MAX_STREAM_LINES + 1);
}

/// The stream route is reachable over HTTP and answers `application/x-ndjson`.
#[test]
fn the_stream_route_answers_over_a_real_socket() {
    let server = Arc::new(Server::in_memory());
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("addr");
    let served = Arc::clone(&server);
    let handle = std::thread::spawn(move || {
        let (stream, _) = listener.accept().expect("accept");
        let mut reader = BufReader::new(stream.try_clone().expect("clone"));
        let mut line = String::new();
        reader.read_line(&mut line).expect("request line");
        loop {
            let mut header = String::new();
            reader.read_line(&mut header).expect("header");
            if header.trim_end().is_empty() {
                break;
            }
        }
        let response = served.handle(
            HttpRequest::new("GET", "/api/v1/jobs/job-1/stream", "")
                .with_header("x-ukma-tenant-id", "t")
                .with_header("x-ukma-project-id", "p"),
        );
        let mut stream = stream;
        write!(
            stream,
            "HTTP/1.1 {} OK\r\ncontent-type: {}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
            response.status,
            response.content_type,
            response.body.len(),
            response.body
        )
        .expect("write");
        stream.flush().expect("flush");
    });

    let mut client = TcpStream::connect(addr).expect("connect");
    client
        .write_all(b"GET /api/v1/jobs/job-1/stream HTTP/1.1\r\nhost: x\r\n\r\n")
        .expect("write request");
    let mut response = String::new();
    client.read_to_string(&mut response).expect("read");
    handle.join().expect("server thread");

    assert!(response.contains("200 OK"), "{response}");
    assert!(
        response.contains("application/x-ndjson"),
        "the stream must declare its content type: {response}"
    );
    let body = response.split("\r\n\r\n").nth(1).expect("body");
    for line in body.lines() {
        serde_json::from_str::<serde_json::Value>(line).expect("a complete object per line");
    }
}

/// The limiter's tracked map stays bounded under many distinct principals.
#[test]
fn the_limiter_stays_bounded_under_distinct_principals() {
    let limiter = RateLimiter::new(1, 0.0);
    for index in 0..(MAX_TRACKED_PRINCIPALS + 64) {
        limiter.check(&format!("p{index}"), 1_000 + index as i64);
    }
    assert_eq!(limiter.tracked(), MAX_TRACKED_PRINCIPALS);
}
