// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

extern crate std;

use super::*;
use core::cell::RefCell;
use std::boxed::Box;
use std::collections::VecDeque;
use std::vec::Vec;

/// The address the tests' socket is bound to.
const PORT: SocketAddr = SocketAddr::new(
    core::net::IpAddr::V4(core::net::Ipv4Addr::UNSPECIFIED),
    7447,
);
/// The address the tests' socket answers every peer from.
const ROUTED: SocketAddr = SocketAddr::new(
    core::net::IpAddr::V4(core::net::Ipv4Addr::new(10, 0, 0, 1)),
    7447,
);
const A: SocketAddr = SocketAddr::new(
    core::net::IpAddr::V4(core::net::Ipv4Addr::new(10, 0, 0, 2)),
    7001,
);
const B: SocketAddr = SocketAddr::new(
    core::net::IpAddr::V4(core::net::Ipv4Addr::new(10, 0, 0, 3)),
    7002,
);

/// A socket that lends each datagram where it queued it, bound on every address and named toward
/// each peer by [`ROUTED`].
#[derive(Default)]
struct Queue {
    inbound: RefCell<VecDeque<(Vec<u8>, SocketAddr)>>,
    /// The peers the socket was told the links of are gone, in order.
    #[cfg(feature = "dtls")]
    forgotten: RefCell<Vec<SocketAddr>>,
}

impl Queue {
    fn arrive(&self, bytes: &[u8], from: SocketAddr) {
        self.inbound.borrow_mut().push_back((bytes.to_vec(), from));
    }

    fn queued(&self) -> usize {
        self.inbound.borrow().len()
    }
}

impl DatagramSocket for Queue {
    type Error = ();
    type Carried = crate::erased_socket::Present;

    type Net = ();

    const LENT_CAPACITY: Option<usize> = Some(64);

    fn bind(_net: &(), _at: SocketAddr) -> Result<Self, ()> {
        Ok(Self::default())
    }

    fn local(&self) -> SocketAddr {
        PORT
    }

    fn local_toward(&self, _peer: SocketAddr) -> SocketAddr {
        ROUTED
    }

    fn send_to(&self, _to: SocketAddr, _bytes: &[u8]) -> Result<(), ()> {
        Ok(())
    }

    fn wait_readable(&self, _timeout_ms: c_int) {}

    fn times_out(&self) -> bool {
        false
    }

    fn recv_waiting_by(
        &self,
        _right: crate::read_right::ReadRight<'_>,
        _buf: &mut [u8],
    ) -> Result<Option<Received>, ()> {
        Ok(None)
    }

    fn try_recv_by(
        &self,
        _right: crate::read_right::ReadRight<'_>,
        _buf: &mut [u8],
    ) -> Result<Option<Received>, ()> {
        Ok(None)
    }

    fn lend_recv(&self, mut f: OnDatagram<'_>) -> Result<bool, ()> {
        let done = {
            let queue = self.inbound.borrow();
            let Some((bytes, from)) = queue.front() else {
                return Ok(false);
            };
            f.call(bytes, *from)
        };
        if done {
            self.inbound.borrow_mut().pop_front();
        }
        Ok(true)
    }

    #[cfg(feature = "dtls")]
    fn forget_peer(&self, peer: SocketAddr) {
        self.forgotten.borrow_mut().push(peer);
    }

    fn lost_cause_of(_: &()) -> Option<wz_session_core::link::LostCause> {
        None
    }

    fn lost_datagram(_: &()) -> Option<crate::datagram_loss::DatagramLoss> {
        None
    }

    fn interfaces_of(&self, _: core::net::IpAddr, _: &mut dyn FnMut(&str)) -> bool {
        false
    }
}

/// A port of `N` lanes, listening, that lives as long as the test.
fn port<const N: usize>() -> &'static SharedPort<Queue, [PortLane; N]> {
    let port: &'static SharedPort<Queue, [PortLane; N]> = Box::leak(Box::new(SharedPort::new()));
    assert!(port.listen(Queue::default()).is_ok(), "listens once");
    port
}

/// What a lend gives the reader, taking it off the queue.
fn taken(socket: &LaneSocket<Queue>) -> Option<(Vec<u8>, SocketAddr)> {
    let mut got = None;
    let lent = socket
        .lend_recv(OnDatagram::new(&mut |bytes: &[u8], from: SocketAddr| {
            got = Some((bytes.to_vec(), from));
            true
        }))
        .expect("the queue does not fail");
    assert_eq!(lent, got.is_some());
    got
}

/// Each lane is lent only its own peer's datagrams: another's at the head stays there, and the
/// lane finds nothing queued for it until that one is read. Turned red by a lend that does not ask
/// whose the head is.
#[test]
fn a_lane_is_lent_only_its_peers_datagrams_and_leaves_anothers_at_the_head() {
    let port = port::<2>();
    let (_a_hold, a) = port.reserve(A).expect("a lane for a");
    let (_b_hold, b) = port.reserve(B).expect("a lane for b");
    let queue = port.socket().expect("the port's socket");
    queue.arrive(b"to b", B);
    queue.arrive(b"to a", A);

    assert_eq!(taken(&a), None, "b's datagram at the head is not a's");
    assert_eq!(queue.queued(), 2, "and stays where it is");
    assert_eq!(taken(&b), Some((b"to b".to_vec(), B)));
    assert_eq!(taken(&a), Some((b"to a".to_vec(), A)));
    assert_eq!(queue.queued(), 0);
}

/// A lane's copying read takes its own datagram whole into the buffer, cut to it, and leaves
/// another's. Turned red by a copying read that bypasses the lane's lend.
#[test]
fn a_lanes_copying_read_takes_its_own_datagram_only() {
    let port = port::<2>();
    let (_a_hold, mut a) = port.reserve(A).expect("a lane for a");
    let queue = port.socket().expect("the port's socket");
    queue.arrive(b"for b", B);
    let mut buf = [0u8; 3];
    assert_eq!(a.try_recv(&mut buf), Ok(None), "b's is not a's");
    assert!(port.drop_head().expect("the queue does not fail"));
    queue.arrive(b"for a", A);
    assert_eq!(
        a.try_recv(&mut buf),
        Ok(Some(Received::cut_to(3, A))),
        "cut to the buffer, and told so"
    );
    assert_eq!(&buf, b"for");
    assert_eq!(queue.queued(), 0, "the read took it off the queue");
}

/// Dropping a lane's hold frees the lane: the port no longer holds its peer, and the link that read
/// through it, though still held, is lent nothing, its peer's datagram left for the listener.
/// Turned red by a hold whose drop leaves the lane taken.
#[test]
fn a_lane_whose_hold_is_dropped_is_free_and_its_link_is_lent_nothing() {
    let port = port::<1>();
    let (hold, a) = port.reserve(A).expect("a lane for a");
    assert_eq!(hold.peer(), Some(A));
    assert!(port.holds(A));
    assert_eq!(port.in_use(), 1);
    drop(hold);
    assert_eq!(port.in_use(), 0);
    assert!(!port.holds(A));
    let queue = port.socket().expect("the port's socket");
    queue.arrive(b"late", A);
    assert_eq!(taken(&a), None, "a lane no peer holds is lent nothing");
    assert_eq!(queue.queued(), 1);
    assert!(
        port.reserve(B).is_some(),
        "the lane is free for another peer"
    );
}

/// A port reserves no lane before it has a socket, and none once every lane is held; it takes one
/// socket, and hands a second back. Turned red by a reserve past the lanes, or a second socket
/// taken.
#[test]
fn a_port_reserves_no_lane_without_a_socket_or_past_its_lanes() {
    let port: &'static SharedPort<Queue, [PortLane; 1]> = Box::leak(Box::new(SharedPort::new()));
    assert_eq!(port.capacity(), 1);
    assert!(port.reserve(A).is_none(), "no socket yet");
    assert!(port.listen(Queue::default()).is_ok());
    assert!(
        port.listen(Queue::default()).is_err(),
        "the second is handed back"
    );
    let held = port.reserve(A).expect("the one lane");
    assert!(port.reserve(B).is_none(), "every lane is held");
    drop(held);
}

/// The head is looked at where it lies and stays; dropping it takes it off, unread. An empty queue
/// has no head and nothing to drop. Turned red by a look that takes the head.
#[test]
fn the_head_is_looked_at_in_place_and_dropped_unread() {
    let port = port::<1>();
    assert_eq!(port.head(|bytes, from| (bytes.len(), from)), Ok(None));
    assert_eq!(port.drop_head(), Ok(false));
    let queue = port.socket().expect("the port's socket");
    queue.arrive(b"xyz", B);
    assert_eq!(
        port.head(|bytes, from| (bytes.len(), from)),
        Ok(Some((3, B)))
    );
    assert_eq!(queue.queued(), 1, "a look leaves it");
    assert_eq!(port.drop_head(), Ok(true));
    assert_eq!(queue.queued(), 0);
}

/// A lane names its end by the address the socket answers its peer from; a socket of the link's
/// own is read whole, from any source, and named as it is bound. Turned red by a lane named by the
/// socket's unspecified address, or an own socket that filters by a peer.
#[test]
fn a_lane_is_named_toward_its_peer_and_an_own_socket_as_bound() {
    let port = port::<1>();
    let (_hold, a) = port.reserve(A).expect("a lane for a");
    assert_eq!(a.local(), ROUTED);

    let own = LaneSocket::<Queue>::bind(&(), PORT).expect("a socket of its own");
    assert_eq!(own.local(), PORT);
    let LaneSocket::Own(queue) = &own else {
        panic!("a bound socket is the link's own");
    };
    queue.arrive(b"any", B);
    assert_eq!(taken(&own), Some((b"any".to_vec(), B)));
}

/// A lane's hold tells the port's socket its peer's link is gone as it frees the lane, once, and a
/// lane's socket tells it nothing of its own. Turned red by a hold whose drop forgets no peer
/// (`Drop for LaneHold`), or a lane that forgets its peer as its link goes.
#[cfg(feature = "dtls")]
#[test]
fn a_lanes_hold_tells_the_port_its_peer_is_gone() {
    let port = port::<2>();
    let (a_hold, a) = port.reserve(A).expect("a lane for a");
    let (_b_hold, _b) = port.reserve(B).expect("a lane for b");
    let queue = port.socket().expect("the port's socket");
    a.forget_peer(A);
    drop(a);
    assert!(
        queue.forgotten.borrow().is_empty(),
        "a lane's link forgets nothing"
    );
    drop(a_hold);
    assert_eq!(*queue.forgotten.borrow(), [A]);
    assert!(!port.holds(A) && port.holds(B));
}

/// A socket of a link's own of another type than the port's: a sealed dial's, which reads into the
/// buffer its link hands it, is sealed once its handshake is done and names its timer.
#[cfg(feature = "dtls")]
#[derive(Default)]
struct Sealing {
    done: core::cell::Cell<bool>,
    forgotten: RefCell<Vec<SocketAddr>>,
}

#[cfg(feature = "dtls")]
impl DatagramSocket for Sealing {
    type Error = ();
    type Carried = crate::erased_socket::Present;

    type Net = ();

    fn bind(_net: &(), _at: SocketAddr) -> Result<Self, ()> {
        Ok(Self::default())
    }

    fn local(&self) -> SocketAddr {
        PORT
    }

    fn send_to(&self, _to: SocketAddr, _bytes: &[u8]) -> Result<(), ()> {
        Ok(())
    }

    fn wait_readable(&self, _timeout_ms: c_int) {}

    fn times_out(&self) -> bool {
        false
    }

    fn recv_waiting_by(
        &self,
        _right: crate::read_right::ReadRight<'_>,
        _buf: &mut [u8],
    ) -> Result<Option<Received>, ()> {
        Ok(None)
    }

    fn try_recv_by(
        &self,
        _right: crate::read_right::ReadRight<'_>,
        _buf: &mut [u8],
    ) -> Result<Option<Received>, ()> {
        Ok(None)
    }

    fn sealed(&self) -> Result<bool, ()> {
        Ok(self.done.get())
    }

    fn step_due_ms(&self) -> Option<u64> {
        Some(5)
    }

    fn keeps_timer(&self) -> bool {
        true
    }

    fn forget_peer(&self, peer: SocketAddr) {
        self.forgotten.borrow_mut().push(peer);
    }

    fn unsealed_cause_of(_: &()) -> wz_session_core::link::LostCause {
        wz_session_core::link::LostCause::Timeout
    }

    fn lost_cause_of(_: &()) -> Option<wz_session_core::link::LostCause> {
        None
    }

    fn lost_datagram(_: &()) -> Option<crate::datagram_loss::DatagramLoss> {
        None
    }

    fn local_toward(&self, _: core::net::SocketAddr) -> core::net::SocketAddr {
        DatagramSocket::local(self)
    }

    fn interfaces_of(&self, _: core::net::IpAddr, _: &mut dyn FnMut(&str)) -> bool {
        false
    }
}

/// Beside a socket of the link's own of another type, a lane reads the port, copying its peer's
/// datagram into the link's buffer as that type is read, and is sealed from the start with no
/// timer of its own; a socket of the link's own answers for itself. Turned red by a lane that
/// lends where its link's own socket reads into a buffer (`LaneSocket`'s `LENT_CAPACITY`), a lane
/// whose `sealed`, `step_due_ms` or `forget_peer` are not its own, or an own socket's, or why it
/// was not made, not forwarded.
#[cfg(feature = "dtls")]
#[test]
fn a_lane_beside_another_socket_type_reads_the_port_and_an_own_socket_answers_for_itself() {
    assert_eq!(
        <LaneSocket<Queue, Sealing> as DatagramSocket>::LENT_CAPACITY,
        None
    );
    let port = port::<1>();
    let (_hold, lane) = port.reserve_lane(A).expect("a lane for a");
    let mut lane = lane.beside::<Sealing>();
    assert_eq!(lane.sealed(), Ok(true));
    assert_eq!((lane.step_due_ms(), lane.keeps_timer()), (None, false));
    let queue = port.socket().expect("the port's socket");
    queue.arrive(b"for a", A);
    let mut buf = [0u8; 8];
    assert_eq!(lane.try_recv(&mut buf), Ok(Some(Received::whole(5, A))));
    assert_eq!(&buf[..5], b"for a");
    lane.forget_peer(A);
    assert!(queue.forgotten.borrow().is_empty());

    let own = LaneSocket::<Queue, Sealing>::bind(&(), PORT).expect("a socket of its own");
    assert_eq!(own.sealed(), Ok(false), "its handshake is under way");
    assert_eq!((own.step_due_ms(), own.keeps_timer()), (Some(5), true));
    let LaneSocket::Own(sealing) = &own else {
        panic!("a bound socket is the link's own");
    };
    sealing.done.set(true);
    assert_eq!(own.sealed(), Ok(true));
    own.forget_peer(B);
    assert_eq!(*sealing.forgotten.borrow(), [B]);
    assert_eq!(
        LaneSocket::<Queue, Sealing>::unsealed_cause_of(&()),
        wz_session_core::link::LostCause::Timeout,
        "why its own socket's layer was not made"
    );
}
