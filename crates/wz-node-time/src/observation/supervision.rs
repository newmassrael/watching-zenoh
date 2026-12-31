// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The node's supervisor, driven from C (the deadline the application feeds, an instrument of the
//! observation plane).
//!
//! An application that must keep making progress (a control loop, a task that polls a bus) feeds a
//! checkpoint on every pass. If a feed does not come in time the checkpoint expires, a hook runs
//! once, and the node can say that something it supervises has stopped. A node that feeds a
//! hardware watchdog feeds it only while every checkpoint is armed, so a hung one stops the feed.
//!
//! Nothing here runs by itself: the library holds no timer for a deadline the application chose
//! at run time. The program calls [`check`] on its own cadence, and the supervisor compares the
//! time it is given with the deadlines it holds ([`wz_session_core::supervisor`]).
//!
//! The one supervisor is the process's. Its storage is the build's `SUPERVISION_CHECKPOINTS`
//! checkpoints, and it watches as many of them as the process's runtime limits lend it
//! ([`wz_session_core::process_limits`]), which its first door takes.

use core::ffi::c_void;

use wz_host_sync::{Instant, Mutex, MutexGuard, OnceLock};

use wz_session_core::policy::SessionPolicy;
use wz_session_core::supervision::SupervisionState;
use wz_session_core::supervisor::{BuildSupervisor, StartRefused, Stop, MAX_CHECKPOINTS};

use super::Refusal;
pub use crate::program_closure::DropFn;
use crate::program_closure::{self, Closure, Holds, Place};

/// A checkpoint that missed its deadline, lent to the callback for the call only: 16 bytes on a
/// 64-bit target, 12 on a 32-bit one. `struct_size` is the bytes the library filled; a later
/// build appends its fields at the end, so a callback reads a field only when it ends at or under
/// `struct_size`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Expiry {
    /// The bytes of this struct the library filled: its size.
    pub struct_size: usize,
    /// The checkpoint's number.
    pub checkpoint: u8,
    /// Zero.
    pub reserved: [u8; 7],
}

impl Expiry {
    /// The expiry of `checkpoint`.
    pub const fn of(checkpoint: u8) -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            checkpoint,
            reserved: [0; 7],
        }
    }
}

/// The program's callback, called once for each checkpoint that expires, with its context first and
/// the checkpoint's number.
pub type HookFn = unsafe extern "C" fn(context: *mut c_void, checkpoint: u8);

/// The program's callback, called once for each checkpoint that expires, with its context last.
pub type CallbackFn = unsafe extern "C" fn(expiry: *const Expiry, context: *mut c_void);

/// A callback, in the arguments of the ABI that set it.
#[derive(Clone, Copy)]
pub enum ExpiryCall {
    /// The context first, and the checkpoint by its number.
    ContextFirst(HookFn),
    /// The context last.
    ContextLast(CallbackFn),
}

/// A checkpoint that is not supervised.
pub const STATE_DISARMED: u8 = 0;
/// A checkpoint that is supervised and fed in time.
pub const STATE_ARMED: u8 = 1;
/// A checkpoint whose expiry callback is running.
pub const STATE_EXPIRING: u8 = 2;
/// A checkpoint whose callback has run.
pub const STATE_EXPIRED: u8 = 3;
/// What [`state`] answers for a checkpoint there is none of.
pub const STATE_NO_SUCH_CHECKPOINT: u8 = 255;

struct Doors {
    supervisor: BuildSupervisor,
    callback: Place<ExpiryCall>,
    origin: Instant,
}

// SAFETY: the callback's is the one place there is.
unsafe impl Holds for Doors {
    type Call = ExpiryCall;
    type Name = ();

    fn place(&mut self, (): ()) -> Option<&mut Place<ExpiryCall>> {
        Some(&mut self.callback)
    }
}

impl Doors {
    /// Milliseconds since the first call, in the 32 bits the supervisor compares.
    fn now(&self) -> u32 {
        self.origin.elapsed().as_millis() as u32
    }
}

/// The policies the process's supervisor runs under: the one place its creator, the first call
/// of a door, decides them. The build defaults, until the process is handed a run-time document.
fn resolve_policy() -> SessionPolicy {
    SessionPolicy::defaults()
}

fn doors() -> &'static Mutex<Doors> {
    static DOORS: OnceLock<Mutex<Doors>> = OnceLock::new();
    DOORS.get_or_init(|| {
        Mutex::new(Doors {
            supervisor: BuildSupervisor::of_snapshots(
                &resolve_policy(),
                &wz_session_core::process_limits::snapshot::take(),
            ),
            callback: Place::new(),
            origin: Instant::now(),
        })
    })
}

fn locked() -> MutexGuard<'static, Doors> {
    doors().lock()
}

/// Set the callback [`check`] calls for a checkpoint that missed its deadline, or clear it with no
/// `call`. With none set, an expired checkpoint is still marked expired and makes the supervisor
/// unhealthy. The callback runs on the thread that calls [`check`], with no lock of the library
/// held.
///
/// The library takes `call`, `drop` and `context` as one closure: `drop`, if any, runs once, after
/// the last call has returned, when another callback takes its place or it is cleared, or before
/// this returns where there is no `call`. It runs with no lock of the library held, and this waits
/// for no call.
///
/// # Safety
/// `call` and `drop` must be safe to call with `context` from every thread that calls [`check`] or
/// this, and `context` valid, until `drop` has run; without one, until no call runs after the
/// callback was let go of.
pub unsafe fn set_callback(call: Option<ExpiryCall>, drop: Option<DropFn>, context: *mut c_void) {
    // SAFETY: the contract of this function is the closure's.
    let callback = unsafe { Closure::new(call, drop, context) }.with_its_call();
    let let_go = locked().callback.put(callback);
    core::mem::drop(let_go);
}

/// Begin supervising `checkpoint`, with a deadline `timeout_ms` after now and after each feed.
/// [`Refusal::Invalid`] for a checkpoint the process does not watch (`SUPERVISION_CHECKPOINTS`), or
/// a timeout of 0 or past 2147483647 ms. A checkpoint that is already supervised is left as it is.
pub fn start(checkpoint: u8, timeout_ms: u32) -> Result<(), Refusal> {
    let mut doors = locked();
    let now = doors.now();
    match doors
        .supervisor
        .start(usize::from(checkpoint), now, timeout_ms)
    {
        Ok(()) => Ok(()),
        Err(StartRefused::NoSuchCheckpoint | StartRefused::TimeoutOutOfRange) => {
            Err(Refusal::Invalid)
        }
    }
}

/// The program made progress: start `checkpoint`'s deadline again. A checkpoint that is not armed
/// ignores it. [`Refusal::Invalid`] for a checkpoint the process does not watch.
pub fn feed(checkpoint: u8) -> Result<(), Refusal> {
    let mut doors = locked();
    if usize::from(checkpoint) >= doors.supervisor.checkpoints() {
        return Err(Refusal::Invalid);
    }
    let now = doors.now();
    doors.supervisor.feed(usize::from(checkpoint), now);
    Ok(())
}

/// Stop supervising `checkpoint`. [`Refusal::Unavailable`] when its expiry callback is running: it
/// does not stop until the callback returns. [`Refusal::Invalid`] for a checkpoint the process does not
/// watch.
pub fn stop(checkpoint: u8) -> Result<(), Refusal> {
    match locked().supervisor.stop(usize::from(checkpoint)) {
        Stop::Stopped => Ok(()),
        Stop::Refused => Err(Refusal::Unavailable),
        Stop::NoSuchCheckpoint => Err(Refusal::Invalid),
    }
}

/// Compare the time with every deadline and call the program for each checkpoint that has expired,
/// once, each call made inside `around`: how the ABI calls its program. The program calls it on its
/// own cadence.
pub fn check(around: impl Fn(&mut dyn FnMut())) {
    let check = {
        let mut doors = locked();
        let now = doors.now();
        doors.supervisor.check(now)
    };
    if check.is_clear() {
        return;
    }
    for index in 0..MAX_CHECKPOINTS {
        if !check.hook(index) {
            continue;
        }
        // The expiry is written to the node's event log before the program's callback runs, so it is
        // in the log whatever the callback does, and once: the supervisor reports each expiry to
        // exactly one check. A build without the log writes nothing.
        #[cfg(feature = "event-ring")]
        super::events::emit_supervision_expired(index);
        let checkpoint = index as u8;
        program_closure::call(
            doors(),
            |_| Some(()),
            |call, context| {
                // SAFETY: the program's callback, under the contract of its closure
                // (`Closure::new`); the expiry outlives the call.
                around(&mut || unsafe {
                    match call {
                        ExpiryCall::ContextFirst(call) => call(context, checkpoint),
                        ExpiryCall::ContextLast(call) => call(&Expiry::of(checkpoint), context),
                    }
                });
            },
        );
        locked().supervisor.hook_done(index);
    }
}

/// Whether the node is healthy: at least one checkpoint is supervised and every supervised one is
/// armed. A node that feeds a hardware watchdog feeds it when this is so.
pub fn healthy() -> bool {
    locked().supervisor.is_healthy()
}

/// The state of `checkpoint`: [`STATE_DISARMED`], [`STATE_ARMED`], [`STATE_EXPIRING`] or
/// [`STATE_EXPIRED`], or [`STATE_NO_SUCH_CHECKPOINT`].
pub fn state(checkpoint: u8) -> u8 {
    match locked().supervisor.state(usize::from(checkpoint)) {
        Some(SupervisionState::Disarmed) => STATE_DISARMED,
        Some(SupervisionState::Armed) => STATE_ARMED,
        Some(SupervisionState::Expiring) => STATE_EXPIRING,
        Some(SupervisionState::Expired) => STATE_EXPIRED,
        None => STATE_NO_SUCH_CHECKPOINT,
    }
}
