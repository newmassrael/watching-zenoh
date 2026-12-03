// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! A subscriber whose callbacks share one machine, held as a column of its row: every entry is
//! walked under the session's lock, what a walk hands on keeps one order with the round's samples,
//! and what the round had no room for is handed in the next round, before the link is read again.
//! The column's place goes once, after the last of the engine's reaches of it: its row, and each
//! get and job it owns.
//!
//! Each test runs in the simulated world (`tests::sim`): the router stand-in answers on the
//! test's own thread, and the world's clock moves only as the test moves it.

use std::sync::atomic::{AtomicPtr, AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;

use wz_capi_port::column::{Column, ColumnOut, Entry, Handed, Side, Staged};
use wz_capi_port::{EntityRow, SessionEngine, SubscriberSink, WireKey};
use wz_session_core::locality::Locality;
use wz_session_core::sink::SampleView;

use super::sim::{Sim, SimEngine};
use super::{CatchAll, Command};

/// The seed of the world every test here runs in.
const SEED: u64 = 0x5eed_c01a;

/// The engine of these tests: a session of the simulated world.
type Engine = SimEngine;

/// A machine that hands on each sample as it comes and, for a get's end, the record its tag names;
/// it keeps what the round refuses and stages it again when walked for it. On the first sample it
/// is handed it walks its own get's end from inside the hand, as a reply handed in a round does.
struct Machine {
    /// What it handed the program, in order.
    handed: Mutex<Vec<String>>,
    /// What the round refused, in the order staged.
    kept: Mutex<Vec<usize>>,
    /// The engine and the row, set once the column is attached.
    engine: AtomicPtr<Engine>,
    row: Mutex<Option<EntityRow>>,
    /// What its side rows were walked with, as each came.
    sides: Mutex<Vec<String>>,
    /// How many walks were made.
    walks: AtomicUsize,
    /// The engine's time the first sample and the last get's end were walked at.
    sample_ms: AtomicU64,
    end_ms: AtomicU64,
}

/// The let-go of a test's place: counts its runs in the counter it names.
unsafe fn count_let_go(at: *mut core::ffi::c_void) {
    // SAFETY: the node names a counter the test leaked.
    unsafe { &*at.cast::<AtomicUsize>() }.fetch_add(1, Ordering::SeqCst);
}

/// A place's life whose let-go counts its runs, and its counter, both leaked so they stand until
/// it runs.
fn counted_life() -> (
    core::ptr::NonNull<wz_capi_port::column::ColumnLife>,
    &'static AtomicUsize,
) {
    let runs: &'static AtomicUsize = Box::leak(Box::new(AtomicUsize::new(0)));
    // SAFETY: the counter is leaked, and `count_let_go` admits any thread.
    let life = unsafe {
        wz_capi_port::column::ColumnLife::new(
            count_let_go,
            core::ptr::from_ref(runs)
                .cast_mut()
                .cast::<core::ffi::c_void>(),
        )
    };
    (core::ptr::NonNull::from(Box::leak(Box::new(life))), runs)
}

/// A subscriber of `engine`'s on `keyexpr` whose own callback is never handed anything here.
fn declared(engine: &Engine, keyexpr: &str) -> EntityRow {
    engine
        .declare_entity_on_wire(
            keyexpr,
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Subscriber {
                allowed_origin: Locality::Any,
                sink: SubscriberSink::shared(|_: &dyn SampleView| {}),
            },
        )
        .expect("the session declares the subscriber")
        .id
}

/// A column over a leaked machine of `engine`'s row `row`, which no test here walks.
fn leaked_column(engine: &Engine, row: EntityRow) -> Column {
    leaked_machine(engine, row).1
}

/// As [`leaked_column`], with the machine to read.
fn leaked_machine(engine: &Engine, row: EntityRow) -> (&'static Machine, Column) {
    let machine: &'static Machine = Box::leak(Box::new(Machine {
        handed: Mutex::default(),
        kept: Mutex::default(),
        engine: AtomicPtr::new(core::ptr::from_ref::<Engine>(engine).cast_mut()),
        row: Mutex::new(Some(row)),
        sides: Mutex::default(),
        walks: AtomicUsize::new(0),
        sample_ms: AtomicU64::new(0),
        end_ms: AtomicU64::new(0),
    }));
    // SAFETY: the machine is leaked, and its walk and its hand read it through shared borrows.
    let column = unsafe {
        Column::new(
            core::ptr::NonNull::from(machine).cast::<core::ffi::c_void>(),
            walk,
            hand,
        )
    };
    (machine, column)
}

/// A side subscription of `engine`'s on `keyexpr`, routed to the column of `row` as its `side`.
fn side_row(
    engine: &Engine,
    keyexpr: &str,
    row: EntityRow,
    side: Side,
) -> Result<EntityRow, wz_capi_port::Refusal> {
    engine
        .declare_entity_on_wire(
            keyexpr,
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Subscriber {
                allowed_origin: Locality::Any,
                sink: SubscriberSink::column(row, side),
            },
        )
        .map(|declared| declared.id)
}

/// The machine's walk.
unsafe fn walk(at: *mut core::ffi::c_void, entry: Entry<'_>, now_ms: u64, staged: &mut dyn Staged) {
    // SAFETY: the column's place is a machine the test leaked.
    let machine = unsafe { &*at.cast::<Machine>() };
    machine.walks.fetch_add(1, Ordering::SeqCst);
    let mut kept = machine.kept.lock().unwrap();
    match entry {
        Entry::Sample(_) => {
            let _ =
                machine
                    .sample_ms
                    .compare_exchange(0, now_ms, Ordering::SeqCst, Ordering::SeqCst);
            staged.hand_entry();
        }
        Entry::GetEnd { tag } => {
            machine.end_ms.store(now_ms, Ordering::SeqCst);
            let at = usize::try_from(tag).expect("a small tag");
            if !staged.hand_held(at) {
                kept.push(at);
            }
        }
        Entry::Side(side, sample) => {
            let payload = String::from_utf8(sample.payload.to_vec()).expect("text");
            machine
                .sides
                .lock()
                .unwrap()
                .push(format!("{side:?} {payload}"));
        }
        #[cfg(feature = "liveliness")]
        Entry::Token(token) => {
            let told = format!("token {:?} {}", token.kind, token.keyexpr);
            machine.sides.lock().unwrap().push(told);
        }
        Entry::Owed => {
            let mut left = Vec::new();
            for at in kept.drain(..) {
                if !left.is_empty() || !staged.hand_held(at) {
                    left.push(at);
                }
            }
            *kept = left;
        }
        _ => {}
    }
}

/// The machine's hand.
unsafe fn hand(at: *mut core::ffi::c_void, handed: Handed<'_>) {
    // SAFETY: as `walk`'s.
    let machine = unsafe { &*at.cast::<Machine>() };
    let first = match handed {
        Handed::Entry(sample) => {
            let payload = String::from_utf8(sample.payload().to_vec()).expect("text");
            let first = payload == "1";
            machine.handed.lock().unwrap().push(payload);
            first
        }
        Handed::Out(ColumnOut::Held(at)) => {
            machine.handed.lock().unwrap().push(format!("held {at}"));
            false
        }
        _ => false,
    };
    if first {
        let engine = machine.engine.load(Ordering::SeqCst);
        let row = machine.row.lock().unwrap().expect("attached");
        // SAFETY: the engine outlives every delivery of its session the test makes.
        unsafe { &*engine }.walk_column(row, Entry::GetEnd { tag: 7 });
    }
}

/// A get's hand-out walked from inside a round's delivery, which has no room for it then, reaches
/// the program in the next round, before what the link brings after it: the samples and the get's
/// end keep the order they were walked in, and the row's own callback is never called. Turned red
/// by a walk whose refused record is dropped (no `held 7`), or one moved into the round only after
/// the link was read again (`2` before `held 7`), or a sample walked at no time of the engine's
/// (`RoundDelivery::now_ms` left unset by the step).
#[cfg(wz_round)]
#[test]
fn a_gets_hand_out_reaches_the_program_by_the_next_round_in_order() {
    let sim = Sim::new(SEED);
    let router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    let plain = std::sync::Arc::new(AtomicUsize::new(0));
    let called = plain.clone();
    let row = engine
        .declare_entity_on_wire(
            "demo/c/**",
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Subscriber {
                allowed_origin: Locality::Any,
                sink: SubscriberSink::shared(move |_: &dyn SampleView| {
                    called.fetch_add(1, Ordering::SeqCst);
                }),
            },
        )
        .expect("the session declares the subscriber")
        .id;
    let machine: &'static Machine = Box::leak(Box::new(Machine {
        handed: Mutex::default(),
        kept: Mutex::default(),
        engine: AtomicPtr::new(core::ptr::from_ref::<Engine>(&*engine).cast_mut()),
        row: Mutex::new(Some(row)),
        sides: Mutex::default(),
        walks: AtomicUsize::new(0),
        sample_ms: AtomicU64::new(0),
        end_ms: AtomicU64::new(0),
    }));
    // SAFETY: the machine is leaked, and its walk and its hand read it through shared borrows.
    let column = unsafe {
        Column::new(
            core::ptr::NonNull::from(machine).cast::<core::ffi::c_void>(),
            walk,
            hand,
        )
    };
    let (let_go, _) = counted_life();
    // SAFETY: the machine and the let-go are leaked.
    unsafe { engine.attach_column(row, column, let_go) }
        .expect("a subscriber of the session holds a column");
    sim.steps_until(&engine, 0, "the router to see the subscriber", || {
        router.seen(|s| s.declares >= 1)
    });
    // The world's clock starts at zero: moved past it, a walk made at no time of the engine's is
    // told apart from one made at the step's.
    sim.advance_ms(1_000);

    router.send(Command::Push("demo/c/a", b"1"));
    sim.steps_until(&engine, 0, "the first sample and the get's end", || {
        machine.handed.lock().unwrap().len() >= 2
    });
    router.send(Command::Push("demo/c/b", b"2"));
    sim.steps_until(&engine, 0, "the second sample", || {
        machine.handed.lock().unwrap().len() >= 3
    });
    assert_eq!(*machine.handed.lock().unwrap(), ["1", "held 7", "2"]);
    assert!(
        machine.kept.lock().unwrap().is_empty(),
        "nothing is left owed"
    );
    assert_eq!(
        plain.load(Ordering::SeqCst),
        0,
        "the row's own callback is not handed what its machine walks"
    );
    assert!(machine.walks.load(Ordering::SeqCst) >= 3);
    // The world's clock was moved past zero before the first sample was pushed.
    let (sample_ms, end_ms) = (
        machine.sample_ms.load(Ordering::SeqCst),
        machine.end_ms.load(Ordering::SeqCst),
    );
    assert_ne!(
        sample_ms, 0,
        "a dispatched sample is walked at the step's time"
    );
    assert!(
        end_ms >= sample_ms,
        "the get's end, walked after the first sample, is walked no earlier"
    );
    assert!(
        end_ms <= engine.now_ms(),
        "a walk is made at the engine's time"
    );
}

/// A column's place is let go of once, with its row: by the row's undeclaration, and by the
/// session's close for a subscriber the program never undeclared; a second column refused for a
/// row that holds one runs nothing of its caller's. Turned red by a row dropped with its let-go
/// left unrun (`SubscriberShown`'s drop), one run at once inside a delivery, or a refused
/// attachment that keeps its caller's let-go.
#[test]
fn a_columns_place_is_let_go_of_once_with_its_row() {
    let sim = Sim::new(SEED);
    let _router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    let (undeclared, background) = (declared(&engine, "demo/u"), declared(&engine, "demo/b"));
    let (first, first_runs) = counted_life();
    let (second, second_runs) = counted_life();
    let (refused, refused_runs) = counted_life();
    // SAFETY: the machines and the let-goes are leaked.
    unsafe {
        engine
            .attach_column(undeclared, leaked_column(&engine, undeclared), first)
            .expect("a subscriber of the session holds a column");
        engine
            .attach_column(background, leaked_column(&engine, background), second)
            .expect("a subscriber of the session holds a column");
        assert!(
            engine
                .attach_column(undeclared, leaked_column(&engine, undeclared), refused)
                .is_err(),
            "one column a row"
        );
    }
    assert_eq!(
        refused_runs.load(Ordering::SeqCst),
        0,
        "a refusal runs nothing"
    );

    engine.undeclare_entity(undeclared);
    assert_eq!(
        first_runs.load(Ordering::SeqCst),
        1,
        "let go of with its row"
    );
    assert_eq!(
        second_runs.load(Ordering::SeqCst),
        0,
        "CONTROL: a row that stands keeps its place"
    );

    wz_capi_port::SessionDrive::close(&*engine);
    assert_eq!(
        second_runs.load(Ordering::SeqCst),
        1,
        "the close lets a subscriber the program kept go"
    );
    drop(engine);
    assert_eq!(first_runs.load(Ordering::SeqCst), 1, "each once");
    assert_eq!(second_runs.load(Ordering::SeqCst), 1, "each once");
    assert_eq!(
        refused_runs.load(Ordering::SeqCst),
        0,
        "and the refused one never"
    );
}

/// What the owned get's end of [`a_gets_end_after_its_row_went_reaches_a_standing_place`] saw of
/// the place's let-go.
#[cfg(feature = "query")]
static GET_SAW: Mutex<Vec<usize>> = Mutex::new(Vec::new());
/// That test's let-go counter.
#[cfg(feature = "query")]
static GET_RUNS: std::sync::OnceLock<&'static AtomicUsize> = std::sync::OnceLock::new();

/// The owned get's call: the test's get is answered by no one.
#[cfg(feature = "query")]
unsafe fn no_reply(
    _owner: *mut core::ffi::c_void,
    _reply: &dyn wz_session_core::reply_sink::ReplyView,
) {
}

/// The owned get's end: what it saw of the let-go.
#[cfg(feature = "query")]
unsafe fn end_reads(_owner: *mut core::ffi::c_void, _tag: u64) {
    let runs = GET_RUNS.get().expect("set before the get");
    GET_SAW.lock().unwrap().push(runs.load(Ordering::SeqCst));
}

/// A get the column owns holds its place: the subscriber's row undeclared first, as the host's
/// teardown does, while the get still stands, the place stays; the get's end, made by the
/// cancellation after, finds it standing; and the place goes with the get. Turned red by a get row
/// that holds no column (`GetShown::holding` given none): the row's drop, its last hold, lets the
/// place go at the undeclaration, before the get's end.
#[cfg(feature = "query")]
#[test]
fn a_gets_end_after_its_row_went_reaches_a_standing_place() {
    let sim = Sim::new(SEED);
    let router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    router.send(Command::Silence);
    let row = declared(&engine, "demo/t/sub");
    let column = leaked_column(&engine, row);
    let (life, runs) = counted_life();
    let _ = GET_RUNS.set(runs);
    // SAFETY: the machine and the life are leaked.
    unsafe { engine.attach_column(row, column, life) }
        .expect("a subscriber of the session holds a column");
    // SAFETY: neither function reads the owner, the column's place, which the get holds.
    let callback = unsafe {
        wz_capi_port::ReplyCallback::of_owner(no_reply, column.at().cast_mut(), 5, end_reads)
    };
    let mut opts = wz_session_core::query_options::QueryOptions::get();
    opts.allowed_destination = Locality::Remote;
    let asked = engine.get(
        wz_capi_port::GetAsk {
            keyexpr: "demo/t/a",
            wire: &WireKey::literal(),
            of: wz_capi_port::GetOf::Query(&opts),
        },
        None,
        callback,
    );
    assert_eq!(asked, Ok(1));
    engine.undeclare_entity(row);
    assert_eq!(
        runs.load(Ordering::SeqCst),
        0,
        "the get that stands holds the place past its row"
    );
    engine.cancel_gets_of(column.at(), true);
    assert_eq!(
        *GET_SAW.lock().unwrap(),
        [0],
        "the get's end found the place standing"
    );
    assert_eq!(
        runs.load(Ordering::SeqCst),
        1,
        "and the place went with the get"
    );
}

/// What the owned job of [`a_jobs_run_after_a_teardown_it_does_not_wait_for_reaches_a_standing_place`]
/// saw of the place's let-go as it read the place after the teardown, and its id.
#[cfg(feature = "ticker")]
static JOB_SAW: Mutex<Vec<usize>> = Mutex::new(Vec::new());
/// That test's let-go counter.
#[cfg(feature = "ticker")]
static JOB_RUNS: std::sync::OnceLock<&'static AtomicUsize> = std::sync::OnceLock::new();
/// That test's job.
#[cfg(feature = "ticker")]
static JOB_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The owned job's run: tears the subscriber down from inside it, the row undeclared and the job
/// stopped, which does not wait for the run it is made in, then reads the place.
#[cfg(feature = "ticker")]
unsafe fn job_tears_down(owner: *mut core::ffi::c_void) -> bool {
    // SAFETY: the owner is the column's place, a machine the test leaked.
    let machine = unsafe { &*owner.cast::<Machine>() };
    if let Some(row) = machine.row.lock().unwrap().take() {
        // SAFETY: the engine outlives every run of its jobs the test makes.
        let engine = unsafe { &*machine.engine.load(Ordering::SeqCst) };
        engine.undeclare_entity(row);
        wz_capi_port::Tickers::stop_ticker(engine, JOB_ID.load(Ordering::SeqCst));
    }
    machine.walks.fetch_add(1, Ordering::SeqCst);
    let runs = JOB_RUNS.get().expect("set before the job");
    JOB_SAW.lock().unwrap().push(runs.load(Ordering::SeqCst));
    true
}

/// A job the column owns holds its place: torn down by a stop that does not wait for the run it
/// is made in, the run reads the place after and finds it standing; the place goes as the job's
/// row is let go of after the run. Turned red by a job row that holds no column (`Tickers::start`
/// handed none): the subscriber's row, its last hold, lets the place go inside the run.
#[cfg(feature = "ticker")]
#[test]
fn a_jobs_run_after_a_teardown_it_does_not_wait_for_reaches_a_standing_place() {
    let sim = Sim::new(SEED);
    let _router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    let row = declared(&engine, "demo/j/sub");
    let column = leaked_column(&engine, row);
    let (life, runs) = counted_life();
    let _ = JOB_RUNS.set(runs);
    // SAFETY: the machine and the life are leaked.
    unsafe { engine.attach_column(row, column, life) }
        .expect("a subscriber of the session holds a column");
    // SAFETY: the run reads the owner, the column's place, while the job holds it.
    let tick = unsafe { wz_capi_port::Tick::of_owner(job_tears_down, column.at().cast_mut()) };
    let id = wz_capi_port::Tickers::start_ticker(&*engine, 1, tick).expect("a job starts");
    JOB_ID.store(id, Ordering::SeqCst);
    sim.steps_with_time(&engine, 1, "the job to run", || {
        !JOB_SAW.lock().unwrap().is_empty()
    });
    sim.steps_with_time(&engine, 1, "the job's row to go", || {
        runs.load(Ordering::SeqCst) == 1
    });
    assert_eq!(
        JOB_SAW.lock().unwrap()[0],
        0,
        "the run read the place standing after the teardown"
    );
    assert_eq!(
        runs.load(Ordering::SeqCst),
        1,
        "and the place went with the job"
    );
}

/// A side subscription's sample is walked through the column of the subscriber its route names, as
/// that side, in every form of the engine: in rounds at the side row's dispatch, under the lock,
/// through the column it carries, and elsewhere where the engine hands the call, by the route's
/// row. It is no entry of the subscriber's own, and nothing is handed the side row itself. Turned
/// red by a side delivery that bypasses the walk (the side row's sink called, which calls nothing).
#[test]
fn a_side_rows_sample_is_walked_through_its_subscribers_column() {
    let sim = Sim::new(SEED);
    let router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    let row = declared(&engine, "demo/s/main");
    let (machine, column) = leaked_machine(&engine, row);
    let (life, _) = counted_life();
    // SAFETY: the machine and the life are leaked.
    unsafe { engine.attach_column(row, column, life) }
        .expect("a subscriber of the session holds a column");
    side_row(&engine, "demo/s/hb/**", row, Side::Heartbeat).expect("a side row of a column");
    sim.steps_until(&engine, 0, "the router to see both subscribers", || {
        router.seen(|s| s.declares >= 2)
    });

    router.send(Command::Push("demo/s/hb/a", b"h"));
    sim.steps_until(&engine, 0, "the side's sample to be walked", || {
        !machine.sides.lock().unwrap().is_empty()
    });
    assert_eq!(*machine.sides.lock().unwrap(), ["Heartbeat h"]);
    assert!(
        machine.handed.lock().unwrap().is_empty(),
        "a side's sample is no entry of the subscriber's own"
    );
}

/// A side row's hold of the column's place follows the engine's form: in rounds the side row
/// carries the column, so the place stands past the subscriber's row until the side row goes, and
/// a side row naming a subscriber that holds no column is refused; where the engine walks by the
/// route's row the side row holds nothing, and the place goes with the subscriber's row. Either
/// way it goes once its last hold does. Turned red by a carried column whose hold the side row's
/// drop keeps (the place outliving its last hold), or a side row that carries none in rounds.
#[test]
fn a_side_rows_hold_of_the_place_follows_the_engines_form() {
    let sim = Sim::new(SEED);
    // Kept standing for the open to reach; the test sends it nothing.
    let _router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    let row = declared(&engine, "demo/k/main");
    let (life, runs) = counted_life();
    // SAFETY: the machine and the life are leaked.
    unsafe { engine.attach_column(row, leaked_column(&engine, row), life) }
        .expect("a subscriber of the session holds a column");
    let side = side_row(&engine, "demo/k/hb/**", row, Side::Heartbeat).expect("a side row");
    let plain = declared(&engine, "demo/k/plain");
    let stray = side_row(&engine, "demo/k/late/**", plain, Side::LatePublishers);
    #[cfg(wz_round)]
    assert!(stray.is_err(), "in rounds a side row carries a column");
    #[cfg(not(wz_round))]
    assert!(
        stray.is_ok(),
        "walked by its route, a side row carries nothing"
    );

    engine.undeclare_entity(row);
    #[cfg(wz_round)]
    assert_eq!(
        runs.load(Ordering::SeqCst),
        0,
        "the side row holds the place past its subscriber's row"
    );
    #[cfg(not(wz_round))]
    assert_eq!(
        runs.load(Ordering::SeqCst),
        1,
        "the side row holds nothing, the place goes with its subscriber's row"
    );
    engine.undeclare_entity(side);
    assert_eq!(
        runs.load(Ordering::SeqCst),
        1,
        "the place goes once, with its last hold"
    );
}

/// A side liveliness subscription's changes are walked through the column of the subscriber its
/// route names, in every form, as the side subscription's samples are: a token that appears and
/// one that goes. Turned red by a change handed to the side row's sink, which calls nothing.
#[cfg(feature = "liveliness")]
#[test]
fn a_side_liveliness_rows_changes_are_walked_through_its_subscribers_column() {
    let sim = Sim::new(SEED);
    let router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    let row = declared(&engine, "demo/l/main");
    let (machine, column) = leaked_machine(&engine, row);
    let (life, _) = counted_life();
    // SAFETY: the machine and the life are leaked.
    unsafe { engine.attach_column(row, column, life) }
        .expect("a subscriber of the session holds a column");
    engine
        .declare_entity_on_wire(
            "demo/l/pub/**",
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::LivelinessSubscriber {
                history: false,
                sink: wz_capi_port::LivelinessSink::column(row),
            },
        )
        .expect("a side liveliness row of a column");
    sim.steps_until(&engine, 0, "the router to see the Interest", || {
        router.seen(|s| s.interests >= 1)
    });

    router.send(Command::DeclareToken(1, "demo/l/pub/a"));
    router.send(Command::UndeclareToken(1));
    sim.steps_until(&engine, 0, "both changes to be walked", || {
        machine.sides.lock().unwrap().len() >= 2
    });
    assert_eq!(
        *machine.sides.lock().unwrap(),
        ["token Put demo/l/pub/a", "token Delete demo/l/pub/a"]
    );
}
