// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! How many secure sessions a host program holds at once (`wz_capi_coop::tls::HostTls`, step T4
//! of L6 in `docs/capi-pico-on-coop-engine.md`).
//!
//! An established TLS 1.3 session holds four of the keys PSA Crypto keeps in a store of a fixed
//! size, and the library's default store holds 32: a listener took 7 sessions and dropped the
//! eighth connection's handshake without a word, with 4 MiB of arena unused. The store takes its
//! slots from the arena instead (`wz_tls_crypto_config.h`, `MBEDTLS_PSA_KEY_STORE_DYNAMIC`), and
//! this holds that a program keeps more sessions than the default store could, both ends of each
//! in this process.
//!
//! This binary does not use the shared library helper that starts a small arena for the other
//! tests: the arena under test is the one the provider starts for itself.
//!
//! The system layer (`docs/deterministic-tests.md` section 4): each client says how its dial
//! ended, so the listener's count is judged once every dial has ended, never by a while in which
//! no more came; [`STALL`] only names a wait that never ends.

#![cfg(feature = "tls-mbedtls")]

use wz_test_panics as _;

#[path = "../../wz-tls-mbedtls/tests/common/mod.rs"]
mod common;

use std::sync::mpsc;
use std::sync::{Arc, Barrier};
use std::thread;
use std::time::{Duration, Instant};

use rcgen::ExtendedKeyUsagePurpose;

use common::{Authority, End};
use wz_capi_coop::tls::{HostTls, HOST_ARENA};
use wz_platform::tls_material::CapiTlsConfig;
use wz_runtime_coop::stream_link::{StreamDial, StreamListen, StreamSocket};
use wz_runtime_posix::host;
use wz_tls_mbedtls::channel::arena_peak;

const LOOPBACK: [u8; 4] = [127, 0, 0, 1];

/// `port` on the IPv4 loopback.
fn at(port: u16) -> std::net::SocketAddr {
    std::net::SocketAddr::from((LOOPBACK, port))
}
const ACCEPT_MS: u64 = 5_000;
/// How long a wait for an event of the host may run before the test names it stalled: a guard
/// against a hang, never a verdict.
const STALL: Duration = Duration::from_secs(60);

/// More connections than the default store of 32 keys could hold (each is two sessions of four
/// keys in this process, so 24 of them are 192 keys), and well within the arena.
const HELD: usize = 24;

type Provider = HostTls<host::TcpDial, host::Clock>;

fn bytes(pem: std::ffi::CString) -> Vec<u8> {
    pem.as_bytes().to_vec()
}

fn listen_config(server: &End) -> CapiTlsConfig {
    CapiTlsConfig {
        listen_cert_pem: Some(bytes(server.chain_pem())),
        listen_key_pem: Some(bytes(server.key_pem()).into()),
        ..CapiTlsConfig::default()
    }
}

fn dial_config(roots: &Authority) -> CapiTlsConfig {
    CapiTlsConfig {
        root_ca_pem: Some(bytes(roots.root_pem())),
        ..CapiTlsConfig::default()
    }
}

/// The next `len` bytes of `stream`, or what came before its peer closed it.
fn read_exactly<S: StreamSocket>(stream: &mut S, len: usize) -> Vec<u8> {
    let deadline = Instant::now() + STALL;
    let mut buf = vec![0u8; len];
    let mut got = 0;
    while got < len {
        assert!(Instant::now() < deadline, "stalled waiting for {len} bytes");
        match stream.try_read(&mut buf[got..]) {
            Ok(Some(0)) | Err(_) => break,
            Ok(Some(n)) => got += n,
            Ok(None) => stream.wait_readable(10),
        }
    }
    buf.truncate(got);
    buf
}

fn provider(config: &CapiTlsConfig) -> Provider {
    Provider::from_config(host::TcpDial::DEFAULT, config, ACCEPT_MS, &host::Clock)
        .unwrap_or_else(|e| panic!("the config makes a provider: {e}"))
}

#[test]
fn a_host_holds_more_sessions_than_the_librarys_default_key_store_could() {
    let authority = Authority::new();
    let server = authority.issue(ExtendedKeyUsagePurpose::ServerAuth);
    let listening = provider(&listen_config(&server));
    let listener = listening
        .listen(at(0))
        .unwrap_or_else(|e| panic!("the listener binds: {e:?}"));
    let port = listener.local().port();

    // Every client keeps its session until the server has answered all of them, so the sessions
    // are live together: the barrier is passed once, by every client and by this thread.
    let all_live = Arc::new(Barrier::new(HELD + 1));
    let config = dial_config(&authority);
    // Each client says how its dial ended before it does anything else.
    let (dialled, dials) = mpsc::channel::<bool>();
    let clients: Vec<_> = (0..HELD)
        .map(|_| {
            let (all_live, config, dialled) = (all_live.clone(), config.clone(), dialled.clone());
            thread::spawn(move || {
                let stream = provider(&config).dial(at(port));
                let _ = dialled.send(stream.is_ok());
                let mut stream = stream?;
                stream.write_all(b"ping").expect("the stream takes bytes");
                let answered = read_exactly(&mut stream, 4);
                all_live.wait();
                Ok::<_, wz_session_core::transport_refusal::LinkOpenError>(answered)
            })
        })
        .collect();
    drop(dialled);

    // The listener is asked until it holds every connection, or until every dial has ended and
    // some were refused: a handshake past the key store's room is dropped, and its peer sees
    // only a close.
    let mut held = Vec::new();
    let (mut ended, mut refused) = (0usize, 0usize);
    let deadline = Instant::now() + STALL;
    while held.len() < HELD && (ended < HELD || refused == 0) {
        assert!(
            Instant::now() < deadline,
            "stalled with {} connections taken and {ended} of {HELD} dials ended",
            held.len()
        );
        while let Ok(made) = dials.try_recv() {
            ended += 1;
            if !made {
                refused += 1;
            }
        }
        match listener.accepted() {
            Ok(Some(mut stream)) => {
                assert_eq!(read_exactly(&mut stream, 4), b"ping".to_vec());
                stream.write_all(b"pong").expect("the stream takes bytes");
                held.push(stream);
            }
            Ok(None) => thread::sleep(Duration::from_millis(2)),
            Err(e) => panic!("the listener broke after {} sessions: {e:?}", held.len()),
        }
    }
    assert_eq!(
        (held.len(), refused),
        (HELD, 0),
        "the listener took {} of {HELD} connections and {refused} dials were refused: a \
         handshake past the key store's room is dropped, and the peer sees only a close",
        held.len()
    );

    all_live.wait();
    for (n, client) in clients.into_iter().enumerate() {
        let answered = client
            .join()
            .expect("client thread")
            .unwrap_or_else(|e| panic!("client {n} was refused: {e:?}"));
        assert_eq!(answered, b"pong".to_vec(), "client {n} was answered");
    }

    let (peak, blocks) = arena_peak().expect("this build measures the arena");
    std::println!(
        "{HELD} connections, both ends in this process: arena peak {peak} B in {blocks} blocks \
         of {HOST_ARENA} B"
    );
    assert!(peak < HOST_ARENA, "the sessions fit the host's arena");
}
