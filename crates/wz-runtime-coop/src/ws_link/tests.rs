// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

extern crate std;

use core::ffi::c_int;
use core::net::SocketAddr;
use std::collections::VecDeque;
use std::rc::Rc;
use std::vec::Vec;

use wz_session_core::link::{LinkEndpoints, LostCause};
use wz_session_core::reliability::Reliability;
use wz_session_core::ws_link::MASK_SEED_LEN;

use super::*;
use crate::link_storage::{RxRegion, TxRegion};
use crate::session_drive::{AfterUnit, LinkProto};
use crate::stream_link::{StreamFlow, StreamFraming, StreamSocket};

/// What the peer sent, in the pieces the stream cuts it into, and what the link wrote.
#[derive(Default)]
struct Wire {
    pieces: RefCell<VecDeque<Vec<u8>>>,
    writes: RefCell<Vec<Vec<u8>>>,
    /// How many bytes the writes take before the stream would block; `None` takes them all.
    takes: core::cell::Cell<Option<usize>>,
}

impl Wire {
    fn written(&self) -> Vec<u8> {
        self.writes.borrow().concat()
    }
}

struct Pipe(Rc<Wire>);

impl StreamSocket for Pipe {
    type Error = core::convert::Infallible;
    type Carried = crate::erased_socket::Present;

    fn lost_cause_of(error: &core::convert::Infallible) -> wz_session_core::link::LostCause {
        match *error {}
    }

    fn ends(&self) -> StreamEnds<'_> {
        StreamEnds::Ip {
            proto: LinkProto::Tcp,
            local: SocketAddr::from(([10, 0, 0, 2], 40_000)),
            peer: SocketAddr::from(([10, 0, 0, 1], 7447)),
        }
    }

    fn write(&self, bytes: &[u8]) -> Result<usize, Self::Error> {
        let taken = self
            .0
            .takes
            .get()
            .map_or(bytes.len(), |left| left.min(bytes.len()));
        if let Some(left) = self.0.takes.get() {
            self.0.takes.set(Some(left - taken));
        }
        self.0.writes.borrow_mut().push(bytes[..taken].to_vec());
        Ok(taken)
    }

    fn wait_readable(&self, _timeout_ms: c_int) {}

    fn try_read_by(
        &self,
        _right: crate::read_right::ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<usize>, Self::Error> {
        let mut pieces = self.0.pieces.borrow_mut();
        let Some(piece) = pieces.front_mut() else {
            return Ok(None);
        };
        let n = piece.len().min(buf.len());
        buf[..n].copy_from_slice(&piece[..n]);
        piece.drain(..n);
        if piece.is_empty() {
            pieces.pop_front();
        }
        Ok(Some(n))
    }

    fn shutdown(&self) {}
}

type Link = StreamFlow<crate::erased_socket::OneStream<Pipe>>;

fn open(framing: WsFraming) -> (Link, Rc<Wire>) {
    open_with(framing, 512)
}

/// [`open`] with a receive buffer of `rx_len` bytes.
fn open_with(framing: WsFraming, rx_len: usize) -> (Link, Rc<Wire>) {
    let wire = Rc::new(Wire::default());
    let link = StreamFlow::framed(
        Pipe(wire.clone()),
        RxRegion::own(std::vec![0u8; rx_len]),
        0,
        TxRegion::for_link(0, 300, 0),
        StreamFraming::Ws(framing),
    )
    .expect("the place holds the socket's type");
    (link, wire)
}

/// A frame of `opcode` with `payload` (shorter than 126 bytes), masked with `key` when given,
/// as a peer writes one.
fn frame(fin: bool, opcode: u8, payload: &[u8], key: Option<[u8; 4]>) -> Vec<u8> {
    let mut out = std::vec![(u8::from(fin) << 7) | opcode];
    let len = u8::try_from(payload.len()).expect("a short payload");
    match key {
        Some(key) => {
            out.push(0x80 | len);
            out.extend_from_slice(&key);
            let mut body = payload.to_vec();
            apply_mask(&mut body, key);
            out.extend_from_slice(&body);
        }
        None => {
            out.push(len);
            out.extend_from_slice(payload);
        }
    }
    out
}

/// The locator pair a reader of the link writes its ends as.
fn endpoints(link: &Link) -> Option<LinkEndpoints> {
    link.link_ends()?.endpoints().ok()
}

fn received(link: &Link) -> Option<Vec<u8>> {
    let mut got = None;
    link.recv_with(&mut |bytes| got = Some(bytes.to_vec()));
    got
}

const KEY: [u8; 4] = [0x37, 0xfa, 0x21, 0x3d];

/// A server lends the batch a client's masked BINARY message carries, unmasked, even when the
/// stream cuts the message anywhere, and writes nothing back. Turned red by a mask not taken off,
/// or a header read as part of the batch.
#[test]
fn a_server_lends_the_batch_of_a_masked_message() {
    let (link, wire) = open(WsFraming::server());
    let message = frame(true, OP_BINARY, b"batch", Some(KEY));
    let (head, tail) = message.split_at(3);
    wire.pieces.borrow_mut().push_back(head.to_vec());
    assert_eq!(received(&link), None, "half a header");
    wire.pieces.borrow_mut().push_back(tail.to_vec());
    assert_eq!(received(&link).as_deref(), Some(&b"batch"[..]));
    assert_eq!(received(&link), None);
    assert!(wire.written().is_empty());
    assert_eq!(link.lost(), None);
}

/// A link read ahead by a send that waits reads the peer's Close behind a client's mask, and takes
/// no masked byte for one: a batch whose first byte as masked is a Close's is input, handed over
/// after. A client reads its server's, which is masked by nothing. Turned red by a header read off
/// the stream's own bytes (`WsFraming::header`).
#[test]
fn a_close_read_ahead_is_read_behind_its_mask() {
    use wz_session_core::wire_const::T_MID_CLOSE;
    let ahead = |framing, key, body: &[u8]| {
        let (link, wire) = open(framing);
        wire.pieces
            .borrow_mut()
            .push_back(frame(true, OP_BINARY, body, key));
        (
            link.read_ahead(crate::session_drive::ReadBy::Sender),
            received(&link),
        )
    };
    let looks = [T_MID_CLOSE ^ KEY[0], 0];
    assert_eq!(
        ahead(WsFraming::server(), Some(KEY), &looks),
        (Some(true), Some(looks.to_vec()))
    );
    let close = [T_MID_CLOSE, 0];
    let client = || WsFraming::client(MaskKeys::seeded(&[7; MASK_SEED_LEN]));
    for (framing, key) in [(WsFraming::server(), Some(KEY)), (client(), None)] {
        assert_eq!(ahead(framing, key, &close).0, None, "masked by {key:?}");
    }
}

/// The frames of a fragmented message are joined into one batch where they lie, a Ping between
/// them answered with a Pong of its payload, which the link writes as soon as it writes again.
/// Turned red by a join that leaves a header inside the batch, or a Ping left unanswered.
#[test]
fn a_fragmented_message_is_one_batch_and_a_ping_is_answered() {
    let (link, wire) = open(WsFraming::server());
    let mut bytes = frame(false, OP_BINARY, b"ab", Some(KEY));
    bytes.extend(frame(true, OP_PING, b"hi", Some([9, 8, 7, 6])));
    bytes.extend(frame(false, OP_CONTINUATION, b"cd", Some([1, 2, 3, 4])));
    bytes.extend(frame(true, OP_CONTINUATION, b"e", Some(KEY)));
    wire.pieces.borrow_mut().push_back(bytes);
    assert_eq!(received(&link).as_deref(), Some(&b"abcde"[..]));
    assert!(link.owes_write(), "the Pong is owed");
    link.service();
    assert_eq!(wire.written(), [0x8A, 0x02, b'h', b'i']);
    assert!(!link.owes_write());
}

/// A Pong the stream took part of is finished before a frame handed over after it starts: the
/// frame waits whole behind the rest of the Pong, and the stream carries the Pong and then the
/// frame, each whole. Turned red by a write of what is owed that writes its frames before the
/// framing's unit it began (`control_begun` not asked), which puts the frame inside the Pong.
#[test]
fn a_frame_handed_over_behind_a_pong_begun_waits_for_its_rest() {
    let (link, wire) = open(WsFraming::server());
    let mut bytes = frame(true, OP_PING, b"hi", Some([9, 8, 7, 6]));
    bytes.extend(frame(true, OP_BINARY, b"in", Some(KEY)));
    wire.pieces.borrow_mut().push_back(bytes);
    assert_eq!(received(&link).as_deref(), Some(&b"in"[..]));
    assert!(link.owes_write(), "the Pong is owed");
    wire.takes.set(Some(2));
    link.service();
    assert_eq!(wire.written(), [0x8A, 0x02], "half the Pong");
    assert_eq!(
        link.send_blocking(b"out", Reliability::Reliable),
        wz_session_core::link::LinkSendOutcome::Sent
    );
    assert_eq!(
        wire.written(),
        [0x8A, 0x02],
        "the frame waits behind the Pong"
    );
    wire.takes.set(None);
    link.service();
    assert_eq!(
        wire.written(),
        [0x8A, 0x02, b'h', b'i', 0x82, 0x03, b'o', b'u', b't'],
        "the Pong whole, then the frame"
    );
    assert!(!link.owes_write());
    assert_eq!(link.lost(), None);
}

/// A batch the session keeps is lent again as it was: its bytes were unmasked once, and the second
/// receive does not unmask them again. Turned red by a framing that reads a kept batch afresh.
#[test]
fn a_kept_batch_is_lent_again_unchanged() {
    let (link, wire) = open(WsFraming::server());
    let mut bytes = frame(true, OP_BINARY, b"kept", Some(KEY));
    bytes.extend(frame(true, OP_BINARY, b"next", Some(KEY)));
    wire.pieces.borrow_mut().push_back(bytes);
    let mut first = Vec::new();
    link.recv_after(|bytes| {
        first = bytes.to_vec();
        AfterUnit::Keep
    });
    assert_eq!(first, b"kept");
    assert!(link.holds_input());
    assert_eq!(received(&link).as_deref(), Some(&b"kept"[..]));
    assert_eq!(received(&link).as_deref(), Some(&b"next"[..]));
}

/// A client masks every frame it writes with the next key of its ChaCha20 stream, the first
/// key the keystream's first four bytes (RFC 8439 appendix A.1, an all-zero key), and a server
/// writes its frames unmasked, a batch of 126 bytes or more behind a 16-bit length. Turned red by
/// a frame sent unmasked from a client, or two frames masked with one key.
#[test]
fn a_client_masks_each_frame_with_a_fresh_key_and_a_server_does_not() {
    let (client, wire) = open(WsFraming::client(MaskKeys::seeded(&[0; MASK_SEED_LEN])));
    assert_eq!(
        client.send_blocking(&[1, 2, 3], Reliability::Reliable),
        wz_session_core::link::LinkSendOutcome::Sent
    );
    let first = [0x76, 0xb8, 0xe0, 0xad];
    let mut masked = std::vec![1u8, 2, 3];
    apply_mask(&mut masked, first);
    let mut expected = std::vec![0x82, 0x83];
    expected.extend_from_slice(&first);
    expected.extend_from_slice(&masked);
    assert_eq!(wire.written(), expected);
    wire.writes.borrow_mut().clear();
    assert_eq!(
        client.send_blocking(&[1, 2, 3], Reliability::Reliable),
        wz_session_core::link::LinkSendOutcome::Sent
    );
    let second = wire.written();
    assert_eq!(second.get(..2), Some(&[0x82, 0x83][..]));
    assert_ne!(second.get(2..6), Some(&first[..]), "a fresh key");

    let (server, wire) = open(WsFraming::server());
    let batch = [7u8; 200];
    assert_eq!(
        server.send_blocking(&batch, Reliability::Reliable),
        wz_session_core::link::LinkSendOutcome::Sent
    );
    let written = wire.written();
    assert_eq!(written.get(..4), Some(&[0x82, 126, 0, 200][..]));
    assert_eq!(written.get(4..), Some(&batch[..]));
}

/// A batch is sealed where it lies as one BINARY message: a server writes the head alone in the
/// room in front of it, a client the head with the next key of its stream and the batch masked by
/// that key; a batch with no room for its head, or past the MTU, is refused before a byte of it
/// changes. Turned red by a seal that masks before it checks the room, or writes a head other
/// than `write_head`'s.
#[test]
fn a_batch_is_sealed_where_it_lies_as_one_binary_message() {
    let batch = *b"hello";
    let mut head = [0u8; MAX_HEAD_LEN];

    let server = WsFraming::server();
    let mut slot = [0u8; WS_HEADROOM + 5];
    slot[WS_HEADROOM..].copy_from_slice(&batch);
    let from = server
        .seal(&mut slot, WS_HEADROOM)
        .expect("room for the head");
    let head_len = write_head(&mut head, OP_BINARY, batch.len(), None);
    assert_eq!(from, WS_HEADROOM - head_len);
    assert_eq!(&slot[from..WS_HEADROOM], &head[..head_len]);
    assert_eq!(&slot[WS_HEADROOM..], &batch);

    let client = WsFraming::client(MaskKeys::seeded(&[0; MASK_SEED_LEN]));
    let key = MaskKeys::seeded(&[0; MASK_SEED_LEN]).next_key();
    let mut slot = [0u8; WS_HEADROOM + 5];
    slot[WS_HEADROOM..].copy_from_slice(&batch);
    let from = client
        .seal(&mut slot, WS_HEADROOM)
        .expect("room for the head");
    let head_len = write_head(&mut head, OP_BINARY, batch.len(), Some(key));
    assert_eq!(from, WS_HEADROOM - head_len);
    assert_eq!(&slot[from..WS_HEADROOM], &head[..head_len]);
    let mut masked = batch;
    apply_mask(&mut masked, key);
    assert_eq!(&slot[WS_HEADROOM..], &masked);

    let mut short = [0u8; 3 + 5];
    short[3..].copy_from_slice(&batch);
    assert_eq!(
        client.seal(&mut short, 3),
        None,
        "no room for a masked head"
    );
    assert_eq!(&short[3..], &batch);
    assert_eq!(
        server.seal(&mut [0u8; 4], 5),
        None,
        "a start past the bytes"
    );
    let mut past = std::vec![0u8; WS_HEADROOM + WS_MTU + 1];
    assert_eq!(server.seal(&mut past, WS_HEADROOM), None);
}

/// What the link reports of itself: a WebSocket's ends, no length in the batch, a batch bounded
/// by the slot less the header room and by zenoh's WebSocket MTU. Turned red by a link that
/// names itself `tcp/` or asks the session for a length.
#[test]
fn the_link_names_itself_a_websocket_and_frames_no_length() {
    let (link, _wire) = open(WsFraming::server());
    assert!(!link.batch_length_prefixed());
    assert_eq!(link.link_mtu(), 300 - 8);
    assert_eq!(link.link_rx_capacity(), 512 - MAX_HEAD_LEN);
    let ends = endpoints(&link).expect("both ends");
    assert_eq!(ends.dst.as_str(), "ws/10.0.0.1:7447");
    assert_eq!(ends.src.as_str(), "ws/10.0.0.2:40000");
    assert_eq!(WsFraming::mtu(100_000), WS_MTU);
}

/// The link ends on what zenoh's link ends on, and on what RFC 6455 tells an end to fail: a Close
/// (answered with a Close of the status it named first), the peer's own end; and a Text message, a
/// frame masked the wrong way for its end, a reserved opcode, each refused by this end
/// (`LostCause::Unreadable`), which its session may tell the peer. Turned red by a link that
/// reads on past any of them, or by a refusal of this end's answered `Front::Closed`, which
/// reads as the peer's end.
#[test]
fn the_link_ends_on_a_close_a_text_message_or_a_frame_masked_the_wrong_way() {
    let (link, wire) = open(WsFraming::server());
    wire.pieces
        .borrow_mut()
        .push_back(frame(true, OP_CLOSE, &[0x03, 0xE9], Some(KEY)));
    assert_eq!(received(&link), None);
    assert_eq!(link.lost(), Some(LostCause::PeerClosed));
    assert_eq!(wire.written(), [0x88, 0x02, 0x03, 0xE9]);

    for bytes in [
        frame(true, wz_session_core::ws_link::OP_TEXT, b"x", Some(KEY)),
        frame(true, OP_BINARY, b"unmasked", None),
        frame(true, 0x3, b"", Some(KEY)),
    ] {
        let (link, wire) = open(WsFraming::server());
        wire.pieces.borrow_mut().push_back(bytes);
        assert_eq!(received(&link), None);
        assert_eq!(link.lost(), Some(LostCause::Unreadable));
    }

    let (client, wire) = open(WsFraming::client(MaskKeys::seeded(&[0; MASK_SEED_LEN])));
    wire.pieces
        .borrow_mut()
        .push_back(frame(true, OP_BINARY, b"masked", Some(KEY)));
    assert_eq!(received(&client), None);
    assert_eq!(client.lost(), Some(LostCause::Unreadable));
}

/// A link that closes writes a Close of status 1000 behind what it owed, as zenoh's link closes
/// its WebSocket. Turned red by a close that ends the connection with no Close frame.
#[test]
fn a_closing_link_writes_a_close_frame() {
    let (link, wire) = open(WsFraming::server());
    link.close(wz_session_core::link::CloseWait::Room);
    assert_eq!(wire.written(), [0x88, 0x02, 0x03, 0xE8]);
}

/// An InitSyn whose authentication extension of 100 bytes a session that runs none passes over,
/// and the message as the session is handed it, without it.
#[cfg(feature = "handshake-sieve")]
fn init_syn_with_auth() -> (Vec<u8>, Vec<u8>) {
    let head = [0xc1, 0x09, 0x32, 1, 2, 3, 4, 0x2a, 0x40, 0x00];
    let patch = [0x27, 1];
    let mut auth = std::vec![0xc3, 100];
    auth.resize(102, 0x5a);
    (
        [&head[..], &auth, &patch].concat(),
        [&head[..], &patch].concat(),
    )
}

/// A handshake message longer than the server's buffer, in three frames with a Ping between the
/// first two, each masked with a key of its own, is read through: the session is handed it
/// without the extension it does not run, the Ping is answered, and the message behind it is
/// read, whether the stream hands it over at once or a byte at a time. Turned red by a frame's
/// head left among the message's bytes, a key not changed at a frame's head, or a control frame
/// inside the message read as part of it.
#[cfg(feature = "handshake-sieve")]
#[test]
fn a_long_handshake_in_frames_with_a_ping_between_is_read_through() {
    let (message, without) = init_syn_with_auth();
    let mut stream = frame(false, OP_BINARY, &message[..40], Some(KEY));
    stream.extend(frame(true, OP_PING, b"hi", Some([9, 8, 7, 6])));
    stream.extend(frame(
        false,
        OP_CONTINUATION,
        &message[40..90],
        Some([1, 2, 3, 4]),
    ));
    stream.extend(frame(true, OP_CONTINUATION, &message[90..], Some(KEY)));
    stream.extend(frame(true, OP_BINARY, b"next", Some(KEY)));
    for piece in [stream.len(), 1] {
        let (link, wire) = open_with(WsFraming::server(), 40);
        for part in stream.chunks(piece) {
            wire.pieces.borrow_mut().push_back(part.to_vec());
        }
        assert_eq!(received(&link), Some(without.clone()), "pieces of {piece}");
        assert!(link.owes_write(), "the Pong is owed");
        assert_eq!(received(&link).as_deref(), Some(&b"next"[..]));
        link.service();
        assert_eq!(wire.written(), [0x8A, 0x02, b'h', b'i']);
        assert_eq!(link.lost(), None, "pieces of {piece}");
    }
}

/// A message longer than the buffer that is no handshake message ends the link by this end's
/// refusal, as one that is a Text message does; one that carries a Close among its frames ends it
/// as the peer's end. The CONTROL is the handshake message, read through. Turned red by a reading
/// that hands on what is no handshake message, reads past a Close, or tells the two ends apart
/// otherwise.
#[cfg(feature = "handshake-sieve")]
#[test]
fn a_long_message_that_is_no_handshake_ends_the_link() {
    let (message, _) = init_syn_with_auth();
    let (link, wire) = open_with(WsFraming::server(), 40);
    wire.pieces
        .borrow_mut()
        .push_back(frame(true, OP_BINARY, &message, Some(KEY)));
    assert!(received(&link).is_some(), "CONTROL");
    let mut closed = frame(false, OP_BINARY, &message[..60], Some(KEY));
    closed.extend(frame(true, OP_CLOSE, &[0x03, 0xE8], Some(KEY)));
    closed.extend(frame(true, OP_CONTINUATION, &message[60..], Some(KEY)));
    for (refused, cause) in [
        (
            frame(true, OP_BINARY, &[0x05; 100], Some(KEY)),
            LostCause::Unreadable,
        ),
        (
            frame(true, wz_session_core::ws_link::OP_TEXT, &message, Some(KEY)),
            LostCause::Unreadable,
        ),
        (closed, LostCause::PeerClosed),
    ] {
        let (link, wire) = open_with(WsFraming::server(), 40);
        wire.pieces.borrow_mut().push_back(refused);
        assert_eq!(received(&link), None);
        assert_eq!(link.lost(), Some(cause));
    }
}
