// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The thread that runs a session's turns of the keep-alives beside its read
//! ([`CoopEngine::lease_turn`]) on a host with `std`: what every ABI that opens a session whose
//! config sends its keep-alives there starts with the session's read task. The same thread writes
//! what the session's senders leave in the windows they pace ([`CoopEngine::pace_batches`]).
//!
//! What the thread does next is decided by [`Turns`], which reads only the instant it is given,
//! whether a batch is owed and whether the task was stopped, and is driven by [`run_turns`]
//! through a [`TurnsHost`]: the thread's host waits on a condition variable on `std`'s clock, a
//! test's on the simulated world's. The race between a sender's wake and the thread's wait on the
//! condition variable (`Told::owe_batch` rings under the lock the wait reads under) is the
//! thread's host's alone, and no deterministic test reaches it.
//!
//! The turns of the keep-alives also end the gets whose deadline passed, as upstream times a query
//! out on a runtime apart from its receive (`zenoh/src/api/session.rs` @
//! `.spawn_with_rt(zenoh_runtime::ZRuntime::Net, {`): a get asked since the last turn that falls
//! due before the next wakes the thread through the waker the session's ledger is given
//! (`CoopEngine::watch_lease`), and the turn is owed at once.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::task::{Wake, Waker};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use wz_capi_port::EngineCallbacks;
use wz_platform::caller_span::CallerSpan;
use wz_runtime_coop::ClockSource;

use super::{CoopDrive, CoopEngine, CoopLinks, EngineHold};

/// The thread that sends a session's keep-alives beside its read ([`CoopEngine::lease_turn`]), as
/// upstream zenoh's transmit task sends a link's KeepAlive apart from the receive task that calls
/// the callbacks (`io/zenoh-transport/src/unicast/universal/link.rs` @ `let message:
/// TransportMessage = KeepAlive.into();`): a callback that blocks past the lease leaves the peers
/// hearing the session. The same thread writes what the session's senders leave in the windows
/// they pace ([`CoopEngine::pace_batches`]) once the batching time limit has passed, as that task
/// also writes the batches its producers stage. It ends when it is stopped or dropped, or when the
/// session it turns is closed, and closes those windows as it ends.
pub struct LeaseTask {
    told: Arc<Told>,
    thread: Mutex<Option<JoinHandle<()>>>,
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
}

impl Told {
    /// The wake a paced window calls: the first since the thread last wrote the windows rings it.
    fn owe_batch(&self) {
        if !self.batch_owed.swap(true, Ordering::AcqRel) {
            // Rung under the lock the thread reads the flag under before it waits, so the ring is
            // not lost between its read and its wait.
            let _held = self.stopped.lock().unwrap_or_else(PoisonError::into_inner);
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
            let _held = self.stopped.lock().unwrap_or_else(PoisonError::into_inner);
            self.woken.notify_one();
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

    /// The waker the session's ledger is given (`CoopEngine::watch_lease`), rung when a get is
    /// asked that falls due before the next turn of the keep-alives.
    fn lease_waker(&self) -> Waker;

    /// Lower the flag [`Self::lease_waker`] raises, before the turn it owes: whether it was
    /// raised. A get asked after rings again.
    fn lower_lease(&self) -> bool;
}

/// What the task does next ([`Turns::next`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Next {
    /// A turn of the keep-alives ([`CoopEngine::lease_turn`]), its answer told back by
    /// [`Turns::leased`].
    LeaseTurn,
    /// Lower the batch owed and write the paced windows ([`CoopEngine::batch_turn`]).
    BatchTurn,
    /// Wait until `at_us`, or the stop, or, where `wakes`, a batch owed.
    Wait {
        /// The instant the wait ends at, on the host's epoch.
        at_us: u64,
        /// Whether a batch owed ends it.
        wakes: bool,
    },
    /// The task was stopped: the windows are closed and the thread ends.
    End,
}

/// When the task's next turns are owed: the keep-alives' at the instant the last turn said, the
/// windows' the batching time limit after a batch was first owed. Reads no clock of its own.
#[derive(Debug)]
pub(crate) struct Turns {
    lease_at_us: u64,
    /// The batching time limit where the windows are paced.
    limit_us: Option<u64>,
    /// When the owed batch is written, once one is owed.
    batch_at_us: Option<u64>,
}

impl Turns {
    /// Turns started at `now_us`, the first of the keep-alives owed at once; `limit_us` the
    /// batching time limit of windows the senders pace, `None` where none is.
    pub(crate) fn new(now_us: u64, limit_us: Option<u64>) -> Self {
        Self {
            lease_at_us: now_us,
            limit_us,
            batch_at_us: None,
        }
    }

    /// What is owed at `now_us`, with whether a batch is owed and whether the task was stopped.
    /// A batch first owed is written the time limit after it was first seen, whatever is owed
    /// meanwhile, as upstream's writer holds a batch for its producers to add to; the wait in
    /// between ends at the earlier of that and the next keep-alive turn.
    pub(crate) fn next(&mut self, now_us: u64, owed: bool, stopped: bool) -> Next {
        if stopped {
            return Next::End;
        }
        if now_us >= self.lease_at_us {
            return Next::LeaseTurn;
        }
        if let Some(limit_us) = self.limit_us {
            match self.batch_at_us {
                None if owed => self.batch_at_us = Some(now_us.saturating_add(limit_us)),
                Some(at_us) if now_us >= at_us => {
                    self.batch_at_us = None;
                    return Next::BatchTurn;
                }
                _ => {}
            }
        }
        Next::Wait {
            at_us: self
                .batch_at_us
                .map_or(self.lease_at_us, |at_us| at_us.min(self.lease_at_us)),
            wakes: self.limit_us.is_some() && self.batch_at_us.is_none(),
        }
    }

    /// A turn of the keep-alives is owed at `now_us`, earlier than the last turn said: a get
    /// asked since falls due before it.
    pub(crate) fn owe_lease(&mut self, now_us: u64) {
        self.lease_at_us = self.lease_at_us.min(now_us);
    }

    /// The keep-alives' turn made at `now_us` said the next is owed `next_in_ms` on, at least a
    /// millisecond.
    pub(crate) fn leased(&mut self, now_us: u64, next_in_ms: u64) {
        self.lease_at_us = now_us.saturating_add(next_in_ms.max(1).saturating_mul(1000));
    }
}

/// The task's thread's host: `std`'s clock from the thread's start, and its wait on [`Told`].
struct ThreadHost {
    started: Instant,
    told: Arc<Told>,
}

impl TurnsHost for ThreadHost {
    fn now_us(&self) -> u64 {
        u64::try_from(self.started.elapsed().as_micros()).unwrap_or(u64::MAX)
    }

    fn wait(&self, at_us: u64, wakes: bool) -> bool {
        // An instant past the clock's reach is never come to: the wait is told or stopped.
        let until = self.started.checked_add(Duration::from_micros(at_us));
        let held = self
            .told
            .stopped
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let (held, _) = self
            .told
            .woken
            .wait_timeout_while(
                held,
                until.map_or(Duration::MAX, |until| {
                    until.saturating_duration_since(Instant::now())
                }),
                |stopped| {
                    !*stopped
                        && !self.told.lease_owed.load(Ordering::Acquire)
                        && !(wakes && self.batch_owed())
                },
            )
            .unwrap_or_else(PoisonError::into_inner);
        *held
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
    fn start<L, C, Abi>(engine: EngineHold<CoopEngine<L, C, Abi>>) -> Option<Self>
    where
        L: CoopLinks + 'static,
        C: ClockSource + Clone + 'static,
        Abi: EngineCallbacks + 'static,
        EngineHold<CoopEngine<L, C, Abi>>: Send,
    {
        let told = Arc::new(Told::default());
        let host = ThreadHost {
            started: Instant::now(),
            told: Arc::clone(&told),
        };
        // In the span current where the turns are started, as upstream's transmit task runs in
        // the span of the open that spawned it.
        let caller = CallerSpan::current();
        let thread = std::thread::Builder::new()
            .name("wz-lease".to_owned())
            .spawn(move || caller.in_scope(|| run_turns(&engine, &host)))
            .ok()?;
        Some(Self {
            told,
            thread: Mutex::new(Some(thread)),
        })
    }

    /// End the turns and wait for the thread to have ended, so no keep-alive is sent once this
    /// returns, and what the paced windows held is written. Stopping a stopped task is nothing.
    pub fn stop(&self) {
        *self
            .told
            .stopped
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = true;
        self.told.woken.notify_all();
        let thread = self
            .thread
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(thread) = thread {
            let _ = thread.join();
        }
    }
}

/// The task's turns until it is stopped or the session closed, each what [`Turns`] says is owed
/// at the host's instant: a keep-alive turn, a write of what the senders left in the windows they
/// pace, or a wait on `host`. The windows are closed, what they hold written, as it ends.
pub(crate) fn run_turns<L, C, Abi, H>(engine: &CoopEngine<L, C, Abi>, host: &H)
where
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
    H: TurnsHost,
{
    // A session whose queue does not batch, or whose read sends its keep-alives, paces nothing.
    let limit_us = engine.pace_batches(host.wake()).ok().flatten();
    engine.watch_lease(host.lease_waker());
    let mut turns = Turns::new(host.now_us(), limit_us);
    let mut stopped = false;
    loop {
        let now_us = host.now_us();
        if host.lower_lease() {
            turns.owe_lease(now_us);
        }
        match turns.next(now_us, host.batch_owed(), stopped) {
            Next::End => break,
            Next::LeaseTurn => {
                // A refused turn is a closed session, which owes no keep-alive any more.
                let Ok(turn) = engine.lease_turn() else {
                    break;
                };
                turns.leased(host.now_us(), turn.next_in_ms);
            }
            Next::BatchTurn => {
                host.lower_batch();
                if engine.batch_turn().is_err() {
                    break;
                }
            }
            Next::Wait { at_us, wakes } => stopped = host.wait(at_us, wakes),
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
    EngineHold<CoopEngine<L, C, Abi>>: Send,
{
    /// Start the thread that sends the session's keep-alives beside its read, holding the session's
    /// engine, or `None` where the host gives no thread. A session whose config leaves its
    /// keep-alives to the read refuses the first turn, so the thread ends at once.
    pub fn start_lease_task(&self) -> Option<LeaseTask> {
        LeaseTask::start(self.engine_hold().clone())
    }
}
