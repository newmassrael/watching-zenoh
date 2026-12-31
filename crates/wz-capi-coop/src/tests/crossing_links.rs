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
use wz_session_core::policy::{CrossingLinks, LinkAdmission, SessionPolicy};

use super::config_zid;
use super::sim::{each_seed, host, world_listener_under, HandedSession, Sim};

/// How long the nodes are watched to keep their links, or to dial none, on the session's clock.
const KEPT_US: u64 = 1_000_000;

/// The lease of the links of a test that waits one out.
const LEASE_MS: u64 = 1_000;

/// The default policies with `crossing-links` at `crossing` and no link admission, whose books
/// refuse a crossing link before it comes up in a build that holds them.
fn crossing(crossing: CrossingLinks) -> SessionPolicy {
    let mut policy = SessionPolicy::defaults();
    policy
        .select_crossing_links(crossing)
        .expect("a build that selects policies holds every value of crossing-links");
    policy
        .select_link_admission(LinkAdmission::Off)
        .expect("a build that selects policies holds the admission off");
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
    tune: impl FnOnce(&mut crate::tests::Stated),
) -> HandedSession {
    let (engine, _) = world_listener_under(
        sim,
        host(last),
        |config| {
            config.asks.zid = config_zid(id);
            config.set_listen(vec![port_of(last)]);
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
        config.set_dial(vec![port_of(3)]);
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
/// by a tell of one link among others that lingers for its peer's end (`LinkSession::tell_end` in
/// `engine.rs`), which leaves every other link of the node unread for the linger, or by a link told
/// its end that outlives its lease.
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

/// A node that keeps another link to a node in place of one hands the program what the one still
/// holds, in the order it was sent, and holds the kept one alone once the peer read its end. The
/// CONTROL is the same under `keep-each`, which ends neither. Turned red by a link closed as the
/// other is judged the one to keep (`LinkSupervisor::read_node`), which throws away what its stack
/// held.
#[cfg(all(feature = "push", feature = "connectivity"))]
#[test]
fn what_a_link_holds_is_handed_though_another_is_kept_in_its_place() {
    use super::CatchAll;
    use wz_capi_port::{ListenerAsk, SessionDrive, SubscriberSink, WireKey};
    use wz_session_core::locality::Locality;
    use wz_session_core::sink::SampleRef;
    use wz_session_core::WhatAmI;

    const KEY: &str = "demo/crossed";
    /// More than several reads take, whose time the callbacks of a few fill.
    const HELD: usize = 200;
    const CALL_US: u64 = 10_000;
    static VALUES: [u8; HELD] = {
        let mut values = [0; HELD];
        let mut at = 0;
        while at < HELD {
            values[at] = at as u8;
            at += 1;
        }
        values
    };
    const PEER: u8 = 0x99;
    let at = |last: u8| SocketAddr::new(host(last), 7447);
    each_seed(|seed| {
        for (crosses, kept) in [(CrossingLinks::KeepEach, 2), (CrossingLinks::TieByZid, 1)] {
            let sim = Sim::new(seed);
            let (engine, _) = world_listener_under(
                &sim,
                host(3),
                |config| {
                    config.asks.zid = config_zid(0x11);
                    config.set_listen(vec![port_of(3)]);
                },
                |_| crossing(crosses),
            );
            let reached = sim.tcp_stand_in_announcing(at(4), PEER, WhatAmI::Peer, CatchAll::None);
            let old = sim.tcp_stand_in_dialling(host(4), at(3), PEER, WhatAmI::Peer);
            sim.reads_until(&engine, "the peer's link", || {
                engine.faces_up() == 1 && old.established()
            });
            let heard: Arc<Mutex<Vec<u8>>> = Arc::default();
            let (into, clock) = (Arc::clone(&heard), sim.clock());
            engine
                .declare_entity_on_wire(
                    KEY,
                    WireKey::literal(),
                    None,
                    ListenerAsk::subscriber(
                        Locality::Any,
                        SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                            clock.advance_us(CALL_US);
                            into.lock().unwrap().push(sample.payload[0]);
                        }),
                    ),
                )
                .expect("the session declares the subscriber");
            sim.rest(&engine);
            engine
                .attach_face(&port_of(4))
                .expect("the node dials its peer");
            for value in 0..HELD {
                old.push(KEY, &VALUES[value..=value]);
                old.turn_alone();
            }
            let mut unread = 0;
            for _ in 0..4 * HELD {
                if unread == 0 && reached.established() {
                    unread = HELD - heard.lock().unwrap().len();
                }
                let _ = SessionDrive::read(&*engine, false);
                super::sim::turn_beside();
            }
            let said =
                format!("{crosses:?}, {unread} unread as the other link stood (seed {seed:#x})");
            assert_ne!(unread, 0, "CONTROL: {said}");
            assert_eq!(*heard.lock().unwrap(), VALUES, "{said}");
            assert_eq!(engine.faces_up(), kept, "{said}");
            SessionDrive::close(&*engine);
        }
    });
}

/// A session closed while a link it told the end of still stands beside the one kept in its place
/// closes as soon as one that told none: the told link's peer ends nothing, its path broken, and the
/// close waits for neither that end nor the lease the read of the link is bounded by. The CONTROL is
/// the same close under `keep-each`, both links whole. Turned red by a close that leaves a told link
/// to its reader (`FaceLink::close` in `faces.rs` leaving the end alone).
#[test]
fn a_close_waits_for_no_link_told_its_end() {
    use super::CatchAll;
    use wz_capi_port::SessionDrive;
    use wz_session_core::WhatAmI;

    const PEER: u8 = 0x99;
    let at = |last: u8| SocketAddr::new(host(last), 7447);
    each_seed(|seed| {
        let closed = [CrossingLinks::KeepEach, CrossingLinks::TieByZid].map(|crosses| {
            let said = format!("{crosses:?} (seed {seed:#x})");
            let sim = Sim::new(seed);
            let (engine, _) = world_listener_under(
                &sim,
                host(3),
                |config| {
                    config.asks.zid = config_zid(0x11);
                    config.lease_ms = LEASE_MS;
                    config.set_listen(vec![port_of(3)]);
                },
                |_| crossing(crosses),
            );
            let reached = sim.tcp_stand_in_announcing(at(4), PEER, WhatAmI::Peer, CatchAll::None);
            let old = sim.tcp_stand_in_dialling(host(4), at(3), PEER, WhatAmI::Peer);
            sim.reads_until(&engine, "the peer's link", || {
                engine.faces_up() == 1 && old.established()
            });
            sim.break_every_stream();
            engine
                .attach_face(&port_of(4))
                .expect("the node dials its peer");
            sim.reads_until(&engine, "the other link", || reached.established());
            sim.rest(&engine);
            assert_eq!(engine.faces_up(), 2, "CONTROL: {said}: both stand");

            sim.spend_idle_waits();
            let from_us = sim.clock().now_us();
            SessionDrive::close(&*engine);
            assert_eq!(engine.links_held(), 0, "{said}: a link outlived the close");
            (sim.clock().now_us() - from_us, sim.waits_on_one_stream())
        });
        assert_eq!(
            closed[1], closed[0],
            "seed {seed:#x}: the time and the waits of the close beside a told link"
        );
        assert!(
            closed[1].0 < LEASE_MS * 1_000,
            "seed {seed:#x}: {closed:?}, a lease waited out"
        );
    });
}

/// A get made while a link told its end still stands beside the one kept in its place is asked over
/// the kept one alone: the told link's peer, its path broken, never reads that it ends, and the get
/// ends with the kept link's answer and nothing said of a link lost. The CONTROL is the same get
/// under `keep-each` with both links whole, which neither ends. Turned red by a told link that
/// counts among the faces a get is sent to (`FaceRec::up`), whose closed gate cuts the get.
#[test]
fn a_get_asks_no_link_told_its_end() {
    use super::get::{ask, errors_after, remote_get};
    use super::{CatchAll, Command};
    use wz_capi_port::SessionDrive;
    use wz_session_core::WhatAmI;

    const PEER: u8 = 0x99;
    let at = |last: u8| SocketAddr::new(host(last), 7447);
    each_seed(|seed| {
        for (crosses, asked) in [(CrossingLinks::KeepEach, 2), (CrossingLinks::TieByZid, 1)] {
            let said = format!("{crosses:?} (seed {seed:#x})");
            let sim = Sim::new(seed);
            let (engine, _) = world_listener_under(
                &sim,
                host(3),
                |config| {
                    config.asks.zid = config_zid(0x11);
                    config.set_listen(vec![port_of(3)]);
                },
                |_| crossing(crosses),
            );
            let reached = sim.tcp_stand_in_announcing(at(4), PEER, WhatAmI::Peer, CatchAll::None);
            let old = sim.tcp_stand_in_dialling(host(4), at(3), PEER, WhatAmI::Peer);
            sim.reads_until(&engine, "the peer's link", || {
                engine.faces_up() == 1 && old.established()
            });
            if asked == 1 {
                sim.break_every_stream();
            } else {
                old.send(Command::Answer("demo/crossed/**", b"old"));
            }
            engine
                .attach_face(&port_of(4))
                .expect("the node dials its peer");
            sim.reads_until(&engine, "the other link", || reached.established());
            reached.send(Command::Answer("demo/crossed/**", b"kept"));
            sim.rest(&engine);
            assert_eq!(engine.faces_up(), 2, "CONTROL: {said}: both stand");

            let (issued, leg) = ask(&engine, "demo/crossed/a", &remote_get(), None);
            sim.reads_until(&engine, "the get to end", || leg.lock().unwrap().ended);
            assert_eq!(
                errors_after(&leg.lock().unwrap().replies),
                (1, vec![]),
                "{said}: the key's one latest answer, and what was told of a link"
            );
            assert_eq!(issued, Ok(asked), "{said}: the links asked");
            SessionDrive::close(&*engine);
        }
    });
}

/// A peer whose dial role's link was kept in place of the one the node dialled dials the node again
/// as that link is lost, though the other, told its end over a path that broke, is read for a
/// lease yet: the told link carries nothing more and holds no node. The CONTROLs are both links
/// standing before the loss and the first dial, taken once. Turned red by a told link counted among
/// those that hold the node (`LinkSupervisor::link_to_node`), by which the dial role stands by
/// until the lease ran out.
// The books of a build that holds the admission refuse a dial role's link beside one that is up, so
// it comes up second in none (`a_dial_role_yields_to_no_link_told_its_end`).
#[cfg(all(feature = "push", not(feature = "link-admission")))]
#[test]
fn a_dial_role_stands_by_for_no_link_told_its_end() {
    /// Past every wait of the test, so no end of the told link frees the node.
    const LONG_LEASE_MS: u64 = 60_000;
    /// Past what the close of the node's first session and its return take of the clock.
    const REDIAL_MS: u64 = 2_000;
    let by_zid = crossing(CrossingLinks::TieByZid);
    let to = SocketAddr::new(host(4), 7447);
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let first = node(&sim, 4, 0x99, by_zid, |_| {});
        let low = node(&sim, 3, 0x11, by_zid, |config| {
            config.set_dial(vec![port_of(4)]);
            config.redial_ms = core::num::NonZeroU64::new(REDIAL_MS);
            config.lease_ms = LONG_LEASE_MS;
        });
        sim.turns_until("the low node's first link", || low.faces_up() == 1);
        drop(first);
        sim.turns_until("the low node to lose it", || low.faces_up() == 0);

        // The node comes back and dials first, so its link is up as the dial role's comes.
        let high = node(&sim, 4, 0x99, by_zid, |config| {
            config.lease_ms = LONG_LEASE_MS;
        });
        high.attach_face(&port_of(3)).expect("the high node dials");
        sim.turns_until("the high node's link", || {
            low.faces_up() == 1 && high.faces_up() == 1
        });
        sim.break_every_stream();
        let made = sim.dialled(host(3), to).made;
        sim.turns_with_time(10, "the low node's own link", || {
            sim.dialled(host(3), to).made > made && low.faces_up() == 2
        });
        sim.turns_to_rest();
        assert_eq!(low.faces_up(), 2, "CONTROL, seed {seed:#x}: both stand");

        let kept = sim
            .dialled_from(host(3), to)
            .expect("the low node dialled the high one");
        let made = sim.dialled(host(3), to).made;
        sim.end_stream_at(kept);
        sim.turns_until("the kept link's loss", || low.faces_up() == 1);
        watch_for(&sim, 2 * REDIAL_MS * 1_000);
        assert_eq!(
            (sim.dialled(host(3), to).made - made, low.faces_up()),
            (1, 2),
            "seed {seed:#x}: the dials of the lost node and the links up after"
        );
    });
}

/// The dial role of a node reaches the node it dials though a link told its end, whose path broke,
/// is read for a lease yet: the books that refuse a dial role's link beside one established to its
/// node, whatever the policy, let go of the told link as it is told. The CONTROLs are the told link
/// standing beside the one kept in its place before that one is lost, and standing yet after.
/// Turned red by a told link left in the books (`SessionLinkActions::leave_books_told`), by which
/// each dial is refused in its handshake until the lease ran out.
#[cfg(all(feature = "push", feature = "link-admission"))]
#[test]
fn a_dial_role_yields_to_no_link_told_its_end() {
    /// Past every wait of the test, so no end of the told link frees the node.
    const LONG_LEASE_MS: u64 = 60_000;
    /// Past what the close of the node's first session and its return take of the clock.
    const REDIAL_MS: u64 = 2_000;
    let by_zid = crossing(CrossingLinks::TieByZid);
    let to = SocketAddr::new(host(4), 7447);
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let first = node(&sim, 4, 0x99, by_zid, |_| {});
        let low = node(&sim, 3, 0x11, by_zid, |config| {
            config.set_dial(vec![port_of(4)]);
            config.redial_ms = core::num::NonZeroU64::new(REDIAL_MS);
            config.lease_ms = LONG_LEASE_MS;
        });
        sim.turns_until("the low node's first link", || low.faces_up() == 1);
        drop(first);
        sim.turns_until("the low node to lose it", || low.faces_up() == 0);

        let high = node(&sim, 4, 0x99, by_zid, |config| {
            config.lease_ms = LONG_LEASE_MS;
        });
        high.attach_face(&port_of(3)).expect("the high node dials");
        sim.turns_until("the high node's link", || {
            low.faces_up() == 1 && high.faces_up() == 1
        });
        sim.break_every_stream();
        low.attach_face(&port_of(4)).expect("the low node dials");
        sim.turns_until("the low node's added link", || low.faces_up() == 2);
        sim.turns_to_rest();
        assert_eq!(low.faces_up(), 2, "CONTROL, seed {seed:#x}: both stand");

        let kept = sim
            .dialled_from(host(3), to)
            .expect("the low node dialled the high one");
        sim.end_stream_at(kept);
        sim.turns_until("the kept link's loss", || low.faces_up() == 1);
        watch_for(&sim, 2 * REDIAL_MS * 1_000);
        assert_eq!(
            (low.read_dialled(|_| ()).is_some(), low.faces_up()),
            (true, 2),
            "seed {seed:#x}: the dial role's link, and the links up beside the told one"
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
                config.set_dial(vec![port_of(3)]);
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
