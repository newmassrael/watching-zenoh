// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A recovering advanced subscriber whose link to its publisher is lost and dialled again while the
//! publisher puts on, and one whose publisher's session starts again under its own id.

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
    feature = "config-policy",
    feature = "multi-thread"
))]

use std::ffi::{c_void, CStr, CString};
use std::sync::Mutex;

use wz_capi_pico::advanced::*;
use wz_capi_pico::sample_miss::{ze_closure_miss, ze_closure_miss_move, ze_miss_t};
use wz_capi_pico::*;

use crate::streams::Streams;
use crate::world::World;

#[derive(Default)]
struct Told {
    delivered: Mutex<Vec<u32>>,
    missed: Mutex<Vec<u32>>,
}

unsafe extern "C" fn on_sample(sample: *const z_loaned_sample_t, told: *mut c_void) {
    let told = &*(told as *const Told);
    let info = z_sample_source_info(sample);
    told.delivered.lock().unwrap().push(z_source_info_sn(info));
}

unsafe extern "C" fn on_miss(miss: *const ze_miss_t, told: *mut c_void) {
    let told = &*(told as *const Told);
    told.missed.lock().unwrap().push((*miss).nb);
}

unsafe extern "C" fn on_nothing(_: *const z_loaned_sample_t, _: *mut c_void) {}

unsafe fn key_of(text: &CStr) -> z_view_keyexpr_t {
    let mut key: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut key, text.as_ptr()), Z_OK);
    key
}

unsafe fn config(paced: bool) -> z_owned_config_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    if paced {
        let stated = wz_capi_pico::config_policy::zext_config_set_policy(
            z_config_loan_mut(&mut cfg),
            c"declaration-sync-pacing".as_ptr(),
            c"on".as_ptr(),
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

unsafe fn put(publisher: &ze_owned_advanced_publisher_t, len: usize) -> i32 {
    put_at(publisher, len, None)
}

/// [`put`], the value stamped with `stamp` where one is given: the time a publisher stamps by
/// itself is the host's, which the world's turns do not move.
unsafe fn put_at(
    publisher: &ze_owned_advanced_publisher_t,
    len: usize,
    mut stamp: Option<z_timestamp_t>,
) -> i32 {
    let mut options: ze_advanced_publisher_put_options_t = std::mem::zeroed();
    ze_advanced_publisher_put_options_default(&mut options);
    if let Some(stamp) = &mut stamp {
        options.put_options.timestamp = stamp;
    }
    let mut payload = std::mem::zeroed();
    let bytes = vec![7u8; len];
    assert_eq!(
        z_bytes_copy_from_buf(&mut payload, bytes.as_ptr(), len),
        Z_OK
    );
    i32::from(ze_advanced_publisher_put(
        ze_advanced_publisher_loan(publisher),
        z_bytes_move(&mut payload),
        &mut options,
    ))
}

/// One loss of the link of a subscriber that detects late publishers and recovers holes, in one
/// form: `lost` values are put while no link stands, `max_samples` bounds its history gets and
/// `cached` its publisher's cache. What the subscriber was handed and told, and how
/// many values its publisher put.
unsafe fn relinked(
    paced: bool,
    publisher_dials: bool,
    extra: usize,
    len: usize,
    (lost, max_samples, cached): (u32, usize, usize),
) -> (Vec<u32>, Vec<u32>, u32) {
    let told = Told::default();
    let context = &told as *const Told as *mut c_void;
    let world = World::new();
    let streams = Streams::new();
    let listener = streams.open_listening(&world, &mut config(paced));
    let dialler = streams.open_dialling(&world, &mut config(paced));
    world.until("both links to come up", || {
        world.faces_up(&listener) > 0 && world.faces_up(&dialler) > 0
    });
    let (writes, hears) = if publisher_dials {
        (&dialler, &listener)
    } else {
        (&listener, &dialler)
    };
    let mut held = others(writes, "w", extra);
    held.extend(others(hears, "h", extra));
    let key = key_of(c"demo/adv/relinked");
    let mut options: ze_advanced_publisher_options_t = std::mem::zeroed();
    ze_advanced_publisher_options_default(&mut options);
    options.cache.is_enabled = true;
    options.cache.max_samples = cached;
    options.sample_miss_detection.is_enabled = true;
    options.publisher_detection = true;
    let mut publisher: ze_owned_advanced_publisher_t = std::mem::zeroed();
    let declared = ze_declare_advanced_publisher(
        z_session_loan(&**writes),
        &mut publisher,
        z_view_keyexpr_loan(&key),
        &options,
    );
    assert_eq!(declared, Z_OK);
    let mut options: ze_advanced_subscriber_options_t = std::mem::zeroed();
    ze_advanced_subscriber_options_default(&mut options);
    options.recovery.is_enabled = true;
    options.history.is_enabled = true;
    options.history.detect_late_publishers = true;
    options.history.max_samples = max_samples;
    let mut closure = std::mem::zeroed();
    let made = z_closure_sample(&mut closure, Some(on_sample), None, context);
    assert_eq!(made, Z_OK);
    let mut subscriber: ze_owned_advanced_subscriber_t = std::mem::zeroed();
    let declared = ze_declare_advanced_subscriber(
        z_session_loan(&**hears),
        &mut subscriber,
        z_view_keyexpr_loan(&key),
        z_closure_sample_move(&mut closure),
        &mut options,
    );
    assert_eq!(declared, Z_OK);
    let mut closure = std::mem::zeroed();
    let made = ze_closure_miss(&mut closure, Some(on_miss), None, context);
    assert_eq!(made, Z_OK);
    let declared = ze_advanced_subscriber_declare_background_sample_miss_listener(
        ze_advanced_subscriber_loan(&subscriber),
        ze_closure_miss_move(&mut closure),
    );
    assert_eq!(declared, Z_OK);
    let handed = || told.delivered.lock().unwrap().len();
    world.for_ms(2_000);
    for _ in 0..5 {
        assert_eq!(put(&publisher, len), i32::from(Z_OK));
        world.for_ms(10);
    }
    world.until("the first values", || handed() == 5);

    // A put a link has no room for is refused, numbered and cached all the same.
    streams.lose();
    for _ in 0..lost {
        put(&publisher, len);
    }
    for _ in 0..100 {
        put(&publisher, len);
        world.for_ms(10);
    }
    // Past the end of every get. The last put, made at rest, shows a hole at the end of the others.
    world.for_ms(15_000);
    assert_eq!(put(&publisher, len), i32::from(Z_OK));
    world.for_ms(15_000);
    let delivered = told.delivered.lock().unwrap().clone();
    let missed = told.missed.lock().unwrap().clone();
    let undeclared = ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut subscriber));
    assert_eq!(undeclared, Z_OK);
    let undeclared = ze_undeclare_advanced_publisher(ze_advanced_publisher_move(&mut publisher));
    assert_eq!(undeclared, Z_OK);
    for mut held in held {
        assert_eq!(z_undeclare_subscriber(z_subscriber_move(&mut held)), Z_OK);
    }
    world.close(dialler);
    world.close(listener);
    (delivered, missed, 106 + lost)
}

/// What was put while a subscriber's link was down reaches it once the link is up again, each value
/// once and in order and none told as missed, while its publisher's cache holds them: whoever
/// dialled, whatever else is declared, paced or not, and however few its own history gets ask for.
/// Turned red by a history's end that gives up the hole before what it brought with no get asked
/// for it (`SourceState::unasked`).
#[test]
fn what_a_lost_link_left_out_is_asked_for_and_handed_on() {
    let _program = crate::programs::admit();
    let mut wrong = Vec::new();
    for form in 0..32 {
        let on = |bit: u32| form >> bit & 1 == 1;
        let (extra, len) = (if on(2) { 40 } else { 0 }, if on(3) { 1_000 } else { 32 });
        let max_samples = if on(4) { 2 } else { 0 };
        // SAFETY: every value is a live local of the call, let go of once.
        let (delivered, missed, puts) =
            unsafe { relinked(on(0), on(1), extra, len, (10, max_samples, 200)) };
        if !missed.is_empty() || !delivered.iter().copied().eq(0..puts) {
            wrong.push(format!(
                "paced {}, dials {}, {extra} more, {len} B, at most {max_samples}: \
                 {puts} puts, missed {missed:?}, delivered {delivered:?}",
                on(0),
                on(1)
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// What the cache let go of while the link was down is told as missed, once, and what it still holds
/// is handed on. Turned red by a hole asked for again and again, or by one told short.
#[test]
fn what_the_cache_let_go_of_while_the_link_was_down_is_told_once() {
    let _program = crate::programs::admit();
    // SAFETY: every value is a live local of the call, let go of once.
    let (delivered, missed, puts) = unsafe { relinked(false, false, 0, 32, (40, 2, 10)) };
    let missed_in_all: u32 = missed.iter().sum();
    assert_eq!(missed.len(), 1, "{missed:?}");
    assert!((1..=40).contains(&missed_in_all), "{missed:?}");
    let first = 5 + missed_in_all;
    assert_eq!(delivered, (0..5).chain(first..puts).collect::<Vec<u32>>());
}

/// One life of the publisher of [`heard_of`], whose session opens under the one id each time.
#[derive(Clone, Copy)]
struct Life {
    /// The time its first value is put at by its clock, in milliseconds.
    from_ms: u64,
    /// The time by that clock from one value to the next.
    apart_ms: u64,
    puts: u64,
    /// The time its values wait for once its publisher is declared, that each takes, and that the
    /// session closes after the last.
    waits_ms: u64,
    each_ms: u64,
    rests_ms: u64,
    /// The time from its end to the next life.
    away_ms: u64,
}

/// The session of `life`, its advanced publisher and the values it puts.
unsafe fn one_life(world: &World, streams: &std::sync::Arc<Streams>, life: Life) {
    let mut cfg = config(false);
    let named = zp_config_insert(
        z_config_loan_mut(&mut cfg),
        Z_CONFIG_SESSION_ZID_KEY,
        c"5e551011-0000-4000-8000-000000000001".as_ptr(),
    );
    assert_eq!(named, Z_OK);
    let session = streams.open_dialling(world, &mut cfg);
    world.until("the publisher's link to come up", || {
        world.faces_up(&session) > 0
    });
    let mut options: ze_advanced_publisher_options_t = std::mem::zeroed();
    ze_advanced_publisher_options_default(&mut options);
    options.cache.is_enabled = true;
    options.cache.max_samples = 16;
    options.sample_miss_detection.is_enabled = true;
    options.publisher_detection = true;
    let mut publisher: ze_owned_advanced_publisher_t = std::mem::zeroed();
    let declared = ze_declare_advanced_publisher(
        z_session_loan(&*session),
        &mut publisher,
        z_view_keyexpr_loan(&key_of(c"demo/adv/restarted")),
        &options,
    );
    assert_eq!(declared, Z_OK);
    world.for_ms(life.waits_ms);
    for nth in 0..life.puts {
        let mut stamp: z_timestamp_t = std::mem::zeroed();
        stamp.valid = true;
        stamp.id.id = [5; 16];
        stamp.time = ((life.from_ms + nth * life.apart_ms) << 32) / 1_000;
        assert_eq!(put_at(&publisher, 32, Some(stamp)), i32::from(Z_OK));
        world.for_ms(life.each_ms);
    }
    world.for_ms(life.rests_ms);
    let undeclared = ze_undeclare_advanced_publisher(ze_advanced_publisher_move(&mut publisher));
    assert_eq!(undeclared, Z_OK);
    world.close(session);
    world.for_ms(life.away_ms);
}

/// The numbers of the values a subscriber was handed, and the holes it was told of, of a publisher whose
/// session closes and opens again under its own id for each of `lives`.
unsafe fn heard_of(lives: [Life; 2]) -> (Vec<u32>, Vec<u32>) {
    let told = Told::default();
    let context = &told as *const Told as *mut c_void;
    let world = World::new();
    let streams = Streams::new();
    let hears = streams.open_listening(&world, &mut config(false));
    let mut options: ze_advanced_subscriber_options_t = std::mem::zeroed();
    ze_advanced_subscriber_options_default(&mut options);
    options.recovery.is_enabled = true;
    options.history.is_enabled = true;
    options.history.detect_late_publishers = true;
    let mut closure = std::mem::zeroed();
    let made = z_closure_sample(&mut closure, Some(on_sample), None, context);
    assert_eq!(made, Z_OK);
    let mut subscriber: ze_owned_advanced_subscriber_t = std::mem::zeroed();
    let declared = ze_declare_advanced_subscriber(
        z_session_loan(&*hears),
        &mut subscriber,
        z_view_keyexpr_loan(&key_of(c"demo/adv/restarted")),
        z_closure_sample_move(&mut closure),
        &mut options,
    );
    assert_eq!(declared, Z_OK);
    let mut closure = std::mem::zeroed();
    let made = ze_closure_miss(&mut closure, Some(on_miss), None, context);
    assert_eq!(made, Z_OK);
    let declared = ze_advanced_subscriber_declare_background_sample_miss_listener(
        ze_advanced_subscriber_loan(&subscriber),
        ze_closure_miss_move(&mut closure),
    );
    assert_eq!(declared, Z_OK);
    for life in lives {
        one_life(&world, &streams, life);
    }
    // Past the end of every get.
    world.for_ms(15_000);
    let missed = told.missed.lock().unwrap().clone();
    let delivered = told.delivered.lock().unwrap().clone();
    let undeclared = ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(&mut subscriber));
    assert_eq!(undeclared, Z_OK);
    world.close(hears);
    (delivered, missed)
}

/// A publisher whose session closes and opens again under its own id counts from zero again: its
/// subscriber is handed every value of the new life, each once and in order, and told of none
/// missed, whether the values wait for the publisher's token or go with it. Turned red by a number
/// at or behind the last one delivered read as a value already handed on.
#[test]
fn a_publisher_whose_session_started_again_is_heard_from_its_first_value() {
    let _program = crate::programs::admit();
    for waits_ms in [2_000, 0] {
        let life = |from_ms, puts| Life {
            from_ms,
            apart_ms: 1_000,
            puts,
            waits_ms,
            each_ms: 10,
            rests_ms: 15_000,
            away_ms: 2_000,
        };
        // SAFETY: every value is a live local of the call, let go of once.
        let (delivered, missed) = unsafe { heard_of([life(100_000, 9), life(200_000, 4)]) };
        assert_eq!(delivered, (0..9).chain(0..4).collect::<Vec<u32>>());
        assert!(missed.is_empty(), "{missed:?}");
    }
}

/// So it is however soon the second life begins, whose first values its clock puts within the instant of
/// the last of the first, or before it: the two are told apart by who put the values, not by when.
/// Turned red by a session that numbers its entities from 1 under an id it had before
/// (`entities_from` of the engine), whose second publisher is then the first one, its numbers gone back.
#[test]
fn a_publisher_whose_session_started_again_at_once_is_heard_from_its_first_value() {
    let _program = crate::programs::admit();
    for (waits_ms, again_at_ms) in [(2_000, 100_700), (0, 100_030), (0, 99_000)] {
        let life = |from_ms| Life {
            from_ms,
            apart_ms: 1,
            puts: 20,
            waits_ms,
            each_ms: 10,
            rests_ms: 100,
            away_ms: 10,
        };
        // SAFETY: every value is a live local of the call, let go of once.
        let (delivered, missed) = unsafe { heard_of([life(100_000), life(again_at_ms)]) };
        let whole: Vec<u32> = (0..20).chain(0..20).collect();
        assert_eq!(delivered, whole, "again at {again_at_ms}");
        assert!(missed.is_empty(), "again at {again_at_ms}: {missed:?}");
    }
}

/// What a publisher put in one burst ahead of its session's close is handed on, though its session opens
/// again under its id while the history asked for as it came is still waited for: the values of both lives,
/// each once and each life's in order. Turned red as the scene before is, by a second life whose first
/// value ends the wait of the first's.
#[test]
fn what_a_publisher_put_ahead_of_its_close_is_heard_as_it_starts_again() {
    let _program = crate::programs::admit();
    for away_ms in [1_500, 4_000, 9_000] {
        let life = |from_ms| Life {
            from_ms,
            apart_ms: 0,
            puts: 20,
            waits_ms: 0,
            each_ms: 0,
            rests_ms: 0,
            away_ms,
        };
        // SAFETY: every value is a live local of the call, let go of once.
        let (delivered, missed) = unsafe { heard_of([life(100_000), life(100_000 + away_ms)]) };
        let whole: Vec<u32> = (0..20).chain(0..20).collect();
        assert_eq!(delivered, whole, "away for {away_ms}");
        assert!(missed.is_empty(), "away for {away_ms}: {missed:?}");
    }
}
