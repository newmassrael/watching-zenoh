// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the session's links counted (`Session::transport_stats`, `Session::stats_registry`) read
//! beside a router: the router's faces take a face's send place with nothing of the session held,
//! and may take the session's lock under it, so a reading waits for a place with that lock let go
//! of (`Session::each_standing`).

use super::super::sim::{each_seed, HandedSession, IpEngine, Sim};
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

/// What `read` answers while another thread holds the send place of the face `hub` holds to
/// `zid`, and whether it waited for that thread to let go of it.
fn read_beside_a_held_place<T: Send>(
    hub: &IpEngine,
    zid: &[u8],
    read: impl FnOnce() -> T + Send,
) -> (bool, T) {
    use std::sync::mpsc::channel;
    use std::time::Duration;

    const BOUND: Duration = Duration::from_secs(5);
    std::thread::scope(|threads| {
        let (held, place_held) = channel();
        let (release, released) = channel::<()>();
        let holder = threads.spawn(move || {
            hub.with_place_of_peer(zid, move || {
                let _ = held.send(());
                let _ = released.recv();
            })
        });
        place_held
            .recv_timeout(BOUND)
            .expect("CONTROL: the hub's face to the peer is found and its place held");
        let (answered, answer) = channel();
        let reader = threads.spawn(move || {
            let _ = answered.send(read());
        });
        std::thread::sleep(Duration::from_millis(100));
        let early = answer.try_recv().ok();
        let _ = release.send(());
        assert!(
            holder.join().expect("the holder ends"),
            "a face to the peer"
        );
        let waited = early.is_none();
        let read = early.or_else(|| answer.recv_timeout(BOUND).ok());
        reader.join().expect("the reader ends");
        (
            waited,
            read.expect("the reading ends once the place is let go of"),
        )
    })
}

/// What the session's links counted is read whole while another thread, as the router's faces do,
/// holds the send place of one of them: the sum waits for that place and is the sum read with no
/// place held, and so is the registry the admin space's metrics are written from. The CONTROL is
/// that sum, which counts what the hub sent C. Turned red by a reading that passes over a link it
/// finds held (`Session::each_standing`).
#[test]
fn a_reading_of_the_links_counts_waits_for_a_face_another_thread_sends_on() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let [hub, _b, c] = counted_hub(&sim);
        let c_zid = wz_capi_port::SessionApi::zid(&*c);
        let hub: &IpEngine = &hub;

        let free = hub.transport_stats();
        assert!(free.tx.n_msgs_total() > 0, "CONTROL: {free:?}");
        assert_eq!(
            read_beside_a_held_place(hub, &c_zid, || hub.transport_stats()),
            (true, free)
        );
        #[cfg(feature = "admin-space")]
        {
            // The held reading is the registry's first: nothing copied C's counts before it.
            let (waited, held) = read_beside_a_held_place(hub, &c_zid, || hub.stats_registry());
            assert!(waited, "the registry waits for the face to C");
            assert_eq!(held, hub.stats_registry());
        }
    });
}

/// What the checker searches (`wz_host_sync::model`): a reading of the counts beside a thread that
/// takes the session's lock under the send place of a face, the order a router's leg takes the two
/// in.
#[cfg(all(feature = "threads", feature = "model", debug_assertions))]
mod searches {
    use super::super::super::sim::{drawn_schedules, every_schedule, Sim};
    use super::{counted_hub, IpEngine};
    use wz_host_sync::spawn_fn;

    /// `read` of the hub, handed C's zid, on this thread while another takes the hub's lock under
    /// the place of its face to C; the world is held still, so no wait of the reading steps a
    /// session.
    fn read_beside_a_leg(sim: &Sim, read: fn(&IpEngine, &[u8])) {
        let [hub, _b, c] = counted_hub(sim);
        let c_zid = wz_capi_port::SessionApi::zid(&*c);
        let sending = hub.holder().clone();
        sim.held_still(|| {
            let leg = spawn_fn(move || {
                let held = sending.with_place_of_peer(&c_zid[..], || sending.under_the_lock(|| ()));
                assert!(held, "CONTROL: the hub has a face to C");
            })
            .expect("the run starts a thread");
            read(&hub, &c_zid[..]);
            leg.join();
        });
    }

    /// The reading ends, with the counts read with no other thread, in every schedule of one
    /// preemption and the drawn sample: no schedule has the reading and the leg wait on each other.
    /// Turned red by a reading that waits for a face's place under the session's lock
    /// (`Session::each_standing`), as the test below plants it.
    #[test]
    fn a_reading_of_the_counts_ends_beside_a_leg_that_takes_the_lock_under_a_place() {
        every_schedule(|sim| {
            read_beside_a_leg(sim, |hub, _| {
                let read = hub.transport_stats();
                assert!(read.tx.n_msgs_total() > 0, "CONTROL: {read:?}");
                #[cfg(feature = "admin-space")]
                assert!(hub.stats_registry().is_some(), "CONTROL: the registry");
            });
        });
    }

    /// The same two threads with the reading's wait for the place made under the hub's lock, its
    /// marks set aside so that no rank check ends the run first, are found to deadlock: the search
    /// above reaches the schedules a cycle shows in.
    #[test]
    #[should_panic(expected = "deadlock: every thread of the run sleeps")]
    fn a_place_waited_for_under_the_lock_is_found() {
        drawn_schedules(|sim| {
            read_beside_a_leg(sim, |hub, c_zid| {
                hub.under_the_lock(|| {
                    wz_runtime_coop::sync::RankHeld::on_another_thread(|| {
                        let _ = hub.with_place_of_peer(c_zid, || ());
                    });
                });
            });
        });
    }
}
