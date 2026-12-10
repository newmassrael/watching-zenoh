// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The fixed header of a sample kept in bytes of its own: its kind, the lengths of its byte
//! strings, its encoding's id, its stamps and its QoS, laid out once. A cache's sample keeps it in
//! its first chunk and a subscriber's held-back record in its own header, each beside the words
//! only it needs, so one writer and one reader serve both.
//!
//! A header is read as an array of its own length, so a field at one of the constant offsets below
//! needs no check of its own, and an identity is read inside its own slot whatever length the
//! header says: nothing here reads past the header whatever it holds.

use wz_session_core::reliability::Reliability;
use wz_session_core::sample::{QosLevel, SampleKind, SourceInfo, TimestampHint};

/// The bytes of a header: the session core's, which sizes a cache's chunks by it.
pub(crate) const HEAD_BYTES: usize = wz_session_core::cache_chunk::KEPT_HEAD_BYTES;

/// A header, as its keeper lays it in its bytes.
pub(crate) type Head = [u8; HEAD_BYTES];

const FLAGS: usize = 0;
const PAYLOAD: usize = 4;
const ATTACHMENT: usize = 8;
const ENCODING: usize = 12;
const SCHEMA: usize = 16;
const EID: usize = 20;
/// The time word of the timestamp.
pub(crate) const TIME: usize = 24;
/// The sequence number of the source identity.
pub(crate) const SN: usize = 32;
const TS_ZID_LEN: usize = 36;
const SI_ZID_LEN: usize = 37;
const QOS: usize = 38;
const TS_ZID: usize = 40;
const SI_ZID: usize = 56;
/// The bytes an identity's slot holds: the longest zid.
const ZID_BYTES: usize = 16;

const F_DEL: u32 = 1;
const F_SOURCE: u32 = 1 << 1;
const F_ENCODING: u32 = 1 << 2;
const F_SCHEMA: u32 = 1 << 3;
const F_ATTACHMENT: u32 = 1 << 4;
const F_SHARED: u32 = 1 << 5;
const F_STAMPED: u32 = 1 << 6;
const F_QOS: u32 = 1 << 7;
const F_BEST_EFFORT: u32 = 1 << 8;

/// What a header is written from: the sample's stamps where its keeper holds them, and the lengths
/// of the byte strings it keeps after the header.
pub(crate) struct HeadIn<'a> {
    pub(crate) kind: SampleKind,
    pub(crate) payload: usize,
    pub(crate) attachment: Option<usize>,
    pub(crate) encoding: Option<u32>,
    pub(crate) schema: Option<usize>,
    pub(crate) source_info: Option<&'a SourceInfo>,
    pub(crate) timestamp: Option<&'a TimestampHint>,
    pub(crate) qos: Option<QosLevel>,
    pub(crate) reliability: Reliability,
    /// Whether the payload is a buffer of shared memory its keeper holds apart.
    pub(crate) shared: bool,
}

/// What a header says.
#[derive(Debug, PartialEq)]
pub(crate) struct SampleHead {
    pub(crate) kind: SampleKind,
    pub(crate) payload: usize,
    pub(crate) attachment: Option<usize>,
    pub(crate) encoding: Option<u32>,
    pub(crate) schema: Option<usize>,
    pub(crate) source_info: Option<SourceInfo>,
    pub(crate) timestamp: Option<TimestampHint>,
    pub(crate) qos: Option<QosLevel>,
    pub(crate) reliability: Reliability,
    pub(crate) shared: bool,
}

/// The word at `at` of `head`.
fn get_u32(head: &Head, at: usize) -> u32 {
    head.get(at..)
        .and_then(<[u8]>::first_chunk::<4>)
        .map_or(0, |word| u32::from_ne_bytes(*word))
}

/// Write `value` as the word at `at` of `head`.
fn set_u32(head: &mut Head, at: usize, value: u32) {
    if let Some(word) = head.get_mut(at..).and_then(<[u8]>::first_chunk_mut::<4>) {
        *word = value.to_ne_bytes();
    }
}

/// The double word at `at` of `head`.
pub(crate) fn get_u64(head: &Head, at: usize) -> u64 {
    head.get(at..)
        .and_then(<[u8]>::first_chunk::<8>)
        .map_or(0, |word| u64::from_ne_bytes(*word))
}

/// The word `n` as a header keeps a length, which a kept length always fits.
fn word(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// The identity whose length lies at `len_at` and whose slot at `at`, read inside its slot.
fn zid(head: &Head, len_at: usize, at: usize) -> &[u8] {
    let len = head.get(len_at).map_or(0, |len| usize::from(*len));
    head.get(at..)
        .and_then(|slot| slot.get(..len.min(ZID_BYTES)))
        .unwrap_or_default()
}

/// Write the identity `zid` at its slot `at`, its length at `len_at`, cut to its slot.
fn set_zid(head: &mut Head, len_at: usize, at: usize, zid: &[u8]) {
    let zid = zid.get(..zid.len().min(ZID_BYTES)).unwrap_or_default();
    if let Some(slot) = head
        .get_mut(at..)
        .and_then(|slot| slot.get_mut(..zid.len()))
    {
        slot.copy_from_slice(zid);
    }
    if let Some(len) = head.get_mut(len_at) {
        *len = zid.len() as u8;
    }
}

/// Write the header `of` says at `head`.
// Out of line: a cache's kept sample and a subscriber's held-back record are written through this
// one body.
#[inline(never)]
pub(crate) fn write_head(head: &mut Head, of: &HeadIn<'_>) {
    let mut flags = 0;
    if matches!(of.kind, SampleKind::Del) {
        flags |= F_DEL;
    }
    if of.source_info.is_some() {
        flags |= F_SOURCE;
    }
    if of.encoding.is_some() {
        flags |= F_ENCODING;
    }
    if of.schema.is_some() {
        flags |= F_SCHEMA;
    }
    if of.attachment.is_some() {
        flags |= F_ATTACHMENT;
    }
    if of.shared {
        flags |= F_SHARED;
    }
    if of.timestamp.is_some() {
        flags |= F_STAMPED;
    }
    if of.qos.is_some() {
        flags |= F_QOS;
    }
    if matches!(of.reliability, Reliability::BestEffort) {
        flags |= F_BEST_EFFORT;
    }
    set_u32(head, FLAGS, flags);
    set_u32(head, PAYLOAD, word(of.payload));
    set_u32(head, ATTACHMENT, word(of.attachment.unwrap_or(0)));
    set_u32(head, ENCODING, of.encoding.unwrap_or(0));
    set_u32(head, SCHEMA, word(of.schema.unwrap_or(0)));
    set_u32(head, EID, of.source_info.map_or(0, |si| si.eid));
    set_u32(head, SN, of.source_info.map_or(0, |si| si.sn));
    if let Some(time) = head.get_mut(TIME..).and_then(<[u8]>::first_chunk_mut::<8>) {
        *time = of.timestamp.map_or(0, |ts| ts.time).to_ne_bytes();
    }
    set_zid(
        head,
        TS_ZID_LEN,
        TS_ZID,
        of.timestamp.map_or(&[][..], TimestampHint::zid_prefix),
    );
    set_zid(
        head,
        SI_ZID_LEN,
        SI_ZID,
        of.source_info.map_or(&[][..], SourceInfo::zid_prefix),
    );
    if let Some(qos) = head.get_mut(QOS) {
        *qos = of.qos.map_or(0, |qos| qos.raw);
    }
}

/// What the header at `head` says.
// Out of line: a cache's answer and a subscriber's hand-on read a kept sample through this one
// body.
#[inline(never)]
pub(crate) fn read_head(head: &Head) -> SampleHead {
    let flags = get_u32(head, FLAGS);
    let has = |flag: u32| flags & flag != 0;
    SampleHead {
        kind: if has(F_DEL) {
            SampleKind::Del
        } else {
            SampleKind::Put
        },
        payload: get_u32(head, PAYLOAD) as usize,
        attachment: has(F_ATTACHMENT).then(|| get_u32(head, ATTACHMENT) as usize),
        encoding: has(F_ENCODING).then(|| get_u32(head, ENCODING)),
        schema: has(F_SCHEMA).then(|| get_u32(head, SCHEMA) as usize),
        source_info: has(F_SOURCE).then(|| {
            SourceInfo::new(
                zid(head, SI_ZID_LEN, SI_ZID),
                get_u32(head, EID),
                get_u32(head, SN),
            )
        }),
        timestamp: if has(F_STAMPED) {
            TimestampHint::new(get_u64(head, TIME), zid(head, TS_ZID_LEN, TS_ZID))
        } else {
            None
        },
        qos: has(F_QOS).then(|| QosLevel::from_raw(head.get(QOS).copied().unwrap_or(0))),
        reliability: if has(F_BEST_EFFORT) {
            Reliability::BestEffort
        } else {
            Reliability::Reliable
        },
        shared: has(F_SHARED),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A header written with every field is read back field for field, and one with none reads
    /// as a Put of no stamps, encoding, schema or attachment, reliable, of no QoS. Turned red by a
    /// field written at one offset and read at another, a flag that selects another field, or an
    /// absent field read as present.
    #[test]
    fn a_header_is_read_back_as_it_was_written() {
        let source = SourceInfo::new(&[7; 16], 3, 41);
        let stamp = TimestampHint::new(0x1122_3344_5566_7788, &[9, 8, 7]).expect("a zid");
        let qos = QosLevel::from_raw(0x2d);
        let mut head = [0u8; HEAD_BYTES];
        write_head(
            &mut head,
            &HeadIn {
                kind: SampleKind::Del,
                payload: 300,
                attachment: Some(12),
                encoding: Some(0x0B),
                schema: Some(4),
                source_info: Some(&source),
                timestamp: Some(&stamp),
                qos: Some(qos),
                reliability: Reliability::BestEffort,
                shared: true,
            },
        );
        let read = read_head(&head);
        assert_eq!(
            read,
            SampleHead {
                kind: SampleKind::Del,
                payload: 300,
                attachment: Some(12),
                encoding: Some(0x0B),
                schema: Some(4),
                source_info: Some(source),
                timestamp: Some(stamp),
                qos: Some(qos),
                reliability: Reliability::BestEffort,
                shared: true,
            }
        );

        let mut bare = [0xffu8; HEAD_BYTES];
        write_head(
            &mut bare,
            &HeadIn {
                kind: SampleKind::Put,
                payload: 5,
                attachment: None,
                encoding: None,
                schema: None,
                source_info: None,
                timestamp: None,
                qos: None,
                reliability: Reliability::Reliable,
                shared: false,
            },
        );
        assert_eq!(
            read_head(&bare),
            SampleHead {
                kind: SampleKind::Put,
                payload: 5,
                attachment: None,
                encoding: None,
                schema: None,
                source_info: None,
                timestamp: None,
                qos: None,
                reliability: Reliability::Reliable,
                shared: false,
            }
        );
    }

    /// An identity length past its slot reads only the slot: a header of any bytes reads nothing
    /// past itself. Turned red by an identity read at the length the header says.
    #[test]
    fn an_identity_is_read_inside_its_slot_whatever_length_is_written() {
        let mut head = [0xffu8; HEAD_BYTES];
        set_u32(&mut head, FLAGS, F_SOURCE | F_STAMPED);
        let read = read_head(&head);
        assert_eq!(
            read.source_info.map(|si| si.zid_prefix().len()),
            Some(ZID_BYTES)
        );
        assert_eq!(read.payload, u32::MAX as usize);
    }
}
