// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the threads of a node do to one router at once, each question asked under every schedule of
//! its threads the model checker searches (`wz-host-sync`'s `model`), and never once of the order a
//! host happened to run them in. A thread that waits for a guard of its own, or for one another
//! thread keeps for good, is a deadlock the checker names.
//!
//! A test of one thread is run by the checker too (`simulate`) where its question is such a wait: a
//! callback that takes the tables the call that reached it still holds.

use super::table_sharing_pair_tests::{bring, client, declare_sub, zid};
use super::test_engine::TestLocks;
use super::test_session::TestRouter as RouterForwarder;
use super::*;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Weak;
use wz_host_sync::model::{check, scope, simulate, switch_point};
#[cfg(feature = "router-multicast-faces")]
use wz_host_sync::model::{check_with, Search};
use wz_session_core::query_sink::{QueryRef, ReplyOut};
use wz_session_core::sink::SampleRef;

/// Both values of the `routing-table-sharing` policy.
const SHARINGS: [RoutingTableSharing; 2] =
    [RoutingTableSharing::Rwlock, RoutingTableSharing::Snapshot];

/// The key the faces put to and the subscriber that stays declared.
const DATA: &str = "demo/data";

/// The subscriber that stays, a face that publishes, and one that comes or goes meanwhile.
const STAYS: FaceId = FaceId(0);
const PUBLISHES: FaceId = FaceId(1);
const PASSES: FaceId = FaceId(100);
/// A face that comes up after [`PASSES`] left, in the seat it had.
const COMES: FaceId = FaceId(101);

fn put(keyexpr: &str) -> NetworkMessage {
    NetworkMessage::Push(Box::new(
        wz_session_core::push_build::build_push_literal(keyexpr, b"x").expect("build push"),
    ))
}

fn query(rid: u32, keyexpr: &str) -> RequestOwned {
    wz_session_core::request_build::build_request_query(
        rid,
        wz_session_core::wire_key::WireKey::literal(keyexpr).expect("a literal key"),
    )
    .expect("build request")
}

/// A router with [`STAYS`] subscribed to [`DATA`] and [`PUBLISHES`] up, and the link of the former,
/// which has been given nothing it counts.
fn router_with_a_subscriber(
    sharing: RoutingTableSharing,
) -> (
    RouterForwarder,
    Arc<super::test_session::RecordingLinkDriver>,
) {
    let fwd = RouterForwarder::new(zid(0x01)).with_table_sharing(sharing);
    let (subscriber, sink) = client(zid(0xCC));
    fwd.register(STAYS, &subscriber);
    bring(&fwd, STAYS, declare_sub(DATA));
    let (publisher, _) = client(zid(0xA1));
    fwd.register(PUBLISHES, &publisher);
    sink.reset();
    (fwd, sink)
}

/// A face's thread routes a Put while another brings a face up and reads its declaration, a writer
/// among the readers: the Put is routed once and reaches the subscriber, and both threads end.
/// Turned red by a write of the tables made with a lock held that a route takes inside its read of
/// them (a deadlock).
#[test]
fn a_put_is_routed_once_beside_a_face_that_comes_and_declares() {
    for sharing in SHARINGS {
        check(move || {
            let (fwd, sink) = router_with_a_subscriber(sharing);
            let (passing, _) = client(zid(0xE0));
            scope(|threads| {
                threads.spawn(|| bring(&fwd, PUBLISHES, put(DATA)));
                fwd.register(PASSES, &passing);
                bring(&fwd, PASSES, declare_sub("demo/other"));
            });
            assert_eq!(fwd.data_seen(), 1, "{sharing:?}: the Put was routed once");
            assert_eq!(sink.frame_count(), 1, "{sharing:?}: the Put was delivered");
        });
    }
}

/// Two faces' threads route a Put each at once, on a route neither has computed: each reaches the
/// subscriber, the one that finds the subscriber's lane taken once it is let go. Turned red by a
/// send that is dropped where another sender is inside the lane.
#[test]
fn the_puts_of_two_faces_routed_at_once_are_each_delivered() {
    const ALSO_PUBLISHES: FaceId = FaceId(2);
    for sharing in SHARINGS {
        check(move || {
            let (fwd, sink) = router_with_a_subscriber(sharing);
            let (publisher, _) = client(zid(0xA2));
            fwd.register(ALSO_PUBLISHES, &publisher);
            scope(|threads| {
                threads.spawn(|| bring(&fwd, PUBLISHES, put(DATA)));
                bring(&fwd, ALSO_PUBLISHES, put(DATA));
            });
            assert_eq!(fwd.data_seen(), 2, "{sharing:?}: each Put was counted once");
            assert_eq!(sink.frame_count(), 2, "{sharing:?}: each was delivered");
        });
    }
}

/// A face that leaves while another face's thread fans out to it
/// (`docs/router-task-per-face.md`, section 7, the first question): once `deregister` has returned,
/// its link is given nothing more, and the face that stays is given the Put. A schedule in which the
/// Put reached the leaving face before it left and one in which it did not both ran, so the case
/// under test happened.
///
/// Under `rwlock` a fan-out reads its targets and sends to them under one read of the tables, and
/// `deregister` takes them for writing, so it waits for every fan-out that found the face. Under
/// `snapshot` (`docs/router-table-snapshots.md`, section 5 item 3) a fan-out routes by the version it
/// loaded, which may still hold the face, so `deregister` publishes the tables without it and then
/// waits until every version before is let go ([`TablesCell::synchronize`]).
fn a_face_that_leaves_in_the_middle_of_a_fan_out_is_given_nothing_after_it_left(
    sharing: RoutingTableSharing,
) {
    let reached = Arc::new([AtomicBool::new(false), AtomicBool::new(false)]);
    let seen = Arc::clone(&reached);
    check(move || {
        let (fwd, sink) = router_with_a_subscriber(sharing);
        let (leaving, left) = client(zid(0xE0));
        fwd.register(PASSES, &leaving);
        bring(&fwd, PASSES, declare_sub(DATA));
        sink.reset();
        left.reset();
        let given = scope(|threads| {
            threads.spawn(|| bring(&fwd, PUBLISHES, put(DATA)));
            fwd.deregister(PASSES);
            left.frame_count()
        });
        seen[given.min(1)].store(true, Ordering::Relaxed);
        assert_eq!(
            left.frame_count(),
            given,
            "{sharing:?}: the face was written to after it left"
        );
        assert_eq!(sink.frame_count(), 1, "{sharing:?}: the face that stayed");
    });
    for (given, reached) in reached.iter().enumerate() {
        assert!(
            reached.load(Ordering::Relaxed),
            "{sharing:?}: CONTROL: no schedule gave the leaving face {given} frames before it left"
        );
    }
}

/// Turned red by a `deregister` that returns before the fan-outs that found the face are done: one
/// that takes the face out under a read of the tables, or that sends outside one.
#[test]
fn a_face_that_leaves_in_the_middle_of_a_fan_out_is_given_nothing_after_it_left_rwlock() {
    a_face_that_leaves_in_the_middle_of_a_fan_out_is_given_nothing_after_it_left(
        RoutingTableSharing::Rwlock,
    );
}

/// Turned red by a `deregister` that does not wait for the grace period.
#[test]
fn a_face_that_leaves_in_the_middle_of_a_fan_out_is_given_nothing_after_it_left_snapshot() {
    a_face_that_leaves_in_the_middle_of_a_fan_out_is_given_nothing_after_it_left(
        RoutingTableSharing::Snapshot,
    );
}

/// A face that leaves and one that comes up in the seat it had, while another face's thread fans
/// out to the first by its seat (`docs/design/node-on-first-client.md`, section 5): the one that
/// comes, which subscribed to nothing, is given nothing, and the face that stays is given the Put.
/// A schedule in which the Put reached the leaving face and one in which it did not both ran.
fn the_seat_of_a_face_that_left_takes_nothing_routed_to_it_before(sharing: RoutingTableSharing) {
    let reached = Arc::new([AtomicBool::new(false), AtomicBool::new(false)]);
    let seen = Arc::clone(&reached);
    check(move || {
        let (fwd, sink) = router_with_a_subscriber(sharing);
        let seat = |id| {
            let on = fwd.on_tables();
            on.tables.faces.seat_of(&id).expect("the face is held")
        };
        let (leaving, left) = client(zid(0xE0));
        let (coming, came) = client(zid(0xE1));
        fwd.register(PASSES, &leaving);
        bring(&fwd, PASSES, declare_sub(DATA));
        let before = seat(PASSES);
        sink.reset();
        left.reset();
        scope(|threads| {
            threads.spawn(|| bring(&fwd, PUBLISHES, put(DATA)));
            fwd.deregister(PASSES);
            fwd.register(COMES, &coming);
        });
        assert_eq!(seat(COMES), before, "{sharing:?}: CONTROL: the seat");
        seen[left.frame_count().min(1)].store(true, Ordering::Relaxed);
        assert_eq!(came.frame_count(), 0, "{sharing:?}: the face that came");
        assert_eq!(sink.frame_count(), 1, "{sharing:?}: the face that stayed");
    });
    for (given, reached) in reached.iter().enumerate() {
        assert!(
            reached.load(Ordering::Relaxed),
            "{sharing:?}: CONTROL: no schedule gave the leaving face {given} frames"
        );
    }
}

/// Turned red by a `deregister` that takes the face out under a read of the tables.
#[test]
fn the_seat_of_a_face_that_left_takes_nothing_routed_to_it_before_rwlock() {
    the_seat_of_a_face_that_left_takes_nothing_routed_to_it_before(RoutingTableSharing::Rwlock);
}

/// Turned red by a seat given back before the grace period.
#[test]
fn the_seat_of_a_face_that_left_takes_nothing_routed_to_it_before_snapshot() {
    the_seat_of_a_face_that_left_takes_nothing_routed_to_it_before(RoutingTableSharing::Snapshot);
}

/// A chain of fragments to a face goes on while the face leaves and another comes up in its seat, to
/// which a chain is sent in the same lane: the end of the first changes nothing of what is marked of
/// the second, before which nothing else may pass. Turned red by an end that takes the seat's mark
/// away without a look at whose it is.
#[test]
fn a_chain_that_ends_after_its_face_left_ends_no_chain_of_the_seats_next_face() {
    for sharing in SHARINGS {
        let ended_late = Arc::new([AtomicBool::new(false), AtomicBool::new(false)]);
        let seen = Arc::clone(&ended_late);
        check(move || {
            let fwd = RouterForwarder::new(zid(0x01)).with_table_sharing(sharing);
            let (leaving, _) = client(zid(0xE0));
            let (coming, _) = client(zid(0xE1));
            fwd.register(PASSES, &leaving);
            let marks = |id| {
                let on = fwd.on_tables();
                on.tables.faces.held(id).runtime.marks.clone()
            };
            let chain = marks(PASSES);
            chain.set_chain(0, true);
            let next_goes = AtomicBool::new(false);
            scope(|threads| {
                threads.spawn(|| {
                    switch_point();
                    seen[usize::from(next_goes.load(Ordering::SeqCst))]
                        .store(true, Ordering::Relaxed);
                    chain.set_chain(0, false);
                });
                fwd.deregister(PASSES);
                fwd.register(COMES, &coming);
                marks(COMES).set_chain(0, true);
                next_goes.store(true, Ordering::SeqCst);
                switch_point();
            });
            assert!(
                marks(COMES).chain_goes(0),
                "{sharing:?}: the chain of the face that came goes still"
            );
        });
        assert!(
            ended_late.iter().all(|seen| seen.load(Ordering::Relaxed)),
            "{sharing:?}: CONTROL: the chain ended only before the next began, or only after"
        );
    }
}

/// The multicast ingress beside a face's thread and the loop that moves the group's member set
/// (`docs/router-task-per-face.md`, section 7, the second question). The member set is a lock of its
/// own, read once per Put and written under a read of the tables each, and no writer of the tables
/// holds it, so no order of the two waits on the other. The group's Put is put to the election once, whichever way it goes, and
/// the subscriber is given it and the face's, because what the election decides is the mesh's copy
/// and not the local delivery. Both ways of the election ran. The three threads are searched with one
/// switch away from a thread that could go on, which is what any two of them need to wait for each
/// other. Turned red by a member set held while the tables are taken for writing (a deadlock), or by
/// an election that decides the local delivery.
#[cfg(feature = "router-multicast-faces")]
#[test]
fn the_multicast_ingress_routes_beside_the_faces_threads_while_its_member_set_moves() {
    let went = Arc::new([AtomicBool::new(false), AtomicBool::new(false)]);
    let ways = Arc::clone(&went);
    let one_switch = Search {
        preemptions: 1,
        ..Search::default()
    };
    check_with(one_switch, move || {
        let (fwd, sink) = router_with_a_subscriber(RoutingTableSharing::default());
        let push = wz_session_core::push_build::build_push_literal(DATA, b"x").expect("build push");
        scope(|threads| {
            threads.spawn(|| bring(&fwd, PUBLISHES, put(DATA)));
            // A larger router than this one, which the election then makes the gateway.
            threads.spawn(|| fwd.set_mcast_group_members(&[vec![0xFF; 16]]));
            fwd.route_mcast_ingress(Priority::DEFAULT, true, &push, None);
        });
        let (federated, suppressed) = (
            fwd.mcast_ingress_federated(),
            fwd.mcast_ingress_suppressed(),
        );
        assert_eq!(federated + suppressed, 1, "put to the election once");
        ways[suppressed].store(true, Ordering::Relaxed);
        assert_eq!(sink.frame_count(), 2, "the subscriber was given both Puts");
    });
    assert!(
        went.iter().all(|went| went.load(Ordering::Relaxed)),
        "CONTROL: the election went one way under every schedule"
    );
}

/// Calls of one hosted handler from two threads are serialized, as an `FnMut` needs: no call finds
/// another inside, and the second waits for the first instead of being refused. Turned red by a call
/// that runs the handler beside another.
#[test]
fn a_hosted_handler_runs_one_call_at_a_time_across_threads() {
    check(|| {
        let hosted = Hosted::<_, TestLocks>::new(0usize);
        let inside = AtomicBool::new(false);
        let count = || {
            let counted = hosted.call(|n| {
                assert!(
                    !inside.swap(true, Ordering::Relaxed),
                    "a call ran beside another"
                );
                switch_point();
                inside.store(false, Ordering::Relaxed);
                *n += 1;
            });
            assert!(counted.is_some(), "a call of another thread is waited for");
        };
        scope(|threads| {
            threads.spawn(count);
            count();
        });
        assert_eq!(hosted.call(|n| *n), Some(2));
    });
}

/// A subscriber of the node's own session on `keyexpr` whose callback declares another on the node
/// that called it, and how many of its calls came back from declaring.
fn a_subscriber_that_declares(
    fwd: &Arc<RouterForwarder>,
    entity: EntityId,
    keyexpr: &str,
) -> Arc<AtomicUsize> {
    let came_back = Arc::new(AtomicUsize::new(0));
    let (counted, node) = (Arc::clone(&came_back), Arc::downgrade(fwd));
    fwd.register_local_subscriber(
        entity,
        keyexpr,
        Box::new(move |_sample: &SampleRef<'_>| declare_from_inside(&node, entity, &counted)),
    );
    came_back
}

/// [`a_subscriber_that_declares`] for a queryable.
fn a_queryable_that_declares(
    fwd: &Arc<RouterForwarder>,
    entity: EntityId,
    keyexpr: &str,
) -> Arc<AtomicUsize> {
    let came_back = Arc::new(AtomicUsize::new(0));
    let (counted, node) = (Arc::clone(&came_back), Arc::downgrade(fwd));
    fwd.host_queryable(
        entity,
        keyexpr,
        false,
        Box::new(
            move |_view: &QueryRef<'_>, _out: &mut dyn ReplyOut, _queryable: EntityId| {
                declare_from_inside(&node, entity, &counted);
            },
        ),
    );
    came_back
}

/// What a callback of `entity` does: declares a subscriber on its node, under an id of its own, and
/// counts that it came back.
fn declare_from_inside(node: &Weak<RouterForwarder>, entity: EntityId, came_back: &AtomicUsize) {
    let node = node.upgrade().expect("the node calls its callback");
    node.register_local_subscriber(
        entity + 100,
        "demo/declared/**",
        Box::new(|_: &SampleRef<'_>| {}),
    );
    came_back.fetch_add(1, Ordering::Relaxed);
}

/// A subscriber of the node's own session is the program's callback, and a callback may use the
/// session: declare a subscriber, undeclare it, publish. A put of the session is called back on the
/// thread that made it, once the tables its route read are released. Turned red by a callback called
/// inside that read (a deadlock: the declaration waits for the read of the call it is in).
#[test]
fn a_callback_of_the_nodes_own_subscriber_may_declare_while_its_session_publishes() {
    simulate(|| {
        let fwd = Arc::new(RouterForwarder::new(zid(0x01)));
        let came_back = a_subscriber_that_declares(&fwd, 1, "demo/outer/**");
        fwd.publish("demo/outer/x", b"1").expect("the put");
        assert_eq!(came_back.load(Ordering::Relaxed), 1);
    });
}

/// The same for a query the session asks of its own queryable.
#[test]
fn a_callback_of_the_nodes_own_queryable_may_declare_while_its_session_asks() {
    simulate(|| {
        let fwd = Arc::new(RouterForwarder::new(zid(0x01)));
        let came_back = a_queryable_that_declares(&fwd, 1, "demo/q");
        fwd.local_get(&query(1, "demo/q"));
        assert_eq!(came_back.load(Ordering::Relaxed), 1);
    });
}

/// The same for what a face sends: the callback of a subscriber of the session is called once the
/// guard the route of the message held is let go, and not inside it. A build that reads no Put hands
/// the subscriber none of what a face sends, so there is no call to make.
#[cfg(feature = "pubsub-put")]
#[test]
fn a_callback_of_the_nodes_own_subscriber_may_declare_while_a_face_routes_to_it() {
    simulate(|| {
        let fwd = Arc::new(RouterForwarder::new(zid(0x01)));
        let (publisher, _) = client(zid(0xAA));
        fwd.register(PUBLISHES, &publisher);
        fwd.tick();
        let came_back = a_subscriber_that_declares(&fwd, 1, "demo/outer/**");
        bring(&fwd, PUBLISHES, put("demo/outer/x"));
        assert_eq!(came_back.load(Ordering::Relaxed), 1);
    });
}

/// The same for the multicast ingress, which hands the subscribers of the node's own session what
/// it routes once the tables are let go, as a face's frame does (`docs/router-table-snapshots.md`,
/// section 1). Turned red by a multicast ingress that opens no delivery scope.
#[cfg(all(feature = "router-multicast-faces", feature = "pubsub-put"))]
#[test]
fn a_callback_of_the_nodes_own_subscriber_may_declare_while_the_group_ingress_routes_to_it() {
    simulate(|| {
        let fwd = Arc::new(
            RouterForwarder::new(zid(0x01)).with_table_sharing(RoutingTableSharing::Rwlock),
        );
        fwd.tick();
        let came_back = a_subscriber_that_declares(&fwd, 1, "demo/outer/**");
        let push =
            wz_session_core::push_build::build_push_literal("demo/outer/x", b"1").expect("push");
        fwd.route_mcast_ingress(Priority::DEFAULT, true, &push, None);
        assert_eq!(came_back.load(Ordering::Relaxed), 1);
    });
}

/// A query a face routes to a queryable of the session: its callback asks the node a query of its
/// own, whose queryable declares a subscriber, and then undeclares that queryable. Each of those
/// takes the tables, for reading or for writing, so each would wait for the read the route of the
/// face's query held if a callback were called inside it. Upstream routes a query and lets its
/// tables go before the faces are sent it
/// (`zenoh/src/net/routing/dispatcher/queries.rs` @ `drop(rtables);`), and its session calls the
/// queryables once its own state is let go (`zenoh/src/api/session.rs` @ `drop(state);`).
#[test]
fn a_callback_of_the_nodes_own_queryable_may_ask_and_declare_while_a_face_routes_to_it() {
    simulate(|| {
        const INNER: EntityId = 1;
        let fwd = Arc::new(RouterForwarder::new(zid(0x01)));
        let (asker, _) = client(zid(0xAA));
        fwd.register(PUBLISHES, &asker);
        fwd.tick();
        let inner_came_back = a_queryable_that_declares(&fwd, INNER, "demo/inner");
        let undeclared = Arc::new(AtomicBool::new(false));
        let (undeclares, asking) = (Arc::clone(&undeclared), Arc::downgrade(&fwd));
        fwd.host_queryable(
            2,
            "demo/outer",
            false,
            Box::new(
                move |_view: &QueryRef<'_>, _out: &mut dyn ReplyOut, _queryable: EntityId| {
                    let node = asking.upgrade().expect("the node calls its callback");
                    node.local_get(&query(2, "demo/inner"));
                    undeclares.store(node.unhost_queryable(INNER), Ordering::Relaxed);
                },
            ),
        );
        let held = || {
            let on = fwd.on_tables();
            (
                on.tables.local_queryables.len(),
                on.tables.local_subscribers.len(),
            )
        };
        let (queryables, subscribers) = held();
        bring(
            &fwd,
            PUBLISHES,
            NetworkMessage::Request(Box::new(query(1, "demo/outer"))),
        );
        assert_eq!(
            inner_came_back.load(Ordering::Relaxed),
            1,
            "the queryable the callback asked was called and came back from declaring"
        );
        assert!(
            undeclared.load(Ordering::Relaxed),
            "the callback came back from asking and undeclared the queryable it asked"
        );
        assert_eq!(
            held(),
            (queryables - 1, subscribers + 1),
            "the queryable is undeclared, and the subscriber the inner callback declared is held"
        );
    });
}

/// Two queries of the session on two threads at once, each to a queryable whose callback declares:
/// a callback is called with no guard of the tables held, so neither declaration waits for the
/// route of the other query, under any schedule of the two.
#[test]
fn callbacks_of_the_nodes_own_queryables_on_two_threads_may_both_declare() {
    check(|| {
        let fwd = Arc::new(RouterForwarder::new(zid(0x01)));
        let came_back = [
            a_queryable_that_declares(&fwd, 1, "demo/a"),
            a_queryable_that_declares(&fwd, 2, "demo/b"),
        ];
        scope(|threads| {
            threads.spawn(|| fwd.local_get(&query(1, "demo/a")));
            fwd.local_get(&query(2, "demo/b"));
        });
        for came_back in came_back {
            assert_eq!(came_back.load(Ordering::Relaxed), 1);
        }
    });
}
