// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Nodes that dial each other at once, under the session's `crossing-links` and with no link
//! admission. Under `keep-each`, as zenoh-pico's peers (`vendor/zenoh-pico/src/transport/peer.c`
//! @ `z_result_t _z_transport_peer_unicast_add(`), each link is a face of its own and none is
//! judged by the node it reached, so three nodes that each dial the other two hold six links and
//! no dial role stands by for a node; under `tie-by-zid` each pair keeps one. The sessions are the
//! engine against itself in the simulated world (`tests::sim`), under each seed of its list.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use wz_runtime_coop::ClockSource;
use wz_session_core::face::{FaceEventKind, FaceEventSink, FaceSnapshot};
use wz_session_core::policy::{CrossingLinks, SessionPolicy};

use super::config_zid;
use super::listen::{host, world_listener_under};
use super::sim::{each_seed, HandedSession, Sim};
use crate::CoopConfig;

/// How long the nodes are watched to keep their links, or to dial none, on the session's clock.
const KEPT_US: u64 = 1_000_000;

/// The lease of the links of a test that waits one out.
const LEASE_MS: u64 = 1_000;

/// The default policies with `crossing-links` at `crossing`.
fn crossing(crossing: CrossingLinks) -> SessionPolicy {
    let mut policy = SessionPolicy::defaults();
    policy
        .select_crossing_links(crossing)
        .expect("a build that selects policies holds every value of crossing-links");
    policy
}

/// The port the node on `10.0.0.{last}` listens on, fixed so that a node can come back to it.
fn port_of(last: u8) -> String {
    format!("tcp/{}", SocketAddr::new(host(last), 7447))
}

/// A peer of the world on `10.0.0.{last}` listening on [`port_of`] as the node `id`, under
/// `policy`, tuned by `tune`, handed to the world.
fn node(
    sim: &Sim,
    last: u8,
    id: u8,
    policy: SessionPolicy,
    tune: impl FnOnce(&mut CoopConfig),
) -> HandedSession {
    let (engine, _) = world_listener_under(
        sim,
        host(last),
        |config| {
            config.zid = config_zid(id);
            config.listen = vec![port_of(last)];
            tune(config);
        },
        |_| policy,
    );
    sim.hand(engine)
}

/// How many faces `session` has been told went down since this call; `None` in a build without
/// the connectivity plane, which tells no face.
fn counting_downs(session: &HandedSession) -> Option<Arc<Mutex<usize>>> {
    let downs = Arc::new(Mutex::new(0usize));
    let into = downs.clone();
    let watched = wz_capi_port::SessionApi::watch_faces(
        &**session,
        FaceEventSink::of_arc(Arc::new(move |kind: FaceEventKind, _: &FaceSnapshot| {
            if kind.of_face() && !kind.is_arrival() {
                *into.lock().unwrap() += 1;
            }
        })),
    );
    cfg!(feature = "connectivity").then(|| {
        watched.expect("an open session watches its faces");
        downs
    })
}

/// Turn the world with the clock moved 10 ms a turn until it moved [`KEPT_US`].
fn watch_a_while(sim: &Sim) {
    watch_for(sim, KEPT_US);
}

/// Turn the world with the clock moved 10 ms a turn until it moved `watched_us`.
fn watch_for(sim: &Sim, watched_us: u64) {
    sim.turns_to_rest();
    let since = sim.clock().now_us();
    sim.turns_with_time(10, "the clock to move on", || {
        sim.clock().now_us() - since >= watched_us
    });
}

/// Three nodes that each dial the other two at once, under `policy`: the third dials the first as
/// its dial role at its open and the second as a face beside it, and the first two dial the
/// others as faces beside their own. The faces each node holds once the world rested, and the
/// faces each was told went down meanwhile.
fn three_crossing(sim: &Sim, policy: SessionPolicy) -> ([usize; 3], Vec<usize>) {
    let a = node(sim, 3, 0x11, policy, |_| {});
    let b = node(sim, 4, 0x22, policy, |_| {});
    let c = node(sim, 5, 0x99, policy, |config| {
        config.endpoints = vec![port_of(3)];
    });
    let downs: Vec<_> = [&a, &b, &c]
        .into_iter()
        .filter_map(counting_downs)
        .collect();
    c.attach_face(&port_of(4))
        .expect("the third node dials the second");
    a.attach_face(&port_of(4))
        .expect("the first node dials the second");
    a.attach_face(&port_of(5))
        .expect("the first node dials the third");
    b.attach_face(&port_of(3))
        .expect("the second node dials the first");
    b.attach_face(&port_of(5))
        .expect("the second node dials the third");
    watch_a_while(sim);
    let faces = [a.faces_up(), b.faces_up(), c.faces_up()];
    let downs = downs.iter().map(|downs| *downs.lock().unwrap()).collect();
    (faces, downs)
}

/// Under `keep-each` three nodes that each dial the other two hold six links, four faces each,
/// and keep them: no face goes down, so no link was ended for its crossing one and none dialled
/// again for it. Turned red by `LinkSupervisor::read_node` judging a link by its node under
/// `keep-each` (`keeps_each_link` left out), which ends one link of each crossing pair.
#[test]
fn three_nodes_that_dial_each_other_hold_six_links_under_keep_each() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (faces, downs) = three_crossing(&sim, crossing(CrossingLinks::KeepEach));
        assert_eq!(
            faces,
            [4, 4, 4],
            "seed {seed:#x}: the faces each node holds"
        );
        assert_eq!(faces.iter().sum::<usize>() / 2, 6, "the links between them");
        assert!(
            downs.iter().all(|downs| *downs == 0),
            "seed {seed:#x}: no face went down: {downs:?}"
        );
    });
}

/// The CONTROL of [`three_nodes_that_dial_each_other_hold_six_links_under_keep_each`]: under
/// `tie-by-zid` the same three nodes keep one link of each crossing pair, two faces each.
#[test]
fn three_nodes_that_dial_each_other_hold_three_links_by_zid() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (faces, _) = three_crossing(&sim, crossing(CrossingLinks::TieByZid));
        assert_eq!(
            faces,
            [2, 2, 2],
            "seed {seed:#x}: the faces each node holds"
        );
    });
}

/// A node that keeps the second link to a node in place of the first ends the first on the thread
/// that reads its other links, so it waits there for nothing that link's peer does, which here
/// never ends its stream. The CONTROLs are the first link told down and the second kept. Turned red
/// by an end of one link among others that lingers for its peer's end (`LinkSession::end` in
/// `engine.rs`), which leaves every other link of the node unread for the linger.
#[test]
fn a_link_kept_in_place_of_another_ends_it_without_a_wait_on_its_peer() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let by_zid = crossing(CrossingLinks::TieByZid);
        let a = node(&sim, 3, 0x11, by_zid, |config| config.lease_ms = LEASE_MS);
        let b = node(&sim, 4, 0x99, by_zid, |config| config.lease_ms = LEASE_MS);
        b.attach_face(&port_of(3)).expect("the high node dials");
        sim.turns_until("the high node's link", || {
            a.faces_up() == 1 && b.faces_up() == 1
        });
        // The low node's link is the one the pair keeps, and comes up second, over a path of its
        // own: neither node reads the end of the first link from the other.
        sim.break_every_stream();
        let downs = counting_downs(&a);
        a.attach_face(&port_of(4)).expect("the low node dials");
        // A link whose peer sends nothing is found gone when it is next stepped, at its lease the
        // latest.
        watch_for(&sim, 2 * LEASE_MS * 1_000);
        if let Some(downs) = downs {
            assert_eq!(
                *downs.lock().unwrap(),
                1,
                "CONTROL, seed {seed:#x}: the first link was ended for the second"
            );
        }
        assert_eq!(
            (a.faces_up(), b.faces_up()),
            (1, 1),
            "CONTROL, seed {seed:#x}: one link of the crossing pair is kept"
        );
        assert_eq!(
            sim.waits_on_one_stream(),
            0,
            "seed {seed:#x}: no link was waited on alone"
        );
    });
}

/// Under `keep-each` a peer whose dial role crossed the node it dialled and lost it does not dial
/// that node again where its session redials nothing (`redial_ms` none): its dial role never
/// stood by, so no other face freeing the node dials it, and its own lost link rests. The CONTROL
/// is the same peer with a redial, which reaches the node when it is back, so the absence is no
/// world that cannot carry the dial. Turned red by a dial role that stands by for a node under
/// `keep-each` and dials it once another face frees it, or by a lost link of a peer that redials
/// nothing being dialled again.
#[test]
fn under_keep_each_a_peer_that_redials_nothing_dials_no_lost_node_again() {
    let policy = crossing(CrossingLinks::KeepEach);
    each_seed(|seed| {
        for redial_ms in [None, core::num::NonZeroU64::new(50)] {
            let sim = Sim::new(seed);
            let low = node(&sim, 3, 0x11, policy, |_| {});
            let high = node(&sim, 4, 0x99, policy, |config| {
                config.endpoints = vec![port_of(3)];
                config.redial_ms = redial_ms;
            });
            low.attach_face(&port_of(4)).expect("the low node dials");
            sim.turns_until("both links of the crossing pair", || {
                low.faces_up() == 2 && high.faces_up() == 2
            });

            drop(low);
            sim.turns_until("the high node to lose both faces", || high.faces_up() == 0);
            let back = node(&sim, 3, 0x11, policy, |_| {});
            watch_a_while(&sim);
            assert_eq!(
                back.faces_up(),
                usize::from(redial_ms.is_some()),
                "seed {seed:#x}, redial {redial_ms:?}: the faces of the node that came back"
            );
        }
    });
}
