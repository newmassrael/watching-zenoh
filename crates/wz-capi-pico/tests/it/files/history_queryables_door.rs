// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The share of the rows a session keeps for history caches (`zext_session_set_history_queryables`),
//! driven through the exported symbol as a C program drives it: a share within the rows the
//! build's `MAX_HISTORY_QUERYABLES` keeps is taken, one past them refused, a NULL session refused
//! and a closed one answered as closed; the tokio engine, which keeps no row for caches, answers
//! that it cannot.

#![cfg(all(feature = "queryable", feature = "peer"))]

use wz_capi_pico::history_queryables::zext_session_set_history_queryables;
use wz_capi_pico::result::{ZEXT_ERR_UNSUPPORTED, Z_EINVAL, Z_ERR_NULL, Z_ERR_SESSION_CLOSED};
use wz_capi_pico::{
    z_close, z_config_default, z_config_loan_mut, z_config_move, z_open, z_owned_config_t,
    z_owned_session_t, z_session_drop, z_session_loan, z_session_loan_mut, z_session_move,
    zp_config_insert, Z_CONFIG_LISTEN_KEY, Z_OK,
};
use wz_runtime_tokio_test_support::free_port;
use wz_session_core::caps::MAX_HISTORY_QUERYABLES;

#[test]
fn a_share_is_stated_within_the_rows_kept_for_caches() {
    let _program = crate::programs::admit();
    let locator = std::ffi::CString::new(format!("tcp/127.0.0.1:{}", free_port())).unwrap();
    let tokio = cfg!(feature = "engine-tokio");
    // SAFETY: each call is handed what the C API asks of it, as a C program hands it.
    unsafe {
        let mut cfg: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut cfg), Z_OK);
        assert_eq!(
            zp_config_insert(
                z_config_loan_mut(&mut cfg),
                Z_CONFIG_LISTEN_KEY,
                locator.as_ptr()
            ),
            Z_OK
        );
        let mut session: z_owned_session_t = std::mem::zeroed();
        assert_eq!(
            z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()),
            Z_OK
        );
        let loaned = z_session_loan(&session);

        assert_eq!(
            zext_session_set_history_queryables(std::ptr::null(), 0),
            Z_ERR_NULL
        );
        if tokio {
            assert_eq!(
                zext_session_set_history_queryables(loaned, 0),
                ZEXT_ERR_UNSUPPORTED
            );
        } else {
            assert_eq!(
                zext_session_set_history_queryables(
                    loaned,
                    MAX_HISTORY_QUERYABLES.saturating_add(1)
                ),
                Z_EINVAL,
                "a share past the rows kept"
            );
            assert_eq!(
                zext_session_set_history_queryables(loaned, MAX_HISTORY_QUERYABLES),
                Z_OK
            );
            assert_eq!(zext_session_set_history_queryables(loaned, 0), Z_OK);
        }

        z_close(z_session_loan_mut(&mut session), std::ptr::null());
        let closed = if tokio {
            ZEXT_ERR_UNSUPPORTED
        } else {
            Z_ERR_SESSION_CLOSED
        };
        assert_eq!(zext_session_set_history_queryables(loaned, 0), closed);
        z_session_drop(z_session_move(&mut session));
    }
}
