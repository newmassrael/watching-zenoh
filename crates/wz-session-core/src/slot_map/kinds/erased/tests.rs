// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The erasing reads of a kind's column, on every policy a column is kept by, each read held
//! against the typed read of the same place. Written to run under Miri: no memory is leaked and
//! every column is let go before the memory it was lent.

use super::super::KindColumn;
use super::*;
use crate::bounded::{Arena, Lent, Static, Storage, TableLender, ARENA_ALIGN};
use core::cell::Cell;
use std::rc::Rc;

/// What the rows of every kind keep in these tests.
#[derive(Debug, PartialEq, Eq)]
struct Head {
    id: u32,
    tag: u8,
}

/// A row with a niche (the counter's pointer), so a free place costs it no byte, which counts its
/// drops.
struct Row {
    head: Head,
    drops: Rc<Cell<u32>>,
}

impl Headed for Row {
    type Head = Head;

    fn head(&self) -> &Head {
        &self.head
    }
}

impl Drop for Row {
    fn drop(&mut self) {
        self.drops.set(self.drops.get() + 1);
    }
}

/// A row with no niche: its place keeps its state beside it.
#[derive(Debug, PartialEq, Eq)]
struct Plain {
    head: u16,
    rest: u8,
}

impl Headed for Plain {
    type Head = u16;

    fn head(&self) -> &u16 {
        &self.head
    }
}

/// The column of these tests: one kind, four places.
type Rows<P> = KindColumn<Row, 0b1, 4, P>;

fn row(id: u32, drops: &Rc<Cell<u32>>) -> Row {
    Row {
        head: Head { id, tag: id as u8 },
        drops: Rc::clone(drops),
    }
}

/// Write `row` at the column's first free place, as a declaration does: the place it took.
fn put<T, const S: u16, const N: usize, P: Storage>(
    column: &mut KindColumn<T, S, N, P>,
    row: T,
) -> Option<u16> {
    let (at, place) = column.vacant()?;
    *place = Some(row);
    Some(at)
}

/// What every column keeps under the erasing reads, on any policy: each held row's head read where
/// the typed read finds it, inside its row; a free place read as none; a place past the column's
/// read as none; none read of a column that made no place. Turned red by `Column::part_at`
/// reading a place at another stride or past the column, or by a shape that hands a head for a
/// free place.
fn reads_where_the_typed_read_does<P: Storage>(column: &mut Rows<P>, drops: &Rc<Cell<u32>>) {
    assert!(column.heads().get(0).is_none(), "no place made");
    for id in 0..4 {
        assert_eq!(put(column, row(id, drops)), Some(id as u16));
    }
    let heads = column.heads();
    for at in 0..4u16 {
        let typed = column.row(at).expect("a held row");
        let head = heads.get(at).expect("the erasing read finds its head");
        assert!(core::ptr::eq(head, &typed.head), "the head inside the row");
        assert_eq!(head.id, u32::from(at));
    }
    assert!(heads.get(4).is_none(), "a place past the column's");
    assert!(heads.get(u16::MAX).is_none());

    let given = column.give(1).expect("the row at 1");
    assert_eq!(given.head.id, 1);
    drop(given);
    assert!(column.give(1).is_none(), "a free place gives nothing");
    let heads = column.heads();
    assert!(heads.get(1).is_none(), "a free place reads as none");
    assert_eq!(
        heads.get(2).map(|head| head.id),
        Some(2),
        "its neighbour stands"
    );
    assert_eq!(put(column, row(9, drops)), Some(1), "taken again first");
    assert_eq!(column.heads().get(1).map(|head| head.id), Some(9));
}

#[test]
fn erased_reads_of_a_fixed_column() {
    let drops = Rc::new(Cell::new(0));
    let mut column = Rows::<Static>::new();
    reads_where_the_typed_read_does(&mut column, &drops);
    drop(column);
    assert_eq!(
        drops.get(),
        5,
        "each row dropped once, the one given back among them"
    );
}

/// One block of an arena's memory, aligned as an arena's spans start.
#[derive(Clone, Copy)]
#[repr(C, align(16))]
struct Block([u8; ARENA_ALIGN]);

#[test]
fn erased_reads_of_a_lent_column() {
    let bytes = Rows::<Lent>::arena_bytes(4).expect("the bytes of four places");
    let mut region = std::vec![Block([0; ARENA_ALIGN]); bytes.div_ceil(ARENA_ALIGN).max(1)];
    let drops = Rc::new(Cell::new(0));
    {
        // SAFETY: the region is aligned to `ARENA_ALIGN`, holds at least `bytes` bytes, and
        // outlives the column lent from it, which is let go at the end of this block.
        let mut arena =
            unsafe { Arena::over(NonNull::from(region.as_mut_slice()).cast::<u8>(), bytes) };
        let mut lend = TableLender::new(&mut arena);
        let mut column = Rows::<Lent>::lent_from(&mut lend, 4);
        lend.finish().expect("the arena holds the column");
        reads_where_the_typed_read_does(&mut column, &drops);
    }
    assert_eq!(drops.get(), 5);
    drop(region);
}

#[cfg(feature = "alloc")]
#[test]
fn erased_reads_of_a_growable_column_across_its_chunks() {
    use super::super::super::CHUNK_ROWS;
    let drops = Rc::new(Cell::new(0));
    {
        let mut column = Rows::<crate::bounded::Heap>::new();
        reads_where_the_typed_read_does(&mut column, &drops);
        // Past the first chunk: a place of a later chunk is read in that chunk.
        let past = CHUNK_ROWS + 3;
        for id in 4..past {
            assert!(put(&mut column, row(id as u32, &drops)).is_some());
        }
        let heads = column.heads();
        for at in [CHUNK_ROWS - 1, CHUNK_ROWS, past - 1] {
            let at = at as u16;
            let typed = column.row(at).expect("a held row");
            assert!(core::ptr::eq(heads.get(at).expect("found"), &typed.head));
        }
        assert!(heads.get(past as u16).is_none());
        drop(column.give(CHUNK_ROWS as u16));
        assert!(
            column.heads().get(CHUNK_ROWS as u16).is_none(),
            "a free place of a later chunk reads as none"
        );
    }
    assert_eq!(drops.get(), 5 + CHUNK_ROWS as u32 - 1);
}

/// A column lent no places reads nothing: a read past its places is refused before any place is
/// reached. Turned red by `Column::part_at` reading at a column's base before its length.
#[test]
fn erased_reads_of_an_unlent_column_hand_nothing() {
    let column = Rows::<Lent>::new();
    assert!(column.heads().get(0).is_none());
    assert!(column.heads().get(u16::MAX).is_none());
}

/// A row with no niche keeps its place's state beside it, so its place is larger than it: the
/// erasing read steps by the place and reads the state the same. Turned red by a shape whose stride
/// is the row's and not its place's.
#[test]
fn erased_reads_of_a_column_whose_rows_have_no_niche() {
    assert!(core::mem::size_of::<Option<Plain>>() > core::mem::size_of::<Plain>());
    let mut column = KindColumn::<Plain, 0b1, 3, Static>::new();
    for head in 0..3u16 {
        assert_eq!(
            put(&mut column, Plain { head, rest: 7 }),
            Some(head),
            "a place each"
        );
    }
    assert_eq!(column.give(0), Some(Plain { head: 0, rest: 7 }));
    let heads = column.heads();
    assert!(heads.get(0).is_none(), "a free place reads as none");
    assert_eq!(heads.get(1), Some(&1));
    assert_eq!(heads.get(2), Some(&2), "read at the place's stride");
}
