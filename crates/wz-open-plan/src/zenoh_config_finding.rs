// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A config verdict as FIELDS, for a reader that does not parse prose.
//!
//! The three reasons a config can be turned away are three enums in
//! `zenoh_config`: `ConfigDefect` (this node cannot work), `TopologyDefect`
//! (this SET of nodes cannot work) and `ConfigIngestError` (the document was
//! not read at all). Each already carries the facts a reader wants — a node, an
//! endpoint, a key path — as separate fields, and each renders them into ONE
//! sentence through `Display`. That sentence is the right thing to show a
//! person and the wrong thing to hand a program: a consumer that attaches a
//! reason to the config field it is about would have to parse the sentence
//! back, and prose is the half that may be reworded in any release.
//!
//! This module is the projection the sentence was made from. A `Finding` is
//! one defect with its variant name, its prose, the endpoint it is about, and
//! the `BlamedSite`s it points at — each site a node and a config key path.
//!
//! ## Why the key is derived HERE and not left to the consumer
//!
//! Which key a defect blames is a fact about the defect, not about whoever
//! reads it. `ZeroBatchSize` is about `transport/link/tx/batch_size` whether
//! the reader is a C door, a CLI or an inspector, and a consumer that spelled
//! the mapping itself would hold a second copy of the variant list that goes
//! stale in the direction that reports nothing. The `match` arms below carry no
//! wildcard, so a variant added to any of the three enums does not compile
//! until it says what it blames, and
//! `every_blamed_key_is_one_the_reader_honours` holds each spelling against the
//! reader's own key list.
//!
//! ## One row per site
//!
//! A defect can point at several places: `Unreachable` at the three keys that
//! could have given the node a peer, `ListenEndpointCollision` at every node
//! that claims the address. A finding therefore carries a LIST of sites, and a
//! flattened table (variant, node, key, endpoint) is one row per site with the
//! finding repeated. The list is never empty: a defect that blames nothing
//! (an external declaration, which lives in argv rather than in any config)
//! still has one site with neither a node nor a key, so "one row per site"
//! never drops a defect.
//!
//! ## The heap may refuse
//!
//! Every text a finding holds is asked of the heap, and a finding with no room
//! for one of them is not made: `CapacityFull`, for the reader to answer as it
//! answers any refusal of the heap.

use core::fmt::{self, Debug, Display, Write};

use wz_session_core::bounded::{heap_rows, heap_text_copy, push_heap_row, CapacityFull};
use wz_session_core::text_out::HeapText;

use crate::zenoh_config::{ConfigDefect, ConfigIngestError, EndpointList, TopologyDefect};

/// `mode`.
const KEY_MODE: &str = "mode";
/// `scouting/multicast/enabled`.
const KEY_SCOUTING_MULTICAST: &str = "scouting/multicast/enabled";
/// `transport/unicast/qos/enabled`.
const KEY_UNICAST_QOS: &str = "transport/unicast/qos/enabled";
/// `transport/unicast/lowlatency`.
const KEY_UNICAST_LOWLATENCY: &str = "transport/unicast/lowlatency";
/// `transport/link/tx/batch_size`.
const KEY_BATCH_SIZE: &str = "transport/link/tx/batch_size";
/// `transport/link/tx/lease`.
const KEY_LEASE: &str = "transport/link/tx/lease";
const KEY_KEEP_ALIVE: &str = "transport/link/tx/keep_alive";
const KEY_ACCEPT_TIMEOUT: &str = "transport/unicast/accept_timeout";
const KEY_ACCEPT_PENDING: &str = "transport/unicast/accept_pending";
/// `transport/unicast/max_links`.
const KEY_MAX_LINKS: &str = "transport/unicast/max_links";
/// `zext`, the member of the extension statements about the node; not a key of zenoh's.
const KEY_EXT: &str = wz_session_core::policy_document::EXT_MEMBER;

/// One place a finding is about: a config key path, in a node.
///
/// Either half can be absent, and each absence means something different. No
/// node: the finding is about a single config read on its own, which has no
/// name. No key: the finding is about something that is not a config key at
/// all (a declaration typed at argv), or about a document that never got far
/// enough to have a key at fault (not JSON5, not an object).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct BlamedSite {
    /// The node, as the caller named it, else by its `id`, else by position.
    pub node: Option<String>,
    /// The config key path at fault, `/`-separated as zenoh spells it.
    pub key: Option<String>,
}

impl BlamedSite {
    /// A site in `node` at `key`; either may be absent.
    pub fn at(node: Option<&str>, key: Option<&str>) -> Result<BlamedSite, CapacityFull<()>> {
        Ok(BlamedSite {
            node: node.map(kept_text).transpose()?,
            key: key.map(kept_text).transpose()?,
        })
    }
}

/// One defect, as fields.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Finding {
    /// The defect's variant name — the stable half. It is taken from the
    /// variant's own `Debug` output rather than typed in a table, so it cannot
    /// name a variant that no longer exists.
    pub variant: String,
    /// The prose `Display` gives. Reworded freely between releases; show it,
    /// do not branch on it.
    pub message: String,
    /// The endpoint the defect is about, when it is about one.
    pub endpoint: Option<String>,
    /// Where the defect points. Never empty.
    pub sites: Vec<BlamedSite>,
}

impl Finding {
    /// Describe `defect`: its variant name, its prose, the endpoint it is about
    /// and where it points.
    ///
    /// `sites` empty is normalised to one site with neither node nor key, which
    /// is the invariant `Finding::sites` states rather than a case the caller
    /// has to remember.
    pub fn describing<D: Debug + Display>(
        defect: &D,
        endpoint: Option<&str>,
        mut sites: Vec<BlamedSite>,
    ) -> Result<Finding, CapacityFull<()>> {
        if sites.is_empty() {
            add_site(&mut sites, None, None)?;
        }
        let mut variant = HeapText::new();
        write_variant_name(defect, &mut variant);
        Ok(Finding {
            variant: variant.finish()?,
            message: prose_of(defect)?,
            endpoint: endpoint.map(kept_text).transpose()?,
            sites,
        })
    }
}

/// A copy of `text` on the heap, or its refusal.
fn kept_text(text: &str) -> Result<String, CapacityFull<()>> {
    heap_text_copy(text).ok_or(CapacityFull(()))
}

/// What `said` says, as `to_string` writes it, or the refusal of a heap with no room for it.
pub fn prose_of(said: &dyn Display) -> Result<String, CapacityFull<()>> {
    let mut text = HeapText::new();
    // The text keeps a refusal itself, and `finish` answers it.
    let _ = write!(text, "{said}");
    text.finish()
}

/// Write the variant identifier of an enum value to `out`: the leading
/// identifier of its `Debug` output, which opens with the variant name for every
/// enum shape (unit, tuple and struct).
///
/// Derived rather than tabulated, because a hand-typed name is a second copy of
/// the variant list that survives a rename of the variant it names.
pub fn write_variant_name(defect: &dyn Debug, out: &mut dyn Write) {
    /// Hands on what is written to it up to the end of the leading identifier.
    struct Leading<'a> {
        out: &'a mut dyn Write,
        ended: bool,
    }
    impl Write for Leading<'_> {
        fn write_str(&mut self, s: &str) -> fmt::Result {
            if self.ended {
                return Ok(());
            }
            let mut parts = s.split(|c: char| c == '{' || c == '(' || c.is_whitespace());
            self.out.write_str(parts.next().unwrap_or_default())?;
            self.ended = parts.next().is_some();
            Ok(())
        }
    }
    // A sink that takes no more keeps its refusal itself, as every sink of a text here does.
    let _ = write!(Leading { out, ended: false }, "{defect:?}");
}

/// Add a site in `node` at `key` to `sites`.
fn add_site(
    sites: &mut Vec<BlamedSite>,
    node: Option<&str>,
    key: Option<&str>,
) -> Result<(), CapacityFull<()>> {
    push_heap_row(sites, BlamedSite::at(node, key)?).map_err(|_| CapacityFull(()))
}

/// One site per key, all in `node`. A defect that names no key still names its
/// node, so the site is kept with an absent key rather than dropped.
pub fn sites_in(node: Option<&str>, keys: &[&str]) -> Result<Vec<BlamedSite>, CapacityFull<()>> {
    let mut sites = heap_rows(keys.len().max(1))?;
    if keys.is_empty() {
        add_site(&mut sites, node, None)?;
    }
    for key in keys {
        add_site(&mut sites, node, Some(key))?;
    }
    Ok(sites)
}

/// One site at `key` in each of `nodes`.
fn sites_of(nodes: &[String], key: &str) -> Result<Vec<BlamedSite>, CapacityFull<()>> {
    let mut sites = heap_rows(nodes.len())?;
    for node in nodes {
        add_site(&mut sites, Some(node), Some(key))?;
    }
    Ok(sites)
}

impl ConfigDefect {
    /// This defect as fields. `node` names the config it was found in, when
    /// the caller has a name for it; a config judged on its own has none.
    pub fn finding(&self, node: Option<&str>) -> Result<Finding, CapacityFull<()>> {
        let (endpoint, keys): (Option<&str>, &[&str]) = match self {
            ConfigDefect::MalformedEndpoint { endpoint, list }
            | ConfigDefect::UnknownProtocol { endpoint, list, .. }
            | ConfigDefect::ProtocolNotCompiledIn { endpoint, list, .. } => {
                (Some(endpoint), &[list.key()])
            }
            ConfigDefect::DuplicateListenEndpoint { endpoint } => {
                (Some(endpoint), &[EndpointList::Listen.key()])
            }
            // The three places that could have given the node a peer, in the
            // order the sentence lists them.
            ConfigDefect::Unreachable => (
                None,
                &[
                    EndpointList::Connect.key(),
                    EndpointList::Listen.key(),
                    KEY_SCOUTING_MULTICAST,
                ],
            ),
            ConfigDefect::QosWithLowlatency => (None, &[KEY_UNICAST_QOS, KEY_UNICAST_LOWLATENCY]),
            ConfigDefect::ZeroBatchSize => (None, &[KEY_BATCH_SIZE]),
            ConfigDefect::ZeroLease => (None, &[KEY_LEASE]),
            ConfigDefect::ZeroKeepAlive => (None, &[KEY_KEEP_ALIVE]),
            ConfigDefect::ZeroAcceptTimeout => (None, &[KEY_ACCEPT_TIMEOUT]),
            ConfigDefect::ZeroAcceptPending => (None, &[KEY_ACCEPT_PENDING]),
            ConfigDefect::ZeroMaxLinks => (None, &[KEY_MAX_LINKS]),
        };
        Finding::describing(self, endpoint, sites_in(node, keys)?)
    }
}

impl ConfigIngestError {
    /// This refusal as fields. `node` names the config that was refused, when
    /// the caller has a name for it.
    ///
    /// A refusal that is not about any one key — the text is not JSON5, or its
    /// top level is not an object — keeps its node and has no key.
    pub fn finding(&self, node: Option<&str>) -> Result<Finding, CapacityFull<()>> {
        let key: Option<&str> = match self {
            ConfigIngestError::Syntax(_) | ConfigIngestError::NotAnObject => None,
            ConfigIngestError::WrongType { path, .. }
            | ConfigIngestError::OutOfRange { path, .. }
            | ConfigIngestError::UnreadableNumber { path, .. }
            | ConfigIngestError::MalformedZid { path, .. }
            | ConfigIngestError::NotInBuild { path, .. } => Some(*path),
            ConfigIngestError::UnknownMode { .. } => Some(KEY_MODE),
            ConfigIngestError::UnknownKey { path } => Some(path.as_str()),
            ConfigIngestError::PoliciesRefused { .. } => Some(KEY_EXT),
            ConfigIngestError::ConnectPastLimit { .. } => Some(EndpointList::Connect.key()),
        };
        Finding::describing(self, None, sites_in(node, key.as_slice())?)
    }
}

/// `access_control/rules`.
#[cfg(feature = "access-acl")]
const KEY_ACL_RULES: &str = "access_control/rules";
/// `access_control/subjects`.
#[cfg(feature = "access-acl")]
const KEY_ACL_SUBJECTS: &str = "access_control/subjects";
/// `access_control/policies`.
#[cfg(feature = "access-acl")]
const KEY_ACL_POLICIES: &str = "access_control/policies";

#[cfg(feature = "access-acl")]
impl crate::zenoh_config::AclCompileError {
    /// This refusal as fields. The document was read, and its
    /// `access_control` subtree cannot become a policy.
    ///
    /// An id that is blank or given twice can sit in any of the three lists
    /// and the refusal does not say which, so it blames all three, as
    /// `Unreachable` blames every key that could have given a node a peer. A
    /// literal the reader accepted and the engine does not know is this
    /// reader's defect, not the document's, and blames no key.
    pub fn finding(&self, node: Option<&str>) -> Result<Finding, CapacityFull<()>> {
        let keys: &[&str] = match self {
            Self::BlankId | Self::DuplicateId { .. } => {
                &[KEY_ACL_RULES, KEY_ACL_SUBJECTS, KEY_ACL_POLICIES]
            }
            Self::EmptyPolicy { .. } => &[KEY_ACL_POLICIES],
            Self::UnknownRule { .. } => &[KEY_ACL_POLICIES],
            Self::UnknownSubject { .. } => &[KEY_ACL_POLICIES],
            Self::BlankUsername { .. } => &[KEY_ACL_SUBJECTS],
            Self::BlankCertCommonName { .. } => &[KEY_ACL_SUBJECTS],
            Self::VocabularyDrift { .. } => &[],
        };
        Finding::describing(self, None, sites_in(node, keys)?)
    }
}

impl TopologyDefect {
    /// This defect as fields. The nodes are already named inside the defect,
    /// by whatever name the verdict was asked with.
    pub fn finding(&self) -> Result<Finding, CapacityFull<()>> {
        match self {
            TopologyDefect::DanglingConnectTarget { node, endpoint } => Finding::describing(
                self,
                Some(endpoint),
                sites_in(Some(node), &[EndpointList::Connect.key()])?,
            ),
            TopologyDefect::ListenEndpointCollision { endpoint, nodes } => Finding::describing(
                self,
                Some(endpoint),
                sites_of(nodes, EndpointList::Listen.key())?,
            ),
            TopologyDefect::NoNodeAccepts { nodes } => {
                Finding::describing(self, None, sites_of(nodes, KEY_MODE)?)
            }
            // Declared at argv: about an endpoint, and in no config at all.
            TopologyDefect::UnusedExternalListener { endpoint }
            | TopologyDefect::MalformedExternalListener { endpoint } => {
                Finding::describing(self, Some(endpoint), Vec::new())
            }
            TopologyDefect::ExternalShadowsListener { endpoint, node } => Finding::describing(
                self,
                Some(endpoint),
                sites_in(Some(node), &[EndpointList::Listen.key()])?,
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zenoh_config::{
        honours_config_key, validate_labelled_topology, validate_topology, LabelledNode, WhatAmI,
        ZenohNodeConfig,
    };
    use wz_session_core::json5::{self, Json5Value, UpstreamNumberError};

    /// A node with an `id` and no scouting, so the only defects a set of them
    /// raises are the ones the case is about.
    fn node(mode: WhatAmI, id: &str) -> ZenohNodeConfig {
        ZenohNodeConfig {
            mode,
            id: Some(String::from(id)),
            multicast_scouting: false,
            ..Default::default()
        }
    }

    /// What a refusal of the heap would say here, where it has room.
    const ROOM: &str = "the heap has room for a finding";

    /// A site a finding is held to.
    fn site(node: Option<&str>, key: Option<&str>) -> BlamedSite {
        BlamedSite::at(node, key).expect(ROOM)
    }

    /// The variant name of `defect`.
    fn name_of(defect: &dyn Debug) -> String {
        let mut name = String::new();
        write_variant_name(defect, &mut name);
        name
    }

    fn keys_of(finding: &Finding) -> Vec<&str> {
        finding
            .sites
            .iter()
            .filter_map(|site| site.key.as_deref())
            .collect()
    }

    /// An `access_control` subtree that was read and cannot become a policy
    /// blames the list the refusal is about, under the refusal's own name.
    #[cfg(feature = "access-acl")]
    #[test]
    fn an_acl_compile_refusal_blames_the_list_it_is_about() {
        use crate::zenoh_config::AclCompileError;
        let unknown = AclCompileError::UnknownRule {
            id: String::from("ghost"),
            index: 1,
        }
        .finding(Some("west"))
        .expect(ROOM);
        assert_eq!(unknown.variant, "UnknownRule");
        assert_eq!(keys_of(&unknown), vec!["access_control/policies"]);
        assert_eq!(unknown.sites[0].node.as_deref(), Some("west"));

        let blank = AclCompileError::BlankCertCommonName {
            subject: String::from("s1"),
        }
        .finding(None)
        .expect(ROOM);
        assert_eq!(keys_of(&blank), vec!["access_control/subjects"]);

        let twice = AclCompileError::DuplicateId {
            id: String::from("r1"),
        }
        .finding(None)
        .expect(ROOM);
        assert_eq!(
            keys_of(&twice),
            vec![
                "access_control/rules",
                "access_control/subjects",
                "access_control/policies"
            ]
        );

        let drift = AclCompileError::VocabularyDrift {
            literal: String::from("x"),
        }
        .finding(None)
        .expect(ROOM);
        assert!(keys_of(&drift).is_empty());
        assert_eq!(drift.sites.len(), 1, "a finding always has a site");
    }

    /// The whole point of the field: the same string sitting in the OTHER list
    /// blames the OTHER key, so the key is the list the endpoint was read
    /// from and not something found by searching for it afterwards.
    #[test]
    fn an_endpoint_defect_blames_the_list_it_was_read_from() {
        let config = ZenohNodeConfig::default()
            .listening_on("nonsense")
            .connecting_to("nonsense");
        let findings: Vec<Finding> = config
            .validate()
            .iter()
            .map(|defect| defect.finding(None).expect(ROOM))
            .collect();
        assert_eq!(findings.len(), 2, "{findings:?}");
        // Listen is judged first, and that order is the verdict's own.
        assert_eq!(
            findings[0].sites,
            vec![site(None, Some("listen/endpoints"))]
        );
        assert_eq!(
            findings[1].sites,
            vec![site(None, Some("connect/endpoints"))]
        );
        for finding in &findings {
            assert_eq!(finding.variant, "MalformedEndpoint");
            assert_eq!(finding.endpoint.as_deref(), Some("nonsense"));
        }

        // The same holds for the other two endpoint defects, and for the
        // build-scoped one that only the reader-aware verdict raises.
        let config = ZenohNodeConfig::default()
            .connecting_to("carrier-pigeon/aviary:1")
            .connecting_to("vsock/2:7447");
        let findings: Vec<Finding> = config
            .validate_for_build(Some(&["tcp"]))
            .iter()
            .map(|defect| defect.finding(None).expect(ROOM))
            .collect();
        let variants: Vec<&str> = findings.iter().map(|f| f.variant.as_str()).collect();
        assert_eq!(variants, ["UnknownProtocol", "ProtocolNotCompiledIn"]);
        for finding in &findings {
            assert_eq!(keys_of(finding), ["connect/endpoints"]);
        }
    }

    /// A key path a defect blames has to be a place the offending value can be
    /// FOUND: the emitted document is where a config with that value writes it,
    /// so a spelling that is not there is a key nobody could look under.
    #[test]
    fn a_blamed_key_is_where_the_offending_value_is_written() {
        let unreachable = ZenohNodeConfig::default().with_multicast_scouting(false);
        let qos_lowlatency = ZenohNodeConfig {
            qos: true,
            lowlatency: true,
            ..Default::default()
        };
        let zero_batch = ZenohNodeConfig {
            batch_size: 0,
            ..Default::default()
        };
        let zero_lease = ZenohNodeConfig {
            lease_ms: 0,
            ..Default::default()
        };
        let zero_keep_alive = ZenohNodeConfig {
            keep_alive: 0,
            ..Default::default()
        };
        let zero_accept_timeout = ZenohNodeConfig {
            accept_timeout_ms: 0,
            ..Default::default()
        };
        let zero_accept_pending = ZenohNodeConfig {
            accept_pending: 0,
            ..Default::default()
        };
        let zero_links = ZenohNodeConfig {
            max_links: 0,
            ..Default::default()
        };
        let duplicated = ZenohNodeConfig::default()
            .listening_on("tcp/10.0.0.5:7447")
            .listening_on("tcp/10.0.0.5:7447");
        let cases: [(&str, ZenohNodeConfig); 9] = [
            ("Unreachable", unreachable),
            ("QosWithLowlatency", qos_lowlatency),
            ("ZeroBatchSize", zero_batch),
            ("ZeroLease", zero_lease),
            ("ZeroKeepAlive", zero_keep_alive),
            ("ZeroAcceptTimeout", zero_accept_timeout),
            ("ZeroAcceptPending", zero_accept_pending),
            ("ZeroMaxLinks", zero_links),
            ("DuplicateListenEndpoint", duplicated),
        ];
        for (variant, config) in cases {
            let document = json5::parse(&config.to_json5()).expect("the emitter writes JSON5");
            let findings: Vec<Finding> = config
                .validate()
                .iter()
                .map(|defect| defect.finding(None).expect(ROOM))
                .filter(|finding| finding.variant == variant)
                .collect();
            assert_eq!(findings.len(), 1, "{variant}: {findings:?}");
            for key in keys_of(&findings[0]) {
                let value = document.get(key);
                assert!(
                    value.is_some(),
                    "{variant} blames `{key}`, which the emitted document does not carry"
                );
                if let (Some(Json5Value::Array(items)), Some(endpoint)) =
                    (value, findings[0].endpoint.as_deref())
                {
                    assert!(
                        items.contains(&Json5Value::String(String::from(endpoint))),
                        "{variant}: `{key}` does not hold the endpoint {endpoint:?} it is blamed for"
                    );
                }
            }
        }
    }

    /// Every key a defect can blame is one the READER honours. A spelling typed
    /// into a `match` arm and later renamed in the honoured list would keep
    /// compiling and point a consumer at a key that no longer exists.
    #[test]
    fn every_blamed_key_is_one_the_reader_honours() {
        let endpoint = || String::from("x");
        let node = || String::from("n");
        let mut findings: Vec<Finding> = Vec::new();
        for list in [EndpointList::Listen, EndpointList::Connect] {
            findings.push(
                ConfigDefect::MalformedEndpoint {
                    endpoint: endpoint(),
                    list,
                }
                .finding(None)
                .expect(ROOM),
            );
            findings.push(
                ConfigDefect::UnknownProtocol {
                    endpoint: endpoint(),
                    protocol: endpoint(),
                    list,
                }
                .finding(None)
                .expect(ROOM),
            );
            findings.push(
                ConfigDefect::ProtocolNotCompiledIn {
                    endpoint: endpoint(),
                    protocol: endpoint(),
                    list,
                }
                .finding(None)
                .expect(ROOM),
            );
        }
        for defect in [
            ConfigDefect::DuplicateListenEndpoint {
                endpoint: endpoint(),
            },
            ConfigDefect::Unreachable,
            ConfigDefect::QosWithLowlatency,
            ConfigDefect::ZeroBatchSize,
            ConfigDefect::ZeroLease,
            ConfigDefect::ZeroKeepAlive,
            ConfigDefect::ZeroAcceptTimeout,
            ConfigDefect::ZeroAcceptPending,
            ConfigDefect::ZeroMaxLinks,
        ] {
            findings.push(defect.finding(None).expect(ROOM));
        }
        for defect in [
            TopologyDefect::DanglingConnectTarget {
                node: node(),
                endpoint: endpoint(),
            },
            TopologyDefect::ListenEndpointCollision {
                endpoint: endpoint(),
                nodes: vec![node(), node()],
            },
            TopologyDefect::NoNodeAccepts {
                nodes: vec![node()],
            },
            TopologyDefect::UnusedExternalListener {
                endpoint: endpoint(),
            },
            TopologyDefect::ExternalShadowsListener {
                endpoint: endpoint(),
                node: node(),
            },
            TopologyDefect::MalformedExternalListener {
                endpoint: endpoint(),
            },
        ] {
            findings.push(defect.finding().expect(ROOM));
        }
        findings.push(
            ConfigIngestError::UnknownMode {
                value: String::from("gateway"),
            }
            .finding(None)
            .expect(ROOM),
        );
        #[cfg(feature = "access-acl")]
        for refusal in [
            crate::zenoh_config::AclCompileError::BlankId,
            crate::zenoh_config::AclCompileError::DuplicateId { id: node() },
            crate::zenoh_config::AclCompileError::EmptyPolicy { index: 0 },
            crate::zenoh_config::AclCompileError::UnknownRule {
                id: node(),
                index: 0,
            },
            crate::zenoh_config::AclCompileError::UnknownSubject {
                id: node(),
                index: 0,
            },
            crate::zenoh_config::AclCompileError::BlankUsername { subject: node() },
            crate::zenoh_config::AclCompileError::BlankCertCommonName { subject: node() },
        ] {
            findings.push(refusal.finding(None).expect(ROOM));
        }
        assert!(findings.len() > 15, "the population shrank: {findings:?}");
        for finding in &findings {
            for key in keys_of(finding) {
                // Honoured by the node, or by a C ABI session ([`C_ABI_SESSION_HONOURED_KEYS`]):
                // a defect in a key either reads is one writing the key can cause.
                assert!(
                    honours_config_key(key),
                    "{} blames `{key}`, which the reader does not honour",
                    finding.variant
                );
            }
        }
    }

    /// The refusals a document can draw, each read through the real ingest so
    /// the key asserted is the one the reader named and not one this test made
    /// up.
    #[test]
    fn a_refused_document_blames_the_key_the_reader_named() {
        for (document, variant, key) in [
            (r#"{ "mode": "gateway" }"#, "UnknownMode", Some("mode")),
            (r#"{ "mode": 5 }"#, "WrongType", Some("mode")),
            (
                r#"{ "transport": { "link": { "tx": { "batch_size": 65536 } } } }"#,
                "OutOfRange",
                Some("transport/link/tx/batch_size"),
            ),
            (
                r#"{ "routing": { "router": { "linkstate": { "transport_weights":
                     [ { "dst_zid": "ABC", "weight": 10 } ] } } } }"#,
                "MalformedZid",
                Some("routing/router/linkstate/transport_weights"),
            ),
            (
                r#"{ "routing": { "router": { "linkstate": { "transport_weights":
                     { "dst_zid": "1", "weight": 10 } } } } }"#,
                "UnknownKey",
                Some("routing/router/linkstate/transport_weights/dst_zid"),
            ),
            ("[]", "NotAnObject", None),
            ("{", "Syntax", None),
            (
                r#"{ "zext": { "policies": { "key-set": "ajar" } } }"#,
                "PoliciesRefused",
                Some(KEY_EXT),
            ),
        ] {
            let error = ZenohNodeConfig::from_json5(document).unwrap_err();
            let finding = error.finding(Some("edge")).expect(ROOM);
            assert_eq!(finding.variant, variant, "{document}");
            assert_eq!(finding.message, error.to_string());
            assert_eq!(finding.endpoint, None);
            // The node is kept even when no key is at fault: the caller still
            // needs to know WHICH config was refused.
            assert_eq!(finding.sites, vec![site(Some("edge"), key)], "{document}");
        }

        // Not reachable from a document a test can spell without also writing
        // an oversize literal into the emitted config, so it is built directly.
        let unreadable = ConfigIngestError::UnreadableNumber {
            path: "transport/link/tx/batch_size",
            reason: UpstreamNumberError::NotAnI64(String::from("99999999999999999999")),
        };
        assert_eq!(
            unreadable.finding(None).expect(ROOM).sites,
            vec![site(None, Some("transport/link/tx/batch_size"))]
        );

        // Which documents draw this one depends on the capabilities of the build, so it is built
        // directly too: it blames the key whose reader the build lacks.
        let unbuilt = ConfigIngestError::NotInBuild {
            path: "low_pass_filter",
            capability: "access-quota",
        };
        let finding = unbuilt.finding(Some("edge")).expect(ROOM);
        assert_eq!(finding.variant, "NotInBuild");
        assert_eq!(
            finding.sites,
            vec![site(Some("edge"), Some("low_pass_filter"))]
        );
    }

    /// The topology defects, each raised by the verdict itself over sets a
    /// reader would recognise, and each blaming the nodes and key it should.
    #[test]
    fn a_topology_defect_blames_each_node_it_is_about() {
        let dial = node(WhatAmI::Client, "A").connecting_to("tcp/10.0.0.9:7447");
        let router = node(WhatAmI::Router, "R").listening_on("tcp/10.0.0.5:7447");
        let dangling = validate_topology(&[dial.clone(), router.clone()]);
        assert_eq!(dangling.len(), 1, "{dangling:?}");
        let finding = dangling[0].finding().expect(ROOM);
        assert_eq!(finding.variant, "DanglingConnectTarget");
        assert_eq!(finding.endpoint.as_deref(), Some("tcp/10.0.0.9:7447"));
        assert_eq!(
            finding.sites,
            vec![site(Some("A"), Some("connect/endpoints"))]
        );

        let twin = node(WhatAmI::Router, "S").listening_on("tcp/10.0.0.5:7447");
        let collision = validate_topology(&[router, twin]);
        assert_eq!(collision.len(), 1, "{collision:?}");
        let finding = collision[0].finding().expect(ROOM);
        assert_eq!(finding.variant, "ListenEndpointCollision");
        assert_eq!(
            finding.sites,
            vec![
                site(Some("R"), Some("listen/endpoints")),
                site(Some("S"), Some("listen/endpoints")),
            ],
            "one site per claimant"
        );

        let clients = validate_topology(&[
            node(WhatAmI::Client, "A").connecting_to("tcp/10.0.0.5:7447"),
            node(WhatAmI::Client, "B").connecting_to("tcp/10.0.0.5:7447"),
        ]);
        let finding = clients
            .iter()
            .find(|defect| matches!(defect, TopologyDefect::NoNodeAccepts { .. }))
            .expect("an all-client set is called out")
            .finding()
            .expect(ROOM);
        assert_eq!(finding.endpoint, None);
        assert_eq!(
            finding.sites,
            vec![site(Some("A"), Some("mode")), site(Some("B"), Some("mode")),],
            "the defect is about every node, and says which"
        );

        // The three external-declaration defects. Two of them are about no
        // config at all, and must still be one site rather than none.
        let a = node(WhatAmI::Client, "A").connecting_to("tcp/10.0.0.9:7447");
        let r = node(WhatAmI::Router, "R").listening_on("tcp/10.0.0.5:7447");
        let nodes = [LabelledNode::new(None, &a), LabelledNode::new(None, &r)];
        let verdict = validate_labelled_topology(
            &nodes,
            &[
                String::from("tcp/10.0.0.9:7447"),
                String::from("tcp/10.0.0.5:7447"),
                String::from("tcp/10.0.0.77:7447"),
                String::from("not-an-endpoint"),
            ],
        );
        let mut by_variant: Vec<(String, Finding)> = verdict
            .defects
            .iter()
            .map(|defect| {
                let finding = defect.finding().expect(ROOM);
                (finding.variant.clone(), finding)
            })
            .collect();
        by_variant.sort_by(|a, b| a.0.cmp(&b.0));
        let names: Vec<&str> = by_variant.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(
            names,
            [
                "ExternalShadowsListener",
                "MalformedExternalListener",
                "UnusedExternalListener"
            ],
            "{verdict:?}"
        );
        assert_eq!(
            by_variant[0].1.sites,
            vec![site(Some("R"), Some("listen/endpoints"))]
        );
        assert_eq!(by_variant[1].1.sites, vec![site(None, None)]);
        assert_eq!(by_variant[1].1.endpoint.as_deref(), Some("not-an-endpoint"));
        assert_eq!(by_variant[2].1.sites, vec![site(None, None)]);
    }

    /// A caller's label wins over the config's `id`, which wins over the
    /// position; the labelled entry point is the same verdict as the unlabelled
    /// one and differs only in what it calls its nodes.
    #[test]
    fn a_topology_verdict_calls_a_node_by_the_name_it_was_given() {
        let with_id = node(WhatAmI::Client, "zid-1").connecting_to("tcp/10.0.0.9:7447");
        let without_id = ZenohNodeConfig {
            mode: WhatAmI::Client,
            multicast_scouting: false,
            ..Default::default()
        }
        .connecting_to("tcp/10.0.0.9:7448");
        let labelled = ZenohNodeConfig {
            mode: WhatAmI::Client,
            multicast_scouting: false,
            id: Some(String::from("zid-3")),
            ..Default::default()
        }
        .connecting_to("tcp/10.0.0.9:7449");

        let nodes = [
            LabelledNode::new(None, &with_id),
            LabelledNode::new(None, &without_id),
            LabelledNode::new(Some("gateway-west"), &labelled),
        ];
        let verdict = validate_labelled_topology(&nodes, &[]);
        let dangling: Vec<&str> = verdict
            .defects
            .iter()
            .filter_map(|defect| match defect {
                TopologyDefect::DanglingConnectTarget { node, .. } => Some(node.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            dangling,
            ["zid-1", "node[1]", "gateway-west"],
            "id, then position, and a label over an id"
        );
        assert!(verdict.defects.contains(&TopologyDefect::NoNodeAccepts {
            nodes: vec![
                String::from("zid-1"),
                String::from("node[1]"),
                String::from("gateway-west"),
            ],
        }));

        // The unlabelled entry point IS this one with no labels.
        let plain = [with_id.clone(), without_id.clone(), labelled.clone()];
        let unlabelled = [
            LabelledNode::new(None, &plain[0]),
            LabelledNode::new(None, &plain[1]),
            LabelledNode::new(None, &plain[2]),
        ];
        assert_eq!(
            validate_labelled_topology(&unlabelled, &[]).defects,
            validate_topology(&plain)
        );

        // A label is a name and not an identity: two nodes sharing one are
        // still two nodes, and their collision is still a collision.
        let x = node(WhatAmI::Router, "x").listening_on("tcp/10.0.0.5:7447");
        let y = node(WhatAmI::Router, "y").listening_on("tcp/10.0.0.5:7447");
        let same = [
            LabelledNode::new(Some("edge"), &x),
            LabelledNode::new(Some("edge"), &y),
        ];
        assert_eq!(
            validate_labelled_topology(&same, &[]).defects,
            vec![TopologyDefect::ListenEndpointCollision {
                endpoint: String::from("tcp/10.0.0.5:7447"),
                nodes: vec![String::from("edge"), String::from("edge")],
            }]
        );
    }

    /// The name is read off `Debug` for every enum shape, and a finding always
    /// has somewhere to point.
    #[test]
    fn a_finding_names_its_variant_and_always_has_a_site() {
        assert_eq!(name_of(&ConfigDefect::Unreachable), "Unreachable");
        assert_eq!(name_of(&ConfigIngestError::NotAnObject), "NotAnObject");
        assert_eq!(
            name_of(&ConfigIngestError::Syntax(
                json5::parse("{").expect_err("an unterminated object")
            )),
            "Syntax",
            "a tuple variant"
        );
        assert_eq!(
            name_of(&ConfigDefect::MalformedEndpoint {
                endpoint: String::from("x"),
                list: EndpointList::Listen,
            }),
            "MalformedEndpoint",
            "a struct variant"
        );

        let bare = Finding::describing(&ConfigDefect::Unreachable, None, Vec::new()).expect(ROOM);
        assert_eq!(bare.sites, vec![site(None, None)]);
        let named = ConfigDefect::ZeroLease.finding(Some("edge")).expect(ROOM);
        assert_eq!(
            named.sites,
            vec![site(Some("edge"), Some("transport/link/tx/lease"))]
        );
        assert_eq!(named.message, ConfigDefect::ZeroLease.to_string());
    }
}
