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
// src/querying_subscriber.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a partial
// derivative and a modified one: what is here are this crate's own tests of that file's names
// and of the behaviour it documents; none of them is upstream's.

//! The querying and the fetching subscribers of this crate on a session, against a second session
//! that answers a history: what each is handed at its declaration and at a later fetch, before what
//! is published; the selector, the replies and the origin it was told; the declarations it refuses; a
//! subscriber left in the background; and a plain subscriber forwarded into a sink.

#![allow(deprecated)]

use std::{
    future::Future,
    pin::pin,
    sync::{mpsc, Arc, Mutex},
    task::Context,
};

use wz_host_test_support::seeds::each_seed;
use zenoh::{
    handlers::{FifoChannel, FifoChannelHandler},
    query::{ConsolidationMode, QueryTarget, Queryable, Reply, ReplyKeyExpr},
    sample::{Locality, Sample},
    test_support::World,
    time::{Timestamp, TimestampId, NTP64},
    Result as ZResult, Session, Wait,
};
use zenoh_ext::{SubscriberBuilderExt, SubscriberForward};

use super::{handed, pair, text, texts};

/// A queryable of `writer` on `key` that answers the samples "1" to `count`, each stamped a second
/// after the one before it and the latest first: the order they were made in is their stamps'.
fn history(writer: &Session, key: &'static str, count: u8) -> Queryable<()> {
    let id = TimestampId::try_from(&[0x07u8][..]).expect("an id");
    writer
        .declare_queryable(key)
        .callback(move |query| {
            for n in (1..=count).rev() {
                query
                    .reply(key, n.to_string())
                    .timestamp(Timestamp::new(NTP64(u64::from(n) << 32), id))
                    .wait()
                    .expect("the sample is answered");
            }
        })
        .wait()
        .expect("a queryable is declared")
}

/// A fetch of `key` from `session`: every reply of a get that keeps every sample is handed to
/// `hand`.
fn get_into(session: &Session, key: &str, hand: Box<dyn Fn(Reply) + Send + Sync>) -> ZResult<()> {
    session
        .get(key)
        .consolidation(ConsolidationMode::None)
        .callback(hand)
        .wait()
}

/// A querying subscriber is handed the history in the order it was made and then what was put while
/// its query ran, and what is put after as it comes. Turned red by a subscriber that hands a sample
/// on as it comes while its query runs, or a merge that keeps the order of the answers.
#[test]
fn a_querying_subscriber_is_handed_the_history_then_what_is_published() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [writer, reader] = pair(&world);
        let key = "zext/qs/hist";
        let _history = history(&writer, key, 3);
        world.turns_to_rest();
        let builder = reader.declare_subscriber(key).querying();
        let shown = format!("{builder:?}");
        assert!(
            shown.contains("QueryingSubscriberBuilder") && shown.contains("background: false"),
            "{shown}"
        );
        let mut subscriber = builder.wait().expect("a querying subscriber is declared");
        assert_eq!(subscriber.key_expr().as_str(), key);
        assert!(format!("{subscriber:?}").contains("FetchingSubscriber"));
        reader.put(key, "beside").wait().expect("put");
        assert!(
            subscriber.is_empty(),
            "a put beside the query waits for its end"
        );
        assert_eq!(
            texts(&handed(&world, &subscriber)),
            ["1", "2", "3", "beside"]
        );
        writer.put(key, "live").wait().expect("put");
        assert_eq!(texts(&handed(&world, &subscriber)), ["live"]);
        let receiver: &mut FifoChannelHandler<Sample> = &mut subscriber;
        assert!(
            !receiver.is_disconnected(),
            "the subscriber lends its receiver"
        );
    });
}

/// What comes with no timestamp while a query runs is held with the time it came, by the clock of
/// the session, here the world's. CONTROL: the node that put it holds no clock. Turned red by a
/// time read off the host's clock.
#[test]
fn an_unstamped_sample_beside_a_query_is_held_with_the_time_it_came() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [writer, reader] = pair(&world);
        let key = "zext/qs/unstamped";
        let _history = history(&writer, key, 1);
        world.turns_to_rest();
        let subscriber = reader
            .declare_subscriber(key)
            .querying()
            .wait()
            .expect("a querying subscriber is declared");
        let at = world.wall_time();
        reader.put(key, "beside").wait().expect("put");
        let samples = handed(&world, &subscriber);
        assert_eq!(texts(&samples), ["1", "beside"]);
        let stamp = samples[1].timestamp().expect("it is held with a time");
        assert_eq!(stamp.get_id().to_le_bytes(), reader.zid().to_le_bytes());
        let time = *stamp.get_time();
        assert!(at <= time && time <= world.wall_time(), "{time:?}");
    });
}

/// A querying subscriber asks the selector it was told and takes the replies it was told to: an
/// answer on a key the selector does not match reaches one that accepts any key, and is refused at
/// the queryable for one that accepts its selector's alone. Turned red by a builder that drops
/// either.
#[test]
fn a_querying_subscriber_asks_the_selector_and_accepts_the_replies_it_was_told() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [writer, reader] = pair(&world);
        let key = "zext/qs/sel/k";
        let selector = "zext/qs/sel/k/hist";
        let answers = Arc::new(Mutex::new(Vec::new()));
        let _history = writer
            .declare_queryable(selector)
            .callback({
                let answers = Arc::clone(&answers);
                move |query| {
                    let taken = query.reply(key, "kept").wait().is_ok();
                    answers.lock().expect("no callback panicked").push(taken);
                }
            })
            .wait()
            .expect("a queryable under a suffix is declared");
        world.turns_to_rest();
        let told = reader
            .declare_subscriber(key)
            .querying()
            .query_selector(selector)
            .query_accept_replies(ReplyKeyExpr::Any)
            .query_target(QueryTarget::All)
            .query_consolidation(ConsolidationMode::None)
            .with(FifoChannel::new(8))
            .wait()
            .expect("a querying subscriber that asks under the suffix");
        assert_eq!(texts(&handed(&world, &told)), ["kept"]);
        let matching = reader
            .declare_subscriber(key)
            .querying()
            .query_selector(selector)
            .wait()
            .expect("a querying subscriber that accepts replies on its selector alone");
        assert!(handed(&world, &matching).is_empty());
        assert_eq!(
            *answers.lock().expect("no callback panicked"),
            [true, false]
        );
        writer.put(key, "live").wait().expect("put");
        assert_eq!(texts(&handed(&world, &matching)), ["live"]);
    });
}

/// Each fetch of a fetching subscriber brings the history again, and one that fails answers its
/// function's error and holds nothing back. Turned red by a failed fetch counted as one that runs.
#[test]
fn a_fetching_subscriber_merges_what_each_fetch_brought() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [writer, reader] = pair(&world);
        let key = "zext/fs/again";
        let _history = history(&writer, key, 2);
        world.turns_to_rest();
        let builder = reader
            .declare_subscriber(key)
            .fetching(|hand| get_into(&reader, key, hand));
        let shown = format!("{builder:?}");
        assert!(
            shown.contains("FetchingSubscriberBuilder") && shown.contains("background: false"),
            "{shown}"
        );
        let subscriber = builder.wait().expect("a fetching subscriber is declared");
        assert_eq!(texts(&handed(&world, &subscriber)), ["1", "2"]);
        subscriber
            .fetch(|hand| get_into(&reader, key, hand))
            .wait()
            .expect("a second fetch");
        assert_eq!(
            texts(&handed(&world, &subscriber)),
            ["1", "2"],
            "the history, fetched again"
        );
        let failed = subscriber
            .fetch(|_hand: Box<dyn Fn(Reply) + Send + Sync>| -> ZResult<()> {
                Err("no route".into())
            })
            .wait()
            .expect_err("a fetch answers its function's error");
        assert_eq!(failed.to_string(), "no route");
        writer.put(key, "live").wait().expect("put");
        assert_eq!(texts(&handed(&world, &subscriber)), ["live"]);
    });
}

#[test]
fn a_fetching_subscriber_is_refused_with_its_keys_or_its_fetchs_error() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [_writer, reader] = pair(&world);
        reader
            .declare_subscriber("zext//bad")
            .querying()
            .wait()
            .expect_err("a key with an empty chunk");
        reader
            .declare_subscriber("zext/fs/refused")
            .querying()
            .query_selector("zext//bad")
            .wait()
            .expect_err("a selector with an empty chunk");
        let refused = reader
            .declare_subscriber("zext/fs/refused")
            .fetching(|_hand: Box<dyn Fn(Reply) + Send + Sync>| -> ZResult<()> {
                Err("no route".into())
            })
            .wait()
            .expect_err("a first fetch that fails");
        assert_eq!(refused.to_string(), "no route");
    });
}

/// A reply that is an error is handed to no one, and ends the query as a sample does. Turned red by
/// a fetch that hands on what a reply holds without asking which it is.
#[test]
fn a_reply_that_is_an_error_is_handed_to_no_one() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [writer, reader] = pair(&world);
        let key = "zext/fs/err";
        let asked = Arc::new(Mutex::new(0));
        let _queryable = writer
            .declare_queryable(key)
            .callback({
                let asked = Arc::clone(&asked);
                move |query| {
                    query
                        .reply_err("refused")
                        .wait()
                        .expect("the error is sent");
                    *asked.lock().expect("no callback panicked") += 1;
                }
            })
            .wait()
            .expect("a queryable that answers an error");
        world.turns_to_rest();
        let subscriber = reader
            .declare_subscriber(key)
            .querying()
            .wait()
            .expect("a querying subscriber is declared");
        assert!(handed(&world, &subscriber).is_empty());
        assert_eq!(*asked.lock().expect("no callback panicked"), 1, "CONTROL");
        writer.put(key, "live").wait().expect("put");
        assert_eq!(texts(&handed(&world, &subscriber)), ["live"]);
    });
}

/// A querying and a fetching subscriber of remote origin are handed another session's put and none
/// of their own. Turned red by a builder that drops the origin.
#[test]
fn a_subscriber_of_remote_origin_is_handed_no_put_of_its_own_session() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [writer, reader] = pair(&world);
        let key = "zext/qs/origin";
        let querying = reader
            .declare_subscriber(key)
            .querying()
            .allowed_origin(Locality::Remote)
            .wait()
            .expect("a querying subscriber of remote origin");
        let fetching = reader
            .declare_subscriber(key)
            .fetching(|hand| get_into(&reader, key, hand))
            .allowed_origin(Locality::Remote)
            .wait()
            .expect("a fetching subscriber of remote origin");
        world.turns_to_rest();
        reader.put(key, "own").wait().expect("put");
        writer.put(key, "remote").wait().expect("put");
        assert_eq!(texts(&handed(&world, &querying)), ["remote"]);
        assert_eq!(texts(&handed(&world, &fetching)), ["remote"]);
    });
}

/// A publisher of another session matches a querying subscriber while it stands, and no longer once
/// it is undeclared or dropped.
#[test]
fn an_undeclared_or_dropped_querying_subscriber_no_longer_matches_a_publisher() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [writer, reader] = pair(&world);
        let key = "zext/qs/undeclare";
        let publisher = writer
            .declare_publisher(key)
            .wait()
            .expect("a publisher is declared");
        let matching = || {
            world.turns_to_rest();
            publisher
                .matching_status()
                .wait()
                .expect("the publisher's matching status")
                .matching()
        };
        let declared = || {
            reader
                .declare_subscriber(key)
                .querying()
                .wait()
                .expect("a querying subscriber is declared")
        };
        assert!(!matching(), "CONTROL: no subscriber yet");
        let undeclared = declared();
        assert!(matching());
        undeclared
            .undeclare()
            .wait()
            .expect("the subscriber is undeclared");
        assert!(!matching(), "undeclared");
        let dropped = declared();
        assert!(matching());
        drop(dropped);
        assert!(!matching(), "dropped");
    });
}

/// A querying and a fetching subscriber left in the background are handed what is put after their
/// builders resolved, though no handle of them is left.
#[test]
fn subscribers_in_the_background_stand_after_their_builders_resolved() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [writer, reader] = pair(&world);
        let key = "zext/qs/bg";
        let (querying_tx, querying_rx) = mpsc::channel();
        reader
            .declare_subscriber(key)
            .querying()
            .callback(move |sample: Sample| {
                let _ = querying_tx.send(text(&sample));
            })
            .background()
            .wait()
            .expect("a querying subscriber in the background");
        let (fetching_tx, fetching_rx) = mpsc::channel();
        let mut handed = 0usize;
        reader
            .declare_subscriber(key)
            .fetching(|hand| get_into(&reader, key, hand))
            .callback_mut(move |sample: Sample| {
                handed += 1;
                let _ = fetching_tx.send((handed, text(&sample)));
            })
            .background()
            .wait()
            .expect("a fetching subscriber in the background");
        world.turns_to_rest();
        writer.put(key, "live").wait().expect("put");
        world.turns_to_rest();
        assert_eq!(querying_rx.try_iter().collect::<Vec<_>>(), ["live"]);
        assert_eq!(
            fetching_rx.try_iter().collect::<Vec<_>>(),
            [(1, "live".to_string())]
        );
    });
}

/// A subscriber forwarded into a sink hands it every sample, and the forward ends no sooner than
/// the subscriber's stream.
#[test]
fn a_subscriber_is_forwarded_into_a_sink() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [_writer, reader] = pair(&world);
        let key = "zext/forward";
        let mut subscriber = reader
            .declare_subscriber(key)
            .wait()
            .expect("a subscriber is declared");
        reader.put(key, "a").wait().expect("put");
        reader.put(key, "b").wait().expect("put");
        world.turns_to_rest();
        let mut sunk: Vec<Sample> = Vec::new();
        let mut context = Context::from_waker(futures::task::noop_waker_ref());
        assert!(
            pin!(subscriber.forward(&mut sunk))
                .poll(&mut context)
                .is_pending(),
            "the subscriber's stream has not ended"
        );
        assert_eq!(texts(&sunk), ["a", "b"]);
    });
}
