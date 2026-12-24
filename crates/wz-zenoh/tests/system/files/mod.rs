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
// tests/session.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a partial
// derivative and a modified one: what is here are this crate's own tests of
// sessions whose subject is the host itself;
// upstream has no file of them, and none of them is upstream's.

#[cfg(all(feature = "program-driver", unix, not(feature = "engine-tokio")))]
mod driver;
#[cfg(all(feature = "transport_udp", not(feature = "engine-tokio")))]
mod group;
#[cfg(not(feature = "engine-tokio"))]
mod links;
#[cfg(not(feature = "engine-tokio"))]
mod listeners;
#[cfg(not(feature = "engine-tokio"))]
mod read_team;
#[cfg(not(feature = "engine-tokio"))]
mod router_rules;
#[cfg(feature = "transport_udp")]
mod scouting;
#[cfg(all(
    any(feature = "transport_tls", feature = "transport_quic"),
    not(feature = "engine-tokio")
))]
mod secure_links;
#[cfg(all(target_os = "linux", not(feature = "engine-tokio")))]
mod serial_wire;
mod spans;
#[cfg(feature = "engine-tokio")]
mod stamps;

use wz_host_test_support::stall::until;
use zenoh::{pubsub::Publisher, Config, Session, Wait};

/// The configuration of a peer that looks for nobody, listening on `listen` and dialling
/// `connect`.
fn peer(listen: &[&str], connect: &[&str]) -> Config {
    Config::from_json5(&format!(
        r#"{{ mode: "peer",
              listen: {{ endpoints: {listen:?} }},
              connect: {{ endpoints: {connect:?} }},
              scouting: {{ multicast: {{ enabled: false }} }} }}"#
    ))
    .expect("a configuration zenoh reads")
}

fn opened(config: Config) -> Session {
    zenoh::open(config).wait().expect("the session opens")
}

/// A peer listening on a port of the loopback the kernel chose, and the locator it says it is
/// reached at.
fn listening() -> (Session, String) {
    let session = opened(peer(&["tcp/127.0.0.1:0"], &[]));
    let at = reached_at(&session);
    (session, at)
}

/// The one locator `session` says it is reached at.
fn reached_at(session: &Session) -> String {
    let locators = session.info().locators().wait();
    let [at] = locators.as_slice() else {
        panic!("one endpoint, one locator: {locators:?}");
    };
    at.to_string()
}

/// Wait until `publisher`'s session knows a subscriber of its key, so its next put is sent.
fn matched(publisher: &Publisher<'_>) {
    until("a subscriber of the key reaching its publisher", || {
        let status = publisher.matching_status().wait();
        status.expect("a matching status").matching()
    });
}

/// What a put of `payload` from `from` reaches a subscriber of `to` with, once `from` knows the
/// subscriber, whose declaration crosses the link first.
#[cfg(not(feature = "engine-tokio"))]
fn put_reaches(from: &Session, to: &Session, payload: &str) -> String {
    let key = "lab/links/put";
    let publisher = from.declare_publisher(key).wait().expect("declares");
    let subscriber = to.declare_subscriber(key).wait().expect("declares");
    matched(&publisher);
    publisher.put(payload).wait().expect("puts");
    let heard = subscriber.recv().expect("the subscriber stands");
    let payload = heard.payload().try_to_string().expect("a text");
    payload.into_owned()
}

/// The NICs the host names for its loopback address, as its stack answers a socket bound there:
/// what a link over loopback keeps from its making.
#[cfg(not(feature = "engine-tokio"))]
fn loopback_nics() -> Vec<String> {
    use std::net::{IpAddr, Ipv4Addr};

    let mut names = Vec::new();
    assert!(
        wz_runtime_posix::interfaces::interface_names_of_address(
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            &mut |name: &str| names.push(name.to_owned()),
        ),
        "the host's interface list is read"
    );
    assert!(
        !names.is_empty(),
        "CONTROL: the host names a NIC for its loopback address"
    );
    names
}
