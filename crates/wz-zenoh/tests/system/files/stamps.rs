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
// the time a node of the tokio engine gives what a session publishes and what it receives;
// upstream has no file of them, and none of them is upstream's.

//! The timestamps of what crosses a link between two sessions of the tokio engine, whose threads and
//! sockets are the host's: what `coop_engine::tests::stamps` holds the cooperative engine to in the
//! simulated world.

use zenoh::{Session, Wait};

use super::{matched, opened, peer, reached_at};

/// A peer that looks for nobody, listening on `listen` and dialling `connect`, whose role stamps
/// where `stamps`.
fn node(listen: &[&str], connect: &[&str], stamps: bool) -> Session {
    let mut config = peer(listen, connect);
    let stated = format!("{{ enabled: {stamps} }}");
    config
        .insert_json5("timestamping", &stated)
        .expect("a key zenoh reads");
    opened(config)
}

/// What a subscriber of `to` is handed of a put, a put with a time of its own and a delete `from`
/// makes: the time each came with, as the id of the clock that gave it, and the time `from` gave.
fn heard_of(from: &Session, to: &Session) -> ([Option<uhlc::Timestamp>; 3], uhlc::Timestamp) {
    let key = "lab/stamps";
    let publisher = from.declare_publisher(key).wait().expect("declares");
    let subscriber = to.declare_subscriber(key).wait().expect("declares");
    matched(&publisher);
    let given = from.new_timestamp();
    from.put(key, "bare").wait().expect("puts");
    let put = from.put(key, "given").timestamp(given);
    put.wait().expect("puts");
    from.delete(key).wait().expect("deletes");
    let heard = [(); 3].map(|()| {
        let sample = subscriber.recv().expect("the subscriber stands");
        sample.timestamp().copied()
    });
    (heard, given)
}

/// A session whose role stamps sends its bare put and its delete with its node's time, and one whose
/// role does not sends both bare (the CONTROL), to a peer that stamps nothing; a put keeps the time it
/// was given. Turned red by an engine that publishes a stamping session's put or delete without the
/// node's time, or stamps where the role does not.
#[test]
fn a_stamping_sessions_own_put_and_delete_carry_its_time_and_a_plain_ones_none() {
    let reader = node(&["tcp/127.0.0.1:0"], &[], false);
    let at = reached_at(&reader);
    for stamps in [true, false] {
        let writer = node(&[], &[&at], stamps);
        let ([bare, kept, deleted], given) = heard_of(&writer, &reader);
        let by = stamps.then(|| uhlc::ID::from(writer.zid()));
        assert_eq!([bare, deleted].map(|at| at.map(|at| *at.get_id())), [by; 2]);
        assert_eq!(kept, Some(given));
    }
}

/// A session whose role stamps stamps a bare Put it receives with its own node's time, keeps the time a
/// Put came with, and leaves a delete as it came. Turned red by an engine that hands a stamping
/// session's subscriber a bare Put bare, replaces a Put's own time, or stamps a delete.
#[test]
fn a_stamping_session_stamps_a_bare_put_it_receives_and_keeps_what_came_stamped() {
    let reader = node(&["tcp/127.0.0.1:0"], &[], true);
    let writer = node(&[], &[&reached_at(&reader)], false);
    let ([bare, kept, deleted], given) = heard_of(&writer, &reader);
    let bare = bare.expect("a bare put is stamped by the node that receives it");
    assert_eq!(*bare.get_id(), uhlc::ID::from(reader.zid()));
    assert_eq!([kept, deleted], [Some(given), None]);
}
