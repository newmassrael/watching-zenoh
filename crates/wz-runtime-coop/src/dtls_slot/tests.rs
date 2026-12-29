// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

extern crate std;

use core::cell::{Cell, RefCell};
use core::ffi::c_int;
use core::net::{IpAddr, Ipv4Addr};
use std::boxed::Box;
use std::collections::VecDeque;
use std::rc::Rc;
use std::string::String;
use std::vec::Vec;

use wz_session_core::byte_cells::ByteCells;
use wz_session_core::link::{LinkEndsText, LinkKind};

use super::*;
use crate::link_body::LinkBody;
use crate::session_drive::SessionDatagramLink;
use crate::stream_link::NoDial;
use crate::udp_lanes::{PortLane, SharedPort};
use crate::udp_link::{DatagramLink, OnDatagram, Received};

/// The node's own address and the address the tests dial.
const NODE: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 2));
const AT: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1)), 7447);

/// The endpoint the tests' `dtls/` dials are of.
const DIALLED: &str = "dtls/192.0.2.1:7447";

/// The stack's own datagram socket: bound at once, carrying nothing.
struct Plain(SocketAddr);

impl DatagramSocket for Plain {
    type Error = ();
    type Carried = crate::erased_socket::Present;
    type Net = ();

    fn bind(_net: &(), at: SocketAddr) -> Result<Self, ()> {
        Ok(Self(SocketAddr::new(at.ip(), 40_001)))
    }

    fn local(&self) -> SocketAddr {
        self.0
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

/// The sealed socket of a dial, as the test's host begins it: its handshake takes `looks` looks,
/// refused at the end when `refused`; each one let go is counted on `gone`.
struct Sealing {
    looks: Cell<u32>,
    refused: bool,
    gone: Rc<Cell<u32>>,
}

impl Drop for Sealing {
    fn drop(&mut self) {
        self.gone.set(self.gone.get() + 1);
    }
}

impl DatagramSocket for Sealing {
    type Error = ();
    type Carried = crate::erased_socket::Present;
    type Net = ();

    const LINK: DatagramLink = DatagramLink {
        kind: LinkKind::Dtls,
        mtu: 987,
    };

    fn bind(_net: &(), _at: SocketAddr) -> Result<Self, ()> {
        Err(())
    }

    fn local(&self) -> SocketAddr {
        SocketAddr::new(NODE, 40_002)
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
        match self.looks.get() {
            0 if self.refused => Err(()),
            0 => Ok(true),
            left => {
                self.looks.set(left - 1);
                Ok(false)
            }
        }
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

/// The port the test's host listens with: it lends each record where it queued it, as a sealed
/// port lends what its peers' sessions opened, and keeps the peers whose links are gone.
#[derive(Default)]
struct Port {
    inbound: RefCell<VecDeque<(Vec<u8>, SocketAddr)>>,
    forgotten: RefCell<Vec<SocketAddr>>,
}

impl DatagramSocket for Port {
    type Error = ();
    type Carried = crate::erased_socket::Present;
    type Net = ();

    const LENT_CAPACITY: Option<usize> = Some(987);

    const LINK: DatagramLink = DatagramLink {
        kind: LinkKind::Dtls,
        mtu: 987,
    };

    fn bind(_net: &(), _at: SocketAddr) -> Result<Self, ()> {
        Err(())
    }

    fn local(&self) -> SocketAddr {
        AT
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

    fn forget_peer(&self, peer: SocketAddr) {
        self.forgotten.borrow_mut().push(peer);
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

/// The test's host: the endpoint each dial was begun for, whether the next handshake is refused,
/// and how many sessions were let go.
#[derive(Default)]
struct Host {
    dialled: RefCell<Vec<String>>,
    refuse: Cell<bool>,
    gone: Rc<Cell<u32>>,
}

#[derive(Clone, Default)]
struct TestOpen(Rc<Host>);

impl DtlsOpen for TestOpen {
    type Session = Sealing;
    type Port = Port;

    // A dial of no endpoint has no keys, and is refused before any session is begun.
    fn dial(&self, _at: SocketAddr, peer: DialPeer<'_>) -> Result<Sealing, LinkOpenError> {
        if peer.endpoint().is_empty() {
            return Err(LinkOpenError::Unsupported);
        }
        self.0
            .dialled
            .borrow_mut()
            .push(String::from(peer.endpoint()));
        Ok(Sealing {
            looks: Cell::new(1),
            refused: self.0.refuse.get(),
            gone: Rc::clone(&self.0.gone),
        })
    }

    fn listen(
        &self,
        _at: SocketAddr,
        _endpoint: &str,
        _row: Option<usize>,
    ) -> Result<Port, LinkOpenError> {
        Ok(Port::default())
    }
}

static MADE_RX: ByteCells<66, 1> = ByteCells::new();
static MADE_TX: ByteCells<34, 1> = ByteCells::new();

/// A `dtls/` dial is made at once, its sealed socket held in the session's slot beside the stack's
/// own: a datagram link named `dtls/` toward its peer, its buffers the tables', which says it
/// carries the session only once its handshake is done, and whose session goes with it. A `udp/`
/// dial of the same stack is the stack's own, made from the start. Turned red by a `dtls/` dial
/// handed to the stack (`DtlsStack::bind_initiator_in_for`), a place that reads the sealed socket
/// as the stack's (`StackSockets`'s `DATAGRAM`), or a link that hides its socket's word
/// (`StreamFlow::sealed`).
#[test]
fn a_dtls_dial_holds_its_sealed_socket_in_the_slot_beside_the_stacks_own() {
    let open = TestOpen::default();
    let mut stack =
        IpStack::<Plain, NoDial>::new(NODE, &MADE_RX, &MADE_TX, NoDial).with_dtls(open.clone());
    let mut out = MaybeUninit::uninit();
    stack
        .bind_in_for(Locator::dtls(AT), DialPeer::of(DIALLED), &mut out)
        .expect("a dtls/ link");
    // SAFETY: `bind_in_for` answered `Ok`, so it wrote `out`.
    let link = unsafe { out.assume_init() };
    assert!(matches!(&link, LinkBody::Flow(flow) if flow.is_datagram()));
    assert_eq!(
        link.link_endpoints().as_ref().map(|ends| ends.dst.as_str()),
        Some(DIALLED)
    );
    assert_eq!(*open.0.dialled.borrow(), [DIALLED]);
    assert_eq!(MADE_TX.in_use(), 1, "the frame buffer is the table's");
    assert_eq!(link.sealed(), Ok(false), "the handshake is under way");
    assert_eq!(link.sealed(), Ok(true), "the handshake is done");
    drop(link);
    assert_eq!(open.0.gone.get(), 1, "the session goes with its link");
    assert_eq!(MADE_TX.in_use(), 0);

    let udp = stack.bind(Locator::udp(AT)).expect("the stack's udp/ link");
    assert_eq!(
        udp.link_endpoints().as_ref().map(|ends| ends.dst.as_str()),
        Some("udp/192.0.2.1:7447")
    );
    assert_eq!(udp.sealed(), Ok(true), "a udp/ link is made from the start");
    assert_eq!(
        open.0.dialled.borrow().len(),
        1,
        "a udp/ dial begins no session"
    );
}

static CLONED_RX: ByteCells<66, 2> = ByteCells::new();
static CLONED_TX: ByteCells<34, 2> = ByteCells::new();

/// A node's host and its dialler each have the stack by value, over an opener that is counted and
/// not copied: a clone dials with the same opener into the same tables, and waits as long for a
/// stream's connection. Turned red by a clone that needs every part to be `Copy`, which does not
/// build, or by one that forgets the dialler's wait.
#[test]
fn a_clone_of_a_stack_dials_with_its_opener_into_its_tables() {
    let open = TestOpen::default();
    let mut host =
        IpStack::<Plain, NoDial>::new(NODE, &CLONED_RX, &CLONED_TX, NoDial).with_dtls(open.clone());
    host.hold_dials_to(2_500);
    let mut dialler = host.clone();
    assert_eq!(dialler.ip.dial_wait_ms, 2_500);
    let (mut first, mut second) = (MaybeUninit::uninit(), MaybeUninit::uninit());
    host.bind_in_for(Locator::dtls(AT), DialPeer::of(DIALLED), &mut first)
        .expect("the host's link");
    dialler
        .bind_in_for(Locator::dtls(AT), DialPeer::of(DIALLED), &mut second)
        .expect("the dialler's link");
    // SAFETY: `bind_in_for` answered `Ok` for each, so it wrote both.
    let links = unsafe { (first.assume_init(), second.assume_init()) };
    assert_eq!(*open.0.dialled.borrow(), [DIALLED, DIALLED]);
    assert_eq!(CLONED_TX.in_use(), 2, "both dials claim from one table");
    drop(links);
    assert_eq!(open.0.gone.get(), 2);
}

static REFUSED_RX: ByteCells<66, 1> = ByteCells::new();
static REFUSED_TX: ByteCells<34, 1> = ByteCells::new();

/// A handshake the peer refuses ends its link with a cause; a `dtls/` dial of an endpoint with no
/// keys is refused as its opener refuses it, before any buffer is claimed; one while the tables
/// have no buffer free is exhausted, the session begun for it let go; a stack given no opener
/// refuses a `dtls/` locator as unsupported. Turned red by a refusal read as a handshake under
/// way, an opener's refusal read past (`DtlsStack::dial_dtls_in`), a session kept past a refused
/// claim (`IpStack::datagram_link_in_place`), or a plain stack that dials `dtls/` as another kind.
#[test]
fn a_dtls_dial_is_refused_by_its_peer_its_opener_a_full_table_and_a_plain_stack() {
    let open = TestOpen::default();
    open.0.refuse.set(true);
    let mut stack = IpStack::<Plain, NoDial>::new(NODE, &REFUSED_RX, &REFUSED_TX, NoDial)
        .with_dtls(open.clone());
    let mut out = MaybeUninit::uninit();
    stack
        .bind_in_for(Locator::dtls(AT), DialPeer::of(DIALLED), &mut out)
        .expect("a dtls/ link");
    // SAFETY: `bind_in_for` answered `Ok`, so it wrote `out`.
    let refused = unsafe { out.assume_init() };
    assert_eq!(refused.sealed(), Ok(false), "the handshake is under way");
    assert!(refused.sealed().is_err(), "the peer refused it");
    drop(refused);

    assert!(matches!(
        stack.bind(Locator::dtls(AT)),
        Err(LinkOpenError::Unsupported)
    ));
    assert_eq!(
        REFUSED_TX.in_use(),
        0,
        "the opener's refusal claimed nothing"
    );

    let held = stack.bind(Locator::udp(AT)).expect("the tables' one link");
    let mut full = MaybeUninit::uninit();
    assert!(matches!(
        stack.bind_in_for(Locator::dtls(AT), DialPeer::of(DIALLED), &mut full),
        Err(LinkOpenError::Exhausted)
    ));
    assert_eq!(
        open.0.gone.get(),
        2,
        "the session begun goes with the refusal"
    );
    drop(held);

    let mut plain = IpStack::<Plain, NoDial>::new(NODE, &REFUSED_RX, &REFUSED_TX, NoDial);
    assert!(matches!(
        plain.bind(Locator::dtls(AT)),
        Err(LinkOpenError::Unsupported)
    ));
}

static LANE_RX: ByteCells<66, 1> = ByteCells::new();
static LANE_TX: ByteCells<34, 1> = ByteCells::new();

/// The peer a listener admitted on the host's port.
const ADMITTED: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 7)), 7001);

/// A peer a listener admitted on the port the host listens with is a `dtls/` link of the same type
/// a dial makes, reading its lane of the port: sealed from the start, as the port lends a lane
/// only what a sealed session opened, and copying its records into a receive buffer of the table's
/// as a dial's link reads its own socket. Its lane's hold, which the session's pump keeps, frees
/// the peer's place at the port as it goes; the link tells the port nothing of its own. Turned red
/// by a lane that lends where the dial's socket type copies (`LaneSocket`'s `LENT_CAPACITY`), a
/// lane that waits for a handshake (`LaneSocket::sealed`), or a hold that does not forget its peer
/// (`Drop for LaneHold`).
#[test]
fn a_peer_admitted_on_the_port_is_a_sealed_dtls_link_whose_place_goes_with_its_hold() {
    let open = TestOpen::default();
    let stack =
        IpStack::<Plain, NoDial>::new(NODE, &LANE_RX, &LANE_TX, NoDial).with_dtls(open.clone());
    let port: &'static SharedPort<Port, [PortLane; 1]> = Box::leak(Box::new(SharedPort::new()));
    assert!(port
        .listen(open.listen(AT, "", None).expect("the host's port"))
        .is_ok());
    let (hold, lane) = port.reserve_lane(ADMITTED).expect("a lane for the peer");
    let mut out = MaybeUninit::uninit();
    stack
        .dtls_link_in(lane.beside(), ADMITTED, &mut out)
        .expect("the admitted peer's link");
    // SAFETY: `dtls_link_in` answered `Ok`, so it wrote `out`.
    let link = unsafe { out.assume_init() };
    assert!(matches!(&link, LinkBody::Flow(flow) if flow.is_datagram()));
    assert_eq!(
        link.link_endpoints().as_ref().map(|ends| ends.dst.as_str()),
        Some("dtls/192.0.2.7:7001")
    );
    assert_eq!(link.sealed(), Ok(true), "a lane is sealed from the start");
    assert_eq!(
        LANE_RX.in_use(),
        1,
        "the link reads into a buffer of the table's"
    );
    assert_eq!(LANE_TX.in_use(), 1);
    assert!(
        open.0.dialled.borrow().is_empty(),
        "an admission begins no dial"
    );
    let socket = port.socket().expect("the port's socket");
    drop(link);
    assert!(
        socket.forgotten.borrow().is_empty(),
        "the link forgets nothing"
    );
    drop(hold);
    assert_eq!(*socket.forgotten.borrow(), [ADMITTED]);
    assert_eq!(port.in_use(), 0);
}
