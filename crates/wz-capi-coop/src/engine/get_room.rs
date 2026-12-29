// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Whether a subscriber's machine waits for a row of the table of gets: one get of a column was
//! refused for want of a row (`Session::issue_get`), which its machine asks again once told that
//! there is room (`Session::tell_get_room`).
//!
//! The wait is the bookkeeping's: a get that leaves the table owes it at once, and the refused
//! get's own deadline is the latest it comes, so a machine waits no longer for a row than the get
//! would have waited for its answers. The bookkeeping tells the machines, and not the thread the
//! get left on: that thread may stand inside a walk of another column, and two that waited for each
//! other's turn there would never end.
//!
//! A machine whose get has no node to ask, or whose node went before it answered, is told the same
//! way once the session reaches one more (`Session::awaits_node`, `Session::awaits_node_after`),
//! however long that takes.

/// When the session's columns are next told of room for a get.
pub(super) struct GetRoom {
    /// The instant they are told by, or one of the two words that are none.
    due_us: u64,
    /// The nodes the session came to reach so far ([`Self::nodes_came`]).
    nodes: u32,
    /// Whether a column waits for a node to ask.
    awaits_node: bool,
    /// Whether what an open that waits for its links waits for has not come yet, whether or not
    /// this session's open waited for it ([`Self::opened`]). Once it came it never stands again:
    /// a dial made anew is not of the opening.
    #[cfg(feature = "listen")]
    opening: bool,
}

impl GetRoom {
    /// No column waits.
    const NONE: u64 = u64::MAX;
    /// A get left the table since a column was refused.
    const CAME: u64 = 0;

    pub(super) const fn new() -> Self {
        Self {
            due_us: Self::NONE,
            nodes: 0,
            awaits_node: false,
            #[cfg(feature = "listen")]
            opening: true,
        }
    }

    /// Whether the session's opening stands.
    #[cfg(feature = "listen")]
    pub(super) fn opens(&self) -> bool {
        self.opening
    }

    /// The session's opening is over: each of its first dials came to a link or to none.
    #[cfg(feature = "listen")]
    pub(super) fn opened(&mut self) {
        self.opening = false;
    }

    /// The number a face keeps of the node its link just came to ([`Self::node_came`]), by which
    /// the nodes of the session's opening are asked in the order they came: zero for one that came
    /// once that was over, and for the one node in a word's count that is numbered so.
    #[cfg(feature = "listen")]
    pub(super) fn number_in_opening(&self) -> u32 {
        if self.opening {
            self.nodes
        } else {
            0
        }
    }

    /// A column that was answered every node of the opening that came asks for the next: whether
    /// one may come still, told as it comes.
    #[cfg(feature = "listen")]
    pub(super) fn awaits_opening(&mut self) -> bool {
        self.awaits_node |= self.opening;
        self.opening
    }

    /// A column has no node to ask: it is told once there is one.
    pub(super) fn awaits_node(&mut self) {
        self.awaits_node = true;
    }

    /// How many nodes the session came to reach, a word that wraps: only its moving is read.
    pub(super) fn nodes_came(&self) -> u32 {
        self.nodes
    }

    /// A column asks whether a node came since [`Self::nodes_came`] answered `since`: whether it
    /// waits for the next, told as it comes.
    pub(super) fn awaits_node_after(&mut self, since: u32) -> bool {
        let waits = self.nodes == since;
        self.awaits_node |= waits;
        waits
    }

    /// The session reaches one node more: whether a column waits for that.
    pub(super) fn node_came(&mut self) -> bool {
        self.nodes = self.nodes.wrapping_add(1);
        let waits = core::mem::take(&mut self.awaits_node);
        if waits {
            self.due_us = Self::CAME;
        }
        waits
    }

    /// A column's get was refused, which would have ended by `due_us` when it had a deadline: the
    /// columns that wait are told no later than the last of theirs. Room that came and was not
    /// told yet stays so.
    pub(super) fn refused(&mut self, due_us: Option<u64>) {
        // Neither of the two words that are no instant.
        let due_us = due_us
            .unwrap_or(Self::NONE)
            .clamp(Self::CAME + 1, Self::NONE - 1);
        self.due_us = match self.due_us {
            Self::NONE => due_us,
            Self::CAME => Self::CAME,
            stands => stands.max(due_us),
        };
    }

    /// A get left the table: whether a column waits for that.
    pub(super) fn left(&mut self) -> bool {
        let waits = self.due_us != Self::NONE;
        if waits {
            self.due_us = Self::CAME;
        }
        waits
    }

    /// The instant the columns are told by, in microseconds of the session's clock; `None` when
    /// none waits.
    pub(super) fn due_us(&self) -> Option<u64> {
        (self.due_us != Self::NONE).then_some(self.due_us)
    }

    /// What the columns are to be told at `now_us`, none waiting after: `false` when a get left
    /// the table, `true` when none did and the wait is over; `None` when there is nothing to tell.
    pub(super) fn take(&mut self, now_us: u64) -> Option<bool> {
        if self.due_us == Self::NONE || self.due_us > now_us {
            return None;
        }
        Some(core::mem::replace(&mut self.due_us, Self::NONE) != Self::CAME)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Nothing is told while no column waits, whatever gets leave. Turned red by a get's end that
    /// owes the bookkeeping where nobody was refused.
    #[test]
    fn nothing_is_told_while_no_column_waits() {
        let mut room = GetRoom::new();
        assert!(!room.left());
        assert_eq!(room.due_us(), None);
        assert_eq!(room.take(u64::MAX), None);
    }

    /// A get that leaves tells the columns at once, once. Turned red by a wait left standing after
    /// it was told, which would walk the columns at every service.
    #[test]
    fn a_get_that_leaves_is_told_at_once_and_once() {
        let mut room = GetRoom::new();
        room.refused(Some(9_000));
        assert_eq!(room.take(8_999), None, "CONTROL: no get left");
        assert!(room.left());
        assert_eq!(room.due_us(), Some(0));
        room.refused(Some(20_000));
        assert_eq!(room.due_us(), Some(0), "room that came is still told");
        assert_eq!(room.take(1), Some(false));
        assert_eq!(room.take(u64::MAX), None);
        assert!(!room.left());
    }

    /// With no get leaving, the wait ends at the latest of the refused gets' own deadlines, told
    /// apart from room; a get of no deadline waits for room alone. Turned red by the earliest
    /// deadline, which gives up a history asked for later, or a wait that says room came.
    #[test]
    fn a_wait_ends_at_the_last_refused_gets_deadline() {
        let mut room = GetRoom::new();
        room.refused(Some(5_000));
        room.refused(Some(9_000));
        room.refused(Some(7_000));
        assert_eq!(room.due_us(), Some(9_000));
        assert_eq!(room.take(8_999), None);
        assert_eq!(room.take(9_000), Some(true));
        room.refused(None);
        assert_eq!(room.take(u64::MAX - 2), None);
        assert!(room.left());
    }

    /// A column that waits for a node is told at once and once as one comes, whatever a refused
    /// get's deadline ended before; a node that comes while none waits owes nothing. Turned red by a
    /// wait for a node a deadline ends, or by a node's coming that tells nobody.
    #[test]
    fn a_node_that_comes_is_told_to_who_waited_for_it() {
        let mut room = GetRoom::new();
        assert!(!room.node_came(), "CONTROL: nobody waits");
        assert_eq!(room.due_us(), None);
        room.awaits_node();
        assert_eq!(room.take(u64::MAX), None, "no node came");
        room.refused(Some(5_000));
        assert_eq!(room.take(5_000), Some(true));
        assert!(room.node_came());
        assert_eq!(room.take(0), Some(false));
        assert!(!room.node_came(), "told once");
        assert_eq!(room.due_us(), None);
    }

    /// A column whose node went waits for the next to come and for none that came before it asked,
    /// two columns that count from different nodes each by its own. Turned red by a count that a
    /// node's coming does not move, or by a wait noted for a column that is answered no.
    #[test]
    fn a_node_that_came_since_is_waited_for_no_more() {
        let mut room = GetRoom::new();
        let first = room.nodes_came();
        assert!(!room.node_came(), "CONTROL: nobody waits");
        assert!(!room.awaits_node_after(first), "it came already");
        assert!(!room.node_came(), "a column answered no waits for nothing");
        let since = room.nodes_came();
        assert!(room.awaits_node_after(since));
        assert_eq!(room.due_us(), None);
        assert!(room.node_came());
        assert_eq!(room.due_us(), Some(0));
        assert!(!room.awaits_node_after(since));
    }

    /// A node that comes while the opening stands is numbered by its coming and one that comes
    /// after is not, and a column waits for the next while it stands alone. Turned red by a number
    /// given past the opening, or by a wait that outlives it.
    #[cfg(feature = "listen")]
    #[test]
    fn a_node_is_numbered_while_the_opening_stands() {
        let mut room = GetRoom::new();
        assert!(!room.node_came(), "CONTROL: nobody waits");
        assert_eq!(room.number_in_opening(), 1);
        assert!(room.awaits_opening());
        assert!(room.node_came());
        assert_eq!(room.number_in_opening(), 2);
        room.opened();
        assert!(!room.awaits_opening());
        assert!(!room.node_came(), "a column answered no waits for nothing");
        assert_eq!(room.number_in_opening(), 0);
    }
}
