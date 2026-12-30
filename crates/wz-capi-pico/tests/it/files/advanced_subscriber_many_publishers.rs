// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! A recovering advanced subscriber that hears many publishers on one key, across two sessions: a
//! listener that puts as each of them and answers for their caches, and a dialler that subscribes.
//!
//! ## What is measured
//!
//! Every publisher skips the same number, so as many holes stand at once as there are publishers:
//! as few as one more than the subscriber's own part has rows for, and many times the gets a session
//! has in flight at once. The caches answer round by round, as the subscriber asks. Each publisher's
//! samples are delivered once and in order, the skipped one recovered, and where its cache no longer
//! has it the miss listener is told of the one sample.
//!
//! ## What keeps it non-vacuous
//!
//! The first round of asked recoveries is compared with the publishers: past a session's gets in
//! flight it is shorter, so the rest were asked once room came.
//!
//! The sessions are sessions of the simulated world (`crate::world`) over streams of the
//! program's transport (`crate::streams`): every wait is a count of turns, so the outcome is the
//! same on every host.

// The sessions are driven by the program on its own time over the program's transport.
#![cfg(feature = "link-tcp")]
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

use std::ffi::{c_void, CStr};
use std::sync::Mutex;

use wz_capi_pico::advanced::{
    ze_advanced_subscriber_declare_background_sample_miss_listener, ze_advanced_subscriber_loan,
    ze_advanced_subscriber_move, ze_advanced_subscriber_options_default,
    ze_advanced_subscriber_options_t, ze_declare_advanced_subscriber,
    ze_owned_advanced_subscriber_t, ze_undeclare_advanced_subscriber,
};
use wz_capi_pico::entity::{z_entity_global_id_eid, z_entity_global_id_t};
use wz_capi_pico::result::Z_ERR_TRANSPORT_TX_FAILED;
use wz_capi_pico::sample_miss::{ze_closure_miss, ze_closure_miss_move, ze_miss_t};
use wz_capi_pico::zid::z_info_zid;
use wz_capi_pico::{
    z_bytes_copy_from_str, z_bytes_move, z_closure_query, z_closure_query_move, z_closure_sample,
    z_closure_sample_move, z_config_default, z_declare_queryable, z_entity_global_id_new,
    z_keyexpr_as_view_string, z_loaned_query_t, z_loaned_sample_t, z_owned_bytes_t,
    z_owned_config_t, z_owned_query_t, z_owned_queryable_t, z_owned_session_t, z_put,
    z_put_options_default, z_put_options_t, z_query_clone, z_query_drop, z_query_keyexpr,
    z_query_loan, z_query_move, z_query_reply, z_query_reply_options_default,
    z_query_reply_options_t, z_queryable_move, z_sample_source_info, z_session_loan,
    z_source_info_id, z_source_info_new, z_source_info_sn, z_source_info_t, z_string_data,
    z_string_len, z_undeclare_queryable, z_view_keyexpr_from_str, z_view_keyexpr_loan,
    z_view_keyexpr_t, z_view_string_loan, z_view_string_t, Z_OK,
};
use wz_session_core::caps;

use crate::streams::Streams;
use crate::world::World;

const KEY: &CStr = c"demo/many/publishers";
/// The keys the publishers' caches answer on.
const CACHES: &CStr = c"demo/many/publishers/@adv/**";
/// The number every publisher skips.
const SKIPPED: u32 = 1;
/// The most publishers the subscriber hears, each asked of the caches at once where the session's gets
/// allow: the queries the harness reserves for one test.
const MOST_PUBLISHERS: u32 = crate::programs::QUERIES_OF_ONE_TEST as u32;
/// World time by which what was sent has crossed the link and been walked.
const CROSSED_MS: u64 = 50;

/// What the subscriber was told and the caches were asked, by publisher.
#[derive(Default)]
struct Told {
    delivered: Mutex<Vec<(u32, u32)>>,
    missed: Mutex<Vec<(u32, u32)>>,
    asked: Mutex<Vec<Kept>>,
}

/// A query the caches keep to answer later.
struct Kept(z_owned_query_t);

// SAFETY: the ABI hands an owned query to any thread; it is reached through the mutex alone.
unsafe impl Send for Kept {}

unsafe extern "C" fn on_sample(sample: *const z_loaned_sample_t, told: *mut c_void) {
    let info = z_sample_source_info(sample);
    let source = z_source_info_id(info);
    let told = &*(told as *const Told);
    let of = (z_entity_global_id_eid(&source), z_source_info_sn(info));
    told.delivered.lock().unwrap().push(of);
}

unsafe extern "C" fn on_miss(miss: *const ze_miss_t, told: *mut c_void) {
    let told = &*(told as *const Told);
    let of = (z_entity_global_id_eid(&(*miss).source), (*miss).nb);
    told.missed.lock().unwrap().push(of);
}

unsafe extern "C" fn on_query(query: *const z_loaned_query_t, told: *mut c_void) {
    let mut copy: z_owned_query_t = std::mem::zeroed();
    assert_eq!(z_query_clone(&mut copy, query), Z_OK);
    let told = &*(told as *const Told);
    told.asked.lock().unwrap().push(Kept(copy));
}

unsafe fn key_of(text: &CStr) -> z_view_keyexpr_t {
    let mut key: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut key, text.as_ptr()), Z_OK);
    key
}

unsafe fn payload() -> z_owned_bytes_t {
    let mut bytes: z_owned_bytes_t = std::mem::zeroed();
    let text = c"0123456789abcdef0123456789abcdef".as_ptr();
    assert_eq!(z_bytes_copy_from_str(&mut bytes, text), Z_OK);
    bytes
}

/// The sample `sn` of the publisher `eid`, an entity of `session`.
unsafe fn numbered(session: &z_owned_session_t, eid: u32, sn: u32) -> z_source_info_t {
    let zid = z_info_zid(z_session_loan(session));
    let mut source: z_entity_global_id_t = std::mem::zeroed();
    assert_eq!(z_entity_global_id_new(&mut source, &zid, eid), Z_OK);
    z_source_info_new(&source, sn)
}

/// Put the sample `sn` of each of the publishers, some of them a turn so none waits for the link.
unsafe fn put_of_each(world: &World, session: &z_owned_session_t, publishers: u32, sn: u32) {
    for eid in 1..=publishers {
        let mut info = numbered(session, eid, sn);
        let mut options: z_put_options_t = std::mem::zeroed();
        z_put_options_default(&mut options);
        options.source_info = &mut info;
        let key = key_of(KEY);
        let put = z_put(
            z_session_loan(session),
            z_view_keyexpr_loan(&key),
            z_bytes_move(&mut payload()),
            &options,
        );
        assert_eq!(put, Z_OK);
        if eid.is_multiple_of(8) {
            world.for_ms(1);
        }
    }
    world.for_ms(CROSSED_MS);
}

/// The publisher whose cache `query` asks: the last chunk but one of its key's part past `@adv`.
unsafe fn asked_of(query: *const z_loaned_query_t) -> u32 {
    let mut text: z_view_string_t = std::mem::zeroed();
    assert_eq!(
        z_keyexpr_as_view_string(z_query_keyexpr(query), &mut text),
        Z_OK
    );
    let text = z_view_string_loan(&text);
    let bytes = std::slice::from_raw_parts(z_string_data(text).cast(), z_string_len(text));
    let key = std::str::from_utf8(bytes).expect("a key is text");
    let (_, past) = key.split_once("/@adv/").expect("a cache's key");
    let eid = past.split('/').nth(2).expect("a publisher's id");
    eid.parse().expect("an entity id is a number")
}

/// One round of the caches: each query asked is answered with the skipped sample of its publisher,
/// but for the publishers `gone` picks, whose caches have it no more, and ended. How many they were.
unsafe fn answer(
    world: &World,
    session: &z_owned_session_t,
    told: &Told,
    gone: impl Fn(u32) -> bool,
) -> usize {
    let asked = std::mem::take(&mut *told.asked.lock().unwrap());
    let count = asked.len();
    for Kept(mut query) in asked {
        let eid = asked_of(z_query_loan(&query));
        if !gone(eid) {
            // A session its program steps waits for no room, so a reply past the link's is refused, and
            // is made again once a step has written what went ahead of it.
            world.until("the link to have room for a reply", || {
                let mut info = numbered(session, eid, SKIPPED);
                let mut options: z_query_reply_options_t = std::mem::zeroed();
                z_query_reply_options_default(&mut options);
                options.source_info = &mut info;
                let replied = z_query_reply(
                    z_query_loan(&query),
                    z_view_keyexpr_loan(&key_of(KEY)),
                    z_bytes_move(&mut payload()),
                    &options,
                );
                assert!(
                    matches!(replied, Z_OK | Z_ERR_TRANSPORT_TX_FAILED),
                    "the publisher {eid}: {replied}"
                );
                replied == Z_OK
            });
        }
        z_query_drop(z_query_move(&mut query));
    }
    world.for_ms(CROSSED_MS);
    count
}

/// Every publisher's hole is recovered, or told where its cache has let the sample go, once and in
/// its order, however many publishers a subscriber hears. Turned red by a table of sources whose new
/// row takes another's, which loses every publisher's order once they are more than its rows; by a
/// hold-back that gives waits up while their gets are out; or by a recovery given up because every
/// get of the session was out.
#[test]
fn many_publishers_that_skip_a_number_each_have_it_recovered_or_told() {
    let _program = crate::programs::admit();
    for publishers in [17, 40, MOST_PUBLISHERS] {
        let told = Told::default();
        let context = &told as *const Told as *mut c_void;
        // SAFETY: fresh configs, sessions and handles, each released before `told` goes, which
        // every callback reads.
        unsafe {
            let world = World::new();
            let streams = Streams::new();
            let listener = streams.open_listening(&world, &mut config());
            let dialler = streams.open_dialling(&world, &mut config());
            world.until("both links to come up", || {
                world.faces_up(&listener) > 0 && world.faces_up(&dialler) > 0
            });

            let mut closure = std::mem::zeroed();
            assert_eq!(
                z_closure_query(&mut closure, Some(on_query), None, context),
                Z_OK
            );
            let mut caches: z_owned_queryable_t = std::mem::zeroed();
            let declared = z_declare_queryable(
                z_session_loan(&*listener),
                &mut caches,
                z_view_keyexpr_loan(&key_of(CACHES)),
                z_closure_query_move(&mut closure),
                std::ptr::null(),
            );
            assert_eq!(declared, Z_OK);

            let mut options: ze_advanced_subscriber_options_t = std::mem::zeroed();
            ze_advanced_subscriber_options_default(&mut options);
            options.recovery.is_enabled = true;
            // Past every wait below, so a hole is told because its cache ended with nothing.
            options.query_timeout_ms = 600_000;
            let mut closure = std::mem::zeroed();
            assert_eq!(
                z_closure_sample(&mut closure, Some(on_sample), None, context),
                Z_OK
            );
            let mut subscriber: ze_owned_advanced_subscriber_t = std::mem::zeroed();
            let declared = ze_declare_advanced_subscriber(
                z_session_loan(&*dialler),
                &mut subscriber,
                z_view_keyexpr_loan(&key_of(KEY)),
                z_closure_sample_move(&mut closure),
                &mut options,
            );
            assert_eq!(declared, Z_OK);
            let mut closure = std::mem::zeroed();
            assert_eq!(
                ze_closure_miss(&mut closure, Some(on_miss), None, context),
                Z_OK
            );
            let declared = ze_advanced_subscriber_declare_background_sample_miss_listener(
                ze_advanced_subscriber_loan(&subscriber),
                ze_closure_miss_move(&mut closure),
            );
            assert_eq!(declared, Z_OK);
            world.for_ms(CROSSED_MS);

            for sn in [0, 2, 3] {
                put_of_each(&world, &listener, publishers, sn);
            }
            // Every fifth publisher's cache has let the skipped sample go.
            let gone = |eid: u32| eid.is_multiple_of(5);
            let count = usize::try_from(publishers).expect("a small count");
            let mut asked = answer(&world, &listener, &told, gone);
            assert_eq!(
                asked,
                count.min(caps::MAX_PENDING_QUERIES),
                "CONTROL: {publishers} publishers, as many as are out at once"
            );
            loop {
                let more = answer(&world, &listener, &told, gone);
                if more == 0 {
                    break;
                }
                asked += more;
            }
            assert_eq!(asked, count, "one recovery of each");

            let delivered = told.delivered.lock().unwrap();
            for eid in 1..=publishers {
                let of_it = delivered.iter().filter(|(of, _)| *of == eid);
                let of_it: Vec<u32> = of_it.map(|&(_, sn)| sn).collect();
                let whole: &[u32] = if gone(eid) { &[0, 2, 3] } else { &[0, 1, 2, 3] };
                assert_eq!(of_it, whole, "the publisher {eid} of {publishers}");
            }
            drop(delivered);
            let mut missed = told.missed.lock().unwrap().clone();
            missed.sort_unstable();
            let holes: Vec<_> = (1..=publishers)
                .filter(|&eid| gone(eid))
                .map(|eid| (eid, 1))
                .collect();
            assert_eq!(missed, holes, "each told once");

            assert_eq!(
                ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut subscriber)),
                Z_OK
            );
            assert_eq!(z_undeclare_queryable(z_queryable_move(&mut caches)), Z_OK);
            world.close(dialler);
            world.close(listener);
        }
    }
}

/// A config at its defaults.
unsafe fn config() -> z_owned_config_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    cfg
}
