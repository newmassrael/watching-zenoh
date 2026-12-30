// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The one line the links of a session wait in whose reads stopped before a message there is no room
//! for: an answer to a get whose call runs, with no place to wait for its end in
//! (`SessionTables::place_answer`), or a Declare the room of the declaration watches has no place for.
//!
//! What comes free is handed over: it is kept for the link that waited longest for it, and a link that
//! asks for it later finds it taken. This is the ticket lock's order and the direct hand-off of a strong
//! semaphore. A turn is spent where its link takes what it waited for, never where the link is told, so
//! a link told of room that another took meanwhile keeps its turn. Of the `n` links in line each other
//! link takes what a link waits for once at the most before it does, as one that took it asks for its
//! next message behind every link that waits then.
//!
//! A link waits for a call of the get its message answers or for a place, whichever comes first. The
//! call is kept for the first link of that get, so a link of another get never waits for it; a place is
//! kept for the first link of all that wait for an answer, whose bytes gather for it as no link passes
//! it. A link that waits for the watches' room takes no part in either.
//!
//! The words are written under the session's lock alone, by which a link that asks, one that leaves
//! the line and one that frees what the line waits for come one after another. Whoever frees something,
//! or leaves the line, tells the links it may be for ([`told`]) before that lock is let go of.

use core::num::NonZeroU16;

use crate::atomic::{AtomicU32, Ordering};
use crate::session_tables::PendingGetHandle;

/// What a link in line waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Waited(u16);

impl Waited {
    /// A place in the room of the session's declaration watches.
    pub const WATCHES: Self = Self(0);

    /// The call of `get`, or a place to wait for its end in.
    pub fn answer_of(get: PendingGetHandle) -> Self {
        // The half of the handle that names the row is never zero.
        Self(get.to_bits().get() as u16)
    }

    /// The row of the get the message answers, as [`PendingGetHandle::to_bits`] names it in its low
    /// half: `None` for a Declare. Read of a link in line, the row holds that get still or none: each
    /// get's end tells its links before its row is let go of.
    pub fn row(self) -> Option<NonZeroU16> {
        NonZeroU16::new(self.0)
    }
}

/// What there is for a link in line, asked with the tables held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Has {
    /// Its message needs nothing any more: the get is over.
    Unneeded,
    /// What it waits for alone: no call of the get runs or is waited for, or the watches have room.
    Free,
    /// A place at the most: a call of the get runs, or something waits for one.
    Busy,
}

/// Where a link stands among those that wait for the same as it asks for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Turn {
    /// No link waits longer for the same: the call of its get is its, or the room of the watches.
    pub first_of_its: bool,
    /// No link waits longer for an answer: a place is its.
    pub first_of_all: bool,
}

impl Turn {
    /// The turn of who asks where no link waits, and of who takes no turn: a session's own answers.
    pub const ALONE: Self = Self {
        first_of_its: true,
        first_of_all: true,
    };
}

/// A link's place in the line: its turn in the high half, from one on, and what it waits for in the
/// low one. Zero for a link that does not wait.
#[derive(Debug)]
pub struct LinePlace(AtomicU32);

impl Default for LinePlace {
    fn default() -> Self {
        Self::new()
    }
}

impl LinePlace {
    /// The place of a link that does not wait.
    pub const fn new() -> Self {
        Self(AtomicU32::new(0))
    }

    /// The link's turn, and what it waits for: `None` where it does not wait.
    fn waits(&self) -> Option<(u16, Waited)> {
        let word = self.0.load(Ordering::Relaxed);
        let turn = (word >> 16) as u16;
        (turn != 0).then_some((turn, Waited(word as u16)))
    }

    /// What the link waits for: `None` where it does not wait.
    pub fn waited(&self) -> Option<Waited> {
        self.waits().map(|(_, waited)| waited)
    }

    fn set(&self, turn: u16, waited: Waited) {
        let word = (u32::from(turn) << 16) | u32::from(waited.0);
        self.0.store(word, Ordering::Relaxed);
    }
}

/// The turn the link at `own` has as it asks for `waited`, whether it is in `line` or not.
pub fn turn<'l>(
    line: impl Iterator<Item = &'l LinePlace>,
    own: &LinePlace,
    waited: Waited,
) -> Turn {
    let mine = own.waits().map_or(u16::MAX, |(turn, _)| turn);
    let mut found = Turn::ALONE;
    for other in line {
        let Some((turn, theirs)) = other.waits() else {
            continue;
        };
        if core::ptr::eq(other, own) {
            continue;
        }
        let ahead = turn <= mine;
        found.first_of_its &= !(ahead && theirs == waited);
        found.first_of_all &= !(ahead && theirs != Waited::WATCHES);
    }
    found
}

/// Have the link at `own` wait for `waited`: behind every link of `line`, or where it stands in it.
pub fn join<'l>(line: impl Iterator<Item = &'l LinePlace>, own: &LinePlace, waited: Waited) {
    let turn = match own.waits() {
        Some((turn, _)) => turn,
        None => {
            let waiting = line.filter(|place| place.waits().is_some()).count();
            u16::try_from(waiting).map_or(u16::MAX, |waiting| waiting.saturating_add(1))
        }
    };
    own.set(turn, waited);
}

/// Have the link at `own` wait no more, each behind it one place on: whether it waited.
pub fn leave<'l>(line: impl Iterator<Item = &'l LinePlace>, own: &LinePlace) -> bool {
    let Some((mine, _)) = own.waits() else {
        return false;
    };
    own.0.store(0, Ordering::Relaxed);
    for other in line {
        if let Some((turn, waited)) = other.waits().filter(|(turn, _)| *turn > mine) {
            other.set(turn.saturating_sub(1), waited);
        }
    }
    true
}

/// Whether the link at `own` is told to ask again, there being `has` for it: what it waits for may be
/// its, or it needs nothing. One told keeps its turn until it takes it ([`leave`]).
pub fn told<'l>(line: impl Iterator<Item = &'l LinePlace>, own: &LinePlace, has: Has) -> bool {
    let Some(waited) = own.waited() else {
        return false;
    };
    if has == Has::Unneeded {
        return true;
    }
    let turn = turn(line, own, waited);
    (has == Has::Free && turn.first_of_its) || (waited != Waited::WATCHES && turn.first_of_all)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use std::vec::Vec;

    /// The calls of a get, as [`Waited::answer_of`] names the row of one.
    const fn of_get(row: u16) -> Waited {
        Waited(row + 1)
    }

    fn places<const N: usize>() -> [LinePlace; N] {
        core::array::from_fn(|_| LinePlace::new())
    }

    /// The first in line has the room, and each get's first its call, whoever asks later; one that took
    /// its turn stands behind all that wait as it asks again, and one that leaves lets the others on.
    /// Turned red by a turn kept past its taking, or by one a link that comes later has.
    #[test]
    fn the_longest_waiting_link_has_what_comes_free() {
        let line: [LinePlace; 4] = places();
        let turn = |at: usize, waited| super::turn(line.iter(), &line[at], waited);
        let (one, other) = (of_get(0), of_get(1));
        assert_eq!(turn(0, one), Turn::ALONE);
        for (at, waited) in [(2, one), (0, other), (3, one)] {
            join(line.iter(), &line[at], waited);
        }
        let of = |first_of_its, first_of_all| Turn {
            first_of_its,
            first_of_all,
        };
        assert_eq!(turn(2, one), of(true, true));
        assert_eq!(turn(0, other), of(true, false), "its get's first");
        assert_eq!(turn(3, one), of(false, false));
        assert_eq!(turn(1, one), of(false, false), "one that comes later");
        assert_eq!(turn(1, of_get(2)), of(true, false));
        // Asked again and left again, a link stands where it stood.
        join(line.iter(), &line[2], one);
        assert_eq!(turn(2, one), of(true, true));

        assert!(leave(line.iter(), &line[2]));
        assert!(!leave(line.iter(), &line[2]), "it waits no more");
        assert_eq!(turn(0, other), of(true, true));
        assert_eq!(turn(3, one), of(true, false));
        join(line.iter(), &line[2], one);
        assert_eq!(turn(2, one), of(false, false), "behind them all");
        assert_eq!(turn(3, one), of(true, false));
    }

    /// Who is told: every link that needs nothing more, the first of a get whose call is free, and the
    /// first of all where a place may be. A link that waits for the watches is told of their room alone,
    /// and stands before no answer. Turned red by a line that tells every link, or that has a Declare
    /// hold back the answers behind it.
    #[test]
    fn those_told_are_those_what_came_free_may_be_for() {
        let line: [LinePlace; 4] = places();
        let told = |has| core::array::from_fn(|at| super::told(line.iter(), &line[at], has));
        assert_eq!(told(Has::Unneeded), [false; 4], "none waits");
        join(line.iter(), &line[3], Waited::WATCHES);
        join(line.iter(), &line[1], of_get(0));
        join(line.iter(), &line[2], of_get(1));
        join(line.iter(), &line[0], of_get(0));
        assert_eq!(told(Has::Unneeded), [true; 4]);
        assert_eq!(told(Has::Free), [false, true, true, true]);
        assert_eq!(told(Has::Busy), [false, true, false, false]);
    }

    /// The links of the search, and the gets they answer.
    const LINKS: usize = 3;
    const GETS: usize = 2;
    /// The get each answer of a link is of, in the order the link brings them.
    const BRINGS: [&[usize]; LINKS] = [&[0, 0, 1], &[0, 1], &[1, 0]];

    /// What a link does next.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    enum Link {
        /// Asks for the answer it brings next, or has brought them all.
        Reads,
        /// Holds a place for the answer it read, not kept in it yet.
        Holds(usize),
        /// Stopped before an answer, until it is told.
        Stopped,
        Lost,
    }

    /// What the thread that hands what waited for the calls of a get does.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    enum Walk {
        None,
        /// Looks for what waits.
        Looks,
        /// Is in the call of one that waited, whose place it gives back after.
        Hands,
    }

    /// The state of the searched session, but for the words of the line, which are its links' turns.
    #[derive(Clone, Debug, PartialEq, Eq, Hash)]
    struct State {
        links: [Link; LINKS],
        /// How many answers each link was done with.
        brought: [usize; LINKS],
        line: [u32; LINKS],
        /// How often each link took what another waits for since that one joined the line.
        passed: [[u8; LINKS]; LINKS],
        places: usize,
        over: [bool; GETS],
        /// Whether a call of the get that no walk makes runs, and whether something is left to a call.
        runs: [bool; GETS],
        left: [bool; GETS],
        walks: [Walk; GETS],
        waiting: [usize; GETS],
    }

    impl State {
        fn begun(places: usize) -> Self {
            Self {
                links: [Link::Reads; LINKS],
                brought: [0; LINKS],
                line: [0; LINKS],
                passed: [[0; LINKS]; LINKS],
                places,
                over: [false; GETS],
                runs: [false; GETS],
                left: [false; GETS],
                walks: [Walk::None; GETS],
                waiting: [0; GETS],
            }
        }

        /// Do `with` to the line's words.
        fn in_line<T>(&mut self, with: impl FnOnce(&[LinePlace]) -> T) -> T {
            let line = self.line.map(|word| LinePlace(AtomicU32::new(word)));
            let found = with(&line);
            self.line = line.map(|place| place.0.load(Ordering::Relaxed));
            found
        }

        /// Whether a call of `get` runs, the walk's or another; it is left what waits, as
        /// `CallLatch::leave` leaves it.
        fn leaves(&mut self, get: usize) -> bool {
            let runs = self.runs[get] || self.walks[get] == Walk::Hands;
            self.left[get] |= runs;
            runs
        }

        /// Tell the line, as `Session::tell_line` does.
        fn tell(&mut self) {
            for link in 0..LINKS {
                let waited = self.in_line(|line| line[link].waited());
                let Some(row) = waited.and_then(Waited::row) else {
                    continue;
                };
                if self.links[link] != Link::Stopped {
                    continue;
                }
                let get = usize::from(row.get()) - 1;
                let has = if self.over[get] {
                    Has::Unneeded
                } else if self.leaves(get) || self.waiting[get] > 0 {
                    Has::Busy
                } else {
                    Has::Free
                };
                if self.in_line(|line| told(line.iter(), &line[link], has)) {
                    self.links[link] = Link::Reads;
                }
            }
        }

        fn leave_line(&mut self, link: usize) {
            if self.in_line(|line| leave(line.iter(), &line[link])) {
                self.passed[link] = [0; LINKS];
                self.tell();
            }
        }

        /// `link` took a call of `get`, or a place where `get` is none: it passed each link that waits
        /// for the same.
        fn took(&mut self, link: usize, get: Option<usize>) {
            for other in (0..LINKS).filter(|&other| other != link) {
                let waited = self.in_line(|line| line[other].waited());
                let same = |get: usize| waited == Some(of_get(u16::try_from(get).unwrap()));
                if waited.is_some() && get.is_none_or(same) {
                    self.passed[other][link] += 1;
                }
            }
        }

        /// `link` asks for the answer it brings next, as `DirectSink::take_for_answer` does.
        fn asks(&mut self, link: usize) {
            let get = BRINGS[link][self.brought[link]];
            if self.over[get] {
                self.brought[link] += 1;
                return self.leave_line(link);
            }
            let waited = of_get(u16::try_from(get).unwrap());
            let turn = self.in_line(|line| turn(line.iter(), &line[link], waited));
            let busy = self.leaves(get) || self.waiting[get] > 0;
            if !busy && turn.first_of_its {
                self.runs[get] = true;
                self.left[get] = false;
                self.took(link, Some(get));
                self.brought[link] += 1;
                self.leave_line(link);
            } else if busy && turn.first_of_all && self.places > 0 {
                self.places -= 1;
                self.took(link, None);
                self.links[link] = Link::Holds(get);
                self.leave_line(link);
            } else {
                self.in_line(|line| join(line.iter(), &line[link], waited));
                self.links[link] = Link::Stopped;
            }
        }

        /// `link` hands the answer it holds a place for, as `SessionTables::admit_reply_placed` does.
        fn hands(&mut self, link: usize, get: usize) {
            self.brought[link] += 1;
            self.links[link] = Link::Reads;
            if self.over[get] {
                self.places += 1;
                self.tell();
            } else if self.leaves(get) || self.waiting[get] > 0 {
                self.waiting[get] += 1;
            } else {
                // Handed in a call that is free: the place is let go of.
                self.places += 1;
                self.runs[get] = true;
                self.left[get] = false;
                self.tell();
            }
        }

        /// The states the session may be in next.
        fn next(&self) -> Vec<Self> {
            let mut next = Vec::new();
            let mut may = |step: &dyn Fn(&mut Self)| {
                let mut state = self.clone();
                step(&mut state);
                next.push(state);
            };
            for link in 0..LINKS {
                match self.links[link] {
                    Link::Reads if self.brought[link] < BRINGS[link].len() => {
                        may(&|state| state.asks(link));
                    }
                    Link::Holds(get) => may(&|state| state.hands(link, get)),
                    Link::Reads | Link::Stopped | Link::Lost => {}
                }
                // One link is lost at any time.
                if self.links[link] != Link::Lost && !self.links.contains(&Link::Lost) {
                    may(&|state| {
                        if let Link::Holds(_) = state.links[link] {
                            state.places += 1;
                            state.tell();
                        }
                        state.links[link] = Link::Lost;
                        state.leave_line(link);
                    });
                }
            }
            for get in 0..GETS {
                // A call no walk makes ends: what was left to it is walked by its maker.
                if self.runs[get] {
                    may(&|state| {
                        state.runs[get] = false;
                        if core::mem::take(&mut state.left[get]) && state.walks[get] == Walk::None {
                            state.walks[get] = Walk::Looks;
                        }
                    });
                }
                match self.walks[get] {
                    Walk::None => {}
                    Walk::Looks => may(&|state| {
                        if state.runs[get] {
                            // What waits is left to the end of that call.
                            state.walks[get] = Walk::None;
                            state.tell();
                        } else if state.waiting[get] > 0 {
                            state.waiting[get] -= 1;
                            state.walks[get] = Walk::Hands;
                        } else {
                            state.walks[get] = Walk::None;
                            state.tell();
                        }
                    }),
                    Walk::Hands => may(&|state| {
                        state.places += 1;
                        state.walks[get] = Walk::Looks;
                        state.left[get] = false;
                        state.tell();
                    }),
                }
                // The second get may end at any time.
                if get == 1 && !self.over[get] {
                    may(&|state| {
                        state.over[get] = true;
                        state.places += core::mem::take(&mut state.waiting[get]);
                        state.tell();
                    });
                }
            }
            next
        }
    }

    /// Every schedule of three links that answer two gets, a link lost and a get ended at any time, with
    /// room for one answer to wait and for two: no link is left stopped where nothing goes on, and what
    /// a link waits for is taken by each other link once at the most before it. CONTROL: some link was
    /// passed so by another, and one waited behind two. Turned red by a rule that lets a link that comes
    /// later take what came free ([`turn`]), and by a link that leaves the line and tells none ([`told`]).
    #[test]
    fn no_link_is_left_waiting_or_passed_twice_in_any_schedule() {
        for places in [1, 2] {
            let mut seen = HashSet::from([State::begun(places)]);
            let mut open: Vec<_> = seen.iter().cloned().collect();
            let (mut passed, mut behind_two) = (0, false);
            while let Some(state) = open.pop() {
                passed = passed.max(state.passed.iter().flatten().copied().max().unwrap_or(0));
                behind_two |= state.line.iter().any(|word| word >> 16 == 3);
                assert!(passed <= 1, "passed twice: {state:?}");
                let next = state.next();
                let goes_on = next.iter().any(|next| {
                    // A link lost or a get ended is no step the others may count on.
                    next.links.contains(&Link::Lost) == state.links.contains(&Link::Lost)
                        && next.over == state.over
                });
                assert!(
                    goes_on || !state.links.contains(&Link::Stopped),
                    "a link is left: {state:?}"
                );
                for next in next {
                    if seen.insert(next.clone()) {
                        open.push(next);
                    }
                }
            }
            assert_eq!((passed, behind_two), (1, true), "CONTROL: {places}");
        }
    }
}
