// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

extern crate std;

use super::*;
use alloc::collections::{BTreeMap, VecDeque};
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::{Cell, RefCell};
use core::ffi::c_int;
use core::net::Ipv4Addr;

use wz_session_core::link::{
    LinkDropCause, LinkEndsText, LinkRoom, LinkSendOutcome, LostCause, RoomWait,
};
use wz_session_core::locator::{QuicCarriage, QuicStreamChoice, QuicStreams};
use wz_session_core::qos::Priority;
use wz_session_core::reliability::Reliability;

use crate::ip_stack::OwnedHeapLink;
use crate::session_drive::{Dialled, HeldDial, NoWaits, OpenedLink, SessionDatagramLink};
use crate::stream_link::StreamEnds;

/// The bytes one end wrote and the other has not read yet.
type Queue = Rc<RefCell<VecDeque<u8>>>;

/// Every frame one end wrote, with the priority it was written at.
type Lanes = Rc<RefCell<Vec<(Priority, Vec<u8>)>>>;

/// Every frame one end sent apart from its streams.
type Apart = Rc<RefCell<Vec<Vec<u8>>>>;

/// The batch size of the datagram companion a connection of the test carries when its dial asked
/// for one (`mixed_rel=1`).
const APART_MTU: usize = 8;

/// A connection of the test: what it reads, what its peer reads, the frames it wrote, and how many
/// looks its handshake takes before it is done or refused.
struct TestConnection {
    inbound: Queue,
    outbound: Queue,
    written: Lanes,
    handshake: Cell<u32>,
    refused: bool,
    local: SocketAddr,
    peer: SocketAddr,
    /// The companion's batch size, when the connection carries one.
    apart: Option<usize>,
    /// Whether the connection carries its frames on its datagrams alone.
    datagrams: bool,
    sent_apart: Apart,
    /// Whether the stream takes nothing now, and whether a send apart fails.
    full: Rc<Cell<bool>>,
    apart_fails: Rc<Cell<bool>>,
    /// Whether the connection ended, which its reads give once nothing is left to read.
    ended: Rc<Cell<bool>>,
    /// When the connection's next timer falls due.
    due: Rc<Cell<Option<u64>>>,
    /// How many times the connection was told its session is established.
    established: Rc<Cell<usize>>,
}

impl StreamSocket for TestConnection {
    type Error = ();
    type Carried = crate::erased_socket::Present;

    const WRITES_NOW: bool = true;

    fn lost_cause_of(_: &()) -> wz_session_core::link::LostCause {
        wz_session_core::link::LostCause::OsError(0)
    }

    fn ends(&self) -> StreamEnds<'_> {
        StreamEnds::Quic {
            local: self.local,
            peer: self.peer,
            datagrams: self.datagrams,
        }
    }

    fn write(&self, bytes: &[u8]) -> Result<usize, ()> {
        self.write_lane(bytes, Priority::Control)
    }

    fn write_lane(&self, bytes: &[u8], lane: Priority) -> Result<usize, ()> {
        if self.full.get() {
            return Ok(0);
        }
        self.outbound.borrow_mut().extend(bytes.iter().copied());
        self.written.borrow_mut().push((lane, bytes.to_vec()));
        Ok(bytes.len())
    }

    fn apart_mtu(&self) -> Option<usize> {
        self.apart
    }

    fn apart_only(&self) -> bool {
        self.datagrams
    }

    fn send_apart(&self, frame: &[u8]) -> Result<bool, ()> {
        if self.apart_fails.get() {
            return Err(());
        }
        if frame.len() > APART_MTU {
            return Ok(false);
        }
        self.sent_apart.borrow_mut().push(frame.to_vec());
        Ok(true)
    }

    fn session_established(&self) {
        self.established.set(self.established.get() + 1);
    }

    fn ms_since_apart(&self) -> Option<u64> {
        (!self.sent_apart.borrow().is_empty()).then_some(0)
    }

    fn input_wait(&self) -> Option<WaitOn> {
        Some(WaitOn::Socket(7))
    }

    fn step_due_ms(&self) -> Option<u64> {
        self.due.get()
    }

    fn keeps_timer(&self) -> bool {
        true
    }

    fn wait_readable(&self, _timeout_ms: c_int) {}

    fn try_read_by(
        &self,
        _right: crate::read_right::ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<usize>, ()> {
        let mut queue = self.inbound.borrow_mut();
        if queue.is_empty() {
            return Ok(self.ended.get().then_some(0));
        }
        let read = buf.len().min(queue.len());
        for (slot, byte) in buf.iter_mut().zip(queue.drain(..read)) {
            *slot = byte;
        }
        Ok(Some(read))
    }

    fn connected(&mut self) -> Result<bool, ()> {
        match self.handshake.get() {
            0 if self.refused => Err(()),
            0 => Ok(true),
            left => {
                self.handshake.set(left - 1);
                Ok(false)
            }
        }
    }

    fn shutdown(&self) {}
}

/// The connections waiting on a listener of the test.
type Accepting = Rc<RefCell<VecDeque<TestConnection>>>;

/// The host's QUIC stack, as the test keeps it: the listeners by address, the carriage and the
/// endpoint each dial and listen was asked for, the frames the dialled ends wrote, and whether the
/// next handshake is refused.
#[derive(Default)]
struct Host {
    listeners: RefCell<BTreeMap<SocketAddr, Accepting>>,
    dialled: RefCell<Vec<(QuicCarriage, String)>>,
    listened: RefCell<Vec<QuicCarriage>>,
    /// The endpoint each listen was for.
    listened_for: RefCell<Vec<(String, Option<usize>)>>,
    written: Lanes,
    sent_apart: Apart,
    full: Rc<Cell<bool>>,
    apart_fails: Rc<Cell<bool>>,
    ended: Rc<Cell<bool>>,
    due: Rc<Cell<Option<u64>>>,
    established: Rc<Cell<usize>>,
    /// When the host's listeners' endpoints next come due, which they report.
    listener_due: Rc<Cell<Option<u64>>>,
    refuse: Cell<bool>,
    /// How many wakers the host was given for its dials (`QuicOpen::wake_on_progress`).
    wakes: Cell<usize>,
}

#[derive(Clone, Default)]
struct TestOpen(Rc<Host>);

struct TestListener {
    at: SocketAddr,
    accepting: Accepting,
    due: Rc<Cell<Option<u64>>>,
}

impl StreamListen for TestListener {
    type Stream = TestConnection;

    fn local(&self) -> SocketAddr {
        self.at
    }

    fn accept(&self, into: &mut Option<TestConnection>) -> Taken {
        match self.accepting.borrow_mut().pop_front() {
            Some(connection) => {
                *into = Some(connection);
                Taken::Link
            }
            None => Taken::Nothing,
        }
    }

    fn step_due_ms(&self) -> Option<u64> {
        self.due.get()
    }
}

/// The address every dial of the test leaves from.
const DIALLER: SocketAddr =
    SocketAddr::new(core::net::IpAddr::V4(Ipv4Addr::new(10, 0, 0, 2)), 40_000);

impl QuicOpen for TestOpen {
    type Connection = TestConnection;
    type Listener = TestListener;

    // The listener's end is made with the dial and queued at once, its handshake done; the dial's
    // takes one look more, and is refused at its end when the host says so.
    fn dial(
        &self,
        at: SocketAddr,
        carriage: QuicCarriage,
        peer: DialPeer<'_>,
    ) -> Result<TestConnection, LinkOpenError> {
        self.0
            .dialled
            .borrow_mut()
            .push((carriage, String::from(peer.endpoint())));
        let accepting = Rc::clone(
            self.0
                .listeners
                .borrow()
                .get(&at)
                .ok_or(LinkOpenError::Refused)?,
        );
        let (to_listener, to_dialler) = (Queue::default(), Queue::default());
        let refused = self.0.refuse.get();
        // A connection of datagrams carries every frame apart, at the bound the companion's
        // frames are held to here.
        let datagrams = carriage.is_datagrams();
        let apart = match carriage {
            QuicCarriage::Streams(streams) => {
                (streams.mixed_rel == QuicStreamChoice::Enabled).then_some(APART_MTU)
            }
            QuicCarriage::Datagrams => Some(APART_MTU),
        };
        if !refused {
            accepting.borrow_mut().push_back(TestConnection {
                inbound: Rc::clone(&to_listener),
                outbound: Rc::clone(&to_dialler),
                written: Lanes::default(),
                handshake: Cell::new(0),
                refused: false,
                local: at,
                peer: DIALLER,
                apart,
                datagrams,
                sent_apart: Apart::default(),
                full: Rc::default(),
                apart_fails: Rc::default(),
                ended: Rc::default(),
                due: Rc::default(),
                established: Rc::default(),
            });
        }
        Ok(TestConnection {
            inbound: to_dialler,
            outbound: to_listener,
            written: Rc::clone(&self.0.written),
            handshake: Cell::new(1),
            refused,
            local: DIALLER,
            peer: at,
            apart,
            datagrams,
            sent_apart: Rc::clone(&self.0.sent_apart),
            full: Rc::clone(&self.0.full),
            apart_fails: Rc::clone(&self.0.apart_fails),
            ended: Rc::clone(&self.0.ended),
            due: Rc::clone(&self.0.due),
            established: Rc::clone(&self.0.established),
        })
    }

    fn listen(
        &self,
        at: SocketAddr,
        carriage: QuicCarriage,
        endpoint: &str,
        row: Option<usize>,
    ) -> Result<TestListener, LinkOpenError> {
        self.0.listened.borrow_mut().push(carriage);
        self.0
            .listened_for
            .borrow_mut()
            .push((String::from(endpoint), row));
        let mut listeners = self.0.listeners.borrow_mut();
        if listeners.contains_key(&at) {
            return Err(LinkOpenError::AddressInUse);
        }
        let accepting = Accepting::default();
        listeners.insert(at, Rc::clone(&accepting));
        Ok(TestListener {
            at,
            accepting,
            due: Rc::clone(&self.0.listener_due),
        })
    }

    fn wake_on_progress(&mut self, waker: &core::task::Waker) {
        self.0.wakes.set(self.0.wakes.get() + 1);
        waker.wake_by_ref();
    }
}

/// A stack with no link of its own, which counts the dials it was asked for and the wakers it was
/// given.
#[derive(Default)]
struct NoLinks {
    dials: Cell<usize>,
    wakes: Cell<usize>,
}

impl SessionLinks for NoLinks {
    type Body = crate::session_drive::HeapBody;
    type Pump = OwnedHeapLink;
    type Dial = Dialled<crate::session_drive::HeapBody>;
    type Group = crate::group_transport::NoGroup;
    type Listener = crate::session_drive::NoListener<crate::session_drive::HeapBody>;
    type Waits = NoWaits;

    fn groups_apart(&self) -> crate::group_transport::GroupsApart {
        // Not what a stack that joins no group says, so that who answered is told.
        crate::group_transport::GroupsApart::ByAddress
    }

    fn choose_group_interface(
        &self,
        group: &mut wz_session_core::group_locator::UdpGroup,
        #[cfg(feature = "link-settings")] _: wz_session_core::link_settings::LinkCarrier,
    ) -> bool {
        crate::session_drive::listen_row_tests::names_beside(group)
    }

    fn waits(&self) -> NoWaits {
        NoWaits
    }

    fn open_acceptor_in(
        &self,
        _port: u16,
        _: &mut dyn crate::session_drive::BodyPlace<crate::session_drive::HeapBody>,
    ) -> Result<(), LinkOpenError> {
        Err(LinkOpenError::Unsupported)
    }

    fn open_initiator_in(
        &self,
        _to: Locator,
        _: &mut dyn crate::session_drive::BodyPlace<crate::session_drive::HeapBody>,
    ) -> Result<(), LinkOpenError> {
        self.dials.set(self.dials.get() + 1);
        Err(LinkOpenError::Unsupported)
    }

    fn open_listener_for(
        &self,
        _at: Locator,
        endpoint: &str,
        row: Option<usize>,
    ) -> Result<Self::Listener, LinkOpenError> {
        Err(crate::session_drive::listen_row_tests::answer(
            endpoint, row,
        ))
    }

    fn wake_on_progress(&mut self, waker: &core::task::Waker) {
        self.wakes.set(self.wakes.get() + 1);
        waker.wake_by_ref();
    }
}

crate::ip_link::places_behind_tables!(NoLinks, crate::erased_socket::OneStream<TestConnection>);

/// The address the tests listen on.
const AT: SocketAddr = SocketAddr::new(core::net::IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1)), 7447);

fn quic(streams: QuicStreams) -> Locator {
    Locator::quic(AT, streams)
}

fn links(open: &TestOpen) -> QuicLinks<NoLinks, TestOpen> {
    QuicLinks::new(NoLinks::default(), open.clone())
}

/// The links tell groups apart by what the stack beside them does. Turned red by links that answer
/// for themselves.
#[test]
fn the_links_tell_groups_apart_as_the_stack_beside_does() {
    assert_eq!(
        links(&TestOpen::default()).groups_apart(),
        crate::group_transport::GroupsApart::ByAddress
    );
}

/// An interface a group's endpoint leaves open is named by the stack beside. Turned red by links
/// that name none.
#[test]
fn the_stack_beside_names_a_groups_interface() {
    crate::session_drive::listen_row_tests::the_stack_beside_names_the_interface(&links(
        &TestOpen::default(),
    ));
}

/// The text a link reports as the end it writes to.
fn dst(link: &OpenedLink<OwnedHeapLink>) -> Option<String> {
    link.sink()
        .link_endpoints()
        .map(|ends| String::from(ends.dst.as_str()))
}

/// The link a dial of `to` makes once its handshake is done, asked again as the session's turns
/// ask it, a few times at most.
fn dialled(links: &QuicLinks<NoLinks, TestOpen>, to: Locator) -> OpenedLink<OwnedHeapLink> {
    let mut dial = links.begin_initiator(to).expect("a dial");
    for _ in 0..4 {
        if let Some(made) = dial.poll() {
            return made.expect("the handshake done makes the dial's link");
        }
    }
    panic!("the handshake is done within a few turns")
}

/// A dial and a listener make a link over the connection the host made: the dial answers once its
/// handshake is done, the listener takes the connection, each end names the other under `quic/`,
/// and a batch one end sends is the batch the other reads. Turned red by a dial that makes its
/// link before the handshake is done, or ends named under another scheme.
#[test]
fn a_dial_and_a_listener_make_a_link_once_the_handshake_is_done() {
    let open = TestOpen::default();
    let links = links(&open);
    let listener = links
        .open_listener(quic(QuicStreams::DEFAULT))
        .expect("a listener");
    assert_eq!(listener.local(), quic(QuicStreams::DEFAULT));
    let mut dial = links
        .begin_initiator(quic(QuicStreams::DEFAULT))
        .expect("a dial");
    assert!(dial.poll().is_none(), "the handshake is under way");
    let dialled = match dial.poll() {
        Some(Ok(link)) => link,
        _ => panic!("the handshake done makes the dial's link"),
    };
    let accepted = listener
        .accepted()
        .expect("a sound listener")
        .expect("the listener's end of the connection");
    assert!(listener.accepted().expect("a sound listener").is_none());
    assert_eq!(dst(&dialled).as_deref(), Some("quic/192.0.2.1:7447"));
    assert_eq!(dst(&accepted).as_deref(), Some("quic/10.0.0.2:40000"));
    assert_eq!(
        dialled.sink().send_blocking(b"abc", Reliability::Reliable),
        LinkSendOutcome::Sent
    );
    let mut got = Vec::new();
    assert!(accepted
        .pump()
        .recv_with(&mut |batch| got.extend_from_slice(batch)));
    assert_eq!(got, b"abc");
}

/// Each frame goes where the priority the session sent it at goes: the handshake's `Control` on
/// the connection's control stream and data on its own, in the order sent. Turned red by a link
/// that writes every frame as the one stream's (`StreamSocket::write`), or loses a frame's
/// priority while it is owed.
#[test]
fn each_frame_is_written_at_the_priority_it_was_sent_at() {
    let open = TestOpen::default();
    let links = links(&open).with_tx_buffers(2, 64);
    let _listener = links
        .open_listener(quic(QuicStreams::DEFAULT))
        .expect("a listener");
    let dialled = dialled(&links, quic(QuicStreams::DEFAULT));
    for (lane, byte) in [(Priority::Control, b'c'), (Priority::Data, b'd')] {
        let lent = dialled.sink().tx_lend(4, lane).expect("a slot");
        let (grant, base, capacity) = (lent.grant, lent.base, lent.len);
        assert!(capacity > grant.headroom);
        // SAFETY: the slot was granted to this test alone and is `capacity` bytes long.
        let slot = unsafe { core::slice::from_raw_parts_mut(base, capacity) };
        slot[grant.headroom] = byte;
        assert_eq!(
            dialled
                .sink()
                .tx_slot_send(grant.slot, grant.headroom, 1, Reliability::Reliable, lane),
            LinkSendOutcome::Sent
        );
    }
    let written = open.0.written.borrow();
    let lanes: Vec<(Priority, u8)> = written
        .iter()
        .map(|(lane, frame)| (*lane, *frame.last().expect("a frame")))
        .collect();
    assert_eq!(lanes, [(Priority::Control, b'c'), (Priority::Data, b'd')]);
}

/// A message handed over as bytes, as the session hands its handshake over, goes where its priority
/// goes: `Control` on the control stream, the one an upstream peer reads until the session is
/// established. Turned red by a link that answers `send_prioritized` as the trait's own form does,
/// which sends every message at the default priority (`LinkBody`).
#[test]
fn a_message_handed_over_as_bytes_is_written_at_its_priority() {
    let open = TestOpen::default();
    let dialled = dialled_with(&open, QuicStreamChoice::Disabled);
    for (lane, message) in [
        (Priority::Control, b"open"),
        (Priority::Background, b"last"),
    ] {
        assert_eq!(
            dialled
                .sink()
                .send_prioritized(message, Reliability::Reliable, lane),
            LinkSendOutcome::Sent
        );
    }
    assert_eq!(
        open.0.written.borrow().as_slice(),
        [
            (Priority::Control, b"\x04\x00open".to_vec()),
            (Priority::Background, b"\x04\x00last".to_vec())
        ]
    );
}

/// A dial whose handshake the peer refused is refused, and no link is made. Turned red by a dial
/// that reads a failed handshake as one still under way.
#[test]
fn a_dial_whose_handshake_fails_is_refused() {
    let open = TestOpen::default();
    let links = links(&open);
    let listener = links
        .open_listener(quic(QuicStreams::DEFAULT))
        .expect("a listener");
    open.0.refuse.set(true);
    let mut dial = links
        .begin_initiator(quic(QuicStreams::DEFAULT))
        .expect("a dial");
    assert!(dial.poll().is_none());
    assert!(matches!(dial.poll(), Some(Err(LinkOpenError::Refused))));
    assert!(dial.poll().is_none(), "answered once");
    assert!(listener.accepted().expect("a sound listener").is_none());
}

/// A `quic/` link is made by its handshake on the session's turns: an open that is not asked
/// again is refused and begins no connection, while the same locator begun is made on the turns
/// that ask it, and an open of the wrapped stack's locator still reaches that stack. Turned red by
/// an open that holds its caller until the handshake answers (`QuicLinks::open_initiator`).
#[test]
fn an_open_of_a_quic_link_not_asked_again_is_refused() {
    let open = TestOpen::default();
    let links = links(&open);
    let _listener = links
        .open_listener(quic(QuicStreams::DEFAULT))
        .expect("a listener");
    let made = dialled(&links, quic(QuicStreams::DEFAULT));
    assert_eq!(
        dst(&made).as_deref(),
        Some("quic/192.0.2.1:7447"),
        "CONTROL"
    );
    assert_eq!(open.0.dialled.borrow().len(), 1);
    assert!(matches!(
        links.open_initiator(quic(QuicStreams::DEFAULT)),
        Err(LinkOpenError::Unsupported)
    ));
    assert_eq!(open.0.dialled.borrow().len(), 1, "no connection begun");
    assert_eq!(links.links.dials.get(), 0);
    assert!(matches!(
        links.open_initiator(Locator::tcp(AT)),
        Err(LinkOpenError::Unsupported)
    ));
    assert_eq!(links.links.dials.get(), 1, "the wrapped stack's open");
}

/// The streams a locator states reach the host as written, the datagram companion among them, and
/// the dial hands the host the endpoint it reaches, which names the server it checks. Turned red by
/// a link that narrows the protocols a locator offers, or a dial that drops its endpoint.
#[test]
fn a_locator_s_streams_reach_the_host_as_written() {
    let open = TestOpen::default();
    let links = links(&open);
    let asked = QuicStreams {
        multistream: QuicStreamChoice::Enabled,
        mixed_rel: QuicStreamChoice::Auto,
    };
    let listener = links.open_listener(quic(asked)).expect("a listener");
    assert_eq!(listener.local(), quic(asked));
    let _dial = HeldDial::begin(&links.link_cells(), |keep, place| {
        let peer = DialPeer::of("quic/host.example:7447");
        links.begin_initiator_for(quic(asked), peer, keep, place)
    })
    .expect("a dial");
    let required = QuicStreams {
        multistream: QuicStreamChoice::Auto,
        mixed_rel: QuicStreamChoice::Enabled,
    };
    let _required = links.begin_initiator(quic(required)).expect("a dial");
    assert_eq!(open.0.listened.borrow().as_slice(), [asked.into()]);
    assert_eq!(
        open.0.dialled.borrow().as_slice(),
        [
            (asked.into(), String::from("quic/host.example:7447")),
            (required.into(), String::new()),
        ]
    );
}

/// A port of the stack beside is asked for by its endpoint's text and row. Turned red by a stack
/// that drops either.
#[test]
fn the_stack_beside_is_handed_an_endpoint_and_its_row() {
    crate::session_drive::listen_row_tests::the_stack_beside_is_handed_the_row(&links(
        &TestOpen::default(),
    ));
}

/// A listener hands the host the endpoint it listens on, which states where its socket is placed,
/// and its row, which names its material, and neither for a port no text names. Turned red by a
/// listener that drops its endpoint or its row.
#[test]
fn a_listener_hands_the_host_its_endpoint() {
    let open = TestOpen::default();
    let links = links(&open);
    let named = "quic/192.0.2.1:7447#dscp=8";
    let listener = links
        .open_listener_for(quic(QuicStreams::DEFAULT), named, Some(3))
        .expect("a listener");
    assert_eq!(listener.local(), quic(QuicStreams::DEFAULT));
    assert!(matches!(
        links.open_listener(quic(QuicStreams::DEFAULT)),
        Err(LinkOpenError::AddressInUse)
    ));
    assert_eq!(
        open.0.listened_for.borrow().as_slice(),
        [(String::from(named), Some(3)), (String::new(), None)]
    );
}

/// A link over a connection of datagrams alone carries every frame apart, of either class, whole
/// and with no length before it, each at the bound of the connection's datagrams; a frame past
/// that bound is lost while the link goes on, the host is asked for datagrams at both ends, and
/// each end names the other with `rel=0`, as a link of QUIC datagrams. Turned red by a reliable
/// frame written on a stream the connection does not have (`StreamFlow::apart_mtu` answering
/// `None` for `Reliable`), a batch prefixed by its length, or ends reported as a streamed link's.
#[test]
fn a_connection_of_datagrams_carries_every_frame_apart() {
    let open = TestOpen::default();
    let links = links(&open).with_tx_buffers(2, 64);
    let datagrams = Locator::quic_carrying(AT, QuicCarriage::Datagrams);
    let listener = links.open_listener(datagrams).expect("a listener");
    assert_eq!(listener.local(), datagrams);
    let dialled = dialled(&links, datagrams);
    let accepted = listener
        .accepted()
        .expect("a sound listener")
        .expect("the listener's end of the connection");
    assert_eq!(
        open.0.listened.borrow().as_slice(),
        [QuicCarriage::Datagrams]
    );
    assert_eq!(
        open.0.dialled.borrow().as_slice(),
        [(QuicCarriage::Datagrams, String::new())]
    );
    assert_eq!(dst(&dialled).as_deref(), Some("quic/192.0.2.1:7447?rel=0"));
    assert_eq!(dst(&accepted).as_deref(), Some("quic/10.0.0.2:40000?rel=0"));
    let sink = dialled.sink();
    assert_eq!(
        sink.link_subject().and_then(|subject| subject.kind),
        Some(wz_session_core::link::LinkKind::QuicDatagram)
    );
    assert_eq!(
        sink.link_kind(),
        Some(wz_session_core::link::LinkKind::QuicDatagram)
    );
    for class in [Reliability::BestEffort, Reliability::Reliable] {
        assert!(sink.carries_apart(class), "{class:?}");
        assert_eq!(sink.link_mtu_for(class), APART_MTU, "{class:?}");
        assert!(!sink.batch_length_prefixed_for(class), "{class:?}");
        assert_eq!(sink.ms_since_wire_write_for(class), None, "{class:?}");
    }
    assert_eq!(
        send_frame(&dialled, Priority::Data, Reliability::BestEffort, b"be"),
        LinkSendOutcome::Sent
    );
    assert_eq!(
        send_frame(&dialled, Priority::Control, Reliability::Reliable, b"rel"),
        LinkSendOutcome::Sent
    );
    assert_eq!(
        open.0.sent_apart.borrow().as_slice(),
        [b"be".to_vec(), b"rel".to_vec()]
    );
    assert!(open.0.written.borrow().is_empty(), "no stream was written");
    assert_eq!(sink.ms_since_wire_write_for(Reliability::Reliable), Some(0));
    assert_eq!(
        send_frame(
            &dialled,
            Priority::Control,
            Reliability::Reliable,
            b"too long!"
        ),
        LinkSendOutcome::Dropped(LinkDropCause::Oversize)
    );
    assert_eq!(
        send_frame(&dialled, Priority::Data, Reliability::Reliable, b"on"),
        LinkSendOutcome::Sent
    );
}

/// Send `frame` over `link` from a slot it lends, at `lane` and of `class`.
fn send_frame(
    link: &OpenedLink<OwnedHeapLink>,
    lane: Priority,
    class: Reliability,
    frame: &[u8],
) -> LinkSendOutcome {
    let lent = link.sink().tx_lend(frame.len(), lane).expect("a slot");
    let (grant, base, capacity) = (lent.grant, lent.base, lent.len);
    assert!(capacity >= grant.headroom + frame.len());
    // SAFETY: the slot was granted to this test alone and is `capacity` bytes long.
    let slot = unsafe { core::slice::from_raw_parts_mut(base, capacity) };
    slot[grant.headroom..grant.headroom + frame.len()].copy_from_slice(frame);
    link.sink()
        .tx_slot_send(grant.slot, grant.headroom, frame.len(), class, lane)
}

/// The dialled end of a link whose locator states `mixed_rel`, over two slots of 64 bytes.
fn dialled_with(open: &TestOpen, mixed_rel: QuicStreamChoice) -> OpenedLink<OwnedHeapLink> {
    let streams = QuicStreams {
        multistream: QuicStreamChoice::Auto,
        mixed_rel,
    };
    let links = links(open).with_tx_buffers(2, 64);
    let _listener = links.open_listener(quic(streams)).expect("a listener");
    dialled(&links, quic(streams))
}

/// On a connection that carries the datagram companion, a best-effort frame leaves apart, whole and
/// with no length before it, and a reliable one on the streams behind its length; the link reports
/// the companion's bound, its bare batches and its last word for the best-effort class alone, and a
/// frame longer than the connection carries apart is lost while the link goes on. Turned red by a
/// best-effort frame written on the streams, a companion batch sized or prefixed as a stream's, or
/// a class the link reports apart that it writes on the streams.
#[test]
fn a_best_effort_frame_leaves_apart_on_a_connection_that_carries_it() {
    let open = TestOpen::default();
    let dialled = dialled_with(&open, QuicStreamChoice::Enabled);
    let sink = dialled.sink();
    assert!(sink.carries_apart(Reliability::BestEffort));
    assert!(!sink.carries_apart(Reliability::Reliable));
    assert_eq!(sink.link_mtu_for(Reliability::BestEffort), APART_MTU);
    assert_eq!(sink.link_mtu_for(Reliability::Reliable), sink.link_mtu());
    assert!(!sink.batch_length_prefixed_for(Reliability::BestEffort));
    assert!(sink.batch_length_prefixed_for(Reliability::Reliable));
    assert_eq!(sink.ms_since_wire_write_for(Reliability::BestEffort), None);
    assert_eq!(
        send_frame(&dialled, Priority::Data, Reliability::BestEffort, b"be"),
        LinkSendOutcome::Sent
    );
    assert_eq!(
        send_frame(&dialled, Priority::Data, Reliability::Reliable, b"rel"),
        LinkSendOutcome::Sent
    );
    assert_eq!(open.0.sent_apart.borrow().as_slice(), [b"be".to_vec()]);
    let written = open.0.written.borrow().clone();
    assert_eq!(written, [(Priority::Data, b"\x03\x00rel".to_vec())]);
    assert_eq!(
        sink.ms_since_wire_write_for(Reliability::BestEffort),
        Some(0)
    );
    assert_eq!(sink.ms_since_wire_write_for(Reliability::Reliable), None);
    assert_eq!(
        send_frame(
            &dialled,
            Priority::Data,
            Reliability::BestEffort,
            b"too long"
        ),
        LinkSendOutcome::Sent,
        "as long as the companion's bound"
    );
    assert_eq!(
        send_frame(
            &dialled,
            Priority::Data,
            Reliability::BestEffort,
            b"too long!"
        ),
        LinkSendOutcome::Dropped(LinkDropCause::Oversize)
    );
    assert_eq!(
        send_frame(&dialled, Priority::Data, Reliability::Reliable, b"on"),
        LinkSendOutcome::Sent
    );
}

/// The connection is told that its session is established when the link takes the established
/// session's queue, and not before: it reads the handshake's stream alone until then. Turned red by
/// a link that shapes its queue and tells its connection nothing (`StreamFlow::shape_tx_queue`).
#[test]
fn a_connection_is_told_that_its_session_is_established() {
    use wz_session_core::link::{TxPipeline, TxQueueShape};
    let open = TestOpen::default();
    let dialled = dialled_with(&open, QuicStreamChoice::Enabled);
    assert_eq!(
        send_frame(&dialled, Priority::Control, Reliability::Reliable, b"open"),
        LinkSendOutcome::Sent
    );
    assert_eq!(open.0.established.get(), 0);
    dialled.sink().shape_tx_queue(TxQueueShape {
        sizes: [TxQueueShape::DEFAULT_SIZE; Priority::NUM],
        qos: true,
        batch_bytes: 32,
        queue_unit_bytes: 32,
        pipeline: TxPipeline::DEFAULT,
    });
    assert_eq!(open.0.established.get(), 1);
}

/// A connection without the companion carries both classes on its streams, each behind its
/// length, and the link reports no class apart. Turned red by a link that sends a best-effort frame
/// apart on a connection that agreed on no companion.
#[test]
fn a_connection_without_the_companion_carries_both_classes_on_its_streams() {
    let open = TestOpen::default();
    let dialled = dialled_with(&open, QuicStreamChoice::Disabled);
    let sink = dialled.sink();
    for class in [Reliability::BestEffort, Reliability::Reliable] {
        assert!(!sink.carries_apart(class));
        assert_eq!(sink.link_mtu_for(class), sink.link_mtu());
        assert!(sink.batch_length_prefixed_for(class));
    }
    assert_eq!(
        send_frame(&dialled, Priority::Data, Reliability::BestEffort, b"be"),
        LinkSendOutcome::Sent
    );
    assert!(open.0.sent_apart.borrow().is_empty());
    assert_eq!(
        open.0.written.borrow().as_slice(),
        [(Priority::Data, b"\x02\x00be".to_vec())]
    );
}

/// A best-effort frame carried apart finds room while the streams owe a frame they did not take,
/// and leaves at once, out of the ring's turn, the streams' debt still waiting; a frame of the
/// streams finds room too, to be published behind the debt. Turned red by a companion frame held
/// behind the streams' debt, or a streams' frame that overtakes it.
#[test]
fn a_frame_carried_apart_finds_room_behind_the_streams_debt() {
    let open = TestOpen::default();
    let dialled = dialled_with(&open, QuicStreamChoice::Enabled);
    let sink = dialled.sink();
    open.0.full.set(true);
    assert_eq!(
        send_frame(&dialled, Priority::Data, Reliability::Reliable, b"owed"),
        LinkSendOutcome::Sent
    );
    assert!(open.0.written.borrow().is_empty(), "the stream took none");
    let wait = RoomWait::Drop { wait_us: 0 };
    let apart = sink.wait_for_room_for(Reliability::BestEffort, Priority::Data, wait);
    assert!(matches!(apart.room, LinkRoom::Free));
    let streams = sink.wait_for_room_for(Reliability::Reliable, Priority::Data, wait);
    assert!(matches!(streams.room, LinkRoom::Free));
    let (room, grant) = sink.wait_for_room_lent(Reliability::BestEffort, Priority::Data, wait);
    assert!(matches!(room.room, LinkRoom::Free));
    let lent = grant.expect("the frame apart is written in the ring");
    sink.tx_slot_abort(lent.grant.slot);
    assert_eq!(
        send_frame(&dialled, Priority::Data, Reliability::BestEffort, b"be"),
        LinkSendOutcome::Sent
    );
    assert_eq!(open.0.sent_apart.borrow().as_slice(), [b"be".to_vec()]);
    assert!(
        open.0.written.borrow().is_empty(),
        "the streams' debt still waits"
    );
}

/// A link its owner waits on reports when its connection's next timer falls due, through every
/// wrapper the owner reads the link by, and none for a connection with none. Turned red by a
/// wrapper that drops the timer, which leaves the owner's wait to end at input alone.
#[test]
fn a_link_its_owner_waits_on_reports_its_connections_next_timer() {
    let open = TestOpen::default();
    let links = links(&open).waited_by_owner();
    let _listener = links
        .open_listener(quic(QuicStreams::DEFAULT))
        .expect("a listener");
    let dialled = dialled(&links, quic(QuicStreams::DEFAULT));
    assert_eq!(dialled.pump().input_wait(), Some(WaitOn::Socket(7)));
    assert_eq!(dialled.pump().step_due_ms(), None);
    open.0.due.set(Some(7));
    assert_eq!(dialled.pump().step_due_ms(), Some(7));
    assert!(dialled.pump().keeps_timer(), "a link asked for its timer");
}

/// A listener reports when its endpoint's timers next come due, which a handshake under way on
/// its port sends its lost flight again at. Turned red by a listener that drops its endpoint's
/// timer (`QuicListener::step_due_ms` left at the provided `None`).
#[test]
fn a_listener_reports_its_endpoints_next_timer() {
    let open = TestOpen::default();
    let links = links(&open).waited_by_owner();
    let listener = links
        .open_listener(quic(QuicStreams::DEFAULT))
        .expect("a listener");
    assert_eq!(listener.step_due_ms(), None, "CONTROL: no timer");
    open.0.listener_due.set(Some(9));
    assert_eq!(listener.step_due_ms(), Some(9));
}

/// A send apart the connection fails ends what the link writes, and the link once its receive meets
/// the connection's end, for that failure and not for the end, as the failed write of a stream
/// does. Turned red by a failure the link swallows, or one that ends the link with what its peer
/// sent unread.
#[test]
fn a_failed_send_apart_ends_the_link() {
    let open = TestOpen::default();
    let dialled = dialled_with(&open, QuicStreamChoice::Enabled);
    open.0.apart_fails.set(true);
    assert_eq!(
        send_frame(&dialled, Priority::Data, Reliability::BestEffort, b"be"),
        LinkSendOutcome::Dropped(LinkDropCause::WriterGone)
    );
    assert_eq!(
        send_frame(&dialled, Priority::Data, Reliability::Reliable, b"rel"),
        LinkSendOutcome::Dropped(LinkDropCause::WriterGone),
        "nothing more is written"
    );
    assert_eq!(
        dialled.pump().lost(),
        None,
        "the receive has not met the connection's end"
    );
    open.0.ended.set(true);
    assert!(!dialled.pump().recv_with(&mut |_| {}));
    assert_eq!(dialled.pump().lost(), Some(LostCause::OsError(0)));
}

/// A second listener on an address is the host's refusal, and a dial no listener answers is
/// refused. Turned red by a refusal the links swallow.
#[test]
fn the_hosts_refusals_are_the_links() {
    let open = TestOpen::default();
    let links = links(&open);
    assert!(matches!(
        links.begin_initiator(quic(QuicStreams::DEFAULT)),
        Err(LinkOpenError::Refused)
    ));
    let _first = links
        .open_listener(quic(QuicStreams::DEFAULT))
        .expect("a listener");
    assert!(matches!(
        links.open_listener(quic(QuicStreams::DEFAULT)),
        Err(LinkOpenError::AddressInUse)
    ));
}

/// A locator of another kind is the stack's to dial and listen on. Turned red by a combinator that
/// takes every locator.
#[test]
fn a_locator_of_another_kind_is_the_stacks() {
    let open = TestOpen::default();
    let links = links(&open);
    let udp = Locator::udp(AT);
    assert!(links.begin_initiator(udp).is_err());
    assert_eq!(links.links.dials.get(), 1);
    assert!(links.open_listener(udp).is_err());
    assert!(open.0.dialled.borrow().is_empty());
}

/// The session's wake given to the QUIC links reaches both the host, for the connections it dials,
/// and the stack the links wrap, for its own; neither is woken by the giving alone but by what
/// takes it. Turned red by links that keep the wake from either
/// (`QuicLinks`'s `SessionLinks::wake_on_progress` handing it to one).
#[test]
fn the_session_s_wake_reaches_the_host_s_dials_and_the_stack_s_links() {
    use alloc::sync::Arc;
    use core::sync::atomic::{AtomicUsize, Ordering};

    struct Tally(AtomicUsize);
    impl alloc::task::Wake for Tally {
        fn wake(self: Arc<Self>) {
            self.wake_by_ref();
        }
        fn wake_by_ref(self: &Arc<Self>) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    let open = TestOpen::default();
    let mut links = links(&open);
    assert_eq!(open.0.wakes.get(), 0, "CONTROL: no wake given yet");
    let tally = Arc::new(Tally(AtomicUsize::new(0)));
    links.wake_on_progress(&core::task::Waker::from(Arc::clone(&tally)));
    assert_eq!(open.0.wakes.get(), 1, "the host keeps it for its dials");
    assert_eq!(links.links.wakes.get(), 1, "the wrapped stack keeps it");
    assert_eq!(
        tally.0.load(Ordering::Relaxed),
        2,
        "each took the session's own wake"
    );
}
