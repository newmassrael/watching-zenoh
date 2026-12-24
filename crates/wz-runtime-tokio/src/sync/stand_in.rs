// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a test puts in the place of a wait on a condition variable, so that a test of a sender
//! that waits for room runs on one thread and judges no clock.
//!
//! While a [`Waits`] lives, a wait of its thread on a [`super::PlainCondvar`] does not sleep. It
//! gives the lock up and runs the next turn the test stated, which stands for what another thread
//! does meanwhile (the writer takes a frame, a second sender pushes), and is then woken, no time
//! having passed. With no turn left nobody acts, so the wait's whole limit passes at once and it
//! ends as timed out. [`super::now`] is the clock those waits move and nothing else does, so what
//! a wait is worth is exact.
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
            });
            assert!(before.is_none(), "one stand-in a thread");
        });
        Self(core::marker::PhantomData)
    }

    /// The next wait that finds no turn before this one runs `turn` and is woken.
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

/// [`super::now`] in a build of the tests.
pub(super) fn now() -> Instant {
    STATE
        .with(|state| state.borrow().as_ref().map(|state| state.now))
        .unwrap_or_else(clock)
}

/// Whether the waits of this thread are a test's.
pub(super) fn stands() -> bool {
    STATE.with(|state| state.borrow().is_some())
}

/// The wait of a thread whose waits are a test's, made with the lock given up: whether its time
/// ran out.
pub(super) fn wait(limit: Option<Duration>) -> bool {
    let turn = STATE.with(|state| {
        let mut state = state.borrow_mut();
        let state = state.as_mut().expect("asked only while a stand-in lives");
        state.limits.push(limit);
        state.turns.pop_front()
    });
    match (turn, limit) {
        (Some(turn), _) => {
            super::as_another_thread(turn);
            false
        }
        (None, Some(limit)) => {
            STATE.with(|state| {
                if let Some(state) = state.borrow_mut().as_mut() {
                    state.now += limit;
                }
            });
            true
        }
        (None, None) => panic!("a wait with no limit, and nobody left to end it"),
    }
}
