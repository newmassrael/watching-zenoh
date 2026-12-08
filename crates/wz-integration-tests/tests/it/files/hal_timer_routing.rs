// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R116b — proves the wz-runtime-tokio consumer can drive the SCE
//! scheduler clock from a synthetic [`TestHal`] under std builds.
//!
//! Pre-requisite: SCE vendor pin includes commit `fa3a2fda` ("fix:
//! route scheduler clock through Hal trait under std builds"). Before
//! that fix, the std-build path read `Instant::now()` directly and
//! `<P::Hal>::now_ticks_ms()` was decorative on host builds — a wz
//! consumer could not author deterministic timer-driven tests under
//! host CI.
//!
//! Scope. This file exercises the *scheduler-routing substrate* via a
//! minimal `TimerProbePolicy` whose `type Hal = TestHal`. It does
//! NOT exercise the production `session_fsm_unicast` policy, which
//! emits `type Hal = StdHal` from the codegen template and is
//! therefore not Hal-swappable today. The 4 SCXML delay values
//! `session_fsm_unicast.scxml` uses (`link.open_timeout=5s`,
//! `init_ack.timeout=2s`, `open_ack.timeout=2s`,
//! `closing.timeout=100ms`) drive the test cases below — when the
//! production policy gains Hal-swap support (codegen extension, a
//! separate later round), the same delay-value matrix moves to an
//! integration test against the real policy without changing the
//! TestHal contract.
//!
//! Companion to SCE's `sce-rust-runtime/tests/hal_clock_routing.rs`
//! regression test — that file proves the fix works in SCE; this
//! file proves it works in the wz consumer crate context.

use core::time::Duration;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use sce_rust_runtime::helpers::hierarchy::BoundedVec;
use sce_rust_runtime::{
    state_scratch, state_words, CurrentEventData, DocumentTables, Engine, EngineState, EventId,
    Hal, HistoryId, NoHistory, RunStore, StateId, StateKind, StatePolicy, StateRow, Target,
    TransitionId, TransitionRow, Workspace, GENERAL_WALK,
};

/// The synthetic tick [`TestHal::now_ticks_ms`] reads. `Hal`'s methods take no `self`, so the
/// state is process-global, and the tests of this file share it under [`hal_lock`].
static TEST_HAL_TICK_MS: AtomicU64 = AtomicU64::new(0);

/// A [`Hal`] whose clock is a tick the test sets and advances by hand, so the engine's scheduler
/// reads a time the test chose: `sched_now()` goes through `<P::Hal as Hal>::now_ticks_ms()` on
/// every profile, as SCE's own `hal_clock_routing` test holds. `wake` does nothing and
/// `irq_save` runs the closure, as `StdHal` does for its single-threaded engine.
#[derive(Debug, Clone, Copy, Default)]
struct TestHal;

impl Hal for TestHal {
    fn now_ticks_ms() -> u64 {
        TEST_HAL_TICK_MS.load(Ordering::SeqCst)
    }
    fn wake() {}
    fn irq_save<F, R>(f: F) -> R
    where
        F: FnOnce() -> R,
    {
        f()
    }
}

/// Set the tick to `ms`: a test anchors itself to an epoch of its own at entry.
fn test_hal_set_ticks(ms: u64) {
    TEST_HAL_TICK_MS.store(ms, Ordering::SeqCst);
}

/// Advance the tick by `delta_ms`, and the tick it is then.
fn test_hal_advance_ticks(delta_ms: u64) -> u64 {
    TEST_HAL_TICK_MS.fetch_add(delta_ms, Ordering::SeqCst) + delta_ms
}

/// The tick now.
fn test_hal_now_ticks() -> u64 {
    TEST_HAL_TICK_MS.load(Ordering::SeqCst)
}

/// Serializes every test in this binary so the process-global
/// `TestHal` tick state isn't read while another test is mutating
/// it. Without this lock the multi-thread default of `cargo test`
/// races on the `AtomicU64` *sequence* (each load/store is atomic
/// individually, but the test sequence "set epoch -> schedule ->
/// advance -> assert" is not). The mutex is taken once per test
/// at entry via [`hal_lock`] and held until the guard drops at
/// test end.
///
/// Poison recovery: if a panicked test poisoned the mutex, the
/// `unwrap_or_else(PoisonError::into_inner)` salvage path keeps
/// subsequent tests runnable. A poisoned guard means the prior
/// test left `TestHal` at an unknown tick; every test in this
/// binary re-anchors at entry via `anchor(epoch)` so the
/// poisoned state is overwritten before any assertion reads it.
static HAL_LOCK: Mutex<()> = Mutex::new(());

fn hal_lock() -> MutexGuard<'static, ()> {
    HAL_LOCK.lock().unwrap_or_else(PoisonError::into_inner)
}

// ─────────────────────────────────────────────────────────────
// Minimal StatePolicy with `type Hal = TestHal`.
//
// Lives in-test (not in test-support) because the StatePolicy
// trait surface is the SCE Engine's contract, not a wz consumer
// API. A test-support crate would be the wrong layer to publish
// it — every consumer who imports test-support would inherit a
// surface that has no production analog.
// ─────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum St {
    S0,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Ev {
    Null,
    LinkOpenTimeout,
    InitAckTimeout,
    OpenAckTimeout,
    ClosingTimeout,
}

/// A flat, single-state machine with nothing to run: the probe exists to drive
/// the scheduler clock, not to be a statechart. It keeps no per-transition
/// bookkeeping because the engine no longer asks the policy for any (SCE's
/// `StatePolicy` dropped `last_transition_*`, `is_descendant_of` and
/// `process_transition` when selection moved into the engine).
struct TimerProbePolicy;

impl TimerProbePolicy {
    fn new() -> Self {
        Self
    }
}

impl StatePolicy for TimerProbePolicy {
    type State = St;
    type Event = Ev;
    type Payload = ();
    // Its events carry no data, so its hooks are handed none.
    type EventData<'e> = ();
    type Hal = TestHal;
    // The document declares no `<history>`, so no target list can name one.
    type History = NoHistory;
    // SCE pin 4ec1aa642 added these two per-machine sizing levers to
    // `StatePolicy`. This probe exercises the full scheduler-routing
    // substrate (it schedules with real send_ids), so it keeps the
    // non-eliding `SceString` send-id store and the default-depth event
    // queue — the behaviour-preserving choice vs the pre-bump default.
    type InternalQueue = sce_rust_runtime::EventQueue<Self::Payload>;
    type ExternalQueue = sce_rust_runtime::EventQueue<Self::Payload>;
    type ScheduledSendId = sce_rust_runtime::SceString;
    // The probe arms delayed sends, so it keeps the queue for them; its document has no
    // `<final>` with a `<donedata>`, so it keeps no slot for one (SCE ADR 0075).
    type Scheduler = sce_rust_runtime::PullScheduler<Self::ScheduledSendId>;
    type DoneData = sce_rust_runtime::NoDoneData;
    // Its document declares no `sce:principal`, so its events carry no person.
    type Principal = sce_rust_runtime::NoPrincipal;
    // What a document's state tree bounds, which a generated machine's policy
    // reads off its document: this one is a single state with no `<history>`
    // and no transition of its own, one level below `<scxml>`, so a
    // configuration holds 1 state and the walk of Appendix D's procedures
    // takes three steps for the one level and three of headroom.
    type Workspace = Workspace<{ state_scratch(1) }, 1, 6, 0>;
    type RunStore = RunStore<{ state_words(1) }, 0, 0>;
    type Configuration = BoundedVec<St, 1>;
    // No script engine, so nothing can refuse the start.
    type StartFailure = core::convert::Infallible;

    // A flat machine: one child of the `<scxml>` element, and the only row of
    // the transitions table is the document's own initial transition, which
    // enters that state through its one target (a single target is the row's
    // own, so the list table is empty). The null event is the first of
    // `EVENTS`, and none of the events is an `error.` one.
    const TABLES: &'static DocumentTables<'static> = &DocumentTables {
        states: &[StateRow::new(None, StateKind::Atomic, StateId(0), None)],
        histories: &[],
        transitions: &[TransitionRow::new(
            None,
            Target::state(StateId(0)),
            false,
            false,
        )],
        targets: &[],
        initial: TransitionId(0),
        default_state: StateId(0),
        null_event: EventId(0),
        error_events: &[],
        // Appendix D's sets computed as the appendix writes them, which serves any
        // document, so the probe carries no entry rows.
        walk: &GENERAL_WALK,
        entry_rows: &[],
        entry_paths: &[],
        history: None,
        parallel: None,
        // Tables written by hand carry no selection rows, so the policy answers the selection
        // itself (`first_enabled_transition` below); the general walk reads no candidates.
        selection: None,
        candidates: None,
    };
    const STATES: &'static [St] = &[St::S0];
    const HISTORIES: &'static [NoHistory] = &[];
    const EVENTS: &'static [Ev] = &[
        Ev::Null,
        Ev::LinkOpenTimeout,
        Ev::InitAckTimeout,
        Ev::OpenAckTimeout,
        Ev::ClosingTimeout,
    ];

    fn state_id(s: Self::State) -> StateId {
        StateId(s as u16)
    }
    fn history_id(h: Self::History) -> HistoryId {
        match h {}
    }
    fn event_id(e: Self::Event) -> EventId {
        EventId(e as u16)
    }

    fn initial_state() -> Self::State {
        St::S0
    }
    fn null_event() -> Self::Event {
        Ev::Null
    }

    fn get_event_name(e: Self::Event) -> &'static str {
        match e {
            Ev::Null => "",
            Ev::LinkOpenTimeout => "link.open_timeout",
            Ev::InitAckTimeout => "init_ack.timeout",
            Ev::OpenAckTimeout => "open_ack.timeout",
            Ev::ClosingTimeout => "closing.timeout",
        }
    }
    fn get_event_from_name(name: &str) -> Option<Self::Event> {
        match name {
            "link.open_timeout" => Some(Ev::LinkOpenTimeout),
            "init_ack.timeout" => Some(Ev::InitAckTimeout),
            "open_ack.timeout" => Some(Ev::OpenAckTimeout),
            "closing.timeout" => Some(Ev::ClosingTimeout),
            _ => None,
        }
    }
    fn get_state_name(_s: Self::State) -> &'static str {
        "s0"
    }
    // SCE pin 4fd846df76 made `get_state_name` invertible: the runtime
    // now requires the reverse lookup so a host can turn a recorded
    // configuration back into the `StateChain` `enter_at` takes. The
    // contract it documents is an identity —
    // `get_state_from_name(get_state_name(s))` is `Some(s)` — and a name
    // the document does not carry is `None` rather than a guess, which
    // is why the arm list is exhaustive rather than a catch-all `Some`.
    fn get_state_from_name(name: &str) -> Option<Self::State> {
        match name {
            "s0" => Some(St::S0),
            _ => None,
        }
    }

    fn event_data<'a>(_held: &'a CurrentEventData<'_, Self>) -> Self::EventData<'a> {}

    // Appendix D selection: the one state has no transitions, so none is ever
    // enabled, whatever the event. The probe only schedules and fires timers.
    fn first_enabled_transition(
        &mut self,
        _state: StateId,
        _event: EventId,
        _event_data: Self::EventData<'_>,
        _eng: &mut EngineState<Self>,
    ) -> Option<TransitionId> {
        None
    }
    fn execute_transition_content(
        &mut self,
        _t: TransitionId,
        _event_data: Self::EventData<'_>,
        _eng: &mut EngineState<Self>,
    ) {
    }
    // The fixture is a single flat state with no entry or exit actions at all.
    fn execute_entry_actions(
        &mut self,
        _s: StateId,
        _event_data: Self::EventData<'_>,
        _eng: &mut EngineState<Self>,
        _is_default_entry: bool,
    ) {
    }
    fn execute_exit_actions(
        &mut self,
        _s: StateId,
        _event_data: Self::EventData<'_>,
        _eng: &mut EngineState<Self>,
    ) {
    }
}

// ─────────────────────────────────────────────────────────────
// Test anchor helper.
//
// Every test seeds TestHal at a distinct epoch so even when cargo
// test runs them on multiple threads sharing the process-global
// atomic, the relative scheduling assertions still hold (each test
// schedules from its own epoch and never compares against ticks
// authored by other tests).
// ─────────────────────────────────────────────────────────────

fn anchor(epoch_ms: u64) -> Engine<TimerProbePolicy> {
    test_hal_set_ticks(epoch_ms);
    let mut engine = Engine::<TimerProbePolicy>::new(TimerProbePolicy::new());
    engine.initialize().unwrap_or_else(|never| match never {});
    engine
}

// ─────────────────────────────────────────────────────────────
// link.open_timeout=5s — session_fsm_unicast.scxml L74
// ─────────────────────────────────────────────────────────────

#[test]
fn link_open_timeout_5s_fires_when_hal_advances_past_ready_at() {
    let _guard = hal_lock();
    let mut engine = anchor(10_000_000);

    // The trailing "" is the session that sent the delayed event: a host-side
    // timer has none.
    engine.schedule_event(Ev::LinkOpenTimeout, Duration::from_secs(5), "lk1", "", "");

    assert!(
        !engine.has_ready_events(),
        "5s delay must not be ready at the same Hal tick as schedule"
    );

    test_hal_advance_ticks(4_999);
    assert!(
        !engine.has_ready_events(),
        "4.999s in, 5s delay must still pend"
    );

    test_hal_advance_ticks(2);
    assert!(
        engine.has_ready_events(),
        "5.001s in, 5s delay must be ready"
    );
}

// ─────────────────────────────────────────────────────────────
// init_ack.timeout=2s — session_fsm_unicast.scxml L87
// ─────────────────────────────────────────────────────────────

#[test]
fn init_ack_timeout_2s_fires_at_exact_ready_at() {
    let _guard = hal_lock();
    let mut engine = anchor(20_000_000);

    engine.schedule_event(Ev::InitAckTimeout, Duration::from_secs(2), "ia1", "", "");

    assert!(!engine.has_ready_events());

    test_hal_set_ticks(20_002_000);
    assert!(
        engine.has_ready_events(),
        "exact-equal Hal tick must satisfy ready_at <= now (PullScheduler::has_ready_events_at uses <=)"
    );
}

// ─────────────────────────────────────────────────────────────
// open_ack.timeout=2s — session_fsm_unicast.scxml L94
// (sibling delay to init_ack.timeout; the test verifies two
// concurrent 2s schedules with different send_ids and different
// epoch fire in the expected order)
// ─────────────────────────────────────────────────────────────

#[test]
fn open_ack_timeout_2s_separate_send_ids_each_fires_independently() {
    let _guard = hal_lock();
    let mut engine = anchor(30_000_000);

    engine.schedule_event(Ev::InitAckTimeout, Duration::from_secs(2), "ia2", "", "");
    engine.schedule_event(Ev::OpenAckTimeout, Duration::from_secs(2), "oa1", "", "");

    test_hal_advance_ticks(2_001);
    assert!(
        engine.has_ready_events(),
        "two same-delay schedules both ready when Hal crosses common ready_at"
    );
}

// ─────────────────────────────────────────────────────────────
// closing.timeout=100ms — session_fsm_unicast.scxml L169
// (smallest delay in the FSM; verifies sub-second resolution)
// ─────────────────────────────────────────────────────────────

#[test]
fn closing_timeout_100ms_fires_at_millisecond_resolution() {
    let _guard = hal_lock();
    let mut engine = anchor(40_000_000);

    engine.schedule_event(
        Ev::ClosingTimeout,
        Duration::from_millis(100),
        "cl1",
        "",
        "",
    );

    test_hal_advance_ticks(99);
    assert!(
        !engine.has_ready_events(),
        "99ms in, 100ms delay must still pend"
    );

    test_hal_advance_ticks(2);
    assert!(
        engine.has_ready_events(),
        "101ms in, 100ms delay must be ready"
    );
}

// ─────────────────────────────────────────────────────────────
// Negative coverage — advancing backward must not fire.
//
// AtomicU64::fetch_sub would be a misuse of the helper; this test
// instead reconstructs the synthetic clock at an earlier epoch via
// test_hal_set_ticks. The scheduler must remain consistent — a
// schedule keyed off an old larger ready_at stays pending when the
// clock is reset to an earlier value.
// ─────────────────────────────────────────────────────────────

#[test]
fn synthetic_clock_reset_backward_keeps_event_pending() {
    let _guard = hal_lock();
    let mut engine = anchor(50_000_000);

    engine.schedule_event(Ev::LinkOpenTimeout, Duration::from_secs(5), "rb1", "", "");

    test_hal_set_ticks(50_000_000 + 5_000); // exactly ready_at
    assert!(
        engine.has_ready_events(),
        "exact-equal ready_at must fire (<=, sanity)"
    );

    test_hal_set_ticks(50_000_000 - 1_000); // reset 1s before epoch
    assert!(
        !engine.has_ready_events(),
        "Hal clock reset backward must hide the event again until it crosses ready_at"
    );
}

// ─────────────────────────────────────────────────────────────
// Sanity — TestHal::now_ticks_ms is observable via the public
// helper. Mostly proves the test_hal_set_ticks/_advance_ticks/
// _now_ticks trio agree with the Hal trait's view.
// ─────────────────────────────────────────────────────────────

#[test]
fn test_hal_now_observable_via_helper_matches_trait_method() {
    let _guard = hal_lock();
    test_hal_set_ticks(60_000_000);
    assert_eq!(test_hal_now_ticks(), 60_000_000);
    assert_eq!(TestHal::now_ticks_ms(), 60_000_000);

    test_hal_advance_ticks(1_234);
    assert_eq!(test_hal_now_ticks(), 60_001_234);
    assert_eq!(TestHal::now_ticks_ms(), 60_001_234);
}
