// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a configuration document means for an open, as a value: the [`OpenPlan`].
//!
//! Opening a session from a zenoh configuration is three separate things:
//!
//! 1. **Reading** the document: which role the node takes, which endpoints it dials and binds,
//!    how long and how often it tries, what its links offer at the handshake, which identity and
//!    which security it holds. This is a function of the document and of what the engine that
//!    opens it carries ([`EngineCarries`]).
//! 2. **Refusing** the documents the open cannot carry out, each refusal naming the key that
//!    caused it ([`OpenRefusal::key`]).
//! 3. **Running** the open: sockets, threads, clocks.
//!
//! This module is the first two, one reading for every engine (docs/design/tokio-engine-exit.md,
//! step T1a). [`OpenPlan::resolve`] performs no network, thread or clock work; the only I/O it
//! does is reading the credential and certificate files the document names, which is where an
//! unreadable one is refused. Its result is a plain value that can be compared and described
//! ([`OpenPlan::describe`]), so the reading is testable without a socket and the same for every
//! client of an engine: the C ABI maps a refusal to `z_result_t`, a Rust API maps it to its own
//! error, and neither re-reads a key.
//!
//! The third part is the engine's. It joins the plan with the decisions that belong to an ABI and
//! not to the document (the transmit model, whether a read task runs, who runs the callbacks of a
//! local delivery, how faces are driven, the shared-memory reader), so the plan itself is the
//! same for every ABI.
//!
//! What an engine carries is a constant of its build ([`EngineBuild::CARRIES`]), and the reading
//! takes the engine as a type: the refusal of a capability it does not carry and the reading of
//! one it does are each compiled into the engine they belong to and folded out of the other. The
//! features of this crate are the union of those of every engine built beside it, so they cannot
//! say what one engine carries.
//!
//! The refusals are produced in a fixed order, which is the order the C ABI has always answered
//! in: a document that would be refused for two reasons reports the earlier. The order is held by
//! the characterization table in `wz-capi-c` (`tests/open_refusals.rs`).

use wz_capi_port::group::{GroupDeclarations, GroupJoin, GroupProfile};
use wz_codecs::whatami::WhatAmIMatcher;
use wz_node_time::node_clock::TimestampingEnabled;
use wz_platform::secret_bytes::{SecretBytes, WipedBytes};
use wz_platform::tls_material::{CapiTlsConfig, TlsRole};
use wz_router_core::gossip::SCOUTING_DELAY_MS;
use wz_session_core::ext_member;
use wz_session_core::json5::Json5Value;
use wz_session_core::keyexpr_prefix::OwnedNonWildKeyExpr;
use wz_session_core::limits::{RuntimeLimits, SessionLimits};
use wz_session_core::locator::{LinkTlsMaterial, LocatorParseError, PemSource};
use wz_session_core::policy::{Original, SessionPolicy, SnResolution};
use wz_session_core::policy_document::Resolved;
use wz_session_core::process_limits::ProcessStatement;
use wz_session_core::region_partition::SouthPartition;
use wz_session_core::reliability::Reliability;
use wz_session_core::retry_period::RetryPolicy;
use wz_session_core::session_init_params::{KeepAliveConf, LinkRxConf, TxQueueConf};
use wz_session_core::transport_mode::{SessionOffer, TransportMode};
use wz_session_core::WhatAmI;
use wz_tls_pem::read_pem_file;

use crate::accept_bounds::AcceptBounds;
use crate::auth_statement::AuthStatement;
use crate::configured_zid::ConfiguredZid;
use crate::declaration_aggregation::DeclarationAggregation;
use crate::gossip_policy::GossipPolicy;
use crate::node_defaults::{DEFAULT_BATCH_SIZE, DEFAULT_LEASE_MS, INTERESTS_TIMEOUT_MS};
use crate::node_role::NodeRole;
use crate::policy_statement::PolicyStatement;
use crate::scouting_plan::ScoutingPlan;
use crate::secret_text::{shown_document, SecretEndpoints};
use crate::session_defaults::{
    PromotedMessages, PublicationDefaults, PublicationQos, SessionDefaults, ShmInit, ShmPromotion,
};
use crate::startup_phase::{DialPhase, ListenPhase, PhasePolicy};
use crate::zenoh_config::{
    admit_connect_list, config_key_disposition, config_key_in_build, default_listen_endpoint,
    honoured_config_keys_in_build, honours_config_key, ConfigIngestError, ConfigKeyDisposition,
    LinkSocketBuffers, ShmInitMode, TransportWeight, ZenohConfigIngest, ZenohNodeConfig,
    HONOURED_CONFIG_KEYS, HONOURED_KEY_PROBES, UNHONOURED_READER_GAP,
    UNHONOURED_UPSTREAM_CONFIG_KEYS, UPSTREAM_INERT_CONFIG_KEYS, WZ_EXTENSION_CONFIG_KEYS,
};

/// What the engine that opens a plan carries of the capabilities a document can ask for. A
/// document that asks for one the engine does not carry is refused by the key that asks
/// ([`OpenRefusal`]), or, where upstream's own build without it does nothing with the key, read
/// as that build reads it.
///
/// Each engine states its own from its own features ([`EngineBuild`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EngineCarries {
    /// The peer and router roles. Without them the engine is a client's: a document that names no
    /// mode dials as a client ([`dial_role`]), and one that asks for a listener or another role is
    /// [`OpenRefusal::RoleNotInBuild`].
    pub peer: bool,
    /// A session's own multicast scouting for the nodes it should connect to. Without it the
    /// session does not scout, whatever the document says.
    pub scout: bool,
    /// The answer to a Scout of the session's group (`scouting/multicast/listen`). Without it the
    /// plan of every role answers none, whatever the document says, as zenoh-pico's session
    /// answers none.
    pub scout_answer: bool,
    /// A peer's or a router's connection to the nodes its scouting finds
    /// (`scouting/multicast/autoconnect`). Without it their plans look for nobody, as those of a
    /// document that names no role there; a client's still looks for its node.
    pub scout_autoconnect: bool,
    /// The gossip of a peer's or a router's links. Without it the session holds no gossip policy.
    pub gossip: bool,
    /// A node that forwards between its faces ([`NodeRole`]), which is what carries out a south
    /// kept apart (`gateway/south`, [`OpenPlan::carries_south`]) and what `mode: "router"` asks
    /// for ([`refuse_unrouted_router`]).
    pub router_node: bool,
    /// The node clock that stamps a session's samples. Without it a document that enables
    /// timestamping for the role is [`OpenRefusal::TimestampingNotInBuild`].
    pub timestamping: bool,
    /// The decorator that prefixes a session's keys with the document's `namespace`. Without it a
    /// stated namespace is [`OpenRefusal::Namespace`].
    pub namespace: bool,
    /// The compression of a group's batches. Without it a node that joins a group with
    /// `transport/multicast/compression/enabled` is
    /// [`OpenRefusal::MulticastCompressionNotInBuild`].
    pub multicast_compression: bool,
    /// A `tls/` or a `quic/` link, whose certificate material the plan reads from the files
    /// `transport/link/tls` names. Without either the plan reads none.
    pub tls: bool,
    /// Links that read that material where each is made, from what the plan kept unread
    /// ([`OpenPlan::tls_unread`]), as the `tls-material-at-link` policy asks. Without them the
    /// plan reads every file at the open under either value of the policy, so a file left unread
    /// never reaches links that would take its absence for no material.
    pub tls_at_link: bool,
    /// The usrpwd authentication. Without it a document that states one of its keys is
    /// [`OpenRefusal::Security`].
    pub auth_usrpwd: bool,
    /// The pubkey authentication. Without it a document that states one of its keys is
    /// [`OpenRefusal::Security`].
    pub auth_pubkey: bool,
    /// The interceptors that enforce a traffic policy. Without them a document that states one
    /// (an enabled `access_control`, a filter, a downsampling rule, a QoS overwrite) is
    /// [`OpenRefusal::Security`].
    pub interceptors: bool,
    /// The shared-memory transport, whose subsystem the engine's open makes when a session asks
    /// for it (`transport/shared_memory/mode`, [`session_key_state`]).
    pub shared_memory: bool,
    /// The close of a `tls/` or `quic/` link when its peer's chain expires
    /// (`transport/link/tls/close_link_on_expiration`). Without it the key is
    /// [`KeyState::Unmapped`].
    pub link_expiry: bool,
    /// The mode the document states for the FIFOs of every `unixpipe/` link
    /// (`transport/link/unixpipe/file_access_mask`, [`OpenPlan::unixpipe_file_mask`]). Without
    /// it the key is [`KeyState::Unmapped`].
    pub unixpipe_mode: bool,
    /// How long a node waits for the answers to an interest it propagates
    /// (`routing/interests/timeout`). Without it the key is [`KeyState::Unmapped`].
    pub interest_timeout: bool,
    /// The weights a linkstate router gives its links (`routing/router/linkstate/transport_weights`).
    /// Without them the key is [`KeyState::Unmapped`].
    pub link_weights: bool,
    /// A peer that routes by the linkstate graph (`routing/peer/mode` `linkstate`). Without it the
    /// key is [`KeyState::Unmapped`], so only upstream's default, peer-to-peer, opens.
    pub peer_linkstate: bool,
    /// The socket buffers the document states for every `tcp/` and `tls/` link
    /// (`transport/link/tcp/so_rcvbuf` and its three siblings), which the engine's open lays under
    /// each endpoint's own on every socket of the kind it dials or binds
    /// ([`OpenPlan::link_socket_buffers`]). Without them the keys are [`KeyState::Unmapped`]
    /// ([`engine_acts_on`]) and the plan holds no layer.
    pub link_socket_buffers: bool,
    /// The keys every transport of the node counts payloads under (`stats/filters`), which the
    /// engine installs on each link it makes ([`OpenPlan::stats_filters`]). Without them the key
    /// is [`KeyState::Unmapped`] and the plan holds no filter.
    pub stats_filters: bool,
}

impl EngineCarries {
    /// An engine that carries none of them: a client that dials what it is told, with no security,
    /// no clock and no shared memory.
    pub const NOTHING: Self = Self {
        peer: false,
        scout: false,
        scout_answer: false,
        scout_autoconnect: false,
        gossip: false,
        router_node: false,
        timestamping: false,
        namespace: false,
        multicast_compression: false,
        tls: false,
        tls_at_link: false,
        auth_usrpwd: false,
        auth_pubkey: false,
        interceptors: false,
        shared_memory: false,
        link_expiry: false,
        unixpipe_mode: false,
        interest_timeout: false,
        link_weights: false,
        peer_linkstate: false,
        link_socket_buffers: false,
        stats_filters: false,
    };

    /// An engine that carries every one of them.
    pub const EVERYTHING: Self = Self {
        peer: true,
        scout: true,
        scout_answer: true,
        scout_autoconnect: true,
        gossip: true,
        router_node: true,
        timestamping: true,
        namespace: true,
        multicast_compression: true,
        tls: true,
        tls_at_link: true,
        auth_usrpwd: true,
        auth_pubkey: true,
        interceptors: true,
        shared_memory: true,
        link_expiry: true,
        unixpipe_mode: true,
        interest_timeout: true,
        link_weights: true,
        peer_linkstate: true,
        link_socket_buffers: true,
        stats_filters: true,
    };
}

/// An engine's build, named by a type so that what it carries is a constant wherever a plan is
/// read for it: the reading's branches of what the engine does not carry are folded at compile
/// time, in that engine's build and in no other.
pub trait EngineBuild {
    /// What the engine's build carries, stated from its own features.
    const CARRIES: EngineCarries;
}

/// Open-debt item 913 — whether `endpoint` names a multicast group in zenoh's sense: a `udp/`
/// locator whose address is a multicast one (`io/zenoh-links/zenoh-link-udp/src/lib.rs` @
/// `.any(|x| x.ip().is_multicast());`). zenoh's runtime opens a multicast transport for such
/// an endpoint in `listen/endpoints` and refuses one in `connect/endpoints`.
///
/// An address this parser does not read as an IP is no group, where zenoh resolves a name
/// first; a name that resolves to a group address is therefore listened on as a unicast
/// endpoint, and its bind fails.
pub fn names_a_group(endpoint: &str) -> bool {
    use wz_session_core::locator::{parse_locator, Proto};

    parse_locator(endpoint)
        .is_ok_and(|parsed| parsed.proto == Proto::Udp && parsed.addr.ip().is_multicast())
}

/// The mode a node dials as, from the `mode` key it states.
///
/// Default PEER, which is zenoh's own default when the key is absent
/// (`commons/zenoh-config/src/defaults.rs` @ `pub const mode: WhatAmI = WhatAmI::Peer;`).
/// It said CLIENT until R2948 while claiming to match zenoh, and a config that named no mode
/// dialled with a client's one-attempt budget where zenoh-c's peer keeps trying behind the open.
///
/// An engine that does not carry the peer role ([`EngineCarries::peer`]) has no peer role to
/// default to, so a config that names no mode is the client's there; one that names `peer` or
/// `router` is still read as such, and is refused by [`OpenPlan::resolve`] as a role the engine
/// does not have.
///
/// The role is read before the document because several keys are mode-dependent upstream: the
/// document is rendered or parsed for the role the node dials as.
pub fn dial_role<E: EngineBuild>(mode: Option<&str>) -> WhatAmI {
    match mode {
        Some("client") => WhatAmI::Client,
        Some("router") => WhatAmI::Router,
        Some("peer") => WhatAmI::Peer,
        _ if E::CARRIES.peer => WhatAmI::Peer,
        _ => WhatAmI::Client,
    }
}

/// Refuse `role` [`WhatAmI::Router`] to a surface that opens every router as a node
/// ([`OpenPlan::node_role`]) when its build carries none (`carries_node`, the
/// [`EngineCarries::router_node`] of that build), by the key that asks for it: the session it
/// would open announces the role and forwards nothing between its faces, which is not what
/// `mode: "router"` asks for. Every other role, and a router of a build with a node, passes.
pub fn refuse_unrouted_router(role: WhatAmI, carries_node: bool) -> Result<(), OpenRefusal> {
    if matches!(role, WhatAmI::Router) && !carries_node {
        Err(OpenRefusal::RoleNotInBuild)
    } else {
        Ok(())
    }
}

/// What the engine does with one key of a configuration document.
///
/// Every leaf key of a zenoh configuration is in exactly one of three states (decision D6 of
/// `docs/zenoh-api-on-the-engine.md`), kept beside the lists of the runtime's reader that say it
/// ([`key_state`]). The plan reports the keys a document states that are not [`Self::Mapped`]
/// ([`OpenPlan::ignored`]), and what an open does with them is its client's: the C ABI accepts them,
/// as the reference library's own C binding accepts a key it does nothing with, and the Rust API
/// refuses the ones that are [`Self::Unmapped`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyState {
    /// The engine acts on the key.
    Mapped,
    /// Upstream itself does nothing with the key (it declares and serialises it and no code reads it,
    /// or it parses and discards it), so stating it changes nothing here either.
    Inert,
    /// Upstream acts on the key and this engine does not yet: stating it with a value other than its
    /// default asks for something that will not happen.
    Unmapped,
}

/// What a session applies itself of the keys only a session applies
/// ([`SESSION_HONOURED_KEYS`](crate::zenoh_config::SESSION_HONOURED_KEYS)), which the
/// reader of the engine cannot know: it is the build of the
/// session's own crate that says whether it has shared memory and a provider to copy into. Each
/// client of the engine states its own, so that [`key_state`] answers for the session asking and
/// not for the best build of wz.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SessionReach {
    /// The session gives its publications the QoS `qos/publication` names for their keys.
    pub publication_qos: bool,
    /// The session's build has shared memory. Upstream's built without it reads the three
    /// shared-memory keys and does nothing with them, so they are inert in such a build.
    pub shared_memory: bool,
    /// The messages whose large payload the session copies into its provider.
    pub promotion: PromotedMessages,
    /// The session hosts the plugins the `plugins` section configures: each plugin started on its
    /// node reads its own member of the section from the session's configuration, which no plan
    /// of the engine reads.
    pub plugin_host: bool,
    /// The session loads the plugins of a library the section names, which
    /// `plugins_loading/enabled` and `plugins_loading/search_dirs` say how to look up by name.
    pub plugin_loader: bool,
}

/// The state the engine `E` gives a key the reader honours where the engine, and not the reader,
/// decides it: the one place such a key is tied to the capability of the engine that applies it
/// ([`EngineCarries`]), here or in [`engine_acts_on`]. `None` for a key the engine acts on
/// whenever the reader reads it, which is every key not named in either.
///
/// A key whose capability the engine does not carry is [`KeyState::Unmapped`], and listed among
/// [`OpenPlan::ignored`], so it is never read and then left undone. The keys that shape a multicast
/// scout are [`KeyState::Inert`] for an engine that never scouts: there is no scout for them to
/// shape, as there is none upstream when scouting is off; so is the key of the answer to one
/// (`scouting/multicast/listen`) for an engine that answers none. The certificate material's keys
/// ([`TLS_MATERIAL_KEYS`]) are [`KeyState::Inert`] for an engine with neither a `tls/` nor a
/// `quic/` link, whose plan leaves them unread as a zenoh build without those links does.
pub fn engine_key_state<E: EngineBuild>(path: &str) -> Option<KeyState> {
    let carried = match path {
        "transport/link/tls/close_link_on_expiration" => E::CARRIES.link_expiry,
        _ if TLS_MATERIAL_KEYS.contains(&path) => {
            return (!E::CARRIES.tls).then_some(KeyState::Inert)
        }
        "transport/link/unixpipe/file_access_mask" => E::CARRIES.unixpipe_mode,
        "routing/interests/timeout" => E::CARRIES.interest_timeout,
        "routing/router/linkstate/transport_weights" => E::CARRIES.link_weights,
        "routing/peer/mode" => E::CARRIES.peer_linkstate,
        "stats/filters" => E::CARRIES.stats_filters,
        "scouting/timeout" => return (!E::CARRIES.scout).then_some(KeyState::Inert),
        "scouting/multicast/listen" => {
            return (!(E::CARRIES.scout && E::CARRIES.scout_answer)).then_some(KeyState::Inert)
        }
        // A client's lookup reads whom it may connect to whatever a peer of the engine does, so
        // only an engine of peers that look for nobody leaves the two keys unread in the role it
        // opens a document that names none in.
        "scouting/multicast/autoconnect" | "scouting/multicast/autoconnect_strategy" => {
            let reads = E::CARRIES.scout && (E::CARRIES.scout_autoconnect || !E::CARRIES.peer);
            return (!reads).then_some(KeyState::Inert);
        }
        _ if path.starts_with("scouting/multicast/") => {
            return (!E::CARRIES.scout).then_some(KeyState::Inert)
        }
        _ => engine_acts_on::<E>(path),
    };
    (!carried).then_some(KeyState::Unmapped)
}

/// Whether the engine `E` acts on a key the reader honours: the one place a key the reader reads
/// for every link of a kind is tied to the capability of the engine that applies it
/// ([`EngineCarries`]). Every other key is the reader's alone to answer for. A key the engine does
/// not act on is [`KeyState::Unmapped`] and listed among [`OpenPlan::ignored`], so it is never
/// read and then left undone.
pub fn engine_acts_on<E: EngineBuild>(path: &str) -> bool {
    match path {
        "transport/link/tcp/so_rcvbuf"
        | "transport/link/tcp/so_sndbuf"
        | "transport/link/tls/so_rcvbuf"
        | "transport/link/tls/so_sndbuf" => E::CARRIES.link_socket_buffers,
        _ => true,
    }
}

/// The state of the key `path` (`transport/link/tx/threads`) for a session of the engine `E` that
/// reaches `reach`,
/// or `None` for a key no list of the runtime's reader knows: one a bump of the pinned upstream
/// added, which has no state until it is given one, and which a test over the default
/// configuration fails on until then.
pub fn key_state<E: EngineBuild>(path: &str, reach: SessionReach) -> Option<KeyState> {
    if let Some(state) = session_key_state::<E>(path, reach) {
        return Some(state);
    }
    if NODE_KEYS_THE_ENGINE_DOES_NOT_ACT_ON.contains(&path) {
        Some(KeyState::Unmapped)
    } else if honours_config_key(path) {
        // A key whose reader is a capability this build was made without is acted on by a build
        // with it, and not by this one.
        Some(if config_key_in_build(path) {
            engine_key_state::<E>(path).unwrap_or(KeyState::Mapped)
        } else {
            KeyState::Unmapped
        })
    } else if UPSTREAM_INERT_CONFIG_KEYS.contains(&path) || WZ_EXTENSION_CONFIG_KEYS.contains(&path)
    {
        Some(KeyState::Inert)
    } else if UNHONOURED_UPSTREAM_CONFIG_KEYS.contains(&path)
        || UNHONOURED_READER_GAP.contains(&path)
        || INLINE_CERTIFICATE_KEYS.contains(&path)
    {
        Some(KeyState::Unmapped)
    } else {
        None
    }
}

/// What a library whose sessions run on the engine `E` and reach `reach` does with the key
/// `path`, in the reader's words ([`ConfigKeyDisposition`]): the reader's own answer
/// ([`config_key_disposition`]) where the key is neither a session's ([`session_key_state`])
/// nor one the engine decides ([`engine_key_state`]), and theirs where it is. A key the reader
/// honours and the engine drops, for a capability it does not carry, is declared unhonoured, so
/// a door that answers for one library never says a key is acted on that its sessions leave
/// undone; one with nothing for it to shape is out of the build, as in a build without the
/// capability that would act on it.
pub fn config_key_disposition_of<E: EngineBuild>(
    path: &str,
    reach: SessionReach,
) -> ConfigKeyDisposition {
    let of_state = |state| match state {
        KeyState::Mapped => ConfigKeyDisposition::Honoured,
        KeyState::Unmapped => ConfigKeyDisposition::DeclaredUnhonoured,
        KeyState::Inert => ConfigKeyDisposition::NotInBuild,
    };
    if let Some(state) = session_key_state::<E>(path, reach) {
        return of_state(state);
    }
    match config_key_disposition(path) {
        ConfigKeyDisposition::Honoured => {
            engine_key_state::<E>(path).map_or(ConfigKeyDisposition::Honoured, of_state)
        }
        other => other,
    }
}

/// The keys of [`HONOURED_CONFIG_KEYS`] a library of this build whose sessions run on the engine
/// `E` and reach `reach` acts on, in that list's order: [`honoured_config_keys_in_build`] less
/// the keys the engine drops ([`engine_key_state`]) and the keys its sessions do not apply
/// ([`session_key_state`]), the keys [`config_key_disposition_of`] answers as not honoured.
pub fn honoured_config_keys_of<E: EngineBuild>(
    reach: SessionReach,
) -> impl Iterator<Item = &'static str> + Clone {
    honoured_config_keys_in_build().filter(move |key| {
        config_key_disposition_of::<E>(key, reach) == ConfigKeyDisposition::Honoured
    })
}

/// The keys of [`HONOURED_KEY_PROBES`] whose effect needs a setting the document states as well,
/// each with that setting alone and the setting with the key stated: a group the node joins for
/// the multicast transport's keys, an enabled policy for `access_control`'s, an enabled admin
/// space for `metadata`, which upstream reports nowhere else. Upstream does nothing with any of
/// them outside its setting either.
const PROBES_IN_THEIR_SETTING: &[(&str, &str, &str)] = &[
    (
        "transport/multicast/qos/enabled",
        r#"{ listen: { endpoints: ["udp/224.0.0.224:7446"] } }"#,
        r#"{ listen: { endpoints: ["udp/224.0.0.224:7446"] },
             transport: { multicast: { qos: { enabled: true } } } }"#,
    ),
    (
        "transport/multicast/max_sessions",
        r#"{ listen: { endpoints: ["udp/224.0.0.224:7446"] } }"#,
        r#"{ listen: { endpoints: ["udp/224.0.0.224:7446"] },
             transport: { multicast: { max_sessions: 9 } } }"#,
    ),
    (
        "access_control/default_permission",
        r#"{ access_control: { enabled: true } }"#,
        r#"{ access_control: { enabled: true, default_permission: "allow" } }"#,
    ),
    (
        "access_control/policies",
        r#"{ access_control: { enabled: true,
             rules: [ { id: "r1", key_exprs: ["demo/**"], messages: ["put"], flows: ["egress"],
                        permission: "allow" } ],
             subjects: [ { id: "s1", interfaces: ["lo"] } ] } }"#,
        r#"{ access_control: { enabled: true,
             rules: [ { id: "r1", key_exprs: ["demo/**"], messages: ["put"], flows: ["egress"],
                        permission: "allow" } ],
             subjects: [ { id: "s1", interfaces: ["lo"] } ],
             policies: [ { rules: ["r1"], subjects: ["s1"] } ] } }"#,
    ),
    (
        "access_control/rules",
        r#"{ access_control: { enabled: true,
             rules: [ { id: "r1", key_exprs: ["demo/**"], messages: ["put"], flows: ["egress"],
                        permission: "allow" } ],
             subjects: [ { id: "s1", interfaces: ["lo"] } ],
             policies: [ { rules: ["r1"], subjects: ["s1"] } ] } }"#,
        r#"{ access_control: { enabled: true,
             rules: [ { id: "r1", key_exprs: ["demo/**"], messages: ["put"], flows: ["egress"],
                        permission: "deny" } ],
             subjects: [ { id: "s1", interfaces: ["lo"] } ],
             policies: [ { rules: ["r1"], subjects: ["s1"] } ] } }"#,
    ),
    (
        "access_control/subjects",
        r#"{ access_control: { enabled: true,
             rules: [ { id: "r1", key_exprs: ["demo/**"], messages: ["put"], flows: ["egress"],
                        permission: "allow" } ],
             subjects: [ { id: "s1", interfaces: ["lo"] } ],
             policies: [ { rules: ["r1"], subjects: ["s1"] } ] } }"#,
        r#"{ access_control: { enabled: true,
             rules: [ { id: "r1", key_exprs: ["demo/**"], messages: ["put"], flows: ["egress"],
                        permission: "allow" } ],
             subjects: [ { id: "s1", interfaces: ["eth0"] } ],
             policies: [ { rules: ["r1"], subjects: ["s1"] } ] } }"#,
    ),
    (
        "metadata",
        r#"{ adminspace: { enabled: true, permissions: { read: true } } }"#,
        r#"{ adminspace: { enabled: true, permissions: { read: true } },
             metadata: { name: "strawberry", floor: 3 } }"#,
    ),
];

/// The keys of [`HONOURED_KEY_PROBES`] whose probe drives the key to the value a client takes when
/// the document does not state it, as the probes are written against the reader's default role,
/// the peer's, each with the probe that drives it off the client's: a client judged by its probe
/// would be judged on a document that states nothing new.
const PROBES_OFF_THE_CLIENTS_DEFAULT: &[(&str, &str)] = &[
    ("mode", r#"{ "mode": "peer" }"#),
    (
        "connect/exit_on_failure",
        r#"{ "connect": { "exit_on_failure": false } }"#,
    ),
];

/// The keys of [`HONOURED_KEY_PROBES`] the engine `E` acts on ([`KeyState::Mapped`] for a session
/// that reaches `reach`) whose probe document resolves to the plan the same document without the
/// key resolves to: keys read and then left undone, which each engine's own test holds at none.
/// A key is stated alone against a document that states nothing, or within its setting
/// (`PROBES_IN_THEIR_SETTING`) against the setting alone; a setting the engine refuses gives the
/// key nothing to act in, and the key is not judged there. Each document is opened as an ABI opens
/// it, in the role [`dial_role`] reads off the `mode` it states (the client's, for an engine
/// without the peer role, where it states none) and dialling its `connect/endpoints`, or `dial`,
/// the endpoints the ABI's store states beside it, where it states none: a client that dials
/// nothing opens no plan, whatever else its document states. The plans are compared as they print,
/// so every part of a plan, a refusal among them, tells the two apart. Where a document that names
/// no mode is already the client's, a key whose probe states the client's own default is driven by
/// its probe of `PROBES_OFF_THE_CLIENTS_DEFAULT` instead. A key a session applies itself
/// ([`session_key_state`]) is the session's to read and is not judged here.
pub fn mapped_keys_the_plan_does_not_read<E: EngineBuild>(
    reach: SessionReach,
    dial: &[&str],
) -> Vec<&'static str> {
    let plan = |document: &str| {
        let ingest = ZenohNodeConfig::from_json5(document).ok();
        let role = dial_role::<E>(
            ingest
                .as_ref()
                .filter(|ingest| ingest.named.contains(&"mode"))
                .map(|ingest| ingest.config.mode.to_str()),
        );
        let node = ingest.map(|ingest| ingest.config).unwrap_or_default();
        let connect = if node.connect.is_empty() {
            dial.iter()
                .map(|endpoint| String::from(*endpoint))
                .collect()
        } else {
            node.connect
        };
        OpenPlan::resolve::<E>(
            role,
            StatedEndpoints {
                connect,
                listen: SecretEndpoints::default(),
            },
            Some(document),
            Original::Zenoh,
        )
    };
    let unstated = format!("{:?}", plan("{}"));
    let judged_as_client = dial_role::<E>(None) == WhatAmI::Client;
    HONOURED_KEY_PROBES
        .iter()
        .filter(|(key, _)| session_key_state::<E>(key, reach).is_none())
        .filter(|(key, _)| matches!(key_state::<E>(key, reach), Some(KeyState::Mapped)))
        .filter(|(key, probe)| {
            match PROBES_IN_THEIR_SETTING
                .iter()
                .find(|(set, _, _)| set == key)
            {
                Some((_, setting, stated)) => {
                    let alone = plan(setting);
                    alone.is_ok() && format!("{:?}", plan(stated)) == format!("{alone:?}")
                }
                None => {
                    let probe = PROBES_OFF_THE_CLIENTS_DEFAULT
                        .iter()
                        .find(|(off, _)| judged_as_client && off == key)
                        .map_or(*probe, |(_, off)| *off);
                    format!("{:?}", plan(probe)) == unstated
                }
            }
        })
        .map(|(key, _)| *key)
        .collect()
}

/// Keys the runtime's reader honours for a wz NODE whose effect lives in a part of that node this
/// engine does not have: a session that loads the plugins of a library searches
/// `plugins_loading/search_dirs` (which [`session_key_state`] answers for it). Stating one here
/// asks for something that will not happen, so it is [`KeyState::Unmapped`] and reported among
/// [`OpenPlan::ignored`] although the reader read it. `stats/filters` is not here: an engine that
/// installs them says so ([`EngineCarries::stats_filters`]).
///
/// `aggregation/*` is not here: the registry of faces gives every session it holds the
/// aggregates ([`SessionDefaults::aggregation`]), and an open that runs as a node, which does not
/// carry them, is refused by name (`OpenArguments::router_refusal`).
pub const NODE_KEYS_THE_ENGINE_DOES_NOT_ACT_ON: &[&str] = &["plugins_loading/search_dirs"];

/// The state of `path` for a session that reaches `reach` when it is a key only a session applies
/// ([`SESSION_HONOURED_KEYS`](crate::zenoh_config::SESSION_HONOURED_KEYS), and the keys of the
/// `plugins` section the reader honours, whose plugins the session hosts or does not), and
/// `None` for any other key.
///
/// A key whose reader this build was made without ([`config_key_in_build`]) is `None` whatever
/// the session reaches: the build refuses the key by its name before any session could act on it,
/// so the more specific fact answers, and the doors say it is out of the build.
///
/// A shared-memory key the session does not act on is [`KeyState::Inert`] in a build without
/// shared memory, as upstream's built so ignores it, and [`KeyState::Unmapped`] in one with it,
/// where upstream acts on it. `messages` is acted on only by a session that copies every kind of
/// message it can name: one that copies some kinds and not others would leave a kind the
/// document names uncopied.
pub fn session_key_state<E: EngineBuild>(path: &str, reach: SessionReach) -> Option<KeyState> {
    if !config_key_in_build(path) {
        return None;
    }
    let acted_on = match path {
        // A plugin the session does not host is upstream's to load, so stating one asks for
        // something that will not happen here. A key of the section the reader does not honour
        // (a member it declares unhonoured, or one no plugin has) keeps the reader's answer.
        _ if path == "plugins" || path.starts_with("plugins/") => {
            // A plugin other than the storage manager is one a session that loads libraries loads
            // and hands its document, every member of which is that plugin's or the loader's to
            // read, as upstream's plugins manager hands it.
            if reach.plugin_loader && names_a_library_plugin(path) {
                return Some(KeyState::Mapped);
            }
            if config_key_disposition(path) != ConfigKeyDisposition::Honoured {
                return None;
            }
            return Some(if reach.plugin_host {
                KeyState::Mapped
            } else {
                KeyState::Unmapped
            });
        }
        // How a plugin named without a path is looked up, which only a session that loads the
        // plugins of a library does.
        "plugins_loading/enabled" | "plugins_loading/search_dirs" => {
            return Some(if reach.plugin_loader {
                KeyState::Mapped
            } else {
                KeyState::Unmapped
            });
        }
        "qos/publication" => {
            return Some(if reach.publication_qos {
                KeyState::Mapped
            } else {
                KeyState::Unmapped
            })
        }
        // The subsystem is made by the engine's open, which has it where the engine carries the
        // shared-memory transport.
        "transport/shared_memory/mode" => E::CARRIES.shared_memory && reach.shared_memory,
        "transport/shared_memory/transport_optimization/message_size_threshold" => {
            reach.promotion.any()
        }
        "transport/shared_memory/transport_optimization/messages" => reach.promotion.all(),
        _ => return None,
    };
    Some(if acted_on {
        KeyState::Mapped
    } else if reach.shared_memory {
        KeyState::Unmapped
    } else {
        KeyState::Inert
    })
}

/// Whether `path` is the document of a plugin of the `plugins` section, or a member of one, other
/// than the storage manager's: wz composes the storage manager and reads its document itself.
fn names_a_library_plugin(path: &str) -> bool {
    path.strip_prefix("plugins/")
        .and_then(|inside| inside.split('/').next())
        .is_some_and(|plugin| !plugin.is_empty() && plugin != "storage_manager")
}

/// What a session applies itself above its links (`SESSION_HONOURED_KEYS` and `aggregation/*`),
/// compiled from the reading of its document: the one place the C ABI and the Rust API take it
/// from, carried into the session by the arguments each engine makes of the plan.
///
/// An aggregate that is not a key expression, or one stated in a build without the inclusion test
/// that applies it, is [`OpenRefusal::Aggregation`]. The reader refuses both first, so only a
/// reading built by hand reaches it; a session that declared each entity as its own key instead
/// would put on the wire what it was told not to.
pub fn session_defaults_of(node: &ZenohNodeConfig) -> Result<SessionDefaults, OpenRefusal> {
    let aggregation = DeclarationAggregation::new(
        node.aggregation_subscribers.clone(),
        node.aggregation_publishers.clone(),
    )
    .map_err(|_| OpenRefusal::Aggregation)?;
    let publication_qos = PublicationQos::new(node.publication_qos.iter().map(|item| {
        let conf = item.config;
        (
            item.key_exprs.clone(),
            PublicationDefaults {
                congestion_control: conf.congestion_control,
                priority: conf.priority,
                express: conf.express,
                reliability: conf.reliable.map(Reliability::from_reliable_bool),
                allowed_destination: conf.allowed_destination,
            },
        )
    }));
    let listed = |message: &str| {
        node.shm_optimised_messages
            .iter()
            .any(|named| named == message)
    };
    Ok(SessionDefaults {
        publication_qos,
        shm_init: match node.shm_init_mode {
            ShmInitMode::Lazy => ShmInit::Lazy,
            ShmInitMode::Init => ShmInit::Init,
        },
        shm_promotion: ShmPromotion {
            threshold: usize::try_from(node.shm_message_size_threshold).unwrap_or(usize::MAX),
            messages: PromotedMessages {
                put: listed("put"),
                query: listed("query"),
                reply: listed("reply"),
            },
        },
        aggregation,
        // The key ids the document's `zext/key-ids` states, read with its policies.
        #[cfg(feature = "shared-key-ids")]
        key_ids: node.key_ids.clone(),
        // The node's own address the document's `zext/owned-address` states, read with its
        // policies.
        owned_address: node.owned_address,
        queries_default_timeout_ms: node.queries_default_timeout_ms,
    })
}

/// The keys of the certificate material the plan reads for the `tls/` and `quic/` links
/// ([`OpenPlan::tls`]): the files it names and the two switches of their checks. An engine with
/// neither link reads none of them ([`EngineCarries::tls`]), so their state is its engine's
/// ([`engine_key_state`]).
pub const TLS_MATERIAL_KEYS: &[&str] = &[
    "transport/link/tls/root_ca_certificate",
    "transport/link/tls/listen_certificate",
    "transport/link/tls/listen_private_key",
    "transport/link/tls/connect_certificate",
    "transport/link/tls/connect_private_key",
    "transport/link/tls/enable_mtls",
    "transport/link/tls/verify_name_on_connect",
];

/// The five keys that give a certificate or a key of the `tls/` and `quic/` links inline, base64
/// encoded, where the keys `tls_of` reads name a file.
///
/// Upstream declares them as options with no default, so a running zenohd's resolved configuration
/// does not carry them and the lists of the runtime's reader, which are adjudicated against that
/// resolved configuration, do not name them; they are named here, so that stating one is refused as
/// an instruction the engine does not carry out and not taken for a key nobody has a state for.
pub const INLINE_CERTIFICATE_KEYS: &[&str] = &[
    "transport/link/tls/root_ca_certificate_base64",
    "transport/link/tls/listen_private_key_base64",
    "transport/link/tls/listen_certificate_base64",
    "transport/link/tls/connect_private_key_base64",
    "transport/link/tls/connect_certificate_base64",
];

/// Whether `path` is not a leaf but a section that holds keys with a state (`gateway`, which holds
/// `gateway/south`): the configuration lists a section as a key when it is an option that holds
/// nothing, and such a key has no state of its own.
pub fn is_section_of_keys_with_a_state(path: &str) -> bool {
    let prefix = format!("{path}/");
    [
        HONOURED_CONFIG_KEYS,
        UPSTREAM_INERT_CONFIG_KEYS,
        WZ_EXTENSION_CONFIG_KEYS,
        UNHONOURED_UPSTREAM_CONFIG_KEYS,
        UNHONOURED_READER_GAP,
        INLINE_CERTIFICATE_KEYS,
    ]
    .iter()
    .any(|list| list.iter().any(|key| key.starts_with(&prefix)))
}

/// The endpoint lists the caller's own reading of the configuration states, before the document is
/// consulted.
///
/// The C ABI keeps its configuration as a flat store of keys and reads `connect/endpoints` and
/// `listen/endpoints` from it; a caller that reads both from the document hands them over the same
/// way. An empty `listen` states nothing, and the plan then asks the document, and then the role's
/// default (see [`OpenPlan::resolve`]). `connect` is dialled as stated and has no default.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StatedEndpoints {
    /// `connect/endpoints`, in the order stated: each is dialled on its own schedule.
    pub connect: SecretEndpoints,
    /// `listen/endpoints`, in the order stated, or empty when the caller read none.
    pub listen: SecretEndpoints,
}

/// Why a document cannot be opened. Each refusal names the key that caused it, and none is a
/// fallback: a document that asked for something the open cannot do is never run as if it had not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenRefusal {
    /// The document could not be rendered, or [`ZenohNodeConfig`]'s reader refused it (a key zenoh
    /// does not have, two keys that cannot both be nested, a value out of range). Reported after
    /// every refusal that needs no document, which is where the C ABI has always reported it.
    DocumentUnreadable,
    /// An authentication or traffic-policy mechanism the document names is one this build cannot
    /// hold, or one it states in a way only wz refuses: a build without the mechanism, a user
    /// without a password, a dictionary that holds no user. A node told to demand credentials that
    /// starts and admits everyone is worse than one that does not start. Upstream, which carries
    /// every mechanism and opens the last two without authentication, refuses none of them.
    Security,
    /// The material of an authentication or traffic-policy mechanism the document names cannot be
    /// made: a credential file that cannot be read or parsed, an identity that cannot be loaded, a
    /// policy the compiler refuses. Upstream's open fails on each as it makes the mechanism
    /// (`io/zenoh-transport/src/unicast/manager.rs` @
    /// `self = self.authenticator(Auth::from_config(config).await?);`).
    SecurityMaterial,
    /// A certificate or key file `transport/link/tls` names cannot be read, or what it holds
    /// makes no channel. Upstream's open fails on it as its link reads the material.
    TlsMaterial,
    /// The document states `transport/link/tls` in a build with neither a `tls/` nor a `quic/`
    /// link.
    TlsNotInBuild,
    /// `id` is not text zenoh accepts as an identity. A config that named an identity and got
    /// another would be a silent fallback.
    ZenohId,
    /// Both `transport/unicast/qos` and `transport/unicast/lowlatency` are enabled: upstream's
    /// transport manager refuses them when it is built (`'qos' and 'lowlatency' options are
    /// incompatible`).
    QosWithLowlatency,
    /// Multicast scouting is configured with a group this host cannot scout on.
    Scouting,
    /// The document asks for a listener or a role other than the client's, of an engine that does
    /// not carry the peer role ([`EngineCarries::peer`]), or for the router's, of a surface whose
    /// build carries no node ([`EngineCarries::router_node`], [`refuse_unrouted_router`]).
    RoleNotInBuild,
    /// The document enables a clock for this role, for an engine without one
    /// ([`EngineCarries::timestamping`]).
    TimestampingNotInBuild,
    /// The document enables `transport/multicast/compression/enabled` for a node that joins a
    /// group, for an engine without the compression ([`EngineCarries::multicast_compression`]).
    /// A group whose other members compress
    /// reads this node's uncompressed datagrams as noise, and the reverse; there is no handshake
    /// to settle it, so the open does not run as the uncompressed member it was not asked to be.
    MulticastCompressionNotInBuild,
    /// The gossip target for this role names `client`, which upstream refuses at open
    /// (`"client" is not allowed as gossip target`).
    GossipTarget,
    /// The document states the gossip of a peer's or a router's links (`scouting/gossip`) on,
    /// for an engine without gossip ([`EngineCarries::gossip`]). A node told to gossip that
    /// opens and gossips with nobody would be doing less than it was told. A document that states
    /// no gossip key, or turns it off, opens without it.
    GossipNotInBuild,
    /// A client with no endpoint to dial and no scouting to find one (zenoh's `start_client` bails
    /// "No peer specified and multicast scouting deactivated!").
    NothingToDial,
    /// A peer or a router is told to dial a multicast group on an arm that fails the open on it,
    /// or that retries it in the background, which upstream refuses
    /// (`Forbidden multicast endpoint in connect list!`). On an arm that tries once and goes on,
    /// the group is left out, as upstream's unicast open of it fails and the node goes on.
    GroupInConnect,
    /// A client's only endpoints are multicast groups, which no unicast link can dial.
    NoDialableEndpoint,
    /// An endpoint to listen on or dial names a protocol that `transport/link/protocols` leaves
    /// out. Upstream's transport manager refuses it when it makes the link manager
    /// (`Unsupported protocol: {}. Supported protocols are: {:?}`); an open that listened on it
    /// anyway would be a node that ignores the whitelist it was given.
    UnsupportedProtocol,
    /// The document states a `namespace` the open cannot carry out: it is not a key expression a
    /// prefix can be (it holds a wildcard, or is empty), or the engine has no decorator to install
    /// it with ([`EngineCarries::namespace`]).
    /// A session told to prefix every key it publishes that opens and does not is worse than one
    /// that does not open: its keys leave unprefixed and nothing says so.
    Namespace,
    /// The document keeps a south apart (`gateway/south` names subregions) and the open has no node
    /// to carry that out: the engine places a remote in a region only where it runs as a node
    /// ([`OpenPlan::refuse_uncarried_south`] says which opens do). Upstream gives every such node
    /// its regions whatever links it holds; an open that accepted the key and ran as the registry
    /// of faces would hold a south it never partitions, and nothing would say so.
    GatewayNotCarried,
    /// The document configures a part of the links this build does not have: the FIFO mode of
    /// `transport/link/unixpipe` in a build without a `unixpipe/` link, or the per-link RX pool
    /// of `transport/link/rx/buffer_size` in a build whose links read into the node's shared
    /// table. Told how to make a link in a way it has no means of, the open refuses rather than
    /// accept an instruction it could only drop.
    LinkNotInBuild,
    /// The document turns on `plugins_loading/enabled`, the by-name lookup of plugins, in a
    /// build with no plugin host to look one up in. A node told to load the plugins its
    /// section names that opens and loads none would be doing less than it was told.
    PluginHostNotInBuild,
    /// An aggregate of `aggregation/subscribers` or `aggregation/publishers` is not a key
    /// expression, or the build has no inclusion test to tell which entities an aggregate holds.
    Aggregation,
    /// The document lists `stats/filters` in a build without `transport-stats`, which keeps no
    /// counter to count a payload under a filter in.
    StatsNotInBuild,
    /// The document's `zext` member is refused
    /// ([`ConfigIngestError::PoliciesRefused`], whose text names each refusal): a policy, a value,
    /// a profile or a limit the build does not have, a value its domain leaves out, a limit only
    /// the build decides, a member of `zext` it does not read. Reported before every refusal that
    /// reads the rest of the document, as the reader refuses the whole document: a session is
    /// never opened on part of the policies or the limits it was given, nor on the build defaults
    /// in their place.
    Policies,
    /// The endpoints to dial are more than the node's runtime limits admit (`MAX_STATIC_CONNECT`
    /// as `zext/limits` states it, [`ConfigIngestError::ConnectPastLimit`]). A node bounded to
    /// fewer peers does not open on a part of the list.
    ConnectPastLimit,
    /// `zext/limits` states a limit of the process's machines (`SUPERVISION_CHECKPOINTS`,
    /// `MESSAGE_CATALOG_ENTRIES`, `CATALOG_REPLAY_DEPTH_MAX`, `E2E_SUPERVISED_STREAMS`,
    /// `E2E_SENDER_SLOTS`, `INSTANCE_KEY_FIELDS`, `INSTANCES_PER_MESSAGE`) over the build's
    /// value, which a stage after the build may only lower.
    ProcessLimitOverBuild {
        /// The limit's id.
        limit: &'static str,
    },
    /// `zext/limits` states a limit of the process's machines other than the one a machine of the
    /// process was made under ([`OpenPlan::admit_process_limits`]). The process has one runtime,
    /// so a session that opened on another would state two.
    ProcessLimitsTaken,
    /// The endpoints to dial, or those to listen on, state `#exit_on_failure` or
    /// `#retry_period_*` tails that give them different failure policies or retry schedules, for
    /// an engine that runs one of each for every endpoint of a phase. An open that ran them all
    /// under the phase's own would drop what the tails asked for, and nothing would say so.
    EndpointTailsDiffer,
    /// `transport/unicast/max_sessions` states more sessions than the engine's build holds at
    /// once. Held to the build's bound, the node would turn away sessions the document admits,
    /// and nothing would say so.
    SessionsPastBuild,
    /// `routing/router/linkstate/transport_weights` gives two weights to the links to one router,
    /// for a node whose graph would weigh them. Upstream reads such a document and fails the start
    /// of the node that makes the graph (`zenoh/src/net/routing/hat/router/mod.rs` @
    /// `link_weights_from_config(router_link_weights, ROUTERS_NET_NAME)?,`).
    RepeatedLinkWeight,
    /// `transport/unicast/max_links` states more links to one peer than a face of the engine's
    /// build holds (`caps::MAX_FACE_LINKS`, `CONFIG_WZ_LIMIT_MAX_FACE_LINKS`). Held to the
    /// build's bound, a face's snapshot would leave out links the session holds, and nothing
    /// would say so.
    LinksPastBuild,
}

impl From<crate::face_links::LinksPastFace> for OpenRefusal {
    fn from(_: crate::face_links::LinksPastFace) -> Self {
        Self::LinksPastBuild
    }
}

impl OpenRefusal {
    /// The configuration key or keys the refusal is about, as a zenoh user writes them.
    pub const fn key(self) -> &'static str {
        match self {
            Self::DocumentUnreadable => "(the configuration document)",
            Self::Security | Self::SecurityMaterial => {
                "transport/auth, access_control, low_pass_filter, downsampling, qos/network"
            }
            Self::TlsMaterial | Self::TlsNotInBuild => "transport/link/tls",
            Self::ZenohId => "id",
            Self::QosWithLowlatency => "transport/unicast/qos, transport/unicast/lowlatency",
            Self::Scouting => "scouting/multicast",
            Self::RoleNotInBuild => "mode, listen/endpoints",
            Self::TimestampingNotInBuild => "timestamping/enabled",
            Self::MulticastCompressionNotInBuild => "transport/multicast/compression/enabled",
            Self::GossipTarget => "scouting/gossip/target",
            Self::GossipNotInBuild => "scouting/gossip",
            Self::EndpointTailsDiffer => "connect/endpoints, listen/endpoints",
            Self::SessionsPastBuild => "transport/unicast/max_sessions",
            Self::LinksPastBuild => "transport/unicast/max_links",
            Self::RepeatedLinkWeight => "routing/router/linkstate/transport_weights",
            Self::UnsupportedProtocol => "transport/link/protocols",
            Self::NothingToDial => "connect/endpoints, scouting/multicast/enabled",
            Self::GroupInConnect | Self::NoDialableEndpoint => "connect/endpoints",
            Self::Namespace => "namespace",
            Self::GatewayNotCarried => "gateway/south",
            Self::LinkNotInBuild => "transport/link/unixpipe, transport/link/rx/buffer_size",
            Self::PluginHostNotInBuild => "plugins_loading/enabled",
            Self::Aggregation => "aggregation/subscribers, aggregation/publishers",
            Self::StatsNotInBuild => "stats/filters",
            Self::Policies => concat!(
                ext_member!("profile"),
                ", ",
                ext_member!("policies"),
                ", ",
                ext_member!("limits")
            ),
            Self::ConnectPastLimit => {
                concat!(
                    "connect/endpoints, ",
                    ext_member!("limits/MAX_STATIC_CONNECT")
                )
            }
            Self::ProcessLimitOverBuild { limit } => match limit.as_bytes() {
                b"SUPERVISION_CHECKPOINTS" => ext_member!("limits/SUPERVISION_CHECKPOINTS"),
                b"MESSAGE_CATALOG_ENTRIES" => ext_member!("limits/MESSAGE_CATALOG_ENTRIES"),
                b"CATALOG_REPLAY_DEPTH_MAX" => ext_member!("limits/CATALOG_REPLAY_DEPTH_MAX"),
                b"E2E_SUPERVISED_STREAMS" => ext_member!("limits/E2E_SUPERVISED_STREAMS"),
                b"E2E_SENDER_SLOTS" => ext_member!("limits/E2E_SENDER_SLOTS"),
                b"INSTANCE_KEY_FIELDS" => ext_member!("limits/INSTANCE_KEY_FIELDS"),
                b"INSTANCES_PER_MESSAGE" => ext_member!("limits/INSTANCES_PER_MESSAGE"),
                _ => ext_member!("limits"),
            },
            Self::ProcessLimitsTaken => concat!(
                ext_member!("limits/SUPERVISION_CHECKPOINTS"),
                ", ",
                ext_member!("limits/MESSAGE_CATALOG_ENTRIES"),
                ", ",
                ext_member!("limits/CATALOG_REPLAY_DEPTH_MAX"),
                ", ",
                ext_member!("limits/E2E_SUPERVISED_STREAMS"),
                ", ",
                ext_member!("limits/E2E_SENDER_SLOTS"),
                ", ",
                ext_member!("limits/INSTANCE_KEY_FIELDS"),
                ", ",
                ext_member!("limits/INSTANCES_PER_MESSAGE")
            ),
        }
    }
}

/// How a session's bind phase treats an endpoint it cannot bind: `listen/timeout_ms` and
/// `listen/exit_on_failure` over upstream's listen defaults, which are the same for every role
/// (no retry, and a failure fails the open), paced by `listen/retry`.
///
/// R3089 -- the bind twin of [`dial_phase`], read from the same document. R3076 read only the
/// exit value; the budget and the schedule were read by the node config and used by no C session.
fn listen_phase_of(node: &ZenohNodeConfig) -> ListenPhase {
    let default = PhasePolicy::LISTEN_DEFAULT;
    ListenPhase {
        policy: PhasePolicy {
            budget: node.listen_timeout_ms.unwrap_or(default.budget),
            exit_on_failure: node
                .listen_exit_on_failure
                .unwrap_or(default.exit_on_failure),
        },
        schedule: node.listen_retry.unwrap_or(RetryPolicy::ZENOH_DEFAULT),
    }
}

/// How the dial keeps trying, read from the config the way a zenoh node reads it.
///
/// `connect/timeout_ms` and `connect/exit_on_failure` are mode-dependent upstream, and so are
/// their defaults: a client makes ONE attempt, a peer or router retries without bound. Both are
/// resolved for the role this session DIALS as, which is why the document is read with that role
/// stated. `connect/retry` paces the attempts and falls back to upstream's 1s / 2s / 4s.
fn dial_phase(node: &ZenohNodeConfig, whatami: WhatAmI) -> DialPhase {
    let default = PhasePolicy::connect_default_for(whatami);
    let schedule = node.connect_retry.unwrap_or(RetryPolicy::ZENOH_DEFAULT);
    let scouting_delay_ms = node.scouting_delay_ms.unwrap_or(SCOUTING_DELAY_MS);
    DialPhase {
        policy: PhasePolicy {
            budget: node.connect_timeout_ms.unwrap_or(default.budget),
            exit_on_failure: node
                .connect_exit_on_failure
                .unwrap_or(default.exit_on_failure),
        },
        schedule,
        // R2948 — zenoh re-dials a lost session's endpoints on the same
        // `connect/retry` block, with no budget.
        redial: Some(schedule),
        // R2950 — a peer's open waits `scouting/delay` for its background
        // endpoints unless `open/return_conditions/connect_scouted` is false;
        // upstream's defaults are 500 ms and true.
        start_window: node
            .open_connect_scouted
            .unwrap_or(true)
            .then(|| std::time::Duration::from_millis(scouting_delay_ms)),
        // R3125 -- and a router's open is held for the same delay in full, unconditionally
        // (`start_router` sleeps it), where a peer's ends when its start conditions are met.
        router_hold: std::time::Duration::from_millis(scouting_delay_ms),
        // `open/return_conditions/declares`, which a peer's open honours as it does
        // `connect_scouted`: it waits for the initial declarations of the peers it met.
        // Upstream's default is true.
        wait_declares: node.open_declares.unwrap_or(true),
        // `transport/unicast/open_timeout`, upstream's ten seconds unless the document states
        // another.
        open_timeout: std::time::Duration::from_millis(node.open_timeout_ms),
    }
}

/// What this session's links offer at their handshake, read from its config the way zenoh's
/// transport manager reads it, WITHOUT the shared-memory half (see [`OpenPlan::shared_memory`]).
///
/// Upstream builds the unicast half from three keys
/// (`io/zenoh-transport/src/unicast/manager.rs` @
/// `self = self.qos(*config.transport().unicast().qos().enabled());`, the lowlatency line after
/// it, and the compression line behind `transport_compression`, which zenoh-c's default build
/// carries). Both the dialling and the accepting side read the same manager config, so one value
/// serves both.
///
/// The defaults are upstream's, and QoS is ON: an unconfigured zenoh-c session offers it. A
/// session that offered nothing — what this ABI did until R2970 — agreed on no QoS with another
/// zenoh-c session, where two real ones do.
///
/// QoS and lowlatency together are refused, as upstream's manager refuses them when it is built,
/// which is inside `zenoh::open` and so reaches a caller as an open failure.
fn session_offer(node: &ZenohNodeConfig) -> Result<SessionOffer, OpenRefusal> {
    let mode = match (node.qos, node.lowlatency) {
        (true, true) => return Err(OpenRefusal::QosWithLowlatency),
        (true, false) => TransportMode::Qos,
        (false, true) => TransportMode::LowLatency,
        (false, false) => TransportMode::Universal,
    };
    let offer = SessionOffer::universal()
        .with_mode(mode)
        .with_compression(node.compression);
    // The region the node names itself, announced by each of its sessions. The reader checked
    // the name, so one that does not convert is a config built by hand, and its document is
    // unreadable as the reader's would have been.
    match node
        .region_name
        .as_deref()
        .map(wz_session_core::extregion::RegionName::new)
    {
        None => Ok(offer),
        Some(Ok(name)) => Ok(offer.with_region(&name)),
        Some(Err(_)) => Err(OpenRefusal::DocumentUnreadable),
    }
}

/// The endpoint this session listens on: the one its config states, or, when the config says
/// nothing about `listen/endpoints`, the one a zenoh node of its role binds on its own.
///
/// R3071 -- before this a session with no stated listener bound nothing, though a real peer binds
/// `tcp/[::]:0` and a real router `tcp/[::]:7447` (`default_listen_endpoint`, MEASURED against a
/// running zenohd at R2091b), so a node that scouts could answer and be found and still hand its
/// finder nothing to dial. A key the config NAMES suppresses the default, as an explicitly empty
/// list does on the real library, and so does a mode table that names no row for this role. A
/// client has no default, and its absence is the instruction.
///
/// R3076 -- EVERY endpoint the config states, in its order, and not the first of them: the real
/// library binds each (MEASURED with two tcp endpoints, a client connected to either is accepted,
/// and wz bound only the first). A key stated as a mode table is the row for this node's role,
/// which the reader resolved; a table with no row for it states nothing for it.
fn listen_endpoints(
    stated: SecretEndpoints,
    ingest: Option<&ZenohConfigIngest>,
    whatami: WhatAmI,
) -> SecretEndpoints {
    if !stated.is_empty() {
        return stated;
    }
    if let Some(ingest) = ingest {
        if ingest.named.contains(&"listen/endpoints") {
            return ingest.config.listen.clone();
        }
        if ingest.stated_for_other_modes.contains(&"listen/endpoints") {
            return SecretEndpoints::default();
        }
    }
    default_listen_endpoint(whatami)
        .map(str::to_owned)
        .into_iter()
        .collect()
}

/// The largest batch zenoh puts on a multicast link, whatever its config states
/// (`commons/zenoh-protocol/src/transport/mod.rs` @ `pub const MULTICAST: BatchSize = 8_192;`).
const ZENOH_MULTICAST_BATCH: u16 = 8_192;

/// Open-debt item 913 — what a zenoh session's JOIN advertises on a group, as zenoh's multicast
/// transport fills it (`io/zenoh-transport/src/multicast/transport.rs` @
/// `join_interval: self.manager.config.multicast.join_interval,`, beside the batch capped at
/// `batch_size::MULTICAST`): the link lease of `transport/link/tx/lease`, the beacon interval of
/// `transport/multicast/join_interval`, the default resolution of both sequence numbers and
/// request ids (32 bits; `transport/link/tx/sequence_number_resolution`, or the build's
/// `sn-resolution` policy, states another width of the sequence number), the session's batch size held to the multicast cap (the UDP link's own
/// MTU is above it on every target zenoh names), per-priority conduits when
/// `transport/multicast/qos/enabled` asks for them, and batch compression when
/// `transport/multicast/compression/enabled` does. Beside the beacon, the cap on the group's
/// members of `transport/multicast/max_sessions`, which zenoh's multicast manager holds every
/// group to (`io/zenoh-transport/src/multicast/manager.rs` @
/// `self = self.max_sessions(config.transport().multicast().max_sessions().unwrap());`).
fn zenoh_group_profile(
    node: &ZenohNodeConfig,
    batch_size: u16,
    sn_resolution: SnResolution,
) -> GroupProfile {
    // The 2-bit code of a 32-bit resolution, zenoh's default for the request id.
    const BITS_32: u8 = 0x02;
    GroupProfile {
        lease_ms: node.lease_ms,
        join_interval_ms: node.multicast_join_interval_ms,
        // zenoh holds every group to its multicast manager's cap, 1000 unless the document
        // states another, so a zenoh session always has one.
        max_sessions: Some(node.multicast_max_sessions),
        seq_num_res: sn_resolution,
        req_id_res: BITS_32,
        batch_size: batch_size.min(ZENOH_MULTICAST_BATCH),
        is_qos: node.multicast_qos,
        compression: node.multicast_compression,
    }
}

/// The authentication and the traffic policy a config asks the node to hold, or an
/// [`OpenRefusal::Security`] for a config that names a security mechanism (authentication or
/// access control) the engine `E` cannot hold, and an [`OpenRefusal::SecurityMaterial`] for one
/// whose material cannot be made.
///
/// A config that names a security mechanism is never opened as if it did not.
///
///   * `transport/auth/usrpwd/dictionary_file` makes the node a responder over that dictionary;
///     a file that cannot be read, or that holds no user, fails the open.
///   * `transport/auth/usrpwd/user` and `password` make the node an initiator that presents
///     them when it dials; one stated without the other fails the open. An engine without the
///     method ([`EngineCarries::auth_usrpwd`]) cannot hold either, so there a config that states
///     any of the three keys fails the open.
///   * `transport/auth/pubkey/*` names the node's RSA identity, presented to the peers it dials
///     and asked of the peers it accepts (`AuthStatement::with_pubkey_config`); an identity that
///     cannot be loaded fails the open. An engine without the method
///     ([`EngineCarries::auth_pubkey`]) cannot hold one, so there a config that states any of the
///     four keys fails the open.
///   * `access_control`, `low_pass_filter`, `downsampling` and `qos/network` are compiled into the
///     node's traffic policy and enforced on every face in both directions; a subtree the compiler
///     refuses (a policy naming a rule that does not exist) fails the open, as zenoh's start
///     does. A disabled `access_control` and an absent filter state no policy at all. An engine
///     without the interceptors ([`EngineCarries::interceptors`]) cannot hold a policy, so there a
///     config that enables `access_control` or states a filter, a downsampling rule or a QoS
///     overwrite fails the open.
fn node_security_of<E: EngineBuild>(
    node: &ZenohNodeConfig,
) -> Result<(Option<AuthStatement>, PolicyStatement), OpenRefusal> {
    // A method is held where the engine carries it and the reader was built to read it: the
    // reader's features are those of every engine built beside this one.
    let usrpwd = E::CARRIES.auth_usrpwd && cfg!(feature = "access-extauth-usrpwd");
    let pubkey = E::CARRIES.auth_pubkey && cfg!(feature = "access-extauth-pubkey");
    if !pubkey
        && (node.pubkey_public_key_pem.is_some()
            || node.pubkey_private_key_pem.is_some()
            || node.pubkey_public_key_file.is_some()
            || node.pubkey_private_key_file.is_some())
    {
        return Err(OpenRefusal::Security);
    }
    if !usrpwd
        && (node.usrpwd_dictionary_file.is_some()
            || node.usrpwd_user.is_some()
            || node.usrpwd_password.is_some())
    {
        return Err(OpenRefusal::Security);
    }
    let auth: Option<AuthStatement> = None;
    #[cfg(feature = "access-extauth-usrpwd")]
    let auth = if usrpwd {
        AuthStatement::from_usrpwd_config(
            node.usrpwd_dictionary_file.as_deref(),
            node.usrpwd_user.as_deref(),
            node.usrpwd_password.as_ref(),
        )
        .map_err(|error| match error {
            crate::auth_statement::AuthStatementError::Dictionary(_) => {
                OpenRefusal::SecurityMaterial
            }
            _ => OpenRefusal::Security,
        })?
    } else {
        auth
    };
    #[cfg(feature = "access-extauth-pubkey")]
    let auth = if pubkey {
        AuthStatement::with_pubkey_config(auth, node.pubkey_pem_config())
            .map_err(|_| OpenRefusal::SecurityMaterial)?
    } else {
        auth
    };
    let policy = if E::CARRIES.interceptors {
        PolicyStatement::from_node_config(node).map_err(|_| OpenRefusal::SecurityMaterial)?
    } else if !node.low_pass_filter.is_empty()
        || !node.downsampling.is_empty()
        || !node.qos_network.is_empty()
        || node.access_control.enabled
    {
        // An engine without the interceptors cannot hold a traffic policy, and a node told to
        // enforce one that starts and enforces nothing is worse than one that does not start.
        return Err(OpenRefusal::Security);
    } else {
        PolicyStatement::default()
    };
    Ok((auth, policy))
}

/// The refusal of a document that states an instruction to `path`, a key whose reader the runtime
/// was built without ([`ConfigIngestError::NotInBuild`]): the refusal a build that read the key and
/// could not hold its mechanism gives, so the open answers the same code whichever half is missing.
/// The traffic policy's keys are [`OpenRefusal::Security`], as [`node_security_of`] refuses them;
/// the certificate material of a build with no `tls/` or `quic/` link is
/// [`OpenRefusal::TlsNotInBuild`]; a south kept apart in a build with no region hat is
/// [`OpenRefusal::GatewayNotCarried`], as [`OpenPlan::refuse_uncarried_south`] refuses it; the
/// configuration of a part of the links the build does not have is
/// [`OpenRefusal::LinkNotInBuild`]; an aggregate in a build with no inclusion test is
/// [`OpenRefusal::Aggregation`], as [`session_defaults_of`] refuses it; a statistics filter in a
/// build with no counters is [`OpenRefusal::StatsNotInBuild`].
fn refusal_of_unbuilt_key(path: &str) -> OpenRefusal {
    match path {
        "low_pass_filter" | "downsampling" | "qos/network" => OpenRefusal::Security,
        _ if path.starts_with("access_control/") => OpenRefusal::Security,
        _ if path.starts_with("transport/link/tls/") => OpenRefusal::TlsNotInBuild,
        _ if path.starts_with("transport/link/unixpipe/") => OpenRefusal::LinkNotInBuild,
        "transport/link/rx/buffer_size" => OpenRefusal::LinkNotInBuild,
        "plugins_loading/enabled" => OpenRefusal::PluginHostNotInBuild,
        "gateway/south" => OpenRefusal::GatewayNotCarried,
        "aggregation/subscribers" | "aggregation/publishers" => OpenRefusal::Aggregation,
        "stats/filters" => OpenRefusal::StatsNotInBuild,
        _ => OpenRefusal::DocumentUnreadable,
    }
}

/// The certificate material a config's `transport/link/tls` keys name, read for the `tls/` and
/// `quic/` links of the session.
///
/// `root_ca_certificate` is what a dial verifies its peer against (with none, the public roots),
/// and `listen_certificate` with `listen_private_key` is what a listener presents. Each is a path,
/// read here, at the open: upstream reads the files when it first makes a link of that kind, so a
/// path that cannot be read fails this open where upstream's would fail only once such a link
/// was made, which is the direction a security setting fails in on this surface. Under the
/// `tls-material-at-link` policy (`at_link`), a preset axis the zenoh preset turns on, a file that
/// cannot be read is kept unread instead ([`TlsUnread`]), for the link made of it to fail as
/// upstream's does: upstream refuses a listener whose files it cannot read at the open, where the
/// listener is added (`io/zenoh-links/zenoh-link-tls/src/unicast.rs` @
/// `let tls_server_config = TlsServerConfig::new(&epconf)`), and a dial before it connects
/// (`io/zenoh-links/zenoh-link-tls/src/unicast.rs` @
/// `let client_config = TlsClientConfig::new(&epconf)`), so the setting fails closed either way
/// and only the moment it is reported moves. An engine whose links do not read the material where
/// each is made ([`EngineCarries::tls_at_link`]) reads every file here under either value. A dial checks
/// the name it dials against the peer's certificate, which is upstream's behaviour when
/// `verify_name_on_connect` is left unstated, and `false` turns that check off. A dial presents
/// the client certificate `connect_certificate` and its key `connect_private_key`, when it has
/// both, and a listener with `enable_mtls` asks every peer for one and verifies it against the root
/// certificate.
///
/// An engine with neither certificate-bearing link ([`EngineCarries::tls`]) has nothing to read
/// the material for: a `tls/` or `quic/` endpoint is refused by its runtime as a scheme it does
/// not have. The stated keys are left unread rather than refused because a zenoh build without
/// those links does the same: its config section has no feature gate, and only the
/// `transport_tls` and `transport_quic` arms ever inspect it
/// (`io/zenoh-link/src/lib.rs` @ `insert_config(LinkKind::Tls, self.tls_inspector.inspect_config(config));`),
/// so a build without them opens with the keys, even two that contradict each other.
fn tls_of<E: EngineBuild>(
    node: &ZenohNodeConfig,
    at_link: bool,
) -> std::io::Result<(CapiTlsConfig, TlsUnread)> {
    let mut unread = TlsUnread::default();
    if !E::CARRIES.tls {
        return Ok((CapiTlsConfig::default(), unread));
    }
    let at_link = at_link && E::CARRIES.tls_at_link;
    let read = |path: Option<&String>, kept: &mut Option<TlsFileUnread>| match path {
        None => Ok(None),
        Some(path) if at_link => match read_at_link(path) {
            Ok(pem) => Ok(Some(pem)),
            Err(why) => {
                *kept = Some(why);
                Ok(None)
            }
        },
        Some(path) => read_pem_file(path).map(Some),
    };
    let tls = CapiTlsConfig {
        root_ca_pem: read(node.tls_root_ca.as_ref(), &mut unread.root_ca_certificate)?,
        verify_name_on_connect: node.tls_verify_name_on_connect.unwrap_or(true),
        connect_cert_pem: read(
            node.tls_connect_certificate.as_ref(),
            &mut unread.connect_certificate,
        )?,
        connect_key_pem: read(
            node.tls_connect_private_key.as_ref(),
            &mut unread.connect_private_key,
        )?
        .map(SecretBytes::from),
        listen_cert_pem: read(
            node.tls_listen_certificate.as_ref(),
            &mut unread.listen_certificate,
        )?,
        listen_key_pem: read(
            node.tls_listen_private_key.as_ref(),
            &mut unread.listen_private_key,
        )?
        .map(SecretBytes::from),
        require_client_auth: node.tls_enable_mtls.unwrap_or(false),
        // The session's policy, not the document's material: the open states it over this.
        refuse_empty_roots: false,
        // Stated only to an engine that closes a link at its peer's expiry: for any other the key
        // is one it leaves unread (`engine_key_state`), and its links are told nothing.
        close_link_on_expiration: E::CARRIES.link_expiry
            && node.tls_close_link_on_expiration.unwrap_or(false),
        // A pre-shared key is an endpoint's own, which no key of the document states.
        psk: Default::default(),
    };
    Ok((tls, unread))
}

/// The PEM of the file at `path`, read as [`read_pem_file`] reads it, or why it was not: what
/// reading it answered, in the host's words, which upstream's link quotes as it reads the file
/// there, or that it holds nothing, the one refusal [`wz_tls_pem::pem_of_file`] gives.
fn read_at_link(path: &str) -> Result<Vec<u8>, TlsFileUnread> {
    let bytes = std::fs::read(path).map_err(|error| TlsFileUnread::Failed(error.to_string()))?;
    wz_tls_pem::pem_of_file(bytes).map_err(|_| TlsFileUnread::Empty)
}

/// Why the open did not read a certificate file the config names, or decode a material an endpoint
/// states in base64, under the `tls-material-at-link` policy: kept for the link made of it, which
/// fails when it is made, as upstream's fails where it reads the material.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TlsFileUnread {
    /// Reading it failed, in the words the host's file system gives (`std::io::Error`'s).
    Failed(String),
    /// It holds nothing.
    Empty,
    /// The endpoint's text of it is not base64, for this reason: the decoder's error in its debug
    /// form, which upstream's link quotes (`io/zenoh-link-commons/src/quic/utils.rs` @
    /// `.map_err(|e| zerror!("Unable to perform base64 decoding: {e:?}"))?)`).
    NotBase64(String),
}

/// A switch among an endpoint's own TLS keys whose value is neither `true` nor `false`, under the
/// `tls-material-at-link` policy: kept for the link that reads it, as [`TlsFileUnread`] is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TlsSwitchUnread {
    /// The key, one of [`TLS_SWITCHES`].
    pub key: &'static str,
    /// What the endpoint gives it.
    pub value: String,
}

/// The keys of an endpoint's own TLS material that are switches.
pub const TLS_SWITCHES: [&str; 3] = [
    "close_link_on_expiration",
    "enable_mtls",
    "verify_name_on_connect",
];

/// The certificate files of the config's `transport/link/tls` keys the open did not read, by key
/// ([`TlsFileUnread`]); every one `None` outside the `tls-material-at-link` policy, where a file
/// that cannot be read refuses the open.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TlsUnread {
    /// `root_ca_certificate`.
    pub root_ca_certificate: Option<TlsFileUnread>,
    /// `connect_certificate`.
    pub connect_certificate: Option<TlsFileUnread>,
    /// `connect_private_key`.
    pub connect_private_key: Option<TlsFileUnread>,
    /// `listen_certificate`.
    pub listen_certificate: Option<TlsFileUnread>,
    /// `listen_private_key`.
    pub listen_private_key: Option<TlsFileUnread>,
}

/// The material of one endpoint the open dials or listens on whose `#` config states TLS keys of
/// its own, laid over the session's: what a link of that endpoint is made of.
///
/// zenoh lays an endpoint's keys over those its link kind renders from the session's
/// `transport/link/tls`, key by key, before the link reads them
/// (`io/zenoh-transport/src/unicast/manager.rs` @
/// `config.extend_from_iter(endpoint.config().iter());`), and the link takes a material's inline
/// spellings before its file (`io/zenoh-link-commons/src/quic/utils.rs` @
/// `if let Some(value) = config.get(tls_private_key_raw_config_key) {`). The session's keys name
/// files alone ([`INLINE_CERTIFICATE_KEYS`] are refused), so each material the endpoint states, in
/// any spelling, wins over the session's, and each it leaves out is the session's.
#[derive(Debug)]
pub struct EndpointMaterial {
    /// Whether the endpoint is dialled (`connect`) or listened on (`listen`).
    pub role: TlsRole,
    /// The endpoint's row in the plan's list of its role.
    pub row: usize,
    /// The material laid over the session's.
    pub tls: CapiTlsConfig,
    /// The files of it the open did not read, as [`OpenPlan::tls_unread`] holds the session's:
    /// the session's own for a material the endpoint leaves out, the endpoint's where it states one.
    pub unread: TlsUnread,
    /// `tls_handshake_timeout_ms`: how long a listener of the endpoint gives a peer to finish the
    /// handshake, where the endpoint states it.
    pub handshake_timeout_ms: Option<u64>,
    /// The first switch of the endpoint its link cannot read, for which no link is made of the
    /// material: its other keys are not read either.
    pub switch_unread: Option<TlsSwitchUnread>,
}

/// The TLS keys `endpoint`'s `#` config states for its link in `role`, read by the one reading of a
/// locator's TLS keys ([`LinkTlsMaterial::read_by`]): `None` for an endpoint of a scheme whose link
/// is not sealed by TLS, and for one that states none its link reads.
fn endpoint_tls_keys(
    endpoint: &str,
    role: TlsRole,
) -> Result<Option<LinkTlsMaterial>, LocatorParseError> {
    let Some((scheme, _)) = endpoint
        .split_once('/')
        .filter(|(scheme, _)| ["tls", "quic", "quic-datagram"].contains(scheme))
    else {
        return Ok(None);
    };
    let Some((_, config)) = endpoint.split_once('#') else {
        return Ok(None);
    };
    let keys = LinkTlsMaterial::read_by(config, |key| link_reads(scheme, role, key))?;
    Ok((!keys.is_empty()).then_some(keys))
}

/// Whether upstream's link of `scheme` in `role` reads the TLS key `key`: a dial presents the
/// `connect_*` pair and may check its server's name, a listener presents the `listen_*` pair, and
/// the `tls/` listener alone bounds a handshake
/// (`io/zenoh-links/zenoh-link-tls/src/utils.rs` @ `.get(config::TLS_HANDSHAKE_TIMEOUT_MS)`).
fn link_reads(scheme: &str, role: TlsRole, key: &str) -> bool {
    match (key, role) {
        ("tls_handshake_timeout_ms", role) => scheme == "tls" && role == TlsRole::Listen,
        ("verify_name_on_connect", TlsRole::Listen) => false,
        (key, TlsRole::Listen) => !key.starts_with("connect_"),
        (key, TlsRole::Dial) => !key.starts_with("listen_"),
    }
}

/// The PEM `source` gives in place of the session's `held`: its text, its base64 decoded, or its
/// file read as [`tls_of`] reads the session's; what cannot be read or decoded is refused at the
/// open, or where `at_link`, kept unread in `kept` with why it was not. A material the endpoint
/// leaves out keeps what the session's is, and a file it names is added to `files`. The bytes are
/// wiped where the caller takes none.
fn lay_source<Pem: From<Vec<u8>>>(
    source: Option<&PemSource>,
    at_link: bool,
    held: &mut Option<Pem>,
    kept: &mut Option<TlsFileUnread>,
    files: &mut Vec<String>,
) -> std::io::Result<()> {
    let Some(source) = source else {
        return Ok(());
    };
    *kept = None;
    let pem = match source {
        PemSource::Raw(pem) => Some(pem.as_bytes().to_vec()),
        PemSource::Base64(token) => {
            let mut pem = WipedBytes::default();
            match wz_tls_pem::pem_of_base64_into(token, &mut pem) {
                Ok(()) => Some(std::mem::take(&mut *pem)),
                Err(wz_tls_pem::PemError::Base64(why)) if at_link => {
                    *kept = Some(TlsFileUnread::NotBase64(format!("{why:?}")));
                    None
                }
                Err(refused) => {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        refused,
                    ))
                }
            }
        }
        PemSource::File(path) => {
            files.push(path.clone());
            if at_link {
                match read_at_link(path) {
                    Ok(pem) => Some(pem),
                    Err(why) => {
                        *kept = Some(why);
                        None
                    }
                }
            } else {
                Some(read_pem_file(path)?)
            }
        }
    };
    *held = pem.map(Pem::from);
    Ok(())
}

/// The material of each endpoint of `connect` and `listen` whose `#` config states TLS keys of its
/// own ([`EndpointMaterial`]), laid over the session's `tls` and the files of it left `unread`,
/// and the files those keys name, which the open reads; an engine without a `tls/` or a `quic/`
/// link reads none. A file is read as [`tls_of`] reads the session's: at the open, or kept unread
/// for the link where `at_link` and the engine reads it there, as is a switch the link cannot
/// read; any other value that cannot be read is refused as an unreadable file is.
fn endpoint_material_of<E: EngineBuild>(
    tls: &CapiTlsConfig,
    unread: &TlsUnread,
    connect: &[String],
    listen: &[String],
    at_link: bool,
) -> std::io::Result<(Vec<EndpointMaterial>, Vec<String>)> {
    let mut materials = Vec::new();
    let mut files = Vec::new();
    if !E::CARRIES.tls {
        return Ok((materials, files));
    }
    let at_link = at_link && E::CARRIES.tls_at_link;
    for (role, endpoints) in [(TlsRole::Dial, connect), (TlsRole::Listen, listen)] {
        for (row, endpoint) in endpoints.iter().enumerate() {
            let (keys, switch_unread) = match endpoint_tls_keys(endpoint, role) {
                Ok(Some(keys)) => (keys, None),
                Ok(None) => continue,
                Err(LocatorParseError::BadConfigValue { key, value })
                    if at_link && TLS_SWITCHES.contains(&key) =>
                {
                    let unread = TlsSwitchUnread { key, value };
                    (LinkTlsMaterial::NONE, Some(unread))
                }
                Err(refused) => {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        format!("{refused:?}"),
                    ))
                }
            };
            let mut own = EndpointMaterial {
                role,
                row,
                tls: tls.try_clone().ok_or(std::io::ErrorKind::OutOfMemory)?,
                unread: unread.clone(),
                handshake_timeout_ms: keys.handshake_timeout_ms,
                switch_unread,
            };
            for (source, pem, kept) in [
                (
                    &keys.root_ca,
                    &mut own.tls.root_ca_pem,
                    &mut own.unread.root_ca_certificate,
                ),
                (
                    &keys.listen_certificate,
                    &mut own.tls.listen_cert_pem,
                    &mut own.unread.listen_certificate,
                ),
                (
                    &keys.connect_certificate,
                    &mut own.tls.connect_cert_pem,
                    &mut own.unread.connect_certificate,
                ),
            ] {
                lay_source(source.as_ref(), at_link, pem, kept, &mut files)?;
            }
            for (source, pem, kept) in [
                (
                    &keys.listen_private_key,
                    &mut own.tls.listen_key_pem,
                    &mut own.unread.listen_private_key,
                ),
                (
                    &keys.connect_private_key,
                    &mut own.tls.connect_key_pem,
                    &mut own.unread.connect_private_key,
                ),
            ] {
                lay_source(source.as_ref(), at_link, pem, kept, &mut files)?;
            }
            if let Some(mtls) = keys.enable_mtls {
                own.tls.require_client_auth = mtls;
            }
            if let Some(verify) = keys.verify_name_on_connect {
                own.tls.verify_name_on_connect = verify;
            }
            if let Some(close) = keys.close_link_on_expiration {
                own.tls.close_link_on_expiration = E::CARRIES.link_expiry && close;
            }
            materials.push(own);
        }
    }
    Ok((materials, files))
}

/// The files [`tls_of`] and [`node_security_of`] read, for what the engine carries as they read
/// them: an engine without a mechanism refuses its keys instead of reading their files.
fn files_read_by_resolve<E: EngineBuild>(node: &ZenohNodeConfig) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    if E::CARRIES.tls {
        out.extend(
            [
                &node.tls_root_ca,
                &node.tls_listen_certificate,
                &node.tls_listen_private_key,
                &node.tls_connect_certificate,
                &node.tls_connect_private_key,
            ]
            .into_iter()
            .flatten()
            .cloned(),
        );
    }
    if E::CARRIES.auth_usrpwd {
        out.extend(node.usrpwd_dictionary_file.iter().cloned());
    }
    if E::CARRIES.auth_pubkey {
        out.extend(
            [&node.pubkey_public_key_file, &node.pubkey_private_key_file]
                .into_iter()
                .flatten()
                .cloned(),
        );
    }
    out
}

/// The `transport/shared_memory` keys a document states, whatever the build does with them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShmKeys {
    /// `transport/shared_memory/enabled`: whether the node offers shared memory where the build
    /// carries that axis. Upstream's default is on.
    pub enabled: bool,
    /// `transport/shared_memory/transport_optimization/enabled`: whether the session's own
    /// provider serves the transport.
    pub transport_optimization: bool,
    /// The transport optimization's pool size in bytes.
    pub pool_size: u64,
}

/// The keys of `transport/link/tx/queue` a document states with a value other than upstream's
/// default, which the open lays over the transmit model its ABI chose ([`Self::over`]). A key
/// at upstream's default is no instruction: a document rendered from a whole configuration states
/// every key at its default, and the model then stands as the ABI chose it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StatedTxQueue {
    /// `batching/enabled`.
    pub batching: Option<bool>,
    /// `batching/time_limit`, in microseconds.
    pub batching_time_limit_us: Option<u64>,
    /// `allocation/mode`.
    pub allocation: Option<wz_session_core::link::QueueAllocation>,
    /// `size/<priority>`, by the priority's wire byte: the batches each priority's queue holds,
    /// which an `init` queue allocates at the open and a `lazy` one allocates up to.
    pub sizes: [Option<usize>; wz_session_core::qos::Priority::NUM],
    /// `congestion_control/drop/wait_before_drop`, in microseconds: how long a message that may be
    /// dropped waits for room.
    pub wait_before_drop_us: Option<u64>,
    /// `congestion_control/drop/max_wait_before_drop_fragments`, in microseconds: how far the
    /// fragments of a droppable chain may extend its deadline, all together.
    pub max_wait_before_drop_fragments_us: Option<u64>,
    /// `congestion_control/block/wait_before_close`, in microseconds: how long a blocking message
    /// waits for room before the session is closed as unresponsive.
    pub wait_before_close_us: Option<u64>,
}

impl StatedTxQueue {
    /// What `node` states away from upstream's defaults.
    fn of(node: &ZenohNodeConfig) -> Self {
        let upstream = ZenohNodeConfig::default().tx_queue;
        let stated = node.tx_queue;
        Self {
            batching: (stated.batching != upstream.batching).then_some(stated.batching),
            batching_time_limit_us: (stated.batching_time_limit_us
                != upstream.batching_time_limit_us)
                .then_some(stated.batching_time_limit_us),
            allocation: (stated.allocation != upstream.allocation).then_some(stated.allocation),
            sizes: core::array::from_fn(|lane| {
                (stated.sizes[lane] != upstream.sizes[lane]).then_some(stated.sizes[lane])
            }),
            wait_before_drop_us: (stated.wait_before_drop_us != upstream.wait_before_drop_us)
                .then_some(stated.wait_before_drop_us),
            max_wait_before_drop_fragments_us: (stated.max_wait_before_drop_fragments_us
                != upstream.max_wait_before_drop_fragments_us)
                .then_some(stated.max_wait_before_drop_fragments_us),
            wait_before_close_us: (stated.wait_before_close_us != upstream.wait_before_close_us)
                .then_some(stated.wait_before_close_us),
        }
    }

    /// `model` with each stated key laid over it.
    pub fn over(self, mut model: TxQueueConf) -> TxQueueConf {
        for (size, stated) in model.sizes.iter_mut().zip(self.sizes) {
            if let Some(stated) = stated {
                *size = stated;
            }
        }
        if let Some(batching) = self.batching {
            model.batching = batching;
        }
        if let Some(limit_us) = self.batching_time_limit_us {
            model.batching_time_limit_us = limit_us;
        }
        if let Some(allocation) = self.allocation {
            model.allocation = allocation;
        }
        if let Some(wait_us) = self.wait_before_drop_us {
            model.wait_before_drop_us = wait_us;
        }
        if let Some(wait_us) = self.max_wait_before_drop_fragments_us {
            model.max_wait_before_drop_fragments_us = wait_us;
        }
        if let Some(wait_us) = self.wait_before_close_us {
            model.wait_before_close_us = wait_us;
        }
        model
    }
}

/// What a configuration document means for an open. See the module documentation.
#[derive(Debug)]
pub struct OpenPlan {
    /// The role the node dials as. The roles are a set at run time (a peer that lists endpoints
    /// both listens and dials); this is the one the dial phase and the defaults are read for.
    pub role: WhatAmI,
    /// What the engine the plan was read for carries ([`EngineBuild::CARRIES`]): the reading
    /// refused what it does not, and the questions asked of the plan after it (which node it opens
    /// as, what it describes) answer for the same engine.
    pub carries: EngineCarries,
    /// The unicast endpoints dialled, each on its own schedule.
    pub connect: SecretEndpoints,
    /// The unicast endpoints bound.
    pub listen: SecretEndpoints,
    /// The multicast groups joined, each one face to every member beside the unicast ones.
    pub groups: Vec<GroupJoin>,
    /// How the dial keeps trying.
    pub dial: DialPhase,
    /// What an endpoint that cannot be bound does to the open.
    pub listen_phase: ListenPhase,
    /// The batch size the session ADVERTISES: `transport/link/tx/batch_size`, which the peer's own
    /// is negotiated down against (the smaller wins) and a frame past which is sent as fragments.
    /// A config that states none is zenoh's default.
    pub batch_size: u16,
    /// The lease the session ADVERTISES, in milliseconds: `transport/link/tx/lease`, the one its
    /// groups' Joins already carried. A config that states none is zenoh's default.
    pub lease_ms: u64,
    /// How often the session's keepalive speaks on an idle link: `transport/link/tx/keep_alive`
    /// keepalives in the session's own lease, as upstream divides it. A config that states none
    /// is zenoh's default.
    pub keep_alive: KeepAliveConf,
    /// The width of the sequence numbers the session advertises, unicast and in a group's Join:
    /// `transport/link/tx/sequence_number_resolution` when the document states a width other than
    /// upstream's 32 bits, and the build's `sn-resolution` policy, 32 bits unless it states
    /// another, when it does not.
    pub sn_resolution: SnResolution,
    /// How long an inbound link gets to complete its handshake and how many get it at once:
    /// `transport/unicast/accept_timeout` and `accept_pending`. A config that states none is
    /// upstream's ten seconds and a hundred.
    pub accept: AcceptBounds,
    /// What the session's links rejoin from fragments: `transport/link/rx/max_message_size`. A
    /// config that states none is zenoh's default.
    pub link_rx: LinkRxConf,
    /// The mode the FIFOs of a `unixpipe/` link are made with where its locator states no
    /// `file_mask`: `transport/link/unixpipe/file_access_mask`, which upstream renders into the
    /// configuration of every unixpipe endpoint
    /// (`io/zenoh-links/zenoh-link-unixpipe/src/unix/mod.rs` @ `properties.push((config::FILE_ACCESS_MASK, &file_access_mask_));`).
    /// `None` when the document states none, which leaves the engine's own mode; a build without
    /// the link refuses the key (`OpenRefusal::LinkNotInBuild`).
    pub unixpipe_file_mask: Option<u32>,
    /// The transmit-queue keys the document states away from upstream's defaults, laid over the
    /// ABI's transmit model when the plan becomes the open's arguments.
    pub tx_queue: StatedTxQueue,
    /// What the links offer at the handshake, without shared memory.
    pub offer: SessionOffer,
    /// The most links the node holds to one peer: `transport/unicast/max_links`, upstream's one
    /// unless the document states another (the reader refuses none). Above one each link runs the
    /// multilink extension, as upstream's open and accept do when the count is above one; an
    /// engine that holds one link to a peer and makes nothing of the count reads only that.
    pub max_links: usize,
    /// The most unicast sessions the node holds at once, `transport/unicast/max_sessions`, when
    /// the document states a count other than upstream's default; `None` leaves the engine its
    /// own bound. A document rendered from a whole configuration states every key at its
    /// default, so upstream's own count there is no instruction.
    pub max_sessions: Option<usize>,
    /// The `transport/shared_memory` keys. Facts about the document; whether they reach the
    /// handshake offer and the groups' transports is the build's, stated by the ABI that opens
    /// it, and the session's own provider is built from them by the ABI that has one.
    pub shm: ShmKeys,
    /// The identity the document states for the session, if it states one.
    pub zid: Option<ConfiguredZid>,
    /// R3064 -- the clock map the document means. Read off the ingest and not the node config,
    /// because only the ingest knows whether the key was NAMED: the field reads `false` for a
    /// document that never mentioned it, and a router's own default is on.
    pub timestamping: TimestampingEnabled,
    /// Whether the node drops a Put whose timestamp its clock refuses as too far ahead, rather
    /// than stamping it again: `timestamping/drop_future_timestamp`, a single node-scoped value
    /// upstream reads once (`zenoh/src/net/routing/dispatcher/tables.rs` @
    /// `unwrap_or_default!(config.timestamping().drop_future_timestamp());`), `false` when the
    /// document states none.
    pub drop_future_timestamp: bool,
    /// What the session does with multicast scouting, or `None` when it does not scout, which a
    /// session of an engine without scouting ([`EngineCarries::scout`]) never does.
    pub scouting: Option<ScoutingPlan>,
    /// How the session gossips, or `None` when it does not, which a session of an engine without
    /// gossip ([`EngineCarries::gossip`]) never does.
    pub gossip: Option<GossipPolicy>,
    /// The authentication the node states, which the open builds the node's methods from.
    pub auth: Option<AuthStatement>,
    /// The traffic policy the node states, which the open builds the node's interceptors from.
    pub policy: PolicyStatement,
    /// The prefix every key the session publishes carries on the wire and every key it receives
    /// is relative to: the `namespace` of the document. A text that is a key expression a prefix
    /// can be is what [`Self::resolve`] lets through, and a build without `routing-namespace` has
    /// no decorator to install it with and refuses a document that states one
    /// ([`OpenRefusal::Namespace`]); so a plan that carries one is one the build can carry out.
    pub namespace: Option<String>,
    /// How the node keeps its south apart: the subregions of `gateway/south`, or the preset that
    /// places a remote by its role alone. Carried out by a node that forwards between its faces
    /// (an engine that carries [`EngineCarries::router_node`]); the registry of faces has
    /// no south to partition.
    pub gateway_south: SouthPartition,
    /// The certificate material for the `tls/` and `quic/` links.
    pub tls: CapiTlsConfig,
    /// The files of that material the open did not read, under the `tls-material-at-link`
    /// policy, for the link made of each to fail when it is made.
    pub tls_unread: TlsUnread,
    /// The material of each endpoint whose `#` config states TLS keys of its own, laid over
    /// [`Self::tls`] ([`EndpointMaterial`]): those of [`Self::connect`], then of [`Self::listen`].
    pub endpoint_tls: Vec<EndpointMaterial>,
    /// The files [`Self::resolve`] read for the material above and for the authentication, in the
    /// order of their keys: what the open asks of the file system, and cannot go on without, since
    /// an unreadable one is refused (`crate::open_facilities`).
    pub read_files: Vec<String>,
    /// The keys the document states that the engine does not act on, sorted: the leaves the
    /// reader reports ignored, whether or not the value is the default. What an open does about
    /// them is its client's (see [`KeyState`]).
    pub ignored: Vec<String>,
    /// What the session applies itself above its links ([`session_defaults_of`]), which the open
    /// carries into the session for every ABI that publishes through it to read.
    pub session: SessionDefaults,
    /// The snapshot of the policies the open resolved ([`resolve_policy`]), handed to every
    /// machine the open makes: the sessions of the registry or the node, their links and their
    /// faces. A machine reads a policy here and never from the build.
    pub session_policy: SessionPolicy,
    /// The snapshot of the session limits the open resolved ([`resolve_snapshot`]), handed to
    /// the same machines as [`Self::session_policy`]: a table reads its bound here and never from
    /// the build.
    pub session_limits: SessionLimits,
    /// The snapshot of the node's runtime limits the open resolved ([`resolve_snapshot`]),
    /// handed to the machines of the node the open runs: the directory of the locators it dials
    /// from reads its bound here and never from the build.
    pub runtime_limits: RuntimeLimits,
    /// What the document's `zext/limits` states of the machines the process holds apart from any
    /// session, already lent under the build's values; the open holds the process to it
    /// ([`Self::admit_process_limits`]).
    pub process_limits: ProcessStatement,
    /// The admin space the document enables (`adminspace/enabled`), or `None` when it does not,
    /// upstream's default. What hosts it is the engine's to decide: one that hosts none refuses a
    /// plan that carries one.
    pub admin_space: Option<AdminSpaceStatement>,
    /// The kernel buffers of every `tcp/` and every `tls/` link's socket:
    /// `transport/link/{tcp,tls}/{so_rcvbuf,so_sndbuf}`, which upstream renders into the
    /// configuration of every endpoint of the kind (`io/zenoh-links/zenoh-link-tcp/src/utils.rs` @
    /// `ps.push((TCP_SO_RCV_BUF, &rx_buffer_size));`), and an endpoint's own keys lie over. A size
    /// the document does not state is `None`, the kernel's own. None for an engine that does not
    /// give them ([`EngineCarries::link_socket_buffers`]), whose plan reports the stated keys among
    /// [`Self::ignored`] instead.
    pub link_socket_buffers: LinkSocketBuffers,
    /// The keys every transport of the node counts payloads under, in the document's order:
    /// `stats/filters`, each filter's `key`. Empty for a document that states none, upstream's
    /// default, and for an engine that does not install them
    /// ([`EngineCarries::stats_filters`]), whose plan reports the stated key among
    /// [`Self::ignored`] instead.
    pub stats_filters: Vec<String>,
    /// How long a current interest, the session's own or one its node sent on, waits for its end:
    /// `routing/interests/timeout`, upstream's ten seconds for a document that states none.
    /// `None` for a plan read from no document, and for an engine that does not act on the key
    /// ([`EngineCarries::interest_timeout`]), whose plan reports it among [`Self::ignored`]
    /// instead.
    pub interest_timeout: Option<std::time::Duration>,
    /// The weight the node's links to other routers carry in their graph, in the document's order:
    /// `routing/router/linkstate/transport_weights`. A router named twice is here as the document
    /// states it: upstream refuses it where a node makes the graph and nowhere else, so the engine
    /// that makes one does ([`OpenRefusal::RepeatedLinkWeight`]). Empty for a document that states
    /// none and for an engine that weighs no link ([`EngineCarries::link_weights`]), whose plan
    /// reports the key among [`Self::ignored`] instead.
    pub link_weights: Vec<TransportWeight>,
}

/// What an admin space is opened under, read off the document that enables it: what upstream's
/// runtime reads off its configuration when it starts one (`zenoh/src/net/runtime/mod.rs` @
/// `let start_admin_space = *config.adminspace.enabled();`) and at each query.
#[derive(Clone, PartialEq, Eq)]
pub struct AdminSpaceStatement {
    /// `adminspace/permissions/read`: whether a query is answered at all.
    pub read: bool,
    /// `adminspace/permissions/write`: whether a write under the space's `config/**` is applied.
    pub write: bool,
    /// The document's `metadata` as JSON, `null` when it states none, which the root document
    /// of the space reports.
    pub metadata_json: String,
    /// The document as JSON without its secrets ([`shown_document`]), which the space's `config`
    /// leg reports.
    pub config_json: String,
    /// The document as it was read, its secrets among it: what a write under `config/**` changes.
    pub document: Json5Value,
}

/// The document is shown by the length of what a query is answered with, and nothing of the one
/// that holds its secrets.
impl std::fmt::Debug for AdminSpaceStatement {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self {
            read,
            write,
            metadata_json,
            config_json,
            document: _,
        } = self;
        f.debug_struct("AdminSpaceStatement")
            .field("read", read)
            .field("write", write)
            .field("metadata_json", metadata_json)
            .field(
                "config_json",
                &format_args!("<{} bytes>", config_json.len()),
            )
            .finish_non_exhaustive()
    }
}

impl AdminSpaceStatement {
    /// The statement of what `ingest` read from `document`, when it enables an admin space: when
    /// it states `adminspace/enabled` true. The reader keeps the permissions of a block that
    /// states them without the flag, which upstream leaves off (`enabled` defaults to false).
    fn of(ingest: &ZenohConfigIngest, document: Option<&str>) -> Option<Self> {
        if !ingest.named.contains(&"adminspace/enabled") {
            return None;
        }
        let node = &ingest.config;
        let permissions = node.adminspace?;
        // A statement of no document is the empty one.
        let document = document
            .and_then(|text| wz_session_core::json5::parse(text).ok())
            .unwrap_or_else(|| Json5Value::Object(Vec::new()));
        Some(Self {
            read: permissions.read,
            write: permissions.write,
            metadata_json: metadata_json_of(node),
            config_json: shown_document(&document).to_json_text(),
            document,
        })
    }

    /// What `document` states of an admin space that already stands, once a write under the
    /// space's `config/**` made it: the reader's verdict on the whole document, so a write the
    /// reader refuses is refused as the open would refuse the document. The permissions are read
    /// whatever the document says of `adminspace/enabled`, which upstream reads only when the
    /// runtime starts (`zenoh/src/net/runtime/mod.rs` @
    /// `let start_admin_space = *config.adminspace.enabled();`) and never again.
    pub fn of_written(document: Json5Value) -> Result<Self, ConfigIngestError> {
        let ingest = ZenohNodeConfig::from_json5(&document.to_json5_text())?;
        Ok(Self {
            read: ingest.adminspace_permissions.read,
            write: ingest.adminspace_permissions.write,
            metadata_json: metadata_json_of(&ingest.config),
            config_json: shown_document(&document).to_json_text(),
            document,
        })
    }
}

/// The `metadata` a document states, as the root document of the space reports it: the value in
/// the bytes upstream writes it in
/// ([`to_upstream_value_json_text`](Json5Value::to_upstream_value_json_text)), `null` when the
/// document states none. The reader refuses a `metadata` that text does not exist for
/// ([`ConfigIngestError::UnreadableNumber`]), so none is left out here.
fn metadata_json_of(node: &ZenohNodeConfig) -> String {
    node.metadata
        .as_ref()
        .and_then(|value| value.to_upstream_value_json_text().ok())
        .unwrap_or_else(|| String::from("null"))
}

/// The policies and the limits an open from `node` (the document the open read, or `None` when
/// it read none) by an ABI that stands in for `original` runs under: the one place the open of an
/// [`OpenPlan`] decides them. The snapshots the document's `zext` member resolved to when the
/// reader read it ([`ZenohNodeConfig::policies`]), each value no layer stated being that
/// original's own ([`Resolved::over_original`]), so a document with no such member, or no
/// document, opens as `original` does. A member the reader refused never reaches here: the open
/// is refused with [`OpenRefusal::Policies`].
pub fn resolve_snapshot(node: Option<&ZenohNodeConfig>, original: Original) -> Resolved {
    match node {
        Some(node) => node.policies.over_original(original),
        None => Resolved::unchanged(SessionPolicy::of_original(original)),
    }
}

/// The policies of [`resolve_snapshot`] alone.
pub fn resolve_policy(node: Option<&ZenohNodeConfig>, original: Original) -> SessionPolicy {
    resolve_snapshot(node, original).policy
}

impl OpenPlan {
    /// Whether a peer opened with this plan can run as a forwarding node
    /// (an engine's open as a node, [`NodeRole::Peer`]): it
    /// accepts sessions, which is what makes it a node others route through, and asks nothing
    /// of the node that it does not carry (a multicast group, a listener that is bound after the
    /// open). A peer that scouts and keeps its south apart (`gateway/south` names subregions) is a
    /// node too: it is the gateway of the nodes that find it, and the node carries the scouting
    /// that dials what it finds. So is one that accepts no session
    /// and keeps its south apart, which dials the remotes it places in it. A peer that scouts and
    /// keeps no south apart fits no node, and is the registry of faces the other roles are, which
    /// does not forward between its faces.
    pub fn peer_fits_node(&self) -> bool {
        let scouts = self.scouting.as_ref().is_some_and(|plan| plan.scouts());
        let a_gateway = matches!(self.gateway_south, SouthPartition::Custom(_));
        // A peer that keeps a south apart is a node whether or not it accepts a session: the
        // remotes it dials are placed by the partition as the ones that dial it are, so it has a
        // south to keep apart on the links it opens itself. A peer that keeps none is a node
        // only as the node others route through, which is one that accepts sessions.
        //
        // A listener that cannot be bound is a failed open here; one that is bound later, when
        // `listen/exit_on_failure` is off, is the registry's to serve.
        (!self.listen.is_empty() || a_gateway)
            && self.groups.is_empty()
            && (!scouts || a_gateway)
            && self.listen_phase.policy.exit_on_failure
    }

    /// Whether a client opened with this plan can run as a forwarding node
    /// (an engine's open as a node, [`NodeRole::Client`]):
    /// it keeps a south apart (`gateway/south` names subregions) and is told where its router is,
    /// so that it scouts for no one. It is the gateway of the nodes that find it when it accepts
    /// sessions, and when it accepts none it dials the remotes it places in its south, as the peer
    /// that keeps a south does ([`Self::peer_fits_node`]). A client that fits no node is the
    /// registry of faces, which has no south to keep apart.
    pub fn client_fits_node(&self) -> bool {
        !self.connect.is_empty()
            && self.groups.is_empty()
            && matches!(self.gateway_south, SouthPartition::Custom(_))
            && self.listen_phase.policy.exit_on_failure
    }

    /// The node `role` is opened as when this plan keeps its south apart (`gateway/south` names
    /// subregions), which only a node places a remote by: a router always, a peer or a client
    /// where [`Self::peer_fits_node`] or [`Self::client_fits_node`] say so. `None` for a plan that
    /// keeps no south apart, which every surface opens as it opened it before, for a shape that
    /// fits no node, and for an engine that carries no node ([`EngineCarries::router_node`]).
    pub fn node_for_south(&self, role: WhatAmI) -> Option<NodeRole> {
        if !self.carries.router_node || !matches!(self.gateway_south, SouthPartition::Custom(_)) {
            return None;
        }
        match role {
            WhatAmI::Router => Some(NodeRole::Router),
            WhatAmI::Peer => self.peer_fits_node().then_some(NodeRole::Peer),
            WhatAmI::Client => self.client_fits_node().then_some(NodeRole::Client),
        }
    }

    /// The node `role` is opened as by a surface that opens every router as one: a router is the
    /// router data plane whatever it holds (a router that forwards nothing is not what
    /// `mode: "router"` asks for), and a peer or a client is one where it keeps a south apart
    /// ([`Self::node_for_south`]). `None` for an engine that carries no node.
    pub fn node_role(&self, role: WhatAmI) -> Option<NodeRole> {
        match role {
            WhatAmI::Router => self.carries.router_node.then_some(NodeRole::Router),
            WhatAmI::Peer | WhatAmI::Client => self.node_for_south(role),
        }
    }

    /// Whether the south this plan keeps apart is carried out when `role` is opened by a caller
    /// that can run a node (`can_run_a_node`) or one that cannot.
    ///
    /// The preset places a remote by its role alone, which every open does. Subregions are a
    /// partition only a node holds (`gateway/south`, [`Self::gateway_south`]): a router is always
    /// one, a peer or a client is one where [`Self::peer_fits_node`] or [`Self::client_fits_node`]
    /// say so, and an engine that carries no node has none ([`Self::node_for_south`]). The one
    /// place that decides this, for every surface that opens a plan.
    pub fn carries_south(&self, role: WhatAmI, can_run_a_node: bool) -> bool {
        if !matches!(self.gateway_south, SouthPartition::Custom(_)) {
            return true;
        }
        can_run_a_node && self.node_for_south(role).is_some()
    }

    /// Refuse a plan whose south is not carried out ([`Self::carries_south`]), by the key's name:
    /// stating subregions that nothing places a remote by is not the default the key has, and the
    /// open does not run as if it had not been stated.
    pub fn refuse_uncarried_south(
        &self,
        role: WhatAmI,
        can_run_a_node: bool,
    ) -> Result<(), OpenRefusal> {
        if self.carries_south(role, can_run_a_node) {
            Ok(())
        } else {
            Err(OpenRefusal::GatewayNotCarried)
        }
    }

    /// Read the document for the role `role` (see [`dial_role`]) and the endpoints the caller
    /// stated, and refuse what the open of the engine `E` cannot carry out: what `E` does not
    /// carry ([`EngineBuild::CARRIES`]) is refused by the key that asks for it, and the code that
    /// refuses it, like the code that reads what `E` does carry, is in `E`'s build alone.
    ///
    /// `document` is the document as nested json5 with the role's `mode` stated, or `None` when
    /// the caller could not render one; a document the reader refuses is the same as none, and is
    /// reported as [`OpenRefusal::DocumentUnreadable`] after every refusal that needs no document.
    ///
    /// The policies and the limits the plan runs under are [`resolve_snapshot`]'s for the
    /// original the opening ABI stands in for, `original`; a caller that has resolved its own
    /// snapshots opens with [`Self::resolve_under`].
    pub fn resolve<E: EngineBuild>(
        role: WhatAmI,
        stated: StatedEndpoints,
        document: Option<&str>,
        original: Original,
    ) -> Result<Self, OpenRefusal> {
        Self::resolve_under::<E>(role, stated, document, |node| {
            resolve_snapshot(node, original)
        })
    }

    /// [`Self::resolve`], with the policies and the session limits the plan runs under taken from
    /// what `snapshot_of` makes of the document the reader parsed (`None` when it parsed none).
    pub fn resolve_under<E: EngineBuild>(
        role: WhatAmI,
        stated: StatedEndpoints,
        document: Option<&str>,
        snapshot_of: impl FnOnce(Option<&ZenohNodeConfig>) -> Resolved,
    ) -> Result<Self, OpenRefusal> {
        let ingest = match document.map(ZenohNodeConfig::from_json5) {
            Some(Ok(ingest)) => Some(ingest),
            // An instruction to a key whose reader this build was made without: refused for what
            // it asks, where a build with the reader and not the mechanism refuses it.
            Some(Err(ConfigIngestError::NotInBuild { path, .. })) => {
                return Err(refusal_of_unbuilt_key(path))
            }
            // The policies the document states for the session, refused: what the session would
            // run under is not known, so nothing else about the open is decided.
            Some(Err(ConfigIngestError::PoliciesRefused { .. })) => {
                return Err(OpenRefusal::Policies)
            }
            // The document's own connect list, longer than the limits it states admit.
            Some(Err(ConfigIngestError::ConnectPastLimit { .. })) => {
                return Err(OpenRefusal::ConnectPastLimit)
            }
            Some(Err(_)) | None => None,
        };
        let StatedEndpoints { connect, listen } = stated;
        let listen = listen_endpoints(listen, ingest.as_ref(), role);
        let timestamping = ingest.as_ref().map_or_else(
            TimestampingEnabled::default,
            ZenohConfigIngest::timestamping_enabled,
        );
        let ignored = ingest.as_ref().map_or_else(Vec::new, |ingest| {
            let mut ignored = ingest.ignored.clone();
            ignored.extend(
                ingest
                    .named
                    .iter()
                    .filter(|key| {
                        NODE_KEYS_THE_ENGINE_DOES_NOT_ACT_ON.contains(key)
                            || engine_key_state::<E>(key) == Some(KeyState::Unmapped)
                    })
                    .map(|key| String::from(*key)),
            );
            ignored.sort_unstable();
            ignored
        });
        let admin_space = ingest
            .as_ref()
            .and_then(|ingest| AdminSpaceStatement::of(ingest, document));
        let node = ingest.map(|ingest| ingest.config);
        let snapshot = snapshot_of(node.as_ref());
        let session_policy = snapshot.policy;
        // The width of the sequence numbers the sessions offer, unicast and in a group's Join:
        // `transport/link/tx/sequence_number_resolution` when the document states a width other
        // than upstream's, the open's `sn-resolution` policy otherwise. A document rendered from
        // a whole configuration states every key at its default, so upstream's own width there is
        // no instruction, and the policy stands.
        let upstream_width = ZenohNodeConfig::default().sn_resolution;
        let sn_resolution = match node.as_ref().map(|node| node.sn_resolution) {
            Some(stated) if stated != upstream_width => stated,
            _ => session_policy.sn_resolution(),
        };
        let namespace_text = node.as_ref().and_then(|node| node.namespace.clone());
        // How the node keeps its south apart (`gateway/south`): the preset unless the document
        // states subregions.
        let gateway_south = node
            .as_ref()
            .map_or(SouthPartition::Auto, |node| node.gateway_south.clone());
        let batch_size = node
            .as_ref()
            .map_or(DEFAULT_BATCH_SIZE, |node| node.batch_size);
        let lease_ms = node.as_ref().map_or(DEFAULT_LEASE_MS, |node| node.lease_ms);
        let keep_alive = node.as_ref().map_or(KeepAliveConf::ZENOH, |node| {
            KeepAliveConf::new(node.keep_alive)
        });
        let link_rx = node
            .as_ref()
            .map_or_else(LinkRxConf::default, |node| node.link_rx);
        let unixpipe_file_mask = node
            .as_ref()
            .and_then(|node| node.unixpipe_file_access_mask);
        let tx_queue = node
            .as_ref()
            .map_or_else(StatedTxQueue::default, StatedTxQueue::of);
        let accept = node
            .as_ref()
            .map_or_else(AcceptBounds::default, |node| AcceptBounds {
                timeout_ms: node.accept_timeout_ms,
                pending: node.accept_pending,
            });
        let dial = node.as_ref().map(|node| dial_phase(node, role));
        // R3076 -- what an endpoint that cannot be bound does to the open (`listen/exit_on_failure`
        // for this node's role, true when the document says nothing, as upstream's default is),
        // and R3089 -- how long and how often it is tried (`listen/timeout_ms`, `listen/retry`).
        let listen_phase = node.as_ref().map_or(ListenPhase::SHIPPED, listen_phase_of);

        // The authentication and the traffic policy the config asks the node to hold. Decided
        // before anything is bound or dialled: a config that names a security mechanism this open
        // cannot hold must not become a node that runs without it.
        let (auth, policy) = match node.as_ref().map(node_security_of::<E>).transpose()? {
            Some((auth, policy)) => (auth, policy),
            None => (None, PolicyStatement::default()),
        };
        // The certificate material the config names for the `tls/` and `quic/` links, refused
        // like a credential file when it cannot be read, or kept unread for its link where the
        // session's policy reads it there.
        let at_link = session_policy.tls_material_at_link();
        let (mut tls, tls_unread) = match node
            .as_ref()
            .map(|node| tls_of::<E>(node, at_link))
            .transpose()
        {
            Ok(tls) => tls.unwrap_or_default(),
            Err(_) => return Err(OpenRefusal::TlsMaterial),
        };
        // Whether a dial refuses roots that hold no certificate, as zenoh-pico's does and zenoh's
        // does not.
        tls.refuse_empty_roots = session_policy.tls_empty_roots_refused();
        let mut read_files = node
            .as_ref()
            .map_or_else(Vec::new, files_read_by_resolve::<E>);

        // The id this config STATES for its session, if it states one. Read off the node the
        // reader already parsed, so a config's `id` is one value whether it arrived by an insert,
        // by a document or from a file, and the session stands on it: `z_info_zid` reports it and
        // the INIT carries it, which is what upstream's runtime does with the same key.
        //
        // The insert doors refuse text zenoh refuses, as upstream's do, so an unparsable `id`
        // cannot be in a config those built. It is refused here as well, rather than met with a
        // fresh random id, because a config that named an identity and got another would be the
        // silent fallback this crate refuses everywhere else.
        let zid = match node.as_ref().and_then(|node| node.id.as_deref()) {
            None => None,
            Some(text) => match ConfiguredZid::from_zenoh_text(text) {
                Some(zid) => Some(zid),
                None => return Err(OpenRefusal::ZenohId),
            },
        };

        // Decided before anything else about the open, as upstream decides it when the transport
        // manager is built — before a single endpoint is looked at. A config the reader refused
        // has no offer to derive; the `dial` check below refuses that open.
        let offer = match node.as_ref().map(session_offer).transpose()? {
            Some(offer) => offer,
            None => SessionOffer::universal(),
        };
        let max_links = node.as_ref().map_or(1, |node| node.max_links);
        let upstream_sessions = ZenohNodeConfig::default().max_sessions;
        let max_sessions = node
            .as_ref()
            .map(|node| node.max_sessions)
            .filter(|stated| *stated != upstream_sessions);
        let drop_future_timestamp = node.as_ref().is_some_and(|node| node.drop_future_timestamp);

        // What the session does with multicast scouting: look for the nodes it should connect to
        // when its config says to. A group the config names that this host cannot scout on is
        // refused here, as zenoh refuses an address it cannot parse.
        //
        // R3070 -- before this a config that left scouting on and stated no endpoint was refused,
        // which is every config a program writes without `-e`.
        let scouting = if E::CARRIES.scout {
            match node
                .as_ref()
                .map(|node| ScoutingPlan::resolve(node, role))
                .transpose()
            {
                // What the engine does not carry of a node's scouting is what the document is read
                // without: a peer that looks for nobody, a node that answers nobody.
                Ok(plan) => plan.flatten().map(|mut plan| {
                    plan.answers &= E::CARRIES.scout_answer;
                    if !E::CARRIES.scout_autoconnect && role != WhatAmI::Client {
                        plan.matcher = WhatAmIMatcher::empty();
                    }
                    plan
                }),
                Err(_) => return Err(OpenRefusal::Scouting),
            }
        } else {
            None
        };
        // Whether the session looks for a node to connect to. An engine without scouting does not.
        let scouts = scouting.as_ref().is_some_and(ScoutingPlan::scouts);
        // An engine without the peer role is the client's: it dials the endpoints it is told of
        // (or finds its router, where it scouts), and a listener or a role other than the
        // client's is refused here and not run as a client it was not asked to be.
        if !E::CARRIES.peer && (!listen.is_empty() || role != WhatAmI::Client) {
            return Err(OpenRefusal::RoleNotInBuild);
        }
        // An engine without a clock, so a config that enables one for this role is refused here
        // and not run with the stamping it asked for silently dropped.
        if !E::CARRIES.timestamping && timestamping.get(role) {
            return Err(OpenRefusal::TimestampingNotInBuild);
        }
        // The namespace the session prefixes its keys with, or the refusal of a document that
        // states one this open cannot carry out: an engine without the decorator has none to
        // install, and a text that is not a plain key expression is no prefix. Neither is run as
        // a session that states no namespace.
        if let Some(text) = &namespace_text {
            if !E::CARRIES.namespace {
                return Err(OpenRefusal::Namespace);
            }
            OwnedNonWildKeyExpr::new(text).map_err(|_| OpenRefusal::Namespace)?;
        }
        let namespace = namespace_text;

        // How the session gossips, from the four `scouting/gossip` keys a C session reads, or
        // nothing when its config turns gossip off. A client has no gossip to configure (it is
        // no peer hat), so its rows are not read. A config whose target for this node's role
        // names `client` fails the OPEN, as the real library's does with `-4`
        // (`"client" is not allowed as gossip target`); it is not a config the reader refuses.
        //
        // R3075 -- before this the session gossiped under the shipped policy whatever the
        // config said.
        // An engine without gossip has no policy to hold, and refuses a document that states
        // one rather than drop it.
        let gossip = if role == WhatAmI::Client {
            None
        } else if !E::CARRIES.gossip {
            if node.as_ref().is_some_and(states_gossip) {
                return Err(OpenRefusal::GossipNotInBuild);
            }
            None
        } else {
            match node.as_ref().map_or_else(
                || Ok(Some(GossipPolicy::shipped(role))),
                |node| GossipPolicy::resolve(node, role),
            ) {
                Ok(policy) => policy,
                Err(_) => return Err(OpenRefusal::GossipTarget),
            }
        };

        // A config that states no endpoint to DIAL. Measured on the real library: a client with
        // nothing to dial and nothing to scout for fails its open whether or not it states a
        // listener (zenoh's `start_client` bails "No peer specified and multicast scouting
        // deactivated!"), and a peer or router opens, ALONE when it has nothing to listen on
        // either, delivering to its own subscribers. A client that does scout looks for the first
        // node it can open to and fails after `scouting/timeout` if there is none.
        //
        // R3067 -- a config stating both a listener and a dial is a peer that does both, and is
        // opened as one: the roles are a set, and the engine's open runs each.
        if connect.is_empty() && role == WhatAmI::Client && !scouts {
            return Err(OpenRefusal::NothingToDial);
        }
        // Checked after the refusals above so a config that states no endpoint keeps answering
        // what it always did.
        let Some(dial) = dial else {
            return Err(OpenRefusal::DocumentUnreadable);
        };

        // Open-debt item 913 — the multicast groups among the endpoints, as zenoh's runtime
        // sorts them. A listened group is a multicast transport, in every role
        // (`io/zenoh-transport/src/manager.rs` @ `self.add_listener_multicast(endpoint).await`).
        // A peer or a router dials a group on the arm of its endpoint
        // (`zenoh/src/net/runtime/orchestrator.rs` @
        // `async fn connect_peers_multiply_links(&self, peers: &[EndPoints]) -> ZResult<()> {`):
        // an arm that tries once and goes on opens it as a unicast transport, which fails, and
        // goes on without it; one that fails the open on its endpoint fails it; one that retries
        // in the background refuses it (`bail!("Forbidden multicast endpoint in connect list!")`).
        // A client tries it as a unicast link it never establishes, so it opens only when another
        // endpoint does: a client with nothing else to dial fails the open, and one with something
        // else dials that.
        let (listen, group_endpoints): (Vec<String>, Vec<String>) = listen
            .into_iter()
            .partition(|endpoint| !names_a_group(endpoint));
        // The key governs a multicast transport, so a node that joins no group has nothing to
        // compress; one that joins a group on an engine without the lz4 wrap is refused.
        if !E::CARRIES.multicast_compression
            && !group_endpoints.is_empty()
            && node.as_ref().is_some_and(|node| node.multicast_compression)
        {
            return Err(OpenRefusal::MulticastCompressionNotInBuild);
        }
        let connect = if connect.iter().any(|endpoint| names_a_group(endpoint)) {
            if role != WhatAmI::Client {
                connect
                    .into_iter()
                    .filter_map(|endpoint| {
                        if !names_a_group(&endpoint) {
                            return Some(Ok(endpoint));
                        }
                        let arm =
                            crate::startup_phase::endpoint_policy(dial.policy, &endpoint).arm(
                                crate::startup_phase::endpoint_schedule(dial.schedule, &endpoint),
                            );
                        match arm {
                            crate::startup_phase::PhaseArm::OnceThenSkip => None,
                            _ => Some(Err(OpenRefusal::GroupInConnect)),
                        }
                    })
                    .collect::<Result<SecretEndpoints, OpenRefusal>>()?
            } else {
                let dialable: SecretEndpoints = connect
                    .into_iter()
                    .filter(|endpoint| !names_a_group(endpoint))
                    .collect();
                if dialable.is_empty() {
                    return Err(OpenRefusal::NoDialableEndpoint);
                }
                dialable
            }
        } else {
            connect
        };
        // The list to dial, whoever stated it, is held to the node's runtime limits.
        if admit_connect_list(connect.len(), &snapshot.limits.runtime).is_err() {
            return Err(OpenRefusal::ConnectPastLimit);
        }
        let process_limits = ProcessStatement::of(&snapshot.limits).map_err(|refused| {
            OpenRefusal::ProcessLimitOverBuild {
                limit: refused.limit,
            }
        })?;
        // `transport/link/protocols`, when the document states it, is the whitelist of the
        // unicast links the node makes: an endpoint to listen on or dial whose protocol it leaves
        // out is refused, as upstream refuses it when it makes the link manager. A group is a
        // multicast transport, which this list does not govern.
        if let Some(protocols) = node.as_ref().and_then(|node| node.link_protocols.as_ref()) {
            let left_out = |endpoint: &String| {
                let protocol = endpoint.split('/').next().unwrap_or_default();
                !protocols.iter().any(|allowed| allowed == protocol)
            };
            if listen.iter().chain(connect.iter()).any(left_out) {
                return Err(OpenRefusal::UnsupportedProtocol);
            }
        }
        // A build without `multicast-transport` is handed the groups all the same, and its open
        // refuses them, rather than binding a group as a unicast port.
        let shm = node.as_ref().map_or(
            ShmKeys {
                enabled: false,
                transport_optimization: false,
                pool_size: 0,
            },
            |node| ShmKeys {
                enabled: node.shared_memory,
                transport_optimization: node.shm_transport_optimization,
                pool_size: node.shm_pool_size,
            },
        );
        let groups = node.as_ref().map_or_else(Vec::new, |node| {
            let profile = zenoh_group_profile(node, batch_size, sn_resolution);
            // zenoh announces each subscriber on the groups it holds, on every target but
            // Windows, where the announcement is compiled out (`#[cfg(not(windows))]` above
            // `zenoh/src/net/routing/hat/peer/pubsub.rs` @
            // `if we have a multicast group, we use it to propagate subscribers to upstream gateways.`).
            let declarations = if cfg!(windows) {
                GroupDeclarations::None
            } else {
                GroupDeclarations::Subscribers
            };
            group_endpoints
                .into_iter()
                .enumerate()
                .map(|(index, endpoint)| GroupJoin {
                    endpoint,
                    profile,
                    // The calling build decides whether the transports are reported as
                    // shared-memory ones, among its choices of the open.
                    is_shm: node.shared_memory,
                    declarations,
                    // The group's place among the groups of the listen list, as the session
                    // joins them.
                    slot: wz_session_core::link_restriction::LinkSlot::group(index),
                    loopback: None,
                })
                .collect()
        });
        let session = node
            .as_ref()
            .map(session_defaults_of)
            .transpose()?
            .unwrap_or_default();
        let link_socket_buffers = match &node {
            Some(node) if E::CARRIES.link_socket_buffers => node.link_socket_buffers,
            _ => LinkSocketBuffers::default(),
        };
        let stats_filters = match &node {
            Some(node) if E::CARRIES.stats_filters => node.stats_filters.clone(),
            _ => Vec::new(),
        };
        let interest_timeout = match &node {
            Some(node) if E::CARRIES.interest_timeout => Some(std::time::Duration::from_millis(
                node.interests_timeout_ms.unwrap_or(INTERESTS_TIMEOUT_MS),
            )),
            _ => None,
        };
        let link_weights = match &node {
            Some(node) if E::CARRIES.link_weights => node.router_transport_weights.clone(),
            _ => Vec::new(),
        };

        // The material each `tls/` and `quic/` endpoint's own keys state, laid over the session's and
        // read as the session's is: a file that cannot be read refuses the open unless it is read
        // at the link, and so does a value the reading of the keys refuses.
        let (endpoint_tls, endpoint_files) =
            endpoint_material_of::<E>(&tls, &tls_unread, &connect, &listen, at_link)
                .map_err(|_| OpenRefusal::TlsMaterial)?;
        read_files.extend(endpoint_files);

        Ok(Self {
            role,
            carries: E::CARRIES,
            connect,
            listen: listen.into(),
            groups,
            dial,
            listen_phase,
            batch_size,
            lease_ms,
            keep_alive,
            sn_resolution,
            accept,
            link_rx,
            unixpipe_file_mask,
            tx_queue,
            offer,
            max_links,
            max_sessions,
            shm,
            zid,
            timestamping,
            drop_future_timestamp,
            scouting,
            gossip,
            auth,
            policy,
            namespace,
            gateway_south,
            tls,
            tls_unread,
            endpoint_tls,
            read_files,
            ignored,
            session,
            session_policy,
            session_limits: snapshot.limits.session,
            runtime_limits: snapshot.limits.runtime,
            process_limits,
            admin_space,
            link_socket_buffers,
            stats_filters,
            interest_timeout,
            link_weights,
        })
    }

    /// Hold the process to what the document states of the limits of its machines, before the
    /// open binds or dials anything: the one snapshot of the process's runtime
    /// (`wz_session_core::process_limits`) takes the stated rows while no machine of the process has
    /// been made, and once one has, an open that states the rows it was made under, or none,
    /// proceeds and one that states others is refused ([`OpenRefusal::ProcessLimitsTaken`]). A
    /// reading of the plan that opens nothing (`config-verdict`) does not call it.
    pub fn admit_process_limits(&self) -> Result<(), OpenRefusal> {
        use wz_session_core::process_limits::snapshot::{self, StateRefused};

        if self.process_limits.is_empty() {
            return Ok(());
        }
        match snapshot::agree(&self.process_limits) {
            Ok(_) => Ok(()),
            Err(StateRefused::Taken) => Err(OpenRefusal::ProcessLimitsTaken),
            Err(StateRefused::Limit(refused)) => Err(OpenRefusal::ProcessLimitOverBuild {
                limit: refused.limit,
            }),
        }
    }

    /// A description of the plan that holds no secret: what the document decided, one fact per
    /// line, in a form a test can hold as a golden. Credentials and certificate material appear
    /// only as whether they are held.
    pub fn describe(&self) -> String {
        use std::fmt::Write as _;
        let mut out = String::new();
        let mut line = |text: String| {
            out.push_str(&text);
            out.push('\n');
        };
        line(format!("role: {:?}", self.role));
        line(format!("connect: {:?}", self.connect));
        line(format!("listen: {:?}", self.listen));
        let groups: Vec<String> = self
            .groups
            .iter()
            .map(|group| {
                format!(
                    "{} {:?} shm={} {:?}",
                    group.endpoint, group.profile, group.is_shm, group.declarations
                )
            })
            .collect();
        line(format!("groups: {groups:?}"));
        line(format!("dial: {:?}", self.dial));
        line(format!("listen_phase: {:?}", self.listen_phase));
        line(format!("batch_size: {}", self.batch_size));
        line(format!("lease_ms: {}", self.lease_ms));
        line(format!(
            "keep_alive: {} per lease",
            self.keep_alive.per_lease
        ));
        line(format!(
            "accept: {}ms, {} pending",
            self.accept.timeout_ms, self.accept.pending
        ));
        line(format!(
            "max_message_size: {}",
            self.link_rx.max_message_size
        ));
        // The three facts of the offer a document decides, and not its `Debug`: a build that carries
        // the shared-memory protocols adds a list of them to the type, and a description that held
        // the list would differ with the features it is built with.
        line(format!(
            "offer: mode={:?} compression={} shm={}",
            self.offer.mode, self.offer.compression, self.offer.shm
        ));
        line(format!("shm: {:?}", self.shm));
        line(format!("zid: {:?}", self.zid));
        line(format!("timestamping: {:?}", self.timestamping));
        if self.carries.scout {
            line(format!("scouting: {:?}", self.scouting));
        }
        line(format!("gossip: {:?}", self.gossip));
        line(format!("auth: {}", held(self.auth.is_some())));
        line(format!("policy: {}", held(!self.policy.is_inert())));
        let _ = write!(
            out,
            "tls: root_ca={} listen_certificate={} listen_private_key={}",
            held(self.tls.root_ca_pem.is_some()),
            held(self.tls.listen_cert_pem.is_some()),
            held(self.tls.listen_key_pem.is_some()),
        );
        out
    }
}

/// `held` / `none`, for [`OpenPlan::describe`].
const fn held(present: bool) -> &'static str {
    if present {
        "held"
    } else {
        "none"
    }
}

/// Whether `node` states the gossip on: `scouting/gossip/enabled` true, or another of its keys
/// stated where `enabled` is not turned off.
fn states_gossip(node: &ZenohNodeConfig) -> bool {
    match node.scout_gossip_enabled {
        Some(enabled) => enabled,
        None => {
            node.scout_gossip_target.is_some()
                || node.scout_gossip_autoconnect.is_some()
                || node.scout_gossip_autoconnect_strategy.is_some()
                || node.scout_gossip_multihop.is_some()
        }
    }
}

#[cfg(test)]
mod document_tests;

#[cfg(test)]
mod tests {
    use super::*;

    /// An engine that carries everything.
    pub(super) enum Everything {}

    impl EngineBuild for Everything {
        const CARRIES: EngineCarries = EngineCarries::EVERYTHING;
    }

    /// An engine that carries nothing: a client that dials what it is told.
    enum Nothing {}

    impl EngineBuild for Nothing {
        const CARRIES: EngineCarries = EngineCarries::NOTHING;
    }

    /// An engine that carries everything but a node.
    #[cfg(feature = "routing-router-hat")]
    enum NoNode {}

    #[cfg(feature = "routing-router-hat")]
    impl EngineBuild for NoNode {
        const CARRIES: EngineCarries = EngineCarries {
            router_node: false,
            ..EngineCarries::EVERYTHING
        };
    }

    /// An engine that carries everything but the peer role.
    enum NoPeer {}

    impl EngineBuild for NoPeer {
        const CARRIES: EngineCarries = EngineCarries {
            peer: false,
            ..EngineCarries::EVERYTHING
        };
    }

    /// An engine that carries everything but a clock.
    enum NoClock {}

    impl EngineBuild for NoClock {
        const CARRIES: EngineCarries = EngineCarries {
            timestamping: false,
            ..EngineCarries::EVERYTHING
        };
    }

    /// An engine that carries everything but the compression of a group's batches.
    enum NoGroupCompression {}

    impl EngineBuild for NoGroupCompression {
        const CARRIES: EngineCarries = EngineCarries {
            multicast_compression: false,
            ..EngineCarries::EVERYTHING
        };
    }

    /// An engine that carries everything but links that read their material where each is made.
    #[cfg(any(feature = "transport-link-tls", feature = "transport-link-quic"))]
    enum NoTlsAtLink {}

    #[cfg(any(feature = "transport-link-tls", feature = "transport-link-quic"))]
    impl EngineBuild for NoTlsAtLink {
        const CARRIES: EngineCarries = EngineCarries {
            tls_at_link: false,
            ..EngineCarries::EVERYTHING
        };
    }

    /// An engine that carries everything but the close of a link at its peer's expiry.
    #[cfg(any(feature = "transport-link-tls", feature = "transport-link-quic"))]
    enum NoLinkExpiry {}

    #[cfg(any(feature = "transport-link-tls", feature = "transport-link-quic"))]
    impl EngineBuild for NoLinkExpiry {
        const CARRIES: EngineCarries = EngineCarries {
            link_expiry: false,
            ..EngineCarries::EVERYTHING
        };
    }

    /// An engine whose peers use their scouting group for nothing, and whose clients look for their
    /// node on it, as zenoh-pico's do.
    enum NoPeerScouting {}

    impl EngineBuild for NoPeerScouting {
        const CARRIES: EngineCarries = EngineCarries {
            scout_answer: false,
            scout_autoconnect: false,
            ..EngineCarries::EVERYTHING
        };
    }

    /// An engine that carries everything but gossip.
    enum NoGossip {}

    impl EngineBuild for NoGossip {
        const CARRIES: EngineCarries = EngineCarries {
            gossip: false,
            ..EngineCarries::EVERYTHING
        };
    }

    const OFF: &str = "scouting: { multicast: { enabled: false } }";
    const DIAL: &str = "tcp/127.0.0.1:1";
    const BIND: &str = "tcp/127.0.0.1:0";
    const GROUP: &str = "udp/224.0.0.224:7446#iface=lo";

    /// The node a config document reads as, through the one reader an open uses.
    pub(super) fn node_of(document: &str) -> ZenohNodeConfig {
        ZenohNodeConfig::from_json5(document)
            .expect("the document is one the reader accepts")
            .config
    }

    /// The plan the engine `E` reads `document` into as `role`, with `connect` and `listen`
    /// stated by the caller.
    pub(super) fn plan_of<E: EngineBuild>(
        role: WhatAmI,
        connect: &[&str],
        listen: &[&str],
        document: &str,
    ) -> Result<OpenPlan, OpenRefusal> {
        let own = |list: &[&str]| list.iter().map(|text| (*text).to_owned()).collect();
        OpenPlan::resolve::<E>(
            role,
            StatedEndpoints {
                connect: own(connect),
                listen: own(listen),
            },
            Some(document),
            Original::ZenohC,
        )
    }

    /// The refusal a document meets on the engine `E`, for a document that must be refused.
    pub(super) fn refusal_of<E: EngineBuild>(
        role: WhatAmI,
        connect: &[&str],
        listen: &[&str],
        document: &str,
    ) -> OpenRefusal {
        match plan_of::<E>(role, connect, listen, document) {
            Ok(plan) => panic!("{document} opened: {}", plan.describe()),
            Err(refusal) => refusal,
        }
    }

    /// The offer for a config document, read by the one reader an open uses.
    fn offer_for(document: &str) -> Result<SessionOffer, OpenRefusal> {
        session_offer(&node_of(document))
    }

    /// A peer's or a router's connect treats a group on the arm its endpoint runs on, as zenoh's
    /// `connect_peers_multiply_links` does: an arm that tries once and goes on without the
    /// endpoint (`connect/timeout_ms: 0` with `exit_on_failure` off) opens it as a unicast
    /// transport, which fails (`io/zenoh-transport/src/unicast/manager.rs` @
    /// `"Can not open a unicast transport with a multicast endpoint: {}."`), and goes on without it;
    /// an arm that fails the open on it fails the open, and one that retries in the background is
    /// refused (`zenoh/src/net/runtime/orchestrator.rs` @
    /// `bail!("Forbidden multicast endpoint in connect list!")`). Turned red by a group refused
    /// whatever its arm.
    #[test]
    fn a_group_to_dial_is_refused_only_where_its_arm_ends_the_open() {
        let doc = |connect: &str| {
            format!(r#"{{ scouting: {{ multicast: {{ enabled: false }} }}, connect: {connect} }}"#)
        };
        let skips = doc("{ timeout_ms: 0 }");
        let fails = doc("{ timeout_ms: 0, exit_on_failure: true }");
        let retries_then_fails = doc("{ timeout_ms: 1000, exit_on_failure: true }");
        let background = doc("{}");
        let tail_fails = format!("{GROUP};exit_on_failure=true");
        for role in [WhatAmI::Peer, WhatAmI::Router] {
            let plan = plan_of::<Everything>(role, &[GROUP, "tcp/127.0.0.1:1"], &[], &skips)
                .unwrap_or_else(|refused| panic!("{role:?}: {refused:?}"));
            assert_eq!(plan.connect, ["tcp/127.0.0.1:1"], "{role:?}");
            let alone = plan_of::<Everything>(role, &[GROUP], &[], &skips)
                .unwrap_or_else(|refused| panic!("{role:?}: {refused:?}"));
            assert!(alone.connect.is_empty(), "{role:?}");
            for (document, connect) in [
                (&fails, GROUP),
                (&retries_then_fails, GROUP),
                (&background, GROUP),
                (&skips, tail_fails.as_str()),
            ] {
                assert_eq!(
                    refusal_of::<Everything>(role, &[connect], &[], document),
                    OpenRefusal::GroupInConnect,
                    "{role:?} {connect} {document}"
                );
            }
        }
    }

    /// A key of a link kind's socket buffers is acted on by an engine that gives the buffers and
    /// by no other: it is `Mapped` for the engine that does (the CONTROL), and for one that does
    /// not it is `Unmapped` and among the plan's ignored keys, so an open that refuses what it
    /// does not act on refuses it. Turned red by `engine_acts_on` answering for a key whatever the
    /// engine, or by `resolve` leaving such a key out of `ignored`.
    #[test]
    fn a_link_kinds_key_is_acted_on_only_by_an_engine_that_carries_it() {
        const BUFFER: &str = "transport/link/tcp/so_rcvbuf";
        let reach = SessionReach::default();
        assert!(engine_acts_on::<Everything>(BUFFER), "CONTROL");
        assert_eq!(
            key_state::<Everything>(BUFFER, reach),
            Some(KeyState::Mapped)
        );
        for key in [
            BUFFER,
            "transport/link/tcp/so_sndbuf",
            "transport/link/tls/so_rcvbuf",
            "transport/link/tls/so_sndbuf",
        ] {
            assert!(engine_acts_on::<Everything>(key), "{key}");
            assert!(!engine_acts_on::<Nothing>(key), "{key}");
            assert_eq!(
                key_state::<Nothing>(key, reach),
                Some(KeyState::Unmapped),
                "{key}"
            );
        }
        assert!(engine_acts_on::<Nothing>("connect/timeout_ms"));
        let ignored = |document: &str| {
            plan_of::<Nothing>(WhatAmI::Client, &[DIAL], &[], document)
                .expect("a plan")
                .ignored
        };
        let stated = format!(
            "{{ {OFF}, transport: {{ link: {{ tcp: {{ so_rcvbuf: 4096, so_sndbuf: 8192 }} }} }} }}"
        );
        assert!(ignored(&format!("{{ {OFF} }}")).is_empty(), "CONTROL");
        assert_eq!(ignored(&stated), [BUFFER, "transport/link/tcp/so_sndbuf"]);
        let everything =
            plan_of::<Everything>(WhatAmI::Client, &[DIAL], &[], &stated).expect("a plan");
        assert!(everything.ignored.is_empty(), "{:?}", everything.ignored);
    }

    /// `stats/filters` reaches the plan of an engine that installs them, in the document's order,
    /// and is reported among the ignored keys of one that does not, whose plan holds none. The
    /// CONTROL is a document that states none, whose plan holds none either way. Turned red by a
    /// plan that carries the filters for an engine that does not install them, or reports them
    /// ignored by one that does.
    #[cfg(feature = "transport-stats")]
    #[test]
    fn the_stats_filters_reach_the_plan_of_an_engine_that_installs_them() {
        const FILTERS: &str = "stats/filters";
        let stated = format!(
            r#"{{ {OFF}, stats: {{ filters: [{{ key: "home/**" }}, {{ key: "garden/*" }}] }} }}"#
        );
        let silent = format!("{{ {OFF} }}");
        let carried =
            plan_of::<Everything>(WhatAmI::Client, &[DIAL], &[], &stated).expect("a plan");
        assert_eq!(carried.stats_filters, ["home/**", "garden/*"]);
        assert!(
            !carried.ignored.iter().any(|key| key == FILTERS),
            "{:?}",
            carried.ignored
        );
        assert_eq!(engine_key_state::<Everything>(FILTERS), None);
        let dropped = plan_of::<Nothing>(WhatAmI::Client, &[DIAL], &[], &stated).expect("a plan");
        assert!(
            dropped.stats_filters.is_empty(),
            "{:?}",
            dropped.stats_filters
        );
        assert!(
            dropped.ignored.iter().any(|key| key == FILTERS),
            "{:?}",
            dropped.ignored
        );
        assert_eq!(
            engine_key_state::<Nothing>(FILTERS),
            Some(KeyState::Unmapped)
        );
        for silent_plan in [
            plan_of::<Everything>(WhatAmI::Client, &[DIAL], &[], &silent),
            plan_of::<Nothing>(WhatAmI::Client, &[DIAL], &[], &silent),
        ] {
            assert!(
                silent_plan.expect("a plan").stats_filters.is_empty(),
                "CONTROL"
            );
        }
    }

    /// The plan carries the socket buffers a document states for its `tcp/` and `tls/` links,
    /// each kind its own, as the layer of its kind (`LinkSocketBuffers::tcp`, `tls`), and none
    /// when the document states none (the CONTROL) or the engine gives none. Turned red by
    /// `resolve` leaving them out, crossing the two kinds or holding them for an engine that
    /// reports them ignored, or by a kind's layer that reads a send buffer as a receive one.
    #[test]
    fn the_plan_carries_the_documents_link_socket_buffers() {
        use wz_session_core::locator_grammar::StreamBuffers;

        let plan = |document: &str| {
            plan_of::<Everything>(WhatAmI::Client, &[DIAL], &[], document).expect("a plan")
        };
        let unstated = plan(&format!("{{ {OFF} }}"));
        assert_eq!(
            unstated.link_socket_buffers,
            LinkSocketBuffers::default(),
            "CONTROL"
        );
        let stated = format!(
            "{{ {OFF}, transport: {{ link: {{ tcp: {{ so_rcvbuf: 4096, so_sndbuf: 8192 }} }} }} }}"
        );
        let tcp = plan(&stated);
        assert_eq!(
            tcp.link_socket_buffers,
            LinkSocketBuffers {
                tcp_so_rcvbuf: Some(4096),
                tcp_so_sndbuf: Some(8192),
                ..LinkSocketBuffers::default()
            }
        );
        assert_eq!(
            tcp.link_socket_buffers.tcp(),
            StreamBuffers {
                send: Some(8192),
                receive: Some(4096),
            }
        );
        assert_eq!(tcp.link_socket_buffers.tls(), StreamBuffers::NONE);
        let unsized_ = plan_of::<Nothing>(WhatAmI::Client, &[DIAL], &[], &stated)
            .expect("a key an engine does not act on is reported, not refused, by the plan");
        assert_eq!(unsized_.link_socket_buffers, LinkSocketBuffers::default());
        // A build without the `tls/` link refuses its keys, so only a build with it plans them.
        #[cfg(feature = "transport-link-tls")]
        {
            let tls = plan(&format!(
                "{{ {OFF}, transport: {{ link: {{ tls: {{ so_rcvbuf: 16384 }} }} }} }}"
            ));
            assert_eq!(
                tls.link_socket_buffers,
                LinkSocketBuffers {
                    tls_so_rcvbuf: Some(16384),
                    ..LinkSocketBuffers::default()
                }
            );
            assert_eq!(
                tls.link_socket_buffers.tls(),
                StreamBuffers {
                    send: None,
                    receive: Some(16384),
                }
            );
        }
    }

    /// The plan holds what the engine it was read for carries, and answers for it.
    #[test]
    fn the_plan_holds_what_its_engine_carries() {
        let document = format!("{{ {OFF} }}");
        let full = plan_of::<Everything>(WhatAmI::Client, &[DIAL], &[], &document)
            .expect("a client with an endpoint opens");
        assert_eq!(full.carries, EngineCarries::EVERYTHING);
        let bare = plan_of::<Nothing>(WhatAmI::Client, &[DIAL], &[], &document)
            .expect("a client with an endpoint opens on any engine");
        assert_eq!(bare.carries, EngineCarries::NOTHING);
        // The description names the scouting of an engine that scouts, and of no other.
        assert!(
            full.describe().contains("\nscouting: "),
            "{}",
            full.describe()
        );
        assert!(!bare.describe().contains("scouting"), "{}", bare.describe());
    }

    /// A router asked of a build that carries no node is refused by the role's key, and a build
    /// with one, or any other role, passes. Turned red by a router that opens without a node.
    #[test]
    fn a_router_is_refused_by_a_build_that_carries_no_node() {
        assert_eq!(
            refuse_unrouted_router(WhatAmI::Router, false),
            Err(OpenRefusal::RoleNotInBuild)
        );
        assert!(OpenRefusal::RoleNotInBuild
            .key()
            .split(", ")
            .any(|key| key == "mode"));
        // CONTROL: a build with a node opens the router, and no build is refused another role.
        assert_eq!(refuse_unrouted_router(WhatAmI::Router, true), Ok(()));
        for role in [WhatAmI::Peer, WhatAmI::Client] {
            for carries_node in [false, true] {
                assert_eq!(
                    refuse_unrouted_router(role, carries_node),
                    Ok(()),
                    "{role:?}"
                );
            }
        }
    }

    /// An engine without the peer role dials as a client when the document names no mode, and
    /// refuses a listener and every other role by their keys; one with it dials as a peer.
    #[test]
    fn an_engine_without_the_peer_role_is_a_client_and_refuses_the_others() {
        assert_eq!(dial_role::<Nothing>(None), WhatAmI::Client);
        assert_eq!(dial_role::<Everything>(None), WhatAmI::Peer);
        // A mode the document names is read as such, and refused by the plan.
        assert_eq!(dial_role::<Nothing>(Some("router")), WhatAmI::Router);
        let off = format!("{{ {OFF} }}");
        assert_eq!(
            refusal_of::<Nothing>(WhatAmI::Client, &[], &[BIND], &off),
            OpenRefusal::RoleNotInBuild
        );
        assert_eq!(
            refusal_of::<Nothing>(WhatAmI::Peer, &[DIAL], &[], &off),
            OpenRefusal::RoleNotInBuild
        );
        assert_eq!(OpenRefusal::RoleNotInBuild.key(), "mode, listen/endpoints");
        // CONTROL: the same documents open on an engine with the role.
        assert!(plan_of::<Everything>(WhatAmI::Client, &[DIAL], &[BIND], &off).is_ok());
        assert!(plan_of::<Everything>(WhatAmI::Peer, &[DIAL], &[], &off).is_ok());
    }

    /// A router stamps its samples unless its document says otherwise, so an engine without a
    /// clock refuses a router's document by the key, and opens a client's, whose default is off.
    #[test]
    fn an_engine_without_a_clock_refuses_the_stamping_a_role_has() {
        let router = format!(r#"{{ mode: "router", {OFF} }}"#);
        assert_eq!(
            refusal_of::<NoClock>(WhatAmI::Router, &[], &[BIND], &router),
            OpenRefusal::TimestampingNotInBuild
        );
        assert!(plan_of::<Everything>(WhatAmI::Router, &[], &[BIND], &router).is_ok());
        let client = format!("{{ {OFF} }}");
        assert!(plan_of::<NoClock>(WhatAmI::Client, &[DIAL], &[], &client).is_ok());
    }

    /// A `namespace` reaches the plan on an engine with the decorator, and is refused by its key
    /// on one without it, whatever the text; a text that is no prefix is refused on either.
    #[test]
    fn a_namespace_is_carried_or_refused_by_the_engine() {
        let with = |namespace: &str| format!("{{ {OFF}, namespace: {namespace} }}");
        let plan = plan_of::<Everything>(WhatAmI::Client, &[DIAL], &[], &with(r#""demo/ns""#))
            .expect("a plain key expression is a prefix");
        assert_eq!(plan.namespace.as_deref(), Some("demo/ns"));
        assert_eq!(
            refusal_of::<Everything>(WhatAmI::Client, &[DIAL], &[], &with(r#""demo/*""#)),
            OpenRefusal::Namespace
        );
        assert_eq!(
            refusal_of::<Nothing>(WhatAmI::Client, &[DIAL], &[], &with(r#""demo/ns""#)),
            OpenRefusal::Namespace
        );
        // CONTROL: no namespace opens on an engine without the decorator.
        let none = plan_of::<Nothing>(WhatAmI::Client, &[DIAL], &[], &format!("{{ {OFF} }}"))
            .expect("a document with no namespace opens");
        assert_eq!(none.namespace, None);
    }

    /// The admin space reaches the plan when the document enables it, with the permissions and
    /// the metadata it states; a document that leaves it off, or states its permissions without
    /// enabling it, carries none.
    #[test]
    fn the_admin_space_a_document_enables_reaches_the_plan() {
        let with = |admin: &str| format!("{{ {OFF}, {admin} }}");
        let plan = plan_of::<Everything>(
            WhatAmI::Client,
            &[DIAL],
            &[],
            &with(
                r#"adminspace: { enabled: true, permissions: { read: false, write: true } },
                     metadata: { name: "n1" }"#,
            ),
        )
        .expect("an enabled admin space opens");
        let space = plan.admin_space.expect("the document enables it");
        assert!(!space.read);
        assert!(space.write);
        assert_eq!(space.metadata_json, r#"{"name":"n1"}"#);
        assert!(
            space.config_json.contains(r#""adminspace""#),
            "{}",
            space.config_json
        );
        // Unstated permissions are upstream's: read on, write off; unstated metadata is null.
        let plain = plan_of::<Everything>(
            WhatAmI::Client,
            &[DIAL],
            &[],
            &with("adminspace: { enabled: true }"),
        )
        .expect("opens");
        let space = plain.admin_space.expect("the document enables it");
        assert!(space.read);
        assert!(!space.write);
        assert_eq!(space.metadata_json, "null");
        for off in [
            "adminspace: { enabled: false }",
            "adminspace: { permissions: { read: true } }",
            "metadata: { name: \"n1\" }",
        ] {
            let plan =
                plan_of::<Everything>(WhatAmI::Client, &[DIAL], &[], &with(off)).expect("opens");
            assert_eq!(plan.admin_space, None, "{off}");
        }
    }

    /// A written document states its permissions and metadata whatever it says of
    /// `adminspace/enabled`, reports itself whole as the `config` leg, and is refused when the
    /// reader refuses it. Turned red by an `of_written` that reads the permissions only of an
    /// enabled space, or that states a document the reader did not read.
    #[test]
    fn a_written_admin_space_document_is_read_whole_by_the_reader() {
        let parsed = |text: &str| wz_session_core::json5::parse(text).expect("json5");
        let written = parsed(
            r#"{ adminspace: { enabled: false, permissions: { read: false, write: true } },
                 metadata: { name: "n2" } }"#,
        );
        let space = AdminSpaceStatement::of_written(written.clone()).expect("the reader takes it");
        assert!(!space.read);
        assert!(space.write);
        assert_eq!(space.metadata_json, r#"{"name":"n2"}"#);
        assert_eq!(space.config_json, written.to_json_text());
        assert_eq!(space.document, written);
        // Unstated permissions are upstream's, read on and write off; unstated metadata is null.
        // The document is the reporter's to read and no print's.
        assert!(
            !format!("{space:?}").contains(space.config_json.as_str()),
            "{space:?}"
        );

        // A secret is held for the next write and reported to no query. Turned red by a
        // `config_json` of the document as it was read.
        let keyed = parsed(r#"{ connect: { endpoints: ["tls/h:1#psk=0badc0de"] } }"#);
        let space = AdminSpaceStatement::of_written(keyed.clone()).expect("the reader takes it");
        assert_eq!(
            space.config_json,
            r#"{"connect":{"endpoints":["tls/h:1#psk=<8 bytes>"]}}"#
        );
        assert_eq!(space.document, keyed);
        assert!(!format!("{space:?}").contains("0badc0de"), "{space:?}");

        let plain = AdminSpaceStatement::of_written(parsed("{}")).expect("an empty document");
        assert!(plain.read);
        assert!(!plain.write);
        assert_eq!(plain.metadata_json, "null");
        assert!(matches!(
            AdminSpaceStatement::of_written(parsed("{ no_such: { key: 1 } }")),
            Err(ConfigIngestError::UnknownKey { .. })
        ));
    }

    /// The root document of an admin space reports `metadata` as upstream writes the value it
    /// holds, from the document of the open and from a written one alike: the keys sorted, the
    /// last of a repeated key kept, each number as the reader took it. A number upstream's reader
    /// takes for none is refused by the key. Turned red by a statement that hands on the
    /// document's own spelling of the value.
    #[test]
    fn the_metadata_of_an_admin_space_is_the_value_as_upstream_writes_it() {
        let stated = r#"metadata: { name: 'strawberry', floor: 1.50, at: { y: 2, b: 0x10 },
                                   floor: 1e3, location: "Penny Lane" }"#;
        let upstreams =
            r#"{"at":{"b":16,"y":2},"floor":1000.0,"location":"Penny Lane","name":"strawberry"}"#;
        let plan = plan_of::<Everything>(
            WhatAmI::Client,
            &[DIAL],
            &[],
            &format!("{{ {OFF}, adminspace: {{ enabled: true }}, {stated} }}"),
        )
        .expect("opens");
        let space = plan.admin_space.expect("the document enables it");
        assert_eq!(space.metadata_json, upstreams);
        let parsed = |text: &str| wz_session_core::json5::parse(text).expect("json5");
        let written = AdminSpaceStatement::of_written(parsed(&format!("{{ {stated} }}")))
            .expect("the reader takes it");
        assert_eq!(written.metadata_json, upstreams);
        assert!(matches!(
            AdminSpaceStatement::of_written(parsed("{ metadata: { big: 0x100000000 } }")),
            Err(ConfigIngestError::UnreadableNumber {
                path: "metadata",
                ..
            })
        ));
    }

    /// A node that joins a group with its compression on is refused by an engine without the
    /// wrap, and carried by one with it; a node that joins no group opens on either.
    #[test]
    fn a_compressing_group_is_carried_or_refused_by_the_engine() {
        let router =
            r#"{ mode: "router", transport: { multicast: { compression: { enabled: true } } } }"#;
        assert_eq!(
            refusal_of::<NoGroupCompression>(WhatAmI::Router, &[], &[GROUP], router),
            OpenRefusal::MulticastCompressionNotInBuild
        );
        let plan = plan_of::<Everything>(WhatAmI::Router, &[], &[GROUP], router).expect("opens");
        assert!(plan.groups[0].profile.compression);
        assert!(plan_of::<NoGroupCompression>(WhatAmI::Router, &[], &[BIND], router).is_ok());
    }

    /// Each group of the listen list is named in a set of links by the group slot of its place
    /// among the list's groups, whatever unicast entries lie between them, and takes the
    /// session's loopback. Red when the plan numbers the groups by their place in the whole list.
    #[test]
    fn each_listened_group_takes_the_slot_of_its_place_among_the_groups() {
        use wz_session_core::link_restriction::LinkSlot;
        let second = "udp/239.10.0.1:7450#iface=lo";
        let plan =
            plan_of::<Everything>(WhatAmI::Peer, &[], &[GROUP, BIND, second], "{}").expect("opens");
        let slots: Vec<_> = plan
            .groups
            .iter()
            .map(|group| (group.endpoint.as_str(), group.slot, group.loopback))
            .collect();
        assert_eq!(
            slots,
            [
                (GROUP, LinkSlot::group(0), None),
                (second, LinkSlot::group(1), None),
            ]
        );
    }

    /// An engine without gossip holds no gossip policy, and one with it holds the shipped one
    /// for a peer.
    #[test]
    fn an_engine_without_gossip_holds_no_policy() {
        let off = format!("{{ {OFF} }}");
        let peer = |plan: Result<OpenPlan, OpenRefusal>| plan.expect("a peer opens").gossip;
        assert!(peer(plan_of::<NoGossip>(WhatAmI::Peer, &[DIAL], &[], &off)).is_none());
        assert!(peer(plan_of::<Everything>(WhatAmI::Peer, &[DIAL], &[], &off)).is_some());
    }

    /// An engine without gossip refuses a peer's document that states gossip on, by its key, and
    /// opens one that turns it off or that a client reads; one with gossip opens all three.
    /// Turned red by a stated gossip dropped in silence, or a refusal of a document that turned
    /// it off.
    #[test]
    fn an_engine_without_gossip_refuses_a_document_that_states_it() {
        let on = format!("{{ {OFF}, scouting: {{ gossip: {{ enabled: true }} }} }}");
        let multihop = format!("{{ {OFF}, scouting: {{ gossip: {{ multihop: true }} }} }}");
        let off =
            format!("{{ {OFF}, scouting: {{ gossip: {{ enabled: false, multihop: true }} }} }}");
        for document in [&on, &multihop] {
            assert_eq!(
                refusal_of::<NoGossip>(WhatAmI::Peer, &[DIAL], &[], document),
                OpenRefusal::GossipNotInBuild
            );
            assert!(plan_of::<Everything>(WhatAmI::Peer, &[DIAL], &[], document).is_ok());
            assert!(plan_of::<NoGossip>(WhatAmI::Client, &[DIAL], &[], document).is_ok());
        }
        assert!(plan_of::<NoGossip>(WhatAmI::Peer, &[DIAL], &[], &off).is_ok());
        assert_eq!(OpenRefusal::GossipNotInBuild.key(), "scouting/gossip");
    }

    /// A peer's plan read for an engine whose peers use their group for nothing looks for nobody and
    /// answers nobody, whatever its document says, and opens with nothing to dial as a peer alone
    /// does; a client's still looks for its node. The CONTROL is the same documents on an engine
    /// that carries both. The two keys a peer's plan then holds nothing of are inert. Turned red by
    /// `resolve` leaving what the engine does not carry in the plan, or taking a client's lookup
    /// out with a peer's.
    #[test]
    fn a_peers_scouting_the_engine_does_not_carry_is_no_part_of_its_plan() {
        let stated = r#"{ scouting: { multicast: { enabled: true, listen: true,
            autoconnect: ["router", "peer"] } } }"#;
        let scouting = |plan: Result<OpenPlan, OpenRefusal>| {
            plan.expect("a plan")
                .scouting
                .map(|plan| (plan.scouts(), plan.answers))
        };
        for role in [WhatAmI::Peer, WhatAmI::Router] {
            let listen: &[&str] = &[BIND];
            assert_eq!(
                scouting(plan_of::<Everything>(role, &[], listen, stated)),
                Some((true, true)),
                "CONTROL: {role:?}"
            );
            assert_eq!(
                scouting(plan_of::<NoPeerScouting>(role, &[], listen, stated)),
                Some((false, false)),
                "{role:?}"
            );
        }
        assert_eq!(
            scouting(plan_of::<NoPeerScouting>(WhatAmI::Client, &[], &[], stated)),
            Some((true, false))
        );
        for key in [
            "scouting/multicast/listen",
            "scouting/multicast/autoconnect",
            "scouting/multicast/autoconnect_strategy",
        ] {
            assert_eq!(engine_key_state::<Everything>(key), None, "CONTROL: {key}");
            assert_eq!(
                engine_key_state::<NoPeerScouting>(key),
                Some(KeyState::Inert),
                "{key}"
            );
        }
        assert_eq!(
            engine_key_state::<NoPeerScouting>("scouting/multicast/address"),
            None
        );
        assert_eq!(
            mapped_keys_the_plan_does_not_read::<NoPeerScouting>(SessionReach::default(), &[]),
            mapped_keys_the_plan_does_not_read::<Everything>(SessionReach::default(), &[]),
            "a key the engine leaves out is inert, not mapped and unread"
        );
    }

    /// An engine without scouting holds no scouting plan, so a client with nothing to dial has
    /// no way to find its router and is refused.
    #[test]
    fn an_engine_without_scouting_holds_no_plan() {
        let on = "{ scouting: { multicast: { enabled: true } } }";
        let plan = plan_of::<Nothing>(WhatAmI::Client, &[DIAL], &[], on).expect("a client opens");
        assert!(plan.scouting.is_none());
        assert_eq!(
            refusal_of::<Nothing>(WhatAmI::Client, &[], &[], on),
            OpenRefusal::NothingToDial
        );
        let plan =
            plan_of::<Everything>(WhatAmI::Client, &[], &[], on).expect("a client that scouts");
        assert!(plan.scouting.is_some_and(|plan| plan.scouts()));
    }

    /// An engine with neither certificate-bearing link reads none of the files the document names
    /// for them; one with a link that reads them at the open reads them, and refuses one it cannot
    /// read.
    #[cfg(any(feature = "transport-link-tls", feature = "transport-link-quic"))]
    #[test]
    fn an_engine_without_a_tls_link_reads_no_certificate() {
        let missing = std::path::Path::new("/nonexistent/wz-tls-ca.pem");
        let document = tls_document("root_ca_certificate", missing);
        let plan = plan_of::<Nothing>(WhatAmI::Client, &[DIAL], &[], &document)
            .expect("no certificate is read");
        assert!(plan.tls.root_ca_pem.is_none());
        assert!(plan.read_files.is_empty(), "{:?}", plan.read_files);
        assert_eq!(
            refusal_of::<NoTlsAtLink>(WhatAmI::Client, &[DIAL], &[], &document),
            OpenRefusal::TlsMaterial
        );
    }

    /// An engine without an authentication method refuses a document that states one of its keys.
    #[test]
    fn an_engine_without_a_method_refuses_its_keys() {
        for document in [
            r#"{ transport: { auth: { usrpwd: { user: "someone", password: "secret" } } } }"#,
            r#"{ transport: { auth: { pubkey: { public_key_file: "/nonexistent/wz-pub.pem" } } } }"#,
        ] {
            assert_eq!(
                node_security_of::<Nothing>(&node_of(document)).err(),
                Some(OpenRefusal::Security),
                "{document}"
            );
        }
        // CONTROL: a document with neither opens on the same engine.
        assert!(node_security_of::<Nothing>(&node_of("{}")).is_ok());
    }

    /// An engine without the interceptors refuses a document that states a traffic policy, as
    /// security, whether or not the reader was built to read it; a disabled access control is no
    /// policy.
    #[test]
    fn an_engine_without_the_interceptors_refuses_a_stated_policy() {
        for document in [
            r#"{ low_pass_filter: [ { messages: ["put"], key_exprs: ["a/**"], size_limit: 4 } ] }"#,
            r#"{ access_control: { enabled: true, default_permission: "deny" } }"#,
        ] {
            assert_eq!(
                refusal_of::<Nothing>(WhatAmI::Client, &[DIAL], &[], document),
                OpenRefusal::Security,
                "{document}"
            );
            // The reader of this build reads it: the engine is what refuses it.
            if let Ok(ingest) = ZenohNodeConfig::from_json5(document) {
                assert_eq!(
                    node_security_of::<Nothing>(&ingest.config).err(),
                    Some(OpenRefusal::Security),
                    "{document}"
                );
            }
        }
        let disabled = r#"{ access_control: { enabled: false, default_permission: "deny" } }"#;
        assert!(node_security_of::<Nothing>(&node_of(disabled)).is_ok());
    }

    /// A session's shared-memory subsystem is made by an engine that carries the transport, and
    /// by no other, whatever the session reaches.
    #[test]
    fn the_shared_memory_mode_is_mapped_only_on_an_engine_with_the_transport() {
        let reach = SessionReach {
            shared_memory: true,
            ..SessionReach::default()
        };
        const MODE: &str = "transport/shared_memory/mode";
        assert_eq!(
            session_key_state::<Everything>(MODE, reach),
            Some(KeyState::Mapped)
        );
        assert_eq!(
            session_key_state::<Nothing>(MODE, reach),
            Some(KeyState::Unmapped)
        );
        assert_eq!(key_state::<Nothing>(MODE, reach), Some(KeyState::Unmapped));
    }

    /// A south kept apart is carried by a node, and an engine without one has none: it opens no
    /// role as a node and refuses the south by its key, where one with a node carries it. Read by
    /// a reader with the region hats, which a reader without them refuses by the key first.
    #[cfg(feature = "routing-router-hat")]
    #[test]
    fn an_engine_without_a_node_carries_no_south() {
        let south =
            r#"{ mode: "router", gateway: { south: [ { filters: [ { modes: ["peer"] } ] } ] } }"#;
        let carried = plan_of::<Everything>(WhatAmI::Router, &[], &[BIND], south).expect("opens");
        assert_eq!(carried.node_role(WhatAmI::Router), Some(NodeRole::Router));
        assert_eq!(
            carried.refuse_uncarried_south(WhatAmI::Router, true),
            Ok(())
        );
        let bare = plan_of::<NoNode>(WhatAmI::Router, &[], &[BIND], south).expect("reads");
        assert_eq!(bare.node_role(WhatAmI::Router), None);
        assert_eq!(bare.node_for_south(WhatAmI::Router), None);
        assert_eq!(
            bare.refuse_uncarried_south(WhatAmI::Router, true),
            Err(OpenRefusal::GatewayNotCarried)
        );
        assert_eq!(NodeRole::Router.whatami(), WhatAmI::Router);
    }

    /// A key whose reader the runtime was built without draws the refusal of its mechanism: the
    /// traffic policy's keys are a security refusal, the certificate material a TLS one, a south
    /// kept apart the gateway's, and any other key the unreadable document's.
    #[test]
    fn a_key_out_of_the_build_draws_the_refusal_of_its_mechanism() {
        for (key, refusal) in [
            ("low_pass_filter", OpenRefusal::Security),
            ("downsampling", OpenRefusal::Security),
            ("qos/network", OpenRefusal::Security),
            ("access_control/enabled", OpenRefusal::Security),
            ("access_control/rules", OpenRefusal::Security),
            (
                "transport/link/tls/root_ca_certificate",
                OpenRefusal::TlsNotInBuild,
            ),
            ("transport/link/tls/so_rcvbuf", OpenRefusal::TlsNotInBuild),
            (
                "transport/link/unixpipe/file_access_mask",
                OpenRefusal::LinkNotInBuild,
            ),
            ("transport/link/rx/buffer_size", OpenRefusal::LinkNotInBuild),
            ("plugins_loading/enabled", OpenRefusal::PluginHostNotInBuild),
            ("gateway/south", OpenRefusal::GatewayNotCarried),
            ("aggregation/subscribers", OpenRefusal::Aggregation),
            ("aggregation/publishers", OpenRefusal::Aggregation),
            ("stats/filters", OpenRefusal::StatsNotInBuild),
            ("transport/link/protocols", OpenRefusal::DocumentUnreadable),
        ] {
            assert_eq!(refusal_of_unbuilt_key(key), refusal, "{key}");
        }
        // Every key a build can be made without is given one of the mechanism refusals.
        for (key, _, _) in crate::zenoh_config::CAPABILITY_HONOURED_KEYS {
            assert_ne!(
                refusal_of_unbuilt_key(key),
                OpenRefusal::DocumentUnreadable,
                "{key} has no mechanism refusal"
            );
        }
    }

    /// A key the reader honours is answered for the engine asked: honoured by an engine that acts
    /// on it (the CONTROL) and for a key no engine decides, declared unhonoured by one that drops
    /// it for a capability it does not carry, and out of the build by one with no scout for a
    /// scouting key to shape; a session's key is answered by what the session reaches. The list of
    /// the keys an engine honours leaves out the ones it drops. Turned red by
    /// `config_key_disposition_of` answering the reader's word whatever the engine, or by
    /// `honoured_config_keys_of` listing a key the engine drops.
    #[test]
    fn a_key_the_engine_drops_is_answered_as_dropped() {
        use ConfigKeyDisposition as D;
        const DROPPED: &str = "routing/interests/timeout";
        const LEASE: &str = "transport/link/tx/lease";
        const SCOUT_WAIT: &str = "scouting/timeout";
        let reach = SessionReach::default();
        for key in [DROPPED, LEASE, SCOUT_WAIT] {
            assert_eq!(config_key_disposition(key), D::Honoured, "CONTROL: {key}");
            assert_eq!(
                config_key_disposition_of::<Everything>(key, reach),
                D::Honoured,
                "CONTROL: {key}"
            );
        }
        assert_eq!(
            config_key_disposition_of::<Nothing>(DROPPED, reach),
            D::DeclaredUnhonoured
        );
        assert_eq!(
            config_key_disposition_of::<Nothing>(LEASE, reach),
            D::Honoured
        );
        assert_eq!(
            config_key_disposition_of::<Nothing>(SCOUT_WAIT, reach),
            D::NotInBuild
        );
        assert_eq!(
            config_key_disposition_of::<Everything>("qos/publication", reach),
            D::DeclaredUnhonoured
        );
        let publishing = SessionReach {
            publication_qos: true,
            ..reach
        };
        assert_eq!(
            config_key_disposition_of::<Everything>("qos/publication", publishing),
            D::Honoured
        );
        let whole = SessionReach {
            publication_qos: true,
            shared_memory: true,
            promotion: PromotedMessages::ALL,
            plugin_host: true,
            plugin_loader: true,
        };
        assert_eq!(
            honoured_config_keys_of::<Everything>(whole).collect::<Vec<_>>(),
            honoured_config_keys_in_build().collect::<Vec<_>>(),
            "CONTROL: an engine that carries everything drops nothing"
        );
        let nothing: Vec<_> = honoured_config_keys_of::<Nothing>(reach).collect();
        assert!(nothing.contains(&LEASE), "CONTROL");
        assert!(!nothing.contains(&DROPPED));
        assert!(!nothing.contains(&SCOUT_WAIT));
    }

    /// Every key of a link kind's configuration an engine capability decides, the socket buffers
    /// among them, is left to the reader for an engine that carries the capability (the CONTROL)
    /// and `Unmapped` for one that does not, and a key no capability decides is left to the reader
    /// for either; that such a key is among the plan's ignored keys is
    /// `the_close_at_expiry_is_stated_to_the_links_of_an_engine_that_carries_it`'s. Turned red by
    /// `engine_key_state` answering for a link key whatever the engine, or leaving out the keys
    /// `engine_acts_on` ties to a capability.
    #[test]
    fn a_link_kinds_key_is_unmapped_for_an_engine_without_its_capability() {
        for key in [
            "transport/link/tcp/so_rcvbuf",
            "transport/link/tcp/so_sndbuf",
            "transport/link/tls/so_rcvbuf",
            "transport/link/tls/so_sndbuf",
            "transport/link/tls/close_link_on_expiration",
            "transport/link/unixpipe/file_access_mask",
        ] {
            assert_eq!(engine_key_state::<Everything>(key), None, "CONTROL: {key}");
            assert_eq!(
                engine_key_state::<Nothing>(key),
                Some(KeyState::Unmapped),
                "{key}"
            );
        }
        assert_eq!(engine_key_state::<Nothing>("connect/timeout_ms"), None);
    }

    /// A routing key whose capability the engine does not carry is `Unmapped` for it and among
    /// the plan's ignored keys, and acted on by an engine that carries it (the CONTROL): the wait
    /// for an interest's answers, a linkstate router's link weights and a linkstate peer. Turned
    /// red by `engine_key_state` leaving one of them to the reader.
    #[test]
    fn a_routing_key_is_acted_on_only_by_an_engine_that_carries_its_capability() {
        let reach = SessionReach::default();
        for key in [
            "routing/interests/timeout",
            "routing/router/linkstate/transport_weights",
            "routing/peer/mode",
        ] {
            assert_eq!(engine_key_state::<Everything>(key), None, "CONTROL: {key}");
            assert_eq!(
                engine_key_state::<Nothing>(key),
                Some(KeyState::Unmapped),
                "{key}"
            );
        }
        assert_eq!(
            key_state::<Everything>("routing/interests/timeout", reach),
            Some(KeyState::Mapped),
            "CONTROL"
        );
        assert_eq!(
            key_state::<Nothing>("routing/interests/timeout", reach),
            Some(KeyState::Unmapped)
        );
        let ignored = |document: &str| {
            plan_of::<Nothing>(WhatAmI::Client, &[DIAL], &[], document)
                .expect("a plan")
                .ignored
        };
        assert!(ignored(&format!("{{ {OFF} }}")).is_empty(), "CONTROL");
        assert_eq!(
            ignored(&format!(
                "{{ {OFF}, routing: {{ interests: {{ timeout: 9000 }} }} }}"
            )),
            vec!["routing/interests/timeout".to_owned()]
        );
    }

    /// The wait for an interest's answers and the weights of a router's links reach the plan of an
    /// engine that carries them as the document states them, a router weighed twice among them,
    /// and neither the plan nor anything but its ignored keys of one that does not. The CONTROL
    /// is a document that states neither, whose plan holds upstream's wait and no weight. Turned
    /// red by `resolve`
    /// leaving either field out, or filling it for an engine whose key state is `Unmapped`.
    #[test]
    fn the_interest_timeout_and_the_link_weights_reach_the_plan_of_an_engine_that_carries_them() {
        const TIMEOUT: &str = "routing/interests/timeout";
        const WEIGHTS: &str = "routing/router/linkstate/transport_weights";
        let silent = plan_of::<Everything>(WhatAmI::Client, &[DIAL], &[], &format!("{{ {OFF} }}"))
            .expect("a plan");
        assert_eq!(
            silent.interest_timeout,
            Some(std::time::Duration::from_secs(10)),
            "CONTROL: upstream's default"
        );
        assert!(silent.link_weights.is_empty(), "CONTROL");
        let stated = format!(
            "{{ {OFF}, routing: {{ interests: {{ timeout: 9000 }}, router: {{ linkstate: {{ \
               transport_weights: [ {{ dst_zid: \"a1\", weight: 250 }}, \
                                    {{ dst_zid: \"a1\", weight: 7 }} ] }} }} }} }}"
        );
        let carried =
            plan_of::<Everything>(WhatAmI::Client, &[DIAL], &[], &stated).expect("a plan");
        assert_eq!(
            carried.interest_timeout,
            Some(std::time::Duration::from_secs(9))
        );
        let weights: Vec<u16> = carried
            .link_weights
            .iter()
            .map(|row| row.weight.get())
            .collect();
        assert_eq!(weights, [250, 7], "each row, in the document's order");
        assert!(carried.ignored.is_empty(), "{:?}", carried.ignored);
        let dropped = plan_of::<Nothing>(WhatAmI::Client, &[DIAL], &[], &stated).expect("a plan");
        assert_eq!(dropped.interest_timeout, None);
        assert!(dropped.link_weights.is_empty());
        assert_eq!(dropped.ignored, [TIMEOUT, WEIGHTS]);
        assert_eq!(OpenRefusal::RepeatedLinkWeight.key(), WEIGHTS);
    }

    /// How a plugin named without a path is looked up is acted on by a session that loads the
    /// plugins of a library, whatever its engine, and not by one that only hosts plugins. Turned
    /// red by `session_key_state` leaving the two keys to the engine or the reader.
    #[test]
    fn the_lookup_of_a_plugin_is_acted_on_by_a_session_that_loads_libraries() {
        use ConfigKeyDisposition as D;
        let loading = SessionReach {
            plugin_host: true,
            plugin_loader: true,
            ..SessionReach::default()
        };
        let hosting = SessionReach {
            plugin_host: true,
            ..SessionReach::default()
        };
        // `plugins_loading/enabled` is the loader capability's key, which a build without the
        // loader answers before any session (`a_capability_the_build_lacks_comes_before_the_session`).
        for key in ["plugins_loading/enabled", "plugins_loading/search_dirs"]
            .into_iter()
            .filter(|key| config_key_in_build(key))
        {
            for (state, reach) in [(KeyState::Mapped, loading), (KeyState::Unmapped, hosting)] {
                assert_eq!(key_state::<Nothing>(key, reach), Some(state), "{key}");
                assert_eq!(key_state::<Everything>(key, reach), Some(state), "{key}");
            }
            assert_eq!(
                config_key_disposition_of::<Everything>(key, hosting),
                D::DeclaredUnhonoured,
                "{key}: a session that hosts plugins and loads no library does not look one up"
            );
        }
    }

    /// A key whose reader the build was made without is out of the build before any session
    /// decides it: whatever the session reaches, the doors answer it `NotInBuild`, and a plan
    /// leaves it unmapped. The loader's `plugins_loading/enabled` is the one capability key a
    /// session decides; in a build with the loader the session's answer stands (the CONTROL, with
    /// `plugins_loading/search_dirs`, which no capability holds). Turned red by
    /// `session_key_state` answering before `config_key_in_build`.
    #[test]
    fn a_capability_the_build_lacks_comes_before_the_session() {
        use ConfigKeyDisposition as D;
        let loading = SessionReach {
            plugin_host: true,
            plugin_loader: true,
            ..SessionReach::default()
        };
        let hosting = SessionReach {
            plugin_host: true,
            ..SessionReach::default()
        };
        let key = "plugins_loading/enabled";
        let built = cfg!(feature = "plugin-dynamic-loading");
        assert_eq!(config_key_in_build(key), built);
        for reach in [loading, hosting, SessionReach::default()] {
            if built {
                assert!(
                    session_key_state::<Everything>(key, reach).is_some(),
                    "CONTROL"
                );
            } else {
                assert_eq!(session_key_state::<Everything>(key, reach), None);
                assert_eq!(
                    key_state::<Everything>(key, reach),
                    Some(KeyState::Unmapped)
                );
                assert_eq!(
                    config_key_disposition_of::<Everything>(key, reach),
                    D::NotInBuild
                );
                assert!(!honoured_config_keys_of::<Everything>(reach).any(|k| k == key));
            }
        }
        let dirs = "plugins_loading/search_dirs";
        assert!(config_key_in_build(dirs), "CONTROL");
        assert_eq!(
            session_key_state::<Everything>(dirs, loading),
            Some(KeyState::Mapped),
            "CONTROL"
        );
        assert_eq!(
            config_key_disposition_of::<Everything>(dirs, hosting),
            D::DeclaredUnhonoured,
            "CONTROL"
        );
    }

    /// Every member of a plugin's document other than the storage manager's is acted on by a
    /// session that loads the plugins of a library, which hands the plugin its document; a
    /// session that only hosts plugins keeps the reader's answer, and the storage manager's
    /// members keep it whatever the session loads. Turned red by `names_a_library_plugin` taking
    /// in the storage manager, or by a loading session leaving a plugin's member unmapped.
    #[test]
    fn a_plugins_document_is_acted_on_by_a_session_that_loads_libraries() {
        use ConfigKeyDisposition as D;
        let loading = SessionReach {
            plugin_host: true,
            plugin_loader: true,
            ..SessionReach::default()
        };
        let hosting = SessionReach {
            plugin_host: true,
            ..SessionReach::default()
        };
        for key in [
            "plugins/wz_example",
            "plugins/wz_example/__path__",
            "plugins/rest/http_port",
        ] {
            assert_eq!(
                key_state::<Everything>(key, loading),
                Some(KeyState::Mapped),
                "{key}"
            );
            assert_eq!(
                config_key_disposition_of::<Everything>(key, loading),
                D::Honoured,
                "{key}"
            );
            assert_ne!(
                config_key_disposition_of::<Everything>(key, hosting),
                D::Honoured,
                "CONTROL: {key}"
            );
        }
        for (key, word) in [
            ("plugins/storage_manager/__path__", D::DeclaredUnhonoured),
            ("plugins/storage_manager/typo_field", D::Unknown),
        ] {
            assert_eq!(
                config_key_disposition_of::<Everything>(key, loading),
                word,
                "{key}"
            );
        }
        assert!(!names_a_library_plugin("plugins"));
        assert!(!names_a_library_plugin("plugins/"));
        assert!(!names_a_library_plugin("plugins_loading/enabled"));
    }

    /// The `plugins` section is acted on by a session that hosts plugins, whatever its engine, and
    /// by no other (the CONTROL is the hosting session): no engine decides it, so no plan lists it
    /// among its ignored keys or reads it, and the doors that answer for a library answer it by
    /// what its sessions reach. Turned red by `session_key_state` leaving the section to the
    /// engine or the reader, or by `honoured_config_keys_of` listing a key its sessions leave.
    #[test]
    fn the_plugins_section_is_acted_on_by_a_session_that_hosts_plugins() {
        use ConfigKeyDisposition as D;
        let hosting = SessionReach {
            plugin_host: true,
            ..SessionReach::default()
        };
        let other = SessionReach::default();
        for key in ["plugins", "plugins/storage_manager/storages"] {
            assert_eq!(engine_key_state::<Nothing>(key), None, "{key}");
            assert_eq!(engine_key_state::<Everything>(key), None, "{key}");
            for (state, reach) in [(KeyState::Mapped, hosting), (KeyState::Unmapped, other)] {
                assert_eq!(key_state::<Nothing>(key, reach), Some(state), "{key}");
                assert_eq!(key_state::<Everything>(key, reach), Some(state), "{key}");
            }
            assert_eq!(
                config_key_disposition_of::<Nothing>(key, hosting),
                D::Honoured,
                "CONTROL: {key}"
            );
            assert_eq!(
                config_key_disposition_of::<Everything>(key, other),
                D::DeclaredUnhonoured,
                "{key}"
            );
        }
        assert!(
            honoured_config_keys_of::<Nothing>(hosting).any(|key| key == "plugins"),
            "CONTROL"
        );
        assert!(!honoured_config_keys_of::<Everything>(other).any(|key| key == "plugins"));
        // A member the reader declares unhonoured, and one it does not know, keep its answer
        // whatever the session hosts.
        for (key, word) in [
            (
                "plugins/storage_manager/storages/demo/replication",
                D::DeclaredUnhonoured,
            ),
            (
                "plugins/storage_manager/storages/demo/typo_field",
                D::Unknown,
            ),
        ] {
            assert_eq!(session_key_state::<Everything>(key, hosting), None, "{key}");
            assert_eq!(
                config_key_disposition_of::<Everything>(key, hosting),
                word,
                "{key}"
            );
        }
        let document = format!(
            r#"{{ {OFF}, plugins: {{ storage_manager: {{ storages: {{ demo:
                {{ key_expr: "demo/**", volume: "memory" }} }} }} }} }}"#
        );
        let plan = plan_of::<Nothing>(WhatAmI::Client, &[DIAL], &[], &document).expect("a plan");
        assert!(plan.ignored.is_empty(), "{:?}", plan.ignored);
        assert!(
            !mapped_keys_the_plan_does_not_read::<Everything>(hosting, &[]).contains(&"plugins")
        );
    }

    /// The keys that shape a multicast scout are `Inert` for an engine that never scouts, and left
    /// to the reader for one that does (the CONTROL); being inert, they are not among the plan's
    /// ignored keys, as a shared-memory key is not in a build without shared memory. Turned red by
    /// `engine_key_state` leaving a scout key `Mapped` for an engine without a scout, which no plan
    /// of it reads.
    #[test]
    fn a_scout_key_is_inert_for_an_engine_that_never_scouts() {
        let reach = SessionReach::default();
        for key in [
            "scouting/multicast/enabled",
            "scouting/multicast/address",
            "scouting/multicast/autoconnect",
            "scouting/timeout",
        ] {
            assert_eq!(engine_key_state::<Everything>(key), None, "CONTROL: {key}");
            assert_eq!(
                engine_key_state::<Nothing>(key),
                Some(KeyState::Inert),
                "{key}"
            );
        }
        assert_eq!(
            key_state::<Nothing>("scouting/multicast/address", reach),
            Some(KeyState::Inert)
        );
        assert_eq!(engine_key_state::<Nothing>("scouting/delay"), None);
        let plan = plan_of::<Nothing>(
            WhatAmI::Client,
            &[DIAL],
            &[],
            "{ scouting: { timeout: 2500, multicast: { enabled: false, ttl: 4 } } }",
        )
        .expect("a plan");
        assert!(plan.ignored.is_empty(), "{:?}", plan.ignored);
    }

    /// An engine without the peer role dials a document that names no mode as a client, as an ABI
    /// opens it, so the keys it acts on are judged in that role, dialling the endpoint its store
    /// states: `connect/endpoints` reaches its plan there, and so do `mode` and
    /// `connect/exit_on_failure`, driven off the client's own default, as each does for an engine
    /// with every role (the CONTROL). Turned red by a judge that opens such a document in zenoh's
    /// default role, the peer's, which the engine refuses whatever else the document states, by one
    /// that dials nothing, which a client refuses alike, or by one that drives a key to the
    /// client's own default (`mapped_keys_the_plan_does_not_read`).
    #[test]
    fn an_engine_without_the_peer_role_is_judged_in_the_role_it_dials_as() {
        let every_role =
            mapped_keys_the_plan_does_not_read::<Everything>(SessionReach::default(), &[]);
        let client = mapped_keys_the_plan_does_not_read::<NoPeer>(SessionReach::default(), &[DIAL]);
        for key in ["connect/endpoints", "mode", "connect/exit_on_failure"] {
            assert!(!every_role.contains(&key), "CONTROL: {key}");
            assert!(!client.contains(&key), "{key}");
        }
    }

    /// The certificate material's keys are `Inert` for an engine with neither a `tls/` nor a
    /// `quic/` link and left to the reader for one with either (the CONTROL), while the expiry
    /// close beside them stays its own capability's. Turned red by `engine_key_state` leaving a
    /// material key `Mapped` for an engine whose plan never reads it.
    #[test]
    fn the_certificate_materials_keys_are_inert_for_an_engine_without_a_tls_link() {
        for key in TLS_MATERIAL_KEYS {
            assert_eq!(engine_key_state::<Everything>(key), None, "CONTROL: {key}");
            assert_eq!(
                engine_key_state::<Nothing>(key),
                Some(KeyState::Inert),
                "{key}"
            );
        }
        assert_eq!(
            engine_key_state::<Nothing>("transport/link/tls/close_link_on_expiration"),
            Some(KeyState::Unmapped)
        );
        let unread: Vec<_> =
            mapped_keys_the_plan_does_not_read::<Nothing>(SessionReach::default(), &[])
                .into_iter()
                .filter(|key| TLS_MATERIAL_KEYS.contains(key))
                .collect();
        assert_eq!(unread, Vec::<&str>::new());
    }

    /// A document that states the certificate material opens on an engine with neither a `tls/`
    /// nor a `quic/` link with none of it among the plan's ignored keys, as an inert key is not,
    /// and with no material read. Turned red by `engine_key_state` answering `Unmapped` for the
    /// material, or by the plan reading a file the engine has no link for.
    #[cfg(any(feature = "transport-link-tls", feature = "transport-link-quic"))]
    #[test]
    fn the_certificate_material_is_left_unread_and_unreported_without_a_tls_link() {
        let plan = plan_of::<Nothing>(
            WhatAmI::Client,
            &[DIAL],
            &[],
            r#"{ transport: { link: { tls: { root_ca_certificate: "/nonexistent/ca.pem",
                 enable_mtls: true } } } }"#,
        )
        .expect("a plan");
        assert!(plan.ignored.is_empty(), "{:?}", plan.ignored);
        assert!(plan.tls.root_ca_pem.is_none(), "no material read");
        assert!(!plan.tls.require_client_auth, "no switch read");
    }

    /// The plan carries the node's `timestamping/drop_future_timestamp` and the
    /// `transport/unicast/max_sessions` a document states away from upstream's default, and
    /// neither when the document states none (the CONTROL) or states the default. Turned red by
    /// `resolve` leaving either out, or taking upstream's own count for an instruction.
    #[test]
    fn the_plan_carries_the_documents_future_timestamps_and_session_bound() {
        let plan = |document: &str| {
            plan_of::<Everything>(WhatAmI::Client, &[DIAL], &[], document).expect("a plan")
        };
        let unstated = plan(&format!("{{ {OFF} }}"));
        assert!(!unstated.drop_future_timestamp, "CONTROL");
        assert_eq!(unstated.max_sessions, None, "CONTROL");
        let stated = plan(&format!(
            "{{ {OFF}, timestamping: {{ drop_future_timestamp: true }}, \
               transport: {{ unicast: {{ max_sessions: 9 }} }} }}"
        ));
        assert!(stated.drop_future_timestamp);
        assert_eq!(stated.max_sessions, Some(9));
        let at_default = plan(&format!(
            "{{ {OFF}, transport: {{ unicast: {{ max_sessions: {} }} }} }}",
            crate::node_defaults::DEFAULT_MAX_SESSIONS
        ));
        assert_eq!(at_default.max_sessions, None);
        assert_eq!(
            OpenRefusal::SessionsPastBuild.key(),
            "transport/unicast/max_sessions"
        );
        assert_eq!(
            OpenRefusal::LinksPastBuild.key(),
            "transport/unicast/max_links"
        );
        // A count past the links a face holds, judged where any engine states it, is this
        // refusal, by the same key.
        let past = crate::face_links::admit_max_links(wz_session_core::face::FACE_LINKS + 1)
            .expect_err("one past the face");
        assert_eq!(OpenRefusal::from(past), OpenRefusal::LinksPastBuild);
        assert_eq!(
            OpenRefusal::LinksPastBuild.key(),
            crate::face_links::MAX_LINKS_KEY
        );
    }

    /// The session's defaults carry the document's `queries_default_timeout`, which a query that
    /// states no timeout waits; one that states none waits upstream's ten seconds (the CONTROL),
    /// and one past the 32 bits of a deadline waits as long as a deadline can. Turned red by
    /// `session_defaults_of` leaving the key out, or by a default other than upstream's.
    #[test]
    fn the_session_defaults_carry_the_documents_query_timeout() {
        let session = |document: &str| {
            plan_of::<Everything>(WhatAmI::Client, &[DIAL], &[], document)
                .expect("a plan")
                .session
        };
        let unstated = session(&format!("{{ {OFF} }}"));
        assert_eq!(unstated.queries_default_timeout_ms, None, "CONTROL");
        assert_eq!(unstated.query_timeout_ms(), 10_000, "CONTROL");
        let stated = session(&format!("{{ {OFF}, queries_default_timeout: 12000 }}"));
        assert_eq!(stated.queries_default_timeout_ms, Some(12_000));
        assert_eq!(stated.query_timeout_ms(), 12_000);
        let past = session(&format!("{{ {OFF}, queries_default_timeout: 5000000000 }}"));
        assert_eq!(past.query_timeout_ms(), u32::MAX);
    }

    /// The FIFO mode the document states for the `unixpipe/` links is the plan's, and none is when
    /// it states none (the CONTROL). Turned red by `resolve` leaving the document's mode out.
    #[cfg(all(feature = "transport-link-unixpipe", unix))]
    #[test]
    fn the_unixpipe_file_mask_is_the_documents() {
        let mask = |document: &str| {
            plan_of::<Everything>(WhatAmI::Client, &[DIAL], &[], document)
                .expect("a plan")
                .unixpipe_file_mask
        };
        assert_eq!(mask(&format!("{{ {OFF} }}")), None, "CONTROL");
        assert_eq!(
            mask(&format!(
                "{{ {OFF}, transport: {{ link: {{ unixpipe: {{ file_access_mask: 416 }} }} }} }}"
            )),
            Some(416)
        );
    }

    /// A build without the `unixpipe/` link refuses a document that states the FIFO mode, where
    /// the same document without it opens (the CONTROL). Turned red by a key the build cannot act
    /// on read as if it were acted on.
    #[cfg(not(all(feature = "transport-link-unixpipe", unix)))]
    #[test]
    fn a_build_without_unixpipe_refuses_the_file_mask() {
        let plan = |document: &str| plan_of::<Nothing>(WhatAmI::Client, &[DIAL], &[], document);
        assert!(plan(&format!("{{ {OFF} }}")).is_ok(), "CONTROL");
        assert_eq!(
            plan(&format!(
                "{{ {OFF}, transport: {{ link: {{ unixpipe: {{ file_access_mask: 416 }} }} }} }}"
            ))
            .map(|plan| plan.unixpipe_file_mask),
            Err(OpenRefusal::LinkNotInBuild)
        );
    }

    /// The count of links to one peer is the document's, and upstream's one when it states none.
    /// Turned red by a plan that leaves the stated count out.
    #[test]
    fn the_links_to_one_peer_are_the_documents() {
        let max_links = |document: &str| {
            plan_of::<Nothing>(WhatAmI::Client, &[DIAL], &[], document)
                .expect("a plan")
                .max_links
        };
        assert_eq!(max_links(&format!("{{ {OFF} }}")), 1);
        assert_eq!(
            max_links(&format!(
                "{{ {OFF}, transport: {{ unicast: {{ max_links: 3 }} }} }}"
            )),
            3
        );
    }

    /// R2970 — an unconfigured session offers QoS, upstream's default, and nothing else: shared
    /// memory is not in this offer, it joins where an engine makes its arguments, on the arm that
    /// carries it.
    #[test]
    fn an_unconfigured_session_offers_qos_and_nothing_else() {
        assert_eq!(
            offer_for("{}"),
            Ok(SessionOffer::universal().with_mode(TransportMode::Qos))
        );
    }

    /// Each unicast key reaches the offer on its own. Compression is the one half the C-level
    /// differential cannot see — no zenoh-c accessor reports it — so its staging is held here.
    #[test]
    fn each_unicast_key_reaches_the_offer() {
        assert_eq!(
            offer_for(r#"{ transport: { unicast: { qos: { enabled: false } } } }"#),
            Ok(SessionOffer::universal())
        );
        assert_eq!(
            offer_for(
                r#"{ transport: { unicast: { qos: { enabled: false }, lowlatency: true } } }"#
            ),
            Ok(SessionOffer::universal().with_mode(TransportMode::LowLatency))
        );
        assert_eq!(
            offer_for(r#"{ transport: { unicast: { compression: { enabled: true } } } }"#),
            Ok(SessionOffer::universal()
                .with_mode(TransportMode::Qos)
                .with_compression(true))
        );
    }

    /// `open/return_conditions/declares` reaches the peer's open as the wait on its peers' initial
    /// declarations: held when the key says `true` and when it says nothing (upstream's default),
    /// and not held when it says `false`, and the other key of the block is untouched by it.
    #[test]
    fn open_declares_reaches_the_dial_phase() {
        let phase = |document: &str| dial_phase(&node_of(document), WhatAmI::Peer);
        assert!(phase("{}").wait_declares, "absent: upstream's default");
        assert!(
            phase(r#"{ open: { return_conditions: { declares: true } } }"#).wait_declares,
            "stated true"
        );
        let off = phase(r#"{ open: { return_conditions: { declares: false } } }"#);
        assert!(!off.wait_declares, "stated false");
        assert_eq!(
            off.start_window,
            phase("{}").start_window,
            "the start window the other key gates is the same"
        );
        let neither = phase(
            r#"{ open: { return_conditions: { declares: false, connect_scouted: false } } }"#,
        );
        assert!(!neither.wait_declares);
        assert_eq!(
            neither.start_window, None,
            "connect_scouted false still ends the wait"
        );
    }

    /// `region_name` reaches the offer, so each session of the node announces it; a document that
    /// states none, or `null`, offers no region.
    #[test]
    fn region_name_reaches_the_offer() {
        use wz_session_core::extregion::RegionName;

        let named = offer_for(r#"{ region_name: "south-1" }"#).expect("a region name is an offer");
        let expected = RegionName::new("south-1").expect("a valid name");
        assert_eq!(
            named.region.and_then(|region| region.name()),
            Some(expected.clone())
        );
        assert_eq!(
            named,
            SessionOffer::universal()
                .with_mode(TransportMode::Qos)
                .with_region(&expected)
        );
        assert_eq!(offer_for("{}").expect("an offer").region, None);
        assert_eq!(
            offer_for("{ region_name: null }").expect("an offer").region,
            None
        );
    }

    /// QoS stays on by default, so lowlatency alone is the refused pair — the configuration
    /// upstream's manager refuses when it is built.
    #[test]
    fn lowlatency_with_the_default_qos_is_refused() {
        assert_eq!(
            offer_for(r#"{ transport: { unicast: { lowlatency: true } } }"#),
            Err(OpenRefusal::QosWithLowlatency)
        );
    }

    /// The width of the sequence numbers a group's Join states is the `sn-resolution` policy's,
    /// each value its own code, and the request-id resolution is not moved by it: a member of a
    /// group built with another width refuses a Join that states a different one, so the
    /// width has to reach the Join and nothing beside it.
    #[test]
    fn a_groups_join_states_the_width_the_sn_resolution_policy_states() {
        let node = ZenohNodeConfig::default();
        for (width, code) in [
            (SnResolution::Bits32, 0x02),
            (SnResolution::Bits8, 0x00),
            (SnResolution::Bits16, 0x01),
            (SnResolution::Bits64, 0x03),
        ] {
            let profile = zenoh_group_profile(&node, 65535, width);
            assert_eq!(profile.seq_num_res.wire_code(), code, "{}", width.id());
            assert_eq!(profile.req_id_res, 0x02, "the request id is untouched");
        }
    }

    /// `transport/multicast/max_sessions` reaches the profile of a group the node joins, and a
    /// document that states none gives the group upstream's cap of 1000.
    #[test]
    fn the_member_cap_a_document_states_reaches_the_group_profile() {
        let read = |document: &str| {
            ZenohNodeConfig::from_json5(document)
                .expect("the document reads")
                .config
        };
        let stated = read(r#"{ transport: { multicast: { max_sessions: 9 } } }"#);
        assert_eq!(
            zenoh_group_profile(&stated, 65535, SnResolution::Bits32).max_sessions,
            Some(9)
        );
        let silent = read("{}");
        assert_eq!(
            zenoh_group_profile(&silent, 65535, SnResolution::Bits32).max_sessions,
            Some(1000)
        );
    }

    /// A document that names `path` for the TLS key `key`.
    #[cfg(any(feature = "transport-link-tls", feature = "transport-link-quic"))]
    fn tls_document(key: &str, path: &std::path::Path) -> String {
        format!(
            "{{ transport: {{ link: {{ tls: {{ {key}: {:?} }} }} }} }}",
            path.to_str().expect("a utf-8 path")
        )
    }

    /// A temp file holding `text`.
    #[cfg(any(feature = "transport-link-tls", feature = "transport-link-quic"))]
    fn file_of(text: &str) -> tempfile::NamedTempFile {
        use std::io::Write as _;
        let mut file = tempfile::NamedTempFile::new().expect("a temp file");
        file.write_all(text.as_bytes()).expect("write");
        file
    }

    /// A config that names no certificate gives the cert-free material, with the name check on.
    #[cfg(any(feature = "transport-link-tls", feature = "transport-link-quic"))]
    #[test]
    fn a_config_that_names_no_certificate_reads_none() {
        let (tls, unread) = tls_of::<Everything>(&node_of("{}"), false).expect("nothing to read");
        assert_eq!(unread, TlsUnread::default());
        assert!(tls.root_ca_pem.is_none());
        assert!(tls.listen_cert_pem.is_none());
        assert!(tls.listen_key_pem.is_none());
        assert!(
            tls.verify_name_on_connect,
            "upstream checks the name by default"
        );
        assert!(tls.connect_cert_pem.is_none() && tls.connect_key_pem.is_none());
        assert!(!tls.require_client_auth);
    }

    /// Each of the three keys reaches its own slot, read from the file it names.
    #[cfg(any(feature = "transport-link-tls", feature = "transport-link-quic"))]
    #[test]
    fn each_tls_key_is_read_from_the_file_it_names() {
        let file = file_of("PEM TEXT");
        for key in [
            "root_ca_certificate",
            "listen_certificate",
            "listen_private_key",
        ] {
            let (tls, _) = tls_of::<Everything>(&node_of(&tls_document(key, file.path())), false)
                .expect("a readable file");
            let slots = [
                ("root_ca_certificate", tls.root_ca_pem),
                ("listen_certificate", tls.listen_cert_pem),
                (
                    "listen_private_key",
                    tls.listen_key_pem.map(|key| key.to_vec()),
                ),
            ];
            for (slot, value) in slots {
                if slot == key {
                    assert_eq!(value.as_deref(), Some(&b"PEM TEXT"[..]), "{key}");
                } else {
                    assert!(value.is_none(), "{key} filled the {slot} slot too");
                }
            }
        }
    }

    /// A path that cannot be read is an error, which fails an open that reads the material there.
    #[cfg(any(feature = "transport-link-tls", feature = "transport-link-quic"))]
    #[test]
    fn a_certificate_path_that_cannot_be_read_is_refused() {
        let missing = std::path::Path::new("/nonexistent/wz-tls-ca.pem");
        assert!(tls_of::<Everything>(
            &node_of(&tls_document("root_ca_certificate", missing)),
            false
        )
        .is_err());
        let empty = file_of("");
        assert!(tls_of::<Everything>(
            &node_of(&tls_document("listen_certificate", empty.path())),
            false
        )
        .is_err());
        // And the open names it.
        assert_eq!(
            refusal_of::<NoTlsAtLink>(
                WhatAmI::Client,
                &["tcp/127.0.0.1:1"],
                &[],
                &tls_document("root_ca_certificate", missing)
            ),
            OpenRefusal::TlsMaterial
        );
    }

    /// Read at the link (`tls-material-at-link` on), a file the open cannot read is kept unread
    /// for the link made of it, under its own key and with what reading it answered, and the open
    /// goes on; a readable file is read as at the open (the control), and with the policy off the
    /// same missing file is refused. Turned red by a `tls_of` that refuses under the policy, keeps
    /// the reason under another key, or loses the host's words.
    #[cfg(any(feature = "transport-link-tls", feature = "transport-link-quic"))]
    #[test]
    fn a_file_read_at_the_link_is_kept_unread_with_what_reading_it_answered() {
        let readable = file_of("PEM TEXT");
        let (tls, unread) = tls_of::<Everything>(
            &node_of(&tls_document("root_ca_certificate", readable.path())),
            true,
        )
        .expect("CONTROL: a readable file");
        assert_eq!(tls.root_ca_pem.as_deref(), Some(&b"PEM TEXT"[..]));
        assert_eq!(unread, TlsUnread::default());

        let missing = std::path::Path::new("/nonexistent/wz-tls-key.pem");
        let words = std::fs::read(missing)
            .expect_err("no such file")
            .to_string();
        let (tls, unread) =
            tls_of::<Everything>(&node_of(&tls_document("listen_private_key", missing)), true)
                .expect("kept for the link");
        assert!(tls.listen_key_pem.is_none());
        assert_eq!(
            unread,
            TlsUnread {
                listen_private_key: Some(TlsFileUnread::Failed(words)),
                ..TlsUnread::default()
            }
        );

        let empty = file_of("");
        let (tls, unread) = tls_of::<Everything>(
            &node_of(&tls_document("root_ca_certificate", empty.path())),
            true,
        )
        .expect("kept for the link");
        assert!(tls.root_ca_pem.is_none());
        assert_eq!(
            unread,
            TlsUnread {
                root_ca_certificate: Some(TlsFileUnread::Empty),
                ..TlsUnread::default()
            }
        );

        assert!(tls_of::<Everything>(
            &node_of(&tls_document("listen_private_key", missing)),
            false
        )
        .is_err());
        // Links that cannot read the material where each is made are never handed a file left
        // unread: their engine reads it at the open under the policy too.
        assert!(tls_of::<NoTlsAtLink>(
            &node_of(&tls_document("listen_private_key", missing)),
            true
        )
        .is_err());
    }

    /// A `tls/` endpoint's own keys are laid over the session's material: each material the
    /// endpoint states, in any spelling, wins, each it leaves out is the session's, and its flags
    /// and its handshake bound are its own, a row of each role apart; an endpoint of another scheme
    /// or with no TLS key has none, and an engine without a `tls/` link reads none. A file that
    /// cannot be read, or a value the reading refuses, refuses the open, unless the file is read at
    /// the link, where it is kept unread under the endpoint in place of the session's. Turned red
    /// by a key of the endpoint lost, the session's material kept where the endpoint states its
    /// own, a row counted across the roles, or a file not listed as read.
    #[cfg(any(feature = "transport-link-tls", feature = "transport-link-quic"))]
    #[test]
    fn a_tls_endpoints_own_keys_are_laid_over_the_sessions_material() {
        let session_root = file_of("SESSION");
        let own_root = file_of("OWN");
        let own_path = own_root.path().to_str().expect("a utf-8 path").to_owned();
        let (tls, unread) = tls_of::<Everything>(
            &node_of(&tls_document("root_ca_certificate", session_root.path())),
            false,
        )
        .expect("a readable file");
        let connect = vec![
            "tcp/127.0.0.1:7447#root_ca_certificate_file=/nonexistent/wz-tls.pem".to_owned(),
            format!("tls/127.0.0.1:7447#root_ca_certificate_file={own_path};verify_name_on_connect=false;connect_certificate_base64=RElBTA==;connect_private_key_raw=DIALKEY"),
            "tls/127.0.0.1:7448#retry_period_init_ms=10".to_owned(),
        ];
        let listen = vec![
            "tls/127.0.0.1:7449#listen_certificate_base64=Q0hBSU4=;listen_private_key_raw=KEY;enable_mtls=true;tls_handshake_timeout_ms=500"
                .to_owned(),
        ];
        let (own, files) =
            endpoint_material_of::<Everything>(&tls, &unread, &connect, &listen, false)
                .expect("every file is readable");
        assert_eq!(files, [own_path]);
        let [dial, listener] = own.as_slice() else {
            panic!("one endpoint of each role states keys: {own:?}");
        };
        assert_eq!((dial.role, dial.row), (TlsRole::Dial, 1));
        assert_eq!(dial.tls.root_ca_pem.as_deref(), Some(&b"OWN"[..]));
        assert_eq!(dial.tls.connect_cert_pem.as_deref(), Some(&b"DIAL"[..]));
        assert_eq!(dial.tls.connect_key_pem.as_deref(), Some(&b"DIALKEY"[..]));
        assert!(!dial.tls.verify_name_on_connect);
        assert!(!dial.tls.require_client_auth);
        assert_eq!(dial.handshake_timeout_ms, None);
        assert_eq!((listener.role, listener.row), (TlsRole::Listen, 0));
        assert_eq!(listener.tls.root_ca_pem.as_deref(), Some(&b"SESSION"[..]));
        assert_eq!(listener.tls.listen_cert_pem.as_deref(), Some(&b"CHAIN"[..]));
        assert_eq!(listener.tls.listen_key_pem.as_deref(), Some(&b"KEY"[..]));
        assert!(listener.tls.require_client_auth);
        assert!(listener.tls.verify_name_on_connect);
        assert_eq!(listener.handshake_timeout_ms, Some(500));

        let (none, files) =
            endpoint_material_of::<Nothing>(&tls, &unread, &connect, &listen, false)
                .expect("nothing is read");
        assert!(none.is_empty() && files.is_empty());

        let missing =
            vec!["tls/127.0.0.1:7447#root_ca_certificate_file=/nonexistent/wz-tls.pem".to_owned()];
        assert!(endpoint_material_of::<Everything>(&tls, &unread, &missing, &[], false).is_err());
        let (kept, _) = endpoint_material_of::<Everything>(&tls, &unread, &missing, &[], true)
            .expect("kept for the link");
        let [kept] = kept.as_slice() else {
            panic!("the endpoint states its roots: {kept:?}");
        };
        assert!(
            kept.tls.root_ca_pem.is_none(),
            "the session's roots are not its own"
        );
        assert!(matches!(
            kept.unread.root_ca_certificate,
            Some(TlsFileUnread::Failed(_))
        ));
        assert!(endpoint_material_of::<NoTlsAtLink>(&tls, &unread, &missing, &[], true).is_err());
        // A switch no link can read, and a text that is not base64, are the link's to refuse where
        // it reads its material, and the open's otherwise.
        let malformed = vec!["tls/127.0.0.1:7447#enable_mtls=yes".to_owned()];
        assert!(endpoint_material_of::<Everything>(&tls, &unread, &malformed, &[], false).is_err());
        assert!(endpoint_material_of::<NoTlsAtLink>(&tls, &unread, &malformed, &[], true).is_err());
        let (kept, _) = endpoint_material_of::<Everything>(&tls, &unread, &malformed, &[], true)
            .expect("kept for the link");
        assert_eq!(
            kept.first().map(|own| own.switch_unread.clone()),
            Some(Some(TlsSwitchUnread {
                key: "enable_mtls",
                value: "yes".to_owned(),
            }))
        );
        let not_base64 = vec!["tls/127.0.0.1:7447#root_ca_certificate_base64=!!!!".to_owned()];
        assert!(
            endpoint_material_of::<Everything>(&tls, &unread, &not_base64, &[], false).is_err()
        );
        let (kept, _) = endpoint_material_of::<Everything>(&tls, &unread, &not_base64, &[], true)
            .expect("kept for the link");
        let [kept] = kept.as_slice() else {
            panic!("the endpoint states its roots: {kept:?}");
        };
        assert!(kept.tls.root_ca_pem.is_none() && kept.switch_unread.is_none());
        assert_eq!(
            kept.unread.root_ca_certificate,
            Some(TlsFileUnread::NotBase64("InvalidByte(0, 33)".to_owned()))
        );
        // And the open names it.
        assert_eq!(
            refusal_of::<NoTlsAtLink>(
                WhatAmI::Client,
                &["tls/127.0.0.1:7447#root_ca_certificate_file=/nonexistent/wz-tls.pem"],
                &[],
                "{}"
            ),
            OpenRefusal::TlsMaterial
        );
    }

    /// A `quic/` and a `quic-datagram/` endpoint's own keys are laid over the session's as a `tls/`
    /// one's are, and an endpoint's keys its link does not read in its role change nothing, whatever
    /// their value: a dial's `listen_*`, a listener's `connect_*` and its name check, and the
    /// handshake bound of any but a `tls/` listener. The `tls/` listener's own bound is refused, the
    /// CONTROL. Turned red by a scheme left out of `endpoint_tls_keys`, or a key `link_reads` answers
    /// for a link that has none.
    #[cfg(any(feature = "transport-link-tls", feature = "transport-link-quic"))]
    #[test]
    fn an_endpoint_states_the_tls_keys_its_link_reads_in_its_role() {
        let of = |connect: &[String], listen: &[String]| {
            endpoint_material_of::<Everything>(
                &CapiTlsConfig::default(),
                &TlsUnread::default(),
                connect,
                listen,
                false,
            )
            .map(|(own, _)| own)
        };
        for scheme in ["quic", "quic-datagram"] {
            let connect = [format!(
                "{scheme}/127.0.0.1:7447#connect_private_key_raw=KEY;listen_private_key_raw=;verify_name_on_connect=false;tls_handshake_timeout_ms=soon"
            )];
            let listen = [format!(
                "{scheme}/127.0.0.1:7448#listen_certificate_base64=Q0hBSU4=;connect_certificate_file=/nonexistent/wz-tls.pem;verify_name_on_connect=maybe;tls_handshake_timeout_ms=soon;close_link_on_expiration=true"
            )];
            let own = of(&connect, &listen).expect("each link reads its own keys");
            let [dial, listener] = own.as_slice() else {
                panic!("one endpoint of each role states keys: {own:?}");
            };
            assert_eq!((dial.role, dial.row), (TlsRole::Dial, 0));
            assert_eq!(dial.tls.connect_key_pem.as_deref(), Some(&b"KEY"[..]));
            assert!(!dial.tls.verify_name_on_connect);
            assert_eq!(dial.handshake_timeout_ms, None);
            assert_eq!((listener.role, listener.row), (TlsRole::Listen, 0));
            assert_eq!(listener.tls.listen_cert_pem.as_deref(), Some(&b"CHAIN"[..]));
            assert!(listener.tls.connect_cert_pem.is_none());
            assert!(listener.tls.close_link_on_expiration);
        }
        let bounded = ["tls/127.0.0.1:7447#tls_handshake_timeout_ms=soon".to_owned()];
        assert!(of(&bounded, &[]).is_ok_and(|own| own.is_empty()));
        assert!(of(&[], &bounded).is_err(), "CONTROL");
    }

    /// Whether an endpoint's link closes at its peer's expiry is what its own key says, over what
    /// the session's says, either way; an engine that closes no link at it is told so by neither.
    /// CONTROL: an endpoint whose own keys leave it out takes the session's. Turned red by a key of
    /// the endpoint lost, or by one that can turn the close on and not off.
    #[cfg(any(feature = "transport-link-tls", feature = "transport-link-quic"))]
    #[test]
    fn a_tls_endpoints_own_close_at_expiry_wins_over_the_sessions() {
        fn closes<E: EngineBuild>(session: bool, key: &str) -> bool {
            let tls = CapiTlsConfig {
                close_link_on_expiration: session,
                ..CapiTlsConfig::default()
            };
            let at = [format!("tls/127.0.0.1:7447#enable_mtls=true{key}")];
            let (own, _) = endpoint_material_of::<E>(&tls, &TlsUnread::default(), &at, &[], false)
                .expect("no file is named");
            own[0].tls.close_link_on_expiration
        }
        for session in [false, true] {
            assert_eq!(closes::<Everything>(session, ""), session, "CONTROL");
            for own in [false, true] {
                let key = format!(";close_link_on_expiration={own}");
                assert_eq!(closes::<Everything>(session, &key), own, "over {session}");
                assert!(!closes::<NoLinkExpiry>(session, &key));
            }
        }
    }

    /// Where a session reads its certificate files is its policy's: a session of an original whose
    /// snapshot holds `tls-material-at-link` on opens past a file it cannot read and keeps it
    /// unread, one whose snapshot holds off is refused. The zenoh and zenoh-c presets hold on and
    /// the zenoh-pico ABI off where the build states neither and its domain holds the value. Turned
    /// red by
    /// `resolve_under` reading the files at the open whatever the snapshot holds, or by an
    /// original's own value moving.
    #[cfg(any(feature = "transport-link-tls", feature = "transport-link-quic"))]
    #[test]
    fn the_session_policy_decides_where_its_certificate_files_are_read() {
        use wz_session_core::policy::TlsMaterialAtLink;
        use wz_session_core::policy_binding::PolicyValue;

        let missing = std::path::Path::new("/nonexistent/wz-tls-ca.pem");
        let document = tls_document("root_ca_certificate", missing);
        if !TlsMaterialAtLink::STATED {
            assert!(!SessionPolicy::of_original(Original::ZenohPico).tls_material_at_link());
            if TlsMaterialAtLink::DOMAIN.contains(TlsMaterialAtLink::On) {
                assert!(SessionPolicy::of_original(Original::Zenoh).tls_material_at_link());
                assert!(SessionPolicy::of_original(Original::ZenohC).tls_material_at_link());
            }
        }
        for original in [Original::ZenohPico, Original::ZenohC, Original::Zenoh] {
            let at_link = SessionPolicy::of_original(original).tls_material_at_link();
            let opened = OpenPlan::resolve::<Everything>(
                WhatAmI::Client,
                StatedEndpoints {
                    connect: vec![DIAL.to_owned()].into(),
                    listen: SecretEndpoints::default(),
                },
                Some(document.as_str()),
                original,
            );
            match opened {
                Ok(plan) => {
                    assert!(at_link, "{}: opened reading at the open", original.id());
                    assert!(plan.tls.root_ca_pem.is_none());
                    assert!(matches!(
                        plan.tls_unread.root_ca_certificate,
                        Some(TlsFileUnread::Failed(_))
                    ));
                }
                Err(refusal) => {
                    assert!(!at_link, "{}: refused reading at the link", original.id());
                    assert_eq!(refusal, OpenRefusal::TlsMaterial);
                }
            }
        }
    }

    /// Whether a dial refuses roots that hold no certificate is the session's policy, written over
    /// the material the document states: off for zenoh's and zenoh-c's sessions, whose dials
    /// verify against the public authorities alone, and on for zenoh-pico's, where the build
    /// states none and its domain holds the value. Turned red by `resolve_under` leaving the
    /// material's own value whatever the snapshot holds, or by an original's own value moving.
    #[cfg(any(feature = "transport-link-tls", feature = "transport-link-quic"))]
    #[test]
    fn the_session_policy_decides_whether_a_dial_refuses_empty_roots() {
        use wz_session_core::policy::TlsEmptyRootsRefused;
        use wz_session_core::policy_binding::PolicyValue;

        if !TlsEmptyRootsRefused::STATED {
            assert!(!SessionPolicy::of_original(Original::Zenoh).tls_empty_roots_refused());
            assert!(!SessionPolicy::of_original(Original::ZenohC).tls_empty_roots_refused());
            if TlsEmptyRootsRefused::DOMAIN.contains(TlsEmptyRootsRefused::On) {
                assert!(SessionPolicy::of_original(Original::ZenohPico).tls_empty_roots_refused());
            }
        }
        for original in [Original::Zenoh, Original::ZenohC, Original::ZenohPico] {
            let plan = OpenPlan::resolve::<Everything>(
                WhatAmI::Client,
                StatedEndpoints {
                    connect: vec![DIAL.to_owned()].into(),
                    listen: SecretEndpoints::default(),
                },
                Some("{}"),
                original,
            )
            .expect("a plan of an empty document");
            assert_eq!(
                plan.tls.refuse_empty_roots,
                plan.session_policy.tls_empty_roots_refused(),
                "{}",
                original.id()
            );
        }
    }

    /// The close of a link at its peer's expiry is stated to the links of an engine that carries
    /// it, by a document that says so and by no other; an engine that does not carry it is told
    /// nothing whatever the document says, and the key is among what its plan ignored. CONTROL:
    /// a document that leaves the key out, which upstream reads as off. Turned red by a `tls_of`
    /// that leaves the key out of the material of an engine that acts on it, or states it to the
    /// links of one that does not.
    #[cfg(any(feature = "transport-link-tls", feature = "transport-link-quic"))]
    #[test]
    fn the_close_at_expiry_is_stated_to_the_links_of_an_engine_that_carries_it() {
        const KEY: &str = "transport/link/tls/close_link_on_expiration";
        let stated = |value: bool| {
            format!(
                "{{ {OFF}, transport: {{ link: {{ tls: {{ close_link_on_expiration: {value} }} }} }} }}"
            )
        };
        let carried = |document: &str| {
            plan_of::<Everything>(WhatAmI::Client, &[DIAL], &[], document).expect("a plan")
        };
        assert!(
            !carried(&format!("{{ {OFF} }}"))
                .tls
                .close_link_on_expiration,
            "CONTROL: a document that leaves the key out"
        );
        assert!(!carried(&stated(false)).tls.close_link_on_expiration);
        let on = carried(&stated(true));
        assert!(on.tls.close_link_on_expiration);
        assert!(on.ignored.is_empty(), "{:?}", on.ignored);

        let dropped =
            plan_of::<NoLinkExpiry>(WhatAmI::Client, &[DIAL], &[], &stated(true)).expect("a plan");
        assert!(!dropped.tls.close_link_on_expiration);
        assert_eq!(dropped.ignored, vec![KEY.to_owned()]);
    }

    /// A config naming a pubkey file pair that cannot be loaded is refused: by the loader where the
    /// engine and the reader hold the identity, and by the key alone where they cannot.
    #[test]
    fn a_pubkey_identity_that_cannot_be_held_is_refused() {
        let node = node_of(
            r#"{ transport: { auth: { pubkey: {
                public_key_file: "/nonexistent/wz-pub.pem",
                private_key_file: "/nonexistent/wz-priv.pem" } } } }"#,
        );
        assert_eq!(
            node_security_of::<Everything>(&node).err(),
            Some(if cfg!(feature = "access-extauth-pubkey") {
                OpenRefusal::SecurityMaterial
            } else {
                OpenRefusal::Security
            })
        );
    }

    /// A credential only wz refuses, a user without a password or a dictionary that holds no
    /// user, which upstream opens without authentication, is refused as a setting; a dictionary
    /// the open cannot read is refused as material, as upstream's open fails on it
    /// (`io/zenoh-transport/src/unicast/establishment/ext/auth/usrpwd.rs` @
    /// `.map_err(|e| zerror!("{S} Invalid user-password dictionary file: {}.", e))?;`). Turned red
    /// by a refusal that answers the two alike (`node_security_of`).
    #[cfg(feature = "access-extauth-usrpwd")]
    #[test]
    fn a_credential_only_wz_refuses_is_a_setting_and_an_unreadable_dictionary_material() {
        let refusal = |document: &str| node_security_of::<Everything>(&node_of(document)).err();
        assert_eq!(
            refusal(
                r#"{ transport: { auth: { usrpwd: { dictionary_file: "/nonexistent/wz-usrpwd" } } } }"#
            ),
            Some(OpenRefusal::SecurityMaterial)
        );
        assert_eq!(
            refusal(r#"{ transport: { auth: { usrpwd: { user: "someone" } } } }"#),
            Some(OpenRefusal::Security)
        );
        let empty = tempfile::NamedTempFile::new().expect("a temp file");
        let path = empty.path().to_str().expect("a UTF-8 path");
        assert_eq!(
            refusal(&format!(
                "{{ transport: {{ auth: {{ usrpwd: {{ dictionary_file: {path:?} }} }} }} }}"
            )),
            Some(OpenRefusal::Security)
        );
    }

    /// A config that names no pubkey key builds no authentication from it.
    #[test]
    fn a_config_without_pubkey_keys_builds_no_authentication() {
        let (auth, _policy) =
            node_security_of::<Everything>(&node_of("{}")).expect("nothing to refuse");
        assert!(auth.is_none());
    }
}
