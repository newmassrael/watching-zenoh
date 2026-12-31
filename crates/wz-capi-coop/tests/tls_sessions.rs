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
//! in this process, turned one after the other on its one thread, as a build of one thread serves a
//! program from one alone.
//!
//! This binary does not use the shared library helper that starts a small arena for the other
//! tests: the arena under test is of the bytes a program is told these sessions take
//! (`wz_capi_coop::tls::arena_for`), placed at an address of no alignment.
//!
//! The system layer (`docs/deterministic-tests.md` section 4): the listener's count is judged once
//! every client was answered or refused, never by a while in which no more came; [`STALL`] only names
//! a wait that never ends.

#![cfg(feature = "tls-mbedtls")]

use wz_test_panics as _;

#[path = "../../wz-tls-mbedtls/tests/common/mod.rs"]
mod common;

use std::num::NonZeroUsize;
use std::ptr::NonNull;
use std::thread;
use std::time::{Duration, Instant};

use rcgen::ExtendedKeyUsagePurpose;

use common::{Authority, End};
use wz_capi_coop::tls::{arena_for, place_arena, HostTls};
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
type Stream = <Provider as StreamDial>::Stream;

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

/// Read into `read` what `stream` holds, up to the four bytes of a word, waiting for nothing: whether
/// they all came, or `None` while its peer may still send them.
fn take(stream: &mut Stream, read: &mut Vec<u8>) -> Option<bool> {
    let mut buf = [0u8; 4];
    while read.len() < buf.len() {
        let want = buf.len() - read.len();
        match stream.try_read(&mut buf[..want]) {
            Ok(Some(0)) | Err(_) => return Some(false),
            Ok(Some(n)) => read.extend_from_slice(&buf[..n]),
            Ok(None) => return None,
        }
    }
    Some(true)
}

/// One end of a session kept by the test, and the word it read of its peer.
struct Held {
    stream: Stream,
    /// Whether a client's dial is still being made: nothing is said or read before it is.
    opening: bool,
    read: Vec<u8>,
    done: bool,
}

impl Held {
    fn of(stream: Stream, opening: bool) -> Self {
        Self {
            stream,
            opening,
            read: Vec::new(),
            done: false,
        }
    }

    /// One turn of a client, which waits for nothing: it says ping once its dial is made and reads
    /// the answer. `Err` where its dial was refused, or its peer closed before it answered.
    fn turn(&mut self) -> Result<(), ()> {
        if self.done {
            return Ok(());
        }
        if self.opening {
            if !self.stream.connected().map_err(|_| ())? {
                return Ok(());
            }
            self.stream.write_all(b"ping").map_err(|_| ())?;
            self.opening = false;
        }
        match take(&mut self.stream, &mut self.read) {
            Some(false) => Err(()),
            Some(true) => {
                self.done = true;
                Ok(())
            }
            None => Ok(()),
        }
    }

    /// One turn of the listener's end: it answers the ping once it read it.
    fn answer(&mut self) {
        if !self.done {
            if let Some(whole) = take(&mut self.stream, &mut self.read) {
                assert!(whole, "a client closed before its ping came");
                self.stream
                    .write_all(b"pong")
                    .expect("the stream takes bytes");
                self.done = true;
            }
        }
    }
}

fn provider(config: &CapiTlsConfig) -> Provider {
    Provider::from_config(host::TcpDial::DEFAULT, config, ACCEPT_MS, &host::Clock)
        .unwrap_or_else(|e| panic!("the config makes a provider: {e}"))
}

/// Turned red by a key store of a fixed size, or by an arena told shorter than its sessions take, their
/// handshakes all under way at once.
#[test]
fn a_host_holds_more_sessions_than_the_librarys_default_key_store_could() {
    let told = arena_for(2 * HELD).expect("a size for the sessions of this process");
    let arena: &'static mut [u8] = vec![0u8; told + 1].leak();
    let odd = arena.as_ptr().align_offset(2) ^ 1;
    let base = NonNull::from(&mut arena[odd..]).cast::<u8>();
    let len = NonZeroUsize::new(told).expect("a size of no bytes");
    // SAFETY: `told` bytes from `base`, leaked and reached by nothing else from here on.
    unsafe { place_arena(base, len) }.expect("placed before the library starts");

    let authority = Authority::new();
    let server = authority.issue(ExtendedKeyUsagePurpose::ServerAuth);
    let listening = provider(&listen_config(&server));
    let listener = listening
        .listen(at(0))
        .unwrap_or_else(|e| panic!("the listener binds: {e:?}"));
    let port = listener.local().port();

    // Both ends are kept until every client was answered, so the sessions are live together.
    let config = dial_config(&authority);
    let mut clients: Vec<_> = (0..HELD)
        .map(|_| {
            let dialled = provider(&config).dial_started(at(port));
            Held::of(dialled.expect("the dial begins"), true)
        })
        .collect();
    let mut held: Vec<Held> = Vec::new();
    // A handshake past the key store's room is dropped, and its peer sees only a close.
    let mut refused = 0;
    let deadline = Instant::now() + STALL;
    while clients.iter().any(|client| !client.done) {
        assert!(
            Instant::now() < deadline,
            "stalled with {} connections taken and {refused} dials refused",
            held.len()
        );
        clients.retain_mut(|client| {
            let sound = client.turn().is_ok();
            refused += usize::from(!sound);
            sound
        });
        match listener.accepted() {
            Ok(Some(stream)) => held.push(Held::of(stream, false)),
            Ok(None) => thread::sleep(Duration::from_millis(1)),
            Err(e) => panic!("the listener broke after {} sessions: {e:?}", held.len()),
        }
        held.iter_mut().for_each(Held::answer);
    }
    assert_eq!(
        (held.len(), refused),
        (HELD, 0),
        "the listener took {} of {HELD} connections and {refused} dials were refused: a \
         handshake past the key store's room is dropped, and the peer sees only a close",
        held.len()
    );
    for (n, client) in clients.iter().enumerate() {
        assert_eq!(client.read, b"pong".to_vec(), "client {n} was answered");
    }

    let (peak, blocks) = arena_peak().expect("this build measures the arena");
    std::println!(
        "{HELD} connections, both ends in this process: arena peak {peak} B in {blocks} blocks \
         of {told} B"
    );
    assert!(peak < told, "the sessions fit the arena told");
}
