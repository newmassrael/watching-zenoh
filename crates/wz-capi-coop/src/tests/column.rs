// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! A subscriber whose callbacks share one machine, held as a column of its row: every entry is
//! walked in the column's turn with no lock of the session held, handing on as it goes.
//! The column's place goes once, after the last of the engine's reaches of it: its row, and each
//! get and job it owns.
//!
//! Each test runs in the simulated world (`tests::sim`): the router stand-ins answer on the
//! test's own thread, and the world's clock moves only as the test moves it. The join of the
//! let-goes made on another thread while a step lets a place go is `tests::joins_host`'s.

#[cfg(feature = "ticker")]
use std::sync::atomic::AtomicPtr;
use std::sync::atomic::{AtomicUsize, Ordering};

use wz_capi_port::column::{Column, Entry, Side};
use wz_capi_port::{EntityRow, GetOutcome, SubscriberSink, WireKey};
use wz_host_sync::Mutex;
use wz_session_core::locality::Locality;
use wz_session_core::sink::SampleRef;

use super::sim::{Sim, SimEngine};
use super::{CatchAll, Command};

/// The seed of the world every test here runs in.
const SEED: u64 = 0x5eed_c01a;

/// The engine of these tests: a session of the simulated world.
type Engine = SimEngine;

/// Where the second stand-in listens, the router of a test's second session.
const OTHER_AT: std::net::SocketAddr = std::net::SocketAddr::new(
    std::net::IpAddr::V4(std::net::Ipv4Addr::new(10, 0, 0, 4)),
    7447,
);

/// A machine that hands on the payload of each sample of its own row it is walked with, in order,
/// and records what its side rows were walked with.
pub(super) struct Machine {
    /// What it handed the program, in order.
    pub(super) handed: Mutex<Vec<String>>,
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
fn declared(engine: &Engine, keyexpr: &str) -> EntityRow {
    engine
        .declare_entity_on_wire(
            keyexpr,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(|_: &SampleRef<'_>| {}),
            ),
        )
        .expect("the session declares the subscriber")
        .id
}

/// A column over a leaked machine, which no test here walks.
pub(super) fn leaked_column() -> Column {
    leaked_machine().1
}

/// As [`leaked_column`], with the machine to read.
pub(super) fn leaked_machine() -> (&'static Machine, Column) {
    let machine: &'static Machine = Box::leak(Box::new(Machine {
        handed: Mutex::default(),
        sides: Mutex::default(),
        walks: AtomicUsize::new(0),
    }));
    // SAFETY: the machine is leaked, and its walk reads it through shared borrows.
    let column = unsafe {
        Column::new(
            core::ptr::NonNull::from(machine).cast::<core::ffi::c_void>(),
            walk,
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
            wz_capi_port::ListenerAsk::subscriber(Locality::Any, SubscriberSink::column(row, side)),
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
            machine.handed.lock().push(payload);
        }
        Entry::Side(side, sample) => {
            let payload = String::from_utf8(sample.payload.to_vec()).expect("text");
            machine.sides.lock().push(format!("{side:?} {payload}"));
        }
        #[cfg(feature = "liveliness")]
        Entry::Token(token, _) => {
            let told = format!("token {:?} {}", token.kind, token.keyexpr);
            machine.sides.lock().push(told);
        }
        _ => {}
    }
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
unsafe fn end_reads(
    _owner: *mut core::ffi::c_void,
    _tag: u64,
    _end: GetOutcome,
    _: wz_capi_port::LegsLeft<'_>,
) {
    let runs = GET_RUNS.get().expect("set before the get");
    GET_SAW.lock().push(runs.load(Ordering::SeqCst));
}

/// A get the column owns holds its place: the subscriber's row undeclared first, as the host's
/// teardown does, while the get still stands, the place stays; the get's end, made by the
/// cancellation after, finds it standing; and the place goes with the get. Turned red by a get row
/// that holds no column (`GetSink::new` given none): the row's drop, its last hold, lets the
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
    let asked = engine.issue_get(
        &wz_capi_port::GetOrder::plain(
            "demo/t/a",
            &WireKey::literal(),
            wz_capi_port::GetOf::Query(wz_session_core::query_parts::QueryAsk {
                owner: Some(wz_capi_port::GetsOwner::of_place(column.at())),
                ..opts.ask()
            }),
        ),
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
    engine.cancel_gets_of(wz_capi_port::GetsOwner::of_place(column.at()), true);
    assert_eq!(
        *GET_SAW.lock(),
        [0],
        "the get's end found the place standing"
    );
    assert_eq!(
        runs.load(Ordering::SeqCst),
        1,
        "and the place went with the get"
    );
}

/// A column's get says how many nodes the session had come to reach as it chose its links, whatever
/// the machine noted before it: none before the first link, that link after. Turned red by a get that
/// notes none (`ColumnHold::note_nodes_asked` not reached in `Session::issue_order`).
#[cfg(feature = "query")]
#[test]
fn a_columns_get_says_which_nodes_it_was_asked_of() {
    unsafe fn no_end(
        _owner: *mut core::ffi::c_void,
        _tag: u64,
        _end: GetOutcome,
        _: wz_capi_port::LegsLeft<'_>,
    ) {
    }
    let sim = Sim::new(SEED);
    let router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    router.send(Command::Silence);
    let row = declared(&engine, "demo/t/sub");
    let column = leaked_column();
    let (life, _) = counted_life();
    // SAFETY: the machine and the life are leaked.
    unsafe { engine.attach_column(row, column, life) }
        .expect("a subscriber of the session holds a column");
    // SAFETY: the life is leaked, and reached shared alone.
    let life = unsafe { life.as_ref() };
    life.note_nodes_asked(7);
    // SAFETY: neither function reads the owner, the column's place, which the get holds.
    let callback = unsafe {
        wz_capi_port::ReplyCallback::of_owner(no_reply, column.at().cast_mut(), 5, no_end)
    };
    let asked = engine.issue_get(
        &wz_capi_port::GetOrder::plain(
            "demo/t/a",
            &WireKey::literal(),
            wz_capi_port::GetOf::Query(wz_session_core::query_parts::QueryAsk::PLAIN),
        ),
        None,
        callback,
    );
    assert_eq!(asked, Ok(1));
    assert_eq!(engine.nodes_came(), 1, "CONTROL: its one link");
    assert_eq!(life.nodes_asked(), 1);
    engine.undeclare_entity(row);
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
/// That test's engine, which its job stops itself on.
#[cfg(feature = "ticker")]
static JOB_ENGINE: AtomicPtr<Engine> = AtomicPtr::new(core::ptr::null_mut());

/// The owned job's run: stops its own job, which does not wait for the run it is made in, then
/// reads the place.
#[cfg(feature = "ticker")]
unsafe fn job_stops_itself(owner: *mut core::ffi::c_void) -> bool {
    // SAFETY: the owner is the column's place, a machine the test leaked.
    let machine = unsafe { &*owner.cast::<Machine>() };
    // SAFETY: the engine outlives every run of its jobs the test makes.
    let engine = unsafe { &*JOB_ENGINE.load(Ordering::SeqCst) };
    wz_capi_port::Tickers::stop_ticker(engine, JOB_ID.load(Ordering::SeqCst));
    machine.walks.fetch_add(1, Ordering::SeqCst);
    let runs = JOB_RUNS.get().expect("set before the job");
    JOB_SAW.lock().push(runs.load(Ordering::SeqCst));
    true
}

/// A job the column owns holds its place: the subscriber's row undeclared first, while the job
/// stands, the place stays; the job's run, which stops the job from inside it and so is not
/// waited for, finds the place standing; and the place goes as the job's row is let go of after
/// the run. The row is undeclared outside any call, since a let-go inside one is put off to its
/// end whoever holds the place. Turned red by a job row that holds no column (`Tickers::start`
/// handed none): the subscriber's row, its last hold, lets the place go at the undeclaration.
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
    // SAFETY: the machine and the life are leaked.
    unsafe { engine.attach_column(row, column, life) }
        .expect("a subscriber of the session holds a column");
    // SAFETY: the run reads the owner, the column's place, while the job holds it.
    let tick = unsafe { wz_capi_port::Tick::of_owner(job_stops_itself, column.at().cast_mut()) };
    let id = wz_capi_port::Tickers::start_ticker(&*engine, 1, tick).expect("a job starts");
    JOB_ID.store(id, Ordering::SeqCst);
    engine.undeclare_entity(row);
    assert_eq!(
        runs.load(Ordering::SeqCst),
        0,
        "the job that stands holds the place past its row"
    );
    sim.steps_with_time(&engine, 1, "the job to run", || !JOB_SAW.lock().is_empty());
    sim.steps_with_time(&engine, 1, "the job's row to go", || {
        runs.load(Ordering::SeqCst) == 1
    });
    assert_eq!(
        JOB_SAW.lock()[0],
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
/// that side, by the route's row where the engine hands the call. It is no entry of the
/// subscriber's own, and nothing is handed the side row itself. Turned red by a side delivery that
/// bypasses the walk (the side row's sink called, which calls nothing).
#[test]
#[cfg(feature = "push")]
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
        !machine.sides.lock().is_empty()
    });
    assert_eq!(*machine.sides.lock(), ["Heartbeat h"]);
    assert!(
        machine.handed.lock().is_empty(),
        "a side's sample is no entry of the subscriber's own"
    );
}

/// A column is attached to and walked through a subscriber's row alone, and only while the session
/// stands: a token's row is refused one and walked through nothing, while the subscriber's is
/// walked once; a closed session refuses even its subscriber's row. Turned red by a
/// `column_row` that reads a row of another kind as a subscriber's, or an attach that reads the
/// row before it asks whether the session stands.
#[cfg(feature = "liveliness")]
#[test]
fn a_column_is_held_by_a_standing_subscribers_row_alone() {
    let sim = Sim::new(SEED);
    let _router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    let row = declared(&engine, "demo/c/sub");
    let token = engine
        .declare_entity_on_wire(
            "demo/c/token",
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::token(()),
        )
        .expect("the session declares the token")
        .id;
    let (machine, column) = leaked_machine();
    let (life, _) = counted_life();
    let (refused, refused_runs) = counted_life();
    // SAFETY: the machines and the lives are leaked.
    unsafe {
        assert!(
            matches!(
                engine.attach_column(token, leaked_column(), refused),
                Err(wz_capi_port::Refusal::NotBuilt)
            ),
            "a token's row holds no column"
        );
        engine
            .attach_column(row, column, life)
            .expect("a subscriber of the session holds a column");
    }
    assert_eq!(
        refused_runs.load(Ordering::SeqCst),
        0,
        "a refusal runs nothing"
    );

    engine.walk_column(
        token,
        Entry::GetEnd {
            tag: 1,
            end: GetOutcome::Answered,
            left: wz_capi_port::LegsLeft::none(),
        },
    );
    assert_eq!(
        machine.walks.load(Ordering::SeqCst),
        0,
        "a token's row walks nothing"
    );
    engine.walk_column(
        row,
        Entry::GetEnd {
            tag: 1,
            end: GetOutcome::Answered,
            left: wz_capi_port::LegsLeft::none(),
        },
    );
    assert_eq!(
        machine.walks.load(Ordering::SeqCst),
        1,
        "the subscriber's column is walked"
    );

    let other = declared(&engine, "demo/c/other");
    engine.close();
    let (closed, closed_runs) = counted_life();
    // SAFETY: the machine and the life are leaked.
    let answer = unsafe { engine.attach_column(other, leaked_column(), closed) };
    assert!(
        matches!(answer, Err(wz_capi_port::Refusal::Closed)),
        "a closed session holds no new column"
    );
    assert_eq!(
        closed_runs.load(Ordering::SeqCst),
        0,
        "a refusal runs nothing"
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
            wz_capi_port::ListenerAsk::liveliness_subscriber(
                false,
                wz_capi_port::LivelinessSink::column(row),
            ),
        )
        .expect("a side liveliness row of a column");
    sim.steps_until(&engine, 0, "the router to see the Interest", || {
        router.seen(|s| s.interests >= 1)
    });

    router.send(Command::DeclareToken(1, "demo/l/pub/a"));
    router.send(Command::UndeclareToken(1));
    sim.steps_until(&engine, 0, "both changes to be walked", || {
        machine.sides.lock().len() >= 2
    });
    assert_eq!(
        *machine.sides.lock(),
        ["token Put demo/l/pub/a", "token Delete demo/l/pub/a"]
    );
}

/// What a walk of [`a_columns_walk_is_a_delivery_of_its_session_alone`] reads: its own session and
/// another, what each walk saw of their deliveries, and the column of the other session a walk
/// walks from inside itself, once.
struct Seen {
    mine: *const Engine,
    other: *const Engine,
    saw: Mutex<Vec<(bool, bool)>>,
    nested: Mutex<Option<EntityRow>>,
}

/// The walk of a [`Seen`]: whether this thread delivers for its session and for the other, and
/// the other's column walked once from inside it.
unsafe fn walk_seen(at: *mut core::ffi::c_void, _entry: Entry<'_>, _now_ms: u64) {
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
        .push((mine.delivers_here(), other.delivers_here()));
    let nested = seen.nested.lock().take();
    if let Some(row) = nested {
        other.walk_column(
            row,
            Entry::GetEnd {
                tag: 1,
                end: GetOutcome::Answered,
                left: wz_capi_port::LegsLeft::none(),
            },
        );
    }
}

/// The walk of a machine that panics, its place unread.
unsafe fn walk_panicking(_at: *mut core::ffi::c_void, _entry: Entry<'_>, _now_ms: u64) {
    panic!("the walk's own panic")
}

/// A panic that unwinds out of a column's walk, where the walk's caller catches it, ends the call
/// the walk began on the subscriber's row, so the close returns and lets the column's place go. The
/// CONTROL is the walk's unwind. Turned red by a walk that ends its call only as the machine returns
/// (`EntityInHand`'s drop in `engine.rs`), whose close waits for good; the count of the calls running
/// fails first.
#[test]
fn a_panic_inside_a_columns_walk_ends_its_call_and_the_close_returns() {
    let sim = Sim::new(SEED);
    let _router = sim.stand_in(CatchAll::None);
    // Left and not closed where an assertion fails: the close would wait for the call left begun.
    let engine = core::mem::ManuallyDrop::new(sim.open(sim.config()));
    let row = declared(&engine, "demo/c/unwinds");
    let (life, runs) = counted_life();
    // SAFETY: the walk reads nothing of its place, and the let-go is leaked.
    unsafe {
        let column = Column::new(core::ptr::NonNull::dangling(), walk_panicking);
        engine.attach_column(row, column, life)
    }
    .expect("a subscriber of the session holds a column");

    let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        engine.walk_column(
            row,
            Entry::GetEnd {
                tag: 1,
                end: GetOutcome::Answered,
                left: wz_capi_port::LegsLeft::none(),
            },
        );
    }));
    assert!(unwound.is_err(), "CONTROL: the panic unwinds the walk");
    let running = engine.read_tables(|tables| {
        tables
            .entity_rows()
            .filter(|(_, row)| row.callback().running())
            .count()
    });
    assert_eq!(running, 0, "the walk's call is ended");
    drop(core::mem::ManuallyDrop::into_inner(engine));
    assert_eq!(runs.load(Ordering::SeqCst), 1, "the close let the place go");
}

/// A walk of a column made from inside one of its own, on the thread in the column's turn, reaches
/// the machine there and returns, as its session's delivery. The CONTROL is the walk around it.
/// Turned red by a turn that waits for the thread that holds it (the test never returns), or a
/// nested walk put off or dropped (`Session::walk_turn`).
#[test]
fn a_column_walked_from_inside_its_own_walk_is_walked_there() {
    let sim = Sim::new(SEED);
    let _router = sim.stand_in(CatchAll::None);
    let engine = sim.open(sim.config());
    let row = declared(&engine, "demo/d/nested");
    let at = core::ptr::from_ref::<Engine>(&engine);
    let seen: &'static Seen = Box::leak(Box::new(Seen {
        mine: at,
        other: at,
        saw: Mutex::default(),
        nested: Mutex::new(Some(row)),
    }));
    let (life, _) = counted_life();
    // SAFETY: the `Seen` and the let-go are leaked, and the `Seen` is read through shared borrows.
    unsafe {
        let column = Column::new(
            core::ptr::NonNull::from(seen).cast::<core::ffi::c_void>(),
            walk_seen,
        );
        engine.attach_column(row, column, life)
    }
    .expect("a subscriber of the session holds a column");
    engine.walk_column(
        row,
        Entry::GetEnd {
            tag: 1,
            end: GetOutcome::Answered,
            left: wz_capi_port::LegsLeft::none(),
        },
    );
    assert_eq!(
        *seen.saw.lock(),
        [(true, true), (true, true)],
        "the walk, and the one made from inside it"
    );
}

/// A column's walk runs as a delivery of the session whose column it is, and of no other session,
/// whichever thread walked it: a walk made on the test's thread, which delivers for neither, runs
/// inside its own session's delivery alone, and the other session's column walked from inside it
/// runs inside both. Each session stands on a router of its own. Both end with the walk. Turned
/// red by a walk made outside the session's deliveries (`Session::walk_turn`), whose miss
/// callbacks an undeclaration of that session would then wait for from inside one of them.
#[test]
fn a_columns_walk_is_a_delivery_of_its_session_alone() {
    use wz_capi_port::EngineDeliveries;

    let sim = Sim::new(SEED);
    let _router = sim.stand_in(CatchAll::None);
    let _other_router = sim.stand_in_as(OTHER_AT, 0xc6, CatchAll::None);
    let first = sim.open(sim.config());
    let second = sim.open(sim.config().dial(vec![format!("udp/{OTHER_AT}")]));
    let (first_row, second_row) = (
        declared(&first, "demo/d/one"),
        declared(&second, "demo/d/two"),
    );
    let (first_at, second_at) = (
        core::ptr::from_ref::<Engine>(&first),
        core::ptr::from_ref::<Engine>(&second),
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
    first.walk_column(
        first_row,
        Entry::GetEnd {
            tag: 1,
            end: GetOutcome::Answered,
            left: wz_capi_port::LegsLeft::none(),
        },
    );
    assert_eq!(
        *outer.saw.lock(),
        [(true, false)],
        "the walk delivers for its own session and not for another"
    );
    assert_eq!(
        *inner.saw.lock(),
        [(true, true)],
        "the other session's walk inside it delivers for both"
    );
    assert!(
        !first.delivers_here() && !second.delivers_here(),
        "each delivery ended with its walk"
    );
}

/// Two threads that walk one column, in every schedule of the two.
#[cfg(all(feature = "threads", feature = "model"))]
mod searches {
    use wz_host_sync::model::{scope, switch_point};

    use super::super::sim::every_schedule;
    use super::*;

    /// What a column two threads walk counts: the walks inside it now, the most there were, and
    /// how many were made.
    #[derive(Default)]
    struct Inside {
        now: AtomicUsize,
        most: AtomicUsize,
        made: AtomicUsize,
    }

    /// The walk of an [`Inside`]: the other thread may run while it is inside.
    unsafe fn walk_inside(at: *mut core::ffi::c_void, _entry: Entry<'_>, _now_ms: u64) {
        // SAFETY: the column's place is an `Inside` the test leaked.
        let inside = unsafe { &*at.cast::<Inside>() };
        let now = inside.now.fetch_add(1, Ordering::SeqCst) + 1;
        inside.most.fetch_max(now, Ordering::SeqCst);
        inside.made.fetch_add(1, Ordering::SeqCst);
        switch_point();
        inside.now.fetch_sub(1, Ordering::SeqCst);
    }

    /// One thread at a time walks a column, and each walk is made. The CONTROL is the count of the
    /// walks made. Turned red by a walk that takes no turn (`Session::walk_turn`), whose machine is
    /// then inside two walks at once.
    #[test]
    fn two_threads_walk_a_column_one_at_a_time() {
        every_schedule(|sim| {
            let _router = sim.stand_in(CatchAll::None);
            let engine = sim.open(sim.config());
            let row = declared(&engine, "demo/d/turns");
            let inside: &'static Inside = Box::leak(Box::default());
            let (life, _) = counted_life();
            // SAFETY: the `Inside` and the let-go are leaked, and the `Inside` is read through
            // shared borrows.
            unsafe {
                let column = Column::new(
                    core::ptr::NonNull::from(inside).cast::<core::ffi::c_void>(),
                    walk_inside,
                );
                engine.attach_column(row, column, life)
            }
            .expect("a subscriber of the session holds a column");
            scope(|threads| {
                let _other = threads.spawn(|| {
                    engine.walk_column(
                        row,
                        Entry::GetEnd {
                            tag: 1,
                            end: GetOutcome::Answered,
                            left: wz_capi_port::LegsLeft::none(),
                        },
                    )
                });
                engine.walk_column(
                    row,
                    Entry::GetEnd {
                        tag: 2,
                        end: GetOutcome::Answered,
                        left: wz_capi_port::LegsLeft::none(),
                    },
                );
            });
            assert_eq!(inside.made.load(Ordering::SeqCst), 2, "CONTROL: both made");
            assert_eq!(inside.most.load(Ordering::SeqCst), 1, "one at a time");
        });
    }
}

/// The machine of a column is told of the call it is walked in as a callback is: that it is the last
/// that reads the payload where no subscriber is called after it, and not where one is, so what it
/// hands the sample on to holds a buffer of shared memory alone in the first case. The CONTROL is the
/// row called after the machine's, which is told so in its place. Turned red by a walk that keeps the
/// last call from a row with a column.
#[cfg(all(feature = "transport-shm", feature = "local-subscriber"))]
#[test]
fn a_columns_machine_is_told_the_last_call_of_a_sample() {
    use std::sync::Arc;

    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::sink::LastCall;
    use wz_shm_host::shm_buffer::IssuedBuffer;

    type Told = Mutex<Vec<(&'static str, LastCall)>>;
    static TOLD: Told = Mutex::new(Vec::new());
    unsafe fn note(_at: *mut core::ffi::c_void, entry: Entry<'_>, _now_ms: u64) {
        if let Entry::Sample(sample) = entry {
            TOLD.lock().push(("the machine", sample.last_call));
        }
    }

    let sim = Sim::new(SEED);
    let _router = sim.stand_in(CatchAll::None);
    let engine = sim.open_delivering();
    let subscribed = |sink: SubscriberSink| {
        let ask = wz_capi_port::ListenerAsk::subscriber(Locality::Any, sink);
        engine
            .declare_entity_on_wire("demo/last", WireKey::literal(), None, ask)
            .expect("the session declares the subscriber")
            .id
    };
    let walked = subscribed(SubscriberSink::shared(|_: &SampleRef<'_>| {}));
    let (life, _) = counted_life();
    // SAFETY: the walk reads no place, and the life is leaked.
    unsafe {
        let column = Column::new(core::ptr::NonNull::from(&TOLD).cast(), note);
        engine.attach_column(walked, column, life)
    }
    .expect("a subscriber of the session holds a column");
    let after = subscribed(SubscriberSink::shared(|sample: &SampleRef<'_>| {
        TOLD.lock().push(("the row after it", sample.last_call));
    }));
    let own = PublishOptions::put().with_locality(Locality::SessionLocal);
    let put = || {
        let mut issued = IssuedBuffer::alloc(3).expect("the host gives a buffer");
        issued.write(b"own");
        engine
            .publish_shm_on_wire_all(
                "demo/last",
                &WireKey::literal(),
                IssuedBuffer::into_send_handle(Arc::new(issued)),
                &own,
            )
            .expect("the publish is accepted");
        core::mem::take(&mut *TOLD.lock())
    };
    assert_eq!(
        put(),
        [
            ("the machine", LastCall::ToCome),
            ("the row after it", LastCall::Now)
        ],
        "CONTROL: a row is called after the machine's"
    );
    engine.undeclare_entity(after);
    assert_eq!(put(), [("the machine", LastCall::Now)]);
}
