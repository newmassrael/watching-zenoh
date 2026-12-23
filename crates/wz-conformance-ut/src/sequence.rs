// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The sequence numbers of the test management protocol.
//!
//! The lower tester numbers every `command`, `reset` and `run-procedure`: the first after a
//! `hello-reply` is 1 and each next one is one more, `reset` included, which does not start the
//! numbers again. It sends the next one only once the last is confirmed, so the upper tester holds
//! the last confirm alone: the last number sent again is answered with that confirm and not
//! carried out again, and any number that is neither the last nor the next is answered with the
//! result `sequence` and not carried out. The rule is the same on every platform, so the lower
//! tester's exchange does not depend on where the upper tester runs.

/// What the upper tester does with a numbered message.
#[derive(Debug, PartialEq, Eq)]
pub enum Admission<'a, C> {
    /// The next number: carry the message out, then record its confirm.
    Run,
    /// The last number again: answer with its confirm, without carrying it out.
    Replay(&'a C),
    /// Neither: answer with the result `sequence`, without carrying it out.
    Refuse {
        /// The number the upper tester would have carried out.
        expected: u64,
    },
}

/// A confirm recorded under a number that is not the one [`Sequencer::admit`] lets run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotNext {
    pub number: u64,
    pub expected: u64,
}

/// The sequence numbers seen since the last `hello-reply`, and the last confirm.
#[derive(Debug)]
pub struct Sequencer<C> {
    last: Option<(u64, C)>,
}

impl<C> Default for Sequencer<C> {
    fn default() -> Self {
        Self::new()
    }
}

impl<C> Sequencer<C> {
    /// No number seen: the next is 1.
    pub const fn new() -> Self {
        Sequencer { last: None }
    }

    /// The number the next message carried out must carry; none once the last is `u64::MAX`.
    pub fn next(&self) -> Option<u64> {
        match &self.last {
            None => Some(1),
            Some((last, _)) => last.checked_add(1),
        }
    }

    /// What to do with a message numbered `number`.
    pub fn admit(&self, number: u64) -> Admission<'_, C> {
        if let Some((last, confirm)) = &self.last {
            if number == *last {
                return Admission::Replay(confirm);
            }
        }
        match self.next() {
            Some(next) if number == next => Admission::Run,
            // Past u64::MAX no number is next; the last stays the only one answered.
            next => Admission::Refuse {
                expected: next.unwrap_or(u64::MAX),
            },
        }
    }

    /// Records the confirm of the message numbered `number`, which was carried out, so that the
    /// number sent again is answered with it. Refused when `number` is not the next.
    pub fn record(&mut self, number: u64, confirm: C) -> Result<(), NotNext> {
        match self.next() {
            Some(next) if number == next => {
                self.last = Some((number, confirm));
                Ok(())
            }
            next => Err(NotNext {
                number,
                expected: next.unwrap_or(u64::MAX),
            }),
        }
    }

    /// A new `hello-reply`: the numbers start again at 1.
    pub fn restart(&mut self) {
        self.last = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_number_is_one() {
        let s: Sequencer<&str> = Sequencer::new();
        assert_eq!(s.next(), Some(1));
        assert_eq!(s.admit(1), Admission::Run);
        assert_eq!(s.admit(0), Admission::Refuse { expected: 1 });
        assert_eq!(s.admit(2), Admission::Refuse { expected: 1 });
    }

    #[test]
    fn the_last_number_again_is_answered_with_its_confirm() {
        let mut s = Sequencer::new();
        s.record(1, "ok-1").unwrap();
        assert_eq!(s.admit(1), Admission::Replay(&"ok-1"));
        assert_eq!(s.admit(2), Admission::Run);
        s.record(2, "ok-2").unwrap();
        assert_eq!(s.admit(2), Admission::Replay(&"ok-2"));
    }

    #[test]
    fn an_older_or_a_later_number_is_refused() {
        let mut s = Sequencer::new();
        s.record(1, "ok-1").unwrap();
        s.record(2, "ok-2").unwrap();
        // Only the last confirm is held: an older number is not replayed.
        assert_eq!(s.admit(1), Admission::Refuse { expected: 3 });
        assert_eq!(s.admit(4), Admission::Refuse { expected: 3 });
    }

    #[test]
    fn a_confirm_is_recorded_only_under_the_next_number() {
        let mut s = Sequencer::new();
        assert_eq!(
            s.record(2, "ok"),
            Err(NotNext {
                number: 2,
                expected: 1
            })
        );
        s.record(1, "ok-1").unwrap();
        assert_eq!(
            s.record(1, "again"),
            Err(NotNext {
                number: 1,
                expected: 2
            })
        );
        assert_eq!(s.admit(1), Admission::Replay(&"ok-1"));
    }

    #[test]
    fn a_new_hello_starts_the_numbers_again() {
        let mut s = Sequencer::new();
        s.record(1, "ok-1").unwrap();
        s.restart();
        assert_eq!(s.admit(1), Admission::Run);
        assert_eq!(s.next(), Some(1));
    }

    #[test]
    fn no_number_follows_the_largest() {
        let mut s = Sequencer { last: None };
        s.last = Some((u64::MAX, "last"));
        assert_eq!(s.next(), None);
        assert_eq!(s.admit(u64::MAX), Admission::Replay(&"last"));
        assert_eq!(s.admit(0), Admission::Refuse { expected: u64::MAX });
        assert!(s.record(0, "wrapped").is_err());
    }
}
