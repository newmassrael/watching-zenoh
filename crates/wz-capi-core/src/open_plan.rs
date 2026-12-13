// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a configuration document means for an open of this engine: the plan of
//! `wz_open_plan::open_plan`, read for what this engine carries ([`TokioEngine`]), joined with
//! the calling ABI's own choices ([`AbiChoices`]) into the arguments this engine's open takes
//! ([`OpenArguments`]).
//!
//! The reading and its refusals are one for every engine and live with the reader
//! (docs/design/tokio-engine-exit.md, step T1a); what is this engine's is what it carries, stated
//! from its own features, and the running of the open ([`OpenArguments::run`]), which hands the
//! plan to [`open_blocking`].

pub use wz_open_plan::open_plan::{
    dial_role, is_section_of_keys_with_a_state, key_state, resolve_policy, resolve_snapshot,
    session_defaults_of, session_key_state, EngineBuild, EngineCarries, KeyState, OpenPlan,
    OpenRefusal, SessionReach, ShmKeys, StatedEndpoints, StatedTxQueue, INLINE_CERTIFICATE_KEYS,
    NODE_KEYS_THE_ENGINE_DOES_NOT_ACT_ON,
};
use wz_runtime_tokio::session::LocalDeliveryDrain;
use wz_runtime_tokio::session_glue::{TxQueueConf, WhatAmI};

use crate::drive::{
    open_blocking, CapiTlsConfig, DialPhase, FaceDrive, OpenError, OpenStance, SessionState,
};
use crate::faces::OpenShmClients;
use crate::node_auth::NodeAuth;
use crate::node_policy::NodePolicy;

/// This engine, as a plan is read for it: what its build carries, stated from its own features.
pub enum TokioEngine {}

impl EngineBuild for TokioEngine {
    const CARRIES: EngineCarries = EngineCarries {
        peer: cfg!(feature = "peer"),
        scout: cfg!(feature = "scout"),
        scout_answer: cfg!(feature = "peer"),
        scout_autoconnect: cfg!(feature = "peer"),
        gossip: cfg!(feature = "gossip"),
        router_node: cfg!(feature = "router-node"),
        timestamping: cfg!(feature = "timestamping"),
        namespace: cfg!(feature = "routing-namespace"),
        multicast_compression: cfg!(feature = "transport_compression"),
        tls: cfg!(any(feature = "transport_tls", feature = "transport_quic")),
        // The runtime's TLS configs are made of the material at the open.
        tls_at_link: false,
        auth_usrpwd: cfg!(feature = "auth_usrpwd"),
        auth_pubkey: cfg!(feature = "auth_pubkey"),
        interceptors: cfg!(feature = "interceptors"),
        shared_memory: cfg!(feature = "transport-shm"),
        // The runtime lays a link kind's keys under its locators where its session's config is
        // given them (`LinkDefaults`), and the arguments of an open give it none.
        link_expiry: false,
        unixpipe_mode: false,
        // Stated as this engine was read before they were named, and not checked against its
        // open: no plan check runs for this engine, which is leaving
        // (docs/design/tokio-engine-exit.md).
        interest_timeout: true,
        link_weights: true,
        peer_linkstate: true,
        // The open lays the plan's buffers of each stream kind under every endpoint of the kind it
        // dials and binds (`OpenStance::link_defaults`).
        link_socket_buffers: true,
        // The arguments of an open carry no filter to the runtime's sessions: the node's stats
        // registry that installs them is a host's (`NodeStats::set_key_filters`), not this open's.
        stats_filters: false,
    };
}

/// A plan joined with the calling ABI's own choices ([`AbiChoices`]), giving what this engine's
/// open takes. A trait because the plan is the reader's type and the arguments are this engine's.
pub trait IntoArguments {
    /// Join the plan with the calling ABI's own choices, giving what this engine's open takes.
    fn into_arguments(self, abi: AbiChoices) -> OpenArguments;
}

impl IntoArguments for OpenPlan {
    fn into_arguments(self, abi: AbiChoices) -> OpenArguments {
        #[allow(unused_mut)]
        let mut offer = self.offer;
        #[cfg(feature = "session-extshm")]
        if abi.offer_shm {
            offer = offer.with_shm(self.shm.enabled);
        }
        #[cfg(not(feature = "session-extshm"))]
        debug_assert!(
            !abi.offer_shm,
            "a build without session-extshm cannot offer shared memory"
        );
        let mut groups = self.groups;
        if !abi.groups_report_shm {
            for group in &mut groups {
                group.is_shm = false;
            }
        }
        OpenArguments {
            connect: self.connect,
            listen: self.listen,
            tls: self.tls,
            role: self.role,
            dial: self.dial,
            stance: OpenStance {
                tx_queue: self.tx_queue.over(abi.tx_queue),
                batch_size: self.batch_size,
                lease_ms: self.lease_ms,
                keep_alive: self.keep_alive,
                sn_resolution: self.sn_resolution,
                accept: self.accept,
                link_rx: self.link_rx,
                offer,
                zid: self.zid,
                start_read_task: abi.start_read_task,
                timestamping: self.timestamping,
                shm_clients: abi.shm_clients,
                local_delivery: abi.local_delivery,
                liveliness_to_self: abi.liveliness_to_self,
                #[cfg(feature = "node-scouting")]
                scouting: self.scouting,
                initial_interest: abi.initial_interest,
                reply_keys: abi.reply_keys,
                #[cfg(feature = "gossip")]
                gossip: self.gossip,
                // A plan read for this engine holds no gossip where it carries none.
                #[cfg(not(feature = "gossip"))]
                gossip: None,
                listen_phase: self.listen_phase,
                face_drive: abi.face_drive,
                auth: self.auth.as_ref().map(NodeAuth::from_statement),
                policy: NodePolicy::from_statement(&self.policy),
                namespace: self.namespace,
                gateway_south: self.gateway_south,
                groups,
                session_defaults: self.session,
                // A document states no time base: one is the program's object, which only a door
                // that takes it from the program hands an open.
                #[cfg(feature = "time-base")]
                time_base: None,
                session_policy: self.session_policy,
                session_limits: self.session_limits,
                runtime_limits: self.runtime_limits,
                // A plan is read for the ABIs of zenoh's API, which refuse a key not in canon form
                // where it is made.
                key_gate: wz_runtime_tokio::session_glue::OutboundKeyGate::Canon,
                // zenoh's API holds as many gets pending as the heap holds.
                pending_gets: crate::pending_gets::PendingGetBounds::UNBOUNDED,
                // A plan reads a zenoh configuration document, which names no transport of the
                // program's.
                #[cfg(feature = "app-transport")]
                app_transport: None,
                link_defaults: wz_runtime_tokio::link_socket::LinkDefaults::of_stream_buffers(
                    self.link_socket_buffers.tcp(),
                    self.link_socket_buffers.tls(),
                ),
            },
        }
    }
}

/// The decisions that belong to the calling ABI and not to the document. They join the plan at
/// [`IntoArguments::into_arguments`], so the plan is one value for every ABI.
pub struct AbiChoices {
    /// The transmit model: zenoh's bounded queue ([`TxQueueConf::of_snapshot`]) or pico's
    /// caller-thread write ([`TxQueueConf::pico_of_snapshot`]), each under the plan's
    /// [`OpenPlan::session_policy`].
    pub tx_queue: TxQueueConf,
    /// Whether the session's read task runs from the start.
    pub start_read_task: bool,
    /// Who runs the callbacks of a delivery the session makes to itself.
    pub local_delivery: LocalDeliveryDrain,
    /// Whether the session's liveliness tokens are told to its own liveliness subscribers and
    /// answer its own liveliness gets: zenoh's are, zenoh-pico's are not.
    pub liveliness_to_self: bool,
    /// Whether a face reached as a north-bound peer is ended with the initial interest's Final.
    pub initial_interest: bool,
    /// How the session reads which reply keys a query accepts: the dialect of the ABI.
    pub reply_keys: wz_session_core::reply_acceptance::ReplyKeyDialect,
    /// Where the faces of the session are driven.
    pub face_drive: FaceDrive,
    /// The shared-memory reader the session is opened over.
    pub shm_clients: OpenShmClients,
    /// Whether this build's handshake offer carries shared memory (from [`ShmKeys::enabled`]).
    /// Needs the `session-extshm` feature.
    pub offer_shm: bool,
    /// Whether this build reports its multicast transports as shared-memory ones.
    pub groups_report_shm: bool,
}

/// What this engine's open takes: the arguments of [`open_blocking`], in one value, so a shell
/// can still adjust the stance (the shared-memory protocols) before running it.
pub struct OpenArguments {
    /// The unicast endpoints dialled.
    pub connect: Vec<String>,
    /// The unicast endpoints bound.
    pub listen: Vec<String>,
    /// The certificate material for the `tls/` and `quic/` links.
    pub tls: CapiTlsConfig,
    /// The role the node dials as.
    pub role: WhatAmI,
    /// How the dial keeps trying.
    pub dial: DialPhase,
    /// The rest of the open: what the session offers, holds and does.
    pub stance: OpenStance,
}

impl OpenArguments {
    /// Open the session on this engine: the part of an open that is not a reading.
    pub fn run(self) -> Result<SessionState, OpenError> {
        open_blocking(
            self.connect,
            self.listen,
            self.tls.into(),
            self.role,
            self.dial,
            self.stance,
        )
    }

    /// What the configuration asks of a router node that the node does not carry yet, by name
    /// (`None` when it asks nothing of the kind). A caller that opens the node reports this to
    /// whoever wrote the configuration; [`Self::run_router`] refuses the same asks.
    #[cfg(feature = "router-node")]
    pub fn router_refusal(&self) -> Option<&'static str> {
        crate::drive::router_refused_ask(&self.stance)
    }

    /// Open the node as a router: the router data plane run as a session, which the other roles
    /// are not (see [`crate::drive::RouterState`]). The role the plan resolved is the caller's
    /// to have asked for; what the node does not carry yet fails the open by name.
    #[cfg(feature = "router-node")]
    pub fn run_router(self) -> Result<crate::drive::RouterState, OpenError> {
        self.run_node(crate::drive::NodeRole::Router)
    }

    /// [`Self::run_router`] for a node of the given role: a peer that forwards between the
    /// sessions it accepts and dials is the same data plane at node mode Peer.
    #[cfg(feature = "router-node")]
    pub fn run_node(
        self,
        role: crate::drive::NodeRole,
    ) -> Result<crate::drive::RouterState, OpenError> {
        crate::drive::open_router_blocking(
            role,
            self.connect,
            self.listen,
            self.tls,
            self.dial,
            self.stance,
        )
    }
}

/// A build without the interceptors holds no traffic policy, so a config that states one does not
/// open; one that states none does. Run by the lane that builds without the feature, and by
/// nothing else: the default build has the feature.
#[cfg(all(test, not(feature = "interceptors")))]
mod without_interceptors {
    use super::*;

    /// Whichever half is missing, the reader or the mechanism, the open refuses a stated policy
    /// with one code.
    #[test]
    fn a_stated_policy_is_refused_as_security_whichever_half_is_missing() {
        for document in [
            r#"{ low_pass_filter: [ { messages: ["put"], key_exprs: ["a/**"], size_limit: 4 } ] }"#,
            r#"{ access_control: { enabled: true, default_permission: "deny" } }"#,
        ] {
            let plan = OpenPlan::resolve::<TokioEngine>(
                WhatAmI::Client,
                StatedEndpoints {
                    connect: vec!["tcp/127.0.0.1:1".to_owned()],
                    listen: Vec::new(),
                },
                Some(document),
                wz_runtime_tokio::policy::Original::ZenohC,
            );
            assert_eq!(plan.err(), Some(OpenRefusal::Security), "{document}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drive::DEFAULT_LEASE_MS;
    use crate::session_defaults::{PromotedMessages, SessionDefaults, ShmInit};
    use wz_runtime_tokio::accept_bounds::AcceptBounds;
    use wz_runtime_tokio::declaration_aggregation::DeclarationAggregation;
    use wz_runtime_tokio::policy::{Original, SessionPolicy, SnResolution};
    use wz_runtime_tokio::policy_document::Resolved;
    use wz_runtime_tokio::session_glue::{KeepAliveConf, LinkRxConf};
    use wz_runtime_tokio::startup_phase::PhasePolicy;
    use wz_runtime_tokio::zenoh_config::{ConfigIngestError, ZenohNodeConfig};
    use wz_session_core::limits::{RuntimeLimits, SessionLimits};

    /// The node a config document reads as, through the one reader an open uses.
    fn node_of(document: &str) -> ZenohNodeConfig {
        ZenohNodeConfig::from_json5(document)
            .expect("the document is one the reader accepts")
            .config
    }

    /// The plan for `document` as `role`, with `connect` and `listen` stated by the caller.
    fn plan_of(
        role: WhatAmI,
        connect: &[&str],
        listen: &[&str],
        document: &str,
    ) -> Result<OpenPlan, OpenRefusal> {
        let own = |list: &[&str]| list.iter().map(|text| (*text).to_owned()).collect();
        OpenPlan::resolve::<TokioEngine>(
            role,
            StatedEndpoints {
                connect: own(connect),
                listen: own(listen),
            },
            Some(document),
            Original::ZenohC,
        )
    }

    /// The refusal a document meets, for a document that must be refused.
    fn refusal_of(role: WhatAmI, connect: &[&str], listen: &[&str], document: &str) -> OpenRefusal {
        match plan_of(role, connect, listen, document) {
            Ok(plan) => panic!("{document} opened: {}", plan.describe()),
            Err(refusal) => refusal,
        }
    }

    /// A value of `subscriber-overload` other than the build default that the build's domain
    /// allows, by its id; the build default itself where the build allows one value.
    fn a_chosen_overload() -> &'static str {
        use wz_runtime_tokio::policy::SubscriberOverload;
        use wz_session_core::policy_binding::PolicyValue;

        <SubscriberOverload as PolicyValue>::ALL
            .iter()
            .copied()
            .find(|value| {
                *value != <SubscriberOverload as PolicyValue>::DEFAULT
                    && <SubscriberOverload as PolicyValue>::DOMAIN.contains(*value)
            })
            .unwrap_or(<SubscriberOverload as PolicyValue>::DEFAULT)
            .id()
    }

    /// The plan runs under the snapshot the document's `zext` member resolved to, and a document
    /// without the member, or no document, under the build defaults.
    #[test]
    fn the_plan_runs_under_the_policies_the_document_states() {
        let value = a_chosen_overload();
        let stated =
            format!(r#"{{ zext: {{ policies: {{ "subscriber-overload": "{value}" }} }} }}"#);
        let plan = plan_of(WhatAmI::Client, &["tcp/127.0.0.1:7447"], &[], &stated)
            .expect("a client told its router opens");
        assert_eq!(plan.session_policy.subscriber_overload().id(), value);
        let node = node_of(&stated);
        assert_eq!(
            resolve_policy(Some(&node), Original::ZenohC),
            node.policies.over_original(Original::ZenohC).policy
        );
        assert_eq!(
            plan.session_policy,
            node.policies.over_original(Original::ZenohC).policy
        );

        let plain = plan_of(WhatAmI::Client, &["tcp/127.0.0.1:7447"], &[], "{}")
            .expect("a client told its router opens");
        assert_eq!(
            plain.session_policy,
            SessionPolicy::of_original(Original::ZenohC)
        );
        for original in [Original::Zenoh, Original::ZenohC, Original::ZenohPico] {
            assert_eq!(
                resolve_policy(None, original),
                SessionPolicy::of_original(original),
                "{}",
                original.id()
            );
        }
    }

    /// A refused `zext` member refuses the open, before every refusal that reads the rest of the
    /// document: a client with nothing to dial is told of the member, not of its endpoints.
    #[test]
    fn a_refused_wz_member_refuses_the_open_first() {
        assert_eq!(
            refusal_of(
                WhatAmI::Client,
                &["tcp/127.0.0.1:7447"],
                &[],
                r#"{ zext: { policies: { "key-set": "ajar" } } }"#
            ),
            OpenRefusal::Policies
        );
        let nothing_to_dial = r#"{ scouting: { multicast: { enabled: false } } }"#;
        assert_eq!(
            refusal_of(WhatAmI::Client, &[], &[], nothing_to_dial),
            OpenRefusal::NothingToDial
        );
        assert_eq!(
            refusal_of(
                WhatAmI::Client,
                &[],
                &[],
                r#"{ scouting: { multicast: { enabled: false } }, zext: { limits: { NO_SUCH_LIMIT: 1 } } }"#
            ),
            OpenRefusal::Policies
        );
        assert_eq!(
            OpenRefusal::Policies.key(),
            "zext/profile, zext/policies, zext/limits"
        );
    }

    /// The plan holds the session limits the document's `zext/limits` states, for each member of
    /// the corpus every door is held to, as a node reads it; a member the reader refuses refuses
    /// the open as a refused `zext` member.
    #[test]
    fn the_plan_holds_the_session_limits_the_document_states() {
        use wz_session_core::limit_corpus::cases;

        for case in cases() {
            let planned = plan_of(
                WhatAmI::Client,
                &["tcp/127.0.0.1:7447"],
                &[],
                &case.document(),
            );
            match planned {
                Ok(plan) => {
                    assert!(case.node.is_selected(), "{}: opened", case.name);
                    if let Err(why) = case.node.check_session(&plan.session_limits) {
                        panic!("{}: {why}", case.name);
                    }
                    let node = node_of(&case.document());
                    assert_eq!(
                        resolve_snapshot(Some(&node), Original::ZenohC)
                            .limits
                            .session,
                        plan.session_limits,
                        "{}",
                        case.name
                    );
                }
                Err(refusal) => {
                    assert!(!case.node.is_selected(), "{}: {refusal:?}", case.name);
                    assert_eq!(refusal, OpenRefusal::Policies, "{}", case.name);
                }
            }
        }
        // No document is the build's limits.
        assert_eq!(
            resolve_snapshot(None, Original::ZenohC).limits.session,
            SessionLimits::defaults()
        );
    }

    /// The plan holds the runtime limits the document's `zext/limits` states for the node, for
    /// each member of the corpus the plan takes, and the build's with no document.
    #[test]
    fn the_plan_holds_the_runtime_limits_the_document_states() {
        use wz_session_core::limit_corpus::cases;

        for case in cases() {
            let Ok(plan) = plan_of(
                WhatAmI::Client,
                &["tcp/127.0.0.1:7447"],
                &[],
                &case.document(),
            ) else {
                assert!(!case.node.is_selected(), "{}: refused", case.name);
                continue;
            };
            if let Err(why) = case.node.check_runtime(&plan.runtime_limits) {
                panic!("{}: {why}", case.name);
            }
            let node = node_of(&case.document());
            assert_eq!(
                resolve_snapshot(Some(&node), Original::ZenohC)
                    .limits
                    .runtime,
                plan.runtime_limits,
                "{}",
                case.name
            );
        }
        assert_eq!(
            resolve_snapshot(None, Original::ZenohC).limits.runtime,
            RuntimeLimits::defaults()
        );
    }

    /// The limits of the process's machines a document states: one over the build's value refused
    /// by its name when the plan is made; the stated rows taken by the process's one snapshot
    /// while no machine of it has been made; and after one has, an open that states the same rows
    /// or none proceeds and one that states others is refused. One test, as the snapshot is the
    /// process's and the steps follow one another.
    #[test]
    fn an_open_holds_the_process_to_the_limits_of_its_machines() {
        use wz_session_core::caps;
        use wz_session_core::limit_binding::LimitSpec;
        use wz_session_core::limits::MessageCatalogEntries;

        let document = |value: usize| {
            format!("{{ zext: {{ limits: {{ MESSAGE_CATALOG_ENTRIES: {value} }} }} }}")
        };
        let plan = |value: usize| {
            plan_of(
                WhatAmI::Client,
                &["tcp/127.0.0.1:7447"],
                &[],
                &document(value),
            )
        };
        // Over the build's value, refused by name, or by the domain where it leaves the value out.
        match plan(caps::MESSAGE_CATALOG_ENTRIES + 1) {
            Err(OpenRefusal::ProcessLimitOverBuild { limit }) => {
                assert_eq!(limit, "MESSAGE_CATALOG_ENTRIES");
                assert_eq!(
                    OpenRefusal::ProcessLimitOverBuild { limit }.key(),
                    "zext/limits/MESSAGE_CATALOG_ENTRIES"
                );
            }
            Err(OpenRefusal::Policies) => {}
            other => panic!(
                "over the build's value: {:?}",
                other.map(|plan| plan.describe())
            ),
        }
        if MessageCatalogEntries::DOMAIN.is_singleton() || caps::MESSAGE_CATALOG_ENTRIES < 2 {
            return;
        }
        let none = plan_of(WhatAmI::Client, &["tcp/127.0.0.1:7447"], &[], "{}")
            .unwrap_or_else(|refusal| panic!("no limit: {refusal:?}"));
        assert!(none.process_limits.is_empty());
        let one = plan(1).unwrap_or_else(|refusal| panic!("one: {refusal:?}"));
        let two = plan(2).unwrap_or_else(|refusal| panic!("two: {refusal:?}"));
        assert_eq!(one.process_limits.message_catalog_entries, Some(1));
        // No machine of the process has been made: the open's rows become the process's.
        assert_eq!(one.admit_process_limits(), Ok(()));
        assert_eq!(
            wz_session_core::process_limits::snapshot::held().message_catalog_entries,
            1
        );
        // A machine is made under them.
        assert_eq!(
            wz_session_core::process_limits::snapshot::take().message_catalog_entries,
            1
        );
        assert_eq!(
            one.admit_process_limits(),
            Ok(()),
            "the same value proceeds"
        );
        assert_eq!(none.admit_process_limits(), Ok(()), "no value proceeds");
        assert_eq!(
            two.admit_process_limits(),
            Err(OpenRefusal::ProcessLimitsTaken),
            "another value is refused"
        );
        assert_eq!(
            wz_session_core::process_limits::snapshot::held().message_catalog_entries,
            1,
            "a refused open changes nothing"
        );
    }

    /// `count` endpoints to dial, each its own port.
    fn endpoints_to_dial(count: u16) -> Vec<String> {
        (0..count)
            .map(|port| format!("tcp/127.0.0.1:{}", 7447 + port))
            .collect()
    }

    /// `MAX_STATIC_CONNECT` with nothing stated: the heap holds no bound, so a node dials nine
    /// endpoints, more than a fixed image's rows, as it did before the limit was read.
    #[test]
    fn max_static_connect_with_nothing_stated_admits_nine() {
        use wz_session_core::limit_binding::Quota;
        assert_eq!(
            RuntimeLimits::defaults().max_static_connect(),
            Quota::UNBOUNDED
        );
        let nine = endpoints_to_dial(9);
        let texts: Vec<&str> = nine.iter().map(String::as_str).collect();
        let plan = plan_of(WhatAmI::Client, &texts, &[], "{}").expect("no bound is stated");
        assert_eq!(plan.connect, nine);
        let document = format!(
            r#"{{ connect: {{ endpoints: [{}] }} }}"#,
            nine.iter()
                .map(|endpoint| format!("{endpoint:?}"))
                .collect::<Vec<_>>()
                .join(", ")
        );
        assert!(ZenohNodeConfig::from_json5(&document).is_ok());
    }

    /// `MAX_STATIC_CONNECT` stated as two: a list of three, stated by the caller or by the
    /// document, refuses the open by the limit's name, and a list of two opens.
    #[test]
    fn max_static_connect_stated_as_two_refuses_three_by_name() {
        use wz_session_core::limit_binding::LimitSpec;
        use wz_session_core::limits::MaxStaticConnect;
        let limits = r#"zext: { limits: { MAX_STATIC_CONNECT: 2 } }"#;
        let stated = format!("{{ {limits} }}");
        let three = endpoints_to_dial(3);
        let texts: Vec<&str> = three.iter().map(String::as_str).collect();
        if MaxStaticConnect::DOMAIN.is_singleton() {
            // A build that keeps the build's value alone refuses the statement itself.
            assert_eq!(
                refusal_of(WhatAmI::Client, &texts, &[], &stated),
                OpenRefusal::Policies
            );
            return;
        }
        assert_eq!(
            refusal_of(WhatAmI::Client, &texts, &[], &stated),
            OpenRefusal::ConnectPastLimit
        );
        assert!(OpenRefusal::ConnectPastLimit
            .key()
            .contains("MAX_STATIC_CONNECT"));
        let in_document = format!(
            r#"{{ {limits}, connect: {{ endpoints: [{}] }} }}"#,
            three
                .iter()
                .map(|endpoint| format!("{endpoint:?}"))
                .collect::<Vec<_>>()
                .join(", ")
        );
        assert_eq!(
            ZenohNodeConfig::from_json5(&in_document).map(|_| ()),
            Err(ConfigIngestError::ConnectPastLimit {
                endpoints: 3,
                limit: wz_session_core::limit_binding::Quota::at_most(2),
            })
        );
        assert_eq!(
            refusal_of(WhatAmI::Client, &[], &[], &in_document),
            OpenRefusal::ConnectPastLimit
        );
        let plan = plan_of(WhatAmI::Client, &texts[..2], &[], &stated).expect("two are admitted");
        assert_eq!(plan.connect.len(), 2);
    }

    /// A peer is a forwarding node when it accepts sessions and asks nothing the node does not
    /// carry. One that scouts is a node only when it keeps its south apart: it is then the gateway
    /// of the nodes that find it, and the node scouts and dials what it finds. A peer that scouts
    /// and keeps no south apart is the registry of faces, which does not forward between them.
    #[cfg(all(feature = "router-node", feature = "scout"))]
    #[test]
    fn a_peer_that_scouts_is_a_node_only_when_it_holds_a_gateway() {
        let listening = |document: &str| {
            plan_of(WhatAmI::Peer, &[], &["tcp/127.0.0.1:0"], document)
                .expect("a document a peer opens with")
        };
        let scouting = r#"scouting: { multicast: { enabled: true, address: "224.7.7.7:7777" } }"#;
        let gateway =
            r#"gateway: { south: [ { filters: [ { negated: true, region_names: ["main"] } ] } ] }"#;
        assert!(
            !listening(&format!("{{ {scouting} }}")).peer_fits_node(),
            "a peer that scouts and holds no gateway is the registry of faces"
        );
        assert!(
            listening(&format!("{{ {scouting}, {gateway} }}")).peer_fits_node(),
            "a peer that scouts and holds a gateway is a node"
        );
        assert!(
            listening(r#"{ scouting: { multicast: { enabled: false } } }"#).peer_fits_node(),
            "a peer that does not scout is a node whatever its south"
        );
    }

    /// A client is a node only when it holds a south it keeps apart: it is told its router and
    /// its `gateway/south` names subregions, whether or not it accepts sessions. A client without
    /// them is the registry of faces, as every client was before.
    #[cfg(feature = "router-node")]
    #[test]
    fn a_client_is_a_node_only_when_it_holds_a_south_and_a_router() {
        let gateway =
            r#"{ gateway: { south: [ { filters: [ { modes: ["client", "peer"] } ] } ] } }"#;
        let client = |connect: &[&str], listen: &[&str], document: &str| {
            plan_of(WhatAmI::Client, connect, listen, document)
                .expect("a document a client opens with")
        };
        assert!(
            client(&["tcp/127.0.0.1:7447"], &["tcp/127.0.0.1:0"], gateway).client_fits_node(),
            "a client that listens, dials its router and holds a south is a node"
        );
        assert!(
            !client(&["tcp/127.0.0.1:7447"], &["tcp/127.0.0.1:0"], "{}").client_fits_node(),
            "a client with no south to keep apart has nothing to forward between"
        );
        assert!(
            client(&["tcp/127.0.0.1:7447"], &[], gateway).client_fits_node(),
            "a client that accepts no session dials the remotes it places in its south"
        );
        assert!(
            !client(&["tcp/127.0.0.1:7447"], &[], "{}").client_fits_node(),
            "a client that keeps no south apart and accepts no session is the registry of faces"
        );
        assert!(
            !client(&[], &["tcp/127.0.0.1:0"], gateway).client_fits_node(),
            "a client that is told no router has nothing north"
        );
    }

    /// Subregions of `gateway/south` are placed by a node alone, so an open that holds none is
    /// refused by the key and not run as the registry of faces: a router is a node whatever it
    /// holds, a peer or a client where it fits one, a caller that runs no node never, and the
    /// preset every open.
    #[test]
    fn a_south_apart_is_refused_where_no_node_carries_it() {
        let south = r#"{ gateway: { south: [ { filters: [ { modes: ["peer"] } ] } ] } }"#;
        let plan = |role: WhatAmI, connect: &[&str], listen: &[&str], document: &str| {
            plan_of(role, connect, listen, document).expect("a document these roles open with")
        };
        let dial = ["tcp/127.0.0.1:7447"];
        let bind = ["tcp/127.0.0.1:0"];
        // The preset places a remote by its role alone, which every open does.
        for role in [WhatAmI::Router, WhatAmI::Peer, WhatAmI::Client] {
            for node in [false, true] {
                assert_eq!(
                    plan(role, &dial, &bind, "{}").refuse_uncarried_south(role, node),
                    Ok(()),
                    "the preset needs no node ({role:?}, node: {node})"
                );
            }
        }
        // A caller that runs no node carries no partition, whatever the shape.
        for role in [WhatAmI::Router, WhatAmI::Peer, WhatAmI::Client] {
            assert_eq!(
                plan(role, &dial, &bind, south).refuse_uncarried_south(role, false),
                Err(OpenRefusal::GatewayNotCarried),
                "a surface with no node refuses the partition ({role:?})"
            );
        }
        assert_eq!(OpenRefusal::GatewayNotCarried.key(), "gateway/south");
        #[cfg(feature = "router-node")]
        {
            assert_eq!(
                plan(WhatAmI::Router, &[], &[], south)
                    .refuse_uncarried_south(WhatAmI::Router, true),
                Ok(()),
                "a router is a node whatever it holds"
            );
            assert_eq!(
                plan(WhatAmI::Peer, &[], &bind, south).refuse_uncarried_south(WhatAmI::Peer, true),
                Ok(()),
                "a peer that listens and does not scout is a node"
            );
            // A peer binds its role's default unless its document names the key, so a peer that
            // accepts no session says so.
            let deaf = r#"{ listen: { endpoints: [] },
                gateway: { south: [ { filters: [ { modes: ["peer"] } ] } ] } }"#;
            assert_eq!(
                plan(WhatAmI::Peer, &dial, &[], deaf).refuse_uncarried_south(WhatAmI::Peer, true),
                Ok(()),
                "a peer that keeps a south apart is a node though it accepts no session"
            );
            assert!(
                !plan(
                    WhatAmI::Peer,
                    &dial,
                    &[],
                    r#"{ listen: { endpoints: [] } }"#
                )
                .peer_fits_node(),
                "a peer that keeps no south apart and accepts no session is the registry of faces"
            );
            assert_eq!(
                plan(WhatAmI::Client, &dial, &bind, south)
                    .refuse_uncarried_south(WhatAmI::Client, true),
                Ok(()),
                "a client that listens and dials its router is a node"
            );
            assert_eq!(
                plan(WhatAmI::Client, &dial, &[], south)
                    .refuse_uncarried_south(WhatAmI::Client, true),
                Ok(()),
                "a client that keeps a south apart is a node though it accepts no session"
            );
            assert_eq!(
                plan(WhatAmI::Client, &[], &bind, south)
                    .refuse_uncarried_south(WhatAmI::Client, true),
                Err(OpenRefusal::GatewayNotCarried),
                "a client that is told no router scouts for one, and no node carries that"
            );
        }
        #[cfg(not(feature = "router-node"))]
        assert_eq!(
            plan(WhatAmI::Router, &[], &[], south).refuse_uncarried_south(WhatAmI::Router, true),
            Err(OpenRefusal::GatewayNotCarried),
            "a build without router-node has no node to carry it"
        );
    }

    /// R3052 -- the shared-memory keys reach the plan whatever the arm, and the handshake offer
    /// carries them only where the build says it can: the staging that moved here from the C
    /// shell, whose arm condition is now the caller's [`AbiChoices::offer_shm`].
    #[test]
    fn shared_memory_is_offered_from_the_key_where_the_build_carries_the_axis() {
        let plan = |enabled: bool| {
            plan_of(
                WhatAmI::Client,
                &["tcp/127.0.0.1:7447"],
                &[],
                &format!(r#"{{ transport: {{ shared_memory: {{ enabled: {enabled} }} }} }}"#),
            )
            .expect("a client with an endpoint opens")
        };
        let abi = |offer_shm| AbiChoices {
            tx_queue: TxQueueConf::of_snapshot(
                &SessionPolicy::defaults(),
                &wz_session_core::limits::SessionLimits::BUILD,
            ),
            start_read_task: true,
            local_delivery: LocalDeliveryDrain::Caller,
            liveliness_to_self: true,
            initial_interest: true,
            reply_keys: Default::default(),
            face_drive: FaceDrive::PerFace,
            shm_clients: crate::faces::no_shm_clients(),
            offer_shm,
            groups_report_shm: false,
        };
        assert!(plan(true).shm.enabled, "the reader carries the key");
        assert!(!plan(false).shm.enabled, "and carries it off");
        // An arm without the axis never offers it, whatever the key says.
        assert!(!plan(true).into_arguments(abi(false)).stance.offer.shm);
        #[cfg(feature = "session-extshm")]
        {
            assert!(plan(true).into_arguments(abi(true)).stance.offer.shm);
            assert!(!plan(false).into_arguments(abi(true)).stance.offer.shm);
        }
    }

    /// The buffers a document states for each stream kind reach the open as the layer of that
    /// kind (`OpenStance::link_defaults`), and a document that states none hands an empty layer
    /// (the CONTROL). Turned red by arguments that leave the plan's buffers out or cross the two
    /// kinds.
    #[test]
    fn the_documents_stream_buffers_reach_the_stance_as_each_kinds_layer() {
        use wz_runtime_tokio::link_socket::LinkDefaults;
        use wz_session_core::locator_grammar::StreamBuffers;

        let layer = |document: &str| {
            plan_of(WhatAmI::Client, &["tcp/127.0.0.1:7447"], &[], document)
                .expect("a client with an endpoint opens")
                .into_arguments(AbiChoices {
                    tx_queue: TxQueueConf::of_snapshot(
                        &SessionPolicy::defaults(),
                        &wz_session_core::limits::SessionLimits::BUILD,
                    ),
                    start_read_task: true,
                    local_delivery: LocalDeliveryDrain::Caller,
                    liveliness_to_self: true,
                    initial_interest: true,
                    reply_keys: Default::default(),
                    face_drive: FaceDrive::PerFace,
                    shm_clients: crate::faces::no_shm_clients(),
                    offer_shm: false,
                    groups_report_shm: false,
                })
                .stance
                .link_defaults
        };
        assert_eq!(layer("{}"), LinkDefaults::default(), "CONTROL");
        assert_eq!(
            layer(r#"{ transport: { link: { tcp: { so_rcvbuf: 4096, so_sndbuf: 8192 } } } }"#),
            LinkDefaults::of_stream_buffers(
                StreamBuffers {
                    send: Some(8192),
                    receive: Some(4096),
                },
                StreamBuffers::NONE,
            )
        );
    }

    /// The lease and the largest rejoined message a document states reach the session's stance,
    /// and a document that states neither gives zenoh's defaults: the stance carried a constant
    /// lease and no receive half before, so both keys were read and dropped.
    #[test]
    fn the_lease_and_the_rejoin_ceiling_a_document_states_reach_the_stance() {
        let stance = |document: &str| {
            plan_of(WhatAmI::Client, &["tcp/127.0.0.1:7447"], &[], document)
                .expect("a client with an endpoint opens")
                .into_arguments(AbiChoices {
                    tx_queue: TxQueueConf::of_snapshot(
                        &SessionPolicy::defaults(),
                        &wz_session_core::limits::SessionLimits::BUILD,
                    ),
                    start_read_task: true,
                    local_delivery: LocalDeliveryDrain::Caller,
                    liveliness_to_self: true,
                    initial_interest: true,
                    reply_keys: Default::default(),
                    face_drive: FaceDrive::PerFace,
                    shm_clients: crate::faces::no_shm_clients(),
                    offer_shm: false,
                    groups_report_shm: false,
                })
                .stance
        };
        let stated = stance(
            r#"{ transport: { link: { tx: { lease: 4000, keep_alive: 2 },
                                      rx: { max_message_size: 4096 } },
                              unicast: { accept_timeout: 2500, accept_pending: 7 } } }"#,
        );
        assert_eq!(stated.lease_ms, 4000);
        assert_eq!(stated.keep_alive, KeepAliveConf::zenoh(2));
        assert_eq!(stated.link_rx.max_message_size, 4096);
        assert_eq!(
            stated.accept,
            AcceptBounds {
                timeout_ms: 2500,
                pending: 7
            }
        );
        // Control: the same open with none of the keys is zenoh's defaults, so the numbers above
        // are the document's and not the plan's own.
        let silent = stance("{}");
        assert_eq!(silent.lease_ms, DEFAULT_LEASE_MS);
        assert_eq!(silent.keep_alive, KeepAliveConf::ZENOH);
        assert_eq!(silent.link_rx, LinkRxConf::default());
        assert_eq!(silent.accept, AcceptBounds::default());
    }

    /// The transmit-queue keys a document states away from upstream's defaults are laid over the
    /// ABI's transmit model, and a document that states them at upstream's defaults, or not at
    /// all, leaves the model as the ABI chose it.
    #[test]
    fn the_queue_keys_a_document_states_are_laid_over_the_abis_model() {
        let stance = |document: &str, model: TxQueueConf| {
            plan_of(WhatAmI::Client, &["tcp/127.0.0.1:7447"], &[], document)
                .expect("a client with an endpoint opens")
                .into_arguments(AbiChoices {
                    tx_queue: model,
                    start_read_task: true,
                    local_delivery: LocalDeliveryDrain::Caller,
                    liveliness_to_self: true,
                    initial_interest: true,
                    reply_keys: Default::default(),
                    face_drive: FaceDrive::PerFace,
                    shm_clients: crate::faces::no_shm_clients(),
                    offer_shm: false,
                    groups_report_shm: false,
                })
                .stance
                .tx_queue
        };
        let off = r#"{ transport: { link: { tx: { queue: { batching: { enabled: false } } } } } }"#;
        assert!(
            !stance(
                off,
                TxQueueConf::of_snapshot(
                    &SessionPolicy::defaults(),
                    &wz_session_core::limits::SessionLimits::BUILD
                )
            )
            .batching
        );
        assert!(
            !stance(
                off,
                TxQueueConf::pico_of_snapshot(
                    &SessionPolicy::defaults(),
                    &wz_session_core::limits::SessionLimits::BUILD
                )
            )
            .batching
        );
        let bound =
            r#"{ transport: { link: { tx: { queue: { batching: { time_limit: 4 } } } } } }"#;
        assert_eq!(
            stance(
                bound,
                TxQueueConf::of_snapshot(
                    &SessionPolicy::defaults(),
                    &wz_session_core::limits::SessionLimits::BUILD
                )
            )
            .batching_time_limit_us,
            4_000
        );
        let init =
            r#"{ transport: { link: { tx: { queue: { allocation: { mode: "init" } } } } } }"#;
        assert_eq!(
            stance(
                init,
                TxQueueConf::of_snapshot(
                    &SessionPolicy::defaults(),
                    &wz_session_core::limits::SessionLimits::BUILD
                )
            )
            .allocation,
            wz_session_core::link::QueueAllocation::Init
        );
        // A queue's size is laid over the model too: an `init` queue makes its batches by it,
        // so a document that widens the data queue widens what the open allocates (open-debt
        // item 952). Upstream's own size (2) is no instruction.
        // `size/data` is the DEFAULT priority's (wire byte 5).
        let data = wz_session_core::qos::Priority::DEFAULT.wire_byte() as usize;
        let wide =
            r#"{ transport: { link: { tx: { queue: { size: { data: 6, control: 2 } } } } } }"#;
        let sizes = stance(
            wide,
            TxQueueConf::of_snapshot(
                &SessionPolicy::defaults(),
                &wz_session_core::limits::SessionLimits::BUILD,
            ),
        )
        .sizes;
        assert_eq!(sizes[data], 6);
        assert_eq!(
            sizes,
            {
                let mut expected = TxQueueConf::of_snapshot(
                    &SessionPolicy::defaults(),
                    &wz_session_core::limits::SessionLimits::BUILD,
                )
                .sizes;
                expected[data] = 6;
                expected
            },
            "only the stated size moves"
        );
        // The waits of the congestion control are laid over the model too, each alone: a
        // document that shortens a blocking message's wait before the session is closed is obeyed
        // by the open of every ABI, as the reader of the document already says it is
        // (`HONOURED_CONFIG_KEYS`).
        let waits = r#"{ transport: { link: { tx: { queue: { congestion_control: {
                           drop: { wait_before_drop: 2000, max_wait_before_drop_fragments: 70000 },
                           block: { wait_before_close: 3000000 } } } } } } }"#;
        for model in [
            TxQueueConf::of_snapshot(
                &SessionPolicy::defaults(),
                &wz_session_core::limits::SessionLimits::BUILD,
            ),
            TxQueueConf::pico_of_snapshot(
                &SessionPolicy::defaults(),
                &wz_session_core::limits::SessionLimits::BUILD,
            ),
        ] {
            assert_eq!(
                stance(waits, model),
                TxQueueConf {
                    wait_before_drop_us: 2_000,
                    max_wait_before_drop_fragments_us: 70_000,
                    wait_before_close_us: 3_000_000,
                    ..model
                },
                "only the stated waits move"
            );
        }
        // Upstream's own waits are no instruction: pico's model keeps its droppable message's
        // wait, which is pico's and not upstream's millisecond.
        let upstream_waits = r#"{ transport: { link: { tx: { queue: { congestion_control: {
                                    drop: { wait_before_drop: 1000 },
                                    block: { wait_before_close: 5000000 } } } } } } }"#;
        let pico = TxQueueConf::pico_of_snapshot(
            &SessionPolicy::defaults(),
            &wz_session_core::limits::SessionLimits::BUILD,
        );
        assert_eq!(stance(upstream_waits, pico), pico);
        // Upstream's own value is no instruction, and silence is none either: the model keeps
        // its writer's bound rather than taking upstream's millisecond.
        let on = r#"{ transport: { link: { tx: { queue: { batching: { enabled: true,
                                                                      time_limit: 1 },
                                                          allocation: { mode: "lazy" } } } } } }"#;
        assert_eq!(
            stance(
                on,
                TxQueueConf::pico_of_snapshot(
                    &SessionPolicy::defaults(),
                    &wz_session_core::limits::SessionLimits::BUILD
                )
            ),
            TxQueueConf::pico_of_snapshot(
                &SessionPolicy::defaults(),
                &wz_session_core::limits::SessionLimits::BUILD
            )
        );
        assert_eq!(
            stance(
                "{}",
                TxQueueConf::of_snapshot(
                    &SessionPolicy::defaults(),
                    &wz_session_core::limits::SessionLimits::BUILD
                )
            ),
            TxQueueConf::of_snapshot(
                &SessionPolicy::defaults(),
                &wz_session_core::limits::SessionLimits::BUILD
            )
        );
    }

    /// The width a document states is the one its sessions offer and its groups' Joins state,
    /// and a document that states none, or states upstream's own, offers the build's
    /// `sn-resolution` policy.
    #[test]
    fn the_width_a_document_states_is_the_one_its_sessions_offer() {
        let plan = |document: &str| {
            plan_of(WhatAmI::Client, &["tcp/127.0.0.1:7447"], &[], document)
                .expect("a client with an endpoint opens")
        };
        let stated =
            plan(r#"{ transport: { link: { tx: { sequence_number_resolution: "16bit" } } } }"#);
        assert_eq!(stated.sn_resolution, SnResolution::Bits16);
        // Control: silence is the build's policy, so the width above is the document's; and so
        // is upstream's own width, which a rendered configuration states for every open.
        let build = SessionPolicy::from_build().sn_resolution();
        assert_eq!(plan("{}").sn_resolution, build);
        assert_eq!(
            plan(r#"{ transport: { link: { tx: { sequence_number_resolution: "32bit" } } } }"#)
                .sn_resolution,
            build
        );
        // A width zenoh has no name for is a document the reader refuses.
        assert_eq!(
            refusal_of(
                WhatAmI::Client,
                &["tcp/127.0.0.1:7447"],
                &[],
                r#"{ transport: { link: { tx: { sequence_number_resolution: "12bit" } } } }"#,
            ),
            OpenRefusal::DocumentUnreadable
        );
    }

    /// A plan runs under the snapshot it is handed and not under the build's: a document that
    /// states no width offers the handed snapshot's `sn-resolution`, and the stance the plan
    /// becomes carries that snapshot to the machines the open makes.
    #[test]
    fn a_plan_runs_under_the_snapshot_it_is_handed() {
        let build = SessionPolicy::defaults();
        let other = if build.sn_resolution() == SnResolution::Bits16 {
            SnResolution::Bits8
        } else {
            SnResolution::Bits16
        };
        let mut handed = SessionPolicy::defaults();
        if handed.select_sn_resolution(other).is_err() {
            // The build allows one width: there is no other to hand.
            return;
        }
        let plan = OpenPlan::resolve_under::<TokioEngine>(
            WhatAmI::Client,
            StatedEndpoints {
                connect: vec!["tcp/127.0.0.1:7447".to_owned()],
                listen: Vec::new(),
            },
            Some("{}"),
            |_| Resolved::unchanged(handed),
        )
        .expect("a client with an endpoint opens");
        assert_eq!(plan.sn_resolution, other);
        assert_eq!(plan.session_policy, handed);
        let stance = plan
            .into_arguments(AbiChoices {
                tx_queue: TxQueueConf::of_snapshot(
                    &handed,
                    &wz_session_core::limits::SessionLimits::BUILD,
                ),
                start_read_task: true,
                local_delivery: LocalDeliveryDrain::Caller,
                liveliness_to_self: true,
                initial_interest: true,
                reply_keys: Default::default(),
                face_drive: FaceDrive::PerFace,
                shm_clients: crate::faces::no_shm_clients(),
                offer_shm: false,
                groups_report_shm: false,
            })
            .stance;
        assert_eq!(stance.sn_resolution, other);
        assert_eq!(stance.session_policy, handed);
        // Control: the open that resolves its own snapshot runs under its original's, zenoh-c's,
        // which `plan_of` stands in for.
        let original = SessionPolicy::of_original(Original::ZenohC);
        let own = plan_of(WhatAmI::Client, &["tcp/127.0.0.1:7447"], &[], "{}")
            .expect("a client with an endpoint opens");
        assert_eq!(own.sn_resolution, original.sn_resolution());
        assert_eq!(own.session_policy, original);
    }

    /// The role is read from the `mode` key, and the default is the build's.
    #[test]
    fn the_role_is_the_mode_key_and_otherwise_the_builds_default() {
        assert_eq!(dial_role::<TokioEngine>(Some("client")), WhatAmI::Client);
        assert_eq!(dial_role::<TokioEngine>(Some("router")), WhatAmI::Router);
        assert_eq!(dial_role::<TokioEngine>(Some("peer")), WhatAmI::Peer);
        let default = if cfg!(feature = "peer") {
            WhatAmI::Peer
        } else {
            WhatAmI::Client
        };
        assert_eq!(dial_role::<TokioEngine>(None), default);
        assert_eq!(dial_role::<TokioEngine>(Some("anything else")), default);
    }

    /// A client dials what it is told and binds nothing: it has no default listener, and its
    /// absence is the instruction.
    #[test]
    fn a_client_dials_its_endpoints_and_has_no_default_listener() {
        let plan = plan_of(
            WhatAmI::Client,
            &["tcp/127.0.0.1:7447", "tcp/127.0.0.1:7448"],
            &[],
            r#"{ mode: "client" }"#,
        )
        .expect("a client with endpoints opens");
        assert_eq!(plan.connect, ["tcp/127.0.0.1:7447", "tcp/127.0.0.1:7448"]);
        assert!(plan.listen.is_empty());
        assert!(plan.groups.is_empty());
        assert_eq!(
            plan.dial.policy,
            PhasePolicy::connect_default_for(WhatAmI::Client),
            "a client makes one attempt"
        );
    }

    /// R3071 -- a node of a role that binds on its own does so when the config says nothing about
    /// its listeners; a key the config NAMES, even as an empty list, suppresses the default.
    #[cfg(feature = "peer")]
    #[test]
    fn a_listener_the_config_does_not_state_is_the_roles_default() {
        for role in [WhatAmI::Peer, WhatAmI::Router] {
            let default: Vec<String> =
                wz_runtime_tokio::zenoh_config::default_listen_endpoint(role)
                    .map(str::to_owned)
                    .into_iter()
                    .collect();
            assert_eq!(default.len(), 1, "{role:?} binds one endpoint on its own");
            let unstated = plan_of(role, &[], &[], "{}").expect("opens alone");
            assert_eq!(unstated.listen, default, "{role:?}");
            let empty =
                plan_of(role, &[], &[], r#"{ listen: { endpoints: [] } }"#).expect("opens alone");
            assert!(
                empty.listen.is_empty(),
                "{role:?}: an empty list is an instruction"
            );
        }
    }

    /// R3076 -- every endpoint the config states, in its order, wherever it is stated: by the
    /// caller's own reading of the keys, or by the document.
    #[cfg(feature = "peer")]
    #[test]
    fn every_stated_listener_is_bound_in_the_order_stated() {
        let by_caller = plan_of(
            WhatAmI::Peer,
            &[],
            &["tcp/127.0.0.1:0", "tcp/127.0.0.1:1"],
            "{}",
        )
        .expect("opens");
        assert_eq!(by_caller.listen, ["tcp/127.0.0.1:0", "tcp/127.0.0.1:1"]);
        let by_document = plan_of(
            WhatAmI::Peer,
            &[],
            &[],
            r#"{ listen: { endpoints: ["tcp/127.0.0.1:2", "tcp/127.0.0.1:3"] } }"#,
        )
        .expect("opens");
        assert_eq!(by_document.listen, ["tcp/127.0.0.1:2", "tcp/127.0.0.1:3"]);
        // The caller's reading wins over the document's.
        let both = plan_of(
            WhatAmI::Peer,
            &[],
            &["tcp/127.0.0.1:4"],
            r#"{ listen: { endpoints: ["tcp/127.0.0.1:5"] } }"#,
        )
        .expect("opens");
        assert_eq!(both.listen, ["tcp/127.0.0.1:4"]);
    }

    /// A key stated as a mode table is the row for the node's role; a table with no row for it
    /// states nothing for it, which suppresses the default as a stated empty list does.
    #[cfg(feature = "peer")]
    #[test]
    fn a_listener_table_without_a_row_for_the_role_binds_nothing() {
        // The document is read for the role it states, as the caller renders it (a caller that
        // states no `mode` has the role's name put in).
        let document = |mode: &str| {
            format!(
                r#"{{ mode: "{mode}", listen: {{ endpoints: {{ router: ["tcp/127.0.0.1:6"] }} }} }}"#
            )
        };
        let peer = plan_of(WhatAmI::Peer, &[], &[], &document("peer")).expect("opens alone");
        assert!(peer.listen.is_empty());
        let router = plan_of(WhatAmI::Router, &[], &[], &document("router")).expect("opens");
        assert_eq!(router.listen, ["tcp/127.0.0.1:6"]);
    }

    /// Open-debt item 913 -- a group in `listen` is a multicast transport and not a unicast
    /// bind, and whether its transports read as shared memory is the build's to say.
    #[cfg(feature = "peer")]
    #[test]
    fn a_listened_group_is_joined_and_not_bound() {
        let group = "udp/224.0.0.224:7446#iface=lo";
        let plan = plan_of(WhatAmI::Peer, &[], &["tcp/127.0.0.1:0", group], "{}").expect("opens");
        assert_eq!(plan.listen, ["tcp/127.0.0.1:0"]);
        assert_eq!(plan.groups.len(), 1);
        assert_eq!(plan.groups[0].endpoint, group);
        assert!(
            plan.groups[0].is_shm,
            "the plan says what the document says: the key defaults on"
        );
        let abi = |groups_report_shm| AbiChoices {
            tx_queue: TxQueueConf::of_snapshot(
                &SessionPolicy::defaults(),
                &wz_session_core::limits::SessionLimits::BUILD,
            ),
            start_read_task: true,
            local_delivery: LocalDeliveryDrain::Caller,
            liveliness_to_self: true,
            initial_interest: true,
            reply_keys: Default::default(),
            face_drive: FaceDrive::PerFace,
            shm_clients: crate::faces::no_shm_clients(),
            offer_shm: false,
            groups_report_shm,
        };
        let plan = |abi| {
            plan_of(WhatAmI::Peer, &[], &[group], "{}")
                .expect("opens")
                .into_arguments(abi)
                .stance
                .groups
        };
        assert!(plan(abi(true))[0].is_shm);
        assert!(!plan(abi(false))[0].is_shm);
    }

    /// Each group of the listen list is named in a set of links by the group slot of its place
    /// among the list's groups, whatever unicast entries lie between them, and takes the
    /// session's loopback. Red when the plan numbers the groups by their place in the whole list.
    #[cfg(feature = "peer")]
    #[test]
    fn each_listened_group_takes_the_slot_of_its_place_among_the_groups() {
        use wz_session_core::link_restriction::LinkSlot;
        let (first, second) = (
            "udp/224.0.0.224:7446#iface=lo",
            "udp/239.10.0.1:7450#iface=lo",
        );
        let plan = plan_of(
            WhatAmI::Peer,
            &[],
            &[first, "tcp/127.0.0.1:0", second],
            "{}",
        )
        .expect("opens");
        let slots: Vec<_> = plan
            .groups
            .iter()
            .map(|group| (group.endpoint.as_str(), group.slot, group.loopback))
            .collect();
        assert_eq!(
            slots,
            [
                (first, LinkSlot::group(0), None),
                (second, LinkSlot::group(1), None),
            ]
        );
    }

    /// Every refusal is reachable from a document, and each names the key it is about.
    #[test]
    fn each_refusal_is_reached_by_its_document_and_names_its_key() {
        let group = "udp/224.0.0.224:7446#iface=lo";
        let off = r#"scouting: { multicast: { enabled: false } }"#;
        let cases: Vec<(OpenRefusal, OpenRefusal)> = vec![
            (
                refusal_of(
                    WhatAmI::Client,
                    &["tcp/127.0.0.1:1"],
                    &[],
                    &format!("{{ {off}, transport: {{ unicast: {{ lowlatency: true }} }} }}"),
                ),
                OpenRefusal::QosWithLowlatency,
            ),
            (
                refusal_of(WhatAmI::Client, &[], &[], &format!("{{ {off} }}")),
                OpenRefusal::NothingToDial,
            ),
            (
                refusal_of(WhatAmI::Client, &[group], &[], &format!("{{ {off} }}")),
                OpenRefusal::NoDialableEndpoint,
            ),
            (
                refusal_of(WhatAmI::Client, &[], &[], "{ this_is_not_a_zenoh_key: 1 }"),
                OpenRefusal::NothingToDial,
            ),
        ];
        for (found, expected) in cases {
            assert_eq!(found, expected);
            assert!(!found.key().is_empty());
        }
    }

    /// A `namespace` is carried out or refused by its key, and never opened without. With the
    /// decorator it reaches the plan as the prefix the document states, and a text that cannot be
    /// a prefix (a wildcard) is refused; without it any `namespace` is refused, so that a session
    /// told to prefix its keys is not run with them unprefixed.
    #[test]
    fn a_namespace_reaches_the_plan_or_is_refused_by_its_key() {
        let off = r#"scouting: { multicast: { enabled: false } }"#;
        let with = |namespace: &str| {
            plan_of(
                WhatAmI::Client,
                &["tcp/127.0.0.1:1"],
                &[],
                &format!("{{ {off}, namespace: {namespace} }}"),
            )
        };
        let none = plan_of(
            WhatAmI::Client,
            &["tcp/127.0.0.1:1"],
            &[],
            &format!("{{ {off} }}"),
        )
        .expect("a document with no namespace opens");
        assert_eq!(none.namespace, None);
        #[cfg(feature = "routing-namespace")]
        {
            let plan = with(r#""demo/ns""#).expect("a plain key expression is a prefix");
            assert_eq!(plan.namespace.as_deref(), Some("demo/ns"));
            assert_eq!(with(r#""demo/*""#).err(), Some(OpenRefusal::Namespace));
        }
        #[cfg(not(feature = "routing-namespace"))]
        assert_eq!(with(r#""demo/ns""#).err(), Some(OpenRefusal::Namespace));
        assert_eq!(OpenRefusal::Namespace.key(), "namespace");
    }

    /// A document the reader refuses is refused AFTER every refusal that needs no document, which
    /// is the order the C ABI has always answered in: a client with nothing to dial reports that,
    /// and the unreadable document only when there was something to dial.
    #[test]
    fn an_unreadable_document_is_reported_after_the_refusals_that_need_none() {
        let unreadable = "{ this_is_not_a_zenoh_key: 1 }";
        assert_eq!(
            refusal_of(WhatAmI::Client, &[], &[], unreadable),
            OpenRefusal::NothingToDial
        );
        assert_eq!(
            refusal_of(WhatAmI::Client, &["tcp/127.0.0.1:1"], &[], unreadable),
            OpenRefusal::DocumentUnreadable
        );
        // No document at all is the same as an unreadable one.
        assert_eq!(
            OpenPlan::resolve::<TokioEngine>(
                WhatAmI::Client,
                StatedEndpoints {
                    connect: vec!["tcp/127.0.0.1:1".to_owned()],
                    listen: Vec::new(),
                },
                None,
                Original::ZenohC,
            )
            .err(),
            Some(OpenRefusal::DocumentUnreadable)
        );
    }

    /// A peer or a router told to dial a group is refused, and so is a client whose only endpoints
    /// are groups; a client with something else to dial dials that.
    #[test]
    fn a_group_in_the_connect_list_is_refused_by_every_role_but_a_clients() {
        let group = "udp/224.0.0.224:7446#iface=lo";
        let off = r#"{ scouting: { multicast: { enabled: false } } }"#;
        #[cfg(feature = "peer")]
        for role in [WhatAmI::Peer, WhatAmI::Router] {
            assert_eq!(
                refusal_of(role, &[group], &[], off),
                OpenRefusal::GroupInConnect,
                "{role:?}"
            );
        }
        let client = plan_of(WhatAmI::Client, &[group, "tcp/127.0.0.1:1"], &[], off)
            .expect("a client dials what it can");
        assert_eq!(client.connect, ["tcp/127.0.0.1:1"]);
    }

    /// `transport/multicast/compression/enabled` on a node that joins a group reaches the group's
    /// profile in a build with the lz4 wrap, and fails the open in one without it: a group's
    /// members cannot settle the wrap by handshake, so a node that dropped the switch would be a
    /// member the others cannot read. A node that joins no group has nothing to compress and opens
    /// either way.
    #[test]
    fn a_compressing_group_is_carried_or_refused_by_the_build() {
        let group = "udp/224.0.0.224:7446#iface=lo";
        let stated = |mode: &str| {
            format!(
                r#"{{ mode: "{mode}", transport: {{ multicast: {{ compression: {{ enabled: true }} }} }} }}"#
            )
        };
        let router = stated("router");
        #[cfg(feature = "transport_compression")]
        {
            let plan = plan_of(WhatAmI::Router, &[], &[group], &router).expect("opens");
            assert!(
                plan.describe()
                    .contains("compression: true, join_rule: Zenoh } shm="),
                "{}",
                plan.describe()
            );
        }
        #[cfg(not(feature = "transport_compression"))]
        assert_eq!(
            refusal_of(WhatAmI::Router, &[], &[group], &router),
            OpenRefusal::MulticastCompressionNotInBuild
        );
        assert_eq!(
            OpenRefusal::MulticastCompressionNotInBuild.key(),
            "transport/multicast/compression/enabled"
        );
        // No group is joined, so the key governs nothing.
        assert!(plan_of(WhatAmI::Router, &[], &["tcp/127.0.0.1:7447"], &router).is_ok());
    }

    /// What three documents decide, held whole as goldens: the reading's one observable record.
    /// A field added to the plan, or a default that moves, shows here first, and the change is
    /// then looked at and not just accepted. Only the default build has the capabilities these
    /// lines name, on a target where a group's subscribers are announced.
    #[cfg(all(
        feature = "peer",
        feature = "scout",
        feature = "gossip",
        feature = "timestamping",
        not(windows)
    ))]
    #[test]
    fn what_three_documents_decide_is_held_as_goldens() {
        let described = |role: WhatAmI, connect: &[&str], listen: &[&str], mode: &str| {
            plan_of(role, connect, listen, &format!(r#"{{ mode: "{mode}" }}"#))
                .expect("opens")
                .describe()
        };
        let client = described(WhatAmI::Client, &["tcp/127.0.0.1:7447"], &[], "client");
        let peer = described(WhatAmI::Peer, &[], &[], "peer");
        let router = described(
            WhatAmI::Router,
            &[],
            &["tcp/127.0.0.1:7447", "udp/224.0.0.224:7446#iface=lo"],
            "router",
        );
        const SCHEDULE: &str = "RetryPolicy { period_init_ms: 1000, period_max_ms: 4000, \
                                period_increase_factor: 2.0 }";
        // The lines every document of these three shares, around the ones that differ: the
        // role's own head, its dial budget, the matcher its scouting looks for, and its gossip.
        let golden = |head: &str, budget: &str, exit: bool, matcher: u8, gossip: &str| {
            format!(
                "{head}\n\
                 dial: DialPhase {{ policy: PhasePolicy {{ budget: PhaseBudget({budget}), \
                 exit_on_failure: {exit} }}, schedule: {SCHEDULE}, redial: Some({SCHEDULE}), \
                 start_window: Some(500ms), router_hold: 500ms, wait_declares: true, \
                 open_timeout: 10s }}\n\
                 listen_phase: ListenPhase {{ policy: PhasePolicy {{ budget: PhaseBudget(0), \
                 exit_on_failure: true }}, schedule: {SCHEDULE} }}\n\
                 batch_size: 65535\n\
                 lease_ms: 10000\n\
                 keep_alive: 4 per lease, of the Own lease\n\
                 accept: 10000ms, 100 pending\n\
                 max_message_size: 1073741824\n\
                 offer: mode=Qos compression=false shm=false\n\
                 shm: ShmKeys {{ enabled: true, transport_optimization: true, pool_size: 16777216 }}\n\
                 zid: None\n\
                 timestamping: TimestampingEnabled {{ router: true, peer: false, client: false }}\n\
                 scouting: Some(ScoutingPlan {{ group: 224.0.0.224, port: 7446, interface: None, \
                 ttl: None, delay: 500ms, timeout: 3s, matcher: WhatAmIMatcher({matcher}), \
                 strategies: Unique(Always), answers: true }})\n\
                 gossip: {gossip}\n\
                 auth: none\n\
                 policy: none\n\
                 tls: root_ca=none listen_certificate=none listen_private_key=none"
            )
        };
        let gossip = |autoconnect: u8| {
            format!(
                "Some(GossipPolicy {{ target: WhatAmIMatcher(3), \
                 autoconnect: WhatAmIMatcher({autoconnect}), strategies: Unique(Always), \
                 multihop: false }})"
            )
        };
        // A client makes one attempt and does not gossip; it scouts for a router or a peer.
        assert_eq!(
            client,
            golden(
                "role: Client\nconnect: [\"tcp/127.0.0.1:7447\"]\nlisten: []\ngroups: []",
                "0",
                true,
                7,
                "None"
            )
        );
        // A peer retries without bound, binds `tcp/[::]:0` on its own, and meets every role.
        assert_eq!(
            peer,
            golden(
                "role: Peer\nconnect: []\nlisten: [\"tcp/[::]:0\"]\ngroups: []",
                "-1",
                false,
                7,
                &gossip(7)
            )
        );
        // A router meets nobody by scouting, joins the group it is told to listen on, with
        // the beacon zenoh's multicast transport fills, and capped at the multicast batch.
        assert_eq!(
            router,
            golden(
                "role: Router\nconnect: []\nlisten: [\"tcp/127.0.0.1:7447\"]\n\
                 groups: [\"udp/224.0.0.224:7446#iface=lo GroupProfile { lease_ms: 10000, \
                 join_interval_ms: 2500, max_sessions: Some(1000), seq_num_res: Bits32, \
                 req_id_res: 2, batch_size: 8192, \
                 is_qos: false, compression: false, join_rule: Zenoh } shm=true Subscribers\"]",
                "-1",
                false,
                0,
                &gossip(0)
            )
        );
    }

    /// Each key is mapped, inert or unmapped, and a key no list knows has no state.
    #[test]
    fn a_key_is_mapped_inert_or_unmapped_and_a_key_nobody_lists_has_none() {
        let state = |path| key_state::<TokioEngine>(path, SessionReach::default());
        assert_eq!(state("connect/timeout_ms"), Some(KeyState::Mapped));
        assert_eq!(
            state("transport/auth/pubkey/key_size"),
            Some(KeyState::Inert)
        );
        assert_eq!(state("transport/link/tx/threads"), Some(KeyState::Unmapped));
        // A key the C interface acts on is mapped, whichever list it left.
        assert_eq!(
            state("transport/unicast/accept_timeout"),
            Some(KeyState::Mapped)
        );
        assert_eq!(
            state("transport/unicast/open_timeout"),
            Some(KeyState::Mapped)
        );
        // The cap on a group's members, which each group the engine joins is held to.
        assert_eq!(
            state("transport/multicast/max_sessions"),
            Some(KeyState::Mapped)
        );
        assert_eq!(
            state("transport/link/tls/root_ca_certificate_base64"),
            Some(KeyState::Unmapped)
        );
        assert_eq!(state("a/key/nobody/lists"), None);
        assert!(is_section_of_keys_with_a_state("gateway"));
        assert!(!is_section_of_keys_with_a_state(
            "transport/link/tx/threads"
        ));
    }

    /// A key only a session applies is mapped for the session that applies it and for no other:
    /// a session without shared memory leaves the shared-memory keys inert, as upstream's built
    /// without it does, and one with shared memory that does not copy a kind of message leaves
    /// the promotion's keys unmapped, where upstream acts on them.
    #[test]
    fn a_session_key_is_mapped_only_for_the_session_that_applies_it() {
        use wz_runtime_tokio::zenoh_config::SESSION_HONOURED_KEYS;
        const THRESHOLD: &str =
            "transport/shared_memory/transport_optimization/message_size_threshold";
        const MESSAGES: &str = "transport/shared_memory/transport_optimization/messages";
        const MODE: &str = "transport/shared_memory/mode";

        let everything = SessionReach {
            publication_qos: true,
            shared_memory: true,
            promotion: PromotedMessages::ALL,
            plugin_host: true,
            plugin_loader: true,
        };
        for key in SESSION_HONOURED_KEYS {
            assert!(
                session_key_state::<TokioEngine>(key, SessionReach::default()).is_some(),
                "{key} is a session's and has no session state"
            );
            assert_eq!(
                key_state::<TokioEngine>(key, everything),
                if *key == MODE && !cfg!(feature = "transport-shm") {
                    Some(KeyState::Unmapped)
                } else {
                    Some(KeyState::Mapped)
                },
                "{key}"
            );
        }
        assert_eq!(
            session_key_state::<TokioEngine>("connect/timeout_ms", everything),
            None
        );

        let nothing = SessionReach::default();
        assert_eq!(
            key_state::<TokioEngine>("qos/publication", nothing),
            Some(KeyState::Unmapped)
        );
        for key in [MODE, THRESHOLD, MESSAGES] {
            assert_eq!(
                key_state::<TokioEngine>(key, nothing),
                Some(KeyState::Inert),
                "{key}"
            );
        }

        // Shared memory and a provider that copies puts alone: the threshold is acted on, the
        // list is not, since a kind it names is left uncopied.
        let puts_only = SessionReach {
            publication_qos: true,
            shared_memory: true,
            promotion: PromotedMessages {
                put: true,
                query: false,
                reply: false,
            },
            plugin_host: false,
            plugin_loader: false,
        };
        assert_eq!(
            key_state::<TokioEngine>(THRESHOLD, puts_only),
            Some(KeyState::Mapped)
        );
        assert_eq!(
            key_state::<TokioEngine>(MESSAGES, puts_only),
            Some(KeyState::Unmapped)
        );
        // Shared memory and no provider to copy into.
        let no_provider = SessionReach {
            promotion: PromotedMessages::NONE,
            ..puts_only
        };
        assert_eq!(
            key_state::<TokioEngine>(THRESHOLD, no_provider),
            Some(KeyState::Unmapped)
        );
        assert_eq!(
            key_state::<TokioEngine>(MESSAGES, no_provider),
            Some(KeyState::Unmapped)
        );
    }

    /// The plan compiles what the session applies itself from the document, and carries it into
    /// the open's arguments, from where the session holds it.
    #[test]
    fn the_plan_compiles_the_session_defaults_and_hands_them_to_the_open() {
        use crate::session_defaults::PromotedMessage;

        let plan = plan_of(
            WhatAmI::Client,
            &["tcp/127.0.0.1:1"],
            &[],
            r#"{ scouting: { multicast: { enabled: false } },
                 qos: { publication: [ { key_exprs: ["demo/**"],
                                         config: { priority: "background", express: true } } ] },
                 transport: { shared_memory: { mode: "init", transport_optimization: {
                     message_size_threshold: 128, messages: ["query", "delete"] } } } }"#,
        )
        .expect("opens");
        assert!(plan.ignored.is_empty(), "{:?}", plan.ignored);
        assert_eq!(plan.session.shm_init, ShmInit::Init);
        assert_eq!(plan.session.shm_promotion.threshold, 128);
        assert_eq!(
            plan.session.shm_promotion.messages,
            PromotedMessages {
                put: false,
                query: true,
                reply: false,
            },
            "a delete names no kind a payload is copied for"
        );
        assert!(plan
            .session
            .shm_promotion
            .admits(PromotedMessage::Query, 128));
        assert!(!plan
            .session
            .shm_promotion
            .admits(PromotedMessage::Put, 1 << 20));
        let given = plan.session.publication_qos.defaults_for("demo/a");
        assert_eq!(
            given.priority,
            Some(wz_runtime_tokio::qos::Priority::Background)
        );
        assert_eq!(given.express, Some(true));
        assert_eq!(given.congestion_control, None);

        let expected = plan.session.clone();
        let arguments = plan.into_arguments(AbiChoices {
            tx_queue: TxQueueConf::of_snapshot(
                &SessionPolicy::defaults(),
                &wz_session_core::limits::SessionLimits::BUILD,
            ),
            start_read_task: true,
            local_delivery: LocalDeliveryDrain::Caller,
            liveliness_to_self: true,
            initial_interest: true,
            reply_keys: Default::default(),
            face_drive: FaceDrive::PerFace,
            shm_clients: crate::faces::no_shm_clients(),
            offer_shm: false,
            groups_report_shm: false,
        });
        assert_eq!(arguments.stance.session_defaults, expected);

        // A document that states none of the keys gives upstream's defaults, which apply nothing
        // to a publication.
        let silent = plan_of(
            WhatAmI::Client,
            &["tcp/127.0.0.1:1"],
            &[],
            r#"{ scouting: { multicast: { enabled: false } } }"#,
        )
        .expect("opens");
        assert_eq!(silent.session, SessionDefaults::default());
    }

    /// Every case the surfaces of `qos/publication` are held to is what the plan compiles: the
    /// one reading the C ABI and the Rust API preset both take their defaults from.
    #[test]
    fn the_plan_gives_each_shared_publication_case_its_settings() {
        for case in crate::session_defaults::PUBLICATION_QOS_CASES {
            let document = format!(
                "{{ scouting: {{ multicast: {{ enabled: false }} }}, qos: {{ publication: {} }} }}",
                case.rules
            );
            let plan = plan_of(WhatAmI::Client, &["tcp/127.0.0.1:1"], &[], &document)
                .unwrap_or_else(|refusal| panic!("{}: {refusal:?}", case.rules));
            assert_eq!(
                plan.session.publication_qos.defaults_for(case.key),
                case.expected,
                "{} on {}",
                case.rules,
                case.key
            );
        }
    }

    /// The plan reports every key the document states that the engine does not act on, and the
    /// keys it acts on are not among them.
    #[test]
    fn the_plan_reports_the_keys_the_document_states_that_the_engine_does_not_act_on() {
        let plan = plan_of(
            WhatAmI::Client,
            &["tcp/127.0.0.1:1"],
            &[],
            r#"{ connect: { timeout_ms: 500 },
                 scouting: { multicast: { enabled: false } },
                 transport: { unicast: { open_timeout: 1234 },
                              link: { tx: { threads: 3 } } } }"#,
        )
        .expect("opens");
        assert_eq!(plan.ignored, ["transport/link/tx/threads"]);
        // The open bound is a key the engine acts on: it reaches the dial phase.
        assert_eq!(
            plan.dial.open_timeout,
            std::time::Duration::from_millis(1234)
        );
    }

    /// A key the reader honours for a wz node and this engine has no part to act on is unmapped
    /// here, and a document that states it has it reported, as one the reader does not read is.
    #[test]
    fn a_node_key_the_engine_has_no_part_for_is_unmapped_and_reported() {
        for key in NODE_KEYS_THE_ENGINE_DOES_NOT_ACT_ON {
            assert!(
                wz_runtime_tokio::zenoh_config::HONOURED_CONFIG_KEYS.contains(key),
                "{key} is not a node key, so the reader's own report already covers it"
            );
            assert_eq!(
                key_state::<TokioEngine>(key, SessionReach::default()),
                Some(KeyState::Unmapped),
                "{key}"
            );
        }
        let plan = plan_of(
            WhatAmI::Client,
            &["tcp/127.0.0.1:1"],
            &[],
            r#"{ scouting: { multicast: { enabled: false } },
                 plugins_loading: { search_dirs: ["/opt/wz/plugins"] },
                 stats: { filters: [] } }"#,
        )
        .expect("opens");
        assert_eq!(
            plan.ignored,
            ["plugins_loading/search_dirs", "stats/filters"]
        );
    }

    /// `aggregation/*` is acted on by the registry of faces: the plan compiles the aggregates into
    /// what the session applies itself, carries them to the open, and does not report them among
    /// the keys it ignores. A list built by hand that holds no key expression is refused by the
    /// keys' name, as a build without the inclusion test refuses one.
    #[test]
    fn the_plan_carries_the_aggregates_to_the_open() {
        for key in ["aggregation/subscribers", "aggregation/publishers"] {
            assert!(
                !NODE_KEYS_THE_ENGINE_DOES_NOT_ACT_ON.contains(&key),
                "{key}"
            );
            assert_eq!(
                key_state::<TokioEngine>(key, SessionReach::default()),
                Some(KeyState::Mapped),
                "{key}: the engine's runtime is built with the inclusion test"
            );
        }
        let plan = plan_of(
            WhatAmI::Client,
            &["tcp/127.0.0.1:1"],
            &[],
            r#"{ scouting: { multicast: { enabled: false } },
                 aggregation: { subscribers: ["demo/**"], publishers: ["demo/pub/**"] } }"#,
        )
        .expect("opens");
        assert!(plan.ignored.is_empty(), "{:?}", plan.ignored);
        let expected =
            DeclarationAggregation::new(vec!["demo/**".to_owned()], vec!["demo/pub/**".to_owned()])
                .expect("key expressions");
        assert_eq!(plan.session.aggregation, expected);
        let arguments = plan.into_arguments(AbiChoices {
            tx_queue: TxQueueConf::of_snapshot(
                &SessionPolicy::defaults(),
                &wz_session_core::limits::SessionLimits::BUILD,
            ),
            start_read_task: true,
            local_delivery: LocalDeliveryDrain::Caller,
            liveliness_to_self: true,
            initial_interest: true,
            reply_keys: Default::default(),
            face_drive: FaceDrive::PerFace,
            shm_clients: crate::faces::no_shm_clients(),
            offer_shm: false,
            groups_report_shm: false,
        });
        assert_eq!(arguments.stance.session_defaults.aggregation, expected);

        let mut node = ZenohNodeConfig::from_json5("{}")
            .expect("an empty document")
            .config;
        node.aggregation_subscribers = vec!["demo//double".to_owned()];
        assert_eq!(
            session_defaults_of(&node).err(),
            Some(OpenRefusal::Aggregation)
        );
        assert_eq!(
            OpenRefusal::Aggregation.key(),
            "aggregation/subscribers, aggregation/publishers"
        );
    }

    /// A node holds its own entities as entries of its tables, so it does not carry an aggregate
    /// and an open that would run as one names the keys it was given; a node given none opens.
    #[cfg(feature = "router-node")]
    #[test]
    fn a_node_refuses_the_aggregates_by_their_keys() {
        let arguments = |document: &str| {
            plan_of(WhatAmI::Router, &[], &["tcp/127.0.0.1:0"], document)
                .expect("opens")
                .into_arguments(AbiChoices {
                    tx_queue: TxQueueConf::of_snapshot(
                        &SessionPolicy::defaults(),
                        &wz_session_core::limits::SessionLimits::BUILD,
                    ),
                    start_read_task: true,
                    local_delivery: LocalDeliveryDrain::Caller,
                    liveliness_to_self: true,
                    initial_interest: true,
                    reply_keys: Default::default(),
                    face_drive: FaceDrive::PerFace,
                    shm_clients: crate::faces::no_shm_clients(),
                    offer_shm: false,
                    groups_report_shm: false,
                })
        };
        let silent = arguments(r#"{ scouting: { multicast: { enabled: false } } }"#);
        assert_eq!(silent.router_refusal(), None, "CONTROL: nothing asked");
        for list in ["subscribers", "publishers"] {
            let stated = arguments(&format!(
                r#"{{ scouting: {{ multicast: {{ enabled: false }} }},
                      aggregation: {{ {list}: ["demo/**"] }} }}"#
            ));
            assert_eq!(
                stated.router_refusal(),
                Some("`aggregation/subscribers` or `aggregation/publishers`"),
                "{list}"
            );
        }
    }

    /// The node's own address a document's `zext/owned-address` states reaches the session the
    /// plan opens, through what the session applies above its links, and a document that states
    /// none hands none; a malformed one refuses the open as a refused policy does.
    #[test]
    fn the_plan_hands_the_documents_owned_address_to_the_session() {
        let plan = plan_of(
            WhatAmI::Client,
            &["tcp/127.0.0.1:1"],
            &[],
            r#"{ scouting: { multicast: { enabled: false } },
                 zext: { "owned-address": "127.0.0.1" } }"#,
        )
        .expect("opens");
        assert_eq!(plan.session.owned_address, Some([127, 0, 0, 1]));
        let silent = plan_of(
            WhatAmI::Client,
            &["tcp/127.0.0.1:1"],
            &[],
            r#"{ scouting: { multicast: { enabled: false } } }"#,
        )
        .expect("opens");
        assert_eq!(silent.session.owned_address, None);
        assert_eq!(
            refusal_of(
                WhatAmI::Client,
                &["tcp/127.0.0.1:1"],
                &[],
                r#"{ scouting: { multicast: { enabled: false } },
                     zext: { "owned-address": "127.0.0.1.1" } }"#,
            ),
            OpenRefusal::Policies,
            "a refused member refuses the open as a refused policy does"
        );
    }

    /// The key ids a document's `zext/key-ids` states reach the session the plan opens, the same
    /// value the reader read, through what the session applies above its links.
    #[cfg(feature = "shared-key-ids")]
    #[test]
    fn the_plan_hands_the_documents_key_ids_to_the_session() {
        use wz_session_core::policy::KeyWireForm;
        use wz_session_core::shared_key_ids::{KeyIds, KeyIdsAtOpen};

        let plan = plan_of(
            WhatAmI::Client,
            &["tcp/127.0.0.1:1"],
            &[],
            r#"{ scouting: { multicast: { enabled: false } },
                 zext: { "key-ids": { dictionary: [ { id: 40, key: "lab/rig" } ],
                                    links: [ { locator: "tcp/127.0.0.1:1", form: "literal" } ] } } }"#,
        )
        .expect("opens");
        assert_eq!(
            plan.session.key_ids,
            KeyIdsAtOpen {
                ids: Some(std::sync::Arc::new(
                    KeyIds::new([(40, "lab/rig")]).expect("valid")
                )),
                links: vec![("tcp/127.0.0.1:1".to_owned(), KeyWireForm::Literal)],
            }
        );
        assert_eq!(
            refusal_of(
                WhatAmI::Client,
                &["tcp/127.0.0.1:1"],
                &[],
                r#"{ scouting: { multicast: { enabled: false } },
                     zext: { "key-ids": { dictionary: [ { id: 0, key: "lab/rig" } ] } } }"#,
            ),
            OpenRefusal::Policies,
            "a refused member refuses the open as a refused policy does"
        );
    }

    /// A node's faces read no id of a dictionary and name keys as upstream's do, so a node asked
    /// for another key-wire form, or handed key ids, is refused by name and not opened without
    /// them.
    #[cfg(feature = "router-node")]
    #[test]
    fn a_node_refuses_a_key_wire_form_it_does_not_carry() {
        let arguments = |document: &str| {
            plan_of(WhatAmI::Router, &[], &["tcp/127.0.0.1:0"], document)
                .expect("opens")
                .into_arguments(AbiChoices {
                    tx_queue: TxQueueConf::of_snapshot(
                        &SessionPolicy::defaults(),
                        &wz_session_core::limits::SessionLimits::BUILD,
                    ),
                    start_read_task: true,
                    local_delivery: LocalDeliveryDrain::Caller,
                    liveliness_to_self: true,
                    initial_interest: true,
                    reply_keys: Default::default(),
                    face_drive: FaceDrive::PerFace,
                    shm_clients: crate::faces::no_shm_clients(),
                    offer_shm: false,
                    groups_report_shm: false,
                })
        };
        let declared = arguments(
            r#"{ scouting: { multicast: { enabled: false } },
                 zext: { policies: { "key-wire-form": "declared" } } }"#,
        );
        assert_eq!(declared.router_refusal(), None, "CONTROL: upstream's form");
        let literal = arguments(
            r#"{ scouting: { multicast: { enabled: false } },
                 zext: { policies: { "key-wire-form": "literal" } } }"#,
        );
        assert_eq!(
            literal.router_refusal(),
            Some("a `key-wire-form` other than `declared`")
        );
        #[cfg(feature = "shared-key-ids")]
        {
            let handed = arguments(
                r#"{ scouting: { multicast: { enabled: false } },
                     zext: { "key-ids": { dictionary: [ { id: 40, key: "lab/rig" } ] } } }"#,
            );
            assert_eq!(
                handed.router_refusal(),
                Some("the key ids every node shares (`zext/key-ids`)")
            );
        }
    }

    /// A node's timers run on the system's clock, so a node handed a time base the program
    /// supplies is refused by name and not opened on the wall clock's time.
    #[cfg(all(feature = "router-node", feature = "time-base"))]
    #[test]
    fn a_node_refuses_a_time_base_it_is_not_timed_by() {
        use wz_runtime_tokio::time_base::{ProgramTime, TimeBaseHold};

        struct Stopped;
        impl ProgramTime for Stopped {
            fn now_ns(&self) -> u64 {
                0
            }
        }
        let mut arguments = plan_of(
            WhatAmI::Router,
            &[],
            &["tcp/127.0.0.1:0"],
            r#"{ scouting: { multicast: { enabled: false } } }"#,
        )
        .expect("opens")
        .into_arguments(AbiChoices {
            tx_queue: TxQueueConf::of_snapshot(
                &SessionPolicy::defaults(),
                &wz_session_core::limits::SessionLimits::BUILD,
            ),
            start_read_task: true,
            local_delivery: LocalDeliveryDrain::Caller,
            liveliness_to_self: true,
            initial_interest: true,
            reply_keys: Default::default(),
            face_drive: FaceDrive::PerFace,
            shm_clients: crate::faces::no_shm_clients(),
            offer_shm: false,
            groups_report_shm: false,
        });
        assert_eq!(arguments.router_refusal(), None, "CONTROL: none handed");
        arguments.stance.time_base = Some(TimeBaseHold::new(Box::new(Stopped)));
        assert_eq!(
            arguments.router_refusal(),
            Some("a time base the program supplies")
        );
    }

    /// `transport/link/protocols` is a whitelist of the unicast links the node makes: an endpoint
    /// to listen on or dial that it leaves out refuses the open, one it names opens, and a
    /// document that states none leaves every protocol open.
    #[test]
    fn the_protocols_whitelist_refuses_an_endpoint_it_leaves_out() {
        let open =
            |endpoints: &[&str], document: &str| plan_of(WhatAmI::Client, endpoints, &[], document);
        let scouting_off = "scouting: { multicast: { enabled: false } }";
        let listed =
            format!(r#"{{ transport: {{ link: {{ protocols: ["tcp"] }} }}, {scouting_off} }}"#);
        assert!(open(&["tcp/127.0.0.1:1"], &listed).is_ok());
        assert_eq!(
            open(&["tls/127.0.0.1:1"], &listed).err(),
            Some(OpenRefusal::UnsupportedProtocol),
            "tls is not in the whitelist"
        );
        let unlisted = format!("{{ {scouting_off} }}");
        assert!(
            open(&["tls/127.0.0.1:1"], &unlisted).is_ok(),
            "a document that states no whitelist leaves every protocol open"
        );
    }

    /// A plan's description never holds a credential, so a golden built from it cannot leak one.
    #[cfg(feature = "auth_usrpwd")]
    #[test]
    fn the_description_holds_no_secret() {
        let plan = plan_of(
            WhatAmI::Client,
            &["tcp/127.0.0.1:1"],
            &[],
            r#"{ scouting: { multicast: { enabled: false } },
                 transport: { auth: { usrpwd: { user: "someone", password: "hunter2-never-printed" } } } }"#,
        )
        .expect("a user with a password opens");
        let text = plan.describe();
        assert!(text.contains("auth: held"), "{text}");
        assert!(!text.contains("hunter2-never-printed"), "{text}");
        assert!(!text.contains("someone"), "{text}");
    }

    /// A loadable identity is held, in a build that has the method.
    #[cfg(feature = "auth_pubkey")]
    #[test]
    fn a_loadable_pubkey_identity_is_held() {
        use wz_auth::pubkey::generate_keypair;
        use wz_auth::pubkey::rsa::pkcs1::{EncodeRsaPrivateKey, EncodeRsaPublicKey, LineEnding};
        use wz_auth::pubkey::rsa::RsaPublicKey;

        let private = generate_keypair(512).expect("a 512-bit test key");
        let public = RsaPublicKey::from(&private)
            .to_pkcs1_pem(LineEnding::LF)
            .expect("public PEM");
        let private = private
            .to_pkcs1_pem(LineEnding::LF)
            .expect("private PEM")
            .to_string();
        let plan = plan_of(
            WhatAmI::Client,
            &["tcp/127.0.0.1:1"],
            &[],
            &format!(
                "{{ scouting: {{ multicast: {{ enabled: false }} }}, \
                 transport: {{ auth: {{ pubkey: {{ public_key_pem: {public:?}, \
                 private_key_pem: {private:?} }} }} }} }}"
            ),
        )
        .expect("a loadable identity opens");
        let auth = NodeAuth::from_statement(&plan.auth.expect("the identity is held"));
        assert!(auth.dial_dispatch().is_some(), "the node presents its key");
        assert!(
            auth.accept_dispatch().is_some(),
            "and asks one of its peers"
        );
    }
}
