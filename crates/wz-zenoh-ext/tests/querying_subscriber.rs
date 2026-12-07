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
// src/querying_subscriber.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a
// partial derivative and a modified one: what is here are this crate's own tests of that file's
// names and of the behaviour it documents; none of them is upstream's.

//! The querying and the fetching subscribers of this crate on a session, against a publication
//! cache of a second session over a loopback link: the history each is handed at its declaration
//! and at a later fetch, before what is published; the selector, the replies and the origin it was
//! told; the declarations it refuses; a subscriber left in the background; and a plain subscriber
//! forwarded into a sink.

#![cfg(feature = "unstable")]
#![allow(deprecated)]

use std::{
    future::Future,
    pin::pin,
    sync::mpsc,
    task::Context,
    time::{Duration, Instant},
};

use wz_runtime_tokio_test_support::unbound_unautoselected;
use zenoh::{
    handlers::{FifoChannel, FifoChannelHandler},
    query::{ConsolidationMode, QueryTarget, Reply, ReplyKeyExpr},
    sample::{Locality, Sample},
    Config, Result as ZResult, Session, Wait,
};
use zenoh_ext::{PublicationCache, SessionExt, SubscriberBuilderExt, SubscriberForward};

/// A peer that looks for nobody, listening on `listen` or dialling `connect`, with a node clock
/// when `stamping` says so.
fn peer(listen: Option<u16>, connect: Option<u16>, stamping: bool) -> Session {
    let endpoints = |port: Option<u16>| {
        port.map(|port| format!("\"tcp/127.0.0.1:{port}\""))
            .unwrap_or_default()
    };
    let config = Config::from_json5(&format!(
        r#"{{ mode: "peer",
              listen: {{ endpoints: [{}] }},
              connect: {{ endpoints: [{}] }},
              scouting: {{ multicast: {{ enabled: false }} }},
              timestamping: {{ enabled: {stamping} }} }}"#,
        endpoints(listen),
        endpoints(connect),
    ))
    .expect("a configuration zenoh reads");
    zenoh::open(config).wait().expect("the peer opens")
}

/// Two peers on one link: the first stamps and listens, the second dials it.
fn pair() -> (Session, Session) {
    let port = unbound_unautoselected();
    let writer = peer(Some(port), None, true);
    let reader = peer(None, Some(port), false);
    (writer, reader)
}

/// What `probe` answers once it answers `Some`, asked until it does or ten seconds passed: the
/// link and the declarations reach the other side in their own time.
fn until<T>(what: &str, mut probe: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(found) = probe() {
            return found;
        }
        assert!(Instant::now() < deadline, "{what} never came");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn text(sample: &Sample) -> String {
    sample.payload().try_to_string().expect("text").into_owned()
}

/// The next sample `samples` is handed, within five seconds.
fn next(samples: &FifoChannelHandler<Sample>) -> Sample {
    samples
        .recv_timeout(Duration::from_secs(5))
        .expect("the subscriber stands")
        .expect("a sample arrives")
}

/// The replies a get of `selector` from `session` is answered with that are samples; a get that
/// accepts replies on any key and keeps every sample.
fn answered(session: &Session, selector: &str) -> usize {
    session
        .get(selector)
        .consolidation(ConsolidationMode::None)
        .accept_replies(ReplyKeyExpr::Any)
        .timeout(Duration::from_secs(2))
        .wait()
        .expect("the get is sent")
        .iter()
        .filter(|reply| reply.result().is_ok())
        .count()
}

/// A cache on `key` of `writer` that holds the samples "1" to `count`, once `reader` is answered
/// them.
fn cached(writer: &Session, reader: &Session, key: &str, count: usize) -> PublicationCache {
    let cache = writer
        .declare_publication_cache(key)
        .history(count)
        .wait()
        .expect("a session that stamps is given a cache");
    for n in 1..=count {
        writer.put(key, n.to_string()).wait().expect("put");
    }
    until("the cache's samples", || {
        (answered(reader, key) == count).then_some(())
    });
    cache
}

/// A fetch of `key` from `session`: every reply of a get that keeps every sample is handed to
/// `hand`.
fn get_into(session: &Session, key: &str, hand: Box<dyn Fn(Reply) + Send + Sync>) -> ZResult<()> {
    session
        .get(key)
        .consolidation(ConsolidationMode::None)
        .timeout(Duration::from_secs(2))
        .callback(hand)
        .wait()
}

/// `payload` put on `key` by `writer` until `samples` is handed a sample, which is answered: the
/// subscription reaches the writer in its own time.
fn first_after_put(
    writer: &Session,
    key: &str,
    payload: &str,
    samples: &FifoChannelHandler<Sample>,
) -> Sample {
    until("a sample after the put", || {
        writer.put(key, payload).wait().expect("put");
        samples
            .recv_timeout(Duration::from_millis(100))
            .expect("the subscriber stands")
    })
}

#[test]
fn a_querying_subscriber_is_handed_the_history_then_what_is_published() {
    let (writer, reader) = pair();
    let key = "zext/qs/hist";
    let _cache = cached(&writer, &reader, key, 3);
    let builder = reader.declare_subscriber(key).querying();
    let shown = format!("{builder:?}");
    assert!(
        shown.contains("QueryingSubscriberBuilder") && shown.contains("background: false"),
        "{shown}"
    );
    let mut subscriber = builder.wait().expect("a querying subscriber is declared");
    assert_eq!(subscriber.key_expr().as_str(), key);
    assert!(format!("{subscriber:?}").contains("FetchingSubscriber"));
    for n in 1..=3 {
        assert_eq!(
            text(&next(&subscriber)),
            n.to_string(),
            "the history in the order it was put"
        );
    }
    assert_eq!(
        text(&first_after_put(&writer, key, "live", &subscriber)),
        "live"
    );
    let receiver: &mut FifoChannelHandler<Sample> = &mut subscriber;
    assert!(
        !receiver.is_disconnected(),
        "the subscriber lends its receiver"
    );
}

#[test]
fn a_querying_subscriber_asks_the_selector_and_accepts_the_replies_it_was_told() {
    let (writer, reader) = pair();
    let key = "zext/qs/sel/k";
    let selector = "zext/qs/sel/k/hist";
    let _cache = writer
        .declare_publication_cache(key)
        .queryable_suffix("hist")
        .wait()
        .expect("a cache whose queryable stands under a suffix");
    writer.put(key, "kept").wait().expect("put");
    until("the sample under the suffix", || {
        (answered(&reader, selector) == 1).then_some(())
    });
    let told = reader
        .declare_subscriber(key)
        .querying()
        .query_selector(selector)
        .query_accept_replies(ReplyKeyExpr::Any)
        .query_target(QueryTarget::All)
        .query_consolidation(ConsolidationMode::None)
        .query_timeout(Duration::from_secs(5))
        .with(FifoChannel::new(8))
        .wait()
        .expect("a querying subscriber that asks under the suffix");
    assert_eq!(text(&next(&told)), "kept");
    // The same selector with the replies a get accepts unless told otherwise: the cache answers
    // on the key the sample was put on, which the selector does not match, so nothing is fetched.
    let matching = reader
        .declare_subscriber(key)
        .querying()
        .query_selector(selector)
        .wait()
        .expect("a querying subscriber that accepts replies on its selector alone");
    assert_eq!(
        text(&first_after_put(&writer, key, "live", &matching)),
        "live"
    );
}

#[test]
fn a_fetching_subscriber_merges_what_each_fetch_brought() {
    let (writer, reader) = pair();
    let key = "zext/fs/again";
    let _cache = cached(&writer, &reader, key, 2);
    let builder = reader
        .declare_subscriber(key)
        .fetching(|hand| get_into(&reader, key, hand));
    let shown = format!("{builder:?}");
    assert!(
        shown.contains("FetchingSubscriberBuilder") && shown.contains("background: false"),
        "{shown}"
    );
    let subscriber = builder.wait().expect("a fetching subscriber is declared");
    assert_eq!(text(&next(&subscriber)), "1");
    assert_eq!(text(&next(&subscriber)), "2");
    subscriber
        .fetch(|hand| get_into(&reader, key, hand))
        .wait()
        .expect("a second fetch");
    assert_eq!(text(&next(&subscriber)), "1", "the history, fetched again");
    assert_eq!(text(&next(&subscriber)), "2");
    let failed = subscriber
        .fetch(|_hand: Box<dyn Fn(Reply) + Send + Sync>| -> ZResult<()> { Err("no route".into()) })
        .wait()
        .expect_err("a fetch answers its function's error");
    assert_eq!(failed.to_string(), "no route");
    assert_eq!(
        text(&first_after_put(&writer, key, "live", &subscriber)),
        "live",
        "a fetch that failed holds nothing back"
    );
}

#[test]
fn a_fetching_subscriber_is_refused_with_its_keys_or_its_fetchs_error() {
    let (_writer, reader) = pair();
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
}

#[test]
fn a_reply_that_is_an_error_is_handed_to_no_one() {
    let (writer, reader) = pair();
    let key = "zext/fs/err";
    let _queryable = writer
        .declare_queryable(key)
        .callback(|query| {
            query
                .reply_err("refused")
                .wait()
                .expect("the error is sent");
        })
        .wait()
        .expect("a queryable that answers an error");
    until("the queryable's error", || {
        reader
            .get(key)
            .timeout(Duration::from_secs(2))
            .wait()
            .expect("the get is sent")
            .iter()
            .any(|reply| reply.result().is_err())
            .then_some(())
    });
    let subscriber = reader
        .declare_subscriber(key)
        .querying()
        .wait()
        .expect("a querying subscriber is declared");
    assert_eq!(
        text(&first_after_put(&writer, key, "live", &subscriber)),
        "live"
    );
}

#[test]
fn a_subscriber_of_remote_origin_is_handed_no_put_of_its_own_session() {
    let (writer, reader) = pair();
    let key = "zext/qs/origin";
    let querying = reader
        .declare_subscriber(key)
        .querying()
        .allowed_origin(Locality::Remote)
        .query_timeout(Duration::from_millis(500))
        .wait()
        .expect("a querying subscriber of remote origin");
    let fetching = reader
        .declare_subscriber(key)
        .fetching(|hand| get_into(&reader, key, hand))
        .allowed_origin(Locality::Remote)
        .wait()
        .expect("a fetching subscriber of remote origin");
    reader.put(key, "own").wait().expect("put");
    assert_eq!(
        text(&first_after_put(&writer, key, "remote", &querying)),
        "remote"
    );
    assert_eq!(text(&next(&fetching)), "remote");
}

#[test]
fn an_undeclared_or_dropped_querying_subscriber_no_longer_matches_a_publisher() {
    let (writer, reader) = pair();
    let key = "zext/qs/undeclare";
    let publisher = writer
        .declare_publisher(key)
        .wait()
        .expect("a publisher is declared");
    let matching = || {
        publisher
            .matching_status()
            .wait()
            .expect("the publisher's matching status")
            .matching()
    };
    let declare = || {
        reader
            .declare_subscriber(key)
            .querying()
            .query_timeout(Duration::from_millis(500))
            .wait()
            .expect("a querying subscriber is declared")
    };
    let undeclared = declare();
    until("the subscriber matches", || matching().then_some(()));
    undeclared
        .undeclare()
        .wait()
        .expect("the subscriber is undeclared");
    until("the undeclared subscriber no longer matches", || {
        (!matching()).then_some(())
    });
    let dropped = declare();
    until("the second subscriber matches", || matching().then_some(()));
    drop(dropped);
    until("the dropped subscriber no longer matches", || {
        (!matching()).then_some(())
    });
}

#[test]
fn subscribers_in_the_background_stand_after_their_builders_resolved() {
    let (writer, reader) = pair();
    let key = "zext/qs/bg";
    let (querying_tx, querying_rx) = mpsc::channel();
    reader
        .declare_subscriber(key)
        .querying()
        .query_timeout(Duration::from_millis(500))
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
    let (querying, fetching) = until("a put handed to both subscribers", || {
        writer.put(key, "live").wait().expect("put");
        let querying = querying_rx.recv_timeout(Duration::from_millis(100)).ok()?;
        let fetching = fetching_rx.recv_timeout(Duration::from_millis(100)).ok()?;
        Some((querying, fetching))
    });
    assert_eq!(querying, "live");
    assert_eq!(fetching, (1, "live".to_string()));
}

#[test]
fn a_subscriber_is_forwarded_into_a_sink() {
    let (_writer, reader) = pair();
    let key = "zext/forward";
    let mut subscriber = reader
        .declare_subscriber(key)
        .wait()
        .expect("a subscriber is declared");
    reader.put(key, "a").wait().expect("put");
    reader.put(key, "b").wait().expect("put");
    let mut sunk: Vec<Sample> = Vec::new();
    let mut context = Context::from_waker(futures::task::noop_waker_ref());
    until("both samples in the sink", || {
        {
            let mut forward = pin!(subscriber.forward(&mut sunk));
            assert!(
                forward.as_mut().poll(&mut context).is_pending(),
                "the subscriber's stream has not ended"
            );
        }
        (sunk.len() == 2).then_some(())
    });
    assert_eq!(sunk.iter().map(text).collect::<Vec<_>>(), ["a", "b"]);
}
