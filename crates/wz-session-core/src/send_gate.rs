// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The two flags every data send reads before it takes a lock: whether its link takes sends
//! ([`SendGate`]) and whether a close for congestion was ordered of its session, or its sends are
//! held back behind what its owner owes the peer first ([`Latch`]).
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

/// A flag raised by a decision every later send reads to refuse at once: one taken for good, such
/// as the close of a session for congestion, or one its maker takes back, such as the hold of a
/// session's sends, which alone lowers it (`Self::lower`).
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

    /// Lower the flag. The caller writes it under the hold every raise of it is made under.
    #[cfg(wz_send_hold)]
    pub(crate) fn lower(&self) {
        self.0.store(false, Ordering::Release);
    }

    /// Whether the flag stands raised.
    #[inline]
    pub fn is_raised(&self) -> bool {
        self.0.load(Ordering::Acquire)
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
