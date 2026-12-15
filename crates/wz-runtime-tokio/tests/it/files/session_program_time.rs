// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A `TokioTime` made over a time base the program supplies (`program-time`): its readings, its
//! waits and its timeouts follow the program's time and not the wall clock, and so does the lease
//! of a session the drive loop times with it.
//!
//! Each wait is held for several times its length of the runtime's clock while the program's time
//! stands still, and must not end; then the program's time passes it and the program says so,
//! and it must. A wait that ran on the runtime's clock would end in the first half, and one that
//! the program's word did not wake would not end in the second.
//!
//! The runtime's clock stands for the wall clock, and it is paused (`start_paused`): it reads
//! where `TokioTime::new` and every tokio timer read, and a sleep of the test moves it only once
//! every task is idle, firing each timer it passes in order. So when the test's sleep returns,
//! every task a timer of that clock could wake has run: the first half is an observed state, not
//! a while, and it costs no wall time.

#![cfg(feature = "program-time")]

use std::io;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use wz_runtime_core::{TimeSource, TimeoutElapsed};
use wz_runtime_tokio::retry_period::RetryPolicy;
use wz_runtime_tokio::runtime_impl::{timeout_on, TokioTime};
use wz_runtime_tokio::session_fsm_unicast::{
    SessionFsmUnicastEvent as E, SessionFsmUnicastMachine, SessionFsmUnicastState as S,
};
use wz_runtime_tokio::session_glue::{
    drive_session_until_terminal, new_session_actions, new_session_engine, BoxedLinkDriver,
    DriverOutcome, IterationEvent, LeaseCheckOutcome, SessionActionsBinding, SessionLinkActions,
};
use wz_runtime_tokio::session_open::{open_within_on, OpenError};
use wz_runtime_tokio::startup_phase::{drive_phase_on, PhaseBudget, PhasePolicy};
use wz_runtime_tokio::time_base::{ProgramTime, TimeBaseHold};
use wz_runtime_tokio::{LinkDriver, LinkEvent, Reliability, TxFrame};
use wz_runtime_tokio_test_support::{fixture_session_init_params, NoopOutboundDriver};
use wz_session_core::close_reason::LEASE_EXPIRY_CLOSES;
use wz_session_core::session_timeouts::SessionTimeouts;

/// A millisecond of the program's time, in its nanoseconds.
const MS: u64 = 1_000_000;

/// The program's time, which each test sets.
struct SetTime(Arc<AtomicU64>);

impl ProgramTime for SetTime {
    fn now_ns(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

/// A time base whose time the test sets, standing at five seconds of the program's epoch: a clock
/// made over it counts from its reading then, not from the epoch.
fn program_time() -> (Arc<AtomicU64>, TimeBaseHold) {
    let now = Arc::new(AtomicU64::new(5_000 * MS));
    let hold = TimeBaseHold::new(Box::new(SetTime(now.clone())));
    (now, hold)
}

/// A link that never delivers anything: a peer gone silent, so the loop ends only by its
/// deadlines.
struct HangingDriver;

impl LinkDriver for HangingDriver {
    async fn open(&mut self) -> io::Result<()> {
        Ok(())
    }
    async fn send(&mut self, _frame: &TxFrame<'_>, _reliability: Reliability) -> io::Result<()> {
        Ok(())
    }
    async fn close(&mut self) -> io::Result<()> {
        Ok(())
    }
    async fn poll_event(&mut self) -> LinkEvent {
        std::future::pending::<LinkEvent>().await
    }
}

fn session_on(
    clock: TokioTime,
    lease_ms: u64,
) -> (
    Arc<SessionLinkActions>,
    SessionFsmUnicastMachine<SessionActionsBinding>,
) {
    let outbound: Arc<dyn BoxedLinkDriver + Send + Sync> = Arc::new(NoopOutboundDriver::default());
    let mut params = fixture_session_init_params();
    params.lease_ms = lease_ms;
    let actions = new_session_actions(outbound, params, clock).expect("the heap has room");
    let mut engine = new_session_engine(&actions);
    engine.initialize().unwrap_or_else(|never| match never {});
    (actions, engine)
}

fn drive_to_established(engine: &mut SessionFsmUnicastMachine<SessionActionsBinding>) {
    engine.process_event(E::OutboundStart);
    engine.process_event(E::LinkOpened);
    engine.process_event(E::InitAckReceived);
    engine.process_event(E::OpenAckReceived);
    assert_eq!(engine.get_current_state(), S::Established);
}

#[tokio::test(start_paused = true)]
async fn a_clock_on_a_program_time_base_reads_that_time_from_when_it_was_made() {
    let (now, hold) = program_time();
    let clock = TokioTime::on_time_base(hold.time());
    let wall = TokioTime::new();
    assert_eq!(clock.now_monotonic_ms(), 0);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(clock.now_monotonic_ms(), 0, "the wall clock moved it");
    assert!(
        wall.now_monotonic_ms() >= 50,
        "CONTROL: a clock with no time base reads the wall clock"
    );
    now.fetch_add(1_234 * MS, Ordering::SeqCst);
    assert_eq!(clock.now_monotonic_ms(), 1_234);
    assert_eq!(clock.now_monotonic_us(), 1_234_000);
}

#[tokio::test(start_paused = true)]
async fn a_wait_ends_when_the_programs_time_passes_it_and_the_program_says_so() {
    let (now, hold) = program_time();
    let clock = TokioTime::on_time_base(hold.time());
    // A task of its own, so that only a wake can poll the wait again.
    let waiting = tokio::spawn(async move { clock.sleep(50).await });
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(
        !waiting.is_finished(),
        "four times its length of the wall clock ended a wait of the program's time"
    );
    now.fetch_add(50 * MS, Ordering::SeqCst);
    hold.advanced();
    tokio::time::timeout(Duration::from_secs(5), waiting)
        .await
        .expect("the wait ends once the program's time passes it and the program says so")
        .expect("the waiting task");
}

#[tokio::test(start_paused = true)]
async fn a_timeout_on_a_program_time_base_runs_on_that_time() {
    let (now, hold) = program_time();
    let clock = TokioTime::on_time_base(hold.time());
    assert_eq!(
        clock.timeout(10, async { 7 }).await,
        Ok(7),
        "a future ready in time is answered"
    );
    let timed = tokio::spawn(async move { clock.timeout(30, std::future::pending::<()>()).await });
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(
        !timed.is_finished(),
        "the wall clock ended a timeout of the program's time"
    );
    now.fetch_add(30 * MS, Ordering::SeqCst);
    hold.advanced();
    let outcome = tokio::time::timeout(Duration::from_secs(5), timed)
        .await
        .expect("the timeout ends once the program's time passes it")
        .expect("the timing task");
    assert_eq!(outcome, Err(TimeoutElapsed));
}

/// `timeout_on`, the bound for a future that borrows, holds on the program's time as the clock's
/// own timeout does: a local the bounded future reads is still borrowed when the bound passes.
#[tokio::test(start_paused = true)]
async fn a_bound_for_a_borrowing_future_runs_on_the_programs_time() {
    let (now, hold) = program_time();
    let clock = TokioTime::on_time_base(hold.time());
    let bounded = tokio::spawn(async move {
        let held = String::from("held across the wait");
        let borrowing = async {
            std::future::pending::<()>().await;
            held.len()
        };
        timeout_on(&clock, 30, borrowing).await
    });
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(
        !bounded.is_finished(),
        "the wall clock ended a bound of the program's time"
    );
    now.fetch_add(30 * MS, Ordering::SeqCst);
    hold.advanced();
    let outcome = tokio::time::timeout(Duration::from_secs(5), bounded)
        .await
        .expect("the bound ends once the program's time passes it")
        .expect("the bounding task");
    assert_eq!(outcome, Err(TimeoutElapsed));
}

/// An open bounded on the session's clock (`open_within_on`, the bound of a dial and its
/// handshake) is not given up while the program's time stands still, and is given up with the
/// bound it was held to once that time passes it and the program says so.
#[tokio::test(start_paused = true)]
async fn an_open_bounded_on_the_programs_time_is_given_up_only_when_that_time_passes() {
    let (now, hold) = program_time();
    let clock = TokioTime::on_time_base(hold.time());
    let bound = Duration::from_millis(40);
    let open = tokio::spawn(async move {
        open_within_on(
            &clock,
            bound,
            std::future::pending::<Result<(), OpenError>>(),
        )
        .await
    });
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(
        !open.is_finished(),
        "the wall clock gave up an open bounded on the program's time"
    );
    now.fetch_add(40 * MS, Ordering::SeqCst);
    hold.advanced();
    let outcome = tokio::time::timeout(Duration::from_secs(5), open)
        .await
        .expect("the open is given up once the program's time passes its bound")
        .expect("the opening task");
    assert!(
        matches!(outcome, Err(OpenError::OpenTimeout(held)) if held == bound),
        "{outcome:?}"
    );
}

/// A connect phase on the session's clock (`drive_phase_on`, the retries of a dial and a redial)
/// waits between its attempts on the program's time: a refused first attempt is not followed by
/// a second while that time stands still, and is once it passes the wait.
#[tokio::test(start_paused = true)]
async fn a_retry_on_the_programs_time_waits_for_that_time_between_attempts() {
    let (now, hold) = program_time();
    let clock = TokioTime::on_time_base(hold.time());
    let attempts = Arc::new(AtomicU64::new(0));
    let counted = attempts.clone();
    let phase = tokio::spawn(async move {
        drive_phase_on(
            &clock,
            PhasePolicy {
                budget: PhaseBudget::UNBOUNDED,
                exit_on_failure: true,
            },
            RetryPolicy::constant(50),
            move |n| {
                counted.store(u64::from(n), Ordering::SeqCst);
                async move {
                    if n >= 2 {
                        Ok(n)
                    } else {
                        Err("refused")
                    }
                }
            },
        )
        .await
    });
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(
        attempts.load(Ordering::SeqCst),
        1,
        "the wall clock ended the wait between two attempts"
    );
    now.fetch_add(50 * MS, Ordering::SeqCst);
    hold.advanced();
    let outcome = tokio::time::timeout(Duration::from_secs(5), phase)
        .await
        .expect("the second attempt runs once the program's time passes the wait")
        .expect("the phase task");
    assert_eq!(outcome.map_err(|failed| failed.attempts), Ok(2));
}

/// A phase's budget on the session's clock cuts an attempt that never answers off only when the
/// program's time passes the budget.
#[tokio::test(start_paused = true)]
async fn a_phase_budget_on_the_programs_time_ends_only_when_that_time_passes() {
    let (now, hold) = program_time();
    let clock = TokioTime::on_time_base(hold.time());
    let phase = tokio::spawn(async move {
        drive_phase_on(
            &clock,
            PhasePolicy {
                budget: PhaseBudget::from_ms(40),
                exit_on_failure: true,
            },
            RetryPolicy::constant(10),
            |_| std::future::pending::<Result<(), &'static str>>(),
        )
        .await
    });
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(
        !phase.is_finished(),
        "the wall clock spent a budget of the program's time"
    );
    now.fetch_add(40 * MS, Ordering::SeqCst);
    hold.advanced();
    let outcome = tokio::time::timeout(Duration::from_secs(5), phase)
        .await
        .expect("the phase gives up once the program's time passes its budget")
        .expect("the phase task");
    let failed = outcome.expect_err("an attempt that never answers does not open");
    assert_eq!((failed.attempts, failed.last), (1, None));
}

/// A silent peer and a lease of 20 ms: over a second of the runtime's clock with the program's time
/// standing still the drive loop checks no lease; once the program's time passes the lease the
/// lease is found expired. A session that tells the peer of the expiry (`lease-expiry-close`, a
/// client under `loss-close` `client-sessions`) then ends once the program's time passes the
/// close's bound too; any other ends at the expiry, as a lost link ends it.
#[tokio::test(start_paused = true)]
async fn a_lease_on_a_program_time_base_expires_only_when_that_time_passes_it() {
    let (now, hold) = program_time();
    let clock = TokioTime::on_time_base(hold.time());
    let (actions, mut engine) = session_on(clock, 20);
    drive_to_established(&mut engine);
    actions
        .link
        .fact_last_inbound_at(|slot| *slot = Some(actions.clock.now_monotonic_ms()));
    // Whether the expiry is told to the peer, which holds the session's end to the close's bound.
    let closes = LEASE_EXPIRY_CLOSES && actions.params.loss_tells_peer();

    let outcomes: Arc<Mutex<Vec<LeaseCheckOutcome>>> = Arc::new(Mutex::new(Vec::new()));
    let seen = outcomes.clone();
    let expired = || {
        outcomes
            .lock()
            .unwrap()
            .contains(&LeaseCheckOutcome::Expired)
    };
    let mut driver = HangingDriver;
    let timeouts = SessionTimeouts::spec_defaults();
    let drive = drive_session_until_terminal(
        &mut driver,
        &actions,
        &mut engine,
        None,
        &clock,
        &timeouts,
        move |event| {
            if let IterationEvent::Lease(outcome) = event {
                seen.lock().unwrap().push(outcome);
            }
        },
    );
    tokio::pin!(drive);

    assert!(
        tokio::time::timeout(Duration::from_secs(1), &mut drive)
            .await
            .is_err(),
        "the session ended while the program's time stood still"
    );
    assert!(
        !expired(),
        "fifty leases of the wall clock expired a lease of the program's time"
    );

    now.fetch_add(1_000 * MS, Ordering::SeqCst);
    hold.advanced();
    // A stall guard on the host's own clock, which the paused runtime does not move.
    let stall = Instant::now() + Duration::from_secs(5);
    // The drive's outcome, kept when the expiry ends it: a finished drive is not polled again.
    let mut ended = None;
    while !expired() && ended.is_none() {
        assert!(
            Instant::now() < stall,
            "stalled waiting for the lease to be found expired once the program's time passed it"
        );
        ended = tokio::time::timeout(Duration::from_millis(20), &mut drive)
            .await
            .ok();
    }
    assert!(
        expired(),
        "the session ended before its lease was found expired"
    );

    let outcome = match ended {
        Some(outcome) if !closes => outcome,
        Some(_) => {
            panic!("a session that tells the peer of the expiry ended before the close's bound")
        }
        None => {
            if closes {
                now.fetch_add(1_000 * MS, Ordering::SeqCst);
                hold.advanced();
            }
            tokio::time::timeout(Duration::from_secs(5), &mut drive)
                .await
                .expect("the session ends once its lease expired and any close's bound passed")
        }
    };
    assert!(
        matches!(outcome, DriverOutcome::Terminated),
        "the expired session ends as terminated; got {outcome:?}"
    );
}
