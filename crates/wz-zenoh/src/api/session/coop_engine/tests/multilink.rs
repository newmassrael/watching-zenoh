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
//! where they admit one. The sessions meet in the simulated world
//! (`crate::api::sim_world`).

use zenoh_core::Wait;

use super::heard;
use crate::api::sim_world::World;

/// A peer listening on `listen` and dialling `connect`, each a list of the world's locators or
/// empty, admitting `max_links` links to a peer.
fn peer(listen: &str, connect: &str, max_links: usize) -> String {
    format!(
        r#"{{ mode: "peer",
              listen: {{ endpoints: [{listen}] }},
              connect: {{ endpoints: [{connect}] }},
              transport: {{ unicast: {{ max_links: {max_links} }} }} }}"#
    )
}

/// A peer that dials two locators of one listener holds one transport to it, which carries a put;
/// the second link joins that transport where both ends admit two links to a peer. The CONTROL is
/// the same pair admitting one link to a peer, upstream's default, whose second link is refused:
/// one transport of one link. Turned red by a build whose cooperative engine carries no multilink,
/// which refuses the document of two by the feature it lacks, or by a second link brought up as a
/// transport of its own.
#[test]
fn a_second_link_to_a_peer_joins_its_transport_where_both_ends_admit_it() {
    for (max_links, expected) in [(1, (1, 1)), (2, (1, 2))] {
        let world = World::new();
        let both = format!(r#""{}", "{}""#, World::locator(0), World::locator(1));
        let listener = world.opened(&peer(&both, "", max_links), "the listener opens");
        let dialler = world.opened(&peer("", &both, max_links), "the dialler opens");
        let (callback, received) = heard();
        let _subscriber = listener
            .declare_subscriber("lab/coop/links")
            .callback(callback)
            .wait()
            .expect("declares");
        world.turns_to_rest();
        dialler.put("lab/coop/links", "in").wait().expect("puts");
        world.turns_to_rest();
        assert_eq!(
            received.try_recv().ok().as_deref(),
            Some("lab/coop/links Put in"),
            "{max_links}"
        );
        let held = (
            dialler.info().transports().wait().count(),
            dialler.info().links().wait().count(),
        );
        assert_eq!(held, expected, "{max_links}: the dialler");
    }
}
