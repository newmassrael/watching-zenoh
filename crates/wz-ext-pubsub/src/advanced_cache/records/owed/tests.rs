// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

use wz_session_core::time_range::core_float;

use super::super::super::TimeGrammar;
use super::super::tests::Span as Memory;
use super::super::QUEUE_BYTES;
use super::*;

/// The block of the arena one answer owed takes.
const OWED: usize = (GRANULE + size_of::<Owed<TimeGrammar>>()).next_multiple_of(GRANULE);

const fn row(rid: u32) -> QueryRow {
    QueryRow { generation: 5, rid }
}

/// What is left of an answer to a query of `_sn=<sn>..` and of the last second at 100.
fn left(sn: u32, next: u32, end: u32) -> AnswerLeft<TimeGrammar> {
    AnswerLeft {
        span: Span { next, end },
        asked: Asked {
            sn: Some((Some(sn), None)),
            time: TimeGrammar(core_float).read("[now(-1s)..]", 100 << 32),
            since: 0,
        },
    }
}

/// Where the answer to the query `rid` stands, and the first number it asked for; `None` where the
/// queue owes it nothing.
fn stands(queue: &RecordQueue, table: &CacheTable, rid: u32) -> Option<(u32, u32, Option<u32>)> {
    let id = queue.owed_to(table, row(rid))?;
    // SAFETY: the block just found; every one here is written for this filter.
    let (asked, span) = unsafe { queue.left_in::<TimeGrammar>(table, id) };
    let time = asked.time.as_ref().expect("the range asked");
    assert!(TimeGrammar::contains(time, 100 << 32) && !TimeGrammar::contains(time, 98 << 32));
    Some((span.next, span.end, asked.sn.and_then(|(from, _)| from)))
}

/// Each answer owed is found by its query alone, holds what was asked and where it stands, and moves one
/// place nearer the oldest as a sample goes, never below it. Turned red by a block read as another's, or
/// a place that passes under the oldest.
#[test]
fn each_answer_owed_is_kept_by_its_query() {
    let mut memory = Memory::new(1024);
    let mut table = memory.table();
    let queue = RecordQueue::declare(&mut table, 4).expect("a free block");
    for (rid, next, end) in [(1, 0, 3), (2, 2, 3), (3, 1, 1)] {
        assert!(queue.owe(&mut table, row(rid), left(10 * rid, next, end)));
    }
    let all = |table: &CacheTable| [1, 2, 3, 4].map(|rid| stands(&queue, table, rid));
    assert_eq!(
        all(&table),
        [
            Some((0, 3, Some(10))),
            Some((2, 3, Some(20))),
            Some((1, 1, Some(30))),
            None
        ]
    );
    let second = queue.owed_to(&table, row(2)).expect("owed");
    queue.leave_at(&mut table, second, Span { next: 3, end: 3 });
    queue.owes_one_less(&mut table);
    assert_eq!(
        all(&table),
        [
            Some((0, 2, Some(10))),
            Some((2, 2, Some(20))),
            Some((0, 0, Some(30))),
            None
        ]
    );
}

/// An answer owed whose block lies in a subscriber's place stands as it did once the subscriber has the
/// place, among those owed before and after it. Turned red by a place given up with an answer in it, or
/// by one moved off its queue's chain.
#[test]
fn an_answer_owed_outlives_the_place_it_was_kept_in() {
    use super::super::super::tests::borrowed::Session;
    let session = Session::of(1, 1024);
    let memory = session.memory.get();
    let queue = memory
        .with_table(|table| RecordQueue::declare(table, 4).expect("a free block"))
        .expect("an arena");
    let mut rids = 0..;
    let owe = |rid: u32| {
        memory.with_table(|table| {
            assert!(queue.owe(table, row(rid), left(rid, rid, rid)));
            table.is_borrowing()
        })
    };
    while owe(rids.next().expect("a number")) == Some(false) {}
    // The first that lies in the place goes, so the arena's own bytes have room for the next.
    let last = rids.start - 1;
    memory.with_table(|table| {
        assert!(queue.owes_no_more(table, row(0)) && queue.owes_no_more(table, row(1)));
    });
    assert!(memory.hold_place(session.place(0)));
    memory.with_table(|table| {
        assert!(!table.is_borrowing());
        assert_eq!(
            (stands(&queue, table, 0), stands(&queue, table, 1)),
            (None, None)
        );
        for rid in 2..=last {
            assert_eq!(
                stands(&queue, table, rid),
                Some((rid, rid, Some(rid))),
                "{rid}"
            );
        }
    });
}

/// An answer let go of leaves the others linked wherever its block lay among them, and gives the block
/// back; the end of the queue hands out each one left. Turned red by a link that loses what lay past the
/// block, or a block not given back.
#[test]
fn an_answer_let_go_of_gives_its_block_back() {
    for goes in 1..=3 {
        let mut memory = Memory::new(1024);
        let mut table = memory.table();
        let queue = RecordQueue::declare(&mut table, 4).expect("a free block");
        let free = table.free_bytes();
        for rid in 1..=3 {
            assert!(queue.owe(&mut table, row(rid), left(rid, 0, 1)));
        }
        assert_eq!(free - table.free_bytes(), 3 * OWED);
        assert!(queue.owes_no_more(&mut table, row(goes)));
        assert!(!queue.owes_no_more(&mut table, row(goes)), "once");
        assert_eq!(free - table.free_bytes(), 2 * OWED);
        for rid in 1..=3 {
            assert_eq!(stands(&queue, &table, rid).is_some(), rid != goes);
        }
        let mut ended = [(); 3].map(|()| queue.owed_at_end(&mut table).map(|row| row.rid));
        ended.sort_unstable();
        let mut others = [None, Some(goes % 3 + 1), Some((goes + 1) % 3 + 1)];
        others.sort_unstable();
        assert_eq!(ended, others, "{goes} went before the end");
        assert_eq!(table.free_bytes(), free);
    }
}

/// Room come makes each answer owed ready once, one owed since is not ready, and an arena with no block
/// left owes no more and keeps nothing. Turned red by a readiness that is not taken, or a block written
/// past the arena's end.
#[test]
fn room_come_is_for_what_was_owed_then() {
    let mut memory = Memory::of_blocks(QUEUE_BYTES + 2 * OWED);
    let mut table = memory.table();
    let queue = RecordQueue::declare(&mut table, 4).expect("a free block");
    assert_eq!(queue.next_ready(&mut table, true), None, "nothing is owed");
    assert!(queue.owe(&mut table, row(1), left(1, 0, 1)));
    assert_eq!(queue.next_ready(&mut table, false), None);
    assert_eq!(queue.next_ready(&mut table, true), Some(row(1)));
    assert!(queue.owe(&mut table, row(2), left(2, 0, 1)));
    assert_eq!(queue.next_ready(&mut table, false), None);
    assert_eq!(table.free_bytes(), 0);
    assert!(!queue.owe(&mut table, row(3), left(3, 0, 1)));
    assert_eq!(stands(&queue, &table, 3), None);
    let mut ready = [true, false, false].map(|came| queue.next_ready(&mut table, came));
    ready.sort_unstable_by_key(|row| row.map(|row| row.rid));
    assert_eq!(ready, [None, Some(row(1)), Some(row(2))]);
}
