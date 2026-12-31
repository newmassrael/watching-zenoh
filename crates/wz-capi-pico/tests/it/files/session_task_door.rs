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

#![cfg(feature = "link-tcp")]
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
#[cfg(feature = "config-policy")]
use wz_host_test_support::stall::until;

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

unsafe fn put_once(session: &z_owned_session_t) -> i8 {
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut ke, c"task/a".as_ptr()), Z_OK);
    let mut payload = std::mem::zeroed();
    assert_eq!(z_bytes_copy_from_str(&mut payload, c"run".as_ptr()), Z_OK);
    z_put(
        z_session_loan(session),
        z_view_keyexpr_loan(&ke),
        wz_capi_pico::z_bytes_move(&mut payload),
        std::ptr::null(),
    )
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
        // A session that states no `lease-beside-read` has a lease task where the build carries it.
        let tasks: &[&CStr] = if cfg!(feature = "lease-beside-read") {
            &[c"read", c"lease"]
        } else {
            &[c"read"]
        };
        assert_eq!(count, tasks.len(), "{tasks:?}");
        let mut name: *const c_char = std::ptr::null();
        for (index, task) in tasks.iter().enumerate() {
            assert_eq!(
                zext_session_get_task_name(loaned.get(), index, &mut name),
                Z_OK
            );
            assert_eq!(CStr::from_ptr(name), *task);
        }
        assert_eq!(
            zext_session_get_task_name(loaned.get(), count, &mut name),
            Z_EINVAL
        );
        assert_eq!(zext_session_task_arm(loaned.get(), count), Z_EINVAL);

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

/// Whether a session's links wait for its first step (`link-activation`): under `at-first-run`
/// the open dials nothing, a task withdrawn before it runs leaves the session with no link, the
/// program's first run opens them and carries what was declared before it, and so do the library's
/// task, whoever starts it, and the program's own steps; links that do not come up close the
/// session, which says what the open would have answered. Each test's control is `at-open`.
///
/// RED reproduction: with the open dialling whatever the policy says, the session holds its peer
/// right after its open, and the first assertion on its peers under `at-first-run` fails.
#[cfg(feature = "config-policy")]
mod link_activation {
    use super::*;
    use wz_capi_pico::config_policy::zext_config_set_policy;
    use wz_capi_pico::zid::{z_closure_zid, z_closure_zid_move, z_id_t, z_info_peers_zid};
    use wz_capi_pico::Z_CONFIG_MODE_KEY;

    unsafe extern "C" fn count_zid(_id: *const z_id_t, context: *mut c_void) {
        (*(context as *const AtomicUsize)).fetch_add(1, Ordering::SeqCst);
    }

    /// How many nodes `session` holds a link to (`z_info_peers_zid`).
    unsafe fn peers_of(session: *const z_loaned_session_t) -> usize {
        let seen = AtomicUsize::new(0);
        let mut closure = std::mem::zeroed();
        assert_eq!(
            z_closure_zid(
                &mut closure,
                Some(count_zid),
                None,
                &seen as *const AtomicUsize as *mut c_void,
            ),
            Z_OK
        );
        let _ = z_info_peers_zid(session, z_closure_zid_move(&mut closure));
        seen.load(Ordering::SeqCst)
    }

    /// A peer of one locator under `key`, with the further keys of `more`.
    unsafe fn peer_config(key: u8, locator: &CStr, more: &[(u8, &CStr)]) -> z_owned_config_t {
        let mut cfg = config_of(key, locator);
        for (key, value) in [(Z_CONFIG_MODE_KEY, c"peer")].iter().chain(more) {
            assert_eq!(
                zp_config_insert(z_config_loan_mut(&mut cfg), *key, value.as_ptr()),
                Z_OK
            );
        }
        cfg
    }

    /// A peer listening on `locator`, its read task started with the open.
    unsafe fn listener_on(locator: &CStr) -> z_owned_session_t {
        let mut session: z_owned_session_t = std::mem::zeroed();
        let cfg = &mut peer_config(Z_CONFIG_LISTEN_KEY, locator, &[]);
        assert_eq!(
            z_open(&mut session, z_config_move(cfg), std::ptr::null()),
            Z_OK
        );
        session
    }

    /// Wait until `session` holds a link to one node.
    unsafe fn await_a_peer(session: *const z_loaned_session_t, what: &str) {
        until(what, || peers_of(session) != 0);
    }

    /// Wait until `session` is closed.
    #[cfg(feature = "unstable-api")]
    unsafe fn await_closed(session: *const z_loaned_session_t, what: &str) {
        until(what, || wz_capi_pico::z_session_is_closed(session));
    }

    /// Where `session` is in its life, and why its opening failed (`zext_session_get_state`).
    #[cfg(feature = "session-state")]
    unsafe fn state_of(session: *const z_loaned_session_t) -> (u8, i8) {
        use wz_capi_pico::session_state::{zext_session_get_state, zext_session_state_t};
        let mut state: zext_session_state_t = std::mem::zeroed();
        state.struct_size = std::mem::size_of::<zext_session_state_t>();
        assert_eq!(zext_session_get_state(session, &mut state), Z_OK);
        (state.phase, state.open_failure)
    }

    /// The open of a peer dialling `locator` without its read task, its links activated as
    /// `activation` says, with the further keys of `more`: what the open answered, and the
    /// session.
    unsafe fn dial_without_task(
        locator: &CStr,
        activation: &CStr,
        more: &[(u8, &CStr)],
    ) -> (i8, z_owned_session_t) {
        dial(locator, activation, more, false)
    }

    /// [`dial_without_task`], the read task started with the open where `starts_task` says.
    unsafe fn dial(
        locator: &CStr,
        activation: &CStr,
        more: &[(u8, &CStr)],
        starts_task: bool,
    ) -> (i8, z_owned_session_t) {
        let cfg = peer_config(Z_CONFIG_CONNECT_KEY, locator, more);
        open_activated(cfg, activation, starts_task)
    }

    /// Open `cfg`, its links activated as `activation` says.
    unsafe fn open_activated(
        mut cfg: z_owned_config_t,
        activation: &CStr,
        starts_task: bool,
    ) -> (i8, z_owned_session_t) {
        assert_eq!(
            zext_config_set_policy(
                z_config_loan_mut(&mut cfg),
                c"link-activation".as_ptr(),
                activation.as_ptr()
            ),
            Z_OK,
            "the build's domain holds {activation:?}"
        );
        let mut options: z_open_options_t = std::mem::zeroed();
        z_open_options_default(&mut options);
        options.auto_start_read_task = starts_task;
        let mut session: z_owned_session_t = std::mem::zeroed();
        let rc = z_open(&mut session, z_config_move(&mut cfg), &options);
        (rc, session)
    }

    unsafe fn close_and_drop(session: &mut z_owned_session_t) {
        z_close(z_session_loan_mut(session), std::ptr::null());
        z_session_drop(z_session_move(session));
    }

    fn locator_of(port: u16) -> std::ffi::CString {
        std::ffi::CString::new(format!("tcp/127.0.0.1:{port}")).unwrap()
    }

    #[test]
    fn a_task_withdrawn_before_its_first_run_leaves_the_session_with_no_link() {
        let _program = crate::programs::admit();
        let (dialled, held_back) = (locator_of(free_port()), locator_of(free_port()));
        // SAFETY: each call is handed what the C API asks of it, as a C program hands it.
        unsafe {
            let mut first = listener_on(&dialled);
            let mut second = listener_on(&held_back);

            // CONTROL: at-open dials in the open, whether or not the task ever runs.
            let (rc, mut opened) = dial_without_task(&dialled, c"at-open", &[]);
            assert_eq!(rc, Z_OK);
            assert_eq!(
                peers_of(z_session_loan(&opened)),
                1,
                "CONTROL: the open dialled its peer"
            );
            assert_eq!(zext_session_task_arm(z_session_loan(&opened), 0), Z_OK);
            assert_eq!(zext_session_task_cancel(z_session_loan(&opened), 0), Z_OK);
            close_and_drop(&mut opened);

            let (rc, mut held) = dial_without_task(&held_back, c"at-first-run", &[]);
            assert_eq!(rc, Z_OK, "an open whose links wait opens");
            assert_eq!(
                peers_of(z_session_loan(&held)),
                0,
                "the open dialled nothing"
            );
            assert_eq!(zext_session_task_arm(z_session_loan(&held), 0), Z_OK);
            assert_eq!(zext_session_task_cancel(z_session_loan(&held), 0), Z_OK);
            std::thread::sleep(Duration::from_millis(300));
            assert_eq!(
                peers_of(z_session_loan(&held)),
                0,
                "a task withdrawn before it ran opened no link"
            );
            assert_eq!(
                peers_of(z_session_loan(&second)),
                0,
                "and nothing dialled its peer"
            );
            close_and_drop(&mut held);

            close_and_drop(&mut first);
            close_and_drop(&mut second);
        }
    }

    #[test]
    fn the_first_run_opens_the_held_links_and_carries_what_was_declared_before_it() {
        let _program = crate::programs::admit();
        let locator = locator_of(free_port());
        // SAFETY: as above; the session outlives the runner thread, which is joined before it
        // drops.
        unsafe {
            let mut listener = listener_on(&locator);
            let (rc, mut dialer) = dial_without_task(&locator, c"at-first-run", &[]);
            assert_eq!(rc, Z_OK);
            let loaned = Loaned(z_session_loan(&dialer));
            assert_eq!(peers_of(loaned.get()), 0, "the open dialled nothing");

            // Declared before any link: the first run's replay carries it.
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

            assert_eq!(zext_session_task_arm(loaned.get(), 0), Z_OK);
            let runner = std::thread::spawn(move || zext_session_task_run(loaned.get(), 0));
            let deadline = Instant::now() + Duration::from_secs(10);
            while seen.samples.load(Ordering::SeqCst) == 0 {
                assert!(
                    Instant::now() < deadline,
                    "the first run brought up no link that carried the subscriber"
                );
                put_once(&listener);
                std::thread::sleep(Duration::from_millis(20));
            }
            assert_eq!(peers_of(loaned.get()), 1, "the first run dialled its peer");

            z_close(z_session_loan_mut(&mut dialer), std::ptr::null());
            assert_eq!(runner.join().expect("the runner returned"), Z_OK);
            wz_capi_pico::z_undeclare_subscriber(wz_capi_pico::z_subscriber_move(&mut subscriber));
            z_session_drop(z_session_move(&mut dialer));
            close_and_drop(&mut listener);
        }
    }

    /// The library's task opens the links on its own thread, whether the program starts it or the
    /// open does. Turned red by a start that opens none.
    #[test]
    fn the_library_task_opens_the_held_links() {
        let _program = crate::programs::admit();
        for starts_task in [false, true] {
            let locator = locator_of(free_port());
            // SAFETY: as above.
            unsafe {
                let mut listener = listener_on(&locator);
                let (rc, mut dialer) = dial(&locator, c"at-first-run", &[], starts_task);
                assert_eq!(rc, Z_OK);
                if !starts_task {
                    assert_eq!(
                        peers_of(z_session_loan(&dialer)),
                        0,
                        "the open dialled nothing"
                    );
                    assert_eq!(
                        zp_start_read_task(z_session_loan_mut(&mut dialer), std::ptr::null()),
                        Z_OK
                    );
                }
                await_a_peer(z_session_loan(&dialer), "a link of the library's task");
                assert_eq!(
                    zp_start_read_task(z_session_loan_mut(&mut dialer), std::ptr::null()),
                    Z_OK,
                    "a second start changes nothing"
                );
                #[cfg(feature = "session-state")]
                assert_eq!(
                    state_of(z_session_loan(&dialer)).1,
                    Z_OK,
                    "an opening that came up failed nowhere"
                );
                close_and_drop(&mut dialer);
                close_and_drop(&mut listener);
            }
        }
    }

    /// A session the application drives opens its links by its own steps. Turned red by an open
    /// that dials for such a session whatever the policy says, or by steps that open none. The
    /// CONTROL is `at-open`, whose open begins the dial.
    #[test]
    fn the_programs_steps_open_the_held_links() {
        let _program = crate::programs::admit();
        for (activation, begun) in [(c"at-open", true), (c"at-first-run", false)] {
            // Its connect is taken by the port whether or not anything reads it.
            let port = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
            port.set_nonblocking(true).unwrap();
            let locator = locator_of(port.local_addr().unwrap().port());
            // SAFETY: as above.
            unsafe {
                let mut cfg = peer_config(Z_CONFIG_CONNECT_KEY, &locator, &[]);
                assert_eq!(
                    zext_config_set_drive(z_config_loan_mut(&mut cfg), ZEXT_DRIVE_APPLICATION),
                    Z_OK
                );
                let (rc, mut driven) = open_activated(cfg, activation, false);
                assert_eq!(rc, Z_OK, "{activation:?}");
                if begun {
                    until("the open's dial", || port.accept().ok());
                } else {
                    assert!(port.accept().is_err(), "the open dialled");
                    assert_eq!(
                        zext_session_step(z_session_loan(&driven), 0, std::ptr::null_mut()),
                        Z_OK
                    );
                    until("the first step's dial", || port.accept().ok());
                }
                close_and_drop(&mut driven);
            }
        }
    }

    /// Links that do not come up close the session, whoever steps it, and its state says what the
    /// open would have answered: the program's run answers it too, and the start of the library's
    /// task, which waits for no link, answers that it started. Turned red by a refusal
    /// told nowhere, or by an open that waits for the links. The CONTROL is `at-open`, whose open
    /// answers the refusal.
    #[cfg(feature = "unstable-api")]
    #[test]
    fn links_that_do_not_come_up_close_the_session_and_say_why() {
        use wz_capi_pico::Z_CONFIG_CONNECT_TIMEOUT_KEY;
        let _program = crate::programs::admit();
        // Nobody listens there, and the open tries once.
        let nobody = locator_of(free_port());
        let once: &[(u8, &CStr)] = &[(Z_CONFIG_CONNECT_TIMEOUT_KEY, c"0")];
        // SAFETY: as above.
        unsafe {
            for starts_task in [false, true] {
                let (refused, mut opened) = dial(&nobody, c"at-open", once, starts_task);
                assert_ne!(refused, Z_OK, "CONTROL: the open reached nobody");
                z_session_drop(z_session_move(&mut opened));
            }
            let (refused, mut opened) = dial_without_task(&nobody, c"at-open", once);
            z_session_drop(z_session_move(&mut opened));

            // The program's run.
            let (rc, mut run) = dial_without_task(&nobody, c"at-first-run", once);
            assert_eq!(rc, Z_OK, "an open whose links wait opens");
            #[cfg(feature = "session-state")]
            assert_eq!(
                state_of(z_session_loan(&run)),
                (wz_capi_pico::session_state::ZEXT_SESSION_STARTING, Z_OK),
                "not stepped yet"
            );
            assert_eq!(zext_session_task_arm(z_session_loan(&run), 0), Z_OK);
            assert_eq!(
                zext_session_task_run(z_session_loan(&run), 0),
                refused,
                "the run answers as the open would have"
            );
            assert_eq!(
                zext_session_task_arm(z_session_loan(&run), 0),
                Z_ERR_SESSION_CLOSED,
                "the run closed the session"
            );
            assert_eq!(put_once(&run), Z_ERR_SESSION_CLOSED, "a put on it");
            #[cfg(feature = "session-state")]
            assert_eq!(state_of(z_session_loan(&run)).1, refused);
            z_session_drop(z_session_move(&mut run));

            // The library's task, started by the program and by the open.
            for starts_task in [false, true] {
                let (rc, mut started) = dial(&nobody, c"at-first-run", once, starts_task);
                assert_eq!(rc, Z_OK, "the open waits for no link");
                if !starts_task {
                    assert_eq!(
                        zp_start_read_task(z_session_loan_mut(&mut started), std::ptr::null()),
                        Z_OK,
                        "the start waits for no link"
                    );
                }
                await_closed(
                    z_session_loan(&started),
                    "the close of a session whose links did not come up",
                );
                #[cfg(feature = "session-state")]
                assert_eq!(state_of(z_session_loan(&started)).1, refused);
                z_session_drop(z_session_move(&mut started));
            }
        }
    }
}

/// A session `zext_open` leaves prepared (`ZEXT_OPEN_START_LATER`), started by
/// `zext_session_start`: nothing dialled before the start, no read task started or run before it,
/// what was declared before it carried by the link it opens, and a second start refused.
///
/// RED reproduction: with an open that reads no `start` member, the prepared session dials its
/// peer in its open and the first assertion on its peers fails.
#[cfg(feature = "open-declared")]
mod start_later {
    use super::*;
    use wz_capi_pico::open_declared::{
        zext_open, zext_open_options_t, zext_session_start, ZEXT_OPEN_START_LATER,
    };
    use wz_capi_pico::result::ZEXT_ERR_SESSION_NOT_STARTED;
    use wz_capi_pico::zid::{z_closure_zid, z_closure_zid_move, z_id_t, z_info_peers_zid};
    use wz_capi_pico::Z_CONFIG_MODE_KEY;

    unsafe extern "C" fn count_zid(_id: *const z_id_t, context: *mut c_void) {
        (*(context as *const AtomicUsize)).fetch_add(1, Ordering::SeqCst);
    }

    /// How many nodes `session` holds a link to (`z_info_peers_zid`).
    unsafe fn peers_of(session: *const z_loaned_session_t) -> usize {
        let seen = AtomicUsize::new(0);
        let mut closure = std::mem::zeroed();
        assert_eq!(
            z_closure_zid(
                &mut closure,
                Some(count_zid),
                None,
                &seen as *const AtomicUsize as *mut c_void,
            ),
            Z_OK
        );
        let _ = z_info_peers_zid(session, z_closure_zid_move(&mut closure));
        seen.load(Ordering::SeqCst)
    }

    /// A peer of one locator under `key`.
    unsafe fn peer_config(key: u8, locator: &CStr) -> z_owned_config_t {
        let mut cfg = config_of(key, locator);
        assert_eq!(
            zp_config_insert(
                z_config_loan_mut(&mut cfg),
                Z_CONFIG_MODE_KEY,
                c"peer".as_ptr()
            ),
            Z_OK
        );
        cfg
    }

    /// A peer dialling `locator` opened prepared, its read task asked to start with the open
    /// where `with_task` says.
    unsafe fn prepared_dialler(locator: &CStr, with_task: bool) -> z_owned_session_t {
        prepared(Z_CONFIG_CONNECT_KEY, locator, with_task)
    }

    /// A peer of `locator` under `key` opened prepared, its read task asked to start with the
    /// open where `with_task` says.
    unsafe fn prepared(key: u8, locator: &CStr, with_task: bool) -> z_owned_session_t {
        let mut options: z_open_options_t = std::mem::zeroed();
        z_open_options_default(&mut options);
        options.auto_start_read_task = with_task;
        let ext = zext_open_options_t {
            struct_size: std::mem::size_of::<zext_open_options_t>(),
            declarations: std::ptr::null_mut(),
            count: 0,
            start: ZEXT_OPEN_START_LATER,
            reserved: [0; core::mem::size_of::<usize>() - 4],
        };
        let mut session: z_owned_session_t = std::mem::zeroed();
        let cfg = &mut peer_config(key, locator);
        assert_eq!(
            zext_open(&mut session, z_config_move(cfg), &options, &ext),
            Z_OK,
            "a prepared session opens"
        );
        session
    }

    unsafe fn close_and_drop(session: &mut z_owned_session_t) {
        z_close(z_session_loan_mut(session), std::ptr::null());
        z_session_drop(z_session_move(session));
    }

    /// The prepared session dials nothing, its library task is refused before the start, a
    /// subscriber declared meanwhile hears its peer once the start has opened the link and
    /// started the task its open asked for, and a second start is refused. The CONTROL is the
    /// count of the listener's peers, which the start alone moves. Turned red by an open that
    /// dials a prepared session, a start that opens no link, or one that starts no task.
    #[test]
    fn a_start_opens_the_links_and_the_task_and_carries_what_was_declared() {
        let _program = crate::programs::admit();
        let locator = std::ffi::CString::new(format!("tcp/127.0.0.1:{}", free_port())).unwrap();
        // SAFETY: each call is handed what the C API asks of it, as a C program hands it.
        unsafe {
            let mut listener = open_without_task(Z_CONFIG_LISTEN_KEY, &locator);
            assert_eq!(
                zp_start_read_task(z_session_loan_mut(&mut listener), std::ptr::null()),
                Z_OK
            );
            let mut dialler = prepared_dialler(&locator, true);
            std::thread::sleep(Duration::from_millis(200));
            assert_eq!(
                peers_of(z_session_loan(&dialler)),
                0,
                "the open dialled nothing"
            );
            assert_eq!(
                peers_of(z_session_loan(&listener)),
                0,
                "CONTROL: nothing reached the listener"
            );
            assert_eq!(
                zp_start_read_task(z_session_loan_mut(&mut dialler), std::ptr::null()),
                ZEXT_ERR_SESSION_NOT_STARTED,
                "no read task before the start"
            );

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
                    z_session_loan(&dialler),
                    &mut subscriber,
                    z_view_keyexpr_loan(&ke),
                    wz_capi_pico::z_closure_sample_move(&mut closure),
                    std::ptr::null(),
                ),
                Z_OK,
                "a prepared session takes a declaration"
            );

            assert_eq!(zext_session_start(z_session_loan(&dialler)), Z_OK);
            assert_eq!(
                peers_of(z_session_loan(&dialler)),
                1,
                "the start returned with the link up"
            );
            let deadline = Instant::now() + Duration::from_secs(10);
            while seen.samples.load(Ordering::SeqCst) == 0 {
                assert!(
                    Instant::now() < deadline,
                    "the started task heard nothing on the subscriber declared before the start"
                );
                put_once(&listener);
                std::thread::sleep(Duration::from_millis(20));
            }
            assert_eq!(
                zext_session_start(z_session_loan(&dialler)),
                Z_EINVAL,
                "a second start changes nothing"
            );

            wz_capi_pico::z_undeclare_subscriber(wz_capi_pico::z_subscriber_move(&mut subscriber));
            close_and_drop(&mut dialler);
            close_and_drop(&mut listener);
        }
    }

    /// A task of the program's armed on a prepared session is refused its run before the start
    /// and stays armed: the run after the start reads the session. Turned red by a run that reads
    /// a session before its start, or a refusal that withdraws the task.
    #[test]
    fn a_task_armed_before_the_start_runs_after_it() {
        let _program = crate::programs::admit();
        let locator = std::ffi::CString::new(format!("tcp/127.0.0.1:{}", free_port())).unwrap();
        // SAFETY: as above; the session outlives the runner thread, which is joined before it
        // drops.
        unsafe {
            let mut listener = open_without_task(Z_CONFIG_LISTEN_KEY, &locator);
            assert_eq!(
                zp_start_read_task(z_session_loan_mut(&mut listener), std::ptr::null()),
                Z_OK
            );
            let mut dialler = prepared_dialler(&locator, false);
            let loaned = Loaned(z_session_loan(&dialler));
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
            assert_eq!(zext_session_task_arm(loaned.get(), 0), Z_OK);
            assert_eq!(
                zext_session_task_run(loaned.get(), 0),
                ZEXT_ERR_SESSION_NOT_STARTED,
                "no run before the start"
            );
            assert_eq!(zext_session_start(loaned.get()), Z_OK);
            assert_eq!(peers_of(loaned.get()), 1, "the start opened the link");
            let runner = std::thread::spawn(move || zext_session_task_run(loaned.get(), 0));
            let deadline = Instant::now() + Duration::from_secs(10);
            while seen.samples.load(Ordering::SeqCst) == 0 {
                assert!(
                    Instant::now() < deadline,
                    "the task armed before the start read nothing after it"
                );
                put_once(&listener);
                std::thread::sleep(Duration::from_millis(20));
            }
            z_close(z_session_loan_mut(&mut dialler), std::ptr::null());
            assert_eq!(runner.join().expect("the runner returned"), Z_OK);
            wz_capi_pico::z_undeclare_subscriber(wz_capi_pico::z_subscriber_move(&mut subscriber));
            z_session_drop(z_session_move(&mut dialler));
            close_and_drop(&mut listener);
        }
    }

    /// Two threads that come first to a prepared session, at once, find one session: both read the
    /// one identity, and of two starts at once one alone comes to the session's port, which the
    /// test holds, and is refused it; the other finds the session started, or closed by that
    /// refusal. Turned red by a start that does not take the session's hold once
    /// (`Session::start_held_links`), where each start comes to the port.
    #[test]
    fn two_threads_first_at_a_prepared_session_find_one_session() {
        use wz_capi_pico::result::Z_ERR_TRANSPORT_OPEN_FAILED;
        use wz_capi_pico::zid::z_info_zid;
        let _program = crate::programs::admit();
        const ROUNDS: usize = 16;

        let (_held, locator) = a_held_port();
        for round in 0..ROUNDS {
            // SAFETY: each call is handed what the C API asks of it, as a C program hands it; the
            // session outlives the threads, which the scope joins.
            unsafe {
                let mut listener = prepared(Z_CONFIG_LISTEN_KEY, &locator, false);
                let loaned = Loaned(z_session_loan(&listener));
                let gate = std::sync::Barrier::new(2);
                let come = |loaned: Loaned| {
                    gate.wait();
                    let id = z_info_zid(loaned.get());
                    gate.wait();
                    (id.id, zext_session_start(loaned.get()))
                };
                let (one, other) = std::thread::scope(|scope| {
                    let other = scope.spawn(move || come(loaned));
                    let one = come(loaned);
                    (one, other.join().expect("the second door returned"))
                });
                assert_ne!(one.0, [0; 16], "round {round}: a session with an identity");
                assert_eq!(one.0, other.0, "round {round}: one session");
                let (came, found) = if one.1 == Z_ERR_TRANSPORT_OPEN_FAILED {
                    (one.1, other.1)
                } else {
                    (other.1, one.1)
                };
                assert_eq!(
                    came, Z_ERR_TRANSPORT_OPEN_FAILED,
                    "round {round}: a start came to the port"
                );
                assert!(
                    [Z_EINVAL, Z_ERR_SESSION_CLOSED].contains(&found),
                    "round {round}: one start alone came to it, the other answered {found}"
                );
                close_and_drop(&mut listener);
            }
        }
    }

    /// A listener on a port of the host's choosing, held by the test, and the locator that names
    /// it: what a session that comes to its port is refused.
    fn a_held_port() -> (std::net::TcpListener, std::ffi::CString) {
        let held = std::net::TcpListener::bind("127.0.0.1:0").expect("the test holds a port");
        let at = held.local_addr().expect("the held port");
        let locator = std::ffi::CString::new(format!("tcp/{at}")).unwrap();
        (held, locator)
    }

    /// A prepared session no door came to is closed as any other, a start of it after that is
    /// refused as a closed session's, and one dropped with no close goes too, neither having come
    /// to its port, which the test holds. The CONTROL is a start on that port, refused it. Turned
    /// red by a close that leaves a prepared session to be started, or an open that binds.
    #[test]
    fn a_prepared_session_no_door_came_to_is_closed_and_dropped() {
        let _program = crate::programs::admit();
        let (_held, locator) = a_held_port();
        // SAFETY: each call is handed what the C API asks of it, as a C program hands it.
        unsafe {
            let mut closed = prepared(Z_CONFIG_LISTEN_KEY, &locator, true);
            assert_eq!(
                z_close(z_session_loan_mut(&mut closed), std::ptr::null()),
                Z_OK
            );
            assert_eq!(
                zext_session_start(z_session_loan(&closed)),
                Z_ERR_SESSION_CLOSED,
                "a closed session is not started"
            );
            z_session_drop(z_session_move(&mut closed));
            let mut dropped = prepared(Z_CONFIG_LISTEN_KEY, &locator, true);
            z_session_drop(z_session_move(&mut dropped));
            let mut refused = prepared(Z_CONFIG_LISTEN_KEY, &locator, false);
            assert_eq!(
                zext_session_start(z_session_loan(&refused)),
                wz_capi_pico::result::Z_ERR_TRANSPORT_OPEN_FAILED,
                "CONTROL: a start comes to the port, which is held"
            );
            close_and_drop(&mut refused);
        }
    }

    /// A prepared session that listens binds no port before its start, and its start binds it.
    /// The CONTROL is the bind made after the start, refused while the session holds the port.
    /// Turned red by an open that binds the ports of a prepared session (`core.open_ports` run
    /// before `Session::start_held_links`).
    #[test]
    fn a_prepared_listener_binds_no_port_until_its_start() {
        let _program = crate::programs::admit();
        let port = free_port();
        let locator = std::ffi::CString::new(format!("tcp/127.0.0.1:{port}")).unwrap();
        // SAFETY: each call is handed what the C API asks of it, as a C program hands it.
        unsafe {
            let mut listener = prepared(Z_CONFIG_LISTEN_KEY, &locator, false);
            let before = std::net::TcpListener::bind(("127.0.0.1", port));
            assert!(
                before.is_ok(),
                "the prepared session bound its port before its start: {before:?}"
            );
            drop(before);
            assert_eq!(zext_session_start(z_session_loan(&listener)), Z_OK);
            assert!(
                std::net::TcpListener::bind(("127.0.0.1", port)).is_err(),
                "CONTROL: the start bound the session's port"
            );
            close_and_drop(&mut listener);
        }
    }

    /// A prepared session in a multicast group joins nothing before its start: the group's port
    /// is free until the start binds it. The group is on the loopback interface, which needs a
    /// multicast route on the host, as every group test of the host's sockets does. The CONTROL
    /// is the bind made after the start, refused while the session holds the group's port.
    /// Turned red by an open that joins the groups of a prepared session.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_prepared_group_member_joins_no_group_until_its_start() {
        use std::net::{Ipv4Addr, UdpSocket};
        let _program = crate::programs::admit();
        let port = free_port();
        let locator = std::ffi::CString::new(format!("udp/224.0.0.123:{port}#iface=lo")).unwrap();
        // SAFETY: as above.
        unsafe {
            let mut member = prepared(Z_CONFIG_LISTEN_KEY, &locator, false);
            let before = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, port));
            assert!(
                before.is_ok(),
                "the prepared session took its group's port before its start: {before:?}"
            );
            drop(before);
            assert_eq!(zext_session_start(z_session_loan(&member)), Z_OK);
            assert!(
                UdpSocket::bind((Ipv4Addr::UNSPECIFIED, port)).is_err(),
                "CONTROL: the start joined the group on its port"
            );
            close_and_drop(&mut member);
        }
    }

    /// A put, a delete, a publisher's put and a get on a prepared session are refused
    /// `ZEXT_ERR_SESSION_NOT_STARTED` before its start, and a put is taken once it started. The
    /// CONTROL is the same put after the start, `Z_OK`. Turned red by a door that reads no start
    /// (`life_refusal`), where a prepared session answers a write `Z_OK` with nothing sent.
    #[test]
    fn a_write_before_the_start_is_refused() {
        use wz_capi_pico::{
            z_declare_publisher, z_delete, z_owned_publisher_t, z_publisher_loan, z_publisher_move,
            z_publisher_put, z_undeclare_publisher,
        };
        let _program = crate::programs::admit();
        let locator = std::ffi::CString::new(format!("tcp/127.0.0.1:{}", free_port())).unwrap();
        // SAFETY: each call is handed what the C API asks of it, as a C program hands it.
        unsafe {
            let mut listener = open_without_task(Z_CONFIG_LISTEN_KEY, &locator);
            assert_eq!(
                zp_start_read_task(z_session_loan_mut(&mut listener), std::ptr::null()),
                Z_OK
            );
            let mut dialler = prepared_dialler(&locator, true);
            let mut ke: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut ke, c"task/a".as_ptr()), Z_OK);
            let put = |session: &z_owned_session_t| {
                let mut payload = std::mem::zeroed();
                assert_eq!(z_bytes_copy_from_str(&mut payload, c"run".as_ptr()), Z_OK);
                z_put(
                    z_session_loan(session),
                    z_view_keyexpr_loan(&ke),
                    wz_capi_pico::z_bytes_move(&mut payload),
                    std::ptr::null(),
                )
            };
            assert_eq!(
                put(&dialler),
                ZEXT_ERR_SESSION_NOT_STARTED,
                "a put before the start"
            );
            assert_eq!(
                z_delete(
                    z_session_loan(&dialler),
                    z_view_keyexpr_loan(&ke),
                    std::ptr::null()
                ),
                ZEXT_ERR_SESSION_NOT_STARTED,
                "a delete before the start"
            );
            let mut publisher: z_owned_publisher_t = std::mem::zeroed();
            assert_eq!(
                z_declare_publisher(
                    z_session_loan(&dialler),
                    &mut publisher,
                    z_view_keyexpr_loan(&ke),
                    std::ptr::null(),
                ),
                Z_OK,
                "a prepared session takes a publisher's declaration"
            );
            let mut payload = std::mem::zeroed();
            assert_eq!(z_bytes_copy_from_str(&mut payload, c"run".as_ptr()), Z_OK);
            assert_eq!(
                z_publisher_put(
                    z_publisher_loan(&publisher),
                    wz_capi_pico::z_bytes_move(&mut payload),
                    std::ptr::null()
                ),
                ZEXT_ERR_SESSION_NOT_STARTED,
                "a publisher's put before the start"
            );
            #[cfg(feature = "query")]
            {
                use wz_capi_pico::{
                    z_closure_reply, z_closure_reply_move, z_get, z_get_options_default,
                    z_get_options_t, z_loaned_reply_t,
                };
                unsafe extern "C" fn no_reply(_: *mut z_loaned_reply_t, _: *mut c_void) {}
                let mut closure = std::mem::zeroed();
                assert_eq!(
                    z_closure_reply(&mut closure, Some(no_reply), None, std::ptr::null_mut()),
                    Z_OK
                );
                let mut options: z_get_options_t = std::mem::zeroed();
                z_get_options_default(&mut options);
                assert_eq!(
                    z_get(
                        z_session_loan(&dialler),
                        z_view_keyexpr_loan(&ke),
                        std::ptr::null(),
                        z_closure_reply_move(&mut closure),
                        &mut options,
                    ),
                    ZEXT_ERR_SESSION_NOT_STARTED,
                    "a get before the start"
                );
            }

            assert_eq!(zext_session_start(z_session_loan(&dialler)), Z_OK);
            assert_eq!(put(&dialler), Z_OK, "CONTROL: a put after the start");

            z_undeclare_publisher(z_publisher_move(&mut publisher));
            close_and_drop(&mut dialler);
            close_and_drop(&mut listener);
        }
    }
}
