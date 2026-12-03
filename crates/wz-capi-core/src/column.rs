// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! The subscribers whose callbacks share one machine on this crate's engines, held as a column of
//! the subscriber's row (`SessionEngine::attach_column`): an advanced subscriber's ordering of its
//! sources. These engines call their callbacks on the threads of a runtime, with no round of
//! deliveries to order them, so each column has a lock of its own: every entry of the machine is
//! walked under it, and what the walk kept is handed on before it is let go of, so the machine's
//! hand-outs keep the order of its walks, and a callback the hand-out reaches runs with no lock of
//! the session held. A walk made from inside one of the column's own hand-outs, on the thread that
//! holds its lock, is made there, and its outs follow in the order they were kept.
//!
//! The columns are found by engine and row in one table of the process's, as the gets' undos are
//! ([`crate::fan_undo`]), which names each weakly. A column is held by each of the engine's own
//! reaches of its place: its row's callback and each side row's tied to it, let go of with them
//! after their last call, each get and each job the column owns, let go of with them, and each walk
//! under way. The last of them lets the engine's hold of the place go ([`ColumnLife`]), which runs
//! its let-go at once: this engine keeps no list.

use core::ptr::NonNull;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use wz_capi_port::column::{Ask, Column, ColumnHold, ColumnLife, Entry, Finisher, Handed, Staged};
use wz_capi_port::EntityRow;
use wz_platform::os;
use wz_session_core::sample::EntityGlobalId;

/// One column: the machine, the lock its walks are made under, the thread that holds it, and the
/// engine's hold of its place, let go of as the last count of the column goes.
struct Held {
    column: Column,
    lock: Mutex<()>,
    /// The word of the thread that holds `lock`, or 0.
    holder: AtomicUsize,
    hold: ColumnHold,
}

std::thread_local! {
    /// How many columns' locks the calling thread holds: a hand-out runs under its column's.
    static HANDING: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
}

/// Whether the calling thread hands on a column's outs now: a callback the hand-out reached runs
/// below on its stack, and a wait for a call of the column, which waits for that lock, would wait
/// for itself.
pub fn handing_here() -> bool {
    HANDING.with(|handing| handing.get() != 0)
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
        HANDING.with(|handing| handing.set(handing.get().saturating_sub(1)));
    }
}

/// What a walk stages here: everything left to the machine, which the walk's hand-out hands on.
struct Kept;

impl Staged for Kept {
    fn hand_entry(&mut self) -> bool {
        false
    }

    fn hand_held(&mut self, _at: usize) -> bool {
        false
    }

    fn tell_miss(&mut self, _source: EntityGlobalId, _nb: u32) -> bool {
        false
    }

    fn ask(&mut self, _ask: Ask) -> bool {
        false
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
            HANDING.with(|handing| handing.set(handing.get().saturating_add(1)));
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
        unsafe { self.column.walk(entry, now_ms, &mut Kept) };
        // SAFETY: no lock of the session is held, and what is handed was kept by the walk just
        // made.
        unsafe { self.column.hand_out(Handed::Kept(lent)) };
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

/// The table, held.
fn columns() -> MutexGuard<'static, Vec<Named>> {
    COLUMNS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Hold `column` as the machine of the subscriber `row` of the engine at `engine`, the engine's
/// first hold of its place taken on `life` and let go of once the row's callback, every reach held
/// with it and every walk have let the column go. `keep` lets the column go with the row's
/// callback, after its last call, and answers whether it did: `false` for a row whose callback was
/// let go of already. `false`, taking no hold and keeping nothing, for a row that holds a column
/// already or one `keep` refuses.
///
/// # Safety
/// As `SessionEngine::attach_column`'s, for `column` and `life`.
pub unsafe fn attach(
    engine: *const (),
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

/// The column of `column_row` of the engine at `engine`, held by what `keep` keeps it with: the
/// release of a side row's callback ([`wz_capi_port::SessionEngine::tie_to_column`]). `false` for
/// a row with no column, or one `keep` refuses.
pub fn tie(
    engine: *const (),
    column_row: EntityRow,
    keep: impl FnOnce(Arc<dyn Send + Sync>) -> bool,
) -> bool {
    let key = (engine as usize, column_row.bits());
    let found = columns()
        .iter()
        .find(|named| named.is(key))
        .and_then(|named| named.column.upgrade());
    found.is_some_and(|held| keep(held as Arc<dyn Send + Sync>))
}

/// The column whose place is `owner`, held for a get or a job it owns
/// ([`wz_capi_port::ReplyCallback::owner`], [`wz_capi_port::Tick::owner`]) until the engine lets
/// that go; none for an owner no column stands at.
pub fn held_by(owner: *const core::ffi::c_void) -> Option<Arc<dyn Send + Sync>> {
    let found = columns()
        .iter()
        .find(|named| named.at == owner as usize)
        .and_then(|named| named.column.upgrade());
    found.map(|held| held as Arc<dyn Send + Sync>)
}

/// Let go of the table's name of the column of `row` of the engine at `engine`, as the row is
/// retracted: no walk finds it from here, and a walk under way holds it until it is over.
pub fn detach(engine: *const (), row: EntityRow) {
    let key = (engine as usize, row.bits());
    columns().retain(|named| !named.is(key) && named.column.strong_count() != 0);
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

    /// A machine that keeps what each walk stages and hands it on in order: a job's run is kept as
    /// `tick`, a sample as its entry, and the first tick walks a get's end from inside its own
    /// hand-out, which is kept as `end`. `walked_ms` is the time the last walk was made at.
    struct Machine {
        kept: Mutex<Vec<&'static str>>,
        walked_ms: AtomicU64,
        handed: Mutex<Vec<String>>,
        engine: usize,
        row: EntityRow,
    }

    unsafe fn walk_machine(
        at: *mut c_void,
        entry: Entry<'_>,
        now_ms: u64,
        staged: &mut dyn Staged,
    ) {
        // SAFETY: the column's place is a machine the test leaked.
        let machine = unsafe { &*at.cast::<Machine>() };
        machine.walked_ms.store(now_ms, Ordering::Relaxed);
        let kept = match entry {
            Entry::Tick(_) => "tick",
            Entry::Sample(_) => {
                assert!(
                    !staged.hand_entry(),
                    "this engine takes nothing in its walk"
                );
                "entry"
            }
            Entry::GetEnd { .. } => "end",
            _ => return,
        };
        machine.kept.lock().unwrap().push(kept);
    }

    unsafe fn hand_machine(at: *mut c_void, handed: Handed<'_>) {
        // SAFETY: as `walk_machine`'s.
        let machine = unsafe { &*at.cast::<Machine>() };
        let Handed::Kept(lent) = handed else {
            return;
        };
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
        assert!(unsafe { attach(engine as *const (), row, column, let_go, keep_in(&release)) });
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
        let lent = SampleRef::of(&sample);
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
        assert!(unsafe { attach(engine as *const (), row, column, let_go, keep_in(&release)) });
        let (second, second_runs) = counted_life();
        let other = Release::default();
        // SAFETY: as above.
        let refused = unsafe { attach(engine as *const (), row, column, second, keep_in(&other)) };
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
        let refused = unsafe { attach(engine as *const (), other_row, column, gone, |_| false) };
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
        let machine: &'static Machine = Box::leak(Box::new(Machine {
            kept: Mutex::default(),
            walked_ms: AtomicU64::new(0),
            handed: Mutex::default(),
            engine,
            row,
        }));
        // SAFETY: the machine is leaked and read through shared borrows.
        unsafe {
            Column::new(
                NonNull::from(machine).cast::<c_void>(),
                walk_machine,
                hand_machine,
            )
        }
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
        assert!(unsafe { attach(engine as *const (), row, column, life, keep_in(&release)) });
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
        _reply: &dyn wz_session_core::reply_sink::ReplyView,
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
        assert!(unsafe { attach(engine as *const (), row, column, life, keep_in(&release)) });
        // SAFETY: neither function reads the owner, which is the column's place.
        let callback = unsafe {
            wz_capi_port::ReplyCallback::of_owner(
                reply_ignored,
                column.at().cast_mut(),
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
        assert!(unsafe { attach(engine as *const (), row, column, life, keep_in(&release)) });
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
}
