// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A pending get's one row ([`GetRow`]): every column the session keeps of a get while it waits
//! on it, as zenoh-pico keeps a pending query in one record (`_z_pending_query_t`): its gate,
//! consolidation, legs, deadline, how it stands, ended or was stopped (cancelled, refused, or closed
//! with its session), whether a reply is handed with its timestamp, what completes each reply's
//! timestamp stack, and the callback, which is the ABI's record alone. A call of the callback is
//! begun on the whole row ([`GetRow::begin`]), so what it reads of the get it reads here.

use core::fmt;

use super::GetKind;
use crate::atomic::{AtomicU8, Ordering};
use crate::bounded::KeyBacking;
use crate::query_mode::ConsolidationMode;
#[cfg(feature = "storage-profile")]
use crate::reply_sink::LostBefore;
use crate::row_callback::{Latched, LatchedRow, RowCall, RowLatch};

/// Whom a get is asked for: what an end of one owner's gets finds them by, compared whole and
/// never read through. An owner's place, by its address while the place stands
/// ([`Self::of_place`]), or an entity, by the id of its write filter ([`Self::of_filter`]), as
/// zenoh-pico ends a querier's pending queries by the querier's id
/// (`vendor/zenoh-pico/src/session/query.c` @
/// `void _z_unregister_pending_queries_from_querier(_z_session_t *zn, uint32_t querier_id) {`):
/// a filter's id is not handed to a later filter while its gets can stand, as the address of a
/// place given back can be. A querier is one of either: the place that stands for it
/// ([`Self::of_querier`]) or its filter. A subscriber's column that asks for what its publishers
/// keep is named by its place too ([`Self::of_column`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetsOwner(Owner);

/// What a [`GetsOwner`] names, each whole on every target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Owner {
    Place(usize),
    Column {
        place: usize,
        patience_ms: u32,
        behind: AnswersBehind,
    },
    Querier(usize),
    Filter(u32),
}

impl GetsOwner {
    /// The owner that is the place at `place`, named by its address: a reference or a pointer
    /// to the place, which the name never reads.
    pub fn of_place<T: ?Sized>(place: *const T) -> Self {
        Self(Owner::Place(place.cast::<u8>() as usize))
    }

    /// The owner that is the querier the place at `place` stands for, named as
    /// [`Self::of_place`] names a place: its gets are the ones the
    /// `QUERIER_MAX_PENDING_QUERIES` limit counts.
    pub fn of_querier<T: ?Sized>(place: *const T) -> Self {
        Self(Owner::Querier(place.cast::<u8>() as usize))
    }

    /// The owner that is the column of a subscriber's machine at `place`, named as
    /// [`Self::of_place`] names a place: its gets are the ones it asks again
    /// ([`Self::asks_again`]), and each is over once no answer came for `patience_ms`, however
    /// long they go on coming ([`super::SessionTables::waits_on`]).
    pub fn of_column<T: ?Sized>(place: *const T, patience_ms: u32) -> Self {
        Self(Owner::Column {
            place: place.cast::<u8>() as usize,
            patience_ms,
            behind: AnswersBehind::default(),
        })
    }

    /// Whether the owner is the column at `place`, however long it waits.
    pub fn is_column_at<T: ?Sized>(self, place: *const T) -> bool {
        matches!(self.0, Owner::Column { place: at, .. } if at == place.cast::<u8>() as usize)
    }

    /// Whether the owner asks once more for what a link that had no room for its get was not asked.
    pub const fn asks_again(self) -> bool {
        self.patience_ms().is_some()
    }

    /// How long a get of the owner's waits on its last answer, in milliseconds; `None` for one whose
    /// deadline stands whatever comes.
    pub(super) const fn patience_ms(self) -> Option<u32> {
        match self.0 {
            Owner::Column { patience_ms, .. } => Some(patience_ms),
            _ => None,
        }
    }

    /// What may hold up the next answer of a column's get.
    pub(super) const fn behind(self) -> Option<AnswersBehind> {
        match self.0 {
            Owner::Column { behind, .. } => Some(behind),
            _ => None,
        }
    }

    /// Whether the owner is a querier. A write filter gets are asked for is a querier's.
    pub const fn is_querier(self) -> bool {
        matches!(self.0, Owner::Querier(_) | Owner::Filter(_))
    }

    /// The owner that is the entity whose write filter is `filter`, named by the filter's id.
    pub const fn of_filter(filter: u32) -> Self {
        Self(Owner::Filter(filter))
    }
}

/// The columns a feature of this build adds to a get's row, a bit each (`liveliness-get`,
/// `storage-profile`, `addressed-gets`, `pubsub-ts-stack`): a reading of the row's bytes taken in
/// one form of the build is held against a build of that form alone.
pub const GET_ROW_FEATURES: u8 = cfg!(feature = "liveliness-get") as u8
    | (cfg!(feature = "storage-profile") as u8) << 1
    | (cfg!(feature = "addressed-gets") as u8) << 2
    | (cfg!(feature = "pubsub-ts-stack") as u8) << 3;

/// How a get stands: still taking replies, or how it ended. One column read by every call of the
/// get's callback, so a stop written with the session held is seen by a call made after it with
/// no lock held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum GetFate {
    /// Its legs still owe Finals, and its deadline has not passed.
    Standing = 0,
    /// Every face it was asked of sent its Final, or no leg is left to send one.
    Answered = 1,
    /// Its deadline passed first: its callback is owed a timeout after what it held.
    TimedOut = 2,
    /// Its asker cancelled it: nothing more is handed.
    Cancelled = 3,
    /// The call that asked it answers an error: nothing is handed, and no later end replaces it.
    Refused = 4,
    /// Its session closed under it: nothing more is handed.
    Closed = 5,
    /// No leg is left to send a Final, and a face it was asked of ended owing its own: its callback
    /// is owed the word that its link ended after what it held.
    Lost = 6,
    /// No leg is left to send a Final, and a face it was to be asked of was not: its link had no
    /// room for the request, or refused it. Its callback is owed the word of that after what it
    /// held.
    Unasked = 7,
    /// A reply that came while a call of its callback ran had no room to wait for that call's end:
    /// its callback is owed that word after what it held, where nothing cut it before.
    Short = 8,
    /// No leg is left to send a Final, nobody answered it, and the session's links were still to be
    /// opened as it was asked: its callback is owed the word that a node of theirs was not asked.
    Unlinked = 9,
    /// A message of a node that owed it a Final was lost on a datagram link or in a group, and nothing
    /// says what it was: a reply to the get it may have been. Its callback is owed that word after what
    /// it held, where nothing cut it before.
    Holed = 10,
}

/// What the answer of a get that no caller of its stopped came short of, each thing there is, whichever
/// came first ([`GetRow::short`]): what one node left out hides nothing of what another did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShortOf(u8);

impl ShortOf {
    /// Of nothing: each node it was asked of, or was to be, sent its Final and every reply.
    pub const NONE: Self = Self(0);
    /// Of a node whose link ended.
    pub const CUT: Self = Self(0x08);
    /// Of a node that was not asked, its link still up as the get ended: the link refused the request, or
    /// had no room for it, which it has since but where the get's time passed first.
    pub const UNASKED: Self = Self(0x10);
    /// Of a reply that was lost, or of a message that may have been one.
    pub const HOLED: Self = Self(0x20);
    /// Of the Finals that were owed as its deadline passed.
    pub const TIMED_OUT: Self = Self(0x40);
    /// [`Self::HOLED`] and nothing else, a reply having been handed after what was lost last.
    pub const HOLED_EARLIER: Self = Self(Self::HOLED.0 | 0x80);

    /// What a get that ended with `fate` came short of by that alone.
    const fn of(fate: GetFate) -> Self {
        match fate {
            GetFate::TimedOut => Self::TIMED_OUT,
            GetFate::Lost => Self::CUT,
            GetFate::Unasked => Self::UNASKED,
            GetFate::Short | GetFate::Holed => Self::HOLED,
            _ => Self::NONE,
        }
    }

    /// Whether `some` is among it.
    pub const fn has(self, some: Self) -> bool {
        self.0 & some.0 == some.0
    }

    /// This and `other`. Beside anything else nothing says that nothing was lost past the last reply.
    #[must_use]
    pub const fn with(self, other: Self) -> Self {
        if self.0 == other.0 {
            self
        } else {
            Self((self.0 | other.0) & !(Self::HOLED_EARLIER.0 ^ Self::HOLED.0))
        }
    }

    /// The byte it is kept as: none of its three low bits is set.
    pub const fn byte(self) -> u8 {
        self.0
    }

    /// What [`Self::byte`] made `byte` of; `None` for one it makes of nothing.
    pub const fn of_byte(byte: u8) -> Option<Self> {
        if byte & 0x07 == 0 {
            Some(Self(byte))
        } else {
            None
        }
    }
}

/// Beside the fate it will end with, the byte of a standing get some peer of which will send no
/// Final ([`GetFate::Lost`], [`GetFate::Unasked`], [`GetFate::Unlinked`]), or that lost a reply
/// ([`GetFate::Short`]), or may have ([`GetFate::Holed`]): read as standing, so the get goes on for the others, and as that fate once
/// none is left.
const CUT: u8 = 0x10;

/// In [`RepliesSaid`]: a message of a node that owes the get a Final was lost, a reply it may have been,
/// and no reply was let through since.
#[cfg(feature = "reply-loss-marks")]
const LOST_SINCE: u8 = 0x02;

/// In [`RepliesSaid`]: the call begun for the get's last reply let through hands it as one that came after
/// such a loss ([`crate::reply_sink::ReplyRef::after_loss`]).
#[cfg(feature = "reply-loss-marks")]
const HANDS_AFTER: u8 = 0x04;

/// In [`RepliesSaid`] of a query, beside [`HANDS_AFTER`]: what was lost was the node's that answers with that
/// reply ([`LostBefore::OfResponder`]). A snapshot says another thing by the bit ([`TOKENS_LEFT`]).
#[cfg(feature = "reply-loss-marks")]
const HANDS_AFTER_ITS: u8 = 0x80;

/// In [`RepliesSaid`], beside the bytes of what the get is short of ([`ShortOf::CUT`],
/// [`ShortOf::UNASKED`], [`ShortOf::HOLED`]): the get goes on for the room of links that had none for its
/// request, whose legs it owes as if they were asked ([`GetRow::waits_for_room`]).
#[cfg(feature = "reply-loss-marks")]
const WAITS_ROOM: u8 = 0x40;

/// In [`RepliesSaid`]: the issue of a snapshot left the tokens its session knows that it had yet to hand
/// it to the thread that ends the call of it that ran ([`GetRow::tokens_left`]). A query's says another
/// thing by the bit.
#[cfg(feature = "liveliness-get")]
const TOKENS_LEFT: u8 = 0x80;

#[cfg(all(feature = "liveliness-get", feature = "reply-loss-marks"))]
const _: () = assert!(
    TOKENS_LEFT
        & (1 | LOST_SINCE
            | HANDS_AFTER
            | WAITS_ROOM
            | ShortOf::CUT.0
            | ShortOf::UNASKED.0
            | ShortOf::HOLED.0)
        == 0,
    "each word of the byte has bits of its own"
);

/// What a get's row says of its replies: whether they are handed with their timestamps
/// (`entity-timestamp-opt-in`), read once as the get is asked, whether some are left to be handed
/// ([`TOKENS_LEFT`]), and in a build a reader of it is in what a loss says of them ([`LOST_SINCE`],
/// [`HANDS_AFTER`]) and what the get is short of so far ([`ShortOf`], [`WAITS_ROOM`]), written with the
/// session held and read by the call that runs.
pub(super) struct RepliesSaid(AtomicU8);

impl RepliesSaid {
    /// Of a new get.
    pub(super) fn new(expose: bool) -> Self {
        Self(AtomicU8::new(u8::from(expose)))
    }

    #[inline(always)]
    fn shows_time(&self) -> bool {
        self.has(1)
    }

    #[inline(always)]
    fn has(&self, mark: u8) -> bool {
        self.0.load(Ordering::Relaxed) & mark != 0
    }

    /// Write `mark`, with the session held: whether it stood.
    #[cfg(any(feature = "reply-loss-marks", feature = "liveliness-get"))]
    #[inline(always)]
    fn set(&self, mark: u8, on: bool) -> bool {
        let said = self.0.load(Ordering::Relaxed);
        let mark_now = if on { mark } else { 0 };
        self.0.store(said & !mark | mark_now, Ordering::Relaxed);
        said & mark != 0
    }

    /// What the get is short of so far, but for the links whose room it waits for.
    #[cfg(feature = "reply-loss-marks")]
    fn short(&self) -> ShortOf {
        let said = self.0.load(Ordering::Relaxed);
        let facts = ShortOf::CUT.0 | ShortOf::UNASKED.0 | ShortOf::HOLED.0;
        let short = ShortOf(said & facts);
        if short == ShortOf::HOLED && said & LOST_SINCE == 0 {
            ShortOf::HOLED_EARLIER
        } else {
            short
        }
    }
}

/// The byte of a standing get that will end [`GetFate::Unlinked`] if nobody answers it.
const UNLINKED: u8 = CUT | GetFate::Unlinked as u8;

/// Whether a get of this build may tell its caller that it ended short of a Final
/// (`get-tells-cut-short`): what a build that never does keeps nothing for.
pub const MAY_TELL_CUT: bool = {
    use crate::policy::GetTellsCutShort;
    use crate::policy_binding::PolicyValue;
    <GetTellsCutShort as PolicyValue>::DOMAIN.contains_index(GetTellsCutShort::On as usize)
};

impl GetFate {
    /// The fate whose byte is `byte`; a byte no fate writes reads as standing.
    const fn of(byte: u8) -> Self {
        match byte {
            1 => Self::Answered,
            2 => Self::TimedOut,
            3 => Self::Cancelled,
            4 => Self::Refused,
            5 => Self::Closed,
            6 => Self::Lost,
            7 => Self::Unasked,
            8 => Self::Short,
            9 => Self::Unlinked,
            10 => Self::Holed,
            _ => Self::Standing,
        }
    }

    /// Whether a get of this fate still hands what it holds: one that stands, or one its answer, its
    /// deadline or a face's end ended, and not one that was stopped.
    pub const fn hands(self) -> bool {
        matches!(
            self,
            Self::Standing
                | Self::Answered
                | Self::TimedOut
                | Self::Lost
                | Self::Unasked
                | Self::Short
                | Self::Unlinked
                | Self::Holed
        )
    }

    /// Whether a get of this fate ended with no stop of its caller's and short of a Final of a face
    /// it was asked of, or was to be, or of a reply, or of a message that may have been one: its
    /// replies may not be all there are.
    pub const fn cut_short(self) -> bool {
        matches!(
            self,
            Self::TimedOut
                | Self::Lost
                | Self::Unasked
                | Self::Short
                | Self::Unlinked
                | Self::Holed
        )
    }

    /// Whether a get of this fate may be given `next`: an answer, a deadline, a face's end or the
    /// close ends only a standing get, so why a get ended is what ended it first; a cancel or a
    /// refusal stops any get not stopped already, what it holds unhanded; and nothing makes a get
    /// stand again.
    const fn takes(self, next: Self) -> bool {
        match next {
            Self::Standing => false,
            Self::Answered
            | Self::TimedOut
            | Self::Lost
            | Self::Unasked
            | Self::Short
            | Self::Unlinked
            | Self::Holed
            | Self::Closed => {
                matches!(self, Self::Standing)
            }
            Self::Cancelled | Self::Refused => self.hands(),
        }
    }
}

/// The fate of a get as its row keeps it: written with the session held, read by the calls of its
/// callback with no lock held.
pub(super) struct FateCell(AtomicU8);

impl FateCell {
    pub(super) fn standing() -> Self {
        Self(AtomicU8::new(GetFate::Standing as u8))
    }

    fn get(&self) -> GetFate {
        GetFate::of(self.0.load(Ordering::Acquire))
    }

    fn set(&self, fate: GetFate) {
        self.0.store(fate as u8, Ordering::Release);
    }

    /// The fate a standing get ends with once no leg is left: answered, or the one a peer of it that
    /// sends no Final left it ([`CUT`]).
    fn over(&self) -> GetFate {
        if MAY_TELL_CUT {
            let byte = self.0.load(Ordering::Relaxed);
            if byte & CUT != 0 {
                return GetFate::of(byte & (CUT - 1));
            }
        }
        GetFate::Answered
    }
}

/// Of a snapshot, that each of the session's own tokens was handed to it ([`GetRow::own_tokens_handed`]):
/// one past no row the build's table of entities holds.
#[cfg(feature = "liveliness-get")]
const OWN_TOKENS_HANDED: u16 = u16::MAX;

#[cfg(feature = "liveliness-get")]
const _: () = assert!(
    super::SUBSCRIBER_ROWS < OWN_TOKENS_HANDED as usize,
    "a row of the table of entities is one the own tokens' walk cannot name"
);

/// Whether the member `node` of the group at place `at`, whose records are handed under the tag
/// `sender`, owes a get its Final, by its column `owed` and the `answerer` it is narrowed to: `None` for
/// one the column tells apart from no other. What a get's row and one taken out of it
/// ([`super::TakenGet::owes_member`]) are read by.
#[cfg(feature = "session-multicast")]
pub(super) fn member_owes(
    owed: &impl crate::get_legs::LegColumn,
    #[cfg(feature = "addressed-gets")] answerer: Option<&crate::session_zid::SessionZid>,
    at: usize,
    sender: u64,
    node: &[u8],
) -> Option<bool> {
    #[cfg(feature = "addressed-gets")]
    if answerer.is_some_and(|only| !crate::peer_target::names_node(only.as_slice(), node)) {
        return Some(false);
    }
    #[cfg(not(feature = "addressed-gets"))]
    let _ = node;
    owed.member_owes(at, sender)
}

/// How a get judges the replies it takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Judged {
    /// By the key it was asked on, where its row keeps one, and consolidated so.
    By(ConsolidationMode),
    /// Not at all, though its row keeps the key it was asked on: a snapshot whose session hands each token
    /// that answers it ([`crate::reply_acceptance::ReplyAcceptance::Unjudged`]).
    #[cfg(feature = "liveliness-get")]
    NotAtAll,
}

const _: () = assert!(
    core::mem::size_of::<Judged>() == core::mem::size_of::<ConsolidationMode>(),
    "a row takes no byte more for it"
);

impl Judged {
    /// How a get that accepts `accept` and consolidates by `mode` does.
    pub(super) fn of(
        accept: crate::reply_acceptance::ReplyAcceptance<'_>,
        mode: ConsolidationMode,
    ) -> Self {
        match accept {
            #[cfg(feature = "liveliness-get")]
            crate::reply_acceptance::ReplyAcceptance::Unjudged(_) => Self::NotAtAll,
            _ => Self::By(mode),
        }
    }

    /// How the replies are consolidated.
    pub(super) const fn mode(self) -> ConsolidationMode {
        match self {
            Self::By(mode) => mode,
            #[cfg(feature = "liveliness-get")]
            Self::NotAtAll => ConsolidationMode::None,
        }
    }
}

/// How a get whose owner counts its time from the last answer ([`GetsOwner::of_column`]) waits for one
/// that may lie behind something else on its link: a link brings what its peer sent in the order it was
/// sent, so an answer behind a message longer in coming than the get waits is late through no fault of
/// whoever answers. Each wait in which a part of such a message came is given once more, and no more than
/// `Self::WAITS` between two answers, as a peer that sends and never answers may send without end. A
/// build that reads no part of a message gives none.
///
/// Kept beside the owner's patience, in bytes its name leaves free, and no part of the name: any two are
/// equal.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct AnswersBehind(#[cfg(feature = "reply-loss-marks")] u8);

#[cfg(feature = "reply-loss-marks")]
impl AnswersBehind {
    /// The waits given after the first: ten in all, as long as an advanced subscriber holds live samples
    /// for a history that does come.
    const WAITS: u8 = 9;

    /// A part of something else came since the last answer, or since the last wait given.
    const CAME: u8 = 0x80;

    /// A part of something else came.
    pub(super) fn comes(&mut self) {
        self.0 |= Self::CAME;
    }

    /// What stands once the wait that is over is given again: `None` where it is not.
    pub(super) fn waits_on(self) -> Option<Self> {
        let given = self.0 & !Self::CAME;
        (self.0 != given && given < Self::WAITS).then_some(Self(given.saturating_add(1)))
    }

    /// What stands where an answer for a get asked before puts this one off.
    pub(super) fn answered_ahead(self) -> Self {
        Self(self.0 & Self::CAME)
    }
}

impl PartialEq for AnswersBehind {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for AnswersBehind {}

#[cfg(not(feature = "reply-loss-marks"))]
impl AnswersBehind {
    pub(super) fn waits_on(self) -> Option<Self> {
        None
    }

    pub(super) fn answered_ahead(self) -> Self {
        self
    }
}

/// A get the session waits on, every column of it in one row: the key its replies must
/// intersect, how they are consolidated over every leg, which faces still owe their Final, when
/// it ends unanswered, how it stands, whether a reply is
/// handed with its timestamp, whom it was asked for, and the callback. The request id its legs carry
/// is its handle's ([`super::request_of`]) but where a link keeps the session to a narrower one.
pub struct GetRow<Key, Cb, L> {
    /// The key the get was asked on; `None` for a query that takes a reply on any key (zenoh-pico's
    /// `_anyke`).
    pub(super) gate: Option<Key>,
    /// How each reply is judged, whatever leg it comes by.
    pub(super) mode: Judged,
    /// The faces whose legs owe it a Final: what the get waits on.
    pub(super) owed: L,
    /// Its deadline in the driver's clock, `u64::MAX` for a get that waits with none.
    pub(super) until: u64,
    pub(super) fate: FateCell,
    /// What is said of its replies ([`RepliesSaid`]).
    pub(super) replies: RepliesSaid,
    /// Of a query, the request id its legs carry that is not its handle's
    /// (`crate::wire_id::NarrowRequests`), 0 for one that carries its handle's ([`Self::narrow`]).
    /// Of a snapshot, how far the session's own tokens were handed to it: 0 where they do not
    /// answer it, one past the row of the table of entities they are read on from, and
    /// [`OWN_TOKENS_HANDED`] ([`Self::own_tokens_ahead`]).
    pub(super) beside: u16,
    /// Its place in the order the session's gets were asked in, which wraps.
    pub(super) asked: u16,
    /// The millisecond an answer came for it last, or for one asked before it that is over, as
    /// [`super::SessionTables::time_out_gets`] reads the clock; 0 for none.
    pub(super) heard: u32,
    /// The Interest id a liveliness snapshot is asked under; 0 for a query.
    #[cfg(feature = "liveliness-get")]
    pub(super) interest: crate::wire_id::InterestId,
    /// The replies it holds back, a chain of the rows of the tables' hold.
    #[cfg(feature = "storage-profile")]
    pub(super) held: crate::reply_hold::HeldChainCell,
    /// The one node whose replies and Final the get takes; `None` for every face it owes a leg.
    #[cfg(feature = "addressed-gets")]
    pub(super) answerer: Option<crate::session_zid::SessionZid>,
    /// What completes the timestamp stack of each reply as it is admitted, ahead of the
    /// consolidation that may hold it, when the get's options state it.
    #[cfg(feature = "pubsub-ts-stack")]
    pub(super) arrival: Option<crate::reply_sink::ReplyArrival>,
    /// Whom the get was asked for, which an end of that owner's gets picks it by
    /// ([`super::GetsPicked::Owner`]); `None` for a get of no owner.
    pub(super) owner: Option<GetsOwner>,
    pub(super) callback: Cb,
}

impl<Key: fmt::Debug, Cb: fmt::Debug, L: fmt::Debug> fmt::Debug for GetRow<Key, Cb, L> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GetRow")
            .field("gate", &self.gate)
            .field("mode", &self.mode)
            .field("owed", &self.owed)
            .field("until", &self.until)
            .field("fate", &self.fate.get())
            .field("expose", &self.exposes())
            .field("owner", &self.owner)
            .field("callback", &self.callback)
            .finish_non_exhaustive()
    }
}

impl<Key, Cb, L> GetRow<Key, Cb, L> {
    /// A standing query's row: its gate, consolidation, legs owed, deadline, whether its replies
    /// show their timestamps, and its callback. It names no snapshot's
    /// Interest, holds no reply, takes every face's answers and completes no stack until told
    /// otherwise.
    pub fn new(
        gate: Option<Key>,
        mode: ConsolidationMode,
        owed: L,
        until: u64,
        expose: bool,
        callback: Cb,
    ) -> Self {
        Self {
            gate,
            mode: Judged::By(mode),
            owed,
            until,
            fate: FateCell::standing(),
            replies: RepliesSaid::new(expose),
            beside: 0,
            asked: 0,
            heard: 0,
            #[cfg(feature = "liveliness-get")]
            interest: 0,
            #[cfg(feature = "storage-profile")]
            held: crate::reply_hold::HeldChainCell::default(),
            #[cfg(feature = "addressed-gets")]
            answerer: None,
            #[cfg(feature = "pubsub-ts-stack")]
            arrival: None,
            owner: None,
            callback,
        }
    }

    /// The row as a liveliness snapshot's, asked under `interest`, a nonzero id.
    #[cfg(feature = "liveliness-get")]
    pub fn asked_under(self, interest: crate::wire_id::InterestId) -> Self {
        Self { interest, ..self }
    }

    /// The row as a get that takes its replies and Final from `answerer` alone.
    #[cfg(feature = "addressed-gets")]
    pub fn answered_only_by(self, answerer: Option<crate::session_zid::SessionZid>) -> Self {
        Self { answerer, ..self }
    }

    /// What may hold up the next answer of a get whose owner waits on its last; `None` of any other.
    pub(super) fn behind_mut(&mut self) -> Option<&mut AnswersBehind> {
        match &mut self.owner {
            Some(GetsOwner(Owner::Column { behind, .. })) => Some(behind),
            _ => None,
        }
    }

    /// An answer came at the millisecond `at`.
    #[cfg(feature = "storage-profile")]
    pub(super) fn hear_answer(&mut self, at: u32) {
        self.heard = at;
        if let Some(behind) = self.behind_mut() {
            *behind = AnswersBehind::default();
        }
    }

    /// Whom the get was asked for; `None` for a get of no owner.
    pub fn owner(&self) -> Option<GetsOwner> {
        self.owner
    }

    /// Whether it is a query's, answered by Responses; a liveliness snapshot's is answered by
    /// tokens.
    pub fn is_query(&self) -> bool {
        self.is_of(GetKind::Query)
    }

    /// Whether it is a get of `kind`. A build with no liveliness get asks queries alone.
    pub fn is_of(&self, kind: GetKind) -> bool {
        // No entity id is 0, so a snapshot's row holds a nonzero id.
        #[cfg(feature = "liveliness-get")]
        {
            (self.interest != 0) == (kind == GetKind::Snapshot)
        }
        #[cfg(not(feature = "liveliness-get"))]
        {
            kind == GetKind::Query
        }
    }

    /// Whether it is a snapshot that stands.
    #[cfg(feature = "session-multicast")]
    pub(super) fn stands_as_snapshot(&self) -> bool {
        self.is_of(GetKind::Snapshot) && self.fate() == GetFate::Standing
    }

    /// Whether the face at place `at` owes the get a Final, and where a group's member is named by the
    /// tag `sender` (0 for a link's peer), whether that member may be one that does
    /// (`crate::get_legs::LegColumn::member_owes`).
    #[cfg(feature = "storage-profile")]
    pub(super) fn owes_from(&self, at: usize, sender: u64) -> bool
    where
        L: crate::get_legs::LegColumn,
    {
        #[cfg(feature = "session-multicast")]
        let over = self.owed.member_owes(at, sender) == Some(false);
        #[cfg(not(feature = "session-multicast"))]
        let over = {
            let _ = sender;
            false
        };
        !over && self.owed.owes(at)
    }

    /// Whether the member `node` of the group at place `at`, tagged `sender`, owes the get its Final
    /// ([`member_owes`]).
    #[cfg(feature = "session-multicast")]
    pub(super) fn owes_member(&self, at: usize, sender: u64, node: &[u8]) -> Option<bool>
    where
        L: crate::get_legs::LegColumn,
    {
        member_owes(
            &self.owed,
            #[cfg(feature = "addressed-gets")]
            self.answerer.as_ref(),
            at,
            sender,
            node,
        )
    }

    /// Whether a reply or a Final that came from `member`, the member of a group that sent it, is
    /// one the get takes: any where the get names no node, and in a build that names none.
    pub fn answered_by(&self, member: Option<&[u8]>) -> bool {
        #[cfg(feature = "addressed-gets")]
        {
            self.answerer.is_none_or(|node| {
                member.is_some_and(|member| crate::peer_target::names_node(node.as_slice(), member))
            })
        }
        #[cfg(not(feature = "addressed-gets"))]
        {
            let _ = (self, member);
            true
        }
    }

    /// How its replies are consolidated.
    pub fn mode(&self) -> ConsolidationMode {
        self.mode.mode()
    }

    /// The faces its legs are owed a Final by.
    pub fn owed(&self) -> &L {
        &self.owed
    }

    /// The faces its legs are owed a Final by, to owe or settle a leg.
    pub fn owed_mut(&mut self) -> &mut L {
        &mut self.owed
    }

    /// Whether it keeps replies back, or what it was handed.
    #[cfg(all(feature = "storage-profile", feature = "liveliness-get"))]
    pub fn keeps(&self) -> bool {
        !self.held.get().is_empty()
    }

    /// When a standing get ends unanswered, in the driver's clock; `u64::MAX` for never.
    pub fn deadline(&self) -> u64 {
        self.until
    }

    /// How it stands, read with no lock held.
    pub fn fate(&self) -> GetFate {
        self.fate.get()
    }

    /// Give the get `fate`, with the session held: an answer, a deadline or the close ends a standing
    /// get, a cancel or a refusal ends any get not stopped already. Whether it took; a fate refused
    /// leaves the row as it stood.
    pub fn give_fate(&self, fate: GetFate) -> bool {
        let took = self.fate.get().takes(fate);
        if took {
            self.fate.set(fate);
        }
        took
    }

    /// A peer of the standing get will send it no Final, or a reply of one was lost, for `why`, with
    /// the session held: what the get reads of its end once its last leg is gone, the first such word
    /// alone ([`Self::over`]), and all of them beside it where the build keeps them ([`Self::short`]). That a link was still to be opened gives way to any other, as an answer
    /// takes it back ([`Self::answered`]) and must take back nothing else.
    pub(super) fn cut(&self, why: GetFate) {
        self.cut_for(why, false);
    }

    /// [`Self::cut`], what was lost being kept of the one node it was of (`apart`) where it was: the reply
    /// after it is that one's next.
    fn cut_for(&self, why: GetFate, apart: bool) {
        #[cfg(not(feature = "reply-loss-marks"))]
        let _ = apart;
        let fate = &self.fate.0;
        let byte = fate.load(Ordering::Relaxed);
        if MAY_TELL_CUT && (byte == GetFate::Standing as u8 || byte == UNLINKED) {
            fate.store(CUT | why as u8, Ordering::Relaxed);
        }
        #[cfg(feature = "reply-loss-marks")]
        if MAY_TELL_CUT && GetFate::of(byte) == GetFate::Standing {
            let short = ShortOf::of(why);
            // The next reply let through comes after it, whatever cut the get first.
            let lost = if short.has(ShortOf::HOLED) && !apart {
                LOST_SINCE
            } else {
                0
            };
            self.replies.set(short.0 | lost, true);
        }
    }

    /// What the answer of the get is short of, all it was cut for among it, whichever cut it first, where
    /// the build keeps that; nothing for a get its caller or its session stopped. That its links were
    /// still to be opened takes nothing from what the others answered.
    pub fn short(&self) -> ShortOf {
        let fate = self.fate();
        #[cfg(feature = "reply-loss-marks")]
        if fate.hands() {
            let short = self.replies.short();
            return if fate == GetFate::TimedOut {
                short.with(ShortOf::TIMED_OUT)
            } else {
                short
            };
        }
        ShortOf::of(fate)
    }

    /// Whether the get goes on for the room of links that had none for its request: the legs it owes them
    /// are of no Final to come.
    #[cfg(feature = "reply-loss-marks")]
    pub fn waits_for_room(&self) -> bool {
        self.replies.has(WAITS_ROOM)
    }

    /// Whether one of those links has room now, or refused the request: the get ends with the legs of
    /// such links alone.
    #[cfg(feature = "reply-loss-marks")]
    pub(super) fn room_came(&self) -> bool {
        self.waits_for_room() && self.replies.has(ShortOf::UNASKED.0)
    }

    /// The answer of the get, over or about to be taken, is short of `some` whatever ended it, with the
    /// session held.
    #[cfg(feature = "reply-loss-marks")]
    pub(super) fn is_short_of(&self, some: ShortOf) {
        self.replies.set(some.0, true);
    }

    /// The get does from here on ([`Self::waits_for_room`]), with the session held.
    #[cfg(feature = "reply-loss-marks")]
    pub(super) fn wait_for_room(&self) {
        self.replies.set(WAITS_ROOM, true);
    }

    /// An answer of the standing get came, a sample or an error, with the session held: its end says
    /// no more that a link was still to be opened as it was asked ([`GetFate::Unlinked`]).
    #[cfg(feature = "storage-profile")]
    pub(super) fn answered(&self) {
        let fate = &self.fate.0;
        if MAY_TELL_CUT && fate.load(Ordering::Relaxed) == UNLINKED {
            fate.store(GetFate::Standing as u8, Ordering::Relaxed);
        }
    }

    /// Whether a face the get was to be asked of was not asked, or a reply of one was lost or may have
    /// been: what a face that owes it no Final sent may not be all it had to say. A link that ended takes
    /// nothing from another face's.
    #[cfg(feature = "reply-loss-marks")]
    pub(super) fn lacks_some(&self) -> bool {
        let lacks = ShortOf::UNASKED.0 | ShortOf::HOLED.0 | WAITS_ROOM;
        self.replies.has(lacks)
    }

    /// A reply of the standing get was lost, or a message that may have been one, of the face at place `at`
    /// or of the member of a group there tagged `sender`, with the session held. Kept as that member's alone
    /// where the get keeps such apart and its node stands nowhere else there (`alone`): one that says what
    /// follows from another address may say it under another tag.
    #[cfg(feature = "storage-profile")]
    pub(super) fn lose_reply(&mut self, at: usize, sender: u64, alone: bool)
    where
        L: crate::get_legs::LegColumn,
    {
        #[cfg(all(feature = "session-multicast", feature = "reply-loss-marks"))]
        let apart = MAY_TELL_CUT && alone && self.owed.lose_of(at, sender);
        #[cfg(not(all(feature = "session-multicast", feature = "reply-loss-marks")))]
        let apart = {
            let _ = (at, sender, alone);
            false
        };
        self.cut_for(GetFate::Holed, apart);
    }

    /// A reply that came from the face at place `at`, or from the member of a group there tagged `sender`, is
    /// let through, with the session held: what was lost before it ([`Self::lose_reply`]), which no later
    /// one is told. `is_its` says whether its sample is of the member's own node, where it says of whose.
    ///
    /// From the first that is of another node on, what one member loses may be of any node's, and is kept
    /// apart no more: what was lost before is told again with that one.
    #[cfg(feature = "storage-profile")]
    pub(super) fn passes_loss(&mut self, at: usize, sender: u64, is_its: Option<bool>) -> LostBefore
    where
        L: crate::get_legs::LegColumn,
    {
        #[cfg(all(feature = "session-multicast", feature = "reply-loss-marks"))]
        let (joined, of_its) = {
            let lost = self.replies.has(ShortOf::HOLED.0);
            let ended = is_its == Some(false) && self.owed.end_marks(at).is_some();
            (ended && lost, lost && self.owed.take_loss_of(at, sender))
        };
        #[cfg(not(all(feature = "session-multicast", feature = "reply-loss-marks")))]
        let (joined, of_its) = {
            let _ = (at, sender);
            (false, false)
        };
        #[cfg(feature = "reply-loss-marks")]
        let of_any = self.replies.set(LOST_SINCE, false) | joined;
        #[cfg(not(feature = "reply-loss-marks"))]
        let of_any = joined;
        match (of_any, of_its) {
            (false, false) => LostBefore::Nothing,
            (false, true) if is_its == Some(true) => LostBefore::OfResponder,
            _ => LostBefore::OfAny,
        }
    }

    /// The get is about to end, or keeps what was lost of a member of the group at place `at` apart no more
    /// for one: what was lost of a node and no reply of its followed is so of the get, with the session held.
    #[cfg(all(feature = "session-multicast", feature = "reply-loss-marks"))]
    pub(super) fn joins_losses(&mut self, at: Option<usize>)
    where
        L: crate::get_legs::LegColumn,
    {
        let lost = match at {
            Some(at) => self.owed.end_marks(at) == Some(true),
            None => self.owed.lost_some(),
        };
        if lost {
            self.replies.set(LOST_SINCE, true);
        }
    }

    /// Say what was lost before the reply the call begun now is to hand ([`Self::passes_loss`]), with the
    /// session held.
    #[cfg(feature = "storage-profile")]
    pub(super) fn hands_after_loss(&self, after: LostBefore) {
        #[cfg(feature = "reply-loss-marks")]
        {
            self.replies.set(HANDS_AFTER, after != LostBefore::Nothing);
            if self.is_query() {
                let its = after == LostBefore::OfResponder;
                self.replies.set(HANDS_AFTER_ITS, its);
            }
        }
        #[cfg(not(feature = "reply-loss-marks"))]
        let _ = after;
    }

    /// What was lost before the reply the call that runs hands (`Self::hands_after_loss`).
    #[cfg(feature = "reply-loss-marks")]
    pub fn after_loss(&self) -> LostBefore {
        if !self.replies.has(HANDS_AFTER) {
            LostBefore::Nothing
        } else if self.is_query() && self.replies.has(HANDS_AFTER_ITS) {
            LostBefore::OfResponder
        } else {
            LostBefore::OfAny
        }
    }

    /// The fate a standing get with no leg left ends with, what cut it first on the way read off its byte.
    pub(super) fn over(&self) -> GetFate {
        self.fate.over()
    }

    /// Whether a reply is handed with its timestamp.
    pub fn exposes(&self) -> bool {
        self.shows_time() || !crate::timestamp_visibility::HIDES
    }

    /// Whether the get was asked to show its replies' timestamps.
    pub(super) fn shows_time(&self) -> bool {
        self.replies.shows_time()
    }

    /// The request id a query's legs carry that is not its handle's, 0 for one whose legs carry
    /// its handle's and for a snapshot, which no request asks.
    pub(super) fn narrow(&self) -> u16 {
        if self.is_query() {
            self.beside
        } else {
            0
        }
    }

    /// The row of the table of entities the session's own tokens are read on from for a snapshot
    /// they answer (`SessionTables::answer_by_own_tokens`), whichever thread hands the next;
    /// `None` once every one was handed, and for a get they do not answer.
    #[cfg(feature = "liveliness-get")]
    pub fn own_tokens_ahead(&self) -> Option<usize> {
        match self.beside {
            0 | OWN_TOKENS_HANDED => None,
            _ if self.is_query() => None,
            past => Some(usize::from(past).wrapping_sub(1)),
        }
    }

    /// Whether the session's own tokens answered the get, a snapshot, each of them handed by now.
    #[cfg(feature = "liveliness-get")]
    pub fn own_tokens_handed(&self) -> bool {
        self.beside == OWN_TOKENS_HANDED && !self.is_query()
    }

    /// Whether the tokens its session knows are left to be handed to the get, a snapshot, by the thread
    /// that ends a call of it, with the legs they are owed on to end after them
    /// (`SessionTables::leave_tokens`).
    #[cfg(feature = "liveliness-get")]
    pub fn tokens_left(&self) -> bool {
        !self.is_query() && self.replies.has(TOKENS_LEFT)
    }

    /// Say whether they are, with the session held.
    #[cfg(feature = "liveliness-get")]
    pub(super) fn leave_tokens(&self, left: bool) {
        self.replies.set(TOKENS_LEFT, left);
    }

    /// The session's own tokens answer the get, a snapshot, those of the rows before `from` handed;
    /// every one where `from` names no row.
    #[cfg(feature = "liveliness-get")]
    pub(super) fn hand_own_tokens_from(&mut self, from: Option<usize>) {
        if !self.is_query() {
            self.beside = from
                .and_then(|row| u16::try_from(row.checked_add(1)?).ok())
                .unwrap_or(OWN_TOKENS_HANDED);
        }
    }

    /// The Interest id a snapshot is asked under, 0 for a query.
    #[cfg(feature = "liveliness-get")]
    pub fn interest(&self) -> crate::wire_id::InterestId {
        self.interest
    }

    /// The replies it holds back.
    #[cfg(feature = "storage-profile")]
    pub fn held(&self) -> crate::reply_hold::HeldChain {
        self.held.get()
    }

    /// What completes the stack of each of its replies as it is admitted, if anything.
    #[cfg(feature = "pubsub-ts-stack")]
    pub fn arrival(&self) -> Option<&crate::reply_sink::ReplyArrival> {
        self.arrival.as_ref()
    }

    /// Its callback.
    pub fn callback(&self) -> &Cb {
        &self.callback
    }

    /// Its callback, the row let go of.
    pub fn into_callback(self) -> Cb {
        self.callback
    }
}

impl<Key, Cb: crate::row_callback::RowCallback, Lt: RowLatch, L> GetRow<Key, Latched<Cb, Lt>, L> {
    /// Begin a call of the get's callback, with the tables held: the call names the whole row,
    /// so what it reads of the get (how it stands, whether it shows timestamps) it reads where the
    /// row lies. `None` as [`Latched::begin`] says.
    #[inline]
    pub fn begin(&self) -> Option<RowCall<Self>> {
        self.callback.begin().map(|call| call.within(self))
    }
}

// A call begun on a get's row ends on the latch of its callback.
impl<Key, Cb, Lt: RowLatch, L> LatchedRow for GetRow<Key, Latched<Cb, Lt>, L> {
    type Latch = Lt;

    #[inline]
    fn latch(&self) -> &Lt {
        self.callback.latch()
    }
}

impl<Key: KeyBacking, Cb, L> GetRow<Key, Cb, L> {
    /// The key a reply must intersect, `None` when any key is taken.
    pub fn gate(&self) -> Option<&str> {
        match self.mode {
            Judged::By(_) => self.gate.as_ref().map(KeyBacking::as_str),
            #[cfg(feature = "liveliness-get")]
            Judged::NotAtAll => None,
        }
    }

    /// The key the get, a snapshot, was asked on, which the tokens its session knows are read by.
    #[cfg(feature = "liveliness-get")]
    pub fn asked_key(&self) -> Option<&str> {
        self.gate.as_ref().map(KeyBacking::as_str)
    }

    /// Whether `reply` is one of this get's to hand its callback: an Err always, a Put or a Del
    /// on a key the gate intersects.
    pub fn admits(&self, reply: &crate::reply_sink::ReplyRef<'_>) -> bool {
        crate::reply_acceptance::admits_reply(self.gate(), reply)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::get_legs::OwedLegs;

    type Row = GetRow<heapless::String<16>, u32, OwedLegs<1, 0>>;

    fn row(gate: Option<&str>) -> Row {
        let gate = gate.map(|text| {
            let mut key = heapless::String::new();
            key.push_str(text).unwrap();
            key
        });
        GetRow::new(
            gate,
            ConsolidationMode::Latest,
            OwedLegs::default(),
            100,
            true,
            7,
        )
    }

    #[test]
    fn a_new_row_stands_and_reads_back_what_it_was_asked_with() {
        let row = row(Some("a/*"));
        assert_eq!(row.fate(), GetFate::Standing);
        assert!(row.fate().hands());
        assert_eq!(row.gate(), Some("a/*"));
        assert_eq!(row.mode(), ConsolidationMode::Latest);
        assert_eq!(row.deadline(), 100);
        assert!(row.exposes());
        assert!(row.is_query());
        assert!(!row.is_of(GetKind::Snapshot));
        assert_eq!(*row.callback(), 7);
        assert_eq!(row.into_callback(), 7);
    }

    #[test]
    fn a_row_of_no_gate_names_no_key() {
        assert_eq!(row(None).gate(), None);
    }

    #[test]
    fn an_answer_ends_a_standing_get_which_still_hands_and_ends_no_second_time() {
        let row = row(None);
        assert!(row.give_fate(GetFate::Answered));
        assert_eq!(row.fate(), GetFate::Answered);
        assert!(row.fate().hands());
        assert!(!row.give_fate(GetFate::TimedOut));
        assert_eq!(row.fate(), GetFate::Answered);
    }

    #[test]
    fn a_cancel_stops_a_get_its_answer_ended_and_nothing_replaces_it() {
        let row = row(None);
        assert!(row.give_fate(GetFate::Answered));
        assert!(row.give_fate(GetFate::Cancelled));
        assert_eq!(row.fate(), GetFate::Cancelled);
        assert!(!row.fate().hands());
        assert!(!row.give_fate(GetFate::Closed));
        assert!(!row.give_fate(GetFate::Refused));
        assert_eq!(row.fate(), GetFate::Cancelled);
    }

    #[test]
    fn a_refusal_is_kept_whatever_end_comes_after() {
        let row = row(None);
        assert!(row.give_fate(GetFate::Refused));
        assert!(!row.give_fate(GetFate::Closed));
        assert!(!row.give_fate(GetFate::Answered));
        assert!(!row.give_fate(GetFate::TimedOut));
        assert_eq!(row.fate(), GetFate::Refused);
    }

    #[test]
    fn the_close_ends_a_standing_get_and_leaves_an_ended_one_its_own_end() {
        let standing = row(None);
        assert!(standing.give_fate(GetFate::Closed));
        assert_eq!(standing.fate(), GetFate::Closed);
        assert!(!standing.fate().hands());
        for ended in [
            GetFate::Answered,
            GetFate::TimedOut,
            GetFate::Lost,
            GetFate::Unasked,
            GetFate::Short,
            GetFate::Unlinked,
            GetFate::Holed,
        ] {
            let row = row(None);
            assert!(row.give_fate(ended));
            assert!(!row.give_fate(GetFate::Closed), "{ended:?}");
            assert_eq!(row.fate(), ended);
            assert!(row.fate().hands());
        }
    }

    #[test]
    fn nothing_makes_a_get_stand_again() {
        let row = row(None);
        assert!(!row.give_fate(GetFate::Standing));
        assert!(row.give_fate(GetFate::Answered));
        assert!(!row.give_fate(GetFate::Standing));
        assert_eq!(row.fate(), GetFate::Answered);
    }

    #[test]
    fn each_fate_reads_back_from_its_byte() {
        for fate in [
            GetFate::Standing,
            GetFate::Answered,
            GetFate::TimedOut,
            GetFate::Cancelled,
            GetFate::Refused,
            GetFate::Closed,
            GetFate::Lost,
            GetFate::Unasked,
            GetFate::Short,
            GetFate::Unlinked,
            GetFate::Holed,
        ] {
            assert_eq!(GetFate::of(fate as u8), fate);
            assert_eq!(GetFate::of(CUT | fate as u8), GetFate::Standing);
        }
        assert_eq!(GetFate::of(u8::MAX), GetFate::Standing);
    }

    /// A get a face left owing its Final stands on for its other faces and ends lost, not answered;
    /// a deadline that passes first ends it timed out, and a stop is written over either. One cut
    /// twice ends as the first cut says, but where that is that its links were still to be opened,
    /// which any other takes the place of. The CONTROL is the get no face left. Turned red by a cut
    /// that ends the get where others still owe, by an end that does not read it, or by a later cut
    /// written over the first.
    #[test]
    fn a_get_a_face_left_owing_its_final_ends_lost() {
        let whole = row(None);
        assert_eq!(whole.over(), GetFate::Answered, "CONTROL: no face left it");
        let left = row(None);
        left.cut(GetFate::Lost);
        assert_eq!(left.fate(), GetFate::Standing);
        if !MAY_TELL_CUT {
            assert_eq!(left.over(), GetFate::Answered);
            return;
        }
        assert_eq!(left.over(), GetFate::Lost);
        assert!(left.give_fate(GetFate::Lost));
        assert!(left.fate().hands() && left.fate().cut_short());
        assert!(!left.give_fate(GetFate::TimedOut));
        assert!(left.give_fate(GetFate::Cancelled));
        assert!(!left.fate().cut_short());
        for (first, then) in [
            (GetFate::Lost, GetFate::Unasked),
            (GetFate::Unasked, GetFate::Lost),
            (GetFate::Short, GetFate::Lost),
            (GetFate::Lost, GetFate::Unlinked),
            (GetFate::Lost, GetFate::Holed),
            (GetFate::Holed, GetFate::Short),
        ] {
            let both = row(None);
            both.cut(first);
            both.cut(then);
            assert_eq!(both.over(), first, "what cut it first");
            assert!(both.give_fate(first));
            assert!(both.fate().hands() && both.fate().cut_short());
        }
        for then in [
            GetFate::Lost,
            GetFate::Unasked,
            GetFate::Short,
            GetFate::Holed,
        ] {
            let both = row(None);
            both.cut(GetFate::Unlinked);
            both.cut(then);
            assert_eq!(both.over(), then, "a link to be opened gives way");
        }
        let due = row(None);
        due.cut(GetFate::Lost);
        assert!(due.give_fate(GetFate::TimedOut));
        assert_eq!(due.fate(), GetFate::TimedOut);
    }

    /// A get is short of each thing it was cut for, in whichever order, and of its time beside, and stands
    /// as it did meanwhile; one a link was lost of alone lacks no part of another's answer. One its caller
    /// stopped is short of nothing, and one that is over is cut no more. Turned red by a word that hides
    /// another (`GetRow::cut`), or by one an ended get takes.
    #[cfg(feature = "reply-loss-marks")]
    #[test]
    fn a_get_is_short_of_each_thing_that_cut_it() {
        if !MAY_TELL_CUT {
            return;
        }
        let words = [
            (GetFate::Lost, ShortOf::CUT),
            (GetFate::Unasked, ShortOf::UNASKED),
            (GetFate::Short, ShortOf::HOLED),
            (GetFate::Holed, ShortOf::HOLED),
            (GetFate::Unlinked, ShortOf::NONE),
        ];
        for (first, of_first) in words {
            for (then, of_then) in words {
                let get = row(None);
                get.cut(first);
                assert_eq!(
                    get.lacks_some(),
                    !matches!(first, GetFate::Lost | GetFate::Unlinked)
                );
                get.cut(then);
                assert_eq!(get.fate(), GetFate::Standing);
                let both = of_first.with(of_then);
                assert!(both.has(of_first) && both.has(of_then));
                for (end, of_end) in [
                    (get.over(), ShortOf::NONE),
                    (GetFate::TimedOut, ShortOf::TIMED_OUT),
                ] {
                    let ended = row(None);
                    ended.cut(first);
                    ended.cut(then);
                    assert!(ended.give_fate(end));
                    assert_eq!(ended.short(), both.with(of_end), "{first:?}, {then:?}");
                    ended.cut(GetFate::Lost);
                    assert_eq!(ended.short(), both.with(of_end), "it is over");
                    assert!(ended.give_fate(GetFate::Cancelled));
                    assert_eq!(ended.short(), ShortOf::NONE, "its caller stopped it");
                }
            }
        }
    }

    /// The byte a set is kept as names it again, and one of a low bit names none. That nothing was lost
    /// past the last reply is said of a hole alone. Turned red by a union that keeps that beside another
    /// thing (`ShortOf::with`), or by a byte another end is kept as (`ShortOf::of_byte`).
    #[test]
    fn what_an_answer_is_short_of_is_kept_as_a_byte_of_its_own() {
        let earlier = ShortOf::HOLED_EARLIER;
        assert!(earlier.has(ShortOf::HOLED));
        assert_eq!(earlier.with(earlier), earlier);
        for one in [
            ShortOf::CUT,
            ShortOf::UNASKED,
            ShortOf::HOLED,
            ShortOf::TIMED_OUT,
        ] {
            assert_eq!(ShortOf::of_byte(one.byte()), Some(one));
            let both = one.with(earlier);
            assert_eq!(both, earlier.with(one));
            assert_eq!(both, one.with(ShortOf::HOLED), "{one:?}");
        }
        for low in 1..8 {
            assert_eq!(ShortOf::of_byte(ShortOf::CUT.byte() | low), None);
        }
    }

    /// A loss is told by the next reply let through and by none after, and by the end where none came past
    /// it; the call that hands that reply reads it though the get's end is given meanwhile. Turned red by
    /// an end that takes back what the call is to read, by a loss a later reply tells
    /// again, or by one told by a get that was cut for another reason first and hides that.
    #[cfg(feature = "reply-loss-marks")]
    #[test]
    fn a_loss_is_told_by_the_reply_after_it_or_by_the_end() {
        if !MAY_TELL_CUT {
            return;
        }
        for first in [None, Some(GetFate::Lost)] {
            let mut get = row(None);
            let passes = |get: &mut Row| get.passes_loss(0, 0, None);
            assert_eq!(passes(&mut get), LostBefore::Nothing, "CONTROL");
            let _ = first.map(|why| get.cut(why));
            get.cut(GetFate::Holed);
            let over = first.unwrap_or(GetFate::Holed);
            // Beside another thing the end says of a loss that there was one.
            let short = |past: ShortOf| first.map_or(past, |_| past.with(ShortOf::CUT));
            assert_eq!(get.over(), over);
            assert_eq!(get.fate(), GetFate::Standing);
            assert_eq!(passes(&mut get), LostBefore::OfAny);
            get.hands_after_loss(LostBefore::OfAny);
            assert_eq!(get.after_loss(), LostBefore::OfAny);
            assert_eq!(passes(&mut get), LostBefore::Nothing, "told once");
            let mut told = row(None);
            let _ = first.map(|why| told.cut(why));
            told.cut(GetFate::Holed);
            assert_eq!(passes(&mut told), LostBefore::OfAny);
            assert!(told.give_fate(told.over()));
            assert_eq!(told.short(), short(ShortOf::HOLED_EARLIER));
            get.cut(GetFate::Holed);
            let end = get.over();
            assert_eq!(end, over, "lost again");
            assert!(get.give_fate(end));
            assert_eq!(get.short(), short(ShortOf::HOLED));
            assert_eq!(get.fate(), end);
            let read = get.after_loss();
            assert_eq!(read, LostBefore::OfAny, "the call that runs reads it");
            get.hands_after_loss(LostBefore::Nothing);
            assert_eq!(get.after_loss(), LostBefore::Nothing);
            assert_eq!(get.fate(), end);
        }
    }

    /// An answer takes back that the get's links were still to be opened, and no other word of its
    /// end, whether the other came before the answer or after it; a get nobody answered keeps it,
    /// the CONTROL. Turned red by an answer that takes back every cut, or none.
    #[cfg(feature = "storage-profile")]
    #[test]
    fn an_answer_takes_back_that_the_links_were_still_to_be_opened() {
        if !MAY_TELL_CUT {
            return;
        }
        let nobody = row(None);
        nobody.cut(GetFate::Unlinked);
        assert_eq!(nobody.over(), GetFate::Unlinked, "CONTROL: nobody answered");
        let told = row(None);
        told.cut(GetFate::Unlinked);
        told.answered();
        assert_eq!(told.fate(), GetFate::Standing);
        assert_eq!(told.over(), GetFate::Answered);
        for why in [
            GetFate::Lost,
            GetFate::Unasked,
            GetFate::Short,
            GetFate::Holed,
        ] {
            for answer_first in [false, true] {
                let left = row(None);
                left.cut(GetFate::Unlinked);
                if answer_first {
                    left.answered();
                }
                left.cut(why);
                left.answered();
                assert_eq!(left.over(), why, "answer first: {answer_first}");
            }
        }
    }

    #[test]
    fn a_row_that_names_no_node_takes_every_answer() {
        let row = row(None);
        assert!(row.answered_by(None));
        assert!(row.answered_by(Some(&[1, 2, 3])));
    }

    /// A snapshot whose session hands each token that answers it takes one on another key than its own,
    /// which its row keeps all the same. CONTROL: the same row judging by its key. Turned red by a key
    /// kept that judges (`GetRow::gate`).
    #[cfg(feature = "liveliness-get")]
    #[test]
    fn a_key_kept_beside_no_judgement_refuses_no_reply() {
        let off = crate::declare::liveliness_get::token_reply(9, "b");
        let mut snapshot = row(Some("a")).asked_under(9);
        assert!(!snapshot.admits(&off), "CONTROL");
        snapshot.mode = Judged::NotAtAll;
        assert_eq!((snapshot.gate(), snapshot.asked_key()), (None, Some("a")));
        assert_eq!(snapshot.mode(), ConsolidationMode::None);
        assert!(snapshot.admits(&off));
    }

    #[cfg(feature = "liveliness-get")]
    #[test]
    fn a_row_asked_under_an_interest_is_a_snapshots() {
        let row = row(None).asked_under(9);
        assert_eq!(row.interest(), 9);
        assert!(row.is_of(GetKind::Snapshot));
        assert!(!row.is_query());
    }

    /// How far the own tokens were handed to a snapshot reads back at each row and past the last, and
    /// is no request id; a query's narrow id says nothing of own tokens, and none is written over it.
    /// Turned red by the one column read as either kind's whatever the get is (`GetRow::beside`).
    #[cfg(feature = "liveliness-get")]
    #[test]
    fn how_far_own_tokens_were_handed_and_a_narrow_id_share_a_column_apart() {
        let mut snapshot = row(None).asked_under(9);
        assert_eq!(snapshot.own_tokens_ahead(), None, "they do not answer it");
        assert!(!snapshot.own_tokens_handed());
        for from in [0, 1, super::super::SUBSCRIBER_ROWS] {
            snapshot.hand_own_tokens_from(Some(from));
            assert_eq!(snapshot.own_tokens_ahead(), Some(from));
            assert!(!snapshot.own_tokens_handed(), "{from}");
            assert_eq!(snapshot.narrow(), 0, "{from}");
        }
        assert!(!snapshot.tokens_left());
        snapshot.leave_tokens(true);
        assert!(snapshot.tokens_left());
        assert_eq!(snapshot.shows_time(), row(None).shows_time(), "a bit apart");
        snapshot.hand_own_tokens_from(None);
        assert!(snapshot.tokens_left(), "a peer's may be ahead");
        snapshot.leave_tokens(false);
        assert!(!snapshot.tokens_left());
        assert_eq!(snapshot.own_tokens_ahead(), None);
        assert!(snapshot.own_tokens_handed());
        assert_eq!(snapshot.narrow(), 0);

        let mut query = row(None);
        for narrow in [7, u16::MAX] {
            query.beside = narrow;
            query.hand_own_tokens_from(Some(3));
            query.hand_own_tokens_from(None);
            assert_eq!(query.narrow(), narrow);
            assert_eq!(query.own_tokens_ahead(), None);
            assert!(!query.own_tokens_handed());
        }
    }

    #[cfg(feature = "storage-profile")]
    #[test]
    fn a_new_row_holds_no_reply() {
        assert_eq!(row(None).held(), crate::reply_hold::HeldChain::default());
    }
}
