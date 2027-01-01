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
//! message of the transfer it heard, so every end its sender asks finds it. Its bytes are not held
//! for that: a place whose transfer is over is given to the next transfer that needs one, and
//! remembers the one it named by its name alone, a failed one for as long as it would have
//! lingered. It remembers one so; while that one is a failure still remembered the place is not
//! given away again, and the next transfer is told the receiver is busy. A protocol whose offer
//! states no lease leaves each side its own `lease_ms`, and the contract holds where the two are
//! alike. What it cannot hold: every message of a transfer from its last one heard to an end asked
//! late lost for longer than the place lingers, the end then answered by a stranger as done.
//!
//! A message ends once. A piece of a transfer that failed joins nothing while the place names it,
//! and is answered with an abort again where the protocol has one, unless its sender ended it. In
//! `arrival` order a piece says no place, so a message no offer opens is told from the rest of a
//! failed one by its name alone, and by its node where both are known: pieces under the name are
//! passed over until one says it is the last, which tells the program of the failure once more, as
//! what was passed over may be the next message, or until nothing under it was heard for as long as
//! a place lingers, counted from the failure at the earliest. So is a message whose first piece found
//! every place taken, as long as a place has no failure to remember. Past that many at once a name is
//! lost, and until nothing under it can come any more no piece under an unknown name opens a
//! message: a whole one may be passed over then, and the program is told of it as of the others where
//! a place can keep its name. Where a piece says how long the message is and never that it is the last, nothing
//! would end the rest, and each piece after a failure is the first of a message.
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
//! # What every piece runs
//!
//! This crate is built for size, as most of the endpoint runs a few times for each message. What
//! a piece runs on its way in or out is `#[inline]`, so it is built in the crate that calls it and
//! at that crate's level, and calls nothing else of this one on the way: what only some messages
//! need is out of line, and kept there.
//!
//! # What it does not do
//!
//! It reads no byte of a message. A message that is protected is protected whole, before it is
//! sent and after it is received. A sample the caller's own node put is not to be handed back to
//! it: a protocol whose two sides speak on one key does not always say which of them spoke.

#[cfg(feature = "alloc")]
mod parts;
mod receiving;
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
    #[inline]
    fn held(&self, at: usize) -> Option<&T> {
        self.get(at)?.as_ref()
    }

    #[inline]
    fn held_mut(&mut self, at: usize) -> Option<&mut T> {
        self.get_mut(at)?.as_mut()
    }
}

use core::mem::MaybeUninit;
use core::num::NonZeroUsize;
use core::ptr::addr_of_mut;

use wz_session_core::transfer_procedure::PeerState;

use crate::transfer_message::{
    self, AbortReason, Class, Message, NoMessage, OfferResult, Role, To, TransferPlan,
};
use crate::transfer_options::{fit, Fit};

pub use crate::transfer_options::{NewRefused, Options};

#[cfg(feature = "alloc")]
pub use parts::Parts;
pub use receiving::{Failure, PlaceSlot};
pub use sending::{LastWord, ListenerSlot, MessageSlot, ReceiverSlot};

use receiving::{Answers, Word};

/// A node, as the caller knows it: the endpoint only hands it back with what it puts.
pub type Node = u128;

/// The storage an endpoint lives in.
pub struct Storage<'s, 'w> {
    /// One for each message being sent at once.
    pub messages: &'s mut [Option<MessageSlot<'w>>],
    /// One for each receiver of each of them.
    pub receivers: &'s mut [Option<ReceiverSlot>],
    /// One for each word kept for a receiver past the end of its message: as many as receivers,
    /// for none of the messages sent at once to be without.
    pub last_words: &'s mut [Option<LastWord>],
    /// The nodes the pieces of each message put to the key are told apart by, shared out evenly
    /// between the messages; none where no piece is put to the key, or none is told apart.
    pub listeners: &'s mut [ListenerSlot],
    /// One for each message being received at once; what they hold is let go of.
    pub places: &'s mut [PlaceSlot],
    /// The bytes of the messages being received, shared out evenly between the places.
    pub room: &'s mut [u8],
}

/// A plan, its options and a storage judged fit for an endpoint ([`Endpoint::fit`]), which
/// [`Endpoint::new_in`] makes one of and refuses nothing.
pub struct Admitted<'s, 'w> {
    plan: TransferPlan<'s>,
    options: Options,
    storage: Storage<'s, 'w>,
    fit: Fit,
}

impl Admitted<'_, '_> {
    /// The bytes of the longest sample its endpoint puts ([`Endpoint::sample_bytes`]).
    pub fn sample_bytes(&self) -> usize {
        self.fit.sample_bytes
    }
}

/// A node a message goes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Receiver {
    /// The number it is known by.
    pub number: u64,
    /// The node its messages are put to, on a channel that is sent to one. `None` for one the
    /// caller does not know: the first node that answers the offer under its number is it, until
    /// the message is over, whatever it answers. What another node says under that number after is
    /// not taken, and counted ([`Endpoint::other_answers`]).
    pub node: Option<Node>,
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
    /// A receiver's node is not known, and the protocol has no answer to an offer put to the key,
    /// which would say it before anything is put to one node.
    Node,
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
    /// Whether the protocol puts it to the key and the endpoint puts it to this node alone, which no
    /// caller named: the others have it, or are not to ([`Endpoint::settle_links`]).
    pub alone: bool,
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

impl Outcome {
    /// What a put a session answered came to: one it took (`took`) for a link that was there
    /// (`linked`) is sent, whether or not the network then loses it, which the protocol's answers
    /// and times recover; one a link that is up had no room for (`no_room`) is put later; any other
    /// is unreachable, no link being there or a later put meeting the same refusal. A put only
    /// subscribers of the session's own were handed reaches no receiver, which is the node at the
    /// far end of a link. Each session's binding reads its own codes into these facts.
    #[must_use]
    pub const fn of_put(took: bool, linked: bool, no_room: bool) -> Self {
        match (took && linked, no_room) {
            (true, _) => Self::Sent,
            (false, true) => Self::Later,
            (false, false) => Self::Unreachable,
        }
    }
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
    /// It is given up, and its sender told this reason, a value of the protocol's: one of
    /// [`Endpoint::reason`] or any other it gives a meaning.
    Reject(u64),
}

/// Why the program's word on a message it judges is turned away.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unjudged {
    /// No message there awaits the program's word: none is received there, it is not judged, the
    /// program has said, or its time is over.
    NotJudging,
    /// The reason of a rejection does not fit its place in the protocol's abort, so none could say
    /// it.
    Unwritable,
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
    /// No message of the target offered is taken here: the program's word, or an endpoint's own
    /// that has no place to receive one in.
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
    /// An answer of no place, by where it stands among them.
    Reply(usize),
    /// A word a place owes.
    Word(usize, Word),
    /// A message of a class to a receiver.
    Said(usize, Class),
    /// The word that a message was given up, kept past its end.
    Last(usize),
    /// The next piece of a message, to this receiver or to the key's subscribers.
    Piece(usize, Option<usize>),
    /// The next piece of a message put to the key, to this listener of it alone.
    Rest(usize, usize),
}

/// A message written: its class, the node it is for, and its length.
type Written = (Class, Option<Node>, usize);

/// A node that takes part in a transfer protocol.
pub struct Endpoint<'s, 'w> {
    plan: TransferPlan<'s>,
    options: Options,
    messages: &'s mut [Option<MessageSlot<'w>>],
    receivers: &'s mut [Option<ReceiverSlot>],
    last_words: &'s mut [Option<LastWord>],
    listeners: &'s mut [ListenerSlot],
    places: &'s mut [PlaceSlot],
    room: &'s mut [u8],
    place_bytes: usize,
    /// The most bytes of a message a piece carries.
    piece_bytes: NonZeroUsize,
    /// How many bytes a sample it puts has at most.
    sample_bytes: usize,
    answers: Answers,
    /// How many answers there was no room for.
    answers_lost: u32,
    /// How many messages were passed over without the program being told.
    messages_lost: u32,
    /// Until when a piece under no known name opens no message: the name of one that failed, or
    /// that no place took, was not kept, and its rest may come until then.
    names_lost_until: u64,
    /// Whether a place may owe a word that may be put now.
    places_owe: bool,
    /// When answers the session had no room for are to be put again.
    held_up_until: Option<u64>,
    written: Option<Owed>,
    /// The message whose piece is put next.
    turn: usize,
    count: u64,
    handle: u32,
    quiet: Quiet,
    /// How many words of other nodes were not taken for a receiver whose node an answer said.
    other_answers: u64,
}

/// The room [`Endpoint::answer_now`] writes in at most: a tag of 5 bytes and a varint of 10 for
/// every field of a layout, which is more than the fields of a record are.
pub const ANSWER_SAMPLE_BYTES: usize = 15 * crate::layout_table::MAX_FIELDS;

/// How long an answer, or the word of a message that is over, waits to be put again where the
/// session had no room for it and the endpoint is not polled sooner.
const HELD_UP_MS: u64 = 10;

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

/// A message an endpoint hears.
// One value every handler of one is handed: what each reads of it stays where it is.
struct Heard<'m> {
    message: Message<'m>,
    /// The node that put it, when the caller knows.
    from: Option<Node>,
    now_ms: u64,
}

/// What an endpoint says of a transfer in the result of a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Says {
    /// Nothing: the message has no result.
    Nothing,
    /// It is taken, there, or given up, as it was asked.
    Accepted,
    /// Its message is not there.
    NotHeld,
    /// It is not taken, for this, and what is asked of its sender.
    Refused(Refusal),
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
    #[inline(never)]
    pub fn fit(
        plan: TransferPlan<'s>,
        options: Options,
        storage: Storage<'s, 'w>,
    ) -> Result<Admitted<'s, 'w>, NewRefused> {
        let fit = fit(&plan, &options, !storage.messages.is_empty())?;
        Ok(Admitted {
            plan,
            options,
            storage,
            fit,
        })
    }

    /// The endpoint `admitted` describes, written in `place` field by field, so it is never a
    /// value whole on the way there: an owner that keeps it in memory of its own makes it there
    /// without it passing through its frame.
    #[inline(never)]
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
                    last_words,
                    listeners,
                    places,
                    room,
                },
            fit,
        } = admitted;
        messages.fill_with(|| None);
        receivers.fill_with(|| None);
        last_words.fill_with(|| None);
        listeners.fill_with(ListenerSlot::default);
        places.fill_with(PlaceSlot::default);
        let place_bytes = room.len().checked_div(places.len()).unwrap_or(0);
        // Every field named, so a field added to the endpoint and not written here does not compile.
        let _every_field = |endpoint: &Self| {
            let Self {
                plan: _,
                options: _,
                messages: _,
                receivers: _,
                last_words: _,
                listeners: _,
                places: _,
                room: _,
                place_bytes: _,
                piece_bytes: _,
                sample_bytes: _,
                answers: _,
                answers_lost: _,
                messages_lost: _,
                names_lost_until: _,
                places_owe: _,
                held_up_until: _,
                written: _,
                turn: _,
                count: _,
                handle: _,
                quiet: _,
                other_answers: _,
            } = endpoint;
        };
        let at = place.as_mut_ptr();
        // SAFETY: `at` is `place`'s, valid for writes of a `Self`; every field is written once
        // here before the place is read as an endpoint.
        unsafe {
            addr_of_mut!((*at).plan).write(plan);
            addr_of_mut!((*at).options).write(options);
            // Read where they are written, so the options are copied in one piece.
            let options = &(*at).options;
            let quiet = match options.continues || options.lease_ms == 0 {
                true => Quiet::Over,
                false => Quiet::Unbegun,
            };
            addr_of_mut!((*at).messages).write(messages);
            addr_of_mut!((*at).receivers).write(receivers);
            addr_of_mut!((*at).last_words).write(last_words);
            addr_of_mut!((*at).listeners).write(listeners);
            addr_of_mut!((*at).places).write(places);
            addr_of_mut!((*at).room).write(room);
            addr_of_mut!((*at).place_bytes).write(place_bytes);
            addr_of_mut!((*at).piece_bytes).write(fit.piece_bytes);
            addr_of_mut!((*at).sample_bytes).write(fit.sample_bytes);
            // Zeroed where they lie, as they are more bytes than a frame should hold: no answers.
            addr_of_mut!((*at).answers).write_bytes(0, 1);
            addr_of_mut!((*at).answers_lost).write(0);
            addr_of_mut!((*at).messages_lost).write(0);
            addr_of_mut!((*at).names_lost_until).write(0);
            addr_of_mut!((*at).places_owe).write(false);
            addr_of_mut!((*at).held_up_until).write(None);
            addr_of_mut!((*at).written).write(None);
            addr_of_mut!((*at).turn).write(0);
            addr_of_mut!((*at).count).write(options.first);
            addr_of_mut!((*at).handle).write(0);
            addr_of_mut!((*at).quiet).write(quiet);
            addr_of_mut!((*at).other_answers).write(0);
            place.assume_init_mut()
        }
    }

    /// The value the protocol gives `reason`, when it names it.
    pub fn reason(&self, reason: AbortReason) -> Option<u64> {
        self.plan.reason(reason)
    }

    /// How many bytes a sample it puts has at most.
    pub fn sample_bytes(&self) -> usize {
        self.sample_bytes
    }

    /// How many answers, words on an end and aborts were not taken since the endpoint was made, as
    /// another node had answered under their receiver's number first ([`Receiver::node`]).
    pub fn other_answers(&self) -> u64 {
        self.other_answers
    }

    /// Take `payload`, a sample of the key of the channel at `channel`, which `from` put when the
    /// caller knows. It is taken whether or not there is room for what answers it: where
    /// [`Self::answers_full`], an answer of a transfer no place names may be lost, and is counted.
    #[inline]
    pub fn receive(
        &mut self,
        channel: usize,
        payload: &[u8],
        from: Option<Node>,
        now_ms: u64,
    ) -> Result<(), NoMessage> {
        self.tell_time(now_ms);
        let mut heard = Heard {
            message: Message::NONE,
            from,
            now_ms,
        };
        let message = &mut heard.message;
        transfer_message::read_into(&self.plan, channel, payload, message)?;
        let version = message.role(Role::Version);
        if message.class == Class::Piece && (version.is_none() || version == self.plan.version) {
            if self.is_for_me(&heard.message) {
                self.take_piece(&heard);
            }
        } else {
            self.hear(&heard);
        }
        Ok(())
    }

    /// Whether the number that plays `role` in `message` is this node's; `None` when none does.
    #[inline]
    fn is_mine(&self, message: &Message<'_>, role: Role) -> Option<bool> {
        message.role(role).map(|number| number == self.options.me)
    }

    /// Whether `message` is for this node: it sends nothing to itself, and takes what is for
    /// another for nothing.
    #[inline]
    fn is_for_me(&self, message: &Message<'_>) -> bool {
        // A piece for every receiver on its key names none of them.
        let for_all = message.class == Class::Piece && message.role(Role::Receiver) == Some(0);
        self.is_mine(message, Role::Sender) != Some(true)
            && (for_all || self.is_mine(message, Role::Receiver) != Some(false))
    }

    /// Take what was `heard`, which is no piece of this version of the protocol.
    #[inline(never)]
    fn hear(&mut self, heard: &Heard<'_>) {
        let message = &heard.message;
        let sends = self.is_mine(message, Role::Sender);
        let for_me = self.is_for_me(message);
        let version = message.role(Role::Version);
        if version.is_some() && version != self.plan.version {
            if for_me {
                self.other_version(heard);
            }
            return;
        }
        let answers = matches!(
            message.class,
            Class::Answer | Class::EndAnswer | Class::Abort
        );
        // A word on a transfer heard in the quiet time may be on one of a former endpoint's.
        if answers && sends != Some(false) && self.hears() && self.receiver_says(heard) {
            return;
        }
        match message.class {
            Class::Offer if for_me => self.offered(heard),
            Class::End if for_me => self.asked_for_end(heard),
            // It names this node its sender, and a node never hears its own puts.
            Class::Abort if sends == Some(true) => self.aborted_unknown(heard),
            Class::Abort if for_me => self.sender_aborted(heard),
            _ => {}
        }
    }

    /// No link reaches `node` any more, at `now_ms`: every transfer with it is over at once, as if
    /// it had given each up, and nothing more is awaited of it. `false` when none was with it.
    #[inline(never)]
    pub fn node_gone(&mut self, node: Node, now_ms: u64) -> bool {
        self.tell_time(now_ms);
        let sent = self.receivers_gone(node);
        let heard = self.listeners_gone(node);
        let received = self.senders_gone(node, now_ms);
        sent || heard || received
    }

    /// Let what waited for `now_ms` happen.
    #[inline(never)]
    pub fn poll(&mut self, now_ms: u64) {
        self.tell_time(now_ms);
        self.say_again();
        for at in 0..self.receivers.len() {
            self.receiver_due(at, now_ms);
            self.put_again(at);
        }
        self.last_words_again();
        self.listeners_again();
        for at in 0..self.places.len() {
            self.place_due(at, now_ms);
        }
    }

    /// When [`Self::poll`] next has something to do: at once where a message waits for a quiet
    /// time that begins when the endpoint is told the time.
    #[inline(never)]
    pub fn next_due_ms(&self) -> Option<u64> {
        let receivers = (0..self.receivers.len()).filter_map(|at| self.receiver_wakes(at));
        let places = self.places.iter().filter_map(PlaceSlot::due_ms);
        let waits = self.messages.iter().any(Option::is_some);
        let quiet = match self.quiet {
            Quiet::Unbegun if waits => Some(0),
            Quiet::Until(until) if waits => Some(until),
            Quiet::Unbegun | Quiet::Until(_) | Quiet::Over => None,
        };
        let listeners = self.listeners_wake();
        let held_up = self.held_up_until;
        receivers
            .chain(places)
            .chain(quiet)
            .chain(listeners)
            .chain(held_up)
            .min()
    }

    /// The time is `now_ms`: the quiet time begins, or is over. It is three times the lease: the
    /// way of a former endpoint's last word to a receiver, the longest the receiver holds a word
    /// on it back (its lease, which bounds the program's judging too), and the way back.
    #[inline]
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
    #[inline]
    fn hears(&self) -> bool {
        self.quiet == Quiet::Over
    }

    /// Write the sample to put next into `out`. It is the same one until [`Self::settle`] says what
    /// came of it, or what was said meanwhile makes it needless. `None` when there is none, and
    /// where `out` is shorter than [`Self::sample_bytes`].
    #[inline]
    pub fn pending<'b>(&mut self, out: &'b mut [u8]) -> Option<Put<'b>> {
        if out.len() < self.sample_bytes() {
            return None;
        }
        let (owed, (class, node, len), channel, to) = loop {
            let owed = self.owed()?;
            let written = self.write(owed, out);
            let row = written.and_then(|(class, ..)| self.plan.class(class));
            match (written, row) {
                // What goes to a node is put to one the program knows.
                (Some(written), Some(row)) if row.to == To::Key || written.1.is_some() => {
                    break (owed, written, usize::from(row.channel), row.to);
                }
                _ => self.give_up_on(owed),
            }
        };
        self.written = Some(owed);
        let alone = matches!(owed, Owed::Rest(..));
        Some(Put {
            class,
            channel,
            to: if alone { To::Node } else { to },
            node,
            alone,
            bytes: out.get(..len)?,
        })
    }

    /// Say what came of the sample [`Self::pending`] last wrote.
    #[inline]
    pub fn settle(&mut self, outcome: Outcome, now_ms: u64) {
        self.tell_time(now_ms);
        // No message waits on an answer held up, so it has a time of its own to be put again at.
        if let (Outcome::Later, Some(Owed::Reply(_) | Owed::Word(..))) = (outcome, self.written) {
            self.hold_up(now_ms);
        }
        match self.written.take() {
            None => {}
            Some(Owed::Reply(at)) => self.replied(at, outcome),
            Some(Owed::Word(at, word)) => self.word_said(at, word, outcome),
            Some(Owed::Said(at, class)) => self.said(at, class, outcome, now_ms),
            Some(Owed::Last(at)) => self.last_word_put(at, outcome, now_ms),
            Some(Owed::Piece(at, to)) => self.piece_put(at, to, outcome, now_ms),
            Some(Owed::Rest(at, listener)) => self.rest_put(at, listener, outcome, now_ms),
        }
    }

    /// What the session had no room for just now, and no message waits on, is to be put again.
    fn hold_up(&mut self, now_ms: u64) {
        self.held_up_until = Some(now_ms.saturating_add(HELD_UP_MS));
    }

    /// What is to be put next.
    #[inline]
    fn owed(&mut self) -> Option<Owed> {
        if let Some(at) = self.answers.first() {
            return Some(Owed::Reply(at));
        }
        if self.places_owe {
            if let Some(owed) = self.owed_by_places() {
                return Some(owed);
            }
        }
        if !self.hears() {
            return None;
        }
        // What is owed of a message that is over comes before what the next one says.
        let owed = self.owed_last_word().or_else(|| self.owed_to_receivers());
        owed.or_else(|| self.owed_piece())
    }

    /// Write `owed` into `out`.
    #[inline]
    fn write(&mut self, owed: Owed, out: &mut [u8]) -> Option<Written> {
        let mut chunk: &[u8] = &[];
        // What is sent keeps its numbers, so each of its samples is written from where they stay.
        let (class, node, numbers) = match owed {
            Owed::Reply(at) => return self.write_answer(at, out),
            Owed::Word(at, word) => return self.write_word(at, word, out),
            Owed::Said(of, class) => {
                let receiver = self.receivers.held(of)?;
                let message = self.messages.held_mut(receiver.message())?;
                let node = message.say(receiver, class);
                (class, node, message.numbers())
            }
            Owed::Last(at) => {
                let word = self.last_words.held(at)?;
                (Class::Abort, word.node(), word.numbers())
            }
            Owed::Piece(at, to) => {
                let message = self.messages.held_mut(at)?;
                let receiver = to.and_then(|of| self.receivers.held(of));
                chunk = message.say_piece(receiver)?;
                (
                    Class::Piece,
                    receiver.and_then(ReceiverSlot::node),
                    message.numbers(),
                )
            }
            Owed::Rest(at, listener) => {
                let node = self.listener_node(at, listener);
                let message = self.messages.held_mut(at)?;
                chunk = message.say_piece(None)?;
                (Class::Piece, node, message.numbers())
            }
        };
        let header = transfer_message::write(&self.plan, class, numbers, out)?;
        let end = header.checked_add(chunk.len())?;
        out.get_mut(header..end)?.copy_from_slice(chunk);
        Some((class, node, end))
    }

    /// Let `owed` go, which cannot be written.
    // Out of line: what is owed can be written but for a number that outgrew its place, or a word
    // for one node of a receiver whose node is not known yet.
    #[inline(never)]
    fn give_up_on(&mut self, owed: Owed) {
        match owed {
            Owed::Reply(at) => self.replied(at, Outcome::Unreachable),
            Owed::Word(at, word) => self.word_said(at, word, Outcome::Unreachable),
            Owed::Said(at, class) => self.cannot_say(at, class),
            Owed::Last(at) => self.forget_last_word(at),
            Owed::Piece(at, _) | Owed::Rest(at, _) => self.cancel_at(at),
        }
    }

    /// Whether the program has something to do: a sample to put now, an event to be told, or a
    /// time before `told_ms` to poll at. A caller that hands samples in from its own callbacks
    /// asks it to know when to have its program drive the endpoint. It takes no turn and writes
    /// nothing.
    #[inline(never)]
    pub fn awaits_program(&self, told_ms: u64) -> bool {
        self.owes_now()
            || self.places.iter().any(PlaceSlot::tells)
            || self.tells_of_messages()
            || self.next_due_ms().is_some_and(|due| due < told_ms)
    }

    /// Whether [`Self::pending`] would find something to put.
    fn owes_now(&self) -> bool {
        self.answers.first().is_some()
            || self.places.iter().any(PlaceSlot::owes_now)
            || (self.hears()
                && (self.owed_last_word().is_some()
                    || self.owed_to_receivers().is_some()
                    || self.owes_pieces()))
    }

    /// What came of a message since it was last asked.
    #[inline]
    pub fn next_event(&mut self) -> Option<Event> {
        match self.places.iter().position(PlaceSlot::tells) {
            Some(at) => self.place_event(at),
            None => self.message_event(),
        }
    }
}
