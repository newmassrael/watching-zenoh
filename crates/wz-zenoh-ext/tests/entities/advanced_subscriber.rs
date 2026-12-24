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
// src/advanced_subscriber.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a partial
// derivative and a modified one: what is here are this crate's own tests of that file's names
// and of the behaviour it documents; none of them is upstream's.

//! An advanced subscriber of this crate against a second session: the history it is handed late, a
//! gap in a source's numbers told to its miss listener or recovered from the publisher's cache, the
//! publishers it detects, its own token, and the declarations it refuses. A gap is made by plain puts
//! that carry a source's numbers, as a lost sample leaves one.

use wz_host_test_support::seeds::each_seed;
use zenoh::{
    pubsub::SubscriberUndeclaration, sample::SourceInfo, session::EntityGlobalId,
    test_support::World, Session, Wait,
};
use zenoh_ext::{
    AdvancedPublisherBuilderExt, AdvancedSubscriberBuilderExt, CacheConfig, HistoryConfig,
    MissDetectionConfig, RecoveryConfig,
};

use super::{alone, handed, pair, texts, tokens};

/// A plain put of `payload` on `key` from `writer` that carries number `sn` of `source`, as a
/// numbered publisher's sample does.
fn numbered(writer: &Session, key: &str, source: EntityGlobalId, sn: u32, payload: &str) {
    writer
        .put(key, payload)
        .source_info(SourceInfo::new(source, sn))
        .wait()
        .expect("put");
}

/// A subscriber declared after a publisher's puts is handed what its cache kept, in the order it was
/// put. Turned red by a subscriber that asks for no history, or hands it on as it was answered.
#[test]
fn a_late_subscriber_is_handed_the_publishers_history_in_order() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [writer, reader] = pair(&world);
        let key = "zext/sub/history";
        let publisher = writer
            .declare_publisher(key)
            .cache(CacheConfig::default().max_samples(3))
            .sample_miss_detection(MissDetectionConfig::default())
            .wait()
            .expect("a numbered publisher with a cache is declared");
        for n in 0..4 {
            publisher.put(n.to_string()).wait().expect("put");
        }
        world.turns_to_rest();
        let subscriber = reader
            .declare_subscriber(key)
            .history(HistoryConfig::default())
            .wait()
            .expect("a subscriber with history is declared");
        assert_eq!(texts(&handed(&world, &subscriber)), ["1", "2", "3"]);
        assert_eq!(subscriber.id().zid(), reader.zid());
        assert_eq!(subscriber.key_expr().as_str(), key);
    });
}

/// A subscriber that does not recover hands on past a hole in a source's numbers and tells its miss
/// listener how many are lost. Turned red by a listener told nothing, or of the wrong source.
#[test]
fn a_gap_in_a_sources_numbers_is_told_to_the_miss_listener() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [writer, reader] = pair(&world);
        let key = "zext/sub/miss";
        let subscriber = reader
            .declare_subscriber(key)
            .advanced()
            .wait()
            .expect("an advanced subscriber is declared");
        let misses = subscriber
            .sample_miss_listener()
            .wait()
            .expect("a miss listener is declared");
        world.turns_to_rest();
        let source = EntityGlobalId::new(writer.zid(), 7);
        numbered(&writer, key, source, 0, "0");
        assert_eq!(texts(&handed(&world, &subscriber)), ["0"]);
        assert!(
            misses.try_recv().expect("the listener stands").is_none(),
            "CONTROL: no hole yet"
        );
        numbered(&writer, key, source, 2, "2");
        assert_eq!(texts(&handed(&world, &subscriber)), ["2"]);
        let miss = misses
            .try_recv()
            .expect("the listener stands")
            .expect("the miss is told");
        assert_eq!((miss.source(), miss.nb()), (source, 1));
        misses
            .undeclare()
            .wait()
            .expect("the listener is undeclared");
    });
}

/// A subscriber that recovers asks the publisher's cache for a hole and hands on what filled it
/// before what followed it, and tells no miss. Turned red by a subscriber that hands on past the hole.
#[test]
fn a_gap_is_recovered_from_the_publishers_cache_and_handed_on_in_order() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [writer, reader] = pair(&world);
        let key = "zext/sub/recovered";
        let publisher = writer
            .declare_publisher(key)
            .cache(CacheConfig::default().max_samples(10))
            .sample_miss_detection(MissDetectionConfig::default())
            .wait()
            .expect("a numbered publisher with a cache is declared");
        for n in 0..3 {
            publisher.put(n.to_string()).wait().expect("put");
        }
        world.turns_to_rest();
        let subscriber = reader
            .declare_subscriber(key)
            .recovery(RecoveryConfig::default())
            .wait()
            .expect("a recovering subscriber is declared");
        let misses = subscriber
            .sample_miss_listener()
            .wait()
            .expect("a miss listener is declared");
        world.turns_to_rest();
        numbered(&writer, key, publisher.id(), 0, "0");
        assert_eq!(texts(&handed(&world, &subscriber)), ["0"]);
        numbered(&writer, key, publisher.id(), 2, "2");
        assert_eq!(texts(&handed(&world, &subscriber)), ["1", "2"]);
        assert!(
            misses.try_recv().expect("the listener stands").is_none(),
            "a recovered hole is no miss"
        );
    });
}

/// A subscriber's detection with history is told the token of a publisher that was there before it.
/// Turned red by a detection that asks for no history.
#[test]
fn a_detectable_publisher_is_seen_by_the_subscribers_detection() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [writer, reader] = pair(&world);
        let key = "zext/sub/detect";
        let publisher = writer
            .declare_publisher(key)
            .sample_miss_detection(MissDetectionConfig::default())
            .publisher_detection()
            .wait()
            .expect("a detectable publisher is declared");
        world.turns_to_rest();
        let subscriber = reader
            .declare_subscriber(key)
            .advanced()
            .wait()
            .expect("an advanced subscriber is declared");
        let detected = subscriber
            .detect_publishers()
            .history(true)
            .wait()
            .expect("the detection is declared");
        let told: Vec<String> = handed(&world, &detected)
            .iter()
            .map(|token| token.key_expr().as_str().to_owned())
            .collect();
        assert_eq!(
            told,
            [format!(
                "{key}/@adv/pub/{}/{}/_",
                writer.zid(),
                publisher.id().eid()
            )]
        );
    });
}

/// A detectable subscriber's token names its node and its entity and goes with its undeclaration,
/// which is of upstream's type, the plain subscriber's.
#[test]
fn a_detectable_subscriber_holds_its_token_until_it_is_undeclared() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [writer, reader] = pair(&world);
        let key = "zext/sub/token";
        let subscriber = reader
            .declare_subscriber(key)
            .subscriber_detection()
            .wait()
            .expect("a detectable subscriber is declared");
        world.turns_to_rest();
        assert_eq!(
            tokens(&world, &writer, key),
            [format!(
                "{key}/@adv/sub/{}/{}/_",
                reader.zid(),
                subscriber.id().eid()
            )]
        );
        let undeclaration: SubscriberUndeclaration<()> = subscriber.undeclare();
        undeclaration.wait_callbacks().wait().expect("undeclare");
        world.turns_to_rest();
        assert!(tokens(&world, &writer, key).is_empty());
    });
}

/// A subscriber goes, and its token with it, when its undeclaration is dropped unresolved and when
/// the subscriber itself is; one left in the background stands though its handle went with the
/// declaration. Turned red by an undeclaration that acts only where it is resolved, or a background
/// that drops what it declared.
#[test]
fn a_subscriber_let_go_retracts_and_one_in_the_background_stands() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [writer, reader] = pair(&world);
        let declared = |key: &str| {
            let subscriber = reader
                .declare_subscriber(key.to_owned())
                .subscriber_detection()
                .wait()
                .expect("a detectable subscriber is declared");
            world.turns_to_rest();
            assert_eq!(tokens(&world, &writer, key).len(), 1, "CONTROL: {key}");
            subscriber
        };
        let unresolved = "zext/sub/unresolved";
        drop(declared(unresolved).undeclare());
        world.turns_to_rest();
        assert!(tokens(&world, &writer, unresolved).is_empty());

        let dropped = "zext/sub/let-go";
        drop(declared(dropped));
        world.turns_to_rest();
        assert!(tokens(&world, &writer, dropped).is_empty());

        let standing = "zext/sub/background";
        reader
            .declare_subscriber(standing)
            .subscriber_detection()
            .callback(|_| {})
            .background()
            .wait()
            .expect("a subscriber in the background is declared");
        world.turns_to_rest();
        assert_eq!(tokens(&world, &writer, standing).len(), 1);
    });
}

/// A history of no sample and a declaration on a closed session are refused.
#[test]
fn a_zero_bound_and_a_closed_session_are_refused() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let session = alone(&world, false);
        let error = session
            .declare_subscriber("zext/sub/zero")
            .history(HistoryConfig::default().max_samples(0))
            .wait()
            .expect_err("a depth of zero is refused");
        assert!(
            error
                .to_string()
                .starts_with("max_samples must not be zero"),
            "{error}"
        );
        session.may_end();
        session.close().wait().expect("closes");
        assert!(session
            .declare_subscriber("zext/sub/closed")
            .advanced()
            .wait()
            .is_err());
    });
}
