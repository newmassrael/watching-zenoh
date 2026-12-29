// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

extern crate std;

use super::*;
use alloc::collections::VecDeque;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::{Cell, RefCell};
use core::ffi::c_int;
use core::net::{IpAddr, Ipv4Addr};

use wz_session_core::link::{BoxedLinkDriver, LinkEndsText, LinkKind, LinkSendOutcome};
use wz_session_core::reliability::Reliability;

use crate::erased_socket::{OneDatagram, OneOf};
use crate::ip_stack::{IpLinks, IpSockets};
use crate::link_cells::OneTask;
use crate::session_drive::{
    HeldDial, LinkListener, NoWaits, OpenedLink, SessionDatagramLink, WaitOn,
};
use crate::stream_link::NoDial;
use crate::udp_link::{DatagramLink, DatagramSocket, LinkSocket, NoDatagram, Received};

/// The longest frame one record of the test's sessions carries.
const MTU: usize = 987;

/// The datagrams queued for one end: each with the address it came from or goes to.
type Wire = Rc<RefCell<VecDeque<(SocketAddr, Vec<u8>)>>>;

/// The node's own address, the address the tests dial and listen on, and the dialler's end.
const NODE: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1));
const AT: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1)), 7447);
const DIALLER: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 2)), 40_000);

/// An `InitSyn` header and a byte: what opens a session.
const SYN: &[u8] = &[0x01, 0x09];

/// A session of the test, as the host's socket of a dial or of a port: it reads `inbound`, each
/// datagram from the address queued with it, and queues what it sends on `out` with the address it
/// goes to; its handshake takes `looks` looks, refused at the end when `refused`; its own layer is
/// next due when `due` says; a wait finds its input by `wait`; each peer whose link closed is
/// written to `forgotten`.
struct Session {
    local: SocketAddr,
    inbound: Wire,
    out: Wire,
    looks: Cell<u32>,
    refused: bool,
    due: Rc<Cell<Option<u64>>>,
    wait: Option<WaitOn>,
    forgotten: Rc<RefCell<Vec<SocketAddr>>>,
}

impl DatagramSocket for Session {
    type Error = ();

    type Waits = NoWaits;

    type Carried = crate::erased_socket::Present;

    type Net = ();

    const LINK: DatagramLink = DatagramLink {
        kind: LinkKind::Dtls,
        mtu: MTU,
    };

    fn bind(_net: &(), _at: SocketAddr) -> Result<Self, ()> {
        Err(())
    }

    fn local(&self) -> SocketAddr {
        self.local
    }

    fn send_to(&self, to: SocketAddr, bytes: &[u8]) -> Result<(), ()> {
        self.out.borrow_mut().push_back((to, bytes.to_vec()));
        Ok(())
    }

    fn wait_readable(&self, _timeout_ms: c_int) {}

    fn times_out(&self) -> bool {
        false
    }

    #[cfg(feature = "fragment-pacing")]
    const HOLDS: bool = true;

    fn recv_waiting_by(
        &self,
        right: crate::read_right::ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<Received>, ()> {
        self.try_recv_by(right, buf)
    }

    fn try_recv_by(
        &self,
        _right: crate::read_right::ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<Received>, ()> {
        let Some((from, datagram)) = self.inbound.borrow_mut().pop_front() else {
            return Ok(None);
        };
        let got = Received::copied(datagram.len(), buf.len(), from);
        buf[..got.len].copy_from_slice(&datagram[..got.len]);
        Ok(Some(got))
    }

    fn step_due_ms(&self) -> Option<u64> {
        self.due.get()
    }

    fn keeps_timer(&self) -> bool {
        true
    }

    fn input_wait(&self) -> Option<WaitOn> {
        self.wait
    }

    fn forget_peer(&self, peer: SocketAddr) {
        self.forgotten.borrow_mut().push(peer);
    }

    // A dial's handshake takes `looks` looks, refused at the end when `refused`.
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

/// The host's DTLS stack, as the test keeps it: the endpoint each dial was asked for, the
/// addresses each port was bound at, the wires of the dial and of the port, whether the next
/// handshake is refused, and when the port's socket is next due.
#[derive(Default)]
struct Host {
    dialled: RefCell<Vec<String>>,
    listened: RefCell<Vec<(SocketAddr, String, Option<usize>)>>,
    to_dialler: Wire,
    from_dialler: Wire,
    to_port: Wire,
    from_port: Wire,
    refuse: Cell<bool>,
    due: Rc<Cell<Option<u64>>>,
    /// What a wait finds a dial's input by, and when a dial's session is next due.
    dial_wait: Cell<Option<WaitOn>>,
    dial_due: Rc<Cell<Option<u64>>>,
    /// The peers whose link over the port closed.
    forgotten: Rc<RefCell<Vec<SocketAddr>>>,
}

#[derive(Clone, Default)]
struct TestOpen(Rc<Host>);

impl DtlsOpen for TestOpen {
    type Session = Session;
    type Port = Session;

    // A dial's handshake takes one look more than the one that begins it.
    fn dial(&self, at: SocketAddr, peer: DialPeer<'_>) -> Result<Session, LinkOpenError> {
        let _ = at;
        self.0
            .dialled
            .borrow_mut()
            .push(String::from(peer.endpoint()));
        Ok(Session {
            local: DIALLER,
            inbound: Rc::clone(&self.0.to_dialler),
            out: Rc::clone(&self.0.from_dialler),
            looks: Cell::new(1),
            refused: self.0.refuse.get(),
            due: Rc::clone(&self.0.dial_due),
            wait: self.0.dial_wait.get(),
            forgotten: Rc::default(),
        })
    }

    fn listen(
        &self,
        at: SocketAddr,
        endpoint: &str,
        row: Option<usize>,
    ) -> Result<Session, LinkOpenError> {
        self.0
            .listened
            .borrow_mut()
            .push((at, String::from(endpoint), row));
        Ok(Session {
            local: at,
            inbound: Rc::clone(&self.0.to_port),
            out: Rc::clone(&self.0.from_port),
            looks: Cell::new(0),
            refused: false,
            due: Rc::clone(&self.0.due),
            wait: None,
            forgotten: Rc::clone(&self.0.forgotten),
        })
    }
}

/// The place the stack's links hold their sockets in: its own, a dial's session and a port
/// peer's share of the port, each through its table.
type Place = OneOf<
    IpSockets<NoDatagram, NoDial, NoDial, OneTask>,
    OneOf<OneDatagram<Session>, OneDatagram<LinkSocket<Session, <OneTask as CountKind>::Shared>>>,
>;

type Stack = IpLinks<
    NoDatagram,
    NoDial,
    NoDial,
    crate::group_transport::NoGroups,
    OneTask,
    crate::ip_link::NoLink,
    Place,
>;

/// The DTLS links of the test over a stack that carries no link of its own.
fn links(open: &TestOpen) -> DtlsLinks<Stack, TestOpen> {
    let stack: Stack = IpLinks::<NoDatagram, NoDial>::new(NODE, NoDial).placed_in::<Place>();
    DtlsLinks::new(stack, open.clone())
}

/// The links the stack hands its sessions, a DTLS link among them.
type Pump = <Stack as SessionLinks>::Pump;

/// A dial of the DTLS links, as a holder that keeps its link in a cell of its own holds it.
type Held =
    HeldDial<<DtlsLinks<Stack, TestOpen> as SessionLinks>::Dial, <Stack as SessionLinks>::Body>;

/// The dial of `to` as an address of `peer`, held as a holder that keeps its link in a cell
/// of its own holds it.
fn held_for(
    links: &DtlsLinks<Stack, TestOpen>,
    to: Locator,
    peer: DialPeer<'_>,
) -> Result<Held, LinkOpenError> {
    HeldDial::begin(&links.link_cells(), |keep, place| {
        links.begin_initiator_for(to, peer, keep, place)
    })
}

/// The text a link reports as the end it writes to.
fn dst(link: &OpenedLink<Pump>) -> Option<String> {
    link.sink()
        .link_endpoints()
        .map(|ends| String::from(ends.dst.as_str()))
}

/// A dial makes its link at once, of the stack's own type: it names itself `dtls/` to its peer,
/// carries at most what one record does, says it carries the session only once its handshake is
/// done, and sends and reads each batch as one datagram of the session. Turned red by a dial that
/// waits for the handshake before it answers (`DtlsLinks::dial_dtls`), a link that says it is
/// sealed before its socket does (`StreamFlow::sealed`), or a link placed with the kind of a
/// `udp/` one.
#[test]
fn a_dial_makes_its_dtls_link_at_once_and_its_handshake_seals_it() {
    let open = TestOpen::default();
    let links = links(&open);
    let mut dial = held_for(
        &links,
        Locator::dtls(AT),
        DialPeer::of("dtls/192.0.2.1:7447"),
    )
    .expect("a dial");
    let dialled = match dial.poll() {
        Some(Ok(link)) => link,
        _ => panic!("the dial's link is made at once"),
    };
    assert!(dial.poll().is_none(), "a dial answers once");
    assert_eq!(*open.0.dialled.borrow(), ["dtls/192.0.2.1:7447"]);
    assert_eq!(dst(&dialled).as_deref(), Some("dtls/192.0.2.1:7447"));
    assert_eq!(dialled.sink().link_kind(), Some(LinkKind::Dtls));
    assert_eq!(dialled.sink().link_mtu(), MTU);
    assert_eq!(
        dialled.pump().sealed(),
        Ok(false),
        "the handshake is under way"
    );
    assert_eq!(dialled.pump().sealed(), Ok(true), "the handshake is done");
    assert_eq!(
        dialled
            .sink()
            .send_blocking(b"abc", Reliability::BestEffort),
        LinkSendOutcome::Sent
    );
    assert_eq!(
        open.0.from_dialler.borrow_mut().pop_front(),
        Some((AT, b"abc".to_vec()))
    );
    open.0
        .to_dialler
        .borrow_mut()
        .push_back((AT, b"xyz".to_vec()));
    let mut got = Vec::new();
    assert!(dialled
        .pump()
        .recv_with(&mut |batch| got.extend_from_slice(batch)));
    assert_eq!(got, b"xyz");
}

/// A `dtls/` link its owner waits on waits on the input of its session's socket, and is stepped
/// at its session's timer, read as it stands: what the dial's handshake wakes its owner by. Turned
/// red by a link that hides its socket's timer (`StreamFlow::step_due_ms`), or that
/// says it keeps none (`StreamFlow::keeps_timer`).
#[test]
fn a_dtls_link_waits_on_its_sockets_input_and_its_sessions_timer() {
    let open = TestOpen::default();
    open.0.dial_wait.set(Some(WaitOn::Socket(5)));
    open.0.dial_due.set(Some(40));
    let links = links(&open).waited_by_owner();
    let link = links
        .open_initiator(Locator::dtls(AT))
        .expect("a link made at once");
    assert_eq!(link.pump().input_wait(), Some(WaitOn::Socket(5)));
    assert_eq!(link.pump().step_due_ms(), Some(40));
    assert!(link.pump().keeps_timer(), "a link asked for its timer");
    open.0.dial_due.set(Some(0));
    assert_eq!(link.pump().step_due_ms(), Some(0), "read as it stands");
}

/// A handshake the peer refuses ends its link: the link says so, as the cause its session reads
/// as the link's loss. A `dtls/` open makes its link at once as a dial does, a session begun for
/// it; a locator of another kind is the stack's, which begins no session. Turned red by a refusal
/// read as a handshake under way (`StreamFlow::sealed`), or an `open_initiator` that refuses a
/// `dtls/` locator.
#[test]
fn a_refused_handshake_ends_its_link_and_an_open_makes_one_at_once() {
    let open = TestOpen::default();
    open.0.refuse.set(true);
    let links = links(&open);
    let mut dial = links.begin_initiator(Locator::dtls(AT)).expect("a dial");
    let dialled = match dial.poll() {
        Some(Ok(link)) => link,
        _ => panic!("the dial's link is made at once"),
    };
    assert_eq!(
        dialled.pump().sealed(),
        Ok(false),
        "the handshake is under way"
    );
    assert!(dialled.pump().sealed().is_err(), "the peer refused it");
    drop(dialled);
    open.0.refuse.set(false);
    let opened = links
        .open_initiator(Locator::dtls(AT))
        .expect("a link made at once");
    assert_eq!(opened.sink().link_kind(), Some(LinkKind::Dtls));
    assert_eq!(open.0.dialled.borrow().len(), 2, "the open began one too");
    assert!(matches!(
        links.begin_initiator(Locator::udp(AT)),
        Err(LinkOpenError::Unsupported)
    ));
    assert_eq!(
        open.0.dialled.borrow().len(),
        2,
        "a udp/ locator is the stack's"
    );
}

/// A `dtls/` port listens over the host's socket, named `dtls/` at its address, and each peer
/// whose session hands up an `InitSyn` is a link of its own, named `dtls/` toward the peer, whose
/// replies leave by the port to that peer. Links whose session lent their ports nothing open no
/// port and bind no socket. Turned red by a port that names itself `udp/` (`DatagramPort::local`),
/// or one bound before its memory is had (`IpLinks::datagram_port`).
#[test]
fn a_dtls_port_takes_each_peer_its_socket_hands_up_as_a_link() {
    let open = TestOpen::default();
    let bare = links(&open);
    assert!(matches!(
        bare.open_listener(Locator::dtls(AT)),
        Err(LinkOpenError::Exhausted)
    ));
    assert!(open.0.listened.borrow().is_empty(), "no socket bound");

    let mut links = links(&open);
    let (ports, _slots) = crate::udp_link::leaked_ports(2, 4, 64);
    assert!(
        links.lend_ports(ports).is_ok(),
        "the heap has room for the book"
    );
    let named = "dtls/192.0.2.1:7447";
    let port = links
        .open_listener_for(Locator::dtls(AT), named, Some(3))
        .expect("a port");
    assert_eq!(port.local(), Locator::dtls(AT));
    assert_eq!(
        *open.0.listened.borrow(),
        [(AT, String::from(named), Some(3))],
        "the host finds the port's keys by them"
    );
    open.0
        .to_port
        .borrow_mut()
        .push_back((DIALLER, SYN.to_vec()));
    let accepted = port
        .accepted()
        .expect("a readable port")
        .expect("the peer's link");
    assert_eq!(dst(&accepted).as_deref(), Some("dtls/10.0.0.2:40000"));
    assert_eq!(accepted.sink().link_kind(), Some(LinkKind::Dtls));
    assert_eq!(
        accepted
            .sink()
            .send_blocking(b"ack", Reliability::BestEffort),
        LinkSendOutcome::Sent
    );
    assert_eq!(
        open.0.from_port.borrow_mut().pop_front(),
        Some((DIALLER, b"ack".to_vec()))
    );
}

/// The link a `dtls/` port handed up for a peer closes, and the port's socket is told the peer's
/// link is gone, so the session it keeps for the peer ends there. The CONTROL is the socket told
/// nothing while the link is up. Turned red by a port that lets a peer's link go without telling
/// its socket (`UdpPort::forget`).
#[test]
fn a_dtls_ports_socket_is_told_when_a_peers_link_closes() {
    let open = TestOpen::default();
    let mut links = links(&open);
    let (ports, _slots) = crate::udp_link::leaked_ports(2, 4, 64);
    assert!(links.lend_ports(ports).is_ok());
    let port = links.open_listener(Locator::dtls(AT)).expect("a port");
    open.0
        .to_port
        .borrow_mut()
        .push_back((DIALLER, SYN.to_vec()));
    let accepted = port
        .accepted()
        .expect("a readable port")
        .expect("the peer's link");
    assert!(
        open.0.forgotten.borrow().is_empty(),
        "CONTROL: the link is up"
    );
    drop(accepted);
    assert_eq!(*open.0.forgotten.borrow(), [DIALLER]);
}

/// A `dtls/` port's peer that opens a session anew from its address is given a link beside its old
/// one, as a `udp/` port's is, and the socket keeps its session of the address while either link
/// stands. Turned red by a port that tells its socket the peer is gone as the old link goes
/// (`PortRows::forget`), which would end the session the new one runs over.
#[test]
fn a_dtls_ports_session_outlives_the_link_its_peer_replaced() {
    /// An `OpenAck` header, by whose sending a port's link is open.
    const OPEN_ACK: &[u8] = &[0x22];
    let open = TestOpen::default();
    let mut links = links(&open);
    let (ports, _slots) = crate::udp_link::leaked_ports(2, 4, 64);
    assert!(links.lend_ports(ports).is_ok());
    let port = links.open_listener(Locator::dtls(AT)).expect("a port");
    let opened = || {
        open.0
            .to_port
            .borrow_mut()
            .push_back((DIALLER, SYN.to_vec()));
        let link = port
            .accepted()
            .expect("a readable port")
            .expect("the peer's link");
        assert_eq!(
            link.sink().send_blocking(OPEN_ACK, Reliability::Reliable),
            LinkSendOutcome::Sent
        );
        link
    };
    let old = opened();
    let new = opened();
    drop(old);
    assert!(
        open.0.forgotten.borrow().is_empty(),
        "the new link runs over it"
    );
    drop(new);
    assert_eq!(*open.0.forgotten.borrow(), [DIALLER]);
}

/// A `dtls/` port names the time its socket's own layer is next due as the time its owner is to
/// ask it whatever input comes, and while that time is now it is asked at the next step rather than
/// once a wait finds its socket ready. Turned red by a port that keeps the provided answer
/// (`DatagramPort::step_due_ms`), or one asked only when ready while its socket is due
/// (`DatagramPort::asked_when_ready`).
#[test]
fn a_dtls_port_names_its_sockets_due_time_to_its_owner() {
    let open = TestOpen::default();
    let mut links = links(&open);
    let (ports, _slots) = crate::udp_link::leaked_ports(2, 4, 64);
    assert!(links.lend_ports(ports).is_ok());
    let port = links.open_listener(Locator::dtls(AT)).expect("a port");
    assert_eq!(port.step_due_ms(), None, "CONTROL: no timer runs");
    assert!(
        port.asked_when_ready(),
        "CONTROL: asked once a wait finds it"
    );
    open.0.due.set(Some(250));
    assert_eq!(port.step_due_ms(), Some(250));
    assert!(
        port.asked_when_ready(),
        "due later: asked once a wait finds it"
    );
    open.0.due.set(Some(0));
    assert_eq!(port.step_due_ms(), Some(0));
    assert!(!port.asked_when_ready(), "due now: asked at the next step");
}

/// A port of the stack beside is asked for by its endpoint's text and row. Turned red by a stack
/// that drops either.
#[test]
fn the_stack_beside_is_handed_an_endpoint_and_its_row() {
    use crate::session_drive::listen_row_tests::{the_stack_beside_is_handed_the_row, Secure};
    let stack = IpLinks::<NoDatagram, NoDial>::new(NODE, NoDial)
        .with_tls(Secure)
        .placed_in::<Place>();
    the_stack_beside_is_handed_the_row(&DtlsLinks::new(stack, TestOpen::default()));
}

/// Joins no group and tells a pair of them apart by their interfaces.
struct Apart;

impl<L: crate::group_transport::RxBytes> crate::group_transport::GroupJoiner<L> for Apart {
    type Transport = crate::group_transport::NoGroup;

    fn join(
        &self,
        _group: &wz_session_core::group_locator::GroupLocator,
        _options: crate::group_transport::GroupOptions,
        _rx: crate::group_transport::GroupBuffer<L>,
        _joined: &crate::group_transport::JoinedGroup<'_>,
    ) -> Result<crate::group_transport::GroupHalves<Self::Transport>, LinkOpenError> {
        Err(LinkOpenError::Unsupported)
    }

    fn choose_interface(&self, group: &mut wz_session_core::group_locator::UdpGroup) -> bool {
        crate::session_drive::listen_row_tests::names_beside(group)
    }

    fn groups_apart(&self) -> crate::group_transport::GroupsApart {
        crate::group_transport::GroupsApart::ByInterface
    }
}

/// What the wrapped stack says of its groups and of its streams is what the links say: by what a
/// pair of groups on one port is told apart, which an open of two reads, and whether a link may be
/// a stream, by which a session sizes its links' slots; and the interface a group leaves open is the
/// one its joiner names. The CONTROL is the stack that joins none.
/// Turned red by links that answer either for themselves.
#[test]
fn the_links_say_of_groups_and_streams_what_the_stack_beside_says() {
    use crate::group_transport::GroupsApart;
    let open = TestOpen::default();
    let apart = IpLinks::<NoDatagram, NoDial>::new(NODE, NoDial)
        .with_groups(Apart)
        .placed_in::<Place>();
    let apart = DtlsLinks::new(apart, open.clone());
    assert_eq!(
        [apart.groups_apart(), links(&open).groups_apart(),],
        [GroupsApart::ByInterface, GroupsApart::ByNothing]
    );
    crate::session_drive::listen_row_tests::the_stack_beside_names_the_interface(&apart);
    assert_eq!(
        <DtlsLinks<Stack, TestOpen> as SessionLinks>::STREAMS,
        <Stack as SessionLinks>::STREAMS
    );
}

/// A host whose dials run over `D` and whose ports over `P`, which opens nothing.
#[cfg(feature = "fragment-pacing")]
struct Over<D, P>(core::marker::PhantomData<(D, P)>);

#[cfg(feature = "fragment-pacing")]
impl<D: DatagramSocket + 'static, P: DatagramSocket + 'static> DtlsOpen for Over<D, P> {
    type Session = D;
    type Port = P;

    fn dial(&self, _at: SocketAddr, _peer: DialPeer<'_>) -> Result<D, LinkOpenError> {
        Err(LinkOpenError::Unsupported)
    }

    fn listen(
        &self,
        _at: SocketAddr,
        _endpoint: &str,
        _row: Option<usize>,
    ) -> Result<P, LinkOpenError> {
        Err(LinkOpenError::Unsupported)
    }
}

/// The stack says its datagram links hold a sender, which an open under the
/// `datagram-fragment-pacing` policy asks, only where the socket of its `dtls/` dials and the one
/// of its ports both do. Turned red by a stack that answers for the links it wraps alone, or with
/// the provided answer (`DtlsLinks`'s `DATAGRAMS_HOLD`).
#[cfg(feature = "fragment-pacing")]
#[test]
fn the_links_hold_a_sender_only_where_a_dial_and_a_port_both_do() {
    type Holding<D, P> = DtlsLinks<Stack, Over<D, P>>;
    assert_eq!(
        [
            <Holding<Session, Session> as SessionLinks>::DATAGRAMS_HOLD,
            <Holding<NoDatagram, Session> as SessionLinks>::DATAGRAMS_HOLD,
            <Holding<Session, NoDatagram> as SessionLinks>::DATAGRAMS_HOLD,
        ],
        [true, false, false]
    );
}
