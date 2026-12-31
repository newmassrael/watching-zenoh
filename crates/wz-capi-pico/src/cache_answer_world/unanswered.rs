// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What an advanced subscriber hears of a publisher that goes on putting while the history it was asked
//! for comes late or not at all, over the simulated world.

use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::advanced::{
    ze_advanced_subscriber_declare_background_sample_miss_listener, ze_advanced_subscriber_loan,
    ze_advanced_subscriber_move, ze_declare_advanced_subscriber, ze_owned_advanced_subscriber_t,
    ze_undeclare_advanced_subscriber, zext_advanced_subscriber_get_losses,
    zext_advanced_subscriber_losses_t,
};
use crate::sample_miss::{ze_miss_t, ze_moved_closure_miss_t, ze_owned_closure_miss_t};

const LATE: &CStr = c"demo/unanswered";
/// The samples the cache keeps from before the subscriber came.
const OLD: usize = 10;
/// The samples put once every get is over.
const AFTER: usize = 2;
/// The bytes of a sample, one message of the build's: the subscriber's own hold-back has room for two
/// hundred and some.
const LONG: usize = 3_900;
/// How many are put while the history is out: more than it has room for twice, and a few it holds.
const MANY: usize = 600;
const FEW: usize = 12;
/// What a simulated stream takes while its reader's node takes no step, the answer behind it.
const BEHIND: usize = 1;
const TIMEOUT_MS: u64 = 2_000;

/// What stands between the get of the history and its answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Before {
    /// Samples put before the get was read, in the queues of a link slower than its publisher.
    Queued,
    /// No answer: the publisher has no cache, and its program keeps each query it is asked.
    Kept,
}

/// A subscriber behind `before`, of a publisher whose samples are `numbered` and that puts so many (`put`)
/// meanwhile, asking for its history once more by its token where it `detects` publishers.
#[derive(Clone, Copy, Debug)]
struct Run {
    before: Before,
    numbered: bool,
    detects: bool,
    put: usize,
}

unsafe extern "C" fn on_miss(miss: *const ze_miss_t, context: *mut c_void) {
    let told = &*context.cast_const().cast::<AtomicUsize>();
    told.fetch_add((*miss).nb as usize, Ordering::SeqCst);
}

/// What a subscriber of `run` heard, by their numbers in the order they came; the most that waited
/// in it at once; and how many it says it lost, told and counted.
unsafe fn heard_behind(run: Run) -> (Vec<usize>, usize, usize) {
    let Run {
        before,
        numbered,
        detects,
        put,
    } = run;
    let world = World::moving(STEP_MS);
    let serving = world.listening();
    let (told, queries) = (AtomicUsize::new(0), Queries::default());

    let mut options: ze_advanced_publisher_options_t = core::mem::zeroed();
    ze_advanced_publisher_options_default(&mut options);
    options.cache.is_enabled = before != Before::Kept;
    options.cache.max_samples = OLD + put;
    options.cache.congestion_control = Z_CONGESTION_CONTROL_BLOCK;
    options.publisher_options.congestion_control = Z_CONGESTION_CONTROL_BLOCK;
    options.sample_miss_detection.is_enabled = numbered;
    options.publisher_detection = detects;
    let key = view(LATE);
    let mut publisher: ze_owned_advanced_publisher_t = core::mem::zeroed();
    let declared = ze_declare_advanced_publisher(
        z_session_loan(serving.place()),
        &mut publisher,
        z_view_keyexpr_loan(&key),
        &options,
    );
    assert_eq!(declared, Z_OK);
    (0..OLD).for_each(|at| assert_eq!(put_on(&publisher, at, LONG), Z_OK));
    let asking = world.dialling();
    let asked = view(c"demo/unanswered/@adv/**");
    if before == Before::Kept {
        let mut closure: z_owned_closure_query_t = core::mem::zeroed();
        let context = core::ptr::from_ref(&queries).cast_mut().cast();
        assert_eq!(
            z_closure_query(&mut closure, Some(keeps), None, context),
            Z_OK
        );
        let declared = z_declare_background_queryable(
            z_session_loan(serving.place()),
            z_view_keyexpr_loan(&asked),
            z_closure_query_move(&mut closure),
            core::ptr::null(),
        );
        assert_eq!(declared, Z_OK);
    }
    // The publisher knows of a subscriber before the history is asked for.
    take_in(&asking, LATE);
    world.turns_to_rest();

    let heard = Heard::default();
    let mut options: ze_advanced_subscriber_options_t = core::mem::zeroed();
    ze_advanced_subscriber_options_default(&mut options);
    options.history.is_enabled = true;
    options.history.detect_late_publishers = detects;
    options.query_timeout_ms = TIMEOUT_MS;
    let mut closure = z_moved_closure_sample_t {
        _this: z_owned_closure_sample_t {
            context: Arc::into_raw(Arc::clone(&heard)).cast_mut().cast(),
            call: Some(on_heard),
            drop: Some(on_heard_done),
        },
    };
    let mut subscriber: ze_owned_advanced_subscriber_t = core::mem::zeroed();
    let declared = ze_declare_advanced_subscriber(
        z_session_loan(asking.place()),
        &mut subscriber,
        z_view_keyexpr_loan(&key),
        &mut closure,
        &mut options,
    );
    assert_eq!(declared, Z_OK);
    let mut listener = ze_moved_closure_miss_t {
        _this: ze_owned_closure_miss_t {
            context: core::ptr::from_ref(&told).cast_mut().cast(),
            call: Some(on_miss),
            drop: None,
        },
    };
    let listens = ze_advanced_subscriber_declare_background_sample_miss_listener(
        ze_advanced_subscriber_loan(&subscriber),
        &mut listener,
    );
    assert_eq!(listens, Z_OK);

    let numbers = || -> Vec<usize> {
        let heard = heard.lock().expect("no test failed in it");
        (heard.iter())
            .map(|bytes| u64::from_le_bytes(bytes[..8].try_into().expect("eight bytes")) as usize)
            .collect()
    };
    let behind = if before == Before::Kept { 0 } else { BEHIND };
    if before == Before::Queued {
        (OLD..OLD + BEHIND)
            .for_each(|at| assert_eq!(put_on(&publisher, at, LONG), Z_OK, "CONTROL: {at}"));
    }
    world.turns_to_rest();
    let mut waited = 0;
    for at in OLD + behind..OLD + put {
        assert_eq!(put_on(&publisher, at, LONG), Z_OK, "{run:?}, {at}");
        world.turns_to_rest();
        let live = numbers().iter().filter(|&&of| of >= OLD).count();
        waited = waited.max(at + 1 - OLD - live);
    }
    let over = world.now_ms() + 3 * TIMEOUT_MS;
    let _ = world.turn_until(|| world.now_ms() > over);
    for at in OLD + put..OLD + put + AFTER {
        assert_eq!(put_on(&publisher, at, LONG), Z_OK, "{run:?}, {at}");
        world.turns_to_rest();
    }

    let mut losses = zext_advanced_subscriber_losses_t {
        struct_size: size_of::<zext_advanced_subscriber_losses_t>(),
        ..core::mem::zeroed()
    };
    let subscribed = ze_advanced_subscriber_loan(&subscriber);
    let read = zext_advanced_subscriber_get_losses(subscribed, &mut losses);
    assert_eq!(read, Z_OK);
    let lost = told.load(Ordering::SeqCst) + losses.unattributed as usize;
    let undeclared = ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut subscriber));
    assert_eq!(undeclared, Z_OK);
    for mut query in core::mem::take(&mut *queries.lock().expect("no test failed in it")) {
        z_query_drop(z_query_move(&mut query));
    }
    world.turns_to_rest();
    let moved = ze_advanced_publisher_move(&mut publisher);
    assert_eq!(ze_undeclare_advanced_publisher(moved), Z_OK);
    world.end([asking, serving]);
    (numbers(), waited, lost)
}

/// What a publisher puts while its history is out waits for the history where that only lies behind it,
/// in the queues of the link, and is heard whole and behind all of it. Where no answer comes, what is live
/// is heard whole and in order, waiting for no more than there is room for, and the history is told of as
/// lost, once however often it was asked for and whatever is put after it. Turned red by a wait that ends
/// with its get alone, or by one a few samples end, or by the number of a live sample taken for one that
/// tells of what was before the first (`SourceState::TELLS`).
#[test]
fn live_samples_wait_for_a_history_behind_them_and_for_no_answer_that_does_not_come() {
    let mut wrong = Vec::new();
    for (numbered, detects, put) in [
        (false, false, MANY),
        (true, false, MANY),
        (false, true, FEW),
        (true, true, FEW),
        (true, false, FEW),
        (true, true, MANY),
    ] {
        let every: Vec<usize> = (0..OLD + put + AFTER).collect();
        for (before, from, short) in [(Before::Queued, 0, 0), (Before::Kept, OLD, 1)] {
            let run = Run {
                before,
                numbered,
                detects,
                put,
            };
            // SAFETY: the handles are of that frame, over sessions of its world's.
            let (heard, waited, lost) = unsafe { heard_behind(run) };
            assert_eq!(heard, every[from..], "{run:?}");
            let bounded = before == Before::Queued || waited <= 1024 * 1024 / LONG;
            assert!(bounded, "{run:?}: {waited}");
            wrong.extend((lost != short).then(|| format!("{run:?}: {lost} not {short}")));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
