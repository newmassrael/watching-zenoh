// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The sending side of a session's faces as a value: whether a publish may be dropped, what one
//! that finds the session held does, and how each face of a fan-out is sent, with no I/O in any of
//! it.
//!
//! The transport's half of a face's sending (layer L2 of `docs/c-abi-architecture.md`): the
//! driver holds the session's lock, the rooms of its faces and the mark of who holds the session,
//! the publishes kept for other faces, the clock and the sends. It asks here what each of them
//! comes to, does it, and reports back what the sends found; the decisions are here once,
//! testable without a link, as a face's link life is ([`crate::link_life`]).
//!
//! What a droppable publish that finds the session held does, by what the rooms answered:
//!
//! | [`Room`] | [`Behind`] |
//! |---|---|
//! | `Free` | `TryAgain`: the holder waits on no face |
//! | `Stepping`, `Unasked` | `WaitForSession` |
//! | `Congested(set)` | `Dropped` on the set, the caller not told |
//! | `Held(face)` | `Dropped` on that face, the caller told |
//!
//! A publish that may not be dropped sends each face by a send that waits for no room
//! ([`FaceSend::Probe`]); a face that had none is waited for with nothing of the session held and
//! offered the publish again, by a send that has spent its wait once the wait is over
//! ([`FaceSend::Spent`]).

use crate::qos::CongestionControl;
use crate::session_tables::FaceId;

/// Whether a publish may be dropped: a best-effort one, or one whose congestion control is
/// `Drop`, as zenoh's `is_droppable` reads a message
/// (`commons/zenoh-protocol/src/network/mod.rs` @
/// `!self.is_reliable() || self.congestion_control() == CongestionControl::Drop`).
pub const fn droppable(reliable: bool, congestion: CongestionControl) -> bool {
    !reliable || matches!(congestion, CongestionControl::Drop)
}

/// What a droppable publish that found the session held is told of the faces it would be sent
/// to, `S` naming a set of them. Each face is a transport of its own, as each of zenoh's is: the
/// publish is dropped on the faces its holder waits on and still sent to the others.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Room<S> {
    /// Every face asked takes bytes, or the holder is a publish between its sends or a read
    /// working out its wait: whoever holds the session is not waiting on a face.
    Free,
    /// Nothing was asked: what holds the session is not a publish, and lets go of it once its step
    /// is done.
    Stepping,
    /// These faces took no bytes within the wait.
    Congested(S),
    /// No face that is up gives a wait to ask.
    Unasked,
    /// Nothing was asked: this face is held by another publish sending on it.
    Held(FaceId),
}

/// The faces a publish is dropped on: a set the rooms answered, or the one face another publish
/// holds, whose set the executor reads off the rooms.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DropSet<S> {
    /// These faces.
    Faces(S),
    /// The face another publish's send holds.
    Face(FaceId),
}

/// What a droppable publish that found the session held does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Behind<S> {
    /// Try the session again: its holder waits on no face.
    TryAgain,
    /// Wait for the session, blocked: its holder holds no send and lets go once its step is done,
    /// or there is no face to ask.
    WaitForSession,
    /// The publish is dropped on `on`, and owed to the session's other faces; the caller is told
    /// of the drop when `told` (the queue profile that drops at once, as zenoh-pico's put fails
    /// when the transmit lock it tries is held), and answered with success otherwise, as zenoh
    /// answers a congestion drop.
    Dropped {
        /// The faces it is dropped on.
        on: DropSet<S>,
        /// Whether the caller is told.
        told: bool,
    },
}

impl<S> Room<S> {
    /// What a droppable publish does behind a holder that answered this.
    pub fn behind(self) -> Behind<S> {
        match self {
            Room::Free => Behind::TryAgain,
            Room::Stepping | Room::Unasked => Behind::WaitForSession,
            Room::Congested(faces) => Behind::Dropped {
                on: DropSet::Faces(faces),
                told: false,
            },
            Room::Held(face) => Behind::Dropped {
                on: DropSet::Face(face),
                told: true,
            },
        }
    }
}

/// What a publish that asked for the session before it sends to the links finds: `Live` the session
/// held for it, and `S` the faces a drop is on, which the publish is still owed to the others of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToPublish<Live, S> {
    /// The session, held for the publish.
    Live(Live),
    /// The session is closed.
    Closed,
    /// The publish may be dropped, and found the session held by a send that waits on `faces`: it
    /// is dropped on them, and handed off to the session's other faces.
    DroppedOn {
        /// The faces it is dropped on; `()` for a driver of one face alone, where the face that
        /// is held is the one the publish is dropped on and there is no other to owe it to.
        faces: S,
        /// Whether the caller is told ([`Behind::Dropped`]).
        told: bool,
    },
}

/// Who holds the session, as a droppable publish that finds it held reads it: what the holder
/// marked itself as ([`Self::mark`]) when it took the session, and put back when it let go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Holder {
    /// What is not a publish: a read step, a timer, the drive. It lets go once its step is done.
    Step,
    /// A publish, between its sends.
    Publish,
    /// A read working out its wait: it holds no send, and lets go within its take.
    Waiting,
    /// A send on the face whose place marks this ([`mark_of_place`]), a publish's or what a read
    /// step sends of the legs handed to it.
    Sending(FaceId),
}

/// The mark of [`Holder::Step`]: what the mark holds while no publish sends. A send marks the
/// place of the face it sends on, and no session has a place this far up.
const NOT_SENDING: u64 = u64::MAX - 2;

/// The mark of [`Holder::Publish`]: a publish holds the session and sends on no face, before its
/// first send and between two. No face has the place.
const PUBLISHING: u64 = u64::MAX;

/// The mark of [`Holder::Waiting`]: a read holds the session to work out its wait. No face has
/// the place either.
const WAITING: u64 = u64::MAX - 1;

/// The place `at` as a send marks it ([`Holder::Sending`]) and as the cooperative engine's fan-out
/// of a publish orders its faces.
pub fn mark_of_place(at: usize) -> u64 {
    u64::try_from(at).unwrap_or(NOT_SENDING)
}

/// The place a send's mark names ([`mark_of_place`]): one past every place for a mark that names
/// none.
pub fn place_of_mark(mark: u64) -> usize {
    usize::try_from(mark).unwrap_or(usize::MAX)
}

impl Holder {
    /// The one word the holder of the session writes to say who it is, and a publish that finds
    /// the session held reads back by [`Self::of_mark`].
    pub const fn mark(self) -> u64 {
        match self {
            Holder::Step => NOT_SENDING,
            Holder::Publish => PUBLISHING,
            Holder::Waiting => WAITING,
            Holder::Sending(place) => place,
        }
    }

    /// The holder a mark names: every word that is none of the three holders that send on no face
    /// is a send on the face of that place.
    pub const fn of_mark(mark: u64) -> Self {
        match mark {
            NOT_SENDING => Holder::Step,
            PUBLISHING => Holder::Publish,
            WAITING => Holder::Waiting,
            place => Holder::Sending(place),
        }
    }

    /// Whether a droppable publish behind this holder asks the faces for room, under the queue
    /// profile's `held_drop`: zenoh's asks them, within its `wait_before_drop`, behind any holder
    /// but a read working out its wait, which waits on no face and lets go in a moment. Pico's asks
    /// nothing.
    #[cfg(feature = "storage-profile")]
    pub fn asks_room(self, held_drop: crate::session_init_params::HeldDrop) -> bool {
        held_drop == crate::session_init_params::HeldDrop::WaitForRoom && self != Holder::Waiting
    }

    /// What a droppable publish behind this holder is told where no face is asked for room
    /// (`Self::asks_room` false): on the face a send holds it is dropped at once
    /// ([`Room::Held`]), as pico's try of a held transmit lock fails; behind a publish between
    /// its sends, or a read working out its wait, it tries the session again ([`Room::Free`]);
    /// and behind what is not a publish it waits for the session ([`Room::Stepping`]).
    ///
    /// A leg that holds the send place of its one face, at place `leg`, answers for that face
    /// alone, as each of zenoh's transports drops on its own queue: it is dropped only behind a
    /// send on that face, and a send on another face lets go of the session once it is done, so
    /// the session is tried again.
    pub fn room<S>(self, leg: Option<usize>) -> Room<S> {
        match self {
            Holder::Waiting | Holder::Publish => Room::Free,
            Holder::Sending(face) => match leg {
                Some(at) if mark_of_place(at) != face => Room::Free,
                _ => Room::Held(face),
            },
            Holder::Step => Room::Stepping,
        }
    }
}

/// How one face of a fan-out is sent the publish.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FaceSend {
    /// By a send that does not wait for a slot ([`after_probe`]).
    Probe,
    /// By the caller's own send.
    Send,
    /// By a send whose wait was spent before it, with nothing of the session held: its link is
    /// asked for room without a wait, and one with none is the send's congestion past its wait.
    Spent,
}

/// What a send that does not wait for a slot found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeAnswer {
    /// The face's link has no outbound slot.
    NoRoom,
    /// Sent.
    Sent,
    /// Refused, which the fan-out reports.
    Failed,
    /// The publish would leave as a chain of fragments, which such a send does not begin; or the
    /// send has no way not to wait.
    Chain,
}

/// What follows a send that does not wait for a slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfterProbe {
    /// The face is sent nothing on this pass, and the pass's wait is for its room.
    WaitForRoom,
    /// On to the next face.
    Next,
    /// Send the face the publish as the caller's own send.
    SendAsOwn,
}

/// What follows a send that did not wait for a slot and found `answer`.
pub const fn after_probe(answer: ProbeAnswer) -> AfterProbe {
    match answer {
        ProbeAnswer::NoRoom => AfterProbe::WaitForRoom,
        ProbeAnswer::Sent | ProbeAnswer::Failed => AfterProbe::Next,
        ProbeAnswer::Chain => AfterProbe::SendAsOwn,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A best-effort publish and one whose congestion control is `Drop` may be dropped; a reliable
    /// one that blocks, or blocks for its first, may not.
    #[test]
    fn a_publish_is_droppable_when_best_effort_or_drop() {
        assert!(droppable(false, CongestionControl::Block));
        assert!(droppable(false, CongestionControl::Drop));
        assert!(droppable(true, CongestionControl::Drop));
        assert!(!droppable(true, CongestionControl::Block));
        assert!(!droppable(true, CongestionControl::BlockFirst));
    }

    /// Each answer of the rooms comes to its own step: tried again, waited for, or dropped on the
    /// faces named, the caller told only of a drop behind another publish's send.
    #[test]
    fn each_room_answer_comes_to_its_step() {
        assert_eq!(Room::<u8>::Free.behind(), Behind::TryAgain);
        assert_eq!(Room::<u8>::Stepping.behind(), Behind::WaitForSession);
        assert_eq!(Room::<u8>::Unasked.behind(), Behind::WaitForSession);
        assert_eq!(
            Room::Congested(0b101u8).behind(),
            Behind::Dropped {
                on: DropSet::Faces(0b101),
                told: false
            }
        );
        assert_eq!(
            Room::<u8>::Held(7).behind(),
            Behind::Dropped {
                on: DropSet::Face(7),
                told: true
            }
        );
    }

    /// Each holder's mark reads back as that holder, a send's as the place it was marked at: red if
    /// two holders share a mark, or a place's mark is read as a holder that sends on no face.
    #[test]
    fn each_holders_mark_reads_back_as_that_holder() {
        for holder in [
            Holder::Step,
            Holder::Publish,
            Holder::Waiting,
            Holder::Sending(0),
            Holder::Sending(mark_of_place(3)),
        ] {
            assert_eq!(Holder::of_mark(holder.mark()), holder);
        }
        assert_eq!(Holder::of_mark(mark_of_place(5)), Holder::Sending(5));
        assert_eq!(place_of_mark(mark_of_place(5)), 5);
        assert_ne!(Holder::Step.mark(), Holder::Publish.mark());
        assert_ne!(Holder::Step.mark(), Holder::Waiting.mark());
        assert_ne!(Holder::Publish.mark(), Holder::Waiting.mark());
    }

    /// Behind each holder a droppable publish asked nothing is told its room: tried again behind a
    /// publish or a read working out its wait, waited for behind a step, dropped on the face a send
    /// holds, and, for a leg of one face, dropped only behind a send on that face. Red if a leg is
    /// dropped behind a send on another face, or a step's holder is tried again.
    #[test]
    fn behind_each_holder_a_publish_is_told_its_room() {
        assert_eq!(Holder::Waiting.room::<u8>(None), Room::Free);
        assert_eq!(Holder::Publish.room::<u8>(None), Room::Free);
        assert_eq!(Holder::Step.room::<u8>(None), Room::Stepping);
        assert_eq!(Holder::Step.room::<u8>(Some(1)), Room::Stepping);
        assert_eq!(Holder::Sending(7).room::<u8>(None), Room::Held(7));
        assert_eq!(Holder::Sending(1).room::<u8>(Some(1)), Room::Held(1));
        assert_eq!(Holder::Sending(0).room::<u8>(Some(1)), Room::Free);
    }

    /// The profile that waits for room asks the faces behind every holder but a read working out
    /// its wait; the one that drops at once asks behind none. Red if a read's wait is asked about,
    /// which would block a publish on the faces while the read lets go in a moment.
    #[cfg(feature = "storage-profile")]
    #[test]
    fn only_the_profile_that_waits_asks_and_never_behind_a_reads_wait() {
        use crate::session_init_params::HeldDrop;
        for holder in [Holder::Step, Holder::Publish, Holder::Sending(2)] {
            assert!(holder.asks_room(HeldDrop::WaitForRoom));
            assert!(!holder.asks_room(HeldDrop::DropAtOnce));
        }
        assert!(!Holder::Waiting.asks_room(HeldDrop::WaitForRoom));
        assert!(!Holder::Waiting.asks_room(HeldDrop::DropAtOnce));
    }

    /// No room passes the face by for the pass's wait; a send that went or was refused goes on; a
    /// chain is sent as the caller's own.
    #[test]
    fn a_probe_waits_goes_on_or_sends_as_own() {
        assert_eq!(after_probe(ProbeAnswer::NoRoom), AfterProbe::WaitForRoom);
        assert_eq!(after_probe(ProbeAnswer::Sent), AfterProbe::Next);
        assert_eq!(after_probe(ProbeAnswer::Failed), AfterProbe::Next);
        assert_eq!(after_probe(ProbeAnswer::Chain), AfterProbe::SendAsOwn);
    }
}
