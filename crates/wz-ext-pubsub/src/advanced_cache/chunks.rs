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

use core::marker::PhantomData;
use core::ptr::NonNull;

use wz_session_core::byte_run::{RunRef, RunWalk};
#[cfg(feature = "transport-shm")]
use wz_session_core::cache_chunk::SAMPLE_SHARED as S_SHARED;
pub(crate) use wz_session_core::cache_chunk::{
    CacheTable, ALIGN, CHUNK_BYTES, CLASSES as CACHE_CLASSES, SAMPLE_HEAD_BYTES,
};
use wz_session_core::cache_chunk::{SAMPLE_HEAD as S_SAMPLE, SAMPLE_NEXT as S_NEXT};
use wz_session_core::chunks::{ChunkId, LINK_BYTES};
use wz_session_core::publish_options::PublishError;
use wz_session_core::reliability::Reliability;
use wz_session_core::sample::{SourceInfo, TimestampHint};

use super::{Overflow, SampleBody};
use crate::sample_head::{read_head, write_head, HeadIn, SampleHead, HEAD_BYTES as OWN_HEAD_BYTES};

/// The link that names no chunk: the end of a queue.
const NONE: u32 = u32::MAX;

// A queue, at these offsets of its chunk, which it holds whole.
const Q_FIRST: usize = 0;
const Q_LAST: usize = 4;
const Q_COUNT: usize = 8;
const Q_ADMITTED: usize = 12;
/// The bytes of a queue.
const QUEUE_BYTES: usize = 16;

/// What the bytes a program lends a cache of its own are laid on: a chunk's alignment.
pub(crate) const SPAN_ALIGN: usize = ALIGN;

/// The bytes of a span whose table holds `chunks` chunks; `None` past the address space.
pub(crate) const fn span_bytes(chunks: usize) -> Option<usize> {
    wz_session_core::cache_chunk::span_of(chunks)
}

/// How many chunks a sample of `sample_bytes` bytes of schema, payload and attachment takes.
pub(crate) const fn chunks_of_sample(sample_bytes: usize) -> Option<usize> {
    match (SAMPLE_HEAD_BYTES - LINK_BYTES).checked_add(sample_bytes) {
        Some(stream) => Some(stream.div_ceil(CHUNK_BYTES - LINK_BYTES)),
        None => None,
    }
}

/// The table of bytes a program lent a cache of its own, every chunk free: as many chunks as the
/// bytes hold whole; `None` for bytes not on a chunk's alignment or short of one chunk.
///
/// # Safety
/// The bytes are zero, valid for reads and writes, and used by nothing but the table and the
/// chains it hands out while the table lives.
pub(crate) unsafe fn lent_table(span: NonNull<[u8]>) -> Option<CacheTable> {
    let base = span.cast::<u8>();
    if (base.as_ptr() as usize) % SPAN_ALIGN != 0 {
        return None;
    }
    let plan = wz_session_core::cache_chunk::plan_of(span.len())?;
    // SAFETY: the caller's; the plan's chunks lie in the span, which holds them whole.
    unsafe { CacheTable::over(base, &plan) }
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

/// The bytes of chunk `id`, to read: nothing for an index of no chunk.
fn chunk(table: &CacheTable, id: ChunkId) -> &[u8] {
    Chunks::of(table).bytes(id)
}

/// The bytes of chunk `id`, to write: nothing for an index of no chunk.
fn chunk_mut(table: &mut CacheTable, id: ChunkId) -> &mut [u8] {
    // SAFETY: the table is borrowed mutably, so no other slice of its chunks is formed meanwhile.
    unsafe { Chunks::of(table).bytes_mut(id) }
}

/// The chunk after `id` in its chain.
fn after(table: &CacheTable, id: ChunkId) -> Option<ChunkId> {
    Chunks::of(table).after(id)
}

// Every table of cached or held samples is of one class, whose chunks lie one after another, so
// where a chunk lies is its index times the chunk's bytes.
const _: () = assert!(CACHE_CLASSES == 1);

/// Where the chunks of a table lie, read once from it: what a chain is read and written through
/// by its holder, with no borrow of the table, whose free list another holder may change
/// meanwhile. A chunk is reached only by the holder of the chain it is of.
#[derive(Clone, Copy)]
pub(crate) struct Chunks<'t> {
    first: NonNull<u8>,
    size: usize,
    count: usize,
    _table: PhantomData<&'t CacheTable>,
}

impl<'t> Chunks<'t> {
    /// The chunks of `table`, standing while it is borrowed.
    pub(crate) fn of(table: &'t CacheTable) -> Self {
        Self {
            first: table
                .place(ChunkId::from_index(0))
                .unwrap_or(NonNull::dangling()),
            size: table.size(0),
            count: table.capacity(0),
            _table: PhantomData,
        }
    }

    /// The chunks of `table` for as long as its reader says.
    ///
    /// # Safety
    /// The chunks stand, and the table is not laid again, for as long as the answer or anything
    /// made of it is read.
    // The hold-back alone keeps its chunks past a borrow of its table.
    #[cfg(feature = "advanced-recovery")]
    pub(crate) unsafe fn standing(table: &CacheTable) -> Chunks<'static> {
        let chunks = Chunks::of(table);
        Chunks {
            first: chunks.first,
            size: chunks.size,
            count: chunks.count,
            _table: PhantomData,
        }
    }

    /// Whether `address` lies in the chunks.
    #[cfg(feature = "advanced-recovery")]
    pub(crate) fn holds(&self, address: usize) -> bool {
        let start = self.first.as_ptr() as usize;
        (start..start.saturating_add(self.count.saturating_mul(self.size))).contains(&address)
    }

    /// The first byte of chunk `id`; `None` for an index of no chunk.
    fn place(&self, id: ChunkId) -> Option<NonNull<u8>> {
        // SAFETY: the index is below the count, so the chunk lies in the table's span.
        (id.index() < self.count)
            .then(|| unsafe { self.first.add(id.index().wrapping_mul(self.size)) })
    }

    /// The bytes of chunk `id`, to read: nothing for an index of no chunk.
    // Out of line: every walk of a queue or a chain reads its chunks through this one body.
    #[inline(never)]
    pub(crate) fn bytes(&self, id: ChunkId) -> &'t [u8] {
        match self.place(id) {
            // SAFETY: the chunk lies in the table's span, and its holder reads it while nothing
            // writes it.
            Some(at) => unsafe { core::slice::from_raw_parts(at.as_ptr(), self.size) },
            None => &[],
        }
    }

    /// The bytes of chunk `id`, to write: nothing for an index of no chunk.
    ///
    /// # Safety
    /// The chunk is of a chain the caller holds, and no other reference to its bytes lives while
    /// the answer does.
    // Out of line: every write of a queue or a chain reaches its chunks through this one body.
    #[inline(never)]
    pub(crate) unsafe fn bytes_mut(&self, id: ChunkId) -> &'t mut [u8] {
        match self.place(id) {
            // SAFETY: as `Self::bytes`'s, and the caller's: the bytes are reached through this
            // slice alone.
            Some(at) => unsafe { core::slice::from_raw_parts_mut(at.as_ptr(), self.size) },
            None => &mut [],
        }
    }

    /// The bytes chunk `id` of a chain holds after its link, to read.
    fn chained(&self, id: ChunkId) -> &'t [u8] {
        self.bytes(id).get(LINK_BYTES..).unwrap_or_default()
    }

    /// The chunk after `id` in its chain: the link at its start, `None` at the chain's end.
    // Out of line: one body for every step along a chain.
    #[inline(never)]
    pub(crate) fn after(&self, id: ChunkId) -> Option<ChunkId> {
        let link = get_u32(self.bytes(id), 0);
        ((link as usize) < self.count).then(|| ChunkId::from_index(link))
    }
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
            at = linked(get_u32(chunk(table, head), S_NEXT));
            each(Kept { table, head });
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
    if chunk(table, head)
        .get(S_SAMPLE..)
        .and_then(<[u8]>::first_chunk::<OWN_HEAD_BYTES>)
        .is_some_and(|sample| read_head(sample).shared)
    {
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
    set_u32(chunk_mut(table, head), S_NEXT, NONE);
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
    let sample = HeadIn {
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
    };
    fn flat(part: Option<&[u8]>) -> RunRef<'_> {
        part.map_or(RunRef::EMPTY, RunRef::Flat)
    }
    // SAFETY: the chain was taken for this sample, its stream whole, and the table is borrowed
    // mutably, so nothing else reaches its chunks.
    unsafe {
        write_record(
            Chunks::of(table),
            head,
            S_SAMPLE,
            SAMPLE_HEAD_BYTES - LINK_BYTES,
            &sample,
            &[
                flat(schema),
                RunRef::Flat(body.payload),
                flat(body.attachment),
            ],
        );
    }
}

/// Write the record whose chain `id` heads in `chunks`: `head` at `head_at` of its first chunk,
/// then `parts` one after another as its stream from `stream_at` past that chunk's link.
///
/// # Safety
/// The chain was taken for this record, its stream whole, and nothing else reaches its chunks
/// during the call.
// Out of line: a cached sample and a held-back one are written through this one body.
#[inline(never)]
pub(crate) unsafe fn write_record(
    chunks: Chunks<'_>,
    id: ChunkId,
    head_at: usize,
    stream_at: usize,
    head: &HeadIn<'_>,
    parts: &[RunRef<'_>],
) {
    // SAFETY: the caller's.
    let first = unsafe { chunks.bytes_mut(id) };
    if let Some(at) = first
        .get_mut(head_at..)
        .and_then(<[u8]>::first_chunk_mut::<OWN_HEAD_BYTES>)
    {
        write_head(at, head);
    }
    let mut stream = Stream::at(id, stream_at);
    for part in parts {
        // SAFETY: the caller's; the header's slice is not used past here.
        part.each(&mut |slice| unsafe { stream.put(chunks, slice) });
    }
}

/// Where the next byte of a chain's stream is written: a chunk of the chain and the offset in the
/// bytes it holds after its link.
pub(crate) struct Stream {
    at: Option<ChunkId>,
    off: usize,
}

impl Stream {
    /// The stream of the chain `head` names, `off` bytes past its first chunk's link.
    pub(crate) fn at(head: ChunkId, off: usize) -> Self {
        Self {
            at: Some(head),
            off,
        }
    }

    /// Write `from` here and move past it, across as many chunks as it takes: the chain was taken
    /// for the whole stream, so it ends where the stream does.
    ///
    /// # Safety
    /// The chain is the caller's, and no other reference to its chunks lives during the call.
    // Out of line: a cached sample's parts and a held record's are written through this one body.
    #[inline(never)]
    pub(crate) unsafe fn put(&mut self, chunks: Chunks<'_>, mut from: &[u8]) {
        while !from.is_empty() {
            let Some(id) = self.at else {
                return;
            };
            // SAFETY: the caller's.
            let room = unsafe { chunks.bytes_mut(id) }
                .get_mut(LINK_BYTES..)
                .unwrap_or_default();
            let Some(free) = room.get_mut(self.off..).filter(|free| !free.is_empty()) else {
                self.at = chunks.after(id);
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
}

impl<'t> Kept<'t> {
    /// The sample's header and its parts where they lie across its chain: no key, which is its
    /// publisher's; its encoding's schema, when it named one, its payload (empty for a Del and for
    /// a buffer of shared memory) and its attachment, when the put carried one.
    pub(crate) fn record(&self) -> Option<RecordRuns<'t>> {
        read_record(
            Chunks::of(self.table),
            self.head,
            S_SAMPLE,
            SAMPLE_HEAD_BYTES - LINK_BYTES,
            0,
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
}

/// A record's header and where each of its parts lies across its chain: a sample a cache keeps
/// and one a subscriber holds back, read alike.
pub(crate) struct RecordRuns<'t> {
    pub(crate) head: SampleHead,
    /// Empty for a record that keeps no key; only a held-back one does.
    #[cfg(feature = "advanced-recovery")]
    pub(crate) keyexpr: ChainRun<'t>,
    pub(crate) schema: Option<ChainRun<'t>>,
    pub(crate) payload: ChainRun<'t>,
    pub(crate) attachment: Option<ChainRun<'t>>,
}

/// The record whose chain `id` heads in `chunks`: its header at `head_at` of its first chunk, its
/// stream from `stream_at` past that chunk's link, `key` bytes of key first, then the schema, the
/// payload and the attachment its header says it holds; `None` for a chunk short of a header.
// Out of line: a cached sample and a held-back one are read through this one body.
#[inline(never)]
pub(crate) fn read_record(
    chunks: Chunks<'_>,
    id: ChunkId,
    head_at: usize,
    stream_at: usize,
    key: usize,
) -> Option<RecordRuns<'_>> {
    let head = read_head(
        chunks
            .bytes(id)
            .get(head_at..)?
            .first_chunk::<OWN_HEAD_BYTES>()?,
    );
    let run = |at: usize, len: usize| ChainRun::of(chunks, id, stream_at.saturating_add(at), len);
    let after_schema = key.saturating_add(head.schema.unwrap_or(0));
    let after_payload = after_schema.saturating_add(head.payload);
    Some(RecordRuns {
        #[cfg(feature = "advanced-recovery")]
        keyexpr: run(0, key),
        schema: head.schema.map(|len| run(key, len)),
        payload: run(after_schema, head.payload),
        attachment: head.attachment.map(|len| run(after_payload, len)),
        head,
    })
}

/// A part of a kept sample, lying across its chain: the slices it is cut into by the chunks, read
/// in order where they lie.
#[derive(Clone, Copy)]
pub(crate) struct ChainRun<'t> {
    chunks: Chunks<'t>,
    head: ChunkId,
    /// Where it starts in the stream of the chain.
    start: usize,
    len: usize,
}

// SAFETY: a run reads chunks of a chain its holder keeps unwritten for `'t`, so it may be read from
// any thread that reaches it.
unsafe impl Sync for ChainRun<'_> {}

impl<'t> ChainRun<'t> {
    /// The `len` bytes at `start` of the stream of the chain `head` names, past its links.
    pub(crate) fn of(chunks: Chunks<'t>, head: ChunkId, start: usize, len: usize) -> Self {
        Self {
            chunks,
            head,
            start,
            len,
        }
    }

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
            let bytes = self.chunks.chained(id);
            at = self.chunks.after(id);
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
