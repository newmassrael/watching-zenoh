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
type Tested = crate::erased_socket::OneOf<Datagrams, Stream>;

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

    fn wait_readable(&self, _timeout_ms: c_int) {}

    fn times_out(&self) -> bool {
        true
    }

    fn lost_cause_of(_error: &Broken) -> Option<LostCause> {
        Some(LostCause::OsError(BROKEN_NUMBER))
    }

    fn recv_waiting(&self, buf: &mut [u8]) -> Result<Option<Received>, Broken> {
        self.take(buf)
    }

    fn try_recv(&self, buf: &mut [u8]) -> Result<Option<Received>, Broken> {
        self.take(buf)
    }

    fn input_wait(&self) -> Option<WaitOn> {
        Some(WaitOn::Socket(HANDLE))
    }
}

/// A connected stream over the test's wire.
struct Stream(Rc<Wire>);

impl StreamSocket for Stream {
    type Error = Broken;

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

    fn try_read(&self, buf: &mut [u8]) -> Result<Option<usize>, Broken> {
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
}

/// The datagram link over `wire` to `PEER`, written in `place`.
fn datagram_in<'a>(place: &'a mut MaybeUninit<LinkBody>, wire: &Rc<Wire>) -> &'a mut LinkBody {
    LinkBody::datagram_in(place, |flow| {
        DatagramFlow::with_peer_in(
            flow,
            Datagrams(Rc::clone(wire)),
            Some(PEER),
            RxRegion::own(vec![0u8; 64]),
            TxRegion::heap(2, 32),
        )
    })
}

/// The stream link over `wire`, written in `place`.
fn stream_in<'a>(place: &'a mut MaybeUninit<LinkBody>, wire: &Rc<Wire>) -> &'a mut LinkBody {
    LinkBody::stream_in(place, |flow| {
        StreamFlow::over_in(
            flow,
            Stream(Rc::clone(wire)),
            RxRegion::own(vec![0u8; 64]),
            TxRegion::heap(2, 32),
        )
    })
}

/// What one receive of `link` lent, if it lent anything.
fn received(link: &LinkBody) -> Option<Vec<u8>> {
    let mut got = None;
    link.recv_with(&mut |bytes| got = Some(bytes.to_vec()));
    got
}

/// A datagram link written where it lies is the datagram flow at the place its variant's layout
/// puts it, and every call reaches that flow: a frame sent goes whole to the peer, a datagram
/// from the peer is lent whole, one from anyone else is not. Turned red by `datagram_in` writing
/// the stream's tag, by the flow written anywhere but `align_of` of it into the link, or by a call
/// the link answers from another flow than its own.
#[test]
fn a_datagram_link_written_where_it_lies_answers_as_its_flow() {
    let wire = Rc::new(Wire::default());
    let mut place = MaybeUninit::<LinkBody>::uninit();
    let at = place.as_ptr() as usize;
    let link = datagram_in(&mut place, &wire);
    let LinkBody::Datagram(flow) = &*link else {
        panic!("the datagram tag");
    };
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
/// byte at a time, and a failed read is the link's error and its loss. Turned red by `stream_in`
/// writing the datagram's tag, or by the link's error read from anywhere but its flow.
#[test]
fn a_stream_link_written_where_it_lies_answers_as_its_flow() {
    let wire = Rc::new(Wire::default());
    let mut place = MaybeUninit::<LinkBody>::uninit();
    let at = place.as_ptr() as usize;
    let link = stream_in(&mut place, &wire);
    let LinkBody::Stream(flow) = &*link else {
        panic!("the stream tag");
    };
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
/// a datagram link the trivial room of a socket that takes each datagram whole at its send: a
/// promise past the stream's ring is refused, and while the promise holds a frame lent with none
/// is refused its room, which the promise's own frame is lent; a datagram link lends either as
/// any, each lent its row's word. Turned red by a body that leaves the promise or the lend of the
/// word to the trait's defaults, the trivial permit for either link, or a promise's frame lent
/// through the stream's plain lend.
#[cfg(wz_room_promises)]
#[test]
fn a_stream_link_promises_the_room_its_ring_holds_and_a_datagram_link_the_trivial_room() {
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
    assert!(
        BoxedLinkDriver::try_reserve_rooms_for(&*link, class, priority, 3)
            .is_some_and(|room| !room.is_held()),
        "a datagram link promises the trivial room"
    );
    let lent = BoxedLinkDriver::tx_lend_promised(&*link, 16, priority)
        .expect("a datagram link lends a promise's frame as any");
    BoxedLinkDriver::tx_slot_abort(&*link, lent.grant.slot);
    // SAFETY: `datagram_in` wrote the link whole in `place`, dropped once, here.
    unsafe { place.assume_init_drop() };
}

/// The flows of a body that holds datagram links alone.
struct DatagramsAlone;

impl Flows for DatagramsAlone {
    const DATAGRAM: bool = true;
    const STREAM: bool = false;
}

/// The flows of a body that holds stream links alone.
struct StreamsAlone;

impl Flows for StreamsAlone {
    const DATAGRAM: bool = false;
    const STREAM: bool = true;
}

/// A body of flows `K`.
type BodyOf<K> = super::LinkBody<Tested, Cell<bool>, NoLink, K>;

/// The stream flow over `wire`, made in `place`.
fn stream_flow_in<'a>(
    place: &'a mut MaybeUninit<StreamFlow<Tested>>,
    wire: &Rc<Wire>,
) -> &'a mut StreamFlow<Tested> {
    StreamFlow::over_in(
        place,
        Stream(Rc::clone(wire)),
        RxRegion::own(vec![0u8; 64]),
        TxRegion::heap(2, 32),
    )
}

/// The datagram flow over `wire` to `PEER`, made in `place`.
fn datagram_flow_in<'a>(
    place: &'a mut MaybeUninit<DatagramFlow<Tested>>,
    wire: &Rc<Wire>,
) -> &'a mut DatagramFlow<Tested> {
    DatagramFlow::with_peer_in(
        place,
        Datagrams(Rc::clone(wire)),
        Some(PEER),
        RxRegion::own(vec![0u8; 64]),
        TxRegion::heap(2, 32),
    )
}

/// A body that holds no stream link makes none, in place or by value, and its maker is not run,
/// while its datagram link is made and answers as any body's (CONTROL). Turned red by
/// `try_stream_in` or `Held::stream` reading another fact than `K::STREAM`, or by a
/// refused `try_stream_in` that runs `make`.
#[test]
fn a_body_that_holds_no_stream_link_makes_none() {
    let wire = Rc::new(Wire::default());
    let mut place = MaybeUninit::<BodyOf<DatagramsAlone>>::uninit();
    let made = BodyOf::<DatagramsAlone>::try_stream_in(&mut place, |_| {
        unreachable!("the maker of a refused link is not run")
    });
    assert!(made.is_none(), "no stream link");
    let flow = StreamFlow::<Tested>::over(
        Stream(Rc::clone(&wire)),
        RxRegion::own(vec![0u8; 64]),
        TxRegion::heap(2, 32),
    );
    assert!(Held::<_, DatagramsAlone>::stream(flow).is_none());

    let link =
        BodyOf::<DatagramsAlone>::try_datagram_in(&mut place, |flow| datagram_flow_in(flow, &wire))
            .expect("CONTROL: its datagram link is made");
    assert_eq!(
        link.send_blocking(b"abc", Reliability::BestEffort),
        LinkSendOutcome::Sent,
        "CONTROL: and sends"
    );
    assert_eq!(*wire.sent.borrow(), [(PEER, b"abc".to_vec())]);
    // SAFETY: `try_datagram_in` wrote the link whole in `place`, dropped once, here.
    unsafe { place.assume_init_drop() };
}

/// [`a_body_that_holds_no_stream_link_makes_none`] of the datagram flow. Turned red by
/// `try_datagram_in` or `Held::datagram` reading another fact than `K::DATAGRAM`.
#[test]
fn a_body_that_holds_no_datagram_link_makes_none() {
    let wire = Rc::new(Wire::default());
    let mut place = MaybeUninit::<BodyOf<StreamsAlone>>::uninit();
    let made = BodyOf::<StreamsAlone>::try_datagram_in(&mut place, |_| {
        unreachable!("the maker of a refused link is not run")
    });
    assert!(made.is_none(), "no datagram link");
    let flow = DatagramFlow::<Tested>::initiator_in(
        Datagrams(Rc::clone(&wire)),
        PEER,
        RxRegion::own(vec![0u8; 64]),
        TxRegion::heap(2, 32),
    );
    assert!(Held::<_, StreamsAlone>::datagram(flow).is_none());

    let link =
        BodyOf::<StreamsAlone>::try_stream_in(&mut place, |flow| stream_flow_in(flow, &wire))
            .expect("CONTROL: its stream link is made");
    assert!(
        link.batch_length_prefixed(),
        "CONTROL: and answers as a stream"
    );
    // SAFETY: `try_stream_in` wrote the link whole in `place`, dropped once, here.
    unsafe { place.assume_init_drop() };
}

/// A flow made by value is the link of its kind: the datagram flow the datagram variant, the
/// stream flow the stream variant. Turned red by a `From` that puts a flow under the other tag.
#[test]
fn a_flow_made_by_value_is_the_link_of_its_kind() {
    let wire = Rc::new(Wire::default());
    let datagram: LinkBody = LinkBody::from(DatagramFlow::initiator_in(
        Datagrams(Rc::clone(&wire)),
        PEER,
        RxRegion::own(vec![0u8; 64]),
        TxRegion::heap(2, 32),
    ));
    assert!(matches!(datagram, LinkBody::Datagram(_)));
    let stream: LinkBody = LinkBody::from(StreamFlow::over(
        Stream(Rc::clone(&wire)),
        RxRegion::own(vec![0u8; 64]),
        TxRegion::heap(2, 32),
    ));
    assert!(matches!(stream, LinkBody::Stream(_)));
    stream.close_blocking();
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
    let by_value: LinkBody = LinkBody::from(StreamFlow::over(
        Stream(Rc::clone(&wire)),
        RxRegion::own(vec![0u8; 64]),
        TxRegion::heap(2, 32),
    ))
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
    let shared: Rc<LinkBody> = Rc::new(LinkBody::from(StreamFlow::over(
        Stream(Rc::clone(&wire)),
        RxRegion::own(vec![0u8; 64]),
        TxRegion::heap(2, 32),
    )));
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
