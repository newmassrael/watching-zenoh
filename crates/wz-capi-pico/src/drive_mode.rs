// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext_config_set_drive`: how the session a config opens is driven, chosen at the open, and the
//! drive thread of a session the application drives.
//!
//! A door wz has and zenoh-pico does not, declared in `zext.h` beside `zext_session_step`, in the
//! multi-threaded arm whose read task it rules out. A session is driven by the library (the read
//! task, as before: the default) or by the application (`docs/design/app-driven-session.md`).
//! Driven by the application, the session starts no read task whatever the open's options say,
//! and the thread that opened it is its drive thread: every call into the program's transport is
//! made on it (`wz_session_core::app_transport`, the transport bound to it), and the calls whose
//! work is the drive's own (a step, the close) are refused on any other thread. The open only
//! begins its dial, the steps complete the handshake, and a write made while no link is up is
//! refused and counted (`wz_capi_coop::OpenUntil::DialBegun`).

#[cfg(all(not(feature = "engine-tokio"), feature = "app-transport"))]
use alloc::sync::Arc;
#[cfg(all(not(feature = "engine-tokio"), feature = "session-step"))]
use core::sync::atomic::{AtomicBool, Ordering};

#[cfg(all(not(feature = "engine-tokio"), feature = "app-transport"))]
use wz_session_core::app_transport::{AppTransport, DriveRefused};

#[cfg(feature = "config-drive")]
use crate::abi::z_loaned_config_t;
#[cfg(all(not(feature = "engine-tokio"), feature = "config-drive"))]
use crate::config::ConfigState;
#[cfg(feature = "config-drive")]
use crate::ffi::guarded;
#[cfg(any(not(feature = "engine-tokio"), feature = "config-drive"))]
use crate::result::ZResult;
#[cfg(not(feature = "engine-tokio"))]
use crate::result::ZEXT_ERR_NOT_DRIVE_THREAD;
#[cfg(all(not(feature = "engine-tokio"), feature = "session-step"))]
use crate::result::ZEXT_ERR_STEP_REENTERED;
#[cfg(all(feature = "engine-tokio", feature = "config-drive"))]
use crate::result::ZEXT_ERR_UNSUPPORTED;
#[cfg(feature = "config-drive")]
use crate::result::{Z_EINVAL, Z_ERR_NULL, Z_OK};

/// How a session is driven (`zext_config_set_drive`).
pub type zext_drive_t = u8;
/// The library's read task drives the session: the default.
pub const ZEXT_DRIVE_LIBRARY: zext_drive_t = 0;
/// The application steps the session on the thread that opened it, and nothing else does.
pub const ZEXT_DRIVE_APPLICATION: zext_drive_t = 1;

/// How the session a config opens is driven, as the config keeps it.
#[cfg(any(not(feature = "engine-tokio"), feature = "config-drive"))]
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
    fn of(drive: zext_drive_t) -> Option<Self> {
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
    guarded(|| {
        if config.is_null() || (*config).handle.is_null() {
            return Z_ERR_NULL;
        }
        let Some(drive) = Drive::of(drive) else {
            return Z_EINVAL;
        };
        #[cfg(feature = "engine-tokio")]
        {
            match drive {
                Drive::Library => Z_OK,
                Drive::Application => ZEXT_ERR_UNSUPPORTED,
            }
        }
        #[cfg(not(feature = "engine-tokio"))]
        {
            let state = &mut *((*config).handle as *mut ConfigState);
            state.drive = drive;
            Z_OK
        }
    })
}

/// The drive thread of a session the application drives: the thread that opened it, and the
/// program's transport bound to it for as long as the session holds this.
#[cfg(not(feature = "engine-tokio"))]
pub(crate) struct DriveThread {
    /// The opening thread's word (`wz_platform::os::current_word`).
    word: usize,
    /// The program's transport the session opened over, bound to `word` by this session.
    #[cfg(feature = "app-transport")]
    transport: Option<Arc<AppTransport>>,
    /// Whether a step of the session is under way, on the drive thread.
    #[cfg(feature = "session-step")]
    stepping: AtomicBool,
}

#[cfg(not(feature = "engine-tokio"))]
impl DriveThread {
    /// The calling thread as the drive thread of a session about to open, over `transport` when
    /// the config hands it one, which is bound to this thread first: refused with
    /// `ZEXT_ERR_NOT_DRIVE_THREAD` when another thread holds the transport's binding.
    pub(crate) fn bind(
        #[cfg(feature = "app-transport")] transport: Option<&Arc<AppTransport>>,
    ) -> Result<Self, ZResult> {
        let word = wz_platform::os::current_word();
        #[cfg(feature = "app-transport")]
        if let Some(transport) = transport {
            match transport.bind_drive() {
                Ok(_) => {}
                Err(DriveRefused::OtherThread) => return Err(ZEXT_ERR_NOT_DRIVE_THREAD),
                // The pico transport is always made with the reader of the calling thread.
                Err(DriveRefused::NoThread) => return Err(crate::result::ZEXT_ERR_UNSUPPORTED),
            }
        }
        Ok(Self {
            word,
            #[cfg(feature = "app-transport")]
            transport: transport.cloned(),
            #[cfg(feature = "session-step")]
            stepping: AtomicBool::new(false),
        })
    }

    /// Whether the calling thread is the drive thread.
    fn here(&self) -> bool {
        wz_platform::os::current_word() == self.word
    }

    /// The refusal of a call whose work is the drive's own (the close) made off the drive thread.
    pub(crate) fn refuses_call(&self) -> Option<ZResult> {
        (!self.here()).then_some(ZEXT_ERR_NOT_DRIVE_THREAD)
    }

    /// The refusal of a step: off the drive thread, or made from inside a step or a call into the
    /// program's transport, which a step re-entered there would take the session under.
    #[cfg(feature = "session-step")]
    pub(crate) fn refuses_step(&self) -> Option<ZResult> {
        if !self.here() {
            return Some(ZEXT_ERR_NOT_DRIVE_THREAD);
        }
        if self.stepping.load(Ordering::Acquire) {
            return Some(ZEXT_ERR_STEP_REENTERED);
        }
        #[cfg(feature = "app-transport")]
        if self
            .transport
            .as_ref()
            .is_some_and(|transport| transport.in_program_call())
        {
            return Some(ZEXT_ERR_STEP_REENTERED);
        }
        None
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

    /// Run `step` as the session's step: marked as under way for its length, however it ends.
    #[cfg(feature = "session-step")]
    pub(crate) fn step<R>(&self, step: impl FnOnce() -> R) -> R {
        struct Stepping<'a>(&'a AtomicBool);
        impl Drop for Stepping<'_> {
            fn drop(&mut self) {
                self.0.store(false, Ordering::Release);
            }
        }
        self.stepping.store(true, Ordering::Release);
        let _stepping = Stepping(&self.stepping);
        step()
    }
}

/// The session lets the transport's binding go; what other threads left due is made then.
#[cfg(all(not(feature = "engine-tokio"), feature = "app-transport"))]
impl Drop for DriveThread {
    fn drop(&mut self) {
        if let Some(transport) = self.transport.take() {
            transport.release_drive(self.word);
        }
    }
}

/// The refusal of a session the library drives opened over a transport an application-driven
/// session bound to its drive thread: the read task would call the transport from a thread of its
/// own.
#[cfg(all(not(feature = "engine-tokio"), feature = "app-transport"))]
pub(crate) fn refuses_library_drive(transport: &AppTransport) -> Option<ZResult> {
    transport
        .with(|table| table.is_bound())
        .then_some(ZEXT_ERR_NOT_DRIVE_THREAD)
}

#[cfg(all(test, feature = "config-drive"))]
mod tests {
    use super::*;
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
            #[cfg(not(feature = "engine-tokio"))]
            assert_eq!(zext_config_set_drive(loaned, ZEXT_DRIVE_APPLICATION), Z_OK);
            #[cfg(feature = "engine-tokio")]
            assert_eq!(
                zext_config_set_drive(loaned, ZEXT_DRIVE_APPLICATION),
                ZEXT_ERR_UNSUPPORTED
            );
            z_config_drop(z_config_move(&mut config));
        }
    }

    /// A step is refused off the drive thread and from inside a step, and taken on the drive
    /// thread once the step it was inside has ended, an unwound one too; the close is refused off
    /// the drive thread alone. Turned red by a missing thread check or a step mark left behind.
    #[cfg(not(feature = "engine-tokio"))]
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
    #[cfg(all(not(feature = "engine-tokio"), feature = "scout"))]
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
    not(feature = "engine-tokio"),
    feature = "app-transport",
    feature = "peer",
    feature = "session-step",
    feature = "config-drive",
    feature = "connectivity"
))]
mod world_tests {
    use core::ffi::c_void;
    use core::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use super::*;
    use crate::abi::{z_moved_bytes_t, z_owned_bytes_t};
    use crate::result::{ZEXT_ERR_APP_DRIVEN, Z_ERR_SESSION_CLOSED, Z_ERR_TRANSPORT_NOT_AVAILABLE};
    use crate::session::{engine_held, session_handle};
    use crate::session_step::{zext_session_step, zext_session_step_report_t};
    use crate::sim_world::{Node, World};
    use crate::{
        z_close, z_closure_sample, z_closure_sample_move, z_declare_subscriber,
        z_owned_closure_sample_t, z_owned_session_t, z_owned_subscriber_t, z_put,
        z_put_options_default, z_put_options_t, z_session_loan, z_session_loan_mut,
        z_subscriber_drop, z_subscriber_move, z_view_keyexpr_from_str, z_view_keyexpr_loan,
        z_view_keyexpr_t, zp_read_task_is_running, zp_start_read_task,
    };

    /// How many links of `node`'s session are up.
    fn faces_up(node: &Node) -> usize {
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
        // SAFETY: every pointer is to a live value of this frame or the node's session.
        unsafe {
            let mut key: z_view_keyexpr_t = core::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut key, c"demo/a".as_ptr()), Z_OK);
            let mut owned = z_owned_bytes_t::null_value();
            assert_eq!(
                crate::bytes::z_bytes_copy_from_buf(&mut owned, b"v".as_ptr(), 1),
                Z_OK
            );
            let mut payload = z_moved_bytes_t { _this: owned };
            let mut options = core::mem::MaybeUninit::<z_put_options_t>::uninit();
            z_put_options_default(options.as_mut_ptr());
            let options = options.assume_init();
            z_put(
                z_session_loan(node.place()),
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
        assert_eq!(put(&driven), Z_ERR_TRANSPORT_NOT_AVAILABLE);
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
        assert_eq!(put(&driven), Z_ERR_TRANSPORT_NOT_AVAILABLE);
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
        let at = driven.place() as usize;
        let elsewhere = std::thread::scope(|scope| {
            scope
                .spawn(move || {
                    let session = at as *mut z_owned_session_t;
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
                    z_session_loan_mut(at as *mut z_owned_session_t),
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
    fn subscribe(node: &Node, heard: &AtomicUsize) -> z_owned_subscriber_t {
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

    /// An application-driven session whose listener the program answers as under way, a stream
    /// listener and a datagram one alike: the open returns, a step lets the listener be, and once
    /// the program reports it up a session dials it, its face comes up on the listener, and
    /// samples cross both ways. The CONTROL is the step before the report. Turned red by an open
    /// that refuses a listener under way (`app_link::open_port` waiting as `open_link` does),
    /// and by a listener never asked for a connection once it listens
    /// (`LinkSupervisor::accept_at` never marking it listening), whose dial finds no session.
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
    /// `_z_transport_common_t *_z_transport_get_common(_z_transport_t *zt) {`). The CONTROL is
    /// the put while the listener is under way: no transport stands, so it is refused and counted.
    /// Turned red by a write judged by the faces up alone (`CoopEngine::write_unlinked` reading
    /// `faces_up` for `has_transport`), and by a write refused that is not counted.
    #[test]
    fn a_listener_with_no_face_takes_a_write_once_it_listens() {
        for world in worlds() {
            let listening = world.listening_late();
            assert_eq!(
                put(&listening),
                Z_ERR_TRANSPORT_NOT_AVAILABLE,
                "CONTROL: a put with the listener under way"
            );
            assert_eq!(
                writes_not_sent(&listening),
                1,
                "the write refused is counted"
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

    /// An application-driven client whose dial the program answers as under way and then reports
    /// refused (`zext_transport_failed`): the open required its endpoints to dial (a client's
    /// default, `Z_CONFIG_CONNECT_EXIT_ON_FAILURE`) and tries none again, so the step that hears
    /// the refusal ends the session and answers zenoh-pico's code for a closed session, as every
    /// step after it does, and the program opens again. The CONTROL is the step before the
    /// report. Turned red by a refused dial no step judges, which leaves the session stepping
    /// with no link and every put refused.
    #[test]
    fn a_dial_the_program_reports_refused_after_the_open_ends_the_session() {
        let world = World::new();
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
}
