// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The places this ABI keeps in a session's region ([`wz_capi_port::AbiPlaces`]): the place of
//! the session's handle, the place of the value its entities reach, a table of places for each kind of
//! entity whose object keeps one (an advanced publisher's, an advanced subscriber's), as many as the
//! session's limit of the kind admits, and the place of the memory the session's advanced caches
//! keep their samples in. The engine lends them from the session's arena at its open, keeps them
//! with the session's state under its one lock, and drops them after every other part of that state, the
//! watchers of its faces among them. This ABI's open writes the session's own places, the handle's
//! and the value's, by the addresses it is handed ([`OwnPlaces`]), and everything after it reaches
//! the places through [`wz_capi_coop::Session::with_places`] alone, so one session's objects take no
//! memory of the process's and none of another session's.

use core::alloc::Layout;
use core::ptr::NonNull;

use wz_capi_port::{AbiPlaces, KindRows, PlaceRow, PlacesAt, PlacesLate, PlacesPer};
#[cfg(feature = "advanced")]
use wz_ext_pubsub::advanced_cache::{CacheMemory, CacheMemoryAt};
use wz_session_core::bounded::{At, Laid};
use wz_session_core::byte_cells::LentByteCells;
#[cfg(feature = "advanced")]
use wz_session_core::cache_arena::CacheLate;
#[cfg(feature = "advanced")]
use wz_session_core::held_place::{SparePlaces, TableLate};
use wz_session_core::session_tables::EntityKind;

/// The layout of the place of the session's value.
const VALUE_LAYOUT: Layout = Layout::new::<crate::session_value::SessionValue>();

/// The place of the session's handle.
const HANDLE: PlaceRow = PlaceRow::session(crate::session::SessionPlace::LAYOUT);
/// The place of the session's value (`crate::session_value`).
const VALUE: PlaceRow = PlaceRow::session(VALUE_LAYOUT);
/// The place of the memory the session's advanced caches keep their samples in.
#[cfg(feature = "advanced")]
const CACHE: PlaceRow = PlaceRow::session_cache(CacheMemory::HEAD);

/// The rows of the objects of each kind of entity that keeps one, none in a build without the
/// advanced plane.
#[cfg(feature = "advanced")]
const OBJECTS: [PlaceRow; 2] = [
    PlaceRow::row_of(
        EntityKind::AdvancedSubscriber,
        crate::object_slot::object_place(EntityKind::AdvancedSubscriber),
    ),
    PlaceRow::row_of(
        EntityKind::AdvancedPublisher,
        crate::object_slot::object_place(EntityKind::AdvancedPublisher),
    ),
];
#[cfg(not(feature = "advanced"))]
const OBJECTS: [PlaceRow; 0] = [];

/// The rows of this ABI's places, the handle's, the value's, then the advanced plane's where the
/// build has it, the objects' and the caches', in the order the open lends them. A row of no bytes,
/// of a plane the build leaves out, takes none of the session's memory.
#[cfg(feature = "advanced")]
const ROWS: [PlaceRow; 5] = {
    let [subscribers, publishers] = OBJECTS;
    [HANDLE, VALUE, subscribers, publishers, CACHE]
};
#[cfg(not(feature = "advanced"))]
const ROWS: [PlaceRow; 2] = [HANDLE, VALUE];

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

/// The places of the session's own that its open writes, by their addresses: reached by the open
/// alone, with no hold of the session's lock.
#[derive(Clone, Copy)]
pub(crate) struct OwnPlaces {
    /// The place of the session's handle, of [`crate::session::SessionPlace::LAYOUT`], which the
    /// open makes there once.
    pub(crate) handle: NonNull<u8>,
    /// The session's value, which the places make in its place and drop.
    pub(crate) value: NonNull<crate::session_value::SessionValue>,
}

/// This ABI's places in one session: a table of the objects of each kind of entity that keeps one
/// ([`OBJECTS`]), and what was made in the session's own places.
pub(crate) struct PicoPlaces {
    tables: [Table; OBJECTS.len()],
    /// How far the advanced publishers' table is committed.
    #[cfg(feature = "advanced")]
    publishers_late: TableLate,
    /// How far the advanced subscribers' is.
    #[cfg(feature = "advanced")]
    subscribers_late: TableLate,
    /// The session's value, made in its place with these places.
    value: NonNull<crate::session_value::SessionValue>,
    /// The place of the memory of the session's advanced caches, of no bytes for a session that
    /// gives them none.
    #[cfg(feature = "advanced")]
    cache_place: NonNull<[u8]>,
    /// How far that place is committed.
    #[cfg(feature = "advanced")]
    cache_late: CacheLate,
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
    /// The table of the places of the objects of `kind`'s entities among [`OBJECTS`]; `None` for a
    /// kind whose object keeps none, or one the build leaves out.
    fn row_of(kind: EntityKind) -> Option<usize> {
        OBJECTS
            .iter()
            .position(|row| row.per == PlacesPer::RowOf(kind) && row.layout.size() != 0)
    }

    /// A free place of `row`, the claimant's until it gives it back; `None` when every one is lent
    /// or the row holds none.
    #[cfg(any(feature = "advanced", test))]
    fn claim(&mut self, row: usize) -> Option<NonNull<u8>> {
        let table = self.tables.get(row)?;
        let buffer = table.claim()?;
        let (base, _) = buffer.raw();
        // The claim is held by the place from here and ended by `give_back`, not by the
        // buffer's drop.
        core::mem::forget(buffer);
        Self::lent_at(row, table, NonNull::new(base)?)
    }

    /// The place of `row` lent for the buffer of `table` at `at`, and the buffer whose place is at
    /// `at`: the one at the table's other end where the row is lent down ([`PlacesPer::lent_down`]).
    fn lent_at(row: usize, table: &Table, at: NonNull<u8>) -> Option<NonNull<u8>> {
        if OBJECTS.get(row)?.per.lent_down() {
            table.turned(at)
        } else {
            Some(at)
        }
    }

    /// Give back `at`, a place of `row` this claimant gives up with this call, what it kept
    /// there let go of; `false`, changing nothing, for a place these places did not lend.
    fn give_back(&mut self, row: usize, at: NonNull<u8>) -> bool {
        let Some(table) = self.tables.get(row) else {
            return false;
        };
        // SAFETY: the claimant gives the place up with this call, so nothing uses its bytes after.
        Self::lent_at(row, table, at).is_some_and(|at| unsafe { table.release_at(at) })
    }

    /// A place for the object of one of the session's entities of `kind`: `None` when as many as
    /// the session's limit of the kind admits are lent, the kind keeps none, or the system has no
    /// page to give for a place lent for the first time.
    #[cfg(any(feature = "advanced", test))]
    pub(crate) fn claim_object(&mut self, kind: EntityKind) -> Option<NonNull<u8>> {
        let row = Self::row_of(kind)?;
        let at = self.claim(row)?;
        #[cfg(feature = "advanced")]
        if TableLate::WAITS && !self.commit_lent(row, kind, at) {
            self.give_back(row, at);
            return None;
        }
        Some(at)
    }

    /// How many objects of `kind` the session's limit admits, where every one's place is lent;
    /// `None` where one is free.
    #[cfg(feature = "advanced")]
    pub(crate) fn all_held(&mut self, kind: EntityKind) -> Option<usize> {
        let table = self.tables.get(Self::row_of(kind)?)?;
        (!table.has_free()).then(|| table.capacity())
    }

    /// Commit what an object of `kind` writes of `at`, the place of `row` just lent; `false` when
    /// the system has no page to give.
    #[cfg(feature = "advanced")]
    fn commit_lent(&mut self, row: usize, kind: EntityKind, at: NonNull<u8>) -> bool {
        use crate::object_slot::{object_place, SUBSCRIBER_PLACE};
        let Some(first) = self
            .tables
            .get(row)
            .and_then(|table| Self::lent_at(row, table, table.first()?))
        else {
            return false;
        };
        // SAFETY: each table is the one the open said its count of, its places reached under the
        // session's lock alone, which the call holds; it lends them in order, `at` just now.
        unsafe {
            match kind {
                EntityKind::AdvancedPublisher => {
                    self.publishers_late
                        .reach_down(first, at, object_place(kind).size())
                }
                // Its memory is told of the place once the session's lock is let go of.
                EntityKind::AdvancedSubscriber if self.caches_borrow() => true,
                EntityKind::AdvancedSubscriber => {
                    self.subscribers_late.open(first, at, &SUBSCRIBER_PLACE)
                }
                _ => true,
            }
        }
    }

    /// Whether the session's caches borrow the bytes of its subscribers' places none holds, so every
    /// place lent and given back is told their memory ([`Self::cache_memory`]), which commits it too.
    #[cfg(feature = "advanced")]
    fn caches_borrow(&self) -> bool {
        SparePlaces::LENDS && !self.cache_place.is_empty()
    }

    /// The memory of the session's caches where they borrow its subscribers' places: `None` where
    /// they do not.
    #[cfg(feature = "advanced")]
    pub(crate) fn borrowing_memory(&mut self, (): ()) -> Option<CacheMemoryAt> {
        if self.caches_borrow() {
            self.cache_memory(())
        } else {
            None
        }
    }

    /// [`Self::claim_object`], and the memory of the session's caches where it borrows the places of
    /// `kind` ([`Self::borrowing_memory`]), which is told of the place once the session's lock is let
    /// go of.
    #[cfg(feature = "advanced")]
    pub(crate) fn claim_lent(
        &mut self,
        kind: EntityKind,
    ) -> Option<(NonNull<u8>, Option<CacheMemoryAt>)> {
        let at = self.claim_object(kind)?;
        let memory = match kind {
            EntityKind::AdvancedSubscriber => self.borrowing_memory(()),
            _ => None,
        };
        Some((at, memory))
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
        self.stand_no_more(lender);
        self.give_back_object((kind, at))
    }

    /// Take the lender at `lender` off the places held standing, where it is among them.
    #[cfg(feature = "advanced")]
    fn stand_no_more(&mut self, lender: NonNull<crate::object_slot::Lender>) {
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
    }

    /// The memory of the session's caches that is to have the subscriber's place whose lender lies at
    /// `lender`, which stands no more: these places read nothing in it from here. `None`, changing
    /// nothing, where the caches borrow none ([`Self::borrowing_memory`]).
    #[cfg(feature = "advanced")]
    pub(crate) fn leave_to_caches(
        &mut self,
        lender: NonNull<crate::object_slot::Lender>,
    ) -> Option<CacheMemoryAt> {
        let memory = self.borrowing_memory(())?;
        self.stand_no_more(lender);
        Some(memory)
    }

    /// The session's value, which stands while the places do.
    pub(crate) fn value(&mut self, (): ()) -> NonNull<crate::session_value::SessionValue> {
        self.value_at()
    }

    /// [`Self::value`], read where the places are lent to read alone.
    pub(crate) fn value_at(&self) -> NonNull<crate::session_value::SessionValue> {
        self.value
    }

    /// The memory the session's advanced caches keep their samples in, made in its place at the
    /// first call; `None` for a session that gives
    /// its caches no byte. It stands while the places do, so while the session's engine is held.
    /// Only its address is taken under the session's lock: what is done with the memory is done
    /// under its own.
    #[cfg(feature = "advanced")]
    pub(crate) fn cache_memory(&mut self, (): ()) -> Option<CacheMemoryAt> {
        let memory = match self.cache {
            Some(memory) => memory,
            None => {
                if self.cache_place.is_empty() {
                    return None;
                }
                let subscribers = Self::row_of(EntityKind::AdvancedSubscriber)
                    .and_then(|row| self.tables.get(row));
                let spare = subscribers
                    .filter(|_| SparePlaces::LENDS)
                    .and_then(|table| Some((table.first()?, table.capacity())))
                    // SAFETY: the table's places, zero as the arena is at the open, stand while these
                    // places do; none was lent yet, and the memory is told of each from here on
                    // (`Self::caches_borrow`).
                    .map(|(first, count)| unsafe {
                        SparePlaces::new(
                            first,
                            count,
                            &crate::object_slot::SUBSCRIBER_PLACE,
                            self.subscribers_late,
                        )
                    });
                // SAFETY: the row's place is the memory's head and the caches' bytes after it,
                // aligned as the head is, zero as the arena is at the open, committed as far as the
                // open said, and the memory's alone until the places drop it. The table lies in the
                // same arena.
                let memory =
                    unsafe { CacheMemory::make_in(self.cache_place, self.cache_late, spare) };
                // SAFETY: the memory was made just above, and the session's value stands while the
                // places do, which drop both.
                #[cfg(feature = "session-counts")]
                unsafe {
                    let counts = NonNull::from(self.value.as_ref().history());
                    memory.as_ref().count_in(counts);
                }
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

    /// What the session's advanced publishers' caches lost; a build of none lost nothing.
    #[cfg(feature = "session-counts")]
    fn write_counts(&self, counts: &mut wz_capi_port::SessionCounts) {
        #[cfg(feature = "advanced")]
        let (dropped, not_kept) = {
            // SAFETY: the session's value stands while the places do.
            let history = unsafe { self.value.as_ref() }.history();
            (history.dropped(), history.not_kept())
        };
        #[cfg(not(feature = "advanced"))]
        let (dropped, not_kept) = (0, 0);
        counts.history_dropped = dropped;
        counts.history_not_kept = not_kept;
    }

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

    type Own = OwnPlaces;

    fn own(laid: &Laid, at: At) -> OwnPlaces {
        let mut at = at;
        // Neither place is counted by a kind.
        let mut place = |row: PlaceRow| row.place(laid, &mut at, &KindRows::NONE);
        OwnPlaces {
            handle: place(HANDLE).cast(),
            value: place(VALUE).cast(),
        }
    }

    /// The session's value is made here, no time given yet.
    fn laid(
        own: OwnPlaces,
        laid: &Laid,
        mut at: PlacesAt,
        rows: &KindRows,
        late: PlacesLate,
    ) -> Self {
        #[cfg(not(feature = "advanced"))]
        let _ = late;
        // SAFETY: the place is the session's, valid and aligned for one value, holding none, never
        // moved while these places stand, which drop the value once, as they go.
        unsafe {
            own.value
                .as_ptr()
                .write(crate::session_value::SessionValue::new());
        }
        Self {
            tables: OBJECTS.map(|row| row.lend(laid, &mut at, rows)),
            #[cfg(feature = "advanced")]
            publishers_late: late.publishers,
            #[cfg(feature = "advanced")]
            subscribers_late: late.subscribers,
            value: own.value,
            #[cfg(feature = "advanced")]
            cache_place: CACHE.place(laid, &mut at.kept, rows),
            #[cfg(feature = "advanced")]
            cache_late: late.cache,
            #[cfg(feature = "advanced")]
            cache: None,
            #[cfg(feature = "advanced")]
            standing: None,
        }
    }
}

impl Drop for PicoPlaces {
    fn drop(&mut self) {
        // The caches' memory, which may count in the value, then the value: every cache went with its
        // publisher before the places.
        #[cfg(feature = "advanced")]
        if let Some(memory) = self.cache.take() {
            // SAFETY: the memory made at its place (`Self::cache_memory`), dropped once, here;
            // nothing reaches it once the session's engine went.
            unsafe { core::ptr::drop_in_place(memory.as_ptr()) };
        }
        // SAFETY: the value made at its place with these places (`AbiPlaces::laid`), dropped once,
        // here; nothing reaches it once the session's state went.
        unsafe {
            core::ptr::drop_in_place(self.value.as_ptr());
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
            ROWS[0],
            PlaceRow::session(crate::session::SessionPlace::LAYOUT)
        );
        assert_eq!(ROWS[1].per, PlacesPer::Session);
        assert_eq!(ROWS[1].layout, VALUE_LAYOUT);
        #[cfg(feature = "advanced")]
        assert_eq!(ROWS[4], PlaceRow::session_cache(CacheMemory::HEAD));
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
                assert_eq!(OBJECTS[row].per, PlacesPer::RowOf(kind));
                assert_eq!(ROWS[2 + row], OBJECTS[row]);
                assert_eq!(OBJECTS[row].layout, crate::object_slot::object_place(kind));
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
    /// test's own that is never given back, and the session's own among them.
    fn lent(rows: &KindRows) -> (OwnPlaces, PicoPlaces) {
        use wz_session_core::bounded::{Arena, CellsAt};

        let kept = ROWS
            .iter()
            .filter(|row| row.per.with_the_open())
            .fold(At::BODY, |at, row| at.past(row.layout.size()));
        let start = CellsAt {
            record: At::START,
            cells: kept,
        };
        let end = ROWS
            .iter()
            .filter(|row| !row.per.with_the_open() && row.count(rows) != 0)
            .fold(start, |at, row| {
                if row.per.in_a_table() {
                    return at.past(row.bytes(rows), row.count(rows));
                }
                CellsAt {
                    cells: at.cells.past(row.bytes(rows)),
                    ..at
                }
            });
        let head = end.record.offset();
        let bytes = head + end.cells.offset();
        // On a page, as a block committed in parts is.
        let block = core::alloc::Layout::from_size_align(bytes.next_multiple_of(4096), 4096)
            .expect("a layout");
        // SAFETY: a layout of some bytes, as the session's own places take some.
        let base = NonNull::new(unsafe { std::alloc::alloc_zeroed(block) }).expect("a block");
        // SAFETY: the memory is zero, aligned as an arena's spans start, and the test's for good.
        let arena = unsafe { Arena::over_zeroed(base, bytes) };
        // SAFETY: the cursors lay each table apart, inside the arena's two sections.
        let laid = unsafe { Laid::over(&arena, head) };
        let at = PlacesAt {
            record: At::START,
            kept,
        };
        let own = PicoPlaces::own(&laid, At::BODY);
        (
            own,
            PicoPlaces::laid(own, &laid, at, rows, PlacesLate::WHOLE),
        )
    }

    /// A session's places are as many as its rows say: one for its handle, aligned for it and apart
    /// from the value's, and in a build with the advanced plane as many for a kind's objects as the
    /// session keeps rows of the kind, each lent once until it is given back. Turned red by a
    /// handle's place that lies on the value's, a place lent twice, or one past the rows.
    #[test]
    fn a_sessions_places_are_as_many_as_its_rows_and_no_more() {
        let (own, mut places) = lent(&KindRows::NONE.with(EntityKind::AdvancedPublisher, 2));
        let handle = crate::session::SessionPlace::LAYOUT;
        assert!(own.handle.as_ptr().addr().is_multiple_of(handle.align()));
        assert!(own.value.as_ptr().addr() >= own.handle.as_ptr().addr() + handle.size());
        let objects: std::vec::Vec<_> =
            core::iter::from_fn(|| places.claim_object(EntityKind::AdvancedPublisher)).collect();
        assert_eq!(objects.len(), 2 * usize::from(cfg!(feature = "advanced")));
    }

    /// What a first advanced publisher with a cache writes lies together: its place ends where the
    /// links of its table's places start, and the memory of the session's caches lies right past
    /// those. Each publisher after it has the place below the last one's, one given back is the next
    /// one's, and an address of no place is not taken back. Turned red by a first place that lies at
    /// the table's far end from the caches, a place lent twice, or a give-back read from that end.
    #[cfg(feature = "advanced")]
    #[test]
    fn a_first_publishers_place_lies_beside_the_caches_memory() {
        use wz_session_core::bounded::ARENA_ALIGN;
        const KIND: EntityKind = EntityKind::AdvancedPublisher;
        const COUNT: usize = 3;
        let rows = KindRows::NONE
            .with(KIND, COUNT)
            .with(EntityKind::AdvancedSubscriber, 2)
            .holding_cache(4096);
        let (_, mut places) = lent(&rows);
        let size = crate::object_slot::object_place(KIND).size();
        let cache = places.cache_place.cast::<u8>().addr().get();
        let claimed = [(); COUNT].map(|()| places.claim_object(KIND).expect("a free place"));
        let apart = cache.checked_sub(claimed[0].addr().get() + size);
        let links = LentByteCells::links_bytes(COUNT);
        assert!(
            apart.is_some_and(|apart| (links..links + ARENA_ALIGN).contains(&apart)),
            "{apart:?} bytes between the first place and the caches, {links} of links"
        );
        for pair in claimed.windows(2) {
            assert_eq!(pair[1].addr().get() + size, pair[0].addr().get());
        }
        assert_eq!(places.claim_object(KIND), None, "every place is lent");
        // SAFETY: a byte inside the first publisher's place.
        let inside = unsafe { claimed[0].add(8) };
        assert!(!places.give_back_object((KIND, inside)));
        assert!(places.give_back_object((KIND, claimed[1])));
        assert_eq!(places.claim_object(KIND), Some(claimed[1]));
    }

    /// Where a block is committed in parts, a system that has no page for an advanced subscriber's
    /// place refuses the subscriber alone: its place is free again and is the next one's once the
    /// system has the page, whether the session's caches borrow its subscribers' places or it keeps
    /// none. Turned red by a place handed out with no page under it, or by one lost to the refusal.
    #[cfg(all(feature = "advanced", wz_pools_late))]
    #[test]
    fn a_subscriber_whose_page_the_system_refuses_leaves_its_place_free() {
        use std::cell::Cell;
        use wz_heap::late_commit::{LateBlock, LateRef, OpenCommit, PAGE};
        const KIND: EntityKind = EntityKind::AdvancedSubscriber;
        std::thread_local!(static GIVES: Cell<bool> = const { Cell::new(true) });
        unsafe fn door(_: NonNull<u8>, _: usize) -> bool {
            GIVES.get()
        }
        /// A place for a subscriber as an object's lending claims it: committed under the session's
        /// lock, or by the memory of the caches that borrow it, which a refusal of gives it back.
        fn lent_one(places: &mut PicoPlaces) -> Option<NonNull<u8>> {
            let (at, memory) = places.claim_lent(KIND)?;
            if memory.is_some_and(|memory| !memory.get().hold_place(at)) {
                assert!(places.give_back_object((KIND, at)));
                return None;
            }
            Some(at)
        }
        let rows = KindRows::NONE.with(KIND, 2);
        for (rows, borrow) in [(rows, false), (rows.holding_cache(64 * 1024), true)] {
            GIVES.set(true);
            let (_, mut places) = lent(&rows);
            assert_eq!(places.caches_borrow(), borrow && SparePlaces::LENDS);
            let row = PicoPlaces::row_of(KIND).expect("the subscribers' table");
            let first = places.tables[row].first().expect("the first place");
            let account: &'static LateBlock = Box::leak(Box::new(LateBlock::new(door)));
            let from = first.as_ptr().addr() % PAGE;
            let place = OBJECTS[row].layout.size();
            // SAFETY: the places' block starts on a page at or before the first one's; it and the
            // account are the test's for good, and nothing of the places was reached yet.
            let column = unsafe {
                let mut walk = OpenCommit::new(first.sub(from), 0, LateRef::new(account.into()));
                walk.column(from, place, 2, 0)
            };
            places.subscribers_late = TableLate::of(column.expect("the door gives"));
            let waiting = account.waiting();
            assert!(waiting > place, "both places wait: {waiting}");
            // It may lie whole in the page the block has committed before the table.
            let one = lent_one(&mut places).expect("the first place");
            let before = account.waiting();
            GIVES.set(false);
            assert_eq!(lent_one(&mut places), None, "no page to give");
            assert_eq!(places.all_held(KIND), None, "its place is free");
            assert_eq!(account.waiting(), before, "nothing was committed");
            GIVES.set(true);
            let two = lent_one(&mut places).expect("the page came");
            assert_ne!(one, two);
            assert_eq!(places.all_held(KIND), Some(2));
            assert!(
                account.waiting() + place > waiting,
                "their first pages alone"
            );
        }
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
        assert!(lent(&KindRows::NONE).1.cache_memory(()).is_none());
        let (_, mut places) = lent(&given);
        let made = places.cache_memory(()).expect("the caches' memory");
        let again = places.cache_memory(()).expect("the one made");
        assert!(core::ptr::eq(made.get(), again.get()), "made once");
        assert_eq!(made.get().free(), 512 - CacheTable::control_bytes(512));
        let (_, mut other) = lent(&given);
        let theirs = other.cache_memory(()).expect("a session's own");
        assert!(!core::ptr::eq(made.get(), theirs.get()));
    }
}
