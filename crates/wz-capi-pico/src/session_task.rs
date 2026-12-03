// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The tasks of a session, run on threads the program makes (`zext.h`, the session task doors).
//!
//! In the multi-threaded arm the library makes the thread its read task runs on
//! (`zp_start_read_task`). A program that places its threads itself (its own stack, priority,
//! affinity, a task of its RTOS) runs the task on one of them instead: it arms the task
//! (`zext_session_task_arm`) before it makes the thread, and on that thread runs it
//! (`zext_session_task_run`) until the task is told to stop (`zp_stop_read_task`, `z_close`, the
//! session's drop), which waits for the run to return, as it joins the library's own thread. A
//! program that could not make its thread withdraws the arm (`zext_session_task_cancel`). When
//! the run has returned the library holds nothing of the thread.
//!
//! The cooperative engine runs one task per session, its read task, which reads every link of the
//! session, keeps each lease, dials a lost link again and runs what is due; a session the
//! application drives runs none. The doors count the tasks and name each, so an engine with more
//! roles adds rows and not doors.

use core::ffi::c_char;

use crate::result::{ZResult, ZEXT_ERR_UNSUPPORTED, Z_EINVAL, Z_ERR_NULL, Z_OK};
#[cfg(not(feature = "engine-tokio"))]
use crate::result::{ZEXT_ERR_APP_DRIVEN, ZEXT_ERR_READ_TASK_RUNS, Z_ERR_SESSION_CLOSED};
use crate::session::{session_handle, z_loaned_session_t, PicoSessionHandle};
#[cfg(not(feature = "engine-tokio"))]
use wz_capi_coop::ProgramTaskRefused;

/// The name of the read task, the one task of a session of the cooperative engine.
const READ_TASK: &core::ffi::CStr = c"read";

/// How many tasks `handle`'s session runs: its read task, or none for a session the application
/// drives; `None` on the tokio engine, whose session runs on a thread of its own.
fn task_count(handle: &PicoSessionHandle) -> Option<usize> {
    #[cfg(feature = "engine-tokio")]
    {
        let _ = handle;
        None
    }
    #[cfg(not(feature = "engine-tokio"))]
    Some(usize::from(handle.drive_thread.is_none()))
}

/// The session's task `index`: `Ok` for one it runs, else the code its door answers.
fn task_of(handle: &PicoSessionHandle, index: usize) -> Result<(), ZResult> {
    match task_count(handle) {
        None => Err(ZEXT_ERR_UNSUPPORTED),
        Some(count) if index < count => Ok(()),
        Some(_) => Err(Z_EINVAL),
    }
}

/// How many tasks `session` runs, in `out`: 1 on the cooperative engine (its read task), 0 for a
/// session the application drives. `Z_OK`; `Z_ERR_NULL` for a NULL argument;
/// `ZEXT_ERR_UNSUPPORTED` on the tokio engine, `out` left as it was.
///
/// # Safety
/// `session` is a loaned session of this library, or null; `out` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_session_get_task_count(
    session: *const z_loaned_session_t,
    out: *mut usize,
) -> ZResult {
    crate::ffi::guarded(|| {
        let Some(handle) = session_handle(session) else {
            return Z_ERR_NULL;
        };
        if out.is_null() {
            return Z_ERR_NULL;
        }
        match task_count(handle) {
            Some(count) => {
                // SAFETY: the caller's: `out` is writable.
                unsafe { out.write(count) };
                Z_OK
            }
            None => ZEXT_ERR_UNSUPPORTED,
        }
    })
}

/// The name of `session`'s task `index`, a static string of the library, in `out`: `"read"`.
/// `Z_OK`; `Z_ERR_NULL` for a NULL argument; `Z_EINVAL` for an index past the count;
/// `ZEXT_ERR_UNSUPPORTED` on the tokio engine; `out` is written only with `Z_OK`.
///
/// # Safety
/// `session` is a loaned session of this library, or null; `out` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_session_get_task_name(
    session: *const z_loaned_session_t,
    index: usize,
    out: *mut *const c_char,
) -> ZResult {
    crate::ffi::guarded(|| {
        let Some(handle) = session_handle(session) else {
            return Z_ERR_NULL;
        };
        if out.is_null() {
            return Z_ERR_NULL;
        }
        if let Err(code) = task_of(handle, index) {
            return code;
        }
        // SAFETY: the caller's: `out` is writable.
        unsafe { out.write(READ_TASK.as_ptr()) };
        Z_OK
    })
}

/// Arm `session`'s task `index` for a thread the program makes, before it makes it: from here
/// `zp_stop_read_task` and `z_close` wait for its run to return (`zext_session_task_run`), or
/// for the arm to be withdrawn (`zext_session_task_cancel`). `Z_OK`; `Z_ERR_NULL` for a NULL
/// session; `ZEXT_ERR_APP_DRIVEN` for a session the application drives, which runs no task;
/// `Z_EINVAL` for an index past the count; `ZEXT_ERR_READ_TASK_RUNS` while the library's read
/// task runs or the task is armed already; `Z_ERR_SESSION_CLOSED` for a closed session;
/// `ZEXT_ERR_UNSUPPORTED` on the tokio engine.
///
/// # Safety
/// `session` is a loaned session of this library, or null.
#[no_mangle]
pub unsafe extern "C" fn zext_session_task_arm(
    session: *const z_loaned_session_t,
    index: usize,
) -> ZResult {
    crate::ffi::guarded(|| {
        let Some(handle) = session_handle(session) else {
            return Z_ERR_NULL;
        };
        #[cfg(not(feature = "engine-tokio"))]
        if handle.drive_thread.is_some() {
            return ZEXT_ERR_APP_DRIVEN;
        }
        if let Err(code) = task_of(handle, index) {
            return code;
        }
        #[cfg(feature = "engine-tokio")]
        {
            ZEXT_ERR_UNSUPPORTED
        }
        #[cfg(not(feature = "engine-tokio"))]
        match handle.drive.arm_program_read_task() {
            Ok(()) => Z_OK,
            Err(ProgramTaskRefused::Closed) => Z_ERR_SESSION_CLOSED,
            Err(_) => ZEXT_ERR_READ_TASK_RUNS,
        }
    })
}

/// Run `session`'s armed task `index` on the calling thread until it is told to stop
/// (`zp_stop_read_task`, `z_close`, the session's drop) or the session ends. `Z_OK` once the
/// run ended, also for a task stopped before its run began, which runs nothing; `Z_ERR_NULL` for
/// a NULL session; `Z_EINVAL` for an index past the count, a task not armed, or one whose run
/// began already; `Z_ERR_SESSION_CLOSED` for a session closed before the run began;
/// `ZEXT_ERR_UNSUPPORTED` on the tokio engine. The library holds nothing of the thread once this
/// returns.
///
/// # Safety
/// `session` is a loaned session of this library, or null, which stays loaned until this returns.
#[no_mangle]
pub unsafe extern "C" fn zext_session_task_run(
    session: *const z_loaned_session_t,
    index: usize,
) -> ZResult {
    crate::ffi::guarded(|| {
        let Some(handle) = session_handle(session) else {
            return Z_ERR_NULL;
        };
        if let Err(code) = task_of(handle, index) {
            return code;
        }
        #[cfg(feature = "engine-tokio")]
        {
            ZEXT_ERR_UNSUPPORTED
        }
        #[cfg(not(feature = "engine-tokio"))]
        match handle.drive.run_program_read_task() {
            Ok(()) => Z_OK,
            Err(ProgramTaskRefused::Stopped) if handle.is_closed() => Z_ERR_SESSION_CLOSED,
            Err(ProgramTaskRefused::Stopped) => Z_OK,
            Err(_) => Z_EINVAL,
        }
    })
}

/// Withdraw the arm of `session`'s task `index`, for a program that could not make the task's
/// thread: a stop waiting for it returns. `Z_OK`; `Z_ERR_NULL` for a NULL session; `Z_EINVAL`
/// for an index past the count, a task not armed, or one whose run has begun;
/// `ZEXT_ERR_UNSUPPORTED` on the tokio engine.
///
/// # Safety
/// `session` is a loaned session of this library, or null.
#[no_mangle]
pub unsafe extern "C" fn zext_session_task_cancel(
    session: *const z_loaned_session_t,
    index: usize,
) -> ZResult {
    crate::ffi::guarded(|| {
        let Some(handle) = session_handle(session) else {
            return Z_ERR_NULL;
        };
        if let Err(code) = task_of(handle, index) {
            return code;
        }
        #[cfg(feature = "engine-tokio")]
        {
            ZEXT_ERR_UNSUPPORTED
        }
        #[cfg(not(feature = "engine-tokio"))]
        match handle.drive.cancel_program_read_task() {
            Ok(()) => Z_OK,
            Err(_) => Z_EINVAL,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every door refuses a NULL session before anything is read, and leaves `out` as it was.
    /// Turned red by a door that writes for a refused session.
    #[test]
    fn a_null_session_is_refused() {
        let mut count = 7usize;
        let mut name: *const c_char = core::ptr::null();
        // SAFETY: null is the case each door handles itself; the outs are this frame's.
        unsafe {
            assert_eq!(
                zext_session_get_task_count(core::ptr::null(), &mut count),
                Z_ERR_NULL
            );
            assert_eq!(
                zext_session_get_task_name(core::ptr::null(), 0, &mut name),
                Z_ERR_NULL
            );
            assert_eq!(zext_session_task_arm(core::ptr::null(), 0), Z_ERR_NULL);
            assert_eq!(zext_session_task_run(core::ptr::null(), 0), Z_ERR_NULL);
            assert_eq!(zext_session_task_cancel(core::ptr::null(), 0), Z_ERR_NULL);
        }
        assert_eq!(count, 7);
        assert!(name.is_null());
    }

    /// The read task's name is the static string the header names.
    #[test]
    fn the_read_task_is_named_read() {
        assert_eq!(READ_TASK.to_bytes(), b"read");
    }
}
