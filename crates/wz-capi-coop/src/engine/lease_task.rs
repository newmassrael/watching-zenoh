// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The thread that runs a session's turns of the keep-alives beside its read
//! ([`CoopEngine::lease_turn`]) on a host with `std`: what every ABI that opens a session whose
//! config sends its keep-alives there starts with the session's read task.

use std::sync::{Arc, Condvar, Mutex, PoisonError};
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
///
/// While it runs, the session's sends are paced (`tx-paced-batching`, `CoopEngine::pace_all`):
/// a face's sender keeps the frames a stream fills inside the quiet floor, a face that begins to
/// hold one wakes this thread, and its turns write what was held at the batching time limit, as
/// upstream's transmit task writes a batch its producers kept filling. As it ends, each face
/// writes what it held and its sends are no longer paced.
pub struct LeaseTask {
    /// What the task's wait between turns is woken on.
    stop: Arc<LeaseWait>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

/// What ends the wait of the task between two turns before the next is owed.
#[derive(Default)]
struct Turns {
    /// The task is to end.
    stopped: bool,
    /// A paced face began to hold a frame since the last turn, which may be owed before the turn
    /// the wait was counted to.
    #[cfg(feature = "tx-paced-batching")]
    held: bool,
}

/// The task's wait between turns and what ends it, which its stop and, while it paces the
/// session's sends, each face that begins a hold write.
#[derive(Default)]
struct LeaseWait {
    turns: Mutex<Turns>,
    woken: Condvar,
}

impl Turns {
    /// Whether the wait ends before the next turn is owed.
    fn cut(&self) -> bool {
        #[cfg(feature = "tx-paced-batching")]
        if self.held {
            return true;
        }
        self.stopped
    }
}

/// The wake each paced face is handed (`CoopEngine::pace_all`), rung where it begins a hold.
#[cfg(feature = "tx-paced-batching")]
impl std::task::Wake for LeaseWait {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.turns
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .held = true;
        self.woken.notify_all();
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
        let stop = Arc::new(LeaseWait::default());
        let told = Arc::clone(&stop);
        // In the span current where the turns are started, as upstream's transmit task runs in
        // the span of the open that spawned it.
        let caller = CallerSpan::current();
        let thread = std::thread::Builder::new()
            .name("wz-lease".to_owned())
            .spawn(move || {
                caller.in_scope(|| {
                    // The session's sends are paced once a turn was made, so a session whose
                    // config refuses the turns is never paced, and stop being paced as the turns
                    // end, each face writing what it held.
                    #[cfg(feature = "tx-paced-batching")]
                    let mut pacing = false;
                    // A refused turn is a closed session, which owes no keep-alive any more.
                    while let Ok(turn) = engine.lease_turn() {
                        #[cfg(feature = "tx-paced-batching")]
                        if !pacing {
                            pacing = true;
                            engine.pace_all(Some(std::task::Waker::from(Arc::clone(&told))));
                        }
                        let wait = Duration::from_micros(turn.next_in_us);
                        let held = told.turns.lock().unwrap_or_else(PoisonError::into_inner);
                        let (held, _) = told
                            .woken
                            .wait_timeout_while(held, wait, |turns| !turns.cut())
                            .unwrap_or_else(PoisonError::into_inner);
                        if held.stopped {
                            break;
                        }
                        // The hold that ended the wait is the next turn's to write.
                        #[cfg(feature = "tx-paced-batching")]
                        {
                            let mut held = held;
                            held.held = false;
                        }
                    }
                    #[cfg(feature = "tx-paced-batching")]
                    if pacing {
                        engine.pace_all(None);
                    }
                })
            })
            .ok()?;
        Some(Self {
            stop,
            thread: Mutex::new(Some(thread)),
        })
    }

    /// End the turns and wait for the thread to have ended, so no keep-alive is sent once this
    /// returns. Stopping a stopped task is nothing.
    pub fn stop(&self) {
        self.stop
            .turns
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .stopped = true;
        self.stop.woken.notify_all();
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
