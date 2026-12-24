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
// derivative and a modified one: what is here are this crate's own tests of
// what a session's own subscribers are handed;
// upstream has no file of them, and none of them is upstream's.

//! What a session of the cooperative engine hands its own subscribers of what it puts: which of them,
//! under which QoS, and at which time of its node's clock. The sessions run in the simulated world
//! (`crate::api::sim_world`), so what a subscriber was not handed once the world rests was not sent it.

use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};

use zenoh_core::Wait;

use super::heard;
use super::two_peers::told;
use crate::api::sim_world::{Node, World};
use crate::qos::{CongestionControl, Priority};

/// A peer of the world that states `stated` and dials nobody.
fn peer(world: &Arc<World>, stated: &str) -> Node {
    world.opened(&format!(r#"{{ mode: "peer", {stated} }}"#), "a peer opens")
}

/// A session's own put reaches its own subscriber, as upstream's does, and one that takes samples
/// from other sessions only is handed another's put (the CONTROL) and not the session's own. Turned
/// red by a put its own subscribers are not offered, or one offered to a subscriber of remote samples.
#[test]
fn a_sessions_own_put_reaches_its_own_subscriber_as_its_origin_allows() {
    let world = World::new();
    let [session, other] = world.two_peers(["", ""]);
    let (any, received) = heard();
    let _any = session.declare_subscriber("lab/self").callback(any).wait();
    let (remote_only, remote_received) = heard();
    let _remote = session
        .declare_subscriber("lab/self")
        .allowed_origin(crate::sample::Locality::Remote)
        .callback(remote_only)
        .wait()
        .expect("declares");
    world.turns_to_rest();
    other.put("lab/self", "theirs").wait().expect("puts");
    world.turns_to_rest();
    session.put("lab/self", "mine").wait().expect("puts");
    world.turns_to_rest();
    assert_eq!(
        told(&received),
        ["lab/self Put theirs", "lab/self Put mine"]
    );
    assert_eq!(told(&remote_received), ["lab/self Put theirs"]);
}

/// A put on a key a `qos/publication` rule names reaches the session's own subscriber with what the
/// rule gives it, and one on a key no rule names with its own: the engine is handed the QoS the
/// builder wrote. Turned red by a put the session gives nothing, or a delivery that drops the QoS the
/// engine was handed.
#[test]
fn a_put_reaches_a_subscriber_with_the_qos_its_key_is_configured_with() {
    let world = World::new();
    let session = peer(
        &world,
        r#"qos: { publication: [{ key_exprs: ["lab/qos/**"],
               config: { congestion_control: "block", priority: "real_time", express: true } }] }"#,
    );
    let (teller, received) = channel();
    let teller = Mutex::new(teller);
    let _subscriber = session
        .declare_subscriber("lab/**")
        .callback(move |sample| {
            let _ = teller.lock().unwrap().send((
                sample.key_expr().to_string(),
                sample.priority(),
                sample.congestion_control(),
                sample.express(),
            ));
        })
        .wait()
        .expect("declares");
    session.put("lab/qos/a", "ruled").wait().expect("puts");
    session.put("lab/free", "own").wait().expect("puts");
    world.turns_to_rest();
    assert_eq!(
        told(&received),
        [
            (
                "lab/qos/a".to_owned(),
                Priority::RealTime,
                CongestionControl::Block,
                true
            ),
            (
                "lab/free".to_owned(),
                Priority::DEFAULT,
                CongestionControl::DEFAULT,
                false
            ),
        ]
    );
}

/// A peer whose role stamps (`timestamping/enabled`).
fn stamping_peer(world: &Arc<World>) -> Node {
    peer(world, "timestamping: { enabled: { peer: true } }")
}

/// The timestamp of the session's own put on `key` with `given` as its time, as the session's own
/// subscriber is handed it.
fn own_put_stamp(
    world: &World,
    session: &crate::Session,
    key: &str,
    given: Option<uhlc::Timestamp>,
) -> Option<uhlc::Timestamp> {
    let (teller, received) = channel();
    let teller = Mutex::new(teller);
    let _subscriber = session
        .declare_subscriber(key)
        .callback(move |sample| {
            let _ = teller.lock().unwrap().send(sample.timestamp().copied());
        })
        .wait()
        .expect("declares");
    session.put(key, "v").timestamp(given).wait().expect("puts");
    world.turns_to_rest();
    let [stamp] = <[_; 1]>::try_from(told(&received)).expect("the session hears its own put");
    stamp
}

/// A session whose role stamps gives each publication of its own that states no time the next time of
/// the node's clock, under the session's id, as upstream's session gives a put its time before it
/// routes it; a put that states its own time keeps it, and a session whose role does not stamp
/// publishes none. Turned red by a publish of this engine that stamps nothing
/// (`CoopSession::stamped`), or one that stamps over the time the program gave.
#[test]
fn a_session_whose_role_stamps_stamps_its_own_publications() {
    let world = World::new();
    let session = stamping_peer(&world);
    let id: uhlc::ID = session.zid().into();
    let first = own_put_stamp(&world, &session, "lab/stamp/a", None).expect("stamped");
    assert_eq!(*first.get_id(), id, "with the session's id");
    let second = own_put_stamp(&world, &session, "lab/stamp/b", None).expect("stamped");
    assert!(second > first, "{second} after {first}");
    let other = uhlc::ID::try_from([7u8; 16].as_slice()).expect("an id");
    let given = uhlc::Timestamp::new(uhlc::NTP64(42), other);
    assert_eq!(
        own_put_stamp(&world, &session, "lab/stamp/c", Some(given)),
        Some(given),
        "a put that states its time keeps it"
    );
    let plain = peer(&world, "");
    assert_eq!(
        own_put_stamp(&world, &plain, "lab/stamp/d", None),
        None,
        "CONTROL: a peer whose role does not stamp"
    );
}

/// The node's clock of a session whose role stamps is lent as the session's (`Session::hlc`): its
/// identity is the session's, each timestamp is above the one before and above one it was updated
/// with, the session's own timestamps come from it, and one too far ahead is refused with the clock
/// unchanged. A session whose role does not stamp lends none, as upstream's runtime holds none. Turned
/// red by a session of this engine that lends no clock (`NodeHlc::over_coop`), or a lent clock that is
/// not the one the engine stamps with.
#[cfg(feature = "internal")]
#[test]
fn a_session_whose_role_stamps_lends_the_engines_clock() {
    let world = World::new();
    assert!(
        peer(&world, "").hlc().is_none(),
        "a peer whose role does not stamp lends no clock"
    );
    let session = stamping_peer(&world);
    let hlc = session.hlc().expect("the session lends its node's clock");
    let id: uhlc::ID = session.zid().into();
    assert_eq!(*hlc.get_id(), id);
    let first = hlc.new_timestamp();
    let second = hlc.new_timestamp();
    assert!(second > first, "{second} after {first}");
    let own = session.new_timestamp();
    assert!(own > second, "the session's own {own} after {second}");
    assert_eq!(*own.get_id(), id);
    let delta = hlc.get_delta().as_u64();
    let other = uhlc::ID::try_from([7u8; 16].as_slice()).expect("an id");
    let ahead = uhlc::Timestamp::new(uhlc::NTP64(own.get_time().as_u64() + delta / 2), other);
    hlc.update_with_timestamp(&ahead)
        .expect("a time within the bound is taken");
    let after = hlc.new_timestamp();
    assert!(after > ahead, "{after} after the time taken, {ahead}");
    let far = uhlc::Timestamp::new(uhlc::NTP64(after.get_time().as_u64() + delta * 4), other);
    assert!(hlc.update_with_timestamp(&far).is_err());
    assert!(hlc.new_timestamp() < far, "a refused time moved the clock");
}

/// The clock a session's timestamp source reads (`Engine::node_clock`) is the engine's for a session
/// whose role stamps, each read above the one before and carrying the session's id, and gives nothing
/// for one whose role does not stamp. Turned red by a session of this engine whose source reads no
/// clock.
#[cfg(feature = "unstable")]
#[test]
fn the_clock_a_session_stamps_with_is_the_engines() {
    let world = World::new();
    assert_eq!((peer(&world, "").0.engine.node_clock())(), None);
    let session = stamping_peer(&world);
    let clock = session.0.engine.node_clock();
    let first = clock().expect("a stamping node's clock reads");
    let second = clock().expect("a stamping node's clock reads");
    assert!(second > first, "{second} after {first}");
    let id: uhlc::ID = session.zid().into();
    assert_eq!(*second.get_id(), id);
}
