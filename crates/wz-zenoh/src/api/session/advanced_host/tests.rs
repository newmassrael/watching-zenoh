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
// derivative and a modified one: what is here are this crate's own tests of what it lends
// `zenoh-ext` in place of that file's session internals; none of them is upstream's.

//! The host a session lends `zenoh-ext`: refused for a closed session, lent by a node as by a
//! peer, its clock stamping as the configuration says, and the readings of this crate's QoS in the
//! engine's.

use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::{CongestionControl as EngineCongestion, Priority as EnginePriority};
use zenoh_protocol::core::CongestionControl;

use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};

use zenoh_config::wrappers::EntityGlobalId;
use zenoh_result::zerror;

use super::{
    engine_congestion, engine_priority, entity_global_id, hosted_subscriber, stamps_of, SessionHost,
};
use crate::{api::publisher::Priority, key_expr::KeyExpr, open, Config, Wait};

fn session(mode: &str, stamping: bool) -> crate::Session {
    let config = Config::from_json5(&format!(
        r#"{{ mode: "{mode}", listen: {{ endpoints: ["tcp/127.0.0.1:0"] }},
              scouting: {{ multicast: {{ enabled: false }} }},
              timestamping: {{ enabled: {stamping} }} }}"#
    ))
    .expect("a configuration zenoh reads");
    open(config).wait().expect("opens")
}

#[test]
fn a_peer_lends_its_engine_and_a_clock_that_stamps_as_its_role_says() {
    let stamping = session("peer", true);
    let host = SessionHost::of(&stamping).expect("a peer is hosted");
    assert!(host.clock().is_stamping());
    let plain = session("peer", false);
    let host = SessionHost::of(&plain).expect("a peer is hosted");
    assert!(!host.clock().is_stamping());
}

#[test]
fn a_closed_session_is_refused() {
    let closed = session("peer", true);
    closed.close().wait().expect("closes");
    assert!(SessionHost::of(&closed).is_err());
}

/// A router runs on the node engine, which lends itself as the port's engine with its own clock.
#[cfg(feature = "engine-tokio")]
#[test]
fn a_router_session_lends_its_node_and_the_nodes_clock() {
    let router = session("router", true);
    let host = SessionHost::of(&router).expect("a router is hosted");
    assert!(host.clock().is_stamping());
    let plain = session("router", false);
    let host = SessionHost::of(&plain).expect("a router is hosted");
    assert!(!host.clock().is_stamping());
}

#[test]
fn a_publication_with_no_stamps_hands_none() {
    let (timestamp, source_info) = stamps_of(&PublishOptions::put());
    assert!(timestamp.is_none());
    assert!(source_info.is_none());
}

#[test]
fn the_qos_of_this_crate_reads_as_the_engines() {
    assert_eq!(
        engine_priority(Priority::RealTime),
        EnginePriority::RealTime
    );
    assert_eq!(engine_priority(Priority::Data), EnginePriority::Data);
    assert_eq!(
        engine_priority(Priority::Background),
        EnginePriority::Background
    );
    assert_eq!(
        engine_congestion(CongestionControl::Drop),
        EngineCongestion::Drop
    );
    assert_eq!(
        engine_congestion(CongestionControl::Block),
        EngineCongestion::Block
    );
}

/// An identity the engine names is the one this crate gives: the same zid and entity id. Turned
/// red by a reading that drops or pads the zid, or names another entity.
#[test]
fn an_engines_identity_reads_as_the_same_zid_and_entity() {
    let zid = [0x5a, 0x17, 0x03];
    let engine = wz_session_core::sample::EntityGlobalId::new(&zid, 9).expect("a zid of 3 bytes");
    let id = entity_global_id(&engine).expect("a zid a session has");
    assert_eq!(id.zid().to_le_bytes()[..zid.len()], zid);
    assert!(id.zid().to_le_bytes()[zid.len()..]
        .iter()
        .all(|byte| *byte == 0));
    assert_eq!(id.eid(), 9);
    let zero = wz_session_core::sample::EntityGlobalId::new(&[0, 0], 1).expect("two bytes");
    assert!(entity_global_id(&zero).is_err(), "no session has the zid 0");
}

/// What a hosted subscriber of `session` counts its retractions in, and the subscriber.
fn hosted(
    session: &crate::Session,
    eid: u32,
    answer: fn() -> zenoh_result::ZResult<()>,
) -> (crate::pubsub::Subscriber<()>, Arc<AtomicUsize>) {
    let retractions = Arc::new(AtomicUsize::new(0));
    let counted = retractions.clone();
    let subscriber = hosted_subscriber(
        &session.downgrade(),
        &EntityGlobalId::new(session.zid(), eid),
        KeyExpr::try_from("hosted/subscriber").expect("a key expression"),
        move || {
            counted.fetch_add(1, Ordering::SeqCst);
            answer()
        },
    );
    (subscriber, retractions)
}

#[test]
fn a_hosted_subscriber_is_undeclared_by_its_host_once() {
    let session = session("peer", false);
    let (subscriber, retractions) = hosted(&session, 7, || Ok(()));
    assert_eq!(subscriber.key_expr().as_str(), "hosted/subscriber");
    assert_eq!(subscriber.id().eid(), 7);
    subscriber
        .undeclare()
        .wait_callbacks()
        .wait()
        .expect("the host's retraction answers");
    assert_eq!(retractions.load(Ordering::SeqCst), 1);
}

#[test]
fn a_hosted_subscriber_dropped_unresolved_is_still_undeclared_by_its_host() {
    let session = session("peer", false);
    let (subscriber, retractions) = hosted(&session, 8, || Ok(()));
    drop(subscriber.undeclare());
    assert_eq!(retractions.load(Ordering::SeqCst), 1);
    let (subscriber, retractions) = hosted(&session, 9, || Ok(()));
    drop(subscriber);
    assert_eq!(retractions.load(Ordering::SeqCst), 1);
}

#[test]
fn a_hosted_subscriber_answers_with_the_hosts_refusal() {
    let session = session("peer", false);
    let (subscriber, retractions) = hosted(&session, 10, || Err(zerror!("refused").into()));
    assert!(subscriber.undeclare().wait().is_err());
    assert_eq!(retractions.load(Ordering::SeqCst), 1);
}
