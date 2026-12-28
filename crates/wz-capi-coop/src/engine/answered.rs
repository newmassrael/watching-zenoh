// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the program runs once an answer is over, or once there is room to go on with one
//! (`wz_capi_port::SessionApi::after_answer`): the session's table of what waits (`AnswerWaits`),
//! under its lock.
//!
//! A query's row of the plane stands until its Final left (`FinalHolds::has_row`), so a node waits
//! while its query holds a row and is run by whoever looks next: the end of the answer, or the walk
//! of what the links are owed, which sent a Final its link had no room for. The session's close runs
//! what waits still. Each is run out of the lock with nothing of the session held, since it sends.

use core::marker::PhantomData;
use core::ptr::{addr_of_mut, NonNull};

use crate::atomic::{AtomicBool, Ordering};
use wz_capi_port::{AfterAnswer, AfterRefused, EngineCallbacks, QueryRow};
use wz_platform::os::{self, Mutex};
use wz_session_core::after_answer::AnswerWaits;

use super::table_rows::{RowsHeld, UnmadeRows};

/// The rows of the queries waited for, which the engine's open hands the table's maker.
pub(super) type WaitedRows = UnmadeRows<
    wz_session_core::after_answer::WaitedQuery,
    { wz_session_core::after_answer::MOST_QUERIES },
>;

/// The nodes that wait for the Final of their queries.
pub(super) struct Answered<Abi: EngineCallbacks> {
    /// Whether a node may wait, so an answer of a session with none costs one atomic read.
    waits: AtomicBool,
    nodes: Mutex<AnswerWaits<RowsHeld>>,
    /// How the ABI runs its program's callbacks.
    _abi: PhantomData<fn() -> Abi>,
}

impl<Abi: EngineCallbacks> Answered<Abi> {
    /// A table no node waits in over `rows`, made at `at`, its lock where it stays.
    ///
    /// # Safety
    /// `at` is valid for writes of a table and aligned for it, and what it held is overwritten
    /// without being dropped. The table is not moved from `at` until it is dropped there.
    pub(super) unsafe fn init_at(at: NonNull<Self>, rows: WaitedRows) {
        let at = at.as_ptr();
        // SAFETY: the caller's contract; each field is written once, the lock where it stays.
        unsafe {
            addr_of_mut!((*at).waits).write(AtomicBool::new(false));
            os::mutex_in(NonNull::new_unchecked(addr_of_mut!((*at).nodes)), |nodes| {
                nodes.write(AnswerWaits::over(rows.table()))
            });
        }
    }

    /// Keep `node` until what it waits for of `row` has come, `waits` saying whether it has not.
    ///
    /// # Safety
    /// `AnswerWaits::keep`'s.
    pub(super) unsafe fn keep(
        &self,
        node: NonNull<AfterAnswer>,
        row: QueryRow,
        waits: impl FnOnce(QueryRow) -> bool,
    ) -> Result<(), AfterRefused> {
        let mut nodes = self.nodes.lock();
        // Told before the row is read: an answer that ends after the read finds it told, and looks.
        self.waits.store(true, Ordering::SeqCst);
        let kept = if waits(row) {
            // SAFETY: the caller's.
            unsafe { nodes.keep(node, (row.generation, row.rid)) }
        } else {
            Err(AfterRefused::Over)
        };
        self.waits.store(!nodes.is_empty(), Ordering::SeqCst);
        kept
    }

    /// Run each node of a query `over` answers for, once for the query, asked with whether the node
    /// waits for its room and not for its end. Called with nothing of the session held.
    pub(super) fn run(&self, over: &dyn Fn(bool, QueryRow) -> bool) {
        while self.waits.load(Ordering::SeqCst) {
            let mut nodes = self.nodes.lock();
            let taken =
                nodes.take_over(&|room, generation, rid| over(room, QueryRow { generation, rid }));
            self.waits.store(!nodes.is_empty(), Ordering::SeqCst);
            drop(nodes);
            let Some(after) = taken else {
                return;
            };
            Abi::run_after(after);
        }
    }

    /// Run whatever waits, and keep nothing from here on.
    #[inline(never)]
    pub(super) fn close(&self) {
        loop {
            // The lock is let go of before the node runs.
            let taken = self.nodes.lock().close();
            let Some(after) = taken else {
                return;
            };
            Abi::run_after(after);
        }
    }
}

/// A session let go of unclosed runs what waits still, which lets go of what the program handed it.
impl<Abi: EngineCallbacks> Drop for Answered<Abi> {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(all(test, feature = "std"))]
mod tests {
    use super::*;
    use core::cell::Cell;
    use std::boxed::Box;
    use wz_capi_port::PortCallbacks;

    /// A query answered already keeps nothing, and leaves an answer's end nothing to look for; one
    /// that waits is looked for until it ran, and a table let go of unclosed runs what waits. Turned
    /// red by a refusal that leaves the table to be looked through at every answer's end, one that
    /// hides a node that waits, or a table dropped with a node in it.
    #[test]
    fn a_table_is_looked_through_while_a_node_waits() {
        unsafe extern "C" fn count(context: *mut core::ffi::c_void) {
            // SAFETY: the counter below, which outlives the table.
            let ran = unsafe { &*context.cast::<Cell<u32>>() };
            ran.set(ran.get() + 1);
        }
        let ran = Cell::new(0);
        let node = AfterAnswer::new(count, core::ptr::from_ref(&ran).cast_mut().cast());
        let place = Box::into_raw(Box::new(
            core::mem::MaybeUninit::<Answered<PortCallbacks>>::uninit(),
        ));
        let place = place.cast::<Answered<PortCallbacks>>();
        // SAFETY: the box's memory is a table's, and stays where it is until the box is dropped.
        let table = unsafe {
            Answered::init_at(NonNull::new_unchecked(place), UnmadeRows::for_a_test(0xa5));
            Box::from_raw(place)
        };
        let keep = |rid, answers| {
            let row = QueryRow { generation: 1, rid };
            // SAFETY: the node outlives the table, and runs on this thread alone.
            unsafe { table.keep(NonNull::from(&node), row, |_| answers) }
        };
        assert_eq!(keep(1, false), Err(AfterRefused::Over));
        assert!(!table.waits.load(Ordering::SeqCst));
        assert_eq!(keep(2, true), Ok(()));
        assert_eq!(keep(3, false), Err(AfterRefused::Over));
        assert!(table.waits.load(Ordering::SeqCst), "one waits");
        table.run(&|_, _| false);
        assert_eq!(ran.get(), 0, "CONTROL: answered yet");
        table.run(&|_, row| row.rid == 2);
        assert_eq!(ran.get(), 1);
        assert!(!table.waits.load(Ordering::SeqCst), "nothing looked for");
        assert_eq!(keep(4, true), Ok(()));
        drop(table);
        assert_eq!(ran.get(), 2, "the drop ran what waited");
    }
}
