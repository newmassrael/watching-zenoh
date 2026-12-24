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

//! The task of a publication cache on the runtime of the host. What the task does is held in a
//! simulated world, by `src/publication_cache/tests.rs`.

#![allow(deprecated)]

use wz_host_test_support::stall::until;
use zenoh::{Config, Session, Wait};
use zenoh_ext::SessionExt;

/// The payloads a get of `key` from `session` is answered.
fn asked(session: &Session, key: &str) -> Vec<String> {
    let replies = session.get(key).wait().expect("the get is sent");
    replies
        .iter()
        .filter_map(|reply| reply.into_result().ok())
        .map(|sample| sample.payload().try_to_string().expect("text").into_owned())
        .collect()
}

/// A cache answers its own session's get with what was put, held by a handle and in the background,
/// with no one but the runtime to turn its task; the one that is undeclared answers no more. Turned
/// red by a declaration that spawns no task, which this waits for without an end.
#[test]
fn the_task_of_a_cache_runs_on_the_runtime() {
    let config = Config::from_json5(
        r#"{ mode: "peer",
             listen: { endpoints: ["tcp/127.0.0.1:0"] },
             scouting: { multicast: { enabled: false } },
             timestamping: { enabled: true } }"#,
    )
    .expect("a configuration zenoh reads");
    let session = zenoh::open(config).wait().expect("the peer opens");
    let (held, background) = ("zext/pc/held", "zext/pc/background");
    let cache = session
        .declare_publication_cache(held)
        .wait()
        .expect("a cache is declared");
    session
        .declare_publication_cache(background)
        .background()
        .wait()
        .expect("a cache in the background is declared");
    for key in [held, background] {
        session.put(key, "kept").wait().expect("put");
        until(format!("the answer of the cache on {key}"), || {
            asked(&session, key) == ["kept"]
        });
    }
    cache.undeclare().wait().expect("the cache is undeclared");
    assert!(asked(&session, held).is_empty());
    assert_eq!(asked(&session, background), ["kept"]);
}
