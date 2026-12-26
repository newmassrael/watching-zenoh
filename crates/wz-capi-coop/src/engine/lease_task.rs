// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The thread that runs a session's turns of the keep-alives beside its read
//! ([`Session::lease_turn`]) on a host with `std`: what every ABI that opens a session whose
//! config sends its keep-alives there starts with the session's read task. The same thread writes
//! what the session's senders leave in the windows they pace ([`Session::pace_batches`]).
//!
//! What the thread does next is decided by [`BesideTurns`], the one decision a driver's task
//! makes too (`wz_driver_tokio::lease_turns`), which reads only the instant it is given,
//! whether a batch is owed and whether the task was stopped, and is driven by [`run_turns`]
//! through a [`TurnsHost`]: the thread's host waits on a condition variable, and a test's on the
//! simulated world's clock. The race between a sender's wake and the thread's wait on the
//! condition variable (`Told::owe_batch` rings under the lock the wait reads under) is the
//! thread's host's alone.
//!
//! The instants are the host's monotonic clock's ([`HostTime`]), or, for a session on a time base
//! its program supplies, that session's own ([`ProgramTime`]): a program whose time runs faster than
//! the host's would otherwise find its peers' leases of the session run out between two turns.
//!
//! The turns of the keep-alives also end the gets whose deadline passed, as upstream times a query
//! out on a runtime apart from its receive (`zenoh/src/api/session.rs` @
//! `.spawn_with_rt(zenoh_runtime::ZRuntime::Net, {`): a get asked since the last turn that falls
//! due before the next wakes the thread through the waker the session's ledger is given
//! (`Session::watch_lease`), and the turn is owed at once.

#[cfg(feature = "time-base")]
use core::pin::pin;
use std::sync::Arc;
use std::task::{Wake, Waker};
use std::time::Duration;

use wz_capi_port::{BesideNext, BesideTurns, EngineCallbacks};
use wz_host_sync::std_thread::{self, StdThread};
use wz_host_sync::{Condvar, Mutex, ThreadRole};
#[cfg(feature = "time-base")]
use wz_node_time::time_base::TimeBaseWatch;
use wz_platform::caller_span::CallerSpan;
use wz_runtime_coop::ClockSource;

use super::{CoopDrive, CoopLinks, EngineHold, Session};
use crate::atomic::{AtomicBool, Ordering};

/// The threads of the keep-alive turns ([`LeaseTask`]).
static LEASE: ThreadRole = ThreadRole::new("zext-lease");

/// The thread that sends a session's keep-alives beside its read ([`Session::lease_turn`]), as
/// upstream zenoh's transmit task sends a link's KeepAlive apart from the receive task that calls
/// the callbacks (`io/zenoh-transport/src/unicast/universal/link.rs` @
/// `let message: TransportMessage = KeepAlive.into();`): a callback that blocks past the lease
/// leaves the peers hearing the session. The same thread writes what the session's senders leave
/// in the windows they pace ([`Session::pace_batches`]) once the batching time limit has passed, as that task
/// also writes the batches its producers stage. It ends when it is stopped or dropped, or when the
/// session it turns is closed, and closes those windows as it ends.
pub struct LeaseTask {
    told: Arc<Told>,
    thread: Mutex<Option<StdThread>>,
}

/// What the task's thread waits on between its turns, and what wakes it: its stop, a batch a
/// sender left in a paced window, and a get that falls due before the next turn.
#[derive(Default)]
struct Told {
    stopped: Mutex<bool>,
    woken: Condvar,
    /// A sender left a batch in a paced window that no write carries yet: raised through the wake
    /// the windows are given, lowered by the thread before it writes them.
    batch_owed: AtomicBool,
    /// A get asked since the last turn of the keep-alives falls due before the next: raised
    /// through the waker the session's ledger is given, lowered by the thread before it turns.
    lease_owed: AtomicBool,
    /// The program said its time has moved on since the thread last read it: raised through the
    /// thread's watch of the session's time base, lowered by the thread before it reads the time.
    #[cfg(feature = "time-base")]
    time_moved: AtomicBool,
}

impl Told {
    /// Whether a turn is owed before the instant a wait ends at: one of the keep-alives, or, where
    /// `wakes`, one of the paced windows.
    fn owes_a_turn(&self, wakes: bool) -> bool {
        self.lease_owed.load(Ordering::Acquire)
            || (wakes && self.batch_owed.load(Ordering::Acquire))
    }

    /// The wake a paced window calls: the first since the thread last wrote the windows rings it.
    fn owe_batch(&self) {
        if !self.batch_owed.swap(true, Ordering::AcqRel) {
            // Rung under the lock the thread reads the flag under before it waits, so the ring is
            // not lost between its read and its wait.
            let _held = self.stopped.lock();
            self.woken.notify_one();
        }
    }
}

impl Wake for Told {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    /// The waker the session's ledger calls: rung as [`Told::owe_batch`] is, under the lock the
    /// thread reads the flag under before it waits.
    fn wake_by_ref(self: &Arc<Self>) {
        if !self.lease_owed.swap(true, Ordering::AcqRel) {
            let _held = self.stopped.lock();
            self.woken.notify_one();
        }
    }
}

/// The word that the program's time has moved on, as the thread's watch of the time base is woken by
/// it: rung as [`Told::owe_batch`] is, under the lock the thread reads the flag under before it
/// waits.
#[cfg(feature = "time-base")]
struct TimeMoved(Arc<Told>);

#[cfg(feature = "time-base")]
impl Wake for TimeMoved {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        if !self.0.time_moved.swap(true, Ordering::AcqRel) {
            let _held = self.0.stopped.lock();
            self.0.woken.notify_one();
        }
    }
}

/// What the turns are driven through: the reading of the instant the turns are decided at, the
/// wait between them, and the wake the paced windows ring with the flag it raises. The thread's
/// is `std`'s clock and a condition variable; a test's is the simulated world.
pub(crate) trait TurnsHost {
    /// The instant, in microseconds on the host's own epoch.
    fn now_us(&self) -> u64;

    /// Wait until `at_us`, the task's stop, a turn of the keep-alives owed early
    /// ([`Self::lower_lease`]) or, where `wakes`, a batch owed: whether the task is stopped.
    fn wait(&self, at_us: u64, wakes: bool) -> bool;

    /// The wake the paced windows are given, which raises [`Self::batch_owed`].
    fn wake(&self) -> Arc<dyn Fn() + Send + Sync>;

    /// Whether a sender left a batch that no write carries yet.
    fn batch_owed(&self) -> bool;

    /// Lower [`Self::batch_owed`], before the windows are written: a batch left after rings again.
    fn lower_batch(&self);

    /// The waker the session's ledger is given (`Session::watch_lease`), rung when a get is
    /// asked that falls due before the next turn of the keep-alives.
    fn lease_waker(&self) -> Waker;

    /// Lower the flag [`Self::lease_waker`] raises, before the turn it owes: whether it was
    /// raised. A get asked after rings again.
    fn lower_lease(&self) -> bool;
}

/// The time the task's thread reads its instants off, and its wait on [`Told`] for one of them.
trait TurnsTime {
    /// As [`TurnsHost::now_us`].
    fn now_us(&self) -> u64;

    /// As [`TurnsHost::wait`], on what `told` holds.
    fn wait(&self, told: &Told, at_us: u64, wakes: bool) -> bool;
}

/// The host's monotonic clock (`wz_host_sync::monotonic_ns`, which a model checker's run moves)
/// from the thread's start.
struct HostTime {
    started_ns: u64,
}

impl TurnsTime for HostTime {
    fn now_us(&self) -> u64 {
        wz_host_sync::monotonic_ns().saturating_sub(self.started_ns) / 1_000
    }

    fn wait(&self, told: &Told, at_us: u64, wakes: bool) -> bool {
        // An instant past the clock's reach is never come to: the wait is told or stopped.
        let until_ns = at_us
            .checked_mul(1_000)
            .and_then(|at_ns| self.started_ns.checked_add(at_ns));
        let (held, _) = told.woken.wait_timeout_while(
            told.stopped.lock(),
            until_ns.map_or(Duration::MAX, |until_ns| {
                Duration::from_nanos(until_ns.saturating_sub(wz_host_sync::monotonic_ns()))
            }),
            |stopped| !*stopped && !told.owes_a_turn(wakes),
        );
        *held
    }
}

/// The clock of a session on its program's time base, which no wait of the host's comes to: the
/// thread sleeps until the program says its time has moved on ([`TimeMoved`]), as the session's
/// read does, and reads it again.
#[cfg(feature = "time-base")]
struct ProgramTime<C>(C);

#[cfg(feature = "time-base")]
impl<C: ClockSource> TurnsTime for ProgramTime<C> {
    fn now_us(&self) -> u64 {
        self.0.now_us()
    }

    fn wait(&self, told: &Told, at_us: u64, wakes: bool) -> bool {
        loop {
            // Lowered before the time is read, so a word begun after it rings again; the exchange
            // acquires the time the word before it told of.
            told.time_moved.swap(false, Ordering::AcqRel);
            // Read with no lock held: a program may say its word from inside its read.
            let come = self.0.now_us() >= at_us;
            let mut held = told.stopped.lock();
            loop {
                if come || *held || told.owes_a_turn(wakes) {
                    return *held;
                }
                if told.time_moved.load(Ordering::Acquire) {
                    break;
                }
                held = told.woken.wait(held);
            }
        }
    }
}

/// The task's thread's host: the time it turns by, and its wait on [`Told`].
struct ThreadHost<T> {
    time: T,
    told: Arc<Told>,
}

impl<T: TurnsTime> TurnsHost for ThreadHost<T> {
    fn now_us(&self) -> u64 {
        self.time.now_us()
    }

    fn wait(&self, at_us: u64, wakes: bool) -> bool {
        self.time.wait(&self.told, at_us, wakes)
    }

    fn wake(&self) -> Arc<dyn Fn() + Send + Sync> {
        let told = Arc::clone(&self.told);
        Arc::new(move || told.owe_batch())
    }

    fn batch_owed(&self) -> bool {
        self.told.batch_owed.load(Ordering::Acquire)
    }

    fn lower_batch(&self) {
        self.told.batch_owed.store(false, Ordering::Release);
    }

    fn lease_waker(&self) -> Waker {
        Waker::from(Arc::clone(&self.told))
    }

    fn lower_lease(&self) -> bool {
        self.told.lease_owed.swap(false, Ordering::AcqRel)
    }
}

impl LeaseTask {
    /// Start the turns of the keep-alives of `engine`'s session, and of the windows its senders
    /// pace, or `None` where the host gives no thread.
    fn start<L, C, Abi>(engine: EngineHold<Session<L, C, Abi>>) -> Option<Self>
    where
        L: CoopLinks + 'static,
        C: ClockSource + Clone + 'static,
        Abi: EngineCallbacks + 'static,
        EngineHold<Session<L, C, Abi>>: Send,
    {
        let told = Arc::new(Told::default());
        let rung = Arc::clone(&told);
        let host_time = HostTime {
            started_ns: wz_host_sync::monotonic_ns(),
        };
        // In the span current where the turns are started, as upstream's transmit task runs in
        // the span of the open that spawned it.
        let caller = CallerSpan::current();
        let thread = std_thread::spawn(&LEASE, move || {
            caller.in_scope(|| {
                #[cfg(feature = "time-base")]
                if let Some((time_base, clock)) = engine.program_time() {
                    let moves = pin!(TimeBaseWatch::new(&time_base));
                    drop(time_base);
                    let word = Arc::new(TimeMoved(Arc::clone(&rung)));
                    moves.as_ref().watch(Waker::from(word));
                    let time = ProgramTime(clock);
                    return run_turns(&engine, &ThreadHost { time, told: rung });
                }
                let time = host_time;
                run_turns(&engine, &ThreadHost { time, told: rung });
            });
        })
        .ok()?;
        Some(Self {
            told,
            thread: Mutex::new(Some(thread)),
        })
    }

    /// End the turns and wait for the thread to have ended, so no keep-alive is sent once this
    /// returns, and what the paced windows held is written. Stopping a stopped task is nothing.
    pub fn stop(&self) {
        *self.told.stopped.lock() = true;
        self.told.woken.notify_all();
        let thread = self.thread.lock().take();
        if let Some(thread) = thread {
            let _ = thread.join();
        }
    }
}

/// The task's turns until it is stopped or the session closed, each what [`BesideTurns`] says is owed
/// at the host's instant: a keep-alive turn, a write of what the senders left in the windows they
/// pace, or a wait on `host`. The windows are closed, what they hold written, as it ends.
pub(crate) fn run_turns<L, C, Abi, H>(engine: &Session<L, C, Abi>, host: &H)
where
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
    H: TurnsHost,
{
    // A session whose queue does not batch, or whose read sends its keep-alives, paces nothing.
    let limit_us = engine.pace_batches(host.wake()).ok().flatten();
    engine.watch_lease(host.lease_waker());
    let mut turns = BesideTurns::new(host.now_us(), limit_us);
    let mut stopped = false;
    loop {
        let now_us = host.now_us();
        if host.lower_lease() {
            turns.owe_lease(now_us);
        }
        match turns.next(now_us, host.batch_owed(), stopped) {
            BesideNext::End => break,
            BesideNext::LeaseTurn => {
                // A refused turn is a closed session, which owes no keep-alive any more.
                let Ok(turn) = engine.lease_turn() else {
                    break;
                };
                turns.leased(host.now_us(), turn.next_in_us);
            }
            BesideNext::BatchTurn => {
                host.lower_batch();
                if engine.batch_turn().is_err() {
                    break;
                }
            }
            BesideNext::Wait { at_us, wakes } => stopped = host.wait(at_us, wakes),
        }
    }
    let _ = engine.end_paced_batches();
}

impl Drop for LeaseTask {
    fn drop(&mut self) {
        self.stop();
    }
}

impl<L, C, Abi> CoopDrive<L, C, Abi>
where
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks + 'static,
    EngineHold<Session<L, C, Abi>>: Send,
{
    /// Start the thread that sends the session's keep-alives beside its read, holding the session's
    /// engine, or `None` where the host gives no thread. A session whose config leaves its
    /// keep-alives to the read refuses the first turn, so the thread ends at once.
    pub fn start_lease_task(&self) -> Option<LeaseTask> {
        LeaseTask::start(self.engine_hold().clone())
    }
}
