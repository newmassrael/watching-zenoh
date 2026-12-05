// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The pump's rows of a session's faces ([`PumpRows`]): one row for each place of the session
//! core's face table, at the same index, holding what the pump keeps of the place's face apart
//! from the session's state (its read slot, its send place, the read half a walk of the rows
//! loads), which a read reaches with no lock of the session. A row lies where it was made for the
//! table's life, so a handle on it stays good while the session stands.
//!
//! The rows lie in a store of the build's ([`RowStore`]): inline, where the dial role's face is
//! the only one; lent from the session's arena at the open; or counted at the open and each made
//! at its first use ([`OnceRows`]). A read walks them up to the last row that holds a face or a
//! group ([`PumpRows::walked`]), a bound the table keeps beside its rows ([`RowBound`]), so the
//! rows past the last face cost a walk nothing.

use core::ptr::{addr_of_mut, NonNull};
use core::sync::atomic::{AtomicUsize, Ordering};

use wz_session_core::bounded::{BoundedVec, Lent};
use wz_session_core::face_read::{FaceMarks, RowKind};
use wz_session_core::runtime_cell::WordCell;

use crate::once_rows::OnceRows;

/// How far a walk of a table's rows reaches ([`PumpRows::walked`]): the rows up to the last that
/// holds a face or a group. Moved under the session's lock, where every change of a row's face is
/// made, and loaded by a walk with no lock. Beside it, the count of the changes of what the rows
/// hold ([`PumpRows::moves`]), which a read that keeps its wait set across its passes compares
/// with the count it kept the set at, in the place of a walk of the rows.
pub trait RowBound {
    /// The bound of a table whose first row alone, the dial role's, is held.
    fn first() -> Self;
    /// The rows a walk reaches.
    fn load(&self) -> usize;
    /// Reach `rows` rows from here on.
    fn store(&self, rows: usize);
    /// Count a change of what a row holds: a face or a group placed or let go of, or a face that
    /// came to rest or woke.
    fn moved(&self);
    /// The changes counted so far.
    fn moves(&self) -> usize;
}

/// The bound of a table of several rows, and the count of the changes of what they hold.
pub struct HeldRows {
    held: AtomicUsize,
    moves: AtomicUsize,
}

impl RowBound for HeldRows {
    fn first() -> Self {
        Self {
            held: AtomicUsize::new(1),
            moves: AtomicUsize::new(0),
        }
    }

    #[inline(always)]
    fn load(&self) -> usize {
        self.held.load(Ordering::Acquire)
    }

    #[inline(always)]
    fn store(&self, rows: usize) {
        self.held.store(rows, Ordering::Release);
    }

    // A read-modify-write: a face's rest is changed by its read slot's holder, and two slots'
    // holders may change two faces' at once, neither of whose counts may be lost.
    #[inline(always)]
    fn moved(&self) {
        self.moves.fetch_add(1, Ordering::AcqRel);
    }

    #[inline(always)]
    fn moves(&self) -> usize {
        self.moves.load(Ordering::Acquire)
    }
}

/// The bound of a table of the dial role's row alone, which every walk reaches whole: it holds
/// nothing and moves with nothing.
#[derive(Clone, Copy, Debug)]
pub struct OneRow;

impl RowBound for OneRow {
    fn first() -> Self {
        OneRow
    }

    #[inline(always)]
    fn load(&self) -> usize {
        1
    }

    #[inline(always)]
    fn store(&self, _rows: usize) {}

    #[inline(always)]
    fn moved(&self) {}

    #[inline(always)]
    fn moves(&self) -> usize {
        0
    }
}

/// Where a table of the pump's rows keeps them ([`PumpRows`]).
pub trait RowStore {
    /// One row.
    type Row;
    /// How far a walk of the rows reaches.
    type Bound: RowBound;

    /// The row of the place `at`; `None` past the rows, or for a row not made yet.
    fn row(&self, at: usize) -> Option<&Self::Row>;

    /// The row of the place `at` whose record holds a link placed from it: a link is placed
    /// only from its place's row, so where the store can name that row without reading the
    /// place, it does.
    #[inline(always)]
    fn placed_row(&self, at: usize) -> Option<&Self::Row> {
        self.row(at)
    }

    /// The first row, the dial role's.
    ///
    /// # Safety
    /// The store holds its first row made ([`PumpRows::new`]'s contract).
    unsafe fn first(&self) -> &Self::Row;

    /// Every row, in the order of the places, `None` for one not made yet.
    fn slots(&self) -> impl DoubleEndedIterator<Item = Option<&Self::Row>> + ExactSizeIterator;

    /// Every row made, with the store held alone.
    fn made_mut(&mut self) -> impl Iterator<Item = &mut Self::Row>;
}

/// The dial role's row alone, inline where the table lies.
impl<R> RowStore for [R; 1] {
    type Row = R;
    type Bound = OneRow;

    #[inline(always)]
    fn row(&self, at: usize) -> Option<&R> {
        self.get(at)
    }

    // The one row is the only one a link is placed from: a walk's read of a placed link tests
    // no place, which would be a branch at every step of every walk.
    #[inline(always)]
    fn placed_row(&self, at: usize) -> Option<&R> {
        debug_assert_eq!(at, 0, "a link is placed only from the one row");
        let [first] = self;
        Some(first)
    }

    #[inline(always)]
    unsafe fn first(&self) -> &R {
        let [first] = self;
        first
    }

    #[inline(always)]
    fn slots(&self) -> impl DoubleEndedIterator<Item = Option<&R>> + ExactSizeIterator {
        self.iter().map(Some)
    }

    fn made_mut(&mut self) -> impl Iterator<Item = &mut R> {
        self.iter_mut()
    }
}

/// The rows lent from the session's arena at the open, each made there.
impl<R, const N: usize> RowStore for BoundedVec<R, N, Lent> {
    type Row = R;
    type Bound = HeldRows;

    #[inline(always)]
    fn row(&self, at: usize) -> Option<&R> {
        self.get(at)
    }

    #[inline(always)]
    unsafe fn first(&self) -> &R {
        // SAFETY: the store holds its first row (the caller's contract).
        unsafe { self.get_unchecked(0) }
    }

    #[inline(always)]
    fn slots(&self) -> impl DoubleEndedIterator<Item = Option<&R>> + ExactSizeIterator {
        self.iter().map(Some)
    }

    fn made_mut(&mut self) -> impl Iterator<Item = &mut R> {
        self.iter_mut()
    }
}

/// The rows counted at the open, each made at its place's first use.
impl<R, const N: usize> RowStore for OnceRows<R, N> {
    type Row = R;
    type Bound = HeldRows;

    // Out of line: a row made at its place's first use is read through its bound and its made
    // mark, and every read of a face's row by its place (the supervisor's walks through the
    // session's record, the engine's sends and reads) reaches it here rather than carrying both.
    #[inline(never)]
    fn row(&self, at: usize) -> Option<&R> {
        self.get(at)
    }

    #[inline(always)]
    unsafe fn first(&self) -> &R {
        // SAFETY: the store holds its first row made (the caller's contract), and a made row
        // keeps its value until the store's drop.
        unsafe { self.get(0).unwrap_unchecked() }
    }

    #[inline(always)]
    fn slots(&self) -> impl DoubleEndedIterator<Item = Option<&R>> + ExactSizeIterator {
        self.rows()
    }

    fn made_mut(&mut self) -> impl Iterator<Item = &mut R> {
        self.iter_mut()
    }
}

/// The rows lent from the session's arena at the open, each made where it lies at its place's
/// first use.
impl<R, const N: usize> RowStore for crate::once_rows::LentOnceRows<R, N> {
    type Row = R;
    type Bound = HeldRows;

    // Out of line: a row made at its place's first use is read through its bound and its made
    // mark, and every read of a face's row by its place (the supervisor's walks through the
    // session's record, the engine's sends and reads) reaches it here rather than carrying both.
    #[inline(never)]
    fn row(&self, at: usize) -> Option<&R> {
        self.get(at)
    }

    #[inline(always)]
    unsafe fn first(&self) -> &R {
        // SAFETY: the store holds its first row made (the caller's contract), and a made row
        // keeps its value until the store's drop.
        unsafe { self.get(0).unwrap_unchecked() }
    }

    #[inline(always)]
    fn slots(&self) -> impl DoubleEndedIterator<Item = Option<&R>> + ExactSizeIterator {
        self.rows()
    }

    fn made_mut(&mut self) -> impl Iterator<Item = &mut R> {
        self.iter_mut()
    }
}

/// What a walk of the rows reads off a row: the marks of its read half
/// (`wz_session_core::face_read`), whether it holds a face or a group and whether that rests.
pub trait RowMarks {
    /// The word the marks are kept in.
    type Word: WordCell;
    /// The row's marks.
    fn marks(&self) -> &FaceMarks<Self::Word>;
}

/// The pump's rows of a session's faces, in the order of the face table's places, the dial
/// role's first, held made for the table's life; see the module doc.
pub struct PumpRows<S: RowStore> {
    rows: S,
    /// The rows up to the last that holds a face or a group, the dial role's first: the rows
    /// past it hold none, and a read walks the rows several times, so its walks end there.
    held: S::Bound,
}

impl<S: RowStore> PumpRows<S> {
    /// The table of `rows`, the first of them alone walked.
    ///
    /// # Safety
    /// The first row of `rows` is made, and stays made while the table stands.
    pub unsafe fn new(rows: S) -> Self {
        Self {
            rows,
            held: S::Bound::first(),
        }
    }

    /// The table, its rows made in place by `write`, the first of them alone walked.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self` and aligned for it, and what it held is overwritten
    /// without being dropped. `write` leaves a whole store at the place it is handed, whose first
    /// row is made, and does not unwind. The table is not moved from `at` until it is dropped
    /// there, and its first row stays made until then.
    pub unsafe fn init_at(at: NonNull<Self>, write: impl FnOnce(NonNull<S>)) {
        let at = at.as_ptr();
        // SAFETY: `at` is valid for writes of a `Self` (the caller's contract), so each field
        // is too, and each is written once.
        unsafe {
            write(NonNull::new_unchecked(addr_of_mut!((*at).rows)));
            addr_of_mut!((*at).held).write(S::Bound::first());
        }
    }

    /// The store the rows lie in.
    pub fn store(&self) -> &S {
        &self.rows
    }

    /// The dial role's row, the table's first, read with no bound looked at: the row is the
    /// table's for its life.
    #[inline(always)]
    pub fn dial(&self) -> &S::Row {
        // SAFETY: the table's first row is made for its life (`Self::new`, `Self::init_at`).
        unsafe { self.rows.first() }
    }

    /// The row of the place `at`; `None` past the rows, or for a row not made yet.
    #[inline(always)]
    pub fn get(&self, at: usize) -> Option<&S::Row> {
        self.rows.row(at)
    }

    /// The row of the place `at` whose record holds a link placed from it
    /// ([`RowStore::placed_row`]).
    #[inline(always)]
    pub fn placed(&self, at: usize) -> Option<&S::Row> {
        self.rows.placed_row(at)
    }

    /// Every row made, in the order of the places.
    #[inline(always)]
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &S::Row> {
        self.rows.slots().flatten()
    }

    /// Every row, made or not, in the order of the places: `None` for one not made yet.
    #[inline(always)]
    pub fn slots(&self) -> impl DoubleEndedIterator<Item = Option<&S::Row>> + ExactSizeIterator {
        self.rows.slots()
    }

    /// How many rows the table holds, made or not: one for each place of the face table.
    pub fn len(&self) -> usize {
        self.rows.slots().len()
    }

    /// Whether the table holds no row; never, as its first is the dial role's.
    pub fn is_empty(&self) -> bool {
        false
    }

    /// The rows a read walks, in the order of the places: the dial role's, then each row past
    /// it up to the last that holds a face or a group ([`Self::hold_face`],
    /// [`Self::hold_group`]), held or not; a row not made yet is passed over.
    #[inline(always)]
    pub fn walked(&self) -> impl Iterator<Item = &S::Row> {
        self.rows.slots().take(self.held.load()).flatten()
    }

    /// The rows a read walks ([`Self::walked`]), each with its place: a row not made yet is
    /// passed over and keeps its place.
    #[inline(always)]
    pub fn walked_at(&self) -> impl Iterator<Item = (usize, &S::Row)> {
        self.rows
            .slots()
            .take(self.held.load())
            .enumerate()
            .filter_map(|(at, row)| row.map(|row| (at, row)))
    }

    /// Every row made, with the table held alone.
    pub fn made_mut(&mut self) -> impl Iterator<Item = &mut S::Row> {
        self.rows.made_mut()
    }

    /// The changes of what the rows hold so far ([`RowBound::moved`]): a read that kept its wait
    /// set at one count steps by the set while the count stays there.
    #[inline(always)]
    pub fn moves(&self) -> usize {
        self.held.moves()
    }
}

impl<S: RowStore> PumpRows<S>
where
    S::Row: RowMarks,
{
    /// The rows that hold a face, in the order of the places: the dial role's, whose life dials
    /// the session's endpoints whether or not it holds a link, then each past it marked so
    /// ([`Self::hold_face`]). A group's row is not: a read steps it as the group's.
    #[inline(always)]
    pub fn faces(&self) -> impl Iterator<Item = &S::Row> {
        self.walked()
            .filter(|row| row.marks().kind() == RowKind::Face)
    }

    /// The rows a whole read reaches, in the order of the places: those that hold a face and
    /// the groups' ([`Self::hold_group`]).
    #[inline(always)]
    pub fn read_rows(&self) -> impl Iterator<Item = &S::Row> {
        self.walked().filter(|row| row.marks().walked_to())
    }

    /// The groups' rows, each with its place, in the order of the places.
    pub fn group_rows(&self) -> impl Iterator<Item = (usize, &S::Row)> {
        self.walked_at()
            .filter(|(_, row)| row.marks().kind() == RowKind::Group)
    }

    /// Whether any row a whole read reaches holds a face that does not rest: a row let go of
    /// holds none, whatever its face's last rest was, and a group's row rests for its life. Out of
    /// line: the one walk of every caller that asks.
    #[inline(never)]
    pub fn any_awake(&self) -> bool {
        self.read_rows().any(|row| !row.marks().rests())
    }

    /// Mark whether the row of the place `at`, past the dial role's, holds a face, and move the
    /// bound of the rows a read walks with it. Under the session's lock, as every change of a
    /// row's face is made, so its writes come one at a time; a read sees a row held once it sees
    /// the bound that reaches it. The dial role's row holds its face for the table's life.
    pub fn hold_face(&self, at: usize, holds: bool) {
        if at == 0 {
            return;
        }
        let Some(row) = self.rows.row(at) else {
            return;
        };
        let marks = row.marks();
        // Ended before the mark is shown: a read that sees the row held sees it awake.
        if holds {
            marks.set_rests(false);
        }
        marks.set_kind(if holds { RowKind::Face } else { RowKind::Free });
        self.held.moved();
        let rows = if holds {
            self.held.load().max(at.saturating_add(1))
        } else {
            // The dial role's row is held, so the walk keeps it whatever goes, and a group's row
            // is the group's for the table's life; a row not made yet holds no face and is no
            // group's.
            self.rows
                .slots()
                .rposition(|row| row.is_some_and(|row| row.marks().walked_to()))
                .map_or(1, |last| last.saturating_add(1))
        };
        self.held.store(rows);
    }

    /// Mark the row of the place `at` the group's whose place it is, for the table's life, and
    /// move the bound of the rows a walk reaches to it. Under the session's lock, before any read
    /// walks the rows, or once the group's join made the row.
    pub fn hold_group(&self, at: usize) {
        let Some(row) = self.rows.row(at) else {
            return;
        };
        row.marks().set_kind(RowKind::Group);
        self.held.moved();
        self.held.store(self.held.load().max(at.saturating_add(1)));
    }

    /// Mark whether `row`'s face rests, counting the change where it is one: a face that comes to
    /// rest or wakes leaves a wait set kept before it naming the wrong links. Made by the holder of
    /// the row's read slot.
    // Out of line: one body for the look, the open and a link's place.
    #[inline(never)]
    pub fn set_rests(&self, row: &S::Row, rests: bool) {
        let marks = row.marks();
        if marks.rests() != rests {
            marks.set_rests(rests);
            self.held.moved();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    use core::cell::Cell;
    use wz_session_core::bounded::{Arena, ARENA_ALIGN};

    /// A row as the walk reads it: its marks and the place it was made for.
    struct Row {
        marks: FaceMarks<Cell<u64>>,
        at: usize,
    }

    impl Row {
        /// The row of the place `at`: the dial role's holds its face, every other none, resting.
        fn of(at: usize) -> Self {
            Self {
                marks: FaceMarks::new(
                    if at == 0 {
                        RowKind::Face
                    } else {
                        RowKind::Free
                    },
                    at != 0,
                ),
                at,
            }
        }
    }

    impl RowMarks for Row {
        type Word = Cell<u64>;

        fn marks(&self) -> &FaceMarks<Cell<u64>> {
            &self.marks
        }
    }

    #[derive(Clone, Copy)]
    #[repr(C, align(16))]
    struct Block {
        _bytes: [u8; ARENA_ALIGN],
    }

    /// `rows` rows lent from an arena over memory the test leaks, so it outlives the table.
    fn lent(rows: usize) -> BoundedVec<Row, 8, Lent> {
        let bytes = rows * core::mem::size_of::<Row>() + ARENA_ALIGN;
        let region: &'static mut [Block] = vec![
            Block {
                _bytes: [0; ARENA_ALIGN]
            };
            bytes.div_ceil(ARENA_ALIGN)
        ]
        .leak();
        // SAFETY: the region is aligned to `ARENA_ALIGN`, holds `bytes` bytes and is leaked, so
        // nothing else uses it and it outlives the table.
        let mut arena = unsafe { Arena::over(NonNull::from(region).cast::<u8>(), bytes) };
        let mut table = arena
            .lend::<Row, 8>(rows)
            .expect("the arena holds the rows");
        for at in 0..rows {
            assert!(table.push(Row::of(at)).is_ok(), "a row lent has room");
        }
        table
    }

    fn places<'r>(rows: impl Iterator<Item = &'r Row>) -> vec::Vec<usize> {
        rows.map(|row| row.at).collect()
    }

    /// A walk of a lent table reaches the dial role's row alone until a row past it holds a face
    /// or a group, then every row up to the last such, held or not; a face that goes moves the
    /// bound back to the last row still held, a group's row keeping it. The dial role's row is
    /// never let go of. CONTROL: every row is in the table from the start. Turned red by a walk
    /// of every row (`walked` without the bound), by a bound that a face's going leaves where it
    /// was (`hold_face`'s let-go arm), or by a dial role's row a let-go marks free.
    #[test]
    fn a_walk_reaches_the_rows_up_to_the_last_held() {
        // SAFETY: the first row is made, and stays.
        let table = unsafe { PumpRows::new(lent(6)) };
        assert_eq!(table.len(), 6, "CONTROL: the table holds its rows");
        assert_eq!(places(table.iter()), [0, 1, 2, 3, 4, 5]);
        assert_eq!(places(table.walked()), [0], "the dial role's row alone");
        table.hold_face(3, true);
        assert_eq!(places(table.walked()), [0, 1, 2, 3]);
        assert_eq!(places(table.faces()), [0, 3], "the rows that hold a face");
        assert!(table.any_awake(), "a face held is awake");
        table.hold_group(1);
        assert_eq!(places(table.read_rows()), [0, 1, 3]);
        assert_eq!(
            table
                .group_rows()
                .map(|(at, _)| at)
                .collect::<vec::Vec<_>>(),
            [1]
        );
        table.hold_face(3, false);
        assert_eq!(
            places(table.walked()),
            [0, 1],
            "the bound falls back to the group's row"
        );
        table.hold_face(0, false);
        assert_eq!(
            table.dial().marks().kind(),
            RowKind::Face,
            "the dial role's row holds its face"
        );
        assert_eq!(table.get(6).map(|row| row.at), None, "past the rows");
    }

    /// A row let go of holds no face, so it is not awake whatever its face's last rest was, and
    /// the walk that asks reaches it all the same. CONTROL: with every face held at rest, nothing
    /// is awake. Turned red by `any_awake` over every row walked, not those a read reaches.
    #[test]
    fn a_row_let_go_of_is_not_awake() {
        // SAFETY: the first row is made, and stays.
        let table = unsafe { PumpRows::new(lent(6)) };
        table.set_rests(table.dial(), true);
        assert!(!table.any_awake(), "CONTROL: the dial role's face rests");
        table.hold_face(4, true);
        table.hold_face(2, true);
        table.hold_face(2, false);
        assert_eq!(
            places(table.walked()),
            [0, 1, 2, 3, 4],
            "the walk reaches row 2"
        );
        assert!(table.any_awake(), "the face of row 4 is awake");
        table.set_rests(table.get(4).expect("the row is made"), true);
        assert!(
            !table.any_awake(),
            "row 2 holds no face, though its face was awake as it went"
        );
    }

    /// A table of rows made on use walks only the rows made, each at its place: a row not made
    /// is passed over and keeps its place, and a face held in a row not made marks nothing.
    /// CONTROL: the table counts its rows made or not. Turned red by a walk that hands a row not
    /// made (`slots` without the flatten), or by places counted over the made rows alone
    /// (`walked_at` enumerating after the filter).
    #[test]
    fn a_walk_of_rows_made_on_use_passes_over_those_not_made() {
        let rows = OnceRows::<Row, 8>::counted(5).expect("the test allocator answers");
        for at in [0, 2, 4] {
            // SAFETY: the write leaves a whole row.
            let made = unsafe { rows.made(at, |place| place.as_ptr().write(Row::of(at))) };
            assert!(made.is_some(), "the row is made");
        }
        // SAFETY: the first row is made, and stays.
        let table = unsafe { PumpRows::new(rows) };
        assert_eq!(table.len(), 5, "CONTROL: every row is counted");
        table.hold_face(1, true);
        assert_eq!(table.slots().filter(Option::is_none).count(), 2);
        table.hold_face(4, true);
        assert_eq!(
            table
                .walked_at()
                .map(|(at, row)| (at, row.at))
                .collect::<vec::Vec<_>>(),
            [(0, 0), (2, 2), (4, 4)]
        );
        assert_eq!(places(table.faces()), [0, 4]);
    }

    /// Each change of what a row holds moves the table's count, a rest set to what it was moves
    /// nothing, and a table of the dial role's row alone counts nothing. CONTROL: a face placed is
    /// counted. Turned red by a hold that counts nothing (`hold_face`'s or `hold_group`'s
    /// `moved`), or by a rest counted whether it changed or not (`PumpRows::set_rests`).
    #[test]
    fn a_change_of_what_a_row_holds_moves_the_count() {
        // SAFETY: the first row is made, and stays.
        let table = unsafe { PumpRows::new(lent(4)) };
        let start = table.moves();
        table.hold_face(2, true);
        assert_eq!(table.moves(), start + 1, "CONTROL: a face placed");
        let row = table.get(2).expect("the row is made");
        table.set_rests(row, false);
        assert_eq!(table.moves(), start + 1, "a face awake is not woken again");
        table.set_rests(row, true);
        assert!(row.marks().rests(), "the face rests");
        assert_eq!(table.moves(), start + 2, "a face that came to rest");
        table.hold_group(1);
        assert_eq!(table.moves(), start + 3, "a group's row");
        table.hold_face(2, false);
        assert_eq!(table.moves(), start + 4, "a face let go of");
        // SAFETY: the one row is made.
        let one = unsafe { PumpRows::new([Row::of(0)]) };
        one.set_rests(one.dial(), true);
        assert_eq!(one.moves(), 0, "a table of one row counts nothing");
    }

    /// A table of the dial role's row alone walks that row, whatever its bound is asked, and
    /// holds no other. CONTROL: its one row is the dial role's. Turned red by a one-row bound that
    /// keeps a count (`OneRow::store`), or a row past the first handed out.
    #[test]
    fn a_table_of_one_row_walks_it_alone() {
        // SAFETY: the one row is made.
        let mut table = unsafe { PumpRows::new([Row::of(0)]) };
        assert_eq!(table.dial().at, 0, "CONTROL: the dial role's row");
        table.hold_group(0);
        assert_eq!(places(table.walked()), [0]);
        assert!(table.get(1).is_none());
        assert_eq!(table.made_mut().count(), 1);
    }

    /// The row of a place whose record holds a placed link: a table of one row names its row, a
    /// lent table reads the place as `get` does. CONTROL: `get` reads the same rows. Turned red
    /// by a lent table answering every place with its first row (the one-row `placed_row` as
    /// the default), or by the one row not named.
    #[test]
    fn a_placed_link_reads_the_row_of_its_place() {
        // SAFETY: the one row is made.
        let one = unsafe { PumpRows::new([Row::of(0)]) };
        assert_eq!(
            one.get(0).map(|row| row.at),
            Some(0),
            "CONTROL: the one row"
        );
        assert_eq!(one.placed(0).map(|row| row.at), Some(0));
        // SAFETY: the first row is made, and stays.
        let table = unsafe { PumpRows::new(lent(6)) };
        assert_eq!(table.get(3).map(|row| row.at), Some(3), "CONTROL: row 3");
        assert_eq!(table.placed(3).map(|row| row.at), Some(3));
        assert_eq!(table.placed(0).map(|row| row.at), Some(0));
        assert!(table.placed(6).is_none(), "past the rows");
    }
}
