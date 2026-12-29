// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext_session_step`: one step of a session the program runs on its own cycle, and what it did
//! and left when the program asks for a report.
//!
//! A door wz has and zenoh-pico does not, so it is `zext_*`, declared in `zext.h` with the
//! periodic run API. zenoh-pico's multi-threaded arm has no call that steps a session on the
//! program's thread: its read task does that work. A library carries both ways, and the program
//! picks one when it opens the session: with the read task (`z_open_options_t`'s
//! `auto_start_read_task`, true by default), or without it, stepping the session with this door
//! once a cycle. In the step the session reads what its links hold, keeps each lease, dials a lost
//! link again, runs what is due and hands what it read to the callbacks, on the caller's thread.
//! A reply those callbacks make waits for no room, whatever the `callback-reply-waits` policy says: a
//! peer that stops reading holds up no cycle of the program's.
//! A step is refused while the read task runs, whether the open started it or
//! `zp_start_read_task` did since. The single-threaded arm has no read task: there the step is
//! `zp_spin_once` with a bound on its wait and a report of what it left.

use crate::result::{
    ZResult, ZEXT_ERR_READ_TASK_RUNS, ZEXT_ERR_UNSUPPORTED, Z_ERR_NULL, Z_ERR_SESSION_CLOSED, Z_OK,
};
use crate::session::{session_handle, z_loaned_session_t};
use crate::sized::{Out, SizedOut};
use core::hint::cold_path;
use wz_capi_port::StepRefused;

/// The result code of a step on `engine`: [`result_of`], and `ZEXT_ERR_STEP_REENTERED` for one made
/// inside a call of the session's own transport, which the engine refuses as it does a closed
/// session's.
fn stepped_code(engine: &crate::session::Engine, refused: StepRefused) -> ZResult {
    if engine.is_in_program_call() {
        crate::result::ZEXT_ERR_STEP_REENTERED
    } else {
        result_of(Err(refused))
    }
}

/// The result code of a step: `Z_OK`, or why the session was not stepped.
pub(crate) fn result_of(stepped: Result<(), StepRefused>) -> ZResult {
    match stepped {
        // The other read serves the session, so a program's loop takes its step as made.
        Ok(()) | Err(StepRefused::ReadUnderWay) => Z_OK,
        Err(StepRefused::Closed) => Z_ERR_SESSION_CLOSED,
        Err(StepRefused::ReadTaskRuns) => ZEXT_ERR_READ_TASK_RUNS,
        Err(StepRefused::Unsupported) => ZEXT_ERR_UNSUPPORTED,
    }
}

/// What a step of a session the program runs on its own cycle did and left
/// (`zext_session_step`). Sized by the program (`crate::sized`): a later build appends its
/// fields at the end, and the door writes no further than `struct_size`. 24 bytes on a 64-bit
/// target, 20 on a 32-bit one.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct zext_session_step_report_t {
    /// The bytes of the struct the program was compiled with; the door sets it to the bytes it
    /// wrote.
    pub struct_size: usize,
    /// How long the session can go unstepped, in milliseconds of its clock (its time base's when
    /// the config named one): 0 with input held for the next step, `UINT32_MAX` with nothing due.
    pub next_due_ms: u32,
    /// The datagrams its transport counted lost since the last report
    /// (`AppTransport::count_send_not_made`), in a session the application drives.
    pub sends_not_made: u32,
    /// Writes (puts, deletes, gets) refused since the last report for want of a link up, in a
    /// session the application drives.
    pub writes_not_sent: u32,
    /// How many of the session's links are up after the step: an application-driven open is done
    /// once this is above 0.
    pub faces_up: u16,
    /// Zero. It names the bytes a C compiler would pad the struct with, so a field a later build
    /// appends lies past every byte this build's `struct_size` covers.
    pub reserved: u16,
}

impl Default for zext_session_step_report_t {
    /// Nothing reported, in a struct of this build's size.
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            next_due_ms: 0,
            sends_not_made: 0,
            writes_not_sent: 0,
            faces_up: 0,
            reserved: 0,
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first.
unsafe impl SizedOut for zext_session_step_report_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

/// Step `session` once on the calling thread, waiting for input at most `timeout_ms`
/// milliseconds (0: only what is ready now; the session's own wait of a quiet link bounds it as
/// well), and write what the step did and left to `report` when it is not NULL: when the session
/// is next due, so the program can sleep until then, how many links are up, and what was not sent.
///
/// `Z_OK` once the step ran, `report` then written no further than its `struct_size`;
/// `ZEXT_ERR_READ_TASK_RUNS` while the session's read task runs; `Z_ERR_SESSION_CLOSED` for a
/// closed session, or the code `z_open` would have answered where its open returned before its
/// links (`link-activation` `at-first-run`) and they did not come up; `ZEXT_ERR_STEP_REENTERED`
/// inside a call the session's own transport makes into the program, but for a step of `timeout_ms`
/// 0 with nothing to do on a session the library drives, which does nothing and answers `Z_OK`;
/// `ZEXT_ERR_UNSUPPORTED` for a session whose engine runs it on a thread of its
/// own; `Z_ERR_NULL` for a null session; `Z_EINVAL` for a report whose `struct_size` is short
/// of the struct, the session not stepped then. `report` is written only with `Z_OK`. A session
/// has one reader at a time: a step made while another thread's read or step reads it, or from
/// inside a callback, reads nothing and answers `Z_OK` at once, its report written. Under the
/// `concurrent-reads` policy a step with a `timeout_ms` waits for the other to finish instead.
///
/// `timeout_ms` bounds the step's wait, for input or for the answer to a dial under way. A step
/// with 0 makes no wait and returns at once, a dial under way or not. A step of a session the
/// application drives waits for neither, whatever `timeout_ms` says: the program sleeps between two
/// steps, for the report's `next_due_ms` or until its own input.
///
/// # Safety
/// `session` is a loaned session of this library, or null; `report` is null or a struct of
/// `struct_size` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_session_step(
    session: *const z_loaned_session_t,
    timeout_ms: u32,
    report: *mut zext_session_step_report_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        let out = if report.is_null() {
            None
        } else {
            match Out::of(report) {
                Ok(out) => Some(out),
                Err(code) => {
                    cold_path();
                    return code;
                }
            }
        };
        let Some(handle) = session_handle(session) else {
            cold_path();
            return Z_ERR_NULL;
        };
        match out {
            None => step_unreported(handle, timeout_ms),
            Some(out) => step_reported(handle, timeout_ms, &out),
        }
    })
}

/// One step of `handle`'s session with no report: its answer.
fn step_unreported(handle: &crate::session::PicoSessionHandle, timeout_ms: u32) -> ZResult {
    // A session the application drives is stepped on its drive thread alone, and never from
    // inside its own step or a call into its transport.
    #[cfg(any(feature = "multi-thread", feature = "config-drive"))]
    if let Some(drive_thread) = handle.drive_thread.as_ref() {
        if let Some(code) = drive_thread.refuses_step() {
            return code;
        }
        return answer_of(
            handle,
            drive_thread.step(|| handle.drive.step_once(timeout_ms)),
        );
    }
    answer_of(handle, handle.drive.step_once(timeout_ms))
}

/// One step of `handle`'s session, what it did and left written to `out`, or the code it was refused
/// with, `out` left as it was.
#[inline(always)]
fn step_reported(
    handle: &crate::session::PicoSessionHandle,
    timeout_ms: u32,
    out: &Out<zext_session_step_report_t>,
) -> ZResult {
    // One call of the engine's step, with a drive thread or without: a second would keep the step a
    // body of its own, which this one door calls.
    #[cfg(any(feature = "multi-thread", feature = "config-drive"))]
    let stepping = match handle.drive_thread.as_ref() {
        Some(drive_thread) => {
            if let Some(code) = drive_thread.refuses_step() {
                return code;
            }
            Some((drive_thread, drive_thread.begin_step()))
        }
        None => None,
    };
    #[cfg(any(feature = "multi-thread", feature = "config-drive"))]
    let by = stepping
        .as_ref()
        .and_then(|(drive_thread, _)| drive_thread.thread_word());
    #[cfg(not(any(feature = "multi-thread", feature = "config-drive")))]
    let by = None;
    let stepped = crate::session::engine_held(handle).step_reported_by(timeout_ms, by);
    #[cfg(any(feature = "multi-thread", feature = "config-drive"))]
    let sends_not_made = match stepping {
        Some((drive_thread, step)) => {
            step.end();
            drive_thread.take_sends_not_made()
        }
        None => 0,
    };
    // A build of one thread with no drive door has no drive thread to answer for.
    #[cfg(not(any(feature = "multi-thread", feature = "config-drive")))]
    let sends_not_made = 0;
    match stepped {
        Ok(done) => {
            out.put_in_line(|| zext_session_step_report_t {
                next_due_ms: done.next_due_ms,
                sends_not_made,
                writes_not_sent: done.writes_not_sent,
                faces_up: done.faces_up,
                ..Default::default()
            });
            Z_OK
        }
        Err(refused) => {
            cold_path();
            answer_of(handle, Err(refused))
        }
    }
}

/// [`result_of`] of a step of `handle`'s session, which a session closed because its links did not
/// come up answers with what `z_open` would have (`PicoSessionHandle::closed_code`), and one inside
/// a call of the session's own transport as [`stepped_code`] says.
fn answer_of(
    handle: &crate::session::PicoSessionHandle,
    stepped: Result<(), StepRefused>,
) -> ZResult {
    let Err(refused) = stepped else {
        return Z_OK;
    };
    match stepped_code(handle.drive.engine_ref(), refused) {
        Z_ERR_SESSION_CLOSED => handle.closed_code(Z_ERR_SESSION_CLOSED),
        code => code,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A null session is refused before anything is stepped, the report left as it was, and a
    /// NULL report asks for none. Turned red by a report written for a refused step.
    #[test]
    fn a_null_session_or_report_is_refused() {
        let mut report = zext_session_step_report_t {
            next_due_ms: 7,
            ..Default::default()
        };
        // SAFETY: null is the case the door handles itself, and the report is this frame's.
        unsafe {
            assert_eq!(
                zext_session_step(core::ptr::null(), 0, &mut report),
                Z_ERR_NULL
            );
            assert_eq!(
                zext_session_step(core::ptr::null(), 0, core::ptr::null_mut()),
                Z_ERR_NULL
            );
        }
        assert_eq!(report.next_due_ms, 7, "nothing written");
        assert_eq!(
            report.struct_size,
            core::mem::size_of::<zext_session_step_report_t>()
        );
    }

    /// A report a byte short of its struct is refused untouched, before the session is read.
    /// Turned red by a door that reads the session, or writes the report, before its size.
    #[test]
    fn a_report_short_of_its_struct_is_refused_untouched() {
        crate::sized::a_short_struct_is_refused_untouched::<zext_session_step_report_t, _>(
            |report| {
                // SAFETY: `report` is a live struct of this build's size; no session is named.
                unsafe { zext_session_step(core::ptr::null(), 0, report) }
            },
            crate::result::Z_EINVAL,
        );
    }

    /// The report is sized by its first field and has no byte a C compiler pads, so a field a
    /// later build appends lies past this build's `struct_size`. Turned red by a field put before
    /// `struct_size`, or a struct whose last field leaves tail padding.
    #[test]
    fn the_report_has_the_layout_the_header_declares() {
        use core::mem::{offset_of, size_of};
        let word = size_of::<usize>();
        assert_eq!(offset_of!(zext_session_step_report_t, struct_size), 0);
        assert_eq!(offset_of!(zext_session_step_report_t, next_due_ms), word);
        assert_eq!(
            offset_of!(zext_session_step_report_t, sends_not_made),
            word + 4
        );
        assert_eq!(
            offset_of!(zext_session_step_report_t, writes_not_sent),
            word + 8
        );
        assert_eq!(offset_of!(zext_session_step_report_t, faces_up), word + 12);
        assert_eq!(offset_of!(zext_session_step_report_t, reserved), word + 14);
        assert_eq!(size_of::<zext_session_step_report_t>(), word + 16);
        assert_eq!(
            <zext_session_step_report_t as SizedOut>::BASE,
            size_of::<zext_session_step_report_t>()
        );
    }

    /// A null session is refused before anything is read, with or without a report.
    #[test]
    fn a_null_session_is_refused() {
        // SAFETY: null is the case the door handles itself.
        assert_eq!(
            unsafe { zext_session_step(core::ptr::null(), 0, core::ptr::null_mut()) },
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
        assert_eq!(result_of(Err(StepRefused::ReadUnderWay)), Z_OK);
        assert_eq!(
            result_of(Err(StepRefused::Unsupported)),
            ZEXT_ERR_UNSUPPORTED
        );
    }
}
