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
//! The cooperative engine runs a read task per session, which reads every link of the session,
//! keeps each lease, dials a lost link again and runs what is due, and, in a build with
//! `link-tasks`, after it in the count, the receive task of each path that asks one, named as its
//! path is, which reads the path's links apart from the rest, then, for a session whose
//! `lease-beside-read` policy is on, the session's own lease task, named `lease`, which sends the
//! keep-alives of every link apart from the reads, then the lease task of each path
//! that asks one, named `<path>/lease`, which sends the path's keep-alives apart from its reads,
//! and, in a build with `link-dispatch`, the dispatch task of each path that asks one, named
//! `<path>/dispatch`, which runs the callbacks of what the path's links deliver; a session the
//! application drives runs none. The doors count the tasks and name each, so an engine with more roles adds rows and
//! not doors.

use core::ffi::c_char;

use crate::result::{ZResult, ZEXT_ERR_UNSUPPORTED, Z_EINVAL, Z_ERR_NULL, Z_OK};
use crate::result::{ZEXT_ERR_APP_DRIVEN, ZEXT_ERR_READ_TASK_RUNS, Z_ERR_SESSION_CLOSED};
use crate::session::{session_handle, z_loaned_session_t, PicoSessionHandle};
use wz_capi_coop::ProgramTaskRefused;

/// The name of the read task, the first task of a session of the cooperative engine.
const READ_TASK: &core::ffi::CStr = c"read";

/// A task of a session, by its place in the doors' count.
#[derive(Clone, Copy)]
pub(crate) enum Task {
    /// The read task, the first.
    Read,
    /// The session's task `n` past the read task: a path's, or its own lease task.
    #[cfg(any(feature = "link-tasks", feature = "lease-beside-read"))]
    Path(usize),
}

/// How many tasks `handle`'s session runs: its read task, its paths' and its own lease task, or none
/// for a session the application drives; `None` on the tokio engine, whose session runs on a
/// thread of its own.
fn task_count(handle: &PicoSessionHandle) -> Option<usize> {
    if handle.drive_thread.is_some() {
        return Some(0);
    }
    Some(path_tasks(handle).saturating_add(1))
}

/// How many tasks `handle`'s session runs beside its read task: its paths' and its own lease task.
#[cfg(any(feature = "link-tasks", feature = "lease-beside-read"))]
fn path_tasks(handle: &PicoSessionHandle) -> usize {
    handle.drive.path_task_count()
}

/// How many tasks `handle`'s session runs beside its read task: none in a build that runs none.
#[cfg(not(any(feature = "link-tasks", feature = "lease-beside-read")))]
fn path_tasks(_: &PicoSessionHandle) -> usize {
    0
}

/// The session's task `index`: the task for one it runs, else the code its door answers.
pub(crate) fn task_of(handle: &PicoSessionHandle, index: usize) -> Result<Task, ZResult> {
    match task_count(handle) {
        None => Err(ZEXT_ERR_UNSUPPORTED),
        Some(count) if index >= count => Err(Z_EINVAL),
        Some(_) if index == 0 => Ok(Task::Read),
        #[cfg(any(feature = "link-tasks", feature = "lease-beside-read"))]
        Some(_) => index.checked_sub(1).map(Task::Path).ok_or(Z_EINVAL),
        #[cfg(not(any(feature = "link-tasks", feature = "lease-beside-read")))]
        Some(_) => Err(Z_EINVAL),
    }
}

/// How many tasks `session` runs, in `out`: on the cooperative engine its read task, its own lease
/// task where its `lease-beside-read` policy is on and, in a build with `link-tasks`, each receive,
/// lease and dispatch task of its paths, 0 for a session the application drives. `Z_OK`; `Z_ERR_NULL` for a NULL argument;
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

/// The name of `session`'s task `index`, in `out`: `"read"` for the read task, a static string
/// of the library, `"lease"` for the session's own lease task, and a path's name for its receive
/// task, held by the session until it is dropped. `Z_OK`; `Z_ERR_NULL` for a NULL argument; `Z_EINVAL` for an index past the count;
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
        let name = match task_of(handle, index) {
            Ok(Task::Read) => READ_TASK,
            #[cfg(any(feature = "link-tasks", feature = "lease-beside-read"))]
            Ok(Task::Path(path)) => match handle.drive.path_task_name(path) {
                Some(name) => name,
                None => return Z_EINVAL,
            },
            Err(code) => return code,
        };
        // SAFETY: the caller's: `out` is writable.
        unsafe { out.write(name.as_ptr()) };
        Z_OK
    })
}

/// Arm `session`'s task `index` for a thread the program makes, before it makes it: from here
/// `zp_stop_read_task` and `z_close` wait for its run to return (`zext_session_task_run`), or
/// for the arm to be withdrawn (`zext_session_task_cancel`). `Z_OK`; `Z_ERR_NULL` for a NULL
/// session; `ZEXT_ERR_APP_DRIVEN` for a session the application drives, which runs no task;
/// `Z_EINVAL` for an index past the count; `ZEXT_ERR_READ_TASK_RUNS` while the library's read
/// task runs or the task is armed already; `Z_ERR_SESSION_CLOSED` for a closed session;
/// `ZEXT_ERR_UNSUPPORTED` on the tokio engine. Beside another thread's stop of the library's read
/// task it answers at once, as `zext.h` says.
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
        if handle.drive_thread.is_some() {
            return ZEXT_ERR_APP_DRIVEN;
        }
        let armed = match task_of(handle, index) {
            Ok(Task::Read) => handle.drive.arm_program_read_task(),
            #[cfg(any(feature = "link-tasks", feature = "lease-beside-read"))]
            Ok(Task::Path(path)) => handle.drive.arm_path_task(path),
            Err(code) => return code,
        };
        match armed {
            Ok(()) => Z_OK,
            Err(ProgramTaskRefused::Closed) => {
                crate::session::shut_or(handle.drive.engine_ref(), Z_ERR_SESSION_CLOSED)
            }
            Err(_) => ZEXT_ERR_READ_TASK_RUNS,
        }
    })
}

/// Run `session`'s armed task `index` on the calling thread until it is told to stop
/// (`zp_stop_read_task`, `z_close`, the session's drop) or the session ends. `Z_OK` once the
/// run ended, also for a task stopped before its run began, which runs nothing; `Z_ERR_NULL` for
/// a NULL session; `Z_EINVAL` for an index past the count, a task not armed, or one whose run
/// began already; `ZEXT_ERR_SESSION_NOT_STARTED` for a session `zext_open` left prepared and
/// not started, the task still armed; `Z_ERR_SESSION_CLOSED` for a session closed before the run
/// began; the code `z_open` would have answered for one whose open returned before its links
/// (`link-activation` `at-first-run`) and whose links did not come up, which closes it;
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
        let ran = match task_of(handle, index) {
            Ok(Task::Read) => handle.drive.run_program_read_task(),
            #[cfg(any(feature = "link-tasks", feature = "lease-beside-read"))]
            Ok(Task::Path(path)) => handle.drive.run_path_task(path),
            Err(code) => return code,
        };
        match ran {
            Ok(()) => Z_OK,
            Err(ProgramTaskRefused::Stopped) if handle.drive.is_closed() => {
                handle.closed_code(Z_ERR_SESSION_CLOSED)
            }
            Err(ProgramTaskRefused::Stopped) => Z_OK,
            Err(ProgramTaskRefused::NotStarted) => crate::result::ZEXT_ERR_SESSION_NOT_STARTED,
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
        let withdrawn = match task_of(handle, index) {
            Ok(Task::Read) => handle.drive.cancel_program_read_task(),
            #[cfg(any(feature = "link-tasks", feature = "lease-beside-read"))]
            Ok(Task::Path(path)) => handle.drive.cancel_path_task(path),
            Err(code) => return code,
        };
        match withdrawn {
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
