// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What every door that states an option of a C enum does with a value the enum does not name,
//! driven through the exported `z_*` symbols as a C program would: it refuses the call with
//! `Z_EINVAL`, declares nothing and leaves what it writes in its gravestone state, and a value moved
//! into the call is consumed all the same. The CONTROL of each door is its default options.

// Every door with an enum option: a build without one of them has no such door to hand it to.
#![cfg(all(feature = "peer", feature = "query", feature = "queryable"))]

use crate::opened::Opened;
use std::ffi::CStr;

use wz_capi_c::abi::{
    z_loaned_session_t, z_moved_bytes_t, z_moved_closure_query_t, z_moved_closure_reply_t,
    z_moved_closure_sample_t, z_moved_config_t, z_moved_publisher_t, z_moved_querier_t,
    z_moved_queryable_t, z_moved_subscriber_t, z_owned_bytes_t, z_owned_closure_query_t,
    z_owned_closure_reply_t, z_owned_closure_sample_t, z_owned_config_t, z_owned_publisher_t,
    z_owned_querier_t, z_owned_queryable_t, z_owned_session_t, z_owned_subscriber_t,
    z_view_keyexpr_t,
};
use wz_capi_c::bytes::{z_bytes_copy_from_str, z_internal_bytes_check};
use wz_capi_c::config::{z_config_default, z_config_loan_mut, zc_config_insert_json5};
use wz_capi_c::get::{z_closure_reply, z_get, z_get_options_default, z_get_options_t};
use wz_capi_c::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
use wz_capi_c::publisher::{
    z_declare_publisher, z_internal_publisher_check, z_publisher_drop, z_publisher_options_default,
    z_publisher_options_t,
};
use wz_capi_c::put::{
    z_delete, z_delete_options_default, z_delete_options_t, z_put, z_put_options_default,
    z_put_options_t,
};
use wz_capi_c::querier::{
    z_declare_querier, z_internal_querier_check, z_querier_drop, z_querier_options_default,
    z_querier_options_t,
};
use wz_capi_c::query::{
    z_closure_query, z_declare_queryable, z_internal_queryable_check, z_queryable_drop,
    z_queryable_options_default, z_queryable_options_t,
};
use wz_capi_c::result::{Z_EINVAL, Z_OK};
use wz_capi_c::session::{z_open, z_session_loan};
use wz_capi_c::sub::{
    z_closure_sample, z_declare_subscriber, z_internal_subscriber_check, z_subscriber_drop,
    z_subscriber_options_default, z_subscriber_options_t,
};

const KEY: &CStr = c"wz/enum-options/refused";

/// The options of a write, of a query and of a publisher's and a querier's declaration, each with
/// one enum field changed to a value its enum does not name, by the field's name.
const PRIORITY: [i32; 3] = [0, 8, -1];
const CONGESTION: [i32; 2] = [7, -1];
const LOCALITY: [i32; 2] = [3, -1];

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

unsafe fn key() -> z_view_keyexpr_t {
    let mut view: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut view, KEY.as_ptr()), Z_OK);
    view
}

/// What `z_put` answers for options its defaults `change` changes, and whether the payload moved
/// into it was consumed.
unsafe fn put(
    session: *const z_loaned_session_t,
    change: &dyn Fn(&mut z_put_options_t),
) -> (i8, bool) {
    let mut payload: z_owned_bytes_t = std::mem::zeroed();
    assert_eq!(z_bytes_copy_from_str(&mut payload, c"hello".as_ptr()), Z_OK);
    let mut opts: z_put_options_t = std::mem::zeroed();
    z_put_options_default(&mut opts);
    change(&mut opts);
    let rc = z_put(
        session,
        z_view_keyexpr_loan(&key()),
        (&mut payload as *mut z_owned_bytes_t).cast::<z_moved_bytes_t>(),
        &mut opts,
    );
    (rc, !z_internal_bytes_check(&payload))
}

unsafe fn delete(
    session: *const z_loaned_session_t,
    change: &dyn Fn(&mut z_delete_options_t),
) -> i8 {
    let mut opts: z_delete_options_t = std::mem::zeroed();
    z_delete_options_default(&mut opts);
    change(&mut opts);
    z_delete(session, z_view_keyexpr_loan(&key()), &mut opts)
}

unsafe fn get(session: *const z_loaned_session_t, change: &dyn Fn(&mut z_get_options_t)) -> i8 {
    let mut closure: z_owned_closure_reply_t = std::mem::zeroed();
    z_closure_reply(&mut closure, None, None, std::ptr::null_mut());
    let mut opts: z_get_options_t = std::mem::zeroed();
    z_get_options_default(&mut opts);
    change(&mut opts);
    z_get(
        session,
        z_view_keyexpr_loan(&key()),
        c"".as_ptr(),
        (&mut closure as *mut z_owned_closure_reply_t).cast::<z_moved_closure_reply_t>(),
        &mut opts,
    )
}

/// What `z_declare_publisher` answers, and whether it declared a publisher.
unsafe fn publisher(
    session: *const z_loaned_session_t,
    change: &dyn Fn(&mut z_publisher_options_t),
) -> (i8, bool) {
    let mut opts: z_publisher_options_t = std::mem::zeroed();
    z_publisher_options_default(&mut opts);
    change(&mut opts);
    let mut out: z_owned_publisher_t = std::mem::zeroed();
    let rc = z_declare_publisher(session, &mut out, z_view_keyexpr_loan(&key()), &mut opts);
    let declared = z_internal_publisher_check(&out);
    z_publisher_drop((&mut out as *mut z_owned_publisher_t).cast::<z_moved_publisher_t>());
    (rc, declared)
}

unsafe fn querier(
    session: *const z_loaned_session_t,
    change: &dyn Fn(&mut z_querier_options_t),
) -> (i8, bool) {
    let mut opts: z_querier_options_t = std::mem::zeroed();
    z_querier_options_default(&mut opts);
    change(&mut opts);
    let mut out: z_owned_querier_t = std::mem::zeroed();
    let rc = z_declare_querier(session, &mut out, z_view_keyexpr_loan(&key()), &mut opts);
    let declared = z_internal_querier_check(&out);
    z_querier_drop((&mut out as *mut z_owned_querier_t).cast::<z_moved_querier_t>());
    (rc, declared)
}

unsafe fn subscriber(session: *const z_loaned_session_t, origin: Option<i32>) -> (i8, bool) {
    let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
    z_closure_sample(&mut closure, None, None, std::ptr::null_mut());
    let mut opts: z_subscriber_options_t = std::mem::zeroed();
    z_subscriber_options_default(&mut opts);
    if let Some(origin) = origin {
        opts.allowed_origin = origin;
    }
    let mut out: z_owned_subscriber_t = std::mem::zeroed();
    let rc = z_declare_subscriber(
        session,
        &mut out,
        z_view_keyexpr_loan(&key()),
        (&mut closure as *mut z_owned_closure_sample_t).cast::<z_moved_closure_sample_t>(),
        &mut opts,
    );
    let declared = z_internal_subscriber_check(&out);
    z_subscriber_drop((&mut out as *mut z_owned_subscriber_t).cast::<z_moved_subscriber_t>());
    (rc, declared)
}

unsafe fn queryable(session: *const z_loaned_session_t, origin: Option<i32>) -> (i8, bool) {
    let mut closure: z_owned_closure_query_t = std::mem::zeroed();
    z_closure_query(&mut closure, None, None, std::ptr::null_mut());
    let mut opts: z_queryable_options_t = std::mem::zeroed();
    z_queryable_options_default(&mut opts);
    if let Some(origin) = origin {
        opts.allowed_origin = origin;
    }
    let mut out: z_owned_queryable_t = std::mem::zeroed();
    let rc = z_declare_queryable(
        session,
        &mut out,
        z_view_keyexpr_loan(&key()),
        (&mut closure as *mut z_owned_closure_query_t).cast::<z_moved_closure_query_t>(),
        &mut opts,
    );
    let declared = z_internal_queryable_check(&out);
    z_queryable_drop((&mut out as *mut z_owned_queryable_t).cast::<z_moved_queryable_t>());
    (rc, declared)
}

/// Every put and delete stating a priority, a congestion control or a destination its enum does
/// not name answers `Z_EINVAL`, and the put's payload is consumed all the same; the defaults are
/// written. Turned red by a door that reads an unnamed value as some named one.
#[test]
fn a_write_stating_an_option_outside_its_enum_is_refused() {
    unsafe {
        let session = open();
        let s = z_session_loan(&*session);
        assert_eq!(put(s, &|_| ()), (Z_OK, true), "CONTROL: z_put");
        assert_eq!(delete(s, &|_| ()), Z_OK, "CONTROL: z_delete");
        for v in PRIORITY {
            assert_eq!(
                put(s, &|o| o.priority = v),
                (Z_EINVAL, true),
                "z_put priority {v}"
            );
            assert_eq!(
                delete(s, &|o| o.priority = v),
                Z_EINVAL,
                "z_delete priority {v}"
            );
        }
        for v in CONGESTION {
            let field = |o: &mut z_put_options_t| o.congestion_control = v;
            assert_eq!(put(s, &field), (Z_EINVAL, true), "z_put congestion {v}");
            let field = |o: &mut z_delete_options_t| o.congestion_control = v;
            assert_eq!(delete(s, &field), Z_EINVAL, "z_delete congestion {v}");
        }
        for v in LOCALITY {
            let field = |o: &mut z_put_options_t| o.allowed_destination = v;
            assert_eq!(put(s, &field), (Z_EINVAL, true), "z_put destination {v}");
            let field = |o: &mut z_delete_options_t| o.allowed_destination = v;
            assert_eq!(delete(s, &field), Z_EINVAL, "z_delete destination {v}");
        }
        #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
        assert_eq!(
            put(s, &|o| o.reliability = 2),
            (Z_EINVAL, true),
            "z_put reliability"
        );
    }
}

/// A get, and a publisher, a querier, a subscriber or a queryable declared, whose options state a
/// value an enum field does not name is refused, `Z_EINVAL`, and declares nothing; the defaults
/// are taken. Turned red by a door that reads an unnamed value as some named one.
#[test]
fn a_query_or_a_declaration_stating_an_option_outside_its_enum_is_refused() {
    unsafe {
        let session = open();
        let s = z_session_loan(&*session);
        assert_eq!(get(s, &|_| ()), Z_OK, "CONTROL: z_get");
        assert_eq!(
            publisher(s, &|_| ()),
            (Z_OK, true),
            "CONTROL: z_declare_publisher"
        );
        assert_eq!(
            querier(s, &|_| ()),
            (Z_OK, true),
            "CONTROL: z_declare_querier"
        );
        assert_eq!(
            subscriber(s, None),
            (Z_OK, true),
            "CONTROL: z_declare_subscriber"
        );
        assert_eq!(
            queryable(s, None),
            (Z_OK, true),
            "CONTROL: z_declare_queryable"
        );

        assert_eq!(get(s, &|o| o.target = 3), Z_EINVAL, "z_get target");
        assert_eq!(
            get(s, &|o| o.consolidation.mode = 3),
            Z_EINVAL,
            "z_get consolidation"
        );
        for v in PRIORITY {
            assert_eq!(get(s, &|o| o.priority = v), Z_EINVAL, "z_get priority {v}");
            let field = |o: &mut z_publisher_options_t| o.priority = v;
            assert_eq!(
                publisher(s, &field),
                (Z_EINVAL, false),
                "publisher priority {v}"
            );
            let field = |o: &mut z_querier_options_t| o.priority = v;
            assert_eq!(
                querier(s, &field),
                (Z_EINVAL, false),
                "querier priority {v}"
            );
        }
        for v in CONGESTION {
            let field = |o: &mut z_get_options_t| o.congestion_control = v;
            assert_eq!(get(s, &field), Z_EINVAL, "z_get congestion {v}");
            let field = |o: &mut z_publisher_options_t| o.congestion_control = v;
            assert_eq!(
                publisher(s, &field),
                (Z_EINVAL, false),
                "publisher congestion {v}"
            );
            let field = |o: &mut z_querier_options_t| o.congestion_control = v;
            assert_eq!(
                querier(s, &field),
                (Z_EINVAL, false),
                "querier congestion {v}"
            );
        }
        for v in LOCALITY {
            let field = |o: &mut z_get_options_t| o.allowed_destination = v;
            assert_eq!(get(s, &field), Z_EINVAL, "z_get destination {v}");
            let field = |o: &mut z_publisher_options_t| o.allowed_destination = v;
            assert_eq!(
                publisher(s, &field),
                (Z_EINVAL, false),
                "publisher destination {v}"
            );
            let field = |o: &mut z_querier_options_t| o.allowed_destination = v;
            assert_eq!(
                querier(s, &field),
                (Z_EINVAL, false),
                "querier destination {v}"
            );
            assert_eq!(
                subscriber(s, Some(v)),
                (Z_EINVAL, false),
                "subscriber origin {v}"
            );
            assert_eq!(
                queryable(s, Some(v)),
                (Z_EINVAL, false),
                "queryable origin {v}"
            );
        }
        #[cfg(not(feature = "zenoh-c-no-unstable-api"))]
        {
            let field = |o: &mut z_publisher_options_t| o.reliability = 2;
            assert_eq!(
                publisher(s, &field),
                (Z_EINVAL, false),
                "publisher reliability"
            );
        }
    }
}
