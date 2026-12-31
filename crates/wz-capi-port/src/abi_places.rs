// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The places an ABI keeps in a session's region (L4): the rows its places ask the session's plan
//! for, each a layout for the session, for each row the session keeps of a kind of its entities or
//! for the session's advanced caches, and the places and tables the open lends it from them. The
//! engine adds the rows to the plan, lends them at the open and keeps the value the ABI makes of
//! them for the session's life, under the session's lock; it reads nothing in it.

use core::alloc::Layout;
use core::ptr::NonNull;
use wz_session_core::bounded::{At, CellsAt, Laid};
use wz_session_core::byte_cells::{CellFlag, LentByteCells};
use wz_session_core::cache_arena::CacheLate;
use wz_session_core::held_place::TableLate;
use wz_session_core::session_tables::{EntityKind, ENTITY_KINDS};

/// The most rows an ABI's places state ([`AbiPlaces::ROWS`]): a session's plan has room for this
/// many beside its own rows, as it has for every row of the build. A session's handle and its
/// connectivity hub have a row each, and in a build that hosts the advanced plane
/// (`column-sides`) so do its publishers' objects, its subscribers' and their caches.
pub const MOST_PLACE_ROWS: usize = 2 + 3 * cfg!(feature = "column-sides") as usize;

/// How far the places an ABI's open does not write are committed: the tables of its objects of the
/// kinds named, and the advanced caches', a column from its first byte. A table of another kind is
/// committed at the open.
#[derive(Clone, Copy, Debug)]
pub struct PlacesLate {
    /// The advanced publishers' table.
    pub publishers: TableLate,
    /// The advanced subscribers' table.
    pub subscribers: TableLate,
    /// The caches'.
    pub cache: CacheLate,
}

impl PlacesLate {
    /// Places committed whole.
    pub const WHOLE: Self = Self {
        publishers: TableLate::WHOLE,
        subscribers: TableLate::WHOLE,
        cache: CacheLate::WHOLE,
    };
}

/// What counts the places of a row of an ABI's places ([`PlaceRow`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlacesPer {
    /// One place for the session.
    Session,
    /// One place for each row the session keeps of the kind, as many as the session's limit of
    /// the kind admits.
    RowOf(EntityKind),
    /// One place for the session's advanced caches: the bytes the session gives them
    /// ([`KindRows::cache_bytes`]) after the row's layout; none for a session that gives none.
    SessionCache,
}

impl PlacesPer {
    /// Whether the open writes the places so counted: the session's one place, and none that
    /// waits for an entity or a cache of the program's.
    pub const fn with_the_open(self) -> bool {
        matches!(self, Self::Session)
    }

    /// Whether the places so counted are a table's, each lent to one entity after another and given
    /// back ([`PlaceRow::lend`]); otherwise the row is one place of the session's own
    /// ([`PlaceRow::place`]).
    pub const fn in_a_table(self) -> bool {
        matches!(self, Self::RowOf(_))
    }

    /// Whether the places so counted are lent from their table's last down
    /// ([`LentByteCells::turned`]), so the first lent lies beside the row after it: the advanced
    /// publishers', beside the memory of the caches the first of them keeps its samples in.
    pub const fn lent_down(self) -> bool {
        matches!(self, Self::RowOf(EntityKind::AdvancedPublisher))
    }
}

/// One row of an ABI's places: the layout of each place, and what counts them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlaceRow {
    /// The layout of each place, at most as aligned as a span of the session's arena starts on:
    /// of the start of the place, for one longer than it ([`PlacesPer::SessionCache`]).
    pub layout: Layout,
    /// What counts the places.
    pub per: PlacesPer,
}

impl PlaceRow {
    /// A row of one place of `layout` for the session.
    pub const fn session(layout: Layout) -> Self {
        Self {
            layout,
            per: PlacesPer::Session,
        }
    }

    /// A row of a place of `layout` for each row the session keeps of `kind`.
    pub const fn row_of(kind: EntityKind, layout: Layout) -> Self {
        Self {
            layout,
            per: PlacesPer::RowOf(kind),
        }
    }

    /// A row of one place for the session's advanced caches, whose bytes lie after `head`.
    pub const fn session_cache(head: Layout) -> Self {
        Self {
            layout: head,
            per: PlacesPer::SessionCache,
        }
    }

    /// The bytes of each place of the row in a session that keeps `rows`; past the address space,
    /// as many as it holds, for which no plan lays out a table.
    pub const fn bytes(&self, rows: &KindRows) -> usize {
        match self.per {
            PlacesPer::Session | PlacesPer::RowOf(_) => self.layout.size(),
            PlacesPer::SessionCache => self.layout.size().saturating_add(rows.cache_bytes()),
        }
    }

    /// How many places of the row a session that keeps `rows` holds: none for a row of no bytes,
    /// for which the plan lays out no table.
    pub const fn count(&self, rows: &KindRows) -> usize {
        if self.layout.size() == 0 {
            return 0;
        }
        match self.per {
            PlacesPer::Session => 1,
            PlacesPer::RowOf(kind) => rows.of_kind(kind),
            PlacesPer::SessionCache => (rows.cache_bytes() != 0) as usize,
        }
    }

    /// The row's one place, counted by the session and by none of its entities
    /// ([`PlacesPer::in_a_table`]), in `laid` at `*at`, where the session's plan laid it out:
    /// [`Self::bytes`] of it, and none for a row of no place, which takes no byte of the arena.
    /// `*at` is stepped past it to the next row of its run. Nobody competes for it, so it lies
    /// there with no record of a hold and nothing to claim.
    #[inline(always)]
    pub fn place(&self, laid: &Laid, at: &mut At, rows: &KindRows) -> NonNull<[u8]> {
        debug_assert!(!self.per.in_a_table(), "a place an entity's row counts");
        let bytes = if self.count(rows) == 0 {
            0
        } else {
            self.bytes(rows)
        };
        let first = laid.at(*at, bytes);
        *at = at.past(bytes);
        NonNull::slice_from_raw_parts(first, bytes)
    }

    /// The table of a row an entity's kind counts ([`PlacesPer::in_a_table`]), made in `laid` at
    /// `*at`, where the session's plan laid it out: [`Self::count`] cells of [`Self::bytes`], each
    /// flagged as `F` flags it, and the table of none for a row of no place, which takes no byte of
    /// the arena. `*at` is stepped past it, its record's span and its links' and cells', to the
    /// next row, as the plan lays the rows out one after another. The links of a table lent from its
    /// last place down lie past its places ([`PlacesPer::lent_down`]). Out of line: an ABI's rows are made
    /// by one body each, not a body unrolled for every row.
    #[inline(never)]
    pub fn lend<F: CellFlag>(
        &self,
        laid: &Laid,
        at: &mut PlacesAt,
        rows: &KindRows,
    ) -> LentByteCells<F> {
        debug_assert!(self.per.in_a_table(), "the session's one place");
        let (bytes, count) = (self.bytes(rows), self.count(rows));
        if count == 0 {
            return LentByteCells::none();
        }
        let table = CellsAt {
            record: at.record,
            cells: at.kept,
        };
        let next = table.past(bytes, count);
        (at.record, at.kept) = (next.record, next.cells);
        if self.per.lent_down() {
            laid.byte_cells_before_links_of::<F>(table, bytes, count)
        } else {
            laid.byte_cells_of::<F>(table, bytes, count)
        }
    }
}

/// Where a session's plan laid out the places of an ABI's that their first user writes, past what
/// the open does ([`PlacesPer::with_the_open`]): the records of its tables one after another, and
/// the places.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlacesAt {
    /// Where the next record lies.
    pub record: At,
    /// Where the next table's links and places lie, or the next place of the session's own.
    pub kept: At,
}

/// What a session keeps that counts an ABI's places, as its open resolved it under its limits: the
/// rows of each kind of its entities, each at its kind's place in [`EntityKind::ALL`]
/// ([`PlacesPer::RowOf`]), and the bytes it gives its advanced caches
/// ([`PlacesPer::SessionCache`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KindRows {
    kinds: [usize; ENTITY_KINDS],
    cache_bytes: usize,
}

impl KindRows {
    /// No row of any kind, and no byte of cache.
    pub const NONE: Self = Self::new([0; ENTITY_KINDS]);

    /// `rows`, each the rows of the kind at its place in [`EntityKind::ALL`], and no byte of
    /// cache.
    pub const fn new(rows: [usize; ENTITY_KINDS]) -> Self {
        Self {
            kinds: rows,
            cache_bytes: 0,
        }
    }

    /// These rows, `bytes` given to the session's advanced caches.
    pub const fn holding_cache(mut self, bytes: usize) -> Self {
        self.cache_bytes = bytes;
        self
    }

    /// The bytes the session gives its advanced caches, its subscribers' hold-backs among them.
    pub const fn cache_bytes(&self) -> usize {
        self.cache_bytes
    }

    /// These rows, `count` of them of `kind`.
    pub const fn with(mut self, kind: EntityKind, count: usize) -> Self {
        if let Some((_, [rows, ..])) = self.kinds.split_at_mut_checked(kind as usize) {
            *rows = count;
        }
        self
    }

    /// The rows the session keeps of `kind`.
    pub const fn of_kind(&self, kind: EntityKind) -> usize {
        // Every kind has its place among the rows, so the read always finds one.
        match self.kinds.split_at_checked(kind as usize) {
            Some((_, [rows, ..])) => *rows,
            _ => 0,
        }
    }
}

/// The places an ABI keeps in a session's region: the rows it asks the session's plan for, the
/// session's own places among them, and its tables lent from the others. The engine adds the rows to
/// the plan, hands the open's own places on as the session's memory is taken, lends the tables at the
/// open, keeps the value for the session's life, reached under the session's lock alone, and drops
/// it after every other part of the session's state; it reads nothing in it.
pub trait AbiPlaces: Sized + Send + Sync + 'static {
    /// The ABI's rows, at most [`MOST_PLACE_ROWS`]: a constant of its type, so a plan laid out
    /// where the build fixes it as a constant holds them (a trait's methods are not `const`, its
    /// constants are). The advanced subscribers' table lies before the advanced publishers', whose
    /// first place meets the caches' memory after it ([`PlacesPer::lent_down`]), and an open walks the
    /// block once.
    const ROWS: &'static [PlaceRow];

    /// The session's places the open writes ([`PlacesPer::with_the_open`]), by their addresses: what
    /// the ABI's open reaches of them without the session.
    type Own: Copy;

    /// The session's own places in its region `laid` from `at`, where its plan laid them out: each
    /// row's the open writes in the order of [`Self::ROWS`], as [`PlaceRow::place`] answers it.
    /// Asked as the session's memory is taken, before anything of it is written.
    fn own(laid: &Laid, at: At) -> Self::Own;

    /// The places over `own`, what the session keeps in them made there, and the rows their first
    /// user writes, in the session's region `laid` from `at`, where its plan laid them out: each in
    /// the order of [`Self::ROWS`], once, counted by the session's `rows`. The tables' places and the
    /// place of the session's advanced caches are committed as far as `late` says.
    fn laid(own: Self::Own, laid: &Laid, at: PlacesAt, rows: &KindRows, late: PlacesLate) -> Self;

    /// The next object of these places that still stands, whether its owner still holds it or
    /// only what its owner lent it to does, taken out of their hands, or `None` once there is
    /// none: what the engine's last holder retires, one at a time under the session's lock and
    /// each retired with the lock let go of, before the engine's value goes (invariant I12 of
    /// docs/design/own-kernel.md). An owner that holds its session weakly finds the engine gone
    /// from then on and reaches nothing of the place. None for places that hold no owned object.
    fn take_orphan(&mut self, _: ()) -> Option<Orphan> {
        None
    }

    /// Write in `counts` what these places count of the session since it opened, a history's: read
    /// under the session's lock with what the engine counts
    /// ([`SessionApi::session_counts`](crate::SessionApi::session_counts)). None for places that keep
    /// no history, whose counts read as not kept.
    fn write_counts(&self, counts: &mut crate::SessionCounts) {
        let _ = counts;
    }
}

/// An object of an ABI's places whose owner still held it as its engine's last holder let go,
/// taken out of its owner's hands ([`AbiPlaces::take_orphan`]): retired once, by the body its
/// owner's release runs, with the engine whole.
#[must_use = "an orphan taken out of its places is retired, or it stays in them for ever"]
pub struct Orphan {
    at: core::ptr::NonNull<u8>,
    retire: unsafe fn(core::ptr::NonNull<u8>),
}

impl Orphan {
    /// The object at `at`, retired by `retire`.
    ///
    /// # Safety
    /// `retire` run on `at` once, with no lock of the session held and its engine whole, lets go
    /// of the object as its owner's release would; nothing else lets go of it after.
    pub const unsafe fn new(
        at: core::ptr::NonNull<u8>,
        retire: unsafe fn(core::ptr::NonNull<u8>),
    ) -> Self {
        Self { at, retire }
    }

    /// Retire the object, as its owner's release would. Run with no lock of the session held and
    /// its engine whole: by the engine's last holder, before the engine's value goes.
    pub fn retire(self) {
        // SAFETY: as `Self::new` states, run once, here.
        unsafe { (self.retire)(self.at) }
    }
}

/// An ABI that keeps no place of its own: no row, no field, no code.
impl AbiPlaces for () {
    const ROWS: &'static [PlaceRow] = &[];

    type Own = ();

    fn own(_laid: &Laid, _at: At) {}

    fn laid((): (), _: &Laid, _: PlacesAt, _: &KindRows, _: PlacesLate) -> Self {}
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the orphan of the test retires: it counts each retirement of the object it is handed.
    unsafe fn count_retired(at: core::ptr::NonNull<u8>) {
        // SAFETY: the test's object is a live `Cell<usize>` it hands as its orphan.
        let retired = unsafe { at.cast::<core::cell::Cell<usize>>().as_ref() };
        retired.set(retired.get() + 1);
    }

    /// An orphan is retired once, by the body it was made with, on the object it was made of; and
    /// places that keep no owned object have none to hand. Turned red by an orphan whose retire runs
    /// another body or none, or by places of no object that hand one.
    #[test]
    fn an_orphan_is_retired_once_by_its_owners_body() {
        let retired = core::cell::Cell::new(0_usize);
        // SAFETY: the object is the cell above, which stands for the test, and retired once below.
        let orphan =
            unsafe { Orphan::new(core::ptr::NonNull::from(&retired).cast(), count_retired) };
        orphan.retire();
        assert_eq!(retired.get(), 1);
        assert!(().take_orphan(()).is_none());
    }

    /// Places that keep no history write no count. Turned red by counts of none read as nothing lost.
    #[test]
    fn places_of_no_history_leave_the_counts_as_not_kept() {
        let mut counts = crate::SessionCounts::NONE_KEPT;
        ().write_counts(&mut counts);
        assert_eq!(counts, crate::SessionCounts::NONE_KEPT);
    }

    /// A row for the session holds one place, and a row of a kind as many as the session keeps rows
    /// of that kind, read at the kind's own place; a row of no bytes holds none, whatever counts
    /// it. Turned red by a kind's count read at a neighbour's place, a row of no bytes counted, or
    /// a session's row counted by a kind.
    #[test]
    fn a_rows_places_are_counted_by_what_it_is_per() {
        let place = Layout::new::<[u64; 2]>();
        let rows = KindRows::NONE
            .with(EntityKind::AdvancedPublisher, 3)
            .with(EntityKind::AdvancedSubscriber, 5);
        assert_eq!(PlaceRow::session(place).count(&rows), 1);
        assert_eq!(PlaceRow::session(place).count(&KindRows::NONE), 1);
        assert_eq!(
            PlaceRow::row_of(EntityKind::AdvancedPublisher, place).count(&rows),
            3
        );
        assert_eq!(
            PlaceRow::row_of(EntityKind::AdvancedSubscriber, place).count(&rows),
            5
        );
        assert_eq!(
            PlaceRow::row_of(EntityKind::LinkEventsListener, place).count(&rows),
            0,
            "a kind the session keeps no row of"
        );
        let none = Layout::new::<()>();
        assert_eq!(PlaceRow::session(none).count(&rows), 0);
        assert_eq!(
            PlaceRow::row_of(EntityKind::AdvancedSubscriber, none).count(&rows),
            0
        );
    }

    /// A row for the session's caches holds one place, of the bytes the session gives its caches
    /// after the row's head, and none for a session that gives none, or a row of no head; a place
    /// of any other row is its layout whatever the session gives. Turned red by a place laid for
    /// a session with no cache, or one without its head or its bytes.
    #[test]
    fn a_sessions_caches_lie_in_one_place_of_the_bytes_it_gives_them() {
        let head = Layout::new::<[u64; 3]>();
        let row = PlaceRow::session_cache(head);
        let given = KindRows::NONE.holding_cache(64);
        assert_eq!((row.count(&given), row.bytes(&given)), (1, 24 + 64));
        assert_eq!(row.count(&KindRows::NONE), 0);
        assert_eq!(
            PlaceRow::session_cache(Layout::new::<()>()).count(&given),
            0
        );
        assert_eq!(PlaceRow::session(head).bytes(&given), 24);
        let kinded = given.with(EntityKind::AdvancedPublisher, 2);
        assert_eq!(kinded.cache_bytes(), 64);
        assert_eq!(
            PlaceRow::row_of(EntityKind::AdvancedPublisher, head).bytes(&kinded),
            24
        );
        let most = KindRows::NONE.holding_cache(usize::MAX);
        assert_eq!(row.bytes(&most), usize::MAX);
    }

    /// Each kind's rows lie at the kind's own place, the first kind's and the last's alike, and
    /// the rows given whole are read back kind by kind. Turned red by a count written or read at a
    /// neighbour's place.
    #[test]
    fn each_kinds_rows_lie_at_its_own_place() {
        let mut whole = [0; ENTITY_KINDS];
        for (at, rows) in whole.iter_mut().enumerate() {
            *rows = at + 1;
        }
        let given = KindRows::new(whole);
        let mut built = KindRows::NONE;
        for (at, kind) in EntityKind::ALL.into_iter().enumerate() {
            assert_eq!(given.of_kind(kind), at + 1, "{kind:?}");
            built = built.with(kind, at + 1);
        }
        assert_eq!(built, given);
        assert_eq!(KindRows::default(), KindRows::NONE);
    }

    /// A row's table is made at the cursor its places' tables are laid from and steps it past the
    /// two spans a plan lays out for it, its record's and its links' and cells'; a row of no place takes none
    /// and leaves the cursor. Turned red by a table made anywhere but the cursor, a cursor stepped
    /// past a row of no place, or one stepped by another span than the plan's.
    #[test]
    fn a_rows_table_is_made_at_the_cursor_and_steps_it_past_its_spans() {
        use wz_session_core::bounded::Arena;

        #[repr(C, align(16))]
        struct Memory([u8; 512]);
        let mut memory = Memory([0; 512]);
        let rows = KindRows::NONE.with(EntityKind::Publisher, 2);
        let session = PlaceRow::session(Layout::new::<[u64; 3]>());
        let none = PlaceRow::row_of(EntityKind::Querier, Layout::new::<[u64; 2]>());
        let publishers = PlaceRow::row_of(EntityKind::Publisher, Layout::new::<[u64; 2]>());
        // The open's run holds the session's place, with no record, and the other starts past it.
        let kept = At::BODY.past(24);
        let end = CellsAt {
            record: At::START,
            cells: kept,
        }
        .past(16, 2);
        let head = end.record.offset();
        assert!(
            head + end.cells.offset() <= 512,
            "CONTROL: the tables fit the memory"
        );
        // SAFETY: the memory is aligned as an arena's spans start, 512 zero bytes long, used by
        // nothing else, and outlives the arena and its tables, dropped at the end of the test.
        let arena = unsafe { Arena::over_zeroed(NonNull::from(&mut memory).cast::<u8>(), 512) };
        // SAFETY: the cursors lay the place and the two tables apart, inside the arena's two
        // sections.
        let laid = unsafe { Laid::over(&arena, head) };
        let mut own_at = At::BODY;
        let own = session.place(&laid, &mut own_at, &rows);
        assert_eq!((own.len(), own_at), (24, kept));
        let no_place = PlaceRow::session(Layout::new::<()>());
        assert_eq!(no_place.place(&laid, &mut own_at, &rows).len(), 0);
        assert_eq!(own_at, kept, "a row of no place takes no span");
        let start = PlacesAt {
            record: At::START,
            kept,
        };
        let mut at = start;
        let empty: LentByteCells = none.lend(&laid, &mut at, &rows);
        assert_eq!(at, start, "a row of no place takes no span");
        let second: LentByteCells = publishers.lend(&laid, &mut at, &rows);
        assert_eq!(
            at,
            PlacesAt {
                record: end.record,
                kept: end.cells,
            }
        );
        assert_eq!(empty.capacity(), 0);
        assert_eq!((second.capacity(), second.size()), (2, 16));
    }

    /// The advanced publishers' table is lent from its last place down, in the span a plan lays out for
    /// any table of as many: the first place lent is the last of the table, the links right past it,
    /// and a place turned twice is itself. Turned red by links laid over a place, a table lent from its
    /// first, or a cursor stepped by another span.
    #[test]
    fn a_table_lent_down_has_its_links_past_its_first_place() {
        use wz_session_core::bounded::Arena;
        const COUNT: usize = 3;

        #[repr(C, align(16))]
        struct Memory([u8; 256]);
        let mut memory = Memory([0; 256]);
        let kind = EntityKind::AdvancedPublisher;
        let rows = KindRows::NONE.with(kind, COUNT);
        let row = PlaceRow::row_of(kind, Layout::new::<[u64; 3]>());
        assert!(row.per.lent_down());
        assert!(!PlacesPer::RowOf(EntityKind::AdvancedSubscriber).lent_down());
        let end = CellsAt::START.past(24, COUNT);
        let head = end.record.offset();
        assert!(
            head + end.cells.offset() <= 256,
            "CONTROL: the table fits the memory"
        );
        let base = NonNull::from(&mut memory).cast::<u8>();
        // SAFETY: the memory is aligned as an arena's spans start, 256 zero bytes long, used by
        // nothing else, and outlives the arena and its table.
        let arena = unsafe { Arena::over_zeroed(base, 256) };
        // SAFETY: the cursor lays the table inside the arena's two sections.
        let laid = unsafe { Laid::over(&arena, head) };
        let mut at = PlacesAt {
            record: At::START,
            kept: At::BODY,
        };
        let table: LentByteCells = row.lend(&laid, &mut at, &rows);
        assert_eq!((at.record, at.kept), (end.record, end.cells));
        let first = table.first().expect("a place");
        assert_eq!(first.addr().get(), base.addr().get() + head);
        let last = table.turned(first).expect("a place");
        assert_eq!(last.addr().get(), first.addr().get() + 2 * 24);
        assert_eq!(table.turned(last), Some(first));
        for _ in 0..2 {
            let mut claimed = [(); COUNT].map(|()| table.claim().expect("a free place"));
            assert!(!table.has_free(), "every place is lent");
            for place in &mut claimed {
                place.as_mut_slice().fill(0xA5);
            }
        }
        assert_eq!(table.in_use(), 0, "the links stand beside the places");
    }

    /// An ABI that keeps no place states no row and is made of nothing. Turned red by a row
    /// stated for it, which a session's plan would lay out for every ABI over the port's set.
    #[test]
    fn an_abi_of_no_places_states_no_row() {
        assert!(<() as AbiPlaces>::ROWS.is_empty());
    }
}
