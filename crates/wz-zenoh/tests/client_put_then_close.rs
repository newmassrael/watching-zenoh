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
// tests/session.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a partial
// derivative and a modified one: the one scenario here is that file's put of one session heard by
// a subscriber of another, the putting session closed right after, written again against this
// crate; none of its code is upstream's.

//! A client that opens, puts once and closes at once, as zenoh-pico's `z_put` example does: the
//! node it dialled hears the put whatever follows it on the link. The example declares its key
//! first, puts on the declared key, retracts the declaration and closes, each sent as soon as the
//! last (`vendor/zenoh-pico/examples/unix/c11/z_put.c` @ `z_undeclare_keyexpr(z_loan(s), z_move(ke));`),
//! so the node reads the four back to back.

use std::time::{Duration, Instant};

use wz_host_test_support::unbound_unautoselected;
use zenoh::{handlers::FifoChannelHandler, sample::Sample, Config, Session, Wait};

const MOUNT: &str = "home/kitchen/**";
const KEY: &str = "home/kitchen/temp";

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

/// The keys and payloads `subscriber` heard within ten seconds of the first, or none.
fn heard(subscriber: &FifoChannelHandler<Sample>) -> Vec<(String, Vec<u8>)> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(sample) = subscriber
            .try_recv()
            .expect("the subscriber's channel is open")
        {
            return vec![(
                sample.key_expr().as_str().to_owned(),
                sample.payload().to_bytes().to_vec(),
            )];
        }
        if Instant::now() >= deadline {
            return Vec::new();
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// How the client names the key it puts on.
#[derive(Clone, Copy)]
enum Named {
    /// As written, in the put itself.
    Literal,
    /// By a declaration the client retracts after the put.
    Declared,
}

/// A peer listening with a subscriber on [`MOUNT`], a client that dials it, puts `value` on
/// [`KEY`] named as `named` says and closes at once: what the subscriber hears.
fn put_then_close(named: Named, value: &str) -> Vec<(String, Vec<u8>)> {
    zenoh::init_log_from_env_or("error");
    let port = unbound_unautoselected();
    let node = node("peer", Some(port), None);
    let subscriber = node
        .declare_subscriber(MOUNT)
        .wait()
        .expect("the subscriber is declared");
    let client = node_dialling(port);
    match named {
        Named::Literal => client.put(KEY, value).wait().expect("the put is sent"),
        Named::Declared => {
            let key = client
                .declare_keyexpr(KEY)
                .wait()
                .expect("the key is declared");
            client.put(&key, value).wait().expect("the put is sent");
            client
                .undeclare(key)
                .wait()
                .expect("the declaration is retracted");
        }
    }
    client.close().wait().expect("the client closes");
    heard(&subscriber)
}

/// A client of the node listening on `port`.
fn node_dialling(port: u16) -> Session {
    node("client", None, Some(port))
}

/// The put of a key the client declared, retracted and closed on right after, is heard under the
/// key. Turned red by a node that lets the retraction or the close that follow the put on the link
/// overtake it, or reads the put's key after the declaration is gone.
#[test]
fn a_put_on_a_declared_key_is_heard_though_the_client_retracts_it_and_closes() {
    assert_eq!(
        put_then_close(Named::Declared, "declared"),
        [(KEY.to_owned(), b"declared".to_vec())]
    );
}

/// The control of [`a_put_on_a_declared_key_is_heard_though_the_client_retracts_it_and_closes`]:
/// the same put naming its key as written, the close alone following it. Green where the scenario
/// above is red names the declared key as what turns it red, and not the close.
#[test]
fn a_put_on_a_written_key_is_heard_though_the_client_closes_at_once() {
    assert_eq!(
        put_then_close(Named::Literal, "written"),
        [(KEY.to_owned(), b"written".to_vec())]
    );
}
