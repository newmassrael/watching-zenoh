// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A periodic job as an engine that runs it in a task or a thread of its own holds it, and the one
//! body of its stop (the engine port's `Tickers::stop_ticker`): a stop made while a run is in
//! flight on another thread returns once that run has ended and the job has been let go of, as an
//! undeclaration returns once its callback has been; made inside that run, or inside a delivery of
//! the session, it returns at once and the run's end lets the job go.
//!
//! The job is moved out for its run and back after it, so no lock is held while it runs and a
//! stop never waits on a lock the run holds. Its runner is known by its thread's word
//! ([`wz_platform::os::current_word`]), which no thread has as 0.

use core::ptr::{addr_of_mut, NonNull};

use alloc::sync::Arc;

use wz_platform::os::{self, Condvar, Mutex};

use crate::callbacks::PeriodicJob;

/// What the runner's word holds while no thread runs the job.
const NO_RUNNER: usize = 0;

/// A periodic job an engine runs from a task or a thread of its own: run by [`Self::run`],
/// stopped by [`Self::stop`].
pub struct HeldTick<J> {
    state: Mutex<HeldState<J>>,
    /// Told when the job has been let go of.
    let_go: Condvar,
}

/// A held job's state, under its lock.
struct HeldState<J> {
    /// The job: `None` while it runs, its runner holding it, and once it has been let go of.
    tick: Option<J>,
    /// The word of the thread that runs the job now, or [`NO_RUNNER`]. It stays a runner's until
    /// the job the run ends with is let go of, so a stop does not take a job being dropped for one
    /// it may drop itself.
    runner: usize,
    /// Whether the job was stopped, or ended by answering `false`: it runs no more.
    stopped: bool,
    /// Whether the job has been let go of, its drop run.
    gone: bool,
}

impl<J: PeriodicJob> HeldTick<J> {
    /// `tick`, held to be run and stopped, in a count of its own that an engine's task or thread
    /// shares with the table it stops it from. Its lock and condition are made where they stay, as
    /// every form of the platform's `os` makes them, a kernel's among them.
    pub fn in_arc(tick: J) -> Arc<Self> {
        let place = Arc::<Self>::new_uninit();
        // SAFETY: the count was just made and is the only one, so nothing else reaches its place;
        // `Arc::as_ptr` names the allocation's own place, valid and aligned for a `Self`, never
        // null, and it stays where it is for the count's life. Nothing reads it before
        // `init_in` has written it whole.
        unsafe {
            Self::init_in(
                NonNull::new_unchecked(Arc::as_ptr(&place).cast_mut()).cast::<Self>(),
                tick,
            );
        }
        // SAFETY: `init_in` wrote the whole held job.
        unsafe { place.assume_init() }
    }

    /// `tick`, held to be run and stopped, made in `place`.
    ///
    /// # Safety
    /// `place` is valid for writes of a `Self` and aligned for it, and what it held is overwritten
    /// without being dropped. The held job is not moved from `place` until it is dropped there:
    /// a kernel's lock may point at itself.
    pub unsafe fn init_in(place: NonNull<Self>, tick: J) {
        let at = place.as_ptr();
        // SAFETY: the caller's: each part is made once, in the place it stays, through a pointer
        // to it, which lies inside `place` and so is not null.
        unsafe {
            os::mutex_in(NonNull::new_unchecked(addr_of_mut!((*at).state)), |state| {
                state.write(HeldState {
                    tick: Some(tick),
                    runner: NO_RUNNER,
                    stopped: false,
                    gone: false,
                })
            });
            os::condvar_in(NonNull::new_unchecked(addr_of_mut!((*at).let_go)));
        }
    }

    /// Run the job once, with no lock held: whether it goes on. `false` with nothing run once it
    /// was stopped or has ended, and `false` from a run that answers `false` or is stopped while it
    /// runs, after which the job is let go of here.
    pub fn run(&self) -> bool {
        let tick = {
            let mut state = self.state.lock();
            if state.stopped {
                return false;
            }
            let Some(tick) = state.tick.take() else {
                return false;
            };
            state.runner = os::current_word();
            tick
        };
        let goes_on = tick.call();
        let ended = {
            let mut state = self.state.lock();
            if goes_on && !state.stopped {
                state.tick = Some(tick);
                state.runner = NO_RUNNER;
                None
            } else {
                state.stopped = true;
                Some(tick)
            }
        };
        match ended {
            None => true,
            Some(tick) => {
                // With no lock held: what a job holds may stop another job as it goes.
                drop(tick);
                self.mark_gone();
                false
            }
        }
    }

    /// Stop the job: none runs after this returns. A job waiting for its next run is let go of
    /// here. One running on another thread is waited for, until its run has ended and it has been
    /// let go of, unless `delivers_here` says this thread is inside a delivery of the session, whose
    /// call the run may be waiting for. Made from inside the job's own run, or where
    /// `delivers_here`, this returns at once and the run's end lets the job go. Stopping a job
    /// already stopped does nothing more.
    pub fn stop(&self, delivers_here: bool) {
        let waiting = {
            let mut state = self.state.lock();
            state.stopped = true;
            if state.gone {
                return;
            }
            if state.runner == NO_RUNNER {
                state.tick.take()
            } else if state.runner == os::current_word() || delivers_here {
                return;
            } else {
                while !state.gone {
                    state = self.let_go.wait(state);
                }
                return;
            }
        };
        // With no lock held, as a run's end lets its job go.
        drop(waiting);
        self.mark_gone();
    }

    /// Whether the job has been let go of.
    pub fn is_let_go(&self) -> bool {
        self.state.lock().gone
    }

    /// The job has been let go of: its runner's word is cleared and every stop waiting is told.
    fn mark_gone(&self) {
        {
            let mut state = self.state.lock();
            state.runner = NO_RUNNER;
            state.gone = true;
        }
        self.let_go.notify_all();
    }
}

// Run on every form of the platform's `os`: a kernel's through the image stand-in the tests link.
#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Arc;

    /// What a test's job tells: how often it ran and whether it was dropped. A job that stops itself
    /// reaches its holder through `held`, written before its first run.
    struct Seen {
        runs: AtomicUsize,
        dropped: AtomicBool,
        held: std::sync::OnceLock<Arc<HeldTick<SeenJob>>>,
        stops_itself: bool,
    }

    impl Seen {
        const fn new(stops_itself: bool) -> Self {
            Self {
                runs: AtomicUsize::new(0),
                dropped: AtomicBool::new(false),
                held: std::sync::OnceLock::new(),
                stops_itself,
            }
        }
    }

    /// `seen`'s job: its call is the test's run, and its drop tells `seen` it was let go of.
    struct SeenJob(&'static Seen);

    impl PeriodicJob for SeenJob {
        fn call(&self) -> bool {
            let seen = self.0;
            seen.runs.fetch_add(1, Ordering::SeqCst);
            if seen.stops_itself {
                seen.held.get().expect("held before its run").stop(false);
            }
            true
        }
    }

    impl Drop for SeenJob {
        fn drop(&mut self) {
            self.0.dropped.store(true, Ordering::SeqCst);
        }
    }

    /// `seen`'s job, held.
    fn held_over(seen: &'static Seen) -> Arc<HeldTick<SeenJob>> {
        let held = HeldTick::in_arc(SeenJob(seen));
        assert!(seen.held.set(Arc::clone(&held)).is_ok());
        held
    }

    /// A job waiting for its run is let go of by the stop itself, and runs no more. Turned red by
    /// a stop that leaves the job held, or a run after it.
    #[test]
    fn a_waiting_job_is_let_go_of_by_its_stop() {
        static SEEN: Seen = Seen::new(false);
        let held = held_over(&SEEN);
        assert!(held.run(), "CONTROL: the job runs and goes on");
        held.stop(false);
        assert!(SEEN.dropped.load(Ordering::SeqCst), "let go of by the stop");
        assert!(held.is_let_go());
        assert!(!held.run(), "no run after the stop");
        assert_eq!(SEEN.runs.load(Ordering::SeqCst), 1);
    }

    /// A stop made from inside the job's own run returns at once, and the run's end lets the job
    /// go. Turned red by a stop that waits for the run it is inside of.
    #[test]
    fn a_stop_inside_its_own_run_returns_at_once() {
        static SEEN: Seen = Seen::new(true);
        let held = held_over(&SEEN);
        assert!(!held.run(), "the run that stopped its job ends it");
        assert!(
            SEEN.dropped.load(Ordering::SeqCst),
            "the run's end let the job go"
        );
        assert!(held.is_let_go());
    }

    /// A stop beside a run on another thread, in every schedule the model checker searches.
    #[cfg(feature = "model")]
    mod schedules {
        use super::*;
        use wz_host_sync::model::{check, scope, switch_point};
        use wz_host_sync::Mutex;

        /// What a job run beside a stop tells: whether it is inside its run, how often it ran and
        /// whether it was dropped. Its run takes `delivery`, as one whose call waits for the
        /// session's delivery does.
        #[derive(Default)]
        struct Told {
            running: AtomicBool,
            runs: AtomicUsize,
            dropped: AtomicBool,
        }

        struct Job<'a> {
            told: &'a Told,
            delivery: &'a Mutex<()>,
        }

        impl PeriodicJob for Job<'_> {
            fn call(&self) -> bool {
                self.told.running.store(true, Ordering::SeqCst);
                self.told.runs.fetch_add(1, Ordering::SeqCst);
                switch_point();
                drop(self.delivery.lock());
                self.told.running.store(false, Ordering::SeqCst);
                true
            }
        }

        impl Drop for Job<'_> {
            fn drop(&mut self) {
                self.told.dropped.store(true, Ordering::SeqCst);
            }
        }

        /// A stop made on another thread while the job runs returns only once the run has ended and
        /// the job has been let go of, and none runs after it. The CONTROL is that a search made a
        /// stop inside a run, and one outside any. Turned red by a stop that returns while the run
        /// is in flight.
        #[test]
        fn a_stop_on_another_thread_waits_for_the_run_in_flight() {
            let stops = Arc::new([AtomicUsize::new(0), AtomicUsize::new(0)]);
            let counted = Arc::clone(&stops);
            check(move || {
                let (told, delivery) = (Told::default(), Mutex::new(()));
                let held = HeldTick::in_arc(Job {
                    told: &told,
                    delivery: &delivery,
                });
                scope(|threads| {
                    let runner = threads.spawn(|| held.run());
                    let in_flight = told.running.load(Ordering::SeqCst);
                    counted[usize::from(in_flight)].fetch_add(1, Ordering::SeqCst);
                    held.stop(false);
                    assert!(!told.running.load(Ordering::SeqCst), "the run has ended");
                    assert!(
                        told.dropped.load(Ordering::SeqCst),
                        "the job was let go of before the stop returned"
                    );
                    let ran = told.runs.load(Ordering::SeqCst);
                    let went_on = runner.join();
                    assert!(!in_flight || !went_on, "a stopped run goes no further");
                    assert!(!held.run(), "no run after the stop");
                    assert_eq!(told.runs.load(Ordering::SeqCst), ran);
                });
            });
            assert!(
                stops.iter().all(|seen| seen.load(Ordering::SeqCst) > 0),
                "CONTROL: {stops:?}"
            );
        }

        /// A stop made inside a delivery of the session does not wait for a run on another thread,
        /// which may be waiting for that delivery's call: here the run waits for what the
        /// delivery holds, so a stop that waited would never return. The run's end lets the job
        /// go. The CONTROL is that a stop returned with the run still holding the job. Turned red
        /// by a stop that waits there, which the search finds as a deadlock.
        #[test]
        fn a_stop_inside_a_delivery_returns_at_once() {
            let left = Arc::new(AtomicUsize::new(0));
            let counted = Arc::clone(&left);
            check(move || {
                let (told, delivery) = (Told::default(), Mutex::new(()));
                let held = HeldTick::in_arc(Job {
                    told: &told,
                    delivery: &delivery,
                });
                scope(|threads| {
                    let inside = delivery.lock();
                    let runner = threads.spawn(|| held.run());
                    held.stop(true);
                    if !held.is_let_go() {
                        counted.fetch_add(1, Ordering::SeqCst);
                    }
                    drop(inside);
                    assert!(!runner.join(), "a stopped run goes no further");
                });
                assert!(held.is_let_go());
                assert!(
                    told.dropped.load(Ordering::SeqCst),
                    "the run's end let it go"
                );
            });
            assert!(left.load(Ordering::SeqCst) > 0, "CONTROL: a run in flight");
        }
    }
}
