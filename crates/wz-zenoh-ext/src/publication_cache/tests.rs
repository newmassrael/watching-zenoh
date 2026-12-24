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
// src/publication_cache.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a partial
// derivative and a modified one: what is here are this crate's own tests of that file's names
// and of the behaviour it documents; none of them is upstream's.

//! The publication cache on a session of a simulated world, asked by a second session: the samples
//! it keeps of a key and the keys it keeps, the gets it answers by key, by wild key, by time and
//! under a suffix, the declarations it refuses, and a cache left in the background. What its task
//! does is polled here between the world's turns; that a runtime of the host runs it is
//! `tests/system/`'s.

use std::{pin::Pin, task::Context};

use futures::{future::FusedFuture, FutureExt};
use wz_host_test_support::seeds::each_seed;
use zenoh::{
    query::{ConsolidationMode, QueryTarget, ReplyKeyExpr, TimeExpr},
    test_support::{Node, World},
    time::{Timestamp, TimestampId, NTP64},
};

use super::*;
use crate::SessionExt;

/// Two peers on one link: the first stamps and listens, the second dials it.
fn pair(world: &std::sync::Arc<World>) -> [Node; 2] {
    world.two_peers([
        "timestamping: { enabled: true }",
        "timestamping: { enabled: false }",
    ])
}

/// What a cache's task does, polled by the test.
struct Task(Pin<Box<dyn FusedFuture<Output = ()> + Send>>);

impl Task {
    /// Turn `world` to its rest, let the task take what reached its cache and turn what it answered
    /// to its rest. Whether the task is over.
    fn turned(&mut self, world: &World) -> bool {
        world.turns_to_rest();
        if !self.0.is_terminated() {
            let mut context = Context::from_waker(futures::task::noop_waker_ref());
            let _ = self.0.as_mut().poll(&mut context);
        }
        world.turns_to_rest();
        self.0.is_terminated()
    }
}

/// The cache `builder` declares, and its task for the test to turn.
fn declared<const BACKGROUND: bool>(
    builder: PublicationCacheBuilder<'_, '_, '_, BACKGROUND>,
) -> (PublicationCache, Task) {
    let (cache, serve) = PublicationCache::declared(builder, std::future::pending())
        .expect("a session that stamps is given a cache");
    (cache, Task(Box::pin(serve.fuse())))
}

fn put(world: &World, task: &mut Task, session: &Session, key: &str, payload: &str) {
    session.put(key, payload).wait().expect("put");
    task.turned(world);
}

/// The samples a get of `selector` from `session` is answered with once `task` was turned, in the
/// order they came. `any` accepts replies on keys the selector does not match.
fn asked(
    world: &World,
    task: &mut Task,
    session: &Session,
    selector: &str,
    any: bool,
) -> Vec<Sample> {
    let mut get = session.get(selector).consolidation(ConsolidationMode::None);
    if any {
        get = get.accept_replies(ReplyKeyExpr::Any);
    }
    let replies = get.wait().expect("the get is sent");
    task.turned(world);
    let samples = replies
        .drain()
        .map(|reply| reply.into_result().expect("a reply that is a sample"))
        .collect();
    assert!(replies.is_disconnected(), "the get came to its end");
    samples
}

fn texts(samples: &[Sample]) -> Vec<String> {
    samples
        .iter()
        .map(|sample| sample.payload().try_to_string().expect("text").into_owned())
        .collect()
}

/// The payloads a get of `selector` from `session` that accepts replies on its own keys is answered.
fn said(world: &World, task: &mut Task, session: &Session, selector: &str) -> Vec<String> {
    texts(&asked(world, task, session, selector, false))
}

/// A cache of two samples a key answers a key's last two in the order they were put, a wild key's of
/// each key it matches, and nothing once it is undeclared, when its task is over. Turned red by a
/// cache that keeps the first samples of a key, or a task that outlives its channels.
#[test]
fn a_cache_answers_with_the_last_samples_of_each_key() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [writer, reader] = pair(&world);
        let builder = writer
            .declare_publication_cache("zext/pc/hist/**")
            .history(2);
        let shown = format!("{builder:?}");
        assert!(
            shown.contains("PublicationCacheBuilder")
                && shown.contains("history: 2")
                && shown.contains("background: false"),
            "{shown}"
        );
        let (cache, mut task) = declared(builder);
        assert_eq!(cache.key_expr().as_str(), "zext/pc/hist/**");
        assert!(format!("{cache:?}").contains("PublicationCache"));
        for (key, payload) in [
            ("zext/pc/hist/a", "1"),
            ("zext/pc/hist/a", "2"),
            ("zext/pc/hist/a", "3"),
            ("zext/pc/hist/b", "4"),
        ] {
            put(&world, &mut task, &writer, key, payload);
        }
        // The keys of a cache are met in no order; the samples of one are in theirs.
        let mut all = said(&world, &mut task, &reader, "zext/pc/hist/**");
        all.sort();
        assert_eq!(all, ["2", "3", "4"]);
        assert_eq!(
            said(&world, &mut task, &reader, "zext/pc/hist/a"),
            ["2", "3"]
        );
        let last = asked(&world, &mut task, &reader, "zext/pc/hist/b", false);
        assert_eq!(texts(&last), ["4"]);
        let stamp = last[0].timestamp().expect("a cached sample is stamped");
        assert_eq!(stamp.get_id().to_le_bytes(), writer.zid().to_le_bytes());
        assert!(
            said(&world, &mut task, &reader, "zext/pc/hist/c").is_empty(),
            "a key nothing was put on"
        );
        assert!(!task.turned(&world), "CONTROL: the task stands");
        cache.undeclare().wait().expect("the cache is undeclared");
        assert!(task.turned(&world), "the task ends with its channels");
        assert!(
            said(&world, &mut task, &reader, "zext/pc/hist/**").is_empty(),
            "an undeclared cache answers nothing"
        );
    });
}

/// A key keeps one sample unless told otherwise, and a cache at its limit turns a new key away: the
/// last put takes the first one's place, after the second key's was dropped.
#[test]
fn a_cache_keeps_no_more_keys_than_its_limit() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [writer, reader] = pair(&world);
        let (_cache, mut task) = declared(
            writer
                .declare_publication_cache("zext/pc/limit/**")
                .resources_limit(1),
        );
        for (key, payload) in [
            ("zext/pc/limit/a", "a1"),
            ("zext/pc/limit/b", "b1"),
            ("zext/pc/limit/a", "a2"),
        ] {
            put(&world, &mut task, &writer, key, payload);
        }
        assert_eq!(said(&world, &mut task, &reader, "zext/pc/limit/**"), ["a2"]);
        assert!(said(&world, &mut task, &reader, "zext/pc/limit/b").is_empty());
    });
}

/// A cache with a suffix answers under it alone, on the key the sample was put on, which the
/// suffixed selector does not match.
#[test]
fn a_cache_with_a_suffix_answers_under_it_what_was_put_above_it() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [writer, reader] = pair(&world);
        let key = "zext/pc/sfx/k";
        let under = "zext/pc/sfx/k/hist";
        let (cache, mut task) = declared(
            writer
                .declare_publication_cache(key)
                .queryable_suffix("hist"),
        );
        assert_eq!(cache.key_expr().as_str(), key);
        put(&world, &mut task, &writer, key, "1");
        assert_eq!(
            texts(&asked(&world, &mut task, &reader, under, true)),
            ["1"]
        );
        assert!(
            asked(&world, &mut task, &reader, under, false).is_empty(),
            "a get that accepts replies on its own key alone"
        );
        assert!(
            asked(&world, &mut task, &reader, key, true).is_empty(),
            "the queryable stands under the suffix alone"
        );
    });
}

/// A time range is read against the stamp of each sample, on the path of a key and on that of a wild
/// one. Turned red by a path that asks the range nothing.
#[test]
fn a_cache_answers_a_time_range_with_the_samples_inside_it() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [writer, reader] = pair(&world);
        let key = "zext/pc/time/k";
        let (_cache, mut task) = declared(writer.declare_publication_cache(key).history(2));
        // Stamps a second apart, which the node's clock, the host's, has no part in.
        let id = TimestampId::try_from(&[0x07u8][..]).expect("an id");
        let [first, second] = [1, 2].map(|second| {
            let stamp = NTP64(second << 32);
            writer
                .put(key, second.to_string())
                .timestamp(Timestamp::new(stamp, id))
                .wait()
                .expect("put");
            task.turned(&world);
            TimeExpr::Fixed(stamp.to_system_time())
        });
        assert_eq!(said(&world, &mut task, &reader, key), ["1", "2"], "CONTROL");
        for key in [key, "zext/pc/time/*"] {
            for (range, inside) in [
                (format!("[{first}..{second}]"), &["1", "2"][..]),
                (format!("[{first}..{second}["), &["1"][..]),
                (format!("]{first}..]"), &["2"][..]),
                (format!("[..{first}["), &[][..]),
            ] {
                assert_eq!(
                    said(&world, &mut task, &reader, &format!("{key}?_time={range}")),
                    inside,
                    "{key}: {range}"
                );
            }
        }
    });
}

/// A session without a clock is given no cache, in upstream's words. The CONTROL is the same
/// declaration on a session that stamps.
#[test]
fn a_cache_is_refused_a_session_that_stamps_nothing() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [writer, reader] = pair(&world);
        let refused = reader
            .declare_publication_cache("zext/pc/clock")
            .wait()
            .expect_err("a session without a clock is given no cache");
        assert!(
            refused
                .to_string()
                .contains("the 'timestamping' setting must be enabled"),
            "{refused}"
        );
        declared(writer.declare_publication_cache("zext/pc/clock"));
    });
}

#[test]
fn a_cache_is_refused_a_key_or_a_suffix_that_is_no_key_expression() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [writer, _reader] = pair(&world);
        writer
            .declare_publication_cache("zext//pc")
            .wait()
            .expect_err("a key with an empty chunk");
        let refused = writer
            .declare_publication_cache("zext/pc/bad")
            .queryable_suffix("a//b")
            .wait()
            .expect_err("a suffix with an empty chunk");
        assert!(
            refused
                .to_string()
                .contains("Invalid key expression for queryable_suffix"),
            "{refused}"
        );
    });
}

/// A cache in the background answers though its handle went with its declaration, and one that is
/// not ends with its handle. Turned red by a background that leaves the subscriber or the queryable
/// to the handle.
#[test]
fn a_cache_in_the_background_outlives_its_handle() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [writer, reader] = pair(&world);
        let key = "zext/pc/bg/k";
        let builder = writer.declare_publication_cache(key).background();
        assert!(format!("{builder:?}").contains("background: true"));
        let (handle, mut task) = declared(builder);
        drop(handle);
        put(&world, &mut task, &writer, key, "1");
        assert_eq!(said(&world, &mut task, &reader, key), ["1"]);

        let (handle, mut task) = declared(writer.declare_publication_cache("zext/pc/held/k"));
        assert!(!task.turned(&world), "CONTROL: the task stands");
        drop(handle);
        assert!(task.turned(&world), "the task ends with its handle");
    });
}

#[test]
fn a_cache_of_its_own_sessions_origin_answers_no_other_session() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [writer, reader] = pair(&world);
        let key = "zext/pc/local/k";
        let (_cache, mut task) = declared(
            writer
                .declare_publication_cache(key)
                .queryable_allowed_origin(Locality::SessionLocal),
        );
        put(&world, &mut task, &writer, key, "1");
        assert_eq!(said(&world, &mut task, &writer, key), ["1"]);
        assert!(said(&world, &mut task, &reader, key).is_empty());
    });
}

/// A get of the complete queryables is answered by the cache that says it is complete and not by the
/// one that says it is not, each of which answers a get of its best match.
#[test]
fn a_complete_cache_answers_a_get_of_the_complete_queryables() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [writer, reader] = pair(&world);
        for (key, complete) in [("zext/pc/complete/k", true), ("zext/pc/partial/k", false)] {
            let (_cache, mut task) = declared(
                writer
                    .declare_publication_cache(key)
                    .queryable_complete(complete),
            );
            put(&world, &mut task, &writer, key, "1");
            assert_eq!(said(&world, &mut task, &reader, key), ["1"], "CONTROL");
            let replies = reader
                .get(key)
                .target(QueryTarget::AllComplete)
                .wait()
                .expect("the get is sent");
            task.turned(&world);
            assert_eq!(replies.drain().count(), usize::from(complete), "{key}");
            assert!(replies.is_disconnected(), "the get came to its end");
        }
    });
}
