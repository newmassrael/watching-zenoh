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
use alloc::vec::Vec;
use core::mem::MaybeUninit;
use core::num::NonZeroUsize;
use core::ptr::addr_of_mut;

use super::{DeliveryLane, Next, Overload, Refusal, Stats};
use crate::caps;
use crate::limits::SessionLimits;
use crate::policy::SubscriberOverload;
use crate::reliability::Reliability;
use crate::sample::{QosLevel, SourceInfo, SourceRef, TimestampHint};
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
    /// One more than its bytes, as the schema's.
    attachment: Option<NonZeroUsize>,
    schema: Option<NonZeroUsize>,
    kind: SampleKind,
    reliability: Reliability,
    qos: Option<QosLevel>,
    timestamp: Option<TimestampHint>,
    encoding_id: Option<u32>,
    source_info: Option<SourceInfo>,
    #[cfg(feature = "pubsub-ts-stack")]
    routed: bool,
    #[cfg(feature = "pubsub-ts-stack")]
    ts_stack: Option<crate::ts_stack::TsStack>,
    #[cfg(feature = "link-peer")]
    link_peer: Option<crate::session_zid::SessionZid>,
    #[cfg(feature = "link-peer")]
    untold_link: u32,
}

/// A sample the lane had no room for under `block`: its four parts in one buffer, cut by the lengths
/// in its record, and what the host keeps beside it, waiting outside the lane for the host's drain
/// to admit it.
struct Held<X> {
    bytes: Vec<u8>,
    meta: SampleMeta,
    extra: X,
}

/// What the lane keeps of a waiting sample beside its bytes: its record, and what the host keeps
/// beside it.
struct Kept<X> {
    meta: SampleMeta,
    extra: X,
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
                attachment: record.attachment.map(past),
                schema: schema.map(past),
                kind: record.kind,
                reliability: record.reliability,
                qos: record.qos,
                timestamp: record
                    .timestamp
                    .and_then(|(time, id)| TimestampHint::new(time, id)),
                encoding_id: record.encoding.map(|(packed_id, _)| packed_id),
                source_info: record.source_info.map(SourceRef::to_info),
                #[cfg(feature = "pubsub-ts-stack")]
                routed: record.routed,
                #[cfg(feature = "pubsub-ts-stack")]
                ts_stack: record.ts_stack.cloned(),
                #[cfg(feature = "link-peer")]
                link_peer: record.link_peer,
                #[cfg(feature = "link-peer")]
                untold_link: record.untold_link,
            },
            slices,
        }
    }

    /// The sample in one buffer, with what the host keeps beside it, to hold it outside the lane.
    fn held<X>(self, extra: X) -> Held<X> {
        let mut bytes = Vec::with_capacity(self.total);
        for part in self.slices.into_iter().flatten() {
            bytes.extend_from_slice(part);
        }
        Held {
            bytes,
            meta: self.meta,
            extra,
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

/// What a lane keeps its samples in: its byte area, and the record of each event slot.
type Room<X> = (Vec<u8>, Vec<Option<Kept<X>>>);

/// One lane and the bytes of what waits in it: one subscription's, or, with what a host keeps
/// beside each sample (`X`), the lane of every sample a set of links delivers.
pub struct CopiedLane<X = ()> {
    lane: Lane,
    /// The bytes of the waiting samples, the lane's ring.
    area: Vec<u8>,
    /// The record of each waiting sample, at the event slot the lane gave it.
    meta: Vec<Option<Kept<X>>>,
    /// Samples held for room under `block`, oldest first.
    held: VecDeque<Held<X>>,
    /// Under `block`, a sample larger than the area waits too, taken out alone
    /// ([`Self::take_alone_with`]) rather than refused: the lane of a set of links, which loses
    /// nothing.
    whole: bool,
    dropped_best_effort: usize,
    dropped_reliable: usize,
}

impl CopiedLane {
    /// A lane held to the delivery-lane limits of `limits`, the snapshot of the session (or of the
    /// sessions) that feed it: every byte it will ever hold is taken here. `None` when the heap
    /// has no room for them.
    pub fn try_new(limits: &SessionLimits) -> Option<Self> {
        let room = Self::room(limits.delivery_lane_bytes())?;
        let mut slot = MaybeUninit::uninit();
        Self::made_in(&mut slot, || Lane::with_limits(limits), room, false);
        // SAFETY: `made_in` wrote the lane whole in `slot`.
        Some(unsafe { slot.assume_init() })
    }

    /// Copy `view` in, hold it, or refuse and count it, as `overload` answers a full lane.
    pub fn admit(&mut self, view: &SampleRef<'_>, overload: SubscriberOverload) -> Admission {
        self.admit_with(view, overload, ())
    }

    /// The sample at the head of the lane, copied out into `scratch`, and its record: `None` when
    /// no published sample is at the head. The head keeps its charges until [`Self::complete`].
    pub fn take_head(&mut self, scratch: &mut Vec<u8>) -> Option<SampleMeta> {
        self.take_head_with(scratch).map(|(meta, ())| meta)
    }
}

/// What the statement of a lane of a set of links bounds it by: its byte area, and, each in place
/// of the session's delivery-lane limit of the same name where it states one, the samples that wait
/// at once and the callbacks they owe at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LaneBounds {
    /// The bytes of the area.
    pub bytes: NonZeroUsize,
    /// The most samples waiting at once, never more than the lane's event slots; `None` is the
    /// session's `DELIVERY_LANE_EVENTS`.
    pub events: Option<NonZeroUsize>,
    /// The most callbacks owed at once; `None` is the session's `DELIVERY_LANE_CALLBACKS`.
    pub callbacks: Option<NonZeroUsize>,
}

impl<X> CopiedLane<X> {
    /// The lane of a set of links made in `slot`, where its owner keeps it, and lent: its bounds
    /// those its statement names (`bounds`), held to the delivery-lane limits of `limits` it
    /// leaves unstated, that under `block` loses nothing, a sample larger than the area waiting
    /// outside it as one that finds no room does. `None`, with nothing written, when the heap has
    /// no room for the area, which a statement names and a build does not bound.
    pub fn try_bounded_in<'a>(
        slot: &'a mut MaybeUninit<Self>,
        limits: &SessionLimits,
        bounds: LaneBounds,
    ) -> Option<&'a mut Self> {
        let bytes = bounds.bytes.get();
        let room = Self::room(bytes)?;
        let lane = || {
            Lane::with_bounds(
                limits,
                bytes,
                bounds.events.map(NonZeroUsize::get),
                bounds.callbacks.map(NonZeroUsize::get),
            )
        };
        Some(Self::made_in(slot, lane, room, true))
    }

    /// The room of a lane of `bytes` bytes: its area, and a record for each of its event slots.
    /// `None` when the heap has none for either.
    fn room(bytes: usize) -> Option<Room<X>> {
        let area = crate::byte_cells::zeroed_bytes(bytes)?;
        let mut meta = Vec::new();
        meta.try_reserve_exact(Lane::SLOTS).ok()?;
        meta.resize_with(Lane::SLOTS, || None);
        Some((area, meta))
    }

    /// The lane `lane` makes, empty, whose bytes and records lie in `area` and `meta`, made in `slot`
    /// and lent.
    fn made_in(
        slot: &mut MaybeUninit<Self>,
        lane: impl FnOnce() -> Lane,
        (area, meta): Room<X>,
        whole: bool,
    ) -> &mut Self {
        let at = slot.as_mut_ptr();
        // SAFETY: `at` points at storage for one lane that holds no value, and every field of it
        // is written here, once, so the lane is whole as it is lent.
        unsafe {
            addr_of_mut!((*at).lane).write(lane());
            addr_of_mut!((*at).area).write(area);
            addr_of_mut!((*at).meta).write(meta);
            addr_of_mut!((*at).held).write(VecDeque::new());
            addr_of_mut!((*at).whole).write(whole);
            addr_of_mut!((*at).dropped_best_effort).write(0);
            addr_of_mut!((*at).dropped_reliable).write(0);
            &mut *at
        }
    }

    /// [`CopiedLane::admit`], with `extra` kept beside the sample until it is taken out
    /// ([`Self::take_head_with`]).
    pub fn admit_with(
        &mut self,
        view: &SampleRef<'_>,
        overload: SubscriberOverload,
        extra: X,
    ) -> Admission {
        let captured = Captured::of(view);
        let reliability = captured.meta.reliability;
        if crate::policy_binding::in_build(overload) == SubscriberOverload::Block
            && (self.whole || self.lane.can_ever_fit(captured.total))
        {
            // The callback the sample owes is room too: one that would be refused for it waits.
            let no_room = matches!(
                self.lane.fits(captured.total),
                Err(Refusal::EventsFull | Refusal::BytesFull)
            ) || !self.lane.admits_callbacks(1);
            // One larger than the area reaches here only in a lane that loses nothing, which hands
            // it out alone.
            let never = !self.lane.can_ever_fit(captured.total);
            if no_room || never || !self.held.is_empty() {
                self.held.push_back(captured.held(extra));
                return Admission::Held;
            }
        }
        if crate::policy_binding::in_build(overload) == SubscriberOverload::KeepLatest {
            self.make_room(captured.total);
        }
        match self.write(captured.slices, captured.total, captured.meta, extra) {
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
            if self.lane.fits(front.bytes.len()).is_err() || !self.lane.admits_callbacks(1) {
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

    /// The oldest sample waiting outside the lane, with what was kept beside it, its bytes moved
    /// into `scratch`, where it is larger than the area and the lane holds nothing: a lane that
    /// loses nothing ([`Self::try_bounded_in`]) hands it out alone, as the area could never hold
    /// it. `None` otherwise. It holds no charge of the lane, so it is not completed.
    pub fn take_alone_with(&mut self, scratch: &mut Vec<u8>) -> Option<(SampleMeta, X)> {
        let front = self.held.front()?;
        if self.lane.can_ever_fit(front.bytes.len()) || !matches!(self.lane.front(), Next::Empty) {
            return None;
        }
        let Held { bytes, meta, extra } = self.held.pop_front()?;
        *scratch = bytes;
        Some((meta, extra))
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

    /// [`CopiedLane::take_head`], with what was kept beside the sample.
    pub fn take_head_with(&mut self, scratch: &mut Vec<u8>) -> Option<(SampleMeta, X)> {
        let Next::Ready(head) = self.lane.front() else {
            return None;
        };
        scratch.clear();
        let end = head.offset.checked_add(head.bytes)?;
        scratch.extend_from_slice(self.area.get(head.offset..end)?);
        let kept = self.meta.get_mut(head.index)?.take()?;
        Some((kept.meta, kept.extra))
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

    /// Whether the lane broke ([`Next::Broken`]): it admits nothing more and hands nothing out,
    /// so the host ends what feeds it.
    pub fn is_broken(&self) -> bool {
        self.lane.is_broken()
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
        extra: X,
    ) -> Result<(), Refusal> {
        let reservation = self.lane.reserve(total)?;
        let index = reservation.index();
        // The reservation is the lane's word that the bytes from its offset and its event slot are
        // this sample's; one the area or the records do not hold is given back, the sample refused.
        if !self.copy_in(reservation.offset(), parts) || self.meta.get(index).is_none() {
            self.lane.cancel(reservation);
            return Err(Refusal::BytesFull);
        }
        self.set_meta(index, Some(Kept { meta, extra }));
        // One callback: the lane is one subscription's, or a set of links' whose consumer fans each
        // sample out itself. A refusal here can only be the callback budget, which the event bound
        // reaches first unless a snapshot states it lower.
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
    fn set_meta(&mut self, index: usize, meta: Option<Kept<X>>) {
        if let Some(slot) = self.meta.get_mut(index) {
            *slot = meta;
        }
    }

    /// Write a held sample, which `fits` said the lane has room for.
    fn write_held(&mut self, held: Held<X>) -> Result<(), Refusal> {
        let Held { bytes, meta, extra } = held;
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
            extra,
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
                self.lose(taken.meta.reliability);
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

/// One more than the length of a part that may be absent: an absent one is told by no room of its own.
fn past(part: &[u8]) -> NonZeroUsize {
    NonZeroUsize::MIN.saturating_add(part.len())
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
        Some(past) => {
            let (attachment, rest) = rest.split_at(past.get() - 1);
            (Some(attachment), rest)
        }
        None => (None, rest),
    };
    Parts {
        key,
        payload,
        attachment,
        schema: (meta.schema).and_then(|past| rest.get(..past.get() - 1)),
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
            source_info: self.meta.source_info.as_ref().map(SourceInfo::view),
            #[cfg(feature = "pubsub-ts-stack")]
            routed: self.meta.routed,
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: self.meta.ts_stack.as_ref(),
            #[cfg(feature = "link-peer")]
            link_peer: self.meta.link_peer,
            #[cfg(feature = "link-peer")]
            untold_link: self.meta.untold_link,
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
    use alloc::vec;

    /// A lane under the build's limits.
    fn lane_of_defaults() -> CopiedLane {
        CopiedLane::try_new(&SessionLimits::defaults()).expect("the heap has room for a lane")
    }

    /// What a lane holds under the build's limits: a sample in each of its admitted slots.
    fn events() -> usize {
        lane_of_defaults().stats().lane.event_capacity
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
        let mut lane = lane_of_defaults();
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
            source_info: Some(source.view()),
            ..SampleRef::new("demo/k", b"value", SampleKind::Put, Reliability::Reliable)
        };
        let mut lane = lane_of_defaults();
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
        assert_eq!(record.source_info, Some(source.view()));
        assert_eq!(record.kind, SampleKind::Put);
        assert_eq!(record.reliability, Reliability::Reliable);
        assert_eq!(record.qos, Some(QosLevel::DEFAULT));
    }

    /// A Del with nothing but its key, and an encoding with no schema, go in and come out as they
    /// were: no part is made up where none was. Turned red by a schema or attachment read out of
    /// the bytes that follow.
    #[test]
    fn a_sample_with_no_optional_part_comes_back_with_none() {
        let mut lane = lane_of_defaults();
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
        let mut lane = lane_of_defaults();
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
        let mut lane = lane_of_defaults();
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
        let mut lane = lane_of_defaults();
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
        let mut lane = lane_of_defaults();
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
        let mut lane = lane_of_defaults();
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

    /// The lane of a set of links that `bounds` and `limits` bound.
    fn bounded<X>(limits: &SessionLimits, bounds: LaneBounds) -> CopiedLane<X> {
        let mut slot = MaybeUninit::uninit();
        CopiedLane::try_bounded_in(&mut slot, limits, bounds).expect("room for the area");
        // SAFETY: the lane was made whole in `slot`, where no room for its area panics above.
        unsafe { slot.assume_init() }
    }

    /// The bounds of a lane of `bytes` bytes that leaves the rest to the session's limits.
    fn of_bytes(bytes: NonZeroUsize) -> LaneBounds {
        LaneBounds {
            bytes,
            events: None,
            callbacks: None,
        }
    }

    /// A lane of a set of links of stated events and callbacks: each bound in place of the
    /// session's, a sample past either held under `block` and lost nowhere, refused and counted
    /// under `reject`, and the newest queued taken out for it under `keep-latest`. Turned red by a
    /// stated bound read as the session's, by a sample past the callback budget refused under
    /// `block`, or by a refused sample left uncounted.
    #[test]
    fn a_lane_of_stated_events_and_callbacks_answers_past_them_as_its_overload_says() {
        let limits = SessionLimits::defaults();
        let sample = |payload: &'static [u8], reliability| {
            SampleRef::new("k", payload, SampleKind::Put, reliability)
        };
        let bounds = |events, callbacks| LaneBounds {
            bytes: NonZeroUsize::new(4096).expect("a whole page"),
            events: NonZeroUsize::new(events),
            callbacks: NonZeroUsize::new(callbacks),
        };
        // Two events, as many callbacks: the third sample finds no slot.
        let mut lane = bounded::<u8>(&limits, bounds(2, 2));
        assert_eq!(lane.stats().lane.event_capacity, 2);
        assert_eq!(lane.stats().lane.callback_budget, 2);
        for n in 0..2 {
            assert_eq!(
                lane.admit_with(
                    &sample(b"a", Reliability::Reliable),
                    SubscriberOverload::Reject,
                    n
                ),
                Admission::Admitted
            );
        }
        assert_eq!(
            lane.admit_with(
                &sample(b"c", Reliability::Reliable),
                SubscriberOverload::Reject,
                2
            ),
            Admission::Refused
        );
        assert_eq!(
            lane.admit_with(
                &sample(b"d", Reliability::BestEffort),
                SubscriberOverload::Reject,
                3
            ),
            Admission::Refused
        );
        let stats = lane.stats();
        assert_eq!((stats.dropped_reliable, stats.dropped_best_effort), (1, 1));
        assert_eq!(stats.lane.refused.events_full, 2);
        assert!(!lane.holds(), "a refused sample waits nowhere");

        // Under keep-latest the newest queued behind the head goes for the newcomer, counted.
        assert_eq!(
            lane.admit_with(
                &sample(b"e", Reliability::Reliable),
                SubscriberOverload::KeepLatest,
                4
            ),
            Admission::Admitted
        );
        assert_eq!(lane.stats().dropped_reliable, 2);
        let mut scratch = Vec::new();
        assert_eq!(lane.take_head_with(&mut scratch).map(|(_, n)| n), Some(0));
        lane.complete();
        assert_eq!(lane.take_head_with(&mut scratch).map(|(_, n)| n), Some(4));
        lane.complete();

        // Four events but one callback: under block the second sample waits for the first's
        // callback to have run, and goes in then.
        let mut lane = bounded::<u8>(&limits, bounds(4, 1));
        assert_eq!(
            lane.admit_with(
                &sample(b"a", Reliability::Reliable),
                SubscriberOverload::Block,
                0
            ),
            Admission::Admitted
        );
        assert_eq!(
            lane.admit_with(
                &sample(b"b", Reliability::Reliable),
                SubscriberOverload::Block,
                1
            ),
            Admission::Held
        );
        assert!(!lane.admit_held(), "the callback owed is not run yet");
        assert_eq!(lane.take_head_with(&mut scratch).map(|(_, n)| n), Some(0));
        lane.complete();
        assert!(lane.admit_held());
        assert_eq!(lane.take_head_with(&mut scratch).map(|(_, n)| n), Some(1));
        lane.complete();
        let stats = lane.stats();
        assert_eq!((stats.dropped_reliable, stats.lane.refused.total), (0, 0));
    }

    /// A lane of a set of links: its byte area is the bound its statement names, and what the host
    /// keeps beside each sample comes back with it, in order, for one admitted at once and for one
    /// held under `block` until the drain admits it. Turned red by an area sized by the limits, or
    /// by what was kept leaving with another sample.
    #[test]
    fn a_lane_of_stated_bytes_gives_back_what_was_kept_beside_each_sample() {
        let bytes = core::num::NonZeroUsize::new(16).expect("sixteen bytes");
        let mut lane = bounded::<u32>(&SessionLimits::defaults(), of_bytes(bytes));
        assert_eq!(lane.stats().lane.byte_capacity, 16);
        let sample = |payload: &'static [u8]| {
            SampleRef::new("k", payload, SampleKind::Put, Reliability::Reliable)
        };
        // A key of one byte and ten of payload, twice, do not fit sixteen bytes at once.
        assert_eq!(
            lane.admit_with(&sample(b"0123456789"), SubscriberOverload::Block, 7),
            Admission::Admitted
        );
        assert_eq!(
            lane.admit_with(&sample(b"abcdefghij"), SubscriberOverload::Block, 8),
            Admission::Held
        );
        assert!(lane.holds());
        let mut scratch = Vec::new();
        let (meta, extra) = lane.take_head_with(&mut scratch).expect("the first");
        let back = LaneSample::of(&scratch, &meta);
        assert_eq!(back.record().payload, b"0123456789");
        assert_eq!(extra, 7);
        lane.complete();
        assert!(
            lane.admit_held(),
            "the held sample fits once the first is out"
        );
        assert!(!lane.holds());
        let (meta, extra) = lane.take_head_with(&mut scratch).expect("the held one");
        let back = LaneSample::of(&scratch, &meta);
        assert_eq!(back.record().payload, b"abcdefghij");
        assert_eq!(extra, 8);
        lane.complete();
        assert_eq!(lane.take_head_with(&mut scratch), None);
    }

    /// A lane that loses nothing holds a sample larger than its whole area rather than refuse it,
    /// and hands it out alone once the lane is empty, before the samples held behind it, which
    /// then go in. Turned red by such a sample refused, or handed past one still in the lane.
    #[test]
    fn a_sample_larger_than_a_lane_that_loses_nothing_is_handed_out_alone() {
        let bytes = core::num::NonZeroUsize::new(16).expect("sixteen bytes");
        let mut lane = bounded::<u32>(&SessionLimits::defaults(), of_bytes(bytes));
        let sample = |payload: &'static [u8]| {
            SampleRef::new("k", payload, SampleKind::Put, Reliability::BestEffort)
        };
        static LARGE: [u8; 40] = [7; 40];
        assert_eq!(
            lane.admit_with(&sample(b"first"), SubscriberOverload::Block, 1),
            Admission::Admitted
        );
        assert_eq!(
            lane.admit_with(&sample(&LARGE), SubscriberOverload::Block, 2),
            Admission::Held
        );
        assert_eq!(
            lane.admit_with(&sample(b"third"), SubscriberOverload::Block, 3),
            Admission::Held
        );
        let mut scratch = Vec::new();
        assert_eq!(
            lane.take_alone_with(&mut scratch),
            None,
            "the lane holds the first"
        );
        let (_, first) = lane.take_head_with(&mut scratch).expect("the first");
        assert_eq!(first, 1);
        lane.complete();
        assert!(!lane.admit_held(), "the large one fits no lane");
        let (meta, large_extra) = lane.take_alone_with(&mut scratch).expect("the large one");
        assert_eq!(large_extra, 2);
        assert_eq!(LaneSample::of(&scratch, &meta).record().payload, &LARGE[..]);
        assert!(lane.admit_held(), "the third goes in behind it");
        let (_, third) = lane.take_head_with(&mut scratch).expect("the third");
        assert_eq!(third, 3);
        let stats = lane.stats();
        assert_eq!((stats.dropped_best_effort, stats.dropped_reliable), (0, 0));
    }

    /// A lane of a subscription refuses under `block` a sample larger than its whole area, as it
    /// did: only a lane that loses nothing holds one. Turned red by the subscription's lane
    /// holding it, which no drain would ever admit.
    #[test]
    fn a_subscriptions_lane_refuses_a_sample_larger_than_its_area_under_block() {
        let mut lane = lane_of_defaults();
        let large = vec![0u8; lane.stats().lane.byte_capacity + 1];
        let sample = SampleRef::new("k", &large, SampleKind::Put, Reliability::Reliable);
        assert_eq!(
            lane.admit(&sample, SubscriberOverload::Block),
            Admission::Refused
        );
        assert!(!lane.holds());
        assert_eq!(lane.stats().dropped_reliable, 1);
    }
    /// What a link's read says of a sample beyond its parts, the link's peer and the routing and
    /// timestamp stack it carried, comes back with it. Turned red by a field the copy leaves
    /// behind, which a consumer of the lane would read as absent.
    #[cfg(any(feature = "link-peer", feature = "pubsub-ts-stack"))]
    #[test]
    fn what_a_link_says_of_a_sample_comes_back_with_it() {
        #[cfg(feature = "pubsub-ts-stack")]
        let stack = crate::ts_stack::TsStack::new(0b11);
        let sample = SampleRef {
            #[cfg(feature = "link-peer")]
            link_peer: Some(crate::session_zid::SessionZid::from_array([0x42; 4])),
            #[cfg(feature = "link-peer")]
            untold_link: 7,
            #[cfg(feature = "pubsub-ts-stack")]
            routed: true,
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: Some(&stack),
            ..SampleRef::new("demo/k", b"v", SampleKind::Put, Reliability::Reliable)
        };
        let mut lane = lane_of_defaults();
        assert_eq!(
            lane.admit(&sample, SubscriberOverload::Reject),
            Admission::Admitted
        );
        let mut scratch = Vec::new();
        let meta = lane.take_head(&mut scratch).expect("the head is published");
        let back = LaneSample::of(&scratch, &meta);
        let record = back.record();
        #[cfg(feature = "link-peer")]
        assert_eq!(
            (record.link_peer, record.untold_link),
            (
                Some(crate::session_zid::SessionZid::from_array([0x42; 4])),
                7
            )
        );
        #[cfg(feature = "pubsub-ts-stack")]
        {
            assert!(record.routed);
            assert_eq!(record.ts_stack, Some(&stack));
        }
    }

    /// Under `block`, a lane whose slots disagree with its counts holds nothing for room behind its
    /// head: the next sample is refused, so a read that waits for what is held does not wait on a
    /// lane that hands nothing out. Turned red by a broken head answered as an empty lane.
    #[test]
    fn under_block_a_broken_lane_holds_nothing_for_room() {
        let mut lane = lane_of_defaults();
        for n in 0..events() as u16 {
            assert_eq!(
                admit_n(
                    &mut lane,
                    n,
                    Reliability::Reliable,
                    SubscriberOverload::Block
                ),
                Admission::Admitted
            );
        }
        let head = lane.lane.head;
        lane.lane.entries[head].phase = crate::delivery_lane::Phase::Free;
        let mut scratch = Vec::new();
        assert!(lane.take_head(&mut scratch).is_none());
        assert!(lane.is_broken());
        assert_eq!(
            admit_n(
                &mut lane,
                0,
                Reliability::Reliable,
                SubscriberOverload::Block
            ),
            Admission::Refused
        );
        assert!(
            !lane.holds(),
            "nothing waits for room the lane will not give"
        );
    }
}
