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
// derivative and a modified one: what is here is the policy of a node's lifecycle queries, a
// wz-only door; upstream has no file of it, and none of it is upstream's.

//! The lifecycle queries of a session's node (`session-lifecycle`, a wz-only door): who may ask the
//! node to close or reset the sessions it has with a peer, and what verifies a command sealed by its
//! commander ([`LifecyclePolicy`]). `Session::host_session_lifecycle` hosts them, and
//! `docs/session-lifecycle-intent.md` says what each answers.
//!
//! The policy is read of the declaration a node of the fixed profile is built from
//! (`wz_open_plan::node_declaration`), so one file states who may command a node of either.

use std::fmt;

use wz_open_plan::{
    lifecycle_seal::{node_key_from_pem, NodeKey},
    node_declaration::commander_grants,
};
use wz_session_core::lifecycle_monitor::HeapGrants;
use zenoh_result::{zerror, ZResult};

/// Who may command a node, and the key the node verifies a sealed command with. The default grants
/// nothing: every verb is refused to every commander.
#[derive(Default)]
pub struct LifecyclePolicy {
    pub(crate) grants: HeapGrants,
    pub(crate) node_key: Option<NodeKey>,
}

impl LifecyclePolicy {
    /// The policy the node declaration `text` states: one grant for each `[[endpoint]]` whose
    /// `role` is `commander`, of its `verbs` to its `zid`. A commander is a zid the key of the
    /// asking link proved, or the key of a sealed command, so a grant takes nothing over a plain
    /// link. Refused, by what is wrong with it, for a text that is no declaration.
    pub fn from_declaration(text: &str) -> ZResult<Self> {
        let grants = commander_grants(text).map_err(|error| zerror!("{error}"))?;
        Ok(Self {
            grants,
            node_key: None,
        })
    }

    /// Give the policy the private key of the node's zid, as the PEM of its TLS identity holds it:
    /// the node then verifies a command sealed by its commander, whatever link carried it, and
    /// seals its reply. A text that holds no P-256 key is refused and leaves the policy as it was.
    pub fn set_node_key_pem(&mut self, pem: &[u8]) -> ZResult<()> {
        self.node_key = Some(node_key_from_pem(pem).map_err(|error| zerror!("{error}"))?);
        Ok(())
    }

    /// How many commander rows the policy holds.
    pub fn grant_count(&self) -> usize {
        self.grants.grants().len()
    }
}

impl fmt::Debug for LifecyclePolicy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LifecyclePolicy")
            .field("grants", &self.grants)
            .field("node_key", &self.node_key.is_some())
            .finish()
    }
}

/// The lifecycle queries a node hosts (`Session::host_session_lifecycle`), for as long as the node
/// lives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostedLifecycle {
    pub(crate) key_exprs: Vec<String>,
    pub(crate) unsealed: Option<String>,
}

impl HostedLifecycle {
    /// The key expressions the node answers them on.
    pub fn key_exprs(&self) -> &[String] {
        &self.key_exprs
    }

    /// Why the node refuses every sealed command, or `None` for a node that verifies them.
    pub fn unsealed(&self) -> Option<&str> {
        self.unsealed.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A policy is the commander rows of the declaration, a text that is none is refused by what is
    /// wrong with it, and a key's text that holds no key is refused. Turned red by a row of another
    /// role counted, or a refused text read as a policy that grants nothing.
    #[test]
    fn a_policy_is_the_commander_rows_of_a_declaration() {
        let mut stated = LifecyclePolicy::from_declaration(
            "[[endpoint]]\nrole = \"dial\"\nlocator = \"tcp/127.0.0.1:1\"\n\n\
             [[endpoint]]\nrole = \"commander\"\nzid = \"a1\"\nverbs = \"close, status\"\n",
        )
        .expect("a declaration");
        assert_eq!(stated.grant_count(), 1);
        assert_eq!(LifecyclePolicy::default().grant_count(), 0);
        let refused =
            LifecyclePolicy::from_declaration("[[endpoint]]\nrole = \"commander\"\nzid = \"a1\"\n")
                .expect_err("a commander with no verbs");
        assert!(refused.to_string().contains("verbs"), "{refused}");
        assert!(stated.set_node_key_pem(b"no key").is_err());
        assert!(stated.node_key.is_none());
    }
}
