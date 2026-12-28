// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The replay cache of a publisher: the frames it last sent of each instance of a message, as it
//! sent them, answered to a subscriber that asks for them.
//!
//! # The ring
//!
//! Each instance of the message keeps a ring of `depth` frames. A frame is recorded BEFORE it is
//! sent and whether or not the send then succeeds, exactly as it is sent (a protection header in
//! front of the payload is part of it), with the time the caller gives and a sequence number the
//! cache counts across every instance. A ring that is full gives up its oldest frame.
//!
//! # An answer
//!
//! An answer is of the rings as they stand when it begins: every frame they hold then, in
//! ascending (time, instance, sequence) order over all instances, and the caller replies with them
//! in that order, then sends the final. A frame recorded after it began is not in the answer: it
//! is live. An empty cache answers no frame, only the final. How a frame becomes replies (one reply
//! per frame, or the pieces of a segment profile) is the caller's, by the `replay-reply-shape`
//! policy.
//!
//! Up to [`MOST_ANSWERS`] answers are under way at once, and each goes at the pace of its own
//! requester: nothing is copied as one begins. Each frame says in a word, a bit for each answer, who
//! has yet to be sent it. A record that takes the place of a frame some answer still needs moves
//! that frame out of the ring first, into the storage past what [`Shape::storage_bytes`] counts,
//! and it goes from there once no answer needs it. Where that storage is full, the answers that need
//! the oldest frame in it are the ones that lag behind, and they are cut ([`Next::Lost`]): one that
//! keeps up is not.
//!
//! # Holding the sends while an answer is served
//!
//! Under the `replay-serve-holds-sends` policy, a send of the message that comes while an answer
//! is in progress is held, so no newer frame reaches a subscriber before the replay that precedes
//! it. A PERIODIC send keeps only the latest frame of its instance; an EVENT send goes to a queue
//! of `max(1, depth / 2)` frames which, when full, gives up its oldest. Once the last answer is
//! over the held frames go out oldest first (by sequence), and a send that comes while they go
//! out is held behind them. The phases are the `replay_serving` machine
//! (`sources/session/replay_serving.scxml`): Idle, Serving, Releasing. Under the policy's `off`,
//! nothing is held, and a send goes out at once in every phase.
//!
//! # What is the host's
//!
//! The cache performs no I/O and reads no clock. Its storage is one byte area the caller gives,
//! [`Shape::storage_bytes`] long or longer, which the cache owns for its life: the rings, the queue
//! of deferred events and the cell of the latest periodic frame of each instance, written when it is
//! made, and past them the frames kept for the answers under way, each cell a little-endian header
//! and room for one frame. The tables are keyed by
//! instance and by sequence, which a statechart cannot hold; they are this sans-I/O host, and the
//! machine says only when sends are held and when they are released.

use sce_rust_runtime::helpers::session_id::SessionId;

use crate::duty_outbox::{Duties, DutyOutbox};
use crate::instance_admission::{admit, Admission};
use crate::replay_serving::{
    ReplayServingActions, ReplayServingEvent, ReplayServingMachine, ReplayServingPolicy,
};

/// Where the cache stands: Idle, Serving an answer, or Releasing the sends it held.
pub use crate::replay_serving::ReplayServingState as Phase;

/// The id the serving machine is built under (SCE ADR 0045: the host gives a machine its id). A
/// constant, so the generated constructor never refuses it.
const SERVING_SESSION_ID: SessionId = sce_rust_runtime::session_id!("replay-serving");

/// The header of a ring cell: time (u64), sequence (u64), length plus one (u32, 0 for a cell that
/// holds no frame), and the answers that have yet to send the frame (u32), a bit each.
const RING_HEADER: usize = 24;
/// The header of a frame kept out of its ring: a ring cell's, and the instance (u32). One no answer
/// needs is a free cell.
const KEPT_HEADER: usize = 28;
/// The header of a deferred event's cell: sequence (u64), instance (u32), length plus one (u32,
/// 0 for a free cell).
const DEFER_HEADER: usize = 16;
/// The header of an instance's latest periodic cell: sequence (u64), length (u32), flags (u32).
const LATEST_HEADER: usize = 16;

/// A cell's flag: it holds a frame.
const FULL: u32 = 1;

/// How a cache is laid out: its depth, its instances and the longest frame it keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    /// How many frames each instance's ring keeps, 1 to the `REPLAY_DEPTH_MAX` the cache is made
    /// under.
    pub depth: usize,
    /// How many instances the message has, at least 1.
    pub instances: usize,
    /// The longest frame the cache keeps, in bytes, at least 1.
    pub frame_max: usize,
}

impl Shape {
    /// How many event sends the queue of held sends keeps: `max(1, depth / 2)`.
    pub fn deferral_capacity(&self) -> usize {
        (self.depth / 2).max(1)
    }

    /// How many bytes of storage a cache of this shape takes, or `None` when the count overflows.
    pub fn storage_bytes(&self) -> Option<usize> {
        let ring = self
            .instances
            .checked_mul(self.depth)?
            .checked_mul(RING_HEADER.checked_add(self.frame_max)?)?;
        let deferred = self
            .deferral_capacity()
            .checked_mul(DEFER_HEADER.checked_add(self.frame_max)?)?;
        let latest = self
            .instances
            .checked_mul(LATEST_HEADER.checked_add(self.frame_max)?)?;
        ring.checked_add(deferred)?.checked_add(latest)
    }

    /// How many ring cells there are: one per frame every instance keeps.
    pub fn ring_cells(&self) -> usize {
        self.instances.saturating_mul(self.depth)
    }

    // The cells' widths and offsets below are terms of `storage_bytes`, which a cache is made
    // only when it does not overflow: the saturating forms are the exact ones.
    fn ring_cell(&self) -> usize {
        RING_HEADER.saturating_add(self.frame_max)
    }

    fn defer_cell(&self) -> usize {
        DEFER_HEADER.saturating_add(self.frame_max)
    }

    fn latest_cell(&self) -> usize {
        LATEST_HEADER.saturating_add(self.frame_max)
    }

    /// The bytes one frame kept for an answer takes past [`Self::storage_bytes`].
    pub fn kept_cell(&self) -> usize {
        KEPT_HEADER.saturating_add(self.frame_max)
    }
}

/// The most answers under way at once: a frame says by a bit each which have yet to send it.
pub const MOST_ANSWERS: usize = u32::BITS as usize;

/// An answer under way, by its place among them ([`ReplayPublisher::begin_answer`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Answer(u32);

impl Answer {
    /// Its place, below [`MOST_ANSWERS`].
    pub const fn index(self) -> usize {
        self.0 as usize
    }

    /// The answer at place `index`, `None` past the last.
    pub const fn at(index: usize) -> Option<Self> {
        if index < MOST_ANSWERS {
            Some(Self(index as u32))
        } else {
            None
        }
    }

    const fn bit(self) -> u32 {
        1_u32.rotate_left(self.0)
    }
}

/// What an answer has to send next ([`ReplayPublisher::next_frame`]).
#[derive(Debug, PartialEq, Eq)]
pub enum Next {
    /// This frame, copied out for the caller, which says once it went
    /// ([`ReplayPublisher::frame_went`]); asked again before that, the same one.
    Frame(NextFrame),
    /// Nothing: every frame went.
    Whole(EveryFrameWent),
    /// Nothing more: a frame of it is gone, so what went is a part of the answer alone.
    Lost,
}

/// The frame an answer sends next.
#[derive(Debug, PartialEq, Eq)]
pub struct NextFrame {
    /// Its bytes in the room it was copied into, the first ones.
    pub len: usize,
    /// Where it lay when it was copied, and its sequence number, which finds it again.
    place: usize,
    seq: u64,
}

/// Says that every frame of an answer went; the cache alone makes one.
#[derive(Debug, PartialEq, Eq)]
pub struct EveryFrameWent(());

/// Why a cache could not be made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CreateRefused {
    /// A depth of 0, or past the `REPLAY_DEPTH_MAX` the cache is made under.
    DepthOutOfRange,
    /// No instance.
    NoInstance,
    /// A longest frame of 0 bytes, or of 2^32 - 1 bytes or more.
    FrameMaxOutOfRange,
    /// The shape's storage overflows a `usize`, or its instances a 32-bit count.
    TooLarge,
    /// The storage given is shorter than [`Shape::storage_bytes`].
    StorageShort,
}

/// Why a frame was not recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordRefused {
    /// There is no instance of that number; nothing was recorded.
    NoSuchInstance,
    /// The frame is longer than the cache's longest; nothing was recorded.
    FrameTooLong,
}

/// What kind of send a frame is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendKind {
    /// One of a message sent on a period: while sends are held only the latest of its instance
    /// is kept.
    Periodic,
    /// One sent when something happened: while sends are held it is deferred to the queue.
    Event,
}

/// What the caller does with a frame it recorded through [`ReplayPublisher::send`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dispatch {
    /// Send it now.
    Now,
    /// A periodic frame held as its instance's latest.
    Held {
        /// Whether a held frame of the same instance was replaced, and will not go out.
        replaced: bool,
    },
    /// An event frame deferred to the queue.
    Deferred {
        /// Whether the queue was full and gave up its oldest frame for it.
        overwrote: bool,
    },
}

/// What the cache counts, each saturating.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    /// Frames recorded.
    pub recorded: u64,
    /// Deferred event frames that will not go out: the queue was full, the frame did not fit the
    /// buffer it was released into, or no link was left to send it on.
    pub deferred_overwritten: u64,
    /// Held periodic frames that will not go out: replaced by a later one of their instance, too
    /// long for the buffer they were released into, or no link was left to send them on.
    pub periodic_replaced: u64,
    /// Answers begun.
    pub answers: u64,
    /// Answers whose requester was not sent the whole with the final behind it
    /// ([`ReplayPublisher::answer_was_short`]).
    pub answers_short: u64,
}

struct ServingBinding {
    duties: DutyOutbox,
}

impl ServingBinding {
    const HOLD_SENDS: u8 = 1 << 0;
}

impl ReplayServingActions for ServingBinding {
    const REALIZATION: ::sce_rust_runtime::ActionRealization =
        ::sce_rust_runtime::ActionRealization::Performs;

    fn hold_sends(&mut self) {
        self.duties.record(Self::HOLD_SENDS);
    }

    // The release is the host's loop over what it held (`ReplayPublisher::next_held`), which
    // runs only in `Releasing`; the phase is what it reads, so the duty itself carries nothing.
    fn release_sends(&mut self) {}
}

// The cells lie inside the storage `new` measured, so the reads and writes below find their
// bytes; one that did not would read 0 and write nothing, as a free cell.

fn read_u64(bytes: &[u8], at: usize) -> u64 {
    bytes
        .get(at..)
        .and_then(|rest| rest.first_chunk::<8>())
        .map_or(0, |word| u64::from_le_bytes(*word))
}

fn read_u32(bytes: &[u8], at: usize) -> u32 {
    bytes
        .get(at..)
        .and_then(|rest| rest.first_chunk::<4>())
        .map_or(0, |word| u32::from_le_bytes(*word))
}

fn write_u64(bytes: &mut [u8], at: usize, value: u64) {
    if let Some(word) = bytes
        .get_mut(at..)
        .and_then(|rest| rest.first_chunk_mut::<8>())
    {
        *word = value.to_le_bytes();
    }
}

fn write_u32(bytes: &mut [u8], at: usize, value: u32) {
    if let Some(word) = bytes
        .get_mut(at..)
        .and_then(|rest| rest.first_chunk_mut::<4>())
    {
        *word = value.to_le_bytes();
    }
}

/// The `len` bytes at `at`.
fn read_bytes(bytes: &[u8], at: usize, len: usize) -> &[u8] {
    bytes
        .get(at..)
        .and_then(|rest| rest.get(..len))
        .unwrap_or_default()
}

/// The `len` bytes at `from` written at `to` too.
fn copy_bytes(bytes: &mut [u8], from: usize, to: usize, len: usize) {
    let ends = |at: usize| at.checked_add(len).is_some_and(|end| end <= bytes.len());
    if ends(from) && ends(to) {
        bytes.copy_within(from..from.saturating_add(len), to);
    }
}

/// `frame` written at `at`.
fn write_bytes(bytes: &mut [u8], at: usize, frame: &[u8]) {
    if let Some(cell) = bytes
        .get_mut(at..)
        .and_then(|rest| rest.get_mut(..frame.len()))
    {
        cell.copy_from_slice(frame);
    }
}

/// The key an answer orders its frames by.
type OrderKey = (u64, usize, u64);

/// The replay cache of one message, over the caller's storage.
pub struct ReplayPublisher<'a> {
    storage: &'a mut [u8],
    shape: Shape,
    holds_sends: bool,
    /// Whether the sends are held now: from an answer's start to the end of the release.
    holding: bool,
    answers_in_progress: usize,
    /// The answers under way, a bit each.
    answering: u32,
    /// Those of them a frame is gone of ([`Next::Lost`]).
    lost: u32,
    /// How many frames the storage past the shape's has room for.
    kept_room: usize,
    /// How many cells of that room, from the first on, may hold a frame an answer needs.
    kept: usize,
    next_seq: u64,
    counts: Counts,
    engine: ReplayServingMachine<ServingBinding>,
}

impl<'a> ReplayPublisher<'a> {
    /// A cache of `shape` over `storage`, empty. `depth_max` is the `REPLAY_DEPTH_MAX` of the
    /// session limits the cache is made under, and `holds_sends` the `replay-serve-holds-sends`
    /// policy of that session's snapshot. What `storage` has past [`Shape::storage_bytes`] keeps, a
    /// [`Shape::kept_cell`] each, the frames an answer still needs as the rings give them up: with as
    /// many as the rings have cells one answer that lags behind is never cut. A refusal writes none
    /// of `storage`.
    pub fn new(
        storage: &'a mut [u8],
        shape: Shape,
        depth_max: crate::limit_binding::Quota,
        holds_sends: bool,
    ) -> Result<Self, CreateRefused> {
        if shape.depth == 0 || !depth_max.admits(shape.depth) {
            return Err(CreateRefused::DepthOutOfRange);
        }
        if shape.instances == 0 {
            return Err(CreateRefused::NoInstance);
        }
        if shape.frame_max == 0 || shape.frame_max >= u32::MAX as usize {
            return Err(CreateRefused::FrameMaxOutOfRange);
        }
        let need = shape.storage_bytes().ok_or(CreateRefused::TooLarge)?;
        if u32::try_from(shape.instances).is_err() {
            return Err(CreateRefused::TooLarge);
        }
        let Some(area) = storage.get_mut(..need) else {
            return Err(CreateRefused::StorageShort);
        };
        area.fill(0);
        let past = storage.len().saturating_sub(need);
        let kept_room = past.checked_div(shape.kept_cell()).unwrap_or(0);
        let mut engine =
            ReplayServingMachine::new(ReplayServingPolicy::new_with_checked_session_id(
                SERVING_SESSION_ID,
                ServingBinding {
                    duties: DutyOutbox::default(),
                },
            ));
        // W3C SCXML 3.3: enter the initial `Idle` leaf, which asks for nothing.
        engine.initialize().unwrap_or_else(|never| match never {});
        let _ = engine.policy().actions().duties.take();
        Ok(Self {
            storage,
            shape,
            holds_sends,
            holding: false,
            answers_in_progress: 0,
            answering: 0,
            lost: 0,
            kept_room,
            kept: 0,
            next_seq: 0,
            counts: Counts::default(),
            engine,
        })
    }

    fn drive(&mut self, event: ReplayServingEvent) -> Duties {
        self.engine.process_event(event);
        self.engine.policy().actions().duties.take()
    }

    /// Where the cache stands.
    pub fn phase(&self) -> Phase {
        self.engine.get_current_state()
    }

    /// The shape the cache was made with.
    pub fn shape(&self) -> Shape {
        self.shape
    }

    /// Whether the cache holds the message's sends while it answers (the policy it was made
    /// under).
    pub fn holds_sends(&self) -> bool {
        self.holds_sends
    }

    /// What the cache counted.
    pub fn counts(&self) -> Counts {
        self.counts
    }

    fn u64_at(&self, at: usize) -> u64 {
        read_u64(self.storage, at)
    }

    fn u32_at(&self, at: usize) -> u32 {
        read_u32(self.storage, at)
    }

    fn ring_at(&self, cell: usize) -> usize {
        cell.saturating_mul(self.shape.ring_cell())
    }

    /// Where the queue of deferred events starts, past the rings.
    fn defer_base(&self) -> usize {
        self.shape
            .ring_cells()
            .saturating_mul(self.shape.ring_cell())
    }

    // Out of line, as `latest_at` is: the record, the send and the release each
    // reach it at several places, and every inlined copy carried the shape's
    // saturating arithmetic.
    #[inline(never)]
    fn defer_at(&self, slot: usize) -> usize {
        self.defer_base()
            .saturating_add(slot.saturating_mul(self.shape.defer_cell()))
    }

    #[inline(never)]
    fn latest_at(&self, instance: usize) -> usize {
        self.defer_base()
            .saturating_add(
                self.shape
                    .deferral_capacity()
                    .saturating_mul(self.shape.defer_cell()),
            )
            .saturating_add(instance.saturating_mul(self.shape.latest_cell()))
    }

    fn ring_full(&self, cell: usize) -> bool {
        self.u32_at(self.ring_at(cell).saturating_add(16)) != 0
    }

    fn ring_seq(&self, cell: usize) -> u64 {
        self.u64_at(self.ring_at(cell).saturating_add(8))
    }

    /// How many places a frame an answer needs may lie in: the ring cells, then the frames kept out
    /// of them. Both headers begin as a ring cell's does.
    fn places(&self) -> usize {
        self.shape.ring_cells().saturating_add(self.kept)
    }

    /// Which of the frames kept out of the rings `place` is; `None` for a ring cell.
    fn kept_of(&self, place: usize) -> Option<usize> {
        place.checked_sub(self.shape.ring_cells())
    }

    fn place_at(&self, place: usize) -> usize {
        match self.kept_of(place) {
            None => self.ring_at(place),
            Some(kept) => self
                .latest_at(self.shape.instances)
                .saturating_add(kept.saturating_mul(self.shape.kept_cell())),
        }
    }

    /// The answers that have yet to send the frame at `place`, a bit each.
    fn needed(&self, place: usize) -> u32 {
        self.u32_at(self.place_at(place).saturating_add(20))
    }

    fn set_needed(&mut self, place: usize, answers: u32) {
        let at = self.place_at(place).saturating_add(20);
        write_u32(self.storage, at, answers);
    }

    fn place_seq(&self, place: usize) -> u64 {
        self.u64_at(self.place_at(place).saturating_add(8))
    }

    /// The key an answer orders the frame at `place` by: (time, instance, sequence).
    fn order_key(&self, place: usize) -> OrderKey {
        let at = self.place_at(place);
        let instance = match self.kept_of(place) {
            // `depth` is at least 1 from `new` on.
            None => place.checked_div(self.shape.depth).unwrap_or(0),
            Some(_) => self.u32_at(at.saturating_add(RING_HEADER)) as usize,
        };
        (self.u64_at(at), instance, self.place_seq(place))
    }

    /// The frame at `place`; empty where none lies.
    fn frame(&self, place: usize) -> &[u8] {
        let at = self.place_at(place);
        let header = match self.kept_of(place) {
            None => RING_HEADER,
            Some(_) => KEPT_HEADER,
        };
        let len = (self.u32_at(at.saturating_add(16)) as usize).saturating_sub(1);
        read_bytes(self.storage, at.saturating_add(header), len)
    }

    /// The length of the frame a deferred slot holds; `None` for a free slot, whose word is 0.
    fn defer_len(&self, slot: usize) -> Option<usize> {
        (self.u32_at(self.defer_at(slot).saturating_add(12)) as usize).checked_sub(1)
    }

    fn defer_seq(&self, slot: usize) -> u64 {
        self.u64_at(self.defer_at(slot))
    }

    fn latest_held(&self, instance: usize) -> bool {
        self.u32_at(self.latest_at(instance).saturating_add(12)) & FULL != 0
    }

    /// Record `frame`, sent at `time` on instance `instance`, and give its sequence number. The
    /// oldest frame of a full ring is given up for it.
    pub fn record(
        &mut self,
        instance: usize,
        time: u64,
        frame: &[u8],
    ) -> Result<u64, RecordRefused> {
        match admit(
            instance,
            self.shape.instances,
            frame.len(),
            self.shape.frame_max,
        ) {
            Admission::NoSuchInstance => return Err(RecordRefused::NoSuchInstance),
            Admission::TooLong => return Err(RecordRefused::FrameTooLong),
            Admission::Record => {}
        }
        let first = instance.saturating_mul(self.shape.depth);
        let last = first.saturating_add(self.shape.depth);
        // An empty cell if the ring has one, else the one of the lowest sequence, the oldest.
        let empty = (first..last).find(|&cell| !self.ring_full(cell));
        let cell = match empty {
            Some(cell) => cell,
            None => (first..last)
                .min_by_key(|&cell| self.ring_seq(cell))
                .unwrap_or(first),
        };
        self.keep(cell);
        let seq = self.next_seq;
        self.next_seq = self.next_seq.wrapping_add(1);
        let at = self.ring_at(cell);
        let bytes = &mut *self.storage;
        write_u64(bytes, at, time);
        write_u64(bytes, at.saturating_add(8), seq);
        // The length is at most `frame_max`, which `new` holds under 2^32 - 1.
        write_u32(
            bytes,
            at.saturating_add(16),
            (frame.len() as u32).saturating_add(1),
        );
        write_u32(bytes, at.saturating_add(20), 0);
        write_bytes(bytes, at.saturating_add(RING_HEADER), frame);
        self.counts.recorded = self.counts.recorded.saturating_add(1);
        Ok(seq)
    }

    /// Record `frame` as [`ReplayPublisher::record`] does, and say whether it goes out now or is
    /// held: held only while an answer is in progress or the held frames are going out, and only
    /// under the `replay-serve-holds-sends` policy.
    pub fn send(
        &mut self,
        instance: usize,
        time: u64,
        frame: &[u8],
        kind: SendKind,
    ) -> Result<Dispatch, RecordRefused> {
        let seq = self.record(instance, time, frame)?;
        if !self.holding {
            return Ok(Dispatch::Now);
        }
        Ok(match kind {
            SendKind::Periodic => {
                let replaced = self.latest_held(instance);
                let at = self.latest_at(instance);
                let bytes = &mut *self.storage;
                write_u64(bytes, at, seq);
                write_u32(bytes, at.saturating_add(8), frame.len() as u32);
                write_u32(bytes, at.saturating_add(12), FULL);
                write_bytes(bytes, at.saturating_add(LATEST_HEADER), frame);
                if replaced {
                    self.counts.periodic_replaced = self.counts.periodic_replaced.saturating_add(1);
                }
                Dispatch::Held { replaced }
            }
            SendKind::Event => {
                let capacity = self.shape.deferral_capacity();
                let free = (0..capacity).find(|&slot| self.defer_len(slot).is_none());
                let (slot, overwrote) = match free {
                    Some(slot) => (slot, false),
                    None => {
                        let oldest = (0..capacity)
                            .min_by_key(|&slot| self.defer_seq(slot))
                            .unwrap_or(0);
                        (oldest, true)
                    }
                };
                let at = self.defer_at(slot);
                let bytes = &mut *self.storage;
                write_u64(bytes, at, seq);
                // The instance is below `instances`, which `new` holds to 32 bits.
                write_u32(bytes, at.saturating_add(8), instance as u32);
                // Below `frame_max`, itself below 2^32 - 1: the length plus one fits.
                write_u32(
                    bytes,
                    at.saturating_add(12),
                    (frame.len() as u32).saturating_add(1),
                );
                write_bytes(bytes, at.saturating_add(DEFER_HEADER), frame);
                if overwrote {
                    self.counts.deferred_overwritten =
                        self.counts.deferred_overwritten.saturating_add(1);
                }
                Dispatch::Deferred { overwrote }
            }
        })
    }

    /// How many frames are held: deferred events and latest periodic frames.
    pub fn held(&self) -> usize {
        let deferred = (0..self.shape.deferral_capacity())
            .filter(|&slot| self.defer_len(slot).is_some())
            .count();
        let latest = (0..self.shape.instances)
            .filter(|&instance| self.latest_held(instance))
            .count();
        deferred.saturating_add(latest)
    }

    /// How many frames the rings hold.
    pub fn len(&self) -> usize {
        (0..self.shape.ring_cells())
            .filter(|&cell| self.ring_full(cell))
            .count()
    }

    /// Whether the rings hold no frame.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Move the frame of the ring cell `cell`, which a record takes, to where the answers that have
    /// yet to send it find it. With no room left the answers that need the oldest frame kept are cut,
    /// which lag the furthest behind.
    fn keep(&mut self, cell: usize) {
        loop {
            let needed = self.needed(cell);
            if needed == 0 {
                return;
            }
            let cells = self.shape.ring_cells();
            let kept = cells..self.places();
            let free = kept.clone().find(|&place| self.needed(place) == 0);
            let place = match free {
                Some(place) => place,
                None if self.kept < self.kept_room => self.places(),
                None => {
                    let oldest = kept.min_by_key(|&place| self.place_seq(place));
                    self.cut(oldest.map_or(needed, |place| self.needed(place)));
                    continue;
                }
            };
            self.kept = self.kept.max(place.saturating_sub(cells).saturating_add(1));
            let (_, instance, _) = self.order_key(cell);
            let len = self.frame(cell).len();
            let (from, to) = (self.ring_at(cell), self.place_at(place));
            copy_bytes(self.storage, from, to, RING_HEADER);
            // The instance is below `instances`, which `new` holds to 32 bits.
            write_u32(
                self.storage,
                to.saturating_add(RING_HEADER),
                instance as u32,
            );
            copy_bytes(
                self.storage,
                from.saturating_add(RING_HEADER),
                to.saturating_add(KEPT_HEADER),
                len,
            );
            return;
        }
    }

    /// Cut the answers of `answers`, a bit each: they are sent nothing more.
    fn cut(&mut self, answers: u32) {
        self.lost |= answers;
        self.need_no_more(answers);
    }

    /// No frame is kept for the answers of `answers` any more.
    fn need_no_more(&mut self, answers: u32) {
        for place in 0..self.places() {
            let needed = self.needed(place);
            if needed & answers != 0 {
                self.set_needed(place, needed & !answers);
            }
        }
        self.give_back();
    }

    /// The cells past the last kept frame an answer needs are looked at no more.
    fn give_back(&mut self) {
        while let Some(last) = self.kept.checked_sub(1) {
            if self.needed(self.shape.ring_cells().saturating_add(last)) != 0 {
                return;
            }
            self.kept = last;
        }
    }

    /// An answer begins, of every frame the rings hold now: `None`, with nothing begun, where
    /// [`MOST_ANSWERS`] are under way. It is let go of by [`Self::leave_answer`], and is over by
    /// [`Self::end_answer`].
    pub fn begin_answer(&mut self) -> Option<Answer> {
        let answer = Answer::at((!self.answering).trailing_zeros() as usize)?;
        self.answering |= answer.bit();
        self.begin();
        for cell in 0..self.shape.ring_cells() {
            if self.ring_full(cell) {
                self.set_needed(cell, self.needed(cell) | answer.bit());
            }
        }
        Some(answer)
    }

    /// An answer begins that gives no frame, for a query past [`MOST_ANSWERS`], and is over by
    /// [`Self::end_answer`].
    pub fn begin_no_frame(&mut self) {
        self.begin();
    }

    fn begin(&mut self) {
        self.answers_in_progress = self.answers_in_progress.saturating_add(1);
        self.counts.answers = self.counts.answers.saturating_add(1);
        if self
            .drive(ReplayServingEvent::AnswerBegun)
            .has(ServingBinding::HOLD_SENDS)
        {
            self.holding = self.holds_sends;
        }
    }

    /// What `answer` sends next, a frame copied into `room`, which has the bytes of the longest.
    /// The copy is the caller's to send with the cache let go of, while a record may take the cell
    /// the frame lay in.
    pub fn next_frame(&self, answer: Answer, room: &mut [u8]) -> Next {
        if self.lost & answer.bit() != 0 {
            return Next::Lost;
        }
        let next = (0..self.places())
            .filter(|&place| self.needed(place) & answer.bit() != 0)
            .min_by_key(|&place| self.order_key(place));
        let Some(place) = next else {
            return Next::Whole(EveryFrameWent(()));
        };
        let frame = self.frame(place);
        let Some(copy) = room.get_mut(..frame.len()) else {
            return Next::Lost;
        };
        copy.copy_from_slice(frame);
        Next::Frame(NextFrame {
            len: frame.len(),
            place,
            seq: self.place_seq(place),
        })
    }

    /// `frame` of `answer` went whole. It lies where it was copied from, or a record moved it since.
    pub fn frame_went(&mut self, answer: Answer, frame: &NextFrame) {
        let is_it = |place: usize| {
            self.needed(place) & answer.bit() != 0 && self.place_seq(place) == frame.seq
        };
        let place = if frame.place < self.places() && is_it(frame.place) {
            Some(frame.place)
        } else {
            (0..self.places()).find(|&place| is_it(place))
        };
        if let Some(place) = place {
            self.set_needed(place, self.needed(place) & !answer.bit());
            self.give_back();
        }
    }

    /// `answer` sends nothing more, whole or not: its place is the next query's.
    pub fn leave_answer(&mut self, answer: Answer) {
        self.need_no_more(answer.bit());
        self.answering &= !answer.bit();
        self.lost &= !answer.bit();
    }

    /// An answer in progress was cut, or its final did not leave: counted, and ended apart
    /// ([`Self::end_answer`]). With no answer in progress it counts nothing.
    pub fn answer_was_short(&mut self) {
        if self.answers_in_progress != 0 {
            self.counts.answers_short = self.counts.answers_short.saturating_add(1);
        }
    }

    /// An answer that [`Self::begin_answer`] or [`Self::begin_no_frame`] began is over: its final was sent, or it
    /// was given up. When it was the last one in progress the held frames start going out, through
    /// [`ReplayPublisher::next_held`]. An end with no answer in progress changes nothing.
    pub fn end_answer(&mut self) {
        if self.answers_in_progress == 0 {
            return;
        }
        self.answers_in_progress = self.answers_in_progress.saturating_sub(1);
        if self.answers_in_progress == 0 {
            let _ = self.drive(ReplayServingEvent::AnswerEnded);
        }
    }

    /// While the held frames go out: copy the oldest held frame into `out` and give its length and
    /// kind, or, once none is left, end the release and give `None`. The frame is the caller's from
    /// there: one it cannot send it gives up ([`Self::give_up`]). In any other phase it gives `None`
    /// and moves nothing. A frame longer than `out` is given up (counted as its kind is) so that
    /// the release always ends; an `out` of the cache's longest frame never gives one up.
    pub fn next_held(&mut self, out: &mut [u8]) -> Option<(usize, SendKind)> {
        if self.phase() != Phase::Releasing {
            return None;
        }
        loop {
            let deferred = (0..self.shape.deferral_capacity())
                .filter(|&slot| self.defer_len(slot).is_some())
                .map(|slot| (self.defer_seq(slot), false, slot))
                .min_by_key(|(seq, _, _)| *seq);
            let latest = (0..self.shape.instances)
                .filter(|&instance| self.latest_held(instance))
                .map(|instance| (self.u64_at(self.latest_at(instance)), true, instance))
                .min_by_key(|(seq, _, _)| *seq);
            let oldest = match (deferred, latest) {
                (Some(d), Some(l)) => Some(if d.0 <= l.0 { d } else { l }),
                (one, None) | (None, one) => one,
            };
            let Some((_, periodic, index)) = oldest else {
                self.holding = false;
                let _ = self.drive(ReplayServingEvent::Released);
                return None;
            };
            let (at, header, len) = if periodic {
                let at = self.latest_at(index);
                (
                    at,
                    LATEST_HEADER,
                    self.u32_at(at.saturating_add(8)) as usize,
                )
            } else {
                let at = self.defer_at(index);
                (at, DEFER_HEADER, self.defer_len(index).unwrap_or(0))
            };
            // Free the cell: the flags of a latest cell and the length of a deferred one share
            // the word at 12.
            write_u32(self.storage, at.saturating_add(12), 0);
            let kind = if periodic {
                SendKind::Periodic
            } else {
                SendKind::Event
            };
            if len > out.len() {
                self.give_up(kind);
                continue;
            }
            let held = read_bytes(self.storage, at.saturating_add(header), len);
            if let Some(into) = out.get_mut(..held.len()) {
                into.copy_from_slice(held);
            }
            return Some((len, kind));
        }
    }

    /// Count a held frame of `kind` that will not go out: taken by [`Self::next_held`], and no link
    /// is left to send it on.
    pub fn give_up(&mut self, kind: SendKind) {
        let count = match kind {
            SendKind::Periodic => &mut self.counts.periodic_replaced,
            SendKind::Event => &mut self.counts.deferred_overwritten,
        };
        *count = count.saturating_add(1);
    }
}

/// How far into its next frame an answer stopped: `pieces` of it went under the number `transfer`,
/// 0 where none did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Within {
    pub transfer: u64,
    pub pieces: u32,
}

/// An answer under way.
enum Row<Q> {
    /// The thread that sends the answers has it, or it is none.
    Sent,
    /// It stopped with its query kept here: until its link has room where it `waits`, and else until
    /// the thread that sends the answers comes to it. [`Within`]'s fields lie apart, so the row has no
    /// word for the kind alone.
    Stopped {
        waits: bool,
        pieces: u32,
        transfer: u64,
        query: Q,
    },
}

/// The answers under way of a cache whose queries are kept as `Q`, each at its place
/// ([`Answer::index`]). One thread at a time sends them, each as far as its link takes it, so an
/// answer whose link has no room holds up none on another link.
pub struct AnswerLine<Q> {
    rows: [Row<Q>; MOST_ANSWERS],
    /// A thread sends them.
    sending: bool,
}

/// Where the answer to a query that came stands ([`AnswerLine::line_up`]).
#[derive(Debug, PartialEq, Eq)]
pub enum LinedUp<T> {
    /// Its caller sends it, and every one that is ready behind it.
    Turn,
    /// The thread that sends the answers comes to it: its query is kept, which gave this.
    Ready(T),
    /// Its query could not be kept.
    Refused,
}

impl<Q> Default for AnswerLine<Q> {
    fn default() -> Self {
        Self::new()
    }
}

impl<Q> AnswerLine<Q> {
    /// No answer, and no thread that sends any.
    pub const fn new() -> Self {
        Self {
            rows: [const { Row::Sent }; MOST_ANSWERS],
            sending: false,
        }
    }

    fn stop(&mut self, answer: Answer, waits: bool, query: Q, at: Within) {
        if let Some(row) = self.rows.get_mut(answer.index()) {
            *row = Row::Stopped {
                waits,
                pieces: at.pieces,
                transfer: at.transfer,
                query,
            };
        }
    }

    /// Where `answer` stands, a new one, whose query `keep` keeps where another thread, or this one
    /// further up its stack, sends the answers.
    pub fn line_up<T>(
        &mut self,
        answer: Answer,
        keep: impl FnOnce() -> Option<(Q, T)>,
    ) -> LinedUp<T> {
        if !self.sending {
            self.sending = true;
            return LinedUp::Turn;
        }
        let Some((query, kept)) = keep() else {
            return LinedUp::Refused;
        };
        self.stop(answer, false, query, Within::default());
        LinedUp::Ready(kept)
    }

    /// The thread that sends the answers leaves `answer` at `at` until its link has room.
    pub fn waits(&mut self, answer: Answer, query: Q, at: Within) {
        self.stop(answer, true, query, at);
    }

    /// A link had room: each answer that waits is ready to try. Whether the caller sends them.
    pub fn room_came(&mut self) -> bool {
        let mut ready = false;
        for row in &mut self.rows {
            if let Row::Stopped { waits, .. } = row {
                ready |= core::mem::take(waits);
            }
        }
        let turn = ready && !self.sending;
        self.sending |= turn;
        turn
    }

    /// The next answer that is ready, for the thread that sends them; with `None` it does no more.
    pub fn next_ready(&mut self) -> Option<(Answer, Q, Within)> {
        let ready = |row: &&mut Row<Q>| matches!(row, Row::Stopped { waits: false, .. });
        let mut rows = self.rows.iter_mut().zip(0..u32::BITS);
        let next = rows
            .find(|(row, _)| ready(row))
            .and_then(|(row, at)| match core::mem::replace(row, Row::Sent) {
                Row::Stopped {
                    pieces,
                    transfer,
                    query,
                    ..
                } => Some((Answer(at), query, Within { transfer, pieces })),
                Row::Sent => None,
            });
        self.sending = next.is_some();
        next
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::vec;
    use std::vec::Vec;

    /// The `REPLAY_DEPTH_MAX` a session made with nothing stated holds.
    const DEPTH_MAX: crate::limit_binding::Quota =
        crate::limits::SessionLimits::BUILD.replay_depth_max();

    fn shape(depth: usize, instances: usize, frame_max: usize) -> Shape {
        Shape {
            depth,
            instances,
            frame_max,
        }
    }

    fn storage(shape: Shape) -> Vec<u8> {
        vec![0xA5; shape.storage_bytes().unwrap()]
    }

    /// `storage` with room for `kept` frames past the shape's.
    fn storage_keeping(shape: Shape, kept: usize) -> Vec<u8> {
        vec![0xA5; shape.storage_bytes().unwrap() + kept * shape.kept_cell()]
    }

    /// Send up to `most` frames of `answer`: what went, and what is told once nothing is left.
    fn send(
        cache: &mut ReplayPublisher<'_>,
        answer: Answer,
        most: usize,
    ) -> (Vec<Vec<u8>>, Option<Next>) {
        let mut room = vec![0u8; cache.shape().frame_max];
        let mut sent = Vec::new();
        while sent.len() < most {
            match cache.next_frame(answer, &mut room) {
                Next::Frame(frame) => {
                    sent.push(room[..frame.len].to_vec());
                    cache.frame_went(answer, &frame);
                }
                ended => return (sent, Some(ended)),
            }
        }
        (sent, None)
    }

    /// The frames an answer gives, in order.
    fn answer(cache: &mut ReplayPublisher<'_>) -> Vec<Vec<u8>> {
        let answer = cache.begin_answer().expect("a place among the answers");
        let (sent, ended) = send(cache, answer, usize::MAX);
        assert!(matches!(ended, Some(Next::Whole(_))));
        cache.leave_answer(answer);
        cache.end_answer();
        sent
    }

    /// Every held frame the release hands out, until it ends.
    fn drain(cache: &mut ReplayPublisher<'_>) -> Vec<Vec<u8>> {
        let mut out = vec![0u8; cache.shape().frame_max];
        let mut sent = Vec::new();
        while let Some((len, _)) = cache.next_held(&mut out) {
            sent.push(out[..len].to_vec());
        }
        sent
    }

    #[test]
    fn the_storage_is_the_rings_the_queue_and_one_latest_cell_per_instance() {
        let s = shape(4, 3, 10);
        assert_eq!(s.deferral_capacity(), 2);
        assert_eq!(
            s.storage_bytes(),
            Some(3 * 4 * (24 + 10) + 2 * (16 + 10) + 3 * (16 + 10))
        );
        assert_eq!(shape(1, 1, 1).deferral_capacity(), 1, "never below one");
        assert_eq!(shape(3, 1, 1).deferral_capacity(), 1);
        assert_eq!(shape(usize::MAX, 2, 1).storage_bytes(), None);
    }

    #[test]
    fn a_cache_is_refused_by_name_for_each_bad_shape() {
        let mut bytes = vec![0u8; 4096];
        assert_eq!(
            ReplayPublisher::new(&mut bytes, shape(0, 1, 4), DEPTH_MAX, false).err(),
            Some(CreateRefused::DepthOutOfRange)
        );
        assert_eq!(
            ReplayPublisher::new(
                &mut bytes,
                shape(crate::caps::REPLAY_DEPTH_MAX + 1, 1, 4),
                DEPTH_MAX,
                false
            )
            .err(),
            Some(CreateRefused::DepthOutOfRange)
        );
        assert_eq!(
            ReplayPublisher::new(&mut bytes, shape(1, 0, 4), DEPTH_MAX, false).err(),
            Some(CreateRefused::NoInstance)
        );
        assert_eq!(
            ReplayPublisher::new(&mut bytes, shape(1, 1, 0), DEPTH_MAX, false).err(),
            Some(CreateRefused::FrameMaxOutOfRange)
        );
        let s = shape(1, 2, 8);
        let mut short = vec![0u8; s.storage_bytes().unwrap() - 1];
        assert_eq!(
            ReplayPublisher::new(&mut short, s, DEPTH_MAX, false).err(),
            Some(CreateRefused::StorageShort)
        );
    }

    #[test]
    fn an_empty_cache_answers_no_frame() {
        let s = shape(2, 2, 4);
        let mut bytes = storage(s);
        let mut cache = ReplayPublisher::new(&mut bytes, s, DEPTH_MAX, false).unwrap();
        assert!(cache.is_empty());
        assert!(answer(&mut cache).is_empty());
        assert_eq!(cache.phase(), Phase::Releasing, "the answer is over");
        assert!(drain(&mut cache).is_empty());
        assert_eq!(cache.phase(), Phase::Idle);
    }

    /// The order is (time, instance, sequence) over every instance: an older frame of a later
    /// instance comes before a newer one of an earlier instance, and two frames of one time are
    /// told apart by instance, then by sequence.
    #[test]
    fn an_answer_lists_every_instance_in_time_instance_sequence_order() {
        let s = shape(3, 2, 4);
        let mut bytes = storage(s);
        let mut cache = ReplayPublisher::new(&mut bytes, s, DEPTH_MAX, false).unwrap();
        cache.record(0, 30, b"a30").unwrap();
        cache.record(1, 10, b"b10").unwrap();
        cache.record(0, 20, b"a20").unwrap();
        cache.record(1, 20, b"b20").unwrap();
        cache.record(0, 20, b"a2x").unwrap();
        assert_eq!(
            answer(&mut cache),
            vec![
                b"b10".to_vec(),
                b"a20".to_vec(),
                b"a2x".to_vec(),
                b"b20".to_vec(),
                b"a30".to_vec()
            ]
        );
    }

    #[test]
    fn a_full_ring_gives_up_its_oldest_frame_and_only_its_own() {
        let s = shape(2, 2, 4);
        let mut bytes = storage(s);
        let mut cache = ReplayPublisher::new(&mut bytes, s, DEPTH_MAX, false).unwrap();
        cache.record(1, 1, b"keep").unwrap();
        cache.record(0, 2, b"old").unwrap();
        cache.record(0, 3, b"mid").unwrap();
        cache.record(0, 4, b"new").unwrap();
        assert_eq!(
            answer(&mut cache),
            vec![b"keep".to_vec(), b"mid".to_vec(), b"new".to_vec()]
        );
        assert_eq!(cache.record(2, 5, b"x"), Err(RecordRefused::NoSuchInstance));
        assert_eq!(
            cache.record(0, 5, b"12345"),
            Err(RecordRefused::FrameTooLong)
        );
        assert_eq!(
            cache.counts().recorded,
            4,
            "a refused frame is not recorded"
        );
    }

    /// The shared admission: an instance outside the cache is refused as that before its frame
    /// is measured, and a frame as long as the cache's longest is recorded.
    #[test]
    fn a_frame_is_admitted_by_its_instance_then_its_length() {
        let s = shape(2, 2, 4);
        let mut bytes = storage(s);
        let mut cache = ReplayPublisher::new(&mut bytes, s, DEPTH_MAX, false).unwrap();
        assert_eq!(
            cache.record(2, 1, b"far too long"),
            Err(RecordRefused::NoSuchInstance)
        );
        assert!(
            cache.record(1, 1, b"four").is_ok(),
            "as long as the longest"
        );
        assert_eq!(cache.counts().recorded, 1);
    }

    /// An answer is of the rings as they stand when it begins: a frame recorded after that is not in
    /// it, even while it is still being sent, and is in the next. Turned red by a record that adds
    /// its frame to an answer under way.
    #[test]
    fn an_answer_is_of_the_rings_as_they_stood_when_it_began() {
        let s = shape(4, 1, 4);
        let mut bytes = storage(s);
        let mut cache = ReplayPublisher::new(&mut bytes, s, DEPTH_MAX, false).unwrap();
        cache.record(0, 1, b"one").unwrap();
        cache.record(0, 2, b"two").unwrap();
        let first = cache.begin_answer().unwrap();
        cache.record(0, 3, b"thr").unwrap();
        let (sent, _) = send(&mut cache, first, usize::MAX);
        assert_eq!(sent, vec![b"one".to_vec(), b"two".to_vec()]);
        cache.leave_answer(first);
        cache.end_answer();
        assert_eq!(answer(&mut cache).len(), 3, "the next answer has it");
    }

    /// Two answers go each at its own pace: the one that sent a frame and stopped takes nothing from
    /// the one that goes on, and goes on from where it was, though every frame of the rings was
    /// replaced meanwhile. The same frame is given until it went. Turned red by one place for all
    /// answers, a replaced frame lost while there is room for it, or a frame skipped or sent again
    /// once a record moved it.
    #[test]
    fn an_answer_that_stops_holds_up_no_other_and_loses_nothing() {
        let s = shape(2, 2, 4);
        let mut bytes = storage_keeping(s, s.ring_cells());
        let mut cache = ReplayPublisher::new(&mut bytes, s, DEPTH_MAX, false).unwrap();
        let frames: Vec<Vec<u8>> = (0..12u8).map(|at| vec![at; 1 + at as usize % 4]).collect();
        let record = |cache: &mut ReplayPublisher<'_>, at: usize| {
            cache.record(at % 2, at as u64, &frames[at]).unwrap();
        };
        (0..4).for_each(|at| record(&mut cache, at));
        let stopped = cache.begin_answer().unwrap();
        assert_eq!(send(&mut cache, stopped, 1).0, frames[..1]);
        let mut room = [0u8; 4];
        let Next::Frame(under_way) = cache.next_frame(stopped, &mut room) else {
            panic!("a second frame");
        };
        for at in 4..12 {
            record(&mut cache, at);
            let other = cache.begin_answer().unwrap();
            let (sent, ended) = send(&mut cache, other, usize::MAX);
            assert!(matches!(ended, Some(Next::Whole(_))));
            assert_eq!(sent, frames[at - 3..=at]);
            cache.leave_answer(other);
            cache.end_answer();
        }
        let Next::Frame(again) = cache.next_frame(stopped, &mut room) else {
            panic!("the second frame");
        };
        assert_eq!(room[..again.len], frames[1], "given again until it went");
        cache.frame_went(stopped, &under_way);
        let (sent, ended) = send(&mut cache, stopped, usize::MAX);
        assert!(matches!(ended, Some(Next::Whole(_))));
        assert_eq!(sent, frames[2..4], "the rest, once each and in order");
        assert_eq!(cache.kept, 0, "no frame is kept for no answer");
    }

    /// With no room left for the frames the rings give up, the answer that lags the furthest behind
    /// is cut and no other: one that began later has the whole of its own. Turned red by a cut of
    /// whoever needs the frame a record takes the place of.
    #[test]
    fn with_no_room_left_the_answer_furthest_behind_is_cut_alone() {
        let s = shape(2, 1, 4);
        let mut bytes = storage_keeping(s, 2);
        let mut cache = ReplayPublisher::new(&mut bytes, s, DEPTH_MAX, false).unwrap();
        let record = |cache: &mut ReplayPublisher<'_>, at: u8| {
            cache.record(0, at.into(), &[at]).unwrap();
        };
        (0..2).for_each(|at| record(&mut cache, at));
        let behind = cache.begin_answer().unwrap();
        (2..4).for_each(|at| record(&mut cache, at));
        let later = cache.begin_answer().unwrap();
        let mut room = [0u8; 4];
        assert!(
            matches!(cache.next_frame(behind, &mut room), Next::Frame(_)),
            "CONTROL: both of its frames are kept"
        );
        record(&mut cache, 4);
        assert_eq!(cache.next_frame(behind, &mut room), Next::Lost);
        let (sent, ended) = send(&mut cache, later, usize::MAX);
        assert_eq!(sent, [[2], [3]]);
        assert!(matches!(ended, Some(Next::Whole(_))));
        cache.leave_answer(behind);
        assert_eq!(cache.begin_answer(), Some(behind), "the next query's place");
        assert!(matches!(
            cache.next_frame(behind, &mut room),
            Next::Frame(_)
        ));
    }

    /// A cache over no more than the shape's storage keeps no frame: an answer is cut by the first
    /// record that takes the place of one it needs, and one that needs it no more is not. Turned red
    /// by a frame written past the storage, or an answer that goes on past a frame it never sent.
    #[test]
    fn with_no_room_at_all_an_answer_is_cut_by_the_record_over_its_frame() {
        let s = shape(1, 1, 4);
        let mut bytes = storage(s);
        let mut cache = ReplayPublisher::new(&mut bytes, s, DEPTH_MAX, false).unwrap();
        cache.record(0, 1, b"one").unwrap();
        let [sent, cut] = [(); 2].map(|()| cache.begin_answer().unwrap());
        assert_eq!(send(&mut cache, sent, 1).0, [b"one"]);
        cache.record(0, 2, b"two").unwrap();
        let mut room = [0u8; 4];
        assert!(matches!(cache.next_frame(sent, &mut room), Next::Whole(_)));
        assert_eq!(cache.next_frame(cut, &mut room), Next::Lost);
    }

    /// One thread at a time sends the answers, and one whose link has no room leaves the turn: the
    /// answer behind it goes on, the room of any link readies every one that waits, each from where it
    /// stopped, and the turn is free once none is ready. Turned red by a turn held for an answer that
    /// waits, one given twice or never given back, or a place another answer goes on from.
    #[test]
    fn an_answer_that_waits_for_room_leaves_the_turn_to_the_next() {
        let [first, second, third] = [0, 1, MOST_ANSWERS - 1].map(|at| Answer::at(at).unwrap());
        let mut line = AnswerLine::<u8>::new();
        assert_eq!(line.line_up(first, || Some((1, ()))), LinedUp::Turn);
        assert_eq!(line.line_up(second, || Some((2, 'b'))), LinedUp::Ready('b'));
        assert_eq!(line.line_up(third, || None::<(u8, ())>), LinedUp::Refused);
        let begun = Within::default();
        let at = Within {
            transfer: u64::MAX,
            pieces: 3,
        };
        line.waits(first, 1, at);
        assert_eq!(line.next_ready(), Some((second, 2, begun)));
        assert_eq!(line.next_ready(), None, "CONTROL: the first waits");
        assert!(line.room_came(), "the turn is the caller's");
        assert!(!line.room_came(), "and is given once");
        line.waits(second, 2, begun);
        assert!(!line.room_came(), "a room that comes while they are sent");
        assert_eq!(line.next_ready(), Some((first, 1, at)));
        assert_eq!(line.next_ready(), Some((second, 2, begun)));
        assert_eq!(line.next_ready(), None);
        assert!(!line.room_came(), "nothing waits");
        assert_eq!(line.line_up(third, || Some((3, ()))), LinedUp::Turn, "free");
    }

    /// As many answers are under way as a frame has bits for, and one more begins nothing: it is
    /// counted once its caller answers it with no frame. Turned red by a place given twice.
    #[test]
    fn an_answer_past_the_most_is_refused() {
        let s = shape(1, 1, 4);
        let mut bytes = storage(s);
        let mut cache = ReplayPublisher::new(&mut bytes, s, DEPTH_MAX, false).unwrap();
        for at in 0..MOST_ANSWERS {
            assert_eq!(cache.begin_answer().map(Answer::index), Some(at));
        }
        assert_eq!(cache.begin_answer(), None);
        assert_eq!(cache.counts().answers, MOST_ANSWERS as u64);
        cache.begin_no_frame();
        assert_eq!(cache.counts().answers, MOST_ANSWERS as u64 + 1);
        assert_eq!(Answer::at(MOST_ANSWERS), None);
    }

    #[test]
    fn with_the_policy_off_no_send_is_held_even_while_an_answer_is_in_progress() {
        let s = shape(2, 1, 4);
        let mut bytes = storage(s);
        let mut cache = ReplayPublisher::new(&mut bytes, s, DEPTH_MAX, false).unwrap();
        cache.begin_answer().unwrap();
        assert_eq!(cache.phase(), Phase::Serving);
        assert_eq!(
            cache.send(0, 1, b"p", SendKind::Periodic),
            Ok(Dispatch::Now)
        );
        assert_eq!(cache.send(0, 2, b"e", SendKind::Event), Ok(Dispatch::Now));
        cache.end_answer();
        assert!(drain(&mut cache).is_empty());
        assert_eq!(cache.held(), 0);
    }

    /// Held: the latest periodic frame of each instance, and the events in a queue of
    /// max(1, depth/2) that gives up its oldest. They go out oldest first once the last answer is
    /// over, and not while any answer is still out.
    #[test]
    fn with_the_policy_on_the_sends_wait_for_the_answer_and_go_out_oldest_first() {
        let s = shape(4, 2, 4);
        let mut bytes = storage(s);
        let mut cache = ReplayPublisher::new(&mut bytes, s, DEPTH_MAX, true).unwrap();
        assert_eq!(cache.send(0, 1, b"now", SendKind::Event), Ok(Dispatch::Now));
        cache.begin_answer().unwrap();
        // A second subscriber asks while the first answer is still out.
        cache.begin_answer().unwrap();
        assert_eq!(
            cache.send(0, 2, b"p0a", SendKind::Periodic),
            Ok(Dispatch::Held { replaced: false })
        );
        assert_eq!(
            cache.send(1, 3, b"e1", SendKind::Event),
            Ok(Dispatch::Deferred { overwrote: false })
        );
        assert_eq!(
            cache.send(0, 4, b"p0b", SendKind::Periodic),
            Ok(Dispatch::Held { replaced: true })
        );
        assert_eq!(
            cache.send(1, 5, b"e2", SendKind::Event),
            Ok(Dispatch::Deferred { overwrote: false })
        );
        assert_eq!(
            cache.send(0, 6, b"e3", SendKind::Event),
            Ok(Dispatch::Deferred { overwrote: true }),
            "a queue of depth/2 = 2 gives up its oldest, e1"
        );
        assert_eq!(cache.held(), 3);
        cache.end_answer();
        assert_eq!(cache.phase(), Phase::Serving, "one answer is still out");
        let mut out = [0u8; 4];
        assert_eq!(
            cache.next_held(&mut out),
            None,
            "nothing goes out while serving"
        );
        cache.end_answer();
        assert_eq!(cache.phase(), Phase::Releasing);
        assert_eq!(
            drain(&mut cache),
            vec![b"p0b".to_vec(), b"e2".to_vec(), b"e3".to_vec()]
        );
        assert_eq!(cache.phase(), Phase::Idle);
        assert_eq!(
            cache.send(0, 8, b"aft", SendKind::Periodic),
            Ok(Dispatch::Now)
        );
        let counts = cache.counts();
        assert_eq!(counts.deferred_overwritten, 1);
        assert_eq!(counts.periodic_replaced, 1);
        assert_eq!(counts.answers, 2);
        assert_eq!(counts.recorded, 7, "every send is recorded, held or not");
    }

    #[test]
    fn a_send_during_the_release_waits_behind_what_is_held() {
        let s = shape(6, 1, 4);
        let mut bytes = storage(s);
        let mut cache = ReplayPublisher::new(&mut bytes, s, DEPTH_MAX, true).unwrap();
        cache.begin_answer().unwrap();
        cache.send(0, 1, b"e1", SendKind::Event).unwrap();
        cache.send(0, 2, b"e2", SendKind::Event).unwrap();
        cache.end_answer();
        let mut out = [0u8; 4];
        let (len, _) = cache.next_held(&mut out).unwrap();
        assert_eq!(&out[..len], b"e1");
        assert_eq!(
            cache.send(0, 3, b"e3", SendKind::Event),
            Ok(Dispatch::Deferred { overwrote: false })
        );
        assert_eq!(drain(&mut cache), vec![b"e2".to_vec(), b"e3".to_vec()]);
        assert_eq!(cache.phase(), Phase::Idle);
    }

    #[test]
    fn a_new_answer_during_the_release_holds_the_rest_again() {
        let s = shape(2, 1, 4);
        let mut bytes = storage(s);
        let mut cache = ReplayPublisher::new(&mut bytes, s, DEPTH_MAX, true).unwrap();
        cache.begin_answer().unwrap();
        cache.send(0, 1, b"e1", SendKind::Event).unwrap();
        cache.end_answer();
        assert_eq!(cache.phase(), Phase::Releasing);
        cache.begin_answer().unwrap();
        assert_eq!(cache.phase(), Phase::Serving);
        let mut out = [0u8; 4];
        assert_eq!(cache.next_held(&mut out), None);
        assert_eq!(cache.held(), 1, "the held frame waits for the new answer");
        cache.end_answer();
        assert_eq!(drain(&mut cache), vec![b"e1".to_vec()]);
        assert_eq!(cache.phase(), Phase::Idle);
    }

    #[test]
    fn a_held_frame_too_long_for_the_buffer_is_given_up_and_the_release_still_ends() {
        let s = shape(2, 1, 4);
        let mut bytes = storage(s);
        let mut cache = ReplayPublisher::new(&mut bytes, s, DEPTH_MAX, true).unwrap();
        cache.begin_answer().unwrap();
        cache.send(0, 1, b"long", SendKind::Event).unwrap();
        cache.end_answer();
        let mut out = [0u8; 2];
        assert_eq!(cache.next_held(&mut out), None);
        assert_eq!(cache.phase(), Phase::Idle);
        assert_eq!(cache.counts().deferred_overwritten, 1);
    }

    /// A held frame is handed out with its kind, and one its caller gives up is counted as that kind
    /// is, nothing counted for one that went. Turned red by a kind told of the other, or by a frame
    /// given up uncounted.
    #[test]
    fn a_held_frame_given_up_is_counted_as_its_kind() {
        let s = shape(4, 1, 4);
        let mut bytes = storage(s);
        let mut cache = ReplayPublisher::new(&mut bytes, s, DEPTH_MAX, true).unwrap();
        cache.begin_answer().unwrap();
        cache.send(0, 1, b"e1", SendKind::Event).unwrap();
        cache.send(0, 2, b"p1", SendKind::Periodic).unwrap();
        cache.send(0, 3, b"e2", SendKind::Event).unwrap();
        cache.end_answer();
        let mut out = [0u8; 4];
        let mut kinds = Vec::new();
        while let Some((len, kind)) = cache.next_held(&mut out) {
            kinds.push(kind);
            if &out[..len] != b"e1" {
                cache.give_up(kind);
            }
        }
        assert_eq!(
            kinds,
            [SendKind::Event, SendKind::Periodic, SendKind::Event]
        );
        let counts = cache.counts();
        assert_eq!(
            (counts.deferred_overwritten, counts.periodic_replaced),
            (1, 1)
        );
    }

    #[test]
    fn an_answer_cut_is_counted_apart_from_its_end() {
        let s = shape(1, 1, 4);
        let mut bytes = storage(s);
        let mut cache = ReplayPublisher::new(&mut bytes, s, DEPTH_MAX, true).unwrap();
        cache.answer_was_short();
        assert_eq!(cache.counts().answers_short, 0, "no answer in progress");
        for cut in [true, false] {
            cache.begin_answer().unwrap();
            if cut {
                cache.answer_was_short();
            }
            assert_eq!(cache.phase(), Phase::Serving);
            cache.end_answer();
        }
        let counts = cache.counts();
        assert_eq!((counts.answers, counts.answers_short), (2, 1));
    }

    #[test]
    fn an_end_with_no_answer_changes_nothing() {
        let s = shape(1, 1, 1);
        let mut bytes = storage(s);
        let mut cache = ReplayPublisher::new(&mut bytes, s, DEPTH_MAX, true).unwrap();
        cache.end_answer();
        assert_eq!(cache.phase(), Phase::Idle);
        assert_eq!(cache.send(0, 0, b"x", SendKind::Event), Ok(Dispatch::Now));
    }
}
