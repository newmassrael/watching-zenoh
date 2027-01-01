// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The history of an advanced subscriber that takes longer to come than the subscriber's
//! `query_timeout_ms`, or that the end of its link cuts, over the simulated world: every value is
//! heard once, for as long as they keep coming.

use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::advanced::{
    ze_advanced_publisher_put_options_default, ze_advanced_publisher_put_options_t,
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
use crate::session::{engine_held, session_handle};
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
    /// Whether they number their samples, and so tell a heartbeat, but where they are `quiet`.
    numbered: bool,
    quiet: bool,
    /// Whether the subscriber recovers what it missed.
    recovers: bool,
    /// Whether it asks each publisher as it is told of it, beside every one's history.
    detects: bool,
    /// How many samples each keeps, and the bytes of one.
    kept: usize,
    bytes: usize,
    /// Whether the publishers' session dials the subscriber's, and not the other way.
    dials: bool,
    /// The bytes a link takes at once, and after how many milliseconds it takes as many again: 0 for the
    /// next pass of the world. A history takes many.
    takes: usize,
    every_ms: u64,
    /// The subscriber's `query_timeout_ms`.
    timeout_ms: u64,
    /// The link ends each time the world was turned so many times more.
    cuts: &'static [usize],
    /// The subscriber's program takes nothing more after so many sends of the publishers' session, until
    /// it gave the history up, and each publisher puts a sample more then.
    stops: Option<usize>,
    /// How many more samples each puts while the history comes, one for each few turns.
    live: usize,
    /// How many samples each put, which it keeps too, that the link still carries to a plain subscriber
    /// of the same session as the history is asked for.
    ahead: usize,
    /// The subscriber's session, a client, dials its lost link no more, driven by the program where so.
    ends: Option<bool>,
}

impl Late {
    const PLAIN: Self = Self {
        publishers: 1,
        one_key: false,
        numbered: false,
        quiet: false,
        recovers: false,
        detects: false,
        kept: 12,
        bytes: 4_000,
        dials: false,
        takes: 500,
        every_ms: 0,
        timeout_ms: 300,
        cuts: &[],
        stops: None,
        live: 0,
        ahead: 0,
        ends: None,
    };

    /// Each value comes in parts, each of them within the timeout and all of them past it.
    const LONG: Self = Self {
        kept: 3,
        bytes: 3_900,
        takes: 200,
        every_ms: 40,
        timeout_ms: 700,
        ..Self::PLAIN
    };

    /// Each value comes in one message, whose bytes come within the timeout of one another and all of
    /// them past it.
    const WHOLE: Self = Self {
        kept: 3,
        bytes: 1_200,
        takes: 100,
        every_ms: 100,
        timeout_ms: 700,
        ..Self::PLAIN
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
    options.cache.max_samples = of.kept + of.ahead + of.live + usize::from(of.stops.is_some());
    options.cache.is_enabled = options.cache.max_samples != 0;
    options.cache.congestion_control = Z_CONGESTION_CONTROL_BLOCK;
    options.publisher_detection = true;
    if of.numbered {
        options.sample_miss_detection.is_enabled = true;
    }
    if of.numbered && !of.quiet {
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

/// A subscriber of `node`'s to `key` that asks for no history, for as long as its session stands.
unsafe fn hears_plainly(node: &Node, key: &CStr) {
    let mut closure = z_moved_closure_sample_t {
        _this: z_owned_closure_sample_t {
            context: Arc::into_raw(Heard::default()).cast_mut().cast(),
            call: Some(on_heard),
            drop: Some(on_heard_done),
        },
    };
    let key = view(key);
    let declared = crate::z_declare_background_subscriber(
        z_session_loan(node.place()),
        z_view_keyexpr_loan(&key),
        &mut closure,
        core::ptr::null(),
    );
    assert_eq!(declared, Z_OK);
}

/// The values of every publisher of `of`, put in turn before a subscriber of all of them comes, which
/// asks for their history over a link that takes few bytes at once: what became of each once nothing
/// more came for longer than the subscriber waits.
unsafe fn heard_of(of: Late) -> Came {
    heard_in(of).0
}

/// What a run took.
#[derive(Debug)]
struct Took {
    /// The sends the publishers' session made.
    sends: usize,
    /// The milliseconds from the subscriber's declaration to the first value heard, and to the last.
    first_ms: u64,
    last_ms: u64,
    /// Whether each value was heard after every one put before it, whichever publisher's.
    in_turn: bool,
}

/// [`heard_of`], and what it took.
unsafe fn heard_in(of: Late) -> (Came, Took) {
    let world = World::moving(STEP_MS);
    told_of_drops_next_open(&world);
    let listening = world.listening();
    let (serving, asking) = if of.dials {
        (world.dialling(), Some(listening))
    } else {
        (listening, None)
    };
    world.turns_to_rest();
    let publishers: Vec<_> = KEYS[..of.publishers]
        .iter()
        .map(|&key| if of.one_key { KEYS[0] } else { key })
        .map(|key| publisher(&of, &serving, key))
        .collect();
    let put = |nth: usize| put_on(&publishers[nth % of.publishers], nth, of.bytes) == Z_OK;
    assert!((0..of.kept * of.publishers).all(put), "kept, no one there");
    world.turns_to_rest();
    #[cfg(all(feature = "config-policy", feature = "reconnect-pace"))]
    if of.ends.is_some() {
        crate::redial_world::policies_next_open(&world, &[(c"reconnect", c"none")]);
    }
    let asking = asking.unwrap_or_else(|| {
        if of.ends == Some(true) {
            world.driven()
        } else {
            world.dialling()
        }
    });
    world.turns_to_rest();
    if of.ahead != 0 {
        hears_plainly(&asking, c"demo/late/*");
        world.turns_to_rest();
    }
    world.pace_sends(of.takes, of.every_ms);
    let sent = world.sends_of(&serving);
    let (mut next, mut ahead) = (of.kept * of.publishers, 0);
    for _ in 0..of.ahead * of.publishers {
        // One the link has no room for is its cache's alone.
        ahead += usize::from(put(next));
        next += 1;
    }
    assert!(of.ahead == 0 || ahead != 0, "CONTROL: one is on its way");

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
    let (from_ms, first_ms) = (world.now_ms(), core::cell::Cell::new(None));
    let look = || {
        if first_ms.get().is_none() && count() != 0 {
            first_ms.set(Some(world.now_ms() - from_ms));
        }
    };
    for &turns in of.cuts {
        (0..turns).for_each(|_| {
            world.turn();
            look();
        });
        world.fault(&asking, Fault::Reset);
    }
    if let Some(sends) = of.stops {
        let made = || world.sends_of(&serving) - sent;
        assert!(world.turn_until(|| made() >= sends), "{} sends", made());
        world.cap_sends(0);
        let over = world.now_ms() + 4 * of.timeout_ms;
        let _ = world.turn_until(|| world.now_ms() > over);
        world.take_sends_whole();
        world.turns_to_rest();
    }
    let mut refused = Vec::new();
    let live = of.ahead + of.live + usize::from(of.stops.is_some());
    let every = (of.kept + live) * of.publishers;
    // The world rests until something is due, so a silence so long is the end of all that waits.
    let mut quiet_from = (count(), world.now_ms());
    // What is held back is heard only as its history ends, which every byte of it comes before.
    let passes = 2 * every * of.bytes / of.takes;
    let quiet_ms = 2 * of.timeout_ms.max(1_000) + (20 + of.every_ms) * passes as u64;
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
            look();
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
    let took = Took {
        sends: world.sends_of(&serving) - sent,
        first_ms: first_ms.get().unwrap_or(u64::MAX),
        last_ms: quiet_from.1 - from_ms,
        in_turn: nths.is_sorted(),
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
    (came, took)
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

/// A history each value of which, sent in parts, takes longer than the subscriber's timeout to come is
/// heard whole. The CONTROL is a timeout longer than all of it. Turned red by a wait counted from the
/// last value that came whole (`DirectSink::answer_comes`).
#[test]
fn a_value_longer_than_the_timeout_is_heard_whole() {
    for timeout_ms in [60_000, Late::LONG.timeout_ms] {
        each_is_whole(forms(Late {
            timeout_ms,
            ..Late::LONG
        }));
    }
}

/// A history each value of which, sent in one message, takes longer than the subscriber's timeout to come
/// is heard whole. The CONTROL is a timeout longer than all of it. Turned red by a wait counted from the
/// last message that came whole (`StreamFlow::held_part`).
#[test]
fn a_message_longer_than_the_timeout_is_heard_whole() {
    for timeout_ms in [60_000, Late::WHOLE.timeout_ms] {
        each_is_whole(forms(Late {
            timeout_ms,
            ..Late::WHOLE
        }));
    }
}

/// A history behind live values that the link takes longer over than the subscriber's timeout is heard
/// whole, where they were sent ahead of its first answer and where they come between two. The CONTROL is
/// a timeout longer than all of it. Turned red by a wait that only an answer puts off
/// (`SessionTables::part_ahead`).
#[test]
fn a_history_behind_slow_live_values_is_heard_whole() {
    // Under what the link takes over a value; ten of them are over what it takes over all of a run.
    const SHORT_MS: u64 = 1_000;
    for timeout_ms in [60_000, SHORT_MS] {
        for (publishers, kept, ahead, live) in
            [(1, 3, 1, 0), (1, 3, 0, 2), (1, 2, 1, 1), (2, 1, 1, 0)]
        {
            let of = Late {
                timeout_ms,
                kept,
                ahead,
                live,
                ..Late::WHOLE
            };
            each_is_whole(forms(of).filter(|form| form.publishers == publishers));
        }
    }
}

/// A cache that is asked and never answers keeps no live value past the subscriber's timeout where the
/// link is quick, and past ten of them where it brings some byte of a live value in each: no answer may be
/// behind them for longer. The CONTROL is that the cache was asked. Turned red by a get that waits on for
/// as long as anything comes, or that a value that came whole puts off.
#[test]
fn a_cache_that_never_answers_beside_live_values_is_waited_for_ten_times_at_most() {
    let timeout_ms = Late::WHOLE.timeout_ms;
    let (quick, slow) = (let_by_a_silent_cache(false), let_by_a_silent_cache(true));
    let within = |at: u64, by: u64| (by..by + 300).contains(&at);
    assert!(within(quick[0], timeout_ms), "{quick:?}");
    assert!(within(slow[0], 10 * timeout_ms), "{slow:?}");
}

/// When each of a few live values was heard, in milliseconds since a subscriber of them asked a cache that
/// never answers, over a link `slow` or quick.
fn let_by_a_silent_cache(slow: bool) -> Vec<u64> {
    const LIVE: usize = 6;
    // Longer than a slow link takes over a value, by less than the subscriber waits.
    const EVERY_MS: u64 = 1_600;
    // The publisher keeps none, so no answer takes the link from the values.
    let of = Late {
        kept: 0,
        ..Late::WHOLE
    };
    // SAFETY: the handles are of this frame, over sessions of the world's, let go of below; what the
    // queryable lends outlives the world's end.
    unsafe {
        let world = World::moving(STEP_MS);
        let serving = world.listening();
        let queries = Queries::default();
        let asked = view(c"demo/late/silent/@adv/**");
        let mut closure: z_owned_closure_query_t = core::mem::zeroed();
        let context = core::ptr::from_ref(&queries).cast_mut().cast();
        let made = z_closure_query(&mut closure, Some(keeps), None, context);
        assert_eq!(made, Z_OK);
        let declared = z_declare_background_queryable(
            z_session_loan(serving.place()),
            z_view_keyexpr_loan(&asked),
            z_closure_query_move(&mut closure),
            core::ptr::null(),
        );
        assert_eq!(declared, Z_OK);
        let mut publisher = publisher(&of, &serving, KEYS[0]);
        let asking = world.dialling();
        world.turns_to_rest();
        if slow {
            world.pace_sends(of.takes, of.every_ms);
        }
        let from_ms = world.now_ms();
        let (subscriber, heard) = asks_history(&asking, c"demo/late/*", |options| {
            options.query_timeout_ms = of.timeout_ms;
        });
        let (mut next, mut at_ms) = (0, Vec::new());
        while at_ms.len() < LIVE && world.now_ms() - from_ms < 2 * EVERY_MS * LIVE as u64 {
            if next < LIVE && world.now_ms() - from_ms >= EVERY_MS * next as u64 {
                assert_eq!(put_on(&publisher, next, of.bytes), Z_OK);
                next += 1;
            }
            world.turn();
            while at_ms.len() < heard.lock().expect("no test failed in it").len() {
                at_ms.push(world.now_ms() - from_ms);
            }
        }
        let asks = queries.lock().expect("no test failed in it").len();
        assert_ne!(asks, 0, "CONTROL: the silent cache was asked");
        assert_eq!(at_ms.len(), LIVE, "{at_ms:?}");
        world.take_sends_whole();
        for mut query in core::mem::take(&mut *queries.lock().expect("no test failed in it")) {
            z_query_drop(z_query_move(&mut query));
        }
        world.turns_to_rest();
        let _ = lost_at_its_end(subscriber);
        let moved = ze_advanced_publisher_move(&mut publisher);
        assert_eq!(ze_undeclare_advanced_publisher(moved), Z_OK);
        world.end([asking, serving]);
        at_ms
    }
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

/// A subscriber that detects late publishers has the history of those there before it sent it once,
/// and hears the first value as soon, as one that detects none does, whether the link stands or ends
/// amid it. Turned red by a history
/// asked of a publisher as its token is told, while every one's is on its way
/// (`State::joins_every`).
#[test]
fn a_history_is_sent_once_to_a_subscriber_that_detects_publishers() {
    let mut twice = Vec::new();
    for (cuts, dials) in [(&[][..], false), (&[60], false), (&[], true), (&[60], true)] {
        for of in forms(Late {
            timeout_ms: 10_000,
            cuts,
            dials,
            ..Late::PLAIN
        }) {
            // SAFETY: the handles are of that frame, over sessions of its world's.
            let [alone, detecting] =
                [false, true].map(|detects| unsafe { heard_in(Late { detects, ..of }) });
            assert_eq!([&alone.0, &detecting.0], [&Came::default(); 2], "{of:?}");
            // What the tokens and an empty answer or two take beside it.
            let more = |took: u64, alone: u64| took > alone + alone / 4;
            let (took, alone) = (&detecting.1, &alone.1);
            if more(took.sends as u64, alone.sends as u64)
                || more(took.first_ms, alone.first_ms)
                || more(took.last_ms, alone.last_ms)
            {
                twice.push(format!("{of:?}: {took:?}, {alone:?} alone"));
            }
        }
    }
    assert!(twice.is_empty(), "{twice:#?}");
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

/// What the one cache of a node answers a client goes on as it comes, whether its samples have numbers or a
/// time alone, and whether the link stands or ends amid it: the first value is heard once the second came,
/// which tells that the oldest come first, and not at the end of the history, past the link that brings the
/// rest. Of two caches of the node, on two keys or on one, nothing tells that the other has no older one,
/// so what they answered is heard in the order it was put. Turned red by what one cache answered held back
/// for its history's end (`SourceState::ALONE`), or by one of two taken for the only one.
#[test]
fn what_the_one_cache_of_a_node_answers_goes_on_as_it_comes() {
    let mut late = Vec::new();
    for cuts in [&[][..], &[60]] {
        for detects in [false, true] {
            let of = Late {
                cuts,
                detects,
                timeout_ms: 10_000,
                ..Late::PLAIN
            };
            // SAFETY: the handles are of that frame, over sessions of its world's.
            let [numbered, timed] =
                [true, false].map(|numbered| unsafe { heard_in(Late { numbered, ..of }) });
            assert_eq!([&numbered.0, &timed.0], [&Came::default(); 2], "{of:?}");
            let (timed, numbered) = (&timed.1, &numbered.1);
            // The time of the one value more that tells the order, and as much again.
            let more = 2 * numbered.last_ms / of.kept as u64;
            if timed.first_ms > numbered.first_ms + more {
                late.push(format!("{of:?}: {timed:?}, {numbered:?} numbered"));
            }
            for one_key in [false, true] {
                let of = Late {
                    publishers: 2,
                    one_key,
                    ..of
                };
                // SAFETY: as above.
                let (came, took) = unsafe { heard_in(of) };
                assert_eq!(came, Came::default(), "{of:?}");
                assert!(took.in_turn, "{of:?}");
            }
        }
    }
    assert!(late.is_empty(), "{late:#?}");
}

/// What came of a history before the one link of a client that dials it no more ended goes on, and what
/// did not come is counted or told, whatever of an answer the end cut and whoever drives the client.
/// The CONTROL is that some of it came and not all. Turned red by a subscriber that holds what came
/// for an end of its get that no step tells it of, as its session takes none any more.
#[cfg(all(feature = "config-policy", feature = "reconnect-pace"))]
#[test]
fn what_came_before_a_clients_link_ended_for_good_goes_on_and_the_rest_is_told() {
    let mut wrong = Vec::new();
    for driven in [false, true] {
        for detects in [false, true] {
            for cuts in [&[60][..], &[63], &[66]] {
                for of in forms(Late {
                    detects,
                    cuts,
                    ends: Some(driven),
                    ..Late::PLAIN
                }) {
                    // SAFETY: the handles are of that frame, over sessions of its world's.
                    let came = unsafe { heard_of(of) };
                    let every = of.kept * of.publishers;
                    let goes_on = came.missing != 0 && came.missing + 5 <= every;
                    let known = came.lost != 0 || came.told != 0;
                    if !goes_on || !known || came.twice != 0 || came.back != 0 {
                        wrong.push(format!("{of:?}: {came:?}"));
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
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
        let mut cache = advanced_on(&serving, KEY, KEPT, BYTES);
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
        let moved = ze_advanced_publisher_move(&mut cache);
        assert_eq!(ze_undeclare_advanced_publisher(moved), Z_OK);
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
    let forms = [(false, false), (false, true), (true, false), (true, true)];
    // Amid many values, and amid the second of three that are each long in coming, in parts or not.
    let stops = [(Late::PLAIN, 60), (Late::LONG, 32), (Late::WHOLE, 20)];
    for ((numbered, detects), (of, sends)) in forms
        .into_iter()
        .flat_map(|form| stops.map(|stop| (form, stop)))
    {
        let of = Late {
            numbered,
            detects,
            stops: Some(sends),
            ..of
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

/// A history of values longer than the longest message its subscriber's session takes is counted once,
/// as nothing of it is heard. Turned red by a reply lost taken for one cut by its link, whose node is
/// then waited for (`outcome_of`).
#[test]
fn a_history_of_values_too_long_to_take_is_told() {
    for numbered in [false, true] {
        let of = Late {
            numbered,
            kept: 3,
            bytes: wz_session_core::caps::PICO_FRAG_MAX_BYTES + 1,
            timeout_ms: 10_000,
            ..Late::PLAIN
        };
        // SAFETY: the handles are of that frame, over sessions of its world's.
        let came = unsafe { heard_of(of) };
        let expected = Came {
            missing: of.kept,
            lost: 1,
            ..Came::default()
        };
        assert_eq!(came, expected, "{of:?}");
    }
}

/// A node that answers for a history of three values, each of the first `errs` queries with the first of
/// them and an error after it.
struct Faulty {
    errs: usize,
    asked: AtomicUsize,
    /// The times of its three values.
    stamps: [z_timestamp_t; 3],
}

unsafe extern "C" fn answers_faulty(query: *const z_loaned_query_t, context: *mut c_void) {
    let faulty = &*context.cast_const().cast::<Faulty>();
    let whole = faulty.asked.fetch_add(1, Ordering::SeqCst) >= faulty.errs;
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

impl Faulty {
    /// One of the session `serving`, asked nothing yet, that stands past the end of its world.
    unsafe fn on(serving: &Node, errs: usize) -> Box<Self> {
        let session = z_session_loan(serving.place());
        let mut now: z_timestamp_t = core::mem::zeroed();
        assert_eq!(z_timestamp_new(&mut now, session), Z_OK);
        let faulty = Box::new(Self {
            errs,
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
            session,
            z_view_keyexpr_loan(&key),
            z_closure_query_move(&mut closure),
            core::ptr::null(),
        );
        assert_eq!(declared, Z_OK);
        faulty
    }
}

/// The key a [`Faulty`] node answers for.
const FAULTY: &CStr = c"demo/faulty";

/// A subscriber of `node`'s to `key` and its history, with what `states` adds to its options, and what
/// it is handed.
unsafe fn asks_history(
    node: &Node,
    key: &CStr,
    states: impl FnOnce(&mut ze_advanced_subscriber_options_t),
) -> (ze_owned_advanced_subscriber_t, Heard) {
    let heard = Heard::default();
    let mut options: ze_advanced_subscriber_options_t = core::mem::zeroed();
    ze_advanced_subscriber_options_default(&mut options);
    options.history.is_enabled = true;
    states(&mut options);
    let mut closure = z_moved_closure_sample_t {
        _this: z_owned_closure_sample_t {
            context: Arc::into_raw(Arc::clone(&heard)).cast_mut().cast(),
            call: Some(on_heard),
            drop: Some(on_heard_done),
        },
    };
    let key = view(key);
    let mut subscriber: ze_owned_advanced_subscriber_t = core::mem::zeroed();
    let declared = ze_declare_advanced_subscriber(
        z_session_loan(node.place()),
        &mut subscriber,
        z_view_keyexpr_loan(&key),
        &mut closure,
        &mut options,
    );
    assert_eq!(declared, Z_OK);
    (subscriber, heard)
}

/// Let go of `subscriber`: the samples it lost that no listener was told of.
unsafe fn lost_at_its_end(mut subscriber: ze_owned_advanced_subscriber_t) -> u64 {
    let mut losses = zext_advanced_subscriber_losses_t {
        struct_size: size_of::<zext_advanced_subscriber_losses_t>(),
        ..core::mem::zeroed()
    };
    let subscribed = ze_advanced_subscriber_loan(&subscriber);
    let told = zext_advanced_subscriber_get_losses(subscribed, &mut losses);
    assert_eq!(told, Z_OK);
    let moved = ze_advanced_subscriber_move(&mut subscriber);
    assert_eq!(ze_undeclare_advanced_subscriber(moved), Z_OK);
    losses.unattributed
}

/// A history one of whose answerers says an error is not whole, though every query of it ends: it is
/// asked for once more, each value heard once and in order, and given up, counted once, where that
/// answer is the same again. Turned red by an error that is nothing to the subscriber
/// (`PicoReply::hand`), or by a history asked for on and on, or given up with no word.
#[test]
fn a_history_an_answerer_says_an_error_of_is_not_whole() {
    for (errs, on, lost) in [(1, &[[1], [2], [3]][..], 0), (usize::MAX, &[[1]], 1)] {
        // SAFETY: the handles are of this frame, over sessions of the world's, let go of below; the node
        // that answers outlives the world's end.
        unsafe {
            let world = World::moving(STEP_MS);
            let serving = world.listening();
            let faulty = Faulty::on(&serving, errs);
            let asking = world.dialling();
            world.turns_to_rest();
            let (subscriber, heard) = asks_history(&asking, FAULTY, |_| {});
            world.turns_to_rest();
            assert_eq!(*heard.lock().expect("no test failed in it"), on);
            assert_eq!(faulty.asked.load(Ordering::SeqCst), 2, "once more, alone");
            assert_eq!(lost_at_its_end(subscriber), lost);
            world.end([asking, serving]);
        }
    }
}

/// A history asked for before the session's first link is up, which reaches nobody, is asked of the node
/// that link comes to, once: each value is heard once and nothing is counted lost, in a client's session
/// as in a peer's. The CONTROL is that nobody was asked before. Turned red by a get that reached nobody
/// taken for the history (`State::await_node`, `State::awaits_opening`), or by the word that it did read
/// for an answerer's error (`hand_ended`), which asks once more.
#[test]
fn a_history_asked_for_before_the_first_link_is_asked_once_as_it_comes() {
    for peer in [false, true] {
        // SAFETY: as above.
        unsafe {
            let world = World::moving(STEP_MS);
            let serving = world.listening();
            let faulty = Faulty::on(&serving, 0);
            if peer {
                world.peer_next_open();
            }
            let asking = world.driven();
            let (subscriber, heard) = asks_history(&asking, FAULTY, |_| {});
            let asked = || faulty.asked.load(Ordering::SeqCst);
            assert_eq!(asked(), 0, "CONTROL: no link is up");
            world.turns_to_rest();
            assert_eq!(asked(), 1, "peer {peer}");
            let on = [[1], [2], [3]];
            assert_eq!(*heard.lock().expect("no test failed in it"), on);
            assert_eq!(lost_at_its_end(subscriber), 0);
            world.end([asking, serving]);
        }
    }
}

/// A publisher that starts again under its session's stated id, or whose link alone comes again, and that puts
/// before it is up what its cache alone keeps, is heard in its order, each value once, though the one it puts as its link comes up
/// overtakes the answer that begins its new life: numbered or not, and whether it puts fewer than its life
/// before did, as many or more. Turned red by a sample held back for the history that
/// is taken for one of the life before (`Life::Over` in `State::admit`).
#[test]
fn a_publisher_that_started_again_is_heard_in_its_order() {
    let mut wrong = Vec::new();
    for (numbered, recovers, own) in [
        (true, true, true),
        (true, true, false),
        (true, false, true),
        (true, false, false),
        (false, true, true),
        (false, true, false),
        (false, false, true),
        (false, false, false),
    ] {
        for (before, kept) in [(6, 2), (4, 3), (2, 6), (2, 3), (3, 2)] {
            let each = |live, takes, is_late| {
                [Between::Ends, Between::Crashes, Between::LosesLink]
                    .map(|between| (live, takes, is_late, between))
            };
            for (live, takes, is_late, between) in [
                each(1, None, false),
                each(12, None, false),
                each(12, None, true),
                each(12, Some(16), false),
            ]
            .into_iter()
            .flatten()
            {
                let of = Lives {
                    numbered,
                    recovers,
                    own,
                    before,
                    kept,
                    live,
                    takes,
                    is_late,
                    between,
                };
                // SAFETY: the handles are of that frame, over sessions of its world's.
                let (heard, lost) = unsafe { heard_of_two_lives(of) };
                if (heard.as_slice(), lost) != (&(0..before + kept + live).collect::<Vec<_>>(), 0) {
                    wrong.push(format!("{of:?}: {heard:?}, {lost} lost"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Two lives of a publisher under one id ([`heard_of_two_lives`]).
#[derive(Clone, Copy, Debug)]
struct Lives {
    /// Whether its samples are numbered, whether the subscriber recovers those it missed, and whether they
    /// are stamped by the publisher's own session or by the subscriber's.
    numbered: bool,
    recovers: bool,
    own: bool,
    /// What the first life puts, what the second does with no link, and what it does once it has one, a
    /// value at each turn of the world.
    before: usize,
    kept: usize,
    live: usize,
    /// The bytes a link takes at once from the second life on, where not all.
    takes: Option<usize>,
    /// What the subscriber asks once it is told of the publisher comes to it after all it puts live.
    is_late: bool,
    between: Between,
}

/// What parts the two lives of a publisher ([`Lives`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Between {
    /// The first undeclares all it did, and closes.
    Ends,
    /// The first's link is reset, with nothing undeclared over it.
    Crashes,
    /// It lives on: its link alone is reset, and dialled again.
    LosesLink,
}

/// What a subscriber hears, and counts lost, of a publisher that starts again under the same id.
unsafe fn heard_of_two_lives(lives: Lives) -> (Vec<usize>, u64) {
    const STAMPED: usize = 64;
    let Lives {
        numbered,
        recovers,
        own,
        before,
        kept,
        live,
        takes,
        is_late,
        between,
    } = lives;
    let starts_again = between != Between::LosesLink;
    let of = Late {
        numbered,
        quiet: !recovers,
        kept: before + kept + live,
        live,
        ..Late::PLAIN
    };
    // SAFETY: as above.
    unsafe {
        let world = World::moving(STEP_MS);
        let asking = world.listening();
        let (subscriber, heard) = asks_history(&asking, KEYS[0], |options| {
            options.history.detect_late_publishers = true;
            options.recovery.is_enabled = recovers;
        });
        let starts = || {
            world.configure_next_open(|config| {
                // SAFETY: the config the open is about to consume, loaned, and a C string.
                let stated = crate::zp_config_insert(
                    config,
                    crate::config::Z_CONFIG_SESSION_ZID_KEY,
                    c"0a0b0c0d-0102-0304-0506-0708090a0b0c".as_ptr(),
                );
                assert_eq!(stated, Z_OK);
            });
            let node = world.driven();
            let publisher = publisher(&of, &node, KEYS[0]);
            (node, publisher)
        };
        let (node, first) = starts();
        world.turns_to_rest();
        // Each stamped a second after the one before by its program, whose life is as long.
        let mut now: z_timestamp_t = core::mem::zeroed();
        let by = if own { &node } else { &asking };
        assert_eq!(z_timestamp_new(&mut now, z_session_loan(by.place())), Z_OK);
        let put = |publisher: &_, nth: usize| {
            let bytes = sample_of(nth, STAMPED);
            let mut payload: z_owned_bytes_t = core::mem::zeroed();
            let copied = z_bytes_copy_from_buf(&mut payload, bytes.as_ptr(), bytes.len());
            assert_eq!(copied, Z_OK);
            let mut stamp = z_timestamp_t {
                time: now.time - ((100 - nth as u64) << 32),
                ..now
            };
            let mut options: ze_advanced_publisher_put_options_t = core::mem::zeroed();
            ze_advanced_publisher_put_options_default(&mut options);
            options.put_options.timestamp = &mut stamp;
            ze_advanced_publisher_put(
                ze_advanced_publisher_loan(publisher),
                z_bytes_move(&mut payload),
                &mut options,
            )
        };
        let ends = |node, mut publisher| {
            let moved = ze_advanced_publisher_move(&mut publisher);
            assert_eq!(ze_undeclare_advanced_publisher(moved), Z_OK);
            world.let_go(node);
            world.turns_to_rest();
        };

        assert!((0..before).all(|nth| put(&first, nth) == Z_OK));
        world.turns_to_rest();
        let up = |node: &Node| {
            session_handle(z_session_loan(node.place()))
                .map_or(0, |handle| engine_held(handle).faces_up())
        };
        if between != Between::Ends {
            world.fault(&node, Fault::Reset);
        }
        let paces = || {
            if let Some(takes) = takes {
                world.pace_sends(takes, 0);
            }
        };
        let (node, second) = if starts_again {
            ends(node, first);
            paces();
            starts()
        } else {
            world.refuse_next_dials(1);
            world.turns_until("the publisher's link lost", || up(&node) == 0);
            paces();
            (node, first)
        };
        // Said to have reached nobody, and kept.
        let last = before + kept;
        let unheard = crate::result::Z_ERR_TRANSPORT_TX_FAILED;
        assert!((before..last).all(|nth| put(&second, nth) == unheard));
        world.turns_until("the publisher's link", || up(&node) == 1);
        let mut reads = true;
        for nth in last..last + live {
            // One put before the subscriber is told of reaches nobody, and is kept.
            let answer = put(&second, nth);
            assert!([Z_OK, unheard].contains(&answer), "{answer}");
            if is_late && reads && answer == Z_OK {
                world.stop_reading(&node, 0);
                reads = false;
            }
            if live != 1 {
                world.turn();
            }
        }
        world.take_sends_whole();
        if is_late {
            assert!(!reads, "none was put live: {lives:?}");
            world.read_again();
        }
        world.turns_to_rest();
        let nths: Vec<usize> = (heard.lock().expect("no test failed in it").iter())
            .map(|bytes| u64::from_le_bytes(bytes[..8].try_into().expect("eight bytes")) as usize)
            .collect();
        let lost = lost_at_its_end(subscriber);
        ends(node, second);
        world.end([asking]);
        (nths, lost)
    }
}
