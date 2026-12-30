// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What an advanced subscriber hears of the publishers whose nodes answered while another node says
//! nothing to the same get of the history, over the simulated world.

use super::*;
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

/// An advanced publisher of `node` on `key`, with a cache or none, its samples numbered or stamped
/// alone.
unsafe fn publisher_on(
    node: &Node,
    key: &CStr,
    cache: bool,
    numbered: bool,
) -> ze_owned_advanced_publisher_t {
    let key = view(key);
    let mut options: ze_advanced_publisher_options_t = core::mem::zeroed();
    ze_advanced_publisher_options_default(&mut options);
    options.cache.is_enabled = cache;
    options.cache.max_samples = 2 * OLD;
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
        [0, 1, 2].map(|at: usize| publisher_on(&nodes[at], KEYS[at], at != 2, numbered || at == 2));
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
