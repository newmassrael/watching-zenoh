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

/// A peer whose second link to a node was refused there answers a third node's get, over the link
/// that node dialled after the refusal. The refusing node admits one link to a peer, the refused one
/// two. Turned red by a face standing by for a node held elsewhere whose look counts as a move of the
/// links, which asks for that look again at every pass.
#[test]
fn a_peer_whose_second_link_was_refused_answers_a_third_node() {
    let world = World::new();
    let both = format!(r#""{}", "{}""#, World::locator(0), World::locator(1));
    let own = format!("{:?}", World::locator(2));
    let _refusing = world.opened(&peer(&both, "", 1), "the refusing node opens");
    let refused = world.opened(&peer(&own, &both, 2), "the refused node opens");
    let _answering = refused
        .declare_queryable("lab/after/refusal")
        .callback(|query| query.reply(query.key_expr(), "answered").wait().unwrap())
        .wait()
        .expect("declares");
    world.turns_to_rest();
    assert_eq!(refused.info().links().wait().count(), 1, "one link stands");
    let asking = world.opened(&peer("", &own, 1), "the asking node opens");
    world.turns_to_rest();
    let replies = asking.get("lab/after/refusal").wait().expect("asks");
    world.turns_to_rest();
    let answered = std::iter::from_fn(|| replies.try_recv().ok().flatten()).count();
    assert_eq!(answered, 1);
}

/// A link that joins a transport is told to the link listeners, and to no transport listener, as
/// upstream tells its link listeners each link; a listener that asks for the history is told both
/// links of the transport that stands, and one transport. Turned red by a watch that passes over a
/// link of a transport that stands, or tells one as a transport.
#[test]
fn a_link_that_joins_a_transport_is_told_to_the_link_listeners_alone() {
    let world = World::new();
    let both = format!(r#""{}", "{}""#, World::locator(0), World::locator(1));
    let listener = world.opened(&peer(&both, "", 2), "the listener opens");
    let (sender, told) = std::sync::mpsc::channel();
    let sender = std::sync::Mutex::new(sender);
    let tell = std::sync::Arc::new(move |what: &str, kind: crate::sample::SampleKind| {
        let _ = sender.lock().unwrap().send(format!("{what} {kind:?}"));
    });
    let listen = |history: bool| {
        let (of_transports, of_links) = (tell.clone(), tell.clone());
        let info = listener.info();
        (
            info.transport_events_listener()
                .history(history)
                .callback(move |event| of_transports("transport", event.kind()))
                .wait()
                .expect("declares"),
            info.link_events_listener()
                .history(history)
                .callback(move |event| of_links("link", event.kind()))
                .wait()
                .expect("declares"),
        )
    };
    let heard = || {
        let mut heard: Vec<String> = told.try_iter().collect();
        heard.sort();
        heard
    };
    let _first = listen(false);
    let _dialler = world.opened(&peer("", &both, 2), "the dialler opens");
    world.turns_to_rest();
    let came = ["link Put", "link Put", "transport Put"];
    assert_eq!(heard(), came, "as they come");
    let _second = listen(true);
    assert_eq!(heard(), came, "by the history, before it returns");
    world.turns_to_rest();
    assert_eq!(heard(), Vec::<String>::new(), "and once");
}
