// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The memory caches keep their samples in (`CacheMemory`): a table of chunks under one lock of
//! its own, in which each cache declared there is a queue ([`CacheRows`]) and an advanced
//! subscriber's hold-back a share. Whoever keeps the memory says where its chunks lie: a session's,
//! which its caches and its subscribers' hold-backs share, lies where its keeper made it
//! ([`CacheMemory::make_in`]); one program's bytes, sized for one cache's own depth, are lent to it
//! ([`CacheMemory::lent`]). A cache reaches either the same way ([`CacheIn`]), and chooses what it
//! does with a sample it has no room for.
//!
//! Under [`Overflow::RefuseNew`] a put the cache could keep only by letting a kept sample go is
//! refused before it is sent, so what was kept is what was published, and a recovering subscriber
//! never misses a sample the publisher kept for it.
//!
//! The chunks are read and written under the memory's lock, and only until
//! [`CacheMemory::let_go`], after which no answer still running or starting reads them and a
//! program may take its bytes back.

use core::alloc::Layout;
use core::ptr::NonNull;

use wz_session_core::cache_chunk;
use wz_session_core::publish_options::PublishError;
use wz_session_core::query_sink::{QueryRef, ReplyOut};
use wz_session_core::sample::{SourceInfo, TimestampHint};

use super::chunks::{self, CacheTable};
use super::{CacheConfig, CacheRoom, CacheRows, SampleBody, TimeFilter};
use crate::sync::Mutex;

/// What a cache does with a sample it has no room for. A subscriber's hold-back reads it too, for a
/// sample its ring has no room for (`advanced_subscriber::HoldBack`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Overflow {
    /// Let its own oldest samples go for the new one, as zenoh's cache does.
    EvictOldest,
    /// Refuse the new sample before it is sent, keeping every sample it holds: the put answers
    /// [`PublishError::ExceedsCacheRoom`] and nothing goes out.
    RefuseNew,
}

/// The bytes of lent storage that hold `samples` samples (one at least) of `sample_bytes` each:
/// the bytes of a sample's payload, encoding schema and attachment together, a sample sent as a
/// buffer of shared memory taking none for its payload. `None` past the address space.
pub fn lent_span_bytes(samples: usize, sample_bytes: usize) -> Option<usize> {
    let chains = chunks::chunks_of_sample(sample_bytes)?.checked_mul(samples.max(1))?;
    // One chunk more holds the cache's queue.
    chunks::span_bytes(chains.checked_add(1)?)
}

/// The chunks caches keep their samples in, under one lock; see the module doc.
pub struct CacheMemory {
    /// The table over the chunks while they are the memory's: none once [`Self::let_go`] gave
    /// them back.
    table: Mutex<Option<CacheTable>>,
}

impl CacheMemory {
    /// The layout of a memory made in a place of its keeper's, before its chunks
    /// ([`Self::make_in`]), which lie after it on their own alignment.
    pub const HEAD: Layout = {
        let head = Layout::new::<Self>();
        let align = if head.align() > chunks::SPAN_ALIGN {
            head.align()
        } else {
            chunks::SPAN_ALIGN
        };
        match Layout::from_size_align(head.size().next_multiple_of(align), align) {
            Ok(laid) => laid,
            Err(_) => panic!("a memory's head has a layout"),
        }
    };

    /// A memory over `span`, which a program lends one cache, zeroed first: as many chunks as it
    /// holds. `None` for a span too short for the cache's queue and one sample's chunk, or not laid
    /// on a table's alignment, which is left as it was.
    ///
    /// # Safety
    /// `span` is valid for reads and writes, and nothing else reads or writes it, until
    /// [`Self::let_go`] returns or the memory is dropped.
    pub unsafe fn lent(span: NonNull<[u8]>) -> Option<Self> {
        let laid = (span.cast::<u8>().as_ptr() as usize).is_multiple_of(chunks::SPAN_ALIGN);
        if !laid || span.len() < chunks::span_bytes(2)? {
            return None;
        }
        // SAFETY: the caller's: the span is the memory's to write.
        unsafe { span.cast::<u8>().as_ptr().write_bytes(0, span.len()) };
        // SAFETY: as above; nothing else holds the bytes, which are zero now.
        let table = unsafe { chunks::lent_table(span) }?;
        Some(Self {
            table: Mutex::new(Some(table)),
        })
    }

    /// Make a memory at the start of `place`, over as many chunks as the rest of it holds past
    /// [`Self::HEAD`], every one free: a memory of no chunk where it holds none. Laid over chunks
    /// that are zero already, so none of their bytes is written and one no cache takes never is.
    ///
    /// # Safety
    /// `place` is zero, at least [`Self::HEAD`] long and aligned as it is, valid for reads and
    /// writes, and nothing else reads or writes it while the memory made there stands.
    pub unsafe fn make_in(place: NonNull<[u8]>) -> NonNull<Self> {
        let head = place.cast::<u8>();
        let table = place
            .len()
            .checked_sub(Self::HEAD.size())
            .and_then(cache_chunk::plan_of)
            .and_then(|plan| {
                // SAFETY: the caller's: the place is longer than its head by the plan's chunks,
                // which are zero and the memory's alone; they start past the head, on a chunk's
                // alignment, which the head's layout is laid by.
                unsafe { CacheTable::over(head.add(Self::HEAD.size()), &plan) }
            });
        let memory = head.cast::<Self>();
        // SAFETY: the caller's: the place holds the head, aligned for it, the memory's to write.
        unsafe {
            memory.write(Self {
                table: Mutex::new(table),
            });
        }
        memory
    }

    /// Call `with` with the memory's table, under its lock; nothing once its chunks were let go
    /// of, or for a memory of none.
    pub(super) fn with_table<R>(&self, with: impl FnOnce(&mut CacheTable) -> R) -> Option<R> {
        self.table.lock_called().as_mut().map(with)
    }

    /// A cache of `config`'s depth (one sample at least) declared in the memory, doing `overflow`
    /// with a sample it has no room for; `None` when no chunk is free for the cache's queue.
    pub fn declare(&self, config: CacheConfig, overflow: Overflow) -> Option<CacheRows> {
        self.with_table(|table| CacheRows::declare(config, overflow, table))?
    }

    /// `chunks` of the memory's free chunks, taken whole or not at all for one holder, who takes
    /// and gives among them with no lock of the memory's until it gives them back
    /// ([`Self::release`]).
    pub fn reserve(&self, chunks: usize) -> Option<CacheTable> {
        self.with_table(|table| table.reserve(chunks))?
    }

    /// Give back a share [`Self::reserve`] took; how many chunks came back.
    pub fn release(&self, share: CacheTable) -> usize {
        self.with_table(|table| table.release(share)).unwrap_or(0)
    }

    /// How many of the memory's chunks are free.
    pub fn free(&self) -> usize {
        self.with_table(|table| table.free()).unwrap_or(0)
    }

    /// Give the chunks back, every cache there retracted first: once this returns no answer reads
    /// them, one under way having finished under the lock, and the memory keeps and answers
    /// nothing. Again, it does nothing.
    pub fn let_go(&self) {
        drop(self.table.lock_called().take());
    }
}

/// A [`CacheMemory`] by its address, as the data of what reaches it: a cache's row, a
/// subscriber's part.
#[derive(Clone, Copy, Debug)]
pub struct CacheMemoryAt(NonNull<CacheMemory>);

// SAFETY: the memory is shareable across threads (its lock guards the table), and it stands while
// this or a copy of it is used (`Self::new`).
unsafe impl Send for CacheMemoryAt {}
// SAFETY: as `Send`.
unsafe impl Sync for CacheMemoryAt {}

impl CacheMemoryAt {
    /// The memory at `memory`.
    ///
    /// # Safety
    /// The memory stands where it is while this or a copy of it is used.
    pub unsafe fn new(memory: NonNull<CacheMemory>) -> Self {
        Self(memory)
    }

    /// The memory.
    pub fn get(&self) -> &CacheMemory {
        // SAFETY: `Self::new`'s: the memory stands while this is used.
        unsafe { self.0.as_ref() }
    }
}

/// A cache in the memory it was declared in, as data of its publisher's row: the one reach its
/// puts, its queryable's answer and its retraction share, wherever the memory lies.
#[derive(Clone, Copy, Debug)]
pub struct CacheIn {
    rows: CacheRows,
    memory: CacheMemoryAt,
}

impl CacheIn {
    /// The cache `rows`, declared in `memory` ([`CacheMemory::declare`]).
    pub fn new(rows: CacheRows, memory: CacheMemoryAt) -> Self {
        Self { rows, memory }
    }

    /// Admit `body`, asked before the put takes a time or a number: the room it will be kept in,
    /// taken now, so no other cache's put takes it before it is kept, which the put keeps
    /// ([`Self::keep`]) or withdraws ([`Self::withdraw`]) once. Refused with
    /// [`PublishError::ExceedsCacheRoom`] when the cache cannot keep it, or its memory's chunks
    /// were let go of: the put then sends nothing, as a sample sent and not kept would leave empty
    /// a recovering subscriber's `get` that upstream's cache answers.
    pub fn check_room(&self, body: &SampleBody<'_>) -> Result<CacheRoom, PublishError> {
        self.memory
            .get()
            .with_table(|table| self.rows.check_room(table, body))
            .unwrap_or(Err(PublishError::ExceedsCacheRoom))
    }

    /// Give back the room [`Self::check_room`] took for a put that failed after it and keeps
    /// nothing.
    pub fn withdraw(&self, room: CacheRoom) {
        self.memory
            .get()
            .with_table(|table| self.rows.withdraw(table, room));
    }

    /// Keep a sample a put published, with the stamps it went out with, in the room it was
    /// admitted to, letting the cache's own oldest go past its depth.
    pub fn keep(
        &self,
        room: CacheRoom,
        body: SampleBody<'_>,
        source_info: Option<&SourceInfo>,
        timestamp: &TimestampHint,
    ) {
        self.memory.get().with_table(|table| {
            self.rows.keep(table, room, body, source_info, timestamp);
        });
    }

    /// Answer one query out of the cache's samples, every one on its publisher's key `keyexpr`, as
    /// a store's handler does ([`super::CacheStore::query_handler_reading`]): `now_ntp64` is the
    /// wall clock's reading the `_time` filter resolves against, and `filter` reads a `_time`
    /// selector. A cache whose memory let its chunks go answers nothing.
    pub fn answer<F: TimeFilter>(
        &self,
        keyexpr: &str,
        view: &QueryRef<'_>,
        out: &mut dyn ReplyOut,
        now_ntp64: u64,
        filter: &F,
    ) {
        self.memory.get().with_table(|table| {
            self.rows
                .answer(table, keyexpr, view, out, now_ntp64, filter);
        });
    }

    /// How many samples the cache holds.
    pub fn len(&self) -> usize {
        self.memory
            .get()
            .with_table(|table| self.rows.live(table))
            .unwrap_or(0)
    }

    /// True when the cache holds no samples.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Let every sample of the cache go and give its queue back, so their chunks serve the
    /// memory's other caches: what its publisher does, once, as it is retracted.
    pub fn retract(self) {
        self.memory
            .get()
            .with_table(|table| self.rows.retract(table));
    }

    /// Retract a cache alone in its memory, and let the memory's chunks go
    /// ([`CacheMemory::let_go`]): what its publisher does before its program takes the bytes back.
    pub fn let_go(self) {
        self.retract();
        self.memory.get().let_go();
    }
}
