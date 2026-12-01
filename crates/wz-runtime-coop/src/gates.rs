// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The gate table of the sessions whose links one owner holds (the per-session gate table, ruling
//! g2): a link takes a gate of its session's table when the session is made, and every send of the
//! session resolves the link through it.
//!
//! The table keeps `wz_session_core::row_link::GateTable`'s contract on the heap: its gates lie
//! in chunks of the heap, each allocated once and never moved nor given back while the table
//! lives, and a gate's word only moves forward, so a place kept past its link reads a word that is
//! still the table's and answers that the link is gone. A gate is never kept beside what holds a
//! place on it: the drop of that value would take the gate by a unique borrow while a place in it
//! is still read.
//!
//! The table is shared by a count ([`GatesRef`]), made by what places links on it (an owned
//! session, a group's driver) and taken by every holder of a place on its gates (the actions'
//! cell, the link's hold), so it outlives each of them whatever order they go in. No runtime keeps
//! one: a build that places no link on such a table carries none.

use core::cell::RefCell;
use core::ptr::NonNull;

use wz_session_core::row_link::{HeapGates, RowPlace};
use wz_session_core::runtime_cell::WordCell;

use crate::kept;

/// How many gates a chunk of a table holds: a chunk is allocated when every gate of the chunks
/// before it holds a live link, so a table of a few links takes one.
const CHUNK_GATES: usize = 8;

/// A chunk of gates and the chunk allocated before it.
struct Chunk<W: WordCell> {
    gates: HeapGates<W>,
    next: Option<ChunkPtr<W>>,
}

/// A chunk of a list, as the list holds it.
struct ChunkPtr<W: WordCell>(NonNull<Chunk<W>>);

impl<W: WordCell> Clone for ChunkPtr<W> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<W: WordCell> Copy for ChunkPtr<W> {}

// SAFETY: a chunk is linked and unlinked under the list's critical section, and its gates are
// reached through places of the word kind `W`, from another thread only where `W` is shared
// between threads.
unsafe impl<W: WordCell + Send> Send for ChunkPtr<W> {}

/// The chunks of gates of one word kind, newest first: each allocated once and given back only with
/// the list.
pub struct GateChunks<W: WordCell> {
    head: crate::cs::Mutex<RefCell<Option<ChunkPtr<W>>>>,
}

impl<W: WordCell> GateChunks<W> {
    /// A list of no chunk.
    const fn new() -> Self {
        Self {
            head: crate::cs::Mutex::new(RefCell::new(None)),
        }
    }

    /// The newest chunk of the list.
    fn first(&self) -> Option<ChunkPtr<W>> {
        crate::cs::with(|cs| *self.head.borrow_ref(cs))
    }

    /// Place `link` on a gate of the list that holds no live link, a new chunk taken of the heap
    /// when none is free: the handle every holder of the link keeps. `None` when the heap has no
    /// room for the chunk.
    ///
    /// # Safety
    ///
    /// As `GateTable::place`'s, and every copy of the answer is let go of before the list.
    unsafe fn place<D: ?Sized>(&self, link: NonNull<D>) -> Option<RowPlace<D, W>> {
        let mut at = self.first();
        while let Some(chunk) = at {
            // SAFETY: a chunk of the list stays where it lies, written whole, until the list goes.
            let chunk = unsafe { chunk.0.as_ref() };
            // SAFETY: the caller's contract; the chunk's gates outlive every place on them, as the
            // list keeps the chunk until it goes.
            if let Some(place) = unsafe { chunk.gates.table().place(link) } {
                return Some(place);
            }
            at = chunk.next;
        }
        // Every gate holds a live link: a chunk of the heap, taken outside the critical section,
        // its first gate this link's, then made the list's newest.
        let gates = HeapGates::try_new(CHUNK_GATES)?;
        let chunk = NonNull::from(alloc::boxed::Box::leak(alloc::boxed::Box::new(Chunk {
            gates,
            next: None,
        })));
        // SAFETY: the chunk is this call's alone until it is linked below, and lies where it lies.
        let place = unsafe { chunk.as_ref().gates.table().place(link) };
        crate::cs::with(|cs| {
            let mut head = self.head.borrow_ref_mut(cs);
            // SAFETY: the chunk is not linked yet, so nothing else reads its `next`.
            unsafe { (*chunk.as_ptr()).next = *head };
            *head = Some(ChunkPtr(chunk));
        });
        place
    }

    /// How many gates of the list hold a live link now.
    fn live(&self) -> usize {
        let mut at = self.first();
        let mut live = 0usize;
        while let Some(chunk) = at {
            // SAFETY: as in `Self::place`.
            let chunk = unsafe { chunk.0.as_ref() };
            // SAFETY: the table is read here and let go of at once.
            live = live.saturating_add(unsafe { chunk.gates.table() }.live());
            at = chunk.next;
        }
        live
    }
}

impl<W: WordCell> Drop for GateChunks<W> {
    fn drop(&mut self) {
        let mut at = crate::cs::with(|cs| self.head.borrow_ref_mut(cs).take());
        while let Some(chunk) = at {
            // SAFETY: the chunk was leaked from a box by `Self::place` and is given back once, here,
            // as the list goes, after every holder of a place on its gates (the table's count).
            let chunk = unsafe { alloc::boxed::Box::from_raw(chunk.0.as_ptr()) };
            at = chunk.next;
        }
    }
}

/// The gate table of owned sessions and groups' drivers: a list of chunks for each word kind a session's
/// lock kind may name (`crate::sync::LockKind::Word`).
pub struct RuntimeGates {
    cells: GateChunks<core::cell::Cell<u64>>,
    #[cfg(target_has_atomic = "64")]
    atomics: GateChunks<core::sync::atomic::AtomicU64>,
}

impl RuntimeGates {
    /// A table of no gate.
    const fn new() -> Self {
        Self {
            cells: GateChunks::new(),
            #[cfg(target_has_atomic = "64")]
            atomics: GateChunks::new(),
        }
    }

    /// Place `link` on a gate of the table: the handle every holder of the link keeps. `None`
    /// when the heap has no room for another chunk.
    ///
    /// # Safety
    ///
    /// As `GateTable::place`'s, and every copy of the answer is let go of before the last
    /// [`GatesRef`] on the table.
    pub unsafe fn place<W: GateWord, D: ?Sized>(&self, link: NonNull<D>) -> Option<RowPlace<D, W>> {
        // SAFETY: the caller's.
        unsafe { W::chunks(self).place(link) }
    }

    /// How many gates of the word kind `W` hold a live link now.
    pub fn live<W: GateWord>(&self) -> usize {
        W::chunks(self).live()
    }
}

/// A count on a gate table, which keeps the table while it is held.
pub type GatesRef = kept::Shared<RuntimeGates>;

/// A table of no gate, counted: what an owned session or a group's driver is placed on
/// (`crate::owned_session::held_actions`), and a test that places links of its own on one. `None` when the heap
/// has no room for its count.
pub fn new_gates() -> Option<GatesRef> {
    kept::Shared::try_boxed(RuntimeGates::new()).ok()
}

/// A word a gate of a table is made of: one of the word kinds a session's lock kind
/// names, each kept in a list of its own.
pub trait GateWord: WordCell + Sized {
    /// The list of the table's gates of this word kind.
    fn chunks(gates: &RuntimeGates) -> &GateChunks<Self>;
}

impl GateWord for core::cell::Cell<u64> {
    fn chunks(gates: &RuntimeGates) -> &GateChunks<Self> {
        &gates.cells
    }
}

#[cfg(target_has_atomic = "64")]
impl GateWord for core::sync::atomic::AtomicU64 {
    fn chunks(gates: &RuntimeGates) -> &GateChunks<Self> {
        &gates.atomics
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::Cell;

    /// A table places a link on a gate of its first chunk, takes another chunk when every
    /// gate holds a live link, takes a retired gate again before it takes more of the heap, and
    /// answers a place kept past its link that the link is gone. Turned red by a table that places
    /// two links on one gate, a list that loses a chunk, or a gate taken again that resolves an old
    /// place.
    #[test]
    fn a_runtimes_table_grows_by_chunks_and_answers_a_stale_place_gone() {
        let gates = new_gates().expect("the heap has room");
        let links: alloc::vec::Vec<u32> = (0..9).collect();
        let places: alloc::vec::Vec<RowPlace<u32, Cell<u64>>> = links
            .iter()
            // SAFETY: the links and the table lie here for the whole test.
            .map(|link| unsafe { gates.place(NonNull::from(link)) }.expect("the heap has room"))
            .collect();
        assert_eq!(gates.live::<Cell<u64>>(), 9, "two chunks, nine live gates");
        for (place, link) in places.iter().zip(&links) {
            assert_eq!(place.resolve(), Some(link));
        }
        assert!(places[0].retire());
        assert!(
            places[0].resolve().is_none(),
            "the link went: its place answers gone"
        );
        let again = 41u32;
        // SAFETY: as above.
        let next: RowPlace<u32, Cell<u64>> =
            unsafe { gates.place(NonNull::from(&again)) }.expect("a retired gate");
        assert_eq!(gates.live::<Cell<u64>>(), 9, "the retired gate taken again");
        assert!(
            places[0].resolve().is_none(),
            "the old place does not resolve the new link"
        );
        assert_eq!(next.resolve(), Some(&41));
    }
}
