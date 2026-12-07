// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A cache whose records lie in bytes a program lent it alone, rather than in its session's ring:
//! the same records and the same answer, in memory the program sized for its own depth, and a
//! choice of what a full cache does with a new sample.
//!
//! A session's ring is shared by every cache of the session and lets the oldest record of any of
//! them go for a new one, so a cache in it can promise no depth and can never refuse a sample. A
//! cache in bytes of its own can: under [`Overflow::RefuseNew`] a put the cache could keep only by
//! letting a kept sample go is refused before it is sent, so what was kept is what was published,
//! and a recovering subscriber never misses a sample the publisher kept for it.
//!
//! The bytes are the program's: the cache reads and writes them under its own lock, and only
//! until [`LentCache::let_go`], after which no answer still running or starting reads them and the
//! program may take them back.

use core::ptr::NonNull;

use wz_session_core::publish_options::PublishError;
use wz_session_core::query_sink::{QueryRef, ReplyOut};
use wz_session_core::sample::{SourceInfo, TimestampHint};

use super::ring::{self, RecordRing, Room, Stamps};
use super::{CacheConfig, CacheRows, HeldSamples, OwnedRecords, SampleBody, TimeFilter};
use crate::sync::{lock_or_panic, Mutex};

/// What the lock of a lent cache panics with when a panic of its holder poisoned it.
const LENT_POISONED: &str = "lent advanced cache mutex poisoned";

/// What a cache in lent bytes does with a sample it has no room for. A subscriber's hold-back reads
/// it too, for a sample its ring has no room for (`advanced_subscriber::HoldBack`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Overflow {
    /// Let its oldest samples go for the new one, as a cache in the session's ring does and as
    /// zenoh's cache does.
    EvictOldest,
    /// Refuse the new sample before it is sent, keeping every sample it holds: the put answers
    /// [`PublishError::ExceedsCacheRoom`] and nothing goes out.
    RefuseNew,
}

/// The bytes of lent storage that hold `samples` samples (one at least) of `sample_bytes` each:
/// the bytes of a sample's key, payload, encoding schema and attachment together. A sample sent
/// as a buffer of shared memory takes the bytes of its handle beside them. `None` past the
/// address space.
pub fn lent_span_bytes(samples: usize, sample_bytes: usize) -> Option<usize> {
    ring::span_for(samples, sample_bytes)
}

/// What a lent cache's lock guards beside the bytes.
struct Lent {
    /// Whether the bytes are still lent: false once [`LentCache::let_go`] gave them back.
    held: bool,
    /// The puts admitted and not yet kept or withdrawn, and the bytes of their records: under
    /// [`Overflow::RefuseNew`] a put is admitted only when its record and every one admitted before
    /// it fit beside what the cache keeps.
    admitted: usize,
    admitted_bytes: usize,
}

/// A cache of one publisher in bytes a program lent it; see the module doc. The cache is the one a
/// session's ring holds ([`CacheRows`]), its keep and its answer the same bodies, over bytes of its
/// own under a lock of its own.
pub struct LentCache {
    span: NonNull<[u8]>,
    lent: Mutex<Lent>,
    rows: CacheRows,
    overflow: Overflow,
}

// SAFETY: the span is read and written only under the lock, and its lender promised it to the
// cache alone until `let_go` (`LentCache::over`).
unsafe impl Send for LentCache {}
// SAFETY: as `Send`.
unsafe impl Sync for LentCache {}

impl LentCache {
    /// An empty cache of `config`'s depth (one sample at least) over `span`, which it zeroes
    /// first; `None` for a span too short for one record or not laid on a record's alignment
    /// (eight bytes), which it leaves as it was.
    ///
    /// # Safety
    /// `span` is valid for reads and writes, and nothing else reads or writes it, until
    /// [`Self::let_go`] returns or the cache is dropped.
    pub unsafe fn over(
        config: CacheConfig,
        overflow: Overflow,
        span: NonNull<[u8]>,
    ) -> Option<Self> {
        // SAFETY: the caller's; a ring is formed over the bytes only to check their shape before
        // they are zeroed.
        unsafe { RecordRing::over_raw(span) }?;
        // SAFETY: the caller's: the span is the cache's to write.
        unsafe { span.cast::<u8>().as_ptr().write_bytes(0, span.len()) };
        // SAFETY: as above; the zeroed span is an empty ring.
        let rows = CacheRows::registered_in(config, &mut unsafe { RecordRing::over_raw(span) }?);
        Some(Self {
            span,
            lent: Mutex::new(Lent {
                held: true,
                admitted: 0,
                admitted_bytes: 0,
            }),
            rows,
            overflow,
        })
    }

    /// What the cache does with a sample it has no room for.
    pub fn overflow(&self) -> Overflow {
        self.overflow
    }

    /// Call `with` with the ring and the lock's state, under the lock, while the bytes are lent;
    /// nothing once they were let go of.
    fn with_ring<R>(&self, with: impl FnOnce(&mut Lent, &mut RecordRing<'_>) -> R) -> Option<R> {
        let mut lent = lock_or_panic(&self.lent, LENT_POISONED);
        if !lent.held {
            return None;
        }
        // SAFETY: the lender's (`Self::over`): the span stands while it is held, and the lock
        // makes this the one ring over it.
        let mut ring = unsafe { RecordRing::over_raw(self.span) }?;
        Some(with(&mut lent, &mut ring))
    }

    /// Whether the cache can keep `body`, asked before the put takes a time or a number: its
    /// record is no longer than the span's room for records, and under [`Overflow::RefuseNew`] it
    /// fits beside every sample kept and admitted without letting one go, and the cache keeps
    /// fewer than its depth. A sample admitted here is kept ([`Self::keep`]) or withdrawn
    /// ([`Self::withdraw`]) once. A cache whose bytes were let go of keeps nothing.
    pub fn check_room(&self, body: &SampleBody<'_>) -> Result<(), PublishError> {
        let need = ring::record_bytes(body)
            .filter(|need| *need <= self.rows.ring_bytes)
            .ok_or(PublishError::ExceedsCacheRoom)?;
        let (overflow, owner, max_samples) =
            (self.overflow, self.rows.owner, self.rows.max_samples);
        self.with_ring(|lent, ring| match overflow {
            Overflow::EvictOldest => Ok(()),
            Overflow::RefuseNew => {
                let kept = ring.live(owner);
                let bytes = lent.admitted_bytes.saturating_add(need);
                if kept.saturating_add(lent.admitted) >= max_samples || bytes > ring.room_ahead() {
                    return Err(PublishError::ExceedsCacheRoom);
                }
                lent.admitted += 1;
                lent.admitted_bytes = bytes;
                Ok(())
            }
        })
        .unwrap_or(Err(PublishError::ExceedsCacheRoom))
    }

    /// Take back what [`Self::check_room`] admitted for `body`, which a put that failed after it
    /// does not keep.
    pub fn withdraw(&self, body: &SampleBody<'_>) {
        if self.overflow == Overflow::RefuseNew {
            let need = ring::record_bytes(body).unwrap_or(0);
            let mut lent = lock_or_panic(&self.lent, LENT_POISONED);
            lent.admitted = lent.admitted.saturating_sub(1);
            lent.admitted_bytes = lent.admitted_bytes.saturating_sub(need);
        }
    }

    /// Keep a sample a put published, with the stamps it went out with: past the depth or the
    /// bytes, the oldest go under [`Overflow::EvictOldest`]; under [`Overflow::RefuseNew`] the
    /// room was taken when it was admitted, which this gives back as the record takes it.
    pub fn keep(
        &self,
        body: SampleBody<'_>,
        source_info: Option<&SourceInfo>,
        timestamp: &TimestampHint,
    ) {
        let need = ring::record_bytes(&body).unwrap_or(0);
        let (overflow, rows) = (self.overflow, &self.rows);
        let sent = Stamps::sent(source_info, timestamp);
        let kept = self.with_ring(|lent, ring| {
            let room = match overflow {
                Overflow::EvictOldest => Room::Bounded(rows.max_samples),
                Overflow::RefuseNew => {
                    lent.admitted = lent.admitted.saturating_sub(1);
                    lent.admitted_bytes = lent.admitted_bytes.saturating_sub(need);
                    Room::Within(rows.max_samples)
                }
            };
            rows.keep_in(ring, room, body, &sent)
        });
        if kept == Some(false) {
            wz_session_core::diag_warn!(
                "AdvancedCache{{}} a lent cache had no room for a sample it admitted"
            );
        }
    }

    /// Call `with` with the samples held, under one take of the lock, so an answer's walks read
    /// one set of samples; nothing once the bytes were let go of.
    pub(super) fn with_held(&self, with: &mut dyn FnMut(&dyn HeldSamples)) {
        let owner = self.rows.owner;
        self.with_ring(|_, ring| {
            with(&OwnedRecords {
                ring: &*ring,
                owner,
            });
        });
    }

    /// Answer one query out of the cache's samples, as a cache in the session's ring answers
    /// ([`super::CacheRows::answer`]): `now_ntp64` is the wall clock's reading the `_time`
    /// filter resolves against, and `filter` reads a `_time` selector. A cache whose bytes were
    /// let go of answers nothing.
    pub fn answer<F: TimeFilter>(
        &self,
        view: &QueryRef<'_>,
        out: &mut dyn ReplyOut,
        now_ntp64: u64,
        filter: &F,
    ) {
        let rows = &self.rows;
        self.with_ring(|_, ring| rows.answer_in(ring, view, out, now_ntp64, filter));
    }

    /// How many samples the cache holds.
    pub fn len(&self) -> usize {
        let owner = self.rows.owner;
        self.with_ring(|_, ring| ring.live(owner)).unwrap_or(0)
    }

    /// True when the cache holds no samples.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Let every sample go and give the bytes back: once this returns no answer reads them, one
    /// under way having finished under the lock, and the cache keeps and answers nothing. Again,
    /// or after the cache's drop, it does nothing.
    pub fn let_go(&self) {
        let mut lent = lock_or_panic(&self.lent, LENT_POISONED);
        if !lent.held {
            return;
        }
        // SAFETY: as `Self::with_ring`'s: the bytes are still held, under the lock.
        if let Some(mut ring) = unsafe { RecordRing::over_raw(self.span) } {
            ring.forget(self.rows.owner);
        }
        lent.held = false;
    }
}

impl Drop for LentCache {
    /// What the records hold goes with the cache, if its owner did not let the bytes go first.
    fn drop(&mut self) {
        self.let_go();
    }
}
