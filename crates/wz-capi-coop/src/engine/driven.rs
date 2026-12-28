// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The read a driver of the program's executor makes, turn by turn, in place of a read task of
//! the engine's (`driven-reader`, docs/design/tokio-engine-exit.md section 2.3, form C).
//!
//! A turn is the step a program's own cycle makes with no wait ([`SessionDrive::step_once`] with
//! no bound), followed by the wait the read would make next, gathered as the read gathers it and
//! handed to the driver rather than made: the driver waits on those handles with its executor's
//! own readiness, and turns again. It holds no rule of the protocol.
//!
//! The driven read is the session's read task for every other door: it is armed in the place a
//! read task of the program's thread is armed in ([`ReadTask::Driven`]), so a program's step
//! beside it is refused as one beside a read task is, and a stop or a close waits for the driver
//! to end the run, as it joins the library's thread. A stop or a close made from a callback of a
//! turn, on the turn's thread, waits for nothing, as one from the read task's own thread does.

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::task::Waker;

use wz_capi_port::{
    DriveHandle, DrivenRun, DrivenSession, DrivenTurn, EngineCallbacks, SessionClosed,
};
use wz_runtime_coop::session_drive::{LinkWait, LinkWaits, SessionWake, WaitOn};
use wz_runtime_coop::ClockSource;

use super::{lock, os, CoopLinks, EngineHold, ProgramTaskRefused, ReadTask, Session};

/// What a driver waits on for one entry of the read's wait: a socket or the session's wake by the
/// stack's number for it, and anything else as no handle the host's readiness names. A socket
/// waited on for its room alone is named as such.
fn handle_of(wait: LinkWait) -> DriveHandle {
    match wait.on {
        WaitOn::Socket(handle) if !wait.input => DriveHandle::Room { handle },
        WaitOn::Socket(handle) => DriveHandle::Socket {
            handle,
            room: wait.room,
        },
        WaitOn::Wake(handle) => DriveHandle::Wake { handle },
        WaitOn::AppLink(_) | WaitOn::Event(_) => DriveHandle::Unnamed,
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// Arm the session's read for a driver of the program's executor: from here the driver's
    /// turns ([`Self::driven_turn`]) read the session, a program's step beside them is refused,
    /// and a stop or a close waits until the driver ends the run ([`Self::end_driven_reader`]).
    /// [`ProgramTaskRefused::TaskRuns`] while a read task serves the session already, the
    /// library's, one of the program's thread or a driven one; [`ProgramTaskRefused::Closed`] for a
    /// closed session.
    pub fn arm_driven_reader(&self) -> Result<DrivenRun, ProgramTaskRefused> {
        self.arm_driven(false)
    }

    /// Arm the session's read for a driver the library runs on the program's executor, as
    /// [`Self::arm_driven_reader`] does, with the session's faces going to the process's owners as
    /// each link is up (`owners`), as the library's read task gives them: the driver's turns are
    /// the seat, which serves the ports and the session's own entry, and the owners turn the faces,
    /// so the callbacks of two faces run at once. Where a driver turns the owners too
    /// (`crate::drive_read_team`) the whole read is the executor's; a build or a stack whose read
    /// has no owners arms the read alone.
    pub fn arm_driven_team(&self) -> Result<DrivenRun, ProgramTaskRefused> {
        self.arm_driven(true)
    }

    /// Arm the driven read, its faces given to the process's owners where `team`.
    fn arm_driven(&self, team: bool) -> Result<DrivenRun, ProgramTaskRefused> {
        if Session::is_closed(self) {
            return Err(ProgramTaskRefused::Closed);
        }
        let mut reader = lock(&self.reader);
        // Read under the reader's lock, which a close that waits for the session's threads ends
        // the run under.
        #[cfg(feature = "held-close")]
        if self.close_held() {
            return Err(ProgramTaskRefused::Closed);
        }
        if reader.is_some() {
            return Err(ProgramTaskRefused::TaskRuns);
        }
        // A stop that gave up at its deadline left threads of the run it ended running.
        #[cfg(feature = "task-deadlines")]
        if self.stop_under_way() {
            return Err(ProgramTaskRefused::TaskRuns);
        }
        // Read under the reader's lock, which every stop moves the run under too.
        let run = self.begin_run();
        // The pool's owners have none of what the program stated of the read task's threads: a
        // session that stated some leaves its faces to the driver's thread, the program's to place.
        #[cfg(all(wz_owners, feature = "task-attributes"))]
        let team = team && lock(&self.read_attributes).is_host();
        // A host that gives no owner at this start leaves the faces with the seat, the driven
        // read reading them alone.
        #[cfg(wz_owners)]
        let pooled = team && self.makes_owner_sets() && self.open_owners();
        #[cfg(not(wz_owners))]
        let _ = team;
        *reader = Some(ReadTask::Driven {
            run,
            on: None,
            reads_out_from_us: None,
            #[cfg(wz_owners)]
            pooled,
        });
        Ok(DrivenRun::of(run))
    }

    /// One turn of the driven read `run` ([`DrivenSession::turn`]): the session stepped once with
    /// no wait, then the handles its read would wait on next written into `waits`, emptied first,
    /// and the bound of that wait, at most `most_ms`. [`DrivenTurn::Stopped`] for a run that is
    /// not armed or that a stop or a close ended, before the turn or during it. A session closed
    /// from inside a call of its own, whose close ended no run, or by the end of its links is
    /// turned on until its links are let go of ([`Session::driven_close`]): the turns read each
    /// peer to its end, and none waits for one on the driver's thread.
    pub fn driven_turn(
        &self,
        run: DrivenRun,
        most_ms: u32,
        waits: &mut Vec<DriveHandle>,
    ) -> DrivenTurn {
        waits.clear();
        if !self.driven_on(run, Some(os::current())) {
            return DrivenTurn::Stopped;
        }
        let turned = self.driven_step(most_ms, waits).or_else(|closed| {
            waits.clear();
            self.driven_close_turn(run, most_ms, waits).ok_or(closed)
        });
        let armed = self.driven_on(run, None);
        match turned {
            Ok(ms) if armed && self.run_now() == run.get() => DrivenTurn::Wait { ms },
            _ => {
                waits.clear();
                DrivenTurn::Stopped
            }
        }
    }

    /// The driver ends `run` ([`DrivenSession::end`]): the session has no read task from here,
    /// and a stop or a close waiting for the run returns. A run that is not the one armed is
    /// nothing.
    pub fn end_driven_reader(&self, run: DrivenRun) {
        let mut reader = lock(&self.reader);
        if matches!(
            reader.as_ref(),
            Some(ReadTask::Driven { run: armed, .. }) if *armed == run.get()
        ) {
            *reader = None;
            self.run_ended(run.get());
        }
        self.reader_ended.notify_all();
    }

    /// Whether a driven read is armed: a read of the program's beside it reads nothing
    /// ([`Session::read`]).
    pub(super) fn driven_read_armed(&self) -> bool {
        matches!(lock(&self.reader).as_ref(), Some(ReadTask::Driven { .. }))
    }

    /// Mark the thread a turn of `run` runs on (`Some`), or that none runs (`None`): whether
    /// `run` is the driven read armed now, the run a stop has moved past or not.
    fn driven_on(&self, run: DrivenRun, on: Option<os::ThreadId>) -> bool {
        let mut reader = lock(&self.reader);
        match reader.as_mut() {
            Some(ReadTask::Driven {
                run: armed,
                on: turning,
                ..
            }) if *armed == run.get() => {
                *turning = on;
                // A turn begins only in the run current now; one ends whatever the run.
                on.is_none() || self.run_now() == run.get()
            }
            _ => false,
        }
    }

    /// The turn of a session that is closed ([`Session::driven_close`]), on the session's clock from
    /// the first of them: the bound of the wait after it, `None` once its links are let go of, or
    /// where the run is over, whose stop lets them go.
    fn driven_close_turn(
        &self,
        run: DrivenRun,
        most_ms: u32,
        waits: &mut Vec<DriveHandle>,
    ) -> Option<u32> {
        if self.run_now() != run.get() {
            return None;
        }
        let now_us = self.lock_called().0.engine.clock.now_us();
        let from_us = match lock(&self.reader).as_mut() {
            Some(ReadTask::Driven {
                reads_out_from_us, ..
            }) => *reads_out_from_us.get_or_insert(now_us),
            _ => return None,
        };
        let left_us = self.driven_close(now_us.saturating_sub(from_us), &mut |wait| {
            waits.push(handle_of(wait));
        })?;
        Some(wz_runtime_coop::session_drive::wait_ms(left_us).min(most_ms))
    }

    /// The step of a turn and the gather of the wait after it: the session's wake made quiet, so
    /// a wake the driver found ready, which a step of no wait may not look at, does not end the
    /// driver's next wait at once again; the read with no wait, as a program's step; then the wait the read would make next, with the session's wake among its
    /// handles whatever the links' wait named, so a stop, a close or a due the bookkeeping lowered
    /// ends the driver's wait as it ends a read task's.
    fn driven_step(
        &self,
        most_ms: u32,
        waits: &mut Vec<DriveHandle>,
    ) -> Result<u32, SessionClosed> {
        let wake = self
            .live()
            .and_then(|core| core.0.engine.wake.as_ref().map(SessionWake::on))
            .map(LinkWait::input);
        if let Some(wake) = wake {
            self.rooms.waits().wait(&[wake], 0);
        }
        #[cfg(not(any(feature = "listen", feature = "group")))]
        self.ask_dial_at_step();
        super::direct::took_nothing(self.read_direct(
            0,
            &mut super::direct::StepRead::default(),
            None,
        ))?;
        let ms = self.driven_waits(super::step_bound_us(most_ms), |wait| {
            waits.push(handle_of(wait));
        })?;
        if let Some(wake) = wake.map(handle_of) {
            if ms > 0 && !waits.contains(&wake) {
                waits.push(wake);
            }
        }
        Ok(ms)
    }
}

impl<L, C, Abi> DrivenSession for EngineHold<Session<L, C, Abi>>
where
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks + 'static,
    EngineHold<Session<L, C, Abi>>: Send + Sync,
{
    fn turn(&self, run: DrivenRun, most_ms: u32, waits: &mut Vec<DriveHandle>) -> DrivenTurn {
        let engine: &Session<L, C, Abi> = self;
        engine.driven_turn(run, most_ms, waits)
    }

    fn lease_turn(&self) -> Option<u64> {
        #[cfg(feature = "lease-beside-read")]
        {
            let engine: &Session<L, C, Abi> = self;
            engine.lease_turn().ok().map(|turn| turn.next_in_us)
        }
        #[cfg(not(feature = "lease-beside-read"))]
        {
            None
        }
    }

    // A build whose keep-alives are the read's has no window a driver writes: each message leaves
    // as it is sent, and the gets end in the read's turns.
    fn pace_batches(&self, wake: Arc<dyn Fn() + Send + Sync>) -> Option<u64> {
        #[cfg(feature = "lease-beside-read")]
        {
            let engine: &Session<L, C, Abi> = self;
            engine.pace_batches(wake).ok().flatten()
        }
        #[cfg(not(feature = "lease-beside-read"))]
        {
            let _ = wake;
            None
        }
    }

    fn batch_turn(&self) -> bool {
        #[cfg(feature = "lease-beside-read")]
        {
            let engine: &Session<L, C, Abi> = self;
            engine.batch_turn().is_ok()
        }
        #[cfg(not(feature = "lease-beside-read"))]
        {
            false
        }
    }

    fn end_paced_batches(&self) {
        #[cfg(feature = "lease-beside-read")]
        {
            let engine: &Session<L, C, Abi> = self;
            let _ = engine.end_paced_batches();
        }
    }

    fn watch_lease(&self, lease: Waker) {
        #[cfg(feature = "lease-beside-read")]
        {
            let engine: &Session<L, C, Abi> = self;
            engine.watch_lease(lease);
        }
        #[cfg(not(feature = "lease-beside-read"))]
        let _ = lease;
    }

    fn end(&self, run: DrivenRun) {
        let engine: &Session<L, C, Abi> = self;
        engine.end_driven_reader(run);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A socket and the session's wake are named by the stack's number for them, room asked of a
    /// socket kept, and a socket waited on for room alone named so; a link of the program's
    /// transport and a Windows event are no handle a readiness interface names. Turned red by a
    /// wait named by the wrong number or kind, a room dropped, an input asked of a socket waited
    /// on for room alone, or a handle named that the host's readiness cannot wait on.
    #[test]
    fn a_wait_is_named_to_the_driver_by_the_hosts_number_or_not_at_all() {
        assert_eq!(
            handle_of(LinkWait::input_or_room(WaitOn::Socket(5))),
            DriveHandle::Socket {
                handle: 5,
                room: true
            }
        );
        assert_eq!(
            handle_of(LinkWait::room(WaitOn::Socket(6))),
            DriveHandle::Room { handle: 6 }
        );
        assert_eq!(
            handle_of(LinkWait::input(WaitOn::Wake(4))),
            DriveHandle::Wake { handle: 4 }
        );
        assert_eq!(
            handle_of(LinkWait::input(WaitOn::AppLink(9))),
            DriveHandle::Unnamed
        );
        assert_eq!(
            handle_of(LinkWait::input(WaitOn::Event(3))),
            DriveHandle::Unnamed
        );
    }
}
