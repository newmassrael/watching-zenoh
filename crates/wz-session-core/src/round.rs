// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The session's round of deliveries: what the session hands its callbacks under its lock, held
//! until the lock is let go and handed to them after it (decision D8), with nothing built on the
//! heap between a record's arrival and its callbacks (`docs/c-abi-no-heap-pools.md`, section 4.10).
//!
//! # One table
//!
//! A round is one table: the records the session's tables matched while the lock was held, each
//! with the calls it owes: a call of a subscriber's callback begun on its row's latch, which the
//! row's table keeps where it lies until the call ends (`docs/c-abi-architecture.md`, P11), and a
//! copy of any other callback, as zenoh-pico copies its subscriptions' callbacks out of its
//! session mutex before it calls them. A record's parts are read where they
//! lie when they lie in the datagram a link lends the step (UDP, a stream), or in a message
//! rejoined from its fragments whose buffer the round keeps until it is emptied
//! ([`Round::end_rejoined`]), so a sample of either is never copied; a key the session resolved
//! from an alias lies in a frame of the dispatch, and is written into the table's keys. The round
//! keeps no area to copy any other part into: a record with a part that lies nowhere the round
//! reads it is refused and counted ([`RoundCounts::unplaced`]). A sample one fan-out hands to
//! many subscribers is read and written once, at its first row: each later row's call joins the
//! ones the record owes, or is refused as the first was.
//!
//! The session writes the table under its lock while it is empty or filling; the lock's release
//! seals it ([`Round::seal`]); one delivery takes it, hands every record to its callbacks in
//! order with nothing of the session held, and empties it. The state word orders the two sides:
//! the seal is a release the delivery's take acquires, and the delivery's emptying is a release
//! the session's next write acquires.
//!
//! # Backpressure (decision Q4)
//!
//! The session is handed no record of a link while the table has not the room one record can take
//! ([`ReadRoom`], and the gate an engine puts on each of its links): what the peer sends meanwhile waits in the link, and the
//! transport's flow control carries the wait back to the sender. Nor is a link read again while a
//! record lies in the datagram it lent, which its next receive may overwrite. The room is the
//! larger of a batch and a rejoined message, with the most a sample adds to the record it came
//! in: its key resolved from an alias, its timestamp's clock id and the subscribers' share; and
//! an entry, and a callback for each subscriber. What finds no room is counted
//! ([`RoundCounts`]): apart when its congestion control holds its sender, which a record the gate
//! let through never does (a debug build stops there).
//!
//! [`Round::end_rejoined`]: crate::round::Round::end_rejoined
//! [`RoundCounts::unplaced`]: crate::round::RoundCounts::unplaced
//! [`Round::seal`]: crate::round::Round::seal
//! [`ReadRoom`]: crate::round::ReadRoom
//! [`RoundCounts`]: crate::round::RoundCounts

use core::cell::{OnceCell, UnsafeCell};
use core::convert::Infallible;
use core::marker::PhantomData;
use core::mem::MaybeUninit;
use core::ptr::{self, addr_of_mut, NonNull};
use core::sync::atomic::{AtomicBool, Ordering};
// The split `hlc` and `session_actions` use: the host profile has the native atomics, the
// `no_std` profile gets the critical-section ones for the cores that have none.
#[cfg(not(feature = "no_std"))]
use core::sync::atomic::{AtomicU64, AtomicU8, AtomicUsize};
#[cfg(feature = "no_std")]
use portable_atomic::{AtomicU64, AtomicU8, AtomicUsize};

use crate::bounded::{
    Arena, BoundedVec, CapacityFull, LendRefused, Lent, OnUse, Static, Storage, Taken, ZeroEmpty,
};
use crate::byte_cells::{ByteBuf, KeptBytes};
use crate::caps;
use crate::declare::liveliness_sample::{LivelinessSample, LivelinessSampleKind};
use crate::key_arena::{KeyRef, KeySpace, KeysLocked};
use crate::placed::Placed;
use crate::plane_lock::LockFamily;
use crate::qos::CongestionControl;
use crate::query_sink::QueryView;
use crate::reliability::Reliability;
use crate::reply_sink::{ReplyKind, ReplyView};
use crate::row_callback::ThreadForm;
use crate::sample::{EncodingHint, QosLevel, SampleKind, SourceInfo};
use crate::session_tables::Presence;
use crate::session_zid::ZID_MAX;
use crate::sink::{SampleRef, SampleView};

/// A call a record of the round owes, begun on a row of the session's tables under its lock and
/// ended once, with no lock held, after the record was handed to it or refused.
pub trait RoundCall: Sized {
    /// End the call: `true` when it was the last call of a row undeclared while it ran, which
    /// the session's walk of its tables then lets go of.
    fn end(self) -> bool;
}

/// A call of a subscriber's callback, which a sample is handed to.
pub trait SampleCall: RoundCall {
    /// Hand `sample` to the row's callback.
    fn hand(&self, sample: &SampleRef<'_>);
}

/// A call of a liveliness subscriber's callback, which a token's appearance or retraction is
/// handed to.
pub trait TokenCall: RoundCall {
    /// Whether `other` is a call of the same row.
    fn same_row(&self, other: &Self) -> bool;

    /// Hand `sample` to the row's callback.
    fn hand(&self, sample: LivelinessSample<'_>);
}

/// A call of a get's callback, begun on the get's row as a reply was let through to it, which the
/// reply is handed to.
pub trait ReplyCall: RoundCall {
    /// Hand `reply` to the get's callback.
    fn hand(&self, reply: &dyn ReplyView);
}

/// What a declaration watch is told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeclEventKind {
    /// A peer declared an entity.
    Declared,
    /// A peer retracted the entity it had declared.
    Undeclared,
    /// A peer has sent every declaration it held when its link came up.
    Synced,
    /// The watch was owed events the round had no room for.
    Lost,
}

/// One event a declaration watch is handed ([`WatchCall::hand`]); what it borrows lives for the
/// call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeclEvent<'a> {
    /// What it tells.
    pub kind: DeclEventKind,
    /// The id of the declaration, for a declaration and a retraction; how many events were lost,
    /// for a loss.
    pub id: u64,
    /// The key of a declaration; empty for the others.
    pub keyexpr: &'a str,
    /// The zenoh id of the peer it came from, as its link's handshake gave it, when it names one.
    pub peer: Option<&'a [u8]>,
}

/// A call of a declaration watch's sink, which what the peers declare and retract is handed to.
pub trait WatchCall: RoundCall {
    /// Whether `other` is a call of the same watch.
    fn same_row(&self, other: &Self) -> bool;

    /// Hand `event` to the watch's sink.
    fn hand(&self, event: DeclEvent<'_>);
}

/// What a round is made of in an engine's own types: the calls its records owe, as the rows of
/// the engine's tables begin them, and which kinds of record its build keeps. A kind of row the
/// build keeps none of has the call [`Infallible`], of which none is ever made, and its record
/// kind [`Absent`](crate::session_tables::Absent), so a record of it takes no room in the round's
/// rows and every arm that reads one is left out of the build. This crate's features are unified
/// across the workspace and the engine's are not, so the kinds follow the engine's build through
/// these types and not a feature of this crate.
pub trait RoundCalls: 'static {
    /// A call of a subscriber's callback.
    type Subscriber: SampleCall;
    /// A call of a liveliness subscriber's callback.
    type Liveliness: TokenCall;
    /// A call of a queryable's callback.
    type Queryable: RoundCall;
    /// A call of a declaration watch's sink.
    type Watch: WatchCall;
    /// A call of a get's callback.
    type Get: ReplyCall;
    /// Whether the round holds tokens' appearances and retractions.
    type Tokens: Presence;
    /// Whether the round holds replies to the session's gets.
    type Replies: Presence;
    /// Whether the round holds queries for the session's queryables.
    type Queries: Presence;
    /// Whether the round holds what the peers declare and retract, for the declaration watches.
    type Watches: Presence;
    /// Whether the session's own put is handed the calls of the subscribers it reaches
    /// ([`Round::capture`]).
    type Capture: Presence;
    /// Whether the round reads the datagrams of a group, whose receive buffer it may keep
    /// ([`Round::keep_rx`]).
    type Group: Presence;
    /// The locks the round keeps what answers its queries under.
    type Locks: LockFamily;
    /// What the round counts of what it hands out.
    type Tally: RoundTally;
    /// Whether the calls the round owes may run on another thread than the one that holds the
    /// session's tables, and so the latch the rows count them on and where the round keeps its
    /// records ([`RecordForm`]).
    type Form: RecordForm;
    /// The policy of storage the round's tables and the planes' plain tables are of: the lent
    /// policy where the session's open lends or places their rows, and the on-use policy where each
    /// takes its rows at its first value
    /// ([`Taken::AtFirstUse`](crate::bounded::Taken::AtFirstUse)).
    type TablePolicy: Storage;
}

/// The records a round of one thread holds at once: the most one message makes, a token's
/// appearance or retraction held for the liveliness subscribers and, as a record of its own, for
/// the declaration watches. Such a round takes no further message while it holds one
/// ([`Round::has_room`]), and the sources that write records unasked write one a round.
pub const ONE_THREAD_RECORDS: usize = 2;

/// Where a round keeps its records, by how its calls stand to its threads ([`ThreadForm`]). A
/// round whose calls may run on another thread takes the records of many messages before a
/// delivery hands them out, as many as the session's `DELIVERY_LANE_EVENTS`, in rows its arena
/// lends. A round of one thread is handed out after each message, so it keeps the records of one
/// ([`ONE_THREAD_RECORDS`]) in itself and its arena lends it none.
pub trait RecordForm: ThreadForm {
    /// The records of a round of this form, each a `T`: a table of the policy `P` where the form
    /// keeps them in rows of the session's, and the round's own where it keeps them in itself.
    type Records<T, P: Storage>: RecordRows<T>;

    /// Whether the session's arena lends the records' rows ([`RoundRows::RECORD_BYTES`]).
    const LENT: bool;

    /// How many of the session's longest keys the keys of a round of this form hold
    /// ([`RoundRowCounts::key_bytes`]).
    const KEYS: usize;

    /// The records of a round of `rows` records, lent from `arena` where the form lends them.
    ///
    /// # Errors
    /// Refused past the build's bound of the table or past what the arena has left.
    fn records<T>(arena: &mut Arena, rows: usize) -> Result<Self::Records<T, Lent>, LendRefused>;

    /// The records of a round of `rows` records, at most the build's bound, that take their rows at
    /// the round's first record where the form keeps them in rows of the session's
    /// ([`RoundRows::counted`]).
    fn counted<T>(rows: usize) -> Self::Records<T, OnUse>;

    /// The rows a region the build lays out keeps the records of a round of this form in
    /// ([`RoundRowPlaces`]): the build's bound of them where an arena would lend them, none where
    /// the round keeps them in itself.
    type RecordPlaces<T>: ZeroEmpty;

    /// The bytes such a region keeps the keys of a round of this form in: as many of the build's
    /// longest keys as the form holds ([`Self::KEYS`]).
    type KeyPlaces: ZeroEmpty;

    /// The records of a round of `rows` records over `places`, at most the rows there.
    ///
    /// # Safety
    /// `places` is aligned and valid for reads and writes, holds no value, and is reached by
    /// nothing but the records handed back for as long as they live.
    unsafe fn records_in<T>(
        places: NonNull<Self::RecordPlaces<T>>,
        rows: usize,
    ) -> Self::Records<T, Lent>;

    /// The keys of a round of `bytes` bytes of them over `places`, at most the bytes there.
    ///
    /// # Safety
    /// As [`Self::records_in`]'s, for `places`.
    unsafe fn keys_in(places: NonNull<Self::KeyPlaces>, bytes: usize) -> RoundKeys;
}

/// The table a round writes its records' keys in: the bytes of as many of the build's longest
/// keys as the form that holds the most of them keeps.
pub type RoundKeys = BoundedVec<u8, { key_bytes::<{ caps::MAX_KEYEXPR_BYTES }>() }, Lent>;

/// The records of a round, in the order they were written.
pub trait RecordRows<T>: Default + core::ops::Deref<Target = [T]> + core::ops::DerefMut {
    /// Hold `value` after the others.
    ///
    /// # Errors
    /// The value, handed back, when every row holds one.
    fn push(&mut self, value: T) -> Result<(), CapacityFull<T>>;

    /// How many more records the rows take.
    fn free_slots(&self) -> usize;

    /// Whether the next record is taken, its row made now where the rows are taken at the first
    /// record ([`BoundedVec::make_room`]).
    fn make_room(&mut self) -> bool;

    /// Hold no record.
    fn clear(&mut self);
}

impl<T, const N: usize, P: Storage> RecordRows<T> for BoundedVec<T, N, P> {
    fn push(&mut self, value: T) -> Result<(), CapacityFull<T>> {
        BoundedVec::push(self, value)
    }

    fn free_slots(&self) -> usize {
        BoundedVec::free_slots(self)
    }

    fn make_room(&mut self) -> bool {
        BoundedVec::make_room(self)
    }

    fn clear(&mut self) {
        BoundedVec::clear(self);
    }
}

impl RecordForm for crate::row_callback::Threads {
    type Records<T, P: Storage> = BoundedVec<T, { caps::DELIVERY_LANE_EVENTS }, P>;

    const LENT: bool = true;

    // The round takes a message while its keys have room for the longest after the keys of the
    // messages before it ([`Round::has_room`]), so two let it take more than one.
    const KEYS: usize = 2;

    fn records<T>(arena: &mut Arena, rows: usize) -> Result<Self::Records<T, Lent>, LendRefused> {
        arena.lend(rows)
    }

    fn counted<T>(rows: usize) -> Self::Records<T, OnUse> {
        BoundedVec::counted(rows)
    }

    type RecordPlaces<T> = [MaybeUninit<T>; caps::DELIVERY_LANE_EVENTS];

    type KeyPlaces = [MaybeUninit<u8>; key_bytes::<{ caps::MAX_KEYEXPR_BYTES }>()];

    unsafe fn records_in<T>(
        places: NonNull<Self::RecordPlaces<T>>,
        rows: usize,
    ) -> Self::Records<T, Lent> {
        // SAFETY: the caller's contract.
        unsafe { BoundedVec::placed_over(places, rows) }
    }

    unsafe fn keys_in(places: NonNull<Self::KeyPlaces>, bytes: usize) -> RoundKeys {
        // SAFETY: the caller's contract.
        unsafe { BoundedVec::placed_over(places, bytes) }
    }
}

impl RecordForm for crate::row_callback::OneThread {
    type Records<T, P: Storage> = BoundedVec<T, ONE_THREAD_RECORDS, Static>;

    const LENT: bool = false;

    // The round takes one message, whose records share its key, and the sources that write
    // records unasked key one of them a round.
    const KEYS: usize = 1;

    fn records<T>(_arena: &mut Arena, _rows: usize) -> Result<Self::Records<T, Lent>, LendRefused> {
        Ok(BoundedVec::new_static())
    }

    fn counted<T>(_rows: usize) -> Self::Records<T, OnUse> {
        BoundedVec::new_static()
    }

    type RecordPlaces<T> = ();

    type KeyPlaces = [MaybeUninit<u8>; caps::MAX_KEYEXPR_BYTES];

    unsafe fn records_in<T>(
        _places: NonNull<Self::RecordPlaces<T>>,
        _rows: usize,
    ) -> Self::Records<T, Lent> {
        BoundedVec::new_static()
    }

    unsafe fn keys_in(places: NonNull<Self::KeyPlaces>, bytes: usize) -> RoundKeys {
        // SAFETY: the caller's contract.
        unsafe { BoundedVec::placed_over(places, bytes) }
    }
}

/// What the session's planes are made of in an engine's own types beyond what its round owes:
/// whether the session's own queryables answer its gets, and the locks the planes keep their state
/// and their queues under. The query plane ([`crate::query_plane`]) reads them.
pub trait PlaneCalls: RoundCalls {
    /// Whether the session's own queryables answer a get of the session on the thread that holds
    /// the session's lock: the query plane notes the calls the get begins.
    type LocalAnswers: Presence;
    /// The locks of the planes' state and of the queues every delivery looks at
    /// ([`Queued`](crate::plane_lock::Queued)).
    type Queues: LockFamily;
}

/// What a round counts of the rounds it hands out, for an engine that reads it: `()` counts
/// nothing, and the count is not even made.
pub trait RoundTally: Default + Send + Sync {
    /// A round was handed out: `count` says how many samples it held and how many of those were
    /// read where they lie, asked only by a tally that keeps them.
    fn handed(&self, count: impl FnOnce() -> (usize, usize));
}

impl RoundTally for () {
    fn handed(&self, _count: impl FnOnce() -> (usize, usize)) {}
}

impl RoundCall for Infallible {
    fn end(self) -> bool {
        match self {}
    }
}

impl SampleCall for Infallible {
    fn hand(&self, _sample: &SampleRef<'_>) {
        match *self {}
    }
}

impl TokenCall for Infallible {
    fn same_row(&self, _other: &Self) -> bool {
        match *self {}
    }

    fn hand(&self, _sample: LivelinessSample<'_>) {
        match *self {}
    }
}

impl ReplyCall for Infallible {
    fn hand(&self, _reply: &dyn ReplyView) {
        match *self {}
    }
}

impl WatchCall for Infallible {
    fn same_row(&self, _other: &Self) -> bool {
        match *self {}
    }

    fn hand(&self, _event: DeclEvent<'_>) {
        match *self {}
    }
}

/// What one record a session is handed can take of its round at most: the room the round is asked
/// for before each record, by the gate an engine puts on each of its links, so that what a record hands it always finds room.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReadRoom {
    /// The callbacks it owes: one for each subscriber it reaches; and an entry, which every record
    /// takes one of at most. A record asks for no bytes: its parts lie where the round reads them.
    pub callbacks: usize,
}

/// The words a gate reads, before each record after the first, whether the round takes another
/// record it lets through ([`Round::room_words`]): the round's state, which the round writes as
/// each record is written or refused and as it is sealed and handed out, and the sources that owe
/// it records ([`Round::owe`]). Read with no lock, so a read of a datagram asks no table.
#[derive(Clone, Copy)]
pub struct RoomWords<'r> {
    state: &'r AtomicU8,
    owes: &'r AtomicU8,
}

impl RoomWords<'_> {
    /// Whether the round takes another record a gate lets through: empty, or filling with the room
    /// of one, and nothing owed.
    #[inline]
    pub fn takes(self) -> bool {
        self.owes.load(Ordering::Acquire) == 0
            && matches!(self.state.load(Ordering::Acquire), EMPTY | FILLING)
    }
}

/// Whether a sample sent with `reliability` and `qos` holds its sender: sent reliably, with
/// `block` or `block-first`. A sample that states no QoS has zenoh's default, `drop`.
fn holds_its_sender(reliability: Reliability, qos: Option<QosLevel>) -> bool {
    reliability == Reliability::Reliable
        && qos.is_some_and(|qos| qos.congestion() != CongestionControl::Drop)
}

/// A source of records the gate does not hold back, which tells the round while it owes records
/// the round had no room for ([`Round::owe`]). Each is told apart, so one that no longer owes
/// leaves the links held while another still does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owing {
    /// The tokens of a lost link still to be retracted.
    Retractions = 1,
    /// A declaration watch's catch-up, which a round of one thread takes a record at a time.
    CatchUp = 2,
}

/// What a round did not hand a callback, by why.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RoundCounts {
    /// Samples whose congestion control lets them be dropped (sent best effort, or with `drop`)
    /// that found no room.
    pub dropped: u64,
    /// Records whose congestion control holds their sender that found no room all the same:
    /// what was offered past the room the gate asked for (a token or a reply is one).
    pub held_over: u64,
    /// Of the records above, those refused for a part that lies nowhere the round reads it, as the
    /// round keeps no area to copy it into: a datagram its transport does not lend, or a key the
    /// round's keys have no room for; and, where the round's tables take their rows at its first
    /// record, those whose rows the allocator refused.
    pub unplaced: u64,
}

/// Where a part of a record lies.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    /// In the datagram a link lent the step the record was written in.
    Datagram,
    /// In the rejoined message the round keeps ([`Round::end_rejoined`]).
    Rejoined,
    /// In the session's key arena, in a block the record holds from when it is written
    /// ([`Table::hold_key`]) until the lock holder clears the table ([`Table::clear`]).
    Held,
    /// In the session's key arena, in a block a record written before holds.
    Shared,
    /// In the table's keys.
    Key,
}

/// A part of a record: where it lies, from the first byte of its place, and how long it is.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Span {
    at: u32,
    len: u32,
    place: Place,
}

impl Span {
    /// An empty part, which lies anywhere.
    const EMPTY: Self = Self {
        at: 0,
        len: 0,
        place: Place::Key,
    };

    /// The span as a record that reads a block another record holds sees it: it holds none of
    /// its own.
    fn shared(self) -> Self {
        match self.place {
            Place::Held => Self {
                place: Place::Shared,
                ..self
            },
            _ => self,
        }
    }

    /// Where `part` lies in the region `lending` names; `None` when it lies elsewhere.
    fn lent(part: &[u8], lending: Lending) -> Option<Self> {
        let (start, length) = lending.at;
        if part.is_empty() {
            return Some(Self::EMPTY);
        }
        let at = (part.as_ptr() as usize).checked_sub(start as usize)?;
        if part.len() > length.checked_sub(at)? {
            return None;
        }
        Some(Self {
            at: u32::try_from(at).ok()?,
            len: u32::try_from(part.len()).ok()?,
            place: lending.place,
        })
    }
}

/// A region a link or the reassembly lends the step, whose parts the table may read where they
/// lie: its first byte and its length, and which of the table's lent places it is.
#[derive(Clone, Copy)]
struct Lending {
    at: (*const u8, usize),
    place: Place,
}

/// Whether `a` and `b` are the same bytes: the same place, or equal.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && (ptr::eq(a.as_ptr(), b.as_ptr()) || a == b)
}

/// A sample as a record of the round holds it: what it is besides its bytes, and where its key and
/// its payload lie.
#[derive(Clone, Copy)]
struct Head {
    kind: SampleKind,
    reliability: Reliability,
    qos: Option<QosLevel>,
    key: Span,
    payload: Span,
}

/// What a sample carries beyond its key and its payload, held only when it carries any of it.
#[derive(Clone)]
struct Rest {
    attachment: Option<Span>,
    /// The packed id, and where the schema lies when there is one.
    encoding: Option<(u32, Option<Span>)>,
    /// The time word, and where the id prefix lies.
    timestamp: Option<(Word, Span)>,
    source_info: Option<SourceInfo>,
}

/// A 64-bit value a record holds at the alignment of a byte, so that the record keeps the
/// alignment of its spans and pads nothing before the value.
#[derive(Clone, Copy)]
struct Word([u8; 8]);

impl Word {
    const fn of(value: u64) -> Self {
        Self(value.to_ne_bytes())
    }

    const fn get(self) -> u64 {
        u64::from_ne_bytes(self.0)
    }
}

/// A reply as a record of the round holds it: what it is besides its bytes, and where its parts
/// lie.
struct HeldReply {
    rid: crate::wire_id::RequestId,
    kind: ReplyKind,
    qos: Option<QosLevel>,
    key: Span,
    payload: Span,
    attachment: Option<Span>,
    encoding: Option<(u32, Option<Span>)>,
    timestamp: Option<(Word, Span)>,
    source_info: Option<SourceInfo>,
    responder: Option<(Span, u32)>,
}

/// What a record of the round is. A kind the round's build keeps none of is a variant of no value
/// and no size ([`Presence::Record`]).
enum Held<C: RoundCalls> {
    /// A sample, for the callbacks of the subscribers it matched.
    Sample { head: Head, rest: Option<Rest> },
    /// A token's appearance or retraction, for the callbacks of the liveliness subscribers it
    /// matched.
    Liveliness(<C::Tokens as Presence>::Record<HeldToken>),
    /// A reply, for the callback of the get it was let through to.
    Reply(<C::Replies as Presence>::Record<HeldReply>),
    /// A query, for the callbacks of the queryables it reached.
    Query(<C::Queries as Presence>::Record<HeldQuery>),
    /// What a peer declared or retracted, for the sinks of the declaration watches it reached.
    DeclWatch(<C::Watches as Presence>::Record<HeldWatch>),
}

/// What a peer declared or retracted as a record of the round holds it: where the key of a
/// declaration lies, and the peer it came from.
struct HeldWatch {
    kind: DeclEventKind,
    id: Word,
    key: Span,
    peer: PeerZid,
}

/// The zenoh id of the peer an event came from, in bytes of the record: no link lends it.
#[derive(Clone, Copy, PartialEq, Eq)]
struct PeerZid {
    bytes: [u8; ZID_MAX],
    /// How many of `bytes` it is; none at all names no peer.
    len: u8,
}

impl PeerZid {
    /// `peer` held; `None` for bytes longer than a zenoh id, which no handshake gives.
    fn of(peer: Option<&[u8]>) -> Option<Self> {
        let mut held = Self {
            bytes: [0; ZID_MAX],
            len: 0,
        };
        if let Some(peer) = peer {
            held.bytes.get_mut(..peer.len())?.copy_from_slice(peer);
            held.len = u8::try_from(peer.len()).ok()?;
        }
        Some(held)
    }

    /// The peer, when one is named.
    fn peer(&self) -> Option<&[u8]> {
        self.bytes
            .get(..usize::from(self.len))
            .filter(|zid| !zid.is_empty())
    }
}

/// A token's appearance or retraction as a record of the round holds it: where its key lies.
struct HeldToken {
    kind: LivelinessSampleKind,
    key: Span,
    token_id: Word,
}

/// A query as a record of the round holds it: what it is besides its bytes, where its parts lie,
/// and the generation of the link it came in on, which its answers go out on.
struct HeldQuery {
    rid: crate::wire_id::RequestId,
    qos: QosLevel,
    generation: Word,
    key: Span,
    parameters: Option<Span>,
    payload: Option<Span>,
    attachment: Option<Span>,
    encoding: Option<(u32, Option<Span>)>,
    source_info: Option<SourceInfo>,
}

/// A record of the round: what it is, and the callbacks it owes, `owed` of them from `first` on.
/// Both count callbacks of a table of at most `DELIVERY_LANE_CALLBACKS`, which a `u32` holds.
struct Entry<C: RoundCalls> {
    what: Held<C>,
    first: u32,
    owed: u32,
}

const _: () = assert!(
    caps::DELIVERY_LANE_CALLBACKS <= u32::MAX as usize,
    "a record names its callbacks by a u32"
);

impl<C: RoundCalls> Entry<C> {
    /// A record of `what` owing one callback, the one at `first` of its table's.
    fn owing_one(what: Held<C>, first: usize) -> Self {
        Self {
            what,
            // Lossless: `first` is a length of the table of callbacks (asserted above).
            first: first as u32,
            owed: 1,
        }
    }

    /// Where the callbacks it owes lie in its table's.
    fn callbacks(&self) -> core::ops::Range<usize> {
        let first = self.first as usize;
        first..first.saturating_add(self.owed as usize)
    }
}

/// What the fan-out of a sample that runs now made of it at its first row, which each later row of
/// the fan-out follows without reading the sample again ([`Round::offer_sample`]).
#[derive(Clone, Copy)]
enum Fan {
    /// No fan-out's first row was offered to the table since it was emptied.
    None,
    /// The record the table holds last is the fan-out's sample: a later row owes a call of it,
    /// counted by the sample's congestion control (`holds_sender`) when no callback is left.
    Written { holds_sender: bool },
    /// The sample found no room, or a part of it found no place (`unplaced`): a later row is
    /// refused as the first was.
    Refused { holds_sender: bool, unplaced: bool },
}

/// A callback a record of the round owes: a call of a subscriber's callback begun on its row under
/// the session's lock and ended as the round is emptied ([`Released::settle`]), or another
/// callback copied out of the row that matched it and let go of, with no lock held, as the round is
/// emptied.
enum Owed<C: RoundCalls> {
    /// A subscriber's.
    Subscriber(C::Subscriber),
    /// A liveliness subscriber's.
    Liveliness(C::Liveliness),
    /// A get's: the call begun on its row as the reply was let through to it.
    Reply(C::Get),
    /// A queryable's: the call begun on its row as the query reached it.
    Query(C::Queryable),
    /// A declaration watch's: the call begun on its row as the event reached it.
    DeclWatch(C::Watch),
}

impl<C: RoundCalls> Owed<C> {
    /// The call, when it is of a subscriber's callback.
    fn subscriber(&self) -> Option<&C::Subscriber> {
        match self {
            Self::Subscriber(callback) => Some(callback),
            Self::Liveliness(_) | Self::Reply(_) | Self::Query(_) | Self::DeclWatch(_) => None,
        }
    }

    /// The call, when it is of a declaration watch's sink.
    fn watch(&self) -> Option<&C::Watch> {
        match self {
            Self::DeclWatch(call) => Some(call),
            _ => None,
        }
    }

    /// The call, when it is of a queryable's callback.
    fn query(&self) -> Option<&C::Queryable> {
        match self {
            Self::Query(call) => Some(call),
            _ => None,
        }
    }

    /// The call, when it is of a liveliness subscriber's callback.
    fn liveliness(&self) -> Option<&C::Liveliness> {
        match self {
            Self::Liveliness(callback) => Some(callback),
            _ => None,
        }
    }

    /// The call, when it is of a get's callback.
    fn reply(&self) -> Option<&C::Get> {
        match self {
            Self::Reply(call) => Some(call),
            _ => None,
        }
    }
}

/// The bytes of the keys the table writes, for a key of `KEY` bytes at most, in the form that holds
/// the most of them: a key the session resolved from an alias lies in a frame of the dispatch, gone
/// when the callbacks run.
const fn key_bytes<const KEY: usize>() -> usize {
    KEY.saturating_mul(<crate::row_callback::Threads as RecordForm>::KEYS)
}

/// How many rows of each table of a round its session's arena lends: its records
/// (`DELIVERY_LANE_EVENTS`), the callbacks they owe (`DELIVERY_LANE_CALLBACKS`) and its longest
/// key (`MAX_KEYEXPR_BYTES`), as many of which as the round's form names its keys hold.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RoundRowCounts {
    /// The records a round holds at once.
    pub records: usize,
    /// The callbacks those records owe together.
    pub callbacks: usize,
    /// The longest key a record names.
    pub longest_key: usize,
}

impl RoundRowCounts {
    /// The bytes of the keys a round of form `F` writes: as many of the longest as it holds at
    /// once ([`RecordForm::KEYS`]).
    pub const fn key_bytes<F: RecordForm>(&self) -> usize {
        self.longest_key.saturating_mul(F::KEYS)
    }
}

/// The tables of a round, of the policy its engine names ([`RoundCalls::TablePolicy`]): lent from
/// its session's arena ([`RoundRows::lent`]) or placed in its region ([`RoundRows::placed_in`]),
/// or counted, each taking its rows at the round's first record ([`RoundRows::counted`]).
pub struct RoundRows<C: RoundCalls> {
    records: <C::Form as RecordForm>::Records<Entry<C>, C::TablePolicy>,
    callbacks: BoundedVec<Owed<C>, { caps::DELIVERY_LANE_CALLBACKS }, C::TablePolicy>,
    keys: BoundedVec<u8, { key_bytes::<{ caps::MAX_KEYEXPR_BYTES }>() }, C::TablePolicy>,
    longest_key: usize,
}

impl<C: RoundCalls> RoundRows<C> {
    /// The bytes of the session's arena one record of a round takes: none where the round keeps
    /// its records in itself ([`RecordForm::LENT`]).
    pub const RECORD_BYTES: usize = if <C::Form as RecordForm>::LENT {
        core::mem::size_of::<Entry<C>>()
    } else {
        0
    };

    /// The bytes of one callback a record of a round owes.
    pub const CALLBACK_BYTES: usize = core::mem::size_of::<Owed<C>>();
}

impl<C: RoundCalls<TablePolicy = Lent>> RoundRows<C> {
    /// The tables of a round of `counts`, lent from `arena` in the order the plan counts them:
    /// the records, the callbacks, the keys. Refused past the build's bound of a table or past what
    /// the arena has left.
    pub fn lent(arena: &mut Arena, counts: RoundRowCounts) -> Result<Self, LendRefused> {
        const {
            // A record is aligned as its spans are: a field aligned wider pads every record of the
            // table.
            assert!(
                core::mem::align_of::<Entry<C>>() == core::mem::align_of::<Span>(),
                "a record holds nothing aligned wider than its spans"
            );
            assert!(
                <C::Form as RecordForm>::LENT || Round::<C>::MESSAGE_RECORDS <= ONE_THREAD_RECORDS,
                "a round of one thread keeps the records of one message"
            );
        }
        Ok(Self {
            records: <C::Form as RecordForm>::records(arena, counts.records)?,
            callbacks: arena.lend(counts.callbacks)?,
            keys: arena.lend(counts.key_bytes::<C::Form>())?,
            longest_key: counts.longest_key,
        })
    }

    /// The tables of a round of `counts` over the rows of a region the build lays out
    /// ([`RoundRowPlaces`]), each at most the build's bound there: what a session whose shape the
    /// build fixes keeps in place of [`Self::lent`]'s, lent from no arena.
    ///
    /// # Safety
    /// `at` points at rows, aligned, that hold no value, that nothing reaches but the tables handed
    /// back, and that neither move nor are given back while those tables, or the round they are
    /// moved into, live.
    pub unsafe fn placed_in(at: NonNull<RoundRowPlaces<C>>, counts: RoundRowCounts) -> Self {
        let at = at.as_ptr();
        // SAFETY: the caller's contract, for each field of the rows, each reached by one table:
        // a field of a value at a pointer that is not null is not null either.
        unsafe {
            Self {
                records: <C::Form as RecordForm>::records_in(
                    NonNull::new_unchecked(addr_of_mut!((*at).records)),
                    counts.records,
                ),
                callbacks: BoundedVec::placed_over(
                    NonNull::new_unchecked(addr_of_mut!((*at).callbacks)),
                    counts.callbacks,
                ),
                keys: <C::Form as RecordForm>::keys_in(
                    NonNull::new_unchecked(addr_of_mut!((*at).keys)),
                    counts.key_bytes::<C::Form>(),
                ),
                longest_key: counts.longest_key,
            }
        }
    }
}

impl<C: RoundCalls<TablePolicy = OnUse>> RoundRows<C> {
    /// The tables of a round of `counts` that take their rows at its first record, all of each
    /// table's count at once, and keep them: what a session whose tables take their memory on use
    /// keeps in place of [`Self::lent`]'s. A record whose rows the allocator refuses is refused as
    /// one with a part that found no place ([`RoundCounts::unplaced`]).
    pub fn counted(counts: RoundRowCounts) -> Self {
        const {
            // As `Self::lent` holds them, for the rows this form takes on use.
            assert!(
                core::mem::align_of::<Entry<C>>() == core::mem::align_of::<Span>(),
                "a record holds nothing aligned wider than its spans"
            );
            assert!(
                <C::Form as RecordForm>::LENT || Round::<C>::MESSAGE_RECORDS <= ONE_THREAD_RECORDS,
                "a round of one thread keeps the records of one message"
            );
        }
        Self {
            records: <C::Form as RecordForm>::counted(counts.records),
            callbacks: BoundedVec::counted(counts.callbacks),
            keys: BoundedVec::counted(counts.key_bytes::<C::Form>()),
            longest_key: counts.longest_key,
        }
    }
}

/// The rows of a round's tables where a region the build lays out keeps them, beside the round
/// instead of lent from an arena ([`RoundRows::placed_in`]): the build's bound of each table, as
/// the form keeps it ([`RecordForm::RecordPlaces`], [`RecordForm::KeyPlaces`]).
pub struct RoundRowPlaces<C: RoundCalls> {
    records: <C::Form as RecordForm>::RecordPlaces<Entry<C>>,
    callbacks: [MaybeUninit<Owed<C>>; caps::DELIVERY_LANE_CALLBACKS],
    keys: <C::Form as RecordForm>::KeyPlaces,
}

// SAFETY: the form's places are `ZeroEmpty` by the trait's bounds, and the callbacks' rows are
// `MaybeUninit`, which hold no value at any bytes.
unsafe impl<C: RoundCalls> ZeroEmpty for RoundRowPlaces<C> {}

/// The table holds nothing; the session may write it.
const EMPTY: u8 = 0;
/// The session writes it, and it takes the room of one more record a gate lets through
/// ([`Round::gate_reads`]).
const FILLING: u8 = 1;
/// The records wait for their callbacks; nothing joins them.
const SEALED: u8 = 2;
/// A delivery hands them to their callbacks.
const DELIVERING: u8 = 3;
/// The session writes it, and it has not the room of one more record a gate lets through: what
/// the gates read (`RoomWords`) without asking the table, which the session alone may read.
const FULL: u8 = 4;

/// What the round holds: its records, the callbacks they owe, in order, and where their parts lie.
struct Table<C: RoundCalls> {
    /// The datagram a record's part lies in, its first byte and its length: its link is held back
    /// from its next receive.
    datagram: Option<(*const u8, usize)>,
    /// The rejoined message a record's part lies in, whose buffer the round keeps until the table
    /// is emptied ([`Round::end_rejoined`]).
    rejoined: Option<(*const u8, usize)>,
    /// The session's key arena, whose blocks a record's key is read in when it holds one
    /// ([`Self::hold_key`]); none for a round that reads no key there.
    key_space: Option<KeySpace>,
    /// Whether a delivery handed the records out and ended their calls: what they hold is the lock
    /// holder's to let go of before the next record is written ([`Self::clear`]).
    spent: bool,
    /// The records, kept where the round's form keeps them ([`RecordForm`]): as many as the
    /// session's `DELIVERY_LANE_EVENTS`, rows of the round's policy, or those of one message.
    entries: <C::Form as RecordForm>::Records<Entry<C>, C::TablePolicy>,
    /// The callbacks the records owe at most, one for each subscriber each of them reaches: as
    /// many as the session's `DELIVERY_LANE_CALLBACKS`, rows of the round's policy.
    callbacks: BoundedVec<Owed<C>, { caps::DELIVERY_LANE_CALLBACKS }, C::TablePolicy>,
    /// The keys written, as many of the session's longest as the form holds
    /// ([`RecordForm::KEYS`]), bytes of the round's policy.
    keys: BoundedVec<u8, { key_bytes::<{ caps::MAX_KEYEXPR_BYTES }>() }, C::TablePolicy>,
    /// The session's longest key: the room a record's key may take of `keys`.
    longest_key: usize,
    /// The key written last, which the records on it that follow share.
    key: Option<Span>,
    /// What the fan-out that runs now made of its sample ([`Fan`]): what a later row of it follows.
    fan: Fan,
}

impl<C: RoundCalls> Table<C> {
    /// The part at `span`.
    fn bytes(&self, span: Span) -> &[u8] {
        let (at, len) = (span.at as usize, span.len as usize);
        if len == 0 {
            return &[];
        }
        let start = match span.place {
            Place::Key => return self.keys.get(at..at.saturating_add(len)).unwrap_or(&[]),
            Place::Held | Place::Shared => {
                let Some(space) = self.key_space.as_ref() else {
                    return &[];
                };
                // SAFETY: a record of the table holds the block from when it was written
                // (`Self::hold_key`) until the lock holder clears the table (`Self::clear`),
                // which it does only once a delivery has handed the records out.
                return unsafe { space.held_text(span.at, span.len) }.as_bytes();
            }
            Place::Datagram => self.datagram.map(|(start, _)| start),
            Place::Rejoined => self.rejoined.map(|(start, _)| start),
        };
        let Some(start) = start else {
            return &[];
        };
        // SAFETY: the part lies inside its place (`Span::lent`): the datagram, which its link leaves
        // where it lies while the table lends it (`Round::lends_a_datagram`); or the rejoined
        // message, whose buffer the round keeps and no chain is staged into until the table no
        // longer reads it (`Round::settle`).
        unsafe { core::slice::from_raw_parts(start.add(at), len) }
    }

    /// The text at `span`: a key, whose bytes were a `&str`'s.
    fn text(&self, span: Span) -> &str {
        // SAFETY: a key's bytes were a `&str`'s (`SampleView::keyexpr`, `ReplyView::keyexpr`,
        // `LivelinessSample::keyexpr`, `DeclEvent::keyexpr`), copied whole, so they are UTF-8.
        unsafe { core::str::from_utf8_unchecked(self.bytes(span)) }
    }

    /// Where `part` is read: where it lies in `lending`, the datagram a link lends the step or the
    /// rejoined message being dispatched, when it lies there and the table reads no other of that
    /// kind. `None` when it lies anywhere else: the round keeps no area to copy it into. Out of
    /// line: every offer places its parts through this one body.
    #[inline(never)]
    fn place(&mut self, part: &[u8], lending: Option<Lending>) -> Option<Span> {
        if part.is_empty() {
            return Some(Span::EMPTY);
        }
        self.lent(part, lending)
    }

    /// Where `part` lies in `lending`, when the table may read it there.
    fn lent(&mut self, part: &[u8], lending: Option<Lending>) -> Option<Span> {
        let lending = lending?;
        let region = match lending.place {
            Place::Rejoined => &mut self.rejoined,
            _ => &mut self.datagram,
        };
        if region.is_some_and(|lent| lent != lending.at) {
            return None;
        }
        let span = Span::lent(part, lending)?;
        if span.len > 0 {
            *region = Some(lending.at);
        }
        Some(span)
    }

    /// Whether a part lies in a region a link or the reassembly lent.
    fn lends(&self) -> bool {
        self.datagram.is_some() || self.rejoined.is_some()
    }

    /// Where `key` is read: where it lies in `lending`, where the table wrote it last when it is
    /// that key again, or after the keys written before it; `None` when the keys have no room. Out
    /// of line, as [`Self::place`] is.
    #[inline(never)]
    fn place_key(&mut self, key: &[u8], lending: Option<Lending>) -> Option<Span> {
        if let Some(span) = self.lent(key, lending) {
            return Some(span);
        }
        if let Some(span) = self.key {
            if self.bytes(span) == key {
                return Some(span.shared());
            }
        }
        let span = Span {
            at: u32::try_from(self.keys.len()).ok()?,
            len: u32::try_from(key.len()).ok()?,
            place: Place::Key,
        };
        self.keys.extend_from_slice(key).ok()?;
        self.key = Some(span);
        Some(span)
    }

    /// Where a key that is the whole text of `held`, a key of the session's key arena, is read: in
    /// its block, which the record written with it holds from then on ([`Self::hold_key`]), or
    /// which the record before holds when that one reads the same block. `None` when the table
    /// reads no key arena, `held` is not of it, or it is the empty key, which holds no block: the
    /// key is then placed as any other ([`Self::place_key`]).
    fn held_key(&self, held: &KeyRef) -> Option<Span> {
        let space = self.key_space?;
        if !held.is_of(&space) || held.as_str().is_empty() {
            return None;
        }
        let (at, len) = held.parts();
        let span = Span {
            at,
            len,
            place: Place::Held,
        };
        Some(match self.key {
            Some(last)
                if matches!(last.place, Place::Held | Place::Shared)
                    && (last.at, last.len) == (at, len) =>
            {
                span.shared()
            }
            _ => span,
        })
    }

    /// The record just written reads its key at `key` ([`Self::held_key`]): one more holder of
    /// `held`'s block when it is the first record to read it there, and the key the records after
    /// it may share.
    fn hold_key(&mut self, key: Span, held: &KeyRef) {
        match key.place {
            Place::Held => {
                // The count is the record's, handed back by `Self::clear`.
                let _ = held.hold_apart();
                self.key = Some(key);
            }
            Place::Shared => self.key = Some(key),
            _ => {}
        }
    }

    /// The parts of `sample` beyond its key and its payload placed for the table: none held when
    /// it carries none.
    fn place_parts(
        &mut self,
        sample: &SampleRef<'_>,
        lending: Option<Lending>,
    ) -> Option<Option<Rest>> {
        if sample.attachment.is_none()
            && sample.encoding.is_none()
            && sample.timestamp.is_none()
            && sample.source_info.is_none()
        {
            return Some(None);
        }
        let attachment = match sample.attachment {
            Some(part) => Some(self.place(part, lending)?),
            None => None,
        };
        let encoding = match sample.encoding {
            Some((id, Some(schema))) => Some((id, Some(self.place(schema, lending)?))),
            Some((id, None)) => Some((id, None)),
            None => None,
        };
        let timestamp = match sample.timestamp {
            Some((time, zid)) => Some((Word::of(time), self.place(zid, lending)?)),
            None => None,
        };
        Some(Some(Rest {
            attachment,
            encoding,
            timestamp,
            source_info: sample.source_info.cloned(),
        }))
    }

    /// The sample a record of `head` and `rest` holds, read where its parts lie: what each of its
    /// subscribers' callbacks is handed. It answers no hint: nothing is built on the heap for a
    /// record of the round.
    fn sample<'a>(&'a self, head: &Head, rest: Option<&'a Rest>) -> SampleRef<'a> {
        let mut sample = SampleRef::new(
            self.text(head.key),
            self.bytes(head.payload),
            head.kind,
            head.reliability,
        );
        sample.qos = head.qos;
        if let Some(rest) = rest {
            sample.attachment = rest.attachment.map(|span| self.bytes(span));
            sample.encoding = rest
                .encoding
                .map(|(id, schema)| (id, schema.map(|span| self.bytes(span))));
            sample.timestamp = rest
                .timestamp
                .map(|(time, zid)| (time.get(), self.bytes(zid)));
            sample.source_info = rest.source_info.as_ref();
        }
        sample
    }

    /// The callbacks `entry` owes.
    fn owed(&self, entry: &Entry<C>) -> &[Owed<C>] {
        self.callbacks.get(entry.callbacks()).unwrap_or(&[])
    }

    /// End every call the records owe, each into `released`, as a delivery does with no lock of
    /// the session held. What the records hold besides is let go of by the lock holder before it
    /// writes the next record ([`Self::clear`]): a key of the session's key arena is let go of
    /// under that lock alone.
    fn end_calls(&mut self, released: &Released<C>) {
        while let Some(owed) = self.callbacks.pop() {
            released.settle(owed);
        }
        self.spent = true;
    }

    /// Hold nothing, for the next round: the count each record holds of a block of the session's
    /// key arena handed back, and every row and part let go of. The
    /// lock holder's, once the calls are ended ([`Self::end_calls`]).
    ///
    /// # Safety
    /// The caller holds the session's lock, which guards the key arena the table reads its keys in
    /// (`Round::reads_keys_in`), or holds that arena alone, the session being let go of.
    unsafe fn clear(&mut self) {
        if let Some(space) = self.key_space {
            // SAFETY: the caller's contract, for the rest of this call.
            let locked = unsafe { KeysLocked::vouched(&space) };
            for entry in self.entries.iter() {
                let key = match &entry.what {
                    Held::Sample { head, .. } => head.key,
                    Held::Liveliness(token) => {
                        <C::Tokens as Presence>::read::<HeldToken>(token).key
                    }
                    Held::Reply(reply) => <C::Replies as Presence>::read::<HeldReply>(reply).key,
                    Held::Query(query) => <C::Queries as Presence>::read::<HeldQuery>(query).key,
                    Held::DeclWatch(watch) => {
                        <C::Watches as Presence>::read::<HeldWatch>(watch).key
                    }
                };
                if key.place == Place::Held {
                    // SAFETY: the record took one count of the block when it was written
                    // (`Self::hold_key`), handed back here once, under the lock.
                    drop(unsafe { locked.adopt(key.at, key.len) });
                }
            }
        }
        self.entries.clear();
        self.keys.clear();
        self.key = None;
        self.fan = Fan::None;
        self.datagram = None;
        self.rejoined = None;
        self.spent = false;
    }
}

/// The calls of the subscribers a put of the session's own reaches, in the order the session's
/// table reached them, each begun on its row ([`Round::captured`]).
///
/// A fixed array the put takes out of the round whole and holds in its own frame while it hands
/// the calls out with no lock held, so it takes no heap after the open; its cost is stack. One is
/// `MAX_SUBSCRIPTIONS` calls of a row's address each (8 bytes on a 64-bit target, 4 on a 32-bit
/// one) and a length: at the build's default of 100 subscribers, 808 bytes on a 64-bit target and
/// 404 on a 32-bit one. A subscriber's callback that puts on
/// its own session from inside the call holds a second one in a frame above the first, and so
/// on, as zenoh-pico's put re-enters its subscribers at any depth: the session bounds no such
/// nesting, so its depth, and the stack it takes, are the program's, each level these bytes
/// beside the callback's own frame. Shared rows of the arena would hand a nested put's calls to
/// the round when they overflow, which reorders the calls zenoh-pico makes inline, so the frame
/// keeps its own.
pub type Captured<C> =
    BoundedVec<<C as RoundCalls>::Subscriber, { caps::MAX_SUBSCRIPTIONS }, Static>;

/// What answers a query the round hands a queryable: the engine, which builds the responder the
/// query's replies go out through on the link it came in on, and lets go of its Final's hold once
/// the callback returned.
pub trait AnswersQueries<C: RoundCalls> {
    /// Hand `query`, which arrived on the link of `generation`, to the callback `call` was
    /// begun for, and send what it answers. The call is ended by the round.
    fn answer_query(&self, call: &C::Queryable, query: &dyn QueryView, generation: u64);
}

/// The datagram of a group a record of the round reads, its first byte and its length.
type GroupRead = Option<(*const u8, usize)>;

/// What the ends of the calls of the session's rows leave it to let go of: whether a row may wait,
/// and the drops under way of the rows the session took ([`RowReleases::take_marked`],
/// [`Self::releasing`]). The rows that wait are found by a walk of the session's tables, each
/// row's latch its own mark (`SessionTables::release_drained_subscriber` and its kin), so no list
/// of them is kept and none can overflow. The round of a build that queues the calls keeps one
/// ([`Round::releases`]); an engine that hands each record out as it is read ends each call in
/// its own walk and keeps one of its own.
#[derive(Debug, Default)]
pub struct RowReleases {
    /// Set by a call that was the last of a row undeclared while it ran, after its latch said so;
    /// cleared by the session as it starts a walk. The session walks only while it is set, so the
    /// ends of the calls of live rows cost it no walk.
    marked: AtomicBool,
    /// The rows taken out of their tables whose drop has not ended ([`Releasing`]): an
    /// undeclaration that waits for its row reads that no drop is under way.
    dropping: AtomicUsize,
}

impl RowReleases {
    /// No row waits and no drop is under way.
    pub const fn new() -> Self {
        Self {
            marked: AtomicBool::new(false),
            dropping: AtomicUsize::new(0),
        }
    }

    /// Say that a row waits: set after the row's latch said its last call ended, so a session that
    /// reads it set finds the row drained when it walks.
    fn mark(&self) {
        self.marked.store(true, Ordering::Release);
    }

    /// Whether a row may wait to be let go of since this was last asked: a call that was the last
    /// of a row undeclared while it ran has ended. Asking clears it, so the session walks its
    /// tables for such rows (`SessionTables::release_drained_subscriber` and its kin) once each
    /// time one may wait, and not at all while none does. A walk begun after the asking finds every
    /// row marked before it, its latch drained before the mark was set; a row whose last call ends
    /// after the asking sets it again, for the next walk.
    pub fn take_marked(&self) -> bool {
        // A load first: a mark is rare, and asking while none is set takes no locked operation. A
        // mark set as this reads is left set for the next asking, as an exchange ordered before
        // it would leave it.
        self.marked.load(Ordering::Relaxed) && self.marked.swap(false, Ordering::AcqRel)
    }

    /// Count the drop of a row the session took out of its tables, under its lock, as under way
    /// until what this hands back is dropped, after the row was.
    pub fn releasing(&self) -> Releasing<'_> {
        self.dropping.fetch_add(1, Ordering::AcqRel);
        Releasing { releases: self }
    }

    /// Whether no drop of a row the session took out of its tables is under way: what an
    /// undeclaration that waits for its row reads once the row left its table.
    pub fn settled(&self) -> bool {
        self.dropping.load(Ordering::Acquire) == 0
    }
}

/// What the round's ends of calls leave the session to let go of ([`RowReleases`]), of the calls
/// `C` names. Written by whoever ends a call: a delivery emptying the round with no lock of the
/// session held, the session's own put after its calls, the session refusing a record under its
/// lock.
struct Released<C: RoundCalls> {
    /// Whether a row waits and the drops under way, which the session reads
    /// ([`Round::releases`]).
    rows: RowReleases,
    /// The calls [`Self::settle`] ends are `C`'s; no field holds one.
    calls: PhantomData<fn(C)>,
}

impl<C: RoundCalls> Released<C> {
    fn new() -> Self {
        Self {
            rows: RowReleases::new(),
            calls: PhantomData,
        }
    }

    /// End `call`, marked for the session to let its row go when it was the row's last call.
    fn end(&self, call: C::Subscriber) {
        if call.end() {
            self.mark();
        }
    }

    /// [`Self::end`] for a call of a liveliness subscriber's callback.
    fn end_liveliness(&self, call: C::Liveliness) {
        if call.end() {
            self.mark();
        }
    }

    /// [`Self::end`] for a call of a queryable's callback.
    fn end_query(&self, call: C::Queryable) {
        if call.end() {
            self.mark();
        }
    }

    /// [`Self::end`] for a call of a declaration watch's sink.
    fn end_watch(&self, call: C::Watch) {
        if call.end() {
            self.mark();
        }
    }

    /// [`Self::end`] for a call of a get's callback.
    fn end_reply(&self, call: C::Get) {
        if call.end() {
            self.mark();
        }
    }

    /// Say that a row waits ([`RowReleases::mark`]).
    fn mark(&self) {
        self.rows.mark();
    }

    /// End what `owed` is: a call, by [`Self::end`]; any other callback is let go of here.
    fn settle(&self, owed: Owed<C>) {
        match owed {
            Owed::Subscriber(call) => self.end(call),
            Owed::Liveliness(call) => self.end_liveliness(call),
            Owed::Reply(call) => self.end_reply(call),
            Owed::Query(call) => self.end_query(call),
            Owed::DeclWatch(call) => self.end_watch(call),
        }
    }
}

/// The drop of a row the session took out of its tables, under way until this is dropped, which
/// its taker does once the row was dropped ([`RowReleases::releasing`]).
pub struct Releasing<'r> {
    releases: &'r RowReleases,
}

impl Drop for Releasing<'_> {
    fn drop(&mut self) {
        self.releases.dropping.fetch_sub(1, Ordering::AcqRel);
    }
}

/// The session's round of deliveries (see the module), owing the calls `C` names.
pub struct Round<C: RoundCalls> {
    state: AtomicU8,
    table: UnsafeCell<Table<C>>,
    /// Whether a record lies in the datagram a link lent or a rejoined message the round keeps
    /// ([`Self::lends_a_datagram`]): set by the session's writes, cleared as a delivery empties
    /// the table.
    lends: AtomicBool,
    /// The sources the gate does not hold back that owe the round records it had no room for, a
    /// bit each ([`Owing`]): no link is read until they have handed them, so they come before
    /// anything the link brings after ([`Self::owe`]).
    owes: AtomicU8,
    /// The callbacks one record a gate lets through owes at most ([`Self::gate_reads`]): the room
    /// a filling table is judged by each time a record is written (`FILLING` or `FULL`).
    gate_room: AtomicUsize,
    /// Where the datagram lies that a link lends the session's step now, when the link leaves it
    /// where it lies until it is next asked to receive (the engine's gate on the link): its first byte
    /// and its length. Written under the session's lock.
    lending: UnsafeCell<Option<(*const u8, usize)>>,
    /// Where the rejoined message lies whose records are dispatched now, between
    /// [`Self::lend_rejoined`] and [`Self::end_rejoined`]: what is offered meanwhile is read in
    /// it and not in the datagram. Written under the session's lock.
    rejoining: UnsafeCell<Option<(*const u8, usize)>>,
    /// The buffer of the rejoined message the table reads, kept until the lock holder finds the
    /// table no longer reads it ([`Self::settle`]). Written under the session's lock.
    kept: UnsafeCell<Option<KeptBytes>>,
    /// The datagram a record of the table reads where it lies, as the lock holder last wrote it
    /// ([`Self::filled`]): what a buffer given back is asked about while a delivery has the table
    /// ([`Self::keep_rx`]). Written under the session's lock.
    reading: UnsafeCell<<C::Group as Presence>::Table<GroupRead>>,
    /// The receive buffer of a group the session left whose datagram the table reads, kept until
    /// the lock holder finds the table no longer reads it ([`Self::settle`]). Written under the
    /// session's lock.
    kept_rx: UnsafeCell<<C::Group as Presence>::Table<Option<ByteBuf>>>,
    /// The calls of the subscribers the samples offered now reach, begun on their rows and handed
    /// to the session's own put instead of held, while it asks for them ([`Self::capture`]).
    /// Written under the session's lock.
    capturing: UnsafeCell<<C::Capture as Presence>::Table<Option<Captured<C>>>>,
    /// What the ends of the calls leave the session to let go of ([`Released`]).
    released: Released<C>,
    /// What answers the queries the round hands their queryables, once the engine that sends the
    /// answers is made ([`Self::answer_queries_with`]): the queries' replies go out on their links
    /// and their Finals' holds are let go of there.
    answering: <C::Queries as Presence>::Table<Answering<C>>,
    /// What was not handed a callback ([`RoundCounts`]).
    dropped: AtomicU64,
    held_over: AtomicU64,
    unplaced: AtomicU64,
    /// Whether what is offered now is a record a link's gate let through
    /// ([`Self::offering_gated`]), which a debug build's check of the gate's bound reads.
    #[cfg(debug_assertions)]
    gated: AtomicBool,
    /// What the round counts of the rounds it hands out ([`RoundTally`]).
    tally: C::Tally,
}

/// What answers the queries a round hands their queryables, once it is told
/// ([`Round::answer_queries_with`]) and until it is told no more ([`Round::answer_no_queries`]),
/// under a lock of the engine's. The engine owns the round, so it names itself without a count:
/// a count would keep it standing from inside what it owns.
struct Answering<C: RoundCalls>(
    <C::Locks as LockFamily>::Lock<Option<NonNull<dyn AnswersQueries<C>>>>,
);

impl<C: RoundCalls> Answering<C> {
    /// Nothing answering yet, made in `at` with its lock.
    ///
    /// # Safety
    /// As for [`LockFamily::init_at`], of a `Self`.
    unsafe fn init_at(at: NonNull<Self>) {
        // SAFETY: the caller's contract, for the one field.
        unsafe {
            <C::Locks as LockFamily>::init_at(
                NonNull::new_unchecked(addr_of_mut!((*at.as_ptr()).0)),
                |held| held.write(None),
            );
        }
    }
}

// SAFETY: the table is reached by the holder of the session's lock while the state is empty or
// filling, and by the one delivery that took it while it is delivering; `lending`, `rejoining`,
// `kept`, `reading`, `kept_rx` and `capturing` by the holder of the session's lock alone, so the
// kept buffers, whose claims belong to the session's task, are let go of on that task alone;
// `answering` behind its own lock, naming the engine, whose answering is made for any thread;
// `released` of atomics alone; every other field is an atomic or never written after the round is made. A call the table owes reads a row its table keeps where it lies until the call ends,
// through a sink that is `Send` and `Sync`; every other callback it owes is `Send` and `Sync`; and
// the parts it reads lie where the link, the kept buffers and the arena keep them while it holds
// them.
unsafe impl<C: RoundCalls> Send for Round<C> {}
// SAFETY: as `Send`.
unsafe impl<C: RoundCalls> Sync for Round<C> {}

impl<C: RoundCalls> Round<C> {
    /// The session's round over `rows`, built where `arena` places it ([`Arena::place_with`]): in
    /// the session's own memory, owned by one owner and reached by handles that count nothing.
    /// Refused, taking nothing, past what the arena has left.
    pub fn placed_over(arena: &mut Arena, rows: RoundRows<C>) -> Result<Placed<Self>, LendRefused> {
        // SAFETY: `write_in` writes every field of a round at the place it is given, which
        // `place_with` gives aligned and valid for writes of one.
        unsafe { arena.place_with(|at: *mut Self| Self::write_in(at, rows)) }
    }

    /// The session's round over `rows`, built at `at`, a place of the session's own memory that
    /// an arena does not lend (a field of its region): owned by one owner and reached by handles
    /// that count nothing, as [`Self::placed_over`]'s round is.
    ///
    /// # Safety
    /// `at` is aligned and valid for writes of one round, which nothing else drops or reaches but
    /// through the owner handed back; the memory stays, unmoved, until after that owner is dropped.
    pub unsafe fn placed_at(at: NonNull<Self>, rows: RoundRows<C>) -> Placed<Self> {
        // SAFETY: `write_in` writes every field of a round at the place it is given, which the
        // caller gives aligned and valid for writes of one, and keeps for the owner.
        unsafe { Placed::written_at(at, |at: *mut Self| Self::write_in(at, rows)) }
    }

    /// An empty round written where `at` points, field by field.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self`, and what it held is overwritten without a drop.
    #[inline(never)]
    unsafe fn write_in(at: *mut Self, rows: RoundRows<C>) {
        // A field added to the round or its table and not written below would be read
        // uninitialised. These name every field of both with no `..`, so adding one without naming
        // it here (and so without writing it below) does not compile.
        let _every_field_is_written = |round: &Self| {
            let Self {
                state: _,
                table: _,
                lends: _,
                owes: _,
                gate_room: _,
                lending: _,
                rejoining: _,
                kept: _,
                reading: _,
                kept_rx: _,
                capturing: _,
                released: _,
                answering: _,
                dropped: _,
                held_over: _,
                unplaced: _,
                #[cfg(debug_assertions)]
                    gated: _,
                tally: _,
            } = round;
        };
        let _every_table_field_is_written = |table: &Table<C>| {
            let Table {
                datagram: _,
                rejoined: _,
                key_space: _,
                spent: _,
                entries: _,
                callbacks: _,
                keys: _,
                longest_key: _,
                key: _,
                fan: _,
            } = table;
        };
        // SAFETY: the caller's contract; an `UnsafeCell<T>` is laid out as the `T` it holds, and
        // each field is written once through a pointer to it. The lists above name every field, so
        // the round is whole when it is shared.
        unsafe {
            ptr::write(addr_of_mut!((*at).state), AtomicU8::new(EMPTY));
            let table = addr_of_mut!((*at).table).cast::<Table<C>>();
            ptr::write(addr_of_mut!((*table).datagram), None);
            ptr::write(addr_of_mut!((*table).rejoined), None);
            ptr::write(addr_of_mut!((*table).key_space), None);
            ptr::write(addr_of_mut!((*table).spent), false);
            ptr::write(addr_of_mut!((*table).entries), rows.records);
            ptr::write(addr_of_mut!((*table).callbacks), rows.callbacks);
            ptr::write(addr_of_mut!((*table).keys), rows.keys);
            ptr::write(addr_of_mut!((*table).longest_key), rows.longest_key);
            ptr::write(addr_of_mut!((*table).key), None);
            ptr::write(addr_of_mut!((*table).fan), Fan::None);
            ptr::write(addr_of_mut!((*at).lends), AtomicBool::new(false));
            ptr::write(addr_of_mut!((*at).owes), AtomicU8::new(0));
            // Every record a session hands its callbacks owes one at least.
            ptr::write(addr_of_mut!((*at).gate_room), AtomicUsize::new(1));
            ptr::write(addr_of_mut!((*at).lending), UnsafeCell::new(None));
            ptr::write(addr_of_mut!((*at).rejoining), UnsafeCell::new(None));
            ptr::write(addr_of_mut!((*at).kept), UnsafeCell::new(None));
            ptr::write(
                addr_of_mut!((*at).reading),
                UnsafeCell::new(<C::Group as Presence>::empty::<GroupRead>()),
            );
            ptr::write(
                addr_of_mut!((*at).kept_rx),
                UnsafeCell::new(<C::Group as Presence>::empty::<Option<ByteBuf>>()),
            );
            ptr::write(
                addr_of_mut!((*at).capturing),
                UnsafeCell::new(<C::Capture as Presence>::empty::<Option<Captured<C>>>()),
            );
            ptr::write(addr_of_mut!((*at).released), Released::new());
            <C::Queries as Presence>::init_at::<Answering<C>>(
                NonNull::new_unchecked(addr_of_mut!((*at).answering)),
                |answering| Answering::init_at(answering),
            );
            ptr::write(addr_of_mut!((*at).dropped), AtomicU64::new(0));
            ptr::write(addr_of_mut!((*at).held_over), AtomicU64::new(0));
            ptr::write(addr_of_mut!((*at).unplaced), AtomicU64::new(0));
            #[cfg(debug_assertions)]
            ptr::write(addr_of_mut!((*at).gated), AtomicBool::new(false));
            ptr::write(addr_of_mut!((*at).tally), <C::Tally as Default>::default());
        }
    }

    /// Read the key of a record in the block of `keys`, the session's key arena, that the record
    /// holds, when the sample names one ([`SampleView::keyexpr_held`]), rather than copy it. Told
    /// once, before the round is shared; a round never told copies every key.
    pub fn reads_keys_in(&mut self, keys: KeySpace) {
        self.table.get_mut().key_space = Some(keys);
    }

    /// The table, to write, while it is empty or filling: `None` once it is sealed or handed out.
    /// A table a delivery handed out is cleared first, and the rejoined buffer kept for it let go
    /// of ([`Self::settle`]).
    ///
    /// # Safety
    /// The caller holds the session's lock, and holds no other borrow of the table.
    #[allow(clippy::mut_from_ref)]
    unsafe fn writable(&self) -> Option<&mut Table<C>> {
        match self.state.load(Ordering::Acquire) {
            EMPTY => {
                // SAFETY: an empty table is the lock holder's, and the caller holds the lock and
                // no other borrow of it, which is also what the clear asks; `kept` is written under
                // that lock alone.
                unsafe {
                    let table = &mut *self.table.get();
                    if table.spent {
                        table.clear();
                        *self.kept.get() = None;
                        self.forget_group_read();
                    }
                    Some(table)
                }
            }
            // SAFETY: a filling table is the lock holder's, and the caller holds the lock and no
            // other borrow of it.
            FILLING | FULL => Some(unsafe { &mut *self.table.get() }),
            _ => None,
        }
    }

    /// A record was written into `table`: it is filling, and lends what it lends.
    ///
    /// # Safety
    /// The caller holds the session's lock.
    unsafe fn filled(&self, table: &Table<C>) {
        if table.lends() {
            self.lends.store(true, Ordering::Release);
        }
        // SAFETY: the caller's contract: written under the session's lock alone.
        let reading = unsafe { &mut *self.reading.get() };
        if let Some(reading) = <C::Group as Presence>::get_mut::<GroupRead>(reading) {
            *reading = table.datagram;
        }
        self.note_room(table);
    }

    /// Write whether `table`, filling, takes the room of one more record a gate lets through, as
    /// the gates read it (`RoomWords`): written by the lock holder as each record is written or
    /// refused, so a gate reads a word and not the table.
    fn note_room(&self, table: &Table<C>) {
        let room = self.gate_room.load(Ordering::Relaxed);
        let state = if Self::fits(table, room) {
            FILLING
        } else {
            FULL
        };
        self.state.store(state, Ordering::Release);
    }

    /// [`Self::note_room`] of the table as it stands, when it is filling: what a refused record
    /// does, which may have placed a key before a part found no place.
    ///
    /// # Safety
    /// The caller holds the session's lock, and holds no borrow of the table.
    unsafe fn renote_room(&self) {
        if matches!(self.state.load(Ordering::Acquire), FILLING | FULL) {
            // SAFETY: a filling table is the lock holder's, and the caller holds the lock and no
            // borrow of it.
            self.note_room(unsafe { &*self.table.get() });
        }
    }

    /// Forget the datagram of a group a record read and the group's receive buffer kept for it:
    /// the table no longer reads either.
    ///
    /// # Safety
    /// The caller holds the session's lock.
    unsafe fn forget_group_read(&self) {
        // SAFETY: the caller's contract: both are written under the session's lock alone.
        let (reading, kept) = unsafe { (&mut *self.reading.get(), &mut *self.kept_rx.get()) };
        if let Some(reading) = <C::Group as Presence>::get_mut::<GroupRead>(reading) {
            *reading = None;
        }
        if let Some(kept) = <C::Group as Presence>::get_mut::<Option<ByteBuf>>(kept) {
            *kept = None;
        }
    }

    /// What is lent the step now: the rejoined message whose records are dispatched, or else the
    /// datagram a link lends.
    ///
    /// # Safety
    /// The caller holds the session's lock.
    unsafe fn lending(&self) -> Option<Lending> {
        // SAFETY: the caller's contract: both are written under the session's lock alone.
        let (rejoining, datagram) = unsafe { (*self.rejoining.get(), *self.lending.get()) };
        match rejoining {
            Some(at) => Some(Lending {
                at,
                place: Place::Rejoined,
            }),
            None => datagram.map(|at| Lending {
                at,
                place: Place::Datagram,
            }),
        }
    }

    /// The records one message makes at most: a token's appearance or retraction is held for the
    /// liveliness subscribers and, as a record of its own, for the declaration watches, where the
    /// round keeps both.
    const MESSAGE_RECORDS: usize =
        if <C::Tokens as Presence>::KEPT && <C::Watches as Presence>::KEPT {
            2
        } else {
            1
        };

    /// Whether `table`, filling, takes the room of one more record owing `callbacks` callbacks: an
    /// entry, the callbacks and a key of the longest left, in a round whose calls may run on other
    /// threads ([`Self::has_room`]).
    fn fits(table: &Table<C>, callbacks: usize) -> bool {
        // A record's parts lie where the round reads them, apart from a key the session composed,
        // which the keys take.
        <C::Form as ThreadForm>::OTHER_THREADS
            && Self::takes(table, callbacks)
            && table.entries.free_slots() >= Self::MESSAGE_RECORDS
            && table.keys.free_slots() >= table.longest_key
    }

    /// Whether `table` takes one more record, owing `callbacks` callbacks.
    fn takes(table: &Table<C>, callbacks: usize) -> bool {
        table.entries.free_slots() > 0 && table.callbacks.free_slots() >= callbacks
    }

    /// Whether `table` takes one more callback of the record it holds last.
    fn joins(table: &Table<C>) -> bool {
        table.callbacks.free_slots() > 0
    }

    /// Have `table`'s records and callbacks take their rows now, where the round's policy takes a
    /// table's rows at its first value: what an offer asks once [`Self::takes`] found the room by
    /// count, before it writes. `false` only where the allocator refused them, which the offer
    /// counts as a record with a part that found no place ([`RoundCounts::unplaced`]) and not as a
    /// record the gate let through past its room. On every other policy the rows are there already.
    fn take_rows(table: &mut Table<C>) -> bool {
        !matches!(<C::TablePolicy as Storage>::TAKEN, Taken::AtFirstUse)
            || (table.entries.make_room() && table.callbacks.make_room())
    }

    /// Count a record that found no room, apart when it holds its sender. A record a link's gate
    /// let through waited for the room one record can take (the engine's gate on each link), so one that holds its
    /// sender and finds no room is a defect of that bound, and a debug build stops there.
    ///
    /// # Safety
    /// The caller holds the session's lock, and holds no borrow of the table.
    unsafe fn refuse(&self, holds_sender: bool) {
        // A refused record may have placed a key before it was refused.
        // SAFETY: the caller's contract.
        unsafe { self.renote_room() };
        #[cfg(debug_assertions)]
        debug_assert!(
            !(holds_sender && self.gated.load(Ordering::Acquire)),
            "a record the gate let through found no room in the round"
        );
        self.count_refused(holds_sender);
    }

    /// Count a refused record with the records that hold their sender, or with those that may be
    /// dropped.
    fn count_refused(&self, holds_sender: bool) {
        let count = if holds_sender {
            &self.held_over
        } else {
            &self.dropped
        };
        count.fetch_add(1, Ordering::Relaxed);
    }

    /// Count a record a part of which found no place: one the round cannot read where it lies, as
    /// it keeps no area to copy it into. Counted with the records that found no room, and apart as
    /// well ([`RoundCounts::unplaced`]). No defect of the gate's bound whatever let it through:
    /// the gate asks for the room of a record, and where a peer's parts lie is the peer's (a key
    /// composed past the session's bound is handed through its owned projection, which lies in no
    /// region the round reads).
    ///
    /// # Safety
    /// The caller holds the session's lock, and holds no borrow of the table.
    unsafe fn refuse_unplaced(&self, holds_sender: bool) {
        // SAFETY: the caller's contract.
        unsafe { self.renote_room() };
        self.unplaced.fetch_add(1, Ordering::Relaxed);
        self.count_refused(holds_sender);
    }

    /// Hand out, instead of holding, the calls of the subscribers the samples offered from here on
    /// reach, until [`Self::captured`]: how the session's own put learns which of its subscribers
    /// it reaches and what to call, to hand the sample to them itself and end each call
    /// ([`Self::end_call`]). A round whose build hands its put no calls holds them as any others.
    ///
    /// # Safety
    /// The caller holds the session's lock.
    pub unsafe fn capture(&self) {
        // SAFETY: the caller's contract: written under the session's lock alone.
        let capturing = unsafe { &mut *self.capturing.get() };
        if let Some(capturing) = <C::Capture as Presence>::get_mut::<Option<Captured<C>>>(capturing)
        {
            *capturing = Some(BoundedVec::new_static());
        }
    }

    /// The calls of the subscribers reached since [`Self::capture`]; what is offered after this is
    /// held again.
    ///
    /// # Safety
    /// The caller holds the session's lock.
    pub unsafe fn captured(&self) -> Captured<C> {
        // SAFETY: the caller's contract: written under the session's lock alone.
        let capturing = unsafe { &mut *self.capturing.get() };
        <C::Capture as Presence>::get_mut::<Option<Captured<C>>>(capturing)
            .and_then(Option::take)
            .unwrap_or_else(BoundedVec::new_static)
    }

    /// [`Self::offer_sample_ref`] for a sample a view hands, read into the session's sample first
    /// ([`SampleRef::of`]): what a dispatch that holds its sample as a view offers.
    ///
    /// # Safety
    /// As [`Self::offer_sample_ref`]'s.
    pub unsafe fn offer_sample(&self, call: C::Subscriber, sample: &dyn SampleView, first: bool) {
        // SAFETY: the caller's contract.
        unsafe { self.offer_sample_ref(call, &SampleRef::of(sample), first) };
    }

    /// Hold `sample` for `call`, a call of a subscriber's callback begun on its row, read where it
    /// lies when it lies in the datagram a link lends the step; `first` when `call` is the first
    /// row of the sample's fan-out. The first row reads the sample once and writes its record, or
    /// finds it refused; each later row of the same fan-out follows that without reading the sample
    /// again: its call is owed by the same record, or refused as the first was. A sample offered to
    /// many subscribers is so written once; what finds no room is counted for each call, and the
    /// call ended.
    ///
    /// # Safety
    /// The caller holds the session's lock, and offers a later row of a fan-out in the same hold of
    /// it as the fan-out's first row.
    pub unsafe fn offer_sample_ref(
        &self,
        call: C::Subscriber,
        sample: &SampleRef<'_>,
        first: bool,
    ) {
        // The session's own put is handed the calls and holds nothing.
        // SAFETY: the caller's contract: written under the session's lock, which is held.
        let capturing = unsafe { &mut *self.capturing.get() };
        if let Some(found) = <C::Capture as Presence>::get_mut::<Option<Captured<C>>>(capturing)
            .and_then(Option::as_mut)
        {
            let kept = match found.push(call) {
                Ok(()) => true,
                Err(full) => {
                    self.released.end(full.0);
                    false
                }
            };
            debug_assert!(kept, "a session's subscribers fit the table of them");
            return;
        }
        // A refused call, counted by the sample's congestion control and apart as well when a part
        // of the sample found no place: refused in one place, for a first row and a later row alike.
        let (holds_sender, unplaced) = 'refused: {
            // SAFETY: the caller's contract.
            let Some(table) = (unsafe { self.writable() }) else {
                break 'refused (holds_its_sender(sample.reliability, sample.qos), false);
            };
            if !first {
                let fan = table.fan;
                match fan {
                    Fan::Written { holds_sender }
                        if matches!(
                            table.entries.last(),
                            Some(Entry {
                                what: Held::Sample { .. },
                                ..
                            })
                        ) =>
                    {
                        if !Self::joins(table) {
                            break 'refused (holds_sender, false);
                        }
                        if self.owe_call(table, call) {
                            if let Some(last) = table.entries.last_mut() {
                                last.owed = last.owed.saturating_add(1);
                            }
                        }
                        self.note_room(table);
                        return;
                    }
                    Fan::Refused {
                        holds_sender,
                        unplaced,
                    } => break 'refused (holds_sender, unplaced),
                    _ => {}
                }
            }
            let holds_sender = holds_its_sender(sample.reliability, sample.qos);
            // SAFETY: the caller's contract.
            let lending = unsafe { self.lending() };
            // No room is refused as a part that found no place is, and counted apart from it; rows
            // the allocator refused are a place not found.
            let placed = if !Self::takes(table, 1) {
                Err(false)
            } else if Self::take_rows(table) {
                Self::place_sample(table, sample, lending).ok_or(true)
            } else {
                Err(true)
            };
            let (key, payload, rest) = match placed {
                Ok(parts) => parts,
                Err(unplaced) => {
                    table.fan = Fan::Refused {
                        holds_sender,
                        unplaced,
                    };
                    break 'refused (holds_sender, unplaced);
                }
            };
            let first = table.callbacks.len();
            let entry = table.entries.push(Entry::owing_one(
                Held::Sample {
                    head: Head {
                        kind: sample.kind,
                        reliability: sample.reliability,
                        qos: sample.qos,
                        key,
                        payload,
                    },
                    rest,
                },
                first,
            ));
            let kept = match entry {
                Ok(()) => {
                    if let Some(held) = sample.held {
                        table.hold_key(key, held);
                    }
                    self.owe_call(table, call)
                }
                Err(_) => {
                    self.released.end(call);
                    false
                }
            };
            debug_assert!(kept, "the table had the room its checks found");
            table.fan = Fan::Written { holds_sender };
            // SAFETY: the caller's contract: the session's lock is held.
            unsafe { self.filled(table) };
            return;
        };
        if unplaced {
            // SAFETY: the caller's contract; nothing borrows the table past here.
            unsafe { self.refuse_unplaced(holds_sender) };
        } else {
            // SAFETY: the caller's contract; nothing borrows the table past here.
            unsafe { self.refuse(holds_sender) };
        }
        self.released.end(call);
    }

    /// Owe `call` in `table`, which has the room for it: `false`, the call ended, when it had
    /// not after all.
    fn owe_call(&self, table: &mut Table<C>, call: C::Subscriber) -> bool {
        match table.callbacks.push(Owed::Subscriber(call)) {
            Ok(()) => true,
            Err(full) => {
                self.released.settle(full.0);
                false
            }
        }
    }

    /// `sample`'s key, payload and other parts placed in `table`; `None` when a part finds no
    /// room.
    fn place_sample(
        table: &mut Table<C>,
        sample: &SampleRef<'_>,
        lending: Option<Lending>,
    ) -> Option<(Span, Span, Option<Rest>)> {
        let key = match sample.held.and_then(|held| table.held_key(held)) {
            Some(key) => key,
            None => table.place_key(sample.keyexpr.as_bytes(), lending)?,
        };
        let payload = table.place(sample.payload, lending)?;
        let rest = table.place_parts(sample, lending)?;
        Some((key, payload, rest))
    }

    /// Hold `sample`, a token's appearance or retraction, for `call`, a call of a liveliness
    /// subscriber's callback begun on its row, its key read where it lies or written into the
    /// table. Written once for the liveliness subscribers it reaches one after the other, as a
    /// sample is; what finds no room is counted with the records that hold their sender, and its
    /// call ended.
    ///
    /// # Safety
    /// The caller holds the session's lock.
    pub unsafe fn offer_liveliness(
        &self,
        call: C::Liveliness,
        sample: &LivelinessSample<'_>,
        held: Option<&KeyRef>,
    ) {
        // SAFETY: the caller's contract.
        let lending = unsafe { self.lending() };
        // SAFETY: the caller's contract.
        let Some(table) = (unsafe { self.writable() }) else {
            // SAFETY: the caller's contract; nothing borrows the table past here.
            unsafe { self.refuse(true) };
            self.released.end_liveliness(call);
            return;
        };
        let key = sample.keyexpr.as_bytes();
        if let Some(
            entry @ Entry {
                what: Held::Liveliness(token),
                ..
            },
        ) = table.entries.last()
        {
            let token = <C::Tokens as Presence>::read::<HeldToken>(token);
            let joins = token.kind == sample.kind
                && token.token_id.get() == sample.token_id
                && same(table.bytes(token.key), key)
                && !table
                    .owed(entry)
                    .iter()
                    .filter_map(Owed::liveliness)
                    .any(|held| held.same_row(&call));
            if joins && Self::joins(table) {
                if let Err(full) = table.callbacks.push(Owed::Liveliness(call)) {
                    // SAFETY: the caller's contract; nothing borrows the table past here.
                    unsafe { self.refuse(true) };
                    self.released.settle(full.0);
                    return;
                }
                if let Some(last) = table.entries.last_mut() {
                    last.owed = last.owed.saturating_add(1);
                }
                // SAFETY: the caller's contract: the session's lock is held.
                unsafe { self.filled(table) };
                return;
            }
        }
        if !Self::takes(table, 1) {
            // SAFETY: the caller's contract; nothing borrows the table past here.
            unsafe { self.refuse(true) };
            self.released.end_liveliness(call);
            return;
        }
        // Rows the allocator refused are a place not found.
        let placed = if Self::take_rows(table) {
            match held.and_then(|held| table.held_key(held)) {
                Some(at) => Some(at),
                None => table.place_key(key, lending),
            }
        } else {
            None
        };
        let Some(at) = placed else {
            // SAFETY: the caller's contract; nothing borrows the table past here.
            unsafe { self.refuse_unplaced(true) };
            self.released.end_liveliness(call);
            return;
        };
        let token = HeldToken {
            kind: sample.kind,
            key: at,
            token_id: Word::of(sample.token_id),
        };
        // A round whose build keeps no token refuses it, as one with no room does.
        let Some(token) = <C::Tokens as Presence>::record(token) else {
            // SAFETY: the caller's contract; nothing borrows the table past here.
            unsafe { self.refuse(true) };
            self.released.end_liveliness(call);
            return;
        };
        let first = table.callbacks.len();
        let entry = table
            .entries
            .push(Entry::owing_one(Held::Liveliness(token), first));
        if let (Ok(()), Some(held)) = (&entry, held) {
            table.hold_key(at, held);
        }
        let kept = match entry {
            Ok(()) => match table.callbacks.push(Owed::Liveliness(call)) {
                Ok(()) => true,
                Err(full) => {
                    self.released.settle(full.0);
                    false
                }
            },
            Err(_) => {
                self.released.end_liveliness(call);
                false
            }
        };
        debug_assert!(kept, "the table had the room its checks found");
        // SAFETY: the caller's contract: the session's lock is held.
        unsafe { self.filled(table) };
    }

    /// Hold `event`, what a peer declared or retracted, for `call`, a call of a declaration watch's
    /// sink begun on its row: the key of a declaration read where it lies, in the block of
    /// `held`, a key of the session's key arena, when the declaration's row keeps it there, which
    /// the record holds until it is handed out (so a retraction in the same frame does not take it
    /// from under the record), or else written into the table. Written once for the watches it
    /// reaches one after the other, as a sample is. `false`, the call ended, when it found no room
    /// or no place, counted with what was dropped: the watch is told the loss
    /// ([`DeclEventKind::Lost`]), and the peer is not held back for it.
    ///
    /// # Safety
    /// The caller holds the session's lock.
    pub unsafe fn offer_decl_watch(
        &self,
        call: C::Watch,
        event: DeclEvent<'_>,
        held: Option<&KeyRef>,
    ) -> bool {
        // SAFETY: the caller's contract.
        let lending = unsafe { self.lending() };
        // SAFETY: the caller's contract.
        let Some(table) = (unsafe { self.writable() }) else {
            // SAFETY: the caller's contract; nothing borrows the table past here.
            unsafe { self.refuse(false) };
            self.released.end_watch(call);
            return false;
        };
        let key = event.keyexpr.as_bytes();
        if let Some(
            entry @ Entry {
                what: Held::DeclWatch(watch),
                ..
            },
        ) = table.entries.last()
        {
            let watch = <C::Watches as Presence>::read::<HeldWatch>(watch);
            let joins = watch.kind == event.kind
                && watch.id.get() == event.id
                && watch.peer.peer() == event.peer
                && same(table.bytes(watch.key), key)
                && !table
                    .owed(entry)
                    .iter()
                    .filter_map(Owed::watch)
                    .any(|owed| owed.same_row(&call));
            if joins && Self::joins(table) {
                if let Err(full) = table.callbacks.push(Owed::DeclWatch(call)) {
                    // SAFETY: the caller's contract; nothing borrows the table past here.
                    unsafe { self.refuse(false) };
                    self.released.settle(full.0);
                    return false;
                }
                if let Some(last) = table.entries.last_mut() {
                    last.owed = last.owed.saturating_add(1);
                }
                // SAFETY: the caller's contract: the session's lock is held.
                unsafe { self.filled(table) };
                return true;
            }
        }
        if !Self::takes(table, 1) {
            // SAFETY: the caller's contract; nothing borrows the table past here.
            unsafe { self.refuse(false) };
            self.released.end_watch(call);
            return false;
        }
        // Rows the allocator refused are a place not found.
        let placed = if Self::take_rows(table) {
            match held.and_then(|held| table.held_key(held)) {
                Some(at) => Some(at),
                None => table.place_key(key, lending),
            }
        } else {
            None
        };
        let (Some(at), Some(peer)) = (placed, PeerZid::of(event.peer)) else {
            // SAFETY: the caller's contract; nothing borrows the table past here.
            unsafe { self.refuse_unplaced(false) };
            self.released.end_watch(call);
            return false;
        };
        let watch = HeldWatch {
            kind: event.kind,
            id: Word::of(event.id),
            key: at,
            peer,
        };
        // A round whose build keeps no watch refuses the event, as one with no room does.
        let Some(watch) = <C::Watches as Presence>::record(watch) else {
            // SAFETY: the caller's contract; nothing borrows the table past here.
            unsafe { self.refuse(false) };
            self.released.end_watch(call);
            return false;
        };
        let first = table.callbacks.len();
        let entry = table
            .entries
            .push(Entry::owing_one(Held::DeclWatch(watch), first));
        if let (Ok(()), Some(held)) = (&entry, held) {
            table.hold_key(at, held);
        }
        let kept = match entry {
            Ok(()) => match table.callbacks.push(Owed::DeclWatch(call)) {
                Ok(()) => true,
                Err(full) => {
                    self.released.settle(full.0);
                    false
                }
            },
            Err(_) => {
                self.released.end_watch(call);
                false
            }
        };
        debug_assert!(kept, "the table had the room its checks found");
        // SAFETY: the caller's contract: the session's lock is held.
        unsafe { self.filled(table) };
        kept
    }

    /// Whether the table takes `records` more records owing `callbacks` callbacks now: what a
    /// source that writes several records at once asks before it writes the first (a declaration
    /// watch's catch-up). `false` while the table is sealed or handed out.
    ///
    /// # Safety
    /// The caller holds the session's lock.
    pub unsafe fn has_room_for(&self, records: usize, callbacks: usize) -> bool {
        // SAFETY: the caller's contract.
        (unsafe { self.writable() }).is_some_and(|table| {
            table.entries.free_slots() >= records && table.callbacks.free_slots() >= callbacks
        })
    }

    /// Hold `view`, a reply, for `call`, begun on the row of the get it was let through to, each
    /// part read where it lies or written into the table; the call is ended as the round is
    /// emptied, or at once when the reply is refused. A reply is the answer a get waits for: one
    /// that finds no room is counted with the records that hold their sender.
    ///
    /// # Safety
    /// The caller holds the session's lock.
    pub unsafe fn offer_reply(&self, call: C::Get, view: &dyn ReplyView) {
        // SAFETY: the caller's contract.
        let lending = unsafe { self.lending() };
        // SAFETY: the caller's contract.
        let Some(table) = (unsafe { self.writable() }) else {
            // SAFETY: the caller's contract; nothing borrows the table past here.
            unsafe { self.refuse(true) };
            self.released.end_reply(call);
            return;
        };
        // A round whose build keeps no reply refuses it before any part is placed, as one with no
        // room does.
        if !<C::Replies as Presence>::KEPT || !Self::takes(table, 1) {
            // SAFETY: the caller's contract; nothing borrows the table past here.
            unsafe { self.refuse(true) };
            self.released.end_reply(call);
            return;
        }
        let held = view.keyexpr_held();
        // Rows the allocator refused are a place not found.
        let placed = if Self::take_rows(table) {
            Self::place_reply(table, view, held, lending)
        } else {
            None
        };
        let Some(reply) = placed else {
            // SAFETY: the caller's contract; nothing borrows the table past here.
            unsafe { self.refuse_unplaced(true) };
            self.released.end_reply(call);
            return;
        };
        let key = reply.key;
        let Some(reply) = <C::Replies as Presence>::record(reply) else {
            // SAFETY: the caller's contract; nothing borrows the table past here.
            unsafe { self.refuse(true) };
            self.released.end_reply(call);
            return;
        };
        let first = table.callbacks.len();
        let entry = table
            .entries
            .push(Entry::owing_one(Held::Reply(reply), first));
        if let (Ok(()), Some(held)) = (&entry, held) {
            table.hold_key(key, held);
        }
        let kept = match entry {
            Ok(()) => match table.callbacks.push(Owed::Reply(call)) {
                Ok(()) => true,
                Err(full) => {
                    self.released.settle(full.0);
                    false
                }
            },
            Err(_) => {
                self.released.end_reply(call);
                false
            }
        };
        debug_assert!(kept, "the table had the room its checks found");
        // SAFETY: the caller's contract: the session's lock is held.
        unsafe { self.filled(table) };
    }

    /// `view` placed in `table`; `None` when a part finds no room.
    fn place_reply(
        table: &mut Table<C>,
        view: &dyn ReplyView,
        held: Option<&KeyRef>,
        lending: Option<Lending>,
    ) -> Option<HeldReply> {
        let key = match held.and_then(|held| table.held_key(held)) {
            Some(key) => key,
            None => table.place_key(view.keyexpr().as_bytes(), lending)?,
        };
        let payload = table.place(view.payload(), lending)?;
        let attachment = match view.attachment() {
            Some(part) => Some(table.place(part, lending)?),
            None => None,
        };
        let encoding = match view.put_encoding().or_else(|| view.err_encoding()) {
            Some((id, Some(schema))) => Some((id, Some(table.place(schema, lending)?))),
            Some((id, None)) => Some((id, None)),
            None => None,
        };
        let stamp = view
            .timestamp_parts()
            .map(|stamp| (stamp.time, stamp.zid))
            .or_else(|| {
                view.timestamp()
                    .map(|hint| (hint.time, hint.zid.as_slice()))
            });
        let timestamp = match stamp {
            Some((time, zid)) => Some((Word::of(time), table.place(zid, lending)?)),
            None => None,
        };
        let responder = match view.responder() {
            Some((zid, eid)) => Some((table.place(zid, lending)?, eid)),
            None => None,
        };
        Some(HeldReply {
            rid: view.rid(),
            kind: view.kind(),
            qos: view.qos(),
            key,
            payload,
            attachment,
            encoding,
            timestamp,
            source_info: view.source_info().cloned(),
            responder,
        })
    }

    /// Take no more records: what is offered after this is refused until a delivery has handed
    /// these out. What the release of the session's lock does.
    ///
    /// # Safety
    /// The caller holds the session's lock.
    pub unsafe fn seal(&self) {
        // Only the lock holder moves a filling table, so one of the two finds it if it fills.
        if self
            .state
            .compare_exchange(FILLING, SEALED, Ordering::AcqRel, Ordering::Relaxed)
            .is_err()
        {
            let _ = self
                .state
                .compare_exchange(FULL, SEALED, Ordering::AcqRel, Ordering::Relaxed);
        }
    }

    /// The callbacks one record a gate lets through owes at most (`room`): what a filling table is
    /// judged by from here on, as the gates read it ([`Self::room_words`]). Told by the engine
    /// before its gates read a link; one room for every gate of the round.
    ///
    /// # Safety
    /// The caller holds the session's lock, and holds no borrow of the table.
    pub unsafe fn gate_reads(&self, room: ReadRoom) {
        self.gate_room.store(room.callbacks, Ordering::Relaxed);
        // SAFETY: the caller's contract.
        unsafe { self.renote_room() };
    }

    /// The words a gate reads before each record after the first, whether the round takes another
    /// it lets through: what [`Self::has_room`] answers of the room told by [`Self::gate_reads`],
    /// with nothing owed ([`Self::owes`]), each written by the round as records are written,
    /// refused, sealed and handed out.
    pub fn room_words(&self) -> RoomWords<'_> {
        RoomWords {
            state: &self.state,
            owes: &self.owes,
        }
    }

    /// The datagram a link lends the session's step now, whose records may be read where they lie;
    /// `None` once the link takes it back.
    ///
    /// # Safety
    /// The caller holds the session's lock, and the link leaves the bytes where they lie until it
    /// is next asked to receive or to be serviced, which it is not while the table lends them
    /// ([`Self::lends_a_datagram`]).
    pub unsafe fn set_lending(&self, datagram: Option<&[u8]>) {
        let range = datagram.map(|bytes| (bytes.as_ptr(), bytes.len()));
        // SAFETY: the caller's contract: written under the session's lock alone.
        unsafe { *self.lending.get() = range };
    }

    /// Whether `source`, which the gate does not hold back, still owes the round records
    /// (`owed`): the links are read no further until every source says it owes none.
    pub fn owe(&self, source: Owing, owed: bool) {
        let bit = source as u8;
        if owed {
            self.owes.fetch_or(bit, Ordering::AcqRel);
        } else {
            self.owes.fetch_and(!bit, Ordering::AcqRel);
        }
    }

    /// Whether a source the gate does not hold back still owes the round records ([`Self::owe`]).
    pub fn owes(&self) -> bool {
        self.owes.load(Ordering::Acquire) != 0
    }

    /// Answer the queries the round hands their queryables through `answering`, the engine the
    /// round is the session's of: told once, when the engine is made.
    ///
    /// # Safety
    /// `answering` stands, and is reached from any thread a delivery runs on, until
    /// [`Self::answer_no_queries`] is called, which its owner does first in its drop: the round
    /// does not outlive the engine that owns it.
    pub unsafe fn answer_queries_with(&self, answering: NonNull<dyn AnswersQueries<C>>) {
        if let Some(slot) = <C::Queries as Presence>::get::<Answering<C>>(&self.answering) {
            <C::Locks as LockFamily>::with(&slot.0, |held| *held = Some(answering));
        }
    }

    /// Answer no query from here on: what the engine that answered them tells the round first
    /// in its drop, so a query held after is handed to none and its call ended all the same.
    pub fn answer_no_queries(&self) {
        if let Some(slot) = <C::Queries as Presence>::get::<Answering<C>>(&self.answering) {
            <C::Locks as LockFamily>::with(&slot.0, |held| *held = None);
        }
    }

    /// Whether the round still answers its queries through an engine.
    fn answers_queries(&self) -> bool {
        <C::Queries as Presence>::get::<Answering<C>>(&self.answering)
            .is_some_and(|slot| <C::Locks as LockFamily>::with(&slot.0, |held| held.is_some()))
    }

    /// Hold `view`, a query of the link of `generation`, for `call`, the call begun on the
    /// queryable's row it reached, each part read where it lies or written into the table: whether
    /// the round took it. A query not taken is refused and counted as a record that holds its
    /// sender, and its call is ended; the caller lets go of the hold it took on its Final.
    ///
    /// # Safety
    /// The caller holds the session's lock.
    pub unsafe fn offer_query(
        &self,
        call: C::Queryable,
        view: &dyn QueryView,
        generation: u64,
    ) -> bool {
        // SAFETY: the caller's contract.
        let lending = unsafe { self.lending() };
        // SAFETY: the caller's contract.
        let Some(table) = (unsafe { self.writable() }) else {
            // SAFETY: the caller's contract; nothing borrows the table past here.
            unsafe { self.refuse(true) };
            self.released.end_query(call);
            return false;
        };
        // The queryables one query reaches owe calls of one record, as the subscribers of a sample
        // do: a query is one record whatever the queryables it reaches.
        let joins = match table.entries.last() {
            Some(Entry {
                what: Held::Query(query),
                ..
            }) => {
                let query = <C::Queries as Presence>::read::<HeldQuery>(query);
                query.rid == view.rid() && query.generation.get() == generation
            }
            _ => false,
        };
        if joins && Self::joins(table) {
            if let Err(full) = table.callbacks.push(Owed::Query(call)) {
                // SAFETY: the caller's contract; nothing borrows the table past here.
                unsafe { self.refuse(true) };
                self.released.settle(full.0);
                return false;
            }
            if let Some(last) = table.entries.last_mut() {
                last.owed = last.owed.saturating_add(1);
            }
            // SAFETY: the caller's contract: the session's lock is held.
            unsafe { self.filled(table) };
            return true;
        }
        if !Self::takes(table, 1) {
            // SAFETY: the caller's contract; nothing borrows the table past here.
            unsafe { self.refuse(true) };
            self.released.end_query(call);
            return false;
        }
        // Rows the allocator refused are a place not found.
        let placed = if Self::take_rows(table) {
            Self::place_query(table, view, generation, lending)
        } else {
            None
        };
        let Some(query) = placed else {
            // SAFETY: the caller's contract; nothing borrows the table past here.
            unsafe { self.refuse_unplaced(true) };
            self.released.end_query(call);
            return false;
        };
        // A round whose build keeps no query refuses it, as one with no room does.
        let Some(query) = <C::Queries as Presence>::record(query) else {
            // SAFETY: the caller's contract; nothing borrows the table past here.
            unsafe { self.refuse(true) };
            self.released.end_query(call);
            return false;
        };
        let first = table.callbacks.len();
        let kept = table
            .entries
            .push(Entry::owing_one(Held::Query(query), first))
            .is_ok();
        let owed = if kept {
            table
                .callbacks
                .push(Owed::Query(call))
                .err()
                .map(|full| full.0)
        } else {
            Some(Owed::Query(call))
        };
        if let Some(owed) = owed {
            self.released.settle(owed);
        }
        debug_assert!(kept, "the table had the room its checks found");
        // SAFETY: the caller's contract: the session's lock is held.
        unsafe { self.filled(table) };
        kept
    }

    /// `view` placed in `table`; `None` when a part finds no place.
    fn place_query(
        table: &mut Table<C>,
        view: &dyn QueryView,
        generation: u64,
        lending: Option<Lending>,
    ) -> Option<HeldQuery> {
        let key = table.place_key(view.keyexpr().as_bytes(), lending)?;
        let mut part = |bytes: Option<&[u8]>| match bytes {
            Some(bytes) => table.place(bytes, lending).map(Some),
            None => Some(None),
        };
        let parameters = part(view.parameters())?;
        let payload = part(view.payload())?;
        let attachment = part(view.attachment())?;
        // Its encoding where the dispatcher read it, so a schema that lies in the datagram is read
        // there and not out of the hint the dispatcher made.
        let encoding = match view.encoding_parts() {
            Some((packed_id, schema)) => Some((packed_id, part(schema)?)),
            None => None,
        };
        Some(HeldQuery {
            rid: view.rid(),
            qos: view.qos(),
            generation: Word::of(generation),
            key,
            parameters,
            payload,
            attachment,
            encoding,
            source_info: view.source_info().cloned(),
        })
    }

    /// The records offered from here on lie in `message`, a message rejoined from its fragments and
    /// kept in its chain's buffer, until [`Self::end_rejoined`]; the datagram a link lends is lent
    /// again after it. A part is read there while the table reads no other rejoined message
    /// (`Table::lent`), and copied otherwise, as one from any source but a lent one is.
    ///
    /// # Safety
    /// The caller holds the session's lock.
    pub unsafe fn lend_rejoined(&self, message: &KeptBytes) {
        let bytes = message.as_slice();
        // SAFETY: the caller's contract: written under the session's lock alone.
        unsafe { *self.rejoining.get() = Some((bytes.as_ptr(), bytes.len())) };
    }

    /// The records of `message` are offered: the round keeps its buffer when the table reads a
    /// part of it, until the table no longer does ([`Self::settle`]), and drops it here
    /// otherwise, which gives it back to its chains at once. A buffer kept before is let go of
    /// then, as the table reads one rejoined message at most.
    ///
    /// # Safety
    /// The caller holds the session's lock.
    pub unsafe fn end_rejoined(&self, message: KeptBytes) {
        let bytes = message.as_slice();
        let at = (bytes.as_ptr(), bytes.len());
        // SAFETY: the caller's contract: `rejoining` and `kept` are written under the session's
        // lock alone, and a table not sealed is the lock holder's (`Self::writable`).
        unsafe {
            *self.rejoining.get() = None;
            if self
                .writable()
                .is_some_and(|table| table.rejoined == Some(at))
            {
                *self.kept.get() = Some(message);
            }
        }
    }

    /// Let go of what the records of a round a delivery handed out still hold, once the table is
    /// no longer read: the counts of the session's key arena they hold and the rejoined buffer kept
    /// for them. A delivery hands the records out with no lock of the session held, and both are
    /// let go of under that lock alone, so the lock holder does it: before it writes the next
    /// record (`Self::writable`) and before the gate lets a link be read (the engine's gate on each link).
    ///
    /// # Safety
    /// The caller holds the session's lock, and holds no borrow of the table.
    pub unsafe fn settle(&self) {
        // SAFETY: the caller's contract.
        let _ = unsafe { self.writable() };
    }

    /// `buf`, the receive buffer of a group the session is leaving, given back by its transport
    /// (`GroupTransport::give_back_rx`): kept while a record of the table reads a datagram in it,
    /// until the lock holder finds the table no longer does ([`Self::settle`]), and let go of at
    /// once otherwise, which gives it back to the session's table of group buffers. The table reads
    /// one datagram at most, so the round keeps one such buffer at most.
    ///
    /// # Safety
    /// The caller holds the session's lock, and holds no borrow of the table.
    pub unsafe fn keep_rx(&self, buf: ByteBuf) {
        // SAFETY: the caller's contract; `reading` and `kept_rx` are written under that lock
        // alone. A round handed out and not yet cleared is cleared first, so what it read is not
        // taken for what the next one reads.
        unsafe {
            self.settle();
            let (base, len) = buf.raw();
            let reading = <C::Group as Presence>::get::<GroupRead>(&*self.reading.get())
                .copied()
                .flatten();
            let inside = reading.is_some_and(|(at, n)| {
                let (start, end) = (base as usize, (base as usize).saturating_add(len));
                let at = at as usize;
                at >= start && at.saturating_add(n) <= end
            });
            if inside {
                if let Some(kept) =
                    <C::Group as Presence>::get_mut::<Option<ByteBuf>>(&mut *self.kept_rx.get())
                {
                    *kept = Some(buf);
                }
            }
        }
    }

    /// Whether a record lies in the datagram a link lent: no link is read or serviced until its
    /// callbacks have returned. Asked by the session's step, which holds the session's lock.
    pub fn lends_a_datagram(&self) -> bool {
        self.lends.load(Ordering::Acquire)
    }

    /// Whether the table takes the room `room` of one more record: empty, or filling with an
    /// entry, the callbacks and a key of the longest left. A record's other parts lie where the
    /// round reads them. An empty table takes any record, so a link is never stopped for good.
    ///
    /// A round whose calls all run on the thread that steps the session
    /// ([`OneThread`](crate::row_callback::OneThread)) takes one record at a time: the record
    /// after it is read once its callbacks returned, so a callback sees the session as the
    /// messages before its record left it and none after, as zenoh-pico calls each callback while
    /// it reads the batch.
    ///
    /// # Safety
    /// The caller holds the session's lock.
    pub unsafe fn has_room(&self, room: ReadRoom) -> bool {
        match self.state.load(Ordering::Acquire) {
            EMPTY => true,
            FILLING | FULL if !<C::Form as ThreadForm>::OTHER_THREADS => false,
            FILLING | FULL => {
                // SAFETY: a filling table is the lock holder's, and the caller holds the lock.
                let table = unsafe { &*self.table.get() };
                Self::fits(table, room.callbacks)
            }
            _ => false,
        }
    }

    /// Let go of the round's tables, their records and the callbacks those owe, each call ended,
    /// before the arena that lent them: what the session's end does. The tables left are lent
    /// nothing, so the round's own drop, which may come after the arena's, reads none of the arena.
    /// A row whose last call this ends is marked ([`RowReleases::take_marked`]) and goes with the
    /// tables.
    ///
    /// # Safety
    /// No delivery runs and none starts: the session's last handle is being let go of.
    pub unsafe fn let_go(&self) {
        debug_assert!(
            !self.answers_queries(),
            "the engine that answers the round's queries is let go of before the round"
        );
        // SAFETY: the caller's contract: nothing else reaches the table now.
        let table = unsafe { &mut *self.table.get() };
        table.end_calls(&self.released);
        // The counts of the session's key arena the records hold go back before the arena does.
        // SAFETY: the caller's contract: no delivery runs and the session's last handle is being
        // let go of, so its owner holds the arena alone.
        unsafe { table.clear() };
        drop(core::mem::take(&mut table.entries));
        drop(core::mem::take(&mut table.callbacks));
        drop(core::mem::take(&mut table.keys));
        // SAFETY: as above; the kept buffer is a cell of a table the session's arena lent, so it
        // goes back before the arena does.
        unsafe {
            *self.rejoining.get() = None;
            *self.kept.get() = None;
            self.forget_group_read();
        }
        self.lends.store(false, Ordering::Release);
        self.state.store(EMPTY, Ordering::Release);
    }

    /// Whether the table holds nothing: what a get's end waits for, so that it is told after every
    /// reply held before it.
    pub fn is_idle(&self) -> bool {
        self.state.load(Ordering::Acquire) == EMPTY
    }

    /// Whether what is offered from here on is a record a link's gate let through (`true`), which
    /// waited for the room one record can take (the engine's gate on each link), or anything else (`false`): the
    /// session's own puts, the tokens a lost face retracts, a group's records. Only the first is a
    /// defect when it holds its sender and finds no room. A debug build's alone.
    #[cfg(debug_assertions)]
    pub fn offering_gated(&self, gated: bool) {
        self.gated.store(gated, Ordering::Release);
    }

    /// What the round did not hand a callback.
    pub fn counts(&self) -> RoundCounts {
        RoundCounts {
            dropped: self.dropped.load(Ordering::Relaxed),
            held_over: self.held_over.load(Ordering::Relaxed),
            unplaced: self.unplaced.load(Ordering::Relaxed),
        }
    }

    /// End `call`, which the session's own put made ([`Self::captured`]): its row is marked to be
    /// let go of ([`RowReleases::take_marked`]) when it was the row's last call.
    pub fn end_call(&self, call: C::Subscriber) {
        self.released.end(call);
    }

    /// End `call`, which the session's own get began on a queryable it asked and handed with no
    /// lock held: its row is marked to be let go of ([`RowReleases::take_marked`]) when it was the
    /// row's last call.
    pub fn end_query_call(&self, call: C::Queryable) {
        self.released.end_query(call);
    }

    /// End `call`, which the session's declaration made of a liveliness subscriber's history: its
    /// row is marked to be let go of ([`RowReleases::take_marked`]) when it was the row's last call.
    pub fn end_liveliness_call(&self, call: C::Liveliness) {
        self.released.end_liveliness(call);
    }

    /// What the ends of the calls the round owes leave the session to let go of: a call that was
    /// the last of a row undeclared while it ran marks it ([`RowReleases::take_marked`]).
    pub fn releases(&self) -> &RowReleases {
        &self.released.rows
    }

    /// Empty a sealed round no delivery has taken, handing nothing out, its calls ended: what the
    /// session's close does, after which no callback of it is called. `false` when no round
    /// waited, or a delivery hands it out now, which empties it itself.
    pub fn discard(&self) -> bool {
        if self
            .state
            .compare_exchange(SEALED, DELIVERING, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return false;
        }
        drop(Emptied(self));
        true
    }

    /// Hand each record the table holds, sealed, to its callbacks in order, and empty it: whether
    /// there was anything to hand. Nothing of the session is held; a delivery that finds the table
    /// not sealed, or taken by another, hands nothing.
    pub fn deliver(&self) -> bool {
        // A load first: the last pass of every delivery finds the table not sealed, and is
        // answered without a locked operation. A table sealed as this reads is left for the next
        // delivery, as an exchange ordered before the seal would leave it.
        if self.state.load(Ordering::Relaxed) != SEALED
            || self
                .state
                .compare_exchange(SEALED, DELIVERING, Ordering::AcqRel, Ordering::Acquire)
                .is_err()
        {
            return false;
        }
        let emptied = Emptied(self);
        // SAFETY: a table being delivered is this delivery's alone until `emptied` empties it.
        let table = unsafe { &*self.table.get() };
        for entry in table.entries.iter() {
            let owed = table.owed(entry);
            match &entry.what {
                Held::Sample { head, rest } => {
                    let sample = table.sample(head, rest.as_ref());
                    for call in owed.iter().filter_map(Owed::subscriber) {
                        call.hand(&sample);
                    }
                }
                Held::Liveliness(token) => {
                    let token = <C::Tokens as Presence>::read::<HeldToken>(token);
                    let sample = LivelinessSample {
                        kind: token.kind,
                        keyexpr: table.text(token.key),
                        token_id: token.token_id.get(),
                    };
                    for call in owed.iter().filter_map(Owed::liveliness) {
                        call.hand(sample);
                    }
                }
                Held::Reply(reply) => {
                    let reply = <C::Replies as Presence>::read::<HeldReply>(reply);
                    let view = RoundReply { reply, table };
                    for call in owed.iter().filter_map(Owed::reply) {
                        call.hand(&view);
                    }
                }
                Held::Query(query) => {
                    let query = <C::Queries as Presence>::read::<HeldQuery>(query);
                    // The engine that sends the answers, once it is made; a query handed out
                    // before, or after it went, is answered by none, its calls ended all the same.
                    let answering = <C::Queries as Presence>::get::<Answering<C>>(&self.answering)
                        .and_then(|slot| <C::Locks as LockFamily>::with(&slot.0, |held| *held));
                    if let Some(answering) = answering {
                        // SAFETY: the engine stands until it tells the round to answer no more,
                        // first in its drop, and no delivery runs past its drop's start
                        // (`Self::answer_queries_with`).
                        let answering = unsafe { answering.as_ref() };
                        let view = RoundQuery {
                            query,
                            table,
                            encoding: OnceCell::new(),
                        };
                        for call in owed.iter().filter_map(Owed::query) {
                            answering.answer_query(call, &view, query.generation.get());
                        }
                    }
                }
                Held::DeclWatch(watch) => {
                    let watch = <C::Watches as Presence>::read::<HeldWatch>(watch);
                    let event = DeclEvent {
                        kind: watch.kind,
                        id: watch.id.get(),
                        keyexpr: table.text(watch.key),
                        peer: watch.peer.peer(),
                    };
                    for call in owed.iter().filter_map(Owed::watch) {
                        call.hand(event);
                    }
                }
            }
        }
        self.tally.handed(|| Self::count_round(table));
        drop(emptied);
        true
    }

    /// What the round counts of the rounds it handed out ([`RoundTally`]).
    pub fn tally(&self) -> &C::Tally {
        &self.tally
    }

    /// The samples a round handed out held, and of those the ones read where they lie.
    fn count_round(table: &Table<C>) -> (usize, usize) {
        let samples = table
            .entries
            .iter()
            .filter(|entry| matches!(entry.what, Held::Sample { .. }))
            .count();
        let lent = table
            .entries
            .iter()
            .filter(|entry| match &entry.what {
                Held::Sample { head, .. } => {
                    matches!(head.payload.place, Place::Datagram | Place::Rejoined)
                }
                _ => false,
            })
            .count();
        (samples, lent)
    }
}

/// A query of the round, read where its parts lie: what each queryable it reached is handed.
struct RoundQuery<'t, C: RoundCalls> {
    query: &'t HeldQuery,
    table: &'t Table<C>,
    /// The encoding as the hint a queryable reads it by, made from the table's parts the first
    /// time one asks for it.
    encoding: OnceCell<EncodingHint>,
}

impl<C: RoundCalls> QueryView for RoundQuery<'_, C> {
    fn keyexpr(&self) -> &str {
        self.table.text(self.query.key)
    }

    fn parameters(&self) -> Option<&[u8]> {
        self.query.parameters.map(|span| self.table.bytes(span))
    }

    fn attachment(&self) -> Option<&[u8]> {
        self.query.attachment.map(|span| self.table.bytes(span))
    }

    fn source_info(&self) -> Option<&SourceInfo> {
        self.query.source_info.as_ref()
    }

    fn payload(&self) -> Option<&[u8]> {
        self.query.payload.map(|span| self.table.bytes(span))
    }

    fn encoding(&self) -> Option<&EncodingHint> {
        let (packed_id, schema) = self.query.encoding?;
        crate::once_built::get_or_build(&self.encoding, || EncodingHint {
            packed_id,
            schema: schema.map(|span| self.table.bytes(span).to_vec()),
        })
    }

    fn encoding_parts(&self) -> Option<(u32, Option<&[u8]>)> {
        self.query
            .encoding
            .map(|(packed_id, schema)| (packed_id, schema.map(|span| self.table.bytes(span))))
    }

    fn rid(&self) -> crate::wire_id::RequestId {
        self.query.rid
    }

    fn qos(&self) -> QosLevel {
        self.query.qos
    }
}

/// A delivery of the round ends, a callback's unwinding included: the table is emptied, its calls
/// ended and its other callbacks let go of with no lock of the session held, and given back to the
/// session.
struct Emptied<'r, C: RoundCalls>(&'r Round<C>);

impl<C: RoundCalls> Drop for Emptied<'_, C> {
    fn drop(&mut self) {
        // SAFETY: the table is this delivery's until the store below gives it back.
        unsafe { (*self.0.table.get()).end_calls(&self.0.released) };
        self.0.lends.store(false, Ordering::Release);
        self.0.state.store(EMPTY, Ordering::Release);
    }
}

/// A reply of the round, read where its parts lie: what its get's callback is handed.
struct RoundReply<'t, C: RoundCalls> {
    reply: &'t HeldReply,
    table: &'t Table<C>,
}

impl<C: RoundCalls> RoundReply<'_, C> {
    /// Its encoding, when it is of the kind `kind`.
    fn encoding_of(&self, kind: ReplyKind) -> Option<(u32, Option<&[u8]>)> {
        if self.reply.kind != kind {
            return None;
        }
        self.reply
            .encoding
            .map(|(id, schema)| (id, schema.map(|span| self.table.bytes(span))))
    }
}

impl<C: RoundCalls> ReplyView for RoundReply<'_, C> {
    fn rid(&self) -> crate::wire_id::RequestId {
        self.reply.rid
    }

    fn keyexpr(&self) -> &str {
        self.table.text(self.reply.key)
    }

    fn kind(&self) -> ReplyKind {
        self.reply.kind
    }

    fn payload(&self) -> &[u8] {
        self.table.bytes(self.reply.payload)
    }

    fn err_encoding(&self) -> Option<(u32, Option<&[u8]>)> {
        self.encoding_of(ReplyKind::Err)
    }

    fn put_encoding(&self) -> Option<(u32, Option<&[u8]>)> {
        self.encoding_of(ReplyKind::Put)
    }

    fn attachment(&self) -> Option<&[u8]> {
        self.reply.attachment.map(|span| self.table.bytes(span))
    }

    fn source_info(&self) -> Option<&SourceInfo> {
        self.reply.source_info.as_ref()
    }

    fn timestamp_parts(&self) -> Option<crate::reply_stage::TimestampParts<'_>> {
        self.reply
            .timestamp
            .map(|(time, zid)| crate::reply_stage::TimestampParts {
                time: time.get(),
                zid: self.table.bytes(zid),
            })
    }

    fn responder(&self) -> Option<(&[u8], u32)> {
        self.reply
            .responder
            .map(|(zid, eid)| (self.table.bytes(zid), eid))
    }

    fn qos(&self) -> Option<QosLevel> {
        self.reply.qos
    }
}

#[cfg(test)]
pub(crate) mod tests;
