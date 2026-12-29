// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The channel's dial begun without waiting (`StreamDial::dial_started`), which is how the
//! cooperative engine dials a `tls/` endpoint while it holds the session: the stream comes back
//! before the connection under it is made, and runs one step of its handshake for each ask of
//! `StreamSocket::connected`, so no ask waits for the peer. Against rustls 0.23 on the other side
//! of a connection in memory, as `stream_policy.rs` is.
//!
//! What is held: a peer that never answers the handshake is waited for by no ask, with the
//! client's first handshake record sent; a peer that answers completes the handshake over several
//! asks and the stream then names the peer and carries bytes; a port nobody listens on is
//! refused at the ask that finds it; and a server the dial does not trust fails
//! the handshake as the channel's error.
#![cfg(feature = "vendored")]

use wz_test_panics as _;

mod common;
#[path = "common/memory.rs"]
mod memory;

use rcgen::ExtendedKeyUsagePurpose;

use common::{library, server_config, Authority, NOW_UNIX};
use memory::{at, ConnectRefused, Dial, Network};
use wz_runtime_coop::stream_link::{StreamDial, StreamSocket};
use wz_session_core::link::{LinkCause, LinkCauseKind, LostCause};
use wz_session_core::transport_refusal::LinkOpenError;
use wz_tls_mbedtls::channel::{TlsError, Trust};
use wz_tls_mbedtls::stream::{ChainTrust, HandshakeBudget, TlsDial, TlsStreamError};

/// The stream below failed: its peer is gone.
const GONE: TlsStreamError<ConnectRefused> = TlsStreamError::Transport(ConnectRefused);

/// Whether this build tells a program why a link ended (`call-cause`).
fn tells_why() -> bool {
    LostCause::of_channel(1).said_by_channel()
}

/// `MBEDTLS_ERR_SSL_FATAL_ALERT_MESSAGE` (`mbedtls/ssl.h`): the peer ended the session with an alert.
const SSL_FATAL_ALERT_MESSAGE: i32 = -0x7780;

/// The dial of a client that verifies the server against `authority`'s root.
fn chain_dial(network: &Network, authority: &Authority) -> TlsDial<Dial> {
    let roots: &'static Trust = Box::leak(Box::new(
        Trust::roots(&authority.root_pem(), Some(NOW_UNIX)).expect("the roots"),
    ));
    TlsDial::chain(
        network.dial(),
        ChainTrust {
            identity: None,
            roots: Some(roots),
            mutual: false,
            verify_name: false,
        },
    )
}

/// Ask `stream` until it is made or refused, the peers taking a turn after each ask as they do
/// between an engine's steps: the answer, and how many asks it took.
fn ask_until_answered<S: StreamSocket>(
    network: &Network,
    stream: &mut S,
) -> (Result<(), S::Error>, usize) {
    let mut asks = 0;
    let answer = network.until(|| {
        asks += 1;
        match stream.connected() {
            Ok(true) => Some(Ok(())),
            Ok(false) => None,
            Err(e) => Some(Err(e)),
        }
    });
    (answer.expect("the dial was never answered"), asks)
}

/// A peer that takes the connection and never answers the handshake: twenty asks each answer that
/// the stream is not made and none of them waits on the stream below, and the peer has the
/// client's first handshake record. The CONTROL: the dial that waits spends its budget of waits
/// on the same silence and is refused, so a wait is counted, one more for the connection, which
/// this network makes in no time. Turned red by a turn of the handshake
/// that waits for the peer (`TlsStream::connected` calling `wait_readable`).
#[test]
fn a_begun_dial_waits_for_nothing_while_the_peer_says_nothing() {
    let _library = library();
    let network = Network::new();
    let authority = Authority::new();
    let (port, heard) = network.serve_silence();

    let mut stream = chain_dial(&network, &authority)
        .dial_started(at(port))
        .expect("the dial begins");
    for _ in 0..20 {
        assert!(
            matches!(stream.connected(), Ok(false)),
            "a peer that says nothing makes no stream"
        );
        network.turn();
    }
    assert_eq!(network.waits(), 0, "an ask waited for the peer");
    assert_eq!(
        heard.bytes().first(),
        Some(&0x16),
        "the client's first handshake record arrived"
    );

    let (port, _) = network.serve_silence();
    let waited = chain_dial(&network, &authority)
        .with_budget(HandshakeBudget {
            wait_ms: 100,
            waits: 7,
        })
        .dial(at(port));
    let late = LinkOpenError::Refused.told_by(|| LinkCause::new(LinkCauseKind::Timeout, 0));
    assert_eq!(waited.err(), Some(late));
    assert_eq!(
        network.waits(),
        8,
        "one for the connection and the waiting dial's budget"
    );
}

/// A peer that answers: the handshake completes over more than one ask, as the peer's records
/// arrive, and the stream once made names the server by its key, stays made, and carries bytes
/// both ways.
#[test]
fn a_begun_dial_completes_its_handshake_one_step_for_each_ask() {
    let _library = library();
    let network = Network::new();
    let authority = Authority::new();
    let server = authority.issue(ExtendedKeyUsagePurpose::ServerAuth);
    let served = network.serve(server_config(&server, None));

    let mut stream = chain_dial(&network, &authority)
        .dial_started(at(served.port))
        .expect("the dial begins");
    let (answer, asks) = ask_until_answered(&network, &mut stream);
    assert!(answer.is_ok(), "the server's chain verifies: {answer:?}");
    assert_eq!(
        asks, 3,
        "one for the connection, one for the client's hello, one for the server's flight"
    );
    assert_eq!(network.waits(), 0, "an ask waited for the peer");
    assert_eq!(stream.peer_zid(), Some(server.zid()));
    assert_eq!(stream.peer_credential_zid(), Some(server.zid()));
    assert!(
        matches!(stream.connected(), Ok(true)),
        "a made stream stays made"
    );

    stream.write_all(b"\x04\x00ping").expect("the batch leaves");
    let mut got = Vec::new();
    let mut buf = [0u8; 16];
    for _ in 0..100 {
        if got.len() == 6 {
            break;
        }
        stream.wait_readable(100);
        if let Some(n) = stream.try_read(&mut buf).expect("a read") {
            assert_ne!(n, 0, "the peer ended the session early");
            got.extend_from_slice(&buf[..n]);
        }
    }
    assert_eq!(got, [4, 0, b'p', b'i', b'n', b'g']);
    stream.shutdown();
    assert_eq!(served.ended().expect("served"), None);
}

/// A port nobody listens on, whose refusal the stack below answers at an ask, as a host's connect
/// begun without waiting is refused: the ask fails as the connection's error and the stream is
/// never made.
#[test]
fn a_begun_dial_to_a_closed_port_is_refused() {
    let _library = library();
    let network = Network::new();
    let authority = Authority::new();

    let mut stream = chain_dial(&network, &authority)
        .dial_started(at(1))
        .expect("the dial begins");
    let (answer, asks) = ask_until_answered(&network, &mut stream);
    assert_eq!(answer, Err(TlsStreamError::Transport(ConnectRefused)));
    assert_eq!(asks, 1, "refused at the ask that found it");
}

/// A server whose chain the dial's roots do not vouch for: the handshake fails at an ask, as the
/// channel's own error and not the connection's.
#[test]
fn a_begun_dial_to_a_server_it_does_not_trust_fails_its_handshake() {
    let _library = library();
    let network = Network::new();
    let authority = Authority::new();
    let stranger = Authority::new().issue(ExtendedKeyUsagePurpose::ServerAuth);
    let served = network.serve(server_config(&stranger, None));

    let mut stream = chain_dial(&network, &authority)
        .dial_started(at(served.port))
        .expect("the dial begins");
    let (answer, _) = ask_until_answered(&network, &mut stream);
    assert!(
        matches!(answer, Err(TlsStreamError::Tls(_))),
        "the chain does not verify: {answer:?}"
    );
    drop(stream);
    assert!(served.ended().is_err(), "the server saw the handshake end");
}

/// A server that refuses this end's certificate and closes, its alert come before this end is done
/// writing. The handshake whose write finds it closed is refused by the alert, in a build that tells
/// a program why (`call-cause`); and a stream whose handshake was over here first, as TLS 1.3's is
/// before the server has read this end's last flight, reads the alert after the write that failed.
/// The CONTROL is a peer that is gone and said nothing: the stream below says why. Turned red by a
/// handshake that leaves unread what came before its write failed (`TlsStream::told_by_peer`), and
/// by a session that answers every call after a failed write as that write
/// (`csrc/wz_tls.c` @ `static int result(`).
#[test]
fn a_write_that_finds_the_peer_gone_is_told_by_its_alert() {
    let _library = library();
    let authority = Authority::new();
    let server = authority.issue(ExtendedKeyUsagePurpose::ServerAuth);
    let stranger = Authority::new().issue(ExtendedKeyUsagePurpose::ClientAuth);
    for own in [None, Some(&stranger)] {
        for in_handshake in [true, false] {
            let case = format!("own: {}, in handshake: {in_handshake}", own.is_some());
            let network = Network::new();
            let served = network.serve(server_config(&server, Some(&authority)));
            let dial = TlsDial::chain(
                network.dial(),
                ChainTrust {
                    identity: own.map(|own| &*Box::leak(Box::new(own.identity()))),
                    roots: Some(Box::leak(Box::new(
                        Trust::roots(&authority.root_pem(), Some(NOW_UNIX)).expect("the root"),
                    ))),
                    mutual: own.is_some(),
                    verify_name: false,
                },
            );
            let mut stream = dial.dial_started(at(served.port)).expect("the dial begins");
            if in_handshake {
                network.run_before_writes();
            }
            let alert = TlsStreamError::Tls(TlsError::Code(SSL_FATAL_ALERT_MESSAGE));
            let (answer, _) = ask_until_answered(&network, &mut stream);
            if in_handshake {
                let told = if tells_why() { alert } else { GONE };
                assert_eq!(answer, Err(told), "{case}");
                continue;
            }
            assert_eq!(answer, Ok(()), "{case}");
            network.run_before_writes();
            assert_eq!(stream.write(b"\x04\x00ping"), Err(GONE), "{case}");
            assert_eq!(stream.try_read(&mut [0; 16]), Err(alert), "{case}");
        }
    }

    for in_handshake in [true, false] {
        let network = Network::new();
        let served = network.serve(server_config(&server, None));
        let mut stream = chain_dial(&network, &authority)
            .dial_started(at(served.port))
            .expect("the dial begins");
        for _ in 0..2 {
            assert_eq!(
                stream.connected(),
                Ok(false),
                "the server's flight is to come"
            );
            network.turn();
        }
        if !in_handshake {
            assert_eq!(
                stream.connected(),
                Ok(true),
                "the server asks for no certificate"
            );
        }
        stream.below().shutdown();
        network.run_before_writes();
        if in_handshake {
            assert_eq!(stream.connected(), Err(GONE), "CONTROL: nothing was said");
        } else {
            assert_eq!(stream.write(b"\x04\x00ping"), Err(GONE), "CONTROL");
            let read = stream.try_read(&mut [0; 16]);
            assert!(read.is_ok(), "CONTROL: nothing was said: {read:?}");
        }
    }
}
