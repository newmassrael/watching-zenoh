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
// zenoh/tests/liveliness.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a
// partial derivative and a modified one: the one scenario here is that file's two holders of a
// key, one of them retracted, written again against this crate; none of its code is upstream's.

//! A liveliness subscriber of a node two clients dial, each client holding a token on the same
//! key: the key is alive while either holds its token, so the retraction of one tells the
//! subscriber nothing and the retraction of the other tells it the key's `Delete`, as upstream's
//! suite asks of two holders (`zenoh/tests/liveliness.rs` @ `async fn test_liveliness_regression_2(`).
//! Two sessions opened alike number their first token alike, so the two tokens reach the node
//! under one id, each over its own face.

use std::time::{Duration, Instant};

use wz_host_test_support::unbound_unautoselected;
use zenoh::{
    handlers::FifoChannelHandler, sample::Sample, sample::SampleKind, Config, Session, Wait,
};

const KEY: &str = "test/liveliness/two/holders";

/// A node of `mode` that looks for nobody, listening on `listen` or dialling `connect`.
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
    zenoh::open(config).wait().expect("the node opens")
}

/// The next sample `subscriber` hears, waited for up to ten seconds.
fn next(subscriber: &FifoChannelHandler<Sample>, what: &str) -> Sample {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(sample) = subscriber
            .try_recv()
            .expect("the subscriber's channel is open")
        {
            return sample;
        }
        assert!(Instant::now() < deadline, "{what} never came");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Nothing more is heard by `subscriber` for a second.
fn quiet(subscriber: &FifoChannelHandler<Sample>, what: &str) {
    std::thread::sleep(Duration::from_secs(1));
    let heard = subscriber
        .try_recv()
        .expect("the subscriber's channel is open");
    assert!(
        heard.is_none(),
        "{what}: heard {:?}",
        heard.map(|s| s.kind())
    );
}

/// The first holder's retraction leaves the key alive through the second's token, and the
/// second's tells its `Delete`. Turned red by a node that pairs a retraction with the token it
/// was told by the token's id alone, where the first holder's retraction takes the second's
/// token with it and tells `Delete` while the key is still held.
#[test]
fn a_key_two_clients_hold_goes_with_the_last_of_them() {
    zenoh::init_log_from_env_or("error");
    let port = unbound_unautoselected();
    let watcher = node("peer", Some(port), None);
    let subscriber = watcher
        .liveliness()
        .declare_subscriber(KEY)
        .wait()
        .expect("the subscriber is declared");

    let first = node("client", None, Some(port));
    let first_token = first
        .liveliness()
        .declare_token(KEY)
        .wait()
        .expect("the first token is declared");
    let put = next(&subscriber, "the key's Put");
    assert_eq!(put.kind(), SampleKind::Put);
    assert_eq!(put.key_expr().as_str(), KEY);

    let second = node("client", None, Some(port));
    let second_token = second
        .liveliness()
        .declare_token(KEY)
        .wait()
        .expect("the second token is declared");
    quiet(&subscriber, "a second holder of a live key is no news");

    first_token
        .undeclare()
        .wait()
        .expect("the first token is retracted");
    quiet(&subscriber, "the key is still held by the second client");

    second_token
        .undeclare()
        .wait()
        .expect("the second token is retracted");
    let gone = next(&subscriber, "the key's Delete");
    assert_eq!(gone.kind(), SampleKind::Delete);
    assert_eq!(gone.key_expr().as_str(), KEY);
    quiet(&subscriber, "the key went once");
}

/// The control of [`a_key_two_clients_hold_goes_with_the_last_of_them`]: the second client
/// declares a token on another key first, so its token on the key reaches the node under another
/// id than the first client's. Green where the scenario above is red names the shared id as what
/// turns it red, and not the two holders.
#[test]
fn a_key_two_clients_hold_under_two_ids_goes_with_the_last_of_them() {
    zenoh::init_log_from_env_or("error");
    let port = unbound_unautoselected();
    let watcher = node("peer", Some(port), None);
    let subscriber = watcher
        .liveliness()
        .declare_subscriber(KEY)
        .wait()
        .expect("the subscriber is declared");

    let first = node("client", None, Some(port));
    let first_token = first
        .liveliness()
        .declare_token(KEY)
        .wait()
        .expect("the first token is declared");
    let put = next(&subscriber, "the key's Put");
    assert_eq!(put.kind(), SampleKind::Put);

    let second = node("client", None, Some(port));
    let _elsewhere = second
        .liveliness()
        .declare_token("test/liveliness/two/elsewhere")
        .wait()
        .expect("a token on another key is declared");
    let second_token = second
        .liveliness()
        .declare_token(KEY)
        .wait()
        .expect("the second token is declared");
    quiet(&subscriber, "a second holder of a live key is no news");

    first_token
        .undeclare()
        .wait()
        .expect("the first token is retracted");
    quiet(&subscriber, "the key is still held by the second client");

    second_token
        .undeclare()
        .wait()
        .expect("the second token is retracted");
    let gone = next(&subscriber, "the key's Delete");
    assert_eq!(gone.kind(), SampleKind::Delete);
    quiet(&subscriber, "the key went once");
}
