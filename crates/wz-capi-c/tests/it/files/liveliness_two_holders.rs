// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! A liveliness subscriber of a peer two peers dial, each holding a token on the same key, is told
//! of the key: one `Put` when the first token arrives, nothing while either token is held, and the
//! key's `Delete` when the last of them is retracted. That is the zenoh-c preset's contract, the
//! one upstream's router gives the session's own face: a key it has told that face of is not told
//! again (`zenoh/src/net/routing/hat/peer/token.rs` @ `fn maybe_propagate_token(`), and its
//! retraction is told only when no face holds a token on it any longer
//! (`zenoh/src/net/routing/dispatcher/token.rs` @ `pub(crate) fn undeclare_token(`). Two
//! sessions opened alike number their first token alike, so the two tokens reach the listener
//! under one id, each over its own face; the control gives the second session's token another id.

#![cfg(all(feature = "peer", feature = "liveliness"))]

use crate::opened::Opened;
use std::ffi::{c_void, CString};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use wz_capi_c::abi::{
    z_loaned_sample_t, z_moved_closure_sample_t, z_moved_config_t, z_moved_liveliness_token_t,
    z_moved_subscriber_t, z_owned_closure_sample_t, z_owned_config_t, z_owned_liveliness_token_t,
    z_owned_session_t, z_owned_subscriber_t, z_sample_kind_t, z_view_keyexpr_t, z_view_string_t,
    Z_SAMPLE_KIND_DELETE, Z_SAMPLE_KIND_PUT,
};
use wz_capi_c::config::{z_config_default, z_config_loan_mut, zc_config_insert_json5};
use wz_capi_c::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
use wz_capi_c::liveliness::{
    z_liveliness_declare_subscriber, z_liveliness_declare_token,
    z_liveliness_subscriber_options_default, z_liveliness_subscriber_options_t,
    z_liveliness_undeclare_token,
};
use wz_capi_c::result::Z_OK;
use wz_capi_c::sample::{z_keyexpr_as_view_string, z_sample_keyexpr, z_sample_kind};
use wz_capi_c::session::{z_close, z_open, z_session_loan, z_session_loan_mut};
use wz_capi_c::string::{z_string_data, z_string_len, z_view_string_loan};
use wz_capi_c::sub::{z_closure_sample, z_undeclare_subscriber};
use wz_host_test_support::free_port;

const KEY: &str = "wz/live/two/holders";
const ELSEWHERE: &str = "wz/other/two/holders";
const PUT: z_sample_kind_t = Z_SAMPLE_KIND_PUT;
const DELETE: z_sample_kind_t = Z_SAMPLE_KIND_DELETE;

type Heard = Arc<Mutex<Vec<(z_sample_kind_t, String)>>>;

/// The C liveliness callback: record `(kind, keyexpr)` of every sample.
///
/// # Safety
/// `sample` is a live borrowed sample for the call and `ctx` the `Heard` the test leaked into
/// the closure.
unsafe extern "C" fn on_liveliness(sample: *const z_loaned_sample_t, ctx: *mut c_void) {
    let heard = &*(ctx as *const Heard);
    let kind = z_sample_kind(sample);
    let mut text = String::new();
    let mut view: z_view_string_t = std::mem::zeroed();
    if z_keyexpr_as_view_string(z_sample_keyexpr(sample), &mut view) == Z_OK {
        let loaned = z_view_string_loan(&view);
        let data = z_string_data(loaned);
        if !data.is_null() {
            text = String::from_utf8_lossy(std::slice::from_raw_parts(
                data as *const u8,
                z_string_len(loaned),
            ))
            .into_owned();
        }
    }
    heard.lock().unwrap().push((kind, text));
}

/// A peer that looks for nobody, with `endpoints` set at `key` (`listen/endpoints` or
/// `connect/endpoints`), opened.
///
/// # Safety
/// A fresh config and session.
unsafe fn open(key: &str, port: u16) -> Opened {
    let entries = [
        ("scouting/multicast/enabled", "false".to_owned()),
        ("mode", "\"peer\"".to_owned()),
        (key, format!("[\"tcp/127.0.0.1:{port}\"]")),
    ];
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    for (key, value) in entries {
        let (key, value) = (CString::new(key).unwrap(), CString::new(value).unwrap());
        assert_eq!(
            zc_config_insert_json5(z_config_loan_mut(&mut cfg), key.as_ptr(), value.as_ptr()),
            Z_OK
        );
    }
    let mut session: z_owned_session_t = std::mem::zeroed();
    assert_eq!(
        z_open(
            &mut session,
            (&mut cfg as *mut z_owned_config_t).cast::<z_moved_config_t>(),
            std::ptr::null(),
        ),
        Z_OK,
        "a peer opens with {key} on port {port}"
    );
    Opened::new(session)
}

/// A token of `session` on `key`.
///
/// # Safety
/// `session` is open; the token is undeclared by the caller.
unsafe fn token(session: &z_owned_session_t, key: &str) -> z_owned_liveliness_token_t {
    let key = CString::new(key).unwrap();
    let mut view: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
    let mut token: z_owned_liveliness_token_t = std::mem::zeroed();
    assert_eq!(
        z_liveliness_declare_token(
            z_session_loan(session),
            &mut token,
            z_view_keyexpr_loan(&view),
            std::ptr::null(),
        ),
        Z_OK
    );
    token
}

/// # Safety
/// `token` was declared and is let go of once.
unsafe fn retract(token: &mut z_owned_liveliness_token_t) {
    assert_eq!(
        z_liveliness_undeclare_token(
            (token as *mut z_owned_liveliness_token_t).cast::<z_moved_liveliness_token_t>()
        ),
        Z_OK
    );
}

/// The kinds of the samples on the key `heard` holds.
fn on_key(heard: &Heard) -> Vec<z_sample_kind_t> {
    heard
        .lock()
        .unwrap()
        .iter()
        .filter(|(_, key)| key == KEY)
        .map(|(kind, _)| *kind)
        .collect()
}

/// Wait up to ten seconds for `heard` to hold a sample of `kind` on the key.
fn hears(heard: &Heard, kind: z_sample_kind_t) -> bool {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if on_key(heard).contains(&kind) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

/// What `heard` holds on the key after a second of quiet.
fn settled(heard: &Heard) -> Vec<z_sample_kind_t> {
    std::thread::sleep(Duration::from_secs(1));
    on_key(heard)
}

/// Two peers dial a peer whose liveliness subscriber hears `KEY`; the second declares a token on
/// another key first when `two_ids`. Each holds a token on the key, the first retracts its own,
/// then the second its own: what the subscriber heard on the key once both held their tokens,
/// after the first retraction, and after the second.
fn two_holders(two_ids: bool) -> [Vec<z_sample_kind_t>; 3] {
    let port = free_port();
    let heard: Heard = Arc::new(Mutex::new(Vec::new()));
    let ctx = Box::into_raw(Box::new(heard.clone()));
    // SAFETY: every handle is made here and let go of once, below; `ctx` outlives the
    // subscriber, which is undeclared before it is freed.
    unsafe {
        let mut listener = open("listen/endpoints", port);
        let pattern = CString::new(KEY).unwrap();
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, pattern.as_ptr()), Z_OK);
        let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
        z_closure_sample(&mut closure, Some(on_liveliness), None, ctx.cast());
        let mut options: z_liveliness_subscriber_options_t = std::mem::zeroed();
        z_liveliness_subscriber_options_default(&mut options);
        let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
        assert_eq!(
            z_liveliness_declare_subscriber(
                z_session_loan(&listener),
                &mut subscriber,
                z_view_keyexpr_loan(&view),
                (&mut closure as *mut z_owned_closure_sample_t).cast::<z_moved_closure_sample_t>(),
                &mut options,
            ),
            Z_OK
        );

        let mut first = open("connect/endpoints", port);
        let mut first_token = token(&first, KEY);
        assert!(
            hears(&heard, PUT),
            "the first token never reached the subscriber: {:?}",
            heard.lock().unwrap()
        );
        let mut second = open("connect/endpoints", port);
        let mut elsewhere = two_ids.then(|| token(&second, ELSEWHERE));
        let mut second_token = token(&second, KEY);
        let both_held = settled(&heard);

        retract(&mut first_token);
        let after_first = settled(&heard);
        retract(&mut second_token);
        let _ = hears(&heard, DELETE);
        let after_second = settled(&heard);

        if let Some(elsewhere) = elsewhere.as_mut() {
            retract(elsewhere);
        }
        assert_eq!(
            z_undeclare_subscriber(
                (&mut subscriber as *mut z_owned_subscriber_t).cast::<z_moved_subscriber_t>()
            ),
            Z_OK
        );
        for session in [&mut second, &mut first, &mut listener] {
            let _ = z_close(z_session_loan_mut(&mut **session), std::ptr::null_mut());
        }
        drop((second, first, listener));
        drop(Box::from_raw(ctx));
        [both_held, after_first, after_second]
    }
}

/// The key is told once while either token holds it, and goes with the last of them. Turned red
/// by a subscriber told of each token, which hears a second `Put` and a `Delete` at the first
/// retraction.
#[test]
fn a_key_two_peers_hold_under_one_id_goes_with_the_last_of_them() {
    let [both_held, after_first, after_second] = two_holders(false);
    assert_eq!(both_held, [PUT], "once both hold the key");
    assert_eq!(after_first, [PUT], "after the first retraction");
    assert_eq!(after_second, [PUT, DELETE], "after the second");
}

/// The control of [`a_key_two_peers_hold_under_one_id_goes_with_the_last_of_them`]: the second
/// peer's token on the key takes another id, and the key is told as the scenario above tells it.
#[test]
fn a_key_two_peers_hold_under_two_ids_goes_with_the_last_of_them() {
    let [both_held, after_first, after_second] = two_holders(true);
    assert_eq!(both_held, [PUT], "once both hold the key");
    assert_eq!(after_first, [PUT], "after the first retraction");
    assert_eq!(after_second, [PUT, DELETE], "after the second");
}
