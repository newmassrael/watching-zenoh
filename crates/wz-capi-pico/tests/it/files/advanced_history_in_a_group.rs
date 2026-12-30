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
use std::sync::Mutex;

use wz_capi_pico::advanced::*;
use wz_capi_pico::*;

use crate::streams::Streams;
use crate::world::{Node, World};

/// The group both members join. Synthetic: no socket is opened.
const GROUP: &CStr = c"udp/239.20.0.9:7447#iface=lan7";
const KEY: &CStr = c"demo/group/history";
/// The values the cache keeps, and the bytes of each.
const KEPT: usize = 400;
const BYTES: usize = 64;
/// What each value begins with, by which it is found in a datagram.
const MARK: &[u8; 8] = b"history:";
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

/// A session of `world` in the group over `streams`.
unsafe fn member(world: &World, streams: &std::sync::Arc<Streams>) -> Node {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    streams
        .open_with(world, &mut cfg, &[(Z_CONFIG_LISTEN_KEY, GROUP)])
        .expect("a member opens")
}

/// A publisher of `node` whose cache is full of the values, which says nothing of their numbers.
unsafe fn full_cache(node: &Node) -> ze_owned_advanced_publisher_t {
    let mut options: ze_advanced_publisher_options_t = std::mem::zeroed();
    ze_advanced_publisher_options_default(&mut options);
    options.cache.is_enabled = true;
    options.cache.max_samples = KEPT;
    let mut publisher: ze_owned_advanced_publisher_t = std::mem::zeroed();
    let declared = ze_declare_advanced_publisher(
        z_session_loan(&**node),
        &mut publisher,
        z_view_keyexpr_loan(&key()),
        &options,
    );
    assert_eq!(declared, Z_OK);
    for at in 0..KEPT {
        let mut payload = std::mem::zeroed();
        let copied = z_bytes_copy_from_buf(&mut payload, value(at).as_ptr(), BYTES);
        assert_eq!(copied, Z_OK);
        // It is kept, whomever it reached.
        let _ = ze_advanced_publisher_put(
            ze_advanced_publisher_loan(&publisher),
            z_bytes_move(&mut payload),
            std::ptr::null_mut(),
        );
    }
    publisher
}

/// A subscriber of `node` that asks for what was put before it, which `told` is told.
unsafe fn late(node: &Node, told: &Told) -> ze_owned_advanced_subscriber_t {
    let mut options: ze_advanced_subscriber_options_t = std::mem::zeroed();
    ze_advanced_subscriber_options_default(&mut options);
    options.history.is_enabled = true;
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

/// The history a late member asks a group for leaves its cache with as many values in each datagram
/// as it holds, every value once and in order, and is handed to the subscriber whole. Turned red by a
/// cache whose every answer is a datagram of its own on a group, by a run of answers that skips one
/// or says one twice, and by one past what a datagram holds, which would leave in pieces.
#[test]
fn a_late_members_history_fills_the_datagrams_it_leaves_in() {
    let _program = crate::programs::admit();
    let told = Told::default();
    let world = World::new();
    let streams = Streams::new();
    // The member's stack keeps what its session has not read yet, as a socket does.
    streams.keep_refused(KEPT * 1_024);
    // SAFETY: each handle is made here and let go of once; `told` outlives the subscriber.
    unsafe {
        let serving = streams.next_session();
        streams.record_next();
        let holds = member(&world, &streams);
        let mut publisher = full_cache(&holds);
        world.for_ms(100);
        let live = streams.sent_by(serving).len();
        let asks = member(&world, &streams);
        world.until("the members to meet", || {
            [&holds, &asks]
                .iter()
                .all(|node| crate::group_peers::members(node).len() == 1)
        });
        let mut subscriber = late(&asks, &told);
        world.for_ms(5_000);

        let sent = streams.sent_by(serving);
        let answers: Vec<_> = sent[live..].iter().map(|sent| values_in(sent)).collect();
        let datagrams = answers.iter().filter(|values| !values.is_empty()).count();
        let whole: Vec<usize> = (0..KEPT).collect();
        assert_eq!(answers.concat(), whole, "sent in {datagrams} datagrams");
        assert_eq!(*told.lock().unwrap(), whole, "heard");
        assert!(
            datagrams * EACH_DATAGRAM <= KEPT,
            "{KEPT} values left in {datagrams} datagrams"
        );

        let retracted =
            ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut subscriber));
        assert_eq!(retracted, Z_OK);
        let retracted = ze_undeclare_advanced_publisher(ze_advanced_publisher_move(&mut publisher));
        assert_eq!(retracted, Z_OK);
        world.close(asks);
        world.close(holds);
    }
}
