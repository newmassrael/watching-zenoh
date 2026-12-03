// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The gate table of a session whose link one owner holds, or of a group's driver (the per-session
//! gate table, ruling g2): the link takes the table's gate when it is placed, and every send of its
//! session resolves the link through it.
//!
//! The table keeps `wz_session_core::row_link::GateTable`'s contract on the heap: its gate lies in
//! the table's one cell, never moved nor written whole while the table lives, and a gate's word only
//! moves forward, so a place kept past its link reads a word that is still the table's and answers
//! that the link is gone. A gate is never kept beside what holds a place on it: the drop of that
//! value would take the gate by a unique borrow while a place in it is still read.
//!
//! The table is shared by a count ([`GatesRef`]), made by what places its one link on it (an owned
//! session, a group's driver) and taken by every holder of a place on its gate (the actions' cell,
//! the link's hold), so it outlives each of them whatever order they go in. It holds one gate of
//! each word kind a session's lock may name, and one live link at a time: a link placed after the
//! one before was retired takes the gate at its next generation, which no older place names.

use core::ptr::NonNull;

use wz_session_core::row_link::{GateTable, RowGate, RowPlace};
use wz_session_core::runtime_cell::WordCell;

use crate::kept;

/// The gate table of an owned session or a group's driver: one gate for each word kind a session's
/// lock kind may name (`crate::sync::LockKind::Word`).
pub struct RuntimeGates {
    cells: RowGate<core::cell::Cell<u64>>,
    #[cfg(target_has_atomic = "64")]
    atomics: RowGate<core::sync::atomic::AtomicU64>,
}

impl RuntimeGates {
    /// A table whose gates hold no link.
    fn new() -> Self {
        Self {
            cells: RowGate::empty(),
            #[cfg(target_has_atomic = "64")]
            atomics: RowGate::empty(),
        }
    }

    /// Place `link` on the table's gate of the word kind `W`: the handle every holder of the link
    /// keeps. `None` while the gate holds a live link.
    ///
    /// # Safety
    ///
    /// As `GateTable::place`'s, and every copy of the answer is let go of before the last
    /// [`GatesRef`] on the table.
    pub unsafe fn place<W: GateWord, D: ?Sized>(&self, link: NonNull<D>) -> Option<RowPlace<D, W>> {
        // SAFETY: the gate lies in the table's cell, unmoved and never written whole while a count
        // on the table is held, which every holder of a place keeps; the rest is the caller's.
        unsafe { GateTable::over(NonNull::from(W::gate(self)), 1).place(link) }
    }

    /// How many gates of the word kind `W` hold a live link now: one or none.
    pub fn live<W: GateWord>(&self) -> usize {
        usize::from(W::gate(self).is_live())
    }
}

/// A count on a gate table, which keeps the table while it is held.
pub type GatesRef = kept::Shared<RuntimeGates>;

/// A table whose gates hold no link, counted: what an owned session or a group's driver is placed
/// on (`crate::owned_session::held_actions`), and a test that places links of its own on one. `None`
/// when the heap has no room for its count.
pub fn new_gates() -> Option<GatesRef> {
    kept::Shared::try_boxed(RuntimeGates::new()).ok()
}

/// A word a gate of a table is made of: one of the word kinds a session's lock kind names, each
/// with a gate of its own.
pub trait GateWord: WordCell + Sized {
    /// The table's gate of this word kind.
    fn gate(gates: &RuntimeGates) -> &RowGate<Self>;
}

impl GateWord for core::cell::Cell<u64> {
    fn gate(gates: &RuntimeGates) -> &RowGate<Self> {
        &gates.cells
    }
}

#[cfg(target_has_atomic = "64")]
impl GateWord for core::sync::atomic::AtomicU64 {
    fn gate(gates: &RuntimeGates) -> &RowGate<Self> {
        &gates.atomics
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::Cell;

    /// A table places one live link at a time, takes its gate again once that link is retired,
    /// and answers a place kept past its link that the link is gone. Turned red by a table that
    /// places two live links on its gate, or a gate taken again that resolves an old place.
    #[test]
    fn a_table_places_one_live_link_and_answers_a_stale_place_gone() {
        let gates = new_gates().expect("the heap has room");
        let (first, second) = (1u32, 2u32);
        // SAFETY: the links and the table lie here for the whole test.
        let place: RowPlace<u32, Cell<u64>> =
            unsafe { gates.place(NonNull::from(&first)) }.expect("the gate is free");
        assert_eq!(gates.live::<Cell<u64>>(), 1);
        assert_eq!(place.resolve(), Some(&1));
        // SAFETY: as above.
        let refused: Option<RowPlace<u32, Cell<u64>>> =
            unsafe { gates.place(NonNull::from(&second)) };
        assert!(refused.is_none(), "one live link at a time");
        assert!(place.retire());
        assert!(
            place.resolve().is_none(),
            "the link went: its place answers gone"
        );
        assert_eq!(gates.live::<Cell<u64>>(), 0);
        // SAFETY: as above.
        let next: RowPlace<u32, Cell<u64>> =
            unsafe { gates.place(NonNull::from(&second)) }.expect("the retired gate");
        assert!(
            place.resolve().is_none(),
            "the old place does not resolve the new link"
        );
        assert_eq!(next.resolve(), Some(&2));
    }
}
