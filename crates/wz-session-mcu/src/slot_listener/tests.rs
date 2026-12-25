// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

extern crate std;

use super::*;
use core::cell::RefCell;
use core::ffi::c_int;
use core::net::{IpAddr, Ipv4Addr};
use std::boxed::Box;
use std::collections::VecDeque;
use std::vec::Vec;
use wz_runtime_coop::udp_link::{OnDatagram, Received};
use wz_session_core::transport_refusal::LinkOpenError;

const PORT: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 7447);
const A: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 2)), 7001);
const B: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3)), 7002);

/// An `InitSyn`'s header: the initialisation message, without its answer's flag.
const INIT_SYN: &[u8] = &[0x01];
/// A datagram that opens nothing.
const NOT_INIT: &[u8] = &[0x05, 0x00];

/// A socket that lends each datagram where it queued it.
#[derive(Default)]
struct Queue {
    inbound: RefCell<VecDeque<(Vec<u8>, SocketAddr)>>,
}

impl Queue {
    fn arrive(&self, bytes: &[u8], from: SocketAddr) {
        self.inbound.borrow_mut().push_back((bytes.to_vec(), from));
    }

    fn head(&self) -> Option<SocketAddr> {
        self.inbound.borrow().front().map(|(_, from)| *from)
    }

    fn queued(&self) -> usize {
        self.inbound.borrow().len()
    }
}

impl DatagramSocket for Queue {
    type Error = ();
    type Carried = wz_runtime_coop::erased_socket::Present;

    type Net = ();

    const LENT_CAPACITY: Option<usize> = Some(64);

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
        _right: wz_runtime_coop::read_right::ReadRight<'_>,
        _buf: &mut [u8],
    ) -> Result<Option<Received>, ()> {
        Ok(None)
    }

    fn try_recv_by(
        &self,
        _right: wz_runtime_coop::read_right::ReadRight<'_>,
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

    fn lost_cause_of(_: &()) -> Option<wz_session_core::link::LostCause> {
        None
    }

    fn lost_datagram(_: &()) -> Option<wz_runtime_coop::datagram_loss::DatagramLoss> {
        None
    }

    fn local_toward(&self, _: core::net::SocketAddr) -> core::net::SocketAddr {
        DatagramSocket::local(self)
    }

    fn interfaces_of(&self, _: core::net::IpAddr, _: &mut dyn FnMut(&str)) -> bool {
        false
    }
}

/// A listener of `N` lanes, listening, that lives as long as the test.
fn listener<const N: usize>() -> &'static SessionListener<Queue, N> {
    let listener: &'static SessionListener<Queue, N> = Box::leak(Box::new(SessionListener::new()));
    assert!(listener.listen(Queue::default()).is_ok(), "listens once");
    listener
}

fn queue<const N: usize>(listener: &SessionListener<Queue, N>) -> &Queue {
    listener.socket().expect("the listener's socket")
}

/// An `InitSyn` refused by the node's width of sequence numbers is one the listener answered with
/// nothing, beside those a table refused.
#[test]
fn a_refusal_of_the_width_counts_among_the_refused() {
    let counts = ListenerCounts {
        refused_no_lane: 1,
        refused_sn_resolution: 2,
        ..ListenerCounts::default()
    };
    assert_eq!(counts.refused(), 3);
}

/// An `InitSyn` dropped because the stack had no buffer for its session's link is one the listener
/// answered with nothing too.
#[test]
fn a_refusal_of_the_link_counts_among_the_refused() {
    let counts = ListenerCounts {
        refused_no_session_slot: 1,
        refused_no_link: 4,
        ..ListenerCounts::default()
    };
    assert_eq!(counts.refused(), 5);
}

/// A listener with no socket looks at nothing and offers nothing.
#[test]
fn a_listener_with_no_socket_passes_over_nothing() {
    let listener: &'static SessionListener<Queue, 1> = Box::leak(Box::new(SessionListener::new()));
    let pass = listener.accept_pass(&mut |_| panic!("nothing to admit"));
    assert_eq!(pass, AcceptPass::default());
    assert_eq!(listener.counts(), ListenerCounts::default());
}

/// An `InitSyn` from a peer with no session is offered with that peer, and once admitted it stays
/// at the head for the new session, whose lane the listener holds from then on: the next pass
/// leaves it there and admits nothing. The session's socket is lent the `InitSyn`. Turned red by
/// an admitted `InitSyn` taken off the queue, or a peer with a session offered again.
#[test]
fn an_init_syn_is_offered_and_left_at_the_head_for_the_session_it_opened() {
    let listener = listener::<2>();
    queue(listener).arrive(INIT_SYN, A);
    let mut admitted = Vec::new();
    let pass = listener.accept_pass(&mut |admission| {
        assert_eq!(admission.peer(), A);
        admitted.push(admission.into_link());
        Ok(())
    });
    assert_eq!(
        pass,
        AcceptPass {
            admitted: 1,
            refused: 0,
            strays: 0
        }
    );
    assert_eq!(queue(listener).head(), Some(A), "left for its session");
    assert_eq!(listener.in_use(), 1);

    let again = listener.accept_pass(&mut |_| panic!("a's peer has a session"));
    assert_eq!(again, AcceptPass::default());
    let (mut socket, _lane) = admitted.pop().expect("a's session");
    let mut buf = [0u8; 8];
    assert_eq!(socket.try_recv(&mut buf), Ok(Some(Received::whole(1, A))));
    assert_eq!(listener.counts().admitted, 1);
}

/// A datagram from a peer with no session that opens nothing is dropped and counted, and costs no
/// lane; the `InitSyn` behind it is then offered in the same pass. Turned red by a stray that stops
/// the pass, or one that is left queued.
#[test]
fn a_stray_is_dropped_and_counted_and_the_pass_goes_on() {
    let listener = listener::<1>();
    queue(listener).arrive(NOT_INIT, B);
    queue(listener).arrive(INIT_SYN, A);
    let pass = listener.accept_pass(&mut |admission| {
        drop(admission);
        Ok(())
    });
    assert_eq!(
        pass,
        AcceptPass {
            admitted: 1,
            refused: 0,
            strays: 1
        }
    );
    assert_eq!(listener.counts().strays, 1);
    assert_eq!(queue(listener).head(), Some(A));
}

/// An `InitSyn` with every lane held is dropped and counted as such, never offered. Turned red by
/// an offer past the lanes.
#[test]
fn an_init_syn_with_every_lane_held_is_dropped_and_counted() {
    let listener = listener::<1>();
    let mut held = Vec::new();
    queue(listener).arrive(INIT_SYN, A);
    listener.accept_pass(&mut |admission| {
        held.push(admission.into_link());
        Ok(())
    });
    assert!(
        queue(listener).inbound.borrow_mut().pop_front().is_some(),
        "a's session read it"
    );
    queue(listener).arrive(INIT_SYN, B);
    let pass = listener.accept_pass(&mut |_| panic!("no lane is free"));
    assert_eq!(
        pass,
        AcceptPass {
            admitted: 0,
            refused: 1,
            strays: 0
        }
    );
    assert_eq!(listener.counts().refused_no_lane, 1);
    assert_eq!(queue(listener).queued(), 0, "dropped");
    assert_eq!(listener.pool_stat("lanes").refused, 1);
}

/// Where the build keeps the mark (`pool-monitor`), the lanes say the most that belonged to a
/// session at once, and the mark stays when the sessions let their lanes go. Turned red by a pass
/// that does not note the lane it reserved, or a mark that falls with the lanes.
#[cfg(feature = "pool-monitor")]
#[test]
fn the_lanes_mark_the_most_held_at_once() {
    let listener = listener::<2>();
    let mut held = Vec::new();
    for peer in [A, B] {
        queue(listener).arrive(INIT_SYN, peer);
        let pass = listener.accept_pass(&mut |admission| {
            held.push(admission.into_link());
            Ok(())
        });
        assert_eq!(pass.admitted, 1);
        assert!(
            queue(listener).inbound.borrow_mut().pop_front().is_some(),
            "its session read it"
        );
    }
    assert_eq!(listener.in_use(), 2);
    assert_eq!(listener.pool_stat("lanes").high_water, Some(2));
    held.clear();
    assert_eq!(listener.in_use(), 0, "CONTROL: every lane let go");
    assert_eq!(
        listener.pool_stat("lanes").high_water,
        Some(2),
        "the mark stays"
    );
}

/// A refusal by a table drops the `InitSyn`, counts it by that table, and gives the lane back with
/// the admission. Turned red by a refusal counted under another table, or a lane kept.
#[test]
fn a_refused_admission_drops_the_init_syn_counts_its_table_and_frees_the_lane() {
    let listener = listener::<1>();
    queue(listener).arrive(INIT_SYN, A);
    queue(listener).arrive(INIT_SYN, B);
    let mut refusals = [
        DialRefused::Link(LinkOpenError::Exhausted),
        DialRefused::Open(OpenRefused::PumpCell),
    ]
    .into_iter();
    let pass = listener.accept_pass(&mut |_| Err(refusals.next().expect("two refusals")));
    assert_eq!(
        pass,
        AcceptPass {
            admitted: 0,
            refused: 2,
            strays: 0
        }
    );
    let counts = listener.counts();
    assert_eq!(counts.refused_no_link, 1);
    assert_eq!(counts.refused_no_pump_cell, 1);
    assert_eq!(counts.refused(), 2);
    assert_eq!(
        listener.in_use(),
        0,
        "each refused admission gave its lane back"
    );
    assert_eq!(queue(listener).queued(), 0);
}

/// A session's lane is free once its pump lets go of it, whoever still holds its socket: its
/// peer's next datagram is the listener's again, and opens nothing unless it is an `InitSyn`.
/// Turned red by a lane that outlives its hold.
#[test]
fn a_peer_whose_lane_is_given_back_is_read_by_the_listener_again() {
    let listener = listener::<1>();
    queue(listener).arrive(INIT_SYN, A);
    let mut held = Vec::new();
    listener.accept_pass(&mut |admission| {
        held.push(admission.into_link());
        Ok(())
    });
    let (mut socket, lane) = held.pop().expect("a's session");
    let mut buf = [0u8; 8];
    assert_eq!(
        socket.try_recv(&mut buf),
        Ok(Some(Received::whole(1, A))),
        "the session read its InitSyn"
    );
    drop(lane);
    assert_eq!(listener.in_use(), 0);
    queue(listener).arrive(NOT_INIT, A);
    let pass = listener.accept_pass(&mut |_| panic!("a stray opens nothing"));
    assert_eq!(pass.strays, 1, "a's datagram is no session's");
    queue(listener).arrive(INIT_SYN, A);
    let pass = listener.accept_pass(&mut |admission| {
        drop(admission);
        Ok(())
    });
    assert_eq!(pass.admitted, 1, "a's next InitSyn opens a new session");
    drop(socket);
}

/// A socket of a link's own of another type than the listener's, which reads into the buffer its
/// link hands it: a sealed dial's beside a sealed port, over one socket below.
struct Own;

impl DatagramSocket for Own {
    type Error = ();
    type Carried = wz_runtime_coop::erased_socket::Present;

    type Net = ();

    fn bind(_net: &(), _at: SocketAddr) -> Result<Self, ()> {
        Ok(Self)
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
        _right: wz_runtime_coop::read_right::ReadRight<'_>,
        _buf: &mut [u8],
    ) -> Result<Option<Received>, ()> {
        Ok(None)
    }

    fn try_recv_by(
        &self,
        _right: wz_runtime_coop::read_right::ReadRight<'_>,
        _buf: &mut [u8],
    ) -> Result<Option<Received>, ()> {
        Ok(None)
    }

    fn lost_cause_of(_: &()) -> Option<wz_session_core::link::LostCause> {
        None
    }

    fn lost_datagram(_: &()) -> Option<wz_runtime_coop::datagram_loss::DatagramLoss> {
        None
    }

    fn local_toward(&self, _: core::net::SocketAddr) -> core::net::SocketAddr {
        DatagramSocket::local(self)
    }

    fn interfaces_of(&self, _: core::net::IpAddr, _: &mut dyn FnMut(&str)) -> bool {
        false
    }
}

/// An admission taken for a stack whose links of their own hold another socket type is the same
/// lane: it reads its peer's `InitSyn` from the listener's socket, copied into the buffer its link
/// holds as that other type's links do, and its hold frees the lane. Turned red by an admission
/// that is not the listener's lane (`Admission::into_link_beside`), or a lane that lends where
/// its link's own socket type reads into a buffer (`LaneSocket`'s `LENT_CAPACITY`).
#[test]
fn an_admission_beside_another_socket_type_reads_its_lane_into_a_buffer() {
    let listener = listener::<1>();
    queue(listener).arrive(INIT_SYN, A);
    let mut held = Vec::new();
    let pass = listener.accept_pass(&mut |admission| {
        held.push(admission.into_link_beside::<Own>());
        Ok(())
    });
    assert_eq!(pass.admitted, 1);
    let (mut socket, lane) = held.pop().expect("a's session");
    assert_eq!(
        <LaneSocket<Queue, Own> as DatagramSocket>::LENT_CAPACITY,
        None
    );
    let mut buf = [0u8; 8];
    assert_eq!(
        socket.try_recv(&mut buf),
        Ok(Some(Received::whole(1, A))),
        "the session read its InitSyn off the listener's socket"
    );
    assert_eq!(queue(listener).queued(), 0);
    drop(lane);
    assert_eq!(listener.in_use(), 0);
}
