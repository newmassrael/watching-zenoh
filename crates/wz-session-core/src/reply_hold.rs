// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a consolidating get holds back, and the rule it holds by.
//!
//! A get asked under `Latest` delivers one reply per key, the most recent, when its last Final
//! arrives; one asked under `Monotonic` delivers a reply as it arrives unless a more recent one
//! of its key went first, which nothing says of a reply with no timestamp ([`consolidate`]). Both keep something of every key they have seen until the get ends: the
//! whole reply under `Latest`, its key and its stamp under `Monotonic`. The rule is one function
//! over a [`ReplyHold`] ([`consolidate`], [`flush_latest`]), whatever holds the replies: the
//! owned replies of one get on the heap (`reply_sink::HeapHold`), or the rows of the session's
//! one table of held replies ([`HeldReplies`]), each get's rows a chain its own row in the gets'
//! table keeps ([`HeldChain`]), its bytes in the row, so holding a reply takes no allocation, and
//! each row is marked free where it lies once let go of, by the hold or, for rows lent out for a
//! delivery, by their holder with no lock on the hold. A row of that table is made once and
//! then filled, freed and filled again where it lies: a row is the room of a whole reply, and a
//! reply is a few dozen bytes of it, so nothing writes or moves a row whole after it is made.
//!
//! [`ReplyHold`]: crate::reply_hold::ReplyHold
//! [`consolidate`]: crate::reply_hold::consolidate
//! [`flush_latest`]: crate::reply_hold::flush_latest
//! [`HeldReplies`]: crate::reply_hold::HeldReplies

use crate::bounded::{BoundedVec, Profile, SeqBacking, SeqGrow, Storage, VecColumn, VecRows};
use crate::byte_run::ReplyRun;
use crate::caps;
use crate::policy::{ConsolidationTie, HeldRepliesAtDeadline};
use crate::query_mode::ConsolidationMode;
use crate::reply_sink::{ReplyKind, ReplyRef};
use crate::reply_stage::TimestampParts;
use crate::sample::{QosLevel, SourceInfo, SourceRef};
use core::ptr::NonNull;

/// The row one held reply keeps its bytes in: the ids its stamp and its responder name, its key and
/// its payload, and with them its encoding schema and its attachment, which share the room.
type HoldRow<S> = BoundedVec<
    u8,
    {
        let ids = ZID_BYTES * 2;
        let payload = caps::MAX_REPLY_PAYLOAD_BYTES;
        let key = caps::MAX_KEYEXPR_BYTES;
        match payload.checked_add(key) {
            Some(bytes) => bytes.saturating_add(ids),
            None => usize::MAX,
        }
    },
    S,
>;

/// The bytes one held reply keeps in its row (`HoldRow`).
pub const HOLD_ROW_BYTES: usize = HoldRow::<crate::bounded::Static>::ROWS;

/// The longest id a timestamp or a responder names on the wire.
const ZID_BYTES: usize = 16;

/// The runs of bytes a held reply keeps, one after another in its row: its key, the ids of its
/// stamp and its responder, its payload, its schema and its attachment.
const RUNS: usize = 6;
const KEY: usize = 0;
const STAMP_ID: usize = 1;
const RESPONDER_ID: usize = 2;
const PAYLOAD: usize = 3;
const SCHEMA: usize = 4;
const ATTACHMENT: usize = 5;

/// Why a reply was not held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoldRefused {
    /// Every row of the hold is taken.
    Full,
    /// The reply's key, ids, payload, schema and attachment together are more than a row keeps.
    TooLarge,
}

/// What a hold did with a reply it was offered ([`ReplyHold::offer`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Offered {
    /// Held as the latest of its key.
    Held,
    /// Not taking the place of what its key holds: nothing changed.
    Stale,
}

/// What a consolidating get keeps of the replies it has seen, one per key.
pub trait ReplyHold {
    /// Hold `reply` as the latest of its key, in place of what was held for it, where nothing is
    /// held for its key or it takes the place of what is by `tie` ([`displaces_held`]); a reply
    /// that does not take it is [`Offered::Stale`] and changes nothing. One look for the
    /// key answers both, so the key is found once. `whole` is `false` where only its key and its
    /// stamp are read again.
    fn offer(
        &mut self,
        reply: &ReplyRef<'_>,
        whole: bool,
        tie: ConsolidationTie,
    ) -> Result<Offered, HoldRefused>;
    /// Hand every whole reply held to `each`, and hold nothing after: under `rid`, the request id
    /// of the get they answer, where the hold keeps none of its own.
    fn drain(&mut self, rid: crate::wire_id::RequestId, each: &mut dyn FnMut(&ReplyRef<'_>));
}

/// What a session's policies say of the replies its consolidating gets hold: what a get's
/// deadline hands of them, and which reply of a key a tie keeps. Each get is made with its
/// session's, so a hold reads the value its session holds and not the build's alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HoldRules {
    /// `held-replies-at-deadline`.
    pub at_deadline: HeldRepliesAtDeadline,
    /// `consolidation-tie`.
    pub tie: ConsolidationTie,
}

impl HoldRules {
    /// The rules `policy` holds.
    pub const fn of(policy: &crate::policy::SessionPolicy) -> Self {
        Self {
            at_deadline: policy.held_replies_at_deadline(),
            tie: policy.consolidation_tie(),
        }
    }
}

impl ConsolidationTie {
    /// Whether a reply stamped `new` takes the place of the reply stamped `held` that its key
    /// holds, by this rule.
    ///
    /// `First` is zenoh-pico's: it reads the time alone, an unstamped reply's as the zero of the
    /// null stamp it decodes, and drops a reply whose time is not later
    /// (`vendor/zenoh-pico/src/session/query.c` @
    /// `if (msg->_commons._timestamp.time <= pen_rep->_tstamp.time) {`), so the first of replies
    /// of one time stays, whatever their sources.
    ///
    /// `Last` is zenoh's: it compares `Option<uhlc::Timestamp>` with `>=`
    /// (`zenoh/src/api/session.rs` @ `>= reply.result.as_ref().unwrap().timestamp`). The stamp is
    /// ordered by its time and then its id, and `Option` puts `None` below every `Some`, so the
    /// order is `(time, zid)` with an unstamped reply lowest, and the later of a tie stays.
    #[inline]
    pub fn displaces(
        self,
        new: Option<TimestampParts<'_>>,
        held: Option<TimestampParts<'_>>,
    ) -> bool {
        match self {
            Self::First => {
                let time = |stamp: Option<TimestampParts<'_>>| stamp.map_or(0, |stamp| stamp.time);
                time(new) > time(held)
            }
            Self::Last => match (new, held) {
                (None, None) | (Some(_), None) => true,
                (None, Some(_)) => false,
                (Some(n), Some(h)) => (n.time, n.zid) >= (h.time, h.zid),
            },
        }
    }
}

/// Whether a reply stamped `new` takes the place of the reply stamped `held` that its key holds,
/// by `tie`, its session's `consolidation-tie` ([`ConsolidationTie::displaces`]), read as the
/// build can hold it: a build whose domain is one value runs that value's rule alone.
#[inline]
pub fn displaces_held(
    tie: ConsolidationTie,
    new: Option<TimestampParts<'_>>,
    held: Option<TimestampParts<'_>>,
) -> bool {
    crate::policy_binding::in_build(tie).displaces(new, held)
}

/// What [`consolidate`] did with a reply.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Consolidated {
    /// Handed on now.
    Forwarded,
    /// Held until the get ends.
    Held,
    /// Not taking the place of what its key already had: dropped.
    Stale,
    /// Not held for want of room: handed on at once, unconsolidated, and counted by the hold. A
    /// get past its room may so deliver two replies of one key, where an unbounded hold would
    /// deliver the latest; it loses none.
    Refused(HoldRefused),
}

/// Apply `mode` to `reply`, holding in `hold` by `tie` and handing on through `forward`.
///
/// An Err reply is never consolidated: upstream calls back an Err from an arm of its own that
/// never runs the consolidation match (its Err result has no key to hold it under), so it is
/// forwarded at once in every mode. `None` forwards everything. `Monotonic` forwards a reply
/// that is not stale and keeps its key and stamp. `Latest` holds the reply whole until
/// [`flush_latest`].
///
/// `Monotonic` promises that the times of a key's replies rise
/// (`vendor/zenoh-pico/include/zenoh-pico/api/constants.h` @ `ts2 > ts1. It optimizes latency.`),
/// and a reply with no timestamp has none to break that by. Under `First` it is forwarded and
/// leaves the time held for its key as it was; under `Last` it is ordered below every stamped one,
/// as zenoh orders it, and is stale after one.
pub fn consolidate<H: ReplyHold + ?Sized>(
    mode: ConsolidationMode,
    tie: ConsolidationTie,
    hold: &mut H,
    reply: &ReplyRef<'_>,
    forward: &mut dyn FnMut(&ReplyRef<'_>),
) -> Consolidated {
    if reply.kind == ReplyKind::Err || mode == ConsolidationMode::None {
        forward(reply);
        return Consolidated::Forwarded;
    }
    let latest = mode == ConsolidationMode::Latest;
    if !latest
        && reply.timestamp.is_none()
        && crate::policy_binding::in_build(tie) == ConsolidationTie::First
    {
        forward(reply);
        return Consolidated::Forwarded;
    }
    match hold.offer(reply, latest, tie) {
        Ok(Offered::Stale) => Consolidated::Stale,
        Ok(Offered::Held) if latest => Consolidated::Held,
        Ok(Offered::Held) => {
            forward(reply);
            Consolidated::Forwarded
        }
        // Under `Monotonic` a reply not held is still not stale: it goes on, and only the
        // staleness record of its key is lost.
        Err(_) if !latest => {
            forward(reply);
            Consolidated::Forwarded
        }
        // Under `Latest` a reply with no room is handed on now rather than lost: the hold is a
        // fixed room, and a reply it cannot keep is still the get's answer.
        Err(why) => {
            forward(reply);
            Consolidated::Refused(why)
        }
    }
}

/// Hand on what a `Latest` get held, at its end (its last Final, or its deadline before the
/// timeout's error); nothing in any other mode, whose hold is only a staleness record.
pub fn flush_latest<H: ReplyHold + ?Sized>(
    mode: ConsolidationMode,
    hold: &mut H,
    rid: crate::wire_id::RequestId,
    forward: &mut dyn FnMut(&ReplyRef<'_>),
) {
    if mode == ConsolidationMode::Latest {
        hold.drain(rid, forward);
    }
}

/// One held reply, read as a reply: the row after it in its chain, what it is, and its bytes (the
/// [`RUNS`] of it, one after another) in the row. It is delivered from the row where it
/// lies, its get's chain lent out whole ([`HeldView::lend_chain`]), so it is handed on with no lock
/// on the hold and no copy of it.
pub struct HeldReply<P: Storage> {
    /// The link of the row after it in its get's chain; [`NIL`] for the last.
    next: u16,
    /// Whether the row is free: set by whoever let go of it once it read the row for the last
    /// time, the hold or the holder of a chain lent out ([`HeldLentChain::give_back`]), and
    /// cleared by the hold that fills it.
    free: crate::atomic::AtomicBool,
    kind: ReplyKind,
    whole: bool,
    qos: Option<QosLevel>,
    /// The stamp's time, where the row keeps its id.
    time: u64,
    /// The responder's entity, where the row keeps its id.
    eid: u32,
    source_info: Option<SourceInfo>,
    encoding: Option<u32>,
    /// Which of the runs the reply carries, a bit each by its place.
    carried: u8,
    /// Where each run ends in the row.
    ends: [usize; RUNS],
    #[cfg(feature = "pubsub-ts-stack")]
    ts_stack: Option<crate::ts_stack::TsStack>,
    #[cfg(feature = "pubsub-ts-stack")]
    routed: bool,
    #[cfg(feature = "link-peer")]
    link_peer: Option<crate::session_zid::SessionZid>,
    /// The chunk of shared memory a whole reply's payload lies in, held by a reference of the row's
    /// own and not copied into `bytes`: zenoh holds the reply whole, its buffer with it
    /// (`zenoh/src/api/session.rs` @
    /// `ConsolidationMode::Auto | ConsolidationMode::Latest => {`), so the getter is handed
    /// the buffer at the end of the get, and a chunk of any size is held where the row's room
    /// would refuse its bytes. Let go of with the row.
    #[cfg(all(feature = "transport-shm", feature = "rx-shared-bytes"))]
    shared: HeldChunk,
    bytes: HoldRow<P::Scratch>,
}

/// The chunk of shared memory a held row holds, let go of by the row's one holder through a
/// shared reference to it: the hold for a row of a chain, the holder of a lent chain for its rows,
/// whose let-go takes no lock ([`HeldLentChain::give_back`]).
#[cfg(all(feature = "transport-shm", feature = "rx-shared-bytes"))]
struct HeldChunk(core::cell::UnsafeCell<Option<crate::link::RxBytes>>);

// SAFETY: the chunk is read and written by the row's one holder alone (above), never by two
// threads at once.
#[cfg(all(feature = "transport-shm", feature = "rx-shared-bytes"))]
unsafe impl Sync for HeldChunk {}

#[cfg(all(feature = "transport-shm", feature = "rx-shared-bytes"))]
impl HeldChunk {
    /// The chunk, read by the row's holder.
    fn get(&self) -> Option<&crate::link::RxBytes> {
        // SAFETY: written only by the row's holder, who is the reader here (`HeldChunk`).
        unsafe { &*self.0.get() }.as_ref()
    }

    /// Hold `chunk` in place of the one held.
    fn set(&mut self, chunk: Option<crate::link::RxBytes>) {
        *self.0.get_mut() = chunk;
    }

    /// Let go of the chunk held.
    ///
    /// # Safety
    /// The caller is the row's one holder, and no reference to the chunk it read is held.
    unsafe fn let_go(&self) {
        // SAFETY: the caller's contract.
        unsafe { *self.0.get() = None };
    }
}

impl<P: Storage> HeldReply<P> {
    /// An empty row, in no chain, filled by [`Self::fill`].
    fn empty() -> Self {
        Self {
            next: NIL,
            free: crate::atomic::AtomicBool::new(false),
            kind: ReplyKind::Put,
            whole: false,
            qos: None,
            time: 0,
            eid: 0,
            source_info: None,
            encoding: None,
            carried: 0,
            ends: [0; RUNS],
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: None,
            #[cfg(feature = "pubsub-ts-stack")]
            routed: false,
            #[cfg(feature = "link-peer")]
            link_peer: None,
            #[cfg(all(feature = "transport-shm", feature = "rx-shared-bytes"))]
            shared: HeldChunk(core::cell::UnsafeCell::new(None)),
            bytes: BoundedVec::default(),
        }
    }

    /// Let go of the reference the row holds to a chunk of shared memory, for a row that is freed:
    /// the chunk is the sender's again once no reader holds it.
    ///
    /// # Safety
    /// The caller is the row's one holder (`HeldChunk`), and reads the row's payload no more.
    #[inline(always)]
    unsafe fn release(&self) {
        #[cfg(all(feature = "transport-shm", feature = "rx-shared-bytes"))]
        // SAFETY: the caller's contract.
        unsafe {
            self.shared.let_go();
        }
    }

    /// Make the row `reply`, written where it lies; `TooLarge` leaves it to be let go of. Its
    /// chain is the caller's to keep.
    fn fill(&mut self, reply: &ReplyRef<'_>, whole: bool) -> Result<(), HoldRefused> {
        let encoding = reply.encoding;
        let payload = if whole {
            reply.payload
        } else {
            ReplyRun::EMPTY
        };
        #[cfg(all(feature = "transport-shm", feature = "rx-shared-bytes"))]
        let shared = reply
            .payload_shared
            .filter(|bytes| whole && bytes.is_shared_memory());
        #[cfg(all(feature = "transport-shm", feature = "rx-shared-bytes"))]
        let payload = if shared.is_some() {
            ReplyRun::EMPTY
        } else {
            payload
        };
        let attachment = if whole { reply.attachment } else { None };
        #[cfg(all(feature = "transport-shm", feature = "rx-shared-bytes"))]
        self.shared.set(None);
        self.bytes.clear();
        // The row carries a run once it is copied whole, so a refused fill leaves no part of a key.
        self.carried = 0;
        let mut runs = [None; RUNS];
        runs[KEY] = Some(ReplyRun::of(reply.keyexpr.as_bytes()));
        runs[STAMP_ID] = reply.timestamp.map(|stamp| ReplyRun::of(stamp.zid));
        runs[RESPONDER_ID] = reply.responder.map(|(id, _)| ReplyRun::of(id));
        runs[PAYLOAD] = Some(payload);
        runs[SCHEMA] = encoding.and_then(|(_, schema)| schema);
        runs[ATTACHMENT] = attachment;
        for (at, (run, end)) in runs.iter().zip(&mut self.ends).enumerate() {
            if let Some(run) = run {
                Self::keep(&mut self.bytes, run)?;
                self.carried |= 1 << at;
            }
            *end = self.bytes.len();
        }
        if let Some(stamp) = reply.timestamp {
            self.time = stamp.time;
        }
        if let Some((_, eid)) = reply.responder {
            self.eid = eid;
        }
        self.kind = reply.kind;
        self.whole = whole;
        self.qos = reply.qos;
        self.source_info = reply.source_info.map(SourceRef::to_info);
        self.encoding = encoding.map(|(id, _)| id);
        #[cfg(feature = "pubsub-ts-stack")]
        {
            self.ts_stack = reply.ts_stack.cloned();
            self.routed = reply.routed;
        }
        #[cfg(feature = "link-peer")]
        {
            self.link_peer = reply.link_peer;
        }
        #[cfg(all(feature = "transport-shm", feature = "rx-shared-bytes"))]
        {
            self.shared.set(shared.cloned());
        }
        Ok(())
    }

    /// Keep `run` in `bytes`, after the runs before it.
    // Out of line: in the loop of `Self::fill` its copy would be written once for each run.
    #[inline(never)]
    fn keep(bytes: &mut HoldRow<P::Scratch>, run: &ReplyRun<'_>) -> Result<(), HoldRefused> {
        let mut kept = true;
        run.each(crate::thin_call::OnBytes::new(&mut |slice| {
            kept = kept && bytes.extend_from_slice(slice).is_ok()
        }));
        kept.then_some(()).ok_or(HoldRefused::TooLarge)
    }

    /// The row's run `at`; `None` for one its reply did not carry.
    // Out of line: each of a held reply's runs is read through this one body.
    #[inline(never)]
    fn run(&self, at: usize) -> Option<&[u8]> {
        if self.carried & (1 << at) == 0 {
            return None;
        }
        let start = match at.checked_sub(1) {
            Some(before) => *self.ends.get(before)?,
            None => 0,
        };
        self.bytes.get(start..*self.ends.get(at)?)
    }

    /// The payload of the reply the row holds: the chunk it holds a reference to, else its bytes
    /// in the row.
    fn payload(&self) -> &[u8] {
        #[cfg(all(feature = "transport-shm", feature = "rx-shared-bytes"))]
        if let Some(shared) = self.shared.get() {
            return shared.as_slice();
        }
        self.run(PAYLOAD).unwrap_or(&[])
    }

    fn key(&self) -> &str {
        // SAFETY: the row's run `KEY` is a key's text copied whole from a `&str` (`Self::fill`,
        // which carries none until the copy is made), and `run` answers that run or none, so it
        // is UTF-8 and was checked when it was decoded.
        unsafe { core::str::from_utf8_unchecked(self.run(KEY).unwrap_or(&[])) }
    }

    fn stamp(&self) -> Option<TimestampParts<'_>> {
        self.run(STAMP_ID).map(|zid| TimestampParts {
            time: self.time,
            zid,
        })
    }

    /// The reply the row holds, as the record a get's sink is handed: every field borrowed from
    /// the row but `rid`, its get's request id, which the get's handle names
    /// ([`crate::session_tables::request_of`]) and no row of its chain keeps.
    pub fn record(&self, rid: crate::wire_id::RequestId) -> ReplyRef<'_> {
        // A Del's body carries no encoding on the wire, so a row of one names none.
        let encoding = match self.kind {
            ReplyKind::Del => None,
            ReplyKind::Put | ReplyKind::Err => self
                .encoding
                .map(|id| (id, self.run(SCHEMA).map(ReplyRun::of))),
        };
        ReplyRef {
            encoding,
            attachment: self.run(ATTACHMENT).map(ReplyRun::of),
            source_info: self.source_info.as_ref().map(SourceInfo::view),
            timestamp: self.stamp(),
            qos: self.qos,
            responder: self.run(RESPONDER_ID).map(|id| (id, self.eid)),
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: self.ts_stack.as_ref(),
            #[cfg(feature = "pubsub-ts-stack")]
            routed: self.routed,
            #[cfg(feature = "link-peer")]
            link_peer: self.link_peer,
            #[cfg(all(feature = "transport-shm", feature = "rx-shared-bytes"))]
            payload_shared: self.shared.get(),
            ..ReplyRef::new(rid, self.key(), self.kind, self.payload())
        }
    }
}

/// No row: the end of a chain. A link names a row counted from one, so a hold and a chain of all
/// zero bytes hold none.
const NIL: u16 = 0;

/// The link that names the row at `at`: its place counted from one; [`NIL`] past what a `u16`
/// counts, where a hold makes no row ([`HeldView::take_free`]: a heap hold has no bound of its own).
fn link(at: usize) -> u16 {
    u16::try_from(at.wrapping_add(1)).unwrap_or(NIL)
}

/// The place `link` names, or `None` for [`NIL`].
fn linked(link: u16) -> Option<usize> {
    usize::from(link).checked_sub(1)
}

const _: () = assert!(
    caps::MAX_PENDING_REPLIES < u16::MAX as usize,
    "a held row is linked by its place counted from one, in a u16"
);

/// The replies one get holds back: the first and the last of its rows in the session's hold,
/// linked through the rows. A column of the gets' table, kept in the get's row, so the get's row
/// names its replies and a get let go of hands its rows back whole ([`HeldView::let_go`]). All
/// zero bytes are a get that holds none. Its links lie in the order [`HeldChain::word`] packs them,
/// so its cell lends it in place ([`HeldChainCell::get_mut`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct HeldChain {
    first: u16,
    last: u16,
}

impl HeldChain {
    /// The chain as one word, its two links in their order in memory.
    const fn word(self) -> u32 {
        let [a, b] = self.first.to_ne_bytes();
        let [c, d] = self.last.to_ne_bytes();
        u32::from_ne_bytes([a, b, c, d])
    }

    /// The chain [`Self::word`] made `word` of.
    const fn of_word(word: u32) -> Self {
        let [a, b, c, d] = word.to_ne_bytes();
        Self {
            first: u16::from_ne_bytes([a, b]),
            last: u16::from_ne_bytes([c, d]),
        }
    }
}

/// A get's [`HeldChain`] as the get's row keeps it, written through a shared reference to the row:
/// a call of the get's callback names the whole row while it runs, and a reference that may change
/// the whole row, made to take the chain, would end the call's own. Every access is made with the
/// tables held, which orders it, so the word is read and written relaxed.
#[derive(Debug, Default)]
pub struct HeldChainCell(core::sync::atomic::AtomicU32);

impl HeldChainCell {
    /// The chain.
    pub fn get(&self) -> HeldChain {
        HeldChain::of_word(self.0.load(core::sync::atomic::Ordering::Relaxed))
    }

    /// Keep `chain` in place of the one kept.
    pub fn set(&self, chain: HeldChain) {
        self.0
            .store(chain.word(), core::sync::atomic::Ordering::Relaxed);
    }

    /// The chain, lent in place to one who holds the cell alone.
    pub fn get_mut(&mut self) -> &mut HeldChain {
        // SAFETY: `HeldChain` is two `u16`s laid as `word` packs them, of the word's size and of
        // no stricter alignment, and every bit pattern of the word is a chain.
        unsafe { &mut *core::ptr::from_mut(self.0.get_mut()).cast::<HeldChain>() }
    }

    /// The chain, the cell left holding none.
    pub fn take(&self) -> HeldChain {
        let chain = self.get();
        self.set(HeldChain::default());
        chain
    }
}

/// The replies a get held, its chain lent out of the hold whole for one delivery
/// ([`HeldView::lend_chain`]): its rows are in no get's chain and not free, so no hold writes or
/// lends them until its holder gives the chain back ([`Self::give_back`]), whatever became of the
/// get meanwhile.
#[must_use = "the rows of a lent chain are held by no reply until it is given back"]
pub struct HeldLentChain<P: Storage> {
    chain: HeldChain,
    /// The place of the hold's first row, from which each row of the chain is reached; `None`
    /// where the hold made none.
    rows: Option<NonNull<HeldReply<P>>>,
}

impl<P: Storage> HeldLentChain<P> {
    /// A chain that lends no row: what a get that held nothing hands.
    pub const fn none() -> Self {
        Self {
            chain: HeldChain {
                first: NIL,
                last: NIL,
            },
            rows: None,
        }
    }

    /// Whether the chain lends no row, so nothing is given back of it.
    pub fn is_empty(&self) -> bool {
        self.chain.first == NIL
    }

    /// Hand `each` every whole reply of the chain, in the order the get held them, read where its
    /// row lies; a key held only for its stamp is passed over.
    ///
    /// # Safety
    /// The hold it was lent from stands and has not moved, and where the hold was reached since,
    /// its policy keeps its rows apart from it ([`Storage::ROWS_STAY_APART`]).
    pub unsafe fn each(&self, mut each: impl FnMut(&HeldReply<P>)) {
        let Some(rows) = self.rows else {
            return;
        };
        let mut at = self.chain.first;
        while let Some(place) = linked(at) {
            // SAFETY: a row of the lent chain, which the hold's first place reaches, holding a reply
            // nothing writes while it is lent; it lies where it did by the caller's contract.
            let row = unsafe { rows.add(place).as_ref() };
            if row.whole {
                each(row);
            }
            at = row.next;
        }
    }

    /// Give the chain's rows back, each marked free where it lies, with no lock on the hold: what
    /// its holder does once its delivery read them for the last time, so the next hold that holds a
    /// reply fills them and none is taken to give them back.
    ///
    /// # Safety
    /// As [`Self::each`]'s, and no row of the chain, nor a reference [`Self::each`] handed out of
    /// one, is read after.
    pub unsafe fn give_back(self) {
        if let Some(rows) = self.rows {
            // SAFETY: the rows lie where they did and are this chain's alone, lent out of every
            // chain and not free (the caller's contract).
            unsafe { free_chain(rows, self.chain) };
        }
    }
}

/// Mark free every row of `chain`, reached from `rows`, the hold's first row: each lets go of the
/// chunk it holds apart, and its link is read before its mark, as a row marked free is the next
/// hold's to fill.
///
/// # Safety
/// `rows` reaches the hold's rows where they lie, and the rows of `chain` are the caller's alone:
/// under the hold, or lent out to it and read no more.
unsafe fn free_chain<P: Storage>(rows: NonNull<HeldReply<P>>, chain: HeldChain) {
    let mut at = chain.first;
    while let Some(place) = linked(at) {
        // SAFETY: a row of the chain, the caller's alone (the contract).
        let row = unsafe { rows.add(place).as_ref() };
        at = row.next;
        // SAFETY: as above; the row's payload is read no more.
        unsafe { row.release() };
        row.free.store(true, crate::atomic::Ordering::Release);
    }
}

/// The session's held replies: one row a key a consolidating get has seen, each in the chain of
/// its get ([`HeldChain`]), its bytes in the row, and each free row marked in it. A
/// fixed number of rows of a fixed size where the policy fixes them ([`caps::MAX_PENDING_REPLIES`]
/// rows of [`HOLD_ROW_BYTES`]), so holding a reply allocates nothing; a full hold refuses, and
/// counts. Its rows are read and changed through a lend of it ([`Self::lend`]), which is what its
/// set lends it its rows by on the lent and the region policies and nothing elsewhere.
pub struct HeldReplies<P: Storage = Profile> {
    rows: HeldColumn<P>,
    refused: u32,
}

/// The column of a [`HeldReplies`]' rows.
type HeldColumn<P> = <P as Storage>::VecColumn<HeldReply<P>, { caps::MAX_PENDING_REPLIES }>;

/// The rows of a [`HeldReplies`] where its set lends them ([`HeldLend`]): the hold's table in the
/// block the set lays out, as each table of the set has its rows there
/// (`crate::session_tables::SessionRows`). The rows are `MaybeUninit`, made and dropped by the hold.
#[repr(transparent)]
pub struct HeldRows<P: Storage>(VecRows<HeldReply<P>, { caps::MAX_PENDING_REPLIES }>);

/// What the set of a [`HeldReplies`] lends it its rows by ([`Storage::Lend`]): nothing where the
/// hold keeps them itself.
pub type HeldLend<P> = <P as Storage>::Lend<VecRows<HeldReply<P>, { caps::MAX_PENDING_REPLIES }>>;

impl<P: Storage> Default for HeldReplies<P> {
    fn default() -> Self {
        Self {
            rows: VecColumn::empty(),
            refused: 0,
        }
    }
}

#[cfg(feature = "alloc")]
impl HeldReplies<crate::bounded::OnUse> {
    /// Hold a hold that holds nothing to at most `rows` rows, under the build's bound, their memory
    /// taken at the first reply it holds: what an open writes over a hold where it lies, whose zero
    /// bytes are a hold of the build's bound.
    pub fn count_to(&mut self, rows: usize) {
        self.rows.count_to(rows);
    }
}

// SAFETY: its rows are a column of a policy whose columns are empty at all zero bytes
// (`ZeroSeqs`), and a hold that refused nothing is a zero count.
unsafe impl<P: crate::bounded::ZeroSeqs> crate::bounded::ZeroEmpty for HeldReplies<P> {}

impl<P: crate::bounded::Described> HeldReplies<P> {
    /// The line of a description ([`lend_seqs`](crate::bounded::lend_seqs)) of this hold's rows:
    /// the hold at `at`, lent at most `MAX_PENDING_REPLIES` rows.
    pub const fn place(at: usize) -> crate::bounded::SeqPlace {
        crate::bounded::set_column::<P, HeldReply<P>>(
            at.wrapping_add(core::mem::offset_of!(Self, rows))
                .wrapping_add(<HeldColumn<P> as VecColumn<HeldReply<P>>>::LINE_AT),
            <HeldColumn<P> as VecColumn<HeldReply<P>>>::ROWS,
        )
    }
}

impl<P: Storage> HeldReplies<P> {
    /// How many replies were not held for want of room.
    pub fn refused(&self) -> u32 {
        self.refused
    }

    /// The hold lent its rows for one operation, its set lending `rows`.
    pub fn lend(&mut self, rows: HeldLend<P>) -> HeldView<'_, P> {
        HeldView {
            rows: self.rows.lent(rows),
            refused: &mut self.refused,
        }
    }

    /// Drop every reply the hold holds, where it lies, its set lending `rows`, for a hold whose
    /// rows its own drop does not reach (the lent and the region policies'); nothing for the
    /// others.
    ///
    /// # Safety
    /// `rows` is what the hold's set lends it, and no row is reached after.
    pub unsafe fn drop_lent_rows(&mut self, rows: HeldLend<P>) {
        // SAFETY: the caller's contract.
        unsafe { self.rows.drop_lent_rows(rows) }
    }
}

/// The tests' face of a hold that keeps its rows itself: each operation lends it its rows
/// (nothing) and makes the one call, as its set's operation does.
#[cfg(test)]
impl<P: Storage> HeldReplies<P>
where
    HeldColumn<P>: VecColumn<HeldReply<P>, Lend = ()>,
{
    pub(crate) fn len(&mut self) -> usize {
        self.lend(Default::default()).len()
    }

    pub(crate) fn is_empty(&mut self) -> bool {
        self.lend(Default::default()).is_empty()
    }

    pub(crate) fn of<'h>(&'h mut self, chain: &'h mut HeldChain) -> HeldFor<'h, P> {
        self.lend(Default::default()).of(chain)
    }

    pub(crate) fn let_go(&mut self, chain: &mut HeldChain) {
        self.lend(Default::default()).let_go(chain);
    }

    pub(crate) fn lend_chain(&mut self, chain: &mut HeldChain) -> HeldLentChain<P> {
        self.lend(Default::default()).lend_chain(chain)
    }

    pub(crate) fn give_chain_back(&mut self, lent: HeldLentChain<P>) {
        self.lend(Default::default()).give_chain_back(lent);
    }
}

/// A [`HeldReplies`] lent its rows for one operation ([`HeldReplies::lend`]): every read and
/// change of a hold's rows is made through one, so they are one body for every policy. A row is
/// reached through where the lend says the rows lie, never through the hold.
pub struct HeldView<'h, P: Storage> {
    rows: <HeldColumn<P> as VecColumn<HeldReply<P>>>::Lent<'h>,
    refused: &'h mut u32,
}

impl<'h, P: Storage> HeldView<'h, P> {
    /// How many replies are held, of every get: the rows made, less the free ones.
    pub fn len(&self) -> usize {
        let rows = self.rows.as_slice();
        let free = rows
            .iter()
            .filter(|row| row.free.load(crate::atomic::Ordering::Acquire))
            .count();
        rows.len().saturating_sub(free)
    }

    /// Whether no reply is held.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The hold of the replies `chain` names, as the rule reads it.
    pub fn of(self, chain: &'h mut HeldChain) -> HeldFor<'h, P> {
        HeldFor { hold: self, chain }
    }

    /// Let go of every reply `chain` holds: a get that ended without delivering them. Its rows are
    /// marked free where they lie, each letting go of the chunk of shared memory it holds now, not
    /// when it is filled again, as the chunk stays the sender's until its last reader drops it; the
    /// chain is left holding none.
    pub fn let_go(&mut self, chain: &mut HeldChain) {
        let taken = core::mem::take(chain);
        self.free(taken);
    }

    /// Mark free the rows of `chain`, which no get's chain holds any more.
    fn free(&mut self, chain: HeldChain) {
        if let Some(rows) = self.rows.row_place(0) {
            // SAFETY: the rows the view borrows, where they lie, `chain`'s the hold's alone.
            unsafe { free_chain(rows, chain) };
        }
    }

    /// Hand `each` every whole reply `chain` holds, in the order it holds them, read where it lies:
    /// what a test reads of a get that still stands.
    #[cfg(test)]
    pub(crate) fn each_of(&self, chain: &HeldChain, mut each: impl FnMut(&HeldReply<P>)) {
        let mut at = chain.first;
        while let Some(row) = self.row(at) {
            if row.whole {
                each(row);
            }
            at = row.next;
        }
    }

    fn row(&self, link: u16) -> Option<&HeldReply<P>> {
        self.rows.as_slice().get(linked(link)?)
    }

    // Its one row and no borrow of the others: a row lent out is read meanwhile.
    fn row_mut(&mut self, link: u16) -> Option<&mut HeldReply<P>> {
        let row = self.rows.row_place(linked(link)?)?;
        // SAFETY: the row holds a reply of the hold's, which the view borrows; a link of a chain or
        // of the free rows names no row lent out, and one given back is read no more.
        Some(unsafe { &mut *row.as_ptr() })
    }

    /// The row of `chain` that holds `key`, and the link of the row before it ([`NIL`] for the
    /// first).
    fn find(&self, chain: &HeldChain, key: &str) -> Option<(u16, u16)> {
        let (mut before, mut at) = (NIL, chain.first);
        while let Some(row) = self.row(at) {
            if row.key() == key {
                return Some((before, at));
            }
            (before, at) = (at, row.next);
        }
        None
    }

    /// A row for a new key: the first free row, else a row made now; `None` for a full hold. A
    /// row is made once, and from then on filled where it lies.
    fn take_free(&mut self) -> Option<u16> {
        let free = self
            .rows
            .as_slice()
            .iter()
            .position(|row| row.free.load(crate::atomic::Ordering::Acquire));
        if let Some(at) = free.map(link) {
            if let Some(row) = self.row_mut(at) {
                row.next = NIL;
                *row.free.get_mut() = false;
            }
            return Some(at);
        }
        let made = link(self.rows.as_slice().len());
        if made == NIL {
            return None;
        }
        self.rows.push(HeldReply::empty()).ok()?;
        Some(made)
    }

    /// Mark the row `at`, taken out of every chain, free.
    fn free_row(&mut self, at: u16) {
        if let Some(row) = self.row_mut(at) {
            row.next = NIL;
            self.free(HeldChain {
                first: at,
                last: at,
            });
        }
    }

    /// Take the row `at`, after `before`, out of `chain`.
    fn unlink(&mut self, chain: &mut HeldChain, before: u16, at: u16) {
        let next = self.row(at).map_or(NIL, |row| row.next);
        match self.row_mut(before) {
            Some(row) => row.next = next,
            None => chain.first = next,
        }
        if chain.last == at {
            chain.last = before;
        }
    }

    fn offer(
        &mut self,
        chain: &mut HeldChain,
        reply: &ReplyRef<'_>,
        whole: bool,
        tie: ConsolidationTie,
    ) -> Result<Offered, HoldRefused> {
        // The row of the key, unless the reply does not take its place, else a free row, else a
        // row made now.
        let (at, found) = match self.find(chain, reply.keyexpr) {
            Some((_, at))
                if self
                    .row(at)
                    .is_some_and(|held| !displaces_held(tie, reply.timestamp, held.stamp())) =>
            {
                return Ok(Offered::Stale);
            }
            Some((before, at)) => (at, Some(before)),
            None => match self.take_free() {
                Some(at) => (at, None),
                None => {
                    *self.refused = self.refused.saturating_add(1);
                    return Err(HoldRefused::Full);
                }
            },
        };
        let Some(row) = self.row_mut(at) else {
            return Err(HoldRefused::Full);
        };
        if let Err(why) = row.fill(reply, whole) {
            // A row half written names no reply: it is freed, and the key is held no more.
            if let Some(before) = found {
                self.unlink(chain, before, at);
            }
            self.free_row(at);
            *self.refused = self.refused.saturating_add(1);
            return Err(why);
        }
        if found.is_none() {
            match self.row_mut(chain.last) {
                Some(last) => last.next = at,
                None => chain.first = at,
            }
            chain.last = at;
        }
        Ok(Offered::Held)
    }

    fn drain(
        &mut self,
        chain: &mut HeldChain,
        rid: crate::wire_id::RequestId,
        each: &mut dyn FnMut(&ReplyRef<'_>),
    ) {
        let mut at = chain.first;
        while let Some(row) = self.row(at) {
            if row.whole {
                each(&row.record(rid));
            }
            at = row.next;
        }
        self.let_go(chain);
    }

    /// Lend out every reply `chain` holds, whole, for the caller to deliver from their rows with
    /// the hold let go of ([`HeldLentChain`]); the chain is left holding none.
    pub fn lend_chain(&mut self, chain: &mut HeldChain) -> HeldLentChain<P> {
        HeldLentChain {
            chain: core::mem::take(chain),
            rows: self.rows.row_place(0),
        }
    }

    /// Give back a chain lent out through the hold: what a test that reached the hold since the
    /// lend does, whose rows lie in it ([`HeldLentChain::give_back`] reaches them with no hold).
    #[cfg(test)]
    pub(crate) fn give_chain_back(&mut self, lent: HeldLentChain<P>) {
        self.free(lent.chain);
    }
}

/// The replies one get holds in a [`HeldReplies`], through a lend of it ([`HeldView::of`]).
pub struct HeldFor<'h, P: Storage> {
    hold: HeldView<'h, P>,
    chain: &'h mut HeldChain,
}

impl<P: Storage> ReplyHold for HeldFor<'_, P> {
    fn offer(
        &mut self,
        reply: &ReplyRef<'_>,
        whole: bool,
        tie: ConsolidationTie,
    ) -> Result<Offered, HoldRefused> {
        self.hold.offer(self.chain, reply, whole, tie)
    }

    fn drain(&mut self, rid: crate::wire_id::RequestId, each: &mut dyn FnMut(&ReplyRef<'_>)) {
        self.hold.drain(self.chain, rid, each);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bounded::Static;
    use std::vec::Vec;

    /// The tie a test's gets are made with: the build's own.
    const TIE: ConsolidationTie = <ConsolidationTie as crate::policy_binding::PolicyValue>::DEFAULT;

    /// The keys of the whole replies `lent` lends, in the order they were held, read where they lie.
    fn lent_keys(lent: &HeldLentChain<Static>) -> Vec<std::string::String> {
        let mut keys = Vec::new();
        // SAFETY: the rows are lent out of the hold, which nothing changes while they are read.
        unsafe { lent.each(|row| keys.push(std::string::String::from(row.record(9).keyexpr))) };
        keys
    }

    /// A reply as a test states it: a key, a kind, a payload and a stamp, with an encoding and an
    /// attachment on a Put.
    fn stated<'a>(
        key: &'a str,
        kind: ReplyKind,
        payload: &'a [u8],
        time: Option<u64>,
    ) -> ReplyRef<'a> {
        let put = kind == ReplyKind::Put;
        ReplyRef {
            encoding: put.then_some((0x0B, Some(ReplyRun::from(b"json")))),
            attachment: put.then_some(ReplyRun::from(b"att")),
            timestamp: time.map(|time| TimestampParts { time, zid: &[1, 2] }),
            ..ReplyRef::new(9, key, kind, payload)
        }
    }

    fn put<'k>(key: &'k str, payload: &'static [u8], time: u64) -> ReplyRef<'k> {
        stated(key, ReplyKind::Put, payload, Some(time))
    }

    type Hold = HeldReplies<Static>;

    /// What a get forwards, by payload, its chain the one its row would keep.
    fn apply(
        hold: &mut Hold,
        chain: &mut HeldChain,
        mode: ConsolidationMode,
        reply: &ReplyRef<'_>,
    ) -> (Consolidated, Vec<Vec<u8>>) {
        let mut forwarded = Vec::new();
        let done = consolidate(mode, TIE, &mut hold.of(chain), reply, &mut |reply| {
            let mut bytes = Vec::with_capacity(reply.payload.len());
            reply
                .payload
                .each(crate::thin_call::OnBytes::new(&mut |slice| {
                    bytes.extend_from_slice(slice)
                }));
            forwarded.push(bytes)
        });
        (done, forwarded)
    }

    /// Under `Latest` the newest reply of each key is held, a stale one is dropped, and each get
    /// takes out only its own, whole: key, payload, encoding, attachment and stamp as they came,
    /// under the request id its get names, which no row keeps.
    #[test]
    fn latest_holds_the_newest_of_each_key_for_each_get() {
        let mut hold = Hold::default();
        let (mut one, mut two) = (HeldChain::default(), HeldChain::default());
        let latest = ConsolidationMode::Latest;
        assert_eq!(
            apply(&mut hold, &mut one, latest, &put("a", b"old", 10)).0,
            Consolidated::Held
        );
        assert_eq!(
            apply(&mut hold, &mut one, latest, &put("a", b"new", 20)).0,
            Consolidated::Held
        );
        assert_eq!(
            apply(&mut hold, &mut one, latest, &put("a", b"stale", 15)).0,
            Consolidated::Stale
        );
        assert_eq!(
            apply(&mut hold, &mut two, latest, &put("a", b"other", 1)).0,
            Consolidated::Held
        );
        assert_eq!(hold.len(), 2, "one row a key a get");
        let taken = hold.lend_chain(&mut one);
        assert_eq!(lent_keys(&taken), ["a"], "get 1 held one key");
        // SAFETY: the row is lent out of the hold, which nothing changes while it is read.
        unsafe {
            taken.each(|row| {
                let got = row.record(4);
                assert_eq!(
                    (got.keyexpr, got.payload, got.rid),
                    ("a", ReplyRun::from(b"new"), 4)
                );
                assert_eq!(got.encoding, Some((0x0B, Some(ReplyRun::from(b"json")))));
                assert_eq!(got.attachment, Some(ReplyRun::from(b"att")));
                assert_eq!(
                    got.timestamp,
                    Some(TimestampParts {
                        time: 20,
                        zid: &[1, 2]
                    })
                );
            });
        }
        // SAFETY: the hold was not reached since the lend, and the row is read no more.
        unsafe { taken.give_back() };
        assert!(
            hold.lend_chain(&mut one).is_empty(),
            "get 1 holds nothing more"
        );
        assert_eq!(
            hold.len(),
            1,
            "get 2's reply is still held, get 1's given back"
        );
        hold.let_go(&mut two);
        assert!(hold.is_empty());
        assert_eq!(two, HeldChain::default(), "a chain let go of holds none");
    }

    /// A row is made once and then filled where it lies: a reply held after another was lent out
    /// and given back, or after a get let go of its own, takes the row that was freed and makes
    /// none, and what is lent out of a row is the reply the row held last, whole. Turned red by a
    /// hold that pushes a row while a free one stands, by a give back or a let go that leaves a row
    /// in a get's chain, and by a lend that reads an earlier reply of the row.
    #[test]
    fn a_freed_row_is_filled_again_where_it_lies() {
        let mut hold = Hold::default();
        let mut gets = [HeldChain::default(); 4];
        let latest = ConsolidationMode::Latest;
        assert_eq!(
            apply(&mut hold, &mut gets[1], latest, &put("a", b"one", 1)).0,
            Consolidated::Held
        );
        assert_eq!(hold.rows.len(), 1, "the first hold makes a row");
        let lent = hold.lend_chain(&mut gets[1]);
        assert_eq!(lent_keys(&lent), ["a"], "get 1 holds its reply");
        // SAFETY: the row is lent out of the hold, which nothing changes while it is read.
        unsafe {
            lent.each(|row| {
                let got = row.record(9);
                assert_eq!((got.keyexpr, got.payload), ("a", ReplyRun::from(b"one")));
            });
        }
        assert_eq!(hold.len(), 1, "the row lent out is not free");
        hold.give_chain_back(lent);
        assert!(hold.is_empty(), "the row given back is free");
        assert_eq!(
            apply(&mut hold, &mut gets[2], latest, &put("bb", b"two", 2)).0,
            Consolidated::Held
        );
        assert_eq!(hold.rows.len(), 1, "the free row is filled, no row is made");
        hold.let_go(&mut gets[2]);
        assert!(hold.is_empty(), "the row let go of is free");
        assert_eq!(
            apply(&mut hold, &mut gets[3], latest, &put("c", b"three", 3)).0,
            Consolidated::Held
        );
        assert_eq!(hold.rows.len(), 1);
        assert!(
            hold.lend_chain(&mut gets[2]).is_empty(),
            "get 2 holds nothing after it let go"
        );
        let lent = hold.lend_chain(&mut gets[3]);
        assert_eq!(lent_keys(&lent), ["c"], "get 3 holds its reply");
        // SAFETY: the row is lent out of the hold, which nothing changes while it is read.
        unsafe {
            lent.each(|row| {
                let got = row.record(9);
                assert_eq!(
                    (got.keyexpr, got.payload, got.attachment),
                    ("c", ReplyRun::from(b"three"), Some(ReplyRun::from(b"att"))),
                    "the row lent out holds its last reply"
                );
            });
        }
        hold.give_chain_back(lent);
        assert!(hold.is_empty(), "the row given back is free");
    }

    /// The rows of a chain lent out for delivery are in no chain and not free: a reply another get
    /// holds while they are lent takes a row of its own, the get's let go leaves them as they were,
    /// and they are free once the chain is given back. Turned red by a lend that frees the rows it
    /// lends (`HeldView::lend_chain`), which another get's reply would fill under a delivery, or by
    /// a give back that keeps them (`HeldView::give_chain_back`).
    #[test]
    fn a_lent_row_is_filled_by_no_hold_until_it_is_given_back() {
        fn hold_of(hold: &mut Hold, get: &mut HeldChain, key: &str, payload: &'static [u8]) {
            let (done, _) = apply(hold, get, ConsolidationMode::Latest, &put(key, payload, 1));
            assert_eq!(done, Consolidated::Held);
        }
        let mut hold = Hold::default();
        let (mut one, mut two) = (HeldChain::default(), HeldChain::default());
        hold_of(&mut hold, &mut one, "a", b"one");
        hold_of(&mut hold, &mut one, "b", b"two");
        let lent = hold.lend_chain(&mut one);
        assert_eq!(
            lent_keys(&lent),
            ["a", "b"],
            "the chain lends both its replies"
        );
        hold_of(&mut hold, &mut two, "c", b"three");
        assert_eq!(
            hold.rows.len(),
            3,
            "the other get's reply takes a row of its own"
        );
        hold.let_go(&mut one);
        assert_eq!(hold.len(), 3, "a let go frees no row lent out");
        // The rows themselves, read through the hold: it keeps them inline.
        let keys: Vec<&str> = hold.rows.as_slice(()).iter().map(HeldReply::key).collect();
        assert_eq!(keys, ["a", "b", "c"], "each row is as it was lent");
        hold.give_chain_back(lent);
        assert_eq!(hold.len(), 1, "the rows given back are free");
        hold_of(&mut hold, &mut two, "d", b"four");
        assert_eq!(hold.rows.len(), 3, "and are filled again");
        hold.let_go(&mut two);
        assert!(hold.is_empty());
    }

    /// A chain its holder gives back with no hold has its rows marked free where they lie: the hold
    /// counts none of them held, and the next reply it holds fills one and makes no row. The CONTROL
    /// is the hold before the give back, whose rows lent out are held. Turned red by a give back that
    /// leaves a row unmarked (`free_chain`), and by a hold that makes a row while one is marked
    /// free (`HeldView::take_free`).
    #[test]
    fn a_chain_given_back_with_no_hold_is_filled_again_where_it_lies() {
        let mut hold = Hold::default();
        let (mut one, mut two) = (HeldChain::default(), HeldChain::default());
        let latest = ConsolidationMode::Latest;
        for (key, payload) in [("a", b"one"), ("b", b"two")] {
            let (done, _) = apply(&mut hold, &mut one, latest, &put(key, payload, 1));
            assert_eq!(done, Consolidated::Held);
        }
        assert_eq!(hold.len(), 2, "CONTROL: both replies held");
        let lent = hold.lend_chain(&mut one);
        // SAFETY: the hold was not reached since the lend, and the rows are read no more.
        unsafe { lent.give_back() };
        assert!(hold.is_empty(), "both rows given back are free");
        for (key, payload) in [("c", b"six"), ("d", b"ten")] {
            let (done, _) = apply(&mut hold, &mut two, latest, &put(key, payload, 2));
            assert_eq!(done, Consolidated::Held);
        }
        assert_eq!(hold.rows.len(), 2, "the free rows are filled, none is made");
        assert_eq!(hold.len(), 2);
        let lent = hold.lend_chain(&mut two);
        assert_eq!(lent_keys(&lent), ["c", "d"], "each row holds its new reply");
        // SAFETY: as above.
        unsafe { lent.give_back() };
        assert!(hold.is_empty());
    }

    /// Under `Monotonic` a reply that is not stale goes on at once and only its key and stamp
    /// stay; a stale one is dropped; nothing is left to take.
    #[test]
    fn monotonic_forwards_at_once_and_keeps_only_the_stamp() {
        let mut hold = Hold::default();
        let mut get = HeldChain::default();
        let mono = ConsolidationMode::Monotonic;
        let (done, forwarded) = apply(&mut hold, &mut get, mono, &put("a", b"v1", 10));
        assert_eq!(
            (done, forwarded),
            (Consolidated::Forwarded, std::vec![b"v1".to_vec()])
        );
        assert_eq!(
            apply(&mut hold, &mut get, mono, &put("a", b"v0", 5)).0,
            Consolidated::Stale
        );
        assert_eq!(
            apply(&mut hold, &mut get, mono, &put("a", b"v2", 20)).0,
            Consolidated::Forwarded
        );
        let lent = hold.lend_chain(&mut get);
        assert!(
            lent_keys(&lent).is_empty(),
            "a stamp record is not a reply to deliver"
        );
        hold.give_chain_back(lent);
        assert!(hold.is_empty(), "and the give back freed its row");
    }

    /// A monotonic get's reply with no timestamp among stamped ones: under `first` it goes on and
    /// the time held for its key stays, so an older stamped reply after it is still stale; under
    /// `last` it is stale after a stamped one. Turned red by `first` dropping it, or by its
    /// taking the place of the stamp held.
    #[test]
    fn a_monotonic_reply_with_no_timestamp_leaves_the_time_held() {
        use crate::policy_binding::PolicyValue;
        for tie in [ConsolidationTie::First, ConsolidationTie::Last] {
            if !<ConsolidationTie as PolicyValue>::DOMAIN.contains(tie) {
                continue;
            }
            let mut hold = Hold::default();
            let mut get = HeldChain::default();
            let handed: Vec<bool> = [None, Some(200), None, Some(100), None, Some(300)]
                .into_iter()
                .map(|time| {
                    let done = consolidate(
                        ConsolidationMode::Monotonic,
                        tie,
                        &mut hold.of(&mut get),
                        &stated("a", ReplyKind::Put, b"v", time),
                        &mut |_| {},
                    );
                    done == Consolidated::Forwarded
                })
                .collect();
            let unstamped = tie == ConsolidationTie::First;
            assert_eq!(
                handed,
                [true, true, unstamped, false, unstamped, true],
                "{tie:?}"
            );
            hold.let_go(&mut get);
        }
    }

    /// An Err goes on at once in every mode, and is never held.
    #[test]
    fn an_err_is_forwarded_and_never_held() {
        for mode in [
            ConsolidationMode::None,
            ConsolidationMode::Monotonic,
            ConsolidationMode::Latest,
        ] {
            let mut hold = Hold::default();
            let err = stated("a", ReplyKind::Err, b"boom", None);
            let (done, forwarded) = apply(&mut hold, &mut HeldChain::default(), mode, &err);
            assert_eq!(
                (done, forwarded),
                (Consolidated::Forwarded, std::vec![b"boom".to_vec()])
            );
            assert!(hold.is_empty(), "{mode:?}");
        }
    }

    /// A full hold refuses a new key and counts it; a reply longer than a row is refused, counted,
    /// and leaves no row behind. Under `Monotonic` a reply not held still goes on.
    #[test]
    fn a_full_hold_and_a_reply_past_a_row_are_refused_and_counted() {
        let mut hold = Hold::default();
        let mut get = HeldChain::default();
        let latest = ConsolidationMode::Latest;
        let keys: Vec<std::string::String> = (0..=caps::MAX_PENDING_REPLIES)
            .map(|n| std::format!("k/{n}"))
            .collect();
        let (last, first) = keys.split_last().expect("keys");
        for key in first {
            assert_eq!(
                apply(&mut hold, &mut get, latest, &put(key, b"x", 1)).0,
                Consolidated::Held
            );
        }
        assert_eq!(
            apply(&mut hold, &mut get, latest, &put(last, b"x", 1)),
            (
                Consolidated::Refused(HoldRefused::Full),
                std::vec![b"x".to_vec()]
            ),
            "a reply with no room is handed on at once, not lost"
        );
        assert_eq!(hold.refused(), 1);
        let (done, forwarded) = apply(
            &mut hold,
            &mut get,
            ConsolidationMode::Monotonic,
            &put(last, b"y", 1),
        );
        assert_eq!((done, forwarded.len()), (Consolidated::Forwarded, 1));
        hold.let_go(&mut get);
        let big = std::vec![0u8; HOLD_ROW_BYTES];
        let too_large = stated("big", ReplyKind::Put, &big, Some(1));
        let (done, forwarded) = apply(&mut hold, &mut get, latest, &too_large);
        assert_eq!(done, Consolidated::Refused(HoldRefused::TooLarge));
        assert_eq!(
            forwarded.len(),
            1,
            "a reply past a row is handed on at once"
        );
        assert!(hold.is_empty(), "a row half written is let go of");
        assert_eq!(hold.refused(), 3);
    }

    /// A hold with no free row still answers a key it holds: a reply older than what the key
    /// holds is stale, neither refused nor counted, and a newer one is held in the key's own row,
    /// the older reply's place, so no row is asked for. Turned red by an offer that asks for a
    /// row before it reads the key's stamp (`HeldView::offer`): the hold refuses both as full.
    #[test]
    fn a_full_hold_answers_a_key_it_holds_by_its_stamp_alone() {
        let mut hold = Hold::default();
        let mut get = HeldChain::default();
        let latest = ConsolidationMode::Latest;
        let keys: Vec<std::string::String> = (0..caps::MAX_PENDING_REPLIES)
            .map(|n| std::format!("k/{n}"))
            .collect();
        for key in &keys {
            assert_eq!(
                apply(&mut hold, &mut get, latest, &put(key, b"v1", 10)).0,
                Consolidated::Held
            );
        }
        assert_eq!(
            apply(&mut hold, &mut get, latest, &put("k/new", b"x", 10)).0,
            Consolidated::Refused(HoldRefused::Full),
            "CONTROL: the hold has no free row"
        );
        assert_eq!(hold.refused(), 1);
        assert_eq!(
            apply(&mut hold, &mut get, latest, &put("k/0", b"v0", 5)),
            (Consolidated::Stale, Vec::new()),
            "an older reply of a held key is stale"
        );
        assert_eq!(
            apply(&mut hold, &mut get, latest, &put("k/0", b"v2", 20)),
            (Consolidated::Held, Vec::new()),
            "a newer reply of a held key takes its row"
        );
        assert_eq!(hold.refused(), 1, "neither was refused");
        let mut held = Vec::new();
        hold.of(&mut get).drain(4, &mut |reply| {
            assert_eq!(reply.rid, 4, "a reply drained under its get's request id");
            if reply.keyexpr == "k/0" {
                let mut bytes = Vec::new();
                reply
                    .payload
                    .each(crate::thin_call::OnBytes::new(&mut |slice| {
                        bytes.extend_from_slice(slice)
                    }));
                held.push(bytes);
            }
        });
        assert_eq!(
            held,
            std::vec![b"v2".to_vec()],
            "the key holds the newer reply"
        );
    }

    /// A get let go of hands back every row of its chain at once and no other get's: the rows
    /// are held again, filled where they lie, and the other get still takes out its own. A key a
    /// get held that a fill past a row refuses leaves its chain, and the rest of the chain stands.
    /// Turned red by a let go that frees only the chain's first row (the hold makes rows again), by
    /// one that frees another get's rows, and by a refused fill that leaves its row in the chain.
    #[test]
    fn a_get_let_go_hands_back_its_whole_chain_and_no_other() {
        let mut hold = Hold::default();
        let (mut one, mut two) = (HeldChain::default(), HeldChain::default());
        let latest = ConsolidationMode::Latest;
        for key in ["a", "b", "c"] {
            assert_eq!(
                apply(&mut hold, &mut one, latest, &put(key, b"1", 1)).0,
                Consolidated::Held
            );
        }
        assert_eq!(
            apply(&mut hold, &mut two, latest, &put("z", b"2", 1)).0,
            Consolidated::Held
        );
        assert_eq!(
            (hold.rows.len(), hold.len()),
            (4, 4),
            "CONTROL: four rows held"
        );
        hold.let_go(&mut one);
        assert_eq!(
            hold.len(),
            1,
            "the three rows of the get let go of are free"
        );
        for key in ["d", "e", "f"] {
            assert_eq!(
                apply(&mut hold, &mut one, latest, &put(key, b"3", 1)).0,
                Consolidated::Held
            );
        }
        assert_eq!(
            hold.rows.len(),
            4,
            "the freed rows are held again, none made"
        );
        let big = std::vec![0u8; HOLD_ROW_BYTES];
        let too_large = stated("e", ReplyKind::Put, &big, Some(2));
        assert_eq!(
            apply(&mut hold, &mut one, latest, &too_large).0,
            Consolidated::Refused(HoldRefused::TooLarge)
        );
        let lent = hold.lend_chain(&mut one);
        assert_eq!(
            lent_keys(&lent),
            ["d", "f"],
            "the refused key left the chain, the rest stands"
        );
        hold.give_chain_back(lent);
        let lent = hold.lend_chain(&mut two);
        assert_eq!(lent_keys(&lent), ["z"], "the other get's reply stands");
        hold.give_chain_back(lent);
        assert!(hold.is_empty());
    }

    /// A hold of the region policy and the handle its set lends it its rows by, in one zeroed block
    /// reached through its pointer alone, the rows laid out apart by their description.
    #[repr(C)]
    struct RegionHold {
        rows: crate::bounded::SetHandle,
        hold: HeldReplies<crate::bounded::Region>,
    }

    /// A row of a hold of the region policy, reached through the block's pointer, still reads the
    /// reply the hold put there after the hold, referenced as `&mut`, held another get's reply in
    /// the next row and let it go through the rows it was lent: the rows lie apart from the hold,
    /// its lend reaches them from the block, and a row does not move while the hold changes. The
    /// reply is then taken out whole. Turned red, under Miri, by a hold that reaches its rows
    /// through a reference to itself or to what holds it, whose writes end the block's pointer to
    /// the row.
    #[test]
    fn a_region_holds_row_read_in_place_stands_while_its_hold_changes() {
        use core::ptr::{addr_of, addr_of_mut, NonNull};
        let layout = std::alloc::Layout::new::<RegionHold>();
        // SAFETY: the layout is of a type of some bytes.
        let block = unsafe { std::alloc::alloc_zeroed(layout) }.cast::<RegionHold>();
        assert!(!block.is_null(), "the test allocator answers");
        let lines = [
            crate::bounded::SeqPlace::handle(core::mem::offset_of!(RegionHold, rows)),
            HeldReplies::<crate::bounded::Region>::place(core::mem::offset_of!(RegionHold, hold)),
        ];
        // SAFETY: the lines are the block's handle and its hold's column, which holds nothing; the
        // rows go back after the hold's are dropped below.
        let rows = unsafe {
            crate::bounded::TestRows::lend(NonNull::new(block.cast::<u8>()).expect("held"), &lines)
        };
        // SAFETY: the handle the walk wrote, read through the block's pointer.
        let lend: HeldLend<crate::bounded::Region> = unsafe { *addr_of!((*block).rows) };
        let latest = ConsolidationMode::Latest;
        let (mut one, mut two) = (HeldChain::default(), HeldChain::default());
        let mut forwarded = 0;
        // SAFETY: the zeroed hold is empty (`ZeroEmpty`); each reference to it ends before the next
        // is made, and none to its rows is made.
        let hold = unsafe { &mut *addr_of_mut!((*block).hold) };
        let done = consolidate(
            latest,
            TIE,
            &mut hold.lend(lend).of(&mut one),
            &put("a", b"one", 1),
            &mut |_| forwarded += 1,
        );
        assert_eq!(done, Consolidated::Held);
        // The first row's place, its provenance the rows' block's: no reference to the hold or to
        // its rows is made of it.
        // SAFETY: the span the walk wrote in the block, which nothing writes during the read.
        let row = unsafe { rows.column(NonNull::new_unchecked(block.cast::<u8>()), &lines[1]) }
            .as_ptr()
            .cast_const()
            .cast::<HeldReply<crate::bounded::Region>>();
        // SAFETY: as above.
        let hold = unsafe { &mut *addr_of_mut!((*block).hold) };
        let done = consolidate(
            latest,
            TIE,
            &mut hold.lend(lend).of(&mut two),
            &put("bb", b"two", 2),
            &mut |_| forwarded += 1,
        );
        assert_eq!(done, Consolidated::Held);
        hold.lend(lend).let_go(&mut two);
        assert_eq!((hold.lend(lend).len(), forwarded), (1, 0));
        // SAFETY: the row holds the first get's reply, which nothing changes during the read.
        let (next, is_a) = unsafe { ((*row).next, (*row).key() == "a") };
        assert_eq!(
            (next, is_a),
            (NIL, true),
            "the first get's one row, the last of its chain"
        );
        let lent = hold.lend(lend).lend_chain(&mut one);
        let done = consolidate(
            latest,
            TIE,
            &mut hold.lend(lend).of(&mut two),
            &put("bb", b"two", 2),
            &mut |_| forwarded += 1,
        );
        assert_eq!(done, Consolidated::Held);
        hold.lend(lend).let_go(&mut two);
        let mut read = 0;
        // SAFETY: the row lies apart from the hold, which filled and freed another row while this
        // one was lent out.
        unsafe {
            lent.each(|row| {
                let held = row.record(9);
                assert_eq!((held.keyexpr, held.payload), ("a", ReplyRun::from(b"one")));
                read += 1;
            });
        }
        assert_eq!(read, 1, "the first get's one reply");
        hold.lend(lend).give_chain_back(lent);
        assert!(
            hold.lend(lend).is_empty(),
            "the lent row given back is free"
        );
        // SAFETY: the lend is the hold's, and its rows are reached by nothing after; the block goes
        // back with the layout it was given with.
        unsafe {
            hold.drop_lent_rows(lend);
            std::alloc::dealloc(block.cast::<u8>(), layout);
        }
        drop(rows);
    }

    /// A row reads back the key it was filled with, and a fill refused part way leaves the row
    /// with the new key whole or with none, never the part of one. Turned red by a fill that leaves
    /// the earlier key's length in place while the new key's bytes are written.
    #[test]
    fn a_refused_fill_leaves_the_row_no_key() {
        let mut row = HeldReply::<Static>::empty();
        assert_eq!(row.fill(&put("a", b"x", 1), true), Ok(()));
        assert_eq!(row.key(), "a");
        let big = std::vec![0u8; HOLD_ROW_BYTES];
        let too_large = stated("bb", ReplyKind::Put, &big, Some(1));
        assert_eq!(row.fill(&too_large, true), Err(HoldRefused::TooLarge));
        assert_eq!(
            row.key(),
            "bb",
            "the payload was refused, its key held whole"
        );
        let long = std::string::String::from_utf8(std::vec![b'k'; HOLD_ROW_BYTES + 1]).unwrap();
        assert_eq!(
            row.fill(&put(&long, b"x", 1), true),
            Err(HoldRefused::TooLarge)
        );
        assert_eq!(row.key(), "", "no part of a key is read");
    }

    /// zenoh-pico's rule reads the time alone: a reply takes a key's place only when its time is
    /// later, so the reply held stays against one of its time from another source, against an
    /// unstamped one, and of two unstamped ones; an unstamped reply reads as time zero. Turned red
    /// by `First` comparing the source too, or keeping the later of a tie.
    #[test]
    fn first_keeps_the_held_reply_unless_the_new_ones_time_is_later() {
        use crate::policy::ConsolidationTie::First;
        let at = |time: u64, zid: &'static [u8]| Some(TimestampParts { time, zid });
        assert!(
            First.displaces(at(2, &[1]), at(1, &[9])),
            "a later time takes the place"
        );
        assert!(First.displaces(at(1, &[1]), None));
        assert!(
            !First.displaces(at(1, &[1]), at(2, &[0])),
            "an earlier time does not"
        );
        assert!(
            !First.displaces(at(1, &[2]), at(1, &[1])),
            "one time, another source"
        );
        assert!(!First.displaces(at(1, &[1]), at(1, &[1])));
        assert!(
            !First.displaces(None, None),
            "two unstamped replies: the first stays"
        );
        assert!(!First.displaces(None, at(1, &[1])));
        assert!(
            !First.displaces(at(0, &[1]), None),
            "an unstamped reply reads as time zero"
        );
    }

    /// zenoh's rule orders by time and then source, an unstamped reply lowest, and a tie goes to
    /// the later. Turned red by `Last` reading the time alone or dropping a tie.
    #[test]
    fn last_orders_by_time_then_id_and_none_is_lowest() {
        use crate::policy::ConsolidationTie::Last;
        let at = |time: u64, zid: &'static [u8]| Some(TimestampParts { time, zid });
        assert!(Last.displaces(at(1, &[1]), None));
        assert!(!Last.displaces(None, at(1, &[1])));
        assert!(Last.displaces(None, None));
        assert!(Last.displaces(at(1, &[1]), at(1, &[1])));
        assert!(Last.displaces(at(1, &[2]), at(1, &[1])));
        assert!(!Last.displaces(at(1, &[1]), at(1, &[2])));
        assert!(!Last.displaces(at(1, &[1]), at(2, &[0])));
    }

    /// Two unstamped replies of one key tie, and the hold keeps the one its get's
    /// `consolidation-tie` keeps, as the build can hold it: the first under `first`, the later
    /// under `last`. A build whose domain holds both runs the rule each get is made with. Under
    /// `Latest` the other is stale; `Monotonic` hands both on under either rule.
    /// Turned red by a hold that reads another rule than its get's (`displaces_held`): in a build
    /// whose domain holds `last`, by one that reads the build's value in place of the get's.
    #[test]
    fn an_unstamped_tie_keeps_the_reply_the_gets_rule_keeps() {
        use crate::policy_binding::PolicyValue;
        let unstamped = |payload: &'static [u8]| stated("a", ReplyKind::Put, payload, None);
        for tie in [ConsolidationTie::First, ConsolidationTie::Last] {
            let first = crate::policy_binding::in_build(tie) == ConsolidationTie::First;
            if <ConsolidationTie as PolicyValue>::DOMAIN.contains(tie) {
                assert_eq!(
                    first,
                    tie == ConsolidationTie::First,
                    "{tie:?} is run as itself"
                );
            }
            let mut hold = Hold::default();
            let mut get = HeldChain::default();
            let offer = |hold: &mut Hold,
                         get: &mut HeldChain,
                         mode: ConsolidationMode,
                         payload: &'static [u8]| {
                let mut forwarded = 0;
                let done = consolidate(
                    mode,
                    tie,
                    &mut hold.of(get),
                    &unstamped(payload),
                    &mut |_| forwarded += 1,
                );
                (done, forwarded)
            };
            let latest = ConsolidationMode::Latest;
            assert_eq!(
                offer(&mut hold, &mut get, latest, b"one").0,
                Consolidated::Held
            );
            let again = offer(&mut hold, &mut get, latest, b"two").0;
            let mut kept = Vec::new();
            hold.of(&mut get).drain(9, &mut |reply| {
                let mut bytes = Vec::new();
                reply
                    .payload
                    .each(crate::thin_call::OnBytes::new(&mut |slice| {
                        bytes.extend_from_slice(slice)
                    }));
                kept.push(bytes);
            });
            if first {
                assert_eq!(
                    again,
                    Consolidated::Stale,
                    "{tie:?}: the later of a tie is stale"
                );
                assert_eq!(
                    kept,
                    std::vec![b"one".to_vec()],
                    "{tie:?}: the first is kept"
                );
            } else {
                assert_eq!(again, Consolidated::Held, "{tie:?}");
                assert_eq!(
                    kept,
                    std::vec![b"two".to_vec()],
                    "{tie:?}: the later is kept"
                );
            }
            let mono = ConsolidationMode::Monotonic;
            let mut get = HeldChain::default();
            assert_eq!(
                offer(&mut hold, &mut get, mono, b"one"),
                (Consolidated::Forwarded, 1)
            );
            assert_eq!(
                offer(&mut hold, &mut get, mono, b"two"),
                (Consolidated::Forwarded, 1),
                "{tie:?}"
            );
            hold.let_go(&mut get);
        }
        // Under zenoh-pico's own build the rule is the first: a default left at zenoh's fails here.
        if !cfg!(feature = "original-zenoh")
            && !cfg!(feature = "original-zenoh-c")
            && !ConsolidationTie::STATED
        {
            assert_eq!(
                TIE,
                ConsolidationTie::First,
                "the build's rule is zenoh-pico's"
            );
        }
    }
}

#[cfg(all(test, feature = "link-peer"))]
mod link_peer_tests {
    use super::*;
    use crate::bounded::Static;

    /// The tie a test's gets are made with: the build's own.
    const TIE: ConsolidationTie = <ConsolidationTie as crate::policy_binding::PolicyValue>::DEFAULT;

    /// A reply a consolidating get holds keeps its link's peer, and the row it is lent out of hands
    /// it on. Turned red by `HeldReply::fill` not copying it, or `HeldReply::record`
    /// not reading it.
    #[test]
    fn a_held_reply_keeps_its_link_peer() {
        let peer = crate::session_zid::SessionZid::new(&[0xc7, 5]).expect("a zid");
        let linked = ReplyRef {
            link_peer: Some(peer),
            ..ReplyRef::new(7, "a/b", ReplyKind::Put, b"answer")
        };
        let mut hold = HeldReplies::<Static>::default();
        let mut get = HeldChain::default();
        let offered = hold.of(&mut get).offer(&linked, true, TIE);
        assert_eq!(offered, Ok(Offered::Held));
        let lent = hold.lend_chain(&mut get);
        let mut read = 0;
        // SAFETY: the row is lent out of the hold, which nothing changes while it is read.
        unsafe {
            lent.each(|row| {
                assert_eq!(row.record(7).link_peer, Some(peer));
                read += 1;
            });
        }
        assert_eq!(read, 1, "the reply held");
        hold.give_chain_back(lent);
    }
}

#[cfg(all(test, feature = "transport-shm", feature = "rx-shared-bytes"))]
mod shared_memory_tests {
    use super::*;
    use crate::bounded::Static;
    use crate::link::{RxBytes, RxStorage, ShmChunkView};
    use alloc::sync::Arc;

    /// The tie a test's gets are made with: the build's own.
    const TIE: ConsolidationTie = <ConsolidationTie as crate::policy_binding::PolicyValue>::DEFAULT;

    /// A storage that is a chunk of shared memory, or, `shm` false, a frame that is not one.
    struct Chunk {
        bytes: std::vec::Vec<u8>,
        shm: bool,
    }

    impl ShmChunkView for Chunk {
        fn is_unique(&self) -> bool {
            false
        }
        fn writable_ptr(&self) -> Option<*mut u8> {
            None
        }
    }

    impl RxStorage for Chunk {
        fn as_slice(&self) -> &[u8] {
            &self.bytes
        }
        fn shm_chunk(&self) -> Option<&dyn ShmChunkView> {
            self.shm.then_some(self as &dyn ShmChunkView)
        }
    }

    /// A storage of `len` bytes, and the whole of it as a payload.
    fn lying_in(len: usize, shm: bool) -> (Arc<Chunk>, RxBytes) {
        let bytes = (0..len).map(|at| (at % 251) as u8).collect();
        let chunk = Arc::new(Chunk { bytes, shm });
        let storage: Arc<dyn RxStorage> = chunk.clone();
        let payload = RxBytes::shared(storage, 0..len).expect("the whole storage");
        (chunk, payload)
    }

    /// The Put `payload` on `key`, lying in its storage.
    fn put<'a>(key: &'a str, payload: &'a RxBytes) -> ReplyRef<'a> {
        ReplyRef {
            payload_shared: Some(payload),
            ..ReplyRef::new(7, key, ReplyKind::Put, payload.as_slice())
        }
    }

    fn hold(hold: &mut HeldReplies<Static>, get: &mut HeldChain, reply: &ReplyRef<'_>) {
        let done = consolidate(
            ConsolidationMode::Latest,
            TIE,
            &mut hold.of(get),
            reply,
            &mut |_| panic!("a held reply is not forwarded"),
        );
        assert_eq!(done, Consolidated::Held);
    }

    /// A reply whose payload lies in a chunk of shared memory is held by a reference to the
    /// chunk, whatever its size past a row's room, and handed out as the chunk; the row lets go
    /// of its reference when it is given back or let go of.
    /// CONTROL: a payload that lies in a frame that is not shared memory is copied into the row
    /// and handed out as its bytes alone. Turned red by a fill that copies the chunk (a row's room
    /// refuses it, or it is handed out as bytes) or a free or a let go that keeps the reference.
    #[test]
    fn a_held_reply_in_shared_memory_keeps_its_chunk_until_its_row_is_freed() {
        let mut held = HeldReplies::<Static>::default();
        let (mut one, mut two) = (HeldChain::default(), HeldChain::default());
        let (chunk, payload) = lying_in(HOLD_ROW_BYTES + 1, true);
        hold(&mut held, &mut one, &put("a/shm", &payload));
        assert_eq!(Arc::strong_count(&chunk), 3, "the row holds a reference");
        let lent = held.lend_chain(&mut one);
        let mut read = 0;
        // SAFETY: the row is lent out of the hold, which nothing changes while it is read.
        unsafe {
            lent.each(|row| {
                let got = row.record(7);
                assert_eq!(got.payload, payload.as_slice());
                assert!(
                    got.payload_shared.is_some_and(RxBytes::is_shared_memory),
                    "handed out as the chunk"
                );
                read += 1;
            });
        }
        assert_eq!(read, 1, "the reply held");
        assert_eq!(
            Arc::strong_count(&chunk),
            3,
            "the lent row keeps its reference"
        );
        hold(&mut held, &mut two, &put("a/shm", &payload));
        held.let_go(&mut two);
        assert_eq!(Arc::strong_count(&chunk), 3, "a row let go of holds none");
        let (frame, plain) = lying_in(8, false);
        hold(&mut held, &mut one, &put("a/frame", &plain));
        assert_eq!(Arc::strong_count(&frame), 2, "CONTROL: a frame is copied");
        held.give_chain_back(lent);
        assert_eq!(
            Arc::strong_count(&chunk),
            2,
            "the lent row given back lets go"
        );
        let lent = held.lend_chain(&mut one);
        let mut read = 0;
        // SAFETY: the row is lent out of the hold, which nothing changes while it is read.
        unsafe {
            lent.each(|row| {
                let got = row.record(7);
                assert_eq!(got.payload, plain.as_slice());
                assert!(got.payload_shared.is_none(), "CONTROL: handed out as bytes");
                read += 1;
            });
        }
        assert_eq!(read, 1, "the frame's reply held");
        held.give_chain_back(lent);
    }
}
