//
// Copyright (c) 2023 ZettaScale Technology
//
// This program and the accompanying materials are made available under the
// terms of the Eclipse Public License 2.0 which is available at
// http://www.eclipse.org/legal/epl-2.0, or the Apache License, Version 2.0
// which is available at https://www.apache.org/licenses/LICENSE-2.0.
//
// SPDX-License-Identifier: EPL-2.0 OR Apache-2.0
//
// Contributors:
//   ZettaScale Zenoh Team, <zenoh@zettascale.tech>
//
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
// Modified by newmassrael in 2026 for watching-zenoh. Derived from zenoh 1.10.2, file
// src/api/handlers/callback.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a
// partial derivative and a modified one: what is here keeps the receive runtime reading beside a
// callback that blocks; upstream has no file of it, and none of it is upstream's.

//! The thread that keeps the receive runtime reading beside a callback that blocks one of its
//! workers.
//!
//! One worker of a tokio runtime waits for the input and the timers of all its tasks. Woken by one
//! event it runs that event's task, and wakes another worker to wait in its place only where it has
//! more than one task to run. A callback that blocks in that task leaves nobody waiting: no link is
//! read and no timer ends, whatever the other workers could do, until something else wakes one.
//!
//! So a thread that runs no callback looks at the workers while callbacks are called ([`watch`]),
//! every [`LOOK`]. A worker awake at two looks with neither its parks nor its busy time changed has
//! been inside one task since the first, and has not looked at the input since: a task that does
//! nothing is handed to the runtime from outside, which wakes a worker that sleeps, and that one
//! waits for the input next. What the callback waits for makes no difference, and one of zenoh's own
//! waits needs none of this (`handlers::callback`'s `wait_for`).
//!
//! What that gives, in numbers: a callback that blocks holds the other links and the timers for two
//! looks at the most, 20 ms, and nothing after. It holds while fewer callbacks block than the runtime
//! has workers, 2 unless `ZENOH_RUNTIME` names them: with every worker inside a callback that blocks
//! no other is left to wake, and the links are read again once one of them returns. A runtime of one
//! worker is not watched. A callback that does not block pays one load ([`called`]), and a process
//! whose callbacks are quiet for [`QUIET_LOOKS`] looks pays nothing: the thread sleeps until the next
//! one.

use std::io;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::thread::{self, Thread};
use std::time::Duration;

use tokio::runtime::Handle;
use wz_host_sync::ThreadRole;

/// How long the thread waits between two looks.
const LOOK: Duration = Duration::from_millis(10);

/// The looks in a row that find no callback called before the thread sleeps: a second of them, so
/// callbacks closer together than that never pay its wake.
const QUIET_LOOKS: u32 = 100;

/// A callback was called since the last look.
const CALLED: u8 = 0;
/// None was.
const QUIET: u8 = 1;
/// The thread sleeps until one is.
const ASLEEP: u8 = 2;

/// What the callbacks say to the thread. Every access is sequentially consistent: a call that finds
/// [`CALLED`] comes before the look that clears it, which is a second before the thread sleeps.
struct Calls(AtomicU8);

impl Calls {
    /// As if one was called, which is what the state stays where nothing is watched: a call there
    /// finds nothing to say.
    const fn new() -> Self {
        Self(AtomicU8::new(CALLED))
    }

    /// Say that one is about to be called; `wake` the thread where it sleeps.
    #[inline]
    fn say(&self, wake: impl FnOnce()) {
        if self.0.load(Ordering::SeqCst) != CALLED
            && self.0.swap(CALLED, Ordering::SeqCst) == ASLEEP
        {
            wake();
        }
    }

    /// Whether one was called since this was asked last.
    fn take(&self) -> bool {
        self.0.swap(QUIET, Ordering::SeqCst) == CALLED
    }

    /// Whether the thread may sleep: none was called since [`Self::take`].
    fn sleep(&self) -> bool {
        let slept = self
            .0
            .compare_exchange(QUIET, ASLEEP, Ordering::SeqCst, Ordering::SeqCst);
        slept.is_ok()
    }

    /// Whether the thread sleeps still.
    fn asleep(&self) -> bool {
        self.0.load(Ordering::SeqCst) == ASLEEP
    }
}

static CALLS: Calls = Calls::new();

/// The thread, once it runs.
static THREAD: OnceLock<Thread> = OnceLock::new();

/// Say that a callback of the program is about to be called.
#[inline]
pub(crate) fn called() {
    #[cfg(test)]
    tests::SAID.with(|said| said.set(said.get() + 1));
    CALLS.say(|| {
        if let Some(thread) = THREAD.get() {
            thread.unpark();
        }
    });
}

/// Watch `runtime` for as long as the process runs, once however often it is asked. A runtime of one
/// worker has none to wake beside the one that blocks, and is not watched. An error where the host
/// gives no thread.
pub(crate) fn watch(runtime: &'static Handle) -> io::Result<()> {
    static LOOKS: ThreadRole = ThreadRole::new("zext-attend");
    static WATCHED: Mutex<bool> = Mutex::new(false);
    let mut watched = WATCHED.lock().unwrap_or_else(PoisonError::into_inner);
    if !*watched && runtime.metrics().num_workers() > 1 {
        LOOKS.builder().spawn(move || look_for_ever(runtime))?;
    }
    *watched = true;
    Ok(())
}

fn look_for_ever(runtime: &Handle) {
    let _ = THREAD.set(thread::current());
    let of = runtime.metrics();
    let workers = 0..of.num_workers();
    let mut looks = Looks::new(workers.len());
    loop {
        let called = CALLS.take();
        let now = workers.clone().map(|worker| Worker {
            parks: of.worker_park_unpark_count(worker),
            busy: of.worker_total_busy_duration(worker),
        });
        match looks.look(called, now) {
            Look::Attended => {}
            // Spawned by a thread that is none of the runtime's, a task wakes a worker that sleeps
            // unless one is looking for tasks already, which waits for the input once it found none.
            Look::Ring => drop(runtime.spawn(async {})),
            Look::Quiet => {
                if CALLS.sleep() {
                    while CALLS.asleep() {
                        thread::park();
                    }
                }
                // At once: the callback that woke it may block.
                looks = Looks::new(workers.len());
                continue;
            }
        }
        thread::sleep(LOOK);
    }
}

/// What one look reads of a worker.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Worker {
    /// How often it went to sleep and woke: odd while it sleeps.
    parks: u64,
    /// The time it was busy, which it writes each time it looks at the input.
    busy: Duration,
}

/// What one look owes.
#[derive(Debug, PartialEq, Eq)]
enum Look {
    /// Nothing.
    Attended,
    /// The runtime a wake: a worker is inside one task since the look before.
    Ring,
    /// The thread its sleep: no callback was called for [`QUIET_LOOKS`] looks, and no wake is owed.
    Quiet,
}

/// What the looks so far read, by worker: what the last one did, and whether a wake was made for it.
struct Looks {
    last: Vec<Option<(Worker, bool)>>,
    quiet: u32,
}

impl Looks {
    fn new(workers: usize) -> Self {
        Self {
            last: vec![None; workers],
            quiet: 0,
        }
    }

    /// Judge `now`, each worker's in turn, against the look before. One wake is made for a worker
    /// that stays as it was read: the worker woken waits for the input from then on, and this one
    /// cannot take that wait over without its reading changing.
    fn look(&mut self, called: bool, now: impl Iterator<Item = Worker>) -> Look {
        let mut ring = false;
        for (last, now) in self.last.iter_mut().zip(now) {
            let unchanged = last.filter(|(last, _)| *last == now);
            let rung = unchanged.is_some_and(|(_, rung)| rung);
            let owed = unchanged.is_some() && !rung && now.parks.is_multiple_of(2);
            ring |= owed;
            *last = Some((now, rung || owed));
        }
        self.quiet = if called { 0 } else { self.quiet + 1 };
        if ring {
            Look::Ring
        } else if self.quiet >= QUIET_LOOKS {
            Look::Quiet
        } else {
            Look::Attended
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::api::handlers::{Callback, CallbackParameter};

    thread_local! {
        /// How often a callback was said to be called on this thread.
        pub(super) static SAID: Cell<u32> = const { Cell::new(0) };
    }

    struct Item;

    impl CallbackParameter for Item {
        type Message<'a> = ();

        fn from_message((): ()) -> Self {
            Self
        }
    }

    /// Each of the two ways a callback is called says so, before the program's code runs. Turned
    /// red by a call that says nothing, or says it once the program's code returned.
    #[test]
    fn a_callback_is_said_to_be_called_before_it_runs() {
        let callback = Callback::<Item>::from(|_| SAID.with(|said| said.set(said.get() * 10)));
        callback.call(Item);
        assert_eq!(SAID.get(), 10, "called with an item");
        callback.call_with_message(());
        assert_eq!(SAID.get(), 110, "called with a message");
    }

    /// The first call after the thread sleeps wakes it, and no other does: not one before it
    /// sleeps, nor one while it is awake. A call between the last look and the sleep keeps it awake.
    /// Turned red by a sleep that misses that call, or a call that finds the thread asleep and does
    /// not wake it.
    #[test]
    fn the_first_call_after_the_thread_sleeps_wakes_it() {
        let calls = Calls::new();
        let wakes = Cell::new(0);
        let say = || calls.say(|| wakes.set(wakes.get() + 1));
        assert!(calls.take() && !calls.take(), "one say, one answer");
        say();
        assert!(!calls.sleep(), "a call came since the look");
        assert!(calls.take());
        assert!(calls.sleep() && calls.asleep());
        assert_eq!(wakes.get(), 0, "no call found it asleep");
        say();
        say();
        assert!(!calls.asleep());
        assert_eq!(wakes.get(), 1);
        assert!(calls.take(), "the call that woke it is one of the look's");
    }

    const fn worker(parks: u64, busy_ms: u64) -> Worker {
        Worker {
            parks,
            busy: Duration::from_millis(busy_ms),
        }
    }

    /// The wakes a run of looks at two workers owes, a callback called before each.
    fn rung(looks: &[[Worker; 2]]) -> Vec<bool> {
        let mut so_far = Looks::new(2);
        looks
            .iter()
            .map(|now| so_far.look(true, now.iter().copied()) == Look::Ring)
            .collect()
    }

    /// A worker inside one task for two looks owes one wake, at the second, and no other while it
    /// stays there. Turned red by a wake at the first look, or at each one.
    #[test]
    fn a_worker_awake_and_unchanged_for_two_looks_owes_one_wake() {
        let stuck = [worker(4, 7), worker(9, 3)];
        assert_eq!(rung(&[stuck; 4]), [false, true, false, false]);
    }

    /// CONTROL to the wake: a worker asleep for any number of looks owes none, and neither does one
    /// that slept between two looks, or that looked at the input between two of its tasks.
    #[test]
    fn a_worker_asleep_or_that_looked_at_the_input_owes_no_wake() {
        let asleep = worker(9, 3);
        assert_eq!(rung(&[[asleep; 2]; 3]), [false; 3]);
        let slept = [[worker(4, 7), asleep], [worker(6, 7), asleep]];
        assert_eq!(rung(&slept), [false; 2]);
        let looked = [[worker(4, 7), asleep], [worker(4, 8), asleep]];
        assert_eq!(rung(&looked), [false; 2]);
    }

    /// A worker that went on and is inside one task again owes a wake again: it may have taken the
    /// wait for the input from the one woken for it. Turned red by one wake a worker.
    #[test]
    fn a_worker_stuck_again_owes_a_wake_again() {
        let asleep = worker(9, 3);
        let twice = [worker(4, 7), worker(4, 7), worker(4, 8), worker(4, 8)];
        assert_eq!(
            rung(&twice.map(|one| [one, asleep])),
            [false, true, false, true]
        );
    }

    /// The thread sleeps once no callback was called for [`QUIET_LOOKS`] looks, whatever the workers
    /// did meanwhile; a call begins the count again, and a wake owed is made first. Turned red by a
    /// count the workers' own ticks begin again, or a sleep that leaves a wake owed.
    #[test]
    fn the_thread_sleeps_once_the_callbacks_are_quiet_and_no_wake_is_owed() {
        let ticks = |at: u32| [worker(u64::from(at) * 2 + 1, 0)].into_iter();
        let mut looks = Looks::new(1);
        let mut sleeps_at = |called_at: u32| {
            (0..=QUIET_LOOKS * 2)
                .find(|at| looks.look(*at == called_at, ticks(*at)) == Look::Quiet)
                .expect("the callbacks are quiet")
        };
        assert_eq!(sleeps_at(0), QUIET_LOOKS);
        let mut looks = Looks::new(1);
        for _ in 1..QUIET_LOOKS {
            assert_eq!(looks.look(false, ticks(0)), Look::Attended);
        }
        // The last quiet look but one read it asleep; it woke, and is inside a task since.
        assert_eq!(looks.look(true, [worker(2, 0)].into_iter()), Look::Attended);
        looks.quiet = QUIET_LOOKS;
        assert_eq!(looks.look(false, [worker(2, 0)].into_iter()), Look::Ring);
        assert_eq!(looks.look(false, [worker(2, 0)].into_iter()), Look::Quiet);
    }
}
