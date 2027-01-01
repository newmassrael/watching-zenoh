// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The sending side of a session's faces as a value: what a publish that may be dropped and finds
//! the session held does, and how each face of a fan-out is sent, with no I/O in any of it. Whether
//! it may be dropped is the queue's `droppable` policy
//! (`crate::session_init_params::TxQueueConf::drops`).
//!
//! The transport's half of a face's sending (layer L2 of `docs/c-abi-architecture.md`): the
//! driver holds the session's lock, the rooms of its faces and the mark of who holds the session,
//! the publishes kept for other faces, the clock and the sends. It asks here what each of them
//! comes to, does it, and reports back what the sends found; the decisions are here once,
//! testable without a link, as a face's link life is ([`crate::link_life`]).
//!
//! What a droppable publish that finds the session held does where its queue profile drops it at
//! once, by who holds the session ([`Holder::behind`]):
//!
//! | [`Holder`] | [`Behind`] |
//! |---|---|
//! | `Publish`, `Waiting` | `TryAgain`: it waits on no face |
//! | `Step` | `WaitForSession` |
//! | `Sending(face)` | `Dropped` on that face, the caller told |
//!
//! Under a profile that waits it takes its turn in the line of the lock it found held, for what is
//! left of its one wait, and no holder is asked.
//!
//! A publish that may not be dropped sends each face by a send that waits for no room
//! ([`FaceSend::Probe`]); a face that had none is waited for with nothing of the session held and
//! offered the publish again, by a send that has spent its wait once the wait is over
//! ([`FaceSend::Spent`]).

use crate::session_tables::FaceId;

/// What a droppable publish that is dropped at once does behind the holder of the session it found
/// held ([`Holder::behind`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Behind {
    /// Try the session again: its holder waits on no face.
    TryAgain,
    /// Wait for the session, blocked: its holder holds no send and lets go once its step is done.
    WaitForSession,
    /// The publish is dropped on this face, which another publish's send holds, and owed to the
    /// session's other faces; the caller is told, as zenoh-pico's put fails when the transmit lock
    /// it tries is held.
    Dropped(FaceId),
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
        /// Whether the caller is told.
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

    /// Whether the holder is a publish, in a send or between two: what may wait for a link's room
    /// with the session held, where a step's hold ends once the step is done.
    pub const fn sends(self) -> bool {
        matches!(self, Holder::Publish | Holder::Sending(_))
    }

    /// What a droppable publish behind this holder does under a queue profile that drops it at once:
    /// on the face a send holds it is dropped, as pico's try of a held transmit lock fails; behind a
    /// publish between its sends, or a read working out its wait, it tries the session again; and
    /// behind what is not a publish it waits for the session.
    ///
    /// A leg that holds the send place of its one face, at place `leg`, answers for that face
    /// alone, as each of zenoh's transports drops on its own queue: it is dropped only behind a
    /// send on that face, and a send on another face lets go of the session once it is done, so
    /// the session is tried again.
    pub fn behind(self, leg: Option<usize>) -> Behind {
        match self {
            Holder::Waiting | Holder::Publish => Behind::TryAgain,
            Holder::Sending(face) => match leg {
                Some(at) if mark_of_place(at) != face => Behind::TryAgain,
                _ => Behind::Dropped(face),
            },
            Holder::Step => Behind::WaitForSession,
        }
    }
}

/// How one face of a fan-out is sent the publish.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FaceSend {
    /// By a send that does not wait for a slot: a face with no room is sent nothing on this pass,
    /// and the pass's wait is for its room; a chain of fragments is sent as the caller's own send.
    Probe,
    /// By the caller's own send.
    Send,
    /// By a send whose wait was spent before it, with nothing of the session held: its link is
    /// asked for room without a wait, and one with none is the send's congestion past its wait.
    Spent,
}

#[cfg(test)]
mod tests {
    use super::*;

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

    /// Behind each holder a droppable publish dropped at once comes to its own step: tried again
    /// behind a publish or a read working out its wait, waited for behind a step, dropped on the
    /// face a send holds, and, for a leg of one face, dropped only behind a send on that face.
    /// Turned red by a leg dropped behind a send on another face, or by a step's holder tried again.
    #[test]
    fn a_publish_dropped_at_once_comes_to_a_step_behind_each_holder() {
        assert_eq!(Holder::Waiting.behind(None), Behind::TryAgain);
        assert_eq!(Holder::Publish.behind(None), Behind::TryAgain);
        assert_eq!(Holder::Step.behind(None), Behind::WaitForSession);
        assert_eq!(Holder::Step.behind(Some(1)), Behind::WaitForSession);
        assert_eq!(Holder::Sending(7).behind(None), Behind::Dropped(7));
        assert_eq!(Holder::Sending(1).behind(Some(1)), Behind::Dropped(1));
        assert_eq!(Holder::Sending(0).behind(Some(1)), Behind::TryAgain);
    }

    /// The holders that may wait for a link's room are the publishes. Turned red by a step read as one,
    /// behind which a publish would be dropped though no send is ahead of it.
    #[test]
    fn a_publish_alone_holds_the_session_to_send() {
        for (holder, sends) in [
            (Holder::Step, false),
            (Holder::Waiting, false),
            (Holder::Publish, true),
            (Holder::Sending(0), true),
        ] {
            assert_eq!(holder.sends(), sends, "{holder:?}");
        }
    }
}
