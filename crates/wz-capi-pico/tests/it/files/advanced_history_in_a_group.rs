// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What an advanced subscriber that joins a group late is handed of its publisher's cache, and in how
//! many datagrams: a socket is charged for each datagram it holds and not for its bytes alone, so an
//! answer of small ones fills a receive buffer many times its size could.
//!
//! The members are sessions of the simulated world (`crate::world`) in a group of the program's
//! transport (`crate::streams`): every wait is a count of turns.

#![cfg(all(
    feature = "advanced",
    feature = "replay-cache",
    feature = "unstable-api",
    feature = "peer",
    feature = "multicast-transport",
    feature = "link-udp",
    feature = "query",
    feature = "queryable",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "session-groups"
))]

use std::ffi::{c_void, CStr};
#[cfg(feature = "link-tcp")]
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

use wz_capi_pico::advanced::*;
use wz_capi_pico::query::{z_loaned_query_t, z_owned_query_t, z_query_clone};
#[cfg(feature = "link-tcp")]
use wz_capi_pico::sample_miss::{ze_closure_miss, ze_closure_miss_move, ze_miss_t};
use wz_capi_pico::*;

use crate::streams::Streams;
use crate::world::{Node, World};

/// The group both members join. Synthetic: no socket is opened.
const GROUP: &CStr = c"udp/239.20.0.9:7447#iface=lan7";
const KEY: &CStr = c"demo/group/history";
/// The bytes a small socket keeps for a session that has not read them.
const SOCKET: usize = 4 * 1_500;
/// The bytes of each value.
const BYTES: usize = 64;
/// The values the cache keeps: twice what an asker's link and a small socket behind it hold together,
/// whatever the build lets the link hold.
const KEPT: usize = {
    let held = wz_session_core::caps::APP_LINK_QUEUE_BYTES + SOCKET;
    let past = 2 * held / BYTES;
    if past < 400 {
        400
    } else {
        past
    }
};
/// What each value begins with, by which it is found in a datagram.
const MARK: &[u8; 8] = b"history:";
/// The values a cache beside another member keeps.
const HELD: usize = 3;
/// How long a history is waited for.
const TIMEOUT_MS: u64 = 5_000;
/// Fewer than a datagram of the least batch a group opens with holds of them.
const EACH_DATAGRAM: usize = 8;

type Told = Mutex<Vec<usize>>;

/// The `at`th value.
fn value(at: usize) -> [u8; BYTES] {
    let mut value = [0x5a; BYTES];
    value[..8].copy_from_slice(MARK);
    value[8..16].copy_from_slice(&(at as u64).to_le_bytes());
    value
}

/// The values `datagram` carries, by their count, in order.
fn values_in(datagram: &[u8]) -> Vec<usize> {
    datagram
        .windows(16)
        .filter(|at| at.starts_with(MARK))
        .map(|at| u64::from_le_bytes(at[8..].try_into().unwrap()) as usize)
        .collect()
}

unsafe extern "C" fn on_sample(sample: *const z_loaned_sample_t, told: *mut c_void) {
    let told = &*told.cast_const().cast::<Told>();
    let mut slice = std::mem::zeroed();
    assert_eq!(z_bytes_to_slice(z_sample_payload(sample), &mut slice), Z_OK);
    let loan = z_slice_loan(&slice);
    let bytes = std::slice::from_raw_parts(z_slice_data(loan), z_slice_len(loan));
    let at = values_in(bytes).first().copied().unwrap_or(usize::MAX);
    let whole = at < KEPT && bytes == value(at);
    told.lock()
        .unwrap()
        .push(if whole { at } else { usize::MAX });
    z_slice_drop(z_slice_move(&mut slice));
}

unsafe fn key() -> z_view_keyexpr_t {
    let mut key: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut key, KEY.as_ptr()), Z_OK);
    key
}

/// A session of `world` in the group over `streams`, which tells its declarations at a pace where
/// `paced`.
unsafe fn member(world: &World, streams: &std::sync::Arc<Streams>, paced: bool) -> Node {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    #[cfg(feature = "config-policy")]
    if paced {
        let on = wz_capi_pico::config_policy::zext_config_set_policy(
            z_config_loan_mut(&mut cfg),
            c"declaration-sync-pacing".as_ptr(),
            c"on".as_ptr(),
        );
        assert_eq!(on, Z_OK);
    }
    #[cfg(not(feature = "config-policy"))]
    assert!(!paced, "no build without the policies paces a session");
    streams
        .open_with(world, &mut cfg, &[(Z_CONFIG_LISTEN_KEY, GROUP)])
        .expect("a member opens")
}

/// A publisher of `node` whose cache is full of the first `kept` values, which says their numbers where
/// they are `numbered`.
unsafe fn full_cache(node: &Node, kept: usize, numbered: bool) -> ze_owned_advanced_publisher_t {
    let mut options: ze_advanced_publisher_options_t = std::mem::zeroed();
    ze_advanced_publisher_options_default(&mut options);
    options.cache.is_enabled = true;
    options.cache.max_samples = kept;
    options.sample_miss_detection.is_enabled = numbered;
    options.publisher_detection = true;
    let mut publisher: ze_owned_advanced_publisher_t = std::mem::zeroed();
    let declared = ze_declare_advanced_publisher(
        z_session_loan(&**node),
        &mut publisher,
        z_view_keyexpr_loan(&key()),
        &options,
    );
    assert_eq!(declared, Z_OK);
    (0..kept).for_each(|at| put(&publisher, at));
    publisher
}

/// Put the `at`th value: it is kept, whomever it reached.
unsafe fn put(publisher: &ze_owned_advanced_publisher_t, at: usize) {
    let mut payload = std::mem::zeroed();
    let copied = z_bytes_copy_from_buf(&mut payload, value(at).as_ptr(), BYTES);
    assert_eq!(copied, Z_OK);
    let _ = ze_advanced_publisher_put(
        ze_advanced_publisher_loan(publisher),
        z_bytes_move(&mut payload),
        std::ptr::null_mut(),
    );
}

/// A subscriber of `node` that asks for what was put before it, each question over in `limit_ms`, and of
/// each publisher it hears the token of where it `detects`; `told` is told.
unsafe fn late(
    node: &Node,
    told: &Told,
    limit_ms: u64,
    detects: bool,
) -> ze_owned_advanced_subscriber_t {
    let mut options: ze_advanced_subscriber_options_t = std::mem::zeroed();
    ze_advanced_subscriber_options_default(&mut options);
    options.history.is_enabled = true;
    options.history.detect_late_publishers = detects;
    options.query_timeout_ms = limit_ms;
    let mut closure = std::mem::zeroed();
    let context = std::ptr::from_ref(told).cast_mut().cast();
    let made = z_closure_sample(&mut closure, Some(on_sample), None, context);
    assert_eq!(made, Z_OK);
    let mut subscriber: ze_owned_advanced_subscriber_t = std::mem::zeroed();
    let declared = ze_declare_advanced_subscriber(
        z_session_loan(&**node),
        &mut subscriber,
        z_view_keyexpr_loan(&key()),
        z_closure_sample_move(&mut closure),
        &mut options,
    );
    assert_eq!(declared, Z_OK);
    subscriber
}

/// What the cache of a member in the group left in, asked for its history by a member that came late,
/// each datagram's values in order, and what the asker's subscriber was told. The asker's stack keeps
/// `keeps` bytes its session has not read yet, as a socket does, and loses what comes past them. The
/// cache's session tells its declarations at a pace where `paced` (`declaration-sync-pacing`), a burst
/// of the default limit in each millisecond.
fn asked_late(paced: bool, keeps: usize) -> (Vec<Vec<usize>>, Vec<usize>) {
    let told = Told::default();
    let world = World::new();
    let streams = Streams::new();
    streams.keep_refused(keeps);
    // SAFETY: each handle is made here and let go of once; `told` outlives the subscriber.
    let answers = unsafe {
        let serving = streams.next_session();
        streams.record_next();
        let holds = member(&world, &streams, paced);
        let mut publisher = full_cache(&holds, KEPT, false);
        world.for_ms(100);
        let live = streams.sent_by(serving).len();
        let asks = member(&world, &streams, false);
        world.until("the members to meet", || {
            [&holds, &asks]
                .iter()
                .all(|node| crate::group_peers::members(node).len() == 1)
        });
        let mut subscriber = late(&asks, &told, TIMEOUT_MS, false);
        world.for_ms(TIMEOUT_MS);

        let sent = streams.sent_by(serving);
        let answers = sent[live..].iter().map(|sent| values_in(sent));
        let answers = answers.filter(|values| !values.is_empty()).collect();

        let retracted =
            ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut subscriber));
        assert_eq!(retracted, Z_OK);
        let retracted = ze_undeclare_advanced_publisher(ze_advanced_publisher_move(&mut publisher));
        assert_eq!(retracted, Z_OK);
        world.close(asks);
        world.close(holds);
        answers
    };
    let heard = told.lock().unwrap().clone();
    (answers, heard)
}

/// What a second member does with each question it is asked, beside the one whose cache answers it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Beside {
    /// It ends each with nothing said.
    Ends,
    /// It keeps each to the end: what it holds is not heard of.
    Keeps,
    /// It leaves the group with the first of them unanswered.
    Leaves,
    /// So do it and one more.
    TwoLeave,
    /// Its program stops with the first of them unanswered, and its lease runs out.
    Dies,
    /// It leaves so, and a node comes in the time of the question, as one that is back does: it is asked.
    LeavesOneComes,
}

/// The questions a member keeps, or with none those it ended.
type Kept = Mutex<(Vec<z_owned_query_t>, usize)>;

unsafe extern "C" fn keeps(query: *const z_loaned_query_t, kept: *mut c_void) {
    let kept = &*kept.cast_const().cast::<Kept>();
    let mut own: z_owned_query_t = std::mem::zeroed();
    assert_eq!(z_query_clone(&mut own, query), Z_OK);
    kept.lock().unwrap().0.push(own);
}

unsafe extern "C" fn ends(_: *const z_loaned_query_t, kept: *mut c_void) {
    (*kept.cast_const().cast::<Kept>()).lock().unwrap().1 += 1;
}

/// A queryable of `node` that gives `kept` each question asked of the caches of the key, and keeps it where
/// it `keeps_them`.
unsafe fn declare_other(node: &Node, kept: &Kept, keeps_them: bool) {
    let mut asked: z_view_keyexpr_t = std::mem::zeroed();
    let on = z_view_keyexpr_from_str(&mut asked, c"demo/group/history/@adv/**".as_ptr());
    assert_eq!(on, Z_OK);
    let call = if keeps_them { keeps } else { ends };
    let mut closure = std::mem::zeroed();
    let context = std::ptr::from_ref(kept).cast_mut().cast();
    let made = z_closure_query(&mut closure, Some(call), None, context);
    assert_eq!(made, Z_OK);
    let declared = z_declare_background_queryable(
        z_session_loan(&**node),
        z_view_keyexpr_loan(&asked),
        z_closure_query_move(&mut closure),
        std::ptr::null(),
    );
    assert_eq!(declared, Z_OK);
}

/// Turn `world` until each of `nodes` holds the others for members of its group.
unsafe fn meet(world: &World, nodes: &[&Node]) {
    let others = nodes.len() - 1;
    world.until("the members to meet", || {
        (nodes.iter()).all(|node| crate::group_peers::members(node).len() == others)
    });
}

/// How many losses `subscriber` counts that no number names.
unsafe fn counted(subscriber: &ze_owned_advanced_subscriber_t) -> u32 {
    let mut losses = zext_advanced_subscriber_losses_t {
        struct_size: size_of::<zext_advanced_subscriber_losses_t>(),
        ..std::mem::zeroed()
    };
    let read =
        zext_advanced_subscriber_get_losses(ze_advanced_subscriber_loan(subscriber), &mut losses);
    assert_eq!(read, Z_OK);
    losses.unattributed as u32
}

/// Take back `subscriber` and `publisher`, let go of the questions `kept`, and close `nodes`.
unsafe fn over(
    world: &World,
    mut subscriber: ze_owned_advanced_subscriber_t,
    mut publisher: ze_owned_advanced_publisher_t,
    kept: &Kept,
    nodes: impl IntoIterator<Item = Node>,
) {
    for mut query in std::mem::take(&mut kept.lock().unwrap().0) {
        z_query_drop(z_query_move(&mut query));
    }
    let retracted = ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut subscriber));
    assert_eq!(retracted, Z_OK);
    let retracted = ze_undeclare_advanced_publisher(ze_advanced_publisher_move(&mut publisher));
    assert_eq!(retracted, Z_OK);
    nodes.into_iter().for_each(|node| world.close(node));
}

/// What a member that came late heard of one whose cache keeps so many values, `numbered` or with a time
/// alone, and that puts two more once the history's time is over, and how many it counts lost: another does
/// `beside` with each question, each over in `limit_ms`, and one more comes to the group while the first
/// is out where `joins`.
fn beside_another(beside: Beside, joins: bool, limit_ms: u64, numbered: bool) -> (Vec<usize>, u32) {
    let (told, kept) = (Told::default(), Kept::default());
    let world = World::new();
    let streams = Streams::new();
    streams.keep_refused(KEPT * 1_024);
    // SAFETY: each handle is made here and let go of once; `told` and `kept` outlive what lends them.
    let lost = unsafe {
        let holds = member(&world, &streams, false);
        let publisher = full_cache(&holds, HELD, numbered);
        let others = 1 + usize::from(beside == Beside::TwoLeave);
        let mut others: Vec<Node> = (0..others)
            .map(|_| {
                let node = member(&world, &streams, false);
                declare_other(&node, &kept, beside != Beside::Ends);
                node
            })
            .collect();
        let asks = member(&world, &streams, false);
        let all: Vec<&Node> = others.iter().chain([&holds, &asks]).collect();
        meet(&world, &all);
        let subscriber = late(&asks, &told, limit_ms, false);
        world.until("the others to be asked", || {
            let kept = kept.lock().unwrap();
            kept.0.len() + kept.1 >= others.len()
        });
        let mut later = joins.then(|| member(&world, &streams, false));
        match beside {
            Beside::Leaves | Beside::TwoLeave | Beside::LeavesOneComes => {
                others.drain(..).for_each(|node| world.close(node));
            }
            Beside::Dies => world.stands(&others[0]),
            Beside::Ends | Beside::Keeps => {}
        }
        if beside == Beside::LeavesOneComes {
            world.for_ms(100);
            later = Some(member(&world, &streams, false));
        }
        world.for_ms(3 * limit_ms);
        for at in HELD..HELD + 2 {
            put(&publisher, at);
            world.for_ms(100);
        }
        let lost = counted(&subscriber);
        let nodes = [asks].into_iter().chain(later).chain(others).chain([holds]);
        over(&world, subscriber, publisher, &kept, nodes);
        lost
    };
    let heard = told.lock().unwrap().clone();
    (heard, lost)
}

/// The history of a member whose own answer ends is no debt of it, and that of each other that was asked
/// is until its node ends its answer: a member that keeps the question to its end, leaves with it or dies
/// of it is counted, one history that came short, whatever the numbers or the times of another's values
/// tell, and whoever comes to the group meanwhile, who was asked nothing. Not where one left and a node
/// comes to ask in its place, as beside a link that ended. The CONTROL is a member that ends each
/// question: none is counted. Turned red by a group's leg that names nobody
/// (`Session::tell_legs`) as a question ends that no silence is shorter than, by questions given up for
/// silent that name nobody, by a question that goes on past the member that left with it
/// (`SessionTables::end_left`), by a member that said its Final or came since named as silent, and by one
/// counted as the node of the numbers that came.
#[test]
fn a_member_that_keeps_the_question_is_counted_beside_one_that_answers() {
    let _program = crate::programs::admit();
    const PAST_LEASE_MS: u64 = 3 * wz_session_core::caps::PICO_LEASE_MS as u64;
    let mut wrong = Vec::new();
    let sides = [Beside::Ends, Beside::Keeps].into_iter();
    let alone = sides
        .clone()
        .chain([Beside::Leaves, Beside::TwoLeave, Beside::LeavesOneComes]);
    let runs = [500, TIMEOUT_MS]
        .into_iter()
        .flat_map(|limit_ms| alone.clone().map(move |beside| (beside, false, limit_ms)))
        .chain(sides.map(|beside| (beside, true, TIMEOUT_MS)))
        .chain([(Beside::Dies, false, PAST_LEASE_MS)]);
    for (beside, joins, limit_ms) in runs {
        for numbered in [true, false] {
            let (heard, lost) = beside_another(beside, joins, limit_ms, numbered);
            let whole: Vec<usize> = (0..HELD + 2).collect();
            let expected = u32::from(!matches!(beside, Beside::Ends | Beside::LeavesOneComes));
            if (&heard, lost) != (&whole, expected) {
                wrong.push(format!(
                    "{beside:?}, joins {joins}, {limit_ms} ms, numbered {numbered}: {heard:?}, \
                     {lost} not {expected}"
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A member whose program stands before its cache is asked and puts on meanwhile: its history is counted,
/// one that came short, from the end of the question on, and no number it puts after tells that nothing was
/// before the first that came, as its cache said nothing. Turned red by the end of a question that its node
/// did not answer read as an answer that brought nothing (`State::note_ends`).
#[test]
fn a_member_that_never_answers_stays_counted_past_the_numbers_it_puts() {
    let _program = crate::programs::admit();
    // Within a question's silence, and asked again in it for as long as a lease.
    const LIMITS_MS: [u64; 2] = [1_000, wz_session_core::caps::PICO_LEASE_MS as u64];
    let mut wrong = Vec::new();
    // Whether the values are numbered, the subscriber detects a late publisher, and its member was there
    // before the publisher, whose token it heard as it was declared.
    let kinds = (0..8).map(|kind: u8| [kind & 1 != 0, kind & 2 != 0, kind & 4 != 0]);
    let runs = kinds.flat_map(|kind| LIMITS_MS.map(|limit_ms| (limit_ms, kind)));
    for (limit_ms, [numbered, detects, stood]) in runs {
        let every_ms = limit_ms / 10;
        let (told, kept) = (Told::default(), Kept::default());
        let world = World::new();
        let streams = Streams::new();
        streams.keep_refused(KEPT * 1_024);
        // SAFETY: each handle is made here and let go of once; `told` and `kept` outlive what lends them.
        unsafe {
            let holds = member(&world, &streams, false);
            let asks = stood.then(|| member(&world, &streams, false));
            asks.iter().for_each(|asks| meet(&world, &[&holds, asks]));
            let publisher = full_cache(&holds, HELD, numbered);
            let asks = asks.unwrap_or_else(|| member(&world, &streams, false));
            meet(&world, &[&holds, &asks]);
            world.for_ms(100);
            world.stands(&holds);
            let subscriber = late(&asks, &told, limit_ms, detects);
            let mut counts = Vec::new();
            let puts = 40;
            for at in HELD..HELD + puts {
                put(&publisher, at);
                world.for_ms(every_ms);
                counts.push(counted(&subscriber));
            }
            counts.dedup();
            let heard = told.lock().unwrap().clone();
            let live: Vec<usize> = (HELD..HELD + puts).collect();
            if (&counts[..], &heard) != (&[0, 1], &live) {
                wrong.push(format!(
                    "{limit_ms} ms, numbered {numbered}, detects {detects}, stood {stood}: \
                     counted {counts:?}, {heard:?}"
                ));
            }
            world.goes_on(&holds);
            over(&world, subscriber, publisher, &kept, [asks, holds]);
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// What a publisher that came after the subscriber puts is handed on once its own cache gave all of its
/// answer, and not once another member, whose cache keeps its questions, was waited for. Turned red by a
/// question of one source's history that every member of its group is waited for (`ask_node_of`).
#[cfg(feature = "get-to-peer")]
#[test]
fn a_late_publishers_values_wait_for_its_own_answer_alone() {
    let _program = crate::programs::admit();
    const LIMIT_MS: u64 = 1_000;
    let mut wrong = Vec::new();
    for numbered in [true, false] {
        let (told, kept) = (Told::default(), Kept::default());
        let world = World::new();
        let streams = Streams::new();
        streams.keep_refused(KEPT * 1_024);
        // SAFETY: each handle is made here and let go of once; `told` and `kept` outlive what lends them.
        unsafe {
            let silent = member(&world, &streams, false);
            declare_other(&silent, &kept, true);
            let holds = member(&world, &streams, false);
            let asks = member(&world, &streams, false);
            meet(&world, &[&silent, &holds, &asks]);
            let subscriber = late(&asks, &told, LIMIT_MS, true);
            world.for_ms(6 * LIMIT_MS);
            let before = counted(&subscriber);
            let publisher = full_cache(&holds, HELD, numbered);
            world.for_ms(LIMIT_MS / 10);
            put(&publisher, HELD);
            world.for_ms(LIMIT_MS / 10);
            let soon = told.lock().unwrap().clone();
            world.for_ms(6 * LIMIT_MS);
            let counts = (before, counted(&subscriber));
            let whole: Vec<usize> = (0..=HELD).collect();
            if (&soon, counts) != (&whole, (1, 1)) {
                wrong.push(format!(
                    "numbered {numbered}: heard {soon:?}, counted {counts:?}"
                ));
            }
            over(&world, subscriber, publisher, &kept, [asks, holds, silent]);
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[cfg(feature = "link-tcp")]
unsafe extern "C" fn on_nothing(_: *const z_loaned_sample_t, _: *mut c_void) {}

/// What the values of [`two_linked`]'s publishers were heard as: whose, and its place.
#[cfg(feature = "link-tcp")]
type Placed = Mutex<[Vec<usize>; 2]>;

#[cfg(feature = "link-tcp")]
unsafe extern "C" fn on_placed(sample: *const z_loaned_sample_t, placed: *mut c_void) {
    let mut slice = std::mem::zeroed();
    assert_eq!(z_bytes_to_slice(z_sample_payload(sample), &mut slice), Z_OK);
    let bytes = *z_slice_data(z_slice_loan(&slice)).cast::<[u8; 3]>();
    z_slice_drop(z_slice_move(&mut slice));
    let placed = &*placed.cast_const().cast::<Placed>();
    let at = u16::from_le_bytes([bytes[1], bytes[2]]);
    placed.lock().unwrap()[usize::from(bytes[0])].push(usize::from(at));
}

/// The values the second publisher of [`two_linked`] keeps, and those it puts since.
#[cfg(feature = "link-tcp")]
const KEEPS: usize = 20;
/// The bytes of each value the first publisher of [`two_linked`] puts.
#[cfg(feature = "link-tcp")]
const LARGE: usize = 4_000;
#[cfg(feature = "link-tcp")]
const SINCE: usize = 5;

/// How the second publisher of [`two_linked`] is not heard of to the end of its history.
#[cfg(feature = "link-tcp")]
#[derive(Clone, Copy, Debug, PartialEq)]
enum Falls {
    /// Its program stands before it is asked, and puts on.
    Silent,
    /// Its link takes this many sends more, then no other till the end, and it puts after that.
    Full(usize),
    /// Its link takes this many sends more, then its program stands and puts on.
    Stands(usize),
}

/// What [`two_linked`] saw.
#[cfg(feature = "link-tcp")]
struct Seen {
    /// The places of the values heard of each publisher.
    heard: [Vec<usize>; 2],
    /// How many values were told missed, by their numbers.
    missed: u32,
    /// Each count that was read in turn.
    counts: Vec<u32>,
    /// The places of the second's values whose put the link had no room for.
    refused: Vec<usize>,
}

#[cfg(feature = "link-tcp")]
unsafe extern "C" fn on_miss(miss: *const ze_miss_t, missed: *mut c_void) {
    let missed = &*missed.cast_const().cast::<AtomicU32>();
    missed.fetch_add((*miss).nb, Ordering::Relaxed);
}

/// What a subscriber heard and counted of two publishers with numbers, a link to the node of each, whose
/// history it asks for as the second's program `falls` short of it: the first keeps `many` of [`LARGE`]
/// bytes and says them at once.
#[cfg(feature = "link-tcp")]
fn two_linked(many: usize, falls: Falls) -> Seen {
    const LIMIT_MS: u64 = 1_000;
    const EVERY_MS: u64 = 100;
    /// How long the second's program stands.
    const STANDS_MS: u64 = 4_000;
    /// The index of the second's transport.
    const SECOND: usize = 2;
    let placed = Placed::default();
    let missed = AtomicU32::new(0);
    let world = World::new();
    let streams = Streams::new();
    streams.keep_refused(2 * (many + KEEPS) * LARGE);
    // SAFETY: each handle is made here and let go of once; `placed` outlives the subscriber.
    let (counts, refused) = unsafe {
        let mut cfg: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut cfg), Z_OK);
        let asks = streams.open_listening(&world, &mut cfg);
        let nodes = [0, 1].map(|_| {
            assert_eq!(z_config_default(&mut cfg), Z_OK);
            streams.open_dialling(&world, &mut cfg)
        });
        world.until("both links to come up", || {
            world.faces_up(&asks) == 2 && nodes.iter().all(|node| world.faces_up(node) == 1)
        });
        let mut options: ze_advanced_publisher_options_t = std::mem::zeroed();
        ze_advanced_publisher_options_default(&mut options);
        options.cache.is_enabled = true;
        options.cache.max_samples = many + KEEPS + SINCE;
        // zenoh-pico's `Z_CONGESTION_CONTROL_BLOCK`: no value of the history is dropped for its link's room.
        options.cache.congestion_control = 1;
        options.sample_miss_detection.is_enabled = true;
        options.publisher_detection = true;
        // Told of before the second's program stands, which hears of no later one that somebody listens.
        let mut every: z_view_keyexpr_t = std::mem::zeroed();
        let on = z_view_keyexpr_from_str(&mut every, c"demo/linked/*".as_ptr());
        assert_eq!(on, Z_OK);
        let mut closure = std::mem::zeroed();
        let made = z_closure_sample(&mut closure, Some(on_nothing), None, std::ptr::null_mut());
        assert_eq!(made, Z_OK);
        let declared = z_declare_background_subscriber(
            z_session_loan(&*asks),
            z_view_keyexpr_loan(&every),
            z_closure_sample_move(&mut closure),
            std::ptr::null(),
        );
        assert_eq!(declared, Z_OK);
        // Each step's work done before the time moves on.
        let pass = |ms: u64| {
            let by_ms = world.now_ms() + ms;
            while world.now_ms() < by_ms {
                world.settle();
                world.advance_ms(1);
            }
        };
        pass(EVERY_MS);
        let keys = [c"demo/linked/0", c"demo/linked/1"];
        let mut publishers = [0, 1].map(|of| {
            let mut key: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut key, keys[of].as_ptr()), Z_OK);
            let mut publisher: ze_owned_advanced_publisher_t = std::mem::zeroed();
            let declared = ze_declare_advanced_publisher(
                z_session_loan(&*nodes[of]),
                &mut publisher,
                z_view_keyexpr_loan(&key),
                &options,
            );
            assert_eq!(declared, Z_OK);
            publisher
        });
        let put = |of: usize, at: usize| {
            let is_long = of == 0 || falls != Falls::Silent && at < KEEPS;
            let mut bytes = vec![0x5a; if is_long { LARGE } else { BYTES }];
            bytes[0] = of as u8;
            bytes[1..3].copy_from_slice(&(at as u16).to_le_bytes());
            let mut payload = std::mem::zeroed();
            let copied = z_bytes_copy_from_buf(&mut payload, bytes.as_ptr(), bytes.len());
            assert_eq!(copied, Z_OK);
            let put = ze_advanced_publisher_put(
                ze_advanced_publisher_loan(&publishers[of]),
                z_bytes_move(&mut payload),
                std::ptr::null_mut(),
            );
            put == Z_OK
        };
        for (of, keeps) in [(0, many), (1, KEEPS)] {
            for at in 0..keeps {
                assert!(put(of, at));
                pass(1);
            }
        }
        match falls {
            Falls::Silent => world.stands(&nodes[1]),
            Falls::Full(sends) | Falls::Stands(sends) => streams.give_room(SECOND, Some(sends)),
        }
        let mut options: ze_advanced_subscriber_options_t = std::mem::zeroed();
        ze_advanced_subscriber_options_default(&mut options);
        options.history.is_enabled = true;
        options.query_timeout_ms = LIMIT_MS;
        let mut closure = std::mem::zeroed();
        let context = std::ptr::from_ref(&placed).cast_mut().cast();
        let made = z_closure_sample(&mut closure, Some(on_placed), None, context);
        assert_eq!(made, Z_OK);
        let mut subscriber: ze_owned_advanced_subscriber_t = std::mem::zeroed();
        let declared = ze_declare_advanced_subscriber(
            z_session_loan(&*asks),
            &mut subscriber,
            z_view_keyexpr_loan(&every),
            z_closure_sample_move(&mut closure),
            &mut options,
        );
        assert_eq!(declared, Z_OK);
        let mut closure = std::mem::zeroed();
        let context = std::ptr::from_ref(&missed).cast_mut().cast();
        let made = ze_closure_miss(&mut closure, Some(on_miss), None, context);
        assert_eq!(made, Z_OK);
        let declared = ze_advanced_subscriber_declare_background_sample_miss_listener(
            ze_advanced_subscriber_loan(&subscriber),
            ze_closure_miss_move(&mut closure),
        );
        assert_eq!(declared, Z_OK);
        let (mut counts, mut refused) = (Vec::new(), Vec::new());
        let end = STANDS_MS / EVERY_MS;
        // A link with no room takes no value put on.
        let puts_from = if matches!(falls, Falls::Full(_)) {
            end + 1
        } else {
            1
        };
        for step in 0..3 * end {
            if step == 1 && matches!(falls, Falls::Stands(_)) {
                world.stands(&nodes[1]);
                streams.give_room(SECOND, None);
            }
            if step == end {
                match falls {
                    Falls::Full(_) => streams.give_room(SECOND, None),
                    Falls::Silent | Falls::Stands(_) => world.goes_on(&nodes[1]),
                }
            }
            if (puts_from..puts_from + SINCE as u64).contains(&step) {
                let at = KEEPS + (step - puts_from) as usize;
                if !put(1, at) {
                    refused.push(at);
                }
            }
            pass(EVERY_MS);
            counts.push(counted(&subscriber));
        }
        counts.dedup();
        let retracted =
            ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut subscriber));
        assert_eq!(retracted, Z_OK);
        for publisher in &mut publishers {
            let retracted = ze_undeclare_advanced_publisher(ze_advanced_publisher_move(publisher));
            assert_eq!(retracted, Z_OK);
        }
        nodes
            .into_iter()
            .chain([asks])
            .for_each(|node| world.close(node));
        (counts, refused)
    };
    let heard = placed.lock().unwrap().clone();
    Seen {
        heard,
        missed: missed.load(Ordering::Relaxed),
        counts,
        refused,
    }
}

/// The history of a node that stands while it is asked is counted, one that came short, and stays so past
/// the numbers it puts, whether another's history is more than the room values wait in or less: what is
/// asked for once more of that one, for the room, says nothing of the node that stands. Turned red by a
/// count left out as another's history was let go of for the room, or taken back by another's numbers.
#[cfg(feature = "link-tcp")]
#[test]
fn a_history_past_the_room_hides_no_other_that_never_came() {
    let _program = crate::programs::admit();
    let mut wrong = Vec::new();
    // As many as leave room in the MiB values wait in, and past it.
    for many in [20, 240, 260, 280, 400] {
        let seen = two_linked(many, Falls::Silent);
        let [first, second] = &seen.heard;
        let kept: Vec<usize> = (0..many).collect();
        let since: Vec<usize> = (KEEPS..KEEPS + SINCE).collect();
        if (first, second, &seen.counts[..], seen.missed) != (&kept, &since, &[0, 1], 0) {
            wrong.push(format!(
                "{many} kept: {} heard, {second:?}, counted {:?}, missed {}",
                first.len(),
                seen.counts,
                seen.missed
            ));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Of a node whose history comes in part, what never came is told missed by the numbers past it, and what
/// came before the first number heard, which none tells of, is counted, one history: neither twice, and
/// whether another's history is more than the room values wait in or less. Turned red by a history given
/// up that is neither counted nor told missed, or one that is both.
#[cfg(feature = "link-tcp")]
#[test]
fn a_history_past_the_room_hides_no_other_that_came_in_part() {
    let _program = crate::programs::admit();
    let mut wrong = Vec::new();
    // As many as leave room in the MiB values wait in, and past it.
    for many in [20, 400] {
        for falls in [1, 2].map(|sends| [Falls::Full(sends), Falls::Stands(sends)]) {
            for falls in falls {
                let seen = two_linked(many, falls);
                let [first, second] = &seen.heard;
                let is_whole = first.iter().copied().eq(0..many);
                let in_order = second.windows(2).all(|two| two[0] < two[1]);
                let live = (KEEPS..KEEPS + SINCE).filter(|at| !seen.refused.contains(at));
                let live_came = live.eq(second.iter().copied().filter(|&at| at >= KEEPS));
                let unheard = KEEPS - second.iter().filter(|&&at| at < KEEPS).count();
                let before = second.first().map_or(KEEPS, |&at| at.min(KEEPS));
                // What lacks the last value of it is told by none past that till the wait for it is over
                // where its link stays full, so it is counted then, and taken back as the numbers tell it.
                let lacks_the_last = !second.contains(&(KEEPS - 1));
                let counts: &[u32] = match (before, falls) {
                    (0, Falls::Full(_)) if lacks_the_last => &[0, 1, 0],
                    (0, _) => &[0],
                    _ => &[0, 1],
                };
                if !(is_whole && in_order && live_came && unheard > 0)
                    || (seen.missed as usize, &seen.counts[..]) != (unheard - before, counts)
                {
                    wrong.push(format!(
                        "{many} kept, {falls:?}: {} heard, {second:?}, counted {:?}, missed {}, refused {:?}",
                        first.len(),
                        seen.counts,
                        seen.missed,
                        seen.refused
                    ));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Every value, in the order put.
fn whole() -> Vec<usize> {
    (0..KEPT).collect()
}

/// The history a late member asks a group for leaves its cache with as many values in each datagram
/// as it holds, every value once and in order, and is handed to the subscriber whole. Turned red by a
/// cache whose every answer is a datagram of its own on a group, by a run of answers that skips one
/// or says one twice, and by one past what a datagram holds, which would leave in pieces.
#[test]
fn a_late_members_history_fills_the_datagrams_it_leaves_in() {
    let _program = crate::programs::admit();
    let (answers, heard) = asked_late(false, KEPT * 1_024);
    assert_eq!(answers.concat(), whole());
    assert_eq!(heard, whole());
    let datagrams = answers.len();
    assert!(
        datagrams * EACH_DATAGRAM <= KEPT,
        "{KEPT} values left in {datagrams} datagrams"
    );
}

/// A cache whose session tells its declarations at a pace answers a group at it too: no more values
/// than the burst leave in an instant, so a late member whose socket holds a small part of the history,
/// which its asker cannot tell the cache, hears all of it of one asking, every value once and in order.
/// CONTROL: with no pace the same socket loses some, which the cache is asked for again, so it says more
/// values than it keeps; the asker hears those whole too. Turned red by an answer to a group that knows no
/// turn, by one whose maker is not told to come back once its turn came, and by a rest that is passed
/// over.
#[cfg(feature = "config-policy")]
#[test]
fn a_late_members_history_leaves_at_the_sessions_pace() {
    let _program = crate::programs::admit();
    let (answers, heard) = asked_late(false, SOCKET);
    let said = answers.concat().len();
    assert!(said > KEPT, "CONTROL: {said} said, none lost");
    assert_eq!(heard, whole());

    let (answers, heard) = asked_late(true, SOCKET);
    let burst = wz_session_core::caps::DECLARATION_SYNC_BURST_MESSAGES;
    assert!(answers.iter().all(|values| values.len() <= burst));
    assert_eq!(answers.concat(), whole());
    assert_eq!(heard, whole());
}
