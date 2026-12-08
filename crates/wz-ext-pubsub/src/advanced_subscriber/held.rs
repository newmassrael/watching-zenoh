// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The samples an advanced subscriber holds back while it waits for what comes before them
//! ([`super::HoldBack`]): each a chain of chunks of a table, as a cache keeps its samples, written
//! and read through the bodies the cache's chains are ([`crate::advanced_cache::chunks`]).
//!
//! The chunks are a share the subscriber holds alone ([`ChunkShare`]): of its session's table,
//! or every chunk of a span its host lent or it keeps. A record's first chunk holds, after the table's link, the link to the next record of its source's chain, the
//! sample's fixed header and its key's length; its key, encoding schema, payload and attachment
//! follow as one stream across the chain. A record takes only chunks no other record holds and
//! gives them back as it goes, so a sample is refused only when the table has too few free.
//!
//! A source's records are a list in key order its row heads ([`Chain`]), read under the borrow
//! of the subscriber's state. A record kept apart from every chain is held by a token of its own
//! ([`Kept`]): only its holder reads it, which it may with the state let go of, and letting it go
//! takes the token, so no read of it outlives it.

use core::ptr::NonNull;

use wz_session_core::byte_run::RunRef;
use wz_session_core::chunks::{ChunkId, ChunkShare, LINK_BYTES};
use wz_session_core::sample::{SourceInfo, TimestampHint};

use super::state::sn_follows;
use super::walked::WalkedSample;
use crate::advanced_cache::chunks::{lent_table, ChainRun, Chunks, Stream, CHUNK_BYTES};
use crate::sample_head::{read_head, write_head, Head, HeadIn, SampleHead, HEAD_BYTES};

// A record's first chunk, at these offsets.
/// The record after this one in its source's chain ([`Chain`]), [`NONE`] at its end.
const R_NEXT: usize = LINK_BYTES;
/// The sample's own header ([`crate::sample_head`]).
const R_HEAD: usize = R_NEXT + LINK_BYTES;
/// The bytes of the key, which the stream starts with.
const R_KEY: usize = R_HEAD + HEAD_BYTES;
/// The bytes of a record's first chunk before its stream.
const RECORD_HEAD_BYTES: usize = R_KEY + 4;

// A chunk holds a record's header whole.
const _: () = assert!(RECORD_HEAD_BYTES <= CHUNK_BYTES);

/// The link that names no record.
const NONE: u32 = u32::MAX;

/// The bytes of a record's stream, its header's included: what its chain holds past the links.
fn stream_bytes(sample: &WalkedSample<'_>) -> Option<usize> {
    sample
        .parts()
        .iter()
        .try_fold(RECORD_HEAD_BYTES - LINK_BYTES, |sum, part| {
            sum.checked_add(part.len())
        })
}

/// How many chunks a record whose key, payload, schema and attachment take `sample_bytes` holds.
#[cfg(feature = "engine-host")]
fn chunks_of_record(sample_bytes: usize) -> Option<usize> {
    let stream = (RECORD_HEAD_BYTES - LINK_BYTES).checked_add(sample_bytes)?;
    Some(stream.div_ceil(CHUNK_BYTES - LINK_BYTES).max(1))
}

/// The bytes of a span that holds `samples` records (one at least) whose key, payload, schema and
/// attachment take `sample_bytes` each: chunks alone, the share that hands them out lying with the
/// subscriber; `None` past the address space.
#[cfg(feature = "engine-host")]
pub(crate) fn span_for(samples: usize, sample_bytes: usize) -> Option<usize> {
    let chunks = chunks_of_record(sample_bytes)?.checked_mul(samples.max(1))?;
    crate::advanced_cache::chunks::span_bytes(chunks)
}

/// The most records a span of `span` bytes holds at once: each takes a chunk at least.
#[cfg(all(test, feature = "engine-host"))]
pub(crate) fn most_records(span: usize) -> usize {
    span / CHUNK_BYTES
}

/// Every chunk of the zeroed span at `span`, as a share its one holder hands out: `None` for a span
/// off a chunk's alignment, or too short for one chunk.
///
/// # Safety
/// The span is zero, valid for reads and writes, and reached by nothing but the share and what it
/// hands out while any of them lives.
pub(crate) unsafe fn span_share(span: NonNull<[u8]>) -> Option<ChunkShare> {
    // SAFETY: the caller's.
    let table = unsafe { lent_table(span) }?;
    let share = ChunkShare::whole(table);
    (share.reserved() > 0).then_some(share)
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

/// The link a chain keeps of `id`.
fn link_of(id: Option<ChunkId>) -> u32 {
    id.and_then(|id| u32::try_from(id.index()).ok())
        .unwrap_or(NONE)
}

/// The record a link names.
fn linked(link: u32) -> Option<ChunkId> {
    (link != NONE).then(|| ChunkId::from_index(link))
}

/// The sample's header in a record's first chunk `first`.
fn head_of(first: &[u8]) -> Option<&Head> {
    first.get(R_HEAD..)?.first_chunk::<HEAD_BYTES>()
}

/// The subscriber's hold-back: its share of chunks, by its address, and where the chunks lie. A
/// handle: every operation reaches the share for itself alone and forms no reference that outlives
/// it, so a host that reads a kept record with the state let go of reads it while a walk of the
/// state takes and gives other chunks.
#[derive(Clone, Copy)]
pub(crate) struct Held {
    share: NonNull<ChunkShare>,
    chunks: Chunks<'static>,
}

impl Held {
    /// The hold-back over the share at `share`: `None` for a share of no chunk.
    ///
    /// # Safety
    /// The share stays at `share`, its chunks standing, and is reached by nothing but the hold-back
    /// while any handle of it, or anything it hands out, lives.
    pub(crate) unsafe fn over(share: NonNull<ChunkShare>) -> Option<Self> {
        // SAFETY: the caller's.
        let held = unsafe { share.as_ref() };
        if held.reserved() == 0 {
            return None;
        }
        // SAFETY: the caller's: the chunks stand while the hold-back does.
        let chunks = unsafe { Chunks::standing(held.table()) };
        Some(Self { share, chunks })
    }

    /// Where the hold-back's first chunk lies.
    #[cfg(all(test, feature = "engine-host"))]
    pub(crate) fn first_chunk_address(&self) -> usize {
        self.chunks.bytes(ChunkId::from_index(0)).as_ptr() as usize
    }

    /// Whether `address` lies in the chunks the hold-back's are among.
    #[cfg(feature = "advanced-recovery")]
    pub(crate) fn holds(&self, address: usize) -> bool {
        self.chunks.holds(address)
    }

    /// The share, for one take or give.
    fn share(&mut self) -> &mut ChunkShare {
        // SAFETY: the share stays where it was laid (`Self::over`), and no reference formed by
        // another operation outlives that operation.
        unsafe { self.share.as_mut() }
    }

    /// Keep `sample` as a record of no chain: `None` when the table has too few chunks free.
    // Out of line: a held sample, an entry kept for its turn and a token's key keep through this
    // one body.
    #[inline(never)]
    fn place(&mut self, sample: &WalkedSample<'_>) -> Option<ChunkId> {
        let stream = stream_bytes(sample)?;
        let head = self.share().take_chain(stream)?;
        let chunks = self.chunks;
        // SAFETY: the chain was taken for this record, its stream whole, and nothing else reaches
        // it until it is linked or its token handed out.
        unsafe {
            let first = chunks.bytes_mut(head);
            set_u32(first, R_NEXT, NONE);
            set_u32(first, R_KEY, word(sample.keyexpr.len()));
            if let Some(head) = first
                .get_mut(R_HEAD..)
                .and_then(<[u8]>::first_chunk_mut::<HEAD_BYTES>)
            {
                write_head(
                    head,
                    &HeadIn {
                        kind: sample.kind,
                        payload: sample.payload.len(),
                        attachment: sample.attachment.map(|attachment| attachment.len()),
                        encoding: sample.encoding.map(|(packed_id, _)| packed_id),
                        schema: sample.schema().map(|schema| schema.len()),
                        source_info: sample.source_info,
                        timestamp: sample.timestamp.as_ref(),
                        qos: sample.qos,
                        reliability: sample.reliability,
                        shared: false,
                    },
                );
            }
            let mut stream = Stream::at(head, RECORD_HEAD_BYTES - LINK_BYTES);
            for part in [
                sample.keyexpr,
                sample.schema().unwrap_or(RunRef::EMPTY),
                sample.payload,
                sample.attachment.unwrap_or(RunRef::EMPTY),
            ] {
                part.each(&mut |slice| stream.put(chunks, slice));
            }
        }
        Some(head)
    }

    /// Let the record `id` go, its chunks given back.
    fn give(&mut self, id: ChunkId) {
        // SAFETY: the record's chain was taken by `Self::place` and is let go of once, here.
        unsafe { self.share().give_chain(id) };
    }

    /// The number `order` reads off the record `id`.
    fn key_at(&self, id: ChunkId, order: Order) -> u64 {
        let first = self.chunks.bytes(id);
        match order {
            Order::Sn => u64::from(get_u32(first, R_HEAD + crate::sample_head::SN)),
            #[cfg(feature = "advanced-history")]
            Order::Time => head_of(first).map_or(0, |head| {
                crate::sample_head::get_u64(head, crate::sample_head::TIME)
            }),
        }
    }

    /// The record after `id` in its chain.
    fn next_at(&self, id: ChunkId) -> Option<ChunkId> {
        linked(get_u32(self.chunks.bytes(id), R_NEXT))
    }

    /// Make `next` the record after `id` in its chain.
    fn set_next(&mut self, id: ChunkId, next: Option<ChunkId>) {
        // SAFETY: the record is of a chain the state holds, borrowed mutably for the call.
        set_u32(unsafe { self.chunks.bytes_mut(id) }, R_NEXT, link_of(next));
    }

    /// The first record of `chain`, the one under its least key read in `order`, with its key.
    pub(crate) fn chain_first(&self, chain: &Chain, order: Order) -> Option<(u64, ChunkId)> {
        let id = linked(chain.first)?;
        Some((self.key_at(id, order), id))
    }

    /// The record of `chain` held under `key`, read in `order`: a walk of the chain alone, which
    /// stops at the first key past it.
    pub(crate) fn chain_find(&self, chain: &Chain, order: Order, key: u64) -> Option<ChunkId> {
        let mut next = linked(chain.first);
        for _ in 0..chain.len {
            let id = next?;
            let held = self.key_at(id, order);
            if held == key {
                return Some(id);
            }
            if order.follows(key, held) {
                return None;
            }
            next = self.next_at(id);
        }
        None
    }

    /// Hold `sample` in `chain`, after every record of the chain whose key read in `order` is
    /// at most its own: `false` when the table has too few chunks free.
    pub(crate) fn hold_in(
        &mut self,
        chain: &mut Chain,
        order: Order,
        sample: &WalkedSample<'_>,
    ) -> bool {
        let Some(id) = self.place(sample) else {
            return false;
        };
        let key = self.key_at(id, order);
        let (mut before, mut next) = (None, linked(chain.first));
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
        self.set_next(id, next);
        match before {
            Some(before) => self.set_next(before, Some(id)),
            None => chain.first = link_of(Some(id)),
        }
        chain.len = chain.len.saturating_add(1);
        true
    }

    /// Let the record `id` of `chain` go, taken out of the chain.
    pub(crate) fn chain_let_go(&mut self, chain: &mut Chain, id: ChunkId) {
        let kept = self.chain_unlink(chain, id);
        self.let_go(kept);
    }

    /// Take the record `id` out of `chain`, kept apart from every chain by the token answered.
    pub(crate) fn chain_unlink(&mut self, chain: &mut Chain, id: ChunkId) -> Kept {
        let after = self.next_at(id);
        let mut unlinked = linked(chain.first) == Some(id);
        if unlinked {
            chain.first = link_of(after);
        } else {
            let mut next = linked(chain.first);
            for _ in 0..chain.len {
                let Some(held) = next else {
                    break;
                };
                next = self.next_at(held);
                if next == Some(id) {
                    self.set_next(held, after);
                    unlinked = true;
                    break;
                }
            }
        }
        if unlinked {
            chain.len = chain.len.saturating_sub(1);
        }
        Kept(id)
    }

    /// Let every record of `chain` go: the source that held them goes, or the subscriber.
    #[cfg(any(feature = "advanced-retention", feature = "engine-host"))]
    pub(crate) fn chain_let_go_all(&mut self, chain: &mut Chain) {
        let mut next = linked(chain.first);
        for _ in 0..chain.len {
            let Some(id) = next else {
                break;
            };
            next = self.next_at(id);
            self.give(id);
        }
        *chain = Chain::default();
    }

    /// Keep `sample` apart from every chain, held by the token answered: `None` when the table
    /// has too few chunks free.
    #[cfg(feature = "engine-host")]
    pub(crate) fn keep(&mut self, sample: &WalkedSample<'_>) -> Option<Kept> {
        self.place(sample).map(Kept)
    }

    /// Let the record `kept` holds go.
    pub(crate) fn let_go(&mut self, kept: Kept) {
        self.give(kept.0);
    }

    /// The record of `chain` at `id`, read where it lies for as long as the chain is borrowed.
    pub(crate) fn chained<'c>(&self, _chain: &'c Chain, id: ChunkId) -> Option<HeldRuns<'c>> {
        self.runs(id)
    }

    /// The record `kept` holds, read where it lies for as long as the token is borrowed: its
    /// holder's alone, so it is read with nothing else held.
    pub(crate) fn read<'k>(&self, kept: &'k Kept) -> Option<HeldRuns<'k>> {
        self.runs(kept.0)
    }

    /// The record `id`, read where it lies, for as long as its caller's borrow of what holds it.
    // Out of line: a record a chain holds, one kept for its turn and a get's key read through this
    // one body.
    #[inline(never)]
    fn runs<'r>(&self, id: ChunkId) -> Option<HeldRuns<'r>> {
        let chunks: Chunks<'r> = self.chunks;
        let first = chunks.bytes(id);
        let head = read_head(head_of(first)?);
        let key = get_u32(first, R_KEY) as usize;
        let schema = head.schema.unwrap_or(0);
        let start = RECORD_HEAD_BYTES - LINK_BYTES;
        let run = |at: usize, len: usize| ChainRun::of(chunks, id, start.saturating_add(at), len);
        let after_schema = key.saturating_add(schema);
        let after_payload = after_schema.saturating_add(head.payload);
        Some(HeldRuns {
            keyexpr: run(0, key),
            schema: head.schema.map(|len| run(key, len)),
            payload: run(after_schema, head.payload),
            attachment: head.attachment.map(|len| run(after_payload, len)),
            source_info: head.source_info.clone(),
            head,
        })
    }
}

/// A word as a header keeps a length, which every length a record holds is.
fn word(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// A record held back, read where its chain lies: its header and where each part lies.
pub(crate) struct HeldRuns<'r> {
    head: SampleHead,
    source_info: Option<SourceInfo>,
    keyexpr: ChainRun<'r>,
    schema: Option<ChainRun<'r>>,
    payload: ChainRun<'r>,
    attachment: Option<ChainRun<'r>>,
}

impl HeldRuns<'_> {
    /// The record's timestamp, when it carries one.
    pub(crate) fn timestamp(&self) -> Option<TimestampHint> {
        self.head.timestamp.clone()
    }

    /// The record as a sample a subscriber hands on, each part lent where it lies: in one slice
    /// where it lies in one chunk, else walked.
    pub(crate) fn sample(&self) -> WalkedSample<'_> {
        WalkedSample {
            keyexpr: self.keyexpr.as_run(),
            payload: self.payload.as_run(),
            kind: self.head.kind,
            encoding: self
                .head
                .encoding
                .map(|packed_id| (packed_id, self.schema.as_ref().map(ChainRun::as_run))),
            attachment: self.attachment.as_ref().map(ChainRun::as_run),
            source_info: self.source_info.as_ref(),
            timestamp: self.head.timestamp.clone(),
            qos: self.head.qos,
            reliability: self.head.reliability,
        }
    }
}

/// A record kept apart from every source's chain, held by this token alone: what an entry walked
/// from inside a walk, a recovered reply or a token's key is kept as until its holder is done with
/// it. Read only through it ([`Held::read`]) and let go of by giving it up ([`Held::let_go`]).
#[must_use = "a kept record is let go of, or its chunks stay taken"]
pub(crate) struct Kept(ChunkId);

impl Kept {
    /// The token as the word a get's ask carries it in ([`wz_capi_port::column::AskOn::Key`]).
    #[cfg(feature = "engine-host")]
    pub(crate) fn into_word(self) -> usize {
        self.0.index()
    }

    /// The token [`Self::into_word`] made `word` of.
    ///
    /// # Safety
    /// `word` was made of a token by [`Self::into_word`], and is made a token again once.
    #[cfg(feature = "engine-host")]
    pub(crate) unsafe fn of_word(word: usize) -> Self {
        Self(ChunkId::from_index(u32::try_from(word).unwrap_or(NONE)))
    }
}

/// Which number of its records orders what one source holds: a sample's sequence number, or its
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
            // The two keys were read off a record's `u32` (`Held::key_at`).
            Self::Sn => sn_follows(earlier as u32, later as u32),
            #[cfg(feature = "advanced-history")]
            Self::Time => later > earlier,
        }
    }
}

/// The records one source holds back, in key order: its first record and how many it holds,
/// each record naming the next, as zenoh-pico's per-source sorted map heads its samples. The
/// source's row keeps it, so its held samples are found by its own chain and not by a walk of
/// every other source's records.
pub(crate) struct Chain {
    /// The first record, [`NONE`] for none.
    first: u32,
    /// How many records the chain holds.
    len: u32,
}

impl Default for Chain {
    fn default() -> Self {
        Self {
            first: NONE,
            len: 0,
        }
    }
}

impl Chain {
    /// How many samples the source holds back.
    pub(crate) fn held(&self) -> usize {
        self.len as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;
    use wz_session_core::reliability::Reliability;
    use wz_session_core::sample::{QosLevel, SampleKind};
    use wz_session_core::sink::SampleRef;

    /// Zeroed words of `chunks` chunks, on a chunk's alignment, and the share of every one of them.
    struct Span {
        _words: Vec<u64>,
        share: alloc::boxed::Box<ChunkShare>,
    }

    impl Span {
        /// A span of `chunks` chunks, shared whole.
        fn of(chunks: usize) -> Self {
            let mut words = alloc::vec![0u64; (chunks * CHUNK_BYTES).div_ceil(8)];
            let len = words.len() * 8;
            let span =
                NonNull::slice_from_raw_parts(NonNull::from(&mut words[..]).cast::<u8>(), len);
            // SAFETY: the words are zero and reached by nothing but the share for the test.
            let share = unsafe { span_share(span) }.expect("a span of whole chunks");
            Self {
                _words: words,
                share: alloc::boxed::Box::new(share),
            }
        }

        /// The hold-back over the span's share.
        fn held(&mut self) -> Held {
            // SAFETY: the share stays in its box, reached by nothing but the hold-back, while the
            // span stands.
            unsafe { Held::over(NonNull::from(&mut *self.share)) }.expect("a share of chunks")
        }
    }

    impl Held {
        /// How many chunks of the share no record holds.
        fn free(&self) -> usize {
            // SAFETY: no operation of the hold-back runs meanwhile.
            unsafe { self.share.as_ref() }.free()
        }
    }

    /// A sample's parts copied whole: key, payload, attachment, schema.
    type Parts = (Vec<u8>, Vec<u8>, Option<Vec<u8>>, Option<Vec<u8>>);

    /// The sample `runs` reads, its parts copied whole.
    fn parts_of(runs: &HeldRuns<'_>) -> Parts {
        let sample = runs.sample();
        let mut whole = alloc::vec![0u8; sample.whole_len()];
        let view = sample.copy_whole(&mut whole);
        (
            view.keyexpr.as_bytes().to_vec(),
            view.payload.to_vec(),
            view.attachment.map(<[u8]>::to_vec),
            view.encoding
                .and_then(|(_, schema)| schema)
                .map(<[u8]>::to_vec),
        )
    }

    /// A sample on `k/a` numbered `sn` by one publisher, one byte of payload.
    fn numbered(sn: u32) -> wz_session_core::sample::Sample {
        let mut sample = wz_session_core::sample::Sample::new_put("k/a", alloc::vec![sn as u8]);
        sample.source_info = Some(SourceInfo::new(&[0x02], 7, sn));
        sample
    }

    /// Hold `sample` in `chain` by its sequence number.
    fn hold(held: &mut Held, chain: &mut Chain, sample: &wz_session_core::sample::Sample) -> bool {
        held.hold_in(chain, Order::Sn, &WalkedSample::of(&sample.record()))
    }

    /// The sequence numbers `chain` hands on, first to last, each record let go as it goes.
    fn handed(held: &mut Held, chain: &mut Chain) -> Vec<u64> {
        let mut sns = Vec::new();
        while let Some((sn, id)) = held.chain_first(chain, Order::Sn) {
            sns.push(sn);
            held.chain_let_go(chain, id);
        }
        sns
    }

    /// A span off a chunk's alignment, or too short for one chunk, shares nothing, and a share of
    /// no chunk makes no hold-back. Turned red by a share that skips either check, or a hold-back
    /// over a share of nothing.
    #[test]
    fn a_span_off_its_alignment_or_short_of_a_chunk_shares_nothing() {
        let mut words = alloc::vec![0u64; (2 * CHUNK_BYTES).div_ceil(8)];
        let base = NonNull::from(&mut words[..]).cast::<u8>();
        // SAFETY: the words are the test's, zero; one byte in is off the alignment.
        let off = unsafe { span_share(NonNull::slice_from_raw_parts(base.add(1), CHUNK_BYTES)) };
        assert!(off.is_none(), "off the alignment");
        // SAFETY: as above.
        let short = unsafe { span_share(NonNull::slice_from_raw_parts(base, CHUNK_BYTES - 1)) };
        assert!(short.is_none(), "short of one chunk");
        // SAFETY: as above.
        let one = unsafe { span_share(NonNull::slice_from_raw_parts(base, CHUNK_BYTES)) };
        assert_eq!(one.map(|share| share.free()), Some(1), "one chunk");
        let mut none = ChunkShare::none();
        // SAFETY: the share is the test's and holds no chunk.
        assert!(unsafe { Held::over(NonNull::from(&mut none)) }.is_none());
    }

    /// A record held across several chunks reads back field by field: its stamps from its header,
    /// its key, schema, payload and attachment from its stream. Turned red by a header field
    /// written at one offset and read at another, or a part read at another place of the stream.
    #[test]
    fn a_held_record_reads_back_whole_across_its_chunks() {
        let mut span = Span::of(8);
        let mut held = span.held();
        let zid = [0xA5u8; 16];
        let source = SourceInfo::new(&zid, 9, 41);
        let payload = [0x5Au8; 150];
        let key = "demo/held/a/key/long/enough/to/cross/the/first/chunk";
        let view = SampleRef {
            attachment: Some(b"att"),
            timestamp: Some((0x1234_5678_9ABC_DEF0, &zid[..])),
            source_info: Some(&source),
            encoding: Some((5, Some(b"schema"))),
            qos: Some(QosLevel::from_raw(3)),
            ..SampleRef::new(key, &payload, SampleKind::Put, Reliability::BestEffort)
        };
        let mut chain = Chain::default();
        assert!(held.hold_in(&mut chain, Order::Sn, &WalkedSample::of(&view)));
        assert!(
            held.free() < 7,
            "CONTROL: the record took more than one chunk"
        );
        let (_, id) = held.chain_first(&chain, Order::Sn).expect("a held record");
        let runs = held.chained(&chain, id).expect("the record reads back");
        let sample = runs.sample();
        assert!(sample.flat().is_none(), "a part lies across chunks");
        let (k, p, a, s) = parts_of(&runs);
        assert_eq!(k, key.as_bytes());
        assert_eq!(p, payload);
        assert_eq!(a.as_deref(), Some(&b"att"[..]));
        assert_eq!(s.as_deref(), Some(&b"schema"[..]));
        let mut whole = alloc::vec![0u8; sample.whole_len()];
        let record = sample.copy_whole(&mut whole);
        assert_eq!(record.encoding.map(|(id, _)| id), Some(5));
        assert_eq!(record.timestamp, Some((0x1234_5678_9ABC_DEF0, &zid[..])));
        let source = record.source_info.expect("the record keeps its source");
        assert_eq!((source.eid, source.sn), (9, 41));
        assert_eq!(record.qos.map(|qos| qos.raw), Some(3));
        assert!(matches!(record.reliability, Reliability::BestEffort));
        assert!(matches!(record.kind, SampleKind::Put));
    }

    /// A sample too long for the chunks free is refused, takes none and lets no held record go.
    /// Turned red by a hold that takes a part of its chain, or one that frees a record for room.
    #[test]
    fn a_sample_too_long_for_the_free_chunks_is_refused_and_takes_none() {
        let mut span = Span::of(2);
        let mut held = span.held();
        let mut chain = Chain::default();
        assert!(hold(&mut held, &mut chain, &numbered(1)));
        let free = held.free();
        let long =
            wz_session_core::sample::Sample::new_put("k/a", alloc::vec![0u8; 2 * CHUNK_BYTES]);
        assert!(!hold(&mut held, &mut chain, &long));
        assert_eq!(held.free(), free, "no chunk taken");
        assert_eq!(handed(&mut held, &mut chain), [1], "the held record stays");
        assert_eq!(held.free(), 2, "every chunk comes back");
    }

    /// Two sources' held samples, taken as they arrived, are handed per source in sequence order:
    /// each source's chain holds its own records alone. Turned red by a chain linked out of key
    /// order, or one walked past another source's record.
    #[test]
    fn two_sources_interleaved_are_handed_each_in_its_order() {
        let mut span = Span::of(8);
        let mut held = span.held();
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
            assert!(hold(&mut held, chain, &numbered(sn)));
        }
        assert_eq!((a.held(), b.held()), (3, 3));
        assert!(
            held.chain_find(&b, Order::Sn, 9).is_some(),
            "found in its own chain"
        );
        assert!(
            held.chain_find(&a, Order::Sn, 9).is_none(),
            "and not in the other's"
        );
        assert_eq!(handed(&mut held, &mut a), [3, 4, 5]);
        assert_eq!(handed(&mut held, &mut b), [1, 2, 9]);
        assert_eq!(held.free(), 8, "every record was let go");
    }

    /// A source let go of frees its chain's records once, and the other source's chain stands.
    /// Turned red by a record of the chain left held, or one of another chain let go with it.
    #[cfg(feature = "advanced-retention")]
    #[test]
    fn a_source_let_go_of_frees_its_chains_records_once() {
        let mut span = Span::of(8);
        let mut held = span.held();
        let (mut gone, mut stays) = (Chain::default(), Chain::default());
        for sn in [3, 1, 2] {
            assert!(hold(&mut held, &mut gone, &numbered(sn)));
        }
        assert!(hold(&mut held, &mut stays, &numbered(7)));
        held.chain_let_go_all(&mut gone);
        assert_eq!(gone.held(), 0);
        assert!(held.chain_first(&gone, Order::Sn).is_none());
        assert_eq!(held.free(), 7, "only the other source's record stands");
        assert_eq!(handed(&mut held, &mut stays), [7]);
    }

    /// A record taken out of its chain is held by its token and reads back unchanged through it
    /// while other records are taken and given beside it; its chunks come back once it is let go
    /// of. Turned red by a take that reuses a kept record's chunks, or an unlink that leaves the
    /// record in its chain.
    #[test]
    fn a_kept_record_reads_back_unchanged_while_others_are_taken_and_given() {
        let mut span = Span::of(4);
        let mut held = span.held();
        let mut chain = Chain::default();
        assert!(hold(&mut held, &mut chain, &numbered(1)));
        let (_, id) = held
            .chain_first(&chain, Order::Sn)
            .expect("the record is held");
        let kept = held.chain_unlink(&mut chain, id);
        assert_eq!(chain.held(), 0, "the record left its chain");
        let mut written = 0;
        for sn in 2..40 {
            if hold(&mut held, &mut chain, &numbered(sn)) {
                written += 1;
                let (_, id) = held.chain_first(&chain, Order::Sn).expect("just held");
                held.chain_let_go(&mut chain, id);
            }
        }
        assert!(
            written >= 6,
            "CONTROL: records were taken and given beside the kept one"
        );
        assert_eq!(held.free(), 3, "the kept record's chunk is still taken");
        let runs = held.read(&kept).expect("the kept record");
        let (key, payload, _, _) = parts_of(&runs);
        assert_eq!(
            (key.as_slice(), payload.as_slice()),
            (&b"k/a"[..], &[1u8][..])
        );
        held.let_go(kept);
        assert_eq!(held.free(), 4, "let go of, its chunk comes back");
    }

    /// A reply whose parts lie walked is kept whole, every part in order, and reads back as it
    /// came; an error reply holds no sample. Turned red by a record that keeps a walked part's
    /// first slice alone, or counts its length short.
    #[cfg(feature = "engine-host")]
    #[test]
    fn a_walked_reply_is_kept_whole() {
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
        let mut span = Span::of(4);
        let mut held = span.held();
        let sample = WalkedSample::of_reply(&reply).expect("a Put reply");
        let kept = held.keep(&sample).expect("room for the record");
        let (key, payload, attachment, schema) =
            parts_of(&held.read(&kept).expect("the record reads back"));
        assert_eq!(key, b"demo/k");
        assert_eq!(payload, b"PAYLOAD");
        assert_eq!(attachment.as_deref(), Some(&b"ATTACHED"[..]));
        assert_eq!(schema.as_deref(), Some(&b"text"[..]));
        held.let_go(kept);
        assert!(
            WalkedSample::of_reply(&ReplyRef::new(1, "demo/k", ReplyKind::Err, &[])).is_none(),
            "an error reply holds no sample"
        );
    }

    /// A token made a word and back holds the same record, read through it. Turned red by a word
    /// that names another chunk than the token's.
    #[cfg(feature = "engine-host")]
    #[test]
    fn a_token_made_a_word_and_back_holds_its_record() {
        let mut span = Span::of(4);
        let mut held = span.held();
        // The first chunk is taken and given back, so the token below names another than the first.
        let first = held
            .keep(&WalkedSample::of(&numbered(2).record()))
            .expect("room for the record");
        let other = held
            .keep(&WalkedSample::of(&numbered(4).record()))
            .expect("room for the record");
        held.let_go(first);
        let kept = held
            .keep(&WalkedSample::of(&numbered(3).record()))
            .expect("room for the record");
        // SAFETY: the word was made of the token just above, and is made a token again once.
        let back = unsafe { Kept::of_word(kept.into_word()) };
        let (_, payload, _, _) = parts_of(&held.read(&back).expect("the record"));
        assert_eq!(payload, [3]);
        held.let_go(back);
        held.let_go(other);
        assert_eq!(held.free(), 4);
    }
}
