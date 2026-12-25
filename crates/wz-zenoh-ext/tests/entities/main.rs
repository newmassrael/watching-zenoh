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
// Modified by newmassrael in 2026 for watching-zenoh. Derived from zenoh-ext 1.10.2, file
// src/lib.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a partial
// derivative and a modified one: what is here are this crate's own tests of that crate's names
// and of the behaviour it documents; none of them is upstream's.

//! The entities of this crate over sessions of a simulated world (`zenoh::test_support`): no socket,
//! clock or thread of the host is under them, so what each is handed is read once the world rests, and
//! a run is a function of its seed. The world is the cooperative engine's, so a build that runs the
//! tokio engine has none of these tests.

#![cfg(all(feature = "unstable", not(feature = "engine-tokio")))]

use wz_test_panics as _;

mod advanced_publisher;
mod advanced_subscriber;
mod group;
mod liveliness;
mod querying_subscriber;

use std::sync::Arc;

use zenoh::{
    handlers::FifoChannelHandler,
    query::{ConsolidationMode, Reply, ReplyKeyExpr},
    sample::Sample,
    test_support::{Node, World},
    Session, Wait,
};

/// Two peers on one link: the first stamps and listens, the second dials it.
fn pair(world: &Arc<World>) -> [Node; 2] {
    world.two_peers([
        "timestamping: { enabled: true }",
        "timestamping: { enabled: false }",
    ])
}

/// A peer with no one to talk to, whose node has a clock when `stamping` says so.
fn alone(world: &Arc<World>, stamping: bool) -> Node {
    let at = World::locator(0);
    world.opened(
        &format!(
            r#"{{ mode: "peer",
                  listen: {{ endpoints: ["{at}"] }},
                  timestamping: {{ enabled: {stamping} }} }}"#
        ),
        "a peer opens",
    )
}

/// A session that is closed: a client whose one link was let go of before anything was said on it,
/// which ends its run. (A close asked of a session waits for the thread that drives it, which here
/// is the test's.)
fn closed(world: &Arc<World>) -> Node {
    let at = World::locator(1);
    let listener = world.listener_by_hand(&at);
    let session = world.opened(
        &format!(r#"{{ mode: "client", connect: {{ endpoints: ["{at}"] }} }}"#),
        "a client begins its dial",
    );
    session.may_end();
    drop(listener.next_dial());
    drop(listener);
    world.turns_until("the client's run ends", || session.is_over());
    assert!(session.is_closed(), "CONTROL: its session is closed");
    session
}

/// The samples `replies` were, in the order they came, once the world rests. A get is read to its
/// end: one the world's quiet leaves open lost the end of its answers, and would end by its time.
fn answered(world: &World, replies: &FifoChannelHandler<Reply>) -> Vec<Sample> {
    world.turns_to_rest();
    let samples = replies
        .drain()
        .map(|reply| reply.into_result().expect("a reply that is a sample"))
        .collect();
    assert!(replies.is_disconnected(), "the get came to its end");
    samples
}

/// The samples the cache of a publisher on `key` answers a get from `reader` with.
fn cached(world: &World, reader: &Session, key: &str) -> Vec<Sample> {
    let replies = reader
        .get(format!("{key}/@adv/**"))
        .consolidation(ConsolidationMode::None)
        .accept_replies(ReplyKeyExpr::Any)
        .wait()
        .expect("the get is sent");
    answered(world, &replies)
}

/// The keys of the tokens under `{key}/@adv/` that `session` is told of.
fn tokens(world: &World, session: &Session, key: &str) -> Vec<String> {
    let replies = session
        .liveliness()
        .get(format!("{key}/@adv/**"))
        .wait()
        .expect("the get is sent");
    answered(world, &replies)
        .iter()
        .map(|sample| sample.key_expr().as_str().to_owned())
        .collect()
}

/// What `samples` holds once the world rests, in the order it was handed.
fn handed(world: &World, samples: &FifoChannelHandler<Sample>) -> Vec<Sample> {
    world.turns_to_rest();
    samples.drain().collect()
}

/// The payloads of `samples`, which are text.
fn texts(samples: &[Sample]) -> Vec<String> {
    samples.iter().map(text).collect()
}

fn text(sample: &Sample) -> String {
    sample.payload().try_to_string().expect("text").into_owned()
}
