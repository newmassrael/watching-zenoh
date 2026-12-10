// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session puts on the wire when its peer's lease expires. zenoh's receive task ends the
//! link with nothing sent. The lease's tracker fails the task:
//! `io/zenoh-transport/src/unicast/universal/link.rs` @
//! `lease_tracker.timeout().as_millis());`. The task's error deletes the link:
//! `io/zenoh-transport/src/unicast/universal/link.rs` @
//! `.del_link(Link::new_unicast(&rx.link, priorities, reliability))`. The link is closed with no
//! reason: `io/zenoh-transport/src/unicast/universal/link.rs` @ `self.link.close(None).await`.
//! No Close is sent without one: `io/zenoh-transport/src/unicast/link.rs` @
//! `if let Some(reason) = reason {`. zenoh-c's session is zenoh's, so this library's build that
//! does not name `lease-expiry-close` does the same. One that names it first tells the peer with a
//! Close carrying the expiry, as zenoh-pico's lease task does:
//! `vendor/zenoh-pico/src/transport/unicast/lease.c` @
//! `_z_unicast_transport_close(ztu, _Z_CLOSE_EXPIRED);`.
//!
//! The session under test listens; a client of this engine dials it through a relay that passes
//! both ways until it is frozen, from when it drops what the client sends and keeps passing what
//! the session sends, so the client's lease of the session holds while the session's lease of the
//! client runs out. The client states a short lease, which the session judges it by. The relay
//! records every byte the session writes and when the session let the link go, so the test reads
//! what a peer on the far end would.

use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use wz_codecs::wire_const::T_MID_CLOSE;
#[cfg(feature = "lease-expiry-close")]
use wz_session_core::close_reason::CloseReason;

use super::*;
use crate::abi::z_moved_session_t;

/// The lease the client states, which the session judges it by.
const LEASE: Duration = Duration::from_millis(1000);

/// How long the session is given to let the link go once the relay is frozen: the lease, the
/// session's check of it, and room for a loaded host.
const LET_GO: Duration = Duration::from_secs(15);

/// A one-connection relay between the client and the session.
struct Relay {
    /// The client's end of the relay, which it dials.
    port: u16,
    /// Every byte the session wrote.
    written: Arc<Mutex<Vec<u8>>>,
    /// Whether what the client sends is dropped.
    frozen: Arc<AtomicBool>,
    /// When the session ended its side of the link.
    ended: Arc<Mutex<Option<Instant>>>,
    /// Set when the relay is dropped, which lets its number go.
    stopped: Arc<AtomicBool>,
}

impl Relay {
    /// A relay to the session listening on `session_port`. One link: the first connection is
    /// relayed and every later one, a redial of the client, is closed as it comes, so it finds no
    /// relay. The listener is kept until the relay is dropped: a number let go while the client
    /// may still dial it is one another socket of the process can be handed, and would answer.
    fn to(session_port: u16) -> Relay {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("the relay binds");
        let port = listener.local_addr().expect("its address").port();
        listener
            .set_nonblocking(true)
            .expect("a listener the relay polls, so its drop can end it");
        let written = Arc::new(Mutex::new(Vec::new()));
        let frozen = Arc::new(AtomicBool::new(false));
        let ended = Arc::new(Mutex::new(None));
        let stopped = Arc::new(AtomicBool::new(false));
        let mut link = Some((written.clone(), frozen.clone(), ended.clone()));
        let stop = stopped.clone();
        std::thread::spawn(move || {
            while !stop.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((client, _)) => match link.take() {
                        Some((record, freeze, end)) => {
                            std::thread::spawn(move || {
                                relay_link(client, session_port, record, freeze, end)
                            });
                        }
                        None => drop(client),
                    },
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => return,
                }
            }
        });
        Relay {
            port,
            written,
            frozen,
            ended,
            stopped,
        }
    }

    /// Drop what the client sends from now on; the length of what the session had written.
    fn freeze(&self) -> usize {
        self.frozen.store(true, Ordering::SeqCst);
        self.written.lock().unwrap().len()
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::SeqCst);
    }
}

/// Relay the one link between `client` and the session listening on `session_port`: every byte
/// the session writes is recorded in `record` and passed on; what the client sends is passed on
/// until `freeze` is set; `end` is when the session ended its side.
fn relay_link(
    client: TcpStream,
    session_port: u16,
    record: Arc<Mutex<Vec<u8>>>,
    freeze: Arc<AtomicBool>,
    end: Arc<Mutex<Option<Instant>>>,
) {
    // An accepted socket takes the listener's non-blocking mode on some hosts.
    client
        .set_nonblocking(false)
        .expect("the relayed link blocks on its reads");
    let session =
        TcpStream::connect(("127.0.0.1", session_port)).expect("the relay dials the session");
    let (mut from_client, mut to_session) = (
        client.try_clone().expect("clone"),
        session.try_clone().expect("clone"),
    );
    std::thread::spawn(move || {
        let mut buf = [0u8; 8192];
        while let Ok(n) = from_client.read(&mut buf) {
            if n == 0 {
                break;
            }
            if !freeze.load(Ordering::SeqCst) && to_session.write_all(&buf[..n]).is_err() {
                break;
            }
        }
        let _ = to_session.shutdown(Shutdown::Write);
    });
    let (mut from_session, mut to_client) = (session, client);
    let mut buf = [0u8; 8192];
    while let Ok(n) = from_session.read(&mut buf) {
        if n == 0 {
            break;
        }
        record.lock().unwrap().extend_from_slice(&buf[..n]);
        let _ = to_client.write_all(&buf[..n]);
    }
    end.lock().unwrap().get_or_insert_with(Instant::now);
    let _ = to_client.shutdown(Shutdown::Both);
}

/// The batches of a stream link from byte `from` on, each without the 2-byte little-endian
/// length zenoh writes in front of it; the batches are read from the start, so one that began
/// before `from` is not among them.
fn batches_from(stream: &[u8], from: usize) -> Vec<Vec<u8>> {
    let mut batches = Vec::new();
    let mut at = 0;
    while at + 2 <= stream.len() {
        let len = usize::from(u16::from_le_bytes([stream[at], stream[at + 1]]));
        if at + 2 + len > stream.len() {
            break;
        }
        if at >= from {
            batches.push(stream[at + 2..at + 2 + len].to_vec());
        }
        at += 2 + len;
    }
    batches
}

/// Whether a batch is a Close, by its first message's id.
fn is_close(batch: &[u8]) -> bool {
    batch
        .first()
        .is_some_and(|header| header & 0x1f == T_MID_CLOSE)
}

/// What the session wrote once the relay froze, the session listening and its client stating
/// [`LEASE`]; the session let the link go within [`LET_GO`].
fn written_after_the_lease() -> Vec<Vec<u8>> {
    let session_port = wz_host_test_support::free_port();
    // SAFETY: both sessions are locals of this function's, each dropped by move once.
    unsafe {
        let (code, mut session) = open_stating(&[
            ("mode", "\"peer\"".to_owned()),
            (
                "listen/endpoints",
                format!("[\"tcp/127.0.0.1:{session_port}\"]"),
            ),
        ]);
        assert_eq!(code, Z_OK, "the session listens");
        let relay = Relay::to(session_port);
        let (code, mut client) = open_stating(&[
            ("mode", "\"client\"".to_owned()),
            (
                "connect/endpoints",
                format!("[\"tcp/127.0.0.1:{}\"]", relay.port),
            ),
            ("transport/link/tx/lease", LEASE.as_millis().to_string()),
        ]);
        assert_eq!(
            code, Z_OK,
            "the client reaches the session through the relay"
        );
        let mark = relay.freeze();
        assert!(
            mark > 0,
            "the session wrote its handshake through the relay"
        );
        let frozen_at = Instant::now();
        while relay.ended.lock().unwrap().is_none() && frozen_at.elapsed() < LET_GO {
            std::thread::sleep(Duration::from_millis(20));
        }
        let ended = *relay.ended.lock().unwrap();
        z_session_drop((&mut client as *mut z_owned_session_t).cast::<z_moved_session_t>());
        z_session_drop((&mut session as *mut z_owned_session_t).cast::<z_moved_session_t>());
        let ended = ended.expect("the session let the link to a silent client go");
        // The client's last message came at most a keep-alive's period before the freeze, a
        // quarter of its lease, so a link let go before half of it went for another reason.
        assert!(
            ended.duration_since(frozen_at) >= LEASE / 2,
            "the link went {:?} after the client fell silent, before its lease of {LEASE:?} ran out",
            ended.duration_since(frozen_at)
        );
        let written = relay.written.lock().unwrap().clone();
        batches_from(&written, mark)
    }
}

/// zenoh-c's session lets the link to a peer whose lease expired go with nothing on the wire.
/// Turned red by a library whose engine closes on an expiry whatever it names (the engine taken
/// with its defaults, which carry `lease-expiry-close`).
#[cfg(not(feature = "lease-expiry-close"))]
#[test]
fn a_peer_whose_lease_expired_is_let_go_with_nothing_on_the_wire() {
    let after = written_after_the_lease();
    assert!(
        !after.iter().any(|batch| is_close(batch)),
        "the session sent a Close once the client's lease expired: {after:?}"
    );
}

/// A library that names `lease-expiry-close` tells the peer whose lease expired with a Close
/// carrying the expiry before it lets the link go, as zenoh-pico's lease task does. Turned red by
/// a feature that does not reach the engine's session machine, or a Close of another reason.
#[cfg(feature = "lease-expiry-close")]
#[test]
fn a_peer_whose_lease_expired_is_told_with_a_close_carrying_the_expiry() {
    let after = written_after_the_lease();
    let closes: Vec<&Vec<u8>> = after.iter().filter(|batch| is_close(batch)).collect();
    assert_eq!(
        closes.len(),
        1,
        "one Close once the client's lease expired: {after:?}"
    );
    assert_eq!(
        closes[0].get(1..),
        Some(&[CloseReason::Expired as u8][..]),
        "carrying the expiry and nothing more: {after:?}"
    );
}
