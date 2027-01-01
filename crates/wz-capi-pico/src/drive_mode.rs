// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext_config_set_drive`: how the session a config opens is driven, chosen at the open, and the
//! drive thread of a session the application drives.
//!
//! A door wz has and zenoh-pico does not, declared in `zext.h` beside `zext_session_step`, in
//! either threading arm. A session is driven by the library (the read task, as before: the
//! default) or by the application (`docs/design/app-driven-session.md`).
//! Driven by the application, the session starts no read task whatever the open's options say,
//! and the thread that opened it is its drive thread: every call into the program's transport is
//! made on it (`wz_session_core::app_transport`, each of its links that thread's), and the calls whose
//! work is the drive's own (a step, the close) are refused on any other thread. The open only
//! begins its dial, the steps complete the handshake, and a write made while no link is up is
//! refused and counted (`wz_capi_coop::OpenUntil::DialBegun`).
//!
//! The single-threaded arm drives such a session with the same step. Its library takes one call
//! at a time, so its own calls that drive a session (`zp_read`, `zp_spin_once`,
//! `zp_send_keep_alive`, `zp_send_join`) are the drive thread's too (`drive_call`); another
//! thread's other calls, made in turn, reach the program's transport as they do in the
//! multi-threaded arm, held for the drive thread's next step.

#[cfg(any(
    feature = "session-step",
    feature = "send-wait",
    not(feature = "multi-thread")
))]
use core::hint::cold_path;
#[cfg(any(
    feature = "session-step",
    feature = "send-wait",
    not(feature = "multi-thread")
))]
use core::sync::atomic::{AtomicBool, Ordering};

#[cfg(feature = "app-transport")]
use wz_session_core::app_transport::TransportHold;

#[cfg(feature = "config-drive")]
use crate::abi::z_loaned_config_t;
#[cfg(feature = "config-drive")]
use crate::config::stating;
use crate::result::ZResult;
use crate::result::ZEXT_ERR_NOT_DRIVE_THREAD;
#[cfg(any(
    feature = "session-step",
    feature = "send-wait",
    not(feature = "multi-thread")
))]
use crate::result::ZEXT_ERR_STEP_REENTERED;
#[cfg(feature = "config-drive")]
use crate::result::Z_EINVAL;

/// How a session is driven (`zext_config_set_drive`).
pub type zext_drive_t = u8;
/// The library's read task drives the session: the default.
pub const ZEXT_DRIVE_LIBRARY: zext_drive_t = 0;
/// The application steps the session on the thread that opened it, and nothing else does.
pub const ZEXT_DRIVE_APPLICATION: zext_drive_t = 1;

/// How the session a config opens is driven, as the config keeps it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Drive {
    /// The read task drives it, started as the open's options say.
    #[default]
    Library,
    /// The application steps it, on its drive thread alone.
    Application,
}

#[cfg(feature = "config-drive")]
impl Drive {
    /// The drive a C value names, `None` for one that names neither.
    pub(crate) fn of(drive: zext_drive_t) -> Option<Self> {
        match drive {
            ZEXT_DRIVE_LIBRARY => Some(Self::Library),
            ZEXT_DRIVE_APPLICATION => Some(Self::Application),
            _ => None,
        }
    }
}

/// The session opened from `config` is driven as `drive` says. A second call replaces the first.
///
/// Z_OK; Z_ERR_NULL for a NULL config; Z_EINVAL for a value that is neither drive;
/// ZEXT_ERR_UNSUPPORTED for `ZEXT_DRIVE_APPLICATION` on the tokio engine, which runs every
/// session on a thread of its own.
///
/// # Safety
/// `config` is null or a loaned config.
#[cfg(feature = "config-drive")]
#[no_mangle]
pub unsafe extern "C" fn zext_config_set_drive(
    config: *mut z_loaned_config_t,
    drive: zext_drive_t,
) -> ZResult {
    stating(config, |state| {
        state.drive = Drive::of(drive).ok_or(Z_EINVAL)?;
        Ok(())
    })
}

/// The calling thread's word, which names a drive thread and what the program's transport is called on.
#[cfg(not(all(
    test,
    feature = "app-transport",
    feature = "peer",
    feature = "session-step",
    feature = "config-drive",
    feature = "connectivity",
    feature = "time-base"
)))]
pub(crate) use wz_platform::os::current_word as calling_word;

/// In the tests' simulated world, that of the thread of the program the host's one poses as.
#[cfg(all(
    test,
    feature = "app-transport",
    feature = "peer",
    feature = "session-step",
    feature = "config-drive",
    feature = "connectivity",
    feature = "time-base"
))]
pub(crate) use crate::sim_world::calling_word;

/// The drive thread of a session the application drives: the thread that opened it, on which alone
/// the program's transport is called for the session's links for as long as the session holds this.
pub(crate) struct DriveThread {
    /// The opening thread's word ([`calling_word`]).
    word: usize,
    /// The program's transport the session opened over, whose calls for its links are `word`'s.
    #[cfg(feature = "app-transport")]
    transport: Option<TransportHold>,
    /// Whether a step of the session is under way, on the drive thread.
    #[cfg(any(
        feature = "session-step",
        feature = "send-wait",
        not(feature = "multi-thread")
    ))]
    stepping: AtomicBool,
}

impl DriveThread {
    /// The calling thread as the drive thread of a session about to open, over `transport` when
    /// the config hands it one, whose links are opened as this thread's ([`Self::word`],
    /// `SessionTransport::driven_on`). Refused where the transport names no thread.
    pub(crate) fn bind(
        #[cfg(feature = "app-transport")] transport: Option<&TransportHold>,
    ) -> Result<Self, ZResult> {
        let word = calling_word();
        #[cfg(feature = "app-transport")]
        if transport.is_some_and(|transport| transport.caller() != word) {
            // The pico transport is always made with the reader of the calling thread.
            return Err(crate::result::ZEXT_ERR_UNSUPPORTED);
        }
        Ok(Self {
            word,
            #[cfg(feature = "app-transport")]
            transport: transport.cloned(),
            #[cfg(any(
                feature = "session-step",
                feature = "send-wait",
                not(feature = "multi-thread")
            ))]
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
        calling_word() == self.word
    }

    /// The refusal of a call whose work is the drive's own (the close) made off the drive thread.
    pub(crate) fn refuses_call(&self) -> Option<ZResult> {
        (!self.here()).then_some(ZEXT_ERR_NOT_DRIVE_THREAD)
    }

    /// The refusal of a step: off the drive thread, or made from inside a step or a call into the
    /// program's transport, which a step re-entered there would take the session under.
    #[cfg(any(
        feature = "session-step",
        feature = "send-wait",
        not(feature = "multi-thread")
    ))]
    pub(crate) fn refuses_step(&self) -> Option<ZResult> {
        // Read once for the step: the drive thread's word and the transport's are of one reader.
        let word = calling_word();
        if word != self.word {
            cold_path();
            return Some(ZEXT_ERR_NOT_DRIVE_THREAD);
        }
        if self.stepping.load(Ordering::Acquire) {
            cold_path();
            return Some(ZEXT_ERR_STEP_REENTERED);
        }
        #[cfg(feature = "app-transport")]
        if self
            .transport
            .as_ref()
            .is_some_and(|transport| transport.in_program_call(word))
        {
            cold_path();
            return Some(ZEXT_ERR_STEP_REENTERED);
        }
        None
    }

    /// The drive thread's word, for a step this thread was not refused ([`Self::refuses_step`]): the
    /// calling thread's own then, which the engine need not read again.
    #[cfg(feature = "session-step")]
    #[inline(always)]
    pub(crate) fn thread_word(&self) -> Option<core::num::NonZeroUsize> {
        // The engine reads the host's word of its thread, which a posed one's is not.
        #[cfg(all(
            test,
            feature = "app-transport",
            feature = "peer",
            feature = "session-step",
            feature = "config-drive",
            feature = "connectivity",
            feature = "time-base"
        ))]
        if crate::sim_world::poses() {
            return None;
        }
        core::num::NonZeroUsize::new(self.word)
    }

    /// Run `step` as the session's step ([`Self::begin_step`]).
    #[cfg(any(
        feature = "session-step",
        feature = "send-wait",
        not(feature = "multi-thread")
    ))]
    pub(crate) fn step<R>(&self, step: impl FnOnce() -> R) -> R {
        let stepping = self.begin_step();
        let stepped = step();
        stepping.end();
        stepped
    }

    /// Begin the session's step: marked as under way until what this answers goes, however the
    /// step ends, and begun and ended with what other threads left due on the program's transport
    /// made. For a caller whose step has one body with a drive thread or without one; the step
    /// done, it ends it ([`Stepping::end`]).
    #[cfg(any(
        feature = "session-step",
        feature = "send-wait",
        not(feature = "multi-thread")
    ))]
    #[inline(always)]
    pub(crate) fn begin_step(&self) -> Stepping<'_> {
        self.stepping.store(true, Ordering::Release);
        let stepping = Stepping(self);
        // The step's waits and writes start from a transport that owes the program nothing, so
        // none of them settles on its own.
        #[cfg(feature = "app-transport")]
        if let Some(transport) = self.transport.as_ref() {
            transport.settle();
        }
        stepping
    }
}

/// The mark of a step under way on its session's drive thread ([`DriveThread::begin_step`]).
#[cfg(any(
    feature = "session-step",
    feature = "send-wait",
    not(feature = "multi-thread")
))]
pub(crate) struct Stepping<'a>(&'a DriveThread);

#[cfg(any(
    feature = "session-step",
    feature = "send-wait",
    not(feature = "multi-thread")
))]
impl Stepping<'_> {
    /// The step is over and the drive thread holds nothing of the session: what it told the
    /// library's log is handed on, still inside the step's mark, so a sink that steps the session
    /// from its `write` is refused as a step inside a step.
    #[inline(always)]
    pub(crate) fn end(self) {
        wz_session_core::diag::flush();
    }
}

#[cfg(any(
    feature = "session-step",
    feature = "send-wait",
    not(feature = "multi-thread")
))]
impl Drop for Stepping<'_> {
    #[inline(always)]
    fn drop(&mut self) {
        // What another thread left due on the program's transport (a close, a drained) is made
        // here, on the drive thread with nothing of the session held, however the step ended, an
        // unwound one too, and still inside its mark, so a program that steps from that call is
        // refused as a step inside a step.
        #[cfg(feature = "app-transport")]
        if let Some(transport) = self.0.transport.as_ref() {
            transport.settle();
        }
        self.0.stepping.store(false, Ordering::Release);
    }
}

/// Run `call`, a call of the single-threaded arm that drives the session (`zp_read`,
/// `zp_spin_once`, `zp_send_keep_alive`, `zp_send_join`), as the session's drive allows it: for a
/// session the application drives, refused off its drive thread or from inside its step or a call
/// into its transport, and otherwise run as its step is ([`DriveThread::step`]); for one the
/// library drives, as it is.
#[cfg(not(feature = "multi-thread"))]
pub(crate) fn drive_call<R>(
    drive_thread: Option<&DriveThread>,
    call: impl FnOnce() -> R,
) -> Result<R, ZResult> {
    let Some(drive_thread) = drive_thread else {
        return Ok(call());
    };
    if let Some(code) = drive_thread.refuses_step() {
        return Err(code);
    }
    Ok(drive_thread.step(call))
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

#[cfg(all(test, feature = "config-drive"))]
mod tests {
    use super::*;
    use crate::result::{Z_ERR_NULL, Z_OK};
    use crate::{
        z_config_default, z_config_drop, z_config_loan_mut, z_config_move, z_owned_config_t,
    };

    /// The door refuses a NULL config and a value that is neither drive, and takes both drives (the
    /// application's on the cooperative engine only). Turned red by an unchecked value.
    #[test]
    fn the_drive_door_refuses_what_it_does_not_take() {
        // SAFETY: a config of this frame, dropped once at the end; null is a case the door handles.
        unsafe {
            assert_eq!(zext_config_set_drive(core::ptr::null_mut(), 0), Z_ERR_NULL);
            let mut config: z_owned_config_t = core::mem::zeroed();
            assert_eq!(z_config_default(&mut config), Z_OK);
            let loaned = z_config_loan_mut(&mut config);
            assert_eq!(zext_config_set_drive(loaned, 7), Z_EINVAL);
            assert_eq!(zext_config_set_drive(loaned, ZEXT_DRIVE_LIBRARY), Z_OK);
            assert_eq!(zext_config_set_drive(loaned, ZEXT_DRIVE_APPLICATION), Z_OK);
            z_config_drop(z_config_move(&mut config));
        }
    }

    /// A step is refused off the drive thread and from inside a step, and taken on the drive
    /// thread once the step it was inside has ended, an unwound one too; the close is refused off
    /// the drive thread alone. Turned red by a missing thread check or a step mark left behind.
    #[cfg(feature = "session-step")]
    #[test]
    fn a_step_is_the_drive_threads_and_never_reentered() {
        let drive = DriveThread::bind(
            #[cfg(feature = "app-transport")]
            None,
        )
        .expect("a session over no transport binds nothing");
        assert_eq!(
            drive.refuses_step(),
            None,
            "CONTROL: the drive thread steps"
        );
        assert_eq!(drive.refuses_call(), None);
        assert_eq!(
            drive.step(|| drive.refuses_step()),
            Some(ZEXT_ERR_STEP_REENTERED),
            "a step inside a step"
        );
        assert_eq!(drive.refuses_step(), None, "the mark goes with the step");
        let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            drive.step(|| -> u8 { panic!("a callback of the step unwinds") })
        }));
        assert!(unwound.is_err());
        assert_eq!(drive.refuses_step(), None, "an unwound step leaves no mark");
        let elsewhere = std::thread::scope(|scope| {
            scope
                .spawn(|| (drive.refuses_step(), drive.refuses_call()))
                .join()
                .expect("the other thread")
        });
        assert_eq!(
            elsewhere,
            (
                Some(ZEXT_ERR_NOT_DRIVE_THREAD),
                Some(ZEXT_ERR_NOT_DRIVE_THREAD)
            )
        );
    }

    /// An application-driven open of a config that names no locator, which would wait on a scout,
    /// is refused before anything is asked. Turned red by an open that scouts in the mode.
    #[cfg(feature = "scout")]
    #[test]
    fn an_application_driven_open_that_would_scout_is_refused() {
        use crate::{z_open, z_owned_session_t};
        // SAFETY: a config and a session of this frame; the open consumes the config and writes
        // the null session it refuses.
        unsafe {
            let mut config: z_owned_config_t = core::mem::zeroed();
            assert_eq!(z_config_default(&mut config), Z_OK);
            assert_eq!(
                zext_config_set_drive(z_config_loan_mut(&mut config), ZEXT_DRIVE_APPLICATION),
                Z_OK
            );
            let mut session: z_owned_session_t = core::mem::zeroed();
            assert_eq!(
                z_open(&mut session, z_config_move(&mut config), core::ptr::null()),
                crate::result::ZEXT_ERR_UNSUPPORTED
            );
        }
    }
}

/// Sessions the application drives in the simulated world (`crate::sim_world`), every one stepped
/// from the test's thread, which is their drive thread.
#[cfg(all(
    test,
    feature = "app-transport",
    feature = "peer",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread",
    feature = "connectivity",
    feature = "time-base"
))]
mod world_tests {
    use core::ffi::c_void;
    use core::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use super::*;
    use crate::abi::{z_moved_bytes_t, z_owned_bytes_t};
    use crate::qos::{
        z_congestion_control_t, Z_CONGESTION_CONTROL_BLOCK, Z_CONGESTION_CONTROL_DROP,
    };
    use crate::result::{
        ZEXT_ERR_APP_DRIVEN, Z_ERR_SESSION_CLOSED, Z_ERR_TRANSPORT_TX_FAILED, Z_OK,
    };
    use crate::session::{engine_held, session_handle};
    use crate::session_step::{zext_session_step, zext_session_step_report_t};
    use crate::sim_world::{Node, World, OPENED_BATCH, OPENED_FRAME};

    /// A session's place, carried whole to another thread so its pointer keeps where it may reach.
    #[derive(Clone, Copy)]
    pub(super) struct Place(pub(super) *const z_owned_session_t);

    // SAFETY: the test's session stands until the other thread is joined.
    unsafe impl Send for Place {}

    impl Place {
        pub(super) fn of(node: &Node) -> Self {
            Self(node.place())
        }

        fn session(self) -> *const z_owned_session_t {
            self.0
        }
    }
    use crate::{
        z_close, z_closure_sample, z_closure_sample_move, z_declare_subscriber,
        z_owned_closure_sample_t, z_owned_session_t, z_owned_subscriber_t, z_put,
        z_put_options_default, z_put_options_t, z_session_loan, z_session_loan_mut,
        z_subscriber_drop, z_subscriber_move, z_view_keyexpr_from_str, z_view_keyexpr_loan,
        z_view_keyexpr_t, zp_read_task_is_running, zp_start_read_task,
    };

    /// How many links of `node`'s session are up.
    pub(super) fn faces_up(node: &Node) -> usize {
        // SAFETY: a session of the world's, whose handle stands while the test holds the node.
        unsafe { session_handle(z_session_loan(node.place())) }
            .map_or(0, |handle| engine_held(handle).faces_up())
    }

    /// The writes `node`'s session refused for want of a link since the last take.
    fn writes_not_sent(node: &Node) -> u32 {
        // SAFETY: as in `faces_up`.
        unsafe { session_handle(z_session_loan(node.place())) }
            .map_or(0, |handle| engine_held(handle).take_writes_not_sent())
    }

    /// A put of one byte on `demo/a` on `node`'s session, and what it answered.
    fn put(node: &Node) -> ZResult {
        put_at(Place::of(node))
    }

    /// [`put`] on the session at `at`, from whichever thread calls it.
    pub(super) fn put_at(at: Place) -> ZResult {
        let mut owned = z_owned_bytes_t::null_value();
        // SAFETY: a null payload of this frame, and one byte valid for the call.
        let copied = unsafe { crate::bytes::z_bytes_copy_from_buf(&mut owned, b"v".as_ptr(), 1) };
        assert_eq!(copied, Z_OK);
        put_owned_on(at.session(), owned, None)
    }

    /// A put of `payload` on `demo/a` on `node`'s session under `congestion`, the payload
    /// described where it lies (`z_bytes_from_static_buf`), as a payload past the pools' largest
    /// block is, and what it answered.
    fn put_static(
        node: &Node,
        payload: &'static [u8],
        congestion: z_congestion_control_t,
    ) -> ZResult {
        let mut owned = z_owned_bytes_t::null_value();
        // SAFETY: a null payload of this frame, and bytes that stand for the whole run.
        let described = unsafe {
            crate::platform::z_bytes_from_static_buf(&mut owned, payload.as_ptr(), payload.len())
        };
        assert_eq!(described, Z_OK);
        put_owned(node, owned, Some(congestion))
    }

    /// A put of `owned` on `demo/a` on `node`'s session, under `congestion` or the default
    /// options' congestion control, and what it answered.
    fn put_owned(
        node: &Node,
        owned: z_owned_bytes_t,
        congestion: Option<z_congestion_control_t>,
    ) -> ZResult {
        put_owned_on(node.place(), owned, congestion)
    }

    /// [`put_owned`] on the session at `session`, from whichever thread calls it: a session of
    /// the world's, which stands while the test holds its node.
    fn put_owned_on(
        session: *const z_owned_session_t,
        owned: z_owned_bytes_t,
        congestion: Option<z_congestion_control_t>,
    ) -> ZResult {
        // SAFETY: every pointer is to a live value of this frame or the world's session.
        unsafe {
            let mut key: z_view_keyexpr_t = core::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut key, c"demo/a".as_ptr()), Z_OK);
            let mut payload = z_moved_bytes_t { _this: owned };
            let mut options = core::mem::MaybeUninit::<z_put_options_t>::uninit();
            z_put_options_default(options.as_mut_ptr());
            let mut options = options.assume_init();
            if let Some(congestion) = congestion {
                options.congestion_control = congestion;
            }
            z_put(
                z_session_loan(session),
                z_view_keyexpr_loan(&key),
                &mut payload,
                &options,
            )
        }
    }

    /// The open of an application-driven session returns with no link up and turns nothing; a
    /// put made then is refused with zenoh-pico's code for a write with no transport and counted;
    /// the steps bring the link up, and a put is then taken. The CONTROL is the put once the link
    /// is up. Turned red by an open that waits for the handshake, a write held for later or
    /// dropped as if sent, and a refusal not counted.
    #[test]
    fn an_application_driven_session_refuses_writes_until_its_steps_bring_the_link_up() {
        let world = World::new();
        let listening = world.listening();
        let driven = world.driven();
        assert_eq!(
            faces_up(&driven),
            0,
            "the open returned before the link was up"
        );
        assert_eq!(put(&driven), Z_ERR_TRANSPORT_TX_FAILED);
        assert_eq!(writes_not_sent(&driven), 1, "the refused put is counted");
        world.turns_until("the driven session's link to come up", || {
            faces_up(&driven) == 1
        });
        assert_eq!(put(&driven), Z_OK, "CONTROL: a put with the link up");
        assert_eq!(writes_not_sent(&driven), 0);
        world.end([driven, listening]);
    }

    /// The step report of an application-driven session tells the application what it cannot
    /// see otherwise: the write refused while opening, then the link up, and when to step again.
    /// The CONTROL is the report before the turns, which counts the write and no datagram. Turned
    /// red by a report that leaves out the refused write, counts it twice, or tells nothing due.
    #[test]
    fn the_step_report_tells_the_application_its_link_and_what_was_not_sent() {
        let world = World::new();
        let listening = world.listening();
        let driven = world.driven();
        assert_eq!(put(&driven), Z_ERR_TRANSPORT_TX_FAILED);
        let mut report = zext_session_step_report_t::default();
        // SAFETY: the test's session, on its drive thread, and a report of this frame.
        let stepped = unsafe { zext_session_step(z_session_loan(driven.place()), 0, &mut report) };
        assert_eq!(stepped, Z_OK);
        assert_eq!(
            (report.writes_not_sent, report.sends_not_made),
            (1, 0),
            "CONTROL: the refused put, and no datagram"
        );
        world.turns_until("the driven session's link to come up", || {
            faces_up(&driven) == 1
        });
        // SAFETY: as above.
        let stepped = unsafe { zext_session_step(z_session_loan(driven.place()), 0, &mut report) };
        assert_eq!(stepped, Z_OK);
        assert_eq!(report.faces_up, 1);
        assert_eq!(
            report.writes_not_sent, 0,
            "the refused put is reported once"
        );
        assert!(
            report.next_due_ms > 0 && report.next_due_ms < u32::MAX,
            "a session with its link up is next due by its lease: {report:?}"
        );
        world.end([driven, listening]);
    }

    /// The calls whose work is the drive's own are its drive thread's: a step and a close made on
    /// another thread are refused and leave the session open, the read task is never started, and
    /// the drive thread steps. Turned red by a missing thread check, and by a read task the open
    /// or a start runs for a session the application drives.
    #[test]
    fn an_application_driven_session_is_driven_on_its_drive_thread_alone() {
        let world = World::new();
        let listening = world.listening();
        let driven = world.driven();
        let at = Place::of(&driven);
        let elsewhere = std::thread::scope(|scope| {
            scope
                .spawn(move || {
                    let session = at.session().cast_mut();
                    // SAFETY: the test's session, standing until the thread is joined.
                    unsafe {
                        (
                            zext_session_step(z_session_loan(session), 0, core::ptr::null_mut()),
                            z_close(z_session_loan_mut(session), core::ptr::null()),
                        )
                    }
                })
                .join()
                .expect("the other thread")
        });
        assert_eq!(
            elsewhere,
            (ZEXT_ERR_NOT_DRIVE_THREAD, ZEXT_ERR_NOT_DRIVE_THREAD)
        );
        // SAFETY: the test's session, on its drive thread.
        unsafe {
            assert!(!zp_read_task_is_running(z_session_loan(driven.place())));
            assert_eq!(
                zp_start_read_task(
                    z_session_loan_mut(driven.place().cast_mut()),
                    core::ptr::null()
                ),
                ZEXT_ERR_APP_DRIVEN
            );
            assert!(!zp_read_task_is_running(z_session_loan(driven.place())));
            assert_eq!(
                zext_session_step(z_session_loan(driven.place()), 0, core::ptr::null_mut()),
                Z_OK,
                "CONTROL: the drive thread steps the session the other thread could not close"
            );
        }
        world.end([driven, listening]);
    }
    /// A world of each kind a listener of the program's transport carries: streams, and with the
    /// udp listener datagrams.
    fn worlds() -> Vec<Arc<World>> {
        Vec::from([
            World::new(),
            #[cfg(feature = "udp-listen")]
            World::datagram(),
        ])
    }

    /// One more sample heard, on the counter `context` names.
    unsafe extern "C" fn count_sample(
        _sample: *const crate::pubsub::z_loaned_sample_t,
        context: *mut c_void,
    ) {
        // SAFETY: the counter of the test that declared the subscriber, which stands until the
        // subscriber is let go of.
        unsafe { &*context.cast::<AtomicUsize>() }.fetch_add(1, Ordering::SeqCst);
    }

    /// A subscriber of `demo/a` on `node`'s session, counting what it hears into `heard`, which
    /// stands until the subscriber is let go of.
    pub(super) fn subscribe(node: &Node, heard: &AtomicUsize) -> z_owned_subscriber_t {
        let context = core::ptr::from_ref(heard).cast_mut().cast::<c_void>();
        // SAFETY: every pointer is to a live value of this frame or the node's session; each
        // owned block starts null.
        unsafe {
            let mut key: z_view_keyexpr_t = core::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut key, c"demo/a".as_ptr()), Z_OK);
            let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
            assert_eq!(
                z_closure_sample(&mut closure, Some(count_sample), None, context),
                Z_OK
            );
            let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
            assert_eq!(
                z_declare_subscriber(
                    z_session_loan(node.place()),
                    &mut subscriber,
                    z_view_keyexpr_loan(&key),
                    z_closure_sample_move(&mut closure),
                    core::ptr::null(),
                ),
                Z_OK
            );
            subscriber
        }
    }

    /// A put on each session is heard by a subscriber on the other, the world turning between
    /// puts until one is.
    fn samples_cross(world: &World, one: &Node, other: &Node) {
        for (from, to) in [(one, other), (other, one)] {
            let heard = AtomicUsize::new(0);
            let mut subscriber = subscribe(to, &heard);
            world.turns_until("a put heard across the link", || {
                put(from);
                heard.load(Ordering::SeqCst) > 0
            });
            // SAFETY: the subscriber declared above, let go of once, before its counter.
            unsafe { z_subscriber_drop(z_subscriber_move(&mut subscriber)) };
        }
    }

    /// One step of `node`'s session, on its drive thread, and what it answered.
    fn step(node: &Node) -> ZResult {
        // SAFETY: a session of the world's, on the test's thread, which drives it.
        unsafe { zext_session_step(z_session_loan(node.place()), 0, core::ptr::null_mut()) }
    }

    /// One step of `node`'s session, on its drive thread, and the report it wrote.
    fn step_reported(node: &Node) -> zext_session_step_report_t {
        let mut report = zext_session_step_report_t::default();
        // SAFETY: a session of the world's, on the test's thread, which drives it, and a report
        // of this frame.
        let stepped = unsafe { zext_session_step(z_session_loan(node.place()), 0, &mut report) };
        assert_eq!(stepped, Z_OK);
        report
    }

    /// Whether `node`'s session holds input its next step takes at once.
    fn holds_input(node: &Node) -> bool {
        // SAFETY: as in `faces_up`.
        unsafe { session_handle(z_session_loan(node.place())) }
            .is_some_and(|handle| engine_held(handle).holds_input())
    }

    /// Each put that reaches an application-driven session, the dialling one and the listening
    /// one, a stream and a datagram alike, is handed to its subscriber by the one step made after
    /// it, which leaves no input held and reports the session due by its lease, not at once: a
    /// program that steps when its transport took bytes and again when the report says steps
    /// once a message, as zenoh-pico's read task reads a batch in one pass of its loop. CONTROL:
    /// the step after the run hands nothing more. Turned red by a step that leaves its face
    /// holding input after the batch it read, or a report of a due at once after a read.
    #[test]
    fn a_received_put_is_handed_by_one_step_that_leaves_nothing_due_at_once() {
        const PUTS: usize = 8;
        for world in worlds() {
            let listening = world.listening();
            let driven = world.driven();
            world.turns_until("the driven session's link to come up", || {
                faces_up(&driven) == 1
            });
            for (from, to) in [(&listening, &driven), (&driven, &listening)] {
                let heard = AtomicUsize::new(0);
                let mut subscriber = subscribe(to, &heard);
                world.turns_until("a put heard across the link", || {
                    put(from);
                    heard.load(Ordering::SeqCst) > 0
                });
                world.turns_to_rest();
                heard.store(0, Ordering::SeqCst);
                for n in 1..=PUTS {
                    assert_eq!(put(from), Z_OK);
                    let report = step_reported(to);
                    assert_eq!(
                        heard.load(Ordering::SeqCst),
                        n,
                        "the one step after put {n} hands it"
                    );
                    assert!(!holds_input(to), "no input held after put {n}'s step");
                    assert!(
                        report.next_due_ms > 0,
                        "due at once after put {n}'s step: {report:?}"
                    );
                }
                let _ = step_reported(to);
                assert_eq!(
                    heard.load(Ordering::SeqCst),
                    PUTS,
                    "CONTROL: the step after the run hands nothing more"
                );
                // SAFETY: the subscriber declared above, let go of once, before its counter.
                unsafe { z_subscriber_drop(z_subscriber_move(&mut subscriber)) };
            }
            world.end([driven, listening]);
        }
    }

    /// An application-driven session whose listener the program answers as under way, a stream
    /// listener and a datagram one alike: the open returns, a step lets the listener be, and once
    /// the program reports it up a session dials it, its face comes up on the listener, and
    /// samples cross both ways. The CONTROL is the step before the report. Turned red by an open
    /// that refuses a listener under way (`app_link::Held::opened`), and by a listener never asked
    /// for a connection once it listens (`LinkSupervisor::accept_at` never marking it listening),
    /// whose dial finds no session.
    #[test]
    fn a_listener_the_program_reports_up_after_the_open_takes_a_dial_and_carries_samples() {
        for world in worlds() {
            let listening = world.listening_late();
            assert_eq!(
                step(&listening),
                Z_OK,
                "CONTROL: a step with the listener under way"
            );
            assert_eq!(faces_up(&listening), 0);
            world.report_listen(true);
            let dialling = world.dialling();
            world.turns_until("the dial's face to come up on the listener", || {
                faces_up(&listening) == 1
            });
            samples_cross(&world, &listening, &dialling);
            world.end([dialling, listening]);
        }
    }

    /// An application-driven session whose listener the program answers as under way and then
    /// reports failed, a stream listener and a datagram one alike: the open required the listener
    /// (zenoh-pico's default, `Z_CONFIG_LISTEN_EXIT_ON_FAILURE`), so the step that hears the
    /// failure ends the session and answers zenoh-pico's code for a closed session, as every step
    /// after it does. The CONTROL is the step before the report. Turned red by a failed listener
    /// passed over whatever the open required (`Core::port_refused`), and by a failure no step
    /// judges (`LinkSupervisor::accept_at` reading it as a listener that broke).
    #[test]
    fn a_listener_the_program_reports_failed_after_the_open_ends_the_session() {
        for world in worlds() {
            let listening = world.listening_late();
            assert_eq!(
                step(&listening),
                Z_OK,
                "CONTROL: a step with the listener under way"
            );
            world.report_listen(false);
            assert_eq!(
                step(&listening),
                Z_ERR_SESSION_CLOSED,
                "the listener the open required failed"
            );
            assert_eq!(step(&listening), Z_ERR_SESSION_CLOSED);
            world.end([listening]);
        }
    }

    /// An application-driven session that only listens, a stream listener and a datagram one
    /// alike, takes a write with no face once its listener listens, as zenoh-pico's peer does:
    /// its unicast transport stands with no peer, sends to none and answers OK
    /// (`vendor/zenoh-pico/src/transport/common/tx.c` @
    /// `} else if (!_z_transport_peer_unicast_slist_is_empty(zn->_tp._transport._unicast._peers)) {`),
    /// the transport it sends on being the session's whatever its peers
    /// (`vendor/zenoh-pico/src/transport/transport.c` @
    /// `_z_transport_common_t *_z_transport_get_common(_z_transport_t *zt) {`). It takes one
    /// while its listener is under way too, as no peer reached it on either side of that moment.
    /// The CONTROL is the put of a session whose dial is under way: no transport stands, so it is
    /// refused and counted. Turned red by a write judged by the faces up alone or by the port
    /// that listens (`transport_under` without `LinksSoFar::PortsAlone`), and by a write refused
    /// that is not counted.
    #[test]
    fn a_listener_with_no_face_takes_a_write_before_and_after_it_listens() {
        let unlinked = World::new();
        let dialling = unlinked.driven_dial_late();
        assert_eq!(
            put(&dialling),
            Z_ERR_TRANSPORT_TX_FAILED,
            "CONTROL: a put with the dial under way"
        );
        assert_eq!(
            writes_not_sent(&dialling),
            1,
            "the write refused is counted"
        );
        unlinked.end([dialling]);
        for world in worlds() {
            let listening = world.listening_late();
            assert_eq!(put(&listening), Z_OK, "a put with the listener under way");
            assert_eq!(
                writes_not_sent(&listening),
                0,
                "a write taken is not counted"
            );
            world.report_listen(true);
            assert_eq!(step(&listening), Z_OK);
            assert_eq!(faces_up(&listening), 0, "no session dialled the listener");
            assert_eq!(
                put(&listening),
                Z_OK,
                "a listener that listens is a transport"
            );
            assert_eq!(
                writes_not_sent(&listening),
                0,
                "a write taken is not counted"
            );
            world.end([listening]);
        }
    }

    /// Have the next session `world` opens state that its endpoints are dialled once
    /// (`Z_CONFIG_CONNECT_TIMEOUT_KEY`).
    #[cfg(feature = "unstable-api")]
    fn dials_once_next_open(world: &World) {
        world.configure_next_open(|config| {
            // SAFETY: the config the open is about to consume, loaned, and a C string.
            let told = unsafe {
                crate::zp_config_insert(
                    config,
                    crate::config::Z_CONFIG_CONNECT_TIMEOUT_KEY,
                    c"0".as_ptr(),
                )
            };
            assert_eq!(told, Z_OK);
        });
    }

    /// An application-driven client or peer that states no connect key, whose dial the program
    /// answers as under way and then reports refused, dials again and holds its link: its open
    /// returned before the dial could fail it. Turned red by such a session given the one dial of an
    /// open that waits (`waits_for_links`), which the refusal ends.
    #[test]
    fn a_dial_reported_refused_after_the_open_is_made_again_where_no_key_is_stated() {
        for peer in [false, true] {
            let world = World::new();
            let listening = world.listening();
            if peer {
                world.peer_next_open();
            }
            let driven = world.driven_dial_late();
            world.report_dial_refused();
            assert_eq!(step(&driven), Z_OK, "peer {peer}: the refusal is heard");
            world.turns_until("the link of the dial made again", || faces_up(&driven) == 1);
            world.end([driven, listening]);
        }
    }

    /// An application-driven client whose dial the program answers as under way and then reports
    /// refused (`zext_transport_closed`), and that states its endpoints are dialled once
    /// (`Z_CONFIG_CONNECT_TIMEOUT_KEY`): the open tries none again, so the step that hears
    /// the refusal ends the session and answers zenoh-pico's code for a closed session, as every
    /// step after it does, and the program opens again. The CONTROL is the step before the
    /// report. Turned red by a refused dial no step judges, which leaves the session stepping
    /// with no link and every put refused.
    #[cfg(feature = "unstable-api")]
    #[test]
    fn a_dial_the_program_reports_refused_after_the_open_ends_the_session() {
        let world = World::new();
        dials_once_next_open(&world);
        let driven = world.driven_dial_late();
        assert_eq!(
            step(&driven),
            Z_OK,
            "CONTROL: a step with the dial under way"
        );
        world.report_dial_refused();
        assert_eq!(
            step(&driven),
            Z_ERR_SESSION_CLOSED,
            "the dial the open required was refused"
        );
        assert_eq!(step(&driven), Z_ERR_SESSION_CLOSED);
        world.end([driven]);
    }

    /// An application-driven peer that dials and listens on nothing, whose one dial the program
    /// answers as under way and then reports refused, after as many steps of the session as each
    /// round names, where it states its endpoints are dialled once: the peer's open does not require
    /// them (`Z_CONFIG_CONNECT_EXIT_ON_FAILURE_PEER_DEFAULT`), but with the dial refused it holds no
    /// transport, as zenoh-pico's open of such a peer fails
    /// (`vendor/zenoh-pico/src/net/session.c` @
    /// `_Z_ERROR("Failed to establish primary transport via listen or connect locators");`), so the
    /// step that hears the refusal ends the session and answers zenoh-pico's code for a closed
    /// session, and the program opens again. The CONTROL is each step before the report. Turned
    /// red by a refusal heard at one step and not another, which leaves the session stepping with
    /// nothing due, no link and no dial again.
    #[cfg(feature = "unstable-api")]
    #[test]
    fn a_peers_one_dial_refused_after_any_number_of_steps_ends_the_session() {
        for steps in 0..4 {
            let world = World::new();
            world.peer_next_open();
            dials_once_next_open(&world);
            let driven = world.driven_dial_late();
            for at in 0..steps {
                assert_eq!(
                    step(&driven),
                    Z_OK,
                    "CONTROL: step {at} of {steps} with the dial under way"
                );
            }
            world.report_dial_refused();
            let mut report = zext_session_step_report_t::default();
            // SAFETY: the test's session, on its drive thread, and a report of this frame.
            let heard =
                unsafe { zext_session_step(z_session_loan(driven.place()), 0, &mut report) };
            assert_eq!(
                heard, Z_ERR_SESSION_CLOSED,
                "after {steps} step(s) the refused dial left the peer stepping with nothing: \
                 {report:?}"
            );
            assert_eq!(step(&driven), Z_ERR_SESSION_CLOSED, "after {steps} step(s)");
            world.end([driven]);
        }
    }

    /// The most bytes the program takes in one send of a link that would block
    /// (`World::cap_sends`).
    const SEND_CAP: usize = 16 * 1024;

    /// A sample a frame holds, which the subscribing session reassembles whatever its fragment
    /// bound (`PICO_FRAG_MAX_BYTES`).
    static SMALL_PAYLOAD: [u8; 4_000] = [0x5a; 4_000];

    /// A sample past a frame, sent as a chain of fragments.
    static LARGE_PAYLOAD: [u8; 70_000] = [0xa5; 70_000];

    /// The whole frames a link that has nothing to send takes of puts made with no step between
    /// them: the first, which the program takes whole where its send holds a frame
    /// (`SEND_CAP`), and one in each slot of the link's send ring behind it, each slot holding
    /// one batch at the least (`wz_capi_coop::arena::LINK_TX_SLOTS`).
    fn frames_a_drained_link_takes() -> usize {
        wz_capi_coop::arena::LINK_TX_SLOTS + usize::from(SEND_CAP >= OPENED_FRAME)
    }

    /// As much of [`LARGE_PAYLOAD`] as a link that has nothing to send takes at once in any build
    /// whose program takes a frame in one send: the frames it takes
    /// (`frames_a_drained_link_takes`), with a quarter of them left for the frames' heads.
    fn chain_a_drained_link_takes() -> &'static [u8] {
        let most = frames_a_drained_link_takes() * OPENED_FRAME / 4 * 3;
        &LARGE_PAYLOAD[..most.min(LARGE_PAYLOAD.len())]
    }

    /// A world whose program takes at most `SEND_CAP` bytes a send and then would block until a
    /// later step reports the link writable: a listening session, an application-driven one with
    /// its link to it up, and a subscriber of `demo/a` on the listening one counting into
    /// `heard`, which a put of one byte reached (the CONTROL), the world at rest and `heard`
    /// counted anew.
    fn capped_world(heard: &AtomicUsize) -> (Arc<World>, Node, Node, z_owned_subscriber_t) {
        let world = World::new();
        world.cap_sends(SEND_CAP);
        let listening = world.listening();
        let driven = world.driven();
        world.turns_until("the driven session's link to come up", || {
            faces_up(&driven) == 1
        });
        let subscriber = subscribe(&listening, heard);
        world.turns_until("CONTROL: a put of one byte heard", || {
            put(&driven);
            heard.load(Ordering::SeqCst) > 0
        });
        world.turns_to_rest();
        heard.store(0, Ordering::SeqCst);
        (world, listening, driven, subscriber)
    }

    /// `count` puts of `payload` under `congestion` on `driven`'s drive thread with no step
    /// between them: how many were taken and how many refused. Each returns with nothing waited
    /// for, as a wait there is one for a step only that thread makes, which the world's time,
    /// standing still, ends the run at (`StillClock::read_ns`); each is taken or refused with zenoh-pico's
    /// code for a failed send (`Z_ERR_TRANSPORT_TX_FAILED`), none taken after a refusal, as
    /// nothing drained between them; the puts whose frames the link takes at once
    /// (`frames_a_drained_link_takes`) are taken, and its send ring is passed.
    fn puts_with_no_step(
        driven: &Node,
        payload: &'static [u8],
        congestion: z_congestion_control_t,
        count: usize,
    ) -> (usize, usize) {
        let held = frames_a_drained_link_takes() * OPENED_FRAME / (payload.len() + 64);
        let (mut taken, mut refused) = (0_usize, 0_usize);
        for at in 0..count {
            match put_static(driven, payload, congestion) {
                Z_OK => {
                    assert_eq!(
                        refused, 0,
                        "put {at} under {congestion:?} taken after a refusal with nothing \
                         drained between: the refusal was not the link's bound"
                    );
                    taken += 1;
                }
                Z_ERR_TRANSPORT_TX_FAILED => refused += 1,
                other => panic!("put {at} under {congestion:?} answered {other}"),
            }
        }
        assert!(
            taken >= held,
            "under {congestion:?} {taken} puts taken, where the link's send ring holds {held}"
        );
        assert!(
            refused > 0,
            "{count} puts under {congestion:?} with no step between pass the send ring: one \
             taken that the link had no room for was answered as sent"
        );
        (taken, refused)
    }

    /// An application-driven session puts on its drive thread over a transport that would block,
    /// BLOCK and DROP alike (`capped_world`). A hundred puts of a frame's sample made with no step
    /// between them each return at once, the link's send ring holding what its program has not
    /// taken and the puts past it refused (`puts_with_no_step`); every put taken is heard,
    /// none dropped unseen, and no other. A hundred puts each stepped until heard are all taken.
    /// Turned red by a put of a session its program drives that waits for room
    /// (`Session::until_room` reading the reader alone, `Session::waits_for_no_room`), and
    /// by a DROP put answered as sent that its link had no room for
    /// (`Session::drops_for_room` left `true` there), in every form of the engine's locks:
    /// where the faces share the session's lock (`WZ_COOP_VALUE_LOCKS=off`), a face's leg
    /// (`Session::put_leg`) reads its put droppable by `drops_for_room` too.
    #[test]
    fn an_application_driven_put_on_a_link_that_would_block_waits_for_nothing() {
        for congestion in [Z_CONGESTION_CONTROL_BLOCK, Z_CONGESTION_CONTROL_DROP] {
            let heard = AtomicUsize::new(0);
            let (world, listening, driven, mut subscriber) = capped_world(&heard);
            let (taken, refused) = puts_with_no_step(&driven, &SMALL_PAYLOAD, congestion, 100);
            let all_heard = world.turn_until(|| heard.load(Ordering::SeqCst) == taken);
            assert!(
                all_heard,
                "under {congestion:?} {} of the {taken} puts taken heard ({refused} refused): a \
                 put answered as sent was dropped",
                heard.load(Ordering::SeqCst)
            );
            world.turns_to_rest();
            assert_eq!(
                heard.load(Ordering::SeqCst),
                taken,
                "under {congestion:?} only the puts taken are heard"
            );
            heard.store(0, Ordering::SeqCst);
            for at in 1..=100 {
                assert_eq!(
                    put_static(&driven, &SMALL_PAYLOAD, congestion),
                    Z_OK,
                    "put {at} under {congestion:?}, made with the link drained"
                );
                world.turns_until("the put heard", || heard.load(Ordering::SeqCst) == at);
            }
            // SAFETY: the subscriber declared above, let go of once, before its counter.
            unsafe { z_subscriber_drop(z_subscriber_move(&mut subscriber)) };
            world.end([driven, listening]);
        }
    }

    /// The same for puts of a sample past a frame, each a chain of fragments, BLOCK and DROP
    /// alike: forty made with no step between them each return at once, those the link's send
    /// ring holds taken and the rest refused (`puts_with_no_step`); the session stays up, every step
    /// after them answers `Z_OK` and a put of one byte made once the world rests is heard, so
    /// no chain cut short left the session closing or the stream unread; forty made each with
    /// the world at rest before it are all taken. The subscribing session reassembles no sample
    /// past its fragment bound (`PICO_FRAG_MAX_BYTES`), so no chain is heard here: what reaches
    /// a peer that reassembles one is the larger world's to judge. Turned red by a put that waits
    /// for room, and by a chain past the bound cut as a blocking message's expiry, which closes
    /// the session (`tx-expiry-keeps-session` off).
    #[test]
    fn an_application_driven_chain_on_a_link_that_would_block_waits_for_nothing() {
        let chain = chain_a_drained_link_takes();
        assert!(chain.len() > OPENED_FRAME, "CONTROL: a sample past a frame");
        for congestion in [Z_CONGESTION_CONTROL_BLOCK, Z_CONGESTION_CONTROL_DROP] {
            let heard = AtomicUsize::new(0);
            let (world, listening, driven, mut subscriber) = capped_world(&heard);
            puts_with_no_step(&driven, chain, congestion, 40);
            world.turns_to_rest();
            assert_eq!(
                faces_up(&driven),
                1,
                "under {congestion:?} the link stays up"
            );
            heard.store(0, Ordering::SeqCst);
            world.turns_until("a put of one byte heard after the chains", || {
                put(&driven);
                heard.load(Ordering::SeqCst) > 0
            });
            for at in 1..=40 {
                world.turns_to_rest();
                assert_eq!(
                    put_static(&driven, chain, congestion),
                    Z_OK,
                    "chain {at} under {congestion:?}, made with the link drained"
                );
            }
            world.turns_to_rest();
            assert_eq!(
                faces_up(&driven),
                1,
                "under {congestion:?} the link stays up"
            );
            // SAFETY: the subscriber declared above, let go of once, before its counter.
            unsafe { z_subscriber_drop(z_subscriber_move(&mut subscriber)) };
            world.end([driven, listening]);
        }
    }

    /// The largest put one batch carries, its message's head given room of its own: a put whose
    /// frame is as long as the link's frames are.
    const LARGEST_PUT: usize = OPENED_BATCH - 96;

    static LARGEST_PAYLOAD: [u8; LARGEST_PUT] = [0x3c; LARGEST_PUT];

    /// A link whose program takes nothing holds a whole frame of the largest put one batch carries
    /// whatever the build's send ring, so the first put made with no step is taken; the puts past
    /// the ring are refused with zenoh-pico's code for a failed send, BLOCK and DROP alike, and a
    /// put refused leaves nothing of itself on the link: once the program takes bytes again,
    /// exactly the puts taken are heard, the program takes no byte of the refused one, and the
    /// link stays up. Turned red by a ring that holds no whole frame, by a refused put whose
    /// bytes were written in part, which a peer reads as a broken stream, and by one answered as
    /// sent.
    #[test]
    fn a_link_whose_program_takes_nothing_holds_a_frame_and_refuses_past_its_ring_whole() {
        for congestion in [Z_CONGESTION_CONTROL_BLOCK, Z_CONGESTION_CONTROL_DROP] {
            let heard = AtomicUsize::new(0);
            let (world, listening, driven, mut subscriber) = capped_world(&heard);
            world.cap_sends(0);
            #[cfg(feature = "config-limits")]
            let _ = world.take_carried();
            assert_eq!(
                put_static(&driven, &LARGEST_PAYLOAD, congestion),
                Z_OK,
                "under {congestion:?} the link holds one frame of the largest put"
            );
            let mut taken = 1_usize;
            let refused = loop {
                match put_static(&driven, &LARGEST_PAYLOAD, congestion) {
                    Z_OK => taken += 1,
                    Z_ERR_TRANSPORT_TX_FAILED => break true,
                    other => panic!("a put under {congestion:?} answered {other}"),
                }
                if taken > 4 * wz_capi_coop::arena::LINK_TX_SLOTS {
                    break false;
                }
            };
            assert!(
                refused,
                "under {congestion:?} {taken} puts taken by a program that takes nothing: the \
                 ring was passed with no refusal"
            );
            world.take_sends_whole();
            world.turns_until("the puts taken heard", || {
                heard.load(Ordering::SeqCst) >= taken
            });
            world.turns_to_rest();
            assert_eq!(
                heard.load(Ordering::SeqCst),
                taken,
                "under {congestion:?} only the puts taken are heard"
            );
            #[cfg(feature = "config-limits")]
            {
                let carried = world.take_carried();
                assert!(
                    carried < (taken + 1) * LARGEST_PUT,
                    "under {congestion:?} the program took {carried} bytes for {taken} puts of \
                     {LARGEST_PUT}: bytes of the refused put were written"
                );
            }
            assert_eq!(
                faces_up(&driven),
                1,
                "under {congestion:?} the link stays up"
            );
            // SAFETY: the subscriber declared above, let go of once, before its counter.
            unsafe { z_subscriber_drop(z_subscriber_move(&mut subscriber)) };
            world.end([driven, listening]);
        }
    }

    /// A put made on another thread than an application-driven session's drive thread is taken
    /// and held: the program is not called there, and the put's frame waits in its link's send
    /// ring. The drive thread's next step writes it, and it is heard. The CONTROL is the put of
    /// one byte the world carried before. Turned red by a step that does not write on what its
    /// link's ring owes (`StreamFlow::service` without its writes of what is owed), and by a put
    /// that calls the program off the drive thread.
    #[test]
    fn a_put_made_off_the_drive_thread_is_written_by_the_drive_threads_next_step() {
        let heard = AtomicUsize::new(0);
        let world = World::new();
        let listening = world.listening();
        let driven = world.driven();
        world.turns_until("the driven session's link to come up", || {
            faces_up(&driven) == 1
        });
        let mut subscriber = subscribe(&listening, &heard);
        world.turns_until("CONTROL: a put of one byte heard", || {
            put(&driven);
            heard.load(Ordering::SeqCst) > 0
        });
        world.turns_to_rest();
        heard.store(0, Ordering::SeqCst);
        #[cfg(feature = "config-limits")]
        let _ = world.take_carried();
        let at = Place::of(&driven);
        let answered = std::thread::scope(|scope| {
            scope
                .spawn(move || {
                    let mut owned = z_owned_bytes_t::null_value();
                    // SAFETY: a null payload of this frame, and one byte valid for the call.
                    let copied = unsafe {
                        crate::bytes::z_bytes_copy_from_buf(&mut owned, b"w".as_ptr(), 1)
                    };
                    assert_eq!(copied, Z_OK);
                    put_owned_on(at.session(), owned, None)
                })
                .join()
                .expect("the other thread")
        });
        assert_eq!(answered, Z_OK, "a put off the drive thread is taken, held");
        #[cfg(feature = "config-limits")]
        assert_eq!(
            world.take_carried(),
            0,
            "the program is not called off the drive thread"
        );
        assert_eq!(step(&driven), Z_OK);
        #[cfg(feature = "config-limits")]
        assert!(
            world.take_carried() > 0,
            "the drive thread's next step wrote the held put"
        );
        world.turns_until("the put made off the drive thread heard", || {
            heard.load(Ordering::SeqCst) == 1
        });
        // SAFETY: the subscriber declared above, let go of once, before its counter.
        unsafe { z_subscriber_drop(z_subscriber_move(&mut subscriber)) };
        world.end([driven, listening]);
    }

    /// A put of a chain its link cannot take at once, made again once the world rests each time
    /// it is refused, is taken whole once, BLOCK and DROP alike. What the program does not take
    /// of a put's frames is owed in the link's send ring: the chain is cut at the first
    /// fragment that finds no room, the put refused, and the put made again goes on with the chain
    /// from that fragment (`Session::program_sender`), so the program takes its bytes once,
    /// with the frames' heads. The subscribing session reassembles no sample past its fragment
    /// bound (`PICO_FRAG_MAX_BYTES`), so the chain is judged by the bytes the program takes.
    /// CONTROL: a put of one byte is heard over the link; the first put of the chain is refused.
    /// Turned red by a program-driven send that names no sender, whose chain begins again from
    /// its first fragment on each put and is cut at the same fragment each time, so the put is
    /// never taken.
    #[cfg(feature = "config-limits")]
    #[test]
    fn a_chain_its_link_cannot_take_at_once_is_taken_once_put_again_after_steps() {
        // One put places at most the link's transmit slots and one send of the program; a chain
        // twice that is cut on its first put whatever batch a session opens at, where one of 65535
        // takes a chain of 70,000 whole.
        let placed = OPENED_FRAME * wz_capi_coop::arena::LINK_TX_SLOTS + SEND_CAP;
        let payload: &'static [u8] = if LARGE_PAYLOAD.len() > 2 * placed {
            &LARGE_PAYLOAD
        } else {
            Box::leak(vec![0xa5; 2 * placed].into_boxed_slice())
        };
        let chain = payload.len();
        // The puts of the chain refused past which it never went on: each put places a fragment
        // in each slot of the link's send ring at the least, each fragment past half a frame.
        let puts = chain.div_ceil(wz_capi_coop::arena::LINK_TX_SLOTS * OPENED_FRAME / 2) + 1;
        for congestion in [Z_CONGESTION_CONTROL_BLOCK, Z_CONGESTION_CONTROL_DROP] {
            let heard = AtomicUsize::new(0);
            let world = World::new();
            world.cap_sends(SEND_CAP);
            let listening = world.listening();
            let driven = world.driven();
            world.turns_until("the driven session's link to come up", || {
                faces_up(&driven) == 1
            });
            let mut subscriber = subscribe(&listening, &heard);
            world.turns_until("CONTROL: a put of one byte heard", || {
                put(&driven);
                heard.load(Ordering::SeqCst) > 0
            });
            world.turns_to_rest();
            let _ = world.take_carried();
            let mut refused = 0_usize;
            loop {
                match put_static(&driven, payload, congestion) {
                    Z_OK => break,
                    Z_ERR_TRANSPORT_TX_FAILED => refused += 1,
                    other => panic!("a put of the chain under {congestion:?} answered {other}"),
                }
                assert!(
                    refused < puts,
                    "under {congestion:?} {refused} puts of the chain refused, each made with the \
                     world at rest: the chain never went on where it was cut"
                );
                world.turns_to_rest();
            }
            assert!(
                refused > 0,
                "CONTROL: under {congestion:?} the first put is refused, its chain cut"
            );
            world.turns_to_rest();
            let carried = world.take_carried();
            assert!(
                (chain..chain + chain / 8).contains(&carried),
                "under {congestion:?} the program took {carried} bytes for a chain of {chain} \
                 put {} times: the chain was not sent once",
                refused + 1
            );
            assert_eq!(
                faces_up(&driven),
                1,
                "under {congestion:?} the link stays up"
            );
            // SAFETY: the subscriber declared above, let go of once, before its counter.
            unsafe { z_subscriber_drop(z_subscriber_move(&mut subscriber)) };
            world.end([driven, listening]);
        }
    }

    /// The policy `concurrent-reads` stated on in the config of the next session `world` opens.
    #[cfg(all(
        feature = "config-policy",
        any(
            feature = "link-tasks",
            all(feature = "concurrent-reads", feature = "face-send-places")
        )
    ))]
    fn next_open_reads_concurrently(world: &World) {
        world.configure_next_open(|config| {
            // SAFETY: the config the open is about to consume, loaned, and static texts.
            let stated = unsafe {
                crate::config_policy::zext_config_set_policy(
                    config,
                    c"concurrent-reads".as_ptr(),
                    c"on".as_ptr(),
                )
            };
            assert_eq!(stated, Z_OK, "the build's domain holds it");
        });
    }

    /// A path of the world's locator (`crate::sim_world`'s streams) that asks a receive task of
    /// its own where `receive` is 1 and a lease task where `lease_apart` is 1, stated in the
    /// config of the next session `world` opens.
    #[cfg(feature = "link-tasks")]
    fn next_open_asks_tasks(world: &World, receive: u8, lease_apart: u8) {
        use crate::link_settings::{
            zext_config_set_path, zext_path_tasks_t, ZEXT_DISPATCH_OVERLOAD_BLOCK,
        };
        world.configure_next_open(move |config| {
            let tasks = zext_path_tasks_t {
                struct_size: core::mem::size_of::<zext_path_tasks_t>(),
                reserved_size: [0; 8 - core::mem::size_of::<usize>()],
                receive,
                lease_apart,
                reserved: [0; 5],
                dispatch_bytes: 0,
                dispatch_events: 0,
                dispatch_callbacks: 0,
                dispatch_overload: ZEXT_DISPATCH_OVERLOAD_BLOCK,
            };
            let endpoint = c"tcp/192.0.2.1:7447".as_ptr();
            // SAFETY: the config the open is about to consume, loaned; one endpoint, a static
            // text; the tasks of this frame.
            let stated = unsafe {
                zext_config_set_path(
                    config,
                    c"own-tasks".as_ptr(),
                    &endpoint,
                    1,
                    core::ptr::null(),
                    &tasks,
                )
            };
            assert_eq!(stated, Z_OK, "the build runs a path's tasks");
        });
    }

    /// A session the application drives has one reader, its program's steps on the drive
    /// thread, so a path that asks a receive task of its own, which the session never starts, is
    /// refused at the open as one asked of a session of one reader, `concurrent-reads` stated on
    /// or not. The CONTROL is the same config opened as a session the library drives, which runs
    /// the task with its read task and opens. Turned red by an open that hands the engine the
    /// policy the config states for a session the application drives.
    #[cfg(all(feature = "link-tasks", feature = "config-policy"))]
    #[test]
    fn an_application_driven_open_whose_path_asks_a_receive_task_is_refused() {
        let world = World::new();
        let listening = world.listening();
        next_open_reads_concurrently(&world);
        next_open_asks_tasks(&world, 1, 0);
        let library_driven = world
            .try_dialling_by(|session, config, options| {
                // SAFETY: the open's own arguments, handed on whole.
                unsafe { crate::z_open(session, config, options) }
            })
            .expect("CONTROL: a session the library drives runs the path's receive task");
        next_open_reads_concurrently(&world);
        next_open_asks_tasks(&world, 1, 0);
        assert_eq!(
            world.try_driven().err(),
            Some(crate::result::Z_ERR_CONFIG_INVALID_VALUE),
            "a session the application drives never starts the path's receive task"
        );
        world.end([library_driven, listening]);
    }

    /// A session the application drives starts no read task, and so no task of a path's beside
    /// it: a path that asks a lease task, which a session of one reader runs where the library
    /// drives it, is refused at the open of a session the application drives rather than never
    /// run. The CONTROL is the same config opened as a session the library drives, which opens.
    /// Turned red by an open that takes a path's lease task for a session the application drives.
    #[cfg(feature = "link-tasks")]
    #[test]
    fn an_application_driven_open_whose_path_asks_a_lease_task_is_refused() {
        let world = World::new();
        let listening = world.listening();
        next_open_asks_tasks(&world, 0, 1);
        let library_driven = world
            .try_dialling_by(|session, config, options| {
                // SAFETY: the open's own arguments, handed on whole.
                unsafe { crate::z_open(session, config, options) }
            })
            .expect("CONTROL: a session the library drives runs the path's lease task");
        next_open_asks_tasks(&world, 0, 1);
        assert_eq!(
            world.try_driven().err(),
            Some(crate::result::Z_ERR_CONFIG_INVALID_VALUE),
            "a session the application drives never starts the path's lease task"
        );
        world.end([library_driven, listening]);
    }

    /// A session the application drives opens with one reader whatever its config states of
    /// `concurrent-reads`, so its reads and writes take no reader's seat. The CONTROL is a
    /// session the library drives, opened from the same statement, which reads from several
    /// threads. Turned red by an open that hands the engine the policy the config states for a
    /// session the application drives.
    #[cfg(all(
        feature = "concurrent-reads",
        feature = "config-policy",
        feature = "face-send-places"
    ))]
    #[test]
    fn an_application_driven_session_has_one_reader_whatever_its_config_states() {
        fn one_reader(node: &Node) -> bool {
            // SAFETY: as in `faces_up`.
            unsafe { session_handle(z_session_loan(node.place())) }
                .is_some_and(|handle| engine_held(handle).has_one_reader())
        }
        let world = World::new();
        let listening = world.listening();
        next_open_reads_concurrently(&world);
        let library_driven = world.dialling();
        assert!(
            !one_reader(&library_driven),
            "CONTROL: a session the library drives reads as its policy states"
        );
        next_open_reads_concurrently(&world);
        let driven = world.driven();
        assert!(
            one_reader(&driven),
            "a session the application drives has one reader"
        );
        world.end([driven, library_driven, listening]);
    }
}

#[cfg(all(test, feature = "app-transport", feature = "session-step"))]
mod settle_tests {
    use std::sync::{Arc, Mutex, PoisonError};
    use std::vec::Vec;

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
        std::thread::scope(|scope| {
            scope.spawn(|| transport.release(link));
        });
        link
    }

    /// A close another thread leaves due is made by the drive thread's next step, whatever the
    /// step did, and once. Turned red by a step that leaves it to a wait of the links, which a step
    /// of no wait or a refused one does not make.
    #[test]
    fn a_step_makes_the_close_another_thread_left_due() {
        let (closes, transport) = bindable();
        let drive = DriveThread::bind(Some(&transport)).expect("the transport names the opener");
        let link = released_elsewhere(&drive, &transport);
        assert!(
            closes.made().is_empty(),
            "CONTROL: another thread may not call the program"
        );
        drive.step(|| ());
        assert_eq!(closes.made(), [link]);
        drive.step(|| ());
        assert_eq!(closes.made(), [link], "made once");
    }

    /// The body of a step starts with what another thread left due already made, so no wait or
    /// write of the step owes the program a call first. Turned red by a step that makes it only
    /// on its way out.
    #[test]
    fn a_step_body_starts_with_nothing_due() {
        let (closes, transport) = bindable();
        let drive = DriveThread::bind(Some(&transport)).expect("the transport names the opener");
        let link = released_elsewhere(&drive, &transport);
        assert_eq!(drive.step(|| closes.made()), [link], "made before the body");
        assert!(
            !transport.with(|table| table.owes_calls()),
            "the transport owes nothing after"
        );
    }

    /// A step that fails, as one of a closed session does, and one that unwinds each make the
    /// close another thread left due while they ran. Turned red by a settle made only on a step's
    /// way out with its answer.
    #[test]
    fn a_step_that_fails_or_unwinds_still_makes_what_is_due() {
        let (closes, transport) = bindable();
        let drive = DriveThread::bind(Some(&transport)).expect("the transport names the opener");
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
    }
}

/// Sessions the application drives in the single-threaded arm, in the simulated world
/// (`crate::sim_world`): its calls that drive a session are the drive thread's alone, and another
/// thread's put, made in turn, goes out at the drive thread's next step.
#[cfg(all(
    test,
    not(feature = "multi-thread"),
    feature = "app-transport",
    feature = "peer",
    feature = "session-step",
    feature = "config-drive",
    feature = "connectivity",
    feature = "time-base"
))]
mod one_thread_world_tests {
    use core::ffi::c_void;
    use core::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::abi::{z_moved_bytes_t, z_owned_bytes_t};
    use crate::result::Z_OK;
    use crate::session::{engine_held, session_handle};
    use crate::session_step::zext_session_step;
    use crate::sim_world::{Node, World};

    /// A session's place, carried whole to another thread so its pointer keeps where it may reach.
    #[derive(Clone, Copy)]
    pub(super) struct Place(pub(super) *const z_owned_session_t);

    // SAFETY: the test's session stands until the other thread is joined.
    unsafe impl Send for Place {}

    impl Place {
        pub(super) fn of(node: &Node) -> Self {
            Self(node.place())
        }

        fn session(self) -> *const z_owned_session_t {
            self.0
        }
    }
    use crate::{
        z_close, z_closure_sample, z_closure_sample_move, z_declare_subscriber,
        z_owned_closure_sample_t, z_owned_session_t, z_owned_subscriber_t, z_put, z_session_loan,
        z_session_loan_mut, z_subscriber_drop, z_subscriber_move, z_view_keyexpr_from_str,
        z_view_keyexpr_loan, z_view_keyexpr_t, zp_read, zp_send_join, zp_send_keep_alive,
        zp_spin_once,
    };

    /// How many links of `node`'s session are up.
    pub(super) fn faces_up(node: &Node) -> usize {
        // SAFETY: a session of the world's, whose handle stands while the test holds the node.
        unsafe { session_handle(z_session_loan(node.place())) }
            .map_or(0, |handle| engine_held(handle).faces_up())
    }

    /// A put of one byte on `demo/a` on the session at `at`, and what it answered.
    pub(super) fn put_at(at: Place) -> ZResult {
        let session = at.session();
        // SAFETY: a session of the world's, standing for the call; every other pointer is to a
        // value of this frame.
        unsafe {
            let mut owned = z_owned_bytes_t::null_value();
            assert_eq!(
                crate::bytes::z_bytes_copy_from_buf(&mut owned, b"v".as_ptr(), 1),
                Z_OK
            );
            let mut key: z_view_keyexpr_t = core::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut key, c"demo/a".as_ptr()), Z_OK);
            let mut payload = z_moved_bytes_t { _this: owned };
            z_put(
                z_session_loan(session),
                z_view_keyexpr_loan(&key),
                &mut payload,
                core::ptr::null(),
            )
        }
    }

    /// One more sample heard, on the counter `context` names.
    unsafe extern "C" fn count_sample(
        _sample: *const crate::pubsub::z_loaned_sample_t,
        context: *mut c_void,
    ) {
        // SAFETY: the counter of the test that declared the subscriber, which stands until the
        // subscriber is let go of.
        unsafe { &*context.cast::<AtomicUsize>() }.fetch_add(1, Ordering::SeqCst);
    }

    /// A subscriber of `demo/a` on `node`'s session, counting what it hears into `heard`, which
    /// stands until the subscriber is let go of.
    pub(super) fn subscribe(node: &Node, heard: &AtomicUsize) -> z_owned_subscriber_t {
        let context = core::ptr::from_ref(heard).cast_mut().cast::<c_void>();
        // SAFETY: every pointer is to a live value of this frame or the node's session; each
        // owned block starts null.
        unsafe {
            let mut key: z_view_keyexpr_t = core::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut key, c"demo/a".as_ptr()), Z_OK);
            let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
            assert_eq!(
                z_closure_sample(&mut closure, Some(count_sample), None, context),
                Z_OK
            );
            let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
            assert_eq!(
                z_declare_subscriber(
                    z_session_loan(node.place()),
                    &mut subscriber,
                    z_view_keyexpr_loan(&key),
                    z_closure_sample_move(&mut closure),
                    core::ptr::null(),
                ),
                Z_OK
            );
            subscriber
        }
    }

    /// The six calls of the single-threaded arm that drive a session, made on the thread whose
    /// session lies at `at`: the codes of the step, the read, the keep-alive, the join and the
    /// close, and what the spin answered.
    fn drive_calls(at: Place) -> ([ZResult; 5], bool) {
        let session = at.session().cast_mut();
        // SAFETY: a session of the world's, standing for the calls, one at a time.
        unsafe {
            let codes = [
                zext_session_step(z_session_loan(session), 0, core::ptr::null_mut()),
                zp_read(z_session_loan(session), core::ptr::null()),
                zp_send_keep_alive(z_session_loan(session), core::ptr::null()),
                zp_send_join(z_session_loan(session), core::ptr::null()),
                z_close(z_session_loan_mut(session), core::ptr::null()),
            ];
            (codes, zp_spin_once(z_session_loan(session)))
        }
    }

    /// Each call that drives an application-driven session is refused on another thread, the
    /// spin answering false, and the session is left open and stepped by its drive thread. The
    /// CONTROL is the drive thread's step, read, keep-alive and spin after it. Turned red by any
    /// of the six reaching the session off the drive thread (`drive_call`, the close's
    /// `refuses_call`, the step's `refuses_step`).
    #[test]
    fn the_calls_that_drive_a_session_are_refused_off_its_drive_thread() {
        let world = World::new();
        let listening = world.listening();
        let driven = world.driven();
        world.turns_until("the driven session's link to come up", || {
            faces_up(&driven) == 1
        });
        let at = Place::of(&driven);
        let elsewhere = std::thread::scope(|scope| {
            scope
                .spawn(move || drive_calls(at))
                .join()
                .expect("the other thread")
        });
        assert_eq!(elsewhere, ([ZEXT_ERR_NOT_DRIVE_THREAD; 5], false));
        assert_eq!(
            faces_up(&driven),
            1,
            "the refused close left the session open"
        );
        let session = driven.place();
        // SAFETY: the test's session, on its drive thread.
        unsafe {
            assert_eq!(
                zext_session_step(z_session_loan(session), 0, core::ptr::null_mut()),
                Z_OK,
                "CONTROL: the drive thread steps"
            );
            assert_ne!(
                zp_read(z_session_loan(session), core::ptr::null()),
                ZEXT_ERR_NOT_DRIVE_THREAD,
                "CONTROL: the drive thread reads"
            );
            assert_eq!(
                zp_send_keep_alive(z_session_loan(session), core::ptr::null()),
                Z_OK,
                "CONTROL: the drive thread keeps the link alive"
            );
            assert!(
                zp_spin_once(z_session_loan(session)),
                "CONTROL: the drive thread spins"
            );
        }
        world.end([driven, listening]);
    }

    /// Two sessions of one thread, each stepped in its turn, hear each other's puts over a pair of
    /// datagram links as over a stream's, the CONTROL: nothing but the steps reads or answers, the
    /// dial's handshake among them. Turned red by a datagram link that waits for a thread of its own.
    #[cfg(feature = "udp-listen")]
    #[test]
    fn puts_cross_a_datagram_pair_as_a_streams_by_steps_alone() {
        for world in [World::new(), World::datagram()] {
            let listening = world.listening();
            let driven = world.driven();
            world.turns_until("both ends of the link to come up", || {
                faces_up(&driven) == 1 && faces_up(&listening) == 1
            });
            for (from, to) in [(&driven, &listening), (&listening, &driven)] {
                let heard = AtomicUsize::new(0);
                let mut subscriber = subscribe(to, &heard);
                world.turns_until("a put heard across the link", || {
                    put_at(Place::of(from));
                    heard.load(Ordering::SeqCst) > 0
                });
                // SAFETY: the subscriber declared above, let go of once, before its counter.
                unsafe { z_subscriber_drop(z_subscriber_move(&mut subscriber)) };
            }
            world.end([driven, listening]);
        }
    }

    /// A put another thread makes in turn with the drive thread is taken and held: no byte of it
    /// reaches the program's transport there, so the listener hears nothing, however often it
    /// is stepped, until the drive thread's step writes it. The CONTROL is the listener's steps
    /// before the drive thread's. Turned red by a put refused off the drive thread, and by one
    /// sent from the thread that made it.
    #[test]
    fn a_put_made_in_turn_on_another_thread_goes_out_at_the_next_step() {
        let world = World::new();
        let listening = world.listening();
        let driven = world.driven();
        world.turns_until("the driven session's link to come up", || {
            faces_up(&driven) == 1
        });
        let heard = AtomicUsize::new(0);
        let mut subscriber = subscribe(&listening, &heard);
        world.turns_until("the subscriber to be told to the driven session", || {
            put_at(Place::of(&driven));
            heard.load(Ordering::SeqCst) > 0
        });
        // Every put of the drive thread's heard before the one of the other thread is made.
        world.turns_to_rest();
        heard.store(0, Ordering::SeqCst);
        let at = Place::of(&driven);
        let put = std::thread::scope(|scope| {
            scope
                .spawn(move || put_at(at))
                .join()
                .expect("the other thread")
        });
        assert_eq!(put, Z_OK, "the put is taken off the drive thread");
        for _ in 0..4 {
            // SAFETY: the listening session, which the library drives, stepped from the test.
            let stepped = unsafe {
                zext_session_step(z_session_loan(listening.place()), 0, core::ptr::null_mut())
            };
            assert_eq!(stepped, Z_OK);
        }
        assert_eq!(
            heard.load(Ordering::SeqCst),
            0,
            "CONTROL: nothing of the put left the other thread"
        );
        world.turns_until("the held put to be heard", || {
            heard.load(Ordering::SeqCst) > 0
        });
        assert_eq!(heard.load(Ordering::SeqCst), 1, "the put went out once");
        // SAFETY: the subscriber declared above, let go of once, before its counter.
        unsafe { z_subscriber_drop(z_subscriber_move(&mut subscriber)) };
        world.end([driven, listening]);
    }
}

/// Two sessions over one transport of the program's, in the simulated world (`crate::sim_world`),
/// each driven by the application or by the library, in every order they can open in: each speaks
/// with the node it dialled as it would over a transport of its own.
#[cfg(all(
    test,
    feature = "app-transport",
    feature = "peer",
    feature = "session-step",
    feature = "config-drive",
    feature = "connectivity",
    feature = "time-base"
))]
mod shared_transport_tests {
    use core::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    #[cfg(not(feature = "multi-thread"))]
    use super::one_thread_world_tests::{faces_up, put_at, subscribe, Place};
    #[cfg(feature = "multi-thread")]
    use super::world_tests::{faces_up, put_at, subscribe, Place};
    use crate::result::Z_OK;
    use crate::sim_world::{Hand, Node, World};
    use crate::{z_subscriber_drop, z_subscriber_move};

    /// A program's stack that joins every group it is asked to and takes what is sent on it.
    #[cfg(feature = "multicast-transport")]
    mod groups {
        use core::ffi::{c_char, c_void, CStr};
        use core::sync::atomic::{AtomicUsize, Ordering};

        use crate::app_transport::{
            zext_config_set_transport, zext_link_kind_t, zext_link_result_t, zext_link_t,
            zext_loaned_transport_t, zext_owned_transport_t, zext_transport_new_in,
            zext_transport_storage_size, zext_transport_t, ZEXT_LINK_OK,
        };
        use crate::config::Z_CONFIG_LISTEN_KEY;
        use crate::drive_mode::{zext_config_set_drive, ZEXT_DRIVE_APPLICATION};
        use crate::result::Z_OK;
        use crate::session_step::{zext_session_step, zext_session_step_report_t};
        use crate::{
            z_config_default, z_config_loan_mut, z_config_move, z_open, z_owned_config_t,
            z_owned_session_t, z_session_loan, zp_config_insert,
        };
        use wz_host_test_support::program_storage::ProgramStorage;

        unsafe extern "C" fn join(
            _: *mut c_void,
            _: zext_link_t,
            _: zext_link_kind_t,
            _: *const c_char,
        ) -> zext_link_result_t {
            ZEXT_LINK_OK
        }

        /// Counts the puts on `demo/a` it takes on the counter `sent` names.
        unsafe extern "C" fn send(
            sent: *mut c_void,
            _: zext_link_t,
            data: *const u8,
            len: usize,
            written: *mut usize,
        ) -> zext_link_result_t {
            // SAFETY: the counter the transport was made with, the datagram and the session's
            // out-parameter, each good for the call.
            let (sent, datagram) = unsafe {
                *written = len;
                let sent = &*sent.cast::<AtomicUsize>();
                (sent, core::slice::from_raw_parts(data, len))
            };
            let puts = datagram.windows(6).filter(|key| key == b"demo/a").count();
            sent.fetch_add(puts, Ordering::SeqCst);
            ZEXT_LINK_OK
        }

        unsafe extern "C" fn close(_: *mut c_void, _: zext_link_t) {}

        /// A transport over the stack, which counts the puts it takes on `sent`.
        pub(super) fn transport(sent: &'static AtomicUsize) -> zext_owned_transport_t {
            let calls = zext_transport_t {
                struct_size: core::mem::size_of::<zext_transport_t>(),
                context: core::ptr::from_ref(sent).cast_mut().cast(),
                open: Some(join),
                send: Some(send),
                close: Some(close),
                drained: None,
                drop: None,
                datagram_facts: 0,
                reserved: [0; core::mem::size_of::<usize>() - 4],
            };
            let storage = ProgramStorage::leaked(zext_transport_storage_size);
            // SAFETY: a slot whose zeroes are its null, a storage nothing else is given and a whole
            // table.
            unsafe {
                let mut this: zext_owned_transport_t = core::mem::zeroed();
                assert_eq!(
                    zext_transport_new_in(&mut this, storage.at(), storage.bytes(), &calls),
                    Z_OK
                );
                this
            }
        }

        /// A session of the group `locator` names, over `transport`, that this thread drives.
        pub(super) fn joined(
            transport: *const zext_loaned_transport_t,
            locator: &CStr,
        ) -> z_owned_session_t {
            // SAFETY: every pointer is to a live value of this frame or the test's transport, and
            // the open consumes the config.
            unsafe {
                let mut config: z_owned_config_t = core::mem::zeroed();
                assert_eq!(z_config_default(&mut config), Z_OK);
                let stated = z_config_loan_mut(&mut config);
                assert_eq!(
                    zp_config_insert(stated, Z_CONFIG_LISTEN_KEY, locator.as_ptr()),
                    Z_OK
                );
                assert_eq!(zext_config_set_transport(stated, transport), Z_OK);
                assert_eq!(zext_config_set_drive(stated, ZEXT_DRIVE_APPLICATION), Z_OK);
                let mut session: z_owned_session_t = core::mem::zeroed();
                assert_eq!(
                    z_open(&mut session, z_config_move(&mut config), core::ptr::null()),
                    Z_OK
                );
                session
            }
        }

        /// What `session`'s step reports of the datagrams not sent.
        pub(super) fn not_made(session: &z_owned_session_t) -> u32 {
            let mut report = zext_session_step_report_t::default();
            // SAFETY: the test's session, on its drive thread, and a report of this frame.
            let stepped = unsafe { zext_session_step(z_session_loan(session), 0, &mut report) };
            assert_eq!(stepped, Z_OK);
            assert_eq!(report.faces_up, 1, "the group is joined");
            report.sends_not_made
        }

        /// How many messages `session`'s group lost.
        #[cfg(feature = "link-facts")]
        pub(super) fn lost(session: &z_owned_session_t) -> u64 {
            use crate::link_facts::{zext_session_get_links, zext_session_links_t};

            let mut links = zext_session_links_t::default();
            // SAFETY: the test's session, and a struct of this frame.
            let read = unsafe { zext_session_get_links(z_session_loan(session), &mut links) };
            assert_eq!(read, Z_OK);
            links.counts.messages_lost_this_life
        }
    }

    /// More puts of a byte than a batch of a group holds.
    #[cfg(feature = "multicast-transport")]
    const PAST_A_BATCH: usize = 400;

    /// The puts a session took off its drive thread for a group, more than its link holds, leave in
    /// that session's next step, two sessions over one transport stepped in either order: no report
    /// tells a datagram lost, and the puts it refused are lost in its own count alone. CONTROL: none
    /// leaves before that step, and some are refused. Turned red by a group's link that keeps nothing
    /// for the step (`AppGroupSocket::new`), or by a loss counted for the transport's every session.
    #[cfg(feature = "multicast-transport")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the open reads the host's clock and entropy, which the interpreter does not have"
    )]
    fn the_puts_a_group_took_off_the_drive_thread_leave_in_its_sessions_step() {
        use crate::app_transport::{zext_transport_drop, zext_transport_loan, zext_transport_move};
        use crate::{z_session_drop, z_session_move};

        for puts_first in [true, false] {
            let sent: &'static AtomicUsize = Box::leak(Box::default());
            let mut transport = groups::transport(sent);
            // SAFETY: the test's transport, which stands past its sessions.
            let over = unsafe { zext_transport_loan(&transport) };
            let mut puts = groups::joined(over, c"udp/239.1.2.3:7447#iface=wire0");
            let mut other = groups::joined(over, c"udp/239.1.2.4:7448#iface=wire0");
            let sessions = [&puts, &other];
            assert_eq!(sessions.map(groups::not_made), [0, 0], "CONTROL");
            let at = Place(&puts);
            let answers: Vec<_> =
                Hand::nth(0).run(|| (0..PAST_A_BATCH).map(|_| put_at(at)).collect());
            let took = answers.iter().filter(|answer| **answer == Z_OK).count();
            assert!((1..PAST_A_BATCH).contains(&took), "CONTROL: {took}");
            let refused = crate::result::Z_ERR_TRANSPORT_TX_FAILED;
            assert!(
                answers[took..].iter().all(|answer| *answer == refused),
                "{answers:?}"
            );
            assert_eq!(sent.load(Ordering::SeqCst), 0, "CONTROL: none left yet");
            let told = if puts_first {
                sessions.map(groups::not_made)
            } else {
                let other = groups::not_made(&other);
                [groups::not_made(&puts), other]
            };
            assert_eq!(told, [0, 0], "the one that puts steps first: {puts_first}");
            assert_eq!(
                sent.load(Ordering::SeqCst),
                took,
                "{puts_first}: {answers:?}"
            );
            assert_eq!(sessions.map(groups::not_made), [0, 0], "CONTROL");
            #[cfg(feature = "link-facts")]
            {
                let refused = u64::try_from(PAST_A_BATCH - took).expect("a count of the test's");
                assert_eq!(sessions.map(groups::lost), [refused, 0]);
            }
            // SAFETY: the test's sessions and its own reference, each dropped once.
            unsafe {
                z_session_drop(z_session_move(&mut other));
                z_session_drop(z_session_move(&mut puts));
                zext_transport_drop(zext_transport_move(&mut transport));
            }
        }
    }

    /// Who drives a session.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Drive {
        Application,
        Library,
    }

    /// The puts each session makes, and the node they dialled.
    const PUTS: usize = 4;

    /// A session of the pair, and the thread that puts on it where that is not the test's.
    struct Member {
        node: Node,
        puts_on: Option<Hand>,
    }

    impl Member {
        /// The session's put, on the thread that puts on it, and what it answered.
        fn put(&self) -> crate::result::ZResult {
            let at = Place::of(&self.node);
            match self.puts_on {
                Some(hand) => hand.run(|| put_at(at)),
                None => put_at(at),
            }
        }
    }

    /// Every put of `members` that answered `Z_OK` is heard by the listening node, and every put of
    /// the listening node by each member, the world turned to its rest after each round of them. What
    /// a round did not carry ends them there, as a put after a lost one waits for its room.
    fn carries(world: &World, listening: &Node, members: &[Member]) -> Result<(), String> {
        let heard = AtomicUsize::new(0);
        let came: Vec<AtomicUsize> = members.iter().map(|_| AtomicUsize::new(0)).collect();
        let mut subscribers = vec![subscribe(listening, &heard)];
        subscribers.extend(
            members
                .iter()
                .zip(&came)
                .map(|(member, came)| subscribe(&member.node, came)),
        );
        // Each side is told the other's subscriber.
        let _ = world.turn_until(|| world.rests());
        let said = (1..=PUTS).try_for_each(|round| {
            let took = members.iter().filter(|member| member.put() == Z_OK).count();
            assert_eq!(put_at(Place::of(listening)), Z_OK);
            let _ = world.turn_until(|| world.rests());
            let heard = heard.load(Ordering::SeqCst);
            let came: Vec<_> = came
                .iter()
                .map(|came| came.load(Ordering::SeqCst))
                .collect();
            let all = took == members.len()
                && heard == round * members.len()
                && came.iter().all(|&came| came == round);
            all.then_some(()).ok_or_else(|| {
                format!(
                    "round {round}: {took} of {} puts answered 0, {heard} heard in all, and of the \
                     node's the sessions heard {came:?}",
                    members.len()
                )
            })
        });
        for mut subscriber in subscribers {
            // SAFETY: the subscriber declared above, let go of once, before its counter.
            unsafe { z_subscriber_drop(z_subscriber_move(&mut subscriber)) };
        }
        said
    }

    /// The session `drive` drives, opened over the transport of `members`' first and joined to
    /// them once its link is up. Where the arm has threads, the library's is read on a thread of its
    /// own, as its read task is; where it is `apart`, it is opened and put on there too, and one
    /// the application drives is driven there.
    fn joins(
        world: &Arc<World>,
        members: &mut Vec<Member>,
        drive: Drive,
        apart: bool,
    ) -> Result<(), String> {
        let driven = drive == Drive::Application;
        let hand = cfg!(feature = "multi-thread").then(|| Hand::nth(members.len()));
        let puts_on = hand.filter(|_| apart);
        let steps_on = hand.filter(|_| apart || !driven);
        let over = members.first().map(|member| &member.node);
        let node = world
            .try_dialling_over(over, driven, puts_on, steps_on)
            .map_err(|code| format!("the open answered {code}"))?;
        members.push(Member { node, puts_on });
        let up = world.turn_until(|| members.iter().all(|member| faces_up(&member.node) == 1));
        up.then_some(())
            .ok_or_else(|| String::from("a link is not up"))
    }

    /// The pair in the order of `drives`, on the test's thread or, where `apart`, on two: the
    /// library's sessions, or the second of two of the application's, on one of their own. What
    /// went wrong, if anything did.
    fn pair(drives: [Drive; 2], apart: bool) -> Result<(), String> {
        let [first, second] = drives.map(|drive| apart && drive == Drive::Library);
        let second = second || (apart && drives == [Drive::Application; 2]);
        let world = World::new();
        let listening = world.listening();
        let mut members = Vec::new();
        let said = joins(&world, &mut members, drives[0], first)
            .and_then(|()| carries(&world, &listening, &members))
            .map_err(|wrong| format!("CONTROL: the first alone: {wrong}"))
            .and_then(|()| joins(&world, &mut members, drives[1], second))
            .and_then(|()| carries(&world, &listening, &members));
        let nodes = members.into_iter().map(|member| member.node);
        world.end(nodes.chain([listening]));
        said
    }

    /// Whoever drives each of two sessions over one transport, whichever of them opens first, both
    /// opens stand, every put either answers `Z_OK` to is heard by the node it dialled, and each
    /// hears every put of that node's. CONTROL: the first, alone, does both.
    fn speaks(drives: [Drive; 2], apart: bool) {
        assert_eq!(pair(drives, apart), Ok(()));
    }

    #[test]
    fn the_librarys_session_opens_beside_the_applications() {
        speaks([Drive::Application, Drive::Library], false);
    }

    #[test]
    fn the_applications_session_opens_beside_the_librarys() {
        speaks([Drive::Library, Drive::Application], false);
    }

    #[test]
    fn two_sessions_of_the_library_share_a_transport() {
        speaks([Drive::Library; 2], false);
    }

    #[test]
    fn two_sessions_of_the_application_share_a_transport() {
        speaks([Drive::Application; 2], false);
    }

    #[cfg(feature = "multi-thread")]
    #[test]
    fn the_librarys_session_opens_beside_the_applications_on_its_own_thread() {
        speaks([Drive::Application, Drive::Library], true);
    }

    #[cfg(feature = "multi-thread")]
    #[test]
    fn the_applications_session_opens_beside_the_librarys_of_its_own_thread() {
        speaks([Drive::Library, Drive::Application], true);
    }

    #[cfg(feature = "multi-thread")]
    #[test]
    fn two_sessions_of_the_library_share_a_transport_from_two_threads() {
        speaks([Drive::Library; 2], true);
    }

    #[cfg(feature = "multi-thread")]
    #[test]
    fn two_sessions_of_the_application_share_a_transport_from_two_threads() {
        speaks([Drive::Application; 2], true);
    }
}
