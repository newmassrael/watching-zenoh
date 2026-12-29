// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `wz_capi_c_session_step`: one step of a session the program runs on its own cycle, and what it
//! did and left when the program asks for a report.
//!
//! A door wz has and zenoh-c has not, declared in `wz_capi_c.h` beside `wz_capi_c_config_drive`;
//! the pico ABI's `zext_session_step` is the same step under that ABI's names. zenoh-c has no call
//! that steps a session on the program's thread: its runtime does that work. A session the
//! application drives (`wz_capi_c_config_drive`) has no read task, and the program steps it with
//! this door once a cycle on its drive thread: in the step the session reads what its links hold,
//! keeps each lease, dials a lost link again, runs what is due and hands what it read to the
//! callbacks, on the caller's thread. A step of a session the library drives is refused while its
//! read task runs.

use wz_capi_port::StepRefused;

use crate::abi::z_loaned_session_t;
use crate::result::{
    ZResult, WZ_CAPI_C_E_READ_TASK_RUNS, WZ_CAPI_C_E_UNSUPPORTED, Z_ENULL, Z_ESESSION_CLOSED, Z_OK,
};
use crate::sized::{Out, SizedOut};

/// What a step did and left, as the session's handle answers it.
pub(crate) struct Stepped {
    pub(crate) next_due_ms: u32,
    pub(crate) faces_up: u16,
    pub(crate) writes_not_sent: u32,
    pub(crate) sends_not_made: u32,
}

/// The result code of a step: `Z_OK`, or why the session was not stepped.
pub(crate) fn result_of(stepped: Result<(), StepRefused>) -> ZResult {
    match stepped {
        // The other read serves the session, so a program's loop takes its step as made.
        Ok(()) | Err(StepRefused::ReadUnderWay) => Z_OK,
        Err(StepRefused::Closed) => Z_ESESSION_CLOSED,
        Err(StepRefused::ReadTaskRuns) => WZ_CAPI_C_E_READ_TASK_RUNS,
        Err(StepRefused::Unsupported) => WZ_CAPI_C_E_UNSUPPORTED,
    }
}

/// What a step of a session the program runs on its own cycle did and left
/// (`wz_capi_c_session_step`). Sized by the program (`crate::sized`): a later build appends its
/// fields at the end, and the door writes no further than `struct_size`. 24 bytes on a 64-bit
/// target, 20 on a 32-bit one.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct wz_capi_c_session_step_report_t {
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

impl Default for wz_capi_c_session_step_report_t {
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
unsafe impl SizedOut for wz_capi_c_session_step_report_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

/// Step `session` once on the calling thread, waiting for input at most `timeout_ms`
/// milliseconds (0: only what is ready now; the session's own wait of a quiet link bounds it as
/// well), and write what the step did and left to `report` when it is not NULL: when the session
/// is next due, so the program can sleep until then, how many links are up, and what was not sent.
///
/// `Z_OK` once the step ran, `report` then written no further than its `struct_size`;
/// `WZ_CAPI_C_E_READ_TASK_RUNS` while the session's read task runs; `WZ_CAPI_C_E_NOT_DRIVE_THREAD`
/// off the drive thread of a session the application drives; `WZ_CAPI_C_E_STEP_REENTERED` from
/// inside a step or a call into the program's transport; `Z_ESESSION_CLOSED` for a closed session;
/// `Z_ENULL` for a null session; `Z_EINVAL` for a report whose `struct_size` is short of the
/// struct, the session not stepped then. `report` is written only with `Z_OK`. A step made while
/// another thread's step reads the session, or from inside a callback, reads nothing and answers
/// `Z_OK` at once, its report written.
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
pub unsafe extern "C" fn wz_capi_c_session_step(
    session: *const z_loaned_session_t,
    timeout_ms: u32,
    report: *mut wz_capi_c_session_step_report_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        let out = if report.is_null() {
            None
        } else {
            // SAFETY: the caller's contract.
            match unsafe { Out::of(report) } {
                Ok(out) => Some(out),
                Err(code) => return code,
            }
        };
        // SAFETY: as above.
        let Some(handle) = (unsafe { crate::session::session_handle(session) }) else {
            return Z_ENULL;
        };
        match handle.step(timeout_ms) {
            Ok(done) => {
                if let Some(out) = out {
                    out.put(&wz_capi_c_session_step_report_t {
                        next_due_ms: done.next_due_ms,
                        sends_not_made: done.sends_not_made,
                        writes_not_sent: done.writes_not_sent,
                        faces_up: done.faces_up,
                        ..Default::default()
                    });
                }
                Z_OK
            }
            Err(code) => code,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A null session is refused before anything is stepped, the report left as it was, and a
    /// NULL report asks for none. Turned red by a report written for a refused step.
    #[test]
    fn a_null_session_or_report_is_refused() {
        let mut report = wz_capi_c_session_step_report_t {
            next_due_ms: 7,
            ..Default::default()
        };
        // SAFETY: null is the case the door handles itself, and the report is this frame's.
        unsafe {
            assert_eq!(
                wz_capi_c_session_step(core::ptr::null(), 0, &mut report),
                Z_ENULL
            );
            assert_eq!(
                wz_capi_c_session_step(core::ptr::null(), 0, core::ptr::null_mut()),
                Z_ENULL
            );
        }
        assert_eq!(report.next_due_ms, 7, "nothing written");
        assert_eq!(
            report.struct_size,
            core::mem::size_of::<wz_capi_c_session_step_report_t>()
        );
    }

    /// A report a byte short of its struct is refused untouched, before the session is read.
    /// Turned red by a door that reads the session, or writes the report, before its size.
    #[test]
    fn a_report_short_of_its_struct_is_refused_untouched() {
        let base = core::mem::size_of::<wz_capi_c_session_step_report_t>();
        let mut report = wz_capi_c_session_step_report_t {
            struct_size: base - 1,
            next_due_ms: 7,
            ..Default::default()
        };
        // SAFETY: `report` is a live struct of this build's size; no session is named.
        let code = unsafe { wz_capi_c_session_step(core::ptr::null(), 0, &mut report) };
        assert_eq!(code, crate::result::Z_EINVAL);
        assert_eq!((report.struct_size, report.next_due_ms), (base - 1, 7));
    }

    /// The report is sized by its first field and has no byte a C compiler pads, so a field a
    /// later build appends lies past this build's `struct_size`. Turned red by a field put before
    /// `struct_size`, or a struct whose last field leaves tail padding.
    #[test]
    fn the_report_has_the_layout_the_header_declares() {
        use core::mem::{offset_of, size_of};
        let word = size_of::<usize>();
        assert_eq!(offset_of!(wz_capi_c_session_step_report_t, struct_size), 0);
        assert_eq!(
            offset_of!(wz_capi_c_session_step_report_t, next_due_ms),
            word
        );
        assert_eq!(
            offset_of!(wz_capi_c_session_step_report_t, sends_not_made),
            word + 4
        );
        assert_eq!(
            offset_of!(wz_capi_c_session_step_report_t, writes_not_sent),
            word + 8
        );
        assert_eq!(
            offset_of!(wz_capi_c_session_step_report_t, faces_up),
            word + 12
        );
        assert_eq!(
            offset_of!(wz_capi_c_session_step_report_t, reserved),
            word + 14
        );
        assert_eq!(size_of::<wz_capi_c_session_step_report_t>(), word + 16);
    }

    /// Each answer of the engine has its own code.
    #[test]
    fn each_answer_of_the_engine_has_its_code() {
        assert_eq!(result_of(Ok(())), Z_OK);
        assert_eq!(result_of(Err(StepRefused::Closed)), Z_ESESSION_CLOSED);
        assert_eq!(
            result_of(Err(StepRefused::ReadTaskRuns)),
            WZ_CAPI_C_E_READ_TASK_RUNS
        );
        assert_eq!(result_of(Err(StepRefused::ReadUnderWay)), Z_OK);
        assert_eq!(
            result_of(Err(StepRefused::Unsupported)),
            WZ_CAPI_C_E_UNSUPPORTED
        );
    }
}
