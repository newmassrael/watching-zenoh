// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

extern crate std;

use core::cell::{Cell, RefCell};
use core::ffi::c_int;
use core::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::collections::VecDeque;
use std::rc::Rc;
use std::vec::Vec;

use wz_session_core::byte_cells::ByteCells;
use wz_session_core::entropy::EntropyUnavailable;
use wz_session_core::link::{
    BoxedLinkDriver, LinkCause, LinkCauseKind, LinkEndsText, LinkSendOutcome, LostCause,
};
use wz_session_core::reliability::Reliability;
use wz_session_core::ws_link::{
    accept_value, client_key, read_request, write_request, write_response, RequestRead,
};

use super::*;
use crate::session_drive::{LinkProto, SessionDatagramLink};
use crate::stream_link::{NoDial, NoStream, StreamEnds, Taken};
use crate::udp_link::{NoDatagram, SERVICE_WAIT_MS};

/// The test's clock, which a wait for input moves on by the time it waited.
type Clock = Rc<Cell<u64>>;

/// One TCP connection of the test: what its peer sent and the link has still to read, and what
/// the link wrote.
struct Net {
    inbox: RefCell<VecDeque<u8>>,
    /// Whether the peer's stream ends behind what it sent.
    ended: Cell<bool>,
    outbox: RefCell<Vec<u8>>,
    clock: Clock,
    /// Whether a connection begun over it is never answered.
    silent: Cell<bool>,
    /// How long the last such connection was waited for, in microseconds.
    waited_us: Cell<Option<u64>>,
}

impl Net {
    fn new(clock: &Clock) -> Rc<Self> {
        Rc::new(Self {
            inbox: RefCell::new(VecDeque::new()),
            ended: Cell::new(false),
            outbox: RefCell::new(Vec::new()),
            clock: Rc::clone(clock),
            silent: Cell::new(false),
            waited_us: Cell::new(None),
        })
    }

    fn send(&self, bytes: &[u8]) {
        self.inbox.borrow_mut().extend(bytes.iter().copied());
    }

    fn written(&self) -> Vec<u8> {
        self.outbox.borrow().clone()
    }
}

/// The end of a connection to `peer` over `Net`.
struct Conn(Rc<Net>, SocketAddr);

impl StreamSocket for Conn {
    type Error = ();
    type Carried = crate::erased_socket::Present;

    fn lost_cause_of(_: &()) -> wz_session_core::link::LostCause {
        wz_session_core::link::LostCause::OsError(0)
    }

    fn ends(&self) -> StreamEnds<'_> {
        StreamEnds::Ip {
            proto: LinkProto::Tcp,
            local: SocketAddr::from(([10, 0, 0, 2], 40_002)),
            peer: self.1,
        }
    }

    fn write(&self, bytes: &[u8]) -> Result<usize, ()> {
        self.0.outbox.borrow_mut().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn connected(&mut self) -> Result<bool, ()> {
        Ok(!self.0.silent.get())
    }

    fn wait_opening(&self, timeout_us: u64) -> u64 {
        self.0.waited_us.set(Some(timeout_us));
        timeout_us
    }

    fn wait_readable(&self, timeout_ms: c_int) {
        let waited = u64::try_from(timeout_ms).unwrap_or(0) * 1_000;
        self.0.clock.set(self.0.clock.get() + waited);
    }

    fn try_read_by(
        &self,
        _right: crate::read_right::ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<usize>, ()> {
        let mut inbox = self.0.inbox.borrow_mut();
        if inbox.is_empty() {
            return Ok(self.0.ended.get().then_some(0));
        }
        let read = buf.len().min(inbox.len());
        for (slot, byte) in buf.iter_mut().zip(inbox.drain(..read)) {
            *slot = byte;
        }
        Ok(Some(read))
    }

    fn shutdown(&self) {}
}

/// A dial whose every connection is `net`, but one to [`REFUSING`]; `V6` false is a stack with
/// no IPv6.
#[derive(Clone)]
struct Dial<const V6: bool = true>(Rc<Net>);

const REFUSING: u16 = 9;

impl<const V6: bool> StreamDial for Dial<V6> {
    type Stream = Conn;

    const IPV6: bool = V6;

    fn dial(&self, to: SocketAddr) -> Result<Conn, LinkOpenError> {
        if to.port() == REFUSING {
            return Err(LinkOpenError::Refused);
        }
        Ok(Conn(Rc::clone(&self.0), to))
    }
}

/// The connections waiting on a port, in order.
struct Port(Rc<RefCell<VecDeque<Conn>>>);

impl StreamListen for Port {
    type Stream = Conn;

    fn local(&self) -> SocketAddr {
        SocketAddr::from(([0, 0, 0, 0], 7447))
    }

    fn accept(&self, into: &mut Option<Conn>) -> Taken {
        match self.0.borrow_mut().pop_front() {
            Some(conn) => {
                *into = Some(conn);
                Taken::Link
            }
            None => Taken::Nothing,
        }
    }
}

/// The stack's clock and entropy: every byte of entropy is zero, so a client's key is known.
#[derive(Clone)]
struct Source(Clock);

impl WsSource for Source {
    fn now_us(&self) -> u64 {
        self.0.get()
    }

    fn fill_entropy(&self, out: &mut [u8]) -> Result<(), EntropyUnavailable> {
        out.fill(0);
        Ok(())
    }
}

const ROUTER: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1)), 7447);

const NODE: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 2));

/// The key a dial of [`Source`] writes in its request.
fn zero_key() -> [u8; wz_session_core::ws_link::KEY_LEN] {
    client_key(&[0; 16])
}

/// The server's answer to a request made with `key`.
fn upgrade_answer(key: &[u8; wz_session_core::ws_link::KEY_LEN]) -> Vec<u8> {
    let mut answer = [0u8; 256];
    let len = write_response(&mut answer, &accept_value(key)).expect("room");
    answer[..len].to_vec()
}

/// A client's opening request to `ROUTER`.
fn upgrade_request() -> Vec<u8> {
    let mut request = [0u8; 256];
    let len =
        write_request(&mut request, None, ROUTER, &client_key(b"the sample nonce")).expect("room");
    request[..len].to_vec()
}

/// The batch `link` hands over next, if any.
fn received<D: SessionDatagramLink>(link: &D) -> Option<Vec<u8>> {
    let mut got = None;
    link.recv_with(&mut |bytes| got = Some(bytes.to_vec()));
    got
}

type Link = IpDriverOf<NoDatagram, Dial>;

static DIAL_RX: ByteCells<512, 1> = ByteCells::new();
static DIAL_TX: ByteCells<64, 1> = ByteCells::new();

/// The length of the opening request at the front of `written`.
fn request_len(written: &[u8]) -> usize {
    match read_request(written) {
        RequestRead::Upgrade { head_len, .. } => head_len,
        _ => panic!("the dial wrote the opening request"),
    }
}

/// A dial connects, writes the opening request and makes the link at once, without waiting on the
/// stack's clock; the link reads the server's answer on its turns, in as many pieces as it comes,
/// and hands over what followed its head as its first batch. What the session hands it before the
/// answer is owed, no reason to wait for room, and written behind the request once the answer
/// upgraded the connection. Turned red by a dial that waits for the answer, a link that writes a
/// frame before it, or one that loses the bytes behind the head.
#[test]
fn a_ws_dial_returns_at_once_and_its_link_reads_the_upgrade_on_its_turns() {
    let clock = Clock::default();
    let net = Net::new(&clock);
    let mut stack =
        IpStack::<NoDatagram, Dial>::new(NODE, &DIAL_RX, &DIAL_TX, Dial(Rc::clone(&net)))
            .with_ws(Source(Rc::clone(&clock)));
    let link: Link = stack
        .bind(Locator::ws(ROUTER))
        .expect("the connection was taken");
    assert_eq!(clock.get(), 0, "the dial waited for nothing");
    assert!(
        matches!(&link, LinkBody::Flow(flow) if !flow.is_datagram())
            && !link.batch_length_prefixed(),
        "a stream link under a WebSocket's framing"
    );
    let request = request_len(&net.written());
    assert_eq!(net.written().len(), request, "the request alone");
    let ends = link.link_endpoints().expect("a connection knows both ends");
    assert_eq!(ends.dst.as_str(), "ws/10.0.0.1:7447");

    assert_eq!(received(&link), None, "no answer yet");
    assert_eq!(
        link.send_blocking(&[9], Reliability::Reliable),
        LinkSendOutcome::Sent
    );
    assert_eq!(
        net.written().len(),
        request,
        "the frame waits for the answer"
    );
    assert!(!link.owes_write(), "what it owes waits for input, not room");
    assert_eq!(link.lost(), None);

    let answer = upgrade_answer(&zero_key());
    let (front, rest) = answer.split_at(answer.len() / 2);
    net.send(front);
    assert_eq!(received(&link), None, "half an answer upgrades nothing");
    assert_eq!(net.written().len(), request);
    net.send(rest);
    net.send(&[0x82, 0x03, 1, 2, 3]);
    assert_eq!(received(&link), Some(std::vec![1, 2, 3]));
    // The frame of [9], masked with the first key of an all-zero seed's stream.
    assert_eq!(
        net.written().get(request..),
        Some(&[0x82, 0x81, 0x76, 0xb8, 0xe0, 0xad, 9 ^ 0x76][..]),
        "the owed frame followed the request"
    );
    assert!(!link.owes_write());
    assert_eq!(link.lost(), None);
    assert_eq!(DIAL_RX.in_use(), 1);
    assert_eq!(DIAL_TX.in_use(), 1);
}

static NAMED_RX: ByteCells<512, 1> = ByteCells::new();
static NAMED_TX: ByteCells<64, 1> = ByteCells::new();

/// A dial of an address a host name resolved to names the host its endpoint writes in its request.
/// Turned red by a slot stack that writes the address it dials (`WsStack::bind_initiator_in_for`
/// handing the request no endpoint).
#[test]
fn a_ws_dial_names_the_host_its_endpoint_writes() {
    let clock = Clock::default();
    let net = Net::new(&clock);
    let mut stack =
        IpStack::<NoDatagram, Dial>::new(NODE, &NAMED_RX, &NAMED_TX, Dial(Rc::clone(&net)))
            .with_ws(Source(Rc::clone(&clock)));
    let mut place = MaybeUninit::uninit();
    stack
        .bind_in_for(
            Locator::ws(ROUTER),
            DialPeer::of("ws/router.example:7447"),
            &mut place,
        )
        .expect("the connection was taken");
    // SAFETY: `bind_in_for` answered `Ok`, so it wrote the place.
    let link: Link = unsafe { place.assume_init() };
    let written = net.written();
    assert!(written.starts_with(b"GET / HTTP/1.1\r\nHost: router.example:7447\r\n"));
    assert_eq!(request_len(&written), written.len(), "the request alone");
    drop(link);
}

static HELD_RX: ByteCells<512, 1> = ByteCells::new();
static HELD_TX: ByteCells<64, 1> = ByteCells::new();

/// A `ws/` dial waits for its connection no longer than its dialler gave a link to open
/// (`Bind::hold_dials_to`), refused then for the time run out and its buffers back, and has no bound
/// where it was given none. Turned red by a `ws/` dial that waits for its stream with another bound
/// than the one its stack was told (`made_within`), or one refused with another cause.
#[test]
fn a_ws_dial_is_held_to_the_time_its_dialler_gives() {
    let clock = Clock::default();
    let net = Net::new(&clock);
    net.silent.set(true);
    let mut stack =
        IpStack::<NoDatagram, Dial>::new(NODE, &HELD_RX, &HELD_TX, Dial(Rc::clone(&net)))
            .with_ws(Source(Rc::clone(&clock)));
    let mut waited = || {
        let made: Result<Link, _> = stack.bind(Locator::ws(ROUTER));
        // Told by its kind, in a build that keeps one (`call-cause`).
        let run_out = LinkOpenError::Refused.told_by(|| LinkCause::new(LinkCauseKind::Timeout, 0));
        assert_eq!(made.err(), Some(run_out));
        stack.hold_dials_to(2_500);
        net.waited_us.take()
    };
    assert_eq!(waited(), Some(u64::MAX), "told nothing: no bound");
    assert_eq!(waited(), Some(2_500_000));
    assert_eq!((HELD_RX.in_use(), HELD_TX.in_use()), (0, 0));
}

static REFUSED_RX: ByteCells<512, 1> = ByteCells::new();
static REFUSED_TX: ByteCells<64, 1> = ByteCells::new();

static LONG_RX: ByteCells<512, 1> = ByteCells::new();
static LONG_TX: ByteCells<64, 1> = ByteCells::new();

/// An answer longer than the receive buffer ends the link by this end's refusal
/// (`LostCause::Unreadable`), which its session may tell the server, and not as the server's end;
/// its buffers go back with it. Turned red by `StreamFlow::open` ending such a link as
/// `LostCause::PeerClosed`.
#[test]
fn an_answer_longer_than_the_buffer_ends_the_link_as_this_ends_refusal() {
    let clock = Clock::default();
    let net = Net::new(&clock);
    net.send(b"HTTP/1.1 101 Switching Protocols\r\nX-Pad: ");
    net.send(&[b'a'; 600]);
    let mut stack =
        IpStack::<NoDatagram, Dial>::new(NODE, &LONG_RX, &LONG_TX, Dial(Rc::clone(&net)))
            .with_ws(Source(Rc::clone(&clock)));
    let link: Link = stack
        .bind(Locator::ws(ROUTER))
        .expect("the connection was taken");
    assert_eq!(received(&link), None);
    assert_eq!(link.lost(), Some(LostCause::Unreadable));
    drop(link);
    assert_eq!(LONG_RX.in_use(), 0);
    assert_eq!(LONG_TX.in_use(), 0);
}

/// A server that answers with anything but the upgrade ends the link at its first read: nothing
/// is handed over, nothing it was handed is written, and its buffers go back with it; the end is told
/// as the answer refused in a build that names it. Turned red by a link that takes any answer as an
/// upgrade, or by the refused answer told as the server's end of its stream (`StreamFlow::open`).
#[test]
fn a_server_that_refuses_the_upgrade_ends_the_link_and_its_buffers_go_back() {
    let clock = Clock::default();
    let net = Net::new(&clock);
    net.send(b"HTTP/1.1 400 Bad Request\r\n\r\n");
    let mut stack =
        IpStack::<NoDatagram, Dial>::new(NODE, &REFUSED_RX, &REFUSED_TX, Dial(Rc::clone(&net)))
            .with_ws(Source(Rc::clone(&clock)));
    let link: Link = stack
        .bind(Locator::ws(ROUTER))
        .expect("the connection was taken");
    let request = request_len(&net.written());
    assert_eq!(received(&link), None);
    assert_eq!(
        link.lost(),
        Some(LostCause::found(
            wz_session_core::link::LinkCauseKind::AnswerRefused,
            LostCause::PeerClosed
        ))
    );
    assert!(matches!(
        link.send_blocking(&[9], Reliability::Reliable),
        LinkSendOutcome::Dropped(_)
    ));
    assert_eq!(net.written().len(), request, "nothing behind the request");
    drop(link);
    assert_eq!(REFUSED_RX.in_use(), 0);
    assert_eq!(REFUSED_TX.in_use(), 0);
}

static CUT_RX: ByteCells<512, 1> = ByteCells::new();
static CUT_TX: ByteCells<64, 1> = ByteCells::new();

/// A server whose stream ends inside its answer ends the link inside a frame, in a build that tells
/// it, and one that ends before it answered as the server's end. Turned red by `StreamFlow::open`
/// handing `UnitPart::NONE` where it holds part of the answer.
#[test]
fn a_server_that_ends_inside_its_answer_is_told_apart_from_one_that_answers_nothing() {
    for answered in [&b"HTTP/1.1 101 Swit"[..], b""] {
        let clock = Clock::default();
        let net = Net::new(&clock);
        net.send(answered);
        net.ended.set(true);
        let mut stack =
            IpStack::<NoDatagram, Dial>::new(NODE, &CUT_RX, &CUT_TX, Dial(Rc::clone(&net)))
                .with_ws(Source(Rc::clone(&clock)));
        let link: Link = stack
            .bind(Locator::ws(ROUTER))
            .expect("the connection was taken");
        assert_eq!(received(&link), None);
        let part = wz_session_core::link::UnitPart::held(answered.len());
        assert_eq!(link.lost(), Some(LostCause::PeerClosed.inside(part)));
    }
}

static SILENT_RX: ByteCells<512, 1> = ByteCells::new();
static SILENT_TX: ByteCells<64, 1> = ByteCells::new();

/// A server that never answers holds no turn of the session: each service waits one service
/// wait for input and writes nothing but the request, and the link stays up until its owner lets
/// it go, the session's handshake timing out. Turned red by a link that waits for the answer
/// inside a turn, or writes before it.
#[test]
fn a_server_that_does_not_answer_holds_no_turn_and_is_the_sessions_to_time_out() {
    let clock = Clock::default();
    let net = Net::new(&clock);
    let mut stack =
        IpStack::<NoDatagram, Dial>::new(NODE, &SILENT_RX, &SILENT_TX, Dial(Rc::clone(&net)))
            .with_ws(Source(Rc::clone(&clock)));
    let link: Link = stack
        .bind(Locator::ws(ROUTER))
        .expect("the connection was taken");
    assert_eq!(clock.get(), 0, "the dial waited for nothing");
    let request = request_len(&net.written());
    assert_eq!(
        link.send_blocking(&[9], Reliability::Reliable),
        LinkSendOutcome::Sent
    );
    for turn in 1..=3u64 {
        link.service();
        assert_eq!(received(&link), None);
        assert_eq!(
            clock.get(),
            turn * u64::try_from(SERVICE_WAIT_MS).expect("a wait") * 1_000,
            "one service wait for input a turn"
        );
    }
    assert_eq!(net.written().len(), request, "the request alone");
    assert_eq!(link.lost(), None);
    assert_eq!(SILENT_RX.in_use(), 1);
    drop(link);
    assert_eq!(SILENT_RX.in_use(), 0);
    assert_eq!(SILENT_TX.in_use(), 0);
}

static UNREACHED_RX: ByteCells<512, 1> = ByteCells::new();
static UNREACHED_TX: ByteCells<64, 1> = ByteCells::new();

/// A `ws/` end the stack cannot reach is refused before a buffer is claimed: a stack with no
/// plain stream, and an IPv6 end of a stack without IPv6, are `Unsupported`; a port that refuses
/// the connection is `Refused` and gives back what it claimed. Turned red by a dial that claims
/// its buffers before it asks whether it carries the protocol.
#[test]
fn a_ws_end_the_stack_cannot_reach_is_refused_and_keeps_nothing() {
    let clock = Clock::default();
    let mut no_stream =
        IpStack::<NoDatagram, NoDial>::new(NODE, &UNREACHED_RX, &UNREACHED_TX, NoDial)
            .with_ws(Source(Rc::clone(&clock)));
    let none: Result<LinkBody<_, _, _>, _> = no_stream.bind(Locator::ws(ROUTER));
    assert!(matches!(none, Err(LinkOpenError::Unsupported)));

    let net = Net::new(&clock);
    let mut v4 = IpStack::<NoDatagram, Dial<false>>::new(
        NODE,
        &UNREACHED_RX,
        &UNREACHED_TX,
        Dial(Rc::clone(&net)),
    )
    .with_ws(Source(Rc::clone(&clock)));
    let v6 = SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), 7447);
    let family: Result<Link, _> = v4.bind(Locator::ws(v6));
    assert!(matches!(family, Err(LinkOpenError::Unsupported)));
    assert!(net.written().is_empty(), "nothing was written");

    let refusing = SocketAddr::new(ROUTER.ip(), REFUSING);
    let refused: Result<Link, _> = v4.bind(Locator::ws(refusing));
    assert!(matches!(refused, Err(LinkOpenError::Refused)));
    assert_eq!(UNREACHED_RX.in_use(), 0);
    assert_eq!(UNREACHED_TX.in_use(), 0);
}

static TCP_RX: ByteCells<512, 1> = ByteCells::new();
static TCP_TX: ByteCells<64, 1> = ByteCells::new();

/// A locator of another scheme is the stack's own: a `tcp/` dial of the same stack opens its
/// `tcp/` link, which writes no opening request. Turned red by a stack that dials every locator
/// as a WebSocket.
#[test]
fn a_tcp_dial_of_a_ws_stack_is_the_stacks_own() {
    let clock = Clock::default();
    let net = Net::new(&clock);
    let mut stack = IpStack::<NoDatagram, Dial>::new(NODE, &TCP_RX, &TCP_TX, Dial(Rc::clone(&net)))
        .with_ws(Source(Rc::clone(&clock)));
    let link: Link = stack.bind(Locator::tcp(ROUTER)).expect("a free table");
    assert!(matches!(&link, LinkBody::Flow(flow) if !flow.is_datagram()));
    assert!(
        link.batch_length_prefixed(),
        "zenoh's length, not a WebSocket's frame"
    );
    assert!(net.written().is_empty());
}

static CLONED_RX: ByteCells<512, 2> = ByteCells::new();
static CLONED_TX: ByteCells<256, 2> = ByteCells::new();

/// A node's host and its dialler each have the stack by value, over a dial and a source that are
/// counted and not copied: a clone dials the same network, keyed by the same source, into the same
/// tables, and waits as long for a connection. Turned red by a clone that needs every part to be
/// `Copy`, which does not build, or by one that forgets the dialler's wait.
#[test]
fn a_clone_of_a_ws_stack_dials_the_same_network_into_the_same_tables() {
    let clock = Clock::default();
    let net = Net::new(&clock);
    let mut host =
        IpStack::<NoDatagram, Dial>::new(NODE, &CLONED_RX, &CLONED_TX, Dial(Rc::clone(&net)))
            .with_ws(Source(Rc::clone(&clock)));
    host.hold_dials_to(2_500);
    let mut dialler = host.clone();
    assert_eq!(dialler.ip.dial_wait_ms, 2_500);
    let first: Link = host.bind(Locator::ws(ROUTER)).expect("the host's link");
    let one = net.written();
    let second: Link = dialler
        .bind(Locator::ws(ROUTER))
        .expect("the dialler's link");
    assert_eq!(
        net.written(),
        [one.clone(), one].concat(),
        "the clone wrote the request its source keys, on the same network"
    );
    assert_eq!(CLONED_TX.in_use(), 2, "both dials claim from one table");
    drop((first, second));
    assert_eq!(CLONED_TX.in_use(), 0);
}

static QUEUE_RX: ByteCells<512, 2> = ByteCells::new();
static QUEUE_TX: ByteCells<64, 2> = ByteCells::new();

/// An acceptor of one row takes one connection and answers its request; while that row holds it
/// the listener is not asked for the next, which stays queued on the port, and is taken once the
/// row is free. The accepted link is the server's end of a `ws/` link, and what the client sent
/// behind its request is its first batch. Turned red by an acceptor that takes a connection with
/// no row for it.
#[test]
fn a_full_handshake_table_leaves_the_next_connection_queued_on_the_port() {
    let clock = Clock::default();
    let (first, second) = (Net::new(&clock), Net::new(&clock));
    let queue = Rc::new(RefCell::new(VecDeque::from([
        Conn(Rc::clone(&first), ROUTER),
        Conn(Rc::clone(&second), ROUTER),
    ])));
    let stack =
        IpStack::<NoDatagram, Dial>::new(NODE, &QUEUE_RX, &QUEUE_TX, Dial(Net::new(&clock)))
            .with_ws(Source(Rc::clone(&clock)));
    let mut acceptor: WsAcceptor<Port, NoDatagram, NoStream, Source, 1> =
        stack.acceptor(Port(Rc::clone(&queue)));
    assert_eq!(acceptor.local(), SocketAddr::from(([0, 0, 0, 0], 7447)));

    let waiting: Result<Option<Link>, _> = acceptor.accept();
    assert!(matches!(waiting, Ok(None)), "no request yet");
    assert_eq!(acceptor.handshaking(), 1);
    assert_eq!(
        queue.borrow().len(),
        1,
        "the second connection stays on the port"
    );
    assert_eq!(QUEUE_RX.in_use(), 1, "the row holds its link's buffers");

    first.send(&upgrade_request());
    // A client's frame of the batch [1, 2, 3], masked with a key of zeros.
    first.send(&[0x82, 0x83, 0, 0, 0, 0, 1, 2, 3]);
    let link: Link = acceptor
        .accept()
        .expect("the port is sound")
        .expect("the request was answered");
    assert!(
        matches!(&link, LinkBody::Flow(flow) if !flow.is_datagram())
            && !link.batch_length_prefixed(),
        "a stream link under a WebSocket's framing"
    );
    assert!(
        first.written().starts_with(b"HTTP/1.1 101"),
        "the acceptor answered with the upgrade"
    );
    assert_eq!(received(&link), Some(std::vec![1, 2, 3]));
    assert_eq!(acceptor.handshaking(), 0);
    assert_eq!(queue.borrow().len(), 1, "the answer took no new connection");

    let next: Result<Option<Link>, _> = acceptor.accept();
    assert!(matches!(next, Ok(None)));
    assert_eq!(
        acceptor.handshaking(),
        1,
        "the free row took the queued connection"
    );
    assert!(queue.borrow().is_empty());
    assert_eq!(acceptor.refused(), 0);
}

static LATE_RX: ByteCells<512, 1> = ByteCells::new();
static LATE_TX: ByteCells<64, 1> = ByteCells::new();

/// A connection that says nothing holds its row only for the handshake's wait: then it is let
/// go, its row and its buffers free. Turned red by a row kept for a request that never comes.
#[test]
fn a_handshake_not_done_in_time_is_let_go_with_its_row_and_buffers() {
    let clock = Clock::default();
    let quiet = Net::new(&clock);
    let queue = Rc::new(RefCell::new(VecDeque::from([Conn(
        Rc::clone(&quiet),
        ROUTER,
    )])));
    let stack = IpStack::<NoDatagram, Dial>::new(NODE, &LATE_RX, &LATE_TX, Dial(Net::new(&clock)))
        .with_ws(Source(Rc::clone(&clock)));
    let mut acceptor: WsAcceptor<Port, NoDatagram, NoStream, Source, 1> =
        stack.acceptor(Port(Rc::clone(&queue)));
    let waiting: Result<Option<Link>, _> = acceptor.accept();
    assert!(matches!(waiting, Ok(None)));
    assert_eq!(acceptor.handshaking(), 1);
    clock.set(OPEN_WAIT_US - 1);
    let still: Result<Option<Link>, _> = acceptor.accept();
    assert!(matches!(still, Ok(None)));
    assert_eq!(acceptor.handshaking(), 1, "within its wait the row is kept");
    clock.set(OPEN_WAIT_US);
    let gone: Result<Option<Link>, _> = acceptor.accept();
    assert!(matches!(gone, Ok(None)));
    assert_eq!(acceptor.handshaking(), 0);
    assert_eq!(LATE_RX.in_use(), 0);
    assert_eq!(LATE_TX.in_use(), 0);
}

static BAD_RX: ByteCells<512, 1> = ByteCells::new();
static BAD_TX: ByteCells<64, 1> = ByteCells::new();

/// A request that is no upgrade is not answered: the connection is let go and its row freed.
/// Turned red by an acceptor that answers whatever arrives.
#[test]
fn a_request_that_is_no_upgrade_lets_the_connection_go() {
    let clock = Clock::default();
    let client = Net::new(&clock);
    client.send(b"GET / HTTP/1.1\r\nHost: 10.0.0.1:7447\r\n\r\n");
    let queue = Rc::new(RefCell::new(VecDeque::from([Conn(
        Rc::clone(&client),
        ROUTER,
    )])));
    let stack = IpStack::<NoDatagram, Dial>::new(NODE, &BAD_RX, &BAD_TX, Dial(Net::new(&clock)))
        .with_ws(Source(Rc::clone(&clock)));
    let mut acceptor: WsAcceptor<Port, NoDatagram, NoStream, Source, 1> =
        stack.acceptor(Port(Rc::clone(&queue)));
    let refused: Result<Option<Link>, _> = acceptor.accept();
    assert!(matches!(refused, Ok(None)));
    assert_eq!(acceptor.handshaking(), 0);
    assert!(client.written().is_empty(), "no answer was written");
    assert_eq!(BAD_RX.in_use(), 0);
}

static FULL_RX: ByteCells<512, 1> = ByteCells::new();
static FULL_TX: ByteCells<64, 1> = ByteCells::new();

/// A connection taken when the tables have no buffer for its link is closed at once and counted,
/// not left queued nor kept in a row. Turned red by a row taken without its buffers.
#[test]
fn a_connection_the_tables_have_no_buffer_for_is_closed_and_counted() {
    let clock = Clock::default();
    let queue = Rc::new(RefCell::new(VecDeque::from([
        Conn(Net::new(&clock), ROUTER),
        Conn(Net::new(&clock), ROUTER),
    ])));
    let stack = IpStack::<NoDatagram, Dial>::new(NODE, &FULL_RX, &FULL_TX, Dial(Net::new(&clock)))
        .with_ws(Source(Rc::clone(&clock)));
    let mut acceptor: WsAcceptor<Port, NoDatagram, NoStream, Source, 2> =
        stack.acceptor(Port(Rc::clone(&queue)));
    let first: Result<Option<Link>, _> = acceptor.accept();
    assert!(matches!(first, Ok(None)));
    let second: Result<Option<Link>, _> = acceptor.accept();
    assert!(matches!(second, Err(LinkOpenError::Exhausted)));
    assert_eq!(acceptor.refused(), 1);
    assert_eq!(acceptor.handshaking(), 1);
    assert!(
        queue.borrow().is_empty(),
        "the refused connection was taken off the port"
    );
}
