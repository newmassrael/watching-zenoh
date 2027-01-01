// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What an advanced subscriber hears of the publishers whose nodes answered while another node says
//! nothing to the same get of the history, over the simulated world.

use super::*;
#[cfg(all(feature = "local-queryable", feature = "local-subscriber"))]
use crate::advanced::{
    ze_advanced_subscriber_loan, ze_advanced_subscriber_move, ze_declare_advanced_subscriber,
    ze_owned_advanced_subscriber_t, ze_undeclare_advanced_subscriber,
    zext_advanced_subscriber_get_losses, zext_advanced_subscriber_losses_t,
};
#[cfg(all(feature = "local-queryable", feature = "local-subscriber"))]
use crate::pubsub::{z_timestamp_new, z_timestamp_t};
#[cfg(all(feature = "local-queryable", feature = "local-subscriber"))]
use crate::query::{
    z_query_loan, z_query_reply, z_query_reply_options_default, z_query_reply_options_t,
};
use crate::session::{engine_held, session_handle};

const EVERY: &CStr = c"demo/beside/*";
/// The publisher whose cache answers, the one whose cache has nothing yet, and the one whose node keeps
/// the query it is asked and says nothing.
const KEYS: [&CStr; 3] = [
    c"demo/beside/kept",
    c"demo/beside/empty",
    c"demo/beside/silent",
];
const OLD: usize = 20;
/// The samples each one's cache keeps.
const KEPT_OF: [usize; 3] = [2 * OLD, 2 * OLD, 0];
const SHORT: usize = 200;
const TIMEOUT_MS: u64 = 2_000;
/// Far more than an answer takes in the world's time, and far less than the get's limit and a lease.
const SOON_MS: u64 = TIMEOUT_MS / 4;
/// The get's limit beside a node that stopped: long past its link's end by the lease.
const PAST_LEASE_MS: u64 = 4 * wz_session_core::caps::PICO_LEASE_MS as u64;

/// How the third node says nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Silent {
    /// Its program keeps the query it is asked, and its link stands.
    KeepsTheQuery,
    /// Its program stopped before it was asked, so its link ends by its lease.
    Stopped,
}

/// How many links of `node`'s session are up.
fn faces_up(node: &Node) -> usize {
    // SAFETY: a session of the world's, whose handle stands while the test holds the node.
    unsafe { session_handle(z_session_loan(node.place())) }
        .map_or(0, |handle| engine_held(handle).faces_up())
}

/// An advanced publisher of `node` on `key`, with a cache of `kept` samples or none, its samples numbered
/// or stamped alone.
unsafe fn publisher_on(
    node: &Node,
    key: &CStr,
    kept: usize,
    numbered: bool,
) -> ze_owned_advanced_publisher_t {
    let key = view(key);
    let mut options: ze_advanced_publisher_options_t = core::mem::zeroed();
    ze_advanced_publisher_options_default(&mut options);
    options.cache.is_enabled = kept != 0;
    options.cache.max_samples = kept;
    options.publisher_detection = true;
    options.sample_miss_detection.is_enabled = numbered;
    let mut publisher: ze_owned_advanced_publisher_t = core::mem::zeroed();
    let declared = ze_declare_advanced_publisher(
        z_session_loan(node.place()),
        &mut publisher,
        z_view_keyexpr_loan(&key),
        &options,
    );
    assert_eq!(declared, Z_OK);
    publisher
}

/// What a subscriber of the history of three publishers, each of a node of its own, heard while the
/// third's node said nothing, as `silent` says: what each publisher put, by its number, soon after the
/// subscriber came and once the get's limit was past.
unsafe fn heard_beside_a_silent(numbered: bool, silent: Silent) -> [[Vec<usize>; 3]; 2] {
    let world = World::moving(STEP_MS);
    let asking = world.listening();
    let nodes = [(); 3].map(|()| {
        world.peer_next_open();
        world.dialling()
    });
    let queries = Queries::default();
    let publishers =
        [0, 1, 2].map(|at| publisher_on(&nodes[at], KEYS[at], KEPT_OF[at], numbered || at == 2));
    // Each payload says whose it is by its number.
    let put = |at: usize, nth: usize| {
        assert_eq!(put_on(&publishers[at], 1_000 * at + nth, SHORT), Z_OK);
    };
    (0..OLD).for_each(|nth| put(0, nth));
    let asked = view(c"demo/beside/silent/@adv/**");
    let mut closure: z_owned_closure_query_t = core::mem::zeroed();
    let context = core::ptr::from_ref(&queries).cast_mut().cast();
    assert_eq!(
        z_closure_query(&mut closure, Some(keeps), None, context),
        Z_OK
    );
    let declared = z_declare_background_queryable(
        z_session_loan(nodes[2].place()),
        z_view_keyexpr_loan(&asked),
        z_closure_query_move(&mut closure),
        core::ptr::null(),
    );
    assert_eq!(declared, Z_OK);
    world.turns_to_rest();
    let limit_ms = match silent {
        Silent::KeepsTheQuery => TIMEOUT_MS,
        Silent::Stopped => {
            world.stops(&nodes[2]);
            PAST_LEASE_MS
        }
    };
    // What a stopped program was sent stays with its stack, so the world owes it still.
    let settles = |ms: u64| match silent {
        Silent::KeepsTheQuery => world.turns_to_rest(),
        Silent::Stopped => (0..ms).for_each(|_| {
            world.advance_ms(1);
            world.turn();
        }),
    };

    let heard = Heard::default();
    let mut options: ze_advanced_subscriber_options_t = core::mem::zeroed();
    ze_advanced_subscriber_options_default(&mut options);
    options.history.is_enabled = true;
    options.history.detect_late_publishers = true;
    options.query_timeout_ms = limit_ms;
    let mut closure = z_moved_closure_sample_t {
        _this: z_owned_closure_sample_t {
            context: Arc::into_raw(Arc::clone(&heard)).cast_mut().cast(),
            call: Some(on_heard),
            drop: Some(on_heard_done),
        },
    };
    let every = view(EVERY);
    let from_ms = world.now_ms();
    let declared = ze_declare_background_advanced_subscriber(
        z_session_loan(asking.place()),
        z_view_keyexpr_loan(&every),
        &mut closure,
        &mut options,
    );
    assert_eq!(declared, Z_OK);
    settles(20);
    if silent == Silent::KeepsTheQuery {
        let asks = queries.lock().expect("no test failed in it").len();
        assert_ne!(asks, 0, "CONTROL: the silent node was asked");
        put(2, 0);
    }
    put(0, OLD);
    put(1, 0);
    settles(20);
    let by_publisher = || {
        let heard = heard.lock().expect("no test failed in it");
        let mut each = [const { Vec::new() }; 3];
        for bytes in heard.iter() {
            let number = u64::from_le_bytes(bytes[..8].try_into().expect("eight bytes")) as usize;
            each[number / 1_000].push(number % 1_000);
        }
        each
    };
    let soon = by_publisher();
    let took_ms = world.now_ms() - from_ms;
    assert!(took_ms < SOON_MS, "CONTROL: read after {took_ms} ms");
    match silent {
        Silent::KeepsTheQuery => {
            let _ = world.turn_until(|| world.now_ms() - from_ms > 3 * TIMEOUT_MS);
        }
        Silent::Stopped => {
            assert_eq!(faces_up(&asking), 3, "CONTROL: its link stood so far");
            while world.now_ms() - from_ms < 3 * limit_ms {
                world.advance_ms(100);
                world.turn();
                if world.now_ms() - from_ms > limit_ms / 2 {
                    assert_eq!(faces_up(&asking), 2, "CONTROL: its lease ended the link");
                }
            }
        }
    }
    let late = by_publisher();

    for mut query in core::mem::take(&mut *queries.lock().expect("no test failed in it")) {
        z_query_drop(z_query_move(&mut query));
    }
    settles(1);
    for mut publisher in publishers {
        let moved = ze_advanced_publisher_move(&mut publisher);
        assert_eq!(ze_undeclare_advanced_publisher(moved), Z_OK);
    }
    world.end(nodes.into_iter().chain([asking]));
    [soon, late]
}

/// A subscriber waits for the history of each publisher by itself: what the one that answered kept, and
/// what those that answered put since, is heard as their answers end, while the node that says nothing
/// holds back its own publisher's alone, until the get's limit. The CONTROL is that all is heard once,
/// in order, past that limit. Turned red by a wait that ends with the get.
#[test]
fn a_node_that_says_nothing_holds_back_what_its_own_publisher_puts_alone() {
    let kept: Vec<usize> = (0..=OLD).collect();
    let mut wrong = Vec::new();
    for numbered in [true, false] {
        // SAFETY: the handles are of that frame, over sessions of its world's.
        let [soon, late] = unsafe { heard_beside_a_silent(numbered, Silent::KeepsTheQuery) };
        if soon != [kept.clone(), vec![0], vec![]] {
            wrong.push(format!("numbered {numbered}, soon: {soon:?}"));
        }
        if late != [kept.clone(), vec![0], vec![0]] {
            wrong.push(format!("numbered {numbered}, past the limit: {late:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// So does one whose program stopped before it was asked: what the others kept and put is heard as their
/// answers end, not as its lease does, and once. Turned red by a wait that ends with the link.
#[test]
fn a_node_that_stopped_holds_back_nothing_of_another() {
    let kept: Vec<usize> = (0..=OLD).collect();
    for numbered in [true, false] {
        // SAFETY: the handles are of that frame, over sessions of its world's.
        let heard = unsafe { heard_beside_a_silent(numbered, Silent::Stopped) };
        let each = [kept.clone(), vec![0], vec![]];
        assert_eq!(heard, [each.clone(), each], "numbered {numbered}");
    }
}

/// What [`on_dated`] is told by: the world whose time it reads, and what each publisher's values were
/// heard as, by their number, and when, a slow cache's last.
#[cfg(all(feature = "local-queryable", feature = "local-subscriber"))]
struct Dated {
    world: Arc<World>,
    heard: Mutex<[Vec<(usize, u64)>; 3]>,
}

#[cfg(all(feature = "local-queryable", feature = "local-subscriber"))]
unsafe extern "C" fn on_dated(sample: *const z_loaned_sample_t, context: *mut c_void) {
    let dated = &*context.cast_const().cast::<Dated>();
    let bytes = bytes_of(sample);
    let number = u64::from_le_bytes(bytes[..8].try_into().expect("eight bytes")) as usize;
    let mut heard = dated.heard.lock().expect("no test failed in it");
    heard[number / 10_000].push((number % 10_000, dated.world.now_ms()));
}

/// What the other node does with the query of the history it is asked.
#[cfg(all(feature = "local-queryable", feature = "local-subscriber"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asked {
    /// Its program keeps the query to the end.
    Keeps,
    /// Its program lets go of the query so long after it came.
    EndsAfter(u64),
    /// Its session is not stepped for so long, as one whose callback stands, and its own publisher's
    /// cache answers after.
    StandsFor(u64),
    /// Its program answers each query with one value every so often ([`DRIP_MS`]), so many of them, or
    /// without end.
    Drips(Option<usize>),
    /// As above, so many of them, and never says that was all.
    DripsAndKeeps(usize),
}

/// How often a slow cache gives a value: well within a get's limit.
#[cfg(all(feature = "local-queryable", feature = "local-subscriber"))]
const DRIP_MS: u64 = 500;

/// Answer `query` with the slow cache's value `nth`, put long before.
#[cfg(all(feature = "local-queryable", feature = "local-subscriber"))]
unsafe fn drips(query: &z_owned_query_t, nth: usize, before: &z_timestamp_t) {
    let mut stamp = z_timestamp_t {
        time: before.time + ((nth as u64) << 32),
        ..*before
    };
    let mut options: z_query_reply_options_t = core::mem::zeroed();
    z_query_reply_options_default(&mut options);
    options.timestamp = &mut stamp;
    let bytes = (20_000 + nth as u64).to_le_bytes();
    let mut payload: z_owned_bytes_t = core::mem::zeroed();
    let copied = z_bytes_copy_from_buf(&mut payload, bytes.as_ptr(), bytes.len());
    assert_eq!(copied, Z_OK);
    let key = view(c"mix/a/9");
    let replied = z_query_reply(
        z_query_loan(query),
        z_view_keyexpr_loan(&key),
        z_bytes_move(&mut payload),
        &options,
    );
    assert_eq!(replied, Z_OK);
}

/// Whose the two publishers are, and what they put before the subscriber came.
#[cfg(all(feature = "local-queryable", feature = "local-subscriber"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Puts {
    /// The subscriber's session's, their caches full.
    OwnKept,
    /// The subscriber's session's, their caches empty.
    OwnEmpty,
    /// The subscriber's session's, declared after it.
    OwnLater,
    /// A third node's, their caches full.
    Elsewhere,
    /// As above, one value of the first lost on its way a while after the subscriber came.
    ElsewhereLosing,
    /// A third node's, declared well after the subscriber.
    ElsewhereLater,
}

/// What a subscriber heard of two publishers, as `whose` says, each of values of `bytes` bytes one every
/// `every_ms`, while another node does as `asked` says: what went wrong of it, where a value is not heard
/// once and in order or waits `within_ms` or more.
#[cfg(all(feature = "local-queryable", feature = "local-subscriber"))]
unsafe fn wrong_beside(
    (asked, whose, bytes, every_ms, within_ms): (Asked, Puts, usize, u64, u64),
    numbered: bool,
) -> Vec<String> {
    const CACHED: usize = 10;
    /// Longer than two limits of the subscriber's gets, and than a slow cache's answer to one.
    const PLAY_MS: u64 = 7_000;
    let play_ms = match asked {
        Asked::Drips(_) | Asked::DripsAndKeeps(_) => 12_000,
        _ => PLAY_MS,
    };
    const LIMIT_MS: u64 = 3_000;
    /// More than the looks of a put that waits for no room, and less than one that does waits.
    const WAITED_MS: u64 = 50;
    let loses = whose == Puts::ElsewhereLosing;
    let kept = matches!(whose, Puts::OwnKept | Puts::Elsewhere) || loses;
    // The first value put once the subscriber came.
    let first = if kept { 3 * CACHED } else { 1 };
    let puts = first + (play_ms / every_ms) as usize;
    let mut lost_on_the_way = None;
    let world = World::moving(STEP_MS);
    crate::redial_world::policies_next_open(
        &world,
        &[(c"local-subscriber", c"on"), (c"local-queryable", c"on")],
    );
    told_of_drops_next_open(&world);
    let own = world.listening();
    world.peer_next_open();
    let other = world.dialling();
    let queries = Queries::default();
    let dated = Box::new(Dated {
        world: Arc::clone(&world),
        heard: Mutex::default(),
    });
    let elsewhere = matches!(whose, Puts::Elsewhere | Puts::ElsewhereLater) || loses;
    let later = matches!(whose, Puts::OwnLater | Puts::ElsewhereLater);
    let third = elsewhere.then(|| {
        world.peer_next_open();
        told_of_drops_next_open(&world);
        world.dialling()
    });
    let of = third.as_ref().unwrap_or(&own);
    let declares = || [c"mix/a/0", c"mix/a/1"].map(|key| publisher_on(of, key, CACHED, numbered));
    let mut publishers = Vec::new();
    if !later {
        publishers.extend(declares());
    }
    let mut others = Vec::new();
    if let Asked::StandsFor(_) = asked {
        others.push(publisher_on(&other, c"mix/a/9", CACHED, true));
    } else {
        let on = view(c"mix/a/*/@adv/**");
        let mut closure: z_owned_closure_query_t = core::mem::zeroed();
        let context = core::ptr::from_ref(&queries).cast_mut().cast();
        assert_eq!(
            z_closure_query(&mut closure, Some(keeps), None, context),
            Z_OK
        );
        let declared = z_declare_background_queryable(
            z_session_loan(other.place()),
            z_view_keyexpr_loan(&on),
            z_closure_query_move(&mut closure),
            core::ptr::null(),
        );
        assert_eq!(declared, Z_OK);
    }
    world.turns_to_rest();
    let let_go = || {
        for mut query in core::mem::take(&mut *queries.lock().expect("no test failed in it")) {
            z_query_drop(z_query_move(&mut query));
        }
    };
    let mut before: z_timestamp_t = core::mem::zeroed();
    let stamped = z_timestamp_new(&mut before, z_session_loan(other.place()));
    assert_eq!(stamped, Z_OK);
    before.time -= 1_000_000 << 32;
    // What each query was given, and when the next is due.
    let mut given: Vec<(usize, u64)> = Vec::new();
    let (mut asks, mut from_ms, mut stands) = (0, u64::MAX, false);
    let mut put_at = [const { Vec::new() }; 2];
    let mut refused = [const { Vec::new() }; 2];
    let mut goes_on = |from_ms: u64, by_ms: u64| {
        asks = asks.max(queries.lock().expect("no test failed in it").len());
        let since = world.now_ms().saturating_sub(from_ms);
        match asked {
            Asked::EndsAfter(ms) if since >= ms => let_go(),
            Asked::Drips(_) | Asked::DripsAndKeeps(_) => {
                let (most, ends) = match asked {
                    Asked::DripsAndKeeps(most) => (Some(most), false),
                    Asked::Drips(most) => (most, true),
                    _ => (None, false),
                };
                let now = world.now_ms();
                let mut queries = queries.lock().expect("no test failed in it");
                given.resize(queries.len(), (0, now + DRIP_MS));
                for (query, (nth, due)) in queries.iter_mut().zip(&mut given) {
                    if now < *due || most.is_some_and(|most| *nth == most) {
                        continue;
                    }
                    (*nth, *due) = (*nth + 1, *due + DRIP_MS);
                    drips(query, *nth, &before);
                    if ends && most == Some(*nth) {
                        z_query_drop(z_query_move(query));
                    }
                }
            }
            Asked::StandsFor(ms) if from_ms != u64::MAX && since < ms => {
                if !core::mem::replace(&mut stands, true) {
                    world.stops(&other);
                }
            }
            _ if core::mem::take(&mut stands) => world.steps_again(&other),
            _ => {}
        }
        // What a program that stands was sent stays with its stack, so the world owes it still.
        if stands {
            while world.now_ms() < by_ms {
                world.turn();
            }
        } else {
            world.turns_to_rest();
        }
        world.advance_ms(by_ms.saturating_sub(world.now_ms()));
    };
    for nth in 1..=puts {
        let by_ms = world.now_ms() + every_ms;
        if nth == first {
            from_ms = world.now_ms();
            if let Asked::StandsFor(_) = asked {
                goes_on(from_ms, from_ms);
            }
            let mut options: ze_advanced_subscriber_options_t = core::mem::zeroed();
            ze_advanced_subscriber_options_default(&mut options);
            options.history.is_enabled = true;
            options.history.detect_late_publishers = true;
            options.history.max_samples = 2 * CACHED;
            options.recovery.is_enabled = true;
            options.query_timeout_ms = LIMIT_MS;
            let mut closure = z_moved_closure_sample_t {
                _this: z_owned_closure_sample_t {
                    context: core::ptr::from_ref(&*dated).cast_mut().cast(),
                    call: Some(on_dated),
                    drop: None,
                },
            };
            let every = view(c"mix/a/*");
            let declared = ze_declare_background_advanced_subscriber(
                z_session_loan(own.place()),
                z_view_keyexpr_loan(&every),
                &mut closure,
                &mut options,
            );
            assert_eq!(declared, Z_OK);
            if whose == Puts::ElsewhereLater {
                // The slow cache gave all it had to every node's get by then, unless it has no end.
                goes_on(from_ms, from_ms);
                while world.now_ms() < from_ms + play_ms {
                    goes_on(from_ms, world.now_ms() + every_ms);
                }
            }
            if later {
                publishers.extend(declares());
            }
        }
        for (at, put_at) in put_at.iter_mut().enumerate() {
            let from_ms = world.now_ms();
            put_at.push(from_ms);
            let loses = loses && at == 0 && nth >= first + CACHED && lost_on_the_way.is_none();
            if loses {
                world.lose_batch(0);
            }
            // One the other node's link has no room for is told so, and is no value to hear.
            if put_on(&publishers[at], 10_000 * at + nth, bytes) != Z_OK {
                refused[at].push(nth);
                if loses {
                    world.loses_none();
                }
            } else if loses {
                lost_on_the_way = Some(nth);
            }
            // The sessions' own threads run while a call waits for room, and this one turns none of
            // them in it: they are given the time it took behind it.
            let waited_ms = world.now_ms() - from_ms;
            if waited_ms >= WAITED_MS {
                let until_ms = world.now_ms() + waited_ms;
                while world.now_ms() < until_ms {
                    world.turn();
                }
            }
        }
        goes_on(from_ms, by_ms);
    }
    let rests_ms = world.now_ms();
    let rest_ms = match asked {
        Asked::Drips(_) | Asked::DripsAndKeeps(_) => 2 * play_ms,
        _ => LIMIT_MS,
    };
    while world.now_ms() - rests_ms <= rest_ms {
        goes_on(from_ms, world.now_ms() + every_ms);
    }
    let keeps = !matches!(asked, Asked::StandsFor(_));
    assert_eq!(asks != 0, keeps, "CONTROL: the other node was asked");
    let heard = dated.heard.lock().expect("no test failed in it").clone();
    let_go();
    world.turns_to_rest();
    for mut publisher in publishers.into_iter().chain(others) {
        let moved = ze_advanced_publisher_move(&mut publisher);
        assert_eq!(ze_undeclare_advanced_publisher(moved), Z_OK);
    }
    world.end(third.into_iter().chain([other, own]));
    let mut wrong = Vec::new();
    let slow: Vec<usize> = heard[2].iter().map(|(nth, _)| *nth).collect();
    let (whole, most_asks) = match asked {
        // Every node's get alone is the slow cache's: a publisher's own is of its node.
        Asked::Drips(Some(most)) => (slow.iter().copied().eq(1..=most), 1),
        // Its own values wait for an end that never comes.
        Asked::Drips(None) => (slow.is_empty(), 1),
        // Asked once more, as its answer began and its end did not come.
        Asked::DripsAndKeeps(most) => (slow.iter().copied().eq(1..=most), 2),
        _ => (true, usize::MAX),
    };
    if !whole || asks > most_asks {
        wrong.push(format!(
            "{asked:?}, {whose:?}, numbered {numbered}: {asks} asked, the slow cache's {slow:?}"
        ));
    }
    assert_eq!(loses, lost_on_the_way.is_some(), "CONTROL: one was lost");
    if let Some(lost) = lost_on_the_way {
        let brought = heard[0].iter().find(|(nth, _)| *nth == lost);
        let next_ms = put_at[0][lost];
        assert!(
            brought.is_none_or(|(_, at_ms)| *at_ms >= next_ms),
            "CONTROL: it was lost, and the next value showed it: {brought:?}, {next_ms}"
        );
    }
    for (at, heard) in heard[..2].iter().enumerate() {
        let numbers: Vec<usize> = heard.iter().map(|(nth, _)| *nth).collect();
        // One elsewhere is asked once it put the first after the subscriber came.
        let asked_at = first + usize::from(kept && elsewhere);
        let lost = (asked_at.saturating_sub(CACHED).max(1)..=puts)
            .filter(|nth| !numbers.contains(nth) && !refused[at].contains(nth));
        let lost: Vec<usize> = lost.collect();
        // What the caches kept is waited for from the subscriber's coming on.
        let waited =
            |(nth, at_ms): &(usize, u64)| at_ms.saturating_sub(put_at[at][(*nth).max(first) - 1]);
        // One refused is in its publisher's cache alone, for a get to bring whenever it is asked.
        let taken = (heard.iter()).filter(|(nth, _)| !refused[at].contains(nth));
        let longest = taken.map(waited).max().unwrap_or(0);
        let in_order = numbers.is_sorted_by(|one, next| one < next);
        if !lost.is_empty() || !in_order || longest >= within_ms {
            let (refused, first, last) = (refused[at].len(), lost.first(), lost.last());
            wrong.push(format!(
                "{asked:?}, {whose:?}, numbered {numbered}, {bytes} bytes every {every_ms} ms, publisher {at}: \
                 {asks} asked, {refused} refused, one waited {longest} ms, in order {in_order}, \
                 {} of {puts} lost, {first:?} to {last:?}",
                lost.len()
            ));
        }
    }
    wrong
}

/// A session's own caches answer its subscriber as they are asked, so what its publishers put waits for
/// no other node's answer: every value from the caches' first on is heard once, in order, and soon,
/// whether another node answers at once, late or never, however many values a wait would hold back, and
/// the last ones too, which no later value follows. What a get of a publisher's own may bring still is
/// waited for within one limit of the value that waits, a third node's publishers as the session's own.
/// Turned red by a token of a publisher whose node answered whole that waits for the others, or by a
/// get asked as another's limit passed that holds back for a limit of its own.
#[cfg(all(feature = "local-queryable", feature = "local-subscriber"))]
#[test]
fn no_value_waits_for_two_limits_nor_an_own_one_for_another_node() {
    /// Far more than the caches take to answer, and far less than any wait of the other node's.
    const SOON_MS: u64 = 500;
    /// The gets' limit, and as much.
    const ONE_LIMIT_MS: u64 = 3_000 + SOON_MS;
    use self::Asked::{EndsAfter, Keeps, StandsFor};
    use self::Puts::{Elsewhere, OwnEmpty, OwnKept, OwnLater};
    let wrong: Vec<String> = [
        (Keeps, OwnKept, 8, 100, SOON_MS),
        (Keeps, OwnKept, 1_000, 10, SOON_MS),
        (EndsAfter(1_000), OwnKept, 1_000, 5, SOON_MS),
        (StandsFor(5_000), OwnKept, 1_000, 5, SOON_MS),
        (EndsAfter(0), OwnKept, 1_000, 5, SOON_MS),
        (Keeps, OwnEmpty, 1_000, 5, SOON_MS),
        (Keeps, OwnLater, 1_000, 5, SOON_MS),
        (Keeps, Elsewhere, 8, 100, ONE_LIMIT_MS),
        (Keeps, Elsewhere, 1_000, 5, ONE_LIMIT_MS),
    ]
    .into_iter()
    // SAFETY: the handles are of that frame, over sessions of its world's.
    .flat_map(|scene| unsafe { wrong_beside(scene, true) })
    .collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Nor for a slow cache of another node, whose answer lasts for as long as it gives values: what the
/// session's publishers put, or a third node's, is heard soon, numbered or not, and what that cache
/// gives is heard whole and once. One that falls silent with no end is asked once more, and one that gives on and on is asked
/// once: its own values alone wait. Turned red by a get of the session's own publisher that asks another
/// node too (`is_of_own`), or of a late one of a third node's (`walk_late_publisher`), by the second
/// publisher of a node heard already that waits for the others (`State::next_unheard`), or by a history
/// asked for again without end.
#[cfg(all(feature = "local-queryable", feature = "local-subscriber"))]
#[test]
fn no_other_value_waits_for_a_slow_cache_nor_is_an_endless_one_asked_on_and_on() {
    const SOON_MS: u64 = 500;
    let mut wrong = Vec::new();
    let slow = [
        Asked::Drips(Some(20)),
        Asked::DripsAndKeeps(3),
        Asked::Drips(None),
    ];
    for asked in slow {
        for whose in [
            Puts::OwnKept,
            Puts::OwnEmpty,
            Puts::OwnLater,
            Puts::Elsewhere,
            Puts::ElsewhereLater,
        ] {
            for numbered in [true, false] {
                let scene = (asked, whose, 1_000, 100, SOON_MS);
                // SAFETY: the handles are of that frame, over sessions of its world's.
                wrong.extend(unsafe { wrong_beside(scene, numbered) });
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Nor does what a lost value of a third node's publisher holds back, which that node's cache brings: the
/// value after it shows it lost, and no other node is asked for it, be it one that is slow, silent or
/// stands. Turned red by a hole asked for of every node (`ask_recovery`).
#[cfg(all(feature = "local-queryable", feature = "local-subscriber"))]
#[test]
fn no_lost_value_is_waited_for_from_another_node_than_its_publishers() {
    const SOON_MS: u64 = 500;
    let others = [
        Asked::Drips(Some(20)),
        Asked::Drips(None),
        Asked::Keeps,
        Asked::StandsFor(5_000),
    ];
    let wrong: Vec<String> = others
        .into_iter()
        .map(|asked| (asked, Puts::ElsewhereLosing, 1_000, 100, SOON_MS))
        // SAFETY: the handles are of that frame, over sessions of its world's.
        .flat_map(|scene| unsafe { wrong_beside(scene, true) })
        .collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// How many samples `subscriber` counts lost that no miss listener was told of.
#[cfg(all(feature = "local-queryable", feature = "local-subscriber"))]
unsafe fn counted_lost(subscriber: &ze_owned_advanced_subscriber_t) -> u64 {
    let mut losses = zext_advanced_subscriber_losses_t {
        reserved_size: [0; 8 - core::mem::size_of::<usize>()],
        struct_size: core::mem::size_of::<zext_advanced_subscriber_losses_t>(),
        unattributed: u64::MAX,
    };
    let read =
        zext_advanced_subscriber_get_losses(ze_advanced_subscriber_loan(subscriber), &mut losses);
    assert_eq!(read, Z_OK);
    losses.unattributed
}

/// What a subscriber heard of a slow cache's values, how often that cache was asked, and how many it
/// counts lost, where the link to its node has no room as the first get's time runs out. The node gave
/// the first of three values and put a fourth before its program stood, and gives all three to the next
/// query it is asked: once its link has room again, before the second get's time is out, or not in it
/// where `stands`.
#[cfg(all(feature = "local-queryable", feature = "local-subscriber"))]
unsafe fn heard_past_a_full_link(stands: bool) -> (Vec<usize>, usize, u64) {
    const LIMIT_MS: u64 = 3_000;
    /// More puts than a link that nobody reads has room for.
    const FILL_AT_MOST: usize = 10_000;
    let world = World::moving(STEP_MS);
    told_of_drops_next_open(&world);
    let own = world.listening();
    world.peer_next_open();
    let other = world.dialling();
    let queries = Queries::default();
    let asks = || queries.lock().expect("no test failed in it").len();
    let dated = Box::new(Dated {
        world: Arc::clone(&world),
        heard: Mutex::default(),
    });
    let heard = || -> Vec<usize> {
        let heard = dated.heard.lock().expect("no test failed in it");
        heard[2].iter().map(|(nth, _)| *nth).collect()
    };
    let on = view(c"mix/a/*/@adv/**");
    let mut closure: z_owned_closure_query_t = core::mem::zeroed();
    let context = core::ptr::from_ref(&queries).cast_mut().cast();
    assert_eq!(
        z_closure_query(&mut closure, Some(keeps), None, context),
        Z_OK
    );
    let declared = z_declare_background_queryable(
        z_session_loan(other.place()),
        z_view_keyexpr_loan(&on),
        z_closure_query_move(&mut closure),
        core::ptr::null(),
    );
    assert_eq!(declared, Z_OK);
    world.turns_to_rest();
    let mut before: z_timestamp_t = core::mem::zeroed();
    let stamped = z_timestamp_new(&mut before, z_session_loan(other.place()));
    assert_eq!(stamped, Z_OK);
    before.time -= 1_000_000 << 32;

    let from_ms = world.now_ms();
    let mut options: ze_advanced_subscriber_options_t = core::mem::zeroed();
    ze_advanced_subscriber_options_default(&mut options);
    options.history.is_enabled = true;
    options.query_timeout_ms = LIMIT_MS;
    let mut closure = z_moved_closure_sample_t {
        _this: z_owned_closure_sample_t {
            context: core::ptr::from_ref(&*dated).cast_mut().cast(),
            call: Some(on_dated),
            drop: None,
        },
    };
    let every = view(c"mix/a/*");
    let mut subscriber: ze_owned_advanced_subscriber_t = core::mem::zeroed();
    let declared = ze_declare_advanced_subscriber(
        z_session_loan(own.place()),
        &mut subscriber,
        z_view_keyexpr_loan(&every),
        &mut closure,
        &mut options,
    );
    assert_eq!(declared, Z_OK);
    world.turns_to_rest();
    assert_eq!(asks(), 1, "CONTROL: its history was asked for");
    drips(
        &queries.lock().expect("no test failed in it")[0],
        1,
        &before,
    );
    let put = |node: &Node, key: &CStr, at: usize, bytes: usize, stamp: *mut z_timestamp_t| {
        let bytes = sample_of(at, bytes);
        let mut payload: z_owned_bytes_t = core::mem::zeroed();
        let copied = z_bytes_copy_from_buf(&mut payload, bytes.as_ptr(), bytes.len());
        assert_eq!(copied, Z_OK);
        let mut options: z_put_options_t = core::mem::zeroed();
        z_put_options_default(&mut options);
        options.timestamp = stamp;
        z_put(
            z_session_loan(node.place()),
            z_view_keyexpr_loan(&view(key)),
            z_bytes_move(&mut payload),
            &options,
        )
    };
    let mut stamp = z_timestamp_t {
        time: before.time + (4 << 32),
        ..before
    };
    assert_eq!(put(&other, c"mix/a/9", 20_004, 8, &mut stamp), Z_OK);
    world.turns_to_rest();
    assert!(!heard().contains(&4), "CONTROL: held for what is older");

    world.stops(&other);
    // To the last byte a request would find room in.
    for bytes in [1_000, 8] {
        let filled = (0..FILL_AT_MOST)
            .any(|_| put(&own, c"beside/one", 0, bytes, core::ptr::null_mut()) != Z_OK);
        assert!(filled, "CONTROL: the link has no room for {bytes} bytes");
    }
    // Past the time of the second get, or halfway through it.
    let stopped_ms = if stands {
        2 * LIMIT_MS + LIMIT_MS / 3
    } else {
        LIMIT_MS + LIMIT_MS / 2
    };
    while world.now_ms() < from_ms + stopped_ms {
        world.turn();
        world.advance_ms(10);
    }
    let left_out = (heard(), asks(), counted_lost(&subscriber));
    assert_eq!(faces_up(&own), 1, "CONTROL: its link stands");
    assert_eq!(asks(), 1, "CONTROL: nothing more reached it");
    world.steps_again(&other);
    let let_go = || {
        for mut query in core::mem::take(&mut *queries.lock().expect("no test failed in it")) {
            z_query_drop(z_query_move(&mut query));
        }
    };
    if stands {
        let_go();
        ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut subscriber));
        world.turns_to_rest();
        world.end([other, own]);
        return left_out;
    }
    while asks() < 2 && world.now_ms() < from_ms + 3 * LIMIT_MS {
        world.turn();
        world.advance_ms(10);
    }
    assert_eq!(asks(), 2, "CONTROL: its link has room again");
    for nth in 1..=3 {
        drips(
            &queries.lock().expect("no test failed in it")[1],
            nth,
            &before,
        );
    }
    let_go();
    let answered_ms = world.now_ms();
    while world.now_ms() < answered_ms + 3 * LIMIT_MS {
        world.turns_to_rest();
        world.advance_ms(100);
    }
    let came = (heard(), 2 + asks(), counted_lost(&subscriber));
    let_go();
    ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut subscriber));
    world.turns_to_rest();
    world.end([other, own]);
    came
}

/// A live value that waits for its history goes on after what a second get brings, though the link that
/// get is asked over had no room for it at first; and the cache is asked no third time. Turned red by a
/// second get left unasked taken for one that is over (`ask_node_unasked`), which hands the live value on
/// first, so what is older is dropped; the count beside the values says whether that is told of.
#[cfg(all(feature = "local-queryable", feature = "local-subscriber"))]
#[test]
fn no_older_value_is_lost_as_a_second_get_finds_a_full_link() {
    // SAFETY: the handles are of that frame, over sessions of its world's.
    let heard = unsafe { heard_past_a_full_link(false) };
    assert_eq!(heard, (vec![1, 2, 3, 4], 2, 0));
}

/// Where that link has no room to the end of the second get's time the live value goes on without the
/// older ones, and the history is counted one that came short. Turned red by a second get that ends
/// unasked and out of its time with nothing counted (`ask_again`), so the program is told of no loss.
#[cfg(all(feature = "local-queryable", feature = "local-subscriber"))]
#[test]
fn no_older_value_a_full_link_keeps_back_goes_uncounted() {
    // SAFETY: the handles are of that frame, over sessions of its world's.
    let heard = unsafe { heard_past_a_full_link(true) };
    assert_eq!(heard, (vec![1, 4], 1, 1));
}

/// How a node beside the one that answers leaves the history asked of them both.
#[cfg(all(feature = "local-queryable", feature = "local-subscriber"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Leaves {
    /// It answers with nothing.
    Answers,
    /// It is asked, and says nothing to the end.
    SaysNothing,
    /// Its link has no room for the request, and has some once another's does.
    AskedLater,
    /// Its link has no room for the request and ends, another's having some, while the first node is
    /// answering.
    Goes,
}

/// How often each of three nodes was asked for its history, and how many a subscriber counts lost, where
/// the first gives a part of its answer and all of it later and the last does as `leaves` says. The second
/// answers with nothing, once its link has room where the last's had none.
#[cfg(all(feature = "local-queryable", feature = "local-subscriber"))]
unsafe fn counted_beside(leaves: Leaves) -> ([usize; 3], u64) {
    const LIMIT_MS: u64 = 3_000;
    /// More puts than a link that nobody reads has room for.
    const FILL_AT_MOST: usize = 10_000;
    let world = World::moving(STEP_MS);
    told_of_drops_next_open(&world);
    let own = world.listening();
    let queries: [Queries; 3] = Default::default();
    let asked =
        || [0, 1, 2].map(|at: usize| queries[at].lock().expect("no test failed in it").len());
    // Let go of what the node `at` keeps, which is the end of its answer.
    let answered = |at: usize| {
        let mut kept = queries[at].lock().expect("no test failed in it");
        for query in kept.iter_mut() {
            z_query_drop(z_query_move(query));
        }
    };
    let joins = |at: usize| {
        world.peer_next_open();
        let node = world.dialling();
        let on = view(c"mix/a/*/@adv/**");
        let mut closure: z_owned_closure_query_t = core::mem::zeroed();
        let context = core::ptr::from_ref(&queries[at]).cast_mut().cast();
        assert_eq!(
            z_closure_query(&mut closure, Some(keeps), None, context),
            Z_OK
        );
        let declared = z_declare_background_queryable(
            z_session_loan(node.place()),
            z_view_keyexpr_loan(&on),
            z_closure_query_move(&mut closure),
            core::ptr::null(),
        );
        assert_eq!(declared, Z_OK);
        node
    };
    let full = matches!(leaves, Leaves::AskedLater | Leaves::Goes);
    let [first, second, last] = [0, 1, 2].map(joins);
    world.turns_to_rest();
    let turns = || {
        for _ in 0..64 {
            world.turn();
        }
    };
    let mut puts = Vec::new();
    if full {
        for node in [&second, &last] {
            world.stop_reading(node, 0);
        }
        // Till no request finds room, the first node reading what it is sent: a put to the last byte of
        // it, each of which waits, would take longer than a lease.
        for bytes in [4_000, 1_000, 64] {
            turns();
            let since_ms = world.now_ms();
            let filled = (0..FILL_AT_MOST).position(|_| {
                let bytes = sample_of(0, bytes);
                let mut payload: z_owned_bytes_t = core::mem::zeroed();
                let copied = z_bytes_copy_from_buf(&mut payload, bytes.as_ptr(), bytes.len());
                assert_eq!(copied, Z_OK);
                let put = z_put(
                    z_session_loan(own.place()),
                    z_view_keyexpr_loan(&view(c"beside/one")),
                    z_bytes_move(&mut payload),
                    core::ptr::null(),
                );
                put != Z_OK
            });
            assert!(
                filled.is_some(),
                "CONTROL: a link has no room for {bytes} bytes"
            );
            puts.push((bytes, filled, world.now_ms() - since_ms));
        }
        assert_eq!(faces_up(&own), 3, "CONTROL: the links stand: {puts:?}");
        for node in [&second, &last] {
            assert_eq!(faces_up(node), 1, "CONTROL: its link stands: {puts:?}");
        }
        turns();
    }
    let mut before: z_timestamp_t = core::mem::zeroed();
    let stamped = z_timestamp_new(&mut before, z_session_loan(first.place()));
    assert_eq!(stamped, Z_OK);
    before.time -= 1_000_000 << 32;

    let dated = Box::new(Dated {
        world: Arc::clone(&world),
        heard: Mutex::default(),
    });
    let from_ms = world.now_ms();
    let mut options: ze_advanced_subscriber_options_t = core::mem::zeroed();
    ze_advanced_subscriber_options_default(&mut options);
    options.history.is_enabled = true;
    options.query_timeout_ms = LIMIT_MS;
    let mut closure = z_moved_closure_sample_t {
        _this: z_owned_closure_sample_t {
            context: core::ptr::from_ref(&*dated).cast_mut().cast(),
            call: Some(on_dated),
            drop: None,
        },
    };
    let every = view(c"mix/a/*");
    let mut subscriber: ze_owned_advanced_subscriber_t = core::mem::zeroed();
    let declared = ze_declare_advanced_subscriber(
        z_session_loan(own.place()),
        &mut subscriber,
        z_view_keyexpr_loan(&every),
        &mut closure,
        &mut options,
    );
    assert_eq!(declared, Z_OK);
    turns();
    let beside = usize::from(!full);
    assert_eq!(asked(), [1, beside, beside], "CONTROL: {leaves:?}: asked");
    let gives = |ask: usize, nth: usize| {
        let kept = queries[0].lock().expect("no test failed in it");
        drips(&kept[ask], nth, &before);
    };
    gives(0, 1);
    turns();

    let mut last = Some(last);
    if full {
        for node in [Some(&second), last.as_ref()].into_iter().flatten() {
            let ms = world.now_ms() - from_ms;
            assert_eq!(
                faces_up(node),
                1,
                "CONTROL: its link stands after {ms} ms: {puts:?}"
            );
        }
        world.reads_again(&second);
        if leaves == Leaves::AskedLater {
            last.iter().for_each(|last| world.reads_again(last));
        }
        turns();
        if leaves == Leaves::Goes {
            last.take().into_iter().for_each(|last| world.let_go(last));
        }
        turns();
        assert_eq!(asked(), [1, 0, 0], "CONTROL: {leaves:?}: while one answers");
        let up = 3 - usize::from(leaves == Leaves::Goes);
        let ms = world.now_ms() - from_ms;
        assert_eq!(
            faces_up(&own),
            up,
            "CONTROL: {leaves:?}: links after {ms} ms"
        );
        assert!(
            ms < LIMIT_MS,
            "CONTROL: {leaves:?}: in the time of the get, {ms} ms"
        );
    } else {
        answered(1);
        if leaves == Leaves::Answers {
            answered(2);
        }
        // Past the time of the get.
        while asked()[0] < 2 && world.now_ms() < from_ms + 2 * LIMIT_MS {
            world.turn();
            world.advance_ms(10);
        }
        assert_eq!(
            asked()[0],
            2,
            "CONTROL: {leaves:?}: the first is asked again"
        );
    }
    let ask = asked()[0] - 1;
    for nth in 1..=3 {
        gives(ask, nth);
    }
    answered(0);
    let answered_ms = world.now_ms();
    while world.now_ms() < answered_ms + 3 * LIMIT_MS {
        // What only time brings is no unrest of the world.
        world.turn();
        world.turns_to_rest();
        if full {
            [1, 2].into_iter().for_each(&answered);
        }
        world.advance_ms(100);
    }
    let came = (asked(), counted_lost(&subscriber));
    let heard: Vec<usize> = dated.heard.lock().expect("no test failed in it")[2]
        .iter()
        .map(|(nth, _)| *nth)
        .collect();
    assert_eq!(
        heard,
        [1, 2, 3],
        "CONTROL: {leaves:?}: what the first gave, {came:?}"
    );
    [0, 1, 2].into_iter().for_each(&answered);
    ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut subscriber));
    world.turns_to_rest();
    world.end([first, second].into_iter().chain(last).chain([own]));
    came
}

/// The history of a node that was asked and said nothing to the end is counted one that came short, though
/// another node, whose answer stopped, is asked again and gives all of its own; and nothing is counted of a
/// node that answered with nothing. Turned red by a get whose time ran out that counts nothing where any
/// node of it is asked again (`ask_again`).
#[cfg(all(feature = "local-queryable", feature = "local-subscriber"))]
#[test]
fn no_silent_node_goes_uncounted_beside_one_asked_again() {
    for (leaves, lost) in [(Leaves::Answers, 0), (Leaves::SaysNothing, 1)] {
        // SAFETY: the handles are of that frame, over sessions of its world's.
        let came = unsafe { counted_beside(leaves) };
        assert_eq!(came, ([2, 1, 1], lost), "{leaves:?}");
    }
}

/// The history of a node whose link had no room for the request, and ended before it could be asked, is
/// counted one that came short, though another whose link lacked room beside it is asked; and nothing is
/// counted where both are. Turned red by a get that lets go of the leg of a link that lacks room as
/// another has some (`SessionTables::links_have_room`), so the loss of the first is told to nobody.
#[cfg(all(feature = "local-queryable", feature = "local-subscriber"))]
#[test]
fn no_node_that_goes_unasked_beside_one_with_room_goes_uncounted() {
    for (leaves, asks, lost) in [(Leaves::AskedLater, 1, 0), (Leaves::Goes, 0, 1)] {
        // SAFETY: the handles are of that frame, over sessions of its world's.
        let came = unsafe { counted_beside(leaves) };
        assert_eq!(came, ([1, 1, asks], lost), "{leaves:?}");
    }
}

/// What a subscriber heard of a node that puts a value every [`DRIP_MS`] and whose program answers the
/// query of its history on and on, with one value as often: of each value put its number, and how long
/// after it was put it was heard, in milliseconds; how many were put; and how many it counts lost.
#[cfg(all(feature = "local-queryable", feature = "local-subscriber"))]
unsafe fn heard_of_an_endless_node(
    numbered: bool,
    limit_ms: u64,
) -> (Vec<(usize, u64)>, usize, u64) {
    const CACHED: usize = 10;
    let world = World::moving(STEP_MS);
    let own = world.listening();
    world.peer_next_open();
    let other = world.dialling();
    let queries = Queries::default();
    let dated = Box::new(Dated {
        world: Arc::clone(&world),
        heard: Mutex::default(),
    });
    let mut publisher = publisher_on(&other, c"mix/a/8", CACHED, numbered);
    let on = view(c"mix/a/*/@adv/**");
    let mut closure: z_owned_closure_query_t = core::mem::zeroed();
    let context = core::ptr::from_ref(&queries).cast_mut().cast();
    assert_eq!(
        z_closure_query(&mut closure, Some(keeps), None, context),
        Z_OK
    );
    let declared = z_declare_background_queryable(
        z_session_loan(other.place()),
        z_view_keyexpr_loan(&on),
        z_closure_query_move(&mut closure),
        core::ptr::null(),
    );
    assert_eq!(declared, Z_OK);
    world.turns_to_rest();
    let mut before: z_timestamp_t = core::mem::zeroed();
    let stamped = z_timestamp_new(&mut before, z_session_loan(other.place()));
    assert_eq!(stamped, Z_OK);
    before.time -= 1_000_000 << 32;

    let mut options: ze_advanced_subscriber_options_t = core::mem::zeroed();
    ze_advanced_subscriber_options_default(&mut options);
    options.history.is_enabled = true;
    options.query_timeout_ms = limit_ms;
    let mut closure = z_moved_closure_sample_t {
        _this: z_owned_closure_sample_t {
            context: core::ptr::from_ref(&*dated).cast_mut().cast(),
            call: Some(on_dated),
            drop: None,
        },
    };
    let every = view(c"mix/a/*");
    let mut subscriber: ze_owned_advanced_subscriber_t = core::mem::zeroed();
    let declared = ze_declare_advanced_subscriber(
        z_session_loan(own.place()),
        &mut subscriber,
        z_view_keyexpr_loan(&every),
        &mut closure,
        &mut options,
    );
    assert_eq!(declared, Z_OK);
    world.turns_to_rest();
    let asks = || queries.lock().expect("no test failed in it").len();
    assert_eq!(asks(), 1, "CONTROL: its history was asked for");

    let puts = (12 * limit_ms / DRIP_MS) as usize;
    let mut put_at = Vec::new();
    for nth in 1..=puts {
        let by_ms = world.now_ms() + DRIP_MS;
        put_at.push(world.now_ms());
        assert_eq!(put_on(&publisher, nth, SHORT), Z_OK);
        for query in queries.lock().expect("no test failed in it").iter() {
            drips(query, nth, &before);
        }
        world.turns_to_rest();
        world.advance_ms(by_ms.saturating_sub(world.now_ms()));
    }
    let heard = dated.heard.lock().expect("no test failed in it")[0]
        .iter()
        .map(|&(nth, at_ms)| (nth, at_ms - put_at[nth - 1]))
        .collect();
    let lost = counted_lost(&subscriber);
    for mut query in core::mem::take(&mut *queries.lock().expect("no test failed in it")) {
        z_query_drop(z_query_move(&mut query));
    }
    ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut subscriber));
    let moved = ze_advanced_publisher_move(&mut publisher);
    assert_eq!(ze_undeclare_advanced_publisher(moved), Z_OK);
    world.turns_to_rest();
    world.end([other, own]);
    (heard, puts, lost)
}

/// What a node puts is heard, numbered or not, though it never ends its answer to the history it is
/// asked: all of it once and in order, the first after ten limits of the get and from there on as it is
/// put, with something counted lost. Turned red by a history waited for as long as it is answered
/// (`State::next_waited_out`), which hands on none of it and says nothing.
#[cfg(all(feature = "local-queryable", feature = "local-subscriber"))]
#[test]
fn a_node_that_never_ends_its_answer_is_heard_after_ten_limits() {
    const LIMIT_MS: u64 = 3_000;
    for numbered in [true, false] {
        // SAFETY: the handles are of that frame, over sessions of its world's.
        let (heard, puts, lost) = unsafe { heard_of_an_endless_node(numbered, LIMIT_MS) };
        let numbers: Vec<usize> = heard.iter().map(|(nth, _)| *nth).collect();
        let all: Vec<usize> = (1..=puts).collect();
        assert_eq!(numbers, all, "numbered {numbered}");
        let longest = heard.iter().map(|(_, waited)| *waited).max();
        assert!(
            longest.is_some_and(|ms| ms < 11 * LIMIT_MS),
            "numbered {numbered}: {longest:?} ms"
        );
        let last = heard.last().map(|(_, waited)| *waited);
        assert!(
            last.is_some_and(|ms| ms < DRIP_MS),
            "numbered {numbered}: {last:?} ms"
        );
        assert_ne!(lost, 0, "numbered {numbered}: told of");
    }
}
