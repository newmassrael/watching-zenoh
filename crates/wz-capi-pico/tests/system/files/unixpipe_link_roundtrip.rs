// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The `unixpipe/` link through the pico C ABI: a session listening on a base path receives a
//! sample put by a session that dialled the same path, over the pair of named FIFOs the dial
//! reserved and the listener confirmed.
//!
//! zenoh-pico has no such link; this crate carries zenoh's under `transport-link-unixpipe`, off
//! by default: the host's named FIFOs beside its sockets. A build without it refuses the scheme
//! (`unixpipe_link_refused`).
//!
//! The base path is short on purpose: the cooperative engine holds a base path in a row of
//! `MAX_LOCATOR_LEN` bytes less `unixpipe/` and the longest suffix of an end's FIFO, so a path
//! under a long temporary directory would be refused before anything is opened.
//!
//! RED reproduction: open the session over its sockets' links alone (drop
//! `coop_host::with_unixpipe` from `session_links` in `src/session.rs`), and the listener's
//! `z_open` fails, its `unixpipe/` locator refused as `Unsupported`.

use crate::links::session::a_sample_crosses;

#[test]
fn a_sample_crosses_a_unixpipe_link_between_two_pico_sessions() {
    let _program = crate::programs::admit();
    let endpoint = format!("unixpipe//tmp/wzpr{}", std::process::id());
    a_sample_crosses(&endpoint, &endpoint);
}
