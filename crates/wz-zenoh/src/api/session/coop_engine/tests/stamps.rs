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
// the time a node gives what a session publishes and what it receives;
// upstream has no file of them, and none of them is upstream's.

//! The timestamps of what crosses a link between two sessions of the cooperative engine, held to
//! upstream's where the session's role stamps (`timestamping/enabled`): a put or a delete of the
//! session takes the node's time
//! (`zenoh/src/api/session.rs` @ `let timestamp = timestamp.or_else(|| self.0.runtime.new_timestamp());`),
//! and a Put the node receives is stamped where it is bare and kept where it is not
//! (`zenoh/src/net/routing/dispatcher/pubsub.rs` @ `macro_rules! treat_timestamp {`). The sessions
//! meet in the simulated world (`crate::api::sim_world`), each test under each seed of the run. The
//! tokio engine's are `tests/system/files/stamps.rs`.

use std::sync::mpsc::{channel, Receiver};
use std::sync::Mutex;

use wz_host_test_support::seeds::each_seed;
use zenoh_core::Wait;

use super::two_peers::told;
use crate::api::sample::Sample;
use crate::api::sim_world::World;

/// The member of a configuration under which the session's role stamps.
const STAMPS: &str = "timestamping: { enabled: true }";

/// The kind and the payload of a sample, as `PUT given`, and the timestamp it carries.
type Stamped = (String, Option<uhlc::Timestamp>);

/// A subscriber's callback that tells what it is handed.
fn stamped() -> (impl Fn(Sample) + Send + Sync + 'static, Receiver<Stamped>) {
    let (teller, received) = channel();
    let teller = Mutex::new(teller);
    (
        move |sample: Sample| {
            let payload = sample.payload().to_bytes();
            let what = format!("{} {}", sample.kind(), String::from_utf8_lossy(&payload));
            let _ = teller
                .lock()
                .unwrap()
                .send((what, sample.timestamp().copied()));
        },
        received,
    )
}

/// A session whose role stamps sends its bare put and its bare delete with its node's time, each
/// after the one before and under the session's id, and one whose role does not stamp sends both
/// bare (the CONTROL), to a peer that stamps nothing. Turned red by an engine that publishes a
/// stamping session's put or delete without the node's time, or stamps where the role does not.
#[test]
fn a_stamping_sessions_own_put_and_delete_carry_its_time_and_a_plain_ones_none() {
    each_seed(|seed| {
        for (stated, stamps) in [(STAMPS, true), ("", false)] {
            let world = World::seeded(seed);
            let [reader, writer] = world.two_peers(["", stated]);
            let (callback, received) = stamped();
            let _subscriber = reader
                .declare_subscriber("lab/stamps/own")
                .callback(callback)
                .wait()
                .expect("declares");
            world.turns_to_rest();
            writer.put("lab/stamps/own", "bare").wait().expect("puts");
            writer.delete("lab/stamps/own").wait().expect("deletes");
            world.turns_to_rest();
            let [(put, put_at), (delete, deleted_at)] =
                <[_; 2]>::try_from(told(&received)).expect("the put and the delete arrive");
            assert_eq!([put, delete], ["PUT bare", "DELETE "]);
            if stamps {
                let id: uhlc::ID = writer.zid().into();
                let put_at = put_at.expect("a stamping session's put carries its time");
                let deleted_at = deleted_at.expect("a stamping session's delete carries its time");
                assert_eq!([*put_at.get_id(), *deleted_at.get_id()], [id; 2]);
                assert!(deleted_at > put_at, "{deleted_at} after {put_at}");
            } else {
                assert_eq!(
                    [put_at, deleted_at],
                    [None; 2],
                    "a plain session's go out bare"
                );
            }
        }
    });
}

/// A put and a delete that state a time of their own, on a publisher of a session whose
/// `entity-timestamp-opt-in` is `on`, are refused in the policy's words and reach nobody. The
/// CONTROLS are the publisher's put that states no time and the session's own put that states one,
/// which are heard under the same policy, and the same writes on a session whose policy is `off`,
/// each heard with what it stated. Turned red by a publisher that is declared without the policy
/// asked, by a write of it that does not read the answer (the put and the delete each), or by one
/// that refuses a write that states no time.
#[test]
fn a_publishers_write_with_a_time_is_refused_where_stamping_is_opted_in() {
    each_seed(|seed| {
        for (policy, taken) in [("on", false), ("off", true)] {
            let world = World::seeded(seed);
            let opt_in =
                format!(r#"zext: {{ policies: {{ "entity-timestamp-opt-in": "{policy}" }} }}"#);
            let [reader, writer] = world.two_peers(["", &opt_in]);
            let (callback, received) = stamped();
            let _subscriber = reader
                .declare_subscriber("lab/stamps/opted")
                .callback(callback)
                .wait()
                .expect("declares");
            let publisher = writer
                .declare_publisher("lab/stamps/opted")
                .wait()
                .expect("declares");
            world.turns_to_rest();
            let given = reader.new_timestamp();
            for write in ["PUT given", "DELETE "] {
                let answer = match write {
                    "DELETE " => publisher.delete().timestamp(given).wait(),
                    _ => publisher.put("given").timestamp(given).wait(),
                };
                world.turns_to_rest();
                let heard = told(&received);
                if taken {
                    answer.expect("taken where the policy is off");
                    assert_eq!(heard, [(write.to_owned(), Some(given))]);
                } else {
                    let refused = answer.expect_err("refused where the policy is on");
                    assert!(
                        refused.to_string().contains("entity-timestamp-opt-in"),
                        "{refused}"
                    );
                    assert_eq!(heard, [], "{write}: nothing is sent");
                }
            }
            publisher.put("bare").wait().expect("states no time");
            writer
                .put("lab/stamps/opted", "session")
                .timestamp(given)
                .wait()
                .expect("the session's own put is not asked");
            world.turns_to_rest();
            assert_eq!(
                told(&received),
                [
                    ("PUT bare".to_owned(), None),
                    ("PUT session".to_owned(), Some(given))
                ]
            );
        }
    });
}

/// A session whose role stamps stamps a bare Put it receives with its own node's time, keeps the
/// time a Put came with, and leaves a delete as it came, as upstream's node treats only a Put.
/// Turned red by an engine that hands a stamping session's subscriber a bare Put bare, replaces a
/// Put's own time, or stamps a delete.
#[test]
fn a_stamping_session_stamps_a_bare_put_it_receives_and_keeps_what_came_stamped() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [reader, writer] = world.two_peers([STAMPS, ""]);
        let (callback, received) = stamped();
        let _subscriber = reader
            .declare_subscriber("lab/stamps/received")
            .callback(callback)
            .wait()
            .expect("declares");
        world.turns_to_rest();
        let given = writer.new_timestamp();
        writer
            .put("lab/stamps/received", "bare")
            .wait()
            .expect("puts");
        writer
            .put("lab/stamps/received", "given")
            .timestamp(given)
            .wait()
            .expect("puts");
        writer
            .delete("lab/stamps/received")
            .wait()
            .expect("deletes");
        world.turns_to_rest();
        let [(bare, taken), kept, deleted] =
            <[_; 3]>::try_from(told(&received)).expect("the puts and the delete arrive");
        assert_eq!(bare, "PUT bare");
        let taken = taken.expect("a bare put is stamped by the node that receives it");
        let id: uhlc::ID = reader.zid().into();
        assert_eq!(*taken.get_id(), id, "stamped by the receiving node's clock");
        assert_eq!(kept, ("PUT given".to_owned(), Some(given)));
        assert_eq!(deleted, ("DELETE ".to_owned(), None));
    });
}
