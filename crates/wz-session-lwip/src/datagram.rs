// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! lwIP's UDP socket as the cooperative engine's datagram socket (`session-slot`):
//! [`LwipDatagram`] is a [`DatagramSocket`], so the slot profile's stack over lwIP is the engine's
//! own `IpStack` ([`LwipIpStack`]), and a session over it holds the one link body every stack's
//! session holds ([`LwipBody`]).
//!
//! ## Read where the socket queued it
//!
//! lwIP queues each datagram a socket receives (a pbuf it copied, or under `rx-hold` the frame a
//! MAC lent, where the controller wrote it), and the socket lends it there
//! ([`DatagramSocket::lend_recv`]): a link over it holds no receive buffer, and the image's
//! receive table lends it none.
//!
//! ## One socket, read by every session a listener admitted
//!
//! lwIP binds one socket to a port, so the sessions a listener admitted read the listener's
//! (`crate::listener::Admission::into_link`): each is lent only the datagrams its own peer sent,
//! and the others' stay at the head of the queue for theirs. The lane that names the peer is the
//! session's pump's ([`LwipPump`]) and not its link's: it is given back when the session's task
//! ends, so a peer whose session has ended is read by the listener again (its datagrams dropped
//! as strays, or a new `InitSyn` admitted) and never holds the queue's head for a reader that is
//! gone, while a handle to the session may keep its slot, and the link in it, for longer.
//!
//! ## Waiting on a stack with no threads
//!
//! lwIP runs `NO_SYS`, on the thread that drives the sessions, and nothing reaches a socket's
//! queue but through a poll of its input path. A wait polls it once (the loopback's queue and the
//! timers) and returns: the cooperative executor that runs every session's pump is what passes
//! the time, and a wait that spun here would hold every other session's pump for as long.

use core::cell::{Cell, RefCell};
use core::ffi::c_int;
use core::net::{IpAddr, Ipv4Addr, SocketAddr};
use core::ops::Deref;

use wz_link_lwip::rx_sockets::{SessionRxSocket, SESSION_RX_SLOT_SIZE};
use wz_link_lwip::{ipv4_addr_from_octets, ipv4_octets, route_source, LinkError, LwipLink};
use wz_runtime_coop::datagram_loss::{lwip_rows, DatagramLoss, LossRows};
use wz_runtime_coop::ip_stack::{IpDriverOf, IpStack};
use wz_runtime_coop::session_drive::DriverPump;
use wz_runtime_coop::stream_link::NoDial;
use wz_runtime_coop::udp_link::{DatagramSocket, Received};
use wz_session_core::byte_cells::{ByteCells, ByteSource};

use crate::links::{LwipLinks, StackHandle};

/// What a session the listener admitted holds while it runs: the lane that names its peer. A
/// build that admits none holds nothing.
#[cfg(feature = "session-unicast-accept")]
pub type AdmittedLane = crate::listener::LaneGuard;
/// What a session the listener admitted holds while it runs: a build that admits none holds
/// nothing.
#[cfg(not(feature = "session-unicast-accept"))]
pub type AdmittedLane = core::convert::Infallible;

/// The slot profile's stack over lwIP: the engine's own `IpStack`, whose `udp/` links are over
/// [`LwipDatagram`] sockets bound in the [`LwipLinks`] it holds, whose `tcp/` links run over
/// the streams `D` opens (none by default; `crate::stream::LwipTcpDial` under `tcp`), and whose
/// admitted sessions hold their listener's lane.
pub type LwipIpStack<L = StackHandle, D = NoDial> =
    IpStack<LwipDatagram<L>, D, NoDial, AdmittedLane>;

/// The link of a session on [`LwipIpStack`]: the one link body every slot stack opens, holding its
/// socket in the place of the stack's sockets, the type an image names its session table, its
/// runtime and its sessions' handles by.
pub type LwipBody<L = StackHandle, D = NoDial> = IpDriverOf<LwipDatagram<L>, D>;

/// The pump of a session on [`LwipIpStack`], the type an image names its pump table and its task
/// cells by.
pub type LwipPump<L = StackHandle, D = NoDial> = DriverPump<LwipBody<L, D>, AdmittedLane>;

/// The receive table of every [`LwipIpStack`]: its links read each datagram where lwIP queued it
/// ([`DatagramSocket::LENT_CAPACITY`]) and claim no receive buffer.
static NO_RX: ByteCells<0, 0> = ByteCells::new();

/// The stack of a node whose own address is `local`, binding its sockets in `links`, whose links
/// take the buffers their frames are encoded into from `frames`, a table the image declares with
/// a cell for each session it holds at once. A node of several addresses names the unspecified
/// one, and each link names its end by the address lwIP routes its peer from.
pub fn lwip_ip_stack<L: Deref<Target = LwipLink> + Clone + 'static>(
    links: LwipLinks<L>,
    local: Ipv4Addr,
    frames: &'static dyn ByteSource,
) -> LwipIpStack<L> {
    IpStack::in_net(links, IpAddr::V4(local), &NO_RX, frames, NoDial).with_lane()
}

/// Why lwIP's UDP socket refused a call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LwipDatagramError {
    /// The address is IPv6, which the port's lwIP does not carry.
    Ipv6,
    /// lwIP said no: no control block or pool cell for a socket, a port it would not bind, a
    /// datagram it would not send.
    Link(LinkError),
}

/// Where a socket's receive queue is.
enum Held {
    /// The link's own socket, a dial's.
    Owned(RefCell<SessionRxSocket>),
    /// The socket of the listener that admitted the link's peer, and that peer.
    #[cfg(feature = "session-unicast-accept")]
    Listened {
        socket: &'static RefCell<SessionRxSocket>,
        peer: (u32, u16),
    },
}

impl Held {
    fn queue(&self) -> &RefCell<SessionRxSocket> {
        match self {
            Self::Owned(socket) => socket,
            #[cfg(feature = "session-unicast-accept")]
            Self::Listened { socket, .. } => socket,
        }
    }

    /// The one source whose datagrams the link is lent, on a socket other links read too.
    fn lane_peer(&self) -> Option<(u32, u16)> {
        match self {
            Self::Owned(_) => None,
            #[cfg(feature = "session-unicast-accept")]
            Self::Listened { peer, .. } => Some(*peer),
        }
    }
}

/// One session's UDP socket on lwIP, as the engine's datagram link reads and sends through it:
/// a socket of its own, or a listener's read through the lane of the peer it admitted. `L` is
/// the handle lwIP is polled through.
pub struct LwipDatagram<L: Deref<Target = LwipLink> + Clone = StackHandle> {
    socket: Held,
    link: L,
    /// The address this end of the link is named by, as lwIP holds it: the node's own address a
    /// dial binds, or the address lwIP routes the peer from; `0` until a socket bound on every
    /// address of a node of several first sends to its peer.
    local: Cell<u32>,
    /// The port the socket is bound to.
    port: u16,
}

impl<L: Deref<Target = LwipLink> + Clone> LwipDatagram<L> {
    /// A socket of the link's own, bound already, whose end is named `local` on the port it is
    /// bound to, polled through `link`.
    pub fn over(link: L, socket: SessionRxSocket, local: Ipv4Addr) -> Self {
        let port = socket.local_port();
        Self::made(
            Held::Owned(RefCell::new(socket)),
            link,
            ipv4_addr_from_octets(local.octets()),
            port,
        )
    }

    /// The listener's `socket`, read for `peer` alone: lent only that peer's datagrams, from the
    /// address lwIP routes that peer from.
    #[cfg(feature = "session-unicast-accept")]
    pub(crate) fn listened(
        link: L,
        socket: &'static RefCell<SessionRxSocket>,
        peer: (u32, u16),
    ) -> Self {
        let local = route_source(peer.0).unwrap_or(0);
        let port = socket.borrow().local_port();
        Self::made(Held::Listened { socket, peer }, link, local, port)
    }

    fn made(socket: Held, link: L, local: u32, port: u16) -> Self {
        // A frame a MAC lent stays where the controller wrote it, and the link reads it there.
        #[cfg(feature = "rx-hold")]
        socket.queue().borrow_mut().hold_lent_rx(true);
        Self {
            socket,
            link,
            local: Cell::new(local),
            port,
        }
    }
}

/// lwIP's refusals for the rows of the one table of refused datagram sends, and the link's own:
/// of a datagram longer than its socket sends (`LinkError::TooLong`), and of one lwIP's heap had
/// no pbuf for (`LinkError::PbufAlloc`).
const LOSS_ROWS: LossRows<LinkError, 4> = lwip_rows(
    LinkError::TooLong,
    LinkError::SEND_NO_MEMORY,
    LinkError::SEND_NO_HEADER_ROOM,
    LinkError::PbufAlloc,
);

/// A socket address of lwIP's address word and a port.
fn socket_addr(addr: u32, port: u16) -> SocketAddr {
    SocketAddr::from((ipv4_octets(addr), port))
}

impl<L: Deref<Target = LwipLink> + Clone + 'static> DatagramSocket for LwipDatagram<L> {
    type Error = LwipDatagramError;

    type Net = LwipLinks<L>;

    // A datagram is held whole in a slot of the socket's queue, at most this long.
    const LENT_CAPACITY: Option<usize> = Some(SESSION_RX_SLOT_SIZE);

    // The port's lwIP is built without IPv6.
    const IPV6: bool = false;

    // The socket is bound to every address of the node, on `at`'s port, and its end is named by
    // `at`'s address: the node's own, which the stack hands every dial. A node of several
    // addresses hands the unspecified one, and the end is named by the address lwIP routes the
    // peer from once the link first sends to it.
    fn bind(net: &LwipLinks<L>, at: SocketAddr) -> Result<Self, LwipDatagramError> {
        let SocketAddr::V4(at) = at else {
            return Err(LwipDatagramError::Ipv6);
        };
        let socket = net.bind_rx(at.port()).map_err(LwipDatagramError::Link)?;
        Ok(Self::over(net.link().clone(), socket, *at.ip()))
    }

    fn local(&self) -> SocketAddr {
        socket_addr(self.local.get(), self.port)
    }

    fn send_to(&self, to: SocketAddr, bytes: &[u8]) -> Result<(), LwipDatagramError> {
        let SocketAddr::V4(to) = to else {
            return Err(LwipDatagramError::Ipv6);
        };
        let addr = ipv4_addr_from_octets(to.ip().octets());
        if self.local.get() == 0 {
            if let Some(source) = route_source(addr) {
                self.local.set(source);
            }
        }
        // A shared borrow: a send is made while a datagram of the same queue is lent.
        self.socket
            .queue()
            .borrow()
            .send_to(addr, to.port(), bytes)
            .map_err(LwipDatagramError::Link)
    }

    // One poll of lwIP's input path, whatever the time asked: see the module documentation.
    fn wait_readable(&self, _timeout_ms: c_int) {
        self.link.poll_loopback();
        self.link.check_timeouts();
    }

    fn times_out(&self) -> bool {
        false
    }

    // Never asked: the socket does not time out (`times_out`).
    fn recv_waiting(&self, _buf: &mut [u8]) -> Result<Option<Received>, LwipDatagramError> {
        Ok(None)
    }

    // The lent datagram copied out, as much of it as `buf` holds.
    fn try_recv(&self, buf: &mut [u8]) -> Result<Option<Received>, LwipDatagramError> {
        let mut got = None;
        self.lend_recv(&mut |datagram, from| {
            let len = datagram.len().min(buf.len());
            buf[..len].copy_from_slice(&datagram[..len]);
            got = Some((len, from));
            true
        })?;
        Ok(got)
    }

    fn lend_recv(
        &self,
        f: &mut dyn FnMut(&[u8], SocketAddr) -> bool,
    ) -> Result<bool, LwipDatagramError> {
        let queue = self.socket.queue();
        let done = {
            let socket = queue.borrow();
            let Some(head) = socket.peek_recv() else {
                return Ok(false);
            };
            let from = (head.src_addr, head.src_port);
            // On a listener's socket, another session's datagram stays where it is, for that
            // session: nothing is queued for this one until it is read.
            if self.socket.lane_peer().is_some_and(|peer| peer != from) {
                return Ok(false);
            }
            f(head.data, socket_addr(from.0, from.1))
        };
        // Taking it off the queue gives a frame a MAC lent back to the MAC.
        if done {
            queue.borrow_mut().consume_recv();
        }
        Ok(true)
    }

    fn lost_datagram(error: &LwipDatagramError) -> Option<DatagramLoss> {
        match *error {
            LwipDatagramError::Link(refused) => LOSS_ROWS.lost(refused),
            LwipDatagramError::Ipv6 => None,
        }
    }

    fn refuses_address(error: &LwipDatagramError) -> bool {
        matches!(error, LwipDatagramError::Ipv6)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::boxed::Box;
    use std::vec::Vec;

    use wz_link_lwip::lwip_test_link;
    use wz_runtime_coop::session_drive::LinkOpenError;
    use wz_runtime_coop::udp_link::bind_refused;

    type Link = &'static LwipLink;

    /// The links a test binds its sockets in: on `static-link-storage` out of a leaked pool (a
    /// test is host code and may leak; an image declares the pool as a `static`).
    fn net(link: Link) -> LwipLinks<Link> {
        #[cfg(not(feature = "static-link-storage"))]
        {
            LwipLinks::new(link)
        }
        #[cfg(feature = "static-link-storage")]
        {
            LwipLinks::new(
                link,
                Box::leak(Box::new(wz_link_lwip::rx_sockets::SessionRxPool::<4>::new())),
            )
        }
    }

    fn at(port: u16) -> SocketAddr {
        SocketAddr::from(([127, 0, 0, 1], port))
    }

    /// Everything `socket` is lent now, each taken off its queue.
    fn drain(socket: &LwipDatagram<Link>) -> Vec<(Vec<u8>, SocketAddr)> {
        let mut got = Vec::new();
        while socket
            .lend_recv(&mut |bytes, from| {
                got.push((bytes.to_vec(), from));
                true
            })
            .expect("a sound socket")
        {}
        got
    }

    /// A datagram is lent where lwIP queued it, with its source, as often as the reader leaves it
    /// at the head, and once taken it is gone: the next lend finds the queue empty. The socket's
    /// end is the address its bind named, on its port. Turned red by a lend that takes the
    /// datagram off the queue when its reader kept it.
    #[test]
    fn a_datagram_is_lent_where_lwip_queued_it_until_its_reader_takes_it() {
        let (_gate, link) = lwip_test_link();
        let link: Link = Box::leak(Box::new(link));
        let net = net(link);
        let from = LwipDatagram::bind(&net, at(7491)).expect("bind");
        let to = LwipDatagram::bind(&net, at(7492)).expect("bind");
        assert_eq!(to.local(), at(7492));
        assert_eq!(
            LwipDatagram::<Link>::LENT_CAPACITY,
            Some(SESSION_RX_SLOT_SIZE)
        );

        from.send_to(to.local(), b"lent in place").expect("sent");
        to.wait_readable(0);
        for _ in 0..2 {
            let mut seen = None;
            assert_eq!(
                to.lend_recv(&mut |bytes, source| {
                    seen = Some((bytes.to_vec(), source));
                    false
                }),
                Ok(true)
            );
            assert_eq!(
                seen,
                Some((b"lent in place".to_vec(), at(7491))),
                "kept at the head"
            );
        }
        assert_eq!(drain(&to), std::vec![(b"lent in place".to_vec(), at(7491))]);
        assert_eq!(to.lend_recv(&mut |_, _| true), Ok(false), "nothing queued");
    }

    /// The port's lwIP has no IPv6: a bind or a send of that family is refused before lwIP is
    /// asked, and the stack reads the bind's refusal as permanent for the address.
    #[test]
    fn an_ipv6_address_is_refused_as_one_lwip_never_carries() {
        let (_gate, link) = lwip_test_link();
        let link: Link = Box::leak(Box::new(link));
        let net = net(link);
        let v6 = SocketAddr::from((core::net::Ipv6Addr::LOCALHOST, 7493));
        let Err(refused) = LwipDatagram::bind(&net, v6) else {
            panic!("an IPv6 bind was taken");
        };
        assert_eq!(refused, LwipDatagramError::Ipv6);
        assert_eq!(
            bind_refused::<LwipDatagram<Link>>(refused),
            LinkOpenError::Unsupported
        );
        let socket = LwipDatagram::bind(&net, at(7494)).expect("CONTROL: IPv4 binds");
        assert_eq!(socket.send_to(v6, b"x"), Err(LwipDatagramError::Ipv6));
    }

    /// A send lwIP refused for want of memory or of room for a header loses that datagram alone,
    /// and so does one lwIP's heap had no pbuf for; a datagram longer than the socket sends is
    /// refused whole and lost alone as one too long, and one of exactly that length goes; a
    /// refusal for no route, and an address lwIP never carries, end the writer (the CONTROL).
    /// Turned red by rows in other numbers than lwIP's `err_t`, a refusal not read through them,
    /// or a send that cuts the long datagram instead of refusing it.
    #[test]
    fn a_refused_send_loses_the_datagram_alone_only_for_lwips_codes_of_no_room() {
        let (_gate, link) = lwip_test_link();
        let link: Link = Box::leak(Box::new(link));
        let net = net(link);
        let socket = LwipDatagram::bind(&net, at(7511)).expect("bind");
        let past = std::vec![0x5Au8; SESSION_RX_SLOT_SIZE + 1];
        let refused = socket
            .send_to(at(7512), &past)
            .expect_err("a datagram past the socket is refused");
        assert_eq!(refused, LwipDatagramError::Link(LinkError::TooLong));
        assert_eq!(
            LwipDatagram::<Link>::lost_datagram(&refused),
            Some(DatagramLoss::Oversize)
        );
        socket
            .send_to(at(7512), &past[..SESSION_RX_SLOT_SIZE])
            .expect("CONTROL: a datagram of the socket's length goes");
        // Nothing is bound at its port: the loopback is drained here, so no later test reads it.
        link.poll_loopback();
        link.check_timeouts();

        let lost = |refused| LwipDatagram::<Link>::lost_datagram(&LwipDatagramError::Link(refused));
        assert_eq!(lost(LinkError::SendFailed(-1)), Some(DatagramLoss::NoRoom));
        assert_eq!(lost(LinkError::SendFailed(-2)), Some(DatagramLoss::NoRoom));
        assert_eq!(lost(LinkError::PbufAlloc), Some(DatagramLoss::NoRoom));
        assert_eq!(
            lost(LinkError::SendFailed(-4)),
            None,
            "CONTROL: ERR_RTE, no route"
        );
        assert_eq!(
            LwipDatagram::<Link>::lost_datagram(&LwipDatagramError::Ipv6),
            None,
            "CONTROL: an address lwIP never carries"
        );
    }

    /// A socket bound on every address of the node names no address of its own until it sends,
    /// and then the one lwIP routes its peer from; one bound on an address keeps it. Turned red
    /// by a send that leaves the unspecified end unnamed, or renames a bound one.
    #[test]
    fn a_socket_bound_on_every_address_is_named_by_the_route_to_its_peer() {
        let (_gate, link) = lwip_test_link();
        let link: Link = Box::leak(Box::new(link));
        let net = net(link);
        let any = SocketAddr::from((Ipv4Addr::UNSPECIFIED, 7498));
        let socket = LwipDatagram::bind(&net, any).expect("bind");
        assert_eq!(socket.local(), any, "no address before a send");
        socket.send_to(at(7499), b"x").expect("sent");
        assert_eq!(
            socket.local(),
            at(7498),
            "the loopback routes 127.0.0.1 from itself"
        );

        let named = SocketAddr::from(([10, 0, 0, 9], 7500));
        let bound = LwipDatagram::bind(&net, named).expect("CONTROL: bind on an address");
        let _ = bound.send_to(at(7499), b"x");
        assert_eq!(bound.local(), named, "a bound address is kept");
    }

    #[cfg(feature = "session-unicast-accept")]
    static LISTENER: crate::listener::SessionListener<2> = crate::listener::SessionListener::new();

    /// The sessions a listener admitted read its one socket, each lent only its own peer's
    /// datagrams: one peer's at the head is not lent to the other's session, which finds nothing
    /// queued for it until that one is read. Each names its end by the address lwIP routes its peer
    /// from. Once a session's lane is given back, the listener reads its peer's datagrams again, as
    /// strays, so they do not hold the head for the others though the session's socket is still
    /// held. Turned red by a lend of the head to a session whose peer did not send it.
    #[cfg(feature = "session-unicast-accept")]
    #[test]
    fn each_session_of_a_listener_is_lent_its_own_peers_datagrams_only() {
        let (_gate, link) = lwip_test_link();
        let link: Link = Box::leak(Box::new(link));
        let net = net(link);
        assert!(LISTENER
            .listen(net.bind_socket(7495).expect("bind the listener"))
            .is_ok());
        let a = LwipDatagram::bind(&net, at(7496)).expect("peer a");
        let b = LwipDatagram::bind(&net, at(7497)).expect("peer b");
        // An InitSyn: the initialisation message, without its answer's flag.
        a.send_to(at(7495), &[0x01]).expect("sent");
        b.send_to(at(7495), &[0x01]).expect("sent");

        type Admitted = (LwipDatagram<Link>, AdmittedLane);
        let mut admitted: Vec<Admitted> = Vec::new();
        let admit = |admitted: &mut Vec<Admitted>| {
            LISTENER.accept_pass(link, &mut |admission| {
                admitted.push(admission.into_link(link));
                Ok(())
            })
        };
        assert_eq!(admit(&mut admitted).admitted, 1, "a's InitSyn");
        assert_eq!(
            admit(&mut admitted).admitted,
            0,
            "a's InitSyn is a's session's to read"
        );
        assert_eq!(
            drain(&admitted[0].0),
            std::vec![(std::vec![0x01], at(7496))]
        );
        assert_eq!(admit(&mut admitted).admitted, 1, "b's InitSyn");
        assert_eq!(
            drain(&admitted[1].0),
            std::vec![(std::vec![0x01], at(7497))]
        );

        b.send_to(at(7495), b"to b").expect("sent");
        a.send_to(at(7495), b"to a").expect("sent");
        admitted[0].0.wait_readable(0);
        assert_eq!(
            admitted[0].0.lend_recv(&mut |_, _| true),
            Ok(false),
            "b's datagram at the head is not a's session's"
        );
        assert_eq!(
            drain(&admitted[1].0),
            std::vec![(b"to b".to_vec(), at(7497))]
        );
        assert_eq!(
            drain(&admitted[0].0),
            std::vec![(b"to a".to_vec(), at(7496))]
        );
        assert_eq!(admitted[0].0.local(), at(7495));

        assert_eq!(LISTENER.in_use(), 2);
        let (b_socket, b_lane) = admitted.pop().expect("b's session");
        drop(b_lane);
        assert_eq!(
            LISTENER.in_use(),
            1,
            "the lane went with the session's pump"
        );
        b.send_to(at(7495), b"late").expect("sent");
        a.send_to(at(7495), b"to a").expect("sent");
        assert_eq!(
            admit(&mut admitted).strays,
            1,
            "b's datagram is no session's once its lane is given back"
        );
        assert_eq!(
            drain(&admitted[0].0),
            std::vec![(b"to a".to_vec(), at(7496))]
        );
        drop(b_socket);
        assert_eq!(LISTENER.in_use(), 1, "a socket holds no lane");
    }
}
