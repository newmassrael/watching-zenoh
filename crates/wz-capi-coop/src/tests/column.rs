// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! A subscriber whose callbacks share one machine, held as a column of its row: every entry is
//! walked under the session's lock, and what a walk kept is handed on once the lock is let go of.
//! The column's place goes once, after the last of the engine's reaches of it: its row, and each
//! get and job it owns.
//!
//! Each test runs in the simulated world (`tests::sim`): the router stand-in answers on the
//! test's own thread, and the world's clock moves only as the test moves it.

#[cfg(feature = "ticker")]
use std::sync::atomic::AtomicPtr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use wz_capi_port::column::{Column, Entry, Side};
use wz_capi_port::{EntityRow, SessionEngine, SubscriberSink, WireKey};
use wz_session_core::locality::Locality;
use wz_session_core::sink::SampleRef;

use super::sim::{Sim, SimEngine};
use super::{CatchAll, Command};

/// The seed of the world every test here runs in.
const SEED: u64 = 0x5eed_c01a;

/// The engine of these tests: a session of the simulated world.
type Engine = SimEngine;

/// A machine that keeps the payload of each sample of its own row it is walked with and hands
/// them on in order, and records what its side rows were walked with.
struct Machine {
    /// What it handed the program, in order.
    handed: Mutex<Vec<String>>,
    /// What its walks kept, in order, until a hand-out takes it.
    kept: Mutex<Vec<String>>,
    /// What its side rows were walked with, as each came.
    sides: Mutex<Vec<String>>,
    /// How many walks were made.
    walks: AtomicUsize,
}

/// The let-go of a test's place: counts its runs in the counter it names.
unsafe fn count_let_go(at: *mut core::ffi::c_void) {
    // SAFETY: the node names a counter the test leaked.
    unsafe { &*at.cast::<AtomicUsize>() }.fetch_add(1, Ordering::SeqCst);
}

/// A place's life whose let-go counts its runs, and its counter, both leaked so they stand until
/// it runs.
pub(super) fn counted_life() -> (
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
fn declared<E: SessionEngine>(
    engine: &impl core::ops::Deref<Target = E>,
    keyexpr: &str,
) -> EntityRow {
    engine
        .declare_entity_on_wire(
            keyexpr,
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Subscriber {
                allowed_origin: Locality::Any,
                sink: SubscriberSink::shared(|_: &SampleRef<'_>| {}),
            },
        )
        .expect("the session declares the subscriber")
        .id
}

/// A column over a leaked machine, which no test here walks.
pub(super) fn leaked_column() -> Column {
    leaked_machine().1
}

/// As [`leaked_column`], with the machine to read.
fn leaked_machine() -> (&'static Machine, Column) {
    let machine: &'static Machine = Box::leak(Box::new(Machine {
        handed: Mutex::default(),
        kept: Mutex::default(),
        sides: Mutex::default(),
        walks: AtomicUsize::new(0),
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
unsafe fn walk(at: *mut core::ffi::c_void, entry: Entry<'_>, _now_ms: u64) {
    // SAFETY: the column's place is a machine the test leaked.
    let machine = unsafe { &*at.cast::<Machine>() };
    machine.walks.fetch_add(1, Ordering::SeqCst);
    match entry {
        Entry::Sample(sample) => {
            let payload = String::from_utf8(sample.payload.to_vec()).expect("text");
            machine.kept.lock().unwrap().push(payload);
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
        _ => {}
    }
}

/// The machine's hand: what its walks kept, in order. The sample a hand-out is lent is the one
/// the walk before it was made with.
unsafe fn hand(at: *mut core::ffi::c_void, lent: Option<&SampleRef<'_>>) {
    // SAFETY: as `walk`'s.
    let machine = unsafe { &*at.cast::<Machine>() };
    let kept = core::mem::take(&mut *machine.kept.lock().unwrap());
    if let Some(lent) = lent {
        let lent = String::from_utf8(lent.payload.to_vec()).expect("text");
        assert_eq!(
            kept.last(),
            Some(&lent),
            "a hand-out is lent its walk's sample"
        );
    }
    machine.handed.lock().unwrap().extend(kept);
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
            .attach_column(undeclared, leaked_column(), first)
            .expect("a subscriber of the session holds a column");
        engine
            .attach_column(background, leaked_column(), second)
            .expect("a subscriber of the session holds a column");
        assert!(
            engine
                .attach_column(undeclared, leaked_column(), refused)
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
    _reply: &wz_session_core::reply_sink::ReplyRef<'_>,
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
    let column = leaked_column();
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
/// That test's engine and the subscriber's row its job tears down, once.
#[cfg(feature = "ticker")]
static JOB_ENGINE: AtomicPtr<Engine> = AtomicPtr::new(core::ptr::null_mut());
#[cfg(feature = "ticker")]
static JOB_ROW: Mutex<Option<EntityRow>> = Mutex::new(None);

/// The owned job's run: tears the subscriber down from inside it, the row undeclared and the job
/// stopped, which does not wait for the run it is made in, then reads the place.
#[cfg(feature = "ticker")]
unsafe fn job_tears_down(owner: *mut core::ffi::c_void) -> bool {
    // SAFETY: the owner is the column's place, a machine the test leaked.
    let machine = unsafe { &*owner.cast::<Machine>() };
    if let Some(row) = JOB_ROW.lock().unwrap().take() {
        // SAFETY: the engine outlives every run of its jobs the test makes.
        let engine = unsafe { &*JOB_ENGINE.load(Ordering::SeqCst) };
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
    let column = leaked_column();
    let (life, runs) = counted_life();
    let _ = JOB_RUNS.set(runs);
    JOB_ENGINE.store(
        core::ptr::from_ref::<Engine>(&engine).cast_mut(),
        Ordering::SeqCst,
    );
    *JOB_ROW.lock().unwrap() = Some(row);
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

/// A let-go that tells it began, waits for its release, then counts its run.
#[cfg(all(feature = "ticker", feature = "threads"))]
struct SlowLetGo {
    entered: Mutex<std::sync::mpsc::Sender<()>>,
    release: Mutex<std::sync::mpsc::Receiver<()>>,
    runs: AtomicUsize,
}

/// [`SlowLetGo`]'s let-go.
#[cfg(all(feature = "ticker", feature = "threads"))]
unsafe fn slow_let_go(at: *mut core::ffi::c_void) {
    // SAFETY: the node names a `SlowLetGo` the test leaked.
    let slow = unsafe { &*at.cast::<SlowLetGo>() };
    let _ = slow.entered.lock().unwrap().send(());
    let _ = slow
        .release
        .lock()
        .unwrap()
        .recv_timeout(std::time::Duration::from_secs(5));
    slow.runs.fetch_add(1, Ordering::SeqCst);
}

/// An owned job that ends itself at its first run, so its runner lets it go.
#[cfg(all(feature = "ticker", feature = "threads"))]
unsafe fn ends_at_its_first_run(_owner: *mut core::ffi::c_void) -> bool {
    false
}

/// A column's place that a job it owns holds past the subscriber's row goes where the job's runner
/// lets the job go, on the thread that steps the session; the engine's join of its let-goes, made
/// on another thread as a teardown makes it after its retractions, returns once that let-go ran.
/// The CONTROL is the undeclaration of the row, which returns with the place standing. Turned red
/// by a join that waits for no let-go a runner owes (`Owing` not taken around the job's let-go,
/// or `join_let_gos` left to the port's answer).
#[cfg(all(feature = "ticker", feature = "threads"))]
#[test]
fn the_join_of_the_let_goes_waits_for_a_place_a_jobs_runner_lets_go_on_another_thread() {
    use std::sync::mpsc::{channel, RecvTimeoutError};
    use std::time::Duration;

    let router = super::Router::start(CatchAll::None);
    let engine = super::open(&router);
    let (entered, inside) = channel::<()>();
    let (release, released) = channel::<()>();
    let slow: &'static SlowLetGo = Box::leak(Box::new(SlowLetGo {
        entered: Mutex::new(entered),
        release: Mutex::new(released),
        runs: AtomicUsize::new(0),
    }));
    // SAFETY: the let-go's place is leaked, and `slow_let_go` admits any thread.
    let life = unsafe {
        wz_capi_port::column::ColumnLife::new(
            slow_let_go,
            core::ptr::from_ref(slow)
                .cast_mut()
                .cast::<core::ffi::c_void>(),
        )
    };
    let life = core::ptr::NonNull::from(Box::leak(Box::new(life)));
    let row = engine
        .declare_entity_on_wire(
            "demo/joined/job/sub",
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::Subscriber {
                allowed_origin: Locality::Any,
                sink: SubscriberSink::shared(|_: &SampleRef<'_>| {}),
            },
        )
        .expect("the session declares the subscriber")
        .id;
    let column = leaked_column();
    // SAFETY: the machine and the life are leaked.
    unsafe { engine.attach_column(row, column, life) }
        .expect("a subscriber of the session holds a column");
    // SAFETY: the run reads nothing of the owner, the column's place, which the job holds.
    let tick =
        unsafe { wz_capi_port::Tick::of_owner(ends_at_its_first_run, column.at().cast_mut()) };
    let id = wz_capi_port::Tickers::start_ticker(&*engine, 1, tick).expect("a job starts");
    engine.undeclare_entity(row);
    assert_eq!(
        slow.runs.load(Ordering::SeqCst),
        0,
        "CONTROL: the job holds the place past its row"
    );
    let stepping = {
        let engine = engine.clone();
        std::thread::spawn(move || {
            while slow.runs.load(Ordering::SeqCst) == 0 {
                let _ = wz_capi_port::SessionDrive::read(&*engine, false);
            }
        })
    };
    inside
        .recv_timeout(Duration::from_secs(5))
        .expect("the job's runner lets the place go");
    let (returned, joined) = channel::<usize>();
    let joining = {
        let engine = engine.clone();
        std::thread::spawn(move || {
            wz_capi_port::Tickers::stop_ticker(&*engine, id);
            engine.join_let_gos();
            let _ = returned.send(slow.runs.load(Ordering::SeqCst));
        })
    };
    assert_eq!(
        joined.recv_timeout(Duration::from_millis(200)),
        Err(RecvTimeoutError::Timeout),
        "the join waits while the let-go runs on the runner's thread"
    );
    release.send(()).expect("the let-go waits for its release");
    assert_eq!(
        joined
            .recv_timeout(Duration::from_secs(5))
            .expect("the let-go's end woke the join"),
        1,
        "the place went before the join returned"
    );
    joining.join().expect("the join returns");
    stepping.join().expect("the step returns");
    wz_capi_port::SessionDrive::close(&*engine);
}

/// A side subscription's sample is walked through the column of the subscriber its route names, as
/// that side, by the route's row where the engine hands the call. It is no entry of the
/// subscriber's own, and nothing is handed the side row itself. Turned red by a side delivery that
/// bypasses the walk (the side row's sink called, which calls nothing).
#[test]
fn a_side_rows_sample_is_walked_through_its_subscribers_column() {
    let sim = Sim::new(SEED);
    let router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    let row = declared(&engine, "demo/s/main");
    let (machine, column) = leaked_machine();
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

/// A side row is walked by its route's row and holds nothing of the column's place: a side row
/// naming a subscriber that holds no column is taken, the place goes with the subscriber's row,
/// and once. Turned red by a side row that holds the place (it outlives the subscriber's row), or
/// a let-go the side row's drop runs again.
#[test]
fn a_side_rows_hold_of_the_place_follows_the_engines_form() {
    let sim = Sim::new(SEED);
    // Kept standing for the open to reach; the test sends it nothing.
    let _router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    let row = declared(&engine, "demo/k/main");
    let (life, runs) = counted_life();
    // SAFETY: the machine and the life are leaked.
    unsafe { engine.attach_column(row, leaked_column(), life) }
        .expect("a subscriber of the session holds a column");
    let side = side_row(&engine, "demo/k/hb/**", row, Side::Heartbeat).expect("a side row");
    let plain = declared(&engine, "demo/k/plain");
    let stray = side_row(&engine, "demo/k/late/**", plain, Side::LatePublishers);
    assert!(
        stray.is_ok(),
        "walked by its route, a side row carries nothing"
    );

    engine.undeclare_entity(row);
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
/// route names, as the side subscription's samples are: a token that appears and
/// one that goes. Turned red by a change handed to the side row's sink, which calls nothing.
#[cfg(feature = "liveliness")]
#[test]
fn a_side_liveliness_rows_changes_are_walked_through_its_subscribers_column() {
    let sim = Sim::new(SEED);
    let router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    let row = declared(&engine, "demo/l/main");
    let (machine, column) = leaked_machine();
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

/// What a hand-out of [`a_columns_hand_out_is_a_delivery_of_its_session_alone`] reads: its own
/// session and another, what each hand-out saw of their deliveries, and the column of the other
/// session a hand-out walks from inside itself, once.
struct Seen {
    mine: *const super::Engine,
    other: *const super::Engine,
    saw: Mutex<Vec<(bool, bool)>>,
    nested: Mutex<Option<EntityRow>>,
}

/// The walk of a [`Seen`]: it keeps nothing.
unsafe fn walk_seen(_at: *mut core::ffi::c_void, _entry: Entry<'_>, _now_ms: u64) {}

/// The hand of a [`Seen`]: whether this thread delivers for its session and for the other, and
/// the other's column walked once from inside it.
unsafe fn hand_seen(at: *mut core::ffi::c_void, _lent: Option<&SampleRef<'_>>) {
    use wz_capi_port::EngineDeliveries;
    // SAFETY: the column's place is a `Seen` the test leaked, and its sessions stand while the
    // test walks them.
    let (seen, mine, other) = unsafe {
        let seen = &*at.cast::<Seen>();
        let mine = &*seen.mine;
        let other = &*seen.other;
        (seen, mine, other)
    };
    seen.saw
        .lock()
        .unwrap()
        .push((mine.delivers_here(), other.delivers_here()));
    let nested = seen.nested.lock().unwrap().take();
    if let Some(row) = nested {
        other.walk_column(row, Entry::GetEnd { tag: 1 });
    }
}

/// A column's hand-out runs as a delivery of the session whose column it is, and of no other
/// session, whichever thread walked it: a walk made on the test's thread, which delivers for
/// neither, hands out inside its own session's delivery alone, and the other session's column
/// walked from inside that hand-out hands out inside both. Each session stands on a router of its
/// own. Both end with the hand-out. Turned red
/// by a hand-out made outside the session's deliveries (`CoopEngine::walk_kept`), whose miss
/// callbacks an undeclaration of that session would then wait for from inside one of them.
#[test]
fn a_columns_hand_out_is_a_delivery_of_its_session_alone() {
    use wz_capi_port::EngineDeliveries;

    let (router, other_router) = (
        super::Router::start(CatchAll::None),
        super::Router::start(CatchAll::None),
    );
    let (first, second) = (super::open(&router), super::open(&other_router));
    let (first_row, second_row) = (
        declared(&first, "demo/d/one"),
        declared(&second, "demo/d/two"),
    );
    let (first_at, second_at) = (
        core::ptr::from_ref::<super::Engine>(&first),
        core::ptr::from_ref::<super::Engine>(&second),
    );
    let outer: &'static Seen = Box::leak(Box::new(Seen {
        mine: first_at,
        other: second_at,
        saw: Mutex::default(),
        nested: Mutex::new(Some(second_row)),
    }));
    let inner: &'static Seen = Box::leak(Box::new(Seen {
        mine: second_at,
        other: first_at,
        saw: Mutex::default(),
        nested: Mutex::new(None),
    }));
    for (engine, row, seen) in [(&first, first_row, outer), (&second, second_row, inner)] {
        // SAFETY: the `Seen` is leaked and read through shared borrows.
        let column = unsafe {
            Column::new(
                core::ptr::NonNull::from(seen).cast::<core::ffi::c_void>(),
                walk_seen,
                hand_seen,
            )
        };
        let (life, _) = counted_life();
        // SAFETY: the machine and the let-go are leaked.
        unsafe { engine.attach_column(row, column, life) }
            .expect("a subscriber of the session holds a column");
    }
    assert!(
        !first.delivers_here() && !second.delivers_here(),
        "CONTROL: the test's thread delivers for neither"
    );
    first.walk_column(first_row, Entry::GetEnd { tag: 1 });
    assert_eq!(
        *outer.saw.lock().unwrap(),
        [(true, false)],
        "the hand-out delivers for its own session and not for another"
    );
    assert_eq!(
        *inner.saw.lock().unwrap(),
        [(true, true)],
        "the other session's hand-out inside it delivers for both"
    );
    assert!(
        !first.delivers_here() && !second.delivers_here(),
        "each delivery ended with its hand-out"
    );
}
