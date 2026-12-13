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
// zenoh/tests/adminspace.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a partial
// derivative and a modified one: what is here are this crate's own tests of a router's admin space
// on the cooperative engine, over the cases of upstream's file.

//! What a router's admin space says on the cooperative engine: the entities the node's own session
//! declared, as it says those of its clients, and the transports and links it holds, told to a
//! subscriber as each comes up.

use std::time::Duration;

use zenoh_core::Wait;

use super::{free_port, heard, next_heard};
use crate::api::config::Config;

/// A router listening on `listen` and dialling `connect`, whose admin space may be read and whose
/// links carry priorities.
fn router(listen: &str, connect: &str) -> crate::Session {
    let config = Config::from_json5(&format!(
        r#"{{ mode: "router",
              listen: {{ endpoints: [{listen}] }}, connect: {{ endpoints: [{connect}] }},
              adminspace: {{ enabled: true, permissions: {{ read: true, write: false }} }},
              transport: {{ unicast: {{ qos: {{ enabled: true }} }} }},
              scouting: {{ multicast: {{ enabled: false }} }} }}"#
    ))
    .expect("a configuration zenoh reads");
    crate::open(config).wait().expect("the router opens")
}

/// The keys `session`'s get of `selector` is answered on.
fn answered_on(session: &crate::Session, selector: String) -> Vec<String> {
    session
        .get(selector)
        .wait()
        .expect("asks")
        .iter()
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
    let router = router("", "");
    let zid = router.zid();
    let listed = |kind: &str| answered_on(&router, format!("@/{zid}/router/{kind}/**"));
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

/// A router tells its subscriber of the transport and of the link another router's dial makes, one
/// sample each, the link with the priorities and the reliability its dialled address stated.
/// Turned red by a transport or a link told to no subscriber or twice, or a row that does not say
/// what the link was opened with.
#[test]
fn a_router_tells_its_subscriber_of_the_transport_and_the_link_a_dial_made() {
    let port = free_port();
    let listener = router(&format!(r#""tcp/127.0.0.1:{port}""#), "");
    let zid = listener.zid();
    let under = format!("@/{zid}/session/transport/unicast");
    assert!(answered_on(&listener, format!("{under}/**")).is_empty());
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
    let dialler = router("", &format!(r#""tcp/127.0.0.1:{port}?rel=1;prio=1-7""#));
    let peer = dialler.zid();

    let transport = next_heard(&transports).expect("the transport is told");
    assert!(
        transport.starts_with(&format!("{under}/{peer} Put ")),
        "{transport}"
    );
    let link = next_heard(&links).expect("the link is told");
    assert!(link.starts_with(&format!("{under}/{peer}/link/")), "{link}");
    let row = link.splitn(3, ' ').nth(2).expect("the link's row");
    let row: serde_json::Value = serde_json::from_str(row).expect("the row is JSON");
    assert_eq!(row["priorities"]["start"], "RealTime", "{row}");
    assert_eq!(row["priorities"]["end"], "Background", "{row}");
    assert_eq!(row["reliability"], "Reliable", "{row}");
    assert_eq!(row["is_streamed"], true, "{row}");
    assert!(row["interfaces"].is_array(), "{row}");
    for told in [&transports, &links] {
        assert_eq!(told.recv_timeout(Duration::from_millis(500)).ok(), None);
    }
}
