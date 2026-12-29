// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

use super::*;
use crate::bounded::{Arena, ARENA_ALIGN};
use core::cell::Cell;
use std::rc::Rc;

/// A face's row in the table's tests: a tag, and a count of the drops of the values it shares.
struct Row {
    tag: u32,
    dropped: Rc<Cell<u32>>,
}

impl Drop for Row {
    fn drop(&mut self) {
        self.dropped.set(self.dropped.get() + 1);
    }
}

/// A place's value in the table's tests: a row, and a count its tests move.
struct Place {
    row: Row,
    told: u8,
}

/// One block of an arena's memory, aligned as an arena's spans start.
#[derive(Clone, Copy)]
#[repr(C, align(16))]
struct Block([u8; ARENA_ALIGN]);

/// An arena of `bytes` bytes over zeroed memory the test process leaks, and where it starts.
fn arena(bytes: usize) -> (Arena, *const u8) {
    let blocks = bytes.div_ceil(ARENA_ALIGN).max(1);
    let region: &'static mut [Block] = std::vec![Block([0; ARENA_ALIGN]); blocks].leak();
    let base = NonNull::from(region).cast::<u8>();
    // SAFETY: the region is aligned to `ARENA_ALIGN`, holds `blocks` whole blocks, and is leaked,
    // so nothing else uses it and it outlives the table.
    let arena = unsafe { Arena::over(base, blocks * ARENA_ALIGN) };
    (arena, base.as_ptr().cast_const())
}

/// `places` places of `arena`, each a place and `extra` bytes after it on the arena's alignment, one
/// after another: the store a session's set source hands a face table (`Strided::over`).
fn strided(arena: &mut Arena, places: usize, extra: usize) -> Strided<Place> {
    let stride = Arena::span(core::mem::size_of::<Place>() + extra).expect("a place's span");
    let base = arena
        .lend_span(stride.checked_mul(places))
        .expect("the arena has the spans");
    // SAFETY: the span is the arena's next, lent to nothing before, starting on `ARENA_ALIGN`, which
    // is at least a place's alignment, `stride` bytes for each of `places` places, each at least a
    // place's size; the arena's memory is leaked, so it stays where it is past the store.
    unsafe { Strided::over(base, stride, places) }
}

/// Take place `at` for a face of `kind` whose row is tagged `tag`: whether it was taken, and
/// whether its maker ran.
fn put<S: PlaceStore<Place>, const N: usize>(
    table: &mut FaceTable<Place, S, N>,
    at: usize,
    kind: FaceKind,
    tag: u32,
    dropped: &Rc<Cell<u32>>,
) -> (bool, bool) {
    let mut ran = false;
    // SAFETY: the maker writes the place whole.
    let taken = unsafe {
        table.take(at, kind, |place, _| {
            ran = true;
            place.write(Place {
                row: Row {
                    tag,
                    dropped: Rc::clone(dropped),
                },
                told: 0,
            });
        })
    }
    .is_some();
    (taken, ran)
}

/// Every held place is walked to write, in place order and each once, a free place passed over;
/// what the walk writes is what the place holds after, and the walk to read and the walk beside a
/// split place step through the same places. Turned red by a walk that hands out a free place, one
/// place twice, or the places out of order (`next_held`), or by a walk beside a split place that
/// hands that place out too.
#[test]
fn every_held_place_is_walked_to_write_in_place_order() {
    let dropped = Rc::new(Cell::new(0));
    let (mut lender, _) = arena(4096);
    let store = strided(&mut lender, 4, 0);
    let mut table = FaceTable::<Place, _, 4>::over(store);
    for (at, tag) in [(0, 10), (1, 11), (3, 13)] {
        assert_eq!(
            put(&mut table, at, FaceKind::Taken, tag, &dropped),
            (true, true)
        );
    }
    let walked: std::vec::Vec<(usize, u32)> = table
        .held_places_mut()
        .map(|(at, place)| {
            place.told += 1;
            (at, place.row.tag)
        })
        .collect();
    assert_eq!(
        walked,
        [(0, 10), (1, 11), (3, 13)],
        "the free place passed over"
    );
    assert_eq!(
        table.get(3).map(|place| place.told),
        Some(1),
        "the walk wrote it"
    );
    assert!(table.get(2).is_none(), "CONTROL: place 2 holds nothing");
    let read: std::vec::Vec<(usize, u32)> = table
        .held_places()
        .map(|(at, place)| (at, place.row.tag))
        .collect();
    assert_eq!(read, [(0, 10), (1, 11), (3, 13)], "the walk to read");
    let mut each = std::vec::Vec::new();
    table.each_held(|at, place| each.push((at, place.row.tag)));
    assert_eq!(each, read, "the walk read whole");
    let (split, beside) = table.split_mut(1).expect("place 1 is held");
    assert_eq!(split.row.tag, 11);
    let beside: std::vec::Vec<u32> = beside.map(|place| place.row.tag).collect();
    assert_eq!(beside, [10, 13], "the places beside the split one");
}

/// The table's column of kinds ends at the last place held, whatever places the build has: a walk
/// of the held places reads none past it, and a place past it is free and is taken. Turned red by
/// a column made whole with the table (`FaceTable::write_in`), or left as long as it was when its
/// last face goes (`FaceTable::release`).
#[test]
fn the_kinds_end_at_the_last_place_held() {
    let dropped = Rc::new(Cell::new(0));
    // A place's size is the build's: a build with more of a face's state has larger places.
    let place = Arena::span(core::mem::size_of::<Place>()).expect("a place's span");
    let (mut lender, _) = arena(64 * place);
    let store = strided(&mut lender, 64, 0);
    let mut table = FaceTable::<Place, _, 64>::over(store);
    assert_eq!((table.kinds.len(), table.places()), (0, 64));
    assert_eq!(table.held_places().count(), 0);
    table.each_held(|at, _| panic!("no place is held, {at} read"));
    for (at, kind, ends) in [
        (0, FaceKind::Dial, 1),
        (5, FaceKind::Taken, 6),
        (2, FaceKind::Taken, 6),
    ] {
        assert_eq!(put(&mut table, at, kind, 10, &dropped), (true, true));
        assert_eq!(table.kinds.len(), ends, "place {at} taken");
    }
    assert!(table.kind(5).is_some() && table.kind(6).is_none());
    assert_eq!(table.places(), 64, "a place past the column is free still");
    assert!(table.let_go(2));
    assert_eq!(table.kinds.len(), 6, "a place let go before the last held");
    assert!(table.let_go(5));
    assert_eq!(table.kinds.len(), 1, "the dial role's is the last held");
    assert!(!table.let_go(5), "a free place past the column");
    assert_eq!(
        put(&mut table, 63, FaceKind::Taken, 12, &dropped),
        (true, true),
        "the last place there is"
    );
    assert_eq!(
        put(&mut table, 64, FaceKind::Taken, 13, &dropped),
        (false, false),
        "no place past it"
    );
    let walked: std::vec::Vec<usize> = table.held_places().map(|(at, _)| at).collect();
    assert_eq!(walked, [0, 63]);
    drop(table);
    assert_eq!(dropped.get(), 4, "each value once");
}

/// A place is held once, read by its place while held, and its value dropped where it lies as
/// its face goes, the place free again; the table drops what it still holds. Turned red by a
/// place taken twice, a maker run for a held place, a value left undropped by `let_go` or by the
/// table's drop, or a freed place still read.
#[test]
fn a_place_is_held_once_and_its_value_dropped_as_its_face_goes() {
    let dropped = Rc::new(Cell::new(0));
    let (mut lender, _) = arena(4096);
    let store = strided(&mut lender, 3, 0);
    let mut table = FaceTable::<Place, _, 3>::over(store);
    assert_eq!(table.places(), 3);
    assert_eq!(
        put(&mut table, 0, FaceKind::Dial, 10, &dropped),
        (true, true)
    );
    assert_eq!(
        put(&mut table, 1, FaceKind::Taken, 11, &dropped),
        (true, true)
    );
    assert_eq!(
        put(&mut table, 1, FaceKind::Taken, 12, &dropped),
        (false, false),
        "a held place is not taken again, its maker not run"
    );
    assert_eq!(
        put(&mut table, 3, FaceKind::Taken, 13, &dropped),
        (false, false)
    );
    assert_eq!(table.get(1).map(|place| place.row.tag), Some(11));
    assert_eq!(
        table.taken().collect::<std::vec::Vec<_>>(),
        [(0, FaceKind::Dial), (1, FaceKind::Taken)]
    );
    assert!(table.let_go(1));
    assert_eq!(dropped.get(), 1, "the face's value dropped where it lay");
    assert!(table.get(1).is_none() && table.kind(1).is_none());
    assert!(!table.let_go(1), "a free place holds nothing to let go");
    assert_eq!(
        put(&mut table, 1, FaceKind::Attached, 14, &dropped),
        (true, true)
    );
    drop(table);
    assert_eq!(
        dropped.get(),
        3,
        "the table drops the values it still holds"
    );
}

/// The dial role's place is not let go: its value and its kind stay, and the table's drop drops
/// it once. The CONTROL is a taken place let go beside it. Turned red by a `let_go` that reads no
/// kind (`FaceTable::let_go`), or by a drop that leaves the dial role's place undropped.
#[test]
fn the_dial_roles_place_is_kept_until_the_table_goes() {
    let dropped = Rc::new(Cell::new(0));
    let (mut lender, _) = arena(4096);
    let store = strided(&mut lender, 2, 0);
    let mut table = FaceTable::<Place, _, 2>::over(store);
    assert_eq!(
        put(&mut table, 0, FaceKind::Dial, 10, &dropped),
        (true, true)
    );
    assert_eq!(
        put(&mut table, 1, FaceKind::Taken, 11, &dropped),
        (true, true)
    );
    assert!(!table.let_go(0), "the dial role's place is refused");
    assert_eq!(dropped.get(), 0, "its value is not dropped");
    assert_eq!(table.kind(0), Some(FaceKind::Dial));
    assert_eq!(table.get(0).map(|place| place.row.tag), Some(10));
    assert!(table.let_go(1), "CONTROL: a taken place goes");
    assert_eq!(dropped.get(), 1);
    drop(table);
    assert_eq!(
        dropped.get(),
        2,
        "the table's drop drops the dial role's value once"
    );
}

/// The first free place is where the next face taken goes: the first of a table no dial role's face
/// holds, and past it where one does; a held place is passed over, a place let go is handed out
/// again, and a table every place of which is held hands out none. Turned red by a search that
/// starts past the first place or hands out a held one (`FaceTable::first_free_place`).
#[test]
fn the_first_free_place_past_the_dial_roles_is_handed_out() {
    let dropped = Rc::new(Cell::new(0));
    let (mut lender, _) = arena(4096);
    let store = strided(&mut lender, 3, 0);
    let mut table = FaceTable::<Place, _, 3>::over(store);
    assert_eq!(
        table.first_free_place(),
        Some(0),
        "a table that dials nothing hands out its first place"
    );
    assert_eq!(
        put(&mut table, 0, FaceKind::Dial, 10, &dropped),
        (true, true)
    );
    assert_eq!(
        table.first_free_place(),
        Some(1),
        "the dial role's place is not handed out"
    );
    assert_eq!(
        put(&mut table, 1, FaceKind::Taken, 11, &dropped),
        (true, true)
    );
    assert_eq!(
        table.first_free_place(),
        Some(2),
        "a held place is passed over"
    );
    assert_eq!(
        put(&mut table, 2, FaceKind::Taken, 12, &dropped),
        (true, true)
    );
    assert_eq!(table.first_free_place(), None, "every place is held");
    assert!(table.let_go(1));
    assert_eq!(
        table.first_free_place(),
        Some(1),
        "a place let go is handed out again"
    );
}

/// A table every place of which is held refuses a take at each place, past them too, and runs no
/// maker, so the parts a maker would have moved in stay the caller's. The CONTROL is the same take
/// once a place is free. Turned red by a take that runs its maker for a held place
/// (`FaceTable::take`).
#[test]
fn a_full_table_refuses_a_face_and_leaves_its_parts_with_the_caller() {
    let dropped = Rc::new(Cell::new(0));
    let (mut lender, _) = arena(4096);
    let store = strided(&mut lender, 3, 0);
    let mut table = FaceTable::<Place, _, 3>::over(store);
    for (at, kind) in [
        (0, FaceKind::Dial),
        (1, FaceKind::Taken),
        (2, FaceKind::Group),
    ] {
        assert_eq!(put(&mut table, at, kind, 10, &dropped), (true, true));
    }
    let take_with_parts =
        |table: &mut FaceTable<Place, Strided<Place>, 3>, at: usize, parts: &mut Option<Row>| {
            // SAFETY: the maker writes the place whole.
            unsafe {
                table.take(at, FaceKind::Taken, |place, _| {
                    place.write(Place {
                        row: parts.take().expect("the parts are handed once"),
                        told: 0,
                    });
                })
            }
            .is_some()
        };
    let mut parts = Some(Row {
        tag: 20,
        dropped: Rc::clone(&dropped),
    });
    for at in 0..4 {
        assert!(
            !take_with_parts(&mut table, at, &mut parts),
            "place {at} refused"
        );
        assert!(
            parts.is_some(),
            "the parts are still the caller's after place {at}"
        );
    }
    assert_eq!(dropped.get(), 0, "nothing was dropped by a refusal");
    assert!(table.let_go(1));
    assert!(
        take_with_parts(&mut table, 1, &mut parts) && parts.is_none(),
        "CONTROL: a free place takes the parts"
    );
    assert_eq!(table.get(1).map(|place| place.row.tag), Some(20));
}

/// A place lent as a span of the arena is written only when a face takes it: the spans of the
/// places no face took stay as the arena was handed, all zero. The CONTROL is the taken place's
/// span, which its value wrote. Turned red by places that are not one span each, apart, or by a
/// table that writes a place before a face takes it.
#[test]
fn a_place_no_face_takes_leaves_its_span_untouched() {
    let dropped = Rc::new(Cell::new(0));
    let (mut lender, base) = arena(4096);
    let extra = 64;
    let stride = Arena::span(core::mem::size_of::<Place>() + extra).expect("small");
    let store = strided(&mut lender, 3, extra);
    let mut table = FaceTable::<Place, _, 3>::over(store);
    assert_eq!(
        put(&mut table, 1, FaceKind::Taken, 7, &dropped),
        (true, true)
    );
    let span = |at: usize| {
        // SAFETY: the span lies in the leaked arena, `stride` bytes from the one before.
        unsafe { core::slice::from_raw_parts(base.add(at * stride), stride) }
    };
    assert!(
        span(1).iter().any(|byte| *byte != 0),
        "CONTROL: the taken place"
    );
    assert!(span(0).iter().all(|byte| *byte == 0), "the place before it");
    assert!(span(2).iter().all(|byte| *byte == 0), "the place after it");
    drop(table);
}

/// A table of fewer kinds than its store has places holds no place past them. Turned red by a
/// table that reads its places' count off the store alone.
#[test]
fn a_table_holds_no_place_past_its_kinds() {
    let dropped = Rc::new(Cell::new(0));
    let (mut lender, _) = arena(4096);
    let store = strided(&mut lender, 3, 0);
    let mut table = FaceTable::<Place, _, 2>::over(store);
    assert_eq!(table.places(), 2);
    assert_eq!(
        put(&mut table, 2, FaceKind::Taken, 1, &dropped),
        (false, false)
    );
    assert_eq!(
        put(&mut table, 1, FaceKind::Taken, 1, &dropped),
        (true, true),
        "CONTROL"
    );
}

/// A split hands out the value of one place to write and those of the other held places to read,
/// in place order, never the split one or a free one. Turned red by a split that hands its own
/// place among the others, or a free place's bytes.
#[test]
fn a_split_hands_out_one_place_and_reads_the_others_held() {
    let dropped = Rc::new(Cell::new(0));
    let (mut lender, _) = arena(4096);
    let store = strided(&mut lender, 4, 0);
    let mut table = FaceTable::<Place, _, 4>::over(store);
    for (at, tag) in [(0, 10), (1, 11), (3, 13)] {
        assert_eq!(
            put(&mut table, at, FaceKind::Taken, tag, &dropped),
            (true, true)
        );
    }
    let (place, beside) = table.split_mut(1).expect("a held place");
    place.row.tag = 21;
    let others: std::vec::Vec<u32> = beside.map(|other| other.row.tag).collect();
    assert_eq!(
        others,
        [10, 13],
        "the others held, the free place 2 passed over"
    );
    assert_eq!(table.get(1).map(|place| place.row.tag), Some(21));
    assert!(table.split_mut(2).is_none(), "a free place splits nothing");
}

/// A table made by a maker hands it to each taker of a place, which makes the place's value with
/// it: what makes each face's row is the table's own. Turned red by a take that hands no maker, or
/// another than the table's.
#[test]
fn a_take_is_handed_the_tables_maker() {
    let dropped = Rc::new(Cell::new(0));
    let (mut lender, _) = arena(4096);
    let store = strided(&mut lender, 2, 0);
    let mut table = FaceTable::<Place, _, 2, u32>::made_by(store, 40);
    for at in [0, 1] {
        // SAFETY: the maker writes the place whole.
        let made = unsafe {
            table.take(at, FaceKind::Taken, |place, made: &mut u32| {
                *made += 1;
                place.write(Place {
                    row: Row {
                        tag: *made,
                        dropped: Rc::clone(&dropped),
                    },
                    told: 0,
                });
            })
        };
        assert!(made.is_some());
    }
    assert_eq!(*table.maker(), 42, "the table's maker made both");
    assert_eq!(table.get(0).map(|place| place.row.tag), Some(41));
    assert_eq!(table.get(1).map(|place| place.row.tag), Some(42));
    *table.maker_mut() = 0;
    assert_eq!(*table.maker(), 0);
}

/// Take place `at` of a table for a group's face, its row tagged `0`.
fn put_group<S: PlaceStore<Place>, const N: usize>(
    table: &mut FaceTable<Place, S, N>,
    at: usize,
    dropped: &Rc<Cell<u32>>,
) {
    // SAFETY: the maker writes the place whole.
    let made = unsafe {
        table.take(at, FaceKind::Group, |place, _| {
            place.write(Place {
                row: Row {
                    tag: 0,
                    dropped: Rc::clone(dropped),
                },
                told: 0,
            });
        })
    };
    assert!(made.is_some(), "a free place");
}

/// A table written where it lies holds no face, has its store's places up to its kinds, refuses a
/// place past them, and its drop lets go of every place it holds, the last of its kinds among them.
/// Turned red by a table written holding a kind, by a drop that walks fewer places than its kinds
/// hold (`Drop for FaceTable`), or by places other than the store's held to the kinds' count
/// (`FaceTable::places`).
#[test]
fn a_table_written_in_place_holds_nothing_and_its_drop_lets_every_place_go() {
    type Table = FaceTable<Place, Strided<Place>, 3>;
    let dropped = Rc::new(Cell::new(0));
    let (mut lender, _) = arena(4096);
    let store = strided(&mut lender, 4, 0);
    let mut place = std::boxed::Box::new(MaybeUninit::<Table>::uninit());
    // SAFETY: the box's place is a whole table's, aligned, and holds nothing.
    unsafe { Table::write_in(NonNull::from(&mut *place).cast(), store, ()) };
    // SAFETY: the table was written whole above.
    let table = unsafe { place.assume_init_mut() };
    assert_eq!(
        table.places(),
        3,
        "the store's four places, held to the three kinds"
    );
    assert_eq!(table.taken().count(), 0, "no place held");
    put_group(table, 0, &dropped);
    put_group(table, 2, &dropped);
    // SAFETY: the maker is never run, the place being past the kinds.
    let past = unsafe { table.take(3, FaceKind::Taken, |_, _| unreachable!("past the kinds")) };
    assert!(past.is_none(), "the store's fourth place is past the kinds");
    assert_eq!(dropped.get(), 0, "CONTROL: nothing dropped while held");
    // SAFETY: the table stands in the box's place and is dropped once.
    unsafe { place.assume_init_drop() };
    assert_eq!(
        dropped.get(),
        2,
        "each held place, the last of the kinds among them"
    );
}

/// The groups' store is laid over other rows as the open makes them, the one it was over handed
/// back, and the table neither takes a face into it nor drops what it holds: a group's row is its
/// owner's. Turned red by a face taken past the faces' store, by a store still read off the one it
/// was over, or by a row of the groups' store dropped by the table.
#[test]
fn the_groups_store_is_laid_over_rows_the_table_never_drops() {
    type Table = FaceTable<Place, Strided<Place>, 4, (), Place, Strided<Place>>;
    let dropped = Rc::new(Cell::new(0));
    let (mut lender, _) = arena(4096);
    let links = strided(&mut lender, 2, 0);
    let first = strided(&mut lender, 1, 0);
    let second = strided(&mut lender, 2, 0);
    let second_at = second.made(1).expect("the second store's place 1");
    // SAFETY: the place is the store's, valid for a write of a `Place` and holding nothing.
    unsafe {
        second_at.as_ptr().write(Place {
            row: Row {
                tag: 21,
                dropped: Rc::clone(&dropped),
            },
            told: 0,
        });
    }
    let mut table = MaybeUninit::<Table>::uninit();
    // SAFETY: the place is a whole table's, aligned; written whole, it is read out once.
    let mut table = unsafe {
        Table::write_ranged_in(NonNull::from(&mut table).cast(), links, first, ());
        table.assume_init()
    };
    let over = table.replace_group_store(second);
    assert_eq!(over.places(), 1, "the store it was over is handed back");
    assert_eq!(
        table.group_store().made(1),
        Some(second_at),
        "the groups' rows are the new store's"
    );
    // SAFETY: `make` is never run for a place past the faces' store.
    let past = unsafe { table.take(2, FaceKind::Group, |_, _| unreachable!("past the store")) };
    assert!(past.is_none(), "no face is taken past the faces' store");
    drop(table);
    assert_eq!(
        dropped.get(),
        0,
        "the table drops nothing of the groups' rows"
    );
    // SAFETY: the value was written above and nothing dropped it.
    unsafe { core::ptr::drop_in_place(second_at.as_ptr()) };
    assert_eq!(dropped.get(), 1, "CONTROL: the row's owner drops it");
}

/// A try that was answered nothing is kept told by what the one before it was answered, at that one's
/// endpoint, while why the endpoint could not be used and what its own record counts stay its own; one
/// that was answered is told by its own answer, and nothing is told of a link that was up before.
/// Turned red by a timeout kept over an answer (`FaceUp::keep_after`), or by an answer kept over a later
/// one.
#[cfg(feature = "call-cause")]
#[test]
fn a_try_answered_nothing_is_kept_with_the_answer_before_it() {
    use crate::link::LinkCauseKind;
    use crate::transport_refusal::{HandshakeLoss, LinkOpenError};

    let full = LinkCause::new(LinkCauseKind::PeerFull, 3);
    let unanswered = LinkCause::new(LinkCauseKind::Timeout, 0);
    let refused = LinkCause::new(LinkCauseKind::Refused, 0);
    let ended = Refusal::HandshakeEnded(HandshakeLoss::LinkLost);
    let kept = |up: &FaceUp| match up.refusal.as_ref() {
        Some(TransportRefusal::Unreachable(kept)) => {
            (kept.endpoint, kept.why, kept.cause, kept.slot)
        }
        other => panic!("a refusal of a dial is kept: {other:?}"),
    };
    let (first, second) = (EndpointAt::Dial(0), EndpointAt::Dial(1));
    let mut up = FaceUp::default();
    up.keep(first, Refusal::NoAnswerInTime);
    assert_eq!(
        kept(&up),
        (first, Refusal::NoAnswerInTime, unanswered, first.slot())
    );
    up.keep_ended(first, ended, full);
    assert_eq!(kept(&up), (first, ended, full, first.slot()));
    up.keep(second, Refusal::NoAnswerInTime);
    assert_eq!(
        kept(&up),
        (second, Refusal::NoAnswerInTime, full, first.slot())
    );
    assert_eq!(up.uncounted, unanswered.to_bits(), "its own record's");
    let unheard = Refusal::HandshakeEnded(HandshakeLoss::Unanswered);
    up.keep_ended(second, unheard, unanswered);
    assert_eq!(kept(&up), (second, unheard, full, first.slot()));
    let link = Refusal::Link(LinkOpenError::Refused);
    up.keep(second, link);
    assert_eq!(kept(&up), (second, link, refused, second.slot()));

    let mut went = FaceUp::default();
    went.keep(first, Refusal::LinkLost);
    went.keep(first, Refusal::NoAnswerInTime);
    assert_eq!(
        kept(&went),
        (first, Refusal::NoAnswerInTime, unanswered, first.slot())
    );
}
