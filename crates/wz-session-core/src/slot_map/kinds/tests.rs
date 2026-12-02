// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

use super::*;
use crate::bounded::{Arena, Lent, Region, Static, ARENA_ALIGN};
use core::cell::Cell;
use core::ptr::NonNull;
use std::rc::Rc;

/// The marker of the tables these tests make.
enum Test {}

/// A row that counts its drops.
struct Row {
    value: u32,
    drops: Rc<Cell<u32>>,
}

/// The kinds of the tables these tests make: kind 0 in a column of its own, kinds 1 and 2 in one
/// column they share.
const ALONE: u16 = 0b001;
const SHARED: u16 = 0b110;

/// Slots of five rows of three kinds, a column of two rows of kind 0 and one of three rows of
/// kinds 1 and 2.
struct Rel<P: Storage> {
    slots: KindSlots<Test, 5, P, 3>,
    alone: KindColumn<Row, ALONE, 2, P>,
    shared: KindColumn<Row, SHARED, 3, P>,
}

impl<P: Storage> Rel<P> {
    fn new() -> Self {
        Self {
            slots: KindSlots::new(),
            alone: KindColumn::new(),
            shared: KindColumn::new(),
        }
    }
}

fn row(value: u32, drops: &Rc<Cell<u32>>) -> Row {
    Row {
        value,
        drops: Rc::clone(drops),
    }
}

impl Drop for Row {
    fn drop(&mut self) {
        self.drops.set(self.drops.get() + 1);
    }
}

/// Put a row of `kind` in `column`; `None` when refused.
fn put<T, const S: u16, const M: usize, P: Storage>(
    slots: &mut KindSlots<Test, 5, P, 3>,
    column: &mut KindColumn<T, S, M, P>,
    kind: u8,
    value: T,
) -> Option<Handle<Test>> {
    slots.insert(column, kind, value).ok()
}

fn value<T: core::ops::Deref<Target = Row>>(row: Option<T>) -> Option<u32> {
    row.map(|row| row.value)
}

/// What a table of several kinds in columns of their own keeps, on every policy: each kind's rows
/// in its own column, a column refusing a kind it does not keep and a full column refusing with
/// nothing taken; a slot and a place freed of one row taken for the next; a removal of a pinned
/// row retired until its last unpin; walks of some kinds handing those alone; a row found by an
/// address inside it; and every row left in a column dropped with the table.
///
/// Turned red by `KindSlots::insert` taking a slot for a kind its column does not keep or past the
/// table's kinds, or keeping the slot of a refused column; by `KindColumn::vacant` not taking a place
/// freed again; by `KindSlots::get` reading a row through another kind's column; by
/// `KindSlots::remove` freeing a pinned row; by `KindSlots::unpin` not handing back a retired row at
/// its last pin; by `KindSlots::handle_over` naming another row; or by a column that does not drop
/// the rows it keeps.
fn keeps_the_columns_contract<P: Storage>(rel: &mut Rel<P>, drops: &Rc<Cell<u32>>) {
    let Rel {
        slots,
        alone,
        shared,
    } = rel;
    let a = put(slots, alone, 0, row(10, drops)).expect("room for kind 0");
    let b = put(slots, shared, 1, row(20, drops)).expect("room for kind 1");
    let c = put(slots, shared, 2, row(30, drops)).expect("room for kind 2");
    let d = put(slots, alone, 0, row(40, drops)).expect("room for a second row of kind 0");
    // A column of the growable policy grows past its build's bound, as every table of it does: its
    // kind's bound is the table's count of the kind.
    let full = P::ENFORCES_CAPACITY;
    if full {
        assert!(
            put(slots, alone, 0, row(50, drops)).is_none(),
            "a column of two rows is full"
        );
    }
    assert!(
        put(slots, shared, 0, row(51, drops)).is_none(),
        "a kind the column does not keep"
    );
    assert!(
        put(slots, shared, 3, row(52, drops)).is_none(),
        "a kind past the table's"
    );
    assert_eq!(
        drops.get(),
        if full { 3 } else { 2 },
        "each refused row was dropped by its caller, none kept"
    );
    assert_eq!(slots.len(), 4, "no refusal took a slot");
    assert_eq!(
        (slots.held_of(0), slots.held_of(1), slots.held_of(2)),
        (2, 1, 1)
    );

    assert_eq!(value(slots.get(alone, a)), Some(10));
    assert_eq!(value(slots.get(shared, b)), Some(20));
    assert_eq!(value(slots.get(shared, c)), Some(30));
    assert!(
        slots.get(shared, a).is_none(),
        "a row of kind 0 is not read through another column"
    );
    assert!(slots.get(alone, b).is_none());
    if let Some(row) = slots.get_mut(alone, d) {
        row.value = 41;
    }
    assert_eq!(value(slots.get(alone, d)), Some(41));

    let walked: std::vec::Vec<u32> = slots.iter(shared).map(|(_, row)| row.value).collect();
    assert_eq!(walked, [20, 30], "the shared column's rows, in slot order");
    let mut cursor = 0;
    assert_eq!(slots.next_live(&mut cursor, KindMask::of(2)), Some((c, 2)));
    assert_eq!(slots.next_live(&mut cursor, KindMask::of(2)), None);

    let inside = core::ptr::from_ref(&slots.get(alone, d).expect("d stands").value).cast::<u8>();
    assert_eq!(slots.handle_over(alone, inside), Some(d));
    assert_eq!(
        slots.handle_over(shared, inside),
        None,
        "an address of another column's row"
    );

    let dropped = drops.get();
    match slots.remove(alone, a) {
        Some(Removal::Taken(row)) => assert_eq!(row.value, 10),
        _ => panic!("an unpinned row is handed back at once"),
    }
    assert_eq!(drops.get(), dropped + 1);
    assert_eq!(slots.held_of(0), 1);
    let e = put(slots, alone, 0, row(60, drops)).expect("the freed place is taken again");
    assert_eq!(e.place(), a.place(), "the freed slot is taken again");
    assert!(
        slots.get(alone, a).is_none(),
        "the old handle names nothing"
    );

    let pin = slots.pin(b).expect("a live row is pinned");
    assert!(matches!(slots.remove(shared, b), Some(Removal::AfterCalls)));
    assert!(
        slots.get(shared, b).is_none(),
        "a retired row leaves every lookup"
    );
    assert_eq!(slots.held_of(1), 1, "and is counted until its last unpin");
    assert_eq!(value(slots.pinned(shared, &pin)), Some(20));
    let mut cursor = 0;
    assert_eq!(
        slots
            .next_retired(&mut cursor, KindMask::of(1))
            .map(|(handle, kind, _)| (handle, kind)),
        Some((b, 1))
    );
    let freed = slots
        .unpin(shared, pin)
        .expect("the last unpin hands the row back");
    assert_eq!(freed.value, 20);
    drop(freed);
    assert_eq!(slots.held_of(1), 0);
    assert!(!slots.holds_slot(b));

    let taken = slots.take_slot(1, 0).expect("room for kind 1");
    assert_eq!(taken.place(), b.place());
    slots.give_slot(taken);
    assert_eq!(
        slots.held_of(1),
        0,
        "a slot given back unwritten counts nothing"
    );
    let f = put(slots, shared, 1, row(70, drops)).expect("the place dropped unwritten");
    assert_eq!(f.place(), b.place());

    slots.limit_to(4);
    assert!(
        put(slots, shared, 2, row(80, drops)).is_none(),
        "a table at the bound it was held to"
    );
    assert_eq!(slots.len(), 4);
}

/// Drop a table whose every column holds rows: each row is dropped once.
fn drops_every_row<P: Storage>(rel: Rel<P>, drops: &Rc<Cell<u32>>) {
    let before = drops.get();
    let held = rel.slots.len();
    drop(rel);
    assert_eq!(usize::try_from(drops.get() - before).ok(), Some(held));
}

#[test]
fn a_fixed_table_keeps_the_columns_contract() {
    let drops = Rc::new(Cell::new(0));
    let mut rel = Rel::<Static>::new();
    keeps_the_columns_contract(&mut rel, &drops);
    drops_every_row(rel, &drops);
}

/// One block of an arena's memory, aligned as an arena's spans start.
#[derive(Clone, Copy)]
#[repr(C, align(16))]
struct Block([u8; ARENA_ALIGN]);

#[test]
fn a_lent_table_keeps_the_columns_contract() {
    let bytes = [
        KindSlots::<Test, 5, Lent, 3>::arena_bytes(5),
        KindColumn::<Row, ALONE, 2, Lent>::arena_bytes(2),
        KindColumn::<Row, SHARED, 3, Lent>::arena_bytes(3),
    ]
    .into_iter()
    .sum::<Option<usize>>()
    .expect("the bytes of a small table");
    let blocks = bytes.div_ceil(ARENA_ALIGN).max(1);
    let region: &'static mut [Block] = std::vec![Block([0; ARENA_ALIGN]); blocks].leak();
    // SAFETY: the region is aligned to `ARENA_ALIGN`, holds at least `bytes` bytes and is leaked, so
    // nothing else uses it and it outlives the table lent from it.
    let mut arena = unsafe { Arena::over(NonNull::from(region).cast::<u8>(), bytes) };
    let mut lend = TableLender::new(&mut arena);
    let mut rel = Rel {
        slots: KindSlots::lent_from(&mut lend, 5),
        alone: KindColumn::lent_from(&mut lend, 2),
        shared: KindColumn::lent_from(&mut lend, 3),
    };
    lend.finish().expect("the arena holds the table");
    let drops = Rc::new(Cell::new(0));
    keeps_the_columns_contract(&mut rel, &drops);
    drops_every_row(rel, &drops);
}

#[test]
fn a_region_table_keeps_the_columns_contract() {
    #[repr(C)]
    struct OneTable {
        slots: KindSlots<Test, 5, Region, 3>,
        alone: KindColumn<Row, ALONE, 2, Region>,
        shared: KindColumn<Row, SHARED, 3, Region>,
        meta: SlotMetaRows<5>,
        alone_rows: ColumnRows<Row, 2>,
        shared_rows: ColumnRows<Row, 3>,
    }
    // SAFETY: every field is `ZeroEmpty`.
    unsafe impl ZeroEmpty for OneTable {}
    const LINES: [SeqPlace; 3] = [
        KindSlots::<Test, 5, Region, 3>::place(
            core::mem::offset_of!(OneTable, slots),
            core::mem::offset_of!(OneTable, meta),
        ),
        KindColumn::<Row, ALONE, 2, Region>::place(
            core::mem::offset_of!(OneTable, alone),
            core::mem::offset_of!(OneTable, alone_rows),
        ),
        KindColumn::<Row, SHARED, 3, Region>::place(
            core::mem::offset_of!(OneTable, shared),
            core::mem::offset_of!(OneTable, shared_rows),
        ),
    ];
    let layout = std::alloc::Layout::new::<OneTable>();
    // SAFETY: the layout is of a type of some bytes.
    let block = unsafe { std::alloc::alloc_zeroed(layout) };
    let region = NonNull::new(block).expect("the test allocator answers");
    // SAFETY: the lines name the slots' and the columns' sequences and the rows beside them,
    // aligned, which nothing but the table reaches.
    unsafe { crate::bounded::place_seqs(region, &LINES) };
    // SAFETY: the zeroed block is a `OneTable`, its sequences placed over its rows just above, and
    // nothing else reaches it until it goes back below.
    let one = unsafe { &mut *block.cast::<OneTable>() };
    let drops = Rc::new(Cell::new(0));
    let mut rel = Rel {
        slots: core::mem::take(&mut one.slots),
        alone: core::mem::take(&mut one.alone),
        shared: core::mem::take(&mut one.shared),
    };
    keeps_the_columns_contract(&mut rel, &drops);
    drops_every_row(rel, &drops);
    // SAFETY: the sequences were moved out and dropped with their rows; the block goes back with
    // its layout.
    unsafe { std::alloc::dealloc(block, layout) };
}

#[cfg(feature = "alloc")]
#[test]
fn an_on_use_table_keeps_the_columns_contract() {
    let drops = Rc::new(Cell::new(0));
    let mut rel = Rel {
        slots: KindSlots::<Test, 5, crate::bounded::OnUse, 3>::counted(5),
        alone: KindColumn::counted(2),
        shared: KindColumn::counted(3),
    };
    assert!(!rel.slots.holds_rows() && !rel.alone.holds_rows() && !rel.shared.holds_rows());
    keeps_the_columns_contract(&mut rel, &drops);
    drops_every_row(rel, &drops);
}

#[cfg(feature = "alloc")]
#[test]
fn a_growable_table_keeps_the_columns_contract() {
    let drops = Rc::new(Cell::new(0));
    let mut rel = Rel::<crate::bounded::Heap>::new();
    rel.slots.limit_to(5);
    keeps_the_columns_contract(&mut rel, &drops);
    drops_every_row(rel, &drops);
}

/// A column is refused before a slot is taken, and a place taken for a slot refused holds no row,
/// so it is free: a table at its slots' bound keeps its columns' room, and a full column keeps the
/// slots'. Turned red by `KindSlots::insert` writing a place the slots refused, or taking a slot it
/// does not free when the column refuses.
#[test]
fn a_refused_insert_takes_nothing_from_either_side() {
    let drops = Rc::new(Cell::new(0));
    let mut rel = Rel::<Static>::new();
    rel.slots.limit_to(1);
    let a = put(&mut rel.slots, &mut rel.shared, 1, row(1, &drops)).expect("one row");
    assert!(put(&mut rel.slots, &mut rel.alone, 0, row(2, &drops)).is_none());
    rel.slots.limit_to(5);
    assert!(put(&mut rel.slots, &mut rel.alone, 0, row(3, &drops)).is_some());
    assert!(
        put(&mut rel.slots, &mut rel.alone, 0, row(4, &drops)).is_some(),
        "both places kept"
    );
    assert!(put(&mut rel.slots, &mut rel.alone, 0, row(5, &drops)).is_none());
    assert_eq!(rel.slots.len(), 3, "the full column took no slot");
    assert_eq!(value(rel.slots.get(&rel.shared, a)), Some(1));
}

/// A place costs its row no byte where the row has a niche: a region lays a column out as its
/// rows alone. Turned red by a column whose places keep their state beside the row.
#[test]
fn a_place_is_as_large_as_its_row() {
    assert_eq!(
        core::mem::size_of::<ColumnRows<Row, 3>>(),
        3 * core::mem::size_of::<Row>()
    );
    assert_eq!(
        core::mem::size_of::<ColumnRows<(u64, bool), 2>>(),
        2 * core::mem::size_of::<(u64, bool)>()
    );
}

/// A free place is the first one that holds no row, else one made after the last: a place left
/// unwritten is still free, a place written is not, and a column with no room makes none. Turned
/// red by `KindColumn::vacant` handing a place that holds a row or passing a free one, or by
/// `KindColumn::add_place` making a place past the column's room.
#[test]
fn a_free_place_is_the_first_unheld_else_one_made_after_the_last() {
    let drops = Rc::new(Cell::new(0));
    let mut column = KindColumn::<Row, ALONE, 2, Static>::new();
    let (first, _) = column.vacant().expect("a place made");
    assert_eq!(first, 0);
    let (again, place) = column.vacant().expect("the place still free");
    assert_eq!(again, 0, "an unwritten place is still free");
    *place = Some(row(7, &drops));
    assert_eq!(
        value(column.row(0)),
        Some(7),
        "the row where it was written"
    );
    let (second, place) = column.vacant().expect("a second place made");
    assert_eq!(second, 1);
    *place = Some(row(8, &drops));
    assert!(column.vacant().is_none(), "a full column makes no place");
    drop(column.give(0));
    assert_eq!(
        column.vacant().map(|(at, _)| at),
        Some(0),
        "the place a row left is found again"
    );
    assert_eq!(drops.get(), 1);
    drop(column);
    assert_eq!(drops.get(), 2, "the row left is dropped with its column");
}
