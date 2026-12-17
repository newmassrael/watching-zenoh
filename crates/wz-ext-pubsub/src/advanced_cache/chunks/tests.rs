// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

use core::ptr::NonNull;

use wz_heap::chunks::{ChunkClass, ChunkPlan};
use wz_session_core::sample::{EncodingRef, SampleKind};

use super::*;

/// A chunk that holds a sample's header and 16 bytes of its stream.
const SIZE: usize = (SAMPLE_HEAD_BYTES + 16).next_multiple_of(ALIGN);
/// The bytes of the stream the first chunk of a sample holds past its header.
const FIRST_HOLDS: usize = SIZE - SAMPLE_HEAD_BYTES;
/// The bytes of the stream every later chunk of a chain holds.
const NEXT_HOLDS: usize = SIZE - LINK_BYTES;

/// Memory aligned to a header, for a table of `count` chunks of `size` bytes.
struct Span(Vec<u64>);

impl Span {
    fn new(size: usize, count: usize) -> Self {
        Self(vec![0; (size * count).div_ceil(8) + 1])
    }

    /// The table of `count` chunks of `size` bytes over the span.
    fn table(&mut self, size: usize, count: usize) -> CacheTable {
        let base = NonNull::new(self.0.as_mut_ptr().cast::<u8>()).expect("a vector's buffer");
        let plan = ChunkPlan::of(&[ChunkClass { size, count }]).expect("a plan of links");
        // SAFETY: the span holds the table's chunks, is aligned to a word, and is used by nothing
        // else while the table lives.
        unsafe { CacheTable::over(base, &plan) }.expect("a plan of links")
    }
}

/// A Put of `payload` with nothing beside it.
fn put(payload: &[u8]) -> SampleBody<'_> {
    SampleBody {
        keyexpr: "demo/a",
        payload,
        kind: SampleKind::Put,
        encoding: None,
        attachment: None,
        #[cfg(feature = "transport-shm")]
        shared: None,
    }
}

/// The stamps of the sample numbered `sn`.
fn stamps(sn: u32) -> (SourceInfo, TimestampHint) {
    (
        SourceInfo::new(&[1, 2, 3], 7, sn),
        TimestampHint::new(1_000 + u64::from(sn), &[9, 8]).expect("a short id"),
    )
}

/// Admit and keep `body` as the sample numbered `sn`.
fn keep(
    queue: &ChunkQueue,
    table: &mut CacheTable,
    body: SampleBody<'_>,
    sn: u32,
    overflow: Overflow,
) -> Result<(), PublishError> {
    let reserved = queue.admit(table, &body, overflow)?;
    let (source, time) = stamps(sn);
    queue.keep(table, reserved, &body, Some(&source), &time);
    Ok(())
}

/// The numbers of the samples `queue` keeps, oldest first.
fn numbers(queue: &ChunkQueue, table: &CacheTable) -> Vec<u32> {
    let mut sns = Vec::new();
    queue.each(table, &mut |kept| {
        let head = kept.record().expect("a record").head;
        sns.push(head.source_info.map_or(u32::MAX, |si| si.sn));
    });
    sns
}

/// The bytes of `run`, and how many slices they came in.
fn gathered(chain: ChainRun<'_>) -> (Vec<u8>, usize) {
    let run = chain.run();
    let (mut bytes, mut slices) = (Vec::new(), 0);
    run.each(&mut |slice| {
        bytes.extend_from_slice(slice);
        slices += 1;
    });
    assert_eq!(bytes.len(), run.len(), "a run's slices hold its length");
    (bytes, slices)
}

/// One cache that keeps putting into a full table lets its own oldest go and never another
/// cache's. Turned red by an eviction that lets go of a sample of another queue.
#[test]
fn a_cache_filling_the_table_leaves_another_caches_samples_standing() {
    let mut span = Span::new(SIZE, 10);
    let mut table = span.table(SIZE, 10);
    let busy = ChunkQueue::declare(&mut table, 100).expect("a free chunk");
    let quiet = ChunkQueue::declare(&mut table, 100).expect("a free chunk");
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
    assert_eq!(table.free(), 0);
}

/// Declaring and retracting caches between two that stay, keeping and withdrawing in each, leaves
/// the table as it was every time. Turned red by a retraction or a withdrawal that does not give
/// its chunks back.
#[test]
fn declaring_and_retracting_between_two_that_stay_gives_every_chunk_back() {
    let mut span = Span::new(SIZE, 12);
    let mut table = span.table(SIZE, 12);
    let first = ChunkQueue::declare(&mut table, 4).expect("a free chunk");
    keep(&first, &mut table, put(b"1"), 0, Overflow::EvictOldest).expect("room");
    let free = table.free();
    for round in 0..50 {
        let passing = ChunkQueue::declare(&mut table, 3).expect("a free chunk");
        for sn in 0..3 {
            keep(
                &passing,
                &mut table,
                put(&[7; 40]),
                sn,
                Overflow::EvictOldest,
            )
            .expect("room");
        }
        let reserved = passing
            .admit(&mut table, &put(b"never sent"), Overflow::EvictOldest)
            .expect("room");
        passing.withdraw(&mut table, reserved);
        passing.retract(&mut table);
        assert_eq!(table.free(), free, "round {round}");
    }
    let last = ChunkQueue::declare(&mut table, 4).expect("a free chunk");
    keep(&last, &mut table, put(b"2"), 0, Overflow::EvictOldest).expect("room");
    assert_eq!(numbers(&first, &table), [0]);
}

/// A sample takes the fewest chunks its header and parts fill, so it wastes less than one chunk.
/// Turned red by a chain that takes a chunk more than its stream needs.
#[test]
fn a_sample_takes_the_fewest_chunks_its_stream_needs() {
    let mut span = Span::new(SIZE, 8);
    let mut table = span.table(SIZE, 8);
    let queue = ChunkQueue::declare(&mut table, 100).expect("a free chunk");
    for (len, chunks) in [
        (0, 1),
        (FIRST_HOLDS, 1),
        (FIRST_HOLDS + 1, 2),
        (FIRST_HOLDS + NEXT_HOLDS, 2),
        (FIRST_HOLDS + NEXT_HOLDS + 1, 3),
    ] {
        let free = table.free();
        let payload = vec![3; len];
        let reserved = queue
            .admit(&mut table, &put(&payload), Overflow::RefuseNew)
            .expect("room");
        assert_eq!(free - table.free(), chunks, "a payload of {len}");
        queue.withdraw(&mut table, reserved);
    }
    let longest = vec![0; FIRST_HOLDS + 7 * NEXT_HOLDS + 1];
    assert_eq!(
        queue.admit(&mut table, &put(&longest), Overflow::EvictOldest),
        Err(PublishError::ExceedsCacheRoom),
        "longer than every chunk the class has"
    );
}

/// The chain an admission took stays the put's until it keeps or withdraws it: another cache's
/// admission does not take it. Turned red by an admission that reserves nothing.
#[test]
fn the_room_an_admission_took_is_held_for_its_put() {
    let mut span = Span::new(SIZE, 5);
    let mut table = span.table(SIZE, 5);
    let first = ChunkQueue::declare(&mut table, 10).expect("a free chunk");
    let second = ChunkQueue::declare(&mut table, 10).expect("a free chunk");
    let payload = vec![5; FIRST_HOLDS + 2 * NEXT_HOLDS];
    let reserved = first
        .admit(&mut table, &put(&payload), Overflow::EvictOldest)
        .expect("three free chunks");
    assert_eq!(table.free(), 0);
    assert_eq!(
        second.admit(&mut table, &put(b"x"), Overflow::EvictOldest),
        Err(PublishError::ExceedsCacheRoom),
        "the second cache has nothing of its own to let go"
    );
    let (source, time) = stamps(4);
    first.keep(&mut table, reserved, &put(&payload), Some(&source), &time);
    assert_eq!(numbers(&first, &table), [4]);
    assert!(numbers(&second, &table).is_empty());
}

/// A put whose cache cannot make room from its own samples is refused before anything goes, and a
/// cache that refuses new samples refuses at its depth or when the table is short, letting none
/// go. Turned red by an eviction made before the refusal is known.
#[test]
fn a_refused_put_lets_nothing_go() {
    let mut span = Span::new(SIZE, 5);
    let mut table = span.table(SIZE, 5);
    let other = ChunkQueue::declare(&mut table, 10).expect("a free chunk");
    let queue = ChunkQueue::declare(&mut table, 10).expect("a free chunk");
    keep(&other, &mut table, put(b"o"), 9, Overflow::EvictOldest).expect("room");
    for sn in 0..2 {
        keep(&queue, &mut table, put(b"k"), sn, Overflow::EvictOldest).expect("room");
    }
    assert_eq!(table.free(), 0);
    let long = vec![1; FIRST_HOLDS + 2 * NEXT_HOLDS];
    assert_eq!(
        queue.admit(&mut table, &put(&long), Overflow::EvictOldest),
        Err(PublishError::ExceedsCacheRoom),
        "two of its own and none free are fewer than three"
    );
    assert_eq!(numbers(&queue, &table), [0, 1]);
    assert_eq!(
        queue.admit(&mut table, &put(b"k"), Overflow::RefuseNew),
        Err(PublishError::ExceedsCacheRoom),
        "no chunk free, and a cache that refuses lets none go"
    );
    assert_eq!(numbers(&queue, &table), [0, 1]);
    assert_eq!(numbers(&other, &table), [9]);
}

/// A cache that refuses new samples counts what it admitted with what it keeps against its depth,
/// and a withdrawal gives the admission back. Turned red by a depth read off the kept samples
/// alone.
#[test]
fn a_cache_that_refuses_counts_its_admissions_against_its_depth() {
    let mut span = Span::new(SIZE, 8);
    let mut table = span.table(SIZE, 8);
    let queue = ChunkQueue::declare(&mut table, 2).expect("a free chunk");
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
    let (source, time) = stamps(0);
    queue.keep(&mut table, first, &put(b"a"), Some(&source), &time);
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
    let mut span = Span::new(SIZE, 8);
    let mut table = span.table(SIZE, 8);
    let queue = ChunkQueue::declare(&mut table, 2).expect("a free chunk");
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
    queue.each(&table, &mut |kept| {
        kinds.push(kept.record().expect("a record").head.kind);
    });
    assert_eq!(kinds, [SampleKind::Put, SampleKind::Del]);
    assert_eq!(table.free(), 8 - 1 - 2, "the queue and one chunk a sample");
}

/// A sample written across chunks is read back whole, each part where it starts and ends, with
/// its stamps and its encoding. Turned red by a part cut at a chunk's end or read from another's
/// place.
#[test]
fn a_sample_across_chunks_is_read_whole_with_each_part() {
    let mut span = Span::new(SIZE, 12);
    let mut table = span.table(SIZE, 12);
    let queue = ChunkQueue::declare(&mut table, 4).expect("a free chunk");
    let schema: Vec<u8> = (0..10).collect();
    let payload: Vec<u8> = (0..=255).cycle().take(3 * NEXT_HOLDS).collect();
    let attachment: Vec<u8> = (100..130).collect();
    let body = SampleBody {
        encoding: Some(EncodingRef {
            packed_id: 5,
            schema: Some(&schema),
        }),
        attachment: Some(&attachment),
        ..put(&payload)
    };
    keep(&queue, &mut table, body, 42, Overflow::EvictOldest).expect("room");
    keep(&queue, &mut table, put(b"short"), 43, Overflow::EvictOldest).expect("room");
    let mut read = Vec::new();
    queue.each(&table, &mut |kept| {
        let RecordRuns {
            head,
            schema,
            payload,
            attachment,
            ..
        } = kept.record().expect("a record");
        read.push((
            head.kind,
            head.encoding,
            head.schema.map(|_| gathered(schema)),
            gathered(payload),
            head.attachment.map(|_| gathered(attachment)),
            head.source_info,
            head.timestamp,
        ));
    });
    let (source, time) = stamps(42);
    let (kind, encoding, read_schema, (read_payload, slices), read_attachment, si, ts) =
        read.remove(0);
    assert_eq!(kind, SampleKind::Put);
    assert_eq!(encoding, Some(5));
    assert_eq!(read_schema.map(|(bytes, _)| bytes), Some(schema));
    assert_eq!(read_payload, payload);
    assert!(slices > 1, "the payload lies across chunks");
    assert_eq!(read_attachment.map(|(bytes, _)| bytes), Some(attachment));
    assert_eq!((si, ts), (Some(source), Some(time)));
    let (_, encoding, schema, (payload, slices), attachment, _, _) = read.remove(0);
    assert_eq!((encoding, schema, attachment), (None, None, None));
    assert_eq!((payload, slices), (b"short".to_vec(), 1));
}

/// A cached record is laid as the one sample over its parts that a held-back record is too: its
/// key empty, its kind, encoding, schema, payload across chunks, attachment and stamps as kept.
/// Turned red by a `RecordRuns::sample` that drops the schema or the attachment, reads a part
/// from another's place, or remaps the timestamp.
#[test]
fn a_cached_record_lays_as_the_one_walked_sample() {
    let mut span = Span::new(SIZE, 12);
    let mut table = span.table(SIZE, 12);
    let queue = ChunkQueue::declare(&mut table, 4).expect("a free chunk");
    let schema: Vec<u8> = (0..10).collect();
    let payload: Vec<u8> = (0..=255).cycle().take(3 * NEXT_HOLDS).collect();
    let attachment: Vec<u8> = (100..130).collect();
    let body = SampleBody {
        encoding: Some(EncodingRef {
            packed_id: 5,
            schema: Some(&schema),
        }),
        attachment: Some(&attachment),
        ..put(&payload)
    };
    keep(&queue, &mut table, body, 42, Overflow::EvictOldest).expect("room");
    keep(&queue, &mut table, put(b"short"), 43, Overflow::EvictOldest).expect("room");
    let mut read = Vec::new();
    queue.each(&table, &mut |kept| {
        let record = kept.record().expect("a record");
        let sample = record.sample();
        read.push((
            sample.keyexpr.len(),
            sample.kind,
            sample
                .encoding
                .map(|(id, schema)| (id, schema.map(|run| run.to_vec()))),
            sample.payload.to_vec(),
            sample.attachment.map(|run| run.to_vec()),
            sample.source_info.cloned(),
            sample.timestamp_hint(),
        ));
    });
    let (source, time) = stamps(42);
    assert_eq!(
        read.remove(0),
        (
            0,
            SampleKind::Put,
            Some((5, Some(schema))),
            payload,
            Some(attachment),
            Some(source),
            Some(time),
        )
    );
    let (source, time) = stamps(43);
    assert_eq!(
        read.remove(0),
        (
            0,
            SampleKind::Put,
            None,
            b"short".to_vec(),
            None,
            Some(source),
            Some(time),
        )
    );
}

/// A queue is declared only in a chunk of its own, laid on a header's alignment, in a table one of
/// whose classes holds a sample's header. Turned red by a declaration that takes a chunk it cannot
/// keep a sample beside.
#[test]
fn a_declaration_needs_a_free_chunk_and_a_class_for_a_header() {
    let mut span = Span::new(SIZE, 2);
    let mut table = span.table(SIZE, 2);
    let _one = ChunkQueue::declare(&mut table, 1).expect("a free chunk");
    let _two = ChunkQueue::declare(&mut table, 1).expect("a free chunk");
    assert_eq!(ChunkQueue::declare(&mut table, 1), None, "no chunk free");

    let short = SAMPLE_HEAD_BYTES - ALIGN;
    let mut span = Span::new(short, 4);
    let mut table = span.table(short, 4);
    assert_eq!(
        ChunkQueue::declare(&mut table, 1),
        None,
        "no class holds a header"
    );
    assert_eq!(table.free(), 4, "nothing taken");

    let skewed = SIZE + LINK_BYTES;
    let mut span = Span::new(skewed, 4);
    let mut table = span.table(skewed, 4);
    assert_eq!(
        ChunkQueue::declare(&mut table, 1),
        None,
        "chunks off a header's alignment"
    );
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

    /// A sample kept as a buffer holds it while it is kept, is read back as it, and lets it go
    /// when its cache lets the sample go, past its depth or at its retraction. Turned red by a
    /// handle not kept, or one whose reference stays when its chain is given back.
    #[test]
    fn a_sample_kept_as_a_buffer_holds_it_until_it_goes() {
        let page = Arc::new(Page(b"in shared memory".to_vec()));
        let mut span = Span::new(SIZE, 6);
        let mut table = span.table(SIZE, 6);
        let queue = ChunkQueue::declare(&mut table, 1).expect("a free chunk");
        let shared = |page: &Arc<Page>| SampleBody {
            shared: Some(ShmSendHandle::new(page.clone())),
            ..put(b"")
        };
        keep(&queue, &mut table, shared(&page), 0, Overflow::EvictOldest).expect("room");
        assert_eq!(Arc::strong_count(&page), 2, "the cache holds the buffer");
        let mut read = Vec::new();
        queue.each(&table, &mut |kept| {
            let head = kept.record().expect("a record").head;
            read.push(kept.shared(&head).map(|handle| handle.bytes().to_vec()));
        });
        assert_eq!(read, [Some(b"in shared memory".to_vec())]);
        keep(&queue, &mut table, put(b"plain"), 1, Overflow::EvictOldest).expect("room");
        assert_eq!(Arc::strong_count(&page), 1, "let go past the depth");
        keep(&queue, &mut table, shared(&page), 2, Overflow::EvictOldest).expect("room");
        assert_eq!(Arc::strong_count(&page), 2);
        queue.retract(&mut table);
        assert_eq!(Arc::strong_count(&page), 1, "let go at the retraction");
        assert_eq!(table.free(), 6);
    }
}

/// The records of `chain`, first to last, by walking its links.
fn walked(chain: &Chain, table: &CacheTable) -> Vec<ChunkId> {
    let mut ids = Vec::new();
    let mut at = chain.first();
    for _ in 0..chain.len() {
        let id = at.expect("a record for each the chain counts");
        ids.push(id);
        at = Chain::next(ChunkSpan::of(table), id);
    }
    assert_eq!(at, None, "the last record links none");
    ids
}

/// One chain links records last, after a record or first, and takes any of them out with the
/// chain still whole: a push after taking the last goes after the new last, and a record the chain
/// does not hold is refused, changing nothing. Turned red by an unlink that leaves the last mark
/// on the record taken out, a link in the middle that drops the records after it, or a pop out of
/// order.
#[test]
fn one_chain_links_and_unlinks_records_anywhere_and_stays_whole() {
    let mut span = Span::new(SIZE, 6);
    let mut table = span.table(SIZE, 6);
    let ids: Vec<ChunkId> = (0..6)
        .map(|_| table.take_chain(1).expect("a free chunk"))
        .collect();
    let mut chain = Chain::default();
    assert_eq!((chain.first(), chain.pop(&mut table)), (None, None));
    chain.push(&mut table, ids[0]);
    chain.push(&mut table, ids[2]);
    chain.link_after(&mut table, Some(ids[0]), ids[1]);
    chain.link_after(&mut table, None, ids[3]);
    assert_eq!(walked(&chain, &table), [ids[3], ids[0], ids[1], ids[2]]);
    assert!(chain.unlink(&mut table, ids[2]), "the last record");
    chain.push(&mut table, ids[4]);
    assert_eq!(walked(&chain, &table), [ids[3], ids[0], ids[1], ids[4]]);
    assert!(!chain.unlink(&mut table, ids[5]), "a record of no chain");
    assert!(chain.unlink(&mut table, ids[0]), "one in the middle");
    assert_eq!(walked(&chain, &table), [ids[3], ids[1], ids[4]]);
    let popped: Vec<_> = core::iter::from_fn(|| chain.pop(&mut table)).collect();
    assert_eq!(popped, [ids[3], ids[1], ids[4]]);
    assert_eq!((chain.len(), chain.first()), (0, None));
    chain.push(&mut table, ids[5]);
    assert_eq!(
        walked(&chain, &table),
        [ids[5]],
        "an emptied chain links again"
    );
}
