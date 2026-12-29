// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `wz_capi_c_config_drive`: how the session a config opens is driven, chosen at the open, and the
//! drive thread of a session the application drives.
//!
//! A door wz has and zenoh-c has not, declared in `wz_capi_c.h` beside `wz_capi_c_session_step`;
//! the pico ABI's `zext_config_set_drive` is the same choice under that ABI's names. A session is
//! driven by the library (its read task, as zenoh-c's runtime drives a session from its open: the
//! default) or by the application. Driven by the application, the session starts no read task and
//! no thread of its own, and the thread that opened it is its drive thread: every call into the
//! program's transport for one of its links is made on it
//! (`wz_session_core::app_transport::SessionTransport::driven_on`), and the calls whose work is the
//! drive's own (a step, the close) are refused on any other thread. The open only begins its dial,
//! the steps complete the handshake, and a write made while no link is up is refused and counted
//! (`wz_capi_coop::OpenUntil::DialBegun`).

#[cfg(feature = "session-step")]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(feature = "app-transport")]
use wz_session_core::app_transport::TransportHold;

use crate::abi::z_loaned_config_t;
use crate::config::config_state;
use crate::ffi::guarded;
#[cfg(feature = "session-step")]
use crate::result::WZ_CAPI_C_E_STEP_REENTERED;
#[cfg(feature = "app-transport")]
use crate::result::WZ_CAPI_C_E_UNSUPPORTED;
use crate::result::{ZResult, WZ_CAPI_C_E_NOT_DRIVE_THREAD, Z_EINVAL, Z_ENULL, Z_OK};

/// How a session is driven (`wz_capi_c_config_drive`).
pub type wz_capi_c_drive_t = u8;
/// The library's read task drives the session: the default.
pub const WZ_CAPI_C_DRIVE_LIBRARY: wz_capi_c_drive_t = 0;
/// The application steps the session on the thread that opened it, and nothing else does.
pub const WZ_CAPI_C_DRIVE_APPLICATION: wz_capi_c_drive_t = 1;

/// How the session a config opens is driven, as the config keeps it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Drive {
    /// The read task drives it, started at the open.
    #[default]
    Library,
    /// The application steps it, on its drive thread alone.
    Application,
}

impl Drive {
    /// The drive a C value names, `None` for one that names neither.
    fn of(drive: wz_capi_c_drive_t) -> Option<Self> {
        match drive {
            WZ_CAPI_C_DRIVE_LIBRARY => Some(Self::Library),
            WZ_CAPI_C_DRIVE_APPLICATION => Some(Self::Application),
            _ => None,
        }
    }
}

/// The session opened from `config` is driven as `drive` says. A second call replaces the first.
///
/// `Z_OK`; `Z_ENULL` for a NULL config; `Z_EINVAL` for a value that is neither drive.
///
/// # Safety
/// `config` is null or a loaned config.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_config_drive(
    config: *mut z_loaned_config_t,
    drive: wz_capi_c_drive_t,
) -> ZResult {
    guarded(|| {
        // SAFETY: the caller's contract.
        let Some(state) = (unsafe { config_state(config) }) else {
            return Z_ENULL;
        };
        let Some(drive) = Drive::of(drive) else {
            return Z_EINVAL;
        };
        state.drive = drive;
        Z_OK
    })
}

/// The drive thread of a session the application drives: the thread that opened it, on which alone
/// the program's transport is called for the session's links for as long as the session holds this.
pub(crate) struct DriveThread {
    /// The opening thread's word (`wz_capi_coop::calling_thread`).
    word: usize,
    /// The program's transport the session opened over, whose calls for its links are `word`'s.
    #[cfg(feature = "app-transport")]
    transport: Option<TransportHold>,
    /// Whether a step of the session is under way, on the drive thread.
    #[cfg(feature = "session-step")]
    stepping: AtomicBool,
}

impl DriveThread {
    /// The calling thread as the drive thread of a session about to open, over `transport` when
    /// the config hands it one, whose links are opened as this thread's ([`Self::word`],
    /// `SessionTransport::driven_on`). Refused where the transport names no thread.
    pub(crate) fn bind(
        #[cfg(feature = "app-transport")] transport: Option<&TransportHold>,
    ) -> Result<Self, ZResult> {
        let word = wz_capi_coop::calling_thread();
        #[cfg(feature = "app-transport")]
        if transport.is_some_and(|transport| transport.caller() != word) {
            // This ABI's transport is always made with the reader of the calling thread.
            return Err(WZ_CAPI_C_E_UNSUPPORTED);
        }
        Ok(Self {
            word,
            #[cfg(feature = "app-transport")]
            transport: transport.cloned(),
            #[cfg(feature = "session-step")]
            stepping: AtomicBool::new(false),
        })
    }

    /// The drive thread's word, as the program's transport names threads.
    #[cfg(feature = "app-transport")]
    pub(crate) const fn word(&self) -> usize {
        self.word
    }

    /// Whether the calling thread is the drive thread.
    fn here(&self) -> bool {
        wz_capi_coop::calling_thread() == self.word
    }

    /// The refusal of a call whose work is the drive's own (the close) made off the drive thread.
    pub(crate) fn refuses_call(&self) -> Option<ZResult> {
        (!self.here()).then_some(WZ_CAPI_C_E_NOT_DRIVE_THREAD)
    }

    /// The refusal of a step: off the drive thread, or made from inside a step or a call into the
    /// program's transport, which a step re-entered there would take the session under.
    #[cfg(feature = "session-step")]
    pub(crate) fn refuses_step(&self) -> Option<ZResult> {
        // Read once for the step: the drive thread's word and the transport's are of one reader.
        let word = wz_capi_coop::calling_thread();
        if word != self.word {
            return Some(WZ_CAPI_C_E_NOT_DRIVE_THREAD);
        }
        if self.stepping.load(Ordering::Acquire) {
            return Some(WZ_CAPI_C_E_STEP_REENTERED);
        }
        #[cfg(feature = "app-transport")]
        if self
            .transport
            .as_ref()
            .is_some_and(|transport| transport.in_program_call(word))
        {
            return Some(WZ_CAPI_C_E_STEP_REENTERED);
        }
        None
    }

    /// The drive thread's word, for a step this thread was not refused ([`Self::refuses_step`]): the
    /// calling thread's own then, which the engine need not read again.
    #[cfg(feature = "session-step")]
    pub(crate) fn thread_word(&self) -> Option<core::num::NonZeroUsize> {
        core::num::NonZeroUsize::new(self.word)
    }

    /// The datagrams not sent since the last take, made off the drive thread over the program's
    /// transport (`AppTransport::take_sends_not_made`): none for a session over no such transport.
    #[cfg(feature = "session-step")]
    pub(crate) fn take_sends_not_made(&self) -> u32 {
        #[cfg(feature = "app-transport")]
        if let Some(transport) = self.transport.as_ref() {
            return transport.take_sends_not_made();
        }
        0
    }

    /// Run `step` as the session's step: marked as under way for its length, however it ends, and
    /// begun and ended with what other threads left due on the program's transport made.
    #[cfg(feature = "session-step")]
    pub(crate) fn step<R>(&self, step: impl FnOnce() -> R) -> R {
        struct Stepping<'a>(&'a DriveThread);
        impl Drop for Stepping<'_> {
            fn drop(&mut self) {
                // What another thread left due on the program's transport (a close, a drained) is
                // made here, on the drive thread with nothing of the session held, however the
                // step ended, an unwound one too, and still inside its mark, so a program that
                // steps from that call is refused as a step inside a step.
                #[cfg(feature = "app-transport")]
                if let Some(transport) = self.0.transport.as_ref() {
                    transport.settle();
                }
                self.0.stepping.store(false, Ordering::Release);
            }
        }
        self.stepping.store(true, Ordering::Release);
        let _stepping = Stepping(self);
        // The step's waits and writes start from a transport that owes the program nothing, so
        // none of them settles on its own.
        #[cfg(feature = "app-transport")]
        if let Some(transport) = self.transport.as_ref() {
            transport.settle();
        }
        step()
    }
}

/// The session's drive is over, its links let go of; what other threads left due for them is made
/// then.
#[cfg(feature = "app-transport")]
impl Drop for DriveThread {
    fn drop(&mut self) {
        if let Some(transport) = self.transport.take() {
            transport.end_drive(self.word);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::abi::z_owned_config_t;
    use crate::config::{z_config_default, z_config_drop, z_config_loan_mut};
    use wz_host_sync::model;

    /// The door refuses a NULL config and a value that is neither drive, and takes both drives.
    /// Turned red by an unchecked value.
    #[test]
    fn the_drive_door_refuses_what_it_does_not_take() {
        // SAFETY: a config of this frame, dropped once at the end; null is a case the door handles.
        unsafe {
            assert_eq!(wz_capi_c_config_drive(core::ptr::null_mut(), 0), Z_ENULL);
            let mut config: z_owned_config_t = core::mem::zeroed();
            assert_eq!(z_config_default(&mut config), Z_OK);
            let loaned = z_config_loan_mut(&mut config);
            assert_eq!(wz_capi_c_config_drive(loaned, 7), Z_EINVAL);
            assert_eq!(
                wz_capi_c_config_drive(loaned, WZ_CAPI_C_DRIVE_LIBRARY),
                Z_OK
            );
            assert_eq!(
                wz_capi_c_config_drive(loaned, WZ_CAPI_C_DRIVE_APPLICATION),
                Z_OK
            );
            z_config_drop((&mut config as *mut z_owned_config_t).cast());
        }
    }

    /// The close is refused off the drive thread and taken on it; with `session-step` a step is
    /// refused off the drive thread and from inside a step, and taken once the step it was inside
    /// has ended, an unwound one too, in every order of the drive thread and another. Turned red
    /// by a missing thread check or a step mark left behind.
    #[test]
    fn the_drives_own_calls_are_the_drive_threads() {
        model::check(|| {
            let drive = DriveThread::bind(
                #[cfg(feature = "app-transport")]
                None,
            )
            .expect("a session over no transport binds nothing");
            model::scope(|scope| {
                scope.spawn(|| {
                    #[cfg(feature = "session-step")]
                    assert_eq!(drive.refuses_step(), Some(WZ_CAPI_C_E_NOT_DRIVE_THREAD));
                    assert_eq!(drive.refuses_call(), Some(WZ_CAPI_C_E_NOT_DRIVE_THREAD));
                });
                assert_eq!(
                    drive.refuses_call(),
                    None,
                    "CONTROL: the drive thread closes"
                );
                #[cfg(feature = "session-step")]
                steps_and_leaves_no_mark(&drive);
            });
        });
    }

    /// The drive thread's own steps: one inside another is refused, and neither a step that ended
    /// nor one that unwound leaves its mark.
    #[cfg(feature = "session-step")]
    fn steps_and_leaves_no_mark(drive: &DriveThread) {
        assert_eq!(
            drive.refuses_step(),
            None,
            "CONTROL: the drive thread steps"
        );
        assert_eq!(
            drive.step(|| {
                model::switch_point();
                drive.refuses_step()
            }),
            Some(WZ_CAPI_C_E_STEP_REENTERED),
            "a step inside a step"
        );
        assert_eq!(drive.refuses_step(), None, "the mark goes with the step");
        let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            drive.step(|| -> u8 { panic!("a callback of the step unwinds") })
        }));
        assert!(unwound.is_err());
        assert_eq!(drive.refuses_step(), None, "an unwound step leaves no mark");
    }
}

#[cfg(all(test, feature = "app-transport", feature = "session-step"))]
mod settle_tests {
    use std::sync::{Arc, Mutex, PoisonError};
    use std::vec::Vec;

    use wz_host_sync::model;
    use wz_session_core::app_link_table::{
        AppLinkKind, AppLinkTable, LinkHandle, ProgramOpen, ProgramSend,
    };
    use wz_session_core::app_transport::{AppPort, AppTransport, SessionTransport, TransportHold};
    use wz_session_core::limits::SessionLimits;

    use super::*;

    /// A program that takes every open and send, and keeps the links it was told to close.
    #[derive(Default)]
    struct Closes(Mutex<Vec<LinkHandle>>);

    impl Closes {
        /// The links closed so far, read with the lock let go at once, so a failed assertion
        /// leaves it unpoisoned for the closes the drive thread's drop makes.
        fn made(&self) -> Vec<LinkHandle> {
            self.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
        }
    }

    struct Port(Arc<Closes>);

    impl AppPort for Port {
        fn open(&self, _link: LinkHandle, _kind: AppLinkKind, _locator: &str) -> ProgramOpen {
            ProgramOpen::Up
        }

        fn send(&self, _link: LinkHandle, bytes: &[u8]) -> ProgramSend {
            ProgramSend::Wrote(bytes.len())
        }

        fn close(&self, link: LinkHandle) {
            self.0
                 .0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(link);
        }
    }

    /// A transport that names the thread it is called on, and what its program was told to close.
    fn bindable() -> (Arc<Closes>, TransportHold) {
        let closes = Arc::new(Closes::default());
        let transport = AppTransport::over_port(
            AppLinkTable::new(),
            Port(Arc::clone(&closes)),
            Some(wz_platform::os::current_word),
        );
        (closes, transport)
    }

    /// A stream link over `transport` of the session `drive` drives, let go of on another thread,
    /// which leaves its close due.
    fn released_elsewhere(drive: &DriveThread, transport: &TransportHold) -> LinkHandle {
        let link = SessionTransport::new(transport.clone(), &SessionLimits::defaults())
            .driven_on(drive.word())
            .begin_open(AppLinkKind::StreamDial, "tcp/192.0.2.1:7447")
            .expect("a row of the heap");
        model::scope(|scope| {
            scope.spawn(|| transport.release(link));
        });
        link
    }

    /// A close another thread leaves due is made by the drive thread's next step, whatever the
    /// step did, and once. Turned red by a step that leaves it to a wait of the links, which a step
    /// of no wait or a refused one does not make.
    #[test]
    fn a_step_makes_the_close_another_thread_left_due() {
        model::check(|| {
            let (closes, transport) = bindable();
            let drive =
                DriveThread::bind(Some(&transport)).expect("the transport names the opener");
            let link = released_elsewhere(&drive, &transport);
            assert!(
                closes.made().is_empty(),
                "CONTROL: another thread may not call the program"
            );
            drive.step(|| ());
            assert_eq!(closes.made(), [link]);
            drive.step(|| ());
            assert_eq!(closes.made(), [link], "made once");
        });
    }

    /// The body of a step starts with what another thread left due already made, so no wait or
    /// write of the step owes the program a call first. Turned red by a step that makes it only
    /// on its way out.
    #[test]
    fn a_step_body_starts_with_nothing_due() {
        model::check(|| {
            let (closes, transport) = bindable();
            let drive =
                DriveThread::bind(Some(&transport)).expect("the transport names the opener");
            let link = released_elsewhere(&drive, &transport);
            assert_eq!(drive.step(|| closes.made()), [link], "made before the body");
            assert!(
                !transport.with(|table| table.owes_calls()),
                "the transport owes nothing after"
            );
        });
    }

    /// A step that fails, as one of a closed session does, and one that unwinds each make the
    /// close another thread left due while they ran. Turned red by a settle made only on a step's
    /// way out with its answer.
    #[test]
    fn a_step_that_fails_or_unwinds_still_makes_what_is_due() {
        model::check(|| {
            let (closes, transport) = bindable();
            let drive =
                DriveThread::bind(Some(&transport)).expect("the transport names the opener");
            let mut failed = None;
            let answer = drive.step(|| {
                failed = Some(released_elsewhere(&drive, &transport));
                Err::<(), _>("closed")
            });
            assert_eq!(answer, Err("closed"));
            let failed = failed.expect("the step ran");
            assert_eq!(closes.made(), [failed], "made by a failed step");
            let mut unwound = None;
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                drive.step(|| -> u8 {
                    unwound = Some(released_elsewhere(&drive, &transport));
                    panic!("a callback of the step unwinds")
                })
            }));
            let unwound = unwound.expect("the step ran");
            assert!(result.is_err());
            assert_eq!(closes.made(), [failed, unwound], "made by an unwound step");
        });
    }
}
