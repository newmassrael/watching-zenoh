// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The nodes the pieces put to a key reach, link by link.
//!
//! A put to the key goes on every link, and one link may have no room for it while the others take
//! it. The node at that link is put the piece again, alone, and the next piece waits for it. One
//! given up for it is put nothing more of the message, as a receiver that is told no place of a
//! piece would hand on the rest as the whole.

use super::{Class, Duties, Slots};
use super::{Endpoint, MessageSlot, Node, Outcome, Owed, PeerEvent, ReceiverSlot, SendingState};
use crate::transfer_plan::PieceOrder;

/// How a node stands to the pieces of a message put to the key.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Stand {
    /// It has every piece put so far.
    #[default]
    Served,
    /// The report being read has not named it yet.
    Unsaid,
    /// The piece the message is at is to be put to it alone.
    Owed,
    /// It missed a piece for good, and is put nothing more of the message.
    Lost,
}

/// A node a piece put to the key reached, or had no room to.
#[derive(Debug, Default)]
pub struct ListenerSlot {
    node: Node,
    /// Since when no put to it was taken, where `held`.
    since: u64,
    held: bool,
    /// Whether its last put was not taken, so nothing is put to it until the next poll.
    waits: bool,
    stand: Stand,
}

/// What the links the pieces of a message were put on came to.
#[derive(Debug, Clone, Copy, Default)]
pub(in super::super) struct Links {
    /// How many nodes are told apart.
    named: usize,
    /// Whether the session puts to one node.
    addresses: bool,
    /// Whether a link no node is named of took a piece.
    unnamed: bool,
    /// Whether one missed a piece for good.
    lost: bool,
    /// Whether one was given up for having no room.
    stalled: bool,
    /// Whether one that was lost is at none of the nodes the program named its receivers by.
    unknown: bool,
}

impl Links {
    /// Whether a node was told apart.
    pub(super) fn any(&self) -> bool {
        self.named != 0
    }

    /// Whether a receiver whose node is not known may be the one that was lost.
    pub(super) fn may_have_lost(&self, receiver: &ReceiverSlot) -> bool {
        self.unknown && receiver.node.is_none()
    }

    /// What a link no node is named of came to: it cannot be put to alone.
    fn unnamed_came_to(&mut self, outcome: Outcome, first: bool) {
        match outcome {
            Outcome::Sent => self.unnamed = true,
            // A link that was gone before the message began misses none of it.
            Outcome::Unreachable if first => {}
            Outcome::Later | Outcome::Unreachable => {
                self.lost = true;
                self.stalled = true;
                self.unknown = true;
            }
        }
    }
}

/// Whom the piece a message is at is put to.
pub(super) enum Rest {
    /// The key.
    Key,
    /// The node of this listener alone.
    Listener(usize),
    /// None until the next poll.
    Waits,
}

impl Endpoint<'_, '_> {
    /// [`Self::settle`] of a put to the key, with what each of its links came to: the node at its
    /// far end where one is named, and what came of the put on it. A piece some of the links took is
    /// put again to the nodes of the others alone, where the session `addresses` one node; one that
    /// takes none for `stall_ms` is given up. Where it does not, they are given up at once.
    #[inline(never)]
    pub fn settle_links(
        &mut self,
        outcome: Outcome,
        addresses: bool,
        links: &mut dyn Iterator<Item = (Option<Node>, Outcome)>,
        now_ms: u64,
    ) {
        let at = match self.written {
            Some(Owed::Piece(at, None)) if outcome == Outcome::Sent => at,
            _ => return self.settle(outcome, now_ms),
        };
        self.tell_time(now_ms);
        self.written = None;
        self.hear_links(at, addresses, links, now_ms);
        if self.owes_listener(at) {
            self.turn = at.wrapping_add(1);
            for slot in self.receivers.iter_mut().flatten() {
                if slot.message == at {
                    slot.put(Outcome::Sent, now_ms);
                }
            }
        } else {
            self.piece_put(at, None, Outcome::Sent, now_ms);
        }
    }

    fn listener_share(&self) -> usize {
        let each = self.listeners.len().checked_div(self.messages.len());
        each.unwrap_or(0)
    }

    /// The slots of the listeners of the message at `at`: an even share.
    fn listeners_at(&mut self, at: usize) -> &mut [ListenerSlot] {
        let each = self.listener_share();
        let from = at.saturating_mul(each);
        let to = from.saturating_add(each);
        self.listeners.get_mut(from..to).unwrap_or_default()
    }

    /// The listeners of the message at `at`, to change.
    fn listeners_mut(&mut self, at: usize) -> &mut [ListenerSlot] {
        let named = self.messages.held(at).map_or(0, |m| m.links.named);
        self.listeners_at(at).get_mut(..named).unwrap_or_default()
    }

    /// The listeners of the message at `at`.
    fn listeners(&self, at: usize) -> &[ListenerSlot] {
        let named = self.messages.held(at).map_or(0, |m| m.links.named);
        let from = at.saturating_mul(self.listener_share());
        let to = from.saturating_add(named);
        self.listeners.get(from..to).unwrap_or_default()
    }

    fn owes_listener(&self, at: usize) -> bool {
        self.listeners(at).iter().any(|l| l.stand == Stand::Owed)
    }

    /// Take what the `links` of the key's put of the piece the message at `at` is at came to.
    fn hear_links(
        &mut self,
        at: usize,
        addresses: bool,
        links: &mut dyn Iterator<Item = (Option<Node>, Outcome)>,
        now_ms: u64,
    ) {
        let arrives = self.plan.order == PieceOrder::Arrival;
        let Some(message) = self.messages.held(at) else {
            return;
        };
        let first = message.offset == 0;
        let mut heard = match first {
            true => Links::default(),
            false => message.links,
        };
        heard.addresses = addresses;
        let slots = self.listeners_at(at);
        for slot in slots.iter_mut().take(heard.named) {
            if slot.stand == Stand::Served {
                slot.stand = Stand::Unsaid;
            }
        }
        for (node, outcome) in links {
            let Some(node) = node else {
                heard.unnamed_came_to(outcome, first);
                continue;
            };
            let stand = match outcome {
                Outcome::Sent => Stand::Served,
                Outcome::Later => Stand::Owed,
                Outcome::Unreachable => Stand::Unsaid,
            };
            let owed = stand == Stand::Owed;
            let mut known = slots.iter_mut().take(heard.named);
            if let Some(slot) = known.find(|slot| slot.node == node) {
                // Of two links to one node, one that took the piece is enough.
                let better = match slot.stand {
                    Stand::Unsaid => stand != Stand::Unsaid,
                    Stand::Owed => stand == Stand::Served,
                    Stand::Served | Stand::Lost => false,
                };
                if better {
                    (slot.stand, slot.held, slot.waits) = (stand, owed, owed);
                    slot.since = now_ms;
                }
                continue;
            }
            // One that came after the first piece lacks what went before. Where a piece says its
            // place the node finds that out itself.
            if stand == Stand::Unsaid || !(first || arrives) {
                continue;
            }
            let Some(slot) = slots.get_mut(heard.named) else {
                heard.unnamed_came_to(outcome, first);
                continue;
            };
            *slot = ListenerSlot {
                node,
                since: now_ms,
                held: owed,
                waits: owed,
                stand: if first { stand } else { Stand::Lost },
            };
            heard.named += 1;
            heard.lost |= !first;
        }
        if let Some(message) = self.messages.held_mut(at) {
            message.links = heard;
        }
        for listener in 0..heard.named {
            match self.listeners(at).get(listener).map(|l| l.stand) {
                Some(Stand::Unsaid) => self.lose(at, listener, PeerEvent::PeerGone),
                Some(Stand::Owed) if !addresses => {
                    self.lose(at, listener, PeerEvent::PeerStalled);
                }
                _ => {}
            }
        }
        self.after_loss(at);
    }

    /// The node of `listener` is put nothing more of the message at `at`, and a receiver the
    /// program said is there comes to its end.
    fn lose(&mut self, at: usize, listener: usize, event: PeerEvent) {
        let Some(slot) = self.listeners_mut(at).get_mut(listener) else {
            return;
        };
        slot.stand = Stand::Lost;
        let node = slot.node;
        if self.written == Some(Owed::Rest(at, listener)) {
            self.written = None;
        }
        let mut known = false;
        for of in 0..self.receivers.len() {
            let there = |r: &&ReceiverSlot| r.message == at && r.node == Some(node);
            let Some(receiver) = self.receivers.held(of).filter(there) else {
                continue;
            };
            known = true;
            if receiver.takes_pieces() {
                self.give_up(of, event);
            }
        }
        if let Some(message) = self.messages.held_mut(at) {
            message.links.lost = true;
            message.links.stalled |= event == PeerEvent::PeerStalled;
            message.links.unknown |= !known;
        }
    }

    /// The receiver at `of` comes to its end by `event`, while others may still be put pieces to:
    /// a word on the end that names none would end theirs too, and is not said.
    fn give_up(&mut self, of: usize, event: PeerEvent) {
        self.drive(of, event);
        let Some(at) = self.receivers.held(of).map(|r| r.message) else {
            return;
        };
        let heard_by_all = !self.names_receiver(Class::Abort)
            && self.receivers_of(at).any(|(_, r)| r.takes_pieces());
        if heard_by_all {
            if let Some(receiver) = self.receivers.held_mut(of) {
                receiver.owed = Duties::default();
            }
        }
    }

    /// Bring the message at `at` to where the loss of a node leaves it: over where no node is left
    /// that can be put to without one that was lost hearing a piece it would take for its next.
    fn after_loss(&mut self, at: usize) {
        let arrives = self.plan.order == PieceOrder::Arrival;
        let live = self.listeners(at).iter().any(|l| l.stand != Stand::Lost);
        let Some(message) = self.messages.held_mut(at).filter(|m| m.links.lost) else {
            return;
        };
        let links = &mut message.links;
        // A link no node is named of is put to by the key alone, which the ones lost hear.
        links.unknown |= arrives && links.unnamed;
        let goes_on = match arrives {
            true => live && links.addresses,
            false => live || links.unnamed,
        };
        let event = match live || links.stalled {
            true => PeerEvent::PeerStalled,
            false => PeerEvent::PeerGone,
        };
        if !goes_on {
            for of in 0..self.receivers.len() {
                let takes = |r: &&ReceiverSlot| r.message == at && r.takes_pieces();
                if self.receivers.held(of).filter(takes).is_some() {
                    self.give_up(of, event);
                }
            }
        }
        self.review(at);
    }

    /// The message at `at` is at its next piece: it is owed to each listener alone where the key
    /// would hand it to one it is not for. That is one that was lost, or, for a last piece that says
    /// no place, one that came since the last put.
    pub(super) fn address(&mut self, at: usize) {
        let arrives = self.plan.order == PieceOrder::Arrival;
        let moving = |m: &&MessageSlot<'_>| m.sending.state() == SendingState::Moving;
        let Some(message) = self.messages.held(at).filter(moving) else {
            return;
        };
        let links = message.links;
        let last = message.whole.len().saturating_sub(message.offset) <= message.piece.get();
        let alone = match arrives {
            true => links.lost || (last && !links.unnamed),
            false => links.lost && !links.unnamed,
        };
        if !(alone && links.addresses && message.offset != 0) {
            return;
        }
        for listener in self.listeners_mut(at) {
            if listener.stand == Stand::Served {
                listener.stand = Stand::Owed;
                listener.held = false;
                listener.waits = false;
            }
        }
    }

    /// Whom the piece the message at `at` is at is put to.
    #[inline]
    pub(super) fn rest_of(&self, at: usize) -> Rest {
        let mut waits = false;
        for (listener, slot) in self.listeners(at).iter().enumerate() {
            if slot.stand == Stand::Owed {
                if !slot.waits {
                    return Rest::Listener(listener);
                }
                waits = true;
            }
        }
        match waits {
            true => Rest::Waits,
            false => Rest::Key,
        }
    }

    /// The node of `listener` of the message at `at`.
    pub(in super::super) fn listener_node(&self, at: usize, listener: usize) -> Option<Node> {
        self.listeners(at).get(listener).map(|slot| slot.node)
    }

    /// The piece the message at `at` is at was put to `listener` alone.
    #[inline(never)]
    pub(in super::super) fn rest_put(
        &mut self,
        at: usize,
        listener: usize,
        outcome: Outcome,
        now_ms: u64,
    ) {
        self.turn = at.wrapping_add(1);
        let stall_ms = self.options.stall_ms;
        let Some(slot) = self.listeners_mut(at).get_mut(listener) else {
            return;
        };
        match outcome {
            Outcome::Sent => {
                slot.stand = Stand::Served;
                slot.held = false;
            }
            // Given up only on a put refused once its time is over: a put that waits for room may
            // use the whole of it up by itself.
            Outcome::Later if slot.held && slot.since.saturating_add(stall_ms) <= now_ms => {
                self.lose(at, listener, PeerEvent::PeerStalled);
                self.after_loss(at);
            }
            Outcome::Later => {
                if !slot.held {
                    slot.held = true;
                    slot.since = now_ms;
                }
                slot.waits = true;
                return;
            }
            Outcome::Unreachable => {
                self.lose(at, listener, PeerEvent::PeerGone);
                self.after_loss(at);
            }
        }
        self.served(at);
    }

    /// The message at `at` goes on to its next piece once no listener is owed this one.
    fn served(&mut self, at: usize) {
        let moving = |m: &&MessageSlot<'_>| m.sending.state() == SendingState::Moving;
        if self.messages.held(at).filter(moving).is_some() && !self.owes_listener(at) {
            self.end_round(at);
        }
    }

    /// Every listener may be put to again.
    pub(in super::super) fn listeners_again(&mut self) {
        for slot in self.listeners.iter_mut() {
            slot.waits = false;
        }
    }

    /// When the first listener held is given up, unless a put to it is taken.
    pub(in super::super) fn listeners_wake(&self) -> Option<u64> {
        let moving = |m: &MessageSlot<'_>| m.sending.state() == SendingState::Moving;
        let of_moving = (0..self.messages.len())
            .filter(|at| self.messages.held(*at).is_some_and(moving))
            .flat_map(|at| self.listeners(at));
        of_moving
            .filter(|slot| slot.stand == Stand::Owed && slot.held)
            .map(|slot| slot.since.saturating_add(self.options.stall_ms))
            .min()
    }

    /// No link reaches `node` any more: it misses what is put from here on, whether or not a link
    /// comes up again before the next piece. `false` when no message was moving to it.
    pub(in super::super) fn listeners_gone(&mut self, node: Node) -> bool {
        let mut any = false;
        for at in 0..self.messages.len() {
            let moving = |m: &&MessageSlot<'_>| m.sending.state() == SendingState::Moving;
            if self.messages.held(at).filter(moving).is_none() {
                continue;
            }
            let there = |slot: &ListenerSlot| slot.node == node && slot.stand != Stand::Lost;
            let Some(listener) = self.listeners(at).iter().position(there) else {
                continue;
            };
            any = true;
            let owed = self.owes_listener(at);
            self.lose(at, listener, PeerEvent::PeerGone);
            self.after_loss(at);
            if owed {
                self.served(at);
            } else if self.written != Some(Owed::Piece(at, None)) {
                self.address(at);
            }
        }
        any
    }
}
