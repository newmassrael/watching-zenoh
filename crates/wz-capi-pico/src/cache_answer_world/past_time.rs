// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The history of an advanced subscriber that takes longer to come than the subscriber's
//! `query_timeout_ms`, or that the end of its link cuts, over the simulated world: every value is
//! heard once, for as long as they keep coming.

use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::advanced::{
    ze_advanced_subscriber_declare_background_sample_miss_listener, ze_advanced_subscriber_loan,
    ze_advanced_subscriber_move, ze_declare_advanced_subscriber, ze_owned_advanced_subscriber_t,
    ze_undeclare_advanced_subscriber, zext_advanced_subscriber_get_losses,
    zext_advanced_subscriber_losses_t,
};
use crate::pubsub::{z_timestamp_new, z_timestamp_t};
use crate::query::{
    z_query_reply, z_query_reply_err, z_query_reply_options_default, z_query_reply_options_t,
};
use crate::sample_miss::{ze_miss_t, ze_moved_closure_miss_t, ze_owned_closure_miss_t};
use crate::sim_world::Fault;

/// The keys of the publishers of a run, all of one session.
const KEYS: [&CStr; 4] = [
    c"demo/late/0",
    c"demo/late/1",
    c"demo/late/2",
    c"demo/late/3",
];

/// One run of [`heard_of`].
#[derive(Clone, Copy, Debug)]
struct Late {
    /// How many publishers of one session keep the history, a key for each.
    publishers: usize,
    /// Whether they put on the first key, all of them.
    one_key: bool,
    /// Whether they number their samples, and so tell a heartbeat.
    numbered: bool,
    /// Whether the subscriber recovers what it missed.
    recovers: bool,
    /// Whether it asks each publisher as it is told of it, beside every one's history.
    detects: bool,
    /// How many samples each keeps, and the bytes of one.
    kept: usize,
    bytes: usize,
    /// The bytes a link takes in one pass of the world, so a history takes many.
    takes: usize,
    /// The subscriber's `query_timeout_ms`.
    timeout_ms: u64,
    /// The link ends each time the world was turned so many times more.
    cuts: &'static [usize],
    /// The subscriber's program takes nothing more after so many turns, until it gave the history up,
    /// and each publisher puts a sample more then.
    stops: Option<usize>,
    /// How many more samples each puts while the history comes, one for each few turns.
    live: usize,
}

impl Late {
    const PLAIN: Self = Self {
        publishers: 1,
        one_key: false,
        numbered: false,
        recovers: false,
        detects: false,
        kept: 12,
        bytes: 4_000,
        takes: 500,
        timeout_ms: 300,
        cuts: &[],
        stops: None,
        live: 0,
    };
}

/// What came of one run.
#[derive(Debug, Default, PartialEq, Eq)]
struct Came {
    /// The values heard by nobody, and those heard more than once.
    missing: usize,
    twice: usize,
    /// Those heard after a later one of their publisher.
    back: usize,
    /// The values told as missed, and those counted as lost that none is told of.
    told: u32,
    lost: u64,
}

unsafe extern "C" fn on_miss(miss: *const ze_miss_t, context: *mut c_void) {
    let told = &*context.cast_const().cast::<Mutex<u32>>();
    *told.lock().expect("no test failed in it") += (*miss).nb;
}

unsafe extern "C" fn on_miss_done(context: *mut c_void) {
    drop(Arc::from_raw(context.cast_const().cast::<Mutex<u32>>()));
}

/// A publisher of `of` on `key`, its cache with room for all it is to put.
unsafe fn publisher(of: &Late, serving: &Node, key: &CStr) -> ze_owned_advanced_publisher_t {
    let key = view(key);
    let mut options: ze_advanced_publisher_options_t = core::mem::zeroed();
    ze_advanced_publisher_options_default(&mut options);
    options.cache.is_enabled = true;
    options.cache.max_samples = of.kept + of.live + usize::from(of.stops.is_some());
    options.cache.congestion_control = Z_CONGESTION_CONTROL_BLOCK;
    options.publisher_detection = true;
    if of.numbered {
        options.sample_miss_detection.is_enabled = true;
        options.sample_miss_detection.heartbeat_mode =
            crate::advanced::ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_PERIODIC;
        options.sample_miss_detection.heartbeat_period_ms = 100;
    }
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

/// The values of every publisher of `of`, put in turn before a subscriber of all of them comes, which
/// asks for their history over a link that takes few bytes at once: what became of each once nothing
/// more came for longer than the subscriber waits.
unsafe fn heard_of(of: Late) -> Came {
    let world = World::moving(STEP_MS);
    let serving = world.listening();
    let publishers: Vec<_> = KEYS[..of.publishers]
        .iter()
        .map(|&key| if of.one_key { KEYS[0] } else { key })
        .map(|key| publisher(&of, &serving, key))
        .collect();
    let put = |nth: usize| put_on(&publishers[nth % of.publishers], nth, of.bytes) == Z_OK;
    assert!((0..of.kept * of.publishers).all(put), "kept, no one there");
    let asking = world.dialling();
    world.turns_to_rest();
    world.cap_sends(of.takes);

    let heard = Heard::default();
    let told: Arc<Mutex<u32>> = Arc::default();
    let mut options: ze_advanced_subscriber_options_t = core::mem::zeroed();
    ze_advanced_subscriber_options_default(&mut options);
    options.history.is_enabled = true;
    options.history.detect_late_publishers = of.detects;
    options.query_timeout_ms = of.timeout_ms;
    if of.recovers {
        options.recovery.is_enabled = true;
        options.recovery.last_sample_miss_detection.is_enabled = true;
    }
    let mut closure = z_moved_closure_sample_t {
        _this: z_owned_closure_sample_t {
            context: Arc::into_raw(Arc::clone(&heard)).cast_mut().cast(),
            call: Some(on_heard),
            drop: Some(on_heard_done),
        },
    };
    let key = view(c"demo/late/*");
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

    let count = || heard.lock().expect("no test failed in it").len();
    for &turns in of.cuts {
        (0..turns).for_each(|_| world.turn());
        world.fault(&asking, Fault::Reset);
    }
    if let Some(turns) = of.stops {
        (0..turns).for_each(|_| world.turn());
        world.cap_sends(0);
        let over = world.now_ms() + 4 * of.timeout_ms;
        let _ = world.turn_until(|| world.now_ms() > over);
        world.take_sends_whole();
        world.turns_to_rest();
    }
    let (mut next, mut refused) = (of.kept * of.publishers, Vec::new());
    let live = of.live + usize::from(of.stops.is_some());
    let every = (of.kept + live) * of.publishers;
    // The world rests until something is due, so a silence so long is the end of all that waits.
    let mut quiet_from = (count(), world.now_ms());
    // What is held back is heard only as its history ends, which every byte of it comes before.
    let passes = 2 * every * of.bytes / of.takes;
    let quiet_ms = 2 * of.timeout_ms.max(1_000) + 20 * passes as u64;
    while world.now_ms() - quiet_from.1 <= quiet_ms {
        if next < every {
            // One its link had no room for went to nobody, but its cache keeps it.
            if !put(next) {
                refused.push(next);
            }
            next += 1;
            (0..4).for_each(|_| world.turn());
            quiet_from = (count(), world.now_ms());
            continue;
        }
        let _ = world
            .turn_until(|| count() != quiet_from.0 || world.now_ms() - quiet_from.1 > quiet_ms);
        if count() != quiet_from.0 {
            quiet_from = (count(), world.now_ms());
        }
    }

    let mut losses = zext_advanced_subscriber_losses_t {
        struct_size: size_of::<zext_advanced_subscriber_losses_t>(),
        ..core::mem::zeroed()
    };
    let subscribed = ze_advanced_subscriber_loan(&subscriber);
    let asked = zext_advanced_subscriber_get_losses(subscribed, &mut losses);
    assert_eq!(asked, Z_OK);
    let nths: Vec<usize> = (heard.lock().expect("no test failed in it").iter())
        .map(|bytes| {
            let nth = u64::from_le_bytes(bytes[..8].try_into().expect("eight bytes")) as usize;
            assert_eq!(*bytes, sample_of(nth, of.bytes), "a value as it was put");
            nth
        })
        .collect();
    let times = |nth: usize| nths.iter().filter(|&&of| of == nth).count();
    let back = (0..of.publishers)
        .map(|publisher| {
            let own: Vec<_> = (nths.iter())
                .filter(|&&nth| nth % of.publishers == publisher)
                .collect();
            own.windows(2).filter(|two| two[0] > two[1]).count()
        })
        .sum();
    let came = Came {
        missing: (0..every)
            .filter(|nth| times(*nth) == 0 && (of.recovers || !refused.contains(nth)))
            .count(),
        twice: (0..every).map(|nth| times(nth).saturating_sub(1)).sum(),
        back,
        told: *told.lock().expect("no test failed in it"),
        lost: losses.unattributed,
    };
    world.take_sends_whole();
    world.turns_to_rest();
    let undeclared = ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut subscriber));
    assert_eq!(undeclared, Z_OK);
    for mut publisher in publishers {
        let moved = ze_advanced_publisher_move(&mut publisher);
        assert_eq!(ze_undeclare_advanced_publisher(moved), Z_OK);
    }
    world.end([asking, serving]);
    came
}

/// Every one of `runs` hears each value once, in its publisher's order, with nothing told as missed.
fn each_is_whole(runs: impl IntoIterator<Item = Late>) {
    let wrong: Vec<String> = runs
        .into_iter()
        .filter_map(|of| {
            // SAFETY: the handles are of that frame, over sessions of its world's.
            let came = unsafe { heard_of(of) };
            (came != Came::default()).then(|| format!("{of:?}: {came:?}"))
        })
        .collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// `of` with one publisher, two and four, that number their samples or not, and a subscriber that
/// recovers or not.
fn forms(of: Late) -> impl Iterator<Item = Late> {
    [1, 2, 4].into_iter().flat_map(move |publishers| {
        [(false, false), (true, false), (true, true)].map(|(numbered, recovers)| Late {
            publishers,
            numbered,
            recovers,
            ..of
        })
    })
}

/// A history whose answer takes many times the subscriber's timeout to come is heard whole. The
/// CONTROL is a timeout longer than all of it. Turned red by a get that ends so long after it was
/// asked, whatever still comes of it.
#[test]
fn a_history_longer_than_its_timeout_is_heard_whole() {
    each_is_whole(forms(Late {
        timeout_ms: 60_000,
        ..Late::PLAIN
    }));
    each_is_whole(forms(Late::PLAIN));
}

/// The history a subscriber asks of each publisher it is told of waits behind every one's, which the
/// one link brings first: nothing is given up while that comes.
#[test]
fn a_history_behind_another_on_its_link_is_waited_for() {
    each_is_whole(forms(Late {
        detects: true,
        ..Late::PLAIN
    }));
}

/// A history the end of its link cuts, once or twice, goes on by the next, whichever publisher's
/// answer it cut. Turned red by what the publishers of one session answered handed on as the link
/// ends, the older samples of the others left behind it.
#[test]
fn a_history_its_link_cut_goes_on_by_the_next() {
    for cuts in [&[60][..], &[120], &[220], &[340], &[40, 60], &[140, 120]] {
        // Past the end of the history a cut is of nothing.
        let within = |of: &Late| cuts.iter().sum::<usize>() < 8 * of.kept * of.publishers;
        each_is_whole(
            forms(Late {
                timeout_ms: 10_000,
                cuts,
                ..Late::PLAIN
            })
            .filter(within),
        );
    }
}

/// Both, of more samples than the subscriber has room to hold back. The samples of publishers that
/// number them go on as they come, and are held back for no room.
#[test]
fn a_history_longer_than_the_hold_back_is_heard_whole() {
    /// Of two publishers, over a mebibyte.
    const KEPT: usize = 140;
    for (cuts, timeout_ms) in [
        (&[180][..], 10_000),
        (&[320], 10_000),
        (&[180, 160], 10_000),
        (&[], 300),
    ] {
        each_is_whole([2, 4].map(|publishers| Late {
            publishers,
            kept: KEPT,
            takes: 4_000,
            timeout_ms,
            cuts,
            ..Late::PLAIN
        }));
    }
}

/// The publishers of one session on one key, whose samples have no number, are each heard whole though
/// their histories are longer than the hold-back, are asked for twice at once, every one's and each
/// publisher's as it is told of, and are cut. Turned red by a cache whose answers do not say whose they
/// are, or by a sample taken for one another publisher's answer brought.
#[test]
fn the_histories_of_publishers_of_one_key_are_heard_whole() {
    each_is_whole([2, 3].into_iter().flat_map(|publishers| {
        [(true, &[][..]), (false, &[180]), (true, &[320])].map(|(detects, cuts)| Late {
            publishers,
            one_key: true,
            detects,
            cuts,
            kept: 140,
            takes: 4_000,
            timeout_ms: 10_000,
            ..Late::PLAIN
        })
    }));
}

/// What a recovery asks for comes whole however much of the subscriber's timeout it takes: the samples
/// its link had no room for as they were put.
#[test]
fn a_recovery_longer_than_its_timeout_is_heard_whole() {
    each_is_whole([1, 2].map(|publishers| Late {
        publishers,
        numbered: true,
        recovers: true,
        live: 30,
        timeout_ms: 600,
        ..Late::PLAIN
    }));
}

/// A program's own get is over at its timeout, however much of its answer is still to come.
#[test]
fn a_programs_get_is_over_at_its_timeout() {
    const TIMEOUT_MS: u64 = 300;
    // SAFETY: the handles are of this frame, over sessions of the world's, let go of below.
    unsafe {
        let world = World::moving(STEP_MS);
        let serving = world.listening();
        let cache = Cache::full(Caches::Advanced, &world, &serving);
        let asking = world.dialling();
        world.turns_to_rest();
        world.cap_sends(Late::PLAIN.takes);
        let (handed, from_ms) = (ask_for(&asking, TIMEOUT_MS), world.now_ms());
        let told = || handed.lock().expect("no test failed in it").clone();
        assert!(world.turn_until(|| told().done));
        let (told, took_ms) = (told(), world.now_ms() - from_ms);
        assert!((1..KEPT).contains(&told.samples.len()), "CONTROL: {told:?}");
        assert!(
            (TIMEOUT_MS..2 * TIMEOUT_MS).contains(&took_ms),
            "{took_ms} ms"
        );
        world.take_sends_whole();
        world.turns_to_rest();
        cache.let_go();
        world.end([asking, serving]);
    }
}

/// The history of publishers that go on putting ends, and the values put meanwhile follow it.
#[test]
fn a_history_ends_while_its_publishers_put() {
    each_is_whole(forms(Late {
        live: 6,
        timeout_ms: 600,
        ..Late::PLAIN
    }));
}

/// A history that stops half way is given up once nothing more came for the subscriber's timeout: what
/// came of it is heard, and it is counted once, however many gets asked for it. The numbers of a
/// publisher that has them tell what it left out instead, once, by its next sample. Turned red by a
/// history given up with no word, or by one counted for each get, or beside its misses.
#[test]
fn a_history_that_stops_is_told_once() {
    for (numbered, detects) in [(false, false), (false, true), (true, false), (true, true)] {
        let of = Late {
            numbered,
            detects,
            stops: Some(60),
            ..Late::PLAIN
        };
        // SAFETY: the handles are of that frame, over sessions of its world's.
        let came = unsafe { heard_of(of) };
        assert!(
            (1..of.kept).contains(&came.missing),
            "CONTROL: {of:?}: {came:?}"
        );
        let (told, lost) = if numbered {
            (came.missing as u32, 0)
        } else {
            (0, 1)
        };
        assert_eq!((came.told, came.lost), (told, lost), "{of:?}: {came:?}");
        assert_eq!((came.twice, came.back), (0, 0), "{of:?}");
    }
}

/// A node that answers for a history, each query with the first of its values and an error after it: it
/// has the rest, and gives it from the second query on where it `heals`.
struct Faulty {
    heals: bool,
    asked: AtomicUsize,
    /// The times of its three values.
    stamps: [z_timestamp_t; 3],
}

unsafe extern "C" fn answers_faulty(query: *const z_loaned_query_t, context: *mut c_void) {
    const FAULTY: &CStr = c"demo/faulty";
    let faulty = &*context.cast_const().cast::<Faulty>();
    let whole = faulty.asked.fetch_add(1, Ordering::SeqCst) != 0 && faulty.heals;
    let bytes = |of: &[u8]| {
        let mut payload: z_owned_bytes_t = core::mem::zeroed();
        assert_eq!(
            z_bytes_copy_from_buf(&mut payload, of.as_ptr(), of.len()),
            Z_OK
        );
        payload
    };
    let given = if whole { 3 } else { 1 };
    for (value, stamp) in (1..).zip(&faulty.stamps[..given]) {
        let mut stamp = *stamp;
        let mut options: z_query_reply_options_t = core::mem::zeroed();
        z_query_reply_options_default(&mut options);
        options.timestamp = &mut stamp;
        let (key, mut payload) = (view(FAULTY), bytes(&[value]));
        let replied = z_query_reply(
            query,
            z_view_keyexpr_loan(&key),
            z_bytes_move(&mut payload),
            &options,
        );
        assert_eq!(replied, Z_OK);
    }
    if !whole {
        let mut payload = bytes(b"no more of it");
        let replied = z_query_reply_err(query, z_bytes_move(&mut payload), core::ptr::null());
        assert_eq!(replied, Z_OK);
    }
}

/// A history one of whose answerers says an error is not whole, though every query of it ends: it is
/// asked for once more, each value heard once and in order, and given up, counted once, where that
/// answer is the same again. Turned red by an error that is nothing to the subscriber
/// (`PicoReply::hand`), or by a history asked for on and on, or given up with no word.
#[test]
fn a_history_an_answerer_says_an_error_of_is_not_whole() {
    for heals in [true, false] {
        // SAFETY: the handles are of this frame, over sessions of the world's, let go of below; what the
        // queryable lends outlives the world's end.
        unsafe {
            let world = World::moving(STEP_MS);
            let serving = world.listening();
            let mut now: z_timestamp_t = core::mem::zeroed();
            let stamped = z_timestamp_new(&mut now, z_session_loan(serving.place()));
            assert_eq!(stamped, Z_OK);
            let faulty = Box::new(Faulty {
                heals,
                asked: AtomicUsize::new(0),
                stamps: [3, 2, 1].map(|before: u64| z_timestamp_t {
                    time: now.time - (before << 32),
                    ..now
                }),
            });
            let mut closure: z_owned_closure_query_t = core::mem::zeroed();
            let context = core::ptr::from_ref(&*faulty).cast_mut().cast();
            let made = z_closure_query(&mut closure, Some(answers_faulty), None, context);
            assert_eq!(made, Z_OK);
            let key = view(c"demo/faulty/@adv/**");
            let declared = z_declare_background_queryable(
                z_session_loan(serving.place()),
                z_view_keyexpr_loan(&key),
                z_closure_query_move(&mut closure),
                core::ptr::null(),
            );
            assert_eq!(declared, Z_OK);
            let asking = world.dialling();
            world.turns_to_rest();

            let heard = Heard::default();
            let mut options: ze_advanced_subscriber_options_t = core::mem::zeroed();
            ze_advanced_subscriber_options_default(&mut options);
            options.history.is_enabled = true;
            let mut closure = z_moved_closure_sample_t {
                _this: z_owned_closure_sample_t {
                    context: Arc::into_raw(Arc::clone(&heard)).cast_mut().cast(),
                    call: Some(on_heard),
                    drop: Some(on_heard_done),
                },
            };
            let key = view(c"demo/faulty");
            let mut subscriber: ze_owned_advanced_subscriber_t = core::mem::zeroed();
            let declared = ze_declare_advanced_subscriber(
                z_session_loan(asking.place()),
                &mut subscriber,
                z_view_keyexpr_loan(&key),
                &mut closure,
                &mut options,
            );
            assert_eq!(declared, Z_OK);
            world.turns_to_rest();

            let mut losses = zext_advanced_subscriber_losses_t {
                struct_size: size_of::<zext_advanced_subscriber_losses_t>(),
                ..core::mem::zeroed()
            };
            let subscribed = ze_advanced_subscriber_loan(&subscriber);
            let told = zext_advanced_subscriber_get_losses(subscribed, &mut losses);
            assert_eq!(told, Z_OK);
            let on: &[&[u8]] = if heals { &[&[1], &[2], &[3]] } else { &[&[1]] };
            assert_eq!(*heard.lock().expect("no test failed in it"), on);
            assert_eq!(losses.unattributed, u64::from(!heals));
            assert_eq!(faulty.asked.load(Ordering::SeqCst), 2, "once more, alone");
            let moved = ze_advanced_subscriber_move(&mut subscriber);
            assert_eq!(ze_undeclare_advanced_subscriber(moved), Z_OK);
            world.end([asking, serving]);
        }
    }
}
