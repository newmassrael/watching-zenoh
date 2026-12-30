// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What an advanced subscriber hears of the publishers whose nodes answered while another node says
//! nothing to the same get of the history, over the simulated world.

use super::*;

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
/// Far more than an answer takes in the world's time, and far less than the get's limit.
const SOON_MS: u64 = TIMEOUT_MS / 4;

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
/// third's node said nothing: what each publisher put, by its number, soon after the subscriber came and
/// once the get's limit was past.
unsafe fn heard_beside_a_silent(numbered: bool) -> [[Vec<usize>; 3]; 2] {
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

    let heard = Heard::default();
    let mut options: ze_advanced_subscriber_options_t = core::mem::zeroed();
    ze_advanced_subscriber_options_default(&mut options);
    options.history.is_enabled = true;
    options.history.detect_late_publishers = true;
    options.query_timeout_ms = TIMEOUT_MS;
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
    world.turns_to_rest();
    let asks = queries.lock().expect("no test failed in it").len();
    assert_ne!(asks, 0, "CONTROL: the silent node was asked");
    put(0, OLD);
    put(1, 0);
    put(2, 0);
    world.turns_to_rest();
    let by_publisher = || {
        let heard = heard.lock().expect("no test failed in it");
        let mut each = [const { Vec::new() }; 3];
        for bytes in heard.iter() {
            let number = u64::from_le_bytes(bytes[..8].try_into().expect("eight bytes")) as usize;
            each[number / 1_000].push(number % 1_000);
        }
        each
    };
    let _ = world.turn_until(|| world.now_ms() - from_ms > SOON_MS);
    let soon = by_publisher();
    let took_ms = world.now_ms() - from_ms;
    assert!(took_ms < 2 * SOON_MS, "CONTROL: read after {took_ms} ms");
    let _ = world.turn_until(|| world.now_ms() - from_ms > 3 * TIMEOUT_MS);
    let late = by_publisher();

    for mut query in core::mem::take(&mut *queries.lock().expect("no test failed in it")) {
        z_query_drop(z_query_move(&mut query));
    }
    world.turns_to_rest();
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
        let [soon, late] = unsafe { heard_beside_a_silent(numbered) };
        if soon != [kept.clone(), vec![0], vec![]] {
            wrong.push(format!("numbered {numbered}, soon: {soon:?}"));
        }
        if late != [kept.clone(), vec![0], vec![0]] {
            wrong.push(format!("numbered {numbered}, past the limit: {late:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
