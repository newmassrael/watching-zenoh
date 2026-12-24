// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! The lease a session advertises is what its configuration document states, read at open: the
//! `PICO_LEASE_MS` of the document's `zext/limits`, carried in the OpenSyn of each link it dials.
//! zenoh-pico fixes the same number when it is built (`vendor/zenoh-pico/cmake/feature_config.cmake`
//! @ `set(Z_TRANSPORT_LEASE 10000 CACHE STRING`) and writes that into its OpenSyn
//! (`vendor/zenoh-pico/src/transport/unicast/transport.c` @ `_z_zint_t lease = Z_TRANSPORT_LEASE;`),
//! so a program that must advertise another lease than its library's build states it here.
//!
//! What is compared is the bytes a session of the simulated world hands its program's transport as
//! it dials (`crate::wire::dialled`) and not a number the session reports about itself.
#![cfg(all(feature = "link-tcp", feature = "config-document"))]
#![cfg(all(
    feature = "peer",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread"
))]

use std::ffi::CString;

use wz_capi_pico::config_policy::zext_config_apply_document;
use wz_capi_pico::result::Z_ERR_CONFIG_INVALID_VALUE;
use wz_capi_pico::{z_config_loan_mut, ZResult, Z_OK};
use wz_session_core::caps::PICO_LEASE_MS;
use wz_session_core::limits::SessionLimits;

use crate::wire::{dialled, open_lease_ms};

/// The document whose `zext/limits` states `lease` as the session's lease.
fn document(lease: usize) -> CString {
    CString::new(format!(
        r#"{{"zext": {{"limits": {{"PICO_LEASE_MS": {lease}}}}}}}"#
    ))
    .expect("a document with no NUL")
}

/// Whether the build lets a later stage state `lease` as the session's lease: a build that keeps
/// its defaults alone (`WZ_LIMIT_DOMAINS`) admits only its own value.
fn admits(lease: usize) -> bool {
    SessionLimits::defaults()
        .select_pico_lease_ms(lease)
        .is_ok()
}

/// The lease the OpenSyn of a session carries whose config is handed a document stating `lease`,
/// with what the document door answered it.
fn advertised(lease: usize) -> (ZResult, u64) {
    let text = document(lease);
    let mut door = None;
    let handshake = dialled(|config| {
        // SAFETY: a live config and a C string.
        let answer =
            unsafe { zext_config_apply_document(z_config_loan_mut(config), text.as_ptr()) };
        door = Some(answer);
    });
    let door = door.expect("the config was stated");
    (door, open_lease_ms(&handshake.open))
}

/// Turned red by an open that advertises its build's lease whatever the document states.
#[test]
fn the_open_syn_carries_the_lease_the_document_states() {
    let _program = crate::programs::admit();
    assert_eq!(
        open_lease_ms(&dialled(|_| {}).open),
        PICO_LEASE_MS as u64,
        "CONTROL: a session whose config states no lease advertises the build's"
    );
    // A whole number of seconds and one that is not, which an Open writes in milliseconds.
    for stated in [30_000usize, 2_500] {
        let want = if admits(stated) {
            (Z_OK, stated as u64)
        } else {
            (Z_ERR_CONFIG_INVALID_VALUE, PICO_LEASE_MS as u64)
        };
        assert_eq!(
            advertised(stated),
            want,
            "the door's answer to a lease of {stated} and the lease the OpenSyn carries"
        );
    }
}

/// The limit's range starts at one millisecond: a lease of none is no lease, and the config whose
/// document was refused opens as if it had been handed none. Turned red by a door that takes it.
#[test]
fn a_lease_outside_the_limits_range_is_refused_and_the_builds_advertised() {
    let _program = crate::programs::admit();
    assert_eq!(
        advertised(0),
        (Z_ERR_CONFIG_INVALID_VALUE, PICO_LEASE_MS as u64),
        "the door's answer to a lease of 0 and the lease the OpenSyn carries"
    );
}
