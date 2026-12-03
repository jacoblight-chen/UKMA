//! A real TLS handshake (M9-S17-T11).
//!
//! The runtime tests elsewhere prove the *configuration* is accepted. This test
//! proves a client that trusts the server's certificate can complete a
//! handshake and exchange bytes, which is the only thing that distinguishes
//! "TLS configured" from "TLS working".
//!
//! It uses a committed self-signed certificate for `localhost`. Committing a
//! fixture is deliberate: a test that generated one at run time would need a
//! second certificate stack, and the fixture is only ever read by this test.

#![cfg(feature = "tls")]

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::Arc;

use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, RootCertStore, ServerConnection, StreamOwned};

/// Load the fixture certificate into a root store.
fn root_store() -> RootCertStore {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/localhost.crt");
    let pem = std::fs::read(path).expect("read fixture certificate");
    let mut roots = RootCertStore::empty();
    for certificate in rustls_pemfile::certs(&mut pem.as_slice()) {
        roots
            .add(certificate.expect("fixture certificate parses"))
            .expect("trust the fixture certificate");
    }
    roots
}

#[test]
fn mc_runtime_t11_a_real_tls_handshake_exchanges_bytes() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let server_config = ukma_server::tls::config_from_pem(
        &fixtures.join("localhost.crt"),
        &fixtures.join("localhost.key"),
    )
    .expect("server configuration");
    let server_config = Arc::new(server_config);

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let address = listener.local_addr().expect("address");

    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().expect("accept");
        let connection = ServerConnection::new(server_config).expect("server connection");
        let mut stream = StreamOwned::new(connection, stream);
        let mut request = [0u8; 5];
        stream.read_exact(&mut request).expect("read request");
        assert_eq!(&request, b"hello");
        stream.write_all(b"world").expect("write response");
        stream.flush().expect("flush");
    });

    let client_config = ClientConfig::builder()
        .with_root_certificates(root_store())
        .with_no_client_auth();
    let stream = std::net::TcpStream::connect(address).expect("connect");
    let connection = ClientConnection::new(
        Arc::new(client_config),
        ServerName::try_from("localhost").expect("server name"),
    )
    .expect("client connection");
    let mut stream = StreamOwned::new(connection, stream);
    stream.write_all(b"hello").expect("write request");
    stream.flush().expect("flush");
    let mut response = [0u8; 5];
    stream.read_exact(&mut response).expect("read response");
    assert_eq!(&response, b"world");

    server.join().expect("server thread");
}
