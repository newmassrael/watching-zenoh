// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A cache's samples as chains of fixed chunks of a pool
//! ([`ChunkPool`](wz_heap::chunks::ChunkPool)), each cache a queue of
//! its own: what a session's caches keep in the pool its open lays, and what a cache over bytes
//! a program lent keeps in a pool of those bytes.
//!
//! A cache's queue lies in one chunk, taken when the cache is declared: the first and the last of
//! its samples, how many it keeps and how many puts it admitted that are not kept yet. A sample is
//! a chain ([`ChunkPool::take_chain`](wz_heap::chunks::ChunkPool::take_chain)). Its first chunk holds, after the table's link, the link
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

use core::ptr::NonNull;

use wz_heap::chunks::{ChunkId, ChunkSpan, LINK_BYTES};
use wz_session_core::bounded::ZeroEmpty;
use wz_session_core::byte_run::{ChainRun, RunRef};
#[cfg(feature = "transport-shm")]
use wz_session_core::cache_chunk::SAMPLE_SHARED as S_SHARED;
pub(crate) use wz_session_core::cache_chunk::{CacheTable, ALIGN, CHUNK_BYTES, SAMPLE_HEAD_BYTES};
use wz_session_core::cache_chunk::{SAMPLE_HEAD as S_SAMPLE, SAMPLE_NEXT as S_NEXT};
use wz_session_core::publish_options::PublishError;
use wz_session_core::reliability::Reliability;
use wz_session_core::sample::{SourceInfo, TimestampHint};

use super::{Overflow, SampleBody};
use crate::sample_head::{read_head, write_head, HeadIn, SampleHead, HEAD_BYTES as OWN_HEAD_BYTES};
use crate::walked::WalkedSample;

/// A queue, at the start of the chunk its table lent it: its samples, oldest first, and how many
/// puts it admitted that are not yet kept or withdrawn.
#[derive(Default)]
struct Queue {
    chain: Chain,
    admitted: u32,
}

// A queue lies in a chunk of its pool, which holds a sample's header ([`holds_samples`]).
const _: () = assert!(
    core::mem::size_of::<Queue>() <= SAMPLE_HEAD_BYTES && core::mem::align_of::<Queue>() <= ALIGN
);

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
    if !(base.as_ptr() as usize).is_multiple_of(SPAN_ALIGN) {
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

/// The bytes of chunk `id`, to read: nothing for an index of no chunk.
fn chunk(table: &CacheTable, id: ChunkId) -> &[u8] {
    table.bytes(id)
}

/// The chunk after `id` in its chain.
fn after(table: &CacheTable, id: ChunkId) -> Option<ChunkId> {
    ChunkSpan::of(table).after(id)
}

/// Records linked one after another through the word each first chunk keeps after the table's
/// link: a cache's samples, oldest first, and the samples one source of a subscriber holds back,
/// in key order, as zenoh-pico's per-source sorted map heads its samples. One list for both: a
/// cache keeps its chain in its queue's chunk, a source in its row.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Chain {
    /// The first record.
    first: Option<ChunkId>,
    /// The last record.
    last: Option<ChunkId>,
    /// How many records the chain holds.
    len: u32,
}

// SAFETY: a chunk or none is a word whose zero is none (`ChunkId::of_word`), so zeroes are the
// chain of no record.
unsafe impl ZeroEmpty for Chain {}

impl Chain {
    /// How many records the chain holds.
    pub(crate) fn len(&self) -> usize {
        self.len as usize
    }

    /// The first record.
    pub(crate) fn first(&self) -> Option<ChunkId> {
        self.first
    }

    /// The record after `id` in its chain, read in `chunks`.
    // Out of line: every walk of a cache's queue and of a source's chain steps through this one
    // body.
    #[inline(never)]
    pub(crate) fn next(chunks: ChunkSpan<'_>, id: ChunkId) -> Option<ChunkId> {
        ChunkId::of_word(get_u32(chunks.bytes(id), S_NEXT))
    }

    /// Link the record `id` after `before`, a record of the chain, or first for `None`.
    // Out of line: a cache's keep and a source's hold link through this one body.
    #[inline(never)]
    pub(crate) fn link_after(
        &mut self,
        table: &mut CacheTable,
        before: Option<ChunkId>,
        id: ChunkId,
    ) {
        let chunks = ChunkSpan::of(table);
        let after = match before {
            Some(before) => Self::next(chunks, before),
            None => self.first(),
        };
        // SAFETY: the table is borrowed mutably for the call, so nothing else reaches its chunks.
        unsafe {
            set_next(chunks, id, after);
            match before {
                Some(before) => set_next(chunks, before, Some(id)),
                None => self.first = Some(id),
            }
        }
        if after.is_none() {
            self.last = Some(id);
        }
        self.len = self.len.saturating_add(1);
    }

    /// Link the record `id` last.
    pub(crate) fn push(&mut self, table: &mut CacheTable, id: ChunkId) {
        self.link_after(table, self.last, id);
    }

    /// Take the record `id` out of the chain: `false`, changing nothing, when it holds no such
    /// record.
    // Out of line: a cache's eviction and a source's hand-on, drain and let-go unlink through this
    // one body.
    #[inline(never)]
    pub(crate) fn unlink(&mut self, table: &mut CacheTable, id: ChunkId) -> bool {
        let chunks = ChunkSpan::of(table);
        let (mut before, mut at) = (None, self.first());
        for _ in 0..self.len {
            let Some(here) = at else {
                return false;
            };
            let after = Self::next(chunks, here);
            if here == id {
                match before {
                    // SAFETY: as `Self::link_after`'s.
                    Some(before) => unsafe { set_next(chunks, before, after) },
                    None => self.first = after,
                }
                if after.is_none() {
                    self.last = before;
                }
                self.len -= 1;
                return true;
            }
            (before, at) = (Some(here), after);
        }
        false
    }

    /// Take the first record out of the chain.
    pub(crate) fn pop(&mut self, table: &mut CacheTable) -> Option<ChunkId> {
        let first = self.first()?;
        self.unlink(table, first).then_some(first)
    }
}

/// Make `next` the record after `id` in its chain.
///
/// # Safety
/// Nothing else reaches the first chunk of `id` during the call.
unsafe fn set_next(chunks: ChunkSpan<'_>, id: ChunkId, next: Option<ChunkId>) {
    // SAFETY: the caller's.
    set_u32(
        unsafe { chunks.bytes_mut(id) },
        S_NEXT,
        ChunkId::word_of(next),
    );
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

/// Whether the table's chunks hold a sample's header, each on its alignment: what a queue in it
/// needs.
fn holds_samples(table: &CacheTable) -> bool {
    let size = table.size();
    table.capacity() != 0 && size >= SAMPLE_HEAD_BYTES && size.is_multiple_of(ALIGN)
}

/// How many of the table's chunks a chain of `stream` bytes takes.
fn chunks_for(table: &CacheTable, stream: usize) -> usize {
    match table.size().checked_sub(LINK_BYTES) {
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
        if !holds_samples(table) {
            return None;
        }
        let queue = table.take()?;
        if !(chunk(table, queue).as_ptr() as usize).is_multiple_of(ALIGN) {
            table.give(queue);
            return None;
        }
        let declared = Self {
            queue,
            max_samples: word(max_samples.max(1)),
        };
        // SAFETY: the chunk was taken for the queue alone, holds one and is laid on its alignment
        // (above); nothing lies in it yet.
        unsafe { declared.at(table).write(Queue::default()) };
        Some(declared)
    }

    /// Let every sample go and give the queue's chunk back: the cache's publisher is retracted.
    pub(crate) fn retract(self, table: &mut CacheTable) {
        while self.evict_oldest(table) {}
        table.give(self.queue);
    }

    /// How many samples the queue keeps.
    pub(crate) fn len(&self, table: &CacheTable) -> usize {
        // SAFETY: `Self::at`'s; read whole, for this call alone.
        unsafe { (*self.at(table)).chain }.len()
    }

    /// Where the queue lies in its chunk, from its declaration to its retraction: read and written
    /// there, by its table's one holder, for one step at a time. No other step reaches the chunk,
    /// so a reference formed to a field of it lives beside the table's.
    fn at(&self, table: &CacheTable) -> *mut Queue {
        match table.place(self.queue) {
            Some(at) => at.cast::<Queue>().as_ptr(),
            // SAFETY: the chunk is one of the table's, which lent it at the declaration.
            None => unsafe { core::hint::unreachable_unchecked() },
        }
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
        let need = chunks_for(table, stream);
        if need > table.capacity() {
            return Err(PublishError::ExceedsCacheRoom);
        }
        match overflow {
            Overflow::RefuseNew => {
                let (kept, admitted) = (self.len(table), self.admitted(table));
                if kept.saturating_add(admitted) >= self.max_samples as usize || table.free() < need
                {
                    return Err(PublishError::ExceedsCacheRoom);
                }
            }
            Overflow::EvictOldest => {
                if table.free() < need {
                    if table.free().saturating_add(self.held(table)) < need {
                        return Err(PublishError::ExceedsCacheRoom);
                    }
                    while table.free() < need && self.evict_oldest(table) {}
                }
            }
        }
        let head = table
            .take_chain(stream)
            .ok_or(PublishError::ExceedsCacheRoom)?;
        // SAFETY: `Self::at`'s.
        unsafe { (*self.at(table)).admitted += 1 };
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
        body: &SampleBody<'_>,
        source_info: Option<&SourceInfo>,
        timestamp: &TimestampHint,
    ) {
        self.settle(table);
        while self.len(table) >= self.max_samples as usize && self.evict_oldest(table) {}
        let head = reserved.head;
        write_sample(table, head, body, source_info, timestamp);
        let queue = self.at(table);
        // SAFETY: `Self::at`'s; the chain writes the samples' chunks and its own words alone.
        unsafe { (*queue).chain.push(table, head) };
    }

    /// Call `each` with every sample the queue keeps, oldest first, read where it lies.
    pub(crate) fn each<'t>(&self, table: &'t CacheTable, each: &mut dyn FnMut(Kept<'t>)) {
        // SAFETY: `Self::at`'s; read whole, for this line alone.
        let chain = unsafe { (*self.at(table)).chain };
        let mut at = chain.first();
        for _ in 0..chain.len() {
            let Some(head) = at else {
                return;
            };
            at = Chain::next(ChunkSpan::of(table), head);
            each(Kept { table, head });
        }
    }

    /// How many puts were admitted and are not yet kept or withdrawn.
    fn admitted(&self, table: &CacheTable) -> usize {
        // SAFETY: `Self::at`'s.
        unsafe { (*self.at(table)).admitted as usize }
    }

    /// One admitted put is kept or withdrawn.
    fn settle(&self, table: &mut CacheTable) {
        // SAFETY: `Self::at`'s; the reference is formed and read for this call alone.
        let admitted = unsafe { &mut (*self.at(table)).admitted };
        *admitted = admitted.saturating_sub(1);
    }

    /// How many chunks the queue's samples hold: what letting all of them go frees.
    fn held(&self, table: &CacheTable) -> usize {
        let mut held = 0usize;
        self.each(table, &mut |kept| {
            let mut at = Some(kept.head);
            while let Some(id) = at {
                held = held.saturating_add(1);
                at = after(table, id);
            }
        });
        held
    }

    /// Let the queue's oldest sample go and give its chain back; `false` when it keeps none.
    fn evict_oldest(&self, table: &mut CacheTable) -> bool {
        let queue = self.at(table);
        // SAFETY: `Self::at`'s; the chain writes the samples' chunks and its own words alone.
        let Some(oldest) = (unsafe { (*queue).chain.pop(table) }) else {
            return false;
        };
        drop_shared(table, oldest);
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
    let sample = head_in(body, source_info, timestamp);
    fn flat(part: Option<&[u8]>) -> RunRef<'_> {
        part.map_or(RunRef::EMPTY, RunRef::of)
    }
    // SAFETY: the chain was taken for this sample, its stream whole, and the table is borrowed
    // mutably, so nothing else reaches its chunks.
    unsafe {
        write_record(
            ChunkSpan::of(table),
            head,
            S_SAMPLE,
            SAMPLE_HEAD_BYTES - LINK_BYTES,
            &sample,
            &[
                flat(schema),
                RunRef::of(body.payload),
                flat(body.attachment),
            ],
        );
    }
}

/// The header of a cache's sample `body`, sent with `source_info` and `timestamp`: what a cache in
/// chunks and one on the heap write before the sample's parts.
pub(crate) fn head_in<'a>(
    body: &SampleBody<'_>,
    source_info: Option<&'a SourceInfo>,
    timestamp: &'a TimestampHint,
) -> HeadIn<'a> {
    HeadIn {
        kind: body.kind,
        payload: body.payload.len(),
        attachment: body.attachment.map(<[u8]>::len),
        encoding: body.encoding.map(|encoding| encoding.packed_id),
        schema: body
            .encoding
            .and_then(|encoding| encoding.schema)
            .map(<[u8]>::len),
        source_info,
        timestamp: Some(timestamp),
        qos: None,
        reliability: Reliability::Reliable,
        #[cfg(feature = "transport-shm")]
        shared: body.shared.is_some(),
        #[cfg(not(feature = "transport-shm"))]
        shared: false,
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
    chunks: ChunkSpan<'_>,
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
    pub(crate) unsafe fn put(&mut self, chunks: ChunkSpan<'_>, mut from: &[u8]) {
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
            ChunkSpan::of(self.table),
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
    /// Of no byte where the header names no schema.
    pub(crate) schema: ChainRun<'t>,
    pub(crate) payload: ChainRun<'t>,
    /// Of no byte where the header names no attachment.
    pub(crate) attachment: ChainRun<'t>,
}

/// The record whose chain `id` heads in `chunks`: its header at `head_at` of its first chunk, its
/// stream from `stream_at` past that chunk's link, `key` bytes of key first, then the schema, the
/// payload and the attachment its header says it holds; `None` for a chunk short of a header.
// Out of line: a cached sample and a held-back one are read through this one body.
#[inline(never)]
pub(crate) fn read_record(
    chunks: ChunkSpan<'_>,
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
        schema: run(key, head.schema.unwrap_or(0)),
        payload: run(after_schema, head.payload),
        attachment: run(after_payload, head.attachment.unwrap_or(0)),
        head,
    })
}

impl RecordRuns<'_> {
    /// The record as a sample over its parts, each lent where it lies along its chain: the one
    /// form a held-back sample is handed on in and a cached one answered from. A record that
    /// keeps no key reads as a sample of an empty one.
    // Out of line: the hold-back's drain, its walk of a chain and a cache's answer each lay a
    // record as a sample, field by field.
    #[inline(never)]
    pub(crate) fn sample(&self) -> WalkedSample<'_> {
        let head = &self.head;
        WalkedSample {
            lent: None,
            #[cfg(feature = "advanced-recovery")]
            keyexpr: self.keyexpr.run(),
            #[cfg(not(feature = "advanced-recovery"))]
            keyexpr: RunRef::EMPTY,
            payload: self.payload.run(),
            kind: head.kind,
            encoding: head
                .encoding
                .map(|packed_id| (packed_id, head.schema.map(|_| self.schema.run()))),
            attachment: head.attachment.map(|_| self.attachment.run()),
            source_info: head.source_info.as_ref(),
            timestamp: head
                .timestamp
                .as_ref()
                .map(|stamp| (stamp.time, stamp.zid_prefix())),
            qos: head.qos,
            reliability: head.reliability,
        }
    }
}

#[cfg(test)]
mod tests;
