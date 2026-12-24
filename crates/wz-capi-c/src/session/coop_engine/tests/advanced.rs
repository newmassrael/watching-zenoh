// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The advanced publisher and subscriber through the doors, on sessions of this library that meet in
//! the simulated world (`crate::sim_world`): the cache's answers and the live samples are read once
//! the world rests, and a period passes in the world's time.

use super::matching::count_matched;
use super::*;
use crate::sim_world::World;

/// A query callback that counts the queries it is handed and answers none.
#[cfg(all(feature = "queryable", feature = "time-base"))]
unsafe extern "C" fn count_query(
    _query: *mut crate::abi::z_loaned_query_t,
    context: *mut std::ffi::c_void,
) {
    // SAFETY: the context is a leaked `Heard` of the test's.
    unsafe {
        (*(context as *const Heard))
            .samples
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
}

/// An advanced subscriber given a period asks the source it met again each period on this
/// engine: once its live sample names the publisher, the gets on the publisher's recovery key
/// keep coming, which a queryable of the peer beside the publisher's cache counts. The build
/// chooses how the jobs are run (`advanced-periodic-at-declare`: one job from the declaration,
/// else one for each source), and either asks each period. Turned red by a job the engine does
/// not run, or a subscriber whose declaration starts none.
#[cfg(all(feature = "queryable", feature = "time-base"))]
#[test]
fn an_advanced_subscriber_asks_the_source_it_met_each_period() {
    use crate::abi::{
        z_moved_closure_query_t, z_moved_closure_sample_t, z_moved_queryable_t,
        z_owned_closure_query_t, z_owned_closure_sample_t, z_owned_queryable_t, z_view_keyexpr_t,
    };
    use crate::advanced::{
        ze_advanced_publisher_loan, ze_advanced_publisher_options_default,
        ze_advanced_publisher_options_t, ze_advanced_publisher_put,
        ze_advanced_subscriber_options_default, ze_advanced_subscriber_options_t,
        ze_declare_advanced_publisher, ze_declare_advanced_subscriber,
        ze_moved_advanced_publisher_t, ze_moved_advanced_subscriber_t,
        ze_owned_advanced_publisher_t, ze_owned_advanced_subscriber_t,
        ze_undeclare_advanced_publisher, ze_undeclare_advanced_subscriber,
    };
    use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
    use std::sync::atomic::Ordering::SeqCst;

    let world = World::new();
    let endpoint = format!("[\"{}\"]", World::locator(0));
    let live: &'static Lengths = Box::leak(Box::default());
    let asked: &'static Heard = Box::leak(Box::default());
    // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
    unsafe {
        let peer = world.opened(
            &[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint.clone()),
            ],
            "the peer listens",
        );
        let client = world.opened(
            &[
                ("mode", "\"client\"".to_owned()),
                ("connect/endpoints", endpoint),
            ],
            "the client reaches the peer",
        );
        world.turns_to_rest();
        let key = CString::new("wz/coop/periodic").unwrap();
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
        let ke = z_view_keyexpr_loan(&view);
        let recovery = CString::new("wz/coop/periodic/@adv/**").unwrap();
        let mut recovery_view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(
            z_view_keyexpr_from_str(&mut recovery_view, recovery.as_ptr()),
            Z_OK
        );

        let mut on_query: z_owned_closure_query_t = std::mem::zeroed();
        crate::query::z_closure_query(
            &mut on_query,
            Some(count_query),
            None,
            (asked as *const Heard).cast_mut().cast(),
        );
        let mut queryable: z_owned_queryable_t = std::mem::zeroed();
        assert_eq!(
            crate::query::z_declare_queryable(
                z_session_loan(&*peer),
                &mut queryable,
                z_view_keyexpr_loan(&recovery_view),
                (&mut on_query as *mut z_owned_closure_query_t).cast::<z_moved_closure_query_t>(),
                std::ptr::null_mut(),
            ),
            Z_OK
        );

        let mut options: ze_advanced_publisher_options_t = std::mem::zeroed();
        ze_advanced_publisher_options_default(&mut options);
        options.cache.is_enabled = true;
        options.cache.max_samples = 4;
        options.sample_miss_detection.is_enabled = true;
        let mut publisher: ze_owned_advanced_publisher_t = std::mem::zeroed();
        assert_eq!(
            ze_declare_advanced_publisher(z_session_loan(&*peer), &mut publisher, ke, &mut options),
            Z_OK
        );

        let mut sub_options: ze_advanced_subscriber_options_t = std::mem::zeroed();
        ze_advanced_subscriber_options_default(&mut sub_options);
        sub_options.recovery.is_enabled = true;
        sub_options.recovery.last_sample_miss_detection.is_enabled = true;
        sub_options
            .recovery
            .last_sample_miss_detection
            .periodic_queries_period_ms = 50;
        let mut closure = length_closure(live);
        let mut subscriber: ze_owned_advanced_subscriber_t = std::mem::zeroed();
        assert_eq!(
            ze_declare_advanced_subscriber(
                z_session_loan(&*client),
                &mut subscriber,
                ke,
                (&mut closure as *mut z_owned_closure_sample_t).cast::<z_moved_closure_sample_t>(),
                &mut sub_options,
            ),
            Z_OK,
            "a subscriber with periodic queries declares on this engine"
        );

        let loaned = ze_advanced_publisher_loan(&publisher);
        world.turns_to_rest();
        let mut payload = payload_of(2);
        assert_eq!(
            ze_advanced_publisher_put(
                loaned,
                (&mut payload as *mut crate::abi::z_owned_bytes_t)
                    .cast::<crate::abi::z_moved_bytes_t>(),
                std::ptr::null_mut(),
            ),
            Z_OK
        );
        world.turns_to_rest();
        assert_eq!(
            live.0.lock().unwrap().len(),
            1,
            "a live sample names the publisher to the subscriber"
        );
        let met = asked.samples.load(SeqCst);
        world.run_ms(4 * 50);
        assert!(
            (met + 3..=met + 5).contains(&asked.samples.load(SeqCst)),
            "the source it met is asked again each period: {} after {met}",
            asked.samples.load(SeqCst)
        );

        assert_eq!(
            ze_undeclare_advanced_subscriber(
                (&mut subscriber as *mut ze_owned_advanced_subscriber_t)
                    .cast::<ze_moved_advanced_subscriber_t>()
            ),
            Z_OK
        );
        assert_eq!(
            ze_undeclare_advanced_publisher(
                (&mut publisher as *mut ze_owned_advanced_publisher_t)
                    .cast::<ze_moved_advanced_publisher_t>()
            ),
            Z_OK
        );
        assert_eq!(
            crate::query::z_undeclare_queryable(
                (&mut queryable as *mut z_owned_queryable_t).cast::<z_moved_queryable_t>()
            ),
            Z_OK
        );
        world.end([client, peer]);
    }
}

/// An advanced publisher and subscriber on two sessions of this engine, a peer that listens
/// and a client that dials it: the samples the publisher put before the subscriber came are
/// answered out of its cache by the subscriber's history get, in order, and the one put after
/// follows them live; the publisher matches the subscriber, by its status and its listener,
/// read off the write filter of the plain publisher it sends through; the subscriber's
/// detection of
/// publishers is told the publisher's token, and the publisher's identity is its session's.
/// Turned red by a cache that answers nothing on this engine, a sample that is not stamped
/// and numbered, a matching read off nothing, or a token the publisher did not declare.
#[test]
fn an_advanced_publishers_cache_answers_a_late_subscriber_and_live_samples_follow() {
    use crate::abi::{
        z_moved_closure_sample_t, z_moved_subscriber_t, z_owned_closure_sample_t,
        z_owned_subscriber_t, z_view_keyexpr_t,
    };
    use crate::advanced::{
        ze_advanced_publisher_id, ze_advanced_publisher_loan,
        ze_advanced_publisher_options_default, ze_advanced_publisher_options_t,
        ze_advanced_publisher_put, ze_advanced_subscriber_detect_publishers,
        ze_advanced_subscriber_loan, ze_advanced_subscriber_options_default,
        ze_advanced_subscriber_options_t, ze_declare_advanced_publisher,
        ze_declare_advanced_subscriber, ze_moved_advanced_publisher_t,
        ze_moved_advanced_subscriber_t, ze_owned_advanced_publisher_t,
        ze_owned_advanced_subscriber_t, ze_undeclare_advanced_publisher,
        ze_undeclare_advanced_subscriber,
    };
    use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};

    let world = World::new();
    let endpoint = format!("[\"{}\"]", World::locator(0));
    let history: &'static Lengths = Box::leak(Box::default());
    let detected: &'static Heard = Box::leak(Box::default());
    let matched: &'static Heard = Box::leak(Box::default());
    // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
    unsafe {
        let peer = world.opened(
            &[
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", endpoint.clone()),
            ],
            "the peer listens",
        );
        let key = CString::new("wz/coop/advanced").unwrap();
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
        let ke = z_view_keyexpr_loan(&view);

        let mut options: ze_advanced_publisher_options_t = std::mem::zeroed();
        ze_advanced_publisher_options_default(&mut options);
        options.cache.is_enabled = true;
        options.cache.max_samples = 10;
        options.sample_miss_detection.is_enabled = true;
        options.publisher_detection = true;
        let mut publisher: ze_owned_advanced_publisher_t = std::mem::zeroed();
        assert_eq!(
            ze_declare_advanced_publisher(z_session_loan(&*peer), &mut publisher, ke, &mut options),
            Z_OK,
            "a cache with miss detection declares on a peer that does not stamp"
        );
        let loaned = ze_advanced_publisher_loan(&publisher);
        let id = ze_advanced_publisher_id(loaned);
        assert_eq!(id.zid.id, crate::zid::z_info_zid(z_session_loan(&*peer)).id);
        let put = |len: usize| {
            let mut payload = payload_of(len);
            ze_advanced_publisher_put(
                loaned,
                (&mut payload as *mut crate::abi::z_owned_bytes_t)
                    .cast::<crate::abi::z_moved_bytes_t>(),
                std::ptr::null_mut(),
            )
        };
        for len in 1..=3 {
            assert_eq!(put(len), Z_OK);
        }
        let mut on_match: crate::matching::z_owned_closure_matching_status_t = std::mem::zeroed();
        crate::matching::z_closure_matching_status(
            &mut on_match,
            Some(count_matched),
            None,
            (matched as *const Heard).cast_mut().cast(),
        );
        let mut listener: crate::matching::z_owned_matching_listener_t = std::mem::zeroed();
        assert_eq!(
            crate::matching::ze_advanced_publisher_declare_matching_listener(
                loaned,
                &mut listener,
                (&mut on_match as *mut crate::matching::z_owned_closure_matching_status_t)
                    .cast::<crate::matching::z_moved_closure_matching_status_t>(),
            ),
            Z_OK
        );
        assert_eq!(
            matched.samples.load(std::sync::atomic::Ordering::SeqCst),
            0,
            "nothing matches before the client subscribes"
        );

        let client = world.opened(
            &[
                ("mode", "\"client\"".to_owned()),
                ("connect/endpoints", endpoint),
            ],
            "the client reaches the peer",
        );
        world.turns_to_rest();
        let mut sub_options: ze_advanced_subscriber_options_t = std::mem::zeroed();
        ze_advanced_subscriber_options_default(&mut sub_options);
        sub_options.history.is_enabled = true;
        let mut closure = length_closure(history);
        let mut subscriber: ze_owned_advanced_subscriber_t = std::mem::zeroed();
        assert_eq!(
            ze_declare_advanced_subscriber(
                z_session_loan(&*client),
                &mut subscriber,
                ke,
                (&mut closure as *mut z_owned_closure_sample_t).cast::<z_moved_closure_sample_t>(),
                &mut sub_options,
            ),
            Z_OK
        );
        world.turns_to_rest();
        assert!(
            history.0.lock().unwrap().len() == 3,
            "the history get was answered out of the cache: {:?}",
            history.0.lock().unwrap()
        );
        assert_eq!(*history.0.lock().unwrap(), [1, 2, 3]);

        assert_eq!(put(4), Z_OK);
        world.turns_to_rest();
        assert!(
            history.0.lock().unwrap().len() == 4,
            "the sample put after the history followed it live"
        );
        assert_eq!(*history.0.lock().unwrap(), [1, 2, 3, 4]);

        let mut status = crate::matching::z_matching_status_t { matching: false };
        assert_eq!(
            crate::matching::ze_advanced_publisher_get_matching_status(loaned, &mut status),
            Z_OK
        );
        assert!(
            status.matching,
            "the publisher matches the client's subscriber"
        );
        world.turns_to_rest();
        assert_eq!(
            matched.samples.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "the matching listener is told the publisher matches"
        );
        assert_eq!(
            crate::matching::z_undeclare_matching_listener(
                (&mut listener as *mut crate::matching::z_owned_matching_listener_t)
                    .cast::<crate::matching::z_moved_matching_listener_t>()
            ),
            Z_OK
        );

        let mut detection: z_owned_closure_sample_t = std::mem::zeroed();
        crate::sub::z_closure_sample(
            &mut detection,
            Some(hear),
            None,
            (detected as *const Heard).cast_mut().cast(),
        );
        let mut detect_options =
            crate::liveliness::z_liveliness_subscriber_options_t { history: true };
        let mut detector: z_owned_subscriber_t = std::mem::zeroed();
        assert_eq!(
            ze_advanced_subscriber_detect_publishers(
                ze_advanced_subscriber_loan(&subscriber),
                &mut detector,
                (&mut detection as *mut z_owned_closure_sample_t)
                    .cast::<z_moved_closure_sample_t>(),
                &mut detect_options,
            ),
            Z_OK
        );
        world.turns_to_rest();
        assert_eq!(
            detected.samples.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "the detection is told the publisher's token"
        );

        assert_eq!(
            crate::sub::z_undeclare_subscriber(
                (&mut detector as *mut z_owned_subscriber_t).cast::<z_moved_subscriber_t>()
            ),
            Z_OK
        );
        assert_eq!(
            ze_undeclare_advanced_subscriber(
                (&mut subscriber as *mut ze_owned_advanced_subscriber_t)
                    .cast::<ze_moved_advanced_subscriber_t>()
            ),
            Z_OK
        );
        assert_eq!(
            ze_undeclare_advanced_publisher(
                (&mut publisher as *mut ze_owned_advanced_publisher_t)
                    .cast::<ze_moved_advanced_publisher_t>()
            ),
            Z_OK
        );
        world.end([client, peer]);
    }
}

/// An advanced publisher is refused before anything is declared, the gravestone left: on no
/// session (`Z_ENULL`), with a heartbeat of no period (`Z_EINVAL`), and with a cache that
/// orders by time on a session whose role does not stamp (`Z_EGENERIC`, as upstream's
/// publisher on a node with no clock); the same cache on a session that stamps is declared.
/// Turned red by a refusal that declares, or a clock read off anything but the session's.
#[cfg(feature = "timestamping")]
#[test]
fn an_advanced_publisher_is_refused_where_its_options_or_its_session_refuse_it() {
    use crate::abi::z_view_keyexpr_t;
    use crate::advanced::{
        ze_advanced_publisher_options_default, ze_advanced_publisher_options_t,
        ze_declare_advanced_publisher, ze_internal_advanced_publisher_check,
        ze_moved_advanced_publisher_t, ze_owned_advanced_publisher_t,
        ze_undeclare_advanced_publisher, ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_PERIODIC,
    };
    use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};

    let key = CString::new("wz/coop/advanced/refused").unwrap();
    // SAFETY: every handle is a local of the test's, used on this thread and dropped by move.
    unsafe {
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
        let ke = z_view_keyexpr_loan(&view);
        let declare = |session: *const crate::abi::z_loaned_session_t,
                       options: &mut ze_advanced_publisher_options_t| {
            let mut publisher: ze_owned_advanced_publisher_t = std::mem::zeroed();
            let code = ze_declare_advanced_publisher(session, &mut publisher, ke, options);
            let declared = ze_internal_advanced_publisher_check(&publisher);
            if declared {
                assert_eq!(
                    ze_undeclare_advanced_publisher(
                        (&mut publisher as *mut ze_owned_advanced_publisher_t)
                            .cast::<ze_moved_advanced_publisher_t>()
                    ),
                    Z_OK
                );
            }
            (code, declared)
        };
        let mut plain: ze_advanced_publisher_options_t = std::mem::zeroed();
        ze_advanced_publisher_options_default(&mut plain);
        assert_eq!(declare(std::ptr::null(), &mut plain), (Z_ENULL, false));

        let mut no_period: ze_advanced_publisher_options_t = std::mem::zeroed();
        ze_advanced_publisher_options_default(&mut no_period);
        no_period.sample_miss_detection.is_enabled = true;
        no_period.sample_miss_detection.heartbeat_mode =
            ZE_ADVANCED_PUBLISHER_HEARTBEAT_MODE_PERIODIC;
        no_period.sample_miss_detection.heartbeat_period_ms = 0;
        let mut by_time: ze_advanced_publisher_options_t = std::mem::zeroed();
        ze_advanced_publisher_options_default(&mut by_time);
        by_time.cache.is_enabled = true;

        for (stamps, cached) in [(false, crate::result::Z_EGENERIC), (true, Z_OK)] {
            let world = World::new();
            let mut entries = vec![
                ("mode", "\"peer\"".to_owned()),
                ("listen/endpoints", format!("[\"{}\"]", World::locator(0))),
            ];
            if stamps {
                entries.push(("timestamping", "{ enabled: { peer: true } }".to_owned()));
            }
            let session = world.opened(&entries, "the peer opens");
            let loaned = z_session_loan(&*session);
            assert_eq!(
                declare(loaned, &mut no_period),
                (crate::result::Z_EINVAL, false),
                "a heartbeat of no period, stamping {stamps}"
            );
            assert_eq!(
                declare(loaned, &mut by_time),
                (cached, cached == Z_OK),
                "a cache ordered by time, stamping {stamps}"
            );
            assert_eq!(declare(loaned, &mut plain), (Z_OK, true));
            world.end([session]);
        }
    }
}
