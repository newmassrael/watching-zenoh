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
//! The columns are kept by engine and row in one table of the process's, as the gets' undos are
//! ([`crate::fan_undo`]); a row's column goes with the row's retraction.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use wz_capi_port::column::{Ask, Column, Entry, Handed, Staged};
use wz_capi_port::{os, EntityRow};
use wz_session_core::sample::EntityGlobalId;

/// One column, as the table holds it: the machine, the lock its walks are made under, and the
/// thread that holds it.
struct Held {
    column: Column,
    lock: Mutex<()>,
    /// The word of the thread that holds `lock`, or 0.
    holder: AtomicUsize,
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

/// The columns of every engine of this crate, by the engine's address and the row's word.
static COLUMNS: Mutex<Vec<(usize, u64, Arc<Held>)>> = Mutex::new(Vec::new());

/// The table, held.
fn columns() -> MutexGuard<'static, Vec<(usize, u64, Arc<Held>)>> {
    COLUMNS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Hold `column` as the machine of the subscriber `row` of the engine at `engine`: `false` for
/// a row that holds one already.
pub fn attach(engine: *const (), row: EntityRow, column: Column) -> bool {
    let mut held = columns();
    let key = (engine as usize, row.bits());
    if held.iter().any(|(at, bits, _)| (*at, *bits) == key) {
        return false;
    }
    held.push((
        key.0,
        key.1,
        Arc::new(Held {
            column,
            lock: Mutex::new(()),
            holder: AtomicUsize::new(0),
        }),
    ));
    true
}

/// Let go of the column of `row` of the engine at `engine`, as the row is retracted; a walk
/// under way holds it until it is over.
pub fn detach(engine: *const (), row: EntityRow) {
    let key = (engine as usize, row.bits());
    // Taken out under the table's lock and dropped after it.
    let gone: Vec<Arc<Held>> = {
        let mut held = columns();
        let mut gone = Vec::new();
        held.retain(|(at, bits, column)| {
            let keep = (*at, *bits) != key;
            if !keep {
                gone.push(Arc::clone(column));
            }
            keep
        });
        gone
    };
    drop(gone);
}

/// Walk the column of `row` of the engine at `engine` with `entry` at the engine's time, which
/// `now_ms` reads under the column's lock; nothing for a row with none.
pub fn walk(engine: *const (), row: EntityRow, entry: Entry<'_>, now_ms: impl FnOnce() -> u64) {
    let key = (engine as usize, row.bits());
    let found = columns()
        .iter()
        .find(|(at, bits, _)| (*at, *bits) == key)
        .map(|(_, _, column)| Arc::clone(column));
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
        assert!(attach(engine as *const (), row, column));
        assert!(
            !attach(engine as *const (), row, column),
            "one column a row"
        );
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
}
