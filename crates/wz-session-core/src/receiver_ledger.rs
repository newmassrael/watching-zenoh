// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The one account a sender keeps of those that receive what it writes, and how a receiver divides
//! what it can hold among those that send to it. A link is the account with one row, a group the
//! account with one for each member: the same bodies serve both.
//!
//! A receiver lets a sender write up to a LIMIT, a cumulative count that never falls (RFC 9000, 4.1
//! and 4.2), of bytes on a stream and of frames where datagrams may be lost. A sender writes only what
//! every receiver it counts has let it. One that has not taken, within the wait of the send that found
//! no room, all that was written as the wait began is LEFT BEHIND: such sends wait for it no more until
//! its limit covers what was written. Its row stands until its lease ends it. The method is
//! receiver-driven credit (Homa, SIGCOMM 2018), and going on without a receiver that is too slow is
//! what TFMCC says of one (RFC 4654, 3.3). `docs/formal/receiver-ledger` holds the model, whose steps
//! the bodies here are: `Send` ([`may_write`], [`went_past`]), `Tick` and `Leave` ([`wait`]), what a
//! sender does with `Report` ([`ReceiverRow::told`]), `Expire` ([`ReceiverRow::ends`]), what a
//! receiver does in `Turn` ([`SenderRow::took_in`], [`SenderRow::says`]) and `Limits` ([`share`]).
//!
//! Every count is of 32 bits and wraps. Two are compared by the ring half they lie in, which holds as
//! no window is wider than [`WINDOW_MOST`]. A row is written under its owner's hold; what a writer looks
//! at without one is the least of the limits ([`least_limit`]), one word it compares.

use core::num::NonZeroU64;

pub mod said;

pub use said::Report;

/// The widest window a receiver may give: a quarter of the ring, so that what was written, what was
/// passed and the limit always lie in one half of it.
pub const WINDOW_MOST: u32 = 1 << 30;

/// Whether `count` is at `mark` or past it, of counts that wrap.
const fn reaches(count: u32, mark: u32) -> bool {
    count.wrapping_sub(mark) < 1 << 31
}

/// The one of two counts that is ahead.
const fn ahead(one: u32, other: u32) -> u32 {
    if reaches(one, other) {
        one
    } else {
        other
    }
}

/// Whether a write that ends at `end` is let by `limit`: the one compare a write makes where nothing
/// holds it, of [`least_limit`].
#[inline(always)]
pub const fn may_write(limit: u32, end: u32) -> bool {
    reaches(limit, end)
}

/// Which sends a wait is for. Each kind waits by a bound of its own and leaves a receiver behind for
/// itself alone: a message that may be dropped gives up long before one that may not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sends {
    /// Those that may be dropped.
    Droppable,
    /// Those that may not.
    Blocking,
}

impl Sends {
    /// The bit of a row's word that says these left its receiver behind.
    const fn left(self) -> u32 {
        match self {
            Self::Droppable => 1 << 29,
            Self::Blocking => 1 << 28,
        }
    }
}

/// A send that found no room: where it would end, how far its lane has written, how long its like may
/// wait, and the time.
#[derive(Clone, Copy, Debug)]
pub struct Held {
    /// The count the lane would reach by it.
    pub end: u32,
    /// The count the lane has reached.
    pub written: u32,
    /// Its kind.
    pub sends: Sends,
    /// How long its kind waits for a receiver, `u64::MAX` for ever. Zero waits for none and counts who
    /// is behind, which is all that a session that counts and never holds does.
    pub limit_us: u64,
    /// The session's clock.
    pub now_us: u64,
}

/// What a send that found no room is to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Every receiver counted has let it.
    Goes,
    /// It waits for none, and one or more it goes past: they were waited for as long as they are. A
    /// link's peer is its only receiver, so nothing is written there; a group writes on to the others,
    /// or refuses, as its session chose.
    GoesPast,
    /// It waits: for a report, for as long as this at most.
    Waits(NonZeroU64),
}

/// A receiver, as a sender counts it. A row of zeroes is of one that said no limit: it is not counted,
/// and holds nobody.
#[derive(Clone, Copy, Debug, Default)]
pub struct ReceiverRow {
    /// How far it has passed: what it took, and what it skipped as lost.
    passed: u32,
    /// How much past that it lets the sender write.
    window: u32,
    /// Of a link's peer the messages its program took, of a group's member and of a datagram link's
    /// peer the frames lost to it.
    took: u32,
    /// What was written as the wait for it began, while that wait's clock stands.
    mark: u32,
    /// Whether it is counted, who left it behind, and the clock of the wait: when it began, less what
    /// was waited before, where a send waits now ([`Self::WAITED`]), and else how long was waited. In
    /// milliseconds; the clock of a wait stands where either is so.
    word: u32,
    /// How many units were written past its limit.
    past: u32,
}

impl ReceiverRow {
    const COUNTED: u32 = 1 << 31;
    const WAITED: u32 = 1 << 30;
    const LEFT: u32 = Sends::Droppable.left() | Sends::Blocking.left();
    /// The bits of a time, three days of milliseconds: no bounded wait lasts one, and a wait with no
    /// bound reads none.
    const TIME: u32 = (1 << 28) - 1;

    /// The row of a receiver that said it lets `window` be written past `at`, the count its account
    /// begins at. One that says a window of nothing, or a wider one than any may be, is not counted.
    pub const fn begins(at: u32, window: u32) -> Self {
        let counted = window != 0 && window <= WINDOW_MOST;
        Self {
            passed: at,
            window: if counted { window } else { 0 },
            took: 0,
            mark: 0,
            word: if counted { Self::COUNTED } else { 0 },
            past: 0,
        }
    }

    /// Its lease ended, and with it the row. Nothing else ends one: a receiver left behind keeps its
    /// row, by which it is counted again.
    pub fn ends(&mut self) {
        *self = Self::default();
    }

    /// Whether it said a limit.
    pub const fn is_counted(&self) -> bool {
        self.word & Self::COUNTED != 0
    }

    /// Whether `sends` left it behind and wait for it no more.
    pub const fn is_left_by(&self, sends: Sends) -> bool {
        self.word & sends.left() != 0
    }

    /// The count it lets the sender reach.
    pub const fn limit(&self) -> u32 {
        self.passed.wrapping_add(self.window)
    }

    /// The count it has passed.
    pub const fn passed(&self) -> u32 {
        self.passed
    }

    /// Of a link's peer the messages its program took; else the frames lost to it.
    pub const fn took(&self) -> u32 {
        self.took
    }

    /// How many units were written past its limit: more than were lost to it, where some still found
    /// room.
    pub const fn past(&self) -> u32 {
        self.past
    }

    /// It said `report` of a lane that has `written` so much: whether the row changed by it. Reports come
    /// late, twice and out of order, so each count only grows. One that passed more than was written is
    /// of no such receiver, and is not taken.
    ///
    /// The clock of a wait begins anew where all that was written as it began is passed, and not
    /// wherever anything is, or a receiver that takes one unit at a time holds its sender for ever. One
    /// left behind is counted again once its limit covers all that was written: what it has not taken
    /// then fits what it holds.
    pub fn told(&mut self, report: Report, written: u32, now_us: u64) -> bool {
        if !self.is_counted() || report.window > WINDOW_MOST || !reaches(written, report.passed) {
            return false;
        }
        let (passed, limit, took) = (self.passed, self.limit(), self.took);
        let let_to = ahead(limit, report.passed.wrapping_add(report.window));
        self.passed = ahead(passed, report.passed);
        self.window = let_to.wrapping_sub(self.passed);
        self.took = ahead(took, report.took);
        let covers = reaches(let_to, written);
        if (self.word & Self::LEFT != 0 && covers) || self.passed_mark() {
            self.word &= if covers {
                Self::COUNTED
            } else {
                Self::COUNTED | Self::LEFT
            };
        } else if covers && let_to != written {
            self.rests(now_us);
        }
        (self.passed, let_to, self.took) != (passed, limit, took)
    }

    /// Whether the clock of a wait stands and all that was written as it began is passed.
    const fn passed_mark(&self) -> bool {
        self.word & (Self::WAITED | Self::TIME) != 0 && reaches(self.passed, self.mark)
    }

    /// How long was waited for it at `now_us`, in milliseconds. A wait's begin is rounded up and its
    /// reading down, so none is found over before it is.
    const fn waited_ms(&self, now_us: u64) -> u32 {
        let time = self.word & Self::TIME;
        if self.word & Self::WAITED == 0 {
            return time;
        }
        let since = ((now_us / 1_000) as u32).wrapping_sub(time) & Self::TIME;
        // Read in the millisecond the begin was rounded up from.
        if since == Self::TIME {
            0
        } else {
            since
        }
    }

    /// No send waits for it now, one that found room or one that gave up being the last: the time until
    /// another does is not the receiver's to answer for.
    pub fn rests(&mut self, now_us: u64) {
        if self.word & Self::WAITED != 0 {
            let waited = self.waited_ms(now_us);
            self.word = (self.word & (Self::COUNTED | Self::LEFT)) | waited;
        }
    }

    /// What `held` is to do for this receiver.
    fn holds(&mut self, held: &Held) -> Verdict {
        if !self.is_counted() || may_write(self.limit(), held.end) {
            return Verdict::Goes;
        }
        if self.is_left_by(held.sends) {
            return Verdict::GoesPast;
        }
        if self.word & (Self::WAITED | Self::TIME) == 0 {
            self.mark = held.written;
        }
        let waited = self.waited_ms(held.now_us);
        let left_us = held
            .limit_us
            .saturating_sub(u64::from(waited).saturating_mul(1_000));
        let Some(left_us) = NonZeroU64::new(left_us) else {
            self.rests(held.now_us);
            self.word |= held.sends.left();
            return Verdict::GoesPast;
        };
        if self.word & Self::WAITED == 0 {
            let began = (held.now_us.div_ceil(1_000) as u32).wrapping_sub(waited) & Self::TIME;
            self.word = (self.word & (Self::COUNTED | Self::LEFT)) | Self::WAITED | began;
        }
        Verdict::Waits(left_us)
    }
}

/// The least of the limits of `rows`, for a lane that has `written` so much: how far it may write with
/// nothing more asked. Where no row is counted it is as far as a count may be ahead, to be asked again
/// once that is written.
pub fn least_limit<'r>(rows: &mut dyn Iterator<Item = &'r ReceiverRow>, written: u32) -> u32 {
    let mut least = WINDOW_MOST as i32;
    for row in rows {
        if row.is_counted() {
            least = least.min(row.limit().wrapping_sub(written) as i32);
        }
    }
    written.wrapping_add(least as u32)
}

/// What `held`, a send past the least of the limits, is to do for `rows`: it waits while one of them has
/// waited for less than its bound, the shortest of what is left. The clocks of all that hold it run at
/// once.
pub fn wait<'r>(rows: &mut dyn Iterator<Item = &'r mut ReceiverRow>, held: &Held) -> Verdict {
    let mut verdict = Verdict::Goes;
    for row in rows {
        verdict = match (verdict, row.holds(held)) {
            (Verdict::Waits(one), Verdict::Waits(other)) => Verdict::Waits(one.min(other)),
            (Verdict::Waits(left), _) | (_, Verdict::Waits(left)) => Verdict::Waits(left),
            (Verdict::GoesPast, _) | (_, Verdict::GoesPast) => Verdict::GoesPast,
            (Verdict::Goes, Verdict::Goes) => Verdict::Goes,
        };
    }
    verdict
}

/// `units` that end at `end` were written though not every one of `rows` had let them.
pub fn went_past<'r>(rows: &mut dyn Iterator<Item = &'r mut ReceiverRow>, end: u32, units: u32) {
    for row in rows {
        if row.is_counted() && !may_write(row.limit(), end) {
            row.past = row.past.wrapping_add(units);
        }
    }
}

/// How much of what is free one of several that share it may take, by the Dynamic Threshold of
/// Choudhury and Hahne (IEEE/ACM Transactions on Networking 6(2), 1998): no more than this many times
/// what stays free. A power of two from an eighth to eight, or nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Borrows {
    /// So many parts one may take,
    takes: u8,
    /// for so many that stay.
    leaves: u8,
}

impl Borrows {
    /// Nothing: each has its floor alone.
    pub const NONE: Self = Self {
        takes: 0,
        leaves: 1,
    };

    /// Two to the `power`, `None` for one outside -3 to 3.
    pub const fn times(power: i8) -> Option<Self> {
        let (takes, leaves) = match power {
            -3 => (1, 8),
            -2 => (1, 4),
            -1 => (1, 2),
            0 => (1, 1),
            1 => (2, 1),
            2 => (4, 1),
            3 => (8, 1),
            _ => return None,
        };
        Some(Self { takes, leaves })
    }
}

/// The most one may hold of a store of which it holds a `floor` of its own and `free` is lent to nobody,
/// what it borrowed itself counted as free: its floor, and so much of the rest that this is `borrows`
/// times what then stays free. So whoever asks first takes no whole store, and one more always finds
/// some.
pub const fn share(floor: u32, borrows: Borrows, free: u32) -> u32 {
    let takes = borrows.takes as u64;
    let parts = takes.saturating_add(borrows.leaves as u64);
    match (free as u64).saturating_mul(takes).checked_div(parts) {
        // A part of what is free, so it fits.
        Some(taken) => floor.saturating_add(taken as u32),
        None => floor,
    }
}

/// What a node lends to those that send to it past the floor of each, whose sum is set apart from it as
/// they are admitted.
#[derive(Clone, Copy, Debug)]
pub struct Pool {
    size: u32,
    lent: u32,
    borrows: Borrows,
}

impl Pool {
    /// `size` to lend, none of it lent.
    pub const fn new(size: u32, borrows: Borrows) -> Self {
        Self {
            size,
            lent: 0,
            borrows,
        }
    }

    /// What is lent to nobody.
    pub const fn free(&self) -> u32 {
        self.size.saturating_sub(self.lent)
    }

    /// What one sender borrows is now `now`, and was `before`.
    fn moves(&mut self, before: u32, now: u32) {
        self.lent = self.lent.saturating_sub(before).saturating_add(now);
    }
}

/// A sender, as a receiver counts what it takes of it.
#[derive(Clone, Copy, Debug, Default)]
pub struct SenderRow {
    /// How far the receiver has passed.
    passed: u32,
    /// The limit it said last.
    limit: u32,
    /// The messages its program took, or the frames it lost, as [`ReceiverRow::took`] says.
    took: u32,
    /// The window it means to keep before the sender.
    window: u32,
}

impl SenderRow {
    /// The row of a sender whose count begins at `at`, and to whom its `floor` was said as the first
    /// window. `window` is what is meant to be kept before it from then on.
    pub const fn begins(at: u32, floor: u32, window: u32) -> Self {
        Self {
            passed: at,
            limit: at.wrapping_add(floor),
            took: 0,
            window,
        }
    }

    /// How much more the sender may write.
    const fn open(&self) -> u32 {
        // A sender that went on without this receiver wrote past its limit.
        if reaches(self.limit, self.passed) {
            self.limit.wrapping_sub(self.passed)
        } else {
            0
        }
    }

    /// The window a report said now gives: the one it means to keep, as far as its share of `pool` goes,
    /// and no less than its `floor` or than what it was given.
    fn next_window(&self, floor: u32, pool: &Pool) -> u32 {
        let open = self.open();
        let most = share(
            floor,
            pool.borrows,
            pool.free().saturating_add(open.saturating_sub(floor)),
        );
        self.window.min(most).max(floor).max(open)
    }

    /// `units` more were passed, and `took` more as [`ReceiverRow::took`] counts them: whether a report
    /// is due, one that gives a quarter of its window anew. What the program took is passed, and what is
    /// known to be lost; what only came is not.
    pub fn took_in(&mut self, units: u32, took: u32, floor: u32, pool: &mut Pool) -> bool {
        let before = self.open().saturating_sub(floor);
        self.passed = self.passed.wrapping_add(units);
        self.took = self.took.wrapping_add(took);
        let open = self.open();
        pool.moves(before, open.saturating_sub(floor));
        let window = self.next_window(floor, pool);
        let given = window.saturating_sub(open);
        given != 0 && given >= window / 4
    }

    /// The report to say now. The limit never falls: a window made smaller is reached as the sender
    /// writes.
    pub fn says(&mut self, floor: u32, pool: &mut Pool) -> Report {
        let borrowed = self.open().saturating_sub(floor);
        let window = self.next_window(floor, pool);
        pool.moves(borrowed, window.saturating_sub(floor));
        self.limit = self.passed.wrapping_add(window);
        Report {
            passed: self.passed,
            window,
            took: self.took,
        }
    }

    /// The sender is gone: what it borrowed is free again.
    pub fn ends(&mut self, floor: u32, pool: &mut Pool) {
        pool.moves(self.open().saturating_sub(floor), 0);
        *self = Self::default();
    }
}

const _: () =
    assert!(core::mem::size_of::<ReceiverRow>() == 24 && core::mem::size_of::<SenderRow>() == 16);

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: u32 = 8;
    const LIMIT_US: u64 = 10_000;
    /// Counts that begin a few units before they wrap.
    const AT: u32 = u32::MAX - 3;

    fn at(units: u32) -> u32 {
        AT.wrapping_add(units)
    }

    /// The report that passed `units` of the count and gives [`WINDOW`] past them.
    fn passed(units: u32) -> Report {
        Report {
            passed: at(units),
            window: WINDOW,
            took: 0,
        }
    }

    /// A send of `sends` of one unit more past `written` units, at `now_ms`.
    fn one_more(written: u32, sends: Sends, now_ms: u64) -> Held {
        Held {
            end: at(written + 1),
            written: at(written),
            sends,
            limit_us: LIMIT_US,
            now_us: now_ms * 1_000,
        }
    }

    fn waits(ms: u64) -> Verdict {
        Verdict::Waits(NonZeroU64::new(ms * 1_000).expect("a wait"))
    }

    /// `held` asked of `row` alone, as a link asks it.
    fn of_link(row: &mut ReceiverRow, held: Held) -> Verdict {
        wait(&mut core::iter::once(row), &held)
    }

    /// Step `Send`: a write goes up to the limit and not past it, also where the counts wrap between.
    /// Turned red by a compare of the counts as numbers.
    #[test]
    fn a_sender_writes_to_the_limit_and_not_past_it() {
        let row = ReceiverRow::begins(AT, WINDOW);
        let limit = least_limit(&mut [row].iter(), AT);
        assert_eq!(limit, at(WINDOW));
        assert!(limit < AT, "CONTROL: the counts wrap");
        for units in 0..=WINDOW {
            assert!(may_write(limit, at(units)), "{units}");
        }
        assert!(!may_write(limit, at(WINDOW + 1)));
    }

    /// One that said no limit, a window of nothing or one wider than may be is not counted: the others
    /// alone hold the sender, and with none of them nothing does.
    #[test]
    fn who_said_no_limit_holds_nobody() {
        let mut silent = [
            ReceiverRow::default(),
            ReceiverRow::begins(AT, 0),
            ReceiverRow::begins(AT, WINDOW_MOST + 1),
        ];
        assert!(silent.iter().all(|row| !row.is_counted()));
        assert_eq!(
            least_limit(&mut silent.iter(), AT),
            AT.wrapping_add(WINDOW_MOST)
        );
        let held = one_more(WINDOW, Sends::Blocking, 0);
        assert_eq!(wait(&mut silent.iter_mut(), &held), Verdict::Goes);
        assert!(!silent[0].told(passed(0), AT, 0), "nor is it told");
        went_past(&mut silent.iter_mut(), held.end, 1);
        assert_eq!(silent[0].past(), 0);
    }

    /// What a sender does with `Report`: each count only grows, whichever way the reports come, and one
    /// that passed what was not written is of another. Turned red by a report taken whole for being the
    /// last to come, or by a window made smaller that draws the limit back.
    #[test]
    fn a_late_report_takes_nothing_back() {
        let mut row = ReceiverRow::begins(AT, WINDOW);
        let written = at(8);
        let last = Report {
            took: 2,
            ..passed(6)
        };
        assert!(row.told(last, written, 0));
        assert!(!row.told(last, written, 0), "said twice");
        assert!(!row.told(passed(4), written, 0), "said before");
        assert_eq!(
            (row.passed(), row.limit(), row.took()),
            (at(6), at(6 + WINDOW), 2)
        );
        let narrower = Report {
            window: 2,
            took: 2,
            ..passed(8)
        };
        assert!(row.told(narrower, written, 0));
        assert_eq!((row.passed(), row.limit()), (at(8), at(6 + WINDOW)));
        assert!(!row.told(passed(9), written, 0), "more than was written");
        let wide = Report {
            window: WINDOW_MOST + 1,
            ..passed(8)
        };
        assert!(!row.told(wide, written, 0), "wider than may be");
        assert_eq!((row.passed(), row.limit()), (at(8), at(6 + WINDOW)));
    }

    /// Steps `Tick` and `Leave`: a receiver is waited for as long as the bound says from the first send
    /// that found no room, whichever send asks, and once for them all. Turned red by a clock that begins
    /// anew at each send, or by a wait found over before it is.
    #[test]
    fn a_receiver_that_takes_nothing_is_waited_for_once() {
        let mut row = ReceiverRow::begins(AT, WINDOW);
        let held = one_more(WINDOW, Sends::Droppable, 100);
        assert_eq!(of_link(&mut row, held), waits(10));
        let late = Held {
            now_us: 104_999,
            ..held
        };
        assert_eq!(of_link(&mut row, late), waits(6), "read down to 4 ms");
        let end = Held {
            now_us: 110_000,
            ..held
        };
        assert_eq!(of_link(&mut row, end), Verdict::GoesPast);
        assert!(row.is_left_by(Sends::Droppable));
        let after = one_more(WINDOW, Sends::Droppable, 5_000);
        assert_eq!(of_link(&mut row, after), Verdict::GoesPast, "at once");
    }

    /// A begin inside a millisecond is rounded up: the wait is no shorter than its bound, and none asked
    /// again in that millisecond reads as one of days.
    #[test]
    fn a_wait_is_never_shorter_than_its_bound() {
        let mut row = ReceiverRow::begins(AT, WINDOW);
        let from = |now_us| Held {
            now_us,
            ..one_more(WINDOW, Sends::Droppable, 0)
        };
        assert_eq!(of_link(&mut row, from(100_400)), waits(10));
        assert_eq!(of_link(&mut row, from(100_900)), waits(10));
        assert_eq!(of_link(&mut row, from(110_300)), waits(1));
        assert_eq!(of_link(&mut row, from(111_000)), Verdict::GoesPast);
    }

    /// A clock that wraps in the middle of a wait counts on. Turned red by a time compared whole.
    #[test]
    fn a_wait_goes_on_where_the_clock_wraps() {
        let wraps_ms = u64::from(ReceiverRow::TIME) + 1;
        let mut row = ReceiverRow::begins(AT, WINDOW);
        let held = |now_ms| one_more(WINDOW, Sends::Droppable, now_ms);
        assert_eq!(of_link(&mut row, held(wraps_ms - 4)), waits(10));
        assert_eq!(of_link(&mut row, held(wraps_ms + 3)), waits(3));
        assert_eq!(of_link(&mut row, held(wraps_ms + 6)), Verdict::GoesPast);
    }

    /// The time no send waits in is not the receiver's: one whose program took all it was sent, and which
    /// said nothing of the last few for want of a quarter of its window, is waited for in full by a send
    /// made long after. Turned red by a clock that runs from the first wait on.
    #[test]
    fn the_time_no_send_waits_in_is_not_counted() {
        let mut row = ReceiverRow::begins(AT, WINDOW);
        let blocked = |written, now_ms| one_more(written, Sends::Blocking, now_ms);
        assert_eq!(of_link(&mut row, blocked(8, 0)), waits(10));
        // Room came after 4 ms, and two of those written as the wait began are not said to be passed.
        assert!(row.told(passed(6), at(8), 4_000));
        assert_eq!(of_link(&mut row, blocked(14, 9_000)), waits(6));
        // This passes them: the clock begins anew.
        assert!(row.told(passed(12), at(14), 9_002_000));
        assert_eq!(of_link(&mut row, blocked(20, 60_000)), waits(10));
        // The send gave up for a reason of its own.
        row.rests(60_001_000);
        assert_eq!(of_link(&mut row, blocked(20, 90_000)), waits(9));
        assert!(row.told(passed(20), at(20), 90_001_000));
        assert_eq!(of_link(&mut row, blocked(28, 90_001)), waits(10));
    }

    /// A receiver that takes one unit at a time holds its sender for one bound until it took all that was
    /// written as the wait began. Turned red by a clock that begins anew wherever anything is taken
    /// (`MarkStands`).
    #[test]
    fn one_that_takes_a_unit_at_a_time_holds_its_sender_once() {
        let mut row = ReceiverRow::begins(AT, WINDOW);
        let mut held_ms = 0;
        let mut now_ms = 0;
        for taken in 1..WINDOW {
            let written = WINDOW + taken - 1;
            let held = one_more(written, Sends::Blocking, now_ms);
            match of_link(&mut row, held) {
                Verdict::Waits(_) => {}
                other => {
                    assert_eq!((other, held_ms), (Verdict::GoesPast, 10));
                    return;
                }
            }
            now_ms += 2;
            held_ms += 2;
            assert!(row.told(passed(taken), at(written), now_ms * 1_000));
        }
        panic!("held for {held_ms} ms");
    }

    /// One left behind is counted again by the first report whose limit covers what was written, and is
    /// then waited for in full. Turned red by one counted again for taking anything, or never again.
    #[test]
    fn one_left_behind_comes_back_once_its_limit_covers_what_was_written() {
        let mut row = ReceiverRow::begins(AT, WINDOW);
        let droppable = |written, now_ms| one_more(written, Sends::Droppable, now_ms);
        assert_eq!(of_link(&mut row, droppable(8, 0)), waits(10));
        assert_eq!(of_link(&mut row, droppable(8, 10)), Verdict::GoesPast);
        went_past(&mut core::iter::once(&mut row), at(20), 12);
        assert_eq!(row.past(), 12);

        assert!(row.told(passed(11), at(20), 20_000), "it took all it had");
        assert!(row.is_left_by(Sends::Droppable), "one short of what stands");
        assert!(row.told(passed(12), at(20), 21_000));
        assert!(!row.is_left_by(Sends::Droppable));
        assert_eq!(of_link(&mut row, droppable(20, 30)), waits(10));
        assert_eq!(row.past(), 12, "what was written past it is counted still");
    }

    /// Each kind of send leaves a receiver behind for itself: one that may not be dropped waits on by its
    /// own bound, of which what the others waited is spent. Turned red by one mark for both.
    #[test]
    fn each_kind_of_send_waits_by_its_own_bound() {
        let mut row = ReceiverRow::begins(AT, WINDOW);
        let droppable = one_more(WINDOW, Sends::Droppable, 0);
        assert_eq!(of_link(&mut row, droppable), waits(10));
        let later = Held {
            now_us: 10_000,
            ..droppable
        };
        assert_eq!(of_link(&mut row, later), Verdict::GoesPast);
        let blocking = |now_ms| Held {
            limit_us: 500_000,
            ..one_more(WINDOW, Sends::Blocking, now_ms)
        };
        assert_eq!(of_link(&mut row, blocking(3_000)), waits(490));
        assert_eq!(of_link(&mut row, blocking(3_490)), Verdict::GoesPast);
        assert!(row.is_left_by(Sends::Blocking));
        assert!(row.told(passed(WINDOW), at(WINDOW), 4_000_000));
        assert!(!row.is_left_by(Sends::Blocking) && !row.is_left_by(Sends::Droppable));
    }

    /// A bound of nothing waits for nobody and says who is behind (the mode that counts); one without end
    /// waits as long as it takes.
    #[test]
    fn a_bound_of_nothing_counts_and_one_without_end_waits() {
        let mut row = ReceiverRow::begins(AT, WINDOW);
        let counts = Held {
            limit_us: 0,
            ..one_more(WINDOW, Sends::Droppable, 7)
        };
        assert_eq!(of_link(&mut row, counts), Verdict::GoesPast);
        assert!(row.is_left_by(Sends::Droppable));
        let endless = |now_ms| Held {
            limit_us: u64::MAX,
            ..one_more(WINDOW, Sends::Blocking, now_ms)
        };
        for now_ms in [0, 1_000, 1 << 27, 1 << 40] {
            assert!(
                matches!(of_link(&mut row, endless(now_ms)), Verdict::Waits(_)),
                "{now_ms}"
            );
        }
    }

    /// A group writes as far as the slowest member it waits for lets it, and past one it left behind
    /// goes on for the others, whose waits are their own. Turned red by a member left behind for all, or
    /// one that goes on holding the others.
    #[test]
    fn a_group_is_held_by_its_slowest_member_and_goes_on_without_it() {
        let mut members = [
            ReceiverRow::begins(AT, WINDOW),
            ReceiverRow::begins(AT, 2 * WINDOW),
            ReceiverRow::default(),
        ];
        assert_eq!(least_limit(&mut members.iter(), AT), at(WINDOW));
        let held = one_more(WINDOW, Sends::Droppable, 0);
        assert_eq!(wait(&mut members.iter_mut(), &held), waits(10));
        let later = Held {
            now_us: 10_000,
            ..held
        };
        assert_eq!(wait(&mut members.iter_mut(), &later), Verdict::GoesPast);
        went_past(&mut members.iter_mut(), held.end, 1);
        assert_eq!(members.each_ref().map(ReceiverRow::past), [1, 0, 0]);

        let held = one_more(2 * WINDOW, Sends::Droppable, 20);
        assert_eq!(wait(&mut members.iter_mut(), &held), waits(10));
        assert_eq!(
            members.each_ref().map(|row| row.is_left_by(held.sends)),
            [true, false, false]
        );
        members[1].ends();
        members[0].ends();
        assert_eq!(wait(&mut members.iter_mut(), &held), Verdict::Goes);
    }

    /// The least of several waits is told, as the send is to look again then.
    #[test]
    fn the_shortest_wait_is_told() {
        let mut members = [ReceiverRow::begins(AT, WINDOW); 2];
        let held = one_more(WINDOW, Sends::Droppable, 0);
        assert_eq!(of_link(&mut members[1], held), waits(10));
        let later = Held {
            now_us: 4_000,
            ..held
        };
        assert_eq!(wait(&mut members.iter_mut(), &later), waits(6));
    }

    /// Step `Limits`: what one may borrow leaves of the store as much as `Borrows` says, for each value
    /// of it, and nothing but the floor for none.
    #[test]
    fn a_share_is_so_many_times_what_it_leaves() {
        assert_eq!(share(4, Borrows::NONE, 900), 4);
        for (power, taken) in [(-3, 100), (-1, 300), (0, 450), (1, 600), (3, 800)] {
            let borrows = Borrows::times(power).expect("in its range");
            assert_eq!(share(4, borrows, 900), 4 + taken, "2^{power}");
        }
        assert_eq!(Borrows::times(4), None);
        assert_eq!(Borrows::times(-4), None);
        let most = Borrows::times(3).expect("in its range");
        assert_eq!(share(u32::MAX, most, u32::MAX), u32::MAX);
    }

    /// A report is due once it gives a quarter of the window anew, and gives the window whole. Turned red
    /// by one due at each unit taken, or by what only came counted as taken.
    #[test]
    fn a_report_is_due_at_a_quarter_of_the_window() {
        let mut pool = Pool::new(64, Borrows::times(3).expect("in its range"));
        let mut sender = SenderRow::begins(AT, 4, 40);
        let first = sender.says(4, &mut pool);
        assert_eq!((first.passed, first.window), (AT, 40));
        assert_eq!(pool.free(), 64 - 36);
        let due = [1u32; 11].map(|unit| sender.took_in(unit, 1, 4, &mut pool));
        assert_eq!(due.iter().position(|due| *due), Some(9));
        assert_eq!(pool.free(), 64 - 25, "what was taken is free again");
        let next = sender.says(4, &mut pool);
        assert_eq!((next.passed, next.window, next.took), (at(11), 40, 11));
        sender.ends(4, &mut pool);
        assert_eq!(pool.free(), 64);
    }

    /// Where the store leaves a sender less than the window meant for it, the quarter is of what it has,
    /// and no report is due that gives nothing.
    #[test]
    fn a_quarter_is_of_the_window_it_can_give() {
        let mut pool = Pool::new(16, Borrows::times(0).expect("in its range"));
        let mut sender = SenderRow::begins(AT, 4, 1_000);
        assert_eq!(sender.says(4, &mut pool).window, 4 + 8);
        assert!(!sender.took_in(0, 0, 4, &mut pool));
        let due = [1u32; 6].map(|unit| sender.took_in(unit, 1, 4, &mut pool));
        assert_eq!(due.iter().position(|due| *due), Some(2));
    }

    /// Invariant `Fits`, over many steps of three senders that write as they are let or past it: what is
    /// let of them all is never more than the floors and the store, no limit falls, and a sender whose
    /// receiver took all always has its floor. A model of each receiver's row at its sender runs beside
    /// it and reads the same limit.
    #[test]
    fn what_all_senders_are_let_fits_what_is_held() {
        const FLOOR: u32 = 4;
        const STORE: u32 = 50;
        for power in -3..=3 {
            let borrows = Borrows::times(power).expect("in its range");
            let mut pool = Pool::new(STORE, borrows);
            let mut senders = [SenderRow::begins(AT, FLOOR, 30); 3];
            let mut rows = [ReceiverRow::begins(AT, FLOOR); 3];
            let mut written = [AT; 3];
            let mut state = 0x9e37_79b9u32.wrapping_add(power as u32);
            let mut next = |below: u32| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                state % below
            };
            for step in 0..5_000u32 {
                let of = next(3) as usize;
                let limit = rows[of].limit();
                match next(3) {
                    0 => {
                        let end = written[of].wrapping_add(1 + next(6));
                        // One in eight goes on without the receiver.
                        if may_write(limit, end) || next(8) == 0 {
                            written[of] = end;
                        }
                    }
                    1 => {
                        let unread = written[of].wrapping_sub(senders[of].passed);
                        let units = next(unread + 1);
                        senders[of].took_in(units, 1, FLOOR, &mut pool);
                    }
                    _ => {
                        let report = senders[of].says(FLOOR, &mut pool);
                        assert!(report.window >= FLOOR, "step {step}");
                        rows[of].told(report, written[of], 0);
                        assert!(reaches(rows[of].limit(), limit), "step {step}");
                        assert_eq!(rows[of].limit(), senders[of].limit, "step {step}");
                    }
                }
                let open: u32 = senders.iter().map(SenderRow::open).sum();
                assert!(open <= STORE + 3 * FLOOR, "2^{power}, step {step}: {open}");
                let lent: u32 = senders
                    .iter()
                    .map(|sender| sender.open().saturating_sub(FLOOR))
                    .sum();
                assert_eq!(pool.free(), STORE - lent, "2^{power}, step {step}");
            }
            let writes = written.map(|end| end.wrapping_sub(AT));
            assert!(
                writes.iter().all(|units| *units > STORE),
                "CONTROL: {writes:?}"
            );
        }
    }
}
