// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The PROCEDURE of a transfer protocol: what a node that sends a message too large for one sample,
//! and a node that receives one, do next. It is three machines, the same for every protocol:
//!
//! * [`Peer`] (`sources/session/transfer_peer.scxml`), one receiver of a message being sent;
//! * [`Sending`] (`sources/session/transfer_sending.scxml`), the message being sent, over all its
//!   receivers;
//! * [`Receiving`] (`sources/session/transfer_receiving.scxml`), one place a message received is
//!   joined in.
//!
//! Each is driven by an event and gives back the duties it asks for, so it performs no I/O and
//! reads no clock. Who raises the events, and what a protocol says in which bytes, is the
//! transfer endpoint's, in the application frame above this crate.

use sce_rust_runtime::helpers::session_id::SessionId;
use sce_rust_runtime::ActionRealization;

use crate::duty_outbox::{Duties, DutyOutbox};
use crate::transfer_peer::{TransferPeerActions, TransferPeerMachine, TransferPeerPolicy};
use crate::transfer_receiving::{
    TransferReceivingActions, TransferReceivingMachine, TransferReceivingPolicy,
};
use crate::transfer_sending::{
    TransferSendingActions, TransferSendingMachine, TransferSendingPolicy,
};

pub use crate::transfer_peer::{TransferPeerEvent as PeerEvent, TransferPeerState as PeerState};
pub use crate::transfer_receiving::{
    TransferReceivingEvent as ReceivingEvent, TransferReceivingState as ReceivingState,
};
pub use crate::transfer_sending::{
    TransferSendingEvent as SendingEvent, TransferSendingState as SendingState,
};

/// One machine's host: its duties recorded for the caller, one bit each, and the machine started
/// and driven with the duties of that step handed back.
macro_rules! machine {
    (
        $(#[$doc:meta])*
        $name:ident, $binding:ident, $actions:ident, $machine:ident, $policy:ident,
        $state:ident, $event:ident, $id:literal,
        { $($(#[$duty_doc:meta])* $duty:ident $method:ident $bit:literal,)+ }
    ) => {
        struct $binding(DutyOutbox);

        impl $actions for $binding {
            const REALIZATION: ActionRealization = ActionRealization::Performs;

            $(fn $method(&mut self) {
                self.0.record($name::$duty);
            })+
        }

        $(#[$doc])*
        pub struct $name($machine<$binding>);

        impl $name {
            $($(#[$duty_doc])* pub const $duty: u8 = 1 << $bit;)+

            /// The machine, started, and what it asks for first.
            pub fn new() -> (Self, Duties) {
                /// The id the machine is built under (SCE ADR 0045): a constant, so the
                /// generated constructor never refuses it.
                const ID: SessionId = sce_rust_runtime::session_id!($id);
                let mut machine = $machine::new($policy::new_with_checked_session_id(
                    ID,
                    $binding(DutyOutbox::default()),
                ));
                machine.initialize().unwrap_or_else(|never| match never {});
                let asked = machine.policy().actions().0.take();
                (Self(machine), asked)
            }

            /// Raise `event`, and give back what the machine asks for.
            pub fn drive(&mut self, event: $event) -> Duties {
                self.0.process_event(event);
                self.0.policy().actions().0.take()
            }

            /// Where it stands.
            pub fn state(&self) -> $state {
                self.0.get_current_state()
            }
        }
    };
}

machine!(
    /// One receiver of a message being sent.
    Peer, PeerBinding, TransferPeerActions, TransferPeerMachine, TransferPeerPolicy,
    PeerState, PeerEvent, "transfer-peer",
    {
        /// Offer it the message, and count the time of its answer.
        SEND_OFFER send_offer 0,
        /// Count the time until it is asked again.
        ARM_RETRY arm_retry 1,
        /// Say every piece is sent, and count the time of its answer.
        ASK_END ask_end 2,
        /// Tell it the transfer is given up.
        SEND_ABORT send_abort 3,
    }
);

impl Peer {
    /// Whether it has come to its one end.
    pub fn is_over(&self) -> bool {
        match self.state() {
            PeerState::Offering
            | PeerState::Waiting
            | PeerState::Deferred
            | PeerState::Accepted
            | PeerState::Releasing => false,
            PeerState::Released
            | PeerState::Sent
            | PeerState::Unconfirmed
            | PeerState::Refused
            | PeerState::Unanswered
            | PeerState::Aborted
            | PeerState::Gone
            | PeerState::Cancelled
            | PeerState::Stalled => true,
        }
    }
}

machine!(
    /// One message being sent, over all of its receivers.
    Sending, SendingBinding, TransferSendingActions, TransferSendingMachine, TransferSendingPolicy,
    SendingState, SendingEvent, "transfer-sending",
    {
        /// Take the next id, and offer the message under it to every receiver owed an offer.
        BEGIN_TRANSFER begin_transfer 0,
        /// Defer the receivers that are busy, and send the pieces from the first.
        BEGIN_PIECES begin_pieces 1,
        /// Ask every receiver the pieces went to.
        BEGIN_RELEASE begin_release 2,
        /// The message's bytes are the program's again.
        FINISH finish 3,
    }
);

machine!(
    /// One place a message received is joined in.
    Receiving, ReceivingBinding, TransferReceivingActions, TransferReceivingMachine,
    TransferReceivingPolicy, ReceivingState, ReceivingEvent, "transfer-receiving",
    {
        /// Answer the offer of the transfer: taken, or refused for its cause where the place is
        /// free again.
        ANSWER_OFFER answer_offer 0,
        /// Count the time the place waits in the state it entered.
        COUNT_TIME count_time 1,
        /// Tell the program of the offer to judge, the message whole, or the failure.
        TELL_PROGRAM tell_program 2,
        /// Answer that the message is there, or that it is not.
        ANSWER_END answer_end 3,
        /// Answer that the transfer is given up.
        ANSWER_ABORT answer_abort 4,
        /// Tell the sender the transfer is given up on this side.
        SEND_ABORT send_abort 5,
    }
);

#[cfg(test)]
mod tests {
    use super::*;

    use PeerEvent as Pe;
    use ReceivingEvent as Re;
    use SendingEvent as Se;

    /// Drive a new machine through `events`, and give back the state and the duties of the last.
    macro_rules! after {
        ($name:ident, $events:expr) => {{
            let (mut machine, mut asked) = $name::new();
            for event in $events {
                asked = machine.drive(event);
            }
            (machine.state(), asked)
        }};
    }

    /// The duties of a step are these and no other.
    fn only(duties: Duties, bits: u8) -> bool {
        (0..8).all(|n| duties.has(1 << n) == (bits & (1 << n) != 0))
    }

    #[test]
    fn a_receiver_that_takes_the_message_is_offered_it_asked_for_its_end_and_released() {
        let (state, asked) = after!(Peer, []);
        assert_eq!(state, PeerState::Offering);
        assert!(only(asked, Peer::SEND_OFFER));
        let (state, asked) = after!(Peer, [Pe::AnswerAccepted]);
        assert_eq!(state, PeerState::Accepted);
        assert!(asked.is_empty(), "the pieces are the message's, not its");
        let (state, asked) = after!(Peer, [Pe::AnswerAccepted, Pe::ReleaseDue]);
        assert_eq!(state, PeerState::Releasing);
        assert!(only(asked, Peer::ASK_END));
        let (state, asked) = after!(Peer, [Pe::AnswerAccepted, Pe::ReleaseDue, Pe::EndConfirmed]);
        assert_eq!(state, PeerState::Released);
        assert!(asked.is_empty());
    }

    #[test]
    fn a_protocol_with_no_end_leaves_a_receiver_sent_and_not_released() {
        let (state, asked) = after!(Peer, [Pe::AnswerAccepted, Pe::ReleaseNone]);
        assert_eq!(state, PeerState::Sent);
        assert!(asked.is_empty());
    }

    #[test]
    fn a_question_with_no_answer_is_asked_again_until_it_is_given_up() {
        let (state, asked) = after!(Peer, [Pe::AnswerLate]);
        assert_eq!(state, PeerState::Offering);
        assert!(only(asked, Peer::SEND_OFFER));
        let (state, _) = after!(Peer, [Pe::AnswerLate, Pe::AnswerNever]);
        assert_eq!(state, PeerState::Unanswered);

        let asking = [Pe::AnswerAccepted, Pe::ReleaseDue, Pe::EndLate];
        let (state, asked) = after!(Peer, asking);
        assert_eq!(state, PeerState::Releasing);
        assert!(only(asked, Peer::ASK_END));
        let (state, _) = after!(Peer, asking.into_iter().chain([Pe::EndNever]));
        assert_eq!(state, PeerState::Unconfirmed);
    }

    #[test]
    fn a_busy_receiver_is_asked_again_in_its_transfer_or_deferred_to_the_next() {
        let (state, asked) = after!(Peer, [Pe::AnswerBusy]);
        assert_eq!(state, PeerState::Waiting);
        assert!(only(asked, Peer::ARM_RETRY));
        let (state, asked) = after!(Peer, [Pe::AnswerBusy, Pe::RetryDue]);
        assert_eq!(state, PeerState::Offering);
        assert!(only(asked, Peer::SEND_OFFER));

        let (state, asked) = after!(Peer, [Pe::AnswerBusy, Pe::TransferMoving]);
        assert_eq!(state, PeerState::Deferred);
        assert!(asked.is_empty());
        let deferred = [Pe::AnswerBusy, Pe::TransferMoving];
        let (state, _) = after!(Peer, deferred.into_iter().chain([Pe::AnswerAccepted]));
        assert_eq!(
            state,
            PeerState::Deferred,
            "an answer too late is not taken"
        );
        // The next transfer may begin before the time it named is over.
        let (state, asked) = after!(Peer, deferred.into_iter().chain([Pe::TransferNext]));
        assert_eq!(state, PeerState::Waiting);
        assert!(only(asked, Peer::ARM_RETRY));
        let next = [Pe::TransferNext, Pe::RetryDue];
        let (state, asked) = after!(Peer, deferred.into_iter().chain(next));
        assert_eq!(state, PeerState::Offering);
        assert!(only(asked, Peer::SEND_OFFER));
    }

    #[test]
    fn a_message_given_up_is_told_to_a_receiver_that_may_hold_room_for_it() {
        for told in [
            &[][..],
            &[Pe::AnswerAccepted],
            &[Pe::AnswerAccepted, Pe::ReleaseDue],
        ] {
            let (state, asked) = after!(Peer, told.iter().copied().chain([Pe::MessageCancelled]));
            assert_eq!(state, PeerState::Cancelled);
            assert!(only(asked, Peer::SEND_ABORT), "after {told:?}");
        }
        for silent in [&[Pe::AnswerBusy][..], &[Pe::AnswerBusy, Pe::TransferMoving]] {
            let (state, asked) = after!(Peer, silent.iter().copied().chain([Pe::MessageCancelled]));
            assert_eq!(state, PeerState::Cancelled);
            assert!(asked.is_empty(), "after {silent:?}");
        }
    }

    /// A receiver whose puts are stuck is given up and told so where it may hold room for the
    /// message; one waiting to be asked again owes nothing and is not. Turned red by a
    /// `peer.stalled` transition dropped from `transfer_peer.scxml`.
    #[test]
    fn a_receiver_whose_puts_are_stuck_ends_stalled() {
        for before in [
            &[][..],
            &[Pe::AnswerAccepted],
            &[Pe::AnswerAccepted, Pe::ReleaseDue],
        ] {
            let (state, asked) = after!(Peer, before.iter().copied().chain([Pe::PeerStalled]));
            assert_eq!(state, PeerState::Stalled, "after {before:?}");
            assert!(only(asked, Peer::SEND_ABORT), "after {before:?}");
            let (mut peer, _) = Peer::new();
            for step in before.iter().copied().chain([Pe::PeerStalled]) {
                peer.drive(step);
            }
            assert!(peer.is_over());
        }
        for waiting in [&[Pe::AnswerBusy][..], &[Pe::AnswerBusy, Pe::TransferMoving]] {
            let (state, _) = after!(Peer, waiting.iter().copied().chain([Pe::PeerStalled]));
            assert_ne!(state, PeerState::Stalled, "after {waiting:?}");
        }
    }

    #[test]
    fn a_receiver_comes_to_one_end_and_stays_there() {
        let every = [
            Pe::AnswerAccepted,
            Pe::AnswerBusy,
            Pe::AnswerLate,
            Pe::AnswerNever,
            Pe::RetryDue,
            Pe::TransferMoving,
            Pe::TransferNext,
            Pe::ReleaseDue,
            Pe::ReleaseNone,
            Pe::EndConfirmed,
            Pe::EndLate,
            Pe::EndNever,
            Pe::PeerRefused,
            Pe::PeerAborted,
            Pe::PeerGone,
            Pe::PeerStalled,
            Pe::MessageCancelled,
        ];
        for (event, end) in [
            (Pe::PeerRefused, PeerState::Refused),
            (Pe::PeerAborted, PeerState::Aborted),
            (Pe::PeerGone, PeerState::Gone),
        ] {
            for before in [&[][..], &[Pe::AnswerAccepted, Pe::ReleaseDue]] {
                let (mut peer, _) = Peer::new();
                for step in before {
                    peer.drive(*step);
                }
                assert!(!peer.is_over());
                peer.drive(event);
                assert_eq!(peer.state(), end);
                assert!(peer.is_over());
                for late in every {
                    assert!(peer.drive(late).is_empty(), "{late:?} in {end:?}");
                    assert_eq!(peer.state(), end);
                }
            }
        }
    }

    #[test]
    fn a_message_goes_in_one_transfer_or_in_one_more_for_those_deferred() {
        let (state, asked) = after!(Sending, []);
        assert_eq!(state, SendingState::Gathering);
        assert!(only(asked, Sending::BEGIN_TRANSFER));
        let (state, asked) = after!(Sending, [Se::ReceiversReady]);
        assert_eq!(state, SendingState::Moving);
        assert!(only(asked, Sending::BEGIN_PIECES));
        let (state, asked) = after!(Sending, [Se::ReceiversReady, Se::PiecesSent]);
        assert_eq!(state, SendingState::Releasing);
        assert!(only(asked, Sending::BEGIN_RELEASE));

        // Those that took it all gave it up while the pieces went out, or were all released.
        for before in [
            &[Se::ReceiversReady][..],
            &[Se::ReceiversReady, Se::PiecesSent],
        ] {
            let next = before.iter().copied().chain([Se::TransferNext]);
            let (state, asked) = after!(Sending, next);
            assert_eq!(state, SendingState::Gathering);
            assert!(only(asked, Sending::BEGIN_TRANSFER), "after {before:?}");
        }
    }

    #[test]
    fn a_message_is_over_once_from_wherever_its_last_receiver_ends() {
        for before in [
            &[][..],
            &[Se::ReceiversReady],
            &[Se::ReceiversReady, Se::PiecesSent],
        ] {
            let (mut sending, _) = Sending::new();
            for step in before {
                sending.drive(*step);
            }
            assert!(only(sending.drive(Se::MessageOver), Sending::FINISH));
            assert_eq!(sending.state(), SendingState::Over);
            for late in [Se::MessageOver, Se::TransferNext, Se::ReceiversReady] {
                assert!(sending.drive(late).is_empty(), "{late:?}");
            }
        }
    }

    #[test]
    fn a_message_received_is_accepted_handed_over_and_its_place_kept_a_while() {
        let (state, asked) = after!(Receiving, []);
        assert_eq!(state, ReceivingState::Free);
        assert!(asked.is_empty());
        let (state, asked) = after!(Receiving, [Re::OfferTaken]);
        assert_eq!(state, ReceivingState::Receiving);
        assert!(only(asked, Receiving::ANSWER_OFFER | Receiving::COUNT_TIME));
        let (state, asked) = after!(Receiving, [Re::OfferTaken, Re::PieceTaken]);
        assert_eq!(state, ReceivingState::Receiving);
        assert!(only(asked, Receiving::COUNT_TIME));
        let (state, asked) = after!(Receiving, [Re::OfferTaken, Re::MessageWhole]);
        assert_eq!(state, ReceivingState::Kept);
        assert!(only(asked, Receiving::TELL_PROGRAM));
        let returned = [Re::OfferTaken, Re::MessageWhole, Re::MessageReturned];
        let (state, asked) = after!(Receiving, returned);
        assert_eq!(state, ReceivingState::Returned);
        assert!(only(asked, Receiving::COUNT_TIME));
        let (state, asked) = after!(Receiving, returned.into_iter().chain([Re::LingerOver]));
        assert_eq!(state, ReceivingState::Free);
        assert!(asked.is_empty());
    }

    #[test]
    fn the_same_question_gets_the_same_answer_and_changes_nothing() {
        let held = [Re::OfferTaken, Re::MessageWhole];
        let lingering = [Re::OfferTaken, Re::MessageWhole, Re::MessageReturned];
        for before in [&held[..], &lingering] {
            for (event, duty) in [
                (Re::OfferRepeated, Receiving::ANSWER_OFFER),
                (Re::EndAsked, Receiving::ANSWER_END),
                (Re::SenderAborted, Receiving::ANSWER_ABORT),
            ] {
                let (mut place, _) = Receiving::new();
                for step in before {
                    place.drive(*step);
                }
                let state = place.state();
                for _ in 0..2 {
                    assert!(only(place.drive(event), duty), "{event:?} in {state:?}");
                    assert_eq!(place.state(), state);
                }
            }
        }
        let (state, asked) = after!(Receiving, [Re::OfferTaken, Re::OfferRepeated]);
        assert_eq!(state, ReceivingState::Receiving);
        assert!(
            only(asked, Receiving::ANSWER_OFFER),
            "the lease is not counted again"
        );
    }

    #[test]
    fn a_transfer_that_fails_is_told_to_the_program_and_to_a_sender_that_does_not_know() {
        for (event, duty) in [
            (Re::PieceWrong, Receiving::SEND_ABORT),
            (Re::LeaseOver, Receiving::SEND_ABORT),
            (Re::ReceiverCancelled, Receiving::SEND_ABORT),
            (Re::EndAsked, Receiving::ANSWER_END),
            (Re::SenderAborted, Receiving::ANSWER_ABORT),
        ] {
            let (mut place, _) = Receiving::new();
            place.drive(Re::OfferTaken);
            let asked = place.drive(event);
            assert_eq!(place.state(), ReceivingState::Failed);
            assert!(only(asked, duty | Receiving::TELL_PROGRAM), "{event:?}");
            assert!(only(place.drive(Re::EndAsked), Receiving::ANSWER_END));
            assert!(
                place.drive(Re::OfferTaken).is_empty(),
                "the place is not free"
            );
            // Told, it is remembered as lost while it lingers: its end is not there, an offer
            // again is not answered, and the place is free once that time is over.
            assert!(only(place.drive(Re::FailureTold), Receiving::COUNT_TIME));
            assert_eq!(place.state(), ReceivingState::Lost);
            for _ in 0..2 {
                assert!(only(place.drive(Re::EndAsked), Receiving::ANSWER_END));
                assert!(only(
                    place.drive(Re::SenderAborted),
                    Receiving::ANSWER_ABORT
                ));
                assert!(place.drive(Re::OfferRepeated).is_empty());
                assert!(place.drive(Re::OfferTaken).is_empty());
                assert_eq!(place.state(), ReceivingState::Lost);
            }
            assert!(place.drive(Re::LingerOver).is_empty());
            assert_eq!(place.state(), ReceivingState::Free);
            assert!(only(
                place.drive(Re::OfferTaken),
                Receiving::ANSWER_OFFER | Receiving::COUNT_TIME
            ));
        }
    }

    #[test]
    fn a_message_that_is_whole_stays_whole() {
        for late in [
            Re::PieceWrong,
            Re::LeaseOver,
            Re::ReceiverCancelled,
            Re::PieceTaken,
        ] {
            let (state, asked) = after!(Receiving, [Re::OfferTaken, Re::MessageWhole, late]);
            assert_eq!(state, ReceivingState::Kept, "{late:?}");
            assert!(asked.is_empty(), "{late:?}");
        }
    }

    #[test]
    fn a_transfer_the_program_judges_holds_its_place_until_it_says() {
        let (state, asked) = after!(Receiving, [Re::OfferAsked]);
        assert_eq!(state, ReceivingState::Deciding);
        assert!(only(asked, Receiving::COUNT_TIME | Receiving::TELL_PROGRAM));
        let (state, asked) = after!(Receiving, [Re::OfferAsked, Re::OfferTaken]);
        assert_eq!(state, ReceivingState::Receiving);
        assert!(only(asked, Receiving::ANSWER_OFFER | Receiving::COUNT_TIME));
        for (event, duty) in [
            (Re::OfferRefused, Receiving::ANSWER_OFFER),
            (Re::DecisionOver, Receiving::ANSWER_OFFER),
            (Re::SenderAborted, Receiving::ANSWER_ABORT),
        ] {
            let (state, asked) = after!(Receiving, [Re::OfferAsked, event]);
            assert_eq!(state, ReceivingState::Free, "{event:?}");
            assert!(only(asked, duty), "{event:?}");
        }
        // What is answered is the program's: nothing else moves the place or says a word.
        for late in [
            Re::OfferRepeated,
            Re::PieceTaken,
            Re::MessageWhole,
            Re::EndAsked,
            Re::LeaseOver,
            Re::ReceiverCancelled,
        ] {
            let (state, asked) = after!(Receiving, [Re::OfferAsked, late]);
            assert_eq!(state, ReceivingState::Deciding, "{late:?}");
            assert!(asked.is_empty(), "{late:?}");
        }
    }

    /// A message whole that the program judges is told once, its time counted; its end, asked
    /// while the program judges, is answered once, when the program takes the message, and a
    /// message rejected or not judged in time fails and its sender is told. Turned red by
    /// `Judging` answering an end before the program says, or a move inside `Held` telling the
    /// program again.
    #[test]
    fn a_message_the_program_judges_is_not_there_until_it_takes_it() {
        let asked_whole = [Re::OfferTaken, Re::MessageAsked];
        let (state, asked) = after!(Receiving, asked_whole);
        assert_eq!(state, ReceivingState::Quiet);
        assert!(only(asked, Receiving::TELL_PROGRAM | Receiving::COUNT_TIME));
        let (state, asked) = after!(
            Receiving,
            asked_whole.into_iter().chain([Re::MessageJudged])
        );
        assert_eq!(state, ReceivingState::Kept);
        assert!(asked.is_empty(), "told once, and asked nothing");

        let (mut place, _) = Receiving::new();
        for step in asked_whole {
            place.drive(step);
        }
        for _ in 0..2 {
            assert!(place.drive(Re::EndAsked).is_empty(), "not yet there");
            assert_eq!(place.state(), ReceivingState::EndAsked);
        }
        assert!(only(
            place.drive(Re::OfferRepeated),
            Receiving::ANSWER_OFFER
        ));
        assert!(only(
            place.drive(Re::SenderAborted),
            Receiving::ANSWER_ABORT
        ));
        assert_eq!(place.state(), ReceivingState::EndAsked, "the message stays");
        assert!(only(place.drive(Re::MessageJudged), Receiving::ANSWER_END));
        assert_eq!(place.state(), ReceivingState::Kept);
        assert!(only(place.drive(Re::EndAsked), Receiving::ANSWER_END));
        assert!(only(
            place.drive(Re::MessageReturned),
            Receiving::COUNT_TIME
        ));
        assert_eq!(place.state(), ReceivingState::Returned);

        for given_up in [Re::MessageRejected, Re::JudgeOver] {
            for before in [&[][..], &[Re::EndAsked][..]] {
                let (mut place, _) = Receiving::new();
                for step in asked_whole.iter().chain(before) {
                    place.drive(*step);
                }
                let asked = place.drive(given_up);
                assert_eq!(place.state(), ReceivingState::Failed, "{given_up:?}");
                let duties = Receiving::SEND_ABORT | Receiving::TELL_PROGRAM;
                assert!(only(asked, duties), "{given_up:?}");
            }
        }
        // Only the program's word, or its time, moves it; a message kept is not judged again.
        for late in [
            Re::MessageReturned,
            Re::PieceTaken,
            Re::LeaseOver,
            Re::MessageWhole,
        ] {
            let (state, asked) = after!(Receiving, asked_whole.into_iter().chain([late]));
            assert_eq!(state, ReceivingState::Quiet, "{late:?}");
            assert!(asked.is_empty(), "{late:?}");
        }
        let kept = [Re::OfferTaken, Re::MessageWhole];
        for late in [Re::MessageJudged, Re::MessageRejected, Re::JudgeOver] {
            let (state, asked) = after!(Receiving, kept.into_iter().chain([late]));
            assert_eq!(state, ReceivingState::Kept, "{late:?}");
            assert!(asked.is_empty(), "{late:?}");
        }
    }
}
