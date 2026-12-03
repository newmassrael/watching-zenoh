// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The gates a program reads its held sessions through: one slot of the runtime's table for each
//! session a drive loop spawns over a link one owner holds (`owned_session`), each with a
//! generation. The session's own parts reach its actions by references that count nothing; the
//! program is handed a key ([`SessionKey`]), the slot and the generation its owner placed the
//! actions at, which it reads through the runtime ([`SessionRead`]) and which answers nothing
//! once the owner let the actions go. Nothing counts the actions.
//!
//! The table lies in the runtime's state, so it outlives every key's read: a read borrows the
//! runtime. A reserved runtime holds as many slots as it holds tasks and refuses a claim past them,
//! naming that bound ([`GatesFull`]); a growing one adds chunks of slots that never move. A read
//! that is under way when the owner goes keeps the actions: the owner leaves their drop owed to
//! the slot, and the last reader to leave runs it. Every change of a slot is made inside the
//! runtime's critical section ([`crate::cs`]).

use alloc::vec::Vec;
use core::cell::{Cell, RefCell};
use core::marker::PhantomData;

use critical_section::Mutex;

/// The slots of one chunk of the table.
const CHUNK_SLOTS: usize = 8;

/// A drop the owner of a slot's actions left to the slot's last reader: `drop` run on `at`.
#[derive(Clone, Copy)]
pub(crate) struct Owed {
    /// What lets the actions go.
    pub(crate) drop: unsafe fn(*mut ()),
    /// What `drop` is run on.
    pub(crate) at: *mut (),
}

/// One session's slot: the generation its last owner placed actions at, whether they stand, the
/// readers in them now, the actions, and the drop their owner left to the last reader.
struct Slot {
    generation: Cell<u32>,
    live: Cell<bool>,
    readers: Cell<u32>,
    at: Cell<*const ()>,
    owed: Cell<Option<Owed>>,
}

impl Slot {
    const fn empty() -> Self {
        Self {
            generation: Cell::new(0),
            live: Cell::new(false),
            readers: Cell::new(0),
            at: Cell::new(core::ptr::null()),
            owed: Cell::new(None),
        }
    }

    /// Whether no owner and no reader holds the slot.
    fn is_free(&self) -> bool {
        !self.live.get() && self.readers.get() == 0 && self.owed.get().is_none()
    }
}

/// The table: its chunks, each a buffer made whole at once and never grown, so a slot stays where
/// it was made, and the slots it may hold.
struct Table {
    chunks: Vec<Vec<Slot>>,
    bound: usize,
}

impl Table {
    /// The slot at `at`, while the table holds one there.
    fn slot(&self, at: u32) -> Option<&Slot> {
        let at = at as usize;
        let chunk = self.chunks.get(at / CHUNK_SLOTS)?;
        chunk.get(at % CHUNK_SLOTS)
    }
}

/// A claim past the runtime's slots: `bound`, the sessions a reserved runtime holds at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GatesFull {
    /// The slots the runtime holds: its configured tasks.
    pub bound: usize,
}

/// A claim the heap had no room to add a chunk of slots for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClaimRefused {
    /// Every slot the runtime may hold is taken.
    Full(GatesFull),
    /// The heap had no room for another chunk.
    Heap,
}

/// The runtime's table of the gates of its held sessions.
pub(crate) struct HeldGates {
    table: Mutex<RefCell<Table>>,
}

impl HeldGates {
    /// A table of no slot yet, which holds `bound` slots at most (`usize::MAX` for a runtime that
    /// grows).
    pub(crate) const fn new(bound: usize) -> Self {
        Self {
            table: Mutex::new(RefCell::new(Table {
                chunks: Vec::new(),
                bound,
            })),
        }
    }

    /// A free slot for the actions at `at`, live at a new generation: the slot and the generation,
    /// the key its readers name it by. A chunk is added where every slot is taken and the bound
    /// leaves room.
    pub(crate) fn claim(&self, at: *const ()) -> Result<(u32, u32), ClaimRefused> {
        crate::cs::with(|cs| {
            let mut table = self.table.borrow_ref_mut(cs);
            let found = table
                .chunks
                .iter()
                .flat_map(|chunk| chunk.iter())
                .position(Slot::is_free);
            let index = match found {
                Some(index) => index,
                None => {
                    let next = table.chunks.len().saturating_mul(CHUNK_SLOTS);
                    if next >= table.bound {
                        return Err(ClaimRefused::Full(GatesFull { bound: table.bound }));
                    }
                    table
                        .chunks
                        .try_reserve(1)
                        .map_err(|_| ClaimRefused::Heap)?;
                    let mut chunk = Vec::new();
                    chunk
                        .try_reserve_exact(CHUNK_SLOTS)
                        .map_err(|_| ClaimRefused::Heap)?;
                    chunk.extend((0..CHUNK_SLOTS).map(|_| Slot::empty()));
                    table.chunks.push(chunk);
                    next
                }
            };
            if index >= table.bound {
                return Err(ClaimRefused::Full(GatesFull { bound: table.bound }));
            }
            let at_index = u32::try_from(index).map_err(|_| ClaimRefused::Heap)?;
            let slot = table.slot(at_index).ok_or(ClaimRefused::Heap)?;
            let generation = slot.generation.get().wrapping_add(1);
            slot.generation.set(generation);
            slot.at.set(at);
            slot.live.set(true);
            Ok((at_index, generation))
        })
    }

    /// The owner of the slot `at` of `generation` goes: the slot answers no reader from here.
    /// `true` where no reader holds the actions, whose owner lets them go now; `false` where one
    /// does, `owed` kept for the last of them to run.
    pub(crate) fn retire(&self, at: u32, generation: u32, owed: Owed) -> bool {
        crate::cs::with(|cs| {
            let table = self.table.borrow_ref(cs);
            let Some(slot) = table.slot(at) else {
                return true;
            };
            if slot.generation.get() != generation || !slot.live.get() {
                return true;
            }
            slot.live.set(false);
            slot.at.set(core::ptr::null());
            if slot.readers.get() == 0 {
                return true;
            }
            slot.owed.set(Some(owed));
            false
        })
    }

    /// Enter a read of the slot `at` while it holds the actions of `generation`: their place,
    /// held for the reader until it leaves ([`Self::leave`]); `None` once their owner went.
    pub(crate) fn enter(&self, at: u32, generation: u32) -> Option<*const ()> {
        crate::cs::with(|cs| {
            let table = self.table.borrow_ref(cs);
            let slot = table.slot(at)?;
            if slot.generation.get() != generation || !slot.live.get() {
                return None;
            }
            slot.readers.set(slot.readers.get().saturating_add(1));
            Some(slot.at.get())
        })
    }

    /// Leave a read [`Self::enter`] entered: the last reader runs a drop the owner left, after
    /// the critical section.
    pub(crate) fn leave(&self, at: u32) {
        let owed = crate::cs::with(|cs| {
            let table = self.table.borrow_ref(cs);
            let slot = table.slot(at)?;
            let readers = slot.readers.get().saturating_sub(1);
            slot.readers.set(readers);
            if readers == 0 {
                slot.owed.take()
            } else {
                None
            }
        });
        if let Some(owed) = owed {
            // SAFETY: the owner left this drop to the last reader, and no reader is left.
            unsafe { (owed.drop)(owed.at) };
        }
    }

    /// The slots held by an owner or a reader now.
    #[cfg(test)]
    pub(crate) fn in_use(&self) -> usize {
        crate::cs::with(|cs| {
            let table = self.table.borrow_ref(cs);
            table
                .chunks
                .iter()
                .flat_map(|chunk| chunk.iter())
                .filter(|slot| !slot.is_free())
                .count()
        })
    }
}

// SAFETY: every field of the table is read and written inside the runtime's critical section,
// and the actions it names are reached only by a reader that entered under it.
unsafe impl Sync for HeldGates {}
// SAFETY: as `Sync`.
unsafe impl Send for HeldGates {}

/// A held session's key in its runtime's table of gates: the slot and the generation its owner
/// placed the session's actions at, of the type `T` they are. Copied and kept with no count;
/// read through the runtime that made it ([`SessionRead`]).
pub struct SessionKey<T> {
    at: u32,
    generation: u32,
    _of: PhantomData<fn() -> T>,
}

impl<T> Clone for SessionKey<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for SessionKey<T> {}

impl<T> core::fmt::Debug for SessionKey<T> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("SessionKey")
            .field("at", &self.at)
            .field("generation", &self.generation)
            .finish()
    }
}

impl<T> PartialEq for SessionKey<T> {
    fn eq(&self, other: &Self) -> bool {
        (self.at, self.generation) == (other.at, other.generation)
    }
}

impl<T> Eq for SessionKey<T> {}

impl<T> SessionKey<T> {
    /// The key of slot `at` at `generation`.
    pub(crate) fn new(at: u32, generation: u32) -> Self {
        Self {
            at,
            generation,
            _of: PhantomData,
        }
    }

    /// The slot.
    pub(crate) fn at(&self) -> u32 {
        self.at
    }

    /// The generation.
    pub(crate) fn generation(&self) -> u32 {
        self.generation
    }
}

/// A held session read through the runtime that holds its gate: `'r`, a borrow of that runtime,
/// outlives every read, so a key kept past the session reads its slot and finds nothing.
pub struct SessionRead<'r, T> {
    gates: &'r HeldGates,
    key: SessionKey<T>,
}

impl<'r, T> SessionRead<'r, T> {
    /// The session of `key` in `gates`.
    pub(crate) fn new(gates: &'r HeldGates, key: SessionKey<T>) -> Self {
        Self { gates, key }
    }

    /// `f` handed the session's actions while their owner keeps them, and its answer; `None`
    /// once the owner let them go. The actions stand for the whole of `f`, the owner's going
    /// meanwhile leaving their drop to this read.
    pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> Option<R> {
        let at = self.gates.enter(self.key.at, self.key.generation)?;
        // Left on every way out of `f`, its unwind included.
        let _reading = Reading {
            gates: self.gates,
            at: self.key.at,
        };
        // SAFETY: the slot held the actions of this key's generation as the read entered, and a
        // read keeps them standing until it leaves (`HeldGates::retire`).
        Some(f(unsafe { &*at.cast::<T>() }))
    }

    /// Whether the session's owner still keeps its actions.
    pub fn stands(&self) -> bool {
        self.with(|_| ()).is_some()
    }

    /// The key read.
    pub fn key(&self) -> SessionKey<T> {
        self.key
    }
}

/// A read under way, left as it is dropped.
struct Reading<'r> {
    gates: &'r HeldGates,
    at: u32,
}

impl Drop for Reading<'_> {
    fn drop(&mut self) {
        self.gates.leave(self.at);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::sync::atomic::{AtomicUsize, Ordering};

    static DROPS: AtomicUsize = AtomicUsize::new(0);

    unsafe fn count_drop(_at: *mut ()) {
        DROPS.fetch_add(1, Ordering::SeqCst);
    }

    fn owed() -> Owed {
        Owed {
            drop: count_drop,
            at: core::ptr::null_mut(),
        }
    }

    /// A key reads its actions while their owner keeps them, and nothing once the owner went; the
    /// slot's next owner is read under another generation, so the old key stays stale. Turned red
    /// by a read that does not compare the generation, or a retire that leaves the slot live.
    #[test]
    fn a_key_reads_its_actions_until_their_owner_goes() {
        let gates = HeldGates::new(usize::MAX);
        let value = 7u32;
        let (at, generation) = gates
            .claim(core::ptr::from_ref(&value).cast())
            .expect("a slot");
        let key = SessionKey::<u32>::new(at, generation);
        let held = SessionRead::new(&gates, key);
        assert_eq!(held.with(|value| *value), Some(7));
        assert!(
            gates.retire(at, generation, owed()),
            "no reader: the owner drops"
        );
        assert_eq!(held.with(|value| *value), None, "the owner went");
        let other = 9u32;
        let (again, next) = gates
            .claim(core::ptr::from_ref(&other).cast())
            .expect("a slot");
        assert_eq!(again, at, "the free slot is taken again");
        assert_ne!(next, generation);
        assert_eq!(held.with(|value| *value), None, "the old key stays stale");
        let fresh = SessionRead::new(&gates, SessionKey::<u32>::new(again, next));
        assert_eq!(fresh.with(|value| *value), Some(9));
    }

    /// An owner that goes while a read holds the actions leaves their drop to the read, which
    /// runs it as it leaves, once; the slot is free after. Turned red by a retire that answers the
    /// owner may drop while a reader holds the actions, or a leave that runs no owed drop.
    #[test]
    fn an_owner_that_goes_during_a_read_leaves_the_drop_to_the_read() {
        let gates = HeldGates::new(usize::MAX);
        let value = 1u32;
        let (at, generation) = gates
            .claim(core::ptr::from_ref(&value).cast())
            .expect("a slot");
        let held = SessionRead::new(&gates, SessionKey::<u32>::new(at, generation));
        let before = DROPS.load(Ordering::SeqCst);
        let read = held.with(|value| {
            let dropped_now = gates.retire(at, generation, owed());
            assert!(!dropped_now, "a reader holds the actions");
            assert_eq!(
                DROPS.load(Ordering::SeqCst),
                before,
                "not dropped under the read"
            );
            *value
        });
        assert_eq!(read, Some(1));
        assert_eq!(
            DROPS.load(Ordering::SeqCst),
            before + 1,
            "dropped as the read left"
        );
        assert_eq!(gates.in_use(), 0, "the slot is free");
    }

    /// A table of a reserved runtime holds its bound of slots and refuses one past it naming the
    /// bound, and a slot let go of is taken again. Turned red by a claim past the bound, a refusal
    /// that names another bound, or a slot never freed.
    #[test]
    fn a_reserved_table_refuses_a_claim_past_its_bound_naming_it() {
        let gates = HeldGates::new(2);
        let value = 0u32;
        let at = core::ptr::from_ref(&value).cast();
        let first = gates.claim(at).expect("one");
        gates.claim(at).expect("two");
        assert_eq!(
            gates.claim(at),
            Err(ClaimRefused::Full(GatesFull { bound: 2 }))
        );
        assert!(gates.retire(first.0, first.1, owed()));
        assert!(gates.claim(at).is_ok(), "the freed slot is taken again");
    }

    /// A growing table adds chunks and keeps every slot where it was made: a key claimed before
    /// the table grew reads its actions after. Turned red by a table whose chunks move as it grows.
    #[test]
    fn a_growing_tables_slots_stay_where_they_were_made() {
        let gates = HeldGates::new(usize::MAX);
        let values: Vec<u32> = (0..40).collect();
        let keys: Vec<(u32, u32)> = values
            .iter()
            .map(|value| {
                gates
                    .claim(core::ptr::from_ref(value).cast())
                    .expect("a slot")
            })
            .collect();
        for (value, (at, generation)) in values.iter().zip(keys) {
            let held = SessionRead::new(&gates, SessionKey::<u32>::new(at, generation));
            assert_eq!(held.with(|read| *read), Some(*value));
        }
    }
}
