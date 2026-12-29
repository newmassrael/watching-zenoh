// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

extern crate std;

use core::cell::RefCell;
use core::ffi::c_int;
use core::net::SocketAddr;
use std::collections::VecDeque;
use std::rc::Rc;
use std::vec;
use std::vec::Vec;

use wz_session_core::link::LinkDropCause;
use wz_session_core::session_init_params::{TcpConnection, TcpMss};

use super::*;
use crate::link_storage::{RxRegion, TxRegion};
use crate::session_drive::{LinkProto, NoWaits};
use crate::stream_link::{StreamEnds, StreamSocket};
use crate::udp_link::{DatagramSocket, Received};

/// The place of the tests' links: the datagram socket and the stream they hold, as a composer
/// states it.
type Tested = crate::erased_socket::OneOf<
    crate::erased_socket::OneDatagram<Datagrams>,
    crate::erased_socket::OneStream<Stream>,
>;

/// The link the tests make, over the sockets of [`Tested`].
type LinkBody = super::LinkBody<Tested>;

const LOCAL: SocketAddr = SocketAddr::new(
    core::net::IpAddr::V4(core::net::Ipv4Addr::LOCALHOST),
    40_000,
);
const PEER: SocketAddr =
    SocketAddr::new(core::net::IpAddr::V4(core::net::Ipv4Addr::LOCALHOST), 7447);
const OTHER: SocketAddr =
    SocketAddr::new(core::net::IpAddr::V4(core::net::Ipv4Addr::LOCALHOST), 9000);

/// The handle a test socket names for its owner's wait.
const HANDLE: usize = 5;

/// The TCP connection the test's stream reads.
const CONNECTION: TcpConnection = TcpConnection {
    v6: false,
    mss: TcpMss::Read(32_768),
};

/// What the test's stream counts of its peer.
#[cfg(feature = "keeps-rest")]
const COUNTED: crate::session_drive::PeerCounts = crate::session_drive::PeerCounts {
    acked: 7,
    came: 9,
    held: 5,
};

/// The host's number a failure of the test's sockets carries.
const BROKEN_NUMBER: i32 = 104;

/// What the test's sockets were handed and what they hand the link.
#[derive(Default)]
struct Wire {
    /// Datagrams waiting to be received, each with its source.
    datagrams: RefCell<VecDeque<(Vec<u8>, SocketAddr)>>,
    /// Datagrams sent, each with its destination.
    sent: RefCell<Vec<(SocketAddr, Vec<u8>)>>,
    /// Bytes waiting to be read off the stream.
    stream: RefCell<VecDeque<u8>>,
    /// Bytes written to the stream.
    written: RefCell<Vec<u8>>,
    /// The next read fails.
    fails: Cell<bool>,
    /// The stream was shut down.
    shut: Cell<bool>,
    /// What the stream says is left until it closes at its peer's expiry.
    expiry_left_ms: Cell<Option<u64>>,
    /// The datagram socket has no room for a datagram.
    #[cfg(wz_room_promises)]
    full: Cell<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Broken;

/// A datagram socket over the test's wire.
struct Datagrams(Rc<Wire>);

impl Datagrams {
    fn take(&self, buf: &mut [u8]) -> Result<Option<Received>, Broken> {
        if self.0.fails.get() {
            return Err(Broken);
        }
        let Some((bytes, from)) = self.0.datagrams.borrow_mut().pop_front() else {
            return Ok(None);
        };
        let got = Received::copied(bytes.len(), buf.len(), from);
        buf[..got.len].copy_from_slice(&bytes[..got.len]);
        Ok(Some(got))
    }
}

impl DatagramSocket for Datagrams {
    type Error = Broken;
    type Carried = crate::erased_socket::Present;

    type Waits = NoWaits;

    type Net = ();

    fn bind(_net: &(), _at: SocketAddr) -> Result<Self, Broken> {
        Err(Broken)
    }

    fn local(&self) -> SocketAddr {
        LOCAL
    }

    fn send_to(&self, to: SocketAddr, bytes: &[u8]) -> Result<(), Broken> {
        self.0.sent.borrow_mut().push((to, bytes.to_vec()));
        Ok(())
    }

    #[cfg(wz_room_promises)]
    fn wait_to_send(&self, timeout_us: u64) -> (bool, u64) {
        assert_eq!(timeout_us, 0, "a promise waits for nothing");
        (!self.0.full.get(), 0)
    }

    fn wait_readable(&self, _timeout_ms: c_int) {}

    fn times_out(&self) -> bool {
        true
    }

    fn lost_cause_of(_error: &Broken) -> Option<LostCause> {
        Some(LostCause::OsError(BROKEN_NUMBER))
    }

    fn recv_waiting_by(
        &self,
        _right: crate::read_right::ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<Received>, Broken> {
        self.take(buf)
    }

    fn try_recv_by(
        &self,
        _right: crate::read_right::ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<Received>, Broken> {
        self.take(buf)
    }

    fn input_wait(&self) -> Option<WaitOn> {
        Some(WaitOn::Socket(HANDLE))
    }

    fn lost_datagram(_: &Broken) -> Option<crate::datagram_loss::DatagramLoss> {
        None
    }

    fn local_toward(&self, _: core::net::SocketAddr) -> core::net::SocketAddr {
        DatagramSocket::local(self)
    }

    fn interfaces_of(&self, _: core::net::IpAddr, _: &mut dyn FnMut(&str)) -> bool {
        false
    }
}

/// A connected stream over the test's wire.
struct Stream(Rc<Wire>);

impl StreamSocket for Stream {
    type Error = Broken;
    type Carried = crate::erased_socket::Present;

    fn lost_cause_of(_error: &Broken) -> LostCause {
        LostCause::OsError(BROKEN_NUMBER)
    }

    fn ends(&self) -> StreamEnds<'_> {
        StreamEnds::Ip {
            proto: LinkProto::Tcp,
            local: LOCAL,
            peer: PEER,
        }
    }

    fn write(&self, bytes: &[u8]) -> Result<usize, Broken> {
        self.0.written.borrow_mut().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn wait_readable(&self, _timeout_ms: c_int) {}

    fn try_read_by(
        &self,
        _right: crate::read_right::ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<usize>, Broken> {
        if self.0.fails.get() {
            return Err(Broken);
        }
        let mut stream = self.0.stream.borrow_mut();
        if stream.is_empty() {
            return Ok(None);
        }
        let n = stream.len().min(buf.len());
        for (at, byte) in buf.iter_mut().zip(stream.drain(..n)) {
            *at = byte;
        }
        Ok(Some(n))
    }

    fn shutdown(&self) {
        self.0.shut.set(true);
    }

    fn input_wait(&self) -> Option<WaitOn> {
        Some(WaitOn::Socket(HANDLE))
    }

    fn expiry_left_ms(&self) -> Option<u64> {
        self.0.expiry_left_ms.get()
    }

    fn tcp_connection(&self) -> Option<TcpConnection> {
        Some(CONNECTION)
    }

    #[cfg(feature = "keeps-rest")]
    fn peer_counts(&self) -> Option<crate::session_drive::PeerCounts> {
        Some(COUNTED)
    }
}

/// The datagram link over `wire` to `PEER`, written in `place`.
fn datagram_in<'a>(place: &'a mut MaybeUninit<LinkBody>, wire: &Rc<Wire>) -> &'a mut LinkBody {
    LinkBody::flow_in(place, |flow| {
        StreamFlow::with_peer_in(
            flow,
            Datagrams(Rc::clone(wire)),
            Some(PEER),
            RxRegion::own(vec![0u8; 64]),
            TxRegion::heap(2, 32),
        )
        .expect("the place holds the socket's type")
    })
}

/// The stream link over `wire`, written in `place`.
fn stream_in<'a>(place: &'a mut MaybeUninit<LinkBody>, wire: &Rc<Wire>) -> &'a mut LinkBody {
    LinkBody::flow_in(place, |flow| {
        StreamFlow::over_in(
            flow,
            Stream(Rc::clone(wire)),
            RxRegion::own(vec![0u8; 64]),
            TxRegion::heap(2, 32),
        )
        .expect("the place holds the socket's type")
    })
}

/// What one receive of `link` lent, if it lent anything.
fn received(link: &LinkBody) -> Option<Vec<u8>> {
    let mut got = None;
    link.recv_with(&mut |bytes| got = Some(bytes.to_vec()));
    got
}

/// A datagram link written where it lies is the flow at the place its variant's layout puts it,
/// framed as a datagram socket's, and every call reaches that flow: a frame sent goes whole to the
/// peer, a datagram from the peer is lent whole, one from anyone else is not. Turned red by
/// `flow_in` writing another tag, by the flow written anywhere but `align_of` of it into the link,
/// by a datagram socket's flow not framed as one, or by a call the flow answers as a stream's.
#[test]
fn a_datagram_link_written_where_it_lies_answers_as_its_flow() {
    let wire = Rc::new(Wire::default());
    let mut place = MaybeUninit::<LinkBody>::uninit();
    let at = place.as_ptr() as usize;
    let link = datagram_in(&mut place, &wire);
    let LinkBody::Flow(flow) = &*link else {
        panic!("the flow's tag");
    };
    assert!(flow.is_datagram(), "framed as a datagram socket's");
    assert_eq!(
        core::ptr::from_ref(flow) as usize - at,
        core::mem::align_of_val(flow),
        "the flow lies where the variant's layout puts it"
    );
    assert!(!link.batch_length_prefixed(), "a datagram is its own frame");
    assert_eq!(link.link_rx_capacity(), 64);

    assert_eq!(
        link.send_blocking(b"abc", Reliability::BestEffort),
        LinkSendOutcome::Sent
    );
    assert_eq!(*wire.sent.borrow(), [(PEER, b"abc".to_vec())]);

    wire.datagrams
        .borrow_mut()
        .push_back((b"stray".to_vec(), OTHER));
    wire.datagrams
        .borrow_mut()
        .push_back((b"xyz".to_vec(), PEER));
    assert_eq!(
        received(link).as_deref(),
        Some(&b"xyz"[..]),
        "the peer's, not the stray"
    );
    assert_eq!(received(link), None, "nothing more");
    assert_eq!(link.error(), None, "no read failed");
    // SAFETY: `datagram_in` wrote the link whole in `place`, dropped once, here.
    unsafe { place.assume_init_drop() };
}

/// A datagram link tells nothing its stack counts of its peer: no datagram is acknowledged. The
/// CONTROL is a stream link, which answers what its stream does. Turned red by a datagram link whose
/// socket is read as the stream's.
#[cfg(feature = "keeps-rest")]
#[test]
fn a_datagram_link_tells_no_counts_of_its_peer() {
    let wire = Rc::new(Wire::default());
    let mut place = MaybeUninit::<LinkBody>::uninit();
    assert_eq!(datagram_in(&mut place, &wire).peer_counts(), None);
    // SAFETY: `datagram_in` wrote the link whole in `place`, dropped once, here.
    unsafe { place.assume_init_drop() };
    let mut place = MaybeUninit::<LinkBody>::uninit();
    assert_eq!(
        stream_in(&mut place, &wire).peer_counts(),
        Some(COUNTED),
        "CONTROL"
    );
    // SAFETY: `stream_in` wrote the link whole in `place`, dropped once, here.
    unsafe { place.assume_init_drop() };
}

/// A datagram longer than the slots its link lends is refused through the link as too long for
/// it, its slot given back each time, and nothing reaches the peer; a datagram of the slot's length
/// is sent whole (CONTROL). Turned red by the copying send's fit test (`send_copied`) letting a
/// longer datagram into a slot, or by a refused send that keeps the slot it was granted.
#[test]
fn a_datagram_longer_than_its_links_slots_is_refused_through_the_link() {
    let wire = Rc::new(Wire::default());
    let mut place = MaybeUninit::<LinkBody>::uninit();
    let link = datagram_in(&mut place, &wire);
    let slot = link.link_mtu();
    assert_eq!(slot, 32, "the slots `datagram_in` lends");

    let long = vec![7u8; slot + 1];
    // More refusals than the link has slots: each refused send gave its slot back.
    for _ in 0..3 {
        assert_eq!(
            link.send_blocking(&long, Reliability::Reliable),
            LinkSendOutcome::Dropped(LinkDropCause::Oversize)
        );
    }
    assert!(wire.sent.borrow().is_empty(), "nothing reached the peer");

    let whole = vec![9u8; slot];
    assert_eq!(
        link.send_blocking(&whole, Reliability::Reliable),
        LinkSendOutcome::Sent,
        "CONTROL: a datagram of the slot's length"
    );
    assert_eq!(*wire.sent.borrow(), [(PEER, whole)]);
    // SAFETY: `datagram_in` wrote the link whole in `place`, dropped once, here.
    unsafe { place.assume_init_drop() };
}

/// A stream link written where it lies is the stream flow under zenoh's length: a frame sent is
/// written behind its length, a batch read behind its length is lent whole even when it arrives a
/// byte at a time, and a failed read is the link's error and its loss. Turned red by `flow_in`
/// writing another tag, by a stream's flow framed as a datagram socket's, or by the link's error
/// read from anywhere but its flow.
#[test]
fn a_stream_link_written_where_it_lies_answers_as_its_flow() {
    let wire = Rc::new(Wire::default());
    let mut place = MaybeUninit::<LinkBody>::uninit();
    let at = place.as_ptr() as usize;
    let link = stream_in(&mut place, &wire);
    let LinkBody::Flow(flow) = &*link else {
        panic!("the flow's tag");
    };
    assert!(!flow.is_datagram(), "framed as a stream's");
    assert_eq!(
        core::ptr::from_ref(flow) as usize - at,
        core::mem::align_of_val(flow)
    );
    assert!(
        link.batch_length_prefixed(),
        "zenoh's length frames each batch"
    );

    assert_eq!(
        link.send_blocking(b"abc", Reliability::Reliable),
        LinkSendOutcome::Sent
    );
    assert_eq!(*wire.written.borrow(), [3, 0, b'a', b'b', b'c']);

    for byte in [3, 0, b'x', b'y'] {
        wire.stream.borrow_mut().push_back(byte);
        assert_eq!(
            received(link),
            None,
            "a batch is lent only once it is whole"
        );
    }
    wire.stream.borrow_mut().push_back(b'z');
    assert_eq!(received(link).as_deref(), Some(&b"xyz"[..]));

    assert_eq!(link.error(), None, "CONTROL: no read failed yet");
    wire.fails.set(true);
    assert_eq!(received(link), None);
    assert_eq!(
        link.error(),
        Some(SocketFault {
            lost: Some(LostCause::OsError(BROKEN_NUMBER)),
            lost_datagram: None,
        }),
        "the failed read is the link's error"
    );
    assert!(link.lost().is_some(), "and ends it");
    // SAFETY: `stream_in` wrote the link whole in `place`, dropped once, here.
    unsafe { place.assume_init_drop() };
}

/// A stream link promises through the body the room its ring holds, until the permit drops, and
/// a datagram link the room its socket says it has, with a permit that holds nothing: a
/// promise past the stream's ring is refused, and while the promise holds a frame lent with none
/// is refused its room, which the promise's own frame is lent; a datagram link promises none while
/// its socket is full, and lends either as any, each lent its row's word. Turned red by a datagram
/// link that promises without asking its socket (`StreamFlow::promise_datagrams`), or by a body that leaves the promise or the lend of the
/// word to the trait's defaults, the trivial permit for either link, or a promise's frame lent
/// through the stream's plain lend.
#[cfg(wz_room_promises)]
#[test]
fn a_stream_link_promises_the_room_its_ring_holds_and_a_datagram_link_its_sockets() {
    let (class, priority) = (Reliability::Reliable, Priority::DEFAULT);
    let word = wz_session_core::promise_word::PromiseWord::new();
    // SAFETY: the word outlives both links and every permit of this test.
    let lend = unsafe { wz_session_core::promise_word::PromiseLend::new(&word) };
    let wire = Rc::new(Wire::default());
    let mut place = MaybeUninit::<LinkBody>::uninit();
    let link = stream_in(&mut place, &wire);
    BoxedLinkDriver::lend_promises(&*link, lend);
    assert!(
        BoxedLinkDriver::try_reserve_rooms_for(&*link, class, priority, 3).is_none(),
        "three frames past a ring of two"
    );
    let two = BoxedLinkDriver::try_reserve_rooms_for(&*link, class, priority, 2)
        .expect("the ring's two frames");
    assert!(two.is_held(), "held by the ring");
    assert!(
        BoxedLinkDriver::try_reserve_room_for(&*link, class, priority).is_none(),
        "no frame past the two promised"
    );
    assert!(
        BoxedLinkDriver::tx_lend(&*link, 16, priority).is_none(),
        "a frame with no promise is lent none of the room promised"
    );
    let lent = BoxedLinkDriver::tx_lend_promised(&*link, 16, priority)
        .expect("the promise's frame is lent its room");
    BoxedLinkDriver::tx_slot_abort(&*link, lent.grant.slot);
    drop(two);
    assert!(
        BoxedLinkDriver::try_reserve_room(&*link, priority).is_some_and(|room| room.is_held()),
        "the room is back once the permit drops"
    );
    // SAFETY: `stream_in` wrote the link whole in `place`, dropped once, here.
    unsafe { place.assume_init_drop() };
    let mut place = MaybeUninit::<LinkBody>::uninit();
    let link = datagram_in(&mut place, &wire);
    BoxedLinkDriver::lend_promises(&*link, lend);
    wire.full.set(true);
    assert!(
        BoxedLinkDriver::try_reserve_rooms_for(&*link, class, priority, 1).is_none(),
        "no room on a full socket"
    );
    wire.full.set(false);
    assert!(
        BoxedLinkDriver::try_reserve_rooms_for(&*link, class, priority, 3)
            .is_some_and(|room| !room.is_held()),
        "the room is the socket's, and the permit holds none of it"
    );
    let lent = BoxedLinkDriver::tx_lend_promised(&*link, 16, priority)
        .expect("a datagram link lends a promise's frame as any");
    BoxedLinkDriver::tx_slot_abort(&*link, lent.grant.slot);
    // SAFETY: `datagram_in` wrote the link whole in `place`, dropped once, here.
    unsafe { place.assume_init_drop() };
}

/// A place of the tests' sockets that states it carries datagram sockets alone.
#[repr(transparent)]
struct DatagramsOnly(Tested);

impl PlacedSockets for DatagramsOnly {
    const TYPES: u8 = Tested::TYPES;
    type Datagrams = crate::erased_socket::Present;
    type Streams = crate::erased_socket::Absent;

    fn rank_of(id: core::any::TypeId, flow: crate::erased_socket::Flow) -> Option<u8> {
        Tested::rank_of(id, flow)
    }

    fn with_table<W: crate::erased_socket::Side, R>(
        rank: u8,
        f: impl FnOnce(&'static crate::erased_socket::SocketOps) -> R,
    ) -> R {
        Tested::with_table::<W, R>(rank, f)
    }
}

/// A place of the tests' sockets that states it carries streams alone.
#[repr(transparent)]
struct StreamsOnly(Tested);

impl PlacedSockets for StreamsOnly {
    const TYPES: u8 = Tested::TYPES;
    type Datagrams = crate::erased_socket::Absent;
    type Streams = crate::erased_socket::Present;

    fn rank_of(id: core::any::TypeId, flow: crate::erased_socket::Flow) -> Option<u8> {
        Tested::rank_of(id, flow)
    }

    fn with_table<W: crate::erased_socket::Side, R>(
        rank: u8,
        f: impl FnOnce(&'static crate::erased_socket::SocketOps) -> R,
    ) -> R {
        Tested::with_table::<W, R>(rank, f)
    }
}

/// The stream flow over `wire`, made in `place` over the sockets of `P`.
fn stream_flow_in<'a, P: PlacedSockets>(
    place: &'a mut MaybeUninit<StreamFlow<P>>,
    wire: &Rc<Wire>,
) -> &'a mut StreamFlow<P> {
    StreamFlow::over_in(
        place,
        Stream(Rc::clone(wire)),
        RxRegion::own(vec![0u8; 64]),
        TxRegion::heap(2, 32),
    )
    .expect("the place holds the socket's type")
}

/// The datagram flow over `wire` to `PEER`, made in `place` over the sockets of `P`.
fn datagram_flow_in<'a, P: PlacedSockets>(
    place: &'a mut MaybeUninit<StreamFlow<P>>,
    wire: &Rc<Wire>,
) -> &'a mut StreamFlow<P> {
    StreamFlow::with_peer_in(
        place,
        Datagrams(Rc::clone(wire)),
        Some(PEER),
        RxRegion::own(vec![0u8; 64]),
        TxRegion::heap(2, 32),
    )
    .expect("the place holds the socket's type")
}

/// A place that carries no stream refuses a stream link made over it, where it is made: the
/// flow's reads take the place's word that every link over it is a datagram socket's. Turned
/// red by a maker (`StreamFlow::erased_in`) that makes it, which those reads would read as a
/// datagram socket's.
#[test]
#[should_panic(expected = "a link of a flow its place carries none of")]
fn a_place_that_carries_no_stream_refuses_a_stream_link() {
    let wire = Rc::new(Wire::default());
    let mut place = MaybeUninit::<StreamFlow<DatagramsOnly>>::uninit();
    stream_flow_in(&mut place, &wire);
}

/// [`a_place_that_carries_no_stream_refuses_a_stream_link`] of a datagram link over a place that
/// carries no datagram socket. Turned red by a maker that makes it.
#[test]
#[should_panic(expected = "a link of a flow its place carries none of")]
fn a_place_that_carries_no_datagram_socket_refuses_a_datagram_link() {
    let wire = Rc::new(Wire::default());
    let mut place = MaybeUninit::<StreamFlow<StreamsOnly>>::uninit();
    datagram_flow_in(&mut place, &wire);
}

/// A link over a place that carries one flow alone is made and answers as that flow, through the
/// body: a datagram link over a place of datagram sockets sends to its peer, lends its peer's
/// datagram and reads none of a stranger's; a stream link over a place of streams frames its
/// batches by their length. Turned red by a read of the place's word (`StreamFlow::datagram`)
/// that answers a datagram link as a stream's, or a stream link as a datagram socket's.
#[test]
fn a_link_over_a_place_of_one_flow_answers_as_that_flow() {
    let wire = Rc::new(Wire::default());
    let mut place = MaybeUninit::<super::LinkBody<DatagramsOnly>>::uninit();
    let link = super::LinkBody::flow_in(&mut place, |flow| datagram_flow_in(flow, &wire));
    assert!(!link.batch_length_prefixed(), "a datagram is its own frame");
    assert_eq!(
        link.send_blocking(b"abc", Reliability::BestEffort),
        LinkSendOutcome::Sent
    );
    assert_eq!(*wire.sent.borrow(), [(PEER, b"abc".to_vec())]);
    wire.datagrams
        .borrow_mut()
        .push_back((b"stray".to_vec(), OTHER));
    wire.datagrams
        .borrow_mut()
        .push_back((b"xyz".to_vec(), PEER));
    let mut got = None;
    link.recv_with(&mut |bytes| got = Some(bytes.to_vec()));
    assert_eq!(
        got.as_deref(),
        Some(&b"xyz"[..]),
        "the peer's, not the stray"
    );
    // SAFETY: `flow_in` wrote the link whole in `place`, dropped once, here.
    unsafe { place.assume_init_drop() };

    let mut place = MaybeUninit::<super::LinkBody<StreamsOnly>>::uninit();
    let link = super::LinkBody::flow_in(&mut place, |flow| stream_flow_in(flow, &wire));
    assert!(
        link.batch_length_prefixed(),
        "zenoh's length frames each batch"
    );
    assert_eq!(
        link.send_blocking(b"abc", Reliability::Reliable),
        LinkSendOutcome::Sent
    );
    assert_eq!(*wire.written.borrow(), [3, 0, b'a', b'b', b'c']);
    // SAFETY: `flow_in` wrote the link whole in `place`, dropped once, here.
    unsafe { place.assume_init_drop() };
}

/// A flow made by value is the link of its kind: the flow variant, framed as a datagram socket's
/// for a datagram socket and as a stream's for a stream. Turned red by a `From` that puts a flow
/// under another tag, or a maker that frames a flow as the other's.
#[test]
fn a_flow_made_by_value_is_the_link_of_its_kind() {
    let wire = Rc::new(Wire::default());
    let datagram: LinkBody = LinkBody::from(
        StreamFlow::initiator_in(
            Datagrams(Rc::clone(&wire)),
            PEER,
            RxRegion::own(vec![0u8; 64]),
            TxRegion::heap(2, 32),
        )
        .expect("the place holds the socket's type"),
    );
    assert!(matches!(&datagram, LinkBody::Flow(flow) if flow.is_datagram()));
    let stream: LinkBody = LinkBody::from(
        StreamFlow::over(
            Stream(Rc::clone(&wire)),
            RxRegion::own(vec![0u8; 64]),
            TxRegion::heap(2, 32),
        )
        .expect("the place holds the socket's type"),
    );
    assert!(matches!(&stream, LinkBody::Flow(flow) if !flow.is_datagram()));
    stream.close(wz_session_core::link::CloseWait::Room);
    assert!(
        wire.shut.get(),
        "the stream link's close reaches its stream"
    );
}

/// A link its owner waits for names its socket's wait, whichever its flow; a link left to its
/// loop names none. Turned red by a `wait_by_owner` that does not reach the flow.
#[test]
fn a_link_its_owner_waits_for_names_its_sockets_wait() {
    let wire = Rc::new(Wire::default());
    let mut datagram = MaybeUninit::<LinkBody>::uninit();
    let mut stream = MaybeUninit::<LinkBody>::uninit();
    for link in [
        datagram_in(&mut datagram, &wire),
        stream_in(&mut stream, &wire),
    ] {
        assert!(link.input_wait().is_none(), "CONTROL: its loop waits");
        link.wait_by_owner();
        assert!(
            matches!(link.input_wait(), Some(WaitOn::Socket(HANDLE))),
            "its owner waits on its socket"
        );
    }
    // SAFETY: each place was written whole above, and each is dropped once, here.
    unsafe {
        datagram.assume_init_drop();
        stream.assume_init_drop();
    }
    let by_value: LinkBody = LinkBody::from(
        StreamFlow::over(
            Stream(Rc::clone(&wire)),
            RxRegion::own(vec![0u8; 64]),
            TxRegion::heap(2, 32),
        )
        .expect("the place holds the socket's type"),
    )
    .waited_by_owner();
    assert!(matches!(
        by_value.input_wait(),
        Some(WaitOn::Socket(HANDLE))
    ));
}

/// A stream link answers what its stream says is left until it closes at its peer's expiry,
/// through the socket table it holds the stream by and through a shared handle on the link, and
/// a datagram link, whose socket is no secure channel's, answers none. CONTROL: the same stream
/// link while its stream closes at no date. Turned red by a link, a flow, a socket table or a
/// handle that leaves the question at the provided `None`.
#[cfg(feature = "link-expiry")]
#[test]
fn a_stream_link_answers_what_its_stream_has_left_until_its_peers_expiry() {
    let wire = Rc::new(Wire::default());
    let mut datagram = MaybeUninit::<LinkBody>::uninit();
    let mut stream = MaybeUninit::<LinkBody>::uninit();
    let over_datagrams = datagram_in(&mut datagram, &wire);
    let over_stream = stream_in(&mut stream, &wire);
    assert_eq!(
        over_stream.expiry_left_ms(),
        None,
        "CONTROL: a stream that closes at no date"
    );
    wire.expiry_left_ms.set(Some(1_500));
    assert_eq!(over_stream.expiry_left_ms(), Some(1_500));
    assert_eq!(
        over_datagrams.expiry_left_ms(),
        None,
        "a datagram link has no date"
    );
    // SAFETY: each place was written whole above, and each is dropped once, here.
    unsafe {
        datagram.assume_init_drop();
        stream.assume_init_drop();
    }
    let shared: Rc<LinkBody> = Rc::new(LinkBody::from(
        StreamFlow::over(
            Stream(Rc::clone(&wire)),
            RxRegion::own(vec![0u8; 64]),
            TxRegion::heap(2, 32),
        )
        .expect("the place holds the socket's type"),
    ));
    assert_eq!(
        <Rc<LinkBody> as SessionDatagramLink>::expiry_left_ms(&shared),
        Some(1_500)
    );
    wire.expiry_left_ms.set(Some(0));
    assert_eq!(
        <Rc<LinkBody> as SessionDatagramLink>::expiry_left_ms(&shared),
        Some(0)
    );
}

/// A stream link answers the TCP connection its stream read, which its session bounds its batch
/// by; a datagram link answers none (CONTROL). Turned red by the link leaving the question to the
/// provided answer, or by its stream flow not asking its stream.
#[test]
fn a_stream_link_answers_the_tcp_connection_its_stream_read() {
    let wire = Rc::new(Wire::default());
    let mut stream = MaybeUninit::<LinkBody>::uninit();
    assert_eq!(
        stream_in(&mut stream, &wire).tcp_connection(),
        Some(CONNECTION)
    );
    let mut datagram = MaybeUninit::<LinkBody>::uninit();
    assert_eq!(
        datagram_in(&mut datagram, &wire).tcp_connection(),
        None,
        "CONTROL: a datagram link"
    );
    // SAFETY: `stream_in` and `datagram_in` wrote each link whole in its place, each dropped
    // once, here.
    unsafe {
        stream.assume_init_drop();
        datagram.assume_init_drop();
    }
}

/// The room a link of the heap profile took on a 64-bit host while each body laid out both
/// flows, whatever its place carried: `size_of` of the body over each place of the test below,
/// read off the two-flow body. A build that paces its fragments keeps their queue in the link as well
/// (`fragment-pacing`), which the size was read without, and one whose rules ask a link's interfaces
/// keeps their names there (`link-interfaces`), as many as the build's limit says.
#[cfg(all(
    target_pointer_width = "64",
    not(any(feature = "fragment-pacing", feature = "link-interfaces"))
))]
const TWO_FLOW_BODY: usize = 448;

/// What a record of a link's ring takes in the ring's book. The size above is held to a ring of
/// [`HEAP_RING`] records, the heap form's; a build whose conduits each write (`transport-qos`) holds
/// one for each of them (`RING_RECORDS`).
#[cfg(all(
    target_pointer_width = "64",
    not(any(feature = "fragment-pacing", feature = "link-interfaces"))
))]
const RING_RECORD: usize = 24;
#[cfg(all(
    target_pointer_width = "64",
    not(any(feature = "fragment-pacing", feature = "link-interfaces"))
))]
const HEAP_RING: usize = 3;

/// What a build with `ws/` adds to a link over a place of streams, whatever the link speaks: the
/// framing is a value of the link's (`StreamFraming::Ws`), with its mask keys, its control frame
/// and its opening key. The two-flow body named its framing by type and laid out none.
#[cfg(all(
    target_pointer_width = "64",
    not(any(feature = "fragment-pacing", feature = "link-interfaces"))
))]
const WS_FRAMING: usize = if cfg!(feature = "ws") { 368 } else { 0 };

/// What a debug build adds to a link that keeps no mark of a hold of its send half: the locks each
/// send of it held, which the lockset check reads (`crate::lockset`).
#[cfg(all(
    target_pointer_width = "64",
    not(any(feature = "fragment-pacing", feature = "link-interfaces"))
))]
const SEND_LOCKSET: usize = {
    #[cfg(all(
        debug_assertions,
        feature = "std",
        feature = "runtime",
        not(feature = "keeps-rest")
    ))]
    let bytes = core::mem::size_of::<crate::lockset::Lockset>();
    #[cfg(not(all(
        debug_assertions,
        feature = "std",
        feature = "runtime",
        not(feature = "keeps-rest")
    )))]
    let bytes = 0;
    bytes
};

/// A link is no larger than the two-flow body was, over a place of datagram sockets alone, of
/// streams alone and of both: the one flow lays out the state of the kinds its place carries and
/// no more. The figures are stated, not read off the types, so a type that grows is seen here.
/// Turned red by a flow that lays out a kind's state for a place that carries none of it, or one
/// whose datagram link carries a stream's state beside its own.
#[cfg(all(
    target_pointer_width = "64",
    not(any(feature = "fragment-pacing", feature = "link-interfaces"))
))]
#[test]
fn a_link_is_no_larger_than_the_two_flow_body() {
    use crate::erased_socket::{OneDatagram, OneStream, StackSockets};
    use core::mem::size_of;

    let datagrams = size_of::<super::LinkBody<OneDatagram<Datagrams>>>();
    let streams = size_of::<super::LinkBody<OneStream<Stream>>>();
    let both =
        size_of::<super::LinkBody<StackSockets<Datagrams, Stream, crate::stream_link::NoStream>>>();
    let rings = wz_session_core::tx_ring::RING_RECORDS;
    let datagram = TWO_FLOW_BODY - RING_RECORD * HEAP_RING + RING_RECORD * rings + SEND_LOCKSET;
    let stream = datagram + WS_FRAMING;
    assert!(
        datagrams <= datagram,
        "datagram sockets alone: {datagrams} of {datagram}"
    );
    assert!(streams <= stream, "streams alone: {streams} of {stream}");
    assert!(both <= stream, "both: {both} of {stream}");
}

/// A link holds each of its parts once and nothing beside them, in every form of the build: its
/// socket, its two halves, its first failure and the state of one flow. Turned red by a field no
/// part accounts for, and by a link that holds the states of both flows.
#[test]
fn a_link_holds_each_of_its_parts_once() {
    use crate::erased_socket::{OneDatagram, OneStream, StackSockets};
    use crate::stream_link::{NoStream, StreamFlow};
    use core::mem::{align_of, size_of};

    fn held<P: crate::erased_socket::PlacedSockets>(place: &str) {
        let flow = size_of::<StreamFlow<P>>();
        assert_eq!(flow, StreamFlow::<P>::parts_size(), "a flow over {place}");
        // The link's own tag, and the room that aligns the flow behind it.
        assert_eq!(
            size_of::<super::LinkBody<P>>(),
            flow + align_of::<StreamFlow<P>>(),
            "a link over {place}"
        );
    }
    held::<OneDatagram<Datagrams>>("datagram sockets alone");
    held::<OneStream<Stream>>("streams alone");
    held::<StackSockets<Datagrams, Stream, NoStream>>("both");
}
