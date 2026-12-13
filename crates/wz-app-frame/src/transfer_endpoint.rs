// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The ENDPOINT of a transfer protocol: a node that sends messages too large for one sample, and
//! takes in those sent to it, as the protocol's description says.
//!
//! It is a value with no I/O, no clock and no allocation. The caller hands it every sample of the
//! protocol's keys ([`Endpoint::receive`]), the time ([`Endpoint::poll`]) and the messages to send
//! ([`Endpoint::send`]); it hands back the samples to put ([`Endpoint::pending`]) and what came of
//! each message ([`Endpoint::next_event`]). What it may hold is the storage it was lent
//! ([`Storage`]), so nothing that arrives makes it hold more.
//!
//! What it does next is the machines' of `wz_session_core::transfer_procedure`; which bytes say
//! what is the plan's ([`TransferPlan`]). This module is what stands between: whose message one
//! is, the tables, and the times.
//!
//! # Putting
//!
//! [`Endpoint::pending`] writes the sample to put next and [`Endpoint::settle`] says what came of
//! it. A sample not settled is written again by the next call, so a caller whose session takes no
//! more now tries later. What is said of a transfer goes before the pieces, and the pieces of
//! several messages take turns.
//!
//! # A transfer let go of
//!
//! An end or an abort of a transfer the node holds no place for, or sends no more, is answered as
//! done: the node has nothing more to say of it. So a transfer is remembered as it ended while its
//! place lingers, a failed one as not held, and an end under the name of a message a place holds
//! or held, whose pieces were another's, is answered `not_held`.
//!
//! The time a place lingers is a contract on the transfer's lease, as a quiet time is on a
//! segment's lifetime: a message of the transfer arrives within the lease or never, and a sender
//! asks its end for no longer than the lease after its last piece (`Endpoint::new` refuses
//! `end_ms` times `ends` past `lease_ms`). A place lingers for twice the lease since the last
//! message of the transfer it heard, so every end its sender asks finds it, and a place that
//! remembers a message not held is not given to another transfer before then: that one is told
//! the receiver is busy. A protocol whose offer states no lease leaves each side its own
//! `lease_ms`, and the contract holds where the two are alike. What it cannot hold: every message
//! of a transfer from its last one heard to an end asked late lost for longer than the place
//! lingers, the end then answered by a stranger as done.
//!
//! The same lease keeps apart the transfers of two endpoints a node has one after the other under
//! the same ids: an endpoint made puts nothing of what it sends, and takes nothing it hears for an
//! answer to it, for three times the lease since it is first told the time, by when every word on
//! the former one's transfers has come or never will. The three are a sum: the lease the former
//! endpoint's last word takes to reach a receiver, the lease the receiver holds a word on it back
//! at most (the end of the transfer's lease, or the program's time to judge, which
//! `Endpoint::new` refuses past the lease), and the lease that word takes back. A quiet time of
//! twice a segment's lifetime has the same ground; the time held back is what this one adds. Its `Options::continues` says its ids go on from the
//! former one's instead, and then it sends at once.
//!
//! # What it does not do
//!
//! It reads no byte of a message. A message that is protected is protected whole, before it is
//! sent and after it is received. A sample the caller's own node put is not to be handed back to
//! it: a protocol whose two sides speak on one key does not always say which of them spoke.

mod receiving;
mod runs;
mod sending;
#[cfg(all(test, feature = "alloc"))]
mod tests;

/// A table of places, each empty or holding one row, read by a place a row of it was given: a
/// place past the table reads as an empty one, as a place given back does.
trait Slots<T> {
    /// The row at `at`, when one is there.
    fn held(&self, at: usize) -> Option<&T>;
    /// The row at `at`, when one is there, to change.
    fn held_mut(&mut self, at: usize) -> Option<&mut T>;
}

impl<T> Slots<T> for [Option<T>] {
    fn held(&self, at: usize) -> Option<&T> {
        self.get(at)?.as_ref()
    }

    fn held_mut(&mut self, at: usize) -> Option<&mut T> {
        self.get_mut(at)?.as_mut()
    }
}

use core::mem::MaybeUninit;
use core::num::NonZeroUsize;
use core::ptr::addr_of_mut;

use wz_session_core::transfer_procedure::PeerState;

use crate::message_layout::written_max;
use crate::transfer_message::{
    self, AbortReason, Class, ClassPlan, Message, NoMessage, OfferResult, PieceSize, Role, To,
    TransferPlan,
};

pub use receiving::{Failure, PlaceSlot};
pub use sending::{MessageSlot, ReceiverSlot};

use receiving::{Reply, REPLIES};

/// A node, as the caller knows it: the endpoint only hands it back with what it puts.
pub type Node = u128;

/// How an endpoint conducts its transfers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    /// The number this node is known by, as the `sender` and the `receiver` of a transfer.
    pub me: u64,
    /// The id its transfers have, its counting bits apart.
    pub id: u64,
    /// The count of its first transfer's id.
    pub first: u64,
    /// Whether `first` goes on from the ids an endpoint this node had before sent under, so that
    /// no word on a transfer of that one is taken for one of this one's: it sends at once. Where
    /// not, it puts nothing of what it sends for three times the lease since it is first told the
    /// time (its quiet time), by when every word on the former endpoint's transfers has come or
    /// never will.
    pub continues: bool,
    /// The most bytes of a message one piece carries. A sender offers it and cuts its pieces as long
    /// as the least its receivers answered; a receiver answers the smaller of it and what was
    /// offered, and takes no longer piece. 0: the most a piece can carry, which a sample of
    /// `put_bytes` and the protocol's own fields bound. More than that, or other than the size a
    /// protocol states, is refused.
    pub piece_bytes: usize,
    /// The most bytes one sample it puts may have, as the session that carries them takes them. 0:
    /// the session states no bound.
    pub put_bytes: usize,
    /// How long a receiver of a message sent may go with none of its puts taken by the session
    /// before it is given up, the other receivers going on. At least 1.
    pub stall_ms: u64,
    /// How long a receiver's answer to an offer is awaited, in milliseconds.
    pub answer_ms: u64,
    /// How often an offer is made in all before its receiver is given up.
    pub offers: u32,
    /// How often a busy receiver is asked again in one transfer.
    pub busy_retries: u32,
    /// The least time before a busy receiver is asked again, whatever it says.
    pub retry_min_ms: u64,
    /// The most time before a busy receiver is asked again, whatever it says.
    pub retry_max_ms: u64,
    /// How long a receiver's word on the end of a transfer is awaited.
    pub end_ms: u64,
    /// How often a receiver is asked for it in all: `end_ms` times `ends` is at most `lease_ms`
    /// where that is not 0, so a sender asks no longer than a receiver remembers.
    pub ends: u32,
    /// How long a transfer may be silent where its sender states no time; 0 for ever. It is what
    /// a message of the transfer is taken to arrive within, or never.
    pub lease_ms: u64,
    /// How long a place still names a transfer that is over, at least: it does for twice the
    /// transfer's lease since the last message of it heard, where that is longer.
    pub linger_ms: u64,
    /// Whether the program judges each transfer offered that there is room for: it is told
    /// [`Event::Offered`] and answers with [`Endpoint::admit`]. `false`: every one is taken.
    pub decides: bool,
    /// How long the program has to judge a transfer offered, when it judges them, before the
    /// sender is told the receiver is busy. At least 1 then.
    pub decide_ms: u64,
    /// Whether the program judges each message received whole before its sender is told it is
    /// there: it is told [`Event::Received`] that asks, and answers with [`Endpoint::judge`].
    /// `false`: every message whole is kept.
    pub judges: bool,
    /// How long the program has to judge a message, when it judges them, before the message is
    /// given up and its sender told the reason `lease`. At least 1 then.
    pub judge_ms: u64,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            me: 0,
            id: 0,
            first: 1,
            continues: false,
            piece_bytes: 0,
            put_bytes: 1400,
            stall_ms: 500,
            answer_ms: 1000,
            offers: 3,
            busy_retries: 3,
            retry_min_ms: 100,
            retry_max_ms: 1000,
            end_ms: 1000,
            ends: 3,
            lease_ms: 5000,
            linger_ms: 5000,
            decides: false,
            decide_ms: 500,
            judges: false,
            judge_ms: 500,
        }
    }
}

/// The storage an endpoint lives in.
pub struct Storage<'s, 'w> {
    /// One for each message being sent at once.
    pub messages: &'s mut [Option<MessageSlot<'w>>],
    /// One for each receiver of each of them.
    pub receivers: &'s mut [Option<ReceiverSlot>],
    /// One for each message being received at once.
    pub places: &'s mut [Option<PlaceSlot>],
    /// The bytes of the messages being received, shared out evenly between the places.
    pub room: &'s mut [u8],
}

/// A plan, its options and a storage judged fit for an endpoint ([`Endpoint::fit`]), which
/// [`Endpoint::new_in`] makes one of and refuses nothing.
pub struct Admitted<'s, 'w> {
    plan: TransferPlan<'s>,
    options: Options,
    storage: Storage<'s, 'w>,
    /// The most bytes of a message a piece carries, as judged.
    piece_bytes: NonZeroUsize,
}

/// Why no endpoint is made of a plan and a storage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NewRefused {
    /// The plan has no piece.
    NoPiece,
    /// Nothing says how many bytes of a message a piece carries.
    NoPieceBytes,
    /// The options' `piece_bytes` is more than a piece can carry, or other than the size the
    /// protocol states.
    PieceBytes,
    /// A message of the protocol, or a piece's header, does not fit a sample of `put_bytes`.
    PutBytes,
    /// The options' `stall_ms` is 0.
    StallMs,
    /// The options' `decide_ms` is 0 where the program judges what is offered.
    DecideMs,
    /// The options' `judge_ms` is 0 where the program judges what is received.
    JudgeMs,
    /// The options ask the end of a transfer for longer than its lease: `end_ms` times `ends`
    /// past a `lease_ms` that is not 0.
    EndsPastLease,
    /// The program is given longer than the lease to judge: a `decide_ms` or a `judge_ms` it
    /// judges by past a `lease_ms` that is not 0.
    JudgingPastLease,
}

/// A node a message goes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Receiver {
    /// The number it is known by.
    pub number: u64,
    /// The node its messages are put to, on a channel that is sent to one.
    pub node: Node,
}

/// Why a message is not sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendRefused {
    /// It has no bytes.
    Empty,
    /// It has more bytes than the protocol moves.
    TooLarge,
    /// It goes to no one.
    NoReceiver,
    /// One receiver is named twice.
    SameReceiver,
    /// The storage holds no more messages or receivers, or the protocol moves one at a time.
    NoRoom,
    /// One of its numbers does not fit its place in the protocol's messages.
    Unwritable,
    /// It names a key and the protocol's messages have no place for one, or the other way.
    Key,
}

/// A sample to put.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Put<'b> {
    /// What it is.
    pub class: Class,
    /// The channel whose key it is put on, by its place in the protocol's list.
    pub channel: usize,
    /// Whom it is put to.
    pub to: To,
    /// The node, where it is one.
    pub node: Option<Node>,
    /// Its payload.
    pub bytes: &'b [u8],
}

/// What came of a put.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// The session took it.
    Sent,
    /// No link reaches whom it is for.
    Unreachable,
    /// The session could not take it now: it is put again after the next [`Endpoint::poll`], and
    /// a receiver none of whose puts is taken for `stall_ms` ends [`End::Stalled`].
    Later,
}

/// A transfer a sender offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Offer {
    /// Its id; 0 for a protocol that states none.
    pub id: u64,
    /// The number its sender is known by, when a message says it.
    pub sender: Option<u64>,
    /// The number of the message it moves, when a message says it.
    pub target: Option<u64>,
    /// The key of the instance of that message it moves, when a message says it.
    pub key: Option<u64>,
    /// The bytes it moves, when a message says it.
    pub total: Option<u64>,
}

/// What the program says of a transfer offered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admission {
    /// It is taken.
    Take,
    /// It is refused, for this cause.
    Refuse(Refusal),
}

/// What the program says of a message received whole that it judges.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// It is kept, and its sender may be told it is there.
    Keep,
    /// It is given up, and its sender told this reason.
    Reject(AbortReason),
}

/// Why the program's word on a message it judges is turned away.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unjudged {
    /// No message there awaits the program's word: none is received there, it is not judged, the
    /// program has said, or its time is over.
    NotJudging,
    /// The protocol names no value for the reason of a rejection, so no abort could say it.
    Unnamed,
}

/// Why a transfer offered is refused: each the answer's result of its own, and none of them
/// `accepted`. A receiver says none the protocol does not name, and its sender hears nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// There is no room for the message now; `room` is the bytes there are.
    NoRoom {
        /// The bytes of a message there is room for when the answer is given.
        room: u64,
    },
    /// As many transfers are under way as can be; the sender asks again.
    Busy,
    /// No message of the target offered is taken here.
    Unsupported,
    /// A message of the size offered can never be taken here.
    InvalidSize,
    /// The offer breaks the protocol.
    InvalidParameter,
}

impl Refusal {
    /// The result the answer says.
    pub const fn result(self) -> OfferResult {
        match self {
            Self::NoRoom { .. } => OfferResult::NoRoom,
            Self::Busy => OfferResult::Busy,
            Self::Unsupported => OfferResult::Unsupported,
            Self::InvalidSize => OfferResult::InvalidSize,
            Self::InvalidParameter => OfferResult::InvalidParameter,
        }
    }
}

/// How a receiver of a message came out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    /// It said it has the message.
    Released,
    /// Every piece was sent, and the protocol has nothing it says to that.
    Sent,
    /// Every piece was sent, and it never said it has the message.
    Unconfirmed,
    /// It refused the message.
    Refused,
    /// It never answered the offer.
    Unanswered,
    /// It gave the transfer up.
    Aborted,
    /// No link reaches it.
    Gone,
    /// The program gave the message up, or a number of it outgrew its place.
    Cancelled,
    /// Nothing it was owed could be put for as long as the endpoint allows.
    Stalled,
}

impl End {
    /// Every end.
    pub const ALL: [Self; 9] = [
        Self::Released,
        Self::Sent,
        Self::Unconfirmed,
        Self::Refused,
        Self::Unanswered,
        Self::Aborted,
        Self::Gone,
        Self::Cancelled,
        Self::Stalled,
    ];

    /// The word a machine reads for it.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Released => "released",
            Self::Sent => "sent",
            Self::Unconfirmed => "unconfirmed",
            Self::Refused => "refused",
            Self::Unanswered => "unanswered",
            Self::Aborted => "aborted",
            Self::Gone => "gone",
            Self::Cancelled => "cancelled",
            Self::Stalled => "stalled",
        }
    }

    /// The end `state` is, when it is one.
    const fn of(state: PeerState) -> Option<Self> {
        Some(match state {
            PeerState::Released => Self::Released,
            PeerState::Sent => Self::Sent,
            PeerState::Unconfirmed => Self::Unconfirmed,
            PeerState::Refused => Self::Refused,
            PeerState::Unanswered => Self::Unanswered,
            PeerState::Aborted => Self::Aborted,
            PeerState::Gone => Self::Gone,
            PeerState::Cancelled => Self::Cancelled,
            PeerState::Stalled => Self::Stalled,
            PeerState::Offering
            | PeerState::Waiting
            | PeerState::Deferred
            | PeerState::Accepted
            | PeerState::Releasing => return None,
        })
    }
}

/// What came of a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// A transfer is offered and holds `place`, told where the program judges what is offered.
    Offered {
        /// The place it holds.
        place: usize,
        /// The transfer.
        offer: Offer,
        /// Whether the program is to take or refuse it with [`Endpoint::admit`]. `false` for a
        /// transfer of a protocol with no offer, which opens with its first piece: it is received,
        /// and given up with [`Endpoint::cancel_received`].
        asks: bool,
    },
    /// A message was received whole: [`Endpoint::whole`] lends it until
    /// [`Endpoint::give_back`].
    Received {
        /// The place it lies in.
        place: usize,
        /// The transfer that moved it.
        offer: Offer,
        /// Whether the program is to keep or reject it with [`Endpoint::judge`] before its sender
        /// is told it is there; it is not given back until then.
        asks: bool,
    },
    /// A message being received never became whole.
    Failed {
        /// The transfer that moved it.
        offer: Offer,
        /// What ended it.
        why: Failure,
        /// The reason its sender gave, when it gave the transfer up and said one.
        reason: Option<u64>,
        /// How many of its bytes had arrived.
        bytes: u64,
    },
    /// A message is over for one of its receivers.
    ReceiverEnded {
        /// The message, by the number [`Endpoint::send`] gave it.
        message: u32,
        /// The number the receiver is known by.
        receiver: u64,
        /// How.
        end: End,
        /// What the receiver last said of it, when it said something.
        result: Option<u64>,
        /// The result of its answer to the offer, when it answered with one the protocol names.
        answer: Option<OfferResult>,
    },
    /// A message is over for every one of its receivers, and its bytes are the program's again.
    Over {
        /// The message.
        message: u32,
    },
}

/// What [`Endpoint::pending`] wrote.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Owed {
    /// The first reply.
    Reply,
    /// A message of a class to a receiver.
    Said(usize, Class),
    /// The next piece of a message, to this receiver or to the key's subscribers.
    Piece(usize, Option<usize>),
}

/// A sample written: its class, the node it is put to, and its length.
type Written = (Class, Option<Node>, usize);

/// A node that takes part in a transfer protocol.
pub struct Endpoint<'s, 'w> {
    plan: TransferPlan<'s>,
    options: Options,
    messages: &'s mut [Option<MessageSlot<'w>>],
    receivers: &'s mut [Option<ReceiverSlot>],
    places: &'s mut [Option<PlaceSlot>],
    room: &'s mut [u8],
    place_bytes: usize,
    /// The most bytes of a message a piece carries.
    piece_bytes: NonZeroUsize,
    replies: [Option<Reply>; REPLIES],
    written: Option<Owed>,
    /// The message whose piece is put next.
    turn: usize,
    count: u64,
    handle: u32,
    quiet: Quiet,
}

/// Until when an endpoint puts nothing of the messages it sends: its quiet time, which keeps its
/// transfers apart from those of an endpoint this node had before under the same ids.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Quiet {
    /// It begins when the endpoint is first told the time.
    Unbegun,
    /// It is over then.
    Until(u64),
    /// It is over, or there is none: the ids go on from the former endpoint's, or nothing bounds
    /// how long a word on a transfer is on its way.
    Over,
}

/// The most bytes of a message one piece of `plan`'s protocol carries, `piece` its row, as
/// `options` asks; `usize::MAX` when nothing bounds it. A piece that carries no byte is refused
/// here, so every count of pieces after it divides by a size that is not zero.
fn piece_bytes(
    plan: &TransferPlan<'_>,
    piece: &ClassPlan<'_>,
    options: Options,
) -> Result<NonZeroUsize, NewRefused> {
    piece_bytes_asked(plan, piece, options)
        .and_then(|bytes| NonZeroUsize::new(bytes).ok_or(NewRefused::PieceBytes))
}

/// [`piece_bytes`], before a size of no bytes is refused.
fn piece_bytes_asked(
    plan: &TransferPlan<'_>,
    piece: &ClassPlan<'_>,
    options: Options,
) -> Result<usize, NewRefused> {
    // Every sample is one put: a message said whole, or a piece's header and its chunk.
    let header = written_max(piece.layout);
    let said = |class: Class| plan.class(class).map_or(0, |row| written_max(row.layout));
    let mut others = Class::ALL
        .into_iter()
        .filter(|class| *class != Class::Piece);
    let room = match options.put_bytes {
        0 => usize::MAX,
        put if header < put && others.all(|class| said(class) <= put) => put - header,
        _ => return Err(NewRefused::PutBytes),
    };
    // A piece is no longer than its chunk's length can say, nor than an offer or an answer can.
    let cell = |class: Class, role: Role| {
        let row = plan.class(class).map(|row| row.roles);
        let cell = row.and_then(|roles| transfer_message::role_cell(roles, role));
        usize::try_from(cell.map_or(u64::MAX, |cell| cell.max_value())).unwrap_or(usize::MAX)
    };
    let most = room
        .min(cell(Class::Piece, Role::ChunkBytes))
        .min(cell(Class::Offer, Role::PieceBytes))
        .min(cell(Class::Answer, Role::PieceBytes));
    match (plan.piece_size, options.piece_bytes) {
        (Some(PieceSize::Bytes(stated)), asked) => {
            let stated = usize::try_from(stated.get()).unwrap_or(usize::MAX);
            match stated <= most && (asked == 0 || asked == stated) {
                true => Ok(stated),
                false => Err(NewRefused::PieceBytes),
            }
        }
        (_, 0) => Ok(most),
        (_, asked) if asked <= most => Ok(asked),
        _ => Err(NewRefused::PieceBytes),
    }
}

impl<'s, 'w> Endpoint<'s, 'w> {
    /// An endpoint of `plan`'s protocol, in `storage`: [`Self::fit`], then [`Self::new_in`].
    pub fn new(
        plan: TransferPlan<'s>,
        options: Options,
        storage: Storage<'s, 'w>,
    ) -> Result<Self, NewRefused> {
        let admitted = Self::fit(plan, options, storage)?;
        let mut place = MaybeUninit::uninit();
        Self::new_in(&mut place, admitted);
        // SAFETY: `new_in` wrote the whole endpoint.
        Ok(unsafe { place.assume_init() })
    }

    /// `plan`, `options` and `storage`, judged fit for an endpoint: what [`Self::new_in`] makes
    /// one of, or why none is made. Nothing is written until it is made.
    pub fn fit(
        plan: TransferPlan<'s>,
        options: Options,
        storage: Storage<'s, 'w>,
    ) -> Result<Admitted<'s, 'w>, NewRefused> {
        let piece = plan.class(Class::Piece).ok_or(NewRefused::NoPiece)?;
        let piece_bytes = piece_bytes(&plan, piece, options)?;
        if options.stall_ms == 0 {
            return Err(NewRefused::StallMs);
        }
        if options.decides && options.decide_ms == 0 {
            return Err(NewRefused::DecideMs);
        }
        if options.judges && options.judge_ms == 0 {
            return Err(NewRefused::JudgeMs);
        }
        let asks_ms = options.end_ms.saturating_mul(u64::from(options.ends));
        if options.lease_ms != 0 && asks_ms > options.lease_ms {
            return Err(NewRefused::EndsPastLease);
        }
        // A word held back for the program goes out within the lease, as the quiet time counts.
        let past = |judges: bool, ms: u64| judges && ms > options.lease_ms;
        if options.lease_ms != 0
            && (past(options.decides, options.decide_ms) || past(options.judges, options.judge_ms))
        {
            return Err(NewRefused::JudgingPastLease);
        }
        if piece_bytes.get() == usize::MAX && !storage.messages.is_empty() {
            return Err(NewRefused::NoPieceBytes);
        }
        Ok(Admitted {
            plan,
            options,
            storage,
            piece_bytes,
        })
    }

    /// The endpoint `admitted` describes, written in `place` field by field, so it is never a
    /// value whole on the way there: an owner that keeps it in memory of its own makes it there
    /// without it passing through its frame.
    pub fn new_in<'p>(
        place: &'p mut MaybeUninit<Self>,
        admitted: Admitted<'s, 'w>,
    ) -> &'p mut Self {
        let Admitted {
            plan,
            options,
            storage:
                Storage {
                    messages,
                    receivers,
                    places,
                    room,
                },
            piece_bytes,
        } = admitted;
        messages.fill_with(|| None);
        receivers.fill_with(|| None);
        places.fill_with(|| Some(PlaceSlot::new()));
        let place_bytes = room.len().checked_div(places.len()).unwrap_or(0);
        let quiet = match options.continues || options.lease_ms == 0 {
            true => Quiet::Over,
            false => Quiet::Unbegun,
        };
        // Every field named, so a field added to the endpoint and not written here does not compile.
        let _every_field = |endpoint: &Self| {
            let Self {
                plan: _,
                options: _,
                messages: _,
                receivers: _,
                places: _,
                room: _,
                place_bytes: _,
                piece_bytes: _,
                replies: _,
                written: _,
                turn: _,
                count: _,
                handle: _,
                quiet: _,
            } = endpoint;
        };
        let at = place.as_mut_ptr();
        // SAFETY: `at` is `place`'s, valid for writes of a `Self`; every field is written once
        // here, each reply of the array among them, before the place is read as an endpoint.
        unsafe {
            addr_of_mut!((*at).plan).write(plan);
            addr_of_mut!((*at).options).write(options);
            addr_of_mut!((*at).messages).write(messages);
            addr_of_mut!((*at).receivers).write(receivers);
            addr_of_mut!((*at).places).write(places);
            addr_of_mut!((*at).room).write(room);
            addr_of_mut!((*at).place_bytes).write(place_bytes);
            addr_of_mut!((*at).piece_bytes).write(piece_bytes);
            let replies = addr_of_mut!((*at).replies).cast::<Option<Reply>>();
            for k in 0..REPLIES {
                replies.add(k).write(None);
            }
            addr_of_mut!((*at).written).write(None);
            addr_of_mut!((*at).turn).write(0);
            addr_of_mut!((*at).count).write(options.first);
            addr_of_mut!((*at).handle).write(0);
            addr_of_mut!((*at).quiet).write(quiet);
            place.assume_init_mut()
        }
    }

    /// How many bytes a sample it puts has at most.
    pub fn sample_bytes(&self) -> usize {
        let mut most = 0;
        for (class, row) in Class::ALL.into_iter().zip(&self.plan.classes) {
            let chunk = match class {
                // A node that sends nothing puts no piece.
                Class::Piece if self.messages.is_empty() => continue,
                Class::Piece => self.piece_bytes.get(),
                _ => 0,
            };
            if let Some(row) = row {
                most = most.max(written_max(row.layout).saturating_add(chunk));
            }
        }
        most
    }

    /// Take `payload`, a sample of the key of the channel at `channel`, which `from` put when the
    /// caller knows.
    pub fn receive(
        &mut self,
        channel: usize,
        payload: &[u8],
        from: Option<Node>,
        now_ms: u64,
    ) -> Result<(), NoMessage> {
        self.tell_time(now_ms);
        let plan = self.plan;
        let message = transfer_message::read(&plan, channel, payload)?;
        let mine = |role| message.role(role).map(|number| number == self.options.me);
        let sends = mine(Role::Sender);
        // A piece for every receiver on its key names none of them.
        let for_all = message.class == Class::Piece && message.role(Role::Receiver) == Some(0);
        // A node sends nothing to itself, and takes what is for another for nothing.
        let for_me = sends != Some(true) && (for_all || mine(Role::Receiver) != Some(false));
        let version = message.role(Role::Version);
        if version.is_some() && version != plan.version {
            if for_me {
                self.other_version(&message, now_ms);
            }
            return Ok(());
        }
        match message.class {
            Class::Offer if for_me => self.offered(&message, from, now_ms),
            Class::Piece if for_me => self.take_piece(&message, from, now_ms),
            Class::End if for_me => self.asked_for_end(&message, from, now_ms),
            // A word on a transfer heard in the quiet time may be on one of a former endpoint's.
            Class::Answer if sends != Some(false) && self.hears() => {
                self.answered(&message, from, now_ms)
            }
            Class::EndAnswer if sends != Some(false) && self.hears() => self.ended(&message),
            Class::Abort => self.aborted(&message, from, now_ms, sends, for_me),
            _ => {}
        }
        Ok(())
    }

    /// A transfer is given up by the other side of it.
    fn aborted(
        &mut self,
        message: &Message<'_, '_>,
        from: Option<Node>,
        now_ms: u64,
        sends: Option<bool>,
        for_me: bool,
    ) {
        let sent = sends != Some(false) && self.hears() && self.receiver_aborted(message, from);
        match sends {
            _ if sent => {}
            // It names this node its sender, and a node never hears its own puts.
            Some(true) => self.aborted_unknown(message, from),
            _ if for_me => self.sender_aborted(message, from, now_ms),
            _ => {}
        }
    }

    /// No link reaches `node` any more, at `now_ms`: every transfer with it is over at once, as if
    /// it had given each up, and nothing more is awaited of it. `false` when none was with it.
    pub fn node_gone(&mut self, node: Node, now_ms: u64) -> bool {
        self.tell_time(now_ms);
        let sent = self.receivers_gone(node);
        let received = self.senders_gone(node, now_ms);
        sent || received
    }

    /// Let what waited for `now_ms` happen.
    pub fn poll(&mut self, now_ms: u64) {
        self.tell_time(now_ms);
        for at in 0..self.receivers.len() {
            self.receiver_due(at, now_ms);
            self.put_again(at);
        }
        for at in 0..self.places.len() {
            self.place_due(at, now_ms);
        }
    }

    /// When [`Self::poll`] next has something to do: at once where a message waits for a quiet
    /// time that begins when the endpoint is told the time.
    pub fn next_due_ms(&self) -> Option<u64> {
        let receivers = (0..self.receivers.len()).filter_map(|at| self.receiver_wakes(at));
        let places = self.places.iter().flatten().filter_map(PlaceSlot::due_ms);
        let waits = self.messages.iter().any(Option::is_some);
        let quiet = match self.quiet {
            Quiet::Unbegun if waits => Some(0),
            Quiet::Until(until) if waits => Some(until),
            Quiet::Unbegun | Quiet::Until(_) | Quiet::Over => None,
        };
        receivers.chain(places).chain(quiet).min()
    }

    /// The time is `now_ms`: the quiet time begins, or is over. It is three times the lease: the
    /// way of a former endpoint's last word to a receiver, the longest the receiver holds a word
    /// on it back (its lease, which bounds the program's judging too), and the way back.
    fn tell_time(&mut self, now_ms: u64) {
        self.quiet = match self.quiet {
            Quiet::Unbegun => {
                let quiet_ms = self.options.lease_ms.saturating_mul(3);
                Quiet::Until(now_ms.saturating_add(quiet_ms))
            }
            Quiet::Until(until) if until <= now_ms => Quiet::Over,
            quiet => quiet,
        };
    }

    /// Whether what is heard of the transfers it sends is of its own: not in its quiet time.
    fn hears(&self) -> bool {
        self.quiet == Quiet::Over
    }

    /// Write the sample to put next into `out`. It is the same one until [`Self::settle`] says what
    /// came of it, or what was said meanwhile makes it needless. `None` when there is none, and
    /// where `out` is shorter than [`Self::sample_bytes`].
    pub fn pending<'b>(&mut self, out: &'b mut [u8]) -> Option<Put<'b>> {
        if out.len() < self.sample_bytes() {
            return None;
        }
        let (owed, class, node, len) = loop {
            let owed = self.owed()?;
            match self.write(owed, out) {
                Some((class, node, len)) => break (owed, class, node, len),
                None => self.give_up_on(owed),
            }
        };
        self.written = Some(owed);
        let row = self.plan.class(class)?;
        Some(Put {
            class,
            channel: usize::from(row.channel),
            to: row.to,
            node,
            bytes: out.get(..len)?,
        })
    }

    /// Say what came of the sample [`Self::pending`] last wrote.
    pub fn settle(&mut self, outcome: Outcome, now_ms: u64) {
        self.tell_time(now_ms);
        match self.written.take() {
            None => {}
            // An answer the session could not take is as one lost: its sender asks again.
            Some(Owed::Reply) => self.replied(),
            Some(Owed::Said(at, class)) => self.said(at, class, outcome, now_ms),
            Some(Owed::Piece(at, to)) => self.piece_put(at, to, outcome, now_ms),
        }
    }

    /// What is to be put next.
    fn owed(&mut self) -> Option<Owed> {
        if self.replies[0].is_some() {
            return Some(Owed::Reply);
        }
        if !self.hears() {
            return None;
        }
        self.owed_to_receivers().or_else(|| self.owed_piece())
    }

    /// Write `owed` into `out`.
    fn write(&self, owed: Owed, out: &mut [u8]) -> Option<Written> {
        let (class, node, len) = match owed {
            Owed::Reply => self.write_reply(out),
            Owed::Said(at, class) => self.write_said(at, class, out),
            Owed::Piece(at, to) => self.write_piece(at, to, out),
        }?;
        let row = self.plan.class(class)?;
        (row.to == To::Key || node.is_some()).then_some((class, node, len))
    }

    /// Let `owed` go, which cannot be written.
    fn give_up_on(&mut self, owed: Owed) {
        match owed {
            Owed::Reply => self.replied(),
            Owed::Said(at, class) => self.cannot_say(at, class),
            Owed::Piece(at, _) => self.cancel_at(at),
        }
    }

    /// What came of a message since it was last asked.
    pub fn next_event(&mut self) -> Option<Event> {
        let place = (0..self.places.len()).find_map(|at| self.place_event(at));
        place.or_else(|| self.message_event())
    }
}
