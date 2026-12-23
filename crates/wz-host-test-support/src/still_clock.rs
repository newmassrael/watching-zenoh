// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The time of a simulated world: a clock that stands still until the test moves it, which finds
//! by name a call that waits on it.
//!
//! The worlds behind the two C ABIs open their sessions on a program's time base over this clock
//! and turn them from one thread. A call of the program that waits, a put of congestion control
//! `BLOCK` with no room on its link, waits on a time its own thread would have to move. Every wait
//! reads the time at each look, so one that nothing ends reads it without bound: past the bound
//! the world states, the clock ends the run and says why, and no runner's deadline has to.

use std::cell::Cell;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

std::thread_local! {
    /// Whether this thread says the clock's word from inside a read (`StillClock::tell`), which
    /// reads the time once more.
    static TELLING: Cell<bool> = const { Cell::new(false) };
}

/// What tells the library the clock is read by that its time may have moved.
type Word = Arc<dyn Fn() + Send + Sync>;

/// A clock that stands still until it is moved, and how often it was read since the world last
/// turned.
pub struct StillClock {
    ns: AtomicU64,
    looks: AtomicUsize,
    most_looks: usize,
    word: Mutex<Option<Word>>,
}

impl StillClock {
    /// A clock at zero, read at most `most_looks` times between two turns of its world.
    pub fn new(most_looks: usize) -> Self {
        Self {
            ns: AtomicU64::new(0),
            looks: AtomicUsize::new(0),
            most_looks,
            word: Mutex::new(None),
        }
    }

    /// The word the clock says to the library that reads it, from here until [`Self::silence`].
    pub fn say_by(&self, word: impl Fn() + Send + Sync + 'static) {
        *self.word.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(word));
    }

    /// Say no word from here on: what the word is said to goes.
    pub fn silence(&self) {
        *self.word.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    /// Say the clock's word, which has every wait on it read it again; whether it has one to say.
    /// The reads the word itself makes are no look of a wait's.
    fn tell(&self) -> bool {
        let word = self
            .word
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let Some(word) = word else {
            return false;
        };
        TELLING.set(true);
        word();
        TELLING.set(false);
        true
    }

    /// The time in nanoseconds; none past the bound of reads with no turn between them, which only
    /// a wait on a time that stands still makes.
    fn look(&self) -> Option<u64> {
        (self.looks.fetch_add(1, Ordering::SeqCst) < self.most_looks)
            .then(|| self.ns.load(Ordering::SeqCst))
    }

    /// The library's read of the time, in nanoseconds. A wait nothing ends ends the run here: the
    /// call that waits gives its thread back to no guard, and a C function may not unwind out of
    /// it.
    ///
    /// The word is said from inside the read as well, though nothing moved: a wait on a clock the
    /// program moves sleeps until its link or that clock wakes it, so one that nothing is to wake
    /// would read the time once and be counted no further. A wait reads the time after it noted
    /// the wakes it has seen, so one woken from inside its read does not sleep.
    pub fn read_ns(&self) -> u64 {
        if TELLING.get() {
            return self.ns.load(Ordering::SeqCst);
        }
        self.tell();
        self.look().unwrap_or_else(|| {
            use std::io::Write;
            // Past the test harness, which keeps what a test prints until the test ends.
            let _ = writeln!(
                std::io::stderr(),
                "STALL: a call waits on the world's time, read {} times since the world last \
                 turned: the thread that would turn it is the one that waits",
                self.most_looks
            );
            std::process::abort()
        })
    }

    /// The time in milliseconds, as the test reads it: no look of a wait's.
    pub fn now_ms(&self) -> u64 {
        self.ns.load(Ordering::SeqCst) / 1_000_000
    }

    /// The world turns: a wait may see another time, or room, from here on.
    pub fn turned(&self) {
        self.looks.store(0, Ordering::SeqCst);
    }

    /// Move the time on by `ms` and say so. Panics on a clock with no word to say it by, whose
    /// world has ended.
    pub fn advance_ms(&self, ms: u64) {
        self.ns.fetch_add(ms * 1_000_000, Ordering::SeqCst);
        self.turned();
        assert!(self.tell(), "the world has not ended");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A clock that stands still answers its time as often as its bound says and no more, and a
    /// turn, or a move of its time, has it answered as often again. Turned red by a clock whose
    /// reads are not counted, where a call that waits on a turn its own thread would make never
    /// ends, or whose turn counts no read out, which ends a test that turns its world.
    #[test]
    fn a_wait_on_a_clock_that_stands_still_is_found() {
        const LOOKS: usize = 8;
        let clock = StillClock::new(LOOKS);
        clock.say_by(|| {});
        let stands_still = || (0..LOOKS).all(|_| clock.look().is_some()) && clock.look().is_none();
        assert!(stands_still(), "a new clock");
        clock.turned();
        assert!(stands_still(), "counted afresh from a turn");
        clock.advance_ms(1);
        assert!(stands_still(), "counted afresh from a move of the time");
        assert_eq!(clock.now_ms(), 1);
    }

    /// Each read of the library says the clock's word once, whose own read of the time is no look
    /// and says no other. Turned red by a word not said from inside a read, where a wait on this
    /// clock sleeps past the bound, or a word that counts its own reads.
    #[test]
    fn a_read_says_the_word_once() {
        let clock = Arc::new(StillClock::new(1));
        let said = Arc::new(AtomicUsize::new(0));
        let (read, count) = (Arc::downgrade(&clock), said.clone());
        clock.say_by(move || {
            count.fetch_add(1, Ordering::SeqCst);
            let clock = read.upgrade().expect("the clock the word is of");
            assert_eq!(clock.read_ns(), 0, "the word's own read");
        });
        assert_eq!(clock.read_ns(), 0);
        assert_eq!(said.load(Ordering::SeqCst), 1);
        clock.silence();
        clock.turned();
        assert_eq!(clock.read_ns(), 0);
        assert_eq!(said.load(Ordering::SeqCst), 1, "a silenced clock says none");
    }
}
