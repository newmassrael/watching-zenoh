// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A get the engine refuses is refused within `z_get` or `z_liveliness_get`: its closure's
//! `drop(context)`, the get's end, has run when the call returns, and the call answers upstream's
//! code for the cause. The session is a peer opened alone in the simulated world (`crate::sim_world`),
//! whose gets the engine's one get asks.

use std::ffi::{c_void, CString};
use std::sync::atomic::{AtomicUsize, Ordering};

#[cfg(feature = "liveliness-get")]
use super::pair::alone;
use super::pair::each_alone;
use crate::abi::{
    z_loaned_reply_t, z_moved_closure_reply_t, z_owned_closure_reply_t, z_owned_session_t,
    z_view_keyexpr_t,
};
use crate::cancellation::{
    z_cancellation_token_cancel, z_cancellation_token_loan_mut, z_cancellation_token_new,
    z_moved_cancellation_token_t, z_owned_cancellation_token_t,
};
use crate::get::{z_closure_reply, z_get, z_get_options_default, z_get_options_t};
use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
use crate::result::{ZResult, Z_EGENERIC, Z_ESESSION_CLOSED, Z_OK};
use crate::session::z_session_loan;

/// How many times each get's closure was let go of.
static OVER: AtomicUsize = AtomicUsize::new(0);

unsafe extern "C" fn on_reply(_reply: *mut z_loaned_reply_t, _ctx: *mut c_void) {}

unsafe extern "C" fn on_over(_ctx: *mut c_void) {
    OVER.fetch_add(1, Ordering::SeqCst);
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
    each_alone(|world, mut session| unsafe {
        let before = OVER.load(Ordering::SeqCst);
        assert_eq!(get(&session, std::ptr::null_mut()), Z_OK, "CONTROL: taken");
        world.turns_until("CONTROL: the taken get ends", || {
            OVER.load(Ordering::SeqCst) > before
        });
        assert_eq!(
            OVER.load(Ordering::SeqCst),
            before + 1,
            "CONTROL: the taken get ends once"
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

        assert_eq!(world.close(&mut session), Z_OK);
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
        world.end([session]);
    });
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
    options: *mut crate::liveliness::z_liveliness_get_options_t,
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
    crate::liveliness::z_liveliness_get(
        z_session_loan(session),
        z_view_keyexpr_loan(&view),
        (&mut closure as *mut z_owned_closure_reply_t).cast::<z_moved_closure_reply_t>(),
        options,
    )
}

/// A liveliness get is the engine's get of the tokens: under a token whose cancel has started it is
/// refused as a query's is, `Z_EGENERIC`, and on a closed session with the same code, which zenoh-c
/// answers for each refusal of this get; each closure is let go of before the call returns. The
/// CONTROL is a liveliness get on the open session, under no token, which is taken and ends with its
/// closure let go of. Turned red by a door that asks the
/// tokens past the engine's refusal, or answers it `Z_OK` (`liveliness::liveliness_get_on`).
#[cfg(feature = "liveliness-get")]
#[test]
fn a_liveliness_get_the_engine_refuses_answers_its_cause_and_lets_its_closure_go() {
    use crate::liveliness::{z_liveliness_get_options_default, z_liveliness_get_options_t};
    // SAFETY: the session and the options are live locals; the token is moved into the options.
    unsafe {
        let (world, mut session) = alone();
        assert_eq!(
            tokens_get(&session, std::ptr::null_mut()),
            Z_OK,
            "CONTROL: taken"
        );
        world.turns_until("CONTROL: the taken get ends", || {
            TOKENS_OVER.load(Ordering::SeqCst) > 0
        });
        assert_eq!(
            TOKENS_OVER.load(Ordering::SeqCst),
            1,
            "CONTROL: the taken get ends once"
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

        assert_eq!(world.close(&mut session), Z_OK);
        assert_eq!(
            tokens_get(&session, std::ptr::null_mut()),
            Z_EGENERIC,
            "a closed session"
        );
        assert_eq!(
            TOKENS_OVER.load(Ordering::SeqCst),
            3,
            "let go of in the call"
        );
        world.end([session]);
    }
}
