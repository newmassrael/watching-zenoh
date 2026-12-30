// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The memory caches keep their samples in (`CacheMemory`): an arena under one lock of its own, in
//! which each cache declared there is a queue ([`CacheRows`]). Whoever keeps the memory says where
//! its bytes lie: a session's, which its caches share, lies where its keeper made it
//! ([`CacheMemory::make_in`]); one program's bytes, sized for one cache's own depth, are lent to it
//! ([`CacheMemory::lent`]). A cache reaches either the same way ([`CacheIn`]), and chooses what it
//! does with a sample it has no room for.
//!
//! The caches of one memory share its bytes evenly: one keeps more than its share while a block is
//! free, and where none is the one furthest past its share lets its oldest go.
//!
//! A session's borrows the bytes its subscribers have for holding samples back and none holds
//! ([`SparePlaces`]) before any cache lets a sample go, and its shares are of those bytes too: a
//! subscriber declared where the caches lie has its bytes at once ([`CacheMemory::hold_place`]), what the
//! caches keep past their shares then going first, and gives them back as it goes.
//!
//! Under [`Overflow::RefuseNew`] a put the cache could keep only by letting a kept sample go is
//! refused before it is sent, so what was kept is what was published, and a recovering subscriber
//! never misses a sample the publisher kept for it.
//!
//! The bytes are read and written under the memory's lock, and only until
//! [`CacheMemory::let_go`], after which no answer still running or starting reads them and a
//! program may take its bytes back.

use core::alloc::Layout;
use core::cell::UnsafeCell;
use core::ptr::NonNull;

use wz_heap::tlsf::GRANULE;
#[cfg(feature = "history-counts")]
use wz_session_core::cache_arena::HistoryCounts;
use wz_session_core::cache_arena::{table_bytes, CacheLate};
use wz_session_core::held_place::SparePlaces;
use wz_session_core::publish_options::PublishError;
#[cfg(feature = "owed-answers")]
use wz_session_core::query_sink::QueryRow;
use wz_session_core::query_sink::{QueryRef, ReplyOut};
use wz_session_core::sample::{SourceRef, TimestampHint};

use super::records::{self, CacheTable};
#[cfg(feature = "owed-answers")]
use super::{Answer, Owes};
use super::{CacheConfig, CacheRoom, CacheRows, SampleBody, TimeFilter};
use crate::sync::Mutex;

/// What a cache does with a sample it has no room for. A subscriber's hold-back reads it too, for a
/// sample its ring has no room for (`advanced_subscriber::HoldBack`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Overflow {
    /// Let its own oldest samples go for the new one, as zenoh's cache does, or those of a cache
    /// further past its share of the memory.
    EvictOldest,
    /// Refuse the new sample before it is sent, keeping every sample it holds: the put answers
    /// [`PublishError::ExceedsCacheRoom`] and nothing goes out. One put joins no more of the bytes free
    /// between samples than its length asks, so one is refused too that found them in more pieces than
    /// that, and what it joined is there for the next.
    RefuseNew,
}

/// The bytes of lent storage that hold `samples` samples (one at least) of `sample_bytes` each:
/// the bytes of a sample's payload, encoding schema and attachment together, a sample sent as a
/// buffer of shared memory taking none for its payload. `None` past the address space.
pub fn lent_span_bytes(samples: usize, sample_bytes: usize) -> Option<usize> {
    records::span_bytes(1, samples.max(1), sample_bytes)
}

/// The arena caches keep their samples in, under one lock; see the module doc.
pub struct CacheMemory {
    /// The arena over the bytes while they are the memory's: none once [`Self::let_go`] gave
    /// them back.
    table: Mutex<Option<CacheTable>>,
    spare: Spare,
}

/// The places a memory's samples may borrow, read and written under its lock alone.
struct Spare(UnsafeCell<Option<SparePlaces>>);

// SAFETY: every reach of the places is made with the memory's lock held.
unsafe impl Sync for Spare {}

impl CacheMemory {
    /// The layout of a memory made in a place of its keeper's, before its arena
    /// ([`Self::make_in`]), which lies after it on a granule.
    pub const HEAD: Layout = {
        let head = Layout::new::<Self>();
        let align = if head.align() > GRANULE {
            head.align()
        } else {
            GRANULE
        };
        match Layout::from_size_align(head.size().next_multiple_of(align), align) {
            Ok(laid) => laid,
            Err(_) => panic!("a memory's head has a layout"),
        }
    };

    /// A memory over `span`, which a program lends one cache. `None` for a span too short for the
    /// cache's queue and one sample of no bytes, or off the alignment of lent bytes, which is left
    /// as it was.
    ///
    /// # Safety
    /// `span` is valid for reads and writes, and nothing else reads or writes it, until
    /// [`Self::let_go`] returns or the memory is dropped.
    pub unsafe fn lent(span: NonNull<[u8]>) -> Option<Self> {
        if span.len() < lent_span_bytes(1, 0)? {
            return None;
        }
        // SAFETY: the caller's: the span is the memory's alone.
        let table = unsafe { records::lent_table(span) }?;
        Some(Self {
            table: Mutex::new(Some(table)),
            spare: Spare(UnsafeCell::new(None)),
        })
    }

    /// Make a memory at the start of `place`, over the rest of it past [`Self::HEAD`], every block
    /// free: a memory of none where it holds none. Only the arena's control is written. A place
    /// committed as far as `late` says is committed on as its samples reach past that, under the
    /// memory's lock. Its samples may borrow the places of `spare`, whose lendings and give-backs are
    /// told it from then on ([`Self::hold_place`], [`Self::give_place`]).
    ///
    /// # Safety
    /// `spare`'s places stand while the memory does, in one allocation with `place`. `place` is at least [`Self::HEAD`] long and aligned as it is, valid for reads and writes as
    /// far as `late` says it is committed, which is past the arena's control and a least block, and
    /// nothing else reads or writes it while the memory made there stands. Nothing else grows the
    /// column `late` counts, and its block stands as long.
    pub unsafe fn make_in(
        place: NonNull<[u8]>,
        late: CacheLate,
        spare: Option<SparePlaces>,
    ) -> NonNull<Self> {
        let head = place.cast::<u8>();
        let lent = spare.as_ref().map_or(0, SparePlaces::bytes);
        let table = place
            .len()
            .checked_sub(Self::HEAD.size())
            .and_then(|bytes| {
                // SAFETY: the caller's: the place is longer than its head by those bytes, which are
                // the memory's alone.
                unsafe {
                    let span = head.add(Self::HEAD.size());
                    CacheTable::over_late(span, table_bytes(bytes), Self::HEAD.size(), late, lent)
                }
            });
        let memory = head.cast::<Self>();
        // SAFETY: the caller's: the place holds the head, aligned for it, the memory's to write.
        unsafe {
            memory.write(Self {
                table: Mutex::new(table),
                spare: Spare(UnsafeCell::new(spare)),
            });
            let made = memory.as_ref();
            made.with_table(|table| {
                if let Some(spare) = &mut *made.spare.0.get() {
                    table.borrow_from(NonNull::from(spare));
                }
            });
        }
        memory
    }

    /// The session lent the place at `at`, one of those the caches may borrow, to a subscriber: it is
    /// the subscriber's from here on, whatever lies in it, committed as far as one that holds no sample
    /// back writes. What the caches kept there lies elsewhere after, those that keep the most past their
    /// shares letting their oldest go for it; a put under way there that the rest has no room for goes out
    /// unkept. `false`, the place no subscriber's, when the system has no page to give or the rest has not
    /// the few bytes that say so.
    pub fn hold_place(&self, at: NonNull<u8>) -> bool {
        let mut table = self.table.lock_called();
        if let Some(table) = table.as_mut() {
            if table.is_borrowed(at) {
                let Some(blocks) = records::clear(table, at) else {
                    return false;
                };
                // SAFETY: every block there is held for nobody.
                unsafe { table.give_up(at, blocks) };
                return true;
            }
        }
        // SAFETY: the lock is held.
        unsafe { &mut *self.spare.0.get() }
            .as_mut()
            .is_none_or(|spare| spare.hold(at))
    }

    /// The subscriber [`Self::hold_place`] gave the place at `at` reaches nothing of it from here, its
    /// object among it: the caches may write over it all. Told before the session has the place back.
    pub fn give_place(&self, at: NonNull<u8>) {
        let _held = self.table.lock_called();
        // SAFETY: the lock is held.
        if let Some(spare) = unsafe { &mut *self.spare.0.get() } {
            spare.give(at);
        }
    }

    /// Call `with` with the memory's arena, under its lock; nothing once its bytes were let go
    /// of, or for a memory of none.
    pub(super) fn with_table<R>(&self, with: impl FnOnce(&mut CacheTable) -> R) -> Option<R> {
        self.table.lock_called().as_mut().map(with)
    }

    /// `history-counts` — Count in `counts` too what the memory's caches lose from here on: the
    /// samples let go of for want of room below their cache's depth, and those sent and never kept.
    ///
    /// # Safety
    /// The counts stand where they are until [`Self::let_go`] returns or the memory is dropped.
    #[cfg(feature = "history-counts")]
    pub unsafe fn count_in(&self, counts: NonNull<HistoryCounts>) {
        // SAFETY: the caller's: the arena goes with either.
        self.with_table(|table| unsafe { table.count_in(counts) });
    }

    /// A cache of `config`'s depth (one sample at least) declared in the memory, doing `overflow`
    /// with a sample it has no room for; `None` when no block is free for the cache's queue.
    pub fn declare(&self, config: CacheConfig, overflow: Overflow) -> Option<CacheRows> {
        self.with_table(|table| CacheRows::declare(config, overflow, table))?
    }

    /// How many bytes of the memory's blocks are free.
    pub fn free(&self) -> usize {
        self.with_table(|table| table.free_bytes()).unwrap_or(0)
    }

    /// Give the bytes back, every cache there retracted first: once this returns no answer reads
    /// them, one under way having finished under the lock, and the memory keeps and answers
    /// nothing. Again, it does nothing.
    pub fn let_go(&self) {
        *self.table.lock_called() = None;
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

    /// The cache in its memory's arena.
    #[cfg(test)]
    pub(super) fn rows(&self) -> &CacheRows {
        &self.rows
    }

    /// Admit `body`, asked before the put takes a time or a number: the room it will be kept in,
    /// taken now, so no other cache's put takes it before it is kept, which the put keeps
    /// ([`Self::keep`]) or withdraws ([`Self::withdraw`]) once. A sample the cache
    /// cannot keep is admitted with no room under [`Overflow::EvictOldest`], so its put sends it
    /// unkept as upstream's does, and refused with [`PublishError::ExceedsCacheRoom`] under
    /// [`Overflow::RefuseNew`], whose put then sends nothing. A cache whose memory's bytes were let
    /// go of refuses every sample.
    pub fn check_room(&self, body: &SampleBody<'_>) -> Result<CacheRoom, PublishError> {
        self.memory
            .get()
            .with_table(|table| self.rows.check_room(table, body))
            .unwrap_or(Err(PublishError::ExceedsCacheRoom))
    }

    /// Give back the room [`Self::check_room`] took for a put refused its time after it, which
    /// keeps nothing.
    pub fn withdraw(&self, room: CacheRoom) {
        self.memory
            .get()
            .with_table(|table| self.rows.withdraw(table, room));
    }

    /// Keep a sample a put publishes, with the stamps it goes out with, in the room it was
    /// admitted to, letting the cache's own oldest go past its depth.
    pub fn keep(
        &self,
        room: CacheRoom,
        body: &SampleBody<'_>,
        source_info: Option<SourceRef<'_>>,
        timestamp: &TimestampHint,
    ) {
        self.memory.get().with_table(|table| {
            self.rows.keep(table, room, body, source_info, timestamp);
        });
    }

    /// Answer one query out of the cache's samples, every one on its publisher's key `keyexpr`, as
    /// a store's handler does (`super::CacheStore::query_handler_reading`): `now_ntp64` is the
    /// wall clock's reading the `_time` filter resolves against, and `filter` reads a `_time`
    /// selector. A cache whose memory let its bytes go answers nothing.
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

    /// [`Self::answer`], which stops at a sample the query's link has no room for: `keep` then keeps the
    /// query past its callback, and what is left of its answer is kept in the cache's memory until it was
    /// sent ([`Self::go_on`]) or let go of ([`Self::owes_no_more`]). Kept before a put may let a sample
    /// go, so the places of what is left are those the walk read. `now` is the wall clock's reading, and
    /// `stands` whether the cache's publisher has not let go of it, asked under the memory's lock.
    #[cfg(feature = "owed-answers")]
    pub fn answer_owing<F: TimeFilter>(
        &self,
        stands: &dyn Fn() -> bool,
        keyexpr: &str,
        view: &QueryRef<'_>,
        out: &mut dyn ReplyOut,
        now: (u64, &F),
        keep: &dyn Fn() -> Option<QueryRow>,
    ) -> Answer {
        self.while_standing(stands, |table| {
            self.rows.answer_owing(table, keyexpr, view, out, now, keep)
        })
        .unwrap_or(Answer::Whole)
    }

    /// Go on with what the cache owes the query `row` names, every sample on `keyexpr`, as far as its link
    /// has room; `None` where it owes that query nothing. Without `stops`, for a query nothing tells the
    /// room of, each sample refused is passed over as [`Self::answer`] does, and nothing is owed after.
    ///
    /// # Safety
    /// Every answer of the cache that stopped ([`Self::answer_owing`]) was read by this `F`.
    #[cfg(feature = "owed-answers")]
    pub unsafe fn go_on<F: TimeFilter>(
        &self,
        stands: &dyn Fn() -> bool,
        keyexpr: &str,
        row: QueryRow,
        out: &mut dyn ReplyOut,
        stops: bool,
    ) -> Option<Owes> {
        // SAFETY: the caller's.
        self.while_standing(stands, |table| unsafe {
            self.rows.go_on::<F>(table, keyexpr, row, out, stops)
        })?
    }

    /// A query the cache owes whose link may have room since it was refused last, answered once for each
    /// time room came: with `came`, room came just now for one of them, whichever.
    #[cfg(feature = "owed-answers")]
    pub fn next_ready(&self, stands: &dyn Fn() -> bool, came: bool) -> Option<QueryRow> {
        self.while_standing(stands, |table| self.rows.queue().next_ready(table, came))?
    }

    /// Let go of what the cache owes the query `row` names: whether it owed any.
    #[cfg(feature = "owed-answers")]
    pub fn owes_no_more(&self, stands: &dyn Fn() -> bool, row: QueryRow) -> bool {
        self.while_standing(stands, |table| self.rows.queue().owes_no_more(table, row))
            .unwrap_or(false)
    }

    /// Let go of what the cache owes one query and answer it, for the host to end its answer; `None` once
    /// it owes none. Asked until then by the publisher that retracts the cache next, which says by `ends`,
    /// under the memory's lock, that the cache stands no more: it owes no other from there on.
    #[cfg(feature = "owed-answers")]
    pub fn owed_at_end(&self, ends: &dyn Fn()) -> Option<QueryRow> {
        self.memory.get().with_table(|table| {
            ends();
            self.rows.queue().owed_at_end(table)
        })?
    }

    /// Call `with` with the arena under its lock while the cache stands in it, as `stands` answers there.
    #[cfg(feature = "owed-answers")]
    fn while_standing<R>(
        &self,
        stands: &dyn Fn() -> bool,
        with: impl FnOnce(&mut CacheTable) -> R,
    ) -> Option<R> {
        self.memory
            .get()
            .with_table(|table| stands().then(|| with(table)))?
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

    /// Let every sample of the cache go and give its queue back, so their blocks serve the
    /// memory's other caches: what its publisher does, once, as it is retracted.
    pub fn retract(self) {
        self.memory
            .get()
            .with_table(|table| self.rows.retract(table));
    }

    /// Let the bytes of the memory go ([`CacheMemory::let_go`]), the cache alone in it retracted
    /// ([`Self::retract`]): what its publisher does before its program takes the bytes back.
    pub fn let_memory_go(self) {
        self.memory.get().let_go();
    }
}
