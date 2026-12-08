// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a C ABI's session handle asks of the engine that runs the session: [`SessionDrive`].
//!
//! [`SessionApi`](crate::SessionApi) is what declarations and publishes go through, and an
//! entity keeps it for its life. This is the other half: the session as a C handle holds it —
//! its identity, its close, and how it is driven. zenoh-pico has two arms here. In the
//! multi-threaded one a read task drives the session, and the program starts and stops it. In
//! the single-threaded one the program drives the session itself, with `zp_read`,
//! `zp_send_keep_alive` and `zp_spin_once`; work happens in those calls and not otherwise. An
//! engine answers both: one that drives itself on a thread of its own answers the second arm's
//! calls as a live session does, and one the program steps does the work in them
//! (`docs/capi-pico-on-coop-engine.md`, decisions D2 and D7).

use alloc::vec::Vec;
use core::any::Any;

/// A start or a stop of the read task was made from inside one of the session's own callbacks.
/// zenoh-pico answers `_Z_ERR_INVALID` and does nothing, and so does an ABI given this.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CalledFromReadTask;

/// Why a start of the read task did not start it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadTaskStartRefused {
    /// The start was made from inside one of the session's own callbacks ([`CalledFromReadTask`]).
    CalledFromReadTask,
    /// The system gave no thread for the task. zenoh-pico answers the error its task creation
    /// reported, `_Z_ERR_SYSTEM_GENERIC` where `pthread_create` refuses
    /// (`vendor/zenoh-pico/src/system/unix/system.c` @ `_Z_CHECK_SYS_ERR(pthread_create(task, attr, fun, arg));`),
    /// and a session opened to start it is not opened.
    NoThread,
}

impl From<CalledFromReadTask> for ReadTaskStartRefused {
    fn from(_: CalledFromReadTask) -> Self {
        Self::CalledFromReadTask
    }
}

/// The session is closed: nothing was read, kept alive or sent. zenoh-pico answers
/// `_Z_ERR_SESSION_CLOSED`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionClosed;

/// Why a step the program made ([`SessionDrive::step_once`]) did not step the session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepRefused {
    /// The session is closed ([`SessionClosed`]).
    Closed,
    /// The session's read task runs: the task steps the session, so a program that chose its read
    /// task at the open, or started it since, does not step it as well.
    ReadTaskRuns,
    /// The session's engine runs the session on a thread of its own, so there is no step for the
    /// program to make.
    Unsupported,
}

impl From<SessionClosed> for StepRefused {
    fn from(_: SessionClosed) -> Self {
        Self::Closed
    }
}

/// Why a hold of the links' transmit admission was not taken or let go of
/// ([`SessionDrive::hold_transmit`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransmitHoldRefused {
    /// The session is closed.
    Closed,
    /// The engine keeps no hold across the program's calls in this build.
    Unsupported,
    /// A link's admission was not taken within the wait: another send holds it. None is held.
    Busy,
    /// A hold is held already, by this thread or another.
    AlreadyHeld,
    /// A release was asked with no hold held.
    NoneHeld,
    /// A release was asked by a thread other than the one that holds the hold.
    OtherThread,
}

/// One session as a C handle holds it, whatever engine runs it.
///
/// `Send + Sync` because a C program may hand its session to any thread in pico's multi-threaded
/// arm. An engine whose own state is single-threaded keeps it behind the session's lock and runs
/// no C callback while holding it (decision D8).
///
/// The engine a session's entities keep is not handed out here: each engine's own drive type
/// hands it out as the engine's own type, so a build of one engine never turns it into a trait
/// object, and an engine that is reached through a trait object hands the object out itself.
pub trait SessionDrive: Send + Sync + 'static {
    /// The session's own zid, zero-padded to 16 bytes: the id its handshakes carry, which is
    /// its engine's, so a drive and its engine cannot name two.
    fn zid(&self) -> [u8; 16];

    /// Close the session: a Close to each peer, the links shut, every callback finished.
    /// Idempotent.
    fn close(&self);

    /// Whether [`Self::close`] has run.
    fn is_closed(&self) -> bool;

    /// Start the read task (zenoh-pico `zp_start_read_task`); idempotent. A system that gives
    /// no thread is an answer, never a panic: the task is not running and a later start tries
    /// again.
    fn start_read_task(&self) -> Result<(), ReadTaskStartRefused>;

    /// Stop the read task (zenoh-pico `zp_stop_read_task`); idempotent. It returns once no
    /// callback is running.
    fn stop_read_task(&self) -> Result<(), CalledFromReadTask>;

    /// Whether the read task runs (zenoh-pico `zp_read_task_is_running`).
    fn read_task_is_running(&self) -> bool;

    /// Read what the session's links hold and dispatch it (zenoh-pico `zp_read`); with
    /// `single`, one message at most.
    fn read(&self, single: bool) -> Result<(), SessionClosed>;

    /// Send a keep-alive on each link now (zenoh-pico `zp_send_keep_alive`).
    fn send_keep_alive(&self) -> Result<(), SessionClosed>;

    /// Run one turn of the session's work, reading, keeping alive and serving what is due
    /// (zenoh-pico `zp_spin_once`): whether it made progress, `false` for a closed session.
    fn spin_once(&self) -> bool;

    /// Step the session once on the caller's thread, as its read task steps it: read what its
    /// links hold, waiting for input at most `most_ms` milliseconds (0: only what is ready now),
    /// keep each lease, dial a lost link again, run what is due and hand what was read to the
    /// callbacks. For a program that opened the session without its read task and runs its own
    /// cycle; refused while the read task runs. An engine that runs the session on a thread of its
    /// own has no such step, which is what this answers unless the engine says otherwise.
    fn step_once(&self, most_ms: u32) -> Result<(), StepRefused> {
        let _ = most_ms;
        if self.is_closed() {
            Err(StepRefused::Closed)
        } else {
            Err(StepRefused::Unsupported)
        }
    }

    /// Take (`hold`) or let go of the transmit admission of every link the session has up: the
    /// place each send on the link holds, kept by the calling thread across its calls, so a send of
    /// another thread finds the link held, as one behind a slow writer does, and answers as its
    /// congestion control says. The take waits at most `most_ms` in all for a place another send
    /// holds (0: one try of each) and holds none when one was not taken; the hold is let go of by
    /// the thread that took it, or by its close of the session. The provided answer is the closed
    /// refusal for a closed session, else [`TransmitHoldRefused::Unsupported`].
    fn hold_transmit(&self, hold: bool, most_ms: u32) -> Result<(), TransmitHoldRefused> {
        let _ = (hold, most_ms);
        if self.is_closed() {
            Err(TransmitHoldRefused::Closed)
        } else {
            Err(TransmitHoldRefused::Unsupported)
        }
    }

    /// The session as the engine's own type, for a capability an ABI reaches only on that
    /// engine (one the port does not carry yet).
    fn as_any(&self) -> &dyn Any;
}

/// A handle the driver of a driven session waits on before the session's next turn
/// ([`DrivenSession::turn`]): what the session's own read would wait on, by the number the
/// session's link stack names it by. A host stack's numbers are the host's own (a POSIX stack's
/// socket and wake are descriptors), so a driver over the host's readiness drives a session over
/// the host's stack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriveHandle {
    /// A socket of the stack's (a POSIX descriptor, a Windows `SOCKET`): waited on for its input,
    /// and for room on it as well where `room` is set, as a link that owes its stack the rest of a
    /// frame is.
    Socket {
        /// The stack's number for it.
        handle: usize,
        /// Whether room on it ends the wait as well as its input.
        room: bool,
    },
    /// A socket of the stack's waited on for room alone: a link whose read stopped until it has
    /// room for what its reader owes, whose input is left where it lies until then.
    Room {
        /// The stack's number for it.
        handle: usize,
    },
    /// The session's wake, which a stop, a close or another thread's word makes ready (a POSIX
    /// stack's: the read end of its pipe): waited on for its input. The turn after the wait makes
    /// it quiet again; the driver reads nothing of it.
    Wake {
        /// The stack's number for it.
        handle: usize,
    },
    /// The readiness set of an owner of faces ([`DrivenOwner`]; a POSIX stack's `epoll` or
    /// `kqueue` descriptor): ready while a link it holds is ready or the set's wake was made, and
    /// waited on for its input. The turn after the wait takes what the set found; the driver reads
    /// nothing of it.
    Set {
        /// The stack's number for it.
        handle: usize,
    },
    /// A handle no readiness of the host's names (a link of the program's own transport, a Windows
    /// event): the driver looks again after a millisecond, as the engine's own wait bounds a wait
    /// beside one.
    Unnamed,
}

/// What a turn of a driven session leaves its driver ([`DrivenSession::turn`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrivenTurn {
    /// Wait until one of the handles the turn wrote is ready, or `ms` milliseconds have passed
    /// (`0`: turn again at once), then turn again.
    Wait {
        /// The longest the wait takes.
        ms: u32,
    },
    /// The run is over: the session was stopped or closed, or the run was never armed. The driver
    /// turns no more and ends the run ([`DrivenSession::end`]).
    Stopped,
}

/// The run a driver's turns are of: handed out by the engine when it arms its read for a driver,
/// named by every turn and by the end, so a turn of a run a stop ended steps nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DrivenRun(usize);

impl DrivenRun {
    /// The run numbered `run` by the engine that armed it.
    pub const fn of(run: usize) -> Self {
        Self(run)
    }

    /// The engine's number for the run.
    pub const fn get(self) -> usize {
        self.0
    }
}

/// A session whose read is made by a driver of the program's executor, turn by turn, in place of
/// a read task of the engine's (docs/design/tokio-engine-exit.md section 2.3, form C): the driver
/// holds no rule of the protocol. It calls a turn, waits on what the turn named, and calls the
/// next; it calls the keep-alives' turn beside them on the time each names; and it ends the run
/// once a turn says it is over, or when the driver itself goes.
///
/// A stop or a close of the session made from another thread waits for the driver to end the run,
/// so the driver ends it on every path, its own drop included.
pub trait DrivenSession: Send + Sync + 'static {
    /// Step the session once with no wait, as its read task's pass steps it: read what its links
    /// hold, keep each lease, dial a lost link again, run what is due and hand what was read to the
    /// callbacks. Then write into `waits`, emptied first, what its read would wait on next, and
    /// answer the bound of that wait, at most `most_ms`.
    ///
    /// Each handle written stays open and names the same socket or wake until the next turn of
    /// `run` or its end, so a driver may register a handle with a reactor for the wait between:
    /// the session lets a link go in a read or once the run is over, and its turns are its only
    /// read: a read of the program's beside them (`SessionDrive::read`) reads nothing, as one
    /// that finds the reader's seat taken does, and a step is refused as beside a read task.
    fn turn(&self, run: DrivenRun, most_ms: u32, waits: &mut Vec<DriveHandle>) -> DrivenTurn;

    /// Send the keep-alives owed now beside the turns, for a session whose config sends them apart
    /// from its read: the milliseconds until the next are owed. `None` for a session that sends
    /// them in its turns, or is closed, which owes the driver no further call.
    fn lease_turn(&self) -> Option<u64>;

    /// The driver ends `run`: a stop or a close waiting for it returns. Ending a run that is not
    /// the session's (one a stop already replaced) is nothing.
    fn end(&self, run: DrivenRun);
}

/// One owner of faces of the engine's read team, turned by a driver of the program's executor in
/// place of a thread of the library's: the faces of every session the owner was given, stepped
/// where its set found them ready, as upstream's receive task of each link runs on a worker of
/// the receive runtime (`io/zenoh-transport/src/unicast/universal/link.rs` @
/// `.spawn_with_rt(zenoh_runtime::ZRuntime::RX, task);`). The driver turns it, waits on what the
/// turn named, and turns it again, until a turn says it ended; the callbacks of its faces run in
/// its turns. Dropped before then, it gives its faces back to their sessions' reads and ends.
pub trait DrivenOwner: Send + 'static {
    /// Step the owner's faces once with no wait, then write into `waits`, emptied first, what
    /// its next wait is on, and answer its bound (`0`: turn again at once).
    /// [`DrivenTurn::Stopped`] once the owner ended: it held no face for its linger.
    fn turn(&mut self, waits: &mut Vec<DriveHandle>) -> DrivenTurn;
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::sync::atomic::{AtomicBool, Ordering};

    /// An engine that runs its session on a thread of its own: it says nothing of a step.
    struct SelfDriven {
        closed: AtomicBool,
    }

    impl SessionDrive for SelfDriven {
        fn zid(&self) -> [u8; 16] {
            [0; 16]
        }

        fn close(&self) {
            self.closed.store(true, Ordering::SeqCst);
        }

        fn is_closed(&self) -> bool {
            self.closed.load(Ordering::SeqCst)
        }

        fn start_read_task(&self) -> Result<(), ReadTaskStartRefused> {
            Ok(())
        }

        fn stop_read_task(&self) -> Result<(), CalledFromReadTask> {
            Ok(())
        }

        fn read_task_is_running(&self) -> bool {
            true
        }

        fn read(&self, _single: bool) -> Result<(), SessionClosed> {
            Ok(())
        }

        fn send_keep_alive(&self) -> Result<(), SessionClosed> {
            Ok(())
        }

        fn spin_once(&self) -> bool {
            true
        }

        fn as_any(&self) -> &dyn Any {
            self
        }
    }

    /// A step on an engine that steps itself is refused as unsupported, whatever the bound, and as
    /// closed once its session is.
    #[test]
    fn an_engine_that_steps_itself_refuses_the_programs_step() {
        let drive = SelfDriven {
            closed: AtomicBool::new(false),
        };
        assert_eq!(drive.step_once(0), Err(StepRefused::Unsupported));
        assert_eq!(drive.step_once(u32::MAX), Err(StepRefused::Unsupported));
        drive.close();
        assert_eq!(drive.step_once(0), Err(StepRefused::Closed));
    }

    /// An engine that keeps no hold across the program's calls refuses a take and a release alike
    /// as unsupported, and as closed once its session is.
    #[test]
    fn an_engine_with_no_transmit_hold_refuses_it() {
        let drive = SelfDriven {
            closed: AtomicBool::new(false),
        };
        assert_eq!(
            drive.hold_transmit(true, 0),
            Err(TransmitHoldRefused::Unsupported)
        );
        assert_eq!(
            drive.hold_transmit(false, 0),
            Err(TransmitHoldRefused::Unsupported)
        );
        drive.close();
        assert_eq!(
            drive.hold_transmit(true, 10),
            Err(TransmitHoldRefused::Closed)
        );
    }

    /// A closed session read by a step is the step's closed refusal.
    /// A run keeps the number its engine armed it with, which its turns and its end name it by.
    /// Turned red by a run that answers another number than the one it was made of.
    #[test]
    fn a_driven_run_is_named_by_the_number_it_was_armed_with() {
        assert_eq!(DrivenRun::of(7).get(), 7);
        assert_ne!(DrivenRun::of(7), DrivenRun::of(8));
    }

    #[test]
    fn a_closed_session_is_the_steps_closed_refusal() {
        assert_eq!(StepRefused::from(SessionClosed), StepRefused::Closed);
    }
}
