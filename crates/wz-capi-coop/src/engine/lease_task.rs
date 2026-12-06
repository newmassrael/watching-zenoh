// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The thread that runs a session's turns of the keep-alives beside its read
//! ([`CoopEngine::lease_turn`]) on a host with `std`: what every ABI that opens a session whose
//! config sends its keep-alives there starts with the session's read task.

use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::task::{Wake, Waker};
use std::thread::JoinHandle;
use std::time::Duration;

use wz_capi_port::EngineCallbacks;
use wz_platform::caller_span::CallerSpan;
use wz_runtime_coop::ClockSource;

use super::{CoopDrive, CoopEngine, CoopLinks, EngineHold};

/// The thread that sends a session's keep-alives beside its read ([`CoopEngine::lease_turn`]), as
/// upstream zenoh's transmit task sends a link's KeepAlive apart from the receive task that calls
/// the callbacks (`io/zenoh-transport/src/unicast/universal/link.rs` @ `let message:
/// TransportMessage = KeepAlive.into();`): a callback that blocks past the lease leaves the peers
/// hearing the session. It ends when it is stopped or dropped, or when the session it turns is
/// closed.
pub struct LeaseTask {
    /// What the task's wait between turns reads and is woken on.
    told: Arc<Told>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

/// What ends the wait of a lease task between two turns: its stop, or a get asked since the last
/// turn that falls due before the next (`CoopEngine::watch_lease`).
#[derive(Default)]
struct Told {
    state: Mutex<ToldState>,
    changed: Condvar,
}

#[derive(Default)]
struct ToldState {
    stopped: bool,
    woken: bool,
}

impl Wake for Told {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .woken = true;
        self.changed.notify_all();
    }
}

impl LeaseTask {
    /// Start the turns of the keep-alives of `engine`'s session, or `None` where the host gives
    /// no thread.
    fn start<L, C, Abi>(engine: EngineHold<CoopEngine<L, C, Abi>>) -> Option<Self>
    where
        L: CoopLinks + 'static,
        C: ClockSource + Clone + 'static,
        Abi: EngineCallbacks + 'static,
        EngineHold<CoopEngine<L, C, Abi>>: Send,
    {
        let told = Arc::new(Told::default());
        engine.watch_lease(Waker::from(Arc::clone(&told)));
        let waits = Arc::clone(&told);
        // In the span current where the turns are started, as upstream's transmit task runs in
        // the span of the open that spawned it.
        let caller = CallerSpan::current();
        let thread = std::thread::Builder::new()
            .name("wz-lease".to_owned())
            .spawn(move || {
                caller.in_scope(|| {
                    // A refused turn is a closed session, which owes no keep-alive any more.
                    while let Ok(turn) = engine.lease_turn() {
                        let wait = Duration::from_millis(turn.next_in_ms.max(1));
                        let held = waits.state.lock().unwrap_or_else(PoisonError::into_inner);
                        let (mut held, _) = waits
                            .changed
                            .wait_timeout_while(held, wait, |told| !told.stopped && !told.woken)
                            .unwrap_or_else(PoisonError::into_inner);
                        if held.stopped {
                            break;
                        }
                        held.woken = false;
                    }
                })
            })
            .ok()?;
        Some(Self {
            told,
            thread: Mutex::new(Some(thread)),
        })
    }

    /// End the turns and wait for the thread to have ended, so no keep-alive is sent once this
    /// returns. Stopping a stopped task is nothing.
    pub fn stop(&self) {
        self.told
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .stopped = true;
        self.told.changed.notify_all();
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
