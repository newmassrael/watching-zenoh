// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `LwipLinks`: the lwIP stack a node's session sockets are bound in, the network of lwIP's
//! datagram socket (`crate::datagram::LwipDatagram`): a session socket bound on a port for an
//! acceptor, on a port lwIP picks for an initiator, out of the image's pool where it declared one.

#[cfg(not(feature = "session-slot"))]
use alloc::rc::Rc;
use core::ops::Deref;

use wz_session_core::transport_refusal::LinkOpenError;

#[cfg(not(feature = "static-link-storage"))]
use crate::rx_sockets::bind_session_rx;
use crate::rx_sockets::SessionRxSocket;
#[cfg(feature = "static-link-storage")]
use crate::rx_sockets::SessionSocketSource;
use crate::{LinkError, LwipLink};

/// The handle a [`LwipLinks`] holds the lwIP stack by, unless it is given another:
/// an `Rc` of the link, or under `session-slot` a reference to a `static` one
/// (`LwipLink::init_static`), so that nothing a node on that profile opens a link
/// with is behind a pointer to the heap (fixed-memory step S9c).
#[cfg(not(feature = "session-slot"))]
pub type StackHandle = Rc<LwipLink>;

/// See the `Rc` form of this alias.
#[cfg(feature = "session-slot")]
pub type StackHandle = &'static LwipLink;

/// The lwIP stack a node's session sockets are bound in: the network of lwIP's datagram socket
/// (`crate::datagram::LwipDatagram`).
///
/// Generic over the handle `L` it holds the stack by: what a link needs of the stack is a
/// reference to it, and who owns the stack is the image's business (`Rc` where there is a heap, a
/// `&'static` where there is not).
///
/// `Copy` when its handle is: a stack of the slot profile holds it as the network its sockets
/// are bound in (`crate::datagram::LwipDatagram`), and that stack is copied.
#[derive(Clone, Copy)]
pub struct LwipLinks<L: Deref<Target = LwipLink> + Clone = StackHandle> {
    link: L,
    /// Round 3277 (`static-link-storage`) -- where the session sockets this opens
    /// are bound out of: a `static` pool the image declared, which is what keeps
    /// each socket's state off the heap.
    #[cfg(feature = "static-link-storage")]
    sockets: &'static dyn SessionSocketSource,
}

impl<L: Deref<Target = LwipLink> + Clone> LwipLinks<L> {
    /// Links over `link`, the witness that lwIP is initialised.
    #[cfg(not(feature = "static-link-storage"))]
    pub fn new(link: L) -> Self {
        Self { link }
    }

    /// Round 3277 (`static-link-storage`) -- links over `link` that bind each
    /// session socket they open out of `sockets`, a `static`
    /// `wz_link_lwip::rx_sockets::SessionRxPool` the image declares. Its capacity
    /// is the number of sessions' sockets open at once; one open that finds it full
    /// is `LinkOpenError::Exhausted`, counted by the pool, with nothing allocated
    /// instead.
    #[cfg(feature = "static-link-storage")]
    pub fn new(link: L, sockets: &'static dyn SessionSocketSource) -> Self {
        Self { link, sockets }
    }

    /// The stack handle, for a firmware that also pumps lwIP's timers.
    pub fn link(&self) -> &L {
        &self.link
    }

    /// Bind a session socket on `port` (0 asks lwIP for a free one) and hand it over
    /// bare: what a listener's socket is made of (the slot profile's `bind_listener`), which reads
    /// and sends for every session it accepts, and what a link of a session that owns its
    /// own is made over (`crate::datagram::LwipDatagram`).
    pub fn bind_socket(&self, port: u16) -> Result<SessionRxSocket, LinkOpenError> {
        // A full pool is the same `Exhausted` a port lwIP refuses is.
        self.bind_rx(port).map_err(|_| LinkOpenError::Exhausted)
    }

    /// [`Self::bind_socket`], with lwIP's own word for a refusal.
    pub(crate) fn bind_rx(&self, port: u16) -> Result<SessionRxSocket, LinkError> {
        #[cfg(not(feature = "static-link-storage"))]
        {
            bind_session_rx(&self.link, port)
        }
        // Round 3277 (`static-link-storage`): the socket's state is a cell of the
        // pool the image handed to `new`.
        #[cfg(feature = "static-link-storage")]
        {
            self.sockets.bind_session_rx(&self.link, port)
        }
    }
}

#[cfg(all(test, not(feature = "session-slot")))]
mod tests {
    use super::*;
    use core::net::SocketAddr;
    use wz_runtime_coop::link_cells::CellRef;
    use wz_runtime_coop::session_drive::{Locator, SessionLinks};

    /// The heap form's links over the loopback, bound in `link`: on `static-link-storage` out of
    /// a leaked pool of sockets (a test is host code and may allocate; a firmware declares a
    /// `static` pool instead).
    fn test_links(link: Rc<LwipLink>) -> crate::datagram::LwipIpLinks {
        #[cfg(not(feature = "static-link-storage"))]
        let net = LwipLinks::new(link);
        #[cfg(feature = "static-link-storage")]
        let net = LwipLinks::new(link, crate::test_bind::session_sockets());
        crate::datagram::lwip_ip_links(net)
    }

    /// A port that is taken is refused as exhaustion, which is what makes a dial
    /// retry and a listener try again, not a panic: the stack's own refusal is
    /// the stack's to report. It is free again once the end holding it is gone.
    #[test]
    fn a_port_already_bound_is_refused_as_exhaustion_and_free_again_once_released() {
        let (_serial, link) = crate::lwip_test_link();
        let links = test_links(Rc::new(link));
        let held = links.open_acceptor(7551).expect("the first bind");
        std::assert!(
            matches!(links.open_acceptor(7551), Err(LinkOpenError::Exhausted)),
            "a second bind of the same port"
        );
        drop(held);
        std::assert!(
            links.open_acceptor(7551).is_ok(),
            "the port is free once its end is dropped"
        );
    }

    /// The port's lwIP has no IPv6: an IPv6 locator is refused as one this stack never dials,
    /// and no socket is bound for it.
    #[test]
    fn an_ipv6_locator_is_unsupported_and_binds_no_socket() {
        fn opens_ipv6<T: SessionLinks>(_: &T) -> bool {
            T::IPV6
        }
        let (_serial, link) = crate::lwip_test_link();
        let links = test_links(Rc::new(link));
        std::assert!(
            !opens_ipv6(&links),
            "an endpoint read for this stack is read as IPv4 alone"
        );
        let v6 = SocketAddr::from((core::net::Ipv6Addr::LOCALHOST, 7552));
        std::assert!(matches!(
            links.open_initiator(Locator::udp(v6)),
            Err(LinkOpenError::Unsupported)
        ));
        std::assert!(
            links.open_acceptor(7553).is_ok(),
            "CONTROL: the stack binds an IPv4 end"
        );
    }

    /// A link is held by its sink alone: the pump reads the link the sink owns, and the port is
    /// free again once the sink goes, the pump's reference holding nothing. CONTROL: a second
    /// bind of the port while the link stands is refused. Turned red by links that count their
    /// pump, or a sink that leaves its socket bound.
    #[test]
    fn an_owned_link_is_let_go_by_its_sink_and_frees_its_port() {
        let (_serial, link) = crate::lwip_test_link();
        let links = test_links(Rc::new(link));
        let held = links.open_acceptor(7571).expect("the first bind");
        std::assert!(
            matches!(links.open_acceptor(7571), Err(LinkOpenError::Exhausted)),
            "CONTROL: a second bind of the same port"
        );
        // SAFETY: the copy is read while `held`, which holds its sink, lives.
        let pumped = unsafe { held.pump().reference() };
        std::assert!(
            core::ptr::eq(
                CellRef::as_ptr(&pumped),
                core::ptr::from_ref(&**held.sink())
            ),
            "the pump reads the link the sink owns"
        );
        // The pump, a reference, goes with the rest of the opened link here; the sink is kept.
        let sink = held.into_sink();
        std::assert!(
            matches!(links.open_acceptor(7571), Err(LinkOpenError::Exhausted)),
            "the pump's reference let nothing go"
        );
        drop(sink);
        std::assert!(
            links.open_acceptor(7571).is_ok(),
            "the port is free once the sink is dropped"
        );
    }

    /// The port's lwIP has no IPv6 and the links carry no stream: an IPv6 dial and a TCP one
    /// are refused as ones the stack never opens, and bind nothing. CONTROL: the port the refused
    /// dials named is free for an acceptor. Turned red by links that open what the stack never
    /// dials.
    #[test]
    fn an_owned_dial_of_ipv6_or_a_stream_is_unsupported_and_binds_nothing() {
        let (_serial, link) = crate::lwip_test_link();
        let links = test_links(Rc::new(link));
        let v6 = SocketAddr::from((core::net::Ipv6Addr::LOCALHOST, 7572));
        std::assert!(matches!(
            links.open_initiator(Locator::udp(v6)),
            Err(LinkOpenError::Unsupported)
        ));
        let v4 = SocketAddr::from((core::net::Ipv4Addr::LOCALHOST, 7572));
        std::assert!(matches!(
            links.open_initiator(Locator::tcp(v4)),
            Err(LinkOpenError::Unsupported)
        ));
        std::assert!(
            links.open_acceptor(7572).is_ok(),
            "CONTROL: the refused dials bound nothing on the port"
        );
    }
}
