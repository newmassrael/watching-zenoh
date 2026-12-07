//
// Copyright (c) 2024 ZettaScale Technology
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
// tests/liveliness.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). Upstream's four tests
// with their steps and what they assert. The sessions are opened by this file's own function over
// TCP on a port no other socket was handed, where upstream's come from its test-support crate and
// its two peers meet over UDP; the steps wait on the test's thread, where upstream's are tasks of
// a runtime; each test's keys name it; and the first token is waited for until the asking session
// is answered it, where upstream sleeps a second.

#![cfg(feature = "unstable")]
#![allow(deprecated)]

use std::time::{Duration, Instant};

use wz_runtime_tokio_test_support::unbound_unautoselected;
use zenoh::{
    handlers::FifoChannelHandler,
    sample::{Sample, SampleKind},
    Config, Session, Wait,
};
use zenoh_ext::SubscriberBuilderExt;

const TIMEOUT: Duration = Duration::from_secs(60);
const SLEEP: Duration = Duration::from_secs(1);

/// A session of `mode` that looks for nobody, listening on `listen` or dialling `connect`.
fn node(mode: &str, listen: Option<u16>, connect: Option<u16>) -> Session {
    let endpoints = |port: Option<u16>| {
        port.map(|port| format!("\"tcp/127.0.0.1:{port}\""))
            .unwrap_or_default()
    };
    let config = Config::from_json5(&format!(
        r#"{{ mode: "{mode}",
              listen: {{ endpoints: [{}] }},
              connect: {{ endpoints: [{}] }},
              scouting: {{ multicast: {{ enabled: false }} }} }}"#,
        endpoints(listen),
        endpoints(connect),
    ))
    .expect("a configuration zenoh reads");
    zenoh::open(config).wait().expect("the session opens")
}

/// Waits until a liveliness get of `key` from `session` is answered one token: the link and the
/// token's declaration reach it in their own time.
fn until_alive(session: &Session, key: &str) {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        let alive = session
            .liveliness()
            .get(key)
            .timeout(Duration::from_secs(2))
            .wait()
            .expect("the liveliness get is sent")
            .iter()
            .filter(|reply| reply.result().is_ok())
            .count();
        if alive == 1 {
            return;
        }
        assert!(Instant::now() < deadline, "the token on {key} never came");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The next sample `samples` is handed, within the tests' timeout.
fn next(samples: &FifoChannelHandler<Sample>) -> Sample {
    samples
        .recv_timeout(TIMEOUT)
        .expect("the subscriber stands")
        .expect("a sample arrives")
}

#[test]
fn test_liveliness_querying_subscriber_clique() {
    const LIVELINESS_KEYEXPR_1: &str = "test/liveliness/querying-subscriber/clique/1";
    const LIVELINESS_KEYEXPR_2: &str = "test/liveliness/querying-subscriber/clique/2";
    const LIVELINESS_KEYEXPR_ALL: &str = "test/liveliness/querying-subscriber/clique/*";

    let port = unbound_unautoselected();
    let peer1 = node("peer", Some(port), None);
    let peer2 = node("peer", None, Some(port));

    let token1 = peer2
        .liveliness()
        .declare_token(LIVELINESS_KEYEXPR_1)
        .wait()
        .unwrap();
    until_alive(&peer1, LIVELINESS_KEYEXPR_1);

    let sub = peer1
        .liveliness()
        .declare_subscriber(LIVELINESS_KEYEXPR_ALL)
        .querying()
        .wait()
        .unwrap();
    std::thread::sleep(SLEEP);

    let token2 = peer2
        .liveliness()
        .declare_token(LIVELINESS_KEYEXPR_2)
        .wait()
        .unwrap();
    std::thread::sleep(SLEEP);

    let sample = next(&sub);
    assert_eq!(sample.kind(), SampleKind::Put);
    assert_eq!(sample.key_expr().as_str(), LIVELINESS_KEYEXPR_1);

    let sample = next(&sub);
    assert_eq!(sample.kind(), SampleKind::Put);
    assert_eq!(sample.key_expr().as_str(), LIVELINESS_KEYEXPR_2);

    token1.undeclare().wait().unwrap();
    std::thread::sleep(SLEEP);

    let sample = next(&sub);
    assert_eq!(sample.kind(), SampleKind::Delete);
    assert_eq!(sample.key_expr().as_str(), LIVELINESS_KEYEXPR_1);

    token2.undeclare().wait().unwrap();
    sub.undeclare().wait().unwrap();
}

#[test]
fn test_liveliness_querying_subscriber_brokered() {
    const LIVELINESS_KEYEXPR_1: &str = "test/liveliness/querying-subscriber/brokered/1";
    const LIVELINESS_KEYEXPR_2: &str = "test/liveliness/querying-subscriber/brokered/2";
    const LIVELINESS_KEYEXPR_ALL: &str = "test/liveliness/querying-subscriber/brokered/*";

    let port = unbound_unautoselected();
    let _router = node("router", Some(port), None);
    let client1 = node("client", None, Some(port));
    let client2 = node("client", None, Some(port));
    let client3 = node("client", None, Some(port));

    let token1 = client2
        .liveliness()
        .declare_token(LIVELINESS_KEYEXPR_1)
        .wait()
        .unwrap();
    until_alive(&client1, LIVELINESS_KEYEXPR_1);

    let sub = client1
        .liveliness()
        .declare_subscriber(LIVELINESS_KEYEXPR_ALL)
        .querying()
        .wait()
        .unwrap();
    std::thread::sleep(SLEEP);

    let token2 = client3
        .liveliness()
        .declare_token(LIVELINESS_KEYEXPR_2)
        .wait()
        .unwrap();
    std::thread::sleep(SLEEP);

    let sample = next(&sub);
    assert_eq!(sample.kind(), SampleKind::Put);
    assert_eq!(sample.key_expr().as_str(), LIVELINESS_KEYEXPR_1);

    let sample = next(&sub);
    assert_eq!(sample.kind(), SampleKind::Put);
    assert_eq!(sample.key_expr().as_str(), LIVELINESS_KEYEXPR_2);

    token1.undeclare().wait().unwrap();
    std::thread::sleep(SLEEP);

    let sample = next(&sub);
    assert_eq!(sample.kind(), SampleKind::Delete);
    assert_eq!(sample.key_expr().as_str(), LIVELINESS_KEYEXPR_1);

    token2.undeclare().wait().unwrap();
    sub.undeclare().wait().unwrap();
}

#[test]
fn test_liveliness_fetching_subscriber_clique() {
    const LIVELINESS_KEYEXPR_1: &str = "test/liveliness/fetching-subscriber/clique/1";
    const LIVELINESS_KEYEXPR_2: &str = "test/liveliness/fetching-subscriber/clique/2";
    const LIVELINESS_KEYEXPR_ALL: &str = "test/liveliness/fetching-subscriber/clique/*";

    let port = unbound_unautoselected();
    let peer1 = node("peer", Some(port), None);
    let peer2 = node("peer", None, Some(port));

    let token1 = peer2
        .liveliness()
        .declare_token(LIVELINESS_KEYEXPR_1)
        .wait()
        .unwrap();
    until_alive(&peer1, LIVELINESS_KEYEXPR_1);

    let sub = peer1
        .liveliness()
        .declare_subscriber(LIVELINESS_KEYEXPR_ALL)
        .fetching(|cb| {
            peer1
                .liveliness()
                .get(LIVELINESS_KEYEXPR_ALL)
                .callback(cb)
                .wait()
        })
        .wait()
        .unwrap();
    std::thread::sleep(SLEEP);

    let token2 = peer2
        .liveliness()
        .declare_token(LIVELINESS_KEYEXPR_2)
        .wait()
        .unwrap();
    std::thread::sleep(SLEEP);

    let sample = next(&sub);
    assert_eq!(sample.kind(), SampleKind::Put);
    assert_eq!(sample.key_expr().as_str(), LIVELINESS_KEYEXPR_1);

    let sample = next(&sub);
    assert_eq!(sample.kind(), SampleKind::Put);
    assert_eq!(sample.key_expr().as_str(), LIVELINESS_KEYEXPR_2);

    token1.undeclare().wait().unwrap();
    std::thread::sleep(SLEEP);

    let sample = next(&sub);
    assert_eq!(sample.kind(), SampleKind::Delete);
    assert_eq!(sample.key_expr().as_str(), LIVELINESS_KEYEXPR_1);

    token2.undeclare().wait().unwrap();
    sub.undeclare().wait().unwrap();
}

#[test]
fn test_liveliness_fetching_subscriber_brokered() {
    const LIVELINESS_KEYEXPR_1: &str = "test/liveliness/fetching-subscriber/brokered/1";
    const LIVELINESS_KEYEXPR_2: &str = "test/liveliness/fetching-subscriber/brokered/2";
    const LIVELINESS_KEYEXPR_ALL: &str = "test/liveliness/fetching-subscriber/brokered/*";

    let port = unbound_unautoselected();
    let _router = node("router", Some(port), None);
    let client1 = node("client", None, Some(port));
    let client2 = node("client", None, Some(port));
    let client3 = node("client", None, Some(port));

    let token1 = client2
        .liveliness()
        .declare_token(LIVELINESS_KEYEXPR_1)
        .wait()
        .unwrap();
    until_alive(&client1, LIVELINESS_KEYEXPR_1);

    let sub = client1
        .liveliness()
        .declare_subscriber(LIVELINESS_KEYEXPR_ALL)
        .fetching(|cb| {
            client1
                .liveliness()
                .get(LIVELINESS_KEYEXPR_ALL)
                .callback(cb)
                .wait()
        })
        .wait()
        .unwrap();
    std::thread::sleep(SLEEP);

    let token2 = client3
        .liveliness()
        .declare_token(LIVELINESS_KEYEXPR_2)
        .wait()
        .unwrap();
    std::thread::sleep(SLEEP);

    let sample = next(&sub);
    assert_eq!(sample.kind(), SampleKind::Put);
    assert_eq!(sample.key_expr().as_str(), LIVELINESS_KEYEXPR_1);

    let sample = next(&sub);
    assert_eq!(sample.kind(), SampleKind::Put);
    assert_eq!(sample.key_expr().as_str(), LIVELINESS_KEYEXPR_2);

    token1.undeclare().wait().unwrap();
    std::thread::sleep(SLEEP);

    let sample = next(&sub);
    assert_eq!(sample.kind(), SampleKind::Delete);
    assert_eq!(sample.key_expr().as_str(), LIVELINESS_KEYEXPR_1);

    token2.undeclare().wait().unwrap();
    sub.undeclare().wait().unwrap();
}
