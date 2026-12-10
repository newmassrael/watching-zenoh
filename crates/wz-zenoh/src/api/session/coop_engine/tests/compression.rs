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
// src/api/session.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a partial
// derivative and a modified one: what is here are this crate's own tests of a session's batch
// compression on the cooperative engine; upstream has no file of them, and none of them is
// upstream's.

//! The batch compression a document turns on for a session's links on the cooperative engine
//! (`transport/unicast/compression/enabled`), as upstream's default build runs it
//! (`io/zenoh-transport/src/unicast/establishment/ext/compression.rs` @
//! `pub(crate) struct CompressionFsm<'a> {`): a link both ends of which
//! offer it carries each batch compressed, and one whose other end does not offer it runs bare.

use zenoh_core::Wait;

use super::{free_port, heard, put_until_heard};
use crate::api::config::Config;

/// A peer that looks for nobody, listening on `listen` and dialling `connect`, its links offering
/// compression when `compressing`.
fn peer(listen: &str, connect: &str, compressing: bool) -> Config {
    Config::from_json5(&format!(
        r#"{{ mode: "peer",
              listen: {{ endpoints: [{listen}] }},
              connect: {{ endpoints: [{connect}] }},
              scouting: {{ multicast: {{ enabled: false }} }},
              transport: {{ unicast: {{ compression: {{ enabled: {compressing} }} }} }} }}"#
    ))
    .expect("a configuration zenoh reads")
}

/// A payload lz4 makes shorter, larger than one put's batch would be without it.
fn compressible() -> String {
    "a batch compresses this, ".repeat(400)
}

/// Two sessions that each offer compression open, and a put that compresses well crosses the link
/// between them whole, each way; so does one between a session that offers it and one that does
/// not, whose link runs bare. Turned red by a build whose cooperative engine carries no
/// compression, which refuses the document by the feature it lacks, or by ends that settle the
/// link's compression unlike each other, whose batches the reader cannot read.
#[test]
fn a_put_crosses_a_link_whether_one_or_both_ends_offer_compression() {
    let payload = compressible();
    for (listening, dialling) in [(true, true), (true, false), (false, true)] {
        let case = format!("listener {listening}, dialler {dialling}");
        let endpoint = format!(r#""tcp/127.0.0.1:{}""#, free_port());
        let listener = crate::open(peer(&endpoint, "", listening))
            .wait()
            .unwrap_or_else(|error| panic!("{case}: the listener opens: {error}"));
        let dialler = crate::open(peer("", &endpoint, dialling))
            .wait()
            .unwrap_or_else(|error| panic!("{case}: the dialler opens: {error}"));
        for (from, to, key) in [
            (&dialler, &listener, "lab/coop/lz4/in"),
            (&listener, &dialler, "lab/coop/lz4/out"),
        ] {
            let (callback, received) = heard();
            let _subscriber = to
                .declare_subscriber(key)
                .callback(callback)
                .wait()
                .expect("declares");
            assert_eq!(
                put_until_heard(from, key, &payload, &received),
                Some(format!("{key} Put {payload}")),
                "{case}"
            );
        }
    }
}
