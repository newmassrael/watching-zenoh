// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

use core::ptr::NonNull;

use wz_session_core::sample::{EncodingRef, SampleKind, SourceInfo, SourceRef};
use wz_session_core::session_zid::SessionZid;

use super::*;

thread_local! {
    /// How many times a block's words were read or written on this thread, a [`recount`]'s left out.
    pub(crate) static TOUCHED: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
}

/// The block a sample of one byte under [`stamps`] is admitted to: the head past the arena's word,
/// the stamps a put may come to have, the time's id and the byte.
const BLOCK: usize = block_of(2 + 1);

/// The block a sample is admitted to whose parts, the time's id of another than its source among
/// them, are `parts` bytes: the stamps a put may come to have are counted whole.
pub(crate) const fn block_of(parts: usize) -> usize {
    (TAIL + OWN_STAMPS + parts).next_multiple_of(GRANULE)
}

/// Memory on a granule, for an arena of `blocks` bytes past its control, none of it zero, as an
/// arena's holder promises nothing of what its span held.
pub(crate) struct Span(Vec<u128>);

impl Span {
    pub(crate) fn new(bytes: usize) -> Self {
        let dirty = u128::from_ne_bytes([0xA5; 16]);
        Self(vec![dirty; bytes.div_ceil(size_of::<u128>())])
    }

    /// The span of an arena whose blocks are `blocks` bytes.
    pub(crate) fn of_blocks(blocks: usize) -> Self {
        Self::new(bytes_of_blocks(blocks))
    }

    /// The arena over the span, which the caller keeps while it lives.
    pub(crate) fn table(&mut self) -> CacheTable {
        let base = NonNull::new(self.0.as_mut_ptr().cast::<u8>()).expect("a vector's buffer");
        // SAFETY: the span is used by nothing else while the arena lives.
        unsafe { CacheTable::over(base, self.0.len() * size_of::<u128>()) }
            .expect("room for blocks")
    }
}

/// The bytes of a span on a granule whose arena has `blocks` bytes of blocks and no more.
pub(crate) fn bytes_of_blocks(blocks: usize) -> usize {
    let mut bytes = blocks;
    while bytes < CacheTable::control_bytes(bytes) + blocks {
        bytes += GRANULE;
    }
    bytes
}

/// The bytes of a span on [`SPAN_ALIGN`], wherever on it, whose arena holds `count` records of
/// `sample` and not one more.
#[cfg(all(feature = "advanced-recovery", feature = "engine-host"))]
pub(crate) fn bytes_of_records(count: usize, sample: &SampleRef<'_>) -> usize {
    bytes_of_blocks(count * block_holding(sample)) + GRANULE - SPAN_ALIGN
}

/// The block a record of `sample` alone takes, no stamp counted it does not have.
#[cfg(feature = "advanced-recovery")]
pub(crate) fn block_holding(sample: &SampleRef<'_>) -> usize {
    let record = Record::bytes(sample, 0).expect("a short sample");
    record.next_multiple_of(GRANULE).max(LEAST_BLOCK)
}

/// A Put of `payload` with nothing beside it.
fn put(payload: &[u8]) -> SampleBody<'_> {
    SampleBody {
        keyexpr: "demo/a",
        payload,
        kind: SampleKind::Put,
        encoding: None,
        attachment: None,
        other_zid: 0,
        #[cfg(feature = "transport-shm")]
        shared: None,
    }
}

/// The stamps of the sample numbered `sn`, its time under another's id than its source's.
fn stamps(sn: u32) -> (SourceInfo, TimestampHint) {
    (
        SourceInfo::new(&[1, 2, 3], 7, sn),
        TimestampHint::new(1_000 + u64::from(sn), &[9, 8]).expect("a short id"),
    )
}

/// Admit and keep `body` as the sample numbered `sn`, its time under another's id.
fn keep(
    queue: &RecordQueue,
    table: &mut CacheTable,
    body: SampleBody<'_>,
    sn: u32,
    overflow: Overflow,
) -> Result<(), PublishError> {
    let (source, time) = stamps(sn);
    let body = SampleBody {
        other_zid: time.zid_prefix().len(),
        ..body
    };
    let reserved = queue.admit(table, &body, overflow)?;
    queue.keep(table, reserved, &body, Some(source.view()), &time);
    Ok(())
}

/// Call `each` with every sample `queue` keeps, oldest first.
fn samples(queue: &RecordQueue, table: &CacheTable, mut each: impl FnMut(SampleRef<'_>)) {
    // SAFETY: the records the queue keeps, while the arena is borrowed.
    queue.each_at(table, &mut |record| each(unsafe { Record::view(record) }));
}

/// Move every sample of `table` together, however many: whether any moved.
pub(crate) fn gather(table: &mut CacheTable) -> bool {
    let mut any = false;
    let all = || Effort {
        moves: usize::MAX,
        bytes: usize::MAX,
        reads: usize::MAX,
        goes: 0,
    };
    while join_free(table, usize::MAX, &mut all()) {
        any = true;
    }
    any
}

/// The numbers of the samples `queue` keeps, oldest first.
fn numbers(queue: &RecordQueue, table: &CacheTable) -> Vec<u32> {
    let mut sns = Vec::new();
    samples(queue, table, |sample| {
        sns.push(sample.source_info.map_or(u32::MAX, SourceRef::sn));
    });
    sns
}

/// One cache that keeps putting into a full arena lets its own oldest go and never another
/// cache's. Turned red by an eviction that lets go of a sample of another queue.
#[test]
fn a_cache_filling_the_arena_leaves_another_caches_samples_standing() {
    let mut span = Span::of_blocks(2 * QUEUE_BYTES + 8 * BLOCK);
    let mut table = span.table();
    let busy = RecordQueue::declare(&mut table, 100).expect("a free block");
    let quiet = RecordQueue::declare(&mut table, 100).expect("a free block");
    for sn in 0..2 {
        keep(&quiet, &mut table, put(b"q"), sn, Overflow::EvictOldest).expect("room");
    }
    for sn in 0..20 {
        keep(&busy, &mut table, put(b"b"), sn, Overflow::EvictOldest).expect("its own room");
    }
    assert_eq!(
        numbers(&quiet, &table),
        [0, 1],
        "the quiet cache keeps both"
    );
    assert_eq!(numbers(&busy, &table), [14, 15, 16, 17, 18, 19]);
    assert_eq!(table.free_bytes(), 0);
}

/// Of caches that put in turn, those whose samples all fit their share keep every one, whatever the
/// others put, and those put more keep their newest without a hole, each no less than its share. Turned
/// red by a cache that finds no room beside others that filled the arena, by one that loses a sample
/// within its share, or by a room taken from a sample that is not its cache's oldest.
#[test]
fn caches_within_their_share_keep_all_whatever_the_others_put() {
    const PUTS: u32 = 600;
    let sizes = [41_944, 41_944, 1_000, 100];
    let mut span = Span::new(4 << 20);
    let mut table = span.table();
    let queues = sizes.map(|_| RecordQueue::declare(&mut table, 600).expect("a free block"));
    let share = table.free_bytes() / sizes.len();
    for sn in 0..PUTS {
        for (queue, size) in queues.iter().zip(sizes) {
            keep(
                queue,
                &mut table,
                put(&vec![5; size]),
                sn,
                Overflow::EvictOldest,
            )
            .expect("a sample far below a share is kept");
        }
    }
    for (queue, size) in queues.iter().zip(sizes) {
        let block = block_of(2 + size);
        let kept = numbers(queue, &table);
        let newest: Vec<u32> = (PUTS - kept.len() as u32..PUTS).collect();
        assert_eq!(kept, newest, "{size} bytes: the newest without a hole");
        if PUTS as usize * block <= share {
            assert_eq!(kept.len(), PUTS as usize, "{size} bytes: within its share");
        } else {
            assert!((kept.len() + 1) * block > share, "{size} bytes: its share");
        }
    }
    let borrowed: usize = queues.iter().map(|queue| queue.len(&table)).take(2).sum();
    assert!(
        borrowed * block_of(2 + 41_944) > 2 * share,
        "what others leave"
    );
}

/// Caches within their share keep every sample where the bytes free lie in no one block: the samples
/// are moved together for a put longer than any hole, none let go of. Turned red by a cache that
/// lets go of its own there.
#[test]
fn a_cache_within_its_share_lets_none_go_for_holes_that_lie_apart() {
    let mut span = Span::of_blocks(3 * QUEUE_BYTES + 9 * BLOCK);
    let mut table = span.table();
    let evict = Overflow::EvictOldest;
    let [own, other, third] =
        [(); 3].map(|()| RecordQueue::declare(&mut table, 10).expect("a free block"));
    keep(&own, &mut table, put(b"o"), 0, evict).expect("room");
    for sn in 0..3 {
        keep(&other, &mut table, put(b"x"), sn, evict).expect("room");
        keep(&third, &mut table, put(b"y"), sn, evict).expect("room");
    }
    keep(&other, &mut table, put(b"x"), 3, evict).expect("room");
    for _ in 0..2 {
        assert!(other.evict_oldest(&mut table));
    }
    assert_eq!(table.free_bytes(), 3 * BLOCK, "CONTROL: a block each");
    let long = vec![7; 2 * BLOCK - TAIL - OWN_STAMPS - 2];
    keep(&own, &mut table, put(&long), 1, evict).expect("two blocks, its share");
    keep(&other, &mut table, put(b"x"), 4, evict).expect("one block, its share");
    assert_eq!(numbers(&own, &table), [0, 1]);
    assert_eq!(numbers(&other, &table), [2, 3, 4]);
    assert_eq!(numbers(&third, &table), [0, 1, 2]);
}

/// Declaring and retracting caches between two that stay, keeping and withdrawing in each, leaves
/// the arena as it was every time. Turned red by a retraction or a withdrawal that does not give
/// its blocks back.
#[test]
fn declaring_and_retracting_between_two_that_stay_gives_every_block_back() {
    let mut span = Span::new(1024);
    let mut table = span.table();
    let first = RecordQueue::declare(&mut table, 4).expect("a free block");
    keep(&first, &mut table, put(b"1"), 0, Overflow::EvictOldest).expect("room");
    let free = table.free_bytes();
    for round in 0..50 {
        let passing = RecordQueue::declare(&mut table, 3).expect("a free block");
        for sn in 0..3 {
            let body = put(&[7; 40]);
            keep(&passing, &mut table, body, sn, Overflow::EvictOldest).expect("room");
        }
        let reserved = passing
            .admit(&mut table, &put(b"never sent"), Overflow::EvictOldest)
            .expect("room");
        passing.withdraw(&mut table, reserved);
        passing.retract(&mut table);
        assert_eq!(table.free_bytes(), free, "round {round}");
    }
    let last = RecordQueue::declare(&mut table, 4).expect("a free block");
    keep(&last, &mut table, put(b"2"), 0, Overflow::EvictOldest).expect("room");
    assert_eq!(numbers(&first, &table), [0]);
}

/// A sample takes the bytes it has and its stamps alone, in whole granules: no word for a part it
/// lacks, and none for the id of a time its own source stamped. Turned red by a field laid where
/// the sample has none, or an admission counted short of the record its put keeps.
#[test]
fn a_sample_takes_the_bytes_it_has() {
    let mut span = Span::new(4096);
    let mut table = span.table();
    let queue = RecordQueue::declare(&mut table, 100).expect("a free block");
    let source = SourceInfo::new(&[1, 2, 3], 7, 0);
    let own = TimestampHint::new(5, &[1, 2, 3]).expect("a short id");
    let encoding = |schema| EncodingRef {
        packed_id: 5,
        schema,
    };
    for (body, parts) in [
        (put(b""), 0),
        (put(&[3; 100]), 100),
        (
            SampleBody {
                encoding: Some(encoding(None)),
                ..put(b"ab")
            },
            4 + 2,
        ),
        (
            SampleBody {
                encoding: Some(encoding(Some(b"schema"))),
                attachment: Some(b"att"),
                ..put(b"ab")
            },
            3 * 4 + 6 + 3 + 2,
        ),
    ] {
        let free = table.free_bytes();
        let reserved = queue
            .admit(&mut table, &body, Overflow::RefuseNew)
            .expect("room");
        let bytes = block_of(parts);
        assert_eq!(free - table.free_bytes(), bytes, "{parts} bytes of parts");
        queue.keep(&mut table, reserved, &body, Some(source.view()), &own);
        assert_eq!(free - table.free_bytes(), bytes, "kept in its admission");
    }
    assert_eq!(queue.len(&table), 4, "each kept");
}

/// The block an admission took stays the put's until it keeps or withdraws it: another cache's
/// admission does not take it. Turned red by an admission that reserves nothing.
#[test]
fn the_room_an_admission_took_is_held_for_its_put() {
    let payload = [5; 200];
    let long = block_of(2 + payload.len());
    let mut span = Span::of_blocks(2 * QUEUE_BYTES + long);
    let mut table = span.table();
    let first = RecordQueue::declare(&mut table, 10).expect("a free block");
    let second = RecordQueue::declare(&mut table, 10).expect("a free block");
    let body = SampleBody {
        other_zid: 2,
        ..put(&payload)
    };
    let reserved = first
        .admit(&mut table, &body, Overflow::EvictOldest)
        .expect("a free block");
    assert_eq!(table.free_bytes(), 0);
    assert_eq!(
        second.admit(&mut table, &put(b"x"), Overflow::EvictOldest),
        Err(PublishError::ExceedsCacheRoom),
        "the second cache has nothing of its own to let go"
    );
    let (source, time) = stamps(4);
    first.keep(&mut table, reserved, &body, Some(source.view()), &time);
    assert_eq!(numbers(&first, &table), [4]);
    assert!(numbers(&second, &table).is_empty());
}

/// A put whose cache cannot make room from its own samples is refused before anything goes, for
/// its own samples' bytes fall short, and a cache that refuses new samples refuses when the arena
/// is short, letting none go. Turned red by an eviction made before the refusal is known, or
/// another cache's sample counted among the room.
#[test]
fn a_refused_put_lets_nothing_go() {
    let mut span = Span::of_blocks(2 * QUEUE_BYTES + 4 * BLOCK);
    let mut table = span.table();
    let other = RecordQueue::declare(&mut table, 10).expect("a free block");
    let queue = RecordQueue::declare(&mut table, 10).expect("a free block");
    let evict = Overflow::EvictOldest;
    for (cache, sn) in [(&queue, 0), (&other, 9), (&queue, 1), (&queue, 2)] {
        keep(cache, &mut table, put(b"k"), sn, evict).expect("room");
    }
    assert_eq!(table.free_bytes(), 0);
    let fitting = |blocks: usize| vec![1; blocks * BLOCK - TAIL - OWN_STAMPS];
    assert_eq!(
        queue.admit(&mut table, &put(&fitting(4)), evict),
        Err(PublishError::ExceedsCacheRoom),
        "three of its own, and another cache's sample"
    );
    assert_eq!(numbers(&queue, &table), [0, 1, 2]);
    assert_eq!(
        queue.admit(&mut table, &put(b"k"), Overflow::RefuseNew),
        Err(PublishError::ExceedsCacheRoom),
        "no block free, and a cache that refuses lets none go"
    );
    assert_eq!(numbers(&queue, &table), [0, 1, 2]);
    assert_eq!(numbers(&other, &table), [9]);
    let reserved = queue
        .admit(&mut table, &put(&fitting(2)), evict)
        .expect("its oldest two, the other cache's between them");
    assert_eq!(numbers(&queue, &table), [2], "no more than it needs");
    queue.withdraw(&mut table, reserved);
    assert_eq!(numbers(&other, &table), [9]);
}

/// Where a cache's bytes are enough but another's samples lie between them, those are moved
/// together, each still its own cache's in its order with what it held, and a cache that refuses
/// new samples is admitted to holes the same way; a block an admitted put took stays where it
/// lies. Turned red by a refusal while the bytes are there, a moved sample still named where it
/// lay (its neighbour's link, or its queue's first or last), or a block moved from under its put.
#[test]
fn samples_between_a_caches_own_are_moved_for_its_put() {
    let mut span = Span::of_blocks(3 * QUEUE_BYTES + 7 * BLOCK);
    let mut table = span.table();
    let evict = Overflow::EvictOldest;
    let [own, other, third] =
        [(); 3].map(|()| RecordQueue::declare(&mut table, 10).expect("a free block"));
    for sn in 0..3 {
        keep(&own, &mut table, put(&[sn as u8]), sn, evict).expect("room");
        keep(&other, &mut table, put(&[sn as u8]), 10 + sn, evict).expect("room");
    }
    let fitting = |blocks: usize| vec![0xA5; blocks * BLOCK - TAIL - OWN_STAMPS - 2];
    let others = |table: &CacheTable| {
        let mut kept = Vec::new();
        samples(&other, table, |sample| {
            kept.push((
                sample.source_info.map(SourceRef::sn),
                sample.payload.to_vec(),
            ));
        });
        kept
    };
    let before = others(&table);
    keep(&own, &mut table, put(&fitting(4)), 3, evict).expect("its three and the free one");
    assert_eq!(numbers(&own, &table), [3]);
    assert_eq!(others(&table), before);
    assert_eq!(table.free_bytes(), 0);

    keep(&own, &mut table, put(b"a"), 4, evict).expect("its own room");
    keep(&own, &mut table, put(b"b"), 5, evict).expect("room");
    other.evict_oldest(&mut table);
    assert_eq!(numbers(&other, &table), [11, 12]);
    let held = third
        .admit(&mut table, &put(b"held"), Overflow::RefuseNew)
        .expect("room");
    let held_at = at(table.area(), held.record);
    own.retract(&mut table);
    let free = table.free_bytes();
    let whole = vec![0; free - TAIL - OWN_STAMPS];
    assert_eq!(
        third.admit(&mut table, &put(&whole), Overflow::RefuseNew),
        Err(PublishError::ExceedsCacheRoom),
        "a queue's block and an admitted one lie between"
    );
    gather(&mut table);
    assert_eq!(table.free_bytes(), free);
    let (source, time) = stamps(20);
    let own_id = TimestampHint::new(time.time, &[1, 2, 3]).expect("a short id");
    third.keep(
        &mut table,
        held,
        &put(b"held"),
        Some(source.view()),
        &own_id,
    );
    // SAFETY: the record kept there.
    assert_eq!(unsafe { Record::view(held_at) }.payload, b"held");
    assert_eq!(numbers(&third, &table), [20]);
    keep(&other, &mut table, put(b"z"), 13, evict).expect("room");
    assert_eq!(
        numbers(&other, &table),
        [11, 12, 13],
        "linked past a moved last"
    );
    for queue in [other, third] {
        queue.retract(&mut table);
    }
    assert_eq!(table.free_bytes(), table.area_bytes());
}

/// Whatever the order a run of puts and evictions left the samples of several caches in, gathering
/// them leaves every cache its samples, each in its place in the order with its bytes, no kept
/// sample past a free block, and each queue's end where its next put links. Turned red by a sample
/// named by where it lay, by one named after the sample that names it moved, or by a word of it not
/// given back.
#[test]
fn gathering_leaves_every_cache_its_samples_in_order() {
    let mut seed = 0x2545_F491_4F6C_DD1D_u64;
    let mut next = |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 33) as usize % below
    };
    let refuse = Overflow::RefuseNew;
    let (mut gathered, mut back) = (0, 0);
    for round in 0..300 {
        let mut span = Span::new(8 << 10);
        let mut table = span.table();
        let mut queues = Vec::new();
        let mut held = None;
        for sn in 0..200 {
            if sn % 40 == 0 {
                queues.push(RecordQueue::declare(&mut table, 1_000).expect("a free block"));
            }
            let queue = queues[next(queues.len())];
            if next(5) < 3 {
                let _ = keep(
                    &queue,
                    &mut table,
                    put(&vec![sn as u8; next(300)]),
                    sn,
                    refuse,
                );
            } else {
                queue.evict_oldest(&mut table);
            }
            if sn == 100 {
                let reserved = queue.admit(&mut table, &put(b"held"), refuse);
                held = reserved.ok().map(|reserved| (queue, reserved));
            }
        }
        let kept = |table: &CacheTable| {
            let of = |queue: &RecordQueue| {
                let mut of = Vec::new();
                samples(queue, table, |sample| {
                    of.push((
                        sample.source_info.map(SourceRef::sn),
                        sample.payload.to_vec(),
                    ));
                });
                of
            };
            queues.iter().map(of).collect::<Vec<_>>()
        };
        let (before, free) = (kept(&table), table.free_bytes());
        for queue in &queues {
            let mut last = None;
            queue.each_at(&table, &mut |at| {
                back += usize::from(last.is_some_and(|last| at < last));
                last = Some(at);
            });
        }
        gathered += usize::from(gather(&mut table));
        assert_eq!(kept(&table), before, "round {round}");
        assert_eq!(table.free_bytes(), free, "round {round}");
        let mut past_free = false;
        table.each_block(&mut |block, _, free| {
            // SAFETY: a held block's, the arena's one holder's here.
            let kept = !free && unsafe { shape_at(block).read() } & KEPT != 0;
            assert!(
                !(past_free && kept),
                "round {round}: a hole before a sample"
            );
            past_free = free;
        });
        if let Some((queue, reserved)) = held {
            queue.withdraw(&mut table, reserved);
        }
        for (queue, before) in queues.iter().zip(&before) {
            let added = keep(queue, &mut table, put(b"z"), 999, refuse).is_ok();
            assert_eq!(queue.len(&table), before.len() + usize::from(added));
            assert_eq!(numbers(queue, &table).last() == Some(&999), added);
        }
        for queue in &queues {
            queue.retract(&mut table);
        }
        assert_eq!(table.free_bytes(), table.area_bytes(), "round {round}");
    }
    assert!(gathered > 200 && back > 200, "CONTROL: {gathered}, {back}");
}

/// A cache that refuses new samples is admitted to bytes that lie apart, none let go of. Turned
/// red by a refusal while the bytes are there.
#[test]
fn a_cache_that_refuses_is_admitted_to_holes_gathered() {
    let mut span = Span::of_blocks(2 * QUEUE_BYTES + 6 * BLOCK);
    let mut table = span.table();
    let refuse = Overflow::RefuseNew;
    let stays = RecordQueue::declare(&mut table, 10).expect("a free block");
    let goes = RecordQueue::declare(&mut table, 10).expect("a free block");
    for sn in 0..3 {
        keep(&stays, &mut table, put(&[sn as u8]), sn, refuse).expect("room");
        keep(&goes, &mut table, put(b"g"), sn, refuse).expect("room");
    }
    while goes.evict_oldest(&mut table) {}
    let body = vec![7; 3 * BLOCK - TAIL - OWN_STAMPS - 2];
    keep(&stays, &mut table, put(&body), 3, refuse).expect("three holes of a block each");
    assert_eq!(numbers(&stays, &table), [0, 1, 2, 3]);
    assert_eq!(
        keep(&goes, &mut table, put(b"g"), 4, refuse),
        Err(PublishError::ExceedsCacheRoom)
    );
}

/// A cache that refuses new samples moves no more for one put than its length asks, so one that finds
/// the bytes free in more pieces than that is refused, none let go of; what it joined stays joined, so a
/// put like it is admitted a few later. Turned red by a put that moves until it has room however much
/// that is, or by one refused for good while the bytes are there.
#[test]
fn a_cache_that_refuses_joins_the_bytes_free_a_put_at_a_time() {
    const LONG: usize = 4_000;
    const PAIRS: u32 = 40;
    let long = block_of(2 + LONG);
    let mut span = Span::of_blocks(2 * QUEUE_BYTES + PAIRS as usize * (long + BLOCK));
    let mut table = span.table();
    let refuse = Overflow::RefuseNew;
    let [stays, goes] =
        [(); 2].map(|()| RecordQueue::declare(&mut table, 100).expect("a free block"));
    for sn in 0..PAIRS {
        keep(&stays, &mut table, put(&[sn as u8; LONG]), sn, refuse).expect("room");
        keep(&goes, &mut table, put(b"g"), sn, refuse).expect("room");
    }
    while goes.evict_oldest(&mut table) {}
    assert_eq!(table.free_bytes(), PAIRS as usize * BLOCK, "CONTROL");
    let body = vec![7; 12 * BLOCK - TAIL - OWN_STAMPS - 2];
    let most = Effort::of(12 * BLOCK).bytes;
    assert!(11 * long > most, "CONTROL: more than one put moves");
    let mut refused = 0;
    while keep(&goes, &mut table, put(&body), 0, refuse).is_err() {
        refused += 1;
        assert!(refused <= 11 * long / (most - long), "{refused}");
        assert_eq!(stays.len(&table), PAIRS as usize);
    }
    assert!(refused >= 1);
    let mut sn = 0;
    samples(&stays, &table, |sample| {
        assert_eq!(sample.payload, [sn as u8; LONG]);
        sn += 1;
    });
    assert_eq!((sn, numbers(&goes, &table)), (PAIRS, vec![0]));
}

/// A put whose cache may let others' oldest go lets go of no more than its length asks: where the puts
/// under way lie between all of those, so that none joins another, it is refused, and admitted once
/// they are done. The log is told of the pieces and not of a length it has the bytes for. Turned red by a put
/// that lets everything go for room it does not come to, or by the one told as the other.
#[test]
fn a_put_lets_go_of_no_more_than_its_length_asks_for_room_it_does_not_find() {
    const PAIRS: usize = 600;
    let mut span = Span::of_blocks(3 * QUEUE_BYTES + 2 * PAIRS * BLOCK);
    let mut table = span.table();
    let evict = Overflow::EvictOldest;
    let [fills, holds, own] =
        [(); 3].map(|()| RecordQueue::declare(&mut table, 10_000).expect("a free block"));
    let mut under_way = Vec::new();
    for sn in 0..PAIRS {
        keep(&fills, &mut table, put(b"f"), sn as u32, evict).expect("room");
        under_way.push(holds.admit(&mut table, &put(b"h"), evict).expect("room"));
    }
    assert_eq!(table.free_bytes(), 0, "CONTROL");
    let body = vec![7; 2 * BLOCK - TAIL - OWN_STAMPS - 2];
    let asked = Effort::of(2 * BLOCK).goes;
    assert!(asked < PAIRS / 2, "CONTROL");
    assert_eq!(
        keep(&own, &mut table, put(&body), 0, evict),
        Err(PublishError::ExceedsCacheRoom)
    );
    assert_eq!(fills.len(&table), PAIRS - asked);
    let (most, why) = own.unkept(&table, 2 * BLOCK, false);
    assert!(
        most >= 2 * BLOCK,
        "its length is within what it may have: {most}"
    );
    assert_eq!(why, "its room lies in pieces");
    assert_eq!(own.unkept(&table, most + 1, false), (most, "too long"));
    let taken = "a subscriber took its room back";
    assert_eq!(own.unkept(&table, 2 * BLOCK, true), (most, taken));
    for reserved in under_way {
        holds.withdraw(&mut table, reserved);
    }
    keep(&own, &mut table, put(&body), 1, evict).expect("the puts are done");
    assert_eq!(numbers(&own, &table), [1]);
    assert_eq!(fills.len(&table), PAIRS - asked, "none more goes");
}

/// A cache that refuses new samples counts what it admitted with what it keeps against its depth,
/// and a withdrawal gives the admission back. Turned red by a depth read off the kept samples
/// alone.
#[test]
fn a_cache_that_refuses_counts_its_admissions_against_its_depth() {
    let mut span = Span::new(1024);
    let mut table = span.table();
    let queue = RecordQueue::declare(&mut table, 2).expect("a free block");
    let first = queue
        .admit(&mut table, &put(b"a"), Overflow::RefuseNew)
        .expect("room");
    let second = queue
        .admit(&mut table, &put(b"b"), Overflow::RefuseNew)
        .expect("room");
    assert_eq!(
        queue.admit(&mut table, &put(b"c"), Overflow::RefuseNew),
        Err(PublishError::ExceedsCacheRoom)
    );
    queue.withdraw(&mut table, second);
    let source = stamps(0).0;
    let own = TimestampHint::new(5, &[1, 2, 3]).expect("a short id");
    queue.keep(&mut table, first, &put(b"a"), Some(source.view()), &own);
    keep(&queue, &mut table, put(b"c"), 1, Overflow::RefuseNew).expect("one kept, none admitted");
    assert_eq!(
        keep(&queue, &mut table, put(b"d"), 2, Overflow::RefuseNew),
        Err(PublishError::ExceedsCacheRoom),
        "two kept"
    );
    assert_eq!(numbers(&queue, &table), [0, 1]);
}

/// Past its depth a cache lets its own oldest go as it keeps the newest, and a Del is kept as a
/// Del. Turned red by a depth that is not held, or a kind read back as the other.
#[test]
fn past_its_depth_a_cache_lets_its_own_oldest_go() {
    let mut span = Span::new(1024);
    let mut table = span.table();
    let free = table.free_bytes();
    let queue = RecordQueue::declare(&mut table, 2).expect("a free block");
    for sn in 0..3 {
        keep(&queue, &mut table, put(b"p"), sn, Overflow::EvictOldest).expect("room");
    }
    let del = SampleBody {
        kind: SampleKind::Del,
        ..put(b"")
    };
    keep(&queue, &mut table, del, 3, Overflow::EvictOldest).expect("room");
    assert_eq!(numbers(&queue, &table), [2, 3]);
    let mut kinds = Vec::new();
    samples(&queue, &table, |sample| kinds.push(sample.kind));
    assert_eq!(kinds, [SampleKind::Put, SampleKind::Del]);
    queue.retract(&mut table);
    assert_eq!(table.free_bytes(), free, "every block back");
}

/// A put stamped with a longer id than it was admitted with is not kept, and its room goes back: a
/// whole id beside the longest source is past a block its sample fills. Turned red by a
/// record written past its block.
#[test]
fn a_sample_longer_than_its_admission_is_not_kept() {
    let mut span = Span::new(1024);
    let mut table = span.table();
    let queue = RecordQueue::declare(&mut table, 4).expect("a free block");
    let free = table.free_bytes();
    // The longest payload its block has room for, so no byte of it is left by rounding.
    let payload = [1; 3 * GRANULE];
    let mut taken = |len: usize| {
        let reserved = queue
            .admit(&mut table, &put(&payload[..len]), Overflow::RefuseNew)
            .expect("room");
        let taken = free - table.free_bytes();
        queue.withdraw(&mut table, reserved);
        taken
    };
    let block = taken(2 * GRANULE);
    let len = (2 * GRANULE..payload.len())
        .rev()
        .find(|&len| taken(len) == block)
        .expect("one length at least");
    let body = put(&payload[..len]);
    let reserved = queue
        .admit(&mut table, &body, Overflow::RefuseNew)
        .expect("room");
    let source = SourceInfo::new(&[1; ZID_BYTES], u32::MAX, u32::MAX);
    let time = TimestampHint::new(5, &[9; ZID_BYTES]).expect("an id");
    queue.keep(&mut table, reserved, &body, Some(source.view()), &time);
    assert_eq!((queue.len(&table), table.free_bytes()), (0, free));
}

/// What a record is read back as: every part of a sample, copied out.
#[derive(Debug, PartialEq)]
struct Parts {
    key: String,
    kind: SampleKind,
    best_effort: bool,
    qos: Option<u8>,
    encoding: Option<(u32, Option<Vec<u8>>)>,
    payload: Vec<u8>,
    attachment: Option<Vec<u8>>,
    source: Option<SourceInfo>,
    time: Option<(u64, Vec<u8>)>,
    link_peer: Option<SessionZid>,
}

impl Parts {
    fn of(sample: &SampleRef<'_>) -> Self {
        Self {
            key: sample.keyexpr.into(),
            kind: sample.kind,
            best_effort: matches!(sample.reliability, Reliability::BestEffort),
            qos: sample.qos.map(|qos| qos.raw),
            encoding: sample
                .encoding
                .map(|(id, schema)| (id, schema.map(<[u8]>::to_vec))),
            payload: sample.payload.to_vec(),
            attachment: sample.attachment.map(<[u8]>::to_vec),
            source: sample.source_info.map(SourceRef::to_info),
            time: sample.timestamp.map(|(time, zid)| (time, zid.to_vec())),
            link_peer: sample.stated_link_peer(),
        }
    }
}

/// A record is read back as the sample it was written of, each part alone there or absent, an
/// empty one told from none, whatever is there beside it, in as many bytes as it was counted: in one
/// fewer it is not written. The node of its link is one of its parts in a build whose samples carry
/// one, and none of a build whose do not. Turned red by a part read from another's place, a flag shared by two, an
/// empty attachment read as none, or a count that is not the sum of what is laid.
#[test]
fn a_record_is_read_back_as_its_sample() {
    let source = SourceInfo::new(&[1, 2, 3], 7, 42);
    let longest = SourceInfo::new(&[6; 16], u32::MAX, u32::MAX);
    let mut written = 0;
    for key in ["", "demo/a"] {
        for (kind, reliability) in [
            (SampleKind::Put, Reliability::Reliable),
            (SampleKind::Del, Reliability::BestEffort),
        ] {
            for source_info in [None, Some(source.view()), Some(longest.view())] {
                for timestamp in [
                    None,
                    Some((u64::MAX - 1, &[1u8, 2, 3][..])),
                    Some((9, &[6; 16][..])),
                    Some((0, &[][..])),
                ] {
                    for encoding in [
                        None,
                        Some((0, None)),
                        Some((u32::MAX, Some(&b""[..]))),
                        Some((5, Some(&b"schema"[..]))),
                    ] {
                        for attachment in [None, Some(&b""[..]), Some(&b"attached"[..])] {
                            for (payload, link_peer) in [
                                (&b""[..], None),
                                (&[0xA5; 33], None),
                                (&[0xA5; 33], Some(SessionZid::from([1, 2, 3]))),
                                (&[0xA5; 33], Some(SessionZid::from([6; 16]))),
                            ] {
                                let sample = SampleRef {
                                    source_info,
                                    timestamp,
                                    encoding,
                                    attachment,
                                    qos: (written % 2 == 0).then(|| QosLevel::from_raw(0x2D)),
                                    ..SampleRef::new(key, payload, kind, reliability)
                                }
                                .stating_link_peer(link_peer);
                                let bytes = Record::bytes(&sample, 0).expect("a short sample");
                                let block = bytes.next_multiple_of(GRANULE);
                                let mut at = vec![0xEEEE_EEEE_EEEE_EEEEu64; block / 8 + 1];
                                let record = NonNull::new(at.as_mut_ptr().cast::<Record>())
                                    .expect("a vector's buffer");
                                // SAFETY: the vector is as long as the record and on its alignment.
                                let read = unsafe {
                                    Record::lay_apart(record, block);
                                    assert!(!Record::write(record, bytes - 1, &sample, 0));
                                    assert_eq!(shape_at(record.cast()).read(), 0xEEEE_EEEE);
                                    assert!(Record::write(record, bytes, &sample, 0));
                                    Parts::of(&Record::view(record))
                                };
                                assert_eq!(read, Parts::of(&sample));
                                // SAFETY: as above.
                                let word = unsafe { Record::block(record) };
                                assert_eq!(word, block, "the arena's word is left as it lies");
                                let spare =
                                    at.iter().flat_map(|word| word.to_ne_bytes()).skip(bytes);
                                assert!(
                                    spare.into_iter().all(|byte| byte == 0xEE),
                                    "nothing past it"
                                );
                                #[cfg(feature = "advanced-recovery")]
                                assert_eq!(
                                    // SAFETY: the record written above.
                                    unsafe { Record::keys(record) },
                                    (
                                        source_info.map_or(0, SourceRef::sn),
                                        timestamp.map_or(0, |(time, _)| time)
                                    )
                                );
                                written += 1;
                            }
                        }
                    }
                }
            }
        }
    }
    assert_eq!(written, 2 * 2 * 3 * 4 * 4 * 3 * 4, "every case");
}

/// A record says every source it is written of, on both sides of each number that takes a byte
/// more, and lays it in fewer bytes than the source's body behind a byte of its length is, so a
/// record of its sample's own bytes is no longer for a short number than the wire is. Turned red by
/// a number laid whole, or by one read in the bytes of the other.
#[test]
fn a_record_lays_a_source_in_the_bytes_its_numbers_need() {
    const NUMBERS: [u32; 9] = [
        0,
        0x7F,
        0xFF,
        0x100,
        0xFFFF,
        0x1_0000,
        0xFF_FFFF,
        0x100_0000,
        u32::MAX,
    ];
    let vle = |number: u32| (u32::BITS - number.leading_zeros()).max(1).div_ceil(7) as usize;
    let bare = SampleRef::new("", &[], SampleKind::Put, Reliability::Reliable);
    let head = Record::bytes(&bare, 0).expect("a short sample");
    for zid in [&[1][..], &[7; ZID_BYTES][..]] {
        for eid in NUMBERS {
            for sn in NUMBERS {
                let source = SourceInfo::new(zid, eid, sn);
                let sample = SampleRef {
                    source_info: Some(source.view()),
                    ..SampleRef::new("", &[], SampleKind::Put, Reliability::Reliable)
                };
                let bytes = Record::bytes(&sample, 0).expect("a short sample");
                assert!(bytes - head <= SOURCE_BYTES);
                assert!(bytes - head < 1 + 1 + zid.len() + vle(eid) + vle(sn));
                let block = bytes.next_multiple_of(GRANULE);
                let mut at = vec![0u64; block / 8];
                let record =
                    NonNull::new(at.as_mut_ptr().cast::<Record>()).expect("a vector's buffer");
                // SAFETY: the vector is as long as the record and on its alignment.
                let read = unsafe {
                    Record::lay_apart(record, block);
                    assert!(Record::write(record, bytes, &sample, 0));
                    Record::view(record).source_info.map(SourceRef::to_info)
                };
                assert_eq!(read, Some(source));
            }
        }
    }
}

/// A record says how long its payload is whatever its block has past it: nothing, as much as its head's
/// word counts, and more, on both sides of that. Turned red by a length read of the block alone, or a
/// count past the word's that is not laid or not looked for.
#[test]
fn a_record_reads_its_payload_whatever_its_block_leaves() {
    for len in 0..=2 * GRANULE {
        let payload = vec![0x5A; len];
        let sample = SampleRef {
            attachment: Some(b"beside"),
            ..SampleRef::new("k", &payload, SampleKind::Put, Reliability::Reliable)
        };
        let bytes = Record::bytes(&sample, 0).expect("a short sample");
        for more in 0..6 {
            let block = bytes.next_multiple_of(GRANULE) + more * GRANULE;
            let mut at = vec![0xEEEE_EEEE_EEEE_EEEEu64; block / 8];
            let record = NonNull::new(at.as_mut_ptr().cast::<Record>()).expect("a buffer");
            // SAFETY: the vector is as long as the block and on its alignment.
            unsafe {
                Record::lay_apart(record, block);
                assert!(Record::write(record, block, &sample, 0));
                assert_eq!(Record::left(record, block) as usize, block - bytes);
                assert_eq!(Parts::of(&Record::view(record)), Parts::of(&sample));
            }
        }
    }
}

/// A queue is declared only in a block of its own, which its retraction gives back. Turned red by a
/// declaration that takes nothing, or one refused while a block is free.
#[test]
fn a_declaration_needs_a_free_block() {
    let mut span = Span::of_blocks(2 * QUEUE_BYTES);
    let mut table = span.table();
    let one = RecordQueue::declare(&mut table, 1).expect("a free block");
    let _two = RecordQueue::declare(&mut table, 1).expect("a free block");
    assert_eq!(RecordQueue::declare(&mut table, 1), None, "no block free");
    one.retract(&mut table);
    assert!(RecordQueue::declare(&mut table, 1).is_some());
}

/// A span of the bytes a program is told holds as many samples of that many bytes as it asked for,
/// whatever each has beside them, wherever the span starts on its alignment. Turned red by a head
/// counted short, or an arena's control not counted.
#[test]
fn a_span_of_the_bytes_told_holds_the_samples_it_was_told_for() {
    let source = SourceInfo::new(&[6; 16], 1, 1);
    let schema = [2; 10];
    for (queues, records, payload) in [
        (1, 1, 0),
        (1, 3, 1),
        (1, 16, 15),
        (1, 8, 100),
        (1, 2, 3000),
        (1, 200, 77),
    ] {
        let bytes = span_bytes(queues, records, schema.len() + payload + 3).expect("a short span");
        for skip in [0, SPAN_ALIGN] {
            let mut memory = vec![0u128; bytes.div_ceil(16) + 1];
            let at = NonNull::new(memory.as_mut_ptr().cast::<u8>()).expect("a vector's buffer");
            // SAFETY: the vector holds the span past `skip`, used by the arena alone.
            let table = unsafe { lent_table(NonNull::slice_from_raw_parts(at.add(skip), bytes)) };
            let mut table = table.expect("room for its blocks");
            let queue = RecordQueue::declare(&mut table, records).expect("a free block");
            let payload = vec![1; payload];
            let body = SampleBody {
                encoding: Some(EncodingRef {
                    packed_id: 5,
                    schema: Some(&schema),
                }),
                attachment: Some(&[3; 3]),
                other_zid: ZID_BYTES,
                ..put(&payload)
            };
            let time = TimestampHint::new(5, &[9; ZID_BYTES]).expect("an id");
            for k in 0..records {
                let reserved = queue
                    .admit(&mut table, &body, Overflow::RefuseNew)
                    .unwrap_or_else(|_| panic!("sample {k} of {records}"));
                queue.keep(&mut table, reserved, &body, Some(source.view()), &time);
            }
            assert_eq!(queue.len(&table), records);
        }
    }
    assert_eq!(
        span_bytes(1, 2, usize::MAX / 2),
        None,
        "past the address space"
    );
}

/// A program's span off its alignment, or with no room for one block, makes no arena. Turned red
/// by a record laid off its alignment.
#[test]
fn a_span_off_its_alignment_or_too_short_makes_no_arena() {
    let mut memory = [0u128; 64];
    let at = NonNull::from(&mut memory).cast::<u8>();
    // SAFETY: the memory holds each span, used by nothing else.
    let of = |skip: usize, bytes: usize| unsafe {
        lent_table(NonNull::slice_from_raw_parts(at.add(skip), bytes)).is_some()
    };
    assert!(of(0, 1024) && of(8, 1016));
    assert!(!of(4, 1016) && !of(1, 1016));
    assert!(!of(0, 0) && !of(0, LEAST_BLOCK));
}

/// A sample kept as a buffer of shared memory, rather than its bytes.
#[cfg(feature = "transport-shm")]
mod shared {
    use std::sync::Arc;

    use wz_session_core::extshm::{ShmReservation, ShmSendBuffer, ShmSendHandle};

    use super::*;

    /// A buffer of shared memory a test holds a count of.
    struct Page(Vec<u8>);

    impl ShmSendBuffer for Page {
        fn bytes(&self) -> &[u8] {
            &self.0
        }

        fn protocol(&self) -> u32 {
            0
        }

        fn receiver_view(&self) -> Option<wz_session_core::link::RxBytes> {
            None
        }

        fn reserve_for_receiver(self: Arc<Self>) -> Box<dyn ShmReservation> {
            unreachable!("a cache sends no descriptor")
        }
    }

    /// A sample kept as a buffer holds it while it is kept, is read back as it beside its other
    /// parts, and lets it go when its cache lets the sample go, past its depth or at its
    /// retraction; a put withdrawn holds none. Turned red by a handle not kept, one whose count
    /// stays when its block is given back, or one let go of twice.
    #[test]
    fn a_sample_kept_as_a_buffer_holds_it_until_it_goes() {
        let page = Arc::new(Page(b"in shared memory".to_vec()));
        let mut span = Span::new(1024);
        let mut table = span.table();
        let free = table.free_bytes();
        let queue = RecordQueue::declare(&mut table, 1).expect("a free block");
        let shared = |page: &Arc<Page>| SampleBody {
            shared: Some(ShmSendHandle::new(page.clone())),
            attachment: Some(b"att"),
            ..put(b"")
        };
        let evict = Overflow::EvictOldest;
        keep(&queue, &mut table, shared(&page), 0, evict).expect("room");
        assert_eq!(Arc::strong_count(&page), 2, "the cache holds the buffer");
        let mut read = Vec::new();
        queue.each_at(&table, &mut |record| {
            // SAFETY: a record the queue keeps.
            let (sample, handle) = unsafe { (Record::view(record), Record::shared(record)) };
            read.push((
                handle.map(|handle| handle.bytes().to_vec()),
                sample.payload.to_vec(),
                sample.attachment.map(<[u8]>::to_vec),
            ));
        });
        let whole = b"in shared memory".to_vec();
        assert_eq!(read, [(Some(whole.clone()), whole, Some(b"att".to_vec()))]);
        let reserved = queue
            .admit(&mut table, &shared(&page), evict)
            .expect("room");
        queue.withdraw(&mut table, reserved);
        assert_eq!(Arc::strong_count(&page), 2, "a withdrawn put held none");
        keep(&queue, &mut table, put(b"plain"), 1, evict).expect("room");
        assert_eq!(Arc::strong_count(&page), 1, "let go past the depth");
        keep(&queue, &mut table, shared(&page), 2, evict).expect("room");
        assert_eq!(Arc::strong_count(&page), 2);
        queue.retract(&mut table);
        assert_eq!(Arc::strong_count(&page), 1, "let go at the retraction");
        assert_eq!(table.free_bytes(), free);
    }
}

/// The records of `chain`, first to last, by walking its links.
fn walked(chain: &Chain, table: &CacheTable) -> Vec<NonZeroU32> {
    let mut ids = Vec::new();
    let mut at = chain.first();
    for _ in 0..chain.len() {
        let id = at.expect("a record for each the chain counts");
        ids.push(id);
        at = Chain::next(table.area(), id);
    }
    assert_eq!(at, None, "the last record links none");
    ids
}

/// A chain hands its records on first to last as they were linked, and links again once emptied.
/// Turned red by a pop that leaves the last mark on the record taken out, or one out of order.
#[test]
fn one_chain_links_records_last_and_pops_them_first() {
    let mut span = Span::new(1024);
    let mut table = span.table();
    let ids: Vec<NonZeroU32> = (0..4)
        .map(|_| take(&mut table, 1).expect("a free block").0)
        .collect();
    let area = table.area();
    let mut chain = Chain::default();
    assert_eq!((chain.first(), chain.pop(area)), (None, None));
    for &id in &ids[..3] {
        chain.push(area, id);
    }
    assert_eq!(walked(&chain, &table), ids[..3]);
    assert_eq!(chain.pop(area), Some(ids[0]));
    chain.push(area, ids[3]);
    assert_eq!(walked(&chain, &table), ids[1..]);
    let popped: Vec<_> = core::iter::from_fn(|| chain.pop(area)).collect();
    assert_eq!(popped, ids[1..]);
    assert_eq!((chain.len(), chain.first()), (0, None));
    chain.push(area, ids[0]);
    assert_eq!(
        walked(&chain, &table),
        [ids[0]],
        "an emptied chain links again"
    );
}

/// Bytes lent past what a record's word names others by are kept in no further: the last block of the
/// arena is one it names. Turned red by an arena over all of them, whose far records' words name others.
#[cfg(target_pointer_width = "64")]
#[test]
#[cfg_attr(miri, ignore = "gigabytes of addresses")]
fn an_arena_over_more_bytes_than_its_records_can_name_ends_there() {
    let lent = CacheTable::BORROWS_UP_TO + (1 << 20);
    let laid = std::alloc::Layout::from_size_align(lent, SPAN_ALIGN).expect("a layout");
    // SAFETY: a layout of some bytes; the arena is dropped before they are given back, and most of
    // their pages are never touched.
    unsafe {
        let at = NonNull::new(std::alloc::alloc_zeroed(laid)).expect("addresses");
        let mut table = lent_table(NonNull::slice_from_raw_parts(at, lent)).expect("an arena");
        assert!(table.area_bytes() <= CacheTable::BORROWS_UP_TO);
        // All but the last blocks at once, which a word of the last names.
        let most = table.free_bytes() - 4 * LEAST_BLOCK;
        let (first, _) = take(&mut table, most).expect("free");
        let (far, _) = take(&mut table, LEAST_BLOCK).expect("free");
        assert!(far > first);
        set_back(table.area(), first, Some(far));
        assert_eq!(back_of(table.area(), first), Some(far));
        std::alloc::dealloc(at.as_ptr(), laid);
    }
}

/// Caches sharing one arena of a session's bytes under a long run of puts of mixed sizes, each
/// cache letting its oldest go: how many puts were refused, and the samples kept and the bytes of
/// their payloads, each summed over the run. `by_chunks` runs it over chunks of 96 bytes of the same memory, a sample of a head of
/// 76 bytes in its chain and a queue in a chunk, the measure this store is held to.
fn long_run(caches: usize, sizes: &[usize], by_chunks: bool) -> (usize, usize, usize) {
    const BYTES: usize = 1632;
    const DEPTH: usize = 16;
    let mut span = Span::new(BYTES);
    let mut table = span.table();
    let queues: Vec<_> = (0..caches)
        .map(|_| RecordQueue::declare(&mut table, DEPTH).expect("a free block"))
        .collect();
    let mut free = BYTES / 96 - caches;
    let mut chains = vec![std::collections::VecDeque::new(); caches];
    let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
    let mut next = |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 33) as usize % below
    };
    let source = SourceInfo::new(&[1; 16], 7, 0);
    let time = TimestampHint::new(1, &[1; 16]).expect("an id");
    let (mut refused, mut kept, mut kept_bytes) = (0, 0, 0);
    for _ in 0..20_000 {
        let (cache, payload) = (next(caches), vec![5; sizes[next(sizes.len())]]);
        if by_chunks {
            let chain = &mut chains[cache];
            let need = (76 + payload.len()).div_ceil(92);
            let held = chain.iter().map(|&(chunks, _)| chunks).sum::<usize>();
            if free + held < need {
                refused += 1;
            } else {
                while free < need || chain.len() >= DEPTH {
                    free += chain.pop_front().expect("its own hold the room").0;
                }
                free -= need;
                chain.push_back((need, payload.len()));
            }
            kept += chains.iter().map(|chain| chain.len()).sum::<usize>();
            kept_bytes += chains.iter().flatten().map(|&(_, len)| len).sum::<usize>();
        } else {
            let (queue, body) = (queues[cache], put(&payload));
            let before = queue.len(&table);
            match queue.admit(&mut table, &body, Overflow::EvictOldest) {
                Ok(reserved) => queue.keep(&mut table, reserved, &body, Some(source.view()), &time),
                Err(_) => {
                    refused += 1;
                    assert_eq!(queue.len(&table), before, "a refused put lets nothing go");
                }
            }
            kept += queues.iter().map(|queue| queue.len(&table)).sum::<usize>();
            for queue in &queues {
                samples(queue, &table, |sample| kept_bytes += sample.payload.len());
            }
        }
    }
    (refused, kept, kept_bytes)
}

/// Long runs of mixed sizes refuse no more puts, and keep no fewer bytes, than chunks of the same
/// bytes would, nor fewer samples but where those chunks refuse more puts, the longest, and keep short
/// ones in their place: what is free joins, and is gathered where a put would be refused. Turned red by
/// blocks that stay apart, or an eviction that lets go of more than the put needs.
#[test]
fn a_long_mixed_run_refuses_no_more_and_keeps_no_fewer_than_chunks_did() {
    let mut worse = Vec::new();
    for caches in [1, 2, 4] {
        for sizes in [
            &[8, 15, 24][..],
            &[8, 64, 200],
            &[15, 100, 400],
            &[0, 1, 33, 77, 130, 250, 390],
        ] {
            let (chunks, records) = (
                long_run(caches, sizes, true),
                long_run(caches, sizes, false),
            );
            let fewer = records.1 < chunks.1 && records.0 == chunks.0;
            if records.0 > chunks.0 || records.2 < chunks.2 || fewer {
                worse.push((caches, sizes, records, chunks));
            }
        }
    }
    assert!(
        worse.is_empty(),
        "(caches, sizes, (refused, kept, their bytes), by chunks): {worse:?}"
    );
}
