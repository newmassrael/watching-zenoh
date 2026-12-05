// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The policy a node's config states for the traffic of its sessions, held by the node and
//! installed on each of its faces before the first frame is read.
//!
//! `access_control`, `low_pass_filter` and `downsampling` are keys a stock zenoh node enforces on
//! what it sends and what it is sent. This crate read them into the node's config and then
//! dropped them at `z_open`: the ACL was refused outright, and the other two were accepted and
//! ignored, which is the worse of the two answers for a rate limit an operator relies on.
//!
//! What the document states is read, and refused, by `wz_open_plan::policy_statement` when the
//! open is planned; this type is the statement built into the interceptors that enforce it.
//!
//! # Pay for use
//!
//! A node that states no policy is [`NodePolicy::is_inert`], and every fast path this crate has
//! stays exactly as it was. A node that states one turns off, for ITS sessions only, what would
//! step around the policy: the plain-put receive lane (a frame of puts reported as places in the
//! datagram, which no per-message verdict can read) and the plain-put send lane (a frame written
//! without building the message the verdict reads). The general paths take their place.
//!
//! # Why the type exists in every build
//!
//! The same reason [`crate::node_auth::NodeAuth`] does: it is a field of the node's open
//! parameters, which the zenoh-pico ABI fills in too, and a field that existed only under the
//! feature would break that ABI's literal in any build that also built zenoh-c's.

use wz_open_plan::policy_statement::PolicyStatement;
#[cfg(feature = "interceptors")]
use wz_runtime_tokio::interceptor::{InterceptorConfig, InterceptorSink};

/// The interceptors one node holds.
#[derive(Clone, Default)]
pub struct NodePolicy {
    /// `Some` only when the config asks for something: an inert policy is `None`, so asking
    /// whether the node has one is a pointer test on the data path.
    #[cfg(feature = "interceptors")]
    config: Option<InterceptorConfig>,
}

impl NodePolicy {
    /// Whether the node states no policy at all.
    pub fn is_inert(&self) -> bool {
        #[cfg(feature = "interceptors")]
        {
            self.config.is_none()
        }
        #[cfg(not(feature = "interceptors"))]
        {
            true
        }
    }

    /// The interceptors that enforce `statement`. A build without `interceptors` builds none:
    /// the open refuses a document that states a policy there before it gets this far, so the
    /// statement it is handed states none.
    pub fn from_statement(statement: &PolicyStatement) -> Self {
        #[cfg(feature = "interceptors")]
        {
            let config = InterceptorConfig::from_statement(statement);
            Self {
                config: (!config.is_inert()).then_some(config),
            }
        }
        #[cfg(not(feature = "interceptors"))]
        {
            let _ = statement;
            Self::default()
        }
    }

    /// Install the policy on `session`, both flows, replacing what it held. A no-op for an
    /// inert policy.
    #[cfg(feature = "interceptors")]
    pub fn install_on(&self, sink: &dyn InterceptorSink) {
        if let Some(config) = &self.config {
            sink.set_interceptors(config.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "interceptors")]
    use wz_runtime_tokio::zenoh_config::ZenohNodeConfig;

    #[cfg(feature = "interceptors")]
    fn policy_of(document: &str) -> NodePolicy {
        let node = ZenohNodeConfig::from_json5(document)
            .expect("a document a real zenohd starts on")
            .config;
        NodePolicy::from_statement(
            &PolicyStatement::from_node_config(&node).expect("a policy the compiler accepts"),
        )
    }

    #[test]
    fn the_default_is_inert_in_every_build() {
        assert!(NodePolicy::default().is_inert());
    }

    #[test]
    fn a_statement_of_no_policy_builds_an_inert_one_in_every_build() {
        assert!(NodePolicy::from_statement(&PolicyStatement::default()).is_inert());
    }

    #[cfg(feature = "interceptors")]
    #[test]
    fn a_document_that_states_no_policy_is_inert() {
        assert!(policy_of(r#"{ mode: "peer" }"#).is_inert());
    }

    #[cfg(feature = "interceptors")]
    #[test]
    fn a_size_cap_alone_is_a_policy() {
        let policy = policy_of(
            r#"{ low_pass_filter: [ { messages: ["put"], key_exprs: ["a/**"], size_limit: 4 } ] }"#,
        );
        assert!(!policy.is_inert());
    }

    #[cfg(feature = "interceptors")]
    #[test]
    fn a_disabled_acl_is_not_a_policy() {
        let policy =
            policy_of(r#"{ access_control: { enabled: false, default_permission: "deny" } }"#);
        assert!(policy.is_inert());
    }
}
