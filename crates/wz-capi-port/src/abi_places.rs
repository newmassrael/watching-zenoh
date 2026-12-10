// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The places an ABI keeps in a session's region (L4): the rows its places ask the session's plan
//! for, each a layout for the session or for each row the session keeps of a kind of its
//! entities, and the tables the open lends it from them. The engine adds the rows to the plan,
//! lends them at the open and keeps the value the ABI makes of them for the session's life, under
//! the session's lock; it reads nothing in it.

use core::alloc::Layout;
use wz_session_core::bounded::TableLender;
use wz_session_core::byte_cells::{CellFlag, LentByteCells};
use wz_session_core::session_tables::{EntityKind, ENTITY_KINDS};

/// The most rows an ABI's places state ([`AbiPlaces::ROWS`]): a session's plan has room for this
/// many beside its own rows, as it has for every row of the build.
pub const MOST_PLACE_ROWS: usize = 4;

/// What counts the places of a row of an ABI's places ([`PlaceRow`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlacesPer {
    /// One place for the session.
    Session,
    /// One place for each row the session keeps of the kind, as many as the session's limit of
    /// the kind admits.
    RowOf(EntityKind),
}

/// One row of an ABI's places: the layout of each place, and what counts them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlaceRow {
    /// The layout of each place, at most as aligned as a span of the session's arena starts on.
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

    /// How many places of the row a session that keeps `rows` holds: none for a row of no bytes,
    /// for which the plan lays out no table.
    pub const fn count(&self, rows: &KindRows) -> usize {
        if self.layout.size() == 0 {
            return 0;
        }
        match self.per {
            PlacesPer::Session => 1,
            PlacesPer::RowOf(kind) => rows.of_kind(kind),
        }
    }

    /// The row's table, lent from `lend` as the session's plan laid it out: [`Self::count`] cells
    /// of the layout's size, each flagged as `F` flags it, and the table of none for a row of no
    /// place, which takes no byte of the arena.
    pub fn lend<F: CellFlag>(
        &self,
        lend: &mut TableLender<'_>,
        rows: &KindRows,
    ) -> LentByteCells<F> {
        lend.byte_cells_of::<F>(self.layout.size(), self.count(rows))
    }
}

/// The rows a session keeps of each kind of its entities, as its open resolved them under its
/// limits, each at its kind's place in [`EntityKind::ALL`]: what counts a row of an ABI's places
/// for a kind ([`PlacesPer::RowOf`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KindRows([usize; ENTITY_KINDS]);

impl KindRows {
    /// No row of any kind.
    pub const NONE: Self = Self([0; ENTITY_KINDS]);

    /// `rows`, each the rows of the kind at its place in [`EntityKind::ALL`].
    pub const fn new(rows: [usize; ENTITY_KINDS]) -> Self {
        Self(rows)
    }

    /// These rows, `count` of them of `kind`.
    pub const fn with(mut self, kind: EntityKind, count: usize) -> Self {
        if let Some((_, [rows, ..])) = self.0.split_at_mut_checked(kind as usize) {
            *rows = count;
        }
        self
    }

    /// The rows the session keeps of `kind`.
    pub const fn of_kind(&self, kind: EntityKind) -> usize {
        // Every kind has its place among the rows, so the read always finds one.
        match self.0.split_at_checked(kind as usize) {
            Some((_, [rows, ..])) => *rows,
            _ => 0,
        }
    }
}

/// The places an ABI keeps in a session's region: the rows it asks the session's plan for, and its
/// tables lent from them. The engine adds the rows to the plan, lends the tables at the open,
/// keeps the value for the session's life, reached under the session's lock alone, and drops it
/// after every other part of the session's state; it reads nothing in it.
pub trait AbiPlaces: Sized + Send + Sync + 'static {
    /// The ABI's rows, at most [`MOST_PLACE_ROWS`]: a constant of its type, so a plan laid out
    /// where the build fixes it as a constant holds them (a trait's methods are not `const`, its
    /// constants are).
    const ROWS: &'static [PlaceRow];

    /// The tables lent from the session's region by `lend`: each row's in the order of
    /// [`Self::ROWS`], once, as [`PlaceRow::lend`] lends it, counted by the session's `rows`.
    fn lent_from(lend: &mut TableLender<'_>, rows: &KindRows) -> Self;

    /// The same tables where the session's tables take their memory on use: counted by the
    /// session's `rows`, nothing taken until a place is.
    fn counted(rows: &KindRows) -> Self;
}

/// A reach of an ABI's places refused because the calling thread holds its session's lock already,
/// whose take would wait on itself: the ABI answers it with a code of its own, in every build.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeldHere;

/// The places of an ABI that keeps none of its own: no row, no field, no code.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NoPlaces;

impl AbiPlaces for NoPlaces {
    const ROWS: &'static [PlaceRow] = &[];

    fn lent_from(_lend: &mut TableLender<'_>, _rows: &KindRows) -> Self {
        Self
    }

    fn counted(_rows: &KindRows) -> Self {
        Self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    /// An ABI that keeps no place states no row and is made of nothing. Turned red by a row
    /// stated for it, which a session's plan would lay out for every ABI over the port's set.
    #[test]
    fn an_abi_of_no_places_states_no_row() {
        assert!(NoPlaces::ROWS.is_empty());
        assert_eq!(core::mem::size_of::<NoPlaces>(), 0);
        assert_eq!(NoPlaces::counted(&KindRows::NONE), NoPlaces);
    }
}
