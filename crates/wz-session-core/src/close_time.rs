// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What is left of the time a session's close is given, as the sends that wait in their links read
//! it.
//!
//! A send whose link writes it whole in its call waits there for its peer, under what serialises
//! the session's sends, and a close of the session waits behind it. No lock lets the close reach
//! that send, so the close says that it stands in a word of the session's ([`CloseTime`]), which
//! the session lends to each link as it is placed ([`CloseTimeLend`],
//! [`BoxedLinkDriver::lend_close_time`](crate::link::BoxedLinkDriver::lend_close_time)): the send
//! reads it at each turn of its wait and gives up once nothing is left. It is a deadline handed down
//! from the caller to what it waits for, as a budget: each wait made since the close began is taken
//! off it, whichever send or link made it, so all of them together last no longer than the close may.
//!
//! The word is a length and not a time, so nothing of it needs the clock of the session and that of
//! the stack to be one. A wait begun before the close reads the word again after
//! [`CloseTime::LOOK_US`] at most, and the turn the close began in is taken off whole.

use core::ptr::NonNull;
use core::sync::atomic::{AtomicPtr, AtomicU32, Ordering};

/// What is left of a session's close, in microseconds, once it began: the session's, which outlives
/// every wait on a link it is lent to.
#[derive(Debug)]
pub struct CloseTime(AtomicU32);

impl CloseTime {
    /// No close began.
    const NONE: u32 = u32::MAX;

    /// The longest turn of a wait made while no close began: how late a send may find that one did.
    pub const LOOK_US: u64 = 100_000;

    /// The word of a session no close of which began.
    pub const fn new() -> Self {
        Self(AtomicU32::new(Self::NONE))
    }

    /// The session's close begins with `given_us` for all that waits: once, a later close of the
    /// session being given what the first left.
    pub fn begin(&self, given_us: u64) {
        let given = u32::try_from(given_us).unwrap_or(Self::NONE);
        let _ = self.0.compare_exchange(
            Self::NONE,
            given.min(Self::NONE - 1),
            Ordering::Release,
            Ordering::Relaxed,
        );
    }

    /// What is left of the close, in microseconds; `None` while none began.
    pub fn left_us(&self) -> Option<u64> {
        match self.0.load(Ordering::Acquire) {
            Self::NONE => None,
            left_us => Some(u64::from(left_us)),
        }
    }

    /// A wait of `waited_us` was made: nothing where no close began.
    pub fn spend(&self, waited_us: u64) {
        let waited = u32::try_from(waited_us).unwrap_or(u32::MAX);
        let _ = self
            .0
            .try_update(Ordering::AcqRel, Ordering::Relaxed, |left| {
                (left != Self::NONE).then(|| left.saturating_sub(waited))
            });
    }
}

impl Default for CloseTime {
    fn default() -> Self {
        Self::new()
    }
}

/// A session's word as it is lent to a link ([`CloseTimeSeat::lend`]).
#[derive(Debug, Clone, Copy)]
pub struct CloseTimeLend(NonNull<CloseTime>);

// SAFETY: the word is an atomic, reached through shared references on any thread, and lives as long
// as every wait on a link it is lent to (`CloseTimeLend::new`'s contract).
unsafe impl Send for CloseTimeLend {}
// SAFETY: as `Send`.
unsafe impl Sync for CloseTimeLend {}

impl CloseTimeLend {
    /// The lend of `word` to the links of its session.
    ///
    /// # Safety
    /// `word` stays where it lies, and is not dropped, for as long as a send may wait on a link it
    /// is lent to.
    pub unsafe fn new(word: &CloseTime) -> Self {
        Self(NonNull::from(word))
    }
}

/// Where a link reads what is left of its session's close: the word lent to it, none before, and
/// for a link no session closes beside a send.
#[derive(Debug)]
pub struct CloseTimeSeat(AtomicPtr<CloseTime>);

impl CloseTimeSeat {
    /// A seat no word was lent to yet.
    pub const fn empty() -> Self {
        Self(AtomicPtr::new(core::ptr::null_mut()))
    }

    /// Read the word `lend` names from now on.
    pub fn lend(&self, lend: CloseTimeLend) {
        self.0.store(lend.0.as_ptr(), Ordering::Release);
    }

    /// The word lent, if one was.
    fn word(&self) -> Option<&CloseTime> {
        // SAFETY: a pointer stored here is a lend's, whose word outlives every wait on the link
        // (`CloseTimeLend::new`).
        unsafe { self.0.load(Ordering::Acquire).as_ref() }
    }

    /// The next turn of a wait that may go on for `left_us`, in microseconds: no longer than what is
    /// left of the close, or, while none began, than its caller may go without asking again.
    pub fn turn_us(&self, left_us: u64) -> u64 {
        let Some(word) = self.word() else {
            return left_us;
        };
        left_us.min(word.left_us().unwrap_or(CloseTime::LOOK_US))
    }

    /// Take a wait of `waited_us` off what is left of the close, and say whether nothing is: `false`
    /// while none began.
    pub fn spent(&self, waited_us: u64) -> bool {
        self.word().is_some_and(|word| {
            word.spend(waited_us);
            word.left_us() == Some(0)
        })
    }
}

impl Default for CloseTimeSeat {
    fn default() -> Self {
        Self::empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A close takes every wait made since it began off the one time it is given, and a later close
    /// is given no more. Turned red by a wait that is not taken off, or by a second beginning that
    /// gives the time anew.
    #[test]
    fn the_waits_of_a_close_are_taken_off_the_one_time_it_is_given() {
        let word = CloseTime::new();
        word.spend(7);
        assert_eq!(
            word.left_us(),
            None,
            "a wait before the close is no wait of it"
        );
        word.begin(100);
        word.spend(30);
        word.begin(100);
        assert_eq!(word.left_us(), Some(70));
        word.spend(u64::MAX);
        assert_eq!(word.left_us(), Some(0));
    }

    /// The longest time a close can be given is a time and not the word of no close. Turned red by a
    /// close that writes `CloseTime::NONE` for it.
    #[test]
    fn a_close_given_all_the_time_there_is_began() {
        let word = CloseTime::new();
        word.begin(u64::MAX);
        assert_eq!(word.left_us(), Some(u64::from(u32::MAX) - 1));
    }

    /// A link lent no word waits its whole wait in one turn; one lent a word asks again after a look
    /// while no close began, and no later than what is left once one did. Turned red by a turn longer
    /// than either.
    #[test]
    fn a_turn_of_a_wait_ends_by_a_look_and_by_what_is_left_of_the_close() {
        let word = CloseTime::new();
        let seat = CloseTimeSeat::empty();
        let long = 10 * CloseTime::LOOK_US;
        assert_eq!(seat.turn_us(long), long);
        assert!(!seat.spent(long), "no word is lent");
        // SAFETY: the word stands past the seat's last use.
        seat.lend(unsafe { CloseTimeLend::new(&word) });
        assert_eq!(seat.turn_us(long), CloseTime::LOOK_US);
        assert_eq!(seat.turn_us(5), 5);
        assert!(!seat.spent(CloseTime::LOOK_US), "no close began");
        word.begin(3 * CloseTime::LOOK_US);
        assert_eq!(seat.turn_us(long), 3 * CloseTime::LOOK_US);
        assert!(!seat.spent(CloseTime::LOOK_US));
        assert_eq!(seat.turn_us(long), 2 * CloseTime::LOOK_US);
        assert!(seat.spent(long), "nothing is left");
        assert_eq!(seat.turn_us(long), 0);
    }
}
