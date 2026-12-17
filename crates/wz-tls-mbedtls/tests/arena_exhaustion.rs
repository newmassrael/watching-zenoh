// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A handshake the arena has no room for is dropped and counted, with the channel's own code.
//! The arena of this binary is the shared 256 KiB of the other tests, so held sessions run it
//! out; the listener counts each connection it took and ended (`TlsListener::dropped`) and keeps
//! the code of the latest (`TlsListener::last_drop`).
//!
//! It drives the channel's C side, which only `vendored` builds, as the other tests here that do.

#![cfg(feature = "vendored")]

#[path = "common/mod.rs"]
mod common;

use std::io::Read;
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, Instant};

use rcgen::ExtendedKeyUsagePurpose;
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};

use common::{library, Authority};
use wz_runtime_coop::stream_link::StreamListen;
use wz_runtime_posix::stream::PosixTcpDial;
use wz_tls_mbedtls::channel::{Identity, TlsError};
use wz_tls_mbedtls::stream::{AcceptBudget, ChainTrust, TlsDial};

const LOOPBACK: Ipv4Addr = Ipv4Addr::LOCALHOST;

fn clock_ms() -> u64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    u64::try_from(START.get_or_init(Instant::now).elapsed().as_millis()).expect("fits")
}

#[test]
fn a_handshake_the_arena_has_no_room_for_is_dropped_counted_and_names_a_code() {
    let _library = library();
    let authority = Authority::new();
    let server = authority.issue(ExtendedKeyUsagePurpose::ServerAuth);
    let identity: &'static Identity = Box::leak(Box::new(server.identity()));

    let dial = TlsDial::chain(
        PosixTcpDial::DEFAULT,
        ChainTrust {
            identity: Some(identity),
            roots: None,
            mutual: false,
            verify_name: false,
        },
    )
    .with_accept(AcceptBudget {
        clock: clock_ms,
        timeout_ms: 2_000,
    });
    let listener = dial
        .listen_counted(SocketAddr::from((LOOPBACK, 0)))
        .expect("the port opens");
    let port = listener.local().port();

    let mut store = RootCertStore::empty();
    store.add(authority.cert.der().clone()).expect("a root");
    let config = Arc::new(
        ClientConfig::builder_with_protocol_versions(&[&rustls::version::TLS13])
            .with_root_certificates(store)
            .with_no_client_auth(),
    );

    // Clients that finish the handshake and then hold the connection open until told to go.
    let (release, held) = mpsc::channel::<()>();
    let held = Arc::new(std::sync::Mutex::new(held));
    let mut clients = Vec::new();
    let mut accepted = Vec::new();
    for _ in 0..80 {
        let config = Arc::clone(&config);
        let held = Arc::clone(&held);
        clients.push(thread::spawn(move || {
            let Ok(tcp) = TcpStream::connect((LOOPBACK, port)) else {
                return;
            };
            let name = ServerName::try_from("localhost").expect("a name");
            let conn = ClientConnection::new(config, name).expect("a client session");
            let mut tls = StreamOwned::new(conn, tcp);
            let mut byte = [0u8; 1];
            // Reading drives the handshake; it ends when the listener closes or on release.
            let _ = tls.read(&mut byte);
            let _ = held
                .lock()
                .map(|rx| rx.recv_timeout(Duration::from_secs(20)));
        }));
        let deadline = Instant::now() + Duration::from_millis(1_500);
        let before = listener.dropped();
        while Instant::now() < deadline {
            // An arena with no room for the session itself is an error the caller is given; one
            // with no room for the handshake is nothing to accept. Both are counted drops.
            match listener.accepted() {
                Ok(Some(stream)) => {
                    accepted.push(stream);
                    break;
                }
                Err(_) => break,
                Ok(None) if listener.dropped() > before => break,
                Ok(None) => thread::sleep(Duration::from_millis(5)),
            }
        }
        if listener.dropped() > 0 {
            break;
        }
    }

    eprintln!(
        "ARENA accepted={} dropped={} last_drop={:?}",
        accepted.len(),
        listener.dropped(),
        listener.last_drop()
    );
    assert!(
        listener.dropped() > 0,
        "the arena did not run out within {} sessions",
        accepted.len()
    );
    assert_eq!(
        listener.last_drop(),
        Some(TlsError::OutOfMemory),
        "an arena with no room is the channel's out-of-memory"
    );

    drop(accepted);
    for _ in 0..clients.len() {
        let _ = release.send(());
    }
    for client in clients {
        let _ = client.join();
    }
}
