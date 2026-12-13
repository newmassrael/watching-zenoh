// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! One receiver's PART of a transfer, as a capture hears it.
//!
//! A node that sends a message keeps a machine for each receiver of it
//! ([`Peer`], `sources/session/transfer_peer.scxml`), and that machine says
//! which step follows which and that a receiver comes to one end. A capture
//! raises on it the event each message it sees is to the sender, so what a part
//! came to is where that machine stands and no second statement of the
//! procedure.
//!
//! # What was not seen
//!
//! A message says the steps before it: a receiver that answers the end took the
//! transfer, and one that takes a transfer it was busy for was offered it again.
//! Those steps are taken though this capture did not see them. A time that ran
//! out and a link that went are the sender's own to know, and no part is said to
//! have ended so.

use alloc::vec;
use alloc::vec::Vec;

use wz_session_core::transfer_procedure::{Peer, PeerEvent, PeerState};

use crate::transfer_ledger::Side;
use crate::transfer_protocol::Answered;

/// What a receiver's part of a transfer came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndedAs {
    /// Nothing yet.
    Open,
    /// The receiver was busy and has not been offered the transfer again.
    Busy,
    /// It refused the transfer.
    Refused,
    /// It said at the end that it does not have the message.
    NotReceived,
    /// Either side gave the transfer up with it.
    Aborted,
    /// It said it has the message.
    Released,
    /// The sender said it sent every piece, and the protocol has no word of the
    /// receiver's for that.
    Sent,
}

impl EndedAs {
    /// Every one.
    pub const ALL: [Self; 7] = [
        Self::Open,
        Self::Busy,
        Self::Refused,
        Self::NotReceived,
        Self::Aborted,
        Self::Released,
        Self::Sent,
    ];

    /// The word a machine reads for it.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Busy => "busy",
            Self::Refused => "refused",
            Self::NotReceived => "not_received",
            Self::Aborted => "aborted",
            Self::Released => "released",
            Self::Sent => "sent",
        }
    }
}

/// One receiver's part of a transfer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Part {
    /// The events that take the machine from its start to where it stands, none
    /// of them twice round: the machine is made again from them, so a part is
    /// plain data a reader may copy. No longer than the machine has states.
    heard: Vec<PeerEvent>,
    state: PeerState,
    reopened: u64,
    /// Whether it is refused by its word on the end: the machine, which then has
    /// no more to do with it, does not keep which of its words it was.
    refused_the_end: bool,
}

impl Part {
    /// What it came to.
    pub fn ended_as(&self) -> EndedAs {
        match self.state {
            PeerState::Waiting | PeerState::Deferred => EndedAs::Busy,
            PeerState::Refused if self.refused_the_end => EndedAs::NotReceived,
            PeerState::Refused => EndedAs::Refused,
            PeerState::Aborted | PeerState::Cancelled => EndedAs::Aborted,
            PeerState::Released => EndedAs::Released,
            PeerState::Sent => EndedAs::Sent,
            PeerState::Offering
            | PeerState::Accepted
            | PeerState::Releasing
            | PeerState::Unconfirmed
            | PeerState::Unanswered
            | PeerState::Gone
            | PeerState::Stalled => EndedAs::Open,
        }
    }

    /// How often it was offered the transfer again after it was busy.
    pub fn reopened(&self) -> u64 {
        self.reopened
    }

    /// It is offered the transfer.
    pub(crate) fn offered(&mut self) {
        if self.state == PeerState::Waiting {
            self.reopened += 1;
            self.raise(PeerEvent::RetryDue);
        }
    }

    /// It answers an offer.
    pub(crate) fn answered(&mut self, said: Answered) {
        let event = match said {
            // Said again of the offer it was busy for.
            Answered::Busy => PeerEvent::AnswerBusy,
            Answered::Accepted => {
                self.offered();
                PeerEvent::AnswerAccepted
            }
            Answered::Refused => {
                self.offered();
                PeerEvent::PeerRefused
            }
        };
        self.raise(event);
    }

    /// The sender says it sent every piece, which the receiver answers when the
    /// protocol is one that `confirms`.
    pub(crate) fn end_asked(&mut self, confirms: bool) {
        self.raise(if confirms {
            PeerEvent::ReleaseDue
        } else {
            PeerEvent::ReleaseNone
        });
    }

    /// It answers the end.
    pub(crate) fn end_answered(&mut self, said: Answered) {
        self.offered();
        self.raise(PeerEvent::AnswerAccepted);
        self.raise(PeerEvent::ReleaseDue);
        let over = self.state == PeerState::Refused;
        self.raise(match said {
            Answered::Accepted => PeerEvent::EndConfirmed,
            Answered::Busy | Answered::Refused => PeerEvent::PeerRefused,
        });
        self.refused_the_end |= !over && self.state == PeerState::Refused;
    }

    /// `by` gives the transfer up with it.
    pub(crate) fn given_up(&mut self, by: Side) {
        // A busy receiver holds nothing of a transfer it could give up: the
        // machine ends its part by the message being given up alone.
        self.raise(match by {
            Side::Receiver if self.state != PeerState::Waiting => PeerEvent::PeerAborted,
            Side::Receiver | Side::Sender => PeerEvent::MessageCancelled,
        });
    }

    /// Raise `event` on the machine, which stays where it is when its state
    /// does not hear it.
    fn raise(&mut self, event: PeerEvent) {
        let (mut peer, _) = Peer::new();
        let mut stood = vec![peer.state()];
        for heard in &self.heard {
            let _ = peer.drive(*heard);
            stood.push(peer.state());
        }
        let _ = peer.drive(event);
        self.state = peer.state();
        // The machine is its state and nothing else, so a state come back to is
        // reached by the events that reached it first.
        match stood.iter().position(|state| *state == self.state) {
            Some(at) => self.heard.truncate(at),
            None => self.heard.push(event),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_round_a_busy_receiver_grows_by_nothing_but_its_count() {
        let mut part = Part::default();
        assert_eq!(part.ended_as(), EndedAs::Open);
        for round in 0..100 {
            part.answered(Answered::Busy);
            assert_eq!((part.ended_as(), part.reopened()), (EndedAs::Busy, round));
            assert_eq!(part.heard.len(), 1);
            part.offered();
            assert_eq!(part.ended_as(), EndedAs::Open);
            assert!(part.heard.is_empty());
        }
        assert_eq!(part.reopened(), 100);
    }

    /// A message says the steps before it that were not seen.
    #[test]
    fn a_step_not_seen_is_read_from_the_one_after_it() {
        let mut part = Part::default();
        part.answered(Answered::Busy);
        part.end_answered(Answered::Accepted);
        assert_eq!((part.ended_as(), part.reopened()), (EndedAs::Released, 1));

        let mut part = Part::default();
        part.answered(Answered::Busy);
        part.answered(Answered::Accepted);
        assert_eq!((part.ended_as(), part.reopened()), (EndedAs::Open, 1));
        part.end_answered(Answered::Refused);
        assert_eq!(part.ended_as(), EndedAs::NotReceived);
    }

    /// Every end is the last: nothing said after it moves the part.
    #[test]
    fn a_part_comes_to_one_end() {
        type Come = fn(&mut Part);
        let ends: [(EndedAs, Come); 6] = [
            (EndedAs::Refused, |p| p.answered(Answered::Refused)),
            (EndedAs::NotReceived, |p| p.end_answered(Answered::Refused)),
            (EndedAs::Aborted, |p| p.given_up(Side::Receiver)),
            (EndedAs::Aborted, |p| p.given_up(Side::Sender)),
            (EndedAs::Released, |p| p.end_answered(Answered::Accepted)),
            (EndedAs::Sent, |p| {
                p.answered(Answered::Accepted);
                p.end_asked(false);
            }),
        ];
        for (end, come) in ends {
            let mut part = Part::default();
            come(&mut part);
            assert_eq!(part.ended_as(), end);
            let came = part.clone();
            for (_, other) in ends {
                part.offered();
                other(&mut part);
                part.answered(Answered::Busy);
                assert_eq!(part, came, "{end:?}");
            }
        }
        // A busy receiver that gives the transfer up is out of it.
        let mut part = Part::default();
        part.answered(Answered::Busy);
        part.given_up(Side::Receiver);
        assert_eq!((part.ended_as(), part.reopened()), (EndedAs::Aborted, 0));
    }
}
