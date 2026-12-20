// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#![cfg(all(feature = "peer", feature = "link-udp", not(feature = "udp-listen")))]

//! A unicast `udp/` endpoint to listen on in a cooperative library built without wz's udp
//! listener (`udp-listen`), on the host's links: zenoh-pico's listen has no unicast UDP link, so
//! past its reading its last arm answers it `_Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN`
//! (`vendor/zenoh-pico/src/link/link.c` @ `z_result_t _z_listen_link(`), and its open, told to
//! fail on a listener it cannot open, returns that code
//! (`vendor/zenoh-pico/src/net/session.c` @ `if (listen_exit_on_failure) {`). Told to go on,
//! it passes the listener over, and with nothing to dial opens no transport
//! (`vendor/zenoh-pico/src/net/session.c` @
//! `_Z_ERROR("Failed to establish primary transport via listen or connect locators");`).
//!
//! RED reproduction: judge a `udp/` listen as listened on in every build (`listens_on_udp` in
//! `src/session.rs` answering `true`), and the open hands it to the host's links, which refuse
//! it as a link they could not open, `_Z_ERR_TRANSPORT_OPEN_FAILED` where the open was told to
//! fail on it.

use std::ffi::CStr;

use wz_capi_pico::result::Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN;
use wz_capi_pico::{
    z_config_default, z_config_loan_mut, z_config_move, z_open, z_owned_config_t,
    z_owned_session_t, zp_config_insert, Z_CONFIG_LISTEN_KEY, Z_OK,
};

/// What `z_open` answered for a config that states `entries` and nothing else.
fn open_code(entries: &[(u8, &CStr)]) -> i8 {
    // SAFETY: a fresh config, moved into the open, and a session the failed open left unopened.
    unsafe {
        let mut cfg: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut cfg), Z_OK);
        for (key, value) in entries {
            assert_eq!(
                zp_config_insert(z_config_loan_mut(&mut cfg), *key, value.as_ptr()),
                Z_OK
            );
        }
        let mut session: z_owned_session_t = std::mem::zeroed();
        z_open(&mut session, z_config_move(&mut cfg), std::ptr::null())
    }
}

/// The listen is refused as a locator the build has no link for, of either family, where the open
/// is told to fail on a listener it cannot open, its default. Turned red by a `udp/` listen handed
/// to the host's links, or by one passed over there.
#[test]
fn a_udp_endpoint_to_listen_on_is_refused_as_pico_refuses_it() {
    let _program = crate::programs::admit();
    for endpoint in [c"udp/127.0.0.1:7447", c"udp/[::1]:7447"] {
        assert_eq!(
            open_code(&[(Z_CONFIG_LISTEN_KEY, endpoint)]),
            Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN,
            "a listen on {endpoint:?} in a build without the udp listener"
        );
    }
}

/// An open told to go on past a listener it cannot open passes the same listen over and, with
/// nothing to dial, opens no transport, as pico's does. Turned red by a refusal of the listen that
/// ignores what the open was told, or by a listen handed to the host's links all the same.
#[cfg(feature = "unstable-api")]
#[test]
fn an_open_told_to_go_on_passes_a_udp_listen_over() {
    use wz_capi_pico::result::Z_ERR_TRANSPORT_OPEN_FAILED;
    use wz_capi_pico::Z_CONFIG_LISTEN_EXIT_ON_FAILURE_KEY;

    let _program = crate::programs::admit();
    assert_eq!(
        open_code(&[
            (Z_CONFIG_LISTEN_KEY, c"udp/127.0.0.1:7447"),
            (Z_CONFIG_LISTEN_EXIT_ON_FAILURE_KEY, c"false"),
        ]),
        Z_ERR_TRANSPORT_OPEN_FAILED
    );
}
