// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the session's links counted (`Session::transport_stats`, `Session::stats_registry`) read
//! beside a router: the router's faces take a face's send place with nothing of the session held,
//! and may take the session's lock under it, so a reading waits for a place with that lock let go
//! of (`Session::each_standing`).

use super::super::sim::{HandedSession, Sim};
use super::{client, handed_hub, hearing, hub_config, hub_host, put_until_heard, KEY};
use crate::{CoopConfig, SessionStats};

/// The hub, a routing session that counts what its links carry, with its clients B and C, of which
/// C heard one put of B's: the hub's links have counted, and the world rests.
fn counted_hub(sim: &Sim) -> [HandedSession; 3] {
    let config = hub_config().with(|config| CoopConfig {
        stats: Some(SessionStats {
            registry: cfg!(feature = "admin-space"),
            ..SessionStats::default()
        }),
        ..config
    });
    let (hub, hub_at) = handed_hub(sim, sim.open_ip_on(hub_host(), config));
    let b = client(sim, 3, 0xb2, &hub_at);
    let c = client(sim, 4, 0xc3, &hub_at);
    let at_c = hearing(&c, KEY);
    sim.turns_until("the hub to hold B and C", || hub.faces_up() == 2);
    assert_eq!(hub.route_faces(), 2, "the router holds both faces");
    put_until_heard(sim, &b, KEY, &at_c, b"counted");
    sim.turns_to_rest();
    [hub, b, c]
}

/// What the checker searches (`wz_host_sync::model`): a reading of the counts beside a thread that
/// takes the session's lock under the send place of a face, the order a router's leg takes the two
/// in.
mod searches {
    use super::super::super::sim::{drawn_schedules, every_schedule, Sim};
    use super::super::IpEngine;
    use super::counted_hub;
    use wz_host_sync::spawn_fn;

    /// What `read` of `hub` answers on this thread while another takes the hub's lock under the
    /// place of its face to `c_zid`; the world is held still, so no wait of the reading steps a
    /// session.
    fn beside_a_leg<T>(
        sim: &Sim,
        hub: &super::HandedSession,
        c_zid: &[u8],
        read: impl FnOnce(&IpEngine) -> T,
    ) -> T {
        let sending = hub.holder().clone();
        let to_c = c_zid.to_vec();
        sim.held_still(|| {
            let leg = spawn_fn(move || {
                let held = sending.with_place_of_peer(&to_c, || sending.under_the_lock(|| ()));
                assert!(held, "CONTROL: the hub has a face to C");
            })
            .expect("the run starts a thread");
            let read = read(hub);
            leg.join();
            read
        })
    }

    /// In every schedule of one preemption and the drawn sample the sum of the links' counts ends
    /// and is the sum read with no other thread, the leg's hold of C's place among the schedules.
    /// The CONTROL is that sum, which counts what the hub sent C. Turned red by a reading that
    /// passes over a link it finds held, or that waits for a face's place under the session's lock
    /// (`Session::each_standing`), as the last test here plants it.
    #[test]
    fn the_sum_of_the_counts_is_whole_beside_a_leg_that_takes_the_lock_under_a_place() {
        every_schedule(|sim| {
            let [hub, _b, c] = counted_hub(sim);
            let c_zid = wz_capi_port::SessionApi::zid(&*c);
            let free = hub.transport_stats();
            assert!(free.tx.n_msgs_total() > 0, "CONTROL: {free:?}");
            let read = beside_a_leg(sim, &hub, &c_zid, IpEngine::transport_stats);
            assert_eq!(read, free);
        });
    }

    /// The registry's first reading, before which nothing copied what C's link counted, ends and
    /// holds those counts in the same schedules: it is the one read after it. Turned red as the
    /// sum is.
    #[cfg(feature = "admin-space")]
    #[test]
    fn the_registry_is_whole_beside_a_leg_that_takes_the_lock_under_a_place() {
        every_schedule(|sim| {
            let [hub, _b, c] = counted_hub(sim);
            let c_zid = wz_capi_port::SessionApi::zid(&*c);
            let read = beside_a_leg(sim, &hub, &c_zid, IpEngine::stats_registry);
            assert!(read.is_some(), "CONTROL: the registry is kept");
            assert_eq!(read, hub.stats_registry());
        });
    }

    /// The same two threads with the reading's wait for the place made under the hub's lock, its
    /// marks set aside so that no rank check ends the run first, are found to deadlock: the
    /// searches above reach the schedules a cycle shows in.
    #[test]
    #[should_panic(expected = "deadlock: every thread of the run sleeps")]
    fn a_place_waited_for_under_the_lock_is_found() {
        drawn_schedules(|sim| {
            let [hub, _b, c] = counted_hub(sim);
            let c_zid = wz_capi_port::SessionApi::zid(&*c);
            beside_a_leg(sim, &hub, &c_zid, |hub| {
                hub.under_the_lock(|| {
                    wz_runtime_coop::sync::RankHeld::on_another_thread(|| {
                        hub.with_place_of_peer(&c_zid, || ())
                    })
                })
            });
        });
    }
}
