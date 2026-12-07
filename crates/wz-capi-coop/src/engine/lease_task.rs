// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The thread that runs a session's turns of the keep-alives beside its read
//! ([`CoopEngine::lease_turn`]) on a host with `std`: what every ABI that opens a session whose
//! config sends its keep-alives there starts with the session's read task. The same thread writes
//! what the session's senders leave in the windows they pace ([`CoopEngine::pace_batches`]).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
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

/// What the task's thread waits on between its turns, and what wakes it: its stop, and a batch a
/// sender left in a paced window.
#[derive(Default)]
struct Told {
    stopped: Mutex<bool>,
    woken: Condvar,
    /// A sender left a batch in a paced window that no write carries yet: raised through the wake
    /// the windows are given, lowered by the thread before it writes them.
    batch_owed: AtomicBool,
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

    /// Wait until `until`, the task's stop or, where `batches`, a batch owed: whether the task is
    /// stopped.
    fn wait(&self, until: Instant, batches: bool) -> bool {
        let held = self.stopped.lock().unwrap_or_else(PoisonError::into_inner);
        let (held, _) = self
            .woken
            .wait_timeout_while(
                held,
                until.saturating_duration_since(Instant::now()),
                |stopped| !*stopped && !(batches && self.batch_owed.load(Ordering::Acquire)),
            )
            .unwrap_or_else(PoisonError::into_inner);
        *held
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
        let turns = Arc::clone(&told);
        // In the span current where the turns are started, as upstream's transmit task runs in
        // the span of the open that spawned it.
        let caller = CallerSpan::current();
        let thread = std::thread::Builder::new()
            .name("wz-lease".to_owned())
            .spawn(move || caller.in_scope(|| run_turns(&engine, &turns)))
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

/// The task's turns until it is stopped or the session closed: a keep-alive turn each time the
/// last said one is owed and, where the session's senders pace its windows, a write of what they
/// left the batching time limit after the first sender left something.
fn run_turns<L, C, Abi>(engine: &EngineHold<CoopEngine<L, C, Abi>>, told: &Arc<Told>)
where
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks + 'static,
{
    let owing = Arc::clone(told);
    let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || owing.owe_batch());
    // A session whose queue does not batch, or whose read sends its keep-alives, paces nothing.
    let limit = engine
        .pace_batches(wake)
        .ok()
        .flatten()
        .map(Duration::from_micros);
    let mut lease_at = Instant::now();
    loop {
        if Instant::now() >= lease_at {
            // A refused turn is a closed session, which owes no keep-alive any more.
            let Ok(turn) = engine.lease_turn() else {
                break;
            };
            lease_at = Instant::now() + Duration::from_millis(turn.next_in_ms.max(1));
        }
        if told.wait(lease_at, limit.is_some()) {
            break;
        }
        let Some(limit) = limit.filter(|_| told.batch_owed.load(Ordering::Acquire)) else {
            continue;
        };
        // What the senders left is held back for the time limit, for them to add to it or write
        // it themselves; lowered before the write, so a batch left after it rings again.
        if told.wait(Instant::now() + limit, false) {
            break;
        }
        told.batch_owed.store(false, Ordering::Release);
        if engine.batch_turn().is_err() {
            break;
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
