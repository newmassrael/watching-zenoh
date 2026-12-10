// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The link a test's session runs over, opened as an image opens it, on either profile.
//!
//! On the slot profile it is lwIP's socket in the one link body every slot stack opens
//! (`LwipBody`), written into the session's slot by the stack (`IpStack::datagram_link_in`), its
//! frame buffer out of a table, and bound to the peer it sends to, as the link of a session a
//! listener admitted is. On the heap profile it is a link of lwIP's heap links (`LwipIpLinks`),
//! which its session's sink owns. Either way the ends are named, and their sockets bound, by
//! [`pair`] or [`looped`], before any window a test counts. A test file includes it as it
//! includes `alloc_count`:
//!
//! ```text
//! #[path = "support/lwip_link.rs"]
//! mod lwip_link;
//! ```

// Each file uses the part of it its test needs.
#![allow(dead_code)]

#[cfg(feature = "session-slot")]
pub use on_the_slot::*;
#[cfg(feature = "session-slot")]
mod on_the_slot {
    use core::mem::MaybeUninit;
    use core::net::{Ipv4Addr, SocketAddr};
    use core::ops::Deref;

    #[cfg(not(feature = "static-link-storage"))]
    use wz_link_lwip::rx_sockets::bind_session_rx;
    use wz_link_lwip::rx_sockets::{SessionRxSocket, SESSION_RX_SLOT_SIZE};
    #[cfg(feature = "static-link-storage")]
    use wz_link_lwip::test_bind::session_rx as bind_session_rx;
    use wz_link_lwip::LwipLink;
    use wz_session_core::byte_cells::ByteCells;
    use wz_session_core::link::{BoxedLinkDriver, LinkEnd};
    use wz_session_core::transport_refusal::LinkOpenError;
    use wz_session_lwip::datagram::{lwip_ip_stack, LwipBody, LwipDatagram, LwipIpStack};
    use wz_session_lwip::LwipLinks;

    /// The frame buffers of the links a test holds at once, more than any test holds: the
    /// table an image declares with a cell for each session it holds.
    static FRAMES: ByteCells<SESSION_RX_SLOT_SIZE, 8> = ByteCells::new();

    /// The stack a test's links are opened on: the node's lwIP, frames out of [`FRAMES`]. Made
    /// before any window a test counts: with `static-link-storage` it leaks the pool its links
    /// would bind from, which a test may do and a firmware may not.
    pub fn stack<L: Deref<Target = LwipLink> + Clone + 'static>(link: &L) -> LwipIpStack<L> {
        #[cfg(not(feature = "static-link-storage"))]
        let net = LwipLinks::new(link.clone());
        #[cfg(feature = "static-link-storage")]
        let net = LwipLinks::new(link.clone(), wz_link_lwip::test_bind::session_sockets());
        lwip_ip_stack(net, Ipv4Addr::UNSPECIFIED, &FRAMES)
    }

    /// The loopback address on `port`.
    pub fn at(port: u16) -> SocketAddr {
        SocketAddr::from(([127, 0, 0, 1], port))
    }

    /// One end of a session: its socket, bound, and the port of the peer it sends to.
    pub struct End<L> {
        link: L,
        socket: SessionRxSocket,
        peer: u16,
    }

    /// The two ends of a pair: the acceptor's socket bound on `port`, the initiator's on a port
    /// lwIP picks, each sending to the other.
    pub fn pair<L: Deref<Target = LwipLink> + Clone>(link: &L, port: u16) -> (End<L>, End<L>) {
        let acceptor = bind_session_rx(link, port).expect("bind the acceptor");
        let initiator = bind_session_rx(link, 0).expect("bind the initiator");
        let initiator_port = initiator.local_port();
        (
            End {
                link: link.clone(),
                socket: acceptor,
                peer: initiator_port,
            },
            End {
                link: link.clone(),
                socket: initiator,
                peer: port,
            },
        )
    }

    /// An end bound on a port lwIP picks that sends to `peer`: a dial's.
    pub fn dial<L: Deref<Target = LwipLink> + Clone>(link: &L, peer: u16) -> End<L> {
        End {
            link: link.clone(),
            socket: bind_session_rx(link, 0).expect("bind the dial"),
            peer,
        }
    }

    /// An end bound on `port` that sends to itself, for a test of the table a link lives in.
    pub fn looped<L: Deref<Target = LwipLink> + Clone>(link: &L, port: u16) -> End<L> {
        End {
            link: link.clone(),
            socket: bind_session_rx(link, port).expect("bind"),
            peer: port,
        }
    }

    impl<L: Deref<Target = LwipLink> + Clone + 'static> End<L> {
        /// The end's link, written into `out` by `stack`: what a slot's claim makes in the slot.
        /// A frame table with no buffer free is [`LinkOpenError::Exhausted`].
        pub fn body_in(
            self,
            stack: &LwipIpStack<L>,
            out: &mut MaybeUninit<LwipBody<L>>,
        ) -> Result<(), LinkOpenError> {
            let datagram = LwipDatagram::over(self.link, self.socket, Ipv4Addr::UNSPECIFIED);
            #[cfg(feature = "session-unicast-accept")]
            let socket = wz_runtime_coop::udp_lanes::LaneSocket::Own(datagram);
            #[cfg(not(feature = "session-unicast-accept"))]
            let socket = datagram;
            stack.datagram_link_in(socket, at(self.peer), out)
        }

        /// [`Self::body_in`], by value: what a claim that is handed its link is handed.
        pub fn body(self, stack: &LwipIpStack<L>) -> LwipBody<L> {
            let mut out = MaybeUninit::uninit();
            self.body_in(stack, &mut out)
                .expect("the frame table has a buffer free");
            // SAFETY: `body_in` answered `Ok`, so the stack wrote `out`.
            unsafe { out.assume_init() }
        }
    }

    /// The port of the peer `body` sends to.
    pub fn peer_port<L: Deref<Target = LwipLink> + Clone + 'static>(
        body: &LwipBody<L>,
    ) -> Option<u16> {
        match body.link_ends()?.dst {
            LinkEnd::Ip(peer) => Some(peer.port()),
            _ => None,
        }
    }
}

#[cfg(not(feature = "session-slot"))]
pub use on_the_heap::*;
#[cfg(not(feature = "session-slot"))]
mod on_the_heap {
    use core::net::SocketAddr;
    use core::ops::Deref;

    use wz_link_lwip::LwipLink;
    use wz_runtime_coop::session_drive::{Locator, OpenedLink, SessionLinks};
    use wz_session_lwip::{lwip_ip_links, LwipIpLinks, LwipLinks};

    /// What a session of [`LwipIpLinks`] is opened over.
    pub type Opened<L> = OpenedLink<<LwipIpLinks<L> as SessionLinks>::Pump>;

    /// lwIP's heap links over the node's lwIP: `LwipLinks::new` by default, and with
    /// `static-link-storage` over a pool of sockets it leaks, which a test may do and a firmware
    /// may not.
    pub fn links<L: Deref<Target = LwipLink> + Clone + 'static>(link: &L) -> LwipIpLinks<L> {
        #[cfg(not(feature = "static-link-storage"))]
        let net = LwipLinks::new(link.clone());
        #[cfg(feature = "static-link-storage")]
        let net = LwipLinks::new(link.clone(), wz_link_lwip::test_bind::session_sockets());
        lwip_ip_links(net)
    }

    /// The two links of a pair, opened before any window a test counts: the acceptor's on
    /// `port`, the initiator's dialled to it.
    pub fn pair<L: Deref<Target = LwipLink> + Clone + 'static>(
        link: &L,
        port: u16,
    ) -> (Opened<L>, Opened<L>) {
        let links = links(link);
        let acceptor = links.open_acceptor(port).expect("open the acceptor");
        let initiator = links
            .open_initiator(Locator::udp(SocketAddr::from(([127, 0, 0, 1], port))))
            .expect("dial the acceptor");
        (acceptor, initiator)
    }
}
