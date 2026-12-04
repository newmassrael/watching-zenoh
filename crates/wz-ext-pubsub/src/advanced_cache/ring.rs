// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The ring a session's advanced publishers' caches keep their samples in together: one span of
//! bytes the session reserved at its open (`ADVANCED_CACHE_BYTES`), holding records as long as
//! their samples, each tagged with the cache it belongs to.
//!
//! A record is appended where the ring's head is, and a record that finds no room lets the oldest
//! records go from the ring's tail first, whichever cache they belong to. A cache keeps at most its
//! own `max_samples` records: past them, its own oldest record is marked dead, and its bytes come
//! back when the tail reaches it. A record never wraps: one that does not fit before the end of
//! the span is written at its start, and the span's end is remembered.
//!
//! The ring keeps its state in the first [`RING_HEAD_BYTES`] of the span, so every cache of the
//! session reads one state, and a span the session zeroed at its open is an empty ring. The state
//! and each record's header are read as arrays of their own length, taken once, so a field read at
//! one of the constant offsets below needs no check of its own, and a record whose header does not
//! lie whole in the span is no record: nothing here reads past the span whatever it holds.

use core::marker::PhantomData;
use core::ptr::NonNull;

use wz_session_core::sample::{EncodingRef, SampleKind, SourceInfo, TimestampHint};
#[cfg(feature = "advanced-recovery")]
use wz_session_core::{
    reliability::Reliability,
    sample::QosLevel,
    sink::{SampleRef, SampleView},
};

use super::{Held, SampleBody};

/// The bytes the ring keeps its own state in, at the start of its span.
pub(super) const RING_HEAD_BYTES: usize = 32;

/// The bytes of a record's header, before its key.
pub(super) const RECORD_HEAD_BYTES: usize = 88;

/// What every record and the span's data start on.
const ALIGN: usize = 8;

/// The bytes a record keeps the handle of a buffer of shared memory in, when its payload is one.
#[cfg(feature = "transport-shm")]
const SHARED_BYTES: usize =
    round_up(core::mem::size_of::<wz_session_core::extshm::ShmSendHandle>());

// What a record holding a handle relies on: the handle is laid on the record's alignment.
#[cfg(feature = "transport-shm")]
const _: () = assert!(core::mem::align_of::<wz_session_core::extshm::ShmSendHandle>() <= ALIGN);

// The ring's state, at these offsets of the span.
const TAIL: usize = 0;
const HEAD: usize = 4;
const END: usize = 8;
const COUNT: usize = 12;
const NEXT_OWNER: usize = 16;
const WRAPPED: usize = 20;

// A record's header, at these offsets of the record.
const R_TOTAL: usize = 0;
const R_OWNER: usize = 4;
const R_FLAGS: usize = 8;
const R_KEY: usize = 12;
const R_PAYLOAD: usize = 16;
const R_ATTACHMENT: usize = 20;
const R_ENCODING: usize = 24;
const R_SCHEMA: usize = 28;
const R_TIME: usize = 32;
const R_TS_ZID: usize = 40;
const R_SI_ZID: usize = 56;
const R_EID: usize = 72;
const R_SN: usize = 76;
const R_TS_ZID_LEN: usize = 80;
const R_SI_ZID_LEN: usize = 81;
#[cfg(feature = "advanced-recovery")]
const R_QOS: usize = 82;
/// The record after this one in its source's chain ([`Chain`]), as its offset plus one: 0 at the
/// chain's end.
#[cfg(feature = "advanced-recovery")]
const R_NEXT: usize = 84;

// What a record's flags say it holds.
const F_DEL: u32 = 1;
const F_SOURCE: u32 = 1 << 1;
const F_ENCODING: u32 = 1 << 2;
const F_SCHEMA: u32 = 1 << 3;
const F_ATTACHMENT: u32 = 1 << 4;
#[cfg(feature = "transport-shm")]
const F_SHARED: u32 = 1 << 5;
const F_STAMPED: u32 = 1 << 6;
#[cfg(feature = "advanced-recovery")]
const F_QOS: u32 = 1 << 7;
#[cfg(feature = "advanced-recovery")]
const F_BEST_EFFORT: u32 = 1 << 8;

/// The owner a dead record carries: no cache's.
const DEAD: u32 = 0;

/// `n` rounded up to [`ALIGN`].
const fn round_up(n: usize) -> usize {
    match n.checked_add(ALIGN - 1) {
        Some(n) => n & !(ALIGN - 1),
        None => usize::MAX & !(ALIGN - 1),
    }
}

/// The bytes of records a span of `span` bytes holds.
pub(super) const fn capacity(span: usize) -> usize {
    span.saturating_sub(RING_HEAD_BYTES) & !(ALIGN - 1)
}

/// The most records a span of `span` bytes holds at once: each takes its header at least.
#[cfg(feature = "engine-host")]
pub(crate) const fn most_records(span: usize) -> usize {
    capacity(span) / RECORD_HEAD_BYTES
}

/// The bytes of a span that holds `samples` records (one at least) of `sample_bytes` each beyond
/// their headers, the ring's own state included; `None` past the address space.
pub(super) fn span_for(samples: usize, sample_bytes: usize) -> Option<usize> {
    let record = RECORD_HEAD_BYTES.checked_add(sample_bytes)?;
    if record > usize::MAX - ALIGN {
        return None;
    }
    round_up(record)
        .checked_mul(samples.max(1))?
        .checked_add(RING_HEAD_BYTES)
}

/// The bytes `body`'s record takes, padding included; `None` past the address space.
pub(super) fn record_bytes(body: &SampleBody<'_>) -> Option<usize> {
    #[cfg(feature = "transport-shm")]
    let shared = if body.shared.is_some() {
        SHARED_BYTES
    } else {
        0
    };
    #[cfg(not(feature = "transport-shm"))]
    let shared = 0;
    let schema = body
        .encoding
        .and_then(|encoding| encoding.schema)
        .map_or(0, <[u8]>::len);
    let attachment = body.attachment.map_or(0, <[u8]>::len);
    let bytes = RECORD_HEAD_BYTES
        .checked_add(shared)?
        .checked_add(body.keyexpr.len())?
        .checked_add(schema)?
        .checked_add(body.payload.len())?
        .checked_add(attachment)?;
    if bytes <= usize::MAX - ALIGN {
        Some(round_up(bytes))
    } else {
        None
    }
}

/// The ring's state, the first bytes of its span.
type RingHead = [u8; RING_HEAD_BYTES];

/// A record's header, the first bytes of the record.
type RecordHead = [u8; RECORD_HEAD_BYTES];

/// The word at `at` of a header. Every offset a caller passes is one of the constants above and
/// the header's length is its type's, so where this is inlined the place's check is folded away.
#[inline(always)]
fn head_u32<const N: usize>(head: &[u8; N], at: usize) -> u32 {
    head.get(at..)
        .and_then(<[u8]>::first_chunk::<4>)
        .map_or(0, |word| u32::from_ne_bytes(*word))
}

/// Write `value` as the word at `at` of a header, as [`head_u32`] reads it.
#[inline(always)]
fn set_head_u32<const N: usize>(head: &mut [u8; N], at: usize, value: u32) {
    if let Some(word) = head.get_mut(at..).and_then(<[u8]>::first_chunk_mut::<4>) {
        *word = value.to_ne_bytes();
    }
}

/// The double word at `at` of a record's header, as [`head_u32`] reads a word.
#[inline(always)]
fn head_u64(head: &RecordHead, at: usize) -> u64 {
    head.get(at..)
        .and_then(<[u8]>::first_chunk::<8>)
        .map_or(0, |word| u64::from_ne_bytes(*word))
}

/// Write `value` as the double word at `at` of a record's header.
#[inline(always)]
fn set_head_u64(head: &mut RecordHead, at: usize, value: u64) {
    if let Some(word) = head.get_mut(at..).and_then(<[u8]>::first_chunk_mut::<8>) {
        *word = value.to_ne_bytes();
    }
}

/// The header of the record at `at`; `None` where it does not lie whole in `data`, which no
/// record the ring wrote is.
fn record_head(data: &[u8], at: usize) -> Option<&RecordHead> {
    data.get(at..)?.first_chunk::<RECORD_HEAD_BYTES>()
}

/// The word `field` of the header of the record at `at`; zero where the header does not lie
/// whole in `data`.
// Out of line: each read of a record's header word inlined the bounds check and the word.
#[inline(never)]
fn record_u32(data: &[u8], at: usize, field: usize) -> u32 {
    record_head(data, at).map_or(0, |head| head_u32(head, field))
}

/// `len` bytes at `at` of `bytes`, if they lie in it.
fn span_of(bytes: &[u8], at: usize, len: usize) -> Option<&[u8]> {
    bytes.get(at..at.checked_add(len)?)
}

/// Copy `from` to `at` of `bytes` and answer the offset after it.
fn put_bytes(bytes: &mut [u8], at: usize, from: &[u8]) -> usize {
    // The place is cut from what lies past `at` by `from`'s own length, so the copy's lengths
    // are one by construction and it tests none.
    if let Some(place) = bytes
        .get_mut(at..)
        .and_then(|rest| rest.get_mut(..from.len()))
    {
        place.copy_from_slice(from);
    }
    at.saturating_add(from.len())
}

/// A word as a `u32` the ring keeps, which a length the ring holds always is.
fn word(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// What a record keeps of its sample beside the body: the stamps a cache answers with, and what
/// a subscriber hands on with a sample it held.
pub(super) struct Stamps<'a> {
    source_info: Option<&'a SourceInfo>,
    timestamp: Option<&'a TimestampHint>,
    #[cfg(feature = "advanced-recovery")]
    qos: Option<QosLevel>,
    #[cfg(feature = "advanced-recovery")]
    reliability: Reliability,
}

impl<'a> Stamps<'a> {
    /// The stamps a put sent its sample with: its source identity and its time, and no QoS or
    /// reliability of the record's own.
    pub(super) fn sent(source_info: Option<&'a SourceInfo>, timestamp: &'a TimestampHint) -> Self {
        Self {
            source_info,
            timestamp: Some(timestamp),
            #[cfg(feature = "advanced-recovery")]
            qos: None,
            #[cfg(feature = "advanced-recovery")]
            reliability: Reliability::default(),
        }
    }
}

/// The room a keep may take ([`RecordRing::keep`]).
#[derive(Clone, Copy)]
pub(super) enum Room {
    /// A cache's: at most this many records of the owner (one at least), its own oldest let go past
    /// them, and the ring's oldest of any owner while the ring has no room, so a sample no longer
    /// than the ring is always kept.
    Bounded(usize),
    /// A subscriber's hold-back: the dead records at the ring's tail and nothing live, since a
    /// held-back sample let go would be lost with its order.
    #[cfg(feature = "advanced-recovery")]
    Spare,
    /// A cache that refuses a new sample rather than let a kept one go: at most this many records
    /// of the owner (one at least), and the dead records at the ring's tail and nothing live.
    Within(usize),
}

/// A session's ring, read and written over the bytes of its span. It holds the span by its
/// address and forms a reference to no more of it than an operation reads or writes: a record a
/// subscriber hands on with no lock held is read where it lies ([`record_view`]) while a walk of
/// the ring writes others, and a reference over the whole span would claim those bytes too.
pub(crate) struct RecordRing<'a> {
    /// The ring's state.
    head: NonNull<RingHead>,
    /// The records' first byte.
    data: NonNull<u8>,
    /// The bytes of records.
    len: usize,
    _span: PhantomData<&'a mut [u8]>,
}

impl<'a> RecordRing<'a> {
    /// The ring `span` holds, or `None` for a span too short for one record of no sample, or not
    /// laid on the records' alignment.
    pub(crate) fn over(span: &'a mut [u8]) -> Option<Self> {
        // SAFETY: the span is borrowed mutably for the ring's life.
        unsafe { Self::over_raw(NonNull::from(span)) }
    }

    /// [`Self::over`] over the span at `span`.
    ///
    /// # Safety
    /// `span` is valid for reads and writes for `'a`, and nothing else writes it meanwhile; what
    /// else reads it reads only the records the ring writes nothing of ([`Self::chain_unlink`]).
    pub(crate) unsafe fn over_raw(span: NonNull<[u8]>) -> Option<Self> {
        let len = span.len();
        let base = span.cast::<u8>();
        if base.as_ptr() as usize % ALIGN != 0 || capacity(len) < RECORD_HEAD_BYTES {
            return None;
        }
        // SAFETY: the records start past the state, inside the span, whose bytes past the state
        // are at least `capacity(len)`.
        let data = unsafe { NonNull::new_unchecked(base.as_ptr().add(RING_HEAD_BYTES)) };
        Some(Self {
            head: base.cast::<RingHead>(),
            data,
            len: capacity(len),
            _span: PhantomData,
        })
    }

    /// The ring's state, to read.
    fn head(&self) -> &RingHead {
        // SAFETY: the state lies at the span's start, which the ring holds (`Self::over_raw`),
        // and nothing but the ring reads or writes it.
        unsafe { self.head.as_ref() }
    }

    /// The ring's state, to write.
    fn head_mut(&mut self) -> &mut RingHead {
        // SAFETY: as `Self::head`'s.
        unsafe { self.head.as_mut() }
    }

    /// The records, to read.
    fn data(&self) -> &[u8] {
        // SAFETY: the records lie in the span the ring holds; what else reads them only reads.
        unsafe { core::slice::from_raw_parts(self.data.as_ptr(), self.len) }
    }

    /// The `len` bytes at `at` of the records, to write: never a record read where it lies
    /// apart from the ring, which no walk writes ([`Self::chain_unlink`]).
    fn span_mut(&mut self, at: usize, len: usize) -> Option<&mut [u8]> {
        if at.checked_add(len)? > self.len {
            return None;
        }
        // SAFETY: the range lies in the records the ring holds, and `&mut self` keeps every other
        // reference the ring formed out of it meanwhile.
        Some(unsafe { core::slice::from_raw_parts_mut(self.data.as_ptr().add(at), len) })
    }

    /// The header of the record at `at`, to write; `None` where it does not lie whole in the
    /// records.
    fn record_mut(&mut self, at: usize) -> Option<&mut RecordHead> {
        self.span_mut(at, RECORD_HEAD_BYTES)?
            .first_chunk_mut::<RECORD_HEAD_BYTES>()
    }

    /// The bytes of records the ring holds.
    pub(super) fn capacity(&self) -> usize {
        self.len
    }

    fn state(&self, at: usize) -> usize {
        head_u32(self.head(), at) as usize
    }

    fn set_state(&mut self, at: usize, value: usize) {
        set_head_u32(self.head_mut(), at, word(value));
    }

    /// A new cache's owner id: one no record in the ring carries, never the dead one.
    pub(super) fn register(&mut self) -> u32 {
        let mut owner = head_u32(self.head(), NEXT_OWNER);
        loop {
            owner = owner.wrapping_add(1);
            if owner != DEAD && self.live(owner) == 0 {
                break;
            }
        }
        set_head_u32(self.head_mut(), NEXT_OWNER, owner);
        owner
    }

    /// Call `each` with the offset of every record the ring holds, oldest first.
    fn each_record(&self, each: &mut dyn FnMut(usize)) {
        let (end, wrapped) = (self.state(END), self.state(WRAPPED) != 0);
        let mut at = self.state(TAIL);
        for _ in 0..self.state(COUNT) {
            if wrapped && at >= end {
                at = 0;
            }
            each(at);
            let total = record_u32(self.data(), at, R_TOTAL) as usize;
            if total == 0 {
                return;
            }
            at = at.saturating_add(total);
        }
    }

    /// How many records of `owner` the ring holds.
    pub(crate) fn live(&self, owner: u32) -> usize {
        let mut live = 0usize;
        self.each_record(&mut |at| {
            if record_u32(self.data(), at, R_OWNER) == owner {
                live = live.saturating_add(1);
            }
        });
        live
    }

    /// The offset of `owner`'s oldest record.
    fn oldest_of(&self, owner: u32) -> Option<usize> {
        let mut oldest = None;
        self.each_record(&mut |at| {
            if oldest.is_none() && record_u32(self.data(), at, R_OWNER) == owner {
                oldest = Some(at);
            }
        });
        oldest
    }

    /// Mark the record at `at` dead, letting go of what it held: its bytes come back when the
    /// tail reaches it.
    fn kill(&mut self, at: usize) {
        let Some(head) = record_head(self.data(), at) else {
            return;
        };
        if head_u32(head, R_OWNER) == DEAD {
            return;
        }
        #[cfg(feature = "transport-shm")]
        if head_u32(head, R_FLAGS) & F_SHARED != 0 {
            // SAFETY: a live record that says it holds a handle holds one, written by `write` at
            // this place, and dropping it here is the only drop it gets: the record is marked
            // dead next and read no more.
            unsafe {
                core::ptr::drop_in_place(self.shared_at(at));
            }
        }
        if let Some(head) = self.record_mut(at) {
            set_head_u32(head, R_OWNER, DEAD);
        }
    }

    /// Let every record of `owner` go: the cache it belonged to goes.
    pub(super) fn forget(&mut self, owner: u32) {
        while let Some(at) = self.oldest_of(owner) {
            self.kill(at);
        }
    }

    /// Let the ring's oldest record go, and take back its bytes.
    fn pop_tail(&mut self) {
        let count = self.state(COUNT);
        if count == 0 {
            return;
        }
        let tail = self.state(TAIL);
        let total = record_u32(self.data(), tail, R_TOTAL) as usize;
        self.kill(tail);
        if total == 0 || count == 1 {
            // An empty ring, or one whose tail holds no record it can read past: either way none
            // of its records is read again.
            self.clear();
            return;
        }
        let mut next = tail.saturating_add(total);
        let wrapped = self.state(WRAPPED) != 0;
        if wrapped && next >= self.state(END) {
            next = 0;
            self.set_state(WRAPPED, 0);
        }
        self.set_state(TAIL, next);
        self.set_state(COUNT, count - 1);
    }

    /// Hold no record.
    fn clear(&mut self) {
        let mut at = self.state(TAIL);
        let (end, wrapped) = (self.state(END), self.state(WRAPPED) != 0);
        for _ in 0..self.state(COUNT) {
            if wrapped && at >= end {
                at = 0;
            }
            let total = record_u32(self.data(), at, R_TOTAL) as usize;
            self.kill(at);
            if total == 0 {
                break;
            }
            at = at.saturating_add(total);
        }
        for state in [TAIL, HEAD, END, COUNT, WRAPPED] {
            self.set_state(state, 0);
        }
    }

    /// The place of a new record of `need` bytes, taken: after the newest record, or at the span's
    /// start when none fits before its end. `None` while the ring has no room for it.
    fn take_room(&mut self, need: usize) -> Option<usize> {
        if self.state(COUNT) == 0 {
            for state in [TAIL, HEAD, END, WRAPPED] {
                self.set_state(state, 0);
            }
        }
        let (tail, head) = (self.state(TAIL), self.state(HEAD));
        let at = if self.state(WRAPPED) == 0 {
            if self.capacity().saturating_sub(head) >= need {
                head
            } else if tail >= need {
                self.set_state(END, head);
                self.set_state(WRAPPED, 1);
                0
            } else {
                return None;
            }
        } else if tail.saturating_sub(head) >= need {
            head
        } else {
            return None;
        };
        self.set_state(HEAD, at.saturating_add(need));
        self.set_state(COUNT, self.state(COUNT).saturating_add(1));
        Some(at)
    }

    /// The bytes the next record may take without letting any record go: what lies after the
    /// newest record, before the span's end or, once the ring wrapped, before its oldest. Room
    /// at the span's start before the oldest of a ring that has not wrapped is not counted, so
    /// records kept one after another each take their own bytes of this.
    pub(super) fn room_ahead(&self) -> usize {
        if self.state(COUNT) == 0 {
            return self.capacity();
        }
        let head = self.state(HEAD);
        if self.state(WRAPPED) == 0 {
            self.capacity().saturating_sub(head)
        } else {
            self.state(TAIL).saturating_sub(head)
        }
    }

    /// Keep `body`, sent or received with `stamps`, as a record of `owner`, taking the room
    /// `room` allows: a cache's bound lets the owner's own oldest go past it and then the ring's
    /// oldest of any owner while the ring has no room; the spare room takes back the dead records at
    /// the ring's tail and lets nothing live go. `false` when the sample is not kept: longer than
    /// the ring, or with no room `room` may take.
    #[inline]
    pub(super) fn keep(
        &mut self,
        owner: u32,
        room: Room,
        body: SampleBody<'_>,
        stamps: &Stamps<'_>,
    ) -> bool {
        self.keep_at(owner, room, body, stamps).is_some()
    }

    /// [`Self::keep`], answering where the record lies.
    // Out of line: the cache's put and the subscriber's hold-back keep through this one body.
    #[inline(never)]
    fn keep_at(
        &mut self,
        owner: u32,
        room: Room,
        body: SampleBody<'_>,
        stamps: &Stamps<'_>,
    ) -> Option<usize> {
        let need = record_bytes(&body).filter(|need| *need <= self.capacity())?;
        let lets_live_go = match room {
            Room::Bounded(max_samples) => {
                self.bound(owner, max_samples);
                true
            }
            #[cfg(feature = "advanced-recovery")]
            Room::Spare => false,
            Room::Within(max_samples) => {
                if self.live(owner) >= max_samples.max(1) {
                    return None;
                }
                false
            }
        };
        loop {
            if let Some(at) = self.take_room(need) {
                self.write(at, need, owner, body, stamps);
                return Some(at);
            }
            let tail_dead = record_u32(self.data(), self.state(TAIL), R_OWNER) == DEAD;
            if self.state(COUNT) == 0 || !(lets_live_go || tail_dead) {
                return None;
            }
            self.pop_tail();
        }
    }

    /// Let `owner`'s oldest records go until it holds fewer than `max_samples` (one at least).
    fn bound(&mut self, owner: u32, max_samples: usize) {
        let mut live = self.live(owner);
        while live >= max_samples.max(1) {
            match self.oldest_of(owner) {
                Some(at) => self.kill(at),
                None => break,
            }
            live -= 1;
        }
    }

    /// Write the record at `at`, of `total` bytes.
    fn write(
        &mut self,
        at: usize,
        total: usize,
        owner: u32,
        body: SampleBody<'_>,
        stamps: &Stamps<'_>,
    ) {
        let source_info = stamps.source_info;
        let schema = body.encoding.and_then(|encoding| encoding.schema);
        let mut flags = 0;
        if matches!(body.kind, SampleKind::Del) {
            flags |= F_DEL;
        }
        if source_info.is_some() {
            flags |= F_SOURCE;
        }
        if stamps.timestamp.is_some() {
            flags |= F_STAMPED;
        }
        #[cfg(feature = "advanced-recovery")]
        if stamps.qos.is_some() {
            flags |= F_QOS;
        }
        #[cfg(feature = "advanced-recovery")]
        if matches!(stamps.reliability, Reliability::BestEffort) {
            flags |= F_BEST_EFFORT;
        }
        if body.encoding.is_some() {
            flags |= F_ENCODING;
        }
        if schema.is_some() {
            flags |= F_SCHEMA;
        }
        if body.attachment.is_some() {
            flags |= F_ATTACHMENT;
        }
        #[cfg(feature = "transport-shm")]
        if body.shared.is_some() {
            flags |= F_SHARED;
        }
        let ts_zid = stamps.timestamp.map_or(&[][..], TimestampHint::zid_prefix);
        let si_zid = source_info.map_or(&[][..], SourceInfo::zid_prefix);
        // The room the ring took holds the record whole, so its header lies in the span.
        let Some(head) = self.record_mut(at) else {
            return;
        };
        set_head_u32(head, R_TOTAL, word(total));
        set_head_u32(head, R_OWNER, owner);
        set_head_u32(head, R_FLAGS, flags);
        set_head_u32(head, R_KEY, word(body.keyexpr.len()));
        set_head_u32(head, R_PAYLOAD, word(body.payload.len()));
        set_head_u32(
            head,
            R_ATTACHMENT,
            word(body.attachment.map_or(0, <[u8]>::len)),
        );
        set_head_u32(
            head,
            R_ENCODING,
            body.encoding.map_or(0, |encoding| encoding.packed_id),
        );
        set_head_u32(head, R_SCHEMA, word(schema.map_or(0, <[u8]>::len)));
        set_head_u64(head, R_TIME, stamps.timestamp.map_or(0, |ts| ts.time));
        put_bytes(head, R_TS_ZID, ts_zid);
        put_bytes(head, R_SI_ZID, si_zid);
        set_head_u32(head, R_EID, source_info.map_or(0, |si| si.eid));
        set_head_u32(head, R_SN, source_info.map_or(0, |si| si.sn));
        head[R_TS_ZID_LEN] = ts_zid.len() as u8;
        head[R_SI_ZID_LEN] = si_zid.len() as u8;
        #[cfg(feature = "advanced-recovery")]
        {
            head[R_QOS] = stamps.qos.map_or(0, |qos| qos.raw);
            set_head_u32(head, R_NEXT, 0);
        }
        // The record's bytes past its header, as offsets of the record itself.
        let mut off = RECORD_HEAD_BYTES;
        #[cfg(feature = "transport-shm")]
        if let Some(shared) = body.shared {
            // SAFETY: the record's place for a handle lies in the span, laid on its alignment
            // (`Self::over`, `ALIGN`), and holds nothing: a record is written into room the ring
            // took for it.
            unsafe { self.shared_at(at).write(shared) };
            off += SHARED_BYTES;
        }
        // The room the ring took holds the record whole.
        let Some(record) = self.span_mut(at, total) else {
            return;
        };
        off = put_bytes(record, off, body.keyexpr.as_bytes());
        if let Some(schema) = schema {
            off = put_bytes(record, off, schema);
        }
        off = put_bytes(record, off, body.payload);
        if let Some(attachment) = body.attachment {
            put_bytes(record, off, attachment);
        }
    }

    /// Where the record at `at` keeps a handle.
    #[cfg(feature = "transport-shm")]
    fn shared_at(&mut self, at: usize) -> *mut wz_session_core::extshm::ShmSendHandle {
        self.data
            .as_ptr()
            .wrapping_add(at.saturating_add(RECORD_HEAD_BYTES))
            .cast()
    }

    /// The owner of the record at `at`.
    #[cfg(feature = "advanced-recovery")]
    fn owner_at(&self, at: usize) -> u32 {
        record_u32(self.data(), at, R_OWNER)
    }

    /// The number `order` reads off the record at `at`.
    #[cfg(feature = "advanced-recovery")]
    fn key_at(&self, at: usize, order: Order) -> u64 {
        match order {
            Order::Sn => u64::from(record_u32(self.data(), at, R_SN)),
            #[cfg(feature = "advanced-history")]
            Order::Time => record_head(self.data(), at).map_or(0, |head| head_u64(head, R_TIME)),
        }
    }

    /// The record after the one at `at` in its chain.
    #[cfg(feature = "advanced-recovery")]
    fn next_at(&self, at: usize) -> Option<usize> {
        at_of(record_u32(self.data(), at, R_NEXT))
    }

    /// Make `next` the record after the one at `at` in its chain.
    #[cfg(feature = "advanced-recovery")]
    fn set_next(&mut self, at: usize, next: Option<usize>) {
        if let Some(head) = self.record_mut(at) {
            set_head_u32(head, R_NEXT, link_of(next));
        }
    }

    /// The first record of `chain`, the one under its least key read in `order`, with its key.
    #[cfg(feature = "advanced-recovery")]
    pub(crate) fn chain_first(&self, chain: &Chain, order: Order) -> Option<(u64, usize)> {
        let at = at_of(chain.first)?;
        Some((self.key_at(at, order), at))
    }

    /// The record of `chain` held under `key`, read in `order`: a walk of the chain alone, which
    /// stops at the first key past it.
    #[cfg(feature = "advanced-recovery")]
    pub(crate) fn chain_find(&self, chain: &Chain, order: Order, key: u64) -> Option<usize> {
        let mut next = at_of(chain.first);
        for _ in 0..chain.len {
            let at = next?;
            let held = self.key_at(at, order);
            if held == key {
                return Some(at);
            }
            if order.follows(key, held) {
                return None;
            }
            next = self.next_at(at);
        }
        None
    }

    /// Hold the sample `view` reads back as a record of `owner` in `chain`, after every record of
    /// the chain whose key read in `order` is at most its own, with every stamp a subscriber hands
    /// on with it, in the spare room alone ([`Room::Spare`]): `false` when it finds no room after
    /// the dead records at the ring's tail.
    #[cfg(feature = "advanced-recovery")]
    pub(crate) fn hold_in(
        &mut self,
        chain: &mut Chain,
        owner: u32,
        order: Order,
        view: &dyn SampleView,
    ) -> bool {
        let Some(at) = self.place(owner, view) else {
            return false;
        };
        let key = self.key_at(at, order);
        let (mut before, mut next) = (None, at_of(chain.first));
        for _ in 0..chain.len {
            let Some(held) = next else {
                break;
            };
            if order.follows(key, self.key_at(held, order)) {
                break;
            }
            before = Some(held);
            next = self.next_at(held);
        }
        self.set_next(at, next);
        match before {
            Some(before) => self.set_next(before, Some(at)),
            None => chain.first = link_of(Some(at)),
        }
        chain.len = chain.len.saturating_add(1);
        true
    }

    /// Let the record at `at` of `chain` go, taken out of the chain, and take back the bytes of the
    /// dead records at the ring's tail.
    #[cfg(feature = "advanced-recovery")]
    pub(crate) fn chain_let_go(&mut self, chain: &mut Chain, at: usize) {
        self.chain_unlink(chain, at);
        self.let_go(at);
    }

    /// Take the record at `at` out of `chain`, and keep it: no walk writes its bytes or lets it go
    /// until [`Self::let_go`] does, so it is read where it lies meanwhile ([`record_view`]).
    #[cfg(feature = "advanced-recovery")]
    pub(crate) fn chain_unlink(&mut self, chain: &mut Chain, at: usize) {
        let after = self.next_at(at);
        let mut unlinked = at_of(chain.first) == Some(at);
        if unlinked {
            chain.first = link_of(after);
        } else {
            let mut next = at_of(chain.first);
            for _ in 0..chain.len {
                let Some(held) = next else {
                    break;
                };
                next = self.next_at(held);
                if next == Some(at) {
                    self.set_next(held, after);
                    unlinked = true;
                    break;
                }
            }
        }
        if unlinked {
            chain.len = chain.len.saturating_sub(1);
        }
    }

    /// Let every record of `chain` go, and take back what the ring's tail then holds dead: the
    /// source that held them goes.
    #[cfg(feature = "advanced-retention")]
    pub(crate) fn chain_let_go_all(&mut self, chain: &mut Chain) {
        let mut next = at_of(chain.first);
        for _ in 0..chain.len {
            let Some(at) = next else {
                break;
            };
            next = self.next_at(at);
            self.kill(at);
        }
        *chain = Chain::default();
        self.take_back();
    }

    /// Keep the sample `view` reads as a record of `owner`, with every stamp a subscriber hands
    /// on with it, in the spare room alone ([`Room::Spare`]), answering where it lies: `None` for a
    /// sample that finds no room after the dead records at the ring's tail.
    #[cfg(feature = "advanced-recovery")]
    pub(crate) fn place(&mut self, owner: u32, view: &dyn SampleView) -> Option<usize> {
        let sample = SampleRef::of(view);
        let body = SampleBody {
            keyexpr: sample.keyexpr,
            payload: sample.payload,
            kind: sample.kind,
            encoding: sample
                .encoding
                .map(|(packed_id, schema)| EncodingRef { packed_id, schema }),
            attachment: sample
                .attachment
                .or_else(|| sample.attachment_shared.map(|bytes| &**bytes)),
            #[cfg(feature = "transport-shm")]
            shared: None,
        };
        let timestamp = sample
            .timestamp
            .and_then(|(time, zid)| TimestampHint::new(time, zid));
        let stamps = Stamps {
            source_info: sample.source_info,
            timestamp: timestamp.as_ref(),
            qos: sample.qos,
            reliability: sample.reliability,
        };
        self.keep_at(owner, Room::Spare, body, &stamps)
    }

    /// The sample of the record at `at`, read where it lies, as a subscriber hands it on.
    #[cfg(feature = "advanced-recovery")]
    pub(crate) fn view_at(&self, at: usize) -> Option<RecordView<'_>> {
        view_in(self.data(), at)
    }

    /// Let the record at `at` go, and take back the bytes of the dead records at the ring's tail.
    #[cfg(feature = "advanced-recovery")]
    // Out of line: each record a recovery is done with inlined the kill and the take back.
    #[inline(never)]
    pub(crate) fn let_go(&mut self, at: usize) {
        self.kill(at);
        self.take_back();
    }

    /// Take back the bytes of the dead records at the ring's tail.
    #[cfg(feature = "advanced-recovery")]
    fn take_back(&mut self) {
        while self.state(COUNT) != 0 && self.owner_at(self.state(TAIL)) == DEAD {
            self.pop_tail();
        }
    }

    /// Call `each` with every live sample of `owner`, oldest first.
    pub(super) fn each_of(&self, owner: u32, each: &mut dyn FnMut(Held<'_>)) {
        self.each_record(&mut |at| {
            if record_u32(self.data(), at, R_OWNER) == owner {
                if let Some(held) = self.held(at) {
                    each(held);
                }
            }
        });
    }

    /// The sample of the record at `at`, read where it lies.
    fn held(&self, at: usize) -> Option<Held<'_>> {
        held_in(self.data(), at)
    }
}

/// The sample of the record at `at` of `data`, read where it lies, as a subscriber hands it on.
#[cfg(feature = "advanced-recovery")]
fn view_in(data: &[u8], at: usize) -> Option<RecordView<'_>> {
    let head = record_head(data, at)?;
    let flags = head_u32(head, R_FLAGS);
    let qos = (flags & F_QOS != 0).then(|| QosLevel::from_raw(head[R_QOS]));
    Some(RecordView {
        held: held_in(data, at)?,
        qos,
        reliability: if flags & F_BEST_EFFORT != 0 {
            Reliability::BestEffort
        } else {
            Reliability::Reliable
        },
    })
}

/// The sample of the record at `at` of the ring over `span`, read where it lies, forming a
/// reference to the record's own bytes alone: what a subscriber hands on with no lock held while
/// a walk of the ring writes other records. `None` for a place that holds no record whole.
///
/// # Safety
/// `span` is a ring's span, standing for `'v`; the record at `at` was unlinked from its chain
/// and is not let go of for `'v` ([`RecordRing::chain_unlink`]), so nothing writes its bytes
/// meanwhile.
#[cfg(all(feature = "advanced-recovery", any(test, feature = "engine-host")))]
pub(crate) unsafe fn record_view<'v>(span: NonNull<[u8]>, at: usize) -> Option<RecordView<'v>> {
    let records = capacity(span.len());
    let data = span.cast::<u8>().as_ptr().wrapping_add(RING_HEAD_BYTES);
    if at.checked_add(RECORD_HEAD_BYTES)? > records {
        return None;
    }
    // SAFETY: the header lies in the records (checked above), and the caller's: nothing writes it.
    let head = unsafe { &*data.add(at).cast::<RecordHead>() };
    let total = head_u32(head, R_TOTAL) as usize;
    if total < RECORD_HEAD_BYTES || at.checked_add(total)? > records {
        return None;
    }
    // SAFETY: the record lies whole in the records (checked above), and the caller's.
    let record = unsafe { core::slice::from_raw_parts(data.add(at), total) };
    view_in(record, 0)
}

/// The sample of the record at `at` of `data`, read where it lies.
fn held_in(data: &[u8], at: usize) -> Option<Held<'_>> {
    let head = record_head(data, at)?;
    let flags = head_u32(head, R_FLAGS);
    let key_len = head_u32(head, R_KEY) as usize;
    let payload_len = head_u32(head, R_PAYLOAD) as usize;
    let attachment_len = head_u32(head, R_ATTACHMENT) as usize;
    let schema_len = head_u32(head, R_SCHEMA) as usize;
    let ts_zid_len = usize::from(head[R_TS_ZID_LEN]);
    let si_zid_len = usize::from(head[R_SI_ZID_LEN]);
    let timestamp = if flags & F_STAMPED != 0 {
        Some(TimestampHint::new(
            head_u64(head, R_TIME),
            span_of(head, R_TS_ZID, ts_zid_len)?,
        )?)
    } else {
        None
    };
    let source_info = if flags & F_SOURCE != 0 {
        Some(SourceInfo::new(
            span_of(head, R_SI_ZID, si_zid_len)?,
            head_u32(head, R_EID),
            head_u32(head, R_SN),
        ))
    } else {
        None
    };
    let mut off = at + RECORD_HEAD_BYTES;
    #[cfg(feature = "transport-shm")]
    let shared = if flags & F_SHARED != 0 {
        // SAFETY: a live record that says it holds a handle holds one at this place, laid on
        // its alignment, until it is killed, which a reader of it outlives.
        let shared = unsafe {
            &*data
                .as_ptr()
                .wrapping_add(off)
                .cast::<wz_session_core::extshm::ShmSendHandle>()
        };
        off += SHARED_BYTES;
        Some(shared)
    } else {
        None
    };
    let keyexpr = core::str::from_utf8(span_of(data, off, key_len)?).ok()?;
    off += key_len;
    let schema = if flags & F_SCHEMA != 0 {
        let schema = span_of(data, off, schema_len)?;
        off += schema_len;
        Some(schema)
    } else {
        None
    };
    let payload = span_of(data, off, payload_len)?;
    off += payload_len;
    let attachment = if flags & F_ATTACHMENT != 0 {
        Some(span_of(data, off, attachment_len)?)
    } else {
        None
    };
    #[cfg(feature = "transport-shm")]
    let payload = shared.map_or(payload, wz_session_core::extshm::ShmSendHandle::bytes);
    Some(Held {
        keyexpr,
        bytes: payload,
        source_info,
        timestamp,
        kind: if flags & F_DEL != 0 {
            SampleKind::Del
        } else {
            SampleKind::Put
        },
        encoding: (flags & F_ENCODING != 0).then(|| EncodingRef {
            packed_id: head_u32(head, R_ENCODING),
            schema,
        }),
        attachment,
        #[cfg(feature = "transport-shm")]
        shared,
    })
}

/// Which number of its records orders what one owner holds: a sample's sequence number, or its
/// timestamp's time.
#[cfg(feature = "advanced-recovery")]
#[derive(Clone, Copy)]
pub(crate) enum Order {
    Sn,
    #[cfg(feature = "advanced-history")]
    Time,
}

#[cfg(feature = "advanced-recovery")]
impl Order {
    /// Whether the key `later` comes after `earlier` read in this order: a sequence number on its
    /// ring ([`sn_follows`]), so a chain held across `u32::MAX` keeps the order its source sent
    /// it in; a time as a plain number.
    fn follows(self, earlier: u64, later: u64) -> bool {
        match self {
            // The two keys were read off a record's `u32` (`RecordRing::key_at`).
            Self::Sn => sn_follows(earlier as u32, later as u32),
            #[cfg(feature = "advanced-history")]
            Self::Time => later > earlier,
        }
    }
}

/// Whether a source's sequence number `later` comes after `earlier`: ahead of it by at most half
/// the ring of a `u32`, as zenoh orders a source's numbers (`zenoh-ext/src/utils.rs` @
/// `sub if sub <= SourceSn::MAX / 2 => cmp::Ordering::Greater,`) and zenoh-pico compares them
/// (`vendor/zenoh-pico/src/api/advanced_subscriber.c` @
/// `int64_t diff = _z_seqnumber_diff(*source_sn, next_sn);`): a source's count goes on past
/// `u32::MAX`, and a number 2^31 or more ahead reads as behind.
#[cfg(feature = "advanced-subscriber")]
pub(crate) const fn sn_follows(earlier: u32, later: u32) -> bool {
    wz_session_core::sn::wire::precedes(u32::MAX as u64, earlier as u64, later as u64)
}

/// The records one source holds back, in key order: its first record and how many it holds,
/// each record naming the next (`R_NEXT`), as zenoh-pico's per-source sorted map heads its
/// samples. The source's row keeps it, so its held samples are found by its own chain and not by a
/// walk of the ring past every other source's records.
#[cfg(feature = "advanced-recovery")]
#[derive(Default)]
pub(crate) struct Chain {
    /// The first record's offset plus one; 0 for none.
    first: u32,
    /// How many records the chain holds.
    len: u32,
}

#[cfg(feature = "advanced-recovery")]
impl Chain {
    /// How many samples the source holds back.
    pub(crate) fn held(&self) -> usize {
        self.len as usize
    }
}

/// A record's offset as a link of a chain holds it: plus one, so 0 says none.
#[cfg(feature = "advanced-recovery")]
fn link_of(at: Option<usize>) -> u32 {
    at.map_or(0, |at| word(at).saturating_add(1))
}

/// The offset a link of a chain names, `None` for none ([`link_of`]).
#[cfg(feature = "advanced-recovery")]
fn at_of(link: u32) -> Option<usize> {
    link.checked_sub(1).map(|at| at as usize)
}

/// A held sample as a subscriber hands it on, read where its record lies.
#[cfg(feature = "advanced-recovery")]
pub(crate) struct RecordView<'a> {
    held: Held<'a>,
    qos: Option<QosLevel>,
    reliability: Reliability,
}

#[cfg(feature = "advanced-recovery")]
impl SampleView for RecordView<'_> {
    fn keyexpr(&self) -> &str {
        self.held.keyexpr
    }
    fn payload(&self) -> &[u8] {
        self.held.bytes
    }
    fn kind(&self) -> SampleKind {
        self.held.kind
    }
    fn reliability(&self) -> Reliability {
        self.reliability
    }
    fn qos(&self) -> Option<QosLevel> {
        self.qos
    }
    fn attachment(&self) -> Option<&[u8]> {
        self.held.attachment
    }
    fn timestamp(&self) -> Option<&TimestampHint> {
        self.held.timestamp.as_ref()
    }
    fn source_info(&self) -> Option<&SourceInfo> {
        self.held.source_info.as_ref()
    }
    fn encoding_parts(&self) -> Option<(u32, Option<&[u8]>)> {
        self.held
            .encoding
            .as_ref()
            .map(|encoding| (encoding.packed_id, encoding.schema))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bytes are put whole where they lie whole in the place, and none where they would run past
    /// it or start past it; the offset after them is answered either way. Turned red by a put that
    /// writes the part that fits, or answers another offset.
    #[test]
    fn bytes_are_put_whole_or_not_at_all() {
        let mut place = [0u8; 6];
        assert_eq!(put_bytes(&mut place, 1, b"abc"), 4);
        assert_eq!(&place, b"\0abc\0\0");
        assert_eq!(put_bytes(&mut place, 4, b"xyz"), 7, "runs past the place");
        assert_eq!(&place, b"\0abc\0\0", "nothing of it written");
        assert_eq!(put_bytes(&mut place, 9, b"x"), 10, "starts past the place");
        assert_eq!(put_bytes(&mut place, usize::MAX, b"x"), usize::MAX);
        assert_eq!(&place, b"\0abc\0\0");
        assert_eq!(
            put_bytes(&mut place, 6, b""),
            6,
            "nothing to put at the end"
        );
    }

    /// A zeroed span of `len` bytes laid on a record's alignment: an empty ring's.
    fn words(len: usize) -> Vec<u64> {
        vec![0u64; len / 8]
    }

    /// The bytes of `words`.
    fn bytes(words: &mut [u64]) -> &mut [u8] {
        let len = words.len() * 8;
        // SAFETY: the words are borrowed mutably for as long as the bytes are, and any bytes are a
        // valid `u8`.
        unsafe { core::slice::from_raw_parts_mut(words.as_mut_ptr().cast::<u8>(), len) }
    }

    /// The ring's state is the first bytes of its span, each field the word at its offset, so a
    /// span the session zeroed is an empty ring. Turned red by a state taken from anywhere but
    /// the span's start (`RecordRing::over`), or a field read at another place than it is written.
    #[test]
    fn the_rings_state_is_the_first_words_of_its_span() {
        let mut span = words(RING_HEAD_BYTES + 256);
        {
            let mut ring = RecordRing::over(bytes(&mut span)).expect("a span of whole records");
            for (field, value) in [(TAIL, 8), (HEAD, 96), (END, 200), (COUNT, 3), (WRAPPED, 1)] {
                ring.set_state(field, value);
                assert_eq!(ring.state(field), value);
            }
        }
        let raw = bytes(&mut span);
        for (field, value) in [
            (TAIL, 8u32),
            (HEAD, 96),
            (END, 200),
            (COUNT, 3),
            (WRAPPED, 1),
        ] {
            assert_eq!(
                raw[field..field + 4],
                value.to_ne_bytes(),
                "the word at {field}"
            );
        }
    }

    /// A record whose header does not lie whole in the span is no record, however its first words
    /// read: it has no owner, holds no sample and is let go of without a write. Turned red by a
    /// header read field by field (`record_head`), which would read the owner of the words that
    /// do lie in the span.
    #[test]
    fn a_record_whose_header_runs_past_the_span_is_no_record() {
        let mut span = words(RING_HEAD_BYTES + 256);
        let mut ring = RecordRing::over(bytes(&mut span)).expect("a span of whole records");
        let capacity = ring.capacity();
        let at = capacity - 8;
        ring.set_state(TAIL, at);
        ring.set_state(HEAD, capacity);
        ring.set_state(COUNT, 1);
        ring.span_mut(at + R_TOTAL, 4)
            .expect("in the records")
            .copy_from_slice(&8u32.to_ne_bytes());
        ring.span_mut(at + R_OWNER, 4)
            .expect("in the records")
            .copy_from_slice(&7u32.to_ne_bytes());
        assert_eq!(ring.live(7), 0);
        assert!(ring.held(at).is_none());
        ring.forget(7);
        assert_eq!(
            ring.data()[at + R_OWNER..at + R_OWNER + 4],
            7u32.to_ne_bytes(),
            "nothing was written for it"
        );
    }

    /// A record the ring writes reads back field by field through its header: its owner, its
    /// lengths, its stamps and its key. Turned red by a field written at one offset and read at
    /// another, or a header taken at another place than the record's.
    #[test]
    fn a_kept_record_reads_back_through_its_header() {
        let mut span = words(RING_HEAD_BYTES + 512);
        let mut ring = RecordRing::over(bytes(&mut span)).expect("a span of whole records");
        let owner = ring.register();
        let zid = [0xA5u8; 16];
        let stamp = TimestampHint::new(0x1234_5678_9ABC_DEF0, &zid).expect("a stamp of a zid");
        let body = SampleBody {
            keyexpr: "demo/ring",
            payload: b"payload",
            kind: SampleKind::Put,
            encoding: None,
            attachment: Some(b"att"),
            #[cfg(feature = "transport-shm")]
            shared: None,
        };
        let source = SourceInfo::new(&zid, 9, 41);
        let stamps = Stamps::sent(Some(&source), &stamp);
        assert!(ring.keep(owner, Room::Bounded(4), body, &stamps));
        assert_eq!(ring.live(owner), 1);
        let mut seen = 0;
        ring.each_of(owner, &mut |held| {
            seen += 1;
            assert_eq!(held.keyexpr, "demo/ring");
            assert_eq!(held.bytes, b"payload");
            assert_eq!(held.attachment, Some(&b"att"[..]));
            assert_eq!(held.timestamp.as_ref().map(|ts| ts.time), Some(stamp.time));
            let source = held
                .source_info
                .as_ref()
                .expect("the record keeps its source");
            assert_eq!((source.eid, source.sn), (9, 41));
            assert!(held.encoding.is_none());
        });
        assert_eq!(seen, 1);
    }

    /// A body of `payload` on one short key, which with the header takes 96 bytes.
    fn small(payload: &'static [u8]) -> SampleBody<'static> {
        SampleBody {
            keyexpr: "k/a",
            payload,
            kind: SampleKind::Put,
            encoding: None,
            attachment: None,
            #[cfg(feature = "transport-shm")]
            shared: None,
        }
    }

    /// The payloads `owner` holds, oldest first.
    fn payloads(ring: &RecordRing<'_>, owner: u32) -> Vec<Vec<u8>> {
        let mut seen = Vec::new();
        ring.each_of(owner, &mut |held| seen.push(held.bytes.to_vec()));
        seen
    }

    /// A cache's keep lets its own oldest go past its bound, and then the ring's oldest of any
    /// owner while the ring has no room, so its new sample is kept. Turned red by a bound that
    /// keeps the owner's oldest (`RecordRing::bound`), or a cache's keep that takes only the spare
    /// room and refuses the sample once a live record of another owner is at the tail.
    #[test]
    fn a_bounded_keep_lets_its_own_oldest_go_then_the_rings_oldest_of_any_owner() {
        let mut span = words(RING_HEAD_BYTES + 3 * 96);
        let mut ring = RecordRing::over(bytes(&mut span)).expect("a span of whole records");
        assert_eq!(record_bytes(&small(b"12345")), Some(96));
        let zid = [0x11u8; 16];
        let stamp = TimestampHint::new(1, &zid).expect("a stamp of a zid");
        let (a, b) = (ring.register(), ring.register());
        assert!(ring.keep(
            a,
            Room::Bounded(1),
            small(b"a-one"),
            &Stamps::sent(None, &stamp)
        ));
        assert!(ring.keep(
            a,
            Room::Bounded(1),
            small(b"a-two"),
            &Stamps::sent(None, &stamp)
        ));
        assert_eq!(
            payloads(&ring, a),
            vec![b"a-two".to_vec()],
            "its own oldest went"
        );
        for payload in [b"b-one", b"b-two", b"b-thr"] {
            assert!(ring.keep(
                b,
                Room::Bounded(4),
                small(payload),
                &Stamps::sent(None, &stamp)
            ));
        }
        assert_eq!(
            ring.live(a),
            0,
            "the ring's oldest of the other owner went for room"
        );
        assert_eq!(
            payloads(&ring, b),
            vec![b"b-one".to_vec(), b"b-two".to_vec(), b"b-thr".to_vec()]
        );
    }

    /// A keep within a bound lets nothing kept go: past the bound, or with no room ahead, the
    /// sample is refused and every record stays; the room ahead shrinks by each record kept.
    /// Turned red by `Room::Within` read as `Room::Bounded` (the oldest goes), or a room ahead
    /// that counts the span's start before the oldest record.
    #[test]
    fn a_keep_within_a_bound_refuses_rather_than_let_a_kept_record_go() {
        let mut span = words(RING_HEAD_BYTES + 3 * 96);
        let mut ring = RecordRing::over(bytes(&mut span)).expect("a span of whole records");
        let zid = [0x11u8; 16];
        let stamp = TimestampHint::new(1, &zid).expect("a stamp of a zid");
        let owner = ring.register();
        assert_eq!(ring.room_ahead(), 3 * 96);
        for payload in [b"one-1", b"two-2"] {
            assert!(ring.keep(
                owner,
                Room::Within(2),
                small(payload),
                &Stamps::sent(None, &stamp)
            ));
        }
        assert_eq!(ring.room_ahead(), 96);
        assert!(
            !ring.keep(
                owner,
                Room::Within(2),
                small(b"thr-3"),
                &Stamps::sent(None, &stamp)
            ),
            "the bound is reached"
        );
        assert!(ring.keep(
            owner,
            Room::Within(3),
            small(b"thr-3"),
            &Stamps::sent(None, &stamp)
        ));
        assert_eq!(ring.room_ahead(), 0);
        assert!(
            !ring.keep(
                owner,
                Room::Within(9),
                small(b"for-4"),
                &Stamps::sent(None, &stamp)
            ),
            "the ring is full and nothing kept goes"
        );
        assert_eq!(
            payloads(&ring, owner),
            vec![b"one-1".to_vec(), b"two-2".to_vec(), b"thr-3".to_vec()]
        );
    }

    /// The hold-back's keep takes the dead records at the ring's tail and lets nothing live go:
    /// with every record live it refuses, and once its oldest is let go it keeps. Turned red by a
    /// spare keep that pops a live tail (`Room::Spare` read as `Room::Bounded`).
    #[cfg(feature = "advanced-recovery")]
    #[test]
    fn a_spare_keep_lets_no_live_record_go() {
        use wz_session_core::sink::BorrowedSample;
        let mut span = words(RING_HEAD_BYTES + 3 * 96);
        let mut ring = RecordRing::over(bytes(&mut span)).expect("a span of whole records");
        let held = ring.register();
        let mut chain = Chain::default();
        fn sample(payload: &'static [u8]) -> BorrowedSample<'static> {
            BorrowedSample {
                keyexpr: "k/a",
                payload,
                kind: SampleKind::Put,
                reliability: Reliability::BestEffort,
            }
        }
        for payload in [b"h-one", b"h-two", b"h-thr"] {
            assert!(ring.hold_in(&mut chain, held, Order::Sn, &sample(payload)));
        }
        assert!(
            !ring.hold_in(&mut chain, held, Order::Sn, &sample(b"h-fou")),
            "no live record goes for room"
        );
        assert_eq!(ring.live(held), 3);
        let (_, oldest) = ring.chain_first(&chain, Order::Sn).expect("a held record");
        ring.chain_let_go(&mut chain, oldest);
        assert!(
            ring.hold_in(&mut chain, held, Order::Sn, &sample(b"h-fou")),
            "the dead tail's room is taken"
        );
        assert_eq!(
            payloads(&ring, held),
            vec![b"h-two".to_vec(), b"h-thr".to_vec(), b"h-fou".to_vec()]
        );
        let (_, at) = ring.chain_first(&chain, Order::Sn).expect("a held record");
        let view = ring.view_at(at).expect("a record read where it lies");
        assert!(
            matches!(view.reliability(), Reliability::BestEffort),
            "the view's reliability is kept with it"
        );
    }

    /// A sample on `k/a` numbered `sn` by one publisher, one byte of payload.
    #[cfg(feature = "advanced-recovery")]
    fn numbered(sn: u32) -> wz_session_core::sample::Sample {
        let mut sample = wz_session_core::sample::Sample::new_put("k/a", vec![sn as u8]);
        sample.source_info = Some(SourceInfo::new(&[0x02], 7, sn));
        sample
    }

    /// The sequence numbers `chain` hands on, first to last, each record let go as it goes.
    #[cfg(feature = "advanced-recovery")]
    fn handed(ring: &mut RecordRing<'_>, chain: &mut Chain) -> Vec<u64> {
        let mut sns = Vec::new();
        while let Some((sn, at)) = ring.chain_first(chain, Order::Sn) {
            sns.push(sn);
            ring.chain_let_go(chain, at);
        }
        sns
    }

    /// Two sources' held samples, interleaved in the ring as they arrived, are handed per source in
    /// sequence order: each source's chain holds its own records alone, whatever owner they carry.
    /// Turned red by a chain linked out of key order, or one walked past another source's record.
    #[cfg(feature = "advanced-recovery")]
    #[test]
    fn two_sources_interleaved_in_the_ring_are_handed_each_in_its_order() {
        let mut span = words(RING_HEAD_BYTES + 8 * 96);
        let mut ring = RecordRing::over(bytes(&mut span)).expect("a span of whole records");
        let owner = ring.register();
        let (mut a, mut b) = (Chain::default(), Chain::default());
        for (in_a, sn) in [
            (true, 5),
            (false, 2),
            (true, 3),
            (false, 9),
            (true, 4),
            (false, 1),
        ] {
            let chain = if in_a { &mut a } else { &mut b };
            assert!(ring.hold_in(chain, owner, Order::Sn, &numbered(sn)));
        }
        assert_eq!((a.held(), b.held()), (3, 3));
        assert!(
            ring.chain_find(&b, Order::Sn, 9).is_some(),
            "found in its own chain"
        );
        assert!(
            ring.chain_find(&a, Order::Sn, 9).is_none(),
            "and not in the other's"
        );
        assert_eq!(handed(&mut ring, &mut a), [3, 4, 5]);
        assert_eq!(a.held(), 0);
        assert_eq!(handed(&mut ring, &mut b), [1, 2, 9]);
        assert_eq!(ring.live(owner), 0, "every record was let go");
    }

    /// A source let go of frees its chain's records once, and the other source's chain stands.
    /// Turned red by a record of the chain left held, or one of another chain let go with it.
    #[cfg(feature = "advanced-retention")]
    #[test]
    fn a_source_let_go_of_frees_its_chains_records_once() {
        let mut span = words(RING_HEAD_BYTES + 8 * 96);
        let mut ring = RecordRing::over(bytes(&mut span)).expect("a span of whole records");
        let owner = ring.register();
        let (mut gone, mut stays) = (Chain::default(), Chain::default());
        for sn in [3, 1, 2] {
            assert!(ring.hold_in(&mut gone, owner, Order::Sn, &numbered(sn)));
        }
        assert!(ring.hold_in(&mut stays, owner, Order::Sn, &numbered(7)));
        ring.chain_let_go_all(&mut gone);
        assert_eq!(gone.held(), 0);
        assert!(ring.chain_first(&gone, Order::Sn).is_none());
        assert_eq!(ring.live(owner), 1, "only the other source's record stands");
        assert_eq!(handed(&mut ring, &mut stays), [7]);
    }

    /// A record taken out of its chain and kept reads back unchanged where it lies, through a view
    /// of its own bytes alone, after the ring has held and let go of other records beside it: no
    /// later write lands on it, and the spare room never takes it back while it is kept. Its room
    /// comes back once it is let go of. Turned red by a write into a kept record's bytes, or a
    /// hold that takes a live record's room (`Room::Spare` reclaiming it).
    #[cfg(feature = "advanced-recovery")]
    #[test]
    fn a_kept_record_reads_back_unchanged_while_the_ring_writes_others() {
        let mut span = words(RING_HEAD_BYTES + 8 * 96);
        let base = NonNull::from(bytes(&mut span));
        // SAFETY: the span stands for the test, and the kept record is read only while it is kept.
        let mut ring = unsafe { RecordRing::over_raw(base) }.expect("a span of whole records");
        let owner = ring.register();
        let mut chain = Chain::default();
        assert!(ring.hold_in(&mut chain, owner, Order::Sn, &numbered(1)));
        let (_, kept) = ring
            .chain_first(&chain, Order::Sn)
            .expect("the record is held");
        ring.chain_unlink(&mut chain, kept);
        assert_eq!(chain.held(), 0, "the record left its chain");
        assert_eq!(ring.live(owner), 1, "and is kept");
        let mut written = 0;
        for sn in 2..40 {
            if ring.hold_in(&mut chain, owner, Order::Sn, &numbered(sn)) {
                written += 1;
                let (_, at) = ring.chain_first(&chain, Order::Sn).expect("just held");
                ring.chain_let_go(&mut chain, at);
            }
        }
        assert!(
            written >= 6,
            "CONTROL: the ring wrote records beside the kept one"
        );
        // SAFETY: the record was taken out of its chain and is not let go of yet.
        let view = unsafe { record_view(base, kept) }.expect("the kept record");
        assert_eq!(view.keyexpr(), "k/a");
        assert_eq!(view.payload(), [1]);
        ring.let_go(kept);
        assert_eq!(ring.live(owner), 0, "let go of, its room comes back");
        assert!(ring.hold_in(&mut chain, owner, Order::Sn, &numbered(50)));
    }
}
