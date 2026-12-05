// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The config document's interceptor keys, compiled into the rules that enforce them.
//!
//! The compile is `wz_open_plan::policy_statement`'s, which reads the document with no engine:
//! this module re-exports its rule compilers at the paths the runtime's config has always called
//! them by, and builds this runtime's [`InterceptorConfig`] from a node's whole document through
//! the statement, so the two consumers of the compile cannot compile the same key two ways:
//!
//!   * `WzConfig::apply_one_key`, which compiles a key at a time for the router and the admin
//!     write plane, and
//!   * [`InterceptorConfig::from_node_config`], which compiles a node's whole document for a
//!     session that is not a router.

#[cfg(feature = "access-downsampling")]
pub use wz_open_plan::policy_statement::downsampling_rules;
#[cfg(any(
    feature = "access-quota",
    feature = "access-downsampling",
    feature = "access-qos-overwrite"
))]
pub use wz_open_plan::policy_statement::flows_or_both;
#[cfg(feature = "access-quota")]
pub use wz_open_plan::policy_statement::low_pass_rules;
#[cfg(feature = "access-qos-overwrite")]
pub use wz_open_plan::policy_statement::qos_overwrite_rules;
pub use wz_open_plan::policy_statement::InterceptorCompileError;
use wz_open_plan::policy_statement::PolicyStatement;

use super::InterceptorConfig;
use crate::zenoh_config::ZenohNodeConfig;

impl InterceptorConfig {
    /// The interceptors a node's whole document asks for, or an error naming the key that could
    /// not be compiled. An empty config (no key stated, or `access_control` disabled) is the
    /// answer for a node that wants none: [`InterceptorConfig::is_inert`] says so.
    pub fn from_node_config(node: &ZenohNodeConfig) -> Result<Self, InterceptorCompileError> {
        PolicyStatement::from_node_config(node).map(|statement| Self::from_statement(&statement))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(document: &str) -> ZenohNodeConfig {
        ZenohNodeConfig::from_json5(document)
            .expect("a document a real zenohd starts on")
            .config
    }

    #[test]
    fn a_document_that_states_no_interceptor_is_inert() {
        let config = InterceptorConfig::from_node_config(&node(r#"{ mode: "peer" }"#)).unwrap();
        assert!(config.is_inert());
    }

    // The statement's rules and its access control reach the config, each kind into its own
    // field, and a statement of one kind leaves the others empty.
    #[cfg(feature = "access-quota")]
    #[test]
    fn a_stated_size_cap_reaches_the_config_and_nothing_else_does() {
        let config = InterceptorConfig::from_node_config(&node(
            r#"{ low_pass_filter: [ { messages: ["put"], key_exprs: ["demo/**"],
                                      size_limit: 8192 } ] }"#,
        ))
        .unwrap();
        assert!(!config.is_inert());
        assert_eq!(config.low_pass.len(), 1);
        assert_eq!(config.low_pass[0].max_payload_size, 8192);
        #[cfg(feature = "access-acl")]
        assert!(config.acl.is_none());
        #[cfg(feature = "access-downsampling")]
        assert!(config.downsampling.is_empty());
        #[cfg(feature = "access-qos-overwrite")]
        assert!(config.qos_overwrite.is_empty());
    }

    #[cfg(feature = "access-acl")]
    #[test]
    fn a_stated_access_control_becomes_the_config_policy() {
        let config = InterceptorConfig::from_node_config(&node(
            r#"{ access_control: { enabled: true, default_permission: "deny" } }"#,
        ))
        .unwrap();
        assert!(config.acl.is_some());
        assert!(!config.is_inert());
    }

    #[cfg(feature = "access-acl")]
    #[test]
    fn a_refused_access_control_is_the_config_refusal() {
        let refused = InterceptorConfig::from_node_config(&node(
            r#"{ access_control: { enabled: true,
                 rules: [ { id: "r1", key_exprs: ["x"], messages: ["put"],
                            permission: "deny" } ],
                 subjects: [ { id: "s1" } ],
                 policies: [ { rules: ["ghost"], subjects: ["s1"] } ] } }"#,
        ))
        .expect_err("a policy naming a rule that does not exist is refused");
        assert!(matches!(refused, InterceptorCompileError::AccessControl(_)));
    }

    #[cfg(feature = "access-acl-multicast")]
    #[test]
    fn a_statement_governs_no_multicast_group() {
        let config = InterceptorConfig::from_node_config(&node(
            r#"{ access_control: { enabled: true, default_permission: "deny" } }"#,
        ))
        .unwrap();
        assert!(!config.govern_multicast);
    }
}
