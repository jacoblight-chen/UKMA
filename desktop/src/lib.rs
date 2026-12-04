//! ADR-086 — the desktop app's in-process core.
//!
//! The webview is the thin shell; this is the part that is testable without a
//! display (verified by the G-109 smoke): a **SHA-256-verified** bundled asset
//! (fail-closed), a **loopback-only** child process, the embedded **studio
//! URL**, and the **unsigned / no-app-store disclosure**.

use std::io::{Read, Write};
use std::path::Path;

/// The unsigned / no-app-store disclosure (the honest boundary, ADR-086).
pub const DISCLOSURE: &str =
    "unsigned platform bundle; app-store distribution and code signing are not claimed";

/// Compute a file's SHA-256 as lowercase hex (no external `hex` dependency).
fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// Verify that `asset` hashes to `expected_sha256` (lowercase hex). A mismatch
/// **refuses to start** (fail-closed): a tampered or wrong asset never launches.
pub fn verify_asset(asset: &Path, expected_sha256: &str) -> Result<(), String> {
    let bytes = std::fs::read(asset)
        .map_err(|error| format!("cannot read asset {}: {error}", asset.display()))?;
    let actual = sha256_hex(&bytes);
    let expected = expected_sha256.trim().to_lowercase();
    if actual != expected {
        return Err(format!(
            "asset {} failed the SHA-256 check (expected {expected}, got {actual}); refusing to start (fail-closed)",
            asset.display()
        ));
    }
    Ok(())
}

/// The server address is always loopback (ADR-086: **loopback-only**). The
/// desktop app never opens a non-loopback port.
pub fn server_address(port: u16) -> String {
    format!("127.0.0.1:{port}")
}

/// The studio URL the webview loads — served by the child process on the same
/// loopback origin, so there is no second origin and no CORS policy to get
/// wrong (the studio is compiled into the server, ADR-025).
pub fn studio_url(port: u16) -> String {
    format!("http://127.0.0.1:{port}/studio/")
}

/// Spawn the (SHA-verified) bundled server as a child process, bound to
/// loopback-only.
pub fn launch_child(binary: &Path, port: u16) -> Result<std::process::Child, String> {
    let address = server_address(port);
    std::process::Command::new(binary)
        .arg("serve")
        .arg("--addr")
        .arg(address)
        .spawn()
        .map_err(|error| {
            format!(
                "cannot launch the child process {}: {error}",
                binary.display()
            )
        })
}

/// Poll the child's health endpoint until it reports 200, or give up after
/// `attempts`.
pub fn wait_healthy(port: u16, attempts: u32) -> Result<(), String> {
    let address = server_address(port);
    let url = format!("http://{address}/api/v1/health");
    for _ in 0..attempts {
        if probe_status(&url) == Some(200) {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    Err(format!(
        "the child server at {address} did not report health in {attempts} attempts"
    ))
}

/// A minimal HTTP GET that returns the response status code (or `None` when the
/// connection cannot be made). Std-only, so the core has no HTTP dependency.
pub fn probe_status(url: &str) -> Option<u16> {
    let without_scheme = url.splitn(2, "://").nth(1)?;
    let mut split = without_scheme.splitn(2, "/");
    let hostport = split.next()?;
    let path = format!("/{}", split.next().unwrap_or(""));
    let mut stream = std::net::TcpStream::connect(hostport).ok()?;
    let request = format!("GET {path} HTTP/1.0\r\nHost: {hostport}\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).ok()?;
    let mut response = Vec::new();
    stream.read_to_end(&mut response).ok()?;
    let response = String::from_utf8_lossy(&response);
    response
        .lines()
        .next()?
        .split_whitespace()
        .nth(1)?
        .parse::<u16>()
        .ok()
}

/// Stop and reap the child process.
pub fn close(child: &mut std::process::Child) -> Result<(), String> {
    child
        .kill()
        .map_err(|error| format!("cannot stop the child process: {error}"))?;
    child
        .wait()
        .map(|_| ())
        .map_err(|error| format!("cannot reap the child process: {error}"))
}
