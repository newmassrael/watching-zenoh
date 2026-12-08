// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A cache's samples as chains of fixed chunks of a table ([`ChunkTable`]), each cache a queue of
//! its own: what a session's caches keep in the table its open lays, and what a cache over bytes
//! a program lent keeps in a table of those bytes.
//!
//! A cache's queue lies in one chunk, taken when the cache is declared: the first and the last of
//! its samples, how many it keeps and how many puts it admitted that are not kept yet. A sample is
//! a chain ([`ChunkTable::take_chain`]). Its first chunk holds, after the table's link, the link
//! to the next sample of its queue and the sample's fixed header; its encoding schema, payload and
//! attachment follow as one stream across the chain. The key is not kept: every sample of a cache
//! is on its publisher's key, which the answer is handed.
//!
//! Every cache keeps its own samples and lets go of its own alone, as each cache of zenoh and of
//! zenoh-pico owns its queue (`zenoh-ext/src/advanced_cache.rs` @
//! `if queue.len() >= self.max_samples.get() {`, `vendor/zenoh-pico/src/collections/advanced_cache.c`
//! @ `_z_sample_ring_push_force_drop(&cache->_cache, s);`). Nothing is moved: a sample is written
//! once where its chunks lie and read there, and a chunk given back serves any sample, so the table
//! never fragments. A put takes its chain when it is admitted, before it is sent, so no other
//! cache's put takes that room before the sample is kept.

use core::mem::MaybeUninit;
use core::ptr::NonNull;

use wz_session_core::byte_run::{RunRef, RunWalk};
use wz_session_core::chunks::{ChunkClass, ChunkId, ChunkPlan, ChunkTable, LINK_BYTES};
use wz_session_core::publish_options::PublishError;
use wz_session_core::reliability::Reliability;
use wz_session_core::sample::{SourceInfo, TimestampHint};

use super::{Overflow, SampleBody};
use crate::sample_head::{
    read_head, write_head, Head, HeadIn, SampleHead, HEAD_BYTES as OWN_HEAD_BYTES,
};

/// How many classes of chunks a cache's table has.
pub(crate) const CACHE_CLASSES: usize = 1;

/// The table a cache takes its chunks from.
pub(crate) type CacheTable = ChunkTable<CACHE_CLASSES>;

/// What a sample's first chunk, and so every chunk a cache keeps a sample in, is laid on.
const ALIGN: usize = 8;

/// The link that names no chunk: the end of a queue.
const NONE: u32 = u32::MAX;

// A queue, at these offsets of its chunk, which it holds whole.
const Q_FIRST: usize = 0;
const Q_LAST: usize = 4;
const Q_COUNT: usize = 8;
const Q_ADMITTED: usize = 12;
/// The bytes of a queue.
const QUEUE_BYTES: usize = 16;

// A sample's header, at these offsets of its first chunk, after the table's link.
const S_NEXT: usize = LINK_BYTES;
/// The sample's own header ([`crate::sample_head`]).
const S_SAMPLE: usize = 8;
/// Where a sample keeps the handle of a buffer of shared memory, when its payload is one.
#[cfg(feature = "transport-shm")]
const S_SHARED: usize = S_SAMPLE + OWN_HEAD_BYTES;

/// The bytes a sample keeps the handle of a buffer of shared memory in.
#[cfg(feature = "transport-shm")]
const SHARED_BYTES: usize =
    core::mem::size_of::<wz_session_core::extshm::ShmSendHandle>().next_multiple_of(ALIGN);
#[cfg(not(feature = "transport-shm"))]
const SHARED_BYTES: usize = 0;

// What a sample holding a handle relies on: the handle is laid on a chunk's alignment.
#[cfg(feature = "transport-shm")]
const _: () = assert!(core::mem::align_of::<wz_session_core::extshm::ShmSendHandle>() <= ALIGN);

/// The bytes of a sample's first chunk its header takes, the table's link included: what the
/// smallest chunk a sample can lie in holds before its stream.
pub(crate) const SAMPLE_HEAD_BYTES: usize = S_SAMPLE + OWN_HEAD_BYTES + SHARED_BYTES;

/// The bytes of a sample's stream its first chunk holds past its header: a short sample, as the
/// payloads zenoh-pico's tests cache are (at most 15 bytes,
/// `vendor/zenoh-pico/tests/z_api_advanced_pubsub_test.c` @ `char buf[16];`), lies in one chunk,
/// where a chunk of the header and one byte would chain every sample past eight bytes into two.
const FIRST_STREAM_BYTES: usize = 16;

/// The bytes of each chunk of a cache's table: a sample's header and [`FIRST_STREAM_BYTES`] of its
/// stream, on a header's alignment, so a short sample lies in one chunk and every longer one in a
/// chain, wasting less than a chunk.
pub(crate) const CHUNK_BYTES: usize =
    (SAMPLE_HEAD_BYTES + FIRST_STREAM_BYTES).next_multiple_of(ALIGN);

/// What the first bytes of a span of cache memory hold: whether its table is laid, and the table,
/// so the table stands with the memory and whoever holds the memory holds the table.
#[repr(C, align(8))]
struct SpanHead {
    laid: u64,
    table: MaybeUninit<CacheTable>,
}

/// The word that says a span's table is laid; a span of zero bytes holds none yet.
const LAID: u64 = 0x5a43_4841_494e_0001;

/// What a span of cache memory is laid on: its head's alignment.
pub(crate) const SPAN_ALIGN: usize = core::mem::align_of::<SpanHead>();

/// The bytes a span's head takes before its chunks.
const HEAD_BYTES: usize = core::mem::size_of::<SpanHead>().next_multiple_of(ALIGN);

/// The bytes of a span whose table holds `chunks` chunks; `None` past the address space.
pub(crate) const fn span_bytes(chunks: usize) -> Option<usize> {
    match chunks.checked_mul(CHUNK_BYTES) {
        Some(bytes) => bytes.checked_add(HEAD_BYTES),
        None => None,
    }
}

/// How many chunks a sample of `sample_bytes` bytes of schema, payload and attachment takes.
pub(crate) const fn chunks_of_sample(sample_bytes: usize) -> Option<usize> {
    match (SAMPLE_HEAD_BYTES - LINK_BYTES).checked_add(sample_bytes) {
        Some(stream) => Some(stream.div_ceil(CHUNK_BYTES - LINK_BYTES)),
        None => None,
    }
}

/// The table of the cache memory `span`, laid over the chunks after its head the first time it is
/// asked, which the span's zero bytes say; `None` for a span not on a head's alignment or too
/// short for one chunk, and for one whose head names a table laid over other memory.
// Out of line: every keep, answer, withdraw and retract of a cache finds its table through this one
// body.
#[inline(never)]
pub(crate) fn table_in(span: &mut [u8]) -> Option<&mut CacheTable> {
    let base = NonNull::new(span.as_mut_ptr())?;
    let chunks = span.len().checked_sub(HEAD_BYTES)? / CHUNK_BYTES;
    if chunks == 0 || (base.as_ptr() as usize) % SPAN_ALIGN != 0 {
        return None;
    }
    // SAFETY: the span is borrowed mutably for the result's life and holds a head, on its
    // alignment, and any bytes are a valid `u64` and a valid `MaybeUninit`.
    let head = unsafe { &mut *base.as_ptr().cast::<SpanHead>() };
    // SAFETY: the chunks lie in the span, `HEAD_BYTES` past its start.
    let first = unsafe { base.add(HEAD_BYTES) };
    if head.laid == LAID {
        // SAFETY: a head that says it is laid holds a table, written below.
        let table = unsafe { head.table.assume_init_mut() };
        return (table.place(ChunkId::from_index(0)) == Some(first)).then_some(table);
    }
    let class = ChunkClass {
        size: CHUNK_BYTES,
        count: chunks,
    };
    let plan = ChunkPlan::of(&[class])?;
    // SAFETY: the chunks lie in the span the caller lends the table for as long as it keeps the
    // memory, used by nothing but the table and the chains it hands out, and zero, as the
    // span's head was.
    let table = unsafe { CacheTable::over(first, &plan) }?;
    head.laid = LAID;
    Some(head.table.write(table))
}

/// The word at `at` of `bytes`; zero where it does not lie in them.
fn get_u32(bytes: &[u8], at: usize) -> u32 {
    bytes
        .get(at..)
        .and_then(<[u8]>::first_chunk::<4>)
        .map_or(0, |word| u32::from_ne_bytes(*word))
}

/// Write `value` as the word at `at` of `bytes`, as [`get_u32`] reads it.
fn set_u32(bytes: &mut [u8], at: usize, value: u32) {
    if let Some(word) = bytes.get_mut(at..).and_then(<[u8]>::first_chunk_mut::<4>) {
        *word = value.to_ne_bytes();
    }
}

/// A length as the word a header keeps it in, which every length a chain holds is.
fn word(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// The link a queue keeps of `id`.
fn link_of(id: Option<ChunkId>) -> u32 {
    id.and_then(|id| u32::try_from(id.index()).ok())
        .unwrap_or(NONE)
}

/// The chunk a queue's link names.
fn linked(link: u32) -> Option<ChunkId> {
    (link != NONE).then(|| ChunkId::from_index(link))
}

/// The sample's own header in its first chunk `first`; `None` for a chunk too short for it.
fn sample_head(first: &[u8]) -> Option<&Head> {
    first.get(S_SAMPLE..)?.first_chunk::<OWN_HEAD_BYTES>()
}

/// The bytes of chunk `id`, to read: nothing for an index of no chunk.
// Out of line: every walk of a queue or a chain reads its chunks through this one body.
#[inline(never)]
fn chunk(table: &CacheTable, id: ChunkId) -> &[u8] {
    match (table.place(id), table.chunk_size(id)) {
        // SAFETY: the chunk lies in the table's span, and a queue reads only chunks it holds,
        // which nothing writes while the table is borrowed.
        (Some(at), Some(len)) => unsafe { core::slice::from_raw_parts(at.as_ptr(), len) },
        _ => &[],
    }
}

/// The bytes of chunk `id`, to write: nothing for an index of no chunk.
// Out of line: every write of a queue or a sample reaches its chunks through this one body.
#[inline(never)]
fn chunk_mut(table: &mut CacheTable, id: ChunkId) -> &mut [u8] {
    match (table.place(id), table.chunk_size(id)) {
        // SAFETY: as `chunk`'s; the table is borrowed mutably, so no other slice of it is formed.
        (Some(at), Some(len)) => unsafe { core::slice::from_raw_parts_mut(at.as_ptr(), len) },
        _ => &mut [],
    }
}

/// The bytes chunk `id` of a chain holds after its link, to read.
fn chained(table: &CacheTable, id: ChunkId) -> &[u8] {
    chunk(table, id).get(LINK_BYTES..).unwrap_or_default()
}

/// The chunk after `id` in its chain.
// Out of line: one body for every step along a chain.
#[inline(never)]
fn after(table: &CacheTable, id: ChunkId) -> Option<ChunkId> {
    // SAFETY: a queue walks only the chains it holds, kept or admitted.
    unsafe { table.next(id) }
}

/// The bytes of a sample's stream, its header's included: what its chain holds after the links.
fn stream_bytes(body: &SampleBody<'_>) -> Option<usize> {
    let schema = body
        .encoding
        .and_then(|encoding| encoding.schema)
        .map_or(0, <[u8]>::len);
    let attachment = body.attachment.map_or(0, <[u8]>::len);
    (SAMPLE_HEAD_BYTES - LINK_BYTES)
        .checked_add(schema)?
        .checked_add(body.payload.len())?
        .checked_add(attachment)
}

/// The class a sample of `stream` bytes lies in: the smallest whose one chunk holds it whole, or
/// else the largest whose chunk holds a header, chained; `None` when no class holds a header.
fn sample_class(table: &CacheTable, stream: usize) -> Option<usize> {
    if let Some(whole) = table.class_for(stream.saturating_add(LINK_BYTES)) {
        return Some(whole);
    }
    (0..CACHE_CLASSES)
        .filter(|class| table.capacity(*class) != 0 && table.size(*class) >= SAMPLE_HEAD_BYTES)
        .max_by_key(|class| table.size(*class))
}

/// How many chunks of `size` bytes a chain of `stream` bytes takes.
fn chunks_for(size: usize, stream: usize) -> usize {
    match size.checked_sub(LINK_BYTES) {
        Some(each) if each > 0 => stream.div_ceil(each).max(1),
        _ => usize::MAX,
    }
}

/// The room a put was admitted to: a chain of the table taken for its sample, which the put keeps
/// ([`ChunkQueue::keep`]) or gives back ([`ChunkQueue::withdraw`]) once.
#[derive(Debug, PartialEq, Eq)]
#[must_use = "an admitted chain is kept or withdrawn, or its chunks stay taken"]
pub(crate) struct Reserved {
    head: ChunkId,
}

/// One cache's queue in a table: the chunk it lies in and how many samples it keeps at most. Plain
/// data, so a publisher's row holds it and every call is handed the table under the lock its owner
/// keeps it behind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ChunkQueue {
    queue: ChunkId,
    max_samples: u32,
}

impl ChunkQueue {
    /// An empty queue of `max_samples` samples (one at least) in a chunk of `table`; `None`, taking
    /// nothing, when the table has no chunk free, no class whose chunk holds a sample's header, or
    /// chunks not laid on a header's alignment.
    pub(crate) fn declare(table: &mut CacheTable, max_samples: usize) -> Option<Self> {
        let laid = (0..CACHE_CLASSES)
            .all(|class| table.capacity(class) == 0 || table.size(class) % ALIGN == 0);
        if !laid || sample_class(table, SAMPLE_HEAD_BYTES - LINK_BYTES).is_none() {
            return None;
        }
        let class = table.class_for(QUEUE_BYTES)?;
        let queue = table.take_in(class)?;
        if table
            .place(queue)
            .is_none_or(|at| (at.as_ptr() as usize) % ALIGN != 0)
        {
            table.give(queue);
            return None;
        }
        let bytes = chunk_mut(table, queue);
        set_u32(bytes, Q_FIRST, NONE);
        set_u32(bytes, Q_LAST, NONE);
        set_u32(bytes, Q_COUNT, 0);
        set_u32(bytes, Q_ADMITTED, 0);
        Some(Self {
            queue,
            max_samples: word(max_samples.max(1)),
        })
    }

    /// Let every sample go and give the queue's chunk back: the cache's publisher is retracted.
    // Out of line: a cache in the session's table and one in lent bytes are retracted through this
    // one body.
    #[inline(never)]
    pub(crate) fn retract(self, table: &mut CacheTable) {
        while self.evict_oldest(table) {}
        table.give(self.queue);
    }

    /// How many samples the queue keeps.
    pub(crate) fn len(&self, table: &CacheTable) -> usize {
        get_u32(chunk(table, self.queue), Q_COUNT) as usize
    }

    /// Admit `body`, asked before its put takes a time or a number: the chain its sample needs,
    /// taken now. Refused with [`PublishError::ExceedsCacheRoom`], letting nothing go, for a
    /// sample longer than a class of the table holds; under [`Overflow::RefuseNew`] when the queue
    /// keeps its depth with what it admitted or the table has too few chunks free; under
    /// [`Overflow::EvictOldest`] when the free chunks and the queue's own would still be too few.
    /// Otherwise the queue's own oldest samples go until the chain is free: never another
    /// queue's.
    // Out of line: a put's admission and a keep of a room that reserved nothing admit through this
    // one body.
    #[inline(never)]
    pub(crate) fn admit(
        &self,
        table: &mut CacheTable,
        body: &SampleBody<'_>,
        overflow: Overflow,
    ) -> Result<Reserved, PublishError> {
        let stream = stream_bytes(body).ok_or(PublishError::ExceedsCacheRoom)?;
        let class = sample_class(table, stream).ok_or(PublishError::ExceedsCacheRoom)?;
        let need = chunks_for(table.size(class), stream);
        if need > table.capacity(class) {
            return Err(PublishError::ExceedsCacheRoom);
        }
        match overflow {
            Overflow::RefuseNew => {
                let (kept, admitted) = (self.len(table), self.admitted(table));
                if kept.saturating_add(admitted) >= self.max_samples as usize
                    || table.free_in(class) < need
                {
                    return Err(PublishError::ExceedsCacheRoom);
                }
            }
            Overflow::EvictOldest => {
                if table.free_in(class) < need {
                    if table
                        .free_in(class)
                        .saturating_add(self.held_in(table, class))
                        < need
                    {
                        return Err(PublishError::ExceedsCacheRoom);
                    }
                    while table.free_in(class) < need && self.evict_oldest(table) {}
                }
            }
        }
        let head = table
            .take_chain(class, stream)
            .ok_or(PublishError::ExceedsCacheRoom)?;
        let admitted = self.admitted(table).saturating_add(1);
        set_u32(chunk_mut(table, self.queue), Q_ADMITTED, word(admitted));
        Ok(Reserved { head })
    }

    /// Give back the chain [`Self::admit`] took for a put that failed after it and keeps nothing.
    pub(crate) fn withdraw(&self, table: &mut CacheTable, reserved: Reserved) {
        self.settle(table);
        // SAFETY: the chain was taken for this put alone and was never linked into a queue.
        unsafe { table.give_chain(reserved.head) };
    }

    /// Keep the sample `body` its put sent with `source_info` and `timestamp`, in the chain it was
    /// admitted to, as the queue's newest, letting its own oldest go past its depth.
    pub(crate) fn keep(
        &self,
        table: &mut CacheTable,
        reserved: Reserved,
        body: SampleBody<'_>,
        source_info: Option<&SourceInfo>,
        timestamp: &TimestampHint,
    ) {
        self.settle(table);
        while self.len(table) >= self.max_samples as usize && self.evict_oldest(table) {}
        let head = reserved.head;
        write_sample(table, head, &body, source_info, timestamp);
        let queue = chunk(table, self.queue);
        let (last, count) = (linked(get_u32(queue, Q_LAST)), get_u32(queue, Q_COUNT));
        match last {
            Some(last) => set_u32(chunk_mut(table, last), S_NEXT, link_of(Some(head))),
            None => set_u32(chunk_mut(table, self.queue), Q_FIRST, link_of(Some(head))),
        }
        let queue = chunk_mut(table, self.queue);
        set_u32(queue, Q_LAST, link_of(Some(head)));
        set_u32(queue, Q_COUNT, count.saturating_add(1));
    }

    /// Call `each` with every sample the queue keeps, oldest first, read where it lies.
    pub(crate) fn each<'t>(&self, table: &'t CacheTable, each: &mut dyn FnMut(Kept<'t>)) {
        let mut at = linked(get_u32(chunk(table, self.queue), Q_FIRST));
        for _ in 0..self.len(table) {
            let Some(head) = at else {
                return;
            };
            let first = chunk(table, head);
            at = linked(get_u32(first, S_NEXT));
            each(Kept { table, head, first });
        }
    }

    /// How many puts were admitted and are not yet kept or withdrawn.
    fn admitted(&self, table: &CacheTable) -> usize {
        get_u32(chunk(table, self.queue), Q_ADMITTED) as usize
    }

    /// One admitted put is kept or withdrawn.
    fn settle(&self, table: &mut CacheTable) {
        let admitted = self.admitted(table).saturating_sub(1);
        set_u32(chunk_mut(table, self.queue), Q_ADMITTED, word(admitted));
    }

    /// How many chunks of `class` the queue's samples hold: what letting all of them go frees.
    fn held_in(&self, table: &CacheTable, class: usize) -> usize {
        let mut held = 0usize;
        self.each(table, &mut |kept| {
            let mut at = Some(kept.head);
            while let Some(id) = at {
                if table.class_of(id) == Some(class) {
                    held = held.saturating_add(1);
                }
                at = after(table, id);
            }
        });
        held
    }

    /// Let the queue's oldest sample go and give its chain back; `false` when it keeps none.
    fn evict_oldest(&self, table: &mut CacheTable) -> bool {
        let queue = chunk(table, self.queue);
        let (first, count) = (linked(get_u32(queue, Q_FIRST)), get_u32(queue, Q_COUNT));
        let Some(oldest) = first.filter(|_| count != 0) else {
            return false;
        };
        let next = get_u32(chunk(table, oldest), S_NEXT);
        drop_shared(table, oldest);
        let queue = chunk_mut(table, self.queue);
        set_u32(queue, Q_FIRST, next);
        set_u32(queue, Q_COUNT, count - 1);
        if next == NONE {
            set_u32(queue, Q_LAST, NONE);
        }
        // SAFETY: the chain was the queue's oldest, unlinked above and read no more.
        unsafe { table.give_chain(oldest) };
        true
    }
}

/// Let go of the buffer of shared memory the sample at `head` holds, if it holds one.
fn drop_shared(table: &mut CacheTable, head: ChunkId) {
    #[cfg(feature = "transport-shm")]
    if sample_head(chunk(table, head)).is_some_and(|sample| read_head(sample).shared) {
        if let Some(at) = table.place(head) {
            // SAFETY: a kept sample that says it holds a handle holds one at this place, written by
            // `write_sample` on its alignment, and this is the only drop it gets: the sample's
            // chain is given back next.
            unsafe {
                core::ptr::drop_in_place(
                    at.as_ptr()
                        .add(S_SHARED)
                        .cast::<wz_session_core::extshm::ShmSendHandle>(),
                )
            };
        }
    }
    #[cfg(not(feature = "transport-shm"))]
    let _ = (table, head);
}

/// Write `body` with its stamps into the chain at `head`, which holds its stream.
fn write_sample(
    table: &mut CacheTable,
    head: ChunkId,
    body: &SampleBody<'_>,
    source_info: Option<&SourceInfo>,
    timestamp: &TimestampHint,
) {
    let schema = body.encoding.and_then(|encoding| encoding.schema);
    let first = chunk_mut(table, head);
    set_u32(first, S_NEXT, NONE);
    if let Some(sample) = first
        .get_mut(S_SAMPLE..)
        .and_then(<[u8]>::first_chunk_mut::<OWN_HEAD_BYTES>)
    {
        write_head(
            sample,
            &HeadIn {
                kind: body.kind,
                payload: body.payload.len(),
                attachment: body.attachment.map(<[u8]>::len),
                encoding: body.encoding.map(|encoding| encoding.packed_id),
                schema: schema.map(<[u8]>::len),
                source_info,
                timestamp: Some(timestamp),
                qos: None,
                reliability: Reliability::Reliable,
                #[cfg(feature = "transport-shm")]
                shared: body.shared.is_some(),
                #[cfg(not(feature = "transport-shm"))]
                shared: false,
            },
        );
    }
    #[cfg(feature = "transport-shm")]
    if let (Some(shared), Some(at)) = (body.shared.clone(), table.place(head)) {
        // SAFETY: the place lies in the first chunk, which holds the header whole and is laid on
        // the handle's alignment (`ChunkQueue::declare`), and holds no handle: the chain was taken
        // for this sample.
        unsafe {
            at.as_ptr()
                .add(S_SHARED)
                .cast::<wz_session_core::extshm::ShmSendHandle>()
                .write(shared)
        };
    }
    let mut stream = Stream {
        at: Some(head),
        off: SAMPLE_HEAD_BYTES - LINK_BYTES,
    };
    if let Some(schema) = schema {
        stream.put(table, schema);
    }
    stream.put(table, body.payload);
    if let Some(attachment) = body.attachment {
        stream.put(table, attachment);
    }
}

/// Where the next byte of a chain's stream is written: a chunk of the chain and the offset in the
/// bytes it holds after its link.
struct Stream {
    at: Option<ChunkId>,
    off: usize,
}

impl Stream {
    /// Write `from` here and move past it, across as many chunks as it takes: the chain was taken
    /// for the whole stream, so it ends where the stream does.
    // Out of line: a sample's schema, payload and attachment are written through this one body.
    #[inline(never)]
    fn put(&mut self, table: &mut CacheTable, mut from: &[u8]) {
        while !from.is_empty() {
            let Some(id) = self.at else {
                return;
            };
            let room = chunk_mut(table, id)
                .get_mut(LINK_BYTES..)
                .unwrap_or_default();
            let Some(free) = room.get_mut(self.off..).filter(|free| !free.is_empty()) else {
                self.at = after(table, id);
                self.off = 0;
                continue;
            };
            let n = free.len().min(from.len());
            let (now, rest) = from.split_at(n);
            if let Some(place) = free.get_mut(..n) {
                place.copy_from_slice(now);
            }
            self.off += n;
            from = rest;
        }
    }
}

/// A sample a queue keeps, read where it lies.
pub(crate) struct Kept<'t> {
    table: &'t CacheTable,
    head: ChunkId,
    first: &'t [u8],
}

impl<'t> Kept<'t> {
    /// What the sample's header says: its kind, stamps, encoding and the lengths of its parts.
    pub(crate) fn head(&self) -> Option<SampleHead> {
        sample_head(self.first).map(read_head)
    }

    /// The parts `head` says the sample holds, where they lie across its chain: its encoding's
    /// schema, when it named one, its payload (empty for a Del and for a buffer of shared memory)
    /// and its attachment, when the put carried one.
    pub(crate) fn parts(
        &self,
        head: &SampleHead,
    ) -> (Option<ChainRun<'t>>, ChainRun<'t>, Option<ChainRun<'t>>) {
        let schema_len = head.schema.unwrap_or(0);
        let after_payload = schema_len.saturating_add(head.payload);
        (
            head.schema.map(|len| self.run(0, len)),
            self.run(schema_len, head.payload),
            head.attachment.map(|len| self.run(after_payload, len)),
        )
    }

    /// The payload's buffer of shared memory, when `head` says it is one.
    #[cfg(feature = "transport-shm")]
    pub(crate) fn shared(
        &self,
        head: &SampleHead,
    ) -> Option<&'t wz_session_core::extshm::ShmSendHandle> {
        if !head.shared {
            return None;
        }
        let at = self.table.place(self.head)?;
        // SAFETY: a kept sample that says it holds a handle holds one at this place, laid on its
        // alignment, until it is let go of, which needs the table this borrows mutably.
        Some(unsafe {
            &*at.as_ptr()
                .add(S_SHARED)
                .cast::<wz_session_core::extshm::ShmSendHandle>()
        })
    }

    /// The `len` bytes at `start` of the stream past the header.
    fn run(&self, start: usize, len: usize) -> ChainRun<'t> {
        ChainRun {
            table: self.table,
            head: self.head,
            start: start.saturating_add(SAMPLE_HEAD_BYTES - LINK_BYTES),
            len,
        }
    }
}

/// A part of a kept sample, lying across its chain: the slices it is cut into by the chunks, read
/// in order where they lie.
#[derive(Clone, Copy)]
pub(crate) struct ChainRun<'t> {
    table: &'t CacheTable,
    head: ChunkId,
    /// Where it starts in the stream of the chain.
    start: usize,
    len: usize,
}

// SAFETY: a run reads its chunks through a shared borrow of the table, under which nothing
// writes them, so it may be read from any thread the borrow reaches.
unsafe impl Sync for ChainRun<'_> {}

impl<'t> ChainRun<'t> {
    /// The bytes, when they lie in one chunk.
    pub(crate) fn flat(&self) -> Option<&'t [u8]> {
        let mut one = None;
        let mut slices = 0usize;
        self.each(&mut |slice| {
            slices += 1;
            one = Some(slice);
        });
        match slices {
            0 => Some(&[]),
            1 => one,
            _ => None,
        }
    }

    /// The run as a reply carries it: lent whole where it lies in one chunk, else walked.
    // Out of line: an answer reads a sample's schema, payload and attachment through this one body.
    #[inline(never)]
    pub(crate) fn as_run(&self) -> RunRef<'_> {
        match self.flat() {
            Some(bytes) => RunRef::Flat(bytes),
            None => RunRef::Walked(self),
        }
    }

    /// Call `each` with each slice in order: one for a part that lies in one chunk.
    // Out of line: a run is lent, tested for one chunk and walked through this one body.
    #[inline(never)]
    pub(crate) fn each(&self, each: &mut dyn FnMut(&'t [u8])) {
        let (mut at, mut skip, mut left) = (Some(self.head), self.start, self.len);
        while left != 0 {
            let Some(id) = at else {
                return;
            };
            let bytes = chained(self.table, id);
            at = after(self.table, id);
            let Some(here) = bytes.get(skip..) else {
                skip -= bytes.len();
                continue;
            };
            skip = 0;
            let (now, _) = here.split_at(here.len().min(left));
            if !now.is_empty() {
                each(now);
            }
            left -= now.len();
        }
    }
}

impl RunWalk for ChainRun<'_> {
    fn len(&self) -> usize {
        self.len
    }

    fn each(&self, f: &mut dyn FnMut(&[u8])) {
        ChainRun::each(self, &mut |slice| f(slice));
    }
}

#[cfg(test)]
mod tests;
