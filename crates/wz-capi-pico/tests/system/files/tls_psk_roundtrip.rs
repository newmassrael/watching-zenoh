// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The `tls/` link of a pre-shared key through the exported `z_*` symbols, as a C program reaches
//! it: a dial of the listener's key and name opens a session that carries a put each way, a dial of
//! another key or another name opens none, and an endpoint whose key cannot be used is refused at
//! the open with pico's invalid-value code. An endpoint that takes TLS 1.2 opens its session with a
//! peer that speaks no TLS 1.3, and one that does not opens none.
//!
//! That peer is `wz_host_test_support::tls12_peer`'s, made over another implementation, before a
//! plain `tcp/` session of this library: what the `tls/` session says reaches a session only by the
//! peer's own reading of TLS 1.2.

use wz_capi_pico::{ZResult, Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY};
use wz_host_test_support::kept_port::KeptPort;

use crate::links::program_time::ProgramTime;
use crate::links::session::{a_put_reaches, config, value, Opened, Subscriber};

/// The key both ends of the sessions that meet prove, as hex: 16 bytes.
const KEY: &str = "000102030405060708090a0b0c0d0e0f";
/// Another key of the same length.
const OTHER_KEY: &str = "f0e0d0c0b0a090807060504030201000";
/// What both ends name it.
const NAME: &str = "wz-node";

/// The open of a session of the one endpoint `at`, stated under `key`.
fn open(time: &ProgramTime, key: u8, at: &str) -> Result<Opened, ZResult> {
    Opened::asked(config(time, &[(key, value(at))]))
}

/// The session of an open that must open, and is `what`.
fn opened(open: Result<Opened, ZResult>, what: &str) -> Opened {
    open.unwrap_or_else(|code| panic!("{what} does not open: {code}"))
}

/// `tls/127.0.0.1:<port>` with the key `key` named `name`.
fn keyed(port: u16, key: &str, name: &str) -> String {
    format!("tls/127.0.0.1:{port}#psk={key};psk_identity={name}")
}

/// A put of each session reaches the other.
fn each_hears_the_other(one: &Opened, other: &Opened) {
    let one_hears = Subscriber::of(one, c"demo/from/other");
    let other_hears = Subscriber::of(other, c"demo/from/one");
    a_put_reaches(one, c"demo/from/one", &[&other_hears]);
    a_put_reaches(other, c"demo/from/other", &[&one_hears]);
}

/// Turned red by a listener that takes a key by its bytes or its name alone.
#[test]
fn a_dial_of_the_listeners_key_and_name_alone_opens_a_session() {
    let _program = crate::programs::admit();
    let time = ProgramTime::new();
    let port = KeptPort::take();
    let at = |key, name| keyed(port.port(), key, name);
    let listener = opened(
        open(&time, Z_CONFIG_LISTEN_KEY, &at(KEY, NAME)),
        "the tls/ listener",
    );
    let dial = |key, name| open(&time, Z_CONFIG_CONNECT_KEY, &at(key, name));
    assert!(dial(OTHER_KEY, NAME).is_err(), "a dial of another key");
    assert!(dial(KEY, "wz-other").is_err(), "a dial of another name");
    let client = opened(dial(KEY, NAME), "the dial over tls/");
    each_hears_the_other(&client, &listener);
}

/// An open refused for its key or for its name says that its link's channel was not made, though the
/// last dial of its time was cut before the listener answered it. Turned red by an open that tells the
/// dial its own deadline cut.
#[cfg(all(feature = "call-cause", feature = "link-tcp"))]
#[test]
fn an_open_of_another_key_or_name_tells_the_channel_that_was_not_made() {
    use super::call_cause::{record, stand_ins};
    use wz_capi_pico::link_cause::ZEXT_LINK_CAUSE_SECURE;

    let _program = crate::programs::admit();
    let time = ProgramTime::new();
    let port = KeptPort::take();
    let at = |key, name| keyed(port.port(), key, name);
    let _listener = opened(
        open(&time, Z_CONFIG_LISTEN_KEY, &at(KEY, NAME)),
        "the tls/ listener",
    );
    let mut told = Vec::new();
    for mode in stand_ins::MODES {
        for (key, name) in [(OTHER_KEY, NAME), (KEY, "wz-other")] {
            for within in [None, Some(c"1500")] {
                let (code, _refused) = stand_ins::open(mode, &at(key, name), within);
                told.push((mode, name, within, code != 0, record().kind));
            }
        }
    }
    let right: Vec<_> = (told.iter())
        .map(|&(mode, name, within, _, _)| (mode, name, within, true, ZEXT_LINK_CAUSE_SECURE))
        .collect();
    assert_eq!(told, right);
}

/// A `tls/` endpoint that states half of a key, a key that is no hex or of a length no key has, a
/// version of TLS no link takes, or one with no key beside it is refused at the open, a dial and a
/// listen alike.
#[test]
fn a_tls_endpoint_of_a_key_that_cannot_be_used_refuses_the_open() {
    let _program = crate::programs::admit();
    let time = ProgramTime::new();
    // A dial of port 0 is refused for its port, before its key is read.
    let port = KeptPort::take();
    let long = KEY.repeat(3);
    for role in [Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY] {
        for stated in [
            format!("psk={KEY}"),
            format!("psk_identity={NAME}"),
            format!("psk={};psk_identity={NAME}", &KEY[..30]),
            format!("psk={long};psk_identity={NAME}"),
            format!("psk={}zz;psk_identity={NAME}", &KEY[..30]),
            format!("psk={KEY};psk_identity={NAME};min_tls_version=1.1"),
            String::from("min_tls_version=1.3"),
        ] {
            assert_eq!(
                open(
                    &time,
                    role,
                    &format!("tls/127.0.0.1:{}#{stated}", port.port())
                )
                .err(),
                Some(wz_capi_pico::result::Z_ERR_CONFIG_INVALID_VALUE),
                "{role}: {stated}"
            );
        }
    }
}

/// Sessions with a peer that speaks TLS 1.2 alone.
#[cfg(all(feature = "link-tls-psk-legacy-suite", feature = "link-tcp"))]
mod tls12_alone {
    use std::io::{self, Read, Write};
    use std::net::{Shutdown, TcpListener, TcpStream};

    use wz_host_test_support::stall::until;
    use wz_host_test_support::tls12_peer::Tls12Peer;

    use super::*;

    const KEY_BYTES: [u8; 16] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];

    /// The peer at the other end of `stream` from the `tls/` session.
    fn peer_on(stream: &TcpStream) -> io::Result<Tls12Peer<TcpStream, TcpStream>> {
        let (reads, writes) = (stream.try_clone()?, stream.try_clone()?);
        Ok(Tls12Peer::new(&KEY_BYTES, NAME.as_bytes(), reads, writes))
    }

    /// Carry what each of `peer`, on `sealed`, and `plain` says to the other, until either ends.
    fn relay(
        peer: Tls12Peer<TcpStream, TcpStream>,
        sealed: &TcpStream,
        plain: &TcpStream,
    ) -> io::Result<()> {
        let (mut reads, mut writes) = peer.into_halves();
        // Each direction ends the other where it ends: a stream shut already says so again.
        let end = || {
            let _ = sealed.shutdown(Shutdown::Both);
            let _ = plain.shutdown(Shutdown::Both);
        };
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let mut to = plain;
                while let Ok(said) = reads.data() {
                    if to.write_all(&said).is_err() {
                        break;
                    }
                }
                end();
            });
            let mut from = plain;
            let mut said = [0u8; 4_096];
            while let Ok(len @ 1..) = from.read(&mut said) {
                if writes.data(&said[..len]).is_err() {
                    break;
                }
            }
            end();
        });
        Ok(())
    }

    /// A listener of the test's own on the loopback, and its port.
    fn front() -> (TcpListener, u16) {
        let front = TcpListener::bind("127.0.0.1:0").expect("a port of the loopback");
        front.set_nonblocking(true).expect("a listener asked");
        let port = front.local_addr().expect("its address").port();
        (front, port)
    }

    /// The connection a session dials `front` with, whose reads wait.
    fn taken(front: &TcpListener) -> io::Result<TcpStream> {
        let (stream, _) = until("the session's dial", || front.accept().ok());
        stream.set_nonblocking(false)?;
        Ok(stream)
    }

    /// A dial that takes TLS 1.2 opens its session with a listener that speaks no other, and one
    /// that takes TLS 1.3 alone, as an endpoint that states nothing does, opens none. Turned red
    /// by a `min_tls_version` that does not reach the dial's handshake, or by a dial that takes
    /// TLS 1.2 unasked.
    #[test]
    fn a_dial_that_takes_tls12_opens_its_session_with_a_listener_of_no_other() {
        let _program = crate::programs::admit();
        let time = ProgramTime::new();
        let port = KeptPort::take();
        let at = format!("tcp/127.0.0.1:{}", port.port());
        let listener = opened(
            open(&time, Z_CONFIG_LISTEN_KEY, &at),
            "the listener behind the peer",
        );
        let (front, front_port) = front();
        let served = || -> io::Result<()> {
            let sealed = taken(&front)?;
            let mut peer = peer_on(&sealed)?;
            peer.accept()?;
            let plain = TcpStream::connect(("127.0.0.1", port.port()))?;
            relay(peer, &sealed, &plain)
        };
        let dial = |least: &str| {
            let at = keyed(front_port, KEY, NAME) + least;
            open(&time, Z_CONFIG_CONNECT_KEY, &at)
        };
        for least in ["", ";min_tls_version=1.3"] {
            std::thread::scope(|scope| {
                let served = scope.spawn(served);
                assert!(dial(least).is_err(), "a dial of TLS 1.3 alone: {least:?}");
                assert!(served.join().expect("the peer").is_err(), "{least:?}");
            });
        }
        std::thread::scope(|scope| {
            let served = scope.spawn(served);
            let client = opened(dial(";min_tls_version=1.2"), "the dial that takes TLS 1.2");
            each_hears_the_other(&client, &listener);
            drop(client);
            served.join().expect("the peer").expect("its handshake");
        });
    }

    /// A listener that takes TLS 1.2 opens a session with a dial that speaks no other, and one
    /// that takes TLS 1.3 alone ends its handshake. Turned red by a `min_tls_version` that does
    /// not reach the listener's handshakes, or by a listener that takes TLS 1.2 unasked.
    #[test]
    fn a_listener_that_takes_tls12_opens_a_session_with_a_dial_of_no_other() {
        let _program = crate::programs::admit();
        let time = ProgramTime::new();
        let listening = |port: &KeptPort, least: &str| {
            let at = keyed(port.port(), KEY, NAME) + least;
            opened(open(&time, Z_CONFIG_LISTEN_KEY, &at), &at)
        };
        let dialled = |port: &KeptPort| -> io::Result<_> {
            let sealed = TcpStream::connect(("127.0.0.1", port.port()))?;
            let mut peer = peer_on(&sealed)?;
            peer.connect()?;
            Ok((peer, sealed))
        };
        let of_tls13 = KeptPort::take();
        let _newer = listening(&of_tls13, "");
        assert!(dialled(&of_tls13).is_err(), "a listener of TLS 1.3 alone");

        let port = KeptPort::take();
        let listener = listening(&port, ";min_tls_version=1.2");
        let (front, front_port) = front();
        std::thread::scope(|scope| {
            let served = scope.spawn(|| -> io::Result<()> {
                let plain = taken(&front)?;
                let (peer, sealed) = dialled(&port)?;
                relay(peer, &sealed, &plain)
            });
            let at = format!("tcp/127.0.0.1:{front_port}");
            let client = opened(
                open(&time, Z_CONFIG_CONNECT_KEY, &at),
                "the dial behind the peer",
            );
            each_hears_the_other(&client, &listener);
            drop(client);
            served.join().expect("the peer").expect("its handshake");
        });
    }
}
