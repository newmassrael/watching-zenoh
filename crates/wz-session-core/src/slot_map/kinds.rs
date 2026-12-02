// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The slots of one table whose rows are of several kinds, each kind's rows in a column of its own
//! (`docs/design/d9-entity-relation.md`, section 2.2).
//!
//! The slots ([`KindSlots`]) are a slot map's metadata column and core with no rows: one free
//! list for every kind, the kind of each slot in its metadata and a count of each kind's rows.
//! A kind's rows lie in a [`KindColumn`] as long as that kind's bound, so a row of a kind is as large
//! as that kind's row and no larger. While a slot holds a row, live or retired, its metadata's link
//! names the row's place in its kind's column; a place that holds no row is free. A handle names a
//! row as it names one of a slot map: its slot and the generation the slot was at.

use core::fmt;
use core::marker::PhantomData;
use core::mem::MaybeUninit;

use super::{
    Core, Handle, KindMask, Meta, Pinned, Removal, Retired, RowColumn, Slots, State, Unpinned,
    MAX_SLOTS, NIL,
};
use crate::bounded::{BoundedVec, LaidOut, SeqPlace, Storage, TableLender, ZeroEmpty, ZeroSeqs};

mod erased;

pub(crate) use erased::Column;
pub use erased::Headed;

/// The rows of the kinds whose bits are `SERVES` of a table of several kinds ([`KindSlots`]), at most
/// `N` of them, each at a place the table's slot of it names. A place holds its row or none: the
/// tag lies in the row's niche, so a place is as large as its row where the row has one (the
/// session's rows do, held by their size test). Kept as the storage policy `P` keeps a table's rows;
/// read and changed only through the slots that name its places.
pub struct KindColumn<T, const SERVES: u16, const N: usize, P: Storage> {
    places: P::Rows<Option<T>, N>,
}

impl<T, const SERVES: u16, const N: usize, P: Storage> KindColumn<T, SERVES, N, P> {
    /// The kinds the column keeps the rows of.
    const KINDS: KindMask = KindMask(SERVES);

    /// A column of no rows. On the lent policy a column made so was lent no places and refuses
    /// every row; [`Self::lent_from`] makes the one a table holds.
    pub fn new() -> Self {
        Self {
            places: <P::Rows<Option<T>, N> as RowColumn<Option<T>>>::empty(),
        }
    }

    /// Whether the column keeps the rows of `kind`.
    pub const fn keeps(kind: u8) -> bool {
        Self::KINDS.holds(kind)
    }

    /// A free place, to write a row in, with its index: the first one that holds no row, else one
    /// added after the last. `None`, nothing added, when the column has no place left. A place
    /// left unwritten holds no row, so it is free as it was.
    // A walk of the places rather than a list of the free ones: a column is as long as its kind's
    // bound, and a place is taken only by a declaration.
    pub fn vacant(&mut self) -> Option<(u16, &mut Option<T>)> {
        let free = self.places.iter().position(Option::is_none);
        let at = match free {
            Some(at) => u16::try_from(at).ok()?,
            None => self.add_place()?,
        };
        Some((at, self.places.get_mut(usize::from(at))?))
    }

    /// A free place made after the last one, its index: `None`, nothing made, when the column has
    /// no room for one, or holds as many as a slot can name.
    fn add_place(&mut self) -> Option<u16> {
        let at = self.places.placed();
        if at >= MAX_SLOTS || !self.places.room_for_one() {
            return None;
        }
        let at = u16::try_from(at).ok()?;
        self.places.push(None).ok()?;
        Some(at)
    }

    /// The column's descriptor whose reads hand each row's head ([`Column::heads`]): a read by
    /// place of a column of any kind, one body for every kind.
    pub(crate) fn heads(&self) -> Column<'_, T::Head>
    where
        T: Headed,
    {
        Column::heads(&self.places)
    }

    /// Free the place `at` and hand back the row it held, whole and by value, if it held one.
    pub fn give(&mut self, at: u16) -> Option<T> {
        self.places.get_mut(usize::from(at))?.take()
    }

    /// The row at `at`.
    pub fn row(&self, at: u16) -> Option<&T> {
        self.places.get(usize::from(at))?.as_ref()
    }

    /// The row at `at`, to change.
    pub fn row_mut(&mut self, at: u16) -> Option<&mut T> {
        self.places.get_mut(usize::from(at))?.as_mut()
    }

    /// The place of the row that lies over the address `at`, if one does.
    pub fn place_over(&self, at: *const u8) -> Option<u16> {
        let place = self.places.place_over(at)?;
        self.places.get(place)?.as_ref()?;
        u16::try_from(place).ok()
    }
}

impl<T, const SERVES: u16, const N: usize, P: Storage> Default for KindColumn<T, SERVES, N, P> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T, const SERVES: u16, const N: usize, P: Storage> fmt::Debug for KindColumn<T, SERVES, N, P> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("KindColumn")
            .field(
                "rows",
                &self.places.iter().filter(|place| place.is_some()).count(),
            )
            .finish()
    }
}

impl<T, const SERVES: u16, const N: usize> KindColumn<T, SERVES, N, crate::bounded::Lent> {
    /// A column of `rows` places lent by `lend`, at most `N`; a column of no place when it is
    /// refused or a table before it was.
    pub fn lent_from(lend: &mut TableLender<'_>, rows: usize) -> Self {
        Self {
            places: lend.table::<Option<T>, N>(rows),
        }
    }

    /// The bytes a column of `rows` places takes in an arena. `None` past the address space.
    pub const fn arena_bytes(rows: usize) -> Option<usize> {
        crate::bounded::Arena::table_bytes::<Option<T>>(rows)
    }
}

#[cfg(feature = "alloc")]
impl<T, const SERVES: u16, const N: usize> KindColumn<T, SERVES, N, crate::bounded::OnUse> {
    /// A column of at most `rows` places, held to `N`, that takes no memory until its first row.
    pub fn counted(rows: usize) -> Self {
        Self {
            places: BoundedVec::counted(rows),
        }
    }

    /// Whether the column took the memory of its places.
    pub fn holds_rows(&self) -> bool {
        self.places.holds_rows()
    }
}

/// The places of a [`KindColumn`] of the region policy, which a region lays out beside the column.
#[repr(C)]
pub struct ColumnRows<T, const N: usize> {
    places: [MaybeUninit<Option<T>>; N],
}

// SAFETY: the places are `MaybeUninit`, valid as any bytes, and hold no value until placed.
unsafe impl<T, const N: usize> ZeroEmpty for ColumnRows<T, N> {}

// SAFETY: the places are a sequence of a policy whose sequences are empty at all zero bytes
// (`ZeroSeqs`), and the column holds nothing else.
unsafe impl<T, const SERVES: u16, const N: usize, P: ZeroSeqs> ZeroEmpty
    for KindColumn<T, SERVES, N, P>
{
}

impl<T, const SERVES: u16, const N: usize, P: LaidOut> KindColumn<T, SERVES, N, P> {
    /// The line of a description of this column's places, the column at `at` and, in a region,
    /// its [`ColumnRows`] at `rows`.
    pub const fn place(at: usize, rows: usize) -> SeqPlace {
        SeqPlace::of::<Option<T>>(
            at.wrapping_add(core::mem::offset_of!(Self, places)),
            rows.wrapping_add(core::mem::offset_of!(ColumnRows<T, N>, places)),
            N,
        )
    }
}

/// The slots of a table of at most `N` rows of `KINDS` kinds, named by [`Handle<K>`], their rows in
/// one [`KindColumn`] for each kind, kept as the storage policy `P` keeps a table. See the
/// module.
pub struct KindSlots<K, const N: usize, P: Storage, const KINDS: usize> {
    meta: BoundedVec<Meta, N, P>,
    core: Core,
    /// The rows held of each kind, retired ones among them.
    held_of: [u16; KINDS],
    kind: PhantomData<fn() -> K>,
}

impl<K, const N: usize, P: Storage, const KINDS: usize> KindSlots<K, N, P, KINDS> {
    /// Slots of no row, at most `N` on a policy that enforces its capacity and at most
    /// [`MAX_SLOTS`] on the growable one. On the lent policy slots made so were lent none.
    pub fn new() -> Self {
        Self {
            meta: BoundedVec::default(),
            core: Core::new(Self::ceiling()),
            held_of: [0; KINDS],
            kind: PhantomData,
        }
    }

    /// The most rows the policy lets the table hold.
    fn ceiling() -> usize {
        if P::ENFORCES_CAPACITY {
            N
        } else {
            MAX_SLOTS
        }
    }

    /// Hold at most `rows` rows from here on, under the build's `N` where the policy enforces it.
    pub fn limit_to(&mut self, rows: usize) {
        self.core.limit_to(rows.min(Self::ceiling()));
    }

    /// The most rows the table holds at once: its limit, under the policy's ceiling, which a
    /// table of all zero bytes (no limit set) is held to.
    pub fn capacity(&self) -> usize {
        usize::from(self.core.limit()).min(Self::ceiling())
    }

    /// The rows held, retired ones among them.
    pub fn len(&self) -> usize {
        usize::from(self.core.held)
    }

    /// Whether no slot holds a row.
    pub fn is_empty(&self) -> bool {
        self.core.held == 0
    }

    /// How many rows of `kind` the table holds, retired ones among them.
    pub fn held_of(&self, kind: u8) -> usize {
        self.held_of
            .get(usize::from(kind))
            .map_or(0, |held| usize::from(*held))
    }

    /// The kind of the live row `handle` names; `None` when it names none.
    pub fn kind_of(&self, handle: Handle<K>) -> Option<u8> {
        Core::kind_of(&self.meta, handle.place(), handle.generation)
    }

    /// Whether the row `handle` names still holds its slot, live or retired.
    pub fn holds_slot(&self, handle: Handle<K>) -> bool {
        Core::find(&self.meta, handle.place(), handle.generation, true).is_some()
    }

    /// The table's slots apart from its rows, of the kinds in `kinds` alone ([`Slots`]): their
    /// count the sum of those kinds' counts, and their ranks counted among their rows.
    pub fn slots(&self, kinds: KindMask) -> Slots<'_> {
        let held = self
            .held_of
            .iter()
            .zip(0u8..)
            .filter(|(_, kind)| kinds.holds(*kind))
            .fold(0u16, |sum, (held, _)| sum.saturating_add(*held));
        Slots {
            meta: &self.meta,
            held,
            kinds,
        }
    }

    /// The place in its kind's column of the row `handle` names, when its slot holds a row of a
    /// kind in `kinds`, live or with `retired_too` retired.
    // Out of line: of no row type, the one lookup by handle of every column, which each read and
    // change of a row by its handle calls.
    #[inline(never)]
    pub fn place_of(&self, handle: Handle<K>, kinds: KindMask, retired_too: bool) -> Option<u16> {
        let at = Core::find(&self.meta, handle.place(), handle.generation, retired_too)?;
        let slot = self.meta.get(at)?;
        kinds.holds(slot.kind).then_some(slot.next)
    }

    /// A free slot taken for a row of `kind` whose place in its kind's column is `place`: its
    /// handle. `None`, nothing taken, for a kind past the table's, or when the slots have no room.
    /// The row is written in its column by the caller, which frees the slot with
    /// [`Self::give_slot`] when it writes none.
    // Of no row type: the one take of a slot of every kind.
    pub fn take_slot(&mut self, kind: u8, place: u16) -> Option<Handle<K>> {
        if usize::from(kind) >= KINDS {
            return None;
        }
        if self.core.free == NIL {
            self.add_free_slot();
        }
        if self.core.held >= self.core.limit() || self.core.free == NIL {
            return None;
        }
        let (at, generation) = self
            .core
            .take_free(&mut self.meta, &mut self.held_of, kind)?;
        let Some(handle) = Handle::at(at, generation) else {
            self.core.free(&mut self.meta, &mut self.held_of, at);
            return None;
        };
        if let Some(slot) = self.meta.get_mut(at) {
            slot.next = place;
        }
        Some(handle)
    }

    /// Free the live slot `handle` names, taken by [`Self::take_slot`] for a row that was not
    /// written.
    pub fn give_slot(&mut self, handle: Handle<K>) {
        if Core::find(&self.meta, handle.place(), handle.generation, false).is_some() {
            self.core
                .free(&mut self.meta, &mut self.held_of, handle.place());
        }
    }

    /// Write `row` of `kind` in `column`: a place of the column and a slot taken for it, its
    /// handle. The row handed back, nothing taken, for a kind the column does not keep or the
    /// table does not count, or when the column or the slots have no room.
    pub fn insert<T, const SERVES: u16, const M: usize>(
        &mut self,
        column: &mut KindColumn<T, SERVES, M, P>,
        kind: u8,
        row: T,
    ) -> Result<Handle<K>, T> {
        if !KindColumn::<T, SERVES, M, P>::keeps(kind) {
            return Err(row);
        }
        let Some((place, vacant)) = column.vacant() else {
            return Err(row);
        };
        match self.take_slot(kind, place) {
            Some(handle) => {
                *vacant = Some(row);
                Ok(handle)
            }
            None => Err(row),
        }
    }

    /// Add a slot after every slot there is, on the free list, when the table is under its bound
    /// and the metadata column has a place for it.
    fn add_free_slot(&mut self) {
        let at = self.meta.len();
        if self.core.held >= self.core.limit() || at >= MAX_SLOTS || !self.meta.make_room() {
            return;
        }
        if self.meta.push(Meta::FREED).is_ok() {
            self.core.adopt(&mut self.meta, at);
        }
    }

    /// The live row `handle` names, a row of a kind `column` keeps.
    pub fn get<'c, T, const SERVES: u16, const M: usize>(
        &self,
        column: &'c KindColumn<T, SERVES, M, P>,
        handle: Handle<K>,
    ) -> Option<&'c T> {
        let place = self.place_of(handle, KindColumn::<T, SERVES, M, P>::KINDS, false)?;
        column.row(place)
    }

    /// The live row `handle` names, a row of a kind `column` keeps, to change.
    pub fn get_mut<'c, T, const SERVES: u16, const M: usize>(
        &self,
        column: &'c mut KindColumn<T, SERVES, M, P>,
        handle: Handle<K>,
    ) -> Option<&'c mut T> {
        let place = self.place_of(handle, KindColumn::<T, SERVES, M, P>::KINDS, false)?;
        column.row_mut(place)
    }

    /// Remove the live row `handle` names, a row of a kind `column` keeps: handed back now, or, when
    /// it is pinned, by its last unpin.
    pub fn remove<T, const SERVES: u16, const M: usize>(
        &mut self,
        column: &mut KindColumn<T, SERVES, M, P>,
        handle: Handle<K>,
    ) -> Option<Removal<T>> {
        match self.retire(handle, KindColumn::<T, SERVES, M, P>::KINDS)? {
            Some(place) => column.give(place).map(Removal::Taken),
            None => Some(Removal::AfterCalls),
        }
    }

    /// Retire the live row `handle` names, of a kind in `kinds`: the place of its row when it
    /// leaves its slot now, `None` inside when it is pinned and stays until its last unpin.
    // Of no row type: the one body of every column's removal, each column giving its place alone.
    pub fn retire(&mut self, handle: Handle<K>, kinds: KindMask) -> Option<Option<u16>> {
        let place = self.place_of(handle, kinds, false)?;
        match self
            .core
            .retire_at(&mut self.meta, &mut self.held_of, handle.place())?
        {
            Retired::Now(_) => Some(Some(place)),
            Retired::Deferred => Some(None),
        }
    }

    /// Pin the live row `handle` names while what it owns is called.
    pub fn pin(&mut self, handle: Handle<K>) -> Option<Pinned<K>> {
        Core::pin(&mut self.meta, handle.place(), handle.generation).then_some(Pinned { handle })
    }

    /// The row `pinned` holds in its slot, live or retired, a row of a kind `column` keeps.
    pub fn pinned<'c, T, const SERVES: u16, const M: usize>(
        &self,
        column: &'c KindColumn<T, SERVES, M, P>,
        pinned: &Pinned<K>,
    ) -> Option<&'c T> {
        self.held(column, pinned.handle)
    }

    /// The row `handle` names while it holds its slot, live or retired, a row of a kind `column`
    /// keeps: what a walk of the retired rows reads to find the ones whose calls have ended.
    pub fn held<'c, T, const SERVES: u16, const M: usize>(
        &self,
        column: &'c KindColumn<T, SERVES, M, P>,
        handle: Handle<K>,
    ) -> Option<&'c T> {
        let place = self.place_of(handle, KindColumn::<T, SERVES, M, P>::KINDS, true)?;
        column.row(place)
    }

    /// Give back a pin of a row of a kind `column` keeps: the row when it was removed while pinned
    /// and this was its last pin. A pin of a row of another kind is not given back.
    pub fn unpin<T, const SERVES: u16, const M: usize>(
        &mut self,
        column: &mut KindColumn<T, SERVES, M, P>,
        pinned: Pinned<K>,
    ) -> Option<T> {
        let place = self.unpin_place(pinned.handle, KindColumn::<T, SERVES, M, P>::KINDS)?;
        column.give(place)
    }

    /// Give back a pin of the row `handle` names, of a kind in `kinds`: the place of its row when
    /// it was retired and this was its last pin.
    // Of no row type, as `Self::retire` is.
    pub fn unpin_place(&mut self, handle: Handle<K>, kinds: KindMask) -> Option<u16> {
        let place = self.place_of(handle, kinds, true)?;
        match self.core.unpin(
            &mut self.meta,
            &mut self.held_of,
            handle.place(),
            handle.generation,
        )? {
            Unpinned::Held => None,
            Unpinned::Freed(_) => Some(place),
        }
    }

    /// Give back the pin a row `handle` names was retired under: the row when that was its last pin.
    pub fn release<T, const SERVES: u16, const M: usize>(
        &mut self,
        column: &mut KindColumn<T, SERVES, M, P>,
        handle: Handle<K>,
    ) -> Option<T> {
        self.unpin(column, Pinned { handle })
    }

    /// The next slot at or after `cursor` in `state` whose kind is in `kinds`, the cursor moved
    /// past it: the row's handle, its kind and its place in its kind's column.
    // Of no row type: the one walk of the slots of every kind and every column.
    fn next_at(
        &self,
        cursor: &mut usize,
        state: State,
        kinds: KindMask,
    ) -> Option<(Handle<K>, u8, u16)> {
        while let Some(slot) = self.meta.get(*cursor) {
            let at = *cursor;
            *cursor = at.saturating_add(1);
            if slot.state == state && kinds.holds(slot.kind) {
                return Some((Handle::at(at, slot.generation)?, slot.kind, slot.next));
            }
        }
        None
    }

    /// The next live row at or after `cursor` of a kind in `kinds`, with its kind, the cursor moved past
    /// it: a walk of rows of several kinds, each read through its own kind's column.
    pub fn next_live(&self, cursor: &mut usize, kinds: KindMask) -> Option<(Handle<K>, u8)> {
        let (handle, kind, _) = self.next_at(cursor, State::Live, kinds)?;
        Some((handle, kind))
    }

    /// [`Self::next_live`] with the row's place in its kind's column: a walk of no row type, which
    /// reads each row through the column its kind names.
    pub fn next_live_at(
        &self,
        cursor: &mut usize,
        kinds: KindMask,
    ) -> Option<(Handle<K>, u8, u16)> {
        self.next_at(cursor, State::Live, kinds)
    }

    /// The next retired row at or after `cursor` of a kind in `kinds`, the cursor moved past it:
    /// one removed while pinned, which keeps its slot until its last pin is given back. Its handle,
    /// its kind and its place in its kind's column.
    pub fn next_retired(
        &self,
        cursor: &mut usize,
        kinds: KindMask,
    ) -> Option<(Handle<K>, u8, u16)> {
        self.next_at(cursor, State::Retired, kinds)
    }

    /// The next live row at or after `cursor` of the kinds `column` keeps, the cursor moved past it.
    pub fn next_in<'c, T, const SERVES: u16, const M: usize>(
        &self,
        column: &'c KindColumn<T, SERVES, M, P>,
        cursor: &mut usize,
    ) -> Option<(Handle<K>, &'c T)> {
        let (handle, _, place) =
            self.next_at(cursor, State::Live, KindColumn::<T, SERVES, M, P>::KINDS)?;
        Some((handle, column.row(place)?))
    }

    /// [`Self::next_in`], the row to change: a walk that changes the rows it passes, one at a time.
    pub fn next_in_mut<'c, T, const SERVES: u16, const M: usize>(
        &self,
        column: &'c mut KindColumn<T, SERVES, M, P>,
        cursor: &mut usize,
    ) -> Option<(Handle<K>, &'c mut T)> {
        let (handle, _, place) =
            self.next_at(cursor, State::Live, KindColumn::<T, SERVES, M, P>::KINDS)?;
        Some((handle, column.row_mut(place)?))
    }

    /// Every live row of the kinds `column` keeps, in slot order ([`ColumnIter`]).
    pub fn iter<'a, T, const SERVES: u16, const M: usize>(
        &'a self,
        column: &'a KindColumn<T, SERVES, M, P>,
    ) -> ColumnIter<'a, K, T, N, P, KINDS, SERVES, M> {
        ColumnIter {
            slots: self,
            column,
            cursor: 0,
        }
    }

    /// [`Self::iter`] that hands no row: a walk of a column the table keeps no row of.
    pub fn iter_none<'a, T, const SERVES: u16, const M: usize>(
        &'a self,
        column: &'a KindColumn<T, SERVES, M, P>,
    ) -> ColumnIter<'a, K, T, N, P, KINDS, SERVES, M> {
        ColumnIter {
            slots: self,
            column,
            cursor: usize::MAX,
        }
    }

    /// The live row at `place` of a kind `column` keeps, whatever its generation, with its handle.
    pub fn live_at<'c, T, const SERVES: u16, const M: usize>(
        &self,
        column: &'c KindColumn<T, SERVES, M, P>,
        place: usize,
    ) -> Option<(Handle<K>, &'c T)> {
        let slot = self.meta.get(place)?;
        let handle = Handle::at(place, slot.generation)?;
        if !(slot.state == State::Live && KindColumn::<T, SERVES, M, P>::KINDS.holds(slot.kind)) {
            return None;
        }
        Some((handle, column.row(slot.next)?))
    }

    /// [`Self::live_at`], the row to change.
    pub fn live_at_mut<'c, T, const SERVES: u16, const M: usize>(
        &self,
        column: &'c mut KindColumn<T, SERVES, M, P>,
        place: usize,
    ) -> Option<(Handle<K>, &'c mut T)> {
        let slot = self.meta.get(place)?;
        let handle = Handle::at(place, slot.generation)?;
        if !(slot.state == State::Live && KindColumn::<T, SERVES, M, P>::KINDS.holds(slot.kind)) {
            return None;
        }
        Some((handle, column.row_mut(slot.next)?))
    }

    /// The live row of a kind `column` keeps whose place lies over the address `at` (an address
    /// inside the row, one of its fields lent out by its address), named by its handle.
    pub fn handle_over<T, const SERVES: u16, const M: usize>(
        &self,
        column: &KindColumn<T, SERVES, M, P>,
        at: *const u8,
    ) -> Option<Handle<K>> {
        self.live_at_place(KindColumn::<T, SERVES, M, P>::KINDS, column.place_over(at)?)
    }

    /// The live row of a kind in `kinds` whose row lies at `place` of its kind's column, named by
    /// its handle.
    // A column keeps no slot of its places: the slot that names this one is found among the live
    // slots of the column's kinds, a walk a door that kept only a row's address pays.
    pub fn live_at_place(&self, kinds: KindMask, place: u16) -> Option<Handle<K>> {
        let (at, slot) = self.meta.iter().enumerate().find(|(_, slot)| {
            slot.state == State::Live && kinds.holds(slot.kind) && slot.next == place
        })?;
        Handle::at(at, slot.generation)
    }
}

impl<K, const N: usize, P: Storage, const KINDS: usize> Default for KindSlots<K, N, P, KINDS> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K, const N: usize, P: Storage, const KINDS: usize> fmt::Debug for KindSlots<K, N, P, KINDS> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("KindSlots")
            .field("len", &self.len())
            .field("capacity", &self.capacity())
            .field("held_of", &self.held_of)
            .finish()
    }
}

impl<K, const N: usize, const KINDS: usize> KindSlots<K, N, crate::bounded::Lent, KINDS> {
    /// Slots of `rows` rows lent by `lend`, at most `N`; slots of no row when they are refused or a
    /// table before them was.
    pub fn lent_from(lend: &mut TableLender<'_>, rows: usize) -> Self {
        let meta = lend.table::<Meta, N>(rows);
        let room = meta.capacity();
        Self {
            meta,
            core: Core::new(room),
            held_of: [0; KINDS],
            kind: PhantomData,
        }
    }

    /// The bytes slots of `rows` rows take in an arena. `None` past the address space.
    pub const fn arena_bytes(rows: usize) -> Option<usize> {
        crate::bounded::Arena::table_bytes::<Meta>(rows)
    }
}

#[cfg(feature = "alloc")]
impl<K, const N: usize, const KINDS: usize> KindSlots<K, N, crate::bounded::OnUse, KINDS> {
    /// Slots of at most `rows` rows, held to `N`, that take no memory until their first row.
    pub fn counted(rows: usize) -> Self {
        Self {
            meta: BoundedVec::counted(rows),
            core: Core::new(rows.min(N)),
            held_of: [0; KINDS],
            kind: PhantomData,
        }
    }

    /// Whether the slots took their memory.
    pub fn holds_rows(&self) -> bool {
        self.meta.holds_rows()
    }
}

/// The metadata of a [`KindSlots`] of the region policy, which a region lays out beside the slots.
#[repr(C)]
pub struct SlotMetaRows<const N: usize> {
    meta: [MaybeUninit<Meta>; N],
}

// SAFETY: the metadata is `MaybeUninit`, valid as any bytes, and holds no value until placed.
unsafe impl<const N: usize> ZeroEmpty for SlotMetaRows<N> {}

// SAFETY: the metadata is a sequence of a policy whose sequences are empty at all zero bytes
// (`ZeroSeqs`), the core of zero bytes holds nothing and is bound by its column, zero counts of each
// kind are a table that holds no row, and the marker is no bytes.
unsafe impl<K, const N: usize, P: ZeroSeqs, const KINDS: usize> ZeroEmpty
    for KindSlots<K, N, P, KINDS>
{
}

impl<K, const N: usize, P: LaidOut, const KINDS: usize> KindSlots<K, N, P, KINDS> {
    /// The line of a description of the slots' metadata, the slots at `at` and, in a region, their
    /// [`SlotMetaRows`] at `rows`.
    pub const fn place(at: usize, rows: usize) -> SeqPlace {
        SeqPlace::of::<Meta>(
            at.wrapping_add(core::mem::offset_of!(Self, meta)),
            rows.wrapping_add(core::mem::offset_of!(SlotMetaRows<N>, meta)),
            N,
        )
    }
}

/// The live rows of the kinds a [`KindColumn`] keeps, in slot order ([`KindSlots::iter`]): a
/// cursor over the slots, each row read at the place its slot names.
pub struct ColumnIter<
    'a,
    K,
    T,
    const N: usize,
    P: Storage,
    const KINDS: usize,
    const SERVES: u16,
    const M: usize,
> {
    slots: &'a KindSlots<K, N, P, KINDS>,
    column: &'a KindColumn<T, SERVES, M, P>,
    cursor: usize,
}

impl<
        'a,
        K,
        T,
        const N: usize,
        P: Storage,
        const KINDS: usize,
        const SERVES: u16,
        const M: usize,
    > Iterator for ColumnIter<'a, K, T, N, P, KINDS, SERVES, M>
{
    type Item = (Handle<K>, &'a T);

    fn next(&mut self) -> Option<Self::Item> {
        self.slots.next_in(self.column, &mut self.cursor)
    }
}

#[cfg(test)]
mod tests;
