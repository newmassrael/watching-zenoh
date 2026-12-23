// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Where the message lists stood when a fold stopped, and where they stand now.
//!
//! What a fold keeps between calls names a message list by its place in
//! `Dissection::message_lists_with_origin`, and a session's side by the token
//! `crate::node::SessionGrouping` hands out in the order of the lists. Both
//! move when a flow appears in front of one the fold has taken messages of: the
//! stream flows stand before the datagram flows, so a TCP connection that
//! follows a scouting exchange moves every datagram list. Neither is what the
//! list IS. That is its flow and its producer, which a capture never changes, so
//! a kept state goes on by having its places read under that name
//! (`crate::list_continuations`) and renamed here.
//!
//! A renaming keeps the order of the lists: a list that stood before another
//! still does. So a table keyed by a list first is still in order once its keys
//! are renamed in place, and only a table keyed by a session's token, whose
//! order may turn, is made again.

use alloc::collections::BTreeMap;
use alloc::vec::Vec;

use crate::agg::SpaceOwner;

/// The place each list and the token each session's side has now, by the one it
/// had when a fold stopped.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ListMoves {
    /// Per list by its old place, its place now, ascending; empty when every
    /// list stands where it stood.
    lists: Vec<usize>,
    /// Per old token of a session's side, its token now; empty when every token
    /// stands.
    sessions: BTreeMap<usize, usize>,
}

impl ListMoves {
    /// The moves of the `had` lists a fold stopped at, from which of them each
    /// list of now continues ([`crate::list_continuations`]).
    pub(crate) fn of(continues: &[Option<usize>], had: usize) -> Self {
        let mut lists: Vec<usize> = (0..had).collect();
        for (now, was) in continues.iter().enumerate() {
            if let Some(place) = was.and_then(|was| lists.get_mut(was)) {
                *place = now;
            }
        }
        if lists.iter().enumerate().all(|(was, now)| was == *now) {
            lists.clear();
        }
        Self {
            lists,
            sessions: BTreeMap::new(),
        }
    }

    /// These moves, with what the sides' tokens became; `None` when two sides
    /// that had different tokens have one now, or one has two, which is another
    /// grouping of the sessions and not a renaming.
    pub(crate) fn with_sessions(
        mut self,
        renamed: impl IntoIterator<Item = (SpaceOwner, SpaceOwner)>,
    ) -> Option<Self> {
        let mut sessions = BTreeMap::new();
        for (was, now) in renamed {
            match (was, now) {
                (SpaceOwner::Session(was), SpaceOwner::Session(now)) => {
                    if *sessions.entry(was).or_insert(now) != now {
                        return None;
                    }
                }
                (was, now) if self.owner(was) == now => {}
                _ => return None,
            }
        }
        let taken: alloc::collections::BTreeSet<usize> = sessions.values().copied().collect();
        if taken.len() != sessions.len() {
            return None;
        }
        if sessions.iter().any(|(was, now)| was != now) {
            self.sessions = sessions;
        }
        Some(self)
    }

    /// Whether every list and every token stands, so there is nothing to rename.
    pub(crate) fn stand(&self) -> bool {
        self.lists_stand() && self.sessions.is_empty()
    }

    /// Whether every list stands where it stood.
    pub(crate) fn lists_stand(&self) -> bool {
        self.lists.is_empty()
    }

    /// Where the list that stood at `was` stands now.
    pub(crate) fn list(&self, was: usize) -> usize {
        self.lists.get(was).copied().unwrap_or(was)
    }

    /// What names now the id space `was` named.
    pub(crate) fn owner(&self, was: SpaceOwner) -> SpaceOwner {
        match was {
            SpaceOwner::Session(token) => {
                SpaceOwner::Session(self.sessions.get(&token).copied().unwrap_or(token))
            }
            SpaceOwner::Flow { list, side } => SpaceOwner::Flow {
                list: self.list(list),
                side,
            },
        }
    }

    /// The token now of the anchor space `was` named, as
    /// `crate::agg::ThroughputTable::observe_frame_where` composes it: 0 for the
    /// packet space every list shares, and otherwise one per list and direction.
    pub(crate) fn anchor_space(&self, was: usize) -> usize {
        match was.checked_sub(1) {
            None => 0,
            Some(at) => 1 + self.list(at / 2) * 2 + at % 2,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn flow(list: usize, side: usize) -> SpaceOwner {
        SpaceOwner::Flow { list, side }
    }

    #[test]
    fn a_list_and_what_is_named_by_it_follow_the_list() {
        // Two lists; one more came to stand between them.
        let moves = ListMoves::of(&[Some(0), None, Some(1)], 2);
        assert!(!moves.stand());
        assert!(!moves.lists_stand());
        assert_eq!([moves.list(0), moves.list(1)], [0, 2]);
        assert_eq!(moves.owner(flow(1, 1)), flow(2, 1));
        // The packet space, then each list's two directions.
        let spaces = [0, 1, 2, 3, 4].map(|space| moves.anchor_space(space));
        assert_eq!(spaces, [0, 1, 2, 5, 6]);
    }

    #[test]
    fn a_list_that_appears_behind_the_others_moves_nothing() {
        let moves = ListMoves::of(&[Some(0), Some(1), None], 2);
        assert!(moves.stand());
        assert_eq!(moves, ListMoves::default());
        assert_eq!(moves.anchor_space(4), 4);
    }

    #[test]
    fn a_session_named_before_another_renames_its_tokens() {
        let side = SpaceOwner::Session;
        let moves = ListMoves::of(&[Some(0), Some(1)], 2)
            .with_sessions([(side(0), side(2)), (side(1), side(3)), (side(0), side(2))])
            .expect("a renaming");
        assert!(moves.lists_stand());
        assert!(!moves.stand());
        assert_eq!(moves.owner(side(1)), side(3));
        assert_eq!(moves.owner(flow(1, 0)), flow(1, 0));
        // Tokens that all stand leave nothing to rename.
        let stood = ListMoves::default().with_sessions([(side(0), side(0))]);
        assert!(stood.expect("a renaming").stand());
    }

    #[test]
    fn a_side_that_split_or_joined_another_is_not_a_renaming() {
        let side = SpaceOwner::Session;
        let refused = |renamed: &[(SpaceOwner, SpaceOwner)]| {
            ListMoves::default()
                .with_sessions(renamed.iter().copied())
                .is_none()
        };
        assert!(refused(&[(side(0), side(1)), (side(0), side(2))]), "split");
        assert!(refused(&[(side(0), side(2)), (side(1), side(2))]), "joined");
        assert!(
            refused(&[(flow(0, 0), side(0))]),
            "a lone flow's, then a session's"
        );
        assert!(refused(&[(flow(0, 0), flow(1, 0))]), "another list's");
        assert!(!refused(&[(flow(0, 0), flow(0, 0))]));
    }
}
