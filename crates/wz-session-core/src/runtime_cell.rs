// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The flags, words and counts a session's holders write without a lock, in the form the runtime's
//! concurrency asks for (`SessionRuntime::Flag`, `SessionRuntime::Word`,
//! `SessionRuntime::Count`): an atomic where the holders are threads, a `Cell` where they are one
//! task.
//!
//! The methods take the atomic's ordering, so code over either form states the ordering its
//! readers rely on once, and a cell, which has no other thread to order against, ignores it.
//! A cell is sound only where the runtime keeps everything that holds it to one thread at a time:
//! a profile whose session handles are not `Send` (the cooperative one) binds it, and the
//! compiler then refuses to move a holder of one to another thread.

use core::cell::Cell;
use core::sync::atomic::{AtomicBool, Ordering};

#[cfg(target_has_atomic = "32")]
use core::sync::atomic::AtomicU32;

#[cfg(target_has_atomic = "64")]
use core::sync::atomic::AtomicU64;

/// The one atomic word, by the target: the core's `AtomicU64` where it has a 64-bit atomic, and
/// [`crate::atomic64::AtomicU64`] where it has none, whose every access is one critical section.
/// Such a section is bounded by the one load, store or compare it brackets and spins on nothing:
/// no reader on one core waits for a writer it preempted, as a word of two halves under a sequence
/// would have it retry, and a word two threads compare and write at once (a bound one lowers
/// while another writes it anew) stays whole.
#[cfg(target_has_atomic = "64")]
pub type AtomicWord = AtomicU64;
/// The one atomic word, by the target (see the other form).
#[cfg(not(target_has_atomic = "64"))]
pub type AtomicWord = crate::atomic64::AtomicU64;

/// A `bool` written through a shared reference: `AtomicBool` or `Cell<bool>`.
pub trait FlagCell {
    /// A flag holding `value`.
    fn new(value: bool) -> Self;
    /// The value, read with `order` where the flag is atomic.
    fn load(&self, order: Ordering) -> bool;
    /// Write `value`, with `order` where the flag is atomic.
    fn store(&self, value: bool, order: Ordering);
    /// Write `false` and answer what the flag held, ordering nothing else: in one step where the
    /// flag is an atomic the core can swap, so a `true` written between the read and the write is
    /// never lost.
    fn reset(&self) -> bool;
}

/// Whether a link's peer or a group's member was heard since the last judgment of its lease,
/// under `lease-expiry = once-a-lease`: zenoh-pico's mark of a peer received
/// (`vendor/zenoh-pico/src/transport/unicast/rx.c` @ `peer->common._received = true;`), which
/// a receipt sets and the judgment takes. A build whose domain leaves that rule out holds no flag
/// and no code of it: the mark is an array of [`RECEIPT_MARKS`] flags, as a `Bound` holds
/// none of a policy the build fixes.
pub(crate) struct ReceiptMark<F> {
    mark: [F; RECEIPT_MARKS],
}

/// How many flags a [`ReceiptMark`] holds: one where the build's domain allows
/// `once-a-lease`, none where it does not.
pub(crate) const RECEIPT_MARKS: usize =
    <crate::policy::LeaseExpiry as crate::policy_binding::PolicyValue>::DOMAIN
        .contains_index(crate::policy::LeaseExpiry::OnceALease as usize) as usize;

impl<F: FlagCell> ReceiptMark<F> {
    /// A mark that is not set.
    pub(crate) fn new() -> Self {
        Self {
            mark: core::array::from_fn(|_| F::new(false)),
        }
    }

    /// Set the mark: a message was received.
    #[inline]
    pub(crate) fn set(&self) {
        if let Some(mark) = self.mark.first() {
            mark.store(true, Ordering::Relaxed);
        }
    }

    /// The judgment of the lease at `now_ms`, its due or later, of a lease counted from the
    /// instant `from` holds: whether the mark was set, which it takes, so a receipt after it sets
    /// the next judgment's. A judgment that finds it counts the lease from itself, to the end of
    /// the millisecond before, so the next falls one lease after it, as zenoh-pico's lease task
    /// sleeps a lease once it has judged. The one body a link's judgment and a member's share.
    #[inline]
    pub(crate) fn keep_at<W: WordCell>(&self, from: &W, now_ms: u64) -> bool {
        let kept = self.mark.first().is_some_and(F::reset);
        if kept {
            from.store(now_ms.saturating_sub(1), Ordering::Release);
        }
        kept
    }
}

/// A `u64` written through a shared reference: `AtomicU64` or `Cell<u64>`. Additions wrap, as
/// an atomic's do.
pub trait WordCell {
    /// The flag of the same concurrency: a holder of words that marks an event beside them
    /// ([`ReceiptMark`]) needs no second parameter to name it.
    type Flag: FlagCell;
    /// A word holding `value`.
    fn new(value: u64) -> Self;
    /// The value, read with `order` where the word is atomic.
    fn load(&self, order: Ordering) -> u64;
    /// Write `value`, with `order` where the word is atomic.
    fn store(&self, value: u64, order: Ordering);
    /// Add `value` and answer the word as it was before.
    fn fetch_add(&self, value: u64, order: Ordering) -> u64;
    /// Take `value` away and answer the word as it was before.
    fn fetch_sub(&self, value: u64, order: Ordering) -> u64;
    /// Write `new` if the word holds `current`: `Ok` with the word as it was, or `Err` with the
    /// word it holds and nothing written.
    fn compare_exchange(
        &self,
        current: u64,
        new: u64,
        success: Ordering,
        failure: Ordering,
    ) -> Result<u64, u64>;
}

/// A `u32` count written through a shared reference: `AtomicU32` or `Cell<u32>`. A count is
/// read where its holder sends nothing, and kept at the width of the count it holds, so the change
/// of the lock's kind does not change its room.
pub trait CountCell {
    /// A count holding `value`.
    fn new(value: u32) -> Self;
    /// The count, read with `order` where it is atomic.
    fn load(&self, order: Ordering) -> u32;
    /// Count one more, with `order` where the count is atomic; a count at `u32::MAX` stays there.
    fn add_one(&self, order: Ordering);
    /// Count `n` more at once, as [`Self::add_one`] counts one: the count stops at `u32::MAX`.
    fn add(&self, n: u32, order: Ordering);
}

#[cfg(target_has_atomic = "32")]
impl CountCell for AtomicU32 {
    #[inline]
    fn new(value: u32) -> Self {
        AtomicU32::new(value)
    }

    #[inline]
    fn load(&self, order: Ordering) -> u32 {
        AtomicU32::load(self, order)
    }

    #[inline]
    fn add_one(&self, order: Ordering) {
        let _ = AtomicU32::try_update(self, order, Ordering::Relaxed, |count| count.checked_add(1));
    }

    #[inline]
    fn add(&self, n: u32, order: Ordering) {
        let _ = AtomicU32::try_update(self, order, Ordering::Relaxed, |count| {
            Some(count.saturating_add(n))
        });
    }
}

impl CountCell for Cell<u32> {
    #[inline]
    fn new(value: u32) -> Self {
        Cell::new(value)
    }

    #[inline]
    fn load(&self, _order: Ordering) -> u32 {
        self.get()
    }

    #[inline]
    fn add_one(&self, _order: Ordering) {
        self.set(self.get().saturating_add(1));
    }

    #[inline]
    fn add(&self, n: u32, _order: Ordering) {
        self.set(self.get().saturating_add(n));
    }
}

impl FlagCell for AtomicBool {
    #[inline]
    fn new(value: bool) -> Self {
        AtomicBool::new(value)
    }

    #[inline]
    fn load(&self, order: Ordering) -> bool {
        AtomicBool::load(self, order)
    }

    #[inline]
    fn store(&self, value: bool, order: Ordering) {
        AtomicBool::store(self, value, order);
    }

    #[cfg(target_has_atomic = "8")]
    #[inline]
    fn reset(&self) -> bool {
        self.swap(false, Ordering::Relaxed)
    }

    // A core without compare-and-swap (`thumbv6m`) has no swap of the core's flag: a read, then a
    // write of a flag that was set. A holder that needs the one step there holds portable-atomic's
    // flag, which has it.
    #[cfg(not(target_has_atomic = "8"))]
    #[inline]
    fn reset(&self) -> bool {
        let held = self.load(Ordering::Relaxed);
        if held {
            self.store(false, Ordering::Relaxed);
        }
        held
    }
}

// The flag of a core without compare-and-swap whose `reset` is one step, each access one critical
// section, as `AtomicWord` is that core's word.
#[cfg(not(target_has_atomic = "8"))]
impl FlagCell for portable_atomic::AtomicBool {
    #[inline]
    fn new(value: bool) -> Self {
        portable_atomic::AtomicBool::new(value)
    }

    #[inline]
    fn load(&self, order: Ordering) -> bool {
        portable_atomic::AtomicBool::load(self, order)
    }

    #[inline]
    fn store(&self, value: bool, order: Ordering) {
        portable_atomic::AtomicBool::store(self, value, order);
    }

    #[inline]
    fn reset(&self) -> bool {
        self.swap(false, Ordering::Relaxed)
    }
}

impl FlagCell for Cell<bool> {
    #[inline]
    fn new(value: bool) -> Self {
        Cell::new(value)
    }

    #[inline]
    fn load(&self, _order: Ordering) -> bool {
        self.get()
    }

    #[inline]
    fn store(&self, value: bool, _order: Ordering) {
        self.set(value);
    }

    #[inline]
    fn reset(&self) -> bool {
        self.replace(false)
    }
}

#[cfg(target_has_atomic = "64")]
impl WordCell for AtomicU64 {
    type Flag = AtomicBool;

    #[inline]
    fn new(value: u64) -> Self {
        AtomicU64::new(value)
    }

    #[inline]
    fn load(&self, order: Ordering) -> u64 {
        AtomicU64::load(self, order)
    }

    #[inline]
    fn store(&self, value: u64, order: Ordering) {
        AtomicU64::store(self, value, order);
    }

    #[inline]
    fn fetch_add(&self, value: u64, order: Ordering) -> u64 {
        AtomicU64::fetch_add(self, value, order)
    }

    #[inline]
    fn fetch_sub(&self, value: u64, order: Ordering) -> u64 {
        AtomicU64::fetch_sub(self, value, order)
    }

    #[inline]
    fn compare_exchange(
        &self,
        current: u64,
        new: u64,
        success: Ordering,
        failure: Ordering,
    ) -> Result<u64, u64> {
        AtomicU64::compare_exchange(self, current, new, success, failure)
    }
}

// Where the target has no 64-bit atomic this is the word (`AtomicWord`); a `no_std` build of a
// host builds it too, so its tests run it.
#[cfg(any(not(target_has_atomic = "64"), feature = "no_std"))]
impl WordCell for crate::atomic64::AtomicU64 {
    #[cfg(target_has_atomic = "8")]
    type Flag = AtomicBool;
    // Where the core has no swap, the flag whose `reset` is still one step.
    #[cfg(not(target_has_atomic = "8"))]
    type Flag = portable_atomic::AtomicBool;

    #[inline]
    fn new(value: u64) -> Self {
        crate::atomic64::AtomicU64::new(value)
    }

    #[inline]
    fn load(&self, order: Ordering) -> u64 {
        crate::atomic64::AtomicU64::load(self, order)
    }

    #[inline]
    fn store(&self, value: u64, order: Ordering) {
        crate::atomic64::AtomicU64::store(self, value, order);
    }

    #[inline]
    fn fetch_add(&self, value: u64, order: Ordering) -> u64 {
        crate::atomic64::AtomicU64::fetch_add(self, value, order)
    }

    #[inline]
    fn fetch_sub(&self, value: u64, order: Ordering) -> u64 {
        crate::atomic64::AtomicU64::fetch_sub(self, value, order)
    }

    #[inline]
    fn compare_exchange(
        &self,
        current: u64,
        new: u64,
        success: Ordering,
        failure: Ordering,
    ) -> Result<u64, u64> {
        crate::atomic64::AtomicU64::compare_exchange(self, current, new, success, failure)
    }
}

// The model checker's atomics, which a runtime's tests bind where its build binds the core's
// (`crate::atomic`).
#[cfg(all(feature = "model", any(unix, windows)))]
mod modelled {
    use super::{CountCell, FlagCell, Ordering, WordCell};
    use wz_host_sync::atomic::{AtomicBool, AtomicU32, AtomicU64};

    impl FlagCell for AtomicBool {
        fn new(value: bool) -> Self {
            AtomicBool::new(value)
        }

        fn load(&self, order: Ordering) -> bool {
            AtomicBool::load(self, order)
        }

        fn store(&self, value: bool, order: Ordering) {
            AtomicBool::store(self, value, order);
        }

        fn reset(&self) -> bool {
            self.swap(false, Ordering::Relaxed)
        }
    }

    impl CountCell for AtomicU32 {
        fn new(value: u32) -> Self {
            AtomicU32::new(value)
        }

        fn load(&self, order: Ordering) -> u32 {
            AtomicU32::load(self, order)
        }

        fn add_one(&self, order: Ordering) {
            self.add(1, order);
        }

        fn add(&self, n: u32, order: Ordering) {
            let _ = self.try_update(order, Ordering::Relaxed, |count| {
                Some(count.saturating_add(n))
            });
        }
    }

    impl WordCell for AtomicU64 {
        type Flag = AtomicBool;

        fn new(value: u64) -> Self {
            AtomicU64::new(value)
        }

        fn load(&self, order: Ordering) -> u64 {
            AtomicU64::load(self, order)
        }

        fn store(&self, value: u64, order: Ordering) {
            AtomicU64::store(self, value, order);
        }

        fn fetch_add(&self, value: u64, order: Ordering) -> u64 {
            AtomicU64::fetch_add(self, value, order)
        }

        fn fetch_sub(&self, value: u64, order: Ordering) -> u64 {
            AtomicU64::fetch_sub(self, value, order)
        }

        fn compare_exchange(
            &self,
            current: u64,
            new: u64,
            success: Ordering,
            failure: Ordering,
        ) -> Result<u64, u64> {
            AtomicU64::compare_exchange(self, current, new, success, failure)
        }
    }
}

impl WordCell for Cell<u64> {
    type Flag = Cell<bool>;

    #[inline]
    fn new(value: u64) -> Self {
        Cell::new(value)
    }

    #[inline]
    fn load(&self, _order: Ordering) -> u64 {
        self.get()
    }

    #[inline]
    fn store(&self, value: u64, _order: Ordering) {
        self.set(value);
    }

    #[inline]
    fn fetch_add(&self, value: u64, _order: Ordering) -> u64 {
        let before = self.get();
        self.set(before.wrapping_add(value));
        before
    }

    #[inline]
    fn fetch_sub(&self, value: u64, _order: Ordering) -> u64 {
        let before = self.get();
        self.set(before.wrapping_sub(value));
        before
    }

    #[inline]
    fn compare_exchange(
        &self,
        current: u64,
        new: u64,
        _success: Ordering,
        _failure: Ordering,
    ) -> Result<u64, u64> {
        let held = self.get();
        if held == current {
            self.set(new);
            Ok(held)
        } else {
            Err(held)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flag_round<F: FlagCell>() {
        let flag = F::new(false);
        assert!(!flag.load(Ordering::Relaxed), "made lowered");
        flag.store(true, Ordering::Release);
        assert!(flag.load(Ordering::Acquire), "raised");
        flag.store(false, Ordering::Relaxed);
        assert!(!flag.load(Ordering::Relaxed), "lowered again");
        assert!(F::new(true).load(Ordering::Relaxed), "made raised");
    }

    fn word_round<W: WordCell>() {
        let word = W::new(7);
        assert_eq!(
            word.fetch_add(1, Ordering::SeqCst),
            7,
            "the add answers the word before"
        );
        assert_eq!(word.load(Ordering::SeqCst), 8);
        assert_eq!(
            word.fetch_sub(1, Ordering::SeqCst),
            8,
            "the take answers the word before"
        );
        assert_eq!(word.load(Ordering::SeqCst), 7);
        word.store(u64::MAX, Ordering::SeqCst);
        assert_eq!(word.fetch_add(1, Ordering::SeqCst), u64::MAX);
        assert_eq!(
            word.load(Ordering::SeqCst),
            0,
            "an add wraps, as the atomic's does"
        );
        assert_eq!(word.fetch_sub(1, Ordering::SeqCst), 0);
        assert_eq!(word.load(Ordering::SeqCst), u64::MAX, "a take wraps too");
        assert_eq!(
            word.compare_exchange(5, 9, Ordering::AcqRel, Ordering::Acquire),
            Err(u64::MAX),
            "a word that does not hold the value is not written"
        );
        assert_eq!(word.load(Ordering::SeqCst), u64::MAX);
        assert_eq!(
            word.compare_exchange(u64::MAX, 9, Ordering::AcqRel, Ordering::Acquire),
            Ok(u64::MAX),
            "a word that holds it is"
        );
        assert_eq!(word.load(Ordering::SeqCst), 9);
    }

    /// The cell answers what the atomic answers, so a profile that binds either sees the same
    /// values from the same writes.
    #[test]
    fn a_cell_flag_reads_as_the_atomic_one() {
        flag_round::<AtomicBool>();
        flag_round::<Cell<bool>>();
    }

    #[test]
    fn a_cell_word_counts_and_wraps_as_the_atomic_one() {
        word_round::<AtomicU64>();
        word_round::<Cell<u64>>();
    }

    /// The word of a target with no 64-bit atomic counts, wraps and compares as the core's does,
    /// and is as wide. Turned red by an access of it that answers the word after the write, or a
    /// compare that writes where the word does not hold the value (`WordCell` for
    /// `crate::atomic64::AtomicU64`).
    #[cfg(feature = "no_std")]
    #[test]
    fn the_word_of_a_target_with_no_64_bit_atomic_reads_as_the_cores() {
        word_round::<crate::atomic64::AtomicU64>();
        assert_eq!(core::mem::size_of::<crate::atomic64::AtomicU64>(), 8);
    }

    fn count_round<N: CountCell>() {
        let count = N::new(0);
        count.add_one(Ordering::Relaxed);
        count.add_one(Ordering::Relaxed);
        assert_eq!(count.load(Ordering::Relaxed), 2, "two counted");
        let full = N::new(u32::MAX);
        full.add_one(Ordering::Relaxed);
        assert_eq!(
            full.load(Ordering::Relaxed),
            u32::MAX,
            "a full count stays full"
        );
        count.add(5, Ordering::Relaxed);
        assert_eq!(count.load(Ordering::Relaxed), 7, "five more at once");
        let near = N::new(u32::MAX - 1);
        near.add(5, Ordering::Relaxed);
        assert_eq!(
            near.load(Ordering::Relaxed),
            u32::MAX,
            "a count past its width stops there"
        );
    }

    /// The cell counts as the atomic does, one at a time or many at once, at the same width, and
    /// stops where the atomic stops. Turned red by a count that wraps, or one wider than the `u32`
    /// it holds (`CountCell`).
    #[test]
    fn a_cell_count_counts_and_stops_as_the_atomic_one_at_its_width() {
        count_round::<AtomicU32>();
        count_round::<Cell<u32>>();
        assert_eq!(core::mem::size_of::<Cell<u32>>(), 4);
        assert_eq!(core::mem::size_of::<AtomicU32>(), 4);
    }
}
