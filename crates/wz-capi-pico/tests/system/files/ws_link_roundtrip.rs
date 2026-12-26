// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The `ws/` link through the pico C ABI: a session listening on a `ws/` endpoint receives a
//! sample put by a session that dialled it.
//!
//! zenoh-pico builds this link under `Z_FEATURE_LINK_WS` (default 0), and this crate's twin is
//! `transport-link-ws`, off by default: WebSocket links over the host's TCP beside its sockets. A
//! build without it fails the open of a `ws/` endpoint (`ws_link_refused`).
//!
//! RED reproduction: open the session over its sockets' links alone (drop `coop_host::with_ws` from
//! `session_links` in `src/session.rs`), and the listener's `z_open` fails, its `ws/` locator
//! refused as `Unsupported`.

use wz_host_test_support::kept_port::KeptPort;

use crate::links::session::a_sample_crosses;

#[test]
fn a_sample_crosses_a_ws_link_between_two_pico_sessions() {
    let _program = crate::programs::admit();
    let port = KeptPort::take();
    let endpoint = format!("ws/127.0.0.1:{}", port.port());
    a_sample_crosses(&endpoint, &endpoint);
}
