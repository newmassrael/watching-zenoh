// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A step of a session made while another thread's step reads it, and one made from inside a
//! callback that read runs, in a session of one reader (the multi-threaded build without
//! `concurrent-reads`): each reads nothing, hands no sample out on its own thread and answers
//! `Z_OK` at once with its report written. A release build lends the reader's rows under its seat
//! and takes no lock of them, so the step beside the read is what it must keep out; the test is run
//! in that build as well (`--release`).
//!
//! The sessions run over the streams of the program's transport (`crate::streams`), so no socket
//! is opened; the dialler is stepped by the test's threads, and the listener by its read task.
//! The thread the test starts beside the read is its subject.

#![cfg(feature = "link-tcp")]
#![cfg(all(
    feature = "session-step",
    feature = "peer",
    feature = "multi-thread",
    feature = "app-transport",
    feature = "time-base",
    feature = "config-drive",
    not(feature = "concurrent-reads")
))]

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::ThreadId;
use std::time::Duration;

use wz_capi_pico::session_step::{zext_session_step, zext_session_step_report_t};
use wz_capi_pico::{
    z_bytes_copy_from_str, z_bytes_move, z_close, z_closure_sample, z_closure_sample_move,
    z_config_default, z_config_loan_mut, z_config_move, z_declare_subscriber, z_loaned_sample_t,
    z_loaned_session_t, z_open, z_open_options_default, z_open_options_t, z_owned_config_t,
    z_owned_session_t, z_owned_subscriber_t, z_put, z_session_drop, z_session_loan,
    z_session_loan_mut, z_session_move, z_subscriber_move, z_undeclare_subscriber,
    z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t, zp_config_insert, ZResult,
    Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY, Z_OK,
};

use crate::streams::Streams;

/// How long the step beside the read is waited for before the test fails rather than hangs: a
/// stall guard alone.
const STALL: Duration = Duration::from_secs(10);

/// The bound of the step beside the read: past [`STALL`], so a step that waited for input, or
/// for the read to end, instead of answering at once is a stall.
const BESIDE_BOUND_MS: u32 = 60_000;

/// The most a step of the dialler waits for its input, and how many such steps a wait takes
/// before it stalled.
const STEP_MS: u32 = 20;
const STEPS: usize = 500;

/// The links the dialler has up, written into a report the door was handed with another count.
const UP: u16 = 1;
const NOT_WRITTEN: u16 = 9;

/// A loaned session handed to another thread, as a C program hands its pointer.
#[derive(Clone, Copy)]
struct Loaned(*const z_loaned_session_t);
// SAFETY: the session outlives every thread the test hands it to, and its doors take it from any
// thread of a multi-threaded build.
unsafe impl Send for Loaned {}
// SAFETY: as `Send`: the pointer is only handed to the doors, which take it from any thread.
unsafe impl Sync for Loaned {}

impl Loaned {
    fn get(self) -> *const z_loaned_session_t {
        self.0
    }
}

/// What the two refused steps answered: the code and the links up of each report, the one beside
/// none where it did not answer within [`STALL`].
#[derive(Debug)]
struct Answers {
    inside: (ZResult, u16),
    beside: Option<(ZResult, u16)>,
}

/// What the dialler's subscriber saw, and the steps it makes once armed.
struct Probe {
    stepper: ThreadId,
    session: Loaned,
    on_stepper: AtomicUsize,
    elsewhere: AtomicUsize,
    armed: AtomicBool,
    answers: Mutex<Option<Answers>>,
}

unsafe fn step(session: Loaned, most_ms: u32) -> (ZResult, u16) {
    let mut report = zext_session_step_report_t {
        faces_up: NOT_WRITTEN,
        ..Default::default()
    };
    let code = zext_session_step(session.get(), most_ms, &mut report);
    (code, report.faces_up)
}

unsafe extern "C" fn on_sample(_sample: *const z_loaned_sample_t, ctx: *mut c_void) {
    let probe = &*(ctx as *const Probe);
    if std::thread::current().id() == probe.stepper {
        probe.on_stepper.fetch_add(1, Ordering::SeqCst);
    } else {
        probe.elsewhere.fetch_add(1, Ordering::SeqCst);
    }
    if !probe.armed.swap(false, Ordering::SeqCst) {
        return;
    }
    let inside = step(probe.session, 0);
    let (told, answer) = mpsc::channel();
    let session = probe.session;
    std::thread::spawn(move || {
        let _ = told.send(step(session, BESIDE_BOUND_MS));
    });
    // The read stays in this callback until the step beside it answered.
    let beside = answer.recv_timeout(STALL).ok();
    if let Ok(mut answers) = probe.answers.lock() {
        *answers = Some(Answers { inside, beside });
    }
}

unsafe extern "C" fn on_drop(ctx: *mut c_void) {
    drop(Arc::from_raw(ctx as *const Probe));
}

/// A config of the listener or the dialler of `streams`, under `key`.
unsafe fn config_of(streams: &Arc<Streams>, key: u8) -> z_owned_config_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    streams.carry(&mut cfg);
    assert_eq!(
        zp_config_insert(z_config_loan_mut(&mut cfg), key, Streams::LOCATOR.as_ptr()),
        Z_OK
    );
    cfg
}

unsafe fn put_once(session: &z_owned_session_t) {
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut ke, c"beside/a".as_ptr()), Z_OK);
    let mut payload = std::mem::zeroed();
    assert_eq!(z_bytes_copy_from_str(&mut payload, c"read".as_ptr()), Z_OK);
    let _ = z_put(
        z_session_loan(session),
        z_view_keyexpr_loan(&ke),
        z_bytes_move(&mut payload),
        std::ptr::null(),
    );
}

/// Step `session` on this thread until `done`, each step waiting at most [`STEP_MS`] for input;
/// past [`STEPS`] steps it stalled.
unsafe fn steps_until(session: Loaned, what: &str, mut done: impl FnMut() -> bool) {
    for _ in 0..STEPS {
        if done() {
            return;
        }
        assert_eq!(
            step(session, STEP_MS).0,
            Z_OK,
            "a step of the session alone"
        );
    }
    assert!(done(), "STALL: {what}, {STEPS} steps on");
}

/// A step made beside the read of another thread, and one made inside that read's callback, read
/// nothing and answer `Z_OK` at once, their reports written; no sample is handed out on the
/// thread beside. CONTROL: once no read is under way, a step on that other thread reads and hands
/// a sample out there. Turned red by a step beside a read that reads the rows the read holds (a
/// release build whose slot is lent to both), one that waits for the read or its bound, or one
/// answered with an error (`StepRefused::ReadUnderWay` given its own code at the door).
#[test]
fn a_step_beside_a_read_reads_nothing_and_answers_at_once() {
    let _program = crate::programs::admit();
    let streams = Streams::new();
    // SAFETY: each call is handed what the C API asks of it, as a C program hands it; every
    // thread the test starts has ended before the sessions drop, and the streams outlive them.
    unsafe {
        let mut listener: z_owned_session_t = std::mem::zeroed();
        let cfg = &mut config_of(&streams, Z_CONFIG_LISTEN_KEY);
        assert_eq!(
            z_open(&mut listener, z_config_move(cfg), std::ptr::null()),
            Z_OK
        );
        let mut options: z_open_options_t = std::mem::zeroed();
        z_open_options_default(&mut options);
        options.auto_start_read_task = false;
        let mut dialler: z_owned_session_t = std::mem::zeroed();
        let cfg = &mut config_of(&streams, Z_CONFIG_CONNECT_KEY);
        assert_eq!(z_open(&mut dialler, z_config_move(cfg), &options), Z_OK);
        let loaned = Loaned(z_session_loan(&dialler));

        let probe = Arc::new(Probe {
            stepper: std::thread::current().id(),
            session: loaned,
            on_stepper: AtomicUsize::new(0),
            elsewhere: AtomicUsize::new(0),
            armed: AtomicBool::new(false),
            answers: Mutex::new(None),
        });
        let mut closure = std::mem::zeroed();
        assert_eq!(
            z_closure_sample(
                &mut closure,
                Some(on_sample),
                Some(on_drop),
                Arc::into_raw(probe.clone()) as *mut c_void
            ),
            Z_OK
        );
        let mut ke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(
            z_view_keyexpr_from_str(&mut ke, c"beside/**".as_ptr()),
            Z_OK
        );
        let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
        assert_eq!(
            z_declare_subscriber(
                loaned.get(),
                &mut subscriber,
                z_view_keyexpr_loan(&ke),
                z_closure_sample_move(&mut closure),
                std::ptr::null(),
            ),
            Z_OK
        );

        steps_until(loaned, "the listener's first sample", || {
            if probe.on_stepper.load(Ordering::SeqCst) == 0 {
                put_once(&listener);
            }
            probe.on_stepper.load(Ordering::SeqCst) > 0
        });

        let before = probe.on_stepper.load(Ordering::SeqCst);
        probe.armed.store(true, Ordering::SeqCst);
        put_once(&listener);
        put_once(&listener);
        steps_until(loaned, "both samples and the answers beside them", || {
            probe.on_stepper.load(Ordering::SeqCst) >= before + 2
                && probe.answers.lock().unwrap().is_some()
        });
        let answers = probe.answers.lock().unwrap().take().unwrap();
        assert_eq!(answers.inside, (Z_OK, UP), "a step inside the callback");
        assert_eq!(
            answers.beside,
            Some((Z_OK, UP)),
            "a step beside the read answers at once, within {STALL:?} of a bound of \
             {BESIDE_BOUND_MS} ms"
        );
        assert_eq!(
            probe.elsewhere.load(Ordering::SeqCst),
            0,
            "a step beside the read handed a sample out"
        );

        put_once(&listener);
        let control = std::thread::spawn({
            let probe = probe.clone();
            move || {
                steps_until(loaned, "a sample on the thread beside", || {
                    probe.elsewhere.load(Ordering::SeqCst) > 0
                })
            }
        });
        control
            .join()
            .expect("CONTROL: a step on another thread reads");

        assert_eq!(
            z_undeclare_subscriber(z_subscriber_move(&mut subscriber)),
            Z_OK
        );
        z_close(z_session_loan_mut(&mut dialler), std::ptr::null());
        z_session_drop(z_session_move(&mut dialler));
        z_close(z_session_loan_mut(&mut listener), std::ptr::null());
        z_session_drop(z_session_move(&mut listener));
    }
}
