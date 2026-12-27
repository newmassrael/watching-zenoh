// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The CURRENT half of what a face asked, and the answers a frame of it puts off
//! (`repeated-current-interest` at `answer-once`): each to the frame's end, so that the next
//! interest of its id stands beside it or takes its place before any of it is sent. The same rule
//! holds past the frame for an answer that waits for a gateway (`PendingCurrentInterests`).

use alloc::string::String;
use alloc::vec::Vec;

use wz_session_core::limits::SessionLimits;
use wz_session_core::policy::{RepeatedCurrentInterest, SessionPolicy};
use wz_session_core::policy_binding::PolicyValue;

/// Whether a node of `policy` answers once what is asked again under an id whose answer is not
/// done. `false` whatever the snapshot in a build whose domain leaves `answer-once` out.
pub(crate) fn answers_once(policy: &SessionPolicy) -> bool {
    RepeatedCurrentInterest::DOMAIN.contains_index(RepeatedCurrentInterest::AnswerOnce as usize)
        && policy.repeated_current_interest() == RepeatedCurrentInterest::AnswerOnce
}

/// What an interest asks for: its kinds, whether its answers stand for all they match
/// (as admitted: cleared where the dispatcher clears it), and its key, resolved when it was read;
/// `None` asks for every key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct InterestAsk {
    pub(crate) subscribers: bool,
    pub(crate) queryables: bool,
    pub(crate) tokens: bool,
    pub(crate) aggregate: bool,
    pub(crate) target: Option<String>,
}

/// The CURRENT half of an interest a face sent, still to be answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AskedNow {
    pub(crate) interest_id: u64,
    pub(crate) ask: InterestAsk,
    /// Whether the node keeps the interest for what is declared later: what it is told now is then
    /// told under the ids the later ends name.
    pub(crate) future: bool,
}

/// The answers the frame a face reads puts off to its end, in the order they were asked: none
/// under `answer-each`.
pub(super) struct PutOffAnswers {
    once: bool,
    /// How many may be put off: what one is searched among, and one write of the tables answers.
    most: usize,
    asked: Vec<AskedNow>,
}

impl PutOffAnswers {
    /// Of a node of `policy` and `limits`: as many are put off as a session of them puts off, and
    /// no more than `held`, which one write of the tables applies.
    pub(super) fn of(policy: &SessionPolicy, limits: &SessionLimits, held: usize) -> Self {
        let most = limits.max_inbound_sub_interests().most();
        Self {
            once: answers_once(policy),
            most: most.map_or(held, |most| most.min(held)),
            asked: Vec::new(),
        }
    }

    /// Hear the interest `id` of the frame, `asked` its CURRENT half if it has one: what is to be
    /// answered as it is read, which is `asked` where nothing is put off or no place is left for
    /// it. One that asks what the answer put off under its id asks leaves that one standing; one
    /// that asks otherwise takes its place, and one that asks nothing now lets it go.
    pub(super) fn hear(&mut self, id: u64, asked: Option<AskedNow>) -> Option<AskedNow> {
        if !self.once {
            return asked;
        }
        let at = self.asked.iter().position(|held| held.interest_id == id);
        match (at, asked) {
            (Some(at), Some(asked)) => {
                let held = &mut self.asked[at];
                if held.ask == asked.ask {
                    held.future |= asked.future;
                } else {
                    *held = asked;
                }
                None
            }
            (Some(at), None) => {
                self.asked.remove(at);
                None
            }
            (None, Some(asked)) if self.asked.len() < self.most => {
                self.asked.push(asked);
                None
            }
            (None, asked) => asked,
        }
    }

    /// The answers put off, let go of here.
    pub(super) fn take(&mut self) -> Vec<AskedNow> {
        core::mem::take(&mut self.asked)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(id: u64, target: &str, future: bool) -> AskedNow {
        AskedNow {
            interest_id: id,
            ask: InterestAsk {
                subscribers: true,
                queryables: false,
                tokens: false,
                aggregate: false,
                target: Some(target.into()),
            },
            future,
        }
    }

    fn put_off(once: bool) -> PutOffAnswers {
        PutOffAnswers {
            once,
            most: 3,
            asked: Vec::new(),
        }
    }

    /// `answer-each` puts nothing off: each is handed back to be answered as it is read.
    #[test]
    fn each_is_answered_as_it_is_read_where_none_is_put_off() {
        let mut each = put_off(false);
        for _ in 0..2 {
            assert_eq!(
                each.hear(7, Some(asked(7, "a", false))),
                Some(asked(7, "a", false))
            );
        }
        assert_eq!(each.hear(7, None), None);
        assert_eq!(each.take(), []);
    }

    /// The same ask stands once, kept for later if either is; another key takes its place; an
    /// interest that asks nothing now lets it go; and another id is beside it.
    #[test]
    fn an_id_asked_again_is_held_once_as_the_last_of_it_asks() {
        let mut once = put_off(true);
        assert_eq!(once.hear(7, Some(asked(7, "a", true))), None);
        assert_eq!(once.hear(8, Some(asked(8, "a", false))), None);
        assert_eq!(once.hear(7, Some(asked(7, "a", false))), None);
        assert_eq!(once.take(), [asked(7, "a", true), asked(8, "a", false)]);

        assert_eq!(once.hear(7, Some(asked(7, "a", true))), None);
        assert_eq!(once.hear(7, Some(asked(7, "b", false))), None);
        assert_eq!(once.take(), [asked(7, "b", false)]);

        assert_eq!(once.hear(7, Some(asked(7, "a", false))), None);
        assert_eq!(once.hear(7, None), None);
        assert_eq!(once.take(), []);
    }

    /// One past the places is handed back to be answered as it is read, and one of an id held
    /// still takes the place of its own.
    #[test]
    fn one_no_place_is_left_for_is_answered_as_it_is_read() {
        let mut once = put_off(true);
        for id in 0..3 {
            assert_eq!(once.hear(id, Some(asked(id, "a", false))), None);
        }
        assert_eq!(
            once.hear(3, Some(asked(3, "a", false))),
            Some(asked(3, "a", false))
        );
        assert_eq!(once.hear(0, Some(asked(0, "b", false))), None);
        assert_eq!(once.take().len(), 3);
    }

    /// As many are put off as the node's limit of kept interests states, and as many as are asked
    /// for where it states none or more.
    #[test]
    fn as_many_are_put_off_as_the_limits_state() {
        use wz_session_core::limit_binding::Quota;
        let most = |limit: Quota| {
            let mut limits = SessionLimits::BUILD;
            limits.select_max_inbound_sub_interests(limit).ok()?;
            Some(PutOffAnswers::of(&SessionPolicy::defaults(), &limits, 5).most)
        };
        assert_eq!(most(Quota::at_most(2)).unwrap_or(2), 2);
        assert_eq!(most(Quota::at_most(9)).unwrap_or(5), 5);
        assert_eq!(most(Quota::UNBOUNDED).unwrap_or(5), 5);
    }
}
