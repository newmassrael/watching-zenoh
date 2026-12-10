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
// the cooperative engine; upstream has no file of them, and none of them is upstream's.

//! One transport to a node on the cooperative engine, as upstream's transport manager holds one
//! for each zid (`io/zenoh-transport/src/unicast/manager.rs` @
//! `self.init_existing_transport_unicast(`), and refuses a link past it with MAX_LINKS where no
//! multilink runs (`io/zenoh-transport/src/unicast/universal/transport.rs` @
//! `close::reason::MAX_LINKS`): a second link to a node the session holds is no transport of its own.
//! The sessions meet in the simulated world (`crate::api::sim_world`); what the host's stack names
//! a link by is the host's (`links_host`).

use zenoh_core::Wait;

use super::heard;
use crate::api::sim_world::World;

/// A peer listening on `listen` and dialling `connect`, each a list of the world's locators or
/// empty.
fn peer(listen: &str, connect: &str) -> String {
    format!(
        r#"{{ mode: "peer",
              listen: {{ endpoints: [{listen}] }},
              connect: {{ endpoints: [{connect}] }} }}"#
    )
}

/// The transports and the links `session` holds.
fn held(session: &crate::Session) -> (usize, usize) {
    (
        session.info().transports().wait().count(),
        session.info().links().wait().count(),
    )
}

/// Whether what `from` puts on `key`, once the world rests, reaches `to`'s subscriber.
fn crosses(world: &World, from: &crate::Session, to: &crate::Session, key: &str) -> bool {
    let (callback, received) = heard();
    let _subscriber = to
        .declare_subscriber(key)
        .callback(callback)
        .wait()
        .expect("declares");
    world.turns_to_rest();
    from.put(key, "in").wait().expect("puts");
    world.turns_to_rest();
    received.try_recv().is_ok()
}

/// A peer that dials two locators of one listener, upstream's one link to a node, holds one
/// transport of one link to it: the second link is refused, the first kept, and the transport
/// carries a put each way. Turned red by a second link brought up as a transport of its own, which
/// the session without its link admission makes of it.
#[test]
fn a_peer_that_dials_two_ports_of_one_listener_holds_one_transport_to_it() {
    let world = World::new();
    let both = format!(r#""{}", "{}""#, World::locator(0), World::locator(1));
    let listener = world.opened(&peer(&both, ""), "the listener opens");
    let dialler = world.opened(&peer("", &both), "the dialler opens");
    world.turns_to_rest();
    assert_eq!(held(&dialler), (1, 1), "the dialler");
    assert_eq!(held(&listener), (1, 1), "the listener");
    assert_eq!(world.streams(), (2, 1), "two streams accepted, one kept");
    assert!(crosses(&world, &dialler, &listener, "lab/coop/links/in"));
    assert!(crosses(&world, &listener, &dialler, "lab/coop/links/out"));
}
