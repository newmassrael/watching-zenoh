// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The places this ABI keeps in a session's region ([`wz_capi_port::AbiPlaces`]): the place of
//! the session's handle, the place of the value its entities reach, a table of places for each kind of
//! entity whose object keeps one (an advanced publisher's, an advanced subscriber's), as many as the
//! session's limit of the kind admits, and the place of the memory the session's advanced caches
//! keep their samples in. The engine lends them from the session's arena at its open,
//! or counts them where the session's tables take their memory on use, keeps them with the
//! session's state under its one lock, and drops them after every other part of that state, the
//! watchers of its faces among them. This ABI reaches them through
//! [`wz_capi_coop::Session::with_places`] alone, so one session's objects take no memory of the
//! process's and none of another session's.
//!
//! Where the session's tables take their memory on use (`tables-on-use`, which turns the engine's
//! on) each place is an allocation of its own, taken as it is claimed and given back with it, its
//! table's address in the span before it, so a place is taken back by the table that lent it
//! alone.

use core::alloc::Layout;
use core::ptr::NonNull;

use wz_capi_port::{AbiPlaces, KindRows, PlaceRow, PlacesPer};
#[cfg(feature = "advanced")]
use wz_ext_pubsub::advanced_cache::{CacheMemory, CacheMemoryAt};
use wz_session_core::bounded::{At, Laid};
use wz_session_core::byte_cells::LentByteCells;
use wz_session_core::session_tables::EntityKind;

/// The row of the place of the session's handle.
const HANDLE: usize = 0;
/// The row of the place of the session's value (`crate::session_value`).
#[cfg(feature = "publisher-settings")]
const VALUE: usize = 1;
/// The row of the place of the memory the session's advanced caches keep their samples in.
#[cfg(feature = "advanced")]
const CACHE: usize = 4;

/// The layout of the place of the session's value: of no bytes in a build whose sessions keep
/// none, whose row the session's plan lays out nothing for.
#[cfg(feature = "publisher-settings")]
const VALUE_LAYOUT: Layout = Layout::new::<crate::session_value::SessionValue>();
#[cfg(not(feature = "publisher-settings"))]
const VALUE_LAYOUT: Layout = Layout::new::<()>();

/// The rows of this ABI's places, the handle's, the value's, then the advanced plane's where the
/// build has it, the objects' of each kind of entity that keeps one and the caches', in the order
/// the open lends them. A row of no bytes, of a plane the build leaves out, takes none of the
/// session's memory.
#[cfg(feature = "advanced")]
const ROWS: [PlaceRow; 5] = [
    PlaceRow::session(crate::session::SessionPlace::LAYOUT),
    PlaceRow::session(VALUE_LAYOUT),
    PlaceRow::row_of(
        EntityKind::AdvancedPublisher,
        crate::object_slot::object_place(EntityKind::AdvancedPublisher),
    ),
    PlaceRow::row_of(
        EntityKind::AdvancedSubscriber,
        crate::object_slot::object_place(EntityKind::AdvancedSubscriber),
    ),
    PlaceRow::session_cache(CacheMemory::HEAD),
];
#[cfg(not(feature = "advanced"))]
const ROWS: [PlaceRow; 2] = [
    PlaceRow::session(crate::session::SessionPlace::LAYOUT),
    PlaceRow::session(VALUE_LAYOUT),
];

/// The places the engine lays out beside a session's tables in a region of this build, apart from
/// this ABI's own: the sockets of the lookup of a session whose config names no locator, which its dial walk
/// opens and closes. A `const`: an open reads it as one and lays none of it out at run time.
#[cfg(any(wz_preset_regions, test))]
pub(crate) const fn engine_places() -> wz_capi_coop::arena::HeldPlaces {
    #[cfg(any(feature = "scout", feature = "scout-mcu"))]
    {
        wz_capi_coop::arena::HeldPlaces::NONE.with_lookup(crate::scout::LOOKUP_PLACE)
    }
    #[cfg(not(any(feature = "scout", feature = "scout-mcu")))]
    {
        wz_capi_coop::arena::HeldPlaces::NONE
    }
}

/// One row's table of places.
struct Table {
    /// The places lent from the session's arena, of the one form its tables are lent in; a table
    /// of none where the session's tables take their memory on use.
    cells: LentByteCells<wz_capi_coop::arena::LinkCellFlag>,
    /// The places taken of the allocator where the session's tables take their memory on use.
    #[cfg(feature = "tables-on-use")]
    own: OwnTable,
}

impl Table {
    /// A place of the table's own, taken of the allocator, `owner` recorded before it; none where
    /// the session's places are lent from its arena.
    fn take_own(&mut self, owner: *const u8, zeroed: bool) -> Option<NonNull<[u8]>> {
        #[cfg(feature = "tables-on-use")]
        {
            self.own.take(owner, zeroed)
        }
        #[cfg(not(feature = "tables-on-use"))]
        {
            let _ = (owner, zeroed);
            None
        }
    }

    /// Give back `at`, a place of the table's own that `owner` took; `false`, changing nothing,
    /// for a place another table took, and where the session's places are lent from its arena.
    fn give_back_own(&mut self, owner: *const u8, at: NonNull<u8>) -> bool {
        #[cfg(feature = "tables-on-use")]
        {
            self.own.give_back(owner, at)
        }
        #[cfg(not(feature = "tables-on-use"))]
        {
            let _ = (owner, at);
            false
        }
    }

    /// How many of the table's places are lent, and how many it may lend at once.
    #[cfg(all(test, feature = "tables-on-use", feature = "advanced"))]
    fn counts(&self) -> (usize, usize) {
        (
            self.cells.in_use() + self.own.lent,
            self.cells.capacity() + self.own.count(),
        )
    }
}

/// One row's places where the session's tables take their memory on use: the bytes of each, how
/// many the session's rows admit at once, and how many are lent.
#[cfg(feature = "tables-on-use")]
#[derive(Clone, Copy, Debug)]
struct OwnTable {
    bytes: usize,
    rows: usize,
    lent: usize,
}

#[cfg(feature = "tables-on-use")]
impl OwnTable {
    /// No place: the table of a form that lends its places from the arena.
    const NONE: Self = Self {
        bytes: 0,
        rows: 0,
        lent: 0,
    };

    /// How many places may be lent at once: none of a row of no bytes, as the arena's form lays
    /// out no table of it.
    fn count(&self) -> usize {
        if self.bytes == 0 {
            return 0;
        }
        self.rows
    }

    /// The allocation of a place of `bytes`, with its owner's address in the span before it.
    fn layout(bytes: usize) -> Option<Layout> {
        let align = wz_session_core::bounded::ARENA_ALIGN;
        Layout::from_size_align(bytes.checked_add(align)?, align).ok()
    }

    /// A place, `owner` written before it, aligned as a span of the arena starts; `None` when as
    /// many as the rows admit are lent, or the allocator refuses it.
    fn take(&mut self, owner: *const u8, zeroed: bool) -> Option<NonNull<[u8]>> {
        if self.lent >= self.count() {
            return None;
        }
        let block = wz_session_core::on_use::take_block(Self::layout(self.bytes)?, zeroed)?;
        // SAFETY: the block is aligned to `ARENA_ALIGN`, which a pointer's alignment divides, and
        // the place starts `ARENA_ALIGN` bytes in, inside the block and aligned as it is.
        let place = unsafe {
            block.cast::<*const u8>().as_ptr().write(owner);
            NonNull::new_unchecked(block.as_ptr().add(wz_session_core::bounded::ARENA_ALIGN))
        };
        // Below the count, so below `usize::MAX`.
        self.lent = self.lent.wrapping_add(1);
        Some(NonNull::slice_from_raw_parts(place, self.bytes))
    }

    /// Give back `at` when `owner` took it; `false`, changing nothing, otherwise.
    fn give_back(&mut self, owner: *const u8, at: NonNull<u8>) -> bool {
        let Some(layout) = Self::layout(self.bytes) else {
            return false;
        };
        // SAFETY: where the session's tables take their memory on use every place a session lends
        // this ABI is an allocation of its own, which records its owner in the span before it.
        let block = unsafe { at.as_ptr().sub(wz_session_core::bounded::ARENA_ALIGN) };
        // SAFETY: as above: the word before the place is its owner's address.
        let taken_by = unsafe { block.cast::<*const u8>().read() };
        if taken_by != owner || self.lent == 0 {
            return false;
        }
        // SAFETY: the block is the one `take` took for this layout, so not null, and goes back
        // once, here: its holder gave the place up with this call.
        unsafe { wz_session_core::on_use::give_block(NonNull::new_unchecked(block), layout) };
        self.lent = self.lent.saturating_sub(1);
        true
    }
}

/// The session's value: its place once claimed, and whether a value was made there.
#[cfg(feature = "publisher-settings")]
struct Value {
    at: Option<NonNull<crate::session_value::SessionValue>>,
    made: bool,
}

/// This ABI's places in one session: a table of each row ([`ROWS`]), and what was made in the
/// session's own places.
pub(crate) struct PicoPlaces {
    tables: [Table; ROWS.len()],
    /// The place of the session's handle, once claimed, given back as the places go where it is
    /// an allocation of its own.
    #[cfg(feature = "tables-on-use")]
    handle: Option<NonNull<u8>>,
    #[cfg(feature = "publisher-settings")]
    value: Value,
    /// The memory of the session's advanced caches, once one was made in its place.
    #[cfg(feature = "advanced")]
    cache: Option<NonNull<CacheMemory>>,
    /// The lender of the last place of an entity's object lent and not given back, each linking
    /// the one lent before it (`crate::object_slot::Lender::next`): what the engine's last holder
    /// walks to retire what an owner still held ([`AbiPlaces::take_orphan`]).
    #[cfg(feature = "advanced")]
    standing: Option<NonNull<crate::object_slot::Lender>>,
}

// SAFETY: the places are addresses in the session's region, or allocations the places took, which
// nothing but this ABI reaches; the engine hands the value out only under the session's lock
// (`Session::with_places`), through `&mut`, and drops it with the session's state.
unsafe impl Send for PicoPlaces {}
// SAFETY: as `Send`: a shared value is never handed out.
unsafe impl Sync for PicoPlaces {}

impl PicoPlaces {
    /// The places of `tables`, none claimed.
    fn of(tables: [Table; ROWS.len()]) -> Self {
        Self {
            tables,
            #[cfg(feature = "tables-on-use")]
            handle: None,
            #[cfg(feature = "publisher-settings")]
            value: Value {
                at: None,
                made: false,
            },
            #[cfg(feature = "advanced")]
            cache: None,
            #[cfg(feature = "advanced")]
            standing: None,
        }
    }

    /// The row of the places of the objects of `kind`'s entities; `None` for a kind whose object
    /// keeps none, or one the build leaves out.
    fn row_of(kind: EntityKind) -> Option<usize> {
        ROWS.iter()
            .position(|row| row.per == PlacesPer::RowOf(kind) && row.layout.size() != 0)
    }

    /// The address a place taken of the allocator records its table by.
    fn owner(&self) -> *const u8 {
        core::ptr::from_ref(self).cast()
    }

    /// A free place of `row`, the claimant's until it gives it back; `None` when every one is lent
    /// or the row holds none.
    fn claim(&mut self, row: usize) -> Option<NonNull<u8>> {
        self.claim_span(row).map(NonNull::cast)
    }

    /// [`Self::claim`], with the place's length. A place of the session's own is taken zero, as
    /// the arena's are at the open: what is made there reads its own zero.
    fn claim_span(&mut self, row: usize) -> Option<NonNull<[u8]>> {
        let owner = self.owner();
        let zeroed = !matches!(ROWS.get(row)?.per, PlacesPer::RowOf(_));
        let table = self.tables.get_mut(row)?;
        if let Some(buffer) = table.cells.claim() {
            let (base, len) = buffer.raw();
            // The claim is held by the place from here and ended by `give_back`, not by the
            // buffer's drop.
            core::mem::forget(buffer);
            return NonNull::new(base).map(|base| NonNull::slice_from_raw_parts(base, len));
        }
        table.take_own(owner, zeroed)
    }

    /// Give back `at`, a place of `row` this claimant gives up with this call, what it kept
    /// there let go of; `false`, changing nothing, for a place these places did not lend.
    fn give_back(&mut self, row: usize, at: NonNull<u8>) -> bool {
        let owner = self.owner();
        let Some(table) = self.tables.get_mut(row) else {
            return false;
        };
        // SAFETY: the claimant gives the place up with this call, so nothing uses its bytes after.
        if unsafe { table.cells.release_at(at) } {
            return true;
        }
        table.give_back_own(owner, at)
    }

    /// The place of the session's handle, once: `None` when it was claimed, or the session holds
    /// none.
    pub(crate) fn claim_handle(&mut self, (): ()) -> Option<NonNull<u8>> {
        let at = self.claim(HANDLE)?;
        #[cfg(feature = "tables-on-use")]
        {
            self.handle = Some(at);
        }
        Some(at)
    }

    /// A place for the object of one of the session's entities of `kind`: `None` when as many as
    /// the session's limit of the kind admits are lent, or the kind keeps none.
    #[cfg(any(
        feature = "advanced",
        all(test, feature = "peer", feature = "query", feature = "link-tcp"),
        all(test, not(feature = "tables-on-use"))
    ))]
    pub(crate) fn claim_object(&mut self, kind: EntityKind) -> Option<NonNull<u8>> {
        self.claim(Self::row_of(kind)?)
    }

    /// Give back `at`, the place of an object of `kind` its claimant gives up with this call, what
    /// it held let go of first; `false`, changing nothing, for a place these places did not lend,
    /// another session's among them.
    pub(crate) fn give_back_object(&mut self, (kind, at): (EntityKind, NonNull<u8>)) -> bool {
        Self::row_of(kind).is_some_and(|row| self.give_back(row, at))
    }

    /// Hold the place whose lender lies at `lender` standing, until it goes back
    /// ([`Self::give_back_lent`]) or the engine's last holder takes it as an orphan.
    ///
    /// The lender is written whole in a place these places lent, and stays there until the place
    /// goes back.
    #[cfg(feature = "advanced")]
    pub(crate) fn stand(&mut self, mut lender: NonNull<crate::object_slot::Lender>) {
        // SAFETY: the lender lies in a place these places lent, read and written under the
        // session's lock alone, which the call holds.
        unsafe { lender.as_mut() }.next = self.standing.replace(lender);
    }

    /// Give back `at`, the place of an object of `kind` whose lender lies at `lender`, taken off
    /// the places held standing first ([`Self::stand`]); a place the engine's last holder took
    /// as an orphan is found standing no more. `false`, changing nothing more, for a place these
    /// places did not lend.
    #[cfg(feature = "advanced")]
    pub(crate) fn give_back_lent(
        &mut self,
        (kind, at, lender): (EntityKind, NonNull<u8>, NonNull<crate::object_slot::Lender>),
    ) -> bool {
        let mut link = &mut self.standing;
        while let Some(mut standing) = *link {
            if standing == lender {
                // SAFETY: a lender these places hold standing lies in a place they lent, reached
                // under the session's lock alone.
                *link = unsafe { standing.as_mut() }.next.take();
                break;
            }
            // SAFETY: as above.
            link = &mut unsafe { standing.as_mut() }.next;
        }
        self.give_back_object((kind, at))
    }

    /// The place of the session's value, once, for the value to be made in and then kept
    /// ([`Self::keep_value`]): `None` when it was claimed, or the session holds none.
    #[cfg(feature = "publisher-settings")]
    pub(crate) fn claim_value(
        &mut self,
        (): (),
    ) -> Option<NonNull<crate::session_value::SessionValue>> {
        if self.value.at.is_some() {
            return None;
        }
        let at = self.claim(VALUE)?.cast();
        self.value.at = Some(at);
        Some(at)
    }

    /// Keep the value made at `at`, the place [`Self::claim_value`] answered: [`Self::value`]
    /// answers it from here, and the places drop it as they go. A place they did not answer keeps
    /// nothing.
    #[cfg(feature = "publisher-settings")]
    pub(crate) fn keep_value(&mut self, at: NonNull<crate::session_value::SessionValue>) {
        if self.value.at == Some(at) {
            self.value.made = true;
        }
    }

    /// The session's value, which stands while the places do; `None` before it was kept.
    #[cfg(feature = "publisher-settings")]
    pub(crate) fn value(&mut self, (): ()) -> Option<NonNull<crate::session_value::SessionValue>> {
        self.value_at()
    }

    /// [`Self::value`], read where the places are lent to read alone.
    #[cfg(feature = "publisher-settings")]
    pub(crate) fn value_at(&self) -> Option<NonNull<crate::session_value::SessionValue>> {
        self.value.at.filter(|_| self.value.made)
    }

    /// The memory the session's advanced caches keep their samples in and its advanced subscribers
    /// hold samples back in, made in its place at the first call; `None` for a session that gives
    /// its caches no byte. It stands while the places do, so while the session's engine is held.
    /// Only its address is taken under the session's lock: what is done with the memory is done
    /// under its own.
    #[cfg(feature = "advanced")]
    pub(crate) fn cache_memory(&mut self, (): ()) -> Option<CacheMemoryAt> {
        let memory = match self.cache {
            Some(memory) => memory,
            None => {
                let place = self.claim_span(CACHE)?;
                // SAFETY: the row's place is the memory's head and the caches' bytes after it,
                // aligned as the head is, zero as it was lent, and the memory's alone until the
                // places drop it.
                let memory = unsafe { CacheMemory::make_in(place) };
                self.cache = Some(memory);
                memory
            }
        };
        // SAFETY: the memory stands while the places do.
        Some(unsafe { CacheMemoryAt::new(memory) })
    }

    /// How many places of `kind`'s objects are lent, and how many may be at once.
    #[cfg(all(test, feature = "tables-on-use", feature = "advanced"))]
    fn object_counts(&mut self, kind: EntityKind) -> (usize, usize) {
        Self::row_of(kind)
            .and_then(|row| self.tables.get(row))
            .map_or((0, 0), Table::counts)
    }
}

impl AbiPlaces for PicoPlaces {
    const ROWS: &'static [PlaceRow] = &ROWS;

    /// The last place of an entity's object still standing, taken off the places held standing,
    /// retired by its owner's body and given back ([`crate::object_slot::retire_orphan`]).
    #[cfg(feature = "advanced")]
    fn take_orphan(&mut self, (): ()) -> Option<wz_capi_port::Orphan> {
        let mut lender = self.standing?;
        // SAFETY: a lender these places hold standing lies in a place they lent, reached under the
        // session's lock alone.
        self.standing = unsafe { lender.as_mut() }.next.take();
        // SAFETY: the orphan is taken with no holder of the engine left (`AbiPlaces::take_orphan`),
        // once, as it is taken off the places held standing here.
        Some(unsafe { wz_capi_port::Orphan::new(lender.cast(), crate::object_slot::retire_orphan) })
    }

    fn laid(laid: &Laid, mut at: At, rows: &KindRows) -> Self {
        Self::of(ROWS.map(|row| Table {
            cells: row.lend(laid, &mut at, rows),
            #[cfg(feature = "tables-on-use")]
            own: OwnTable::NONE,
        }))
    }

    /// Where the session's tables take their memory on use, each row counted by the session's
    /// rows and nothing taken. A build that lends its places from the arena (no `tables-on-use`)
    /// takes none of its own, so a session counted so is lent no place.
    fn counted(rows: &KindRows) -> Self {
        #[cfg(feature = "tables-on-use")]
        {
            Self::of(ROWS.map(|row| Table {
                cells: LentByteCells::none(),
                own: OwnTable {
                    bytes: row.bytes(rows),
                    rows: row.count(rows),
                    lent: 0,
                },
            }))
        }
        #[cfg(not(feature = "tables-on-use"))]
        {
            let _ = rows;
            Self::of(ROWS.map(|_| Table {
                cells: LentByteCells::none(),
            }))
        }
    }
}

impl Drop for PicoPlaces {
    fn drop(&mut self) {
        // The value and the caches' memory first, then the places of the session's own that were
        // allocations of their own: every cache went with its publisher before the places.
        #[cfg(feature = "publisher-settings")]
        if let (Some(value), true) = (self.value.at, self.value.made) {
            // SAFETY: the value made at its place (`SessionValue::keep_in`), dropped once, here;
            // nothing reaches it once the session's state went.
            unsafe { core::ptr::drop_in_place(value.as_ptr()) };
        }
        #[cfg(feature = "advanced")]
        if let Some(memory) = self.cache.take() {
            // SAFETY: the memory made at its place (`Self::cache_memory`), dropped once, here;
            // nothing reaches it once the session's engine went.
            unsafe { core::ptr::drop_in_place(memory.as_ptr()) };
            #[cfg(feature = "tables-on-use")]
            let _ = self.give_back(CACHE, memory.cast());
        }
        #[cfg(all(feature = "tables-on-use", feature = "publisher-settings"))]
        if let Some(value) = self.value.at.take() {
            let _ = self.give_back(VALUE, value.cast());
        }
        #[cfg(feature = "tables-on-use")]
        if let Some(handle) = self.handle.take() {
            let _ = self.give_back(HANDLE, handle);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The rows are the handle's, of the layout of the session's handle's place, the value's, of
    /// the value's where the build's sessions keep one and of no bytes where they keep none, and,
    /// in a build with the advanced plane, one for each kind of entity whose object keeps a place,
    /// of that object's place and counted by the kind, and the caches', of the head of their
    /// memory; no more than a session's plan holds of an ABI's. A publisher's, a querier's and a
    /// subscriber's objects keep none: their handles are their engine and their row. Turned red by
    /// a row laid for a kind or a plane the build leaves out, a kind's places counted by another
    /// kind, or more rows than the plan holds.
    #[test]
    fn the_rows_are_the_handles_the_values_and_each_kept_kinds_objects() {
        assert!(ROWS.len() <= wz_capi_port::MOST_PLACE_ROWS);
        assert_eq!(
            ROWS[HANDLE],
            PlaceRow::session(crate::session::SessionPlace::LAYOUT)
        );
        assert_eq!(ROWS[1].per, PlacesPer::Session);
        assert_eq!(
            ROWS[1].layout.size() != 0,
            cfg!(feature = "publisher-settings")
        );
        #[cfg(feature = "advanced")]
        assert_eq!(ROWS[CACHE], PlaceRow::session_cache(CacheMemory::HEAD));
        #[cfg(not(feature = "advanced"))]
        assert!(ROWS.iter().all(|row| row.per == PlacesPer::Session));
        for kind in [
            EntityKind::AdvancedPublisher,
            EntityKind::AdvancedSubscriber,
        ] {
            assert_eq!(
                PicoPlaces::row_of(kind).is_some(),
                cfg!(feature = "advanced"),
                "{kind:?}"
            );
        }
        for kind in EntityKind::ALL {
            if let Some(row) = PicoPlaces::row_of(kind) {
                assert_eq!(ROWS[row].per, PlacesPer::RowOf(kind));
                assert_eq!(ROWS[row].layout, crate::object_slot::object_place(kind));
            }
        }
        for kind in [
            EntityKind::Publisher,
            EntityKind::Querier,
            EntityKind::Subscriber,
            EntityKind::TransportEventsListener,
        ] {
            assert_eq!(PicoPlaces::row_of(kind), None, "{kind:?} keeps no place");
        }
    }

    /// A build that lends its places from the session's arena takes none of its own: places
    /// counted as the tables on use count them lend nothing, the handle's among them. Turned red by
    /// such a build taking a place of the allocator.
    #[cfg(not(feature = "tables-on-use"))]
    #[test]
    fn a_build_that_lends_its_places_takes_none_of_its_own() {
        let mut places =
            PicoPlaces::counted(&KindRows::NONE.with(EntityKind::AdvancedPublisher, 2));
        assert_eq!(places.claim_handle(()), None);
        assert_eq!(places.claim_object(EntityKind::AdvancedPublisher), None);
    }

    /// The memory of a session's caches is made once, in its place, over the chunks the session's
    /// bytes hold, every one free, and the one a later call answers; a session that gives its caches
    /// no byte, or that has no place to make it in, keeps none. Turned red by a memory made again
    /// at each call, one laid over its own head, or one made for no byte.
    #[cfg(feature = "advanced")]
    #[test]
    fn the_caches_memory_is_made_once_over_the_bytes_the_session_gives_them() {
        use wz_session_core::cache_chunk::{class_of, CHUNK_BYTES};
        let given = KindRows::NONE.holding_cache(3 * CHUNK_BYTES);
        assert!(PicoPlaces::counted(&KindRows::NONE)
            .cache_memory(())
            .is_none());
        let mut places = PicoPlaces::counted(&given);
        let made = places.cache_memory(());
        assert_eq!(made.is_some(), cfg!(feature = "tables-on-use"));
        if let (Some(made), Some(again)) = (made, places.cache_memory(())) {
            assert!(core::ptr::eq(made.get(), again.get()), "made once");
            assert_eq!(made.get().free(), class_of(3 * CHUNK_BYTES).count);
            let mut other = PicoPlaces::counted(&given);
            let theirs = other.cache_memory(()).expect("a session's own");
            assert!(!core::ptr::eq(made.get(), theirs.get()));
        }
    }

    /// Where the session's tables take their memory on use, each place of an object's is an
    /// allocation of its own, as many lent at once as the session's rows of the kind admit and
    /// none past them, a kind of no rows lent none; a place given back is lent again, and one of
    /// another session's places is handed back untouched, its own count unchanged. The handle's
    /// place is lent once, zero, aligned as a span of the arena starts. Turned red by a count read
    /// from the build's bound rather than the session's rows, a place shared between sessions, or
    /// a place given back to the wrong one.
    #[cfg(all(feature = "tables-on-use", feature = "advanced"))]
    #[test]
    fn the_places_on_use_are_counted_by_the_sessions_rows_and_its_own() {
        let kind = EntityKind::AdvancedPublisher;
        let rows = KindRows::NONE.with(kind, 2);
        let (mut one, mut other) = (PicoPlaces::counted(&rows), PicoPlaces::counted(&rows));
        assert_eq!(one.object_counts(kind), (0, 2));
        assert_eq!(
            one.claim_object(EntityKind::AdvancedSubscriber),
            None,
            "a kind the session keeps no row of"
        );

        let first = one.claim_object(kind).expect("a place for the first row");
        let second = one.claim_object(kind).expect("a place for the second row");
        assert_ne!(first, second);
        assert_eq!(one.claim_object(kind), None, "none past the session's rows");
        assert_eq!(one.object_counts(kind), (2, 2));

        let theirs = other
            .claim_object(kind)
            .expect("the other session's places are its own");
        assert!(
            !one.give_back_object((kind, theirs)),
            "a session takes back no place another lent"
        );
        assert_eq!(one.object_counts(kind), (2, 2));
        assert!(other.give_back_object((kind, theirs)));
        assert_eq!(other.object_counts(kind), (0, 2));

        assert!(one.give_back_object((kind, first)));
        assert_eq!(one.object_counts(kind), (1, 2));
        let again = one
            .claim_object(kind)
            .expect("a place given back is lent again");
        assert!(one.give_back_object((kind, again)));
        assert!(one.give_back_object((kind, second)));
        assert_eq!(one.object_counts(kind), (0, 2));

        let handle = one.claim_handle(()).expect("the handle's place");
        assert_eq!(
            handle.as_ptr() as usize % wz_session_core::bounded::ARENA_ALIGN,
            0
        );
        // SAFETY: the place holds the handle's layout, taken zero, and stands while `one` does.
        let bytes = unsafe {
            core::slice::from_raw_parts(
                handle.as_ptr(),
                crate::session::SessionPlace::LAYOUT.size(),
            )
        };
        assert!(bytes.iter().all(|byte| *byte == 0), "taken zero");
        assert_eq!(one.claim_handle(()), None, "one handle's place");

        #[cfg(feature = "publisher-settings")]
        {
            assert_eq!(one.value(()), None, "no value before one is kept");
            assert!(one.claim_value(()).is_some(), "the value's place");
            assert_eq!(one.claim_value(()), None, "one value's place");
            assert_eq!(
                one.value(()),
                None,
                "a place claimed holds no value until it is kept"
            );
        }
    }
}
