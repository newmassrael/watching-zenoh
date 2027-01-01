// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The last value of a publisher, which no value after it tells of: the heartbeat alone does, and with
//! many publishers on a link with room for few puts each heartbeat has to come to its turn. Over the
//! simulated world, with no put behind the last.

use super::*;
use crate::advanced::{
    ze_advanced_publisher_heartbeat_mode_t,
    ze_advanced_subscriber_declare_background_sample_miss_listener, ze_advanced_subscriber_loan,
    ze_advanced_subscriber_move, ze_declare_advanced_subscriber, ze_owned_advanced_subscriber_t,
    ze_undeclare_advanced_subscriber, ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_PERIODIC,
    ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_SPORADIC,
};
use crate::sample_miss::{ze_miss_t, ze_moved_closure_miss_t, ze_owned_closure_miss_t};

/// The period of the heartbeats of a run.
const PERIOD_MS: u64 = 200;
/// For how long the subscriber's program takes nothing.
const STOPPED_MS: u64 = 3_000;

/// One run of [`ends_of`].
#[derive(Clone, Copy, Debug)]
struct Ends {
    /// How many publishers of one session put, a key for each.
    publishers: usize,
    heartbeat: ze_advanced_publisher_heartbeat_mode_t,
    /// How many of its last values each keeps, for a subscriber that missed them to ask for.
    keeps: usize,
    /// Whether another subscriber's program takes nothing to the end of the run.
    beside_a_stopped: bool,
}

/// What came of one run.
#[derive(Debug, PartialEq, Eq)]
struct Came {
    /// The values heard, each once, those heard again, and those told as missed.
    heard: usize,
    twice: usize,
    told: u32,
}

unsafe extern "C" fn on_miss(miss: *const ze_miss_t, context: *mut c_void) {
    let told = &*context.cast_const().cast::<Mutex<u32>>();
    *told.lock().expect("no test failed in it") += (*miss).nb;
}

unsafe extern "C" fn on_miss_done(context: *mut c_void) {
    drop(Arc::from_raw(context.cast_const().cast::<Mutex<u32>>()));
}

/// A subscriber of `node` to every publisher's key that recovers what it missed, what it heard and
/// how many it was told it missed.
unsafe fn recovers(node: &Node) -> (ze_owned_advanced_subscriber_t, Heard, Arc<Mutex<u32>>) {
    let (heard, told) = (Heard::default(), Arc::<Mutex<u32>>::default());
    let mut options: ze_advanced_subscriber_options_t = core::mem::zeroed();
    ze_advanced_subscriber_options_default(&mut options);
    options.recovery.is_enabled = true;
    options.recovery.last_sample_miss_detection.is_enabled = true;
    let mut closure = z_moved_closure_sample_t {
        _this: z_owned_closure_sample_t {
            context: Arc::into_raw(Arc::clone(&heard)).cast_mut().cast(),
            call: Some(on_heard),
            drop: Some(on_heard_done),
        },
    };
    let key = view(c"demo/last/*");
    let mut subscriber: ze_owned_advanced_subscriber_t = core::mem::zeroed();
    let declared = ze_declare_advanced_subscriber(
        z_session_loan(node.place()),
        &mut subscriber,
        z_view_keyexpr_loan(&key),
        &mut closure,
        &mut options,
    );
    assert_eq!(declared, Z_OK);
    let mut listener = ze_moved_closure_miss_t {
        _this: ze_owned_closure_miss_t {
            context: Arc::into_raw(Arc::clone(&told)).cast_mut().cast(),
            call: Some(on_miss),
            drop: Some(on_miss_done),
        },
    };
    let listens = ze_advanced_subscriber_declare_background_sample_miss_listener(
        ze_advanced_subscriber_loan(&subscriber),
        &mut listener,
    );
    assert_eq!(listens, Z_OK);
    (subscriber, heard, told)
}

/// A publisher of `of` on the `nth` key.
unsafe fn publisher(of: &Ends, serving: &Node, nth: usize) -> ze_owned_advanced_publisher_t {
    let name = std::ffi::CString::new(format!("demo/last/{nth}")).expect("no byte of it is 0");
    let key = view(&name);
    let mut options: ze_advanced_publisher_options_t = core::mem::zeroed();
    ze_advanced_publisher_options_default(&mut options);
    options.cache.is_enabled = true;
    options.cache.max_samples = of.keeps;
    options.sample_miss_detection.is_enabled = true;
    options.sample_miss_detection.heartbeat_mode = of.heartbeat;
    options.sample_miss_detection.heartbeat_period_ms = PERIOD_MS;
    let mut publisher: ze_owned_advanced_publisher_t = core::mem::zeroed();
    let declared = ze_declare_advanced_publisher(
        z_session_loan(serving.place()),
        &mut publisher,
        z_view_keyexpr_loan(&key),
        &options,
    );
    assert_eq!(declared, Z_OK);
    publisher
}

/// Every publisher of `of` puts a value the subscriber hears, then two while its program takes nothing,
/// and no more: what came of the three of each once the program has taken all for longer than each
/// heartbeat waits for its turn, and how many sends of the publishers' session the last second took.
unsafe fn ends_of(of: Ends) -> (Came, usize) {
    let world = World::moving(STEP_MS);
    told_of_drops_next_open(&world);
    let serving = world.listening();
    let asking = world.dialling();
    let stopped = of.beside_a_stopped.then(|| world.dialling());
    world.turns_to_rest();
    let (mut subscriber, heard, told) = recovers(&asking);
    let mut beside = stopped.as_ref().map(|node| recovers(node));
    // The last rest of the run: from the first publisher on, a heartbeat may be due at every pass.
    world.turns_to_rest();
    let publishers: Vec<_> = (0..of.publishers)
        .map(|nth| publisher(&of, &serving, nth))
        .collect();
    let besides = beside.as_ref().map(|(_, heard, _)| Arc::clone(heard));
    let has_heard =
        |heard: &Heard, values: usize| heard.lock().expect("no test failed in it").len() >= values;
    let hears = || [Some(&asking), stopped.as_ref()].into_iter().flatten();
    // Heard by each, whose link has room for the next put again.
    let all_heard = |values: usize| {
        has_heard(&heard, values)
            && (besides.iter()).all(|heard| has_heard(heard, values))
            && world.has_reached(&serving, hears())
    };
    world.turns_until("the publishers to be told of", || all_heard(0));
    let put = |nth: usize| put_on(&publishers[nth % of.publishers], nth, BYTES);
    for nth in 0..of.publishers {
        assert_eq!(put(nth), Z_OK, "{of:?}");
        world.turns_until("CONTROL: each value heard before", || all_heard(nth + 1));
    }

    let stands_ms = |for_ms: u64| {
        let from_ms = world.now_ms();
        while world.now_ms() - from_ms < for_ms {
            world.turn();
            world.advance_ms(20);
        }
    };
    for node in hears() {
        world.stop_reading(node, 0);
    }
    let every = 3 * of.publishers;
    let refused = (of.publishers..every)
        .filter(|nth| put(*nth) != Z_OK)
        .count();
    assert!(refused > 0, "CONTROL: {of:?}: the link had room for each");
    stands_ms(STOPPED_MS);
    world.reads_again(&asking);
    stands_ms(PERIOD_MS * 10);
    let sent = world.sends_of(&serving);
    stands_ms(1_000);
    let sends = world.sends_of(&serving) - sent;

    let nths: Vec<usize> = (heard.lock().expect("no test failed in it").iter())
        .map(|bytes| u64::from_le_bytes(bytes[..8].try_into().expect("eight bytes")) as usize)
        .collect();
    let times = |nth: usize| nths.iter().filter(|&&of| of == nth).count();
    let came = Came {
        heard: (0..every).filter(|nth| times(*nth) != 0).count(),
        twice: (0..every).map(|nth| times(nth).saturating_sub(1)).sum(),
        told: *told.lock().expect("no test failed in it"),
    };
    world.read_again();
    if let Some(heard) = &besides {
        world.turns_until("the other link's values, once it has room", || {
            has_heard(heard, every)
        });
    }
    let undeclared = |of: &mut ze_owned_advanced_subscriber_t| {
        ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(of))
    };
    assert_eq!(undeclared(&mut subscriber), Z_OK);
    if let Some((subscriber, ..)) = &mut beside {
        assert_eq!(undeclared(subscriber), Z_OK);
    }
    for mut publisher in publishers {
        let moved = ze_advanced_publisher_move(&mut publisher);
        assert_eq!(ze_undeclare_advanced_publisher(moved), Z_OK);
    }
    let nodes = [Some(asking), stopped, Some(serving)];
    world.end(nodes.into_iter().flatten());
    (came, sends)
}

/// Each form of a heartbeat, of few publishers and of more than a link has room for.
fn forms(keeps: usize, beside_a_stopped: bool) -> impl Iterator<Item = Ends> {
    [1, 4, 8].into_iter().flat_map(move |publishers| {
        [
            ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_PERIODIC,
            ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_SPORADIC,
        ]
        .map(|heartbeat| Ends {
            publishers,
            heartbeat,
            keeps,
            beside_a_stopped,
        })
    })
}

/// The values a link had no room for, with none put after them, are heard once it has room again, by the
/// heartbeat of every publisher, whichever of the two it sends and however many of them the link has no
/// room for at once. Turned red by a heartbeat a full link refused that is not said again as the link has
/// room, which with one period for all is the same publisher's each time, or by a sporadic one counted as
/// sent though no link took it, which is never said again.
#[test]
fn the_last_values_a_full_link_refused_are_heard_once_it_has_room() {
    let mut wrong = Vec::new();
    for of in forms(3, false) {
        // SAFETY: the handles are of that frame, over sessions of its world's.
        let (came, _) = unsafe { ends_of(of) };
        let whole = Came {
            heard: 3 * of.publishers,
            twice: 0,
            told: 0,
        };
        if came != whole {
            wrong.push(format!("{of:?}: {came:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Where a publisher keeps its last value alone, that one is heard and the subscriber is told how many
/// it missed before it: each value was heard or is told as missed. Turned red as the values that are kept
/// are.
#[test]
fn the_last_values_a_full_link_refused_are_told_as_missed_where_they_are_not_kept() {
    let mut wrong = Vec::new();
    for of in forms(1, false) {
        // SAFETY: the handles are of that frame, over sessions of its world's.
        let (came, _) = unsafe { ends_of(of) };
        let accounted = came.heard + came.told as usize;
        if (accounted, came.twice) != (3 * of.publishers, 0) || came.told == 0 {
            wrong.push(format!("{of:?}: {came:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A link that never has room again keeps no other link's heartbeats from it, and none is made again and
/// again for it: what the publishers' session sends in a second once the other link was told all is a
/// heartbeat a period of each at most, and the session's own. Turned red by what one link is owed paid on
/// every link, or asked after by the clock.
#[test]
fn a_link_that_never_has_room_keeps_no_other_from_its_heartbeats() {
    let mut wrong = Vec::new();
    for of in forms(3, true) {
        // SAFETY: the handles are of that frame, over sessions of its world's.
        let (came, sends) = unsafe { ends_of(of) };
        let whole = Came {
            heard: 3 * of.publishers,
            twice: 0,
            told: 0,
        };
        let periods = 1_000 / PERIOD_MS as usize + 1;
        if came != whole || sends > periods * of.publishers + 4 {
            wrong.push(format!("{of:?}: {came:?}, {sends} sends"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
