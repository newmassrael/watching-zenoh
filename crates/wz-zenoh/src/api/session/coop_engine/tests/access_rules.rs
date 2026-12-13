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
// zenoh/tests/acl.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a partial
// derivative and a modified one: what is here are the documents this crate's own tests of a router's
// access rules open a router and its clients by, over the cases of upstream's file.

//! The documents of a router that states access rules (`access_control`) and of a client of it, for
//! the tests in the simulated world (`router_rules`) and the ones whose subject is a NIC of the
//! host (`router_rules_host`).

/// The messages of a put, its deletion and the subscriber that hears them.
pub(super) const PUBSUB: &str = r#""put", "delete", "declare_subscriber""#;

/// Both directions of a face.
pub(super) const BOTH: &str = r#""ingress", "egress""#;

/// A router that listens on `at` and states `stated` beside it.
pub(super) fn router(at: &str, stated: &str) -> String {
    format!(
        r#"{{ mode: "router", listen: {{ endpoints: [{at:?}] }},
              scouting: {{ multicast: {{ enabled: false }} }}, {stated} }}"#
    )
}

/// A client that dials `at` and states `stated` beside it.
pub(super) fn client(at: &str, stated: &str) -> String {
    format!(
        r#"{{ mode: "client", connect: {{ endpoints: [{at:?}] }},
              scouting: {{ multicast: {{ enabled: false }} }}, {stated} }}"#
    )
}

/// Rules that answer `permission` for `messages` on `flows` to the subject `subject` and the other
/// answer for the rest.
pub(super) fn rules(permission: &str, flows: &str, messages: &str, subject: &str) -> String {
    let rest = if permission == "allow" {
        "deny"
    } else {
        "allow"
    };
    format!(
        r#"access_control: {{
            enabled: true,
            default_permission: "{rest}",
            rules: [{{ id: "rule", permission: "{permission}", flows: [{flows}],
                      messages: [{messages}], key_exprs: ["**"] }}],
            subjects: [{{ id: "subject", {subject} }}],
            policies: [{{ rules: ["rule"], subjects: ["subject"] }}],
        }}"#
    )
}
