// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! §5.27 `api-compat-pico` — the encoding a C program sets on
//! `z_query_reply_err_options_t` goes out with the error and surfaces on a real
//! peer's error reply, measured between two sessions.
//!
//! ## What this exists to catch
//!
//! `z_query_reply_err` took its options as an unread pointer, so a program that
//! answered a query with an error and named its encoding sent the error with none
//! (and never released the moved encoding, which pico drops:
//! `vendor/zenoh-pico/src/api/api.c` @ `z_encoding_drop(opts.encoding);`). The
//! sibling `z_query_reply` reads the same field on its Put arm, so the two
//! reply forms disagreed about one option depending on which entry point the
//! program used.
//!
//! ## The arms
//!
//! ARM 1 sets an encoding and asserts the getter reads exactly it, with the
//! moved encoding consumed. ARM 2 is the negative arm: the same queryable, an
//! error with NULL options, which arrives and carries no encoding; without it a
//! build that stamped an encoding on every error would pass ARM 1 for a reason
//! that has nothing to do with the option. ARM 3 sets a DIFFERENT encoding, so
//! the value read is the one set and not a constant.
//!
//! The sessions are sessions of the simulated world (`crate::world`) over streams of the
//! program's transport (`crate::streams`): every wait is a count of turns, so the outcome is the
//! same on every host.

// The sessions are driven by the program on its own time over the program's transport.
#![cfg(feature = "link-tcp")]
#![cfg(all(
    feature = "peer",
    feature = "query",
    feature = "queryable",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread"
))]

use std::ffi::c_void;
use std::sync::{Arc, Mutex};

use wz_capi_pico::{
    z_bytes_copy_from_str, z_bytes_len, z_bytes_move, z_closure_query, z_closure_reply,
    z_config_default, z_declare_queryable, z_encoding_equals, z_encoding_from_str, z_encoding_loan,
    z_encoding_move, z_encoding_text_plain, z_encoding_to_string, z_get, z_get_options_default,
    z_get_options_t, z_loaned_query_t, z_loaned_reply_t, z_owned_config_t, z_owned_encoding_t,
    z_owned_queryable_t, z_owned_session_t, z_query_reply_err, z_query_reply_err_options_default,
    z_query_reply_err_options_t, z_reply_err, z_reply_err_encoding, z_reply_err_payload,
    z_reply_is_ok, z_session_loan, z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t,
    Z_OK,
};

use crate::streams::Streams;
use crate::world::World;

/// What one error reply carried: its encoding rendered as the string a C
/// program reads with `z_encoding_to_string` (None for a NULL encoding, which
/// the accessor never answers), and the length of its payload.
type Seen = (Option<String>, usize);

struct ReplyCtx {
    seen: Arc<Mutex<Vec<Seen>>>,
}

/// Which error the queryable sends next: one arm per call.
struct QueryCtx {
    arm: Arc<Mutex<u8>>,
}

unsafe extern "C" fn on_reply(reply: *mut z_loaned_reply_t, ctx: *mut c_void) {
    let ctx = &*(ctx as *const ReplyCtx);
    if z_reply_is_ok(reply) {
        return;
    }
    let err = z_reply_err(reply);
    assert!(!err.is_null(), "an error reply has an error");
    let enc = z_reply_err_encoding(err);
    let encoding = if enc.is_null() {
        None
    } else {
        let mut rendered: wz_capi_pico::z_owned_string_t = std::mem::zeroed();
        assert_eq!(z_encoding_to_string(enc, &mut rendered), Z_OK);
        let loaned = wz_capi_pico::z_string_loan(&rendered);
        let text = std::str::from_utf8(std::slice::from_raw_parts(
            wz_capi_pico::z_string_data(loaned).cast::<u8>(),
            wz_capi_pico::z_string_len(loaned),
        ))
        .unwrap_or("")
        .to_owned();
        wz_capi_pico::z_string_drop(wz_capi_pico::z_string_move(&mut rendered));
        Some(text)
    };
    let payload_len = z_bytes_len(z_reply_err_payload(err));
    ctx.seen.lock().unwrap().push((encoding, payload_len));
}

unsafe extern "C" fn on_query(query: *const z_loaned_query_t, ctx: *mut c_void) {
    let ctx = &*(ctx as *const QueryCtx);
    let mut arm = ctx.arm.lock().unwrap();
    let which = *arm;
    *arm += 1;
    drop(arm);

    let mut payload = std::mem::zeroed();
    match which {
        // ARM 1 - an encoding set; the moved encoding must be consumed.
        0 => {
            assert_eq!(z_bytes_copy_from_str(&mut payload, c"boom".as_ptr()), Z_OK);
            let mut encoding: z_owned_encoding_t = std::mem::zeroed();
            assert_eq!(
                z_encoding_from_str(&mut encoding, c"text/plain".as_ptr()),
                Z_OK
            );
            let mut options: z_query_reply_err_options_t = std::mem::zeroed();
            z_query_reply_err_options_default(&mut options);
            options.encoding = z_encoding_move(&mut encoding).cast();
            assert_eq!(
                z_query_reply_err(query, z_bytes_move(&mut payload), &options),
                Z_OK
            );
            assert!(
                z_encoding_equals(z_encoding_loan(&encoding), z_encoding_text_plain()),
                "z_query_reply_err leaves the moved encoding its id, as zenoh-pico's does"
            );
        }
        // ARM 2 - the negative arm: NULL options.
        1 => {
            assert_eq!(
                z_bytes_copy_from_str(&mut payload, c"bust!!".as_ptr()),
                Z_OK
            );
            assert_eq!(
                z_query_reply_err(query, z_bytes_move(&mut payload), std::ptr::null()),
                Z_OK
            );
        }
        // ARM 3 - a different encoding, with a schema.
        _ => {
            assert_eq!(z_bytes_copy_from_str(&mut payload, c"kaput".as_ptr()), Z_OK);
            let mut encoding: z_owned_encoding_t = std::mem::zeroed();
            assert_eq!(
                z_encoding_from_str(&mut encoding, c"application/json;v1".as_ptr()),
                Z_OK
            );
            let mut options: z_query_reply_err_options_t = std::mem::zeroed();
            z_query_reply_err_options_default(&mut options);
            options.encoding = z_encoding_move(&mut encoding).cast();
            assert_eq!(
                z_query_reply_err(query, z_bytes_move(&mut payload), &options),
                Z_OK
            );
        }
    }
}

/// A config at its defaults.
unsafe fn config() -> z_owned_config_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    cfg
}

/// Issue one get, its replies recorded in `seen`.
unsafe fn get_once(session: &z_owned_session_t, seen: &Arc<Mutex<Vec<Seen>>>) {
    let ctx = Box::into_raw(Box::new(ReplyCtx { seen: seen.clone() })).cast::<c_void>();
    let mut closure = std::mem::zeroed();
    assert_eq!(
        z_closure_reply(&mut closure, Some(on_reply), None, ctx),
        Z_OK
    );
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut ke, c"demo/err".as_ptr()), Z_OK);
    let mut options: z_get_options_t = std::mem::zeroed();
    z_get_options_default(&mut options);
    assert_eq!(
        z_get(
            z_session_loan(session),
            z_view_keyexpr_loan(&ke),
            std::ptr::null(),
            wz_capi_pico::z_closure_reply_move(&mut closure),
            &mut options,
        ),
        Z_OK
    );
}

#[test]
fn the_encoding_of_an_error_reply_crosses_the_wire_and_null_options_leave_it_absent() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();

    unsafe {
        let responder = streams.open_listening(&world, &mut config());

        let arm = Arc::new(Mutex::new(0u8));
        let qctx = Box::into_raw(Box::new(QueryCtx { arm: arm.clone() })).cast::<c_void>();
        let mut queryable: z_owned_queryable_t = std::mem::zeroed();
        let mut qclosure = std::mem::zeroed();
        assert_eq!(
            z_closure_query(&mut qclosure, Some(on_query), None, qctx),
            Z_OK
        );
        let mut qke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(
            z_view_keyexpr_from_str(&mut qke, c"demo/err".as_ptr()),
            Z_OK
        );
        assert_eq!(
            z_declare_queryable(
                z_session_loan(&*responder),
                &mut queryable,
                z_view_keyexpr_loan(&qke),
                wz_capi_pico::z_closure_query_move(&mut qclosure),
                std::ptr::null(),
            ),
            Z_OK
        );

        let getter = streams.open_dialling(&world, &mut config());
        // A get from a session with no link up is refused.
        world.until("the getter's link to come up", || {
            world.faces_up(&getter) > 0
        });

        let seen: Arc<Mutex<Vec<Seen>>> = Arc::new(Mutex::new(Vec::new()));

        // The first get may leave before the queryable's declaration has reached the getter,
        // so ask again every 100 ms of the program's time until SOMETHING comes back.
        world.every_until(
            "CALIBRATION: an error reply crosses the wire, or nothing below measures the \
             encoding option",
            100,
            || {
                *arm.lock().unwrap() = 0;
                seen.lock().unwrap().clear();
                get_once(&getter, &seen);
            },
            || !seen.lock().unwrap().is_empty(),
        );
        get_once(&getter, &seen);
        world.until("the second error reply", || seen.lock().unwrap().len() >= 2);
        get_once(&getter, &seen);
        world.until("the third error reply", || seen.lock().unwrap().len() >= 3);

        let got = seen.lock().unwrap().clone();
        assert_eq!(
            got.len(),
            3,
            "one reply per arm reached the getter; got {got:?}"
        );
        assert_eq!(
            got[0],
            (Some(String::from("text/plain")), "boom".len()),
            "an error replied with an encoding carries it"
        );
        assert_eq!(
            got[1],
            (Some(String::from("zenoh/bytes")), "bust!!".len()),
            "an error replied with NULL options carries none, read as the default: ARM 1 \
             measured the option and not something the runtime stamps on every error"
        );
        assert_eq!(
            got[2],
            (Some(String::from("application/json;v1")), "kaput".len()),
            "the encoding read is the one set, schema and all, and not a constant"
        );

        wz_capi_pico::z_undeclare_queryable(wz_capi_pico::z_queryable_move(&mut queryable));
        world.close(getter);
        world.close(responder);
    }
}
