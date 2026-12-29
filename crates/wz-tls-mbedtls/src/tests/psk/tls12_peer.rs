// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session of a key that takes TLS 1.2 against a peer that speaks no TLS 1.3, made over another
//! implementation (`wz_host_test_support::tls12_peer`), the two turned in one thread over the pipe of
//! these tests.

use std::io::{self, Read, Write};

use wz_host_test_support::tls12_peer::Tls12Peer;

use super::*;

/// The identity both ends name [`KEY`] by.
const IDENTITY: &[u8] = b"wz-node";
/// The end of the random of a server that speaks TLS 1.3 and answers on TLS 1.2 (RFC 8446 section
/// 4.1.3).
const DOWNGRADED: &[u8; 8] = b"DOWNGRD\x01";

/// One direction of the pipe as the peer reads or writes it: what the session has not sent is the
/// stream's end, so a message it owes fails the call that asks for it.
struct Pipe<'a>(&'a Ring);

impl Read for Pipe<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.bytes.borrow_mut().read(buf)
    }
}

impl Write for Pipe<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.bytes.borrow_mut().write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

type Peer<'a> = Tls12Peer<Pipe<'a>, Pipe<'a>>;

/// The peer at the other side of the pipe from `end`, the session's.
fn peer_of<'a>(end: &End<'a>) -> Peer<'a> {
    Tls12Peer::new(&KEY, IDENTITY, Pipe(end.out), Pipe(end.inn))
}

/// Data crosses both ways between `session`, whose handshake is done, and `peer`.
fn carry<'a>(session: &mut Session<'_, End<'a>>, end: &End<'a>, peer: &mut Peer<'a>) {
    assert_eq!(
        session.suite().and_then(|suite| suite.to_str().ok()),
        Some("TLS-PSK-WITH-AES-128-GCM-SHA256")
    );
    let mut buf = [0u8; 64];
    peer.write(b"there").unwrap();
    assert_eq!(session.read(end, &mut buf), Ok(Step::Done(5)));
    assert_eq!(&buf[..5], b"there");
    assert_eq!(session.write(end, b"back"), Ok(Step::Done(4)));
    assert_eq!(peer.read().unwrap(), b"back");
}

/// A listener that takes TLS 1.2 meets a dial that speaks no other, and carries data both ways; its
/// answer tells that it speaks TLS 1.3, by which a dial that does too would end the handshake.
/// Turned red by `FromTls12` not reaching the session's least version (`conf_stream_psk`).
#[test]
fn a_listener_that_takes_tls12_meets_a_dial_of_tls12_alone() {
    let _library = library();
    let psk = Psk::new(&KEY, IDENTITY).unwrap();
    let (to_server, to_client) = (Ring::default(), Ring::default());
    let end = End {
        out: &to_client,
        inn: &to_server,
    };
    let mut peer = peer_of(&end);
    let mut server = Session::open_psk(Role::Server, &psk, PskVersions::FromTls12).unwrap();
    peer.ask().unwrap();
    assert_eq!(server.handshake(&end), Ok(Step::Wait(Want::Read)));
    peer.exchange().unwrap();
    assert_eq!(&peer.server_random[24..], DOWNGRADED);
    assert_eq!(server.handshake(&end), Ok(Step::Done(())));
    peer.finished().unwrap();
    carry(&mut server, &end, &mut peer);
}

/// How a listener that takes TLS 1.2 ends the handshake of a peer of `key` named `identity`: its
/// error, and what it sent after its hello.
fn refusal_of(key: &[u8], identity: &[u8]) -> (Result<Step<()>, TlsError>, Vec<u8>) {
    let psk = Psk::new(&KEY, IDENTITY).unwrap();
    let (to_server, to_client) = (Ring::default(), Ring::default());
    let end = End {
        out: &to_client,
        inn: &to_server,
    };
    let mut peer = Tls12Peer::new(key, identity, Pipe(end.out), Pipe(end.inn));
    let mut server =
        Session::<End<'_>>::open_psk(Role::Server, &psk, PskVersions::FromTls12).unwrap();
    peer.ask().unwrap();
    assert_eq!(server.handshake(&end), Ok(Step::Wait(Want::Read)));
    peer.exchange().unwrap();
    let ended = server.handshake(&end);
    let sent = to_client.bytes.borrow().iter().copied().collect();
    (ended, sent)
}

/// On TLS 1.2 too a peer of a name the listener does not know is refused as one of another key is,
/// at the peer's Finished with the same answer (RFC 4279 section 2). Turned red by a listener that
/// answers the name (`psk_named` in `csrc/wz_tls.c`).
#[test]
fn on_tls12_a_name_the_listener_does_not_know_is_refused_as_another_key_is() {
    let _library = library();
    let another_key = refusal_of(b"fedcba9876543210", IDENTITY);
    assert!(another_key.0.is_err());
    for name in [&b"wz-nodf"[..], b"a name of another length"] {
        assert_eq!(refusal_of(&KEY, name), another_key, "{name:?}");
    }
}

/// What a dial that takes `versions` comes to against a listener that answers on TLS 1.2 with a
/// random that ends in `tail`: met, its data carried both ways, or the dial's own error.
fn dial_of_a_tls12_listener(versions: PskVersions, tail: &[u8; 8]) -> Result<(), TlsError> {
    let psk = Psk::new(&KEY, IDENTITY).unwrap();
    let (to_server, to_client) = (Ring::default(), Ring::default());
    let end = End {
        out: &to_server,
        inn: &to_client,
    };
    let mut peer = peer_of(&end);
    peer.server_random[24..].copy_from_slice(tail);
    let mut client = Session::open_psk(Role::Client, &psk, versions).unwrap();
    assert_eq!(client.handshake(&end), Ok(Step::Wait(Want::Read)));
    peer.answer_hello().unwrap();
    client.handshake(&end)?;
    peer.finish_answer().unwrap();
    assert_eq!(client.handshake(&end), Ok(Step::Done(())));
    carry(&mut client, &end, &mut peer);
    Ok(())
}

/// A dial that takes TLS 1.2 meets a listener that speaks no other, and one that takes TLS 1.3
/// alone ends the handshake at its answer. Turned red by `FromTls12` not reaching the session's
/// least version, or by a session that takes TLS 1.2 unasked (`conf_stream_psk`).
#[test]
fn a_dial_meets_a_listener_of_tls12_alone_only_when_it_takes_tls12() {
    let _library = library();
    assert_eq!(
        dial_of_a_tls12_listener(PskVersions::FromTls12, &[0xa5; 8]),
        Ok(())
    );
    assert!(dial_of_a_tls12_listener(PskVersions::Tls13, &[0xa5; 8]).is_err());
}

/// A dial that takes TLS 1.2 ends the handshake with a listener that answers on it and tells that it
/// speaks TLS 1.3: whoever stands between two such ends brings them to TLS 1.2 by no change of a
/// hello. The CONTROL is the test above, whose listener tells nothing. Turned red by a dial that
/// offers TLS 1.2 alone, to which that random means nothing (`conf_stream_psk`).
#[test]
fn a_dial_that_takes_tls12_is_not_brought_down_to_it_by_a_listener_of_tls13() {
    let _library = library();
    assert!(dial_of_a_tls12_listener(PskVersions::FromTls12, DOWNGRADED).is_err());
}
