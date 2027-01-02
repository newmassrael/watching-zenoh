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
//! # What an answer's link is owed
//!
//! A link that is answered may be passed over by the message's sends ([`ReplayPublisher::begin_answer`]
//! with its number): a send goes to every other link at once, whatever that one takes, and the frame
//! is owed to it. The rings have the frame already, so nothing is copied: a second word of the frame
//! says, a bit for each such link, whom it has yet to be sent to, and it is moved out of the ring like
//! one an answer needs. The caller sends the link what it is owed, oldest first by sequence
//! ([`ReplayPublisher::next_owed`]), and once nothing is left and no send is under way the link is
//! passed over no more ([`ReplayPublisher::may_let_go`]), so each frame reaches it once. Of several
//! answers to one link the last is behind them all: it is of the frames the link was still owed, and
//! the sends from then on are owed behind it.
//!
//! Under the `replay-serve-holds-sends` policy the link is sent what it is owed once its answers are
//! over, so no newer frame reaches a subscriber before the replay that precedes it, and of a PERIODIC
//! send only the latest frame of its instance is owed, and of the EVENT sends the latest
//! `max(1, depth / 2)`. Under `off` it is sent that at once, as far as
//! it has room. Where the storage for the frames that left their rings is full, the oldest frame that
//! is owed and that no answer needs is given up, and counted.
//!
//! An answer whose link cannot be told apart is one to every link: under the policy the sends are
//! owed to all of them, and go out once the last such answer is over. The phases are the
//! `replay_serving` machine (`sources/session/replay_serving.scxml`): Idle, Serving, and Releasing
//! while the answers are over and a link is owed something still.
//!
//! # What is the host's
//!
//! The cache performs no I/O and reads no clock. Its storage is one byte area the caller gives,
//! [`Shape::storage_bytes`] long or longer, which the cache owns for its life: the rings, written when
//! it is made, and past them the frames kept for the answers under way and the links that are owed
//! them, each cell a little-endian header and room for one frame. The tables are keyed by
//! instance and by sequence, which a statechart cannot hold; they are this sans-I/O host, and the
//! machine says only when sends are held and when they are released.

use core::mem::MaybeUninit;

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
/// holds no frame), the answers that have yet to send the frame (u32), a bit each, and whom it is owed
/// to beside them (u64: [`Owed`]'s bits and [`PERIODIC`]).
const RING_HEADER: usize = 32;
/// The header of a frame kept out of its ring: a ring cell's, and the instance (u32). One that no
/// answer needs and that is owed to none is a free cell.
const KEPT_HEADER: usize = 36;

/// The bit of a frame owed to every link.
const ALL: u64 = 1 << u32::BITS;
/// The bits that say whom a frame is owed to.
const OWED: u64 = ALL | u32::MAX as u64;
/// The bit of a frame that was sent on a period.
const PERIODIC: u64 = ALL << 1;
/// Where a frame every link is owed keeps, from this bit up, to how many links without an answer of
/// their own it was to go as it was recorded ([`ReplayPublisher::send`]): each is counted if it is
/// given up.
const OTHERS_AT: u32 = 34;
const OTHERS_MOST: u32 = u32::MAX >> (OTHERS_AT - u32::BITS);

/// How many events a link was to have are lost as those `to` says give up a frame owed as `owed`.
const fn missed_by(owed: u64, to: u64) -> u64 {
    let given = owed & to & OWED;
    let links = (given & !ALL).count_ones() as u64;
    if given & ALL == 0 {
        links
    } else {
        links.saturating_add(owed >> OTHERS_AT)
    }
}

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
    /// How many bytes of storage the rings of this shape take, the least a cache is made over, or
    /// `None` when the count overflows.
    pub fn storage_bytes(&self) -> Option<usize> {
        self.instances
            .checked_mul(self.depth)?
            .checked_mul(RING_HEADER.checked_add(self.frame_max)?)
    }

    /// How many ring cells there are: one per frame every instance keeps.
    pub fn ring_cells(&self) -> usize {
        self.instances.saturating_mul(self.depth)
    }

    /// How many event sends are held for one link: `max(1, depth / 2)`.
    pub fn queue_len(&self) -> usize {
        self.depth.checked_div(2).unwrap_or(0).max(1)
    }

    // The cells' widths and offsets below are terms of `storage_bytes`, which a cache is made
    // only when it does not overflow: the saturating forms are the exact ones.
    fn ring_cell(&self) -> usize {
        RING_HEADER.saturating_add(self.frame_max)
    }

    /// The bytes one frame kept out of its ring takes past [`Self::storage_bytes`].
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

/// Whom a frame is owed to that its send did not take there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owed {
    /// The link of this answer, which the sends pass over.
    Link(Answer),
    /// Every link: the sends wait for answers whose links cannot be told apart.
    All,
}

impl Owed {
    const fn bit(self) -> u64 {
        match self {
            Self::Link(answer) => answer.bit() as u64,
            Self::All => ALL,
        }
    }
}

/// A frame that is owed, copied out for the caller, which says what became of it
/// ([`ReplayPublisher::owed_went`]).
#[derive(Debug, PartialEq, Eq)]
pub struct OwedFrame {
    /// Its bytes in the room it was copied into, the first ones.
    pub len: usize,
    /// Whether it is the frame handed out before this for the same link, which the caller did not
    /// say the end of. Where it is not, that frame is gone.
    pub again: bool,
    /// Of one every link is owed, [`Sent::as_of`].
    pub as_of: u32,
    seq: u64,
    periodic: bool,
    /// What giving it up counts for those it is handed out for ([`missed_by`]).
    missed: u64,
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
    /// One of a message sent on a period: while the sends are held a link is owed only the latest of
    /// its instance.
    Periodic,
    /// One sent when something happened: a link is owed each.
    Event,
}

/// What became of a frame recorded through [`ReplayPublisher::send`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dispatch {
    /// No link waits for it to be sent behind an answer.
    Now,
    /// A periodic frame, held for a link that is answered as its instance's latest.
    Held {
        /// Whether an earlier one of its instance will not go to such a link.
        replaced: bool,
    },
    /// An event frame, held for a link that is answered.
    Deferred {
        /// Whether an earlier event was given up for it.
        overwrote: bool,
    },
}

/// What the caller does with a frame it recorded through [`ReplayPublisher::send`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sent {
    /// Send it now, to every link that is not passed over, and say so once that returned
    /// ([`ReplayPublisher::send_went`]).
    pub goes: bool,
    /// What its sender is told.
    pub told: Dispatch,
    /// By which it passes a link over, where the number that link's answer began with is no later
    /// ([`ReplayPublisher::begin_answer`]): 0 for one that passes none over.
    pub as_of: u32,
}

/// What the cache counts, each saturating.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    /// Frames recorded.
    pub recorded: u64,
    /// Event frames that a link was owed and will not be sent, once for each such link: the storage
    /// had no place for one more, or the link was gone or refused it. One owed to every link
    /// ([`Owed::All`]) counts one for each link it was to go to as it was recorded that has no answer
    /// of its own, which the host says ([`ReplayPublisher::send`]).
    pub deferred_overwritten: u64,
    /// Periodic frames that a link was owed and will not be sent, counted as the events are: replaced
    /// by a later one of their instance, or as an event's.
    pub periodic_replaced: u64,
    /// Answers begun.
    pub answers: u64,
    /// Answers whose requester was not sent the whole with the final behind it.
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

    // The release is the host's loop over what is owed (`ReplayPublisher::next_owed`), which asks
    // which answers are over, so the duty itself carries nothing.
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

/// What an answer knows of its link.
#[derive(Clone, Copy, Default)]
pub struct OfLink {
    /// The number of the link, 0 for none.
    link: u64,
    /// The number, among those begun with a link, of the first answer of those that stand for it without
    /// a break: from which on sends pass it over.
    from: u32,
    /// How many of the sends that were under way as that began are so still: they go to the link by
    /// themselves, and it is sent nothing it is owed before then. Apart from their frames, which later
    /// ones take the places of meanwhile.
    ahead: u32,
    /// The sequence of the frame handed out for the link, while it is not told the end of
    /// ([`ReplayPublisher::handed`]).
    handed: u64,
}

/// The replay cache of one message, over the caller's storage.
pub struct ReplayPublisher<'a> {
    storage: &'a mut [u8],
    shape: Shape,
    holds_sends: bool,
    /// Whether the sends are held now: from an answer's start until no link is owed anything.
    holding: bool,
    answers_in_progress: u32,
    /// Those of them whose link cannot be told apart.
    unlinked: u32,
    /// The number of the last answer begun with a link, and that the frame has which was handed out last
    /// for every link.
    begun: u32,
    handed_as: u32,
    /// The answers whose frames go, a bit each, as the sets below.
    answering: u32,
    /// Those of them a frame is gone of ([`Next::Lost`]).
    lost: u32,
    /// The answers begun with a link, until their places are taken again.
    linked: u32,
    /// Those of them that did not send the whole.
    short: u32,
    /// Those of them whose link the sends pass over, over or not.
    standing: u32,
    /// Those of these that are over.
    over: u32,
    /// Those of these that the sends from now on are owed for: the last one begun of each link.
    owing: u32,
    /// Those whose link went before they began.
    gone: u32,
    links: [OfLink; MOST_ANSWERS],
    /// Those whose run began and was handed nothing since ([`Self::run_begins`]).
    begins: u32,
    /// Whose oldest frame was handed out and is not told the end of, as [`Owed`]'s bits. It stays the
    /// oldest until then, so its sequence says which it is, wherever it lies: of each link in
    /// [`OfLink::handed`], and of the one every link is owed here.
    handed: u64,
    handed_to_all: u64,
    /// How many sends are recorded and not told the end of ([`Self::send_went`]).
    sending: u32,
    /// Nothing more is recorded, so nothing that is owed waits for an answer.
    closing: bool,
    /// How many frames the storage past the shape's has room for.
    kept_room: usize,
    /// How many cells of that room, from the first on, may hold a frame an answer needs.
    kept: usize,
    next_seq: u64,
    counts: Counts,
    engine: ReplayServingMachine<ServingBinding>,
    /// How often a frame was asked whom it is owed to.
    #[cfg(test)]
    looks: core::cell::Cell<usize>,
}

/// Each answer of `answers`, a bit each.
pub fn each_answer(answers: u32) -> impl Iterator<Item = Answer> {
    (0..u32::BITS)
        .map(Answer)
        .filter(move |answer| answers & answer.bit() != 0)
}

/// What a cache is made of, once nothing about it is refused any more ([`ReplayPublisher::admit`]):
/// the cache is long, so it is written where it stays and not in a frame on its way there.
pub struct Admitted<'a> {
    storage: &'a mut [u8],
    shape: Shape,
    holds_sends: bool,
    /// How many of the storage's bytes the shape's rings take.
    need: usize,
    kept_room: usize,
}

impl<'a> Admitted<'a> {
    /// The cache, empty, written whole at `at`, its rings cleared.
    pub fn write_at(self, at: &mut MaybeUninit<ReplayPublisher<'a>>) {
        let Self {
            storage,
            shape,
            holds_sends,
            need,
            kept_room,
        } = self;
        if let Some(rings) = storage.get_mut(..need) {
            rings.fill(0);
        }
        crate::write_fields!(at.as_mut_ptr(), ReplayPublisher {
            storage: storage,
            shape: shape,
            holds_sends: holds_sends,
            holding: false,
            answers_in_progress: 0,
            unlinked: 0,
            begun: 0,
            handed_as: 0,
            answering: 0,
            lost: 0,
            linked: 0,
            short: 0,
            standing: 0,
            over: 0,
            owing: 0,
            gone: 0,
            begins: 0,
            handed: 0,
            handed_to_all: 0,
            sending: 0,
            closing: false,
            kept_room: kept_room,
            kept: 0,
            next_seq: 0,
            counts: Counts::default(),
            engine: serving_engine(),
            #[cfg(test)]
            looks: core::cell::Cell::new(0),
        } in_place {
            links => |links: *mut [OfLink; MOST_ANSWERS]| {
                for place in 0..MOST_ANSWERS {
                    // SAFETY: one of the array's places, each written once.
                    unsafe { links.cast::<OfLink>().add(place).write(OfLink::default()) };
                }
            },
        });
    }
}

/// The engine of a cache that serves nothing yet.
fn serving_engine() -> ReplayServingMachine<ServingBinding> {
    let mut engine = ReplayServingMachine::new(ReplayServingPolicy::new_with_checked_session_id(
        SERVING_SESSION_ID,
        ServingBinding {
            duties: DutyOutbox::default(),
        },
    ));
    // W3C SCXML 3.3: enter the initial `Idle` leaf, which asks for nothing.
    engine.initialize().unwrap_or_else(|never| match never {});
    let _ = engine.policy().actions().duties.take();
    engine
}

impl<'a> ReplayPublisher<'a> {
    /// A cache of `shape` over `storage`, empty, as [`Self::admit`] judges it.
    pub fn new(
        storage: &'a mut [u8],
        shape: Shape,
        depth_max: crate::limit_binding::Quota,
        holds_sends: bool,
    ) -> Result<Self, CreateRefused> {
        let admitted = Self::admit(storage, shape, depth_max, holds_sends)?;
        let mut made = MaybeUninit::uninit();
        admitted.write_at(&mut made);
        // SAFETY: written whole just above.
        Ok(unsafe { made.assume_init() })
    }

    /// What a cache of `shape` over `storage` is made of. `depth_max` is the `REPLAY_DEPTH_MAX` of
    /// the session limits the cache is made under, and `holds_sends` the `replay-serve-holds-sends`
    /// policy of that session's snapshot. What `storage` has past [`Shape::storage_bytes`] keeps, a
    /// [`Shape::kept_cell`] each, the frames still needed or owed as the rings give them up: with as
    /// many as the rings have cells one answer that lags behind is never cut. None of `storage` is
    /// written yet, so neither does a refusal.
    pub fn admit(
        storage: &'a mut [u8],
        shape: Shape,
        depth_max: crate::limit_binding::Quota,
        holds_sends: bool,
    ) -> Result<Admitted<'a>, CreateRefused> {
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
        let Some(past) = storage.len().checked_sub(need) else {
            return Err(CreateRefused::StorageShort);
        };
        Ok(Admitted {
            storage,
            shape,
            holds_sends,
            need,
            kept_room: past.checked_div(shape.kept_cell()).unwrap_or(0),
        })
    }

    /// Give the storage back to whoever lent it: the cache stands no more ([`Self::stands`]), and
    /// its owner asks nothing else of it.
    pub fn storage_goes_back(&mut self) {
        self.storage = &mut [];
    }

    /// Whether the cache still has its storage, which is never of no bytes.
    pub fn stands(&self) -> bool {
        !self.storage.is_empty()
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
                .ring_at(self.shape.ring_cells())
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

    fn owed_at(&self, place: usize) -> u64 {
        #[cfg(test)]
        self.looks.set(self.looks.get().saturating_add(1));
        self.u64_at(self.place_at(place).saturating_add(24))
    }

    fn set_owed(&mut self, place: usize, owed: u64) {
        let at = self.place_at(place).saturating_add(24);
        write_u64(self.storage, at, owed);
    }

    /// Whether no answer needs the frame at `place` and none is owed it.
    fn is_free(&self, place: usize) -> bool {
        self.needed(place) == 0 && self.owed_at(place) & OWED == 0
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

    /// Record `frame`, sent at `time` on instance `instance`, and give its sequence number. The
    /// oldest frame of a full ring is given up for it. It is an answer's alone, and owed to no link.
    pub fn record(
        &mut self,
        instance: usize,
        time: u64,
        frame: &[u8],
    ) -> Result<u64, RecordRefused> {
        self.record_owed(instance, time, frame, 0)
    }

    /// [`Self::record`], the frame owed as the bits `owed` say.
    fn record_owed(
        &mut self,
        instance: usize,
        time: u64,
        frame: &[u8],
        owed: u64,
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
        if self.holding && owed & PERIODIC != 0 {
            self.replace_periodic(instance);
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
        write_u64(bytes, at.saturating_add(24), owed);
        write_bytes(bytes, at.saturating_add(RING_HEADER), frame);
        self.counts.recorded = self.counts.recorded.saturating_add(1);
        Ok(seq)
    }

    /// Record `frame` as [`ReplayPublisher::record`] does, and say whether it goes out now: to every
    /// link that is not passed over, but where the sends wait for an answer whose link cannot be told
    /// apart, which holds each for every link.
    ///
    /// Of one held for every link, `others` is asked, with the number by which a send passes a link over
    /// ([`Sent::as_of`]), to how many links a send made now would go.
    pub fn send(
        &mut self,
        instance: usize,
        time: u64,
        frame: &[u8],
        kind: SendKind,
        others: impl FnOnce(u32) -> u32,
    ) -> Result<Sent, RecordRefused> {
        let before = self.counts;
        let for_all = self.holds_for_all();
        let mut owed = u64::from(self.owing);
        if for_all {
            owed |= ALL | u64::from(others(self.begun).min(OTHERS_MOST)) << OTHERS_AT;
        }
        if kind == SendKind::Periodic {
            owed |= PERIODIC;
        }
        self.record_owed(instance, time, frame, owed)?;
        if !for_all {
            self.sending = self.sending.saturating_add(1);
        }
        if self.holding && kind == SendKind::Event {
            for to in 0..=u32::BITS {
                let to = 1_u64 << to;
                if owed & to != 0 {
                    self.keep_the_latest(to);
                }
            }
            self.give_back();
        }
        let told = match kind {
            _ if !self.holding => Dispatch::Now,
            SendKind::Periodic => Dispatch::Held {
                replaced: self.counts.periodic_replaced != before.periodic_replaced,
            },
            SendKind::Event => Dispatch::Deferred {
                overwrote: self.counts.deferred_overwritten != before.deferred_overwritten,
            },
        };
        Ok(Sent {
            goes: !for_all,
            told,
            as_of: self.begun,
        })
    }

    /// Whether a frame recorded now is held for every link: [`Self::send`] then asks to how many.
    pub fn holds_for_all(&self) -> bool {
        self.holding && (self.unlinked != 0 || self.owed_to_any() & ALL != 0)
    }

    /// The number by which a send made now passes a link over ([`Sent::as_of`]).
    pub fn numbered(&self) -> u32 {
        self.begun
    }

    /// The send of `sent`, which [`Self::send`] said goes, returned, whatever it came to.
    pub fn send_went(&mut self, sent: &Sent) {
        self.sending = self.sending.saturating_sub(1);
        for of in &mut self.links {
            // Recorded before that answer began, the numbers going round.
            if sent.as_of.wrapping_sub(of.from) > u32::MAX / 2 {
                of.ahead = of.ahead.saturating_sub(1);
            }
        }
    }

    /// Whom any frame is owed to, every link among them while the one handed out for all is on its way,
    /// given up or not.
    fn owed_to_any(&self) -> u64 {
        let on_its_way = self.handed & ALL;
        (0..self.places()).fold(on_its_way, |owed, place| owed | self.owed_at(place)) & OWED
    }

    /// Where the oldest frame lies that is owed as the bit `to` says.
    fn oldest_owed(&self, to: u64) -> Option<usize> {
        (0..self.places())
            .filter(|&place| self.owed_at(place) & to != 0)
            .min_by_key(|&place| self.place_seq(place))
    }

    /// Where the frame lies that those `to` says are sent next. A frame that goes to a link by itself,
    /// having been under way as its answer began ([`OfLink::ahead`]) or being sent to every link, is
    /// ahead of all that link is owed; what every link is owed passes over those that have an answer. A
    /// cache that closes waits for no such send: a program puts on none it drops elsewhere, so the one that
    /// may be under way is the one whose callback closes it, and returns once it is closed.
    fn next_place(&self, to: u64) -> Option<usize> {
        let next = self.oldest_owed(to)?;
        let ahead = self.is_behind_a_send(to)
            || (self.handed & ALL != 0 && self.handed_to_all < self.place_seq(next));
        (!ahead || self.handed & to != 0).then_some(next)
    }

    /// Whether a send that was under way as the answer of the link `to` says began is so still.
    fn is_behind_a_send(&self, to: u64) -> bool {
        let of = self.links.get(to.trailing_zeros() as usize);
        !self.closing && u64::from(self.standing) & to != 0 && of.is_some_and(|of| of.ahead != 0)
    }

    /// Whose frame at `place` was handed out and is not told the end of: each has its oldest so.
    fn handed_at(&self, place: usize) -> u64 {
        let mut left = self.owed_at(place) & self.handed;
        let mut handed = 0;
        while left != 0 {
            let to = left & left.wrapping_neg();
            left &= !to;
            let of = self.links.get(to.trailing_zeros() as usize);
            if of.map_or(self.handed_to_all, |of| of.handed) == self.place_seq(place) {
                handed |= to;
            }
        }
        handed
    }

    /// The frame at `place` is not sent to those `to` says, which are owed it. One that is handed out may
    /// be on its way for all that, so it stays ahead of the later ones until it is told the end of
    /// ([`Self::owed_went`]) or the next is asked for ([`Self::next_owed`]).
    fn give_up(&mut self, place: usize, to: u64) {
        let owed = self.owed_at(place);
        self.set_owed(place, owed & !(to & OWED));
        let count = self.given_up(owed & PERIODIC != 0);
        *count = count.saturating_add(missed_by(owed, to));
    }

    /// The count of the frames given up that are `periodic`, or else events.
    fn given_up(&mut self, periodic: bool) -> &mut u64 {
        if periodic {
            &mut self.counts.periodic_replaced
        } else {
            &mut self.counts.deferred_overwritten
        }
    }

    /// Of the events held for the one `to` says, the latest [`Shape::queue_len`] stay. One that began to
    /// go out is held no more, and is not among them.
    fn keep_the_latest(&mut self, to: u64) {
        loop {
            let held = (0..self.places()).filter(|&place| {
                self.owed_at(place) & (to | PERIODIC) == to && self.handed_at(place) & to == 0
            });
            let (count, oldest) = held.fold((0_usize, None), |(count, oldest), place| {
                let older = oldest.is_none_or(|of| self.place_seq(place) < self.place_seq(of));
                (
                    count.saturating_add(1),
                    if older { Some(place) } else { oldest },
                )
            });
            match oldest {
                Some(place) if count > self.shape.queue_len() => self.give_up(place, to),
                _ => return,
            }
        }
    }

    /// The periodic frames of `instance` go to no one who is owed them, a later one being recorded.
    fn replace_periodic(&mut self, instance: usize) {
        for place in 0..self.places() {
            let owed = self.owed_at(place);
            let (_, of, _) = self.order_key(place);
            if of == instance && owed & PERIODIC != 0 && owed & OWED != 0 {
                self.give_up(place, !self.handed_at(place));
            }
        }
        self.give_back();
    }

    /// How many frames are owed to a link.
    pub fn held(&self) -> usize {
        (0..self.places())
            .filter(|&place| self.owed_at(place) & OWED != 0)
            .count()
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

    /// Move the frame of the ring cell `cell`, which a record takes, to where those that have yet to
    /// send it find it. With no room left [`Self::make_room`] gives one up.
    fn keep(&mut self, cell: usize) {
        while !self.is_free(cell) {
            let cells = self.shape.ring_cells();
            let free = (cells..self.places()).find(|&place| self.is_free(place));
            let place = match free {
                Some(place) => place,
                None if self.kept < self.kept_room => self.places(),
                None => {
                    self.make_room(cell);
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

    /// Give up the oldest frame, of those kept out of the rings and that of `cell`, that no answer
    /// needs and that no link has a part of. With none, the answers that need the oldest frame kept
    /// are cut, which lag the furthest behind; and with no answer either, a frame a link has a part
    /// of is given up, one that waits for every link last.
    fn make_room(&mut self, cell: usize) {
        let places = core::iter::once(cell).chain(self.shape.ring_cells()..self.places());
        let oldest = |of: &dyn Fn(usize) -> bool| {
            places
                .clone()
                .filter(|&place| of(place))
                .min_by_key(|&place| self.place_seq(place))
        };
        let owed_alone = |place| self.needed(place) == 0;
        if let Some(place) = oldest(&|place| owed_alone(place) && self.handed_at(place) == 0) {
            self.give_up(place, OWED);
        } else if let Some(place) = oldest(&|place| place != cell && !owed_alone(place))
            .or_else(|| oldest(&|place| !owed_alone(place)))
        {
            self.cut(self.needed(place));
        } else if let Some(place) =
            oldest(&|place| self.handed_at(place) & ALL == 0).or_else(|| oldest(&|_| true))
        {
            self.give_up(place, OWED);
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

    /// The cells past the last kept frame that is needed or owed are looked at no more.
    fn give_back(&mut self) {
        while let Some(last) = self.kept.checked_sub(1) {
            if !self.is_free(self.shape.ring_cells().saturating_add(last)) {
                return;
            }
            self.kept = last;
        }
    }

    /// A place for the answer to a query, which then begins ([`Self::begin_answer`]): `None` where
    /// [`MOST_ANSWERS`] are under way or have a link that is owed something. It is let go of by
    /// [`Self::leave_answer`].
    ///
    /// No send passes its link over before it begins.
    pub fn take_place(&mut self) -> Option<Answer> {
        let taken = self.answering | self.standing;
        let answer = Answer::at((!taken).trailing_zeros() as usize)?;
        self.answering |= answer.bit();
        for set in [&mut self.linked, &mut self.short, &mut self.gone] {
            *set &= !answer.bit();
        }
        Some(answer)
    }

    /// `answer` begins, of every frame the rings hold now. Where `link` is the number of its link the
    /// sends pass that over from the number this gives on, and it is over by [`Self::answer_over`]; an answer whose
    /// link cannot be told apart has a zero, and is over by [`Self::end_answer`].
    ///
    /// What the link is owed and what it is passed over for are the one decision of this call: a send
    /// recorded before goes there by itself, whenever it does, and one from here on is owed there. What is
    /// owed goes behind this answer, though this has it too: who asked for this one need not be who hears
    /// the sends. Where an earlier one stands that is what that was owed, and the frames held for every
    /// link, none of which went; and it is passed over from that one's number on, which every one of the
    /// link has, with the sends that were ahead of that.
    pub fn begin_answer(&mut self, answer: Answer, link: u64) -> u32 {
        self.begin();
        let bit = u64::from(answer.bit());
        let mut from = 0;
        if link == 0 {
            self.unlinked = self.unlinked.saturating_add(1);
        } else {
            self.begun = self.begun.checked_add(1).unwrap_or(1);
            let before = self.standing & self.on_link(link);
            for place in 0..self.places() {
                let mut owed = self.owed_at(place);
                let handed = self.handed_at(place);
                let moves = u64::from(before) & owed & !handed;
                let from_all = before == 0 && owed & !handed & ALL != 0;
                if moves != 0 || from_all {
                    owed = owed & !moves | bit;
                }
                // A link that is owed on its own from here is counted on its own, not among the others.
                if from_all && owed >> OTHERS_AT != 0 {
                    owed = owed.saturating_sub(1 << OTHERS_AT);
                }
                self.set_owed(place, owed);
            }
            let first = each_answer(before).find_map(|of| self.links.get(of.index()).copied());
            let of_link = first.unwrap_or(OfLink {
                link,
                from: self.begun,
                ahead: self.sending,
                handed: 0,
            });
            from = of_link.from;
            if let Some(of) = self.links.get_mut(answer.index()) {
                *of = of_link;
            }
            self.linked |= answer.bit();
            self.standing |= answer.bit();
            self.owing = self.owing & !before | answer.bit();
        }
        for cell in 0..self.shape.ring_cells() {
            if self.ring_full(cell) {
                self.set_needed(cell, self.needed(cell) | answer.bit());
            }
        }
        if self.gone & self.linked & answer.bit() != 0 {
            self.link_gone(answer);
        }
        from
    }

    /// An answer begins that gives no frame, for a query that can be kept for no place, and is over by
    /// [`Self::end_answer`].
    pub fn begin_no_frame(&mut self) {
        self.begin();
        self.unlinked = self.unlinked.saturating_add(1);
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

    /// The answers whose link has the number `link`, whether it stands or not.
    fn on_link(&self, link: u64) -> u32 {
        (0..u32::BITS)
            .zip(&self.links)
            .filter(|(_, of)| of.link == link)
            .fold(0, |answers, (at, _)| answers | Answer(at).bit())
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

    /// `answer` sends nothing more, `whole` or not: its place is the next query's once its link is
    /// owed nothing. Whether it began with a link, by which it is over ([`Self::answer_over`]).
    pub fn leave_answer(&mut self, answer: Answer, whole: bool) -> bool {
        self.need_no_more(answer.bit());
        self.answering &= !answer.bit();
        self.lost &= !answer.bit();
        if !whole {
            self.short |= answer.bit();
        }
        self.linked & answer.bit() != 0
    }

    /// The final of `answer`, one with a link, was sent, or never will be: counted as short where it
    /// was `cut` or did not send the whole. Told again it changes nothing.
    pub fn answer_over(&mut self, answer: Answer, cut: bool) {
        if self.standing & !self.over & answer.bit() == 0 {
            return;
        }
        self.over |= answer.bit();
        self.count_over(cut || self.short & answer.bit() != 0);
    }

    /// An answer with no link is over: its final was sent, or it was given up; `cut` where the final
    /// did not leave behind the whole. An end with no such answer in progress changes nothing.
    pub fn end_answer(&mut self, cut: bool) {
        if self.unlinked == 0 {
            return;
        }
        self.unlinked = self.unlinked.saturating_sub(1);
        self.count_over(cut);
    }

    fn count_over(&mut self, short: bool) {
        self.counts.answers_short = self.counts.answers_short.saturating_add(short.into());
        self.answers_in_progress = self.answers_in_progress.saturating_sub(1);
        if self.answers_in_progress == 0 {
            let _ = self.drive(ReplayServingEvent::AnswerEnded);
        }
        self.release_ends();
    }

    /// The release is over once no link is passed over and none is owed anything.
    fn release_ends(&mut self) {
        if self.phase() == Phase::Releasing && self.standing == 0 && self.owed_to_any() == 0 {
            self.holding = false;
            let _ = self.drive(ReplayServingEvent::Released);
        }
    }

    /// Whether `to` is sent what it is owed now: at once where the sends are not held, and else once
    /// its answers are over. A frame a link may have a part of goes on whatever began since.
    fn is_sent_to(&self, to: Owed) -> bool {
        self.handed & to.bit() != 0
            || match to {
                Owed::All => self.closing || self.unlinked == 0,
                Owed::Link(answer) => {
                    let beside = self.beside(answer);
                    // One an earlier answer's sends stopped in is older than all of this one's.
                    self.handed & u64::from(beside) == 0
                        && (self.closing || !self.holds_sends || beside & !self.over == 0)
                }
            }
    }

    /// Whether every link is owed a frame that is sent now.
    pub fn is_due_to_all(&self) -> bool {
        self.holding && self.owed_to_any() & ALL != 0 && self.is_sent_to(Owed::All)
    }

    /// The answers of `answer`'s link that stand, itself among them.
    fn beside(&self, answer: Answer) -> u32 {
        let link = self.links.get(answer.index()).map_or(0, |of| of.link);
        self.standing & self.on_link(link)
    }

    /// A run for the link of `answer` began, by which alone what stopped there goes on. Until it is handed
    /// a frame, that link is among those of [`Self::due`]: a run that finds the room to send from in use
    /// ends with nothing sent, and is asked for again by who had it.
    pub fn run_begins(&mut self, answer: Answer) {
        self.begins |= answer.bit();
    }

    /// The oldest frame `to` is owed, copied into `room`, which has the bytes of the longest, for the
    /// caller to send with the cache let go of. Until it said what became of it
    /// ([`Self::owed_went`]) the same one is handed out, and is not given up for another but where the
    /// storage has room for no frame else. `None` where nothing is owed, or waits for an answer.
    pub fn next_owed(&mut self, to: Owed, room: &mut [u8]) -> Option<OwedFrame> {
        if !self.is_sent_to(to) {
            return None;
        }
        let next = self.next_place(to.bit());
        let again = self.handed & to.bit() != 0;
        if again && next.is_none_or(|place| self.handed_at(place) & to.bit() == 0) {
            // Asked for by who was handed the last one: given up meanwhile, it goes no more, and what is
            // sent next is what would be with none handed out.
            self.handed &= !to.bit();
            self.release_ends();
            return self.next_owed(to, room);
        }
        let place = next?;
        let frame = self.frame(place);
        let len = frame.len();
        room.get_mut(..len)?.copy_from_slice(frame);
        let seq = self.place_seq(place);
        let owed = self.owed_at(place);
        self.handed |= to.bit();
        match self.links.get_mut(to.bit().trailing_zeros() as usize) {
            Some(of) => of.handed = seq,
            None => self.handed_to_all = seq,
        }
        // The bit of every link is past the answers'.
        self.begins &= !(to.bit() as u32);
        if to == Owed::All && !again {
            self.handed_as = self.begun;
        }
        Some(OwedFrame {
            as_of: self.handed_as,
            len,
            again,
            seq,
            periodic: owed & PERIODIC != 0,
            missed: missed_by(owed, to.bit()),
        })
    }

    /// `frame` was `sent` to those of `to`, or never will be, which is counted. One that went though it
    /// was given up as it was being sent is counted no more.
    pub fn owed_went(&mut self, to: Owed, frame: &OwedFrame, sent: bool) {
        let of = self.links.get(to.bit().trailing_zeros() as usize);
        if of.map_or(self.handed_to_all, |of| of.handed) == frame.seq {
            self.handed &= !to.bit();
        }
        let place = self.oldest_owed(to.bit());
        let Some(place) = place.filter(|&place| self.place_seq(place) == frame.seq) else {
            if sent {
                let count = self.given_up(frame.periodic);
                *count = count.saturating_sub(frame.missed);
            }
            self.release_ends();
            return;
        };
        if sent {
            self.set_owed(place, self.owed_at(place) & !to.bit());
        } else {
            self.give_up(place, to.bit());
        }
        self.give_back();
        self.release_ends();
    }

    /// The answers whose links have something to be sent, or may be passed over no more, a bit each:
    /// a link that has a part of a frame is not among them, as its sends go on by themselves, but where a
    /// run of it came to nothing ([`Self::run_begins`]).
    pub fn due(&self) -> u32 {
        if self.standing == 0 {
            return 0;
        }
        let owed = self.owed_to_any();
        // Behind a frame of every link's alone does it matter which frame a link is owed.
        let next = |to: u64| match self.handed & ALL {
            0 => !self.is_behind_a_send(to),
            _ => self.next_place(to).is_some(),
        };
        each_answer(self.standing)
            .filter(|&answer| {
                let to = Owed::Link(answer);
                if owed & to.bit() == 0 {
                    self.lets_go(answer, owed)
                } else {
                    (self.handed & to.bit() == 0 || self.begins & answer.bit() != 0)
                        && self.is_sent_to(to)
                        && (self.handed & to.bit() != 0 || next(to.bit()))
                }
            })
            .fold(0, |due, answer| due | answer.bit())
    }

    /// Whether the link of `answer` need not be passed over for it any more: the answer is over and
    /// the link is owed nothing. The last answer of a link that stands has the sends that are under
    /// way waited for, and those that wait for every link, which passed it over or will.
    pub fn may_let_go(&self, answer: Answer) -> bool {
        self.lets_go(answer, self.owed_to_any())
    }

    fn lets_go(&self, answer: Answer, owed: u64) -> bool {
        let bit = answer.bit();
        self.standing & self.over & bit != 0
            && owed & u64::from(bit) == 0
            && (self.owing & bit == 0
                || (self.sending == 0 && owed & ALL == 0 && self.beside(answer) == bit))
    }

    /// The link of `answer` is passed over for it no more.
    pub fn let_go(&mut self, answer: Answer) {
        for set in [
            &mut self.standing,
            &mut self.over,
            &mut self.owing,
            &mut self.begins,
        ] {
            *set &= !answer.bit();
        }
        self.handed &= !u64::from(answer.bit());
        if let Some(of) = self.links.get_mut(answer.index()) {
            *of = OfLink::default();
        }
        self.release_ends();
    }

    /// The link of `answer` is gone: the answer is over, short where it was not over before, and each
    /// frame the link was still owed is counted. Told of one that did not begin yet, it is so as that
    /// begins.
    pub fn link_gone(&mut self, answer: Answer) {
        if self.standing & answer.bit() == 0 {
            self.gone |= answer.bit();
            return;
        }
        self.answer_over(answer, true);
        let to = u64::from(answer.bit());
        for place in 0..self.places() {
            if self.owed_at(place) & to != 0 {
                self.give_up(place, to);
            }
        }
        self.give_back();
        self.let_go(answer);
    }

    /// The answers whose links are owed something, a bit each, one that has a part of a frame among them.
    pub fn owed_links(&self) -> u32 {
        (self.owed_to_any() & u64::from(self.standing)) as u32
    }

    /// How many frames the link of `answer` is owed.
    pub fn owed_to(&self, answer: Answer) -> u32 {
        let owed =
            (0..self.places()).filter(|&place| self.owed_at(place) & u64::from(answer.bit()) != 0);
        // As many places as the storage has headers for, a `u32` of them at most counted.
        u32::try_from(owed.count()).unwrap_or(u32::MAX)
    }

    /// Nothing more is recorded: what is owed waits for no answer.
    pub fn close(&mut self) {
        self.closing = true;
    }

    /// Whether nothing more is recorded ([`Self::close`]).
    pub fn is_closing(&self) -> bool {
        self.closing
    }

    /// The answers whose links are passed over, a bit each.
    pub fn standing(&self) -> u32 {
        self.standing
    }
}

/// What a cache has for a query that asks to be answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnswerPlace {
    /// This place, taken for it ([`ReplayPublisher::take_place`]).
    Free(Answer),
    /// None until an answer under way leaves its own.
    Taken,
    /// None ever: there is no cache any more.
    Gone,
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
    /// It stopped with its query kept here: until its link has room where it [`AnswerLine::waits`], and
    /// else until the thread that sends the answers comes to it. [`Within`]'s fields lie apart, so the
    /// row has no word for the kind alone.
    Stopped {
        pieces: u32,
        transfer: u64,
        query: Q,
    },
}

/// A kept query that can hold another while neither is read, so that the queries that wait for a place
/// are a line with no room of its own.
pub trait Waits: Sized {
    /// Wait behind the queries whose last is `last`, where any waits, and be their last.
    fn behind(self, last: Option<Self>) -> Self;

    /// The query that waits longest of those whose last is `last`, and the last of the others.
    fn first_of(last: Self) -> (Self, Option<Self>);
}

/// The answers under way of a cache whose queries are kept as `Q`, each at its place
/// ([`Answer::index`]). One thread at a time sends them, each as far as its link takes it, so an
/// answer whose link has no room holds up none on another link.
///
/// A query that finds no place waits here behind those that came before it, as one that has not come
/// yet: nothing is counted or held for it until it begins. Each holds the next ([`Waits`]), so as many
/// wait as can be kept.
pub struct AnswerLine<Q> {
    rows: [Row<Q>; MOST_ANSWERS],
    /// The query that came last of those that wait for a place.
    waiting: Option<Q>,
    /// The places of the answers that stopped and are ready to go on, a bit each.
    ready: u32,
    /// The places of those that stopped until their link has room.
    waits: u32,
    /// A thread sends them.
    sending: bool,
    /// How many more of them that thread goes on with in its turn, [`MOST_ANSWERS`] at most.
    left: u8,
    /// How many more of the queries that wait for a place it begins in its turn, as many at most.
    begins: u8,
    /// The place behind that of the answer gone on with last, from which the next is looked for: the
    /// place of one that is over is taken at once by the next question of whoever asks fastest, so one
    /// looked for from the first place on would be that peer's each time.
    next: u8,
}

/// What becomes of a query as it comes ([`AnswerLine::arrives`]).
#[derive(Debug, PartialEq, Eq)]
pub enum Arrives<T> {
    /// Its answer begins at this place.
    Begins(Answer),
    /// It is kept until a place is free, which gave this.
    Waits(T),
    /// There is no place for it, and it could not be kept.
    Refused,
}

/// What the thread that sends the answers does next ([`AnswerLine::next_ready`]).
#[derive(Debug, PartialEq, Eq)]
pub enum NextAnswer<Q> {
    /// This answer goes on from where it stopped.
    GoesOn(Answer, Q, Within),
    /// The answer to this query, which waited for its place, begins as one that is ready
    /// ([`AnswerLine::is_ready`]) and is not sent here: the turn is at its end.
    Begins(Answer, Q),
    /// This query, which waited, is given no answer: there is no cache any more.
    Never(Q),
}

/// Where the answer to a query that came stands ([`AnswerLine::line_up`]).
#[derive(Debug, PartialEq, Eq)]
pub enum LinedUp<T> {
    /// Its caller sends it, and has the turn to give back ([`AnswerLine::next_ready`]).
    Turn,
    /// The thread that sends the answers comes to it: its query is kept, which gave this.
    Ready(T),
    /// Its query could not be kept.
    Refused,
}

impl<Q: Waits> Default for AnswerLine<Q> {
    fn default() -> Self {
        Self::new()
    }
}

impl<Q: Waits> AnswerLine<Q> {
    /// No answer, and no thread that sends any.
    pub fn new() -> Self {
        let mut made = MaybeUninit::uninit();
        Self::write_at(&mut made);
        // SAFETY: written whole just above.
        unsafe { made.assume_init() }
    }

    /// The same, written whole at `at`: the line is long, and stays where it was written.
    pub fn write_at(at: &mut MaybeUninit<Self>) {
        crate::write_fields!(at.as_mut_ptr(), AnswerLine {
            waiting: None,
            ready: 0,
            waits: 0,
            sending: false,
            left: 0,
            begins: 0,
            next: 0,
        } in_place {
            rows => |rows: *mut [Row<Q>; MOST_ANSWERS]| {
                for place in 0..MOST_ANSWERS {
                    // SAFETY: one of the array's places, each written once.
                    unsafe { rows.cast::<Row<Q>>().add(place).write(Row::Sent) };
                }
            },
        });
    }

    /// The turn to send the answers is the caller's, to go on with `most` of those that are under way.
    /// While it does it reads nothing, and the peers whose links others read ask on: past its own, each it
    /// goes on with is one that whoever it reads for waits behind. Of those that wait for a place it begins
    /// as many as there are places ([`Self::next_ready`]).
    fn take_turn(&mut self, most: u32) {
        self.sending = true;
        self.left = most as u8;
        self.begins = MOST_ANSWERS as u8;
    }

    fn stop(&mut self, answer: Answer, waits: bool, query: Q, at: Within) {
        if let Some(row) = self.rows.get_mut(answer.index()) {
            *row = Row::Stopped {
                pieces: at.pieces,
                transfer: at.transfer,
                query,
            };
            let bit = answer.bit();
            (self.ready, self.waits) = if waits {
                (self.ready & !bit, self.waits | bit)
            } else {
                (self.ready | bit, self.waits & !bit)
            };
        }
    }

    /// What becomes of a query that came: `place` takes it one where there is one, asked only where none
    /// waits before it, and else `keep` keeps it until [`Self::next_ready`] finds it one. Whoever frees
    /// a place says so ([`Self::place_came`]) after it did, so none is freed unseen between the two.
    pub fn arrives<T>(
        &mut self,
        place: impl FnOnce() -> AnswerPlace,
        keep: impl FnOnce() -> Option<(Q, T)>,
    ) -> Arrives<T> {
        if self.waiting.is_none() {
            match place() {
                AnswerPlace::Free(answer) => return Arrives::Begins(answer),
                AnswerPlace::Taken => {}
                AnswerPlace::Gone => return Arrives::Refused,
            }
        }
        let Some((query, kept)) = keep() else {
            return Arrives::Refused;
        };
        self.waiting = Some(query.behind(self.waiting.take()));
        Arrives::Waits(kept)
    }

    /// An answer left its place, or there is no cache any more, outside the turn of the thread that
    /// sends the answers. Whether the caller has that turn, for the queries that wait: one at its end
    /// ([`Self::next_ready`]), so each that a place comes for begins and is sent by who reads its link. The
    /// caller may be a put of the program's, whose peers would have it answer for as long as they ask.
    pub fn place_came(&mut self) -> bool {
        let turn = self.waiting.is_some() && !self.sending;
        if turn {
            self.take_turn(0);
        }
        turn
    }

    /// Where `answer` stands, a new one, whose query `keep` keeps where another thread, or this one
    /// further up its stack, sends the answers. A caller that has the turn sends this one, and leaves
    /// each that others ready meanwhile to who reads its link ([`Self::next_ready`]): it has the next
    /// question of its own to read.
    pub fn line_up<T>(
        &mut self,
        answer: Answer,
        keep: impl FnOnce() -> Option<(Q, T)>,
    ) -> LinedUp<T> {
        if !self.sending {
            self.take_turn(0);
            return LinedUp::Turn;
        }
        let Some((query, kept)) = keep() else {
            return LinedUp::Refused;
        };
        self.stop(answer, false, query, Within::default());
        LinedUp::Ready(kept)
    }

    /// The thread that sends the answers leaves `answer`, begun, to be sent with those that are ready.
    pub fn is_ready(&mut self, answer: Answer, query: Q) {
        self.stop(answer, false, query, Within::default());
    }

    /// The thread that sends the answers leaves `answer` at `at` until its link has room.
    pub fn waits(&mut self, answer: Answer, query: Q, at: Within) {
        self.stop(answer, true, query, at);
    }

    /// A link had room: each answer that waits is ready to try. Whether the caller sends them, as many
    /// as are under way: each once, unless its place is another's by then.
    pub fn room_came(&mut self) -> bool {
        let waited = core::mem::take(&mut self.waits);
        self.ready |= waited;
        let turn = waited != 0 && !self.sending;
        if turn {
            self.take_turn(self.ready.count_ones());
        }
        turn
    }

    /// The next answer that is ready, for the thread that sends them, one under way before one that
    /// waits, which `place` takes a place for; with `None` it does no more.
    ///
    /// The thread has a link of its own to read, and others have their peers ready answers here for as
    /// long as they ask. So its turn ends: each answer that is ready then is left until its link has
    /// room, which `asks` has the session tell of, whose run goes on with it. One `asks` says no for is
    /// gone on with here. The turn is given back with the last of them, so no room and no place that comes
    /// between the two is lost. Other threads free places meanwhile, for as many queries as come: once it
    /// began as many as there are places, those that wait yet are left to the run of an answer that waits
    /// for room, whose turn begins them, and are begun here only where no answer does.
    pub fn next_ready(
        &mut self,
        mut place: impl FnMut() -> AnswerPlace,
        asks: impl FnMut(&Q) -> bool,
    ) -> Option<NextAnswer<Q>> {
        let mut next = None;
        if self.left != 0 {
            self.left = self.left.saturating_sub(1);
            next = self.goes_on();
        }
        if next.is_none() && self.begins != 0 {
            self.begins = self.begins.saturating_sub(1);
            next = self.leaves_the_queue(&mut place);
        }
        if next.is_none() {
            self.hand_on(asks);
            next = self.goes_on();
        }
        // The run of an answer that waits for its link's room comes.
        if next.is_none() && self.waits == 0 {
            next = self.leaves_the_queue(&mut place);
        }
        self.sending = next.is_some();
        next
    }

    /// Leave each answer that is ready until its link has room, where `asks` says that is told.
    fn hand_on(&mut self, mut asks: impl FnMut(&Q) -> bool) {
        let mut left = self.ready;
        while left != 0 {
            let at = left.trailing_zeros();
            let bit = 1_u32.rotate_left(at);
            left &= !bit;
            if let Some(Row::Stopped { query, .. }) = self.rows.get(at as usize) {
                if asks(query) {
                    self.ready &= !bit;
                    self.waits |= bit;
                }
            }
        }
    }

    /// The query that waits longest, where `place` has one for it or never will.
    fn leaves_the_queue(&mut self, place: impl FnOnce() -> AnswerPlace) -> Option<NextAnswer<Q>> {
        let last = self.waiting.take()?;
        let at = match place() {
            AnswerPlace::Free(answer) => Some(answer),
            AnswerPlace::Taken => {
                self.waiting = Some(last);
                return None;
            }
            AnswerPlace::Gone => None,
        };
        let (query, others) = Q::first_of(last);
        self.waiting = others;
        Some(match at {
            Some(answer) => NextAnswer::Begins(answer, query),
            None => NextAnswer::Never(query),
        })
    }

    /// The answer that is ready and was gone on with longest ago, by the order of the places.
    fn goes_on(&mut self) -> Option<NextAnswer<Q>> {
        if self.ready == 0 {
            return None;
        }
        let next = u32::from(self.next);
        let past = self.ready.rotate_right(next).trailing_zeros();
        let answer = Answer(next.wrapping_add(past) % u32::BITS);
        self.ready &= !answer.bit();
        self.next = answer.0.wrapping_add(1) as u8;
        match core::mem::replace(self.rows.get_mut(answer.index())?, Row::Sent) {
            Row::Stopped {
                pieces,
                transfer,
                query,
            } => {
                let within = Within { transfer, pieces };
                Some(NextAnswer::GoesOn(answer, query, within))
            }
            Row::Sent => None,
        }
    }
}

/// What stands for the links of the answers at the first places, one `N` each, made with the cache.
#[cfg(feature = "alloc")]
pub struct Lanes<N> {
    rows: alloc::boxed::Box<[N]>,
}

#[cfg(feature = "alloc")]
impl<N> Lanes<N> {
    /// Those of the first `links` places, each as `make` makes it, or the refusal of a heap with no
    /// room for them.
    pub fn new(
        links: usize,
        make: impl FnMut() -> N,
    ) -> Result<Self, crate::bounded::CapacityFull<()>> {
        let links = links.min(MOST_ANSWERS);
        let mut rows = crate::bounded::heap_rows(links)?;
        rows.extend(core::iter::repeat_with(make).take(links));
        Ok(Self {
            rows: rows.into_boxed_slice(),
        })
    }

    /// The one at the place of `answer`; `None` where its link is not kept apart.
    pub fn get(&self, answer: Answer) -> Option<&N> {
        self.rows.get(answer.index())
    }

    /// Each of them.
    pub fn iter(&self) -> core::slice::Iter<'_, N> {
        self.rows.iter()
    }

    /// Whose place `lane` is, one of these.
    pub fn place_of(&self, lane: &N) -> Option<Answer> {
        let at = self.iter().position(|of| core::ptr::eq(of, lane))?;
        Answer::at(at)
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use core::cell::Cell;
    use std::vec;
    use std::vec::Vec;

    /// Queries of a digit each: a line of them is a number, the digit that came first its highest.
    impl Waits for u32 {
        fn behind(self, last: Option<Self>) -> Self {
            last.unwrap_or(0) * 10 + self
        }

        fn first_of(last: Self) -> (Self, Option<Self>) {
            let high = 10u32.pow(last.ilog10());
            let others = last % high;
            (last / high, (others != 0).then_some(others))
        }
    }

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

    /// An answer begun on the link `link`, zero for one that cannot be told apart.
    fn begin(cache: &mut ReplayPublisher<'_>, link: u64) -> Answer {
        let answer = cache.take_place().expect("a place among the answers");
        cache.begin_answer(answer, link);
        answer
    }

    /// The frames an answer gives, in order.
    fn answer(cache: &mut ReplayPublisher<'_>) -> Vec<Vec<u8>> {
        let answer = begin(cache, 0);
        let (sent, ended) = send(cache, answer, usize::MAX);
        assert!(matches!(ended, Some(Next::Whole(_))));
        assert!(!cache.leave_answer(answer, true));
        cache.end_answer(false);
        sent
    }

    /// Send `to` every frame it is owed now, until none is left.
    fn drain(cache: &mut ReplayPublisher<'_>, to: Owed) -> Vec<Vec<u8>> {
        let mut out = vec![0u8; cache.shape().frame_max];
        let mut sent = Vec::new();
        while let Some(frame) = cache.next_owed(to, &mut out) {
            sent.push(out[..frame.len].to_vec());
            cache.owed_went(to, &frame, true);
        }
        sent
    }

    /// Send `frame` as `kind` at its own time, and say so once it went: what its sender is told.
    fn put(cache: &mut ReplayPublisher<'_>, frame: &[u8], kind: SendKind) -> Dispatch {
        let sent = cache.send(0, 1, frame, kind, |_| 1).unwrap();
        if sent.goes {
            cache.send_went(&sent);
        }
        sent.told
    }

    /// What an event is told that a link is owed, with none given up for it.
    const DEFERRED: Dispatch = Dispatch::Deferred { overwrote: false };

    #[test]
    fn the_storage_is_the_rings() {
        let s = shape(4, 3, 10);
        assert_eq!(s.storage_bytes(), Some(3 * 4 * (32 + 10)));
        assert_eq!(s.kept_cell(), 36 + 10);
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

    /// What a cache is made of writes nothing of its storage until it is written, which clears the
    /// rings, and a cache that gave its storage back stands no more. Turned red by a storage cleared
    /// as it is judged, one left as it was found, or a cache that keeps what it gave back.
    #[test]
    fn a_cache_writes_its_storage_as_it_is_written_and_gives_it_back() {
        let s = shape(1, 1, 4);
        let mut bytes = storage_keeping(s, 1);
        assert!(ReplayPublisher::admit(&mut bytes, s, DEPTH_MAX, false).is_ok());
        assert!(bytes.iter().all(|byte| *byte == 0xA5), "judged alone");
        let mut place = MaybeUninit::uninit();
        let Ok(admitted) = ReplayPublisher::admit(&mut bytes, s, DEPTH_MAX, false) else {
            panic!("a shape its storage holds");
        };
        admitted.write_at(&mut place);
        // SAFETY: written whole just above.
        let mut cache = unsafe { place.assume_init() };
        assert!(cache.stands() && cache.is_empty());
        cache.storage_goes_back();
        assert!(!cache.stands());
        let (rings, past) = bytes.split_at(s.storage_bytes().unwrap());
        assert!(rings.iter().all(|byte| *byte == 0));
        assert!(past.iter().all(|byte| *byte == 0xA5), "past the rings");
    }

    #[test]
    fn an_empty_cache_answers_no_frame() {
        let s = shape(2, 2, 4);
        let mut bytes = storage(s);
        let mut cache = ReplayPublisher::new(&mut bytes, s, DEPTH_MAX, false).unwrap();
        assert!(cache.is_empty());
        assert!(answer(&mut cache).is_empty());
        assert_eq!(cache.phase(), Phase::Idle, "over, and nothing is owed");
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
        let first = begin(&mut cache, 0);
        cache.record(0, 3, b"thr").unwrap();
        let (sent, _) = send(&mut cache, first, usize::MAX);
        assert_eq!(sent, vec![b"one".to_vec(), b"two".to_vec()]);
        cache.leave_answer(first, true);
        cache.end_answer(false);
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
        let stopped = begin(&mut cache, 0);
        assert_eq!(send(&mut cache, stopped, 1).0, frames[..1]);
        let mut room = [0u8; 4];
        let Next::Frame(under_way) = cache.next_frame(stopped, &mut room) else {
            panic!("a second frame");
        };
        for at in 4..12 {
            record(&mut cache, at);
            let other = begin(&mut cache, 0);
            let (sent, ended) = send(&mut cache, other, usize::MAX);
            assert!(matches!(ended, Some(Next::Whole(_))));
            assert_eq!(sent, frames[at - 3..=at]);
            cache.leave_answer(other, true);
            cache.end_answer(false);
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
        let behind = begin(&mut cache, 0);
        (2..4).for_each(|at| record(&mut cache, at));
        let later = begin(&mut cache, 0);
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
        cache.leave_answer(behind, true);
        assert_eq!(begin(&mut cache, 0), behind, "the next query's place");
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
        let [sent, cut] = [(); 2].map(|()| begin(&mut cache, 0));
        assert_eq!(send(&mut cache, sent, 1).0, [b"one"]);
        cache.record(0, 2, b"two").unwrap();
        let mut room = [0u8; 4];
        assert!(matches!(cache.next_frame(sent, &mut room), Next::Whole(_)));
        assert_eq!(cache.next_frame(cut, &mut room), Next::Lost);
    }

    /// What a turn that is not at its end asks of a query.
    const UNASKED: fn(&u32) -> bool = |_| unreachable!("the turn goes on");

    /// One thread at a time sends the answers, and one whose link has no room leaves the turn: an answer
    /// readied behind it is left to who reads its link, the room of any link readies every one that
    /// waits, each goes on once in that turn from where it stopped, and the turn is free then. Turned red
    /// by a turn held for an answer that waits, one given twice or never given back, one that goes on
    /// with an answer twice, or a place another answer goes on from.
    #[test]
    fn an_answer_that_waits_for_room_leaves_the_turn_to_the_next() {
        let goes_on = |answer, query, at| Some(NextAnswer::GoesOn(answer, query, at));
        let none = || -> AnswerPlace { unreachable!("no query waits for a place") };
        let [first, second, third] = [0, 1, MOST_ANSWERS - 1].map(|at| Answer::at(at).unwrap());
        let mut line = AnswerLine::<u32>::new();
        assert_eq!(line.line_up(first, || Some((1, ()))), LinedUp::Turn);
        assert_eq!(line.line_up(second, || Some((2, 'b'))), LinedUp::Ready('b'));
        assert_eq!(line.line_up(third, || None::<(u32, ())>), LinedUp::Refused);
        let begun = Within::default();
        let at = Within {
            transfer: u64::MAX,
            pieces: 3,
        };
        line.waits(first, 1, at);
        let mut told = Vec::new();
        let mut asks = |query: &u32| {
            told.push(*query);
            true
        };
        assert_eq!(line.next_ready(none, &mut asks), None, "both wait");
        assert!(line.room_came(), "the turn is the caller's");
        assert!(!line.room_came(), "and is given once");
        assert_eq!(line.next_ready(none, UNASKED), goes_on(first, 1, at));
        line.waits(first, 1, at);
        assert!(!line.room_came(), "a room that comes while they are sent");
        assert_eq!(line.next_ready(none, UNASKED), goes_on(second, 2, begun));
        assert_eq!(line.next_ready(none, &mut asks), None, "each went once");
        assert_eq!(told, [2, 1], "each that was ready as a turn ended");
        assert!(line.room_came(), "the turn was given back");
        assert_eq!(line.next_ready(none, UNASKED), goes_on(first, 1, at));
        assert_eq!(line.next_ready(none, UNASKED), None);
        assert!(!line.room_came(), "nothing waits");
        assert_eq!(line.line_up(third, || Some((3, ()))), LinedUp::Turn, "free");
    }

    /// Of the answers that are ready the one gone on with longest ago is next, by the order of the
    /// places: behind the last place comes the first. Turned red by one looked for from the first place
    /// on each time, or by a place behind the last that is none.
    #[test]
    fn the_ready_answer_behind_the_last_one_sent_is_next() {
        let places = [0, MOST_ANSWERS - 2, MOST_ANSWERS - 1].map(|at| Answer::at(at).unwrap());
        let taken = || AnswerPlace::Taken;
        let begun = Within::default();
        let mut line = AnswerLine::<u32>::new();
        for answer in places {
            line.waits(answer, answer.0, begun);
        }
        assert!(line.room_came(), "the turn is the caller's");
        let mut went = Vec::new();
        for _ in 0..5 {
            let next = line.next_ready(taken, |_| false);
            let Some(NextAnswer::GoesOn(answer, query, _)) = next else {
                unreachable!("each is ready again as it went");
            };
            went.push(query);
            line.is_ready(answer, query);
        }
        let [first, second, last] = places.map(|answer| answer.0);
        assert_eq!(went, [first, second, last, first, second]);
    }

    /// A query that finds no place waits behind those that came before it, though one is free as it
    /// comes, and begins once whoever sends the answers has a place for it, after every answer under
    /// way that is ready. The turn is given for a place that came only where one waits, and once, and
    /// sends nothing: the one that gets the place is left to who reads its link. A query is refused where
    /// it cannot be kept, and where there is no cache, whose waiting ones are each handed back with no
    /// place. Turned red by a query that overtakes one that waits, by a place that nobody is told to fill,
    /// by whoever freed the place sending the answers, or by a query left behind as the cache goes.
    #[test]
    fn a_query_with_no_place_waits_for_its_turn() {
        let [first, second] = [0, 1].map(|at| Answer::at(at).unwrap());
        let taken = || AnswerPlace::Taken;
        let gone = || AnswerPlace::Gone;
        let mut line = AnswerLine::<u32>::new();
        let unkept = || None::<(u32, ())>;
        let begins = line.arrives(|| AnswerPlace::Free(first), unkept);
        assert_eq!(begins, Arrives::Begins(first), "with nothing kept");
        assert_eq!(line.arrives(taken, unkept), Arrives::Refused);
        assert_eq!(line.arrives(gone, || Some((9, ()))), Arrives::Refused);
        assert!(!line.place_came(), "none waits");
        assert_eq!(line.arrives(taken, || Some((1, 'a'))), Arrives::Waits('a'));
        let asked = || -> AnswerPlace { unreachable!("one waits before it") };
        assert_eq!(line.arrives(asked, || Some((2, 'b'))), Arrives::Waits('b'));
        assert_eq!(line.arrives(asked, || Some((3, 'c'))), Arrives::Waits('c'));
        assert!(line.place_came(), "the turn is the caller's");
        assert!(!line.place_came(), "and is given once");
        assert_eq!(
            line.next_ready(|| AnswerPlace::Free(first), UNASKED),
            Some(NextAnswer::Begins(first, 1)),
            "before the turn's end"
        );
        line.is_ready(first, 1);
        let mut told = Vec::new();
        let asks = |query: &u32| {
            told.push(*query);
            true
        };
        assert_eq!(line.next_ready(taken, asks), None);
        assert_eq!(told, [1], "left to who reads its link");
        assert!(line.room_came(), "the turn was given back");
        assert_eq!(
            line.next_ready(|| unreachable!("one under way is ready"), UNASKED),
            Some(NextAnswer::GoesOn(first, 1, Within::default()))
        );
        assert_eq!(
            line.next_ready(|| AnswerPlace::Free(second), UNASKED),
            Some(NextAnswer::Begins(second, 2))
        );
        assert_eq!(line.next_ready(taken, UNASKED), None);
        assert_eq!(line.arrives(asked, || Some((4, 'd'))), Arrives::Waits('d'));
        assert!(line.place_came(), "the turn was given back");
        assert_eq!(line.next_ready(gone, UNASKED), Some(NextAnswer::Never(3)));
        assert_eq!(line.next_ready(gone, UNASKED), Some(NextAnswer::Never(4)));
        assert_eq!(line.next_ready(asked, UNASKED), None);
        assert!(!line.place_came(), "none waits");
    }

    /// A turn ends though answers are readied for as long as it lasts, as peers that never stop asking
    /// ready them: it goes on with as many as were under way, each that is ready then waits for its link's
    /// room, a query with a place among them, and the next room gives the turn anew. One whose link's room
    /// is not told of is gone on with in the turn. Turned red by a turn that lasts while an answer is ready, whose thread reads its own link no
    /// more, or by one given back with an answer that no run comes for.
    #[test]
    fn a_turn_ends_while_answers_are_readied() {
        const ENOUGH: usize = 100;
        let [first, second, third] = [0, 1, 2].map(|at| Answer::at(at).unwrap());
        let taken = || AnswerPlace::Taken;
        let begun = Within::default();
        let mut line = AnswerLine::<u32>::new();
        assert_eq!(line.line_up(first, || Some((1, ()))), LinedUp::Turn);
        assert_eq!(line.line_up(second, || Some((2, ()))), LinedUp::Ready(()));
        line.waits(first, 1, begun);
        assert_eq!(line.next_ready(taken, |_| true), None, "of a query's");
        assert!(line.room_came(), "the turn is given anew");
        let mut went = Vec::new();
        let mut asked = Vec::new();
        while let Some(next) = line.next_ready(taken, |query| {
            asked.push(*query);
            true
        }) {
            let NextAnswer::GoesOn(answer, query, _) = next else {
                unreachable!("no query waits for a place");
            };
            went.push(query);
            assert!(went.len() < ENOUGH, "the turn never ends");
            line.waits(answer, query, begun);
            assert!(!line.room_came(), "the turn is taken");
        }
        assert_eq!((went, asked), (vec![1, 2], vec![1, 2]));
        assert!(line.room_came(), "the turn is given anew");

        assert_eq!(line.arrives(taken, || Some((3, ()))), Arrives::Waits(()));
        for (answer, query) in [(first, 1), (second, 2)] {
            let next = line.next_ready(taken, UNASKED);
            assert_eq!(next, Some(NextAnswer::GoesOn(answer, query, begun)));
            line.is_ready(answer, query);
        }
        let free = || AnswerPlace::Free(third);
        let begins = Some(NextAnswer::Begins(third, 3));
        assert_eq!(line.next_ready(free, UNASKED), begins, "not sent");
        line.is_ready(third, 3);
        let told = |query: &u32| *query != 3;
        let goes_on = Some(NextAnswer::GoesOn(third, 3, begun));
        assert_eq!(line.next_ready(taken, told), goes_on, "not told of");
        assert_eq!(line.next_ready(taken, UNASKED), None, "the others wait");
        assert!(line.room_came(), "the turn is given anew");
    }

    /// A turn ends though others free places for as long as it lasts, with queries that wait for one: it
    /// begins as many as there are places, and the run of an answer that waits for room then begins as
    /// many again. Where none waits, the queries being of links that went, the turn ends each of them, as
    /// no run would come for the rest. Turned red by a turn that begins every query that waits, or by one
    /// given back with queries that nothing begins.
    #[test]
    fn a_turn_begins_as_many_queries_as_there_are_places() {
        const QUERIES: usize = 2 * MOST_ANSWERS + 1;
        for told in [true, false] {
            let mut line = AnswerLine::<Vec<usize>>::new();
            for query in 0..QUERIES {
                let kept = line.arrives(|| AnswerPlace::Taken, || Some((vec![query], ())));
                assert_eq!(kept, Arrives::Waits(()));
            }
            let mut begun = Vec::<usize>::new();
            let mut ended = 0;
            let mut turns = Vec::new();
            while (turns.is_empty() && line.place_came()) || line.room_came() {
                let from = begun.len();
                loop {
                    let at = begun.len() % MOST_ANSWERS;
                    let place = || AnswerPlace::Free(Answer::at(at).unwrap());
                    match line.next_ready(place, |_| told) {
                        Some(NextAnswer::Begins(answer, query)) => {
                            begun.extend(&query);
                            line.is_ready(answer, query);
                        }
                        Some(NextAnswer::GoesOn(..)) => ended += 1,
                        Some(NextAnswer::Never(_)) => unreachable!("the cache stands"),
                        None => break,
                    }
                }
                turns.push(begun.len() - from);
                assert!(turns.len() <= QUERIES, "CONTROL: the turns end");
            }
            assert!(
                begun.iter().copied().eq(0..QUERIES),
                "{told}: in their order"
            );
            if told {
                assert_eq!(turns, [MOST_ANSWERS, MOST_ANSWERS, 1, 0]);
            } else {
                assert_eq!((turns.len(), ended), (1, QUERIES), "each by the one turn");
            }
        }
    }

    /// Questions of a test, by who asks each: a line of them, the one that came first at its head.
    impl Waits for Vec<usize> {
        fn behind(self, last: Option<Self>) -> Self {
            let mut line = last.unwrap_or_default();
            line.extend(self);
            line
        }

        fn first_of(mut last: Self) -> (Self, Option<Self>) {
            let others = last.split_off(1);
            (last, (!others.is_empty()).then_some(others))
        }
    }

    /// While one thread sends the answers and another reads the questions, each peer asking its next one
    /// as an answer of its ends, no peer waits for an answer while the others are given more than all of
    /// them have open together: with as many questions as there are places for, and with more. Turned red
    /// by an answer looked for from the first place on, which is taken again at once by the peer that was
    /// answered there: it is answered for ever, and the others never.
    #[test]
    fn every_peer_that_asks_is_answered_in_its_turn() {
        const OPEN: usize = 6;
        const ENOUGH: usize = 10_000;
        for askers in [4, 10] {
            let held = Cell::new(0_u32);
            let place = || match Answer::at((!held.get()).trailing_zeros() as usize) {
                Some(answer) => {
                    held.set(held.get() | answer.bit());
                    AnswerPlace::Free(answer)
                }
                None => AnswerPlace::Taken,
            };
            let mut line = AnswerLine::<Vec<usize>>::new();
            let asks = |line: &mut AnswerLine<Vec<usize>>, asker: usize| {
                let kept = || Some((vec![asker], ()));
                if let Arrives::Begins(answer) = line.arrives(place, kept) {
                    if line.line_up(answer, kept) == LinedUp::Turn {
                        line.is_ready(answer, vec![asker]);
                    }
                }
            };
            for asker in 0..askers {
                for _ in 0..OPEN {
                    asks(&mut line, asker);
                }
            }
            let mut since = vec![0; askers];
            let mut answered = 0;
            while answered < ENOUGH {
                let (answer, query) = match line.next_ready(place, |_| true) {
                    Some(NextAnswer::GoesOn(answer, query, _)) => (answer, query),
                    Some(NextAnswer::Begins(answer, query)) => {
                        line.is_ready(answer, query);
                        continue;
                    }
                    Some(NextAnswer::Never(_)) => unreachable!("the cache stands"),
                    None => {
                        assert!(line.room_came(), "each link's room gives the turn anew");
                        continue;
                    }
                };
                for waited in &mut since {
                    *waited += 1;
                }
                since[query[0]] = 0;
                answered += 1;
                let most = askers * OPEN;
                assert!(
                    since.iter().all(|waited| *waited <= most),
                    "{askers} peers, {answered} answers: {since:?} since each had one"
                );
                held.set(held.get() & !answer.bit());
                asks(&mut line, query[0]);
            }
        }
    }

    /// As many answers are under way as a frame has bits for, and one more has no place until one of
    /// them is over: a query given up before is counted once its caller answers it with no frame. Turned
    /// red by a place given twice, or one not given again.
    #[test]
    fn an_answer_past_the_most_has_no_place_until_another_is_over() {
        let s = shape(1, 1, 4);
        let mut bytes = storage(s);
        let mut cache = ReplayPublisher::new(&mut bytes, s, DEPTH_MAX, false).unwrap();
        for at in 0..MOST_ANSWERS {
            assert_eq!(begin(&mut cache, 0).index(), at);
        }
        assert_eq!(cache.take_place(), None);
        assert_eq!(cache.counts().answers, MOST_ANSWERS as u64);
        cache.begin_no_frame();
        assert_eq!(cache.counts().answers, MOST_ANSWERS as u64 + 1);
        assert_eq!(Answer::at(MOST_ANSWERS), None);
        let over = Answer::at(3).unwrap();
        assert!(!cache.leave_answer(over, true), "it had no link");
        assert_eq!(cache.take_place(), Some(over));
        assert_eq!(cache.take_place(), None);
    }

    /// With the policy off no send is held for an answer, and one on a link the sends pass over has
    /// what it is owed handed out while it is under way. Turned red by a send held, or one owed behind
    /// the answer.
    #[test]
    fn with_the_policy_off_no_send_waits_for_an_answer() {
        let s = shape(2, 1, 4);
        let mut bytes = storage(s);
        let mut cache = ReplayPublisher::new(&mut bytes, s, DEPTH_MAX, false).unwrap();
        let first = begin(&mut cache, 0);
        assert_eq!(cache.phase(), Phase::Serving);
        for kind in [SendKind::Periodic, SendKind::Event] {
            let sent = cache.send(0, 1, b"now", kind, |_| 1).unwrap();
            assert_eq!((sent.goes, sent.told), (true, Dispatch::Now));
            cache.send_went(&sent);
        }
        assert_eq!(cache.held(), 0);
        cache.leave_answer(first, true);
        cache.end_answer(false);
        assert_eq!(cache.phase(), Phase::Idle);

        let on = Owed::Link(begin(&mut cache, 5));
        for frame in [b"p1", b"p2"] {
            assert_eq!(put(&mut cache, frame, SendKind::Periodic), Dispatch::Now);
        }
        assert_eq!(cache.due(), 1);
        assert_eq!(drain(&mut cache, on), [b"p1", b"p2"], "each of them");
        assert_eq!(cache.due(), 0, "its answer is under way");
        assert_eq!(cache.counts().periodic_replaced, 0);
    }

    /// Where an answer's link cannot be told apart every link waits for the sends: the latest
    /// periodic frame of each instance and every event, none of which goes at once. They go out
    /// oldest first once the last such answer is over, and not while any is still out. Turned red by
    /// one that goes at once, or before the last answer is over.
    #[test]
    fn sends_owed_to_every_link_wait_for_the_last_answer_and_go_out_oldest_first() {
        let s = shape(4, 2, 4);
        let mut bytes = storage(s);
        let mut cache = ReplayPublisher::new(&mut bytes, s, DEPTH_MAX, true).unwrap();
        assert_eq!(put(&mut cache, b"now", SendKind::Event), Dispatch::Now);
        // A second subscriber asks while the first answer is still out.
        for _ in 0..2 {
            begin(&mut cache, 0);
        }
        let held = |replaced| Dispatch::Held { replaced };
        for (instance, frame, kind, told) in [
            (0, b"p0a", SendKind::Periodic, held(false)),
            (1, b"e1_", SendKind::Event, DEFERRED),
            (0, b"p0b", SendKind::Periodic, held(true)),
            (1, b"p1a", SendKind::Periodic, held(false)),
            (0, b"e2_", SendKind::Event, DEFERRED),
        ] {
            let sent = cache.send(instance, 2, frame, kind, |_| 1).unwrap();
            assert_eq!((sent.goes, sent.told), (false, told));
        }
        assert_eq!(cache.held(), 4);
        cache.end_answer(false);
        assert_eq!(cache.phase(), Phase::Serving, "one answer is still out");
        let mut out = [0u8; 4];
        assert_eq!(cache.next_owed(Owed::All, &mut out), None);
        cache.end_answer(false);
        assert_eq!(cache.phase(), Phase::Releasing);
        assert_eq!(
            drain(&mut cache, Owed::All),
            [b"e1_", b"p0b", b"p1a", b"e2_"]
        );
        assert_eq!(cache.phase(), Phase::Idle);
        assert_eq!(put(&mut cache, b"aft", SendKind::Periodic), Dispatch::Now);
        let counts = cache.counts();
        assert_eq!(
            (counts.deferred_overwritten, counts.periodic_replaced),
            (0, 1)
        );
        assert_eq!((counts.answers, counts.recorded), (2, 7));
    }

    /// A send that comes while the frames every link waits for go out is behind them, and an answer
    /// that begins then has the rest wait again, but for the frame that was handed out: a link may
    /// have a part of it. Turned red by a send that passes them, or by that frame let go of.
    #[test]
    fn a_send_during_the_release_is_behind_what_is_owed() {
        let s = shape(6, 1, 4);
        let mut bytes = storage(s);
        let mut cache = ReplayPublisher::new(&mut bytes, s, DEPTH_MAX, true).unwrap();
        begin(&mut cache, 0);
        for frame in [b"e1", b"e2"] {
            put(&mut cache, frame, SendKind::Event);
        }
        cache.end_answer(false);
        let mut out = [0u8; 4];
        let first = cache.next_owed(Owed::All, &mut out).unwrap();
        assert_eq!((&out[..first.len], first.again), (&b"e1"[..], false));
        assert_eq!(put(&mut cache, b"e3", SendKind::Event), DEFERRED);
        begin(&mut cache, 0);
        assert_eq!(cache.phase(), Phase::Serving);
        let first = cache.next_owed(Owed::All, &mut out).unwrap();
        assert_eq!((&out[..first.len], first.again), (&b"e1"[..], true));
        cache.owed_went(Owed::All, &first, true);
        assert_eq!(cache.next_owed(Owed::All, &mut out), None, "the rest waits");
        cache.end_answer(false);
        assert_eq!(drain(&mut cache, Owed::All), [b"e2", b"e3"]);
        assert_eq!(cache.phase(), Phase::Idle);
    }

    /// A link that is answered has what is sent meanwhile behind its answer, every other link at
    /// once, and is passed over until its last frame went, no send being under way. Turned red by a
    /// send held for all, by one owed before the answer is over, or by a link let go of while a send
    /// that passed it over is not told the end of.
    #[test]
    fn a_link_that_is_answered_is_owed_what_the_others_are_sent() {
        let s = shape(4, 1, 4);
        let mut bytes = storage(s);
        let mut cache = ReplayPublisher::new(&mut bytes, s, DEPTH_MAX, true).unwrap();
        put(&mut cache, b"old", SendKind::Event);
        let answer = begin(&mut cache, 7);
        let to = Owed::Link(answer);
        let sent = cache.send(0, 2, b"new", SendKind::Event, |_| 1).unwrap();
        assert_eq!((sent.goes, sent.told), (true, DEFERRED));
        let mut out = [0u8; 4];
        assert_eq!(cache.next_owed(to, &mut out), None, "its answer is first");
        assert_eq!(send(&mut cache, answer, usize::MAX).0, [b"old"]);
        assert!(cache.leave_answer(answer, true), "it is over by its link");
        assert_eq!(cache.due(), 0);
        cache.answer_over(answer, false);
        assert_eq!(cache.phase(), Phase::Releasing);
        assert_eq!(cache.due(), 1);
        assert_eq!(drain(&mut cache, to), [b"new"]);
        assert!(!cache.may_let_go(answer), "that send is under way");
        assert_eq!(cache.due(), 0);
        cache.send_went(&sent);
        assert!(cache.may_let_go(answer));
        assert_eq!(cache.due(), 1);
        cache.let_go(answer);
        assert_eq!((cache.phase(), cache.standing()), (Phase::Idle, 0));
        assert_eq!(put(&mut cache, b"aft", SendKind::Event), Dispatch::Now);
        assert_eq!(cache.held(), 0, "it goes there by itself");
        assert_eq!(cache.counts().answers_short, 0);
    }

    /// A subscriber on a link has each frame once and in order whichever of a send and the queries of that
    /// link is first: every order of the steps of who sends (a frame recorded, the links chosen, the
    /// frame put on them, the end told) and of two who answer (a place taken, the link passed over, the
    /// answer begun, its end), one frame against two answers and two against one. The link is passed over
    /// as the numbers of both say, for what stands for it as the send chooses. The CONTROL is that some
    /// frames went by themselves and some as owed. Turned red by a number read where the link is chosen,
    /// by an answer beside another that passes over from its own number on, or by a frame sent ahead of
    /// one that goes by itself.
    #[test]
    fn a_link_has_each_frame_once_whichever_of_a_send_and_a_query_is_first() {
        /// Who answers one query, and what stands for its link from the number it says on.
        #[derive(Default)]
        struct Asked {
            steps: usize,
            place: Option<Answer>,
            stands: Option<u32>,
        }
        fn run(order: &[usize], holds: bool) -> (Vec<u8>, usize) {
            let s = shape(4, 1, 4);
            let mut bytes = storage_keeping(s, 4);
            let mut cache = ReplayPublisher::new(&mut bytes, s, DEPTH_MAX, holds).unwrap();
            let mut asked = [(); 2].map(|()| Asked::default());
            let (mut steps, mut sent, mut passes) = (0_usize, None, false);
            let (mut live, mut by_themselves) = (Vec::new(), 0);
            for &who in order {
                if let Some(at) = who.checked_sub(1) {
                    let step = asked[at].steps;
                    asked[at].steps += 1;
                    match step {
                        0 => asked[at].place = cache.take_place(),
                        1 => asked[at].stands = Some(0),
                        2 => {
                            let from = cache.begin_answer(asked[at].place.unwrap(), 7);
                            asked[at].stands = Some(from);
                        }
                        _ => {
                            cache.leave_answer(asked[at].place.unwrap(), true);
                            cache.answer_over(asked[at].place.unwrap(), false);
                        }
                    }
                } else {
                    let frame = [(steps / 4) as u8];
                    match steps % 4 {
                        0 => sent = Some(cache.send(0, 1, &frame, SendKind::Event, |_| 1).unwrap()),
                        1 => {
                            let as_of = sent.as_ref().unwrap().as_of;
                            let over = |from: u32| as_of != 0 && from != 0 && as_of >= from;
                            passes = asked.iter().any(|by| by.stands.is_some_and(over));
                        }
                        2 if passes => {}
                        2 => {
                            live.extend(frame);
                            by_themselves += 1;
                        }
                        _ => cache.send_went(&sent.take().unwrap()),
                    }
                    steps += 1;
                }
                for by in &mut asked {
                    let Some(answer) = by.place.filter(|_| by.steps > 2 && by.stands.is_some())
                    else {
                        continue;
                    };
                    live.extend(drain(&mut cache, Owed::Link(answer)).concat());
                    if cache.may_let_go(answer) {
                        cache.let_go(answer);
                        by.stands = None;
                    }
                }
            }
            for by in &mut asked {
                if let Some(answer) = by.place.filter(|_| by.stands.is_some()) {
                    live.extend(drain(&mut cache, Owed::Link(answer)).concat());
                    cache.let_go(answer);
                }
            }
            assert_eq!((cache.held(), cache.standing()), (0, 0), "{order:?}");
            (live, by_themselves)
        }
        /// Every order of as many steps of each as `left` says, onto `order`.
        fn orders(left: &mut [usize; 3], order: &mut Vec<usize>, each: &mut dyn FnMut(&[usize])) {
            if left.iter().all(|&steps| steps == 0) {
                return each(order);
            }
            for who in 0..left.len() {
                if left[who] > 0 {
                    left[who] -= 1;
                    order.push(who);
                    orders(left, order, each);
                    order.pop();
                    left[who] += 1;
                }
            }
        }
        for holds in [true, false] {
            for (frames, answers) in [(1_u8, 2), (2, 1)] {
                let mut left = [usize::from(frames) * 4, 4, (answers - 1) * 4];
                let (mut whole, mut by_themselves) = (0, 0);
                orders(&mut left, &mut Vec::new(), &mut |order| {
                    let (live, went) = run(order, holds);
                    let want: Vec<u8> = (0..frames).collect();
                    assert_eq!(live, want, "held {holds}, {order:?}");
                    whole += live.len();
                    by_themselves += went;
                });
                assert!(0 < by_themselves && by_themselves < whole, "CONTROL");
            }
        }
    }

    /// A send under way as an answer began is ahead of all its link is owed until it returned, though the
    /// answer is over and sends of other threads took the place of its frame meanwhile, as many as the
    /// ring is deep and more: what they left goes behind it, in order. A cache that closes sends it at
    /// once, for the send may wait for that. Turned red by a send known by its frame alone, or by a cache
    /// that closes and waits for it.
    #[test]
    fn a_send_under_way_is_ahead_though_its_frame_is_gone() {
        for (depth, holds, closes) in [
            (1, true, false),
            (1, false, false),
            (4, true, false),
            (4, false, false),
            (4, false, true),
        ] {
            let s = shape(depth, 1, 4);
            let mut bytes = storage_keeping(s, 16);
            let mut cache = ReplayPublisher::new(&mut bytes, s, DEPTH_MAX, holds).unwrap();
            let ahead = cache.send(0, 1, b"p", SendKind::Event, |_| 1).unwrap();
            assert!(ahead.goes, "CONTROL");
            let answer = begin(&mut cache, 7);
            assert_eq!(send(&mut cache, answer, usize::MAX).0, [b"p"]);
            cache.leave_answer(answer, true);
            cache.answer_over(answer, false);
            let later: Vec<[u8; 1]> = (0..=depth as u8).map(|at| [at]).collect();
            for (time, frame) in (2..).zip(&later) {
                let sent = cache.send(0, time, frame, SendKind::Event, |_| 1).unwrap();
                cache.send_went(&sent);
                assert_eq!(cache.due(), 0, "{depth} deep, {holds}: it is not first");
                assert!(!cache.may_let_go(answer));
            }
            if closes {
                cache.close();
            } else {
                cache.send_went(&ahead);
            }
            assert_eq!(cache.due(), answer.bit());
            let left = if holds { s.queue_len() } else { later.len() };
            assert_eq!(
                drain(&mut cache, Owed::Link(answer)),
                later[later.len() - left..]
            );
            if closes {
                cache.send_went(&ahead);
            }
            assert!(cache.may_let_go(answer));
        }
    }

    /// An answer beside another of its link waits for the sends that were ahead of that one alone: one
    /// that left since passed the link over, which is owed its frame. The CONTROL is that it is under way
    /// still. Turned red by a second answer that counts every send under way as ahead of its link.
    #[test]
    fn a_second_answer_waits_for_no_send_that_passed_its_link_over() {
        let s = shape(4, 1, 4);
        let mut bytes = storage_keeping(s, 4);
        let mut cache = ReplayPublisher::new(&mut bytes, s, DEPTH_MAX, true).unwrap();
        let ahead = cache.send(0, 1, b"p", SendKind::Event, |_| 1).unwrap();
        let first = begin(&mut cache, 7);
        let since = cache.send(0, 2, b"q", SendKind::Event, |_| 1).unwrap();
        assert!(since.goes, "CONTROL: to the other links");
        let last = begin(&mut cache, 7);
        for answer in [first, last] {
            send(&mut cache, answer, usize::MAX);
            cache.leave_answer(answer, true);
            cache.answer_over(answer, false);
        }
        assert!(cache.may_let_go(first));
        cache.let_go(first);
        assert_eq!(cache.due(), 0, "the first send is ahead of it");
        cache.send_went(&ahead);
        assert_eq!(cache.due(), last.bit());
        assert_eq!(drain(&mut cache, Owed::Link(last)), [b"q"]);
        assert!(!cache.may_let_go(last), "CONTROL: one is under way");
        cache.send_went(&since);
        assert!(cache.may_let_go(last));
    }

    /// A frame held for every link counts, as it is given up, once for each link it was to go to that
    /// has no answer of its own: as the host said when it was recorded, less each link that began an
    /// answer since, which counts by its own. Turned red by a frame of every link's counted once, or a
    /// link counted twice.
    #[test]
    fn a_frame_held_for_every_link_counts_each_link_without_an_answer_of_its_own() {
        let s = shape(2, 1, 4);
        let mut bytes = storage_keeping(s, 16);
        let mut cache = ReplayPublisher::new(&mut bytes, s, DEPTH_MAX, true).unwrap();
        let unknown = begin(&mut cache, 0);
        let held = cache.send(0, 1, b"a", SendKind::Event, |_| 3).unwrap();
        assert!(!held.goes, "CONTROL: held for every link");
        let _ = cache.send(0, 2, b"b", SendKind::Event, |_| 3).unwrap();
        // A queue of one: the first goes for the three links it was to go to.
        assert_eq!(cache.counts().deferred_overwritten, 3);
        let linked = begin(&mut cache, 7);
        let _ = cache.send(0, 3, b"c", SendKind::Event, |_| 2).unwrap();
        // "b" is given up for the two others and for the new link by its own list: three more.
        assert_eq!(cache.counts().deferred_overwritten, 6);
        cache.leave_answer(unknown, true);
        cache.end_answer(false);
        let mut out = [0u8; 4];
        let all = cache.next_owed(Owed::All, &mut out).expect("due");
        cache.owed_went(Owed::All, &all, false);
        // "c" is taken by no link: the two others; the linked one is still owed it.
        assert_eq!(cache.counts().deferred_overwritten, 8);
        cache.link_gone(linked);
        assert_eq!(cache.counts().deferred_overwritten, 9);
    }

    /// One given up for want of room after it was handed out, and then sent, counts no more for any of
    /// the links it counted for; one that was not sent stays counted, once.
    #[test]
    fn a_frame_of_every_links_given_up_as_it_goes_is_counted_for_each_link_unless_it_went() {
        for sent in [false, true] {
            let s = shape(2, 1, 4);
            let mut bytes = storage_keeping(s, 0);
            let mut cache = ReplayPublisher::new(&mut bytes, s, DEPTH_MAX, true).unwrap();
            let unknown = begin(&mut cache, 0);
            let _ = cache.send(0, 1, b"a", SendKind::Event, |_| 3).unwrap();
            cache.leave_answer(unknown, true);
            cache.end_answer(false);
            let mut out = [0u8; 4];
            let all = cache.next_owed(Owed::All, &mut out).expect("due");
            cache.record(0, 2, b"x").unwrap();
            cache.record(0, 3, b"y").unwrap();
            assert_eq!(cache.counts().deferred_overwritten, 3, "CONTROL: given up");
            cache.owed_went(Owed::All, &all, sent);
            let stays = if sent { 0 } else { 3 };
            assert_eq!(cache.counts().deferred_overwritten, stays);
        }
    }

    /// What every link is owed is handed out whenever it is said to be due, though a send under way is
    /// ahead of what a link with an answer is owed: that link is passed over, and has the frame behind
    /// that send. Turned red by one of the two that asks of that send and one that does not, which has
    /// who sends look for ever.
    #[test]
    fn what_every_link_is_owed_is_handed_out_as_it_is_due() {
        let s = shape(4, 1, 4);
        let mut bytes = storage_keeping(s, 4);
        let mut cache = ReplayPublisher::new(&mut bytes, s, DEPTH_MAX, true).unwrap();
        let ahead = cache.send(0, 1, b"p", SendKind::Event, |_| 1).unwrap();
        let place = cache.take_place().unwrap();
        let from = cache.begin_answer(place, 7);
        let unknown = begin(&mut cache, 0);
        let held = cache.send(0, 2, b"q", SendKind::Event, |_| 1).unwrap();
        assert!(!held.goes, "CONTROL");
        for answer in [place, unknown] {
            send(&mut cache, answer, usize::MAX);
            cache.leave_answer(answer, true);
        }
        cache.end_answer(false);
        cache.answer_over(place, false);
        assert!(cache.is_due_to_all());
        let mut out = [0u8; 4];
        let all = cache.next_owed(Owed::All, &mut out).expect("it is due");
        assert!(all.as_of >= from, "it passes the link over");
        cache.owed_went(Owed::All, &all, true);
        assert!(!cache.is_due_to_all());
        assert_eq!(cache.due(), 0, "the first send is ahead of it");
        cache.send_went(&ahead);
        assert_eq!(drain(&mut cache, Owed::Link(place)), [b"q"]);
        assert!(cache.may_let_go(place));
    }

    /// Of the events held for a link the latest `max(1, depth / 2)` stay, and each other link has as many
    /// of its own; one that began to go out is held no more, and stays beside them. With the policy off
    /// none is held. Turned red by a queue as long as the storage, one that two links share, or a frame
    /// given up that a link has a part of.
    #[test]
    fn a_link_is_held_the_latest_events_of_half_a_ring() {
        for holds in [true, false] {
            let s = shape(4, 1, 4);
            let mut bytes = storage_keeping(s, 16);
            let mut cache = ReplayPublisher::new(&mut bytes, s, DEPTH_MAX, holds).unwrap();
            let [first, second] = [7, 8].map(|link| begin(&mut cache, link));
            let told = [b"e1", b"e2", b"e3"].map(|frame| put(&mut cache, frame, SendKind::Event));
            let overwrote = Dispatch::Deferred { overwrote: true };
            if !holds {
                assert_eq!(told, [Dispatch::Now; 3]);
                assert_eq!(cache.held(), 3);
                continue;
            }
            assert_eq!(told, [DEFERRED, DEFERRED, overwrote]);
            assert_eq!(cache.counts().deferred_overwritten, 2, "one for each link");
            cache.leave_answer(first, true);
            cache.answer_over(first, false);
            let mut out = [0u8; 4];
            let part = cache.next_owed(Owed::Link(first), &mut out).unwrap();
            assert_eq!(out[..part.len], *b"e2");
            put(&mut cache, b"e4", SendKind::Event);
            assert_eq!(cache.counts().deferred_overwritten, 3, "the second link's");
            cache.owed_went(Owed::Link(first), &part, true);
            assert_eq!(drain(&mut cache, Owed::Link(first)), [b"e3", b"e4"]);
            cache.leave_answer(second, true);
            cache.answer_over(second, false);
            assert_eq!(drain(&mut cache, Owed::Link(second)), [b"e3", b"e4"]);
        }
    }

    /// Of two answers to one link the second takes over what the link was still owed, which goes behind
    /// it with what is sent from then on, each once and in order, though that answer has some of it. A
    /// frame the link has a part of goes on for the first, and before the rest. Turned red by a frame
    /// that is sent between the two answers, by one owed twice, or by one left to the answer alone,
    /// which another than the link's subscriber may have asked for.
    #[test]
    fn the_last_answer_of_a_link_has_what_the_link_was_owed() {
        let s = shape(8, 1, 4);
        let mut bytes = storage_keeping(s, 4);
        let mut cache = ReplayPublisher::new(&mut bytes, s, DEPTH_MAX, true).unwrap();
        let first = begin(&mut cache, 7);
        for (time, frame) in (1..).zip([b"a", b"b", b"c"]) {
            let sent = cache.send(0, time, frame, SendKind::Event, |_| 1).unwrap();
            cache.send_went(&sent);
        }
        cache.leave_answer(first, true);
        cache.answer_over(first, false);
        let mut out = [0u8; 4];
        let part = cache.next_owed(Owed::Link(first), &mut out).unwrap();
        assert_eq!(out[..part.len], *b"a");
        let last = begin(&mut cache, 7);
        let sent = cache.send(0, 4, b"d", SendKind::Event, |_| 1).unwrap();
        cache.send_went(&sent);
        assert_eq!(cache.next_owed(Owed::Link(last), &mut out), None);
        assert_eq!(send(&mut cache, last, usize::MAX).0, [b"a", b"b", b"c"]);
        cache.leave_answer(last, true);
        cache.answer_over(last, false);
        assert_eq!(cache.next_owed(Owed::Link(last), &mut out), None, "behind");
        assert_eq!(cache.due(), 0);
        cache.owed_went(Owed::Link(first), &part, true);
        assert_eq!(cache.due(), first.bit() | last.bit());
        assert!(cache.may_let_go(first), "the last stands for its link");
        cache.let_go(first);
        assert_eq!(drain(&mut cache, Owed::Link(last)), [b"b", b"c", b"d"]);
        assert!(cache.may_let_go(last));
        cache.let_go(last);
        assert_eq!(cache.phase(), Phase::Idle);
        assert_eq!(cache.counts().deferred_overwritten, 0);
    }

    /// An answer on another link than a stopped one's is over by itself, and what is sent behind it
    /// goes to its link though the first is stopped still. Turned red by one link's debt that waits
    /// for another's.
    #[test]
    fn a_link_is_sent_what_it_is_owed_while_another_is_stopped() {
        let s = shape(4, 1, 4);
        let mut bytes = storage_keeping(s, 4);
        let mut cache = ReplayPublisher::new(&mut bytes, s, DEPTH_MAX, true).unwrap();
        let [stopped, other] = [7, 8].map(|link| begin(&mut cache, link));
        put(&mut cache, b"one", SendKind::Event);
        cache.leave_answer(other, true);
        cache.answer_over(other, false);
        assert_eq!(cache.due(), other.bit());
        assert_eq!(drain(&mut cache, Owed::Link(other)), [b"one"]);
        assert!(cache.may_let_go(other));
        cache.let_go(other);
        assert_eq!(cache.phase(), Phase::Serving);
        put(&mut cache, b"two", SendKind::Event);
        cache.leave_answer(stopped, true);
        cache.answer_over(stopped, false);
        assert_eq!(drain(&mut cache, Owed::Link(stopped)), [b"one", b"two"]);
    }

    /// Where the storage is full the oldest frame that is owed alone is given up and counted, no frame an answer needs is, and the one a link has a part of is not. Turned red by an
    /// answer cut for a frame that is owed, a frame lost uncounted, or by one given up half sent.
    #[test]
    fn with_no_room_left_the_oldest_frame_owed_is_given_up_and_no_answer_cut() {
        let s = shape(2, 1, 4);
        let mut bytes = storage_keeping(s, 3);
        let mut cache = ReplayPublisher::new(&mut bytes, s, DEPTH_MAX, false).unwrap();
        for frame in [b"h1", b"h2"] {
            put(&mut cache, frame, SendKind::Event);
        }
        let sent = begin(&mut cache, 7);
        for frame in [b"e1", b"e2", b"e3"] {
            put(&mut cache, frame, SendKind::Event);
        }
        assert_eq!(cache.counts().deferred_overwritten, 0);
        put(&mut cache, b"e4", SendKind::Event);
        assert_eq!(cache.counts().deferred_overwritten, 1, "e1");
        assert_eq!(send(&mut cache, sent, usize::MAX).0, [b"h1", b"h2"]);
        cache.leave_answer(sent, true);
        cache.answer_over(sent, false);
        let mut out = [0u8; 4];
        let to = Owed::Link(sent);
        let part = cache.next_owed(to, &mut out).unwrap();
        assert_eq!(out[..part.len], *b"e2");
        for frame in [b"e5", b"e6"] {
            put(&mut cache, frame, SendKind::Event);
        }
        put(&mut cache, b"e7", SendKind::Event);
        assert_eq!(cache.counts().deferred_overwritten, 2, "e3");
        let part = cache.next_owed(to, &mut out).unwrap();
        assert_eq!((&out[..part.len], part.again), (&b"e2"[..], true));
        assert_eq!(drain(&mut cache, to), [b"e2", b"e4", b"e5", b"e6", b"e7"]);
        assert_eq!(cache.counts().deferred_overwritten, 2);
        assert_eq!(cache.kept, 0);
    }

    /// With no place for any other frame the one a link has a part of is given up too, and the link
    /// is told apart that the next is another. One that went whole all the same is counted no more.
    /// Turned red by a frame that follows the part of one that is gone as though it were the rest of
    /// it, or by one that is on its link and counted as given up.
    #[test]
    fn a_frame_given_up_half_sent_is_not_handed_out_again() {
        let s = shape(1, 1, 4);
        let mut bytes = storage(s);
        let mut cache = ReplayPublisher::new(&mut bytes, s, DEPTH_MAX, false).unwrap();
        let to = Owed::Link(begin(&mut cache, 7));
        put(&mut cache, b"e1", SendKind::Event);
        let mut out = [0u8; 4];
        let part = cache.next_owed(to, &mut out).unwrap();
        put(&mut cache, b"e2", SendKind::Event);
        assert_eq!(cache.counts().deferred_overwritten, 1);
        cache.owed_went(to, &part, true);
        assert_eq!(cache.counts().deferred_overwritten, 0, "it went");
        let next = cache.next_owed(to, &mut out).unwrap();
        assert_eq!((&out[..next.len], next.again), (&b"e2"[..], false));
        put(&mut cache, b"e3", SendKind::Event);
        cache.owed_went(to, &next, false);
        assert_eq!(cache.counts().deferred_overwritten, 1, "it did not");
    }

    /// A frame handed out for a link and given up while it is on its way stays ahead of what a later
    /// answer of the link is owed, until it is told the end of or its sender asks for the next: with
    /// the frame given up letting go of that place, "e3" would leave first and the link hear "e1"
    /// behind it.
    #[test]
    fn a_frame_given_up_on_its_way_is_not_overtaken_on_its_link() {
        for comes_back in [true, false] {
            let s = shape(1, 1, 4);
            let mut bytes = storage_keeping(s, 1);
            let mut cache = ReplayPublisher::new(&mut bytes, s, DEPTH_MAX, false).unwrap();
            let mut out = [0u8; 4];
            let one = begin(&mut cache, 7);
            let other = Owed::Link(begin(&mut cache, 8));
            put(&mut cache, b"e1", SendKind::Event);
            let part = cache.next_owed(Owed::Link(one), &mut out).unwrap();
            assert_eq!(&out[..part.len], b"e1");
            let went = cache.next_owed(other, &mut out).unwrap();
            cache.owed_went(other, &went, true);
            put(&mut cache, b"e2", SendKind::Event);
            // The other link stops in "e2", so both places hold a frame that is handed out.
            cache.next_owed(other, &mut out).unwrap();
            let later = begin(&mut cache, 7);
            cache.leave_answer(one, true);
            cache.answer_over(one, false);
            assert!(cache.next_owed(Owed::Link(later), &mut out).is_none());
            put(&mut cache, b"e3", SendKind::Event);
            assert_eq!(cache.owed_to(one), 0, "given up for \"e3\"");
            assert!(
                cache.next_owed(Owed::Link(later), &mut out).is_none(),
                "\"e1\" may be on its way"
            );
            if comes_back {
                cache.owed_went(Owed::Link(one), &part, true);
            } else {
                // Refused there, it is not sent again.
                assert!(cache.next_owed(Owed::Link(one), &mut out).is_none());
            }
            assert!(cache.may_let_go(one));
            cache.let_go(one);
            assert_eq!(drain(&mut cache, Owed::Link(later)), [b"e2", b"e3"]);
        }
    }

    /// A frame handed out for a link behind one that was given up, whose sender puts nothing more in its
    /// run, is that link's next whatever answer of it begins meanwhile: handed out again it goes first,
    /// and what the later answer is owed behind it.
    #[test]
    fn a_frame_its_sender_leaves_for_the_next_run_is_not_overtaken() {
        let s = shape(2, 1, 4);
        let mut bytes = storage(s);
        let mut cache = ReplayPublisher::new(&mut bytes, s, DEPTH_MAX, false).unwrap();
        let mut out = [0u8; 4];
        let one = begin(&mut cache, 7);
        for frame in [b"e1", b"e2"] {
            put(&mut cache, frame, SendKind::Event);
        }
        cache.next_owed(Owed::Link(one), &mut out).unwrap();
        put(&mut cache, b"e3", SendKind::Event);
        assert_eq!(cache.counts().deferred_overwritten, 1, "\"e1\" given up");
        let left = cache.next_owed(Owed::Link(one), &mut out).unwrap();
        assert_eq!((&out[..left.len], left.again), (&b"e2"[..], false));
        let later = begin(&mut cache, 7);
        cache.leave_answer(one, true);
        cache.answer_over(one, false);
        assert_eq!((cache.owed_to(one), cache.owed_to(later)), (1, 1));
        assert!(cache.next_owed(Owed::Link(later), &mut out).is_none());
        cache.run_begins(one);
        assert_eq!(cache.due() & one.bit(), one.bit());
        let left = cache.next_owed(Owed::Link(one), &mut out).unwrap();
        assert_eq!((&out[..left.len], left.again), (&b"e2"[..], true));
        cache.owed_went(Owed::Link(one), &left, true);
        assert!(cache.may_let_go(one));
        cache.let_go(one);
        assert_eq!(drain(&mut cache, Owed::Link(later)), [b"e3"]);
    }

    /// The same of a frame every link is sent: one whose answer began since hears it by itself, and what
    /// it is owed goes behind.
    #[test]
    fn a_frame_given_up_on_its_way_to_every_link_is_not_overtaken() {
        let s = shape(1, 1, 4);
        let mut bytes = storage(s);
        let mut cache = ReplayPublisher::new(&mut bytes, s, DEPTH_MAX, true).unwrap();
        let mut out = [0u8; 4];
        let unnamed = begin(&mut cache, 0);
        put(&mut cache, b"e1", SendKind::Event);
        cache.leave_answer(unnamed, true);
        cache.end_answer(false);
        let part = cache.next_owed(Owed::All, &mut out).unwrap();
        let link = begin(&mut cache, 7);
        cache.leave_answer(link, true);
        cache.answer_over(link, false);
        let sent = cache.send(0, 1, b"e2", SendKind::Event, |_| 1).unwrap();
        assert!(!sent.goes, "behind \"e1\"");
        assert_eq!(cache.counts().deferred_overwritten, 1, "\"e1\" given up");
        assert!(cache.next_owed(Owed::Link(link), &mut out).is_none());
        assert_eq!(cache.due(), 0);
        cache.owed_went(Owed::All, &part, true);
        assert_eq!(cache.counts().deferred_overwritten, 0, "it went");
        assert_eq!(drain(&mut cache, Owed::Link(link)), [b"e2"]);
        assert_eq!(drain(&mut cache, Owed::All), [b"e2"]);
        assert!(cache.may_let_go(link));
    }

    /// The same with nothing owed to every link behind it, the frame having made room for one that is
    /// recorded alone: the sends are held for it until its sender says it went, or asks for the next,
    /// and go out by themselves from there on.
    #[test]
    fn a_frame_given_up_on_its_way_with_none_behind_it_holds_the_sends_till_it_went() {
        for comes_back in [true, false] {
            let s = shape(1, 1, 4);
            let mut bytes = storage(s);
            let mut cache = ReplayPublisher::new(&mut bytes, s, DEPTH_MAX, true).unwrap();
            let mut out = [0u8; 4];
            let unnamed = begin(&mut cache, 0);
            put(&mut cache, b"e1", SendKind::Event);
            cache.leave_answer(unnamed, true);
            cache.end_answer(false);
            let part = cache.next_owed(Owed::All, &mut out).unwrap();
            let link = begin(&mut cache, 7);
            cache.leave_answer(link, true);
            cache.answer_over(link, false);
            cache.record(0, 1, b"e2").unwrap();
            assert_eq!((cache.held(), cache.phase()), (0, Phase::Releasing));
            assert!(cache.is_due_to_all(), "who sends it is asked for it");
            assert!(!cache.may_let_go(link), "\"e1\" passes the link over");
            if comes_back {
                cache.owed_went(Owed::All, &part, true);
            } else {
                assert!(cache.next_owed(Owed::All, &mut out).is_none());
            }
            assert!(!cache.is_due_to_all());
            assert!(cache.may_let_go(link));
            cache.let_go(link);
            assert_eq!(cache.phase(), Phase::Idle);
            assert!(
                cache
                    .send(0, 1, b"e3", SendKind::Event, |_| 1)
                    .unwrap()
                    .goes
            );
        }
    }

    /// A link whose frame stopped is asked for by no one while its own look is waited for, and by who had
    /// the room to send from once a run of it came and could not have that. Turned red by a link never
    /// run again, its look taken by a run that sent nothing.
    #[test]
    fn a_stopped_link_whose_run_sent_nothing_is_asked_for_again() {
        let s = shape(2, 1, 4);
        let mut bytes = storage_keeping(s, 4);
        let mut cache = ReplayPublisher::new(&mut bytes, s, DEPTH_MAX, false).unwrap();
        let answer = begin(&mut cache, 7);
        put(&mut cache, b"a", SendKind::Event);
        let (to, mut out) = (Owed::Link(answer), [0u8; 4]);
        cache.run_begins(answer);
        let stops = cache.next_owed(to, &mut out).unwrap();
        assert_eq!(cache.due(), 0, "its look brings it");
        cache.run_begins(answer);
        assert_eq!(
            cache.due(),
            answer.bit(),
            "the run had no room to send from"
        );
        cache.run_begins(answer);
        let goes_on = cache.next_owed(to, &mut out).unwrap();
        assert_eq!((goes_on.again, goes_on.seq), (true, stops.seq));
        assert_eq!(cache.due(), 0);
        cache.owed_went(to, &goes_on, true);
        cache.leave_answer(answer, true);
        cache.answer_over(answer, false);
        cache.run_begins(answer);
        assert!(cache.may_let_go(answer));
        cache.let_go(answer);
        assert_eq!((cache.due(), cache.phase()), (0, Phase::Idle));
    }

    /// A frame that is owed is found by a walk or two of the frames, whether one link is stopped in a
    /// frame or ten, and who is due by less than one for each of them. Turned red by a walk for each
    /// frame and each stopped link: the program's puts and the session's reader wait in turn for whoever
    /// makes it, who has the cache.
    #[test]
    fn a_frame_owed_is_found_in_the_same_looks_whatever_links_are_stopped() {
        for links in [1_u64, 10] {
            let s = shape(32, 1, 4);
            let mut bytes = storage_keeping(s, 40);
            let mut cache = ReplayPublisher::new(&mut bytes, s, DEPTH_MAX, true).unwrap();
            let answers: Vec<Answer> = (1..=links).map(|link| begin(&mut cache, link)).collect();
            let mut out = [0u8; 4];
            put(&mut cache, b"a", SendKind::Event);
            for &answer in &answers {
                cache.leave_answer(answer, true);
                cache.answer_over(answer, false);
                assert!(cache.next_owed(Owed::Link(answer), &mut out).is_some());
            }
            for _ in 0..40 {
                put(&mut cache, b"b", SendKind::Event);
            }
            let places = cache.places();
            assert!(places > 32, "CONTROL: the frame handed out left its ring");
            cache.looks.set(0);
            let to = Owed::Link(answers[0]);
            let went = cache.next_owed(to, &mut out).unwrap();
            assert!(went.again, "CONTROL");
            let looks = cache.looks.take();
            assert!(looks <= 2 * places, "{links} links: {looks} for {places}");
            assert_eq!(cache.due(), 0, "each waits for its own link");
            let looks = cache.looks.take();
            assert!(looks <= 2 * places, "{links} links: {looks} for {places}");
            cache.owed_went(to, &went, true);
            cache.looks.set(0);
            assert_eq!(cache.due(), answers[0].bit());
            let looks = cache.looks.take();
            assert!(looks <= 2 * places, "{links} links: {looks} for {places}");
        }
    }

    /// A frame its link never took is counted as its kind is, one its caller gives up and each one
    /// that is owed as the link goes, whose answer is short; one that was sent is not. Turned red by a
    /// frame neither sent nor counted, or a link that is gone passed over still.
    #[test]
    fn what_a_link_that_is_gone_was_owed_is_counted() {
        let s = shape(6, 1, 4);
        let mut bytes = storage(s);
        let mut cache = ReplayPublisher::new(&mut bytes, s, DEPTH_MAX, true).unwrap();
        let answer = begin(&mut cache, 7);
        for (frame, kind) in [
            (b"e1", SendKind::Event),
            (b"p1", SendKind::Periodic),
            (b"e2", SendKind::Event),
            (b"e3", SendKind::Event),
        ] {
            put(&mut cache, frame, kind);
        }
        let given_up = |cache: &ReplayPublisher<'_>| {
            let counts = cache.counts();
            (counts.deferred_overwritten, counts.periodic_replaced)
        };
        cache.leave_answer(answer, false);
        cache.answer_over(answer, false);
        cache.answer_over(answer, true);
        assert_eq!(cache.counts().answers_short, 1, "it did not send the whole");
        let mut out = [0u8; 4];
        for sent in [true, false] {
            let frame = cache.next_owed(Owed::Link(answer), &mut out).unwrap();
            cache.owed_went(Owed::Link(answer), &frame, sent);
        }
        assert_eq!(given_up(&cache), (0, 1), "p1");
        cache.link_gone(answer);
        assert_eq!(given_up(&cache), (2, 1), "e2 and e3");
        assert_eq!((cache.phase(), cache.standing()), (Phase::Idle, 0));
        assert_eq!(cache.counts().answers_short, 1);

        let early = cache.take_place().unwrap();
        cache.link_gone(early);
        cache.begin_answer(early, 8);
        assert_eq!((cache.phase(), cache.standing()), (Phase::Idle, 0));
        assert_eq!(cache.counts().answers_short, 2);
    }

    /// A frame recorded and not sent is owed to no link, and is in the answers that begin after it
    /// alone. Turned red by one a link is sent behind its answer.
    #[test]
    fn a_frame_recorded_alone_is_owed_to_no_link() {
        let s = shape(2, 1, 4);
        let mut bytes = storage(s);
        let mut cache = ReplayPublisher::new(&mut bytes, s, DEPTH_MAX, true).unwrap();
        let answer = begin(&mut cache, 7);
        cache.record(0, 1, b"r1").unwrap();
        assert_eq!((cache.held(), cache.owed_links()), (0, 0));
        let after = begin(&mut cache, 8);
        assert_eq!(send(&mut cache, after, usize::MAX).0, [b"r1"]);
        put(&mut cache, b"e1", SendKind::Event);
        assert_eq!(cache.owed_links(), answer.bit() | after.bit());
        cache.close();
        assert_eq!(
            drain(&mut cache, Owed::Link(answer)),
            [b"e1"],
            "it waits for no answer"
        );
    }

    /// An answer is counted as short where its final did not leave behind the whole, whole ones not.
    /// Turned red by an end counted for no answer.
    #[test]
    fn an_answer_cut_is_counted() {
        let s = shape(1, 1, 4);
        let mut bytes = storage(s);
        let mut cache = ReplayPublisher::new(&mut bytes, s, DEPTH_MAX, true).unwrap();
        cache.end_answer(true);
        assert_eq!(cache.counts().answers_short, 0, "no answer in progress");
        assert_eq!(cache.phase(), Phase::Idle);
        for cut in [true, false] {
            begin(&mut cache, 0);
            assert_eq!(cache.phase(), Phase::Serving);
            cache.end_answer(cut);
        }
        let counts = cache.counts();
        assert_eq!((counts.answers, counts.answers_short), (2, 1));
        assert_eq!(put(&mut cache, b"x", SendKind::Event), Dispatch::Now);
    }
}
