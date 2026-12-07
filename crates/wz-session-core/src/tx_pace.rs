// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Paced batching: a session with no writer thread of its own keeps its conduits' open frames
//! while its link wrote a moment ago, and a thread beside it writes what is left at the batching
//! time limit (`SessionLinkActions::pace_batching`, `SessionLinkActions::flush_paced`).
//!
//! A sender that stages a message decides on its own thread whether the open frames leave now:
//! they do when the link never wrote, when it last wrote at least [`QUIET_FLOOR_US`] ago, or
//! when it heard its peer since, which is a turn of a conversation and is never held. Otherwise
//! the message stays in its frame, a stream the next message past the floor writes in one
//! send. The floor is the one the tokio writer queue keeps between two flushes of a sender's own
//! (`wz-runtime-tokio`'s `INLINE_MIN_QUIET_NS`); where that queue hands a message inside the
//! floor to its writer thread, which writes at once, a session paced here has no such thread, so
//! the last messages of a burst wait for the thread beside it, at most the queue's
//! `batching_time_limit_us` after the first of them was held. Upstream's pipeline holds a batch
//! so while its writer is busy (`io/zenoh-transport/src/common/pipeline.rs` @
//! `if !self.batching || $msg.is_express() {`).

use core::sync::atomic::Ordering::SeqCst;
use core::task::Waker;

use crate::link::SessionRuntime;
use crate::runtime_cell::WordCell;

/// How recently the link may have written for a message staged now to stay in its frame, in
/// microseconds.
pub(crate) const QUIET_FLOOR_US: u64 = 8;

/// The value of a word that holds no time: the link never wrote, or nothing is held.
const NO_TIME: u64 = u64::MAX;

/// Whether a message staged at `now_us` writes the open frames at once, on a link that last
/// wrote at `last_flush_us` (`NO_TIME` for never) and last heard its peer at `heard_ms`.
///
/// The link's receipt is stamped in milliseconds on the session's clock, the epoch of
/// `now_us`: a receipt in the millisecond of the last write counts as heard after it, so a
/// conversation is never held for the stamp's coarseness, at the cost of the batching of the
/// messages staged in that millisecond.
pub(crate) fn writes_now(now_us: u64, last_flush_us: u64, heard_ms: Option<u64>) -> bool {
    last_flush_us == NO_TIME
        || now_us.saturating_sub(last_flush_us) >= QUIET_FLOOR_US
        || heard_ms.is_some_and(|ms| ms >= last_flush_us / 1_000)
}

/// What a sender's message staged on a paced link leaves to do ([`TxPace::staged`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Staged {
    /// The link writes the open frames now, on the sender's thread.
    Write,
    /// The message stays in its frame.
    Held,
}

/// The pacing of one session's conduits: whether it is on and at what limit, when the link last
/// wrote and since when a frame has been held, and the wake of the thread that writes what is
/// held past the limit. Each word is written without a lock: two senders that both write the
/// frames send what each finds, and a held mark one of them raises is ended by the thread
/// beside them alone.
pub(crate) struct TxPace<R: SessionRuntime> {
    /// The batching time limit in microseconds while pacing is on, zero while it is off.
    limit_us: R::Word,
    /// When the link last wrote the open frames, or `NO_TIME`.
    last_flush_us: R::Word,
    /// When a sender first left a message held since the thread beside it last wrote, or
    /// `NO_TIME`.
    held_since_us: R::Word,
    /// The thread beside the session, woken where a hold begins so that its wait, which may be
    /// as long as a keep-alive's tick, ends by the limit.
    wake: R::Local<Option<Waker>>,
}

impl<R: SessionRuntime> TxPace<R> {
    /// Pacing off.
    pub(crate) fn new() -> Self {
        Self {
            limit_us: <R::Word as WordCell>::new(0),
            last_flush_us: <R::Word as WordCell>::new(NO_TIME),
            held_since_us: <R::Word as WordCell>::new(NO_TIME),
            wake: R::new_local(None),
        }
    }

    /// The batching time limit while pacing is on.
    pub(crate) fn limit_us(&self) -> Option<u64> {
        Some(self.limit_us.load(SeqCst)).filter(|&limit| limit != 0)
    }

    /// Turn pacing on at `limit_us` (one microsecond at least, zero being the word's off), woken
    /// through `wake`. The wake is in place before the limit is, so a sender that reads pacing
    /// on finds whom to wake.
    pub(crate) fn start(&self, limit_us: u64, wake: Waker) {
        let _ = R::with_local(&self.wake, |held| *held = Some(wake));
        self.limit_us.store(limit_us.max(1), SeqCst);
    }

    /// Turn pacing off: whether it was on. What is held is the caller's to write.
    pub(crate) fn stop(&self) -> bool {
        let was = self.limit_us.load(SeqCst) != 0;
        self.limit_us.store(0, SeqCst);
        self.held_since_us.store(NO_TIME, SeqCst);
        let _ = R::with_local(&self.wake, |held| *held = None);
        was
    }

    /// Judge a message a sender has just staged at `now_us` on a link that last heard its peer
    /// at `heard_ms`: [`Staged::Write`] counts the write it orders as the link's last, and the
    /// first [`Staged::Held`] of a hold wakes the thread beside the session.
    pub(crate) fn staged(&self, now_us: u64, heard_ms: Option<u64>) -> Staged {
        if writes_now(now_us, self.last_flush_us.load(SeqCst), heard_ms) {
            self.last_flush_us.store(now_us, SeqCst);
            return Staged::Write;
        }
        if self
            .held_since_us
            .compare_exchange(NO_TIME, now_us, SeqCst, SeqCst)
            .is_ok()
        {
            let _ = R::with_local(&self.wake, |held| {
                if let Some(wake) = held {
                    wake.wake_by_ref();
                }
            });
        }
        Staged::Held
    }

    /// When the hold under way began, if one is.
    pub(crate) fn held_since(&self) -> Option<u64> {
        Some(self.held_since_us.load(SeqCst)).filter(|&since| since != NO_TIME)
    }

    /// End the hold that began at `since`, as the thread that writes it does before it writes,
    /// so a message staged meanwhile begins the next hold. A hold another call ended is left.
    pub(crate) fn end_hold(&self, since: u64) {
        let _ = self
            .held_since_us
            .compare_exchange(since, NO_TIME, SeqCst, SeqCst);
    }

    /// Begin a hold at `now_us` unless one is under way: what a write that had to leave a frame
    /// open owes, so the thread comes back to it.
    pub(crate) fn hold_again(&self, now_us: u64) {
        let _ = self
            .held_since_us
            .compare_exchange(NO_TIME, now_us, SeqCst, SeqCst);
    }

    /// Count a write of the open frames at `now_us` as the link's last.
    pub(crate) fn flushed(&self, now_us: u64) {
        self.last_flush_us.store(now_us, SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::{writes_now, NO_TIME, QUIET_FLOOR_US};

    /// A link that never wrote writes the first message at once, whatever the time. Turned red
    /// by a rule that reads the never as a write at time zero, or as one a moment ago.
    #[test]
    fn a_link_that_never_wrote_writes_at_once() {
        assert!(writes_now(0, NO_TIME, None));
        assert!(writes_now(3, NO_TIME, None));
    }

    /// Inside the floor a message is held, and from the floor on it writes. Turned red by the
    /// floor's comparison moved by one either way, or by a floor of another size.
    #[test]
    fn the_floor_divides_the_held_from_the_written() {
        let last = 10_000;
        assert!(!writes_now(last, last, None), "staged as the link wrote");
        assert!(
            !writes_now(last + QUIET_FLOOR_US - 1, last, None),
            "inside the floor"
        );
        assert!(
            writes_now(last + QUIET_FLOOR_US, last, None),
            "at the floor"
        );
        assert_eq!(QUIET_FLOOR_US, 8, "the tokio writer queue's floor");
    }

    /// A receipt stamped in the millisecond of the last write or after it writes at once inside
    /// the floor, and one stamped before it does not. Turned red by a rule that ignores what the
    /// link heard, or by one that reads the stamp's millisecond as microseconds.
    #[test]
    fn a_receipt_since_the_last_write_writes_inside_the_floor() {
        let last = 5_000_100;
        let now = last + 3;
        assert!(!writes_now(now, last, None), "nothing heard: held");
        assert!(
            !writes_now(now, last, Some(4_999)),
            "heard before the write: held"
        );
        assert!(
            writes_now(now, last, Some(5_000)),
            "heard in its millisecond"
        );
        assert!(writes_now(now, last, Some(5_001)), "heard after it");
    }
}
