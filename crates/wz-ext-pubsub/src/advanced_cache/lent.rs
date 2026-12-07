// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A cache whose samples lie in bytes a program lent it alone, rather than in its session's table:
//! the same queue of chunks and the same answer, in memory the program sized for its own depth,
//! and a choice of what a full cache does with a new sample.
//!
//! Under [`Overflow::RefuseNew`] a put the cache could keep only by letting a kept sample go is
//! refused before it is sent, so what was kept is what was published, and a recovering subscriber
//! never misses a sample the publisher kept for it.
//!
//! The bytes are the program's: the cache reads and writes them under its own lock, and only
//! until [`LentCache::let_go`], after which no answer still running or starting reads them and the
//! program may take them back.

use core::ptr::NonNull;

use wz_session_core::publish_options::PublishError;
use wz_session_core::query_sink::{QueryRef, ReplyOut};
use wz_session_core::sample::{SourceInfo, TimestampHint};

use super::chunks::{self, CacheTable};
use super::{CacheConfig, CacheRoom, CacheRows, SampleBody, TimeFilter};
use crate::sync::{lock_or_panic, Mutex};

/// What the lock of a lent cache panics with when a panic of its holder poisoned it.
const LENT_POISONED: &str = "lent advanced cache mutex poisoned";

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

/// A cache of one publisher in bytes a program lent it; see the module doc. The cache is the one a
/// session's table holds ([`CacheRows`]), its keep and its answer the same bodies, over a table
/// of its own under a lock of its own.
pub struct LentCache {
    span: NonNull<[u8]>,
    /// Whether the bytes are still lent: false once [`Self::let_go`] gave them back.
    held: Mutex<bool>,
    rows: CacheRows,
}

// SAFETY: the span is read and written only under the lock, and its lender promised it to the
// cache alone until `let_go` (`LentCache::over`).
unsafe impl Send for LentCache {}
// SAFETY: as `Send`.
unsafe impl Sync for LentCache {}

impl LentCache {
    /// An empty cache of `config`'s depth (one sample at least) over `span`, which it zeroes
    /// first; `None` for a span too short for the cache's queue and one sample's chunk, or not
    /// laid on a table's alignment, which it leaves as it was.
    ///
    /// # Safety
    /// `span` is valid for reads and writes, and nothing else reads or writes it, until
    /// [`Self::let_go`] returns or the cache is dropped.
    pub unsafe fn over(
        config: CacheConfig,
        overflow: Overflow,
        span: NonNull<[u8]>,
    ) -> Option<Self> {
        let laid = (span.cast::<u8>().as_ptr() as usize) % chunks::SPAN_ALIGN == 0;
        if !laid || span.len() < chunks::span_bytes(2)? {
            return None;
        }
        // SAFETY: the caller's: the span is the cache's to write.
        unsafe { span.cast::<u8>().as_ptr().write_bytes(0, span.len()) };
        // SAFETY: as above; nothing else holds the bytes, and the zeroed span lays an empty table.
        let table = chunks::table_in(unsafe { &mut *span.as_ptr() })?;
        let rows = CacheRows::declared_in(config, overflow, table)?;
        Some(Self {
            span,
            held: Mutex::new(true),
            rows,
        })
    }

    /// What the cache does with a sample it has no room for.
    pub fn overflow(&self) -> Overflow {
        self.rows.overflow
    }

    /// Call `with` with the cache's table, under the lock, while the bytes are lent; nothing once
    /// they were let go of.
    fn with_table<R>(&self, with: impl FnOnce(&mut CacheTable) -> R) -> Option<R> {
        let held = lock_or_panic(&self.held, LENT_POISONED);
        if !*held {
            return None;
        }
        // SAFETY: the lender's (`Self::over`): the span stands while it is held, and the lock
        // makes this the one borrow of it.
        let table = chunks::table_in(unsafe { &mut *self.span.as_ptr() })?;
        Some(with(table))
    }

    /// Admit `body`, asked before the put takes a time or a number: the room it will be kept in,
    /// taken now ([`CacheRows::check_room`]), which the put keeps ([`Self::keep`]) or withdraws
    /// ([`Self::withdraw`]) once. A cache whose bytes were let go of keeps nothing.
    pub fn check_room(&self, body: &SampleBody<'_>) -> Result<CacheRoom, PublishError> {
        self.with_table(|table| self.rows.check_in(table, body))
            .unwrap_or(Err(PublishError::ExceedsCacheRoom))
    }

    /// Give back the room [`Self::check_room`] took for a put that failed after it and keeps
    /// nothing.
    pub fn withdraw(&self, room: CacheRoom) {
        self.with_table(|table| self.rows.withdraw_in(table, room));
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
        self.with_table(|table| {
            self.rows.keep_in(table, room, body, source_info, timestamp);
        });
    }

    /// Answer one query out of the cache's samples, every one on its publisher's key `keyexpr`, as
    /// a cache in the session's table answers ([`CacheRows::answer`]). A cache whose bytes were
    /// let go of answers nothing.
    pub fn answer<F: TimeFilter>(
        &self,
        keyexpr: &str,
        view: &QueryRef<'_>,
        out: &mut dyn ReplyOut,
        now_ntp64: u64,
        filter: &F,
    ) {
        self.with_table(|table| {
            self.rows
                .answer_in(table, keyexpr, view, out, now_ntp64, filter);
        });
    }

    /// How many samples the cache holds.
    pub fn len(&self) -> usize {
        self.with_table(|table| self.rows.queue.len(table))
            .unwrap_or(0)
    }

    /// True when the cache holds no samples.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Let every sample go and give the bytes back: once this returns no answer reads them, one
    /// under way having finished under the lock, and the cache keeps and answers nothing. Again,
    /// or after the cache's drop, it does nothing.
    pub fn let_go(&self) {
        let mut held = lock_or_panic(&self.held, LENT_POISONED);
        if !*held {
            return;
        }
        // SAFETY: as `Self::with_table`'s: the bytes are still held, under the lock.
        if let Some(table) = chunks::table_in(unsafe { &mut *self.span.as_ptr() }) {
            self.rows.queue.retract(table);
        }
        *held = false;
    }
}

impl Drop for LentCache {
    /// What the samples hold goes with the cache, if its owner did not let the bytes go first.
    fn drop(&mut self) {
        self.let_go();
    }
}
