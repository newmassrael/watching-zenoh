// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! A C liveliness subscriber of a listener two sessions dial, each holding a token on the same key,
//! is told of each token: a `Put` when it arrives and its `Delete` when its holder retracts it,
//! the pico preset's contract of a token at a time. Two sessions opened alike number their first
//! token alike, so the two tokens reach the listener under one id, each over its own face; the
//! control gives the second session's token another id.
//!
//! Upstream's own pico keeps a session's remote tokens by their id alone
//! (`vendor/zenoh-pico/src/session/liveliness.c` @ `Duplicate token id`): the second token
//! under the same id is dropped as one already held, so the subscriber hears one `Put`, the
//! first retraction tells it the key went while the second session still holds its token, and
//! the second retraction finds no token
//! (`vendor/zenoh-pico/src/session/liveliness.c` @ `_z_liveliness_process_remote_token_undeclare(`).
//! A token id is numbered by the session that declares it, so ids that came over two faces are
//! two namespaces; wz keeps a remote token by its face and its id, and tells each token whole.

#![cfg(all(feature = "peer", feature = "liveliness", feature = "multi-thread"))]

use std::ffi::{c_void, CString};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use wz_capi_pico::liveliness::{
    z_liveliness_declare_subscriber, z_liveliness_declare_token,
    z_liveliness_subscriber_options_default, z_liveliness_subscriber_options_t,
    z_liveliness_token_move, z_liveliness_undeclare_token, z_owned_liveliness_token_t,
};
use wz_capi_pico::{
    z_close, z_closure_sample, z_closure_sample_move, z_config_default, z_config_loan_mut,
    z_config_move, z_keyexpr_as_view_string, z_loaned_sample_t, z_open, z_owned_closure_sample_t,
    z_owned_config_t, z_owned_session_t, z_owned_subscriber_t, z_sample_keyexpr, z_sample_kind,
    z_session_drop, z_session_loan, z_session_loan_mut, z_session_move, z_string_data,
    z_string_len, z_subscriber_drop, z_subscriber_move, z_view_keyexpr_from_str,
    z_view_keyexpr_loan, z_view_keyexpr_t, z_view_string_loan, z_view_string_t, zp_config_insert,
    Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY, Z_OK, Z_SAMPLE_KIND_DELETE, Z_SAMPLE_KIND_PUT,
};
use wz_host_test_support::free_port;

const KEY: &str = "wz/live/two/holders";
const ELSEWHERE: &str = "wz/other/two/holders";

type Heard = Arc<Mutex<Vec<(i32, String)>>>;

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

/// A session of this library with `key` set to `locator` in its configuration.
///
/// # Safety
/// The returned session is closed and dropped by the caller.
unsafe fn open(key: u8, locator: &str) -> z_owned_session_t {
    let locator = CString::new(locator).unwrap();
    for _ in 0..250 {
        let mut cfg: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut cfg), Z_OK);
        assert_eq!(
            zp_config_insert(z_config_loan_mut(&mut cfg), key, locator.as_ptr()),
            Z_OK
        );
        let mut opened: z_owned_session_t = std::mem::zeroed();
        if z_open(&mut opened, z_config_move(&mut cfg), std::ptr::null()) == Z_OK {
            return opened;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("a session never opened on {locator:?}");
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

/// Wait up to ten seconds for `heard` to hold `count` samples of `kind` on the key.
fn heard_reaches(heard: &Heard, kind: i32, count: usize) -> bool {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        let seen = heard
            .lock()
            .unwrap()
            .iter()
            .filter(|(k, key)| *k == kind && key == KEY)
            .count();
        if seen >= count {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

/// The samples on the key `heard` holds after a second of quiet.
fn settled(heard: &Heard) -> Vec<i32> {
    std::thread::sleep(Duration::from_secs(1));
    heard
        .lock()
        .unwrap()
        .iter()
        .filter(|(_, key)| key == KEY)
        .map(|(kind, _)| *kind)
        .collect()
}

/// Two sessions dial a C listener whose liveliness subscriber hears `KEY`; the second declares
/// a token on another key first when `two_ids`. Each holds a token on the key, the first
/// retracts its own, then the second its own: what the subscriber heard on the key after the
/// first retraction, and after the second.
fn two_holders(two_ids: bool) -> (Vec<i32>, Vec<i32>) {
    let port = free_port();
    let heard: Heard = Arc::new(Mutex::new(Vec::new()));
    let ctx = Box::into_raw(Box::new(heard.clone()));
    // SAFETY: every handle is made here and let go of once, below; `ctx` outlives the
    // subscriber, which is dropped before it.
    unsafe {
        let mut listener = open(Z_CONFIG_LISTEN_KEY, &format!("tcp/127.0.0.1:{port}"));
        let pattern = CString::new(KEY).unwrap();
        let mut view: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut view, pattern.as_ptr()), Z_OK);
        let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
        z_closure_sample(&mut closure, Some(on_liveliness), None, ctx as *mut c_void);
        let mut opts: z_liveliness_subscriber_options_t = std::mem::zeroed();
        z_liveliness_subscriber_options_default(&mut opts);
        let mut sub: z_owned_subscriber_t = std::mem::zeroed();
        assert_eq!(
            z_liveliness_declare_subscriber(
                z_session_loan(&listener),
                &mut sub,
                z_view_keyexpr_loan(&view),
                z_closure_sample_move(&mut closure),
                &mut opts,
            ),
            Z_OK
        );

        let connect = format!("tcp/127.0.0.1:{port}");
        let mut first = open(Z_CONFIG_CONNECT_KEY, &connect);
        let mut first_token = token(&first, KEY);
        assert!(
            heard_reaches(&heard, Z_SAMPLE_KIND_PUT, 1),
            "the first token never reached the subscriber: {:?}",
            heard.lock().unwrap()
        );
        let mut second = open(Z_CONFIG_CONNECT_KEY, &connect);
        let mut elsewhere = two_ids.then(|| token(&second, ELSEWHERE));
        let mut second_token = token(&second, KEY);
        assert!(
            heard_reaches(&heard, Z_SAMPLE_KIND_PUT, 2),
            "the second token never reached the subscriber: {:?}",
            heard.lock().unwrap()
        );

        let _ = z_liveliness_undeclare_token(z_liveliness_token_move(&mut first_token));
        let after_first = settled(&heard);
        let _ = z_liveliness_undeclare_token(z_liveliness_token_move(&mut second_token));
        let _ = heard_reaches(&heard, Z_SAMPLE_KIND_DELETE, 2);
        let after_second = settled(&heard);

        if let Some(elsewhere) = elsewhere.as_mut() {
            let _ = z_liveliness_undeclare_token(z_liveliness_token_move(elsewhere));
        }
        z_subscriber_drop(z_subscriber_move(&mut sub));
        for session in [&mut second, &mut first, &mut listener] {
            z_close(z_session_loan_mut(session), std::ptr::null());
            z_session_drop(z_session_move(session));
        }
        drop(Box::from_raw(ctx));
        (after_first, after_second)
    }
}

const PUT: i32 = Z_SAMPLE_KIND_PUT;
const DELETE: i32 = Z_SAMPLE_KIND_DELETE;

/// Each token is told whole and once: the first retraction tells the first token's `Delete` and
/// leaves the second's `Put` standing, the second tells the second's. Turned red by a listener
/// that keeps a remote token by its id alone, which drops the second `Put` as the first's.
#[test]
fn each_of_two_tokens_one_id_names_is_told_whole() {
    let _program = crate::programs::admit();
    let (after_first, after_second) = two_holders(false);
    assert_eq!(
        after_first,
        [PUT, PUT, DELETE],
        "after the first retraction"
    );
    assert_eq!(after_second, [PUT, PUT, DELETE, DELETE], "after the second");
}

/// The control of [`each_of_two_tokens_one_id_names_is_told_whole`]: the second session's token on
/// the key takes another id, and is told as the scenario above tells it.
#[test]
fn each_of_two_tokens_two_ids_name_is_told_whole() {
    let _program = crate::programs::admit();
    let (after_first, after_second) = two_holders(true);
    assert_eq!(
        after_first,
        [PUT, PUT, DELETE],
        "after the first retraction"
    );
    assert_eq!(after_second, [PUT, PUT, DELETE, DELETE], "after the second");
}
