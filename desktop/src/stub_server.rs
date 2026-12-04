//! `ukma-desktop-stub` — a minimal loopback-only server for the G-109 smoke's
//! child-process cycle. It mirrors the real server's health + studio surface
//! (a 200 at `/api/v1/health` and `/studio/`) without the full server, so the
//! smoke can exercise launch -> health -> studio -> close without a display or
//! the real asset. It is loopback-only (ADR-086): a non-loopback bind is
//! refused (fail-closed).

use std::io::{Read, Write};
use std::net::TcpListener;

fn main() {
    // `serve --addr <address>` (the desktop app always passes a loopback
    // address; the stub defaults to loopback and refuses anything else).
    let args: Vec<String> = std::env::args().collect();
    let mut address = "127.0.0.1:7901";
    let mut index = 1;
    while index < args.len() {
        if args[index] == "--addr" && index + 1 < args.len() {
            address = &args[index + 1];
            index += 2;
            continue;
        }
        index += 1;
    }
    // Loopback-only (ADR-086): refuse a non-loopback bind (fail-closed).
    let host = address.split(':').next().unwrap_or("");
    if host != "127.0.0.1" && host != "localhost" {
        eprintln!(
            "ukma-desktop-stub: refusing a non-loopback bind {address} (loopback-only, ADR-086)"
        );
        std::process::exit(2);
    }
    let listener = TcpListener::bind(address).expect("binds loopback");
    println!("ukma-desktop-stub: serving {address}");
    for stream in listener.incoming() {
        if let Ok(mut stream) = stream {
            let mut buffer = [0u8; 4096];
            let _ = stream.read(&mut buffer);
            let request = String::from_utf8_lossy(&buffer);
            let path = request
                .lines()
                .next()
                .and_then(|line| line.split_whitespace().nth(1))
                .unwrap_or("/");
            let (status, content_type, body) = match path {
                "/api/v1/health" => (
                    "200 OK",
                    "application/json",
                    r#"{"status":"ok","spec_version":"1.3.0"}"#,
                ),
                "/studio/" | "/studio" | "/studio/index.html" => (
                    "200 OK",
                    "text/html; charset=utf-8",
                    "<!doctype html><title>ukma studio</title><p>ukma studio loaded</p>",
                ),
                _ => ("404 Not Found", "text/plain", "not found"),
            };
            let response = format!(
                "HTTP/1.0 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(response.as_bytes());
        }
    }
}
