// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The tasks of a session run on threads the program makes (`zext_session_task_*`), driven
//! through the exported symbols as a C program drives them: a task armed and run on the program's
//! thread reads the session, its callbacks called on that thread; a close waits for the run, and no
//! callback runs once the close returned; an armed task is withdrawn, or a stop waits until its run
//! returns; a run not armed, a second arm and a withdrawal of a run begun are refused; a session the
//! application drives runs no task.
//!
//! RED reproduction: with a stop that returns at once for a task of the program's, the stopping
//! thread of the second test finishes before the run is made.

#![cfg(all(
    feature = "session-step",
    feature = "config-drive",
    feature = "peer",
    feature = "multi-thread"
))]

use std::ffi::{c_char, c_void, CStr};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::ThreadId;
use std::time::{Duration, Instant};

use wz_capi_pico::drive_mode::{zext_config_set_drive, ZEXT_DRIVE_APPLICATION};
use wz_capi_pico::result::{
    ZEXT_ERR_APP_DRIVEN, ZEXT_ERR_READ_TASK_RUNS, Z_EINVAL, Z_ERR_SESSION_CLOSED,
};
use wz_capi_pico::session_step::zext_session_step;
use wz_capi_pico::session_task::{
    zext_session_get_task_count, zext_session_get_task_name, zext_session_task_arm,
    zext_session_task_cancel, zext_session_task_run,
};
use wz_capi_pico::{
    z_bytes_copy_from_str, z_close, z_closure_sample, z_config_default, z_config_loan_mut,
    z_config_move, z_declare_subscriber, z_loaned_sample_t, z_loaned_session_t, z_open,
    z_open_options_default, z_open_options_t, z_owned_config_t, z_owned_session_t,
    z_owned_subscriber_t, z_put, z_session_drop, z_session_loan, z_session_loan_mut,
    z_session_move, z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t,
    zp_config_insert, zp_start_read_task, zp_stop_read_task, Z_CONFIG_CONNECT_KEY,
    Z_CONFIG_LISTEN_KEY, Z_OK,
};
use wz_host_test_support::free_port;

/// What the subscriber's callback saw: how many samples, and the thread of the last.
struct Seen {
    samples: AtomicUsize,
    thread: Mutex<Option<ThreadId>>,
}

unsafe extern "C" fn on_sample(_sample: *const z_loaned_sample_t, ctx: *mut c_void) {
    let seen = &*(ctx as *const Seen);
    *seen.thread.lock().unwrap() = Some(std::thread::current().id());
    seen.samples.fetch_add(1, Ordering::SeqCst);
}

unsafe extern "C" fn on_drop(ctx: *mut c_void) {
    drop(Arc::from_raw(ctx as *const Seen));
}

unsafe fn config_of(key: u8, locator: &CStr) -> z_owned_config_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    assert_eq!(
        zp_config_insert(z_config_loan_mut(&mut cfg), key, locator.as_ptr()),
        Z_OK
    );
    cfg
}

/// A session of one locator under `key`, opened without its read task.
unsafe fn open_without_task(key: u8, locator: &CStr) -> z_owned_session_t {
    let mut options: z_open_options_t = std::mem::zeroed();
    z_open_options_default(&mut options);
    options.auto_start_read_task = false;
    let mut session: z_owned_session_t = std::mem::zeroed();
    let cfg = &mut config_of(key, locator);
    assert_eq!(z_open(&mut session, z_config_move(cfg), &options), Z_OK);
    session
}

unsafe fn put_once(session: &z_owned_session_t) {
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut ke, c"task/a".as_ptr()), Z_OK);
    let mut payload = std::mem::zeroed();
    assert_eq!(z_bytes_copy_from_str(&mut payload, c"run".as_ptr()), Z_OK);
    let _ = z_put(
        z_session_loan(session),
        z_view_keyexpr_loan(&ke),
        wz_capi_pico::z_bytes_move(&mut payload),
        std::ptr::null(),
    );
}

/// A loaned session handed to another thread, as a C program hands its pointer.
#[derive(Clone, Copy)]
struct Loaned(*const z_loaned_session_t);
// SAFETY: the session outlives every thread a test hands it to, and its doors take it from any
// thread.
unsafe impl Send for Loaned {}

impl Loaned {
    fn get(self) -> *const z_loaned_session_t {
        self.0
    }
}

#[test]
#[cfg(feature = "link-tcp")]
fn a_task_the_program_runs_reads_the_session_and_a_close_waits_for_it() {
    let _program = crate::programs::admit();
    let locator = std::ffi::CString::new(format!("tcp/127.0.0.1:{}", free_port())).unwrap();
    // SAFETY: each call is handed what the C API asks of it, as a C program hands it; the
    // sessions outlive the runner thread, which is joined before they drop.
    unsafe {
        let mut listener: z_owned_session_t = std::mem::zeroed();
        let cfg = &mut config_of(Z_CONFIG_LISTEN_KEY, &locator);
        assert_eq!(
            z_open(&mut listener, z_config_move(cfg), std::ptr::null()),
            Z_OK
        );
        let mut dialer = open_without_task(Z_CONFIG_CONNECT_KEY, &locator);
        let loaned = Loaned(z_session_loan(&dialer));

        let mut count = 0usize;
        assert_eq!(zext_session_get_task_count(loaned.get(), &mut count), Z_OK);
        assert_eq!(count, 1, "the read task");
        let mut name: *const c_char = std::ptr::null();
        assert_eq!(zext_session_get_task_name(loaned.get(), 0, &mut name), Z_OK);
        assert_eq!(CStr::from_ptr(name), c"read");
        assert_eq!(
            zext_session_get_task_name(loaned.get(), 1, &mut name),
            Z_EINVAL
        );
        assert_eq!(zext_session_task_arm(loaned.get(), 1), Z_EINVAL);

        // Not armed: neither run nor withdrawn.
        assert_eq!(zext_session_task_run(loaned.get(), 0), Z_EINVAL);
        assert_eq!(zext_session_task_cancel(loaned.get(), 0), Z_EINVAL);

        let seen = Arc::new(Seen {
            samples: AtomicUsize::new(0),
            thread: Mutex::new(None),
        });
        let mut closure = std::mem::zeroed();
        assert_eq!(
            z_closure_sample(
                &mut closure,
                Some(on_sample),
                Some(on_drop),
                Arc::into_raw(seen.clone()) as *mut c_void
            ),
            Z_OK
        );
        let mut ke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(z_view_keyexpr_from_str(&mut ke, c"task/**".as_ptr()), Z_OK);
        let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
        assert_eq!(
            z_declare_subscriber(
                loaned.get(),
                &mut subscriber,
                z_view_keyexpr_loan(&ke),
                wz_capi_pico::z_closure_sample_move(&mut closure),
                std::ptr::null(),
            ),
            Z_OK
        );

        // Armed: the task is the program's, so it is not armed twice and the session is not
        // stepped beside it.
        assert_eq!(zext_session_task_arm(loaned.get(), 0), Z_OK);
        assert_eq!(
            zext_session_task_arm(loaned.get(), 0),
            ZEXT_ERR_READ_TASK_RUNS
        );
        assert_eq!(
            zext_session_step(loaned.get(), 0, core::ptr::null_mut()),
            ZEXT_ERR_READ_TASK_RUNS
        );

        let runner = std::thread::spawn(move || {
            let code = zext_session_task_run(loaned.get(), 0);
            (code, std::thread::current().id())
        });

        let deadline = Instant::now() + Duration::from_secs(10);
        while seen.samples.load(Ordering::SeqCst) == 0 {
            assert!(
                Instant::now() < deadline,
                "the program's task read no sample"
            );
            put_once(&listener);
            std::thread::sleep(Duration::from_millis(20));
        }
        // Begun: no longer withdrawn, and not run twice.
        assert_eq!(zext_session_task_cancel(loaned.get(), 0), Z_EINVAL);
        assert_eq!(zext_session_task_run(loaned.get(), 0), Z_EINVAL);

        // The close waits for the run; no callback runs once it returned.
        z_close(z_session_loan_mut(&mut dialer), std::ptr::null());
        let after_close = seen.samples.load(Ordering::SeqCst);
        put_once(&listener);
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(seen.samples.load(Ordering::SeqCst), after_close);

        let (code, runner_id) = runner.join().expect("the runner returned");
        assert_eq!(code, Z_OK, "the run ended");
        assert_eq!(
            *seen.thread.lock().unwrap(),
            Some(runner_id),
            "the callback ran on the program's thread"
        );
        assert_eq!(zext_session_task_arm(loaned.get(), 0), Z_ERR_SESSION_CLOSED);

        wz_capi_pico::z_undeclare_subscriber(wz_capi_pico::z_subscriber_move(&mut subscriber));
        z_session_drop(z_session_move(&mut dialer));
        z_close(z_session_loan_mut(&mut listener), std::ptr::null());
        z_session_drop(z_session_move(&mut listener));
    }
}

#[test]
#[cfg(feature = "link-tcp")]
fn an_armed_task_is_withdrawn_or_waited_for_by_a_stop() {
    let _program = crate::programs::admit();
    let locator = std::ffi::CString::new(format!("tcp/127.0.0.1:{}", free_port())).unwrap();
    // SAFETY: as in the test above; the stopping thread is joined before the session drops.
    unsafe {
        let mut session = open_without_task(Z_CONFIG_LISTEN_KEY, &locator);
        let loaned = Loaned(z_session_loan(&session));

        // Withdrawn: not withdrawn twice, and not run.
        assert_eq!(zext_session_task_arm(loaned.get(), 0), Z_OK);
        assert_eq!(zext_session_task_cancel(loaned.get(), 0), Z_OK);
        assert_eq!(zext_session_task_cancel(loaned.get(), 0), Z_EINVAL);
        assert_eq!(zext_session_task_run(loaned.get(), 0), Z_EINVAL);

        // A stop of an armed task waits until its run returns; the run, stopped before it began,
        // runs nothing.
        assert_eq!(zext_session_task_arm(loaned.get(), 0), Z_OK);
        let stopped = Arc::new(AtomicBool::new(false));
        let stopper = {
            let stopped = stopped.clone();
            std::thread::spawn(move || {
                let code = zp_stop_read_task(loaned.get().cast_mut());
                stopped.store(true, Ordering::SeqCst);
                code
            })
        };
        std::thread::sleep(Duration::from_millis(200));
        assert!(
            !stopped.load(Ordering::SeqCst),
            "the stop waits for the armed task"
        );
        assert_eq!(zext_session_task_run(loaned.get(), 0), Z_OK);
        assert_eq!(stopper.join().expect("the stop returned"), Z_OK);

        // The library's own task: the program's is refused beside it.
        assert_eq!(
            zp_start_read_task(z_session_loan_mut(&mut session), std::ptr::null()),
            Z_OK
        );
        assert_eq!(
            zext_session_task_arm(loaned.get(), 0),
            ZEXT_ERR_READ_TASK_RUNS
        );
        assert_eq!(zp_stop_read_task(z_session_loan_mut(&mut session)), Z_OK);
        assert_eq!(zext_session_task_arm(loaned.get(), 0), Z_OK);
        assert_eq!(zext_session_task_cancel(loaned.get(), 0), Z_OK);

        z_close(z_session_loan_mut(&mut session), std::ptr::null());
        z_session_drop(z_session_move(&mut session));
    }
}

#[test]
#[cfg(feature = "link-tcp")]
fn a_session_the_application_drives_runs_no_task() {
    let _program = crate::programs::admit();
    let locator = std::ffi::CString::new(format!("tcp/127.0.0.1:{}", free_port())).unwrap();
    // SAFETY: as in the tests above, on the session's drive thread alone.
    unsafe {
        let cfg = &mut config_of(Z_CONFIG_LISTEN_KEY, &locator);
        assert_eq!(
            zext_config_set_drive(z_config_loan_mut(cfg), ZEXT_DRIVE_APPLICATION),
            Z_OK
        );
        let mut session: z_owned_session_t = std::mem::zeroed();
        assert_eq!(
            z_open(&mut session, z_config_move(cfg), std::ptr::null()),
            Z_OK
        );
        let loaned = z_session_loan(&session);
        let mut count = 7usize;
        assert_eq!(zext_session_get_task_count(loaned, &mut count), Z_OK);
        assert_eq!(count, 0);
        let mut name: *const c_char = std::ptr::null();
        assert_eq!(zext_session_get_task_name(loaned, 0, &mut name), Z_EINVAL);
        assert_eq!(zext_session_task_arm(loaned, 0), ZEXT_ERR_APP_DRIVEN);
        assert_eq!(zext_session_task_run(loaned, 0), Z_EINVAL);
        z_close(z_session_loan_mut(&mut session), std::ptr::null());
        z_session_drop(z_session_move(&mut session));
    }
}
