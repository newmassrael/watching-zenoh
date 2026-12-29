// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session's timers: every due its reads wait for, each a word of the row it belongs to.
//!
//! Each due is an entry ([`TimerEntry`]), a word on the session's clock in microseconds,
//! `u64::MAX` for never. A row of a table of faces holds two ([`RowTimers`]): its life's and its
//! pump's. A read's wait walks its rows and reads each row's entries, with nothing of the session
//! held, as zenoh-pico's read task reads each of its peers: there is no bound over the rows to
//! keep, and no write of an entry reaches past its row.
//!
//! Every word is a [`WordCell`]: an atomic where reads run on several threads, a cell where one
//! thread makes them all, in the same type shell.

use core::sync::atomic::Ordering;

use crate::runtime_cell::WordCell;

/// No due: an entry never due.
pub const NEVER: u64 = u64::MAX;

/// One due of a session, on its clock in microseconds, [`NEVER`] for none: written by the holder of
/// its row's read slot ([`Self::set`]), lowered by a cause of the due on another thread
/// ([`Self::lower`]), or cleared, and read by the reader that walks the row.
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

    /// Have the entry due at no time.
    #[inline(always)]
    pub fn clear(&self) {
        self.0.store(NEVER, Ordering::Relaxed);
    }

    /// Have the entry due at `at_us`: what the holder of the row's read slot writes as a step
    /// leaves the due.
    #[inline(always)]
    pub fn set(&self, at_us: u64) {
        self.0.store(at_us, Ordering::Relaxed);
    }

    /// Have the entry due no later than `at_us`, an earlier due the entry holds kept: what a cause
    /// of the due on another thread writes beside the holder of the row's read slot, which writes
    /// the due a step leaves ([`Self::set`]). A compare of the word it read, so a lowering made
    /// beside another is never lost.
    #[inline(always)]
    pub fn lower(&self, at_us: u64) {
        let mut seen = self.0.load(Ordering::Acquire);
        while at_us < seen {
            match self
                .0
                .compare_exchange(seen, at_us, Ordering::AcqRel, Ordering::Acquire)
            {
                Ok(_) => break,
                Err(now) => seen = now,
            }
        }
    }

    /// Take the due at `at_us` the caller read, leaving the entry due at no time: whether the entry
    /// held it still. A cause that lowered the entry since is kept, and the caller answers for that
    /// one as for any due it did not read.
    #[inline(always)]
    pub fn take(&self, at_us: u64) -> bool {
        self.0
            .compare_exchange(at_us, NEVER, Ordering::AcqRel, Ordering::Relaxed)
            .is_ok()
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

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::Cell;

    /// A lowering keeps an earlier due the entry holds and never raises it, where a plain write
    /// moves it later.
    ///
    /// # Control
    ///
    /// The plain write to a later instant moves the entry later. A lowering that stores its
    /// instant (and does not compare) reds the kept-due assertions.
    fn lowering_keeps_the_earlier<W: WordCell>() {
        let entry = TimerEntry::<W>::never();
        entry.lower(400);
        assert_eq!(entry.at_us(), 400, "an entry due at no time is lowered");
        entry.lower(900);
        assert_eq!(entry.at_us(), 400, "the earlier due the entry held is kept");
        entry.lower(0);
        assert_eq!(entry.at_us(), 0, "a due at once lowers it");
        entry.set(2_000);
        assert_eq!(
            entry.at_us(),
            2_000,
            "CONTROL: a plain write moves the entry later"
        );
    }

    #[test]
    fn a_lowered_entry_keeps_an_earlier_due() {
        lowering_keeps_the_earlier::<Cell<u64>>();
        #[cfg(target_has_atomic = "64")]
        lowering_keeps_the_earlier::<core::sync::atomic::AtomicU64>();
    }

    /// The due a reader read is taken once, and one lowered since it was read is left standing. The
    /// CONTROL is the due taken as it was read. Turned red by a take that clears the entry whatever
    /// it holds.
    fn a_take_leaves_a_later_lowering<W: WordCell>() {
        let entry = TimerEntry::<W>::never();
        entry.set(700);
        assert!(entry.take(700), "CONTROL: the due read");
        assert_eq!(entry.at_us(), NEVER, "taken, the entry is due at no time");
        entry.set(700);
        entry.lower(0);
        assert!(!entry.take(700), "a due lowered since it was read");
        assert_eq!(entry.at_us(), 0, "the lowering stands");
    }

    #[test]
    fn a_due_taken_leaves_one_lowered_since() {
        a_take_leaves_a_later_lowering::<Cell<u64>>();
        #[cfg(target_has_atomic = "64")]
        a_take_leaves_a_later_lowering::<core::sync::atomic::AtomicU64>();
    }

    /// Lowerings made from two threads at once leave the earliest of them, in every schedule and
    /// every store each step may read that the model checker searches: none is lost to the other's
    /// write. Turned red by a lowering whose compare and write are two steps another thread's
    /// write falls between.
    #[cfg(feature = "model")]
    mod schedules {
        use super::*;
        use wz_host_sync::atomic::AtomicU64;
        use wz_host_sync::model::{check, scope};

        #[test]
        fn lowerings_from_two_threads_leave_the_earliest() {
            check(|| {
                let entry = TimerEntry::<AtomicU64>::never();
                scope(|threads| {
                    threads.spawn(|| {
                        entry.lower(3);
                        entry.lower(1);
                    });
                    entry.lower(4);
                    entry.lower(2);
                });
                assert_eq!(entry.at_us(), 1, "the earliest lowering");
            });
        }
    }

    /// A row's entries read as the earlier of its life and its pump, as a wait walking the rows
    /// reads each.
    #[test]
    fn a_rows_due_is_the_earlier_of_its_life_and_its_pump() {
        let row = RowTimers::<Cell<u64>>::never();
        assert_eq!(row.earliest_us(), NEVER, "a face never due");
        row.pump.set(0);
        assert_eq!(
            row.earliest_us(),
            0,
            "a pump not stepped yet is due at once"
        );
        row.pump.set(700);
        row.life.set(500);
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
