// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A listener whose port the system chooses, and the endpoint a dialler is given once that listener
//! has bound.
//!
//! A number chosen before the listener binds it can be bound by anything else on the host in
//! between, and the open of the listener then fails with `Z_ENETWORK` for a reason that is not the
//! code under test. A listener stated with port 0 holds its port from the moment it has one, the
//! session lists where it bound (`wz_capi_c::session::info_locators`), and that locator is what
//! the dialler is told: no number exists before the bind.

use wz_capi_c::abi::z_owned_session_t;
use wz_capi_c::session::{info_locators, z_session_loan};

/// `listen/endpoints` for one tcp listener on the loopback, on a port the system chooses.
pub(crate) const LOOPBACK_ANY_PORT: &str = r#"["tcp/127.0.0.1:0"]"#;

/// `connect/endpoints` naming the one tcp listener of `listener`, at the port it was given.
///
/// # Safety
/// `listener` must be a session `z_open` made, not yet dropped.
pub(crate) unsafe fn dial_endpoints(listener: &z_owned_session_t) -> String {
    // SAFETY: the caller's contract.
    let locators = unsafe { info_locators(z_session_loan(listener)) }
        .expect("the listener is a session the open made");
    let tcp: Vec<&String> = locators
        .iter()
        .filter(|locator| locator.starts_with("tcp/"))
        .collect();
    assert_eq!(
        tcp.len(),
        1,
        "one tcp listener, listed at the port it was given: {locators:?}"
    );
    format!(r#"["{}"]"#, tcp[0])
}
