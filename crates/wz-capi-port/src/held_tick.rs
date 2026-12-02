// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A periodic job as an engine that runs it in a task or a thread of its own holds it, and the one
//! body of its stop ([`crate::Tickers::stop_ticker`]): a stop made while a run is in flight on
//! another thread returns once that run has ended and the job has been let go of, as an
//! undeclaration returns once its callback has been; made inside that run, or inside a delivery of
//! the session, it returns at once and the run's end lets the job go.
//!
//! The job is moved out for its run and back after it, so no lock is held while it runs and a
//! stop never waits on a lock the run holds. Its runner is known by its thread's word
//! ([`wz_platform::os::current_word`]), which no thread has as 0.

use core::ptr::{addr_of_mut, NonNull};

use alloc::sync::Arc;

use crate::Tick;
use wz_platform::os::{self, Condvar, Mutex};

/// What the runner's word holds while no thread runs the job.
const NO_RUNNER: usize = 0;

/// A periodic job an engine runs from a task or a thread of its own: run by [`Self::run`],
/// stopped by [`Self::stop`].
pub struct HeldTick {
    state: Mutex<HeldState>,
    /// Told when the job has been let go of.
    let_go: Condvar,
}

/// A held job's state, under its lock.
struct HeldState {
    /// The job: `None` while it runs, its runner holding it, and once it has been let go of.
    tick: Option<Tick>,
    /// The word of the thread that runs the job now, or [`NO_RUNNER`]. It stays a runner's until
    /// the job the run ends with is let go of, so a stop does not take a job being dropped for one
    /// it may drop itself.
    runner: usize,
    /// Whether the job was stopped, or ended by answering `false`: it runs no more.
    stopped: bool,
    /// Whether the job has been let go of, its drop run.
    gone: bool,
}

impl HeldTick {
    /// `tick`, held to be run and stopped, in a count of its own that an engine's task or thread
    /// shares with the table it stops it from. Its lock and condition are made where they stay, as
    /// every form of the port's `os` makes them, a kernel's among them.
    pub fn in_arc(tick: Tick) -> Arc<Self> {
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
    pub unsafe fn init_in(place: NonNull<Self>, tick: Tick) {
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

// Run on every form of the port's `os`: a kernel's through the image stand-in the tests link.
#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use core::ffi::c_void;
    use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Arc;

    /// What a test's job is told and tells, read through atomics from any thread: how often it
    /// ran, whether it is running now, whether it may end its run, and whether it was dropped. A
    /// job that stops itself reaches its holder through `held`, written before its first run.
    struct Seen {
        runs: AtomicUsize,
        running: AtomicBool,
        release: AtomicBool,
        dropped: AtomicBool,
        held: std::sync::OnceLock<Arc<HeldTick>>,
        stops_itself: bool,
    }

    impl Seen {
        const fn new(stops_itself: bool) -> Self {
            Self {
                runs: AtomicUsize::new(0),
                running: AtomicBool::new(false),
                release: AtomicBool::new(true),
                dropped: AtomicBool::new(false),
                held: std::sync::OnceLock::new(),
                stops_itself,
            }
        }
    }

    unsafe fn seen_run(context: *mut c_void) -> bool {
        // SAFETY: the test's static `Seen`.
        let seen = unsafe { &*context.cast::<Seen>() };
        seen.runs.fetch_add(1, Ordering::SeqCst);
        seen.running.store(true, Ordering::SeqCst);
        while !seen.release.load(Ordering::SeqCst) {
            std::thread::yield_now();
        }
        if seen.stops_itself {
            seen.held.get().expect("held before its run").stop(false);
        }
        seen.running.store(false, Ordering::SeqCst);
        true
    }

    unsafe fn seen_drop(context: *mut c_void) {
        // SAFETY: as `seen_run`.
        let seen = unsafe { &*context.cast::<Seen>() };
        seen.dropped.store(true, Ordering::SeqCst);
    }

    /// `seen`'s job, held.
    fn held_over(seen: &'static Seen) -> Arc<HeldTick> {
        let context = core::ptr::from_ref(seen).cast_mut().cast::<c_void>();
        // SAFETY: `seen` is static and read through atomics from any thread.
        let tick = unsafe { Tick::raw(seen_run, context, Some(seen_drop)) };
        let held = HeldTick::in_arc(tick);
        assert!(seen.held.set(Arc::clone(&held)).is_ok());
        held
    }

    /// `held` run on a thread of its own, once `seen` has entered the run.
    fn running(seen: &'static Seen, held: &Arc<HeldTick>) -> std::thread::JoinHandle<bool> {
        seen.release.store(false, Ordering::SeqCst);
        let runner = {
            let held = Arc::clone(held);
            std::thread::spawn(move || held.run())
        };
        while !seen.running.load(Ordering::SeqCst) {
            std::thread::yield_now();
        }
        runner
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

    /// A stop made on another thread while the job runs returns only once the run has ended and
    /// the job has been let go of. Turned red by a stop that returns while the run is in flight.
    #[test]
    fn a_stop_on_another_thread_waits_for_the_run_in_flight() {
        static SEEN: Seen = Seen::new(false);
        let held = held_over(&SEEN);
        let runner = running(&SEEN, &held);
        let stopper = {
            let held = Arc::clone(&held);
            std::thread::spawn(move || held.stop(false))
        };
        std::thread::sleep(std::time::Duration::from_millis(20));
        assert!(!stopper.is_finished(), "the stop waits for the run");
        assert!(!SEEN.dropped.load(Ordering::SeqCst));
        SEEN.release.store(true, Ordering::SeqCst);
        stopper.join().expect("the stopper");
        assert!(
            SEEN.dropped.load(Ordering::SeqCst),
            "the job was let go of before the stop returned"
        );
        assert!(
            !runner.join().expect("the runner"),
            "a stopped run goes no further"
        );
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

    /// A stop made inside a delivery of the session does not wait for a run on another thread,
    /// which may be waiting for that delivery's call; the run's end lets the job go. Turned red by
    /// a stop that waits there.
    #[test]
    fn a_stop_inside_a_delivery_returns_at_once() {
        static SEEN: Seen = Seen::new(false);
        let held = held_over(&SEEN);
        let runner = running(&SEEN, &held);
        held.stop(true);
        assert!(!held.is_let_go(), "the run still holds the job");
        SEEN.release.store(true, Ordering::SeqCst);
        assert!(!runner.join().expect("the runner"));
        assert!(
            SEEN.dropped.load(Ordering::SeqCst),
            "the run's end let it go"
        );
    }
}
