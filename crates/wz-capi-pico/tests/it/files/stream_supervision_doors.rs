// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! Reception supervision per stream through the `zext_stream_supervisor_*` doors, driven as a C
//! program drives them, on a model time base the program makes.
//!
//! The rules themselves (the edge, the re-basing, the start delay, the absent senders, the ceiling)
//! are the unit tests of `wz-session-core`'s `stream_supervisor`. What those cannot show is the
//! part a C program relies on: that the table lives in the program's storage, that the time base it
//! gives is the one judged by, that each loss reaches its closure once with the stream's number and
//! sender, that a refusal comes back as the code the header names, and that a task the library runs
//! polls on its own.

#![cfg(feature = "e2e-supervision")]

use std::ffi::c_void;
#[cfg(all(feature = "multi-thread", feature = "time-base", feature = "model"))]
use std::sync::atomic::{AtomicI8, AtomicPtr};
#[cfg(feature = "time-base")]
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

use wz_capi_pico::closures::{
    zext_closure_stream_loss, zext_closure_stream_loss_move, zext_owned_closure_stream_loss_t,
    zext_stream_loss_t as LossEvent,
};
#[cfg(all(feature = "multi-thread", feature = "time-base", feature = "model"))]
use wz_capi_pico::result::Z_ERR_GENERIC;
use wz_capi_pico::result::{Z_EINVAL, Z_ERR_NULL, Z_ERR_OVERFLOW, Z_OK};
use wz_capi_pico::stream_supervision::*;
#[cfg(feature = "time-base")]
use wz_capi_pico::time_base::{
    zext_owned_time_base_t, zext_time_base_drop, zext_time_base_loan, zext_time_base_move,
    zext_time_base_new_in, zext_time_base_storage_size, zext_time_base_t,
};
#[cfg(feature = "time-base")]
use wz_host_test_support::program_storage::ProgramStorage;

/// The program's model time: the milliseconds it sets, which its time base hands the library as
/// nanoseconds.
#[cfg(feature = "time-base")]
struct ModelClock {
    now: AtomicU32,
}

#[cfg(feature = "time-base")]
impl ModelClock {
    fn at(now: u32) -> Self {
        Self {
            now: AtomicU32::new(now),
        }
    }

    fn set(&self, now: u32) {
        self.now.store(now, Ordering::SeqCst);
    }
}

#[cfg(feature = "time-base")]
unsafe extern "C" fn read_ns(context: *mut c_void) -> u64 {
    let clock = &*(context as *const ModelClock);
    u64::from(clock.now.load(Ordering::SeqCst)) * 1_000_000
}

/// One loss as the callback saw it, owned.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Seen {
    stream: u32,
    sender: u32,
    errors: u8,
    node_errors: u8,
    value: Option<Vec<u8>>,
}

#[derive(Default)]
struct Losses {
    seen: Mutex<Vec<Seen>>,
    /// The supervisor whose task the closure asks to stop, or to start, once two periods of the task
    /// have passed in it, and what it was answered (`Z_OK` while it asked for nothing).
    #[cfg(all(feature = "multi-thread", feature = "time-base", feature = "model"))]
    stops: AtomicPtr<zext_loaned_stream_supervisor_t>,
    #[cfg(all(feature = "multi-thread", feature = "time-base", feature = "model"))]
    starts: AtomicPtr<zext_loaned_stream_supervisor_t>,
    #[cfg(all(feature = "multi-thread", feature = "time-base", feature = "model"))]
    answered: AtomicI8,
}

impl Losses {
    fn take(&self) -> Vec<Seen> {
        std::mem::take(&mut *self.seen.lock().unwrap())
    }
}

unsafe extern "C" fn on_loss(loss: *const LossEvent, context: *mut c_void) {
    let losses = &*(context as *const Losses);
    let loss = &*loss.cast::<zext_stream_loss_t>();
    // The library states the bytes it filled, which a program built later reads fields under.
    assert_eq!(loss.struct_size, std::mem::size_of::<zext_stream_loss_t>());
    let value = (!loss.value.is_null())
        .then(|| std::slice::from_raw_parts(loss.value, loss.value_len).to_vec());
    #[cfg(all(feature = "multi-thread", feature = "time-base", feature = "model"))]
    {
        let stops = losses.stops.load(Ordering::SeqCst);
        let starts = losses.starts.load(Ordering::SeqCst);
        if !stops.is_null() || !starts.is_null() {
            wz_host_sync::sleep_ms(u64::from(2 * TASK_PERIOD_MS));
            let answer = if starts.is_null() {
                zext_stream_supervisor_stop_task(stops)
            } else {
                zext_stream_supervisor_start_task(starts, TASK_PERIOD_MS)
            };
            losses.answered.store(answer, Ordering::SeqCst);
        }
    }
    losses.seen.lock().unwrap().push(Seen {
        stream: loss.stream,
        sender: loss.sender,
        errors: loss.errors,
        node_errors: loss.node_errors,
        value,
    });
}

/// The program's storage for a table of four streams and a cell of eight bytes each.
struct Storage {
    slots: [zext_stream_slot_t; 4],
    values: [u8; 32],
}

/// A supervisor over `storage`, judged by a time base over `clock` (the library's own clock for
/// none), telling `losses`; its start delay is `start_delay_ms`. The program's time base is
/// dropped once the supervisor holds it.
fn supervisor(
    storage: &mut Storage,
    #[cfg(feature = "time-base")] clock: Option<&ModelClock>,
    losses: &Losses,
    start_delay_ms: u32,
) -> zext_owned_stream_supervisor_t {
    unsafe {
        #[cfg(feature = "time-base")]
        let mut time_base: Option<zext_owned_time_base_t> = clock.map(|clock| {
            let calls = zext_time_base_t {
                struct_size: std::mem::size_of::<zext_time_base_t>(),
                context: clock as *const ModelClock as *mut c_void,
                now_ns: Some(read_ns),
                drop: None,
            };
            let storage = ProgramStorage::leaked(zext_time_base_storage_size);
            let mut made = std::mem::zeroed::<zext_owned_time_base_t>();
            assert_eq!(
                zext_time_base_new_in(&mut made, storage.at(), storage.bytes(), &calls),
                Z_OK
            );
            made
        });
        #[cfg(feature = "time-base")]
        let reading = time_base
            .as_ref()
            .map_or(std::ptr::null(), |made| zext_time_base_loan(made));
        #[cfg(not(feature = "time-base"))]
        let reading = std::ptr::null();
        let mut owned = std::mem::zeroed::<zext_owned_stream_supervisor_t>();
        assert_eq!(
            zext_stream_supervisor_new(
                &mut owned,
                storage.slots.as_mut_ptr(),
                storage.slots.len(),
                storage.values.as_mut_ptr(),
                8,
                start_delay_ms,
                reading,
            ),
            Z_OK
        );
        #[cfg(feature = "time-base")]
        if let Some(made) = time_base.as_mut() {
            zext_time_base_drop(zext_time_base_move(made));
        }
        assert!(zext_internal_stream_supervisor_check(&owned));
        let mut closure = zext_owned_closure_stream_loss_t {
            context: std::ptr::null_mut(),
            call: None,
            drop: None,
        };
        assert_eq!(
            zext_closure_stream_loss(
                &mut closure,
                Some(on_loss),
                None,
                losses as *const Losses as *mut c_void,
            ),
            Z_OK
        );
        assert_eq!(
            zext_stream_supervisor_set_callback(
                zext_stream_supervisor_loan_mut(&mut owned),
                zext_closure_stream_loss_move(&mut closure),
            ),
            Z_OK
        );
        owned
    }
}

fn storage() -> Storage {
    // Anything the program left in its storage: the supervisor writes it before it reads it.
    Storage {
        slots: unsafe { std::mem::transmute::<[u8; 80], [zext_stream_slot_t; 4]>([0xA7; 80]) },
        values: [0x3C; 32],
    }
}

fn poll(this: *const zext_loaned_stream_supervisor_t) -> usize {
    let mut told = usize::MAX;
    assert_eq!(
        unsafe { zext_stream_supervisor_poll(this, &mut told) },
        Z_OK
    );
    told
}

fn add(this: *mut zext_loaned_stream_supervisor_t, period: u32, sender: u32) -> u32 {
    let mut stream = u32::MAX;
    assert_eq!(
        unsafe { zext_stream_supervisor_add(this, period, 2, sender, true, &mut stream) },
        Z_OK
    );
    stream
}

fn drop_supervisor(owned: &mut zext_owned_stream_supervisor_t) {
    unsafe {
        zext_stream_supervisor_drop(zext_stream_supervisor_move(owned));
        assert!(!zext_internal_stream_supervisor_check(owned));
        zext_stream_supervisor_drop(zext_stream_supervisor_move(owned));
    }
}

#[cfg(feature = "time-base")]
#[test]
fn a_stream_that_stops_is_told_once_after_the_start_delay_from_the_first_poll() {
    let _program = crate::programs::admit();
    let mut storage = storage();
    let clock = ModelClock::at(5_000);
    let losses = Losses::default();
    let mut owned = supervisor(&mut storage, Some(&clock), &losses, 100);
    let this = unsafe { zext_stream_supervisor_loan_mut(&mut owned) };
    // A deadline of 15 x 2 = 30 ms.
    let stream = add(this, 15, 0xB0B);

    assert_eq!(
        unsafe { zext_stream_supervisor_get_phase(this) },
        ZEXT_STREAM_UNCLOCKED,
        "no poll yet"
    );
    assert_eq!(poll(this), 0);
    assert_eq!(
        unsafe { zext_stream_supervisor_get_phase(this) },
        ZEXT_STREAM_DELAYING
    );
    clock.set(5_099);
    assert_eq!(poll(this), 0);
    assert_eq!(
        unsafe { zext_stream_supervisor_get_phase(this) },
        ZEXT_STREAM_DELAYING
    );
    clock.set(5_100);
    assert_eq!(poll(this), 0);
    assert_eq!(
        unsafe { zext_stream_supervisor_get_phase(this) },
        ZEXT_STREAM_ACTIVE
    );

    clock.set(5_130);
    assert_eq!(poll(this), 0, "the deadline, not past it");
    clock.set(5_131);
    assert_eq!(poll(this), 1);
    let seen = losses.take();
    assert_eq!(seen.len(), 1);
    assert_eq!((seen[0].stream, seen[0].sender), (stream, 0xB0B));
    assert_eq!((seen[0].errors, seen[0].node_errors), (1, 1));
    assert_eq!(seen[0].value, None, "nothing was ever received");
    clock.set(9_000);
    assert_eq!(poll(this), 0, "an edge, not a level");

    let payload = [0x6E, 0x01, 0xF2];
    assert_eq!(
        unsafe { zext_stream_supervisor_received(this, stream, payload.as_ptr(), payload.len()) },
        Z_OK
    );
    clock.set(9_031);
    assert_eq!(poll(this), 1);
    let seen = losses.take();
    assert_eq!(seen[0].errors, 2);
    let notify = unsafe { zext_stream_supervisor_get_notify(this) };
    match notify {
        ZEXT_STREAM_NOTIFY_LAST_VALUE => {
            assert_eq!(seen[0].value.as_deref(), Some(&payload[..]))
        }
        ZEXT_STREAM_NOTIFY_STATUS_ONLY => assert_eq!(seen[0].value, None),
        other => panic!("the build's policy reads as {other}"),
    }
    let mut errors = 0u8;
    assert_eq!(
        unsafe { zext_stream_supervisor_get_stream_errors(this, stream, &mut errors) },
        Z_OK
    );
    assert_eq!(errors, 2);
    assert_eq!(unsafe { zext_stream_supervisor_get_node_errors(this) }, 2);
    drop_supervisor(&mut owned);
}

#[cfg(feature = "time-base")]
#[test]
fn an_absent_sender_is_not_judged_and_a_failing_condition_tells_nothing() {
    let _program = crate::programs::admit();
    let mut storage = storage();
    let clock = ModelClock::at(0);
    let losses = Losses::default();
    let mut owned = supervisor(&mut storage, Some(&clock), &losses, 0);
    let this = unsafe { zext_stream_supervisor_loan_mut(&mut owned) };
    let fitted = add(this, 10, 1);
    let absent = add(this, 10, 2);
    assert_eq!(poll(this), 0);

    assert_eq!(
        unsafe { zext_stream_supervisor_set_sender_present(this, 2, false) },
        Z_OK
    );
    assert_eq!(
        unsafe { zext_stream_supervisor_set_sender_present(this, 77, false) },
        Z_EINVAL,
        "no stream was added with that sender"
    );
    clock.set(21);
    assert_eq!(poll(this), 1);
    assert_eq!(losses.take()[0].stream, fitted);

    clock.set(100);
    assert_eq!(
        unsafe { zext_stream_supervisor_set_sender_present(this, 2, true) },
        Z_OK
    );
    clock.set(121);
    assert_eq!(poll(this), 1);
    assert_eq!(
        losses.take()[0].stream,
        absent,
        "counted from the moment it came back"
    );

    // The condition fails: nothing is told however long the streams are silent, and when it
    // holds again every count starts from 0 and every deadline from that poll.
    assert_eq!(
        unsafe { zext_stream_supervisor_set_condition(this, false) },
        Z_OK
    );
    for now in [200, 1_000, 50_000] {
        clock.set(now);
        assert_eq!(poll(this), 0, "inactive at {now}");
    }
    assert_eq!(
        unsafe { zext_stream_supervisor_get_phase(this) },
        ZEXT_STREAM_INACTIVE
    );
    assert!(losses.take().is_empty());
    assert_eq!(
        unsafe { zext_stream_supervisor_set_condition(this, true) },
        Z_OK
    );
    clock.set(60_000);
    assert_eq!(poll(this), 0);
    assert_eq!(unsafe { zext_stream_supervisor_get_node_errors(this) }, 0);
    clock.set(60_021);
    assert_eq!(poll(this), 2);
    let seen = losses.take();
    assert!(seen.iter().all(|loss| loss.errors == 1));
    drop_supervisor(&mut owned);
}

/// With no time base the supervisor judges by the library's monotonic clock, in a build with the
/// time-base capability and in one without: its first poll activates it, and a stream received
/// well inside its deadline is not told lost.
#[test]
fn a_supervisor_with_no_time_base_runs_on_the_library_s_clock() {
    let _program = crate::programs::admit();
    let mut storage = storage();
    let losses = Losses::default();
    #[cfg(feature = "time-base")]
    let mut owned = supervisor(&mut storage, None, &losses, 0);
    #[cfg(not(feature = "time-base"))]
    let mut owned = supervisor(&mut storage, &losses, 0);
    let stream = add(
        unsafe { zext_stream_supervisor_loan_mut(&mut owned) },
        60_000,
        3,
    );
    let this = unsafe { zext_stream_supervisor_loan(&owned) };
    assert_eq!(
        unsafe { zext_stream_supervisor_get_phase(this) },
        ZEXT_STREAM_UNCLOCKED
    );
    assert_eq!(poll(this), 0);
    assert_eq!(
        unsafe { zext_stream_supervisor_get_phase(this) },
        ZEXT_STREAM_ACTIVE
    );
    assert_eq!(
        unsafe { zext_stream_supervisor_received(this, stream, std::ptr::null(), 0) },
        Z_OK
    );
    assert_eq!(poll(this), 0);
    assert!(losses.take().is_empty());
    drop_supervisor(&mut owned);
}

/// An array longer than the process's limit is refused where it is given, with a code no other
/// refusal of the call has; one as long as the limit is filled. Turned red by an array taken whose
/// last rows no stream can have.
#[test]
fn an_array_longer_than_the_processs_limit_is_refused_when_it_is_given() {
    let _program = crate::programs::admit();
    let limit = wz_session_core::caps::E2E_SUPERVISED_STREAMS;
    let mut slots: Vec<zext_stream_slot_t> =
        (0..=limit).map(|_| unsafe { std::mem::zeroed() }).collect();
    let mut values = vec![0u8; limit + 1];
    let mut new = |rows: usize| unsafe {
        let mut owned = std::mem::zeroed::<zext_owned_stream_supervisor_t>();
        let code = zext_stream_supervisor_new(
            &mut owned,
            slots.as_mut_ptr(),
            rows,
            values.as_mut_ptr(),
            1,
            0,
            std::ptr::null(),
        );
        (code, owned)
    };
    let (code, mut refused) = new(limit + 1);
    assert_eq!(code, Z_ERR_OVERFLOW);
    assert!(!unsafe { zext_internal_stream_supervisor_check(&refused) });
    drop_supervisor(&mut refused);

    let (code, mut owned) = new(limit);
    assert_eq!(code, Z_OK);
    let this = unsafe { zext_stream_supervisor_loan_mut(&mut owned) };
    let add = || unsafe { zext_stream_supervisor_add(this, 10, 2, 1, false, std::ptr::null_mut()) };
    for _ in 0..limit {
        assert_eq!(add(), Z_OK);
    }
    assert_eq!(add(), Z_ERR_OVERFLOW);
    drop_supervisor(&mut owned);
}

#[test]
fn what_the_table_cannot_hold_is_refused_with_the_code_the_header_names() {
    let _program = crate::programs::admit();
    let mut storage = storage();
    let losses = Losses::default();
    #[cfg(feature = "time-base")]
    let mut owned = supervisor(&mut storage, None, &losses, 0);
    #[cfg(not(feature = "time-base"))]
    let mut owned = supervisor(&mut storage, &losses, 0);
    let this = unsafe { zext_stream_supervisor_loan_mut(&mut owned) };
    unsafe {
        assert_eq!(
            zext_stream_supervisor_add(this, 10, 0, 1, true, std::ptr::null_mut()),
            Z_EINVAL
        );
        assert_eq!(
            zext_stream_supervisor_add(this, 0, 2, 1, true, std::ptr::null_mut()),
            Z_EINVAL
        );
        assert_eq!(
            zext_stream_supervisor_add(this, u32::MAX, 2, 1, true, std::ptr::null_mut()),
            Z_EINVAL
        );
        for _ in 0..4 {
            assert_eq!(
                zext_stream_supervisor_add(this, 10, 2, 1, false, std::ptr::null_mut()),
                Z_OK
            );
        }
        assert_eq!(
            zext_stream_supervisor_add(this, 10, 2, 1, false, std::ptr::null_mut()),
            Z_ERR_OVERFLOW,
            "four rows of storage"
        );
        assert_eq!(
            zext_stream_supervisor_received(this, 4, std::ptr::null(), 0),
            Z_EINVAL
        );
        assert_eq!(
            zext_stream_supervisor_received(this, 0, std::ptr::null(), 3),
            Z_ERR_NULL
        );
        let mut errors = 0u8;
        assert_eq!(
            zext_stream_supervisor_get_stream_errors(this, 4, &mut errors),
            Z_EINVAL
        );
        assert_eq!(
            zext_stream_supervisor_get_stream_errors(this, 0, std::ptr::null_mut()),
            Z_ERR_NULL
        );
        if zext_stream_supervisor_get_notify(this) == ZEXT_STREAM_NOTIFY_LAST_VALUE {
            let long = [0u8; 9];
            assert_eq!(
                zext_stream_supervisor_received(this, 0, long.as_ptr(), long.len()),
                Z_ERR_OVERFLOW,
                "a payload longer than the eight-byte cell"
            );
        }
    }
    drop_supervisor(&mut owned);
    let this = unsafe { zext_stream_supervisor_loan_mut(&mut owned) };
    assert_eq!(
        unsafe { zext_stream_supervisor_set_condition(this, true) },
        Z_ERR_NULL,
        "the gravestone"
    );
    assert_eq!(
        unsafe { zext_stream_supervisor_get_phase(this) },
        ZEXT_STREAM_NO_SUPERVISOR
    );
    assert_eq!(
        unsafe { zext_stream_supervisor_get_notify(this) },
        ZEXT_STREAM_NOTIFY_NO_SUPERVISOR
    );
}

/// How often the library's task polls in the tests that start one, on the model's clock.
#[cfg(all(feature = "multi-thread", feature = "time-base", feature = "model"))]
const TASK_PERIOD_MS: u32 = 5;

/// The library's own task polls: a loss reaches the closure with no poll of the program's, and once
/// the task is stopped none comes until the program polls. The closure, run on that task, is refused
/// the stop it asks for, and the task polls on. Checked under the schedules of the
/// test's thread and the task's that the model checker's search reaches (`wz_host_sync::model`),
/// whose clock is the one the task's period runs on and moves only when both threads sleep: the
/// task's first poll, the loss past the deadline and the stop each come at the same point of the
/// model's time in every schedule, so the waits below are counts of its milliseconds and never the
/// host's.
#[cfg(all(feature = "multi-thread", feature = "time-base", feature = "model"))]
#[test]
fn a_task_of_the_library_polls_until_it_is_stopped() {
    let _program = crate::programs::admit();
    in_every_schedule(task_polls_until_it_is_stopped);
}

/// A closure the program's own poll runs is refused the stop of the library's task, as one the task
/// runs is: the task may be waiting for the lock the poll holds, as it is here, a period of it having
/// ended while the closure ran, so a stop that waited for the task there would wait for good, which the
/// model reports as the run's deadlock. The refused task polls on, and the program stops it once its
/// poll has returned. Turned red by a stop that asks only whether it runs on the task.
#[cfg(all(feature = "multi-thread", feature = "time-base", feature = "model"))]
#[test]
fn a_closure_of_the_programs_poll_is_refused_the_stop_of_the_task() {
    let _program = crate::programs::admit();
    in_every_schedule(closure_of_a_poll_asks_for_the_stop);
}

/// Every thread that stops the task is told `Z_OK` once the task has ended, the second no sooner than
/// the first: a program lets go of the closure's context on that answer. Turned red by a stop that
/// answers a second thread while the first still waits for the task.
#[cfg(all(feature = "multi-thread", feature = "time-base", feature = "model"))]
#[test]
fn two_stops_at_once_both_return_after_the_task_has_ended() {
    let _program = crate::programs::admit();
    in_every_schedule(two_threads_stop_the_task);
}

/// A closure that asks for the stop while another thread is stopping the task is refused, as at any
/// other time, and holds nobody up: on the task, whose end the other thread waits for, and on the
/// program's own poll, whose lock the task waits for. Turned red by a stop that tells the closure
/// `Z_OK` of a task that still runs, or one that waits there, which the model reports as a deadlock.
#[cfg(all(feature = "multi-thread", feature = "time-base", feature = "model"))]
#[test]
fn a_closure_that_asks_while_the_task_is_being_stopped_is_refused() {
    let _program = crate::programs::admit();
    in_every_schedule(|| {
        closure_of_the_task_asks_while_it_is_being_stopped(|losses| &losses.stops)
    });
    in_every_schedule(|| {
        closure_of_a_poll_asks_while_the_task_is_being_stopped(|losses| &losses.stops)
    });
}

/// As [`a_closure_that_asks_while_the_task_is_being_stopped_is_refused`], the closure asking for the
/// task's start, which another thread's stop keeps from it until the task has ended. Turned red by a
/// start that waits in the closure for that stop, which the model reports as a deadlock.
#[cfg(all(feature = "multi-thread", feature = "time-base", feature = "model"))]
#[test]
fn a_closure_that_starts_the_task_while_it_is_being_stopped_is_refused() {
    let _program = crate::programs::admit();
    in_every_schedule(|| {
        closure_of_the_task_asks_while_it_is_being_stopped(|losses| &losses.starts)
    });
    in_every_schedule(|| {
        closure_of_a_poll_asks_while_the_task_is_being_stopped(|losses| &losses.starts)
    });
}

/// The door the closure asks at, of the two [`Losses`] names.
#[cfg(all(feature = "multi-thread", feature = "time-base", feature = "model"))]
type Asks = fn(&Losses) -> &AtomicPtr<zext_loaned_stream_supervisor_t>;

/// Run `scenario` under the schedules of its threads the model checker's search reaches.
#[cfg(all(feature = "multi-thread", feature = "time-base", feature = "model"))]
fn in_every_schedule(scenario: fn()) {
    use wz_host_sync::model::{self, Sampled, Search};

    let _program = crate::programs::admit();
    let search = Search {
        preemptions: 1,
        runs: model::RUNS,
        stuck: model::STUCK,
        bounded: true,
        sampled: Some(Sampled {
            seed: 0x5afe_7a5c,
            runs: 100,
            depth: 3,
        }),
    };
    let runs = model::check_with(search, scenario);
    assert!(runs > 1, "the search tried more schedules than one: {runs}");
}

/// Wait on the model's clock until `done`, a millisecond of it at a time, at most ten seconds.
#[cfg(all(feature = "multi-thread", feature = "time-base", feature = "model"))]
fn until(what: &str, mut done: impl FnMut() -> bool) {
    for _ in 0..10_000 {
        if done() {
            return;
        }
        wz_host_sync::sleep_ms(1);
    }
    assert!(done(), "{what}, ten seconds of the model's clock on");
}

/// One run of [`a_task_of_the_library_polls_until_it_is_stopped`].
#[cfg(all(feature = "multi-thread", feature = "time-base", feature = "model"))]
fn task_polls_until_it_is_stopped() {
    let mut storage = storage();
    let clock = ModelClock::at(0);
    let losses = Losses::default();
    let mut owned = supervisor(&mut storage, Some(&clock), &losses, 0);
    let this = unsafe { zext_stream_supervisor_loan_mut(&mut owned) };
    let stream = add(this, 10, 4);
    unsafe {
        assert_eq!(zext_stream_supervisor_start_task(this, 0), Z_EINVAL);
        assert_eq!(
            zext_stream_supervisor_start_task(this, TASK_PERIOD_MS),
            Z_OK
        );
        assert_eq!(
            zext_stream_supervisor_start_task(this, TASK_PERIOD_MS),
            Z_EINVAL,
            "one task polls a supervisor"
        );
    }
    // The task activates the supervisor at the program's time 0; then the time moves past the
    // deadline.
    until("the task's first poll", || unsafe {
        zext_stream_supervisor_get_phase(this) == ZEXT_STREAM_ACTIVE
    });
    losses.stops.store(this, Ordering::SeqCst);
    clock.set(21);
    let mut seen = Vec::new();
    until("the task's loss", || {
        seen = losses.take();
        !seen.is_empty()
    });
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].stream, stream);
    assert_eq!(losses.answered.load(Ordering::SeqCst), Z_ERR_GENERIC);
    losses.stops.store(std::ptr::null_mut(), Ordering::SeqCst);
    // The refused stop stopped nothing: the task tells the next loss too.
    assert_eq!(
        unsafe { zext_stream_supervisor_received(this, stream, std::ptr::null(), 0) },
        Z_OK
    );
    clock.set(42);
    until("the task's next loss", || !losses.take().is_empty());

    unsafe {
        assert_eq!(zext_stream_supervisor_stop_task(this), Z_OK);
        assert_eq!(zext_stream_supervisor_stop_task(this), Z_OK, "none runs");
    }
    // Stopped: a new loss waits for a poll of the program's, however long the model's clock runs.
    assert_eq!(
        unsafe { zext_stream_supervisor_received(this, stream, std::ptr::null(), 0) },
        Z_OK
    );
    clock.set(100);
    wz_host_sync::sleep_ms(50);
    assert!(losses.take().is_empty());
    assert_eq!(poll(this), 1);
    drop_supervisor(&mut owned);
}

/// One run of [`a_closure_of_the_programs_poll_is_refused_the_stop_of_the_task`].
#[cfg(all(feature = "multi-thread", feature = "time-base", feature = "model"))]
fn closure_of_a_poll_asks_for_the_stop() {
    let mut storage = storage();
    let clock = ModelClock::at(0);
    let losses = Losses::default();
    let mut owned = supervisor(&mut storage, Some(&clock), &losses, 0);
    let this = unsafe { zext_stream_supervisor_loan_mut(&mut owned) };
    let stream = add(this, 10, 4);
    assert_eq!(poll(this), 0, "the poll at time 0 activates the supervisor");
    assert_eq!(
        unsafe { zext_stream_supervisor_start_task(this, TASK_PERIOD_MS) },
        Z_OK
    );
    // The model's clock stands until this thread sleeps, so the task has not polled yet and the loss
    // is this poll's.
    losses.stops.store(this, Ordering::SeqCst);
    clock.set(21);
    assert_eq!(poll(this), 1);
    assert_eq!(losses.answered.load(Ordering::SeqCst), Z_ERR_GENERIC);
    losses.stops.store(std::ptr::null_mut(), Ordering::SeqCst);
    assert_eq!(losses.take().len(), 1);

    assert_eq!(
        unsafe { zext_stream_supervisor_received(this, stream, std::ptr::null(), 0) },
        Z_OK
    );
    clock.set(42);
    until("the refused task's loss", || !losses.take().is_empty());
    assert_eq!(unsafe { zext_stream_supervisor_stop_task(this) }, Z_OK);
    drop_supervisor(&mut owned);
}

/// A supervisor of one stream past its deadline since the poll at time 0, the library's task started
/// on it: the first poll from here on, the task's a period from now or the program's, tells the loss.
#[cfg(all(feature = "multi-thread", feature = "time-base", feature = "model"))]
fn overdue_with_a_task(
    storage: &mut Storage,
    clock: &ModelClock,
    losses: &Losses,
) -> zext_owned_stream_supervisor_t {
    let mut owned = supervisor(storage, Some(clock), losses, 0);
    let this = unsafe { zext_stream_supervisor_loan_mut(&mut owned) };
    add(this, 10, 4);
    assert_eq!(poll(this), 0, "the poll at time 0 activates the supervisor");
    clock.set(21);
    assert_eq!(
        unsafe { zext_stream_supervisor_start_task(this, TASK_PERIOD_MS) },
        Z_OK
    );
    owned
}

/// Sleep into the closure the task's first poll runs: it starts a period after the task does and
/// sleeps two, so half a period past its start is inside it in every schedule.
#[cfg(all(feature = "multi-thread", feature = "time-base", feature = "model"))]
fn sleep_into_the_closure() {
    wz_host_sync::sleep_ms(u64::from(TASK_PERIOD_MS + TASK_PERIOD_MS / 2));
}

/// One run of [`two_stops_at_once_both_return_after_the_task_has_ended`].
#[cfg(all(feature = "multi-thread", feature = "time-base", feature = "model"))]
fn two_threads_stop_the_task() {
    let mut storage = storage();
    let clock = ModelClock::at(0);
    let losses = Losses::default();
    let mut owned = overdue_with_a_task(&mut storage, &clock, &losses);
    let this = AtomicPtr::new(unsafe { zext_stream_supervisor_loan_mut(&mut owned) });
    losses
        .stops
        .store(this.load(Ordering::SeqCst), Ordering::SeqCst);
    let stop = || {
        sleep_into_the_closure();
        let answer = unsafe { zext_stream_supervisor_stop_task(this.load(Ordering::SeqCst)) };
        (answer, losses.seen.lock().unwrap().len())
    };
    let (here, there) = wz_host_sync::model::scope(|scope| {
        let other = scope.spawn(stop);
        (stop(), other.join())
    });
    // The closure tells its loss as its last act.
    assert_eq!((here, there), ((Z_OK, 1), (Z_OK, 1)));
    drop_supervisor(&mut owned);
}

/// A closure asks at the door `asks` names while another thread stops the task, the closure on the
/// task: it is refused, and that thread told `Z_OK` once the task has ended.
#[cfg(all(feature = "multi-thread", feature = "time-base", feature = "model"))]
fn closure_of_the_task_asks_while_it_is_being_stopped(asks: Asks) {
    let mut storage = storage();
    let clock = ModelClock::at(0);
    let losses = Losses::default();
    let mut owned = overdue_with_a_task(&mut storage, &clock, &losses);
    let this = unsafe { zext_stream_supervisor_loan_mut(&mut owned) };
    asks(&losses).store(this, Ordering::SeqCst);
    sleep_into_the_closure();
    assert_eq!(unsafe { zext_stream_supervisor_stop_task(this) }, Z_OK);
    assert_eq!(losses.take().len(), 1, "the stop waited for the closure");
    assert_eq!(losses.answered.load(Ordering::SeqCst), Z_ERR_GENERIC);
    drop_supervisor(&mut owned);
}

/// As [`closure_of_the_task_asks_while_it_is_being_stopped`], the closure on the program's poll, at
/// which the task waits.
#[cfg(all(feature = "multi-thread", feature = "time-base", feature = "model"))]
fn closure_of_a_poll_asks_while_the_task_is_being_stopped(asks: Asks) {
    let mut storage = storage();
    let clock = ModelClock::at(0);
    let losses = Losses::default();
    let mut owned = overdue_with_a_task(&mut storage, &clock, &losses);
    let this = AtomicPtr::new(unsafe { zext_stream_supervisor_loan_mut(&mut owned) });
    asks(&losses).store(this.load(Ordering::SeqCst), Ordering::SeqCst);
    let stopped = wz_host_sync::model::scope(|scope| {
        let other = scope.spawn(|| {
            sleep_into_the_closure();
            unsafe { zext_stream_supervisor_stop_task(this.load(Ordering::SeqCst)) }
        });
        // The task's first poll is a period away: the loss is this poll's.
        assert_eq!(poll(this.load(Ordering::SeqCst)), 1);
        other.join()
    });
    assert_eq!(stopped, Z_OK);
    assert_eq!(losses.answered.load(Ordering::SeqCst), Z_ERR_GENERIC);
    assert_eq!(losses.take().len(), 1);
    drop_supervisor(&mut owned);
}
