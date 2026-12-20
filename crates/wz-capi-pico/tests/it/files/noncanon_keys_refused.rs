// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A key not in canon form is refused with `Z_EINVAL` where it is made, by the checked view
//! constructor, and every door that declares or sends a key takes the text of an unchecked view as
//! it is given, through the exported `z_*` symbols: its form is its maker's to answer for, as
//! upstream zenoh's `keyexpr::from_str_unchecked` leaves it. A session whose `outbound-key-canon`
//! policy is on, in a build with the gate, refuses it at the door too. The CONTROL of each door is
//! the same key in canon form, made the same way, so a refusal is the text's and not the view's.
//!
//! Each session listens in the simulated world (`crate::world`) over streams of the program's
//! transport (`crate::streams`): the doors' judgement of the key is the subject, and no socket
//! of the host is opened.
//!
//! ```text
//! cargo test -p wz-capi-pico \
//!     --features app-transport,time-base,session-step,config-drive,object-pool \
//!     --test wz_capi_pico_it files::noncanon_keys_refused::
//! ```
#![cfg(all(
    feature = "peer",
    feature = "app-transport",
    feature = "link-tcp",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive"
))]

use std::ffi::{c_void, CStr};

use wz_capi_pico::abi::z_owned_keyexpr_t;
use wz_capi_pico::result::Z_EINVAL;
use wz_capi_pico::{
    z_bytes_copy_from_str, z_bytes_move, z_closure_sample, z_closure_sample_move, z_config_default,
    z_config_loan_mut, z_config_move, z_declare_keyexpr, z_declare_publisher, z_declare_subscriber,
    z_delete, z_internal_keyexpr_check, z_keyexpr_drop, z_keyexpr_move, z_loaned_sample_t,
    z_owned_bytes_t, z_owned_closure_sample_t, z_owned_config_t, z_owned_publisher_t,
    z_owned_session_t, z_owned_subscriber_t, z_publisher_drop, z_publisher_move, z_put,
    z_session_loan, z_subscriber_move, z_undeclare_subscriber, z_view_keyexpr_from_str,
    z_view_keyexpr_from_str_unchecked, z_view_keyexpr_loan, z_view_keyexpr_t, zp_config_insert,
    ZResult, Z_CONFIG_MODE_KEY, Z_OK,
};

use crate::streams::Streams;
use crate::world::{Node, World};

/// Keys not in canon form, each for a cause of its own: an empty chunk and a trailing `/`, which
/// have no canon form, and a lone `$*` chunk and a `*` after `**`, which canonizing rewrites (to
/// `canon/door/*` and `canon/door/*/**`).
const NOT_CANON: [&CStr; 4] = [
    c"canon/door//a",
    c"canon/door/$*",
    c"canon/door/**/*",
    c"canon/door/a/",
];

/// The control: a key in canon form.
const CANON: &CStr = c"canon/door/a";

/// A peer of `world` that listens on `streams` and is dialled by nobody, under
/// `outbound-key-canon = canon`: `None` when the build's domain of the policy does not hold the
/// value. A build without the doors that state a policy opens its sessions under the build's
/// default alone.
unsafe fn open_listening(
    world: &World,
    streams: &std::sync::Arc<Streams>,
    canon: bool,
) -> Option<Node> {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    assert_eq!(
        zp_config_insert(
            z_config_loan_mut(&mut cfg),
            Z_CONFIG_MODE_KEY,
            c"peer".as_ptr()
        ),
        Z_OK
    );
    streams.carry(&mut cfg);
    // A build that does not carry the gate has no such policy to state, and `off` alone.
    #[cfg(all(feature = "config-policy", feature = "outbound-key-canon"))]
    let stated = wz_capi_pico::config_policy::zext_config_set_policy(
        z_config_loan_mut(&mut cfg),
        c"outbound-key-canon".as_ptr(),
        if canon { c"on" } else { c"off" }.as_ptr(),
    ) == Z_OK;
    #[cfg(not(all(feature = "config-policy", feature = "outbound-key-canon")))]
    let stated = canon == wz_session_core::policy::SessionPolicy::defaults().outbound_key_canon();
    if !stated {
        wz_capi_pico::z_config_drop(z_config_move(&mut cfg));
        return None;
    }
    Some(streams.open_listening(world, &mut cfg))
}

/// A view over `text` made without the check, as a program that asserts its key is canon makes
/// one.
unsafe fn unchecked(text: &CStr) -> z_view_keyexpr_t {
    let mut view: z_view_keyexpr_t = std::mem::zeroed();
    z_view_keyexpr_from_str_unchecked(&mut view, text.as_ptr());
    view
}

/// On a session under each value of `outbound-key-canon` the build's domain holds: each key of
/// [`NOT_CANON`], which the checked view refuses, is refused by `door` with `Z_EINVAL` where the
/// session holds its keys to the gate (the policy on, in a build with the gate) and taken as given
/// where it does not; the CONTROL, [`CANON`] made the same way, is taken by both.
/// `door` answers its code and lets go of whatever it made.
unsafe fn judged_where_it_is_made(
    name: &str,
    door: impl Fn(&z_owned_session_t, &z_view_keyexpr_t) -> ZResult,
) {
    let mut opened = 0;
    for canon in [false, true] {
        let world = World::new();
        let streams = Streams::new();
        let Some(session) = open_listening(&world, &streams, canon) else {
            continue;
        };
        opened += 1;
        let gated = canon && cfg!(feature = "outbound-key-canon");
        for text in NOT_CANON {
            let refused = if gated { Z_EINVAL } else { Z_OK };
            let mut checked: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(
                z_view_keyexpr_from_str(&mut checked, text.as_ptr()),
                Z_EINVAL,
                "{text:?}: the checked view refuses it"
            );
            assert_eq!(
                door(&session, &unchecked(text)),
                refused,
                "{name}: {text:?}, outbound-key-canon {canon}"
            );
        }
        assert_eq!(
            door(&session, &unchecked(CANON)),
            Z_OK,
            "{name}: CONTROL {CANON:?}, outbound-key-canon {canon}"
        );
        world.close(session);
    }
    assert!(opened >= 1, "the build's default opens");
}

unsafe extern "C" fn on_sample(_sample: *const z_loaned_sample_t, _context: *mut c_void) {}

/// A closure that does nothing with what it is handed.
unsafe fn sample_closure() -> z_owned_closure_sample_t {
    let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
    assert_eq!(
        z_closure_sample(&mut closure, Some(on_sample), None, std::ptr::null_mut()),
        Z_OK
    );
    closure
}

/// A keyexpr declaration takes an unchecked view's text as given; under the gate it refuses one not
/// in canon form and leaves its destination null. Turned red by `z_declare_keyexpr` judging the
/// text where no gate does, or reading the key without the gate where one does.
#[test]
fn a_keyexpr_declaration_takes_an_unchecked_key_as_given() {
    let _program = crate::programs::admit();
    // SAFETY: every handle is made here and let go of once.
    unsafe {
        judged_where_it_is_made("z_declare_keyexpr", |session, key| {
            let mut declared: z_owned_keyexpr_t = std::mem::zeroed();
            let code = z_declare_keyexpr(
                z_session_loan(session),
                &mut declared,
                z_view_keyexpr_loan(key),
            );
            if code == Z_OK {
                z_keyexpr_drop(z_keyexpr_move(&mut declared));
            } else {
                assert!(!z_internal_keyexpr_check(&declared), "left null");
            }
            code
        });
    }
}

/// A put and a delete take an unchecked view's text as given, one with no canon form included.
/// Turned red by the publish body measuring or rewriting the text it sends.
#[test]
fn a_put_and_a_delete_take_an_unchecked_key_as_given() {
    let _program = crate::programs::admit();
    // SAFETY: every handle is made here and let go of once.
    unsafe {
        judged_where_it_is_made("z_put", |session, key| {
            let mut payload: z_owned_bytes_t = std::mem::zeroed();
            assert_eq!(z_bytes_copy_from_str(&mut payload, c"x".as_ptr()), Z_OK);
            z_put(
                z_session_loan(session),
                z_view_keyexpr_loan(key),
                z_bytes_move(&mut payload),
                std::ptr::null(),
            )
        });
        judged_where_it_is_made("z_delete", |session, key| {
            z_delete(
                z_session_loan(session),
                z_view_keyexpr_loan(key),
                std::ptr::null(),
            )
        });
    }
}

/// A publisher and a subscriber are declared on an unchecked view's text as given. Turned red by
/// `z_declare_publisher` judging or rewriting the text.
#[test]
fn a_publisher_and_a_subscriber_take_an_unchecked_key_as_given() {
    let _program = crate::programs::admit();
    // SAFETY: every handle is made here and let go of once.
    unsafe {
        judged_where_it_is_made("z_declare_publisher", |session, key| {
            let mut publisher: z_owned_publisher_t = std::mem::zeroed();
            let code = z_declare_publisher(
                z_session_loan(session),
                &mut publisher,
                z_view_keyexpr_loan(key),
                std::ptr::null(),
            );
            if code == Z_OK {
                z_publisher_drop(z_publisher_move(&mut publisher));
            }
            code
        });
        judged_where_it_is_made("z_declare_subscriber", |session, key| {
            let mut closure = sample_closure();
            let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
            let code = z_declare_subscriber(
                z_session_loan(session),
                &mut subscriber,
                z_view_keyexpr_loan(key),
                z_closure_sample_move(&mut closure),
                std::ptr::null(),
            );
            if code == Z_OK {
                assert_eq!(
                    z_undeclare_subscriber(z_subscriber_move(&mut subscriber)),
                    Z_OK
                );
            }
            code
        });
    }
}

/// A queryable is declared on an unchecked view's text as given.
#[cfg(feature = "queryable")]
#[test]
fn a_queryable_takes_an_unchecked_key_as_given() {
    let _program = crate::programs::admit();
    use wz_capi_pico::{
        z_closure_query, z_closure_query_move, z_declare_queryable, z_loaned_query_t,
        z_owned_closure_query_t, z_owned_queryable_t, z_queryable_move, z_undeclare_queryable,
    };

    unsafe extern "C" fn on_query(_query: *const z_loaned_query_t, _context: *mut c_void) {}

    // SAFETY: every handle is made here and let go of once.
    unsafe {
        judged_where_it_is_made("z_declare_queryable", |session, key| {
            let mut closure: z_owned_closure_query_t = std::mem::zeroed();
            assert_eq!(
                z_closure_query(&mut closure, Some(on_query), None, std::ptr::null_mut()),
                Z_OK
            );
            let mut queryable: z_owned_queryable_t = std::mem::zeroed();
            let code = z_declare_queryable(
                z_session_loan(session),
                &mut queryable,
                z_view_keyexpr_loan(key),
                z_closure_query_move(&mut closure),
                std::ptr::null(),
            );
            if code == Z_OK {
                assert_eq!(
                    z_undeclare_queryable(z_queryable_move(&mut queryable)),
                    Z_OK
                );
            }
            code
        });
    }
}

/// A get and a querier ask under an unchecked view's text as given.
#[cfg(feature = "query")]
#[test]
fn a_get_and_a_querier_take_an_unchecked_key_as_given() {
    let _program = crate::programs::admit();
    use wz_capi_pico::{
        z_closure_reply, z_closure_reply_move, z_declare_querier, z_get, z_loaned_reply_t,
        z_owned_closure_reply_t, z_owned_querier_t, z_querier_move, z_undeclare_querier,
    };

    unsafe extern "C" fn on_reply(_reply: *mut z_loaned_reply_t, _context: *mut c_void) {}

    // SAFETY: every handle is made here and let go of once.
    unsafe {
        judged_where_it_is_made("z_get", |session, key| {
            let mut closure: z_owned_closure_reply_t = std::mem::zeroed();
            assert_eq!(
                z_closure_reply(&mut closure, Some(on_reply), None, std::ptr::null_mut()),
                Z_OK
            );
            z_get(
                z_session_loan(session),
                z_view_keyexpr_loan(key),
                std::ptr::null(),
                z_closure_reply_move(&mut closure),
                std::ptr::null_mut(),
            )
        });
        judged_where_it_is_made("z_declare_querier", |session, key| {
            let mut querier: z_owned_querier_t = std::mem::zeroed();
            let code = z_declare_querier(
                z_session_loan(session),
                &mut querier,
                z_view_keyexpr_loan(key),
                std::ptr::null_mut(),
            );
            if code == Z_OK {
                assert_eq!(z_undeclare_querier(z_querier_move(&mut querier)), Z_OK);
            }
            code
        });
    }
}

/// A liveliness token and a liveliness subscriber are declared on an unchecked view's text as
/// given. Turned red by either door judging the text where no gate does.
#[cfg(feature = "liveliness")]
#[test]
fn a_liveliness_token_and_subscriber_take_an_unchecked_key_as_given() {
    let _program = crate::programs::admit();
    use wz_capi_pico::liveliness::{
        z_liveliness_declare_subscriber, z_liveliness_declare_token, z_liveliness_token_drop,
        z_liveliness_token_move, z_owned_liveliness_token_t,
    };

    // SAFETY: every handle is made here and let go of once.
    unsafe {
        judged_where_it_is_made("z_liveliness_declare_token", |session, key| {
            let mut token: z_owned_liveliness_token_t = std::mem::zeroed();
            let code = z_liveliness_declare_token(
                z_session_loan(session),
                &mut token,
                z_view_keyexpr_loan(key),
                std::ptr::null(),
            );
            if code == Z_OK {
                z_liveliness_token_drop(z_liveliness_token_move(&mut token));
            }
            code
        });
        judged_where_it_is_made("z_liveliness_declare_subscriber", |session, key| {
            let mut closure = sample_closure();
            let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
            let code = z_liveliness_declare_subscriber(
                z_session_loan(session),
                &mut subscriber,
                z_view_keyexpr_loan(key),
                z_closure_sample_move(&mut closure),
                std::ptr::null_mut(),
            );
            if code == Z_OK {
                assert_eq!(
                    z_undeclare_subscriber(z_subscriber_move(&mut subscriber)),
                    Z_OK
                );
            }
            code
        });
    }
}
