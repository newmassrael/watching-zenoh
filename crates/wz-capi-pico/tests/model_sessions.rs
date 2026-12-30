// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! Sessions that run on their read tasks, threads of the library's own, checked under every
//! schedule of those threads that the model checker's search reaches (`wz_host_sync::model`):
//! the subject is what the threads do to one another, a lock a callback re-takes on the thread
//! that dispatches it, a wait a deadline must end, a close that must join what it started.
//!
//! The sessions talk over the program's transport (`crate::streams`), so no socket is opened,
//! and every thread of theirs, its locks, its waits and the clock it reads are the model's: the
//! clock moves only when every thread sleeps, and a deadlock among the threads is reported as the
//! failure of the run in which it happens, with the choices that led there, instead of hanging the
//! test. A run is the same on every host; a search that needs more runs than it may make fails.

#![cfg(all(
    feature = "model",
    feature = "peer",
    feature = "query",
    feature = "queryable",
    feature = "liveliness",
    feature = "advanced",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread"
))]

use wz_test_panics as _;

#[path = "support/program_streams.rs"]
mod streams;
#[path = "support/program_world.rs"]
mod world;

mod models {
    use std::ffi::{c_void, CStr};
    use std::sync::atomic::{AtomicBool, AtomicI8, AtomicPtr, AtomicU64, AtomicUsize, Ordering};
    use std::sync::Arc;

    use wz_capi_pico::advanced::{
        ze_advanced_subscriber_move, ze_advanced_subscriber_options_default,
        ze_advanced_subscriber_options_t, ze_declare_advanced_subscriber,
        ze_internal_advanced_subscriber_check, ze_owned_advanced_subscriber_t,
        ze_undeclare_advanced_subscriber,
    };
    #[cfg(feature = "connectivity")]
    use wz_capi_pico::connectivity::{
        z_closure_transport, z_closure_transport_event, z_closure_transport_event_move,
        z_closure_transport_move, z_declare_transport_events_listener, z_info_transports,
        z_loaned_transport_event_t, z_loaned_transport_t, z_transport_event_kind,
        z_transport_events_listener_options_default,
    };
    use wz_capi_pico::get::{
        z_loaned_reply_t, z_query_consolidation_none, z_reply_err, z_reply_is_ok,
    };
    #[cfg(feature = "link-tcp")]
    use wz_capi_pico::handlers::{
        _z_fifo_mt_free, _z_fifo_mt_new, _z_fifo_mt_push, _z_fifo_mt_t, _z_rc_decrease_strong,
        _z_rc_increase_strong, _z_rc_init, _z_rc_strong_count,
    };
    use wz_capi_pico::lent_query::z_query_keyexpr;
    use wz_capi_pico::lent_reply::z_reply_err_payload;
    use wz_capi_pico::liveliness::{
        z_liveliness_declare_subscriber, z_liveliness_declare_token, z_liveliness_token_drop,
        z_liveliness_token_move, z_owned_liveliness_token_t,
    };
    use wz_capi_pico::matching::{
        z_closure_matching_status, z_closure_matching_status_move, z_matching_listener_move,
        z_matching_status_t, z_owned_closure_matching_status_t, z_owned_matching_listener_t,
        z_publisher_declare_background_matching_listener, z_publisher_declare_matching_listener,
        z_publisher_get_matching_status, z_undeclare_matching_listener,
    };
    use wz_capi_pico::query::{z_loaned_query_t, z_owned_queryable_t};
    use wz_capi_pico::result::{
        ZEXT_ERR_READ_TASK_RUNS, Z_ERR_SESSION_CLOSED, Z_ERR_TRANSPORT_OPEN_FAILED,
        Z_ERR_TRANSPORT_RX_DURATION_EXPIRED,
    };
    use wz_capi_pico::session_step::zext_session_step;
    use wz_capi_pico::session_task::{zext_session_task_arm, zext_session_task_cancel};
    use wz_capi_pico::time_base::{
        zext_config_set_time_base, zext_owned_time_base_t, zext_time_base_advanced,
        zext_time_base_drop, zext_time_base_loan, zext_time_base_move, zext_time_base_new,
        zext_time_base_t,
    };
    use wz_capi_pico::zid::{
        z_closure_zid, z_closure_zid_move, z_id_t, z_info_peers_zid, z_info_routers_zid,
    };
    #[cfg(feature = "connectivity")]
    use wz_capi_pico::Z_SAMPLE_KIND_PUT;
    use wz_capi_pico::{
        z_bytes_copy_from_str, z_bytes_len, z_bytes_move, z_close, z_closure_query,
        z_closure_query_move, z_closure_reply, z_closure_reply_move, z_closure_sample,
        z_closure_sample_move, z_config_default, z_config_loan_mut, z_config_move,
        z_congestion_control_t, z_declare_publisher, z_declare_queryable, z_declare_subscriber,
        z_get, z_get_options_default, z_get_options_t, z_internal_queryable_check,
        z_internal_session_check, z_internal_subscriber_check, z_loaned_sample_t,
        z_loaned_session_t, z_open, z_open_options_default, z_open_options_t, z_owned_config_t,
        z_owned_publisher_t, z_owned_query_t, z_owned_session_t, z_owned_subscriber_t,
        z_publisher_drop, z_publisher_loan, z_publisher_move, z_publisher_put, z_put,
        z_put_options_default, z_put_options_t, z_query_clone, z_query_drop, z_query_loan,
        z_query_move, z_query_reply, z_query_reply_del, z_query_reply_err, z_queryable_move,
        z_sample_payload, z_session_drop, z_session_is_closed, z_session_loan, z_session_loan_mut,
        z_session_move, z_subscriber_move, z_undeclare_publisher, z_undeclare_queryable,
        z_undeclare_subscriber, z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t,
        zp_batch_start, zp_batch_stop, zp_config_insert, zp_read_task_is_running,
        zp_start_read_task, zp_stop_read_task, ZResult, Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY,
        Z_CONFIG_MODE_KEY, Z_EINVAL, Z_OK,
    };
    use wz_host_sync::model::{self, Sampled, Search};
    use wz_host_sync::Mutex;
    use wz_session_core::caps::PICO_CONNECT_TIMEOUT_MS;
    use wz_session_core::limit_binding::LimitSpec;
    use wz_session_core::limits::PicoUnicastBatchBytes;

    use super::streams::{Answers, Handed, Streams};

    #[cfg(all(feature = "config-limits", feature = "reader-never-waits"))]
    mod overlapping_sends;
    #[cfg(feature = "config-limits")]
    mod shared_session;

    /// The search every scenario here runs under: every schedule that switches away from a thread
    /// that could go on at most once, then runs drawn by PCT's priorities for the faults that need
    /// more orderings than one, from one seed, so each run is the same on every host.
    const SEARCH: Search = Search {
        preemptions: 1,
        runs: 200_000,
        stuck: model::STUCK,
        bounded: true,
        sampled: Some(Sampled {
            seed: 0x77a7_5eed,
            runs: 300,
            depth: 3,
        }),
    };

    /// The search of a scenario whose run is long, the model's clock running through seconds of
    /// the sessions' own timers: every schedule that switches threads only where the one running
    /// waits or ends, then the runs PCT's priorities draw. A bound of one preemption over every
    /// point of such a run is a search of hours.
    const LONG: Search = Search {
        preemptions: 0,
        ..SEARCH
    };

    /// The search of a scenario whose run spans the sessions' lease, many seconds of the model's
    /// clock in which every timer of every thread fires: its runs drawn by PCT's priorities alone,
    /// the walk of even the schedules without a preemption being exponential in the timers that
    /// fire at one deadline.
    const SAMPLED: Search = Search {
        bounded: false,
        ..SEARCH
    };

    /// The search of a calibration: what a live entity receives is the same in every schedule, so
    /// the schedules with no preemption show it.
    const ONE_ORDER: Search = Search {
        preemptions: 0,
        sampled: None,
        ..SEARCH
    };

    /// How long of the model's time a scenario waits for what it waits on, in steps of
    /// [`STEP_MS`]: a run that never brings it about fails at the same step in every schedule.
    const WAIT_MS: u64 = 5_000;
    const STEP_MS: u64 = 10;

    /// How long of the model's time the traffic of a probe goes on once its callback has
    /// returned, every delivery in it counted.
    const WINDOW_MS: u64 = 30;

    /// Wait on the model's clock until `done`, at most [`WAIT_MS`]: whether it came.
    fn until(mut done: impl FnMut() -> bool) -> bool {
        let mut waited = 0;
        while !done() {
            if waited >= WAIT_MS {
                return false;
            }
            wz_host_sync::sleep_ms(STEP_MS);
            waited += STEP_MS;
        }
        true
    }

    /// Open a session that runs on its read task, with the streams' locator under `key`
    /// (`Z_CONFIG_LISTEN_KEY` or `Z_CONFIG_CONNECT_KEY`).
    ///
    /// # Safety
    /// Called on a thread of a model's run, with `streams` alive while the session is.
    #[cfg(feature = "link-tcp")]
    unsafe fn open(streams: &Arc<Streams>, key: u8) -> z_owned_session_t {
        // SAFETY: the caller's.
        unsafe { open_with(streams, key, |_config| ()) }
    }

    /// [`open`], `state` writing what more the session's config states.
    ///
    /// # Safety
    /// As [`open`].
    #[cfg(feature = "link-tcp")]
    unsafe fn open_with(
        streams: &Arc<Streams>,
        key: u8,
        state: impl FnOnce(&mut z_owned_config_t),
    ) -> z_owned_session_t {
        // SAFETY: each object is the test's own, made here before it is used.
        unsafe {
            let mut config: z_owned_config_t = std::mem::zeroed();
            assert_eq!(z_config_default(&mut config), Z_OK);
            assert_eq!(
                zp_config_insert(
                    z_config_loan_mut(&mut config),
                    key,
                    Streams::LOCATOR.as_ptr()
                ),
                Z_OK
            );
            state(&mut config);
            streams.carry(&mut config);
            let mut session: z_owned_session_t = std::mem::zeroed();
            assert_eq!(
                z_open(&mut session, z_config_move(&mut config), std::ptr::null()),
                Z_OK,
                "the session opens"
            );
            session
        }
    }

    /// State `value` under `key` in `config`.
    ///
    /// # Safety
    /// `config` is a config of the test's.
    unsafe fn state_in(config: &mut z_owned_config_t, key: u8, value: &CStr) {
        // SAFETY: the caller's.
        let stated = unsafe { zp_config_insert(z_config_loan_mut(config), key, value.as_ptr()) };
        assert_eq!(stated, Z_OK, "the config states {value:?}");
    }

    /// Close `session` and let it go.
    ///
    /// # Safety
    /// `session` is an open session of the test's.
    unsafe fn close(mut session: z_owned_session_t) {
        // SAFETY: the caller's.
        unsafe {
            z_close(z_session_loan_mut(&mut session), std::ptr::null());
            z_session_drop(z_session_move(&mut session));
        }
    }

    /// A key expression of the test's, viewed.
    ///
    /// # Safety
    /// `key` is a valid key expression; the view lives while `key` does.
    unsafe fn key(key: &CStr) -> z_view_keyexpr_t {
        // SAFETY: the caller's.
        unsafe {
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            view
        }
    }

    /// Put `payload` on `at` from `session`, with the put's options `options` or the default
    /// ones: what the put answered.
    ///
    /// # Safety
    /// `session` is an open session of the test's.
    unsafe fn put_with(
        session: &z_owned_session_t,
        at: &CStr,
        payload: &CStr,
        options: Option<&z_put_options_t>,
    ) -> ZResult {
        // SAFETY: the caller's; the key and the payload are the test's own.
        unsafe {
            let view = key(at);
            let mut bytes = std::mem::zeroed();
            assert_eq!(z_bytes_copy_from_str(&mut bytes, payload.as_ptr()), Z_OK);
            z_put(
                z_session_loan(session),
                z_view_keyexpr_loan(&view),
                z_bytes_move(&mut bytes),
                options.map_or(std::ptr::null(), core::ptr::from_ref),
            )
        }
    }

    /// Put `payload` on `at` from `session` with the default options, whatever it answers: traffic
    /// whose every put need not land.
    ///
    /// # Safety
    /// `session` is an open session of the test's.
    unsafe fn put(session: &z_owned_session_t, at: &CStr, payload: &CStr) {
        // SAFETY: the caller's.
        let _ = unsafe { put_with(session, at, payload, None) };
    }

    /// A plane whose callback a probe makes undeclare its own entity, each with its own registry
    /// behind the one call.
    #[derive(Clone, Copy, Debug)]
    enum Plane {
        Subscriber,
        Queryable,
        Liveliness,
        Advanced,
    }

    impl Plane {
        /// One turn of the traffic the listening session sends the entity: a put, a get, or a
        /// token that comes and goes.
        ///
        /// # Safety
        /// `listener` is an open session of the test's, on a thread of a model's run.
        unsafe fn drive(self, listener: &z_owned_session_t) {
            // SAFETY: the caller's; every object is made here.
            unsafe {
                match self {
                    Self::Subscriber => put(listener, c"demo/a", c"trigger"),
                    Self::Advanced => put(listener, c"demo/adv", c"trigger"),
                    Self::Queryable => {
                        let view = key(c"demo/q");
                        let mut closure = std::mem::zeroed();
                        assert_eq!(
                            z_closure_reply(
                                &mut closure,
                                Some(on_reply),
                                None,
                                std::ptr::null_mut()
                            ),
                            Z_OK
                        );
                        let _ = z_get(
                            z_session_loan(listener),
                            z_view_keyexpr_loan(&view),
                            c"".as_ptr(),
                            z_closure_reply_move(&mut closure),
                            std::ptr::null_mut(),
                        );
                    }
                    Self::Liveliness => {
                        let view = key(c"demo/live");
                        let mut token: z_owned_liveliness_token_t = std::mem::zeroed();
                        if z_liveliness_declare_token(
                            z_session_loan(listener),
                            &mut token,
                            z_view_keyexpr_loan(&view),
                            std::ptr::null(),
                        ) == Z_OK
                        {
                            z_liveliness_token_drop(z_liveliness_token_move(&mut token));
                        }
                    }
                }
            }
        }

        /// The handle of the plane's entity, zeroed, in a place of its own: what its declare
        /// writes and what its callback undeclares.
        fn handle(self) -> *mut c_void {
            match self {
                Self::Subscriber | Self::Liveliness => Box::into_raw(Box::new(
                    std::mem::MaybeUninit::<z_owned_subscriber_t>::zeroed(),
                ))
                .cast(),
                Self::Queryable => Box::into_raw(Box::new(std::mem::MaybeUninit::<
                    z_owned_queryable_t,
                >::zeroed()))
                .cast(),
                Self::Advanced => Box::into_raw(Box::new(std::mem::MaybeUninit::<
                    ze_owned_advanced_subscriber_t,
                >::zeroed()))
                .cast(),
            }
        }

        /// Declare the entity on `dialler` into `probe`'s handle, its callback the probe's.
        ///
        /// # Safety
        /// `dialler` is an open session of the test's; `probe` is alive for the process.
        unsafe fn declare(self, dialler: &z_owned_session_t, probe: &'static Probe) {
            let context = core::ptr::from_ref(probe).cast_mut().cast();
            // SAFETY: the caller's; the handle is the plane's own type, made by [`Self::handle`].
            unsafe {
                match self {
                    Self::Queryable => {
                        let view = key(c"demo/q");
                        let mut closure = std::mem::zeroed();
                        assert_eq!(
                            z_closure_query(&mut closure, Some(on_query), Some(on_drop), context),
                            Z_OK
                        );
                        assert_eq!(
                            z_declare_queryable(
                                z_session_loan(dialler),
                                &mut *probe.handle.cast::<z_owned_queryable_t>(),
                                z_view_keyexpr_loan(&view),
                                z_closure_query_move(&mut closure),
                                std::ptr::null(),
                            ),
                            Z_OK
                        );
                    }
                    Self::Subscriber | Self::Liveliness | Self::Advanced => {
                        let mut closure = std::mem::zeroed();
                        assert_eq!(
                            z_closure_sample(&mut closure, Some(on_sample), Some(on_drop), context),
                            Z_OK
                        );
                        match self {
                            Self::Advanced => {
                                let view = key(c"demo/adv");
                                let mut options: ze_advanced_subscriber_options_t =
                                    std::mem::zeroed();
                                ze_advanced_subscriber_options_default(&mut options);
                                assert_eq!(
                                    ze_declare_advanced_subscriber(
                                        z_session_loan(dialler),
                                        &mut *probe.handle.cast::<ze_owned_advanced_subscriber_t>(),
                                        z_view_keyexpr_loan(&view),
                                        z_closure_sample_move(&mut closure),
                                        &mut options,
                                    ),
                                    Z_OK
                                );
                            }
                            Self::Liveliness => {
                                let view = key(c"demo/**");
                                assert_eq!(
                                    z_liveliness_declare_subscriber(
                                        z_session_loan(dialler),
                                        &mut *probe.handle.cast::<z_owned_subscriber_t>(),
                                        z_view_keyexpr_loan(&view),
                                        z_closure_sample_move(&mut closure),
                                        std::ptr::null_mut(),
                                    ),
                                    Z_OK
                                );
                            }
                            _ => {
                                let view = key(c"demo/**");
                                assert_eq!(
                                    z_declare_subscriber(
                                        z_session_loan(dialler),
                                        &mut *probe.handle.cast::<z_owned_subscriber_t>(),
                                        z_view_keyexpr_loan(&view),
                                        z_closure_sample_move(&mut closure),
                                        std::ptr::null(),
                                    ),
                                    Z_OK
                                );
                            }
                        }
                    }
                }
            }
        }

        /// Undeclare the entity whose handle is `handle`.
        ///
        /// # Safety
        /// `handle` is the plane's, made by [`Self::handle`].
        unsafe fn undeclare(self, handle: *mut c_void) {
            // SAFETY: the caller's.
            unsafe {
                match self {
                    Self::Subscriber | Self::Liveliness => {
                        let _ = z_undeclare_subscriber(z_subscriber_move(
                            &mut *handle.cast::<z_owned_subscriber_t>(),
                        ));
                    }
                    Self::Queryable => {
                        let _ = z_undeclare_queryable(z_queryable_move(
                            &mut *handle.cast::<z_owned_queryable_t>(),
                        ));
                    }
                    Self::Advanced => {
                        let _ = ze_undeclare_advanced_subscriber(ze_advanced_subscriber_move(
                            &mut *handle.cast::<ze_owned_advanced_subscriber_t>(),
                        ));
                    }
                }
            }
        }

        /// Whether the handle still holds a live entity.
        ///
        /// # Safety
        /// As [`Self::undeclare`].
        unsafe fn live(self, handle: *mut c_void) -> bool {
            // SAFETY: the caller's.
            unsafe {
                match self {
                    Self::Subscriber | Self::Liveliness => {
                        z_internal_subscriber_check(&*handle.cast::<z_owned_subscriber_t>())
                    }
                    Self::Queryable => {
                        z_internal_queryable_check(&*handle.cast::<z_owned_queryable_t>())
                    }
                    Self::Advanced => ze_internal_advanced_subscriber_check(
                        &*handle.cast::<ze_owned_advanced_subscriber_t>(),
                    ),
                }
            }
        }

        /// Let the handle's place go.
        ///
        /// # Safety
        /// As [`Self::undeclare`], the entity undeclared and the handle used no more.
        unsafe fn free(self, handle: *mut c_void) {
            // SAFETY: the caller's; the place is the box [`Self::handle`] made of this type.
            unsafe {
                match self {
                    Self::Subscriber | Self::Liveliness => drop(Box::from_raw(
                        handle.cast::<std::mem::MaybeUninit<z_owned_subscriber_t>>(),
                    )),
                    Self::Queryable => drop(Box::from_raw(
                        handle.cast::<std::mem::MaybeUninit<z_owned_queryable_t>>(),
                    )),
                    Self::Advanced => drop(Box::from_raw(
                        handle.cast::<std::mem::MaybeUninit<ze_owned_advanced_subscriber_t>>(),
                    )),
                }
            }
        }
    }

    /// What a probe's callback reads and writes. It is leaked, so a delivery after the closure's
    /// drop would read it still and be counted instead of reading freed memory.
    struct Probe {
        plane: Plane,
        handle: *mut c_void,
        /// Whether the callback undeclares; a calibration's does not.
        undeclares: bool,
        /// Set once the declare has written the handle: a delivery before it, which the declare
        /// may make, finds no handle to undeclare and is not the probe's.
        published: AtomicBool,
        entered: AtomicBool,
        returned: AtomicBool,
        /// Deliveries after the one that undeclared.
        after: AtomicUsize,
        /// How many times the closure's drop ran.
        drops: AtomicUsize,
        /// The thread the callback ran on, by the number `wz_host_sync::current_thread` gives it.
        dispatcher: AtomicUsize,
    }

    /// A delivery to a probe's callback: the first after the handle is written undeclares the
    /// entity from inside the call, each after it is counted.
    ///
    /// # Safety
    /// `context` is a probe's.
    unsafe fn delivered(context: *mut c_void) {
        // SAFETY: the caller's; the probe is leaked.
        let probe = unsafe { &*context.cast::<Probe>() };
        if !probe.published.load(Ordering::SeqCst) {
            return;
        }
        if probe.entered.swap(true, Ordering::SeqCst) {
            probe.after.fetch_add(1, Ordering::SeqCst);
            return;
        }
        probe
            .dispatcher
            .store(wz_host_sync::current_thread(), Ordering::SeqCst);
        if probe.undeclares {
            // SAFETY: the handle is the plane's, written by its declare.
            unsafe { probe.plane.undeclare(probe.handle) };
        }
        probe.returned.store(true, Ordering::SeqCst);
    }

    unsafe extern "C" fn on_sample(_sample: *const z_loaned_sample_t, context: *mut c_void) {
        // SAFETY: the context the test made for this callback.
        unsafe { delivered(context) };
    }

    unsafe extern "C" fn on_query(_query: *const z_loaned_query_t, context: *mut c_void) {
        // SAFETY: as above.
        unsafe { delivered(context) };
    }

    unsafe extern "C" fn on_drop(context: *mut c_void) {
        // SAFETY: as above.
        let probe = unsafe { &*context.cast::<Probe>() };
        probe.drops.fetch_add(1, Ordering::SeqCst);
    }

    unsafe extern "C" fn on_reply(_reply: *mut z_loaned_reply_t, _context: *mut c_void) {}

    /// A callback on `plane` that undeclares its own entity from inside its call returns, in
    /// every schedule of the two sessions' read tasks and the program's thread: the undeclare takes
    /// no lock the dispatch holds. Were it to re-take one, the read task would sleep on it for
    /// good and the run would fail as a deadlock, with the schedule that led there. The undeclare
    /// does what it says: the handle is a gravestone; the closure's drop runs once the callback
    /// that holds the closure has returned (not at the undeclare, which the call it is made from
    /// outlives), and once; and no delivery reaches the callback after it, while the traffic that
    /// a calibration (`undeclares` false) shows to reach a live entity goes on. The callback runs
    /// on a read task, a thread of the run other than the program's.
    fn reentry(plane: Plane, undeclares: bool) {
        let streams = Streams::new();
        // SAFETY: every object is the test's own, alive while it is used.
        unsafe {
            let listener = open(&streams, Z_CONFIG_LISTEN_KEY);
            let dialler = open(&streams, Z_CONFIG_CONNECT_KEY);
            let probe: &'static Probe = Box::leak(Box::new(Probe {
                plane,
                handle: plane.handle(),
                undeclares,
                published: AtomicBool::new(false),
                entered: AtomicBool::new(false),
                returned: AtomicBool::new(false),
                after: AtomicUsize::new(0),
                drops: AtomicUsize::new(0),
                dispatcher: AtomicUsize::new(0),
            }));
            plane.declare(&dialler, probe);
            probe.published.store(true, Ordering::SeqCst);
            assert!(
                until(|| {
                    plane.drive(&listener);
                    probe.entered.load(Ordering::SeqCst)
                }),
                "{plane:?}: no delivery reached the callback"
            );
            assert!(
                until(|| probe.returned.load(Ordering::SeqCst)),
                "{plane:?}: the callback entered its undeclare and never returned"
            );
            let dispatcher = probe.dispatcher.load(Ordering::SeqCst);
            assert!(
                dispatcher != 0 && dispatcher != wz_host_sync::current_thread(),
                "{plane:?}: the callback ran on the program's thread, not on a read task"
            );
            if undeclares {
                assert!(
                    !plane.live(probe.handle),
                    "{plane:?}: the undeclare left the handle live"
                );
                assert!(
                    until(|| probe.drops.load(Ordering::SeqCst) != 0),
                    "{plane:?}: the closure's drop never ran once the callback had returned"
                );
            }
            let mut waited = 0;
            while waited < WINDOW_MS {
                plane.drive(&listener);
                wz_host_sync::sleep_ms(STEP_MS);
                waited += STEP_MS;
            }
            if undeclares {
                assert_eq!(
                    probe.after.load(Ordering::SeqCst),
                    0,
                    "{plane:?}: a delivery reached the callback after it undeclared its entity"
                );
            } else {
                assert!(
                    plane.live(probe.handle),
                    "{plane:?} CALIBRATION: the handle was retired with no undeclare"
                );
                assert!(
                    probe.after.load(Ordering::SeqCst) > 0,
                    "{plane:?} CALIBRATION: nothing reached the live entity in the window, so \
                     the silence the probe reads after its undeclare would prove nothing"
                );
                plane.undeclare(probe.handle);
                assert!(
                    until(|| probe.drops.load(Ordering::SeqCst) != 0),
                    "{plane:?} CALIBRATION: the closure's drop never ran after the undeclare"
                );
            }
            close(dialler);
            close(listener);
            assert_eq!(
                probe.drops.load(Ordering::SeqCst),
                1,
                "{plane:?}: the closure's drop ran more than once"
            );
            plane.free(probe.handle);
        }
    }

    #[test]
    fn a_subscriber_callback_that_undeclares_its_own_subscriber_returns_in_every_schedule() {
        model::check_with(SEARCH, || reentry(Plane::Subscriber, true));
    }

    #[test]
    fn the_subscriber_probes_window_carries_what_a_live_subscriber_receives() {
        model::check_with(ONE_ORDER, || reentry(Plane::Subscriber, false));
    }

    #[test]
    fn a_queryable_callback_that_undeclares_its_own_queryable_returns_in_every_schedule() {
        model::check_with(SEARCH, || reentry(Plane::Queryable, true));
    }

    #[test]
    fn the_queryable_probes_window_carries_what_a_live_queryable_receives() {
        model::check_with(ONE_ORDER, || reentry(Plane::Queryable, false));
    }

    #[test]
    fn a_liveliness_callback_that_undeclares_its_own_subscriber_returns_in_every_schedule() {
        model::check_with(SEARCH, || reentry(Plane::Liveliness, true));
    }

    #[test]
    fn the_liveliness_probes_window_carries_what_a_live_subscriber_receives() {
        model::check_with(ONE_ORDER, || reentry(Plane::Liveliness, false));
    }

    #[test]
    fn an_advanced_callback_that_undeclares_its_own_subscriber_returns_in_every_schedule() {
        model::check_with(SEARCH, || reentry(Plane::Advanced, true));
    }

    #[test]
    fn the_advanced_probes_window_carries_what_a_live_subscriber_receives() {
        model::check_with(ONE_ORDER, || reentry(Plane::Advanced, false));
    }

    /// The key a matching probe's publisher publishes on and the one its peer subscribes to.
    const PUBLISHED: &CStr = c"matching/probe/val";
    const SUBSCRIBED: &CStr = c"matching/probe/**";

    /// A publisher of `session`'s on [`PUBLISHED`].
    ///
    /// # Safety
    /// `session` is an open session of the test's.
    unsafe fn publisher(session: &z_owned_session_t) -> z_owned_publisher_t {
        // SAFETY: the caller's.
        unsafe {
            let view = key(PUBLISHED);
            let mut publisher: z_owned_publisher_t = std::mem::zeroed();
            assert_eq!(
                z_declare_publisher(
                    z_session_loan(session),
                    &mut publisher,
                    z_view_keyexpr_loan(&view),
                    std::ptr::null(),
                ),
                Z_OK
            );
            publisher
        }
    }

    unsafe extern "C" fn on_nothing(_sample: *const z_loaned_sample_t, _context: *mut c_void) {}

    /// A subscriber of `session`'s on [`SUBSCRIBED`] that only matches.
    ///
    /// # Safety
    /// `session` is an open session of the test's.
    unsafe fn subscriber(session: &z_owned_session_t) -> z_owned_subscriber_t {
        // SAFETY: the caller's.
        unsafe {
            let mut closure = std::mem::zeroed();
            assert_eq!(
                z_closure_sample(&mut closure, Some(on_nothing), None, std::ptr::null_mut()),
                Z_OK
            );
            let view = key(SUBSCRIBED);
            let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
            assert_eq!(
                z_declare_subscriber(
                    z_session_loan(session),
                    &mut subscriber,
                    z_view_keyexpr_loan(&view),
                    z_closure_sample_move(&mut closure),
                    std::ptr::null(),
                ),
                Z_OK
            );
            subscriber
        }
    }

    /// A matching closure calling `call` with `context`, and `drop` with it once let go of.
    ///
    /// # Safety
    /// `context` is what `call` and `drop` read, alive until `drop` has run.
    unsafe fn matching_closure(
        call: unsafe extern "C" fn(*const z_matching_status_t, *mut c_void),
        drop: unsafe extern "C" fn(*mut c_void),
        context: *mut c_void,
    ) -> z_owned_closure_matching_status_t {
        // SAFETY: the caller's.
        unsafe {
            let mut closure: z_owned_closure_matching_status_t = std::mem::zeroed();
            assert_eq!(
                z_closure_matching_status(&mut closure, Some(call), Some(drop), context),
                Z_OK
            );
            closure
        }
    }

    /// What a matching callback that re-enters its session saw.
    struct Reentering {
        publisher: *const z_owned_publisher_t,
        seen: Mutex<Vec<bool>>,
        drops: AtomicUsize,
    }

    unsafe extern "C" fn on_matching_reenter(
        status: *const z_matching_status_t,
        context: *mut c_void,
    ) {
        // SAFETY: the context the test made, leaked; the publisher outlives the listener.
        unsafe {
            let context = &*context.cast::<Reentering>();
            let mut polled = z_matching_status_t { matching: false };
            let _ =
                z_publisher_get_matching_status(z_publisher_loan(&*context.publisher), &mut polled);
            context.seen.lock().push((*status).matching);
        }
    }

    unsafe extern "C" fn on_reentering_drop(context: *mut c_void) {
        // SAFETY: as above.
        let context = unsafe { &*context.cast::<Reentering>() };
        context.drops.fetch_add(1, Ordering::SeqCst);
    }

    /// A matching callback that re-enters its session, asking its publisher's status from inside
    /// the call, returns at the match and at its end, in every schedule: no path makes the call
    /// while it holds what the status asks for. Were one to, the read task would sleep on it for
    /// good and the run would fail as a deadlock.
    #[test]
    fn a_matching_callback_that_reenters_its_session_returns_in_every_schedule() {
        model::check_with(SEARCH, || {
            let streams = Streams::new();
            // SAFETY: every object is the test's own, alive while it is used; the context is
            // leaked and the publisher boxed until the listener is undeclared.
            unsafe {
                let listener = open(&streams, Z_CONFIG_LISTEN_KEY);
                let owned = Box::into_raw(Box::new(publisher(&listener)));
                let context: &'static Reentering = Box::leak(Box::new(Reentering {
                    publisher: owned,
                    seen: Mutex::new(Vec::new()),
                    drops: AtomicUsize::new(0),
                }));
                let mut closure = matching_closure(
                    on_matching_reenter,
                    on_reentering_drop,
                    core::ptr::from_ref(context).cast_mut().cast(),
                );
                let mut matching: z_owned_matching_listener_t = std::mem::zeroed();
                assert_eq!(
                    z_publisher_declare_matching_listener(
                        z_publisher_loan(&*owned),
                        &mut matching,
                        z_closure_matching_status_move(&mut closure),
                    ),
                    Z_OK
                );
                let dialler = open(&streams, Z_CONFIG_CONNECT_KEY);
                let mut subscriber = subscriber(&dialler);
                assert!(
                    until(|| *context.seen.lock() == [true]),
                    "the match's re-entering callback did not return: {:?}",
                    *context.seen.lock()
                );
                z_undeclare_subscriber(z_subscriber_move(&mut subscriber));
                close(dialler);
                assert!(
                    until(|| *context.seen.lock() == [true, false]),
                    "the end's re-entering callback did not return: {:?}",
                    *context.seen.lock()
                );
                assert_eq!(
                    z_undeclare_matching_listener(z_matching_listener_move(&mut matching)),
                    Z_OK
                );
                assert_eq!(
                    context.drops.load(Ordering::SeqCst),
                    1,
                    "the listener's undeclare returned before its closure's drop ran, or it ran \
                     more than once"
                );
                let mut owned = *Box::from_raw(owned);
                z_undeclare_publisher(z_publisher_move(&mut owned));
                close(listener);
            }
        });
    }

    /// How long of the model's time a held matching callback holds its read task, long past what
    /// the program does meanwhile, and how long its closure's drop takes.
    const HOLD_MS: u64 = 50;
    const DROP_MS: u64 = 20;

    /// A door of a session's read task: its stop, its start, or the session's close.
    type TaskDoor = unsafe extern "C" fn(*mut z_loaned_session_t) -> ZResult;

    /// What a held matching callback saw. `asks`, where one is stated, is the door the callback calls
    /// at the end of its hold and the session it calls it on, and `answered` what it was told.
    #[derive(Default)]
    struct Held {
        entered: AtomicBool,
        asks: Option<(TaskDoor, AtomicPtr<z_loaned_session_t>)>,
        answered: AtomicI8,
        called: AtomicBool,
        dropped: AtomicBool,
    }

    unsafe extern "C" fn on_status_held(status: *const z_matching_status_t, context: *mut c_void) {
        // SAFETY: the context the test made, leaked.
        unsafe {
            let held = &*context.cast::<Held>();
            if (*status).matching {
                held.entered.store(true, Ordering::SeqCst);
                wz_host_sync::sleep_ms(HOLD_MS);
                if let Some((door, session)) = &held.asks {
                    held.answered
                        .store(door(session.load(Ordering::SeqCst)), Ordering::SeqCst);
                }
                held.called.store(true, Ordering::SeqCst);
            }
        }
    }

    unsafe extern "C" fn on_held_drop(context: *mut c_void) {
        // SAFETY: as above.
        let held = unsafe { &*context.cast::<Held>() };
        wz_host_sync::sleep_ms(DROP_MS);
        held.dropped.store(true, Ordering::SeqCst);
    }

    /// A matching listener on a publisher of a listening session whose callback holds its read
    /// task when it is told of the match, the match made by a subscriber of a session that dials
    /// it; `release` lets the listener go while the callback runs, and must return only once the
    /// callback has returned and the closure's drop has run, as zenoh-pico's does: a program frees
    /// what the callback reads the moment it returns. `background` declares the listener in the
    /// background, so the publisher's drop is what lets it go.
    fn held_release(background: bool) {
        let streams = Streams::new();
        // SAFETY: every object is the test's own, alive while it is used; the context is leaked.
        unsafe {
            let listener = open(&streams, Z_CONFIG_LISTEN_KEY);
            let dialler = open(&streams, Z_CONFIG_CONNECT_KEY);
            let mut published = publisher(&listener);
            let held: &'static Held = Box::leak(Box::default());
            let mut closure = matching_closure(
                on_status_held,
                on_held_drop,
                core::ptr::from_ref(held).cast_mut().cast(),
            );
            let mut matching: z_owned_matching_listener_t = std::mem::zeroed();
            if background {
                assert_eq!(
                    z_publisher_declare_background_matching_listener(
                        z_publisher_loan(&published),
                        z_closure_matching_status_move(&mut closure),
                    ),
                    Z_OK
                );
            } else {
                assert_eq!(
                    z_publisher_declare_matching_listener(
                        z_publisher_loan(&published),
                        &mut matching,
                        z_closure_matching_status_move(&mut closure),
                    ),
                    Z_OK
                );
            }
            let mut subscriber = subscriber(&dialler);
            assert!(
                until(|| held.entered.load(Ordering::SeqCst)),
                "the listener's callback never began"
            );
            assert!(
                !held.called.load(Ordering::SeqCst),
                "CONTROL: the callback still runs as the release begins"
            );
            if background {
                z_publisher_drop(z_publisher_move(&mut published));
            } else {
                let _ = z_undeclare_matching_listener(z_matching_listener_move(&mut matching));
            }
            assert!(
                held.called.load(Ordering::SeqCst),
                "the release returned while the listener's callback still ran"
            );
            assert!(
                held.dropped.load(Ordering::SeqCst),
                "the release returned before the listener's closure's drop ran"
            );
            z_undeclare_subscriber(z_subscriber_move(&mut subscriber));
            if !background {
                z_publisher_drop(z_publisher_move(&mut published));
            }
            close(dialler);
            close(listener);
        }
    }

    #[test]
    fn undeclaring_a_matching_listener_waits_for_its_running_callback_and_its_drop() {
        model::check_with(SEARCH, || held_release(false));
    }

    #[test]
    fn dropping_a_publisher_waits_for_its_background_listeners_callback_and_its_drop() {
        model::check_with(SEARCH, || held_release(true));
    }

    /// Run `beside` on a listening session while its read task runs the callback of a matching
    /// listener, the match made by a subscriber of a session that dials it. Where a
    /// door is stated in `asks`, the callback calls it itself, at the end of its hold.
    fn beside_a_held_callback(
        asks: Option<TaskDoor>,
        beside: impl FnOnce(&AtomicPtr<z_loaned_session_t>, &'static Held),
    ) {
        let streams = Streams::new();
        // SAFETY: every object is the test's own, alive while it is used; the context is leaked.
        unsafe {
            let mut listener = open(&streams, Z_CONFIG_LISTEN_KEY);
            let dialler = open(&streams, Z_CONFIG_CONNECT_KEY);
            let mut published = publisher(&listener);
            let loaned = z_session_loan_mut(&mut listener);
            let session = AtomicPtr::new(loaned);
            let held: &'static Held = Box::leak(Box::new(Held {
                asks: asks.map(|door| (door, AtomicPtr::new(loaned))),
                ..Held::default()
            }));
            let mut closure = matching_closure(
                on_status_held,
                on_held_drop,
                core::ptr::from_ref(held).cast_mut().cast(),
            );
            assert_eq!(
                z_publisher_declare_background_matching_listener(
                    z_publisher_loan(&published),
                    z_closure_matching_status_move(&mut closure),
                ),
                Z_OK
            );
            let mut subscriber = subscriber(&dialler);
            assert!(
                until(|| held.entered.load(Ordering::SeqCst)),
                "the listener's callback never began"
            );
            assert!(
                !held.called.load(Ordering::SeqCst),
                "CONTROL: the callback still runs"
            );
            beside(&session, held);
            z_undeclare_subscriber(z_subscriber_move(&mut subscriber));
            z_publisher_drop(z_publisher_move(&mut published));
            close(dialler);
            close(listener);
        }
    }

    /// Two threads that call `ends` on a session whose read task runs a callback are each told
    /// `Z_OK` once the callback has returned, as zenoh-pico's stop and close wait for its executor
    /// whichever of two callers comes first: a program frees what the callback reads the moment
    /// either returns. A callback that `asks` at a door itself is refused, as zenoh-pico refuses
    /// its executor's thread, and waits for nothing.
    fn held_ended_by_two(ends: TaskDoor, asks: Option<TaskDoor>) {
        beside_a_held_callback(asks, |session, held| {
            // What a caller was told, and whether the callback had returned by then.
            let end = || {
                // SAFETY: the scene's session, open until `end` closes it.
                let told = unsafe { ends(session.load(Ordering::SeqCst)) };
                (told, held.called.load(Ordering::SeqCst))
            };
            let told = model::scope(|scope| {
                let other = scope.spawn(end);
                let here = end();
                (here, other.join())
            });
            assert_eq!(told, ((Z_OK, true), (Z_OK, true)));
            assert_eq!(
                held.answered.load(Ordering::SeqCst),
                if asks.is_some() { Z_EINVAL } else { Z_OK }
            );
        });
    }

    /// `zp_start_read_task` with its default options.
    unsafe extern "C" fn start_by_default(session: *mut z_loaned_session_t) -> ZResult {
        // SAFETY: the caller's.
        unsafe { zp_start_read_task(session, std::ptr::null()) }
    }

    /// The arm of the session's read task for a thread of the program's.
    unsafe extern "C" fn arm_read_task(session: *mut z_loaned_session_t) -> ZResult {
        // SAFETY: the caller's.
        unsafe { zext_session_task_arm(session, 0) }
    }

    /// Stop the session's read task on one thread and, once that stop waits for the callback, call
    /// `begins`, a start or an arm of it, on another, or from the callback where `inside`: what the
    /// other thread was told, whether the callback had returned by then, whether a read task stands
    /// once both have returned, and what the callback was told.
    fn begun_beside_a_stop(begins: TaskDoor, inside: bool) -> (ZResult, bool, bool, ZResult) {
        let asks = inside.then_some(begins);
        let told = Mutex::new(None);
        beside_a_held_callback(asks, |session, held| {
            let session = || session.load(Ordering::SeqCst);
            let started = model::scope(|scope| {
                // SAFETY: the scene's session, open throughout.
                let stop = scope.spawn(|| unsafe { zp_stop_read_task(session()) });
                // Every other thread sleeps before the clock passes this: the stop waits.
                wz_host_sync::sleep_ms(STEP_MS);
                let started = if inside {
                    Z_OK
                } else {
                    // SAFETY: as above.
                    unsafe { begins(session()) }
                };
                let called = held.called.load(Ordering::SeqCst);
                assert_eq!(stop.join(), Z_OK);
                (started, called)
            });
            // SAFETY: as above.
            let runs = unsafe { zp_read_task_is_running(session()) };
            // An armed task is withdrawn, as the scene's close would wait for its run; no other is.
            // SAFETY: as above.
            let _ = unsafe { zext_session_task_cancel(session(), 0) };
            let answered = held.answered.load(Ordering::SeqCst);
            *told.lock() = Some((started.0, started.1, runs, answered));
        });
        let told = told.lock().take();
        told.expect("the scene ran")
    }

    /// A start made while another thread's stop is under way starts the task once the one being
    /// stopped has ended, as zenoh-pico's start waits for the lock its stop holds, so no two run a
    /// callback at once. A build that keeps the deadlines of a stop refuses the start instead.
    /// Turned red by a start that makes a task beside the callback of the one being stopped.
    #[test]
    fn a_start_beside_a_stop_waits_for_the_stopped_tasks_callback() {
        model::check_with(SEARCH, || {
            assert_eq!(
                begun_beside_a_stop(start_by_default, false),
                if cfg!(feature = "task-deadlines") {
                    (ZEXT_ERR_READ_TASK_RUNS, false, false, Z_OK)
                } else {
                    (Z_OK, true, true, Z_OK)
                }
            );
        });
    }

    /// An arm made while another thread's stop is under way is answered at once, the callback of the
    /// task being stopped still running, as the header says, since that stop may wait for the thread
    /// that arms. A build that keeps the deadlines of a stop refuses it instead. Turned red by an arm
    /// that waits for the stop.
    #[test]
    fn an_arm_beside_a_stop_waits_for_nothing() {
        model::check_with(SEARCH, || {
            assert_eq!(
                begun_beside_a_stop(arm_read_task, false),
                if cfg!(feature = "task-deadlines") {
                    (ZEXT_ERR_READ_TASK_RUNS, false, false, Z_OK)
                } else {
                    (Z_OK, false, true, Z_OK)
                }
            );
        });
    }

    /// A callback that starts the read task another thread is stopping under it is refused, waits
    /// for nothing and leaves no task running. Turned red by a start that makes one.
    #[test]
    fn a_callback_is_refused_the_start_of_the_task_being_stopped() {
        model::check_with(SEARCH, || {
            let refused = if cfg!(feature = "task-deadlines") {
                ZEXT_ERR_READ_TASK_RUNS
            } else {
                Z_EINVAL
            };
            assert_eq!(
                begun_beside_a_stop(start_by_default, true),
                (Z_OK, false, false, refused)
            );
        });
    }

    /// A stop made while another thread's is under way gives up at its own deadline, and the one it
    /// waited for goes on to the task's end. Turned red by a second stop answered `Z_OK` while the
    /// first still waits, or one that waits past its deadline.
    #[cfg(feature = "task-deadlines")]
    #[test]
    fn a_stop_beside_another_gives_up_at_its_own_deadline() {
        use wz_capi_pico::result::Z_ETIMEDOUT;
        use wz_capi_pico::task_attributes::{
            zext_session_task_set_attributes, zext_task_attributes_t,
        };

        model::check_with(SEARCH, || {
            beside_a_held_callback(None, |session, held| {
                let session = || session.load(Ordering::SeqCst);
                // SAFETY: the scene's session, open throughout.
                let stop = || unsafe { zp_stop_read_task(session()) };
                let told = model::scope(|scope| {
                    let first = scope.spawn(|| (stop(), held.called.load(Ordering::SeqCst)));
                    // Every other thread sleeps before the clock passes this: the first stop waits.
                    wz_host_sync::sleep_ms(STEP_MS);
                    // SAFETY: all-zero bytes state nothing, and the session is the scene's.
                    unsafe {
                        let mut stated: zext_task_attributes_t = std::mem::zeroed();
                        stated.struct_size = std::mem::size_of::<zext_task_attributes_t>();
                        stated.stop_ms = STEP_MS as u32;
                        assert_eq!(
                            zext_session_task_set_attributes(session(), 0, &stated),
                            Z_OK
                        );
                    }
                    let second = (stop(), held.called.load(Ordering::SeqCst));
                    (first.join(), second)
                });
                assert_eq!(told, ((Z_OK, true), (Z_ETIMEDOUT, false)));
            });
        });
    }

    /// `z_close` with its default options, as [`held_ended_by_two`] calls it.
    unsafe extern "C" fn close_by_default(session: *mut z_loaned_session_t) -> ZResult {
        // SAFETY: the caller's.
        unsafe { z_close(session, std::ptr::null()) }
    }

    /// Turned red by a second stop answered while the first still waits for the read task.
    #[test]
    fn two_stops_of_the_read_task_both_wait_for_its_running_callback() {
        model::check_with(SEARCH, || held_ended_by_two(zp_stop_read_task, None));
    }

    /// Turned red by a callback told its read task stopped while other threads' stops wait for it.
    #[test]
    fn a_callback_is_refused_the_stop_two_other_threads_wait_on() {
        model::check_with(SEARCH, || {
            held_ended_by_two(zp_stop_read_task, Some(zp_stop_read_task))
        });
    }

    /// Turned red by a second close answered while the read task still runs a callback.
    #[test]
    fn two_closes_both_wait_for_the_read_tasks_running_callback() {
        model::check_with(SEARCH, || held_ended_by_two(close_by_default, None));
    }

    /// zenoh-pico's `Z_CONGESTION_CONTROL_BLOCK`: a put waits for room, so its `Z_OK` promises
    /// the delivery a close must not lose. A dropped put's `Z_OK` promises none.
    const CONGESTION_BLOCK: z_congestion_control_t = 1;

    /// The payload that shows a session's puts reach the listening session's subscriber, and the
    /// burst's, told apart by their lengths.
    const CALIBRATION: &CStr = c"calibration";
    const BURST_PAYLOAD: &CStr = c"burst-08";

    /// How many small puts a burst puts before the close, by the search it is made under: two, the
    /// fewest of which one stands behind another, in every schedule of one preemption; and a few
    /// frames' worth of messages that share them, whose steps are too many for that bound.
    const BURSTS: [(usize, Search); 2] = [(2, SEARCH), (16, LONG)];

    /// The samples of each payload the listening session's subscriber received.
    #[derive(Default)]
    struct Arrivals {
        calibration: AtomicUsize,
        burst: AtomicUsize,
    }

    unsafe extern "C" fn on_arrival(sample: *const z_loaned_sample_t, context: *mut c_void) {
        // SAFETY: the context the test made, leaked; the sample is the call's.
        unsafe {
            let arrivals = &*context.cast::<Arrivals>();
            let len = z_bytes_len(z_sample_payload(sample));
            if len == CALIBRATION.to_bytes().len() {
                arrivals.calibration.fetch_add(1, Ordering::SeqCst);
            } else if len == BURST_PAYLOAD.to_bytes().len() {
                arrivals.burst.fetch_add(1, Ordering::SeqCst);
            }
        }
    }

    /// Small puts in a burst and the close on the next line: what the session still holds in the
    /// open frame of its priority, which leaves when the link falls idle, reaches the peer too, in
    /// every schedule of the close against that idle flush its search makes ([`BURSTS`]). A close
    /// that let the session go before the frame left would lose the last puts of the burst, each of
    /// which returned `Z_OK`.
    #[test]
    fn a_burst_of_small_puts_before_a_close_is_not_left_in_the_open_frame() {
        for (burst, search) in BURSTS {
            model::check_with(search, move || puts_then_closes(burst));
        }
    }

    /// Two sessions, `burst` small puts of the one that dialled and its close right after them: the
    /// other's subscriber is handed each put once.
    fn puts_then_closes(burst: usize) {
        let streams = Streams::new();
        // SAFETY: every object is the test's own, alive while it is used; the context is
        // leaked.
        unsafe {
            let listener = open(&streams, Z_CONFIG_LISTEN_KEY);
            let arrivals: &'static Arrivals = Box::leak(Box::default());
            let mut closure = std::mem::zeroed();
            assert_eq!(
                z_closure_sample(
                    &mut closure,
                    Some(on_arrival),
                    None,
                    core::ptr::from_ref(arrivals).cast_mut().cast()
                ),
                Z_OK
            );
            let view = key(c"teardown/**");
            let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
            assert_eq!(
                z_declare_subscriber(
                    z_session_loan(&listener),
                    &mut subscriber,
                    z_view_keyexpr_loan(&view),
                    z_closure_sample_move(&mut closure),
                    std::ptr::null(),
                ),
                Z_OK
            );
            let dialler = open(&streams, Z_CONFIG_CONNECT_KEY);
            assert!(
                until(|| {
                    put(&dialler, c"teardown/calibration", CALIBRATION);
                    arrivals.calibration.load(Ordering::SeqCst) > 0
                }),
                "CONTROL: no put of the dialling session reached the subscriber, so the \
                     burst measures nothing of the close"
            );
            let mut options: z_put_options_t = std::mem::zeroed();
            z_put_options_default(&mut options);
            options.congestion_control = CONGESTION_BLOCK;
            for at in 0..burst {
                assert_eq!(
                    put_with(&dialler, c"teardown/burst", BURST_PAYLOAD, Some(&options)),
                    Z_OK,
                    "the burst's put {at} was refused before the close"
                );
            }
            close(dialler);
            let arrived = || arrivals.burst.load(Ordering::SeqCst);
            assert!(
                until(|| arrived() >= burst),
                "the close left {} of {burst} small puts that returned Z_OK in the \
                     session's open frame",
                burst.saturating_sub(arrived())
            );
            assert_eq!(arrived(), burst, "a put of the burst arrived twice");
            let _ = z_undeclare_subscriber(z_subscriber_move(&mut subscriber));
            close(listener);
        }
    }

    /// The payload whose delivery stops the listening session's read task for [`STALL_MS`] of the
    /// model's clock, as a slow callback of a program's does.
    const TRIGGER: &CStr = c"trigger-that-stalls";
    const STALL_MS: u64 = 200;

    /// The length of a put that must leave as fragments, past the batch the sessions open at and
    /// within the largest message the peer rejoins (zenoh-pico's `FRAG_MAX_SIZE`).
    const TAIL_BYTES: usize = wz_session_core::caps::PICO_FRAG_MAX_BYTES - 256;
    const _: () = assert!(
        TAIL_BYTES > <PicoUnicastBatchBytes as LimitSpec>::DEFAULT,
        "a tail past one batch, or no put fragments"
    );

    /// The most tails put before the link refuses one: past what the peer's buffers of a link hold.
    const MOST_TAILS: usize = 256;

    /// What the listening session's program keeps in its stack of what the session has no room for:
    /// one batch and its length, as zenoh-pico leaves in its socket what comes while its read task
    /// is in a callback. The bytes a callback reads are the link's still, so a queue of one batch
    /// has no room for a second while it runs.
    const STACK_BYTES: usize = <PicoUnicastBatchBytes as LimitSpec>::DEFAULT + 2;

    /// The bytes of tail `at`: each byte says where it stands and in which tail, so a chain cut
    /// short, or joined of two, is no tail.
    fn tail(at: usize) -> Vec<u8> {
        (0..TAIL_BYTES)
            .map(|byte| ((byte + 7 * at) % 251) as u8)
            .collect()
    }

    /// What the listening session's subscriber heard: the calibration, whether its read task
    /// stands in the stall, and every other payload whole.
    #[derive(Default)]
    struct Tails {
        calibrated: AtomicBool,
        stalled: AtomicBool,
        heard: Mutex<Vec<Vec<u8>>>,
    }

    unsafe extern "C" fn on_tail(sample: *const z_loaned_sample_t, context: *mut c_void) {
        // SAFETY: the context the test made, leaked; the sample is the call's.
        let (tails, payload) = unsafe {
            let mut slice: wz_capi_pico::z_owned_slice_t = std::mem::zeroed();
            assert_eq!(
                wz_capi_pico::z_bytes_to_slice(z_sample_payload(sample), &mut slice),
                Z_OK
            );
            let loaned = wz_capi_pico::z_slice_loan(&slice);
            let bytes = std::slice::from_raw_parts(
                wz_capi_pico::z_slice_data(loaned),
                wz_capi_pico::z_slice_len(loaned),
            )
            .to_vec();
            wz_capi_pico::z_slice_drop(wz_capi_pico::z_slice_move(&mut slice));
            (&*context.cast::<Tails>(), bytes)
        };
        if payload == CALIBRATION.to_bytes() {
            tails.calibrated.store(true, Ordering::SeqCst);
        } else if payload == TRIGGER.to_bytes() {
            tails.stalled.store(true, Ordering::SeqCst);
            wz_host_sync::sleep_ms(STALL_MS);
            tails.stalled.store(false, Ordering::SeqCst);
        } else {
            tails.heard.lock().push(payload);
        }
    }

    /// Fragmented puts behind a peer that stopped reading, and the close on the next line: every
    /// put that returned `Z_OK` reaches the peer whole and in its order, however much of it the
    /// session still held when the close came, as zenoh-pico's put, which writes in its own call,
    /// leaves nothing for its close to lose. The puts go on until the link has no room for one, the
    /// peer's read task still in its callback as the close begins. Turned red by a close that lets
    /// the session go with frames queued, or that cuts a chain of fragments short.
    #[test]
    fn puts_behind_a_peer_that_stopped_reading_all_arrive_before_a_close_ends() {
        model::check_with(LONG, || {
            let streams = Streams::new();
            streams.keep_refused(STACK_BYTES);
            // SAFETY: every object is the test's own, alive while it is used; the context is
            // leaked.
            unsafe {
                let listener = open(&streams, Z_CONFIG_LISTEN_KEY);
                let tails: &'static Tails = Box::leak(Box::default());
                let mut subscriber = subscriber_on(
                    &listener,
                    c"teardown/**",
                    on_tail,
                    core::ptr::from_ref(tails).cast_mut().cast(),
                );
                let dialler = open(&streams, Z_CONFIG_CONNECT_KEY);
                assert!(
                    until(|| {
                        put(&dialler, c"teardown/calibration", CALIBRATION);
                        tails.calibrated.load(Ordering::SeqCst)
                    }),
                    "CONTROL: no put of the dialling session reached the subscriber"
                );
                put(&dialler, c"teardown/stall", TRIGGER);
                assert!(
                    until(|| tails.stalled.load(Ordering::SeqCst)),
                    "CONTROL: the peer's callback never stalled"
                );
                let mut options: z_put_options_t = std::mem::zeroed();
                z_put_options_default(&mut options);
                options.congestion_control = CONGESTION_BLOCK;
                let mut made = 0;
                while streams.refused_for_room() == 0 && made < MOST_TAILS {
                    let payload = tail(made);
                    let view = key(c"teardown/tail");
                    let mut bytes = std::mem::zeroed();
                    assert_eq!(
                        wz_capi_pico::z_bytes_copy_from_buf(
                            &mut bytes,
                            payload.as_ptr(),
                            payload.len()
                        ),
                        Z_OK
                    );
                    assert_eq!(
                        z_put(
                            z_session_loan(&dialler),
                            z_view_keyexpr_loan(&view),
                            z_bytes_move(&mut bytes),
                            &options,
                        ),
                        Z_OK,
                        "tail {made} was refused before the close"
                    );
                    made += 1;
                }
                assert!(
                    streams.refused_for_room() > 0,
                    "CONTROL: {made} tails and the link had room for each"
                );
                assert!(
                    tails.stalled.load(Ordering::SeqCst),
                    "CONTROL: the peer reads again before the close"
                );
                close(dialler);
                let _ = until(|| tails.heard.lock().len() >= made);
                let heard = tails.heard.lock();
                assert_eq!(
                    heard.len(),
                    made,
                    "of {made} tails that returned Z_OK the peer heard {}",
                    heard.len()
                );
                for (at, payload) in heard.iter().enumerate() {
                    assert!(
                        *payload == tail(at),
                        "tail {at} arrived as {} other bytes",
                        payload.len()
                    );
                }
                drop(heard);
                assert_eq!(
                    streams.kept_refused(),
                    0,
                    "bytes the peer's session refused were never handed in again"
                );
                let _ = z_undeclare_subscriber(z_subscriber_move(&mut subscriber));
                close(listener);
            }
        });
    }

    /// The key a round trip's ping is put on, and the one its answer comes back on.
    const PING: &CStr = c"rtt/ping";
    const PONG: &CStr = c"rtt/pong";

    /// The round trips a scenario makes once the first came back, and once a paused one was given
    /// up. Each ping is told apart by its length, which the answer keeps: an answer to an earlier
    /// ping never ends a later one's wait.
    const ROUND_TRIPS: usize = 4;

    /// The length of the first ping, the one the calibration puts until it comes back.
    const FIRST_PING: usize = 8;

    /// The length of the ping a paused scenario pauses on ([`Pause`]): the first after the
    /// calibration.
    const PAUSED_PING: usize = FIRST_PING + 1;

    /// How long of the model's time the pinging thread waits for an answer before it gives the
    /// round trip up, as a probe's ping gives one up at its timeout.
    const ROUND_TRIP_MS: u64 = 1_000;

    /// How long of the model's time a pause holds its thread: past a round trip's timeout, and
    /// past the keep-alive and the timed waits of either session, so each fires while it lasts.
    const PAUSE_MS: u64 = 3 * ROUND_TRIP_MS / 2;

    /// Where one round trip's thread is held off its core, as a host that runs one thread at a
    /// time holds a thread for longer than the round trip's timeout.
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Pause {
        /// No thread paused.
        Never,
        /// The answering session's read task, in its callback, inside its batch window where it
        /// opens one, before the answer is put.
        Answer,
        /// The pinging thread, inside its batch window where it opens one, before the ping is put.
        Ping,
    }

    /// How many times each round trip of [`ROUND_TRIPS`] came to one end, by its ping's length.
    #[derive(Default)]
    struct Heard([AtomicUsize; ROUND_TRIPS]);

    impl Heard {
        /// Count the round trip whose ping is `len` bytes long; one before them is not counted.
        fn count(&self, len: usize) {
            if let Some(at) = len.checked_sub(PAUSED_PING + 1) {
                self.0[at].fetch_add(1, Ordering::SeqCst);
            }
        }

        fn counts(&self) -> [usize; ROUND_TRIPS] {
            core::array::from_fn(|at| self.0[at].load(Ordering::SeqCst))
        }
    }

    /// The answering session's side of a round trip: its publisher on [`PONG`], its session,
    /// whether each answer is made inside a batch window, as a program that batches its puts makes
    /// it, the pause it makes in [`PAUSED_PING`]'s answer, and what it counted: the pings it heard
    /// and the answers its put refused.
    struct Answerer {
        session: *const z_owned_session_t,
        publisher: z_owned_publisher_t,
        batched: bool,
        pause: Pause,
        heard: Heard,
        refused: AtomicUsize,
    }

    /// The pinging session's side of a round trip: the length of the last answer it heard, and how
    /// many times it heard each.
    #[derive(Default)]
    struct Pinger {
        last: AtomicUsize,
        heard: Heard,
    }

    /// The answering session's callback: the ping's payload put back on [`PONG`] at once, from
    /// the read task that delivered it, read out of the sample as the field zenoh-pico's pong
    /// program reads it as (`vendor/zenoh-pico/examples/unix/c11/z_pong.c` @
    /// `z_owned_bytes_t payload = {._val = sample->payload};`).
    unsafe extern "C" fn on_ping(sample: *const z_loaned_sample_t, context: *mut c_void) {
        // SAFETY: the context the test made, leaked, whose session outlives its subscriber; the
        // sample is the call's.
        unsafe {
            let answerer = &*context.cast::<Answerer>();
            let session = z_session_loan(&*answerer.session);
            let len = z_bytes_len(z_sample_payload(sample));
            answerer.heard.count(len);
            let mut payload =
                core::ptr::read(z_sample_payload(sample).cast::<wz_capi_pico::z_owned_bytes_t>());
            if answerer.batched {
                let _ = zp_batch_start(session);
            }
            if answerer.pause == Pause::Answer && len == PAUSED_PING {
                wz_host_sync::sleep_ms(PAUSE_MS);
            }
            let put = z_publisher_put(
                z_publisher_loan(&answerer.publisher),
                z_bytes_move(&mut payload),
                std::ptr::null(),
            );
            answerer
                .refused
                .fetch_add(usize::from(put != Z_OK), Ordering::SeqCst);
            if answerer.batched {
                let _ = zp_batch_stop(session);
            }
        }
    }

    /// The pinging session's callback: it notes the answer's length and counts it.
    unsafe extern "C" fn on_pong(sample: *const z_loaned_sample_t, context: *mut c_void) {
        // SAFETY: the context the test made, leaked; the sample is the call's.
        unsafe {
            let pinger = &*context.cast::<Pinger>();
            let len = z_bytes_len(z_sample_payload(sample));
            pinger.heard.count(len);
            pinger.last.store(len, Ordering::SeqCst);
        }
    }

    /// A publisher of `session`'s on `at`.
    ///
    /// # Safety
    /// `session` is an open session of the test's.
    unsafe fn publisher_on(session: &z_owned_session_t, at: &CStr) -> z_owned_publisher_t {
        // SAFETY: the caller's.
        unsafe {
            let view = key(at);
            let mut publisher: z_owned_publisher_t = std::mem::zeroed();
            assert_eq!(
                z_declare_publisher(
                    z_session_loan(session),
                    &mut publisher,
                    z_view_keyexpr_loan(&view),
                    std::ptr::null(),
                ),
                Z_OK
            );
            publisher
        }
    }

    /// A subscriber of `session`'s on `at` that calls `call` with `context`.
    ///
    /// # Safety
    /// `session` is an open session of the test's; `context` is what `call` reads, alive while
    /// the subscriber is.
    unsafe fn subscriber_on(
        session: &z_owned_session_t,
        at: &CStr,
        call: unsafe extern "C" fn(*const z_loaned_sample_t, *mut c_void),
        context: *mut c_void,
    ) -> z_owned_subscriber_t {
        // SAFETY: the caller's.
        unsafe {
            let mut closure = std::mem::zeroed();
            assert_eq!(
                z_closure_sample(&mut closure, Some(call), None, context),
                Z_OK
            );
            let view = key(at);
            let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
            assert_eq!(
                z_declare_subscriber(
                    z_session_loan(session),
                    &mut subscriber,
                    z_view_keyexpr_loan(&view),
                    z_closure_sample_move(&mut closure),
                    std::ptr::null(),
                ),
                Z_OK
            );
            subscriber
        }
    }

    /// Put a ping of `len` bytes through `publisher`, inside a batch window of `session` where
    /// `batched`, as a program that batches its puts opens and closes one around each, the thread
    /// held for [`PAUSE_MS`] before the put where `pause`.
    ///
    /// # Safety
    /// `session` is an open session of the test's and `publisher` one of its publishers.
    unsafe fn ping(
        session: &z_owned_session_t,
        publisher: &z_owned_publisher_t,
        len: usize,
        batched: bool,
        pause: bool,
    ) {
        let text = std::ffi::CString::new("p".repeat(len)).expect("no NUL in the ping");
        // SAFETY: the caller's; the payload is the test's own.
        unsafe {
            let mut bytes = std::mem::zeroed();
            assert_eq!(z_bytes_copy_from_str(&mut bytes, text.as_ptr()), Z_OK);
            if batched {
                assert_eq!(zp_batch_start(z_session_loan(session)), Z_OK);
            }
            if pause {
                wz_host_sync::sleep_ms(PAUSE_MS);
            }
            assert_eq!(
                z_publisher_put(
                    z_publisher_loan(publisher),
                    z_bytes_move(&mut bytes),
                    std::ptr::null()
                ),
                Z_OK
            );
            if batched {
                assert_eq!(zp_batch_stop(z_session_loan(session)), Z_OK);
            }
        }
    }

    /// Whether `last` reads `len` within [`ROUND_TRIP_MS`] of the model's clock, read every
    /// [`STEP_MS`] of it: a round trip's wait as a probe's ping makes it, its clock moving
    /// while it waits.
    fn answered(last: &AtomicUsize, len: usize) -> bool {
        let mut waited = 0;
        while last.load(Ordering::SeqCst) != len {
            if waited >= ROUND_TRIP_MS {
                return false;
            }
            wz_host_sync::sleep_ms(STEP_MS);
            waited += STEP_MS;
        }
        true
    }

    /// Round trips between a listening session that answers each ping from its subscriber's
    /// callback and a dialling session whose program's thread puts each ping and waits for its
    /// answer, both inside a batch window around each put where `batched`.
    ///
    /// With no pause, each round trip comes back with the model's clock where it stood: the
    /// pinging thread spins, so the clock moves on to the earliest deadline only where every other
    /// thread sleeps, and a ping or an answer left for a timer of its own to send, or for a wait to
    /// end, shows as the time the round trip took.
    ///
    /// With a pause, the round trip of [`PAUSED_PING`] has a thread held past its timeout, and is
    /// given up; every round trip after it comes back within its timeout, so a round trip given
    /// up leaves neither session unable to carry the next.
    ///
    /// Each round trip of [`ROUND_TRIPS`] is made once: the answering session heard its ping once
    /// and its put of the answer was taken, and the pinging session heard the answer once, read
    /// when both sessions are closed and no thread of them may count more. `state` writes what the
    /// pinging session's config states.
    fn round_trips(batched: bool, pause: Pause, state: impl FnOnce(&mut z_owned_config_t)) {
        let streams = Streams::new();
        // SAFETY: every object is the test's own, alive while it is used; the contexts are leaked,
        // and the answerer's session outlives the subscriber that reads it.
        unsafe {
            let listener = open(&streams, Z_CONFIG_LISTEN_KEY);
            let answerer: &'static Answerer = Box::leak(Box::new(Answerer {
                session: &listener,
                publisher: publisher_on(&listener, PONG),
                batched,
                pause,
                heard: Heard::default(),
                refused: AtomicUsize::new(0),
            }));
            let mut pinged = subscriber_on(
                &listener,
                PING,
                on_ping,
                core::ptr::from_ref(answerer).cast_mut().cast(),
            );
            let dialler = open_with(&streams, Z_CONFIG_CONNECT_KEY, state);
            let pinger: &'static Pinger = Box::leak(Box::default());
            let last = &pinger.last;
            let mut answers = subscriber_on(
                &dialler,
                PONG,
                on_pong,
                core::ptr::from_ref(pinger).cast_mut().cast(),
            );
            let mut pings = publisher_on(&dialler, PING);
            assert!(
                until(|| {
                    ping(&dialler, &pings, FIRST_PING, batched, false);
                    last.load(Ordering::SeqCst) == FIRST_PING
                }),
                "CONTROL: no ping came back, so no round trip is measured"
            );
            if pause != Pause::Never {
                ping(&dialler, &pings, PAUSED_PING, batched, pause == Pause::Ping);
                // The paused round trip's own answer may come in its wait or after it; what it
                // must not do is take a later round trip with it.
                let _ = answered(last, PAUSED_PING);
            }
            for at in 1..=ROUND_TRIPS {
                let len = PAUSED_PING + at;
                let began = model::now_ns();
                ping(&dialler, &pings, len, batched, false);
                if pause == Pause::Never {
                    while last.load(Ordering::SeqCst) != len
                        && model::now_ns() - began < WAIT_MS * 1_000_000
                    {
                        wz_host_sync::spin_loop();
                    }
                    let took = model::now_ns() - began;
                    assert_eq!(
                        last.load(Ordering::SeqCst),
                        len,
                        "round trip {at} (batching {batched}) never came back"
                    );
                    assert_eq!(
                        took, 0,
                        "round trip {at} (batching {batched}) took {took} ns of the model's \
                         clock: its ping or its answer waited for a timer or a wait's end to be sent"
                    );
                } else {
                    assert!(
                        answered(last, len),
                        "round trip {at} (batching {batched}) after the one given up did not come \
                         back within {ROUND_TRIP_MS} ms: the last answer heard was {} bytes long",
                        last.load(Ordering::SeqCst)
                    );
                }
            }
            let _ = z_undeclare_publisher(z_publisher_move(&mut pings));
            let _ = z_undeclare_subscriber(z_subscriber_move(&mut answers));
            close(dialler);
            let _ = z_undeclare_subscriber(z_subscriber_move(&mut pinged));
            close(listener);
            assert_eq!(
                (
                    answerer.heard.counts(),
                    answerer.refused.load(Ordering::SeqCst),
                    pinger.heard.counts(),
                ),
                ([1; ROUND_TRIPS], 0, [1; ROUND_TRIPS]),
                "the pings heard, the answers refused and the answers heard, a round trip each"
            );
        }
    }

    /// CONTROL of the one below: a round trip whose puts open no batch window comes back with
    /// the model's clock where it stood, in every schedule searched.
    #[test]
    fn a_round_trip_comes_back_without_the_clock() {
        model::check_with(LONG, || round_trips(false, Pause::Never, |_config| ()));
    }

    /// As above, the pinging session a peer: a client opens its session another way, and a peer's
    /// reader reads faces a listener may add to.
    #[test]
    fn a_peers_round_trip_comes_back_without_the_clock() {
        model::check_with(LONG, || {
            round_trips(false, Pause::Never, |config| {
                // SAFETY: the config is the scenario's own.
                unsafe { state_in(config, Z_CONFIG_MODE_KEY, c"peer") };
            });
        });
    }

    /// As above, the pinging session a client with the receive buffers of a library built for no
    /// operating system: an answer left unread for want of a buffer, or a put that waits for
    /// one its answer's delivery holds, ends the round trips.
    #[cfg(feature = "config-limits")]
    #[test]
    fn a_round_trip_over_pools_of_two_comes_back_without_the_clock() {
        model::check_with(LONG, || {
            round_trips(false, Pause::Never, |config| {
                // SAFETY: the config is the scenario's own.
                unsafe {
                    state_in(
                        config,
                        wz_capi_pico::config_limits::ZEXT_CONFIG_LIMITS_KEY,
                        c"RX_POOL_BUFFERS=2",
                    )
                };
            });
        });
    }

    /// A round trip whose ping and answer are each put inside a batch window, opened and closed
    /// around the put as a program that batches its puts does, comes back with the model's clock
    /// where it stood in every schedule searched: the window's close sends what it holds, and no
    /// thread is left to send it at a timer.
    #[test]
    fn a_batched_round_trip_comes_back_without_the_clock() {
        model::check_with(LONG, || round_trips(true, Pause::Never, |_config| ()));
    }

    /// A round trip whose answering read task is held past the round trip's timeout before it
    /// answers is given up, and the round trips after it come back within theirs.
    #[test]
    fn round_trips_after_an_answer_held_past_its_timeout_come_back() {
        model::check_with(SAMPLED, || round_trips(false, Pause::Answer, |_config| ()));
    }

    /// As above, the answer held inside the answering session's batch window.
    #[test]
    fn batched_round_trips_after_an_answer_held_past_its_timeout_come_back() {
        model::check_with(SAMPLED, || round_trips(true, Pause::Answer, |_config| ()));
    }

    /// A round trip whose pinging thread is held past the round trip's timeout before it puts
    /// the ping is given up, and the round trips after it come back within theirs.
    #[test]
    fn round_trips_after_a_ping_held_past_its_timeout_come_back() {
        model::check_with(SAMPLED, || round_trips(false, Pause::Ping, |_config| ()));
    }

    /// As above, the ping held inside the pinging session's batch window.
    #[test]
    fn batched_round_trips_after_a_ping_held_past_its_timeout_come_back() {
        model::check_with(SAMPLED, || round_trips(true, Pause::Ping, |_config| ()));
    }

    /// The key the dialling session puts its last messages on, and how many it puts before it
    /// closes.
    const STOP: &CStr = c"rtt/stop";
    const STOPS: usize = 3;

    /// The teardown a program makes of a dialling session whose peer closed: a few last puts, the
    /// close, the drop of each publisher and the drop of the session, each a call that returns with
    /// the model's clock where it stood. A round trip came back before the peer closed, answered
    /// from inside its callback; the network then answers the session's dials as `answers` says,
    /// and the teardown finds its read task dialling the lost endpoint again. A teardown whose peer
    /// is open is an idle close, one behind a burst of puts and one beside a callback that writes,
    /// each a scenario of its own here.
    fn tears_down(answers: Answers) {
        let streams = Streams::new();
        // SAFETY: every object is the test's own, alive while it is used; the contexts are leaked,
        // and the answerer's session outlives the subscriber that reads it.
        unsafe {
            let listener = open(&streams, Z_CONFIG_LISTEN_KEY);
            let answerer: &'static Answerer = Box::leak(Box::new(Answerer {
                session: &listener,
                publisher: publisher_on(&listener, PONG),
                batched: false,
                pause: Pause::Never,
                heard: Heard::default(),
                refused: AtomicUsize::new(0),
            }));
            let mut pinged = subscriber_on(
                &listener,
                PING,
                on_ping,
                core::ptr::from_ref(answerer).cast_mut().cast(),
            );
            let from = streams.next_session();
            let mut dialler = open(&streams, Z_CONFIG_CONNECT_KEY);
            let pinger: &'static Pinger = Box::leak(Box::default());
            let _answers = subscriber_on(
                &dialler,
                PONG,
                on_pong,
                core::ptr::from_ref(pinger).cast_mut().cast(),
            );
            let mut publishers = [publisher_on(&dialler, PING), publisher_on(&dialler, STOP)];
            assert!(
                until(|| {
                    ping(&dialler, &publishers[0], FIRST_PING, false, false);
                    pinger.last.load(Ordering::SeqCst) == FIRST_PING
                }),
                "CONTROL: no ping came back, so the sessions never spoke"
            );
            streams.answer_dials(from, Streams::LOCATOR, answers);
            let _ = z_undeclare_subscriber(z_subscriber_move(&mut pinged));
            close(listener);
            assert!(
                until(|| streams.dials(from, Streams::LOCATOR).len() > 1),
                "CONTROL: the session whose peer closed never dialled it again"
            );

            let began = model::now_ns();
            for _ in 0..STOPS {
                let mut bytes = std::mem::zeroed();
                assert_eq!(z_bytes_copy_from_str(&mut bytes, c"stop".as_ptr()), Z_OK);
                // What a put to a peer that is gone answers is no question of a teardown's.
                let _ = z_publisher_put(
                    z_publisher_loan(&publishers[1]),
                    z_bytes_move(&mut bytes),
                    std::ptr::null(),
                );
            }
            z_close(z_session_loan_mut(&mut dialler), std::ptr::null());
            for publisher in &mut publishers {
                z_publisher_drop(z_publisher_move(publisher));
            }
            z_session_drop(z_session_move(&mut dialler));
            let took = model::now_ns() - began;
            assert_eq!(
                took, 0,
                "the teardown waited {took} ns of the model's clock, its dials answered {answers:?}"
            );
        }
    }

    /// A session whose peer closed tears down while its read task dials the lost endpoint over
    /// and over, each dial refused at once.
    #[test]
    fn a_session_whose_dials_are_refused_tears_down_without_the_clock() {
        model::check_with(SEARCH, || tears_down(Answers::Refused));
    }

    /// As above, the dial under way and never answered, as a host's that refuses a connection only
    /// after tries of its own. Turned red by a dial the read task waits for with the session held,
    /// which the teardown then waits for without end.
    #[test]
    fn a_session_whose_dial_is_never_answered_tears_down_without_the_clock() {
        model::check_with(SEARCH, || tears_down(Answers::Late));
    }

    /// A close with nothing to send returns without the model's clock moving: a drain that ended
    /// on a clock, not when its queue is empty, would hold every idle close for its window, which
    /// the model's clock reads exactly, with no host speed in it.
    #[test]
    fn an_idle_close_returns_without_waiting_on_the_clock() {
        model::check_with(SEARCH, || {
            let streams = Streams::new();
            // SAFETY: every object is the test's own, alive while it is used.
            unsafe {
                let listener = open(&streams, Z_CONFIG_LISTEN_KEY);
                let mut dialler = open(&streams, Z_CONFIG_CONNECT_KEY);
                let began = model::now_ns();
                z_close(z_session_loan_mut(&mut dialler), std::ptr::null());
                let took = model::now_ns() - began;
                z_session_drop(z_session_move(&mut dialler));
                assert_eq!(
                    took, 0,
                    "an idle close waited {took} ns of the model's clock: its drain ends on a \
                         clock, not when its queue is empty"
                );
                close(listener);
            }
        });
    }

    /// What the callback that writes while its session closes shares with the program.
    struct Writing {
        session: *const z_owned_session_t,
        publisher: z_owned_publisher_t,
        /// The callback runs, and the close is the program's next call.
        entered: AtomicBool,
        closing: AtomicBool,
        /// What the session's put and the publisher's put the callback made answered.
        codes: Mutex<Option<(ZResult, ZResult)>>,
    }

    /// The first sample's call waits until the program is about to close the session, puts until a
    /// put is refused, then puts through the publisher once.
    unsafe extern "C" fn on_write_until_refused(
        _sample: *const z_loaned_sample_t,
        context: *mut c_void,
    ) {
        // SAFETY: the context the test made, leaked, whose session and publisher outlive the
        // subscriber.
        unsafe {
            let writing = &*context.cast::<Writing>();
            if writing.entered.swap(true, Ordering::SeqCst) {
                return;
            }
            until(|| writing.closing.load(Ordering::SeqCst));
            let mut put = Z_OK;
            until(|| {
                put = put_with(&*writing.session, c"closing/w", c"w", None);
                put != Z_OK
            });
            let mut bytes = std::mem::zeroed();
            assert_eq!(z_bytes_copy_from_str(&mut bytes, c"p".as_ptr()), Z_OK);
            let published = z_publisher_put(
                z_publisher_loan(&writing.publisher),
                z_bytes_move(&mut bytes),
                std::ptr::null(),
            );
            *writing.codes.lock() = Some((put, published));
        }
    }

    /// A session's put and a publisher's put made once the session's close has begun are refused
    /// as on the closed session, though the close still waits for the read task, whose callback
    /// makes them, before it ends the session, in every schedule of the close against the
    /// callback. The CONTROL is the session's put before the close, sent. Turned red by a door that
    /// reads the session closed only once it ended (`life_refusal` reading
    /// `Session::has_ended`), which sends a callback's put on the link the close has not ended.
    #[test]
    fn a_write_made_once_the_close_has_begun_is_refused_as_on_a_closed_session() {
        model::check_with(SEARCH, || {
            let streams = Streams::new();
            // SAFETY: every object is the test's own, alive while it is used; the context is
            // leaked, and the session and its publisher outlive the subscriber that reads them.
            unsafe {
                let listener = open(&streams, Z_CONFIG_LISTEN_KEY);
                let mut dialler = open(&streams, Z_CONFIG_CONNECT_KEY);
                let writing: &'static mut Writing = Box::leak(Box::new(Writing {
                    session: &dialler,
                    publisher: publisher_on(&dialler, c"closing/p"),
                    entered: AtomicBool::new(false),
                    closing: AtomicBool::new(false),
                    codes: Mutex::new(None),
                }));
                let context = core::ptr::from_mut(writing);
                let writing = &*context;
                let mut subscriber = subscriber_on(
                    &dialler,
                    c"closing/a",
                    on_write_until_refused,
                    context.cast(),
                );
                assert_eq!(
                    put_with(&dialler, c"closing/w", c"w", None),
                    Z_OK,
                    "CONTROL: a put before the close"
                );
                assert!(
                    until(|| {
                        put(&listener, c"closing/a", c"a");
                        writing.entered.load(Ordering::SeqCst)
                    }),
                    "CONTROL: the callback was not called"
                );
                writing.closing.store(true, Ordering::SeqCst);
                let closed = z_close(z_session_loan_mut(&mut dialler), std::ptr::null());
                assert_eq!(closed, Z_OK);
                assert_eq!(
                    *writing.codes.lock(),
                    Some((Z_ERR_SESSION_CLOSED, Z_ERR_SESSION_CLOSED)),
                    "the session's put and the publisher's put once the close began"
                );
                let _ = z_undeclare_subscriber(z_subscriber_move(&mut subscriber));
                z_publisher_drop(z_publisher_move(&mut (*context).publisher));
                z_session_drop(z_session_move(&mut dialler));
                close(listener);
            }
        });
    }

    /// What the callback that waits for its session's close shares with the program.
    struct Awaiting {
        session: *const z_owned_session_t,
        /// The callback runs, and the close is the program's next call.
        entered: AtomicBool,
        /// Whether the callback read the session closed before it gave up.
        read_closed: Mutex<Option<bool>>,
    }

    /// The first sample's call waits until its session reads closed, as a callback that loops for as
    /// long as its session is open does.
    unsafe extern "C" fn on_wait_for_the_close(
        _sample: *const z_loaned_sample_t,
        context: *mut c_void,
    ) {
        // SAFETY: the context the test made, leaked, whose session outlives the subscriber.
        unsafe {
            let awaiting = &*context.cast::<Awaiting>();
            if awaiting.entered.swap(true, Ordering::SeqCst) {
                return;
            }
            let closed = until(|| z_session_is_closed(z_session_loan(&*awaiting.session)));
            *awaiting.read_closed.lock() = Some(closed);
        }
    }

    /// A callback that goes on until its session reads closed ends by the session's close, which
    /// waits for that callback: the session is closed from the moment its close is called, in every
    /// schedule of the close against the callback, and the close returns once the callback has. The
    /// CONTROL is the session before its close, open. Turned red by a session that reads closed only
    /// once its close is past that wait (`Session::close` raising no `Standing::BEGUN`), where the
    /// close and the callback wait for each other.
    #[test]
    fn a_callback_that_waits_for_its_sessions_close_reads_it_closed_as_the_close_waits() {
        model::check_with(SEARCH, || {
            let streams = Streams::new();
            // SAFETY: every object is the test's own, alive while it is used; the context is
            // leaked, and the session outlives the subscriber that reads it.
            unsafe {
                let listener = open(&streams, Z_CONFIG_LISTEN_KEY);
                let mut dialler = open(&streams, Z_CONFIG_CONNECT_KEY);
                let awaiting: &'static Awaiting = Box::leak(Box::new(Awaiting {
                    session: &dialler,
                    entered: AtomicBool::new(false),
                    read_closed: Mutex::new(None),
                }));
                let mut subscriber = subscriber_on(
                    &dialler,
                    c"closing/a",
                    on_wait_for_the_close,
                    core::ptr::from_ref(awaiting).cast_mut().cast(),
                );
                assert!(
                    until(|| {
                        put(&listener, c"closing/a", c"a");
                        awaiting.entered.load(Ordering::SeqCst)
                    }),
                    "CONTROL: the callback was not called"
                );
                assert!(
                    !z_session_is_closed(z_session_loan(&dialler)),
                    "CONTROL: open before its close"
                );
                let closed = z_close(z_session_loan_mut(&mut dialler), std::ptr::null());
                assert_eq!(closed, Z_OK);
                assert_eq!(
                    *awaiting.read_closed.lock(),
                    Some(true),
                    "what the callback read before the close that waited for it returned"
                );
                assert!(z_session_is_closed(z_session_loan(&dialler)), "closed");
                let _ = z_undeclare_subscriber(z_subscriber_move(&mut subscriber));
                z_session_drop(z_session_move(&mut dialler));
                close(listener);
            }
        });
    }

    /// What a thread that answers a kept query beside its session's close shares with the program.
    struct Replying {
        query: z_owned_query_t,
        /// What each reply answered, in the order they were made.
        codes: Mutex<Vec<ZResult>>,
    }

    impl Replying {
        /// Answer the query by each door of a reply: a value, an error, a delete, and a value again.
        ///
        /// # Safety
        /// On a thread of a model's run, with no other thread at the query.
        unsafe fn answers(&self) {
            // SAFETY: the caller's; every payload is made here.
            unsafe {
                let query = z_query_loan(&self.query);
                let at = z_query_keyexpr(query);
                let payload = || {
                    let mut bytes = std::mem::zeroed();
                    assert_eq!(z_bytes_copy_from_str(&mut bytes, SAID.as_ptr()), Z_OK);
                    bytes
                };
                let value =
                    || z_query_reply(query, at, z_bytes_move(&mut payload()), std::ptr::null());
                let mut codes = vec![value()];
                codes.push(z_query_reply_err(
                    query,
                    z_bytes_move(&mut payload()),
                    std::ptr::null(),
                ));
                codes.push(z_query_reply_del(query, at, std::ptr::null()));
                codes.push(value());
                *self.codes.lock() = codes;
            }
        }
    }

    /// Each reply made on one thread while another closes the session reaches the peer that asked, or
    /// is told that the session closed, whichever door it is made by, and none after one so told is
    /// answered taken: in every schedule of the close against the thread that answers, those among
    /// them where the close takes the session's row from the table of engines between a door's look
    /// at the session and its reach of it, and where the door waits for the hold the close does so
    /// in. The CONTROL is that some reply of the search reaches the peer and some is told of the
    /// close. Turned red by a reach that finds the row over answered as a reply sent
    /// (`Route::reply`).
    #[test]
    fn a_reply_beside_a_close_is_sent_or_told_of_it() {
        let sent = Arc::new(AtomicUsize::new(0));
        let refused = Arc::new(AtomicUsize::new(0));
        let (of_sent, of_refused) = (Arc::clone(&sent), Arc::clone(&refused));
        model::check_with(SEARCH, move || {
            let streams = Streams::new();
            // SAFETY: every object is the test's own, alive while it is used; contexts are leaked.
            unsafe {
                let asking = open(&streams, Z_CONFIG_LISTEN_KEY);
                let mut far = open(&streams, Z_CONFIG_CONNECT_KEY);
                let (keeper, queryable) = keep_queries(&far);
                let mut asks = Vec::new();
                let asked = until(|| {
                    asks.push(ask_with(&asking, |options| {
                        options.consolidation = z_query_consolidation_none();
                    }));
                    !keeper.kept.lock().is_empty()
                });
                assert!(asked, "CONTROL: no get reached the far end's queryable");
                let query = keeper.kept.lock().remove(0);
                let mut replying = Replying {
                    query,
                    codes: Mutex::new(Vec::new()),
                };
                let at = core::ptr::from_ref(&replying) as usize;
                model::scope(|scope| {
                    // The query is this thread's until the scope ends.
                    scope.spawn(move || (*(at as *const Replying)).answers());
                    let closed = z_close(z_session_loan_mut(&mut far), std::ptr::null());
                    assert_eq!(closed, Z_OK);
                });
                let codes = core::mem::take(&mut *replying.codes.lock());
                let taken = codes.iter().take_while(|code| **code == Z_OK).count();
                assert!(
                    codes[taken..]
                        .iter()
                        .all(|code| *code == Z_ERR_SESSION_CLOSED),
                    "each reply behind the first refused is told of the close: {codes:?}"
                );
                assert!(
                    until(|| asks
                        .iter()
                        .all(|asked| asked.completions.load(Ordering::SeqCst) != 0)),
                    "each get ends"
                );
                let heard: usize = asks
                    .iter()
                    .map(|asked| asked.said.load(Ordering::SeqCst))
                    .sum();
                assert_eq!(heard, taken, "what the peer got of {codes:?}");
                of_sent.fetch_add(taken, Ordering::SeqCst);
                of_refused.fetch_add(codes.len() - taken, Ordering::SeqCst);
                z_query_drop(z_query_move(&mut replying.query));
                let_queries_go(keeper, queryable);
                z_session_drop(z_session_move(&mut far));
                close(asking);
            }
        });
        let of = |count: &AtomicUsize| count.load(Ordering::SeqCst);
        assert!(
            of(&sent) > 0 && of(&refused) > 0,
            "CONTROL: replies fell on both sides of the close"
        );
    }

    /// An open whose peer takes the connection and never says a word, and one whose peer never takes
    /// it, each fail when the time an open gives an endpoint (`PICO_CONNECT_TIMEOUT_MS`) has passed
    /// on the model's clock and not before: the first with the code of a read nobody answered in
    /// time, its InitSyn said once, the second with that of a link that did not open, and each with
    /// its link closed. An open is
    /// of one thread until its link is up, so its one order is the whole search. Turned red by an
    /// open that waits for its peer with no bound, which the model reports as a run that never ends,
    /// by one bounded by another time, or by one that leaves its link open.
    #[cfg(feature = "link-tcp")]
    #[test]
    fn an_open_its_peer_never_answers_fails_as_its_time_passes() {
        for (answers, code) in [
            (Answers::Bare, Z_ERR_TRANSPORT_RX_DURATION_EXPIRED),
            (Answers::Late, Z_ERR_TRANSPORT_OPEN_FAILED),
        ] {
            model::simulate(move || {
                let streams = Streams::new();
                streams.answer_dials(streams.next_session(), Streams::LOCATOR, answers);
                streams.record_next();
                let began = model::now_ns();
                // SAFETY: every object is the test's own, alive while it is used.
                let opened = unsafe {
                    let mut config: z_owned_config_t = std::mem::zeroed();
                    assert_eq!(z_config_default(&mut config), Z_OK);
                    let connect = zp_config_insert(
                        z_config_loan_mut(&mut config),
                        Z_CONFIG_CONNECT_KEY,
                        Streams::LOCATOR.as_ptr(),
                    );
                    assert_eq!(connect, Z_OK);
                    streams.carry(&mut config);
                    let mut session: z_owned_session_t = std::mem::zeroed();
                    let opened = z_open(&mut session, z_config_move(&mut config), std::ptr::null());
                    assert!(
                        !z_internal_session_check(&session),
                        "{answers:?}: a refused open leaves its session null"
                    );
                    opened
                };
                let took_ms = (model::now_ns() - began) / 1_000_000;
                assert_eq!(
                    (opened, took_ms),
                    (code, PICO_CONNECT_TIMEOUT_MS as u64),
                    "{answers:?}: what the open answered, and after how many ms"
                );
                let said: Vec<Handed> =
                    streams.handed().into_iter().map(|(_, what)| what).collect();
                match answers {
                    Answers::Bare => assert!(
                        matches!(said.as_slice(), [Handed::Bytes(_), Handed::Closed]),
                        "the InitSyn, and the link's close: {said:?}"
                    ),
                    _ => assert_eq!(said, [Handed::Closed], "a dial given up"),
                }
            });
        }
    }

    /// The key the far end's queryable answers on and every get asks.
    const ASKED: &CStr = c"demo/g";

    /// A get's timeout, of the clock its session reads.
    const GET_TIMEOUT_MS: u64 = 500;

    /// The far end's queryable keeps every query it is asked, unanswered: a kept query holds its
    /// final until it is let go, so the get that asked it stays in flight with its face up and only
    /// its timeout can end it, not the face's death.
    struct Keeper {
        kept: Mutex<Vec<z_owned_query_t>>,
    }

    unsafe extern "C" fn on_kept(query: *const z_loaned_query_t, context: *mut c_void) {
        // SAFETY: the context the test made, leaked; the query is the call's.
        unsafe {
            let keeper = &*context.cast::<Keeper>();
            let mut copy: z_owned_query_t = std::mem::zeroed();
            if z_query_clone(&mut copy, query) == Z_OK {
                keeper.kept.lock().push(copy);
            }
        }
    }

    /// What a get's closure saw: its replies, an error among them, and when its drop, pico's sign that the get ended,
    /// ran on the model's clock.
    #[derive(Default)]
    struct Asked {
        replies: AtomicUsize,
        /// Those of the replies the far end made, and not the get's own end: a sample, or an error
        /// that says [`SAID`].
        said: AtomicUsize,
        completions: AtomicUsize,
        ended_ns: AtomicU64,
    }

    /// What a reply of the far end's says.
    const SAID: &CStr = c"r";

    unsafe extern "C" fn on_answer(reply: *mut z_loaned_reply_t, context: *mut c_void) {
        // SAFETY: the context the test made, leaked; the reply is the call's.
        let (asked, says) = unsafe {
            let says = z_reply_is_ok(reply)
                || z_bytes_len(z_reply_err_payload(z_reply_err(reply))) == SAID.count_bytes();
            (&*context.cast::<Asked>(), says)
        };
        asked.replies.fetch_add(1, Ordering::SeqCst);
        asked.said.fetch_add(usize::from(says), Ordering::SeqCst);
    }

    unsafe extern "C" fn on_ended(context: *mut c_void) {
        // SAFETY: as above.
        let asked = unsafe { &*context.cast::<Asked>() };
        asked.ended_ns.store(model::now_ns(), Ordering::SeqCst);
        asked.completions.fetch_add(1, Ordering::SeqCst);
    }

    /// Ask [`ASKED`] from `session` with a timeout of [`GET_TIMEOUT_MS`]: what the get's closure
    /// sees.
    ///
    /// # Safety
    /// `session` is an open session of the test's, on a thread of a model's run.
    unsafe fn ask(session: &z_owned_session_t) -> &'static Asked {
        // SAFETY: the caller's.
        unsafe { ask_with(session, |_| ()) }
    }

    /// [`ask`], `state` writing what more the get's options state.
    ///
    /// # Safety
    /// As [`ask`].
    unsafe fn ask_with(
        session: &z_owned_session_t,
        state: impl FnOnce(&mut z_get_options_t),
    ) -> &'static Asked {
        let asked: &'static Asked = Box::leak(Box::default());
        // SAFETY: the caller's; the context is leaked, every other object made here.
        unsafe {
            let mut closure = std::mem::zeroed();
            assert_eq!(
                z_closure_reply(
                    &mut closure,
                    Some(on_answer),
                    Some(on_ended),
                    core::ptr::from_ref(asked).cast_mut().cast()
                ),
                Z_OK
            );
            let view = key(ASKED);
            let mut options: z_get_options_t = std::mem::zeroed();
            z_get_options_default(&mut options);
            options.timeout_ms = GET_TIMEOUT_MS;
            state(&mut options);
            assert_eq!(
                z_get(
                    z_session_loan(session),
                    z_view_keyexpr_loan(&view),
                    std::ptr::null(),
                    z_closure_reply_move(&mut closure),
                    &mut options,
                ),
                Z_OK
            );
        }
        asked
    }

    /// Declare the keeping queryable on `far`.
    ///
    /// # Safety
    /// `far` is an open session of the test's.
    unsafe fn keep_queries(far: &z_owned_session_t) -> (&'static Keeper, z_owned_queryable_t) {
        let keeper: &'static Keeper = Box::leak(Box::new(Keeper {
            kept: Mutex::new(Vec::new()),
        }));
        // SAFETY: the caller's; the context is leaked.
        unsafe {
            let mut closure = std::mem::zeroed();
            assert_eq!(
                z_closure_query(
                    &mut closure,
                    Some(on_kept),
                    None,
                    core::ptr::from_ref(keeper).cast_mut().cast()
                ),
                Z_OK
            );
            let view = key(ASKED);
            let mut queryable: z_owned_queryable_t = std::mem::zeroed();
            assert_eq!(
                z_declare_queryable(
                    z_session_loan(far),
                    &mut queryable,
                    z_view_keyexpr_loan(&view),
                    z_closure_query_move(&mut closure),
                    std::ptr::null(),
                ),
                Z_OK
            );
            (keeper, queryable)
        }
    }

    /// Ask from `asking` until the far end keeps a query: the face is up and the queryable known,
    /// so a get asked after it reaches the far end and can end only by its timeout.
    ///
    /// # Safety
    /// `asking` is an open session of the test's.
    unsafe fn until_kept(asking: &z_owned_session_t, keeper: &Keeper) {
        assert!(
            until(|| {
                // SAFETY: the caller's.
                let _ = unsafe { ask(asking) };
                !keeper.kept.lock().is_empty()
            }),
            "CONTROL: no get reached the far end's queryable, so a get's end measures nothing of \
             its timeout"
        );
    }

    /// Undeclare the keeping queryable, whose undeclaration waits for a call that keeps one more,
    /// then let every kept query go, each sending its final: one kept past this would hold its place
    /// in the process's pool for the runs after it.
    ///
    /// # Safety
    /// As [`keep_queries`], with what it answered.
    unsafe fn let_queries_go(keeper: &Keeper, mut queryable: z_owned_queryable_t) {
        // SAFETY: the caller's; each query is a clone the keeper owns.
        unsafe {
            let _ = z_undeclare_queryable(z_queryable_move(&mut queryable));
            for mut query in core::mem::take(&mut *keeper.kept.lock()) {
                z_query_drop(z_query_move(&mut query));
            }
        }
    }

    /// A get to a peer whose face is up and which never answers ends at its own timeout on the
    /// model's clock, the asking session's read task woken for that deadline: not sooner, which
    /// would be a face's death or a get that reached no queryable, and not at the read task's own
    /// cadence (the keepalive wake at a third of the lease, seconds later), in every schedule.
    /// `asking_listens` says whether the asking session listens or dials.
    fn get_timeout(asking_listens: bool) {
        let streams = Streams::new();
        // SAFETY: every object is the test's own, alive while it is used; contexts are leaked.
        unsafe {
            let (asking, far) = if asking_listens {
                let asking = open(&streams, Z_CONFIG_LISTEN_KEY);
                (asking, open(&streams, Z_CONFIG_CONNECT_KEY))
            } else {
                let far = open(&streams, Z_CONFIG_LISTEN_KEY);
                (open(&streams, Z_CONFIG_CONNECT_KEY), far)
            };
            let (keeper, queryable) = keep_queries(&far);
            until_kept(&asking, keeper);
            let kept = keeper.kept.lock().len();
            let asked_ns = model::now_ns();
            let asked = ask(&asking);
            assert!(
                until(|| asked.completions.load(Ordering::SeqCst) != 0),
                "a get whose peer never answers did not end at its timeout"
            );
            let took_ms = (asked.ended_ns.load(Ordering::SeqCst) - asked_ns) / 1_000_000;
            assert!(
                keeper.kept.lock().len() > kept,
                "CONTROL: the get under test never reached the far end"
            );
            assert_eq!(
                asked.replies.load(Ordering::SeqCst),
                1,
                "the error that says the deadline, and nothing of a silent peer"
            );
            assert!(
                (GET_TIMEOUT_MS..2 * GET_TIMEOUT_MS).contains(&took_ms),
                "the get ended {took_ms} ms after it was asked, not at its {GET_TIMEOUT_MS} ms \
                 timeout: sooner is a get its timeout did not end, later a read task that woke \
                 only at its own cadence"
            );
            let_queries_go(keeper, queryable);
            close(asking);
            close(far);
            assert_eq!(
                asked.completions.load(Ordering::SeqCst),
                1,
                "the get ended more than once"
            );
        }
    }

    #[test]
    fn a_listening_sessions_get_ends_at_its_timeout_when_its_peer_never_answers() {
        model::check_with(LONG, || get_timeout(true));
    }

    #[test]
    fn a_dialling_sessions_get_ends_at_its_timeout_when_its_peer_never_answers() {
        model::check_with(LONG, || get_timeout(false));
    }

    /// Gets cancelled from inside a call of the library's (`z_cancellation_token_cancel`): a cancel
    /// made there waits for no get's callback, and one made outside waits for each.
    #[cfg(feature = "liveliness-get")]
    mod cancels_inside {
        use wz_capi_pico::cancellation::{
            z_cancellation_token_cancel, z_cancellation_token_clone, z_cancellation_token_drop,
            z_cancellation_token_is_cancelled, z_cancellation_token_loan,
            z_cancellation_token_loan_mut, z_cancellation_token_move, z_cancellation_token_new,
            z_owned_cancellation_token_t,
        };
        use wz_capi_pico::get::z_query_consolidation_none;
        use wz_capi_pico::lent_query::z_query_keyexpr;
        use wz_capi_pico::liveliness::{
            z_liveliness_get, z_liveliness_get_options_default, z_liveliness_get_options_t,
        };
        use wz_capi_pico::z_query_reply;

        use super::*;

        /// The key the far end's queryable answers twice on.
        const ANSWERED: &CStr = c"demo/answered";

        /// The keys of the two tokens each asking session holds, whose liveliness gets the session
        /// itself answers, on the thread that asks.
        const ALIVE: [&CStr; 2] = [c"demo/alive/1", c"demo/alive/2"];
        const EVERY_ALIVE: &CStr = c"demo/alive/*";

        /// A timeout no scenario reaches: a get here ends by its answers or its cancel.
        const NO_TIMEOUT_MS: u64 = 600_000;

        /// What a get asks.
        #[derive(Clone, Copy, Debug)]
        pub(super) enum Of {
            /// `z_get` of [`ANSWERED`]: two replies, on the asking session's read task.
            Query,
            /// `z_get` of [`ASKED`], which the far end keeps unanswered.
            Unanswered,
            /// `z_liveliness_get` of [`EVERY_ALIVE`]: two tokens, on the thread that asks.
            Tokens,
        }

        /// Who closes a get's session while the get's first reply's call runs.
        #[derive(Clone, Copy, Debug)]
        pub(super) enum Closes {
            /// The call itself.
            Inside,
            /// The program, on another thread, whose close waits for the call.
            Outside,
        }

        /// One get, its token, what its callback and its drop do and what they saw.
        struct Get {
            session: AtomicPtr<z_owned_session_t>,
            token: AtomicPtr<z_owned_cancellation_token_t>,
            /// The get whose callback this one's first waits for, and does not end before.
            meets: AtomicPtr<Get>,
            /// The gets this one's first reply and its drop cancel.
            cancels: AtomicPtr<Get>,
            drop_cancels: AtomicPtr<Get>,
            /// Who closes the get's session before its first reply's call cancels anything.
            closes: AtomicPtr<Closes>,
            /// Whether the first reply's call goes on until the get's token is cancelled.
            until_cancelled: AtomicBool,
            replies: AtomicUsize,
            drops: AtomicUsize,
            drops_inside: AtomicUsize,
            entered: AtomicBool,
            running: AtomicBool,
            /// The first reply's call has made the cancel it makes, if it makes one.
            cancelled: AtomicBool,
            /// The cancels this get's calls made that answered `Z_OK`, and those that did not or
            /// that returned only once the callback this one meets had ended.
            passed: AtomicUsize,
            failed: AtomicUsize,
        }

        impl Get {
            /// A get of `session`'s under a token of its own, not asked yet.
            ///
            /// # Safety
            /// `session` stands while the get does.
            unsafe fn of(session: &z_owned_session_t) -> &'static Self {
                let token = Box::into_raw(Box::new(
                    // SAFETY: a zeroed token is the null one, which the constructor overwrites.
                    unsafe { std::mem::zeroed::<z_owned_cancellation_token_t>() },
                ));
                // SAFETY: the token's place is the box's, leaked.
                assert_eq!(unsafe { z_cancellation_token_new(token) }, Z_OK);
                Box::leak(Box::new(Self {
                    session: AtomicPtr::new(core::ptr::from_ref(session).cast_mut()),
                    token: AtomicPtr::new(token),
                    meets: AtomicPtr::default(),
                    cancels: AtomicPtr::default(),
                    drop_cancels: AtomicPtr::default(),
                    closes: AtomicPtr::default(),
                    until_cancelled: AtomicBool::default(),
                    replies: AtomicUsize::default(),
                    drops: AtomicUsize::default(),
                    drops_inside: AtomicUsize::default(),
                    entered: AtomicBool::default(),
                    running: AtomicBool::default(),
                    cancelled: AtomicBool::default(),
                    passed: AtomicUsize::default(),
                    failed: AtomicUsize::default(),
                }))
            }

            /// Ask `of` on the get's session, its token handed to the get: taken, but for one its
            /// session's close cut short, which is told so.
            ///
            /// # Safety
            /// On a thread of a model's run, the session open.
            unsafe fn ask(&'static self, of: Of) {
                // SAFETY: the caller's; the context is leaked, every other object made here.
                unsafe {
                    let session = z_session_loan(self.session.load(Ordering::SeqCst));
                    let context = core::ptr::from_ref(self).cast_mut().cast();
                    let mut closure = std::mem::zeroed();
                    assert_eq!(
                        z_closure_reply(&mut closure, Some(on_reply), Some(on_drop), context),
                        Z_OK
                    );
                    let mut given: z_owned_cancellation_token_t = std::mem::zeroed();
                    let token = z_cancellation_token_loan(self.token.load(Ordering::SeqCst));
                    assert_eq!(z_cancellation_token_clone(&mut given, token), Z_OK);
                    let asked = match of {
                        Of::Tokens => {
                            let view = key(EVERY_ALIVE);
                            let mut options: z_liveliness_get_options_t = std::mem::zeroed();
                            assert_eq!(z_liveliness_get_options_default(&mut options), Z_OK);
                            options.timeout_ms = NO_TIMEOUT_MS;
                            options.cancellation_token = z_cancellation_token_move(&mut given);
                            z_liveliness_get(
                                session,
                                z_view_keyexpr_loan(&view),
                                z_closure_reply_move(&mut closure),
                                &mut options,
                            )
                        }
                        Of::Query | Of::Unanswered => {
                            let answered = matches!(of, Of::Query);
                            let view = key(if answered { ANSWERED } else { ASKED });
                            let mut options: z_get_options_t = std::mem::zeroed();
                            z_get_options_default(&mut options);
                            options.timeout_ms = NO_TIMEOUT_MS;
                            // Each reply is handed out as it comes.
                            options.consolidation = z_query_consolidation_none();
                            options.cancellation_token = z_cancellation_token_move(&mut given);
                            z_get(
                                session,
                                z_view_keyexpr_loan(&view),
                                std::ptr::null(),
                                z_closure_reply_move(&mut closure),
                                &mut options,
                            )
                        }
                    };
                    // A session's own tokens are handed on the thread that asks, so a close made
                    // in the first one's call finds the get still being asked, and a close tells
                    // no callback: the call alone says that it was cut short.
                    let cut_short =
                        matches!(of, Of::Tokens) && !self.closes.load(Ordering::SeqCst).is_null();
                    let answer = if cut_short {
                        Z_ERR_SESSION_CLOSED
                    } else {
                        Z_OK
                    };
                    assert_eq!(asked, answer, "{of:?}");
                }
            }

            /// Cancel the get's token: what the cancel answered.
            fn cancel(&self) -> ZResult {
                // SAFETY: the token stands until the scenario ends ([`Self::over`]).
                unsafe {
                    let token = self.token.load(Ordering::SeqCst);
                    z_cancellation_token_cancel(z_cancellation_token_loan_mut(token))
                }
            }

            /// Cancel `target` from inside a call of this get's.
            fn cancel_inside(&self, target: &Self) {
                let code = target.cancel();
                // SAFETY: a get of the scenario's, leaked, or null.
                let met = unsafe { self.meets.load(Ordering::SeqCst).as_ref() };
                let beside = met.is_none_or(|met| met.running.load(Ordering::SeqCst));
                let count = if code == Z_OK && beside {
                    &self.passed
                } else {
                    &self.failed
                };
                count.fetch_add(1, Ordering::SeqCst);
            }

            /// The replies, the drops, the drops made while the callback ran, and the cancels its
            /// calls made: those that returned as they should and those that did not.
            fn counts(&self) -> [usize; 5] {
                [
                    &self.replies,
                    &self.drops,
                    &self.drops_inside,
                    &self.passed,
                    &self.failed,
                ]
                .map(|count| count.load(Ordering::SeqCst))
            }

            /// Wait for the get's drop.
            fn until_dropped(&self, what: &str) {
                assert!(
                    until(|| self.drops.load(Ordering::SeqCst) != 0),
                    "{what}: the get never let go of its callback: {:?}",
                    self.counts()
                );
            }

            /// Cancel the get from outside every callback, whatever ended it, and let its token go.
            fn over(&self) {
                assert_eq!(self.cancel(), Z_OK);
                assert_eq!(
                    self.drops.load(Ordering::SeqCst),
                    1,
                    "a cancel outside every callback returned before the get's drop, or the drop \
                     ran again"
                );
                // SAFETY: made by [`Self::of`], and let go of once.
                unsafe {
                    let mut token = Box::from_raw(self.token.load(Ordering::SeqCst));
                    z_cancellation_token_drop(z_cancellation_token_move(&mut *token));
                }
            }
        }

        unsafe extern "C" fn on_reply(_reply: *mut z_loaned_reply_t, context: *mut c_void) {
            // SAFETY: the get's own record, leaked, and the gets it names are.
            let (get, meets, cancels) = unsafe {
                let get = &*context.cast::<Get>();
                (
                    get,
                    get.meets.load(Ordering::SeqCst).as_ref(),
                    get.cancels.load(Ordering::SeqCst).as_ref(),
                )
            };
            if get.replies.fetch_add(1, Ordering::SeqCst) != 0 {
                return;
            }
            get.running.store(true, Ordering::SeqCst);
            get.entered.store(true, Ordering::SeqCst);
            if let Some(other) = meets {
                until(|| other.entered.load(Ordering::SeqCst));
            }
            // SAFETY: a value of the scenario's, leaked, or null; the session stands while the
            // scenario does.
            unsafe {
                let session = get.session.load(Ordering::SeqCst);
                match get.closes.load(Ordering::SeqCst).as_ref() {
                    None => {}
                    Some(Closes::Inside) => {
                        let code = z_close(z_session_loan_mut(session), std::ptr::null());
                        assert_eq!(code, Z_OK, "the close made inside the call");
                    }
                    Some(Closes::Outside) => {
                        until(|| z_session_is_closed(z_session_loan(session)));
                        // The model's time passes once the closing thread waits too.
                        wz_host_sync::sleep_ms(HOLD_MS);
                    }
                }
            }
            if let Some(target) = cancels {
                get.cancel_inside(target);
            }
            get.cancelled.store(true, Ordering::SeqCst);
            if let Some(other) = meets {
                until(|| other.cancelled.load(Ordering::SeqCst));
            }
            if get.until_cancelled.load(Ordering::SeqCst) {
                // SAFETY: the token stands until the scenario ends.
                until(|| unsafe {
                    let token = get.token.load(Ordering::SeqCst);
                    z_cancellation_token_is_cancelled(z_cancellation_token_loan(token))
                });
                wz_host_sync::sleep_ms(HOLD_MS);
            }
            get.running.store(false, Ordering::SeqCst);
        }

        unsafe extern "C" fn on_drop(context: *mut c_void) {
            // SAFETY: as above.
            let (get, cancels) = unsafe {
                let get = &*context.cast::<Get>();
                (get, get.drop_cancels.load(Ordering::SeqCst).as_ref())
            };
            if get.running.load(Ordering::SeqCst) {
                get.drops_inside.fetch_add(1, Ordering::SeqCst);
            }
            get.drops.fetch_add(1, Ordering::SeqCst);
            if let Some(target) = cancels {
                get.cancel_inside(target);
            }
        }

        /// The far end's answer: two replies, each on the key the query asks.
        unsafe extern "C" fn on_asked(query: *const z_loaned_query_t, _context: *mut c_void) {
            for _ in 0..2 {
                // SAFETY: the query is the call's, the payload made here.
                unsafe {
                    let mut bytes = std::mem::zeroed();
                    let _ = z_bytes_copy_from_str(&mut bytes, c"answer".as_ptr());
                    let _ = z_query_reply(
                        query,
                        z_query_keyexpr(query),
                        z_bytes_move(&mut bytes),
                        std::ptr::null(),
                    );
                }
            }
        }

        /// Run `scenario` with two sessions that ask and the far end they both dialled, which
        /// answers [`ANSWERED`] and keeps every query on [`ASKED`]: both of the far end's
        /// queryables are known to both, and each asking session holds the tokens of [`ALIVE`].
        fn scene(scenario: impl FnOnce(&z_owned_session_t, &z_owned_session_t, &Keeper)) {
            let streams = Streams::new();
            // SAFETY: every object is the test's own, alive while it is used; contexts are leaked.
            unsafe {
                let far = open(&streams, Z_CONFIG_LISTEN_KEY);
                let mut closure = std::mem::zeroed();
                assert_eq!(
                    z_closure_query(&mut closure, Some(on_asked), None, std::ptr::null_mut()),
                    Z_OK
                );
                let view = key(ANSWERED);
                let mut answering: z_owned_queryable_t = std::mem::zeroed();
                assert_eq!(
                    z_declare_queryable(
                        z_session_loan(&far),
                        &mut answering,
                        z_view_keyexpr_loan(&view),
                        z_closure_query_move(&mut closure),
                        std::ptr::null(),
                    ),
                    Z_OK
                );
                let (keeper, keeping) = keep_queries(&far);
                let asking = [
                    open(&streams, Z_CONFIG_CONNECT_KEY),
                    open(&streams, Z_CONFIG_CONNECT_KEY),
                ];
                let mut held = Vec::new();
                for session in &asking {
                    let kept = keeper.kept.lock().len();
                    assert!(
                        until(|| {
                            let _ = ask(session);
                            keeper.kept.lock().len() > kept
                        }),
                        "CONTROL: no get reached the far end's queryables"
                    );
                    for alive in ALIVE {
                        let view = key(alive);
                        let mut token: z_owned_liveliness_token_t = std::mem::zeroed();
                        assert_eq!(
                            z_liveliness_declare_token(
                                z_session_loan(session),
                                &mut token,
                                z_view_keyexpr_loan(&view),
                                std::ptr::null(),
                            ),
                            Z_OK
                        );
                        held.push(token);
                    }
                }
                scenario(&asking[0], &asking[1], keeper);
                for token in &mut held {
                    z_liveliness_token_drop(z_liveliness_token_move(token));
                }
                let_queries_go(keeper, keeping);
                let _ = z_undeclare_queryable(z_queryable_move(&mut answering));
                for session in asking {
                    close(session);
                }
                close(far);
            }
        }

        /// A get cancelled by its own first reply's callback: the cancel answers `Z_OK` inside the
        /// call, the second reply is not handed out, and the closure's drop runs once, after the
        /// call.
        pub(super) fn own(of: Of) {
            scene(|asking, _, _| {
                // SAFETY: the session outlives the scenario.
                let get = unsafe { Get::of(asking) };
                get.cancels
                    .store(core::ptr::from_ref(get).cast_mut(), Ordering::SeqCst);
                // SAFETY: as above.
                unsafe { get.ask(of) };
                get.until_dropped("cancelled by its own callback");
                assert_eq!(get.counts(), [1, 1, 0, 1, 0], "{of:?}");
                get.over();
            });
        }

        /// The gets of two sessions whose first replies' callbacks run at once, each cancelling the
        /// other session's get where `both`, the first one's alone otherwise: each cancel answers
        /// `Z_OK` while the other callback still runs, and each cancelled get then ends by one drop
        /// after its own callback.
        pub(super) fn each_other(of: Of, both: bool) {
            scene(|asking, other, _| {
                // SAFETY: both sessions outlive the scenario.
                let gets = unsafe { [Get::of(asking), Get::of(other)] };
                for (get, met) in [(gets[0], gets[1]), (gets[1], gets[0])] {
                    get.meets
                        .store(core::ptr::from_ref(met).cast_mut(), Ordering::SeqCst);
                }
                let makes = if both { 2 } else { 1 };
                for (get, target) in [(gets[0], gets[1]), (gets[1], gets[0])]
                    .into_iter()
                    .take(makes)
                {
                    get.cancels
                        .store(core::ptr::from_ref(target).cast_mut(), Ordering::SeqCst);
                }
                model::scope(|scope| {
                    for get in gets {
                        // SAFETY: the sessions stand while the scope does.
                        scope.spawn(move || unsafe { get.ask(of) });
                    }
                });
                gets[1].until_dropped("cancelled by another session's callback");
                assert_eq!(
                    gets[1].counts(),
                    [1, 1, 0, usize::from(both), 0],
                    "{of:?}: the second session's get"
                );
                if both {
                    gets[0].until_dropped("cancelled by another session's callback");
                    assert_eq!(gets[0].counts(), [1, 1, 0, 1, 0], "{of:?}: the first's");
                } else {
                    assert_eq!(
                        gets[0].counts()[3..],
                        [1, 0],
                        "{of:?}: the one cancel, made and returned beside the other callback"
                    );
                }
                for get in gets {
                    get.over();
                }
            });
        }

        /// A get whose first reply's callback cancels an unanswered one, whose drop cancels the
        /// first in its turn, inside that callback: both cancels answer `Z_OK` and each get ends by
        /// one drop, the first's after its callback.
        pub(super) fn by_a_drop(of: Of) {
            scene(|asking, _, keeper| {
                // SAFETY: the session outlives the scenario.
                let (first, unanswered) = unsafe { (Get::of(asking), Get::of(asking)) };
                first
                    .cancels
                    .store(core::ptr::from_ref(unanswered).cast_mut(), Ordering::SeqCst);
                unanswered
                    .drop_cancels
                    .store(core::ptr::from_ref(first).cast_mut(), Ordering::SeqCst);
                let kept = keeper.kept.lock().len();
                // SAFETY: as above.
                unsafe { unanswered.ask(Of::Unanswered) };
                assert!(
                    until(|| keeper.kept.lock().len() > kept),
                    "CONTROL: the unanswered get is under way"
                );
                // SAFETY: as above.
                unsafe { first.ask(of) };
                first.until_dropped("cancelled by another get's drop");
                assert_eq!(unanswered.counts(), [0, 1, 0, 1, 0], "{of:?}: unanswered");
                assert_eq!(first.counts(), [1, 1, 0, 1, 0], "{of:?}: the first");
                first.over();
                unanswered.over();
            });
        }

        /// A get cancelled by its own first reply's callback once its session is closed, as `closes`
        /// says: the cancel answers `Z_OK` inside the call, the close returns, the closure's drop runs
        /// once, after the call, and the get the close cut short answers so ([`Get::ask`]).
        pub(super) fn past_the_close(of: Of, closes: Closes) {
            scene(|asking, _, _| {
                // SAFETY: the session outlives the scenario.
                let get = unsafe { Get::of(asking) };
                get.cancels
                    .store(core::ptr::from_ref(get).cast_mut(), Ordering::SeqCst);
                get.closes
                    .store(Box::into_raw(Box::new(closes)), Ordering::SeqCst);
                model::scope(|scope| {
                    // SAFETY: the session stands while the scope does.
                    scope.spawn(move || unsafe { get.ask(of) });
                    if let Closes::Outside = closes {
                        assert!(
                            until(|| get.entered.load(Ordering::SeqCst)),
                            "the get's callback never began"
                        );
                        let session = get.session.load(Ordering::SeqCst);
                        // SAFETY: as above.
                        let code =
                            unsafe { z_close(z_session_loan_mut(session), std::ptr::null()) };
                        assert_eq!(code, Z_OK, "{of:?}");
                        assert!(
                            get.cancelled.load(Ordering::SeqCst),
                            "CONTROL: {of:?}: the close waited for the callback"
                        );
                    }
                });
                get.until_dropped("cancelled past its session's close");
                assert_eq!(get.counts(), [1, 1, 0, 1, 0], "{of:?}, {closes:?}");
                get.over();
            });
        }

        /// A get cancelled from outside every callback while its own runs on another thread: the
        /// cancel returns once that callback has ended and the closure's drop has run.
        pub(super) fn outside(of: Of) {
            scene(|asking, _, _| {
                // SAFETY: the session outlives the scenario.
                let get = unsafe { Get::of(asking) };
                get.until_cancelled.store(true, Ordering::SeqCst);
                model::scope(|scope| {
                    // SAFETY: the session stands while the scope does.
                    scope.spawn(move || unsafe { get.ask(of) });
                    assert!(
                        until(|| get.entered.load(Ordering::SeqCst)),
                        "the get's callback never began"
                    );
                    assert!(
                        get.running.load(Ordering::SeqCst),
                        "CONTROL: the callback still runs as the cancel begins"
                    );
                    assert_eq!(get.cancel(), Z_OK);
                    assert!(
                        !get.running.load(Ordering::SeqCst),
                        "{of:?}: the cancel returned while the get's callback ran"
                    );
                    assert_eq!(get.counts(), [1, 1, 0, 0, 0], "{of:?}");
                });
                get.over();
            });
        }

        /// `scenario` over a `z_get` and a `z_liveliness_get`, each searched.
        pub(super) fn of_both(scenario: fn(Of)) {
            for of in [Of::Query, Of::Tokens] {
                model::check_with(SAMPLED, move || scenario(of));
            }
        }
    }

    /// A get's own callback cancels it (`cancels_inside::own`). Turned red by a cancel that waits for
    /// the callback it is made in (`CancellationToken::cancel_unless_inside` asked nothing, or
    /// `Session::is_in_any_call` that reads no session's deliveries).
    #[cfg(feature = "liveliness-get")]
    #[test]
    fn the_cancel_of_a_get_inside_its_own_callback_returns_and_ends_it() {
        cancels_inside::of_both(cancels_inside::own);
    }

    /// The callbacks of two sessions' gets cancel each other's get at once
    /// (`cancels_inside::each_other`). Turned red by a cancel that asks only the session of the get it
    /// ends whether the thread is inside a call (`Session::cancel_get` that joins by its own
    /// deliveries), or a token that waits all the same.
    #[cfg(feature = "liveliness-get")]
    #[test]
    fn the_cancels_two_sessions_callbacks_make_of_each_others_gets_both_return() {
        cancels_inside::of_both(|of| cancels_inside::each_other(of, true));
    }

    /// One session's callback cancels the get of another whose callback runs, which cancels nothing
    /// (`cancels_inside::each_other`). Turned red as the test above is.
    #[cfg(feature = "liveliness-get")]
    #[test]
    fn the_cancel_of_another_sessions_get_inside_a_callback_returns_beside_its_callback() {
        cancels_inside::of_both(|of| cancels_inside::each_other(of, false));
    }

    /// A get's drop, run by a cancel made in another get's callback, cancels that other get
    /// (`cancels_inside::by_a_drop`). Turned red by a cancel in the drop that waits for the callback
    /// below it.
    #[cfg(feature = "liveliness-get")]
    #[test]
    fn the_cancel_a_gets_drop_makes_inside_another_gets_callback_returns() {
        cancels_inside::of_both(cancels_inside::by_a_drop);
    }

    /// A get's callback closes its own session, then cancels the get
    /// (`cancels_inside::past_the_close`). Turned red by a close that takes the engine out of the
    /// process's table while a call of it runs (`ReachEngine::leave`).
    #[cfg(feature = "liveliness-get")]
    #[test]
    fn the_cancel_a_callback_makes_after_it_closed_its_session_returns() {
        cancels_inside::of_both(|of| {
            cancels_inside::past_the_close(of, cancels_inside::Closes::Inside)
        });
    }

    /// A get's callback cancels the get while the program's close of its session waits for that
    /// callback (`cancels_inside::past_the_close`). Turned red as the test above is, the close and the
    /// cancel each waiting for the other.
    #[cfg(feature = "liveliness-get")]
    #[test]
    fn the_cancel_a_callback_makes_while_its_sessions_close_waits_for_it_returns() {
        cancels_inside::of_both(|of| {
            cancels_inside::past_the_close(of, cancels_inside::Closes::Outside)
        });
    }

    /// A cancel made outside every callback waits for the one that runs
    /// (`cancels_inside::outside`). Turned red by a cancel that never waits
    /// (`Session::is_in_any_call` answering `true` on a thread in no call).
    #[cfg(feature = "liveliness-get")]
    #[test]
    fn the_cancel_made_outside_every_callback_waits_for_the_gets_running_callback() {
        cancels_inside::of_both(cancels_inside::outside);
    }

    /// Liveliness gets of a session whose peer answers its Interests, as its `interest-answer`
    /// policy states.
    #[cfg(all(
        feature = "liveliness-get",
        feature = "interest-answer",
        feature = "config-policy"
    ))]
    mod liveliness_gets {
        use wz_capi_pico::config_policy::zext_config_set_policy;
        use wz_capi_pico::liveliness::{
            z_liveliness_get, z_liveliness_get_options_default, z_liveliness_get_options_t,
        };

        use super::*;

        /// The key the far end's token is on, which the gets below ask for.
        const ALIVE: &CStr = c"demo/alive";

        /// What a liveliness get's closure saw: the tokens it was handed, the error replies, and its
        /// ends, with the last one's time.
        #[derive(Default)]
        struct Got {
            tokens: AtomicUsize,
            errors: AtomicUsize,
            ends: AtomicUsize,
            ended_ns: AtomicU64,
        }

        impl Got {
            /// The tokens, the errors and the ends so far.
            fn counts(&self) -> (usize, usize, usize) {
                (
                    self.tokens.load(Ordering::SeqCst),
                    self.errors.load(Ordering::SeqCst),
                    self.ends.load(Ordering::SeqCst),
                )
            }
        }

        unsafe extern "C" fn on_got(reply: *mut z_loaned_reply_t, context: *mut c_void) {
            // SAFETY: the context the test made, leaked; the reply is the call's.
            let (got, is_token) = unsafe {
                (
                    &*context.cast::<Got>(),
                    wz_capi_pico::get::z_reply_is_ok(reply),
                )
            };
            let count = if is_token { &got.tokens } else { &got.errors };
            count.fetch_add(1, Ordering::SeqCst);
        }

        unsafe extern "C" fn on_got_over(context: *mut c_void) {
            // SAFETY: as above.
            let got = unsafe { &*context.cast::<Got>() };
            got.ended_ns.store(model::now_ns(), Ordering::SeqCst);
            got.ends.fetch_add(1, Ordering::SeqCst);
        }

        /// Ask `session`'s peer for its tokens on [`ALIVE`] with a timeout of [`GET_TIMEOUT_MS`] and
        /// wait for the get's end: what its closure saw, and how long the get took on the model's
        /// clock, in milliseconds.
        ///
        /// # Safety
        /// `session` is an open session of the test's, on a thread of a model's run.
        unsafe fn ask_alive(session: &z_owned_session_t) -> (&'static Got, u64) {
            let got: &'static Got = Box::leak(Box::default());
            let asked_ns = model::now_ns();
            // SAFETY: the caller's; the context is leaked, every other object made here.
            unsafe {
                let mut closure = std::mem::zeroed();
                assert_eq!(
                    z_closure_reply(
                        &mut closure,
                        Some(on_got),
                        Some(on_got_over),
                        core::ptr::from_ref(got).cast_mut().cast()
                    ),
                    Z_OK
                );
                let view = key(ALIVE);
                let mut options: z_liveliness_get_options_t = std::mem::zeroed();
                assert_eq!(z_liveliness_get_options_default(&mut options), Z_OK);
                options.timeout_ms = GET_TIMEOUT_MS;
                assert_eq!(
                    z_liveliness_get(
                        z_session_loan(session),
                        z_view_keyexpr_loan(&view),
                        z_closure_reply_move(&mut closure),
                        &mut options,
                    ),
                    Z_OK,
                    "a liveliness get is taken"
                );
            }
            assert!(
                until(|| got.ends.load(Ordering::SeqCst) != 0),
                "a liveliness get did not end"
            );
            let took_ms = (got.ended_ns.load(Ordering::SeqCst) - asked_ns) / 1_000_000;
            (got, took_ms)
        }

        /// A session that holds a token on [`ALIVE`] and answers its peer's Interests, and one that
        /// dialled it and was handed that token by a get.
        ///
        /// # Safety
        /// Called on a thread of a model's run, with `streams` alive while the sessions are.
        unsafe fn holder_and_asking(
            streams: &Arc<Streams>,
        ) -> (
            z_owned_session_t,
            z_owned_liveliness_token_t,
            z_owned_session_t,
        ) {
            // SAFETY: the caller's; every object is made here.
            unsafe {
                let holder = open_with(streams, Z_CONFIG_LISTEN_KEY, |config| {
                    assert_eq!(
                        zext_config_set_policy(
                            z_config_loan_mut(config),
                            c"interest-answer".as_ptr(),
                            c"on".as_ptr()
                        ),
                        Z_OK
                    );
                });
                let alive = key(ALIVE);
                let mut token: z_owned_liveliness_token_t = std::mem::zeroed();
                assert_eq!(
                    z_liveliness_declare_token(
                        z_session_loan(&holder),
                        &mut token,
                        z_view_keyexpr_loan(&alive),
                        std::ptr::null(),
                    ),
                    Z_OK
                );
                let asking = open(streams, Z_CONFIG_CONNECT_KEY);
                assert!(
                    until(|| ask_alive(&asking).0.counts().0 != 0),
                    "CONTROL: no get found the holder's token, so the get under test measures \
                     nothing"
                );
                (holder, token, asking)
            }
        }

        /// A liveliness get asked right behind a run of tokens its own session declared and
        /// undeclared, none waited for, is handed the token its peer holds and ends before its
        /// deadline.
        fn get_behind_tokens() {
            /// The tokens declared and undeclared ahead of the get.
            const AHEAD: usize = 3;
            let streams = Streams::new();
            // SAFETY: every object is the test's own, alive while it is used; contexts are leaked.
            unsafe {
                let (holder, mut token, asking) = holder_and_asking(&streams);
                for _ in 0..AHEAD {
                    Plane::Liveliness.drive(&asking);
                }
                let (got, took_ms) = ask_alive(&asking);
                assert_eq!(
                    got.counts(),
                    (1, 0, 1),
                    "a liveliness get behind a run of tokens is handed its peer's (tokens, errors, \
                     ends), ended after {took_ms} ms"
                );
                z_liveliness_token_drop(z_liveliness_token_move(&mut token));
                close(asking);
                close(holder);
            }
        }

        #[test]
        fn a_liveliness_get_behind_a_run_of_tokens_finds_its_peers_token_in_every_schedule() {
            model::check_with(SEARCH, get_behind_tokens);
        }

        /// A liveliness get whose peer reads nothing until its deadline passed ends at that deadline
        /// with no token and one error that says so: its end does not say that the peer holds none. The token is not lost: once the peer reads on, its late
        /// answer is handed to nobody and the next get finds it.
        fn get_past_a_stall() {
            let streams = Streams::new();
            // SAFETY: every object is the test's own, alive while it is used; contexts are leaked.
            unsafe {
                let (mut holder, mut token, asking) = holder_and_asking(&streams);
                assert_eq!(zp_stop_read_task(z_session_loan_mut(&mut holder)), Z_OK);
                let (stalled, took_ms) = ask_alive(&asking);
                assert_eq!(
                    stalled.counts(),
                    (0, 1, 1),
                    "a get its peer did not answer by its deadline is told of it (tokens, errors, ends)"
                );
                assert!(
                    (GET_TIMEOUT_MS..2 * GET_TIMEOUT_MS).contains(&took_ms),
                    "the get ended {took_ms} ms after it was asked, not at its {GET_TIMEOUT_MS} ms \
                     timeout"
                );
                assert_eq!(
                    zp_start_read_task(z_session_loan_mut(&mut holder), std::ptr::null()),
                    Z_OK
                );
                assert_eq!(
                    ask_alive(&asking).0.counts(),
                    (1, 0, 1),
                    "the next get finds the token (tokens, errors, ends)"
                );
                assert_eq!(
                    stalled.counts(),
                    (0, 1, 1),
                    "an ended get is handed no late answer (tokens, errors, ends)"
                );
                z_liveliness_token_drop(z_liveliness_token_move(&mut token));
                close(asking);
                close(holder);
            }
        }

        #[test]
        fn a_liveliness_get_its_peer_answers_too_late_ends_at_its_deadline_with_no_token() {
            model::check_with(LONG, get_past_a_stall);
        }
    }

    /// The program's time, in nanoseconds, which the test sets and the library reads through the
    /// time base's door.
    unsafe extern "C" fn program_now_ns(context: *mut c_void) -> u64 {
        // SAFETY: the context the test made, leaked.
        unsafe { (*context.cast::<AtomicU64>()).load(Ordering::SeqCst) }
    }

    /// A get of a session opened on a time base the program supplies: its timeout is of the
    /// program's time, so the get is not ended while that time stands still though the model's
    /// clock runs three times past it, and it ends once the program's time passes it and the
    /// program says so, at once, not at the read task's next wake of its own, the error that says
    /// its deadline handed before its end. Turned red by a get ended on another clock, or by one
    /// ended short with nothing said.
    #[test]
    #[cfg(feature = "link-tcp")]
    fn a_get_on_a_time_base_ends_only_when_the_programs_time_passes_its_timeout() {
        model::check_with(LONG, || {
            let streams = Streams::new();
            // SAFETY: every object is the test's own, alive while it is used; contexts are
            // leaked.
            unsafe {
                let time: &'static AtomicU64 = Box::leak(Box::new(AtomicU64::new(0)));
                let mut time_base: zext_owned_time_base_t = std::mem::zeroed();
                let calls = zext_time_base_t {
                    struct_size: core::mem::size_of::<zext_time_base_t>(),
                    context: core::ptr::from_ref(time).cast_mut().cast(),
                    now_ns: Some(program_now_ns),
                    drop: None,
                };
                assert_eq!(
                    zext_time_base_new(
                        &mut time_base,
                        Box::leak(Box::new(
                            wz_capi_pico::time_base::zext_time_base_storage_t::new()
                        )),
                        &calls
                    ),
                    Z_OK
                );
                let mut config: z_owned_config_t = std::mem::zeroed();
                assert_eq!(z_config_default(&mut config), Z_OK);
                assert_eq!(
                    zp_config_insert(
                        z_config_loan_mut(&mut config),
                        Z_CONFIG_LISTEN_KEY,
                        Streams::LOCATOR.as_ptr()
                    ),
                    Z_OK
                );
                assert_eq!(
                    zext_config_set_time_base(
                        z_config_loan_mut(&mut config),
                        zext_time_base_loan(&time_base)
                    ),
                    Z_OK
                );
                streams.carry(&mut config);
                let mut asking: z_owned_session_t = std::mem::zeroed();
                assert_eq!(
                    z_open(&mut asking, z_config_move(&mut config), std::ptr::null()),
                    Z_OK
                );
                let far = open(&streams, Z_CONFIG_CONNECT_KEY);
                let (keeper, queryable) = keep_queries(&far);
                until_kept(&asking, keeper);
                let asked = ask(&asking);
                wz_host_sync::sleep_ms(3 * GET_TIMEOUT_MS);
                assert_eq!(
                    (
                        asked.replies.load(Ordering::SeqCst),
                        asked.completions.load(Ordering::SeqCst)
                    ),
                    (0, 0),
                    "the model's clock ended a get whose timeout is of the program's time \
                     (replies, ends)"
                );
                time.store((GET_TIMEOUT_MS + 100) * 1_000_000, Ordering::SeqCst);
                let told_ns = model::now_ns();
                assert_eq!(
                    zext_time_base_advanced(zext_time_base_loan(&time_base)),
                    Z_OK
                );
                assert!(
                    until(|| asked.completions.load(Ordering::SeqCst) != 0),
                    "the get did not end once the program's time passed its timeout"
                );
                let took_ms = (asked.ended_ns.load(Ordering::SeqCst) - told_ns) / 1_000_000;
                assert!(
                    took_ms < GET_TIMEOUT_MS,
                    "the program's word ended the wait {took_ms} ms late, not at once"
                );
                assert_eq!(
                    (
                        asked.replies.load(Ordering::SeqCst),
                        asked.said.load(Ordering::SeqCst)
                    ),
                    (1, 0),
                    "the error that says the deadline, and nothing of a silent peer \
                     (replies, those of the peer)"
                );
                let_queries_go(keeper, queryable);
                close(asking);
                close(far);
                zext_time_base_drop(zext_time_base_move(&mut time_base));
            }
        });
    }

    /// The lease this library's sessions advertise, and how long the far end waits between its
    /// puts.
    const LEASE_MS: u64 = 10_000;
    const PUBLISH_MS: u64 = 200;

    /// What a callback that blocks once saw: the first sample blocks it for `block_ms` of the
    /// model's time, and every sample is counted.
    struct Blocking {
        block_ms: u64,
        received: AtomicUsize,
        entered: AtomicBool,
        released_ns: AtomicU64,
    }

    unsafe extern "C" fn on_block_once(_sample: *const z_loaned_sample_t, context: *mut c_void) {
        // SAFETY: the context the test made, leaked.
        let blocking = unsafe { &*context.cast::<Blocking>() };
        if blocking.received.fetch_add(1, Ordering::SeqCst) == 0 {
            blocking.entered.store(true, Ordering::SeqCst);
            wz_host_sync::sleep_ms(blocking.block_ms);
            blocking
                .released_ns
                .store(model::now_ns(), Ordering::SeqCst);
        }
    }

    unsafe extern "C" fn count_peer(_id: *const z_id_t, context: *mut c_void) {
        // SAFETY: the counter the caller lends for the call.
        unsafe { (*context.cast::<AtomicUsize>()).fetch_add(1, Ordering::SeqCst) };
    }

    /// How many nodes `session` is linked to: the peers and the routers it lists.
    ///
    /// # Safety
    /// `session` is an open session of the test's.
    unsafe fn peers(session: &z_owned_session_t) -> usize {
        let peers = AtomicUsize::new(0);
        // SAFETY: the caller's; the counter outlives the calls that lend it.
        unsafe {
            for list in [z_info_peers_zid, z_info_routers_zid] {
                let mut closure = std::mem::zeroed();
                assert_eq!(
                    z_closure_zid(
                        &mut closure,
                        Some(count_peer),
                        None,
                        core::ptr::from_ref(&peers).cast_mut().cast(),
                    ),
                    Z_OK
                );
                let _ = list(z_session_loan(session), z_closure_zid_move(&mut closure));
            }
        }
        peers.load(Ordering::SeqCst)
    }

    /// A node whose open returned is one its peer lists: the listener asked at once, with no wait
    /// between, names the dialling peer in every schedule. zenoh holds its table of transports from
    /// before it sends the OpenAck until the transport is in it, so no program reads the time
    /// between (`io/zenoh-transport/src/unicast/manager.rs` @ `guard.insert(config.zid, t.clone());`).
    /// Turned red by a listener that lists the peer in a hold of its lock after the one, or the
    /// none, its OpenAck was written under.
    #[test]
    fn a_listener_lists_a_peer_whose_open_returned() {
        model::check_with(SEARCH, || {
            let streams = Streams::new();
            // SAFETY: both sessions are the test's own, alive until they are closed here.
            unsafe {
                let listener = open(&streams, Z_CONFIG_LISTEN_KEY);
                let dialler = open_with(&streams, Z_CONFIG_CONNECT_KEY, |config| {
                    state_in(config, Z_CONFIG_MODE_KEY, c"peer");
                });
                let listed = peers(&listener);
                close(dialler);
                close(listener);
                assert_eq!(listed, 1, "the peers the listener lists");
            }
        });
    }

    /// A listener's puts made as soon as the peer's open returned, while the listener's read still
    /// brings the link up, all reach that peer: it declares its subscriber before anything of the
    /// link is read there, so each value is on the link or lost. The CONTROL is that the listener
    /// lists the peer before the first of them. Turned red by a link the listener lists before its
    /// puts go to it (`EventSink::opens`).
    #[test]
    #[cfg(feature = "link-tcp")]
    fn what_a_listener_puts_as_a_peers_open_returns_reaches_that_peer() {
        /// How many values the listener puts, one behind the other.
        const VALUES: usize = 3;
        model::check_with(SEARCH, || {
            let streams = Streams::new();
            let heard = AtomicUsize::new(0);
            // SAFETY: every object is the test's own, alive while it is used, and the count
            // outlives the session that reaches it.
            unsafe {
                let listener = open(&streams, Z_CONFIG_LISTEN_KEY);
                let mut config: z_owned_config_t = std::mem::zeroed();
                assert_eq!(z_config_default(&mut config), Z_OK);
                state_in(&mut config, Z_CONFIG_CONNECT_KEY, Streams::LOCATOR);
                state_in(&mut config, Z_CONFIG_MODE_KEY, c"peer");
                streams.carry(&mut config);
                let mut options: z_open_options_t = std::mem::zeroed();
                z_open_options_default(&mut options);
                options.auto_start_read_task = false;
                let mut dialler: z_owned_session_t = std::mem::zeroed();
                assert_eq!(
                    z_open(&mut dialler, z_config_move(&mut config), &options),
                    Z_OK
                );
                let listed = peers(&listener);
                #[cfg(feature = "link-facts")]
                {
                    use wz_capi_pico::link_facts::{zext_session_get_links, zext_session_links_t};
                    let mut links: zext_session_links_t = std::mem::zeroed();
                    links.struct_size = size_of::<zext_session_links_t>();
                    assert_eq!(
                        zext_session_get_links(z_session_loan(&listener), &mut links),
                        Z_OK
                    );
                    assert_eq!(links.counts.accepted, listed, "CONTROL: the links counted");
                }
                for _ in 0..VALUES {
                    assert_eq!(put_with(&listener, c"demo/a", c"value", None), Z_OK);
                }
                let mut closure = std::mem::zeroed();
                assert_eq!(
                    z_closure_sample(
                        &mut closure,
                        Some(on_counted),
                        None,
                        core::ptr::from_ref(&heard).cast_mut().cast()
                    ),
                    Z_OK
                );
                let view = key(c"demo/a");
                let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
                assert_eq!(
                    z_declare_subscriber(
                        z_session_loan(&dialler),
                        &mut subscriber,
                        z_view_keyexpr_loan(&view),
                        z_closure_sample_move(&mut closure),
                        std::ptr::null(),
                    ),
                    Z_OK
                );
                assert_eq!(
                    zp_start_read_task(z_session_loan_mut(&mut dialler), std::ptr::null()),
                    Z_OK
                );
                let all = until(|| heard.load(Ordering::SeqCst) == VALUES);
                let _ = z_undeclare_subscriber(z_subscriber_move(&mut subscriber));
                close(dialler);
                close(listener);
                assert_eq!(listed, 1, "CONTROL: the peers the listener lists");
                assert!(all, "{} of {VALUES} values were heard", heard.into_inner());
            }
        });
    }

    /// The transport events of a watcher: the arrivals, then the departures.
    #[cfg(feature = "connectivity")]
    #[derive(Default)]
    struct Told([AtomicUsize; 2]);

    #[cfg(feature = "connectivity")]
    unsafe extern "C" fn count_event(event: *mut z_loaned_transport_event_t, told: *mut c_void) {
        // SAFETY: the context is the test's own count, and the event the library's for the call.
        let (told, kind) = unsafe { (&*told.cast::<Told>(), z_transport_event_kind(event)) };
        told.0[usize::from(kind != Z_SAMPLE_KIND_PUT)].fetch_add(1, Ordering::SeqCst);
    }

    #[cfg(feature = "connectivity")]
    unsafe extern "C" fn count_transport(_transport: *mut z_loaned_transport_t, seen: *mut c_void) {
        // SAFETY: the context is the test's own count.
        unsafe { &*seen.cast::<AtomicUsize>() }.fetch_add(1, Ordering::SeqCst);
    }

    /// A watcher of transports that asks for its history, declared on a listener as soon as the
    /// peer's open returned, hears that peer's arrival once in every schedule: from its history or
    /// as the link comes up, never both and never neither. The listing asked beside it names the
    /// peer. Turned red by a step that writes the OpenAck without `EventSink::opens`, or a history
    /// that names a peer before its arrival is told.
    #[cfg(feature = "connectivity")]
    #[test]
    fn a_watcher_declared_as_an_open_returns_hears_the_peer_once() {
        model::check_with(SEARCH, || {
            let streams = Streams::new();
            let (told, listed) = (Told::default(), AtomicUsize::new(0));
            // SAFETY: both sessions are the test's own, alive until they are closed here, and the
            // counts outlive the listener that reaches them.
            unsafe {
                let listener = open(&streams, Z_CONFIG_LISTEN_KEY);
                let dialler = open_with(&streams, Z_CONFIG_CONNECT_KEY, |config| {
                    state_in(config, Z_CONFIG_MODE_KEY, c"peer");
                });
                let mut closure = std::mem::zeroed();
                assert_eq!(
                    z_closure_transport(
                        &mut closure,
                        Some(count_transport),
                        None,
                        core::ptr::from_ref(&listed).cast_mut().cast(),
                    ),
                    Z_OK
                );
                assert_eq!(
                    z_info_transports(
                        z_session_loan(&listener),
                        z_closure_transport_move(&mut closure)
                    ),
                    Z_OK
                );
                let mut closure = std::mem::zeroed();
                assert_eq!(
                    z_closure_transport_event(
                        &mut closure,
                        Some(count_event),
                        None,
                        core::ptr::from_ref(&told).cast_mut().cast(),
                    ),
                    Z_OK
                );
                let mut options = std::mem::zeroed();
                z_transport_events_listener_options_default(&mut options);
                options.history = true;
                let mut watcher = std::mem::zeroed();
                assert_eq!(
                    z_declare_transport_events_listener(
                        z_session_loan(&listener),
                        &mut watcher,
                        z_closure_transport_event_move(&mut closure),
                        &options,
                    ),
                    Z_OK
                );
                let arrived = until(|| told.0[0].load(Ordering::SeqCst) != 0);
                close(dialler);
                let left = until(|| told.0[1].load(Ordering::SeqCst) != 0);
                close(listener);
                assert!(arrived && left, "the peer's arrival and departure are told");
            }
            assert_eq!(listed.into_inner(), 1, "the transports the listener lists");
            assert_eq!(told.0.map(AtomicUsize::into_inner), [1, 1]);
        });
    }

    /// What one block saw, on the model's clock: when the callback returned, when the dialling
    /// session stopped listing the listener (`None`: it never did), and whether samples put
    /// after the release were delivered.
    struct Blocked {
        released_ns: u64,
        ended_ns: Option<u64>,
        delivered_after: bool,
    }

    /// A listening session whose subscriber's callback blocks its read task for `block_ms` at the
    /// first sample, and a session that dials it and puts every [`PUBLISH_MS`] on the program's
    /// thread, reading the listener's lease as any peer does, until the callback has returned and
    /// three samples more were delivered, or the listener is gone.
    fn block_once(block_ms: u64) -> Blocked {
        let streams = Streams::new();
        // SAFETY: every object is the test's own, alive while it is used; the context is leaked.
        unsafe {
            let listener = open(&streams, Z_CONFIG_LISTEN_KEY);
            let blocking: &'static Blocking = Box::leak(Box::new(Blocking {
                block_ms,
                received: AtomicUsize::new(0),
                entered: AtomicBool::new(false),
                released_ns: AtomicU64::new(0),
            }));
            let mut closure = std::mem::zeroed();
            assert_eq!(
                z_closure_sample(
                    &mut closure,
                    Some(on_block_once),
                    None,
                    core::ptr::from_ref(blocking).cast_mut().cast()
                ),
                Z_OK
            );
            let view = key(c"wz/blocking/data");
            let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
            assert_eq!(
                z_declare_subscriber(
                    z_session_loan(&listener),
                    &mut subscriber,
                    z_view_keyexpr_loan(&view),
                    z_closure_sample_move(&mut closure),
                    std::ptr::null(),
                ),
                Z_OK
            );
            let dialler = open(&streams, Z_CONFIG_CONNECT_KEY);
            assert!(
                until(|| peers(&dialler) > 0),
                "CONTROL: the dialling session never listed the listener"
            );
            let mut ended_ns = None;
            let mut at_release = None;
            let mut delivered_after = false;
            let mut waited = 0;
            while waited < block_ms + 2 * LEASE_MS {
                put(&dialler, c"wz/blocking/data", c"blocking-callback");
                if ended_ns.is_none() && peers(&dialler) == 0 {
                    ended_ns = Some(model::now_ns());
                }
                if blocking.released_ns.load(Ordering::SeqCst) != 0 {
                    let received = blocking.received.load(Ordering::SeqCst);
                    let at = *at_release.get_or_insert(received);
                    delivered_after = received > at + 3;
                    if delivered_after || ended_ns.is_some() {
                        break;
                    }
                }
                wz_host_sync::sleep_ms(PUBLISH_MS);
                waited += PUBLISH_MS;
            }
            assert!(
                blocking.entered.load(Ordering::SeqCst),
                "CONTROL: no sample reached the callback, so nothing blocked"
            );
            let _ = z_undeclare_subscriber(z_subscriber_move(&mut subscriber));
            close(dialler);
            close(listener);
            Blocked {
                released_ns: blocking.released_ns.load(Ordering::SeqCst),
                ended_ns,
                delivered_after,
            }
        }
    }

    /// The control of the one below: a callback that blocks well inside the lease leaves the
    /// session standing and delivering, so a failure there is the lease's and not the harness's.
    #[test]
    fn a_callback_that_blocks_briefly_keeps_the_session_and_its_delivery() {
        model::check_with(SAMPLED, || {
            let blocked = block_once(LEASE_MS / 5);
            assert_ne!(
                blocked.released_ns, 0,
                "the blocked callback never returned"
            );
            assert_eq!(
                blocked.ended_ns, None,
                "the dialling session lost the listener"
            );
            assert!(
                blocked.delivered_after,
                "no delivery after the callback returned"
            );
        });
    }

    /// zenoh-pico's contract: a callback runs on the read task, and the session's keep-alives on
    /// the same executor, so one that blocks stops them with the read, and the dialling session's
    /// lease of the listener runs out before the callback returns once the block passes a lease.
    /// Turned red by a session that sends its keep-alives beside its read. A build that carries
    /// `lease-beside-read` does, below.
    #[cfg(not(feature = "lease-beside-read"))]
    #[test]
    fn a_callback_that_blocks_past_the_lease_stops_the_keep_alives_with_the_read() {
        model::check_with(SAMPLED, || {
            let blocked = block_once(2 * LEASE_MS + 3_000);
            assert_ne!(
                blocked.released_ns, 0,
                "the blocked callback never returned"
            );
            assert!(
                blocked
                    .ended_ns
                    .is_some_and(|ended| ended < blocked.released_ns),
                "the dialling session kept a listener whose read was blocked past the lease \
                     (it lost it at {:?} ns, the callback returned at {} ns)",
                blocked.ended_ns,
                blocked.released_ns
            );
        });
    }

    /// The same callback in a session that states no policy, of a build that carries
    /// `lease-beside-read`: the session's lease task sends its keep-alives beside the read, so the
    /// dialling session keeps the listener through a block of more than two leases, and what it put
    /// meanwhile is delivered after. Turned red by a `lease-beside-read` that defaults to `off`.
    #[cfg(feature = "lease-beside-read")]
    #[test]
    fn a_callback_that_blocks_past_the_lease_leaves_an_unstated_session_its_link() {
        model::check_with(SAMPLED, || {
            let blocked = block_once(2 * LEASE_MS + 3_000);
            assert_ne!(
                blocked.released_ns, 0,
                "the blocked callback never returned"
            );
            assert_eq!(blocked.ended_ns, None, "the dialling session lost it");
            assert!(
                blocked.delivered_after,
                "no delivery after the callback returned"
            );
        });
    }

    unsafe extern "C" fn on_counted(_sample: *const z_loaned_sample_t, context: *mut c_void) {
        // SAFETY: the context the test made, leaked.
        unsafe { (*context.cast::<AtomicUsize>()).fetch_add(1, Ordering::SeqCst) };
    }

    /// A session opened without its read task is stepped by the program: what the listening
    /// session publishes reaches it only through its own steps, a step is refused while its read
    /// task runs and taken again once the task is stopped, and a closed session refuses one.
    #[test]
    #[cfg(feature = "link-tcp")]
    fn a_session_opened_without_its_read_task_is_stepped_by_the_program() {
        model::check_with(LONG, || {
            let streams = Streams::new();
            // SAFETY: every object is the test's own, alive while it is used; the counter is
            // leaked.
            unsafe {
                let listener = open(&streams, Z_CONFIG_LISTEN_KEY);
                let mut config: z_owned_config_t = std::mem::zeroed();
                assert_eq!(z_config_default(&mut config), Z_OK);
                assert_eq!(
                    zp_config_insert(
                        z_config_loan_mut(&mut config),
                        Z_CONFIG_CONNECT_KEY,
                        Streams::LOCATOR.as_ptr()
                    ),
                    Z_OK
                );
                streams.carry(&mut config);
                let mut options: z_open_options_t = std::mem::zeroed();
                z_open_options_default(&mut options);
                options.auto_start_read_task = false;
                let mut stepped: z_owned_session_t = std::mem::zeroed();
                assert_eq!(
                    z_open(&mut stepped, z_config_move(&mut config), &options),
                    Z_OK
                );
                let received: &'static AtomicUsize = Box::leak(Box::new(AtomicUsize::new(0)));
                let mut closure = std::mem::zeroed();
                assert_eq!(
                    z_closure_sample(
                        &mut closure,
                        Some(on_counted),
                        None,
                        core::ptr::from_ref(received).cast_mut().cast()
                    ),
                    Z_OK
                );
                let view = key(c"demo/**");
                let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
                assert_eq!(
                    z_declare_subscriber(
                        z_session_loan(&stepped),
                        &mut subscriber,
                        z_view_keyexpr_loan(&view),
                        z_closure_sample_move(&mut closure),
                        std::ptr::null(),
                    ),
                    Z_OK
                );
                let step = |session: &z_owned_session_t| {
                    zext_session_step(z_session_loan(session), 10, core::ptr::null_mut())
                };
                assert!(
                    until(|| {
                        put(&listener, c"demo/a", c"cycle");
                        assert_eq!(
                            step(&stepped),
                            Z_OK,
                            "a session without its read task steps"
                        );
                        received.load(Ordering::SeqCst) > 0
                    }),
                    "no sample reached the stepped session"
                );
                let before = received.load(Ordering::SeqCst);
                put(&listener, c"demo/a", c"cycle");
                wz_host_sync::sleep_ms(PUBLISH_MS);
                assert_eq!(
                    received.load(Ordering::SeqCst),
                    before,
                    "a sample was handed out between two steps"
                );
                assert_eq!(
                    zp_start_read_task(z_session_loan_mut(&mut stepped), std::ptr::null()),
                    Z_OK
                );
                assert_eq!(step(&stepped), ZEXT_ERR_READ_TASK_RUNS);
                assert_eq!(zp_stop_read_task(z_session_loan_mut(&mut stepped)), Z_OK);
                assert_eq!(
                    step(&stepped),
                    Z_OK,
                    "the stopped task leaves the steps to the program"
                );
                let _ = z_undeclare_subscriber(z_subscriber_move(&mut subscriber));
                z_close(z_session_loan_mut(&mut stepped), std::ptr::null());
                assert_eq!(
                    zext_session_step(z_session_loan(&stepped), 0, core::ptr::null_mut()),
                    Z_ERR_SESSION_CLOSED
                );
                z_session_drop(z_session_move(&mut stepped));
                close(listener);
            }
        });
    }

    /// One holder's counted reference to a fifo channel, laid out as pico's channel macro lays out
    /// the handler's and the callback's context.
    #[cfg(feature = "link-tcp")]
    #[repr(C)]
    struct Holder {
        fifo: *mut _z_fifo_mt_t,
        count: *mut c_void,
    }

    /// Samples the subscriber below was called with, and how many of its elements were freed.
    #[cfg(feature = "link-tcp")]
    static CALLED: AtomicUsize = AtomicUsize::new(0);
    #[cfg(feature = "link-tcp")]
    static FREED: AtomicUsize = AtomicUsize::new(0);

    #[cfg(feature = "link-tcp")]
    unsafe extern "C" fn free_mark(mark: *mut *mut c_void) {
        // SAFETY: an element the callback below boxed, freed once.
        drop(unsafe { Box::from_raw((*mark).cast::<u8>()) });
        FREED.fetch_add(1, Ordering::SeqCst);
    }

    /// The channel macro's `_send`: a mark pushed while the handler stands.
    #[cfg(feature = "link-tcp")]
    unsafe extern "C" fn send_mark(_sample: *const z_loaned_sample_t, context: *mut c_void) {
        // SAFETY: the callback's holder, which stands until `leave` below.
        unsafe {
            let holder = &*context.cast::<Holder>();
            if _z_rc_strong_count(holder.count) > 1 {
                CALLED.fetch_add(1, Ordering::SeqCst);
                let mark = Box::into_raw(Box::new(0u8));
                let _ = _z_fifo_mt_push(mark.cast(), holder.fifo.cast(), Some(free_mark));
            }
        }
    }

    /// The channel macro's `_rc_drop`, and its `_close` as the closure's drop: the fifo goes with
    /// its last holder.
    #[cfg(feature = "link-tcp")]
    unsafe extern "C" fn leave(context: *mut c_void) {
        let holder = context.cast::<Holder>();
        // SAFETY: a holder boxed by the test, let go of once.
        unsafe {
            if _z_rc_decrease_strong(core::ptr::addr_of_mut!((*holder).count)) {
                _z_fifo_mt_free((*holder).fifo, Some(free_mark));
            }
            drop(Box::from_raw(holder));
        }
    }

    /// A program whose subscriber's callback waits in a full fifo channel lets go of the handler,
    /// and its undeclare returns: the push the callback waits in ends, and every element is freed
    /// once. Turned red by a handler's end that leaves the push waiting, which the undeclare then
    /// waits for.
    #[test]
    #[cfg(feature = "link-tcp")]
    fn an_undeclare_returns_once_the_handler_of_its_full_channel_is_let_go() {
        model::check_with(LONG, || {
            CALLED.store(0, Ordering::SeqCst);
            FREED.store(0, Ordering::SeqCst);
            let streams = Streams::new();
            // SAFETY: every object is the test's own, alive while it is used; a holder is boxed as
            // the macro allocates one, and let go of once.
            unsafe {
                let listener = open(&streams, Z_CONFIG_LISTEN_KEY);
                let fifo = _z_fifo_mt_new(1);
                let mut count = std::ptr::null_mut();
                assert_eq!(_z_rc_init(&mut count), Z_OK);
                assert_eq!(_z_rc_increase_strong(count), Z_OK);
                let holder = || Box::into_raw(Box::new(Holder { fifo, count })).cast::<c_void>();
                let (handler, callback) = (holder(), holder());
                let mut closure = std::mem::zeroed();
                assert_eq!(
                    z_closure_sample(&mut closure, Some(send_mark), Some(leave), callback),
                    Z_OK
                );
                let view = key(c"demo/a");
                let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
                assert_eq!(
                    z_declare_subscriber(
                        z_session_loan(&listener),
                        &mut subscriber,
                        z_view_keyexpr_loan(&view),
                        z_closure_sample_move(&mut closure),
                        std::ptr::null(),
                    ),
                    Z_OK
                );
                let dialler = open(&streams, Z_CONFIG_CONNECT_KEY);
                assert!(
                    until(|| {
                        put(&dialler, c"demo/a", c"mark");
                        CALLED.load(Ordering::SeqCst) == 2
                    }),
                    "CONTROL: the second sample never came to the full channel"
                );
                assert_eq!(
                    FREED.load(Ordering::SeqCst),
                    0,
                    "CONTROL: nothing is let go"
                );
                leave(handler);
                assert_eq!(
                    z_undeclare_subscriber(z_subscriber_move(&mut subscriber)),
                    Z_OK
                );
                assert_eq!(FREED.load(Ordering::SeqCst), 2, "each element, once");
                close(dialler);
                close(listener);
            }
        });
    }

    /// Sessions whose `lease-beside-read` policy is on, each with a lease task of its own: their
    /// peers hear them while a callback, or a full channel, holds their read.
    #[cfg(all(
        feature = "lease-beside-read",
        feature = "config-policy",
        feature = "link-tcp"
    ))]
    mod own_lease {
        use std::ffi::c_char;

        use wz_capi_pico::config_policy::zext_config_set_policy;
        use wz_capi_pico::drive_mode::{zext_config_set_drive, ZEXT_DRIVE_APPLICATION};
        use wz_capi_pico::get::z_query_consolidation_none;
        use wz_capi_pico::handlers::{_z_fifo_mt_clear, _z_fifo_mt_init, _z_fifo_mt_pull};
        use wz_capi_pico::lent_query::z_query_keyexpr;
        use wz_capi_pico::session_task::{zext_session_get_task_count, zext_session_get_task_name};
        use wz_capi_pico::{
            z_bytes_copy_from_buf, z_query_reply, zp_lease_task_is_running, zp_start_lease_task,
            zp_stop_lease_task,
        };

        use super::*;

        /// The runs drawn of a scenario that spans several leases: what holds a read is the same in
        /// every schedule, and what the draws vary is the lease task's turns beside it.
        const LEASES: Search = Search {
            sampled: Some(Sampled {
                seed: 0x77a7_5eed,
                runs: 48,
                depth: 3,
            }),
            ..SAMPLED
        };

        /// How long a read is held in these tests: past a peer's lease of the session whatever it
        /// heard last, several times over.
        const HELD_MS: u64 = 4 * LEASE_MS;

        /// The room of a channel, how many messages are sent into it, and the bytes of each.
        const ROOM: usize = 16;
        const SENT: usize = 200;
        const PAYLOAD: [u8; 1_000] = [0x5a; 1_000];

        /// What a peer's stack keeps for a session that does not read: more than all that is sent, as
        /// a host's socket buffers are, so no send of these tests waits for room.
        const STACK_BYTES: usize = 4 * SENT * PAYLOAD.len();

        const DATA: &CStr = c"wz/own/lease/data";
        const ECHO: &CStr = c"wz/own/lease/echo";

        /// [`open`], the session's `lease-beside-read` policy on.
        ///
        /// # Safety
        /// As [`open`].
        unsafe fn open_beside(streams: &Arc<Streams>, key: u8) -> z_owned_session_t {
            // SAFETY: the caller's; the names are C strings.
            unsafe {
                open_with(streams, key, |config| {
                    assert_eq!(
                        state_policy(config, c"on"),
                        Z_OK,
                        "the build carries the policy"
                    );
                })
            }
        }

        unsafe fn state_policy(config: &mut z_owned_config_t, value: &CStr) -> ZResult {
            // SAFETY: the caller's config, and two C strings.
            unsafe {
                zext_config_set_policy(
                    z_config_loan_mut(config),
                    c"lease-beside-read".as_ptr(),
                    value.as_ptr(),
                )
            }
        }

        /// How many tasks `session` counts.
        ///
        /// # Safety
        /// `session` is a session of the test's.
        unsafe fn tasks(session: &z_owned_session_t) -> usize {
            let mut count = usize::MAX;
            // SAFETY: the caller's.
            let counted =
                unsafe { zext_session_get_task_count(z_session_loan(session), &mut count) };
            assert_eq!(counted, Z_OK);
            count
        }

        /// A fifo channel of [`ROOM`] places, as `z_fifo_channel_sample_new` makes one, whose
        /// elements are marks: a push into a full one waits for the program's pull.
        struct Channel {
            fifo: std::cell::UnsafeCell<_z_fifo_mt_t>,
            pushed: AtomicUsize,
        }

        // SAFETY: the library's calls take the channel's own lock.
        unsafe impl Sync for Channel {}

        unsafe extern "C" fn let_go_of_mark(_mark: *mut *mut c_void) {}
        unsafe extern "C" fn take_mark(_into: *mut c_void, _mark: *mut c_void) {}

        impl Channel {
            fn new() -> &'static Self {
                // SAFETY: the library writes the whole struct over the zeroes; it is leaked, so it
                // stays where it was made.
                unsafe {
                    let made: &'static Self = Box::leak(Box::new(Self {
                        fifo: std::cell::UnsafeCell::new(std::mem::zeroed()),
                        pushed: AtomicUsize::new(0),
                    }));
                    assert_eq!(_z_fifo_mt_init(made.fifo.get(), ROOM), Z_OK);
                    made
                }
            }

            fn context(&'static self) -> *mut c_void {
                core::ptr::from_ref(self).cast_mut().cast()
            }

            /// Push a mark, as the channel's callback pushes its clone of what it was called with.
            fn push(&'static self) {
                // SAFETY: the channel is made and never freed; the mark is its own address, which
                // nothing reads.
                let pushed = unsafe {
                    _z_fifo_mt_push(self.context(), self.fifo.get().cast(), Some(let_go_of_mark))
                };
                assert_eq!(pushed, Z_OK);
                self.pushed.fetch_add(1, Ordering::SeqCst);
            }

            /// Pull `count` marks, waiting for each.
            fn pull(&'static self, count: usize) {
                for at in 0..count {
                    let mut into = core::ptr::null_mut::<c_void>();
                    // SAFETY: as in `push`; the element's move reads neither place.
                    let pulled = unsafe {
                        _z_fifo_mt_pull(
                            (&raw mut into).cast(),
                            self.fifo.get().cast(),
                            Some(take_mark),
                        )
                    };
                    assert_eq!(pulled, Z_OK, "the mark {at} of {count}");
                }
            }

            /// Hold the read behind the full channel for [`HELD_MS`], then take all that was sent.
            fn held_then_drained(&'static self, sent: usize) {
                assert!(
                    until(|| self.pushed.load(Ordering::SeqCst) == ROOM),
                    "CONTROL: the channel never filled"
                );
                wz_host_sync::sleep_ms(HELD_MS);
                assert_eq!(
                    self.pushed.load(Ordering::SeqCst),
                    ROOM,
                    "CONTROL: the read went on past a full channel"
                );
                self.pull(sent);
            }
        }

        unsafe extern "C" fn sample_into_channel(
            _sample: *const z_loaned_sample_t,
            channel: *mut c_void,
        ) {
            // SAFETY: the channel the test made, leaked.
            unsafe { &*channel.cast::<Channel>() }.push();
        }

        unsafe extern "C" fn reply_into_channel(
            _reply: *mut z_loaned_reply_t,
            channel: *mut c_void,
        ) {
            // SAFETY: the channel the test made, leaked.
            unsafe { &*channel.cast::<Channel>() }.push();
        }

        /// [`PAYLOAD`], owned.
        fn payload() -> wz_capi_pico::z_owned_bytes_t {
            // SAFETY: a zeroed owned value is the gravestone the copy overwrites.
            unsafe {
                let mut bytes = std::mem::zeroed();
                assert_eq!(
                    z_bytes_copy_from_buf(&mut bytes, PAYLOAD.as_ptr(), PAYLOAD.len()),
                    Z_OK
                );
                bytes
            }
        }

        /// A subscriber whose fifo channel is full holds the session's read for four leases, and the
        /// session that puts into it keeps its link: every put answered 0 is taken out of the channel
        /// once the program pulls. Turned red by a session with no lease task: the putting session
        /// ends the link a lease in, and what it had sent is lost with it.
        #[test]
        fn a_full_channel_of_a_subscriber_costs_neither_the_link_nor_a_put() {
            model::check_with(LEASES, || {
                let streams = Streams::new();
                streams.keep_refused(STACK_BYTES);
                // SAFETY: every object is the test's own, alive while it is used; the channel is
                // leaked.
                unsafe {
                    let listener = open_beside(&streams, Z_CONFIG_LISTEN_KEY);
                    let channel = Channel::new();
                    let mut subscriber =
                        subscriber_on(&listener, DATA, sample_into_channel, channel.context());
                    let dialler = open_beside(&streams, Z_CONFIG_CONNECT_KEY);
                    assert!(until(|| peers(&dialler) == 1));
                    let mut options: z_put_options_t = std::mem::zeroed();
                    z_put_options_default(&mut options);
                    options.congestion_control = CONGESTION_BLOCK;
                    let view = key(DATA);
                    for at in 0..SENT {
                        let mut bytes = payload();
                        let put = z_put(
                            z_session_loan(&dialler),
                            z_view_keyexpr_loan(&view),
                            z_bytes_move(&mut bytes),
                            &options,
                        );
                        assert_eq!(put, Z_OK, "the put {at}");
                    }
                    channel.held_then_drained(SENT);
                    assert_eq!(peers(&dialler), 1, "the link stands");
                    let _ = z_undeclare_subscriber(z_subscriber_move(&mut subscriber));
                    _z_fifo_mt_clear(channel.fifo.get(), Some(let_go_of_mark));
                    close(dialler);
                    close(listener);
                }
            });
        }

        unsafe extern "C" fn answer_many(query: *const z_loaned_query_t, _context: *mut c_void) {
            for at in 0..SENT {
                // SAFETY: the query is the call's, the payload made here.
                let replied = unsafe {
                    let mut bytes = payload();
                    z_query_reply(
                        query,
                        z_query_keyexpr(query),
                        z_bytes_move(&mut bytes),
                        std::ptr::null(),
                    )
                };
                assert_eq!(replied, Z_OK, "the reply {at}");
            }
        }

        /// The replies of a get into a full fifo channel hold the asking session's read as the
        /// samples of a subscriber do: its link stands, and every reply answered 0 is taken out of
        /// the channel. Turned red by an asking session with no lease task.
        #[test]
        fn a_full_channel_of_a_get_costs_neither_the_link_nor_a_reply() {
            model::check_with(LEASES, || {
                let streams = Streams::new();
                streams.keep_refused(STACK_BYTES);
                // SAFETY: as above.
                unsafe {
                    let answering = open_beside(&streams, Z_CONFIG_LISTEN_KEY);
                    let mut closure = std::mem::zeroed();
                    assert_eq!(
                        z_closure_query(
                            &mut closure,
                            Some(answer_many),
                            None,
                            std::ptr::null_mut()
                        ),
                        Z_OK
                    );
                    let view = key(DATA);
                    let mut queryable: z_owned_queryable_t = std::mem::zeroed();
                    assert_eq!(
                        z_declare_queryable(
                            z_session_loan(&answering),
                            &mut queryable,
                            z_view_keyexpr_loan(&view),
                            z_closure_query_move(&mut closure),
                            std::ptr::null(),
                        ),
                        Z_OK
                    );
                    let asking = open_beside(&streams, Z_CONFIG_CONNECT_KEY);
                    assert!(until(|| peers(&asking) == 1));
                    // The queryable is told as the link comes up.
                    wz_host_sync::sleep_ms(PUBLISH_MS);
                    let channel = Channel::new();
                    let mut closure = std::mem::zeroed();
                    assert_eq!(
                        z_closure_reply(
                            &mut closure,
                            Some(reply_into_channel),
                            None,
                            channel.context()
                        ),
                        Z_OK
                    );
                    let mut options: z_get_options_t = std::mem::zeroed();
                    z_get_options_default(&mut options);
                    options.timeout_ms = 10 * HELD_MS;
                    options.consolidation = z_query_consolidation_none();
                    assert_eq!(
                        z_get(
                            z_session_loan(&asking),
                            z_view_keyexpr_loan(&view),
                            std::ptr::null(),
                            z_closure_reply_move(&mut closure),
                            &mut options,
                        ),
                        Z_OK
                    );
                    channel.held_then_drained(SENT);
                    assert_eq!(peers(&asking), 1, "the link stands");
                    let _ = z_undeclare_queryable(z_queryable_move(&mut queryable));
                    _z_fifo_mt_clear(channel.fifo.get(), Some(let_go_of_mark));
                    close(asking);
                    close(answering);
                }
            });
        }

        /// What a callback that sleeps past the lease does before it returns, and what it answered.
        struct Late {
            session: AtomicPtr<z_owned_session_t>,
            answered: AtomicI8,
        }

        /// Nothing answered yet.
        const UNANSWERED: ZResult = ZResult::MAX;

        impl Late {
            fn new() -> &'static Self {
                Box::leak(Box::new(Self {
                    session: AtomicPtr::new(std::ptr::null_mut()),
                    answered: AtomicI8::new(UNANSWERED),
                }))
            }

            fn context(&'static self) -> *mut c_void {
                core::ptr::from_ref(self).cast_mut().cast()
            }
        }

        unsafe extern "C" fn echo_late(_sample: *const z_loaned_sample_t, late: *mut c_void) {
            // SAFETY: the context the test made, leaked, and its session, open while this runs.
            unsafe {
                let late = &*late.cast::<Late>();
                wz_host_sync::sleep_ms(HELD_MS);
                let session = &*late.session.load(Ordering::SeqCst);
                let put = put_with(session, ECHO, c"echo", None);
                late.answered.store(put, Ordering::SeqCst);
            }
        }

        unsafe extern "C" fn reply_late(query: *const z_loaned_query_t, late: *mut c_void) {
            // SAFETY: as above; the query is the call's.
            unsafe {
                let late = &*late.cast::<Late>();
                wz_host_sync::sleep_ms(HELD_MS);
                let mut bytes = payload();
                let replied = z_query_reply(
                    query,
                    z_query_keyexpr(query),
                    z_bytes_move(&mut bytes),
                    std::ptr::null(),
                );
                late.answered.store(replied, Ordering::SeqCst);
            }
        }

        unsafe extern "C" fn count_reply(_reply: *mut z_loaned_reply_t, count: *mut c_void) {
            // SAFETY: the counter the test made, leaked.
            unsafe { (*count.cast::<AtomicUsize>()).fetch_add(1, Ordering::SeqCst) };
        }

        /// A put a callback makes once it has blocked for four leases, and a reply a queryable's
        /// callback makes then, each answered 0, reach the peer. Turned red by a session with no
        /// lease task: the peer is gone by then, and both are answered 0 and reach nobody.
        #[test]
        fn a_put_and_a_reply_of_a_callback_past_the_lease_reach_the_peer() {
            model::check_with(LEASES, || {
                let streams = Streams::new();
                // SAFETY: as above; the listener's place outlives the callbacks that read it.
                unsafe {
                    let listener = open_beside(&streams, Z_CONFIG_LISTEN_KEY);
                    let (put, reply) = (Late::new(), Late::new());
                    put.session
                        .store(core::ptr::from_ref(&listener).cast_mut(), Ordering::SeqCst);
                    let mut subscriber = subscriber_on(&listener, DATA, echo_late, put.context());
                    let mut closure = std::mem::zeroed();
                    assert_eq!(
                        z_closure_query(&mut closure, Some(reply_late), None, reply.context()),
                        Z_OK
                    );
                    let view = key(DATA);
                    let mut queryable: z_owned_queryable_t = std::mem::zeroed();
                    assert_eq!(
                        z_declare_queryable(
                            z_session_loan(&listener),
                            &mut queryable,
                            z_view_keyexpr_loan(&view),
                            z_closure_query_move(&mut closure),
                            std::ptr::null(),
                        ),
                        Z_OK
                    );
                    let dialler = open_beside(&streams, Z_CONFIG_CONNECT_KEY);
                    let counted =
                        || -> &'static AtomicUsize { Box::leak(Box::new(AtomicUsize::new(0))) };
                    let (echoes, replies) = (counted(), counted());
                    let mut echoed = subscriber_on(
                        &dialler,
                        ECHO,
                        on_counted,
                        core::ptr::from_ref(echoes).cast_mut().cast(),
                    );
                    assert!(until(|| peers(&dialler) == 1));
                    // Each end is told the other's declarations as the link comes up.
                    wz_host_sync::sleep_ms(PUBLISH_MS);

                    assert_eq!(put_with(&dialler, DATA, c"block", None), Z_OK);
                    wz_host_sync::sleep_ms(HELD_MS + PUBLISH_MS);
                    assert_eq!(put.answered.load(Ordering::SeqCst), Z_OK);
                    assert_eq!(echoes.load(Ordering::SeqCst), 1, "the put arrived");

                    let mut closure = std::mem::zeroed();
                    assert_eq!(
                        z_closure_reply(
                            &mut closure,
                            Some(count_reply),
                            None,
                            core::ptr::from_ref(replies).cast_mut().cast()
                        ),
                        Z_OK
                    );
                    let mut options: z_get_options_t = std::mem::zeroed();
                    z_get_options_default(&mut options);
                    options.timeout_ms = 10 * HELD_MS;
                    assert_eq!(
                        z_get(
                            z_session_loan(&dialler),
                            z_view_keyexpr_loan(&view),
                            std::ptr::null(),
                            z_closure_reply_move(&mut closure),
                            &mut options,
                        ),
                        Z_OK
                    );
                    wz_host_sync::sleep_ms(HELD_MS + PUBLISH_MS);
                    assert_eq!(reply.answered.load(Ordering::SeqCst), Z_OK);
                    assert_eq!(replies.load(Ordering::SeqCst), 1, "the reply arrived");
                    assert_eq!(peers(&dialler), 1, "the link stands");

                    let _ = z_undeclare_subscriber(z_subscriber_move(&mut echoed));
                    let _ = z_undeclare_subscriber(z_subscriber_move(&mut subscriber));
                    let _ = z_undeclare_queryable(z_queryable_move(&mut queryable));
                    close(dialler);
                    close(listener);
                }
            });
        }

        /// The lease task at the doors of the C ABI: counted and named beside the read task, started
        /// by the open and by a start of the read task alone, once however both are asked, ended by
        /// its own stop, by the read task's and by the close; none for a session whose policy is off
        /// or that the application drives; and an open that fails leaves none, as a thread left
        /// running would keep the model's run from ending. Turned red by a start that makes a second
        /// thread, or a stop that leaves the first.
        #[test]
        fn the_lease_task_stands_with_the_read_task_at_the_doors() {
            model::check_with(LEASES, || {
                let streams = Streams::new();
                // SAFETY: as above.
                unsafe {
                    let mut session = open_beside(&streams, Z_CONFIG_LISTEN_KEY);
                    let runs = |session: &z_owned_session_t| {
                        (
                            zp_read_task_is_running(z_session_loan(session)),
                            zp_lease_task_is_running(z_session_loan(session)),
                        )
                    };
                    assert_eq!((tasks(&session), runs(&session)), (2, (true, true)));
                    let mut name: *const c_char = std::ptr::null();
                    assert_eq!(
                        zext_session_get_task_name(z_session_loan(&session), 1, &mut name),
                        Z_OK
                    );
                    assert_eq!(CStr::from_ptr(name), c"lease");
                    let session_mut = z_session_loan_mut(&mut session);
                    assert_eq!(zp_start_lease_task(session_mut, std::ptr::null()), Z_OK);
                    assert_eq!(zp_start_read_task(session_mut, std::ptr::null()), Z_OK);
                    assert_eq!(runs(&session), (true, true));
                    assert_eq!(zp_stop_lease_task(session_mut), Z_OK);
                    assert_eq!(runs(&session), (true, false));
                    assert_eq!(zp_start_lease_task(session_mut, std::ptr::null()), Z_OK);
                    assert_eq!(runs(&session), (true, true));
                    assert_eq!(zp_stop_read_task(session_mut), Z_OK);
                    assert_eq!(runs(&session), (false, false));
                    assert_eq!(zp_start_read_task(session_mut, std::ptr::null()), Z_OK);
                    assert_eq!(runs(&session), (true, true), "the read task's start alone");
                    close(session);

                    let off = open_with(&Streams::new(), Z_CONFIG_LISTEN_KEY, |config| {
                        assert_eq!(state_policy(config, c"off"), Z_OK);
                    });
                    assert_eq!((tasks(&off), runs(&off)), (1, (true, true)), "the read's");
                    close(off);

                    let driven = open_with(&Streams::new(), Z_CONFIG_LISTEN_KEY, |config| {
                        assert_eq!(state_policy(config, c"on"), Z_OK);
                        assert_eq!(
                            zext_config_set_drive(
                                z_config_loan_mut(config),
                                ZEXT_DRIVE_APPLICATION
                            ),
                            Z_OK
                        );
                    });
                    assert_eq!((tasks(&driven), runs(&driven)), (0, (false, false)));
                    close(driven);

                    // Nobody listens on these streams.
                    let streams = Streams::new();
                    let mut config: z_owned_config_t = std::mem::zeroed();
                    assert_eq!(z_config_default(&mut config), Z_OK);
                    state_in(&mut config, Z_CONFIG_CONNECT_KEY, Streams::LOCATOR);
                    assert_eq!(state_policy(&mut config, c"on"), Z_OK);
                    streams.carry(&mut config);
                    let mut refused: z_owned_session_t = std::mem::zeroed();
                    assert_eq!(
                        z_open(&mut refused, z_config_move(&mut config), std::ptr::null()),
                        Z_ERR_TRANSPORT_OPEN_FAILED
                    );
                }
            });
        }
    }

    /// A replay cache dropped by the program while the sessions run on their read tasks.
    #[cfg(all(feature = "replay-cache", feature = "config-policy"))]
    mod dropped_cache {
        use wz_capi_pico::config_policy::zext_config_set_policy;
        use wz_capi_pico::replay_publisher::*;

        use super::*;

        const KEPT: &CStr = c"demo/replay/dropped";
        const SUFFIX: &CStr = c"/replay-ask";
        /// [`KEPT`] followed by [`SUFFIX`].
        const ASKED: &CStr = c"demo/replay/dropped/replay-ask";
        /// A frame's bytes, each its number: one piece under `replay-reply-shape = segmented`, behind
        /// the piece's header.
        const FRAME: usize = 8;
        /// The profile of that piece, which `frame-per-sample` does not read.
        const SEGMENTS: &CStr = cr#"{"name":"replay-drop","segments":{"fields":[
          {"name":"mark","bytes":1,"equals":"0x7E"},
          {"name":"source","bytes":2},
          {"name":"seq","bytes":2},
          {"name":"whole","bytes":2},
          {"name":"pos","bytes":2}],
          "stream":["source"],"transfer":"seq","total":"whole","offset":"pos","total_max":1024}}"#;
        /// How long everything under way takes to come to rest: no thread is overtaken by the clock.
        const REST_MS: u64 = 100;
        /// How long the drop is under way before the peer reads again: past its first looks at the link,
        /// one each millisecond, and well within what it waits.
        const LATE_MS: u64 = 10;

        /// What the peer was handed.
        #[derive(Default)]
        struct Heard {
            /// The number of each live frame, in the order they came.
            live: Mutex<Vec<u8>>,
            /// Its get ended.
            done: AtomicBool,
        }

        unsafe extern "C" fn on_live(sample: *const z_loaned_sample_t, context: *mut c_void) {
            // SAFETY: the context the test made, leaked; the sample is the call's.
            unsafe {
                let mut slice = std::mem::zeroed();
                let payload = wz_capi_pico::z_sample_payload(sample);
                assert_eq!(wz_capi_pico::z_bytes_to_slice(payload, &mut slice), Z_OK);
                let loaned = wz_capi_pico::z_slice_loan(&slice);
                let bytes = std::slice::from_raw_parts(
                    wz_capi_pico::z_slice_data(loaned),
                    wz_capi_pico::z_slice_len(loaned),
                );
                let (_, frame) = bytes.split_last_chunk::<FRAME>().expect("a whole frame");
                assert!(frame.iter().all(|&byte| byte == frame[0]), "{frame:?}");
                let heard = &*context.cast::<Heard>();
                heard.live.lock().push(frame[0]);
                wz_capi_pico::z_slice_drop(wz_capi_pico::z_slice_move(&mut slice));
            }
        }

        unsafe extern "C" fn on_done(context: *mut c_void) {
            // SAFETY: as above.
            let heard = unsafe { &*context.cast::<Heard>() };
            heard.done.store(true, Ordering::SeqCst);
        }

        /// The cache of `publisher`, a publisher on [`KEPT`] of `session`, in `storage`: it serves
        /// [`ASKED`].
        ///
        /// # Safety
        /// `session` is an open session of the test's, and all three outlive the cache.
        unsafe fn cache_of(
            session: &z_owned_session_t,
            publisher: &z_owned_publisher_t,
            storage: &mut Vec<u8>,
        ) -> zext_owned_replay_publisher_t {
            let shape = zext_replay_shape_t {
                struct_size: size_of::<zext_replay_shape_t>(),
                frame_max: FRAME,
                depth: 8,
                instances: 1,
            };
            // SAFETY: the caller's.
            unsafe {
                let mut size = 0;
                assert_eq!(zext_replay_publisher_storage_size(&shape, &mut size), Z_OK);
                storage.resize(size, 0);
                let mut cache: zext_owned_replay_publisher_t = std::mem::zeroed();
                let made = zext_replay_publisher_new(
                    &mut cache,
                    z_session_loan(session),
                    z_publisher_loan(publisher),
                    storage.as_mut_ptr(),
                    storage.len(),
                    &shape,
                    std::ptr::null_mut(),
                );
                assert_eq!(made, Z_OK);
                let mut options: zext_replay_serve_options_t = std::mem::zeroed();
                options.struct_size = size_of::<zext_replay_serve_options_t>();
                zext_replay_serve_options_default(&mut options);
                options.segment_profile = SEGMENTS.as_ptr();
                options.segment_values = c"{\"source\": 9}".as_ptr();
                options.first_transfer = 1;
                options.chunk_bytes = FRAME;
                let view = key(KEPT);
                let served = zext_replay_publisher_serve(
                    zext_replay_publisher_loan(&cache),
                    z_view_keyexpr_loan(&view),
                    SUFFIX.as_ptr(),
                    &options,
                    std::ptr::null_mut(),
                );
                assert_eq!(served, Z_OK);
                cache
            }
        }

        /// Ask the cache from `session`, for longer than the run: the end is told to `heard`.
        ///
        /// # Safety
        /// `session` is an open session of the test's.
        unsafe fn ask(session: &z_owned_session_t, heard: &'static Heard) {
            // SAFETY: the caller's; the context is leaked.
            unsafe {
                let context = core::ptr::from_ref(heard).cast_mut().cast();
                let mut closure = std::mem::zeroed();
                let made = z_closure_reply(&mut closure, Some(on_reply), Some(on_done), context);
                assert_eq!(made, Z_OK);
                let mut options = std::mem::zeroed();
                wz_capi_pico::z_get_options_default(&mut options);
                options.timeout_ms = 600_000;
                let view = key(ASKED);
                let asked = z_get(
                    z_session_loan(session),
                    z_view_keyexpr_loan(&view),
                    std::ptr::null(),
                    z_closure_reply_move(&mut closure),
                    &mut options,
                );
                assert_eq!(asked, Z_OK);
            }
        }

        /// Whether `replay-serve-holds-sends` can be stated as `holds` in this build.
        ///
        /// # Safety
        /// `config` is a config of the test's.
        unsafe fn state_holds(config: &mut z_owned_config_t, holds: &CStr) -> bool {
            let policy = c"replay-serve-holds-sends".as_ptr();
            // SAFETY: the caller's.
            unsafe {
                zext_config_set_policy(z_config_loan_mut(config), policy, holds.as_ptr()) == Z_OK
            }
        }

        /// The scene of one run: each of `PEERS` peers that read nothing asks a cache, three frames are put
        /// for them, and the cache is dropped [`LATE_MS`] before they read again.
        fn scene<const PEERS: usize>(holds: &'static CStr) {
            let streams = Streams::new();
            // SAFETY: every object is the test's own, alive while it is used; the context is leaked.
            unsafe {
                let answers = streams.next_session();
                let serving = open_with(&streams, Z_CONFIG_LISTEN_KEY, |config| {
                    assert!(state_holds(config, holds));
                });
                let peers = [(); PEERS].map(|()| {
                    let asks = streams.next_session();
                    let heard: &'static Heard = Box::leak(Box::default());
                    (asks, open(&streams, Z_CONFIG_CONNECT_KEY), heard)
                });
                let view = key(KEPT);
                let mut publisher: z_owned_publisher_t = std::mem::zeroed();
                let declared = z_declare_publisher(
                    z_session_loan(&serving),
                    &mut publisher,
                    z_view_keyexpr_loan(&view),
                    std::ptr::null(),
                );
                assert_eq!(declared, Z_OK);
                let mut storage = Vec::new();
                let mut cache = cache_of(&serving, &publisher, &mut storage);
                let loan = zext_replay_publisher_loan(&cache);
                let recorded = zext_replay_publisher_record(loan, 0, 1, [1; FRAME].as_ptr(), FRAME);
                assert_eq!(recorded, Z_OK);
                let mut subscribers = peers.each_ref().map(|(_, asking, heard)| {
                    let context = core::ptr::from_ref::<Heard>(heard).cast_mut().cast();
                    subscriber_on(asking, KEPT, on_live, context)
                });
                wz_host_sync::sleep_ms(REST_MS);
                for (asks, asking, heard) in &peers {
                    let refused = streams.refused_for_room();
                    streams.stop_reading(answers, *asks, true);
                    ask(asking, heard);
                    wz_host_sync::sleep_ms(REST_MS);
                    let refused = streams.refused_for_room() - refused;
                    assert!(refused > 0, "CONTROL: the link had room");
                }
                for at in 2..=4 {
                    let put = zext_replay_publisher_put(
                        loan,
                        0,
                        at.into(),
                        [at; FRAME].as_ptr(),
                        FRAME,
                        ZEXT_REPLAY_SEND_EVENT,
                        std::ptr::null_mut(),
                    );
                    assert_eq!(put, Z_OK);
                }
                wz_host_sync::sleep_ms(REST_MS);
                let came = |heard: &Heard| heard.live.lock().clone();
                let none = peers.iter().all(|(.., heard)| came(heard).is_empty());
                assert!(none, "CONTROL: a frame came");
                let stopped = peers.each_ref().map(|(asks, ..)| *asks);
                model::scope(|scope| {
                    let reads = scope.spawn(|| {
                        wz_host_sync::sleep_ms(LATE_MS);
                        for asks in stopped {
                            streams.stop_reading(answers, asks, false);
                        }
                    });
                    zext_replay_publisher_drop(zext_replay_publisher_move(&mut cache));
                    reads.join();
                });
                wz_host_sync::sleep_ms(REST_MS);
                for (.., heard) in &peers {
                    assert_eq!(came(heard), [2, 3, 4], "holds {holds:?}");
                    assert!(heard.done.load(Ordering::SeqCst), "the get ends");
                }
                for subscriber in &mut subscribers {
                    z_undeclare_subscriber(z_subscriber_move(subscriber));
                }
                z_undeclare_publisher(z_publisher_move(&mut publisher));
                for (_, asking, _) in peers {
                    close(asking);
                }
                close(serving);
            }
        }

        /// A cache dropped while a peer reads nothing waits for it: the peer reads again a moment later,
        /// and has what was put for it, each frame once and in order, and the end of its get. Turned red by
        /// a drop that tries a link once and lets go of it.
        #[test]
        fn a_dropped_cache_waits_for_the_room_a_link_is_about_to_have() {
            search(scene::<1>);
        }

        /// The same with two links that have room again at once, each with an answer to go on with and
        /// frames owed behind it: a run of one asks for the other's. Turned red by a run that asks so while
        /// it has the room a frame is sent from, which a run of the other takes on the same thread.
        #[test]
        fn a_dropped_cache_goes_on_with_two_links_at_once() {
            search(scene::<2>);
        }

        /// Search `scene` under each value of the policy the build has.
        fn search(scene: impl Fn(&'static CStr) + Copy + Send + Sync + 'static) {
            for holds in [c"on", c"off"] {
                // SAFETY: a config of the test's, let go of here.
                let stated = unsafe {
                    let mut config: z_owned_config_t = std::mem::zeroed();
                    assert_eq!(z_config_default(&mut config), Z_OK);
                    let stated = state_holds(&mut config, holds);
                    wz_capi_pico::z_config_drop(z_config_move(&mut config));
                    stated
                };
                if stated {
                    // The drop's looks end at one deadline with the sessions' timers, so no walk of
                    // the schedules ends: they are drawn.
                    model::check_with(SAMPLED, move || scene(holds));
                }
            }
        }
    }
}
