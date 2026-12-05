// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! The subscribers whose callbacks share one machine on this crate's engines, held as a column of
//! the subscriber's row (`wz_capi_port::SessionApi::attach_column`): an advanced subscriber's ordering of its
//! sources. These engines call their callbacks on the threads of a runtime, with no round of
//! deliveries to order them, so each column has a lock of its own: every entry of the machine is
//! walked under it, and what the walk kept is handed on before it is let go of, so the machine's
//! hand-outs keep the order of its walks, and a callback the hand-out reaches runs with no lock of
//! the session held. A walk made from inside one of the column's own hand-outs, on the thread that
//! holds its lock, is made there, and its outs follow in the order they were kept.
//!
//! The columns are found by engine and row in one table of the process's, as the gets' undos are
//! ([`crate::fan_undo`]), which names each weakly. A column is held by each of the engine's own
//! reaches of its place: its row's callback, let go of with it after its last call, each get and
//! each job the column owns, let go of with them, and each walk under way. The last of them lets
//! the engine's hold of the place go ([`ColumnLife`]), which runs its let-go at once: this engine
//! keeps no list. A side subscription's deliveries are walked by its route's row (`Router`),
//! which holds nothing of the place.

use core::ptr::NonNull;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use wz_capi_port::column::{Column, ColumnHold, ColumnLife, Entry, Finisher};
use wz_capi_port::{EngineDeliveries, EntityRow};
use wz_platform::os;

use crate::deliveries::Deliveries;

/// One column: the machine, the lock its walks are made under, the thread that holds it, and the
/// engine's hold of its place, let go of as the last count of the column goes.
struct Held {
    column: Column,
    lock: Mutex<()>,
    /// The word of the thread that holds `lock`, or 0.
    holder: AtomicUsize,
    hold: ColumnHold,
    /// The deliveries of the engine whose column it is: each hand-out runs as one of them, as it
    /// calls the program's callbacks, so a wait of that engine made inside it reads it as such.
    deliveries: Deliveries,
    /// Said once the hold above went, which ran the place's let-go: the last field, so it is
    /// dropped after the hold ([`join_detached`]).
    gone: LetGoneOnDrop,
}

/// What says a column's place was let go of: set as it drops, after the hold of the place it
/// follows in [`Held`].
struct LetGoneOnDrop(Arc<AtomicBool>);

impl Drop for LetGoneOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

/// A thread's hold of a column's lock, its word let go of before the lock is.
struct Turn<'a> {
    holder: &'a AtomicUsize,
    _guard: MutexGuard<'a, ()>,
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        // This body runs before the guard field is dropped, so the word goes before the lock.
        self.holder.store(0, Ordering::Release);
    }
}

impl Held {
    /// Walk the machine with `entry` at the engine's time, read by `now_ms` once the walk holds
    /// the column, and hand on what it kept, under the column's lock, or inside the hold this
    /// thread has of it already; nothing once `stands` reads the row retracted.
    fn walk(&self, entry: Entry<'_>, now_ms: impl FnOnce() -> u64, stands: impl FnOnce() -> bool) {
        let lent = match &entry {
            Entry::Sample(sample) => Some(*sample),
            _ => None,
        };
        let me = os::current_word();
        let _turn = (self.holder.load(Ordering::Acquire) != me).then(|| {
            let guard = self.lock.lock().unwrap_or_else(PoisonError::into_inner);
            self.holder.store(me, Ordering::Release);
            Turn {
                holder: &self.holder,
                _guard: guard,
            }
        });
        // Read under the lock: a row retracted while this walk waited for it is walked no more.
        if !stands() {
            return;
        }
        // Read under the lock, so the column's walks see the engine's time in their order.
        let now_ms = now_ms();
        // SAFETY: the column's walks are made one at a time, under its lock or inside this
        // thread's hold of it, and the column stands while the table or a walk holds it.
        unsafe { self.column.walk(entry, now_ms) };
        self.deliveries.within(|| {
            // SAFETY: no lock of the session is held, and the column's walks and hand-outs are
            // made one at a time under its lock, save one from inside this hand-out on this thread;
            // `lent` is the sample of the walk just made.
            unsafe { self.column.hand_out(lent) }
        });
    }
}

/// A column as the table names it: by its engine's address, its row's word and its place, weakly.
struct Named {
    engine: usize,
    row: u64,
    at: usize,
    column: Weak<Held>,
}

impl Named {
    /// Whether this names the column of `row` of the engine at `engine`.
    fn is(&self, (engine, row): (usize, u64)) -> bool {
        (self.engine, self.row) == (engine, row)
    }
}

/// The columns of every engine of this crate, each named weakly: one whose holds are all gone is
/// let go of already, and its entry is dropped by the next change of the table. A column is held
/// only after the table's lock is let go of, so the last hold never goes under it.
static COLUMNS: Mutex<Vec<Named>> = Mutex::new(Vec::new());

/// The columns whose rows were retracted, by their engine's address, each with what says its place
/// was let go of: what an undeclaration of the engine joins ([`join_detached`]). One that went is
/// dropped by the next change of the list.
static GOING: Mutex<Vec<(usize, Arc<AtomicBool>)>> = Mutex::new(Vec::new());

/// The list, held.
fn going() -> MutexGuard<'static, Vec<(usize, Arc<AtomicBool>)>> {
    GOING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The table, held.
fn columns() -> MutexGuard<'static, Vec<Named>> {
    COLUMNS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Hold `column` as the machine of the subscriber `row` of the engine at `engine`, whose
/// deliveries `deliveries` are, each hand-out of it made as one of them, the engine's
/// first hold of its place taken on `life` and let go of once the row's callback, every reach held
/// with it and every walk have let the column go. `keep` lets the column go with the row's
/// callback, after its last call, and answers whether it did: `false` for a row whose callback was
/// let go of already. `false`, taking no hold and keeping nothing, for a row that holds a column
/// already or one `keep` refuses.
///
/// # Safety
/// As `wz_capi_port::SessionApi::attach_column`'s, for `column` and `life`.
pub(crate) unsafe fn attach(
    engine: *const (),
    deliveries: Deliveries,
    row: EntityRow,
    column: Column,
    life: NonNull<ColumnLife>,
    keep: impl FnOnce(Arc<dyn Send + Sync>) -> bool,
) -> bool {
    let key = (engine as usize, row.bits());
    {
        let mut table = columns();
        table.retain(|named| named.column.strong_count() != 0);
        if table.iter().any(|named| named.is(key)) {
            return false;
        }
    }
    let held = Arc::new(Held {
        column,
        lock: Mutex::new(()),
        holder: AtomicUsize::new(0),
        // SAFETY: the caller's: no hold of the place was taken, and nothing else reaches it yet.
        hold: unsafe { ColumnLife::first_hold(life, Finisher::at_once()) },
        deliveries,
        gone: LetGoneOnDrop(Arc::new(AtomicBool::new(false))),
    });
    let kept: Arc<dyn Send + Sync> = Arc::<Held>::clone(&held);
    if !keep(kept) {
        // Refused, the column was named nowhere and nothing kept it: its hold is taken back
        // untaken, and the place stays its caller's.
        if let Ok(held) = Arc::try_unwrap(held) {
            // SAFETY: the one hold of the place, which no reach was made by.
            unsafe { held.hold.take_back_first() };
        }
        return false;
    }
    columns().push(Named {
        engine: key.0,
        row: key.1,
        at: held.column.at() as usize,
        column: Arc::downgrade(&held),
    });
    true
}

/// How an engine of this crate walks a side subscription's deliveries through the column its route
/// names ([`wz_capi_port::SubscriberSink::Column`]): by the row's word, under the column's lock, at
/// the engine's time, where the engine hands the call. A side row holds nothing of the column, and a
/// route whose row went walks nothing.
#[derive(Clone, Copy)]
pub(crate) struct Router {
    engine: *const (),
    now_ms: unsafe fn(engine: *const ()) -> u64,
}

// SAFETY: the engine's address is read only by `now_ms`, which the engine admits from any thread
// for as long as it dispatches to the rows a router was made for (`Router::new`).
unsafe impl Send for Router {}
// SAFETY: as `Send`.
unsafe impl Sync for Router {}

impl Router {
    /// The router of the engine at `engine`, its time read by `now_ms(engine)`.
    ///
    /// # Safety
    /// `now_ms(engine)` may be called from any thread while the engine dispatches to the rows whose
    /// callbacks this router walks for, which it outlives.
    pub(crate) unsafe fn new(
        engine: *const (),
        now_ms: unsafe fn(engine: *const ()) -> u64,
    ) -> Self {
        Self { engine, now_ms }
    }

    /// Walk the column of `row` with `entry`.
    pub(crate) fn walk(&self, row: EntityRow, entry: Entry<'_>) {
        // SAFETY: `Self::new`'s.
        walk(self.engine, row, entry, || unsafe {
            (self.now_ms)(self.engine)
        });
    }

    /// `sink` as this engine calls it: a side subscription's route made a callback that walks
    /// its column, any other as it is.
    pub(crate) fn subscriber_sink(
        self,
        sink: wz_capi_port::SubscriberSink,
    ) -> wz_capi_port::SubscriberSink {
        match sink.column_route() {
            Some(route) => wz_capi_port::SubscriberSink::shared(move |sample| {
                self.walk(route.row, Entry::Side(route.side, &*sample));
            }),
            None => sink,
        }
    }

    /// As [`Self::subscriber_sink`], a liveliness subscription's.
    #[cfg(feature = "liveliness")]
    pub(crate) fn liveliness_sink(
        self,
        sink: wz_capi_port::LivelinessSink,
    ) -> wz_capi_port::LivelinessSink {
        match sink.column_route() {
            Some(row) => wz_capi_port::LivelinessSink::shared(move |sample| {
                self.walk(row, Entry::Token(&sample))
            }),
            None => sink,
        }
    }
}

/// The column whose place is `at`, held for a get or a job it owns, as the get's own callback is
/// called with it ([`wz_capi_port::ReplyCallback::owned_context`]) or the job's owner
/// ([`wz_capi_port::Tick::owner`]), until the engine lets that go; none for a place no column
/// stands at.
pub fn held_by(at: *const core::ffi::c_void) -> Option<Arc<dyn Send + Sync>> {
    let found = columns()
        .iter()
        .find(|named| named.at == at as usize)
        .and_then(|named| named.column.upgrade());
    found.map(|held| held as Arc<dyn Send + Sync>)
}

/// Let go of the table's name of the column of `row` of the engine at `engine`, as the row is
/// retracted: no walk finds it from here, and a walk under way holds it until it is over.
pub fn detach(engine: *const (), row: EntityRow) {
    let key = (engine as usize, row.bits());
    let mut detached = None;
    columns().retain(|named| {
        if named.is(key) {
            detached = Some(Weak::clone(&named.column));
            return false;
        }
        named.column.strong_count() != 0
    });
    // Held after the table's lock, as every hold is: one that is the last lets the place go here.
    let gone = detached
        .and_then(|column| column.upgrade())
        .map(|held| Arc::clone(&held.gone.0));
    let mut going = going();
    going.retain(|(_, gone)| !gone.load(Ordering::Acquire));
    if let Some(gone) = gone {
        going.push((key.0, gone));
    }
}

/// Return once the place of every column of the engine at `engine` whose row was retracted was
/// let go of, unless the calling thread delivers for that engine, which `session` answers for: the engine's undeclaration returns after the program's drops its column's let-go makes,
/// as zenoh-pico's undeclare waits for its closure's dropper. Its let-go runs where the last of
/// the column's holders lets it go: a job's task after its last run, a get's callback after its
/// end, a walk under way, which the undeclaration did not join. A thread inside a delivery of the
/// engine, a hand-out of one of its columns among them, waits for none of it, as what it waits for
/// may be below on its stack; one inside another engine's alone waits. This engine waits by
/// looking every millisecond, as its callbacks' releases are waited for
/// ([`crate::faces::SinkRelease::wait`]).
pub fn join_detached(engine: *const (), session: &(impl EngineDeliveries + ?Sized)) {
    let waits = !session.delivers_here();
    loop {
        let standing = {
            let mut going = going();
            going.retain(|(_, gone)| !gone.load(Ordering::Acquire));
            going.iter().any(|(of, _)| *of == engine as usize)
        };
        if !standing || !waits {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

/// Whether `held` is still the column the table names for `key`: a column whose row was retracted
/// is walked no more, by a walk that waited for its lock too.
fn stands(key: (usize, u64), held: &Arc<Held>) -> bool {
    columns()
        .iter()
        .any(|named| named.is(key) && core::ptr::eq(named.column.as_ptr(), Arc::as_ptr(held)))
}

/// Walk the column of `row` of the engine at `engine` with `entry` at the engine's time, which
/// `now_ms` reads under the column's lock; nothing for a row with none.
pub fn walk(engine: *const (), row: EntityRow, entry: Entry<'_>, now_ms: impl FnOnce() -> u64) {
    let key = (engine as usize, row.bits());
    // Held for the walk, after the table's lock: the last hold of a column, let go of here, lets
    // its place go with no lock held.
    let found = columns()
        .iter()
        .find(|named| named.is(key))
        .and_then(|named| named.column.upgrade());
    if let Some(column) = found {
        column.walk(entry, now_ms, || stands(key, &column));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::ffi::c_void;
    use core::ptr::NonNull;
    use std::sync::atomic::AtomicU64;
    use wz_session_core::sample::Sample;
    use wz_session_core::sink::SampleRef;

    /// The let-go of a test's place: counts its runs in the counter it names.
    unsafe fn count_let_go(at: *mut c_void) {
        // SAFETY: the node names a counter the test leaked.
        unsafe { &*at.cast::<AtomicUsize>() }.fetch_add(1, Ordering::SeqCst);
    }

    /// A place's life whose let-go counts its runs, and its counter, both leaked so they stand
    /// until it runs.
    fn counted_life() -> (NonNull<ColumnLife>, &'static AtomicUsize) {
        let runs: &'static AtomicUsize = Box::leak(Box::new(AtomicUsize::new(0)));
        // SAFETY: the counter is leaked, and `count_let_go` admits any thread.
        let life = unsafe {
            ColumnLife::new(
                count_let_go,
                core::ptr::from_ref(runs).cast_mut().cast::<c_void>(),
            )
        };
        (NonNull::from(Box::leak(Box::new(life))), runs)
    }

    /// What a row's callback keeps until its release, which a test lets go of by taking it out.
    type Release = Mutex<Option<Arc<dyn Send + Sync>>>;

    /// A keep into `release`, as a row whose callback stands keeps the column.
    fn keep_in(release: &Release) -> impl FnOnce(Arc<dyn Send + Sync>) -> bool + '_ {
        move |held| {
            *release.lock().unwrap() = Some(held);
            true
        }
    }

    /// A machine that keeps what each walk hands on and hands it on in order: a job's run is kept as
    /// `tick`, a sample as its entry, handed from the sample its hand-out is lent, and the first
    /// tick walks a get's end from inside its own hand-out, which is kept as `end`. `walked_ms` is
    /// the time the last walk was made at.
    struct Machine {
        kept: Mutex<Vec<&'static str>>,
        walked_ms: AtomicU64,
        handed: Mutex<Vec<String>>,
        engine: usize,
        row: EntityRow,
    }

    unsafe fn walk_machine(at: *mut c_void, entry: Entry<'_>, now_ms: u64) {
        // SAFETY: the column's place is a machine the test leaked.
        let machine = unsafe { &*at.cast::<Machine>() };
        machine.walked_ms.store(now_ms, Ordering::Relaxed);
        let kept = match entry {
            Entry::Tick(_) => "tick",
            Entry::Sample(_) => "entry",
            Entry::GetEnd { .. } => "end",
            Entry::Side(side, sample) => {
                assert_eq!(side, wz_capi_port::column::Side::Heartbeat);
                assert_eq!(sample.payload.to_vec(), b"h", "the side's own sample, lent");
                "heartbeat"
            }
            #[cfg(feature = "liveliness")]
            Entry::Token(token) => {
                assert_eq!(
                    token.keyexpr, "demo/side/l",
                    "the change the side row was told"
                );
                "token"
            }
            _ => return,
        };
        machine.kept.lock().unwrap().push(kept);
    }

    unsafe fn hand_machine(at: *mut c_void, lent: Option<&SampleRef<'_>>) {
        // SAFETY: as `walk_machine`'s.
        let machine = unsafe { &*at.cast::<Machine>() };
        loop {
            let next = {
                let mut kept = machine.kept.lock().unwrap();
                if kept.is_empty() {
                    break;
                }
                kept.remove(0)
            };
            let out = match next {
                "entry" => String::from_utf8(lent.expect("lent").payload.to_vec()).expect("text"),
                other => other.to_owned(),
            };
            let first_tick = next == "tick" && !machine.handed.lock().unwrap().contains(&out);
            machine.handed.lock().unwrap().push(out);
            if first_tick {
                walk(
                    machine.engine as *const (),
                    machine.row,
                    Entry::GetEnd { tag: 1 },
                    || 15,
                );
            }
        }
    }

    /// A column's walks hand on in the order they were made, and a walk made from inside one of
    /// its own hand-outs, on the thread that holds its lock, is made there and handed in turn; a
    /// row whose column was let go of is walked no more, and another engine's row of the same word
    /// is another column. Turned red by a walk that waits for the lock its own thread holds (the
    /// test never returns), or one that hands its outs before an earlier walk's.
    #[test]
    fn a_columns_walks_hand_on_in_their_order_and_a_nested_one_in_turn() {
        let engine = 0x10usize;
        let row = EntityRow::by_id(5);
        let machine: &'static Machine = Box::leak(Box::new(Machine {
            kept: Mutex::default(),
            walked_ms: AtomicU64::new(0),
            handed: Mutex::default(),
            engine,
            row,
        }));
        // SAFETY: the machine is leaked and read through shared borrows.
        let column = unsafe {
            Column::new(
                NonNull::from(machine).cast::<c_void>(),
                walk_machine,
                hand_machine,
            )
        };
        let (let_go, _) = counted_life();
        let release = Release::default();
        // SAFETY: the machine and the let-go are leaked.
        assert!(unsafe {
            attach(
                engine as *const (),
                Deliveries::new(),
                row,
                column,
                let_go,
                keep_in(&release),
            )
        });
        walk(
            engine as *const (),
            row,
            Entry::Tick(wz_capi_port::column::Job::Periodic),
            || 10,
        );
        assert_eq!(
            machine.walked_ms.load(Ordering::Relaxed),
            15,
            "the nested walk is made at the time it was given"
        );
        let sample = Sample::new_put("demo/c", b"1".to_vec());
        let lent = sample.record();
        walk(engine as *const (), row, Entry::Sample(&lent), || 20);
        assert_eq!(
            machine.walked_ms.load(Ordering::Relaxed),
            20,
            "a walk is made at the engine's time it is given"
        );
        walk(
            0x20 as *const (),
            row,
            Entry::Tick(wz_capi_port::column::Job::Periodic),
            || 30,
        );
        assert_eq!(
            *machine.handed.lock().unwrap(),
            ["tick", "end", "1"],
            "CONTROL: another engine's row of the same word walked nothing"
        );
        detach(engine as *const (), row);
        walk(
            engine as *const (),
            row,
            Entry::Tick(wz_capi_port::column::Job::Periodic),
            || 40,
        );
        assert_eq!(
            machine.handed.lock().unwrap().len(),
            3,
            "a column let go of is walked no more"
        );
    }

    /// A column's place is let go of once, after the row is retracted and its callback let go of,
    /// whichever comes last; an attachment refused runs nothing, for a row that holds a column or
    /// one whose callback is let go of already, and keeps no column to walk. Turned red by a place
    /// let go of at the row's retraction while its callback still holds the column (`detach`
    /// dropping a hold), or a refused attachment that runs its caller's let-go.
    #[test]
    fn a_columns_place_is_let_go_of_once_its_row_and_its_callback_are_gone() {
        let engine = 0x30usize;
        let row = EntityRow::by_id(6);
        let machine: &'static Machine = Box::leak(Box::new(Machine {
            kept: Mutex::default(),
            walked_ms: AtomicU64::new(0),
            handed: Mutex::default(),
            engine,
            row,
        }));
        // SAFETY: the machine is leaked and read through shared borrows.
        let column = unsafe {
            Column::new(
                NonNull::from(machine).cast::<c_void>(),
                walk_machine,
                hand_machine,
            )
        };
        let (let_go, runs) = counted_life();
        let release = Release::default();
        // SAFETY: the machine and the let-goes are leaked.
        assert!(unsafe {
            attach(
                engine as *const (),
                Deliveries::new(),
                row,
                column,
                let_go,
                keep_in(&release),
            )
        });
        let (second, second_runs) = counted_life();
        let other = Release::default();
        // SAFETY: as above.
        let refused = unsafe {
            attach(
                engine as *const (),
                Deliveries::new(),
                row,
                column,
                second,
                keep_in(&other),
            )
        };
        assert!(!refused, "one column a row");
        assert_eq!(
            second_runs.load(Ordering::SeqCst),
            0,
            "a refusal runs nothing"
        );
        assert!(other.lock().unwrap().is_none(), "and keeps nothing");

        detach(engine as *const (), row);
        assert_eq!(
            runs.load(Ordering::SeqCst),
            0,
            "the row's callback still holds the column"
        );
        drop(release.lock().unwrap().take());
        assert_eq!(
            runs.load(Ordering::SeqCst),
            1,
            "let go of with the callback"
        );

        let other_row = EntityRow::by_id(7);
        let (gone, gone_runs) = counted_life();
        // SAFETY: as above.
        let refused = unsafe {
            attach(
                engine as *const (),
                Deliveries::new(),
                other_row,
                column,
                gone,
                |_| false,
            )
        };
        assert!(!refused, "a row whose callback went holds no column");
        assert_eq!(
            gone_runs.load(Ordering::SeqCst),
            0,
            "and its let-go is its caller's"
        );
        walk(
            engine as *const (),
            other_row,
            Entry::Tick(wz_capi_port::column::Job::Periodic),
            || 50,
        );
        assert!(
            machine.handed.lock().unwrap().is_empty(),
            "a refused column is walked by no one"
        );
        assert_eq!(
            runs.load(Ordering::SeqCst),
            1,
            "each place is let go of once"
        );
    }

    /// A leaked machine of `engine`'s row `row` and its column.
    fn leaked_column(engine: usize, row: EntityRow) -> Column {
        leaked_machine(engine, row).1
    }

    /// As [`leaked_column`], with the machine to read.
    fn leaked_machine(engine: usize, row: EntityRow) -> (&'static Machine, Column) {
        let machine: &'static Machine = Box::leak(Box::new(Machine {
            kept: Mutex::default(),
            walked_ms: AtomicU64::new(0),
            handed: Mutex::default(),
            engine,
            row,
        }));
        // SAFETY: the machine is leaked and read through shared borrows.
        let column = unsafe {
            Column::new(
                NonNull::from(machine).cast::<c_void>(),
                walk_machine,
                hand_machine,
            )
        };
        (machine, column)
    }

    /// The time of a test's engine: fixed.
    unsafe fn now_seventy(_engine: *const ()) -> u64 {
        70
    }

    /// A side subscription's sink, as the engine calls it, walks the column of the row its route
    /// names at the engine's time, with its side and its own sample, and a side liveliness
    /// subscription's its change; a sink with no route is the program's own, as given. A side row
    /// holds nothing of the place: it goes with the subscriber's row and callback while the side
    /// sinks stand, which walk nothing after. Turned red by a side delivery handed to the sink
    /// itself, which calls nothing (`Router::subscriber_sink` returning a route's sink as it is),
    /// or a side sink that holds the place past the row's last hold.
    #[test]
    fn a_side_rows_sink_walks_its_routes_column_and_holds_none_of_it() {
        use wz_capi_port::column::Side;
        use wz_capi_port::SubscriberSink;

        let engine = 0x70usize;
        let row = EntityRow::by_id(11);
        let (machine, column) = leaked_machine(engine, row);
        let (life, runs) = counted_life();
        let release = Release::default();
        // SAFETY: the machine and the life are leaked.
        assert!(unsafe {
            attach(
                engine as *const (),
                Deliveries::new(),
                row,
                column,
                life,
                keep_in(&release),
            )
        });
        // SAFETY: `now_seventy` reads nothing, from any thread.
        let router = unsafe { Router::new(engine as *const (), now_seventy) };
        let side = router.subscriber_sink(SubscriberSink::column(row, Side::Heartbeat));
        let own = Arc::new(AtomicUsize::new(0));
        let called = Arc::clone(&own);
        let plain = router.subscriber_sink(SubscriberSink::shared(move |_| {
            called.fetch_add(1, Ordering::SeqCst);
        }));
        let sample = Sample::new_put("demo/side/h", b"h".to_vec());
        side.call(&sample.record());
        assert_eq!(*machine.handed.lock().unwrap(), ["heartbeat"]);
        assert_eq!(
            machine.walked_ms.load(Ordering::Relaxed),
            70,
            "walked at the engine's time"
        );
        plain.call(&sample.record());
        assert_eq!(
            own.load(Ordering::SeqCst),
            1,
            "CONTROL: a sink with no route is the program's"
        );
        assert_eq!(
            machine.handed.lock().unwrap().len(),
            1,
            "and walks no column"
        );
        #[cfg(feature = "liveliness")]
        {
            let token = router.liveliness_sink(wz_capi_port::LivelinessSink::column(row));
            token.call(
                wz_session_core::declare::liveliness_sample::LivelinessSample {
                    kind: wz_session_core::declare::liveliness_sample::LivelinessSampleKind::Put,
                    keyexpr: "demo/side/l",
                    token_id: 3,
                },
            );
            assert_eq!(*machine.handed.lock().unwrap(), ["heartbeat", "token"]);
        }
        let handed = machine.handed.lock().unwrap().len();

        detach(engine as *const (), row);
        drop(release.lock().unwrap().take());
        assert_eq!(
            runs.load(Ordering::SeqCst),
            1,
            "the place went with its row's last hold, the side sinks standing"
        );
        side.call(&sample.record());
        assert_eq!(
            machine.handed.lock().unwrap().len(),
            handed,
            "a route whose row went walks nothing"
        );
    }

    /// The place's let-go runs once, by whichever of the engine's holds goes last, however many
    /// threads let theirs go at once. Turned red by a release that reads the count without the
    /// fence its last one needs, or one that runs the finisher at a count other than the last.
    #[test]
    fn the_place_is_let_go_of_once_by_the_last_of_concurrent_releases() {
        let engine = 0x40usize;
        let row = EntityRow::by_id(8);
        let column = leaked_column(engine, row);
        let (life, runs) = counted_life();
        let release = Release::default();
        // SAFETY: the machine and the life are leaked.
        assert!(unsafe {
            attach(
                engine as *const (),
                Deliveries::new(),
                row,
                column,
                life,
                keep_in(&release),
            )
        });
        let threads = 8;
        let holds: Vec<_> = (0..threads)
            .map(|_| held_by(column.at()).expect("the column stands at its place"))
            .collect();
        detach(engine as *const (), row);
        drop(release.lock().unwrap().take());
        assert_eq!(runs.load(Ordering::SeqCst), 0, "eight holds stand");
        let start = Arc::new(std::sync::Barrier::new(threads));
        let joins: Vec<_> = holds
            .into_iter()
            .map(|hold| {
                let start = Arc::clone(&start);
                std::thread::spawn(move || {
                    start.wait();
                    drop(hold);
                })
            })
            .collect();
        for join in joins {
            join.join().expect("a releasing thread");
        }
        assert_eq!(runs.load(Ordering::SeqCst), 1, "let go of once");
    }

    /// What the owned get's end of [`a_gets_end_after_its_columns_row_went_reaches_a_standing_place`]
    /// saw of the let-go's runs.
    static SEEN_AT_END: AtomicUsize = AtomicUsize::new(usize::MAX);
    /// The let-go counter that test's end reads.
    static END_RUNS: std::sync::OnceLock<&'static AtomicUsize> = std::sync::OnceLock::new();

    unsafe fn reply_ignored(
        _owner: *mut c_void,
        _reply: &wz_session_core::reply_sink::ReplyRef<'_>,
    ) {
    }

    unsafe fn end_reads_runs(_owner: *mut c_void, _tag: u64) {
        let runs = END_RUNS.get().expect("set before the get ends");
        SEEN_AT_END.store(runs.load(Ordering::SeqCst), Ordering::SeqCst);
    }

    /// A get the column owns holds its place: torn down from inside a delivery, the row retracted
    /// and its callback let go of while the get still stands, as a cancellation that does not wait
    /// leaves it, the get's end comes after and finds the place standing, and the place goes with
    /// it. Turned red by an owned get that holds no column (`fan_undo::owned_get` taking no hold).
    #[test]
    fn a_gets_end_after_its_columns_row_went_reaches_a_standing_place() {
        let engine = 0x50usize;
        let row = EntityRow::by_id(9);
        let column = leaked_column(engine, row);
        let (life, runs) = counted_life();
        let _ = END_RUNS.set(runs);
        let release = Release::default();
        // SAFETY: the machine and the life are leaked.
        assert!(unsafe {
            attach(
                engine as *const (),
                Deliveries::new(),
                row,
                column,
                life,
                keep_in(&release),
            )
        });
        // SAFETY: neither function reads the owner, which is the column's place.
        let callback = unsafe {
            wz_capi_port::ReplyCallback::of_owner(
                reply_ignored,
                column.at().cast_mut(),
                wz_capi_port::GetsOwner::of_place(column.at()),
                3,
                end_reads_runs,
            )
        };
        let (_own, callback) = crate::fan_undo::owned_get(None, callback);
        detach(engine as *const (), row);
        drop(release.lock().unwrap().take());
        assert_eq!(
            runs.load(Ordering::SeqCst),
            0,
            "the owned get holds the place"
        );
        drop(callback);
        assert_eq!(
            SEEN_AT_END.load(Ordering::SeqCst),
            0,
            "the get's end ran with the place standing"
        );
        assert_eq!(runs.load(Ordering::SeqCst), 1, "and the place went with it");
    }

    /// The runs of the job of [`a_jobs_run_after_its_columns_row_went_reaches_a_standing_place`],
    /// and what each saw of the let-go's runs.
    static TICK_SAW: Mutex<Vec<usize>> = Mutex::new(Vec::new());
    /// The let-go counter that test's job reads.
    static TICK_RUNS: std::sync::OnceLock<&'static AtomicUsize> = std::sync::OnceLock::new();

    unsafe fn tick_reads_runs(_owner: *mut c_void) -> bool {
        let runs = TICK_RUNS.get().expect("set before the job runs");
        TICK_SAW.lock().unwrap().push(runs.load(Ordering::SeqCst));
        true
    }

    /// A job the column owns holds its place: torn down from inside a delivery, the row retracted
    /// and its callback let go of while the job's run is still to come, as a stop that does not
    /// wait leaves it, the run finds the place standing, and the place goes as the engine lets the
    /// job go. Turned red by an owned job that holds no column (`HeldJob::of` holding none).
    #[test]
    fn a_jobs_run_after_its_columns_row_went_reaches_a_standing_place() {
        let engine = 0x60usize;
        let row = EntityRow::by_id(10);
        let column = leaked_column(engine, row);
        let (life, runs) = counted_life();
        let _ = TICK_RUNS.set(runs);
        let release = Release::default();
        // SAFETY: the machine and the life are leaked.
        assert!(unsafe {
            attach(
                engine as *const (),
                Deliveries::new(),
                row,
                column,
                life,
                keep_in(&release),
            )
        });
        // SAFETY: the job reads no owner, which is the column's place.
        let tick = unsafe { wz_capi_port::Tick::of_owner(tick_reads_runs, column.at().cast_mut()) };
        let job = crate::held_job::HeldJob::of(tick);
        detach(engine as *const (), row);
        drop(release.lock().unwrap().take());
        assert!(job.run(), "the job runs after the row went");
        job.stop(true);
        assert_eq!(*TICK_SAW.lock().unwrap(), [0], "with the place standing");
        assert_eq!(runs.load(Ordering::SeqCst), 0, "the job still holds it");
        drop(job);
        assert_eq!(runs.load(Ordering::SeqCst), 1, "and it went with the job");
    }

    /// What a hand-out of [`a_columns_hand_out_is_a_delivery_of_its_engine_alone`] reads: the
    /// deliveries of its own engine and of another, what each hand-out saw of them, and the column
    /// of the other engine a hand-out walks from inside itself, once.
    struct Seen {
        mine: Deliveries,
        other: Deliveries,
        saw: Mutex<Vec<(bool, bool)>>,
        nested: Mutex<Option<(usize, EntityRow)>>,
    }

    unsafe fn walk_seen(_at: *mut c_void, _entry: Entry<'_>, _now_ms: u64) {}

    unsafe fn hand_seen(at: *mut c_void, _lent: Option<&SampleRef<'_>>) {
        // SAFETY: the column's place is a `Seen` the test leaked.
        let seen = unsafe { &*at.cast::<Seen>() };
        seen.saw
            .lock()
            .unwrap()
            .push((seen.mine.delivers_here(), seen.other.delivers_here()));
        let nested = seen.nested.lock().unwrap().take();
        if let Some((engine, row)) = nested {
            walk(engine as *const (), row, Entry::GetEnd { tag: 1 }, || 0);
        }
    }

    /// A column's hand-out runs as a delivery of the engine whose column it is, and of no other
    /// engine: a walk made on a thread that delivers for none hands out inside its own engine's
    /// delivery alone, and the column of another engine walked from inside that hand-out hands out
    /// inside both. Both end with the hand-out. Turned red by a hand-out made outside its engine's
    /// mark (`Held::walk`), whose miss callbacks an undeclaration of that engine would then wait
    /// for from inside one of them.
    #[test]
    fn a_columns_hand_out_is_a_delivery_of_its_engine_alone() {
        let (first, second) = (Deliveries::new(), Deliveries::new());
        let (first_engine, second_engine) = (0x5a0usize, 0x5b0usize);
        let row = EntityRow::by_id(9);
        let outer: &'static Seen = Box::leak(Box::new(Seen {
            mine: first,
            other: second,
            saw: Mutex::default(),
            nested: Mutex::new(Some((second_engine, row))),
        }));
        let inner: &'static Seen = Box::leak(Box::new(Seen {
            mine: second,
            other: first,
            saw: Mutex::default(),
            nested: Mutex::new(None),
        }));
        let (first_release, second_release) = (Release::default(), Release::default());
        for (engine, deliveries, seen, release) in [
            (first_engine, first, outer, &first_release),
            (second_engine, second, inner, &second_release),
        ] {
            // SAFETY: the `Seen` is leaked and read through shared borrows.
            let column =
                unsafe { Column::new(NonNull::from(seen).cast::<c_void>(), walk_seen, hand_seen) };
            let (life, _) = counted_life();
            // SAFETY: the machine and the let-go are leaked.
            let attached = unsafe {
                attach(
                    engine as *const (),
                    deliveries,
                    row,
                    column,
                    life,
                    keep_in(release),
                )
            };
            assert!(attached);
        }
        assert!(
            !first.delivers_here() && !second.delivers_here(),
            "CONTROL: the test's thread delivers for neither"
        );
        walk(
            first_engine as *const (),
            row,
            Entry::GetEnd { tag: 1 },
            || 0,
        );
        assert_eq!(
            *outer.saw.lock().unwrap(),
            [(true, false)],
            "the hand-out delivers for its own engine and not for another"
        );
        assert_eq!(
            *inner.saw.lock().unwrap(),
            [(true, true)],
            "the other engine's hand-out inside it delivers for both"
        );
        assert!(
            !first.delivers_here() && !second.delivers_here(),
            "each delivery ended with its hand-out"
        );
        detach(first_engine as *const (), row);
        detach(second_engine as *const (), row);
    }

    /// The column of `row` of the engine at `engine`, whose deliveries `deliveries` are, retracted
    /// with its place held by a reach of the engine's (`held_by`), which the returned hold is: an
    /// undeclaration's join of the engine waits for it to go. The place's let-go counter with it.
    fn detached_and_held(
        engine: usize,
        deliveries: Deliveries,
        row: EntityRow,
    ) -> (Arc<dyn Send + Sync>, &'static AtomicUsize) {
        let column = leaked_column(engine, row);
        let (life, runs) = counted_life();
        let release = Release::default();
        // SAFETY: the machine and the life are leaked.
        assert!(unsafe {
            attach(
                engine as *const (),
                deliveries,
                row,
                column,
                life,
                keep_in(&release),
            )
        });
        let hold = held_by(column.at()).expect("the column stands at its place");
        detach(engine as *const (), row);
        drop(release.lock().unwrap().take());
        assert_eq!(
            runs.load(Ordering::SeqCst),
            0,
            "CONTROL: the hold keeps the place"
        );
        (hold, runs)
    }

    /// A join of an engine's retracted columns made inside a delivery of another engine waits for
    /// the place a reach of the first still holds, and returns once it was let go of: a thread
    /// delivering for one engine is no delivery of another. Turned red by a join that skips its
    /// wait inside any engine's delivery or hand-out (one mark for the thread, not the engine's).
    #[test]
    fn a_join_inside_another_engines_delivery_waits_for_a_held_place() {
        use std::sync::mpsc::{channel, RecvTimeoutError};
        use std::time::Duration;

        let (mine, other) = (Deliveries::new(), Deliveries::new());
        let engine = 0x7a0usize;
        let (hold, runs) = detached_and_held(engine, mine, EntityRow::by_id(11));
        let (joined, returned) = channel::<()>();
        let joining = std::thread::spawn(move || {
            other.within(|| join_detached(engine as *const (), &mine));
            let _ = joined.send(());
        });
        assert_eq!(
            returned.recv_timeout(Duration::from_millis(100)),
            Err(RecvTimeoutError::Timeout),
            "the join waits while the place is held"
        );
        drop(hold);
        returned
            .recv_timeout(Duration::from_secs(5))
            .expect("the join returns once the place was let go of");
        joining.join().expect("the joining thread");
        assert_eq!(
            runs.load(Ordering::SeqCst),
            1,
            "let go of once, before the join returned"
        );
    }

    /// A join of an engine's retracted columns made inside a delivery of that engine returns at
    /// once, the place still held: what it would wait for may be below on its stack, as a column's
    /// hand-out is, which runs as the engine's delivery. Turned red by a join that waits inside its
    /// own engine's delivery (the thread never returns here).
    #[test]
    fn a_join_inside_its_own_engines_delivery_returns_with_the_place_held() {
        use std::sync::mpsc::channel;
        use std::time::Duration;

        let mine = Deliveries::new();
        let engine = 0x7b0usize;
        let (hold, runs) = detached_and_held(engine, mine, EntityRow::by_id(12));
        let (joined, returned) = channel::<()>();
        std::thread::spawn(move || {
            mine.within(|| join_detached(engine as *const (), &mine));
            let _ = joined.send(());
        });
        returned
            .recv_timeout(Duration::from_secs(5))
            .expect("the join returns without waiting for the place");
        assert_eq!(runs.load(Ordering::SeqCst), 0, "the place is still held");
        drop(hold);
        assert_eq!(runs.load(Ordering::SeqCst), 1, "let go of by its last hold");
    }

    /// A join of an engine's columns made inside another engine's delivery, itself inside one of
    /// the first engine's, is still inside the first's and returns at once: the inner delivery
    /// hides nothing of the outer. Turned red by a mark that reads the innermost delivery alone.
    #[test]
    fn a_join_nested_in_another_engines_delivery_is_still_inside_its_own() {
        use std::sync::mpsc::channel;
        use std::time::Duration;

        let (mine, other) = (Deliveries::new(), Deliveries::new());
        let engine = 0x7c0usize;
        let (hold, runs) = detached_and_held(engine, mine, EntityRow::by_id(13));
        let (joined, returned) = channel::<()>();
        std::thread::spawn(move || {
            mine.within(|| other.within(|| join_detached(engine as *const (), &mine)));
            let _ = joined.send(());
        });
        returned
            .recv_timeout(Duration::from_secs(5))
            .expect("the join returns without waiting for the place");
        assert_eq!(runs.load(Ordering::SeqCst), 0, "the place is still held");
        drop(hold);
        assert_eq!(runs.load(Ordering::SeqCst), 1, "let go of by its last hold");
    }
}
