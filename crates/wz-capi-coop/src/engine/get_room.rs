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

/// When the session's columns are next told of room for a get.
pub(super) struct GetRoom(u64);

impl GetRoom {
    /// No column waits.
    const NONE: u64 = u64::MAX;
    /// A get left the table since a column was refused.
    const CAME: u64 = 0;

    pub(super) const fn new() -> Self {
        Self(Self::NONE)
    }

    /// A column's get was refused, which would have ended by `due_us` when it had a deadline: the
    /// columns that wait are told no later than the last of theirs. Room that came and was not
    /// told yet stays so.
    pub(super) fn refused(&mut self, due_us: Option<u64>) {
        // Neither of the two words that are no instant.
        let due_us = due_us
            .unwrap_or(Self::NONE)
            .clamp(Self::CAME + 1, Self::NONE - 1);
        self.0 = match self.0 {
            Self::NONE => due_us,
            Self::CAME => Self::CAME,
            stands => stands.max(due_us),
        };
    }

    /// A get left the table: whether a column waits for that.
    pub(super) fn left(&mut self) -> bool {
        let waits = self.0 != Self::NONE;
        if waits {
            self.0 = Self::CAME;
        }
        waits
    }

    /// The instant the columns are told by, in microseconds of the session's clock; `None` when
    /// none waits.
    pub(super) fn due_us(&self) -> Option<u64> {
        (self.0 != Self::NONE).then_some(self.0)
    }

    /// What the columns are to be told at `now_us`, none waiting after: `false` when a get left
    /// the table, `true` when none did and the wait is over; `None` when there is nothing to tell.
    pub(super) fn take(&mut self, now_us: u64) -> Option<bool> {
        if self.0 == Self::NONE || self.0 > now_us {
            return None;
        }
        Some(core::mem::replace(&mut self.0, Self::NONE) != Self::CAME)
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
}
