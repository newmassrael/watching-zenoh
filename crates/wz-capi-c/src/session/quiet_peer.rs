// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session that scouts for nobody and connects to nobody, for the tests of the doors that declare
//! on a session, on the engine the build runs its sessions on.

use std::ffi::CString;

use crate::abi::{z_moved_config_t, z_moved_session_t, z_owned_config_t, z_owned_session_t};
use crate::config::{z_config_default, z_config_loan_mut, zc_config_insert_json5};
use crate::result::Z_OK;
use crate::session::{
    session_handle, z_close, z_open, z_session_drop, z_session_loan, z_session_loan_mut,
};

/// Open a peer.
///
/// # Safety
/// None of the caller's: every handle it passes is a local of its own.
pub(crate) unsafe fn open() -> z_owned_session_t {
    open_as("peer")
}

/// Open a session of `mode`, listening on a loopback port of its own.
///
/// # Safety
/// As [`open`].
pub(crate) unsafe fn open_as(mode: &str) -> z_owned_session_t {
    open_stating(mode, &[])
}

/// Open a session of `mode`, listening on a loopback port of its own, whose configuration states
/// each of `entries` besides, a key and its JSON5 value.
///
/// # Safety
/// As [`open`].
pub(crate) unsafe fn open_stating(mode: &str, entries: &[(&str, &str)]) -> z_owned_session_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    let listen = format!(
        "[\"tcp/127.0.0.1:{}\"]",
        wz_runtime_tokio_test_support::free_port()
    );
    let stated = entries.iter().map(|&(key, value)| (key, value.to_owned()));
    for (key, value) in [
        ("scouting/multicast/enabled", "false".to_owned()),
        ("mode", format!("\"{mode}\"")),
        ("listen/endpoints", listen),
    ]
    .into_iter()
    .chain(stated)
    {
        let key = CString::new(key).unwrap();
        let value = CString::new(value).unwrap();
        assert_eq!(
            zc_config_insert_json5(z_config_loan_mut(&mut cfg), key.as_ptr(), value.as_ptr()),
            Z_OK,
            "{mode}"
        );
    }
    let mut session: z_owned_session_t = std::mem::zeroed();
    assert_eq!(
        z_open(
            &mut session,
            (&mut cfg as *mut z_owned_config_t).cast::<z_moved_config_t>(),
            std::ptr::null()
        ),
        Z_OK
    );
    session
}

/// The engine `session` holds, counted.
///
/// # Safety
/// `session` is one [`open`] answered, not let go of yet.
pub(crate) unsafe fn engine_of(session: &z_owned_session_t) -> crate::session::EngineHold {
    session_handle(z_session_loan(session))
        .expect("an open session")
        .engine()
}

/// Close `session`, whether or not it was closed already, and let it go.
///
/// # Safety
/// `session` is one [`open`] answered.
pub(crate) unsafe fn close(mut session: z_owned_session_t) {
    let _ = z_close(z_session_loan_mut(&mut session), std::ptr::null_mut());
    z_session_drop((&mut session as *mut z_owned_session_t).cast::<z_moved_session_t>());
}
