// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a test puts in the place of a wait on a condition variable, so that a test of a sender
//! that waits for room runs on one thread and judges no clock.
//!
//! While a [`Waits`] lives, a wait of its thread on a [`super::PlainCondvar`] does not sleep. It
//! gives the lock up and runs the next turn the test stated, which stands for what another thread
//! does meanwhile (the writer takes a frame, a second sender pushes), and is woken, no time having
//! passed, if that turn notified the variable it waits on. A turn that did not leaves it waiting,
//! as a lost wake-up does. With no turn left nobody acts, so the wait's whole limit passes at once
//! and it ends as timed out. [`now`] is the clock those waits move and nothing else does,
//! so what a wait is worth is exact.
//!
//! Without a [`Waits`] the clock is the runtime's, which stands still under a paused one, and a
//! wait is the condition variable's own.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

type Turn = Box<dyn FnOnce()>;

struct State {
    now: Instant,
    turns: VecDeque<Turn>,
    limits: Vec<Option<Duration>>,
    /// Each wait under way, the innermost last: the variable it is made on, and whether a notice
    /// reached it.
    waiting: Vec<(usize, bool)>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// The waits of this thread, answered by the test while this lives.
pub(crate) struct Waits(core::marker::PhantomData<*const ()>);

impl Waits {
    /// Nobody acts while this thread waits: each wait runs its limit out.
    pub(crate) fn alone() -> Self {
        let now = clock();
        STATE.with(|state| {
            let before = state.borrow_mut().replace(State {
                now,
                turns: VecDeque::new(),
                limits: Vec::new(),
                waiting: Vec::new(),
            });
            assert!(before.is_none(), "one stand-in a thread");
        });
        Self(core::marker::PhantomData)
    }

    /// The next wait that finds no turn before this one runs `turn`, and is woken by its notice.
    pub(crate) fn meanwhile(&self, turn: impl FnOnce() + 'static) {
        STATE.with(|state| {
            let mut state = state.borrow_mut();
            let state = state.as_mut().expect("the stand-in lives");
            state.turns.push_back(Box::new(turn));
        });
    }

    /// `time` passes with nobody waiting.
    pub(crate) fn pass(&self, time: Duration) {
        STATE.with(|state| {
            let mut state = state.borrow_mut();
            state.as_mut().expect("the stand-in lives").now += time;
        });
    }

    /// The limits of the waits made since the last call, in order, a turn's own among them.
    pub(crate) fn taken(&self) -> Vec<Option<Duration>> {
        STATE.with(|state| {
            let mut state = state.borrow_mut();
            core::mem::take(&mut state.as_mut().expect("the stand-in lives").limits)
        })
    }
}

impl Drop for Waits {
    fn drop(&mut self) {
        let state = STATE.with(|state| state.borrow_mut().take());
        if !std::thread::panicking() {
            let left = state.map_or(0, |state| state.turns.len());
            assert_eq!(left, 0, "turns no wait ran");
        }
    }
}

fn clock() -> Instant {
    tokio::time::Instant::now().into_std()
}

/// The clock a wait's deadline is reckoned on, in a build of the tests.
pub(crate) fn now() -> Instant {
    STATE
        .with(|state| state.borrow().as_ref().map(|state| state.now))
        .unwrap_or_else(clock)
}

/// Whether the waits of this thread are a test's.
pub(super) fn stands() -> bool {
    STATE.with(|state| state.borrow().is_some())
}

/// A notice on `variable`, to every wait made on it, or to the one that waits longest.
pub(super) fn notify(variable: &super::PlainCondvar, every: bool) {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        let Some(state) = state.as_mut() else {
            return;
        };
        let reached = state
            .waiting
            .iter_mut()
            .filter(|(on, woken)| *on == place_of(variable) && !woken)
            .take(if every { usize::MAX } else { 1 });
        for (_, woken) in reached {
            *woken = true;
        }
    });
}

fn place_of(variable: &super::PlainCondvar) -> usize {
    core::ptr::from_ref(variable) as usize
}

/// The wait on `variable` of a thread whose waits are a test's, made with the lock given up:
/// whether its time ran out.
pub(super) fn wait(variable: &super::PlainCondvar, limit: Option<Duration>) -> bool {
    let with_state = |f: &mut dyn FnMut(&mut State)| {
        STATE.with(|state| f(state.borrow_mut().as_mut().expect("the stand-in lives")));
    };
    with_state(&mut |state| {
        state.limits.push(limit);
        state.waiting.push((place_of(variable), false));
    });
    loop {
        let mut turn = None;
        with_state(&mut |state| turn = state.turns.pop_front());
        let acted = turn.is_some();
        if let Some(turn) = turn {
            super::as_another_thread(turn);
        }
        let mut woken = false;
        with_state(&mut |state| {
            woken = state.waiting.last().is_some_and(|(_, woken)| *woken);
            if woken || !acted {
                state.waiting.pop();
            }
            if !woken && !acted {
                state.now += limit.expect("a wait with no limit, and nobody left to end it");
            }
        });
        if woken || !acted {
            return !woken;
        }
    }
}

mod tests {
    use super::super::{PlainCondvar, PlainMutex};
    use super::*;
    use std::sync::Arc;

    /// A wait is ended by a turn that notifies the variable it is made on, and by nothing else a
    /// turn does: one that notifies another variable, or none, leaves it to run its limit out.
    /// What the tests over this stand on: a release that forgets its notice is a wait they see
    /// run out. Turned red by a wait woken because a turn ran.
    #[test]
    fn a_wait_ends_by_a_notice_on_its_own_variable_or_by_its_limit() {
        const LIMIT: Duration = Duration::from_millis(5);
        let waits = Waits::alone();
        let lock = PlainMutex::new(());
        let (asked, other) = (Arc::new(PlainCondvar::new()), Arc::new(PlainCondvar::new()));
        let waited = |turn: Box<dyn FnOnce()>| {
            let started = now();
            waits.meanwhile(turn);
            let (_guard, ended) = asked
                .wait_timeout(lock.guard(), LIMIT)
                .expect("never poisoned");
            (ended.timed_out(), now().duration_since(started))
        };
        for every in [true, false] {
            let own = asked.clone();
            assert_eq!(
                waited(Box::new(move || if every {
                    own.notify_all()
                } else {
                    own.notify_one()
                })),
                (false, Duration::ZERO),
                "notified, every {every}"
            );
        }
        let another = other.clone();
        assert_eq!(
            waited(Box::new(move || another.notify_all())),
            (true, LIMIT)
        );
        assert_eq!(waited(Box::new(|| ())), (true, LIMIT));
    }
}
