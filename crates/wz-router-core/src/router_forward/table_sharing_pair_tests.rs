// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The pair of behaviour tests of the `routing-table-sharing` policy
//! (`docs/router-table-snapshots.md`, phase 4): what a reader and a writer of the router's tables
//! do to each other under each value, and what a reader of a `snapshot` cell sees. Each test names
//! its value with [`FaceRouter::with_table_sharing`], so both run in every build whatever
//! value the build states.

use super::test_engine::TestLocks;
use super::test_session::TestRouter as RouterForwarder;
use super::test_session::{recording_actions, RecordingLinkDriver};
use super::test_session::{SessionLinkActions, TestFace};
use super::*;
use std::sync::mpsc;

/// The key the writer declares and the readers look for.
const KEY: &str = "demo/pair";

/// How long a test waits for a thread it expects to finish before it fails instead of hanging.
const FINISHES_WITHIN: Duration = Duration::from_secs(10);

/// How long the `rwlock` test gives a writer that must not finish: long enough for a write that
/// is not held up to have returned many times over.
const HELD_FOR: Duration = Duration::from_millis(100);

fn zid(b: u8) -> Zid {
    Zid::from_slice(&[b, b, b, b])
}

/// A write of the tables that changes one field and nothing a test reads of its routes: what the
/// policy's tests write to tell one version from another.
fn flip(tables: &mut Tables<TestFace, TestLocks>) {
    tables.keeps_draft_routes = !tables.keeps_draft_routes;
}

/// A client face whose remote is `peer`, and what its link was given.
fn client(peer: Zid) -> (Arc<SessionLinkActions>, Arc<RecordingLinkDriver>) {
    let (actions, sink) = recording_actions();
    actions.fact_remote_peer_zid(|s| {
        *s = Some(
            wz_session_core::session_zid::SessionZid::new(peer.as_slice())
                .expect("a 1 to 16 byte zid, not all zero"),
        )
    });
    actions.fact_peer_whatami(|s| *s = Some(0b10));
    (actions, sink)
}

/// `message` brought by `face`, as the face's drive hands a frame to the router.
fn bring(fwd: &RouterForwarder, face: FaceId, message: NetworkMessage) {
    super::route_frame_lent(fwd, face, &[message], true, Priority::DEFAULT);
}

fn declare_sub(keyexpr: &str) -> NetworkMessage {
    NetworkMessage::Declare(Box::new(
        wz_session_core::lent_control::LentDeclaration::Subscriber {
            id: 0,
            mapping_id: 0,
            suffix: Some(keyexpr),
        }
        .written_as(wz_session_core::policy::DeclareQosExt::Stamped)
        .read_back()
        .expect("build declare"),
    ))
}

/// Whether `tables` hold a client's subscription of exactly `keyexpr`.
fn holds(tables: &Tables<TestFace, TestLocks>, keyexpr: &str) -> bool {
    let subs = &tables.owner_broker(CLIENTS_REGION).subs;
    subs.on(&tables.keys).names_key(keyexpr)
}

/// A router sharing its tables as `sharing` says, with one client face, `FaceId(0)`, that has
/// declared nothing.
fn router_with_a_client(sharing: RoutingTableSharing) -> Arc<RouterForwarder> {
    let fwd = Arc::new(RouterForwarder::new(zid(0x01)).with_table_sharing(sharing));
    let (actions, _sink) = client(zid(0xC0));
    fwd.register(FaceId(0), &actions);
    fwd
}

/// A thread that takes a read of the tables, says whether it holds `KEY`, keeps the read until
/// it is told to let it go, and answers whether that same read holds `KEY` then.
fn hold_a_read(
    fwd: &Arc<RouterForwarder>,
    held: mpsc::Sender<bool>,
    release: mpsc::Receiver<()>,
) -> std::thread::JoinHandle<bool> {
    let fwd = Arc::clone(fwd);
    std::thread::spawn(move || {
        let on = fwd.on_tables();
        held.send(holds(&on.tables, KEY))
            .expect("the test is waiting");
        release.recv().expect("the test lets the read go");
        holds(&on.tables, KEY)
    })
}

/// A thread that declares `KEY` on `FaceId(0)`, through the frame path a face's drive takes, and
/// says when the declaration has returned.
fn declare_on_another_thread(
    fwd: &Arc<RouterForwarder>,
    returned: mpsc::Sender<()>,
) -> std::thread::JoinHandle<()> {
    let fwd = Arc::clone(fwd);
    std::thread::spawn(move || {
        bring(&fwd, FaceId(0), declare_sub(KEY));
        returned.send(()).expect("the test is waiting");
    })
}

/// `snapshot`: a writer completes while a reader holds a version, and that reader still routes by
/// the version it loaded (`docs/router-table-snapshots.md`, section 5 item 2). The reader on
/// thread R takes the tables and keeps them; the writer on thread W declares a subscription and
/// RETURNS while R still holds its read; R's version does not hold the declaration, and a read
/// taken after the write returned does. Turned red by a writer that waits for the readers (W does
/// not return within the bound), or by a reader whose held version a write reaches.
#[test]
fn routing_table_sharing_snapshot_lets_a_writer_finish_while_a_reader_routes_by_the_version_it_loaded(
) {
    let fwd = router_with_a_client(RoutingTableSharing::Snapshot);
    let (held_tx, held) = mpsc::channel();
    let (release, release_rx) = mpsc::channel();
    let reader = hold_a_read(&fwd, held_tx, release_rx);
    let held_before = held
        .recv_timeout(FINISHES_WITHIN)
        .expect("the reader took the tables");
    assert!(!held_before, "nothing has declared {KEY} yet");

    let (returned_tx, returned) = mpsc::channel();
    let writer = declare_on_another_thread(&fwd, returned_tx);
    let wrote = returned.recv_timeout(FINISHES_WITHIN);
    // The reader is let go whatever the writer did, so that a failure ends the test.
    release.send(()).expect("the reader is waiting");
    writer.join().expect("the writer finishes");
    let held_after_the_write = reader.join().expect("the reader finishes");

    assert!(
        wrote.is_ok(),
        "the writer returned while the reader held its version of the tables"
    );
    assert!(
        !held_after_the_write,
        "the reader's version did not change under it when the writer published"
    );
    assert!(
        holds(&fwd.on_tables().tables, KEY),
        "a read taken after the write returned holds the declaration"
    );
}

/// `rwlock`, upstream's: the same shape, and the writer waits for the reader. W does not return
/// while R holds its read (checked for a bound far longer than a write that is not held up
/// takes), and returns once R lets it go; R's read never saw the declaration, and a fresh read
/// does. Turned red by a `rwlock` cell whose readers do not exclude a writer.
#[test]
fn routing_table_sharing_rwlock_makes_a_writer_wait_for_the_reader() {
    let fwd = router_with_a_client(RoutingTableSharing::Rwlock);
    let (held_tx, held) = mpsc::channel();
    let (release, release_rx) = mpsc::channel();
    let reader = hold_a_read(&fwd, held_tx, release_rx);
    let held_before = held
        .recv_timeout(FINISHES_WITHIN)
        .expect("the reader took the tables");
    assert!(!held_before, "nothing has declared {KEY} yet");

    let (returned_tx, returned) = mpsc::channel();
    let writer = declare_on_another_thread(&fwd, returned_tx);
    let early = returned.recv_timeout(HELD_FOR);
    release.send(()).expect("the reader is waiting");
    let late = returned.recv_timeout(FINISHES_WITHIN);
    writer.join().expect("the writer finishes");
    let held_after_the_write = reader.join().expect("the reader finishes");

    assert!(
        early.is_err(),
        "the writer did not return while the reader held the tables"
    );
    assert!(late.is_ok(), "the writer returned once the reader let go");
    assert!(
        !held_after_the_write,
        "no write entered while the reader held the tables"
    );
    assert!(
        holds(&fwd.on_tables().tables, KEY),
        "a read taken after the write returned holds the declaration"
    );
}

/// While a step keeps the writers out ([`TablesCell::between_writes`]), a write on another thread
/// does not return and a read on a third does; the write returns once the step lets go. Turned
/// red by a step that keeps no writer out, or that keeps the readers out as well.
fn between_writes_keeps_the_writer_out_and_lets_the_reader_in(sharing: RoutingTableSharing) {
    let fwd = router_with_a_client(sharing);
    let between = fwd.tables.between_writes();
    let (returned_tx, returned) = mpsc::channel();
    let writer = declare_on_another_thread(&fwd, returned_tx);
    let (read_tx, read) = mpsc::channel();
    let reader = {
        let fwd = Arc::clone(&fwd);
        std::thread::spawn(move || {
            read_tx
                .send(holds(&fwd.on_tables().tables, KEY))
                .expect("the test is waiting");
        })
    };
    let read_during = read.recv_timeout(FINISHES_WITHIN);
    let wrote_during = returned.recv_timeout(HELD_FOR);
    drop(between);
    let wrote_after = returned.recv_timeout(FINISHES_WITHIN);
    writer.join().expect("the writer finishes");
    reader.join().expect("the reader finishes");

    assert_eq!(
        read_during,
        Ok(false),
        "{sharing:?}: a reader read the tables, without the write, while the writers were kept out"
    );
    assert!(
        wrote_during.is_err(),
        "{sharing:?}: the writer did not return while the writers were kept out"
    );
    assert!(
        wrote_after.is_ok(),
        "{sharing:?}: the writer returned once the step let go"
    );
    assert!(
        holds(&fwd.on_tables().tables, KEY),
        "{sharing:?}: the write was published"
    );
}

#[test]
fn routing_table_sharing_rwlock_between_writes_keeps_the_writer_out_and_lets_the_reader_in() {
    between_writes_keeps_the_writer_out_and_lets_the_reader_in(RoutingTableSharing::Rwlock);
}

#[test]
fn routing_table_sharing_snapshot_between_writes_keeps_the_writer_out_and_lets_the_reader_in() {
    between_writes_keeps_the_writer_out_and_lets_the_reader_in(RoutingTableSharing::Snapshot);
}

/// Under `snapshot` a read nested inside another on the same thread routes by the version the
/// outer read loaded, even after a writer on another thread has published a newer one, as a
/// nested read under `rwlock` sees the one state no writer can enter (section 4: the pin per
/// thread). Turned red by a nested read that loads the published version itself.
#[test]
fn routing_table_sharing_snapshot_nested_read_sees_the_version_the_outer_read_loaded() {
    let fwd = router_with_a_client(RoutingTableSharing::Snapshot);
    let outer = fwd.on_tables();
    assert!(!holds(&outer.tables, KEY));

    let (returned_tx, returned) = mpsc::channel();
    let writer = declare_on_another_thread(&fwd, returned_tx);
    returned
        .recv_timeout(FINISHES_WITHIN)
        .expect("the writer returned while this thread held its read");
    writer.join().expect("the writer finishes");
    let elsewhere = {
        let fwd = Arc::clone(&fwd);
        std::thread::spawn(move || holds(&fwd.on_tables().tables, KEY))
            .join()
            .expect("the other reader finishes")
    };
    assert!(
        elsewhere,
        "a thread that holds no read loads the version the writer published"
    );

    let inner = fwd.on_tables();
    assert!(
        !holds(&inner.tables, KEY),
        "the nested read routes by the version the outer read loaded"
    );
    drop(inner);
    assert!(
        !holds(&outer.tables, KEY),
        "the outer read still routes by its version once the nested one is let go"
    );
    drop(outer);
    assert!(
        holds(&fwd.on_tables().tables, KEY),
        "once every read of the thread is let go, the next loads the published version"
    );
}

/// Under `snapshot` a thread that holds a read and waits for a grace period would wait for its
/// own read; the cell refuses it with a panic that says so, instead of hanging. Turned red by a
/// grace period that does not check the thread's own pin.
#[test]
#[should_panic(expected = "would have waited for itself")]
fn routing_table_sharing_snapshot_refuses_a_grace_period_to_a_thread_that_holds_a_read() {
    let fwd = router_with_a_client(RoutingTableSharing::Snapshot);
    let _held = fwd.on_tables();
    fwd.tables.synchronize();
}

/// Under `snapshot` a reader never frees a version, as read-copy-update's readers never reclaim
/// (`docs/router-table-snapshots.md`, section 6.7): the version a publish replaces while a reader
/// holds it stays among the retired ones after the reader lets it go, and a writer frees it, at
/// the next publish or at a grace period. Turned red by a retired version held by a weak count,
/// which the last reader to let it go freed on the thread that routes.
#[test]
fn routing_table_sharing_snapshot_frees_a_retired_version_on_the_writer_not_the_reader() {
    let fwd = router_with_a_client(RoutingTableSharing::Snapshot);
    assert_eq!(
        fwd.tables.retired(),
        (0, 0),
        "nothing retired is kept unread"
    );

    let held = fwd.on_tables();
    flip(&mut fwd.on_tables_mut().tables);
    assert_eq!(
        fwd.tables.retired(),
        (1, 0),
        "the version the reader holds is retired, and read"
    );
    drop(held);
    assert_eq!(
        fwd.tables.retired(),
        (1, 1),
        "the reader let the version go and did not free it"
    );
    flip(&mut fwd.on_tables_mut().tables);
    assert_eq!(
        fwd.tables.retired(),
        (0, 0),
        "the next publish freed it, and the version it replaced, which nobody read"
    );

    let held = fwd.on_tables();
    flip(&mut fwd.on_tables_mut().tables);
    drop(held);
    assert_eq!(fwd.tables.retired(), (1, 1));
    fwd.tables.synchronize();
    assert_eq!(
        fwd.tables.retired(),
        (0, 0),
        "a grace period frees what no reader holds"
    );
}

/// Under `snapshot` a reader of an older version is served the routes of its own version, after a
/// reader of the newer one has routed (`docs/router-table-snapshots.md`, section 6.8): each version
/// holds the memo its writer gave it, so the older reader's route is neither computed again nor
/// taken from the newer version's memo. The write declares a key the route does not reach, and the
/// newer version's memo carries the route over, so no reader computes it at all after the first.
/// Turned red by one memo shared by every version whose inputs a reader of the newer version moves:
/// the older reader then computes a route it cannot keep.
#[test]
fn routing_table_sharing_snapshot_serves_a_reader_of_an_older_version_its_versions_routes() {
    const ROUTED: &str = "demo/data";
    let fwd = router_with_a_client(RoutingTableSharing::Snapshot);
    // The subscriber of the routed key is a face of its own: the writer declares on `FaceId(0)`
    // under the id every declaration here carries, which would replace a declaration of the face.
    let (subscriber, _subscriber_sink) = client(zid(0xB0));
    fwd.register(FaceId(2), &subscriber);
    bring(&fwd, FaceId(2), declare_sub(ROUTED));
    let (publisher, _publisher_sink) = client(zid(0xA0));
    fwd.register(FaceId(1), &publisher);
    let put = |fwd: &RouterForwarder| {
        let put =
            wz_session_core::push_build::build_push_literal(ROUTED, b"x").expect("build push");
        bring(fwd, FaceId(1), NetworkMessage::Push(Box::new(put)));
    };
    put(&fwd);
    assert_eq!(
        fwd.client_route_computes(),
        1,
        "the first Put computes its route"
    );

    let older = fwd.on_tables();
    let (returned_tx, returned) = mpsc::channel();
    let writer = declare_on_another_thread(&fwd, returned_tx);
    returned
        .recv_timeout(FINISHES_WITHIN)
        .expect("the writer returned while this thread held its read");
    writer.join().expect("the writer finishes");
    {
        let fwd = Arc::clone(&fwd);
        std::thread::spawn(move || put(&fwd))
            .join()
            .expect("a reader of the newer version routes");
    }
    assert_eq!(
        fwd.client_route_computes(),
        1,
        "the newer version's memo carried the route the write did not reach"
    );
    put(&fwd);
    assert!(
        !holds(&older.tables, KEY),
        "this thread still routes by the older version"
    );
    assert_eq!(
        fwd.client_route_computes(),
        1,
        "the older version's reader was served from its version's memo"
    );
}

/// Under `snapshot` a write that panics is not published: the version the readers load stays the
/// last whole one. Turned red by a commit point that publishes while the thread unwinds.
#[test]
fn routing_table_sharing_snapshot_does_not_publish_a_write_that_panicked() {
    let fwd = router_with_a_client(RoutingTableSharing::Snapshot);
    let before = fwd.on_tables().tables.keeps_draft_routes;
    let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut on = fwd.on_tables_mut();
        on.tables.keeps_draft_routes = !before;
        panic!("a writer of the tables fails in the middle of its write");
    }));
    assert!(unwound.is_err(), "the write panicked");
    assert_eq!(
        fwd.on_tables().tables.keeps_draft_routes,
        before,
        "the draft of the write that panicked was never published"
    );
    // The writers' lock was let go with the abandoned draft: the next write gets in.
    fwd.on_tables_mut().tables.keeps_draft_routes = !before;
    assert_eq!(fwd.on_tables().tables.keeps_draft_routes, !before);
}

/// The value is chosen before any face registers: the faces a router holds are not carried into
/// tables shared another way. Turned red by a `with_table_sharing` that accepts a router with
/// faces.
#[test]
#[should_panic(expected = "chosen before any face registers")]
fn routing_table_sharing_is_refused_once_a_face_has_registered() {
    let fwd = RouterForwarder::new(zid(0x01));
    let (actions, _sink) = client(zid(0xC0));
    fwd.register(FaceId(0), &actions);
    let _ = fwd.with_table_sharing(RoutingTableSharing::Snapshot);
}

/// The value the router is built with is the build's, and the one a test names replaces it.
#[test]
fn routing_table_sharing_is_the_builds_value_until_one_is_named() {
    let fwd = RouterForwarder::new(zid(0x01));
    assert_eq!(fwd.table_sharing(), RoutingTableSharing::default());
    for sharing in [RoutingTableSharing::Rwlock, RoutingTableSharing::Snapshot] {
        let fwd = RouterForwarder::new(zid(0x01)).with_table_sharing(sharing);
        assert_eq!(fwd.table_sharing(), sharing);
    }
}

/// The multicast ingress hands the subscribers of the node's own session what it routes once the
/// tables are let go, as a face's frame does (`docs/router-table-snapshots.md`, section 1): a
/// callback there may declare. Under `rwlock` a callback called inside the read guard that
/// declared waited for the write lock from inside its own read, and never came back. Turned red
/// by a multicast ingress that opens no delivery scope.
#[cfg(feature = "router-multicast-faces")]
#[test]
fn a_callback_of_the_nodes_own_subscriber_may_declare_while_the_group_ingress_routes_to_it() {
    use wz_session_core::sink::SampleRef;
    let fwd =
        Arc::new(RouterForwarder::new(zid(0x01)).with_table_sharing(RoutingTableSharing::Rwlock));
    fwd.tick();
    let (done, finished) = mpsc::channel::<()>();
    let done = std::sync::Mutex::new(done);
    let inner = Arc::clone(&fwd);
    fwd.register_local_subscriber(
        test_entity_id(),
        "demo/outer/**",
        Box::new(move |_sample: &SampleRef<'_>| {
            inner.register_local_subscriber(
                test_entity_id(),
                "demo/inner/**",
                Box::new(|_: &SampleRef<'_>| {}),
            );
            let _ = done.lock().unwrap().send(());
        }),
    );
    let routing = Arc::clone(&fwd);
    let routed = std::thread::spawn(move || {
        let push = wz_session_core::push_build::build_push_literal("demo/outer/x", b"1")
            .expect("build push");
        routing.route_mcast_ingress(Priority::DEFAULT, true, &push, None);
    });
    assert!(
        finished.recv_timeout(Duration::from_secs(5)).is_ok(),
        "the callback came back from declaring on the node that called it"
    );
    routed.join().expect("the route");
}

/// A writer that routes the client leg through its own draft, under either value: with the draft
/// memos off it computes the route each time it asks and keeps none, and the version it publishes
/// computes the route again for its first reader; with them on it computes the route once and the
/// published version serves it (`docs/router-table-snapshots.md`, section 6.9). Turned red by a
/// draft memo that keeps nothing, or by a publish that drops what the draft kept.
#[test]
fn routing_table_sharing_a_writer_keeps_the_routes_of_its_draft_when_the_draft_memos_are_on() {
    /// The faces of the client leg of `KEY` in `tables`, every keyexpr taken as declared.
    fn client_leg(tables: &Tables<TestFace, TestLocks>) -> Vec<FaceId> {
        let hat = tables.owner_broker(CLIENTS_REGION);
        let names = |_: &str| true;
        client_route(
            &hat.subs,
            &tables.keys,
            Cached {
                routes: &hat.client_routes,
                names_a_resource: &names,
            },
            KEY,
            false,
            |id| tables.faces.get(&id).map(|state| HeldFace::of(id, state)),
        )
        .iter()
        .map(|face| face.id)
        .collect()
    }
    for sharing in [RoutingTableSharing::Rwlock, RoutingTableSharing::Snapshot] {
        for drafts in [false, true] {
            let case = format!("{} draft_route_memos={drafts}", sharing.id());
            let fwd = RouterForwarder::new(zid(0x01))
                .with_table_sharing(sharing)
                .with_draft_route_memos(drafts);
            // The face the writer's subscription is held for: a route holds only faces the tables
            // hold.
            let (actions, _sink) = client(zid(0xC7));
            fwd.register(FaceId(7), &actions);
            let computes = fwd.client_route_computes();
            let (asked, computed) = fwd.tables.read().routes_asked_off_version();
            let mut write = fwd.tables.write();
            let (hat, keys) = write.owner_broker_mut(CLIENTS_REGION);
            hat.subs_mut().insert(keys, FaceId(7), 1, KEY, ());
            assert_eq!(client_leg(&write), [FaceId(7)], "{case}");
            assert_eq!(client_leg(&write), [FaceId(7)], "{case}");
            let (asked_now, computed_now) = write.routes_asked_off_version();
            assert_eq!(
                (asked_now - asked, computed_now - computed),
                (2, if drafts { 1 } else { 2 }),
                "{case}: the writer asked twice at its draft's inputs"
            );
            write.publish();
            let read = fwd.tables.read();
            assert_eq!(client_leg(&read), [FaceId(7)], "{case}");
            drop(read);
            assert_eq!(
                fwd.client_route_computes() - computes,
                if drafts { 1 } else { 3 },
                "{case}: the published version computes only what its draft did not keep"
            );
        }
    }
}

/// The holder through the router core's contract (`TablesHold`) is the cell the forwarder reads
/// and writes: it says the value it was made with, a published write is what every read after it
/// sees, and a write dropped unpublished is not seen under `snapshot`. Turned red by a contract
/// method that answers for another form of the cell or skips the publish.
fn the_holder_through_the_contract_is_the_cell(sharing: RoutingTableSharing) {
    use crate::tables_hold::{Publish, TablesHold};
    type Cell = TablesCell<TestFace, TestLocks>;
    let tables = Tables::clone(&RouterForwarder::new(zid(0x01)).tables.read());
    let cell = <Cell as TablesHold<Tables<TestFace, TestLocks>>>::new(tables, sharing);
    assert_eq!(TablesHold::sharing(&cell), sharing);
    let before = TablesHold::read(&cell).keeps_draft_routes;
    let mut write = TablesHold::write(&cell);
    write.keeps_draft_routes = !before;
    Publish::publish(write);
    assert_eq!(TablesHold::read(&cell).keeps_draft_routes, !before);
    assert_eq!(
        TablesHold::read_behind_a_writer_waiting(&cell, FINISHES_WITHIN).keeps_draft_routes,
        !before
    );
    let mut abandoned = TablesHold::write(&cell);
    abandoned.keeps_draft_routes = before;
    drop(abandoned);
    let seen = TablesHold::read(&cell).keeps_draft_routes;
    match sharing {
        RoutingTableSharing::Snapshot => {
            assert_eq!(seen, !before, "the draft was not published")
        }
        RoutingTableSharing::Rwlock => assert_eq!(seen, before, "the lock's write stays"),
    }
    drop(TablesHold::between_writes(&cell));
    TablesHold::synchronize(&cell);
    assert!(
        TablesHold::contention_text(&cell).starts_with("routing tables ("),
        "{}",
        TablesHold::contention_text(&cell)
    );
}

#[test]
fn routing_table_sharing_rwlock_holder_through_the_contract_is_the_cell() {
    the_holder_through_the_contract_is_the_cell(RoutingTableSharing::Rwlock);
}

#[test]
fn routing_table_sharing_snapshot_holder_through_the_contract_is_the_cell() {
    the_holder_through_the_contract_is_the_cell(RoutingTableSharing::Snapshot);
}
