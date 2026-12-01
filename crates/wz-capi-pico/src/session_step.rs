// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext_session_step`: one step of a session the program runs on its own cycle.
//!
//! A door wz has and zenoh-pico does not, so it is `zext_*`, declared in `zext.h` with the
//! periodic run API. zenoh-pico's multi-threaded arm has no call that steps a session on the
//! program's thread: its read task does that work. A library carries both ways, and the program
//! picks one when it opens the session: with the read task (`z_open_options_t`'s
//! `auto_start_read_task`, true by default), or without it, stepping the session with this door
//! once a cycle. In the step the session reads what its links hold, keeps each lease, dials a lost
//! link again, runs what is due and hands what it read to the callbacks, on the caller's thread.
//! A step is refused while the read task runs, whether the open started it or
//! `zp_start_read_task` did since.

use crate::result::{
    ZResult, ZEXT_ERR_READ_TASK_RUNS, ZEXT_ERR_UNSUPPORTED, Z_ERR_NULL, Z_ERR_SESSION_CLOSED, Z_OK,
};
use crate::session::{session_handle, z_loaned_session_t};
use wz_capi_port::StepRefused;

/// The result code of a step: `Z_OK`, or why the session was not stepped.
pub(crate) fn result_of(stepped: Result<(), StepRefused>) -> ZResult {
    match stepped {
        Ok(()) => Z_OK,
        Err(StepRefused::Closed) => Z_ERR_SESSION_CLOSED,
        Err(StepRefused::ReadTaskRuns) => ZEXT_ERR_READ_TASK_RUNS,
        Err(StepRefused::Unsupported) => ZEXT_ERR_UNSUPPORTED,
    }
}

/// Step `session` once on the calling thread, waiting for input at most `timeout_ms`
/// milliseconds (0: only what is ready now; the session's own wait of a quiet link bounds it as
/// well). `Z_OK` once the step ran, `ZEXT_ERR_READ_TASK_RUNS` while the session's read task
/// runs, `Z_ERR_SESSION_CLOSED` for a closed session, `ZEXT_ERR_UNSUPPORTED` for a session
/// whose engine runs it on a thread of its own, and `Z_ERR_NULL` for a null session. A session has
/// one reader at a time: a step made while another thread's step reads it reads nothing and answers
/// `Z_OK`, having waited for that step for at most `timeout_ms` and the session's wait for input.
///
/// # Safety
/// `session` is a loaned session of this library, or null.
#[no_mangle]
pub unsafe extern "C" fn zext_session_step(
    session: *const z_loaned_session_t,
    timeout_ms: u32,
) -> ZResult {
    crate::ffi::guarded(|| {
        let Some(handle) = session_handle(session) else {
            return Z_ERR_NULL;
        };
        // A session the application drives is stepped on its drive thread alone, and never from
        // inside its own step or a call into its transport.
        #[cfg(not(feature = "engine-tokio"))]
        if let Some(drive_thread) = handle.drive_thread.as_ref() {
            if let Some(code) = drive_thread.refuses_step() {
                return code;
            }
            return result_of(drive_thread.step(|| handle.drive.step_once(timeout_ms)));
        }
        result_of(handle.drive.step_once(timeout_ms))
    })
}

/// What a step of a session the program runs on its own cycle did and left
/// (`zext_session_step_report`).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct zext_session_step_report_t {
    /// How long the session can go unstepped, in milliseconds of its clock (its time base's when
    /// the config named one): 0 with input held for the next step, `UINT32_MAX` with nothing due.
    pub next_due_ms: u32,
    /// Datagrams the session did not send since the last report, made on a thread other than the
    /// drive thread of a session the application drives.
    pub sends_not_made: u32,
    /// Writes (puts, deletes, gets) refused since the last report for want of a link up, in a
    /// session the application drives.
    pub writes_not_sent: u32,
    /// How many of the session's links are up after the step: an application-driven open is done
    /// once this is above 0.
    pub faces_up: u16,
}

/// [`zext_session_step`], and what the step did and left written to `report`: when the session
/// is next due, so the program can sleep until then, how many links are up, and what was not sent.
/// The answers are `zext_session_step`'s, and `Z_ERR_NULL` for a NULL report as well; `report`
/// is written only with `Z_OK`.
///
/// # Safety
/// `session` is a loaned session of this library, or null; `report` is writable, or null.
#[no_mangle]
pub unsafe extern "C" fn zext_session_step_report(
    session: *const z_loaned_session_t,
    timeout_ms: u32,
    report: *mut zext_session_step_report_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        let Some(handle) = session_handle(session) else {
            return Z_ERR_NULL;
        };
        if report.is_null() {
            return Z_ERR_NULL;
        }
        #[cfg(feature = "engine-tokio")]
        {
            let _ = timeout_ms;
            result_of(Err(if handle.is_closed() {
                StepRefused::Closed
            } else {
                StepRefused::Unsupported
            }))
        }
        #[cfg(not(feature = "engine-tokio"))]
        {
            let engine = crate::session::engine_held(handle);
            let step = || engine.step_reported(timeout_ms);
            let (stepped, sends_not_made) = match handle.drive_thread.as_ref() {
                Some(drive_thread) => {
                    if let Some(code) = drive_thread.refuses_step() {
                        return code;
                    }
                    (drive_thread.step(step), drive_thread.take_sends_not_made())
                }
                None => (step(), 0),
            };
            match stepped {
                Ok(done) => {
                    *report = zext_session_step_report_t {
                        next_due_ms: done.next_due_ms,
                        sends_not_made,
                        writes_not_sent: done.writes_not_sent,
                        faces_up: u16::try_from(done.faces_up).unwrap_or(u16::MAX),
                    };
                    Z_OK
                }
                Err(refused) => result_of(Err(refused)),
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A null session or a null report is refused before anything is stepped, the report left as
    /// it was. Turned red by a report written for a refused step.
    #[test]
    fn a_null_session_or_report_is_refused() {
        let mut report = zext_session_step_report_t {
            next_due_ms: 7,
            ..Default::default()
        };
        // SAFETY: null is the case the door handles itself, and the report is this frame's.
        unsafe {
            assert_eq!(
                zext_session_step_report(core::ptr::null(), 0, &mut report),
                Z_ERR_NULL
            );
        }
        assert_eq!(report.next_due_ms, 7, "nothing written");
    }

    /// A null session is refused before anything is read.
    #[test]
    fn a_null_session_is_refused() {
        // SAFETY: null is the case the door handles itself.
        assert_eq!(
            unsafe { zext_session_step(core::ptr::null(), 0) },
            Z_ERR_NULL
        );
    }

    /// Each answer of an engine has its own code.
    #[test]
    fn each_answer_of_the_engine_has_its_code() {
        assert_eq!(result_of(Ok(())), Z_OK);
        assert_eq!(result_of(Err(StepRefused::Closed)), Z_ERR_SESSION_CLOSED);
        assert_eq!(
            result_of(Err(StepRefused::ReadTaskRuns)),
            ZEXT_ERR_READ_TASK_RUNS
        );
        assert_eq!(
            result_of(Err(StepRefused::Unsupported)),
            ZEXT_ERR_UNSUPPORTED
        );
    }
}
