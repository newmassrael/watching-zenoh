// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! This engine's factory of the open plan (docs/zenoh-api-on-the-engine.md 5.2, layer 2): what a
//! zenoh configuration document means for an open (`wz_open_plan::open_plan::OpenPlan`), read for
//! what this engine carries ([`CoopBuild`]), joined with the calling ABI's own choices
//! ([`CoopChoices`]) into the config this engine opens a session from ([`PlannedOpen`]).
//!
//! The reading and its refusals are the reader's, one for every engine; what is this engine's is
//! what it carries and how a plan's values become its config. Where the engine runs a value of
//! the plan otherwise than zenoh's runtime does, the field that takes it says so.

use core::num::NonZeroU64;
#[cfg(any(feature = "auth-usrpwd", feature = "auth-pubkey"))]
use wz_open_plan::auth_statement::AuthStatement;
use wz_open_plan::configured_zid::ConfiguredZid;
use wz_open_plan::open_plan::{EngineBuild, EngineCarries, OpenPlan, OpenRefusal};
#[cfg(feature = "interceptors")]
use wz_open_plan::policy_statement::PolicyStatement;
use wz_open_plan::session_defaults::SessionDefaults;
use wz_open_plan::startup_phase::{
    endpoint_policy, endpoint_schedule, PhaseArm, PhaseBudget, PhasePolicy,
};
use wz_session_core::policy::SessionPolicy;
use wz_session_core::reply_acceptance::ReplyKeyDialect;
use wz_session_core::retry_period::RetryPolicy;
use wz_session_core::session_init_params::TxQueueConf;
use wz_session_core::session_timeouts::SessionTimeouts;
use wz_session_core::transport_mode::UnsupportedCapability;
use wz_session_core::wire_dialect::WireDialect;
use wz_session_core::WhatAmI;

use crate::arena::{admitted_faces, admitted_handshakes, ArenaRefused};
use crate::open_source::Counted;
use crate::{
    ClockMovesWord, CoopConfig, DialSet, InitialFinal, LeaseBesideRead, OpenAsks, OpenPersistence,
    OpenRetry, PaceRule, Reconnect,
};

/// This engine, as a plan is read for it: what its build carries, stated from its own features.
pub enum CoopBuild {}

impl EngineBuild for CoopBuild {
    const CARRIES: EngineCarries = EngineCarries {
        // A peer or a router listens and holds each endpoint it dials as a peer of its own.
        peer: cfg!(feature = "listen"),
        // The engine's scout is a window an ABI runs before the open (`scout`), not a
        // session's own scouting for the nodes to connect to. A build that scouts as zenoh does
        // (`scout-survey`) plans it, for its ABI to find a client's node with before the open.
        scout: cfg!(feature = "scout-survey"),
        scout_answer: cfg!(feature = "scout-answer"),
        scout_autoconnect: cfg!(feature = "scout-autoconnect"),
        gossip: cfg!(feature = "gossip"),
        // The session routes between its faces as a node of the plan's role (`router`,
        // `CoopConfig::node`), which keeps its south apart as the plan states.
        router_node: cfg!(feature = "router"),
        // The roles the document enables and the runtime limits the plan resolved become the
        // config's clock (`PlannedOpen::of`) where the build's clock stamps.
        timestamping: cfg!(feature = "timestamping"),
        namespace: cfg!(feature = "routing-namespace"),
        // The dictionary the plan reads and the credential it states become the session's
        // authentication (`PlannedOpen::of`).
        auth_usrpwd: cfg!(feature = "auth-usrpwd"),
        // The RSA identity the plan reads becomes the session's public-key authentication
        // (`PlannedOpen::of`).
        auth_pubkey: cfg!(feature = "auth-pubkey"),
        // The certificate material the plan reads makes the secure channel an ABI lays its
        // `tls/` links over (`tls::HostTls`), with either channel the build has.
        tls: cfg!(any(feature = "tls-mbedtls", feature = "tls-rustls")),
        // An ABI's links take the material whole from the plan (`tls::HostTls::from_config`): an
        // ABI whose links read it where each is made states so of its own reading.
        tls_at_link: false,
        // The traffic policy the document states becomes the config's (`PlannedOpen::of`), whose
        // rules the session's faces judge in both directions: the access control, and the rate and
        // size limits and the QoS overwrite where the build runs them; a kind it does not run is
        // refused there.
        interceptors: cfg!(feature = "interceptors"),
        // The shared memory `transport/shared_memory/enabled` asks for becomes the session's
        // (`PlannedOpen::of`), whose open makes its auth segment, as the tokio engine's does.
        shared_memory: cfg!(feature = "transport-shm"),
        // The mode of the FIFOs of the `unixpipe/` links an ABI lays over its sockets
        // (`host_unixpipe::with_unixpipe`, `with_file_mask`).
        unixpipe_mode: cfg!(feature = "unixpipe-host"),
        // A group the document compresses (`transport/multicast/compression/enabled`) has its
        // profile say so (`GroupProfile::compression`), and the session wraps each of its batches
        // in the lz4 batch codec the unicast links use, the JOIN and the Close among them.
        multicast_compression: cfg!(feature = "transport-compression"),
        // A `tls/` or `quic/` link an ABI lays over rustls says how long its peer's chain has
        // left, and its session ends it there (`wz_runtime_coop`'s `link-expiry`). The Mbed TLS
        // channel reads no date, and a build with it names it for its `tls/` links unless told
        // (`tls::DefaultChannel`), so such a build leaves the key unread.
        link_expiry: cfg!(all(feature = "link-expiry", not(feature = "tls-mbedtls"))),
        // A session's own current interest, its liveliness get, is bound by it
        // (`CoopConfig::interest_timeout`), and so is every one a node's router sends on
        // (`NodeAsk::interest_timeout`). A build with neither sends none to bound.
        interest_timeout: cfg!(any(feature = "liveliness-get", feature = "router")),
        // The weights a node's links carry in its graph of the routers (`NodeAsk::link_weights`),
        // which upstream reads where it makes such a graph and in no other role.
        link_weights: cfg!(feature = "router"),
        // The engine's node routes a peer peer-to-peer; the other mode is not built on it yet
        // (`debt-coop-engine-has-no-linkstate-peer-mode`).
        peer_linkstate: false,
        // A document's socket buffers of each stream kind (`OpenPlan::link_socket_buffers`), which
        // an ABI that opens from a plan makes its `tcp/` dial and the dial under its `tls/`
        // channel of (`PosixTcpDial::of_layer`); a build without them reports the keys among the
        // plan's ignored ones.
        link_socket_buffers: cfg!(feature = "stream-socket-buffers"),
        // The keys the document's `stats/filters` states, which each link counts its payloads
        // under from its making (`CoopConfig::stats`).
        stats_filters: cfg!(feature = "transport-stats"),
    };
}

/// The decisions that belong to the calling ABI and not to the document, which join the plan in
/// [`PlannedOpen::of`].
pub struct CoopChoices {
    /// The ABI's transmit model, which the transmit-queue keys the document states are laid over.
    pub tx_queue: TxQueueConf,
    /// The longest a read waits for its links before it steps the session, in milliseconds
    /// ([`CoopConfig::idle_wait_ms`]).
    pub idle_wait_ms: u32,
    /// Which peer link met as a peer is told the Final of the initial interest after the replay
    /// ([`CoopConfig::initial_final`]).
    pub initial_final: InitialFinal,
    /// How the session reads which reply keys a query accepts ([`CoopConfig::reply_keys`]).
    pub reply_keys: ReplyKeyDialect,
    /// The wire the session writes where zenoh and zenoh-pico write the same act apart
    /// ([`CoopConfig::wire_dialect`]).
    pub wire_dialect: WireDialect,
    /// Whether the session's own tokens answer its own liveliness gets
    /// ([`CoopConfig::liveliness_to_self`]).
    pub liveliness_to_self: Option<crate::LivelinessToSelf>,
    /// The program's word that a clock it moves has moved on ([`OpenAsks::clock_moves`]).
    pub clock_moves: Option<ClockMovesWord>,
    /// Whether the session's keep-alives are sent beside the read
    /// ([`CoopConfig::lease_beside_read`]): the ABI's contract, which no document states.
    pub lease_beside_read: Option<LeaseBesideRead>,
}

/// The scouting a session of `plan` looks its node up with: the plan's, for a client that states
/// no endpoint to dial and scouts, as zenoh's client looks for its node
/// (`zenoh/src/net/runtime/orchestrator.rs` @ `if listen || peers.is_empty() {`); `None` for
/// every other open, which dials what it states. A build without `scout-survey` reads no such plan:
/// its reader refuses a client with nothing to dial.
pub fn lookup_of(plan: &OpenPlan) -> Option<&wz_open_plan::scouting_plan::ScoutingPlan> {
    plan.scouting.as_ref().filter(|scouting| {
        plan.role == WhatAmI::Client && plan.connect.is_empty() && scouting.scouts()
    })
}

/// Where the dial role's walk of a session of `plan` takes the endpoints it dials: those it
/// states, or, for a client that looks its node up ([`lookup_of`]), those of the first node that
/// answers its scouting, as zenoh's client looks: a survey of the plan's group within
/// `scouting/timeout`, a Scout each window, each window twice the last, over the host's sockets
/// (`crate::scout::HOST_LOOKUP`), looked up again after each loss under the session's
/// `lookup-after-loss` policy. A build without the walk refuses such a client by the feature.
fn dial_from(plan: &OpenPlan) -> Result<crate::DialFrom, PlanNotOpened> {
    let Some(scouting) = lookup_of(plan) else {
        return Ok(crate::DialFrom::Listed);
    };
    #[cfg(all(feature = "lookup-walk", feature = "scout-survey"))]
    {
        let policy = &plan.session_policy;
        Ok(crate::DialFrom::LookedUp(crate::look_up::LookAsk {
            port: crate::scout::HOST_LOOKUP,
            // Each Scout names no asker, as zenoh's client's do.
            scout: wz_capi_port::ScoutAsk::under(
                (scouting.group, scouting.port),
                scouting.what(),
                None,
                u64::try_from(scouting.timeout.as_millis()).unwrap_or(u64::MAX),
                policy,
            ),
            sockets: crate::look_up::LookSockets {
                interface: scouting.interface.clone(),
                of_locator: crate::scout_port::OfLocator::NO,
                ttl: scouting.ttl,
                loopback: policy.multicast_loopback(),
            },
            names_session: false,
            asks_again: true,
            after_loss: policy.lookup_after_loss(),
            dials: crate::look_up::LookAsk::dials_under(&plan.runtime_limits),
        }))
    }
    #[cfg(not(all(feature = "lookup-walk", feature = "scout-survey")))]
    {
        let _ = scouting;
        Err(PlanNotOpened::NotInBuild(UnsupportedCapability {
            capability: "scouting/multicast/enabled",
            feature: "lookup-walk",
        }))
    }
}

/// A plan made into what this engine opens: the session's config, the policies its machines run
/// under, and what the session applies itself above its links, which the ABI that publishes
/// through it reads.
pub struct PlannedOpen {
    /// The config the engine opens the session from, which counts the texts [`engine_texts`]
    /// makes of the plan's endpoints, and the groups the plan joins, which the ABI takes of the
    /// plan as it does those texts and hands the open views of
    /// ([`crate::open_source::OpenInput::joining`]).
    pub config: CoopConfig,
    /// What the open asks of the plan and the engine keeps none of: its input's
    /// ([`crate::open_source::OpenInput::asks`]).
    pub asks: OpenAsks,
    /// The snapshot of the session limits the plan resolved (`OpenPlan::session_limits`).
    pub limits: wz_session_core::limits::SessionLimits,
    /// The snapshot of the policies the plan resolved (`OpenPlan::session_policy`).
    pub policy: SessionPolicy,
    /// What the session applies itself above its links (`OpenPlan::session`).
    pub session: SessionDefaults,
    /// The admin space the plan enables (`OpenPlan::admin_space`), which the ABI declares once
    /// the session is open (`crate::admin_space`); `None` in a build without `admin-space`,
    /// which refuses a plan that enables one.
    pub admin_space: Option<wz_open_plan::open_plan::AdminSpaceStatement>,
}

/// Why a plan was not made into an open of this engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlanNotOpened {
    /// The plan states something this engine's config cannot hold, named by its key.
    Refused(OpenRefusal),
    /// The session limits the plan resolved admit fewer of the session's places than the build's,
    /// as the open's arena refuses them.
    Arena(ArenaRefused),
    /// The plan asks the session's links for a capability this build of the engine does not
    /// carry, named with the feature that would: the compression
    /// `transport/unicast/compression/enabled` asks for, without `transport-compression`, or
    /// the links to one peer `transport/unicast/max_links` asks for above one, without
    /// `transport-multilink`, or the region `region_name` names the session by, without
    /// `region-name`, or the admin space `adminspace/enabled` turns on, without
    /// `admin-space`. A
    /// link that offered no compression its peer was told to expect would run uncompressed, and
    /// nothing would say so. Kept in every build, so a match on the refusals is one in each.
    NotInBuild(UnsupportedCapability),
    /// The plan opens a node (a router, or a peer or a client that keeps its south apart:
    /// `OpenPlan::node_role`) and asks it for what this engine's router does not carry yet,
    /// named. Kept in every build, as [`Self::NotInBuild`] is.
    NotOnNode(&'static str),
    /// An endpoint to dial or to listen on states a key in its `#` config that upstream's link of
    /// its scheme acts on and this engine's links do not, named as upstream names it
    /// (`crate::endpoint_tails::uncarried_key`). A link made without what its endpoint asked for
    /// would drop it, and nothing would say so.
    EndpointKey(&'static str),
    /// An endpoint to dial or to listen on over a sealed link states a key that no link reads,
    /// which may be a check of its peer misspelled; the log names it
    /// (`crate::endpoint_tails::admits_keys`).
    EndpointKeyUnread,
}

/// What a session of `plan` counts beside its links' counters ([`crate::SessionStats`]): the keys
/// `stats/filters` states, and the registry of its transports where the plan enables the admin
/// space whose `metrics` leg reads it; `None` for a plan that asks for neither. A list past the
/// count a transport counts under is one the reader refuses, so such a list here is a document it
/// could not read.
#[cfg(feature = "transport-stats")]
fn stats_of(plan: &OpenPlan) -> Result<Option<crate::SessionStats>, PlanNotOpened> {
    let registry = plan.admin_space.is_some();
    if plan.stats_filters.is_empty() && !registry {
        return Ok(None);
    }
    let filters = wz_session_core::stats_registry::StatsKeyFilters::new(plan.stats_filters.clone())
        .map_err(|_| PlanNotOpened::Refused(OpenRefusal::DocumentUnreadable))?;
    Ok(Some(crate::SessionStats { filters, registry }))
}

/// The pending handshakes a session of `plan` admits: those the document states
/// (`transport/unicast/accept_pending`), held to those the session's places admit, so one past them
/// waits on its port, as one past upstream's count is closed. The one reading of it, which the open's
/// config holds and a host's links that answer opening requests of their own (`ws/`) are made with.
pub fn accept_pending_of(plan: &OpenPlan) -> Result<usize, PlanNotOpened> {
    Ok(admitted_handshakes(&plan.session_limits)
        .map_err(PlanNotOpened::Arena)?
        .min(plan.accept.pending))
}

impl PlannedOpen {
    /// Make `plan`, read for this engine (`OpenPlan::resolve::<CoopBuild>`), into its open, with
    /// the calling ABI's `choices`.
    pub fn of(plan: OpenPlan, choices: CoopChoices) -> Result<Self, PlanNotOpened> {
        if let Some(key) = plan
            .connect
            .iter()
            .chain(&plan.listen)
            .find_map(|endpoint| crate::endpoint_tails::uncarried_key(endpoint))
        {
            return Err(PlanNotOpened::EndpointKey(key));
        }
        if !plan
            .connect
            .iter()
            .chain(&plan.listen)
            .all(|endpoint| crate::endpoint_tails::admits_keys(endpoint))
        {
            return Err(PlanNotOpened::EndpointKeyUnread);
        }
        let dial_from = dial_from(&plan)?;
        // A session that looked its node up dials it no more after a loss, as zenoh's client
        // redials only the endpoints its config states
        // (`zenoh/src/net/runtime/orchestrator.rs` @ `pub(super) fn closed_session(session: &RuntimeSession) {`),
        // unless it looks again under the session's `lookup-after-loss` policy.
        let redials = lookup_of(&plan).is_none() || plan.session_policy.lookup_after_loss();
        let dial_set = dial_set(plan.role);
        let max_faces = faces_beside_dial_role(&plan, dial_set)?;
        let accept_pending = accept_pending_of(&plan)?;
        let dials_behind = dials_behind(&plan);
        #[cfg(feature = "routing-namespace")]
        let namespace = match plan.namespace.as_deref() {
            Some(text) => Some(
                crate::SessionNamespace::new(text)
                    .map_err(|_| PlanNotOpened::Refused(OpenRefusal::Namespace))?,
            ),
            None => None,
        };
        // A plan read for a build without the decorator refused a stated namespace.
        #[cfg(not(feature = "routing-namespace"))]
        let namespace = None;
        #[cfg(not(feature = "transport-compression"))]
        if plan.offer.compression {
            return Err(PlanNotOpened::NotInBuild(UnsupportedCapability {
                capability: "compression",
                feature: "transport-compression",
            }));
        }
        // A session that names no region is placed in another subregion of its router than the one
        // the document names it for, and nothing would say so.
        #[cfg(not(feature = "region-name"))]
        if plan.offer.region.is_some() {
            return Err(PlanNotOpened::NotInBuild(UnsupportedCapability {
                capability: "region_name",
                feature: "region-name",
            }));
        }
        // Fragments paced by a build that paces none would leave back to back, and nothing would
        // say so.
        #[cfg(not(feature = "fragment-pacing"))]
        if plan.session_policy.datagram_fragment_pacing() {
            return Err(PlanNotOpened::NotInBuild(UnsupportedCapability {
                capability: "datagram-fragment-pacing",
                feature: "fragment-pacing",
            }));
        }
        // A count of links to one peer above one runs the multilink extension, which a build without
        // it cannot offer: the session would hold one link where the document asked for more, and
        // nothing would say so.
        #[cfg(not(feature = "transport-multilink"))]
        if plan.max_links > 1 {
            return Err(PlanNotOpened::NotInBuild(UnsupportedCapability {
                capability: "multilink",
                feature: "transport-multilink",
            }));
        }
        // A face's snapshot holds its links in place, as many as the build's bound: a count past
        // it would have the session hold links no snapshot of the face shows.
        #[cfg(feature = "transport-multilink")]
        wz_open_plan::face_links::admit_max_links(plan.max_links)
            .map_err(|past| PlanNotOpened::Refused(OpenRefusal::from(past)))?;
        #[cfg(feature = "transport-stats")]
        let stats = stats_of(&plan)?;
        // A session asked for an admin space it cannot answer would open without one, and the
        // queries of it would meet nothing that says why.
        #[cfg(not(feature = "admin-space"))]
        if plan.admin_space.is_some() {
            return Err(PlanNotOpened::NotInBuild(UnsupportedCapability {
                capability: "admin space",
                feature: "admin-space",
            }));
        }
        #[cfg(feature = "router")]
        let (node, node_at_south) = {
            let is_node = plan.node_role(plan.role).is_some() || opens_as_node(&plan);
            if let Some(ask) = is_node.then(|| uncarried_on_node(&plan)).flatten() {
                return Err(PlanNotOpened::NotOnNode(ask));
            }
            // Every node opened here keeps a graph of the routers (a router to its north, a peer
            // or a client in each subregion of the south it keeps apart), and upstream refuses a
            // router weighed twice where it makes one. A peer that is no node yet opened with such
            // weights before, and stays what it was.
            let link_weights = match wz_routing_graph::link_weights_from_config(&plan.link_weights)
            {
                Ok(link_weights) => (is_node || becomes_node(&plan)).then_some(link_weights),
                Err(_) if is_node => {
                    return Err(PlanNotOpened::Refused(OpenRefusal::RepeatedLinkWeight))
                }
                Err(_) => None,
            };
            // Such a peer opens and serves each of its clients, and nothing its program sees says
            // that they do not hear each other.
            if let Some(why) = keeps_clients_apart(&plan, link_weights.is_some()) {
                wz_session_core::diag_warn!(
                    "a listening peer routes nothing between its clients: its router does not do {why}"
                );
            }
            if let Some(value) = not_run_on_node(&plan, is_node) {
                wz_session_core::diag_warn!(
                    "a node's router does not do {value}: what it states holds for the session alone"
                );
            }
            let ask = link_weights.map(|link_weights| crate::NodeAsk {
                south: plan.gateway_south,
                timestamping: plan.timestamping,
                drop_future_timestamp: plan.drop_future_timestamp,
                runtime_limits: plan.runtime_limits,
                interest_timeout: plan.interest_timeout,
                link_weights,
            });
            if is_node {
                (ask, None)
            } else {
                (None, ask)
            }
        };
        // A plan read for a build without the router opens no node: it carries none.
        #[cfg(not(feature = "router"))]
        let (node, node_at_south) = (None, None);
        #[cfg(feature = "interceptors")]
        let traffic_policy = traffic_policy_of(&plan.policy).map_err(PlanNotOpened::Refused)?;
        // A plan read for a build without the interceptors that stated a policy was refused.
        #[cfg(not(feature = "interceptors"))]
        let traffic_policy = None;
        #[cfg(feature = "auth-pubkey")]
        let pubkey = match plan.auth.as_ref() {
            Some(statement) => pubkey_of(statement).map_err(PlanNotOpened::Refused)?,
            None => None,
        };
        let open_timeout_ms = millis(plan.dial.open_timeout);
        // A client's single-link connect reads no endpoint's `#exit_on_failure`, as zenoh's does
        // not.
        let connect = EndpointsPhase::of(
            plan.dial.policy,
            plan.dial.schedule,
            plan.dial.redial,
            &plan.connect,
            plan.role != WhatAmI::Client,
        )
        .map_err(PlanNotOpened::Refused)?;
        let listen = EndpointsPhase::of(
            plan.listen_phase.policy,
            plan.listen_phase.schedule,
            None,
            &plan.listen,
            true,
        )
        .map_err(PlanNotOpened::Refused)?;
        // Whether and how a lost link's endpoints are dialled again is the session's reconnect
        // policies'; under `immediate-backoff` the rounds wait from the re-dial schedule's first
        // period, grown by the connect schedule's rule, as zenoh's runtime re-dials a lost peer.
        let reconnect = Reconnect::of(
            &plan.session_policy,
            &plan.session_limits,
            plan.role == WhatAmI::Client,
            || plan.lease_ms,
            connect
                .redial
                .map(|schedule| redial_wait(schedule.period_init_ms)),
        )
        .filter(|_| redials);
        let asks = OpenAsks {
            endpoints: engine_count(&plan.connect),
            dial_set,
            zid: plan.zid.map(ConfiguredZid::into_wire),
            owned_address: plan.session.owned_address,
            clock_moves: choices.clock_moves,
            // The clock the document's roles stamp with, under the runtime limits the plan resolved;
            // `UHLC_MAX_DELTA_MS` moves its bound over them, as it moves zenoh's runtime's.
            #[cfg(feature = "timestamping")]
            node_clock: Some(crate::NodeClockAsk {
                enabled: plan.timestamping,
                limits: wz_node_time::node_clock::NodeClockLimits::of(&plan.runtime_limits),
                max_delta_ms: None,
                drop_future_timestamp: plan.drop_future_timestamp,
            }),
            // A plan read for a build without it that enabled timestamping was refused by its key.
            #[cfg(not(feature = "timestamping"))]
            node_clock: None,
            // The open takes the process's snapshot, which the plan's statement of it was held to
            // (`OpenPlan::admit_process_limits`) before the open bound or dialled anything.
            interfaces: wz_session_core::link::InterfaceBounds::of(
                &wz_session_core::process_limits::snapshot::take(),
            ),
            namespace,
            // The compression the document's links offer (`transport/unicast/compression/enabled`,
            // off by default upstream).
            #[cfg(feature = "transport-compression")]
            compression: plan
                .offer
                .compression
                .then_some(crate::SessionCompression::Lz4),
            // A plan read for a build without it that asked for it was refused above.
            #[cfg(not(feature = "transport-compression"))]
            compression: None,
            // The dictionary and the credential the document's `transport/auth/usrpwd` states.
            #[cfg(feature = "auth-usrpwd")]
            usrpwd: plan.auth.as_ref().and_then(usrpwd_of),
            // A plan read for a build without it that stated one of its keys was refused by the key.
            #[cfg(not(feature = "auth-usrpwd"))]
            usrpwd: None,
            // The identity the document's `transport/auth/pubkey` names.
            #[cfg(feature = "auth-pubkey")]
            pubkey,
            // A plan read for a build without it that stated one of its keys was refused by the key.
            #[cfg(not(feature = "auth-pubkey"))]
            pubkey: None,
            // No document key states one: a test's offer is laid over the planned config.
            handshake_offer: None,
            // The links to one peer the document's `transport/unicast/max_links` states, `None` for
            // upstream's one.
            #[cfg(feature = "transport-multilink")]
            max_links: crate::SessionMaxLinks::new(plan.max_links),
            // A plan read for a build without it that asked for more than one was refused above.
            #[cfg(not(feature = "transport-multilink"))]
            max_links: None,
            // The group `scouting/multicast` states, answered on where its `listen` key says so,
            // which upstream's default says in every role.
            #[cfg(feature = "scout-answer")]
            scout_answer: plan
                .scouting
                .as_ref()
                .filter(|scouting| scouting.answers)
                .map(|scouting| crate::ScoutAnswerAsk {
                    group: scouting.group,
                    port: scouting.port,
                    interface: scouting.interface.clone(),
                    ttl: scouting.ttl,
                }),
            // A build without it answers no Scout, as zenoh-pico's peer answers none.
            #[cfg(not(feature = "scout-answer"))]
            scout_answer: None,
            // A document states no judge of received samples: the ABI that judges names one.
            sample_judge: None,
        };
        let config = CoopConfig {
            persistence: OpenPersistence {
                connect: if dials_behind {
                    OpenRetry::Behind
                } else {
                    retry_of(connect.policy.budget)
                },
                connect_required: connect.policy.exit_on_failure,
                // A port the open does not wait for is retried without end, as zenoh binds it on a
                // task of its own, which the bound of its listen phase does not reach
                // (`zenoh/src/net/runtime/orchestrator.rs` @
                // `self.spawn_add_listener(endpoint, retry_config).await`).
                listen: if !listen.policy.exit_on_failure
                    && listen.policy.budget.permits_retry()
                    && plan.session_policy.listen_in_background()
                {
                    OpenRetry::Behind
                } else {
                    retry_of(listen.policy.budget)
                },
                listen_required: listen.policy.exit_on_failure,
                connect_pace: connect_pace(connect.schedule, &plan.connect),
                listen_pace: PaceRule::of(listen.schedule),
            },
            whatami: plan.role,
            batch_size: plan.batch_size,
            lease_ms: plan.lease_ms,
            keep_alive: plan.keep_alive,
            sn_resolution: plan.sn_resolution,
            link_rx: plan.link_rx,
            tx_queue: plan.tx_queue.over(choices.tx_queue),
            timeouts: SessionTimeouts {
                accepting_inactivity_ms: plan.accept.timeout_ms,
                ..SessionTimeouts::from_build()
            },
            open_timeout_ms,
            redial_ms: reconnect.map(|(wait, _)| wait),
            reconnect: reconnect.map_or(Reconnect::AT_ONCE, |(_, pace)| pace),
            dial_from,
            idle_wait_ms: choices.idle_wait_ms,
            listen: engine_count(&plan.listen),
            accept_pending,
            listen_shares: Default::default(),
            max_faces,
            groups: plan.groups.len(),
            initial_final: choices.initial_final,
            reply_keys: choices.reply_keys,
            wire_dialect: choices.wire_dialect,
            liveliness_to_self: choices.liveliness_to_self,
            #[cfg(feature = "liveliness-get")]
            interest_timeout: plan.interest_timeout.map(crate::InterestTimeout::of),
            // A session that asks no liveliness get has no current interest of its own.
            #[cfg(not(feature = "liveliness-get"))]
            interest_timeout: None,
            // The nodes its gossip names are waited for once the session is open, in the one window
            // of its start conditions (`crate::start_window`), and not in its dials.
            #[cfg(feature = "gossip")]
            gossip: plan.gossip.map(|policy| crate::GossipAsk {
                policy,
                start_window_ms: 0,
            }),
            // A plan read for a build without gossip holds none.
            #[cfg(not(feature = "gossip"))]
            gossip: None,
            node,
            node_at_south,
            // The unicast transport the document's links offer: the QoS transport unless it turns
            // it off, as upstream's transport manager reads `transport/unicast/qos/enabled` and
            // `transport/unicast/lowlatency`. A mode the engine does not run is refused at the open
            // with the feature that would run it.
            transport_mode: Some(plan.offer.mode),
            lease_beside_read: choices.lease_beside_read,
            // The region the document names the node by (`region_name`).
            #[cfg(feature = "region-name")]
            region: plan.offer.region.and_then(|region| region.name()),
            // A plan read for a build without it that names one was refused above.
            #[cfg(not(feature = "region-name"))]
            region: None,
            traffic_policy,
            // The shared memory `transport/shared_memory/enabled` asks for, on by default upstream,
            // read through the process's reader.
            #[cfg(feature = "transport-shm")]
            shared_memory: plan.shm.enabled.then(crate::SessionShm::of_process),
            // A build without it reads the keys and does nothing with them, as upstream's built
            // without shared memory does.
            #[cfg(not(feature = "transport-shm"))]
            shared_memory: None,
            // Nor a table of peers: the ABI whose program names them hands it.
            peer_slots: None,
            #[cfg(feature = "transport-stats")]
            stats,
            // A plan read for a build without it that stated filters was refused by the key.
            #[cfg(not(feature = "transport-stats"))]
            stats: None,
        };
        Ok(Self {
            config,
            asks,
            limits: plan.session_limits,
            policy: plan.session_policy,
            session: plan.session,
            admin_space: plan.admin_space,
        })
    }
}

/// What `plan`, which opens a node, asks of it that this engine's router does not carry yet,
/// named; `None` for a plan that asks nothing of the kind.
#[cfg(feature = "router")]
fn uncarried_on_node(plan: &OpenPlan) -> Option<&'static str> {
    // The router holds one group as a face (`Session::route_groups`), as the tokio engine's router
    // node holds one.
    if plan.groups.len() > 1 {
        return Some("more than one multicast group");
    }
    None
}

/// What `plan` states, by its name, that keeps a peer clients may come to from routing between
/// them, where a build with the router and another value would: a policy value the router does not
/// do (`SessionPolicy::kept_from_node`), more groups than a router holds ([`uncarried_on_node`]), or
/// a router weighed twice, of which no graph is made. `None` for a plan that opens a node or one
/// that becomes one (`routes`), and for one no client comes to.
#[cfg(feature = "router")]
fn keeps_clients_apart(plan: &OpenPlan, routes: bool) -> Option<&'static str> {
    if routes || plan.role != WhatAmI::Peer || plan.listen.is_empty() || !plan.carries.router_node {
        return None;
    }
    plan.session_policy
        .kept_from_node()
        .or_else(|| uncarried_on_node(plan))
        .or((!plan.link_weights.is_empty()).then_some("a repeated link weight"))
}

/// The policy value `plan` states, by its policy's name, that the router of the node it opens does
/// not do: a session stated a node opens as one all the same, where a peer keeps from being one.
#[cfg(feature = "router")]
fn not_run_on_node(plan: &OpenPlan, is_node: bool) -> Option<&'static str> {
    is_node
        .then(|| plan.session_policy.kept_from_node())
        .flatten()
}

/// Whether the session `plan` opens as no node becomes one with its first link to a remote south of
/// it (`CoopConfig::node_at_south`): a peer's that can route for its clients
/// ([`routes_for_clients`]). Not one whose links do a node's part ([`links_do_a_nodes_part`]), as
/// those links stand by then, nor one that joins a group, whose members were told by then what the
/// session declared: one that listens is a node from its open ([`opens_as_node`]), and no client
/// comes to one that does not.
#[cfg(feature = "router")]
fn becomes_node(plan: &OpenPlan) -> bool {
    routes_for_clients(plan) && !links_do_a_nodes_part(plan) && plan.groups.is_empty()
}

/// Whether the session `plan` opens is a node from its open though it keeps no south apart: a
/// peer's that listens, so that a client may come to it, and whose links would do a node's part
/// until one did ([`links_do_a_nodes_part`]), which its router does from the open instead, or that
/// joins a group, which its router holds from the open. A peer in more groups than a router holds
/// ([`uncarried_on_node`]) opens as it did, a plain session that joins them all.
#[cfg(feature = "router")]
fn opens_as_node(plan: &OpenPlan) -> bool {
    routes_for_clients(plan)
        && !plan.listen.is_empty()
        && (links_do_a_nodes_part(plan) || !plan.groups.is_empty())
        && uncarried_on_node(plan).is_none()
}

/// Whether `plan` opens a peer that can route for its clients, as upstream's does by its role
/// alone. Not one of a policy whose value the router does not do
/// (`SessionPolicy::kept_from_node`): one whose entities name the links they are told on, say,
/// which the router would tell every node of.
#[cfg(feature = "router")]
fn routes_for_clients(plan: &OpenPlan) -> bool {
    plan.role == WhatAmI::Peer
        && plan.carries.router_node
        && plan.session_policy.kept_from_node().is_none()
}

/// Whether the links of a session `plan` opens as no node do what a node's leave to its router:
/// the keys of its namespace (`CoopConfig::link_namespace`) or the rules of its traffic policy
/// (`CoopConfig::link_traffic_policy`).
#[cfg(feature = "router")]
fn links_do_a_nodes_part(plan: &OpenPlan) -> bool {
    #[cfg(feature = "interceptors")]
    if !plan.policy.interceptor_config().is_inert() {
        return true;
    }
    plan.namespace.is_some()
}

/// The traffic policy `policy` states of the kinds this build runs, `None` for none; refused as
/// security when it states a kind the build does not run (a rate limit, a size limit or a QoS
/// overwrite without its feature), since a node told to enforce one that opens and enforces nothing is worse
/// than one that does not open, as an engine without the interceptors refuses every kind. The
/// reader refuses the key of a kind it was built without; this refuses one the reader of another
/// engine in the same build reads.
#[cfg(feature = "interceptors")]
fn traffic_policy_of(
    policy: &PolicyStatement,
) -> Result<Option<crate::SessionTrafficPolicy>, OpenRefusal> {
    let mut stated = policy.interceptor_config();
    // Each kind the build runs moves from what the policy states to what the session runs; what
    // is left states the kinds it does not.
    let mut runs = crate::SessionTrafficPolicy::default();
    core::mem::swap(&mut runs.acl, &mut stated.acl);
    #[cfg(feature = "access-downsampling")]
    core::mem::swap(&mut runs.downsampling, &mut stated.downsampling);
    #[cfg(feature = "access-quota")]
    core::mem::swap(&mut runs.low_pass, &mut stated.low_pass);
    #[cfg(feature = "access-qos-overwrite")]
    core::mem::swap(&mut runs.qos_overwrite, &mut stated.qos_overwrite);
    if !stated.is_inert() {
        return Err(OpenRefusal::Security);
    }
    Ok((!runs.is_inert()).then_some(runs))
}

/// The user-password authentication `statement` asks the session's links to run: its dictionary
/// asked of the peers they take and its credential presented to the peers they dial, `None` for a
/// statement of neither.
#[cfg(feature = "auth-usrpwd")]
fn usrpwd_of(statement: &AuthStatement) -> Option<crate::SessionUsrPwd> {
    let mut auth = crate::SessionUsrPwd::default();
    if let Some(dictionary) = statement.dictionary() {
        auth = auth.asking(dictionary.clone());
    }
    if let Some((user, password)) = statement.credential() {
        auth = auth.presenting(
            user.as_bytes().to_vec(),
            password.expose().as_bytes().to_vec(),
        );
    }
    (auth.asks() || auth.presents()).then_some(auth)
}

/// The public-key authentication `statement` asks the session's links to run: the identity it
/// names, presented on the links the session dials and asked of the peers of those it takes, and
/// no peer key admitted, as upstream reads no set of known keys from its document and so refuses
/// every initiator and admits every responder; `None` for a statement of no identity. An identity
/// rsa does not decode is refused as material rather than opened unauthenticated: the reader
/// checks it by rsa's own rules, so this is never met while the two agree.
#[cfg(feature = "auth-pubkey")]
fn pubkey_of(statement: &AuthStatement) -> Result<Option<crate::SessionPubKey>, OpenRefusal> {
    use wz_auth::pubkey::rsa::pkcs1::DecodeRsaPrivateKey;
    use wz_auth::pubkey::rsa::RsaPrivateKey;
    use wz_auth::pubkey::PubKeyLookup;

    let Some(identity) = statement.identity() else {
        return Ok(None);
    };
    // The reader checked the key by rsa's own rules (`wz_open_plan::pubkey_identity`, whose tests
    // pin the two verdicts equal).
    let key = RsaPrivateKey::from_pkcs1_der(identity.private_key_pkcs1_der())
        .map_err(|_| OpenRefusal::SecurityMaterial)?;
    Ok(Some(crate::SessionPubKey::new(
        key,
        PubKeyLookup::gated(Vec::new()),
    )))
}

/// How a session of `role` holds the endpoints it dials: a client's are alternatives, the first
/// that answers its link, and a peer's or a router's each a peer of its own, as zenoh's runtime
/// connects a client by a single link and the others by one to each
/// (`zenoh/src/net/runtime/orchestrator.rs` @ `self.connect_peers(&peers, true).await` in
/// `start_client`, and `self.connect_peers(&peers, false).await?;` in `start_peer`).
fn dial_set(role: WhatAmI) -> DialSet {
    #[cfg(feature = "listen")]
    if role != WhatAmI::Client {
        return DialSet::Every;
    }
    #[cfg(not(feature = "listen"))]
    let _ = role;
    DialSet::FirstAnswering
}

/// The faces a session of `plan` holds besides its dial role's (`CoopConfig::max_faces`): for
/// one that listens, or that connects to the nodes its scouting finds (a peer's or a router's
/// autoconnect, whose faces are opened beside the dial role's), every face its limits admit, less
/// the one its dial holds when it dials; for one that listens on nothing and holds each endpoint
/// it dials as a peer of its own, one for each endpoint besides the first, within those its limits
/// admit; none for any other.
fn faces_beside_dial_role(plan: &OpenPlan, dial_set: DialSet) -> Result<usize, PlanNotOpened> {
    // A bound the document states is judged against the build's whatever the session holds, so
    // a document is refused or opened the same way in every role.
    if plan.max_sessions.is_some() {
        admitted_sessions(plan)?;
    }
    let dials = !plan.connect.is_empty();
    if !plan.listen.is_empty() || autoconnects(plan) {
        let admitted = admitted_sessions(plan)?;
        return Ok(if dials {
            admitted.saturating_sub(1)
        } else {
            admitted
        });
    }
    #[cfg(feature = "listen")]
    if dial_set == DialSet::Every {
        let admitted = admitted_sessions(plan)?;
        return Ok(plan.connect.len().saturating_sub(1).min(admitted));
    }
    #[cfg(not(feature = "listen"))]
    let _ = dial_set;
    Ok(0)
}

/// The faces a session of `plan` holds at once, its dial role's among them: those its limits
/// admit, held to the sessions `transport/unicast/max_sessions` states, which upstream's
/// transport manager admits a new session against
/// (`io/zenoh-transport/src/unicast/manager.rs` @ `if guard.len() >= self.config.unicast.max_sessions {`).
/// A count past those the limits admit is refused by the key, not held to them: the session would
/// turn away peers the document admits.
fn admitted_sessions(plan: &OpenPlan) -> Result<usize, PlanNotOpened> {
    let admitted = admitted_faces(&plan.session_limits).map_err(PlanNotOpened::Arena)?;
    match plan.max_sessions {
        Some(stated) if stated > admitted => {
            Err(PlanNotOpened::Refused(OpenRefusal::SessionsPastBuild))
        }
        Some(stated) => Ok(stated),
        None => Ok(admitted),
    }
}

/// Whether a session of `plan` connects to nodes it was not told to dial: a peer or a router whose
/// scouting looks for anyone, as zenoh's runtime autoconnects one
/// (`zenoh/src/net/runtime/orchestrator.rs` @ `match (listen, autoconnect.is_enabled()) {`), or
/// that gossips, and so dials the nodes it is told of; a client only looks for the first node to
/// open to. Never, in a build without the faces beside the dial role's.
fn autoconnects(plan: &OpenPlan) -> bool {
    cfg!(feature = "listen")
        && plan.role != WhatAmI::Client
        && (plan.gossip.is_some()
            || plan
                .scouting
                .as_ref()
                .is_some_and(wz_open_plan::scouting_plan::ScoutingPlan::scouts))
}

/// How long the engine dials or listens on a phase's endpoints again under `budget`: once for
/// upstream's `0`, without end for its `-1`, and until the budget has passed for any other; the
/// tries are paced by the phase's `retry` schedule (`OpenPersistence::connect_pace`,
/// `listen_pace`), under which the engine tries an endpoint that states no first wait once
/// whatever the budget (`PaceRule::tries_once`).
fn retry_of(budget: PhaseBudget) -> OpenRetry {
    match budget.deadline() {
        Some(deadline) => OpenRetry::For {
            ms: millis(deadline),
        },
        None if budget.permits_retry() => OpenRetry::Endless,
        None => OpenRetry::Once,
    }
}

/// Whether zenoh connects `endpoint` of `plan` behind its open: a peer's or a router's that may
/// fail and is dialled again, on a task of its own
/// (`zenoh/src/net/runtime/orchestrator.rs` @ `self.spawn_peer_connector(endpoint.clone()).await`).
/// A client's open waits for its one link whatever its endpoints state.
pub(crate) fn dialled_behind(plan: &OpenPlan, endpoint: &str) -> bool {
    dial_arm(plan, endpoint) == Some(PhaseArm::RetryInBackground)
}

/// How the open of `plan` treats `endpoint`: `None` for a client's, whose one link is the engine's
/// open to wait for.
fn dial_arm(plan: &OpenPlan, endpoint: &str) -> Option<PhaseArm> {
    (plan.role != WhatAmI::Client).then(|| {
        endpoint_policy(plan.dial.policy, endpoint)
            .arm(endpoint_schedule(plan.dial.schedule, endpoint))
    })
}

/// Whether the engine's open of `plan` returns with its dials under way: an endpoint is connected
/// behind it ([`dialled_behind`]), or endpoints that may fail are tried once under a bound of the
/// connect phase, past which zenoh's open fails and the engine's goes on without them. What the
/// open waits for after that is each endpoint tried once and its start window
/// (`crate::start_window`). None beside such a one fails the open, the endpoints of a plan being
/// dialled under one failure policy (`EndpointsPhase::of`).
pub(crate) fn dials_behind(plan: &OpenPlan) -> bool {
    let bounded = plan.dial.policy.budget.deadline().is_some();
    plan.connect
        .iter()
        .any(|endpoint| match dial_arm(plan, endpoint) {
            Some(PhaseArm::RetryInBackground) => true,
            Some(PhaseArm::OnceThenSkip) => bounded,
            Some(PhaseArm::OnceThenFail | PhaseArm::RetryThenFail) | None => false,
        })
}

/// `plan` with the endpoints its open tries once before those it connects behind it
/// (`dialled_behind`), each in the order stated: the engine dials one endpoint at a time until a
/// link is up, and zenoh's open tries the first whatever becomes of the others, which it connects on
/// tasks of their own (`zenoh/src/net/runtime/orchestrator.rs` @
/// `self.spawn_peer_connector(endpoint.clone()).await`). The material an endpoint states goes with
/// it, named by its row. An ABI asks it before it reads a row of the plan; a client's plan, and one
/// whose endpoints are all of a kind, is as it was.
pub fn tried_once_first(mut plan: OpenPlan) -> OpenPlan {
    let mut rows: Vec<(usize, String)> = core::mem::take(&mut plan.connect)
        .into_iter()
        .enumerate()
        .collect();
    if plan.role != WhatAmI::Client {
        rows.sort_by_key(|(_, endpoint)| dialled_behind(&plan, endpoint));
    }
    for material in &mut plan.endpoint_tls {
        if material.role == wz_platform::tls_material::TlsRole::Dial {
            if let Some(row) = rows.iter().position(|(stated, _)| *stated == material.row) {
                material.row = row;
            }
        }
    }
    plan.connect = rows.into_iter().map(|(_, endpoint)| endpoint).collect();
    plan
}

/// The failure policy and the retry schedules every endpoint of a phase runs under: the phase's
/// own, with each endpoint's `#exit_on_failure` on top, as zenoh resolves it per endpoint
/// (`commons/zenoh-config/src/connection_retry.rs` @ `pub fn get_retry_config(`). An endpoint's
/// `#retry_period_*` is its link's own, read by the link from the text it is handed
/// (`LinkSettings::read_endpoint_config`) over these schedules, so endpoints that state
/// different waits share a phase.
#[derive(Debug, Clone, Copy, PartialEq)]
struct EndpointsPhase {
    policy: PhasePolicy,
    schedule: RetryPolicy,
    redial: Option<RetryPolicy>,
}

impl EndpointsPhase {
    /// The phase of `endpoints` over the phase's `policy`, `schedule` and `redial`, each
    /// endpoint's `#exit_on_failure` read where `reads_exit` says. This engine runs one policy
    /// for every endpoint of a phase, so endpoints whose tails make it differ are refused by their
    /// key rather than run under the phase's.
    fn of(
        policy: PhasePolicy,
        schedule: RetryPolicy,
        redial: Option<RetryPolicy>,
        endpoints: &[String],
        reads_exit: bool,
    ) -> Result<Self, OpenRefusal> {
        let mut each = endpoints.iter().map(|endpoint| {
            if reads_exit {
                endpoint_policy(policy, endpoint)
            } else {
                policy
            }
        });
        let first = each.next().unwrap_or(policy);
        if each.all(|other| other == first) {
            Ok(Self {
                policy: first,
                schedule,
                redial,
            })
        } else {
            Err(OpenRefusal::EndpointTailsDiffer)
        }
    }
}

/// The texts of `endpoints` (a plan's `connect` or `listen`) the engine is handed, each as
/// [`crate::endpoint_tails::engine_text`] makes it: the open read the rest. The ABI makes them of
/// the plan before [`PlannedOpen::of`] takes it and hands the open views of them
/// ([`crate::open_source::OpenInput::of`]), so no type of this engine keeps them.
pub fn engine_texts(endpoints: &[String]) -> Vec<String> {
    endpoints
        .iter()
        .map(|endpoint| crate::endpoint_tails::engine_text(endpoint).into_owned())
        .collect()
}

/// The count of the texts [`engine_texts`] makes of `endpoints`.
fn engine_count(endpoints: &[String]) -> Counted {
    endpoints
        .iter()
        .fold(Counted::default(), |counted, endpoint| {
            counted.and([crate::endpoint_tails::engine_text(endpoint).as_ref()])
        })
}

/// The first wait between the rounds of a session that dials its lost endpoints again, from the
/// first period of its re-dial schedule. zenoh takes a first period of 0 and then dials again with
/// no wait, every round, whatever the factor (`commons/zenoh-config/src/connection_retry.rs` @
/// `if self.conf.period_init_ms == 0 {`, slept by `zenoh/src/net/runtime/orchestrator.rs` @
/// `let wait_time = period.next_duration();`). The engine counts this wait in whole milliseconds
/// and holds none of 0, so such a schedule waits the smallest it counts, which a rule of no first
/// wait keeps from growing (`wz_session_core::link_life`).
fn redial_wait(period_init_ms: u64) -> NonZeroU64 {
    NonZeroU64::new(period_init_ms).unwrap_or(NonZeroU64::MIN)
}

/// The rule the waits of the connect phase grow by, which the rounds of a session that dials
/// again grow by too: the schedule's own. A session that states no endpoint dials the node it
/// looks up, for each answer and not by the schedule in zenoh
/// (`zenoh/src/net/runtime/orchestrator.rs` @
/// `if self.connect(&hello.zid, &hello.locators).await {`), so a first period of 0 is no reason to
/// dial that node once: it waits the smallest wait the engine counts.
fn connect_pace(schedule: RetryPolicy, endpoints: &[String]) -> PaceRule {
    if schedule.period_init_ms == 0 && endpoints.is_empty() {
        PaceRule::of(RetryPolicy::constant(redial_wait(0).get()))
    } else {
        PaceRule::of(schedule)
    }
}

/// `duration` in whole milliseconds, held to `u64::MAX`.
fn millis(duration: std::time::Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use wz_open_plan::open_plan::{dial_role, StatedEndpoints};
    use wz_session_core::policy::Original;

    fn choices() -> CoopChoices {
        CoopChoices {
            tx_queue: TxQueueConf::of_snapshot(
                &SessionPolicy::of_original(Original::ZenohC),
                &wz_session_core::limits::SessionLimits::defaults(),
            ),
            idle_wait_ms: 7,
            initial_final: InitialFinal::EVERY_PEER_LINK,
            reply_keys: ReplyKeyDialect::Zenoh,
            wire_dialect: WireDialect::Zenoh,
            #[cfg(feature = "liveliness-to-self")]
            liveliness_to_self: Some(crate::LivelinessToSelf::EachToken),
            #[cfg(not(feature = "liveliness-to-self"))]
            liveliness_to_self: None,
            clock_moves: None,
            lease_beside_read: None,
        }
    }

    /// The plan of `document` for this engine, in the role its `mode` names, dialling `connect`
    /// as the ABI's store states it.
    fn plan(document: &str, mode: Option<&str>, connect: &[&str]) -> Result<OpenPlan, OpenRefusal> {
        OpenPlan::resolve::<CoopBuild>(
            dial_role::<CoopBuild>(mode),
            StatedEndpoints {
                connect: connect.iter().map(|e| String::from(*e)).collect(),
                listen: Default::default(),
            },
            Some(document),
            Original::ZenohC,
        )
    }

    /// Every key this engine acts on (`key_state` of what `CoopBuild` carries), driven alone
    /// off its default, moves the plan of its open: none is read and then left undone. Each
    /// document is opened dialling [`ROUTER`] where it states no endpoint, as the ABI's store
    /// states one beside it, so a build without the peer role, a client, has something to dial.
    /// Turned red by a capability stated carried whose key the plan does not hold.
    #[test]
    fn every_key_this_engine_acts_on_reaches_its_plan() {
        use wz_open_plan::open_plan::{mapped_keys_the_plan_does_not_read, SessionReach};

        assert_eq!(
            mapped_keys_the_plan_does_not_read::<CoopBuild>(SessionReach::default(), ROUTER),
            Vec::<&str>::new()
        );
    }

    /// The faces a session holds are held to the `transport/unicast/max_sessions` its document
    /// states, its dial role's among them, and a count past those the build admits is refused by
    /// the key in every role; a document that states none holds every face the limits admit (the
    /// CONTROL). Turned red by a bound held to the build's rather than refused, or one the open
    /// leaves unread.
    #[cfg(feature = "listen")]
    #[test]
    fn a_documents_session_bound_holds_its_faces_and_one_past_the_build_is_refused() {
        let admitted = admitted_faces(&wz_session_core::limits::SessionLimits::defaults())
            .expect("the build's limits");
        let faces = |document: String, mode: &str| {
            let plan = plan(&document, Some(mode), ROUTER).expect("a document this engine reads");
            PlannedOpen::of(plan, choices()).map(|open| open.config.max_faces)
        };
        let listening = |extra: &str| {
            format!(r#"{{ mode: "peer", listen: {{ endpoints: ["tcp/127.0.0.1:0"] }}{extra} }}"#)
        };
        let bound =
            |count: usize| format!(", transport: {{ unicast: {{ max_sessions: {count} }} }}");
        assert_eq!(
            faces(listening(""), "peer"),
            Ok(admitted.saturating_sub(1)),
            "CONTROL: a document that states none"
        );
        assert_eq!(
            faces(listening(&bound(admitted)), "peer"),
            Ok(admitted.saturating_sub(1)),
            "the build's own count"
        );
        if admitted >= 2 {
            assert_eq!(faces(listening(&bound(2)), "peer"), Ok(1), "a lower count");
        }
        let past = Err(PlanNotOpened::Refused(OpenRefusal::SessionsPastBuild));
        assert_eq!(faces(listening(&bound(admitted + 1)), "peer"), past);
        assert_eq!(
            faces(
                format!(r#"{{ mode: "client"{} }}"#, bound(admitted + 1)),
                "client"
            ),
            past,
            "whatever the session holds"
        );
    }

    /// The open of the plan of `document` ([`plan`]), both of which this engine takes.
    pub(crate) fn opened(document: &str, mode: Option<&str>, connect: &[&str]) -> PlannedOpen {
        let plan = plan(document, mode, connect).expect("a document this engine reads");
        PlannedOpen::of(plan, choices()).expect("a plan this engine opens")
    }

    /// [`opened`], with the texts the ABI hands the open of the endpoints it dials and of those it
    /// listens on ([`engine_texts`]).
    fn opened_with_texts(
        document: &str,
        mode: Option<&str>,
        connect: &[&str],
    ) -> (PlannedOpen, Vec<String>, Vec<String>) {
        let plan = plan(document, mode, connect).expect("a document this engine reads");
        let (dial, listen) = (engine_texts(&plan.connect), engine_texts(&plan.listen));
        let open = PlannedOpen::of(plan, choices()).expect("a plan this engine opens");
        (open, dial, listen)
    }

    const ROUTER: &[&str] = &["tcp/127.0.0.1:7447"];

    /// A router that listens on nothing and scouts nothing, beside `extra`, a document's keys.
    #[cfg(feature = "router")]
    fn alone(mode: &str, extra: &str) -> String {
        format!(
            r#"{{ mode: "{mode}", listen: {{ endpoints: [] }}, scouting: {{ multicast: {{ enabled: false }} }}, {extra} }}"#
        )
    }

    /// A router's plan opens a node of its role, keeping its south apart as the plan states (the
    /// preset, for a document that states none), and a client's opens none. Turned red by a
    /// factory that leaves `CoopConfig::node` unset for a router (the session would route nothing)
    /// or sets it for a session that is no node.
    #[cfg(feature = "router")]
    #[test]
    fn a_routers_plan_opens_a_node_and_a_clients_does_not() {
        let router = opened(&alone("router", ""), Some("router"), &[]);
        assert_eq!(router.config.whatami, WhatAmI::Router);
        let node = router.config.node.as_ref().expect("a router is a node");
        assert_eq!(
            node.south,
            wz_session_core::region_partition::SouthPartition::Auto
        );
        let client = opened(r#"{ mode: "client" }"#, Some("client"), ROUTER);
        assert!(client.config.node.is_none(), "CONTROL: a client is no node");
    }

    /// A peer's plan opens no node and hands the session the one it becomes with its first link to a
    /// remote south of it, as the document states it; a router's, which is a node from its open, and
    /// a client's, which is none, hand it none. Nor does a peer's whose links do for themselves what
    /// a node's leave to its router, or that states a value the router does not do: one whose
    /// entities name their links. One that answers no peer's Interest becomes one, as the router
    /// answers none either. Turned red by a factory that leaves `CoopConfig::node_at_south` unset
    /// for a peer, or by a rule that reads its role alone (`becomes_node`).
    #[cfg(feature = "router")]
    #[test]
    fn a_peers_plan_hands_it_the_node_it_becomes() {
        let becomes = |mode: &str, extra: &str| {
            let config = opened(&alone(mode, extra), Some(mode), &[]).config;
            (config.node.is_some(), config.node_at_south)
        };
        let (node, at_south) = becomes("peer", "");
        assert!(!node, "a peer among peers is no node");
        let of = |state: &dyn Fn(&mut wz_session_core::policy::SessionPolicy) -> bool| {
            let mut stating =
                plan(&alone("peer", ""), Some("peer"), &[]).expect("a document this engine reads");
            state(&mut stating.session_policy).then(|| {
                let open = PlannedOpen::of(stating, choices()).expect("the peer opens");
                open.config.node_at_south.is_some()
            })
        };
        assert_eq!(
            of(&|policy| {
                let off = wz_session_core::policy::InterestAnswer::Off;
                policy.select_interest_answer(off).is_ok()
            }),
            Some(true),
            "a peer that answers no Interest"
        );
        assert_ne!(
            of(&|policy| {
                let on = wz_session_core::policy::EntityLinkRestriction::On;
                policy.select_entity_link_restriction(on).is_ok()
            }),
            Some(true),
            "a peer whose entities name their links"
        );
        let at_south = at_south.expect("and becomes one");
        assert_eq!(
            at_south.south,
            wz_session_core::region_partition::SouthPartition::Auto
        );
        assert!(matches!(becomes("router", ""), (true, None)));
        let client = opened(r#"{ mode: "client" }"#, Some("client"), ROUTER);
        assert!(client.config.node_at_south.is_none());
        #[cfg(feature = "routing-namespace")]
        assert!(matches!(
            becomes("peer", r#"namespace: "apart""#),
            (false, None)
        ));
    }

    /// A peer that listens opens as a node where its document gives its links a node's part, a
    /// namespace to key what they carry or rules to judge it by, for a client may come to it and
    /// those links hand neither to a router made later; the same peer listening on nothing opens as
    /// none, and one that states neither becomes one later (the CONTROLs). Turned red by a factory
    /// that leaves such a peer to become a node (`opens_as_node`), which it never would.
    #[cfg(all(
        feature = "router",
        feature = "interest-answer",
        feature = "interceptors",
        feature = "routing-namespace"
    ))]
    #[test]
    fn a_listening_peer_whose_links_do_a_nodes_part_opens_as_one() {
        let opens = |listens: &str, extra: &str| {
            let document = alone("peer", extra).replacen("[]", listens, 1);
            let config = opened(&document, Some("peer"), &[]).config;
            (config.node.is_some(), config.node_at_south.is_some())
        };
        const PORT: &str = r#"["tcp/127.0.0.1:0"]"#;
        assert_eq!(opens(PORT, ""), (false, true), "CONTROL: neither stated");
        for stated in [
            r#"access_control: { enabled: true, default_permission: "deny" }"#,
            r#"namespace: "apart""#,
        ] {
            assert_eq!(opens(PORT, stated), (true, false), "{stated}");
            assert_eq!(opens("[]", stated), (false, false), "CONTROL: {stated}");
        }
    }

    /// A listening peer that states what its router does not do opens and is named for the log: a
    /// policy value, a second group, a router weighed twice. The CONTROLs name nothing: the same
    /// peer that states none, one no client comes to, and a router. Turned red by a peer that opens
    /// to route nothing between its clients and says so nowhere (`keeps_clients_apart`).
    #[cfg(feature = "router")]
    #[test]
    fn a_listening_peer_that_keeps_its_clients_apart_says_why() {
        const PORT: &str = r#""tcp/127.0.0.1:0""#;
        let listening = |mode: &str, listens: &str, extra: &str| {
            let document = alone(mode, extra).replacen("[]", &format!("[{listens}]"), 1);
            plan(&document, Some(mode), &[]).expect("a document this engine reads")
        };
        let said = |plan: OpenPlan| {
            let [apart, routing] = [false, true].map(|routes| keeps_clients_apart(&plan, routes));
            let open = PlannedOpen::of(plan, choices()).expect("the plan opens");
            if open.config.node.is_some() || open.config.node_at_south.is_some() {
                routing
            } else {
                apart
            }
        };
        assert_eq!(said(listening("peer", PORT, "")), None, "CONTROL");
        assert_eq!(said(listening("router", PORT, "")), None, "CONTROL");
        let twice = weighing(r#"{ dst_zid: "a1", weight: 250 }, { dst_zid: "a1", weight: 7 }"#);
        assert_eq!(
            said(listening("peer", PORT, &twice)),
            Some("a repeated link weight")
        );
        assert_eq!(said(listening("peer", "", &twice)), None, "CONTROL");
        let mut restricted = listening("peer", PORT, "");
        let on = wz_session_core::policy::EntityLinkRestriction::On;
        if restricted
            .session_policy
            .select_entity_link_restriction(on)
            .is_ok()
        {
            assert_eq!(not_run_on_node(&restricted, false), None, "CONTROL");
            assert_eq!(
                not_run_on_node(&restricted, true),
                Some("entity-link-restriction"),
                "a node of the same value"
            );
            assert_eq!(said(restricted), Some("entity-link-restriction"));
        }
        assert_eq!(
            not_run_on_node(&listening("router", PORT, ""), true),
            None,
            "CONTROL"
        );
        #[cfg(all(feature = "group", feature = "multicast-beside-unicast"))]
        {
            const GROUPS: &str =
                r#""udp/224.0.0.224:7446#iface=lo", "udp/224.0.0.225:7447#iface=lo""#;
            assert_eq!(
                said(listening("peer", &format!("{PORT}, {GROUPS}"), "")),
                Some("more than one multicast group")
            );
        }
    }

    /// `body`, the rows of `routing/router/linkstate/transport_weights`, as a document's member.
    fn weighing(rows: &str) -> String {
        format!("routing: {{ router: {{ linkstate: {{ transport_weights: [{rows}] }} }} }}")
    }

    /// A router's plan hands its node the weight the document gives each router, and a router named
    /// twice refuses the open by the key, where the same document opens as a peer, which keeps no
    /// graph of the routers to weigh (the CONTROL). Turned red by a factory that leaves the
    /// weights out of `NodeAsk`, keeps one of the two rows, or refuses them in every role.
    #[cfg(feature = "router")]
    #[test]
    fn a_routers_plan_gives_its_links_the_weights_the_document_states() {
        use wz_routing_graph::{LinkEdgeWeight, Zid};

        const KEY: &str = "routing/router/linkstate/transport_weights";
        let weights_of = |document: &str, mode: &str| {
            let read = plan(document, Some(mode), &[]).expect("a document this engine reads");
            assert!(
                !read.ignored.iter().any(|key| key == KEY),
                "{:?}",
                read.ignored
            );
            PlannedOpen::of(read, choices())
                .map(|open| open.config.node.map(|node| node.link_weights))
        };
        assert!(
            weights_of(&alone("router", ""), "router")
                .expect("CONTROL: the router opens")
                .expect("CONTROL: a router is a node")
                .is_empty(),
            "CONTROL: a document that states none"
        );
        let one = weighing(r#"{ dst_zid: "a1", weight: 250 }"#);
        let weights = weights_of(&alone("router", &one), "router")
            .expect("the router opens")
            .expect("a router is a node");
        assert_eq!(weights.len(), 1);
        assert_eq!(
            weights.get(&Zid::from_slice(&[0xa1])),
            Some(&LinkEdgeWeight::from_raw(250))
        );
        let twice = weighing(r#"{ dst_zid: "a1", weight: 250 }, { dst_zid: "a1", weight: 7 }"#);
        assert!(
            weights_of(&alone("peer", &twice), "peer")
                .expect("CONTROL: the peer opens")
                .is_none(),
            "CONTROL: a peer is no node"
        );
        assert_eq!(
            weights_of(&alone("router", &twice), "router").err(),
            Some(PlanNotOpened::Refused(OpenRefusal::RepeatedLinkWeight))
        );
    }

    /// The key that bounds a current interest's wait.
    #[cfg(any(feature = "router", not(feature = "liveliness-get")))]
    const INTEREST_TIMEOUT: &str = "routing/interests/timeout";

    /// A router's plan hands its node the wait of `routing/interests/timeout`, upstream's ten
    /// seconds where the document states none (the CONTROL), and reports it as acted on. Turned red
    /// by a factory that leaves it out of `NodeAsk`, or `CARRIES.interest_timeout` left unstated.
    #[cfg(feature = "router")]
    #[test]
    fn a_routers_plan_hands_its_node_the_wait_of_an_interest() {
        use core::time::Duration;

        let waits = |extra: &str| {
            let document = alone("router", extra);
            let read = plan(&document, Some("router"), &[]).expect("a plan");
            assert!(
                !read.ignored.iter().any(|key| key == INTEREST_TIMEOUT),
                "{:?}",
                read.ignored
            );
            let open = opened(&document, Some("router"), &[]);
            open.config
                .node
                .expect("a router is a node")
                .interest_timeout
        };
        assert_eq!(waits(""), Some(Duration::from_secs(10)), "CONTROL");
        assert_eq!(
            waits("routing: { interests: { timeout: 2000 } }"),
            Some(Duration::from_secs(2))
        );
    }

    /// A session that is no node bounds its own current interests by the document's wait, upstream's
    /// ten seconds where it states none (the CONTROL). Turned red by a factory that leaves
    /// `CoopConfig::interest_timeout` unset.
    #[cfg(feature = "liveliness-get")]
    #[test]
    fn a_clients_plan_bounds_its_own_current_interests() {
        use core::time::Duration;

        let bound = |document: &str| {
            opened(document, Some("client"), ROUTER)
                .config
                .interest_timeout
        };
        let of = |ms: u64| Some(crate::InterestTimeout::of(Duration::from_millis(ms)));
        assert_eq!(bound(r#"{ mode: "client" }"#), of(10_000), "CONTROL");
        assert_eq!(
            bound(r#"{ mode: "client", routing: { interests: { timeout: 2000 } } }"#),
            of(2_000)
        );
    }

    /// A build that sends no current interest, for neither a get of its own nor a node's clients,
    /// reports the wait a document states among the keys it does not act on. The CONTROL is a
    /// document that states none. Turned red by `CARRIES.interest_timeout` stated for every build.
    #[cfg(not(any(feature = "liveliness-get", feature = "router")))]
    #[test]
    fn a_build_with_no_current_interest_reports_the_wait_it_does_not_act_on() {
        let reports = |document: &str| {
            plan(document, Some("client"), ROUTER)
                .expect("a plan")
                .ignored
                .iter()
                .any(|key| key == INTEREST_TIMEOUT)
        };
        assert!(!reports(r#"{ mode: "client" }"#), "CONTROL");
        assert!(reports(
            r#"{ mode: "client", routing: { interests: { timeout: 2000 } } }"#
        ));
    }

    /// A build without the router weighs no link: the weights a document states are among the keys
    /// its plan reports, and none reaches the plan. The CONTROL is a document that states none.
    /// Turned red by `CARRIES.link_weights` stated for a build that makes no graph of the routers.
    #[cfg(not(feature = "router"))]
    #[test]
    fn a_build_without_the_router_reports_the_link_weights_it_does_not_act_on() {
        const KEY: &str = "routing/router/linkstate/transport_weights";
        let read = |document: &str| plan(document, Some("client"), ROUTER).expect("a plan");
        let reports = |plan: &OpenPlan| plan.ignored.iter().any(|key| key == KEY);
        assert!(!reports(&read(r#"{ mode: "client" }"#)), "CONTROL");
        let stated = read(&format!(
            r#"{{ mode: "client", {} }}"#,
            weighing(r#"{ dst_zid: "a1", weight: 250 }"#)
        ));
        assert!(reports(&stated), "{:?}", stated.ignored);
        assert!(stated.link_weights.is_empty());
    }

    /// A node's plan that states the aggregation of the session's declarations opens as a node
    /// that keeps it, as a peer's does: its router hosts each aggregate as one subscriber
    /// (`Session::set_declaration_aggregation`). The CONTROL is the same document for a peer,
    /// which is no node. Turned red by `uncarried_on_node` refusing the aggregation
    /// (`NotOnNode`), or a factory that drops it for a node.
    #[cfg(feature = "router")]
    #[test]
    fn a_nodes_plan_that_states_an_aggregation_opens_a_node_that_keeps_it() {
        let extra = r#"aggregation: { subscribers: ["a/**"], publishers: ["b/**"] }"#;
        let peer = opened(&alone("peer", extra), Some("peer"), &[]);
        assert!(peer.config.node.is_none(), "CONTROL: a peer is no node");
        assert_eq!(peer.session.aggregation.subscribers(), ["a/**"], "CONTROL");
        let router = opened(&alone("router", extra), Some("router"), &[]);
        assert!(router.config.node.is_some(), "a router is a node");
        assert_eq!(router.session.aggregation.subscribers(), ["a/**"]);
        assert_eq!(router.session.aggregation.publishers(), ["b/**"]);
    }

    /// A node's plan that states a namespace opens as a node under it, which its router's face for
    /// the session carries (`CoopConfig::link_namespace`). The CONTROL is the same document for
    /// a peer, which is no node and opens under it too. Turned red by `uncarried_on_node`
    /// refusing the namespace (`NotOnNode`), or a factory that drops it for a node.
    #[cfg(all(feature = "router", feature = "routing-namespace"))]
    #[test]
    fn a_nodes_plan_that_states_a_namespace_opens_a_node_under_it() {
        let namespace = |open: &PlannedOpen| {
            open.asks
                .namespace
                .as_ref()
                .map(|ns| ns.as_str().to_owned())
        };
        let extra = r#"namespace: "ns/a""#;
        let peer = opened(&alone("peer", extra), Some("peer"), &[]);
        assert!(peer.config.node.is_none(), "CONTROL: a peer is no node");
        assert_eq!(namespace(&peer).as_deref(), Some("ns/a"), "CONTROL");
        let router = opened(&alone("router", extra), Some("router"), &[]);
        assert!(router.config.node.is_some(), "a router is a node");
        assert_eq!(namespace(&router).as_deref(), Some("ns/a"));
    }

    /// A node that states the `govern-multicast` policy on and joins a group opens under it: its
    /// router judges what the group brings and what it sends the group by the node's rules, as the
    /// tokio engine's router node does. The CONTROLS are the same node with the policy off and a
    /// peer stating it on, each opened with its group. Turned red by `uncarried_on_node` refusing
    /// the policy beside a group.
    #[cfg(all(
        feature = "router",
        feature = "listen",
        feature = "access-acl-multicast"
    ))]
    #[test]
    fn a_node_that_governs_its_group_opens_under_the_policy() {
        let made = |mode: &str, governs: &str| {
            let document = format!(
                r#"{{ mode: "{mode}", listen: {{ endpoints: ["udp/224.0.0.224:7446#iface=lo"] }}, scouting: {{ multicast: {{ enabled: false }}, gossip: {{ enabled: false }} }}, zext: {{ policies: {{ "govern-multicast": "{governs}" }} }} }}"#
            );
            PlannedOpen::of(
                plan(&document, Some(mode), &[]).expect("a document the reader reads"),
                choices(),
            )
        };
        let governs = made("router", "on").expect("a node that governs its group opens");
        assert!(governs.config.node.is_some(), "a router is a node");
        assert!(governs.policy.govern_multicast(), "under the policy");
        assert_eq!(governs.config.groups, 1, "with its group");
        let node = made("router", "off").expect("CONTROL: a node with the policy off opens");
        assert!(node.config.node.is_some(), "CONTROL: a router is a node");
        assert_eq!(node.config.groups, 1, "CONTROL: with its group");
        let peer = made("peer", "on").expect("CONTROL: a peer governs its own group");
        assert!(peer.policy.govern_multicast());
        assert_eq!(peer.config.groups, 1);
    }

    /// A node joins one group, which its router holds as a face, and is refused a second by name:
    /// the router reads the routers among one group's members as the other gateways of its groups
    /// (`FaceRouter::set_mcast_group_members`). The CONTROL is the node of one group, which opens
    /// as a node with its group. Turned red by `uncarried_on_node` refusing every group, or none.
    #[cfg(all(
        feature = "router",
        feature = "group",
        feature = "multicast-beside-unicast"
    ))]
    #[test]
    fn a_node_joins_one_group_and_is_refused_a_second_by_name() {
        let made = |groups: &str| {
            let document = format!(
                r#"{{ mode: "router", listen: {{ endpoints: [{groups}] }}, scouting: {{ multicast: {{ enabled: false }}, gossip: {{ enabled: false }} }} }}"#
            );
            PlannedOpen::of(
                plan(&document, Some("router"), &[]).expect("a document the reader reads"),
                choices(),
            )
        };
        let one =
            made(r#""udp/224.0.0.224:7446#iface=lo""#).expect("CONTROL: a node of one group opens");
        assert!(one.config.node.is_some(), "CONTROL: a router is a node");
        assert_eq!(one.config.groups, 1, "CONTROL: with its group");
        assert_eq!(
            made(r#""udp/224.0.0.224:7446#iface=lo", "udp/224.0.0.225:7447#iface=lo""#).err(),
            Some(PlanNotOpened::NotOnNode("more than one multicast group"))
        );
    }

    /// A peer that listens and joins a group opens as a node, whose router holds the group, for a
    /// client may come to it and the group's members would be told of the session twice by a router
    /// made later. The CONTROLs are the peer of the group alone, which no client comes to, and the
    /// one that joins a second group, which no router holds beside the first: each opens as none,
    /// and becomes none. Turned red by a group that keeps the peer from routing for its clients
    /// (`opens_as_node`), or by a second one that refuses its open.
    #[cfg(all(
        feature = "router",
        feature = "interest-answer",
        feature = "group",
        feature = "multicast-beside-unicast"
    ))]
    #[test]
    fn a_listening_peer_in_a_group_opens_as_a_node() {
        const PORT: &str = r#""tcp/127.0.0.1:0""#;
        const ONE: &str = r#""udp/224.0.0.224:7446#iface=lo""#;
        const OTHER: &str = r#""udp/224.0.0.225:7447#iface=lo""#;
        let opens = |listens: &[&str]| {
            let document =
                alone("peer", "").replacen("[]", &format!("[{}]", listens.join(", ")), 1);
            let config = opened(&document, Some("peer"), &[]).config;
            assert!(
                config.node_at_south.is_none(),
                "{listens:?} becomes one later"
            );
            (config.node.is_some(), config.groups)
        };
        assert_eq!(opens(&[PORT, ONE]), (true, 1));
        assert_eq!(opens(&[ONE]), (false, 1), "CONTROL: it listens on nothing");
        assert_eq!(
            opens(&[PORT, ONE, OTHER]),
            (false, 2),
            "CONTROL: two groups"
        );
    }

    /// A peer's endpoints that all state the same `#exit_on_failure` tail run under it: one
    /// endpoint whose tail makes its failure fatal makes the connect required over the peer's
    /// default. The CONTROL is the same endpoint without the tail. Turned red by a factory that
    /// reads the phase's policy alone.
    #[cfg(feature = "listen")]
    #[test]
    fn a_peers_endpoints_run_under_the_exit_tail_they_all_state() {
        let tailed = opened(
            r#"{ mode: "peer" }"#,
            Some("peer"),
            &["tcp/127.0.0.1:7447#exit_on_failure=true"],
        );
        let plain = opened(r#"{ mode: "peer" }"#, Some("peer"), ROUTER);
        assert!(
            !plain.config.persistence.connect_required,
            "CONTROL: zenoh's peer default"
        );
        assert!(tailed.config.persistence.connect_required);
    }

    /// Endpoints whose tails give them different failure policies are refused by their key, as
    /// are listen endpoints that do; endpoints whose retry waits differ open, each link reading
    /// its own from the text it is handed. Turned red by a factory that runs them all under the
    /// first one's, or the phase's, or refuses waits each link reads itself.
    #[cfg(feature = "listen")]
    #[test]
    fn endpoints_whose_tails_differ_are_refused() {
        let refused = |connect: &[&str], listen: &[&str]| {
            let plan = OpenPlan::resolve::<CoopBuild>(
                dial_role::<CoopBuild>(Some("peer")),
                StatedEndpoints {
                    connect: connect.iter().map(|e| String::from(*e)).collect(),
                    listen: listen.iter().map(|e| String::from(*e)).collect(),
                },
                Some(r#"{ mode: "peer" }"#),
                Original::ZenohC,
            )
            .expect("a document this engine reads");
            PlannedOpen::of(plan, choices()).err()
        };
        let differ = Some(PlanNotOpened::Refused(OpenRefusal::EndpointTailsDiffer));
        assert_eq!(
            refused(&["tcp/127.0.0.1:7447", "tcp/127.0.0.1:7448"], &[]),
            None,
            "CONTROL: endpoints with no tail"
        );
        assert_eq!(
            refused(
                &[
                    "tcp/127.0.0.1:7447#exit_on_failure=true",
                    "tcp/127.0.0.1:7448"
                ],
                &[]
            ),
            differ
        );
        assert_eq!(
            refused(
                &[
                    "tcp/127.0.0.1:7447#retry_period_init_ms=250",
                    "tcp/127.0.0.1:7448"
                ],
                &[]
            ),
            None
        );
        assert_eq!(
            refused(
                &[],
                &["tcp/127.0.0.1:0#exit_on_failure=false", "tcp/127.0.0.1:0"]
            ),
            differ
        );
        assert_eq!(
            OpenRefusal::EndpointTailsDiffer.key(),
            "connect/endpoints, listen/endpoints"
        );
    }

    /// The retry tail an endpoint states is its link's, handed to the engine in its text, and
    /// leaves the connect's pace the document's: the link lays it over that pace
    /// (`PaceRule::of_endpoint`), as zenoh lays it over `connect/retry`. Turned red by a tail
    /// read into the phase's pace, or cut from the text the link reads it from.
    #[test]
    fn the_retry_tail_an_endpoint_states_is_its_links_over_the_connects_pace() {
        let document = r#"{ mode: "client", connect: { timeout_ms: 2500 } }"#;
        let tailed = "tcp/127.0.0.1:7447#retry_period_init_ms=250";
        let (open, dial, _) = opened_with_texts(document, Some("client"), &[tailed]);
        let plain = opened(document, Some("client"), ROUTER);
        assert_eq!(
            open.config.persistence.connect_pace,
            plain.config.persistence.connect_pace
        );
        assert_eq!(dial, [tailed]);
        let mut link = wz_session_core::link_settings::LinkSettings::default();
        link.read_endpoint_config(tailed);
        let pace = open.config.persistence.connect_pace.of_endpoint(&link);
        assert_ne!(pace, open.config.persistence.connect_pace, "the link's own");
        assert_eq!(
            pace,
            PaceRule::of(RetryPolicy {
                period_init_ms: 250,
                ..plan(document, Some("client"), ROUTER)
                    .expect("a document this engine reads")
                    .dial
                    .schedule
            })
        );
    }

    /// A client's connect reads no endpoint's `#exit_on_failure`, as zenoh's single-link connect
    /// does not: a tail that would make a peer's failure survivable leaves the client's required.
    #[test]
    fn a_clients_connect_reads_no_exit_tail() {
        let open = opened(
            r#"{ mode: "client" }"#,
            Some("client"),
            &["tcp/127.0.0.1:7447#exit_on_failure=false"],
        );
        assert!(open.config.persistence.connect_required);
    }

    /// An IP endpoint's `#` config is read by the open and the engine is handed the text before
    /// it with the stream buffers its own reader reads, the keys the open acts on taken; the
    /// CONTROL is the same endpoint without a config. A key upstream's link acts on and this
    /// engine's links do not refuses the open by its name, whichever endpoint states it: the close
    /// of a link at its peer's expiry in a build that closes none there, and how a QUIC link sizes
    /// its datagrams in one without the link. Turned red by a key the open reads handed to the
    /// engine, whose reader refuses it, a buffer kept from it, a key the links would drop let
    /// through, or one they act on refused.
    #[test]
    fn an_endpoints_config_is_read_by_the_open_and_a_key_its_links_drop_refuses_it() {
        let client = r#"{ mode: "client" }"#;
        let (_, plain, _) = opened_with_texts(client, Some("client"), ROUTER);
        assert_eq!(plain, ["tcp/127.0.0.1:7447"], "CONTROL");
        let (_, tailed, _) = opened_with_texts(
            client,
            Some("client"),
            &["tcp/127.0.0.1:7447#so_rcvbuf=65536;exit_on_failure=true"],
        );
        assert_eq!(tailed, ["tcp/127.0.0.1:7447#so_rcvbuf=65536"]);
        let refused = |connect: &[&str]| {
            let plan = plan(client, Some("client"), connect).expect("a document this engine reads");
            PlannedOpen::of(plan, choices()).err()
        };
        assert_eq!(
            refused(&["quic/127.0.0.1:7447#initial_mtu=1300"]),
            dropped_unless(cfg!(feature = "quic"), "initial_mtu")
        );
        for connect in [
            &["quic/127.0.0.1:7447#close_link_on_expiration=true"][..],
            &[
                "tcp/127.0.0.1:7447",
                "quic/127.0.0.1:7448#close_link_on_expiration=true",
            ],
        ] {
            assert_eq!(
                refused(connect),
                dropped_unless(QUIC_CLOSES_AT_EXPIRY, "close_link_on_expiration")
            );
        }
    }

    /// Whether the build's QUIC links close at their peer's expiry (`crate::endpoint_tails`).
    const QUIC_CLOSES_AT_EXPIRY: bool = cfg!(all(
        feature = "quic",
        feature = "link-expiry",
        not(feature = "tls-mbedtls")
    ));

    /// The refusal of an endpoint's `key` by a build whose links drop it: none where `acted_on`.
    fn dropped_unless(acted_on: bool, key: &'static str) -> Option<PlanNotOpened> {
        (!acted_on).then_some(PlanNotOpened::EndpointKey(key))
    }

    /// A listen endpoint's `#` config is read as a dialled one's: the engine listens on the text
    /// before it with the buffers its reader reads (the CONTROL is a config of keys the engine acts
    /// on), and a key its links drop refuses the open, where one its links read is handed to them. A
    /// key no link reads refuses a sealed endpoint's and is left out of any other's. Turned red by a
    /// key the open reads handed to the engine, or a listen endpoint's keys left unread.
    #[cfg(feature = "listen")]
    #[test]
    fn a_listen_endpoints_config_is_read_as_a_dialled_ones() {
        let listened = |listen: &str| {
            let plan = OpenPlan::resolve::<CoopBuild>(
                dial_role::<CoopBuild>(Some("peer")),
                StatedEndpoints {
                    connect: Default::default(),
                    listen: vec![String::from(listen)].into(),
                },
                Some(r#"{ mode: "peer" }"#),
                Original::ZenohC,
            )
            .expect("a document this engine reads");
            let texts = engine_texts(&plan.listen);
            PlannedOpen::of(plan, choices()).map(|_| texts)
        };
        assert_eq!(
            listened("tcp/127.0.0.1:0#so_sndbuf=4096;exit_on_failure=true"),
            Ok(vec![String::from("tcp/127.0.0.1:0#so_sndbuf=4096")]),
            "CONTROL"
        );
        let sized = "quic/127.0.0.1:0#initial_mtu=1300";
        assert_eq!(
            listened(sized),
            dropped_unless(cfg!(feature = "quic"), "initial_mtu")
                .map_or_else(|| Ok(vec![String::from(sized)]), Err)
        );
        // A build with no TLS link has nothing that acts on the key it reads first.
        let tls = cfg!(any(feature = "tls-mbedtls", feature = "tls-rustls"));
        assert_eq!(
            listened("tls/127.0.0.1:0#none=lo;enable_mtls=true"),
            Err(dropped_unless(tls, "enable_mtls").unwrap_or(PlanNotOpened::EndpointKeyUnread))
        );
        assert_eq!(
            listened("tcp/127.0.0.1:0#none=lo;so_sndbuf=4096"),
            Ok(vec![String::from("tcp/127.0.0.1:0#so_sndbuf=4096")])
        );
        assert_eq!(
            listened("quic/127.0.0.1:0#close_link_on_expiration=true"),
            dropped_unless(QUIC_CLOSES_AT_EXPIRY, "close_link_on_expiration")
                .map_or_else(|| Ok(vec![String::from("quic/127.0.0.1:0")]), Err)
        );
    }

    #[test]
    fn a_clients_endpoints_are_alternatives_dialled_once_and_required() {
        let (open, dial, listen) = opened_with_texts(
            r#"{ mode: "client" }"#,
            Some("client"),
            &["tcp/127.0.0.1:7447", "tcp/127.0.0.1:7448"],
        );
        let config = &open.config;
        assert_eq!(config.whatami, WhatAmI::Client);
        assert_eq!(dial, ["tcp/127.0.0.1:7447", "tcp/127.0.0.1:7448"]);
        assert_eq!(open.asks.endpoints.count, 2);
        assert_eq!(open.asks.dial_set, DialSet::FirstAnswering);
        assert_eq!(config.persistence.connect, OpenRetry::Once);
        assert!(
            config.persistence.connect_required,
            "zenoh's client default"
        );
        assert_eq!(
            config.max_faces, 0,
            "a client holds its dial role's face alone"
        );
        assert!(listen.is_empty());
        assert_eq!(config.listen.count, 0);
        assert_eq!(config.idle_wait_ms, 7, "the ABI's choice");
        assert_eq!(
            config.initial_final,
            InitialFinal::EVERY_PEER_LINK,
            "the ABI's choice"
        );
        assert_eq!(
            config.liveliness_to_self,
            choices().liveliness_to_self,
            "the ABI's choice"
        );
    }

    /// The ABI's choice of where the keep-alives go reaches the config as it was made, and no
    /// document moves it: a choice of none leaves them to the read. Turned red by a factory that
    /// drops the choice or states one of its own.
    #[test]
    fn the_abis_choice_of_the_keep_alives_reaches_the_config() {
        let left = opened(r#"{ mode: "client" }"#, Some("client"), ROUTER);
        assert_eq!(left.config.lease_beside_read, None);
        #[cfg(feature = "paced-window")]
        {
            let plan = plan(r#"{ mode: "client" }"#, Some("client"), ROUTER)
                .expect("a document this engine reads");
            let beside = PlannedOpen::of(
                plan,
                CoopChoices {
                    lease_beside_read: Some(LeaseBesideRead),
                    ..choices()
                },
            )
            .expect("a plan this engine opens");
            assert_eq!(beside.config.lease_beside_read, Some(LeaseBesideRead));
        }
    }

    /// The ABI's wire dialect reaches the config and moves nothing of its queue, zenoh's the
    /// CONTROL. Turned red by a factory that drops the dialect, or decides the queue by it.
    #[test]
    fn the_abis_dialect_reaches_the_config_and_leaves_its_queue() {
        let zenohs = opened(r#"{ mode: "client" }"#, Some("client"), ROUTER);
        assert_eq!(zenohs.config.wire_dialect, WireDialect::Zenoh);
        let plan = plan(r#"{ mode: "client" }"#, Some("client"), ROUTER)
            .expect("a document this engine reads");
        let picos = PlannedOpen::of(
            plan,
            CoopChoices {
                wire_dialect: WireDialect::Pico,
                ..choices()
            },
        )
        .expect("a plan this engine opens");
        assert_eq!(picos.config.wire_dialect, WireDialect::Pico);
        assert_eq!(picos.config.tx_queue, zenohs.config.tx_queue);
    }

    /// A peer whose endpoints may fail and are dialled again opens before any of them answers;
    /// one that must reach them, one that tries them once, and a client (the CONTROLs) wait.
    /// Turned red by a factory that hands the engine the budget alone (`dials_behind`).
    #[cfg(feature = "listen")]
    #[test]
    fn a_peers_endpoints_that_may_fail_are_dialled_behind_its_open() {
        let connect = |document, mode, endpoints: &[&str]| {
            opened(document, Some(mode), endpoints)
                .config
                .persistence
                .connect
        };
        let peer = r#"{ mode: "peer" }"#;
        assert_eq!(connect(peer, "peer", ROUTER), OpenRetry::Behind);
        assert_eq!(
            connect(peer, "peer", &["tcp/127.0.0.1:7447#exit_on_failure=true"]),
            OpenRetry::Endless,
            "an endpoint the open fails without"
        );
        assert_eq!(
            connect(
                r#"{ mode: "peer", connect: { timeout_ms: 0 } }"#,
                "peer",
                ROUTER
            ),
            OpenRetry::Once,
            "endpoints tried once"
        );
        assert_eq!(
            connect(
                r#"{ mode: "client", connect: { timeout_ms: -1, exit_on_failure: false } }"#,
                "client",
                ROUTER
            ),
            OpenRetry::Endless,
            "a client"
        );
    }

    /// The open of a peer connects behind it the endpoints that are dialled again, beside one tried
    /// once, which it tries first and waits for itself whichever is stated first, and it waits so
    /// for a list tried once under a bound of its phase; the material an endpoint states stays its
    /// own. The CONTROLs are a list all of which is tried once, which the
    /// engine's open waits for, and a client's, dialled in the order stated. Turned red by an open
    /// that waits for each endpoint because one is tried once (`dials_behind`), by an order that
    /// keeps the one behind first or takes a row's material to another (`tried_once_first`), or by a
    /// window that waits for no try, or for more than an open's timeout each (`StartWindow::of`).
    #[cfg(feature = "listen")]
    #[test]
    fn a_peers_open_tries_once_first_and_connects_the_others_behind_it() {
        const ONCE: &str = "tcp/127.0.0.1:7447#retry_period_init_ms=0";
        const AGAIN: &str = "tcp/127.0.0.1:7448";
        let peer = r#"{ mode: "peer" }"#;
        let opened_as = |document: &str, mode, endpoints: &[&str]| {
            let mut plan = plan(document, Some(mode), endpoints).expect("a document it reads");
            plan.endpoint_tls = (0..endpoints.len())
                .map(|row| wz_open_plan::open_plan::EndpointMaterial {
                    row,
                    role: wz_platform::tls_material::TlsRole::Dial,
                    tls: Default::default(),
                    unread: Default::default(),
                    handshake_timeout_ms: Some(row as u64),
                    switch_unread: None,
                })
                .collect();
            let plan = tried_once_first(plan);
            let own: Vec<_> = plan
                .endpoint_tls
                .iter()
                .map(|own| (own.handshake_timeout_ms, plan.connect[own.row].clone()))
                .collect();
            for (row, (stated, (named, endpoint))) in endpoints.iter().zip(own).enumerate() {
                assert_eq!((named, endpoint.as_str()), (Some(row as u64), *stated));
            }
            let window = crate::start_window::StartWindow::of(&plan);
            let (once, behind) = window.rows();
            let rows = (once.to_vec(), behind.to_vec());
            assert_eq!(
                window.tries(),
                plan.dial.open_timeout * u32::try_from(once.len()).expect("a short list"),
                "each try has the one timeout of an open"
            );
            let texts = plan.connect.to_vec();
            let open = PlannedOpen::of(plan, choices()).expect("a plan this engine opens");
            (texts, rows, open.config.persistence.connect)
        };
        let mixed = (
            vec![ONCE.to_owned(), AGAIN.to_owned()],
            (vec![0], vec![1]),
            OpenRetry::Behind,
        );
        assert_eq!(opened_as(peer, "peer", &[ONCE, AGAIN]), mixed);
        assert_eq!(opened_as(peer, "peer", &[AGAIN, ONCE]), mixed);
        assert_eq!(
            opened_as(peer, "peer", &[ONCE]),
            (vec![ONCE.to_owned()], (vec![], vec![]), OpenRetry::Endless),
            "CONTROL: the engine's open waits"
        );
        let bounded = r#"{ mode: "peer", connect: { timeout_ms: 500 } }"#;
        assert_eq!(
            opened_as(bounded, "peer", &[ONCE]),
            (vec![ONCE.to_owned()], (vec![0], vec![]), OpenRetry::Behind),
            "a phase whose end fails the open, which the engine's open does not"
        );
        assert_eq!(
            opened_as(
                r#"{ mode: "peer", connect: { timeout_ms: 500, exit_on_failure: true } }"#,
                "peer",
                &[ONCE]
            ),
            (
                vec![ONCE.to_owned()],
                (vec![], vec![]),
                OpenRetry::For { ms: 500 }
            ),
            "CONTROL: an endpoint the engine's open fails without"
        );
        let client = r#"{ mode: "client", connect: { timeout_ms: -1 } }"#;
        let (texts, rows, _) = opened_as(client, "client", &[AGAIN, ONCE]);
        assert_eq!(texts, [AGAIN, ONCE], "CONTROL: in the order stated");
        assert_eq!(rows, (vec![], vec![]));
    }

    #[test]
    fn the_connect_and_listen_budgets_bound_the_engines_retries() {
        let open = opened(
            r#"{ mode: "client", connect: { timeout_ms: 2500, exit_on_failure: false } }"#,
            Some("client"),
            ROUTER,
        );
        assert_eq!(open.config.persistence.connect, OpenRetry::For { ms: 2500 });
        assert!(!open.config.persistence.connect_required);
        assert_eq!(retry_of(PhaseBudget::UNBOUNDED), OpenRetry::Endless);
        assert_eq!(retry_of(PhaseBudget::NO_RETRY), OpenRetry::Once);
        assert_eq!(
            retry_of(PhaseBudget::from_ms(-5)),
            OpenRetry::Endless,
            "every negative is upstream's unbounded"
        );
    }

    /// A document's schedule reaches the engine as stated, a first period of 0 with it, by which the
    /// engine tries an endpoint or a port once whatever the phase's budget
    /// (`PaceRule::tries_once`), and an endpoint's own first wait over it grows by the document's
    /// factor. A client that states no endpoint dials the node it looks up under no such rule.
    /// Turned red by a phase's budget read for its schedule (`retry_of`), a factor dropped with the
    /// first period, or a looked-up node dialled once (`connect_pace`).
    #[test]
    fn a_first_period_of_none_reaches_the_engine_with_its_schedule() {
        let zero = |phase: &str| {
            format!(
                r#"{phase}: {{ timeout_ms: -1, retry: {{ period_init_ms: 0, period_max_ms: 4000,
                     period_increase_factor: 2 }} }}"#
            )
        };
        let schedule = RetryPolicy {
            period_init_ms: 0,
            period_max_ms: 4000,
            period_increase_factor: 2.0,
        };
        let client = format!(r#"{{ mode: "client", {} }}"#, zero("connect"));
        let stated = opened(&client, Some("client"), ROUTER).config.persistence;
        assert_eq!(
            (stated.connect, stated.connect_pace),
            (OpenRetry::Endless, PaceRule::of(schedule))
        );
        assert!(stated.connect_pace.tries_once());
        let mut own = wz_session_core::link_settings::LinkSettings::default();
        own.read_endpoint_config("tcp/127.0.0.1:7447#retry_period_init_ms=250");
        assert_eq!(
            stated.connect_pace.of_endpoint(&own),
            PaceRule::of(RetryPolicy {
                period_init_ms: 250,
                ..schedule
            })
        );
        assert!(
            !connect_pace(schedule, &[]).tries_once(),
            "of a looked-up node"
        );
    }

    /// A port that may fail is listened on again without end behind the open, whatever the bound of
    /// the listen phase. The CONTROLs are a port the open waits for, one a phase of no time tries
    /// once, and one a session whose `listen-in-background` policy is off retries in its open's
    /// call, which the bound must end. Turned red by a port listened on behind the open under the
    /// budget alone (`PlannedOpen::of`).
    #[cfg(feature = "listen-in-background")]
    #[test]
    fn a_port_that_may_fail_is_listened_on_behind_the_open_whatever_the_budget() {
        use wz_session_core::policy::ListenInBackground;

        let listen = |timeout_ms: i64, exit: bool, behind| {
            let document = format!(
                r#"{{ mode: "peer", listen: {{ endpoints: ["tcp/127.0.0.1:0"],
                     timeout_ms: {timeout_ms}, exit_on_failure: {exit} }} }}"#
            );
            let mut plan =
                plan(&document, Some("peer"), ROUTER).expect("a document this engine reads");
            plan.session_policy
                .select_listen_in_background(behind)
                .expect("a build carrying listen-in-background admits both values");
            PlannedOpen::of(plan, choices())
                .expect("a plan this engine opens")
                .config
                .persistence
                .listen
        };
        let bounded = OpenRetry::For { ms: 600 };
        assert_eq!(
            listen(600, false, ListenInBackground::On),
            OpenRetry::Behind
        );
        assert_eq!(listen(-1, false, ListenInBackground::On), OpenRetry::Behind);
        assert_eq!(listen(600, true, ListenInBackground::On), bounded);
        assert_eq!(listen(0, false, ListenInBackground::On), OpenRetry::Once);
        assert_eq!(listen(600, false, ListenInBackground::Off), bounded);
    }

    /// [`a_first_period_of_none_reaches_the_engine_with_its_schedule`], of the ports.
    #[cfg(feature = "listen")]
    #[test]
    fn a_listen_period_of_none_reaches_the_engine() {
        let listen = |period_init_ms: u64| {
            let document = format!(
                r#"{{ mode: "peer", listen: {{ endpoints: ["tcp/127.0.0.1:0"], timeout_ms: -1,
                     retry: {{ period_init_ms: {period_init_ms} }} }} }}"#
            );
            let persistence = opened(&document, Some("peer"), ROUTER).config.persistence;
            (persistence.listen, persistence.listen_pace.tries_once())
        };
        assert_eq!(listen(0), (OpenRetry::Endless, true));
        assert_eq!(listen(500), (OpenRetry::Endless, false), "CONTROL");
    }

    /// A client that states where to go dials what it states and redials it after a loss, and
    /// looks nothing up. Turned red by a stated endpoint read as a lookup, or its redial dropped.
    #[test]
    fn a_client_that_states_where_to_go_dials_it_and_redials_it() {
        let plan = plan(r#"{ mode: "client" }"#, Some("client"), ROUTER)
            .expect("a document this engine reads");
        assert!(lookup_of(&plan).is_none());
        let config = PlannedOpen::of(plan, choices())
            .expect("a plan this engine opens")
            .config;
        assert!(matches!(config.dial_from, crate::DialFrom::Listed));
        assert!(config.redial_ms.is_some(), "a client redials its endpoints");
    }

    /// A session's reconnect policies decide whether and how it dials the endpoints it states
    /// again after a loss: with nothing stated as zenoh-c's sessions of either mode do
    /// (immediate-backoff, this plan's original); under as-mode a client at once and then every reconnect-interval-ms
    /// and a peer not at all; under every other value a session of either mode alike: none not
    /// at all, at-once-then-interval as as-mode's client, fixed-interval and after-peer-lease
    /// first after the interval and after the session's lease, immediate-backoff at once and then
    /// from the re-dial schedule's first period, grown. Under peer-close-is-final a peer's Close
    /// is final. Turned red by any value read as another, by the mode read past as-mode, or by
    /// the Close policy left unread.
    #[cfg(all(
        feature = "listen",
        feature = "reconnect-pace",
        feature = "peer-close-final"
    ))]
    #[test]
    fn a_sessions_reconnect_policies_pace_its_redials() {
        let pace = |mode: &str, policies: &str| {
            let document =
                format!(r#"{{ mode: "{mode}", zext: {{ policies: {{ {policies} }} }} }}"#);
            let plan = plan(&document, Some(mode), ROUTER).expect("a document this engine reads");
            let config = PlannedOpen::of(plan, choices())
                .expect("a plan this engine opens")
                .config;
            (
                config.redial_ms.map(NonZeroU64::get),
                config.reconnect,
                config.lease_ms,
            )
        };
        // reconnect-interval-ms's default, and zenoh's connect/retry first period.
        const INTERVAL_MS: u64 = 1000;
        for mode in ["peer", "client"] {
            let (wait, unstated, _) = pace(mode, "");
            assert_eq!(
                (wait, unstated.first_ms, unstated.grows),
                (Some(INTERVAL_MS), 0, true),
                "{mode}: with nothing stated, zenoh-c's immediate-backoff"
            );
            assert!(
                unstated.after_peer_close,
                "{mode}: a peer's Close is a loss like any other"
            );
        }
        let (wait, client, _) = pace("client", r#""reconnect": "as-mode""#);
        assert_eq!(
            (wait, client.first_ms, client.grows),
            (Some(INTERVAL_MS), 0, false),
            "as-mode: a client redials at once, then every interval"
        );
        assert_eq!(
            pace("peer", r#""reconnect": "as-mode""#).0,
            None,
            "as-mode: a peer dials a lost endpoint no more"
        );
        for mode in ["peer", "client"] {
            assert_eq!(pace(mode, r#""reconnect": "none""#).0, None, "{mode}: none");
            let (wait, once, _) = pace(mode, r#""reconnect": "at-once-then-interval""#);
            assert_eq!(
                (wait, once.first_ms, once.grows),
                (Some(INTERVAL_MS), 0, false)
            );
            let (wait, fixed, _) = pace(mode, r#""reconnect": "fixed-interval""#);
            assert_eq!(
                (wait, fixed.first_ms, fixed.grows),
                (Some(INTERVAL_MS), INTERVAL_MS, false)
            );
            let (wait, leased, lease_ms) = pace(mode, r#""reconnect": "after-peer-lease""#);
            assert_eq!(
                (wait, leased.first_ms, leased.grows),
                (Some(INTERVAL_MS), lease_ms, false)
            );
            assert_ne!(
                lease_ms, INTERVAL_MS,
                "CONTROL: the lease is told apart from the interval"
            );
            let (wait, grown, _) = pace(mode, r#""reconnect": "immediate-backoff""#);
            assert_eq!(
                (wait, grown.first_ms, grown.grows),
                (Some(INTERVAL_MS), 0, true)
            );
            let (_, closed, _) = pace(
                mode,
                r#""reconnect": "at-once-then-interval", "peer-close-is-final": "on""#,
            );
            assert!(
                !closed.after_peer_close,
                "{mode}: the peer's Close is final"
            );
        }
    }

    /// A build without the pace past a mode's holds as-mode alone, zenoh-c's own value
    /// included: with nothing stated a client dials again at once and then every
    /// reconnect-interval-ms and a peer not at all, and a document that states another value is
    /// refused before any session opens. Turned red by a value other than as-mode let into the
    /// domain, or by the original's immediate-backoff kept without its code.
    #[cfg(all(feature = "listen", not(feature = "reconnect-pace")))]
    #[test]
    fn a_build_without_the_pace_redials_as_its_mode_does() {
        let opened_with = |mode: &str, policies: &str| {
            let document =
                format!(r#"{{ mode: "{mode}", zext: {{ policies: {{ {policies} }} }} }}"#);
            plan(&document, Some(mode), ROUTER)
                .ok()
                .and_then(|plan| PlannedOpen::of(plan, choices()).ok())
                .map(|open| {
                    (
                        open.config.redial_ms.map(NonZeroU64::get),
                        open.config.reconnect,
                    )
                })
        };
        assert_eq!(
            opened_with("client", ""),
            Some((Some(1000), Reconnect::AT_ONCE)),
            "a client at once, then every interval"
        );
        assert_eq!(
            opened_with("peer", "").map(|(wait, _)| wait),
            Some(None),
            "a peer dials a lost endpoint no more"
        );
        for mode in ["peer", "client"] {
            assert_eq!(
                opened_with(mode, r#""reconnect": "fixed-interval""#),
                None,
                "{mode}: another value is refused"
            );
        }
    }

    /// A client that states no endpoint and scouts looks its node up in its dial walk: zenoh's
    /// lookup, over the host's sockets, within `scouting/timeout`, its open holding no face beside
    /// the dial role's. It redials nothing after a loss, as zenoh's client, unless the
    /// `lookup-after-loss` policy has it look again; a build without the walk refuses it by the
    /// feature. Turned red by a lookup that is not the walk's, a policy left unread, a redial kept
    /// for a node that is not looked up again, or the refusal of a build that has the walk.
    #[cfg(feature = "scout-survey")]
    #[test]
    fn a_client_that_states_no_endpoint_looks_its_node_up_in_its_walk() {
        let looking = |document: &str| {
            let plan = plan(document, Some("client"), &[]).expect("a document this engine reads");
            assert!(lookup_of(&plan).is_some());
            PlannedOpen::of(plan, choices())
        };
        let once = looking(r#"{ mode: "client", scouting: { timeout: 1500 } }"#);
        let again =
            looking(r#"{ mode: "client", zext: { policies: { "lookup-after-loss": "on" } } }"#);
        #[cfg(feature = "lookup-walk")]
        {
            let once = once.expect("a plan this engine opens");
            assert_eq!(once.asks.endpoints.count, 0);
            let once = once.config;
            assert_eq!(once.max_faces, 0, "the walk's link is the dial role's");
            assert_eq!(
                once.redial_ms, None,
                "a node looked up once is not dialled again"
            );
            let crate::DialFrom::LookedUp(ask) = &once.dial_from else {
                panic!("a client with nothing to dial looks its node up");
            };
            assert!(ask.port.is(crate::scout::HOST_LOOKUP));
            assert!(
                ask.asks_again,
                "zenoh's lookup asks again within its budget"
            );
            assert!(!ask.after_loss);
            assert_eq!(ask.scout.budget_ms, 1500);
            let again = again.expect("a plan this engine opens").config;
            let crate::DialFrom::LookedUp(ask) = &again.dial_from else {
                panic!("the policy keeps the lookup");
            };
            assert!(ask.after_loss, "the policy has the walk look again");
            assert!(
                again.redial_ms.is_some(),
                "and its walk starts again after a loss"
            );
        }
        #[cfg(not(feature = "lookup-walk"))]
        for refused in [once, again] {
            assert!(
                matches!(
                    refused,
                    Err(PlanNotOpened::NotInBuild(UnsupportedCapability {
                        feature: "lookup-walk",
                        ..
                    }))
                ),
                "a build without the walk refuses the lookup by its feature"
            );
        }
    }

    #[test]
    fn the_retry_schedules_pace_the_tries_and_the_redial() {
        let open = opened(
            r#"{ mode: "client",
                 connect: { retry: { period_init_ms: 500, period_max_ms: 2000, period_increase_factor: 3 } },
                 listen: { retry: { period_init_ms: 700, period_max_ms: 900, period_increase_factor: 1.5 } } }"#,
            Some("client"),
            ROUTER,
        );
        let persistence = &open.config.persistence;
        assert_eq!(
            persistence.connect_pace,
            PaceRule::of(wz_session_core::retry_period::RetryPolicy {
                period_init_ms: 500,
                period_max_ms: 2000,
                period_increase_factor: 3.0,
            })
        );
        assert_eq!(
            persistence.listen_pace,
            PaceRule::of(wz_session_core::retry_period::RetryPolicy {
                period_init_ms: 700,
                period_max_ms: 900,
                period_increase_factor: 1.5,
            })
        );
        let silent = opened(r#"{ mode: "client" }"#, Some("client"), ROUTER);
        assert_eq!(
            silent.config.persistence.connect_pace,
            PaceRule::of(wz_session_core::retry_period::RetryPolicy::ZENOH_DEFAULT),
            "a document that states no schedule is paced by zenoh's"
        );
    }

    /// A re-dial schedule whose first period is 0, which zenoh dials again with no wait every
    /// round whatever its factor, waits the smallest wait the engine counts, 1 ms, which its rule
    /// holds round after round (`wz_session_core::link_life`). A first period of 0 in an endpoint's tail is its link's, which holds it so too
    /// (`wz_session_core::link_life`), and leaves the session's as they are. The CONTROL is a first period
    /// above 0, the first wait as stated, grown by the schedule. Turned red by a first period of
    /// 0 read as no re-dial (`redial_wait`), or by a rule other than the schedule's.
    #[cfg(feature = "reconnect-pace")]
    #[test]
    fn a_redial_schedule_with_no_first_wait_waits_the_smallest_one_each_round() {
        let stated =
            |document: &str, connect: &[&str]| opened(document, Some("client"), connect).config;
        let zero = stated(
            r#"{ mode: "client",
                 connect: { retry: { period_init_ms: 0, period_max_ms: 4000, period_increase_factor: 2 } } }"#,
            ROUTER,
        );
        assert_eq!(zero.redial_ms, Some(NonZeroU64::MIN));
        assert_eq!(
            zero.persistence.connect_pace,
            PaceRule::of(RetryPolicy {
                period_init_ms: 0,
                period_max_ms: 4000,
                period_increase_factor: 2.0,
            })
        );
        let tail = stated(
            r#"{ mode: "client" }"#,
            &["tcp/127.0.0.1:7447#retry_period_init_ms=0"],
        );
        let plain = stated(r#"{ mode: "client" }"#, ROUTER);
        assert_eq!(
            (tail.redial_ms, tail.persistence.connect_pace),
            (plain.redial_ms, plain.persistence.connect_pace),
            "the tail is its link's"
        );
        let control = stated(
            r#"{ mode: "client",
                 connect: { retry: { period_init_ms: 250, period_max_ms: 4000, period_increase_factor: 2 } } }"#,
            ROUTER,
        );
        assert_eq!(
            control.redial_ms,
            NonZeroU64::new(250),
            "CONTROL: the wait stated"
        );
        assert_eq!(
            control.persistence.connect_pace,
            PaceRule::of(RetryPolicy {
                period_init_ms: 250,
                period_max_ms: 4000,
                period_increase_factor: 2.0,
            }),
            "CONTROL: grown by the schedule"
        );
    }

    /// What a document states of its links' buffers is the session's: when its queue makes the
    /// batches, how many each priority's queue holds, and the bytes a link's receive buffers take,
    /// where the build's links read into buffers of their own. A document that states none has
    /// upstream's lazy queue (the CONTROL). Turned red by a factory that leaves the queue the
    /// ABI's, or the receive size the default.
    #[test]
    fn the_documents_link_buffers_are_the_sessions() {
        use wz_session_core::link::QueueAllocation;
        use wz_session_core::qos::Priority;

        const BUFFER_SIZE: usize = 8_000;
        let data = usize::from(Priority::Data.wire_byte());
        let open = |link: &str| {
            let document = format!(r#"{{ mode: "client", transport: {{ link: {{ {link} }} }} }}"#);
            opened(&document, Some("client"), ROUTER).config
        };
        let none = open("");
        assert_eq!(
            none.tx_queue.allocation,
            QueueAllocation::Lazy,
            "CONTROL: a document that states none"
        );
        let tx = r#"tx: { queue: { size: { data: 6 }, allocation: { mode: "init" } } }"#;
        let stated = open(tx);
        assert_eq!(stated.tx_queue.allocation, QueueAllocation::Init);
        assert_eq!(stated.tx_queue.sizes.get(data), Some(&6));
        if !crate::arena::LINKS_SHARE_POOLS {
            assert_ne!(
                none.link_rx.buffer_size, BUFFER_SIZE,
                "CONTROL: a document that states none"
            );
            let stated = open(&format!("rx: {{ buffer_size: {BUFFER_SIZE} }}"));
            assert_eq!(stated.link_rx.buffer_size, BUFFER_SIZE);
        }
    }

    /// A document's links offer the QoS transport unless it turns it off, and the lean one when it
    /// asks for that instead; the factory carries each to the config, whose open refuses what the
    /// engine does not run. Turned red by a factory that leaves the mode out.
    #[test]
    fn the_documents_unicast_transport_is_the_sessions() {
        use wz_session_core::transport_mode::TransportMode;
        let mode = |document| {
            opened(document, Some("client"), ROUTER)
                .config
                .transport_mode
        };
        assert_eq!(
            mode(r#"{ mode: "client" }"#),
            Some(TransportMode::Qos),
            "upstream's default turns QoS on"
        );
        assert_eq!(
            mode(r#"{ mode: "client", transport: { unicast: { qos: { enabled: false } } } }"#),
            Some(TransportMode::Universal)
        );
        assert_eq!(
            mode(
                r#"{ mode: "client",
                     transport: { unicast: { qos: { enabled: false }, lowlatency: true } } }"#
            ),
            Some(TransportMode::LowLatency)
        );
    }

    /// A document that turns on `transport/unicast/compression/enabled` has each link of the
    /// session offer compression, and one that states nothing offers none, as upstream's default
    /// is off. Turned red by a factory that leaves the compression out.
    #[cfg(feature = "transport-compression")]
    #[test]
    fn the_documents_unicast_compression_is_the_sessions() {
        let compression = |document| opened(document, Some("client"), ROUTER).asks.compression;
        assert_eq!(compression(r#"{ mode: "client" }"#), None);
        assert_eq!(
            compression(
                r#"{ mode: "client", transport: { unicast: { compression: { enabled: true } } } }"#
            ),
            Some(crate::SessionCompression::Lz4)
        );
    }

    /// The region a document names the session by is the one its links announce, and a document that
    /// names none announces none. Turned red by a factory that leaves the plan's region out, which
    /// has a router that filters its subregions by name place the session in another one.
    #[cfg(feature = "region-name")]
    #[test]
    fn the_documents_region_is_the_sessions() {
        let region = |document| opened(document, Some("client"), ROUTER).config.region;
        assert_eq!(region(r#"{ mode: "client" }"#), None);
        assert_eq!(
            region(r#"{ mode: "client", region_name: "north" }"#)
                .as_ref()
                .map(|name| name.as_str()),
            Some("north")
        );
    }

    /// A build without `region-name` refuses a document that names the session's region, naming the
    /// feature, and opens one that names none. Turned red by a factory that drops the region.
    #[cfg(not(feature = "region-name"))]
    #[test]
    fn a_build_without_the_region_name_refuses_a_document_that_names_one() {
        let made = |document| {
            PlannedOpen::of(
                plan(document, Some("client"), ROUTER).expect("a document the reader reads"),
                choices(),
            )
        };
        assert!(made(r#"{ mode: "client" }"#).is_ok_and(|open| open.config.region.is_none()));
        assert_eq!(
            made(r#"{ mode: "client", region_name: "north" }"#).err(),
            Some(PlanNotOpened::NotInBuild(UnsupportedCapability {
                capability: "region_name",
                feature: "region-name",
            }))
        );
    }

    /// A document that states a user and a password has each link the session dials present them,
    /// and one that states nothing runs no authentication. Turned red by a factory that leaves the
    /// document's credential out.
    #[cfg(feature = "auth-usrpwd")]
    #[test]
    fn the_documents_usrpwd_credential_is_presented_by_the_sessions_links() {
        let usrpwd = |document| opened(document, Some("client"), ROUTER).asks.usrpwd;
        assert!(usrpwd(r#"{ mode: "client" }"#).is_none());
        let stated = usrpwd(
            r#"{ mode: "client",
                 transport: { auth: { usrpwd: { user: "alice", password: "secret" } } } }"#,
        )
        .expect("a stated credential is the session's authentication");
        assert!(stated.presents());
        assert!(!stated.asks(), "no dictionary was stated");
    }

    /// A build without `auth-usrpwd` refuses a document that states a user and a password, by
    /// the key, rather than dial without presenting them. Turned red by a build that carries the
    /// method in its statement of what it carries without carrying it.
    #[cfg(not(feature = "auth-usrpwd"))]
    #[test]
    fn a_build_without_usrpwd_refuses_a_document_that_states_a_credential() {
        assert_eq!(
            plan(
                r#"{ mode: "client",
                     transport: { auth: { usrpwd: { user: "alice", password: "secret" } } } }"#,
                Some("client"),
                ROUTER,
            )
            .err(),
            Some(OpenRefusal::Security)
        );
    }

    /// A document that names an RSA identity has the session's links present it and ask the
    /// peer's, admitting no peer key, as upstream reads none from its document; one that names
    /// none runs no public-key authentication. Turned red by a factory that leaves the document's
    /// identity out, or that admits every initiator.
    #[cfg(feature = "auth-pubkey")]
    #[test]
    fn the_documents_pubkey_identity_is_the_sessions() {
        use wz_auth::pubkey::generate_keypair;
        use wz_auth::pubkey::rsa::pkcs1::{EncodeRsaPrivateKey, EncodeRsaPublicKey, LineEnding};
        use wz_auth::pubkey::rsa::RsaPublicKey;

        let pubkey = |document: &str| opened(document, Some("client"), ROUTER).asks.pubkey;
        assert!(pubkey(r#"{ mode: "client" }"#).is_none());
        let private = generate_keypair(512).expect("a 512-bit test key");
        let public = RsaPublicKey::from(&private)
            .to_pkcs1_pem(LineEnding::LF)
            .expect("public PEM");
        let private = private
            .to_pkcs1_pem(LineEnding::LF)
            .expect("private PEM")
            .to_string();
        let stated = pubkey(&format!(
            "{{ mode: \"client\", transport: {{ auth: {{ pubkey: {{ public_key_pem: {public:?}, \
             private_key_pem: {private:?} }} }} }} }}"
        ))
        .expect("a stated identity is the session's authentication");
        assert!(!stated.lookup().is_disabled(), "the set gates");
        assert!(stated.lookup().is_empty(), "and admits no peer key");
    }

    /// A build without `auth-pubkey` refuses a document that names an RSA identity, by the key,
    /// rather than dial without presenting it. Turned red by a build that carries the method in its
    /// statement of what it carries without carrying it.
    #[cfg(not(feature = "auth-pubkey"))]
    #[test]
    fn a_build_without_pubkey_refuses_a_document_that_names_an_identity() {
        assert_eq!(
            plan(
                r#"{ mode: "client",
                     transport: { auth: { pubkey: { public_key_file: "/nonexistent/pub.pem",
                                                    private_key_file: "/nonexistent/pri.pem" } } } }"#,
                Some("client"),
                ROUTER,
            )
            .err(),
            Some(OpenRefusal::Security)
        );
    }

    /// A build without `transport-compression` refuses a document that turns compression on,
    /// naming the feature, and opens one that states nothing. Turned red by a factory that drops
    /// the document's compression.
    #[cfg(not(feature = "transport-compression"))]
    #[test]
    fn a_build_without_compression_refuses_a_document_that_asks_for_it() {
        let made = |document| {
            PlannedOpen::of(
                plan(document, Some("client"), ROUTER).expect("a document the reader reads"),
                choices(),
            )
        };
        assert!(made(r#"{ mode: "client" }"#).is_ok_and(|open| open.asks.compression.is_none()));
        assert_eq!(
            made(
                r#"{ mode: "client", transport: { unicast: { compression: { enabled: true } } } }"#
            )
            .err(),
            Some(PlanNotOpened::NotInBuild(UnsupportedCapability {
                capability: "compression",
                feature: "transport-compression",
            }))
        );
    }

    /// `transport/multicast/compression/enabled` on a peer that joins a group reaches the group's
    /// profile in a build with the lz4 wrap (`transport-compression`), and fails the open by its key
    /// in one without it: a group's members cannot settle the wrap by handshake, so a member that
    /// dropped the switch would be one the others cannot read. A peer that joins no group has
    /// nothing to compress and opens either way. Turned red by a build that states it carries the
    /// wrap and leaves it out of the group, or that opens a compressing group it cannot wrap.
    #[cfg(all(feature = "listen", feature = "group"))]
    #[test]
    fn a_compressing_group_is_carried_or_refused_by_the_build() {
        let stated = |endpoints: &str| {
            format!(
                r#"{{ mode: "peer", listen: {{ endpoints: [{endpoints}] }}, scouting: {{ multicast: {{ enabled: false }}, gossip: {{ enabled: false }} }}, transport: {{ multicast: {{ compression: {{ enabled: true }} }} }} }}"#
            )
        };
        let joining = plan(
            &stated(r#""udp/224.0.0.224:7446#iface=lo""#),
            Some("peer"),
            &[],
        );
        #[cfg(feature = "transport-compression")]
        {
            let plan = joining.expect("a compressing group plans");
            assert!(
                plan.groups[0].profile.compression,
                "the group compresses as the document states"
            );
            let open = PlannedOpen::of(plan, choices()).expect("a compressing group opens");
            assert_eq!(open.config.groups, 1, "the one group the document lists");
        }
        #[cfg(not(feature = "transport-compression"))]
        assert_eq!(
            joining.err(),
            Some(OpenRefusal::MulticastCompressionNotInBuild)
        );
        // No group is joined, so the key governs nothing.
        assert!(plan(&stated(""), Some("peer"), &[]).is_ok());
    }

    /// A build without `fragment-pacing` refuses a document that turns `datagram-fragment-pacing`
    /// on, naming the feature, and opens one that leaves it off, as upstream's. Turned red by a
    /// factory that opens a session whose fragments would leave back to back under a policy that
    /// asked for a gap after each burst.
    #[cfg(not(feature = "fragment-pacing"))]
    #[test]
    fn a_build_without_fragment_pacing_refuses_the_policy_on() {
        let made = |pacing: &str| {
            PlannedOpen::of(
                plan(
                    &format!(
                        r#"{{ mode: "client", zext: {{ policies: {{ "datagram-fragment-pacing": "{pacing}" }} }} }}"#
                    ),
                    Some("client"),
                    ROUTER,
                )
                .expect("a document the reader reads"),
                choices(),
            )
        };
        assert!(made("off").is_ok());
        assert_eq!(
            made("on").err(),
            Some(PlanNotOpened::NotInBuild(UnsupportedCapability {
                capability: "datagram-fragment-pacing",
                feature: "fragment-pacing",
            }))
        );
    }

    /// A build with `fragment-pacing` opens a document that turns `datagram-fragment-pacing` on,
    /// the policy carried into the session's. Turned red by a factory that refuses the policy in a
    /// build that paces.
    #[cfg(feature = "fragment-pacing")]
    #[test]
    fn the_fragment_pacing_policy_on_reaches_the_open() {
        let plan = plan(
            r#"{ mode: "client", zext: { policies: { "datagram-fragment-pacing": "on" } } }"#,
            Some("client"),
            ROUTER,
        )
        .expect("a document the reader reads");
        assert!(plan.session_policy.datagram_fragment_pacing());
        assert!(PlannedOpen::of(plan, choices()).is_ok());
    }

    /// A build without `admin-space` refuses a document that enables the admin space, naming the
    /// feature, and opens one that leaves it off. Turned red by a factory that drops the statement.
    #[cfg(not(feature = "admin-space"))]
    #[test]
    fn a_build_without_the_admin_space_refuses_a_document_that_enables_it() {
        let made = |document| {
            PlannedOpen::of(
                plan(document, Some("client"), ROUTER).expect("a document the reader reads"),
                choices(),
            )
        };
        assert!(
            made(r#"{ mode: "client", adminspace: { enabled: false } }"#)
                .is_ok_and(|open| open.admin_space.is_none())
        );
        assert_eq!(
            made(r#"{ mode: "client", adminspace: { enabled: true } }"#).err(),
            Some(PlanNotOpened::NotInBuild(UnsupportedCapability {
                capability: "admin space",
                feature: "admin-space",
            }))
        );
    }

    /// A build with `admin-space` carries the admin space a document enables into the open, with
    /// its permissions, and none for a document that leaves it off. Turned red by a factory that
    /// drops the statement.
    #[cfg(feature = "admin-space")]
    #[test]
    fn the_admin_space_a_document_enables_reaches_the_open() {
        let space = opened(
            r#"{ mode: "client", adminspace: { enabled: true, permissions: { read: false } } }"#,
            Some("client"),
            ROUTER,
        )
        .admin_space
        .expect("the document enables it");
        assert!(!space.read);
        assert!(!space.write);
        assert!(opened(r#"{ mode: "client" }"#, Some("client"), ROUTER)
            .admin_space
            .is_none());
    }

    /// A build with `transport-stats` carries a document's `stats/filters` into the open, in the
    /// document's order, for each link to count its payloads under, and keeps the registry of the
    /// session's transports where the document enables the admin space that reads it. The CONTROL
    /// is a document that asks for neither, which keeps nothing. Turned red by a factory that
    /// drops the filters, keeps a registry no admin space reads, or reports the key ignored.
    #[cfg(feature = "transport-stats")]
    #[test]
    fn the_documents_stats_filters_are_the_sessions() {
        const FILTERED: &str =
            r#"{ mode: "client", stats: { filters: [{ key: "home/**" }, { key: "garden/*" }] } }"#;
        let stats = |document| opened(document, Some("client"), ROUTER).config.stats;
        assert!(stats(r#"{ mode: "client" }"#).is_none(), "CONTROL");
        let filtered = stats(FILTERED).expect("the document states filters");
        assert_eq!(filtered.filters.keys(), ["home/**", "garden/*"]);
        assert!(!filtered.registry, "no admin space reads a registry");
        let read = plan(FILTERED, Some("client"), ROUTER).expect("a document this engine reads");
        assert!(
            !read.ignored.iter().any(|key| key == "stats/filters"),
            "{:?}",
            read.ignored
        );
        #[cfg(feature = "admin-space")]
        {
            let kept = stats(r#"{ mode: "client", adminspace: { enabled: true } }"#)
                .expect("the admin space reads the registry");
            assert!(kept.registry);
            assert!(kept.filters.is_empty());
        }
    }

    /// A build without `transport-stats` counts under no filter: a document that states some
    /// opens with none and reports the key among those its engine ignores, or is refused by the key
    /// where the reader was built without the counts too. Turned red by `CoopBuild::CARRIES`
    /// stating the filters without the counts.
    #[cfg(not(feature = "transport-stats"))]
    #[test]
    fn a_build_without_the_counts_holds_no_filter() {
        const { assert!(!CoopBuild::CARRIES.stats_filters) };
        match plan(
            r#"{ mode: "client", stats: { filters: [{ key: "home/**" }] } }"#,
            Some("client"),
            ROUTER,
        ) {
            Ok(read) => {
                assert!(
                    read.ignored.iter().any(|key| key == "stats/filters"),
                    "{:?}",
                    read.ignored
                );
                let open = PlannedOpen::of(read, choices()).expect("a plan this engine opens");
                assert!(open.config.stats.is_none());
            }
            Err(refusal) => assert_eq!(refusal, OpenRefusal::StatsNotInBuild),
        }
    }

    /// A document that states more than one link to a peer has the session run the multilink
    /// extension with that count, and one that states one or nothing has it hold one link, as
    /// upstream's default does. Turned red by a factory that leaves the count out.
    #[cfg(feature = "transport-multilink")]
    #[test]
    fn the_documents_links_to_one_peer_are_the_sessions() {
        let max_links = |document| {
            opened(document, Some("client"), ROUTER)
                .asks
                .max_links
                .map(crate::SessionMaxLinks::get)
        };
        assert_eq!(max_links(r#"{ mode: "client" }"#), None);
        assert_eq!(
            max_links(r#"{ mode: "client", transport: { unicast: { max_links: 1 } } }"#),
            None
        );
        assert_eq!(
            max_links(r#"{ mode: "client", transport: { unicast: { max_links: 4 } } }"#),
            Some(4)
        );
    }

    /// A document that states more links to one peer than a face of the build holds is refused by
    /// the key, and one that states the bound opens with it (CONTROL). Turned red by a factory that
    /// holds a count past `FACE_LINKS`, which a face's snapshot would then leave links out of.
    #[cfg(feature = "transport-multilink")]
    #[test]
    fn a_document_past_the_links_a_face_holds_is_refused() {
        let bound = wz_session_core::face::FACE_LINKS;
        let made = |count: usize| {
            PlannedOpen::of(
                plan(
                    &format!(r#"{{ mode: "client", transport: {{ unicast: {{ max_links: {count} }} }} }}"#),
                    Some("client"),
                    ROUTER,
                )
                .expect("a document the reader reads"),
                choices(),
            )
            .map(|open| open.asks.max_links.map(crate::SessionMaxLinks::get))
        };
        assert_eq!(
            made(bound),
            Ok(crate::SessionMaxLinks::new(bound).map(crate::SessionMaxLinks::get))
        );
        assert_eq!(
            made(bound + 1),
            Err(PlanNotOpened::Refused(OpenRefusal::LinksPastBuild))
        );
    }

    /// A build without `transport-multilink` refuses a document that states more than one link to
    /// a peer, naming the feature, and opens one that states one. Turned red by a factory that
    /// drops the count.
    #[cfg(not(feature = "transport-multilink"))]
    #[test]
    fn a_build_without_multilink_refuses_a_document_that_asks_for_more_links() {
        let made = |document| {
            PlannedOpen::of(
                plan(document, Some("client"), ROUTER).expect("a document the reader reads"),
                choices(),
            )
        };
        assert!(
            made(r#"{ mode: "client", transport: { unicast: { max_links: 1 } } }"#)
                .is_ok_and(|open| open.asks.max_links.is_none())
        );
        assert_eq!(
            made(r#"{ mode: "client", transport: { unicast: { max_links: 2 } } }"#).err(),
            Some(PlanNotOpened::NotInBuild(UnsupportedCapability {
                capability: "multilink",
                feature: "transport-multilink",
            }))
        );
    }

    /// A document that states nothing of shared memory, or turns it on, has each link of the
    /// session offer it, as upstream's default is on, and one that turns it off offers none.
    /// Turned red by a factory that leaves the key out.
    #[cfg(feature = "transport-shm")]
    #[test]
    fn the_documents_shared_memory_is_the_sessions() {
        let offers = |document| {
            opened(document, Some("client"), ROUTER)
                .config
                .shared_memory
                .is_some()
        };
        assert!(offers(r#"{ mode: "client" }"#), "upstream's default is on");
        assert!(offers(
            r#"{ mode: "client", transport: { shared_memory: { enabled: true } } }"#
        ));
        assert!(!offers(
            r#"{ mode: "client", transport: { shared_memory: { enabled: false } } }"#
        ));
    }

    /// A build without `transport-shm` opens a document that turns shared memory on, with none, as
    /// upstream's built without it reads the key and does nothing with it. Turned red by a factory
    /// that refuses the key, or a build that states it carries shared memory without carrying it.
    #[cfg(not(feature = "transport-shm"))]
    #[test]
    fn a_build_without_shared_memory_opens_a_document_that_asks_for_it_without_it() {
        let open = opened(
            r#"{ mode: "client", transport: { shared_memory: { enabled: true } } }"#,
            Some("client"),
            ROUTER,
        );
        assert!(open.config.shared_memory.is_none());
        const { assert!(!CoopBuild::CARRIES.shared_memory) };
    }

    /// A build with `stream-socket-buffers` acts on a document's socket buffers of each stream kind:
    /// the plan carries them for the ABI to make its dials of and lists none among the ignored; a
    /// build without it carries none and lists the keys it was given, and a document that states
    /// none is the CONTROL of either. Turned red by `CoopBuild::CARRIES` stating the buffers apart
    /// from the feature.
    #[test]
    fn the_documents_stream_buffers_are_acted_on_where_the_build_sizes_streams() {
        use wz_open_plan::zenoh_config::LinkSocketBuffers;

        const KEY: &str = "transport/link/tcp/so_rcvbuf";
        let unstated = plan(r#"{ mode: "client" }"#, Some("client"), ROUTER).expect("a plan");
        assert_eq!(
            unstated.link_socket_buffers,
            LinkSocketBuffers::default(),
            "CONTROL"
        );
        assert!(!unstated.ignored.iter().any(|key| *key == KEY), "CONTROL");
        let stated = plan(
            r#"{ mode: "client", transport: { link: { tcp: { so_rcvbuf: 4096 } } } }"#,
            Some("client"),
            ROUTER,
        )
        .expect("a plan");
        let sizes = cfg!(feature = "stream-socket-buffers");
        assert_eq!(CoopBuild::CARRIES.link_socket_buffers, sizes);
        assert_eq!(
            stated.link_socket_buffers.tcp_so_rcvbuf,
            sizes.then_some(4096)
        );
        assert_eq!(
            stated.ignored.iter().any(|key| *key == KEY),
            !sizes,
            "{:?}",
            stated.ignored
        );
    }

    #[test]
    fn the_handshake_bounds_are_the_documents() {
        let open = opened(
            r#"{ mode: "client",
                 transport: { unicast: { open_timeout: 3000, accept_timeout: 4000, accept_pending: 1 } } }"#,
            Some("client"),
            ROUTER,
        );
        let config = &open.config;
        assert_eq!(config.open_timeout_ms, 3000);
        assert_eq!(config.timeouts.accepting_inactivity_ms, 4000);
        assert_eq!(config.accept_pending, 1);
        let stated = |pending: usize| {
            plan(
                &format!(
                    r#"{{ mode: "client", transport: {{ unicast: {{ accept_pending: {pending} }} }} }}"#
                ),
                Some("client"),
                ROUTER,
            )
            .expect("a document this engine reads")
        };
        assert_eq!(
            super::accept_pending_of(&stated(1)).ok(),
            Some(1),
            "the one reading the config holds"
        );
        let many = stated(60_000);
        let admitted = crate::arena::admitted_handshakes(&many.session_limits).ok();
        assert!(admitted.is_some_and(|admitted| admitted < 60_000));
        assert_eq!(
            super::accept_pending_of(&many).ok(),
            admitted,
            "held to what the session's places admit"
        );
    }

    #[test]
    fn a_namespace_the_document_states_is_the_sessions() {
        let read = plan(
            r#"{ mode: "client", namespace: "ns/a" }"#,
            Some("client"),
            ROUTER,
        );
        #[cfg(feature = "routing-namespace")]
        {
            let open = PlannedOpen::of(read.expect("a namespace this build carries"), choices())
                .expect("a plan this engine opens");
            assert_eq!(
                open.asks.namespace.as_ref().map(|ns| ns.as_str()),
                Some("ns/a")
            );
        }
        #[cfg(not(feature = "routing-namespace"))]
        assert_eq!(read.err(), Some(OpenRefusal::Namespace));
    }

    #[test]
    fn a_document_with_no_namespace_opens_under_none() {
        let open = opened(r#"{ mode: "client" }"#, Some("client"), ROUTER);
        assert!(open.asks.namespace.is_none());
    }

    #[cfg(feature = "listen")]
    #[test]
    fn a_peers_endpoints_are_each_a_peer_of_its_own() {
        let admitted = admitted_faces(&wz_session_core::limits::SessionLimits::defaults())
            .expect("the build's limits");
        let dialling = opened(
            r#"{ mode: "peer", listen: { endpoints: [] }, scouting: { multicast: { enabled: false }, gossip: { enabled: false } } }"#,
            Some("peer"),
            &[
                "tcp/127.0.0.1:7447",
                "tcp/127.0.0.1:7448",
                "tcp/127.0.0.1:7449",
            ],
        );
        assert_eq!(dialling.config.whatami, WhatAmI::Peer);
        assert_eq!(dialling.asks.dial_set, DialSet::Every);
        assert_eq!(dialling.config.max_faces, 2.min(admitted));

        let (listening, _, listen) = opened_with_texts(
            r#"{ mode: "peer", listen: { endpoints: ["tcp/127.0.0.1:0"] } }"#,
            Some("peer"),
            ROUTER,
        );
        assert_eq!(listen, ["tcp/127.0.0.1:0"]);
        assert_eq!(listening.config.listen.count, 1);
        assert_eq!(
            listening.config.max_faces,
            admitted.saturating_sub(1),
            "the dialled peer is one of the faces the limits admit"
        );
    }

    /// A peer that listens on nothing and connects to the nodes its scouting finds holds every
    /// face its limits admit, less its dial's, for the nodes it will find; one whose autoconnect
    /// names nobody and that does not gossip, and a client, which only looks for its first node,
    /// hold none. Turned red by a peer that autoconnects with no face to open.
    #[cfg(feature = "scout-autoconnect")]
    #[test]
    fn a_peer_that_connects_to_what_it_finds_holds_the_faces_for_them() {
        let admitted = admitted_faces(&wz_session_core::limits::SessionLimits::defaults())
            .expect("the build's limits");
        let finding = opened(
            r#"{ mode: "peer", listen: { endpoints: [] } }"#,
            Some("peer"),
            ROUTER,
        );
        assert_eq!(finding.config.max_faces, admitted.saturating_sub(1));
        let nobody = opened(
            r#"{ mode: "peer", listen: { endpoints: [] }, scouting: { multicast: { autoconnect: { peer: [] } }, gossip: { enabled: false } } }"#,
            Some("peer"),
            ROUTER,
        );
        assert_eq!(nobody.config.max_faces, 0);
        let client = opened(r#"{ mode: "client" }"#, Some("client"), ROUTER);
        assert_eq!(client.config.max_faces, 0);
    }

    /// A peer that listens on nothing and gossips holds every face its limits admit, less its
    /// dial's, for the nodes it is told of. Turned red by a gossiping peer with no face to dial
    /// a node it is told of on.
    #[cfg(feature = "gossip")]
    #[test]
    fn a_peer_that_gossips_holds_the_faces_for_the_nodes_it_is_told_of() {
        let admitted = admitted_faces(&wz_session_core::limits::SessionLimits::defaults())
            .expect("the build's limits");
        let told = opened(
            r#"{ mode: "peer", listen: { endpoints: [] }, scouting: { multicast: { enabled: false } } }"#,
            Some("peer"),
            ROUTER,
        );
        assert!(told.config.gossip.is_some());
        assert_eq!(told.config.max_faces, admitted.saturating_sub(1));
    }

    /// A peer's open waits for its start conditions for the document's `scouting/delay`,
    /// upstream's 500 ms where it states none, and for none where its
    /// `open/return_conditions/connect_scouted` is off; the declarations of the peers it reaches
    /// are among them unless its `declares` is off. The nodes its gossip names are waited for in
    /// that window and in no other. Turned red by a window that does not take the plan's delay or
    /// key, or a gossip ask that waits beside it.
    #[cfg(feature = "gossip")]
    #[test]
    fn a_peers_open_waits_for_its_start_conditions_in_one_window() {
        let ms = |ms| Some(core::time::Duration::from_millis(ms));
        for (keys, waits) in [
            (
                "scouting: { multicast: { enabled: false } }",
                (ms(500), true),
            ),
            (
                "scouting: { multicast: { enabled: false }, delay: 1500 }",
                (ms(1500), true),
            ),
            (
                "open: { return_conditions: { connect_scouted: false } }",
                (None, true),
            ),
            (
                "open: { return_conditions: { declares: false } }",
                (ms(500), false),
            ),
        ] {
            let document = format!(r#"{{ mode: "peer", listen: {{ endpoints: [] }}, {keys} }}"#);
            let plan = plan(&document, Some("peer"), ROUTER).expect("a document this engine reads");
            let window = crate::start_window::StartWindow::of(&plan);
            assert_eq!(window.waits(), waits, "{keys}");
            let open = PlannedOpen::of(plan, choices()).expect("a plan this engine opens");
            assert_eq!(
                open.config.gossip.map(|ask| ask.start_window_ms),
                Some(0),
                "{keys}: its dials wait for no node the gossip names"
            );
        }
    }

    /// A peer's document has its session answer Scouts on its scouting group, as upstream's node
    /// answers by default, with the group, the interface and the hop limit its
    /// `scouting/multicast` keys state; a document whose `listen` key says not, or that turns
    /// multicast scouting off, answers none. Turned red by a factory that leaves the group out or
    /// reads past the key.
    #[cfg(feature = "scout-answer")]
    #[test]
    fn a_documents_scout_answer_follows_its_listen_key() {
        let answer = |scouting: &str| {
            opened(
                &format!(
                    r#"{{ mode: "peer", listen: {{ endpoints: ["tcp/127.0.0.1:0"] }}, {scouting} }}"#
                ),
                Some("peer"),
                ROUTER,
            )
            .asks
            .scout_answer
        };
        assert_eq!(
            answer(r#"scouting: {}"#),
            Some(crate::ScoutAnswerAsk {
                group: core::net::IpAddr::from([224, 0, 0, 224]),
                port: 7446,
                interface: None,
                ttl: None,
            })
        );
        assert_eq!(
            answer(
                r#"scouting: { multicast: { address: "239.255.0.7:7999", interface: "127.0.0.1", ttl: 3 } }"#
            ),
            Some(crate::ScoutAnswerAsk {
                group: core::net::IpAddr::from([239, 255, 0, 7]),
                port: 7999,
                interface: Some(String::from("127.0.0.1")),
                ttl: Some(3),
            })
        );
        assert_eq!(
            answer(r#"scouting: { multicast: { listen: false } }"#),
            None
        );
        assert_eq!(
            answer(r#"scouting: { multicast: { enabled: false } }"#),
            None
        );
    }

    /// A build without `scout-answer` reads a document that leaves `scouting/multicast/listen`
    /// on, as every default one does, and answers no Scout: the open is not refused for it.
    /// Turned red by a factory that refuses the key in such a build.
    #[cfg(all(feature = "listen", not(feature = "scout-answer")))]
    #[test]
    fn a_build_without_scout_answer_opens_a_peer_that_would_be_found() {
        let open = opened(
            r#"{ mode: "peer", listen: { endpoints: ["tcp/127.0.0.1:0"] }, scouting: { multicast: { listen: true } } }"#,
            Some("peer"),
            ROUTER,
        );
        assert!(open.asks.scout_answer.is_none());
    }

    #[cfg(not(feature = "listen"))]
    #[test]
    fn a_peer_is_refused_by_a_build_that_does_not_listen() {
        assert_eq!(
            plan(r#"{ mode: "peer" }"#, Some("peer"), ROUTER).err(),
            Some(OpenRefusal::RoleNotInBuild)
        );
    }

    #[cfg(not(feature = "timestamping"))]
    #[test]
    fn what_the_engine_does_not_carry_is_refused_by_its_key() {
        assert_eq!(
            plan(
                r#"{ mode: "client", timestamping: { enabled: { client: true } } }"#,
                Some("client"),
                ROUTER,
            )
            .err(),
            Some(OpenRefusal::TimestampingNotInBuild)
        );
    }

    /// The access control a document enables is the session's, its default and its rules as the
    /// document states them, and one it disables or leaves out is none. Turned red by a factory
    /// that leaves the document's policy out of the config.
    #[cfg(feature = "interceptors")]
    #[test]
    fn the_documents_access_control_is_the_sessions() {
        use wz_router_core::interceptor::Permission;

        let access_control = |document| {
            opened(document, Some("client"), ROUTER)
                .config
                .traffic_policy
                .and_then(|policy| policy.acl)
        };
        assert!(access_control(r#"{ mode: "client" }"#).is_none());
        assert!(access_control(
            r#"{ mode: "client",
                 access_control: { enabled: false, default_permission: "deny" } }"#
        )
        .is_none());
        let stated = access_control(
            r#"{ mode: "client",
                 access_control: { enabled: true, default_permission: "deny",
                   rules: [ { id: "r1", key_exprs: ["lab/**"], messages: ["put"],
                              flows: ["egress"], permission: "allow" } ],
                   subjects: [ { id: "s1", zids: ["1a2b"] } ],
                   policies: [ { rules: ["r1"], subjects: ["s1"] } ] } }"#,
        )
        .expect("an enabled access control is the session's");
        assert_eq!(stated.default_permission(), Permission::Deny);
        assert!(!stated.rules().is_empty(), "the document's rule");
    }

    /// Why `document` opens no session of this build: by the reader where the graph built it
    /// without a kind the document states, and by this factory where it reads it.
    #[cfg(all(
        feature = "interceptors",
        not(all(
            feature = "access-downsampling",
            feature = "access-quota",
            feature = "access-qos-overwrite"
        ))
    ))]
    fn refusal_of(document: &str) -> OpenRefusal {
        match plan(document, Some("client"), ROUTER) {
            Err(refusal) => refusal,
            Ok(plan) => match PlannedOpen::of(plan, choices()) {
                Err(PlanNotOpened::Refused(refusal)) => refusal,
                Err(other) => panic!("refused otherwise: {other:?}"),
                Ok(_) => panic!("opened a policy it does not run: {document}"),
            },
        }
    }

    /// A build without `access-qos-overwrite` refuses a document that states a QoS overwrite, as
    /// security, beside an access control or alone, and opens nothing. Turned red, in a graph whose
    /// reader reads the kind, by a factory that keeps the kinds it runs and drops the rest
    /// (`traffic_policy_of`).
    #[cfg(all(feature = "interceptors", not(feature = "access-qos-overwrite")))]
    #[test]
    fn a_build_without_the_qos_overwrite_refuses_a_document_that_states_one() {
        for document in [
            r#"{ mode: "client",
                 qos: { network: [ { messages: ["put"], overwrite: { express: true } } ] } }"#,
            r#"{ mode: "client",
                 access_control: { enabled: true, default_permission: "deny" },
                 qos: { network: [ { messages: ["put"], overwrite: { express: true } } ] } }"#,
        ] {
            assert_eq!(refusal_of(document), OpenRefusal::Security, "{document}");
        }
    }

    /// The rate and size limits a document states are the session's, beside its access control
    /// or alone, and a document that states none leaves the session no policy. Turned red by a
    /// factory that keeps the access control alone (`traffic_policy_of`).
    #[cfg(all(feature = "access-downsampling", feature = "access-quota"))]
    #[test]
    fn the_documents_rate_and_size_limits_are_the_sessions() {
        let policy = |document| {
            opened(document, Some("client"), ROUTER)
                .config
                .traffic_policy
        };
        assert!(policy(r#"{ mode: "client" }"#).is_none());
        let stated = policy(
            r#"{ mode: "client",
                 downsampling: [ { messages: ["put"],
                                   rules: [ { key_expr: "a/**", freq: 1.0 } ] } ],
                 low_pass_filter: [ { messages: ["put"], key_exprs: ["b/**"],
                                      size_limit: 64 } ] }"#,
        )
        .expect("the limits are the session's");
        assert!(stated.acl.is_none(), "no access control was stated");
        assert_eq!(stated.downsampling.len(), 1);
        assert_eq!(stated.downsampling[0].key_exprs, ["a/**"]);
        assert_eq!(stated.low_pass.len(), 1);
        assert_eq!(stated.low_pass[0].max_payload_size, 64);
        let beside = policy(
            r#"{ mode: "client",
                 access_control: { enabled: true, default_permission: "allow" },
                 downsampling: [ { messages: ["put"],
                                   rules: [ { key_expr: "a/**", freq: 1.0 } ] } ] }"#,
        )
        .expect("the policy is the session's");
        assert!(beside.acl.is_some());
        assert_eq!(beside.downsampling.len(), 1);
    }

    /// The QoS overwrite a document states is the session's, each item a rule. Turned red by a
    /// factory that leaves the overwrite out (`traffic_policy_of`).
    #[cfg(feature = "access-qos-overwrite")]
    #[test]
    fn the_documents_qos_overwrite_is_the_sessions() {
        let stated = opened(
            r#"{ mode: "client",
                 qos: { network: [ { messages: ["put"], key_exprs: ["a/**"],
                                     overwrite: { priority: "real_time", express: true } } ] } }"#,
            Some("client"),
            ROUTER,
        )
        .config
        .traffic_policy
        .expect("the overwrite is the session's");
        assert_eq!(stated.qos_overwrite.len(), 1);
        assert_eq!(stated.qos_overwrite[0].key_exprs, ["a/**"]);
        assert_eq!(stated.qos_overwrite[0].overwrite.express, Some(true));
    }

    /// A build without `access-downsampling` refuses a document that states a rate limit, as
    /// security, rather than open a session that limits nothing. Turned red by a factory that
    /// drops the kind it does not run.
    #[cfg(all(feature = "interceptors", not(feature = "access-downsampling")))]
    #[test]
    fn a_build_without_the_rate_limits_refuses_a_document_that_states_one() {
        assert_eq!(
            refusal_of(
                r#"{ mode: "client",
                     downsampling: [ { messages: ["put"],
                                       rules: [ { key_expr: "a/**", freq: 1.0 } ] } ] }"#
            ),
            OpenRefusal::Security
        );
    }

    /// A build without `access-quota` refuses a document that states a size limit, as security.
    /// Turned red by a factory that drops the kind it does not run.
    #[cfg(all(feature = "interceptors", not(feature = "access-quota")))]
    #[test]
    fn a_build_without_the_size_limits_refuses_a_document_that_states_one() {
        assert_eq!(
            refusal_of(
                r#"{ mode: "client",
                     low_pass_filter: [ { messages: ["put"], key_exprs: ["b/**"],
                                          size_limit: 64 } ] }"#
            ),
            OpenRefusal::Security
        );
    }

    /// A build without `interceptors` refuses a document that enables access control, by the
    /// key, rather than open a session that enforces nothing. Turned red by a build that states
    /// the interceptors in what it carries without carrying them.
    #[cfg(not(feature = "interceptors"))]
    #[test]
    fn a_build_without_the_interceptors_refuses_a_document_that_enables_access_control() {
        assert_eq!(
            plan(
                r#"{ mode: "client",
                     access_control: { enabled: true, default_permission: "deny" } }"#,
                Some("client"),
                ROUTER,
            )
            .err(),
            Some(OpenRefusal::Security)
        );
    }

    /// A build without `interceptors` refuses a document that states a size limit, with the code
    /// it refuses an access control with. Turned red by a build that states the size limits in
    /// what it carries without carrying them.
    #[cfg(not(feature = "interceptors"))]
    #[test]
    fn a_build_without_the_interceptors_refuses_a_document_that_states_a_size_limit() {
        assert_eq!(
            plan(
                r#"{ mode: "client",
                     low_pass_filter: [ { messages: ["put"], key_exprs: ["a/**"],
                                          size_limit: 4 } ] }"#,
                Some("client"),
                ROUTER,
            )
            .err(),
            Some(OpenRefusal::Security)
        );
    }

    /// A document's `timestamping` becomes the config's clock ask: the roles it enables, the
    /// runtime limits the plan resolved, and no bound of its own, so `UHLC_MAX_DELTA_MS` moves the
    /// bound as it moves zenoh's runtime's. A document that states none asks for zenoh's default
    /// map, a router's alone. Turned red by an ask that drops the document's roles.
    #[cfg(feature = "timestamping")]
    #[test]
    fn a_documents_timestamping_is_the_clock_ask() {
        use wz_session_core::WhatAmI;
        let ask = opened(
            r#"{ mode: "client", timestamping: { enabled: { client: true } } }"#,
            Some("client"),
            ROUTER,
        )
        .asks
        .node_clock
        .expect("the ask the document makes");
        assert!(
            ask.enabled.get(WhatAmI::Client),
            "the role the document enables"
        );
        assert_eq!(
            ask.limits,
            wz_node_time::node_clock::NodeClockLimits::BUILD,
            "a document that states no limit"
        );
        assert_eq!(ask.max_delta_ms, None);

        let unstated = opened(r#"{ mode: "client" }"#, Some("client"), ROUTER)
            .asks
            .node_clock
            .expect("the ask of zenoh's default map");
        assert!(!unstated.enabled.get(WhatAmI::Client));
        assert!(unstated.enabled.get(WhatAmI::Router));
    }

    /// A document's `timestamping/drop_future_timestamp` is the clock ask's, and a router's node
    /// ask's, whose clock the router stamps the Puts it relays with; a document that states none
    /// asks for upstream's default, which stamps such a Put again (the CONTROL). Turned red by an
    /// ask that leaves the key out.
    #[cfg(feature = "timestamping")]
    #[test]
    fn a_documents_future_timestamp_drop_is_the_clock_ask() {
        let drops = |document: &str| {
            opened(document, Some("client"), ROUTER)
                .asks
                .node_clock
                .expect("the ask the document makes")
                .drop_future_timestamp
        };
        assert!(!drops(r#"{ mode: "client" }"#), "CONTROL");
        assert!(drops(
            r#"{ mode: "client", timestamping: { drop_future_timestamp: true } }"#
        ));
        #[cfg(feature = "router")]
        {
            let node = |extra: &str| {
                opened(&alone("router", extra), Some("router"), &[])
                    .config
                    .node
                    .expect("a router is a node")
                    .drop_future_timestamp
            };
            assert!(!node(""), "CONTROL");
            assert!(node("timestamping: { drop_future_timestamp: true }"));
        }
    }
}
