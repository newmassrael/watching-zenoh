// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! A build without the `peer` feature is the client's, and says so at `z_open`: a config that
//! asks for a listener, or for `mode=peer`, is refused with `Z_EINVAL` before any thread or
//! socket exists, and is not run as the client it was not asked to be.
//!
//! The file compiles to nothing in a build that has `peer`: there the same configs open, and
//! `listen_and_connect` and `listener_multipeer` read what they do.
#![cfg(feature = "link-tcp")]
#![cfg(not(feature = "peer"))]

use std::ffi::CString;

use wz_capi_pico::{
    z_config_default, z_config_loan_mut, z_config_move, z_open, z_owned_config_t,
    z_owned_session_t, zp_config_insert, Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY,
    Z_CONFIG_MODE_KEY, Z_EINVAL, Z_OK,
};

/// `z_open` over a config with the given `(key, value)` entries; the code it returned.
unsafe fn open_code(entries: &[(u8, &str)]) -> i8 {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    for (key, value) in entries {
        let value = CString::new(*value).unwrap();
        assert_eq!(
            zp_config_insert(z_config_loan_mut(&mut cfg), *key, value.as_ptr()),
            Z_OK
        );
    }
    let mut session: z_owned_session_t = std::mem::zeroed();
    z_open(&mut session, z_config_move(&mut cfg), std::ptr::null())
}

#[test]
fn a_listen_endpoint_is_refused() {
    let _program = crate::programs::admit();
    let code = unsafe { open_code(&[(Z_CONFIG_LISTEN_KEY, "tcp/127.0.0.1:0")]) };
    assert_eq!(code, Z_EINVAL);
}

#[test]
fn a_listen_beside_a_connect_is_refused() {
    let _program = crate::programs::admit();
    let code = unsafe {
        open_code(&[
            (Z_CONFIG_LISTEN_KEY, "tcp/127.0.0.1:0"),
            (Z_CONFIG_CONNECT_KEY, "tcp/127.0.0.1:1"),
        ])
    };
    assert_eq!(code, Z_EINVAL);
}

#[test]
fn the_peer_mode_is_refused() {
    let _program = crate::programs::admit();
    let code = unsafe {
        open_code(&[
            (Z_CONFIG_MODE_KEY, "peer"),
            (Z_CONFIG_CONNECT_KEY, "tcp/127.0.0.1:1"),
        ])
    };
    assert_eq!(code, Z_EINVAL);
}

/// The refusal is the role's and not the endpoint's: a client that is asked to dial a locator
/// nothing listens on reaches the dial, and its open is not refused: a session its program drives
/// only begins the dial, and answers `Z_OK` with no link up. The dial is one of the simulated
/// world's streams. Turned red by a client's dial refused as a listener is, before it is made.
#[cfg(all(
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive"
))]
#[test]
fn a_client_dial_is_not_refused_by_the_build() {
    use crate::streams::Streams;

    let _program = crate::programs::admit();
    let world = crate::world::World::new();
    let streams = Streams::new();
    let dialler = streams.next_session();
    // SAFETY: the config is this frame's own, which the open consumes.
    let opened = unsafe {
        let mut config: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut config), Z_OK);
        let endpoint = [(Z_CONFIG_CONNECT_KEY, Streams::LOCATOR)];
        streams.open_with(&world, &mut config, &endpoint)
    };
    let dials = streams.dials(dialler, Streams::LOCATOR);
    assert!(!dials.is_empty(), "the client dials");
    assert!(
        dials.iter().all(|dial| !dial.made),
        "CONTROL: nothing listens on the locator: {dials:?}"
    );
    assert_eq!(
        opened.as_ref().err(),
        None,
        "a client's dial is not refused by the build"
    );
}
