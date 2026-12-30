// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A kept sample as one block of an arena ([`Record`]), and each cache a queue of them of its own:
//! what a session's caches keep in the arena its open lays, what a cache over bytes a program lent
//! keeps in an arena of those bytes, and what a subscriber holds back in its share.
//!
//! zenoh-pico keeps one `_z_sample_t` wherever it keeps a sample (`vendor/zenoh-pico/src/net/sample.c`
//! @ `z_result_t _z_sample_copy(`). A record is that one form here: the sample's head and, past it,
//! the fields and the bytes the sample has, each in one slice, so it is read as the sample it is
//! ([`Record::view`]) and a field the sample lacks takes no room.
//!
//! A cache's queue lies in a block of its own, taken when the cache is declared: the first and the
//! last of its samples, how many it keeps and how many puts it admitted that are not kept yet. The
//! key of a cache's sample is not kept: every one is on its publisher's key, which the answer is
//! handed.
//!
//! Every cache keeps its own samples, as each cache of zenoh and of zenoh-pico owns its queue
//! (`zenoh-ext/src/advanced_cache.rs` @ `if queue.len() >= self.max_samples.get() {`,
//! `vendor/zenoh-pico/src/collections/advanced_cache.c` @
//! `_z_sample_ring_push_force_drop(&cache->_cache, s);`). Theirs grow on the heap, so none is in
//! another's way; those of one arena share its bytes evenly ([`Shares`]): a cache keeps more than
//! its share while the bytes are free, and gives what it borrowed back, its oldest first, to one
//! that keeps less. A put takes its block when it is admitted, before it is sent, so no other
//! cache's put takes that room before the sample is kept.
//!
//! The samples of several caches lie between each other, so the bytes free may be enough and in no
//! one block. Those that lie between are moved together ([`draw_in`]), no more of them for one put than
//! its own length asks ([`Effort`]), so its thread waits for as much however many are kept.
//!
//! The arena borrows the bytes of its session's subscribers' places while no subscriber holds them.
//! What lies in one is moved out before a subscriber is declared there, the blocks of puts under way
//! among it, so no declaration waits for a put.

use core::mem::{align_of, offset_of, size_of};
use core::num::NonZeroU32;
use core::ptr::{addr_of, addr_of_mut, NonNull};
use core::sync::atomic::{AtomicUsize, Ordering};

#[cfg(any(test, feature = "cache-heap"))]
use wz_heap::tlsf::word_of;
use wz_heap::tlsf::{bytes_in, GRANULE, LEAST_BLOCK, SIZE_WORD_AT};
use wz_session_core::bounded::ZeroEmpty;
pub(crate) use wz_session_core::cache_arena::CacheTable;
use wz_session_core::cache_arena::{CacheLate, ALIGN, HOLD_BACK_BYTES};
#[cfg(feature = "transport-shm")]
use wz_session_core::extshm::ShmSendHandle;
use wz_session_core::publish_options::PublishError;
use wz_session_core::reliability::Reliability;
use wz_session_core::sample::{QosLevel, SampleKind, SourceRef, TimestampHint};
use wz_session_core::session_zid::SessionZid;
use wz_session_core::sink::SampleRef;

use super::{Overflow, SampleBody};

/// A kept sample at the start of its block, beside the arena's own word. What the sample has lies
/// past it, in this order, each only where the sample has it: the handle of its buffer of shared
/// memory, its source, its time and the time's id (not where the id is the source's own), the
/// words (its encoding's id, the lengths of its encoding's schema, its attachment and its key), the
/// bytes of its key, schema, payload and attachment, and the node of its link (not where it is the
/// source).
#[repr(C)]
pub(crate) struct Record {
    /// The record after it in its chain, as an id's word; zero past the last.
    next: u32,
    #[cfg(target_pointer_width = "64")]
    shape: u32,
    /// The arena's, or of whoever laid the record in a place of its own: how long the block is, read
    /// beside the arena's marks ([`bytes_in`]).
    size: AtomicUsize,
    /// What the sample has: the flags below, its QoS byte and the bytes of its time's id.
    #[cfg(not(target_pointer_width = "64"))]
    shape: u32,
    /// How many bytes of the block the record leaves, which says how long its payload is, and which
    /// record is before it in its queue's chain ([`back_of`]).
    rest: u32,
}

const _: () = assert!(offset_of!(Record, size) == SIZE_WORD_AT && align_of::<Record>() <= GRANULE);

const DEL: u32 = 1;
const BEST_EFFORT: u32 = 1 << 1;
const QOS: u32 = 1 << 2;
const SOURCE: u32 = 1 << 3;
const STAMPED: u32 = 1 << 4;
/// The time's id is the source's, and lies there alone.
const OWN_STAMP: u32 = 1 << 5;
const ENCODING: u32 = 1 << 6;
const SCHEMA: u32 = 1 << 7;
const ATTACHMENT: u32 = 1 << 8;
const KEY: u32 = 1 << 9;
/// The payload is a buffer of shared memory, whose handle the record holds.
const SHARED: u32 = 1 << 10;
/// One of the samples a put may have let go of ([`RecordQueue::could_have`]).
const COUNTED: u32 = 1 << 11;
/// The same bit of a sample a subscriber holds back, none of which is a cache's: an answer brought it
/// ([`mark_answered`]).
#[cfg(feature = "advanced-history")]
const ANSWERED: u32 = COUNTED;
/// And of one an answer brought, that every answer that did lost something right before it
/// ([`mark_answered`]).
#[cfg(feature = "advanced-history")]
const LOOSE: u32 = 1 << 31;
/// A record was written in the block; one with neither this nor [`QUEUE`] is another holder's.
const KEPT: u32 = 1 << 12;
/// The block holds a [`Queue`].
const QUEUE: u32 = 1 << 13;
/// The node of the sample's link lies past everything else the sample has.
const LINK_PEER: u32 = 1 << 14;
/// The node of the sample's link is its source, and lies there alone.
const SOURCE_LINK_PEER: u32 = 1 << 15;
/// The shape of a block that is neither a queue's nor a record's, zero for an admitted put's or an
/// answer owed: one held for nobody while a place is cleared ([`clear`]), and one of an admitted put
/// whose first block lay in such a place, which holds where that was, its bytes and the next such put's
/// block ([`MovedPut`]) past its head: as long a block, or a least one where the arena had none so long
/// and the put has no room any more.
const ASIDE: u32 = 1;
const PUT_MOVED: u32 = 1 << 1;
const PUT_UNKEPT: u32 = 1 << 2;
const QOS_AT: u32 = 16;
const STAMP_LEN_AT: u32 = 24;
const STAMP_LEN: u32 = 0x1f;
const _: () = assert!(ZID_BYTES <= STAMP_LEN as usize);

/// The low bits of a record's `rest` that count the bytes its block has past it, the others the record
/// before it by its id. A block of the record's own length leaves fewer than [`FAR`]; one that leaves as
/// many or more, admitted for more than its put brought, counts them in its last word.
const LEFT_BITS: u32 = 5;
const FAR: u32 = (1 << LEFT_BITS) - 1;
const _: () = assert!(
    FAR as usize >= size_of::<u32>()
        && CacheTable::BORROWS_UP_TO <= (1 << (u32::BITS - LEFT_BITS)) * GRANULE
);

/// Where what the sample has starts.
const TAIL: usize = offset_of!(Record, rest) + size_of::<u32>();

/// Where the handle of a buffer of shared memory lies, and where the rest starts past it.
#[cfg(feature = "transport-shm")]
const SHARED_AT: usize = TAIL.next_multiple_of(align_of::<ShmSendHandle>());
#[cfg(feature = "transport-shm")]
const SHARED_TAIL: usize = SHARED_AT + size_of::<ShmSendHandle>();
#[cfg(not(feature = "transport-shm"))]
const SHARED_TAIL: usize = TAIL;

/// The bytes of an identity.
const ZID_BYTES: usize = 16;

/// The bytes a record lays of a source, at most ([`Room::lay_source`]).
const SOURCE_BYTES: usize = 1 + ZID_BYTES + 2 * size_of::<u32>();

/// The bytes `number` is laid in: its lowest up to the last that is not zero, and one of a zero.
#[inline(always)]
const fn number_bytes(number: u32) -> usize {
    match number.leading_zeros() / u8::BITS {
        4 => 1,
        zeros => size_of::<u32>() - zeros as usize,
    }
}

/// The source [`Room::lay_source`] laid at `from`, and where what follows it lies.
///
/// # Safety
/// A source was laid there, kept unwritten for `'t`.
#[inline(always)]
unsafe fn source_at<'t>(from: *const u8) -> (SourceRef<'t>, *const u8) {
    // SAFETY: the caller's: the lengths come first, and as many bytes as they count follow.
    unsafe {
        let lens = usize::from(from.read());
        let zid = core::slice::from_raw_parts(from.add(1), (lens >> 4) + 1);
        let mut from = from.add(1 + zid.len());
        let [eid, sn] = [(lens >> 2) & 3, lens & 3].map(|last| {
            let laid = from;
            from = laid.add(last + 1);
            (0..=last).rev().fold(0, |number, at| {
                (number << u8::BITS) | u32::from(laid.add(at).read())
            })
        });
        (SourceRef::of_parts(zid, eid, sn), from)
    }
}

/// The bytes of the stamps a publisher puts on a sample once it is admitted, at most: who sent it
/// and when, the time's id the sender's own.
const OWN_STAMPS: usize = SOURCE_BYTES + size_of::<u64>();

/// The bytes of a record before its sample's bytes, every field there.
const FULL_HEAD: usize = SHARED_TAIL + OWN_STAMPS + ZID_BYTES + 4 * size_of::<u32>();

/// The bytes a record lays of the node of a sample's link, at most: what a live sample held back
/// has past [`FULL_HEAD`], and a cache's, which came over no link, never.
#[cfg(feature = "engine-host")]
pub(crate) const LINK_PEER_BYTES: usize = if SampleRef::STATES_LINK_PEER {
    ZID_BYTES
} else {
    0
};

/// The attachment of `sample`, wherever it lies.
fn attachment_of<'a>(sample: &SampleRef<'a>) -> Option<&'a [u8]> {
    sample
        .attachment
        .or_else(|| sample.attachment_shared.map(|bytes| &**bytes))
}

/// The schema of the encoding of `sample`.
fn schema_of<'a>(sample: &SampleRef<'a>) -> Option<&'a [u8]> {
    sample.encoding.and_then(|(_, schema)| schema)
}

/// The id a record of `sample` keeps beside its time: none where it has no time or the id is its
/// source's, which lies there already.
fn stamp_id<'a>(sample: &SampleRef<'a>) -> Option<&'a [u8]> {
    let (_, zid) = sample.timestamp?;
    if sample.source_info.is_some_and(|by| by.zid() == zid) {
        return None;
    }
    Some(zid.get(..ZID_BYTES).unwrap_or(zid))
}

/// The node of the link of `sample`, with where its record keeps it: the flag that says it is the
/// source, which lies there already, or the one of a node laid apart.
#[inline(always)]
fn link_peer_of(sample: &SampleRef<'_>) -> Option<(u32, SessionZid)> {
    let peer = sample.stated_link_peer()?;
    let is_source = sample
        .source_info
        .is_some_and(|by| by.zid() == peer.as_slice());
    Some((
        if is_source {
            SOURCE_LINK_PEER
        } else {
            LINK_PEER
        },
        peer,
    ))
}

/// The bytes of a record not written yet: where the next field goes, and how many are left.
struct Room {
    at: *mut u8,
    left: usize,
}

impl Room {
    /// The place of the next `len` bytes; `None` where fewer are left.
    fn next(&mut self, len: usize) -> Option<*mut u8> {
        self.left = self.left.checked_sub(len)?;
        let here = self.at;
        // SAFETY: as many bytes were left.
        self.at = unsafe { here.add(len) };
        Some(here)
    }

    /// Lay `value` next.
    fn lay<T>(&mut self, value: T) -> Option<()> {
        // SAFETY: a place as long as the value.
        unsafe {
            self.next(size_of::<T>())?
                .cast::<T>()
                .write_unaligned(value)
        };
        Some(())
    }

    /// Lay the bytes of `part` next.
    fn lay_bytes(&mut self, part: &[u8]) -> Option<()> {
        let to = self.next(part.len())?;
        if !part.is_empty() {
            // SAFETY: a place as long as the part, in a record no part of its sample lies in.
            unsafe { core::ptr::copy_nonoverlapping(part.as_ptr(), to, part.len()) };
        }
        Some(())
    }

    /// Lay `source` next, as [`source_at`] reads it: a byte of lengths, each less one (the zid's
    /// in four bits, then the entity's and the number's in two), the zid, and the two numbers in
    /// the bytes they need, the lowest first.
    #[inline(always)]
    fn lay_source(&mut self, source: SourceRef<'_>) -> Option<()> {
        let zid = source.zid();
        let numbers = [source.eid(), source.sn()].map(|number| (number, number_bytes(number)));
        let [(_, eid), (_, sn)] = numbers;
        self.lay((((zid.len() - 1) << 4) | ((eid - 1) << 2) | (sn - 1)) as u8)?;
        self.lay_bytes(zid)?;
        for (number, bytes) in numbers {
            self.lay_bytes(number.to_le_bytes().get(..bytes)?)?;
        }
        Some(())
    }
}

/// Where the fields of a record of `shape` start.
const fn tail(shape: u32) -> usize {
    if shape & SHARED != 0 {
        SHARED_TAIL
    } else {
        TAIL
    }
}

impl Record {
    /// The bytes of the record of `sample`, `shared` its [`SHARED`] flag or none; `None` past what
    /// a part's word counts.
    // The sum of what [`Self::write`] lays, which never writes past it: a count in line at the few
    // callers, where a second walk of the sample would cost a put as much as its write.
    #[inline(always)]
    pub(crate) fn bytes(sample: &SampleRef<'_>, shared: u32) -> Option<usize> {
        let (schema, attachment) = (schema_of(sample), attachment_of(sample));
        let words = [
            sample.encoding.is_some(),
            schema.is_some(),
            attachment.is_some(),
            !sample.keyexpr.is_empty(),
        ];
        let words: usize = words.into_iter().map(usize::from).sum();
        let mut bytes = tail(shared) + words * size_of::<u32>();
        if let Some(source) = sample.source_info {
            bytes +=
                1 + source.zid().len() + number_bytes(source.eid()) + number_bytes(source.sn());
        }
        if sample.timestamp.is_some() {
            bytes += size_of::<u64>() + stamp_id(sample).map_or(0, <[u8]>::len);
        }
        if let Some((LINK_PEER, _)) = link_peer_of(sample) {
            bytes += ZID_BYTES;
        }
        [
            sample.keyexpr.len(),
            schema.map_or(0, <[u8]>::len),
            sample.payload.len(),
            attachment.map_or(0, <[u8]>::len),
        ]
        .into_iter()
        .try_fold(bytes, usize::checked_add)
        .filter(|&bytes| u32::try_from(bytes).is_ok())
    }

    /// Write the record of `sample` at `at`, on no chain, `shared` as [`Self::bytes`] was asked;
    /// `false`, the record's shape left as it was, where it is longer than `room`.
    ///
    /// # Safety
    /// `at` is `room` bytes at least, laid on a record's alignment, and nothing else reads or writes them
    /// but the arena its own word, which says how many they are.
    // Out of line: every holder's record is written through this one body.
    #[inline(never)]
    #[must_use = "a record longer than its room is not written"]
    pub(crate) unsafe fn write(
        at: NonNull<Self>,
        room: usize,
        sample: &SampleRef<'_>,
        shared: u32,
    ) -> bool {
        let record = at.as_ptr();
        let Some(left) = room.checked_sub(tail(shared)) else {
            return false;
        };
        let room = Room {
            // SAFETY: as many bytes are in the record's place.
            at: unsafe { record.cast::<u8>().add(tail(shared)) },
            left,
        };
        let unused = room.left;
        let Some((shape, left)) = Self::lay(room, sample) else {
            return false;
        };
        let used = tail(shared) + (unused - left);
        // SAFETY: the caller's: the head lies in the record's place, and each field of it is
        // written by itself, so the arena's word is neither read nor written.
        unsafe {
            addr_of_mut!((*record).next).write(0);
            addr_of_mut!((*record).shape).write(shape | shared | KEPT);
            let block = Self::block(at);
            addr_of_mut!((*record).rest).write(0);
            Self::leave(at, block, (block - used) as u32);
        }
        true
    }

    /// Say that the record to be written at `at`, in no arena's block, has `bytes` bytes, whole granules.
    ///
    /// # Safety
    /// It does, on a record's alignment and the caller's alone.
    #[cfg(any(test, feature = "cache-heap"))]
    pub(crate) unsafe fn lay_apart(at: NonNull<Self>, bytes: usize) {
        // SAFETY: the caller's.
        unsafe { addr_of_mut!((*at.as_ptr()).size).write(AtomicUsize::new(word_of(bytes))) };
    }

    /// The bytes of the block the record at `at` lies in.
    ///
    /// # Safety
    /// The word of its size was laid there.
    #[inline(always)]
    unsafe fn block(at: NonNull<Self>) -> usize {
        // SAFETY: the caller's; every access of the word is an atomic one.
        bytes_in(unsafe { (*addr_of!((*at.as_ptr()).size)).load(Ordering::Relaxed) })
    }

    /// How many of the `block` bytes of the block of the record at `at` it leaves.
    ///
    /// # Safety
    /// [`Self::leave`] said it.
    #[inline(always)]
    unsafe fn left(at: NonNull<Self>, block: usize) -> u32 {
        // SAFETY: the caller's.
        unsafe {
            match addr_of!((*at.as_ptr()).rest).read() & FAR {
                FAR => Self::far_in(at, block).read(),
                left => left,
            }
        }
    }

    /// Say it leaves `left` of them.
    ///
    /// # Safety
    /// It does, and its `rest` is written.
    #[inline(always)]
    unsafe fn leave(at: NonNull<Self>, block: usize, left: u32) {
        // SAFETY: the caller's.
        unsafe {
            let rest = addr_of_mut!((*at.as_ptr()).rest);
            rest.write(rest.read() & !FAR | left.min(FAR));
            if left >= FAR {
                Self::far_in(at, block).write(left);
            }
        }
    }

    /// Where the record at `at` counts the bytes it leaves of `block` past [`FAR`].
    ///
    /// # Safety
    /// It leaves as many, so no byte of it lies there.
    unsafe fn far_in(at: NonNull<Self>, block: usize) -> *mut u32 {
        // SAFETY: the caller's: the last word of the block.
        unsafe {
            at.as_ptr()
                .cast::<u8>()
                .add(block - size_of::<u32>())
                .cast()
        }
    }

    /// Lay what `sample` has in `room`, in the order [`Self::view`] reads it, and answer the shape
    /// it is read by and the bytes left; `None` where the room ends first.
    #[inline(always)]
    fn lay(mut room: Room, sample: &SampleRef<'_>) -> Option<(u32, usize)> {
        let mut shape = match sample.kind {
            SampleKind::Del => DEL,
            SampleKind::Put => 0,
        };
        if matches!(sample.reliability, Reliability::BestEffort) {
            shape |= BEST_EFFORT;
        }
        if let Some(qos) = sample.qos {
            shape |= QOS | u32::from(qos.raw) << QOS_AT;
        }
        if let Some(source) = sample.source_info {
            shape |= SOURCE;
            room.lay_source(source)?;
        }
        if let Some((time, _)) = sample.timestamp {
            shape |= STAMPED;
            room.lay(time)?;
            match stamp_id(sample) {
                Some(zid) => {
                    shape |= (zid.len() as u32) << STAMP_LEN_AT;
                    room.lay_bytes(zid)?;
                }
                None => shape |= OWN_STAMP,
            }
        }
        let (schema, attachment) = (schema_of(sample), attachment_of(sample));
        let key = sample.keyexpr.as_bytes();
        if let Some((packed_id, _)) = sample.encoding {
            shape |= ENCODING;
            room.lay(packed_id)?;
        }
        if let Some(schema) = schema {
            shape |= SCHEMA;
            room.lay(schema.len() as u32)?;
        }
        if let Some(attachment) = attachment {
            shape |= ATTACHMENT;
            room.lay(attachment.len() as u32)?;
        }
        if !key.is_empty() {
            shape |= KEY;
            room.lay(key.len() as u32)?;
        }
        room.lay_bytes(key)?;
        room.lay_bytes(schema.unwrap_or_default())?;
        room.lay_bytes(sample.payload)?;
        room.lay_bytes(attachment.unwrap_or_default())?;
        if let Some((flag, peer)) = link_peer_of(sample) {
            shape |= flag;
            if flag == LINK_PEER {
                room.lay(peer.into_padded())?;
            }
        }
        Some((shape, room.left))
    }

    /// The sample the record at `at` keeps, read where it lies: of an empty key where it kept none.
    ///
    /// # Safety
    /// `at` was written by [`Self::write`] and is kept, unwritten but for its link and the arena's
    /// word, for `'t`.
    #[inline(never)]
    pub(crate) unsafe fn view<'t>(at: NonNull<Self>) -> SampleRef<'t> {
        let record = at.as_ptr().cast_const();
        // SAFETY: the caller's: the fields lie where [`Self::write`] laid them, by the shape it
        // wrote, the key's bytes the text they were.
        unsafe {
            let shape = addr_of!((*record).shape).read();
            let has = |flag: u32| shape & flag != 0;
            let mut from = record.cast::<u8>().add(tail(shape));
            let source_info: Option<SourceRef<'t>> = has(SOURCE).then(|| {
                let (source, past) = source_at(from);
                from = past;
                source
            });
            let mut field = |len: usize| {
                let here = from;
                from = from.add(len);
                here
            };
            let timestamp = has(STAMPED).then(|| {
                let time = field(size_of::<u64>()).cast::<u64>().read_unaligned();
                let zid: &'t [u8] = match source_info.filter(|_| has(OWN_STAMP)) {
                    Some(source) => source.zid(),
                    None => {
                        let len = (shape >> STAMP_LEN_AT & STAMP_LEN) as usize;
                        core::slice::from_raw_parts(field(len), len)
                    }
                };
                (time, zid)
            });
            let [encoding, schema, attachment, key] =
                [ENCODING, SCHEMA, ATTACHMENT, KEY].map(|flag| {
                    if has(flag) {
                        field(size_of::<u32>()).cast::<u32>().read_unaligned()
                    } else {
                        0
                    }
                });
            let block = Self::block(at);
            let left = Self::left(at, block);
            let peer = if has(LINK_PEER) { ZID_BYTES } else { 0 };
            // What the block has that is none of the others is the payload's.
            let others = field(0).offset_from(record.cast::<u8>()) as usize + peer;
            let payload = block - others - (left + key + schema + attachment) as usize;
            let payload = payload as u32;
            let [key, schema, payload, attachment] = [key, schema, payload, attachment]
                .map(|len| core::slice::from_raw_parts(field(len as usize), len as usize));
            // A build whose samples carry no link's node writes neither flag.
            let link_peer = if !SampleRef::STATES_LINK_PEER {
                None
            } else if has(LINK_PEER) {
                let laid = field(ZID_BYTES).cast::<[u8; ZID_BYTES]>().read();
                SessionZid::new(&laid).ok()
            } else {
                source_info
                    .filter(|_| has(SOURCE_LINK_PEER))
                    .and_then(|by| SessionZid::new(by.zid()).ok())
            };
            #[cfg(feature = "transport-shm")]
            let payload = Self::shared(at).map_or(payload, ShmSendHandle::bytes);
            let sample = SampleRef {
                qos: has(QOS).then(|| QosLevel::from_raw((shape >> QOS_AT) as u8)),
                attachment: has(ATTACHMENT).then_some(attachment),
                timestamp,
                source_info,
                encoding: has(ENCODING).then(|| (encoding, has(SCHEMA).then_some(schema))),
                ..SampleRef::new(
                    core::str::from_utf8_unchecked(key),
                    payload,
                    if has(DEL) {
                        SampleKind::Del
                    } else {
                        SampleKind::Put
                    },
                    if has(BEST_EFFORT) {
                        Reliability::BestEffort
                    } else {
                        Reliability::Reliable
                    },
                )
            };
            sample.stating_link_peer(link_peer)
        }
    }

    /// The number its source gave the sample the record at `at` keeps, and its time: zero for one it
    /// has not.
    ///
    /// # Safety
    /// As [`Self::view`]'s.
    // Out of line: every order a chain of records is kept in is read through this one body.
    #[cfg(feature = "advanced-recovery")]
    #[inline(never)]
    pub(crate) unsafe fn keys(at: NonNull<Self>) -> (u32, u64) {
        let record = at.as_ptr().cast_const();
        // SAFETY: the caller's: the source starts the fields, and the time follows it.
        unsafe {
            let shape = addr_of!((*record).shape).read();
            let mut from = record.cast::<u8>().add(tail(shape));
            let mut sn = 0;
            if shape & SOURCE != 0 {
                let (source, past) = source_at(from);
                (sn, from) = (source.sn(), past);
            }
            let time = if shape & STAMPED != 0 {
                from.cast::<u64>().read_unaligned()
            } else {
                0
            };
            (sn, time)
        }
    }

    /// Put `handle` in the record at `at`, written with [`SHARED`].
    ///
    /// # Safety
    /// As [`Self::view`]'s, the record written for a handle and holding none yet.
    #[cfg(feature = "transport-shm")]
    unsafe fn hold(at: NonNull<Self>, handle: ShmSendHandle) {
        // SAFETY: the caller's: the handle's place is inside the record, on its alignment.
        unsafe { at.cast::<u8>().add(SHARED_AT).cast().write(handle) };
    }

    /// The buffer of shared memory the record at `at` holds as its payload, if it is one.
    ///
    /// # Safety
    /// As [`Self::view`]'s.
    #[cfg(feature = "transport-shm")]
    pub(crate) unsafe fn shared<'t>(at: NonNull<Self>) -> Option<&'t ShmSendHandle> {
        // SAFETY: the caller's: a record that says it holds a handle holds one there.
        unsafe {
            (addr_of!((*at.as_ptr()).shape).read() & SHARED != 0)
                .then(|| at.cast::<u8>().add(SHARED_AT).cast().as_ref())
        }
    }

    /// Let go of what the record at `at` holds, before its place is given back.
    ///
    /// # Safety
    /// As [`Self::view`]'s, the record read no more and `at` a place that may be written.
    pub(crate) unsafe fn let_go(at: NonNull<Self>) {
        #[cfg(feature = "transport-shm")]
        // SAFETY: the caller's: the one drop of the handle the record holds.
        unsafe {
            if addr_of!((*at.as_ptr()).shape).read() & SHARED != 0 {
                core::ptr::drop_in_place(
                    at.cast::<u8>()
                        .add(SHARED_AT)
                        .cast::<ShmSendHandle>()
                        .as_ptr(),
                );
            }
        }
        #[cfg(not(feature = "transport-shm"))]
        let _ = at;
    }
}

/// The record `id` names past `area`, its arena's blocks.
pub(crate) fn at(area: NonNull<u8>, id: NonZeroU32) -> NonNull<Record> {
    #[cfg(test)]
    tests::TOUCHED.with(|touched| touched.set(touched.get() + 1));
    // SAFETY: an id is made by [`take`] alone, of a block of the arena at `area`.
    unsafe { area.add((id.get() as usize - 1) * GRANULE) }.cast()
}

/// The record before `id` in its queue's chain, as [`set_back`] wrote it: none for one that was not
/// told, and for a queue's oldest the last one let go of, till it is told. Of a sample a source holds
/// back, the first of those before it below it in the source's tree.
pub(crate) fn back_of(area: NonNull<u8>, id: NonZeroU32) -> Option<NonZeroU32> {
    // SAFETY: a kept record, whose chain's holder alone writes the word.
    NonZeroU32::new(unsafe { addr_of!((*at(area, id).as_ptr()).rest).read() } >> LEFT_BITS)
}

/// Tell the kept record `id` which is before it in its queue's chain.
pub(crate) fn set_back(area: NonNull<u8>, id: NonZeroU32, before: Option<NonZeroU32>) {
    let before = before.map_or(0, NonZeroU32::get) << LEFT_BITS;
    // SAFETY: as [`back_of`]'s.
    unsafe {
        let rest = addr_of_mut!((*at(area, id).as_ptr()).rest);
        rest.write(rest.read() & FAR | before);
    }
}

/// The id of the block at `block` of the arena whose blocks start at `area`.
fn id_of(area: NonNull<u8>, block: NonNull<u8>) -> NonZeroU32 {
    let index = (block.as_ptr() as usize - area.as_ptr() as usize) / GRANULE;
    NonZeroU32::MIN.saturating_add(index as u32)
}

/// Where the shape of the held block at `block` lies, which [`take`] writes first and after it the
/// block's holder alone, under its arena's lock.
fn shape_at(block: NonNull<u8>) -> *mut u32 {
    #[cfg(test)]
    tests::TOUCHED.with(|touched| touched.set(touched.get() + 1));
    // SAFETY: a block's head, inside it.
    unsafe { addr_of_mut!((*block.cast::<Record>().as_ptr()).shape) }
}

/// What the answers that brought a sample held said of what came right before it.
#[cfg(feature = "advanced-history")]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Answered {
    /// None brought it.
    Not,
    /// Each lost something there.
    Loose,
    /// One lost nothing there: what its cache has before it came too, or nothing is.
    Linked,
}

/// Mark the sample held at `record` as one the answers brought as `answered` says.
#[cfg(feature = "advanced-history")]
pub(crate) fn mark_answered(record: NonNull<Record>, answered: Answered) {
    let mark = match answered {
        Answered::Not => 0,
        Answered::Loose => ANSWERED | LOOSE,
        Answered::Linked => ANSWERED,
    };
    let shape = shape_at(record.cast());
    // SAFETY: a held block's word, its holder's alone.
    unsafe { shape.write(shape.read() & !(ANSWERED | LOOSE) | mark) };
}

/// How answers brought the sample held at `record` ([`mark_answered`]).
#[cfg(feature = "advanced-history")]
pub(crate) fn answered(record: NonNull<Record>) -> Answered {
    // SAFETY: as [`mark_answered`]'s, read alone.
    match unsafe { shape_at(record.cast()).read() } & (ANSWERED | LOOSE) {
        0 => Answered::Not,
        ANSWERED => Answered::Linked,
        _ => Answered::Loose,
    }
}

/// A block of `table` of at least `bytes` bytes, by its id, and the bytes it has: its record, or
/// what it holds past its head, is written by its taker, and until then it is no queue's sample.
pub(crate) fn take(table: &mut CacheTable, bytes: usize) -> Option<(NonZeroU32, usize)> {
    let (block, bytes) = table.take(bytes)?;
    // SAFETY: a block just taken, as long as a least block.
    unsafe { shape_at(block).write(0) };
    Some((id_of(table.area(), block), bytes))
}

/// What the search of room for one sample may still do under the arena's lock, by the bytes it needs: a
/// put, or a subscriber's declaration, waits for no more, however many samples the arena keeps.
struct Effort {
    /// The samples it may move, and the bytes of their blocks.
    moves: usize,
    bytes: usize,
    /// The blocks it may read on its way to a free one.
    reads: usize,
    /// The samples it may let go of.
    goes: usize,
}

impl Effort {
    /// The most samples moved for one, and the least it may move: as many as short samples lie between
    /// two holes.
    const MOST: usize = 1024;
    const LEAST: usize = 128;

    const fn of(need: usize) -> Self {
        let blocks = need / LEAST_BLOCK;
        let moves = if blocks > Self::MOST {
            Self::MOST
        } else if blocks < Self::LEAST {
            Self::LEAST
        } else {
            blocks
        };
        Self {
            moves,
            // Four copies of its own, or of a short one's neighbours.
            bytes: if need > Self::LEAST * LEAST_BLOCK {
                need.saturating_mul(4)
            } else {
                4 * Self::LEAST * LEAST_BLOCK
            },
            reads: Self::LEAST,
            goes: blocks + Self::LEAST,
        }
    }
}

/// Move the samples that lie past the free block at `hole` down over it, one after another, so what is
/// free further on joins it, until it has `need` bytes or lies before the block at `until`, one that
/// stays (a queue, a block an admitted put took) or one `effort` has no more for; `hole` is where it
/// lies then. Whether any moved.
// Out of line: an admission seldom moves a sample, and its own body is read at every put.
#[inline(never)]
fn draw_in(
    table: &mut CacheTable,
    hole: &mut NonNull<u8>,
    need: usize,
    until: Option<NonNull<u8>>,
    effort: &mut Effort,
) -> bool {
    let area = table.area();
    let mut moved = false;
    loop {
        // SAFETY: here and below, the blocks lie one after another, a held one past a free one; a held
        // block's shape is read under the arena's one holder, as here, and one that says it is kept is a
        // record on a queue's chain: no reference to it stands past a step of the arena's, no pointer to
        // itself lies in it, and the ids that name it are written here.
        let (block, len) = unsafe {
            let Some((free, true)) = table.block_at(*hole) else {
                return moved;
            };
            let block = hole.add(free);
            if free >= need || Some(block) == until {
                return moved;
            }
            let Some((len, _)) = table.block_at(block) else {
                return moved;
            };
            if shape_at(block).read() & KEPT == 0 || effort.moves == 0 || len > effort.bytes {
                return moved;
            }
            (block, len)
        };
        if !moved {
            RecordQueue::tell_all(table);
        }
        effort.moves -= 1;
        effort.bytes -= len;
        let (id, to) = (id_of(area, block), id_of(area, *hole));
        let next = Chain::next(area, id);
        // SAFETY: as above; the word that leads to the record lies in another block, which stays.
        unsafe {
            let Some(link) = link_to(table, id) else {
                return moved;
            };
            table.slide(*hole);
            link.write(to.get());
            *hole = hole.add(len);
        }
        match next {
            Some(next) => set_back(area, next, Some(to)),
            None => RecordQueue::ends_at(table, id, to),
        }
        moved = true;
    }
}

/// The word that leads to the kept record `id`: the queue's whose oldest it is, or of the record before
/// it. Every queue's oldest was told it is one ([`RecordQueue::tell_all`]).
fn link_to(table: &CacheTable, id: NonZeroU32) -> Option<*mut u32> {
    let area = table.area();
    // SAFETY: a kept record's word, or a queue's; an id or none is one word, zero for none.
    unsafe {
        Some(match back_of(area, id) {
            Some(before) => addr_of_mut!((*at(area, before).as_ptr()).next),
            None => {
                let queue = RecordQueue::with_end(table, id, false)?;
                addr_of_mut!((*queue.at(table)).chain.first).cast()
            }
        })
    }
}

/// Join the bytes free that lie apart for a block of `need`, no sample let go of: those past one of the
/// longest free blocks where that is half of it, else those that lie first, and those past the longest
/// where none lies there. What this has no more `effort` for goes on from there for the next. Whether a
/// sample moved.
#[inline(never)]
fn join_free(table: &mut CacheTable, need: usize, effort: &mut Effort) -> bool {
    let long = table.long_free();
    // SAFETY: a free block starts there.
    let half = long.filter(|&hole| unsafe { table.bytes_of(hole) } >= need / 2);
    if half.is_some_and(|mut hole| draw_in(table, &mut hole, need, None, effort)) {
        return true;
    }
    let mut moved = false;
    let mut block = table.first_block();
    while effort.reads != 0 {
        // SAFETY: the blocks lie one after another.
        let Some((_, free)) = (unsafe { table.block_at(block) }) else {
            break;
        };
        if free {
            moved |= draw_in(table, &mut block, need, None, effort);
        }
        // SAFETY: as above; a free block that was the last may have joined the untouched tail.
        let Some((len, free)) = (unsafe { table.block_at(block) }) else {
            break;
        };
        if free && len >= need {
            return true;
        }
        effort.reads -= 1;
        // SAFETY: as above.
        block = unsafe { block.add(len) };
    }
    // Where nothing moved, what was free there is still.
    moved || long.is_some_and(|mut hole| draw_in(table, &mut hole, need, None, effort))
}

/// Give back the block `id` names, what it held let go of.
///
/// # Safety
/// [`take`] answered `id`, whose block nothing reaches after, and this is its one give.
pub(crate) unsafe fn give(table: &mut CacheTable, id: NonZeroU32) {
    let at = at(table.area(), id);
    // SAFETY: the caller's.
    unsafe {
        Record::let_go(at);
        table.give(at.cast());
    }
}

/// Clear the blocks that lie in the place at `at`, which `table` borrowed, for the place to be given up:
/// what they hold lies elsewhere in the arena after, and every one of them is held for nobody, from the
/// first answered to past the last. Where the rest of the arena has no room for it the cache furthest
/// past its share, as the shares are without the place, lets its oldest go, and where every sample gone
/// leaves too little for what the puts under way were admitted to those that find none keep nothing.
/// `None`, the place the arena's still, where not even that is to be said of one.
#[inline(never)]
pub(crate) fn clear(table: &mut CacheTable, at: NonNull<u8>) -> Option<(NonNull<u8>, NonNull<u8>)> {
    // No cache may let one go: what finds no room keeps nothing, once.
    let mut last = false;
    let mut effort = Effort::of(HOLD_BACK_BYTES);
    let (from, to) = loop {
        // A sample let go of may have reached into the place, and the bytes free before it with it.
        // SAFETY: the place's blocks, each held for nobody from here.
        let (from, to) =
            table.set_aside(at, &mut |block| unsafe { shape_at(block).write(ASIDE) })?;
        let mut stay = 0;
        each_in((from, to), table, &mut |block, len| {
            // SAFETY: a held block's, the arena's one holder's here.
            if unsafe { shape_at(block).read() } != ASIDE {
                stay += len;
            }
        });
        let mut short = stay.saturating_sub(table.free_bytes());
        let mut apart = false;
        if last || short == 0 {
            let moved = move_out(table, (from, to), (!last).then_some(&mut stay));
            match moved.and_then(|()| move_puts(table, (from, to), last)) {
                Ok(()) => return Some((from, to)),
                Err(_) if last => break (from, to),
                Err(len) => (short, apart) = (len, true),
            }
        } else if table.borrow(0) {
            continue;
        }
        let shares = Shares::of(table, Asks::GivenUp(stay));
        if apart && !shares.may_give && join_free(table, short, &mut effort) {
            continue;
        }
        let Some((queue, past)) = shares.giver else {
            last = true;
            continue;
        };
        let least = table.free_bytes() + short.min(past);
        while table.free_bytes() < least && queue.evict_oldest(table) {
            tell_lost(table);
        }
    };
    let mut block = from;
    while block < to {
        // SAFETY: the place's blocks lie one after another, none free, and one given back is joined with
        // those before it alone.
        unsafe {
            let len = table.bytes_of(block);
            if shape_at(block).read() == ASIDE {
                table.give(block);
            }
            block = block.add(len);
        }
    }
    table.stays(at);
    None
}

/// Call `each` with the blocks of `table` from `from` to `to`, all of them held, and their bytes.
fn each_in(
    (from, to): (NonNull<u8>, NonNull<u8>),
    table: &CacheTable,
    each: &mut dyn FnMut(NonNull<u8>, usize),
) {
    let mut block = from;
    while block < to {
        // SAFETY: the blocks lie one after another.
        let len = unsafe { table.bytes_of(block) };
        each(block, len);
        // SAFETY: as above.
        block = unsafe { block.add(len) };
    }
}

/// Move every sample kept and every answer owed whose block lies between `from` and `to` to another
/// block of `table`, the one it had held for nobody after. Refused, with some of them moved, by the bytes
/// of the first the arena has no block for. With `stay`, how many bytes of the blocks are not moved yet, a
/// sample that finds none has a cache past its share let its oldest go, so what is moved is walked once.
fn move_out(
    table: &mut CacheTable,
    (from, to): (NonNull<u8>, NonNull<u8>),
    mut stay: Option<&mut usize>,
) -> Result<(), usize> {
    // No queue lies in a place, nor moves.
    #[cfg(feature = "owed-answers")]
    {
        let mut next = RecordQueue::first_of(table);
        while let Some(queue) = next {
            queue.move_owed(table, (from, to), stay.as_deref_mut())?;
            next = queue.after(table);
        }
    }
    let area = table.area();
    RecordQueue::tell_all(table);
    let mut block = from;
    while block < to {
        // SAFETY: the blocks lie one after another, each held.
        let (len, shape) = unsafe { (table.bytes_of(block), shape_at(block).read()) };
        if shape & KEPT == 0 {
            // SAFETY: as above.
            block = unsafe { block.add(len) };
            continue;
        }
        let id = id_of(area, block);
        // SAFETY: a kept sample's block, and the word that leads to it: the queue's whose oldest it is,
        // or of the record before it.
        let moved = unsafe {
            let link = link_to(table, id).ok_or(len)?;
            move_block(table, link, id, stay.is_none())
        };
        let (to, bytes) = match moved {
            Ok(moved) => moved,
            Err(len) => {
                // Which may be this one.
                let_one_go(table, (from, to), stay.as_deref_mut()).ok_or(len)?;
                continue;
            }
        };
        if let Some(stay) = stay.as_deref_mut() {
            *stay = stay.saturating_sub(len);
        }
        if bytes != len {
            // SAFETY: the record copied there, which left as much of a block of `len`.
            unsafe {
                let left = Record::left(at(area, to), len);
                Record::leave(at(area, to), bytes, left + (bytes - len) as u32);
            }
        }
        let mut last = to;
        match Chain::next(area, to) {
            Some(after) => {
                set_back(area, after, Some(to));
                if bytes == len {
                    continue;
                }
                while let Some(after) = Chain::next(area, last) {
                    last = after;
                }
            }
            None => RecordQueue::ends_at(table, id, to),
        }
        RecordQueue::with_end(table, last, true)
            .ok_or(len)?
            .count(table, bytes, len);
    }
    Ok(())
}

/// A block of `table` of `len` bytes, the length of one it has, and the bytes of it: no other, so the
/// cache of what moves there keeps as much as it did, but with `any`, as one a granule longer than it
/// asked is what the arena has where it could lay no block of what is past it.
fn take_as_long(table: &mut CacheTable, len: usize, any: bool) -> Option<(NonZeroU32, usize)> {
    let area = table.area();
    let longer = take(table, len)?;
    if longer.1 == len {
        return Some(longer);
    }
    let taken = take(table, len + LEAST_BLOCK);
    let Some((id, _)) = taken else {
        if any {
            return Some(longer);
        }
        // SAFETY: just taken, and nothing's.
        unsafe { table.give(at(area, longer.0).cast()) };
        return None;
    };
    // SAFETY: both just taken, and nothing's.
    unsafe {
        table.give(at(area, longer.0).cast());
        table.trim(at(area, id).cast(), len);
    }
    Some((id, len))
}

/// Move the block `id` of `table`, to which the word `link` is the one that leads, to another, the one it
/// had held for nobody after: the block it lies in now and the bytes of it ([`take_as_long`]).
///
/// # Safety
/// The block is a kept sample's or an answer's owed, the arena's one holder's here, and `link` a word of
/// a block that stays.
#[cfg_attr(feature = "owed-answers", inline(never))]
unsafe fn move_block(
    table: &mut CacheTable,
    link: *mut u32,
    id: NonZeroU32,
    any: bool,
) -> Result<(NonZeroU32, usize), usize> {
    let area = table.area();
    let block = at(area, id).cast::<u8>();
    // SAFETY: the caller's; the new block is as long, and the old one is reached by no name after.
    unsafe {
        let len = table.bytes_of(block);
        let (to, bytes) = take_as_long(table, len, any).ok_or(len)?;
        copy_held(block, at(area, to).cast(), len);
        shape_at(block).write(ASIDE);
        link.write(to.get());
        Ok((to, bytes))
    }
}

/// Copy the `len` bytes of the held block `from` to the held block `to`, each keeping its arena's word.
///
/// # Safety
/// Both are blocks of so many bytes, apart, the arena's one holder's here.
unsafe fn copy_held(from: NonNull<u8>, to: NonNull<u8>, len: usize) {
    const PAST: usize = SIZE_WORD_AT + size_of::<usize>();
    // SAFETY: the caller's; the word lies in the head of each.
    unsafe {
        from.copy_to_nonoverlapping(to, SIZE_WORD_AT);
        from.add(PAST)
            .copy_to_nonoverlapping(to.add(PAST), len - PAST);
    }
}

/// Give each put admitted to a block between `from` and `to` another of `table`, which holds where the
/// first was: the put finds it there ([`block_of_put`]). Refused as [`move_out`] is, which left nothing
/// else in the place, but that one the arena has no block for is told it keeps nothing where `unkept`
/// says so.
fn move_puts(
    table: &mut CacheTable,
    (from, to): (NonNull<u8>, NonNull<u8>),
    unkept: bool,
) -> Result<(), usize> {
    let area = table.area();
    let mut block = from;
    while block < to {
        // SAFETY: the place's blocks lie one after another; nothing was written in an admitted put's but
        // what moved it here before.
        unsafe {
            let len = table.bytes_of(block);
            let shape = shape_at(block).read();
            if shape != ASIDE {
                let (id, now) = match take(table, len) {
                    Some((id, _)) if shape == PUT_UNKEPT => (id, PUT_UNKEPT),
                    Some((id, _)) => (id, PUT_MOVED),
                    None if unkept => (take(table, LEAST_BLOCK).ok_or(len)?.0, PUT_UNKEPT),
                    None => return Err(len),
                };
                let put = at(area, id).cast::<u8>();
                let mut moved = MovedPut {
                    was: id_of(area, block).get(),
                    bytes: len as u32,
                    next: table.moved_put(),
                };
                let mut before = None;
                if shape & (PUT_MOVED | PUT_UNKEPT) != 0 {
                    moved = moved_in(block).read();
                    let here = id_of(area, block);
                    before = find_moved(table, |id, _| id == here).and_then(|(before, _)| before);
                }
                moved_in(put).write(moved);
                lead_to_moved(table, before, Some(id));
                shape_at(put).write(now);
                shape_at(block).write(ASIDE);
            }
            block = block.add(len);
        }
    }
    Ok(())
}

/// What the block of an admitted put moved out of a place holds past its head: the block it was admitted
/// to and its bytes, and the block of the next put so moved. A put under way has one block, so there are
/// no more of these than of those.
#[derive(Clone, Copy)]
#[repr(C)]
struct MovedPut {
    was: u32,
    bytes: u32,
    next: Option<NonZeroU32>,
}

const _: () = assert!(GRANULE + size_of::<MovedPut>() <= LEAST_BLOCK);

/// Where the block at `block` holds it.
///
/// # Safety
/// A held block starts there.
unsafe fn moved_in(block: NonNull<u8>) -> *mut MovedPut {
    // SAFETY: the caller's; a least block holds it past its head.
    unsafe { block.add(GRANULE) }.cast().as_ptr()
}

/// The moved put `is` answers for, by its block and what that holds, and the one before it.
fn find_moved(
    table: &CacheTable,
    is: impl Fn(NonZeroU32, &MovedPut) -> bool,
) -> Option<(Option<NonZeroU32>, NonZeroU32)> {
    let mut before = None;
    let mut next = table.moved_put();
    while let Some(id) = next {
        // SAFETY: a block [`move_puts`] wrote, one of the arena's till its put is done.
        let moved = unsafe { moved_in(at(table.area(), id).cast()).read() };
        if is(id, &moved) {
            return Some((before, id));
        }
        (before, next) = (Some(id), moved.next);
    }
    None
}

/// Have the moved put `before`, or the arena where none is, lead to `next`.
fn lead_to_moved(table: &mut CacheTable, before: Option<NonZeroU32>, next: Option<NonZeroU32>) {
    match before {
        // SAFETY: as in [`find_moved`].
        Some(before) => unsafe {
            (*moved_in(at(table.area(), before).cast())).next = next;
        },
        None => table.set_moved_put(next),
    }
}

/// The block of the put `reserved` was handed to, wherever it was moved since; `None` where it lost its
/// room ([`move_puts`]). Two puts may hold one name, the block having gone to another after the first was
/// moved; where they are as long too what either finds serves either.
#[inline(always)]
fn block_of_put(table: &mut CacheTable, reserved: &Reserved) -> Option<NonZeroU32> {
    if table.moved_put().is_none() {
        return Some(reserved.record);
    }
    moved_put(table, reserved)
}

/// [`block_of_put`] of an arena some puts were moved in.
#[cold]
#[inline(never)]
fn moved_put(table: &mut CacheTable, reserved: &Reserved) -> Option<NonZeroU32> {
    let found = find_moved(table, |_, moved| {
        moved.was == reserved.record.get() && moved.bytes == reserved.bytes as u32
    });
    let Some((before, id)) = found else {
        return Some(reserved.record);
    };
    let block = at(table.area(), id).cast();
    // SAFETY: as in [`find_moved`]; a block that says a put keeps nothing is read no more.
    unsafe {
        let next = (*moved_in(block)).next;
        lead_to_moved(table, before, next);
        if shape_at(block).read() == PUT_UNKEPT {
            table.give(block);
            return None;
        }
        shape_at(block).write(0);
    }
    Some(id)
}

/// How many admitted puts were moved out of a place and are not done.
#[cfg(test)]
pub(crate) fn puts_moved(table: &CacheTable) -> u32 {
    let count = core::cell::Cell::new(0);
    find_moved(table, |_, _| {
        count.set(count.get() + 1);
        false
    });
    count.get()
}

/// Move the shortest sample that lies in the bytes of `table`'s own to a place it borrowed, so a block
/// that stays has room there. `None` where no sample lies there, `false` where no place has room for it.
fn move_one_out(table: &mut CacheTable) -> Option<bool> {
    let mut shortest: Option<(usize, NonNull<u8>)> = None;
    // SAFETY: a held block's shape, the arena's one holder's here.
    table.each_own_block(&mut |block, len, free| unsafe {
        if !free
            && shape_at(block).read() & KEPT != 0
            && shortest.is_none_or(|(least, _)| len < least)
        {
            shortest = Some((len, block));
        }
    });
    let (len, sample) = shortest?;
    // SAFETY: the end of the sample's block.
    let moved = move_out(table, (sample, unsafe { sample.add(len) }), None).is_ok();
    if moved {
        // SAFETY: the sample's block, which nothing names after it moved.
        unsafe { table.give(sample) };
    }
    Some(moved)
}

/// A cache of `table` lost a sample its depth has a place for: the log is told at the first and at
/// each doubling, as the put that lost it goes out as any other does.
pub(crate) fn tell_lost(table: &mut CacheTable) {
    if let Some(lost) = table.count_lost() {
        wz_session_core::diag_warn!(
            "advanced cache: {} sample(s) not kept for want of room, below their cache's \
             max_samples: raise ADVANCED_CACHE_BYTES or lend the cache more memory",
            lost
        );
    }
}

/// `queue`, a cache of `table`, had no room for the sample of `body`, or lost the room its put was
/// admitted to where `taken_back`, and the sample goes out unkept: the log is told as [`tell_lost`]
/// tells, with why ([`RecordQueue::unkept`]).
pub(crate) fn tell_unkept(
    table: &mut CacheTable,
    queue: &RecordQueue,
    body: &SampleBody<'_>,
    taken_back: bool,
) {
    if let Some(unkept) = table.count_unkept() {
        let need = bytes_for(body).unwrap_or(usize::MAX);
        let (most, why) = queue.unkept(table, need, taken_back);
        wz_session_core::diag_warn!(
            "advanced cache: {} sample(s) sent and not kept, the last of {} payload bytes, {} in the \
             cache, which may have {}: {}; raise ADVANCED_CACHE_BYTES or lend the cache more memory",
            unkept,
            body.payload.len(),
            need,
            most,
            why
        );
    }
}

/// The bytes the block of the sample of `body` needs with the stamps it will take; `None` past what a
/// record can say.
fn bytes_for(body: &SampleBody<'_>) -> Option<usize> {
    Record::bytes(&sample_of("", body, None, None), shared_in(body))?
        .checked_add(OWN_STAMPS + body.other_zid)
}

/// What the bytes a program lends a cache or a subscriber of its own are laid on.
pub(crate) const SPAN_ALIGN: usize = ALIGN;

/// The bytes of a span that holds `records` records of `sample_bytes` bytes of key, schema,
/// payload and attachment each, whatever else each has, and `queues` queues; `None` past the
/// address space.
pub(crate) fn span_bytes(queues: usize, records: usize, sample_bytes: usize) -> Option<usize> {
    let record = FULL_HEAD
        .checked_add(sample_bytes)?
        .checked_next_multiple_of(GRANULE)?;
    let blocks = record
        .checked_mul(records)?
        .checked_add(queues.checked_mul(QUEUE_BYTES)?)?;
    // The control grows with the blocks it holds and is never longer than they are, so one laid for
    // twice them holds; the rest is what the arena skips to its first granule.
    blocks
        .checked_add(CacheTable::control_bytes(blocks.checked_mul(2)?))?
        .checked_add(GRANULE - SPAN_ALIGN)
}

/// The arena over bytes a program lent, every block free; `None` for bytes off [`SPAN_ALIGN`] or
/// too few for one block.
///
/// # Safety
/// The bytes are valid for reads and writes, and used by nothing but the arena and the blocks it
/// hands out while any of them lives.
pub(crate) unsafe fn lent_table(span: NonNull<[u8]>) -> Option<CacheTable> {
    // SAFETY: the caller's.
    unsafe { late_table(span, CacheLate::WHOLE) }
}

/// [`lent_table`] of bytes committed as far as `late` says, a column from their first: a block past
/// that is committed as it is taken.
///
/// # Safety
/// As [`lent_table`]'s, but that the bytes past what `late` says are valid once they are committed;
/// they are the column's, its block standing as long, and nothing else grows it.
pub(crate) unsafe fn late_table(span: NonNull<[u8]>, late: CacheLate) -> Option<CacheTable> {
    let base = span.cast::<u8>();
    if !(base.as_ptr() as usize).is_multiple_of(SPAN_ALIGN) {
        return None;
    }
    // A record names another by the bits its [`Record`]'s `rest` leaves, as many as reach so far.
    let bytes = span.len().min(CacheTable::BORROWS_UP_TO);
    if bytes != span.len() {
        wz_session_core::diag_warn!(
            "advanced cache or subscriber: samples are kept in the first {} of the {} bytes lent",
            bytes,
            span.len()
        );
    }
    // SAFETY: the caller's.
    unsafe { CacheTable::over_late(base, bytes, 0, late, 0) }
}

/// A queue, past the head of the block its arena lent it: its samples, oldest first, how many puts it
/// admitted that are not yet kept or withdrawn, the granules of its samples' blocks, and the queue
/// declared in the arena before it. The last two are what [`Shares`] reads of it, so a put reads as many
/// words where the arena is full as it has caches, however many samples they keep.
#[derive(Default)]
struct Queue {
    chain: Chain,
    admitted: u32,
    granules: u32,
    after: Option<NonZeroU32>,
}

/// Where the queue of the block at `block` lies.
fn queue_in(block: NonNull<u8>) -> *mut Queue {
    // SAFETY: a queue's block holds one past its head.
    unsafe { block.add(GRANULE) }.cast().as_ptr()
}

/// The bytes of a queue's block.
pub(crate) const QUEUE_BYTES: usize = (GRANULE + size_of::<Queue>()).next_multiple_of(GRANULE);

// A queue's head's words are the queue's to leave: the arena's and a record's shape, which says only
// that the block holds a queue.
const _: () = assert!(
    QUEUE_BYTES >= LEAST_BLOCK
        && align_of::<Queue>() <= GRANULE
        && offset_of!(Record, shape) + size_of::<u32>() <= GRANULE
);

/// Records of one arena linked one after another, by their ids: a queue's samples. Plain data its holder keeps beside the arena.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Chain {
    first: Option<NonZeroU32>,
    last: Option<NonZeroU32>,
    len: u32,
}

// SAFETY: every field is empty in zeroed memory: no first record, no last one, a count of none.
unsafe impl ZeroEmpty for Chain {}

impl Chain {
    /// How many records the chain holds.
    pub(crate) fn len(&self) -> usize {
        self.len as usize
    }

    /// The chain's first record.
    pub(crate) fn first(&self) -> Option<NonZeroU32> {
        self.first
    }

    /// The record after `id` in its chain, in the arena whose blocks start at `area`.
    pub(crate) fn next(area: NonNull<u8>, id: NonZeroU32) -> Option<NonZeroU32> {
        // SAFETY: a record of the arena, whose link its chain's holder alone writes.
        NonZeroU32::new(unsafe { addr_of!((*at(area, id).as_ptr()).next).read() })
    }

    /// Link the record `id` last.
    fn push(&mut self, area: NonNull<u8>, id: NonZeroU32) {
        set_next(area, id, None);
        match self.last {
            Some(last) => set_next(area, last, Some(id)),
            None => self.first = Some(id),
        }
        self.last = Some(id);
        self.len = self.len.wrapping_add(1);
    }

    /// Take the chain's first record out of it.
    pub(crate) fn pop(&mut self, area: NonNull<u8>) -> Option<NonZeroU32> {
        let first = self.first?;
        self.first = Self::next(area, first);
        if self.first.is_none() {
            self.last = None;
        }
        self.len = self.len.wrapping_sub(1);
        Some(first)
    }
}

/// Write the link of the record `id`, its chain's holder's to write.
pub(crate) fn set_next(area: NonNull<u8>, id: NonZeroU32, next: Option<NonZeroU32>) {
    // SAFETY: a record of the arena, whose link its chain's holder alone writes.
    unsafe { addr_of_mut!((*at(area, id).as_ptr()).next).write(next.map_or(0, NonZeroU32::get)) };
}

/// The room a put was admitted to: a block of the arena taken for its sample, which the put keeps
/// ([`RecordQueue::keep`]) or gives back ([`RecordQueue::withdraw`]) once.
#[derive(Debug, PartialEq, Eq)]
#[must_use = "an admitted block is kept or withdrawn, or it stays taken"]
pub(crate) struct Reserved {
    record: NonZeroU32,
    bytes: usize,
}

/// One cache's queue in an arena: the block it lies in and how many samples it keeps at most. Plain
/// data, so a publisher's row holds it and every call is handed the arena under the lock its owner
/// keeps it behind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RecordQueue {
    queue: NonZeroU32,
    max_samples: u32,
}

/// How the caches of an arena share the bytes it has for samples, those free and those kept: evenly,
/// as many ways as caches are declared there. One that keeps less gets its room; one may keep more
/// while there is room, and the one that keeps the most past its share lets its oldest go where
/// there is none. So a cache within its share loses nothing to another's put.
struct Shares {
    /// One cache's.
    share: usize,
    /// The cache that lets its oldest go, and how many bytes it lets go of before the shares are read
    /// again.
    giver: Option<(RecordQueue, usize)>,
    /// Whether that cache is so near its share, or past it, or the arena's one, that it may let one go
    /// where the bytes free lie in pieces: for a place given up, as for its own put.
    may_give: bool,
}

/// What the shares of an arena are read for.
#[derive(Clone, Copy)]
enum Asks<'q> {
    /// The cache is to keep so many bytes more.
    Put(&'q RecordQueue, usize),
    /// One more cache is declared.
    Declare,
    /// A place is given up, so many bytes of samples and puts in it.
    GivenUp(usize),
}

impl Shares {
    /// The shares of `table` as they are for `asks`.
    fn of(table: &CacheTable, asks: Asks<'_>) -> Self {
        #[cfg(all(test, debug_assertions))]
        recount(table);
        let (putting, need, gone) = match asks {
            Asks::Put(queue, need) => (Some(queue), need, 0),
            Asks::Declare => (None, 0, 0),
            Asks::GivenUp(bytes) => (None, 0, bytes),
        };
        let mut whole = table.free_bytes();
        let mut caches = usize::from(matches!(asks, Asks::Declare));
        // The most a cache that keeps any holds, and the cache.
        let mut most: (usize, Option<RecordQueue>) = (0, None);
        for queue in RecordQueue::all(table) {
            caches += 1;
            let mut held = queue.bytes(table);
            whole += held;
            let keeps = held != 0;
            let puts = putting.is_some_and(|putting| putting.queue == queue.queue);
            if puts {
                held += need;
            }
            if keeps && (held > most.0 || puts && held == most.0) {
                most = (held, Some(queue));
            }
        }
        let share = whole.saturating_sub(gone) / caches.max(1);
        let past = most.0.saturating_sub(share);
        let giver = match putting {
            // Its put lets its oldest go anyway once it is kept.
            Some(putting) if putting.is_at_depth(table) && putting.len(table) != 0 => {
                Some((*putting, 1))
            }
            // Nobody else's samples lie between its own.
            Some(putting) if caches == 1 => Some((*putting, usize::MAX)),
            // Every one may be within its share, and the bytes free lie where no sample fits.
            None if gone != 0 => most.1.map(|queue| (queue, past.max(1))),
            _ => most.1.filter(|_| past != 0).map(|queue| (queue, past)),
        };
        Self {
            share,
            giver: giver.filter(|(queue, _)| queue.len(table) != 0),
            may_give: caches == 1 || most.0 + share / 8 >= share,
        }
    }
}

/// The sample a cache keeps of `body`, on the key `keyexpr`, with what it was sent with.
pub(crate) fn sample_of<'a>(
    keyexpr: &'a str,
    body: &SampleBody<'a>,
    source_info: Option<SourceRef<'a>>,
    timestamp: Option<&'a TimestampHint>,
) -> SampleRef<'a> {
    SampleRef {
        encoding: body.encoding.map(|of| (of.packed_id, of.schema)),
        attachment: body.attachment,
        source_info,
        timestamp: timestamp.map(|stamp| (stamp.time, stamp.zid_prefix())),
        ..SampleRef::new(keyexpr, body.payload, body.kind, Reliability::Reliable)
    }
}

/// [`SHARED`] where the payload of `body` is a buffer of shared memory.
pub(crate) fn shared_in(body: &SampleBody<'_>) -> u32 {
    #[cfg(feature = "transport-shm")]
    if body.shared.is_some() {
        return SHARED;
    }
    let _ = body;
    0
}

/// Write the record of `sample`, [`sample_of`] `body`, at `at`, with the buffer it holds; `false`,
/// holding nothing, where it is longer than `room`.
///
/// # Safety
/// As [`Record::write`]'s, for [`shared_in`] `body`.
pub(crate) unsafe fn write_body(
    at: NonNull<Record>,
    room: usize,
    body: &SampleBody<'_>,
    sample: &SampleRef<'_>,
) -> bool {
    // SAFETY: the caller's; the handle is put in the record written for it.
    unsafe {
        if !Record::write(at, room, sample, shared_in(body)) {
            return false;
        }
        #[cfg(feature = "transport-shm")]
        if let Some(handle) = &body.shared {
            Record::hold(at, handle.clone());
        }
    }
    true
}

impl RecordQueue {
    /// An empty queue of `max_samples` samples (one at least) in a block of `table`, for which the
    /// cache that keeps the most lets its oldest go where none is free; `None` where none keeps any.
    /// The block is of the arena's own bytes, as its cache's puts reach the queue where it was declared.
    pub(crate) fn declare(table: &mut CacheTable, max_samples: usize) -> Option<Self> {
        let queue = loop {
            if let Some((queue, _)) = table.take_own(QUEUE_BYTES) {
                break id_of(table.area(), queue);
            }
            if table.may_borrow() && move_one_out(table)? {
                continue;
            }
            Shares::of(table, Asks::Declare)
                .giver?
                .0
                .evict_oldest(table);
            tell_lost(table);
        };
        let declared = Self {
            queue,
            max_samples: u32::try_from(max_samples.max(1)).unwrap_or(u32::MAX),
        };
        // SAFETY: `Self::at`'s; nothing lies in it yet.
        unsafe {
            declared.shape(table).write(QUEUE);
            #[cfg(feature = "owed-answers")]
            set_next(table.area(), queue, None);
            declared.at(table).write(Queue {
                after: table.holders(),
                ..Queue::default()
            });
        }
        table.set_holders(Some(queue));
        Some(declared)
    }

    /// The queue declared last in `table`.
    fn first_of(table: &CacheTable) -> Option<Self> {
        table.holders().map(Self::named)
    }

    /// The queue declared before this one.
    fn after(&self, table: &CacheTable) -> Option<Self> {
        // SAFETY: `Self::at`'s; read for this call alone.
        unsafe { (*self.at(table)).after }.map(Self::named)
    }

    /// Every queue of `table`.
    fn all(table: &CacheTable) -> impl Iterator<Item = Self> + '_ {
        core::iter::successors(Self::first_of(table), |queue| queue.after(table))
    }

    /// The queue in the block `queue`, its depth not said.
    fn named(queue: NonZeroU32) -> Self {
        Self {
            queue,
            max_samples: 0,
        }
    }

    /// The shape of the queue's block.
    fn shape(&self, table: &CacheTable) -> *mut u32 {
        shape_at(at(table.area(), self.queue).cast())
    }

    /// Let every sample go and give the queue's block back: the cache's publisher is retracted.
    pub(crate) fn retract(self, table: &mut CacheTable) {
        while self.evict_oldest(table) {}
        let after = self.after(table).map(|queue| queue.queue);
        let before = Self::all(table).find(|queue| {
            queue
                .after(table)
                .is_some_and(|after| after.queue == self.queue)
        });
        match before {
            // SAFETY: `Self::at`'s; written for this line alone.
            Some(before) => unsafe { (*before.at(table)).after = after },
            None => table.set_holders(after),
        }
        // SAFETY: the block the declaration took, reached no more.
        unsafe { give(table, self.queue) };
        #[cfg(all(test, debug_assertions))]
        recount(table);
    }

    /// How many samples the queue keeps.
    pub(crate) fn len(&self, table: &CacheTable) -> usize {
        // SAFETY: `Self::at`'s; read whole, for this call alone.
        unsafe { (*self.at(table)).chain }.len()
    }

    /// Where the queue lies in its block, from its declaration to its retraction: read and written
    /// there, by its arena's one holder, for one step at a time. No other step reaches the block,
    /// so a reference formed to a field of it lives beside the arena's.
    fn at(&self, table: &CacheTable) -> *mut Queue {
        queue_in(at(table.area(), self.queue).cast())
    }

    /// Admit `body`, asked before its put takes a time or a number: the block its sample needs with
    /// the stamps it will take, taken now. Refused with [`PublishError::ExceedsCacheRoom`], letting
    /// nothing go: under [`Overflow::RefuseNew`] when the queue keeps its depth with what it
    /// admitted or the arena has too few bytes free; under [`Overflow::EvictOldest`] when it would
    /// have too few with every sample of the queue let go of and every other's past its share.
    /// Otherwise the oldest samples of the cache [`Shares`] names go until the block is free, those
    /// between them moved together. Refused too once it did all a sample so long may ([`Effort`]): what
    /// it made free lies together for the next.
    // Out of line: a put's admission and a keep of a room that reserved nothing admit through this
    // one body.
    #[inline(never)]
    pub(crate) fn admit(
        &self,
        table: &mut CacheTable,
        body: &SampleBody<'_>,
        overflow: Overflow,
    ) -> Result<Reserved, PublishError> {
        let refused = PublishError::ExceedsCacheRoom;
        let need = bytes_for(body).ok_or(refused)?;
        let queue = self.at(table);
        let keeps = overflow == Overflow::RefuseNew;
        if keeps && self.held(table) >= self.max_samples as usize {
            return Err(refused);
        }
        let mut asked = false;
        let mut giver = (*self, 0);
        let mut effort = Effort::of(need);
        let mut freed = 0;
        let (record, bytes) = loop {
            if let Some(taken) = take(table, need) {
                break taken;
            }
            if keeps {
                if table.free_bytes() < need || !join_free(table, need, &mut effort) {
                    return Err(refused);
                }
                continue;
            }
            if giver.1 == 0 {
                let shares = Shares::of(table, Asks::Put(self, need));
                // Asked once, before any goes: what goes then is free by the last of them.
                if !asked
                    && !shares
                        .giver
                        .is_some_and(|(queue, _)| queue.oldest_bytes(table) >= need)
                    && !self.could_have(table, need, shares.share)
                {
                    return Err(refused);
                }
                asked = true;
                giver = match shares.giver {
                    Some(giver) => giver,
                    None if join_free(table, need, &mut effort) => continue,
                    None if self.len(table) == 0 => return Err(refused),
                    None => (*self, 1),
                };
            }
            if effort.goes == 0 {
                return Err(refused);
            }
            effort.goes -= 1;
            let (queue, past) = giver;
            // One let go of below the depth is a sample its publisher asked to keep.
            let early = !(queue.queue == self.queue && self.is_at_depth(table));
            let free = table.free_bytes();
            let Some(oldest) = queue.oldest(table) else {
                giver.1 = 0;
                continue;
            };
            // SAFETY: a kept sample's block starts there.
            let mut hole = unsafe { table.free_before(oldest) };
            queue.evict_oldest(table);
            giver.1 = past.saturating_sub(table.free_bytes() - free);
            if early {
                tell_lost(table);
            }
            freed += table.free_bytes() - free;
            // Its next goes at once where it lies no further on than its own bytes, with what lies
            // between moved; where that is far, or behind, once more than enough went apart, or it has
            // none and another's would go.
            let next = queue.oldest(table);
            let until = next.filter(|&next| {
                next > hole && next.as_ptr() as usize - hole.as_ptr() as usize <= 2 * need
            });
            if until.is_some() || next.is_none() || freed >= 2 * need {
                draw_in(table, &mut hole, need, until, &mut effort);
            }
        };
        // SAFETY: `Self::at`'s.
        unsafe { (*queue).admitted += 1 };
        Ok(Reserved { record, bytes })
    }

    /// How many samples the queue keeps, and how many puts it admitted that are not yet kept or
    /// withdrawn.
    fn held(&self, table: &CacheTable) -> usize {
        let queue = self.at(table);
        // SAFETY: `Self::at`'s; read for this call alone.
        unsafe {
            (*queue)
                .chain
                .len()
                .saturating_add((*queue).admitted as usize)
        }
    }

    /// Whether the queue holds its depth, so its next put lets its oldest go.
    fn is_at_depth(&self, table: &CacheTable) -> bool {
        self.held(table) >= self.max_samples as usize
    }

    /// The bytes of `table` that are the queue's share ([`Shares`]).
    #[cfg(test)]
    pub(crate) fn share(&self, table: &CacheTable) -> usize {
        Shares::of(table, Asks::Put(self, 0)).share
    }

    /// The bytes of the blocks of the samples the queue keeps.
    fn bytes(&self, table: &CacheTable) -> usize {
        // SAFETY: `Self::at`'s; read for this call alone.
        unsafe { (*self.at(table)).granules as usize * GRANULE }
    }

    /// The queue keeps `more` bytes of blocks more than it said, and `less` fewer.
    fn count(&self, table: &mut CacheTable, more: usize, less: usize) {
        // SAFETY: `Self::at`'s; the reference is formed and read for this call alone.
        let granules = unsafe { &mut (*self.at(table)).granules };
        *granules = granules
            .wrapping_add((more / GRANULE) as u32)
            .wrapping_sub((less / GRANULE) as u32);
    }

    /// [`move_out`] of the answers the queue owes.
    #[cfg(feature = "owed-answers")]
    fn move_owed(
        &self,
        table: &mut CacheTable,
        (from, to): (NonNull<u8>, NonNull<u8>),
        mut stay: Option<&mut usize>,
    ) -> Result<(), usize> {
        let area = table.area();
        let mut before = self.queue;
        while let Some(mut id) = Chain::next(area, before) {
            let block = at(area, id).cast();
            if from <= block && block < to {
                // SAFETY: the word past the queue's head's, or of an answer it owes, each naming the next;
                // a cache that lets a sample go leaves the answers where they are.
                let moved = unsafe {
                    let link = addr_of_mut!((*at(area, before).as_ptr()).next);
                    move_block(table, link, id, true)
                };
                match moved {
                    Ok((moved, len)) => {
                        id = moved;
                        if let Some(stay) = stay.as_deref_mut() {
                            *stay = stay.saturating_sub(len);
                        }
                    }
                    Err(len) => {
                        let_one_go(table, (from, to), stay.as_deref_mut()).ok_or(len)?;
                        continue;
                    }
                }
            }
            before = id;
        }
        Ok(())
    }

    /// The queue whose oldest sample `id` is, or whose newest where `newest`.
    // Out of line: a sample that moves asks this of both ends of its chain.
    #[inline(never)]
    fn with_end(table: &CacheTable, id: NonZeroU32, newest: bool) -> Option<Self> {
        Self::all(table).find(|queue| {
            // SAFETY: `Self::at`'s; read whole, for this line alone.
            let chain = unsafe { (*queue.at(table)).chain };
            let end = if newest { chain.last } else { chain.first };
            end == Some(id)
        })
    }

    /// The queue whose newest sample is the record `id` has it at `to`.
    fn ends_at(table: &CacheTable, id: NonZeroU32, to: NonZeroU32) {
        if let Some(queue) = Self::with_end(table, id, true) {
            // SAFETY: `Self::at`'s; written for this line alone.
            unsafe { (*queue.at(table)).chain.last = Some(to) };
        }
    }

    /// [`Self::tell_oldest`] of every queue of `table`.
    fn tell_all(table: &CacheTable) {
        Self::all(table).for_each(|queue| queue.tell_oldest(table));
    }

    /// Tell the queue's oldest sample that none is before it.
    fn tell_oldest(&self, table: &CacheTable) {
        // SAFETY: `Self::at`'s; read whole, for this line alone.
        if let Some(oldest) = unsafe { (*self.at(table)).chain }.first() {
            set_back(table.area(), oldest, None);
        }
    }

    /// The block of the queue's oldest sample.
    fn oldest(&self, table: &CacheTable) -> Option<NonNull<u8>> {
        // SAFETY: `Self::at`'s; read whole, for this line alone.
        let first = unsafe { (*self.at(table)).chain }.first()?;
        Some(at(table.area(), first).cast())
    }

    /// The bytes of the block of the queue's oldest sample; zero where it keeps none.
    fn oldest_bytes(&self, table: &CacheTable) -> usize {
        // SAFETY: a kept sample's block starts there.
        self.oldest(table)
            .map_or(0, |block| unsafe { table.bytes_of(block) })
    }

    /// Why a sample of `need` bytes is not kept, in the log's words, and the most the queue may have:
    /// what is free, its own samples and what the other queues keep past their shares. The put lost its
    /// room to a subscriber's place where `taken_back`.
    pub(crate) fn unkept(
        &self,
        table: &CacheTable,
        need: usize,
        taken_back: bool,
    ) -> (usize, &'static str) {
        let share = Shares::of(table, Asks::Put(self, 0)).share;
        let most = Self::all(table).fold(table.free_bytes(), |most, queue| {
            let within = if queue.queue == self.queue { 0 } else { share };
            most + queue.bytes(table).saturating_sub(within)
        });
        let why = if taken_back {
            "a subscriber took its room back"
        } else if most < need {
            "too long"
        } else {
            "its room lies in pieces"
        };
        (most, why)
    }

    /// Whether the arena would have a block of `need` bytes free with the samples gathered, every sample
    /// of the queue let go of and every other queue's past `share`. Where it keeps more samples than one
    /// put may read, whether it would have the bytes.
    fn could_have(&self, table: &CacheTable, need: usize, share: usize) -> bool {
        let past = |queue: &Self| {
            let kept = queue.bytes(table);
            if queue.queue == self.queue {
                kept
            } else {
                kept.saturating_sub(share)
            }
        };
        // The bytes that would be free lie in no more blocks than there are others between them.
        let (mut loose, mut kept, mut samples) = (table.free_bytes(), 0, 0);
        for queue in Self::all(table) {
            loose += past(&queue);
            kept += queue.bytes(table);
            samples += queue.len(table);
        }
        if loose < need || loose / (table.most_apart(kept) + 1) >= need || samples > Effort::LEAST {
            return loose >= need;
        }
        for queue in Self::all(table) {
            let mut past = past(&queue);
            queue.each_at(table, &mut |record| {
                if past != 0 {
                    let shape = shape_at(record.cast());
                    // SAFETY: here and below, a held block's shape, the arena's one holder's here.
                    unsafe {
                        shape.write(shape.read() | COUNTED);
                        past = past.saturating_sub(table.bytes_of(record.cast()));
                    }
                }
            });
        }
        let (mut run, mut most) = (0, 0);
        table.each_block(&mut |block, len, free| {
            let shape = if free {
                COUNTED
            } else {
                // SAFETY: as above.
                unsafe { shape_at(block).read() }
            };
            if shape & COUNTED != 0 {
                run += len;
                most = most.max(run);
            } else if shape & KEPT == 0 {
                run = 0;
            }
            if !free {
                // SAFETY: as above.
                unsafe { shape_at(block).write(shape & !COUNTED) };
            }
        });
        most >= need
    }

    /// Give back the block [`Self::admit`] took for a put refused its time after it, which keeps
    /// nothing.
    pub(crate) fn withdraw(&self, table: &mut CacheTable, reserved: Reserved) {
        self.settle(table);
        if let Some(block) = block_of_put(table, &reserved) {
            // SAFETY: the block was taken for this put alone and never linked into a queue; its shape
            // says it holds nothing.
            unsafe { give(table, block) };
        }
    }

    /// Keep the sample `body` its put sends with `source_info` and `timestamp`, in the block it was
    /// admitted to, as the queue's newest, letting its own oldest go past its depth. One longer
    /// than it was admitted as, or whose room a subscriber's place took, is not kept.
    pub(crate) fn keep(
        &self,
        table: &mut CacheTable,
        mut reserved: Reserved,
        body: &SampleBody<'_>,
        source_info: Option<SourceRef<'_>>,
        timestamp: &TimestampHint,
    ) {
        let Some(record) = block_of_put(table, &reserved) else {
            self.settle(table);
            return tell_unkept(table, self, body, true);
        };
        reserved.record = record;
        let sample = sample_of("", body, source_info, Some(timestamp));
        let area = table.area();
        // SAFETY: the block taken for this sample, reached by nothing until it is linked.
        let kept = unsafe { write_body(at(area, reserved.record), reserved.bytes, body, &sample) };
        if !kept {
            tell_unkept(table, self, body, false);
            return self.withdraw(table, reserved);
        }
        self.settle(table);
        while self.len(table) >= self.max_samples as usize && self.evict_in_line(table) {}
        // SAFETY: `Self::at`'s; the chain writes the samples' links and its own words alone.
        unsafe {
            let chain = &mut (*self.at(table)).chain;
            let last = chain.last;
            chain.push(area, reserved.record);
            set_back(area, reserved.record, last);
            let bytes = table.bytes_of(at(area, reserved.record).cast());
            self.count(table, bytes, 0);
        }
    }

    /// Call `each` with every record the queue keeps, oldest first.
    pub(crate) fn each_at(&self, table: &CacheTable, each: &mut dyn FnMut(NonNull<Record>)) {
        // SAFETY: `Self::at`'s; read whole, for this line alone.
        let mut next = unsafe { (*self.at(table)).chain }.first();
        while let Some(id) = next {
            next = Chain::next(table.area(), id);
            each(at(table.area(), id));
        }
    }

    /// The id of the oldest record the queue keeps.
    #[cfg(feature = "owed-answers")]
    pub(crate) fn first(&self, table: &CacheTable) -> Option<NonZeroU32> {
        // SAFETY: `Self::at`'s; read whole, for this line alone.
        unsafe { (*self.at(table)).chain }.first()
    }

    /// One admitted put is kept or withdrawn.
    fn settle(&self, table: &mut CacheTable) {
        // SAFETY: `Self::at`'s; the reference is formed and read for this call alone.
        let admitted = unsafe { &mut (*self.at(table)).admitted };
        *admitted = admitted.saturating_sub(1);
    }

    /// Let the queue's oldest sample go and give its block back; `false` when it keeps none.
    // Out of line: whatever lets samples go for room, or with their cache, does so by this one body.
    #[inline(never)]
    fn evict_oldest(&self, table: &mut CacheTable) -> bool {
        self.evict_in_line(table)
    }

    /// [`Self::evict_oldest`] of a put that keeps its sample at its queue's depth, in line there.
    #[inline(always)]
    fn evict_in_line(&self, table: &mut CacheTable) -> bool {
        let Some((oldest, _)) = self.pop_oldest(table) else {
            return false;
        };
        // SAFETY: a kept sample's block, unlinked above and read no more.
        unsafe { give(table, oldest) };
        true
    }

    /// Take the queue's oldest sample off it, for its block to be let go of, and the block's bytes.
    fn pop_oldest(&self, table: &mut CacheTable) -> Option<(NonZeroU32, usize)> {
        // SAFETY: `Self::at`'s; the chain writes the samples' links and its own words alone.
        let oldest = unsafe { (*self.at(table)).chain.pop(table.area()) }?;
        // SAFETY: a kept sample's block, unlinked above.
        let bytes = unsafe { table.bytes_of(at(table.area(), oldest).cast()) };
        self.count(table, 0, bytes);
        #[cfg(feature = "owed-answers")]
        self.owes_one_less(table);
        Some((oldest, bytes))
    }
}

/// Let the oldest sample of the cache furthest past its share go, as the shares are without the `stay`
/// bytes that are to leave the blocks between `from` and `to`: one of those is held for nobody after.
/// `None` where no cache may give one ([`Shares::may_give`]), or `stay` is not said.
// Out of line where an answer owed that moves asks it too.
#[cfg_attr(feature = "owed-answers", inline(never))]
fn let_one_go(
    table: &mut CacheTable,
    (from, to): (NonNull<u8>, NonNull<u8>),
    stay: Option<&mut usize>,
) -> Option<()> {
    let stay = stay?;
    let shares = Shares::of(table, Asks::GivenUp(*stay));
    let (queue, _) = shares.giver.filter(|_| shares.may_give)?;
    let (oldest, bytes) = queue.pop_oldest(table)?;
    let block = at(table.area(), oldest);
    // SAFETY: a kept sample's block, on no chain and read no more.
    unsafe {
        if from <= block.cast() && block.cast() < to {
            Record::let_go(block);
            shape_at(block.cast()).write(ASIDE);
            *stay = stay.saturating_sub(bytes);
        } else {
            give(table, oldest);
        }
    }
    queue.tell_oldest(table);
    tell_lost(table);
    Some(())
}

/// Count what every queue of `table` says it keeps again, sample by sample, and every block of the arena.
#[cfg(test)]
pub(crate) fn recount(table: &CacheTable) {
    let touched = tests::TOUCHED.get();
    let (mut kept, mut queues) = (0, 0);
    for queue in RecordQueue::all(table) {
        let (mut bytes, mut samples, mut last) = (0, 0, None);
        let area = table.area();
        queue.each_at(table, &mut |record| {
            // SAFETY: a kept sample's block starts there.
            bytes += unsafe { table.bytes_of(record.cast()) };
            samples += 1;
            let id = id_of(area, record.cast());
            assert!(last.is_none() || back_of(area, id) == last, "{queue:?}");
            last = Some(id);
        });
        assert_eq!(queue.bytes(table), bytes, "{queue:?}");
        // SAFETY: `RecordQueue::at`'s; read whole, for this line alone.
        let chain = unsafe { (*queue.at(table)).chain };
        assert_eq!((chain.len(), chain.last), (samples, last), "{queue:?}");
        kept += bytes;
        queues += 1;
    }
    let (mut walked, mut found, mut held, mut others) = (0, 0, 0, 0);
    table.each_block(&mut |block, len, free| {
        if free {
            return;
        }
        // SAFETY: a held block's shape.
        let shape = unsafe { shape_at(block).read() };
        held += len;
        if shape & KEPT != 0 {
            walked += len;
        } else {
            others += 1;
            found += usize::from(shape & QUEUE != 0);
        }
    });
    assert_eq!((walked, found), (kept, queues), "kept bytes, queues");
    assert!(others <= table.most_apart(kept), "{others}");
    assert!(table.held_bytes() <= held);
    tests::TOUCHED.set(touched);
}

#[cfg(feature = "owed-answers")]
mod owed;

#[cfg(test)]
pub(crate) mod tests;
