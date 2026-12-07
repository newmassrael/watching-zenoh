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
// derivative and a modified one: what is here are this crate's own tests of that file's names and
// of the behaviour it documents; none of them is upstream's.

//! The publication cache of this crate on a session that stamps, asked by a second session over a
//! loopback link: the samples it keeps of a key and the keys it keeps, the gets it answers by key,
//! by wild key, by time and under a suffix, the declarations it refuses, and a cache left in the
//! background.

#![cfg(feature = "unstable")]
#![allow(deprecated)]

use std::time::{Duration, Instant};

use wz_runtime_tokio_test_support::unbound_unautoselected;
use zenoh::{
    query::{ConsolidationMode, QueryTarget, ReplyKeyExpr},
    sample::{Locality, Sample},
    Config, Session, Wait,
};
use zenoh_ext::SessionExt;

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

/// The payloads of the samples a get of `selector` from `session` is answered with, in the order
/// they came. `any` accepts replies on keys the selector does not match.
fn asked(session: &Session, selector: &str, any: bool) -> Vec<String> {
    let mut get = session
        .get(selector)
        .consolidation(ConsolidationMode::None)
        .timeout(Duration::from_secs(2));
    if any {
        get = get.accept_replies(ReplyKeyExpr::Any);
    }
    get.wait()
        .expect("the get is sent")
        .iter()
        .filter_map(|reply| reply.result().ok().map(text))
        .collect()
}

#[test]
fn a_cache_answers_with_the_last_samples_of_each_key() {
    let (writer, reader) = pair();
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
    let cache = builder
        .wait()
        .expect("a session that stamps is given a cache");
    assert_eq!(cache.key_expr().as_str(), "zext/pc/hist/**");
    assert!(format!("{cache:?}").contains("PublicationCache"));
    for n in 1..=3 {
        writer
            .put("zext/pc/hist/a", n.to_string())
            .wait()
            .expect("put");
    }
    writer.put("zext/pc/hist/b", "1").wait().expect("put");
    // The link, the queryable and the turns of the cache's task reach the reader in their own time.
    let mut all = until("the cache's three samples", || {
        let got = asked(&reader, "zext/pc/hist/**", false);
        (got.len() == 3).then_some(got)
    });
    all.sort();
    assert_eq!(
        all,
        ["1", "2", "3"],
        "two of the first key, one of the second"
    );
    assert_eq!(
        asked(&reader, "zext/pc/hist/a", false),
        ["2", "3"],
        "a key's last samples in the order they were put"
    );
    assert_eq!(asked(&reader, "zext/pc/hist/b", false), ["1"]);
    assert!(
        asked(&reader, "zext/pc/hist/c", false).is_empty(),
        "a key nothing was put on"
    );
    cache.undeclare().wait().expect("the cache is undeclared");
    assert!(
        asked(&reader, "zext/pc/hist/**", false).is_empty(),
        "an undeclared cache answers nothing"
    );
}

#[test]
fn a_cache_keeps_no_more_keys_than_its_limit() {
    let (writer, reader) = pair();
    let _cache = writer
        .declare_publication_cache("zext/pc/limit/**")
        .resources_limit(1)
        .wait()
        .expect("a cache of one key");
    for (key, payload) in [
        ("zext/pc/limit/a", "a1"),
        ("zext/pc/limit/b", "b1"),
        ("zext/pc/limit/a", "a2"),
    ] {
        writer.put(key, payload).wait().expect("put");
    }
    // A key keeps one sample unless told otherwise: the last put took the first one's place, after
    // the second key's was turned away.
    until("the first key's last sample alone", || {
        (asked(&reader, "zext/pc/limit/**", false) == ["a2"]).then_some(())
    });
    assert!(asked(&reader, "zext/pc/limit/b", false).is_empty());
}

#[test]
fn a_cache_with_a_suffix_answers_under_it_what_was_put_above_it() {
    let (writer, reader) = pair();
    let cache = writer
        .declare_publication_cache("zext/pc/sfx/k")
        .queryable_suffix("hist")
        .wait()
        .expect("a cache whose queryable stands under a suffix");
    assert_eq!(cache.key_expr().as_str(), "zext/pc/sfx/k");
    writer.put("zext/pc/sfx/k", "1").wait().expect("put");
    // The sample is answered on the key it was put on, which the suffixed selector does not match.
    until("the sample under the suffix", || {
        (asked(&reader, "zext/pc/sfx/k/hist", true) == ["1"]).then_some(())
    });
    assert!(
        asked(&reader, "zext/pc/sfx/k/hist", false).is_empty(),
        "a get that accepts replies on its own key alone"
    );
    assert!(
        asked(&reader, "zext/pc/sfx/k", true).is_empty(),
        "the queryable stands under the suffix alone"
    );
}

#[test]
fn a_cache_answers_a_time_range_with_the_samples_inside_it() {
    let (writer, reader) = pair();
    let _cache = writer
        .declare_publication_cache("zext/pc/time/k")
        .history(2)
        .wait()
        .expect("a cache");
    writer.put("zext/pc/time/k", "1").wait().expect("put");
    writer.put("zext/pc/time/k", "2").wait().expect("put");
    until("both samples", || {
        (asked(&reader, "zext/pc/time/k", false).len() == 2).then_some(())
    });
    // A time range is read against the stamp the cache's session gave each sample it put.
    let stamped: Vec<bool> = reader
        .get("zext/pc/time/k")
        .consolidation(ConsolidationMode::None)
        .timeout(Duration::from_secs(2))
        .wait()
        .expect("the get is sent")
        .iter()
        .filter_map(|reply| {
            reply
                .result()
                .ok()
                .map(|sample| sample.timestamp().is_some())
        })
        .collect();
    assert_eq!(stamped, [true, true], "the cache's samples are stamped");
    // By its key and by a wild one, which the cache answers on two paths.
    for key in ["zext/pc/time/k", "zext/pc/time/*"] {
        assert_eq!(
            asked(&reader, &format!("{key}?_time=[now(-1h)..]"), false),
            ["1", "2"],
            "{key}: the last hour holds both"
        );
        assert!(
            asked(&reader, &format!("{key}?_time=[..now(-1h)]"), false).is_empty(),
            "{key}: neither is older than an hour"
        );
    }
}

#[test]
fn a_cache_is_refused_a_session_that_stamps_nothing() {
    let (writer, reader) = pair();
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
    writer
        .declare_publication_cache("zext/pc/clock")
        .wait()
        .expect("the control: the same declaration on a session that stamps");
}

#[test]
fn a_cache_is_refused_a_key_or_a_suffix_that_is_no_key_expression() {
    let (writer, _reader) = pair();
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
}

#[test]
fn a_cache_in_the_background_answers_after_its_builder_resolved() {
    let (writer, reader) = pair();
    let builder = writer
        .declare_publication_cache("zext/pc/bg/k")
        .background();
    assert!(format!("{builder:?}").contains("background: true"));
    builder.wait().expect("a cache in the background");
    writer.put("zext/pc/bg/k", "1").wait().expect("put");
    until("the sample of the cache in the background", || {
        (asked(&reader, "zext/pc/bg/k", false) == ["1"]).then_some(())
    });
}

#[test]
fn a_cache_of_its_own_sessions_origin_answers_no_other_session() {
    let (writer, reader) = pair();
    let key = "zext/pc/local/k";
    let _cache = writer
        .declare_publication_cache(key)
        .queryable_allowed_origin(Locality::SessionLocal)
        .wait()
        .expect("a cache its own session alone may ask");
    writer.put(key, "1").wait().expect("put");
    until("the answer to the cache's own session", || {
        (asked(&writer, key, false) == ["1"]).then_some(())
    });
    assert!(
        asked(&reader, key, false).is_empty(),
        "another session's get"
    );
}

#[test]
fn a_complete_cache_answers_a_get_of_the_complete_queryables() {
    let (writer, reader) = pair();
    let complete = "zext/pc/complete/k";
    let partial = "zext/pc/partial/k";
    let _complete = writer
        .declare_publication_cache(complete)
        .queryable_complete(true)
        .wait()
        .expect("a cache that says it is complete");
    let _partial = writer
        .declare_publication_cache(partial)
        .queryable_complete(false)
        .wait()
        .expect("a cache that says it is not");
    writer.put(complete, "1").wait().expect("put");
    writer.put(partial, "1").wait().expect("put");
    until("both caches answer", || {
        (asked(&reader, complete, false).len() == 1 && asked(&reader, partial, false).len() == 1)
            .then_some(())
    });
    let complete_ones = |key: &str| {
        reader
            .get(key)
            .target(QueryTarget::AllComplete)
            .timeout(Duration::from_secs(2))
            .wait()
            .expect("the get is sent")
            .iter()
            .filter(|reply| reply.result().is_ok())
            .count()
    };
    // The reader learns a queryable's completeness with its declaration, which the gets above
    // waited for.
    assert_eq!(complete_ones(complete), 1);
    assert_eq!(complete_ones(partial), 0);
}
