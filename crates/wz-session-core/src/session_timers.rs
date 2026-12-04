// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session's timers: every due its reads wait for, in one structure, and the one bound a wait
//! reads in place of the dues themselves.
//!
//! Each due is an entry ([`TimerEntry`]), a word on the session's clock in microseconds,
//! `u64::MAX` for never. A row of a table of faces holds two ([`RowTimers`]): its life's and its
//! pump's. The session holds the bound ([`SessionTimers`]): a word never past any entry. An arm
//! writes its entry and lowers the bound to it; nothing but a walk raises the bound. A reader
//! compares its reading of the clock with the bound alone; where the bound came, the reader serves
//! the entries that came and walks the entries once ([`SessionTimers::walk`]), which writes the
//! bound anew from what is left: lazy expiration (Varghese and Lauck, "Hashed and Hierarchical
//! Timing Wheels", section 3), one walk of the rows per firing and none per pass.
//!
//! A bound may stand earlier than every entry (an entry armed and then moved later, or cleared):
//! it then ends a wait early, and the walk that follows writes it anew. It never stands later than
//! an entry: an arm on another thread lowers it after its entry is written, and a walk sets it to
//! never before it reads the entries, so an entry written while it walks either is read by the walk
//! or lowers the bound itself.
//!
//! A session whose only row is the dial role's keeps no bound: its one row is read whole
//! ([`RowTimers::earliest_us`]), each entry written alone ([`TimerEntry::set_alone`]).
//!
//! Every word is a [`WordCell`]: an atomic where reads run on several threads, a cell where one
//! thread makes them all, in the same type shell.

use core::sync::atomic::Ordering;

use crate::runtime_cell::WordCell;

/// No due: an entry never due, a bound with no entry under it.
pub const NEVER: u64 = u64::MAX;

/// Move `word` to `to`, where `to` is below the value it holds or `lower_only` is false: the one
/// compare-exchange loop every write of a bound makes, generic over the word's kind. Answers the
/// value the word held before.
#[inline(always)]
fn move_bound<W: WordCell>(word: &W, to: u64, lower_only: bool) -> u64 {
    let mut seen = word.load(Ordering::Acquire);
    while seen != to && (!lower_only || to < seen) {
        match word.compare_exchange(seen, to, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => break,
            Err(now) => seen = now,
        }
    }
    seen
}

/// One due of a session, on its clock in microseconds, [`NEVER`] for none: written through the
/// session's bound ([`SessionTimers::arm`]), or cleared, and read by the reader that serves it.
pub struct TimerEntry<W>(W);

impl<W: WordCell> TimerEntry<W> {
    /// An entry never due.
    pub fn never() -> Self {
        Self(W::new(NEVER))
    }

    /// When the entry is due.
    #[inline(always)]
    pub fn at_us(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }

    /// Have the entry due at no time. A clear moves no bound: a bound may stand earlier than every
    /// entry.
    #[inline(always)]
    pub fn clear(&self) {
        self.0.store(NEVER, Ordering::Relaxed);
    }

    /// Have the entry due at `at_us`, in a session that keeps no bound, whose one row is read whole
    /// ([`RowTimers::earliest_us`]). Where the session keeps one, the entry is armed through it.
    #[inline(always)]
    pub fn set_alone(&self, at_us: u64) {
        self.0.store(at_us, Ordering::Relaxed);
    }

    /// Have the entry due no later than `at_us`, in a session that keeps no bound, an earlier due
    /// the entry holds kept: what a cause of the due on another thread writes beside the holder of
    /// the row's read slot, which writes the due a step leaves ([`Self::set_alone`]).
    #[inline(always)]
    pub fn lower_alone(&self, at_us: u64) {
        move_bound(&self.0, at_us, true);
    }
}

/// The entries of a row of a table of faces: when the face's life is next to be looked at (the
/// link's dial, handshake, departure and backoff, which a look at the life moves) and when its
/// pump is next due (the link's batch and chain deadlines, which a step of the pump moves).
/// Written by the holder of the face's read slot, read by any reader.
pub struct RowTimers<W> {
    /// The life's entry.
    pub life: TimerEntry<W>,
    /// The pump's entry: 0 for a pump not stepped yet.
    pub pump: TimerEntry<W>,
}

impl<W: WordCell> RowTimers<W> {
    /// A row due at no time: no life to look at, no pump written.
    pub fn never() -> Self {
        Self {
            life: TimerEntry::never(),
            pump: TimerEntry::never(),
        }
    }

    /// When the face's life is next to be looked at.
    #[inline(always)]
    pub fn life_us(&self) -> u64 {
        self.life.at_us()
    }

    /// When the face's pump is next due.
    #[inline(always)]
    pub fn pump_us(&self) -> u64 {
        self.pump.at_us()
    }

    /// When the face is next due by its life or its pump: the earlier of the two.
    #[inline(always)]
    pub fn earliest_us(&self) -> u64 {
        self.life_us().min(self.pump_us())
    }
}

/// The bound of a session's timers: never past any of its entries, read by a wait in place of
/// them. See the module doc.
pub struct SessionTimers<W> {
    next: W,
}

impl<W: WordCell> Default for SessionTimers<W> {
    fn default() -> Self {
        Self::new()
    }
}

impl<W: WordCell> SessionTimers<W> {
    /// The bound of a session with no entry due.
    pub fn new() -> Self {
        Self {
            next: W::new(NEVER),
        }
    }

    /// The bound: no entry is due before it.
    #[inline(always)]
    pub fn next_us(&self) -> u64 {
        self.next.load(Ordering::Acquire)
    }

    /// Lower the bound to `at_us`, where it stands later: whether it did. A due written somewhere
    /// the session's walk reads, then told here.
    #[inline(never)]
    pub fn lower(&self, at_us: u64) -> bool {
        move_bound(&self.next, at_us, true) > at_us
    }

    /// Have `entry` due at `at_us`, the bound lowered to it: the entry is written first, so a
    /// walk that finds the bound lowered reads it.
    #[inline(always)]
    pub fn arm(&self, entry: &TimerEntry<W>, at_us: u64) {
        entry.0.store(at_us, Ordering::Relaxed);
        self.lower(at_us);
    }

    /// Have `entry` due no later than `at_us`, an earlier due it holds kept, the bound lowered to
    /// it: what a cause of the due on another thread arms beside the holder of the row's read slot,
    /// which arms the due a step leaves ([`Self::arm`]). Lowered in the entry first, so a walk
    /// that finds the bound lowered reads it.
    #[inline(always)]
    pub fn arm_earlier(&self, entry: &TimerEntry<W>, at_us: u64) {
        move_bound(&entry.0, at_us, true);
        self.lower(at_us);
    }

    /// Write the bound anew from the entries: set to never, then lowered to what `fold` reads of
    /// them, the earliest of every entry. An entry armed while `fold` reads lowers it too. The
    /// bound as the walk leaves it.
    pub fn walk(&self, fold: impl FnOnce() -> u64) -> u64 {
        self.begin_walk();
        let due_us = fold();
        self.lower(due_us);
        self.next_us()
    }

    /// The first half of a walk ([`Self::walk`]) made by hand, as a walk of several bounds over
    /// one read of the entries makes it: the bound set to never, to be lowered to the earliest
    /// entry once they are read.
    #[inline(always)]
    pub fn begin_walk(&self) {
        move_bound(&self.next, NEVER, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::Cell;

    /// An arm lowers the bound to its entry and never raises it; a clear, and an arm to a later
    /// instant, leave it where it stood, earlier than every entry, until a walk writes it anew from
    /// the entries.
    ///
    /// # Control
    ///
    /// A walk reads the bound to the earliest entry. An arm that stores the bound (and does not
    /// lower it) reds the second assertion; a walk that keeps the bound it found reds the last.
    fn bound_moves<W: WordCell>() {
        let timers = SessionTimers::<W>::new();
        let row = RowTimers::<W>::never();
        assert_eq!(timers.next_us(), NEVER, "no entry due");
        timers.arm(&row.pump, 700);
        timers.arm(&row.life, 900);
        assert_eq!(timers.next_us(), 700, "the earliest arm is the bound");
        timers.arm(&row.pump, 2_000);
        row.life.clear();
        assert_eq!(
            timers.next_us(),
            700,
            "a due moved later leaves the bound where it stood"
        );
        assert!(
            timers.next_us() <= row.earliest_us(),
            "the bound is never past an entry"
        );
        let walked = timers.walk(|| row.earliest_us());
        assert_eq!(
            (walked, timers.next_us()),
            (2_000, 2_000),
            "CONTROL: a walk writes the bound from the entries"
        );
    }

    /// An earlier arm lowers its entry and the bound and never raises either: a due the entry
    /// holds earlier is kept, where a plain arm writes over it. The one-row form lowers its entry
    /// alone in the same way.
    ///
    /// # Control
    ///
    /// The plain arm to a later instant moves the entry later. An earlier arm that stores its
    /// instant (and does not lower) reds the kept-due assertions.
    fn earlier_arm_lowers_only<W: WordCell>() {
        let timers = SessionTimers::<W>::new();
        let row = RowTimers::<W>::never();
        timers.arm_earlier(&row.pump, 400);
        assert_eq!(
            (row.pump_us(), timers.next_us()),
            (400, 400),
            "an entry due at no time is lowered, the bound with it"
        );
        timers.arm_earlier(&row.pump, 900);
        assert_eq!(row.pump_us(), 400, "the earlier due the entry held is kept");
        assert_eq!(timers.next_us(), 400, "the bound is not raised");
        timers.arm_earlier(&row.pump, 0);
        assert_eq!(
            (row.pump_us(), timers.next_us()),
            (0, 0),
            "a due at once lowers both"
        );
        timers.arm(&row.pump, 2_000);
        assert_eq!(
            row.pump_us(),
            2_000,
            "CONTROL: a plain arm moves the entry later"
        );
        let alone = TimerEntry::<W>::never();
        alone.lower_alone(300);
        alone.lower_alone(800);
        assert_eq!(alone.at_us(), 300, "the one-row form keeps its earlier due");
    }

    #[test]
    fn an_earlier_arm_keeps_an_earlier_due() {
        earlier_arm_lowers_only::<Cell<u64>>();
        #[cfg(target_has_atomic = "64")]
        earlier_arm_lowers_only::<core::sync::atomic::AtomicU64>();
    }

    #[test]
    fn a_bound_is_lowered_by_an_arm_and_written_anew_by_a_walk() {
        bound_moves::<Cell<u64>>();
        #[cfg(target_has_atomic = "64")]
        bound_moves::<core::sync::atomic::AtomicU64>();
    }

    /// An entry armed while a walk reads the entries is not lost: it lowers the bound the walk set
    /// to never, whether the walk's fold read it or not.
    ///
    /// # Control
    ///
    /// The fold reads the entries as they stood before the arm. A walk that writes its fold's
    /// earliest over the bound (a store, not a lowering) reds the assertion.
    #[test]
    fn an_entry_armed_during_a_walk_lowers_the_bound_the_walk_writes() {
        let timers = SessionTimers::<Cell<u64>>::new();
        let row = RowTimers::<Cell<u64>>::never();
        timers.arm(&row.life, 5_000);
        let walked = timers.walk(|| {
            let before = row.earliest_us();
            timers.arm(&row.pump, 300);
            before
        });
        assert_eq!(walked, 300, "the arm made during the walk is the bound");
    }

    /// A due armed on another thread ends a wait that reads the bound: the reader, waiting until
    /// the bound it read, sees the bound lowered once the arm is made, and the entry under it
    /// written. On a machine that orders every store this passes with weaker orderings too; it
    /// states the contract a reader relies on rather than proving the orderings.
    ///
    /// # Control
    ///
    /// The reader's first reading is the life armed before the thread starts. An arm that writes
    /// its entry and leaves the bound leaves the reader waiting, and the test never ends.
    #[cfg(target_has_atomic = "64")]
    #[test]
    fn a_due_armed_from_another_thread_ends_the_wait() {
        use core::sync::atomic::AtomicU64;
        use std::sync::Arc;

        for _ in 0..200 {
            let shared = Arc::new((
                SessionTimers::<AtomicU64>::new(),
                RowTimers::<AtomicU64>::never(),
            ));
            shared.0.arm(&shared.1.life, 60_000_000);
            let waited_until = shared.0.next_us();
            assert_eq!(
                waited_until, 60_000_000,
                "CONTROL: the reader waits for the life"
            );
            let reader = {
                let shared = shared.clone();
                std::thread::spawn(move || {
                    while shared.0.next_us() >= waited_until {
                        core::hint::spin_loop();
                    }
                    shared.1.pump_us()
                })
            };
            shared.0.arm(&shared.1.pump, 1_000);
            assert_eq!(
                reader.join().expect("the reader ran"),
                1_000,
                "the entry under the lowered bound is written"
            );
        }
    }

    /// A row's entries read as the earlier of its life and its pump, as a session with one row
    /// reads it whole.
    #[test]
    fn a_rows_due_is_the_earlier_of_its_life_and_its_pump() {
        let row = RowTimers::<Cell<u64>>::never();
        assert_eq!(row.earliest_us(), NEVER, "a face never due");
        row.pump.set_alone(0);
        assert_eq!(
            row.earliest_us(),
            0,
            "a pump not stepped yet is due at once"
        );
        row.pump.set_alone(700);
        row.life.set_alone(500);
        assert_eq!(
            (row.life_us(), row.pump_us(), row.earliest_us()),
            (500, 700, 500)
        );
        row.life.clear();
        assert_eq!(
            row.earliest_us(),
            700,
            "the pump's once the life is due at no time"
        );
    }
}
