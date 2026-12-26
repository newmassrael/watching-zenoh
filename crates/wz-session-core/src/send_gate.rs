// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The two flags every data send reads before it takes a lock: whether its link takes sends
//! ([`SendGate`]) and whether a close for congestion was ordered of its session ([`Latch`]).
//!
//! Each was a `bool` behind a lock of its own, which a send took twice before it reached its
//! conduit. Neither flag is ever read and written in one step: a writer stores a value, a reader
//! loads one. A lock around a `bool` gives exactly two things to such a use, the value and the
//! order of what was written before it; a release store and an acquire load give the same two
//! (a reader that sees a value sees what its writer wrote before storing it), and nothing that
//! a lock gives beyond them (two readers in turn, or a read and a write as one step) is used.
//! No total order across the two flags is relied on either: a send reads both, and either one
//! closed refuses it.
//!
//! [`SendGate`]: crate::send_gate::SendGate
//! [`Latch`]: crate::send_gate::Latch

#[cfg(not(feature = "model"))]
use core::sync::atomic::AtomicBool;
use core::sync::atomic::Ordering;

// The flag the model checker searches the accesses of.
#[cfg(feature = "model")]
use crate::atomic::AtomicBool;
use crate::runtime_cell::FlagCell;
#[cfg(feature = "codec-linkstate")]
use crate::runtime_cell::WordCell;

/// Whether a link takes data sends: open while it is established, closed from the moment the
/// session lets the link go (or tears it down for a re-dial) until it is established again.
///
/// `open` and `close` store with `Release` and `is_open` loads with `Acquire`, so a send that
/// reads the gate open also sees what the establishment wrote before opening it, and one that
/// reads it closed sees what the teardown wrote before closing it: the edge the lock gave.
#[derive(Debug)]
pub struct SendGate(AtomicBool);

impl SendGate {
    /// A gate, `open` or not.
    pub const fn new(open: bool) -> Self {
        Self(AtomicBool::new(open))
    }

    /// Let data sends through. Crate-private: a gate is opened only by the doors that settle the
    /// send limits first (`SessionLinkActions::enter_established`, `open_without_handshake`, and a
    /// group's transmit state, whose limits are its own from the start, `GroupTx::new`), so an
    /// open gate always has its limits in place. Compiled where those doors are (the transmit
    /// state's gate), and for the gate's own tests.
    #[cfg(any(
        test,
        all(
            feature = "storage-profile",
            any(feature = "session-unicast", feature = "session-multicast")
        )
    ))]
    pub(crate) fn open(&self) {
        self.0.store(true, Ordering::Release);
    }

    /// Refuse data sends.
    pub fn close(&self) {
        self.0.store(false, Ordering::Release);
    }

    /// Whether data sends go through.
    pub fn is_open(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

/// A flag raised once and never lowered: a decision taken for good, such as the close of a
/// session for congestion, which every later send reads to refuse at once.
///
/// `raise` stores with `Release` and `is_raised` loads with `Acquire`, so a reader that sees
/// the flag raised also sees what the thread that raised it wrote first. The flag is the
/// runtime's (`F`): an atomic where the session's holders are threads, a cell where they are one
/// task, which has nothing to order.
#[derive(Debug)]
pub struct Latch<F: FlagCell>(F);

impl<F: FlagCell> Default for Latch<F> {
    fn default() -> Self {
        Self::new()
    }
}

impl<F: FlagCell> Latch<F> {
    /// A flag not raised.
    pub fn new() -> Self {
        Self(F::new(false))
    }

    /// Raise the flag; raising it again changes nothing.
    pub fn raise(&self) {
        self.0.store(true, Ordering::Release);
    }

    /// Whether the flag was ever raised.
    pub fn is_raised(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

/// A [`Latch`] whose word also holds a session's data sends back behind a first message its owner
/// owes the peer: a topology list, by which the peer judges what this session forwards, so nothing
/// decided after the list may reach the peer before it. One word for both, so a send that asks
/// whether it may go reads what it read for the latch alone.
///
/// Every write is one step on the word, so a hold let go of as the latch is raised loses neither.
#[cfg(feature = "codec-linkstate")]
#[derive(Debug)]
pub struct HoldingLatch<W: WordCell>(W);

/// What a [`HoldingLatch`] said when it was read.
#[cfg(feature = "codec-linkstate")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Holding {
    /// Whether the latch was ever raised.
    pub raised: bool,
    /// Whether the sends are held back.
    pub held: bool,
}

#[cfg(feature = "codec-linkstate")]
impl<W: WordCell> Default for HoldingLatch<W> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(feature = "codec-linkstate")]
impl<W: WordCell> HoldingLatch<W> {
    const RAISED: u64 = 1;
    const HELD: u64 = 2;

    /// Not raised, and nothing held back.
    pub fn new() -> Self {
        Self(W::new(0))
    }

    /// Raise the latch, as [`Latch::raise`] does.
    pub fn raise(&self) {
        self.0.fetch_or(Self::RAISED, Ordering::Release);
    }

    /// Whether the latch was ever raised.
    pub fn is_raised(&self) -> bool {
        self.read().raised
    }

    /// Hold the sends back, or let them go; a word that says so already is not written.
    pub fn hold(&self, held: bool) {
        if self.read().held == held {
            return;
        }
        if held {
            self.0.fetch_or(Self::HELD, Ordering::Release);
        } else {
            self.0.fetch_and(!Self::HELD, Ordering::Release);
        }
    }

    /// Whether it says neither: what a send asks first, as cheap as [`Latch::is_raised`].
    #[inline]
    pub fn is_clear(&self) -> bool {
        self.0.load(Ordering::Acquire) == 0
    }

    /// Both, read once.
    #[inline]
    pub fn read(&self) -> Holding {
        let word = self.0.load(Ordering::Acquire);
        Holding {
            raised: word & Self::RAISED != 0,
            held: word & Self::HELD != 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gate_answers_the_last_value_stored() {
        let gate = SendGate::new(true);
        assert!(gate.is_open(), "made open");
        gate.close();
        assert!(!gate.is_open(), "closed");
        gate.close();
        assert!(!gate.is_open(), "closing twice keeps it closed");
        gate.open();
        assert!(gate.is_open(), "open again");
        assert!(!SendGate::new(false).is_open(), "made closed");
    }

    fn latch_round<F: FlagCell>() {
        let latch = Latch::<F>::new();
        assert!(!latch.is_raised(), "not raised at first");
        latch.raise();
        assert!(latch.is_raised());
        latch.raise();
        assert!(latch.is_raised(), "raising again changes nothing");
        assert!(
            !Latch::<F>::default().is_raised(),
            "the default is not raised"
        );
    }

    #[test]
    fn a_latch_once_raised_stays_raised() {
        latch_round::<AtomicBool>();
    }

    /// Turned red by a hold that raises the latch or lets go of a raised one, a raise that lets a
    /// hold go, a let-go that leaves one, or a clear word read as either.
    #[cfg(feature = "codec-linkstate")]
    #[test]
    fn a_hold_and_the_latch_of_one_word_keep_apart() {
        fn round<W: WordCell>() {
            let says = |latch: &HoldingLatch<W>| {
                let read = latch.read();
                assert_eq!(latch.is_clear(), !read.raised && !read.held);
                (read.raised, read.held)
            };
            let latch = HoldingLatch::<W>::default();
            assert_eq!(says(&latch), (false, false), "new");
            latch.hold(true);
            latch.hold(true);
            assert_eq!(says(&latch), (false, true), "held");
            latch.hold(false);
            latch.hold(false);
            assert_eq!(says(&latch), (false, false), "let go");
            latch.hold(true);
            latch.raise();
            assert_eq!(says(&latch), (true, true), "raised while held");
            latch.hold(false);
            assert_eq!(says(&latch), (true, false), "raised for good");
            assert!(latch.is_raised());
        }
        round::<core::cell::Cell<u64>>();
        round::<<AtomicBool as crate::runtime_cell::CellFlag>::Word>();
    }

    /// The form a runtime of one task binds behaves as the atomic one.
    #[test]
    fn a_latch_of_a_cell_once_raised_stays_raised() {
        latch_round::<core::cell::Cell<bool>>();
    }

    /// The edge the orderings are chosen for: a value written with no ordering of its own before
    /// the gate is opened is seen by every thread that sees the gate open, in every schedule and
    /// every store each load may read that the model checker searches. The CONTROL is that a
    /// search saw the gate open and one saw it closed. Turned red by an open with no `Release` or
    /// a read of the gate with no `Acquire`.
    #[cfg(feature = "model")]
    mod schedules {
        use super::*;
        use std::sync::atomic::AtomicUsize as Seen;
        use std::sync::Arc;
        use wz_host_sync::atomic::AtomicU32;
        use wz_host_sync::model::{check, scope};

        #[test]
        fn what_was_written_before_the_gate_opened_is_seen_by_a_sender_that_sees_it_open() {
            let seen = Arc::new([Seen::new(0), Seen::new(0)]);
            let counted = Arc::clone(&seen);
            check(move || {
                let gate = SendGate::new(false);
                let limit = AtomicU32::new(0);
                scope(|threads| {
                    threads.spawn(|| {
                        let open = gate.is_open();
                        if open {
                            assert_eq!(limit.load(Ordering::Relaxed), 7);
                        }
                        counted[usize::from(open)].fetch_add(1, Ordering::Relaxed);
                    });
                    limit.store(7, Ordering::Relaxed);
                    gate.open();
                });
            });
            assert!(
                seen.iter().all(|runs| runs.load(Ordering::Relaxed) > 0),
                "CONTROL: {seen:?}"
            );
        }
    }
}
