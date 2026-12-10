// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext_session_hold_transmit`: a hold of every link's transmit admission, kept by the calling
//! thread across its calls, for a test.
//!
//! A test door of wz, declared in `zext_testing.h` and exported only by a build with
//! `testing-doors`, which no release has (rule H4 of `docs/design/zext-conventions.md`). A test
//! that wants another thread's puts to find their links held (as behind a slow writer) holds them
//! here, puts from another thread, and lets go. The cooperative engine of the multi-threaded arm
//! keeps the hold (`transmit-hold`, `wz_capi_coop`'s of the same name); every other build answers
//! `ZEXT_ERR_UNSUPPORTED`: a build of one thread has no other thread to hold the links against,
//! and the tokio engine's path of the C library is to be removed
//! (`docs/c-abi-engine-and-memory.md`, P5), so it keeps the port's refusal.

use crate::result::{
    ZResult, ZEXT_ERR_UNSUPPORTED, Z_EINVAL, Z_ERR_GENERIC, Z_ERR_NULL, Z_ERR_SESSION_CLOSED, Z_OK,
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
        ) => Z_EINVAL,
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
/// `Z_EINVAL` for a take while a hold is held, a let go with none held, or a let go from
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
            assert_eq!(result_of(Err(misuse)), Z_EINVAL, "{misuse:?}");
        }
    }

    /// A null session is refused before anything is read.
    #[test]
    fn a_null_session_is_refused() {
        // SAFETY: a null session is the case the door answers without reading it.
        let code = unsafe { zext_session_hold_transmit(core::ptr::null(), true, 0) };
        assert_eq!(code, Z_ERR_NULL);
    }

    /// Open a session that listens on a port of the host's choosing, lend it to `with`, and
    /// drop it.
    #[cfg(feature = "peer")]
    #[cfg(feature = "link-tcp")]
    fn on_a_listening_session(with: impl FnOnce(*const z_loaned_session_t)) {
        use crate::abi::z_owned_config_t;
        use crate::config::{
            z_config_default, z_config_loan_mut, z_config_move, zp_config_insert,
            Z_CONFIG_LISTEN_KEY,
        };
        use crate::session::{z_session_drop, z_session_loan, z_session_move};
        use crate::{z_open, z_owned_session_t};
        // SAFETY: a config and a session of this frame; the open consumes the config, and the
        // session is loaned while it is open and dropped once.
        unsafe {
            let mut config: z_owned_config_t = core::mem::zeroed();
            assert_eq!(z_config_default(&mut config), Z_OK);
            assert_eq!(
                zp_config_insert(
                    z_config_loan_mut(&mut config),
                    Z_CONFIG_LISTEN_KEY,
                    c"tcp/127.0.0.1:0".as_ptr()
                ),
                Z_OK
            );
            let mut session: z_owned_session_t = core::mem::zeroed();
            assert_eq!(
                z_open(&mut session, z_config_move(&mut config), core::ptr::null()),
                Z_OK
            );
            with(z_session_loan(&session));
            z_session_drop(z_session_move(&mut session));
        }
    }

    /// A build with the test doors and without the engine's hold exports the door, and a take and
    /// a let go on an open session are both refused as a hold the engine does not keep. Turned
    /// red by a door that takes a hold, or answers another code, where the engine keeps none.
    #[cfg(all(not(feature = "transmit-hold"), feature = "peer"))]
    #[test]
    #[cfg(feature = "link-tcp")]
    fn without_the_engines_hold_the_door_answers_unsupported() {
        on_a_listening_session(|loaned| {
            // SAFETY: `loaned` is the open session the helper lends for this call.
            unsafe {
                assert_eq!(
                    zext_session_hold_transmit(loaned, true, 0),
                    ZEXT_ERR_UNSUPPORTED
                );
                assert_eq!(
                    zext_session_hold_transmit(loaned, false, 0),
                    ZEXT_ERR_UNSUPPORTED
                );
            }
        });
    }

    /// A build with the engine's hold takes it through the door and lets go of it: the take and
    /// the let go are each done once, a second take while the hold is held and a second let go
    /// with none held are the header's misuse, and the session closes after. Turned red by a
    /// door that answers unsupported in this build (the capability no longer turning the
    /// engine's `transmit-hold` on), or by a take that claims nothing, which the second take
    /// would then be given.
    #[cfg(all(feature = "transmit-hold", feature = "peer"))]
    #[test]
    #[cfg(feature = "link-tcp")]
    fn with_the_engines_hold_a_take_and_a_let_go_are_each_done_once() {
        on_a_listening_session(|loaned| {
            // SAFETY: `loaned` is the open session the helper lends for this call.
            unsafe {
                assert_eq!(zext_session_hold_transmit(loaned, true, 0), Z_OK);
                assert_eq!(zext_session_hold_transmit(loaned, true, 0), Z_EINVAL);
                assert_eq!(zext_session_hold_transmit(loaned, false, 0), Z_OK);
                assert_eq!(zext_session_hold_transmit(loaned, false, 0), Z_EINVAL);
            }
        });
    }
}
