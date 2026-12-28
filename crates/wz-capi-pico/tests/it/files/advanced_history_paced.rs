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
    feature = "config-document",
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

use crate::streams::Streams;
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
        let document = CString::new(format!(
            r#"{{"zext": {{"policies": {{"declaration-sync-pacing": "on"}}, "limits": {{"DECLARATION_SYNC_BURST_MESSAGES": {burst}, "DECLARATION_SYNC_INTERVAL_MS": 10}}}}}}"#
        ))
        .unwrap();
        let stated = wz_capi_pico::config_policy::zext_config_apply_document(
            z_config_loan_mut(&mut cfg),
            document.as_ptr(),
        );
        assert_eq!(stated, Z_OK);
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
/// The cache's bound on what a late subscriber asks for.
const ASKED: usize = 20;
/// The values put before the subscriber's node opens.
const BEFORE: u32 = 30;

/// One order of a publisher's node and a late subscriber's.
#[derive(Clone, Copy, Debug)]
struct Case {
    /// How many declarations a turn the publisher's node and the subscriber's tell a new link,
    /// none for all at once.
    writes: Option<usize>,
    hears: Option<usize>,
    /// How many other subscribers each node declares.
    extra: usize,
    /// How long after its open the subscriber's node declares it.
    after_ms: u64,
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

/// A subscriber on `key` that recovers what it missed and asks for the last [`ASKED`] values, of the
/// publishers it `detects` later too.
unsafe fn subscriber(
    node: &z_owned_session_t,
    key: &z_view_keyexpr_t,
    detects: bool,
    told: &Told,
) -> ze_owned_advanced_subscriber_t {
    let mut options: ze_advanced_subscriber_options_t = std::mem::zeroed();
    ze_advanced_subscriber_options_default(&mut options);
    options.recovery.is_enabled = true;
    options.history.is_enabled = true;
    options.history.detect_late_publishers = detects;
    options.history.max_samples = ASKED;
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
    let writes = streams.open_listening(&world, &mut config(case.writes));
    let mut held = others(&writes, "w", case.extra);
    let key = key_of(c"demo/adv/late");
    let publisher = publisher(&writes, &key);
    for _ in 0..BEFORE {
        put(&publisher);
    }
    world.for_ms(100);
    let hears = streams.open_dialling(&world, &mut config(case.hears));
    world.for_ms(case.after_ms);
    held.extend(others(&hears, "h", case.extra));
    let subscriber = subscriber(&hears, &key, case.detects, &told);
    for _ in 0..case.puts {
        put(&publisher);
        world.turn();
    }
    // Past the end of every get.
    world.for_ms(15_000);
    let handed = told.lock().unwrap().clone();
    retract(subscriber, publisher, held);
    world.close(hears);
    world.close(writes);
    handed
}

/// Whether `handed` is what a subscriber that joined late asked for, of `put` values in all: the last
/// ones before it was answered, and every one after them, each once and in order.
fn whole(handed: &[u32], put: u32) -> bool {
    let first = handed.first().copied().unwrap_or(put);
    handed.iter().copied().eq(first..put) && first + ASKED as u32 <= put
}

/// A subscriber that joins late is handed the values its publisher's cache holds, whatever the pace
/// of either node, whatever else they declare, whether or not its link stood as it was declared and
/// whether or not the publisher puts on: detecting late publishers or not. Turned red by a history
/// that asked nobody and is taken for one that was answered (`Session::awaits_node` answering no,
/// `State::await_node` noting nothing).
#[test]
fn a_late_subscriber_is_handed_the_cache_at_any_pace() {
    let _program = crate::programs::admit();
    let mut short = Vec::new();
    for (writes, hears) in [
        (None, None),
        (Some(1), None),
        (None, Some(1)),
        (Some(1), Some(1)),
        (Some(25), Some(25)),
    ] {
        for form in 0..24 {
            let case = Case {
                writes,
                hears,
                extra: if form & 1 == 1 { 40 } else { 0 },
                puts: if form & 2 == 2 { 10 } else { 0 },
                detects: form & 4 == 4,
                after_ms: [0, 5, 1_000][form >> 3],
            };
            // SAFETY: every value is a live local of the call, let go of once.
            let handed = unsafe { joined_late(case) };
            if !whole(&handed, BEFORE + case.puts) {
                short.push(format!("{case:?}: {handed:?}"));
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
