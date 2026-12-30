// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A put to a group and to links beside it, any of them full: it waits for one peer that takes
//! nothing once and no longer for several, whichever of them it asks first and whether the links
//! end with its wait or stand. The group's socket refuses what it has no room for, as a host's does.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use wz_capi_port::{FanoutError, SessionDrive};
use wz_runtime_coop::ClockSource;
use wz_session_core::qos::CongestionControl;
use wz_session_core::WhatAmI;

use super::{answer_with, filling_member_of, CLOSE_WAIT, DROP_WAIT};
use crate::tests::sim::{each_seed, Sim, StandIn, SESSION_HOST};
use crate::tests::world_group::{MemberEngine, GROUP_AT};
use crate::EngineHold;

/// What a put may take past its wait: a look at a link.
const LOOK_US: u64 = 2_000;

/// More puts than a link keeps of its own before one waits.
const MOST: usize = 4_096;

/// The member, and a peer on each of its links with the end of its stream the session writes to.
struct Scene {
    sim: Sim,
    member: EngineHold<MemberEngine>,
    peers: Vec<(StandIn, SocketAddr)>,
}

impl Scene {
    /// A member beside `links` peers that dialled it, whose links stand past a put's wait where
    /// `keeps` says so and end with it otherwise.
    fn new(seed: u64, links: u8, keeps: bool) -> Self {
        let sim = Sim::new(seed);
        let to = SocketAddr::new(SESSION_HOST, 7447);
        let member = filling_member_of(
            &sim,
            |config| {
                config.tx_queue.expiry_keeps_session = keeps;
                config.lease_ms = 60_000;
                config.max_faces = usize::from(links.max(1));
                config.set_listen(vec![format!("tcp/{to}")]);
            },
            |_| {},
        );
        let peers = (0..links)
            .map(|at| {
                let host = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3 + at));
                let peer = sim.tcp_stand_in_dialling(host, to, 0xc1 + at, WhatAmI::Client);
                sim.reads_until(&member, "the peer's link", || {
                    peer.established() && member.faces_up() == usize::from(at) + 1
                });
                let at = sim.dialled_from(host, to).expect("the peer dialled");
                (peer, at)
            })
            .collect();
        Self { sim, member, peers }
    }

    /// No link takes a byte more.
    fn fill_links(&self) {
        self.peers
            .iter()
            .for_each(|(_, at)| self.sim.withhold_room(*at));
    }

    /// How many puts the full links keep of their own.
    fn kept(seed: u64, links: u8) -> usize {
        let scene = Self::new(seed, links, true);
        scene.fill_links();
        (0..MOST)
            .find(|_| scene.put(CongestionControl::Block).1 != 0)
            .expect("CONTROL: a full link has a put wait")
    }

    fn put(&self, congestion: CongestionControl) -> (Result<usize, FanoutError>, u64) {
        answer_with(&self.sim, &self.member, congestion)
    }
}

/// A blocking put waits `wait_before_close` in all for peers that take nothing: for the group, for a
/// link, and for the group beside one link or three of them, whether the links end with the wait or
/// stand past it. Turned red by a wait for a link that begins as the group's ends, or by one made
/// for the group again once the links ended.
#[test]
fn a_blocking_put_waits_for_a_full_group_and_full_links_together() {
    each_seed(|seed| {
        for (group_full, links) in [(true, 0), (false, 1), (true, 1), (true, 3)] {
            let kept = if links == 0 {
                0
            } else {
                Scene::kept(seed, links)
            };
            for keeps in [true, false] {
                let case = format!("seed {seed:#x}, group {group_full}, {links} links, {keeps}");
                let scene = Scene::new(seed, links, keeps);
                scene.fill_links();
                for _ in 0..kept {
                    assert_eq!(scene.put(CongestionControl::Block), (Ok(0), 0), "{case}");
                }
                if group_full {
                    scene.sim.fill_group_refusing(GROUP_AT, u64::MAX);
                }
                let (sent, took) = scene.put(CongestionControl::Block);
                assert!(sent.is_err(), "CONTROL: {case}: no room, {sent:?}");
                assert!(
                    (CLOSE_WAIT..=CLOSE_WAIT + LOOK_US).contains(&took),
                    "{case}: held {took} us, {sent:?}"
                );
                SessionDrive::close(&*scene.member);
            }
        }
    });
}

/// [`a_blocking_put_waits_for_a_full_group_and_full_links_together`] of a put that may be dropped,
/// which waits `wait_before_drop` in all. Turned red by a wait for a link that begins as the group's
/// ends.
#[test]
fn a_droppable_put_waits_for_a_full_group_and_full_links_together() {
    each_seed(|seed| {
        for (group_full, links) in [(true, 0), (false, 1), (true, 1), (true, 3)] {
            let case = format!("seed {seed:#x}, group {group_full}, {links} links");
            let kept = if links == 0 {
                0
            } else {
                Scene::kept(seed, links)
            };
            let scene = Scene::new(seed, links, true);
            scene.fill_links();
            for _ in 0..kept {
                assert_eq!(scene.put(CongestionControl::Block), (Ok(0), 0), "{case}");
            }
            if group_full {
                scene.sim.fill_group_refusing(GROUP_AT, u64::MAX);
            }
            let (sent, took) = scene.put(CongestionControl::Drop);
            assert!(
                (DROP_WAIT..=DROP_WAIT + LOOK_US).contains(&took),
                "{case}: held {took} us, {sent:?}"
            );
            SessionDrive::close(&*scene.member);
        }
    });
}
