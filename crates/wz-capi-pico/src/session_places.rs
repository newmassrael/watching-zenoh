// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The places this ABI keeps in a session's region ([`wz_capi_port::AbiPlaces`]): the place of
//! the session's handle, the place of the value its entities reach, a table of places for each kind of
//! entity whose object keeps one (an advanced publisher's, an advanced subscriber's), as many as the
//! session's limit of the kind admits, and the place of the memory the session's advanced caches
//! keep their samples in. The engine lends them from the session's arena at its open, keeps them
//! with the session's state under its one lock, and drops them after every other part of that state, the
//! watchers of its faces among them. This ABI reaches them through
//! [`wz_capi_coop::Session::with_places`] alone, so one session's objects take no memory of the
//! process's and none of another session's.

use core::alloc::Layout;
use core::ptr::NonNull;

use wz_capi_port::{AbiPlaces, KindRows, PlaceRow, PlacesAt, PlacesPer};
#[cfg(feature = "advanced")]
use wz_ext_pubsub::advanced_cache::{CacheMemory, CacheMemoryAt};
use wz_session_core::bounded::Laid;
use wz_session_core::byte_cells::LentByteCells;
use wz_session_core::session_tables::EntityKind;

/// The row of the place of the session's handle.
const HANDLE: usize = 0;
/// The row of the place of the session's value (`crate::session_value`).
#[cfg(wz_session_value)]
const VALUE: usize = 1;
/// The row of the place of the memory the session's advanced caches keep their samples in.
#[cfg(feature = "advanced")]
const CACHE: usize = 4;

/// The layout of the place of the session's value: of no bytes in a build whose sessions keep
/// none, whose row the session's plan lays out nothing for.
#[cfg(wz_session_value)]
const VALUE_LAYOUT: Layout = Layout::new::<crate::session_value::SessionValue>();
#[cfg(not(wz_session_value))]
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

/// One row's table of places, lent from the session's arena.
type Table = LentByteCells<wz_capi_coop::arena::LinkCellFlag>;

/// This ABI's places in one session: a table of each row ([`ROWS`]), and what was made in the
/// session's own places.
pub(crate) struct PicoPlaces {
    tables: [Table; ROWS.len()],
    /// The session's value, once made in its place.
    #[cfg(wz_session_value)]
    value: Option<NonNull<crate::session_value::SessionValue>>,
    /// The memory of the session's advanced caches, once one was made in its place.
    #[cfg(feature = "advanced")]
    cache: Option<NonNull<CacheMemory>>,
    /// The lender of the last place of an entity's object lent and not given back, each linking
    /// the one lent before it (`crate::object_slot::Lender::next`): what the engine's last holder
    /// walks to retire what an owner still held ([`AbiPlaces::take_orphan`]).
    #[cfg(feature = "advanced")]
    standing: Option<NonNull<crate::object_slot::Lender>>,
}

// SAFETY: the places are addresses in the session's region, which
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
            #[cfg(wz_session_value)]
            value: None,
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

    /// A free place of `row`, the claimant's until it gives it back; `None` when every one is lent
    /// or the row holds none.
    fn claim(&mut self, row: usize) -> Option<NonNull<u8>> {
        self.claim_span(row).map(NonNull::cast)
    }

    /// [`Self::claim`], with the place's length. A place of the session's own is zero, as the arena
    /// is at the open.
    fn claim_span(&mut self, row: usize) -> Option<NonNull<[u8]>> {
        let buffer = self.tables.get_mut(row)?.claim()?;
        let (base, len) = buffer.raw();
        // The claim is held by the place from here and ended by `give_back`, not by the
        // buffer's drop.
        core::mem::forget(buffer);
        NonNull::new(base).map(|base| NonNull::slice_from_raw_parts(base, len))
    }

    /// Give back `at`, a place of `row` this claimant gives up with this call, what it kept
    /// there let go of; `false`, changing nothing, for a place these places did not lend.
    fn give_back(&mut self, row: usize, at: NonNull<u8>) -> bool {
        let Some(table) = self.tables.get_mut(row) else {
            return false;
        };
        // SAFETY: the claimant gives the place up with this call, so nothing uses its bytes after.
        unsafe { table.release_at(at) }
    }

    /// The place of the session's handle, once: `None` when it was claimed, or the session holds
    /// none.
    pub(crate) fn claim_handle(&mut self, (): ()) -> Option<NonNull<u8>> {
        self.claim(HANDLE)
    }

    /// A place for the object of one of the session's entities of `kind`: `None` when as many as
    /// the session's limit of the kind admits are lent, or the kind keeps none.
    #[cfg(any(feature = "advanced", test))]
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

    /// The session's value, made in its place once, no time given yet, and kept there for the
    /// places' life: [`Self::value`] answers it from here, and the places drop it as they go.
    /// `None` when it was made already, or the session holds no place for it.
    #[cfg(wz_session_value)]
    pub(crate) fn make_value(
        &mut self,
        (): (),
    ) -> Option<NonNull<crate::session_value::SessionValue>> {
        if self.value.is_some() {
            return None;
        }
        let at = self
            .claim(VALUE)?
            .cast::<crate::session_value::SessionValue>();
        // SAFETY: the place is the session's, valid and aligned for one value, holding none, never
        // moved while the places stand, which drop the value once, as they go.
        unsafe { at.as_ptr().write(crate::session_value::SessionValue::new()) };
        self.value = Some(at);
        Some(at)
    }

    /// The session's value, which stands while the places do; `None` before it was made.
    #[cfg(feature = "publisher-settings")]
    pub(crate) fn value(&mut self, (): ()) -> Option<NonNull<crate::session_value::SessionValue>> {
        self.value_at()
    }

    /// [`Self::value`], read where the places are lent to read alone.
    #[cfg(feature = "publisher-settings")]
    pub(crate) fn value_at(&self) -> Option<NonNull<crate::session_value::SessionValue>> {
        self.value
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

    fn laid(laid: &Laid, mut at: PlacesAt, rows: &KindRows) -> Self {
        Self::of(ROWS.map(|row| row.lend(laid, &mut at, rows)))
    }
}

impl Drop for PicoPlaces {
    fn drop(&mut self) {
        // The value and the caches' memory: every cache went with its publisher before the places.
        #[cfg(wz_session_value)]
        if let Some(value) = self.value {
            // SAFETY: the value made at its place (`Self::make_value`), dropped once, here;
            // nothing reaches it once the session's state went.
            unsafe { core::ptr::drop_in_place(value.as_ptr()) };
        }
        #[cfg(feature = "advanced")]
        if let Some(memory) = self.cache.take() {
            // SAFETY: the memory made at its place (`Self::cache_memory`), dropped once, here;
            // nothing reaches it once the session's engine went.
            unsafe { core::ptr::drop_in_place(memory.as_ptr()) };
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
        assert_eq!(ROWS[1].layout.size() != 0, cfg!(wz_session_value));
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

    /// The places of a session that keeps `rows`, lent as its open lends them, over memory of the
    /// test's own that is never given back.
    fn lent(rows: &KindRows) -> PicoPlaces {
        use wz_session_core::bounded::{Arena, At, CellsAt};

        let past = |opened: bool, from: CellsAt| {
            ROWS.iter()
                .filter(|row| row.per.with_the_open() == opened && row.count(rows) != 0)
                .fold(from, |at, row| at.past(row.bytes(rows), row.count(rows)))
        };
        let opened = past(true, CellsAt::START);
        let end = past(false, opened);
        let head = end.record.offset();
        let bytes = head + end.cells.offset();
        let words = std::vec![0_u128; bytes.div_ceil(16)];
        let base = NonNull::from(Box::leak(words.into_boxed_slice())).cast::<u8>();
        // SAFETY: the memory is zero, aligned as an arena's spans start, and the test's for good.
        let arena = unsafe { Arena::over_zeroed(base, bytes) };
        // SAFETY: the cursors lay each table apart, inside the arena's two sections.
        let laid = unsafe { Laid::over(&arena, head) };
        let at = PlacesAt {
            record: At::START,
            opened: At::BODY,
            kept: opened.cells,
        };
        PicoPlaces::laid(&laid, at, rows)
    }

    /// A session's places are as many as its rows say, each lent once until it is given back: one
    /// for its handle, and in a build with the advanced plane as many for a kind's objects as the
    /// session keeps rows of the kind. Turned red by a place lent twice, or by one past the rows.
    #[test]
    fn a_sessions_places_are_as_many_as_its_rows_and_no_more() {
        let mut places = lent(&KindRows::NONE.with(EntityKind::AdvancedPublisher, 2));
        let handle = places.claim_handle(()).expect("the handle's place");
        assert_eq!(places.claim_handle(()), None);
        assert!(places.give_back(HANDLE, handle));
        assert_eq!(places.claim_handle(()), Some(handle));
        let objects: std::vec::Vec<_> =
            core::iter::from_fn(|| places.claim_object(EntityKind::AdvancedPublisher)).collect();
        assert_eq!(objects.len(), 2 * usize::from(cfg!(feature = "advanced")));
    }

    /// The memory of a session's caches is made once, in its place, over the bytes the session
    /// gives them, every one free, and the one a later call answers; a session that gives its caches
    /// no byte keeps none. Turned red by a memory made again
    /// at each call, one laid over its own head, or one made for no byte.
    #[cfg(feature = "advanced")]
    #[test]
    fn the_caches_memory_is_made_once_over_the_bytes_the_session_gives_them() {
        use wz_session_core::cache_arena::CacheTable;
        let given = KindRows::NONE.holding_cache(512);
        assert!(lent(&KindRows::NONE).cache_memory(()).is_none());
        let mut places = lent(&given);
        let made = places.cache_memory(()).expect("the caches' memory");
        let again = places.cache_memory(()).expect("the one made");
        assert!(core::ptr::eq(made.get(), again.get()), "made once");
        assert_eq!(made.get().free(), 512 - CacheTable::control_bytes(512));
        let mut other = lent(&given);
        let theirs = other.cache_memory(()).expect("a session's own");
        assert!(!core::ptr::eq(made.get(), theirs.get()));
    }
}
