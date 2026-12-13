// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Delivering a publish to all of the links it reaches or to none: the part of the
//! `multi-route-atomic-tx` policy that every engine shares.
//!
//! # The decision
//!
//! A publish sent to several links is offered to each of them in turn, and a link whose queue is
//! full drops or waits on its own, so the links of one publish can end with different answers: the
//! frame reaches some and not others. A caller that treats the links as one route cannot use that.
//! A publish that states `PublishOptions::atomic_tx`
//! asks for the other outcome: every link it may use takes the frame, or no link does.
//!
//! # Why it is two phases
//!
//! Asking each link whether it has room and then sending is not atomic: another sender can fill a
//! lane between the question and the send. So the publish first RESERVES room on every link (the
//! phase this module judges) and sends only when every reservation was granted, each frame under
//! the room it holds. A link that has no room ends the publish before anything was sent, so no
//! sequence number is spent, no queue holds a frame and no subscriber of the session is told;
//! the reservations that were granted are given back. This module holds only the rule of the
//! decision; the engine that holds the links reserves and sends.
//!
//! # The default is no atomicity
//!
//! A publish that states nothing is sent as upstream's is, to each link on its own terms, and it
//! is the only publish a session without the policy has. A call that states the atomic form on
//! such a session is refused by [`admit_by`] with a reason, not ignored.

/// What the reserving phase found for one link of a publish.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LegRoom {
    /// The link promised room for the frame.
    Granted,
    /// The link had no room to promise.
    NoRoom,
    /// The link takes no part in this publish: it is down, or it was never told the key. It
    /// owes the publish nothing, as a link the publish skips does without the policy.
    Absent,
}

/// How a publish ends once every link was asked to reserve.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AllOrNone {
    /// Every link that takes part promised room: each is sent its frame under its reservation,
    /// and the session's own subscribers are delivered to.
    Commit,
    /// Some link had no room: nothing is sent to any link or to any subscriber, and every
    /// reservation is given back.
    Abort,
}

/// The ending of a publish whose links answered `legs` when asked to reserve ([`Rooms::decide`]).
pub fn decide(legs: &[LegRoom]) -> AllOrNone {
    legs.iter().copied().collect::<Rooms>().decide()
}

/// What the reserving phase found over the links asked so far: each answer is noted as it is
/// given ([`Self::note`]), so a pass keeps this and no row for each link it asked.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Rooms {
    asked: usize,
    short: bool,
    absent: bool,
}

impl Rooms {
    /// Note what one more link answered.
    pub fn note(&mut self, room: LegRoom) {
        self.asked = self.asked.saturating_add(1);
        match room {
            LegRoom::Granted => {}
            LegRoom::NoRoom => self.short = true,
            LegRoom::Absent => self.absent = true,
        }
    }

    /// How many links answered.
    pub const fn asked(&self) -> usize {
        self.asked
    }

    /// Whether a link had no room: an all-or-none pass asks no further link.
    pub const fn is_short(&self) -> bool {
        self.short
    }

    /// The ending of a publish whose links answered so: [`AllOrNone::Abort`] when any link had no
    /// room, otherwise [`AllOrNone::Commit`]. A publish with no link that takes part (none, or
    /// all absent) commits, because there is nothing for it to be partial over.
    pub const fn decide(&self) -> AllOrNone {
        if self.short {
            AllOrNone::Abort
        } else {
            AllOrNone::Commit
        }
    }

    /// The verdict of a pass of a write to a set of nodes whose asked faces answered so,
    /// `expected` the faces the take that judged the set found: committed only where every one of
    /// them was asked and promised room. A face that takes no part, or one fewer face asked than
    /// the take found, leaves the set short of a node for good, which no wait mends, so it is read
    /// before a face short of room.
    pub const fn decide_set(&self, expected: usize) -> SetVerdict {
        if self.asked < expected || self.absent {
            return SetVerdict::Missing;
        }
        if self.short {
            return SetVerdict::Short;
        }
        SetVerdict::Commit
    }
}

impl FromIterator<LegRoom> for Rooms {
    fn from_iter<I: IntoIterator<Item = LegRoom>>(answers: I) -> Self {
        let mut rooms = Self::default();
        for room in answers {
            rooms.note(room);
        }
        rooms
    }
}

/// What one pass of a write to a set of nodes found of the faces of the set
/// ([`Rooms::decide_set`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetVerdict {
    /// Every face of the set promised room: each is sent its frames under its promise.
    Commit,
    /// A face had too little room: every promise is given back, and the faces are asked again
    /// once there is room, within the write's wait.
    Short,
    /// A face of the set took no part (its link down, or its egress gate refusing the write), or
    /// was not asked: nothing is sent, whatever room the others had.
    Missing,
}

/// Why the atomic form of a publish could not be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AtomicTxError {
    /// The build's `multi-route-atomic-tx` policy is off, so no publish may state it.
    PolicyOff,
}

impl core::fmt::Display for AtomicTxError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::PolicyOff => f.write_str(
                "this build does not let a publish ask for all of its links or none \
                 (policy multi-route-atomic-tx is off)",
            ),
        }
    }
}

impl core::error::Error for AtomicTxError {}

/// A publish that `stated` the atomic form admitted by a policy that is `enabled`, or the reason
/// it is not: a publish that does not state it is always admitted, and one that does is admitted
/// only when the policy is on.
pub const fn admit(stated: bool, enabled: bool) -> Result<(), AtomicTxError> {
    if stated && !enabled {
        Err(AtomicTxError::PolicyOff)
    } else {
        Ok(())
    }
}

/// [`admit`] by the `multi-route-atomic-tx` policy of `policy`, the snapshot of the session the
/// publish is made on: the call an entry point that holds that snapshot makes.
pub const fn admit_by(
    stated: bool,
    policy: &crate::policy::SessionPolicy,
) -> Result<(), AtomicTxError> {
    admit(stated, policy.multi_route_atomic_tx())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The verdict of a pass whose faces answered `rooms`, `expected` of them found.
    fn decide_set(rooms: &[LegRoom], expected: usize) -> SetVerdict {
        rooms
            .iter()
            .copied()
            .collect::<Rooms>()
            .decide_set(expected)
    }

    /// A pass keeps a count and what it found of the links, whichever link answered it: a link
    /// with no room stays noted once another had some. Turned red by an answer that overwrites the
    /// ones before it, or one not counted.
    #[test]
    fn a_pass_keeps_what_every_link_answered() {
        let mut rooms = Rooms::default();
        assert_eq!((rooms.asked(), rooms.is_short()), (0, false));
        rooms.note(LegRoom::NoRoom);
        rooms.note(LegRoom::Granted);
        assert_eq!((rooms.asked(), rooms.is_short()), (2, true));
        assert_eq!(rooms.decide(), AllOrNone::Abort);
        rooms.note(LegRoom::Absent);
        assert_eq!(rooms.decide_set(3), SetVerdict::Missing);
    }

    /// Every face of the set promised room: committed; one fewer face asked than the take found,
    /// or a face that takes no part, is missing whatever room the rest had, before a face short
    /// of room is read; a face short of room alone is short; a set the take found no face for
    /// commits with nothing to send. Turned red by a verdict that commits with a face missing
    /// (`self.asked < expected` dropped), or reads a missing face as short, which would wait
    /// for room a lost link never makes.
    #[test]
    fn a_set_commits_only_with_every_face_of_it_promising_room() {
        use LegRoom::{Absent, Granted, NoRoom};
        assert_eq!(decide_set(&[Granted, Granted], 2), SetVerdict::Commit);
        assert_eq!(decide_set(&[Granted], 2), SetVerdict::Missing);
        assert_eq!(decide_set(&[Granted, Absent], 2), SetVerdict::Missing);
        assert_eq!(
            decide_set(&[NoRoom, Absent], 2),
            SetVerdict::Missing,
            "a lost face is read before a short one"
        );
        assert_eq!(
            decide_set(&[NoRoom], 2),
            SetVerdict::Missing,
            "a face not asked is missing though another is short"
        );
        assert_eq!(decide_set(&[Granted, NoRoom], 2), SetVerdict::Short);
        assert_eq!(
            decide_set(&[Granted, Granted, Granted], 2),
            SetVerdict::Commit,
            "a node reached by a face come up since"
        );
        assert_eq!(decide_set(&[], 0), SetVerdict::Commit);
    }

    #[test]
    fn one_link_without_room_aborts_the_publish_whichever_it_is() {
        assert_eq!(
            decide(&[LegRoom::Granted, LegRoom::NoRoom, LegRoom::Granted]),
            AllOrNone::Abort
        );
        assert_eq!(decide(&[LegRoom::NoRoom]), AllOrNone::Abort);
        assert_eq!(
            decide(&[LegRoom::Absent, LegRoom::NoRoom]),
            AllOrNone::Abort,
            "an absent link does not hide the one that had no room"
        );
    }

    #[test]
    fn every_link_granted_commits_and_an_absent_link_owes_nothing() {
        assert_eq!(
            decide(&[LegRoom::Granted, LegRoom::Granted]),
            AllOrNone::Commit
        );
        assert_eq!(
            decide(&[LegRoom::Granted, LegRoom::Absent]),
            AllOrNone::Commit
        );
    }

    #[test]
    fn a_publish_with_no_link_taking_part_commits() {
        assert_eq!(decide(&[]), AllOrNone::Commit);
        assert_eq!(
            decide(&[LegRoom::Absent, LegRoom::Absent]),
            AllOrNone::Commit
        );
    }

    #[test]
    fn a_publish_that_does_not_state_it_is_admitted_whatever_the_policy() {
        assert_eq!(admit(false, false), Ok(()));
        assert_eq!(admit(false, true), Ok(()));
        assert_eq!(
            admit_by(false, &crate::policy::SessionPolicy::defaults()),
            Ok(())
        );
    }

    #[test]
    fn the_atomic_form_needs_the_policy_on() {
        assert_eq!(admit(true, false), Err(AtomicTxError::PolicyOff));
        assert_eq!(admit(true, true), Ok(()));
        let defaults = crate::policy::SessionPolicy::defaults();
        assert_eq!(
            admit_by(true, &defaults).is_ok(),
            defaults.multi_route_atomic_tx()
        );
    }

    /// The snapshot the atomic form is asked with decides, not the build.
    #[test]
    fn the_atomic_form_is_admitted_by_the_snapshot_it_is_asked_with() {
        use crate::policy::{MultiRouteAtomicTx, SessionPolicy};
        use crate::policy_binding::PolicyValue;
        assert_eq!(admit_by(false, &SessionPolicy::defaults()), Ok(()));
        if MultiRouteAtomicTx::DOMAIN.is_singleton() {
            return;
        }
        let mut on = SessionPolicy::defaults();
        on.select_multi_route_atomic_tx(MultiRouteAtomicTx::On)
            .expect("the domain holds both values");
        let mut off = on;
        off.select_multi_route_atomic_tx(MultiRouteAtomicTx::Off)
            .expect("the domain holds both values");
        assert_eq!(admit_by(true, &on), Ok(()));
        assert_eq!(admit_by(true, &off), Err(AtomicTxError::PolicyOff));
    }

    #[test]
    fn the_refusal_says_what_it_is() {
        use core::fmt::Write as _;

        struct Sink(usize);
        impl core::fmt::Write for Sink {
            fn write_str(&mut self, s: &str) -> core::fmt::Result {
                self.0 += s.len();
                Ok(())
            }
        }
        let mut sink = Sink(0);
        write!(sink, "{}", AtomicTxError::PolicyOff).expect("a sink does not fail");
        assert!(sink.0 > 0, "the refusal has a message");
        let as_error: &dyn core::error::Error = &AtomicTxError::PolicyOff;
        assert!(as_error.source().is_none());
    }
}
