// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The share of the rows a session keeps for history caches (`zext_session_set_history_queryables`),
//! driven through the exported symbol as a C program drives it: a share within the rows the
//! build's `MAX_HISTORY_QUERYABLES` keeps is taken, one past them refused, a NULL session refused
//! and a closed one answered as closed.
//!
//! The session listens in the simulated world (`crate::world`) over streams of the program's
//! transport (`crate::streams`): the share is the subject, and no socket of the host is opened.

#![cfg(all(
    feature = "queryable",
    feature = "peer",
    feature = "app-transport",
    feature = "link-tcp",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread"
))]

use wz_capi_pico::history_queryables::zext_session_set_history_queryables;
use wz_capi_pico::result::{Z_EINVAL, Z_ERR_NULL, Z_ERR_SESSION_CLOSED};
use wz_capi_pico::{z_config_default, z_owned_config_t, z_session_loan, Z_OK};
use wz_session_core::caps::MAX_HISTORY_QUERYABLES;

use crate::streams::Streams;
use crate::world::World;

#[test]
fn a_share_is_stated_within_the_rows_kept_for_caches() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();
    // SAFETY: each call is handed what the C API asks of it, as a C program hands it.
    unsafe {
        let mut cfg: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut cfg), Z_OK);
        streams.carry(&mut cfg);
        let mut session = streams.open_listening(&world, &mut cfg);
        let loaned = z_session_loan(&*session);

        assert_eq!(
            zext_session_set_history_queryables(std::ptr::null(), 0),
            Z_ERR_NULL
        );
        assert_eq!(
            zext_session_set_history_queryables(loaned, MAX_HISTORY_QUERYABLES.saturating_add(1)),
            Z_EINVAL,
            "a share past the rows kept"
        );
        assert_eq!(
            zext_session_set_history_queryables(loaned, MAX_HISTORY_QUERYABLES),
            Z_OK
        );
        assert_eq!(zext_session_set_history_queryables(loaned, 0), Z_OK);

        assert_eq!(world.close_keeping(&mut session), Z_OK);
        assert_eq!(
            zext_session_set_history_queryables(loaned, 0),
            Z_ERR_SESSION_CLOSED
        );
        World::release(session);
    }
}
