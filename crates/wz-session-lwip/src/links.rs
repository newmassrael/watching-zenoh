// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `LwipLinks` — lwIP's side of the session shell's `SessionLinks` seam.
//!
//! The shell (`wz-session-mcu`) opens two kinds of link and names no stack:
//! one that accepts on a port, one that dials an address. This is what each is on
//! lwIP: a session socket bound on the port for an acceptor, on a port lwIP
//! picks for an initiator, wrapped in the [`LwipUdpDriver`] that is the session's
//! outbound sink, in one cell with the lwIP link the drive loop pumps
//! (`crate::owned_links::LwipOwnedLink`), held by the session's sink alone.
//!
//! These are the four lines the admin node and its dialer used to carry for
//! themselves (`bind_session_rx`, `LwipUdpDriver::new`, the pair handed to
//! `spawn_session`), moved to the one place that knows the stack.

#[cfg(not(feature = "session-slot"))]
use alloc::rc::Rc;
use core::mem::MaybeUninit;
use core::ops::Deref;

use core::net::SocketAddr;
#[cfg(not(feature = "static-link-storage"))]
use wz_link_lwip::rx_sockets::bind_session_rx;
use wz_link_lwip::rx_sockets::SessionRxSocket;
#[cfg(feature = "static-link-storage")]
use wz_link_lwip::rx_sockets::SessionSocketSource;
use wz_link_lwip::{ipv4_addr_from_octets, LinkError, LwipLink};

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use wz_runtime_coop::ip_link::{owned_behind_tables, OwnedLink, OwnedOpenLink};
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use wz_runtime_coop::link_cells::OneTask;
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use wz_runtime_coop::owned_session::OwnedLinkParts;
use wz_runtime_coop::session_drive::LinkOpenError;
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use wz_runtime_coop::session_drive::{
    LinkProto, Locator, OpenedLink, SessionDatagramLink, SessionLinks,
};
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use wz_runtime_coop::sync::Shared;
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use wz_session_core::link::BoxedLinkDriver;

use crate::driver::{share_socket, DriverHandle, LwipUdpDriver, SharedSessionSocket};
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use crate::owned_links::LwipOwnedLink;
use crate::session_drive::LwipSessionLink;

/// The handle a [`LwipLinks`] holds the lwIP stack by, unless it is given another:
/// an `Rc` of the link, or under `session-slot` a reference to a `static` one
/// (`LwipLink::init_static`), so that nothing a node on that profile opens a link
/// with is behind a pointer to the heap (fixed-memory step S9c).
#[cfg(not(feature = "session-slot"))]
pub type StackHandle = Rc<LwipLink>;

/// See the `Rc` form of this alias.
#[cfg(feature = "session-slot")]
pub type StackHandle = &'static LwipLink;

/// What the drive loop reads a link of [`LwipLinks`] through: a reference that counts nothing on
/// the link its session's sink owns, behind the table of the session's link.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub type LwipPump = OwnedLink<dyn SessionDatagramLink, OneTask>;

/// What the task of a session over a link of [`LwipLinks`] on the clock `C` keeps of it: the pump
/// that reads it, the session's handle on its actions, and the hold that owns the link and the
/// actions, which lets them go after the pump (`wz_runtime_coop::owned_session::OwnedLinkParts`).
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub type LwipLinkParts<C> = OwnedLinkParts<C, dyn BoxedLinkDriver, Shared, LwipPump>;

/// The links of a node whose network stack is lwIP.
///
/// Generic over the handle `L` it holds the stack by, as [`LwipSessionLink`] is, and
/// for the same reason: what a link needs of the stack is a reference to it, and
/// who owns the stack is the image's business (`Rc` where there is a heap, a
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

    /// Bind a session socket on `port` (0 asks lwIP for a free one) and wrap it
    /// in the driver that is a session's outbound sink: the half of opening a
    /// link that only this stack can do. Under `session-slot` this is the whole
    /// of it, and the driver is moved into a slot of
    /// `wz_session_core::session_slot::SessionSlots` by the caller; on the other
    /// profiles `SessionLinks` wraps it in an `Rc`.
    ///
    /// `peer` is the link's peer, which the initiator dialled; an acceptor's link
    /// has none until its first `InitSyn`. The port's lwIP has no IPv6, so an IPv6
    /// peer is [`LinkOpenError::Unsupported`], before a socket is bound.
    ///
    /// By value: a node makes the driver where it keeps it ([`Self::bind_driver_in`]).
    pub fn bind_driver(&self, port: u16, peer: SocketAddr) -> Result<LwipUdpDriver, LinkOpenError> {
        let (socket, addr, port) = self.bind_dialled(port, peer)?;
        Ok(LwipUdpDriver::new(socket, addr, port))
    }

    /// [`Self::bind_driver`], made in `out`, the place the driver is kept (a session's
    /// slot): `out` is written exactly when `Ok` is answered.
    pub fn bind_driver_in(
        &self,
        out: &mut MaybeUninit<LwipUdpDriver>,
        port: u16,
        peer: SocketAddr,
    ) -> Result<(), LinkOpenError> {
        let (socket, addr, port) = self.bind_dialled(port, peer)?;
        LwipUdpDriver::new_in(out, socket, addr, port);
        Ok(())
    }

    /// The socket of a link that dials `peer`, bound on `port`, and the peer as lwIP
    /// names it.
    pub(crate) fn bind_dialled(
        &self,
        port: u16,
        peer: SocketAddr,
    ) -> Result<(SharedSessionSocket, u32, u16), LinkOpenError> {
        let SocketAddr::V4(peer) = peer else {
            return Err(LinkOpenError::Unsupported);
        };
        let socket = self.bind_socket(port)?;
        Ok((
            share_socket(socket),
            ipv4_addr_from_octets(peer.ip().octets()),
            peer.port(),
        ))
    }

    /// Bind a session socket on `port` (0 asks lwIP for a free one) and hand it over
    /// bare: what a listener takes (`SessionListener::listen`), which reads and sends
    /// for every session it accepts through the one socket, and what
    /// [`Self::bind_driver`] wraps for a session that owns its own.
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

    /// The pump the drive loop services for a session whose driver is `driver`.
    pub fn pump_over(&self, driver: DriverHandle) -> LwipSessionLink<L> {
        LwipSessionLink::new(self.link.clone(), driver)
    }

    /// The two handles on a link over the driver `make` writes in the cell it is kept in
    /// ([`LwipOwnedLink::made`]): the sink, the link's one owner, and the pump, a reference that
    /// counts nothing, each behind its trait's table. The driver carries its outbound slot,
    /// which made in a frame and moved into the cell would first be a value on the stack that
    /// opens the link.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn opened(
        &self,
        make: impl FnOnce(&mut MaybeUninit<LwipUdpDriver>) -> &mut LwipUdpDriver,
    ) -> Result<OwnedOpenLink<OneTask>, LinkOpenError>
    where
        L: 'static,
    {
        let whole = LwipOwnedLink::made(self.link.clone(), make).ok_or(LinkOpenError::Exhausted)?;
        // A cell made just now has no handle but this one, so it is its owner's alone.
        owned_behind_tables(whole).map_err(|_| LinkOpenError::Exhausted)
    }
}

/// Links for a host test: `LwipLinks::new` on the default profile, and with
/// `static-link-storage` over a leaked pool of sockets (a test is host code and may
/// allocate; a firmware declares a `static` pool instead).
#[cfg(all(test, feature = "alloc", not(feature = "session-slot")))]
pub(crate) fn test_links(link: Rc<LwipLink>) -> LwipLinks {
    #[cfg(not(feature = "static-link-storage"))]
    {
        LwipLinks::new(link)
    }
    #[cfg(feature = "static-link-storage")]
    {
        LwipLinks::new(link, wz_link_lwip::test_bind::session_sockets())
    }
}

// The open set: every link the driver and the lwIP link in one cell of the heap, the session's
// sink its one owner, read and sent through behind the tables; the closed set of the same links
// is `crate::owned_links::OwnedLwipLinks`. Under `session-slot` a link is opened by
// `bind_driver` and the slot that takes the driver.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl<L: Deref<Target = LwipLink> + Clone + 'static> SessionLinks for LwipLinks<L> {
    type Pump = LwipPump;

    type Dial = wz_runtime_coop::session_drive::Dialled<Self::Pump>;

    // Its groups are the multicast drive's, over a transport of its own, and not these links'.
    type Group = wz_runtime_coop::group_transport::NoGroup;

    // Its port is the session host's acceptor, not a listener of these links.
    type Listener = wz_runtime_coop::session_drive::NoListener<Self::Pump>;

    // The port's lwIP has no IPv6 (`Self::bind_driver` refuses that family).
    const IPV6: bool = false;

    wz_runtime_coop::with_heap_link_seams! {
        // Its links name no handle a thread outside them could wait on.
        type Waits = wz_runtime_coop::session_drive::NoWaits;

        fn waits(&self) -> wz_runtime_coop::session_drive::NoWaits {
            wz_runtime_coop::session_drive::NoWaits
        }
    }

    fn open_acceptor(&self, port: u16) -> Result<OpenedLink<Self::Pump>, LinkOpenError> {
        // The peer is whoever opens a session first; the driver is bound by its
        // InitSyn.
        let socket = share_socket(self.bind_socket(port)?);
        self.opened(|place| LwipUdpDriver::accepting_in(place, socket))
    }

    fn open_initiator(&self, to: Locator) -> Result<OpenedLink<Self::Pump>, LinkOpenError> {
        // lwIP's links here are UDP sockets: a stream would be its raw TCP API, which no link
        // of this crate is written over.
        let Some(ip) = to.as_ip() else {
            return Err(LinkOpenError::Unsupported);
        };
        if ip.proto != LinkProto::Udp {
            return Err(LinkOpenError::Unsupported);
        }
        // Port 0 asks lwIP for a free one, one per initiator session.
        let (socket, addr, port) = self.bind_dialled(0, ip.at)?;
        self.opened(|place| LwipUdpDriver::new_in(place, socket, addr, port))
    }
}

#[cfg(all(test, feature = "alloc", not(feature = "session-slot")))]
mod tests {
    use super::*;

    /// A port that is taken is refused as exhaustion, which is what makes a dial
    /// retry and a listener try again, not a panic: the stack's own refusal is
    /// the stack's to report. It is free again once the end holding it is gone.
    #[test]
    fn a_port_already_bound_is_refused_as_exhaustion_and_free_again_once_released() {
        let (_serial, link) = wz_link_lwip::lwip_test_link();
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
        let (_serial, link) = wz_link_lwip::lwip_test_link();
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
        std::assert!(matches!(
            links.bind_driver(7553, v6),
            Err(LinkOpenError::Unsupported)
        ));
        std::assert!(
            links.open_acceptor(7553).is_ok(),
            "the refused dial bound nothing on the port"
        );
    }

    // A handshake needs the unicast open and accept emitters and the Init / Open
    // body codecs, which this crate compiles in only with the node's write
    // surface (`adminspace-write` forwards all four). Without them the initiator
    // opens its link and then says nothing, so this witness exists only where a
    // session can.
    #[cfg(feature = "adminspace-write")]
    mod handshake {
        use super::*;
        use alloc::vec;

        use wz_runtime_coop::session_drive::{SessionDriveConfig, SessionRole};
        use wz_runtime_coop::session_runtime::SessionEntropy;
        use wz_runtime_coop::{ClockSource, CoopLocalSet, CoopRuntime, CoopTime};
        use wz_session_core::link::LinkEndsText;
        use wz_session_core::session_init_params::SessionInitParams;
        use wz_session_core::session_timeouts::SessionTimeouts;

        use wz_runtime_coop::owned_session::HeldKey;

        use crate::session_drive::{session_actions, spawn_session};

        #[derive(Clone, Default)]
        struct FrozenClock;
        impl ClockSource for FrozenClock {
            fn now_us(&self) -> u64 {
                0
            }
        }

        /// A deterministic stand-in for a board's TRNG.
        struct Counting(u8);
        impl wz_session_core::entropy::EntropySource for Counting {
            fn try_fill_bytes(
                &mut self,
                buf: &mut [u8],
            ) -> Result<(), wz_session_core::entropy::EntropyUnavailable> {
                for b in buf {
                    self.0 = self.0.wrapping_add(1);
                    *b = self.0;
                }
                Ok(())
            }
        }

        /// What `f` reads of the session `key` names, read through `runtime` while the session's
        /// task keeps its actions.
        fn read<T, R>(
            runtime: &CoopRuntime<FrozenClock>,
            key: wz_runtime_coop::held_gates::SessionKey<T>,
            f: impl FnOnce(&T) -> R,
        ) -> R {
            runtime
                .held(key)
                .with(f)
                .expect("the session's task keeps its actions")
        }

        fn params(zid: u8) -> SessionInitParams {
            SessionInitParams {
                whatami: wz_session_core::WhatAmI::Peer,
                zid: [zid; 4].into(),
                seq_num_res: wz_session_core::policy::SnResolution::Bits32,
                req_id_res: 2,
                batch_size: 1024,
                lease_ms: 10_000,
                keep_alive: wz_session_core::session_init_params::KeepAliveConf::PICO,
                initial_sn: 0,
                cookie: vec![],
                tx_queue: wz_session_core::session_init_params::TxQueueConf::of_snapshot(
                    &wz_session_core::policy::SessionPolicy::defaults(),
                    &wz_session_core::limits::SessionLimits::BUILD,
                ),
                link_rx: wz_session_core::session_init_params::LinkRxConf::default(),
                policy: wz_session_core::policy::SessionPolicy::defaults(),
                limits: wz_session_core::limits::SessionLimits::BUILD,
                cookie_signing_key: wz_session_core::signing_key::SigningKey::new(vec![7u8; 32])
                    .expect("key")
                    .into(),
                region: None,
                key_gate: wz_session_core::session_init_params::OutboundKeyGate::Canon,
            }
        }

        /// The links lwIP opens carry a real handshake: an acceptor bound on a port
        /// and an initiator towards it, on the loopback, both established, with the
        /// link's ends named from each side as upstream renders them. This is the
        /// witness that lwIP satisfies the seam the shell is written against; what
        /// the shell does with a link is witnessed once, on a network that is no
        /// stack's.
        #[test]
        fn lwip_links_carry_a_handshake_between_an_acceptor_and_an_initiator() {
            let (_serial, link) = wz_link_lwip::lwip_test_link();
            let links = test_links(Rc::new(link));
            let runtime = CoopRuntime::try_new(FrozenClock).expect("the heap has room");
            let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
            let config = |role| SessionDriveConfig {
                timeouts: SessionTimeouts::from_build(),
                role,
                max_iters: None,
            };

            // Each session owns its link: the actions send through the gate beside them, the
            // task holds the link and lets it go as it ends.
            let (acceptor_actions, acceptor_link) = session_actions(
                links.open_acceptor(7541).expect("bind acceptor"),
                params(0xa1),
                CoopTime::new(&runtime),
            )
            .expect("the heap has room");
            let _acceptor = spawn_session(
                &local,
                acceptor_link,
                SessionEntropy::try_new(Counting(1)).expect("the heap has room"),
                CoopTime::new(&runtime),
                config(SessionRole::Acceptor),
                |_| {},
            );

            let (initiator_actions, initiator_link) = session_actions(
                links
                    .open_initiator(Locator::udp(SocketAddr::from(([127, 0, 0, 1], 7541))))
                    .expect("open initiator"),
                params(0xb1),
                CoopTime::new(&runtime),
            )
            .expect("the heap has room");
            let _initiator = spawn_session(
                &local,
                initiator_link,
                SessionEntropy::try_new(Counting(0)).expect("the heap has room"),
                CoopTime::new(&runtime),
                config(SessionRole::Initiator),
                |_| {},
            );

            let established = |key: HeldKey<FrozenClock, dyn BoxedLinkDriver, Shared>| {
                read(&runtime, key, |actions| actions.is_established())
            };
            for _ in 0..64 {
                local.run_until_idle();
                if established(initiator_actions) && established(acceptor_actions) {
                    break;
                }
            }
            std::assert!(
                established(initiator_actions),
                "the handshake completed\ninitiator: {:?}\nacceptor: {:?}",
                read(&runtime, initiator_actions, |actions| actions
                    .trace_snapshot()),
                read(&runtime, acceptor_actions, |actions| actions
                    .trace_snapshot())
            );
            std::assert!(established(acceptor_actions), "on both ends");

            // R2841 — the link's ends, as upstream renders them, read through each session's
            // gate while its task holds the link. The dialled side's dst is the endpoint it was
            // given; its src is the routed address and the port lwIP chose, never zero.
            let dialled = read(&runtime, initiator_actions, |actions| {
                actions
                    .link
                    .tx
                    .hold()
                    .expect("the initiator's task holds its link")
                    .link_endpoints()
            })
            .expect("a dialled link has ends");
            std::assert_eq!(dialled.dst, "udp/127.0.0.1:7541");
            std::assert!(
                dialled.src.starts_with("udp/127.0.0.1:") && !dialled.src.ends_with(":0"),
                "src {:?}",
                dialled.src
            );
            // ... and the accepting side names the same link from its end.
            let accepted = read(&runtime, acceptor_actions, |actions| {
                actions
                    .link
                    .tx
                    .hold()
                    .expect("the acceptor's task holds its link")
                    .link_endpoints()
            })
            .expect("learnt from the first datagram");
            std::assert_eq!(accepted.src, "udp/127.0.0.1:7541");
            std::assert_eq!(accepted.dst, dialled.src);
        }
    }
}
