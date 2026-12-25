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

//! The gate of each link an advanced publisher's puts go on (`link-history-gate`), asked of a
//! session of the tokio engine, which opens on the host alone. What the builder hands the host is
//! held by `src/advanced_publisher/tests.rs`.

use std::time::Duration;

use zenoh::Wait;
use zenoh_ext::{AdvancedPublisherBuilderExt, CacheConfig};

/// The tokio engine keeps no gate: refused in that engine's words, after the cache's queryable was
/// declared; a gate without a cache, or with a wait under a millisecond, is refused before anything
/// is declared. CONTROL: the same publisher without the gate stands. Turned red by a gate the host
/// does not hand the engine (the publisher would stand), or by the cache check or the wait's range
/// missing.
#[test]
fn a_link_gate_is_refused_without_a_cache_out_of_range_and_by_an_engine_that_keeps_none() {
    let config = zenoh::Config::from_json5(
        r#"{ mode: "peer",
             listen: { endpoints: ["tcp/127.0.0.1:0"] },
             scouting: { multicast: { enabled: false } },
             timestamping: { enabled: true } }"#,
    )
    .expect("a configuration zenoh reads");
    let session = zenoh::open(config).wait().expect("the peer opens");
    let wait = Duration::from_millis(500);
    let refused = session
        .declare_publisher("wz/adv/gate")
        .cache(CacheConfig::default())
        .link_history(wait)
        .wait()
        .expect_err("the tokio engine keeps no gate")
        .to_string();
    assert!(
        refused.contains("the session's engine refused its link gate"),
        "{refused}"
    );
    let refused = session
        .declare_publisher("wz/adv/gate")
        .advanced()
        .link_history(wait)
        .wait()
        .expect_err("a gate needs the cache")
        .to_string();
    assert!(
        refused.contains("a link gate opens on the cache's answer"),
        "{refused}"
    );
    let refused = session
        .declare_publisher("wz/adv/gate")
        .cache(CacheConfig::default())
        .link_history(Duration::from_micros(500))
        .wait()
        .expect_err("a wait under a millisecond gates nothing")
        .to_string();
    assert!(refused.contains("a link gate's wait of "), "{refused}");
    let standing = session
        .declare_publisher("wz/adv/gate")
        .cache(CacheConfig::default())
        .wait()
        .expect("the same publisher without the gate stands");
    drop(standing);
    session.close().wait().expect("the session closes");
}
