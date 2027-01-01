// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The messages an endpoint sends: each with its receivers, and what is said to each.

use core::num::NonZeroUsize;

use wz_session_core::duty_outbox::Duties;
use wz_session_core::transfer_procedure::{
    Peer, PeerEvent, PeerState, Sending, SendingEvent, SendingState,
};

mod links;

pub use links::ListenerSlot;

use self::links::{Links, Rest};
use super::receiving::given_up_by;
use super::{End, Endpoint, Event, Heard, Node, Outcome, Owed, Receiver, Says, SendRefused, Slots};
use crate::transfer_message::{
    self, Answered, Class, IdCount, Message, Numbers, OfferResult, PieceSize, Role, To,
};

/// A message being sent.
pub struct MessageSlot<'w> {
    handle: u32,
    whole: &'w [u8],
    /// What its samples say: the transfer it is in, which stays, and what the last of them said of
    /// its receiver and its piece.
    numbers: Numbers,
    sending: Sending,
    /// How many bytes a piece has in this transfer.
    piece: NonZeroUsize,
    /// Where the next piece starts.
    offset: usize,
    /// The first receiver the next piece has not been put to.
    cursor: usize,
    /// What the links its pieces were put to the key on came to.
    links: Links,
}

/// One receiver of a message being sent.
pub struct ReceiverSlot {
    /// The message, by its place.
    message: usize,
    number: u64,
    /// The node it is at, when that is known.
    node: Option<Node>,
    /// Whether its node is the one that answers first.
    learns: bool,
    peer: Peer,
    /// What its machine asked for and is not done.
    owed: Duties,
    /// When what it waits for is over. A busy one's time is kept from its answer on, over the
    /// transfer of another that it waits out.
    due: Option<u64>,
    /// How often the question it is at was put.
    asked: u32,
    /// How often it was busy in this transfer.
    busy: u32,
    /// The size of a piece it takes.
    piece: Option<u64>,
    /// What it last said.
    result: Option<u64>,
    /// Whether the program was told of its end.
    told: bool,
    /// The result of its answer to the offer, when the protocol names it.
    answer: Option<OfferResult>,
    /// Since when none of its puts was taken by the session, while one is not.
    held: Option<u64>,
    /// Whether its last put was not taken, so nothing is put to it until the next poll.
    waits: bool,
}

impl<'w> MessageSlot<'w> {
    /// What its samples say.
    #[inline]
    pub(super) fn numbers(&self) -> &Numbers {
        &self.numbers
    }

    /// Let its numbers be those of a message of `class` to `receiver`, and answer its node.
    #[inline]
    pub(super) fn say(&mut self, receiver: &ReceiverSlot, class: Class) -> Option<Node> {
        let moved = match class {
            Class::End => self.whole.len(),
            _ => self.offset,
        };
        self.numbers.set(Role::Receiver, receiver.number);
        self.numbers.set(Role::Moved, moved as u64);
        receiver.node
    }

    /// Let its numbers be those of its next piece, put to `receiver` or to the key, and answer the
    /// piece's chunk.
    #[inline]
    pub(super) fn say_piece(&mut self, receiver: Option<&ReceiverSlot>) -> Option<&'w [u8]> {
        let rest = self.whole.get(self.offset..)?;
        let chunk = rest.get(..self.piece.get()).unwrap_or(rest);
        // A piece for every receiver names none.
        self.numbers
            .set(Role::Receiver, receiver.map_or(0, |r| r.number));
        self.numbers
            .set(Role::Index, (self.offset / self.piece) as u64);
        self.numbers.set(Role::Offset, self.offset as u64);
        self.numbers
            .set(Role::Last, u64::from(chunk.len() == rest.len()));
        self.numbers.set(Role::ChunkBytes, chunk.len() as u64);
        Some(chunk)
    }
}

impl ReceiverSlot {
    /// The message it is of, by its place.
    #[inline]
    pub(super) fn message(&self) -> usize {
        self.message
    }

    /// The node what it is told is put to.
    #[inline]
    pub(super) fn node(&self) -> Option<Node> {
        self.node
    }

    /// Whether `from` is another node than its own, where its own is the one that answered first.
    fn is_another_s(&self, from: Option<Node>) -> bool {
        self.learns && from.is_some() && self.node.is_some() && from != self.node
    }

    /// The class of message it is owed.
    #[inline]
    fn owed_class(&self) -> Option<Class> {
        if self.owed.has(Peer::SEND_ABORT) {
            Some(Class::Abort)
        } else if self.owed.has(Peer::SEND_OFFER) {
            Some(Class::Offer)
        } else if self.owed.has(Peer::ASK_END) {
            Some(Class::End)
        } else {
            None
        }
    }

    #[inline]
    fn takes_pieces(&self) -> bool {
        self.peer.state() == PeerState::Accepted
    }

    /// What the session made of a put to it, at `now_ms`.
    #[inline]
    fn put(&mut self, outcome: Outcome, now_ms: u64) {
        match outcome {
            Outcome::Later => {
                self.held.get_or_insert(now_ms);
                self.waits = true;
            }
            Outcome::Sent | Outcome::Unreachable => self.held = None,
        }
    }

    /// When it is given up for none of its puts being taken, `stall_ms` after the first one was
    /// not; only while it owes the transfer a put.
    fn stalls(&self, stall_ms: u64) -> Option<u64> {
        let state = self.peer.state();
        let owes = matches!(
            state,
            PeerState::Offering | PeerState::Accepted | PeerState::Releasing
        );
        self.held
            .filter(|_| owes)
            .map(|since| since.saturating_add(stall_ms))
    }
}

/// The word that a message was given up, for a receiver its session took none of its puts for,
/// kept past the message's end: the program was told of that end, and the receiver holds room for
/// the message until it is told too.
pub struct LastWord {
    /// What it says.
    numbers: Numbers,
    /// The node it goes to, when it goes to one.
    node: Option<Node>,
    /// Whether it names no receiver, and so is said to every one of its message.
    to_all: bool,
    /// Whether it was not taken, so it is not put until the next poll.
    waits: bool,
}

impl LastWord {
    /// What it says.
    #[inline]
    pub(super) fn numbers(&self) -> &Numbers {
        &self.numbers
    }

    /// The node it is put to.
    #[inline]
    pub(super) fn node(&self) -> Option<Node> {
        self.node
    }

    /// Whether the receiver known by `number`, at `node` when that is known, is one it is for.
    fn is_for(&self, number: u64, node: Option<Node>) -> bool {
        let named = self.to_all || self.numbers.or_zero(Role::Receiver) == number;
        named && (self.node.is_none() || node.is_none() || self.node == node)
    }
}

/// How the receivers of a message stand.
#[derive(Default)]
struct Standing {
    /// Those that have not come to an end.
    open: usize,
    /// Those being asked whether they take it.
    asked: usize,
    /// Those that took it.
    took: usize,
}

/// Whether the transfer of a receiver in `state` no longer awaits its answer to the offer, nor has
/// had it.
const fn has_moved_on(state: PeerState) -> bool {
    !matches!(
        state,
        PeerState::Offering
            | PeerState::Accepted
            | PeerState::Releasing
            | PeerState::Released
            | PeerState::Sent
            | PeerState::Unconfirmed
    )
}

/// The receiver that says `message`, when it states one.
fn said_by(message: &Message<'_>) -> Option<u64> {
    let receiver = message.role(Role::Receiver);
    receiver.or(message.role(Role::Initiator))
}

/// What the pieces of a message come to.
enum Next {
    /// One is put, to this receiver or to the key's subscribers.
    Piece(Option<usize>),
    /// One that went to the key's subscribers is put to this listener alone.
    Rest(usize),
    /// The receivers left to put the round's piece to came to their end, stalled or gone.
    RoundOver,
    /// None is to be put now.
    Nothing,
}

impl<'w> Endpoint<'_, 'w> {
    /// Send `whole`, the message its protocol knows by `target` and, where its messages state one,
    /// the instance of it `key` names, to the receivers `to`, and answer the number its events name
    /// it by. The endpoint reads `whole` until [`Event::Over`].
    #[inline(never)]
    pub fn send(
        &mut self,
        whole: &'w [u8],
        target: u64,
        key: Option<u64>,
        to: &[Receiver],
    ) -> Result<u32, SendRefused> {
        let mut rows = self.plan.classes.iter().flatten();
        let keyed = rows.any(|row| row.roles.cell(Role::Key).is_some());
        if key.is_some() != keyed {
            return Err(SendRefused::Key);
        }
        if whole.is_empty() {
            return Err(SendRefused::Empty);
        }
        if whole.len() as u64 > self.plan.total_max {
            return Err(SendRefused::TooLarge);
        }
        if to.is_empty() {
            return Err(SendRefused::NoReceiver);
        }
        let twice = |(n, one): (usize, &Receiver)| {
            let mut before = to.iter().take(n);
            before.any(|other| other.number == one.number)
        };
        if to.iter().enumerate().any(twice) {
            return Err(SendRefused::SameReceiver);
        }
        let puts_to_nodes = self.puts_to_nodes();
        if puts_to_nodes && !self.learns_nodes() && to.iter().any(|one| one.node.is_none()) {
            return Err(SendRefused::Node);
        }
        let free = self.receivers.iter().filter(|slot| slot.is_none()).count();
        // With no id, two transfers are told apart by what every message states of them.
        let plan = &self.plan;
        let apart = |m: &MessageSlot<'_>| {
            (plan.tells_apart(Role::Target) && m.numbers.or_zero(Role::Target) != target)
                || (plan.tells_apart(Role::Key) && m.numbers.or_zero(Role::Key) != key.unwrap_or(0))
        };
        let alone = plan.id_count.is_none() && self.messages.iter().flatten().any(|m| !apart(m));
        let empty = self.messages.iter().position(Option::is_none);
        let Some(at) = empty.filter(|_| free >= to.len() && !alone) else {
            return Err(SendRefused::NoRoom);
        };
        let (sending, _) = Sending::new();
        let handle = self.handle;
        let id = self.next_id();
        let mut numbers = Numbers::NONE;
        numbers.set(Role::Id, id);
        numbers.set(Role::Sender, self.options.me);
        numbers.set(Role::Target, target);
        numbers.set(Role::Key, key.unwrap_or(0));
        numbers.set(Role::Version, self.plan.version.unwrap_or(0));
        numbers.set(Role::Total, whole.len() as u64);
        numbers.set(Role::PieceBytes, self.piece_bytes.get() as u64);
        numbers.set(Role::LeaseMs, self.options.lease_ms);
        numbers.set(Role::Initiator, self.options.me);
        let Some(slot) = self.messages.get_mut(at) else {
            return Err(SendRefused::NoRoom);
        };
        *slot = Some(MessageSlot {
            handle,
            whole,
            numbers,
            sending,
            piece: self.piece_bytes,
            offset: 0,
            cursor: 0,
            links: Links::default(),
        });
        let last_words = &*self.last_words;
        let mut empty = self.receivers.iter_mut().filter(|slot| slot.is_none());
        for (one, slot) in to.iter().zip(&mut empty) {
            let (peer, owed) = Peer::new();
            let mut kept = last_words.iter().flatten().filter(|word| word.waits);
            *slot = Some(ReceiverSlot {
                message: at,
                number: one.number,
                node: one.node,
                learns: puts_to_nodes && one.node.is_none(),
                peer,
                owed,
                due: None,
                asked: 0,
                busy: 0,
                piece: None,
                result: None,
                told: false,
                answer: None,
                held: None,
                waits: kept.any(|word| word.is_for(one.number, one.node)),
            });
        }
        if !self.is_writable(at) {
            self.forget(at);
            return Err(SendRefused::Unwritable);
        }
        self.handle = self.handle.wrapping_add(1);
        self.offer(at);
        self.review(at);
        Ok(handle)
    }

    /// Give up the message `handle`, telling its receivers `reason`. `false` when none is called
    /// that or it is over.
    #[inline(never)]
    pub fn cancel(&mut self, handle: u32, reason: u64) -> bool {
        let called = |slot: &Option<MessageSlot<'_>>| {
            let is = |m: &MessageSlot<'_>| m.handle == handle;
            slot.as_ref()
                .is_some_and(|m| is(m) && m.sending.state() != SendingState::Over)
        };
        let Some(at) = self.messages.iter().position(called) else {
            return false;
        };
        if let Some(message) = self.messages.held_mut(at) {
            message.numbers.set(Role::Reason, reason);
        }
        self.cancel_at(at);
        true
    }

    /// Give up the message at `at`.
    pub(super) fn cancel_at(&mut self, at: usize) {
        self.drive_all(at, PeerEvent::MessageCancelled);
        self.review(at);
    }

    /// Whether the protocol puts the messages of a class to one node.
    fn puts_to_nodes(&self) -> bool {
        let mut rows = self.plan.classes.iter().flatten();
        rows.any(|row| row.to == To::Node)
    }

    /// Whether an answer to an offer put to the key says at which node a receiver is, before
    /// anything is put to it there.
    fn learns_nodes(&self) -> bool {
        let offer = self.plan.class(Class::Offer);
        offer.is_some_and(|row| row.to == To::Key) && self.plan.class(Class::Answer).is_some()
    }

    /// Whether every number of the message at `at` fits its place, the last piece's among them.
    fn is_writable(&mut self, at: usize) -> bool {
        let Some(message) = self.messages.held_mut(at) else {
            return false;
        };
        // What its end and its last piece say: no piece before that one says a larger number.
        let len = message.whole.len();
        let last = len.saturating_sub(1) / message.piece;
        let piece = message.piece.get();
        let numbers = &mut message.numbers;
        numbers.set(Role::Moved, len as u64);
        numbers.set(Role::Index, last as u64);
        numbers.set(Role::Offset, last.saturating_mul(piece) as u64);
        numbers.set(Role::Last, 1);
        numbers.set(Role::ChunkBytes, piece.min(len) as u64);
        let mut receivers = self.receivers.iter().flatten().filter(|r| r.message == at);
        receivers.all(|receiver| {
            numbers.set(Role::Receiver, receiver.number);
            [Class::Offer, Class::End, Class::Piece]
                .iter()
                .filter_map(|class| self.plan.class(*class))
                .all(|row| transfer_message::fits(row, numbers))
        })
    }

    /// Whether the receiver at `of` is one of the message at `at`.
    #[inline]
    fn is_of(&self, of: usize, at: usize) -> bool {
        self.receivers.held(of).is_some_and(|r| r.message == at)
    }

    /// The receivers of the message at `at`.
    #[inline]
    fn receivers_of(&self, at: usize) -> impl Iterator<Item = (usize, &ReceiverSlot)> + '_ {
        let slots = self.receivers.iter().enumerate();
        slots.filter_map(move |(of, slot)| {
            let receiver = slot.as_ref()?;
            (receiver.message == at).then_some((of, receiver))
        })
    }

    /// Let go of the message at `at` and of its receivers.
    fn forget(&mut self, at: usize) {
        self.unwrite_piece(at);
        if let Some(slot) = self.messages.get_mut(at) {
            *slot = None;
        }
        for slot in self.receivers.iter_mut() {
            if slot.as_ref().is_some_and(|r| r.message == at) {
                *slot = None;
            }
        }
    }

    /// The piece of the message at `at` that was written, if one was, is no longer the one it
    /// comes to: what comes of putting it says nothing of where the message is.
    fn unwrite_piece(&mut self, at: usize) {
        if matches!(self.written, Some(Owed::Piece(of, _) | Owed::Rest(of, _)) if of == at) {
            self.written = None;
        }
    }

    /// Tell the machine of every receiver of the message at `at` that `event` happened.
    #[inline(never)]
    fn drive_all(&mut self, at: usize, event: PeerEvent) {
        for of in 0..self.receivers.len() {
            if self.is_of(of, at) {
                self.drive(of, event);
            }
        }
    }

    /// Whether nothing of its message was put to the receiver at `of`, so it holds nothing to give
    /// up. What was written and is not settled may have been put.
    fn holds_nothing(&self, of: usize) -> bool {
        let Some(receiver) = self.receivers.held(of) else {
            return false;
        };
        let at = receiver.message;
        let written = match self.written {
            Some(Owed::Said(to, class)) => {
                to == of || (!self.names_receiver(class) && self.is_of(to, at))
            }
            Some(Owed::Piece(on, to)) => on == at && to.is_none_or(|to| to == of),
            Some(Owed::Rest(on, _)) => on == at,
            Some(Owed::Reply(_) | Owed::Word(..) | Owed::Last(_)) | None => false,
        };
        let never_put = match receiver.peer.state() {
            PeerState::Offering => receiver.asked == 0 && receiver.owed.has(Peer::SEND_OFFER),
            // One that took an offer holds room; with none, the first piece is the first it hears.
            PeerState::Accepted => {
                self.plan.class(Class::Offer).is_none()
                    && self
                        .messages
                        .held(at)
                        .is_some_and(|m| m.offset == 0 && m.cursor <= of && !m.links.any())
            }
            _ => false,
        };
        never_put && !written
    }

    /// Whether the receiver at `of` can be told that its message is given up: the protocol has the
    /// word, every number of it fits its place, and the node it goes to is known.
    fn can_give_up(&mut self, of: usize) -> bool {
        let Some(row) = self.plan.class(Class::Abort) else {
            return false;
        };
        let Some(receiver) = self.receivers.held(of) else {
            return false;
        };
        let Some(message) = self.messages.held_mut(receiver.message) else {
            return false;
        };
        let node = message.say(receiver, Class::Abort);
        (row.to == To::Key || node.is_some()) && transfer_message::fits(row, message.numbers())
    }

    /// Tell the machine of the receiver at `of` that `event` happened. It is owed the word that the
    /// message is given up only where it may hold some of it and the word can be put: the message
    /// is over for the program once no receiver is owed one (`Self::over_event`).
    #[inline(never)]
    fn drive(&mut self, of: usize, event: PeerEvent) {
        let holds_nothing = self.holds_nothing(of);
        let Some(receiver) = self.receivers.held_mut(of) else {
            return;
        };
        let before = receiver.peer.state();
        let asked = receiver.peer.drive(event);
        let moved = receiver.peer.state() != before;
        if moved || !asked.is_empty() {
            receiver.owed = asked;
            if !matches!(
                receiver.peer.state(),
                PeerState::Waiting | PeerState::Deferred
            ) {
                receiver.due = None;
            }
        }
        if moved {
            receiver.asked = 0;
        }
        if asked.has(Peer::SEND_ABORT) && (holds_nothing || !self.can_give_up(of)) {
            if let Some(receiver) = self.receivers.held_mut(of) {
                receiver.owed = Duties::default();
            }
        }
    }

    /// Bring the message at `at` to where its receivers are.
    #[inline(never)]
    fn review(&mut self, at: usize) {
        while let Some(event) = self.comes_to(at) {
            let Some(message) = self.messages.held_mut(at) else {
                return;
            };
            let asked = message.sending.drive(event);
            if asked.has(Sending::BEGIN_TRANSFER) {
                self.begin_transfer(at);
            }
            if asked.has(Sending::BEGIN_PIECES) {
                self.begin_pieces(at);
            }
            if asked.has(Sending::BEGIN_RELEASE) {
                self.begin_release(at);
            }
        }
    }

    /// What the receivers of the message at `at` come to, when they come to something.
    fn comes_to(&self, at: usize) -> Option<SendingEvent> {
        let message = self.messages.held(at)?;
        let state = message.sending.state();
        let mut standing = Standing::default();
        for (_, receiver) in self.receivers_of(at) {
            match receiver.peer.state() {
                PeerState::Offering => standing.asked += 1,
                PeerState::Accepted | PeerState::Releasing => standing.took += 1,
                PeerState::Waiting | PeerState::Deferred => {}
                _ => continue,
            }
            standing.open += 1;
        }
        let Standing { open, asked, took } = standing;
        match state {
            SendingState::Over => None,
            _ if open == 0 => Some(SendingEvent::MessageOver),
            SendingState::Gathering if asked == 0 && took > 0 => Some(SendingEvent::ReceiversReady),
            SendingState::Moving | SendingState::Releasing if took == 0 => {
                Some(SendingEvent::TransferNext)
            }
            _ => None,
        }
    }

    /// Start the next transfer of the message at `at`.
    fn begin_transfer(&mut self, at: usize) {
        let id = self.next_id();
        if let Some(message) = self.messages.held_mut(at) {
            message.numbers.set(Role::Id, id);
        }
        self.offer(at);
    }

    /// Offer the transfer the message at `at` is in to the receivers that are to have it: those
    /// that were busy in the transfer before it are asked once the time they named is over.
    fn offer(&mut self, at: usize) {
        let offers = self.plan.class(Class::Offer).is_some();
        for of in 0..self.receivers.len() {
            if !self.is_of(of, at) {
                continue;
            }
            if let Some(receiver) = self.receivers.held_mut(of) {
                receiver.busy = 0;
                receiver.piece = None;
            }
            self.drive(of, PeerEvent::TransferNext);
            if !offers {
                self.drive(of, PeerEvent::AnswerAccepted);
            }
        }
    }

    /// The next id, and one none of the messages has where its count goes so far.
    fn next_id(&mut self) -> u64 {
        let Some(IdCount { lsb, width }) = self.plan.id_count else {
            return 0;
        };
        let ones = u64::MAX >> (64 - u32::from(width));
        let rest = self.options.id & !(ones << lsb);
        // One of as many ids and one more is free, when there are that many.
        let taken = self.messages.len().saturating_add(self.last_words.len());
        for _ in 0..taken {
            let id = rest | ((self.count & ones) << lsb);
            self.count = self.count.wrapping_add(1);
            let mut messages = self.messages.iter().flatten().map(|m| &m.numbers);
            let mut words = self.last_words.iter().flatten().map(|word| &word.numbers);
            let is = |numbers: &Numbers| numbers.or_zero(Role::Id) == id;
            if !messages.any(is) && !words.any(is) {
                return id;
            }
        }
        rest | ((self.count & ones) << lsb)
    }

    /// Start the pieces of the message at `at`, for the receivers that took it.
    fn begin_pieces(&mut self, at: usize) {
        self.drive_all(at, PeerEvent::TransferMoving);
        let taken = self.receivers_of(at).filter(|(_, r)| r.takes_pieces());
        let least = taken.filter_map(|(_, r)| r.piece).min();
        let piece = match (self.plan.piece_size, least) {
            (Some(PieceSize::Bytes(_)), _) | (_, None) => self.piece_bytes,
            (_, Some(least)) => usize::try_from(least)
                .ok()
                .and_then(NonZeroUsize::new)
                .map_or(self.piece_bytes, |b| b.min(self.piece_bytes)),
        };
        self.unwrite_piece(at);
        if let Some(message) = self.messages.held_mut(at) {
            message.piece = piece;
            message.offset = 0;
            message.cursor = 0;
            message.links = Links::default();
        }
    }

    /// Ask the receivers the message at `at` went to for its end.
    fn begin_release(&mut self, at: usize) {
        let event = match self.plan.class(Class::End) {
            Some(_) => PeerEvent::ReleaseDue,
            None => PeerEvent::ReleaseNone,
        };
        self.drive_all(at, event);
    }

    /// The message to say to a receiver next.
    #[inline]
    pub(super) fn owed_to_receivers(&self) -> Option<Owed> {
        let mut slots = self.receivers.iter().enumerate();
        slots.find_map(|(of, slot)| {
            let receiver = slot.as_ref().filter(|r| !r.waits)?;
            Some(Owed::Said(of, receiver.owed_class()?))
        })
    }

    /// The piece to put next, of the messages in turn; none of one whose next piece goes to a
    /// receiver that waits.
    #[inline]
    pub(super) fn owed_piece(&mut self) -> Option<Owed> {
        let to_node = self.plan.class(Class::Piece)?.to == To::Node;
        let mut at = self.turn;
        let mut left = self.messages.len();
        while left != 0 {
            if at >= self.messages.len() {
                at = 0;
            }
            match self.next_of(at, to_node) {
                Next::Piece(to) => return Some(Owed::Piece(at, to)),
                Next::Rest(listener) => return Some(Owed::Rest(at, listener)),
                // The message is looked at again, at its next round or past its pieces.
                Next::RoundOver => {
                    self.end_round(at);
                    continue;
                }
                Next::Nothing => {}
            }
            at += 1;
            left -= 1;
        }
        None
    }

    /// Whether a piece is owed now of any message, asked without taking the turn of any.
    pub(super) fn owes_pieces(&self) -> bool {
        let Some(row) = self.plan.class(Class::Piece) else {
            return false;
        };
        let to_node = row.to == To::Node;
        (0..self.messages.len()).any(|at| !matches!(self.next_of(at, to_node), Next::Nothing))
    }

    /// What the pieces of the message at `at` come to, put `to_node` or to the key.
    #[inline]
    fn next_of(&self, at: usize, to_node: bool) -> Next {
        let moving = |m: &&MessageSlot<'_>| m.sending.state() == SendingState::Moving;
        let Some(message) = self.messages.held(at).filter(moving) else {
            return Next::Nothing;
        };
        let mut takes = false;
        for (of, receiver) in self.receivers_of(at) {
            if !receiver.takes_pieces() {
                continue;
            }
            takes = true;
            // To the key, a piece is put once for all of them; to a node, to the first not served.
            let served = to_node && of < message.cursor;
            if !served && receiver.waits {
                return Next::Nothing;
            }
            if !served && to_node {
                return Next::Piece(Some(of));
            }
        }
        match (to_node, takes) {
            (false, _) => match self.rest_of(at) {
                Rest::Key => Next::Piece(None),
                Rest::Listener(listener) => Next::Rest(listener),
                Rest::Waits => Next::Nothing,
            },
            (true, true) => Next::RoundOver,
            (true, false) => Next::Nothing,
        }
    }

    /// The receiver at `of` may be put to again.
    pub(super) fn put_again(&mut self, of: usize) {
        if let Some(receiver) = self.receivers.held_mut(of) {
            receiver.waits = false;
        }
    }

    /// The receiver the next piece of the message at `at` is put to: the first that takes pieces
    /// and has not had it.
    #[inline]
    fn next_receiver(&self, at: usize) -> Option<usize> {
        let cursor = self.messages.held(at)?.cursor;
        let mut takes = self.receivers_of(at).filter(|(_, r)| r.takes_pieces());
        takes.find(|(of, _)| *of >= cursor).map(|(of, _)| of)
    }

    /// Whether a message of `class` names its receiver: one that does not is said to all of them.
    fn names_receiver(&self, class: Class) -> bool {
        let named = |row: &transfer_message::ClassPlan<'_>| {
            row.to == To::Node || row.roles.cell(Role::Receiver).is_some()
        };
        self.plan.class(class).is_none_or(named)
    }

    /// The message of `class` to the receiver at `of` was put.
    #[inline(never)]
    pub(super) fn said(&mut self, of: usize, class: Class, outcome: Outcome, now_ms: u64) {
        let Some(at) = self.receivers.held(of).map(|r| r.message) else {
            return;
        };
        let to_all = !self.names_receiver(class);
        for other in 0..self.receivers.len() {
            if other != of && !(to_all && self.is_of(other, at)) {
                continue;
            }
            let Some(receiver) = self.receivers.held_mut(other) else {
                continue;
            };
            if receiver.owed_class() != Some(class) {
                continue;
            }
            receiver.put(outcome, now_ms);
            if outcome == Outcome::Later {
                // The end of the message waits for no receiver that takes nothing: the word is
                // owed on without it.
                if receiver.peer.is_over() {
                    receiver.owed = Duties::default();
                    if other == of {
                        self.keep_last_word(of, to_all, now_ms);
                    }
                }
                continue;
            }
            receiver.owed = Duties::default();
            if outcome == Outcome::Unreachable {
                self.drive(other, PeerEvent::PeerGone);
                continue;
            }
            receiver.asked = receiver.asked.saturating_add(1);
            receiver.due = match class {
                Class::Offer => Some(now_ms.saturating_add(self.options.answer_ms)),
                Class::End => Some(now_ms.saturating_add(self.options.end_ms)),
                _ => None,
            };
            // What the protocol has no answer to is not waited on.
            match class {
                Class::Offer if self.plan.class(Class::Answer).is_none() => {
                    self.drive(other, PeerEvent::AnswerAccepted);
                }
                Class::End if self.plan.class(Class::EndAnswer).is_none() => {
                    self.drive(other, PeerEvent::EndNever);
                }
                _ => {}
            }
        }
        self.review(at);
    }

    /// Keep the word that its message was given up for the receiver at `of`, whose message is over
    /// without it. A program that gives up more messages than the endpoint has receivers while none
    /// of their words is taken leaves the last of them to the receiver's own lease.
    fn keep_last_word(&mut self, of: usize, to_all: bool, now_ms: u64) {
        let Some(receiver) = self.receivers.held(of) else {
            return;
        };
        let Some(message) = self.messages.held_mut(receiver.message) else {
            return;
        };
        let node = message.say(receiver, Class::Abort);
        let word = LastWord {
            numbers: message.numbers,
            node,
            to_all,
            waits: true,
        };
        if let Some(empty) = self.last_words.iter_mut().find(|slot| slot.is_none()) {
            *empty = Some(word);
            self.hold_up(now_ms);
        }
    }

    /// The word kept past its message's end to put next.
    #[inline]
    pub(super) fn owed_last_word(&self) -> Option<Owed> {
        let owed = |slot: &Option<LastWord>| slot.as_ref().is_some_and(|word| !word.waits);
        self.last_words.iter().position(owed).map(Owed::Last)
    }

    /// The words kept past their messages' ends may be put again.
    pub(super) fn last_words_again(&mut self) {
        for word in self.last_words.iter_mut().flatten() {
            word.waits = false;
        }
    }

    /// The word kept at `at` was put, or is said no more.
    pub(super) fn forget_last_word(&mut self, at: usize) {
        if let Some(slot) = self.last_words.get_mut(at) {
            *slot = None;
        }
    }

    /// The word kept at `at` was put: while it is not taken, its receiver is offered nothing, which
    /// counts as a put of the next message the session did not take.
    #[inline(never)]
    pub(super) fn last_word_put(&mut self, at: usize, outcome: Outcome, now_ms: u64) {
        if outcome != Outcome::Later {
            return self.forget_last_word(at);
        }
        if let Some(word) = self.last_words.held_mut(at) {
            word.waits = true;
        }
        self.hold_up(now_ms);
        for of in 0..self.receivers.len() {
            if !self.holds_nothing(of) {
                continue;
            }
            let Some(receiver) = self.receivers.held_mut(of) else {
                continue;
            };
            let word = self.last_words.held(at);
            if word.is_some_and(|word| word.is_for(receiver.number, receiver.node)) {
                receiver.put(outcome, now_ms);
            }
        }
    }

    /// The message of `class` to the receiver at `of` cannot be put.
    pub(super) fn cannot_say(&mut self, of: usize, class: Class) {
        let Some(receiver) = self.receivers.held_mut(of) else {
            return;
        };
        let at = receiver.message;
        receiver.owed = Duties::default();
        match class {
            Class::Offer => self.drive(of, PeerEvent::AnswerNever),
            Class::End => self.drive(of, PeerEvent::EndNever),
            _ => {}
        }
        self.review(at);
    }

    /// The next piece of the message at `at` was put, to the receiver `to` or to the key.
    #[inline]
    pub(super) fn piece_put(
        &mut self,
        at: usize,
        to: Option<usize>,
        outcome: Outcome,
        now_ms: u64,
    ) {
        match outcome {
            Outcome::Sent => {
                let put_to = |of: usize| to.is_none_or(|to| to == of);
                for (of, slot) in self.receivers.iter_mut().enumerate() {
                    if let Some(receiver) = slot.as_mut().filter(|r| put_to(of) && r.message == at)
                    {
                        receiver.put(outcome, now_ms);
                    }
                }
            }
            Outcome::Later | Outcome::Unreachable => self.piece_unsent(at, to, outcome, now_ms),
        }
        // The same piece is put again.
        if outcome == Outcome::Later {
            return;
        }
        match self.messages.held_mut(at) {
            Some(message) if message.sending.state() == SendingState::Moving => {
                message.cursor = to.map_or(usize::MAX, |of| of + 1);
            }
            _ => return,
        }
        self.turn = at.wrapping_add(1);
        if to.is_none() || self.next_receiver(at).is_none() {
            self.end_round(at);
        }
        // Of a piece the session took, no receiver comes to anything else.
        if outcome == Outcome::Unreachable {
            self.review(at);
        }
    }

    /// The session did not take the next piece of the message at `at`, for `to` or for the key's
    /// subscribers: it is put to each again, or no link reaches it.
    // Out of line: the session takes every piece but for a link that is full or gone.
    #[inline(never)]
    fn piece_unsent(&mut self, at: usize, to: Option<usize>, outcome: Outcome, now_ms: u64) {
        for of in 0..self.receivers.len() {
            if !(to.is_none_or(|to| to == of) && self.is_of(of, at)) {
                continue;
            }
            if let Some(receiver) = self.receivers.held_mut(of).filter(|r| r.takes_pieces()) {
                receiver.put(outcome, now_ms);
            }
            if outcome == Outcome::Unreachable {
                self.drive(of, PeerEvent::PeerGone);
            }
        }
    }

    /// Every receiver of the message at `at` that takes pieces has had the one at its offset: the
    /// next starts a round of its own, or the pieces are all sent.
    #[inline]
    fn end_round(&mut self, at: usize) {
        let Some(message) = self.messages.held_mut(at) else {
            return;
        };
        message.cursor = 0;
        message.offset = message.offset.saturating_add(message.piece.get());
        if message.offset >= message.whole.len() {
            message.offset = message.whole.len();
            self.pieces_sent(at);
        } else if message.links.any() {
            self.address(at);
        }
    }

    /// Every receiver of the message at `at` has had its last piece.
    #[inline(never)]
    fn pieces_sent(&mut self, at: usize) {
        let Some(message) = self.messages.held_mut(at) else {
            return;
        };
        let asked = message.sending.drive(SendingEvent::PiecesSent);
        if asked.has(Sending::BEGIN_RELEASE) {
            self.begin_release(at);
        }
        self.review(at);
    }

    /// The receiver at `of` has waited long enough for what it waits for, or not.
    pub(super) fn receiver_due(&mut self, of: usize, now_ms: u64) {
        let Some(due) = self.receiver_wakes(of) else {
            return;
        };
        let Some(receiver) = self.receivers.held(of).filter(|_| due <= now_ms) else {
            return;
        };
        let (at, asked) = (receiver.message, receiver.asked);
        let again = |most: u32| asked < most;
        let stalls = receiver.stalls(self.options.stall_ms);
        let event = match receiver.peer.state() {
            _ if stalls.is_some_and(|stalls| stalls <= now_ms) => PeerEvent::PeerStalled,
            PeerState::Offering if again(self.options.offers) => PeerEvent::AnswerLate,
            PeerState::Offering => PeerEvent::AnswerNever,
            PeerState::Releasing if again(self.options.ends) => PeerEvent::EndLate,
            PeerState::Releasing => PeerEvent::EndNever,
            _ => PeerEvent::RetryDue,
        };
        self.drive(of, event);
        self.review(at);
    }

    /// When what the receiver at `of` waits for is over, or it is given up for its puts not being
    /// taken. A busy one waits on while another has taken the message, which then moves without
    /// it, and to the end of that transfer whatever time it named: it is asked in the next one.
    pub(super) fn receiver_wakes(&self, of: usize) -> Option<u64> {
        let receiver = self.receivers.held(of)?;
        let waits = match receiver.peer.state() {
            PeerState::Deferred => true,
            PeerState::Waiting => self
                .receivers_of(receiver.message)
                .any(|(_, r)| r.takes_pieces()),
            _ => false,
        };
        let due = receiver.due.filter(|_| !waits);
        let stalls = receiver.stalls(self.options.stall_ms);
        match (due, stalls) {
            (Some(due), Some(stalls)) => Some(due.min(stalls)),
            (due, stalls) => due.or(stalls),
        }
    }

    /// The message `message` is of, which this node sends.
    fn sent_as(&self, message: &Message<'_>) -> Option<usize> {
        let is = |m: &MessageSlot<'_>| m.numbers.same_transfer(&message.numbers);
        self.messages
            .iter()
            .position(|slot| slot.as_ref().is_some_and(is))
    }

    /// No link reaches `node` any more: every receiver there of a message being sent is gone, and
    /// the words kept for it are said to no one.
    /// `false` when none was.
    pub(super) fn receivers_gone(&mut self, node: Node) -> bool {
        let mut any = false;
        for at in 0..self.last_words.len() {
            if self
                .last_words
                .held(at)
                .is_some_and(|word| word.node == Some(node))
            {
                self.forget_last_word(at);
                if self.written == Some(Owed::Last(at)) {
                    self.written = None;
                }
            }
        }
        for of in 0..self.receivers.len() {
            let Some(receiver) = self.receivers.held(of) else {
                continue;
            };
            if receiver.node != Some(node) || receiver.peer.is_over() {
                continue;
            }
            let at = receiver.message;
            self.drive(of, PeerEvent::PeerGone);
            self.review(at);
            any = true;
        }
        any
    }

    /// The receiver of the message at `at` known by `number`, or its only one.
    fn receiver_called(&self, at: usize, number: Option<u64>) -> Option<usize> {
        let mut called = None;
        for (of, receiver) in self.receivers_of(at) {
            // No two receivers of a message have one number.
            if number.is_none_or(|number| number == receiver.number) && called.replace(of).is_some()
            {
                return None;
            }
        }
        called
    }

    /// A receiver answers an offer or an end, or gives a transfer up. `false` when the message is
    /// of no receiver of a transfer this node sends.
    pub(super) fn receiver_says(&mut self, heard: &Heard<'_>) -> bool {
        let message = &heard.message;
        let by = said_by(message);
        let sent = self.sent_as(message);
        let of = sent.and_then(|at| self.receiver_called(at, by));
        let mut receiver = of.and_then(|of| Some((of, self.receivers.held_mut(of)?)));
        if let Some((_, receiver)) = &mut receiver {
            if receiver.is_another_s(heard.from) {
                self.other_answers = self.other_answers.saturating_add(1);
                return true;
            }
            if receiver.learns && message.class == Class::Answer && !receiver.peer.is_over() {
                receiver.node = receiver.node.or(heard.from);
            }
        }
        let result = message.role(Role::Result);
        let named = result.and_then(|value| self.plan.result_of(value));
        let said = Answered::by(message.class, result.is_some(), named);
        let accepted = said == Some(Answered::Accepted);
        let state = receiver.as_ref().map(|(_, receiver)| receiver.peer.state());
        // It took a transfer that has moved on without it.
        if message.class == Class::Answer && state.is_none_or(has_moved_on) {
            let node = heard
                .from
                .or(receiver.and_then(|(_, receiver)| receiver.node));
            if accepted && (sent.is_some() || message.role(Role::Sender).is_some()) {
                self.turn_away(message, node, sent.is_some());
            }
            return true;
        }
        let Some((of, receiver)) = receiver else {
            return false;
        };
        let (at, number) = (receiver.message, receiver.number);
        let node = heard.from.or(receiver.node);
        let event = match (message.class, receiver.peer.state()) {
            (Class::Answer, PeerState::Offering) => {
                receiver.result = result;
                receiver.answer = named;
                if accepted && receiver.learns && receiver.node.is_none() {
                    // Its caller could not say which node it is, so nothing can be put to it.
                    PeerEvent::PeerGone
                } else if accepted {
                    receiver.piece = message.role(Role::PieceBytes).filter(|bytes| *bytes != 0);
                    PeerEvent::AnswerAccepted
                } else if said == Some(Answered::Busy) && receiver.busy < self.options.busy_retries
                {
                    receiver.busy += 1;
                    PeerEvent::AnswerBusy
                } else {
                    PeerEvent::PeerRefused
                }
            }
            (Class::EndAnswer, PeerState::Releasing) => {
                receiver.result = result.or(receiver.result);
                match accepted {
                    true => PeerEvent::EndConfirmed,
                    false => PeerEvent::PeerRefused,
                }
            }
            (Class::Abort, _) => {
                if !receiver.peer.is_over() {
                    receiver.result = message.role(Role::Reason).or(receiver.result);
                }
                PeerEvent::PeerAborted
            }
            _ => return true,
        };
        self.drive(of, event);
        if event == PeerEvent::AnswerBusy {
            let options = &self.options;
            let wait = message.role(Role::RetryMs).unwrap_or(0);
            let wait = wait.min(options.retry_max_ms).max(options.retry_min_ms);
            if let Some(receiver) = self.receivers.held_mut(of) {
                receiver.due = Some(heard.now_ms.saturating_add(wait));
            }
        }
        if event == PeerEvent::PeerAborted {
            let says = Says::Accepted;
            self.say_as_sender(message, Class::AbortAnswer, number, node, says);
        }
        self.review(at);
        true
    }

    /// Tell a receiver that took a transfer which no longer awaits it that it is given up, unless
    /// the transfer is `live` and saying so would be heard by the ones that are in it.
    fn turn_away(&mut self, message: &Message<'_>, node: Option<Node>, live: bool) {
        if live && !self.names_receiver(Class::Abort) {
            return;
        }
        let receiver = message.role(Role::Receiver).unwrap_or(0);
        self.say_as_sender(message, Class::Abort, receiver, node, Says::Nothing);
    }

    /// Say `class` to `receiver`, at `node`, about the transfer `message` is of, and what the node
    /// that sends it `says` of it.
    // Out of line, as `say_to` is.
    #[inline(never)]
    fn say_as_sender(
        &mut self,
        message: &Message<'_>,
        class: Class,
        receiver: u64,
        node: Option<Node>,
        says: Says,
    ) {
        let mut numbers = message.numbers.of_transfer();
        numbers.set(Role::Sender, self.options.me);
        numbers.set(Role::Receiver, receiver);
        numbers.set(Role::Initiator, given_up_by(message, receiver));
        self.reply(class, node, numbers, says);
    }

    /// A receiver gives up a transfer this node does not send to it, or sends it no more: there
    /// is nothing to give up, so it is answered as done.
    pub(super) fn aborted_unknown(&mut self, heard: &Heard<'_>) {
        let message = &heard.message;
        let by = said_by(message).unwrap_or(0);
        self.say_as_sender(message, Class::AbortAnswer, by, heard.from, Says::Accepted);
    }

    /// What came of a message sent, that the program was not told.
    #[inline]
    /// Whether [`Self::message_event`] has something to tell.
    pub(super) fn tells_of_messages(&self) -> bool {
        let ended = |slot: &Option<ReceiverSlot>| {
            slot.as_ref().is_some_and(|r| !r.told && r.peer.is_over())
        };
        let over = |slot: &Option<MessageSlot<'_>>| {
            slot.as_ref()
                .is_some_and(|m| m.sending.state() == SendingState::Over)
        };
        self.receivers.iter().any(ended) || self.messages.iter().any(over)
    }

    pub(super) fn message_event(&mut self) -> Option<Event> {
        let ended = |slot: &Option<ReceiverSlot>| {
            slot.as_ref().is_some_and(|r| !r.told && r.peer.is_over())
        };
        if let Some(of) = self.receivers.iter().position(ended) {
            return self.receiver_event(of);
        }
        let over = |slot: &Option<MessageSlot<'_>>| {
            slot.as_ref()
                .is_some_and(|m| m.sending.state() == SendingState::Over)
        };
        match self.messages.iter().any(over) {
            true => self.over_event(),
            false => None,
        }
    }

    /// How the receiver at `of`, which has come to its end, came out.
    #[inline(never)]
    fn receiver_event(&mut self, of: usize) -> Option<Event> {
        let confirms = self.plan.class(Class::EndAnswer).is_some();
        let slot = self.receivers.held_mut(of)?;
        let message = self.messages.held(slot.message)?;
        let end = match End::of(slot.peer.state())? {
            // Nothing the protocol says tells which of the receivers is at the node that was lost.
            End::Sent | End::Unconfirmed if !confirms && message.links.may_have_lost(slot) => {
                End::Stalled
            }
            End::Unconfirmed if !confirms => End::Sent,
            end => end,
        };
        let message = message.handle;
        slot.told = true;
        Some(Event::ReceiverEnded {
            message,
            receiver: slot.number,
            end,
            result: slot.result,
            answer: slot.answer,
        })
    }

    /// The first message that is over, and of whose receivers none is owed a last word.
    #[inline(never)]
    fn over_event(&mut self) -> Option<Event> {
        let at = (0..self.messages.len()).find(|at| {
            let message = self.messages.held(*at);
            message.is_some_and(|m| m.sending.state() == SendingState::Over)
                && self
                    .receivers_of(*at)
                    .all(|(_, r)| r.owed_class().is_none())
        })?;
        let message = self.messages.held(at)?.handle;
        self.forget(at);
        Some(Event::Over { message })
    }
}
