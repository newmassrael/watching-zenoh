// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The TRANSFERS of a capture: the messages of a described transfer
//! ([`crate::transfer_protocol`]), each read beside the ones before it.
//!
//! A transfer spans several keys. What announces it says how long the message
//! is and which message it is; the pieces, on another key, name it by its id.
//! This is where the two meet: each message is read as its channel describes it,
//! a piece is placed and joined ([`SegmentLedger::join`]), and the message the
//! last one completes is given back with the key it would have been put on.
//!
//! # Whose transfer a message is of
//!
//! A transfer is told by the list its messages travelled, the direction its
//! sender's travelled there, its protocol and its id: the receivers of one
//! transfer answer in the other direction, and two nodes of one link may number
//! theirs alike. An abort is either side's, so one is taken for the transfer of
//! the direction it travelled and, with none there, of the other.
//!
//! # What begins a transfer and what does not
//!
//! An offer that repeats the one before it repeats it: a sender offers once for
//! every receiver and again to a busy one. An offer of a transfer that is over
//! (completed, ended, aborted, or refused by every receiver, the one it names
//! among them), or one that says another length or message, begins it anew. A
//! piece of a transfer nothing announced is joined all the same: what is not
//! known of it is the key.
//!
//! An offer the sender repeated before it heard the refusal is of the transfer
//! refused. It is told from a new one where it follows the refusal sooner than
//! that could reach the sender and an offer come back, by the round trip the
//! flow's opening took ([`Sighting::round_trip_ns`]). With no clock or no
//! opening seen, and on a link that has none, the two are not told apart and
//! the offer begins a transfer.
//!
//! # Nothing is guessed
//!
//! A message completed with no announcement seen, or whose number the table of
//! keys does not name, is given with no key and why ([`NoKey`]). A later
//! announcement changes nothing already said.
//!
//! # What became of each
//!
//! Beside what it answers of a message, the ledger keeps what each transfer's
//! messages SAID ([`Transfer`]): what was offered, what each receiver answered,
//! how it ended. What the ledger itself makes of them (which bytes are missing,
//! how long nothing was said) is kept apart from it.
//!
//! # What is held
//!
//! The bytes of every open transfer together are bounded by the joining's own
//! bound, the transfers kept by [`MAX_TRANSFERS`] and the receivers of each by
//! [`MAX_RECEIVERS`]: one transfer more lets go of the one no message named for
//! longest.

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;

use crate::payload::formats::TransferBinding;
use crate::segment_chain::{
    Carrier, Ending, KeyRef, Part, Place, SegmentLedger, StreamKey, Taken, Unjoined,
};
use crate::segment_profile::Misplaced;
#[cfg(feature = "dissect")]
use crate::transfer_part;
use crate::transfer_protocol::{self, Answered, Class, Message, NoMessage, Role, TransferProtocol};
use wz_app_frame::transfer_message::{Cut, NoPlace, PieceOrder};

/// The most transfers kept at once.
pub const MAX_TRANSFERS: usize = 4096;

/// The most receivers one transfer keeps.
pub const MAX_RECEIVERS: usize = 64;

/// What is wrong with a message of a transfer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    /// It is not a message of its channel.
    NoMessage(NoMessage),
    /// The whole it announces or is a piece of cannot be, or not with this in
    /// it.
    Unjoined(Unjoined),
    /// Every piece is as long as the first, which this capture did not see.
    FirstPieceMissing,
    /// It is not as long as a piece of its transfer is.
    PieceLength,
}

impl Fault {
    /// Every fault a reader can be shown.
    pub const ALL: [Self; 11] = [
        Self::NoMessage(NoMessage::Unread(
            wz_app_frame::message_layout::Unread::Short,
        )),
        Self::NoMessage(NoMessage::Unread(
            wz_app_frame::message_layout::Unread::Malformed,
        )),
        Self::NoMessage(NoMessage::NoClass),
        Self::NoMessage(NoMessage::LengthMismatch),
        Self::Unjoined(Unjoined::Misplaced(Misplaced::EmptyTotal)),
        Self::Unjoined(Unjoined::Misplaced(Misplaced::TotalPastMax)),
        Self::Unjoined(Unjoined::Misplaced(Misplaced::EmptyChunk)),
        Self::Unjoined(Unjoined::Misplaced(Misplaced::PastTotal)),
        Self::Unjoined(Unjoined::TotalDisagrees),
        Self::FirstPieceMissing,
        Self::PieceLength,
    ];

    /// The word a machine reads for this fault.
    pub const fn word(self) -> &'static str {
        match self {
            Self::NoMessage(why) => why.word(),
            Self::Unjoined(why) => why.word(),
            Self::FirstPieceMissing => "first_piece_missing",
            Self::PieceLength => "piece_length",
        }
    }
}

/// Why the key of a message that was joined is not known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoKey {
    /// No message of the transfer seen says which message it is.
    Unannounced,
    /// The table of keys has none for the number it is announced by.
    TargetUnknown,
}

impl NoKey {
    /// Every reason.
    pub const ALL: [Self; 2] = [Self::Unannounced, Self::TargetUnknown];

    /// The word a machine reads for this reason.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Unannounced => "unannounced",
            Self::TargetUnknown => "target_unknown",
        }
    }
}

/// The message a transfer's pieces made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Whole {
    /// The number it is announced by, when its protocol announces one.
    pub target: Option<u64>,
    /// The key it is read under: the target's, or the pieces' own for a
    /// protocol that names no target.
    pub key: Result<String, NoKey>,
    /// Its bytes.
    pub bytes: Arc<[u8]>,
}

/// One message of a transfer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferMessage {
    /// What it is; `None` for a payload that is none of its channel's.
    pub class: Option<Class>,
    /// Its numbers, by what they mean.
    pub roles: Vec<(Role, u64)>,
    /// What is wrong with it.
    pub fault: Option<Fault>,
    /// What joining it did, the whole apart.
    pub taken: Taken,
    /// The message it completed.
    pub whole: Option<Whole>,
    /// Whether an offer of its transfer was seen, this one among them; `None`
    /// where its protocol has none, or it is no message of one.
    pub offer_seen: Option<bool>,
    /// The number its transfer's message is announced by, as far as this
    /// message and the ones before it say.
    pub target: Option<u64>,
    /// The transfer it is of ([`Transfer::number`]); `None` for one that is of
    /// none this ledger met.
    pub transfer: Option<u64>,
    /// Whether it is a piece whose message still misses its front, on a list a
    /// ceiling took messages or payloads of before they were read: the front may
    /// have been in one of them. The ledger meets only what is read, so it says
    /// `false`, and the judge that walks the capture says otherwise.
    pub front_trimmed: bool,
}

impl TransferMessage {
    /// Whether it is a piece, whose bytes after its header are its message's
    /// and not one of their own.
    pub fn is_piece(&self) -> bool {
        self.class == Some(Class::Piece)
    }

    /// Its number in `role`, when it has one.
    pub fn role(&self, role: Role) -> Option<u64> {
        role_of(&self.roles, role)
    }

    /// What it answers, read by `protocol`; `None` for a message that answers
    /// neither an offer nor an end.
    pub fn answered(&self, protocol: &TransferProtocol) -> Option<Answered> {
        answered(protocol, self.class?, &self.roles)
    }

    /// The key its transfer's message is read under, as far as this message and
    /// the ones before it say; `None` where `binding`'s protocol announces none,
    /// or it is no message of one.
    pub fn read_under<'b>(&self, binding: &'b TransferBinding) -> Option<Result<&'b str, NoKey>> {
        self.class?;
        key_of(binding, self.target)
    }

    /// Whether it is a piece of a message whose first byte has not come: a range
    /// still missing begins there, or the piece has no place without it.
    pub fn misses_its_front(&self) -> bool {
        self.fault == Some(Fault::FirstPieceMissing)
            || crate::segment_chain::front_is_missing(&self.taken.missing)
    }

    fn faulty(class: Option<Class>, why: Fault) -> Self {
        Self {
            class,
            roles: Vec::new(),
            fault: Some(why),
            taken: Taken::default(),
            whole: None,
            offer_seen: None,
            target: None,
            transfer: None,
            front_trimmed: false,
        }
    }

    /// Whether a transfer begins with such a message: an offer, or, where its
    /// protocol has none, the piece at the front of its message. One first met
    /// by any other message had begun before it.
    pub fn opens(&self) -> bool {
        match self.offer_seen {
            Some(_) => self.class == Some(Class::Offer),
            None => {
                self.is_piece() && self.role(Role::Index).or(self.role(Role::Offset)) == Some(0)
            }
        }
    }
}

/// What a message of `class` that states `roles` answers.
fn answered(protocol: &TransferProtocol, class: Class, roles: &[(Role, u64)]) -> Option<Answered> {
    protocol
        .plan()
        .answered(class, role_of(roles, Role::Result))
}

/// The key the message announced by `target` is read under; `None` where the
/// protocol announces none.
fn key_of(binding: &TransferBinding, target: Option<u64>) -> Option<Result<&str, NoKey>> {
    let keys = binding.keys.as_ref()?;
    Some(
        target
            .ok_or(NoKey::Unannounced)
            .and_then(|target| keys.key(target).ok_or(NoKey::TargetUnknown)),
    )
}

/// Read `payload` as a message of the channel `binding` names. `None` for one
/// that is not the channel's to read: its layout has a mark, and it has another.
fn read<'p>(
    binding: &TransferBinding,
    payload: &'p [u8],
) -> Option<Result<Message<'p>, NoMessage>> {
    let channel = &binding.protocol.channels()[binding.channel];
    let read = transfer_protocol::read(&binding.protocol, binding.channel, payload);
    let other =
        matches!(read, Err(NoMessage::Unread(_))) && binding.protocol.layout(channel).is_marked();
    (!other).then_some(read)
}

/// Whether `payload` is a piece of a transfer, by the channel `binding` names.
pub fn is_piece(binding: &TransferBinding, payload: &[u8]) -> bool {
    matches!(read(binding, payload), Some(Ok(message)) if message.class == Class::Piece)
}

/// One message of a capture, for [`TransferLedger::receive`].
#[derive(Debug, Clone, Copy)]
pub struct Sighting<'s> {
    /// The list it travelled.
    pub list: usize,
    /// Whether it travelled from the low end of the list.
    pub from_low: bool,
    /// The key it was put on.
    pub keyexpr: &'s str,
    /// Its payload.
    pub payload: &'s [u8],
    /// How long a message takes from the capture to the end this one travelled
    /// from and one back, in nanoseconds, where that is known.
    pub round_trip_ns: Option<u64>,
    /// Where it stands.
    pub at: At,
}

/// Where a message stands in a capture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct At {
    /// The produced-index of its row in its list.
    pub produced: u64,
    /// Its place in the row's batch, from 0.
    pub record: u32,
    /// The packet that completed its row, where the walk knows it.
    pub packet: Option<usize>,
    /// The capture's instant for it, in nanoseconds.
    pub observed_at_ns: Option<u64>,
}

/// Where a transfer began, as every row of it and the table of transfers say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Begun {
    /// Its first message; `None` where that came before what the reader of it
    /// has, and so is not known.
    pub at: Option<At>,
    /// The sequence number of that message's row, asked while its list held the
    /// row, since a row's number is gone with it; `None` from a reader that
    /// numbers no row, and `Some(None)` for a row it gave none.
    pub seq: Option<Option<u64>>,
}

/// Which transfer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct TransferKey {
    /// The list its messages travel.
    pub list: usize,
    /// The direction its sender's messages travel.
    pub from_low: bool,
    /// Which of the declared protocols it is of.
    pub protocol: usize,
    /// Its id; 0 for a protocol whose messages state none.
    pub id: u64,
}

impl TransferKey {
    /// The stream its pieces are joined in.
    fn stream(&self) -> StreamKey {
        StreamKey {
            list: self.list,
            from_low: Some(self.from_low),
            key: KeyRef::Resolved(String::new()),
            carrier: Carrier::Push,
            stream: vec![self.protocol as u64, self.id],
        }
    }
}

/// What one kind of message of a transfer said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Said {
    /// Where the last of them stands.
    pub at: At,
    /// How many there were.
    pub times: u64,
    /// The last one's numbers, by what they mean.
    pub roles: Vec<(Role, u64)>,
}

impl Said {
    /// Hear one more.
    fn hear(told: &mut Option<Self>, at: At, roles: &[(Role, u64)]) {
        let times = told.as_ref().map_or(0, |said| said.times) + 1;
        *told = Some(Self {
            at,
            times,
            roles: roles.to_vec(),
        });
    }

    /// The last one's number in `role`.
    pub fn role(&self, role: Role) -> Option<u64> {
        role_of(&self.roles, role)
    }
}

/// The number in `role` among `roles`.
fn role_of(roles: &[(Role, u64)], role: Role) -> Option<u64> {
    roles.iter().find(|(r, _)| *r == role).map(|(_, v)| *v)
}

/// One side of a transfer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// The one its message comes from.
    Sender,
    /// One it goes to.
    Receiver,
}

impl Side {
    /// Both.
    pub const ALL: [Self; 2] = [Self::Sender, Self::Receiver];

    /// The word a machine reads for this side.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Sender => "sender",
            Self::Receiver => "receiver",
        }
    }
}

/// A transfer given up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GivenUp {
    /// Which side said so first.
    pub by: Side,
    /// What it said.
    pub said: Said,
}

impl GivenUp {
    fn hear(told: &mut Option<Self>, by: Side, at: At, roles: &[(Role, u64)]) {
        match told {
            Some(given) => {
                let mut said = Some(given.said.clone());
                Said::hear(&mut said, at, roles);
                if let Some(said) = said {
                    given.said = said;
                }
            }
            None => {
                *told = Some(Self {
                    by,
                    said: Said {
                        at,
                        times: 1,
                        roles: roles.to_vec(),
                    },
                });
            }
        }
    }
}

/// One receiver of a transfer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Receiver {
    /// Its number, where a message states one.
    pub number: Option<u64>,
    /// Its word on the offer.
    pub answer: Option<Said>,
    /// Its word on the end.
    pub end_answer: Option<Said>,
    /// The transfer given up with it, by either side.
    pub abort: Option<GivenUp>,
    /// The other side's word on that.
    pub abort_answer: Option<Said>,
    /// Whether an offer that names it was seen.
    offered: bool,
    /// What its last word on the offer comes to.
    answered: Option<Answered>,
    /// Where it first refused, which ends its part whatever it says after.
    refused: Option<At>,
    /// Its part of the transfer.
    #[cfg(feature = "dissect")]
    part: transfer_part::Part,
}

#[cfg(feature = "dissect")]
impl Receiver {
    /// Its part of the transfer: what it came to, and how often it was opened
    /// again.
    pub fn part(&self) -> &transfer_part::Part {
        &self.part
    }
}

/// The pieces of a transfer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pieces {
    /// How many were seen.
    pub seen: u64,
    /// How many of those brought bytes that had arrived already.
    pub repeated: u64,
    /// How many of those have something wrong with them and joined nothing.
    pub faulty: u64,
    /// How many of the message's bytes arrived.
    pub bytes: u64,
    /// The ranges missing below the furthest byte that arrived.
    pub missing: Vec<(u64, u64)>,
}

/// The message a transfer moved, joined.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Made {
    /// The piece that completed it.
    pub at: At,
    /// How many bytes it has.
    pub bytes: u64,
    /// The number it is announced by.
    pub target: Option<u64>,
    /// The key it is read under.
    pub key: Result<String, NoKey>,
}

/// How far a transfer came.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// Offered or answered, and no piece seen.
    Offered,
    /// Pieces seen, and not all.
    Moving,
    /// Every piece seen.
    Whole,
    /// The sender said it has sent every piece.
    Ended,
    /// Every receiver that took it has answered the end.
    Released,
    /// Given up with every receiver.
    Aborted,
    /// Begun anew under its id before it was over.
    Superseded,
}

impl State {
    /// Every state.
    pub const ALL: [Self; 7] = [
        Self::Offered,
        Self::Moving,
        Self::Whole,
        Self::Ended,
        Self::Released,
        Self::Aborted,
        Self::Superseded,
    ];

    /// The word a machine reads for this state.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Offered => "offered",
            Self::Moving => "moving",
            Self::Whole => "whole",
            Self::Ended => "ended",
            Self::Released => "released",
            Self::Aborted => "aborted",
            Self::Superseded => "superseded",
        }
    }
}

/// One transfer: what its messages said, and what the ledger makes of them.
#[derive(Debug, Clone)]
pub struct Transfer {
    /// Its place, from 1, in the order the transfers of its ledger began: no
    /// other has it, though another may have its key.
    pub number: u64,
    /// What its messages name it by.
    pub key: TransferKey,
    /// Its protocol, with the keys its targets are named by.
    pub binding: TransferBinding,
    /// Its id, where its messages state one.
    pub id: Option<u64>,
    /// Its first message seen.
    pub begun: At,
    /// Its last.
    pub last: At,
    /// What it was offered as.
    pub offer: Option<Said>,
    /// Its receivers, in the order first named.
    pub receivers: Vec<Receiver>,
    /// How many messages named a receiver past [`MAX_RECEIVERS`].
    pub unlisted: u64,
    /// Whether an offer that names no receiver, and so is every one's, was seen.
    offered_to_all: bool,
    /// Its pieces.
    pub pieces: Pieces,
    /// The message they made.
    pub whole: Option<Made>,
    /// The sender's word that it has sent every piece.
    pub end: Option<Said>,
    /// The sender giving it up, with no receiver named.
    pub abort: Option<GivenUp>,
    /// Whether every receiver that took it had, at some time, answered the end.
    pub released: bool,
    /// Whether another transfer began under its id before it was over.
    pub superseded: bool,
    /// The longest time between two of its messages before it was released or
    /// given up.
    longest_silence_ns: Option<u64>,
    /// The length and the target its offer states, once seen.
    opened: Option<[Option<u64>; 2]>,
    /// How long its first piece is, once seen.
    first_piece: Option<u64>,
    /// Whether it completed, ended or was aborted: an offer of it now begins
    /// another.
    over: bool,
    /// When a message last named it, by the ledger's own count.
    touched: u64,
}

impl Transfer {
    fn new(
        number: u64,
        key: TransferKey,
        binding: &TransferBinding,
        id: Option<u64>,
        at: At,
    ) -> Self {
        Self {
            number,
            key,
            binding: binding.clone(),
            id,
            begun: at,
            last: at,
            offer: None,
            receivers: Vec::new(),
            unlisted: 0,
            offered_to_all: false,
            pieces: Pieces::default(),
            whole: None,
            end: None,
            abort: None,
            released: false,
            superseded: false,
            longest_silence_ns: None,
            opened: None,
            first_piece: None,
            over: false,
            touched: 0,
        }
    }

    /// How far it came.
    pub fn state(&self) -> State {
        if self.superseded {
            State::Superseded
        } else if self.released {
            State::Released
        } else if self.is_aborted() {
            State::Aborted
        } else if self.end.is_some() {
            State::Ended
        } else if self.whole.is_some() {
            State::Whole
        } else if self.pieces.seen > 0 {
            State::Moving
        } else {
            State::Offered
        }
    }

    /// The longest time between two of its messages before it was released or
    /// given up.
    pub fn longest_silence_ns(&self) -> Option<u64> {
        self.longest_silence_ns
    }

    /// Whether it was silent for longer than its messages say it may be, since
    /// its last one among them while it is open, `now_ns` being the capture's
    /// last instant; `None` where they do not say or no instant is known.
    pub fn is_past_lease(&self, now_ns: Option<u64>) -> Option<bool> {
        let lease_ns = self.lease_ms()?.saturating_mul(1_000_000);
        let open = !matches!(
            self.state(),
            State::Released | State::Aborted | State::Superseded
        ) && (self.whole.is_none() || self.binding.protocol.class(Class::End).is_some());
        let since = match (open, self.last.observed_at_ns, now_ns) {
            (true, Some(last), Some(now)) => Some(now.saturating_sub(last)),
            _ => None,
        };
        Some(self.longest_silence_ns.max(since)? > lease_ns)
    }

    /// How long it may be silent, as its messages say, in milliseconds.
    pub fn lease_ms(&self) -> Option<u64> {
        let answers = self.receivers.iter().filter_map(|r| r.answer.as_ref());
        let said = self.offer.iter().chain(answers);
        said.filter_map(|said| said.role(Role::LeaseMs)).min()
    }

    /// Whether every receiver still in play gave it up, or it was given up
    /// with them.
    fn is_aborted(&self) -> bool {
        let refused = |receiver: &Receiver| receiver.answered == Some(Answered::Refused);
        self.abort.is_some()
            || (self.receivers.iter().any(|r| r.abort.is_some())
                && self
                    .receivers
                    .iter()
                    .all(|r| r.abort.is_some() || refused(r)))
    }

    /// Whether every receiver of it refused it, the one an offer names by
    /// `number` among them: that offer is of another transfer under its id. One
    /// to a receiver not asked before is the next offer of this one, and one
    /// `seen` before its sender can have heard the refusal is this one's again.
    fn is_refused(&self, number: Option<u64>, seen: &Sighting<'_>) -> bool {
        let unheard = |refused: &At| {
            let (then, now) = (refused.observed_at_ns?, seen.at.observed_at_ns?);
            Some(now.checked_sub(then)? < seen.round_trip_ns?)
        };
        let mut asked = self
            .receivers
            .iter()
            .filter(|r| number.is_none() || r.number == number)
            .filter_map(|r| r.refused.as_ref())
            .peekable();
        asked.peek().is_some()
            && asked.all(|refused| unheard(refused) != Some(true))
            && self.receivers.iter().all(|r| r.refused.is_some())
    }

    /// Whether an offer of it was seen; `None` where its protocol has none.
    pub fn offer_seen(&self) -> Option<bool> {
        let offers = self.binding.protocol.class(Class::Offer).is_some();
        offers.then_some(self.offer.is_some())
    }

    /// Whether an offer of it to `receiver`, one of its own, was seen; `None`
    /// where its protocol has none.
    pub fn offer_seen_to(&self, receiver: &Receiver) -> Option<bool> {
        self.offer_seen()
            .map(|_| self.offered_to_all || receiver.offered)
    }

    /// Whether every receiver that took it has answered its end.
    fn is_released(&self) -> bool {
        if self.binding.protocol.class(Class::EndAnswer).is_none() {
            return self.end.is_some();
        }
        let took = |receiver: &&Receiver| {
            receiver.abort.is_none() && receiver.answered == Some(Answered::Accepted)
        };
        self.receivers.iter().any(|r| r.end_answer.is_some())
            && self
                .receivers
                .iter()
                .filter(took)
                .all(|r| r.end_answer.is_some())
    }

    /// The receiver a message names by `number`; one that names none is the
    /// only receiver's, where there is one.
    fn receiver(&mut self, number: Option<u64>) -> Option<&mut Receiver> {
        let listed = match number {
            None if self.receivers.len() == 1 => Some(0),
            _ => self.receivers.iter().position(|r| r.number == number),
        };
        let at = match listed {
            Some(at) => at,
            None if self.receivers.len() < MAX_RECEIVERS => {
                self.receivers.push(Receiver {
                    number,
                    ..Receiver::default()
                });
                self.receivers.len() - 1
            }
            None => {
                self.unlisted += 1;
                return None;
            }
        };
        self.receivers.get_mut(at)
    }

    /// Hear a message of `class` that is neither an offer nor a piece. One that
    /// names another sender than the offer does is of a transfer not seen, and
    /// is not heard: `false`.
    fn hear(&mut self, class: Class, seen: &Sighting<'_>, roles: &[(Role, u64)]) -> bool {
        let offered_by = self.offer.as_ref().and_then(|said| said.role(Role::Sender));
        if let (Some(offered), Some(named)) = (offered_by, role_of(roles, Role::Sender)) {
            if offered != named {
                return false;
            }
        }
        let number = role_of(roles, Role::Receiver);
        let sent = seen.from_low == self.key.from_low;
        match class {
            Class::Offer | Class::Piece => {}
            Class::End => {
                Said::hear(&mut self.end, seen.at, roles);
                #[cfg(feature = "dissect")]
                {
                    let confirms = self.binding.protocol.class(Class::EndAnswer).is_some();
                    for receiver in self.receivers.iter_mut() {
                        if number.is_none() || receiver.number == number {
                            receiver.part.end_asked(confirms);
                        }
                    }
                }
            }
            Class::Abort => {
                let by = if sent { Side::Sender } else { Side::Receiver };
                self.give_up(by, seen.at, roles);
            }
            Class::Answer | Class::EndAnswer | Class::AbortAnswer => {
                let word = answered(&self.binding.protocol, class, roles);
                let Some(receiver) = self.receiver(number) else {
                    return true;
                };
                if class == Class::Answer {
                    receiver.answered = word;
                    if word == Some(Answered::Refused) {
                        receiver.refused.get_or_insert(seen.at);
                    }
                }
                #[cfg(feature = "dissect")]
                match (class, word) {
                    (Class::Answer, Some(word)) => receiver.part.answered(word),
                    (_, Some(word)) => receiver.part.end_answered(word),
                    (_, None) => {}
                }
                let said = match class {
                    Class::Answer => &mut receiver.answer,
                    Class::EndAnswer => &mut receiver.end_answer,
                    _ => &mut receiver.abort_answer,
                };
                Said::hear(said, seen.at, roles);
            }
        }
        true
    }

    /// Hear that it is offered to the receiver a message names by `number`, or
    /// to every one where it names none.
    fn offered_to(&mut self, number: Option<u64>) {
        if number.is_some() {
            if let Some(receiver) = self.receiver(number) {
                receiver.offered = true;
            }
        } else {
            self.offered_to_all = true;
        }
        #[cfg(feature = "dissect")]
        for receiver in self.receivers.iter_mut() {
            if number.is_none() || receiver.number == number {
                receiver.part.offered();
            }
        }
    }

    /// Hear that `by` gives it up.
    fn give_up(&mut self, by: Side, at: At, roles: &[(Role, u64)]) {
        let number = role_of(roles, Role::Receiver);
        if by == Side::Sender && number.is_none() {
            GivenUp::hear(&mut self.abort, by, at, roles);
            #[cfg(feature = "dissect")]
            for receiver in self.receivers.iter_mut() {
                receiver.part.given_up(by);
            }
        } else if let Some(receiver) = self.receiver(number) {
            GivenUp::hear(&mut receiver.abort, by, at, roles);
            #[cfg(feature = "dissect")]
            receiver.part.given_up(by);
        }
    }

    /// The length and the target its offer states, where one was seen.
    fn announced(&self) -> (Option<u64>, Option<u64>) {
        let [total, target] = self.opened.unwrap_or_default();
        (total, target)
    }

    /// Settle what its last message changed.
    fn settle(&mut self) {
        self.released |= self.is_released();
        self.over |= self.whole.is_some() || self.end.is_some() || self.is_aborted();
    }
}

/// The transfers met so far.
#[derive(Debug, Clone, Default)]
pub struct TransferLedger {
    /// The transfers kept, by the order they began in.
    kept: BTreeMap<u64, Transfer>,
    /// The one each key names now.
    current: BTreeMap<TransferKey, u64>,
    pieces: SegmentLedger,
    /// How many began.
    begun: u64,
    /// How many were let go of to make room.
    let_go: u64,
    /// The one the last message made it let go of.
    displaced: Option<u64>,
    clock: u64,
    now_ns: Option<u64>,
}

impl TransferLedger {
    /// A ledger that has met nothing.
    pub fn new() -> Self {
        Self::default()
    }

    /// Name every transfer's list by where `moves` says it stands now.
    #[cfg(feature = "network-codecs")]
    pub(crate) fn relist(&mut self, moves: &crate::list_moves::ListMoves) {
        let Self {
            kept,
            current,
            pieces,
            begun: _,
            let_go: _,
            displaced: _,
            clock: _,
            now_ns: _,
        } = self;
        for transfer in kept.values_mut() {
            transfer.key.list = moves.list(transfer.key.list);
        }
        *current = core::mem::take(current)
            .into_iter()
            .map(|(key, number)| {
                let list = moves.list(key.list);
                (TransferKey { list, ..key }, number)
            })
            .collect();
        pieces.renumber_lists(|list| moves.list(list));
    }

    /// How many transfers it keeps.
    pub fn len(&self) -> usize {
        self.kept.len()
    }

    /// Whether it keeps none.
    pub fn is_empty(&self) -> bool {
        self.kept.is_empty()
    }

    /// The transfers it keeps, in the order they began.
    pub fn transfers(&self) -> impl Iterator<Item = &Transfer> {
        self.kept.values()
    }

    /// The transfer `number`, while it keeps it.
    pub fn get(&self, number: u64) -> Option<&Transfer> {
        self.kept.get(&number)
    }

    /// How many transfers it let go of to keep [`MAX_TRANSFERS`].
    pub fn let_go(&self) -> u64 {
        self.let_go
    }

    /// The transfer it let go of to keep the one the last message began.
    pub fn displaced(&self) -> Option<u64> {
        self.displaced
    }

    /// The last instant it was told of.
    pub fn now_ns(&self) -> Option<u64> {
        self.now_ns
    }

    /// The capture came to `now_ns`.
    pub fn tick(&mut self, now_ns: Option<u64>) {
        self.now_ns = self.now_ns.max(now_ns);
    }

    /// What `seen`, put on a key `binding` binds to a channel, is; `None` when
    /// it is not a message of that channel and does not look like one.
    pub fn receive(
        &mut self,
        binding: &TransferBinding,
        seen: &Sighting<'_>,
    ) -> Option<TransferMessage> {
        self.displaced = None;
        let message = match read(binding, seen.payload)? {
            Ok(message) => message,
            Err(why) => return Some(TransferMessage::faulty(None, Fault::NoMessage(why))),
        };
        self.clock += 1;
        self.tick(seen.at.observed_at_ns);
        let class = message.class;
        let id = message.role(Role::Id);
        let key = TransferKey {
            list: seen.list,
            from_low: seen.from_low,
            protocol: binding.protocol_at,
            id: id.unwrap_or(0),
        };
        let other = TransferKey {
            from_low: !key.from_low,
            ..key
        };
        let mut told = TransferMessage {
            class: Some(class),
            roles: Role::ALL
                .iter()
                .filter_map(|role| Some((*role, message.role(*role)?)))
                .collect(),
            fault: None,
            taken: Taken::default(),
            whole: None,
            offer_seen: binding
                .protocol
                .class(Class::Offer)
                .map(|_| class == Class::Offer),
            target: message.role(Role::Target),
            transfer: None,
            front_trimmed: false,
        };
        let known = |key: &TransferKey| self.current.contains_key(key);
        // Which transfer it is of. What only its sender or only a receiver says
        // tells its direction, and so which it is though nothing else of it was
        // seen; an abort does not.
        let of = match class {
            Class::Offer | Class::Piece => Some(key),
            Class::Answer | Class::EndAnswer => Some(other),
            Class::End => Some(key).filter(known),
            Class::Abort => [key, other].into_iter().find(known),
            Class::AbortAnswer => [other, key].into_iter().find(known),
        };
        let Some(of) = of else {
            return Some(told);
        };
        let heard = match class {
            Class::Offer => {
                self.offer(binding, of, seen, id, &mut told);
                true
            }
            Class::Piece => {
                self.piece(binding, of, &message, seen, &mut told);
                true
            }
            _ => {
                let transfer = self.meet(binding, of, seen, id, &mut told.taken);
                transfer.hear(class, seen, &told.roles)
            }
        };
        if let Some(transfer) = self.current.get(&of).and_then(|n| self.kept.get_mut(n)) {
            transfer.settle();
            if heard {
                told.transfer = Some(transfer.number);
                told.offer_seen = transfer.offer_seen();
                told.target = told.target.or(transfer.announced().1);
            }
        }
        Some(told)
    }

    /// The transfer `key` names, met again now; one met for the first time
    /// makes room for itself when there is none.
    fn meet(
        &mut self,
        binding: &TransferBinding,
        key: TransferKey,
        seen: &Sighting<'_>,
        id: Option<u64>,
        taken: &mut Taken,
    ) -> &mut Transfer {
        let number = match self.current.get(&key) {
            Some(number) => *number,
            None => {
                self.make_room(taken);
                self.begun += 1;
                self.current.insert(key, self.begun);
                self.begun
            }
        };
        let transfer = self
            .kept
            .entry(number)
            .or_insert_with(|| Transfer::new(number, key, binding, id, seen.at));
        let silence = match (transfer.last.observed_at_ns, seen.at.observed_at_ns) {
            (Some(last), Some(now)) => Some(now.saturating_sub(last)),
            _ => None,
        };
        if !transfer.released && !transfer.is_aborted() {
            transfer.longest_silence_ns = transfer.longest_silence_ns.max(silence);
        }
        transfer.last = seen.at;
        transfer.touched = self.clock;
        transfer
    }

    /// Make room for one transfer more.
    fn make_room(&mut self, taken: &mut Taken) {
        if self.kept.len() < MAX_TRANSFERS {
            return;
        }
        let oldest = self.kept.iter().min_by_key(|(_, t)| t.touched);
        let Some((number, key)) = oldest.map(|(number, t)| (*number, t.key)) else {
            return;
        };
        let _ = self.kept.remove(&number);
        self.let_go += 1;
        self.displaced = Some(number);
        if self.current.get(&key) == Some(&number) {
            let _ = self.current.remove(&key);
            let gone = self.pieces.let_go(&key.stream(), Ending::Evicted);
            taken.ended.extend(gone);
        }
    }

    /// Let the next message of `key` begin another transfer.
    fn begin_anew(&mut self, key: TransferKey) -> Option<crate::segment_chain::Ended> {
        let number = self.current.remove(&key)?;
        if let Some(transfer) = self.kept.get_mut(&number) {
            transfer.superseded = !transfer.over;
        }
        self.pieces.let_go(&key.stream(), Ending::Superseded)
    }

    /// Hear the offer `told`.
    fn offer(
        &mut self,
        binding: &TransferBinding,
        key: TransferKey,
        seen: &Sighting<'_>,
        id: Option<u64>,
        told: &mut TransferMessage,
    ) {
        let opens = [Role::Total, Role::Target].map(|role| role_of(&told.roles, role));
        let cut = cut(&binding.protocol, None, None, 0);
        told.fault = opens[0]
            .and_then(|total| cut.bad_total(total))
            .map(Fault::from);
        let number = role_of(&told.roles, Role::Receiver);
        let before = self.current.get(&key).and_then(|n| self.kept.get_mut(n));
        if before.is_some_and(|transfer| {
            transfer.over |= transfer.is_refused(number, seen);
            transfer.over
                || transfer
                    .opened
                    .map_or(transfer.pieces.seen > 0, |opened| opened != opens)
        }) {
            let gone = self.begin_anew(key);
            told.taken.ended.extend(gone);
        }
        let transfer = self.meet(binding, key, seen, id, &mut told.taken);
        transfer.opened = Some(opens);
        Said::hear(&mut transfer.offer, seen.at, &told.roles);
        transfer.offered_to(number);
    }

    /// Join the piece `message`.
    fn piece(
        &mut self,
        binding: &TransferBinding,
        key: TransferKey,
        message: &Message<'_>,
        seen: &Sighting<'_>,
        told: &mut TransferMessage,
    ) {
        let protocol = &*binding.protocol;
        let id = message.role(Role::Id);
        // With no id to tell them apart, the piece at the front of a message is
        // the next one's when the last is over; a piece in arrival order says no
        // place, so any may be.
        let arrival = protocol.order() == PieceOrder::Arrival;
        let front = arrival || message.role(Role::Index).or(message.role(Role::Offset)) == Some(0);
        let current = self.current.get(&key).and_then(|n| self.kept.get(n));
        if front && id.is_none() && current.is_some_and(|transfer| transfer.over) {
            let _ = self.begin_anew(key);
        }
        let transfer = self.meet(binding, key, seen, id, &mut told.taken);
        transfer.pieces.seen += 1;
        let (total, target) = transfer.announced();
        let total = message.role(Role::Total).or(total);
        let target = message.role(Role::Target).or(target);
        let arrived = transfer.pieces.bytes;
        let offset = match cut(protocol, total, transfer.first_piece, arrived).place(message) {
            Ok(offset) => offset,
            Err(why) => {
                transfer.pieces.faulty += 1;
                told.fault = Some(why.into());
                return;
            }
        };
        if offset == 0 {
            transfer.first_piece = Some(message.chunk.len() as u64);
        }
        let part = Part {
            transfer: key.id,
            total,
            offset,
            last: message.role(Role::Last).is_some_and(|last| last != 0),
            chunk: message.chunk,
        };
        let mut taken = self.pieces.join(key.stream(), &part);
        let joined = taken.joined.take();
        taken.ended.splice(0..0, told.taken.ended.drain(..));
        told.fault = taken.unjoined.map(Fault::Unjoined);
        let transfer = self.meet(binding, key, seen, id, &mut taken);
        let pieces = &mut transfer.pieces;
        if told.fault.is_some() {
            pieces.faulty += 1;
        } else {
            if taken.overlap || taken.place == Some(Place::AfterClosing) {
                pieces.repeated += 1;
            } else {
                pieces.bytes += part.chunk.len() as u64;
            }
            pieces.missing.clone_from(&taken.missing);
        }
        told.taken = taken;
        let Some(bytes) = joined else {
            return;
        };
        let read_under = key_of(binding, target)
            .unwrap_or(Ok(seen.keyexpr))
            .map(String::from);
        transfer.whole = Some(Made {
            at: seen.at,
            bytes: bytes.len() as u64,
            target,
            key: read_under.clone(),
        });
        told.whole = Some(Whole {
            target,
            key: read_under,
            bytes,
        });
    }
}

/// What says where a piece stands in a message of `protocol`.
/// `arrived` is how many bytes of the message were joined before the piece.
fn cut(protocol: &TransferProtocol, total: Option<u64>, first: Option<u64>, arrived: u64) -> Cut {
    Cut {
        piece_size: protocol.piece_size(),
        total_max: protocol.total_max(),
        total,
        first,
        next: (protocol.order() == PieceOrder::Arrival).then_some(arrived),
    }
}

impl From<NoPlace> for Fault {
    fn from(why: NoPlace) -> Self {
        let why = match why {
            NoPlace::EmptyTotal => Misplaced::EmptyTotal,
            NoPlace::TotalPastMax => Misplaced::TotalPastMax,
            NoPlace::EmptyChunk => Misplaced::EmptyChunk,
            NoPlace::PastTotal => Misplaced::PastTotal,
            NoPlace::FirstPieceMissing => return Self::FirstPieceMissing,
            NoPlace::PieceLength => return Self::PieceLength,
        };
        Self::Unjoined(Unjoined::Misplaced(why))
    }
}
