// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Where a session is in its life, read with no callback (`zext_session_get_state`): prepared,
//! starting, open, closing or closed, and whether it still owes its program a get's end or a
//! query's Final. Upstream reads only whether a session is closed (`z_session_is_closed`,
//! `vendor/zenoh-pico/src/api/api.c` @ `bool z_session_is_closed(const z_loaned_session_t *zs)`);
//! the phases before the open are those of a session `zext_open` left prepared, and the closing
//! one is that of a close that waits for a callback, or that `zext_close` stopped under
//! `ZEXT_CLOSE_STAY_CLOSING`. The capability `session-state`, off by default; the phase is the
//! engine's (`wz_capi_coop::Session::phase`), written into a struct the program sized
//! (`crate::sized`).

use crate::result::{ZResult, Z_ERR_NULL, Z_OK};
use crate::session::{session_handle, z_loaned_session_t};
use crate::sized::{Out, SizedOut};
use wz_capi_coop::SessionPhase;

/// Where a session is in its life (`ZEXT_SESSION_*`).
pub type zext_session_phase_t = u8;
/// Made by `zext_open` under `ZEXT_OPEN_START_LATER` and not started: its declarations held,
/// nothing dialled, bound or joined.
pub const ZEXT_SESSION_PREPARED: zext_session_phase_t = 1;
/// Started, its links not opened yet: `zext_session_start` under way, or, of a session whose open
/// returned before its links (`link-activation` `at-first-run`), until its steps opened them.
pub const ZEXT_SESSION_STARTING: zext_session_phase_t = 2;
/// Open.
pub const ZEXT_SESSION_OPEN: zext_session_phase_t = 3;
/// A close has begun and not closed it: a declaration or a get is refused as on a closed session,
/// while what it declared is served and what it asked goes on.
pub const ZEXT_SESSION_CLOSING: zext_session_phase_t = 4;
/// Closed.
pub const ZEXT_SESSION_CLOSED: zext_session_phase_t = 5;

/// Where a session is in its life (`zext_session_get_state`). Sized by the program: a later build
/// appends its fields at the end, and the door writes no further than `struct_size`. 16 bytes on
/// every target.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct zext_session_state_t {
    /// The bytes of the struct the program was compiled with; the door sets it to the bytes it
    /// wrote.
    pub struct_size: usize,
    /// Zero: with it `struct_size` takes 8 bytes on every target; no byte on a 64-bit one.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// `ZEXT_SESSION_*`.
    pub phase: zext_session_phase_t,
    /// 1 while the session owes its program a get's end or a query's Final (a query a callback is
    /// answering, one the program keeps, a Final not sent yet), which `zext_close` under
    /// `ZEXT_CLOSE_PENDING_REFUSE` waits for; 0 otherwise, and for a closed session.
    pub busy: u8,
    /// Why the opening of the links ended the session, where the open returned before them
    /// (`link-activation` `at-first-run`): the code `z_open` would have answered. 0 for none
    /// failed, and for a session whose open, or whose start, answered itself.
    pub open_failure: ZResult,
    /// Zero.
    pub reserved: [u8; 5],
}

impl zext_session_state_t {
    /// `phase`, `settled` whether the session owes its program nothing and `open_failure` why its
    /// opening ended it, in a struct of this build's size.
    fn of(phase: SessionPhase, settled: bool, open_failure: ZResult) -> Self {
        let phase = match phase {
            SessionPhase::Prepared => ZEXT_SESSION_PREPARED,
            SessionPhase::Starting => ZEXT_SESSION_STARTING,
            SessionPhase::Open => ZEXT_SESSION_OPEN,
            SessionPhase::Closing => ZEXT_SESSION_CLOSING,
            SessionPhase::Closed => ZEXT_SESSION_CLOSED,
        };
        Self {
            struct_size: core::mem::size_of::<Self>(),
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            phase,
            busy: u8::from(!settled),
            open_failure,
            reserved: [0; 5],
        }
    }
}

// The layout `zext.h` declares, the same on every target.
const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(offset_of!(zext_session_state_t, phase) == 8);
    assert!(offset_of!(zext_session_state_t, busy) == 9);
    assert!(offset_of!(zext_session_state_t, open_failure) == 10);
    assert!(size_of::<zext_session_state_t>() == 16);
};

// SAFETY: `#[repr(C)]`, `struct_size` first. The base is the whole struct: no program was sized
// before any of its fields.
unsafe impl SizedOut for zext_session_state_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

/// Write where `session` is in its life into `out`, as it stands now, with no callback.
///
/// `Z_OK`, `out` written no further than its `struct_size`, a closed session read as
/// `ZEXT_SESSION_CLOSED`; `Z_ERR_NULL` for a NULL `session` or `out`; `Z_EINVAL` for a
/// `struct_size` short of the struct. `out` is written only with `Z_OK`.
///
/// # Safety
/// `session` is a loaned session of this library, or null; `out` is null or a struct of
/// `struct_size` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_session_get_state(
    session: *const z_loaned_session_t,
    out: *mut zext_session_state_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        let out = match Out::of(out) {
            Ok(out) => out,
            Err(code) => return code,
        };
        let Some(handle) = session_handle(session) else {
            return Z_ERR_NULL;
        };
        // Whether the session owes its program is read under its lock, which the frames below a call
        // of its own transport may hold.
        if handle.drive.engine_ref().is_in_program_call() {
            return crate::session::refused_in_call();
        }
        // The phase first: a session closed between the two readings reads closed and settled,
        // never open and settled for a close that ended what it owed.
        let phase = handle.drive.phase();
        let settled = phase == SessionPhase::Closed || handle.drive.is_settled();
        // Read after the phase, so a session read closed by its opening is read with why.
        let open_failure = handle
            .drive
            .opening_failed()
            .filter(|_| phase == SessionPhase::Closed)
            .map_or(Z_OK, |refused| crate::session::open_refusal_code(&refused));
        out.put(&zext_session_state_t::of(phase, settled, open_failure));
        Z_OK
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::result::Z_EINVAL;
    use crate::sized::a_short_struct_is_refused_untouched;

    /// Each phase is written as its own `ZEXT_SESSION_*`, and whether the session owes its
    /// program something as `busy`. Turned red by two phases written as one, or `busy` written
    /// for a settled session.
    #[test]
    fn each_phase_is_written_as_its_own_code_and_what_is_owed_as_busy() {
        let phases = [
            (SessionPhase::Prepared, ZEXT_SESSION_PREPARED),
            (SessionPhase::Starting, ZEXT_SESSION_STARTING),
            (SessionPhase::Open, ZEXT_SESSION_OPEN),
            (SessionPhase::Closing, ZEXT_SESSION_CLOSING),
            (SessionPhase::Closed, ZEXT_SESSION_CLOSED),
        ];
        for (phase, code) in phases {
            let written = zext_session_state_t::of(phase, true, Z_OK);
            assert_eq!((written.phase, written.busy), (code, 0), "{phase:?}");
            assert_eq!(written.open_failure, 0, "{phase:?}");
            assert_eq!(
                zext_session_state_t::of(phase, false, Z_OK).busy,
                1,
                "{phase:?}"
            );
        }
        let codes: std::collections::BTreeSet<_> = phases.iter().map(|(_, code)| *code).collect();
        assert_eq!(codes.len(), phases.len(), "each phase its own code");
        assert!(!codes.contains(&0), "a zeroed struct reads no phase");
        let written = zext_session_state_t::of(SessionPhase::Closed, true, Z_EINVAL);
        assert_eq!(written.open_failure, Z_EINVAL);
        assert_eq!(
            written.struct_size,
            core::mem::size_of::<zext_session_state_t>()
        );
        assert_eq!(written.reserved, [0; 5]);
    }

    /// A struct short of its base is refused before the session is looked at, untouched; a NULL
    /// struct or session is refused as NULL, nothing written. Turned red by a door that reads the
    /// session before the struct, or writes before it reads the size.
    #[test]
    fn the_door_refuses_a_short_struct_and_a_null_argument_untouched() {
        a_short_struct_is_refused_untouched(
            // SAFETY: a null session and the helper's struct.
            |out| unsafe { zext_session_get_state(core::ptr::null(), out) },
            Z_EINVAL,
        );
        let before = zext_session_state_t::of(SessionPhase::Prepared, false, Z_OK);
        let mut out = before;
        // SAFETY: each pointer is null or to a live local.
        unsafe {
            assert_eq!(
                zext_session_get_state(core::ptr::null(), core::ptr::null_mut()),
                Z_ERR_NULL
            );
            assert_eq!(
                zext_session_get_state(core::ptr::null(), &mut out),
                Z_ERR_NULL
            );
        }
        assert_eq!(out, before, "nothing written");
    }
}
