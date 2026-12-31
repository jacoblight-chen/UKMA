//! ukma-server — UKMA HTTP entry point (§31.2).
//!
//! Modes:
//! - `ukma-server` / `ukma-server serve [--addr 127.0.0.1:8080]` — serve the API
//! - `ukma-server --manifest` — print `tool-manifest.json`
//! - `ukma-server --health` — print the health payload
//! - `ukma-server --operations` — print the exposed operation ids
//!
//! The runtime is Rust with no async runtime dependency: a fixed pool of worker
//! threads over a bounded connection queue, keep-alive between requests, a read
//! timeout per request, and a graceful shutdown that answers the request in flight
//! before the process exits (M9-S17).

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ukma_server::pool::{ConnectionState, Pool, PoolConfig};
use ukma_server::ratelimit::RateLimiter;
use ukma_server::{HttpRequest, HttpResponse, Server};

const DEFAULT_ADDR: &str = "127.0.0.1:8080";

/// How long one request may take to arrive before the connection is dropped.
///
/// A socket that is open and silent is the cheapest way to exhaust a bounded
/// pool, so the read timeout is the limit on how long that is worth.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

fn main() {
    // The factory storage default: with no `UKMA_PROFILE` stated, the server
    // runs the durable `sqlite` profile at `<cwd>/.ukma/ukma.sqlite` (or the
    // operator's `UKMA_DB_PATH`). `UKMA_PROFILE=memory` remains the explicit
    // opt-out; the boot below then binds the durable service explicitly.
    ukma_composition::apply_factory_storage_default();

    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut mode = "serve".to_string();
    let mut addr = DEFAULT_ADDR.to_string();
    let mut cwd: Option<String> = None;
    let mut worker = false;
    let mut pool = PoolConfig::default();
    let mut rate_limit: Option<u32> = None;
    let mut tls_cert: Option<String> = None;
    let mut tls_key: Option<String> = None;
    #[cfg(feature = "federation-bridge")]
    let mut federation_bridge = false;
    // `--watch`: poll the indexed tree and hot-swap re-indexes into the live
    // gateway (the platform "auto-follow" entry; the same loop the CLI's
    // `--mcp --watch` runs, applied to the HTTP server).
    let mut watch = false;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--manifest" => mode = "manifest".into(),
            "--health" => mode = "health".into(),
            "--operations" => mode = "operations".into(),
            "serve" => mode = "serve".into(),
            #[cfg(feature = "federation-bridge")]
            "--federation-bridge" => federation_bridge = true,
            "--addr" => {
                index += 1;
                addr = required(&args, index, "--addr");
            }
            "--index-cwd" => {
                index += 1;
                cwd = Some(required(&args, index, "--index-cwd"));
            }
            "--watch" => watch = true,
            "--worker" => worker = true,
            "--http-workers" => {
                index += 1;
                pool.workers = positive(&args, index, "--http-workers");
            }
            "--queue-capacity" => {
                index += 1;
                pool.queue_capacity = positive(&args, index, "--queue-capacity");
            }
            "--max-requests-per-connection" => {
                index += 1;
                pool.max_requests_per_connection =
                    positive(&args, index, "--max-requests-per-connection") as u32;
            }
            "--idle-timeout" => {
                index += 1;
                pool.idle_timeout =
                    Duration::from_secs(positive(&args, index, "--idle-timeout") as u64);
            }
            "--rate-limit" => {
                index += 1;
                rate_limit = Some(positive(&args, index, "--rate-limit") as u32);
            }
            "--tls-cert" => {
                index += 1;
                tls_cert = Some(required(&args, index, "--tls-cert"));
            }
            "--tls-key" => {
                index += 1;
                tls_key = Some(required(&args, index, "--tls-key"));
            }
            "--help" | "-h" => mode = "help".into(),
            unknown => {
                eprintln!("ukma-server: unknown argument `{unknown}`; try --help");
                std::process::exit(2);
            }
        }
        index += 1;
    }

    let mut server = match cwd {
        Some(path) if watch => {
            // The auto-follow path: a hot-swappable gateway whose index the
            // watch loop keeps current. The boot wiring is the same as the
            // non-watch indexed gateway plus the swap handle — and the same
            // durable add-ons (shared event outbox, live-document
            // persistence) the non-indexed path binds, so `--index-cwd`
            // serves the same durable domains instead of a process-scoped
            // copy. The swap refreshes the code domain only; the add-ons are
            // boot-time state, as documented on `compose_indexed_hot`.
            let root = std::path::Path::new(&path);
            let (outbox, persistence) = durable_addons();
            match ukma_mcp::compose_indexed_hot(
                &[root],
                &Default::default(),
                outbox
                    .as_ref()
                    .map(|o| (std::sync::Arc::clone(&o.port), o.scope.clone())),
                persistence.as_ref().map(std::sync::Arc::clone),
            ) {
                Ok((handle, services)) => {
                    eprintln!("ukma-server: watching {} (hot-swap on change)", path);
                    restore_durable_documents(&services, &persistence);
                    let handle = std::sync::Arc::new(handle);
                    let watcher = std::sync::Arc::clone(&handle);
                    ukma_mcp::spawn_watch_loop(watcher);
                    match ukma_mcp::build(&services) {
                        Ok(gateway) => with_dav(Server::new(gateway), services.memory),
                        Err(error) => {
                            eprintln!("ukma-server: {error}");
                            std::process::exit(2);
                        }
                    }
                }
                Err(error) => {
                    eprintln!("ukma-server: {error}");
                    std::process::exit(2);
                }
            }
        }
        Some(path) => {
            let (outbox, persistence) = durable_addons();
            match ukma_mcp::compose_indexed_policy(
                std::slice::from_ref(&std::path::Path::new(&path)),
                &Default::default(),
                Default::default(),
                outbox
                    .as_ref()
                    .map(|o| (std::sync::Arc::clone(&o.port), o.scope.clone())),
                persistence.as_ref().map(std::sync::Arc::clone),
            ) {
                Ok((index, services)) => {
                    // Diagnostics go to stderr so they never mix into the HTTP
                    // response stream.
                    eprintln!(
                        "ukma-server: indexed {} files at revision {}",
                        index.files, index.commit_sha
                    );
                    restore_durable_documents(&services, &persistence);
                    match ukma_mcp::build(&services) {
                        Ok(gateway) => with_dav(Server::new(gateway), services.memory),
                        Err(error) => {
                            eprintln!("ukma-server: {error}");
                            std::process::exit(2);
                        }
                    }
                }
                Err(error) => {
                    eprintln!("ukma-server: {error}");
                    std::process::exit(2);
                }
            }
        }
        None => {
            // The factory default (and any stated durable profile) binds the
            // gateway to the composition-root service: `apply_factory_storage_default`
            // above resolves an unstated environment to `sqlite` at
            // `<cwd>/.ukma/ukma.sqlite`. Without this, the in-memory gateway
            // ignores the profile entirely — its memory service never carries
            // the configured encryption, so every gateway secret write refuses
            // even with `UKMA_ENCRYPTION_KEY` set (the K5 browser-test
            // finding). A profile build failure is fatal: a deployment must
            // not silently serve from an in-memory domain.
            match ukma_composition::shared_memory_from_env() {
                Ok(Some(memory)) => {
                    // The same boot wiring `Server::in_memory()` builds, with
                    // the memory service replaced by the durable one (the
                    // gateway then flushes it after every mutating operation).
                    let mut services = ukma_mcp::Services::in_memory()
                        .with_media_from_env()
                        .with_db_drivers_from_env()
                        .with_db_connections_from_config()
                        .with_packs_from_env()
                        .with_llm_from_env()
                        .with_memory(std::sync::Arc::clone(&memory));
                    // ADR-066 / ADR-084: the same durable outbox the memory
                    // service records to also carries the traceability link
                    // events and the `document.watch.*` events, so the worker
                    // drain projects them too. An outbox that cannot be
                    // resolved leaves the two domains in their honest
                    // in-memory posture (mutations succeed, events are not
                    // recorded) — reported, never fatal.
                    match ukma_composition::shared_event_outbox_from_env() {
                        Ok(Some(outbox)) => {
                            services = services.with_event_outbox(outbox.port, outbox.scope);
                        }
                        Ok(None) => {}
                        Err(error) => {
                            eprintln!("ukma-server: event outbox unavailable: {error}");
                        }
                    }
                    // Live-document durability (the sqlite profile): the
                    // gateway flushes committed document mutations through the
                    // store, and the boot replays the default scope, so an
                    // agent's ingest outlives a restart. Document persistence
                    // is a durability add-on: a store that cannot be opened
                    // leaves the boot running with the process-scoped index
                    // (the memory binding above still stands), and the reason
                    // is logged rather than fatal.
                    match ukma_composition::shared_document_persistence_from_env() {
                        Ok(Some(persistence)) => {
                            services = services.with_document_persistence(persistence);
                            match services.document.restore_scope("default", "default") {
                                Ok(report) if report.restored > 0 => eprintln!(
                                    "ukma-server: restored {} document(s) from the live store ({} tombstone(s) honoured)",
                                    report.restored, report.tombstoned
                                ),
                                Ok(_) => {}
                                Err(error) => {
                                    eprintln!("ukma-server: document restore skipped: {error}");
                                }
                            }
                        }
                        Ok(None) => {}
                        Err(error) => {
                            eprintln!("ukma-server: document persistence unavailable: {error}");
                        }
                    }
                    match ukma_mcp::build(&services) {
                        Ok(gateway) => {
                            eprintln!("ukma-server: memory bound to the durable profile");
                            with_dav(Server::new(gateway), std::sync::Arc::clone(&memory))
                        }
                        Err(error) => {
                            eprintln!("ukma-server: {error}");
                            std::process::exit(2);
                        }
                    }
                }
                Ok(None) => {
                    // The explicit opt-out (`UKMA_PROFILE=memory`): a fresh
                    // in-process memory service, bound by hand so the WebDAV
                    // mount gets the same handle the gateway serves.
                    let memory = std::sync::Arc::new(memory_domain::MemoryService::new());
                    let services =
                        ukma_mcp::Services::in_memory().with_memory(std::sync::Arc::clone(&memory));
                    let server = Server::new(
                        ukma_mcp::build(&services)
                            .expect("the default handler set registers cleanly"),
                    );
                    with_dav(server, memory)
                }
                Err(error) => {
                    eprintln!("ukma-server: durable memory unavailable: {error}");
                    std::process::exit(2);
                }
            }
        }
    };
    server = server.with_pool_config(pool);
    if let Some(capacity) = rate_limit {
        // One refill per second: a burst, then a steady trickle. A deployment
        // behind a proxy that already limits passes nothing here.
        server = server.with_rate_limiter(RateLimiter::new(capacity, 1.0));
    }
    // The C-b federation bridge surface (D6): configured by the CLI flag or
    // the `UKMA_FEDERATION_BRIDGE=1` environment variable. Outbound direction
    // (peer URL / timeout) reads `UKMA_FEDERATION_PEER_URL` /
    // `UKMA_FEDERATION_TIMEOUT_MS`; an unparseable timeout falls back to the
    // bounded default rather than refusing to start (the flag/config decides
    // *whether* the surface exists, the timeout only bounds its calls).
    #[cfg(feature = "federation-bridge")]
    {
        let enabled =
            federation_bridge || std::env::var("UKMA_FEDERATION_BRIDGE").is_ok_and(|v| v == "1");
        if enabled {
            let peer_url = std::env::var("UKMA_FEDERATION_PEER_URL").ok();
            let timeout_ms = std::env::var("UKMA_FEDERATION_TIMEOUT_MS")
                .ok()
                .and_then(|v| v.parse::<u64>().ok())
                .filter(|v| *v > 0)
                .unwrap_or(code_intelligence::federation_bridge::DEFAULT_TIMEOUT_MS);
            eprintln!(
                "ukma-server: federation bridge surface configured (peer_url: {})",
                peer_url.as_deref().unwrap_or("not set (inbound only)")
            );
            server =
                server.with_federation_bridge(ukma_server::federation::FederationBridgeConfig {
                    peer_url,
                    timeout_ms,
                });
        }
    }

    match mode.as_str() {
        "manifest" => println!("{}", server.manifest()),
        "health" => println!("{}", ukma_mcp::rest::health_json()),
        "operations" => {
            for operation in ukma_server::exposed_operations() {
                println!("{operation}");
            }
        }
        "help" => usage(),
        _ => {
            if worker {
                start_worker();
            }
            serve(
                Arc::new(server),
                &addr,
                tls_cert.as_deref(),
                tls_key.as_deref(),
            )
        }
    }
}

fn required(args: &[String], index: usize, flag: &str) -> String {
    match args.get(index) {
        Some(value) => value.clone(),
        None => {
            eprintln!("ukma-server: {flag} needs a value");
            std::process::exit(2);
        }
    }
}

/// Mount the WebDAV surface (Phase 10, ADR-083) on the served server.
///
/// The binary attaches the surface whenever it is compiled with
/// `--features webdav`, bound to the very memory service the gateway was
/// built with, in read-write mode. Without the feature the call is the
/// identity: every boot branch keeps one code path and the `/dav` route
/// answers its honest 404 ("the surface is not configured").
#[cfg(feature = "webdav")]
fn with_dav(server: Server, memory: Arc<memory_domain::MemoryService>) -> Server {
    eprintln!("ukma-server: WebDAV surface mounted at /dav (read-write)");
    server.with_webdav(memory, false)
}

#[cfg(not(feature = "webdav"))]
fn with_dav(server: Server, _memory: Arc<memory_domain::MemoryService>) -> Server {
    server
}

/// Resolve the durable add-ons every serve path shares: the shared event
/// outbox (ADR-066 / ADR-084) and the live-document persistence. Both are
/// durability add-ons: a resolution failure is reported on stderr and the
/// path continues in its honest in-memory posture (mutations succeed, events
/// are not recorded, documents stay process-scoped) — never fatal.
fn durable_addons() -> (
    Option<ukma_composition::SharedEventOutbox>,
    Option<Arc<dyn document_intelligence::service::DocumentPersistencePort>>,
) {
    let outbox = match ukma_composition::shared_event_outbox_from_env() {
        Ok(resolved) => resolved,
        Err(error) => {
            eprintln!("ukma-server: event outbox unavailable: {error}");
            None
        }
    };
    let persistence = match ukma_composition::shared_document_persistence_from_env() {
        Ok(resolved) => resolved,
        Err(error) => {
            eprintln!("ukma-server: document persistence unavailable: {error}");
            None
        }
    };
    (outbox, persistence)
}

/// Replay the default document scope at boot when the live-document
/// persistence is attached, so an agent's ingest outlives a restart. A store
/// that cannot be replayed leaves the boot running; the reason is logged,
/// never fatal.
fn restore_durable_documents(
    services: &ukma_mcp::Services,
    persistence: &Option<Arc<dyn document_intelligence::service::DocumentPersistencePort>>,
) {
    if persistence.is_none() {
        return;
    }
    match services.document.restore_scope("default", "default") {
        Ok(report) if report.restored > 0 => eprintln!(
            "ukma-server: restored {} document(s) from the live store ({} tombstone(s) honoured)",
            report.restored, report.tombstoned
        ),
        Ok(_) => {}
        Err(error) => {
            eprintln!("ukma-server: document restore skipped: {error}");
        }
    }
}

fn positive(args: &[String], index: usize, flag: &str) -> usize {
    let value = required(args, index, flag);
    match value.parse::<usize>() {
        Ok(parsed) if parsed > 0 => parsed,
        _ => {
            eprintln!("ukma-server: {flag} `{value}` is not a positive number");
            std::process::exit(2);
        }
    }
}

/// Start the maintenance worker next to the HTTP listener.
///
/// The server is an always-on process, so it is the natural host for the queue:
/// the worker thread drains the durable queue of the configured profile. A
/// misconfigured profile is reported and the listener keeps serving — the API does
/// not depend on the worker.
fn start_worker() {
    let spawned = std::thread::Builder::new()
        .name("ukma-worker".to_string())
        .spawn(|| {
            let config = match ukma_composition::profile_from_env() {
                Ok(Some(config)) => config,
                Ok(None) => {
                    eprintln!(
                        "ukma-server: --worker needs a durable profile; set UKMA_PROFILE=sqlite and UKMA_DB_PATH"
                    );
                    return;
                }
                Err(error) => {
                    eprintln!("ukma-server: worker profile: {error}");
                    return;
                }
            };
            let composed = match ukma_composition::build(&config) {
                Ok(composed) => composed,
                Err(error) => {
                    eprintln!("ukma-server: worker storage: {error}");
                    return;
                }
            };
            let service = match ukma_composition::memory_service_on(&composed, &config) {
                Ok(service) => std::sync::Arc::new(service),
                Err(error) => {
                    eprintln!("ukma-server: worker domain: {error}");
                    return;
                }
            };
            let store = ukma_worker::JobStore::new(
                ukma_composition::scope_of(&config),
                std::sync::Arc::clone(composed.router.metadata()),
            );
            let owner = format!("ukma-server-{}", std::process::id());
            let worker = ukma_worker::Worker::new(
                owner.clone(),
                store,
                ukma_worker::Maintenance::new(service),
                Box::new(|| {
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|elapsed| elapsed.as_secs() as i64)
                        .unwrap_or(0)
                }),
            );
            if let Err(error) = worker.recover() {
                eprintln!("ukma-server: worker recover: {error}");
                return;
            }
            // ADR-066: the outbox drain projects the domain events the service
            // records, acking them for at-least-once delivery.
            let drain = ukma_worker::OutboxDrain::new(
                ukma_composition::scope_of(&config),
                "memory-audit",
                std::sync::Arc::clone(composed.router.outbox()),
            );
            // ADR-066 / ADR-084: the second consumer covers the domain events
            // the traceability and document domains record on the same queue
            // (`trace.link.*`, `document.watch.*`). Each consumer keeps its own
            // delivery cursor and dedup, so a dead-letter here never hides an
            // event from the memory-audit projection and vice versa. Its
            // projector is the event-integrity gate: an event without a type,
            // version, or aggregate reference is dead-lettered by name.
            let domain_drain = ukma_worker::OutboxDrain::new(
                ukma_composition::scope_of(&config),
                "domain-events",
                std::sync::Arc::clone(composed.router.outbox()),
            );
            eprintln!("ukma-server: worker {owner} running");
            loop {
                match worker.run_once() {
                    Ok(report) => {
                        if report.completed > 0 || !report.failures.is_empty() {
                            eprintln!(
                                "ukma-server: worker pass: {} completed, {} retried, {} dead-lettered, {} failed",
                                report.completed,
                                report.retried,
                                report.dead_lettered,
                                report.failures.len()
                            );
                        }
                    }
                    Err(error) => eprintln!("ukma-server: worker pass: {error}"),
                }
                match drain.run_once(&|event| {
                    if event.event_type.is_empty() {
                        Err(ukma_worker::MemoryError::InvalidArgument {
                            field: "event_type".to_string(),
                            reason: "empty event type".to_string(),
                        })
                    } else {
                        Ok(())
                    }
                }) {
                    Ok(events) if events.delivered > 0 => {
                        eprintln!(
                            "ukma-server: drained {} events ({} dead-lettered)",
                            events.delivered, events.dead_lettered
                        );
                    }
                    Err(error) => eprintln!("ukma-server: drain: {error}"),
                    _ => {}
                }
                match domain_drain.run_once(&|event| {
                    if event.event_id.is_empty() {
                        return Err(ukma_worker::MemoryError::InvalidArgument {
                            field: "event_id".to_string(),
                            reason: "empty event id".to_string(),
                        });
                    }
                    if event.event_type.is_empty() {
                        return Err(ukma_worker::MemoryError::InvalidArgument {
                            field: "event_type".to_string(),
                            reason: "empty event type".to_string(),
                        });
                    }
                    if event.aggregate_ref.is_empty() {
                        return Err(ukma_worker::MemoryError::InvalidArgument {
                            field: "aggregate_ref".to_string(),
                            reason: "empty aggregate reference".to_string(),
                        });
                    }
                    if event.event_version < 1 {
                        return Err(ukma_worker::MemoryError::InvalidArgument {
                            field: "event_version".to_string(),
                            reason: "event version must be at least 1".to_string(),
                        });
                    }
                    Ok(())
                }) {
                    Ok(events) if events.delivered > 0 || events.dead_lettered > 0 => {
                        eprintln!(
                            "ukma-server: domain-events drain: {} projected ({} dead-lettered)",
                            events.delivered, events.dead_lettered
                        );
                    }
                    Err(error) => eprintln!("ukma-server: domain-events drain: {error}"),
                    _ => {}
                }
                std::thread::sleep(std::time::Duration::from_secs(30));
            }
        });
    if let Err(error) = spawned {
        eprintln!("ukma-server: cannot start the worker thread: {error}");
    }
}

fn usage() {
    println!("ukma-server — UKMA HTTP surface (spec 1.2.3)");
    println!();
    println!("  ukma-server [serve] [--addr 127.0.0.1:8080]  serve the API");
    println!("  ukma-server [serve] --index-cwd <path>       index the working directory");
    println!("  ukma-server [serve] --index-cwd <path> --watch");
    println!("                                  hot-swap re-indexes into the live gateway");
    println!("  ukma-server [serve] --worker                 also drain the maintenance queue");
    println!("  ukma-server --manifest                       print tool-manifest.json");
    println!("  ukma-server --health                         print the health payload");
    println!("  ukma-server --operations                     print operation ids");
    println!();
    println!("runtime:");
    println!("  --http-workers <n>                    worker threads (default 8)");
    println!("  --queue-capacity <n>                  connections that may wait (default 256)");
    println!("  --max-requests-per-connection <n>     keep-alive budget (default 32)");
    println!("  --idle-timeout <seconds>              keep-alive idle limit (default 15)");
    println!("  --rate-limit <burst>                  per-principal burst budget; 1/s refill");
    println!("  --tls-cert <pem> --tls-key <pem>      terminate TLS (needs the `tls` feature)");
    #[cfg(feature = "federation-bridge")]
    {
        println!("  --federation-bridge                  serve POST /federation/bridge (C-b, D6);");
        println!("                                       env: UKMA_FEDERATION_BRIDGE=1,");
        println!("                                       UKMA_FEDERATION_PEER_URL, UKMA_FEDERATION_TIMEOUT_MS");
    }
}

fn serve(server: Arc<Server>, addr: &str, cert: Option<&str>, key: Option<&str>) {
    let listener = match TcpListener::bind(addr) {
        Ok(listener) => listener,
        Err(error) => {
            eprintln!("ukma-server: cannot bind {addr}: {error}");
            std::process::exit(1);
        }
    };
    if let Ok(local) = listener.local_addr() {
        println!("ukma-server listening on http://{local}");
    }

    // TLS configuration is resolved once, before the first connection: a
    // misconfigured certificate is a startup error, not a per-request one.
    let tls: Option<Arc<Tls>> = match (cert, key) {
        (Some(cert), Some(key)) => Some(Arc::new(load_tls(cert, key))),
        _ => None,
    };

    let pool: Pool<TcpStream> = Pool::new(server.pool_config());
    let config = pool.config();
    eprintln!(
        "ukma-server: {} workers, queue {}, keep-alive {} requests, idle {:?}",
        config.workers,
        config.queue_capacity,
        config.max_requests_per_connection,
        config.idle_timeout
    );

    // The workers are the concurrency: the accept loop never serves a request
    // itself, so a slow connection delays at most the workers it occupies.
    let handles = {
        let server = Arc::clone(&server);
        let tls = tls.clone();
        pool.spawn(move |stream| {
            if let Err(error) = serve_connection(&server, stream, tls.as_deref()) {
                eprintln!("ukma-server: connection error: {error}");
            }
        })
    };

    let queue = pool.queue();
    let shutdown = pool.shutdown();
    let refused = AtomicUsize::new(0);
    for stream in listener.incoming() {
        if shutdown.requested() {
            break;
        }
        match stream {
            Ok(stream) => {
                // A read timeout per request: a socket that is open and silent is
                // the cheapest way to hold a worker, so it is bounded.
                let _ = stream.set_read_timeout(Some(config.idle_timeout));
                let _ = stream.set_write_timeout(Some(REQUEST_TIMEOUT));
                if let Err((stream, ukma_server::pool::EnqueueError::Full)) =
                    queue.enqueue(stream, config.queue_capacity)
                {
                    refused.fetch_add(1, Ordering::SeqCst);
                    let _ = refuse(stream);
                }
            }
            Err(error) => eprintln!("ukma-server: accept error: {error}"),
        }
    }
    pool.shutdown_and_join(handles);
    eprintln!(
        "ukma-server: shut down after {} connections served and {} refusals",
        queue.served(),
        refused.load(Ordering::SeqCst)
    );
}

/// Answer a connection we cannot serve, so the client learns immediately.
fn refuse(stream: TcpStream) -> std::io::Result<()> {
    let body =
        "{\"error\":{\"code\":\"STORAGE_UNAVAILABLE\",\"safe_message\":\"server is at capacity\"}}";
    let response = HttpResponse {
        status: 503,
        content_type: "application/json",
        body: body.to_string(),
        headers: Vec::new(),
    };
    let mut stream = stream;
    write_response(&mut stream, &response, "close")
}

/// A TLS configuration, or a startup failure.
#[derive(Clone)]
enum Tls {
    /// rustls server configuration.
    #[cfg(feature = "tls")]
    Rustls(Arc<rustls::ServerConfig>),
    /// The feature is off, so TLS cannot be configured.
    #[allow(dead_code)]
    Unsupported,
}

#[cfg(feature = "tls")]
fn load_tls(cert: &str, key: &str) -> Tls {
    match ukma_server::tls::config_from_pem(std::path::Path::new(cert), std::path::Path::new(key)) {
        Ok(config) => Tls::Rustls(config),
        Err(error) => {
            eprintln!("ukma-server: {error}");
            std::process::exit(2);
        }
    }
}

#[cfg(not(feature = "tls"))]
fn load_tls(_cert: &str, _key: &str) -> Tls {
    eprintln!("ukma-server: --tls-cert/--tls-key need a build with the `tls` feature");
    std::process::exit(2);
}

fn serve_connection(server: &Server, stream: TcpStream, tls: Option<&Tls>) -> std::io::Result<()> {
    #[cfg(feature = "tls")]
    if let Some(Tls::Rustls(config)) = tls {
        let connection = rustls::ServerConnection::new(Arc::clone(config))
            .map_err(|error| std::io::Error::other(error.to_string()))?;
        let mut stream = rustls::StreamOwned::new(connection, stream);
        return serve_on(server, &mut stream);
    }
    #[cfg(not(feature = "tls"))]
    let _ = tls;

    let mut stream = stream;
    serve_on(server, &mut stream)
}

/// Serve requests on one connection, honouring keep-alive.
fn serve_on<R>(server: &Server, stream: &mut R) -> std::io::Result<()>
where
    R: Read + Write,
{
    static NEXT_CONNECTION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let connection_id = format!(
        "conn-{}",
        NEXT_CONNECTION.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    );
    let mut state = ConnectionState::new(server.pool_config());
    let started = Instant::now();
    // RM-D2: ONE reader for the whole connection. A fresh `BufReader` per
    // request read ahead into the next request's bytes and then dropped them,
    // so a keep-alive connection desynchronised after the first request.
    let mut reader = BufReader::new(stream);
    while state.reusable() {
        let (method, path, headers, body) = match read_request(&mut reader)? {
            ReadOutcome::Request(request) => request,
            ReadOutcome::Closed => return Ok(()),
            ReadOutcome::Refused(response) => {
                write_response(reader.get_mut(), &response, "close")?;
                return Ok(());
            }
        };
        let wants_close = ukma_server::pool::wants_close(&headers);
        let mut request = HttpRequest::new(&method, &path, &body);
        request.headers = headers;
        request.connection_id = connection_id.clone();
        let response = server.handle(request);
        write_response(reader.get_mut(), &response, state.header())?;
        state.record_request(wants_close, false);
        if started.elapsed() > REQUEST_TIMEOUT * 64 {
            // A connection that has been open for hours is not wrong, but bounding
            // it keeps a proxy's sticky socket from pinning a slot forever.
            break;
        }
    }
    Ok(())
}

/// A request as read off the wire: method, path, headers, body.
type WireRequest = (String, String, BTreeMap<String, String>, String);

/// What reading one request off the connection produced.
enum ReadOutcome {
    /// One parsed request.
    Request(WireRequest),
    /// The peer closed the connection.
    Closed,
    /// The request is refused before its body is read (413/400/501): the
    /// response to write, then the connection closes.
    Refused(HttpResponse),
}

/// The JSON error body the server answers with (the same shape `handle` uses).
fn error_response(status: u16, code: &str, message: &str) -> HttpResponse {
    HttpResponse {
        status,
        content_type: "application/json",
        body: serde_json::json!({ "error": { "code": code, "safe_message": message } }).to_string(),
        headers: Vec::new(),
    }
}

/// Read one request, or report that the peer closed / the request is refused.
///
/// RM-D2: the reader is shared across the connection (it is never re-created
/// here), the declared body length is checked against [`ukma_server::MAX_BODY_BYTES`]
/// BEFORE anything is allocated, and a `Transfer-Encoding` body is refused
/// with 501 instead of being read as chunk headers.
fn read_request<R>(reader: &mut R) -> std::io::Result<ReadOutcome>
where
    R: BufRead,
{
    let mut request_line = String::new();
    if reader.read_line(&mut request_line)? == 0 {
        return Ok(ReadOutcome::Closed);
    }
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or_default().to_string();
    let path = parts.next().unwrap_or_default().to_string();
    if method.is_empty() || path.is_empty() {
        return Ok(ReadOutcome::Refused(error_response(
            400,
            "INVALID_SCHEMA",
            "malformed request line",
        )));
    }

    let mut headers = BTreeMap::new();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 {
            break;
        }
        let trimmed = line.trim_end();
        if trimmed.is_empty() {
            break;
        }
        if let Some((name, value)) = trimmed.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_string());
        }
    }
    if let Some(encoding) = headers.get("transfer-encoding") {
        if !encoding.eq_ignore_ascii_case("identity") {
            return Ok(ReadOutcome::Refused(error_response(
                501,
                "UNSUPPORTED_MEDIA_TYPE",
                "Transfer-Encoding is not supported; send a Content-Length body",
            )));
        }
    }
    let length: usize = match headers.get("content-length") {
        None => 0,
        Some(value) => match value.parse::<usize>() {
            Ok(length) => length,
            Err(_) => {
                return Ok(ReadOutcome::Refused(error_response(
                    400,
                    "INVALID_SCHEMA",
                    "content-length is not a number",
                )))
            }
        },
    };
    // Refuse an oversized body BEFORE allocating its buffer: a huge declared
    // length is otherwise a straight-line allocation of attacker-chosen size.
    if length > ukma_server::MAX_BODY_BYTES {
        return Ok(ReadOutcome::Refused(error_response(
            413,
            "SOURCE_TOO_LARGE",
            "request body is too large",
        )));
    }
    let mut body = vec![0u8; length];
    if length > 0 {
        reader.read_exact(&mut body)?;
    }
    Ok(ReadOutcome::Request((
        method,
        path,
        headers,
        String::from_utf8_lossy(&body).to_string(),
    )))
}

fn write_response<R>(
    stream: &mut R,
    response: &HttpResponse,
    connection: &str,
) -> std::io::Result<()>
where
    R: Write,
{
    let mut head = format!(
        "HTTP/1.1 {} {}\r\ncontent-type: {}\r\ncontent-length: {}\r\nconnection: {connection}\r\n",
        response.status,
        reason(response.status),
        response.content_type,
        response.body.len()
    );
    for (name, value) in &response.headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes())?;
    stream.write_all(response.body.as_bytes())?;
    stream.flush()
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        410 => "Gone",
        413 => "Payload Too Large",
        422 => "Unprocessable Content",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        501 => "Not Implemented",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        _ => "Unknown",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    /// RM-D2 positive: one reader serves the whole connection — two requests
    /// arriving in one buffer are both read (the old per-request `BufReader`
    /// swallowed the second one in its read-ahead).
    #[test]
    fn a_keep_alive_connection_reads_two_requests_from_one_buffer() {
        let wire = concat!(
            "POST /api/v1/memory/search HTTP/1.1\r\nhost: t\r\ncontent-length: 2\r\n\r\n{}",
            "POST /api/v1/memory/search HTTP/1.1\r\nhost: t\r\ncontent-length: 2\r\n\r\n{}"
        );
        let mut reader = BufReader::new(Cursor::new(wire.as_bytes().to_vec()));
        match read_request(&mut reader).expect("first request") {
            ReadOutcome::Request((method, path, _, body)) => {
                assert_eq!(method, "POST");
                assert_eq!(path, "/api/v1/memory/search");
                assert_eq!(body, "{}");
            }
            _ => panic!("the first request must be read"),
        }
        match read_request(&mut reader).expect("second request") {
            ReadOutcome::Request((method, path, headers, body)) => {
                assert_eq!(method, "POST");
                assert_eq!(path, "/api/v1/memory/search");
                assert_eq!(headers.get("content-length").map(String::as_str), Some("2"));
                assert_eq!(body, "{}");
            }
            _ => panic!("the second request on the connection must be read, not lost"),
        }
    }

    /// RM-D2 negative: an oversized `Content-Length` is refused with 413 and
    /// no body buffer is allocated for it.
    #[test]
    fn an_oversized_content_length_is_refused_with_413() {
        let wire = format!(
            "POST /api/v1/memory/search HTTP/1.1\r\nhost: t\r\ncontent-length: {}\r\n\r\n",
            ukma_server::MAX_BODY_BYTES + 1
        );
        let mut reader = BufReader::new(Cursor::new(wire.into_bytes()));
        match read_request(&mut reader).expect("read") {
            ReadOutcome::Refused(response) => assert_eq!(response.status, 413),
            _ => panic!("an oversized body must be refused before it is read"),
        }
    }

    /// RM-D2 failure: a chunked body is refused with a named 501 instead of
    /// being read as if the chunk headers were the body.
    #[test]
    fn a_chunked_body_is_refused_with_501() {
        let wire = concat!(
            "POST /api/v1/memory/search HTTP/1.1\r\n",
            "host: t\r\ntransfer-encoding: chunked\r\n\r\n",
            "2\r\n{}\r\n0\r\n\r\n"
        );
        let mut reader = BufReader::new(Cursor::new(wire.as_bytes().to_vec()));
        match read_request(&mut reader).expect("read") {
            ReadOutcome::Refused(response) => {
                assert_eq!(response.status, 501);
                assert!(
                    response.body.contains("UNSUPPORTED_MEDIA_TYPE"),
                    "the refusal is a named code: {}",
                    response.body
                );
            }
            _ => panic!("a chunked body must be refused"),
        }
    }

    /// RM-D2 failure: a malformed request line and a non-numeric content
    /// length are both 400s.
    #[test]
    fn malformed_requests_are_400s() {
        let mut reader = BufReader::new(Cursor::new(b"\r\n\r\n".to_vec()));
        match read_request(&mut reader).expect("read") {
            ReadOutcome::Refused(response) => assert_eq!(response.status, 400),
            _ => panic!("an empty request line is malformed"),
        }
        let wire = "POST /api/v1/memory/search HTTP/1.1\r\ncontent-length: abc\r\n\r\n";
        let mut reader = BufReader::new(Cursor::new(wire.as_bytes().to_vec()));
        match read_request(&mut reader).expect("read") {
            ReadOutcome::Refused(response) => assert_eq!(response.status, 400),
            _ => panic!("a non-numeric content-length is malformed"),
        }
    }

    /// RM-D2: a peer that closed before sending anything is `Closed`, not a
    /// refusal.
    #[test]
    fn a_closed_connection_is_reported_as_closed() {
        let mut reader = BufReader::new(Cursor::new(Vec::new()));
        assert!(matches!(
            read_request(&mut reader).expect("read"),
            ReadOutcome::Closed
        ));
    }
}
