// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The pump's rows of a session's faces ([`PumpRows`]): one row for each place of the session
//! core's face table, at the same index, holding what the pump keeps of the place's face apart
//! from the session's state (its read slot, its send place, the read half a walk of the rows
//! loads), which a read reaches with no lock of the session. A row lies where it was made for the
//! table's life, so a handle on it stays good while the session stands.
//!
//! The rows lie in a store of the build's ([`RowStore`]): inline, where the dial role's face is
//! the only one; in the blocks of the face table's span, each beside its place's part under the
//! session's lock and made there at its first use ([`crate::once_rows::BlockRows`]). A read walks
//! them up to the last row that holds a face or a group ([`PumpRows::walked`]), a bound the table
//! keeps beside its rows ([`RowBound`]), so the rows past the last face cost a walk nothing.

use core::ptr::{addr_of_mut, NonNull};
use core::sync::atomic::{AtomicUsize, Ordering};

use wz_session_core::bounded::{BoundedVec, Lent};
use wz_session_core::face_read::{FaceMarks, RowKind};
use wz_session_core::runtime_cell::WordCell;

/// How far a walk of a table's rows reaches ([`PumpRows::walked`]): the rows up to the last that
/// holds a face or a group. Moved under the session's lock, where every change of a row's face is
/// made, and loaded by a walk with no lock. Beside it, the count of the changes of what the rows
/// hold ([`PumpRows::moves`]), which a read that keeps its wait set across its passes compares
/// with the count it kept the set at, in the place of a walk of the rows.
pub trait RowBound {
    /// The bound of a table whose first row alone may hold a face: the dial role's, or none yet.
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
pub struct SeveralRows {
    held: AtomicUsize,
    moves: AtomicUsize,
}

impl RowBound for SeveralRows {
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

    /// How many rows the store holds, made or not.
    fn count_rows(&self) -> usize;

    /// The rows up to the last one made at least, in the order of the places, `None` for one not
    /// made yet.
    fn slots(&self) -> impl DoubleEndedIterator<Item = Option<&Self::Row>> + ExactSizeIterator;

    /// The first `rows` of [`Self::slots`].
    #[inline(always)]
    fn first_slots(&self, rows: usize) -> impl Iterator<Item = Option<&Self::Row>> {
        self.slots().take(rows)
    }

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

    fn count_rows(&self) -> usize {
        1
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
    type Bound = SeveralRows;

    #[inline(always)]
    fn row(&self, at: usize) -> Option<&R> {
        self.get(at)
    }

    fn count_rows(&self) -> usize {
        self.iter().len()
    }

    #[inline(always)]
    fn slots(&self) -> impl DoubleEndedIterator<Item = Option<&R>> + ExactSizeIterator {
        self.iter().map(Some)
    }

    fn made_mut(&mut self) -> impl Iterator<Item = &mut R> {
        self.iter_mut()
    }
}

/// The rows in the blocks of the face table's span, each made where it lies at its place's first
/// use.
impl<R: crate::once_rows::MarkedRow, const N: usize> RowStore
    for crate::once_rows::BlockRows<R, N>
{
    type Row = R;
    type Bound = SeveralRows;

    // Out of line: a row made at its place's first use is read through its bound and its made
    // mark, and every read of a face's row by its place (the supervisor's walks through the
    // session's record, the engine's sends and reads) reaches it here rather than carrying both.
    #[inline(never)]
    fn row(&self, at: usize) -> Option<&R> {
        self.get(at)
    }

    fn count_rows(&self) -> usize {
        self.len()
    }

    #[inline(always)]
    fn slots(&self) -> impl DoubleEndedIterator<Item = Option<&R>> + ExactSizeIterator {
        self.rows()
    }

    #[inline(always)]
    fn first_slots(&self, rows: usize) -> impl Iterator<Item = Option<&R>> {
        self.first_rows(rows)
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

/// The pump's rows of a session's faces, in the order of the face table's places; see the module
/// doc.
pub struct PumpRows<S: RowStore> {
    rows: S,
    /// The rows up to the last that holds a face or a group, the first alone as the table is made,
    /// whether a dial role's face holds it or none does: the rows past it hold none, and a read
    /// walks the rows several times, so its walks end there.
    held: S::Bound,
}

impl<R> PumpRows<[R; 1]> {
    /// The dial role's row, the one a table of its face alone holds.
    #[inline(always)]
    pub fn dial(&self) -> &R {
        let [row] = &self.rows;
        row
    }
}

impl<S: RowStore> PumpRows<S> {
    /// The table of `rows`, the first of them alone walked.
    pub fn new(rows: S) -> Self {
        Self {
            rows,
            held: S::Bound::first(),
        }
    }

    /// The table, its rows made in place by `write`, the first of them alone walked.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self` and aligned for it, and what it held is overwritten
    /// without being dropped. `write` leaves a whole store at the place it is handed and does not
    /// unwind. The table is not moved from `at` until it is dropped there.
    pub unsafe fn init_at(at: NonNull<Self>, write: impl FnOnce(NonNull<S>)) {
        let at = at.as_ptr();
        // SAFETY: `at` is valid for writes of a `Self` (the caller's contract), so each field
        // is too, and each is written once.
        unsafe {
            write(NonNull::new_unchecked(addr_of_mut!((*at).rows)));
            addr_of_mut!((*at).held).write(S::Bound::first());
        }
    }

    /// Where the store of the table at `at` lies, named before the table is written; nothing is
    /// read.
    ///
    /// # Safety
    /// `at` points at a place aligned for a table, inside one allocation.
    pub unsafe fn store_at(at: NonNull<Self>) -> NonNull<S> {
        // SAFETY: the caller's contract; a field's place is named, not read, and lies inside the
        // table's place, which is not null.
        unsafe { NonNull::new_unchecked(addr_of_mut!((*at.as_ptr()).rows)) }
    }

    /// The store the rows lie in.
    pub fn store(&self) -> &S {
        &self.rows
    }

    /// The row of the place `at`; `None` past the rows, or for a row not made yet.
    #[inline(always)]
    pub fn get(&self, at: usize) -> Option<&S::Row> {
        self.rows.row(at)
    }

    /// Every row made, in the order of the places.
    #[inline(always)]
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &S::Row> {
        self.rows.slots().flatten()
    }

    /// The rows up to the last one made at least, in the order of the places: `None` for one not
    /// made yet. A store that knows the last one made ends there (`once_rows::BlockRows`).
    #[inline(always)]
    pub fn slots(&self) -> impl DoubleEndedIterator<Item = Option<&S::Row>> + ExactSizeIterator {
        self.rows.slots()
    }

    /// How many rows the table holds, made or not: one for each place of the face table.
    pub fn len(&self) -> usize {
        self.rows.count_rows()
    }

    /// Whether the table holds no row; never, as a session holds a place for one face at least.
    pub fn is_empty(&self) -> bool {
        false
    }

    /// The rows a read walks, in the order of the places, up to the last that holds a face or a
    /// group ([`Self::hold_face`], [`Self::hold_group`]), held or not; a row not made yet is passed
    /// over.
    #[inline(always)]
    pub fn walked(&self) -> impl Iterator<Item = &S::Row> {
        self.rows.first_slots(self.held.load()).flatten()
    }

    /// Whether a read walks a row beside the first ([`Self::walked`]): the bound alone says no for a
    /// table whose walks end with its first row, as a session of one link's do.
    #[inline(always)]
    pub fn walks_several(&self) -> bool {
        let rows = self.held.load();
        rows > 1 && self.rows.first_slots(rows).flatten().nth(1).is_some()
    }

    /// The rows a read walks ([`Self::walked`]), each with its place: a row not made yet is
    /// passed over and keeps its place.
    #[inline(always)]
    pub fn walked_at(&self) -> impl Iterator<Item = (usize, &S::Row)> {
        self.rows
            .first_slots(self.held.load())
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
    /// the session's endpoints whether or not it holds a link, made so, and each marked so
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

    /// Mark whether the row of the place `at` holds a face, and move the bound of the rows a read
    /// walks with it. Under the session's lock, as every change of a row's face is made, so its
    /// writes come one at a time; a read sees a row held once it sees the bound that reaches it. Never asked of the dial role's row, made holding its face for the
    /// table's life.
    // Out of line: a face comes and goes once a link, at more than one place.
    #[inline(never)]
    pub fn hold_face(&self, at: usize, holds: bool) {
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
            // A group's row is the group's for the table's life; a row not made yet holds no face
            // and is no group's.
            self.rows
                .slots()
                .rposition(|row| row.is_some_and(|row| row.marks().walked_to()))
                .map_or(0, |last| last.saturating_add(1))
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
    use crate::once_rows::{BlockRows, MarkedRow, UnmadeBlockRows};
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

    // SAFETY: the made mark is a bit of the row's marks word, zero before its making and set by
    // `mark_made` alone; a test's rows are read and made on one thread.
    unsafe impl MarkedRow for Row {
        unsafe fn made_at(at: NonNull<Self>) -> bool {
            // SAFETY: the caller's contract: the bytes are a row's or zero, a word either way.
            unsafe { (*core::ptr::addr_of!((*at.as_ptr()).marks)).made() }
        }

        unsafe fn mark_made(at: NonNull<Self>) {
            // SAFETY: as `made_at`.
            unsafe { (*core::ptr::addr_of!((*at.as_ptr()).marks)).set_made() }
        }
    }

    /// `rows` rows in blocks of a row each, none made, over zero bytes the test leaks.
    fn unmade(rows: usize) -> BlockRows<Row, 8> {
        let stride = core::mem::size_of::<Row>().next_multiple_of(ARENA_ALIGN);
        let blocks: &'static mut [Block] = vec![
            Block {
                _bytes: [0; ARENA_ALIGN]
            };
            rows * stride / ARENA_ALIGN
        ]
        .leak();
        // SAFETY: each row lies at a multiple of `ARENA_ALIGN` inside the zero bytes, which are
        // leaked, so nothing else uses them and they outlive the table.
        unsafe { UnmadeBlockRows::over(NonNull::from(blocks).cast::<u8>(), stride, rows) }.rows()
    }

    fn places<'r>(rows: impl Iterator<Item = &'r Row>) -> vec::Vec<usize> {
        rows.map(|row| row.at).collect()
    }

    /// A walk of a lent table reaches the dial role's row alone until a row past it holds a face
    /// or a group, then every row up to the last such, held or not; a face that goes moves the
    /// bound back to the last row still held, a group's row keeping it. CONTROL: every row is in
    /// the table from the start. Turned red by a walk of every row (`walked` without the bound),
    /// or by a bound that a face's going leaves where it was (`hold_face`'s let-go arm).
    #[test]
    fn a_walk_reaches_the_rows_up_to_the_last_held() {
        let table = PumpRows::new(lent(6));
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
        assert_eq!(table.get(6).map(|row| row.at), None, "past the rows");
    }

    /// The first row of a table no dial role's face holds is not made with it, and a walk reaches
    /// none; made resting and holding none, as a row past the dial role's is, it holds the face
    /// that takes the first place, awake, and none once that face went. CONTROL: a row made and
    /// not held is read by no walk of the faces. Turned red by a hold that leaves the first row as
    /// it was (`hold_face` passing over place 0).
    #[test]
    fn a_first_row_of_no_dial_role_holds_the_face_that_takes_it() {
        let table = PumpRows::new(unmade(3));
        assert_eq!(places(table.walked()), [0; 0], "no row is made");
        // SAFETY: the write leaves a whole row.
        let made = unsafe {
            table.store().made(0, |place| {
                place.as_ptr().write(Row {
                    marks: FaceMarks::new(RowKind::Free, true),
                    at: 0,
                })
            })
        };
        assert!(made.is_some(), "the row is made");
        assert_eq!(places(table.faces()), [0; 0], "CONTROL: it holds no face");
        assert!(!table.any_awake());
        table.hold_face(0, true);
        assert_eq!(places(table.faces()), [0]);
        assert!(table.any_awake(), "the face that took it is awake");
        table.hold_face(0, false);
        assert_eq!(places(table.walked()), [0; 0], "a walk reaches no row");
        assert!(!table.any_awake());
    }

    /// A row let go of holds no face, so it is not awake whatever its face's last rest was, and
    /// the walk that asks reaches it all the same. CONTROL: with every face held at rest, nothing
    /// is awake. Turned red by `any_awake` over every row walked, not those a read reaches.
    #[test]
    fn a_row_let_go_of_is_not_awake() {
        let table = PumpRows::new(lent(6));
        table.set_rests(table.get(0).expect("the row is made"), true);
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

    /// A table of rows made at their first use walks only the rows made, each at its place: a row not made
    /// is passed over and keeps its place, and a face held in a row not made marks nothing.
    /// CONTROL: the table counts its rows made or not. Turned red by a walk that hands a row not
    /// made (`slots` without the flatten), or by places counted over the made rows alone
    /// (`walked_at` enumerating after the filter).
    #[test]
    fn a_walk_of_rows_made_at_first_use_passes_over_those_not_made() {
        let rows = unmade(5);
        for at in [0, 2, 4] {
            // SAFETY: the write leaves a whole row.
            let made = unsafe { rows.made(at, |place| place.as_ptr().write(Row::of(at))) };
            assert!(made.is_some(), "the row is made");
        }
        let table = PumpRows::new(rows);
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

    /// A read walks several rows where two up to the last one held are made, whatever the first holds.
    /// CONTROL: the walks beside each answer. Turned red by an answer read off the bound alone, or by
    /// one that is no whatever the bound (`PumpRows::walks_several`).
    #[test]
    fn a_read_walks_several_rows_where_two_it_reaches_are_made() {
        let table = PumpRows::new(lent(4));
        assert_eq!(places(table.walked()), [0]);
        assert!(!table.walks_several(), "the dial role's row alone");
        table.hold_face(1, true);
        assert_eq!(places(table.walked()), [0, 1]);
        assert!(table.walks_several());
        table.hold_face(1, false);
        assert!(!table.walks_several(), "the face went");
        let rows = unmade(3);
        // SAFETY: the write leaves a whole row.
        let made = unsafe { rows.made(2, |place| place.as_ptr().write(Row::of(2))) };
        assert!(made.is_some(), "the row is made");
        let table = PumpRows::new(rows);
        table.hold_face(2, true);
        assert_eq!(places(table.walked()), [2]);
        assert!(!table.walks_several(), "the rows before it are not made");
        assert!(!PumpRows::new([Row::of(0)]).walks_several());
    }

    /// Each change of what a row holds moves the table's count, a rest set to what it was moves
    /// nothing, and a table of the dial role's row alone counts nothing. CONTROL: a face placed is
    /// counted. Turned red by a hold that counts nothing (`hold_face`'s or `hold_group`'s
    /// `moved`), or by a rest counted whether it changed or not (`PumpRows::set_rests`).
    #[test]
    fn a_change_of_what_a_row_holds_moves_the_count() {
        let table = PumpRows::new(lent(4));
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
        let one = PumpRows::new([Row::of(0)]);
        one.set_rests(one.dial(), true);
        assert_eq!(one.moves(), 0, "a table of one row counts nothing");
    }

    /// A table of the dial role's row alone walks that row, whatever its bound is asked, and
    /// holds no other. CONTROL: its one row is the dial role's. Turned red by a one-row bound that
    /// keeps a count (`OneRow::store`), or a row past the first handed out.
    #[test]
    fn a_table_of_one_row_walks_it_alone() {
        let mut table = PumpRows::new([Row::of(0)]);
        assert_eq!(table.dial().at, 0, "CONTROL: the dial role's row");
        table.hold_group(0);
        assert_eq!(places(table.walked()), [0]);
        assert!(table.get(1).is_none());
        assert_eq!(table.made_mut().count(), 1);
    }
}
