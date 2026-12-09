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
// partial derivative and a modified one: the one scenario here is that file's two history
// subscribers of a client, written again against this crate; none of its code is upstream's.

//! Two history liveliness subscribers of one client, on the key of a token another client of the
//! same router holds: the second is declared while the token is alive, and both hear its
//! retraction, as upstream's suite asks of a client
//! (`zenoh/tests/liveliness.rs` @ `async fn test_liveliness_subscriber_double_client_history_before`).

use std::time::{Duration, Instant};

use wz_host_test_support::unbound_unautoselected;
use zenoh::{
    handlers::FifoChannelHandler, sample::Sample, sample::SampleKind, Config, Session, Wait,
};

const KEY: &str = "test/liveliness/history/late";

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

/// Nothing more is heard by `subscriber` for a moment.
fn quiet(subscriber: &FifoChannelHandler<Sample>, what: &str) {
    std::thread::sleep(Duration::from_millis(500));
    assert!(
        subscriber
            .try_recv()
            .expect("the subscriber's channel is open")
            .is_none(),
        "{what}"
    );
}

/// A history subscriber declared while the token is alive is told the token's `Put` once and,
/// when the token is retracted, its `Delete`, as the one declared before it is. Turned red by a
/// second subscriber of a client that is replayed the token but not told it went.
#[test]
fn a_late_history_subscriber_of_a_client_hears_the_token_go() {
    zenoh::init_log_from_env_or("error");
    let port = unbound_unautoselected();
    let _router = node("router", Some(port), None);
    let holder = node("client", None, Some(port));
    let token = holder
        .liveliness()
        .declare_token(KEY)
        .wait()
        .expect("the token is declared");
    std::thread::sleep(Duration::from_secs(1));

    let listener = node("client", None, Some(port));
    let first = listener
        .liveliness()
        .declare_subscriber(KEY)
        .history(true)
        .wait()
        .expect("the first subscriber is declared");
    let put = next(&first, "the first subscriber's Put");
    assert_eq!(put.kind(), SampleKind::Put);
    assert_eq!(put.key_expr().as_str(), KEY);
    quiet(&first, "the first subscriber hears the token once");

    let second = listener
        .liveliness()
        .declare_subscriber(KEY)
        .history(true)
        .wait()
        .expect("the second subscriber is declared");
    let put = next(&second, "the second subscriber's Put");
    assert_eq!(put.kind(), SampleKind::Put);
    quiet(&second, "the second subscriber hears the token once");

    token.undeclare().wait().expect("the token is retracted");
    let gone = next(&first, "the first subscriber's Delete");
    assert_eq!(gone.kind(), SampleKind::Delete);
    let gone = next(&second, "the second subscriber's Delete");
    assert_eq!(gone.kind(), SampleKind::Delete);
    assert_eq!(gone.key_expr().as_str(), KEY);
}
