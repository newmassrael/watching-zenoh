// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A delivery lane that holds the bytes of what waits in it: what a host with a heap puts between
//! the receive path and the consumer that runs one subscription's callback off it.
//!
//! [`DeliveryLane`] keeps the counts and says where a sample's bytes go; this keeps the bytes. A
//! received sample is a view over a link's receive buffer, and a reference that outlived the call
//! would hold one of the link's receive slots, so the sink copies the key, the payload, the
//! attachment and the encoding schema into one byte area and keeps the fixed fields beside it: the
//! receive buffer is free the moment the sink returns. The consumer copies the head out
//! ([`CopiedLane::take_head`]) into a buffer of its own and runs the callback with no lock held,
//! because the callback may publish to a key its own subscription matches, which comes back to the
//! sink.
//!
//! The lane holds no lock, wakes nobody and starts nothing: the host wraps it in its own lock and
//! wakes its own consumer (a task of one runtime, a thread of another), so every host admits,
//! holds, refuses and takes out by the one set of rules.
//!
//! A full lane answers as the subscription's [`SubscriberOverload`] says. `reject` refuses the
//! sample; `keep-latest` takes out the newest samples queued behind the head until it fits;
//! `block` holds a copy outside the lane, and every sample after it so that none overtakes it,
//! until the host's drain admits them ([`CopiedLane::admit_held`]). A sample longer than the whole
//! lane is refused under every answer: waiting for room for it would never end. A sample refused or
//! taken out is counted by how it was sent ([`Overload::of`]).

use alloc::collections::VecDeque;
use alloc::vec;
use alloc::vec::Vec;

use super::{DeliveryLane, Next, Overload, Refusal, Stats};
use crate::caps;
use crate::limits::SessionLimits;
use crate::policy::SubscriberOverload;
use crate::reliability::Reliability;
use crate::sample::{QosLevel, SourceInfo, TimestampHint};
use crate::sample_kind::SampleKind;
use crate::sink::SampleRef;

/// The bookkeeping of one lane: as many event slots as the build sizes, of which it admits the
/// `DELIVERY_LANE_EVENTS` the limits it is built with state.
type Lane = DeliveryLane<{ caps::DELIVERY_LANE_EVENTS }>;

/// What a lane keeps of a sample besides its bytes: the lengths that cut the bytes back into their
/// four parts, and the fields of the view that are not bytes. Read back through [`LaneSample`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SampleMeta {
    key: usize,
    payload: usize,
    attachment: Option<usize>,
    schema: Option<usize>,
    kind: SampleKind,
    reliability: Reliability,
    qos: Option<QosLevel>,
    timestamp: Option<TimestampHint>,
    encoding_id: Option<u32>,
    source_info: Option<SourceInfo>,
}

/// A sample the lane had no room for under `block`: its four parts in one buffer, cut by the lengths
/// in its record, waiting outside the lane for the host's drain to admit it.
struct Held {
    bytes: Vec<u8>,
    meta: SampleMeta,
}

/// A view's parts and what is not bytes, taken once, so the direct path and the held one write the
/// same thing.
struct Captured<'a> {
    slices: [Option<&'a [u8]>; 4],
    total: usize,
    meta: SampleMeta,
}

impl<'a> Captured<'a> {
    fn of(record: &SampleRef<'a>) -> Self {
        let key = record.keyexpr.as_bytes();
        let schema = record.encoding.and_then(|(_, schema)| schema);
        let slices = [Some(key), Some(record.payload), record.attachment, schema];
        Self {
            total: slices.iter().flatten().map(|part| part.len()).sum(),
            meta: SampleMeta {
                key: key.len(),
                payload: record.payload.len(),
                attachment: record.attachment.map(<[u8]>::len),
                schema: schema.map(<[u8]>::len),
                kind: record.kind,
                reliability: record.reliability,
                qos: record.qos,
                timestamp: record
                    .timestamp
                    .and_then(|(time, id)| TimestampHint::new(time, id)),
                encoding_id: record.encoding.map(|(packed_id, _)| packed_id),
                source_info: record.source_info.cloned(),
            },
            slices,
        }
    }

    /// The sample in one buffer, to hold it outside the lane.
    fn held(self) -> Held {
        let mut bytes = Vec::with_capacity(self.total);
        for part in self.slices.into_iter().flatten() {
            bytes.extend_from_slice(part);
        }
        Held {
            bytes,
            meta: self.meta,
        }
    }
}

/// What the lane did with a sample it was handed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admission {
    /// It is in the lane: the host wakes its consumer.
    Admitted,
    /// It waits outside the lane under `block`, for the host's drain to admit it.
    Held,
    /// It was refused, and counted.
    Refused,
}

/// A snapshot of a lane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CopiedStats {
    /// What waits, against what bound, and what was refused by reason.
    pub lane: Stats,
    /// Samples held outside the lane under `block`, waiting for room: delayed and not lost.
    pub held: usize,
    /// Samples sent best-effort that the lane refused or took out: lost, as that reliability
    /// allows.
    pub dropped_best_effort: usize,
    /// Samples sent RELIABLY that the lane refused or took out: lost although the sender asked for
    /// more, so an overload a deployment wants to see.
    pub dropped_reliable: usize,
}

/// One subscription's lane and the bytes of what waits in it.
pub struct CopiedLane {
    lane: Lane,
    /// The bytes of the waiting samples, the lane's ring.
    area: Vec<u8>,
    /// The record of each waiting sample, at the event slot the lane gave it.
    meta: Vec<Option<SampleMeta>>,
    /// Samples held for room under `block`, oldest first.
    held: VecDeque<Held>,
    dropped_best_effort: usize,
    dropped_reliable: usize,
}

impl CopiedLane {
    /// A lane held to the delivery-lane limits of `limits`, the snapshot of the session (or of the
    /// sessions) that feed it.
    pub fn new(limits: &SessionLimits) -> Self {
        let lane = Lane::with_limits(limits);
        let bytes = lane.stats().byte_capacity;
        Self {
            lane,
            area: vec![0; bytes],
            meta: (0..Lane::SLOTS).map(|_| None).collect(),
            held: VecDeque::new(),
            dropped_best_effort: 0,
            dropped_reliable: 0,
        }
    }

    /// Copy `view` in, hold it, or refuse and count it, as `overload` answers a full lane.
    pub fn admit(&mut self, view: &SampleRef<'_>, overload: SubscriberOverload) -> Admission {
        let captured = Captured::of(view);
        let reliability = captured.meta.reliability;
        if overload == SubscriberOverload::Block && self.lane.can_ever_fit(captured.total) {
            let no_room = matches!(
                self.lane.fits(captured.total),
                Err(Refusal::EventsFull | Refusal::BytesFull)
            );
            if no_room || !self.held.is_empty() {
                self.held.push_back(captured.held());
                return Admission::Held;
            }
        }
        if overload == SubscriberOverload::KeepLatest {
            self.make_room(captured.total);
        }
        match self.write(captured.slices, captured.total, captured.meta) {
            Ok(()) => Admission::Admitted,
            Err(_) => {
                self.lose(reliability);
                Admission::Refused
            }
        }
    }

    /// Admit the held samples that now fit, in order, up to the first that does not. Returns
    /// whether one was admitted, for the host to wake its consumer.
    pub fn admit_held(&mut self) -> bool {
        let mut admitted = false;
        while let Some(front) = self.held.front() {
            if self.lane.fits(front.bytes.len()).is_err() {
                break;
            }
            let Some(held) = self.held.pop_front() else {
                break;
            };
            let reliability = held.meta.reliability;
            match self.write_held(held) {
                Ok(()) => admitted = true,
                Err(_) => self.lose(reliability),
            }
        }
        admitted
    }

    /// Whether a sample waits outside the lane for room.
    pub fn holds(&self) -> bool {
        !self.held.is_empty()
    }

    /// The lane is stopping and its drain gives up: what is held is lost, and counted.
    pub fn lose_held(&mut self) {
        while let Some(held) = self.held.pop_front() {
            self.lose(held.meta.reliability);
        }
    }

    /// The sample at the head of the lane, copied out into `scratch`, and its record: `None` when
    /// no published sample is at the head. The head keeps its charges until [`Self::complete`].
    pub fn take_head(&mut self, scratch: &mut Vec<u8>) -> Option<SampleMeta> {
        let Next::Ready(head) = self.lane.front() else {
            return None;
        };
        scratch.clear();
        let end = head.offset.checked_add(head.bytes)?;
        scratch.extend_from_slice(self.area.get(head.offset..end)?);
        self.meta.get_mut(head.index)?.take()
    }

    /// The callback for the head sample has run: its charges come back.
    pub fn complete(&mut self) {
        let _ = self.lane.complete();
    }

    /// Admit nothing more.
    pub fn stop(&mut self) {
        self.lane.stop();
    }

    /// Whether the lane is stopping or stopped.
    pub fn is_stopping(&self) -> bool {
        self.lane.is_stopping()
    }

    /// Whether the lane is stopped: told to stop, with nothing it admitted still waiting.
    pub fn is_stopped(&self) -> bool {
        self.lane.is_stopped()
    }

    /// A snapshot of the lane.
    pub fn stats(&self) -> CopiedStats {
        CopiedStats {
            lane: self.lane.stats(),
            held: self.held.len(),
            dropped_best_effort: self.dropped_best_effort,
            dropped_reliable: self.dropped_reliable,
        }
    }

    /// Write a sample into the lane, or say why it was refused. The parts are cut by `meta`.
    fn write(
        &mut self,
        parts: [Option<&[u8]>; 4],
        total: usize,
        meta: SampleMeta,
    ) -> Result<(), Refusal> {
        let reservation = self.lane.reserve(total)?;
        let index = reservation.index();
        // The reservation is the lane's word that the bytes from its offset and its event slot are
        // this sample's; one the area or the records do not hold is given back, the sample refused.
        if !self.copy_in(reservation.offset(), parts) || self.meta.get(index).is_none() {
            self.lane.cancel(reservation);
            return Err(Refusal::BytesFull);
        }
        self.set_meta(index, Some(meta));
        // One callback: the lane is one subscription's. A refusal here can only be the callback
        // budget, which the event bound reaches first unless a snapshot states it lower.
        if let Err(why) = self.lane.publish(reservation, 1) {
            self.set_meta(index, None);
            return Err(why);
        }
        Ok(())
    }

    /// Copy `parts` one after another into the area from `at`: `false`, with what fitted
    /// written, when they run past the area.
    fn copy_in(&mut self, mut at: usize, parts: [Option<&[u8]>; 4]) -> bool {
        for part in parts.into_iter().flatten() {
            let Some(end) = at.checked_add(part.len()) else {
                return false;
            };
            let Some(place) = self.area.get_mut(at..end) else {
                return false;
            };
            place.copy_from_slice(part);
            at = end;
        }
        true
    }

    /// The record of the event slot `index`, which the lane's reservation named.
    fn set_meta(&mut self, index: usize, meta: Option<SampleMeta>) {
        if let Some(slot) = self.meta.get_mut(index) {
            *slot = meta;
        }
    }

    /// Write a held sample, which `fits` said the lane has room for.
    fn write_held(&mut self, held: Held) -> Result<(), Refusal> {
        let Held { bytes, meta } = held;
        let total = bytes.len();
        let parts = parts_of(&bytes, &meta);
        self.write(
            [
                Some(parts.key),
                Some(parts.payload),
                parts.attachment,
                parts.schema,
            ],
            total,
            meta,
        )
    }

    /// Make room for a sample of `bytes` bytes by taking out the newest samples already queued.
    /// Each one taken out is lost and counted by how it was sent. It stops when the sample fits, or
    /// when what is left is the head, which the consumer may be running. A sample that could never
    /// fit takes nothing out: it is refused whatever the lane holds.
    fn make_room(&mut self, bytes: usize) {
        if !self.lane.can_ever_fit(bytes) {
            return;
        }
        while matches!(
            self.lane.fits(bytes),
            Err(Refusal::EventsFull | Refusal::BytesFull)
        ) {
            let Some(index) = self.lane.evict_latest() else {
                return;
            };
            if let Some(taken) = self.meta.get_mut(index).and_then(Option::take) {
                self.lose(taken.reliability);
            }
        }
    }

    /// A sample was lost to the lane: count it by how it was sent.
    fn lose(&mut self, reliability: Reliability) {
        match Overload::of(reliability) {
            Overload::Drop => self.dropped_best_effort = self.dropped_best_effort.saturating_add(1),
            Overload::LocalResourceLimit => {
                self.dropped_reliable = self.dropped_reliable.saturating_add(1)
            }
        }
    }
}

/// A sample's bytes cut back into its four parts.
struct Parts<'a> {
    key: &'a [u8],
    payload: &'a [u8],
    attachment: Option<&'a [u8]>,
    schema: Option<&'a [u8]>,
}

fn parts_of<'a>(bytes: &'a [u8], meta: &SampleMeta) -> Parts<'a> {
    let (key, rest) = bytes.split_at(meta.key);
    let (payload, rest) = rest.split_at(meta.payload);
    let (attachment, rest) = match meta.attachment {
        Some(len) => {
            let (attachment, rest) = rest.split_at(len);
            (Some(attachment), rest)
        }
        None => (None, rest),
    };
    Parts {
        key,
        payload,
        attachment,
        schema: meta.schema.and_then(|len| rest.get(..len)),
    }
}

/// The sample a consumer hands its callback: the copy the lane held, cut back into its parts.
pub struct LaneSample<'a> {
    key: &'a str,
    parts: Parts<'a>,
    meta: &'a SampleMeta,
}

impl<'a> LaneSample<'a> {
    /// The sample `bytes` holds, as [`CopiedLane::take_head`] copied it out with `meta`.
    pub fn of(bytes: &'a [u8], meta: &'a SampleMeta) -> Self {
        let parts = parts_of(bytes, meta);
        Self {
            // The bytes were a `&str` when they went in, so they are text.
            key: core::str::from_utf8(parts.key).unwrap_or(""),
            parts,
            meta,
        }
    }

    /// The sample as the record a callback is handed, every part read where the copy holds it.
    pub fn record(&self) -> SampleRef<'_> {
        SampleRef {
            qos: self.meta.qos,
            attachment: self.parts.attachment,
            timestamp: self
                .meta
                .timestamp
                .as_ref()
                .map(|hint| (hint.time, hint.zid.as_slice())),
            encoding: self
                .meta
                .encoding_id
                .map(|packed_id| (packed_id, self.parts.schema)),
            source_info: self.meta.source_info.as_ref(),
            ..SampleRef::new(
                self.key,
                self.parts.payload,
                self.meta.kind,
                self.meta.reliability,
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a lane holds under the build's limits: a sample in each of its admitted slots.
    fn events() -> usize {
        CopiedLane::new(&SessionLimits::defaults())
            .stats()
            .lane
            .event_capacity
    }

    /// A sample on key `k` whose payload is `n`, little-endian, sent as `reliability`.
    fn admit_n(
        lane: &mut CopiedLane,
        n: u16,
        reliability: Reliability,
        overload: SubscriberOverload,
    ) -> Admission {
        let payload = n.to_le_bytes();
        lane.admit(
            &SampleRef::new("k", &payload, SampleKind::Put, reliability),
            overload,
        )
    }

    /// The payload number of the head, taken out and completed.
    fn deliver(lane: &mut CopiedLane) -> Option<u16> {
        let mut scratch = Vec::new();
        let meta = lane.take_head(&mut scratch)?;
        let sample = LaneSample::of(&scratch, &meta);
        let payload = sample.record().payload;
        let n = u16::from_le_bytes([payload[0], payload[1]]);
        lane.complete();
        Some(n)
    }

    /// Parts that run past the byte area are not written past it: the copy says so, and the lane
    /// gives its reservation back rather than panic. Turned red by a copy that slices past the area
    /// or adds past the address space.
    #[test]
    fn a_copy_past_the_area_says_so() {
        let mut lane = CopiedLane::new(&SessionLimits::defaults());
        let end = lane.area.len();
        assert!(lane.copy_in(end - 2, [Some(&b"ab"[..]), None, None, None]));
        assert_eq!(&lane.area[end - 2..], b"ab");
        assert!(!lane.copy_in(end - 2, [Some(&b"ab"[..]), Some(&b"c"[..]), None, None]));
        assert!(!lane.copy_in(usize::MAX, [Some(&b"a"[..]), None, None, None]));
        assert!(lane.copy_in(end, [None, Some(&b""[..]), None, None]));
    }

    /// A sample goes into the lane with every part it holds and comes out of it the same: the key,
    /// the payload, the attachment, the encoding with its schema, the timestamp, the source and the
    /// fixed parts. Turned red by a part cut at the wrong length or a field left behind.
    #[test]
    fn a_sample_comes_back_with_every_part_it_went_in_with() {
        let source = SourceInfo::new(&[0x33; 4], 5, 6);
        let sample = SampleRef {
            qos: Some(QosLevel::DEFAULT),
            attachment: Some(&b"meta"[..]),
            timestamp: Some((0x1234, &[0x11, 0x22][..])),
            encoding: Some((7, Some(&b"schema"[..]))),
            source_info: Some(&source),
            ..SampleRef::new("demo/k", b"value", SampleKind::Put, Reliability::Reliable)
        };
        let mut lane = CopiedLane::new(&SessionLimits::defaults());
        assert_eq!(
            lane.admit(&sample, SubscriberOverload::Reject),
            Admission::Admitted
        );
        let mut scratch = Vec::new();
        let meta = lane.take_head(&mut scratch).expect("the head is published");
        let back = LaneSample::of(&scratch, &meta);
        let record = back.record();

        assert_eq!(record.keyexpr, "demo/k");
        assert_eq!(record.payload, b"value");
        assert_eq!(record.attachment, Some(&b"meta"[..]));
        assert_eq!(record.encoding, Some((7, Some(&b"schema"[..]))));
        assert_eq!(record.timestamp, Some((0x1234, &[0x11, 0x22][..])));
        assert_eq!(record.source_info, Some(&source));
        assert_eq!(record.kind, SampleKind::Put);
        assert_eq!(record.reliability, Reliability::Reliable);
        assert_eq!(record.qos, Some(QosLevel::DEFAULT));
    }

    /// A Del with nothing but its key, and an encoding with no schema, go in and come out as they
    /// were: no part is made up where none was. Turned red by a schema or attachment read out of
    /// the bytes that follow.
    #[test]
    fn a_sample_with_no_optional_part_comes_back_with_none() {
        let mut lane = CopiedLane::new(&SessionLimits::defaults());
        let del = SampleRef::new("demo/k", b"", SampleKind::Del, Reliability::BestEffort);
        let schemaless = SampleRef {
            encoding: Some((9, None)),
            ..SampleRef::new("demo/k", b"v", SampleKind::Put, Reliability::BestEffort)
        };
        lane.admit(&del, SubscriberOverload::Reject);
        lane.admit(&schemaless, SubscriberOverload::Reject);

        let mut scratch = Vec::new();
        let meta = lane.take_head(&mut scratch).expect("the Del");
        let back = LaneSample::of(&scratch, &meta);
        let record = back.record();
        assert_eq!(record.kind, SampleKind::Del);
        assert!(record.payload.is_empty());
        assert_eq!(record.attachment, None);
        assert_eq!(record.encoding, None);
        assert_eq!(record.timestamp, None);
        assert_eq!(record.source_info, None);
        lane.complete();

        let meta = lane.take_head(&mut scratch).expect("the Put");
        let back = LaneSample::of(&scratch, &meta);
        let record = back.record();
        assert_eq!(record.encoding, Some((9, None)));
        assert_eq!(record.payload, b"v");
    }

    /// Under `reject`, a full lane refuses the next sample by reason and counts it by how it was
    /// sent, and delivers what it holds in order. Turned red by a refusal counted under the other
    /// reliability, or one that takes a queued sample's place.
    #[test]
    fn under_reject_a_full_lane_refuses_and_counts_by_reliability() {
        let events = events();
        let mut lane = CopiedLane::new(&SessionLimits::defaults());
        for n in 0..events as u16 {
            assert_eq!(
                admit_n(
                    &mut lane,
                    n,
                    Reliability::Reliable,
                    SubscriberOverload::Reject
                ),
                Admission::Admitted
            );
        }
        let refused = [
            admit_n(
                &mut lane,
                900,
                Reliability::Reliable,
                SubscriberOverload::Reject,
            ),
            admit_n(
                &mut lane,
                901,
                Reliability::BestEffort,
                SubscriberOverload::Reject,
            ),
        ];
        assert_eq!(refused, [Admission::Refused, Admission::Refused]);
        let stats = lane.stats();
        assert_eq!(stats.lane.refused.events_full, 2);
        assert_eq!((stats.dropped_reliable, stats.dropped_best_effort), (1, 1));
        let order: Vec<u16> = core::iter::from_fn(|| deliver(&mut lane)).collect();
        let expected: Vec<u16> = (0..events as u16).collect();
        assert_eq!(order, expected);
    }

    /// Under `keep-latest`, each sample past a full lane takes out the newest one queued, never the
    /// head, so the last sample admitted is the last delivered. Turned red by an eviction of the
    /// head or of the oldest.
    #[test]
    fn under_keep_latest_the_last_sample_admitted_is_the_last_delivered() {
        let events = events();
        let mut lane = CopiedLane::new(&SessionLimits::defaults());
        let extra = 3u16;
        let last = events as u16 + extra - 1;
        for n in 0..=last {
            assert_eq!(
                admit_n(
                    &mut lane,
                    n,
                    Reliability::Reliable,
                    SubscriberOverload::KeepLatest
                ),
                Admission::Admitted
            );
        }
        let stats = lane.stats();
        assert_eq!(stats.lane.evicted, usize::from(extra));
        assert_eq!(stats.lane.refused.total, 0);
        assert_eq!(stats.dropped_reliable, usize::from(extra));
        let order: Vec<u16> = core::iter::from_fn(|| deliver(&mut lane)).collect();
        assert_eq!(order.len(), events);
        assert_eq!(order.first(), Some(&0));
        assert_eq!(order.last(), Some(&last));
    }

    /// Under `block`, a sample with no room is held, and so is every one after it even when there
    /// is room, until the drain admits them in order; nothing is lost. Turned red by a held sample
    /// overtaken, or one admitted that does not fit.
    #[test]
    fn under_block_a_sample_with_no_room_waits_and_nothing_overtakes_it() {
        let events = events();
        let mut lane = CopiedLane::new(&SessionLimits::defaults());
        for n in 0..events as u16 {
            admit_n(
                &mut lane,
                n,
                Reliability::Reliable,
                SubscriberOverload::Block,
            );
        }
        let held = [
            admit_n(
                &mut lane,
                100,
                Reliability::Reliable,
                SubscriberOverload::Block,
            ),
            admit_n(
                &mut lane,
                101,
                Reliability::Reliable,
                SubscriberOverload::Block,
            ),
        ];
        assert_eq!(held, [Admission::Held, Admission::Held]);
        assert!(lane.holds());
        assert!(!lane.admit_held(), "no room yet");

        assert_eq!(deliver(&mut lane), Some(0));
        assert!(lane.admit_held(), "one slot came back");
        assert_eq!(lane.stats().held, 1, "the second waits behind the first");
        assert_eq!(
            admit_n(
                &mut lane,
                102,
                Reliability::Reliable,
                SubscriberOverload::Block
            ),
            Admission::Held,
            "a sample behind a held one is held"
        );
        let stats = lane.stats();
        assert_eq!((stats.dropped_reliable, stats.lane.refused.total), (0, 0));

        lane.stop();
        lane.lose_held();
        assert!(!lane.holds());
        assert_eq!(
            lane.stats().dropped_reliable,
            2,
            "what was held is lost when it stops"
        );
    }

    /// A sample longer than the whole byte area is refused under `block` too: it would wait for
    /// ever. Turned red by a sample held that can never be admitted.
    #[test]
    fn under_block_a_sample_that_can_never_fit_is_refused() {
        let mut lane = CopiedLane::new(&SessionLimits::defaults());
        let long = vec![0u8; lane.stats().lane.byte_capacity + 1];
        let sample = SampleRef::new("k", &long, SampleKind::Put, Reliability::Reliable);
        assert_eq!(
            lane.admit(&sample, SubscriberOverload::Block),
            Admission::Refused
        );
        assert!(!lane.holds());
        assert_eq!(lane.stats().lane.refused.bytes_full, 1);
        assert_eq!(lane.stats().dropped_reliable, 1);
    }

    /// A stopped lane refuses what it is handed as stopping, and is stopped once what it admitted
    /// has been delivered. Turned red by a sample admitted after the stop.
    #[test]
    fn a_stopping_lane_refuses_and_is_stopped_once_it_is_empty() {
        let mut lane = CopiedLane::new(&SessionLimits::defaults());
        admit_n(
            &mut lane,
            1,
            Reliability::BestEffort,
            SubscriberOverload::Reject,
        );
        lane.stop();
        assert!(lane.is_stopping());
        assert!(!lane.is_stopped(), "a sample still waits");
        assert_eq!(
            admit_n(
                &mut lane,
                2,
                Reliability::BestEffort,
                SubscriberOverload::Reject
            ),
            Admission::Refused
        );
        assert_eq!(lane.stats().lane.refused.stopping, 1);
        assert_eq!(deliver(&mut lane), Some(1));
        assert!(lane.is_stopped());
    }
}
