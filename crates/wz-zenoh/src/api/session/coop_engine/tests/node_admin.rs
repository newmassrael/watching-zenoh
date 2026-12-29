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
// tests/adminspace.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a partial
// derivative and a modified one: what is here are this crate's own tests of a router's admin space
// on the cooperative engine, over the cases of upstream's file.

//! What a router's admin space says on the cooperative engine: the entities the node's own session
//! declared, as it says those of its clients, and the transports and links it holds, told to a
//! subscriber as each comes up. The sessions meet in the simulated world
//! (`crate::api::sim_world`).

use zenoh_core::Wait;

use super::heard;
use crate::api::sim_world::{Node, World};

/// A router listening on `listen` and dialling `connect`, each a list of locators or empty, whose admin
/// space may be read and whose links carry priorities.
fn router(world: &std::sync::Arc<World>, listen: &str, connect: &str) -> Node {
    let config = format!(
        r#"{{ mode: "router",
              listen: {{ endpoints: [{listen}] }}, connect: {{ endpoints: [{connect}] }},
              adminspace: {{ enabled: true, permissions: {{ read: true, write: false }} }},
              transport: {{ unicast: {{ qos: {{ enabled: true }} }} }} }}"#
    );
    world.opened(&config, "the router opens")
}

/// The keys `session`'s get of `selector` is answered on, once the world rests.
fn answered_on(world: &World, session: &crate::Session, selector: String) -> Vec<String> {
    let replies = session.get(selector).wait().expect("asks");
    world.turns_to_rest();
    std::iter::from_fn(|| replies.try_recv().ok().flatten())
        .filter_map(|reply| reply.into_result().ok())
        .map(|sample| sample.key_expr().to_string())
        .collect()
}

/// A router lists the publisher and the querier its own session declared, each while it is
/// declared and no longer. CONTROL: its subscriber, hosted by the router before they were. Turned
/// red by a node whose router is not told the session's publishers and queriers
/// (`Session::ask_in_router`), or keeps them once undeclared.
#[test]
fn a_router_lists_its_sessions_publisher_and_querier_while_they_are_declared() {
    let world = World::new();
    // It listens, though nobody dials it: a session its program drives asks a get of nobody while
    // it holds no transport (`docs/design/app-driven-session.md` 5.8).
    let router = router(&world, &format!("{:?}", World::locator(0)), "");
    let zid = router.zid();
    let listed = |kind: &str| answered_on(&world, &router, format!("@/{zid}/router/{kind}/**"));
    let keyed = |kind: &str| vec![format!("@/{zid}/router/{kind}/some/key")];
    let _subscriber = router
        .declare_subscriber("some/key")
        .wait()
        .expect("declares");
    let publisher = router
        .declare_publisher("some/key")
        .wait()
        .expect("declares");
    let querier = router.declare_querier("some/key").wait().expect("declares");
    assert_eq!(listed("subscriber"), keyed("subscriber"), "CONTROL");
    assert_eq!(listed("publisher"), keyed("publisher"));
    assert_eq!(listed("querier"), keyed("querier"));

    publisher.undeclare().wait().expect("undeclares");
    querier.undeclare().wait().expect("undeclares");
    assert!(listed("publisher").is_empty());
    assert!(listed("querier").is_empty());
}

/// A router whose admin space may be read answers a get of its resource snapshot, one document at
/// `zext/@/<zid>/snapshot`, and one that may not be read answers it with nothing. Turned red by a
/// node that declares no queryable on the key, or answers past the permission.
#[cfg(feature = "resource-snapshot")]
#[test]
fn a_router_answers_its_resource_snapshot_where_its_admin_space_may_be_read() {
    let world = World::new();
    let router = router(&world, &format!("{:?}", World::locator(0)), "");
    let key = format!("zext/@/{}/snapshot", router.zid());
    assert_eq!(answered_on(&world, &router, key.clone()), vec![key]);

    let unread = world.opened(
        &format!(
            r#"{{ mode: "router", listen: {{ endpoints: [{:?}] }},
                  adminspace: {{ enabled: true, permissions: {{ read: false, write: false }} }} }}"#,
            World::locator(1)
        ),
        "a router whose space may not be read opens",
    );
    let key = format!("zext/@/{}/snapshot", unread.zid());
    assert!(answered_on(&world, &unread, key).is_empty());
}

/// A router tells its subscriber of the transport and of the link another router's dial makes, one
/// sample each, the link with the priorities and the reliability its dialled address stated.
/// Turned red by a transport or a link told to no subscriber or twice, or a row that does not say
/// what the link was opened with.
#[test]
fn a_router_tells_its_subscriber_of_the_transport_and_the_link_a_dial_made() {
    let world = World::new();
    let at = World::locator(0);
    let listener = router(&world, &format!("{at:?}"), "");
    let zid = listener.zid();
    let under = format!("@/{zid}/session/transport/unicast");
    assert!(answered_on(&world, &listener, format!("{under}/**")).is_empty());
    let (callback, transports) = heard();
    let _transports = listener
        .declare_subscriber(format!("{under}/*"))
        .callback(callback)
        .wait()
        .expect("declares");
    let (callback, links) = heard();
    let _links = listener
        .declare_subscriber(format!("{under}/**/link/*"))
        .callback(callback)
        .wait()
        .expect("declares");
    let dialler = router(&world, "", &format!(r#""{at}?rel=1;prio=1-7""#));
    let peer = dialler.zid();
    world.turns_to_rest();

    let transport = transports.try_recv().expect("the transport is told");
    assert!(
        transport.starts_with(&format!("{under}/{peer} Put ")),
        "{transport}"
    );
    let link = links.try_recv().expect("the link is told");
    assert!(link.starts_with(&format!("{under}/{peer}/link/")), "{link}");
    let row = link.splitn(3, ' ').nth(2).expect("the link's row");
    let row: serde_json::Value = serde_json::from_str(row).expect("the row is JSON");
    assert_eq!(row["priorities"]["start"], "RealTime", "{row}");
    assert_eq!(row["priorities"]["end"], "Background", "{row}");
    assert_eq!(row["reliability"], "Reliable", "{row}");
    assert_eq!(row["is_streamed"], true, "{row}");
    assert!(row["interfaces"].is_array(), "{row}");
    for told in [&transports, &links] {
        assert_eq!(told.try_recv().ok(), None, "told once");
    }
}
