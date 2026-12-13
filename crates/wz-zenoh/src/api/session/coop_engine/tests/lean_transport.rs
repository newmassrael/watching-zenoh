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
// derivative and a modified one: what is here are this crate's own tests of the lean transport
// of a session's links on the cooperative engine; upstream has no file of them, and none of them
// is upstream's.

//! The lean transport a document turns on for a session's links on the cooperative engine
//! (`transport/unicast/lowlatency`), as upstream's default build runs it.

use zenoh_core::Wait;

use super::{free_port, heard, put_until_heard};
use crate::api::config::Config;

/// A peer that looks for nobody, listening on `listen` and dialling `connect`, whose links offer
/// the lean transport and so no QoS.
fn lean_peer(listen: &str, connect: &str) -> Config {
    Config::from_json5(&format!(
        r#"{{ mode: "peer",
              listen: {{ endpoints: [{listen}] }},
              connect: {{ endpoints: [{connect}] }},
              scouting: {{ multicast: {{ enabled: false }} }},
              transport: {{ unicast: {{ lowlatency: true, qos: {{ enabled: false }} }} }} }}"#
    ))
    .expect("a configuration zenoh reads")
}

/// Two sessions whose documents ask for the lean transport open, and a put crosses the link
/// between them each way. Turned red by a build whose cooperative engine carries no lean
/// transport, which refuses the document by the feature it lacks.
#[test]
fn a_put_crosses_a_link_of_the_lean_transport_each_way() {
    let endpoint = format!(r#""tcp/127.0.0.1:{}""#, free_port());
    let listener = crate::open(lean_peer(&endpoint, ""))
        .wait()
        .expect("the listener opens");
    let dialler = crate::open(lean_peer("", &endpoint))
        .wait()
        .expect("the dialler opens");
    for (from, to, key) in [
        (&dialler, &listener, "lab/coop/lean/in"),
        (&listener, &dialler, "lab/coop/lean/out"),
    ] {
        let (callback, received) = heard();
        let _subscriber = to
            .declare_subscriber(key)
            .callback(callback)
            .wait()
            .expect("declares");
        assert_eq!(
            put_until_heard(from, key, "lean", &received),
            Some(format!("{key} Put lean"))
        );
    }
}
