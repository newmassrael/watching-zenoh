// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! A listening session's subscribers hear the puts of a peer that dials it, through the exported
//! `z_*` symbols, between two sessions of the simulated world (`crate::world`) over streams of
//! the program's transport (`crate::streams`): the listener declares its subscriber, and only
//! then is it dialled, as a node that declares, listens and waits for its peers is. The other
//! files of this target hear on the dialling side or declare after the peer is up. Every wait is
//! a count of turns, so the outcome is the same on every host.

// The two sessions are driven by the program on its own time over the program's transport.
#![cfg(all(
    feature = "peer",
    feature = "advanced",
    feature = "query",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive"
))]

use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};

use wz_capi_pico::{
    z_bytes_copy_from_str, z_closure_sample, z_config_default, z_config_loan_mut,
    z_declare_subscriber, z_loaned_sample_t, z_owned_config_t, z_owned_subscriber_t, z_put,
    z_session_loan, z_undeclare_subscriber, z_view_keyexpr_from_str, z_view_keyexpr_loan,
    z_view_keyexpr_t, zp_config_insert, Z_CONFIG_MODE_KEY, Z_OK,
};

use crate::streams::Streams;
use crate::world::World;

/// How many samples the listener's subscriber was handed.
unsafe extern "C" fn on_sample(_sample: *const z_loaned_sample_t, ctx: *mut c_void) {
    (*(ctx as *const AtomicUsize)).fetch_add(1, Ordering::SeqCst);
}

/// The context is the test's, which outlives the subscriber.
unsafe extern "C" fn on_drop(_ctx: *mut c_void) {}

/// A config at its defaults.
unsafe fn config() -> z_owned_config_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    cfg
}

/// A session that listens, declares a subscriber on `demo/rx/*` and only then is dialled by a
/// peer of `mode` hears the dialler's puts on `demo/rx/one`, put every 20 ms of the program's
/// time until one is heard.
#[cfg(feature = "link-tcp")]
fn the_listener_hears_a_dialler_of(mode: &std::ffi::CStr) {
    let world = World::new();
    let streams = Streams::new();
    let heard = AtomicUsize::new(0);
    // SAFETY: fresh configs, sessions and a subscriber of this frame, all released before it
    // returns; the subscriber's context is `heard`, which outlives it.
    unsafe {
        let listener = streams.open_listening(&world, &mut config());
        let mut closure = std::mem::zeroed();
        let ctx = core::ptr::from_ref(&heard).cast_mut().cast::<c_void>();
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
                z_session_loan(&*listener),
                &mut subscriber,
                z_view_keyexpr_loan(&ke),
                wz_capi_pico::z_closure_sample_move(&mut closure),
                std::ptr::null(),
            ),
            Z_OK
        );

        let mut cfg = config();
        assert_eq!(
            zp_config_insert(
                z_config_loan_mut(&mut cfg),
                Z_CONFIG_MODE_KEY,
                mode.as_ptr()
            ),
            Z_OK
        );
        let dialler = streams.open_dialling(&world, &mut cfg);
        let mut one: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(
            z_view_keyexpr_from_str(&mut one, c"demo/rx/one".as_ptr()),
            Z_OK
        );
        world.every_until(
            "the listener hears the dialler",
            20,
            || {
                let mut payload = std::mem::zeroed();
                assert_eq!(z_bytes_copy_from_str(&mut payload, c"x".as_ptr()), Z_OK);
                let _ = z_put(
                    z_session_loan(&*dialler),
                    z_view_keyexpr_loan(&one),
                    wz_capi_pico::z_bytes_move(&mut payload),
                    std::ptr::null(),
                );
            },
            || heard.load(Ordering::SeqCst) > 0,
        );

        world.close(dialler);
        z_undeclare_subscriber(wz_capi_pico::z_subscriber_move(&mut subscriber));
        world.close(listener);
    }
}

/// A dialler in peer mode, the mode a peer of a deployment dials in.
#[test]
#[cfg(feature = "link-tcp")]
fn a_listener_hears_the_puts_of_a_peer_that_dials_it() {
    let _program = crate::programs::admit();
    the_listener_hears_a_dialler_of(c"peer");
}

/// A dialler in client mode, pico's default.
#[test]
#[cfg(feature = "link-tcp")]
fn a_listener_hears_the_puts_of_a_client_that_dials_it() {
    let _program = crate::programs::admit();
    the_listener_hears_a_dialler_of(c"client");
}
