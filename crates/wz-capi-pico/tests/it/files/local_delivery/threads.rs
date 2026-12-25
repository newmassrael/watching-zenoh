// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session's own queryable whose local call runs on one thread of the program while another
//! drops the queryable or closes the session: the drop and the close wait for the call on the other
//! thread, in every schedule of the two and of the session's own threads that the model checker's
//! search reaches (`wz_host_sync::model`).

use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use super::{get, key, listening_config, Seen};
use crate::model_runs::{until, Lent, SEARCH};
use crate::streams::Streams;
use wz_capi_pico::query::{
    z_closure_query, z_closure_query_move, z_declare_background_queryable, z_declare_queryable,
    z_loaned_query_t, z_owned_closure_query_t, z_owned_queryable_t, z_queryable_drop,
    z_queryable_move,
};
use wz_capi_pico::{
    z_close, z_config_move, z_open, z_owned_session_t, z_session_drop, z_session_loan,
    z_session_loan_mut, z_session_move, z_view_keyexpr_loan, Z_OK,
};
use wz_host_sync::model;

/// A session that listens over `streams` and has no peer, its engine on threads of
/// the run: what it delivers, it delivers to itself, on whichever thread calls it.
pub(super) unsafe fn open_alone(streams: &Arc<Streams>) -> z_owned_session_t {
    let mut cfg = listening_config(Streams::LOCATOR, c"on");
    streams.carry(&mut cfg);
    let mut session: z_owned_session_t = std::mem::zeroed();
    assert_eq!(
        z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()),
        Z_OK
    );
    session
}

/// How long a slow queryable's call takes, of the model's time.
const PAUSE_MS: u64 = 300;

/// What a slow queryable's call did: started, then finished after a pause.
#[derive(Default)]
struct Slow {
    started: AtomicUsize,
    finished: AtomicUsize,
    drops: AtomicUsize,
}

unsafe extern "C" fn answer_slowly(_query: *const z_loaned_query_t, ctx: *mut c_void) {
    let slow = &*(ctx as *const Slow);
    slow.started.fetch_add(1, Ordering::SeqCst);
    wz_host_sync::sleep_ms(PAUSE_MS);
    slow.finished.fetch_add(1, Ordering::SeqCst);
}

unsafe extern "C" fn slow_dropped(ctx: *mut c_void) {
    (*(ctx as *const Slow)).drops.fetch_add(1, Ordering::SeqCst);
}

/// Declare a queryable on `keyexpr` whose call is [`answer_slowly`] into `slow`: with a handle
/// written to `queryable`, or in the background when `queryable` is None.
unsafe fn declare_slow(
    session: &z_owned_session_t,
    keyexpr: &std::ffi::CStr,
    slow: &'static Slow,
    queryable: Option<&mut z_owned_queryable_t>,
) {
    let mut closure: z_owned_closure_query_t = std::mem::zeroed();
    assert_eq!(
        z_closure_query(
            &mut closure,
            Some(answer_slowly),
            Some(slow_dropped),
            slow as *const Slow as *mut c_void
        ),
        Z_OK
    );
    let ke = key(keyexpr);
    let code = match queryable {
        Some(queryable) => z_declare_queryable(
            z_session_loan(session),
            queryable,
            z_view_keyexpr_loan(&ke),
            z_closure_query_move(&mut closure),
            std::ptr::null(),
        ),
        None => z_declare_background_queryable(
            z_session_loan(session),
            z_view_keyexpr_loan(&ke),
            z_closure_query_move(&mut closure),
            std::ptr::null(),
        ),
    };
    assert_eq!(code, Z_OK);
}

/// While a get of another thread is inside the call of the session's own queryable, `ends` what the
/// call runs in: `ends` returns once the call finished and the closure's drop ran.
unsafe fn ends_under_a_local_call(
    keyexpr: &std::ffi::CStr,
    queryable: Option<&mut z_owned_queryable_t>,
    ends: impl FnOnce(&mut z_owned_session_t),
) {
    let streams = Streams::new();
    let mut session = open_alone(&streams);
    let slow: &'static Slow = Box::leak(Box::default());
    declare_slow(&session, keyexpr, slow, queryable);
    let lent = Lent::new(&mut session);
    model::scope(|threads| {
        threads.spawn(move || {
            let replied: &'static Seen = Box::leak(Box::default());
            get(lent.get(), keyexpr, replied);
        });
        until("the get reaches the session's own queryable", || {
            slow.started.load(Ordering::SeqCst) > 0
        });
        ends(lent.get());
        assert_eq!(
            slow.finished.load(Ordering::SeqCst),
            1,
            "it returned under the queryable's call"
        );
        assert_eq!(slow.drops.load(Ordering::SeqCst), 1);
    });
    z_session_drop(z_session_move(&mut session));
}

/// zenoh-pico's own test of a queryable's drop (`vendor/zenoh-pico/tests/
/// z_api_callback_drop_on_undeclare_test.c`, its local arm): another thread gets on the key of the
/// session's own queryable, and while the queryable's call runs on that thread its handle is
/// dropped. The drop returns once the call finished and the closure's drop ran. Turned red by a
/// retraction that lets the closure go under a call still running.
#[test]
fn a_queryable_dropped_under_a_local_call_waits_for_it() {
    let _program = crate::programs::admit();
    model::check_with(SEARCH, || unsafe {
        let mut queryable: z_owned_queryable_t = std::mem::zeroed();
        let dropped = Lent::new(&mut queryable);
        ends_under_a_local_call(c"demo/local/sq", Some(dropped.get()), |_session| {
            z_queryable_drop(z_queryable_move(dropped.get()));
        });
    });
}

/// The background arm of the test above: while the call of the session's own background
/// queryable runs on another thread, the session is closed. The close returns once the call
/// finished and the closure's drop ran, as it does for a queryable with a handle. Turned red by a
/// close that lets a background queryable's closure go under a call still running.
#[test]
fn a_session_closed_under_its_background_queryables_local_call_waits_for_it() {
    let _program = crate::programs::admit();
    model::check_with(SEARCH, || unsafe {
        ends_under_a_local_call(c"demo/local/sb", None, |session| {
            assert_eq!(z_close(z_session_loan_mut(session), std::ptr::null()), Z_OK);
        });
    });
}
