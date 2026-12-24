// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! Where the form of a key is judged, driven through the exported `z_*` symbols as a C program
//! would: by the checked doors that make a key, and by no door that declares or asks on one.

// Every door of a key: a build without one of them has no such door to hand a key to.
#![cfg(all(
    feature = "peer",
    feature = "query",
    feature = "queryable",
    feature = "liveliness-get"
))]

use crate::opened::Opened;
use std::ffi::CStr;

use wz_capi_c::abi::{
    z_loaned_keyexpr_t, z_loaned_session_t, z_moved_closure_query_t, z_moved_closure_reply_t,
    z_moved_closure_sample_t, z_moved_config_t, z_owned_closure_query_t, z_owned_closure_reply_t,
    z_owned_closure_sample_t, z_owned_config_t, z_owned_keyexpr_t, z_owned_liveliness_token_t,
    z_owned_publisher_t, z_owned_querier_t, z_owned_queryable_t, z_owned_session_t,
    z_owned_subscriber_t, z_view_keyexpr_t,
};
use wz_capi_c::config::{z_config_default, z_config_loan_mut, zc_config_insert_json5};
use wz_capi_c::get::{z_closure_reply, z_get};
use wz_capi_c::keyexpr::{
    z_keyexpr_from_str, z_view_keyexpr_from_str, z_view_keyexpr_from_str_unchecked,
    z_view_keyexpr_from_substr, z_view_keyexpr_loan,
};
use wz_capi_c::liveliness::{
    z_liveliness_declare_subscriber, z_liveliness_declare_token, z_liveliness_get,
};
use wz_capi_c::publisher::z_declare_publisher;
use wz_capi_c::querier::z_declare_querier;
use wz_capi_c::query::{z_closure_query, z_declare_queryable};
use wz_capi_c::result::{Z_EINVAL, Z_OK};
use wz_capi_c::session::{z_open, z_session_loan};
use wz_capi_c::sub::{z_closure_sample, z_declare_subscriber};

/// A peer that neither scouts nor listens.
unsafe fn open() -> Opened {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    for (key, value) in [
        (c"scouting/multicast/enabled", c"false"),
        (c"listen/endpoints", c"[]"),
    ] {
        assert_eq!(
            zc_config_insert_json5(z_config_loan_mut(&mut cfg), key.as_ptr(), value.as_ptr()),
            Z_OK
        );
    }
    let mut session: z_owned_session_t = std::mem::zeroed();
    let rc = z_open(
        &mut session,
        (&mut cfg as *mut z_owned_config_t).cast::<z_moved_config_t>(),
        std::ptr::null(),
    );
    let session = Opened::new(session);
    assert_eq!(rc, Z_OK);
    session
}

unsafe fn samples() -> z_owned_closure_sample_t {
    let mut closure = std::mem::zeroed();
    z_closure_sample(&mut closure, None, None, std::ptr::null_mut());
    closure
}

unsafe fn replies() -> z_owned_closure_reply_t {
    let mut closure = std::mem::zeroed();
    z_closure_reply(&mut closure, None, None, std::ptr::null_mut());
    closure
}

/// What each door that declares or asks on a key answers for `key`, by the door's name. What a
/// door declared goes with the session.
unsafe fn doors_on(
    session: *const z_loaned_session_t,
    key: *const z_loaned_keyexpr_t,
) -> Vec<(&'static str, i8)> {
    let mut answers = Vec::new();
    let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
    let mut closure = samples();
    answers.push((
        "z_declare_subscriber",
        z_declare_subscriber(
            session,
            &mut subscriber,
            key,
            (&mut closure as *mut z_owned_closure_sample_t).cast::<z_moved_closure_sample_t>(),
            std::ptr::null_mut(),
        ),
    ));
    let mut publisher: z_owned_publisher_t = std::mem::zeroed();
    answers.push((
        "z_declare_publisher",
        z_declare_publisher(session, &mut publisher, key, std::ptr::null_mut()),
    ));
    let mut queryable: z_owned_queryable_t = std::mem::zeroed();
    let mut closure: z_owned_closure_query_t = std::mem::zeroed();
    z_closure_query(&mut closure, None, None, std::ptr::null_mut());
    answers.push((
        "z_declare_queryable",
        z_declare_queryable(
            session,
            &mut queryable,
            key,
            (&mut closure as *mut z_owned_closure_query_t).cast::<z_moved_closure_query_t>(),
            std::ptr::null_mut(),
        ),
    ));
    let mut querier: z_owned_querier_t = std::mem::zeroed();
    answers.push((
        "z_declare_querier",
        z_declare_querier(session, &mut querier, key, std::ptr::null_mut()),
    ));
    let mut token: z_owned_liveliness_token_t = std::mem::zeroed();
    answers.push((
        "z_liveliness_declare_token",
        z_liveliness_declare_token(session, &mut token, key, std::ptr::null()),
    ));
    let mut watcher: z_owned_subscriber_t = std::mem::zeroed();
    let mut closure = samples();
    answers.push((
        "z_liveliness_declare_subscriber",
        z_liveliness_declare_subscriber(
            session,
            &mut watcher,
            key,
            (&mut closure as *mut z_owned_closure_sample_t).cast::<z_moved_closure_sample_t>(),
            std::ptr::null_mut(),
        ),
    ));
    let mut closure = replies();
    answers.push((
        "z_get",
        z_get(
            session,
            key,
            c"".as_ptr(),
            (&mut closure as *mut z_owned_closure_reply_t).cast::<z_moved_closure_reply_t>(),
            std::ptr::null_mut(),
        ),
    ));
    let mut closure = replies();
    answers.push((
        "z_liveliness_get",
        z_liveliness_get(
            session,
            key,
            (&mut closure as *mut z_owned_closure_reply_t).cast::<z_moved_closure_reply_t>(),
            std::ptr::null_mut(),
        ),
    ));
    answers
}

/// A text out of canon form makes no key by a checked door, and the key an unchecked door makes
/// of it is taken as the caller's by every door that declares or asks on one, as zenoh-c takes
/// it. A key a zenoh-pico peer's canonizer stops on is in canon form: a checked door makes it and
/// every door takes it. Turned red by a door that judges a key it is handed, and by a checked
/// door that does not judge.
#[test]
fn a_key_is_judged_where_it_is_made_and_by_no_door_it_is_handed_to() {
    // SAFETY: a session, key views and closures this test makes, each a local moved once; the
    // texts are literals, which outlive the views over them.
    unsafe {
        for text in [c"wz//form", c"wz/form/", c"wz/form/**/*", c"wz/$*/form"] {
            let text: &CStr = text;
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(
                z_view_keyexpr_from_str(&mut view, text.as_ptr()),
                Z_EINVAL,
                "{text:?}"
            );
            assert_eq!(
                z_view_keyexpr_from_substr(&mut view, text.as_ptr(), text.to_bytes().len()),
                Z_EINVAL,
                "{text:?}"
            );
            let mut owned: z_owned_keyexpr_t = std::mem::zeroed();
            assert_eq!(
                z_keyexpr_from_str(&mut owned, text.as_ptr()),
                Z_EINVAL,
                "{text:?}"
            );
        }

        let session = open();
        let mut unchecked: z_view_keyexpr_t = std::mem::zeroed();
        z_view_keyexpr_from_str_unchecked(&mut unchecked, c"wz/form/**/*".as_ptr());
        let mut stops_pico: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(
            z_view_keyexpr_from_str(&mut stops_pico, c"wz/**/c/*".as_ptr()),
            Z_OK
        );
        for view in [&unchecked, &stops_pico] {
            for (door, answer) in doors_on(z_session_loan(&*session), z_view_keyexpr_loan(view)) {
                assert_eq!(answer, Z_OK, "{door}");
            }
        }
    }
}
