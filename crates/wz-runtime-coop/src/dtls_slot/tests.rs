// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

extern crate std;

use core::cell::{Cell, RefCell};
use core::ffi::c_int;
use core::net::{IpAddr, Ipv4Addr};
use std::rc::Rc;
use std::string::String;
use std::vec::Vec;

use wz_session_core::byte_cells::ByteCells;
use wz_session_core::link::{LinkEndsText, LinkKind};

use super::*;
use crate::link_body::LinkBody;
use crate::session_drive::SessionDatagramLink;
use crate::stream_link::NoDial;
use crate::udp_link::{DatagramLink, Received};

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

    fn recv_waiting(&self, _buf: &mut [u8]) -> Result<Option<Received>, ()> {
        Ok(None)
    }

    fn try_recv(&self, _buf: &mut [u8]) -> Result<Option<Received>, ()> {
        Ok(None)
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

    fn recv_waiting(&self, _buf: &mut [u8]) -> Result<Option<Received>, ()> {
        Ok(None)
    }

    fn try_recv(&self, _buf: &mut [u8]) -> Result<Option<Received>, ()> {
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
    type Port = Sealing;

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

    fn listen(&self, _at: SocketAddr) -> Result<Sealing, LinkOpenError> {
        Err(LinkOpenError::Unsupported)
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
