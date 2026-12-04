//! ADR-086 — the UKMA desktop app.
//!
//! A thin webview shell: it verifies the bundled server asset (SHA-256,
//! fail-closed), launches it as a child process on loopback-only, waits for
//! its health, then loads the local web-studio into a webview. An **unsigned**
//! platform bundle; **app-store distribution and code signing are not claimed**.
//!
//! For a real distribution build with the webview shell:
//! `cargo build --release --features gui`.

fn main() {
    // The bundled server asset + its expected SHA-256 (fail-closed).
    let asset = std::env::var("UKMA_DESKTOP_ASSET")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| std::path::Path::new("ukma-server").into());
    let expected = std::env::var("UKMA_DESKTOP_ASSET_SHA256")
        .unwrap_or_else(|_| "set UKMA_DESKTOP_ASSET_SHA256 to the asset's SHA-256".to_string());
    if let Err(error) = ukma_desktop::verify_asset(&asset, &expected) {
        eprintln!("ukma-desktop: {error}");
        std::process::exit(1);
    }

    // A loopback-only port (never a non-loopback port, ADR-086).
    let port: u16 = std::env::var("UKMA_DESKTOP_PORT")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(7900);
    let mut child = match ukma_desktop::launch_child(&asset, port) {
        Ok(child) => child,
        Err(error) => {
            eprintln!("ukma-desktop: {error}");
            std::process::exit(1);
        }
    };
    if let Err(error) = ukma_desktop::wait_healthy(port, 40) {
        eprintln!("ukma-desktop: {error}");
        let _ = ukma_desktop::close(&mut child);
        std::process::exit(1);
    }
    let url = ukma_desktop::studio_url(port);
    eprintln!("ukma-desktop: loading {url} — {}", ukma_desktop::DISCLOSURE);

    // The thin webview shell (the single webview dependency).
    #[cfg(feature = "gui")]
    {
        let _ = webview::build()
            .with_title("UKMA Studio")
            .with_url(url)
            .run();
    }
    // Without the gui feature (a headless build), keep the child up briefly so
    // the process is a faithful launch -> health -> close cycle.
    #[cfg(not(feature = "gui"))]
    std::thread::sleep(std::time::Duration::from_secs(2));

    let _ = ukma_desktop::close(&mut child);
}
