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
// derivative and a modified one: what is here are this crate's own tests of more than one link to
// a peer on the cooperative engine; upstream has no file of them, and none of them is upstream's.

//! More than one link to a peer on the cooperative engine (`transport/unicast/max_links` above
//! one), as upstream's default build runs it (`io/zenoh-transport/src/unicast/manager.rs` @
//! `async fn init_existing_transport_unicast(`): a link to a peer the session already holds a
//! transport to joins that transport where both ends admit more than one link, and is refused
//! where they admit one.

use std::time::{Duration, Instant};

use zenoh_core::Wait;

use super::{free_port, heard, put_until_heard};
use crate::api::config::Config;

/// A peer that looks for nobody, listening on `listen` and dialling `connect`, admitting
/// `max_links` links to a peer.
fn peer(listen: &str, connect: &str, max_links: usize) -> Config {
    Config::from_json5(&format!(
        r#"{{ mode: "peer",
              listen: {{ endpoints: [{listen}] }},
              connect: {{ endpoints: [{connect}] }},
              scouting: {{ multicast: {{ enabled: false }} }},
              transport: {{ unicast: {{ max_links: {max_links} }} }} }}"#
    ))
    .expect("a configuration zenoh reads")
}

/// The transports and the links `session` holds, once it holds `links` links or after five
/// seconds.
fn held(session: &crate::Session, links: usize) -> (usize, usize) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let held = (
            session.info().transports().wait().count(),
            session.info().links().wait().count(),
        );
        if held.1 >= links || Instant::now() > deadline {
            return held;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A peer that dials two ports of one listener holds one transport to it, which carries a put; the
/// second link joins that transport where both ends admit two links to a peer. The
/// CONTROL is the same pair admitting one link to a peer, upstream's default, whose second link is
/// refused: one transport of one link. Turned red by a build whose cooperative engine carries no
/// multilink, which refuses the document of two by the feature it lacks, or by a second link
/// brought up as a transport of its own.
#[test]
fn a_second_link_to_a_peer_joins_its_transport_where_both_ends_admit_it() {
    for (max_links, expected) in [(1, (1, 1)), (2, (1, 2))] {
        let first = format!(r#""tcp/127.0.0.1:{}""#, free_port());
        let second = format!(r#""tcp/127.0.0.1:{}""#, free_port());
        let both = format!("{first}, {second}");
        let listener = crate::open(peer(&both, "", max_links))
            .wait()
            .unwrap_or_else(|error| panic!("{max_links}: the listener opens: {error}"));
        let dialler = crate::open(peer("", &both, max_links))
            .wait()
            .unwrap_or_else(|error| panic!("{max_links}: the dialler opens: {error}"));
        let (callback, received) = heard();
        let _subscriber = listener
            .declare_subscriber("lab/coop/links")
            .callback(callback)
            .wait()
            .expect("declares");
        assert_eq!(
            put_until_heard(&dialler, "lab/coop/links", "in", &received).as_deref(),
            Some("lab/coop/links Put in"),
            "{max_links}"
        );
        assert_eq!(
            held(&dialler, expected.1),
            expected,
            "{max_links}: the dialler"
        );
    }
}
