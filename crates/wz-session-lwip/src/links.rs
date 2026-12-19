// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `LwipLinks`, the lwIP stack a node's session sockets are bound in, is
//! `wz_link_lwip::links`'s and re-exported here; what stays is what the pump of a heap session
//! reads a link through.

#[cfg(all(test, feature = "alloc", not(feature = "session-slot")))]
use alloc::rc::Rc;

#[cfg(all(test, feature = "alloc", not(feature = "session-slot")))]
use wz_link_lwip::LwipLink;
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use wz_runtime_coop::ip_link::OwnedLink;
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use wz_runtime_coop::link_cells::OneTask;
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use wz_runtime_coop::owned_session::OwnedLinkParts;
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use wz_runtime_coop::session_drive::SessionDatagramLink;
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use wz_runtime_coop::sync::Shared;
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use wz_session_core::link::BoxedLinkDriver;

pub use wz_link_lwip::links::{LwipLinks, StackHandle};

/// What the drive loop reads a session's link through, its sink the link's one owner: a reference
/// that counts nothing on the link, behind the table of the session's link
/// (`crate::session_drive::session_actions`).
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub type LwipPump = OwnedLink<dyn SessionDatagramLink, OneTask>;

/// What the task of a session over a link its sink owns on the clock `C` keeps of it: the pump
/// that reads it, the session's handle on its actions, and the hold that owns the link and the
/// actions, which lets them go after the pump (`wz_runtime_coop::owned_session::OwnedLinkParts`).
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub type LwipLinkParts<C> = OwnedLinkParts<C, dyn BoxedLinkDriver, Shared, LwipPump>;

/// The stack a host test binds in: `LwipLinks::new` on the default profile, and with
/// `static-link-storage` over a leaked pool of sockets (a test is host code and may allocate; a
/// firmware declares a `static` pool instead).
#[cfg(all(test, feature = "alloc", not(feature = "session-slot")))]
pub(crate) fn test_net(link: Rc<LwipLink>) -> LwipLinks {
    #[cfg(not(feature = "static-link-storage"))]
    {
        LwipLinks::new(link)
    }
    #[cfg(feature = "static-link-storage")]
    {
        LwipLinks::new(link, wz_link_lwip::test_bind::session_sockets())
    }
}

/// The links a host test opens over the loopback: the heap profile's links over lwIP
/// (`crate::datagram::lwip_ip_links`) bound in [`test_net`].
#[cfg(all(test, feature = "alloc", not(feature = "session-slot")))]
pub(crate) fn test_links(link: Rc<LwipLink>) -> crate::datagram::LwipIpLinks {
    crate::datagram::lwip_ip_links(test_net(link))
}

#[cfg(all(
    test,
    feature = "alloc",
    not(feature = "session-slot"),
    feature = "adminspace-write"
))]
mod tests {
    use super::*;
    use alloc::vec;
    use core::net::SocketAddr;

    use wz_runtime_coop::owned_session::HeldKey;
    use wz_runtime_coop::session_drive::{Locator, SessionDriveConfig, SessionLinks, SessionRole};
    use wz_runtime_coop::session_runtime::SessionEntropy;
    use wz_runtime_coop::{ClockSource, CoopLocalSet, CoopRuntime, CoopTime};
    use wz_session_core::link::LinkEndsText;
    use wz_session_core::session_init_params::SessionInitParams;
    use wz_session_core::session_timeouts::SessionTimeouts;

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
