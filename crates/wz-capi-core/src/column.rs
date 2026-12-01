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
//! ([`crate::fan_undo`]), which names each weakly: a column is held by its row's callback, let go
//! of with it after its last call, and by each walk under way. The last of them runs the let-go of
//! the column's place, so the place goes once the row is retracted, by its undeclaration or its
//! session's end, and nothing of the engine reaches it any more.

use core::ptr::NonNull;
use std::sync::atomic::{AtomicPtr, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use wz_capi_port::column::{Ask, Column, Entry, Handed, Staged};
use wz_capi_port::{os, DeferredLetGo, EntityRow};
use wz_session_core::sample::EntityGlobalId;

/// One column: the machine, the lock its walks are made under, the thread that holds it, and the
/// let-go of its place.
struct Held {
    column: Column,
    lock: Mutex<()>,
    /// The word of the thread that holds `lock`, or 0.
    holder: AtomicUsize,
    /// Run as the last hold of the column goes; null once a refused attachment took it back.
    let_go: AtomicPtr<DeferredLetGo>,
}

impl Held {
    /// The let-go, left to the caller of an attachment that was refused.
    fn disarm(&self) {
        self.let_go.store(core::ptr::null_mut(), Ordering::Release);
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        let let_go = self.let_go.swap(core::ptr::null_mut(), Ordering::AcqRel);
        if let Some(node) = NonNull::new(let_go) {
            // SAFETY: `attach`'s caller's: the node stands until it runs, and runs once, here.
            // The last hold of the column is gone: the row's callback was let go of after its last
            // call, and no walk or hand-out of the column runs.
            unsafe { DeferredLetGo::run(node) };
        }
    }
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
    /// thread has of it already.
    fn walk(&self, entry: Entry<'_>, now_ms: impl FnOnce() -> u64) {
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

/// The columns of every engine of this crate, by the engine's address and the row's word, each
/// named weakly: one whose holds are all gone is let go of already, and its entry is dropped by
/// the next change of the table.
static COLUMNS: Mutex<Vec<(usize, u64, Weak<Held>)>> = Mutex::new(Vec::new());

/// The table, held.
fn columns() -> MutexGuard<'static, Vec<(usize, u64, Weak<Held>)>> {
    COLUMNS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Hold `column` as the machine of the subscriber `row` of the engine at `engine`, its place
/// let go of by `let_go` once the row's callback has been let go of and no walk holds the column.
/// `keep` lets the column go with the row's callback, after its last call, and answers whether
/// it did: `false` for a row whose callback was let go of already. `false`, running nothing and
/// keeping nothing, for a row that holds a column already or one `keep` refuses.
///
/// # Safety
/// As `SessionEngine::attach_column`'s, for `column` and `let_go`.
pub unsafe fn attach(
    engine: *const (),
    row: EntityRow,
    column: Column,
    let_go: NonNull<DeferredLetGo>,
    keep: impl FnOnce(Arc<dyn Send + Sync>) -> bool,
) -> bool {
    let key = (engine as usize, row.bits());
    let held = Arc::new(Held {
        column,
        lock: Mutex::new(()),
        holder: AtomicUsize::new(0),
        let_go: AtomicPtr::new(let_go.as_ptr()),
    });
    {
        let mut table = columns();
        table.retain(|(_, _, column)| column.strong_count() != 0);
        if table.iter().any(|(at, bits, _)| (*at, *bits) == key) {
            held.disarm();
            return false;
        }
        table.push((key.0, key.1, Arc::downgrade(&held)));
    }
    let kept: Arc<dyn Send + Sync> = Arc::<Held>::clone(&held);
    if keep(kept) {
        return true;
    }
    detach(engine, row);
    held.disarm();
    false
}

/// Let go of the table's name of the column of `row` of the engine at `engine`, as the row is
/// retracted: no walk finds it from here, and a walk under way holds it until it is over.
pub fn detach(engine: *const (), row: EntityRow) {
    let key = (engine as usize, row.bits());
    columns().retain(|(at, bits, column)| (*at, *bits) != key && column.strong_count() != 0);
}

/// Walk the column of `row` of the engine at `engine` with `entry` at the engine's time, which
/// `now_ms` reads under the column's lock; nothing for a row with none.
pub fn walk(engine: *const (), row: EntityRow, entry: Entry<'_>, now_ms: impl FnOnce() -> u64) {
    let key = (engine as usize, row.bits());
    // Held for the walk, after the table's lock: the last hold of a column, let go of here, lets
    // its place go with no lock held.
    let found = columns()
        .iter()
        .find(|(at, bits, _)| (*at, *bits) == key)
        .and_then(|(_, _, column)| column.upgrade());
    if let Some(column) = found {
        column.walk(entry, now_ms);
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

    /// A let-go that counts its runs, and its counter, both leaked so they stand until it runs.
    fn counted_let_go() -> (NonNull<DeferredLetGo>, &'static AtomicUsize) {
        let runs: &'static AtomicUsize = Box::leak(Box::new(AtomicUsize::new(0)));
        // SAFETY: the counter is leaked, and `count_let_go` admits any thread.
        let node = unsafe {
            DeferredLetGo::new(
                count_let_go,
                core::ptr::from_ref(runs).cast_mut().cast::<c_void>(),
            )
        };
        (NonNull::from(Box::leak(Box::new(node))), runs)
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
        let (let_go, _) = counted_let_go();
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
        let (let_go, runs) = counted_let_go();
        let release = Release::default();
        // SAFETY: the machine and the let-goes are leaked.
        assert!(unsafe { attach(engine as *const (), row, column, let_go, keep_in(&release)) });
        let (second, second_runs) = counted_let_go();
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
        let (gone, gone_runs) = counted_let_go();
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
}
