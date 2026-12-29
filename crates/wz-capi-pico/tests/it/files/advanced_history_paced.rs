// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What an advanced subscriber that joins late is handed of its publisher's cache, between nodes
//! that tell a new link their declarations at a pace or at once. An open answers before its link
//! stands, so a subscriber declared right after it has no node to ask yet, and a paced publisher's
//! values may come before its cache is declared.
//!
//! The nodes are sessions of the simulated world (`crate::world`) over streams of the program's
//! transport (`crate::streams`): every wait is a count of turns.

#![cfg(all(
    feature = "link-tcp",
    feature = "config-limits",
    feature = "config-policy"
))]
#![cfg(all(
    feature = "peer",
    feature = "advanced",
    feature = "query",
    feature = "queryable",
    feature = "unstable-api",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread"
))]

use std::ffi::{c_void, CStr, CString};
use std::sync::Mutex;

use wz_capi_pico::advanced::*;
use wz_capi_pico::*;

use crate::streams::{Answers, Dialled, Streams};
use crate::world::World;

type Told = Mutex<Vec<u32>>;

unsafe extern "C" fn on_sample(sample: *const z_loaned_sample_t, told: *mut c_void) {
    let told = &*(told as *const Told);
    told.lock()
        .unwrap()
        .push(z_source_info_sn(z_sample_source_info(sample)));
}

unsafe extern "C" fn on_nothing(_: *const z_loaned_sample_t, _: *mut c_void) {}

unsafe fn key_of(text: &CStr) -> z_view_keyexpr_t {
    let mut key: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut key, text.as_ptr()), Z_OK);
    key
}

unsafe fn config(burst: Option<usize>) -> z_owned_config_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    if let Some(burst) = burst {
        let paced = wz_capi_pico::config_policy::zext_config_set_policy(
            z_config_loan_mut(&mut cfg),
            c"declaration-sync-pacing".as_ptr(),
            c"on".as_ptr(),
        );
        assert_eq!(paced, Z_OK);
        let limits = CString::new(format!("DECLARATION_SYNC_BURST_MESSAGES={burst}")).unwrap();
        let limited = zp_config_insert(
            z_config_loan_mut(&mut cfg),
            wz_capi_pico::config_limits::ZEXT_CONFIG_LIMITS_KEY,
            limits.as_ptr(),
        );
        assert_eq!(limited, Z_OK);
    }
    cfg
}

unsafe fn others(
    session: &z_owned_session_t,
    name: &str,
    count: usize,
) -> Vec<z_owned_subscriber_t> {
    (0..count)
        .map(|at| {
            let key = CString::new(format!("demo/other/{name}/{at}")).unwrap();
            let mut closure = std::mem::zeroed();
            assert_eq!(
                z_closure_sample(&mut closure, Some(on_nothing), None, std::ptr::null_mut()),
                Z_OK
            );
            let mut held: z_owned_subscriber_t = std::mem::zeroed();
            let declared = z_declare_subscriber(
                z_session_loan(session),
                &mut held,
                z_view_keyexpr_loan(&key_of(&key)),
                z_closure_sample_move(&mut closure),
                std::ptr::null(),
            );
            assert_eq!(declared, Z_OK);
            held
        })
        .collect()
}

unsafe fn put(publisher: &ze_owned_advanced_publisher_t) {
    let mut options: ze_advanced_publisher_put_options_t = std::mem::zeroed();
    ze_advanced_publisher_put_options_default(&mut options);
    let mut payload = std::mem::zeroed();
    assert_eq!(
        z_bytes_copy_from_buf(&mut payload, [7u8; 32].as_ptr(), 32),
        Z_OK
    );
    // One made while no link stands answers that it was sent to none, and is cached.
    let _ = ze_advanced_publisher_put(
        ze_advanced_publisher_loan(publisher),
        z_bytes_move(&mut payload),
        &mut options,
    );
}

/// pico's `Z_CONGESTION_CONTROL_BLOCK`.
const CONGESTION_BLOCK: z_congestion_control_t = 1;
/// The values put before the subscriber's node opens: no more than one answer finds room for on a
/// link that carries nothing else.
const BEFORE: u32 = 20;

/// How the two nodes meet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Meet {
    /// The subscriber's node dials the publisher's, and declares its subscriber some time after its
    /// open.
    Dials(u64),
    /// As `Dials`, its open long done, and the link is lost this many turns after the subscriber was
    /// declared and dialled again.
    Lost(u32),
    /// The publisher's node dials the subscriber's, which declares its subscriber this many turns
    /// after that node's open, or before it for none.
    Dialled(Option<u32>),
    /// The subscriber's node dials another publisher's node and this one's, dialled `second` or
    /// first: the dials of one of the two, the other publisher's where `other`, are answered as
    /// `till` says until this many turns after the subscriber was declared, and then at once.
    Dialling {
        second: bool,
        other: bool,
        till: Answers,
        turns: u32,
    },
    /// As `Dialled(None)`, past another publisher's node, which stands linked: each a peer, or each a
    /// client, which ends no declarations.
    Second { peers: bool },
    /// As `Dialled(None)`, or as `Dials(0)` with the dial answered late, the node reached once the
    /// time of the get the subscriber asked as it was declared is over.
    Reached { dials: bool },
    /// As `Dials`, its open long done, and nothing said on the link arrives from the subscriber's
    /// declaration on; the time of its get is over before the link is lost and dialled again.
    Unheard,
}

impl Meet {
    /// How long the subscriber's gets are given, in milliseconds: 0 for the default, which is as
    /// long as a link that says nothing is given.
    fn timeout_ms(self) -> u64 {
        match self {
            Self::Reached { .. } | Self::Unheard => GET_MS,
            _ => 0,
        }
    }
}

/// The time of a get that ends before its link does.
const GET_MS: u64 = 2_000;

/// One order of a publisher's node and a late subscriber's.
#[derive(Clone, Copy, Debug)]
struct Case {
    /// How many declarations a turn the publisher's node and the subscriber's tell a new link,
    /// none for all at once.
    writes: Option<usize>,
    hears: Option<usize>,
    /// How many other subscribers each node declares.
    extra: usize,
    meet: Meet,
    /// The values put from the declaration on, one a turn.
    puts: u32,
    detects: bool,
}

/// A publisher on `key` that keeps its values and says that it is there.
unsafe fn publisher(
    node: &z_owned_session_t,
    key: &z_view_keyexpr_t,
) -> ze_owned_advanced_publisher_t {
    let mut options: ze_advanced_publisher_options_t = std::mem::zeroed();
    ze_advanced_publisher_options_default(&mut options);
    options.cache.is_enabled = true;
    options.cache.max_samples = 200;
    options.cache.congestion_control = CONGESTION_BLOCK;
    options.sample_miss_detection.is_enabled = true;
    options.sample_miss_detection.heartbeat_mode = ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_PERIODIC;
    options.sample_miss_detection.heartbeat_period_ms = 200;
    options.publisher_detection = true;
    let mut publisher: ze_owned_advanced_publisher_t = std::mem::zeroed();
    let declared = ze_declare_advanced_publisher(
        z_session_loan(node),
        &mut publisher,
        z_view_keyexpr_loan(key),
        &options,
    );
    assert_eq!(declared, Z_OK);
    publisher
}

/// A subscriber on `key` that recovers what it missed and asks for every value, of the
/// publishers it `detects` later too. Where `tail`, it hears the publisher's beacon, which tells the
/// last values the link had no room for beside what else it carried, as nothing is put after them.
/// Each of its gets is given `timeout_ms` ([`Meet::timeout_ms`]).
unsafe fn subscriber(
    node: &z_owned_session_t,
    key: &z_view_keyexpr_t,
    detects: bool,
    tail: bool,
    timeout_ms: u64,
    told: &Told,
) -> ze_owned_advanced_subscriber_t {
    let mut options: ze_advanced_subscriber_options_t = std::mem::zeroed();
    ze_advanced_subscriber_options_default(&mut options);
    options.recovery.is_enabled = true;
    options.history.is_enabled = true;
    options.history.detect_late_publishers = detects;
    options.recovery.last_sample_miss_detection.is_enabled = tail;
    options.query_timeout_ms = timeout_ms;
    let mut closure = std::mem::zeroed();
    let context = told as *const Told as *mut c_void;
    let made = z_closure_sample(&mut closure, Some(on_sample), None, context);
    assert_eq!(made, Z_OK);
    let mut subscriber: ze_owned_advanced_subscriber_t = std::mem::zeroed();
    let declared = ze_declare_advanced_subscriber(
        z_session_loan(node),
        &mut subscriber,
        z_view_keyexpr_loan(key),
        z_closure_sample_move(&mut closure),
        &mut options,
    );
    assert_eq!(declared, Z_OK);
    subscriber
}

/// Retract what a run declared.
unsafe fn retract(
    mut subscriber: ze_owned_advanced_subscriber_t,
    mut publisher: ze_owned_advanced_publisher_t,
    others: Vec<z_owned_subscriber_t>,
) {
    let retracted = ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut subscriber));
    assert_eq!(retracted, Z_OK);
    let retracted = ze_undeclare_advanced_publisher(ze_advanced_publisher_move(&mut publisher));
    assert_eq!(retracted, Z_OK);
    for mut other in others {
        assert_eq!(z_undeclare_subscriber(z_subscriber_move(&mut other)), Z_OK);
    }
}

/// The numbers a subscriber is handed that joins as `case` says, in order.
unsafe fn joined_late(case: Case) -> Vec<u32> {
    let told = Told::default();
    let world = World::new();
    let streams = Streams::new();
    let key = key_of(c"demo/adv/late");
    let begun = |writes: &z_owned_session_t| {
        let held = others(writes, "w", case.extra);
        let publisher = publisher(writes, &key);
        for _ in 0..BEFORE {
            put(&publisher);
        }
        (held, publisher)
    };
    let tail = case.puts != 0 || case.extra != 0;
    let joins = |hears: &z_owned_session_t| {
        let held = others(hears, "h", case.extra);
        let timeout_ms = case.meet.timeout_ms();
        let subscriber = subscriber(hears, &key, case.detects, tail, timeout_ms, &told);
        (held, subscriber)
    };
    let put_on = |publisher: &_, turns: u32| {
        for _ in 0..turns {
            put(publisher);
            world.turn();
        }
    };
    let mut held;
    let (publisher, subscriber, nodes);
    match case.meet {
        Meet::Dials(after_ms) => {
            let writes = streams.open_listening(&world, &mut config(case.writes));
            (held, publisher) = begun(&writes);
            world.for_ms(100);
            let hears = streams.open_dialling(&world, &mut config(case.hears));
            world.for_ms(after_ms);
            let joined = joins(&hears);
            held.extend(joined.0);
            subscriber = joined.1;
            put_on(&publisher, case.puts);
            nodes = vec![hears, writes];
        }
        Meet::Lost(turns) => {
            let writes = streams.open_listening(&world, &mut config(case.writes));
            (held, publisher) = begun(&writes);
            let hears = streams.open_dialling(&world, &mut config(case.hears));
            world.for_ms(1_000);
            let joined = joins(&hears);
            held.extend(joined.0);
            subscriber = joined.1;
            for _ in 0..turns {
                world.turn();
            }
            streams.lose();
            put_on(&publisher, case.puts);
            nodes = vec![hears, writes];
        }
        Meet::Reached { dials: false } => {
            let hears = streams.open_listening(&world, &mut config(case.hears));
            let joined = joins(&hears);
            world.for_ms(2 * GET_MS);
            let writes = streams.open_dialling(&world, &mut config(case.writes));
            (held, publisher) = begun(&writes);
            held.extend(joined.0);
            subscriber = joined.1;
            put_on(&publisher, case.puts);
            nodes = vec![writes, hears];
        }
        Meet::Reached { dials: true } => {
            let writes = streams.open_listening(&world, &mut config(case.writes));
            (held, publisher) = begun(&writes);
            let from = streams.next_session();
            streams.answer_dials(from, Streams::LOCATOR, Answers::Late);
            let hears = streams.open_dialling(&world, &mut config(case.hears));
            let joined = joins(&hears);
            held.extend(joined.0);
            subscriber = joined.1;
            world.for_ms(2 * GET_MS);
            assert_eq!(world.faces_up(&hears), 0, "CONTROL: no link stands");
            streams.answer_dials(from, Streams::LOCATOR, Answers::AtOnce);
            put_on(&publisher, case.puts);
            nodes = vec![hears, writes];
        }
        Meet::Unheard => {
            let writes = streams.open_listening(&world, &mut config(case.writes));
            (held, publisher) = begun(&writes);
            let hears = streams.open_dialling(&world, &mut config(case.hears));
            world.for_ms(1_000);
            streams.hold();
            let joined = joins(&hears);
            held.extend(joined.0);
            subscriber = joined.1;
            world.for_ms(GET_MS + 500);
            assert_eq!(world.faces_up(&hears), 1, "CONTROL: the link stands");
            streams.lose();
            streams.let_go();
            put_on(&publisher, case.puts);
            nodes = vec![hears, writes];
        }
        Meet::Dialling {
            second,
            other: other_waits,
            till,
            turns,
        } => {
            let at = Streams::at(7448);
            let waits: &CStr = if other_waits { Streams::LOCATOR } else { &at };
            let other = streams.open_listening(&world, &mut config(case.writes));
            let idle = self::publisher(&other, &key);
            let listens = [(Z_CONFIG_LISTEN_KEY, at.as_c_str())];
            let writes = streams.open_with(&world, &mut config(case.writes), &listens);
            let writes = writes.expect("the listener opens");
            (held, publisher) = begun(&writes);
            let mut cfg = config(case.hears);
            let stated = zp_config_insert(
                z_config_loan_mut(&mut cfg),
                Z_CONFIG_MODE_KEY,
                c"peer".as_ptr(),
            );
            assert_eq!(stated, Z_OK);
            let mut dials = [
                (Z_CONFIG_CONNECT_KEY, Streams::LOCATOR),
                (Z_CONFIG_CONNECT_KEY, at.as_c_str()),
            ];
            // The session dials what its config lists last first.
            if second {
                dials.reverse();
            }
            let from = streams.next_session();
            if till == Answers::Refused {
                let retried = zp_config_insert(
                    z_config_loan_mut(&mut cfg),
                    Z_CONFIG_CONNECT_TIMEOUT_KEY,
                    c"10000".as_ptr(),
                );
                assert_eq!(retried, Z_OK);
            }
            streams.answer_dials(from, waits, till);
            let hears = streams
                .open_with(&world, &mut cfg, &dials)
                .expect("the open answers before its links stand");
            world.for_ms(50);
            let dials = streams.dials(from, waits);
            assert_eq!(
                world.faces_up(&hears),
                u16::from(other_waits != second),
                "CONTROL: the other link is up where it is dialled first, {case:?}"
            );
            assert!(
                dials.iter().all(|dial| *dial == Dialled::default())
                    && (till == Answers::Refused || dials.len() == 1),
                "CONTROL: none was answered yet, {case:?}: {dials:?}"
            );
            let joined = joins(&hears);
            held.extend(joined.0);
            subscriber = joined.1;
            for _ in 0..turns {
                world.turn();
            }
            streams.answer_dials(from, waits, Answers::AtOnce);
            put_on(&publisher, case.puts);
            world.for_ms(15_000);
            assert_eq!(world.faces_up(&hears), 2, "CONTROL: both are up, {case:?}");
            let handed = told.lock().unwrap().clone();
            retract(subscriber, publisher, held);
            let mut idle = idle;
            let retracted = ze_undeclare_advanced_publisher(ze_advanced_publisher_move(&mut idle));
            assert_eq!(retracted, Z_OK);
            for node in [hears, writes, other] {
                world.close(node);
            }
            return handed;
        }
        Meet::Dialled(turns) => {
            let hears = streams.open_listening(&world, &mut config(case.hears));
            let before = turns.is_none().then(|| joins(&hears));
            world.for_ms(100);
            let writes = streams.open_dialling(&world, &mut config(case.writes));
            (held, publisher) = begun(&writes);
            let turns = turns.unwrap_or(0).min(case.puts);
            put_on(&publisher, turns);
            let joined = before.unwrap_or_else(|| joins(&hears));
            held.extend(joined.0);
            subscriber = joined.1;
            put_on(&publisher, case.puts - turns);
            nodes = vec![writes, hears];
        }
        Meet::Second { peers } => {
            let dials = || {
                let mut cfg = config(case.writes);
                let mode = if peers { c"peer" } else { c"client" };
                let stated = zp_config_insert(
                    z_config_loan_mut(&mut cfg),
                    Z_CONFIG_MODE_KEY,
                    mode.as_ptr(),
                );
                assert_eq!(stated, Z_OK);
                cfg
            };
            let hears = streams.open_listening(&world, &mut config(case.hears));
            let joined = joins(&hears);
            let first = streams.open_dialling(&world, &mut dials());
            let idle = self::publisher(&first, &key);
            world.for_ms(5_000);
            let writes = streams.open_dialling(&world, &mut dials());
            (held, publisher) = begun(&writes);
            held.extend(joined.0);
            subscriber = joined.1;
            put_on(&publisher, case.puts);
            world.for_ms(15_000);
            let handed = told.lock().unwrap().clone();
            retract(subscriber, publisher, held);
            let mut idle = idle;
            let retracted = ze_undeclare_advanced_publisher(ze_advanced_publisher_move(&mut idle));
            assert_eq!(retracted, Z_OK);
            for node in [writes, first, hears] {
                world.close(node);
            }
            return handed;
        }
    }
    // Past the end of every get.
    world.for_ms(15_000);
    let handed = told.lock().unwrap().clone();
    retract(subscriber, publisher, held);
    for node in nodes {
        world.close(node);
    }
    handed
}

/// Whether `handed` is every one of the `put` values, each once and in order.
fn whole(handed: &[u32], put: u32) -> bool {
    handed.iter().copied().eq(0..put)
}

/// The paces of the two nodes each case is run at.
const PACES: [(Option<usize>, Option<usize>); 5] = [
    (None, None),
    (Some(1), None),
    (None, Some(1)),
    (Some(1), Some(1)),
    (Some(8), Some(8)),
];

/// Run every pace, with and without other declarations, of the cases `forms` names, and fail with
/// each a subscriber was not handed whole.
fn all_whole(forms: &[(Meet, u32, bool)]) {
    let mut short = Vec::new();
    for (writes, hears) in PACES {
        for extra in [0, 40] {
            for &(meet, puts, detects) in forms {
                let case = Case {
                    writes,
                    hears,
                    extra,
                    meet,
                    puts,
                    detects,
                };
                // SAFETY: every value is a live local of the call, let go of once.
                let handed = unsafe { joined_late(case) };
                if !whole(&handed, BEFORE + puts) {
                    short.push(format!("{case:?}: {handed:?}"));
                }
            }
        }
    }
    assert!(
        short.is_empty(),
        "{} short\n{}",
        short.len(),
        short.join("\n")
    );
}

/// A subscriber whose node dials the publisher's is handed the values its cache holds, whether or
/// not its link stood as it was declared, whether or not the publisher puts on, and detecting late
/// publishers or not. Turned red by a history that asked nobody and is taken for one that was
/// answered (`Session::awaits_node` answering no, `State::await_node` noting nothing).
#[test]
fn a_late_subscriber_is_handed_the_cache_at_any_pace() {
    let _program = crate::programs::admit();
    let mut forms = Vec::new();
    for after_ms in [0, 5, 1_000] {
        for puts in [0, 10] {
            for detects in [false, true] {
                forms.push((Meet::Dials(after_ms), puts, detects));
            }
        }
    }
    all_whole(&forms);
}

/// A subscriber whose link goes while its history is on its way is handed the whole of it once the
/// link is up again, detecting late publishers or not. Turned red by a cut get told as an answered
/// one (`outcome_of`), or by a node's coming that is not counted (`GetRoom::node_came`).
#[test]
fn a_history_whose_link_is_lost_is_handed_on_once_it_is_up_again() {
    let _program = crate::programs::admit();
    let mut forms = Vec::new();
    for turns in 0..8 {
        for puts in [0, 10] {
            for detects in [false, true] {
                forms.push((Meet::Lost(turns), puts, detects));
            }
        }
    }
    all_whole(&forms);
}

/// The numbers a subscriber that recovers what it missed is handed of a publisher whose link is lost,
/// three values put meanwhile, and lost again this many `turns` after the next value told of them, to
/// come `back` or not.
unsafe fn recovered(turns: u32, back: bool) -> Vec<u32> {
    let told = Told::default();
    let world = World::new();
    let streams = Streams::new();
    let key = key_of(c"demo/adv/hole");
    let writes = streams.open_listening(&world, &mut config(None));
    let publisher = publisher(&writes, &key);
    let hears = streams.open_dialling(&world, &mut config(None));
    world.for_ms(1_000);
    let mut options: ze_advanced_subscriber_options_t = std::mem::zeroed();
    ze_advanced_subscriber_options_default(&mut options);
    options.recovery.is_enabled = true;
    let mut closure = std::mem::zeroed();
    let context = std::ptr::from_ref(&told).cast_mut().cast::<c_void>();
    let made = z_closure_sample(&mut closure, Some(on_sample), None, context);
    assert_eq!(made, Z_OK);
    let mut subscriber: ze_owned_advanced_subscriber_t = std::mem::zeroed();
    let declared = ze_declare_advanced_subscriber(
        z_session_loan(&*hears),
        &mut subscriber,
        z_view_keyexpr_loan(&key),
        z_closure_sample_move(&mut closure),
        &mut options,
    );
    assert_eq!(declared, Z_OK);
    world.for_ms(1_000);
    put(&publisher);
    world.for_ms(1_000);
    assert_eq!(*told.lock().unwrap(), [0], "CONTROL: the link carries");
    streams.lose();
    for _ in 0..3 {
        put(&publisher);
    }
    world.for_ms(2_000);
    put(&publisher);
    for _ in 0..turns {
        world.turn();
    }
    if back {
        streams.lose();
        world.for_ms(2_000);
        // Says that the one before it is missing where the second loss took that too.
        put(&publisher);
        world.for_ms(15_000);
        let handed = told.lock().unwrap().clone();
        retract(subscriber, publisher, Vec::new());
        for node in [hears, writes] {
            world.close(node);
        }
        return handed;
    }
    streams.lose();
    let mut publisher = publisher;
    let retracted = ze_undeclare_advanced_publisher(ze_advanced_publisher_move(&mut publisher));
    assert_eq!(retracted, Z_OK);
    world.close(writes);
    world.for_ms(2_000);
    assert_eq!(*told.lock().unwrap(), [0], "CONTROL: what came is held");
    world.for_ms(15_000);
    let handed = told.lock().unwrap().clone();
    let retracted = ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut subscriber));
    assert_eq!(retracted, Z_OK);
    world.close(hears);
    handed
}

/// A subscriber whose link goes while what it missed is asked for is handed all of it once the link is
/// up again. Turned red by a recovery get that ended with its link taken for one that says the hole is
/// gone (`State::owe_to_node`).
#[test]
fn a_recovery_whose_link_is_lost_is_asked_for_once_it_is_up_again() {
    let _program = crate::programs::admit();
    for turns in 0..8 {
        // SAFETY: every value is a live local of the call, let go of once.
        let handed = unsafe { recovered(turns, true) };
        assert!(whole(&handed, 6), "lost {turns} turns on: {handed:?}");
    }
}

/// What a subscriber holds back for a node that never comes back goes on once the time of the get its
/// link's end cut is over, with nothing else to walk the subscriber. Turned red by a wait for a node
/// with no instant the session tells it by (`Session::awaits_node_after`).
#[test]
fn what_a_recovery_held_goes_on_when_its_node_never_comes_back() {
    let _program = crate::programs::admit();
    // SAFETY: every value is a live local of the call, let go of once.
    let handed = unsafe { recovered(0, false) };
    assert_eq!(handed, [0, 4]);
}

/// A subscriber whose get for the history ran out of time asking no node, or one whose link was lost
/// with nothing said on it, is handed the whole of it by the node its session reaches next, detecting
/// late publishers or not. Turned red by a get that ran out of time taken for one that was answered.
#[test]
fn a_history_out_of_time_is_asked_of_the_node_that_comes_next() {
    let _program = crate::programs::admit();
    let mut forms = Vec::new();
    for meet in [
        Meet::Reached { dials: false },
        Meet::Reached { dials: true },
        Meet::Unheard,
    ] {
        for puts in [0, 10] {
            for detects in [false, true] {
                forms.push((meet, puts, detects));
            }
        }
    }
    all_whole(&forms);
}

/// A subscriber declared while its session's first dials are out is handed what the node at the end
/// of each keeps, whichever of the endpoints answers last and detecting late publishers or not: what
/// an open that waited for its links would have had the declaration ask. Turned red by a history
/// asked of the links that stand alone (`Session::node_after` answering that none comes).
#[test]
fn a_subscriber_declared_while_its_node_dials_is_handed_each_nodes_cache() {
    let _program = crate::programs::admit();
    let mut forms = Vec::new();
    for (second, other) in [(false, false), (true, false), (true, true)] {
        for turns in [0, 1, 40] {
            let meet = Meet::Dialling {
                second,
                other,
                till: Answers::Late,
                turns,
            };
            for puts in [0, 10] {
                for detects in [false, true] {
                    forms.push((meet, puts, detects));
                }
            }
        }
    }
    all_whole(&forms);
}

/// A node whose first dial was refused comes late when a later dial reaches it, so a subscriber
/// declared meanwhile asks it for its cache only where it detects late publishers, as upstream's
/// does. Turned red by an opening that stands past its first dials (`GetRoom::opened`).
#[test]
fn a_node_reached_by_a_later_dial_is_asked_where_late_publishers_are_detected() {
    let _program = crate::programs::admit();
    for detects in [false, true] {
        let case = Case {
            writes: None,
            hears: None,
            extra: 0,
            meet: Meet::Dialling {
                second: true,
                other: false,
                till: Answers::Refused,
                turns: 0,
            },
            puts: 0,
            detects,
        };
        // SAFETY: every value is a live local of the call, let go of once.
        let handed = unsafe { joined_late(case) };
        assert!(
            whole(&handed, if detects { BEFORE } else { 0 }),
            "{case:?}: {handed:?}"
        );
    }
}

/// A subscriber whose node is dialled by the publisher's is handed the same, declared before that
/// node came or at any turn of the first of its link. Turned red as the test above is.
#[test]
fn a_subscriber_dialled_by_a_late_publisher_is_handed_the_cache_at_any_pace() {
    let _program = crate::programs::admit();
    let mut forms = Vec::new();
    for detects in [false, true] {
        forms.push((Meet::Dialled(None), 0, detects));
        forms.push((Meet::Dialled(None), 60, detects));
        for turns in 0..12 {
            forms.push((Meet::Dialled(Some(turns)), 60, detects));
        }
    }
    all_whole(&forms);
}

/// A subscriber that detects late publishers is handed the cache of one whose node comes second,
/// though its values come before word of its cache. Turned red by a first sample handed on while its
/// node still declares (`Session::may_declare` answering no).
#[test]
fn a_second_late_publishers_cache_is_handed_on_before_what_it_puts() {
    let _program = crate::programs::admit();
    let mut forms = Vec::new();
    for peers in [false, true] {
        for puts in [0, 60] {
            forms.push((Meet::Second { peers }, puts, true));
        }
    }
    all_whole(&forms);
}
