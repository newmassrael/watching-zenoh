// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The order of the session's lock and a face's: a read waits for the session's lock inside its
//! face's slot and its lend of the face's place, and the session's lock is held over a face only by
//! a try, never a wait (`wz_runtime_coop::sync::HoldRank`), which a debug build on `std`'s locks
//! fails at once. The one wait between them runs from a face to the session's lock, so no cycle
//! closes.

use wz_runtime_coop::sync::{FacePlace, Lend};

use super::sim::{each_seed, Sim};
use super::CatchAll;
use crate::form::SessionLock;

/// A face's place holding `value`, under the lock kind the engine's sessions are built with.
fn face_holding(value: u32) -> FacePlace<SessionLock, u32> {
    let place = FacePlace::empty();
    place.hold(value);
    place
}

/// The session's lock is taken inside a face's lend, by a take that waits and by a try alike, as
/// a read takes it with its face held, and is free once the lends are done. Turned red by a take
/// that refuses to run inside a face's lend.
#[test]
fn the_sessions_lock_is_taken_inside_a_faces_lend() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let place = face_holding(4);
        let looks = engine.peer_looks();
        assert_eq!(place.lend(|_| engine.peer_looks()), Some(looks));
        assert_eq!(
            place.try_lend(|_| engine.session_is_free()),
            Lend::Lent(true)
        );
        assert!(engine.session_is_free(), "the lends left the lock free");
    });
}

/// A face is tried under the session's lock, the way a step sends, and a wait on it there fails,
/// which leaves the lock held to the step and free after it. A build whose values all lie under
/// the session's one lock makes a face's lend no wait, so it runs there. Turned red by a check
/// that refuses a try under the session's lock, or one that lets a wait through (`CoreGuard`'s
/// mark), or fails a lend that cannot wait.
#[cfg(feature = "threads")]
#[test]
fn a_face_is_tried_and_not_waited_on_under_the_sessions_lock() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let place = face_holding(5);
        let mut tried = Lend::Empty;
        let mut waited = None;
        engine.holding_as_a_step(|| {
            tried = place.try_lend(|value| *value);
            waited = Some(
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    place.lend(|value| *value)
                }))
                .is_err(),
            );
        });
        assert_eq!(tried, Lend::Lent(5));
        assert_eq!(
        waited,
        Some(FacePlace::<SessionLock, u32>::WAITS),
        "a wait on a face under the session's lock fails where a face's lend waits and is marked"
    );
        assert!(engine.session_is_free(), "the step let the lock go");
        assert_eq!(
            place.lend(|value| *value),
            Some(5),
            "a wait with no lock held"
        );
    });
}

/// The session lock's column across two threads: a read holds a face's slot and waits for the
/// session's lock, which a step of the engine holds; the step's wait on the slot fails at once
/// rather than closing the cycle, whether the read holds the slot by then or not, after which the
/// read takes the session and lets the slot go. Every order of the two is searched. CONTROL: a
/// schedule in which the step's try found the slot held. Turned red, as a deadlock the search
/// finds, by a take of the session's lock that marks no rank (`Session::lock`), which lets the
/// step's wait through to wait on the read for ever, or by a try under it that waits.
#[cfg(all(feature = "threads", feature = "model"))]
#[test]
fn a_step_holding_the_session_fails_its_wait_on_a_slot_a_read_holds() {
    use super::sim::every_schedule;
    use crate::form::{lock_ranked, try_lock_ranked, PlacedLock, StateLock};
    use std::panic::{catch_unwind, AssertUnwindSafe};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use wz_host_sync::model::scope;
    use wz_runtime_coop::sync::HoldRank;

    let found_held = Arc::new(AtomicUsize::new(0));
    let seen_held = Arc::clone(&found_held);
    every_schedule(move |sim| {
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config());
        let slot = PlacedLock::new(0_u32);
        let slot_lock: &StateLock<u32> = &slot;
        let session = &*engine;
        let mut waited = None;
        scope(|threads| {
            let read = threads.spawn(|| {
                let held = lock_ranked(slot_lock, HoldRank::ReadSlot);
                let _ = session.peer_looks();
                drop(held);
            });
            engine.holding_as_a_step(|| {
                if try_lock_ranked(slot_lock, HoldRank::ReadSlot).is_none() {
                    seen_held.fetch_add(1, Ordering::SeqCst);
                }
                waited = Some(
                    catch_unwind(AssertUnwindSafe(|| {
                        drop(lock_ranked(slot_lock, HoldRank::ReadSlot));
                    }))
                    .is_err(),
                );
            });
            read.join();
        });
        assert_eq!(
            waited,
            Some(true),
            "a wait on the slot under the session's lock fails before it waits"
        );
        assert!(
            engine.session_is_free(),
            "the step and the read let the lock go"
        );
        assert!(
            try_lock_ranked(slot_lock, HoldRank::ReadSlot).is_some(),
            "the read let its slot go"
        );
    });
    assert!(
        found_held.load(Ordering::SeqCst) > 0,
        "CONTROL: a schedule in which the step found the slot held by the read"
    );
}
