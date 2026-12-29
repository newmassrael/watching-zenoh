// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The traffic policy a node's document states, as data: the access-control configuration and
//! the downsampling, low-pass and QoS overwrite rules, each compiled from the document's spelling
//! into the rule an enforcer reads. Every refusal of a policy key the open makes is made here,
//! when the document is read; an engine builds its interceptors from the statement and refuses
//! nothing.
//!
//! The compile is a pure function of the document. `None` from a rule compiler means the reader
//! and this compiler disagree about a literal the reader had already validated; callers treat it
//! as the assertion it is and refuse, rather than unwrapping in a running node. Its callers are
//! `PolicyStatement::from_node_config`, which compiles a node's whole document for an open, and
//! the tokio runtime's config, which compiles a key at a time for a router and the admin write
//! plane, so the two cannot compile the same key two ways.
//!
//! # Why the type exists in every build
//!
//! The statement is a field of the open plan in every build, as `crate::auth_statement`'s is, and
//! a build without an interceptor's feature states none of that interceptor's rules: only what
//! the statement holds is gated.

#[cfg(feature = "access-downsampling")]
use crate::interceptor_rules::downsampling::DownsamplingRule;
#[cfg(feature = "access-quota")]
use crate::interceptor_rules::low_pass::LowPassRule;
#[cfg(feature = "access-qos-overwrite")]
use crate::interceptor_rules::qos_overwrite::QosOverwriteRule;
#[cfg(all(
    feature = "zenoh-config",
    any(
        feature = "access-quota",
        feature = "access-downsampling",
        feature = "access-qos-overwrite"
    )
))]
use crate::interceptor_rules::InterceptorFlow;
#[cfg(feature = "zenoh-config")]
use crate::zenoh_config::ZenohNodeConfig;
#[cfg(feature = "access-acl")]
use wz_access_control::AclConfig;
#[cfg(all(feature = "interceptors", feature = "access-acl"))]
use wz_access_control::AclPolicy;
#[cfg(feature = "interceptors")]
use wz_router_core::interceptor::InterceptorConfig;

/// The traffic policy one node states: what its sessions admit, how often, how large, and with
/// which QoS. An inert statement ([`Self::is_inert`]) asks for no interception at all.
#[derive(Debug, Clone, Default)]
pub struct PolicyStatement {
    /// The access-control configuration, or `None` for no access control (`access_control`
    /// absent or disabled).
    #[cfg(feature = "access-acl")]
    acl: Option<AclConfig>,
    /// The downsampling rules, one per rate of each `downsampling` item.
    #[cfg(feature = "access-downsampling")]
    downsampling: Vec<DownsamplingRule>,
    /// The low-pass rules, one per `low_pass_filter` item.
    #[cfg(feature = "access-quota")]
    low_pass: Vec<LowPassRule>,
    /// The QoS overwrite rules, one per `qos/network` item, in the order they are written.
    #[cfg(feature = "access-qos-overwrite")]
    qos_overwrite: Vec<QosOverwriteRule>,
}

impl PolicyStatement {
    /// The access-control configuration, or `None` when the node states none.
    #[cfg(feature = "access-acl")]
    pub fn acl(&self) -> Option<&AclConfig> {
        self.acl.as_ref()
    }

    /// The downsampling rules; empty when the node states none.
    #[cfg(feature = "access-downsampling")]
    pub fn downsampling(&self) -> &[DownsamplingRule] {
        &self.downsampling
    }

    /// The low-pass rules; empty when the node states none.
    #[cfg(feature = "access-quota")]
    pub fn low_pass(&self) -> &[LowPassRule] {
        &self.low_pass
    }

    /// The QoS overwrite rules, in the order they are written; empty when the node states none.
    #[cfg(feature = "access-qos-overwrite")]
    pub fn qos_overwrite(&self) -> &[QosOverwriteRule] {
        &self.qos_overwrite
    }

    /// Whether the statement asks for no interception at all, so an engine keeps every fast path
    /// it has for a node that wants none. The same answer the router core's
    /// `InterceptorConfig::is_inert` gives for the config built from this statement
    /// (`interceptor_config`).
    pub fn is_inert(&self) -> bool {
        #[allow(unused_mut)]
        let mut inert = true;
        #[cfg(feature = "access-acl")]
        {
            inert &= self.acl.is_none();
        }
        #[cfg(feature = "access-downsampling")]
        {
            inert &= self.downsampling.is_empty();
        }
        #[cfg(feature = "access-quota")]
        {
            inert &= self.low_pass.is_empty();
        }
        #[cfg(feature = "access-qos-overwrite")]
        {
            inert &= self.qos_overwrite.is_empty();
        }
        inert
    }

    /// The interceptors this statement asks for, each rule as the statement holds it and the
    /// access-control configuration compiled into its policy. A statement that asks for nothing
    /// becomes an inert config. The statement is the policy of the node's unicast sessions, so the
    /// config governs no multicast group: a host that wants its groups held to it states the
    /// `govern-multicast` policy on.
    #[cfg(feature = "interceptors")]
    pub fn interceptor_config(&self) -> InterceptorConfig {
        #[cfg_attr(
            not(any(
                feature = "access-acl",
                feature = "access-quota",
                feature = "access-downsampling",
                feature = "access-qos-overwrite"
            )),
            allow(unused_mut)
        )]
        let mut config = InterceptorConfig::default();
        #[cfg(feature = "access-acl")]
        {
            config.acl = self.acl.clone().map(AclPolicy::new);
        }
        #[cfg(feature = "access-downsampling")]
        {
            config.downsampling = self.downsampling.clone();
        }
        #[cfg(feature = "access-quota")]
        {
            config.low_pass = self.low_pass.clone();
        }
        #[cfg(feature = "access-qos-overwrite")]
        {
            config.qos_overwrite = self.qos_overwrite.clone();
        }
        config
    }
}
/// The flows a `downsampling` or `low_pass_filter` item governs: the ones it names, or BOTH when
/// it names none.
///
/// The reader keeps an omitted `flows` as an empty list (upstream's `None`), and upstream reads
/// `None` as ingress and egress (`low_pass.rs` `get_or_insert`, `downsampling.rs` `unwrap_or`). A
/// rule compiled with the empty list governs no flow, and `for_flow` then installs nothing, so a
/// document that left `flows` out (the usual form) was honoured by the reader and did nothing at
/// all.
#[cfg(all(
    feature = "zenoh-config",
    any(
        feature = "access-quota",
        feature = "access-downsampling",
        feature = "access-qos-overwrite"
    )
))]
pub fn flows_or_both(flows: Vec<InterceptorFlow>) -> Vec<InterceptorFlow> {
    if flows.is_empty() {
        InterceptorFlow::ALL.to_vec()
    } else {
        flows
    }
}

/// `low_pass_filter` items as enforcement rules, or `None` when a literal the reader validated
/// is not one this compiler knows.
#[cfg(all(feature = "zenoh-config", feature = "access-quota"))]
pub fn low_pass_rules(
    confs: &[crate::zenoh_config::LowPassFilterConf],
) -> Option<Vec<crate::interceptor_rules::low_pass::LowPassRule>> {
    let mut rules = Vec::with_capacity(confs.len());
    for conf in confs {
        let messages = conf
            .messages
            .iter()
            .map(|m| crate::interceptor_rules::low_pass::LowPassMessage::from_upstream_str(m))
            .collect::<Option<Vec<_>>>()?;
        let flows = conf
            .flows
            .iter()
            .map(|f| InterceptorFlow::from_upstream_str(f))
            .collect::<Option<Vec<_>>>()?;
        let links = conf
            .link_protocols
            .iter()
            .map(|l| wz_session_core::link::InterceptorLink::from_upstream_str(l))
            .collect::<Option<Vec<_>>>()?;
        rules.push(crate::interceptor_rules::low_pass::LowPassRule {
            key_exprs: conf.key_exprs.clone(),
            max_payload_size: conf.size_limit as usize,
            messages,
            flows: flows_or_both(flows),
            link_protocols: links,
            interfaces: conf.interfaces.clone(),
        });
    }
    Some(rules)
}

/// `downsampling` items as enforcement rules. One item carries N rate rules and the axes they
/// share; each becomes one wz rule with those axes copied onto it, which is upstream's own shape
/// (the subject and kind selectors sit on the item and only the rate varies per rule).
#[cfg(all(feature = "zenoh-config", feature = "access-downsampling"))]
pub fn downsampling_rules(
    items: &[crate::zenoh_config::DownsamplingItemConf],
) -> Option<Vec<crate::interceptor_rules::downsampling::DownsamplingRule>> {
    let mut rules = Vec::new();
    for item in items {
        let messages = item
            .messages
            .iter()
            .map(|m| {
                crate::interceptor_rules::downsampling::DownsamplingMessage::from_upstream_str(m)
            })
            .collect::<Option<Vec<_>>>()?;
        let flows = item
            .flows
            .iter()
            .map(|f| InterceptorFlow::from_upstream_str(f))
            .collect::<Option<Vec<_>>>()?;
        let links = item
            .link_protocols
            .iter()
            .map(|l| wz_session_core::link::InterceptorLink::from_upstream_str(l))
            .collect::<Option<Vec<_>>>()?;
        for rule in &item.rules {
            rules.push(crate::interceptor_rules::downsampling::DownsamplingRule {
                key_exprs: vec![rule.key_expr.clone()],
                // `0.0` is DROP-ALL and a negative or non-finite rate is no throttle; both live
                // in this one function, so the compiler does not restate either edge.
                min_interval: crate::interceptor_rules::downsampling::interval_from_freq(rule.freq),
                messages: messages.clone(),
                flows: flows_or_both(flows.clone()),
                link_protocols: links.clone(),
                interfaces: item.interfaces.clone(),
            });
        }
    }
    Some(rules)
}

/// `qos/network` items as enforcement rules. An item that omits `flows` governs both, as the other
/// interceptor keys' do; one that omits a list that narrows (`zids`, `interfaces`,
/// `link_protocols`, `key_exprs`) leaves it empty, which narrows nothing.
#[cfg(all(feature = "zenoh-config", feature = "access-qos-overwrite"))]
pub fn qos_overwrite_rules(
    items: &[crate::zenoh_config::QosNetworkItemConf],
) -> Option<Vec<crate::interceptor_rules::qos_overwrite::QosOverwriteRule>> {
    use crate::interceptor_rules::qos_overwrite::{
        PayloadRange, PriorityUpdate, QosFilter, QosOverwriteMessage, QosOverwriteRule,
        QosOverwrites,
    };
    use crate::zenoh_config::QosNetworkPriority;

    let mut rules = Vec::with_capacity(items.len());
    for item in items {
        let messages = item
            .messages
            .iter()
            .map(|m| QosOverwriteMessage::from_upstream_str(m))
            .collect::<Option<Vec<_>>>()?;
        let flows = item
            .flows
            .iter()
            .flatten()
            .map(|f| InterceptorFlow::from_upstream_str(f))
            .collect::<Option<Vec<_>>>()?;
        rules.push(QosOverwriteRule {
            zids: item.zids.clone().unwrap_or_default(),
            interfaces: item.interfaces.clone().unwrap_or_default(),
            link_protocols: item.link_protocols.clone().unwrap_or_default(),
            messages,
            key_exprs: item.key_exprs.clone().unwrap_or_default(),
            overwrite: QosOverwrites {
                priority: item.overwrite.priority.map(|p| match p {
                    QosNetworkPriority::Band(band) => PriorityUpdate::Set(band),
                    QosNetworkPriority::Shift(by) => PriorityUpdate::Shift(by),
                }),
                congestion_control: item.overwrite.congestion_control,
                express: item.overwrite.express,
            },
            flows: flows_or_both(flows),
            filter: item
                .qos
                .map_or_else(QosFilter::default, |filter| QosFilter {
                    priority: filter.priority,
                    congestion_control: filter.congestion_control,
                    express: filter.express,
                    reliable: filter.reliable,
                }),
            payload_size: item
                .payload_size
                .map(|(start, end)| PayloadRange { start, end }),
        });
    }
    Some(rules)
}

/// Why a node's document could not become a policy statement.
#[cfg(feature = "zenoh-config")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InterceptorCompileError {
    /// The `access_control` subtree is one upstream refuses to start on (a policy naming a rule
    /// or subject that does not exist, a blank username, and so on).
    #[cfg(feature = "access-acl")]
    AccessControl(crate::zenoh_config::AclCompileError),
    /// `low_pass_filter` held a literal the reader had validated and this compiler does not know:
    /// the two have drifted.
    #[cfg(feature = "access-quota")]
    LowPassFilter,
    /// `downsampling`, likewise.
    #[cfg(feature = "access-downsampling")]
    Downsampling,
    /// `qos/network`, likewise.
    #[cfg(feature = "access-qos-overwrite")]
    QosOverwrite,
}

#[cfg(feature = "zenoh-config")]
impl core::fmt::Display for InterceptorCompileError {
    #[cfg_attr(
        not(any(
            feature = "access-acl",
            feature = "access-quota",
            feature = "access-downsampling",
            feature = "access-qos-overwrite"
        )),
        allow(unused_variables)
    )]
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            #[cfg(feature = "access-acl")]
            Self::AccessControl(e) => write!(f, "access_control cannot be compiled: {e:?}"),
            #[cfg(feature = "access-quota")]
            Self::LowPassFilter => {
                f.write_str("low_pass_filter holds a literal this build does not know")
            }
            #[cfg(feature = "access-downsampling")]
            Self::Downsampling => {
                f.write_str("downsampling holds a literal this build does not know")
            }
            #[cfg(feature = "access-qos-overwrite")]
            Self::QosOverwrite => {
                f.write_str("qos/network holds a literal this build does not know")
            }
            // Every variant is behind a feature: with none on the type has no value, and a
            // reference to it is still taken to hold one, so the match needs its empty form.
            #[cfg(not(any(
                feature = "access-acl",
                feature = "access-quota",
                feature = "access-downsampling",
                feature = "access-qos-overwrite"
            )))]
            _ => match *self {},
        }
    }
}

#[cfg(feature = "zenoh-config")]
impl std::error::Error for InterceptorCompileError {}

#[cfg(feature = "zenoh-config")]
impl PolicyStatement {
    /// The traffic policy a node's whole document states, or an error naming the key that could
    /// not be compiled. A document that states no policy (no key stated, or `access_control`
    /// disabled) is [`Self::is_inert`].
    pub fn from_node_config(node: &ZenohNodeConfig) -> Result<Self, InterceptorCompileError> {
        #[cfg_attr(
            not(any(
                feature = "access-acl",
                feature = "access-quota",
                feature = "access-downsampling",
                feature = "access-qos-overwrite"
            )),
            allow(unused_mut)
        )]
        let mut statement = Self::default();
        let _ = &node;
        #[cfg(feature = "access-acl")]
        {
            statement.acl = crate::zenoh_config::acl_config_from_inputs(&node.access_control)
                .map_err(InterceptorCompileError::AccessControl)?;
        }
        #[cfg(feature = "access-downsampling")]
        {
            statement.downsampling = downsampling_rules(&node.downsampling)
                .ok_or(InterceptorCompileError::Downsampling)?;
        }
        #[cfg(feature = "access-quota")]
        {
            statement.low_pass = low_pass_rules(&node.low_pass_filter)
                .ok_or(InterceptorCompileError::LowPassFilter)?;
        }
        #[cfg(feature = "access-qos-overwrite")]
        {
            statement.qos_overwrite = qos_overwrite_rules(&node.qos_network)
                .ok_or(InterceptorCompileError::QosOverwrite)?;
        }
        Ok(statement)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_states_no_policy_in_every_build() {
        assert!(PolicyStatement::default().is_inert());
    }

    // The config a statement builds asks for what the statement asks for: nothing from nothing,
    // and each stated rule into its own field.
    #[cfg(feature = "interceptors")]
    #[test]
    fn a_statement_builds_the_config_of_what_it_states() {
        assert!(PolicyStatement::default().interceptor_config().is_inert());
        #[cfg(all(feature = "zenoh-config", feature = "access-quota"))]
        {
            let statement = PolicyStatement::from_node_config(&node(
                r#"{ low_pass_filter: [ { messages: ["put"], key_exprs: ["demo/**"],
                                          size_limit: 8192 } ] }"#,
            ))
            .unwrap();
            let config = statement.interceptor_config();
            assert!(!config.is_inert());
            assert_eq!(config.low_pass.len(), 1);
            assert_eq!(config.low_pass[0].max_payload_size, 8192);
        }
        #[cfg(all(feature = "zenoh-config", feature = "access-acl"))]
        {
            let statement = PolicyStatement::from_node_config(&node(
                r#"{ access_control: { enabled: true, default_permission: "deny" } }"#,
            ))
            .unwrap();
            assert!(statement.interceptor_config().acl.is_some());
        }
    }

    #[cfg(feature = "zenoh-config")]
    fn node(document: &str) -> ZenohNodeConfig {
        ZenohNodeConfig::from_json5(document)
            .expect("a document a real zenohd starts on")
            .config
    }

    #[cfg(feature = "zenoh-config")]
    #[test]
    fn a_document_that_states_no_interceptor_is_inert() {
        let statement = PolicyStatement::from_node_config(&node(r#"{ mode: "peer" }"#)).unwrap();
        assert!(statement.is_inert());
    }

    #[cfg(all(feature = "zenoh-config", feature = "access-quota"))]
    #[test]
    fn a_low_pass_filter_compiles_to_a_rule_with_its_size_limit() {
        let statement = PolicyStatement::from_node_config(&node(
            r#"{ low_pass_filter: [ { messages: ["put"], key_exprs: ["demo/**"],
                                      size_limit: 8192 } ] }"#,
        ))
        .unwrap();
        assert!(!statement.is_inert());
        assert_eq!(statement.low_pass().len(), 1);
        assert_eq!(statement.low_pass()[0].max_payload_size, 8192);
        assert_eq!(
            statement.low_pass()[0].key_exprs,
            vec!["demo/**".to_owned()]
        );
        assert_eq!(statement.low_pass()[0].flows, InterceptorFlow::ALL.to_vec());
    }

    #[cfg(all(feature = "zenoh-config", feature = "access-downsampling"))]
    #[test]
    fn a_downsampling_item_expands_to_one_rule_per_rate() {
        let statement = PolicyStatement::from_node_config(&node(
            r#"{ downsampling: [ { messages: ["put"],
                                   rules: [ { key_expr: "a/**", freq: 1.0 },
                                            { key_expr: "b/**", freq: 2.0 } ] } ] }"#,
        ))
        .unwrap();
        assert!(!statement.is_inert());
        let rules = statement.downsampling();
        assert_eq!(rules.len(), 2);
        assert_eq!(rules[0].key_exprs, vec!["a/**".to_owned()]);
        assert_eq!(rules[1].key_exprs, vec!["b/**".to_owned()]);
        assert_eq!(
            rules[1].min_interval,
            crate::interceptor_rules::downsampling::interval_from_freq(2.0)
        );
        assert_eq!(
            rules[0].flows,
            InterceptorFlow::ALL.to_vec(),
            "no flows means both"
        );
    }

    #[cfg(all(feature = "zenoh-config", feature = "access-qos-overwrite"))]
    #[test]
    fn a_qos_network_item_compiles_to_a_rule_that_sets_what_it_names() {
        use crate::interceptor_rules::qos_overwrite::{PriorityUpdate, QosOverwriteMessage};
        use wz_session_core::qos::{CongestionControl, Priority};

        let statement = PolicyStatement::from_node_config(&node(
            r#"{ qos: { network: [ { messages: ["put", "query"], key_exprs: ["a/**"],
                                     overwrite: { priority: "real_time",
                                                  congestion_control: "block", express: true },
                                     qos: { priority: "data", reliability: "reliable" },
                                     payload_size: "4..", flows: ["egress"] },
                                   { messages: ["delete"], overwrite: { priority: -2 } } ] } }"#,
        ))
        .unwrap();
        assert!(!statement.is_inert());
        let rules = statement.qos_overwrite();
        assert_eq!(rules.len(), 2);
        let first = &rules[0];
        assert_eq!(
            first.messages,
            vec![QosOverwriteMessage::Put, QosOverwriteMessage::Query]
        );
        assert_eq!(first.key_exprs, vec!["a/**".to_owned()]);
        assert_eq!(
            first.overwrite.priority,
            Some(PriorityUpdate::Set(Priority::RealTime))
        );
        assert_eq!(
            first.overwrite.congestion_control,
            Some(CongestionControl::Block)
        );
        assert_eq!(first.overwrite.express, Some(true));
        assert_eq!(first.filter.priority, Some(Priority::Data));
        assert_eq!(first.filter.reliable, Some(true));
        assert_eq!(
            first.payload_size.map(|r| (r.start, r.end)),
            Some((Some(4), None))
        );
        assert_eq!(first.flows, vec![InterceptorFlow::Egress]);
        let second = &rules[1];
        assert_eq!(
            second.flows,
            InterceptorFlow::ALL.to_vec(),
            "no flows means both"
        );
        assert!(
            second.key_exprs.is_empty(),
            "no key_exprs governs every key"
        );
        assert_eq!(second.overwrite.priority, Some(PriorityUpdate::Shift(-2)));
    }

    #[cfg(all(feature = "zenoh-config", feature = "access-acl"))]
    #[test]
    fn access_control_stated_as_disabled_compiles_to_no_policy() {
        let statement = PolicyStatement::from_node_config(&node(
            r#"{ access_control: { enabled: false, default_permission: "deny" } }"#,
        ))
        .unwrap();
        assert!(statement.acl().is_none());
        assert!(
            statement.is_inert(),
            "a disabled ACL states nothing, whatever its default"
        );
    }

    #[cfg(all(feature = "zenoh-config", feature = "access-acl"))]
    #[test]
    fn access_control_stated_as_enabled_is_a_policy() {
        let statement = PolicyStatement::from_node_config(&node(
            r#"{ access_control: { enabled: true, default_permission: "deny" } }"#,
        ))
        .unwrap();
        assert!(statement.acl().is_some());
        assert!(!statement.is_inert());
    }

    #[cfg(all(feature = "zenoh-config", feature = "access-acl"))]
    #[test]
    fn access_control_naming_a_rule_nobody_defines_is_refused() {
        let refused = PolicyStatement::from_node_config(&node(
            r#"{ access_control: { enabled: true,
                 rules: [ { id: "r1", key_exprs: ["x"], messages: ["put"],
                            permission: "deny" } ],
                 subjects: [ { id: "s1" } ],
                 policies: [ { rules: ["ghost"], subjects: ["s1"] } ] } }"#,
        ))
        .expect_err("a policy naming a rule that does not exist is refused");
        assert_eq!(
            refused,
            InterceptorCompileError::AccessControl(
                crate::zenoh_config::AclCompileError::UnknownRule {
                    id: String::from("ghost"),
                    index: 0,
                }
            )
        );
    }
}
