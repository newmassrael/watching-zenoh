// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! How long a group is silent where its session paces its keep-alives after its last send, in both
//! arms of the engine: every member is stepped by the test's turns.

use std::sync::Arc;

use wz_capi_port::SessionDrive;
#[cfg(feature = "push")]
use wz_capi_port::WireKey;
#[cfg(feature = "push")]
use wz_session_core::locality::Locality;
use wz_session_core::multicast_params::GroupJoinRule;
use wz_session_core::policy::{KeepAlivePace, SessionPolicy};
#[cfg(feature = "push")]
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::session_init_params::KeepAliveConf;
use wz_session_core::wire_const::T_MID_KEEP_ALIVE;

use super::group_stack::{member_config, Network, Turns, GROUP, TURN_MS};
use super::sim::each_seed;

/// A group whose session paces its keep-alives after its last send (`keep-alive-pace`) is silent
/// for no more than a keep-alive interval and the turn that finds it past, wherever in the interval
/// it spoke last, a put and a JOIN asked for alike, in the interval its first JOIN begins as in each
/// a KeepAlive begins: under the tick a send just after a tick began leaves it silent for nearly
/// two, which is the whole lease of a group that divides it by two, and a member just joined, which
/// has said its JOIN and its declarations, is such a one. The CONTROL is a KeepAlive after each
/// send. Turned red by a group that ends its tick by the mark alone (`drive::end_group_tick`), or
/// whose next due is the tick's and not the send's (`TickEnd::next_ms`). Run under each seed of
/// `SEEDS`, every member stepped by the test's turns.
#[test]
fn a_group_paced_after_its_last_send_is_silent_for_an_interval_at_most() {
    const LEASE_MS: u64 = 300;
    each_seed(|seed| {
        let turns = Turns::new(seed);
        let mut policy = SessionPolicy::defaults();
        policy
            .select_keep_alive_pace(KeepAlivePace::AfterLastSend)
            .expect("a build of keep-alive-after-send holds after-last-send");
        // Only a pico group keeps itself alive between its JOINs with nothing stated.
        if policy.select_group_join_rule(GroupJoinRule::Pico).is_err() {
            return;
        }
        let network = Arc::new(Network::default());
        let mut config = member_config(1, GROUP);
        config.groups[0].profile.lease_ms = LEASE_MS;
        config.groups[0].profile.join_interval_ms = 600_000;
        let per_lease = config.limits.pico_keepalives_per_lease() as u32;
        let interval_ms = KeepAliveConf::new(per_lease).interval_ms(LEASE_MS);
        let member = turns
            .open_under(&network, 1, config, policy)
            .expect("the member joins");
        assert_eq!(network.beacons_of(1), 1, "CONTROL: the open sent its JOIN");

        let sent = || network.datagrams.lock().unwrap().len();
        let keep_alives = || {
            network
                .datagrams
                .lock()
                .unwrap()
                .iter()
                .filter(|(_, datagram)| datagram.as_slice() == [T_MID_KEEP_ALIVE])
                .count()
        };
        let mut heard = sent();
        let mut last_us = turns.now_us();
        // Each turn's sends are made at the clock's reading before it.
        let mut turn = |at_ms: u64| {
            let now_us = turns.now_us();
            turns.turn();
            let silent_us = now_us - last_us;
            assert!(
                silent_us <= (interval_ms + TURN_MS) * 1_000,
                "seed {seed:#x}: silent for {silent_us} us about a send {at_ms} ms in"
            );
            if sent() > heard {
                heard = sent();
                last_us = now_us;
            }
        };
        // The first is in the interval the JOIN of the open began, each other in one a KeepAlive did.
        for at_ms in (0..interval_ms).step_by(TURN_MS as usize) {
            for put in [cfg!(feature = "push"), false] {
                for _ in 0..at_ms / TURN_MS {
                    turn(at_ms);
                }
                if put {
                    #[cfg(feature = "push")]
                    member
                        .publish_on_wire_all(
                            "group/kept",
                            &WireKey::literal(),
                            b"x",
                            &PublishOptions::put().with_locality(Locality::Remote),
                        )
                        .expect("a put the group carries");
                } else {
                    assert_eq!(member.send_join_on_groups(), Ok(1), "the group is asked");
                }
                let kept = keep_alives();
                while keep_alives() == kept {
                    turn(at_ms);
                }
            }
        }
        SessionDrive::close(&*member);
    });
}
