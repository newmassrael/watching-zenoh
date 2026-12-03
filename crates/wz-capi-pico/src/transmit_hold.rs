// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext_session_hold_transmit`: a hold of every link's transmit admission, kept by the calling
//! thread across its calls, for a test.
//!
//! A door wz has and zenoh-pico does not, declared in `zext.h`. A test that wants another
//! thread's puts to find their links held (as behind a slow writer) holds them here, puts from
//! another thread, and lets go. The cooperative engine of the multi-threaded arm keeps the hold
//! (`wz_capi_coop`'s `transmit-hold`); every other build answers `ZEXT_ERR_UNSUPPORTED`: a
//! build of one thread has no other thread to hold the links against, and the tokio engine's path
//! of the C library is to be removed (`docs/c-abi-engine-and-memory.md`, P5), so it keeps the
//! port's refusal.

use crate::result::{
    ZResult, ZEXT_ERR_UNSUPPORTED, Z_ERR_GENERIC, Z_ERR_INVALID, Z_ERR_NULL, Z_ERR_SESSION_CLOSED,
    Z_OK,
};
use crate::session::{session_handle, z_loaned_session_t};
use wz_capi_port::TransmitHoldRefused;

/// The result code of a take or a let go of the hold.
pub(crate) fn result_of(held: Result<(), TransmitHoldRefused>) -> ZResult {
    match held {
        Ok(()) => Z_OK,
        Err(TransmitHoldRefused::Closed) => Z_ERR_SESSION_CLOSED,
        Err(TransmitHoldRefused::Unsupported) => ZEXT_ERR_UNSUPPORTED,
        Err(TransmitHoldRefused::Busy) => Z_ERR_GENERIC,
        Err(
            TransmitHoldRefused::AlreadyHeld
            | TransmitHoldRefused::NoneHeld
            | TransmitHoldRefused::OtherThread,
        ) => Z_ERR_INVALID,
    }
}

/// With `hold` true, take the transmit admission of every link of `session` up now, on the
/// calling thread, waiting at most `timeout_ms` in all for one another send holds (0: one try
/// of each); with `hold` false, let go of it, from the thread that took it. A link that comes up
/// after the take is not held. While it holds, the thread makes no send of its own on the session
/// (a blocking put, a declaration): such a send would wait for the hold it keeps. A close of the
/// session from the holding thread lets go of the hold first.
///
/// `Z_OK`; `Z_ERR_GENERIC` when a link's admission was not taken in time, none then held;
/// `Z_ERR_INVALID` for a take while a hold is held, a let go with none held, or a let go from
/// another thread; `Z_ERR_SESSION_CLOSED` for a closed session; `ZEXT_ERR_UNSUPPORTED` for a
/// build that keeps no such hold; `Z_ERR_NULL` for a null session.
///
/// # Safety
/// `session` is a loaned session of this library, or null.
#[no_mangle]
pub unsafe extern "C" fn zext_session_hold_transmit(
    session: *const z_loaned_session_t,
    hold: bool,
    timeout_ms: u32,
) -> ZResult {
    crate::ffi::guarded(|| {
        let Some(handle) = session_handle(session) else {
            return Z_ERR_NULL;
        };
        result_of(handle.drive.hold_transmit(hold, timeout_ms))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each refusal is the code the header states for it, and a take or a let go done is `Z_OK`.
    /// Turned red by a refusal mapped to another code, which a test program reads as another case.
    #[test]
    fn each_refusal_is_the_code_the_header_states() {
        assert_eq!(result_of(Ok(())), Z_OK);
        assert_eq!(
            result_of(Err(TransmitHoldRefused::Closed)),
            Z_ERR_SESSION_CLOSED
        );
        assert_eq!(
            result_of(Err(TransmitHoldRefused::Unsupported)),
            ZEXT_ERR_UNSUPPORTED
        );
        assert_eq!(result_of(Err(TransmitHoldRefused::Busy)), Z_ERR_GENERIC);
        for misuse in [
            TransmitHoldRefused::AlreadyHeld,
            TransmitHoldRefused::NoneHeld,
            TransmitHoldRefused::OtherThread,
        ] {
            assert_eq!(result_of(Err(misuse)), Z_ERR_INVALID, "{misuse:?}");
        }
    }

    /// A null session is refused before anything is read.
    #[test]
    fn a_null_session_is_refused() {
        // SAFETY: a null session is the case the door answers without reading it.
        let code = unsafe { zext_session_hold_transmit(core::ptr::null(), true, 0) };
        assert_eq!(code, Z_ERR_NULL);
    }
}
