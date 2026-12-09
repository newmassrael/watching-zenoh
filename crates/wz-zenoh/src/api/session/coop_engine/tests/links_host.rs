//
// Copyright (c) 2023 ZettaScale Technology
//
// This program and the accompanying materials are made available under the
// terms of the Eclipse Public License 2.0 which is available at
// http://www.eclipse.org/legal/epl-2.0, or the Apache License, Version 2.0
// which is available at https://www.apache.org/licenses/LICENSE-2.0.
//
// SPDX-License-Identifier: EPL-2.0 OR Apache-2.0
//
// Contributors:
//   ZettaScale Zenoh Team, <zenoh@zettascale.tech>
//
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
// Modified by newmassrael in 2026 for watching-zenoh. Derived from zenoh 1.10.2, file
// src/api/session.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a partial
// derivative and a modified one: what is here are this crate's own tests of a session's links on
// the cooperative engine over the host's loopback; upstream has no file of them, and none of them
// is upstream's.

//! What the host's stack names a link of the cooperative engine by: the NICs of the address it was
//! made on, over the host's loopback. The host's stack is the subject, so the sessions here run on
//! the host's sockets and clock; what a link is to the session runs in the simulated world
//! (`links`).

use std::time::{Duration, Instant};

use zenoh_core::Wait;

use super::{free_port, loopback_nics, peer};

/// The transports and the links `session` holds once they have stayed the same for half a second,
/// or after five seconds: a link a node refuses is closed a little after its handshake.
fn settled(session: &crate::Session) -> (usize, usize) {
    let held = || {
        (
            session.info().transports().wait().count(),
            session.info().links().wait().count(),
        )
    };
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut last = held();
    let mut since = Instant::now();
    while Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
        let now = held();
        if now != last {
            (last, since) = (now, Instant::now());
        } else if since.elapsed() >= Duration::from_millis(500) {
            break;
        }
    }
    last
}

/// Each end of a link over loopback lists the NICs the host names for its loopback address, the
/// names its stack gave the link's local address when the link was made. The CONTROL is the host
/// naming a NIC for its loopback address. Turned red by a link that keeps no NIC of its making,
/// listed as none (upstream's reading of a lookup that failed), or one that names another NIC
/// than its stack's.
#[test]
fn a_link_over_loopback_lists_the_nics_its_stack_names() {
    let loopback = loopback_nics();
    assert!(
        !loopback.is_empty(),
        "CONTROL: the host names a NIC for its loopback address"
    );
    let endpoint = format!(r#""tcp/127.0.0.1:{}""#, free_port());
    let listener = crate::open(peer(&endpoint, ""))
        .wait()
        .expect("the listener opens");
    let dialler = crate::open(peer("", &endpoint))
        .wait()
        .expect("the dialler opens");
    for (end, session) in [("the dialler", &dialler), ("the listener", &listener)] {
        assert_eq!(settled(session), (1, 1), "{end}");
        let listed: Vec<Vec<String>> = session
            .info()
            .links()
            .wait()
            .map(|link| link.interfaces().to_vec())
            .collect();
        assert_eq!(listed, std::slice::from_ref(&loopback), "{end}");
    }
}
