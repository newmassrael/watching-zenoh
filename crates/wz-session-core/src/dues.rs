// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! When a thing that waits is due, by the two rules every due of a session is counted by.
//!
//! A deadline, which lets at least its wait pass, is counted from the end of the unit the clock's
//! reading names ([`deadline_after`]). A tick, which repeats, is counted from the end of the tick
//! before it and not from its judge ([`next_due`]), so a judge's lateness moves its own tick and
//! none after it. A gap kept between two sends, as the pace of a declaration replay is, is neither:
//! it is counted from the send.

/// The end of the unit `now` names. A reading names the unit that has begun, and what it is read
/// for may have happened anywhere in it, so a wait counted from the reading itself would end up to
/// a unit before it has passed.
pub fn reading_end(now: u64) -> u64 {
    now.saturating_add(1)
}

/// The first reading at which at least `wait` has passed since the reading `now`, wherever in its
/// unit that was: less than two units later than the wait itself ends.
pub fn deadline_after(now: u64, wait: u64) -> u64 {
    reading_end(now).saturating_add(wait)
}

/// When the tick after the one due at `due` begins, its judge come at `now`, no earlier than
/// `due`: where the one before ended. Ticks begun at their judge would drift by each judge's
/// lateness, and a peer that counts whole windows would then find one with a tick too few. A judge
/// a whole `interval` late slept through ticks, which are not made up for in a burst: the next
/// begins where it stands.
#[inline]
pub fn tick_start(due: u64, now: u64, interval: u64) -> u64 {
    if now.saturating_sub(due) < interval {
        due
    } else {
        now
    }
}

/// When the tick after the one due at `due` ends, its judge come at `now`: `interval` after
/// [`tick_start`], or after `now` where `due` is 0, which a holder keeps for a tick owed at once.
#[inline]
pub fn next_due(due: u64, now: u64, interval: u64) -> u64 {
    let start = if due == 0 {
        now
    } else {
        tick_start(due, now, interval)
    };
    start.saturating_add(interval)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A deadline is never read as come before its wait has passed, and is at most two units later
    /// than it, wherever in a unit the wait began. Turned red by a deadline counted from the
    /// reading itself.
    #[test]
    fn a_deadline_lets_its_whole_wait_pass_wherever_in_a_unit_it_began() {
        for wait in [0u64, 1, 250] {
            for place in 0..1_000u64 {
                let began = 7_000 + place;
                let due = deadline_after(began / 1_000, wait) * 1_000;
                let passed = began + wait * 1_000;
                assert!(
                    (passed..passed + 2_000).contains(&due),
                    "a wait of {wait} begun at {began}: due at {due}"
                );
            }
        }
        assert_eq!(deadline_after(u64::MAX, 5), u64::MAX, "no wrap at the end");
    }

    /// Ticks judged late, each by less than an interval, end where ticks judged on time would.
    /// Turned red by a tick begun at its judge.
    #[test]
    fn a_judges_lateness_moves_no_tick_after_its_own() {
        const INTERVAL: u64 = 10;
        for late in 0..INTERVAL {
            let mut due = 3 * INTERVAL;
            for tick in 4..40 {
                due = next_due(due, due + late, INTERVAL);
                assert_eq!(due, tick * INTERVAL, "judged {late} late");
            }
        }
    }

    /// A judge a whole interval late or more is owed one tick for all it slept through, the next a
    /// whole interval from it, and one owed at once begins at its judge however early in the clock.
    /// Turned red by a tick that begins where the one before ended however late its judge, and by
    /// one that counts the tick owed at once from the clock's start.
    #[test]
    fn a_judge_an_interval_late_begins_the_next_tick_where_it_stands() {
        assert_eq!(next_due(100, 109, 10), 110, "CONTROL: less than one late");
        assert_eq!(next_due(100, 110, 10), 120);
        assert_eq!(next_due(100, 175, 10), 185);
        assert_eq!(next_due(0, 4, 10), 14, "owed at once");
        assert_eq!(tick_start(0, 4, 10), 0, "a tick that ended at the start");
        assert_eq!(next_due(100, u64::MAX, 10), u64::MAX, "no wrap at the end");
    }
}
