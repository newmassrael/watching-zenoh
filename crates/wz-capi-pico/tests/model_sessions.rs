// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! Sessions that run on their read tasks, threads of the library's own, checked under every
//! schedule of those threads that the model checker's search reaches (`wz_host_sync::model`):
//! the subject is what the threads do to one another, a lock a callback re-takes on the thread
//! that dispatches it, a wait a deadline must end, a close that must join what it started.
//!
//! The sessions talk over the program's transport (`crate::streams`), so no socket is opened,
//! and every thread of theirs, its locks, its waits and the clock it reads are the model's: the
//! clock moves only when every thread sleeps, and a deadlock among the threads is reported as the
//! failure of the run in which it happens, with the choices that led there, instead of hanging the
//! test. A run is the same on every host; a search that needs more runs than it may make fails.

#![cfg(all(
    feature = "model",
    feature = "peer",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive"
))]

#[path = "support/program_streams.rs"]
mod streams;
#[path = "support/program_world.rs"]
mod world;

mod models {
    use std::ffi::{c_void, CStr};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Arc;

    use wz_capi_pico::{
        z_bytes_copy_from_str, z_bytes_move, z_close, z_closure_sample, z_closure_sample_move,
        z_config_default, z_config_loan_mut, z_config_move, z_declare_subscriber,
        z_internal_subscriber_check, z_loaned_sample_t, z_open, z_owned_config_t,
        z_owned_session_t, z_owned_subscriber_t, z_put, z_session_drop, z_session_loan,
        z_session_loan_mut, z_session_move, z_subscriber_move, z_undeclare_subscriber,
        z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t, zp_config_insert,
        Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY, Z_OK,
    };
    use wz_host_sync::model::{self, Search};

    use super::streams::Streams;

    /// The search every scenario here runs under: no preemption, so a run switches threads only
    /// where the one running waits or ends, and every order of those switches is run.
    const SEARCH: Search = Search {
        preemptions: 0,
        runs: 200_000,
        stuck: model::STUCK,
    };

    /// How long of the model's time a scenario waits for what it waits on, in steps of
    /// [`STEP_MS`]: a run that never brings it about fails at the same step in every schedule.
    const WAIT_MS: u64 = 5_000;
    const STEP_MS: u64 = 10;

    /// Wait on the model's clock until `done`, at most [`WAIT_MS`]: whether it came.
    fn until(done: impl Fn() -> bool) -> bool {
        let mut waited = 0;
        while !done() {
            if waited >= WAIT_MS {
                return false;
            }
            wz_host_sync::sleep_ms(STEP_MS);
            waited += STEP_MS;
        }
        true
    }

    /// Open a session that runs on its read task, with the streams' locator under `key`
    /// (`Z_CONFIG_LISTEN_KEY` or `Z_CONFIG_CONNECT_KEY`).
    ///
    /// # Safety
    /// Called on a thread of a model's run, with `streams` alive while the session is.
    unsafe fn open(streams: &Arc<Streams>, key: u8) -> z_owned_session_t {
        // SAFETY: each object is the test's own, made here before it is used.
        unsafe {
            let mut config: z_owned_config_t = std::mem::zeroed();
            assert_eq!(z_config_default(&mut config), Z_OK);
            assert_eq!(
                zp_config_insert(
                    z_config_loan_mut(&mut config),
                    key,
                    Streams::LOCATOR.as_ptr()
                ),
                Z_OK
            );
            streams.carry(&mut config);
            let mut session: z_owned_session_t = std::mem::zeroed();
            assert_eq!(
                z_open(&mut session, z_config_move(&mut config), std::ptr::null()),
                Z_OK,
                "the session opens"
            );
            session
        }
    }

    /// Close `session` and let it go.
    ///
    /// # Safety
    /// `session` is an open session of the test's.
    unsafe fn close(mut session: z_owned_session_t) {
        // SAFETY: the caller's.
        unsafe {
            z_close(z_session_loan_mut(&mut session), std::ptr::null());
            z_session_drop(z_session_move(&mut session));
        }
    }

    /// Put `payload` on `key` from `session`.
    ///
    /// # Safety
    /// `session` is an open session of the test's.
    unsafe fn put(session: &z_owned_session_t, key: &CStr, payload: &CStr) {
        // SAFETY: the caller's; the key and the payload are the test's own.
        unsafe {
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            let mut bytes = std::mem::zeroed();
            assert_eq!(z_bytes_copy_from_str(&mut bytes, payload.as_ptr()), Z_OK);
            let _ = z_put(
                z_session_loan(session),
                z_view_keyexpr_loan(&view),
                z_bytes_move(&mut bytes),
                std::ptr::null(),
            );
        }
    }

    /// What a subscriber's callback that undeclares its own subscriber reads and writes.
    struct SelfUndeclare {
        handle: *mut z_owned_subscriber_t,
        entered: AtomicBool,
        returned: AtomicBool,
        /// How many times the closure's drop ran.
        drops: AtomicUsize,
        /// The thread the callback ran on, by the number `wz_host_sync::current_thread` gives it.
        dispatcher: AtomicUsize,
    }

    unsafe extern "C" fn undeclare_own(_sample: *const z_loaned_sample_t, context: *mut c_void) {
        // SAFETY: the context the test made for this callback, alive for the process.
        let context = unsafe { &*context.cast::<SelfUndeclare>() };
        if context.entered.swap(true, Ordering::SeqCst) {
            return;
        }
        context
            .dispatcher
            .store(wz_host_sync::current_thread(), Ordering::SeqCst);
        // SAFETY: the subscriber's handle, boxed by the test and written by its declare.
        unsafe { z_undeclare_subscriber(z_subscriber_move(&mut *context.handle)) };
        context.returned.store(true, Ordering::SeqCst);
    }

    unsafe extern "C" fn dropped_own(context: *mut c_void) {
        // SAFETY: as above; the context is leaked, so a delivery after the drop reads it still.
        let context = unsafe { &*context.cast::<SelfUndeclare>() };
        context.drops.fetch_add(1, Ordering::SeqCst);
    }

    /// A subscriber's callback that undeclares its own subscriber returns, in every schedule of
    /// the two sessions' read tasks and the program's thread: the undeclare takes no lock the
    /// dispatch holds. Were it to re-take one, the read task would sleep on it for good, the
    /// program's thread would find the callback never returned, and the run would fail with the
    /// schedule that led there. The undeclare does what it says: the handle is a gravestone, and
    /// the context's drop runs once the callback that holds the closure has returned (not at the
    /// undeclare, which the call it is made from outlives), once, with nothing more asked of the
    /// sessions. The callback runs on a read task, a thread of the run other than the program's.
    #[test]
    fn a_subscriber_callback_that_undeclares_its_own_subscriber_returns_in_every_schedule() {
        let scenario = || {
            let streams = Streams::new();
            // SAFETY: every object is the test's own, alive while it is used.
            unsafe {
                let listener = open(&streams, Z_CONFIG_LISTEN_KEY);
                let dialler = open(&streams, Z_CONFIG_CONNECT_KEY);
                let handle = Box::into_raw(Box::new(std::mem::zeroed::<z_owned_subscriber_t>()));
                let context: &'static SelfUndeclare = Box::leak(Box::new(SelfUndeclare {
                    handle,
                    entered: AtomicBool::new(false),
                    returned: AtomicBool::new(false),
                    drops: AtomicUsize::new(0),
                    dispatcher: AtomicUsize::new(0),
                }));
                let mut closure = std::mem::zeroed();
                assert_eq!(
                    z_closure_sample(
                        &mut closure,
                        Some(undeclare_own),
                        Some(dropped_own),
                        core::ptr::from_ref(context).cast_mut().cast()
                    ),
                    Z_OK
                );
                let mut view: z_view_keyexpr_t = std::mem::zeroed();
                assert_eq!(
                    z_view_keyexpr_from_str(&mut view, c"demo/**".as_ptr()),
                    Z_OK
                );
                assert_eq!(
                    z_declare_subscriber(
                        z_session_loan(&dialler),
                        handle,
                        z_view_keyexpr_loan(&view),
                        z_closure_sample_move(&mut closure),
                        std::ptr::null(),
                    ),
                    Z_OK
                );
                let delivered = until(|| {
                    put(&listener, c"demo/a", c"trigger");
                    context.entered.load(Ordering::SeqCst)
                });
                assert!(delivered, "no put reached the subscriber's callback");
                assert!(
                    until(|| context.returned.load(Ordering::SeqCst)),
                    "the callback entered its undeclare and never returned"
                );
                assert!(
                    !z_internal_subscriber_check(&*handle),
                    "the undeclare left the handle live"
                );
                assert!(
                    until(|| context.drops.load(Ordering::SeqCst) != 0),
                    "the context's drop never ran once the callback had returned"
                );
                let dispatcher = context.dispatcher.load(Ordering::SeqCst);
                assert!(
                    dispatcher != 0 && dispatcher != wz_host_sync::current_thread(),
                    "the callback ran on the program's thread, not on a read task"
                );
                close(dialler);
                close(listener);
                assert_eq!(
                    context.drops.load(Ordering::SeqCst),
                    1,
                    "the context's drop ran more than once"
                );
                drop(Box::from_raw(handle));
            }
        };
        for preemptions in [2] {
            let began = std::time::Instant::now();
            let runs = model::check_with(
                Search {
                    preemptions,
                    ..SEARCH
                },
                scenario,
            );
            eprintln!(
                "MODEL-PROBE preemptions={preemptions} runs={runs} took={:?}",
                began.elapsed()
            );
        }
    }
}
