// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A get the engine refuses is refused within `z_get` or `z_liveliness_get`: its closure's
//! `drop(context)`, the get's end, has run when the call returns, and the call answers upstream's
//! code for the cause. The session is a peer opened alone, whose gets the engine's one get asks.
#![cfg(all(
    feature = "peer",
    feature = "query",
    not(feature = "zenoh-c-no-unstable-api")
))]

use std::ffi::{c_void, CString};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use wz_capi_c::abi::{
    z_loaned_reply_t, z_moved_closure_reply_t, z_moved_config_t, z_moved_session_t,
    z_owned_closure_reply_t, z_owned_config_t, z_owned_session_t, z_view_keyexpr_t,
};
use wz_capi_c::cancellation::{
    z_cancellation_token_cancel, z_cancellation_token_loan_mut, z_cancellation_token_new,
    z_moved_cancellation_token_t, z_owned_cancellation_token_t,
};
use wz_capi_c::config::{z_config_default, z_config_loan_mut, zc_config_insert_json5};
use wz_capi_c::get::{z_closure_reply, z_get, z_get_options_default, z_get_options_t};
use wz_capi_c::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
use wz_capi_c::result::{ZResult, Z_EGENERIC, Z_ESESSION_CLOSED, Z_OK};
use wz_capi_c::session::{z_close, z_open, z_session_drop, z_session_loan, z_session_loan_mut};

/// How many times each get's closure was let go of.
static OVER: AtomicUsize = AtomicUsize::new(0);

unsafe extern "C" fn on_reply(_reply: *mut z_loaned_reply_t, _ctx: *mut c_void) {}

unsafe extern "C" fn on_over(_ctx: *mut c_void) {
    OVER.fetch_add(1, Ordering::SeqCst);
}

/// A peer that dials nothing and scouts nothing, opened alone.
unsafe fn open_alone() -> z_owned_session_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    for (key, value) in [
        ("scouting/multicast/enabled", "false"),
        ("mode", "\"peer\""),
    ] {
        let key = CString::new(key).unwrap();
        let value = CString::new(value).unwrap();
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
    assert_eq!(rc, Z_OK, "a peer with no endpoint opens");
    session
}

/// A get on `session` with `options`, its closure counted by [`OVER`].
unsafe fn get(session: &z_owned_session_t, options: *mut z_get_options_t) -> ZResult {
    let key = CString::new("wz/registry-get/refusals").unwrap();
    let mut view: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
    let mut closure: z_owned_closure_reply_t = std::mem::zeroed();
    z_closure_reply(
        &mut closure,
        Some(on_reply),
        Some(on_over),
        std::ptr::null_mut(),
    );
    z_get(
        z_session_loan(session),
        z_view_keyexpr_loan(&view),
        std::ptr::null(),
        (&mut closure as *mut z_owned_closure_reply_t).cast::<z_moved_closure_reply_t>(),
        options,
    )
}

/// A get under a token whose cancel has started is refused as upstream's "Query was cancelled",
/// `Z_EGENERIC`, and a get on a closed session as `Z_ESESSION_CLOSED`; each closure is let go of
/// before the call returns. The CONTROL is a get on the open session, under no token, which is
/// taken and ends with its closure let go of. Turned red by a refusal answered `Z_OK` or another
/// cause's code (`get::get_answer`), or a refused get whose closure outlives the call.
#[test]
fn a_registry_get_the_engine_refuses_answers_its_cause_and_lets_its_closure_go() {
    // SAFETY: the session and the options are live locals; the token is moved into the options.
    unsafe {
        let mut session = open_alone();
        let before = OVER.load(Ordering::SeqCst);
        assert_eq!(get(&session, std::ptr::null_mut()), Z_OK, "CONTROL: taken");
        let deadline = Instant::now() + Duration::from_secs(10);
        while OVER.load(Ordering::SeqCst) == before && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(
            OVER.load(Ordering::SeqCst),
            before + 1,
            "CONTROL: the taken get ends"
        );

        let mut token: z_owned_cancellation_token_t = std::mem::zeroed();
        assert_eq!(z_cancellation_token_new(&mut token), Z_OK);
        assert_eq!(
            z_cancellation_token_cancel(z_cancellation_token_loan_mut(&mut token)),
            Z_OK
        );
        let mut options: z_get_options_t = std::mem::zeroed();
        z_get_options_default(&mut options);
        options.cancellation_token = (&mut token as *mut z_owned_cancellation_token_t)
            .cast::<z_moved_cancellation_token_t>();
        let before = OVER.load(Ordering::SeqCst);
        assert_eq!(get(&session, &mut options), Z_EGENERIC, "a cancelled token");
        assert_eq!(
            OVER.load(Ordering::SeqCst),
            before + 1,
            "let go of in the call"
        );

        assert_eq!(
            z_close(z_session_loan_mut(&mut session), std::ptr::null_mut()),
            Z_OK
        );
        let before = OVER.load(Ordering::SeqCst);
        assert_eq!(
            get(&session, std::ptr::null_mut()),
            Z_ESESSION_CLOSED,
            "a closed session"
        );
        assert_eq!(
            OVER.load(Ordering::SeqCst),
            before + 1,
            "let go of in the call"
        );
        z_session_drop((&mut session as *mut z_owned_session_t).cast::<z_moved_session_t>());
    }
}

/// How many times each liveliness get's closure was let go of, apart from [`OVER`], which the
/// other test of this file counts with at the same time.
#[cfg(feature = "liveliness-get")]
static TOKENS_OVER: AtomicUsize = AtomicUsize::new(0);

#[cfg(feature = "liveliness-get")]
unsafe extern "C" fn on_tokens_over(_ctx: *mut c_void) {
    TOKENS_OVER.fetch_add(1, Ordering::SeqCst);
}

/// A liveliness get on `session` with `options`, its closure counted by [`TOKENS_OVER`].
#[cfg(feature = "liveliness-get")]
unsafe fn tokens_get(
    session: &z_owned_session_t,
    options: *mut wz_capi_c::liveliness::z_liveliness_get_options_t,
) -> ZResult {
    let key = CString::new("wz/registry-get/tokens/**").unwrap();
    let mut view: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
    let mut closure: z_owned_closure_reply_t = std::mem::zeroed();
    z_closure_reply(
        &mut closure,
        Some(on_reply),
        Some(on_tokens_over),
        std::ptr::null_mut(),
    );
    wz_capi_c::liveliness::z_liveliness_get(
        z_session_loan(session),
        z_view_keyexpr_loan(&view),
        (&mut closure as *mut z_owned_closure_reply_t).cast::<z_moved_closure_reply_t>(),
        options,
    )
}

/// A liveliness get is the engine's get of the tokens, refused as a query's is: under a token
/// whose cancel has started `Z_EGENERIC`, on a closed session `Z_ESESSION_CLOSED`, each closure let
/// go of before the call returns. The CONTROL is a liveliness get on the open session, under no
/// token, which is taken and ends with its closure let go of. Turned red by a door that asks the
/// tokens past the engine's refusal, or answers it `Z_OK` (`liveliness::liveliness_get_on`).
#[cfg(feature = "liveliness-get")]
#[test]
fn a_liveliness_get_the_engine_refuses_answers_its_cause_and_lets_its_closure_go() {
    use wz_capi_c::liveliness::{z_liveliness_get_options_default, z_liveliness_get_options_t};
    // SAFETY: the session and the options are live locals; the token is moved into the options.
    unsafe {
        let mut session = open_alone();
        assert_eq!(
            tokens_get(&session, std::ptr::null_mut()),
            Z_OK,
            "CONTROL: taken"
        );
        let deadline = Instant::now() + Duration::from_secs(10);
        while TOKENS_OVER.load(Ordering::SeqCst) == 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(
            TOKENS_OVER.load(Ordering::SeqCst),
            1,
            "CONTROL: the taken get ends"
        );

        let mut token: z_owned_cancellation_token_t = std::mem::zeroed();
        assert_eq!(z_cancellation_token_new(&mut token), Z_OK);
        assert_eq!(
            z_cancellation_token_cancel(z_cancellation_token_loan_mut(&mut token)),
            Z_OK
        );
        let mut options: z_liveliness_get_options_t = std::mem::zeroed();
        z_liveliness_get_options_default(&mut options);
        options.cancellation_token = (&mut token as *mut z_owned_cancellation_token_t)
            .cast::<z_moved_cancellation_token_t>();
        assert_eq!(
            tokens_get(&session, &mut options),
            Z_EGENERIC,
            "a cancelled token"
        );
        assert_eq!(
            TOKENS_OVER.load(Ordering::SeqCst),
            2,
            "let go of in the call"
        );

        assert_eq!(
            z_close(z_session_loan_mut(&mut session), std::ptr::null_mut()),
            Z_OK
        );
        assert_eq!(
            tokens_get(&session, std::ptr::null_mut()),
            Z_ESESSION_CLOSED,
            "a closed session"
        );
        assert_eq!(
            TOKENS_OVER.load(Ordering::SeqCst),
            3,
            "let go of in the call"
        );
        z_session_drop((&mut session as *mut z_owned_session_t).cast::<z_moved_session_t>());
    }
}
