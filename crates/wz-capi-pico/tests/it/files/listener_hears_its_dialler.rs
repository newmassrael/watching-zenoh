// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! A listening session's subscribers hear the puts of a peer that dials it, through the exported
//! `z_*` symbols over loopback TCP: the listener declares its subscriber, and only then is it
//! dialled, as a node that declares, listens and waits for its peers is. The other files of this
//! target hear on the dialling side or declare after the peer is up.

#![cfg(all(feature = "peer", feature = "advanced", feature = "query"))]

use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

use wz_capi_pico::{
    z_bytes_copy_from_str, z_close, z_closure_sample, z_config_default, z_config_loan_mut,
    z_config_move, z_declare_subscriber, z_loaned_sample_t, z_open, z_owned_config_t,
    z_owned_session_t, z_owned_subscriber_t, z_put, z_session_drop, z_session_loan,
    z_session_loan_mut, z_session_move, z_undeclare_subscriber, z_view_keyexpr_from_str,
    z_view_keyexpr_loan, z_view_keyexpr_t, zp_config_insert, Z_CONFIG_CONNECT_KEY,
    Z_CONFIG_LISTEN_KEY, Z_CONFIG_MODE_KEY, Z_OK,
};
use wz_runtime_tokio_test_support::free_port;

/// How many samples the listener's subscriber was handed.
unsafe extern "C" fn on_sample(_sample: *const z_loaned_sample_t, ctx: *mut c_void) {
    (*(ctx as *const AtomicUsize)).fetch_add(1, Ordering::SeqCst);
}

/// The context is the test's, which outlives the subscriber.
unsafe extern "C" fn on_drop(_ctx: *mut c_void) {}

/// Whether a session that listens on loopback, declares a subscriber on `demo/rx/*` and only
/// then is dialled by a peer of `mode` hears the dialler's puts on `demo/rx/one`.
fn the_listener_hears_a_dialler_of(mode: &std::ffi::CStr) -> bool {
    let port = free_port();
    let at = std::ffi::CString::new(format!("tcp/127.0.0.1:{port}")).unwrap();
    let heard = Arc::new(AtomicUsize::new(0));
    let (ready_tx, ready_rx) = mpsc::channel::<()>();
    let (done_tx, done_rx) = mpsc::channel::<()>();
    let listen = at.clone();
    let counted = Arc::clone(&heard);
    let listener = std::thread::spawn(move || unsafe {
        let mut cfg: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut cfg), Z_OK);
        assert_eq!(
            zp_config_insert(
                z_config_loan_mut(&mut cfg),
                Z_CONFIG_LISTEN_KEY,
                listen.as_ptr()
            ),
            Z_OK
        );
        let mut session: z_owned_session_t = std::mem::zeroed();
        assert_eq!(
            z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()),
            Z_OK,
            "the listener opens"
        );
        let mut closure = std::mem::zeroed();
        let ctx = Arc::as_ptr(&counted) as *mut c_void;
        assert_eq!(
            z_closure_sample(&mut closure, Some(on_sample), Some(on_drop), ctx),
            Z_OK
        );
        let mut ke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(
            z_view_keyexpr_from_str(&mut ke, c"demo/rx/*".as_ptr()),
            Z_OK
        );
        let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
        assert_eq!(
            z_declare_subscriber(
                z_session_loan(&session),
                &mut subscriber,
                z_view_keyexpr_loan(&ke),
                wz_capi_pico::z_closure_sample_move(&mut closure),
                std::ptr::null(),
            ),
            Z_OK
        );
        let _ = ready_tx.send(());
        let _ = done_rx.recv_timeout(Duration::from_secs(20));
        z_undeclare_subscriber(wz_capi_pico::z_subscriber_move(&mut subscriber));
        z_close(z_session_loan_mut(&mut session), std::ptr::null());
        z_session_drop(z_session_move(&mut session));
    });
    ready_rx
        .recv()
        .expect("the listener declared its subscriber");
    let mut session: z_owned_session_t = unsafe { std::mem::zeroed() };
    let mut opened = false;
    for _ in 0..250 {
        unsafe {
            let mut cfg: z_owned_config_t = std::mem::zeroed();
            assert_eq!(z_config_default(&mut cfg), Z_OK);
            assert_eq!(
                zp_config_insert(
                    z_config_loan_mut(&mut cfg),
                    Z_CONFIG_MODE_KEY,
                    mode.as_ptr()
                ),
                Z_OK
            );
            assert_eq!(
                zp_config_insert(
                    z_config_loan_mut(&mut cfg),
                    Z_CONFIG_CONNECT_KEY,
                    at.as_ptr()
                ),
                Z_OK
            );
            if z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()) == Z_OK {
                opened = true;
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(opened, "the dialler opens");
    let mut ke: z_view_keyexpr_t = unsafe { std::mem::zeroed() };
    assert_eq!(
        unsafe { z_view_keyexpr_from_str(&mut ke, c"demo/rx/one".as_ptr()) },
        Z_OK
    );
    // Puts every 20 ms, as a peer that sends periodically does, until one is heard or 5 s pass.
    for _ in 0..250 {
        if heard.load(Ordering::SeqCst) > 0 {
            break;
        }
        unsafe {
            let mut payload = std::mem::zeroed();
            assert_eq!(z_bytes_copy_from_str(&mut payload, c"x".as_ptr()), Z_OK);
            let _ = z_put(
                z_session_loan(&session),
                z_view_keyexpr_loan(&ke),
                wz_capi_pico::z_bytes_move(&mut payload),
                std::ptr::null(),
            );
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let got = heard.load(Ordering::SeqCst) > 0;
    unsafe {
        z_close(z_session_loan_mut(&mut session), std::ptr::null());
        z_session_drop(z_session_move(&mut session));
    }
    let _ = done_tx.send(());
    listener.join().expect("the listener ends");
    got
}

/// A dialler in peer mode, the mode a peer of a deployment dials in.
#[test]
fn a_listener_hears_the_puts_of_a_peer_that_dials_it() {
    let _program = crate::programs::admit();
    assert!(the_listener_hears_a_dialler_of(c"peer"));
}

/// A dialler in client mode, pico's default.
#[test]
fn a_listener_hears_the_puts_of_a_client_that_dials_it() {
    let _program = crate::programs::admit();
    assert!(the_listener_hears_a_dialler_of(c"client"));
}
