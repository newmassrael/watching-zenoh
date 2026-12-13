// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The messages an endpoint sends: each with its receivers, and what is said to each.

use core::num::NonZeroUsize;

use wz_session_core::duty_outbox::Duties;
use wz_session_core::transfer_procedure::{
    Peer, PeerEvent, PeerState, Sending, SendingEvent, SendingState,
};

use super::{End, Endpoint, Event, Node, Outcome, Owed, Receiver, SendRefused, Slots, Written};
use crate::transfer_message::{
    self, Answered, Class, IdCount, Message, Numbers, OfferResult, PieceSize, Role, To,
};

/// A message being sent.
pub struct MessageSlot<'w> {
    handle: u32,
    whole: &'w [u8],
    target: u64,
    /// The key of the instance of the message it is.
    key: Option<u64>,
    /// The id of the transfer it is in.
    id: u64,
    /// The reason its receivers are told when it is given up.
    reason: u64,
    sending: Sending,
    /// How many bytes a piece has in this transfer.
    piece: NonZeroUsize,
    /// Where the next piece starts.
    offset: usize,
    /// The first receiver the next piece has not been put to.
    cursor: usize,
}

/// One receiver of a message being sent.
pub struct ReceiverSlot {
    /// The message, by its place.
    message: usize,
    number: u64,
    node: Node,
    peer: Peer,
    /// What its machine asked for and is not done.
    owed: Duties,
    /// When what it waits for is over.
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

impl ReceiverSlot {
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

/// What the pieces of a message come to.
enum Next {
    /// One is put, to this receiver or to the key's subscribers.
    Piece(Option<usize>),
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
        let free = self.receivers.iter().filter(|slot| slot.is_none()).count();
        // With no id, two transfers are told apart by what every message states of them.
        let plan = &self.plan;
        let apart = |m: &MessageSlot<'_>| {
            (plan.tells_apart(Role::Target) && m.target != target)
                || (plan.tells_apart(Role::Key) && m.key != key)
        };
        let alone = plan.id_count.is_none() && self.messages.iter().flatten().any(|m| !apart(m));
        let empty = self.messages.iter().position(Option::is_none);
        let Some(at) = empty.filter(|_| free >= to.len() && !alone) else {
            return Err(SendRefused::NoRoom);
        };
        let (sending, _) = Sending::new();
        let handle = self.handle;
        let id = self.next_id();
        let Some(slot) = self.messages.get_mut(at) else {
            return Err(SendRefused::NoRoom);
        };
        *slot = Some(MessageSlot {
            handle,
            whole,
            target,
            key,
            id,
            reason: 0,
            sending,
            piece: self.piece_bytes,
            offset: 0,
            cursor: 0,
        });
        let mut empty = self.receivers.iter_mut().filter(|slot| slot.is_none());
        for (one, slot) in to.iter().zip(&mut empty) {
            let (peer, owed) = Peer::new();
            *slot = Some(ReceiverSlot {
                message: at,
                number: one.number,
                node: one.node,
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
                waits: false,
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
            message.reason = reason;
        }
        self.cancel_at(at);
        true
    }

    /// Give up the message at `at`.
    pub(super) fn cancel_at(&mut self, at: usize) {
        for of in 0..self.receivers.len() {
            if self.is_of(of, at) {
                self.drive(of, PeerEvent::MessageCancelled);
            }
        }
        self.review(at);
    }

    /// Whether every number of the message at `at` fits its place, the last piece's among them.
    fn is_writable(&mut self, at: usize) -> bool {
        let Some(message) = self.messages.held_mut(at) else {
            return false;
        };
        let last = message.whole.len().saturating_sub(1) / message.piece;
        message.offset = last.saturating_mul(message.piece.get());
        let mut of_message = (0..self.receivers.len()).filter(|of| self.is_of(*of, at));
        let fits = of_message.all(|of| {
            [Class::Offer, Class::End, Class::Piece]
                .iter()
                .all(|class| {
                    let mut numbers = Numbers::NONE;
                    let said = match class {
                        Class::Piece => self.say_piece(at, Some(of), &mut numbers).is_some(),
                        _ => self.say(of, *class, &mut numbers).is_some(),
                    };
                    self.plan.class(*class).is_none()
                        || (said && transfer_message::fits(&self.plan, *class, &numbers))
                })
        });
        if let Some(message) = self.messages.held_mut(at) {
            message.offset = 0;
        }
        fits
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
        if matches!(self.written, Some(Owed::Piece(of, _)) if of == at) {
            self.written = None;
        }
    }

    /// Tell the machine of the receiver at `of` that `event` happened.
    #[inline(never)]
    fn drive(&mut self, of: usize, event: PeerEvent) {
        let Some(receiver) = self.receivers.held_mut(of) else {
            return;
        };
        let before = receiver.peer.state();
        let asked = receiver.peer.drive(event);
        let moved = receiver.peer.state() != before;
        if moved || !asked.is_empty() {
            receiver.owed = asked;
            receiver.due = None;
        }
        if moved {
            receiver.asked = 0;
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
            message.id = id;
        }
        self.offer(at);
    }

    /// Offer the transfer the message at `at` is in to the receivers that are to have it.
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
        for _ in 0..self.messages.len() {
            let id = rest | ((self.count & ones) << lsb);
            self.count = self.count.wrapping_add(1);
            if !self.messages.iter().flatten().any(|m| m.id == id) {
                return id;
            }
        }
        rest | ((self.count & ones) << lsb)
    }

    /// Start the pieces of the message at `at`, for the receivers that took it.
    fn begin_pieces(&mut self, at: usize) {
        for of in 0..self.receivers.len() {
            if self.is_of(of, at) {
                self.drive(of, PeerEvent::TransferMoving);
            }
        }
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
        }
    }

    /// Ask the receivers the message at `at` went to for its end.
    fn begin_release(&mut self, at: usize) {
        let event = match self.plan.class(Class::End) {
            Some(_) => PeerEvent::ReleaseDue,
            None => PeerEvent::ReleaseNone,
        };
        for of in 0..self.receivers.len() {
            if self.is_of(of, at) {
                self.drive(of, event);
            }
        }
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
            (false, _) => Next::Piece(None),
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

    /// Let `numbers` say of `message` what every message about it says.
    #[inline]
    fn say_message(&self, message: &MessageSlot<'_>, numbers: &mut Numbers) {
        numbers.set(Role::Id, message.id);
        numbers.set(Role::Sender, self.options.me);
        numbers.set(Role::Target, message.target);
        numbers.set(Role::Key, message.key.unwrap_or(0));
        numbers.set(Role::Version, self.plan.version.unwrap_or(0));
        numbers.set(Role::Total, message.whole.len() as u64);
    }

    /// Let `numbers` say what a message of `class` to the receiver at `of` says, and answer its
    /// node.
    fn say(&self, of: usize, class: Class, numbers: &mut Numbers) -> Option<Node> {
        let receiver = self.receivers.held(of)?;
        let message = self.messages.held(receiver.message)?;
        let moved = match class {
            Class::End => message.whole.len(),
            _ => message.offset,
        };
        self.say_message(message, numbers);
        numbers.set(Role::Receiver, receiver.number);
        numbers.set(Role::PieceBytes, self.piece_bytes.get() as u64);
        numbers.set(Role::LeaseMs, self.options.lease_ms);
        numbers.set(Role::Moved, moved as u64);
        numbers.set(Role::Initiator, self.options.me);
        numbers.set(Role::Reason, message.reason);
        Some(receiver.node)
    }

    /// Write the message of `class` to the receiver at `of`.
    #[inline(never)]
    pub(super) fn write_said(&self, of: usize, class: Class, out: &mut [u8]) -> Option<Written> {
        let mut numbers = Numbers::NONE;
        let node = self.say(of, class, &mut numbers)?;
        let len = transfer_message::write(&self.plan, class, &numbers, out)?;
        Some((class, Some(node), len))
    }

    /// Let `numbers` say what the next piece of the message at `at` says, and answer its chunk and
    /// the node it is put to, where it is one.
    // The numbers are the caller's: handed back by value, every piece paid for moving them twice.
    #[inline]
    fn say_piece(
        &self,
        at: usize,
        to: Option<usize>,
        numbers: &mut Numbers,
    ) -> Option<(&'w [u8], Option<Node>)> {
        let message = self.messages.held(at)?;
        let receiver = to.and_then(|of| self.receivers.held(of));
        let rest = message.whole.get(message.offset..)?;
        let chunk = rest.get(..message.piece.get()).unwrap_or(rest);
        self.say_message(message, numbers);
        // A piece for every receiver names none.
        numbers.set(Role::Receiver, receiver.map_or(0, |r| r.number));
        numbers.set(Role::Index, (message.offset / message.piece) as u64);
        numbers.set(Role::Offset, message.offset as u64);
        numbers.set(Role::Last, u64::from(chunk.len() == rest.len()));
        numbers.set(Role::ChunkBytes, chunk.len() as u64);
        Some((chunk, receiver.map(|r| r.node)))
    }

    /// Write the next piece of the message at `at`.
    #[inline]
    pub(super) fn write_piece(
        &self,
        at: usize,
        to: Option<usize>,
        out: &mut [u8],
    ) -> Option<Written> {
        let mut numbers = Numbers::NONE;
        let (chunk, node) = self.say_piece(at, to, &mut numbers)?;
        let header = transfer_message::write(&self.plan, Class::Piece, &numbers, out)?;
        let end = header.checked_add(chunk.len())?;
        out.get_mut(header..end)?.copy_from_slice(chunk);
        Some((Class::Piece, node, end))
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
                // A receiver come to its end is told so once: its last word is not put again.
                if receiver.peer.is_over() {
                    receiver.owed = Duties::default();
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
        for of in 0..self.receivers.len() {
            let put_to = to.is_none_or(|to| to == of) && self.is_of(of, at);
            if !put_to {
                continue;
            }
            if let Some(receiver) = self.receivers.held_mut(of).filter(|r| r.takes_pieces()) {
                receiver.put(outcome, now_ms);
            }
            if outcome == Outcome::Unreachable {
                self.drive(of, PeerEvent::PeerGone);
            }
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
    /// it.
    pub(super) fn receiver_wakes(&self, of: usize) -> Option<u64> {
        let receiver = self.receivers.held(of)?;
        let waits = receiver.peer.state() == PeerState::Waiting
            && self
                .receivers_of(receiver.message)
                .any(|(_, r)| r.takes_pieces());
        let due = receiver.due.filter(|_| !waits);
        let stalls = receiver.stalls(self.options.stall_ms);
        match (due, stalls) {
            (Some(due), Some(stalls)) => Some(due.min(stalls)),
            (due, stalls) => due.or(stalls),
        }
    }

    /// The message `message` is of, which this node sends.
    fn sent_as(&self, message: &Message<'_>) -> Option<usize> {
        let id = message.role(Role::Id);
        let target = message.role(Role::Target);
        let key = message.role(Role::Key);
        let is = |m: &MessageSlot<'_>| {
            id.is_none_or(|id| m.id == id)
                && target.is_none_or(|target| m.target == target)
                && key.is_none_or(|key| m.key == Some(key))
        };
        self.messages
            .iter()
            .position(|slot| slot.as_ref().is_some_and(is))
    }

    /// No link reaches `node` any more: every receiver there of a message being sent is gone.
    /// `false` when none was.
    pub(super) fn receivers_gone(&mut self, node: Node) -> bool {
        let mut any = false;
        for of in 0..self.receivers.len() {
            let Some(receiver) = self.receivers.held(of) else {
                continue;
            };
            if receiver.node != node || receiver.peer.is_over() {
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
        let mut of = self.receivers_of(at).map(|(of, r)| (of, r.number));
        match number {
            Some(number) => of.find(|(_, n)| *n == number).map(|(of, _)| of),
            None => match (of.next(), of.next()) {
                (Some((of, _)), None) => Some(of),
                _ => None,
            },
        }
    }

    /// A receiver answers an offer.
    pub(super) fn answered(&mut self, message: &Message<'_>, from: Option<Node>, now_ms: u64) {
        let result = message.role(Role::Result);
        let answer = result.and_then(|value| self.plan.result_of(value));
        let said = self.plan.answered(Class::Answer, result);
        let accepted = said == Some(Answered::Accepted);
        let number = message.role(Role::Receiver);
        let sent = self.sent_as(message);
        let of = sent.and_then(|at| self.receiver_called(at, number));
        let Some(receiver) = of.and_then(|of| self.receivers.held_mut(of)) else {
            // It took a transfer that has moved on without it.
            if accepted && (sent.is_some() || message.role(Role::Sender).is_some()) {
                self.turn_away(message, from, sent.is_some());
            }
            return;
        };
        match receiver.peer.state() {
            PeerState::Offering => {}
            PeerState::Accepted
            | PeerState::Releasing
            | PeerState::Released
            | PeerState::Sent
            | PeerState::Unconfirmed => return,
            _ => {
                let node = from.or(Some(receiver.node));
                if accepted {
                    self.turn_away(message, node, true);
                }
                return;
            }
        }
        receiver.result = result;
        receiver.answer = answer;
        let at = receiver.message;
        let event = if accepted {
            receiver.piece = message.role(Role::PieceBytes).filter(|bytes| *bytes != 0);
            PeerEvent::AnswerAccepted
        } else if said == Some(Answered::Busy) && receiver.busy < self.options.busy_retries {
            receiver.busy += 1;
            PeerEvent::AnswerBusy
        } else {
            PeerEvent::PeerRefused
        };
        let Some(of) = of else {
            return;
        };
        self.drive(of, event);
        if event == PeerEvent::AnswerBusy {
            let options = &self.options;
            let wait = message.role(Role::RetryMs).unwrap_or(0);
            let wait = wait.min(options.retry_max_ms).max(options.retry_min_ms);
            if let Some(receiver) = self.receivers.held_mut(of) {
                receiver.due = Some(now_ms.saturating_add(wait));
            }
        }
        self.review(at);
    }

    /// Tell a receiver that took a transfer which no longer awaits it that it is given up, unless
    /// the transfer is `live` and saying so would be heard by the ones that are in it.
    fn turn_away(&mut self, message: &Message<'_>, node: Option<Node>, live: bool) {
        if live && !self.names_receiver(Class::Abort) {
            return;
        }
        let receiver = message.role(Role::Receiver).unwrap_or(0);
        self.say_as_sender(message, Class::Abort, receiver, node, 0);
    }

    /// Say `class` with `result` to `receiver`, at `node`, about the transfer `message` is of, as
    /// the node that sends it.
    // Out of line, as `say_to` is.
    #[inline(never)]
    fn say_as_sender(
        &mut self,
        message: &Message<'_>,
        class: Class,
        receiver: u64,
        node: Option<Node>,
        result: u64,
    ) {
        let mut numbers = Numbers::NONE;
        for role in [Role::Id, Role::Target, Role::Key] {
            numbers.set(role, message.numbers.or_zero(role));
        }
        numbers.set(Role::Sender, self.options.me);
        numbers.set(Role::Receiver, receiver);
        numbers.set(Role::Result, result);
        self.reply(class, node, numbers);
    }

    /// A receiver gives up a transfer this node does not send to it, or sends it no more: there
    /// is nothing to give up, so it is answered as done.
    pub(super) fn aborted_unknown(&mut self, message: &Message<'_>, from: Option<Node>) {
        let by = message
            .role(Role::Receiver)
            .or(message.role(Role::Initiator));
        let result = self.plan.result(OfferResult::Accepted).unwrap_or(0);
        self.say_as_sender(message, Class::AbortAnswer, by.unwrap_or(0), from, result);
    }

    /// A receiver says whether it has the message.
    pub(super) fn ended(&mut self, message: &Message<'_>) {
        let Some(at) = self.sent_as(message) else {
            return;
        };
        let Some(of) = self.receiver_called(at, message.role(Role::Receiver)) else {
            return;
        };
        let result = message.role(Role::Result);
        let event = match self.plan.answered(Class::EndAnswer, result) {
            Some(Answered::Accepted) => PeerEvent::EndConfirmed,
            _ => PeerEvent::PeerRefused,
        };
        let Some(receiver) = self.receivers.held_mut(of) else {
            return;
        };
        if receiver.peer.state() != PeerState::Releasing {
            return;
        }
        receiver.result = result.or(receiver.result);
        self.drive(of, event);
        self.review(at);
    }

    /// A receiver gives a transfer up. `false` when it is none this node sends.
    pub(super) fn receiver_aborted(&mut self, message: &Message<'_>, from: Option<Node>) -> bool {
        let Some(at) = self.sent_as(message) else {
            return false;
        };
        let by = message
            .role(Role::Receiver)
            .or(message.role(Role::Initiator));
        let Some(of) = self.receiver_called(at, by) else {
            return false;
        };
        let reason = message.role(Role::Reason);
        let Some(receiver) = self.receivers.held_mut(of) else {
            return false;
        };
        let (number, node) = (receiver.number, from.unwrap_or(receiver.node));
        if !receiver.peer.is_over() {
            receiver.result = reason.or(receiver.result);
        }
        self.drive(of, PeerEvent::PeerAborted);
        let result = self.plan.result(OfferResult::Accepted).unwrap_or(0);
        self.say_as_sender(message, Class::AbortAnswer, number, Some(node), result);
        self.review(at);
        true
    }

    /// What came of a message sent, that the program was not told.
    #[inline]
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
        let end = match End::of(slot.peer.state())? {
            End::Unconfirmed if !confirms => End::Sent,
            end => end,
        };
        let message = self.messages.held(slot.message)?.handle;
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
