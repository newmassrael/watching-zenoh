// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Which face watches a router tells that a face came up or went, and in what order, under each
//! value of the `routing-table-sharing` policy. A watch is made between two writes of the tables,
//! so it is told the transitions of the writes after it and none of a write before it, whose
//! tables it reads; one thread tells at a time, so a watch is told the transitions in the order
//! the writes made them. Each test runs under both values, whatever value the build states.

use super::table_sharing_pair_tests::{client, zid};
use super::test_session::TestFace;
use super::test_session::TestRouter as RouterForwarder;
use super::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use wz_host_sync::model::{check, scope, switch_point};
use wz_host_sync::Mutex;

/// Both values of the policy.
const SHARINGS: [RoutingTableSharing; 2] =
    [RoutingTableSharing::Rwlock, RoutingTableSharing::Snapshot];

fn router(sharing: RoutingTableSharing) -> RouterForwarder {
    RouterForwarder::new(zid(0x01)).with_table_sharing(sharing)
}

/// The kinds a watch was told, in order.
type Told = Arc<Mutex<Vec<FaceEventKind>>>;

/// A watch that records the kind of each transition it is told.
fn recording() -> (FaceEventSink, Told) {
    let told = Told::default();
    let kept = Arc::clone(&told);
    let sink = FaceEventSink::of_arc(Arc::new(
        move |kind: FaceEventKind, _face: &FaceSnapshot| {
            kept.lock().push(kind);
        },
    ));
    (sink, told)
}

fn told(watch: &Told) -> Vec<FaceEventKind> {
    watch.lock().clone()
}

/// A watch made once the write that brought a face is published, before the write's transitions
/// are told, is not told the face came up: it reads tables that hold the face, so a history it
/// reads lists it. It is told the face went. The node's own face is told the tables changed in
/// that step of the write, and makes the watch there. This test fails (the late watch is told
/// `Up`) when a transition is told to every watch made by the time it is told.
#[test]
fn a_watch_made_once_a_write_is_published_is_not_told_the_face_it_brought_came_up() {
    for sharing in SHARINGS {
        let fwd = Arc::new(router(sharing));
        let (early, told_early) = recording();
        fwd.watch_faces(early);
        let late: Arc<OnceLock<Told>> = Arc::default();
        let made = Arc::clone(&late);
        let watched = Arc::downgrade(&fwd);
        fwd.attach_local_face(Arc::new(move |event: LocalFaceEvent| {
            let (LocalFaceEvent::Changed, Some(fwd)) = (&event, watched.upgrade()) else {
                return;
            };
            made.get_or_init(|| {
                let (sink, told) = recording();
                fwd.watch_faces(sink);
                told
            });
        }));
        fwd.watch_matching();
        let (actions, _sink) = client(zid(0xC0));
        fwd.register(FaceId(0), &actions);
        let told_late = late
            .get()
            .expect("the node's own face is told the write that brought the face");
        assert_eq!(
            fwd.face_snapshots().len(),
            1,
            "{sharing:?}: a read once the late watch is made lists the face"
        );
        assert_eq!(
            told(&told_early),
            [FaceEventKind::Up],
            "{sharing:?}: CONTROL: a watch made before the write is told the face came up"
        );
        assert!(
            told(told_late).is_empty(),
            "{sharing:?}: a watch made once the write was published was told the face came up: \
             {:?}",
            told(told_late)
        );
        fwd.deregister(FaceId(0));
        assert_eq!(told(&told_early), [FaceEventKind::Up, FaceEventKind::Down]);
        assert_eq!(
            told(told_late),
            [FaceEventKind::Down],
            "{sharing:?}: the late watch is told the face it read went"
        );
    }
}

/// A watch asked for while a write is under way is made once the write is published, and not in
/// the middle of it: it reads tables that hold the face the write brought, and is not told the
/// face came up. This thread holds the write open after it has queued the face's coming up, and
/// another asks for the watch. Turned red by a watch made while the write is under way: under
/// `snapshot` the history it reads then misses the face, and the coming up is told to nobody, as no
/// watch was made when the write queued it.
#[test]
fn a_watch_asked_for_during_a_write_is_made_after_it_and_reads_the_face_it_brought() {
    for sharing in SHARINGS {
        check(move || {
            let fwd = router(sharing);
            let (actions, _sink) = client(zid(0xC0));
            let made = AtomicBool::new(false);
            let mut held = fwd.on_tables_mut();
            held.register(
                FaceId(0),
                &TestFace::new(Arc::clone(&actions)),
                taken_over::Coming::New,
            );
            let (listed, told_late) = scope(|threads| {
                let watcher = threads.spawn(|| {
                    let (sink, told) = recording();
                    fwd.watch_faces(sink);
                    made.store(true, Ordering::Relaxed);
                    // What a listener that asks for the history reads once its watch is made.
                    (fwd.face_snapshots().len(), told)
                });
                // Until the watcher waits or ends: the clock of a run moves only then.
                wz_host_sync::sleep_ms(1);
                assert!(
                    !made.load(Ordering::Relaxed),
                    "{sharing:?}: the watch was made while a write was under way"
                );
                drop(held);
                watcher.join()
            });
            assert_eq!(
                listed, 1,
                "{sharing:?}: the watch reads the face the write brought"
            );
            assert!(
                told(&told_late).is_empty(),
                "{sharing:?}: a watch made after the write was told the face came up: {:?}",
                told(&told_late)
            );
            fwd.deregister(FaceId(0));
            assert_eq!(
                told(&told_late),
                [FaceEventKind::Down],
                "{sharing:?}: the watch is told the face it read went"
            );
        });
    }
}

/// A face that goes while its coming up is being told is told to each watch after it came up: the
/// thread that tells the coming up tells the going too. One thread brings the face and another
/// takes it down, under every schedule of the two, and under one of them the face had gone before
/// the first watch was done with being told it came up. Turned red by each write's thread telling
/// its own transitions: the second watch is then told `Down` before `Up`.
#[test]
fn a_face_that_goes_while_its_coming_up_is_told_is_told_it_went_after_it_came() {
    for sharing in SHARINGS {
        let went_meanwhile = Arc::new(AtomicBool::new(false));
        let seen = Arc::clone(&went_meanwhile);
        check(move || {
            let fwd = router(sharing);
            let telling = Arc::new(AtomicBool::new(false));
            let tells = Arc::clone(&telling);
            fwd.watch_faces(FaceEventSink::of_arc(Arc::new(
                move |kind: FaceEventKind, _face: &FaceSnapshot| {
                    if kind == FaceEventKind::Up {
                        tells.store(true, Ordering::Relaxed);
                        switch_point();
                        tells.store(false, Ordering::Relaxed);
                    }
                },
            )));
            let (second, told_second) = recording();
            fwd.watch_faces(second);
            let (actions, _sink) = client(zid(0xC0));
            scope(|threads| {
                threads.spawn(|| fwd.register(FaceId(0), &actions));
                fwd.deregister(FaceId(0));
                if telling.load(Ordering::Relaxed) && fwd.face_snapshots().is_empty() {
                    seen.store(true, Ordering::Relaxed);
                }
            });
            // The face is still up where this thread took it down before the other brought it.
            fwd.deregister(FaceId(0));
            assert_eq!(
                told(&told_second),
                [FaceEventKind::Up, FaceEventKind::Down],
                "{sharing:?}: the second watch is told the face came up, then that it went"
            );
        });
        assert!(
            went_meanwhile.load(Ordering::Relaxed),
            "{sharing:?}: CONTROL: under no schedule did the face go while its coming up was told"
        );
    }
}
