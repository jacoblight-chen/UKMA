//! G-109 — the desktop smoke (ADR-086).
//!
//! Verifies the parts that are testable without a display — the webview window
//! itself is the interactive, display-requiring path (built with `--features
//! gui`). These cover the honest core of the desktop app:
//! - a SHA-256-verified bundled asset (fail-closed: a mismatch refuses to start);
//! - loopback-only (the server never opens a non-loopback port);
//! - a real child-process launch -> health -> studio -> close cycle (over the
//!   stub server, which mirrors the real server's health + studio surface);
//! - the embedded studio URL; and
//! - the unsigned / no-app-store disclosure.

use std::path::Path;

fn asset_path() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("assets/sample-asset.txt")
        .to_path_buf()
}

#[test]
fn the_asset_is_sha256_verified_fail_closed() {
    let asset = asset_path();
    // A correct hash is accepted.
    let expected = sha256_of(&asset);
    assert!(
        ukma_desktop::verify_asset(&asset, &expected).is_ok(),
        "a matching SHA-256 is accepted"
    );
    // A mismatched hash refuses to start (fail-closed), and the refusal names
    // the failed check.
    let wrong = "0".repeat(64);
    let result = ukma_desktop::verify_asset(&asset, &wrong);
    assert!(result.is_err(), "a mismatched SHA-256 refuses to start");
    assert!(
        result.unwrap_err().contains("SHA-256"),
        "the refusal names the failed check"
    );
}

#[test]
fn the_server_binds_loopback_only() {
    let address = ukma_desktop::server_address(7900);
    assert!(
        address.starts_with("127.0.0.1:"),
        "the server address is loopback-only: {address}"
    );
}

#[test]
fn the_studio_is_loaded_from_loopback() {
    let url = ukma_desktop::studio_url(7900);
    assert_eq!(
        url, "http://127.0.0.1:7900/studio/",
        "the studio loads from the loopback child on the same origin"
    );
}

#[test]
fn the_unsigned_bundle_discloses_no_signing_claim() {
    assert_eq!(
        ukma_desktop::DISCLOSURE,
        "unsigned platform bundle; app-store distribution and code signing are not claimed",
        "the build discloses it is unsigned (no app-store / code-signing claim)"
    );
}

#[test]
fn a_child_process_launches_serves_health_and_closes() {
    // The stub server, built alongside this test (cargo exposes its path).
    let stub_path = std::env::var("CARGO_BIN_EXE_ukma-desktop-stub")
        .expect("cargo sets CARGO_BIN_EXE_ukma-desktop-stub for the package's bin");
    let stub = Path::new(&stub_path);
    assert!(
        stub.exists(),
        "the stub server binary is built: {}",
        stub.display()
    );

    let port: u16 = 7931;
    let mut child =
        ukma_desktop::launch_child(stub, port).expect("the child process launches on loopback");
    // launch -> health (the child serves its health endpoint on loopback).
    assert!(
        ukma_desktop::wait_healthy(port, 80).is_ok(),
        "the child serves /api/v1/health on loopback"
    );
    // -> studio load (the child serves the studio on the same loopback origin).
    let url = ukma_desktop::studio_url(port);
    assert_eq!(
        ukma_desktop::probe_status(&url).unwrap_or(0),
        200,
        "the child serves the studio on loopback"
    );
    // -> close (the child is stopped and reaped).
    assert!(
        ukma_desktop::close(&mut child).is_ok(),
        "the child is closed"
    );
}

/// Compute a file's SHA-256 (the same algorithm `verify_asset` uses), so the
/// test is self-contained and does not hard-code a digest.
fn sha256_of(path: &Path) -> String {
    use sha2::{Digest, Sha256};
    let bytes = std::fs::read(path).expect("reads the fixture");
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    let digest = hasher.finalize();
    digest.iter().map(|b| format!("{b:02x}")).collect()
}
