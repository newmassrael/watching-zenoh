// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A replay subscriber dropped once a step ended its session, through the exported symbols as a C
//! program drives them: the session is driven by the program on a time base of its own, over a
//! transport the program supplies whose one dial is up and never answered, so the program's time
//! moved past the handshake's deadline ends the session at the next step.

#![cfg(feature = "link-tcp")]
#![cfg(all(
    feature = "replay-cache",
    feature = "e2e-receiver",
    feature = "app-transport",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread",
    feature = "config-policy",
    feature = "peer",
    feature = "time-base"
))]

use std::ffi::{c_char, c_void};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::time::Duration;

use wz_capi_pico::app_transport::{
    zext_config_set_transport, zext_link_kind_t, zext_link_result_t, zext_link_t,
    zext_owned_transport_t, zext_transport_drop, zext_transport_loan, zext_transport_move,
    zext_transport_new, zext_transport_storage_t, zext_transport_t, ZEXT_LINK_OK,
};
use wz_capi_pico::closures::{
    zext_closure_replay_sample, zext_closure_replay_sample_move,
    zext_owned_closure_replay_sample_t, zext_replay_sample_t as SampleEvent,
};
use wz_capi_pico::config_policy::zext_config_set_policy;
use wz_capi_pico::drive_mode::{zext_config_set_drive, ZEXT_DRIVE_APPLICATION};
use wz_capi_pico::e2e_receiver::{
    zext_e2e_receiver_move, zext_e2e_receiver_new, zext_e2e_receiver_options_default,
    zext_e2e_receiver_options_t, zext_owned_e2e_receiver_t,
};
use wz_capi_pico::replay_subscriber::*;
use wz_capi_pico::result::{Z_ERR_CONFIG_INVALID_VALUE, Z_ERR_SESSION_CLOSED};
use wz_capi_pico::session_step::{zext_session_step, zext_session_step_report_t};
use wz_capi_pico::time_base::{
    zext_config_set_time_base, zext_owned_time_base_t, zext_time_base_advanced,
    zext_time_base_drop, zext_time_base_loan, zext_time_base_move, zext_time_base_new,
    zext_time_base_t,
};
use wz_capi_pico::{
    z_close, z_config_default, z_config_loan_mut, z_config_move, z_open, z_open_options_default,
    z_open_options_t, z_owned_config_t, z_owned_session_t, z_session_drop, z_session_loan,
    z_session_loan_mut, z_session_move, z_view_keyexpr_from_str, z_view_keyexpr_loan,
    z_view_keyexpr_t, zp_config_insert, Z_CONFIG_CONNECT_KEY, Z_OK,
};

/// Far past the deadline of the dial's handshake, and of the lease a link would hold.
const FAR_PAST_THE_DEADLINES_NS: u64 = 24_940 * 1_000_000;

/// The profile the subscriber's judge reads: a 32-bit CRC, a counter and a length; synthetic.
const PROFILE: &core::ffi::CStr = cr#"{
  "name": "replay-lease",
  "fields": [
    {"name": "crc", "bytes": 4},
    {"name": "counter", "bytes": 2},
    {"name": "length", "bytes": 2}
  ],
  "crc": {"field": "crc", "width": 32, "poly": "0x1EDC6F41", "init": "0xFFFFFFFF",
          "refin": true, "refout": true, "xorout": "0xFFFFFFFF",
          "cover": ["counter", "length", "@payload"]},
  "length": {"field": "length", "counts": "frame"},
  "counter": {"field": "counter", "max_gap": 3, "timeout_ms": 60000}
}"#;

/// The program's time, which the session's time base reads.
unsafe extern "C" fn now_ns(context: *mut c_void) -> u64 {
    // SAFETY: the test's time, which outlives the session and the subscriber.
    unsafe { &*context.cast_const().cast::<AtomicU64>() }.load(Ordering::SeqCst)
}

/// The program's transport: every link it is asked to open is up at once.
unsafe extern "C" fn opened(
    _context: *mut c_void,
    _link: zext_link_t,
    _kind: zext_link_kind_t,
    _locator: *const c_char,
) -> zext_link_result_t {
    ZEXT_LINK_OK
}

/// The program's transport takes every byte the session sends, and no peer ever answers them.
unsafe extern "C" fn sent(
    _context: *mut c_void,
    _link: zext_link_t,
    _data: *const u8,
    len: usize,
    written: *mut usize,
) -> zext_link_result_t {
    // SAFETY: the session's out-parameter for the call.
    unsafe { *written = len };
    ZEXT_LINK_OK
}

/// The program's transport has nothing of a link to let go of.
unsafe extern "C" fn closed(_context: *mut c_void, _link: zext_link_t) {}

/// A replay subscriber made on a session driven by the program on a time base of its own, whose
/// open only began its dial, read, and dropped once the program's time moved on far past the
/// handshake's deadline and a step ended the session (its one endpoint never answered): the
/// drop returns, having run the program's `drop(context)` once. The CONTROLS are a step before
/// the end, with no link up, and the step's answer after it, the session closed. The drop is the
/// program's, on the drive thread; a watchdog ends the run should it wait for good. Turned red by
/// an undeclare of the subscriber's declaration watch that reaches only a live session
/// (`Session::undeclare_decl_watch` reading `live`), which leaves the watch's callback to the
/// close the program has not made: the drop waits for it for good, and the watchdog aborts.
#[test]
fn a_subscriber_dropped_after_a_step_ended_its_session_returns() {
    let _program = crate::programs::admit();
    static DROPS: AtomicUsize = AtomicUsize::new(0);
    unsafe extern "C" fn on_sample(_: *const SampleEvent, _: *mut c_void) {}
    unsafe extern "C" fn on_drop(_: *mut c_void) {
        DROPS.fetch_add(1, Ordering::SeqCst);
    }

    let time = Box::new(AtomicU64::new(1_000_000_000));
    let time_context = core::ptr::from_ref(&*time).cast_mut().cast::<c_void>();
    // SAFETY: each call is handed what the C API asks of it, as a C program hands it; the time
    // outlives the time base, the session and the subscriber.
    unsafe {
        let mut time_base: zext_owned_time_base_t = core::mem::zeroed();
        let calls = zext_time_base_t {
            struct_size: core::mem::size_of::<zext_time_base_t>(),
            context: time_context,
            now_ns: Some(now_ns),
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

        let mut transport: zext_owned_transport_t = core::mem::zeroed();
        let links = zext_transport_t {
            struct_size: core::mem::size_of::<zext_transport_t>(),
            context: core::ptr::null_mut(),
            open: Some(opened),
            send: Some(sent),
            close: Some(closed),
            drained: None,
            drop: None,
            datagram_facts: 0,
            reserved: 0,
        };
        assert_eq!(
            zext_transport_new(
                &mut transport,
                Box::leak(Box::new(zext_transport_storage_t::new())),
                &links
            ),
            Z_OK
        );

        let mut config: z_owned_config_t = core::mem::zeroed();
        assert_eq!(z_config_default(&mut config), Z_OK);
        let loaned = z_config_loan_mut(&mut config);
        assert_eq!(
            zp_config_insert(loaned, Z_CONFIG_CONNECT_KEY, c"tcp/192.0.2.1:7447".as_ptr()),
            Z_OK
        );
        assert_eq!(
            zext_config_set_transport(loaned, zext_transport_loan(&transport)),
            Z_OK
        );
        assert_eq!(zext_config_set_drive(loaned, ZEXT_DRIVE_APPLICATION), Z_OK);
        assert_eq!(
            zext_config_set_time_base(loaned, zext_time_base_loan(&time_base)),
            Z_OK
        );
        for (policy, value) in [
            (c"targeted-query", c"on"),
            (c"replay-reply-shape", c"frame-per-sample"),
            (c"replay-live-before-answer", c"hold-back"),
        ] {
            let stated = zext_config_set_policy(loaned, policy.as_ptr(), value.as_ptr());
            assert!(
                stated == Z_OK || stated == Z_ERR_CONFIG_INVALID_VALUE,
                "{policy:?}: {stated}"
            );
        }
        let mut options: z_open_options_t = core::mem::zeroed();
        z_open_options_default(&mut options);
        options.auto_start_read_task = false;
        let mut owned: z_owned_session_t = core::mem::zeroed();
        assert_eq!(
            z_open(&mut owned, z_config_move(&mut config), &options),
            Z_OK
        );
        let session = z_session_loan(&owned);

        let mut report = zext_session_step_report_t::default();
        assert_eq!(zext_session_step(session, 0, &mut report), Z_OK);
        assert_eq!(
            report.faces_up, 0,
            "CONTROL: the open only began the dial, which nobody answers"
        );

        // SAFETY: a slot is plain words the subscriber writes before it reads them.
        let mut slots: [zext_replay_publisher_slot_t; 2] = core::mem::zeroed();
        let mut held = [0u8; 2 * (4 + 16)];
        let mut subscriber_options: zext_replay_subscriber_options_t = core::mem::zeroed();
        subscriber_options.struct_size = core::mem::size_of::<zext_replay_subscriber_options_t>();
        zext_replay_subscriber_options_default(&mut subscriber_options);
        subscriber_options.slots = slots.as_mut_ptr();
        subscriber_options.slot_count = slots.len();
        subscriber_options.held = held.as_mut_ptr();
        subscriber_options.held_len = held.len();
        subscriber_options.held_cell = 16;
        subscriber_options.depth = 4;
        subscriber_options.progress_ms = 100;
        subscriber_options.round_ms = 1000;
        subscriber_options.time_base = zext_time_base_loan(&time_base).cast();
        let mut receiver_options: zext_e2e_receiver_options_t = core::mem::zeroed();
        receiver_options.struct_size = core::mem::size_of::<zext_e2e_receiver_options_t>();
        zext_e2e_receiver_options_default(&mut receiver_options);
        receiver_options.streams = 1;
        let mut receiver: zext_owned_e2e_receiver_t = core::mem::zeroed();
        assert_eq!(
            zext_e2e_receiver_new(
                &mut receiver,
                PROFILE.as_ptr(),
                core::ptr::null(),
                &receiver_options,
                core::ptr::null_mut(),
            ),
            Z_OK
        );
        let mut key: z_view_keyexpr_t = core::mem::zeroed();
        assert_eq!(
            z_view_keyexpr_from_str(&mut key, c"demo/replay/lease".as_ptr()),
            Z_OK
        );
        let mut callback = zext_owned_closure_replay_sample_t {
            context: core::ptr::null_mut(),
            call: None,
            drop: None,
        };
        assert_eq!(
            zext_closure_replay_sample(
                &mut callback,
                Some(on_sample),
                Some(on_drop),
                core::ptr::null_mut(),
            ),
            Z_OK
        );
        let mut this: zext_owned_replay_subscriber_t = core::mem::zeroed();
        assert_eq!(
            zext_replay_subscriber_new(
                &mut this,
                session,
                z_view_keyexpr_loan(&key),
                c"/ask".as_ptr(),
                zext_e2e_receiver_move(&mut receiver),
                zext_closure_replay_sample_move(&mut callback),
                &subscriber_options,
            ),
            Z_OK
        );
        assert_eq!(
            zext_replay_subscriber_poll(zext_replay_subscriber_loan(&this)),
            Z_OK
        );
        assert_eq!(DROPS.load(Ordering::SeqCst), 0, "CONTROL: made and read");

        time.fetch_add(FAR_PAST_THE_DEADLINES_NS, Ordering::SeqCst);
        assert_eq!(
            zext_time_base_advanced(zext_time_base_loan(&time_base)),
            Z_OK
        );
        assert_eq!(
            zext_session_step(session, 0, &mut report),
            Z_ERR_SESSION_CLOSED,
            "CONTROL: the step past the handshake's deadline ended the session"
        );

        let (dropped, waited) = channel::<()>();
        let watchdog = std::thread::spawn(move || {
            if let Err(RecvTimeoutError::Timeout) = waited.recv_timeout(Duration::from_secs(60)) {
                eprintln!("the replay subscriber's drop waited for good on an ended session");
                std::process::abort();
            }
        });
        zext_replay_subscriber_drop(zext_replay_subscriber_move(&mut this));
        dropped.send(()).expect("the watchdog waits");
        watchdog.join().expect("the watchdog");
        assert_eq!(
            DROPS.load(Ordering::SeqCst),
            1,
            "the drop ran the program's drop(context) once"
        );
        assert_eq!(
            zext_replay_subscriber_get_phase(zext_replay_subscriber_loan(&this)),
            ZEXT_REPLAY_NO_SUBSCRIBER,
            "the drop left the gravestone"
        );

        let _ = z_close(z_session_loan_mut(&mut owned), core::ptr::null());
        z_session_drop(z_session_move(&mut owned));
        zext_transport_drop(zext_transport_move(&mut transport));
        zext_time_base_drop(zext_time_base_move(&mut time_base));
    }
    drop(time);
}
