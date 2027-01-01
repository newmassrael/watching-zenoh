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
//! # What the table does not hold
//!
//! The table is small ([`HELD_ROWS`]) and a row holds a short reply, as every session is given both
//! when it opens. Where the session's key arena has far blocks, which are addresses until they are
//! used, the rest lies there ([`KeyMaker::apart`]): the rows past the table, up to
//! `MAX_PENDING_REPLIES` in all, in runs each as long as all the rows before it, so a row never
//! moves; and the bytes of a reply no row holds, whatever their length. A quarter of the arena is
//! the keys' whatever is held. What neither holds is handed on at once, as the rule says, and the
//! log is told.
//!
//! [`ReplyHold`]: crate::reply_hold::ReplyHold
//! [`consolidate`]: crate::reply_hold::consolidate
//! [`flush_latest`]: crate::reply_hold::flush_latest
//! [`HeldReplies`]: crate::reply_hold::HeldReplies
//! [`HELD_ROWS`]: crate::reply_hold::HELD_ROWS
//! [`KeyMaker::apart`]: crate::bounded::KeyMaker::apart

use crate::bounded::{
    BoundedVec, KeyMaker, Profile, SeqBacking, SeqGrow, Storage, VecColumn, VecRows,
};
use crate::byte_run::ReplyRun;
use crate::caps;
use crate::policy::ConsolidationTie;
use crate::query_mode::ConsolidationMode;
use crate::reply_sink::{LostBefore, ReplyKind, ReplyRef};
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

/// Whether a session of the build may hold replies in its key arena: whether that has far blocks.
const APART: bool = crate::key_arena::KEEPS_APART;

/// The replies a hold's rows are laid out for, those past its table among them.
const MOST_ROWS: usize = caps::MAX_PENDING_REPLIES;

/// The rows of the table of a hold that may hold more past it.
const FEW_ROWS: usize = 8;

/// Whether a session of the build may hold more replies than such a table has rows.
const MANY_REPLIES: bool = caps::MAX_PENDING_REPLIES > FEW_ROWS;

/// The rows of a session's own table of held replies, which it is given as it opens: the build's
/// `MAX_PENDING_REPLIES`, or the first few of them where the rest may lie in its key arena.
pub const HELD_ROWS: usize = if APART && MANY_REPLIES {
    FEW_ROWS
} else {
    MOST_ROWS
};

/// The runs the rows past the table lie in, each as many rows as all before it: as many as reach
/// `MAX_PENDING_REPLIES`.
const APART_RUNS: usize = {
    let mut runs = 0;
    let mut rows = HELD_ROWS;
    while rows != 0 && rows < MOST_ROWS {
        rows = rows.saturating_mul(2);
        runs += 1;
    }
    runs
};

/// The run the row at `place`, past the table, lies in, and which of the run's rows it is.
fn run_of(place: usize) -> (usize, usize) {
    let run = place
        .checked_div(HELD_ROWS)
        .and_then(usize::checked_ilog2)
        .unwrap_or(0);
    (run as usize, place.wrapping_sub(HELD_ROWS << run))
}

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

/// What became of a reply a full hold did not keep for its get's end: its get may be handed another
/// of its key.
const HANDED_ON: &str = "handed on as it came, not held for the latest of its key: no room";

/// Why a reply was not held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoldRefused {
    /// Every row of the hold is taken, or there is no room for one more.
    Full,
    /// The reply's key, ids, payload, schema and attachment together are more than a row keeps, and
    /// there is no room for them apart from it.
    TooLarge,
}

/// A place of a hold taken for a reply that is not read yet (`HeldView::take_place`): a row in no
/// chain, with room of the arena where the reply may not fit the row. Kept until a reply is kept in it
/// or it is let go of, both with the hold taken.
#[derive(Debug)]
#[must_use = "a place taken stays taken until it is kept in or let go of"]
pub struct ReplyPlace(u16);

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

/// Why a row is held, and how much of its reply with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum Kept {
    /// Its key and its stamp, for which later reply of the key is older.
    Stamp,
    /// The key of a token its snapshot was handed, and which token it is ([`TokenTold`]).
    #[cfg(feature = "liveliness-get")]
    Told,
    /// The whole reply, the latest of its key, for the end of its get.
    Latest,
    /// The whole reply, let through to a get whose callback ran for another: for the end of that
    /// call. A chain has these before every other.
    Waiting,
    /// As [`Self::Waiting`], and it came after a loss (`ReplyRef::after_loss`).
    WaitingAfterLoss,
    /// And after one of its responder's alone.
    WaitingAfterItsLoss,
}

impl Kept {
    /// Whether the row keeps its reply whole, to be handed.
    #[inline(always)]
    const fn whole(self) -> bool {
        matches!(self, Self::Latest) || self.waits()
    }

    /// Whether the row waits for the end of a call.
    #[inline(always)]
    const fn waits(self) -> bool {
        matches!(
            self,
            Self::Waiting | Self::WaitingAfterLoss | Self::WaitingAfterItsLoss
        )
    }
}

/// A token a snapshot was handed, as it is known again when its node tells it over another link: the
/// node, its own id of the token, and the place of the face the answer came over. An id of 0 names no
/// token of the node's: zenoh answers a current Interest so
/// (`zenoh/src/net/routing/hat/broker/interests.rs` @ `let id = if interest.mode.is_future() {`), once
/// for each key, so the node and the key alone name it.
#[cfg(feature = "liveliness-get")]
#[derive(Clone, Copy, Debug)]
pub struct TokenTold<'a> {
    /// The node that holds the token.
    pub node: &'a [u8],
    /// The node's id of it.
    pub id: u64,
    /// The place of the face it was told over.
    pub at: u32,
}

const _: () = assert!(
    core::mem::size_of::<Kept>() == core::mem::size_of::<bool>(),
    "why a row is held takes no room a row had not"
);

/// One held reply, read as a reply: the row after it in its chain, what it is, and its bytes (the
/// `RUNS` of it, one after another) in the row. It is delivered from the row where it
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
    kept: Kept,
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
    /// Where the runs lie that `bytes` has no room for, in a build that may keep them apart.
    apart: [RunsApart; APART as usize],
    bytes: HoldRow<P::Scratch>,
}

/// The room in the session's key arena one held reply's runs lie in, `None` where they lie in its
/// row: taken and given back under the session's lock alone, by the hold.
#[derive(Clone, Copy)]
struct RunsApart(Option<(NonNull<u8>, usize)>);

// SAFETY: the room is the row's alone, as the bytes in the row are, and is written and given back
// only by whoever may change the row.
unsafe impl Send for RunsApart {}
// SAFETY: as for `Send`.
unsafe impl Sync for RunsApart {}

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
            kept: Kept::Stamp,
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
            apart: [RunsApart(None); APART as usize],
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

    /// The chunk of shared memory a row of `reply` holds its payload by, where it lies in one and
    /// the row holds the reply `whole`.
    #[cfg(all(feature = "transport-shm", feature = "rx-shared-bytes"))]
    fn chunk_of<'r>(reply: &ReplyRef<'r>, whole: bool) -> Option<&'r crate::link::RxBytes> {
        reply
            .payload_shared
            .filter(|bytes| whole && bytes.is_shared_memory())
    }

    /// The runs a row of `reply` keeps, each at its place.
    fn runs_of<'r>(reply: &ReplyRef<'r>, whole: bool) -> [Option<ReplyRun<'r>>; RUNS] {
        let payload = if whole {
            reply.payload
        } else {
            ReplyRun::EMPTY
        };
        #[cfg(all(feature = "transport-shm", feature = "rx-shared-bytes"))]
        let payload = if Self::chunk_of(reply, whole).is_some() {
            ReplyRun::EMPTY
        } else {
            payload
        };
        let mut runs = [None; RUNS];
        runs[KEY] = Some(ReplyRun::of(reply.keyexpr.as_bytes()));
        runs[STAMP_ID] = reply.timestamp.map(|stamp| ReplyRun::of(stamp.zid));
        runs[RESPONDER_ID] = reply.responder.map(|(id, _)| ReplyRun::of(id));
        runs[PAYLOAD] = Some(payload);
        runs[SCHEMA] = reply.encoding.and_then(|(_, schema)| schema);
        runs[ATTACHMENT] = if whole { reply.attachment } else { None };
        runs
    }

    /// Make the row `reply`, written where it lies, its runs in the room the row holds apart where it
    /// holds one; `TooLarge` leaves it to be let go of. Its chain is the caller's to keep.
    fn fill(&mut self, reply: &ReplyRef<'_>, kept_for: Kept) -> Result<(), HoldRefused> {
        let whole = kept_for.whole();
        let encoding = reply.encoding;
        #[cfg(all(feature = "transport-shm", feature = "rx-shared-bytes"))]
        let shared = Self::chunk_of(reply, whole);
        #[cfg(all(feature = "transport-shm", feature = "rx-shared-bytes"))]
        self.shared.set(None);
        self.bytes.clear();
        // The row carries a run once it is copied whole, so a refused fill leaves no part of a key.
        self.carried = 0;
        let runs = Self::runs_of(reply, whole);
        let mut room = self.apart.first().and_then(|apart| apart.0);
        let mut kept: usize = 0;
        for (at, (run, end)) in runs.iter().zip(&mut self.ends).enumerate() {
            if let Some(run) = run {
                match &mut room {
                    Some(room) => {
                        Self::keep_apart(room, run)?;
                        kept = kept.saturating_add(run.len());
                    }
                    None => {
                        Self::keep(&mut self.bytes, run)?;
                        kept = self.bytes.len();
                    }
                }
                self.carried |= 1 << at;
            }
            *end = kept;
        }
        if let Some(stamp) = reply.timestamp {
            self.time = stamp.time;
        }
        if let Some((_, eid)) = reply.responder {
            self.eid = eid;
        }
        self.kind = reply.kind;
        self.kept = kept_for;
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

    /// Keep `run` at the start of `room`, bytes of the arena, and leave `room` what is past it.
    #[cold]
    #[inline(never)]
    fn keep_apart(room: &mut (NonNull<u8>, usize), run: &ReplyRun<'_>) -> Result<(), HoldRefused> {
        let mut kept = true;
        run.each(crate::thin_call::OnBytes::new(&mut |slice| {
            let Some(left) = room.1.checked_sub(slice.len()) else {
                kept = false;
                return;
            };
            // SAFETY: `room` is `room.1` writable bytes of the row's alone, which `slice`, read off
            // the link, lies in none of, and at least as many as it.
            unsafe {
                let from = NonNull::from(slice).cast::<u8>();
                room.0.copy_from_nonoverlapping(from, slice.len());
                *room = (room.0.add(slice.len()), left);
            }
        }));
        kept.then_some(()).ok_or(HoldRefused::TooLarge)
    }

    /// Whether the row holds room of the arena.
    #[inline(always)]
    fn holds_room(&self) -> bool {
        self.apart.first().is_some_and(|apart| apart.0.is_some())
    }

    /// The bytes the row's runs lie in.
    #[inline(always)]
    fn kept(&self) -> &[u8] {
        match self.apart.first() {
            // SAFETY: the room the row holds, its runs written to the last one's end (`Self::fill`),
            // and changed by nobody while the row is read.
            Some(RunsApart(Some((at, _)))) => unsafe {
                core::slice::from_raw_parts(at.as_ptr(), self.ends[RUNS - 1])
            },
            _ => &self.bytes,
        }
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
        self.kept().get(start..*self.ends.get(at)?)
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

    /// Whether the row keeps the token `told` names, on `key`, as told over another face.
    #[cfg(feature = "liveliness-get")]
    fn tells(&self, key: &str, told: &TokenTold<'_>) -> bool {
        self.kept == Kept::Told
            && self.eid != told.at
            && (self.time == told.id || self.time == 0 || told.id == 0)
            && self.run(STAMP_ID) == Some(told.node)
            && self.key() == key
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
            #[cfg(feature = "reply-loss-marks")]
            after_loss: match self.kept {
                Kept::WaitingAfterLoss => LostBefore::OfAny,
                Kept::WaitingAfterItsLoss => LostBefore::OfResponder,
                _ => LostBefore::Nothing,
            },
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
/// zero bytes are a get that holds none. Its links lie in the order `HeldChain::word` packs them,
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

    /// Whether it names no row.
    #[cfg(feature = "liveliness-get")]
    pub(crate) const fn is_empty(self) -> bool {
        self.first == NIL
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
    /// Where the hold's rows lie, from which each row of the chain is reached.
    rows: RowsAt<P>,
}

/// Where a hold's rows lie, none of which moves once it is made: a row is reached from it with no
/// hold of the hold.
struct RowsAt<P: Storage> {
    /// The first row of the table; `None` where the hold made none.
    table: Option<NonNull<HeldReply<P>>>,
    /// The rows past the table, in a build that may have them.
    apart: [RowsApartAt<P>; APART as usize],
}

impl<P: Storage> RowsAt<P> {
    const NONE: Self = Self {
        table: None,
        apart: [const { RowsApartAt(None) }; APART as usize],
    };

    /// The row at `place`.
    ///
    /// # Safety
    /// The hold the places were read of stands and has not moved, and made that row.
    #[inline(always)]
    unsafe fn row(&self, place: usize) -> Option<NonNull<HeldReply<P>>> {
        match self.apart.first() {
            Some(RowsApartAt(Some(apart))) if place >= HELD_ROWS => {
                // SAFETY: the caller's contract.
                unsafe { RowsApart::row(*apart, place) }
            }
            // SAFETY: a row of the table, which its first row reaches (the caller's contract).
            _ => self.table.map(|first| unsafe { first.add(place) }),
        }
    }
}

/// The rows a hold made past its table, in the session's key arena: where each run of them starts
/// and how many there are. Laid with the first of them and given back with the arena.
struct RowsApart<P: Storage> {
    /// Written once, as the first row of the run is made, before any chain names one of it: a
    /// holder of a lent chain reads those of its rows with no lock on the hold.
    runs: [Option<NonNull<HeldReply<P>>>; APART_RUNS],
    /// The rows made, read and written by the hold alone.
    made: usize,
}

impl<P: Storage> RowsApart<P> {
    /// The row at `place`, past the table.
    ///
    /// # Safety
    /// `at` is a session's rows past its table, whose key arena stands, and the row was made.
    #[cold]
    #[inline(never)]
    unsafe fn row(at: NonNull<Self>, place: usize) -> Option<NonNull<HeldReply<P>>> {
        let (run, of) = run_of(place);
        if !(0..APART_RUNS).contains(&run) {
            return None;
        }
        // SAFETY: the caller's contract; the run's own place alone is read, which nothing writes
        // once a row of it was made.
        unsafe {
            let runs = core::ptr::addr_of!((*at.as_ptr()).runs);
            let first = runs
                .cast::<Option<NonNull<HeldReply<P>>>>()
                .add(run)
                .read()?;
            Some(first.add(of))
        }
    }
}

/// Where a hold's [`RowsApart`] lie, `None` until the first of them is made.
struct RowsApartAt<P: Storage>(Option<NonNull<RowsApart<P>>>);

impl<P: Storage> Clone for RowsApartAt<P> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<P: Storage> Copy for RowsApartAt<P> {}

// SAFETY: the rows are the hold's, as those of its table are, reached by whoever holds it, and a
// lent chain's by its one holder.
unsafe impl<P: Storage> Send for RowsApartAt<P> where HeldReply<P>: Send {}
// SAFETY: as for `Send`.
unsafe impl<P: Storage> Sync for RowsApartAt<P> where HeldReply<P>: Sync {}

impl<P: Storage> HeldLentChain<P> {
    /// A chain that lends no row: what a get that held nothing hands.
    pub const fn none() -> Self {
        Self {
            chain: HeldChain {
                first: NIL,
                last: NIL,
            },
            rows: RowsAt::NONE,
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
        let mut at = self.chain.first;
        while let Some(place) = linked(at) {
            // SAFETY: a row of the lent chain, which the hold made; it lies where it did by the
            // caller's contract.
            let Some(row) = (unsafe { self.rows.row(place) }) else {
                return;
            };
            // SAFETY: the row holds a reply nothing writes while it is lent.
            let row = unsafe { row.as_ref() };
            if row.kept.whole() {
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
        // SAFETY: the rows lie where they did and are this chain's alone, lent out of every chain
        // and not free (the caller's contract).
        unsafe { free_chain(&self.rows, self.chain) };
    }
}

/// Mark free every row of `chain`, reached from `rows`, where the hold's rows lie: each lets go of the
/// chunk of shared memory it holds, and its link is read before its mark, as a row marked free is
/// the next hold's to fill. Room of the arena it holds stays its own until a hold fills it or wants
/// the room, as the arena is changed under the session's lock alone.
///
/// # Safety
/// `rows` reaches the hold's rows where they lie, and the rows of `chain` are the caller's alone:
/// under the hold, or lent out to it and read no more.
unsafe fn free_chain<P: Storage>(rows: &RowsAt<P>, chain: HeldChain) {
    let mut at = chain.first;
    while let Some(place) = linked(at) {
        // SAFETY: a row of the chain, which the hold made (the contract).
        let Some(row) = (unsafe { rows.row(place) }) else {
            return;
        };
        // SAFETY: the row is the caller's alone (the contract).
        let row = unsafe { row.as_ref() };
        at = row.next;
        // SAFETY: as above; the row's payload is read no more.
        unsafe { row.release() };
        row.free.store(true, crate::atomic::Ordering::Release);
    }
}

/// The session's held replies: one row a key a consolidating get has seen, each in the chain of
/// its get ([`HeldChain`]), its bytes in the row, and each free row marked in it. A
/// fixed number of rows of a fixed size where the policy fixes them ([`HELD_ROWS`]
/// rows of [`HOLD_ROW_BYTES`]), so holding a reply allocates nothing; what they do not hold lies in
/// the session's key arena where that has room for it (the module's text), and a full hold refuses,
/// counts and says so in the log. Its rows are read and changed through a lend of it ([`Self::lend`]), which is what its
/// set lends it its rows by on the lent and the region policies and nothing elsewhere.
pub struct HeldReplies<P: Storage = Profile> {
    rows: HeldColumn<P>,
    /// How many replies were not held, counted to the last a `u16` holds: with `served_to` the four
    /// bytes a count alone would take.
    refused: u16,
    /// One past the row of the get whose waiting reply was taken last ([`Self::served_to`]).
    served_to: u16,
    /// The rows past the table, in a build that may have them.
    apart: [RowsPastTable<P>; APART as usize],
}

/// Whether a hold on `P` takes no more room than its rows and one count of four bytes: which get is
/// served next is kept in none of its own.
const fn serves_in_no_room<P: Storage>() -> bool {
    type Counted<P> = (HeldColumn<P>, u32, [RowsPastTable<P>; APART as usize]);
    core::mem::size_of::<HeldReplies<P>>() <= core::mem::size_of::<Counted<P>>()
        && core::mem::align_of::<HeldReplies<P>>() <= core::mem::align_of::<Counted<P>>()
}

const _: () = assert!(
    serves_in_no_room::<Profile>() && serves_in_no_room::<crate::bounded::Region>(),
    "the turns of the gets take a session no room"
);

/// A hold's rows past its table.
struct RowsPastTable<P: Storage> {
    at: RowsApartAt<P>,
    /// How many fewer replies the session holds than the build's `MAX_PENDING_REPLIES`: zero, as a
    /// table of zero bytes says, for a session no limit of whose own was stated.
    fewer: usize,
}

/// The column of a [`HeldReplies`]' rows.
type HeldColumn<P> = <P as Storage>::VecColumn<HeldReply<P>, HELD_ROWS>;

/// The rows of a [`HeldReplies`] where its set lends them ([`HeldLend`]): the hold's table in the
/// block the set lays out, as each table of the set has its rows there
/// (`crate::session_tables::SessionTableRows`). The rows are `MaybeUninit`, made and dropped by the hold.
#[repr(transparent)]
pub struct HeldRows<P: Storage>(VecRows<HeldReply<P>, HELD_ROWS>);

/// What the set of a [`HeldReplies`] lends it its rows by ([`Storage::Lend`]): nothing where the
/// hold keeps them itself.
pub type HeldLend<P> = <P as Storage>::Lend<VecRows<HeldReply<P>, HELD_ROWS>>;

impl<P: Storage> Default for HeldReplies<P> {
    fn default() -> Self {
        Self {
            rows: VecColumn::empty(),
            refused: 0,
            served_to: 0,
            apart: [const {
                RowsPastTable {
                    at: RowsApartAt(None),
                    fewer: 0,
                }
            }; APART as usize],
        }
    }
}

// SAFETY: its rows are a column of a policy whose columns are empty at all zero bytes
// (`ZeroSeqs`), a hold that refused nothing is a zero count, and one with no row past its table
// names none at the null pointer and no fewer replies than the build's at zero.
unsafe impl<P: crate::bounded::ZeroSeqs> crate::bounded::ZeroEmpty for HeldReplies<P> {}

impl<P: crate::bounded::Described> HeldReplies<P> {
    /// The line of a description ([`lend_seqs`](crate::bounded::lend_seqs)) of this hold's rows:
    /// the hold at `at`, lent at most [`HELD_ROWS`] rows.
    pub const fn place(at: usize) -> crate::bounded::SeqPlace {
        crate::bounded::set_column::<P, HeldReply<P>>(
            at.wrapping_add(core::mem::offset_of!(Self, rows))
                .wrapping_add(<HeldColumn<P> as VecColumn<HeldReply<P>>>::LINE_AT),
            <HeldColumn<P> as VecColumn<HeldReply<P>>>::ROWS,
        )
    }
}

impl<P: Storage> HeldReplies<P> {
    /// How many replies were not held for want of room, `u16::MAX` for as many or more.
    pub fn refused(&self) -> u16 {
        self.refused
    }

    /// The first row of the gets' table to look at for replies that wait: one past the get served
    /// last, so the gets are served by turns.
    pub(crate) fn served_to(&self) -> usize {
        usize::from(self.served_to)
    }

    /// The get before the row `to` is served.
    pub(crate) fn serve_to(&mut self, to: usize) {
        // A row's number has sixteen bits: past them the turns begin again.
        self.served_to = u16::try_from(to).unwrap_or(0);
    }

    /// Hold at most `most` replies: fewer than the build's `MAX_PENDING_REPLIES` where the session
    /// states fewer.
    pub fn limit_to(&mut self, most: usize) {
        if let Some(apart) = self.apart.first_mut() {
            apart.fewer = MOST_ROWS.saturating_sub(most);
        }
    }

    /// The hold lent its rows for one operation, its set lending `rows` and keeping its keys in
    /// `keys`.
    pub fn lend<'h>(&'h mut self, rows: HeldLend<P>, keys: &'h P::Keys) -> HeldView<'h, P> {
        HeldView {
            rows: self.rows.lent(rows),
            refused: &mut self.refused,
            apart: &mut self.apart,
            keys,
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
        if core::mem::needs_drop::<HeldReply<P>>() {
            let mut at = 0;
            while let Some(row) = made_apart(&self.apart, at) {
                // SAFETY: a row the hold made, dropped once: no row is reached after.
                unsafe { row.drop_in_place() };
                at = at.saturating_add(1);
            }
        }
    }
}

/// The row at `row`, where it is marked free: the hold's alone then, where one that is not may be
/// read lent out, of which only the mark is read here.
///
/// # Safety
/// `row` is a row a hold made, reached under that hold, which outlives `'h`.
unsafe fn free_at<'h, P: Storage>(mut row: NonNull<HeldReply<P>>) -> Option<&'h mut HeldReply<P>> {
    // SAFETY: the caller's contract, the mark alone read of a row that is not free.
    unsafe {
        let free = core::ptr::addr_of!((*row.as_ptr()).free);
        if (*free).load(crate::atomic::Ordering::Acquire) {
            Some(row.as_mut())
        } else {
            None
        }
    }
}

/// The row of `apart` that was made `at`th, or `None` past the last.
fn made_apart<P: Storage>(
    apart: &[RowsPastTable<P>; APART as usize],
    at: usize,
) -> Option<NonNull<HeldReply<P>>> {
    let rows = apart.first()?.at.0?;
    // SAFETY: the rows stand while the hold does; their count is read under it, and a row it counts
    // was made.
    unsafe {
        let made = core::ptr::addr_of!((*rows.as_ptr()).made).read();
        (at < made)
            .then(|| RowsApart::row(rows, HELD_ROWS.wrapping_add(at)))
            .flatten()
    }
}

/// The row at `place` of every row a hold made, the table's first; `None` in the table or past the
/// last.
// Out of line: each read of a row by its link laid out the way past the table beside the table's,
// which a hold within its table never takes.
#[cold]
#[inline(never)]
fn past_table<P: Storage>(
    apart: &[RowsPastTable<P>; APART as usize],
    place: usize,
) -> Option<NonNull<HeldReply<P>>> {
    made_apart(apart, place.checked_sub(HELD_ROWS)?)
}

/// The tests' face of a hold that keeps its rows itself: each operation lends it its rows
/// (nothing) and makes the one call, as its set's operation does.
#[cfg(test)]
impl<P: Storage<Keys = crate::bounded::InlineKeys>> HeldReplies<P>
where
    HeldColumn<P>: VecColumn<HeldReply<P>, Lend = ()>,
{
    /// The view the tables read the hold through.
    fn view(&mut self) -> HeldView<'_, P> {
        self.lend(Default::default(), &crate::bounded::InlineKeys)
    }

    pub(crate) fn len(&mut self) -> usize {
        self.lend(Default::default(), &crate::bounded::InlineKeys)
            .len()
    }

    pub(crate) fn is_empty(&mut self) -> bool {
        self.lend(Default::default(), &crate::bounded::InlineKeys)
            .is_empty()
    }

    pub(crate) fn of<'h>(&'h mut self, chain: &'h mut HeldChain) -> HeldFor<'h, P> {
        self.lend(Default::default(), &crate::bounded::InlineKeys)
            .of(chain)
    }

    pub(crate) fn let_go(&mut self, chain: &mut HeldChain) {
        self.lend(Default::default(), &crate::bounded::InlineKeys)
            .let_go(chain);
    }

    pub(crate) fn lend_chain(&mut self, chain: &mut HeldChain) -> HeldLentChain<P> {
        self.lend(Default::default(), &crate::bounded::InlineKeys)
            .lend_chain(chain)
    }

    pub(crate) fn give_chain_back(&mut self, lent: HeldLentChain<P>) {
        self.lend(Default::default(), &crate::bounded::InlineKeys)
            .give_chain_back(lent);
    }
}

/// A [`HeldReplies`] lent its rows for one operation ([`HeldReplies::lend`]): every read and
/// change of a hold's rows is made through one, so they are one body for every policy. A row is
/// reached through where the lend says the rows lie, never through the hold.
pub struct HeldView<'h, P: Storage> {
    rows: <HeldColumn<P> as VecColumn<HeldReply<P>>>::Lent<'h>,
    refused: &'h mut u16,
    apart: &'h mut [RowsPastTable<P>; APART as usize],
    /// The session's keys, in whose arena the rows past the table and the longer replies lie.
    keys: &'h P::Keys,
}

impl<'h, P: Storage> HeldView<'h, P> {
    /// How many replies are held, of every get: the rows made, less the free ones.
    pub fn len(&self) -> usize {
        let rows = self.rows.as_slice();
        let held = |row: &HeldReply<P>| !row.free.load(crate::atomic::Ordering::Acquire);
        let apart = (0..).map_while(|at| made_apart(self.apart, at));
        // SAFETY: a row the hold made, of which only its mark is read: whoever reads it lent out
        // reads it too.
        let apart = apart.filter(|row| held(unsafe { row.as_ref() }));
        let table = rows.iter().filter(|row| held(row));
        table.count().saturating_add(apart.count())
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

    /// Mark free the rows of `chain`, which no get's chain holds any more, the room each holds in
    /// the arena given back first.
    fn free(&mut self, chain: HeldChain) {
        if APART {
            let keys = self.keys;
            let mut at = chain.first;
            while let Some(row) = self.row_mut(at) {
                at = row.next;
                if row.holds_room() {
                    Self::give_room(keys, row);
                }
            }
        }
        // SAFETY: the rows the view borrows, where they lie, `chain`'s the hold's alone.
        unsafe { free_chain(&self.places(), chain) };
    }

    /// Where the hold's rows lie.
    fn places(&mut self) -> RowsAt<P> {
        RowsAt {
            table: self.rows.row_place(0),
            apart: core::array::from_fn(|of| {
                self.apart
                    .get(of)
                    .map_or(RowsApartAt(None), |apart| apart.at)
            }),
        }
    }

    /// Give back the room `row` holds in the arena `keys`, if it holds any: a row of the hold's that
    /// is lent to nobody.
    #[cold]
    #[inline(never)]
    fn give_room(keys: &P::Keys, row: &mut HeldReply<P>) {
        let Some((at, _)) = row.apart.first_mut().and_then(|apart| apart.0.take()) else {
            return;
        };
        // No run is read off the row again before it is filled.
        row.carried = 0;
        // SAFETY: the room was handed out by these keys (`Self::take_room`), the row, its one
        // holder, holds it no more, and nothing reads the row's runs.
        unsafe { keys.give_apart(at) };
    }

    /// Room of the arena for `bytes` bytes of a reply. Where there is none, the free rows give back
    /// what they hold first: a chain given back with no lock on the hold left it with them.
    fn take_room(&mut self, bytes: usize) -> Option<NonNull<u8>> {
        if let Some(room) = self.keys.apart(bytes) {
            return Some(room);
        }
        let mut at = 0;
        while let Some(row) = self.made(at) {
            at = at.saturating_add(1);
            // SAFETY: a row the hold made.
            if let Some(row) = unsafe { free_at(row) } {
                Self::give_room(self.keys, row);
            }
        }
        self.keys.apart(bytes)
    }

    /// Hand `each` every whole reply `chain` holds, in the order it holds them, read where it lies:
    /// what a test reads of a get that still stands.
    #[cfg(test)]
    pub(crate) fn each_of(&self, chain: &HeldChain, mut each: impl FnMut(&HeldReply<P>)) {
        let mut at = chain.first;
        while let Some(row) = self.row(at) {
            if row.kept.whole() {
                each(row);
            }
            at = row.next;
        }
    }

    fn row(&self, link: u16) -> Option<&HeldReply<P>> {
        let place = linked(link)?;
        let row = self.rows.as_slice().get(place);
        if !APART || row.is_some() {
            return row;
        }
        let row = past_table(self.apart, place)?;
        // SAFETY: a row of the hold's, which the view borrows, named by a link of a chain: nobody
        // writes it.
        Some(unsafe { row.as_ref() })
    }

    /// The row at `place`, in the table or past it, and no borrow of the others: a row lent out is
    /// read meanwhile. `None` past the last the hold made.
    fn made(&mut self, place: usize) -> Option<NonNull<HeldReply<P>>> {
        match self.rows.row_place(place) {
            None if APART => past_table(self.apart, place),
            row => row,
        }
    }

    fn row_mut(&mut self, link: u16) -> Option<&mut HeldReply<P>> {
        let row = self.made(linked(link)?)?;
        // SAFETY: the row holds a reply of the hold's, which the view borrows; a link of a chain or
        // of the free rows names no row lent out, and one given back is read no more.
        Some(unsafe { &mut *row.as_ptr() })
    }

    /// The row of `chain` that holds `key` for its rule, and the link of the row before it ([`NIL`]
    /// for the first).
    fn find(&self, chain: &HeldChain, key: &str) -> Option<(u16, u16)> {
        let (mut before, mut at) = (NIL, chain.first);
        while let Some(row) = self.row(at) {
            if !row.kept.waits() && row.key() == key {
                return Some((before, at));
            }
            (before, at) = (at, row.next);
        }
        None
    }

    /// A row for a new key: the first free row, else a row made now; `None` for a full hold. A
    /// row is made once, and from then on filled where it lies.
    #[inline(always)]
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
        if APART && self.rows.as_slice().len() >= HELD_ROWS && self.rows.free_slots() == 0 {
            return self.take_apart();
        }
        let made = link(self.rows.as_slice().len());
        // The table may have more rows than the session states: a region lays out the build's.
        let states = self.apart.first().map(|apart| apart.fewer);
        let past = |fewer: usize| {
            fewer != 0 && self.rows.as_slice().len() >= MOST_ROWS.saturating_sub(fewer)
        };
        if made == NIL || states.is_some_and(past) {
            return None;
        }
        self.rows.push(HeldReply::empty()).ok()?;
        Some(made)
    }

    /// [`Self::take_free`] for what no get's rule holds.
    // Out of line: a reply that waits, a place taken for one and a token told take theirs by this one
    // body, and a reply its get's rule holds in line.
    #[cold]
    #[inline(never)]
    fn take_beside(&mut self) -> Option<u16> {
        self.take_free()
    }

    /// [`Self::take_free`] of a hold whose table is full: a free row past it, else one made there
    /// now; `None` where the session holds as many replies as its limit says, or the arena has no
    /// room for the row.
    #[cold]
    #[inline(never)]
    fn take_apart(&mut self) -> Option<u16> {
        let mut made = 0;
        while let Some(row) = made_apart(self.apart, made) {
            // SAFETY: a row the hold made.
            if let Some(row) = unsafe { free_at(row) } {
                row.next = NIL;
                *row.free.get_mut() = false;
                return Some(link(HELD_ROWS.wrapping_add(made)));
            }
            made = made.saturating_add(1);
        }
        let place = HELD_ROWS.saturating_add(made);
        let fewer = self.apart.first()?.fewer;
        if place >= MOST_ROWS.saturating_sub(fewer) {
            return None;
        }
        let rows = match self.apart.first()?.at.0 {
            Some(rows) => rows,
            None => {
                let rows = self.lay(1)?;
                // SAFETY: room for one, aligned for it, and the hold's alone.
                unsafe {
                    rows.write(RowsApart {
                        runs: [None; APART_RUNS],
                        made: 0,
                    });
                }
                self.apart.first_mut()?.at = RowsApartAt(Some(rows));
                rows
            }
        };
        let (run, of) = run_of(place);
        if of == 0 {
            // As many rows as all before it, or as the build's limit leaves.
            let first = self.lay(place.min(MOST_ROWS.wrapping_sub(place)))?;
            // SAFETY: the rows past the table are the hold's; the run's own place alone is
            // written, which no chain names a row of yet.
            unsafe {
                let runs = core::ptr::addr_of_mut!((*rows.as_ptr()).runs);
                *(*runs).get_mut(run)? = Some(first);
            }
        }
        // SAFETY: the run has room for the row, which is written before it is counted made.
        unsafe {
            RowsApart::row(rows, place)?.write(HeldReply::empty());
            core::ptr::addr_of_mut!((*rows.as_ptr()).made).write(made.wrapping_add(1));
        }
        Some(link(place))
    }

    /// Room of the arena for `count` values of `T`, aligned for them and unwritten, the hold's until
    /// the arena goes.
    fn lay<T>(&mut self, count: usize) -> Option<NonNull<T>> {
        let bytes = core::mem::size_of::<T>().checked_mul(count)?;
        let slack = core::mem::align_of::<T>();
        let room = self.take_room(bytes.checked_add(slack)?)?;
        let into = room.as_ptr().align_offset(slack);
        // SAFETY: at most `slack` bytes into room that is so many longer than the values.
        (into < slack).then(|| unsafe { room.add(into).cast() })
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
                None => return Err(self.refuse(HoldRefused::Full, HANDED_ON)),
            },
        };
        let kept = if whole { Kept::Latest } else { Kept::Stamp };
        let mut filled = self.fill(at, reply, kept);
        let mut refused = filled.err();
        if whole && refused.is_some() {
            // A reply with no room for its bytes is handed on now, and its key held for its stamp
            // alone: an older one after it is still stale, and the last its get is handed of the
            // key the newest.
            let row = self.row_mut(at).ok_or(HoldRefused::Full)?;
            if row.fill(reply, Kept::Stamp).is_ok() {
                refused = refused.map(|why| self.refuse(why, HANDED_ON));
                filled = Ok(());
            }
        }
        if let Err(why) = filled {
            // A row half written names no reply: it is freed, and the key is held no more.
            if let Some(before) = found {
                self.unlink(chain, before, at);
            }
            self.free_row(at);
            return Err(self.refuse(why, HANDED_ON));
        }
        if found.is_none() {
            self.link_after(chain, chain.last, at);
        }
        refused.map_or(Ok(Offered::Held), Err)
    }

    /// Make the row `at` `reply`, in the row's own room or in the arena's.
    #[inline(always)]
    fn fill(&mut self, at: u16, reply: &ReplyRef<'_>, kept: Kept) -> Result<(), HoldRefused> {
        let keys = self.keys;
        let Some(row) = self.row_mut(at) else {
            return Err(HoldRefused::Full);
        };
        if row.holds_room() {
            Self::give_room(keys, row);
        }
        let filled = row.fill(reply, kept);
        if APART && filled.is_err() {
            return self.fill_apart(at, reply, kept);
        }
        filled
    }

    /// [`Self::fill`] of a row in no chain, which is free again where it is refused.
    #[cold]
    #[inline(never)]
    fn fill_or_free(
        &mut self,
        at: u16,
        reply: &ReplyRef<'_>,
        kept: Kept,
    ) -> Result<(), HoldRefused> {
        let filled = self.fill(at, reply, kept);
        if filled.is_err() {
            self.free_row(at);
        }
        filled
    }

    /// Take a place for a reply that is not read yet, whose runs are of at most `bytes` bytes, to be
    /// kept in it by [`Self::queue`] or let go of ([`Self::let_go_place`]). `None` where the hold has
    /// no room for one.
    #[cold]
    #[inline(never)]
    pub(crate) fn take_place(&mut self, bytes: usize) -> Option<ReplyPlace> {
        let at = self.take_beside()?;
        let keys = self.keys;
        if let Some(row) = self.row_mut(at).filter(|row| row.holds_room()) {
            Self::give_room(keys, row);
        }
        if bytes > HOLD_ROW_BYTES {
            let room = if APART { self.take_room(bytes) } else { None };
            let Some(room) = room else {
                self.free_row(at);
                return None;
            };
            if let Some(apart) = self.row_mut(at).and_then(|row| row.apart.first_mut()) {
                apart.0 = Some((room, bytes));
            }
        }
        Some(ReplyPlace(at))
    }

    /// Let go of `place`, which no reply was kept in.
    pub(crate) fn let_go_place(&mut self, place: ReplyPlace) {
        self.free_row(place.0);
    }

    /// Put the row `at`, in no chain, into `chain` after its row `before` ([`NIL`] for the first).
    #[inline(always)]
    fn link_after(&mut self, chain: &mut HeldChain, before: u16, at: u16) {
        let next = match self.row_mut(before) {
            Some(row) => core::mem::replace(&mut row.next, at),
            None => core::mem::replace(&mut chain.first, at),
        };
        if next == NIL {
            chain.last = at;
        } else if let Some(row) = self.row_mut(at) {
            row.next = next;
        }
    }

    /// Whether the snapshot of `chain` was handed the token `told` names, on `key`, over another face.
    #[cfg(feature = "liveliness-get")]
    #[cold]
    #[inline(never)]
    pub fn told(&self, chain: &HeldChain, key: &str, told: &TokenTold<'_>) -> bool {
        let mut at = chain.first;
        while let Some(row) = self.row(at) {
            if row.tells(key, told) {
                return true;
            }
            at = row.next;
        }
        false
    }

    /// Keep in `chain` that its snapshot was handed `reply`, the token `told` names. Of the rows only
    /// one half is taken so, and one is given up for a reply that has to wait (`Self::queue`): the
    /// other gets' replies are lost without a row, and a token not kept is only handed twice.
    #[cfg(feature = "liveliness-get")]
    #[cold]
    #[inline(never)]
    pub fn keep_told(&mut self, chain: &mut HeldChain, reply: &ReplyRef<'_>, told: &TokenTold<'_>) {
        let fewer = self.apart.first().map_or(0, |apart| apart.fewer);
        if self.len() >= MOST_ROWS.saturating_sub(fewer) / 2 {
            return;
        }
        let Some(at) = self.take_beside() else {
            return;
        };
        let token = ReplyRef {
            timestamp: Some(TimestampParts {
                time: told.id,
                zid: told.node,
            }),
            responder: Some((&[], told.at)),
            ..*reply
        };
        if self.fill_or_free(at, &token, Kept::Told).is_err() {
            return;
        }
        self.link_after(chain, chain.last, at);
    }

    /// A row of `chain` that keeps a token told, taken out of it for a reply to be kept in.
    #[cfg(feature = "liveliness-get")]
    fn take_told(&mut self, chain: &mut HeldChain) -> Option<u16> {
        let (mut before, mut at) = (NIL, chain.first);
        while let Some(row) = self.row(at) {
            if row.kept == Kept::Told {
                self.unlink(chain, before, at);
                self.row_mut(at)?.next = NIL;
                return Some(at);
            }
            (before, at) = (at, row.next);
        }
        None
    }

    /// Whether a reply of `chain` waits for the end of a call of its get ([`Self::queue`]).
    pub(crate) fn waits(&self, chain: &HeldChain) -> bool {
        self.row(chain.first).is_some_and(|row| row.kept.waits())
    }

    /// The last row of `chain` that waits, [`NIL`] where none does.
    fn last_waiting(&self, chain: &HeldChain) -> u16 {
        let (mut last, mut at) = (NIL, chain.first);
        while let Some(row) = self.row(at) {
            if !row.kept.waits() {
                break;
            }
            (last, at) = (at, row.next);
        }
        last
    }

    /// Keep `reply` whole in `chain` till the call of its get that runs has returned, after those
    /// that wait already ([`Self::lend_waiting`]), in `place` where one was taken for it, as one that came
    /// after the loss `after_loss` says (`ReplyRef::after_loss`).
    #[cold]
    #[inline(never)]
    pub(crate) fn queue(
        &mut self,
        chain: &mut HeldChain,
        reply: &ReplyRef<'_>,
        after_loss: LostBefore,
        place: &mut Option<ReplyPlace>,
    ) -> Result<(), HoldRefused> {
        const LOST: &str = "let go of: no room for it to wait for its get's running call";
        let kept = match after_loss {
            LostBefore::Nothing => Kept::Waiting,
            LostBefore::OfAny => Kept::WaitingAfterLoss,
            LostBefore::OfResponder => Kept::WaitingAfterItsLoss,
        };
        let placed = place.take().map(|place| place.0);
        let free = placed.or_else(|| self.take_beside());
        #[cfg(feature = "liveliness-get")]
        let free = free.or_else(|| self.take_told(chain));
        let Some(at) = free else {
            return Err(self.refuse(HoldRefused::Full, LOST));
        };
        // The room taken with a place is of the most bytes its reply could be.
        let in_place = placed.is_some()
            && self
                .row_mut(at)
                .is_some_and(|row| row.fill(reply, kept).is_ok());
        if !in_place {
            if let Err(why) = self.fill_or_free(at, reply, kept) {
                return Err(self.refuse(why, LOST));
            }
        }
        let last = self.last_waiting(chain);
        self.link_after(chain, last, at);
        Ok(())
    }

    /// Lend out the first of the replies of `chain` that wait, as [`Self::lend_chain`] lends all;
    /// the others stay, and each leaves its row as soon as it is handed.
    #[cold]
    #[inline(never)]
    pub(crate) fn lend_waiting(&mut self, chain: &mut HeldChain) -> HeldLentChain<P> {
        let first = chain.first;
        let Some(row) = self.row_mut(first).filter(|row| row.kept.waits()) else {
            return HeldLentChain::none();
        };
        chain.first = core::mem::replace(&mut row.next, NIL);
        if chain.first == NIL {
            chain.last = NIL;
        }
        HeldLentChain {
            chain: HeldChain { first, last: first },
            rows: self.places(),
        }
    }

    /// Make the row `at`, which has no room for them, `reply` with its runs in the arena.
    #[cold]
    #[inline(never)]
    fn fill_apart(&mut self, at: u16, reply: &ReplyRef<'_>, kept: Kept) -> Result<(), HoldRefused> {
        let runs = HeldReply::<P>::runs_of(reply, kept.whole());
        let lens = runs.iter().flatten().map(ReplyRun::len);
        let bytes = lens.fold(0, usize::saturating_add);
        let room = self.take_room(bytes).ok_or(HoldRefused::TooLarge)?;
        let row = self.row_mut(at).ok_or(HoldRefused::TooLarge)?;
        if let Some(apart) = row.apart.first_mut() {
            apart.0 = Some((room, bytes));
        }
        row.fill(reply, kept)
    }

    /// Count a reply not held, and say so in the log, with what became of it, at the first and at each
    /// doubling of their count.
    #[cold]
    #[inline(never)]
    fn refuse(&mut self, why: HoldRefused, became: &str) -> HoldRefused {
        *self.refused = self.refused.saturating_add(1);
        if self.refused.is_power_of_two() {
            let limit = match why {
                HoldRefused::Full => "MAX_PENDING_REPLIES",
                HoldRefused::TooLarge if APART => "KEY_ARENA_BYTES",
                HoldRefused::TooLarge => "MAX_REPLY_PAYLOAD_BYTES",
            };
            crate::diag_warn!("a reply was {became} ({limit}); {} so far", self.refused);
        }
        why
    }

    fn drain(
        &mut self,
        chain: &mut HeldChain,
        rid: crate::wire_id::RequestId,
        each: &mut dyn FnMut(&ReplyRef<'_>),
    ) {
        let mut at = chain.first;
        while let Some(row) = self.row(at) {
            if row.kept.whole() {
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
            rows: self.places(),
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

    /// A full hold refuses a new key and counts it; a reply longer than a row is handed on and
    /// counted, its key held for its stamp: an older reply after it is dropped and a newer one held,
    /// so the last its get is handed is the newest. Turned red by a refusal that forgets the key
    /// (`HeldView::offer`): the older reply is then held and handed on last. Under `Monotonic` a reply not held still goes on.
    #[test]
    fn a_full_hold_and_a_reply_past_a_row_are_refused_and_counted() {
        let mut hold = Hold::default();
        let mut get = HeldChain::default();
        let latest = ConsolidationMode::Latest;
        let keys: Vec<std::string::String> =
            (0..=HELD_ROWS).map(|n| std::format!("k/{n}")).collect();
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
        assert_eq!(hold.refused(), 3);
        // Its key is held for its stamp alone.
        assert_eq!(hold.len(), 1);
        let (older, newer) = (put("big", b"old", 0), put("big", b"new", 2));
        let none: Vec<Vec<u8>> = Vec::new();
        assert_eq!(
            apply(&mut hold, &mut get, latest, &older),
            (Consolidated::Stale, none.clone()),
            "one older than the reply handed on"
        );
        assert_eq!(
            apply(&mut hold, &mut get, latest, &newer),
            (Consolidated::Held, none),
            "one newer has the key's row again"
        );
        let mut handed = Vec::new();
        hold.of(&mut get).drain(9, &mut |reply| {
            handed.push(reply.payload.flat().expect("one slice").to_vec());
        });
        assert_eq!(handed, [b"new".to_vec()], "the last handed is the newest");
        // A key with nothing to hold but its stamp hands nothing at its get's end.
        let (done, _) = apply(&mut hold, &mut get, latest, &too_large);
        assert_eq!(done, Consolidated::Refused(HoldRefused::TooLarge));
        hold.of(&mut get)
            .drain(9, &mut |_| panic!("handed on already"));
        assert!(hold.is_empty());
        // One that has not even room for its key and ids leaves no row behind.
        let long = std::string::String::from_utf8(std::vec![b'k'; HOLD_ROW_BYTES + 1]).unwrap();
        let (done, _) = apply(&mut hold, &mut get, latest, &put(&long, b"x", 1));
        assert_eq!(done, Consolidated::Refused(HoldRefused::TooLarge));
        assert!(hold.is_empty(), "a row half written is let go of");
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
        let keys: Vec<std::string::String> =
            (0..HELD_ROWS).map(|n| std::format!("k/{n}")).collect();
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
        let keys = crate::key_arena::LentKeys::default();
        let latest = ConsolidationMode::Latest;
        let (mut one, mut two) = (HeldChain::default(), HeldChain::default());
        let mut forwarded = 0;
        // SAFETY: the zeroed hold is empty (`ZeroEmpty`); each reference to it ends before the next
        // is made, and none to its rows is made.
        let hold = unsafe { &mut *addr_of_mut!((*block).hold) };
        let done = consolidate(
            latest,
            TIE,
            &mut hold.lend(lend, &keys).of(&mut one),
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
            &mut hold.lend(lend, &keys).of(&mut two),
            &put("bb", b"two", 2),
            &mut |_| forwarded += 1,
        );
        assert_eq!(done, Consolidated::Held);
        hold.lend(lend, &keys).let_go(&mut two);
        assert_eq!((hold.lend(lend, &keys).len(), forwarded), (1, 0));
        // SAFETY: the row holds the first get's reply, which nothing changes during the read.
        let (next, is_a) = unsafe { ((*row).next, (*row).key() == "a") };
        assert_eq!(
            (next, is_a),
            (NIL, true),
            "the first get's one row, the last of its chain"
        );
        let lent = hold.lend(lend, &keys).lend_chain(&mut one);
        let done = consolidate(
            latest,
            TIE,
            &mut hold.lend(lend, &keys).of(&mut two),
            &put("bb", b"two", 2),
            &mut |_| forwarded += 1,
        );
        assert_eq!(done, Consolidated::Held);
        hold.lend(lend, &keys).let_go(&mut two);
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
        hold.lend(lend, &keys).give_chain_back(lent);
        assert!(
            hold.lend(lend, &keys).is_empty(),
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

    /// The bytes of the key arena the tests of what lies apart hold their replies in, whose pages a
    /// host gives as they are written.
    const KEPT_APART: usize = 16 << 20;

    /// A hold of the region policy whose session's key arena has far blocks, the hold, its rows and
    /// the arena each leaked.
    struct Opened {
        hold: &'static mut HeldReplies<crate::bounded::Region>,
        lend: HeldLend<crate::bounded::Region>,
        keys: crate::key_arena::LentKeys,
    }

    impl Opened {
        fn new() -> Self {
            type Keys = crate::key_arena::KeyArena<KEPT_APART>;
            fn zeroed<T>() -> *mut T {
                let layout = std::alloc::Layout::new::<T>();
                // SAFETY: the layout is of a type of some bytes.
                let block = unsafe { std::alloc::alloc_zeroed(layout) }.cast::<T>();
                assert!(!block.is_null(), "the test allocator answers");
                block
            }
            let block = zeroed::<RegionHold>();
            let lines = [
                crate::bounded::SeqPlace::handle(core::mem::offset_of!(RegionHold, rows)),
                HeldReplies::<crate::bounded::Region>::place(core::mem::offset_of!(
                    RegionHold, hold
                )),
            ];
            // SAFETY: the lines are the zeroed block's handle and its hold's column, which holds
            // nothing; the rows are leaked with the block. The arena is zero bytes, as one not yet
            // opened is, and leaked, so it stands where it is, reached by the space alone.
            unsafe {
                let at = NonNull::new_unchecked(block.cast::<u8>());
                core::mem::forget(crate::bounded::TestRows::lend(at, &lines));
                let space = Keys::space_at(
                    NonNull::new_unchecked(zeroed::<Keys>()),
                    KEPT_APART,
                    crate::limits::SessionLimits::defaults().max_keyexpr_bytes_held(),
                );
                Self {
                    lend: *core::ptr::addr_of!((*block).rows),
                    hold: &mut *core::ptr::addr_of_mut!((*block).hold),
                    keys: crate::key_arena::LentKeys::from(space),
                }
            }
        }

        fn view(&mut self) -> HeldView<'_, crate::bounded::Region> {
            self.hold.lend(self.lend, &self.keys)
        }

        fn space(&self) -> crate::key_arena::KeySpace {
            self.keys.space().expect("the arena it was opened with")
        }

        /// Offer `reply` to the `Latest` get of `chain`: what became of it.
        fn offer(&mut self, chain: &mut HeldChain, reply: &ReplyRef<'_>) -> Consolidated {
            let mode = ConsolidationMode::Latest;
            consolidate(mode, TIE, &mut self.view().of(chain), reply, &mut |_| {})
        }

        /// The keys and the payloads `chain` holds, lent out of the hold and given back with no
        /// lock on it.
        fn taken(&mut self, chain: &mut HeldChain) -> Vec<(std::string::String, Vec<u8>)> {
            let lent = self.view().lend_chain(chain);
            let mut held = Vec::new();
            // SAFETY: the hold stands and its rows lie apart from it, and none is read after it is
            // given back.
            unsafe {
                lent.each(|row| held.push((row.key().into(), row.payload().to_vec())));
                lent.give_back();
            }
            held
        }
    }

    /// A get holds as many keys as the build's `MAX_PENDING_REPLIES`, far more than its table has
    /// rows, one reply of each whichever came last, in the order the keys came; one key more is
    /// handed on and counted. A later get holds as many in the same rows, and takes no more of the
    /// arena. Turned red by a hold that refuses past its table (`HeldView::take_apart`), by one whose
    /// runs lie over one another (`run_of`), and by rows given back that no later get fills.
    #[test]
    fn a_get_holds_one_reply_of_each_key_up_to_the_limit() {
        let mut opened = Opened::new();
        let keys: Vec<std::string::String> = (0..caps::MAX_PENDING_REPLIES)
            .map(|n| std::format!("k/{n}"))
            .collect();
        let mut taken = None;
        for round in 0..2 {
            let mut get = HeldChain::default();
            for (payload, time) in [(b"old", 1), (b"new", 2)] {
                for key in &keys {
                    let done = opened.offer(&mut get, &put(key, payload, time));
                    assert_eq!(done, Consolidated::Held, "{key}, round {round}");
                }
            }
            assert_eq!(
                opened.offer(&mut get, &put("k/past", b"x", 1)),
                Consolidated::Refused(HoldRefused::Full),
                "CONTROL: the limit"
            );
            assert_eq!(opened.view().len(), keys.len());
            let held = opened.taken(&mut get);
            assert!(held.iter().all(|(_, payload)| payload == b"new"));
            assert!(held.iter().map(|(key, _)| key).eq(&keys), "in order, once");
            assert!(opened.view().is_empty(), "every row given back is free");
            let used = opened.space().counts().used;
            assert_eq!(*taken.get_or_insert(used), used, "round {round}");
        }
        assert_eq!(opened.hold.refused(), 2);
    }

    /// A session that states fewer replies than the build holds that many. Turned red by a hold that
    /// reads the build's limit alone (`HeldReplies::limit_to`).
    #[test]
    fn a_hold_keeps_to_the_replies_its_session_states() {
        let mut opened = Opened::new();
        // Of fewer than its table has rows, and of more.
        for most in [1, MOST_ROWS.min(HELD_ROWS + 3)] {
            opened.hold.limit_to(most);
            let mut get = HeldChain::default();
            let held = (0..most + 2)
                .filter(|n| {
                    let key = std::format!("k/{n}");
                    opened.offer(&mut get, &put(&key, b"x", 1)) == Consolidated::Held
                })
                .count();
            assert_eq!(held, most);
            opened.view().let_go(&mut get);
        }
    }

    /// The tokens told take one half of the replies the session states, and leave the other to the replies
    /// of every get. Turned red by a bound that counts none (`HeldView::keep_told`).
    #[cfg(feature = "liveliness-get")]
    #[test]
    fn the_tokens_told_take_half_of_the_hold() {
        const MOST: usize = 6;
        let mut opened = Opened::new();
        opened.hold.limit_to(MOST);
        let (mut get, mut other) = (HeldChain::default(), HeldChain::default());
        for n in 0..MOST {
            let key = std::format!("t/{n}");
            let told = TokenTold {
                node: b"one",
                id: 8,
                at: 1,
            };
            opened.view().keep_told(&mut get, &put(&key, b"", 1), &told);
        }
        assert_eq!(opened.view().len(), MOST / 2);
        let held = (0..MOST)
            .filter(|n| {
                let key = std::format!("k/{n}");
                opened.offer(&mut other, &put(&key, b"x", 1)) == Consolidated::Held
            })
            .count();
        assert_eq!(held, MOST / 2);
        opened.view().let_go(&mut get);
        opened.view().let_go(&mut other);
    }

    /// A reply longer than a row is held whole, and one after it on its key takes its place; the room
    /// it took in the arena is free again once its get lets go of it, or, given back with no lock on
    /// the hold, once its row holds another. Turned red by a fill that cuts a run short, by a row
    /// read where its runs do not lie (`HeldReply::kept`), and by room no one gives back.
    #[test]
    fn a_reply_longer_than_a_row_is_held_whole() {
        let mut opened = Opened::new();
        let mut get = HeldChain::default();
        let bytes: Vec<u8> = (0..8u32 << 20).map(|at| (at % 251) as u8).collect();
        let long = |time, len: usize| stated("k/long", ReplyKind::Put, &bytes[..len], Some(time));
        let none = opened.space().counts().used;
        assert_eq!(
            opened.offer(&mut get, &long(1, 200_000)),
            Consolidated::Held
        );
        assert_eq!(
            opened.offer(&mut get, &long(2, bytes.len())),
            Consolidated::Held
        );
        let used = opened.space().counts().used;
        assert!(
            (bytes.len()..bytes.len() * 3 / 2).contains(&used),
            "{used}: the one that stands"
        );
        let lent = opened.view().lend_chain(&mut get);
        let mut read = 0;
        // SAFETY: the row is lent out of the hold, which nothing changes while it is read.
        unsafe {
            lent.each(|row| {
                let got = row.record(9);
                assert_eq!((got.keyexpr, got.payload), ("k/long", ReplyRun::of(&bytes)));
                assert_eq!(got.encoding, Some((0x0B, Some(ReplyRun::from(b"json")))));
                assert_eq!(got.attachment, Some(ReplyRun::from(b"att")));
                read += 1;
            });
            lent.give_back();
        }
        assert_eq!(read, 1);
        assert_eq!(opened.space().counts().used, used, "CONTROL: no lock taken");
        assert_eq!(
            opened.offer(&mut get, &put("k", b"x", 1)),
            Consolidated::Held
        );
        assert_eq!(opened.space().counts().used, none, "its row holds another");
        assert_eq!(
            opened.offer(&mut get, &long(3, 200_000)),
            Consolidated::Held
        );
        opened.view().let_go(&mut get);
        assert_eq!(opened.space().counts().used, none, "let go of by its get");
        assert_eq!(opened.hold.refused(), 0);
    }

    /// Replies that fill all the arena gives them leave a quarter of it to the keys, every byte of
    /// which keys then take; and what a get gave back with no lock on the hold is room again for the
    /// next that wants it. Turned red by an arena that gives replies all it has
    /// (`KeySpace::apart`), and by a hold that refuses a reply while its free rows keep room
    /// (`HeldView::take_room`).
    #[test]
    fn replies_held_leave_the_keys_their_share() {
        let mut opened = Opened::new();
        // Long enough that the few rows of a hold's own table fill the arena, in every build.
        let bytes = std::vec![7u8; KEPT_APART / 10];
        let mut held_first = 0;
        for round in 0..2 {
            let mut get = HeldChain::default();
            let (mut held, mut ended) = (0, None);
            for n in 0..caps::MAX_PENDING_REPLIES {
                let key = std::format!("k/{n}");
                let reply = stated(&key, ReplyKind::Put, &bytes, Some(1));
                match opened.offer(&mut get, &reply) {
                    Consolidated::Held => held += 1,
                    refused => {
                        assert!(matches!(refused, Consolidated::Refused(_)), "{refused:?}");
                        ended = Some(refused);
                        break;
                    }
                }
            }
            if round == 0 {
                held_first = held;
                let space = opened.space();
                let share = KEPT_APART / 4;
                let before = space.counts().used;
                assert!(
                    before <= KEPT_APART - share && before > KEPT_APART - share - 2 * bytes.len(),
                    "CONTROL: {before} bytes held by {held} replies, as many as may be, then {ended:?}: \
                     {:?}",
                    space.counts()
                );
                // The allocator's own lists and a block at the end are none of the keys'.
                let room = share - share / 16;
                let mut keys = Vec::new();
                while space.counts().used < before + room {
                    let key = std::format!("{:0200}", keys.len());
                    keys.push(space.key(&key).expect("the keys' own share"));
                }
                drop(keys);
            }
            assert_eq!(held, held_first, "round {round}");
            assert_eq!(opened.taken(&mut get).len(), held);
            let most = std::vec![1u8; KEPT_APART / 2];
            let reply = stated("k/most", ReplyKind::Put, &most, Some(1));
            assert_eq!(
                opened.offer(&mut get, &reply),
                Consolidated::Held,
                "the room of every reply given back, for one"
            );
            opened.view().let_go(&mut get);
        }
        assert!(held_first > 1);
    }

    /// Replies that wait for a running call of their get stand before what the get holds for its end,
    /// in the order they came, are lent alone and in that order, and are no reply their key is held
    /// by: a later one of the key held under `Latest` takes a row of its own. Turned red by a queue
    /// that links a reply after a held one or before one that waits (`HeldView::queue`), by a lend
    /// that takes a held one (`HeldView::lend_waiting`), and by a find that answers a waiting row.
    #[test]
    fn what_waits_for_a_call_stands_before_what_is_held_in_the_order_it_came() {
        let mut hold = Hold::default();
        let mut get = HeldChain::default();
        let latest = ConsolidationMode::Latest;
        assert_eq!(
            apply(&mut hold, &mut get, latest, &put("a", b"held", 1)).0,
            Consolidated::Held
        );
        assert!(
            !hold.view().waits(&get),
            "CONTROL: a held reply waits for no call"
        );
        for key in ["x", "y", "z"] {
            assert_eq!(
                hold.view().queue(
                    &mut get,
                    &put(key, b"wait", 9),
                    LostBefore::Nothing,
                    &mut None
                ),
                Ok(())
            );
        }
        assert!(hold.view().waits(&get));
        assert_eq!(
            apply(&mut hold, &mut get, latest, &put("x", b"held", 1)).0,
            Consolidated::Held,
            "older than the one of its key that waits, and held none the less"
        );
        assert_eq!(hold.len(), 5);
        let lent = hold.view().lend_waiting(&mut get);
        assert_eq!(lent_keys(&lent), ["x"], "the first alone");
        for key in ["y", "z"] {
            assert!(hold.view().waits(&get));
            let next = hold.view().lend_waiting(&mut get);
            assert_eq!(lent_keys(&next), [key]);
            hold.give_chain_back(next);
        }
        assert!(!hold.view().waits(&get));
        assert!(hold.view().lend_waiting(&mut get).is_empty());
        assert_eq!(
            hold.view().queue(
                &mut get,
                &put("w", b"wait", 9),
                LostBefore::Nothing,
                &mut None
            ),
            Ok(())
        );
        // SAFETY: the hold was not reached since the lend by a reader of these rows.
        unsafe { lent.give_back() };
        assert_eq!(
            hold.len(),
            3,
            "the rows given back are free, the rest stand"
        );
        let whole = hold.lend_chain(&mut get);
        assert_eq!(
            lent_keys(&whole),
            ["w", "a", "x"],
            "what waits, then what is held"
        );
        hold.give_chain_back(whole);
        assert!(hold.is_empty());
    }

    /// A token told is known again as its node tells it over another face: by its key, its node and
    /// its id, or by the first two where either answer names no id, and never as told over the same
    /// face; the row is handed as no reply. Turned red by a row that compares one of them less
    /// (`HeldReply::tells`), or is read as a reply held (`Kept::whole`).
    #[cfg(feature = "liveliness-get")]
    #[test]
    fn a_token_told_is_known_again_over_another_face_alone() {
        let mut hold = Hold::default();
        let mut get = HeldChain::default();
        let of = |node, id, at| TokenTold { node, id, at };
        let token = put("k", b"", 1);
        hold.view().keep_told(&mut get, &token, &of(b"one", 8, 1));
        for (key, told, known) in [
            ("k", of(b"one", 8, 2), true),
            ("k", of(b"one", 0, 2), true),
            ("k", of(b"one", 8, 1), false),
            ("k", of(b"one", 9, 2), false),
            ("k", of(b"two", 8, 2), false),
            ("l", of(b"one", 8, 2), false),
        ] {
            assert_eq!(hold.view().told(&get, key, &told), known, "{key} {told:?}");
        }
        hold.view().keep_told(&mut get, &token, &of(b"two", 0, 1));
        assert!(hold.view().told(&get, "k", &of(b"two", 7, 2)));
        assert!(!hold.view().waits(&get));
        assert_eq!(hold.len(), 2);
        let lent = hold.lend_chain(&mut get);
        assert_eq!(lent_keys(&lent), [""; 0]);
        hold.give_chain_back(lent);
        assert!(hold.is_empty());
    }

    /// The tokens told give their rows up to the replies that wait: as many wait as with none told, in
    /// the order they came, and a token given up is not known again. Turned red by a queue that takes
    /// no such row (`HeldView::take_told`).
    #[cfg(feature = "liveliness-get")]
    #[test]
    fn a_reply_that_waits_takes_the_row_of_a_token_told() {
        let mut hold = Hold::default();
        let mut get = HeldChain::default();
        let told = |at| TokenTold {
            node: b"one",
            id: 8,
            at,
        };
        for n in 0..HELD_ROWS {
            let key = std::format!("t/{n}");
            hold.view()
                .keep_told(&mut get, &put(&key, b"", 1), &told(1));
        }
        assert!(hold.view().told(&get, "t/0", &told(2)), "CONTROL: kept");
        let keys: Vec<_> = (0..HELD_ROWS).map(|n| std::format!("k/{n}")).collect();
        for key in &keys {
            let queued =
                hold.view()
                    .queue(&mut get, &put(key, b"w", 1), LostBefore::Nothing, &mut None);
            assert_eq!(queued, Ok(()), "{key}");
        }
        assert_eq!(
            hold.view().queue(
                &mut get,
                &put("k/late", b"w", 1),
                LostBefore::Nothing,
                &mut None
            ),
            Err(HoldRefused::Full),
            "CONTROL: every row waits"
        );
        assert!(!hold.view().told(&get, "t/0", &told(2)));
        let lent = hold.lend_chain(&mut get);
        assert_eq!(lent_keys(&lent), keys);
        hold.give_chain_back(lent);
    }

    /// A reply with no row left to wait in is refused, counted, and nothing of the get's is changed.
    /// Turned red by a queue that takes the row of another reply.
    #[test]
    fn a_reply_with_no_row_to_wait_in_is_refused() {
        let mut hold = Hold::default();
        let mut get = HeldChain::default();
        for n in 0..HELD_ROWS {
            assert_eq!(
                hold.view().queue(
                    &mut get,
                    &put(&std::format!("k/{n}"), b"w", 1),
                    LostBefore::Nothing,
                    &mut None
                ),
                Ok(())
            );
        }
        assert_eq!(
            hold.view().queue(
                &mut get,
                &put("k/late", b"w", 1),
                LostBefore::Nothing,
                &mut None
            ),
            Err(HoldRefused::Full)
        );
        let lent = hold.lend_chain(&mut get);
        let keys = lent_keys(&lent);
        assert_eq!(keys.len(), HELD_ROWS);
        assert_eq!(
            (keys[0].as_str(), keys[HELD_ROWS - 1].clone()),
            ("k/0", std::format!("k/{}", HELD_ROWS - 1))
        );
        hold.give_chain_back(lent);
    }

    /// A place taken for a reply not read yet is kept for it though the hold fills meanwhile, one
    /// longer than a row among them where the build keeps those apart, and the reply waits in it; a full
    /// hold gives none, and one let go of is a row again. Turned red by a queue that looks for a row
    /// beside the place it is handed (`HeldView::queue`), or a place that leaves its row free.
    #[test]
    fn a_place_taken_for_a_reply_is_kept_for_it() {
        let mut hold = Hold::default();
        let mut get = HeldChain::default();
        let place = hold.view().take_place(1).expect("an empty hold");
        for n in 1..HELD_ROWS {
            assert_eq!(
                hold.view().queue(
                    &mut get,
                    &put(&std::format!("k/{n}"), b"w", 1),
                    LostBefore::Nothing,
                    &mut None
                ),
                Ok(())
            );
        }
        assert!(
            hold.view().take_place(1).is_none(),
            "CONTROL: the hold is full"
        );
        let mut placed = Some(place);
        assert_eq!(
            hold.view().queue(
                &mut get,
                &put("k/late", b"w", 1),
                LostBefore::Nothing,
                &mut placed
            ),
            Ok(())
        );
        assert!(placed.is_none(), "kept in");
        let lent = hold.lend_chain(&mut get);
        let keys = lent_keys(&lent);
        assert_eq!(keys.len(), HELD_ROWS);
        assert_eq!(keys.last().map(|key| key.as_str()), Some("k/late"));
        hold.give_chain_back(lent);
        let mut taken: Vec<_> = (0..HELD_ROWS)
            .map(|_| hold.view().take_place(1).expect("a row given back"))
            .collect();
        assert!(hold.view().take_place(1).is_none());
        hold.view().let_go_place(taken.pop().expect("a place"));
        let again = hold.view().take_place(1).expect("the row let go of");
        hold.view().let_go_place(again);
        for place in taken {
            hold.view().let_go_place(place);
        }
    }

    /// A row reads back the key it was filled with, and a fill refused part way leaves the row
    /// with the new key whole or with none, never the part of one. Turned red by a fill that leaves
    /// the earlier key's length in place while the new key's bytes are written.
    #[test]
    fn a_refused_fill_leaves_the_row_no_key() {
        let mut row = HeldReply::<Static>::empty();
        assert_eq!(row.fill(&put("a", b"x", 1), Kept::Latest), Ok(()));
        assert_eq!(row.key(), "a");
        let big = std::vec![0u8; HOLD_ROW_BYTES];
        let too_large = stated("bb", ReplyKind::Put, &big, Some(1));
        assert_eq!(
            row.fill(&too_large, Kept::Latest),
            Err(HoldRefused::TooLarge)
        );
        assert_eq!(
            row.key(),
            "bb",
            "the payload was refused, its key held whole"
        );
        let long = std::string::String::from_utf8(std::vec![b'k'; HOLD_ROW_BYTES + 1]).unwrap();
        assert_eq!(
            row.fill(&put(&long, b"x", 1), Kept::Latest),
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
