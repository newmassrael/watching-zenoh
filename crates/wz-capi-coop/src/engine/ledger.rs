// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! When the session's bookkeeping is owed: the sweeps of its Router's chains and of its gets, the
//! move of its links and the read of its matching listeners (`Session::service`).
//! Each of those has a deadline or a count of changes of its own; the ledger keeps the earliest
//! deadline and the counts as the last service left them, so a step that finds neither passed nor
//! moved runs none of it, at the cost of one comparison of each.
//!
//! The gets' deadlines are the earliest the session's tables keep of a standing get
//! (`SessionTables::next_get_deadline`), which a read's wait reads; the ledger is only due by them:
//! each get begun lowers its due time (`Ledger::owe_leg_due`), and each service settles it from the
//! tables.

/// The counts of the changes the bookkeeping follows, kept where the changes are made: the moves
/// of the faces' table and the writes of the faces' declaration tables.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Seen {
    pub(super) moves: u32,
    pub(super) written: u64,
}

/// What a service leaves the bookkeeping due by ([`Ledger::settle`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Due {
    /// When the links are next due, in microseconds of the session's clock; `u64::MAX` when never.
    pub(super) links_us: u64,
    /// The earliest deadline of a pending get, in microseconds of the session's clock, as the
    /// index of the gets' deadlines answers it; `u64::MAX` when none has one.
    #[cfg(feature = "query")]
    pub(super) gets_us: u64,
}

/// The bookkeeping's due time and what it last saw.
pub(super) struct Ledger {
    /// The earliest instant, in microseconds of the session's clock, at which something of the
    /// bookkeeping falls due by time; `u64::MAX` when nothing does.
    next_due_us: u64,
    /// The counts as the last service left them.
    seen: Seen,
    /// Owed whatever the time and the counts: something that no deadline or count says came,
    /// or the last service left something that moves on by what each step reads.
    owed: bool,
    /// What wakes a read's wait when a get asked from another thread lowers the due time
    /// (`Ledger::watching`): the read's wait was bounded by the due time it read, so a lower one
    /// would otherwise be read only once that wait ends.
    #[cfg(all(feature = "query", feature = "threads"))]
    read: Option<core::task::Waker>,
    /// What wakes the turns of the keep-alives beside the read (`Session::lease_turn`), which
    /// end the gets whose deadline passed while every read is inside a callback, when a get asked
    /// since their last turn falls due before their next (`Ledger::lease_turn_by`).
    #[cfg(all(feature = "query", feature = "lease-beside-read"))]
    lease: Option<core::task::Waker>,
    /// The instant, in microseconds of the session's clock, the next of those turns comes by.
    #[cfg(all(feature = "query", feature = "lease-beside-read"))]
    lease_turn_us: u64,
    /// The changes of the ledger since it was made, a count that moves at every change of what it
    /// answers and only then reads equal: what the session's due is read off (`Timing::due_inputs`).
    #[cfg(any(feature = "listen", feature = "group"))]
    moves: u32,
}

impl Ledger {
    /// A ledger owed at once: nothing was serviced yet.
    pub(super) const fn new() -> Self {
        Self {
            next_due_us: u64::MAX,
            seen: Seen {
                moves: 0,
                written: 0,
            },
            owed: true,
            #[cfg(all(feature = "query", feature = "threads"))]
            read: None,
            #[cfg(all(feature = "query", feature = "lease-beside-read"))]
            lease: None,
            #[cfg(all(feature = "query", feature = "lease-beside-read"))]
            lease_turn_us: u64::MAX,
            #[cfg(any(feature = "listen", feature = "group"))]
            moves: 0,
        }
    }

    /// The count of the ledger's changes (`Self::moves`'s field).
    #[cfg(any(feature = "listen", feature = "group"))]
    #[inline]
    pub(super) fn moves(&self) -> u32 {
        self.moves
    }

    /// What the ledger answers changes now, or a carrier takes what the session's gossip owes
    /// (`Session::carry_gossip`), which owes the ledger as it comes to owe: counted where the
    /// session's due is read off the count.
    #[inline]
    pub(super) fn moved(&mut self) {
        #[cfg(any(feature = "listen", feature = "group"))]
        {
            self.moves = self.moves.wrapping_add(1);
        }
    }

    /// A ledger owed at once that wakes `read`, where there is one, whenever a held leg lowers
    /// the due time.
    #[cfg(all(feature = "query", feature = "threads"))]
    pub(super) fn watching(read: Option<core::task::Waker>) -> Self {
        let mut ledger = Self::new();
        ledger.read = read;
        ledger
    }

    /// Wake `lease` whenever a held leg's deadline precedes the next turn of the keep-alives beside
    /// the read (`Self::lease_turn_by`).
    #[cfg(all(feature = "query", feature = "lease-beside-read"))]
    pub(super) fn watch_lease(&mut self, lease: core::task::Waker) {
        self.lease = Some(lease);
    }

    /// The next turn of the keep-alives beside the read comes by `at_us`, in microseconds of the
    /// session's clock: a get due before it wakes them (`Self::watch_lease`).
    #[cfg(all(feature = "query", feature = "lease-beside-read"))]
    pub(super) fn lease_turn_by(&mut self, at_us: u64) {
        self.lease_turn_us = at_us;
    }

    /// Whether the bookkeeping is owed at `now_us`, the counts standing at `seen`.
    #[inline]
    pub(super) fn owes(&self, now_us: u64, seen: Seen) -> bool {
        self.owed || now_us >= self.next_due_us || self.counts_moved(seen)
    }

    /// Whether a count the bookkeeping follows stands elsewhere than the last service left it, at
    /// `seen`: owed whatever the time.
    #[inline]
    pub(super) fn counts_moved(&self, seen: Seen) -> bool {
        seen != self.seen
    }

    /// Whether the links moved since the last service left their count, now at `moves`, or the
    /// bookkeeping is owed whatever the counts (`Self::owe`): what the session's entries of a
    /// read's wait are put anew for (`Session::session_turn`), which a write of the faces'
    /// declaration tables does not change.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[inline]
    pub(super) fn links_moved(&self, moves: u32) -> bool {
        self.owed || self.seen.moves != moves
    }

    /// The bookkeeping is owed at the next step, whatever the time and the counts.
    #[inline]
    pub(super) fn owe(&mut self) {
        self.moved();
        self.owed = true;
    }

    /// A leg of a get was held, with its deadline at `deadline_us` when it has one: the
    /// bookkeeping that sweeps the get falls due by then, never later than it was. Where that
    /// lowered the due time, the read watching the ledger is woken, so its wait ends by the new
    /// due; a leg whose deadline is no earlier than the due standing wakes nothing, so a run of
    /// gets asked within one deadline wakes the read once.
    #[cfg(feature = "query")]
    #[inline]
    pub(super) fn owe_leg_due(&mut self, deadline_us: Option<u64>) {
        let Some(due_us) = deadline_us else {
            return;
        };
        // Told apart from the read's due: the turns' own next instant is what this deadline may
        // precede, and a run of gets within one deadline wakes them once.
        #[cfg(feature = "lease-beside-read")]
        {
            if due_us < self.lease_turn_us {
                self.lease_turn_us = due_us;
                if let Some(lease) = self.lease.as_ref() {
                    lease.wake_by_ref();
                }
            }
        }
        if due_us >= self.next_due_us {
            return;
        }
        self.moved();
        self.next_due_us = due_us;
        #[cfg(feature = "threads")]
        if let Some(read) = self.read.as_ref() {
            read.wake_by_ref();
        }
    }

    /// The earliest instant, in microseconds of the session's clock, at which something of the
    /// bookkeeping falls due by time: what a quiet read of a face ends by (`direct`).
    #[cfg(any(feature = "listen", feature = "group"))]
    #[inline]
    pub(super) fn next_due_us(&self) -> u64 {
        self.next_due_us
    }

    /// Whether the bookkeeping is owed whatever the time and the counts (`Self::owe`, or no
    /// service yet): what the session's due word reads beside the due time
    /// (`Timing::quiet_due_us`).
    #[cfg(any(feature = "listen", feature = "group"))]
    #[inline]
    pub(super) fn owed(&self) -> bool {
        self.owed
    }

    /// A service ran, leaving the bookkeeping due by `due` and the counts at `seen`. A service
    /// that leaves the ledger as it found it moves not its count: the session's due read off the
    /// count stands (`Timing::due_unmoved`), so the hold that served it writes no due again.
    pub(super) fn settle(&mut self, due: Due, seen: Seen) {
        #[cfg(feature = "query")]
        let next_due_us = due.links_us.min(due.gets_us);
        #[cfg(not(feature = "query"))]
        let next_due_us = due.links_us;
        if self.owed || next_due_us != self.next_due_us || seen != self.seen {
            self.moved();
        }
        self.next_due_us = next_due_us;
        self.seen = seen;
        self.owed = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEEN: Seen = Seen {
        moves: 3,
        written: 7,
    };

    /// Due by the links at `links_us` alone, with no get pending.
    fn links(links_us: u64) -> Due {
        Due {
            links_us,
            #[cfg(feature = "query")]
            gets_us: u64::MAX,
        }
    }

    /// A ledger nothing serviced is owed, at any time. Turned red by a new ledger that waits for
    /// a deadline or a change before the first service.
    #[test]
    fn a_new_ledger_is_owed() {
        let ledger = Ledger::new();
        assert!(ledger.owes(0, SEEN));
        assert!(ledger.owes(
            0,
            Seen {
                moves: 0,
                written: 0
            }
        ));
    }

    /// A settled ledger owes nothing before its due time and owes it from then on. Turned red by
    /// a comparison that is late by one instant or early.
    #[test]
    fn a_settled_ledger_is_owed_from_its_due_time() {
        let mut ledger = Ledger::new();
        ledger.settle(links(1_000), SEEN);
        assert!(!ledger.owes(0, SEEN), "owed before anything was due");
        assert!(
            !ledger.owes(999, SEEN),
            "owed one instant before the due time"
        );
        assert!(ledger.owes(1_000, SEEN), "not owed at the due time");
        assert!(ledger.owes(5_000, SEEN), "not owed past the due time");
    }

    /// A ledger settled with nothing due owes nothing at any time while the counts stand.
    #[test]
    fn a_ledger_with_nothing_due_waits_for_a_change() {
        let mut ledger = Ledger::new();
        ledger.settle(links(u64::MAX), SEEN);
        assert!(!ledger.owes(u64::MAX - 1, SEEN));
    }

    /// A move of the faces' table or a write of their tables since the service owes it, before
    /// any due time. Turned red by a ledger that reads only its deadline.
    #[test]
    fn a_change_counted_elsewhere_owes_the_bookkeeping() {
        let mut ledger = Ledger::new();
        ledger.settle(links(u64::MAX), SEEN);
        let moved = Seen {
            moves: SEEN.moves + 1,
            ..SEEN
        };
        let written = Seen {
            written: SEEN.written + 1,
            ..SEEN
        };
        assert!(
            ledger.owes(0, moved),
            "a move of the faces' table was missed"
        );
        assert!(
            ledger.owes(0, written),
            "a write of the faces' tables was missed"
        );
    }

    /// The counts are read apart from the time and from the owing a service left: a ledger past
    /// its due time and told it is owed has no count moved while the counts stand, and a move of
    /// the faces' table or a write of their tables is one whatever the time. Turned red by a
    /// reading of the counts that reads the due time or the owing told, or that misses a count.
    #[test]
    fn the_counts_moved_are_read_apart_from_the_time() {
        let mut ledger = Ledger::new();
        ledger.settle(links(1_000), SEEN);
        ledger.owe();
        assert!(
            ledger.owes(1_000, SEEN),
            "CONTROL: owed by its time and told"
        );
        assert!(
            !ledger.counts_moved(SEEN),
            "the time or the owing told read as a count"
        );
        assert!(
            ledger.counts_moved(Seen {
                moves: SEEN.moves + 1,
                ..SEEN
            }),
            "a move of the faces' table was missed"
        );
        assert!(
            ledger.counts_moved(Seen {
                written: SEEN.written + 1,
                ..SEEN
            }),
            "a write of the faces' tables was missed"
        );
    }

    /// A ledger told it is owed stays owed until the next service settles it. Turned red by an
    /// owing that a reading of the ledger spends, or that a settling leaves standing.
    #[test]
    fn an_owed_ledger_stays_owed_until_it_is_settled() {
        let mut ledger = Ledger::new();
        ledger.settle(links(u64::MAX), SEEN);
        ledger.owe();
        assert!(ledger.owes(0, SEEN));
        assert!(
            ledger.owes(0, SEEN),
            "reading the ledger spent what it owed"
        );
        ledger.settle(links(u64::MAX), SEEN);
        assert!(!ledger.owes(0, SEEN), "a settled ledger is still owed");
    }

    /// A leg held with a deadline makes the bookkeeping due by it at once, before any service; a
    /// later deadline or a leg with none moves it not. Turned red by a leg that leaves the ledger
    /// as the last service settled it, or by a lowering that raises what an earlier leg lowered.
    #[cfg(feature = "query")]
    #[test]
    fn a_held_leg_lowers_the_due_time_and_never_raises_it() {
        let mut ledger = Ledger::new();
        ledger.settle(links(u64::MAX), SEEN);
        assert!(!ledger.owes(u64::MAX - 1, SEEN), "CONTROL: nothing is due");
        ledger.owe_leg_due(Some(5_000));
        assert!(!ledger.owes(4_999, SEEN), "owed before the leg's deadline");
        assert!(ledger.owes(5_000, SEEN), "not owed at the leg's deadline");
        ledger.owe_leg_due(Some(9_000));
        assert!(ledger.owes(5_000, SEEN), "a later deadline raised it");
        ledger.owe_leg_due(None);
        assert!(ledger.owes(5_000, SEEN), "a leg with no deadline raised it");
        assert!(!ledger.owes(4_999, SEEN));
    }

    /// A watching ledger wakes its read each time a held leg lowers the due time, and for no leg
    /// whose deadline is no earlier than the due standing, nor for one with none. The CONTROL is
    /// the lowering itself, read off the ledger. Turned red by a lowering that wakes no read, or a
    /// wake for a leg that lowered nothing.
    #[cfg(all(feature = "query", feature = "threads", feature = "std"))]
    #[test]
    fn a_held_leg_wakes_the_read_only_when_it_lowers_the_due_time() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        /// A read's waker that counts its wakes.
        struct Count(AtomicUsize);

        impl std::task::Wake for Count {
            fn wake(self: Arc<Self>) {
                self.wake_by_ref();
            }

            fn wake_by_ref(self: &Arc<Self>) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }

        let count = Arc::new(Count(AtomicUsize::new(0)));
        let woken = || count.0.load(Ordering::SeqCst);
        let mut ledger = Ledger::watching(Some(core::task::Waker::from(count.clone())));
        ledger.settle(links(u64::MAX), SEEN);
        assert_eq!(woken(), 0, "a settling woke the read");
        ledger.owe_leg_due(Some(5_000));
        assert_eq!(woken(), 1, "the first lowering woke no read");
        ledger.owe_leg_due(Some(9_000));
        assert_eq!(woken(), 1, "a later deadline woke the read");
        ledger.owe_leg_due(Some(5_000));
        assert_eq!(woken(), 1, "the deadline standing woke the read");
        ledger.owe_leg_due(None);
        assert_eq!(woken(), 1, "a leg with no deadline woke the read");
        ledger.owe_leg_due(Some(3_000));
        assert!(ledger.owes(3_000, SEEN), "CONTROL: the due time lowered");
        assert_eq!(woken(), 2, "the second lowering woke the read once more");
    }

    /// A service settles the due time to what the index of the gets' deadlines holds, so a get
    /// that ended before its deadline makes nothing due after it; the bookkeeping is due at the
    /// earlier of the links' time and that deadline. Turned red by a settling that keeps the
    /// lowered deadline, or that reads the links' time alone.
    #[cfg(feature = "query")]
    #[test]
    fn a_service_settles_the_due_time_from_the_gets() {
        let mut ledger = Ledger::new();
        ledger.owe_leg_due(Some(5_000));
        ledger.settle(
            Due {
                links_us: u64::MAX,
                gets_us: 40_000,
            },
            SEEN,
        );
        assert!(!ledger.owes(39_999, SEEN), "the ended get still bounds it");
        assert!(ledger.owes(40_000, SEEN), "the get left is not due");
        ledger.settle(
            Due {
                links_us: 2_000,
                gets_us: 40_000,
            },
            SEEN,
        );
        assert!(
            ledger.owes(2_000, SEEN),
            "the links' earlier time was missed"
        );
        ledger.settle(links(u64::MAX), SEEN);
        assert!(!ledger.owes(u64::MAX - 1, SEEN), "no get is left");
    }

    /// Every change of what the ledger answers moves its count, and a reading moves it not: an
    /// owing told, a held leg that lowers the due, and a service's settling each move it; a leg
    /// that lowers nothing does not. Turned red by a change that leaves the count as it stood
    /// (`Ledger::moved` left out of one), whose due a hold would leave unread in the session's
    /// word, and by a reading or a leg that lowers nothing moving it, which costs every hold a
    /// reading of the due.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[test]
    fn every_change_of_the_ledger_moves_its_count() {
        let mut ledger = Ledger::new();
        let start = ledger.moves();
        ledger.settle(links(u64::MAX), SEEN);
        let settled = ledger.moves();
        assert_ne!(settled, start, "a settling left the count");
        assert!(!ledger.owes(0, SEEN));
        assert!(!ledger.counts_moved(SEEN));
        assert_eq!(ledger.moves(), settled, "a reading moved the count");
        ledger.owe();
        assert_ne!(ledger.moves(), settled, "an owing told left the count");
        #[cfg(feature = "query")]
        {
            let owed = ledger.moves();
            ledger.owe_leg_due(Some(5_000));
            let lowered = ledger.moves();
            assert_ne!(lowered, owed, "a leg that lowered the due left the count");
            ledger.owe_leg_due(Some(9_000));
            ledger.owe_leg_due(None);
            assert_eq!(
                ledger.moves(),
                lowered,
                "a leg that lowered nothing moved the count"
            );
        }
    }

    /// A service that leaves the ledger as it found it moves not its count, and one that changes
    /// its due time, its counts or its owing does. The CONTROL is the first settling, which ends
    /// the owing of a new ledger. Turned red by a settling that moves the count whatever it
    /// changes (`Ledger::settle` calling `Ledger::moved` at once), which has every hold that
    /// serves the bookkeeping write the session's due again, and by one that moves it not where
    /// the due time or the counts changed.
    #[cfg(any(feature = "listen", feature = "group"))]
    #[test]
    fn a_settling_that_changes_nothing_moves_not_the_count() {
        let mut ledger = Ledger::new();
        let start = ledger.moves();
        ledger.settle(links(1_000), SEEN);
        assert_ne!(
            ledger.moves(),
            start,
            "CONTROL: the first settling ends the owing"
        );
        let settled = ledger.moves();
        ledger.settle(links(1_000), SEEN);
        assert_eq!(ledger.moves(), settled, "a settling that changed nothing");
        ledger.settle(links(2_000), SEEN);
        let later = ledger.moves();
        assert_ne!(later, settled, "a settling that moved the due time");
        let moved = Seen {
            moves: SEEN.moves + 1,
            ..SEEN
        };
        ledger.settle(links(2_000), moved);
        let counted = ledger.moves();
        assert_ne!(counted, later, "a settling that moved the counts");
        ledger.owe();
        let owed = ledger.moves();
        ledger.settle(links(2_000), moved);
        assert_ne!(ledger.moves(), owed, "a settling that ended an owing");
        assert!(!ledger.owes(1_999, moved));
        assert!(ledger.owes(2_000, moved));
    }
}
