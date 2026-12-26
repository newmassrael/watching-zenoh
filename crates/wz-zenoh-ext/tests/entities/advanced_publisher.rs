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
// src/advanced_publisher.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a partial
// derivative and a modified one: what is here are this crate's own tests of that file's names
// and of the behaviour it documents; none of them is upstream's.

//! An advanced publisher of this crate against a second session: what its cache answers a get with,
//! the token that says it is there, and the declarations it refuses.

#[cfg(feature = "link-history-gate")]
use std::time::Duration;

use wz_host_test_support::seeds::each_seed;
use zenoh::{
    query::{ConsolidationMode, ReplyKeyExpr},
    sample::SampleKind,
    test_support::World,
    time::{Timestamp, TimestampId, NTP64},
    Wait,
};
use zenoh_ext::{AdvancedPublisherBuilderExt, CacheConfig, MissDetectionConfig};

use super::{alone, answered, cached, closed, handed, pair, texts, tokens};

/// A cache of three answers a get with the last three of four puts, in the order they were put, on
/// the publisher's key and stamped by its node. Turned red by a cache that keeps its first samples,
/// or one that answers them unstamped.
#[test]
fn the_cache_answers_a_get_with_its_last_samples_stamped_by_the_publisher() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [writer, reader] = pair(&world);
        let key = "zext/cache/depth";
        let publisher = writer
            .declare_publisher(key)
            .cache(CacheConfig::default().max_samples(3))
            .wait()
            .expect("a cache on a node that stamps is declared");
        for n in 0..4 {
            publisher.put(n.to_string()).wait().expect("put");
        }
        world.turns_to_rest();
        let samples = cached(&world, &reader, key);
        assert_eq!(texts(&samples), ["1", "2", "3"]);
        for sample in &samples {
            assert_eq!(sample.key_expr().as_str(), key);
            let stamp = sample.timestamp().expect("a cached sample is stamped");
            assert_eq!(stamp.get_id().to_le_bytes(), writer.zid().to_le_bytes());
        }
    });
}

/// A publisher that detects misses numbers its samples from zero, and its cache keeps each with its
/// number and the publisher's id. Turned red by a cache that keeps a sample without its source.
#[test]
fn a_numbered_publisher_numbers_what_it_caches_from_zero() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [writer, reader] = pair(&world);
        let key = "zext/cache/numbered";
        let publisher = writer
            .declare_publisher(key)
            .cache(CacheConfig::default().max_samples(3))
            .sample_miss_detection(MissDetectionConfig::default())
            .wait()
            .expect("a numbered publisher is declared");
        for n in 0..4 {
            publisher.put(n.to_string()).wait().expect("put");
        }
        world.turns_to_rest();
        let samples = cached(&world, &reader, key);
        assert_eq!(texts(&samples), ["1", "2", "3"]);
        let numbers: Vec<_> = samples
            .iter()
            .map(|sample| {
                let info = sample
                    .source_info()
                    .expect("a numbered sample says its source");
                assert_eq!(*info.source_id(), publisher.id());
                info.source_sn()
            })
            .collect();
        assert_eq!(numbers, [1, 2, 3]);
    });
}

/// A detectable publisher's token names its node and its entity, and goes with the publisher. Turned
/// red by a publisher that declares none, or one whose undeclaration leaves it.
#[test]
fn a_detectable_publisher_holds_its_token_until_it_goes() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [writer, reader] = pair(&world);
        let key = "zext/token";
        let publisher = writer
            .declare_publisher(key)
            .sample_miss_detection(MissDetectionConfig::default())
            .publisher_detection()
            .wait()
            .expect("a detectable publisher is declared");
        world.turns_to_rest();
        assert_eq!(
            tokens(&world, &reader, key),
            [format!(
                "{key}/@adv/pub/{}/{}/_",
                writer.zid(),
                publisher.id().eid()
            )]
        );
        publisher.undeclare().wait().expect("undeclare");
        world.turns_to_rest();
        assert!(tokens(&world, &reader, key).is_empty());
    });
}

/// A timestamp set on a put's builder is the one the sample arrives with and the cache keeps, as
/// upstream's builder replaces the publisher's stamp with it; the put that sets none arrives with
/// the publisher's stamp. One set to none leaves the publisher unstamped and the cache, whose every
/// sample is stamped, keeps the publisher's stamp; what it arrives with is the node's, which
/// stamps unstamped data where its role stamps (upstream's `treat_timestamp!`), so it is not read.
#[test]
fn a_timestamp_set_on_a_put_is_the_one_it_arrives_and_is_kept_with() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [writer, reader] = pair(&world);
        let key = "zext/given";
        let subscriber = reader.declare_subscriber(key).wait().expect("subscribe");
        world.turns_to_rest();
        let publisher = writer
            .declare_publisher(key)
            .cache(CacheConfig::default().max_samples(3))
            .wait()
            .expect("a cache on a node that stamps is declared");
        let id = TimestampId::try_from(&[0x07u8][..]).expect("an id");
        let given = Timestamp::new(NTP64(42 << 32), id);
        publisher.put("given").timestamp(given).wait().expect("put");
        publisher.put("stamped").wait().expect("put");
        publisher
            .put("unstamped")
            .timestamp(None)
            .wait()
            .expect("put");
        let arrived = handed(&world, &subscriber);
        assert_eq!(texts(&arrived), ["given", "stamped", "unstamped"]);
        assert_eq!(arrived[0].timestamp(), Some(&given));
        let stamped = arrived[1].timestamp().expect("the publisher's stamp");
        assert_eq!(stamped.get_id().to_le_bytes(), writer.zid().to_le_bytes());
        let kept = cached(&world, &reader, key);
        assert_eq!(texts(&kept), ["given", "stamped", "unstamped"]);
        assert_eq!(kept[0].timestamp(), Some(&given));
        assert_eq!(kept[1].timestamp(), Some(stamped));
        let restamped = kept[2].timestamp().expect("the cache keeps a stamp");
        assert_eq!(restamped.get_id().to_le_bytes(), writer.zid().to_le_bytes());
    });
}

/// An advanced publisher is declared to stamp, so on a session whose `entity-timestamp-opt-in` is
/// `on` its put and its delete go out with the publisher's time and a time given to a put goes out
/// as given. The CONTROL is a plain publisher of the same session, whose put that states a time is
/// refused and reaches nobody. Turned red by an advanced publisher whose plain one is declared as
/// any other.
#[test]
fn an_advanced_publisher_stamps_where_a_plain_ones_time_is_refused() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [writer, reader] = world.two_peers([
            r#"timestamping: { enabled: true },
               zext: { policies: { "entity-timestamp-opt-in": "on" } }"#,
            "timestamping: { enabled: false }",
        ]);
        let key = "zext/opted";
        let subscriber = reader.declare_subscriber(key).wait().expect("subscribe");
        world.turns_to_rest();
        let publisher = writer
            .declare_publisher(key)
            .cache(CacheConfig::default().max_samples(3))
            .wait()
            .expect("a cache on a node that stamps is declared");
        let id = TimestampId::try_from(&[0x07u8][..]).expect("an id");
        let given = Timestamp::new(NTP64(42 << 32), id);
        publisher.put("own").wait().expect("put");
        publisher.put("given").timestamp(given).wait().expect("put");
        publisher.delete().wait().expect("delete");
        let plain = writer.declare_publisher(key).wait().expect("declare");
        let refused = plain
            .put("refused")
            .timestamp(given)
            .wait()
            .expect_err("a publisher that is not declared to stamp");
        assert!(
            refused.to_string().contains("entity-timestamp-opt-in"),
            "{refused}"
        );
        let arrived = handed(&world, &subscriber);
        assert_eq!(texts(&arrived), ["own", "given", ""]);
        assert_eq!(arrived[1].timestamp(), Some(&given));
        for sample in [&arrived[0], &arrived[2]] {
            let stamp = sample.timestamp().expect("the publisher's stamp");
            assert_eq!(stamp.get_id().to_le_bytes(), writer.zid().to_le_bytes());
        }
    });
}

/// A timestamp set on a delete's builder is the one the cache keeps the delete with, and one that
/// sets none is kept with the publisher's stamp. Turned red by a cache told of no given stamp.
#[test]
fn a_timestamp_set_on_a_delete_is_the_one_it_is_kept_with() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [writer, reader] = pair(&world);
        let key = "zext/given/delete";
        let publisher = writer
            .declare_publisher(key)
            .cache(CacheConfig::default().max_samples(2))
            .wait()
            .expect("a cache on a node that stamps is declared");
        let id = TimestampId::try_from(&[0x07u8][..]).expect("an id");
        let given = Timestamp::new(NTP64(42 << 32), id);
        publisher.delete().timestamp(given).wait().expect("delete");
        publisher.delete().wait().expect("delete");
        world.turns_to_rest();
        let kept = cached(&world, &reader, key);
        let kinds: Vec<_> = kept.iter().map(|sample| sample.kind()).collect();
        assert_eq!(kinds, [SampleKind::Delete, SampleKind::Delete]);
        assert_eq!(kept[0].timestamp(), Some(&given));
        let stamped = kept[1].timestamp().expect("the publisher's stamp");
        assert_eq!(stamped.get_id().to_le_bytes(), writer.zid().to_le_bytes());
    });
}

/// A publisher on a node that holds no clock stamps what it caches by the time its session reads,
/// here the world's. CONTROL: the node holds none, so a cache sequenced by timestamps is refused
/// (`a_timestamped_cache_on_a_node_that_does_not_stamp_is_refused`). Turned red by a stamp read off
/// the host's clock.
#[test]
fn a_publisher_without_a_node_clock_stamps_by_its_sessions_time() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [reader, writer] = pair(&world);
        let key = "zext/cache/clockless";
        let publisher = writer
            .declare_publisher(key)
            .cache(CacheConfig::default())
            .sample_miss_detection(MissDetectionConfig::default())
            .wait()
            .expect("a numbered cache asks no clock");
        let at = world.wall_time();
        publisher.put("bare").wait().expect("put");
        world.turns_to_rest();
        let kept = cached(&world, &reader, key);
        assert_eq!(texts(&kept), ["bare"]);
        let stamp = kept[0].timestamp().expect("a cached sample is stamped");
        assert_eq!(*stamp.get_time(), at);
        assert_eq!(stamp.get_id().to_le_bytes(), writer.zid().to_le_bytes());
    });
}

/// The `now` of a `_time` range is the time the samples are stamped by: a cache asked for what was
/// put in the last seconds leaves out what is older by the world's time. CONTROL: a range that
/// reaches past the older sample has both. Turned red by a cache that reads `now` off the host's
/// clock, years after either sample.
#[test]
fn the_now_of_a_time_range_is_the_time_the_samples_are_stamped_by() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [writer, reader] = pair(&world);
        let key = "zext/cache/range";
        let publisher = writer
            .declare_publisher(key)
            .cache(CacheConfig::default().max_samples(2))
            .wait()
            .expect("a cache on a node that stamps is declared");
        publisher.put("older").wait().expect("put");
        let later = world.wall_time().as_secs() + 30;
        while world.wall_time().as_secs() < later {
            world.turns_to_rest();
        }
        publisher.put("newer").wait().expect("put");
        for (range, kept) in [
            ("[now(-15s)..]", vec!["newer"]),
            ("[now(-60s)..]", vec!["older", "newer"]),
        ] {
            let replies = reader
                .get(format!("{key}/@adv/**?_time={range}"))
                .consolidation(ConsolidationMode::None)
                .accept_replies(ReplyKeyExpr::Any)
                .wait()
                .expect("the get is sent");
            assert_eq!(texts(&answered(&world, &replies)), kept, "{range}");
        }
    });
}

/// A link that comes up after a gated publisher's declaration takes none of its puts until the cache
/// answered a query that came over it, which opens that link's gate alone, or until the publisher's
/// wait passed. The CONTROL is the link that stood at the declaration, which takes every put. Turned
/// red by a gate the builder does not hand the engine, or an engine built without it (the first put
/// reaches the links that came up later), by an answer that opens no gate or every gate, or by a
/// wait nothing reads.
#[cfg(feature = "link-history-gate")]
#[test]
fn a_link_that_comes_up_later_takes_no_put_until_the_history_was_asked_or_the_wait_passed() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [writer, before] = pair(&world);
        let key = "zext/gate";
        let wait = Duration::from_secs(600);
        let publisher = writer
            .declare_publisher(key)
            .cache(CacheConfig::default().max_samples(4))
            .link_history(wait)
            .wait()
            .expect("the cooperative engine keeps the gate");
        let later = |what| {
            world.opened(
                &format!(
                    r#"{{ mode: "peer", connect: {{ endpoints: ["{}"] }} }}"#,
                    World::locator(0)
                ),
                what,
            )
        };
        let [asking, waiting] = [
            later("a peer opens later"),
            later("another peer opens later"),
        ];
        let [at_before, at_asking, at_waiting] = [&before, &asking, &waiting]
            .map(|node| node.declare_subscriber(key).wait().expect("subscribe"));
        world.turns_to_rest();
        let up_by = world.wall_time().as_secs();
        assert_eq!(world.streams().0, 3, "CONTROL: three links are up");
        let arrived =
            || [&at_before, &at_asking, &at_waiting].map(|samples| texts(&handed(&world, samples)));

        publisher.put("one").wait().expect("put");
        assert_eq!(arrived(), [vec!["one"], vec![], vec![]], "seed {seed:#x}");

        assert_eq!(texts(&cached(&world, &asking, key)), ["one"]);
        publisher.put("two").wait().expect("put");
        assert_eq!(
            arrived(),
            [vec!["two"], vec!["two"], vec![]],
            "seed {seed:#x}: the asking link's gate alone opened"
        );

        let opens = up_by + u32::try_from(wait.as_secs()).expect("seconds") + 1;
        assert!(
            world.wall_time().as_secs() < opens - 60,
            "CONTROL: the wait was not over"
        );
        while world.wall_time().as_secs() < opens {
            world.turns_to_rest();
        }
        publisher.put("three").wait().expect("put");
        assert_eq!(
            arrived(),
            [vec!["three"], vec!["three"], vec!["three"]],
            "seed {seed:#x}: the wait opened the last"
        );
    });
}

/// A cache that sequences by timestamps is refused a node without a clock, in upstream's words. The
/// CONTROL is the numbered cache, which needs none.
#[test]
fn a_timestamped_cache_on_a_node_that_does_not_stamp_is_refused() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let session = alone(&world, false);
        let error = session
            .declare_publisher("zext/refused")
            .cache(CacheConfig::default())
            .wait()
            .expect_err("a node without a clock refuses timestamp sequencing");
        assert!(
            error.to_string().starts_with(
                "Cannot create AdvancedPublisher zext/refused with Sequencing::Timestamp"
            ),
            "{error}"
        );
        session
            .declare_publisher("zext/refused")
            .cache(CacheConfig::default())
            .sample_miss_detection(MissDetectionConfig::default())
            .wait()
            .expect("CONTROL: a numbered cache is declared on a node without a clock");
    });
}

/// A cache of no sample and a declaration on a closed session are refused.
#[test]
fn a_cache_of_no_sample_and_a_closed_session_are_refused() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let session = alone(&world, true);
        let error = session
            .declare_publisher("zext/zero")
            .cache(CacheConfig::default().max_samples(0))
            .wait()
            .expect_err("a depth of zero is refused");
        assert!(
            error
                .to_string()
                .starts_with("max_samples must not be zero"),
            "{error}"
        );
        assert!(closed(&world)
            .declare_publisher("zext/closed")
            .advanced()
            .wait()
            .is_err());
    });
}

/// An advanced publisher's matching status follows the subscribers of its key on another node: none
/// before one is declared, one while it stands, none again once it is undeclared. Turned red by a
/// status that answers from the publisher's own declarations, or one read once.
#[test]
fn an_advanced_publishers_matching_follows_the_subscribers_of_its_key() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [writer, reader] = pair(&world);
        let key = "zext/publisher/matching";
        let publisher = writer
            .declare_publisher(key)
            .cache(CacheConfig::default())
            .wait()
            .expect("an advanced publisher is declared");
        let matching = || {
            world.turns_to_rest();
            publisher
                .matching_status()
                .wait()
                .expect("the publisher's matching status")
                .matching()
        };
        assert!(!matching(), "CONTROL: no subscriber yet");
        let other = reader
            .declare_subscriber("zext/publisher/other")
            .wait()
            .expect("a subscriber of another key is declared");
        assert!(!matching(), "CONTROL: a subscriber of another key");
        let subscriber = reader
            .declare_subscriber(key)
            .wait()
            .expect("a subscriber is declared");
        assert!(matching());
        subscriber
            .undeclare()
            .wait()
            .expect("the subscriber is undeclared");
        assert!(!matching(), "undeclared");
        drop(other);
    });
}
