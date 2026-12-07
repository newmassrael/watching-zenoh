// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The ring an advanced subscriber holds samples back in while it waits for what comes before them
//! ([`super::HoldBack`]): one span of bytes reserved with the subscriber, holding records as long as
//! their samples, each tagged with the owner that holds it.
//!
//! A record is appended where the ring's head is, and takes only the room of the dead records at
//! the ring's tail: a held-back sample let go of would be lost with its order, so a sample with no
//! room is refused and nothing held goes for it. A record never wraps: one that does not fit before
//! the end of the span is written at its start, and the span's end is remembered.
//!
//! The ring keeps its state in the first [`RING_HEAD_BYTES`] of the span, so a span zeroed when
//! it was reserved is an empty ring. The state and each record's header are read as arrays of their
//! own length, taken once, so a field read at one of the constant offsets below needs no check of
//! its own, and a record whose header does not lie whole in the span is no record: nothing here
//! reads past the span whatever it holds.

use core::marker::PhantomData;
use core::ptr::NonNull;

use wz_session_core::byte_run::RunRef;
use wz_session_core::reliability::Reliability;
#[cfg(feature = "engine-host")]
use wz_session_core::reply_sink::{ReplyKind, ReplyRef};
use wz_session_core::sample::{QosLevel, SampleKind, SourceInfo, TimestampHint};
use wz_session_core::sink::SampleRef;

use super::state::sn_follows;

/// The bytes the ring keeps its own state in, at the start of its span.
const RING_HEAD_BYTES: usize = 32;

/// The bytes of a record's header, before its key.
const RECORD_HEAD_BYTES: usize = 88;

/// What every record and the span's data start on.
const ALIGN: usize = 8;

// The ring's state, at these offsets of the span.
const TAIL: usize = 0;
const HEAD: usize = 4;
const END: usize = 8;
const COUNT: usize = 12;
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
const R_QOS: usize = 82;
/// The record after this one in its source's chain ([`Chain`]), as its offset plus one: 0 at the
/// chain's end.
const R_NEXT: usize = 84;

// What a record's flags say it holds.
const F_DEL: u32 = 1;
const F_SOURCE: u32 = 1 << 1;
const F_ENCODING: u32 = 1 << 2;
const F_SCHEMA: u32 = 1 << 3;
const F_ATTACHMENT: u32 = 1 << 4;
const F_STAMPED: u32 = 1 << 6;
const F_QOS: u32 = 1 << 7;
const F_BEST_EFFORT: u32 = 1 << 8;

/// The owner a dead record carries: no one's.
const DEAD: u32 = 0;

/// `n` rounded up to [`ALIGN`].
const fn round_up(n: usize) -> usize {
    match n.checked_add(ALIGN - 1) {
        Some(n) => n & !(ALIGN - 1),
        None => usize::MAX & !(ALIGN - 1),
    }
}

/// The bytes of records a span of `span` bytes holds.
const fn capacity(span: usize) -> usize {
    span.saturating_sub(RING_HEAD_BYTES) & !(ALIGN - 1)
}

/// The bytes of a span that holds `samples` records (one at least) of `sample_bytes` each beyond
/// their headers, the ring's own state included; `None` past the address space.
#[cfg(feature = "engine-host")]
pub(crate) fn span_for(samples: usize, sample_bytes: usize) -> Option<usize> {
    let record = RECORD_HEAD_BYTES.checked_add(sample_bytes)?;
    if record > usize::MAX - ALIGN {
        return None;
    }
    round_up(record)
        .checked_mul(samples.max(1))?
        .checked_add(RING_HEAD_BYTES)
}

/// The most records a span of `span` bytes holds at once: each takes its header at least.
#[cfg(feature = "engine-host")]
pub(crate) const fn most_records(span: usize) -> usize {
    capacity(span) / RECORD_HEAD_BYTES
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

/// Copy `run` to `at` of `bytes` and answer the offset after it: whole where it lies whole in
/// them, as [`put_bytes`] puts a slice.
fn put_run(bytes: &mut [u8], at: usize, run: RunRef<'_>) -> usize {
    if let Some(place) = bytes
        .get_mut(at..)
        .and_then(|rest| rest.get_mut(..run.len()))
    {
        let _ = run.copy_into(place);
    }
    at.saturating_add(run.len())
}

/// A word as a `u32` the ring keeps, which a length the ring holds always is.
fn word(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// A sample as the ring writes it: each of its byte strings in one slice or walked across the
/// memory of whoever lent it ([`RunRef`]), and its stamps, read once.
pub(crate) struct Incoming<'a> {
    keyexpr: &'a str,
    payload: RunRef<'a>,
    kind: SampleKind,
    encoding: Option<(u32, Option<RunRef<'a>>)>,
    attachment: Option<RunRef<'a>>,
    source_info: Option<&'a SourceInfo>,
    timestamp: Option<TimestampHint>,
    qos: Option<QosLevel>,
    reliability: Reliability,
}

impl<'a> Incoming<'a> {
    /// The record a subscriber was handed, its attachment wherever the record held it.
    fn of(view: &SampleRef<'a>) -> Self {
        let sample = *view;
        Self {
            keyexpr: sample.keyexpr,
            payload: RunRef::Flat(sample.payload),
            kind: sample.kind,
            encoding: sample
                .encoding
                .map(|(packed_id, schema)| (packed_id, schema.map(RunRef::Flat))),
            attachment: sample
                .attachment
                .or_else(|| sample.attachment_shared.map(|bytes| &**bytes))
                .map(RunRef::Flat),
            source_info: sample.source_info,
            timestamp: sample
                .timestamp
                .and_then(|(time, zid)| TimestampHint::new(time, zid)),
            qos: sample.qos,
            reliability: sample.reliability,
        }
    }

    /// The sample a recovery or history reply recovers, read as [`super::plans::recovered_record`]
    /// reads it: a Del with no payload for a Del reply, no QoS and the default reliability; `None`
    /// for an error reply, which recovers nothing.
    #[cfg(feature = "engine-host")]
    pub(crate) fn of_reply(reply: &ReplyRef<'a>) -> Option<Self> {
        let (kind, payload) = match reply.kind {
            ReplyKind::Err => return None,
            ReplyKind::Del => (SampleKind::Del, RunRef::EMPTY),
            ReplyKind::Put => (SampleKind::Put, reply.payload),
        };
        Some(Self {
            keyexpr: reply.keyexpr,
            payload,
            kind,
            encoding: reply.encoding,
            attachment: reply
                .attachment
                .or_else(|| reply.attachment_shared.map(|bytes| RunRef::Flat(&**bytes))),
            source_info: reply.source_info,
            timestamp: reply
                .timestamp
                .and_then(|stamp| TimestampHint::new(stamp.time, stamp.zid)),
            qos: None,
            reliability: Reliability::default(),
        })
    }

    /// The schema, when its encoding names one.
    fn schema(&self) -> Option<RunRef<'a>> {
        self.encoding.and_then(|(_, schema)| schema)
    }

    /// The bytes the record takes, padding included; `None` past the address space.
    fn bytes(&self) -> Option<usize> {
        let bytes = RECORD_HEAD_BYTES
            .checked_add(self.keyexpr.len())?
            .checked_add(self.schema().map_or(0, |schema| schema.len()))?
            .checked_add(self.payload.len())?
            .checked_add(self.attachment.map_or(0, |attachment| attachment.len()))?;
        (bytes <= usize::MAX - ALIGN).then(|| round_up(bytes))
    }
}

/// A subscriber's hold-back ring, read and written over the bytes of its span. It holds the span by
/// its address and forms a reference to no more of it than an operation reads or writes: a record a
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
    /// The ring the span at `span` holds, or `None` for a span too short for one record of no
    /// sample, or not laid on the records' alignment.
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
    fn capacity(&self) -> usize {
        self.len
    }

    fn state(&self, at: usize) -> usize {
        head_u32(self.head(), at) as usize
    }

    fn set_state(&mut self, at: usize, value: usize) {
        set_head_u32(self.head_mut(), at, word(value));
    }

    /// Mark the record at `at` dead: its bytes come back when the tail reaches it.
    fn kill(&mut self, at: usize) {
        if let Some(head) = self.record_mut(at) {
            set_head_u32(head, R_OWNER, DEAD);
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

    /// Write the record at `at`, of `total` bytes, of `owner`.
    fn write(&mut self, at: usize, total: usize, owner: u32, incoming: &Incoming<'_>) {
        let source_info = incoming.source_info;
        let schema = incoming.schema();
        let mut flags = 0;
        if matches!(incoming.kind, SampleKind::Del) {
            flags |= F_DEL;
        }
        if source_info.is_some() {
            flags |= F_SOURCE;
        }
        if incoming.timestamp.is_some() {
            flags |= F_STAMPED;
        }
        if incoming.qos.is_some() {
            flags |= F_QOS;
        }
        if matches!(incoming.reliability, Reliability::BestEffort) {
            flags |= F_BEST_EFFORT;
        }
        if incoming.encoding.is_some() {
            flags |= F_ENCODING;
        }
        if schema.is_some() {
            flags |= F_SCHEMA;
        }
        if incoming.attachment.is_some() {
            flags |= F_ATTACHMENT;
        }
        let ts_zid = incoming
            .timestamp
            .as_ref()
            .map_or(&[][..], TimestampHint::zid_prefix);
        let si_zid = source_info.map_or(&[][..], SourceInfo::zid_prefix);
        // The room the ring took holds the record whole, so its header lies in the span.
        let Some(head) = self.record_mut(at) else {
            return;
        };
        set_head_u32(head, R_TOTAL, word(total));
        set_head_u32(head, R_OWNER, owner);
        set_head_u32(head, R_FLAGS, flags);
        set_head_u32(head, R_KEY, word(incoming.keyexpr.len()));
        set_head_u32(head, R_PAYLOAD, word(incoming.payload.len()));
        set_head_u32(
            head,
            R_ATTACHMENT,
            word(incoming.attachment.map_or(0, |attachment| attachment.len())),
        );
        set_head_u32(
            head,
            R_ENCODING,
            incoming.encoding.map_or(0, |(packed_id, _)| packed_id),
        );
        set_head_u32(
            head,
            R_SCHEMA,
            word(schema.map_or(0, |schema| schema.len())),
        );
        set_head_u64(
            head,
            R_TIME,
            incoming.timestamp.as_ref().map_or(0, |ts| ts.time),
        );
        put_bytes(head, R_TS_ZID, ts_zid);
        put_bytes(head, R_SI_ZID, si_zid);
        set_head_u32(head, R_EID, source_info.map_or(0, |si| si.eid));
        set_head_u32(head, R_SN, source_info.map_or(0, |si| si.sn));
        head[R_TS_ZID_LEN] = ts_zid.len() as u8;
        head[R_SI_ZID_LEN] = si_zid.len() as u8;
        head[R_QOS] = incoming.qos.map_or(0, |qos| qos.raw);
        set_head_u32(head, R_NEXT, 0);
        // The room the ring took holds the record whole.
        let Some(record) = self.span_mut(at, total) else {
            return;
        };
        let mut off = put_bytes(record, RECORD_HEAD_BYTES, incoming.keyexpr.as_bytes());
        if let Some(schema) = schema {
            off = put_run(record, off, schema);
        }
        off = put_run(record, off, incoming.payload);
        if let Some(attachment) = incoming.attachment {
            put_run(record, off, attachment);
        }
    }

    /// The owner of the record at `at`.
    fn owner_at(&self, at: usize) -> u32 {
        record_u32(self.data(), at, R_OWNER)
    }

    /// The number `order` reads off the record at `at`.
    fn key_at(&self, at: usize, order: Order) -> u64 {
        match order {
            Order::Sn => u64::from(record_u32(self.data(), at, R_SN)),
            #[cfg(feature = "advanced-history")]
            Order::Time => record_head(self.data(), at).map_or(0, |head| head_u64(head, R_TIME)),
        }
    }

    /// The record after the one at `at` in its chain.
    fn next_at(&self, at: usize) -> Option<usize> {
        at_of(record_u32(self.data(), at, R_NEXT))
    }

    /// Make `next` the record after the one at `at` in its chain.
    fn set_next(&mut self, at: usize, next: Option<usize>) {
        if let Some(head) = self.record_mut(at) {
            set_head_u32(head, R_NEXT, link_of(next));
        }
    }

    /// The first record of `chain`, the one under its least key read in `order`, with its key.
    pub(crate) fn chain_first(&self, chain: &Chain, order: Order) -> Option<(u64, usize)> {
        let at = at_of(chain.first)?;
        Some((self.key_at(at, order), at))
    }

    /// The record of `chain` held under `key`, read in `order`: a walk of the chain alone, which
    /// stops at the first key past it.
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
    /// on with it ([`Self::place`]): `false` when it finds no room after the dead records at the
    /// ring's tail.
    pub(crate) fn hold_in(
        &mut self,
        chain: &mut Chain,
        owner: u32,
        order: Order,
        view: &SampleRef<'_>,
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
    pub(crate) fn chain_let_go(&mut self, chain: &mut Chain, at: usize) {
        self.chain_unlink(chain, at);
        self.let_go(at);
    }

    /// Take the record at `at` out of `chain`, and keep it: no walk writes its bytes or lets it go
    /// until [`Self::let_go`] does, so it is read where it lies meanwhile ([`record_view`]).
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
    /// on with it, answering where it lies: `None` for a sample longer than the ring, or one that
    /// finds no room after the dead records at the ring's tail, which are all it takes.
    pub(crate) fn place(&mut self, owner: u32, view: &SampleRef<'_>) -> Option<usize> {
        self.place_parts(owner, &Incoming::of(view))
    }

    /// [`Self::place`] of a sample whose byte strings may lie walked ([`Incoming`]).
    // Out of line: a held sample, a sample handed on and a recovered reply keep through this one
    // body.
    #[inline(never)]
    pub(crate) fn place_parts(&mut self, owner: u32, incoming: &Incoming<'_>) -> Option<usize> {
        let need = incoming.bytes().filter(|need| *need <= self.capacity())?;
        loop {
            if let Some(at) = self.take_room(need) {
                self.write(at, need, owner, incoming);
                return Some(at);
            }
            if self.state(COUNT) == 0 || self.owner_at(self.state(TAIL)) != DEAD {
                return None;
            }
            self.pop_tail();
        }
    }

    /// The sample of the record at `at`, read where it lies, as a subscriber hands it on.
    pub(crate) fn view_at(&self, at: usize) -> Option<RecordView<'_>> {
        view_in(self.data(), at)
    }

    /// Let the record at `at` go, and take back the bytes of the dead records at the ring's tail.
    // Out of line: each record a recovery is done with inlined the kill and the take back.
    #[inline(never)]
    pub(crate) fn let_go(&mut self, at: usize) {
        self.kill(at);
        self.take_back();
    }

    /// Take back the bytes of the dead records at the ring's tail.
    fn take_back(&mut self) {
        while self.state(COUNT) != 0 && self.owner_at(self.state(TAIL)) == DEAD {
            self.pop_tail();
        }
    }
}

/// The sample of the record at `at` of `data`, read where it lies, as a subscriber hands it on.
fn view_in(data: &[u8], at: usize) -> Option<RecordView<'_>> {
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
    Some(RecordView {
        keyexpr,
        payload,
        source_info,
        timestamp,
        kind: if flags & F_DEL != 0 {
            SampleKind::Del
        } else {
            SampleKind::Put
        },
        encoding: (flags & F_ENCODING != 0).then(|| (head_u32(head, R_ENCODING), schema)),
        attachment,
        qos: (flags & F_QOS != 0).then(|| QosLevel::from_raw(head[R_QOS])),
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
#[cfg(any(test, feature = "engine-host"))]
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

/// Which number of its records orders what one owner holds: a sample's sequence number, or its
/// timestamp's time.
#[derive(Clone, Copy)]
pub(crate) enum Order {
    Sn,
    #[cfg(feature = "advanced-history")]
    Time,
}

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

/// The records one source holds back, in key order: its first record and how many it holds,
/// each record naming the next (`R_NEXT`), as zenoh-pico's per-source sorted map heads its
/// samples. The source's row keeps it, so its held samples are found by its own chain and not by a
/// walk of the ring past every other source's records.
#[derive(Default)]
pub(crate) struct Chain {
    /// The first record's offset plus one; 0 for none.
    first: u32,
    /// How many records the chain holds.
    len: u32,
}

impl Chain {
    /// How many samples the source holds back.
    pub(crate) fn held(&self) -> usize {
        self.len as usize
    }
}

/// A record's offset as a link of a chain holds it: plus one, so 0 says none.
fn link_of(at: Option<usize>) -> u32 {
    at.map_or(0, |at| word(at).saturating_add(1))
}

/// The offset a link of a chain names, `None` for none ([`link_of`]).
fn at_of(link: u32) -> Option<usize> {
    link.checked_sub(1).map(|at| at as usize)
}

/// A held sample as a subscriber hands it on, read where its record lies.
pub(crate) struct RecordView<'a> {
    keyexpr: &'a str,
    payload: &'a [u8],
    source_info: Option<SourceInfo>,
    timestamp: Option<TimestampHint>,
    kind: SampleKind,
    encoding: Option<(u32, Option<&'a [u8]>)>,
    attachment: Option<&'a [u8]>,
    qos: Option<QosLevel>,
    reliability: Reliability,
}

impl RecordView<'_> {
    /// The held sample as the record a subscriber is handed, every part read where it lies.
    pub(crate) fn record(&self) -> SampleRef<'_> {
        SampleRef {
            qos: self.qos,
            attachment: self.attachment,
            timestamp: self
                .timestamp
                .as_ref()
                .map(|stamp| (stamp.time, stamp.zid.as_slice())),
            source_info: self.source_info.as_ref(),
            encoding: self.encoding,
            ..SampleRef::new(self.keyexpr, self.payload, self.kind, self.reliability)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The ring `span` holds.
    fn over(span: &mut [u8]) -> Option<RecordRing<'_>> {
        // SAFETY: the span is borrowed mutably for the ring's life.
        unsafe { RecordRing::over_raw(NonNull::from(span)) }
    }

    /// The owner the tests hold records under.
    const OWNER: u32 = 7;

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

    /// How many records of `owner` the ring holds, read by a walk of every record oldest first.
    fn live(ring: &RecordRing<'_>, owner: u32) -> usize {
        let (end, wrapped) = (ring.state(END), ring.state(WRAPPED) != 0);
        let (mut at, mut live) = (ring.state(TAIL), 0);
        for _ in 0..ring.state(COUNT) {
            if wrapped && at >= end {
                at = 0;
            }
            if ring.owner_at(at) == owner {
                live += 1;
            }
            let total = record_u32(ring.data(), at, R_TOTAL) as usize;
            if total == 0 {
                break;
            }
            at += total;
        }
        live
    }

    /// The ring's state is the first bytes of its span, each field the word at its offset, so a
    /// span the session zeroed is an empty ring. Turned red by a state taken from anywhere but
    /// the span's start (`RecordRing::over`), or a field read at another place than it is written.
    #[test]
    fn the_rings_state_is_the_first_words_of_its_span() {
        let mut span = words(RING_HEAD_BYTES + 256);
        {
            let mut ring = over(bytes(&mut span)).expect("a span of whole records");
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
        let mut ring = over(bytes(&mut span)).expect("a span of whole records");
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
            .copy_from_slice(&OWNER.to_ne_bytes());
        assert_eq!(ring.owner_at(at), DEAD);
        assert!(ring.view_at(at).is_none());
        ring.let_go(at);
        assert_eq!(
            ring.data()[at + R_OWNER..at + R_OWNER + 4],
            OWNER.to_ne_bytes(),
            "nothing was written for it"
        );
        assert_eq!(ring.state(COUNT), 0, "and the ring holds no record");
    }

    /// A record the ring writes reads back field by field through its header: its lengths, its
    /// stamps, its key and its parts. Turned red by a field written at one offset and read at
    /// another, or a header taken at another place than the record's.
    #[test]
    fn a_held_record_reads_back_through_its_header() {
        let mut span = words(RING_HEAD_BYTES + 512);
        let mut ring = over(bytes(&mut span)).expect("a span of whole records");
        let zid = [0xA5u8; 16];
        let source = SourceInfo::new(&zid, 9, 41);
        let view = SampleRef {
            attachment: Some(b"att"),
            timestamp: Some((0x1234_5678_9ABC_DEF0, &zid[..])),
            source_info: Some(&source),
            encoding: Some((5, Some(b"schema"))),
            qos: Some(QosLevel::from_raw(3)),
            ..SampleRef::new(
                "demo/ring",
                b"payload",
                SampleKind::Put,
                Reliability::BestEffort,
            )
        };
        let at = ring.place(OWNER, &view).expect("room for the record");
        assert_eq!(live(&ring, OWNER), 1);
        let held = ring.view_at(at).expect("the record reads back");
        let record = held.record();
        assert_eq!(record.keyexpr, "demo/ring");
        assert_eq!(record.payload, b"payload");
        assert_eq!(record.attachment, Some(&b"att"[..]));
        assert_eq!(record.encoding, Some((5, Some(&b"schema"[..]))));
        assert_eq!(
            record.timestamp,
            Some((0x1234_5678_9ABC_DEF0, &zid[..])),
            "the time and its clock"
        );
        let source = record.source_info.expect("the record keeps its source");
        assert_eq!((source.eid, source.sn), (9, 41));
        assert_eq!(record.qos.map(|qos| qos.raw), Some(3));
        assert!(matches!(record.reliability, Reliability::BestEffort));
        assert!(matches!(record.kind, SampleKind::Put));
    }

    /// A sample longer than the ring's records is refused and writes nothing. Turned red by a
    /// place that writes a record past the span, or that lets the ring's records go first.
    #[test]
    fn a_sample_longer_than_the_ring_is_refused() {
        let mut span = words(RING_HEAD_BYTES + 2 * 96);
        let mut ring = over(bytes(&mut span)).expect("a span of whole records");
        let small = SampleRef::new("k/a", b"x", SampleKind::Put, Reliability::Reliable);
        assert!(ring.place(OWNER, &small).is_some());
        let long = [0u8; 2 * 96];
        let long = SampleRef::new("k/a", &long, SampleKind::Put, Reliability::Reliable);
        assert!(ring.place(OWNER, &long).is_none());
        assert_eq!(live(&ring, OWNER), 1, "the held record stays");
    }

    /// A reply whose parts lie walked is written whole into one record, every part in order, and
    /// reads back in one slice each: what a subscriber hands on of a reply a cache of its own
    /// session answered in chunks. Turned red by a record that keeps a walked part's first slice
    /// alone, or counts its length short.
    #[cfg(feature = "engine-host")]
    #[test]
    fn a_walked_reply_is_placed_whole_in_one_record() {
        use wz_session_core::byte_run::RunWalk;
        use wz_session_core::reply_sink::{ReplyKind, ReplyRef};

        struct Two(&'static [u8], &'static [u8]);
        impl RunWalk for Two {
            fn len(&self) -> usize {
                self.0.len() + self.1.len()
            }
            fn each(&self, f: &mut dyn FnMut(&[u8])) {
                f(self.0);
                f(self.1);
            }
        }
        let (payload, schema, attachment) = (
            Two(b"PAY", b"LOAD"),
            Two(b"te", b"xt"),
            Two(b"ATT", b"ACHED"),
        );
        let reply = ReplyRef {
            payload: RunRef::Walked(&payload),
            encoding: Some((0x0B, Some(RunRef::Walked(&schema)))),
            attachment: Some(RunRef::Walked(&attachment)),
            ..ReplyRef::new(1, "demo/k", ReplyKind::Put, &[])
        };
        let mut span = words(RING_HEAD_BYTES + 512);
        let mut ring = over(bytes(&mut span)).expect("a span of whole records");
        let parts = Incoming::of_reply(&reply).expect("a Put reply");
        let at = ring
            .place_parts(OWNER, &parts)
            .expect("room for the record");
        let view = ring.view_at(at).expect("the record reads back");
        let record = view.record();
        assert_eq!(record.keyexpr, "demo/k");
        assert_eq!(record.payload, b"PAYLOAD");
        assert_eq!(record.attachment, Some(&b"ATTACHED"[..]));
        assert_eq!(record.encoding, Some((0x0B, Some(&b"text"[..]))));
        assert!(
            Incoming::of_reply(&ReplyRef::new(1, "demo/k", ReplyKind::Err, &[])).is_none(),
            "an error reply holds no sample"
        );
    }

    /// The payloads `chain` holds, first to last.
    fn payloads(ring: &RecordRing<'_>, chain: &Chain) -> Vec<Vec<u8>> {
        let mut seen = Vec::new();
        let mut next = at_of(chain.first);
        while let Some(at) = next {
            let view = ring.view_at(at).expect("a held record");
            seen.push(view.record().payload.to_vec());
            next = ring.next_at(at);
        }
        seen
    }

    /// The hold-back's place takes the dead records at the ring's tail and lets nothing live go:
    /// with every record live it refuses, and once its oldest is let go it keeps. Turned red by a
    /// place that pops a live tail.
    #[test]
    fn a_hold_lets_no_live_record_go() {
        let mut span = words(RING_HEAD_BYTES + 3 * 96);
        let mut ring = over(bytes(&mut span)).expect("a span of whole records");
        let mut chain = Chain::default();
        fn sample(payload: &'static [u8]) -> SampleRef<'static> {
            SampleRef::new("k/a", payload, SampleKind::Put, Reliability::BestEffort)
        }
        for payload in [b"h-one", b"h-two", b"h-thr"] {
            assert!(ring.hold_in(&mut chain, OWNER, Order::Sn, &sample(payload)));
        }
        assert!(
            !ring.hold_in(&mut chain, OWNER, Order::Sn, &sample(b"h-fou")),
            "no live record goes for room"
        );
        assert_eq!(live(&ring, OWNER), 3);
        let (_, oldest) = ring.chain_first(&chain, Order::Sn).expect("a held record");
        ring.chain_let_go(&mut chain, oldest);
        assert!(
            ring.hold_in(&mut chain, OWNER, Order::Sn, &sample(b"h-fou")),
            "the dead tail's room is taken"
        );
        assert_eq!(
            payloads(&ring, &chain),
            vec![b"h-two".to_vec(), b"h-thr".to_vec(), b"h-fou".to_vec()]
        );
        let (_, at) = ring.chain_first(&chain, Order::Sn).expect("a held record");
        let view = ring.view_at(at).expect("a record read where it lies");
        assert!(
            matches!(view.record().reliability, Reliability::BestEffort),
            "the view's reliability is kept with it"
        );
    }

    /// A sample on `k/a` numbered `sn` by one publisher, one byte of payload.
    fn numbered(sn: u32) -> wz_session_core::sample::Sample {
        let mut sample = wz_session_core::sample::Sample::new_put("k/a", vec![sn as u8]);
        sample.source_info = Some(SourceInfo::new(&[0x02], 7, sn));
        sample
    }

    /// The sequence numbers `chain` hands on, first to last, each record let go as it goes.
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
    #[test]
    fn two_sources_interleaved_in_the_ring_are_handed_each_in_its_order() {
        let mut span = words(RING_HEAD_BYTES + 8 * 96);
        let mut ring = over(bytes(&mut span)).expect("a span of whole records");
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
            assert!(ring.hold_in(chain, OWNER, Order::Sn, &numbered(sn).record()));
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
        assert_eq!(live(&ring, OWNER), 0, "every record was let go");
    }

    /// A source let go of frees its chain's records once, and the other source's chain stands.
    /// Turned red by a record of the chain left held, or one of another chain let go with it.
    #[cfg(feature = "advanced-retention")]
    #[test]
    fn a_source_let_go_of_frees_its_chains_records_once() {
        let mut span = words(RING_HEAD_BYTES + 8 * 96);
        let mut ring = over(bytes(&mut span)).expect("a span of whole records");
        let (mut gone, mut stays) = (Chain::default(), Chain::default());
        for sn in [3, 1, 2] {
            assert!(ring.hold_in(&mut gone, OWNER, Order::Sn, &numbered(sn).record()));
        }
        assert!(ring.hold_in(&mut stays, OWNER, Order::Sn, &numbered(7).record()));
        ring.chain_let_go_all(&mut gone);
        assert_eq!(gone.held(), 0);
        assert!(ring.chain_first(&gone, Order::Sn).is_none());
        assert_eq!(
            live(&ring, OWNER),
            1,
            "only the other source's record stands"
        );
        assert_eq!(handed(&mut ring, &mut stays), [7]);
    }

    /// A record taken out of its chain and kept reads back unchanged where it lies, through a view
    /// of its own bytes alone, after the ring has held and let go of other records beside it: no
    /// later write lands on it, and the spare room never takes it back while it is kept. Its room
    /// comes back once it is let go of. Turned red by a write into a kept record's bytes, or a
    /// hold that takes a live record's room (`Room::Spare` reclaiming it).
    #[test]
    fn a_kept_record_reads_back_unchanged_while_the_ring_writes_others() {
        let mut span = words(RING_HEAD_BYTES + 8 * 96);
        let base = NonNull::from(bytes(&mut span));
        // SAFETY: the span stands for the test, and the kept record is read only while it is kept.
        let mut ring = unsafe { RecordRing::over_raw(base) }.expect("a span of whole records");
        let mut chain = Chain::default();
        assert!(ring.hold_in(&mut chain, OWNER, Order::Sn, &numbered(1).record()));
        let (_, kept) = ring
            .chain_first(&chain, Order::Sn)
            .expect("the record is held");
        ring.chain_unlink(&mut chain, kept);
        assert_eq!(chain.held(), 0, "the record left its chain");
        assert_eq!(live(&ring, OWNER), 1, "and is kept");
        let mut written = 0;
        for sn in 2..40 {
            if ring.hold_in(&mut chain, OWNER, Order::Sn, &numbered(sn).record()) {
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
        assert_eq!(view.record().keyexpr, "k/a");
        assert_eq!(view.record().payload, [1]);
        ring.let_go(kept);
        assert_eq!(live(&ring, OWNER), 0, "let go of, its room comes back");
        assert!(ring.hold_in(&mut chain, OWNER, Order::Sn, &numbered(50).record()));
    }
}
