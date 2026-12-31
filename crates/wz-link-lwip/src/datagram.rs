// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! lwIP's UDP socket as the cooperative engine's datagram socket: [`LwipDatagram`] is a
//! [`DatagramSocket`] bound in the stack [`LwipLinks`] holds, so lwIP's links are the engine's own,
//! the heap form's its `IpLinks` (`LwipIpLinks`), and a session over them holds the one link
//! body every stack's session holds.
//!
//! ## Read where the socket queued it
//!
//! lwIP queues each datagram a socket receives (a pbuf it copied, or under `rx-hold` the frame a
//! MAC lent, where the controller wrote it), and the socket lends it there
//! ([`DatagramSocket::lend_recv`]): a link over it holds no receive buffer, and the image's
//! receive table lends it none.
//!
//! ## One outbound slot
//!
//! lwIP copies a datagram into a buffer of its own as it is sent, so a slot a link lends its
//! session is back at the send. A heap link lends one (`LWIP_LINK_TX_SLOTS`), as zenoh-pico's
//! session encodes into its one write buffer and sends it with `_z_link_send_wbuf`
//! (`vendor/zenoh-pico/src/transport/common/tx.c` @
//! `_Z_RETURN_IF_ERR(_z_link_send_wbuf(ztc->_link, &ztc->_wbuf, NULL));`), whose lwIP write is
//! `sendto` (`vendor/zenoh-pico/src/link/transport/udp/udp_lwip.c` @
//! `return (size_t)sendto(_z_lwip_socket_get(sock), ptr, len, 0,`), which copies it into a pbuf.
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

use wz_runtime_coop::datagram_loss::{lwip_rows, DatagramLoss, LossRows};
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use wz_runtime_coop::ip_stack::{IpLinks, IpSockets};
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use wz_runtime_coop::link_cells::OneTask;
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use wz_runtime_coop::stream_link::NoDial;
use wz_runtime_coop::udp_link::{DatagramSocket, OnDatagram, Received};
use wz_session_core::link::{LinkCauseKind, LostCause};

use crate::links::{LwipLinks, StackHandle};
use crate::rx_sockets::{SessionRxSocket, SESSION_RX_SLOT_SIZE};
use crate::{
    ipv4_addr_from_octets, ipv4_octets, netif_names_of, route_source, LinkError, LwipLink,
};

/// The outbound slots each link of [`LwipIpLinks`] lends its session: one, which lwIP copies out
/// at the send (see the module documentation).
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub const LWIP_LINK_TX_SLOTS: usize = 1;

/// The sockets a link of [`LwipIpLinks`] holds: lwIP's UDP socket, the stack carrying no stream.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub type LwipSockets<L = StackHandle> = IpSockets<LwipDatagram<L>, NoDial, NoDial, OneTask>;

/// The heap profile's links over lwIP: the engine's own `IpLinks`, whose `udp/` links are over
/// [`LwipDatagram`]s bound in the [`LwipLinks`] it holds, each link the one link body every
/// stack's session holds ([`LwipIpLink`]). Made by [`lwip_ip_links`].
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub type LwipIpLinks<L = StackHandle> = IpLinks<LwipDatagram<L>, NoDial>;

/// A link of [`LwipIpLinks`]: the type a session spawned over the links as one owner's
/// (`wz_runtime_coop::owned_session`) sends through, with no table between.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub type LwipIpLink<L = StackHandle> = wz_runtime_coop::ip_link::IpLink<OneTask, LwipSockets<L>>;

/// The links of a node whose sockets are bound in `links`: a link reads each datagram where lwIP
/// queued it and holds no receive buffer, and lends its session [`LWIP_LINK_TX_SLOTS`] slots as
/// long as the longest datagram the socket holds. A session socket is bound on every address of
/// the node (`LwipLinks::bind_socket`), so each link names its end by the address lwIP routes its
/// peer from once it first sends, which no image has to configure and a node of several
/// addresses gets right for each peer.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub fn lwip_ip_links<L: Deref<Target = LwipLink> + Clone + 'static>(
    links: LwipLinks<L>,
) -> LwipIpLinks<L> {
    IpLinks::in_net(links, IpAddr::V4(Ipv4Addr::UNSPECIFIED), NoDial)
        .with_exact_tx_buffers(LWIP_LINK_TX_SLOTS, SESSION_RX_SLOT_SIZE)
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

/// One UDP socket on lwIP, as the engine's datagram link reads and sends through it: a dial's, or,
/// on the slot profile, the one a listener holds, which the sessions it admitted read each through
/// their peer's lane (`LwipSocket`). `L` is the handle lwIP is polled through.
pub struct LwipDatagram<L: Deref<Target = LwipLink> + Clone = StackHandle> {
    socket: RefCell<SessionRxSocket>,
    link: L,
    /// The address this end is named by, as lwIP holds it: the node's own address a dial binds,
    /// or the address lwIP routes the peer from; `0` until a socket bound on every address of a
    /// node of several first sends to its peer.
    local: Cell<u32>,
    /// The port the socket is bound to.
    port: u16,
    /// Whether the socket is bound on every address of the node, so that its end toward a peer is
    /// the address lwIP routes that peer from ([`DatagramSocket::local_toward`]).
    any_address: bool,
}

impl<L: Deref<Target = LwipLink> + Clone> LwipDatagram<L> {
    /// A socket bound already, whose end is named `local` on the port it is bound to, polled
    /// through `link`. A socket bound on every address names `Ipv4Addr::UNSPECIFIED`.
    pub fn over(link: L, socket: SessionRxSocket, local: Ipv4Addr) -> Self {
        let port = socket.local_port();
        let socket = RefCell::new(socket);
        // A frame a MAC lent stays where the controller wrote it, and the link reads it there.
        #[cfg(feature = "rx-hold")]
        socket.borrow_mut().hold_lent_rx(true);
        Self {
            socket,
            link,
            local: Cell::new(ipv4_addr_from_octets(local.octets())),
            port,
            any_address: local.is_unspecified(),
        }
    }

    /// How many datagrams the socket dropped because its queue was full: a listener's, every
    /// admitted session's that its peer's datagrams were crowded out of.
    pub fn rx_drop_count(&self) -> u32 {
        self.socket.borrow().rx_drop_count()
    }

    /// How many datagrams the socket dropped whole because each was longer than it takes
    /// (`SESSION_RX_SLOT_SIZE`), which lwIP tells by the datagram's whole length: none is
    /// lent in part.
    pub fn rx_cut_count(&self) -> u32 {
        self.socket.borrow().rx_cut_count()
    }
}

/// lwIP's refusals for the rows of the one table of refused datagram sends, and the link's own:
/// of a datagram longer than its socket sends (`LinkError::TooLong`), and of one lwIP's heap had
/// no pbuf for (`LinkError::PbufAlloc`).
pub(crate) const LOSS_ROWS: LossRows<LinkError, 4, 0> = lwip_rows(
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
    type Carried = wz_runtime_coop::erased_socket::Present;

    // The heap profile's links over lwIP name no handle a thread outside them could wait on: lwIP
    // runs on the thread that drives them (see the module documentation). Declared where the
    // runtime asks it (`build.rs`), whichever crate of the graph gave the runtime its heap.
    #[cfg(wz_runtime_heap_waits)]
    type Waits = wz_runtime_coop::session_drive::NoWaits;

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

    // Out of the netif the endpoint names, as zenoh-pico's lwIP open binds a unicast socket
    // (`vendor/zenoh-pico/src/link/transport/udp/udp_lwip.c` @
    // `static z_result_t _z_udp_lwip_configure_interface(`): on its address, at the port lwIP
    // chose, its multicast sent by it. A netif lwIP cannot bind out of is a socket the stack has
    // not to give, which a dial retries as pico's open failure is.
    fn bind_on_interface(
        net: &LwipLinks<L>,
        at: SocketAddr,
        iface: &str,
    ) -> Option<Result<Self, LwipDatagramError>> {
        let SocketAddr::V4(at) = at else {
            return Some(Err(LwipDatagramError::Ipv6));
        };
        let bound = net.bind_rx(at.port()).and_then(|mut socket| {
            let address = socket.bind_to_netif(iface)?;
            Ok(Self::over(
                net.link().clone(),
                socket,
                Ipv4Addr::from(ipv4_octets(address)),
            ))
        });
        Some(bound.map_err(LwipDatagramError::Link))
    }

    // As a stream's (`LwipTcpStream`): the netifs lwIP lists that hold the address.
    fn interfaces_of(&self, address: IpAddr, each: &mut dyn FnMut(&str)) -> bool {
        match address {
            IpAddr::V4(address) => netif_names_of(ipv4_addr_from_octets(address.octets()), each),
            IpAddr::V6(_) => false,
        }
    }

    fn local(&self) -> SocketAddr {
        socket_addr(self.local.get(), self.port)
    }

    // A socket bound on every address answers each peer from the address lwIP routes it from,
    // which is what a listener's lane names its end by; one bound on an address keeps it.
    fn local_toward(&self, peer: SocketAddr) -> SocketAddr {
        let SocketAddr::V4(peer) = peer else {
            return self.local();
        };
        if !self.any_address {
            return self.local();
        }
        match route_source(ipv4_addr_from_octets(peer.ip().octets())) {
            Some(source) => socket_addr(source, self.port),
            None => self.local(),
        }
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
            .borrow()
            .send_to(addr, to.port(), bytes)
            .map_err(LwipDatagramError::Link)
    }

    // One poll of lwIP's input path, whatever the time asked: see the module documentation.
    fn wait_readable(&self, _timeout_ms: c_int) {
        self.link.poll_loopback();
        self.link.check_timeouts();
    }

    // lwIP frees what a send took as it is polled or as a MAC is done with a frame, neither of which
    // a send waits for on the thread that runs both (see the module documentation): a sender that
    // may wait is told there is none, so its datagram is offered once more and never in a loop, and
    // an ask that may not wait is left to the send.
    fn wait_to_send(&self, timeout_us: u64) -> (bool, u64) {
        (timeout_us == 0, 0)
    }

    fn times_out(&self) -> bool {
        false
    }

    // Never asked: the socket does not time out (`times_out`).
    fn recv_waiting_by(
        &self,
        _right: wz_runtime_coop::read_right::ReadRight<'_>,
        _buf: &mut [u8],
    ) -> Result<Option<Received>, LwipDatagramError> {
        Ok(None)
    }

    // The lent datagram copied out, as much of it as `buf` holds, told cut when that is not all.
    fn try_recv_by(
        &self,
        _right: wz_runtime_coop::read_right::ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<Received>, LwipDatagramError> {
        let mut got = None;
        self.lend_recv(OnDatagram::new(&mut |datagram: &[u8], from: SocketAddr| {
            let taken = Received::copied(datagram.len(), buf.len(), from);
            buf[..taken.len].copy_from_slice(&datagram[..taken.len]);
            got = Some(taken);
            true
        }))?;
        Ok(got)
    }

    fn lend_recv(&self, mut f: OnDatagram<'_>) -> Result<bool, LwipDatagramError> {
        let done = {
            let socket = self.socket.borrow();
            let Some(head) = socket.peek_recv() else {
                return Ok(false);
            };
            f.call(head.data, socket_addr(head.src_addr, head.src_port))
        };
        // Taking it off the queue gives a frame a MAC lent back to the MAC.
        if done {
            self.socket.borrow_mut().consume_recv();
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

    // Every number of lwIP's loses its datagram alone (`LOSS_ROWS`). An address the port does not
    // carry stays one, so the link to it is none of this build's.
    fn lost_cause_of(error: &LwipDatagramError) -> Option<LostCause> {
        match error {
            LwipDatagramError::Ipv6 => Some(LostCause::found(
                LinkCauseKind::Endpoint,
                LostCause::OsError(0),
            )),
            LwipDatagramError::Link(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::boxed::Box;
    use std::vec::Vec;

    use crate::lwip_test_link;
    use wz_runtime_coop::udp_link::{bind_refused, dial_socket};
    use wz_session_core::transport_refusal::LinkOpenError;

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
                Box::leak(Box::new(crate::rx_sockets::SessionRxPool::<4>::new())),
            )
        }
    }

    fn at(port: u16) -> SocketAddr {
        SocketAddr::from(([127, 0, 0, 1], port))
    }

    /// A socket of the stack names the netif that holds an address as lwIP names it, and no netif
    /// of an address none holds, which is an answer. Turned red by a socket that leaves the
    /// question to the provided answer (undetermined), or names a netif by another address.
    #[test]
    fn a_socket_names_the_netif_that_holds_an_address() {
        let (_gate, link) = lwip_test_link();
        let link: Link = Box::leak(Box::new(link));
        let socket = LwipDatagram::bind(&net(link), at(7486)).expect("bind");
        let names = |address: [u8; 4]| {
            let mut named = Vec::new();
            assert!(
                socket.interfaces_of(IpAddr::from(address), &mut |name: &str| {
                    named.push(std::string::String::from(name));
                })
            );
            named
        };
        assert_eq!(names([127, 0, 0, 1]), ["lo0"]);
        assert!(names([192, 0, 2, 1]).is_empty());
    }

    /// A dial whose endpoint names the loop netif binds its socket out of it, on its address at a
    /// port lwIP chose, as zenoh-pico's lwIP open does; one that names a netif lwIP lists none of,
    /// or the loop netif with its link down, is refused as a stack with no socket to give, which a
    /// dial retries as pico's open failure is. A dial that names none (the CONTROL) binds on the
    /// address the node hands it. Turned red by a stack that binds no socket out of a NIC (the
    /// dial refused as unsupported), or by one that binds where the endpoint named none.
    #[test]
    fn a_dial_binds_out_of_the_netif_its_endpoint_names() {
        let (_gate, link) = lwip_test_link();
        let link: Link = Box::leak(Box::new(link));
        let net = net(link);
        let local = IpAddr::from([0, 0, 0, 0]);
        let dial = |endpoint: &str| {
            dial_socket::<LwipDatagram<Link>>(
                &net,
                local,
                at(7447),
                endpoint,
                wz_session_core::policy::UdpInterfaceBind::Address,
            )
        };

        let named = dial("udp/127.0.0.1:7447#iface=lo0").expect("bound out of lo0");
        assert_eq!(named.local().ip(), IpAddr::from([127, 0, 0, 1]));
        assert_ne!(named.local().port(), 0);
        assert_eq!(
            named.local_toward(at(7448)),
            named.local(),
            "on its one address"
        );
        let plain = dial("udp/127.0.0.1:7447").expect("CONTROL: bound");
        assert_eq!(plain.local().ip(), local);
        assert!(matches!(
            dial("udp/127.0.0.1:7447#iface=zz9"),
            Err(LinkOpenError::Exhausted)
        ));
        crate::set_all_netif_links(false);
        let down = dial("udp/127.0.0.1:7447#iface=lo0").map(|socket| socket.local());
        crate::set_all_netif_links(true);
        assert_eq!(down, Err(LinkOpenError::Exhausted));
    }

    /// A datagram longer than the socket takes is lent to nobody and counted as cut, not as a
    /// full queue; one of exactly that length is read whole (the CONTROL). Turned red by a
    /// socket that lends the first `SESSION_RX_SLOT_SIZE` bytes of a longer datagram, or counts
    /// it with the back-pressure drops.
    #[test]
    fn a_datagram_longer_than_the_socket_is_counted_cut_and_read_by_nobody() {
        let (_gate, link) = lwip_test_link();
        let link: Link = Box::leak(Box::new(link));
        let mut socket = LwipDatagram::bind(&net(link), at(7515)).expect("bind");
        let wide: crate::LwipUdpSocket<{ SESSION_RX_SLOT_SIZE + 1 }, 2> =
            crate::test_bind::bind(link, 7516).expect("bind the wide socket");
        let to = crate::ipv4_addr_loopback();
        let past = std::vec![0x5Au8; SESSION_RX_SLOT_SIZE + 1];
        let mut buf = std::vec![0u8; SESSION_RX_SLOT_SIZE];

        wide.send_to(to, 7515, &past)
            .expect("a datagram past the socket leaves a wider one");
        link.poll_loopback();
        link.check_timeouts();
        assert_eq!(socket.try_recv(&mut buf), Ok(None));
        assert_eq!(socket.rx_cut_count(), 1);
        assert_eq!(socket.rx_drop_count(), 0);

        wide.send_to(to, 7515, &past[..SESSION_RX_SLOT_SIZE])
            .expect("CONTROL: a datagram of the socket's length leaves");
        link.poll_loopback();
        link.check_timeouts();
        assert_eq!(
            socket.try_recv(&mut buf),
            Ok(Some(Received::whole(SESSION_RX_SLOT_SIZE, at(7516))))
        );
        assert_eq!(socket.rx_cut_count(), 1);
    }

    /// Everything `socket` is lent now, each taken off its queue.
    fn drain<S: DatagramSocket<Error = LwipDatagramError>>(
        socket: &S,
    ) -> Vec<(Vec<u8>, SocketAddr)> {
        let mut got = Vec::new();
        while socket
            .lend_recv(OnDatagram::new(&mut |bytes: &[u8], from: SocketAddr| {
                got.push((bytes.to_vec(), from));
                true
            }))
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
                to.lend_recv(OnDatagram::new(&mut |bytes: &[u8], source: SocketAddr| {
                    seen = Some((bytes.to_vec(), source));
                    false
                })),
                Ok(true)
            );
            assert_eq!(
                seen,
                Some((b"lent in place".to_vec(), at(7491))),
                "kept at the head"
            );
        }
        assert_eq!(drain(&to), std::vec![(b"lent in place".to_vec(), at(7491))]);
        assert_eq!(
            to.lend_recv(OnDatagram::new(&mut |_: &[u8], _: SocketAddr| true)),
            Ok(false),
            "nothing queued"
        );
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
    /// refused whole and lost alone as one too long, and one of exactly that length goes; one
    /// refused for no route is lost alone too, and an address lwIP never carries ends the link (the
    /// CONTROL).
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
            Some(DatagramLoss::Refused),
            "ERR_RTE, no route"
        );
        assert_eq!(
            LwipDatagram::<Link>::lost_datagram(&LwipDatagramError::Ipv6),
            None,
            "CONTROL: an address lwIP never carries"
        );
    }

    /// A sender that may wait for lwIP's memory is told there is none and nothing waits: what would
    /// free it runs on the sender's own thread, after its send. An ask that may not wait is left to
    /// the send. Turned red by the provided answer (`DatagramSocket::wait_to_send`), by which a
    /// link offers its datagram again and again for as long as its sender may wait.
    #[test]
    fn a_wait_for_lwips_memory_is_answered_at_once() {
        let (_gate, link) = lwip_test_link();
        let link: Link = Box::leak(Box::new(link));
        let socket = LwipDatagram::bind(&net(link), at(7513)).expect("bind");
        assert_eq!(socket.wait_to_send(5_000_000), (false, 0));
        assert_eq!(socket.wait_to_send(0), (true, 0));
    }

    /// The one refusal that ends a link is told as an endpoint this build has none for, and lwIP's
    /// own numbers end none. Turned red by an end told with no cause of its own, or a number of
    /// `LOSS_ROWS` that ends the link beside it.
    #[test]
    fn only_an_address_lwip_never_carries_ends_the_link() {
        let cause = |error| LwipDatagram::<Link>::lost_cause_of(&error);
        assert_eq!(
            cause(LwipDatagramError::Ipv6),
            Some(LostCause::found(
                LinkCauseKind::Endpoint,
                LostCause::OsError(0)
            ))
        );
        for refused in [LinkError::PbufAlloc, LinkError::SendFailed(-4)] {
            assert_eq!(cause(LwipDatagramError::Link(refused)), None);
        }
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

    /// A heap link over lwIP is the datagram body of the engine's one link type: it reads each
    /// datagram where lwIP queued it, holding no receive buffer, and lends its session from a ring
    /// one longest datagram long: a lend holds what was asked, held to that datagram, and the
    /// longest held leaves no room for a second frame, the same memory lent again once given back.
    /// CONTROL: a datagram sent through the link reaches its peer, and the peer's answer reaches
    /// the link. Once it sent, the link names its end by the address lwIP routes the peer from.
    /// Turned red by heap links over lwIP that are not the engine's (`lwip_ip_links`), by a stack
    /// that raises the one slot to the session's need, by one that sizes the link's buffers by a
    /// receive length (`LinkShape::datagram_buffers`), and by links that bind a fixed address
    /// in place of the unspecified one.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_heap_link_over_lwip_is_the_datagram_body_and_lends_one_slot() {
        use wz_runtime_coop::link_body::LinkBody;
        use wz_runtime_coop::session_drive::{Locator, SessionDatagramLink, SessionLinks};
        use wz_session_core::link::{BoxedLinkDriver, LinkEnd, LinkSendOutcome};
        use wz_session_core::qos::Priority;
        use wz_session_core::reliability::Reliability;

        let (_gate, link) = lwip_test_link();
        let link: Link = Box::leak(Box::new(link));
        let net = net(link);
        let links = lwip_ip_links(net);
        let peer = LwipDatagram::bind(&net, at(7581)).expect("bind the peer");
        let opened = links
            .open_initiator(Locator::udp(at(7581)))
            .expect("a dial over the loopback");
        let sink = &**opened.sink();
        assert!(
            matches!(&sink, LinkBody::Flow(flow) if flow.is_datagram()),
            "the datagram body"
        );
        assert_eq!(sink.link_rx_capacity(), SESSION_RX_SLOT_SIZE);

        for (round, want) in [1, 8, SESSION_RX_SLOT_SIZE, 1_000_000]
            .into_iter()
            .enumerate()
        {
            let lent = sink
                .tx_lend(want, Priority::DEFAULT)
                .unwrap_or_else(|| panic!("round {round}: the ring has room once given back"));
            assert_eq!(
                lent.grant.headroom, 0,
                "lwIP writes its own headers in front"
            );
            assert_eq!(
                lent.len,
                want.min(SESSION_RX_SLOT_SIZE),
                "round {round}: what was asked, held to the longest datagram"
            );
            sink.tx_slot_abort(lent.grant.slot);
        }

        let mut first = None;
        for round in 0..2 {
            let lent = sink
                .tx_lend(usize::MAX, Priority::DEFAULT)
                .unwrap_or_else(|| panic!("round {round}: the longest datagram"));
            assert_eq!(
                lent.len, SESSION_RX_SLOT_SIZE,
                "round {round}: the whole ring"
            );
            assert_eq!(
                *first.get_or_insert(lent.base),
                lent.base,
                "round {round}: the same memory at every lend"
            );
            assert!(
                sink.tx_lend(8, Priority::DEFAULT).is_none(),
                "round {round}: no room for a second frame beside the longest"
            );
            sink.tx_slot_abort(lent.grant.slot);
        }

        assert_eq!(
            sink.send_blocking(b"out", Reliability::Reliable),
            LinkSendOutcome::Sent
        );
        peer.wait_readable(0);
        let got = drain(&peer);
        assert_eq!(got.len(), 1, "CONTROL: the peer got the datagram");
        assert_eq!(got[0].0, b"out".to_vec());
        peer.send_to(got[0].1, b"back").expect("sent");
        let pump = opened.pump();
        pump.service();
        let mut read = None;
        assert!(pump.recv_with(&mut |bytes| read = Some(bytes.to_vec())));
        assert_eq!(
            read.as_deref(),
            Some(&b"back"[..]),
            "CONTROL: the link read it"
        );

        let ends = sink.link_ends().expect("a link that sent has its ends");
        assert_eq!(ends.dst, LinkEnd::Ip(at(7581)), "the peer's end");
        assert!(
            matches!(ends.src, LinkEnd::Ip(src) if src.ip() == IpAddr::V4(Ipv4Addr::LOCALHOST)),
            "the end lwIP routes the peer from, not the unspecified address: {:?}",
            ends.src
        );
    }

    /// A heap link over lwIP that accepts has no peer until its first `InitSyn`: a frame its
    /// session sends from the one slot before then is dropped as the writer's end, reported and
    /// not swallowed, and the slot comes back with the drop, so the next round is lent it again.
    /// Turned red by a send with no peer that keeps the slot, or that answers `Sent`.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_heap_acceptor_over_lwip_drops_a_send_before_its_peer_and_gets_its_slot_back() {
        use wz_runtime_coop::session_drive::SessionLinks;
        use wz_session_core::link::{BoxedLinkDriver, LinkDropCause, LinkSendOutcome};
        use wz_session_core::qos::Priority;
        use wz_session_core::reliability::Reliability;

        let (_gate, link) = lwip_test_link();
        let link: Link = Box::leak(Box::new(link));
        let opened = lwip_ip_links(net(link))
            .open_acceptor(7583)
            .expect("bind the acceptor");
        let sink = &**opened.sink();
        for round in 0..2 {
            let lent = sink
                .tx_lend(8, Priority::DEFAULT)
                .unwrap_or_else(|| panic!("round {round}: the one slot is lent"));
            assert_eq!(
                sink.tx_slot_send(
                    lent.grant.slot,
                    0,
                    4,
                    Reliability::Reliable,
                    Priority::DEFAULT
                ),
                LinkSendOutcome::Dropped(LinkDropCause::Refused),
                "round {round}: a send with no peer is reported"
            );
        }
    }

    /// The buffers a lending MAC double has lent and not had back, by cookie.
    #[cfg(feature = "rx-hold")]
    type LentBuffers = std::rc::Rc<RefCell<Vec<(u32, Vec<u8>)>>>;

    /// A MAC that lends each received frame out of a buffer of its own and records which come
    /// back.
    #[cfg(feature = "rx-hold")]
    struct Lending {
        inbox: std::rc::Rc<RefCell<std::collections::VecDeque<Vec<u8>>>>,
        lent: LentBuffers,
        returned: std::rc::Rc<RefCell<Vec<u32>>>,
    }

    #[cfg(feature = "rx-hold")]
    impl crate::ethernet::EthernetMac for Lending {
        fn mac_address(&self) -> [u8; 6] {
            [0x02, 0, 0, 0, 0, 0x2a]
        }
        fn transmit(&mut self, _frame: &[u8]) -> bool {
            true
        }
        fn receive(&mut self, _buf: &mut [u8]) -> Option<usize> {
            None
        }
        fn loans_rx(&self) -> bool {
            true
        }
        fn receive_loan(&mut self) -> Option<wz_runtime_core::RxLoan> {
            let frame = self.inbox.borrow_mut().pop_front()?;
            let cookie = self.lent.borrow().len() as u32 + self.returned.borrow().len() as u32;
            let (ptr, len) = (frame.as_ptr(), frame.len());
            self.lent.borrow_mut().push((cookie, frame));
            Some(wz_runtime_core::RxLoan { ptr, len, cookie })
        }
        fn return_rx(&mut self, cookie: u32) {
            self.lent.borrow_mut().retain(|(c, _)| *c != cookie);
            self.returned.borrow_mut().push(cookie);
        }
    }

    /// A UDP datagram on the wire to `10.9.2.1:dst` from `10.9.2.2:7601`, with no UDP checksum
    /// (zero, which IPv4 allows).
    #[cfg(feature = "rx-hold")]
    fn udp_frame(dst: u16, payload: &[u8]) -> Vec<u8> {
        let mut ip = Vec::new();
        ip.extend_from_slice(&[0x45, 0x00]);
        ip.extend_from_slice(&(28 + payload.len() as u16).to_be_bytes());
        ip.extend_from_slice(&[0, 0, 0, 0, 64, 17, 0, 0, 10, 9, 2, 2, 10, 9, 2, 1]);
        let mut sum: u32 = ip
            .chunks(2)
            .map(|w| u32::from(u16::from_be_bytes([w[0], w[1]])))
            .sum();
        while sum > 0xffff {
            sum = (sum & 0xffff) + (sum >> 16);
        }
        ip[10..12].copy_from_slice(&(!(sum as u16)).to_be_bytes());
        let mut f = Vec::new();
        f.extend_from_slice(&[0x02, 0, 0, 0, 0, 0x2a, 0x02, 0, 0, 0, 0, 0x2b, 0x08, 0x00]);
        f.extend_from_slice(&ip);
        f.extend_from_slice(&7601u16.to_be_bytes());
        f.extend_from_slice(&dst.to_be_bytes());
        f.extend_from_slice(&(8 + payload.len() as u16).to_be_bytes());
        f.extend_from_slice(&[0, 0]);
        f.extend_from_slice(payload);
        f
    }

    /// Under `rx-hold` a socket lends a datagram a MAC lent WHERE THE MAC WROTE IT: the bytes the
    /// reader is lent lie inside the MAC's own buffer behind the frame's headers, with the sender's
    /// address, and the buffer goes back to the MAC once the reader takes the datagram, not
    /// before. CONTROL: a lend the reader leaves keeps the buffer lent. Turned red by a socket that
    /// does not ask lwIP to hold the frames its MAC lends (`LwipDatagram::over`), whose datagram
    /// is a copy.
    #[cfg(feature = "rx-hold")]
    #[test]
    fn under_rx_hold_a_datagram_is_lent_in_the_buffer_its_mac_wrote() {
        use crate::ethernet::Ipv4Config;
        use crate::test_bind::add_netif;
        use std::rc::Rc;

        let (_gate, link) = lwip_test_link();
        let link: Link = Box::leak(Box::new(link));
        let inbox = Rc::new(RefCell::new(std::collections::VecDeque::new()));
        let lent = Rc::new(RefCell::new(Vec::new()));
        let returned = Rc::new(RefCell::new(Vec::new()));
        let mut node = add_netif(
            link,
            Lending {
                inbox: inbox.clone(),
                lent: lent.clone(),
                returned: returned.clone(),
            },
            Ipv4Config {
                address: [10, 9, 2, 1],
                netmask: [255, 255, 255, 0],
                gateway: [0, 0, 0, 0],
            },
        )
        .expect("interface");
        let socket =
            LwipDatagram::bind(&net(link), SocketAddr::from((Ipv4Addr::UNSPECIFIED, 7485)))
                .expect("bind");

        let payload = b"read where the MAC wrote it";
        inbox.borrow_mut().push_back(udp_frame(7485, payload));
        assert_eq!(node.poll(), 1);
        let buffer = {
            let lent = lent.borrow();
            let (_, frame) = lent.first().expect("the frame is still lent");
            (frame.as_ptr() as usize, frame.len())
        };

        let mut seen = None;
        assert!(socket
            .lend_recv(OnDatagram::new(&mut |bytes: &[u8], from: SocketAddr| {
                seen = Some((bytes.as_ptr() as usize, bytes.to_vec(), from));
                false
            }))
            .expect("a sound socket"));
        assert!(
            returned.borrow().is_empty(),
            "CONTROL: a datagram the reader left keeps its buffer lent"
        );
        let (at, bytes, from) = seen.expect("the datagram was lent");
        assert_eq!(bytes, payload);
        assert_eq!(from, SocketAddr::from(([10, 9, 2, 2], 7601)));
        assert_eq!(
            at,
            buffer.0 + 14 + 20 + 8,
            "the bytes are the MAC's buffer, behind the headers"
        );
        assert!(at + bytes.len() <= buffer.0 + buffer.1);

        assert!(socket
            .lend_recv(OnDatagram::new(&mut |_: &[u8], _: SocketAddr| true))
            .expect("a sound socket"));
        assert_eq!(*returned.borrow(), std::vec![0u32], "given back once taken");
        assert!(lent.borrow().is_empty());
    }
}
