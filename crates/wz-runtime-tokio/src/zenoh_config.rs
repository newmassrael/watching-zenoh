// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311y579 (G8) — emit a STOCK-zenoh JSON5 config, and validate a topology
//! before anything is started.
//!
//! ## What was missing
//!
//! [`WzConfig`](crate::config::WzConfig) is deliberately wz's own TYPED config,
//! positioned against zenoh's stringly JSON5 blob — illegal states
//! unrepresentable, no JSON pointer into an untyped tree. That is the right
//! shape for configuring wz. It is no help at all to anything that has to
//! configure a STOCK zenoh node: a wz deployment that stands up a zenohd
//! alongside itself, a test harness that wants the router to carry the same
//! transport parameters wz negotiated, an operator asking whether a topology
//! can work before spending a startup on it. For all of those, wz had no
//! schema to lean on and the answer was a hand-written JSON5 blob.
//!
//! This module closes that in both directions:
//!
//! * **emit** — `ZenohNodeConfig::to_json5` renders the config zenoh's own
//!   `-c` flag reads, with the key paths taken from the reference's
//!   `DEFAULT_CONFIG.json5` rather than from memory.
//! * **validate** — `ZenohNodeConfig::validate` answers "can this NODE work"
//!   WITHOUT starting it: an unknown link protocol, a node that can reach
//!   nothing, the QoS-with-lowlatency pair zenoh's own config documents as
//!   incompatible. `validate_for_build` adds the one verdict that depends on
//!   the reader — a scheme this build has no link backend for (R2070).
//! * **validate_topology** (R2070b) — the SET question the line above used to
//!   claim and could not keep. It said "can this topology work", but the
//!   receiver is one config and the body reads `self`; a dial nobody listens
//!   on, two nodes claiming one address, and a set of nothing but clients are
//!   all invisible from inside a single node. `validate_topology` takes the
//!   slice and answers them, and the wording here was corrected in the same
//!   round — a doc that promises a wider scope than the code has is worse
//!   than a missing check, because the reader stops looking.
//! * **ingest** (R311y842) — `ZenohNodeConfig::from_json5` reads the file
//!   `zenohd -c` reads.
//!
//! (The three item names in this module doc are CODE SPANS, not intra-doc
//! links, for the reason `json5`'s module doc records: a link from a
//! cfg-gated module's own `//!` doc to its own item does not resolve, while
//! the same link inside an ITEM's doc below does. Measured here under
//! `--features zenoh-config`, which is a feature set Layer C1bz never
//! selects, so nothing would have caught them.)
//!
//! ## Why the READ direction is the one that makes wz a replacement
//!
//! Emit and validate serve a wz deployment that stands a stock zenoh node up
//! NEXT to itself. Neither helps the operator who wants to stand wz up INSTEAD
//! of that node: until R311y842 every wz setting arrived as a bespoke
//! command-line flag, so the config file the deployment already had was an
//! input to nothing, and "drop-in" meant hand-translating a document into
//! ninety flags. A replacement that cannot read the deployment's own
//! configuration is not one.
//!
//! The reader is deliberately PARTIAL and says so out loud. wz models the
//! [`HONOURED_CONFIG_KEYS`] fraction
//! of the leaf keys a real zenohd resolves, and `ZenohConfigIngest::ignored`
//! names every key in the document that is not one of them.
//!
//! ⚠ The link above is spelled as a FULL PATH, like the `WzConfig` one at the
//! head of this doc and unlike every `[`Item`]` elsewhere in this file. A bare
//! form here resolves in no scope — measured, it cost Layer C1bz's budget one
//! over — because a MODULE doc is not resolved against this module's items the
//! way an ITEM's doc is.
//!
//! ⚠ R2230 (open-debt items 579 / 582) — this sentence used to carry the
//! fraction as two literals, "14 of the 111". Both were wrong when they were
//! read this round: the numerator had been stale for many rounds while nothing
//! measured it, and the denominator moved in this one. The numbers live in the
//! constants' own `.len()`, which `the_parts_of_the_upstream_surface_do_not_overlap`
//! pins and `scripts/lib/upstream_carries_the_surface.py` adjudicates against
//! the pinned binary; a third copy in prose is a claim nobody re-measures, which
//! is the whole shape of open-debt item 47. The alternative shapes are both worse: refusing an unknown key
//! makes the reader useless against a real config, and applying what it knows
//! while staying silent lets an operator believe a TLS root-CA path took
//! effect. The partition is also what a coverage census compares against the
//! upstream surface, which is why it is a value rather than a log line.
//!
//! ## Why the validator is worth having when zenoh will also complain
//!
//! Because zenoh complains at a different time and about a different thing. A
//! bad protocol scheme surfaces as a failed listener some milliseconds after
//! startup, in a log; a client with no way to reach anything does not fail at
//! all, it simply never connects. The defects below are the ones that are
//! cheap to state up front and expensive to diagnose from behaviour.
//!
//! Its judgment is not self-certified: `zenoh_config_emit_zenohd_interop`
//! spawns a REAL zenohd on an emitted config and requires it to come up AND
//! carry the parameters that were emitted, and pairs that with a config the
//! validator rejects, which the same zenohd also refuses.
//!
//! ## Scope
//!
//! The emitted surface is the topology-and-transport subset: mode, endpoints,
//! scouting, the transport parameters wz itself negotiates, adminspace and
//! timestamping. It is NOT the whole zenoh config, and does not pretend to be
//! — the routing / plugins / storages trees are a stock-zenoh concern wz has
//! no typed opinion about, and emitting defaults for them would be inventing
//! configuration rather than translating it. Everything omitted takes zenoh's
//! own default, which is what a partial JSON5 config means to zenoh.

// R311y844 — the names in the list of the module doc above are CODE SPANS, not
// intra-doc links. This module is `#[cfg(feature = "zenoh-config")]`, and a module doc's link to
// an item of its own module does not resolve in a gated module (the same link in an ITEM doc
// does). Layer C1bz runs on default features, so it cannot see this file at all: the count is a
// hand measurement, and it was 190-with-the-feature against a 189 budget until this stopped being
// a link. Kept out of the module doc, where it stood between two items of a list.

use core::fmt::Write as _;

// `pub use`, not a private import: the two `autoconnect` fields below are typed
// with these, so a consumer of this module has to be able to NAME them —
// R311y428's rule (a public constructor whose parameter type is unnameable
// through the facade cannot be called there).
pub use wz_codecs::whatami::{WhatAmI, WhatAmIMatcher};
// R2141 (open-debt item 223) — the policy types the two `autoconnect` keys
// resolve INTO, imported rather than mirrored here. A second two-spelling
// vocabulary in the reader is exactly the drift this module removes elsewhere
// (`mode` is matched against `WhatAmI::to_str` "so the two directions cannot
// disagree about a spelling"), and the reader's whole job is to produce the
// typed value a consumer installs. `wz-routing-graph` is a leaf crate over
// `wz-codecs`, so the `zenoh-config` feature pulling it adds no cycle; no
// footprint preset carries that feature.
pub use wz_routing_graph::{AutoConnectStrategies, AutoConnectStrategy};
// R2633 — the CONFIGURED link-weight row, re-exported rather than redefined:
// the type belongs beside `LinkEdgeWeight` (upstream keeps the row in its config
// crate and the map-building in its network layer), and a second definition here
// would let the reader and the router disagree about the same document.
use core::num::NonZeroU16;
use wz_routing_graph::Zid;
pub use wz_routing_graph::{link_weights_from_config, DuplicateLinkWeight, TransportWeight};
use wz_session_core::json::escape_into;
use wz_session_core::json5::{number_as_u64, Json5Value};
use wz_session_core::limit_binding::{LimitValue, Quota, UNBOUNDED};
use wz_session_core::limits::{RuntimeLimits, RUNTIME_LIMITS, SESSION_LIMITS};
use wz_session_core::policy_document::{EXT_MEMBER, RETIRED_MEMBER};
// R2652 — the ACL subject axis `link_protocols` is TYPED in the retained inputs,
// because upstream types it too; the reader therefore names the enum rather than
// carrying protocol text it has already validated.
use wz_session_core::link::InterceptorLink;
// `qos/network` is typed at the parse for the same reason: its priorities and congestion controls
// are enums upstream, so the reader holds the enum and not the text it has already validated.
use wz_session_core::qos::{CongestionControl, Priority};
// `qos/publication` names where a publication may go in the session's own vocabulary.
use wz_session_core::locality::Locality;
// Item 751 — what `gateway/south` reads into: the partition a node places its
// remotes by.
use wz_session_core::region_partition::{RegionFilter, SouthPartition, SouthSubregion};
use wz_session_core::zid_hex::zenoh_hex_to_zid;
// R2070b (open-debt item 486) — the topology pass compares endpoints, and the
// tested parser is the one the dial seam already uses. Writing a second
// splitter here would be a second opinion about IPv6 brackets and `#iface=`
// spans, which is exactly the kind of near-copy this module has been paying
// off all round.
use wz_session_core::locator::{parse_any_locator, AnyLocator, Proto};
// The one reading of `scouting/multicast/address`, which builds without this module read too.
use crate::config::scout_multicast_socket;

/// Link protocols a stock zenoh 1.5.0 can carry, read off the reference's own
/// `io/zenoh-links/*/src/lib.rs` `*_LOCATOR_PREFIX` constants plus
/// `zenoh-link-unixpipe`'s (which lives one module deeper). `quic-datagram`
/// is absent on purpose: its link crate declares the prefix `"quic"`, so it
/// shares a scheme rather than adding one.
pub const ZENOH_LINK_PROTOCOLS: &[&str] = &[
    "tcp",
    "udp",
    "tls",
    "quic",
    "serial",
    "unixsock-stream",
    "unixpipe",
    "vsock",
    "ws",
];

/// Every link scheme wz can serve, paired with the cargo feature that compiles
/// its backend in.
///
/// R2070 (open-debt item 487) — the catalogue, as opposed to
/// `crate::compiled_in_link_schemes()`, which is what ONE build has. Both
/// answers are needed and they are different sentences: a 2026-08-23 external
/// review read this tree and reported `ws` as a MISSING transport, when `ws`
/// is implemented, feature-gated, and carries two zenohd interop witnesses —
/// it simply is not on by default, and nothing said so in a place a reader
/// would find. This table is that place, and it is what lets
/// [`ConfigDefect::ProtocolNotCompiledIn`] end with the flag to flip instead
/// of leaving an operator to guess it.
///
/// The mapping is NOT the identity, which is the whole reason it is written
/// down: `unixsock-stream` is served by `transport-link-unixsock`, and a
/// message that derived the feature name from the scheme would be wrong for
/// exactly the scheme fewest people know by heart.
pub const LINK_SCHEME_FEATURES: &[(&str, &str)] = &[
    ("tcp", "transport-link-tcp"),
    ("udp", "transport-link-udp"),
    ("tls", "transport-link-tls"),
    ("quic", "transport-link-quic"),
    ("serial", "transport-link-serial"),
    ("unixsock-stream", "transport-link-unixsock"),
    ("unixpipe", "transport-link-unixpipe"),
    ("vsock", "transport-link-vsock"),
    ("ws", "transport-link-ws"),
];

/// The cargo feature that compiles in `scheme`'s link backend, if wz serves
/// that scheme at all. See [`LINK_SCHEME_FEATURES`].
pub fn link_scheme_feature(scheme: &str) -> Option<&'static str> {
    LINK_SCHEME_FEATURES
        .iter()
        .find(|(s, _)| *s == scheme)
        .map(|(_, feature)| *feature)
}

/// Which of a node's two endpoint lists an endpoint was read from.
///
/// An endpoint defect used to carry the endpoint STRING and nothing
/// about where it sat, so a reader told `"nonsense"` is malformed could not
/// tell whether to look under `listen/endpoints` or `connect/endpoints`. The
/// list is known at the moment the defect is raised and is what names the key,
/// so it travels with the defect rather than being guessed afterwards by
/// searching both lists for the string (which would name both keys for an
/// endpoint that appears in only one).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndpointList {
    /// `listen/endpoints`.
    Listen,
    /// `connect/endpoints`.
    Connect,
}

impl EndpointList {
    /// The config key path this list is read from.
    pub const fn key(self) -> &'static str {
        match self {
            EndpointList::Listen => "listen/endpoints",
            EndpointList::Connect => "connect/endpoints",
        }
    }
}

/// A reason a topology cannot work, stated before anything is started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigDefect {
    /// An endpoint with no `<proto>/<address>` split at all.
    MalformedEndpoint {
        /// The endpoint as given.
        endpoint: String,
        /// The list it was read from.
        list: EndpointList,
    },
    /// An endpoint whose protocol is not one stock zenoh carries. Catching
    /// this here matters because zenoh reports it as a listener that failed
    /// to open, well after startup and only in a log.
    UnknownProtocol {
        /// The endpoint as given.
        endpoint: String,
        /// The scheme that was not recognised.
        protocol: String,
        /// The list it was read from.
        list: EndpointList,
    },
    /// An endpoint whose protocol IS one stock zenoh carries, but which the
    /// binary judging the config was not built with — so the node this config
    /// starts cannot bind or dial it.
    ///
    /// R2070 (open-debt item 487) — this is the one defect that is a property
    /// of the READER rather than of the file, which is why it is reported only
    /// when [`ZenohNodeConfig::validate_for_build`] is told which schemes the
    /// reader has. A config emitted for a stock zenohd must NOT collect it:
    /// zenohd carries all nine, and narrowing the emit verdict to this build's
    /// features would reject files that are perfectly correct for their
    /// target.
    ProtocolNotCompiledIn {
        /// The endpoint as given.
        endpoint: String,
        /// The scheme this build has no link backend for.
        protocol: String,
        /// The list it was read from.
        list: EndpointList,
    },
    /// The same listen endpoint twice. zenoh binds them in order and the
    /// second fails with an address-in-use whose cause is not obvious from
    /// the message.
    DuplicateListenEndpoint {
        /// The repeated endpoint.
        endpoint: String,
    },
    /// The node has no way to reach any peer: nothing to connect to, nothing
    /// listening, and multicast scouting off. This one does not FAIL at
    /// runtime — the node starts cleanly and is simply alone forever, which
    /// is the most expensive kind of misconfiguration to diagnose.
    Unreachable,
    /// `qos` and `lowlatency` together. zenoh's own `DEFAULT_CONFIG.json5`
    /// states the LowLatency transport does not preserve QoS prioritisation
    /// and that the two are incompatible.
    QosWithLowlatency,
    /// A zero batch size. Nothing can be sent.
    ZeroBatchSize,
    /// A zero lease. Every link is instantly expired.
    ZeroLease,
    /// A zero accept timeout. Every inbound link is dropped before it can answer.
    ZeroAcceptTimeout,
    /// Zero accepts allowed mid-handshake. Every inbound link is closed on arrival.
    ZeroAcceptPending,
    /// Zero keepalives in a lease. Upstream divides the lease by it, so a session would
    /// panic when it started its link's keepalive.
    ZeroKeepAlive,
    /// Fewer than one link per session.
    ZeroMaxLinks,
}

impl core::fmt::Display for ConfigDefect {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            // The list is a field for a MACHINE reader (`finding`); the prose
            // stays what it was, so a C caller's message does not move with it.
            ConfigDefect::MalformedEndpoint { endpoint, .. } => {
                write!(f, "endpoint {endpoint:?} is not <proto>/<address>")
            }
            ConfigDefect::UnknownProtocol {
                endpoint, protocol, ..
            } => write!(
                f,
                "endpoint {endpoint:?} uses protocol {protocol:?}, which stock zenoh does not carry"
            ),
            // The feature comes from `LINK_SCHEME_FEATURES` rather than from
            // the scheme name: the mapping is not the identity, and the one
            // place it differs (`unixsock-stream` -> `transport-link-unixsock`)
            // is the scheme an operator is least likely to know by heart. A
            // scheme with no entry is possible only if wz cannot serve it at
            // all, and then the honest ending is silence, not a guess.
            ConfigDefect::ProtocolNotCompiledIn {
                endpoint, protocol, ..
            } => {
                write!(
                    f,
                    "endpoint {endpoint:?} uses protocol {protocol:?}, which stock zenoh \
                     carries but this build has no link backend for"
                )?;
                match link_scheme_feature(protocol) {
                    Some(feature) => write!(f, " (compile it in with the {feature} feature)"),
                    None => Ok(()),
                }
            }
            ConfigDefect::DuplicateListenEndpoint { endpoint } => {
                write!(f, "listen endpoint {endpoint:?} appears more than once")
            }
            ConfigDefect::Unreachable => write!(
                f,
                "nothing to connect to, nothing listening, and multicast scouting off"
            ),
            ConfigDefect::QosWithLowlatency => write!(
                f,
                "qos and lowlatency are mutually exclusive (zenoh DEFAULT_CONFIG.json5)"
            ),
            ConfigDefect::ZeroBatchSize => write!(f, "batch_size is 0"),
            ConfigDefect::ZeroLease => write!(f, "lease is 0"),
            ConfigDefect::ZeroAcceptTimeout => write!(f, "accept_timeout is 0"),
            ConfigDefect::ZeroAcceptPending => write!(f, "accept_pending is 0"),
            ConfigDefect::ZeroKeepAlive => write!(f, "keep_alive is 0"),
            ConfigDefect::ZeroMaxLinks => write!(f, "max_links is 0"),
        }
    }
}

/// A reason a set of nodes cannot form the network their configs describe —
/// a question no single config can be asked.
///
/// R2070b (open-debt item 486) — [`ZenohNodeConfig::validate`] judges ONE
/// node, and its doc said "this topology", which is a promise one receiver
/// cannot keep: the body reads `self` and has no channel through which
/// another node could be seen. Every defect below ends the same way — the
/// nodes start cleanly and nothing attaches — which is the failure
/// [`ConfigDefect::Unreachable`] calls the most expensive to diagnose, one
/// level up where nobody was looking.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TopologyDefect {
    /// A node dials an endpoint that no node in the set listens on.
    DanglingConnectTarget {
        /// Which node dials it — its `id` when the config states one, else
        /// its position in the slice.
        node: String,
        /// The connect endpoint as given.
        endpoint: String,
    },
    /// Two or more nodes claim the same concrete listen address. At most one
    /// of them can bind it.
    ListenEndpointCollision {
        /// The endpoint they share, as the first of them spells it.
        endpoint: String,
        /// Every node claiming it, in slice order.
        nodes: Vec<String>,
    },
    /// Every node is a `client`. A zenoh client dials and never listens
    /// (upstream `orchestrator.rs`'s `start_client` reads `connect` and
    /// scouting only, and binds no listener), so a set of them has nothing
    /// to attach to.
    NoNodeAccepts {
        /// Every node in the set, in slice order. The defect is about all of
        /// them, and a reader attaching it to the nodes it is about has to be
        /// told which those are rather than assume "all" means whatever set it
        /// last asked about.
        nodes: Vec<String>,
    },
    /// R2117 (open-debt item 498) — an endpoint DECLARED to be listened on by
    /// a node outside this set, that no node in the set dials.
    ///
    /// The control that makes declaring one safe. Widening the listener set
    /// from argv can only ever silence a `DanglingConnectTarget`, so without
    /// this a careless `--check-topology-external` would turn a real typo
    /// quiet -- the false-positive direction inverting, which is what the
    /// register item flagged as not-for-one-round. Every declaration has to
    /// EARN its place by answering something, so over-declaring is reported
    /// rather than free.
    UnusedExternalListener {
        /// The endpoint as declared.
        endpoint: String,
    },
    /// R2117 (open-debt item 498) — an endpoint declared external that a node
    /// IN the set already listens on.
    ///
    /// Not silenced and not merely redundant: the operator has said the set is
    /// a fragment at a point where it is not, so the report would credit an
    /// outside node for a dial this deployment answers itself. A reader acting
    /// on that goes looking for a machine that has nothing to do with it.
    ExternalShadowsListener {
        /// The endpoint as declared.
        endpoint: String,
        /// The node in the set that already answers it.
        node: String,
    },
    /// R2117 (open-debt item 498) — a declared external endpoint that does not
    /// parse as one.
    ///
    /// Reported HERE, unlike a malformed endpoint inside a config: that one is
    /// `ZenohNodeConfig::validate`'s to name and saying it twice would make one
    /// typo look like two faults. A string typed at argv has no per-node pass
    /// to be named by, so silence would be the only alternative -- and a
    /// declaration this pass cannot read is one that widens nothing while the
    /// operator believes it did.
    MalformedExternalListener {
        /// The endpoint as declared.
        endpoint: String,
    },
}

/// R2117 (open-debt item 498) — one dial that a DECLARED EXTERNAL listener
/// answered rather than a node in the set.
///
/// Not a defect and not nothing. A green verdict over a fragment rests on an
/// assumption the operator supplied at argv, and a report that swallowed it
/// would read exactly like a closed deployment that checks out on its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternallyAnswered {
    /// Which node dials it.
    pub node: String,
    /// The connect endpoint as given.
    pub endpoint: String,
}

/// R2117 (open-debt item 498) — what a set verdict says when the set is a
/// FRAGMENT: the defects, and the assumptions the answer rests on.
///
/// Two fields rather than one list, because they are read differently: a
/// defect stops the deployment and an assumption is shown beside a verdict
/// that passed. Folding the second into the first would fail a deployment for
/// being a fragment, which is the state this whole axis exists to make
/// checkable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TopologyVerdict {
    /// Every reason the set cannot form its network.
    pub defects: Vec<TopologyDefect>,
    /// Every dial an external declaration answered, in slice order.
    pub externally_answered: Vec<ExternallyAnswered>,
}

impl core::fmt::Display for TopologyDefect {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            TopologyDefect::DanglingConnectTarget { node, endpoint } => write!(
                f,
                "{node} connects to {endpoint:?}, which no node here listens on"
            ),
            TopologyDefect::ListenEndpointCollision { endpoint, nodes } => write!(
                f,
                "listen endpoint {endpoint:?} is claimed by {}",
                nodes.join(", ")
            ),
            TopologyDefect::NoNodeAccepts { .. } => write!(
                f,
                "every node is a client, and a zenoh client never listens"
            ),
            TopologyDefect::UnusedExternalListener { endpoint } => write!(
                f,
                "{endpoint:?} was declared external and no node here dials it, \
                 so it widens the set without answering anything"
            ),
            TopologyDefect::ExternalShadowsListener { endpoint, node } => write!(
                f,
                "{endpoint:?} was declared external and {node} in this set \
                 already listens on it"
            ),
            TopologyDefect::MalformedExternalListener { endpoint } => write!(
                f,
                "{endpoint:?} was declared external and is not an endpoint this \
                 reader can parse"
            ),
        }
    }
}

/// What an endpoint says about WHERE it is, reduced to the part two endpoints
/// can be compared on.
#[derive(Debug, Clone, PartialEq, Eq)]
enum EndpointHost {
    /// A wildcard bind (`0.0.0.0`, `[::]`) — it answers on every interface,
    /// so it can serve a dial addressed to any host.
    Any,
    /// A literal address. Two different literals are two different hosts.
    Ip(std::net::IpAddr),
    /// A DNS name, unresolved on purpose (resolution is the dial layer's job
    /// and would make this verdict depend on the network it is judging).
    Name(String),
}

/// An endpoint reduced to what a topology question needs, or `None` when the
/// string does not parse — which [`ZenohNodeConfig::validate`] already reports
/// per node and this pass must not report a second time.
#[derive(Debug, Clone, PartialEq, Eq)]
enum EndpointFace {
    /// An IP-family endpoint: the two things that must agree for a dial to
    /// land, plus the host that may or may not pin one machine.
    Ip {
        /// The scheme, compared as the parsed value rather than as text.
        proto: Proto,
        /// The host, to whatever precision the string states it.
        host: EndpointHost,
        /// The port.
        port: u16,
    },
    /// A serial / unixsock / unixpipe / vsock endpoint, whose address IS its
    /// whole string. Compared verbatim, because none of them has a host part
    /// this pass could reason about.
    NonIp(String),
}

impl EndpointFace {
    fn of(endpoint: &str) -> Option<EndpointFace> {
        match parse_any_locator(endpoint).ok()? {
            AnyLocator::Ip(ip) => Some(EndpointFace::Ip {
                proto: ip.proto,
                host: if ip.addr.ip().is_unspecified() {
                    EndpointHost::Any
                } else {
                    EndpointHost::Ip(ip.addr.ip())
                },
                port: ip.addr.port(),
            }),
            AnyLocator::Named {
                proto, host, port, ..
            } => Some(EndpointFace::Ip {
                proto,
                host: EndpointHost::Name(host),
                port,
            }),
            _ => Some(EndpointFace::NonIp(String::from(endpoint))),
        }
    }

    /// Whether a dial to `self` could be answered by a node listening on
    /// `listener`.
    ///
    /// Deliberately ASYMMETRIC and deliberately generous: a pair this cannot
    /// rule out is treated as a match, because the defect it feeds is a
    /// negative ("nobody listens on it") and a false positive there would tell
    /// an operator their working deployment is broken. A name and a literal
    /// are therefore compatible — the name might resolve to it, and only the
    /// network knows.
    fn could_be_answered_by(&self, listener: &EndpointFace) -> bool {
        match (self, listener) {
            (
                EndpointFace::Ip {
                    proto: dp,
                    host: dh,
                    port: dport,
                },
                EndpointFace::Ip {
                    proto: lp,
                    host: lh,
                    port: lport,
                },
            ) => {
                if dp != lp || dport != lport {
                    return false;
                }
                match (dh, lh) {
                    // A wildcard listen answers whatever addressed it.
                    (_, EndpointHost::Any) | (EndpointHost::Any, _) => true,
                    // Two literals, or two names, are comparable and decide it.
                    (EndpointHost::Ip(a), EndpointHost::Ip(b)) => a == b,
                    (EndpointHost::Name(a), EndpointHost::Name(b)) => a == b,
                    // A name against a literal: unresolvable here, so allowed.
                    _ => true,
                }
            }
            (EndpointFace::NonIp(a), EndpointFace::NonIp(b)) => a == b,
            _ => false,
        }
    }

    /// Whether this listen endpoint pins ONE machine, and so whether a second
    /// node claiming the same string is necessarily a collision.
    ///
    /// A wildcard does not: two nodes on two machines both bind `0.0.0.0`
    /// legitimately, every day. Nor does loopback: `127.0.0.1:7447` on two
    /// machines is two separate, working (if unreachable) binds. Nor does a
    /// path-shaped scheme, since two machines each have their own `/tmp`.
    /// What is left — a routable literal, or a name, which resolves to one
    /// host — is a claim only one node can win.
    fn pins_one_machine(&self) -> bool {
        match self {
            EndpointFace::Ip { host, .. } => match host {
                EndpointHost::Any => false,
                EndpointHost::Ip(addr) => !addr.is_loopback(),
                EndpointHost::Name(_) => true,
            },
            EndpointFace::NonIp(_) => false,
        }
    }
}

/// Every reason this SET of nodes cannot form the network its configs
/// describe, in a stable order.
///
/// R2070b (open-debt item 486) — the sibling of
/// [`ZenohNodeConfig::validate_for_build`], not an extension of it. The
/// defects here cannot be asked of one config, so folding them into the
/// per-node verdict would hand a single-node caller a false positive on every
/// one of them; and each is a question about the SET, which is why the set is
/// the receiver.
///
/// The slice is read as a CLOSED deployment: "no node listens on it" means no
/// node *here*. A set that is a fragment of a larger network — a node dialing
/// an external zenohd, say — will collect
/// [`TopologyDefect::DanglingConnectTarget`] for the endpoints it reaches
/// outward on, and that is the correct answer to the question this function
/// asks rather than a defect in it. Nothing is inferred about the network:
/// no name is resolved and no address is probed, so the verdict is a property
/// of the configs and reproduces without a network to run on.
///
/// A malformed or unknown-protocol endpoint is NOT reported here.
/// [`ZenohNodeConfig::validate`] already names it per node, and saying it
/// twice would make one typo look like two faults.
pub fn validate_topology(nodes: &[ZenohNodeConfig]) -> Vec<TopologyDefect> {
    validate_topology_with_external(nodes, &[]).defects
}

/// R2117 (open-debt item 498) — the same question asked of a FRAGMENT: a set
/// of nodes that attaches to one or more listeners this deployment does not
/// manage.
///
/// # Why the closed reading needed a widening rather than a softening
///
/// [`validate_topology`]'s contract is a closed deployment, and that is the
/// right default: "no node listens on it" naming no node *here* is what makes
/// a dangling dial findable at all. But the shape this project is measured
/// against -- a set of wz nodes attached to a stock zenohd somebody else runs
/// -- is a fragment, and against it every outward dial came back a defect. The
/// verdict was correct and the surface was unusable for the common case.
///
/// So the operator NAMES the outside listeners, and the set is widened by
/// exactly what they named. Nothing is resolved or probed: an external
/// endpoint is compared by the same `EndpointFace` rules a listener inside
/// the set is, so the verdict stays a property of the documents plus the argv.
///
/// # Why declaring one is not free
///
/// Widening the listener set can only silence a defect, so a careless
/// declaration turns a real typo quiet -- the false-positive direction
/// inverting, which is the trade the register item said one round must not
/// make alone. It is not made here either: the widening is BIDIRECTIONAL.
/// A declaration that answers no dial is [`TopologyDefect::UnusedExternalListener`],
/// one the set already answers is [`TopologyDefect::ExternalShadowsListener`],
/// and one that does not parse is [`TopologyDefect::MalformedExternalListener`].
/// Every dial an external declaration DID answer comes back in
/// [`TopologyVerdict::externally_answered`], so a green verdict shows the
/// assumption it rests on instead of reading like a closed deployment.
///
/// [`TopologyDefect::NoNodeAccepts`] is also conditioned on it, and has to be:
/// a set of clients attached to an external router is the single most ordinary
/// fragment there is, and reporting "every node is a client" at it would fail
/// the very deployment this widening exists to serve.
pub fn validate_topology_with_external(
    nodes: &[ZenohNodeConfig],
    external: &[String],
) -> TopologyVerdict {
    let unlabelled: Vec<LabelledNode<'_>> = nodes
        .iter()
        .map(|config| LabelledNode::new(None, config))
        .collect();
    validate_labelled_topology(&unlabelled, external)
}

/// One node of a topology verdict, with the name its CALLER calls it by.
///
/// A verdict names its nodes, and until this type the only names
/// available were the config's own `id` (a zid, hex, which is a machine
/// identity rather than a label anybody chose) or the slice position. A caller
/// that holds its nodes under names of its own — an inspector listing them, a
/// deployment file keyed by host — could not have a defect say which one it
/// meant without translating positions back, which is a second copy of an
/// ordering the verdict already had.
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct LabelledNode<'a> {
    /// The name every defect about this node spells it with. `None` leaves the
    /// choice to the config's `id`, then to [`positional_node_name`].
    pub label: Option<&'a str>,
    /// The node's config.
    pub config: &'a ZenohNodeConfig,
}

impl<'a> LabelledNode<'a> {
    /// A node under `label`, or under the default name when `label` is `None`.
    pub fn new(label: Option<&'a str>, config: &'a ZenohNodeConfig) -> Self {
        LabelledNode { label, config }
    }
}

/// How a node with neither a caller's label nor an `id` is named: by its
/// position in the slice the verdict was asked about, `node[<index>]`.
///
/// One function rather than a format string at each use, because the same
/// spelling is what a reader who refused to read a config has to fall back on,
/// and two spellings of one position would let a defect and a refusal about
/// the same node look like they were about two.
pub fn positional_node_name(index: usize) -> String {
    format!("node[{index}]")
}

/// [`validate_topology_with_external`], for nodes the caller has named.
///
/// The verdict is the same one -- this is the body it delegates to, not a
/// second implementation -- and only the spelling of a node differs. A label
/// is a NAME and not an identity: two nodes given the same label are still two
/// nodes, counted by slice position, and a collision between them is reported
/// as it would be for two nodes that share an `id`.
pub fn validate_labelled_topology(
    nodes: &[LabelledNode<'_>],
    external: &[String],
) -> TopologyVerdict {
    // The node's name is built ONCE, here, so every defect below spells the
    // same node the same way. Two call sites deriving it independently is two
    // places for the identity to drift from the row it labels.
    let named: Vec<(String, &ZenohNodeConfig)> = nodes
        .iter()
        .enumerate()
        .map(|(i, node)| {
            let name = match (node.label, &node.config.id) {
                (Some(label), _) => String::from(label),
                (None, Some(id)) => id.clone(),
                (None, None) => positional_node_name(i),
            };
            (name, node.config)
        })
        .collect();

    let listeners: Vec<EndpointFace> = named
        .iter()
        .flat_map(|(_, node)| node.listen.iter())
        .filter_map(|endpoint| EndpointFace::of(endpoint))
        .collect();

    let mut out = Vec::new();

    // R2117 (open-debt item 498) — the declared outside listeners, parsed by
    // the SAME reader the set's own listen endpoints go through. A string that
    // does not parse is named rather than dropped: dropping it would widen
    // nothing while the operator believes it did.
    let mut outside: Vec<(String, EndpointFace)> = Vec::new();
    for endpoint in external {
        match EndpointFace::of(endpoint) {
            Some(face) => outside.push((endpoint.clone(), face)),
            None => out.push(TopologyDefect::MalformedExternalListener {
                endpoint: endpoint.clone(),
            }),
        }
    }
    // A declaration the set already answers is reported against the node that
    // answers it, so the reader is sent to the config that makes the
    // declaration wrong rather than to the machine it names.
    for (endpoint, face) in &outside {
        if let Some((name, _)) = named.iter().find(|(_, node)| {
            node.listen.iter().any(|l| {
                EndpointFace::of(l).is_some_and(|listener| face.could_be_answered_by(&listener))
            })
        }) {
            out.push(TopologyDefect::ExternalShadowsListener {
                endpoint: endpoint.clone(),
                node: name.clone(),
            });
        }
    }

    let mut externally_answered = Vec::new();
    // "Accounted for", not "used". A declaration the set already answers is
    // reported as a SHADOW and must not also be reported as unused: the dial
    // it covers is satisfied internally, so it never reaches the outside pass.
    // Two findings for one mistake is the shape this file refuses one pass
    // over -- a malformed endpoint is named per node OR here, never both --
    // and the shadow is the more specific of the two, because it names the
    // config that makes the declaration wrong.
    let mut answered_something: Vec<bool> = outside
        .iter()
        .map(|(endpoint, _)| {
            out.iter().any(|d| {
                matches!(d, TopologyDefect::ExternalShadowsListener { endpoint: e, .. } if e == endpoint)
            })
        })
        .collect();
    for (name, node) in &named {
        for endpoint in &node.connect {
            let Some(face) = EndpointFace::of(endpoint) else {
                continue;
            };
            if listeners.iter().any(|l| face.could_be_answered_by(l)) {
                continue;
            }
            // Not answered here. Every external declaration that could answer
            // it is marked used -- all of them, not the first: two declarations
            // that both cover a dial are two claims about the deployment, and
            // crediting one would leave the other looking unused.
            let mut reached = false;
            for (at, (_, outside_face)) in outside.iter().enumerate() {
                if face.could_be_answered_by(outside_face) {
                    answered_something[at] = true;
                    reached = true;
                }
            }
            if reached {
                externally_answered.push(ExternallyAnswered {
                    node: name.clone(),
                    endpoint: endpoint.clone(),
                });
            } else {
                out.push(TopologyDefect::DanglingConnectTarget {
                    node: name.clone(),
                    endpoint: endpoint.clone(),
                });
            }
        }
    }
    for (at, (endpoint, _)) in outside.iter().enumerate() {
        if !answered_something[at] {
            out.push(TopologyDefect::UnusedExternalListener {
                endpoint: endpoint.clone(),
            });
        }
    }

    // A collision is reported ONCE, against the endpoint's first speller, with
    // every claimant listed — one finding about one address, rather than one
    // per node, which would turn a two-node clash into two separate reports of
    // the same fact.
    //
    // Claimants are counted by SLICE POSITION and not by name. A node that
    // lists the same endpoint twice is `ConfigDefect::DuplicateListenEndpoint`
    // and belongs to the per-node pass; deduplicating by name instead would
    // ALSO swallow the real collision between two nodes that share an `id`,
    // which is a worse trade than the one it saves.
    let mut seen: Vec<(EndpointFace, String, Vec<usize>)> = Vec::new();
    for (index, (_, node)) in named.iter().enumerate() {
        for endpoint in &node.listen {
            let Some(face) = EndpointFace::of(endpoint) else {
                continue;
            };
            if !face.pins_one_machine() {
                continue;
            }
            match seen.iter_mut().find(|(f, _, _)| *f == face) {
                Some((_, _, claimants)) => {
                    if !claimants.contains(&index) {
                        claimants.push(index);
                    }
                }
                None => seen.push((face, endpoint.clone(), vec![index])),
            }
        }
    }
    for (_, endpoint, claimants) in seen {
        if claimants.len() > 1 {
            out.push(TopologyDefect::ListenEndpointCollision {
                endpoint,
                nodes: claimants.iter().map(|i| named[*i].0.clone()).collect(),
            });
        }
    }

    // Upstream `start_client` (`zenoh/src/net/runtime/orchestrator.rs`) reads
    // `connect` and the scouting block and binds no listener, so a set with no
    // router and no peer has nobody to attach to. An EMPTY set is not this
    // defect: it describes no deployment, and answering it would be answering
    // a question nobody asked.
    //
    // R2117 (open-debt item 498) — and NOT when an outside listener was
    // declared. A set of clients attached to a router somebody else runs is
    // the most ordinary fragment there is; reporting "every node is a client"
    // at it would fail the exact deployment this widening exists to serve. The
    // declaration is what makes the difference, and an empty one leaves the
    // closed reading exactly as it was.
    if outside.is_empty()
        && !named.is_empty()
        && named.iter().all(|(_, node)| node.mode == WhatAmI::Client)
    {
        out.push(TopologyDefect::NoNodeAccepts {
            nodes: named.iter().map(|(name, _)| name.clone()).collect(),
        });
    }

    TopologyVerdict {
        defects: out,
        externally_answered,
    }
}

/// R2593 — the TCP socket buffers a node sets for a whole link kind, the four
/// `transport/link/{tcp,tls}/{so_rcvbuf,so_sndbuf}` leaves.
///
/// Grouped because they are one layer upstream: `TcpConfigurator` and
/// `TlsConfigurator` each render their pair into the parameter string merged
/// under every endpoint of their kind
/// (`io/zenoh-links/zenoh-link-tcp/src/utils.rs` @ `ps.push((TCP_SO_SND_BUF, &tx_buffer_size));`).
/// Upstream types each `Option<u32>`, so a value past `u32::MAX` is refused
/// at ingest as it is there.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LinkSocketBuffers {
    /// `transport/link/tcp/so_rcvbuf`.
    pub tcp_so_rcvbuf: Option<u32>,
    /// `transport/link/tcp/so_sndbuf`.
    pub tcp_so_sndbuf: Option<u32>,
    /// `transport/link/tls/so_rcvbuf`.
    pub tls_so_rcvbuf: Option<u32>,
    /// `transport/link/tls/so_sndbuf`.
    pub tls_so_sndbuf: Option<u32>,
}

/// Admin-space exposure of the emitted node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AdminspaceConfig {
    /// `adminspace/permissions/read`.
    pub read: bool,
    /// `adminspace/permissions/write`.
    pub write: bool,
}

/// A credential read from a config, which a `Debug` print of the config must not show.
///
/// [`ZenohNodeConfig`] derives `Debug`, and a node's config is printed: in assertion failures, in
/// logs a host writes of what it started with, in a bug report. A password held as a plain
/// `String` would be in every one of them. This type holds the text, hands it out only through
/// [`Self::expose`] (the one place a reader of the code has to look to see it used), and prints
/// as `SecretText(<redacted>)`. It compares by value so the config still compares.
#[derive(Clone, PartialEq, Eq)]
pub struct SecretText(String);

impl SecretText {
    /// Hold `text` as a secret.
    pub fn new(text: impl Into<String>) -> Self {
        Self(text.into())
    }

    /// The text. Called where the credential is presented, and nowhere else.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl core::fmt::Debug for SecretText {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("SecretText(<redacted>)")
    }
}

/// The topology-and-transport subset of a stock zenoh node's config.
///
/// Every field maps to exactly one zenoh config key (named in its doc), so a
/// reader can move between this struct and `DEFAULT_CONFIG.json5` without a
/// translation table — the same rule the `dissect` field names follow.
///
/// R311y849 dropped `Eq` from the derive and kept `PartialEq`. `connect/retry`
/// carries upstream's `period_increase_factor`, which is an `f64`
/// (`connection_retry.rs:36`), and `Eq` is a promise of reflexivity that no
/// float type can make. [`RetryPolicy`](crate::retry_period::RetryPolicy) is
/// `PartialEq`-only for exactly this reason, so the bound was going to be lost
/// at whichever key first carried a real number. Nothing keyed a map or a set on
/// this struct (checked, not assumed), so the removal costs no caller anything —
/// and the honest alternative, an `Eq` impl written by hand over a field that
/// can be NaN, is a lie the compiler would then trust.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct ZenohNodeConfig {
    /// `mode`.
    pub mode: WhatAmI,
    /// `listen/endpoints`.
    pub listen: Vec<String>,
    /// `connect/endpoints`.
    pub connect: Vec<String>,
    /// `scouting/multicast/enabled`.
    pub multicast_scouting: bool,
    /// R2567 — `transport/auth/usrpwd/dictionary_file`, the responder-side
    /// `user:password` table's path.
    ///
    /// `None` = the key is absent, which is NOT the same as an empty table: a
    /// node with no dictionary does not respond to usrpwd at all, whereas a
    /// dictionary that parses to zero users is a configured responder holding
    /// nobody. `UsrPwdMethod::responder` folds the latter to "not a responder"
    /// deliberately, matching upstream's `from_config`, but the distinction has
    /// to survive this far to be foldable at all.
    ///
    /// Carrying the PATH rather than the loaded table keeps this struct a
    /// faithful mirror of the config file — every field maps to exactly one key,
    /// as this struct's contract says — and leaves the read to
    /// [`UsrPwdStore::from_dictionary_file`](crate::extauth_usrpwd_store::UsrPwdStore::from_dictionary_file),
    /// which is where the filesystem belongs.
    pub usrpwd_dictionary_file: Option<String>,
    /// `transport/auth/usrpwd/user`, the name this node presents when it DIALS a peer that
    /// demands usrpwd: the initiator half of the credential whose responder half is the
    /// dictionary above. `None` is a node that presents none.
    pub usrpwd_user: Option<String>,
    /// `transport/auth/usrpwd/password`, the password that goes with [`Self::usrpwd_user`]. Held
    /// as a [`SecretText`] so a print of the config does not show it. Upstream requires the two
    /// together; the reader keeps each as stated and the open refuses half a credential.
    pub usrpwd_password: Option<SecretText>,
    /// R2627 — `transport/auth/pubkey/public_key_pem`, the node's RSA public key
    /// as inline PEM text.
    ///
    /// The four `pubkey_*` fields below carry the config's TEXT and PATHS, not a
    /// loaded key, for the reason `usrpwd_dictionary_file` does: parsing a config
    /// must not depend on the machine it is parsed on, and this ingest also
    /// VALIDATES configs destined for other nodes. The pairing rules (inline PEM
    /// before files, half a pair is an error, a mismatched pair is refused) are
    /// applied by `extauth_pubkey_store::keypair_from_config`, which takes these
    /// four as one `PubKeyPemConfig` so that decision lives in one place.
    ///
    /// They are unconditional rather than gated on `access-extauth-pubkey`, again
    /// like the usrpwd path: the ingest is how a config is judged, and whether
    /// this build compiled the pubkey method must not change which files it
    /// accepts.
    pub pubkey_public_key_pem: Option<String>,
    /// R2627 — `transport/auth/pubkey/private_key_pem`. See `pubkey_public_key_pem`.
    pub pubkey_private_key_pem: Option<String>,
    /// R2627 — `transport/auth/pubkey/public_key_file`. See `pubkey_public_key_pem`.
    pub pubkey_public_key_file: Option<String>,
    /// R2627 — `transport/auth/pubkey/private_key_file`. See `pubkey_public_key_pem`.
    pub pubkey_private_key_file: Option<String>,
    /// R2063 (open-debt item 214) — `routing/peer/mode`, a
    /// [`WZ_EXTENSION_CONFIG_KEYS`] member since R2230.
    ///
    /// `true` selects full link-state peering, `false` peer-to-peer. A `bool`
    /// and not a two-variant enum because that is the shape the sink already
    /// has — `wz-ap-demo`'s `--peer-mode` parses to `full_linkstate: bool` —
    /// and a third spelling here would be a type the reader converts and
    /// nothing else consumes.
    ///
    /// ⛔ R2231 (open-debt item 584) — THIS DOC USED TO SAY `true` IS
    /// "upstream's `linkstate`, the default". That is false against the pinned
    /// 1.10.0 and the correction is the point, not a wording fix: upstream
    /// DELETED full-linkstate peer routing. 1.5.0 had two peer HATs
    /// (`hat/linkstate_peer` and `hat/p2p_peer`) and this key chose between
    /// them; 1.10.0 has one (`hat/peer`), and BOTH of its `Network::new` call
    /// sites pass a literal `false` for the `full_linkstate` parameter
    /// (`net/protocol/network.rs:153-157` names it; `hat/peer/mod.rs:207` and
    /// `:242` pass it). There is no path by which a stock 1.10.0 peer floods a
    /// topology edge.
    ///
    /// So this is a capability wz HAS and upstream no longer does — a wz
    /// extension, on the owner's decision of 2026-08-31, taken in the same
    /// terms as the config-key split: keep the behaviour so an existing
    /// deployment still comes up, and stop calling it upstream parity so the
    /// surface's name stays true.
    ///
    /// ⚠ The reversal is ALREADY GATED and needs no second instrument: if
    /// upstream ever restores full-linkstate peering it restores this config
    /// key with it, `upstream_carries_the_surface.py` then reads the key as
    /// CARRIED rather than discarded, and reds — which is the signal to move
    /// the key back onto the surface and re-examine this claim with it.
    ///
    /// ⚠ WHAT THIS HONOURS, precisely: it switches the DISCOVERY plane
    /// (link-state ingest and re-flood) so a wz peer can learn and
    /// gossip-autoconnect inside a default-configured zenoh subsystem. The
    /// demo's own `--peer-mode` doc is explicit that the DATA plane in
    /// `peer-to-peer` is not claimed, and reading the key does not widen that.
    pub peer_linkstate: bool,
    /// `transport/link/tx/batch_size`.
    pub batch_size: u16,
    /// `transport/link/tx/lease` (milliseconds).
    pub lease_ms: u64,
    /// `transport/link/tx/sequence_number_resolution`: the width of the frame sequence numbers
    /// this node OFFERS in its InitSyn, which both ends then take the smaller of
    /// (`io/zenoh-transport/src/unicast/establishment/accept.rs` @
    /// `res.set(Field::FrameSN, i_fsn_res.min(m_fsn_res));`), and states in the Join of a
    /// group it is a member of. Upstream's transport manager reads the key into its own resolution
    /// (`io/zenoh-transport/src/manager.rs` @
    /// `resolution.set(Field::FrameSN, *link.tx().sequence_number_resolution());`).
    pub sn_resolution: crate::policy::SnResolution,
    /// `transport/link/tx/keep_alive`: keepalives in one lease, so a session sends one whenever
    /// its line has been idle for the lease divided by this. Read by the zenoh-c session
    /// ([`C_ABI_SESSION_HONOURED_KEYS`]), which divides its own lease as upstream does
    /// (`io/zenoh-transport/src/unicast/universal/transport.rs` @
    /// `/ self.manager.config.unicast.keep_alive as u32;`); upstream's default is 4
    /// (`commons/zenoh-config/src/defaults.rs` @ `keep_alive: 4,`).
    pub keep_alive: u32,
    /// `transport/unicast/open_timeout`, in ms: how long one open of an endpoint, its dial and
    /// its handshake, may take before it is given up, as upstream bounds `open_transport_unicast`
    /// (`session_open::open_within`); upstream's default is [`UPSTREAM_OPEN_TIMEOUT_MS`].
    pub open_timeout_ms: u64,
    /// `transport/unicast/accept_timeout`, in ms: how long an inbound link gets to complete its
    /// handshake. Read by the zenoh-c session's accept loop ([`C_ABI_SESSION_HONOURED_KEYS`]);
    /// upstream's default is ten seconds (`commons/zenoh-config/src/defaults.rs` @
    /// `accept_timeout: 10_000,`).
    pub accept_timeout_ms: u64,
    /// `transport/unicast/accept_pending`: how many inbound links may be mid-handshake at once,
    /// upstream's default a hundred (`accept_pending: 100,`).
    pub accept_pending: usize,
    /// R2925 — `transport/link/tx/queue/size/*` (batches per priority, each in
    /// upstream's `1..=16`) and the two congestion waits,
    /// `.../congestion_control/drop/wait_before_drop` and
    /// `.../congestion_control/block/wait_before_close` (microseconds, as
    /// upstream's). The session takes them through `SessionInitParams`: its
    /// senders spend the waits, and its links' writer queues take the sizes at
    /// Established.
    pub tx_queue: wz_session_core::session_init_params::TxQueueConf,
    /// `transport/link/rx/max_message_size`, the largest message a session
    /// rejoins from fragments (bytes). The session takes it through
    /// `SessionInitParams`, and its reassembly ends a chain that would pass it;
    /// the build's reassembly slot bounds it from above. Beside it
    /// `transport/link/rx/buffer_size`, the read storage each stream link the
    /// session wires pools (bytes), wz's `--rx-buffer-size`.
    pub link_rx: wz_session_core::session_init_params::LinkRxConf,
    /// `transport/unicast/max_links`.
    pub max_links: usize,
    /// `transport/unicast/max_sessions` — how many unicast sessions a node
    /// admits at once.
    ///
    /// R2758. Upstream enforces this in the transport manager, under the
    /// session-table guard and immediately after its connection-to-self check
    /// (`io/zenoh-transport/src/unicast/manager.rs` @ `max_sessions`): a peer
    /// arriving at the limit is denied with `close::reason::INVALID` rather
    /// than admitted and torn down later. wz's accept loop holds the same
    /// table, so the bound is the same comparison against its length.
    ///
    /// ⚠ NOT a tuning knob — it is the only bound on how many half-open peers
    /// a node will carry, which is why upstream checks it before it builds
    /// anything for the arrival.
    pub max_sessions: usize,
    /// `transport/unicast/qos/enabled`.
    pub qos: bool,
    /// `transport/unicast/lowlatency`.
    pub lowlatency: bool,
    /// `transport/unicast/compression/enabled`.
    pub compression: bool,
    /// `timestamping/enabled`.
    pub timestamping: bool,
    /// R2626 — `timestamping/drop_future_timestamp`.
    ///
    /// ⚠ A PLAIN BOOL, not a mode table, and that is upstream's asymmetry rather
    /// than a simplification here: its sibling `enabled` is a
    /// `ModeDependentValue<bool>` resolved against the node's whatami, while
    /// this one is read once. It is therefore parsed with `want_bool` and NOT
    /// `want_bool_for_mode`, and it is absent from `MODE_TABLE_UPSTREAM_KEYS`
    /// for the same reason.
    pub drop_future_timestamp: bool,
    /// Item 751 — `gateway/south`: how this node partitions its remotes into
    /// subregions, read through [`gateway_south_of`].
    ///
    /// A plain value with the preset as its default rather than an `Option`,
    /// because upstream's `DEFAULT_CONFIG.json5` states `south: "auto"` and a
    /// resolved tree therefore answers it for a silent file. The partition
    /// reaches the node as `--gateway-south` (`RouterForwarder::with_south_partition`),
    /// which the router-hat and peer run-modes take.
    pub gateway_south: SouthPartition,
    /// `adminspace` — `None` leaves the block out entirely, which is not the
    /// same as emitting `enabled: false`: an omitted key takes zenoh's
    /// default, and saying so explicitly is a decision the caller should have
    /// to make rather than inherit.
    pub adminspace: Option<AdminspaceConfig>,
    /// R311y844 — the ten below are keys wz ALREADY acts on, which the reader
    /// could not be told until this round. `Option` where a real zenohd
    /// resolves the key to `null` when unset (measured by execution, not read
    /// off a document): a `None` here is "the file gave no instruction", which
    /// is a different fact from any value this struct could invent, and
    /// [`ZenohNodeConfig::to_json5`] leaves those keys out rather than
    /// asserting a default zenoh did not state.
    ///
    /// `id` — the zid, hex. wz's `--zid`.
    pub id: Option<String>,
    /// `namespace` — the keyexpr prefix. wz's `--namespace`.
    pub namespace: Option<String>,
    /// `queries_default_timeout`, milliseconds. wz's `--query-timeout-ms`.
    pub queries_default_timeout_ms: Option<u64>,
    /// `routing/interests/timeout`, milliseconds. wz's `--interest-timeout`,
    /// which names this key in its own parse site.
    pub interests_timeout_ms: Option<u64>,
    /// `scouting/timeout`, milliseconds. wz's `--scout-timeout-ms`.
    pub scouting_timeout_ms: Option<u64>,
    /// R2950 — `scouting/delay`, milliseconds: how long a PEER's open waits for
    /// its configured peers before returning without them
    /// (`zenoh/src/net/runtime/orchestrator.rs` @
    /// `&& tokio::time::timeout(delay, self.state.start_conditions.notified())`).
    /// `None` is the key's absence; the default is upstream's 500.
    pub scouting_delay_ms: Option<u64>,
    /// R2950 — `open/return_conditions/connect_scouted`: whether a peer's open
    /// waits for its peers at all. `None` is absence; upstream's default is
    /// `true`.
    pub open_connect_scouted: Option<bool>,
    /// `open/return_conditions/declares`: whether a peer's open also waits, within its start
    /// window, for the initial declarations of the peers it connected to
    /// (`zenoh/src/net/protocol/gossip.rs` @ `((!wait_declares) || whatami != WhatAmI::Peer)`).
    /// `None` is absence; upstream's default is `true`. Read by the zenoh-c session's peer open
    /// ([`C_ABI_SESSION_HONOURED_KEYS`]), which holds on the `DeclareFinal` each peer sends.
    pub open_declares: Option<bool>,
    /// `transport/multicast/qos/enabled`. wz's `--multicast-qos`. A real
    /// zenohd resolves this to `false`, so the default below is zenoh's.
    pub multicast_qos: bool,
    /// Open-debt item 913 — `transport/multicast/join_interval`, in ms: how often a
    /// multicast transport sends its JOIN. Read by the zenoh-c session for the groups it
    /// joins ([`C_ABI_SESSION_HONOURED_KEYS`]); upstream's default is 2500
    /// (`DEFAULT_CONFIG.json5` @ `join_interval: 2500,`).
    pub multicast_join_interval_ms: u64,
    /// `transport/multicast/max_sessions`: how many members a multicast transport holds at once.
    /// zenoh ignores the Join of a new member past it
    /// (`io/zenoh-transport/src/multicast/rx.rs` @
    /// `if zread!(self.peers).len() >= self.manager.config.multicast.max_sessions {`), and so does
    /// a group a wz node or a zenoh-c session joins (the demo's `--multicast-max-sessions`, the C
    /// ABI's group profile). Upstream's default is [`UPSTREAM_MULTICAST_MAX_SESSIONS`]; zero is a
    /// cap upstream takes, under which a group admits no member.
    pub multicast_max_sessions: usize,
    /// `transport/multicast/compression/enabled`: whether a multicast transport sends its data
    /// as batches with the one-byte `BatchHeader`, lz4-compressed when that is smaller. Read by
    /// the zenoh-c session for the groups it joins ([`C_ABI_SESSION_HONOURED_KEYS`]); multicast
    /// has no handshake, so a group's members must state the same. Upstream's default is `false`
    /// (`DEFAULT_CONFIG.json5` @ `compression: {`, under `multicast`), and 1.10.1 never read the
    /// key.
    pub multicast_compression: bool,
    /// `transport/shared_memory/enabled`. wz's `--shm`.
    ///
    /// A real zenohd resolves this to **`true`** — measured — while the demo's
    /// `--shm` is opt-in, so the two implementations disagree on the DEFAULT.
    /// The field carries zenoh's, because that is what an absent key means to
    /// the operator's file; the expansion still acts only on a value the
    /// document NAMED, so an unmentioned key changes no invocation.
    pub shared_memory: bool,
    /// R2957 — `transport/shared_memory/transport_optimization/enabled`:
    /// whether the session owns a shared-memory provider of its own
    /// (upstream's `ShmContext::new` @ `if *cfg.transport_optimization.enabled() {`).
    /// Read by the zenoh-c ABI's session, which hands that provider out
    /// through `z_obtain_shm_provider` and copies a large message into it
    /// ([`Self::shm_message_size_threshold`]). Default zenoh's, `true`.
    pub shm_transport_optimization: bool,
    /// R2957 — `transport/shared_memory/transport_optimization/pool_size`: the
    /// size in bytes of that provider, zenoh's default 16 MiB.
    pub shm_pool_size: u64,
    /// `transport/shared_memory/mode`: whether the shared-memory subsystem of the process is made
    /// when a session opens or at its first use. Applied by the open of a session
    /// ([`SESSION_HONOURED_KEYS`]); upstream's default is `lazy`
    /// (`commons/zenoh-config/src/lib.rs` @ `pub enum ShmInitMode {`).
    pub shm_init_mode: ShmInitMode,
    /// `transport/shared_memory/transport_optimization/message_size_threshold`: the size in bytes
    /// from which a plain payload is copied into the session's provider, so that it crosses a
    /// link that negotiated shared memory as a descriptor. Applied by a session
    /// ([`SESSION_HONOURED_KEYS`]); upstream's default is 3072
    /// (`commons/zenoh-config/src/defaults.rs` @ `message_size_threshold: 3072,`).
    pub shm_message_size_threshold: u64,
    /// `transport/shared_memory/transport_optimization/messages`: the messages that copy is made
    /// for, each one of [`DATA_MESSAGE_LITERALS`], in the order stated. A `delete` carries no
    /// payload and is accepted and copies nothing. Upstream's default is `put`, `query` and
    /// `reply`.
    pub shm_optimised_messages: Vec<String>,
    /// `transport/link/tls/root_ca_certificate`. wz's `--tls-ca`.
    pub tls_root_ca: Option<String>,
    /// `transport/link/tls/listen_certificate`. wz's `--tls-cert`.
    pub tls_listen_certificate: Option<String>,
    /// `transport/link/tls/listen_private_key`. wz's `--tls-key`.
    pub tls_listen_private_key: Option<String>,
    /// `transport/link/tls/connect_certificate`: the certificate chain a dial presents when the
    /// server asks for one (mutual TLS), a path to a PEM file.
    pub tls_connect_certificate: Option<String>,
    /// `transport/link/tls/connect_private_key`: the key of [`Self::tls_connect_certificate`].
    pub tls_connect_private_key: Option<String>,
    /// `transport/link/tls/enable_mtls`: a listener asks every peer for a certificate and
    /// verifies it against the root certificate. `None` is an unnamed key, which upstream
    /// resolves to `false`.
    pub tls_enable_mtls: Option<bool>,
    /// `transport/link/tls/verify_name_on_connect`: a dial checks the name it dials against the
    /// server's certificate. `None` is an unnamed key, which upstream resolves to `true`.
    pub tls_verify_name_on_connect: Option<bool>,
    /// `transport/link/tls/close_link_on_expiration`: a tls, quic or quic-datagram link closes
    /// when its peer's certificate chain expires, unless its locator states otherwise. wz's
    /// `--link-config <kind>#close_link_on_expiration=<bool>` for each of the three kinds, which
    /// is where upstream's inspectors render it. `None` is an unnamed key, which upstream
    /// resolves to `false`.
    pub tls_close_link_on_expiration: Option<bool>,
    /// `transport/link/protocols`: the whitelist of the link protocols this node makes. `None`
    /// is an unnamed key, which leaves every protocol the build carries open.
    pub link_protocols: Option<Vec<String>>,
    /// R2593 — `transport/link/tcp/so_rcvbuf`, `transport/link/tcp/so_sndbuf`,
    /// `transport/link/tls/so_rcvbuf` and `transport/link/tls/so_sndbuf`, in that
    /// order: the per-link-kind socket buffers upstream's tcp and tls
    /// inspectors render into every endpoint of their kind. wz's
    /// `--link-config <kind>#so_rcvbuf=<n>` / `so_sndbuf=<n>`. `None` is an
    /// unnamed key, which upstream resolves to "leave the kernel's default".
    pub link_socket_buffers: LinkSocketBuffers,
    /// `transport/link/unixpipe/file_access_mask`: the FIFO creation mode
    /// upstream's unixpipe inspector renders into every unixpipe endpoint as
    /// `file_mask`, under the endpoint's own parameters. wz's
    /// `--link-config unixpipe#file_mask=<n>`. `None` is an unnamed key, which
    /// leaves the link's own default (`unixpipe_pipeline::DEFAULT_FILE_MASK`).
    pub unixpipe_file_access_mask: Option<u32>,
    /// R311y845 — the three below say WHERE a node listens for its peers, and
    /// until this round wz's answer was a constant. `wz-ap-demo`'s `SCOUT_GROUP`
    /// was `224.0.0.224` compiled in, with a doc that named this very key as
    /// the upstream override and reasoned "not a CLI knob: zenoh exposes the
    /// override in its config, not its scouting API" — which was right about
    /// where the knob belongs and left the config unable to reach it.
    ///
    /// This is the sharpest shape of the R311y844 class rather than another
    /// instance of it: the socket layer has taken the group, the interface and
    /// the TTL as PARAMETERS since R311y454
    /// ([`McastSocketConfig`](crate::McastSocketConfig)), so wz could always
    /// have joined another group. A node that cannot be told where to look
    /// discovers nothing on a network that moved its group — and discovery is
    /// the first thing that has to work for a drop-in.
    ///
    /// `scouting/multicast/address` — the scouting socket, `<ip>:<port>`.
    /// A `SocketAddr` upstream, not a locator string (measured off
    /// `ScoutingMulticastConf::address`, `zenoh-config/src/lib.rs:500`), so
    /// `udp/224.0.0.224:7446` is NOT what this key carries.
    pub scout_multicast_address: Option<String>,
    /// `scouting/multicast/interface` — which interface's membership is
    /// installed and which one the beacon leaves by. `"auto"` is upstream's
    /// spelling of "pick one", and is carried through as given rather than
    /// resolved here: the socket layer already reads `None` as auto.
    pub scout_multicast_interface: Option<String>,
    /// `scouting/multicast/ttl` — the multicast hop limit. Upstream's default
    /// is `1` (one subnet); `None` leaves the OS default, which is also 1.
    pub scout_multicast_ttl: Option<u32>,
    /// R311y846 — `scouting/multicast/listen`: whether this node ANSWERS a
    /// Scout, upstream's "listen for scout messages on UDP multicast and reply
    /// to them" (`DEFAULT_CONFIG.json5:163`).
    ///
    /// The direction the three keys above do not cover. They say WHERE the node
    /// looks; this says whether anyone can find IT — and until R311y846 wz had
    /// no behaviour to attach it to at all, which is why it sat in
    /// `UNHONOURED_UPSTREAM_CONFIG_KEYS` while its siblings moved out.
    ///
    /// `Option<bool>` and NOT a plain `bool` defaulting to upstream's `true`,
    /// for the reason the three above are Options: a running zenohd resolves
    /// this key to `null`, so defaulting it here would make an unmentioned key
    /// indistinguishable from a stated one at the expansion boundary.
    pub scout_multicast_listen: Option<bool>,
    /// R2141 (open-debt item 223) — `scouting/multicast/autoconnect`: WHICH ROLES
    /// this node opens a session to when it discovers them on the group.
    ///
    /// The third direction, and the one that makes the other two do something.
    /// `address` / `interface` / `ttl` say where to look; `listen` says whether
    /// to be findable; this says what to DO about a node that answers. Until this
    /// round wz did nothing at all — a wz node could be findable and could
    /// resolve one dial target for a one-shot session (`--scout`), but had no
    /// counterpart to zenoh's `Runtime::autoconnect_all`, so the key sat in
    /// `UNHONOURED_UPSTREAM_CONFIG_KEYS` beside `_strategy` below.
    ///
    /// A [`WhatAmIMatcher`] and not a `Vec<WhatAmI>`, because that is what
    /// upstream's value IS once its mode row is selected
    /// (`ModeDependentValue<WhatAmIMatcher>`), and because an EMPTY set is a real
    /// instruction — `autoconnect: []` is what a stock ROUTER's config resolves
    /// to, and it means "dial nobody". `Some(empty)` and `None` are therefore
    /// different answers and the type keeps them apart.
    pub scout_multicast_autoconnect: Option<WhatAmIMatcher>,
    /// R2141 (open-debt item 223) — `scouting/multicast/autoconnect_strategy`:
    /// the tie-break applied once a discovered node's role is admitted, PER
    /// TARGET ROLE.
    ///
    /// This key is why item 223 was a design round and not the wiring round it
    /// claimed to be. Its value is
    /// `ModeDependentValue<TargetDependentValue<AutoConnectStrategy>>`: the outer
    /// layer is selected by THIS node's mode (resolved here, at read time), the
    /// inner by the DISCOVERED node's role (resolvable only at use time). wz's
    /// `AutoConnect` carried a single `AutoConnectStrategy` and could not
    /// represent the inner table at all, so honouring the key meant changing the
    /// type — see `wz_routing_graph::AutoConnectStrategies`.
    pub scout_multicast_autoconnect_strategy: Option<AutoConnectStrategies>,
    /// R3075 -- `scouting/gossip/enabled`: whether the node gossips at all. Read by the zenoh-c
    /// ABI's session when it opens ([`C_ABI_SESSION_HONOURED_KEYS`]), which then holds a gossip
    /// plane or none; the demo takes its gossip policy from its command line and does not read
    /// this. `None` is "the document said nothing", which is zenoh's `true`.
    pub scout_gossip_enabled: Option<bool>,
    /// R3075 -- `scouting/gossip/target`: WHICH ROLES this node sends topology to, resolved for
    /// its own mode (`ModeDependentValue<WhatAmIMatcher>`). An EMPTY set is a real instruction
    /// (tell nobody) and is not `None`. A set that names `client` makes upstream's open fail, and
    /// the session that reads this says so when it opens.
    pub scout_gossip_target: Option<WhatAmIMatcher>,
    /// R3075 -- `scouting/gossip/autoconnect`: which roles this node dials when gossip names
    /// them, resolved for its own mode. The twin of [`Self::scout_multicast_autoconnect`] for
    /// the other discovery path, and the same type for the same reason.
    pub scout_gossip_autoconnect: Option<WhatAmIMatcher>,
    /// R3075 -- `scouting/gossip/autoconnect_strategy`: the tie-break applied to a node gossip
    /// names, per its role. The twin of [`Self::scout_multicast_autoconnect_strategy`].
    pub scout_gossip_autoconnect_strategy: Option<AutoConnectStrategies>,
    /// `scouting/gossip/multihop`: whether the gossip graph floods the nodes it learns of past
    /// the next hop, so that a node hears of the peers two links away and not only of its
    /// neighbours. A plain bool in upstream, not a mode table. `None` is "the document said
    /// nothing", which is zenoh's `false`. Read by the zenoh-c ABI's session when it opens
    /// ([`C_ABI_SESSION_HONOURED_KEYS`]), which hands it to the gossip plane it holds.
    pub scout_gossip_multihop: Option<bool>,
    /// `region_name`: the label this node gives its region, one to 32 bytes
    /// ([`wz_session_core::extregion::RegionName`]'s rule). `None` is "the document said
    /// nothing" or `null`, and the peers of a session that announces no region assign one. Read by
    /// the zenoh-c ABI's session when it opens ([`C_ABI_SESSION_HONOURED_KEYS`]), which puts it in
    /// the offer of every session of the node.
    pub region_name: Option<String>,
    /// R311y849 — `connect/retry`: how long a refused dial waits before the next
    /// attempt, and how that wait grows
    /// (`period_init_ms` / `period_max_ms` / `period_increase_factor`).
    ///
    /// The R311y844 class again — wz has run this schedule since R311y786, with
    /// zenoh's own defaults, and the file could not state it. What makes this one
    /// worth a round rather than a line is that the divergence is SILENT and
    /// operational: an operator whose router boots slowly widens the ceiling in
    /// their config, drops wz in, and gets 1s/2s/4s with nothing logged to
    /// contradict them. Discovery has to work for a drop-in; so does the pacing
    /// of a reconnect, because that is what a deployment does after every
    /// restart.
    ///
    /// One `Option` for the whole subtree rather than three, because that is how
    /// upstream resolves it: a running zenohd renders `connect` as
    /// `{"endpoints":[],"exit_on_failure":null,"retry":null,"timeout_ms":null}`
    /// (measured), so `retry` is a single opaque leaf and `None` here is exactly
    /// its `null`. Reading it as three keys would invent a surface the census
    /// denominator does not have.
    ///
    /// [`RetryPolicy`](crate::retry_period::RetryPolicy) rather than a local
    /// triple: it is the type the consumer already takes, and the round that
    /// added it made the point that one transcription of the arithmetic is what
    /// keeps the two re-dial substrates from drifting. A second shape here would
    /// be a third.
    pub connect_retry: Option<crate::retry_period::RetryPolicy>,
    /// R2159 (open-debt item 229) — `connect/timeout_ms`: how long the DIAL
    /// phase gets before the node stops waiting for it.
    ///
    /// `Option` for the reason every key above is one: a running zenohd renders
    /// an unstated `connect` as `{"endpoints":[],"exit_on_failure":null,
    /// "retry":null,"timeout_ms":null}` (measured), so `None` here is that
    /// `null` and NOT a resolved default. The resolved default is per-mode and
    /// lives in
    /// [`PhasePolicy::connect_default_for`](crate::startup_phase::PhasePolicy::connect_default_for),
    /// which is where the
    /// consumer reaches for it — carrying it here would make an unmentioned key
    /// indistinguishable from a stated one at the expansion boundary.
    pub connect_timeout_ms: Option<crate::startup_phase::PhaseBudget>,
    /// R2159 (open-debt item 229) — `connect/exit_on_failure`: whether spending
    /// that budget without a session ENDS the process.
    pub connect_exit_on_failure: Option<bool>,
    /// R2159 (open-debt item 229) — `listen/timeout_ms`: how long the BIND
    /// phase gets. Upstream's default is `0` for every mode, which is not "no
    /// time" but "do not retry the bind" — see
    /// [`PhaseBudget::NO_RETRY`](crate::startup_phase::PhaseBudget::NO_RETRY).
    pub listen_timeout_ms: Option<crate::startup_phase::PhaseBudget>,
    /// R2159 (open-debt item 229) — `listen/exit_on_failure`: whether a
    /// listener that never binds ENDS the process. Upstream's default is `true`
    /// everywhere, and it is what wz already did.
    pub listen_exit_on_failure: Option<bool>,
    /// R2159 (open-debt item 229) — `listen/retry`: what paces the BIND phase's
    /// retries, `connect/retry`'s twin and read the same way (one opaque census
    /// leaf holding three numbers).
    ///
    /// It is honoured in the same round as [`Self::listen_timeout_ms`] because
    /// the budget alone cannot pace anything: upstream's `add_listener_retry`
    /// takes its wait from THIS block (`orchestrator.rs:534`).
    pub listen_retry: Option<crate::retry_period::RetryPolicy>,
    /// R2633 — `routing/router/linkstate/transport_weights`: the weights this
    /// ROUTER advertises on its links to named neighbours.
    ///
    /// The rows are carried as upstream's own row type
    /// ([`TransportWeight`]) and NOT as the
    /// `zid -> weight` map the router consumes, for a reason this round
    /// measured rather than assumed: a stock zenohd RESOLVES a document whose
    /// rows name the same destination twice and only refuses it later, when the
    /// router hat builds its network. This reader also judges configs destined
    /// for OTHER nodes, so it must accept exactly what the parser accepts;
    /// [`link_weights_from_config`]
    /// is where the collision is caught, as upstream's is.
    ///
    /// Empty = no row, which is upstream's default (an unset key resolves to an
    /// empty list, not to `null`) and means no link carries a configured weight.
    pub router_transport_weights: Vec<TransportWeight>,
    /// R2650 — `low_pass_filter[]`, exactly as the document stated it.
    ///
    /// Empty = no filter, which is what a real zenohd resolves an unmentioned
    /// key to (MEASURED: it renders `"low_pass_filter":[]`, not `null`), so the
    /// absent and the empty document say the same thing here and neither is a
    /// wildcard.
    pub low_pass_filter: Vec<LowPassFilterConf>,
    /// R2651 — `downsampling[]`, exactly as the document stated it.
    ///
    /// Empty = no item, which is what a real zenohd resolves an unmentioned key
    /// to (MEASURED: it renders `"downsampling":[]`, not `null`), so the absent
    /// and the empty document say the same thing and neither is a wildcard.
    pub downsampling: Vec<DownsamplingItemConf>,
    /// `qos/network[]`, exactly as the document stated it: the rules of the QoS overwrite.
    ///
    /// Empty = no rule, which is what an unmentioned key resolves to (the schema default is an
    /// empty list), so the absent and the empty document say the same thing and neither is a
    /// wildcard.
    pub qos_network: Vec<QosNetworkItemConf>,
    /// `qos/publication[]`, exactly as the document stated it: the QoS a session gives the
    /// publications on the keys each item names, over what the publication itself states.
    /// Applied by a session ([`SESSION_HONOURED_KEYS`]).
    ///
    /// Empty = no item, which is upstream's default (an empty list), so the absent and the empty
    /// document say the same thing.
    pub publication_qos: Vec<PublicationQosItemConf>,
    /// R2652 — the five `access_control/*` keys, in the document's own shape.
    ///
    /// Unlike the two interceptor keys above, these do NOT map one-to-one onto a
    /// live field: they compile into a single policy through a join that cannot
    /// be inverted, so the inputs are kept and the compiled form is derived from
    /// them. See [`AclConfigInputs`].
    pub access_control: AclConfigInputs,
    /// R2788 (§5.23 `adminspace-config-hotreload`) — `plugins`, the section as
    /// the document stated it: each member a plugin's own document.
    ///
    /// Kept as a DOCUMENT because upstream keeps it as one
    /// (`commons/zenoh-config/src/lib.rs` @ `pub struct PluginsConfig {`) and
    /// because only a plugin knows what its document means: the storage
    /// manager's is read by `wz_storage::storage_plugin_config`, applied by
    /// the storage host, and nothing here needs a second reading of it. The
    /// reader checks the one shape upstream's loader demands — an object whose
    /// members are objects — and refuses anything else, as a zenohd does.
    ///
    /// `None` = the document named no section, which a running zenohd resolves
    /// to an empty one; a present-but-empty section is `Some({})`.
    pub plugins: Option<Json5Value>,
    /// `plugins_loading/enabled`: whether a plugin the `plugins` section names
    /// with no `__path__` is looked up by name. `None` is an unnamed key, which
    /// a library session reads as `false` (`Config::default()`). Under
    /// [`ConfigReading::Library`] the value carried here is the document's;
    /// [`ConfigReading::Daemon`] carries `Some(true)` whatever the document
    /// says, as zenohd sets it ([`DAEMON_OVERRIDES`]). The storage host's
    /// plugin plane takes it as `PluginsLoading::from_config` reads it, wz's
    /// `--plugins-loading`.
    pub plugins_loading_enabled: Option<bool>,
    /// §5.23 `adminspace-core` — `metadata`, the operator's free-form value,
    /// which upstream carries without interpreting and serves as the
    /// `metadata` field of the adminspace's `local_data`
    /// (`zenoh/src/net/runtime/adminspace.rs` @
    /// `"metadata": context.runtime.config().lock().metadata(),`).
    ///
    /// Kept as the VALUE the document stated, because upstream keeps it as one
    /// (`commons/zenoh-config/src/lib.rs` @ `metadata: Value,`) and nothing in
    /// either implementation reads inside it. The reader refuses it only where
    /// upstream's parser refuses it — a number literal `json5` cannot read —
    /// which is checked here, at ingest, so a node never starts on a document
    /// a zenoh node would not have started on.
    ///
    /// `None` = the document did not say, which upstream resolves to `null`.
    pub metadata: Option<Json5Value>,
    /// `plugins_loading/search_dirs`, the directories a plugin named without a
    /// `__path__` is searched for in, in the document's order.
    ///
    /// `None` = the document did not say, and a node searches upstream's
    /// default list ([`crate::plugin_search_dirs::LibSearchDirs::default`]),
    /// which is also what a running zenohd resolves a silent file to.
    pub plugin_search_dirs: Option<crate::plugin_search_dirs::LibSearchDirs>,
    /// `aggregation/subscribers`: the key expressions the node's sessions declare their
    /// subscribers under, one declaration per aggregate
    /// ([`crate::declaration_aggregation`]). Empty, upstream's default, aggregates nothing.
    pub aggregation_subscribers: Vec<String>,
    /// `aggregation/publishers`: the same for the subscribers interest of a publisher.
    pub aggregation_publishers: Vec<String>,
    /// `stats/filters`: the key expressions the node's transports count payloads under, each
    /// filter's `key` in the document's order. Empty, upstream's default, counts under no key.
    pub stats_filters: Vec<String>,
    /// `zext`: the policies and the limits the document states for the node (`zext/profile`,
    /// `zext/policies`, `zext/limits`), resolved over the build defaults, with the layer each value
    /// came from. The limits are `policies.limits`, resolved in the same resolution: the
    /// snapshot of a session's, and the snapshot of a runtime's, which the node holds
    /// ([`Base::node`](crate::policy_document::Base::node)). A document with no `zext` member, or
    /// one that states it `null`, leaves every value at the build default. The snapshots are for
    /// the creator of a session the node opens to hand its machines; a member the resolution
    /// refuses is [`ConfigIngestError::PoliciesRefused`], never this field at the defaults.
    /// [`Self::to_json5`] writes it as a `zext` member that this build reads back to equal
    /// snapshots and provenance.
    pub policies: crate::policy_document::Resolved,
    /// `zext/key-ids`: the key ids every node of the deployment shares and the endpoints whose
    /// key-wire form the document states apart from the session's, read with the policies of the
    /// same member and refused in the same list ([`ConfigIngestError::PoliciesRefused`]). Nothing
    /// when the document states no such member; a build without the `shared-key-ids` capability
    /// refuses the member by name. [`Self::to_json5`] writes it back.
    #[cfg(feature = "shared-key-ids")]
    pub key_ids: wz_session_core::shared_key_ids::KeyIdsAtOpen,
    /// `zext/owned-address`: the node's own IPv4 address, which heads the zid
    /// `zid-derivation = address-ports` derives in place of the address of a listener, so that a
    /// node that only dials derives one; read with the policies of the same member and refused in
    /// the same list ([`ConfigIngestError::PoliciesRefused`]). `None` when the document states
    /// none. [`Self::to_json5`] writes it back.
    pub owned_address: Option<[u8; 4]>,
}

impl Default for ZenohNodeConfig {
    /// zenoh's own defaults for the subset this struct covers, so a caller
    /// that overrides one field is not silently redefining the other ten.
    fn default() -> Self {
        Self {
            // R2109 (open-debt item 514) — the CONSTANT, not a second spelling
            // of it. This field is what a document that names no `mode`
            // resolves to, and [`LIBRARY_DEFAULT_MODE`] is where that fact is
            // graded against upstream.
            mode: LIBRARY_DEFAULT_MODE,
            listen: Vec::new(),
            connect: Vec::new(),
            multicast_scouting: true,
            // R2567 — absent, which is upstream's default too: `UsrPwdConf`'s
            // dictionary_file is an `Option` with no default path, and a node
            // that names none does not respond to usrpwd.
            usrpwd_dictionary_file: None,
            // Absent likewise: `UsrPwdConf`'s `user` and `password` are `Option`s with no
            // default, and a node naming none presents no credential when it dials.
            usrpwd_user: None,
            usrpwd_password: None,
            // R2627 — all four absent, which is upstream's default: every
            // `PubKeyConf` identity field is an `Option` with no default, and a
            // node naming none of them has no pubkey identity
            // (`AuthPubKey::from_config` returns `Ok(None)`).
            pubkey_public_key_pem: None,
            pubkey_private_key_pem: None,
            pubkey_public_key_file: None,
            pubkey_private_key_file: None,
            // R2063 (item 214) — R2051's rule applies: a documented default is
            // not a behaviour, so this matches what the SINK defaults to.
            // R2896 (item 751, rules 8d+8e) — and the sink's default is now
            // gossip, the pin's only peer mode (its peer hat passes
            // `full_linkstate` false), so an absent key is `false`; the old
            // `linkstate` default was the 1.5.0 document's.
            peer_linkstate: false,
            batch_size: 65_535,
            lease_ms: 10_000,
            // Upstream's default, the width of its transport SN type
            // (`commons/zenoh-config/src/defaults.rs` @
            // `sequence_number_resolution: Bits::from(TransportSn::MAX),`, a `u32`), and not the
            // build's `sn-resolution` policy: this struct is what a zenoh node makes of a file.
            sn_resolution: crate::policy::SnResolution::Bits32,
            keep_alive: wz_session_core::session_init_params::KEEP_ALIVE_PER_LEASE,
            open_timeout_ms: UPSTREAM_OPEN_TIMEOUT_MS,
            accept_timeout_ms: crate::config::ACCEPT_TIMEOUT_MS,
            accept_pending: crate::config::ACCEPT_PENDING,
            // Upstream's batching bound is a millisecond (`commons/zenoh-config/src/defaults.rs`
            // @ `time_limit: 1,`). This struct is what a zenoh node makes of a file, so it holds
            // upstream's; a session that is given no bound keeps its writer's own, shorter one
            // (`wz_session_core::link::BATCHING_TIME_LIMIT_US`). The two policies a queue carries
            // are not a file's either: they are upstream's here, and a session takes them from
            // the snapshot its creator hands it.
            tx_queue: wz_session_core::session_init_params::TxQueueConf {
                batching_time_limit_us: UPSTREAM_BATCHING_TIME_LIMIT_MS * 1_000,
                ..wz_session_core::session_init_params::TxQueueConf::upstream()
            },
            link_rx: wz_session_core::session_init_params::LinkRxConf::default(),
            max_links: 1,
            max_sessions: crate::config::DEFAULT_MAX_SESSIONS,
            qos: true,
            lowlatency: false,
            compression: false,
            timestamping: false,
            // R2626 — upstream's shipped default
            // (`commons/zenoh-config/src/defaults.rs`
            // @ `    pub const drop_future_timestamp: bool = false;`), so an
            // unset key relays the re-stamped message.
            drop_future_timestamp: false,
            // Item 751 — upstream's shipped preset
            // (`DEFAULT_CONFIG.json5` @ `    south: "auto"`).
            gateway_south: SouthPartition::Auto,
            adminspace: None,
            // R311y844 — every one of these is zenoh's own resolved value for
            // an unset key, taken from a running zenohd rather than from
            // `DEFAULT_CONFIG.json5`: five resolve to `null` (no instruction),
            // multicast qos to `false`, and shared memory to `true`.
            id: None,
            namespace: None,
            queries_default_timeout_ms: None,
            interests_timeout_ms: None,
            scouting_timeout_ms: None,
            scouting_delay_ms: None,
            open_connect_scouted: None,
            open_declares: None,
            multicast_qos: false,
            multicast_join_interval_ms: 2_500,
            multicast_max_sessions: UPSTREAM_MULTICAST_MAX_SESSIONS,
            multicast_compression: false,
            shared_memory: true,
            // Upstream's defaults (`DEFAULT_CONFIG.json5` @ `pool_size: 16777216,`).
            shm_transport_optimization: true,
            shm_pool_size: 16 * 1024 * 1024,
            shm_init_mode: ShmInitMode::Lazy,
            // Upstream's (`commons/zenoh-config/src/defaults.rs` @
            // `messages: vec![DataMessage::Put, DataMessage::Query, DataMessage::Reply],`).
            shm_message_size_threshold: 3072,
            shm_optimised_messages: ["put", "query", "reply"]
                .iter()
                .map(|message| (*message).to_owned())
                .collect(),
            tls_root_ca: None,
            tls_listen_certificate: None,
            tls_connect_certificate: None,
            tls_connect_private_key: None,
            tls_enable_mtls: None,
            tls_verify_name_on_connect: None,
            tls_close_link_on_expiration: None,
            link_protocols: None,
            tls_listen_private_key: None,
            // R2593 — all four resolve to `null` on a running zenohd: no buffer
            // size is set, and the kernel's defaults stand.
            link_socket_buffers: LinkSocketBuffers::default(),
            // An `Option<u32>` upstream with no default, so a silent file resolves it to `null`.
            unixpipe_file_access_mask: None,
            // R311y845 — all three resolve to `null` on a running zenohd (no
            // instruction), NOT to the values `DEFAULT_CONFIG.json5` documents
            // in its comments. Defaulting them to `224.0.0.224:7446` / `auto` /
            // `1` here would make an unmentioned key look like a stated one at
            // the expansion boundary, which is the distinction `named` exists
            // to keep.
            scout_multicast_address: None,
            scout_multicast_interface: None,
            scout_multicast_ttl: None,
            scout_multicast_listen: None,
            // R2141 — `None` is "the document said nothing", which a running
            // zenohd renders as `null`; `Some(empty matcher)` is the different
            // and real instruction "dial nobody". The default cannot be the
            // second without inventing an instruction.
            scout_multicast_autoconnect: None,
            scout_multicast_autoconnect_strategy: None,
            // R3075 -- the gossip four: `None` is "said nothing", for the reason the two above
            // are, and a stated empty set is the different instruction "nobody".
            scout_gossip_enabled: None,
            scout_gossip_target: None,
            scout_gossip_autoconnect: None,
            scout_gossip_autoconnect_strategy: None,
            scout_gossip_multihop: None,
            region_name: None,
            // R311y849 — `None` and NOT `RetryPolicy::ZENOH_DEFAULT`, even though
            // that is the schedule an unset key produces. The two are the same
            // BEHAVIOUR and different FACTS: `None` is "the file said nothing",
            // which `to_json5` must leave out and the argv expansion must not
            // spell. Seeding the default here would emit a `connect.retry` block
            // zenoh never resolved and hand the demo a flag the operator never
            // typed -- the exact asymmetry the five R311y844 Options exist for.
            connect_retry: None,
            // R2159 (open-debt item 229) — `None` for the same reason, and it
            // is sharper here than for the schedule above: the RESOLVED default
            // of the two `connect/*` keys depends on this node's mode, so there
            // is no single value this struct could carry that would be right
            // for all three. The resolution lives at the consumer
            // (`PhasePolicy::connect_default_for`), which is the only place
            // that knows the mode.
            connect_timeout_ms: None,
            connect_exit_on_failure: None,
            listen_timeout_ms: None,
            listen_exit_on_failure: None,
            listen_retry: None,
            // R2633 — upstream's own default for this key is the EMPTY LIST, not
            // `null`: `transport_weights: Vec<TransportWeight>` has no Option
            // around it, and a running zenohd that names nothing here resolves
            // `"transport_weights":[]`. So the empty vec is a measured default
            // rather than this struct's convenience.
            router_transport_weights: Vec::new(),
            low_pass_filter: Vec::new(),
            downsampling: Vec::new(),
            qos_network: Vec::new(),
            publication_qos: Vec::new(),
            access_control: AclConfigInputs::default(),
            plugins: None,
            // The library's `false`, not the `true` zenohd sets over its file.
            plugins_loading_enabled: None,
            metadata: None,
            plugin_search_dirs: None,
            aggregation_subscribers: Vec::new(),
            aggregation_publishers: Vec::new(),
            stats_filters: Vec::new(),
            policies: build_policies(),
            #[cfg(feature = "shared-key-ids")]
            key_ids: Default::default(),
            owned_address: None,
        }
    }
}

/// R2627 — the ONE place the four parsed pubkey identity fields become the
/// loader's input.
///
/// The reader stores four `Option<String>`s and the loader takes one
/// `PubKeyPemConfig`; without a single mapping, every caller would re-pair
/// them by hand, and that hand-pairing is where a transposed public/private
/// gets written — a node advertising its private key, which no test of the
/// reader or of the loader alone could see, because each half would be
/// correct. So the join is a method here, and it has its own test.
///
/// Gated on `access-extauth-pubkey` because the type it builds exists only
/// there; the fields themselves stay unconditional, so a build without pubkey
/// still ACCEPTS a config naming these keys and simply has nothing to build.
#[cfg(feature = "access-extauth-pubkey")]
impl ZenohNodeConfig {
    /// The parsed pubkey identity, borrowed as the loader's input. Pass it to
    /// [`keypair_from_config`](crate::extauth_pubkey_store::keypair_from_config).
    pub fn pubkey_pem_config(&self) -> crate::extauth_pubkey_store::PubKeyPemConfig<'_> {
        crate::extauth_pubkey_store::PubKeyPemConfig {
            public_key_pem: self.pubkey_public_key_pem.as_deref(),
            private_key_pem: self.pubkey_private_key_pem.as_deref(),
            public_key_file: self.pubkey_public_key_file.as_deref(),
            private_key_file: self.pubkey_private_key_file.as_deref(),
        }
    }
}

impl ZenohNodeConfig {
    /// Carry wz's own negotiated transport parameters onto a stock zenoh node.
    ///
    /// This is the whole point of the type: a zenohd stood up next to a wz
    /// deployment should not be configured by hand to a batch size and lease
    /// that wz already knows. Only the parameters wz genuinely holds are
    /// taken — topology (endpoints, scouting) is not in `WzConfig` and stays
    /// the caller's to set.
    pub fn from_wz(cfg: &crate::config::WzConfig) -> Self {
        let mut out = Self {
            mode: cfg.whatami,
            batch_size: cfg.batch_size,
            lease_ms: cfg.lease_ms,
            ..Self::default()
        };
        #[cfg(feature = "transport-multilink")]
        {
            out.max_links = cfg.max_links;
        }
        // R2758 — ungated, because the bound is not a multilink capability.
        out.max_sessions = cfg.max_sessions;
        #[cfg(feature = "transport-qos")]
        {
            out.qos = cfg.qos;
        }
        // A `WzConfig` built by `from_init_params` mirrors handshake-fixed
        // values; a default-constructed one carries the `0` sentinels. Emitting
        // a 0 would produce a config zenoh accepts and cannot run, so the
        // sentinel falls back to zenoh's default and `validate` still reports
        // a genuine 0 the caller set on purpose.
        if out.batch_size == 0 {
            out.batch_size = Self::default().batch_size;
        }
        if out.lease_ms == 0 {
            out.lease_ms = Self::default().lease_ms;
        }
        out
    }

    /// Add a listen endpoint (`listen/endpoints`).
    pub fn listening_on(mut self, endpoint: impl Into<String>) -> Self {
        self.listen.push(endpoint.into());
        self
    }

    /// Add a connect endpoint (`connect/endpoints`).
    pub fn connecting_to(mut self, endpoint: impl Into<String>) -> Self {
        self.connect.push(endpoint.into());
        self
    }

    /// Set `scouting/multicast/enabled`.
    pub fn with_multicast_scouting(mut self, on: bool) -> Self {
        self.multicast_scouting = on;
        self
    }

    /// Set the `adminspace` block.
    pub fn with_adminspace(mut self, read: bool, write: bool) -> Self {
        self.adminspace = Some(AdminspaceConfig { read, write });
        self
    }

    /// Every reason THIS NODE cannot work, in a stable order. An empty result
    /// means the config is coherent — NOT that the node will find a peer,
    /// which is a question about the network rather than the config.
    ///
    /// R2070b (open-debt item 486) — this doc said "this topology" for many
    /// rounds, and one receiver cannot answer that: the body below reads
    /// `self` and has no channel through which a second node could be seen.
    /// The set-level questions live in [`validate_topology`], which takes the
    /// slice; they are deliberately NOT folded in here, because a caller
    /// holding one config would then be told its perfectly good node is
    /// broken.
    ///
    /// This is the verdict for a STOCK zenohd: the reader is assumed to carry
    /// every scheme zenoh does. To judge the same file for the wz binary
    /// holding it, use [`ZenohNodeConfig::validate_for_build`].
    pub fn validate(&self) -> Vec<ConfigDefect> {
        self.validate_for_build(None)
    }

    /// [`ZenohNodeConfig::validate`], plus the one verdict that depends on who
    /// is reading: `compiled_in_schemes`, when supplied, is the set of link
    /// schemes the READER can actually bind and dial, and an endpoint outside
    /// it collects [`ConfigDefect::ProtocolNotCompiledIn`].
    ///
    /// R2070 (open-debt item 487) — the argument is an `Option` rather than a
    /// narrowed constant because the two directions of this module genuinely
    /// disagree. Emitting a config FOR a stock zenohd must accept all nine
    /// schemes; starting a wz node FROM one must accept only what that node
    /// was built with. Folding the second into the first would make the emit
    /// path reject correct files, so the caller says which question it is
    /// asking. `wz-runtime-tokio`'s answer for its own binary is
    /// `crate::compiled_in_link_schemes()`.
    ///
    /// A scheme zenoh does not carry AT ALL stays a single
    /// [`ConfigDefect::UnknownProtocol`]: it is already refused, and saying it
    /// twice would turn one typo into two lines of a start-up refusal.
    pub fn validate_for_build(&self, compiled_in_schemes: Option<&[&str]>) -> Vec<ConfigDefect> {
        let mut out = Vec::new();
        // Listen first, then connect: the order this verdict has always had,
        // which a caller reading the defects as a list may rely on. Each
        // endpoint is judged WITH the list it sits in, because that list is
        // what names the key at fault.
        let lists = [
            (EndpointList::Listen, &self.listen),
            (EndpointList::Connect, &self.connect),
        ];
        for (list, endpoints) in lists {
            for endpoint in endpoints {
                match endpoint.split_once('/') {
                    None => out.push(ConfigDefect::MalformedEndpoint {
                        endpoint: endpoint.clone(),
                        list,
                    }),
                    Some((proto, _)) => {
                        if !ZENOH_LINK_PROTOCOLS.contains(&proto) {
                            out.push(ConfigDefect::UnknownProtocol {
                                endpoint: endpoint.clone(),
                                protocol: String::from(proto),
                                list,
                            });
                        } else if compiled_in_schemes.is_some_and(|s| !s.contains(&proto)) {
                            out.push(ConfigDefect::ProtocolNotCompiledIn {
                                endpoint: endpoint.clone(),
                                protocol: String::from(proto),
                                list,
                            });
                        }
                    }
                }
            }
        }
        for (i, endpoint) in self.listen.iter().enumerate() {
            if self.listen[..i].contains(endpoint) {
                out.push(ConfigDefect::DuplicateListenEndpoint {
                    endpoint: endpoint.clone(),
                });
            }
        }
        if self.connect.is_empty() && self.listen.is_empty() && !self.multicast_scouting {
            out.push(ConfigDefect::Unreachable);
        }
        if self.qos && self.lowlatency {
            out.push(ConfigDefect::QosWithLowlatency);
        }
        if self.batch_size == 0 {
            out.push(ConfigDefect::ZeroBatchSize);
        }
        if self.lease_ms == 0 {
            out.push(ConfigDefect::ZeroLease);
        }
        if self.keep_alive == 0 {
            out.push(ConfigDefect::ZeroKeepAlive);
        }
        if self.accept_timeout_ms == 0 {
            out.push(ConfigDefect::ZeroAcceptTimeout);
        }
        if self.accept_pending == 0 {
            out.push(ConfigDefect::ZeroAcceptPending);
        }
        if self.max_links == 0 {
            out.push(ConfigDefect::ZeroMaxLinks);
        }
        out
    }

    /// Render the config zenoh's `-c` flag reads.
    ///
    /// If the result is written to a file for `zenohd -c`, that file MUST have
    /// a `.json5`, `.json` or `.yaml` extension: zenoh dispatches its parser on
    /// the extension and panics outright on a file without one
    /// (`commons/zenoh-config/src/lib.rs:1286`). This is stated here because
    /// the failure happens before any byte of the config is read, so nothing
    /// about the emitted content can hint at it.
    ///
    /// Emitted as strict JSON, which is a subset of JSON5 — zenoh's parser
    /// takes both, and a JSON5-only flourish (unquoted keys, trailing commas)
    /// would buy nothing and cost the ability to check the output with a JSON
    /// parser. Keys are emitted in the order they appear in
    /// `DEFAULT_CONFIG.json5`, so a diff against the reference reads top to
    /// bottom.
    ///
    /// The [`EXT_MEMBER`] comes last, and only when a value of the policies is
    /// not the build default or the node holds key ids (`zext/key-ids`, with the
    /// `shared-key-ids` capability): a node whose document stated nothing of wz's is
    /// emitted as before, and stock zenoh, which has no such member, is handed
    /// none.
    pub fn to_json5(&self) -> String {
        let mut out = String::from("{\n");
        out.push_str("  \"mode\": ");
        escape_into(self.mode.to_str(), &mut out);
        out.push_str(",\n  \"connect\": { \"endpoints\": ");
        push_endpoints(&self.connect, &mut out);
        // R311y849 — `connect.retry`, inside the block already open, and written
        // in FULL when it is written at all. The ingest side merges a partial
        // block against zenoh's defaults, so by the time a policy exists here all
        // three numbers are decided; emitting only the stated ones would hand the
        // reader a document whose meaning depends on which fields the ORIGINAL
        // file happened to name.
        if let Some(retry) = self.connect_retry {
            let _ = write!(
                out,
                ", \"retry\": {{ \"period_init_ms\": {}, \"period_max_ms\": {}, \
                 \"period_increase_factor\": {} }}",
                retry.period_init_ms, retry.period_max_ms, retry.period_increase_factor
            );
        }
        out.push_str(" },\n  \"listen\": { \"endpoints\": ");
        push_endpoints(&self.listen, &mut out);
        out.push_str(" }");
        // R311y844 — the top-level scalars wz now carries, each emitted only
        // when the config HOLDS one. A real zenohd resolves every one of them
        // to `null` when unset (measured off a running node, not read off
        // `DEFAULT_CONFIG.json5`), so writing a value where the caller has none
        // would be wz asserting a default zenoh does not have.
        if let Some(id) = &self.id {
            out.push_str(",\n  \"id\": ");
            escape_into(id, &mut out);
        }
        if let Some(ns) = &self.namespace {
            out.push_str(",\n  \"namespace\": ");
            escape_into(ns, &mut out);
        }
        if let Some(ms) = self.queries_default_timeout_ms {
            let _ = write!(out, ",\n  \"queries_default_timeout\": {ms}");
        }
        if let Some(ms) = self.interests_timeout_ms {
            let _ = write!(
                out,
                ",\n  \"routing\": {{ \"interests\": {{ \"timeout\": {ms} }} }}"
            );
        }
        // `scouting` carries FIVE honoured keys now (R311y845 added the three
        // `multicast` socket keys), so they share one object: a second
        // top-level `"scouting"` would be a duplicate key, and zenoh's serde
        // takes the last one and drops the first. The same rule applies one
        // level down — `multicast` is opened ONCE and every one of its keys
        // written inside it.
        out.push_str(",\n  \"scouting\": { \"multicast\": { \"enabled\": ");
        let _ = write!(out, "{}", self.multicast_scouting);
        if let Some(addr) = &self.scout_multicast_address {
            out.push_str(", \"address\": ");
            escape_into(addr, &mut out);
        }
        if let Some(iface) = &self.scout_multicast_interface {
            out.push_str(", \"interface\": ");
            escape_into(iface, &mut out);
        }
        if let Some(ttl) = self.scout_multicast_ttl {
            let _ = write!(out, ", \"ttl\": {ttl}");
        }
        if let Some(listen) = self.scout_multicast_listen {
            let _ = write!(out, ", \"listen\": {listen}");
        }
        // R2141 — the two autoconnect keys, in UPSTREAM's own spelling: the role
        // set is a LIST of role names (`["router", "peer"]`, the only shape
        // `WhatAmIMatcherVisitor` accepts — it implements `visit_seq` and nothing
        // else), and the strategy is either a bare kebab-case name or a
        // `{ to_router: .., to_peer: .. }` table. Rendering the matcher as a
        // string, or the strategy in wz's own `to_router=always` flag spelling,
        // would emit a document a real zenohd refuses to start on.
        if let Some(matcher) = self.scout_multicast_autoconnect {
            out.push_str(", \"autoconnect\": [");
            let mut first = true;
            for role in [WhatAmI::Router, WhatAmI::Peer, WhatAmI::Client] {
                if matcher.matches(role) {
                    if !first {
                        out.push_str(", ");
                    }
                    first = false;
                    escape_into(role.to_str(), &mut out);
                }
            }
            out.push(']');
        }
        if let Some(strategy) = self.scout_multicast_autoconnect_strategy {
            out.push_str(", \"autoconnect_strategy\": ");
            match strategy {
                AutoConnectStrategies::Unique(s) => escape_into(s.to_config_str(), &mut out),
                AutoConnectStrategies::PerTarget {
                    to_router,
                    to_peer,
                    to_client,
                } => {
                    out.push('{');
                    let mut first = true;
                    for (role, set) in [
                        (WhatAmI::Router, to_router),
                        (WhatAmI::Peer, to_peer),
                        (WhatAmI::Client, to_client),
                    ] {
                        let Some(s) = set else { continue };
                        if !first {
                            out.push(',');
                        }
                        first = false;
                        let _ = write!(out, " \"to_{}\": ", role.to_str());
                        escape_into(s.to_config_str(), &mut out);
                    }
                    out.push_str(" }");
                }
            }
        }
        out.push_str(" }");
        if let Some(ms) = self.scouting_timeout_ms {
            let _ = write!(out, ", \"timeout\": {ms}");
        }
        if let Some(ms) = self.scouting_delay_ms {
            let _ = write!(out, ", \"delay\": {ms}");
        }
        out.push_str(" },");
        // R2950 — the open barrier's keys, each emitted only when held, as every optional
        // scalar here is, and in one block.
        if self.open_connect_scouted.is_some() || self.open_declares.is_some() {
            let mut held = Vec::new();
            if let Some(scouted) = self.open_connect_scouted {
                held.push(format!("\"connect_scouted\": {scouted}"));
            }
            if let Some(declares) = self.open_declares {
                held.push(format!("\"declares\": {declares}"));
            }
            let _ = write!(
                out,
                "\n  \"open\": {{ \"return_conditions\": {{ {} }} }},",
                held.join(", ")
            );
        }
        out.push_str("\n  \"timestamping\": { \"enabled\": ");
        let _ = write!(out, "{}", self.timestamping);
        // R2626 — the section's second key rides the same block, so a round-trip
        // through this emitter preserves it rather than silently dropping it.
        let _ = write!(
            out,
            ", \"drop_future_timestamp\": {}",
            self.drop_future_timestamp
        );
        // Item 751 — `gateway.south`, in `DEFAULT_CONFIG.json5`'s order (after
        // `timestamping`, before `transport`), so a partition survives a round
        // trip through this emitter. A build without the region hats reads the `auto` preset
        // without naming it, so there the preset is left unstated, as nothing wz emits may be a
        // key it cannot read back; a partition is written in every build, for that build's
        // reader to refuse rather than this emitter to drop.
        out.push_str(" }");
        if cfg!(feature = "routing-router-hat")
            || !matches!(self.gateway_south, SouthPartition::Auto)
        {
            out.push_str(",\n  \"gateway\": { \"south\": ");
            out.push_str(&gateway_south_json(&self.gateway_south));
            out.push_str(" }");
        }
        out.push_str(",\n  \"transport\": {\n    \"unicast\": {\n");
        let _ = writeln!(out, "      \"open_timeout\": {},", self.open_timeout_ms);
        let _ = writeln!(out, "      \"accept_timeout\": {},", self.accept_timeout_ms);
        let _ = writeln!(out, "      \"accept_pending\": {},", self.accept_pending);
        let _ = writeln!(out, "      \"max_links\": {},", self.max_links);
        let _ = writeln!(out, "      \"max_sessions\": {},", self.max_sessions);
        let _ = writeln!(out, "      \"lowlatency\": {},", self.lowlatency);
        let _ = writeln!(out, "      \"qos\": {{ \"enabled\": {} }},", self.qos);
        let _ = writeln!(
            out,
            "      \"compression\": {{ \"enabled\": {} }}",
            self.compression
        );
        // R311y844 — `multicast` and `shared_memory` are siblings of `unicast`
        // INSIDE `transport`, not second top-level `"transport"` objects: a
        // duplicate key is not a merge, and zenoh's serde takes the last one
        // and silently drops everything the first carried.
        let _ = writeln!(
            out,
            "    }},\n    \"multicast\": {{ \"max_sessions\": {}, \"qos\": {{ \"enabled\": {} }}, \
             \"compression\": {{ \"enabled\": {} }} }},",
            self.multicast_max_sessions, self.multicast_qos, self.multicast_compression
        );
        let _ = writeln!(
            out,
            "    \"shared_memory\": {{ \"enabled\": {} }},",
            self.shared_memory
        );
        out.push_str("    \"link\": {\n      \"tx\": {\n");
        let _ = writeln!(out, "        \"batch_size\": {},", self.batch_size);
        let _ = writeln!(out, "        \"lease\": {},", self.lease_ms);
        let _ = writeln!(
            out,
            "        \"sequence_number_resolution\": \"{}\",",
            self.sn_resolution.zenoh_name()
        );
        let _ = writeln!(out, "        \"keep_alive\": {},", self.keep_alive);
        // R2925 — the queue sizes and the two congestion waits, in upstream's
        // `queue` shape.
        out.push_str("        \"queue\": {\n          \"size\": {");
        for (i, (_, leaf, byte)) in TX_QUEUE_SIZE_KEYS.iter().enumerate() {
            let sep = if i == 0 { "" } else { "," };
            let _ = write!(
                out,
                "{sep} \"{leaf}\": {}",
                self.tx_queue.sizes[*byte as usize]
            );
        }
        let _ = write!(
            out,
            " }},\n          \"congestion_control\": {{ \"drop\": {{ \"wait_before_drop\": {}, \
             \"max_wait_before_drop_fragments\": {} }}, \
             \"block\": {{ \"wait_before_close\": {} }} }}",
            self.tx_queue.wait_before_drop_us,
            self.tx_queue.max_wait_before_drop_fragments_us,
            self.tx_queue.wait_before_close_us
        );
        // The bound in the file's milliseconds, rounded up: a bound the writer was given in
        // microseconds is never written as a shorter one.
        let _ = write!(
            out,
            ",\n          \"batching\": {{ \"enabled\": {}, \"time_limit\": {} }}",
            self.tx_queue.batching,
            self.tx_queue.batching_time_limit_us.div_ceil(1_000)
        );
        let _ = write!(
            out,
            ",\n          \"allocation\": {{ \"mode\": \"{}\" }}",
            self.tx_queue.allocation.zenoh_name()
        );
        out.push_str("\n        }\n");
        out.push_str("      }");
        // `buffer_size` only where the build reads it: a build without a per-link pool reports
        // the key ignored, and nothing wz emits may be a key it cannot read back.
        #[cfg(not(feature = "runtime-zero-copy"))]
        let _ = write!(
            out,
            ",\n      \"rx\": {{ \"buffer_size\": {}, \"max_message_size\": {} }}",
            self.link_rx.buffer_size, self.link_rx.max_message_size
        );
        #[cfg(feature = "runtime-zero-copy")]
        let _ = write!(
            out,
            ",\n      \"rx\": {{ \"max_message_size\": {} }}",
            self.link_rx.max_message_size
        );
        // The whitelist of link protocols, only when the caller stated one: an absent key leaves
        // every protocol open, which is what emitting nothing says.
        if let Some(protocols) = &self.link_protocols {
            out.push_str(",\n      \"protocols\": [");
            for (i, protocol) in protocols.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                escape_into(protocol, &mut out);
            }
            out.push(']');
        }
        // R2593 — the tcp block, only for the buffers the caller set: an absent
        // key is zenoh's own "kernel default", so emitting nothing is exact.
        let buffers = self.link_socket_buffers;
        let tcp: Vec<(&str, u32)> = [
            ("so_rcvbuf", buffers.tcp_so_rcvbuf),
            ("so_sndbuf", buffers.tcp_so_sndbuf),
        ]
        .into_iter()
        .filter_map(|(k, v)| v.map(|v| (k, v)))
        .collect();
        if !tcp.is_empty() {
            out.push_str(",\n      \"tcp\": {");
            for (i, (key, value)) in tcp.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                let _ = write!(out, "\n        \"{key}\": {value}");
            }
            out.push_str("\n      }");
        }
        // The TLS block, likewise inside `link` and likewise only for the paths
        // the caller holds: an empty string here is a filename nothing opens,
        // and a `null` is what zenoh itself resolves an unset one to. R2593
        // adds tls's two buffer sizes, which are numbers rather than paths.
        let mut tls: Vec<(&str, String)> = [
            ("root_ca_certificate", self.tls_root_ca.as_ref()),
            ("listen_certificate", self.tls_listen_certificate.as_ref()),
            ("listen_private_key", self.tls_listen_private_key.as_ref()),
            ("connect_certificate", self.tls_connect_certificate.as_ref()),
            ("connect_private_key", self.tls_connect_private_key.as_ref()),
        ]
        .into_iter()
        .filter_map(|(k, v)| {
            v.map(|v| {
                let mut quoted = String::new();
                escape_into(v, &mut quoted);
                (k, quoted)
            })
        })
        .collect();
        for (key, value) in [
            ("enable_mtls", self.tls_enable_mtls),
            ("verify_name_on_connect", self.tls_verify_name_on_connect),
            (
                "close_link_on_expiration",
                self.tls_close_link_on_expiration,
            ),
        ] {
            if let Some(value) = value {
                tls.push((key, value.to_string()));
            }
        }
        for (key, value) in [
            ("so_rcvbuf", buffers.tls_so_rcvbuf),
            ("so_sndbuf", buffers.tls_so_sndbuf),
        ] {
            if let Some(value) = value {
                tls.push((key, value.to_string()));
            }
        }
        if !tls.is_empty() {
            out.push_str(",\n      \"tls\": {");
            for (i, (key, value)) in tls.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                let _ = write!(out, "\n        \"{key}\": {value}");
            }
            out.push_str("\n      }");
        }
        // The unixpipe block, only for a mode the caller set: an absent key is the link's own
        // default, so emitting nothing is exact.
        if let Some(mask) = self.unixpipe_file_access_mask {
            let _ = write!(
                out,
                ",\n      \"unixpipe\": {{ \"file_access_mask\": {mask} }}"
            );
        }
        out.push_str("\n    }\n  }");
        if let Some(admin) = self.adminspace {
            out.push_str(",\n  \"adminspace\": { \"enabled\": true, \"permissions\": ");
            let _ = write!(
                out,
                "{{ \"read\": {}, \"write\": {} }} }}",
                admin.read, admin.write
            );
        }
        // One `plugins_loading` block for both of its keys, each only as the caller stated it: an
        // absent `enabled` is the library's `false`, an absent `search_dirs` upstream's default list.
        let mut loading: Vec<String> = Vec::new();
        if let Some(enabled) = self.plugins_loading_enabled {
            loading.push(format!("\"enabled\": {enabled}"));
        }
        if let Some(dirs) = &self.plugin_search_dirs {
            loading.push(format!("\"search_dirs\": {}", dirs.to_json5_text()));
        }
        if !loading.is_empty() {
            let _ = write!(
                out,
                ",\n  \"plugins_loading\": {{ {} }}",
                loading.join(", ")
            );
        }
        if !self.aggregation_subscribers.is_empty() || !self.aggregation_publishers.is_empty() {
            out.push_str(",\n  \"aggregation\": { \"subscribers\": ");
            push_endpoints(&self.aggregation_subscribers, &mut out);
            out.push_str(", \"publishers\": ");
            push_endpoints(&self.aggregation_publishers, &mut out);
            out.push_str(" }");
        }
        if !self.stats_filters.is_empty() {
            out.push_str(",\n  \"stats\": { \"filters\": [");
            for (i, key) in self.stats_filters.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                out.push_str("{ \"key\": ");
                escape_into(key, &mut out);
                out.push_str(" }");
            }
            out.push_str("] }");
        }
        push_ext_member(
            &self.policies,
            self.key_ids_member(),
            self.owned_address_member(),
            &mut out,
        );
        out.push_str("\n}\n");
        out
    }
}

/// The [`EXT_MEMBER`] that states `policies` and its limits again, written after the members
/// already in `out`, or nothing when every value is the build default.
///
/// It is written as a document states it, the layers named rather than flattened: the profile
/// that set a value is named as `zext/profile`, and only the values a later layer set are written
/// under `zext/policies`. Read back by the same build, the profile sets what it set before and the
/// statements override it where they did, so the snapshot and the origin of each value come back
/// equal. A profile every value of which a later layer overrode set nothing in the snapshot, and
/// is not named. A document has no layer for the open's overrides ([`Origin::Api`]), so a value
/// one of them set is written as the document's own statement and reads back as the document's.
/// The limits a layer set are written under `zext/limits` the same way, those of a session first
/// and then those of a runtime, each in its table's order; no profile states a limit.
///
/// [`Origin::Api`]: crate::policy_document::Origin::Api
///
/// `key_ids` is the member's `key-ids`, already written ([`ZenohNodeConfig::key_ids_member`]),
/// and `owned_address` its `owned-address` ([`ZenohNodeConfig::owned_address_member`]), which
/// come last, and either makes the member written when no policy needs it.
fn push_ext_member(
    policies: &crate::policy_document::Resolved,
    key_ids: Option<String>,
    owned_address: Option<String>,
    out: &mut String,
) {
    use crate::policy_document::Origin;

    let profile = policies
        .provenance
        .iter()
        .find_map(|(_, origin)| match origin {
            Origin::Profile(id) => Some(id),
            _ => None,
        });
    let stated: Vec<(&'static str, &'static str)> = policies
        .provenance
        .iter()
        .filter(|(_, origin)| match origin {
            Origin::BuildDefault => false,
            Origin::Profile(id) => Some(*id) != profile,
            Origin::Document | Origin::Api => true,
        })
        .map(|(entry, _)| (entry.id(), entry.value_in(&policies.policy)))
        .collect();
    let limits = stated_limits(&policies.limits);
    if profile.is_none()
        && stated.is_empty()
        && limits.is_empty()
        && key_ids.is_none()
        && owned_address.is_none()
    {
        return;
    }
    // Each member of the `zext` member, in the order a document states them, with a comma between
    // two.
    let mut members: Vec<String> = Vec::new();
    if let Some(id) = profile {
        let mut member = String::from(" \"profile\": ");
        escape_into(id, &mut member);
        members.push(member);
    }
    if !stated.is_empty() {
        let mut member = String::from(" \"policies\": {");
        for (index, (policy, value)) in stated.iter().enumerate() {
            if index > 0 {
                member.push(',');
            }
            member.push(' ');
            escape_into(policy, &mut member);
            member.push_str(": ");
            escape_into(value, &mut member);
        }
        member.push_str(" }");
        members.push(member);
    }
    if !limits.is_empty() {
        let mut member = String::from(" \"limits\": {");
        for (index, (limit, value)) in limits.iter().enumerate() {
            if index > 0 {
                member.push(',');
            }
            member.push(' ');
            escape_into(limit, &mut member);
            member.push_str(": ");
            match value {
                LimitValue::Integer(number) => {
                    let _ = write!(member, "{number}");
                }
                LimitValue::Unbounded => escape_into(UNBOUNDED, &mut member),
            }
        }
        member.push_str(" }");
        members.push(member);
    }
    members.extend(key_ids);
    members.extend(owned_address);
    out.push_str(",\n  ");
    escape_into(EXT_MEMBER, out);
    out.push_str(": {");
    out.push_str(&members.join(","));
    out.push_str(" }");
}

/// The limits a layer over the build defaults set in `limits`, each with its value: those of a
/// session's snapshot and then those of a runtime's, each in the order of its table.
fn stated_limits(
    limits: &crate::policy_document::ResolvedLimits,
) -> Vec<(&'static str, LimitValue)> {
    let session = SESSION_LIMITS
        .iter()
        .map(|entry| entry.value_in(&limits.session));
    let runtime = RUNTIME_LIMITS
        .iter()
        .map(|entry| entry.value_in(&limits.runtime));
    limits
        .provenance
        .iter()
        .zip(session.chain(runtime))
        .filter(|((_, origin), _)| *origin != crate::policy_document::Origin::BuildDefault)
        .map(|((limit, _), value)| (limit, value))
        .collect()
}

impl ZenohNodeConfig {
    /// The `key-ids` member of the [`EXT_MEMBER`] that states [`Self::key_ids`] again, as a
    /// document states it, or `None` when it holds neither a dictionary nor a form of an
    /// endpoint. The dictionary is written ascending by id, which the reader does not depend on.
    #[cfg(feature = "shared-key-ids")]
    fn key_ids_member(&self) -> Option<String> {
        let dictionary = self.key_ids.ids.as_deref().filter(|ids| !ids.is_empty());
        let links = &self.key_ids.links;
        if dictionary.is_none() && links.is_empty() {
            return None;
        }
        let mut out = String::from(" ");
        escape_into("key-ids", &mut out);
        out.push_str(": {");
        if let Some(ids) = dictionary {
            out.push_str(" \"dictionary\": [");
            for (index, (id, key)) in ids.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                let _ = write!(out, " {{ \"id\": {id}, \"key\": ");
                escape_into(key, &mut out);
                out.push_str(" }");
            }
            out.push_str(" ]");
            if !links.is_empty() {
                out.push(',');
            }
        }
        if !links.is_empty() {
            out.push_str(" \"links\": [");
            for (index, (locator, form)) in links.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                out.push_str(" { \"locator\": ");
                escape_into(locator, &mut out);
                out.push_str(", \"form\": ");
                escape_into(form.id(), &mut out);
                out.push_str(" }");
            }
            out.push_str(" ]");
        }
        out.push_str(" }");
        Some(out)
    }

    /// See the twin with the capability: a build without it holds no key ids.
    #[cfg(not(feature = "shared-key-ids"))]
    fn key_ids_member(&self) -> Option<String> {
        None
    }

    /// The `owned-address` member of the [`EXT_MEMBER`] that states [`Self::owned_address`]
    /// again, as a document states it, or `None` when the node states no address of its own.
    fn owned_address_member(&self) -> Option<String> {
        let [a, b, c, d] = self.owned_address?;
        let mut out = String::from(" ");
        escape_into("owned-address", &mut out);
        let _ = write!(out, ": \"{a}.{b}.{c}.{d}\"");
        Some(out)
    }
}

/// Upstream's `transport/link/tx/queue/batching/time_limit`, in milliseconds, which a file that
/// states none resolves to.
pub const UPSTREAM_BATCHING_TIME_LIMIT_MS: u64 = 1;

/// Upstream's `transport/unicast/open_timeout`, in milliseconds, which a file that states none
/// resolves to (`commons/zenoh-config/src/defaults.rs` @ `open_timeout: 10_000,`).
pub const UPSTREAM_OPEN_TIMEOUT_MS: u64 = 10_000;

/// Upstream's `transport/multicast/max_sessions`, which a file that states none resolves to
/// (`commons/zenoh-config/src/defaults.rs` @ `max_sessions: Some(1000),`).
pub const UPSTREAM_MULTICAST_MAX_SESSIONS: usize = 1_000;

/// R2925 — upstream's `transport/link/tx/queue/size` leaves, each with the
/// `Priority` wire byte whose queue it sizes, as upstream's transport manager
/// maps them (`io/zenoh-transport/src/manager.rs` @
/// `queue_size[Priority::InteractiveHigh as usize] = *self.queue_size.interactive_high();`).
/// The one table the reader, the emitter and the demo's flag expansion walk.
pub const TX_QUEUE_SIZE_KEYS: [(&str, &str, u8); 8] = [
    ("transport/link/tx/queue/size/control", "control", 0),
    ("transport/link/tx/queue/size/real_time", "real_time", 1),
    (
        "transport/link/tx/queue/size/interactive_high",
        "interactive_high",
        2,
    ),
    (
        "transport/link/tx/queue/size/interactive_low",
        "interactive_low",
        3,
    ),
    ("transport/link/tx/queue/size/data_high", "data_high", 4),
    ("transport/link/tx/queue/size/data", "data", 5),
    ("transport/link/tx/queue/size/data_low", "data_low", 6),
    ("transport/link/tx/queue/size/background", "background", 7),
];

/// The queue a document describes, refused as upstream's config validator refuses the section:
/// by the queue's own rule ([`TxQueueConf::validate`]), at the key that breaks it.
///
/// [`TxQueueConf::validate`]: wz_session_core::session_init_params::TxQueueConf::validate
fn validate_tx_queue(
    queue: &wz_session_core::session_init_params::TxQueueConf,
) -> Result<(), ConfigIngestError> {
    use wz_session_core::session_init_params::TxQueueConfError;
    match queue.validate() {
        Ok(()) => Ok(()),
        Err(TxQueueConfError::SizeOutOfRange(size)) => Err(ConfigIngestError::OutOfRange {
            path: TX_QUEUE_SIZE_KEYS
                .iter()
                .find(|(_, _, byte)| *byte == size.priority_byte)
                .map_or("transport/link/tx/queue/size", |(path, _, _)| *path),
            value: size.size.to_string(),
        }),
        // The window is the node's snapshots' and no key of zenoh's (the `tx-no-progress-deadline`
        // policy and `TX_NO_PROGRESS_WINDOW_US`), so the total wait the file states is what is too
        // short.
        Err(TxQueueConfError::NoProgressWindow { total_us, .. }) => {
            Err(ConfigIngestError::OutOfRange {
                path: "transport/link/tx/queue/congestion_control/block/wait_before_close",
                value: total_us.to_string(),
            })
        }
    }
}

/// The zenoh release whose config layout [`ZenohNodeConfig::from_json5`] reads:
/// the keys it admits and refuses, and the members of each `access_control`
/// rule, subject and policy, as that release's `zenohd` reads them.
///
/// Handed to consumers as data (the access-control answers of `wz-capi-c`
/// name it), so a reader of an answer knows which layout the question was put
/// to. A TRIPWIRE and not a copy of the pin: the key lists below are adjudicated
/// against whichever binary the pin builds and so name no version, but what
/// this states is a reading a person checked, and it holds only until the pin
/// moves. `scripts/lib/claude_md_upstream_pin_gate.py` refuses it whenever it
/// differs from `UPSTREAM_VERSION`, so a pin bump stops here until the layout
/// has been read again against the new release and this moved with it.
pub const ZENOH_LAYOUT_VERSION: &str = "1.10.2";

/// Every upstream config leaf path [`ZenohNodeConfig::from_json5`] HONOURS,
/// in the order `to_json5` emits them.
///
/// This is the SSOT for both directions and for the coverage census: the
/// reader reads exactly these, the emitter writes exactly these, and
/// [`ZenohConfigIngest::ignored`] is "every leaf the document carried that is
/// not in here". A path added to the reader without being added here would
/// report itself ignored while being applied — which is why
/// `every_honoured_key_is_actually_read` drives each entry to a non-default
/// value and requires the ingest to move.
pub const HONOURED_CONFIG_KEYS: &[&str] = &[
    "mode",
    "connect/endpoints",
    "listen/endpoints",
    // R2567 — the usrpwd responder dictionary. It MOVED here from
    // `UNHONOURED_UPSTREAM_CONFIG_KEYS`; honouring a key is a move, not a
    // deletion, because `wz_accepts` chains both lists to decide the acceptance
    // boundary. Deleting it alone made wz REFUSE a file a real zenohd starts on
    // — caught by this round's own config-parse test, which is the only thing
    // that exercises the boundary rather than the reader.
    "transport/auth/usrpwd/dictionary_file",
    // The usrpwd initiator credential, MOVED here from `UNHONOURED_UPSTREAM_CONFIG_KEYS` /
    // `UNHONOURED_BEYOND_WZ` / the `CredentialStore` beyond-group and the citation ledger, and
    // moved rather than deleted for the reason R2567 records above. wz now ACTS on both: the
    // C ABI presents them when its session dials (`NodeAuth`).
    "transport/auth/usrpwd/user",
    "transport/auth/usrpwd/password",
    // R2627 — the pubkey identity, MOVED here from
    // `UNHONOURED_UPSTREAM_CONFIG_KEYS` / `UNHONOURED_BEYOND_WZ` / the
    // `CredentialStore` beyond-group, and moved rather than deleted for the
    // reason R2567 records above. wz now ACTS on all four:
    // `extauth_pubkey_store::keypair_from_config` pairs them with upstream's
    // precedence and refusals, and `PubKeyLookup` is the store the group said
    // wz lacked. They were kept out on "`AuthPubKey::from_config` reads all four",
    // which was true and is now true of wz too.
    "transport/auth/pubkey/private_key_file",
    "transport/auth/pubkey/private_key_pem",
    "transport/auth/pubkey/public_key_file",
    "transport/auth/pubkey/public_key_pem",
    "scouting/multicast/enabled",
    "timestamping/enabled",
    // R2626 — MOVED HERE from `UNHONOURED_UPSTREAM_CONFIG_KEYS` /
    // `UNHONOURED_BEYOND_WZ` / the `TimestampingConf` beyond-group, because wz
    // now ACTS on it: `NodeHlc::with_drop_future_timestamp` carries the value,
    // `treat_timestamp` returns `TimestampVerdict::Drop` on the
    // `update_with_timestamp` Err arm, and both forwarders return before any
    // fan-out. `--drop-future-timestamp` is the demo's spelling of the key.
    //
    // ⚠ It was classed BEYOND WZ — "anchored on a name absent from wz's code" —
    // and gate 2g is what noticed the anchor had stopped being absent. That is
    // the gate working: a key wz's source names while a ledger still calls it
    // unreachable is exactly the drift it exists to catch.
    "timestamping/drop_future_timestamp",
    "transport/unicast/max_links",
    // R2758 — the bound on how many peers a node holds. Enforced in
    // `accept_loop` against its own `faces` table, at the moment upstream
    // enforces it: after the dedup-by-zid rule and before the insert
    // (`io/zenoh-transport/src/unicast/manager.rs` @ `max_sessions`).
    "transport/unicast/max_sessions",
    // MOVED from `UNHONOURED_UPSTREAM_CONFIG_KEYS`, `UNHONOURED_BEYOND_WZ` and the
    // `TransportUnicastConf` group, so the surface total is unchanged: every open of an endpoint
    // a node makes, its dial and its handshake, runs within it (`session_open::open_within`), as
    // upstream's `open_transport_unicast` does.
    "transport/unicast/open_timeout",
    "transport/unicast/lowlatency",
    "transport/unicast/qos/enabled",
    "transport/unicast/compression/enabled",
    "transport/link/tx/batch_size",
    "transport/link/tx/lease",
    // MOVED from `UNHONOURED_UPSTREAM_CONFIG_KEYS`, `UNHONOURED_BEYOND_WZ` and the `LinkTxConf`
    // group, so the surface total is unchanged: the width a node offers, which its sessions
    // already negotiated down to the peer's and could not be told.
    "transport/link/tx/sequence_number_resolution",
    // R2925 — the queue sizes (in `TX_QUEUE_SIZE_KEYS` order) and the two
    // congestion waits. They left `UNHONOURED_BEYOND_WZ` because the capability
    // its `LinkTxConf` row said wz lacked — bounded per-priority queues with
    // congestion drop-vs-block — is what R2919-R2924 built; gate 2g is what
    // said so, once the session's own configuration named two of them.
    "transport/link/tx/queue/size/control",
    "transport/link/tx/queue/size/real_time",
    "transport/link/tx/queue/size/interactive_high",
    "transport/link/tx/queue/size/interactive_low",
    "transport/link/tx/queue/size/data_high",
    "transport/link/tx/queue/size/data",
    "transport/link/tx/queue/size/data_low",
    "transport/link/tx/queue/size/background",
    "transport/link/tx/queue/congestion_control/drop/wait_before_drop",
    // R2926 — the last queue key: the per-fragment deadline it bounds is built.
    "transport/link/tx/queue/congestion_control/drop/max_wait_before_drop_fragments",
    "transport/link/tx/queue/congestion_control/block/wait_before_close",
    // MOVED from `UNHONOURED_UPSTREAM_CONFIG_KEYS`, `UNHONOURED_BEYOND_WZ` and the `LinkTxConf`
    // group, so the surface total is unchanged: a session configured without batching sends each
    // message as a frame of its own, which upstream's pipeline does with batching off.
    "transport/link/tx/queue/batching/enabled",
    // MOVED with it, for the same reason: the bound is the one a link's writer holds a stream
    // back for, which it took from a constant until the session handed it the file's.
    "transport/link/tx/queue/batching/time_limit",
    // MOVED with them: when a link's queue takes its batches, which a heap queue now does at
    // Established when the file says `init`. With it the `LinkTxConf` group holds only
    // `threads`, which upstream reads into nothing.
    "transport/link/tx/queue/allocation/mode",
    // The largest message a session rejoins from fragments. It left
    // `UNHONOURED_BEYOND_WZ` and the `LinkTxConf` group because a session now
    // carries it (`LinkRxConf`) and its reassembly ends a chain past it, as
    // upstream's defragmentation buffer ends one past its capacity
    // (`io/zenoh-transport/src/common/defragmentation.rs` @
    // `if new_len > self.capacity {`).
    "transport/link/rx/max_message_size",
    // MOVED from `UNHONOURED_UPSTREAM_CONFIG_KEYS` and `UNHONOURED_READER_GAP`, so the surface
    // total is unchanged: the read storage each stream link pools, which a session's `LinkRxConf`
    // carries to the links it wires, `buffer_size / mtu` buffers and at least one, as upstream's
    // RX task pools them. The udp, ws, quic-datagram and serial links read each message into
    // storage of its own and keep no pool, so the key sizes nothing there; a `runtime-zero-copy`
    // build reads every link into the node's shared table and refuses the key
    // (`CAPABILITY_HONOURED_KEYS`).
    "transport/link/rx/buffer_size",
    "adminspace/enabled",
    "adminspace/permissions/read",
    "adminspace/permissions/write",
    // R311y844 — ten keys wz ALREADY acts on, which the reader could not be
    // told. Each was in `UNHONOURED_UPSTREAM_CONFIG_KEYS` under a list whose
    // doc says "wz models the topology-and-transport subset it can act on" —
    // and that list conflated two different sentences: "wz cannot do this" and
    // "the reader does not read this". Every key below is the second: the demo
    // has carried a flag for it for rounds, so an operator could get the
    // behaviour by hand and not from the file they already have.
    "id",
    "namespace",
    "queries_default_timeout",
    "routing/interests/timeout",
    // R2633 — MOVED here from `UNHONOURED_READER_GAP`, where R2632 had just put
    // it after building the router-side capability. The reader is what was
    // missing: the rows now reach
    // `RouterForwarder::update_router_link_weights` through
    // `link_weights_from_config`. The surface total is unchanged — honouring a
    // key is a move between halves of one partition, not an addition.
    "routing/router/linkstate/transport_weights",
    // R2650 (§5.23 adminspace-write) — `low_pass_filter`, MOVED here from
    // `UNHONOURED_UPSTREAM_CONFIG_KEYS` for the reason R2567's note above gives:
    // honouring a key is a MOVE, because `wz_accepts` chains both lists to decide
    // the acceptance boundary, and deleting it from one alone makes wz REFUSE a
    // file a real zenohd starts on.
    //
    // First of the seven interceptor keys to move, and first because it is one of
    // only two whose live slice is fed by it ALONE. The five `access_control/*`
    // keys collapse into a single `acl` field through a join wz cannot invert, so
    // they need a retention structure this one does not.
    "low_pass_filter",
    // R2651 — `downsampling`, the second and last interceptor key whose live
    // slice is fed by it ALONE. Moved for the reason its sibling records: the
    // acceptance boundary is the two lists chained, so honouring is a move.
    "downsampling",
    // `qos/network`, MOVED here from `UNHONOURED_UPSTREAM_CONFIG_KEYS` when the QoS overwrite
    // interceptor was built, for the reason the two above record: the acceptance boundary is the
    // two lists chained, so honouring a key is a move and the surface total is unchanged. Its
    // sibling `qos/publication` is the API's per-key publisher defaults, a different capability,
    // and a session applies it ([`SESSION_HONOURED_KEYS`]).
    "qos/network",
    // R2652 — the five that close the interceptor seam, moved together because
    // upstream compiles them together: they are ONE subtree, and its
    // `PolicyEnforcer::init` reads all five before any rule exists. The
    // retention `low_pass_filter`'s note above said these would need is
    // `WzConfig::acl_inputs`, and the join it holds open — a policy names rule
    // ids and subject ids, so an expanded rule cannot be traced back to the
    // entries that produced it — is why the document shape is kept rather than
    // merged away. Moved, not added: `wz_accepts` chains both lists, so the
    // surface total below is unchanged.
    "access_control/default_permission",
    "access_control/enabled",
    "access_control/policies",
    "access_control/rules",
    "access_control/subjects",
    "scouting/timeout",
    // R2950 — the peer open's start window: how long it waits for its peers,
    // and whether it waits at all. Read by the C-ABI peer open.
    "scouting/delay",
    "open/return_conditions/connect_scouted",
    "transport/multicast/qos/enabled",
    // MOVED from `UNHONOURED_UPSTREAM_CONFIG_KEYS`, `UNHONOURED_BEYOND_WZ` and the
    // `TransportUnicastConf` group, so the surface total is unchanged: a group's dispatcher takes
    // it as its cap on the members, and a heap host's table grows to it
    // (`MulticastConfig::with_max_sessions`), as upstream's multicast manager holds every group
    // to it.
    "transport/multicast/max_sessions",
    "transport/shared_memory/enabled",
    "transport/link/tls/root_ca_certificate",
    "transport/link/tls/listen_certificate",
    "transport/link/tls/listen_private_key",
    // MOVED from `UNHONOURED_UPSTREAM_CONFIG_KEYS` (and `UNHONOURED_READER_GAP`, and for
    // `protocols` the beyond-wz group), so the surface total is unchanged: the mutual-TLS half of
    // the tls block, which a dial and a listener take to the tls and quic links, and the
    // whitelist of link protocols, which the open applies to the endpoints it is given.
    "transport/link/tls/connect_certificate",
    "transport/link/tls/connect_private_key",
    "transport/link/tls/enable_mtls",
    "transport/link/tls/verify_name_on_connect",
    // MOVED from `UNHONOURED_UPSTREAM_CONFIG_KEYS` and `UNHONOURED_READER_GAP`, so the surface
    // total is unchanged: the expiry teardown of the tls and quic links, which the layer of each
    // of those kinds in `LinkDefaults` carries under the locator's own flag.
    "transport/link/tls/close_link_on_expiration",
    "transport/link/protocols",
    // R2593 — the per-link-kind socket buffers. MOVED from
    // `UNHONOURED_UPSTREAM_CONFIG_KEYS` (and its beyond-wz group), so the
    // surface total is unchanged. They reach every tcp and tls link through
    // `LinkDefaults` (R2592), which is the structure whose absence kept them
    // unhonoured.
    "transport/link/tcp/so_rcvbuf",
    "transport/link/tcp/so_sndbuf",
    "transport/link/tls/so_rcvbuf",
    "transport/link/tls/so_sndbuf",
    // The unixpipe link's FIFO mode. MOVED from `UNHONOURED_UPSTREAM_CONFIG_KEYS` and
    // `UNHONOURED_READER_GAP`, so the surface total is unchanged: it reaches every unixpipe link
    // through the unixpipe layer of `LinkDefaults`, under the locator's own `file_mask`, as
    // upstream's inspector renders it under the endpoint's parameters.
    "transport/link/unixpipe/file_access_mask",
    // R311y845 — WHERE the node looks for its peers. These three MOVED from
    // `UNHONOURED_UPSTREAM_CONFIG_KEYS`, so the surface total below is
    // unchanged: they are resolved leaves of a real zenohd either way, and all
    // that changed is which half of the partition they sit in.
    "scouting/multicast/address",
    "scouting/multicast/interface",
    "scouting/multicast/ttl",
    // R311y846 — the fourth, and the one that took a BEHAVIOUR to move rather
    // than only a reader. The three above were the y844 class (wz could already
    // do it and the reader could not be told); this one wz genuinely could not
    // do, because no wz mode ever answered a Scout. It moves here now that
    // `scouting_responder` exists. Surface total below unchanged: it is a
    // resolved leaf of a real zenohd either way.
    "scouting/multicast/listen",
    // R311y849 — the PACING of a reconnect, where the four above are its
    // addressing. Back in the y844 class: wz has run this schedule since
    // R311y786 and the file could not state it. What the round had to fix first
    // is that the CLI could not state it either for the mode that dials -- the
    // `--peer` arm took `--connect-retry`, dropped it, and dropped its
    // validation with it, so a key routed there before this round would have
    // been honoured on paper and inert in fact.
    "connect/retry",
    // R2230 (open-debt item 579/582) — `routing/peer/mode` LEFT this list, for
    // [`WZ_EXTENSION_CONFIG_KEYS`]. R2063 had moved it IN from
    // `UNHONOURED_UPSTREAM_CONFIG_KEYS` on a reason that was right at the time
    // (the demo's `--peer-mode` had switched the discovery plane for rounds and
    // its `--help` cited the key while the reader did not know it). What moved
    // is upstream: the pinned 1.10.0 deprecates `routing.peer` to a wrapper that
    // parses and discards, so the key names no upstream CAPABILITY any more and
    // cannot be a member of a surface whose fraction is read as coverage. wz
    // still reads it — that is now an EXTENSION, and it says so.
    // R2141 (open-debt item 223) — the two keys that made the multicast plane
    // DIAL. Item 223 filed them as a wiring round on the strength of wz already
    // having an `AutoConnect`; both halves of that had to be corrected before
    // they could move. Upstream's `responder` does not dial either (the item's
    // stated reason), so what was missing is the separate `autoconnect_all`
    // shape; and `_strategy`'s value is target-dependent, which wz's flattened
    // policy could not represent — see `wz_routing_graph::AutoConnectStrategies`.
    //
    // Surface total unchanged: both are resolved leaves of a real zenohd either
    // way, and all that moved is which half of the partition they sit in.
    "scouting/multicast/autoconnect",
    "scouting/multicast/autoconnect_strategy",
    // R2159 (open-debt item 229) — the connection-retry LIFECYCLE: the five
    // keys that say how long the bind and the dial phase get, what paces the
    // bind's retries, and whether spending that budget ends the process.
    //
    // The item's own reading was that this is a different KIND of debt from a
    // reader that was never taught a key, and it was right: wz ran the peer
    // column of upstream's default table (`connect: { timeout_ms: -1,
    // exit_on_failure: false }`) and had no substrate for any other value, so
    // the missing half was the NON-default — a bounded give-up, and a process
    // that ends on it. `crate::startup_phase` is that substrate; these keys are
    // what reaches it.
    //
    // `listen/retry` moves WITH `listen/timeout_ms` rather than in a later
    // round, and not for tidiness: upstream's bind retry is paced by the listen
    // retry block (`add_listener_retry(endpoint, retry_config)`,
    // `orchestrator.rs:534`), so a `listen/timeout_ms` honoured without it
    // would be a budget for a loop with no schedule.
    "connect/exit_on_failure",
    "connect/timeout_ms",
    "listen/exit_on_failure",
    "listen/retry",
    "listen/timeout_ms",
    // R2788 (§5.23 `adminspace-config-hotreload`) — the `plugins` section,
    // MOVED here from `UNHONOURED_UPSTREAM_CONFIG_KEYS`, so the surface total is
    // unchanged. The reader carries it, the storage host runs the storage
    // manager from it at startup, and a runtime write below it reaches that
    // plugin's validator. What one SURFACE leaf cannot say is carried by
    // `plugins_leaf_disposition`: an operator's document is reported ignored
    // leaf by leaf wherever it names something no plugin of wz reads — another
    // plugin entirely, or a storage manager field wz does not act on.
    "plugins",
    // MOVED from `UNHONOURED_UPSTREAM_CONFIG_KEYS` and `UNHONOURED_READER_GAP`, so the surface
    // total is unchanged: whether the plugin plane looks a plugin named with no `__path__` up by
    // name. Off, the library's default, it leaves the plugin unloaded with upstream's warning;
    // on, it refuses the lookup by name, as `plugins_loading/search_dirs` stays unhonoured.
    "plugins_loading/enabled",
    // §5.23 `adminspace-core` — `metadata`, MOVED here from
    // `UNHONOURED_UPSTREAM_CONFIG_KEYS`, so the surface total is unchanged. The
    // reader carries the value and every adminspace host serves it as
    // `local_data`'s `metadata`, which is the one thing upstream does with it.
    // Its deeper leaves are claimed by `HONOURED_VALUES`: the whole value is
    // served, so no leaf below it is one wz ignores.
    "metadata",
    // Item 751 (step 7d-2) — `gateway/south`, MOVED here from
    // `UNHONOURED_UPSTREAM_CONFIG_KEYS` / `UNHONOURED_BEYOND_WZ` / the
    // `GatewayConf` beyond-group, so the surface total is unchanged. The reader
    // carries the partition (`gateway_south_of`) and a node of every mode that
    // can hold one acts on it: a router-hat and a peer node hand it to
    // `RouterForwarder::with_south_partition`, which places every remote by it
    // and announces each remote's bound. The group said wz had no
    // "gateway region-partitioning plane", and `region_partition` is one.
    "gateway/south",
    // Where a plugin the `plugins` section names without a `__path__` is
    // searched for: the storage host's plugin plane searches the list
    // (`crate::plugin_search_dirs`). Moved from the unhonoured half, so the
    // surface total is unchanged.
    "plugins_loading/search_dirs",
    // The aggregates a node's sessions declare their subscribers and publishers under
    // (`crate::declaration_aggregation`, applied by `Session::set_declaration_aggregation` and
    // the peer node's local declarations). Moved from the unhonoured half and its
    // declaration-aggregation group, so the surface total is unchanged.
    "aggregation/subscribers",
    "aggregation/publishers",
    // The keys a node's transports count payloads under: each session's payload class carries
    // the filters its key expression meets (`wz_session_core::stats_registry::StatsKeyFilters`).
    // Moved from the unhonoured half and its per-keyexpr statistics group, so the surface total
    // is unchanged.
    "stats/filters",
];

/// The keys of [`HONOURED_CONFIG_KEYS`] whose reader is a CAPABILITY of the build: the key, the
/// feature of this crate its reader and its enforcer are compiled under, and whether THIS build was
/// made with that feature.
///
/// [`HONOURED_CONFIG_KEYS`] is what wz honours in a build that has every capability, and the lists
/// that partition the upstream surface, the census and the gates that compare two builds read it
/// as that. What one build honours is that list less the rows here whose capability it was made
/// without ([`honoured_config_keys_in_build`]): such a build has neither the reader of the key nor
/// anything to apply it with, so it reads the key only in the spelling that states nothing
/// (upstream's default) and refuses it by its name otherwise
/// ([`ConfigIngestError::NotInBuild`]), and it says so for the key
/// ([`ConfigKeyDisposition::NotInBuild`]).
///
/// The flag is `cfg!` of the feature, so the table is the same text in every build and the one
/// fact it varies by is stated beside the feature's name. The certificate material of
/// `transport/link/tls` is the `quic/` link's as well, so its keys are built with either link.
pub const CAPABILITY_HONOURED_KEYS: &[(&str, &str, bool)] = &[
    (
        "low_pass_filter",
        "access-quota",
        cfg!(feature = "access-quota"),
    ),
    (
        "downsampling",
        "access-downsampling",
        cfg!(feature = "access-downsampling"),
    ),
    (
        "qos/network",
        "access-qos-overwrite",
        cfg!(feature = "access-qos-overwrite"),
    ),
    (
        "transport/link/tls/root_ca_certificate",
        TLS_MATERIAL_CAPABILITY,
        TLS_MATERIAL_BUILT,
    ),
    (
        "transport/link/tls/listen_certificate",
        TLS_MATERIAL_CAPABILITY,
        TLS_MATERIAL_BUILT,
    ),
    (
        "transport/link/tls/listen_private_key",
        TLS_MATERIAL_CAPABILITY,
        TLS_MATERIAL_BUILT,
    ),
    (
        "transport/link/tls/connect_certificate",
        TLS_MATERIAL_CAPABILITY,
        TLS_MATERIAL_BUILT,
    ),
    (
        "transport/link/tls/connect_private_key",
        TLS_MATERIAL_CAPABILITY,
        TLS_MATERIAL_BUILT,
    ),
    (
        "transport/link/tls/enable_mtls",
        TLS_MATERIAL_CAPABILITY,
        TLS_MATERIAL_BUILT,
    ),
    (
        "transport/link/tls/verify_name_on_connect",
        TLS_MATERIAL_CAPABILITY,
        TLS_MATERIAL_BUILT,
    ),
    // Not material, and read by the same two links: each closes at its peer chain's expiry.
    (
        "transport/link/tls/close_link_on_expiration",
        TLS_MATERIAL_CAPABILITY,
        TLS_MATERIAL_BUILT,
    ),
    // The socket buffers of a `tls/` link, which the `quic/` link does not have.
    (
        "transport/link/tls/so_rcvbuf",
        "transport-link-tls",
        cfg!(feature = "transport-link-tls"),
    ),
    (
        "transport/link/tls/so_sndbuf",
        "transport-link-tls",
        cfg!(feature = "transport-link-tls"),
    ),
    // The FIFO mode of a `unixpipe/` link, which a build has on a Unix target with the link.
    (
        "transport/link/unixpipe/file_access_mask",
        "transport-link-unixpipe",
        cfg!(all(feature = "transport-link-unixpipe", unix)),
    ),
    // The per-link RX pool the size counts out, which a `runtime-zero-copy` build replaces with
    // the node's one table, sized by its deploy declaration (`frame_arena::link_arena`).
    (
        "transport/link/rx/buffer_size",
        "a per-link RX pool (a build without runtime-zero-copy)",
        cfg!(not(feature = "runtime-zero-copy")),
    ),
    // The by-name lookup of the plugin plane, which only a build with a library plugin host has.
    (
        "plugins_loading/enabled",
        "plugin-dynamic-loading and adminspace-config-hotreload",
        cfg!(all(
            unix,
            feature = "plugin-dynamic-loading",
            feature = "adminspace-config-hotreload"
        )),
    ),
    // The partition a node places its remotes by, which only the region hats hold
    // (`RouterForwarder::with_south_partition`).
    (
        "gateway/south",
        "routing-router-hat",
        cfg!(feature = "routing-router-hat"),
    ),
    (
        "access_control/default_permission",
        "access-acl",
        cfg!(feature = "access-acl"),
    ),
    (
        "access_control/enabled",
        "access-acl",
        cfg!(feature = "access-acl"),
    ),
    (
        "access_control/policies",
        "access-acl",
        cfg!(feature = "access-acl"),
    ),
    (
        "access_control/rules",
        "access-acl",
        cfg!(feature = "access-acl"),
    ),
    (
        "access_control/subjects",
        "access-acl",
        cfg!(feature = "access-acl"),
    ),
    // The aggregates are applied by asking which of them includes a key, the inclusion test
    // `crate::declaration_aggregation` is built on.
    (
        "aggregation/subscribers",
        crate::declaration_aggregation::AGGREGATION_CAPABILITY,
        cfg!(feature = "keyexpr-includes"),
    ),
    (
        "aggregation/publishers",
        crate::declaration_aggregation::AGGREGATION_CAPABILITY,
        cfg!(feature = "keyexpr-includes"),
    ),
    // The filters are counted under by the transport counters, which a build without them
    // does not have.
    (
        "stats/filters",
        "transport-stats",
        cfg!(feature = "transport-stats"),
    ),
];

/// The capability of the certificate material's keys in [`CAPABILITY_HONOURED_KEYS`]: either link
/// that reads it.
const TLS_MATERIAL_CAPABILITY: &str = "transport-link-tls or transport-link-quic";
/// Whether this build has [`TLS_MATERIAL_CAPABILITY`].
const TLS_MATERIAL_BUILT: bool = cfg!(any(
    feature = "transport-link-tls",
    feature = "transport-link-quic"
));

/// The capability `path`'s reader is compiled under, when it is one of
/// [`CAPABILITY_HONOURED_KEYS`]: the feature, and whether this build has it.
pub fn config_key_capability(path: &str) -> Option<(&'static str, bool)> {
    CAPABILITY_HONOURED_KEYS
        .iter()
        .find(|(key, _, _)| *key == path)
        .map(|(_, feature, built)| (*feature, *built))
}

/// Whether this build carries the reader of `path`: every key but a capability's whose feature the
/// build was made without ([`CAPABILITY_HONOURED_KEYS`]).
pub fn config_key_in_build(path: &str) -> bool {
    !matches!(config_key_capability(path), Some((_, false)))
}

/// The keys of [`HONOURED_CONFIG_KEYS`] THIS build honours, in that list's order: what a door that
/// reports the build's config surface enumerates.
pub fn honoured_config_keys_in_build() -> impl Iterator<Item = &'static str> + Clone {
    HONOURED_CONFIG_KEYS
        .iter()
        .copied()
        .filter(|key| config_key_in_build(key))
}

/// R311y849 — the leaves that live INSIDE a honoured key which is a subtree
/// rather than a scalar.
///
/// Deliberately NOT part of [`HONOURED_CONFIG_KEYS`], which is one half of the
/// CENSUS partition and must carry exactly the leaves a real zenohd resolves. A
/// zenohd whose file never mentions `connect.retry` renders it as a single
/// `null` (measured), so the surface has one leaf there and adding three would
/// inflate the denominator with keys upstream does not show.
///
/// What this list is for is the `ignored` report, which walks the OPERATOR's
/// document rather than the upstream surface — and an operator who writes the
/// block writes its three fields. Without this they would each be reported as
/// "wz did not apply this" while wz had just applied them.
///
/// It is an exact-match list and not a `starts_with` rule on purpose. Measured:
/// a real zenohd handed `connect: { retry: { period_init_mss: 250 } }` starts
/// anyway and drops the field with no complaint at all — so a prefix rule would
/// make wz silently swallow the same typo. wz does not REFUSE it either (that
/// would be stricter than the acceptance boundary the census pins), it REPORTS
/// it, which is the one thing upstream does not do for the operator.
const HONOURED_SUBTREE_LEAVES: &[&str] = &[
    "connect/retry/period_init_ms",
    "connect/retry/period_max_ms",
    "connect/retry/period_increase_factor",
    // R2159 (open-debt item 229) — `listen/retry`'s three, opaque to a zenohd's
    // resolved config for exactly the reason `connect/retry`'s are (R2079
    // measured both), so the census surface has one leaf here and the
    // OPERATOR's document has three.
    "listen/retry/period_init_ms",
    "listen/retry/period_max_ms",
    "listen/retry/period_increase_factor",
];

/// R2230 (open-debt items 579 / 582) — keys wz ACCEPTS that the pinned upstream
/// PARSES AND DISCARDS, so they are wz's own surface and not zenoh's.
///
/// # Why a third list exists at all
///
/// [`HONOURED_CONFIG_KEYS`] + [`UNHONOURED_UPSTREAM_CONFIG_KEYS`] partition the
/// UPSTREAM surface, and the whole point of that partition is that the fraction
/// it yields reads as coverage: "of what a real zenoh does from its file, wz
/// does this much". That sentence is only true while every member names a thing
/// upstream actually DOES.
///
/// The pin move to 1.10.0 broke that for three keys. Upstream did not delete
/// them — it wrapped them in `DeprecatedRoutingPeer` /
/// `DeprecatedPeersFailoverBrokering`, which deserialize, log "deprecated and
/// have no effect", and are read by nothing. They are additionally
/// `#[serde(default, skip_serializing)]`, which is the mechanically detectable
/// half: a real zenohd's own resolved config does not contain them.
///
/// So the three sit in a THIRD position that neither half of the partition can
/// express, and which the old instrument could not even see. Counting them as
/// upstream surface inflates the denominator with non-capabilities; dropping
/// them entirely would make wz REFUSE a file it used to start on (see
/// `upstream_knows`), and drop-in acceptance of an operator's existing file is
/// the point of the project. They are extensions, and they say so.
///
/// # What the owner decided, and what it costs
///
/// Three dispositions were on the table: keep claiming them upstream, remove
/// the behaviour, or split the claim from the behaviour. The third was chosen
/// (2026-08-31). Removing the behaviour was refused because an operator's
/// existing file must keep starting a wz node; keeping the claim was refused
/// because a surface that names non-capabilities makes its own fraction
/// meaningless. The cost accepted is exactly this list: "what upstream defines"
/// and "what wz accepts" are now two structures rather than one. They genuinely
/// ARE two things for a project aiming at a superset, so the split is honest
/// rather than a bookkeeping dodge.
///
/// # What keeps this from becoming an escape hatch
///
/// A list of "keys exempt from the surface" is precisely the shape that lets a
/// future round shrink a denominator to make a gate green. Two things stop it,
/// and neither is prose:
///
/// * `scripts/lib/upstream_carries_the_surface.py` (Layer Z) asks the pinned
///   zenohd for its OWN resolved config and requires every surface key to be
///   carried and every key here to be accepted-but-not-carried. Membership is
///   therefore a verdict from upstream's serializer, not a wz-side opinion —
///   moving a live key here REDS, and upstream reviving one of these REDS too.
/// * `every_extension_key_is_accepted_and_says_which_kind_it_is` holds the
///   wz-side half in every lane that compiles this crate: the list is
///   non-empty, disjoint from both halves of the surface, and each member
///   actually loads.
///
/// # Their upstream provenance, so this is not a wz invention
///
/// Each was a resolved leaf of the previously pinned 1.5.0 and appears in the
/// register under its own item. `routing/peer/mode` is honoured — it switches
/// wz's discovery plane, which wz still HAS and upstream retired — and the
/// other two are accepted and reported ignored, the same treatment they had as
/// unhonoured surface keys.
pub const WZ_EXTENSION_CONFIG_KEYS: &[&str] = &[
    "routing/peer/linkstate/transport_weights",
    "routing/peer/mode",
    "routing/router/peers_failover_brokering",
];

/// The subset of [`WZ_EXTENSION_CONFIG_KEYS`] the reader HONOURS.
///
/// Separate from the list above for the reason [`HONOURED_CONFIG_KEYS`] is
/// separate from [`UNHONOURED_UPSTREAM_CONFIG_KEYS`]: `ignored` must not name a
/// key wz just applied, and a reader taught a path without this list learning
/// it would report itself ignored while acting on it.
pub const WZ_EXTENSION_HONOURED_KEYS: &[&str] = &["routing/peer/mode"];

/// R2336 (open-debt item 15, atom `access-extauth-pubkey`) — keys the pinned
/// upstream DECLARES and SERIALISES and whose value no upstream code ever
/// reads.
///
/// # The fourth state, and why the third list could not hold it
///
/// [`WZ_EXTENSION_CONFIG_KEYS`] exists because a key upstream parses and
/// DISCARDS is not a capability wz is failing to reach, and counting it as
/// surface makes the fraction that surface yields unreadable. That argument is
/// about CONSUMPTION. The instrument R2230 built to enforce it is about
/// SERIALIZATION: `upstream_carries_the_surface.py` asks the daemon for its own
/// resolved config, and a retired key is `#[serde(skip_serializing)]` so it does
/// not appear. The two coincide for a `#[deprecated]` shim and come apart here.
///
/// `transport/auth/pubkey/key_size` and `known_keys_file` are ordinary
/// `Option<usize>` / `Option<String>` fields of `PubKeyConf`. A real zenohd
/// resolves them, prints them, and accepts a file that sets them — so the
/// serializer says CARRIED — and then no line of upstream ever looks at either.
/// `AuthPubKey::from_config` reads the four PEM fields beside them and ends at
/// `// @TODO: populate lookup file`; nothing constructs a key of `key_size`
/// bits, because nothing upstream generates a pubkey-auth keypair at all.
/// MEASURED over the pinned checkout: each leaf identifier occurs exactly ONCE
/// in 647 `.rs` files, on its own declaration line.
///
/// # Why this is not an escape hatch
///
/// This is the list shape that lets a later round shrink a denominator to make
/// a check green, so membership is ADJUDICATED in both directions and by two
/// independent things, neither of them prose:
///
/// * `scripts/lib/upstream_reads_the_surface.py` derives the population from
///   these constants and greps the pinned upstream SOURCE. A surface key with
///   no read reds (it belongs here); a key here WITH a read reds (it belongs on
///   the surface); a key here whose leaf upstream does not declare at all reds
///   as undecidable rather than being tolerated.
/// * `the_upstream_config_surface_zenohd_resolves_is_enumerated_and_accounted_for`
///   requires every member to appear in a running zenohd's own resolved config.
///   A name upstream does not resolve cannot be parked here.
///
/// The wz-side half — that an operator's file naming these still STARTS a wz
/// node and is told the keys did nothing — is
/// `an_inert_key_is_accepted_and_reported_ignored`, which needs no zenohd and
/// runs in every lane that compiles this crate.
pub const UPSTREAM_INERT_CONFIG_KEYS: &[&str] = &[
    "transport/auth/pubkey/key_size",
    "transport/auth/pubkey/known_keys_file",
];

/// Every leaf key the pinned real zenoh resolves that wz does NOT honour.
///
/// Together with [`HONOURED_CONFIG_KEYS`] this is the UPSTREAM CONFIG SURFACE
/// — the whole of it, obtained by execution rather than by reading
/// `DEFAULT_CONFIG.json5` (which documents a subset and comments most of it
/// out). `wz_reads_a_stock_zenohd_config` adjudicates it against a running
/// zenohd's own resolved config, so this list is a claim about zenoh that
/// zenoh checks, not a wz-side opinion.
///
/// ⚠ The version is deliberately NOT spelled here. It was "1.5.0" until R2230,
/// which is the round that moved the pin to 1.10.0 — the sentence had gone
/// false in the round before this one, and a second literal would only go false
/// again. `scripts/lib/upstream_release_distance.py` names the pin, and
/// `scripts/lib/upstream_carries_the_surface.py` adjudicates this list against
/// whichever binary that pin builds.
///
/// These are not defects. wz models the topology-and-transport subset it can
/// act on; `transport/auth/*` needs an auth stack, `plugins*` a plugin host,
/// `qos/*` and `downsampling` an interceptor chain configured from the same
/// file. Naming them is what turns "wz does not honour this" from an absence
/// nobody can see into a recorded fact with a place to change.
pub const UNHONOURED_UPSTREAM_CONFIG_KEYS: &[&str] = &[
    // R2652 — the five `access_control/*` keys LEFT this list for
    // [`HONOURED_CONFIG_KEYS`]. What this list's own preamble said of them —
    // "`qos/*` and `downsampling` an interceptor chain configured from the same
    // file" — is the sentence that stopped being true: the chain is now
    // configured from the file, for all seven of its keys.
    // `aggregation/publishers` and `aggregation/subscribers` LEFT this list for
    // `HONOURED_CONFIG_KEYS`: a node's sessions declare under them.
    // R311y849 removed `connect/retry` from here -- it moved to
    // `HONOURED_CONFIG_KEYS`. Its two siblings STAYED, and not for want of
    // attention: for a peer, upstream resolves `timeout_ms` to -1 (retry
    // forever) and `exit_on_failure` to false, which is precisely what wz did,
    // so wz already matched the DEFAULT and what remained unhonoured was a
    // non-default value -- a bounded give-up and a process that exits on it.
    // Those are lifecycle behaviours wz had no substrate for, which is a
    // different kind of debt from a reader that was never taught a key.
    //
    // R2159 (open-debt item 229) BUILT the substrate (`crate::startup_phase`)
    // and moved all five -- `connect/{timeout_ms,exit_on_failure}` and the
    // three `listen/*` -- to `HONOURED_CONFIG_KEYS`. The paragraph above is
    // kept in the past tense rather than deleted because it is the reason the
    // keys sat here for as long as they did, and the class it names ("a
    // different kind of debt") is real: it cost a round of its own, which is
    // what the item asked for.
    // R2651 — `downsampling` LEFT this list for `HONOURED_CONFIG_KEYS`. The
    // surface total is unchanged: a move between the halves of one partition
    // keeps the denominator and only shifts the fraction.
    // R2230 (open-debt item 579) — ARRIVED in 1.10.0, and the census leg is what
    // found it: upstream's own resolved tree carried a key wz's surface did not
    // name. Seven arrived this way; each was classed beyond-wz from a search
    // that states what it looked for.
    // Item 751 (step 7d-2) — `gateway/south` LEFT this list for
    // `HONOURED_CONFIG_KEYS`: the reader carries the partition and the router-hat
    // and peer nodes act on it. Same partition, same total.
    // R2650 — `low_pass_filter` LEFT this list for `HONOURED_CONFIG_KEYS`. The
    // surface total is unchanged: this partition's two halves sum to the upstream
    // surface, so a move keeps the denominator and only shifts the fraction.
    // §5.23 `adminspace-core` — `metadata` LEFT this list for
    // `HONOURED_CONFIG_KEYS`: the reader carries the value and the adminspace
    // serves it. Same partition, same total.
    // R2950 — `open/return_conditions/connect_scouted` LEFT this list for
    // `HONOURED_CONFIG_KEYS`: the C-ABI peer open waits on it. Same partition,
    // same total.
    // `open/return_conditions/declares` LEFT this list for
    // [`C_ABI_SESSION_HONOURED_KEYS`]: the zenoh-c session's peer open holds on the end of
    // its peers' initial declarations. Same partition, same total.
    // R2788 — `plugins` LEFT this list for `HONOURED_CONFIG_KEYS`: the reader
    // carries the section and the storage host runs the storage manager from
    // it. Its two `plugins_loading/*` siblings followed it: `enabled` switches the plugin
    // plane's by-name lookup, and `search_dirs` is where that lookup searches.
    // `qos/network` LEFT this list for `HONOURED_CONFIG_KEYS`: the QoS overwrite interceptor is
    // built. Same partition, same total.
    // `qos/publication` LEFT this list for [`SESSION_HONOURED_KEYS`]: a session gives the
    // publications of the keys it names their QoS.
    // `region_name` LEFT this list for [`C_ABI_SESSION_HONOURED_KEYS`]: the open hands the name
    // to every session of the node, which announces it in its Init.
    // R2230 (open-debt item 579/582) — `routing/peer/linkstate/transport_weights`
    // and `routing/router/peers_failover_brokering` LEFT this list, for
    // [`WZ_EXTENSION_CONFIG_KEYS`]. Both are keys the pinned 1.10.0 parses into
    // a deprecated wrapper and discards, so neither is an upstream capability
    // wz is failing to reach; leaving them here would count two non-features in
    // the denominator that "wz honours N of M" divides by.
    //
    // R2633 — the ROUTER weighting left too, upward: it is in
    // [`HONOURED_CONFIG_KEYS`] now. The surface total is unchanged, which is the
    // invariant a move must keep and a deletion would break.
    // R2950 — `scouting/delay` LEFT this list for `HONOURED_CONFIG_KEYS`, with
    // `open/return_conditions/connect_scouted` above.
    // R3075 -- `enabled`, `target`, `autoconnect` and `autoconnect_strategy` LEFT this list: the
    // zenoh-c session reads them when it opens ([`C_ABI_SESSION_HONOURED_KEYS`]), the way it
    // reads the two shared-memory keys. `multihop` left with them once the plane the session
    // holds built a graph that floods more than one hop.
    // R2141 (open-debt item 223) — `scouting/multicast/autoconnect` and
    // `_strategy` MOVED OUT of here, into `HONOURED_CONFIG_KEYS`. Their gossip
    // twins two lines up stay: the gossip plane's policy is installed from the
    // command line (`--autoconnect`), not from the file, and moving those keys
    // is a different seam with a different witness.
    //
    // `stats/filters` LEFT this list for `HONOURED_CONFIG_KEYS`: a session's
    // payload class now carries the filters its key expression meets, and the
    // per-key family counts under them.
    // R2626 — `timestamping/drop_future_timestamp` LEFT this list for
    // [`HONOURED_CONFIG_KEYS`]: wz now implements zenoh's drop arm and exposes
    // the knob, so the key is acted on rather than merely accepted.
    // R2336 (open-debt item 15, `access-extauth-pubkey`) —
    // `transport/auth/pubkey/key_size` and `known_keys_file` LEFT this list,
    // for [`UPSTREAM_INERT_CONFIG_KEYS`]. The pinned upstream declares and
    // SERIALISES both and READS neither: each leaf identifier occurs exactly
    // once in the whole checkout, on its own declaration line. Their four PEM
    // siblings stayed then, because `AuthPubKey::from_config` reads all four.
    // R2627 — and those four have now LEFT too, for [`HONOURED_CONFIG_KEYS`]:
    // wz reads them the same way, through `keypair_from_config`.
    // R2567 — `transport/auth/usrpwd/dictionary_file` LEFT this list: wz now
    // parses it into `ZenohNodeConfig::usrpwd_dictionary_file` and loads it
    // through `UsrPwdStore::from_dictionary_file`. Its two siblings, `user` and
    // `password`, the INITIATOR's own credentials, stayed until the C ABI began
    // presenting them from its config when it dials, and then LEFT too, for
    // [`HONOURED_CONFIG_KEYS`].
    // `transport/link/protocols` LEFT this list for `HONOURED_CONFIG_KEYS`: the open refuses an
    // endpoint whose protocol it leaves out.
    // `transport/link/rx/buffer_size` LEFT this list for `HONOURED_CONFIG_KEYS`: a session's
    // `LinkRxConf` sizes the RX pool of every stream link it wires.
    // `transport/link/rx/max_message_size` LEFT this list for
    // `HONOURED_CONFIG_KEYS`: a session's reassembly now ends a chain past it.
    // R2593 — `transport/link/{tcp,tls}/so_{rcvbuf,sndbuf}` LEFT this list for
    // `HONOURED_CONFIG_KEYS`: `LinkDefaults` now carries them to every link.
    // `transport/link/tls/close_link_on_expiration` LEFT this list for `HONOURED_CONFIG_KEYS`:
    // `LinkDefaults` carries it to every tls and quic link.
    // `transport/link/tls/{connect_certificate,connect_private_key,enable_mtls,
    // verify_name_on_connect}` LEFT this list for `HONOURED_CONFIG_KEYS`: the reader reads them
    // and the open hands them to the tls links.
    // `transport/link/tx/keep_alive` LEFT this list for [`C_ABI_SESSION_HONOURED_KEYS`]: the
    // zenoh-c session's keepalive speaks at its own lease divided by it.
    // `transport/link/tx/queue/allocation/mode` LEFT this list for `HONOURED_CONFIG_KEYS`: a heap
    // queue takes its batches when it is shaped if the file says `init`.
    // `transport/link/tx/queue/batching/enabled` LEFT this list for `HONOURED_CONFIG_KEYS`: a
    // session leaves its batching window shut when the file turns batching off.
    // `transport/link/tx/queue/batching/time_limit` LEFT with it: the writer holds a stream
    // back for the file's bound.
    // `transport/link/tx/sequence_number_resolution` LEFT this list for `HONOURED_CONFIG_KEYS`:
    // the width a node offers comes from the file. Same partition, same total.
    "transport/link/tx/threads",
    // `transport/link/unixpipe/file_access_mask` LEFT this list for `HONOURED_CONFIG_KEYS`: the
    // unixpipe layer of `LinkDefaults` carries it to every unixpipe link.
    // `transport/multicast/compression/enabled` LEFT this list for
    // [`C_ABI_SESSION_HONOURED_KEYS`]: a group the zenoh-c session joins wraps its datagrams in
    // batches, as upstream's multicast manager does from 1.10.2.
    // Open-debt item 913 — `transport/multicast/join_interval` LEFT this list for
    // [`C_ABI_SESSION_HONOURED_KEYS`]: the zenoh-c session's groups beacon at it.
    // `transport/multicast/max_sessions` LEFT this list for `HONOURED_CONFIG_KEYS`: a group's
    // dispatcher holds its members to it. Same partition, same total.
    // `transport/shared_memory/mode` LEFT this list for [`SESSION_HONOURED_KEYS`]: the open of
    // a session makes the shared-memory subsystem when it says `init`.
    // R2230 (open-debt item 579) — the four `transport_optimization` knobs
    // ARRIVED in 1.10.0. R2957 — `enabled` and `pool_size` LEFT: the zenoh-c session reads them
    // ([`C_ABI_SESSION_HONOURED_KEYS`]). The two that named the promotion LEFT too, for
    // [`SESSION_HONOURED_KEYS`]: a session copies a large message into its provider by them.
    // Open-debt item 925 — `transport/unicast/accept_pending` and `accept_timeout` LEFT this
    // list for [`C_ABI_SESSION_HONOURED_KEYS`]: the zenoh-c session's accept loop bounds its
    // handshakes by them ([`crate::accept_loop::AcceptBounds`]).
    // R2758 — `transport/unicast/max_sessions` LEFT this list: wz honours it.
    // It never resembled the neighbours it sat between — `accept_pending` and
    // the two timeouts quantify over a half-open accept pipeline wz did not
    // model, while this one is a comparison against a table the accept loop
    // already kept. See `HONOURED_CONFIG_KEYS`.
    // `transport/unicast/open_timeout` LEFT this list for `HONOURED_CONFIG_KEYS`: a node's every
    // open of an endpoint runs within it. Same partition, same total.
];

/// The unhonoured keys wz genuinely CANNOT act on — the first of the two kinds
/// [`UNHONOURED_UPSTREAM_CONFIG_KEYS`] used to carry under one name.
///
/// R2148 (open-debt item 214) — that list's doc said only "wz models the
/// topology-and-transport subset it can act on", and that sentence conflated
/// two unrelated facts: "wz has no subsystem for this" and "wz does this
/// already and the READER was never told the key". The difference is the whole
/// of "what is not supported": the first is a feature nobody has built, the
/// second is a file an operator already has that silently does nothing. R311y844
/// moved ten keys of the second kind and left the rest unswept.
///
/// Every key here needs a SUBSYSTEM wz does not have. WHICH subsystem is no
/// longer prose: [`UNHONOURED_BEYOND_GROUPS`] carries the same grouping as data,
/// with a wz-code ANCHOR per group that a static gate requires to be ABSENT. The
/// bullets below are the human half of those rows and name the same anchors —
/// the gate checks that they do, so the two cannot drift.
///
/// * (`qos/publication` LEFT this list: a session gives the publications of the keys it names
///   their QoS, [`SESSION_HONOURED_KEYS`]. Its sibling `qos/network` is the QoS overwrite
///   interceptor, which wz has since `interceptor/` gained `qos_overwrite`.)
/// * `transport/auth/*` — a credential store (`CredentialStore`). wz has the
///   WIRE half (the auth-body codec has foreign witnesses) and nothing to
///   configure it from.
/// * `transport/link/*` — a configurable link-TX surface (`LinkTxConf`): the
///   link knob left, the TX thread count, which wz does not expose as
///   configuration. (R2925 — the priority-queue sizes and the two congestion
///   waits left for `HONOURED_CONFIG_KEYS`; R2926 — the per-fragment drop cap
///   followed them, and `rx/max_message_size` followed once a session's
///   reassembly took its bound from it; the queue's allocation mode, its
///   batching switch and bound, and the offered SN width followed once a
///   session and its writer took each from the file.)
/// * (The configurable session table group is GONE. `transport/shared_memory/mode` left it: the
///   open of a session makes the shared-memory subsystem, [`SESSION_HONOURED_KEYS`];
///   `transport/unicast/open_timeout` left it: every open of an endpoint runs within it; and its
///   last key, `transport/multicast/max_sessions`, left once a group's dispatcher held its
///   members to the cap and a heap host's table grew to it, [`HONOURED_CONFIG_KEYS`].)
/// * `open/return_conditions/*` — a session-open readiness barrier
///   (`ReturnConditionsConf`).
/// * `routing/router/linkstate/*` — configurable link-state weighting
///   (`RoutingConf`). R2230 narrowed this from `routing/*`: the pinned 1.10.0
///   retired `routing.peer` and `routing.router.peers_failover_brokering` to
///   deprecated no-ops, so they are [`WZ_EXTENSION_CONFIG_KEYS`] and not an
///   upstream capability wz lacks.
/// * (Item 751, step 7d-2: `gateway/south` LEFT this list. Its row said wz had
///   no "gateway region-partitioning plane" (`GatewayConf`), and the region-hat
///   forwarder applies one. Its other half, `region_name`, left earlier for
///   [`UNHONOURED_READER_GAP`].)
/// * (`transport/shared_memory/transport_optimization/*` LEFT this list. R2957
///   moved `enabled` and `pool_size` to [`C_ABI_SESSION_HONOURED_KEYS`], and the
///   promotion's threshold and message set followed to
///   [`SESSION_HONOURED_KEYS`] once a session copied a large message into its
///   provider by them.)
/// * `scouting/delay` — a startup scouting delay (`ScoutingDelay`).
/// * (§5.23 `adminspace-core`: `metadata` LEFT this list. The row said upstream
///   "never reads" it, which was true of the node and false of the adminspace:
///   `local_data` serves it, and wz's `AdminLocalData` now does too.)
/// * (R3075 -- `scouting/gossip/enabled` LEFT this list. It was "the one judgement
///   call": wz had the gossip plane but nothing that turned it off, so honouring
///   the key meant building the switch. The zenoh-c session holds a plane or
///   none now, by that key, so it is in [`C_ABI_SESSION_HONOURED_KEYS`] and the
///   group row that said otherwise went with it.)
///
/// # What R2151 (open-debt item 540) moved OUT of here, and how it was found
///
/// Eleven rows. `access_control/*` (5) sat under "a policy engine (subjects,
/// rules, permissions)" while `wz-access-control` IS one — `AclConfig` carries
/// `default_permission` and an ordered `Vec<AclRule>`, each rule a subject
/// selector, flow set, message set and permission. `plugins` and
/// `plugins_loading/enabled` (2) sat under "a plugin host" while `PluginRegistry`
/// loads, starts, stops and admin-reports dynamic plugins and the demo takes
/// `--plugin`. `transport/link/tls/{connect_certificate,connect_private_key,
/// enable_mtls,verify_name_on_connect}` (4) sat under the link-knob group while
/// `tls_config.rs` carries `ClientAuthPem` and `ServerNameVerification`.
///
/// None of the three was found by a text sweep, and that is the finding item 540
/// was filed for. Measured this round: matching each key's own leaf identifier
/// against wz's code yields 30 of 72 candidates and is dominated by homonyms
/// (`data` alone hits 127 sites) while still MISSING `connect_certificate`,
/// whose wz spelling is `cert_chain_pem`; matching key segments against wz's
/// module and crate names yields a different 30 and misses the TLS group
/// entirely, because `tls` is a segment twelve surface keys share. Upstream's
/// own config type names do no better: wz mirrors them when it implements
/// (`AclConfig`, `DownsamplingRule`, `LowPassRule`) but not always
/// (`PluginsConfig` → `PluginRegistry`, `TLSConf` → `tls_config`), so that
/// derivation caught one of the three.
///
/// So there is no sweep that answers this, and the answer is the group table:
/// EVERY key here belongs to a group, and every group states the thing wz would
/// need as a name that must not exist in wz's code. That is a claim per row
/// rather than per sweep, and it is what a future capability reds against.
pub const UNHONOURED_BEYOND_WZ: &[&str] = &[
    // The two `aggregation/*` keys LEFT this list: wz declares under aggregates now.
    // R2230 (open-debt item 579) — ARRIVED in 1.10.0. Beyond wz, and the
    // negative is derived rather than grepped once: `gateway`, `south`,
    // `subregion`, `partition`, `federat` and `bridge` were each searched across
    // `crates/` and the only hits are a REST keyspace remark, two tests
    // asserting wz REFUSES `gateway` as an autoconnect target and as a mode, the
    // tokio runtime's thread partitions, and the multicast/unicast QoS bridge.
    // The nearest wz mechanism matching upstream's filter FIELDS (modes,
    // interfaces, zids) is the ACL subject selector, which is an authorization
    // predicate on an established session and assigns no subregion.
    //
    // ⚠ Item 751 (step 7d-2) — `gateway/south` LEFT THIS LIST for
    // `HONOURED_CONFIG_KEYS`, and the search above stopped being true: wz has the
    // plane (`wz_session_core::region_partition`, applied by the region-hat
    // forwarder), which is the direction this list cannot express.
    // R2159 (open-debt item 229) — `connect/exit_on_failure` and the three
    // `listen/*` LEFT here, and the `ListenConfig` group left with them: their
    // group sentence said wz would need "a dial/listen failure policy", which
    // was true when it was written and is what `crate::startup_phase` now is.
    // That is the group table working as designed — a capability wz grows reds
    // its own row.
    // §5.23 `adminspace-core` — `metadata` LEFT this list. Its group row said
    // wz lacked "a config-metadata surface", and the adminspace now serves the
    // value, so the capability the row named is one wz has.
    // R2950 — `connect_scouted` left for the honoured list, and `declares` followed it for
    // [`C_ABI_SESSION_HONOURED_KEYS`] once the open held on the end of the peers' declarations.
    // `plugins_loading/search_dirs` LEFT this list: the plugin plane searches by name.
    // `qos/network` LEFT this list as it left its sibling above: wz has the interceptor now.
    // `qos/publication` LEFT it for [`SESSION_HONOURED_KEYS`], with its group.
    // ⚠ R2539 — `region_name` LEFT THIS LIST for [`UNHONOURED_READER_GAP`],
    // and the gate is what said it had to. R2230 filed it here as a capability
    // wz does not have; this round BUILT the capability
    // (`wz_session_core::extregion` emits the `0x8` extension and reads the
    // peer's), so "beyond wz" became false in the direction this list cannot
    // express. `unhonoured_kind_evidence_gate` refused the push with exactly
    // that sentence — "either wz grew the thing, in which case these keys are
    // reader gaps, not keys wz cannot act on" — after the round's own comment
    // had argued the classification still stood. It did not.
    // R2230 (item 579/582) — the peer twin and `peers_failover_brokering` left
    // with the surface; see [`WZ_EXTENSION_CONFIG_KEYS`].
    //
    // ⚠ R2632 — `routing/router/linkstate/transport_weights` LEFT THIS LIST for
    // [`UNHONOURED_READER_GAP`], the second time this round's shape has happened
    // (R2539's `region_name` was the first) and the second time the gate is what
    // said so rather than the round. R2230's sentence above was true when
    // written: wz had no configurable link weighting at all, because
    // `LinkstateNetwork` hardcoded the unset weight and had nowhere to put a
    // configured one. It has one now, so "a capability wz does not have" became
    // false in the direction this list cannot express.
    // R2950 — `scouting/delay` left for the honoured list.
    // R3075 -- `scouting/gossip/enabled` left for the C ABI session's honoured list.
    // `stats/filters` LEFT this list: wz's per-key payload family counts under
    // the filters a message's key expression meets.
    // R2626 — `timestamping/drop_future_timestamp` left this half of the
    // partition too, and for the sharper reason: this list is "beyond wz", and
    // wz now HAS the surface.
    // R2336 (open-debt item 15) — `key_size` / `known_keys_file` left the
    // SURFACE, so they left this half of its partition with it. They are
    // [`UPSTREAM_INERT_CONFIG_KEYS`]: still accepted, still reported ignored,
    // no longer counted as something upstream does.
    // R2627 — the four PEM identity keys left this half too, FORCED by the rule
    // the R2567 note below states: this list asserts what wz cannot act on, and
    // wz now acts on them.
    // R2567 — `transport/auth/usrpwd/dictionary_file` LEFT this list too, and
    // leaving it was FORCED rather than chosen: every row here asserts a thing
    // wz cannot act on, and wz now acts on this one. That is what a
    // negative-assertion list is for — implementing the capability makes the row
    // false, so the key cannot be honoured quietly. The same went for `user` and
    // `password` once the C ABI presented them when it dials.
    // `transport/link/protocols` LEFT this half: the open refuses an endpoint it leaves out.
    // `transport/link/rx/buffer_size` LEFT here for [`UNHONOURED_READER_GAP`]: a link's RX
    // pool is sized from it (`RecyclingArena::for_link`), so the capability the `LinkTxConf`
    // group says wz lacks is one wz has, and only the reader is missing.
    // `transport/link/rx/max_message_size` left this half too: wz acts on it.
    // R2593 — the four socket-buffer keys left this half with the surface's
    // other half: wz acts on them now.
    // `transport/link/tls/close_link_on_expiration` LEFT here for [`UNHONOURED_READER_GAP`]:
    // the tls and quic links tear a link down at its peer chain's expiry when the locator
    // asks (R2600, R2608), and the file's key is the per-link default nobody reads.
    // `transport/link/tx/keep_alive` LEFT here, and its group below: the zenoh-c session reads
    // it ([`C_ABI_SESSION_HONOURED_KEYS`]).
    // `transport/link/tx/queue/allocation/mode` LEFT here and its group below: the queue's shape
    // carries the mode.
    // `transport/link/tx/queue/batching/enabled` LEFT here and its group below: the session's
    // batching window is the switch it names. `time_limit` LEFT with it: the writer's bound is
    // a field of the queue's shape.
    // `transport/link/tx/sequence_number_resolution` LEFT here and its group below: the width
    // a node offers is a parameter of its sessions, which negotiate it with the peer.
    "transport/link/tx/threads",
    // R2363 — `transport/link/unixpipe/file_access_mask` LEFT here for
    // [`UNHONOURED_READER_GAP`]. Its `LinkTxConf` group sentence said wz had no
    // "configurable link-TX surface"; that was true of a `mkfifo` mode written
    // as a literal and stopped being true when the unixpipe link learned to
    // read `#file_mask=<n>` off the locator's config span. The row is recorded
    // in the past tense rather than deleted because a beyond-wz row that
    // becomes a reader gap — wz grew the capability and nothing red — is the
    // exact failure mode [`UNHONOURED_CITATION_LEDGER`]'s own doc names, and
    // this is the first time it has been caught by an instrument rather than
    // by re-reading a group sentence.
    // `transport/multicast/compression/enabled` LEFT here too, for
    // [`C_ABI_SESSION_HONOURED_KEYS`].
    // Open-debt item 913 — `transport/multicast/join_interval` LEFT here, and its group
    // below: the zenoh-c session reads it ([`C_ABI_SESSION_HONOURED_KEYS`]).
    // `transport/multicast/max_sessions` LEFT here, and with it the last of its group below:
    // the "session table" the group said wz lacked was always the dispatcher's peer table, and
    // what it lacked was a cap read from the file and rows that grow to it.
    // `transport/shared_memory/mode` and the two `transport_optimization` keys that named the
    // promotion LEFT here for [`SESSION_HONOURED_KEYS`], and the promotion's group went with
    // its last two: a session makes the subsystem and copies a large message by them.
    // Open-debt item 925 — `transport/unicast/accept_pending` and `accept_timeout` LEFT here,
    // and their group below: the zenoh-c session reads them ([`C_ABI_SESSION_HONOURED_KEYS`]).
    // R2758 — `transport/unicast/max_sessions` LEFT this list too, and this is
    // the one whose classification was actually wrong. "Beyond wz" is the claim
    // that the key needs a capability wz has not got; the capability here is a
    // session table, and the accept loop has held one since it existed. What
    // was missing was a bound on it, which is a comparison rather than a
    // subsystem.
    // `transport/unicast/open_timeout` LEFT this list and its group below: the bound on one open
    // is a timeout around the dial and the handshake, which every opener now runs within.
];

/// The unhonoured keys wz ALREADY ACTS ON and the reader was never told — the
/// second kind, and the one that costs an operator something today.
///
/// R2148 (open-debt item 214). A key here is not a missing feature: the deploy
/// can get the behaviour by hand, so a file that states it looks like it works
/// and does nothing. That is strictly worse than an unimplemented key, which at
/// least fails visibly.
///
/// EVERY ENTRY IS EVIDENCED BY wz's OWN SOURCE NAMING THE UPSTREAM KEY, which
/// is what makes this classification a reading rather than a guess — wz asserts
/// the mapping and the reader contradicts it:
///
/// * (R3075 -- `scouting/gossip/target`, `autoconnect`, `autoconnect_strategy` and
///   `multihop` LEFT this list: the zenoh-c session reads them,
///   [`C_ABI_SESSION_HONOURED_KEYS`].)
/// * `downsampling` — `DownsamplingRule` on the composable `InterceptorChain`,
///   driven today by `--downsample` / `--downsample-freq` (upstream's Hertz
///   unit) / `--downsample-link-protocol` / `--downsample-interface`.
/// * `low_pass_filter` — `LowPassRule` on the same chain, driven by
///   `--max-payload`. R2150 moved both: the group sentence that held them
///   claimed wz needed an interceptor chain, and wz has one.
/// * (`plugins_loading/enabled` LEFT this list: the plugin plane switches its by-name lookup on
///   it, [`HONOURED_CONFIG_KEYS`]. `plugins_loading/search_dirs` left the beyond-wz half beside
///   it: that lookup searches it.)
/// * (`transport/link/tls/{connect_certificate,connect_private_key,enable_mtls,
///   verify_name_on_connect}` LEFT this list: the reader reads them, [`HONOURED_CONFIG_KEYS`].)
/// * (`transport/link/rx/buffer_size` LEFT this list: a session's `LinkRxConf` carries it to the
///   RX pool of every stream link the session wires, [`HONOURED_CONFIG_KEYS`].)
/// * (`transport/link/tls/close_link_on_expiration` LEFT this list: the reader renders it onto
///   the tls, quic and quic-datagram layers of `crate::link_socket::LinkDefaults`,
///   [`HONOURED_CONFIG_KEYS`].)
/// * (`transport/link/unixpipe/file_access_mask` LEFT this list: the reader renders it onto the
///   unixpipe layer of `crate::link_socket::LinkDefaults`, [`HONOURED_CONFIG_KEYS`].)
///
/// ⚠ Being here is NOT a claim that the move is mechanical. R311y844's ten were
/// moved one at a time, and `scouting/multicast/autoconnect` needed R2141 to
/// build a strategy representation first. This list says the capability EXISTS,
/// not that the reader change is free.
///
/// EMPTY is a state this list may be in, and the one it is meant to reach: a key
/// leaves it only by its reader being built. What keeps an empty list from
/// reading as the split having gone unexamined is that every unhonoured key must
/// still be classed, so with nothing here every one of them is a claim in
/// [`UNHONOURED_BEYOND_WZ`] that its group's anchor is absent from wz's code,
/// and a capability wz grows reds that claim and brings the key back here.
pub const UNHONOURED_READER_GAP: &[&str] = &[
    // R2159 (open-debt item 229) — `connect/timeout_ms` LEFT this list for
    // `HONOURED_CONFIG_KEYS`, and it is the one member of item 229's four that
    // WAS a reader gap: R2150 had already found `StaticConnectRetry::timeout_ms`
    // implementing it. Its three siblings were in `UNHONOURED_BEYOND_WZ`, so the
    // item's four keys were never in one state; what made them one ROUND is that
    // they are one seam, not one classification.
    // R2650 — `low_pass_filter` LEFT this list: the classification "wz has the
    // engine and no reader" stopped being true of it the moment the reader landed.
    // R2651 — and `downsampling` follows it out for the same reason.
    // R2652 — and so do the five `access_control/*` keys, which is the whole of
    // that seam: the retention structure their lossy
    // rules-x-subjects-x-policies join demanded is `WzConfig::acl_inputs`, and
    // with it built, none of the seven interceptor keys is a reader gap.
    // R2788 — `plugins` LEFT this list: the reader now carries the section.
    // `plugins_loading/enabled` LEFT this list for `HONOURED_CONFIG_KEYS`: the plugin plane takes
    // it from the reader.
    // R2539 — `region_name` ARRIVED here from [`UNHONOURED_BEYOND_WZ`] the round wz grew the
    // capability (`SessionInitParams::region`, `wz_session_core::extregion`), and it LEFT for
    // [`C_ABI_SESSION_HONOURED_KEYS`] once the reader fed it through the offer of the session.
    // ⚠ R2633 — `routing/router/linkstate/transport_weights` LEFT this list for
    // [`HONOURED_CONFIG_KEYS`], one round after R2632 put it here. That is this
    // list's whole purpose working as designed: R2632 built the capability and
    // the key became a READER gap; R2633 built the reader and it stopped being
    // unhonoured at all. A row here is a statement about what is missing, so it
    // is expected to be short-lived when the missing thing is a reader.
    // R3075 -- `autoconnect`, `autoconnect_strategy` and `target` LEFT this list: the zenoh-c
    // session reads them ([`C_ABI_SESSION_HONOURED_KEYS`]), and `multihop` left after them: the
    // session's gossip plane builds the graph that floods more than one hop.
    // `transport/link/tls/{connect_certificate,connect_private_key,enable_mtls,
    // verify_name_on_connect}` LEFT this list for `HONOURED_CONFIG_KEYS`: the reader reads them
    // and the open hands them to the tls links.
    // MOVED here from `UNHONOURED_BEYOND_WZ` and its `LinkTxConf` group, the R2363 class again:
    // the link-RX pool has taken its size as a parameter since R2742, and only the default
    // reaches it, so what is missing is the reader and not a configurable RX surface.
    // It then LEFT for `HONOURED_CONFIG_KEYS` once a session's `LinkRxConf` carried the read
    // value to the links it wires.
    // MOVED here from `UNHONOURED_BEYOND_WZ` and its `LinkTxConf` group: R2600 and R2608 built
    // the expiry teardown on the quic and tls links, armed from the locator's
    // `close_link_on_expiration`. Upstream renders this key into each tls endpoint's config as
    // the per-link default (`io/zenoh-links/zenoh-link-tls/src/utils.rs`
    // @ `.close_link_on_expiration()`), which is the reader change left.
    // It then LEFT for `HONOURED_CONFIG_KEYS` once the reader rendered the key onto the tls and
    // quic layers of `LinkDefaults`.
    // R2363 — MOVED here from `UNHONOURED_BEYOND_WZ`, and the move is the
    // finding rather than the bookkeeping: that list's `LinkTxConf` group said
    // wz lacked "a configurable link-TX surface" for this key, which was true
    // while wz's `mkfifo` mode was a literal. It is not true any more — the
    // unixpipe link now reads `#file_mask=<n>` off the locator's config span
    // and hands it to every FIFO it creates. What is left is the READER: the
    // zenoh key is upstream's per-link DEFAULT, merged into each endpoint's
    // config span by `UnixPipeConfigurator::inspect_config`, and wz's
    // JSON5 reader has no field for it. This is the exact class the ledger's
    // own doc warns about — a beyond-wz row that becomes a reader gap because
    // wz grew the capability, and reds nothing on its own.
    // It then LEFT for `HONOURED_CONFIG_KEYS` once the reader rendered the key onto the unixpipe
    // layer of `LinkDefaults`.
];

/// WHICH subsystem each [`UNHONOURED_BEYOND_WZ`] key would need, as data —
/// `(what wz would need, the wz-code anchor that must be ABSENT, the keys)`.
///
/// R2151 (open-debt item 540) — the mirror of [`UNHONOURED_CITATION_LEDGER`],
/// and the half that one structurally could not reach. That ledger's population
/// is the keys wz's source NAMES: nineteen of seventy-nine, with the other sixty
/// reported as outside what it claims. A key wz grew a capability for under a
/// spelling of its own leaves no citation, so it stays in
/// [`UNHONOURED_BEYOND_WZ`] silently — and an operator's file that states it then
/// looks like it works and does nothing.
///
/// # Why a table and not a sweep
///
/// Three derivations were measured this round and all three are FLOORS. Leaf
/// identifiers: 30 of 72 candidates, dominated by homonyms, and it misses
/// `connect_certificate` because wz calls it `cert_chain_pem`. Key segments
/// against wz's module and crate names: a different 30, and it misses the whole
/// TLS group because `tls` is a segment twelve surface keys share. Upstream's own
/// config type names: catches `access_control` (wz mirrored `AclConfig`) and
/// neither of the other two (`PluginsConfig` → `PluginRegistry`, `TLSConf` →
/// `tls_config`). A sweep that finds a third of what is there, differently each
/// time, is a candidate generator, not a gate.
///
/// So the obligation is per ROW instead. Every key in [`UNHONOURED_BEYOND_WZ`]
/// belongs to exactly one group here — the gate derives that from the list, so a
/// new key with no group reds rather than defaulting — and every group names the
/// thing wz would need as an identifier that must NOT appear in wz's code, with
/// comments stripped first. When wz grows that thing, the anchor appears and the
/// group reds; that is the whole mechanism.
///
/// # What it cannot do, stated rather than hidden
///
/// An absence claim is satisfiable by naming something nobody would ever write.
/// Nothing here stops that, and the gate's two other checks are what raise the
/// cost: the anchor must also appear in [`UNHONOURED_BEYOND_WZ`]'s own doc, next
/// to the sentence a human reads, and the groups must account for every key. A
/// determined author can still sub-group a failure away ("wz lacks the X-with-Y
/// subsystem"); what they cannot do is leave a key ungrouped or write an anchor
/// the prose does not carry.
pub const UNHONOURED_BEYOND_GROUPS: &[(&str, &str, &[&str])] = &[
    // The declaration-aggregation group is GONE, not emptied: both its keys are honoured,
    // `crate::declaration_aggregation` being the strategy the row said wz lacked.
    // The per-key publisher QoS group is GONE, not emptied: a session applies its one key
    // ([`SESSION_HONOURED_KEYS`]).
    // The plugin auto-discovery group is GONE, not emptied: its one key is
    // honoured, the plugin plane searching `plugins_loading/search_dirs` by name.
    // The "a credential store" group is GONE, not emptied: its history is that
    // `key_size` / `known_keys_file` left it for [`UPSTREAM_INERT_CONFIG_KEYS`] (R2336,
    // upstream reads neither), the usrpwd dictionary left with R2567, the four pubkey
    // identity keys left with R2627, and its last two members, usrpwd's `user` and
    // `password`, left when the C ABI began presenting them from its config when it
    // dials. A group claims wz has no such store for the keys it names; with no key left
    // there is nothing for the claim to be about.
    (
        "a configurable link-TX surface",
        "LinkTxConf",
        &[
            // `transport/link/protocols` LEFT this group: the open refuses an endpoint whose
            // protocol the whitelist leaves out.
            // `transport/link/rx/buffer_size` LEFT this group: a link's RX pool is sized from
            // it, so it is a reader gap, not a link-TX surface wz lacks.
            // `transport/link/rx/max_message_size` LEFT this group: wz now has
            // the bound it configures, a session's reassembly cap.
            // `transport/link/tls/close_link_on_expiration` LEFT this group: the tls and quic
            // links close at the peer chain's expiry when the locator asks.
            // `transport/link/tx/keep_alive` LEFT this group: a keepalive's share of a lease is
            // a parameter of the session, as its lease is.
            // `transport/link/tx/queue/allocation/mode` LEFT this group: a queue's shape says
            // when its batches are taken.
            // `transport/link/tx/queue/batching/enabled` LEFT this group: the session's
            // batching window opens or stays shut by it. `time_limit` LEFT with it: the
            // writer takes its bound from the queue's shape.
            // R2925 — the eight sizes and the two waits LEFT this group: wz
            // now has the per-priority bounded queues and the drop-vs-block
            // waits they configure. R2926 — and the per-fragment drop cap
            // followed, once a fragment chain asked for room per fragment.
            // `transport/link/tx/sequence_number_resolution` LEFT this group: the width a
            // session offers is its own parameter, as its lease is.
            "transport/link/tx/threads",
            // R2363 removed `transport/link/unixpipe/file_access_mask` from
            // this group: wz now HAS the surface for it (a per-locator FIFO
            // mode), so the group's own sentence stopped describing it and it
            // moved to `UNHONOURED_READER_GAP`.
        ],
    ),
    // The "a configurable session table" group is GONE, not emptied. R2758 found its name was two
    // things and wz had the table all along: `accept_loop`'s `faces` for the unicast cap, which
    // left first. Its members followed one by one as each was built (the half-open accept
    // pipeline, the open bound, the shared-memory switch, the multicast compression and beacon
    // interval), and the last, `transport/multicast/max_sessions`, left once the multicast
    // dispatcher's peer table took its cap from the file and grew to it on a heap host. A group
    // with no key is a hard failure, so the row went with its last key.
    // R2159 (open-debt item 229) — the `ListenConfig` group ("a dial/listen
    // failure policy") STOOD HERE with four keys and is GONE, because wz grew
    // the thing it named. `crate::startup_phase` carries the budget, the
    // exit-on-failure decision and upstream's four-arm fork, and the two mesh
    // run-modes drive both phases through it. This is the outcome R2151 built
    // the table FOR: the day wz grows a capability, its group reds rather than
    // going quietly stale.
    // R2230 (item 579/582) — the `configurable link-state weighting` /
    // `RoutingConf` group lost two of its three rows, because upstream 1.10.0
    // retired both: `peers_failover_brokering` is a deprecated no-op and
    // `routing.peer` is parsed and discarded. This is the group table working in
    // the direction R2151 built it for, mirrored — a row goes when UPSTREAM
    // stops naming the capability, not only when wz grows it.
    //
    // ⚠ R2632 — the group is GONE, not edited, because wz grew the thing it
    // said wz had no part of: `LinkstateNetwork::update_link_weights` plus
    // `RouterForwarder::update_router_link_weights`. Its last key moved to
    // [`UNHONOURED_READER_GAP`], and a group with no keys is a hard failure by
    // design, so the row could not be left standing empty either.
    // R2230 (open-debt item 579) — the four groups the 1.10.0 pin brought in.
    // Each states the thing wz would need as a NAME that must not exist in wz's
    // code, which is what makes a future capability red its own row rather than
    // leave the group quietly stale.
    // Item 751 (step 7d-2) — the `GatewayConf` group is GONE, not emptied: wz
    // grew "a gateway region-partitioning plane" (`region_partition`, applied by
    // the region-hat forwarder), and its one key moved to
    // [`HONOURED_CONFIG_KEYS`].
    // ⚠ R2539 — the `RegionName` group is GONE from this list, not edited.
    // Every row here claims wz has no such thing, and `unhonoured_kind_evidence
    // _gate` checks that claim against wz's own code: it found `RegionName` at
    // three files and refused the push. wz HAS a node region identity now; the
    // key is a reader gap, which is a different list.
    // The per-keyexpr statistics group is GONE, not emptied: its one key is honoured.
    // The implicit large-message promotion group is GONE, not emptied: a session copies a large
    // message into its provider by its two keys ([`SESSION_HONOURED_KEYS`]).
    // R2950 — the `ScoutingDelay` group is GONE, not emptied: wz grew "a
    // startup scouting delay" (the C-ABI peer open's start window), and its one
    // key moved to [`HONOURED_CONFIG_KEYS`].
    // R2626 — the `TimestampingConf` group is GONE, not emptied. Its single key
    // `timestamping/drop_future_timestamp` moved to [`HONOURED_CONFIG_KEYS`]
    // when wz built zenoh's drop arm, and a group anchored on "a name absent
    // from wz's code" cannot survive that name arriving. An empty group left
    // behind would be a claim with no subject.
    // §5.23 `adminspace-core` — the config-metadata group is GONE for the same
    // reason: its single key moved to [`HONOURED_CONFIG_KEYS`].
    // R3075 -- the `set_gossip_enabled` group is GONE for it too: its single key,
    // `scouting/gossip/enabled`, is read by the zenoh-c session now, which holds a
    // gossip plane or none by it.
];

/// The legal KINDS a [`UNHONOURED_CITATION_LEDGER`] row may carry, and the one
/// place a new one is added.
///
/// Kept as data rather than as a Rust `enum` because the gate that evaluates
/// each kind's evidence is a static reader outside this crate, and the R2138
/// rule for that shape is that the gate DERIVES its vocabulary from the source
/// instead of carrying a copy. A typo'd kind is then a red in
/// `every_unhonoured_citation_row_is_legal_and_matches_its_list`, not a row the
/// gate silently skips.
///
/// R2150 deliberately ships FOUR, each with at least one row. A fifth,
/// `upstream-only` (the doc names a symbol that exists only upstream), was
/// drafted and DROPPED: after the sweep every candidate for it turned out to be
/// one of the four below, and item 539's own example of that kind —
/// `get_global_connect_timeout` beside `connect/timeout_ms` — turned out to be a
/// misclassified `wz-has-it`. A branch with no population is a branch nobody
/// has ever run. (R2159 then HONOURED `connect/timeout_ms`, so it is no longer
/// in this ledger's population at all; the sentence is R2150's reasoning about
/// a kind that was dropped, not a live classification.)
///
/// `foreign-node-config` (wz's source spells the key only to configure a genuine zenohd on the
/// other side of the wire) LEFT with its last row: `qos/publication` and
/// `transport/link/tx/sequence_number_resolution` are both honoured now, and a kind with no
/// population is a branch nobody runs, the reason `upstream-only` was dropped above.
///
/// `not-this-key` (the citing site is about a different wz mechanism) LEFT with its last row
/// too: `transport/unicast/open_timeout` was cited beside the per-candidate dial bound, and the
/// key is honoured now as the bound on a whole open, which that dial bound runs inside. A key
/// that needs the kind again brings it back with its row, its anchor and its `NOT-THIS-KEY:`
/// disclaimer in one change.
pub const UNHONOURED_CITATION_KINDS: &[&str] = &[
    "asserted-ignored",
    // `foreign-node-config` and `not-this-key` stood here; see above for why they left.
    "wz-has-it",
];

/// WHY wz's own source spells an upstream key wz does not honour — one row per
/// such key, `(key, kind, anchor)`.
///
/// R2150 (open-debt item 539) — the sibling of the split R2148 made. That round
/// divided [`UNHONOURED_UPSTREAM_CONFIG_KEYS`] into "wz cannot" and "the reader
/// was never told", and
/// `every_unhonoured_key_says_which_kind_of_unhonoured_it_is` forces the
/// division to be TOTAL, DISJOINT, un-orphaned and to sum. None of those four
/// asks whether a row's kind is RIGHT. A `UNHONOURED_BEYOND_WZ` row that
/// becomes a reader gap — because wz grows the capability — reds nothing, and
/// that is the worse half of the class: an operator's file that states the key
/// looks like it works and does nothing.
///
/// # The rule item 539 pre-refuted, and why this is not it
///
/// "wz's source names the key, therefore wz honours it" is FALSE, and the item
/// measured three counter-reasons before filing. The sweep this ledger answers
/// to found a fourth and a fifth, so the answer is not a single predicate but a
/// DECLARED kind per row, each with its own machine-checked anchor:
///
/// * `wz-has-it` — the citation IS the capability. The row must sit in
///   [`UNHONOURED_READER_GAP`], and `anchor` names a wz symbol that must EXIST
///   in wz's code (not merely in its prose).
/// * `not-this-key` — a DIFFERENT wz mechanism is what the citing site is
///   about. `transport/unicast/accept_timeout` is item 539's own example: the
///   citing doc is a unixpipe-only `HANDSHAKE_TIMEOUT` that happens to match
///   the key's default, over a listener upstream gives no bound at all.
///   `anchor` names that other mechanism, and it must EXIST — AND the mechanism
///   must DISCLAIM the key where the two meet. See below. The kind has no row today and is
///   out of [`UNHONOURED_CITATION_KINDS`]; this paragraph and the next say what bringing it
///   back obliges.
///
/// # The disclaimer, and the hole it closes (R2155, open-debt item 541)
///
/// `wz-has-it` and `not-this-key` both require their anchor PRESENT in wz's
/// code, so one symbol satisfies two OPPOSITE claims and nothing compared them.
/// R2152 measured the consequence: `plugins` — a key R2151 had just PROVEN wz
/// acts on — went back into [`UNHONOURED_BEYOND_WZ`] in two edits, both halves
/// green. Re-kind its row to `not-this-key` keeping the same anchor, then give
/// it a one-key group with an invented absent anchor.
///
/// The three repairs item 541 recorded were all measured and all rejected.
/// Banning a shared anchor reds this tree today, because `PluginRegistry`
/// legitimately carries both kinds (`plugins` has it, `plugins_loading/search_dirs`
/// only neighbours it). Restricting group anchors to names wz's prose already
/// uses would red TWELVE of the thirteen groups — measured, and worse than the
/// item guessed. "A one-key group moved from another group" needs history a
/// static reader of one tree does not have.
///
/// So the discriminator is not a ban but an OBLIGATION, and its whole force is
/// WHERE it must be discharged: a `not-this-key` row's mechanism must carry
/// `NOT-THIS-KEY: <key>` in a file that both holds the anchor in code and cites
/// the key. Re-kinding `plugins` now demands writing "PluginRegistry is not what
/// honours `plugins`" into `plugin.rs`, beside the registry that loads, starts
/// and stops plugins. The gate cannot prove that false; a person reading the
/// file cannot miss that it is.
///
/// ⚠ Stated rather than hidden: this raises the cost of the lie, it does not
/// make it impossible. Nothing here can decide whether a mechanism truly serves
/// a key — 539, 540 and this round each measured a different sweep failing to,
/// and the honest move was to put the claim where it is most visible instead of
/// pretending to derive it.
/// * `asserted-ignored` — the citing line is wz's own test asserting the key is
///   IGNORED. The strongest citation there is, and it says the opposite of
///   "honoured". `anchor` is the word that must appear on the citing line.
/// * `foreign-node-config` — wz spells the key to configure the OTHER
///   implementation. Every interop leg that launches a stock `zenohd` with
///   `transport/auth/...` is this. `anchor` is the marker every citing FILE
///   must carry.
///
/// # What this cannot do, stated rather than hidden
///
/// The population is derived from a text sweep, so it is exactly the keys wz
/// NAMES — not the capabilities wz HAS. A capability wz grows under a spelling
/// of its own produces no citation and no row: `low_pass_filter` was such a
/// case until this round, and it took reading a group sentence, not the sweep,
/// to find it. The residue is open-debt item 540. What the ledger does buy is
/// that a wrong kind now costs a symbol that must exist and a list the row must
/// sit in, instead of a sentence.
pub const UNHONOURED_CITATION_LEDGER: &[(&str, &str, &str)] = &[
    // R2652 — the five `access_control/*` rows are GONE, for the reason the
    // `connect/timeout_ms` note below records: this ledger's population is the
    // UNHONOURED keys wz's source names, and honouring a key removes it from
    // that population. Their kind was `wz-has-it`, which was true throughout —
    // what changed is that the reader wz-has-it described is now built.
    // R2159 (open-debt item 229) — the `connect/timeout_ms` / `wz-has-it` /
    // `StaticConnectRetry` row is GONE, because the key is honoured now and
    // this ledger's population is the UNHONOURED keys wz's source names. Check
    // 2 of `unhonoured_kind_evidence_gate.py` is what forces the deletion: a
    // verdict about a key no longer in the population is "a verdict about
    // evidence that is gone".
    // R2651 — `downsampling`'s row is GONE, as `low_pass_filter`'s was: this
    // ledger carries kind evidence for UNHONOURED keys, and the evidence gate
    // reds on a row whose key the reader now honours.
    // R2650 — `low_pass_filter`'s row is GONE: this ledger carries kind evidence
    // for UNHONOURED keys, and `unhonoured_kind_evidence_gate` reds on a row whose
    // key the reader now honours.
    // §5.23 `adminspace-core` — `metadata`'s row is GONE: the reader honours
    // the key now, and `AdminLocalData`'s "not this key" disclaimer went with it.
    // R2788 — `plugins`' row is GONE: the reader honours the key now, and this
    // ledger carries evidence for unhonoured keys only.
    // R2864 — `gateway/south`'s row is GONE (item 751, step 7d-2): the reader
    // honours the key now, and `extbound.rs`'s "not this key" disclaimer went
    // with it.
    // The `plugins_loading/enabled` row is GONE: the reader honours the key now, and this ledger
    // carries evidence for unhonoured keys only.
    // `plugins_loading/search_dirs`' "not this key" row is GONE with the
    // disclaimer beside `PluginRegistry`: the reader honours the key now.
    // R2200 (open-debt item 558) — the `qos/publication` / `foreign-node-config` row is GONE:
    // wz's source still spells the key to configure the genuine zenoh `z_pub` example
    // (`spawn_publishing_zenoh_zpub`), and a session of wz now applies it for itself
    // ([`SESSION_HONOURED_KEYS`]), so this ledger, whose population is the unhonoured keys,
    // has no verdict to give about it.
    // R2633 — the `routing/router/linkstate/transport_weights` / `wz-has-it` /
    // `update_router_link_weights` row R2632 added is GONE, deleted one round
    // after it was written, because the key is honoured now and this ledger's
    // population is the UNHONOURED keys wz's source names. Check 2 of
    // `unhonoured_kind_evidence_gate.py` forces the deletion, in the same words
    // it used for `connect/timeout_ms`: a verdict about a key no longer in the
    // population is "a verdict about evidence that is gone".
    // The `region_name` / `wz-has-it` row (R2437, kind changed at R2539) left with its key: the
    // reader feeds `SessionInitParams::region` through the offer of the session.
    // R3075 -- the `autoconnect`, `autoconnect_strategy`, `target` and `multihop` rows left with
    // their keys.
    // R2336 (open-debt item 15) — the `transport/auth/pubkey/known_keys_file`
    // row left with the key. This ledger's population is the UNHONOURED
    // SURFACE, and the key is [`UPSTREAM_INERT_CONFIG_KEYS`] now; wz's source
    // still spells it, and what those citations say is precisely that upstream
    // never implemented it (`// @TODO: populate lookup file`), which is the
    // classification rather than a gap in it.
    // R2627 — the `foreign-node-config` rows for `transport/auth/pubkey/
    // private_key_file` and `public_key_file` are GONE, for the reason R2567
    // gives below and in the same words: they said wz names these keys only to
    // configure a FOREIGN zenohd in an interop test, and wz now honours them for
    // itself. A verdict about evidence that is gone is removed, not reworded.
    // R2567 — the `foreign-node-config` verdict for
    // `transport/auth/usrpwd/dictionary_file` is GONE, because the evidence it
    // stood on is gone: it said wz names this key only to configure a FOREIGN
    // node (zenohd) in an interop test. wz now honours it for itself, so the row
    // would be a recorded verdict about a state of affairs that no longer
    // exists. The gate that caught this says exactly that -- "a verdict about
    // evidence that is gone" -- which is why the row is removed rather than
    // reworded.
    // And the same for `transport/auth/usrpwd/user` and `password`: their rows said
    // wz names them only to configure a FOREIGN zenohd, and the C ABI now reads
    // them for itself, so the rows are removed for the same reason.
    // And for `transport/link/tls/{connect_certificate,connect_private_key,enable_mtls,
    // verify_name_on_connect}`: their rows said the capability was in wz and the reader was
    // not, and the reader reads them now.
    // The `transport/link/rx/buffer_size` row is GONE: the reader honours the key now, and this
    // ledger carries evidence for unhonoured keys only.
    // The `transport/link/tls/close_link_on_expiration` row is GONE: the reader honours the key
    // now, and this ledger carries evidence for unhonoured keys only.
    // The `transport/link/unixpipe/file_access_mask` row is GONE: the reader honours the key
    // now, and this ledger carries evidence for unhonoured keys only.
    // R2925 — the `queue/size/data` row R2226 (open-debt item 575) kept here is
    // GONE, for the reason R2593's `so_sndbuf` row went: wz honours the key now,
    // and the ledger answers only for keys wz does not act on. The zenohd
    // fixture that spells it (`spawn_zenohd_shallow_tx_queue_on_ephemeral_tcp`)
    // still configures the far side exactly as before.
    //
    // `transport/link/tx/sequence_number_resolution`'s row is GONE for the same reason: a
    // node's own file now sets the width it offers. The zenohd fixtures that spell the key
    // (`spawn_zenohd_sn_resolution_and_qos_on_ephemeral_tcp`) still put a width on the far
    // side, which is the half only a genuine router's InitAck can show wz adopting.
    // With it the `foreign-node-config` kind had no row left (`qos/publication`, its other
    // member, is honoured by a session), so the kind left the vocabulary.
    ("transport/link/tx/threads", "asserted-ignored", "ignored"),
    // Open-debt item 913 — `transport/multicast/join_interval`'s row is GONE: the zenoh-c
    // session honours the key now, and this ledger carries evidence for unhonoured keys.
    // Open-debt item 925 -- `transport/unicast/accept_timeout`'s row is GONE too: the zenoh-c
    // session honours the key, so the ledger of unhonoured keys carries no evidence for it.
    // Open-debt 732 -- `transport/unicast/open_timeout`'s `not-this-key` row is GONE: the key
    // is honoured, as the bound on a whole open, and the per-candidate dial bound it was cited
    // beside runs inside that bound rather than in place of it.
];

/// The two decisions an [`UNHONOURED_DISPOSITIONS`] row may carry, and the one place a third is
/// added.
///
/// * `build` — wz is to honour the key. The reason names what is missing: the subsystem, or for
///   a reader gap only the reader.
/// * `exclude` — wz will not honour the key, and the reason is why there is nothing to honour.
///
/// Data rather than an `enum` for the reason [`UNHONOURED_CITATION_KINDS`] gives: a script reads
/// the vocabulary out of this source instead of carrying a copy of it.
pub const UNHONOURED_DISPOSITION_KINDS: &[&str] = &["build", "exclude"];

/// What wz DECIDES about each key it does not honour, `(key, kind, reason)`: build it, or
/// exclude it, and why.
///
/// [`UNHONOURED_BEYOND_WZ`] and [`UNHONOURED_READER_GAP`] say why a key is unhonoured today;
/// neither says whether that is a gap wz means to close. Without the decision every key of
/// [`UNHONOURED_UPSTREAM_CONFIG_KEYS`] reads as the same open question, and a key upstream
/// itself does nothing with weighs as much as a missing subsystem. So every one of them carries
/// exactly one row here, of a kind in [`UNHONOURED_DISPOSITION_KINDS`], and a reader gap is
/// never excluded: a capability wz already has is not one it declines.
/// `every_unhonoured_key_carries_one_disposition` holds that, and `deepenable_audit.py` reads
/// this table and prints the split beside the surface it measures. A reason is plain text with
/// no quote, backslash or comment marker, so that the script reads every row whole.
///
/// One row is excluded. Upstream reads `transport/link/tx/threads` into its transport manager's
/// configuration (`io/zenoh-transport/src/manager.rs` @ `self = self.tx_threads(*link.tx().threads());`)
/// and copies it on into the built manager (`io/zenoh-transport/src/manager.rs` @ `tx_threads: self.tx_threads,`),
/// and no line of the pinned checkout reads that field back: its TX tasks run on the shared
/// runtime whatever the value. There is no behaviour to honour, and wz's own test asserts the
/// key ignored (the `asserted-ignored` row above).
pub const UNHONOURED_DISPOSITIONS: &[(&str, &str, &str)] = &[
    // A row leaves with its key once the key is honoured. This comment keeps the table one row
    // per line when one row is left: `deepenable_audit.py` reads the body up to a line holding
    // only `];`.
    (
        "transport/link/tx/threads",
        "exclude",
        "upstream stores it on its transport manager config and nothing reads it back",
    ),
];

/// Is `path` a key stock zenoh knows — itself, or under a subtree it knows?
///
/// The DESCENDANT half is not a looseness: several upstream keys are whole
/// subtrees that resolve to `null` when unset (`connect/retry`, `metadata`,
/// `plugins`), so a config that fills one in carries leaves BELOW the path the
/// resolved tree shows. Refusing those would refuse valid configs.
///
/// The residual, stated rather than hidden: zenoh's own check is finer. It
/// deserialises into typed structs with `deny_unknown_fields`, so it refuses a
/// bogus field INSIDE `connect/retry` too, where this accepts anything under a
/// known opaque node. wz's boundary is therefore a SUPERSET of zenoh's by
/// exactly the fields nested inside subtrees wz does not model.
/// Honoured keys whose EFFECT is witnessed on the WIRE — read back out of a
/// frame the node actually wrote, not out of a struct it filled in.
///
/// R2083 (open-debt item 220) — the distinction this constant exists for is the
/// one 220 names: an oracle that compares VALUES shows wz read what zenoh read,
/// and says nothing about wz DOING it. R2082 built the first such chain
/// (`batch_size`, dissected out of the InitSyn the demo sent) after item 211
/// observed that a discarded value opens a session just as well as an honoured
/// one. A key here has that chain; a key not here does not, and the sweep in
/// `wz-ap-demo`'s tests makes which is which a per-key fact rather than prose.
///
/// ⚠ It is SHORT on purpose and must not be padded. Adding a key here is a claim
/// that a leg reads it off a frame, and `wz_reads_a_stock_zenohd_config`'s wire
/// leg is driven by this constant — a name added without a witness reds there.
///
/// R2085 (open-debt item 505) adds `transport/link/tx/lease`, the first entry
/// read out of a frame BEYOND the demo's first. `lease` is announced in the
/// OPEN, and a listener that never answers the InitSyn gives the node no reason
/// to send one — which is why 211 could prove only one of the two values it
/// named. The leg now returns an InitAck built by `handshake_encode::encode_init`
/// and reads the OPEN that follows.
///
/// R2086 adds two transport CAPABILITIES. They carry no value on the wire —
/// each is a UNIT extension on the InitSyn (`ext_name.rs`: `low_latency` 0x5,
/// `compression` 0x6) — so what the leg reads is whether the node offered it at
/// all, which is the whole of what the file asked for.
///
/// R2087 (open-debt item 506) adds the THIRD such key,
/// `transport/unicast/qos/enabled` (`qos` 0x1), and it is the one that had to be
/// BUILT rather than measured. R2086 asked it both ways and got the same offer
/// set either way, because the demo's initiator offer took no qos argument at
/// all: the key was honoured by the reader, expanded into `--qos`, and the flag
/// selected only the AGGREGATED multilink path, so on a single-link open it
/// reached nothing. Unlike its two siblings, this one is half of an EXCLUSIVE
/// pair — zenoh bails on qos + lowlatency at `unicast/manager.rs:264` — so
/// wiring it meant refusing the pair, not just adding a third boolean.
///
/// R2095 (open-debt item 513) adds the FOURTH capability,
/// `transport/shared_memory/enabled`, and — more importantly — WIDENS what
/// every entry above claims.
///
/// # The claim's scope, which item 513 was filed to move
///
/// Until R2095 these keys were proven on ONE of wz's two dial paths. The leg's
/// fixture said `mode: "client"` and the comment beside it said why: a peer
/// document had begun selecting the peer MESH, and the mesh built no
/// [`SessionOffer`](crate::session_open::SessionOffer) at all, so
/// `initiator_offer` was reached from the single-session `Role::Initiator` arm
/// and from nowhere else. The three capability keys were therefore proven of
/// `--connect` and of nothing else — a narrowing that was written down rather
/// than hidden, and left as this item's work.
///
/// The leg now asks every key of THREE run-modes — `--connect`, `--peer` and
/// `--router-hat` — from the same document, and a key is declared here only
/// when all three carry it. `peer_loop` threads a per-node offer through both
/// its dial and its accept sites (`accept_loop.rs`, `FaceSources::offer`), which
/// is upstream's own shape: `StateOpen` and `StateAccept` are built from the
/// same `manager.config.unicast.*`.
///
/// ⚠ The `shm` row is the Init offer (`extshm::SHM_INIT_EXT_HEADER`, ZBuf at
/// id `0x2`), NOT the UNIT at the same numeric id that R311y505's cross-impl
/// note is about. The two live in one module and one sentence has covered both;
/// the leg measured which one the InitSyn actually carries rather than reading
/// that sentence.
pub const CONFIG_KEYS_PROVEN_ON_THE_WIRE: &[&str] = &[
    // R2179 (open-debt item 220) — the first key here proven by moving the ARM
    // rather than the FILE, and the first whose effect is a FIELD of the
    // InitSyn rather than an extension on it. `mode` selects the run-mode, the
    // run-mode is the node's role, and the role is the two bits the InitSyn's
    // `cbyte` carries; the leg reads all three run-modes and requires their
    // whatami readings to differ, which is the arm-axis twin of the two-file
    // rule every row below is held to.
    "mode",
    "id",
    "transport/link/tx/batch_size",
    "transport/link/tx/lease",
    // The frame half of the InitSyn's `sn_res` byte, behind the `S` flag upstream sets for any
    // width off its 32-bit default (`commons/zenoh-codec/src/transport/init.rs` @
    // `if resolution != &Resolution::default() || batch_size != &batch_size::UNICAST {`).
    "transport/link/tx/sequence_number_resolution",
    "transport/shared_memory/enabled",
    "transport/unicast/lowlatency",
    "transport/unicast/compression/enabled",
    "transport/unicast/qos/enabled",
    // R2202 (open-debt item 220) — the first key here proven off a frame that is
    // not a handshake at all, and therefore the first that the leg's TCP acceptor
    // structurally could not have read.
    //
    // Upstream carries `ext_qos` on the multicast Join (`zenoh-protocol`
    // join.rs:103) and gates it on this exact key
    // (`config.transport().multicast().qos().enabled()`, `io/zenoh-transport`
    // multicast/manager.rs:118, reaching `next_sns.len() == Priority::NUM` at
    // multicast/link.rs:485). wz's chain is the mirror: `--multicast-qos` reaches
    // `MulticastParams::is_qos` (`multicast_glue::spawn_router_mcast_egress`),
    // which is what `multicast_join::encode_join` reads to set the `Z` flag and
    // append the per-priority table.
    //
    // ⚠ Its ARM SCOPE is narrower than every row above and the leg does not take
    // that on trust: wz spawns a multicast egress inside `run_router_hat` alone,
    // so the two dial arms broadcast nothing — which the sweep DERIVES from what
    // the arms did rather than reading off a list of exempt ones. An arm that
    // starts beaconing is judged the moment it does.
    "transport/multicast/qos/enabled",
    // R2203 (open-debt item 220) — the first key here whose subject is a node
    // with TWO links rather than a frame a lone node emits.
    //
    // The forwarder spends `timestamping.enabled` at exactly ONE site:
    // `route_push` (`router_forward.rs`), the path an
    // inbound Push takes on its way out the other faces, which is zenoh's own
    // single stamp point (`dispatcher/pubsub.rs:328`). The wire form is the Put's
    // `T` flag and the `timestamp` behind it (`zenoh-protocol` put.rs:43 / :50).
    // So the leg stands up a three-node star — publisher, this node, subscriber —
    // taps BOTH of the node's links, and reads the flag off the Put that came out
    // while the inbound half proves one went in bare.
    //
    // ⚠ There is no publish-side auto-stamp to read instead. On the
    // single-session path this key only chooses which clock `FallbackStamp`
    // borrows, and both clocks stamp (`timestamp_source.rs`), so no frame
    // differs; `node_hlc` is read once per forwarder and nowhere else.
    //
    // ⚠ Its ARM SCOPE is narrower again, and DERIVED again: relaying needs two
    // faces, so the sweep asks only the run-modes `default_listen_endpoint`
    // gives a listener to — which is upstream's answer, not the leg's, and puts
    // `WhatAmI::Client` out by upstream's own rule that a client never listens.
    "timestamping/enabled",
    // R2204 (open-debt item 220) — the LAST key of that item's `not-yet-read`
    // queue, and the one the register had written off as blocked on an RSA
    // implementation. Re-measured, that was wrong about wz: the leg's own
    // per-arm ext dump already showed `multi_link` on the InitSyn of the
    // `--max-links 2` arm and on no other, so this tree ALREADY offers the
    // extension when the aggregation budget is above one — `peer_loop` picks
    // `dial_face_multilink`, whose establishment negotiates ext `0x4`
    // (`accept_loop.rs`). What upstream needs an `RsaPrivateKey` for
    // (`multilink.rs:44-56`) is the challenge's CONTENT; what this list claims
    // is that the frame moved with the file, and the offer is what moves.
    //
    // ⚠ Its obstacle was never the wire. `--max-links` is an argv flag, an
    // argv-typed flag is authoritative over the file (`args.rs`, `decide_pair`),
    // and the leg's arms typed one — so no arm could attribute the offer to the
    // DOCUMENT until an arm that types no number existed. The sweep derives that
    // arm set from its own table and holds each kept arm to a THIRD, key-less
    // document, so "this arm ignores the key" cannot be confused with "this arm
    // aggregates whatever the file says".
    "transport/unicast/max_links",
];

/// The only keys below which a real zenohd accepts leaves this tree's census
/// surface does not list.
///
/// R2078 (open-debt item 501) — MEASURED, one zenohd run per entry, at the
/// pinned checkout. Two kinds sit here together because the acceptance boundary
/// treats them the same:
///
/// * OPAQUE subtrees whose contents upstream does not validate at all —
///   `plugins` (a plugin's own config), `metadata` (free-form), and
///   `connect/retry`, which is the one exception in an otherwise strict tree
///   (measured: a real zenohd handed `connect: { retry: { period_init_mss: 250 } }`
///   starts and drops the field, while the same typo under `transport/link/tx`
///   or `transport/link/tls` refuses to start).
/// * MODE-DEPENDENT keys, whose value may be a `{ router, peer, client }` table
///   instead of the value itself. Every one of them was run: the table form
///   starts. The two `autoconnect_strategy` keys nest one level FURTHER
///   (`{ peer: { to_router: "always" } }`, `DEFAULT_CONFIG.json5:159-162`), which
///   is why a prefix rule and not a fixed depth.
///
/// ⛔ This list is what keeps the tightening below from becoming the OPPOSITE
/// defect. Refusing a document a real zenohd accepts is worse than accepting one
/// it refuses: the first stops a working deployment, the second only fails to
/// catch a typo. Every entry earns its place by execution.
pub const DEEPENABLE_UPSTREAM_KEYS: &[&str] = &[
    "connect/endpoints",
    "connect/exit_on_failure",
    "connect/retry",
    "connect/timeout_ms",
    "listen/endpoints",
    "listen/exit_on_failure",
    // R2079 — `listen/retry` was MISSING from R2078's list, which made wz refuse
    // `listen: { retry: { period_init_ms: 250 } }` — a file a real zenohd starts
    // on. It is `connect/retry`'s twin and opaque for the same reason; R2078
    // enumerated the mode-dependent keys from upstream's declarations and did
    // not think to look for a second opaque subtree beside the one it knew.
    // Found by sweeping the WHOLE surface against a real zenohd rather than by
    // re-reading the list.
    "listen/retry",
    "listen/timeout_ms",
    "metadata",
    "plugins",
    "scouting/gossip/autoconnect",
    "scouting/gossip/autoconnect_strategy",
    "scouting/gossip/target",
    "scouting/multicast/autoconnect",
    "scouting/multicast/autoconnect_strategy",
    "scouting/multicast/listen",
    "timestamping/enabled",
];

/// R2957 — the SIXTH organ of [`honours_config_key`]: keys a C ABI's session
/// acts on when it opens, and the wz node does not.
///
/// Its own list rather than rows of [`HONOURED_CONFIG_KEYS`], because that one
/// means more: every key in it is one the demo is asked to accept and whose
/// expansion the stock-config fixture names (`config_key_fixture_gate.py`).
/// These two change the zenoh-c session and nothing the demo runs, so filing
/// them there would claim a node capability that does not exist, and leaving
/// them in [`UNHONOURED_UPSTREAM_CONFIG_KEYS`] would tell an operator a key is
/// ignored that just decided whether their session has a provider.
///
/// What each changes: `transport_optimization/enabled` whether the session
/// owns a shared-memory provider (`z_obtain_shm_provider` answers DISABLED
/// without it), `pool_size` that provider's size. The implicit promotion the
/// first key ALSO turns on upstream is a session's, and its two remaining keys
/// are in [`SESSION_HONOURED_KEYS`].
///
/// R2963 — it is a PART of [`HONOURED_SURFACE_PARTS`], which is the whole point
/// of that list existing: R2957 gave it to the predicate and to nothing that
/// counts the surface.
///
/// R3075 -- and five more, the gossip plane's: `scouting/gossip/enabled` (whether the session
/// holds a gossip plane at all), `target` (which roles it sends topology to), `autoconnect`
/// (which roles it dials when gossip names them), `autoconnect_strategy` (the tie-break
/// per role), the three before it mode-dependent like their multicast twins, and `multihop`
/// (whether the graph floods the nodes it learns of past the next hop, a plain bool). The demo
/// takes the same policy from its command line, so these are no node capability, only the C
/// ABI session's: the same reason the two keys above are here.
///
/// Open-debt item 913 -- and `transport/multicast/join_interval`, how often each group the
/// zenoh-c session joins sends its JOIN. The demo's groups take their interval from its command
/// line, so it is the C ABI session's alone.
///
/// And `transport/multicast/compression/enabled`, whether each group the zenoh-c session joins
/// carries its datagrams as batches with the one-byte `BatchHeader`, lz4-compressed when that is
/// smaller. The demo's groups take no such switch, so it is the C ABI session's alone.
///
/// Open-debt item 926 -- and `transport/link/tx/keep_alive`, the keepalives a session sends in
/// one of its own leases. The demo and the router keep the cadence their capacity model was
/// calibrated on (the adopted lease in three), so it is the C ABI session's alone until that
/// model takes the count from the session.
///
/// Open-debt item 925 -- and `transport/unicast/accept_timeout` and `accept_pending`, how long
/// an inbound link gets to finish its handshake and how many get it at once. The demo's and the
/// router's loops keep upstream's defaults and do not read the keys yet, so they are the C ABI
/// session's alone.
///
/// And `region_name`, the label a node gives its region, which each of its sessions announces in
/// the `RegionName` extension of its Init (the offer of the session carries it). The demo takes
/// no such key, so it is the C ABI session's alone.
pub const C_ABI_SESSION_HONOURED_KEYS: &[&str] = &[
    "open/return_conditions/declares",
    "region_name",
    "scouting/gossip/autoconnect",
    "scouting/gossip/autoconnect_strategy",
    "scouting/gossip/enabled",
    "scouting/gossip/multihop",
    "scouting/gossip/target",
    "transport/link/tx/keep_alive",
    "transport/multicast/compression/enabled",
    "transport/multicast/join_interval",
    "transport/shared_memory/transport_optimization/enabled",
    "transport/shared_memory/transport_optimization/pool_size",
    "transport/unicast/accept_pending",
    "transport/unicast/accept_timeout",
];

/// The SEVENTH organ of [`honours_config_key`]: keys a SESSION applies itself, above the
/// engine's links, and which the wz node does not.
///
/// Upstream applies each of them in its session or its runtime and not in the transport it
/// configures: the per-key publication QoS when a publisher is declared and when a put or a
/// delete is made (`zenoh/src/api/builders/publisher.rs` @
/// `pub(crate) fn apply_qos_overwrites(self) -> Self {`), the shared-memory subsystem at the
/// end of the open (`zenoh/src/net/runtime/mod.rs` @
/// `zenoh_config::ShmInitMode::Init => zenoh_shm::init::init(),`), and the copy of a large
/// plain payload into the session's provider (`io/zenoh-transport/src/common/shm/interop.rs` @
/// `pub struct ShmOptimizationPolicy {`). In wz each is read once by this reader, compiled once
/// into the session's defaults by the open plan of the engine both the C ABI and the Rust API
/// preset open through, and applied by each session from that one value.
///
/// Its own list and not rows of [`C_ABI_SESSION_HONOURED_KEYS`], because whether a key here is
/// acted on is a fact of the SESSION's build and not of this reader's: the promotion needs a
/// provider the session holds, the subsystem a build with shared memory. So a session answers
/// for its own build (`wz_capi_core::open_plan::key_state`, which takes what the session
/// reaches), and [`honours_config_key`] says only that some session of wz applies the key.
pub const SESSION_HONOURED_KEYS: &[&str] = &[
    "qos/publication",
    "transport/shared_memory/mode",
    "transport/shared_memory/transport_optimization/message_size_threshold",
    "transport/shared_memory/transport_optimization/messages",
];

/// R2963 (open-debt item 843) — the flat lists whose members are HONOURED keys
/// of the UPSTREAM surface, and the one place that says so.
///
/// Two readers of "which keys does wz honour" used to keep a spelling each.
/// [`honours_config_key`] enumerated its organs one by one; every count of the
/// surface — the pin test, the zenohd census leg, `deepenable_audit.py`,
/// `upstream_carries_the_surface.py`, `upstream_reads_the_surface.py` and
/// `runtime_mutable_surface_gate.py` — wrote `HONOURED_CONFIG_KEYS` plus
/// [`UNHONOURED_UPSTREAM_CONFIG_KEYS`] out by hand. R2957 added an organ to the
/// first spelling and to none of the second: two keys stayed on the upstream
/// surface and left the surface, the denominator every script printed fell from
/// 113 to 111 and stayed green, and only a unit test that a hosted lane did not
/// reach said so. That is what two spellings of one set always produce, and it
/// is the failure `wz_accepts` was already repaired for in the same round.
///
/// So there is one spelling. [`honours_config_key`] asks this list,
/// [`honoured_surface`] and [`upstream_surface`] are built from it, and the
/// scripts read THIS constant's members by name and take the unhonoured half
/// from [`UNHONOURED_UPSTREAM_CONFIG_KEYS`] (`deepenable_audit.upstream_surface`).
/// A new honoured list is one row here, and the predicate, the count and every
/// consumer change together.
///
/// Lists of leaves BELOW an honoured key (`HONOURED_SUBTREE_LEAVES`), of
/// wz-only extensions ([`WZ_EXTENSION_HONOURED_KEYS`]) and of key SHAPES (the
/// mode tables, the sections, the honoured values) are not in it, because they
/// are not flat lists of upstream surface keys — a leaf below `metadata` is a
/// leaf a real zenohd never resolves, and counting it would inflate the
/// denominator without any fixture changing.
pub const HONOURED_SURFACE_PARTS: &[&[&str]] = &[
    HONOURED_CONFIG_KEYS,
    C_ABI_SESSION_HONOURED_KEYS,
    SESSION_HONOURED_KEYS,
];

/// Every key wz honours that the pinned upstream carries: the members of
/// [`HONOURED_SURFACE_PARTS`], in order.
pub fn honoured_surface() -> impl Iterator<Item = &'static str> + Clone {
    HONOURED_SURFACE_PARTS
        .iter()
        .flat_map(|part| part.iter().copied())
}

/// The UPSTREAM config surface: [`honoured_surface`], then the keys wz declares
/// it does not honour ([`UNHONOURED_UPSTREAM_CONFIG_KEYS`]).
///
/// The fraction "of what a real zenoh does from its file, wz does N of M" takes
/// M from here and nowhere else. It is NOT every key wz accepts: the
/// extensions ([`WZ_EXTENSION_CONFIG_KEYS`]) and the inert keys
/// ([`UPSTREAM_INERT_CONFIG_KEYS`]) are accepted and deliberately not counted,
/// each for the reason its own doc gives.
pub fn upstream_surface() -> impl Iterator<Item = &'static str> + Clone {
    honoured_surface().chain(UNHONOURED_UPSTREAM_CONFIG_KEYS.iter().copied())
}

/// How many keys [`upstream_surface`] has, as a LITERAL.
///
/// A literal, and read by the scripts as well as by the Rust test, so that a
/// surface which shrinks — or grows — without a decision is red in every
/// instrument at once instead of green in the ones that count it themselves.
/// `the_parts_of_the_upstream_surface_do_not_overlap` holds the Rust side and
/// `deepenable_audit.upstream_surface` the script side.
///
/// ⚠ Lowering it is only ever legitimate beside a measurement that says
/// upstream stopped carrying the key; `scripts/lib/upstream_carries_the_surface.py`
/// is that measurement, and it reds if this list and the pinned binary disagree
/// in EITHER direction.
///
/// R2230 (open-debt items 579 / 582) — 111 → 108. The three that left are
/// `routing/peer/mode`, `routing/peer/linkstate/transport_weights` and
/// `routing/router/peers_failover_brokering`, which the pin move to 1.10.0
/// turned into deprecated no-ops upstream; they are `WZ_EXTENSION_CONFIG_KEYS`
/// now. This pin is what made that a decision instead of a drift — it FAILED on
/// the edit, which is the whole reason it is a literal.
///
/// Then 108 → 115 in the same round, and the two moves are opposite findings
/// that happen to be about the same pin. SEVEN keys ARRIVED in 1.10.0 —
/// `gateway/south`, `region_name`, `stats/filters` and the four
/// `transport/shared_memory/transport_optimization/*` — and the census leg
/// against a running zenohd is what found them. Netting them against the three
/// that left would have reported "the surface moved by 4" and hidden both
/// events; they are recorded as what they are.
///
/// R2336 (open-debt item 15, atom `access-extauth-pubkey`) — 115 → 113.
/// `transport/auth/pubkey/key_size` and `known_keys_file` are
/// `UPSTREAM_INERT_CONFIG_KEYS`: the pinned upstream declares and SERIALISES
/// both — so `upstream_carries_the_surface.py` calls them carried, correctly —
/// and READS neither, each leaf occurring exactly once in 647 upstream `.rs`
/// files, on its own declaration line. Lowering this pin is legitimate here for
/// the reason the paragraph above demands: beside a measurement, and the
/// measurement is `scripts/lib/upstream_reads_the_surface.py`, which reds if a
/// surface key has no upstream reader OR an inert key has one.
///
/// R2963 — 113 → 113. R2957 moved `transport_optimization/enabled` and
/// `pool_size` into [`C_ABI_SESSION_HONOURED_KEYS`], which no count read, so the
/// surface every consumer measured was 111 while upstream still carried both.
/// The number did not move; the definition of what is counted did, and this
/// round put the counted set back.
pub const UPSTREAM_SURFACE_SIZE: usize = 113;

/// Whether wz accepts this leaf path at all, rather than refusing the document.
///
/// R2078 (open-debt item 501) — this used to accept anything BELOW a key it
/// knew, and that prefix rule was the last judge in exactly one place: a typo
/// under an UNHONOURED key, whose value wz never reads and therefore never
/// type-checks. `access_control: { enabled: { xyz: true } }` passed here and a
/// real zenohd refuses to start on it, so a typo the operator's OLD node caught
/// ran silently under wz — the precise inverse of a drop-in.
///
/// The rule is now EXACT, with [`DEEPENABLE_UPSTREAM_KEYS`] as the measured
/// exception. `wz_reads_a_stock_zenohd_config`'s boundary leg holds both
/// directions against a real zenohd.
///
/// R2230 (open-debt items 579 / 582) — RENAMED from `upstream_knows`, and the
/// rename is the change. [`WZ_EXTENSION_CONFIG_KEYS`] joined the chain, so the
/// old name asserted something the body had stopped doing: three of the paths
/// it now accepts are ones upstream parses and discards. This round exists
/// because a surface whose NAME is wrong makes the number it yields
/// unreadable, and a predicate is not exempt from that.
///
/// Whether a document naming `path` LANDS somewhere in wz, rather than coming
/// back in [`ZenohConfigIngest::ignored`].
///
/// R2646 lifted this out of the `ignored` partition inside
/// [`ZenohNodeConfig::from_json5`] so it has two callers rather than one. The
/// second is [`crate::config::WzConfig::remove_by_key`], the DELETE half of the
/// admin write gate, which has no document to partition — a delete carries no
/// value — and so must ask the question directly. Two spellings of "does wz
/// honour this key" is precisely how the set half and the delete half of one
/// gate start refusing different keys.
///
/// ⚠ NOT the same predicate as `wz_accepts`, which is deliberately WIDER: it
/// answers "would wz start on a document containing this", and says yes to keys
/// wz parses and discards. This one answers "does writing this change
/// anything".
pub fn honours_config_key(path: &str) -> bool {
    // R2963 — the flat lists of honoured surface keys are ONE list
    // ([`HONOURED_SURFACE_PARTS`]): the node's keys, and the keys a C ABI's
    // SESSION reads at open (R2957), which the node does not — writing one
    // changes what that session does. The surface every denominator counts is
    // built from the same list, so an organ added here cannot leave the count.
    HONOURED_SURFACE_PARTS
        .iter()
        .any(|part| part.contains(&path))
        || HONOURED_SUBTREE_LEAVES.contains(&path)
        // R2230 (items 579 / 582) — an extension key wz HONOURS is applied, so
        // reporting it ignored would tell the operator the opposite of what
        // just happened. The extension keys wz does NOT honour are absent from
        // this list and so still reported, which is the treatment they had as
        // unhonoured surface keys and the only signal an operator gets that
        // upstream retired them.
        || WZ_EXTENSION_HONOURED_KEYS.contains(&path)
        // R2075 — a mode table's own leaves (`listen/endpoints/router`) are
        // wz's to honour, so reporting them as unhonoured would contradict the
        // resolution that just happened.
        || inside_a_mode_table(path)
        // R2788 — the leaves inside a SECTION that a plugin of wz reads.
        || (HONOURED_SECTIONS.iter().any(|section| path.starts_with(section))
            && plugins_leaf_disposition(path) == ConfigKeyDisposition::Honoured)
        // §5.23 `adminspace-core` — the leaves inside a VALUE wz carries whole.
        || inside_a_honoured_value(path)
}

/// §5.23 `adminspace-core` — the honoured keys whose content is a free-form
/// VALUE that wz carries whole, so every leaf a document writes below one is a
/// leaf wz acts on.
///
/// The fifth way a denominator-shifting key's leaves are claimed, and not one
/// of the other four. A mode table and named subtree fields claim leaves that
/// have MEANING to wz; a section splits its leaves between a plugin that reads
/// them and a report. Here nothing reads inside the value at all — upstream
/// does not either — and the value as a whole is what is served, so no leaf
/// below it can be one "wz does not honour". Reporting `metadata/name` as
/// ignored while the adminspace serves it back would be the item-215 defect in
/// a new place.
const HONOURED_VALUES: &[&str] = &["metadata"];

/// Whether `path` is one of [`HONOURED_VALUES`] or lies strictly below one.
fn inside_a_honoured_value(path: &str) -> bool {
    HONOURED_VALUES.iter().any(|key| {
        path == *key
            || (path.len() > key.len()
                && path.starts_with(key)
                && path.as_bytes()[key.len()] == b'/')
    })
}

/// R2797 — what this build can SAY about one upstream
/// config key. The answer [`honours_config_key`]'s `bool` cannot carry.
///
/// A `bool` merges two facts that a consumer CLASSIFYING an upstream document
/// has to keep apart, because `false` is returned for both of:
///
/// * a key this build has looked at and deliberately does not act on — writing
///   it is a supported deployment whose author will not be surprised;
/// * a key nobody here has ever classified — a misspelling, or surface upstream
///   grew after this build was cut. Writing that one is a document whose author
///   believes something this build never promised.
///
/// `plugins_leaf_disposition` already draws exactly this line one level down
/// and for the same reason it gives there: *a prefix would swallow a typo*. The
/// public surface just could not express it, so every caller outside this
/// module had to merge the two back together — which is the loss the consumer
/// refused to take on their own side and then found here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigKeyDisposition {
    /// Writing this key changes what this build does.
    Honoured,
    /// This build reads a document containing this key and applies nothing from
    /// it — and says so ON PURPOSE. Either [`UNHONOURED_UPSTREAM_CONFIG_KEYS`]
    /// names it, or it is one of the plugin leaves
    /// `plugins_leaf_disposition` declares.
    DeclaredUnhonoured,
    /// Neither list claims this key and no rule reaches it. This build has NO
    /// STATEMENT about it — which is not the same as a statement that it is
    /// ignored, and the difference is the one this enum exists for.
    Unknown,
    /// wz honours this key in a build with the capability its reader is compiled under
    /// ([`CAPABILITY_HONOURED_KEYS`]), and THIS build was made without it: a document that
    /// states an instruction here is refused by the key's name, and one that states upstream's
    /// default is read and nothing applied.
    NotInBuild,
}

/// R2797 — [`honours_config_key`] widened from a
/// `bool` to the three words [`ConfigKeyDisposition`] names.
///
/// This is the SAME predicate, not a second one: the honoured arm is
/// `honours_config_key` itself, so a sixth organ added to that chain is
/// answered here the day it lands rather than the day somebody remembers this
/// function. Two spellings of "does wz honour this key" is precisely the drift
/// `honours_config_key`'s own doc was written to stop, and a three-valued
/// version that re-derived the honoured half would be exactly that.
///
/// Order matters and is honoured-first. That is only unambiguous because the
/// honoured lists and [`UNHONOURED_UPSTREAM_CONFIG_KEYS`] are DISJOINT;
/// `a_key_is_never_both_honoured_and_declared_unhonoured` holds the invariant
/// this order silently depends on.
///
/// One arm stands before it, and it is not a second spelling of that predicate: the paths of the
/// document's [`EXT_MEMBER`] that the open reads ([`ext_member_path_is_read`]). That member is wz's
/// own document, resolved whole at the open, and no list of zenoh's keys holds it. It stays out of
/// [`honours_config_key`] because that predicate is also the vocabulary of the admin config write,
/// and a running node does not take a change of its policies there.
pub fn config_key_disposition(path: &str) -> ConfigKeyDisposition {
    if ext_member_path_is_read(path) {
        return ConfigKeyDisposition::Honoured;
    }
    // Reached by a build without the capability that reads them, which refuses them by name.
    if names_key_ids(path) {
        return ConfigKeyDisposition::NotInBuild;
    }
    if honours_config_key(path) {
        // What wz honours, answered for the build asked: a capability's key is honoured only by a
        // build that has the capability.
        return if config_key_in_build(path) {
            ConfigKeyDisposition::Honoured
        } else {
            ConfigKeyDisposition::NotInBuild
        };
    }
    if UNHONOURED_UPSTREAM_CONFIG_KEYS.contains(&path) {
        return ConfigKeyDisposition::DeclaredUnhonoured;
    }
    // A section's leaves are its owner's to classify, and `Unknown` below a
    // section wz DOES read would report a deliberate decision as an absence of
    // one — in the one subtree the consumer asks about most.
    if HONOURED_SECTIONS
        .iter()
        .any(|section| path.starts_with(section))
    {
        return plugins_leaf_disposition(path);
    }
    ConfigKeyDisposition::Unknown
}

/// R2788 — the honoured keys whose deeper leaves are claimed by a reader of
/// their OWN: a SECTION, whose members are documents only their owner can read.
///
/// The fourth way a denominator-shifting key's leaves are claimed, beside a
/// mode table, named subtree fields ([`HONOURED_SUBTREE_LEAVES`]) and opacity —
/// and it is not one of those three, because it splits: some leaves below
/// `plugins` are ones a plugin of wz acts on and the rest are reported, and
/// which is which is `plugins_leaf_disposition`'s answer, not a fixed list.
const HONOURED_SECTIONS: &[&str] = &["plugins"];

/// R2788 — what a leaf INSIDE the `plugins` section is to wz.
///
/// The surface has one leaf there (`plugins`), and an operator's document has
/// as many as it writes; this is what keeps the `ignored` report exact under
/// that one honoured key, the job [`HONOURED_SUBTREE_LEAVES`] does for
/// `connect/retry`. Exact rather than a prefix rule, for the reason that list
/// gives: a prefix would swallow a typo, and a real zenohd starts on a document
/// whose plugin fields are misspelled, so reporting them is the only signal the
/// operator gets.
///
/// wz runs ONE plugin from this section, the storage manager (the plugin name
/// is `wz_storage::storage_plugin_config`'s `STORAGE_MANAGER_PLUGIN`,
/// spelled here because this reader does not depend on that feature). Of its
/// document wz acts on:
///
/// * each volume's `backend`, its library `__path__`, and every other field,
///   which is a parameter of the backend (a backend refuses one it does not
///   read, by name, when the volume is built);
/// * each storage's `key_expr`, `complete`, `strip_prefix`, `volume` (a string
///   or an object whose members are the storage's volume parameters) and
///   `garbage_collection`'s `period` and `lifespan`.
///
/// It does NOT act on the plugin's `__required__` (wz logs a failed start and
/// does not abort), `backend_search_dirs` (wz loads no backend by search), its
/// `__path__`/`__plugin__`/`__config__` (the storage manager is compiled in, and
/// an included file is not resolved), a volume's `__required__`, a storage's
/// `replication` (wz's replication is its own track) or any other storage
/// field (upstream ignores those too) — all reported. Every leaf of any OTHER
/// plugin is reported: wz does not run it.
/// R2797 — WIDENED from `plugins_leaf_is_honoured` to three words,
/// and the widening is the change. The `false` this used to return covered both
/// halves of the paragraph above — the leaves wz deliberately does not act on
/// AND a leaf nobody named — so the caller could not tell an operator who wrote
/// `replication` (a real upstream field, deliberately not wz's) from one who
/// wrote `strip_prefx`. Both halves were already DERIVED here; only the return
/// type merged them, and it merged them in the one subtree a consumer
/// classifying a document asks about most.
///
/// The `DeclaredUnhonoured` population is upstream's, read at the pinned
/// revision rather than asserted: `PluginConfig` / `VolumeConfig` /
/// `StorageConfig` each read their document BY NAME and keep what is left in a
/// `rest` map nothing consults, so a field upstream does not name is not
/// surface at all — it is a typo, and `Unknown` is the only honest answer for
/// it.
///
/// `plugins/zenoh-backend-traits/src/config.rs` @ `!["__required__", "backend_search_dirs", "volumes", "storages"]`
/// `plugins/zenoh-backend-traits/src/config.rs` @ `let key_expr = match config.get("key_expr").and_then(|x| x.as_str()) {`
fn plugins_leaf_disposition(path: &str) -> ConfigKeyDisposition {
    use ConfigKeyDisposition::{DeclaredUnhonoured, Honoured, Unknown};

    let Some(rest) = path.strip_prefix("plugins") else {
        return Unknown;
    };
    // The section itself, written empty.
    if rest.is_empty() {
        return Honoured;
    }
    let Some(inside) = rest.strip_prefix('/') else {
        return Unknown;
    };
    if inside.is_empty() {
        return Unknown;
    }
    let steps: Vec<&str> = inside.split('/').collect();
    match steps.as_slice() {
        // The storage manager's document, written empty.
        ["storage_manager"] => Honoured,
        ["storage_manager", "volumes"] | ["storage_manager", "storages"] => Honoured,
        // Upstream's `PluginConfig`: the two fields it names beside `volumes` /
        // `storages`, and the three the plugin LOADER reads. wz acts on none of
        // them and has said why for each.
        //
        // A PREFIX rule, unlike the honoured arms below, and the asymmetry is
        // the point: swallowing a typo is only a lie when the answer is
        // `Honoured`, because that is the answer an operator acts on. Under a
        // field wz has declared it does not read, "wz does not act on this" is
        // true of the misspellings too.
        ["storage_manager", field, ..]
            if matches!(
                *field,
                "__required__" | "backend_search_dirs" | "__path__" | "__plugin__" | "__config__"
            ) =>
        {
            DeclaredUnhonoured
        }
        ["storage_manager", "volumes", _volume, rest @ ..] => match rest {
            // Upstream's `VolumeConfig::required`.
            ["__required__", ..] => DeclaredUnhonoured,
            _ => Honoured,
        },
        ["storage_manager", "storages", _storage] => Honoured,
        ["storage_manager", "storages", _storage, field, rest @ ..] => match *field {
            "key_expr" | "complete" | "strip_prefix" => {
                if rest.is_empty() {
                    Honoured
                } else {
                    Unknown
                }
            }
            "volume" => Honoured,
            "garbage_collection" => match rest {
                [] | ["period"] | ["lifespan"] => Honoured,
                _ => Unknown,
            },
            // wz's replication is its own track. Upstream's `ReplicaConfig`
            // and everything under it, by the prefix argument above, so an
            // operator who wrote one hears "not this build" rather than "never
            // heard of it".
            "replication" => DeclaredUnhonoured,
            _ => Unknown,
        },
        // Anything else under the storage manager. Upstream reads its document
        // BY NAME and leaves the remainder in a `rest` map nothing consults, so
        // a field it does not name is not surface — it is a misspelling, and
        // this build has no statement about it.
        ["storage_manager", ..] => Unknown,
        // Every leaf of every OTHER plugin. wz runs exactly one plugin from
        // this section, so this statement is exact WITHOUT reading the leaf —
        // which is why it is a declaration and not an absence of one.
        _ => DeclaredUnhonoured,
    }
}

/// R2658 — WIDENED TO `pub(crate)`, because it is the root of the config-key
/// vocabulary the adminspace config-write decoder had none of.
/// `crate::config::accepts_config_key` wraps it with the member-key shape and
/// hands the result to `wz-session-core`'s `parse_admin_config_write`, which
/// takes that vocabulary as a parameter.
///
/// ⚠ It is the RIGHT root precisely because it is wider than
/// [`honours_config_key`]: a key upstream carries and wz discards (`plugins`)
/// must decode as a config write so the runtime can answer `NotHonoured` for it
/// by name, rather than the decoder answering "never heard of it" a crate
/// earlier and collapsing the distinction R2644 built.
///
/// R2957 — and "wider" is now true BY CONSTRUCTION: the first arm is
/// [`honours_config_key`] itself, so every organ that predicate grows is one
/// this accepts the day it lands. The enumeration below it used to be the only
/// arm, repeating that predicate's lists one by one; the sixth organ
/// ([`C_ABI_SESSION_HONOURED_KEYS`]) was honoured and REFUSED at once — a C
/// program setting `transport_optimization/pool_size` could not open a session
/// — which is the drift two spellings of one set always produce.
pub(crate) fn wz_accepts(path: &str) -> bool {
    if honours_config_key(path) {
        return true;
    }
    let under = |known: &&str| {
        path.len() > known.len() && path.starts_with(*known) && path.as_bytes()[known.len()] == b'/'
    };
    upstream_surface()
        .chain(WZ_EXTENSION_CONFIG_KEYS.iter().copied())
        // R2336 (open-debt item 15) — an INERT key left the surface because
        // upstream reads it nowhere, NOT because wz stopped taking it. Dropping
        // it from this chain would make wz refuse a file a real zenohd starts
        // on, which is the same trade R2230 refused for the extension list.
        .chain(UPSTREAM_INERT_CONFIG_KEYS.iter().copied())
        .any(|known| path == known)
        || HONOURED_SUBTREE_LEAVES.contains(&path)
        || DEEPENABLE_UPSTREAM_KEYS.iter().any(under)
}

/// Whether the leaf `value` at `path` is an empty object at a section of the keys [`wz_accepts`]
/// takes, `path` not being such a key itself. Upstream reads every section into a struct whose
/// fields default, so `transport_optimization: {}` is the section with nothing changed; an empty
/// object at a path that is no section is a key stock zenoh does not know, and is judged as one.
fn states_nothing_as_an_empty_section(path: &str, value: &Json5Value) -> bool {
    if !matches!(value, Json5Value::Object(members) if members.is_empty()) || wz_accepts(path) {
        return false;
    }
    let prefix = format!("{path}/");
    upstream_surface()
        .chain(WZ_EXTENSION_CONFIG_KEYS.iter().copied())
        .chain(UPSTREAM_INERT_CONFIG_KEYS.iter().copied())
        .chain(HONOURED_SUBTREE_LEAVES.iter().copied())
        .chain(DEEPENABLE_UPSTREAM_KEYS.iter().copied())
        .any(|known| known.starts_with(&prefix))
}

/// The result of reading a stock zenoh config: what wz took from it, and —
/// just as load-bearing — what it did not.
///
/// The ignored list is not diagnostics padding. A config reader that applies
/// the keys it knows and says nothing about the rest lets an operator run a
/// node believing `transport/link/tls/root_ca_certificate` took effect. Every
/// leaf the document carried that wz does not honour is named here, so the
/// caller can print it, and so a census can compare the partition against the
/// upstream surface.
/// R311y849 dropped `Eq` here for the reason it dropped it from
/// [`ZenohNodeConfig`], which this wraps: the float in `connect/retry` reaches
/// this type through that field, so the bound could not survive on the wrapper
/// once it had left the wrapped.
#[derive(Debug, Clone, PartialEq)]
pub struct ZenohConfigIngest {
    /// The subset wz models, with an absent or `null` key left at its zenoh
    /// default.
    pub config: ZenohNodeConfig,
    /// The [`HONOURED_CONFIG_KEYS`] the document actually NAMED, in table
    /// order.
    ///
    /// Distinct from reading [`ZenohConfigIngest::config`], and the
    /// distinction is load-bearing for any caller that turns a config into
    /// instructions: `qos` resolves to `true` for a document that never
    /// mentioned it, so a caller acting on the merged value alone would carry
    /// a decision the operator never made. A key present but `null` is NOT
    /// named — that is zenoh's own spelling of "left unset".
    pub named: Vec<&'static str>,
    /// Leaf paths the document carried that wz does not honour, sorted.
    pub ignored: Vec<String>,
    /// R2081 (open-debt item 500) — honoured keys the document states as a
    /// `{ router, peer, client }` table that names no row for THIS node's mode.
    ///
    /// The third answer, and it is neither of the other two: not [`named`], which
    /// would claim an instruction this node never got; not [`ignored`], which
    /// would say wz cannot read the key when it reads it fine and correctly did
    /// nothing. A caller that reports only the first two tells an operator
    /// nothing about a file that speaks entirely to other nodes — the outcome
    /// [`ZenohNodeConfig::from_json5`]'s own comment calls the one this partition
    /// exists to make impossible.
    ///
    /// [`named`]: ZenohConfigIngest::named
    /// [`ignored`]: ZenohConfigIngest::ignored
    pub stated_for_other_modes: Vec<&'static str>,
    /// The admin space's permissions as the document states them, whatever it
    /// says about `adminspace/enabled`; a permission it leaves unstated takes
    /// zenoh's `PermissionsConf` default (read on, write off).
    ///
    /// Under [`ConfigReading::Library`], `enabled: false` leaves
    /// [`ZenohNodeConfig::adminspace`] empty and so no permissions to keep.
    /// [`ConfigReading::Daemon`] turns the admin space on over the file
    /// (`zenohd/src/main.rs` @ `config.adminspace.set_enabled(true).unwrap();`)
    /// and serves it under these, which is why they are kept apart from
    /// `enabled`.
    pub adminspace_permissions: AdminspaceConfig,
    /// The reading this ingest was made under.
    pub reading: ConfigReading,
    /// The named keys whose stated value a [`DaemonWrite::OverTheFile`] row of
    /// [`DAEMON_OVERRIDES`] replaced, in table order: what the file said and
    /// the node does not do. Always empty under [`ConfigReading::Library`].
    pub daemon_overrode: Vec<&'static str>,
}

impl ZenohConfigIngest {
    /// R3064 -- the `timestamping.enabled` map this document means, for building a node's clock
    /// ([`crate::node_clock::NodeHlc::for_node_by`]).
    ///
    /// A document that NAMES the key states ONE role's entry, the one this node plays, so that
    /// entry is replaced and the other two stay at zenoh's shipped values
    /// ([`TimestampingEnabled::with_role`]); a document that does not name it leaves all three at
    /// the shipped values, and it is [`named`] that tells the two apart, because
    /// [`ZenohNodeConfig::timestamping`] reads `false` for a document that never mentioned the key
    /// and a router's own default is `true`. Reading the field alone would switch a router's clock
    /// off for a config that said nothing.
    ///
    /// [`TimestampingEnabled`]: crate::node_clock::TimestampingEnabled
    /// [`TimestampingEnabled::with_role`]: crate::node_clock::TimestampingEnabled::with_role
    /// [`named`]: ZenohConfigIngest::named
    pub fn timestamping_enabled(&self) -> crate::node_clock::TimestampingEnabled {
        let shipped = crate::node_clock::TimestampingEnabled::default();
        if self.named.contains(&"timestamping/enabled") {
            shipped.with_role(self.config.mode, self.config.timestamping)
        } else {
            shipped
        }
    }

    /// The FOURTH answer: what this document's silence about `mode` means.
    ///
    /// R2109 (open-debt item 514). `Some` exactly when the document named no
    /// `mode` — which is not a key the other three partitions can carry, because
    /// they all enumerate keys the file WROTE. A silence has no leaf to sit
    /// beside, and until this round that made it unreportable: the expansion
    /// records a `mode` verdict only when [`named`] carries the key, so the one
    /// document whose role nobody stated is the one the report said nothing
    /// about.
    ///
    /// [`read_as`] is read off [`config`] rather than from the reading's
    /// constant, so the sentence states what THIS ingest produced: an unnamed
    /// `mode` leaves the field at the value the reading started from
    /// ([`LIBRARY_DEFAULT_MODE`], or [`DAEMON_DEFAULT_MODE`] under
    /// [`ConfigReading::Daemon`]).
    ///
    /// [`named`]: ZenohConfigIngest::named
    /// [`config`]: ZenohConfigIngest::config
    /// [`read_as`]: UnstatedMode::read_as
    pub fn mode_left_unstated(&self) -> Option<UnstatedMode> {
        (!self.named.contains(&"mode")).then_some(UnstatedMode {
            read_as: self.config.mode,
            reading: self.reading,
            a_library_reads: LIBRARY_DEFAULT_MODE,
            a_daemon_reads: DAEMON_DEFAULT_MODE,
        })
    }
}

/// Why a stock zenoh config could not be read.
///
/// A key ZENOH knows and wz does not honour is never one of these — it is
/// reported through [`ZenohConfigIngest::ignored`], because a real deployment's
/// config is full of them and refusing those would make the reader useless. A
/// key NEITHER implementation knows IS one, and that split was settled by
/// measurement rather than taste (R311y842): a real zenohd refuses an unknown
/// field outright (`unknown field 'x', expected one of ...`, serde
/// `deny_unknown_fields`), so a wz that accepted it would let a TYPO through
/// on exactly the migration where the operator's old node would have caught
/// it — silently running a node whose mistyped setting never applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigIngestError {
    /// The document is not JSON5.
    Syntax(wz_session_core::json5::Json5Error),
    /// The top level is not an object.
    NotAnObject,
    /// A honoured key carried the wrong JSON type.
    WrongType {
        /// The key path.
        path: &'static str,
        /// What that key has to be.
        expected: &'static str,
    },
    /// `mode` named something that is not a zenoh node role.
    UnknownMode {
        /// The value as given.
        value: String,
    },
    /// A honoured numeric key carried a value outside its type.
    OutOfRange {
        /// The key path.
        path: &'static str,
        /// The value as given.
        value: String,
    },
    /// §5.23 `adminspace-core` — a value wz carries whole holds a number
    /// literal upstream's config parser (`json5` 0.4.1) cannot read, so a zenoh
    /// node would not start on this document either.
    ///
    /// Its own variant rather than [`OutOfRange`](Self::OutOfRange) because
    /// the key has no numeric type of its own: what is out of range is one
    /// literal somewhere inside a free-form value, and the operator needs that
    /// literal named.
    UnreadableNumber {
        /// The key path.
        path: &'static str,
        /// Which literal, and why upstream cannot read it.
        reason: wz_session_core::json5::UpstreamNumberError,
    },
    /// A key stock zenoh does not know either — a typo, or a config for
    /// something that is not zenoh. Refused because zenoh refuses it.
    UnknownKey {
        /// The key path as the document spelled it.
        path: String,
    },
    /// R2633 — a zid-valued field carried text no conforming node reads as a
    /// zid: uppercase hex, a leading `0`, non-hex, or more than 16 bytes.
    ///
    /// Its own variant rather than [`WrongType`](Self::WrongType) because the
    /// JSON type is right — it IS a string — and the operator needs to be told
    /// which spelling was refused, exactly as zenohd tells them ("Invalid id:
    /// ABC - uppercase hexadecimal is not accepted, use lowercase").
    MalformedZid {
        /// The key path.
        path: &'static str,
        /// The text as given.
        value: String,
    },
    /// A key whose reader is a capability this build was made without
    /// ([`CAPABILITY_HONOURED_KEYS`]) states an instruction: anything but upstream's default,
    /// which states none. A build that cannot apply the key does not run as if it had not been
    /// stated; a build with the capability reads it.
    NotInBuild {
        /// The key path.
        path: &'static str,
        /// The feature of this crate the key's reader is compiled under, or the features
        /// either of which compiles it.
        capability: &'static str,
    },
    /// The `zext` member, wz's own statements about the node, is refused: a policy, a value, a
    /// profile or a limit the build does not have, a value the build's domain leaves out, a limit
    /// only the build decides, a member of `zext` this build does not read, a member stated twice,
    /// a shape that is not the one it reads ([`crate::policy_document::Reason`]). One refusal
    /// refuses the document, so a node is never opened on part of what the member states.
    PoliciesRefused {
        /// Each refusal held, in the order found, as a sentence naming the policy, the value,
        /// the layer and the reason.
        refusals: Vec<String>,
        /// How many more were found past those held.
        unreported: usize,
    },
    /// `connect/endpoints` lists more endpoints than the node's runtime limits admit
    /// (`MAX_STATIC_CONNECT`, as `zext/limits` states it; no bound on the heap unless a layer
    /// states one). A node told to hold more peers than it was bounded to does not open on a part
    /// of the list ([`admit_connect_list`]).
    ConnectPastLimit {
        /// How many endpoints the list holds, each endpoint of a group counted.
        endpoints: usize,
        /// The most the node's runtime limits admit.
        limit: Quota,
    },
}

impl core::fmt::Display for ConfigIngestError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            ConfigIngestError::Syntax(e) => write!(f, "not a JSON5 document: {e}"),
            ConfigIngestError::NotAnObject => write!(f, "the top level is not an object"),
            ConfigIngestError::WrongType { path, expected } => {
                write!(f, "{path} must be {expected}")
            }
            ConfigIngestError::UnknownMode { value } => {
                write!(f, "mode {value:?} is not one of router, peer, client")
            }
            ConfigIngestError::OutOfRange { path, value } => {
                write!(f, "{path} value {value} is out of range")
            }
            ConfigIngestError::UnreadableNumber { path, reason } => {
                write!(f, "{path}: {reason}; stock zenoh refuses it too")
            }
            ConfigIngestError::UnknownKey { path } => {
                write!(f, "unknown config key {path:?}; stock zenoh refuses it too")
            }
            ConfigIngestError::MalformedZid { path, value } => {
                write!(
                    f,
                    "{path} carries {value:?}, which is not a zid: lowercase \
                     hex, no leading zero, at most 16 bytes"
                )
            }
            ConfigIngestError::NotInBuild { path, capability } => {
                write!(
                    f,
                    "{path} states an instruction this build cannot carry out: its reader \
                     is the `{capability}` capability, which the build was made without"
                )
            }
            ConfigIngestError::PoliciesRefused {
                refusals,
                unreported,
            } => {
                write!(f, "the `{EXT_MEMBER}` member is refused: ")?;
                for (index, refusal) in refusals.iter().enumerate() {
                    if index > 0 {
                        f.write_str("; ")?;
                    }
                    f.write_str(refusal)?;
                }
                match *unreported {
                    0 => Ok(()),
                    more => write!(f, "; and {more} more"),
                }
            }
            ConfigIngestError::ConnectPastLimit { endpoints, limit } => write!(
                f,
                "connect/endpoints lists {endpoints} endpoints, more than the node's \
                 MAX_STATIC_CONNECT ({limit}) admits"
            ),
        }
    }
}

impl core::error::Error for ConfigIngestError {}

/// `Ok` when a connect list of `endpoints` endpoints is inside `MAX_STATIC_CONNECT` as the
/// node's runtime limits `limits` state it, or the refusal that names the list. Every open of
/// the node asks it of the list it dials, whether the list came from the document or from the
/// caller.
pub fn admit_connect_list(
    endpoints: usize,
    limits: &RuntimeLimits,
) -> Result<(), ConfigIngestError> {
    if limits.max_static_connect_held().admits(endpoints) {
        Ok(())
    } else {
        Err(ConfigIngestError::ConnectPastLimit {
            endpoints,
            limit: limits.max_static_connect(),
        })
    }
}

/// Whether `path` is a part of the document's [`EXT_MEMBER`] that the open reads: the member
/// itself, `zext/version`, `zext/transport`, `zext/profile`, `zext/policies`, `zext/policies/<id>`
/// where `<id>` names a policy of the build, `zext/limits`, `zext/limits/<id>` where `<id>` names a
/// limit a stage after the build may decide, of a session or of a runtime, whose machines read it
/// from the snapshot, `zext/owned-address`, and, in a build with the `shared-key-ids` capability,
/// `zext/key-ids` and its two lists. Any other path below the member, a limit only the build
/// decides and a limit whose machines still read the build's value among them, is one the open
/// refuses by name ([`ConfigIngestError::PoliciesRefused`]), and is no key wz honours.
pub fn ext_member_path_is_read(path: &str) -> bool {
    if names_key_ids(path) {
        return cfg!(feature = "shared-key-ids");
    }
    let Some(below) = path.strip_prefix(EXT_MEMBER) else {
        return false;
    };
    if below.is_empty() {
        return true;
    }
    let Some(below) = below.strip_prefix('/') else {
        return false;
    };
    match below.split_once('/') {
        None => matches!(
            below,
            "version" | "transport" | "profile" | "policies" | "limits" | "owned-address"
        ),
        Some(("policies", policy)) => crate::policy::POLICIES
            .iter()
            .any(|entry| entry.id() == policy),
        Some(("limits", limit)) => {
            SESSION_LIMITS
                .iter()
                .any(|entry| entry.id() == limit && entry.read_from_snapshot())
                || RUNTIME_LIMITS
                    .iter()
                    .any(|entry| entry.id() == limit && entry.read_from_snapshot())
        }
        Some(_) => false,
    }
}

/// Whether `path` is `zext/key-ids` or one of its two lists: the paths the `shared-key-ids`
/// capability reads, and a build without it refuses by name. An entry of a list is a value of the
/// list and no path of its own.
fn names_key_ids(path: &str) -> bool {
    const KEY_IDS: &str = wz_session_core::ext_member!("key-ids");
    const DICTIONARY: &str = wz_session_core::ext_member!("key-ids/dictionary");
    const LINKS: &str = wz_session_core::ext_member!("key-ids/links");
    matches!(path, KEY_IDS | DICTIONARY | LINKS)
}

/// The top-level [`EXT_MEMBER`] members of a document, taken out of `members` and gathered, in
/// their order, as the members of a document of their own, which is what [`policies_of`] resolves.
///
/// Taken by the member's key and not by the leaf path: a top-level key spelled `"zext/policies"`
/// is no member, stays in the document and is judged there as the key zenoh does not have. A
/// `null` is zenoh's spelling of a member left unset ([`honoured`]), so a `zext: null` states
/// nothing; every other value is kept, a second member included, for the resolution to judge. A
/// member under [`RETIRED_MEMBER`] is taken too, whatever it holds, for the resolution to refuse
/// by the name of the member that is read rather than for the boundary to report as a key zenoh
/// does not have.
fn take_ext_member(members: &mut Vec<(String, Json5Value)>) -> Json5Value {
    let (member, zenoh): (Vec<_>, Vec<_>) = core::mem::take(members)
        .into_iter()
        .partition(|(key, _)| key == EXT_MEMBER || key == RETIRED_MEMBER);
    *members = zenoh;
    Json5Value::Object(
        member
            .into_iter()
            .filter(|(key, value)| key != EXT_MEMBER || !matches!(value, Json5Value::Null))
            .collect(),
    )
}

/// The node's policies before a document's `zext` member is read: the build defaults, every value
/// from the build. The one read of the build in this reader: what a document with no such member
/// leaves (the `Default` of [`ZenohNodeConfig`]) and what a member is resolved over
/// ([`policies_of`]).
fn build_policies() -> crate::policy_document::Resolved {
    crate::policy_document::Resolved::unchanged(crate::policy::SessionPolicy::defaults())
}

/// The snapshot the `zext` member of a document resolves to over the build defaults, the profile it
/// names and then its own policies and limits ([`crate::policy_document::resolve_document`]), or
/// every refusal found, as the sentences [`ConfigIngestError::PoliciesRefused`] carries. The node
/// holds the limits of a runtime as well as a session's
/// ([`Base::node`](crate::policy_document::Base::node)), so a runtime's limit the member states
/// is selected into its snapshot.
fn policies_of(
    ext_member: &Json5Value,
) -> Result<crate::policy_document::Resolved, ConfigIngestError> {
    let base = crate::policy_document::Base::node(build_policies().policy);
    crate::policy_document::resolve_document(base, ext_member).map_err(member_refused)
}

/// The key ids the `zext` member of a document states (`zext/key-ids`), read by the reader that
/// resolves its policies ([`policies_of`]), which refuses the member first when it refuses any of
/// it; nothing when the member states none.
#[cfg(feature = "shared-key-ids")]
fn key_ids_of(
    ext_member: &Json5Value,
) -> Result<wz_session_core::shared_key_ids::KeyIdsAtOpen, ConfigIngestError> {
    crate::policy_document::statements_from_json5(ext_member)
        .map(|read| read.key_ids)
        .map_err(member_refused)
}

/// The node's own address the `zext` member of a document states (`zext/owned-address`), read by
/// the reader that resolves its policies ([`policies_of`]), which refuses the member first when
/// it refuses any of it; `None` when the member states none.
fn owned_address_of(ext_member: &Json5Value) -> Result<Option<[u8; 4]>, ConfigIngestError> {
    crate::policy_document::statements_from_json5(ext_member)
        .map(|read| read.owned_address)
        .map_err(member_refused)
}

/// Every refusal of the `zext` member, as the sentences [`ConfigIngestError::PoliciesRefused`]
/// carries.
fn member_refused(refusals: crate::policy_document::Refusals<'_>) -> ConfigIngestError {
    ConfigIngestError::PoliciesRefused {
        refusals: refusals.iter().map(ToString::to_string).collect(),
        unreported: refusals.unreported(),
    }
}

/// A honoured key's value, with zenoh's "null means default" already applied.
fn honoured<'a>(doc: &'a Json5Value, path: &str) -> Option<&'a Json5Value> {
    match doc.get(path) {
        // zenoh's own resolved config writes `null` for every key left unset,
        // so a null is the ABSENCE of an instruction rather than one.
        Some(Json5Value::Null) | None => None,
        other => other,
    }
}

/// A key whose reader this build was made without ([`CAPABILITY_HONOURED_KEYS`]), read the one way
/// the build can: `states_nothing` says whether the value is upstream's default, which a real
/// zenohd's resolved configuration carries for every such key and which asks for nothing, and any
/// other value is refused by the key's name ([`ConfigIngestError::NotInBuild`]). An absent or
/// `null` key states nothing either.
// Compiled exactly when one of its callers is: a build missing any capability whose key it reads
// in the default's spelling, or a zero-copy build, which pools no per-link read storage.
#[cfg(any(
    not(all(
        feature = "access-acl",
        feature = "access-downsampling",
        feature = "access-quota",
        feature = "access-qos-overwrite",
        feature = "transport-link-tls",
        feature = "routing-router-hat",
        feature = "keyexpr-includes",
        feature = "transport-stats",
        feature = "plugin-dynamic-loading",
        feature = "adminspace-config-hotreload",
        feature = "transport-link-unixpipe",
        unix
    )),
    feature = "runtime-zero-copy"
))]
fn refuse_unbuilt_instruction(
    doc: &Json5Value,
    path: &'static str,
    states_nothing: fn(&Json5Value) -> bool,
) -> Result<(), ConfigIngestError> {
    match honoured(doc, path) {
        Some(value) if !states_nothing(value) => Err(ConfigIngestError::NotInBuild {
            path,
            capability: config_key_capability(path).map_or("", |(feature, _)| feature),
        }),
        _ => Ok(()),
    }
}

/// The default of a list-valued capability key: the empty list.
#[cfg(not(all(
    feature = "access-acl",
    feature = "access-downsampling",
    feature = "access-quota",
    feature = "access-qos-overwrite",
    feature = "keyexpr-includes",
    feature = "transport-stats"
)))]
fn is_empty_list(value: &Json5Value) -> bool {
    matches!(value, Json5Value::Array(items) if items.is_empty())
}

/// The value of a key whose every spelling is an instruction: a path, a size. Only its absence,
/// or `null`, states nothing, and those never reach the predicate. Compiled where some such
/// key's capability is out of the build: the `tls/` link's, or the `unixpipe/` link's.
#[cfg(any(
    not(feature = "transport-link-tls"),
    not(all(feature = "transport-link-unixpipe", unix))
))]
fn never_states_nothing(_: &Json5Value) -> bool {
    false
}

/// The honoured keys upstream spells as `ModeDependentValue<T>` — either the
/// value itself, or a `{ router, peer, client }` table the node resolves with
/// its OWN mode.
///
/// R2075 (open-debt item 499) — this is not a wz convention, it is upstream's
/// type (`commons/zenoh-config/src/mode_dependent.rs:78`, `Unique(T)` or
/// `Dependent(ModeValues<T>)`, where `ModeValues` is three `Option<T>`), read at
/// the pinned checkout. Every key below is declared with it in
/// `commons/zenoh-config/src/lib.rs`, and a real zenohd starts on the table
/// spelling: handed `listen: { endpoints: { router: [..], peer: [..] } }` with
/// `mode: "router"` it binds the ROUTER entry and says so
/// (`Listener added: …`, its own line at the bind), measured rather than
/// inferred. R2230 restated the line: it used to cite
/// `Zenoh can be reached at: …`, which the pinned 1.10.0 narrowed to
/// non-loopback locators, so the leg that measures this reads a different one
/// now — see `wz_integration_tests::common::ZENOHD_LISTENER_LINE`.
///
/// Until this round wz's reader accepted only the `Unique` spelling and
/// answered the other with `WrongType`, which is worse than not honouring a key:
/// the node does not start at all. Two of the four are `listen/endpoints` and
/// `connect/endpoints`, so the refusal reached the most ordinary config there
/// is.
///
/// A table that names no entry for THIS node's mode is "no instruction", not an
/// error — that is exactly what upstream's `.get(whatami)` returns, and a wz
/// node must fall back to the same default a zenohd would.
pub const MODE_DEPENDENT_CONFIG_KEYS: &[&str] = &[
    "connect/endpoints",
    // R2159 (open-debt item 229) — all four scalars of the connection-retry
    // lifecycle are `ModeDependentValue` upstream (`lib.rs:453-472`), and for
    // `connect/*` the DEFAULTS differ per mode, which is what makes the table
    // spelling ordinary here rather than exotic: `timeout_ms` is `-1` for a
    // router and peer and `0` for a client, `exit_on_failure` `false` and
    // `false` against `true` (`defaults.rs:35-48`). `listen/*` are declared with
    // the same type and a `Unique` default, so the table spelling is legal there
    // too and a document may well carry it.
    "connect/exit_on_failure",
    "connect/timeout_ms",
    "listen/endpoints",
    "listen/exit_on_failure",
    "listen/timeout_ms",
    // R2141 — both new keys are declared mode-dependent upstream, and their
    // DEFAULTS differ per mode, which is what makes the table spelling ordinary
    // rather than exotic here: `autoconnect` is `[]` for a router, `["router",
    // "peer"]` for a peer and `["router"]` for a client (`DEFAULT_CONFIG.json5`).
    // R3075 -- the gossip twins of the two above and the gossip target, all three declared
    // `ModeDependentValue` upstream with defaults that differ per mode (a router dials nobody
    // by gossip, a peer dials routers, peers and clients). Honoured by the zenoh-c session, so
    // they are in [`C_ABI_SESSION_HONOURED_KEYS`] and not [`HONOURED_CONFIG_KEYS`].
    "scouting/gossip/autoconnect",
    "scouting/gossip/autoconnect_strategy",
    "scouting/gossip/target",
    "scouting/multicast/autoconnect",
    "scouting/multicast/autoconnect_strategy",
    "scouting/multicast/listen",
    "timestamping/enabled",
];

/// The three fields `ModeValues` has, and the only keys a mode table may carry.
const MODE_TABLE_FIELDS: &[&str] = &["router", "peer", "client"];

/// What a stock zenoh node BINDS when its document names no `listen/endpoints`
/// at all.
///
/// R2091b (open-debt item 511) — this is upstream's own default, quoted from
/// `DEFAULT_CONFIG.json5` in the pinned checkout, where the key is written as a
/// mode table: `endpoints: { router: ["tcp/[::]:7447"], peer: ["tcp/[::]:0"] }`.
/// A `client` row is ABSENT there, and its absence is the instruction: a zenoh
/// client never listens.
///
/// ## Why this is a value and not a silence
///
/// The expansion this feeds has a standing rule -- only keys the document NAMED
/// are applied, never a value that merely resolved to a default -- and that rule
/// exists to stop a merged `qos: true` from adding `--qos` to every invocation.
/// It is about not inventing a DIFFERENCE. Here the default is not a difference:
/// it is what a real zenohd does with the very same file, and wz's silence was
/// the divergence. Measured against a real zenohd rather than inferred: given
/// `{ mode: "router", connect: [..] }` it answers on port 7447 on every
/// interface; given the same document as `peer` it answers on an ephemeral port.
/// A client has no default listener: given `{ mode: "client", connect: [..] }` a
/// zenohd 1.10.2 holds no listening socket. A client that NAMES a listen list binds
/// it: given `{ mode: "client", listen: ["tcp/127.0.0.1:17449"], connect: [..] }`
/// it holds a socket listening on 17449 and logs it as a locator (measured
/// 2026-11-14 on a build machine; the reading of round R2091b, whose document named
/// no router to connect to, saw no locator).
///
/// A document that NAMES the key -- including as an explicitly EMPTY list --
/// suppresses this, and that is upstream's behaviour too (measured: an empty
/// list starts a node that binds nothing). So the caller must consult
/// [`ZenohConfigIngest::named`] before reaching for it, exactly as it would for
/// any other key.
pub fn default_listen_endpoint(mode: WhatAmI) -> Option<&'static str> {
    match mode {
        WhatAmI::Router => Some("tcp/[::]:7447"),
        WhatAmI::Peer => Some("tcp/[::]:0"),
        WhatAmI::Client => None,
    }
}

/// The run-mode a document that names NO `mode` comes up in, as the zenoh
/// LIBRARY reads that silence.
///
/// Upstream's own default, in two places that agree: `zenoh-config`'s
/// `defaults::mode` is `WhatAmI::Peer`, and `DEFAULT_CONFIG.json5` documents it
/// as the uncommented `mode: "peer"` near the top of the file. A library node's
/// runtime resolves an absent key through that constant
/// (`unwrap_or_default!(config.mode())`), so this is what the silence MEANS to
/// every zenoh node that is not the daemon.
///
/// Named here rather than spelled a second time in
/// [`ZenohNodeConfig::default`], which now reads it: two pins that must move
/// together are one pin, and an upstream release that moved this default would
/// otherwise have to be chased twice.
pub const LIBRARY_DEFAULT_MODE: WhatAmI = WhatAmI::Peer;

/// The run-mode the SAME silence comes up in when a zenoh DAEMON reads it.
///
/// `zenohd` writes it into a configuration whose file names no `mode`, before it
/// builds a runtime (`zenohd/src/main.rs` @
/// `config.set_mode(Some(WhatAmI::Router)).unwrap();`). Measured rather than
/// quoted: handed a one-line `{ listen: [..] }` document, a real zenohd prints
/// `"mode":"router"` in its own resolved config.
///
/// [`ConfigReading::Daemon`] reads the silence this way, through the `mode` row
/// of [`DAEMON_OVERRIDES`]; [`ConfigReading::Library`] reads it as
/// [`LIBRARY_DEFAULT_MODE`].
pub const DAEMON_DEFAULT_MODE: WhatAmI = WhatAmI::Router;

/// Which upstream entry point a stock document is read as.
///
/// The zenoh library (`zenoh::open`, zenoh-c's `z_open`) applies the document
/// over its own defaults and nothing else. The zenoh daemon loads the same
/// document from `--config` and then writes [`DAEMON_OVERRIDES`] into it before
/// it opens a runtime, so the two read the same bytes as different nodes: a
/// file that names no `mode` is a peer to the library and a router to the
/// daemon. wz's library entry points read as [`Self::Library`]; `wz-ap-demo
/// --config`, wz's daemon entry point, reads as [`Self::Daemon`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigReading {
    /// The document over upstream's library defaults.
    Library,
    /// The document as zenohd reads its `--config` file: in order, the file,
    /// then every row of [`DAEMON_OVERRIDES`]. zenohd's `--cfg` comes after
    /// both; wz has no counterpart for it.
    Daemon,
}

impl ConfigReading {
    /// The daemon's writes this reading makes, in zenohd's order.
    pub fn overrides(self) -> &'static [DaemonOverride] {
        match self {
            Self::Library => &[],
            Self::Daemon => &DAEMON_OVERRIDES,
        }
    }

    /// The configuration a document is read over: upstream's defaults with the
    /// [`DaemonWrite::WhenUnset`] rows written in. Started from rather than
    /// written after, because the mode-dependent keys resolve against `mode`
    /// as the document is read, and zenohd's runtime resolves them against the
    /// mode the daemon chose.
    fn start(self) -> ZenohNodeConfig {
        let mut config = ZenohNodeConfig::default();
        for row in self.overrides() {
            if let DaemonWrite::WhenUnset(write) = row.write {
                write(&mut config);
            }
        }
        config
    }

    /// Make the [`DaemonWrite::OverTheFile`] rows on a read document, and record
    /// each named key whose stated value one of them replaced.
    ///
    /// Each write answers whether it changed the one value it owns, so telling a
    /// replaced value from a restated one compares that value and nothing else.
    /// Copying and comparing the whole configuration around each write gave the
    /// same answer and linked the equality of every section into each build
    /// that reads a document, the C libraries included, which never take this
    /// reading.
    fn write_over_the_file(self, ingest: &mut ZenohConfigIngest) {
        for row in self.overrides() {
            if let DaemonWrite::OverTheFile(write) = row.write {
                if write(ingest) && ingest.named.contains(&row.key) {
                    ingest.daemon_overrode.push(row.key);
                }
            }
        }
    }
}

/// When zenohd writes a [`DaemonOverride`]'s value, and the write itself.
#[derive(Debug, Clone, Copy)]
pub enum DaemonWrite {
    /// Only into a key the file leaves unset (`if config.<key>().is_none()`
    /// upstream), so the value is the default the document is read over and a
    /// file that states the key keeps its own value.
    WhenUnset(fn(&mut ZenohNodeConfig)),
    /// After the file is read, whatever the file states. The write answers
    /// whether the value it owns is now different from what was read.
    OverTheFile(fn(&mut ZenohConfigIngest) -> bool),
}

/// One value zenohd writes into the configuration it loaded from `--config`
/// before it opens a runtime with it.
#[derive(Debug, Clone, Copy)]
pub struct DaemonOverride {
    /// The honoured key the write lands on.
    pub key: &'static str,
    /// The statement of zenohd's `main` that makes the write, quoted as the needle of the
    /// anchored citation above each row of [`DAEMON_OVERRIDES`].
    pub upstream: &'static str,
    /// When the write is made, and what it does to wz's configuration.
    pub write: DaemonWrite,
}

impl DaemonOverride {
    /// Whether zenohd writes the value over one the file states.
    pub fn overrides_the_file(&self) -> bool {
        matches!(self.write, DaemonWrite::OverTheFile(_))
    }
}

/// Every write zenohd makes to the configuration of its `--config` file that
/// does not come from one of its own command-line flags, in the order
/// `config_from_args` makes them. The flag-driven writes (`--id`, `--listen`,
/// `--connect`, `--no-timestamp`, `--no-multicast-scouting`,
/// `--rest-http-port`, `--plugin`, `--plugin-search-dir`,
/// `--adminspace-permissions`, `--cfg`) are absent: each answers a flag, and a
/// file read with no flags is what [`ConfigReading::Daemon`] states. Listen and
/// connect endpoints and `timestamping/enabled` are not written by the daemon:
/// their defaults follow the mode, so the `mode` row moves them.
pub static DAEMON_OVERRIDES: [DaemonOverride; 4] = [
    // `zenohd/src/main.rs` @ `config.set_mode(Some(WhatAmI::Router)).unwrap();`
    DaemonOverride {
        key: "mode",
        upstream: "config.set_mode(Some(WhatAmI::Router)).unwrap();",
        write: DaemonWrite::WhenUnset(daemon_mode),
    },
    // `zenohd/src/main.rs` @ `config.adminspace.set_enabled(true).unwrap();`
    DaemonOverride {
        key: "adminspace/enabled",
        upstream: "config.adminspace.set_enabled(true).unwrap();",
        write: DaemonWrite::OverTheFile(daemon_admin_space),
    },
    // `zenohd/src/main.rs` @ `config.plugins_loading.set_enabled(true).unwrap();`
    DaemonOverride {
        key: "plugins_loading/enabled",
        upstream: "config.plugins_loading.set_enabled(true).unwrap();",
        write: DaemonWrite::OverTheFile(daemon_plugins_loading),
    },
    // `zenohd/src/main.rs` @ `config.scouting.multicast.set_enabled(Some(true)).unwrap();`
    // The library resolves the same silence to the same `true`, so the row
    // changes no node; it is listed because the daemon makes the write.
    DaemonOverride {
        key: "scouting/multicast/enabled",
        upstream: "config.scouting.multicast.set_enabled(Some(true)).unwrap();",
        write: DaemonWrite::WhenUnset(daemon_multicast_scouting),
    },
];

fn daemon_mode(config: &mut ZenohNodeConfig) {
    config.mode = DAEMON_DEFAULT_MODE;
}

fn daemon_multicast_scouting(config: &mut ZenohNodeConfig) {
    config.multicast_scouting = true;
}

fn daemon_admin_space(ingest: &mut ZenohConfigIngest) -> bool {
    let written = Some(ingest.adminspace_permissions);
    let read = std::mem::replace(&mut ingest.config.adminspace, written);
    read != written
}

fn daemon_plugins_loading(ingest: &mut ZenohConfigIngest) -> bool {
    let written = Some(true);
    let read = std::mem::replace(&mut ingest.config.plugins_loading_enabled, written);
    read != written
}

/// What a document's silence about `mode` means — in BOTH readings at once.
///
/// R2109 (open-debt item 514). Two roles rather than one, because the fact IS a
/// divergence: the library and the daemon read the same bytes as different
/// nodes, and an operator moving a file between the two needs the other reading
/// as much as the one this node took.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnstatedMode {
    /// The run-mode this ingest selected, carried as a value rather than
    /// re-quoted so a reader sees what THIS document actually got.
    pub read_as: WhatAmI,
    /// The reading that selected it.
    pub reading: ConfigReading,
    /// The run-mode a zenoh LIBRARY session selects from the same silence.
    pub a_library_reads: WhatAmI,
    /// The run-mode a zenoh DAEMON selects from the same silence.
    pub a_daemon_reads: WhatAmI,
}

impl core::fmt::Display for UnstatedMode {
    /// The operator's sentence. Every role is rendered from the values, so a
    /// change to either constant moves this line with it.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let (this, other, other_role) = match self.reading {
            ConfigReading::Library => (
                "the zenoh library default",
                "a zenoh daemon",
                self.a_daemon_reads,
            ),
            ConfigReading::Daemon => (
                "as a zenoh daemon reads it",
                "a zenoh library session",
                self.a_library_reads,
            ),
        };
        write!(
            f,
            "this document names no `mode`, so it is read as `{}` ({this}); \
             {other} reads the same silence as `{}`. Name `mode` to make the \
             file say which.",
            self.read_as.to_str(),
            other_role.to_str()
        )
    }
}

/// Whether `leaf` sits INSIDE one of the mode-dependent keys.
///
/// Those leaves (`listen/endpoints/router`) are wz's to honour, so they must not
/// fall into the ignored partition — a reader that resolved the table and then
/// reported its leaves as "wz does not honour this" would be contradicting
/// itself in the same breath.
fn inside_a_mode_table(leaf: &str) -> bool {
    MODE_DEPENDENT_CONFIG_KEYS.iter().any(|key| {
        leaf.len() > key.len() && leaf.starts_with(key) && leaf.as_bytes()[key.len()] == b'/'
    })
}

/// Resolve one value the way upstream's `.get(whatami)` does.
///
/// `Ok(None)` is "this document gives THIS node no instruction here", which a
/// caller must treat exactly as an absent key. An object whose fields are not
/// all mode names is an ERROR rather than a value: upstream's `ModeValues`
/// would refuse it, and silently reading it as `Unique` would let a typo
/// (`rooter:`) look like a setting that took effect.
fn for_this_mode<'a>(
    value: &'a Json5Value,
    mode: WhatAmI,
    path: &'static str,
) -> Result<Option<&'a Json5Value>, ConfigIngestError> {
    let Json5Value::Object(fields) = value else {
        return Ok(Some(value));
    };
    if fields.is_empty()
        || !fields
            .iter()
            .all(|(name, _)| MODE_TABLE_FIELDS.contains(&name.as_str()))
    {
        return Err(ConfigIngestError::WrongType {
            path,
            expected: "a value, or a { router, peer, client } table",
        });
    }
    let want = mode.to_str();
    Ok(fields
        .iter()
        .find(|(name, _)| name == want)
        .map(|(_, v)| v)
        .filter(|v| !matches!(v, Json5Value::Null)))
}

/// What a mode-dependent key said to THIS node.
///
/// R2081 (open-debt item 500) — three answers, because the two that used to
/// collapse into one are not the same fact. `Absent` is "the document is silent
/// here"; `ForOtherModes` is "the document HAS an instruction and it is not for
/// this node", which an operator needs told: their file says something, and this
/// node is not who it says it to. Both used to arrive at the caller as `None`,
/// so the second went into neither `named` nor `ignored` and no report carried
/// it — the one outcome `from_json5`'s own comment says the partition exists to
/// make impossible.
enum ModeRead<T> {
    /// The document does not mention the key.
    Absent,
    /// A `{ router, peer, client }` table that names no row for this mode.
    ForOtherModes,
    /// A value for this node.
    Value(T),
}

fn bool_of(value: &Json5Value, path: &'static str) -> Result<bool, ConfigIngestError> {
    match value {
        Json5Value::Bool(b) => Ok(*b),
        _ => Err(ConfigIngestError::WrongType {
            path,
            expected: "a boolean",
        }),
    }
}

fn want_bool(doc: &Json5Value, path: &'static str) -> Result<Option<bool>, ConfigIngestError> {
    match honoured(doc, path) {
        None => Ok(None),
        Some(v) => bool_of(v, path).map(Some),
    }
}

/// [`want_bool`] for a key upstream declares `ModeDependentValue<bool>`.
fn want_bool_for_mode(
    doc: &Json5Value,
    path: &'static str,
    mode: WhatAmI,
) -> Result<ModeRead<bool>, ConfigIngestError> {
    let Some(value) = honoured(doc, path) else {
        return Ok(ModeRead::Absent);
    };
    match for_this_mode(value, mode, path)? {
        None => Ok(ModeRead::ForOtherModes),
        Some(v) => bool_of(v, path).map(ModeRead::Value),
    }
}

/// R2159 (open-debt item 229) — a honoured key upstream types
/// `ModeDependentValue<i64>`, where the SIGN is part of the value.
///
/// Separate from [`want_u64`] and not a widening of it: `timeout_ms` is the one
/// place in this reader where a negative is not a range error but a meaning
/// (`-1` = never give up), so the two cannot share a parser without one of them
/// accepting what the other must refuse. `-1` reaching `want_u64` is
/// `OutOfRange`, which is the correct answer for every key that uses it.
fn want_i64_for_mode(
    doc: &Json5Value,
    path: &'static str,
    mode: WhatAmI,
) -> Result<ModeRead<i64>, ConfigIngestError> {
    let Some(value) = honoured(doc, path) else {
        return Ok(ModeRead::Absent);
    };
    let Some(v) = for_this_mode(value, mode, path)? else {
        return Ok(ModeRead::ForOtherModes);
    };
    let Json5Value::Number(text) = v else {
        return Err(ConfigIngestError::WrongType {
            path,
            expected: "an integer",
        });
    };
    text.parse::<i64>()
        .map(ModeRead::Value)
        .map_err(|_| ConfigIngestError::OutOfRange {
            path,
            value: text.clone(),
        })
}

fn want_u64(doc: &Json5Value, path: &'static str) -> Result<Option<u64>, ConfigIngestError> {
    match honoured(doc, path) {
        None => Ok(None),
        Some(Json5Value::Number(text)) => {
            number_as_u64(text)
                .map(Some)
                .ok_or_else(|| ConfigIngestError::OutOfRange {
                    path,
                    value: text.clone(),
                })
        }
        Some(_) => Err(ConfigIngestError::WrongType {
            path,
            expected: "a non-negative integer",
        }),
    }
}

/// R311y849 — a honoured key whose value is a REAL number. The only one is
/// `connect/retry/period_increase_factor`, which upstream types `f64`
/// (`connection_retry.rs:36`), so `2` and `1.5` are both configurations a stock
/// file can carry and [`want_u64`] would refuse the second.
///
/// Finiteness is checked HERE and the range is not, and the split is deliberate.
/// A NaN or an infinity is not a number this key can mean under any policy, so
/// it is a type error; whether a factor below 1.0 is allowed is a POLICY, and
/// this crate has exactly one place that decides it — `--connect-retry`'s
/// parser, which every route into the schedule goes through, config included.
/// Deciding it twice is how the two answers start to differ.
fn want_f64(doc: &Json5Value, path: &'static str) -> Result<Option<f64>, ConfigIngestError> {
    match honoured(doc, path) {
        None => Ok(None),
        Some(Json5Value::Number(text)) => match text.parse::<f64>() {
            Ok(v) if v.is_finite() => Ok(Some(v)),
            _ => Err(ConfigIngestError::OutOfRange {
                path,
                value: text.clone(),
            }),
        },
        Some(_) => Err(ConfigIngestError::WrongType {
            path,
            expected: "a number",
        }),
    }
}

/// R311y844 — a honoured key whose value is a string (a path, a keyexpr, a hex
/// zid). An EMPTY string is refused rather than carried: every consumer of one
/// is a path or an identifier, and "" reaches them as a filename nothing opens
/// or a prefix that matches everything, which is a mistake the file should be
/// told about here rather than at bind time.
fn want_string(
    doc: &Json5Value,
    path: &'static str,
    expected: &'static str,
) -> Result<Option<String>, ConfigIngestError> {
    match honoured(doc, path) {
        None => Ok(None),
        Some(Json5Value::String(s)) if !s.is_empty() => Ok(Some(s.clone())),
        Some(Json5Value::String(_)) => Err(ConfigIngestError::WrongType { path, expected }),
        Some(_) => Err(ConfigIngestError::WrongType { path, expected }),
    }
}

/// What an element of an endpoint list may be.
///
/// `listen/endpoints` is a list of bare endpoint strings upstream
/// (`Vec<EndPoint>`); `connect/endpoints` is a list of `EndPoints`, which is a
/// bare endpoint string OR a locators group `{ strategy, locators: [...] }`
/// (`commons/zenoh-config/src/lib.rs` @ `pub endpoints: ModeDependentValue<Vec<EndPoints>>`,
/// `commons/zenoh-protocol/src/core/endpoint.rs` @ `pub enum EndPoints {`).
#[derive(Clone, Copy)]
enum EndpointElements {
    /// Bare endpoint strings only (`listen/endpoints`).
    Strings,
    /// Strings and locators groups (`connect/endpoints`).
    StringsOrGroups,
}

impl EndpointElements {
    const fn expected(self) -> &'static str {
        match self {
            EndpointElements::Strings => "an array of endpoint strings",
            EndpointElements::StringsOrGroups => {
                "an array of endpoint strings or { strategy, locators } objects"
            }
        }
    }
}

/// The locators of one group object, in written order.
///
/// Upstream's `EndPoints` visitor reads a map into a helper struct of two
/// required members, `strategy: LocatorsStrategy` (`"allOf"` / `"oneOf"`,
/// camelCase) and `locators: Vec<EndPoint>`; a missing member, a repeated one,
/// another strategy spelling and a non-string locator are all deserialization
/// errors, and an unknown member is ignored. The runtime then flattens a group
/// to its locators (`EndPoints::flatten` / `as_vec`) and implements only
/// `allOf`: a `oneOf` group "falls back to current allOf behavior"
/// (`zenoh/src/net/runtime/orchestrator.rs` @ `fn warn_if_oneof`), so both
/// strategies yield the same dial list here.
fn group_locators(
    fields: &[(String, Json5Value)],
    path: &'static str,
    expected: &'static str,
) -> Result<Vec<String>, ConfigIngestError> {
    let refuse = || ConfigIngestError::WrongType { path, expected };
    let mut strategy_seen = false;
    let mut locators: Option<Vec<String>> = None;
    for (name, member) in fields {
        match name.as_str() {
            "strategy" => {
                if strategy_seen {
                    return Err(refuse());
                }
                strategy_seen = true;
                match member {
                    Json5Value::String(s) if s == "allOf" || s == "oneOf" => {}
                    _ => return Err(refuse()),
                }
            }
            "locators" => {
                if locators.is_some() {
                    return Err(refuse());
                }
                let Json5Value::Array(items) = member else {
                    return Err(refuse());
                };
                let mut group = Vec::with_capacity(items.len());
                for item in items {
                    let Json5Value::String(s) = item else {
                        return Err(refuse());
                    };
                    group.push(s.clone());
                }
                locators = Some(group);
            }
            _ => {}
        }
    }
    match (strategy_seen, locators) {
        (true, Some(group)) => Ok(group),
        _ => Err(refuse()),
    }
}

fn endpoints_of(
    value: &Json5Value,
    path: &'static str,
    elements: EndpointElements,
) -> Result<Vec<String>, ConfigIngestError> {
    let expected = elements.expected();
    let Json5Value::Array(items) = value else {
        return Err(ConfigIngestError::WrongType { path, expected });
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        match (item, elements) {
            (Json5Value::String(s), _) => out.push(s.clone()),
            (Json5Value::Object(fields), EndpointElements::StringsOrGroups) => {
                out.extend(group_locators(fields, path, expected)?);
            }
            _ => return Err(ConfigIngestError::WrongType { path, expected }),
        }
    }
    Ok(out)
}

/// R2075 — both endpoint lists are `ModeDependentValue<..>` upstream, so the
/// table spelling has to resolve here rather than be refused.
fn want_endpoints(
    doc: &Json5Value,
    path: &'static str,
    mode: WhatAmI,
    elements: EndpointElements,
) -> Result<ModeRead<Vec<String>>, ConfigIngestError> {
    let Some(value) = honoured(doc, path) else {
        return Ok(ModeRead::Absent);
    };
    match for_this_mode(value, mode, path)? {
        None => Ok(ModeRead::ForOtherModes),
        Some(v) => endpoints_of(v, path, elements).map(ModeRead::Value),
    }
}

/// R2141 — `scouting/multicast/autoconnect`'s value: a LIST of role names.
///
/// Upstream accepts only a sequence here — `WhatAmIMatcher`'s `Deserialize` calls
/// `deserialize_seq` and its visitor implements `visit_seq` alone
/// (`commons/zenoh-protocol/src/core/whatami.rs`), so `"router|peer"` is not a
/// spelling a real zenohd reads and must not be one wz reads either. An EMPTY
/// list is valid and means the empty matcher — a stock router's own default.
///
/// A name outside the three roles is an ERROR rather than a skipped entry: it is
/// the same class as `mode: "rooter"`, and silently dropping it would leave the
/// operator with a policy narrower than the one they wrote.
fn matcher_of(value: &Json5Value, path: &'static str) -> Result<WhatAmIMatcher, ConfigIngestError> {
    let Json5Value::Array(items) = value else {
        return Err(ConfigIngestError::WrongType {
            path,
            expected: "a list of role names (\"router\" / \"peer\" / \"client\")",
        });
    };
    let mut matcher = WhatAmIMatcher::empty();
    for item in items {
        let Json5Value::String(name) = item else {
            return Err(ConfigIngestError::WrongType {
                path,
                expected: "a list of role names (\"router\" / \"peer\" / \"client\")",
            });
        };
        // Matched against `to_str`, the same way `mode` is, so the two directions
        // cannot disagree about a spelling.
        matcher = match [WhatAmI::Router, WhatAmI::Peer, WhatAmI::Client]
            .into_iter()
            .find(|w| w.to_str() == name)
        {
            Some(WhatAmI::Router) => matcher.router(),
            Some(WhatAmI::Peer) => matcher.peer(),
            Some(WhatAmI::Client) => matcher.client(),
            None => {
                return Err(ConfigIngestError::UnknownMode {
                    value: name.clone(),
                })
            }
        };
    }
    Ok(matcher)
}

/// Item 751 — the path [`gateway_south_of`] reads, and the one every refusal it
/// raises names.
const GATEWAY_SOUTH_PATH: &str = "gateway/south";

/// What [`gateway_south_of`] accepts, as a refusal states it.
const GATEWAY_SOUTH_SHAPE: &str = "\"auto\", or a list of subregions { filters?: \
     [{ modes?: [router|peer|client], interfaces?: [..], zids?: [..], \
     region_names?: [..], negated?: bool }] }";

/// Item 751 — the value of `gateway/south`, read into the partition a node
/// places its remotes by ([`region_of`](wz_session_core::region_partition::region_of)).
///
/// The pin deserializes the key with serde (`commons/zenoh-config/src/gateway.rs`
/// @ `pub enum GatewaySouthConf {`), and this accepts exactly the documents that
/// does, which were MEASURED against the pinned zenohd rather than read off the
/// derive, because the derive admits spellings nobody writes on purpose:
///
/// * the preset is the string `"auto"`, or `null` (the key's `Option`), or an
///   object whose one key is `auto` with a `null` value (serde's externally
///   tagged form of a unit variant, reachable through the untagged enum);
/// * a subregion is an object whose only key is `filters`, or a one-element
///   list holding that value (serde's positional form of a struct);
/// * a filter is an object of the five fields, or a positional list of four or
///   five of them in declaration order, `negated` being the one that defaults;
/// * an `Option` field may be `null`; `negated` may be absent but not `null`;
/// * `interfaces`, `zids` and `region_names` are non-empty when present
///   (`NEVec`), `modes` may be empty (the empty matcher), and an unknown or
///   repeated field is refused (`deny_unknown_fields`, and serde's duplicate
///   field);
/// * a zid is [`zenoh_hex_to_zid`]'s alphabet, and a region name is
///   [`RegionName::new`](wz_session_core::extregion::RegionName::new)'s.
///
/// The config ingest reads the key through this, and wz-ap-demo's
/// `--gateway-south` hands its text here too, so a file and the flag cannot
/// accept different documents. A router (its subregions' router regions
/// included) and a peer node act on the partition it reads
/// (open-debt item 751).
pub fn gateway_south_of(value: &Json5Value) -> Result<SouthPartition, ConfigIngestError> {
    let refuse = || ConfigIngestError::WrongType {
        path: GATEWAY_SOUTH_PATH,
        expected: GATEWAY_SOUTH_SHAPE,
    };
    match value {
        Json5Value::Null => Ok(SouthPartition::Auto),
        Json5Value::String(preset) if preset == "auto" => Ok(SouthPartition::Auto),
        Json5Value::Object(fields) if is_the_tagged_auto_preset(fields) => Ok(SouthPartition::Auto),
        Json5Value::Array(subregions) => subregions
            .iter()
            .map(south_subregion_of)
            .collect::<Result<Vec<_>, _>>()
            .map(SouthPartition::Custom),
        _ => Err(refuse()),
    }
}

/// The inverse of [`gateway_south_of`]: a partition as the document an operator
/// would write for it, which `gateway_south_of` reads back to the same value.
///
/// The one spelling of each part, not every spelling the reader takes: the
/// preset is `"auto"`, a subregion is `{ "filters": [..] }` (or `{}` when it has
/// none), and a filter lists only the fields it sets, `negated` only when true.
/// It is what the config emitter writes and what the argv expansion hands the
/// `--gateway-south` flag, so both ends take their text from the one place.
pub fn gateway_south_json(partition: &SouthPartition) -> String {
    let SouthPartition::Custom(subregions) = partition else {
        return String::from("\"auto\"");
    };
    let mut out = String::from("[");
    for (i, subregion) in subregions.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        out.push_str("{ ");
        if let Some(filters) = &subregion.filters {
            out.push_str("\"filters\": [");
            for (j, filter) in filters.iter().enumerate() {
                if j > 0 {
                    out.push_str(", ");
                }
                push_region_filter(filter, &mut out);
            }
            out.push_str("] ");
        }
        out.push('}');
    }
    out.push(']');
    out
}

/// One filter of [`gateway_south_json`], as the object of the fields it sets.
fn push_region_filter(filter: &RegionFilter, out: &mut String) {
    out.push('{');
    let mut first = true;
    let mut field = |name: &str, out: &mut String| {
        if !first {
            out.push(',');
        }
        first = false;
        let _ = write!(out, " \"{name}\": ");
    };
    if let Some(modes) = filter.modes {
        field("modes", out);
        out.push('[');
        let mut first_mode = true;
        for role in [WhatAmI::Router, WhatAmI::Peer, WhatAmI::Client] {
            if !modes.matches(role) {
                continue;
            }
            if !first_mode {
                out.push_str(", ");
            }
            first_mode = false;
            escape_into(role.to_str(), out);
        }
        out.push(']');
    }
    if let Some(interfaces) = &filter.interfaces {
        field("interfaces", out);
        push_endpoints(interfaces, out);
    }
    if let Some(zids) = &filter.zids {
        field("zids", out);
        let hex: Vec<String> = zids
            .iter()
            .map(|zid| wz_session_core::zid_hex::zid_to_zenoh_hex(zid))
            .collect();
        push_endpoints(&hex, out);
    }
    if let Some(names) = &filter.region_names {
        field("region_names", out);
        push_endpoints(names, out);
    }
    if filter.negated {
        field("negated", out);
        out.push_str("true");
    }
    out.push_str(" }");
}

/// `{ auto: null }`: serde's externally tagged spelling of the unit variant, one
/// key and a `null` value.
fn is_the_tagged_auto_preset(fields: &[(String, Json5Value)]) -> bool {
    matches!(fields, [(key, Json5Value::Null)] if key == "auto")
}

/// One subregion of [`gateway_south_of`]: `{ filters }` or `[filters]`.
fn south_subregion_of(value: &Json5Value) -> Result<SouthSubregion, ConfigIngestError> {
    let refuse = || ConfigIngestError::WrongType {
        path: GATEWAY_SOUTH_PATH,
        expected: GATEWAY_SOUTH_SHAPE,
    };
    let filters = match value {
        Json5Value::Object(fields) => {
            let mut filters = None;
            let mut seen = false;
            for (key, field) in fields {
                if key != "filters" || seen {
                    return Err(refuse());
                }
                seen = true;
                filters = Some(field);
            }
            filters
        }
        Json5Value::Array(items) => match items.as_slice() {
            [filters] => Some(filters),
            _ => return Err(refuse()),
        },
        _ => return Err(refuse()),
    };
    let filters = match filters {
        None | Some(Json5Value::Null) => None,
        Some(Json5Value::Array(items)) => Some(
            items
                .iter()
                .map(region_filter_of)
                .collect::<Result<Vec<_>, _>>()?,
        ),
        Some(_) => return Err(refuse()),
    };
    Ok(SouthSubregion { filters })
}

/// The five fields of a filter in the pin's declaration order, which is the
/// order its positional form takes them in.
const REGION_FILTER_FIELDS: [&str; 5] = ["modes", "interfaces", "zids", "region_names", "negated"];

/// One filter of [`gateway_south_of`]: an object of [`REGION_FILTER_FIELDS`], or
/// a positional list of the first four or all five.
fn region_filter_of(value: &Json5Value) -> Result<RegionFilter, ConfigIngestError> {
    let refuse = || ConfigIngestError::WrongType {
        path: GATEWAY_SOUTH_PATH,
        expected: GATEWAY_SOUTH_SHAPE,
    };
    let named: Vec<(&str, &Json5Value)> = match value {
        Json5Value::Object(fields) => {
            let mut named: Vec<(&str, &Json5Value)> = Vec::with_capacity(fields.len());
            for (key, field) in fields {
                let Some(name) = REGION_FILTER_FIELDS
                    .iter()
                    .find(|name| **name == key.as_str())
                else {
                    return Err(refuse());
                };
                if named.iter().any(|(seen, _)| seen == name) {
                    return Err(refuse());
                }
                named.push((name, field));
            }
            named
        }
        Json5Value::Array(items) if items.len() == 4 || items.len() == 5 => {
            REGION_FILTER_FIELDS.iter().copied().zip(items).collect()
        }
        _ => return Err(refuse()),
    };
    let mut filter = RegionFilter::default();
    for (name, field) in named {
        // `negated` is a plain `bool` with a default: absent is `false`, and
        // `null` is not a bool. Every other field is an `Option`, so `null` is
        // its absence.
        if name == "negated" {
            let Json5Value::Bool(negated) = field else {
                return Err(refuse());
            };
            filter.negated = *negated;
            continue;
        }
        if matches!(field, Json5Value::Null) {
            continue;
        }
        match name {
            "modes" => filter.modes = Some(matcher_of(field, GATEWAY_SOUTH_PATH)?),
            "interfaces" => {
                let names = string_list_of(field, GATEWAY_SOUTH_PATH, GATEWAY_SOUTH_SHAPE)?;
                if names.is_empty() {
                    return Err(refuse());
                }
                filter.interfaces = Some(names);
            }
            "zids" => {
                let texts = string_list_of(field, GATEWAY_SOUTH_PATH, GATEWAY_SOUTH_SHAPE)?;
                if texts.is_empty() {
                    return Err(refuse());
                }
                let mut zids = Vec::with_capacity(texts.len());
                for text in texts {
                    let Some(zid) = zenoh_hex_to_zid(&text) else {
                        return Err(ConfigIngestError::MalformedZid {
                            path: GATEWAY_SOUTH_PATH,
                            value: text,
                        });
                    };
                    zids.push(zid);
                }
                filter.zids = Some(zids);
            }
            "region_names" => {
                let names = string_list_of(field, GATEWAY_SOUTH_PATH, GATEWAY_SOUTH_SHAPE)?;
                if names.is_empty()
                    || names
                        .iter()
                        .any(|name| wz_session_core::extregion::RegionName::new(name).is_err())
                {
                    return Err(refuse());
                }
                filter.region_names = Some(names);
            }
            _ => unreachable!("{name} is one of the filter's five fields"),
        }
    }
    Ok(filter)
}

/// R2651 — one `downsampling[].rules[]` entry: a key expression and the maximum
/// rate admitted for it.
///
/// `key_expr` is SINGULAR here, unlike the low-pass filter's `key_exprs` list,
/// which is why one item's rules expand to one wz rule EACH rather than to one
/// rule carrying them all.
#[derive(Debug, Clone, PartialEq)]
pub struct DownsamplingRuleConf {
    /// The key expression this rate governs.
    pub key_expr: String,
    /// Maximum frequency in Hertz.
    ///
    /// NOT range-checked here, and that is deliberate: `interval_from_freq`
    /// gives `0.0` its DROP-ALL meaning and mirrors a negative or non-finite
    /// frequency onto "no throttle", which is what upstream's own `as u64`
    /// saturation produces. Refusing either would tighten a surface that is
    /// upstream's and not wz's — the same rule that keeps the reader from being
    /// stricter than the document a real zenohd starts on.
    pub freq: f64,
}

/// R2651 — one `downsampling[]` entry as the OPERATOR's document spells it.
///
/// Here rather than [`crate::interceptor::downsampling::DownsamplingRule`] for
/// the reason `LowPassFilterConf` records: that type is gated twice over and
/// [`ZenohNodeConfig`]'s fields are carried in every build, while the read of
/// the key is the `access-downsampling` capability's.
///
/// ONE item carries N rules and the axes they SHARE. The arm expands that into N
/// wz rules, copying the shared axes onto each — upstream's own shape, where the
/// subject and kind selectors sit on the item and only the rate varies per rule.
#[derive(Debug, Clone, PartialEq)]
pub struct DownsamplingItemConf {
    /// Optional operator label; upstream carries it for diagnostics only.
    pub id: Option<String>,
    /// NIC names this item narrows to. Empty = every interface.
    pub interfaces: Vec<String>,
    /// Link protocols this item narrows to. Empty = every transport.
    pub link_protocols: Vec<String>,
    /// Flows this item applies on. Empty = both, upstream's `None`.
    pub flows: Vec<String>,
    /// Message kinds downsampled. `NEVec` upstream, so empty is a refusal.
    pub messages: Vec<String>,
    /// The rate rules. `NEVec` upstream, so empty is a refusal.
    pub rules: Vec<DownsamplingRuleConf>,
}

/// R2651 — `downsampling` as a list of [`DownsamplingItemConf`].
#[cfg(feature = "access-downsampling")]
fn downsampling_items_of(
    value: &Json5Value,
    path: &'static str,
) -> Result<Vec<DownsamplingItemConf>, ConfigIngestError> {
    const SHAPE: &str = "a list of { messages: [put|delete|query|reply], \
                         rules: [{ key_expr: \"<keyexpr>\", freq: <hz> }], \
                         id?, interfaces?, link_protocols?, flows? }";
    let Json5Value::Array(items) = value else {
        return Err(ConfigIngestError::WrongType {
            path,
            expected: SHAPE,
        });
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let Json5Value::Object(fields) = item else {
            return Err(ConfigIngestError::WrongType {
                path,
                expected: SHAPE,
            });
        };
        let mut conf = DownsamplingItemConf {
            id: None,
            interfaces: Vec::new(),
            link_protocols: Vec::new(),
            flows: Vec::new(),
            messages: Vec::new(),
            rules: Vec::new(),
        };
        for (key, field) in fields {
            match key.as_str() {
                "id" => {
                    let Json5Value::String(text) = field else {
                        return Err(ConfigIngestError::WrongType {
                            path,
                            expected: SHAPE,
                        });
                    };
                    conf.id = Some(text.clone());
                }
                "interfaces" => conf.interfaces = string_list_of(field, path, SHAPE)?,
                "link_protocols" => {
                    let names = string_list_of(field, path, SHAPE)?;
                    if names.iter().any(|n| {
                        wz_session_core::link::InterceptorLink::from_upstream_str(n).is_none()
                    }) {
                        return Err(ConfigIngestError::WrongType {
                            path,
                            expected: SHAPE,
                        });
                    }
                    conf.link_protocols = names;
                }
                "flows" => {
                    conf.flows = enum_list_of(field, path, SHAPE, INTERCEPTOR_FLOW_LITERALS)?
                }
                "messages" => {
                    conf.messages = enum_list_of(field, path, SHAPE, DATA_MESSAGE_LITERALS)?
                }
                "rules" => conf.rules = downsampling_rules_of(field, path, SHAPE)?,
                // `deny_unknown_fields` upstream, so refusing is consistent.
                _ => {
                    return Err(ConfigIngestError::WrongType {
                        path,
                        expected: SHAPE,
                    })
                }
            }
        }
        if conf.messages.is_empty() || conf.rules.is_empty() {
            return Err(ConfigIngestError::WrongType {
                path,
                expected: SHAPE,
            });
        }
        out.push(conf);
    }
    Ok(out)
}

/// The nested `rules[]` of one downsampling item.
#[cfg(feature = "access-downsampling")]
fn downsampling_rules_of(
    value: &Json5Value,
    path: &'static str,
    expected: &'static str,
) -> Result<Vec<DownsamplingRuleConf>, ConfigIngestError> {
    let Json5Value::Array(items) = value else {
        return Err(ConfigIngestError::WrongType { path, expected });
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let Json5Value::Object(fields) = item else {
            return Err(ConfigIngestError::WrongType { path, expected });
        };
        let mut key_expr = None;
        let mut freq = None;
        for (key, field) in fields {
            match key.as_str() {
                "key_expr" => {
                    let Json5Value::String(text) = field else {
                        return Err(ConfigIngestError::WrongType { path, expected });
                    };
                    key_expr = Some(text.clone());
                }
                "freq" => {
                    // `Number`, never `String`: a quoted rate is a type error
                    // rather than a range error, the judgement the weights
                    // parser records and a real zenohd enforces.
                    let Json5Value::Number(text) = field else {
                        return Err(ConfigIngestError::WrongType { path, expected });
                    };
                    let Ok(v) = text.parse::<f64>() else {
                        return Err(ConfigIngestError::WrongType { path, expected });
                    };
                    freq = Some(v);
                }
                _ => return Err(ConfigIngestError::WrongType { path, expected }),
            }
        }
        let (Some(key_expr), Some(freq)) = (key_expr, freq) else {
            return Err(ConfigIngestError::WrongType { path, expected });
        };
        out.push(DownsamplingRuleConf { key_expr, freq });
    }
    Ok(out)
}

/// R2652 — the nine message kinds `access_control` rules accept.
///
/// `AclMessage`'s set, snake_case, and deliberately NOT the four
/// `DATA_MESSAGE_LITERALS` below: the two interceptor keys take `DataMessage`
/// and this one takes `AclMessage`, so a reader that shared one list between
/// them would be wrong in both directions at once.
///
/// Literals here rather than the enum because `wz-access-control` is an OPTIONAL
/// dependency (`access-acl`) and the echo types of the document are carried in
/// every build. `acl_literals_match_the_enum` pins the correspondence where both
/// are visible, so the two cannot drift.
pub const ACL_MESSAGE_LITERALS: &[&str] = &[
    "put",
    "delete",
    "declare_subscriber",
    "query",
    "declare_queryable",
    "reply",
    "liveliness_token",
    "declare_liveliness_subscriber",
    "liveliness_query",
];

/// R2652 — the two verdicts a rule or a default can carry.
pub const ACL_PERMISSION_LITERALS: &[&str] = &["allow", "deny"];

/// R2652 — one `access_control/rules[]` entry, as the document spells it.
#[derive(Debug, Clone, PartialEq)]
pub struct AclConfigRuleConf {
    /// Unique within the rule set; `policies[]` names it.
    pub id: String,
    /// Key expressions this rule governs. `NEVec` upstream.
    pub key_exprs: Vec<String>,
    /// Message kinds this rule governs. `NEVec` upstream.
    pub messages: Vec<String>,
    /// Flows, where ABSENT means both and an EMPTY list is invalid — which is
    /// why this is an `Option` and the interceptor keys' axes are not. Upstream
    /// types it `Option<NEVec<_>>` and resolves `None` to both directions.
    pub flows: Option<Vec<String>>,
    /// `allow` or `deny`.
    pub permission: String,
}

/// R2652 — one `access_control/subjects[]` entry.
///
/// Every axis is `Option`, and the distinction is load-bearing: upstream reads
/// an absent property as a WILDCARD and refuses an empty list outright
/// ("a subject property cannot be an empty list"), so `None` and `Some(vec![])`
/// mean different things and only one of them is a document.
#[derive(Debug, Clone, PartialEq)]
pub struct AclConfigSubjectsConf {
    /// Unique within the subjects list; `policies[]` names it.
    pub id: String,
    pub interfaces: Option<Vec<String>>,
    /// The one axis wz cannot carry onto a rule — see the write-up on how a
    /// rule naming it is handled, which is NOT a silent drop.
    pub cert_common_names: Option<Vec<String>>,
    /// Plain text, unlike the two axes below, and that is upstream's own split:
    /// its `Username` is a bare `String` newtype, so a BLANK name parses there
    /// and is refused later, by name, when the policy is built. wz refuses it in
    /// the same place — see [`AclCompileError::BlankUsername`].
    pub usernames: Option<Vec<String>>,
    /// TYPED at the parse because upstream types it too
    /// (`Option<NEVec<InterceptorLink>>`), so an unknown protocol name is a
    /// document error there and must be one here.
    pub link_protocols: Option<Vec<InterceptorLink>>,
    /// TYPED at the parse for the same reason as `link_protocols`: upstream's
    /// `Option<NEVec<ZenohId>>` refuses a malformed id while deserializing, so a
    /// reader that kept the text would accept a document a real zenohd rejects.
    pub zids: Option<Vec<Zid>>,
}

/// R2652 — one `access_control/policies[]` entry: the JOIN of rule ids to
/// subject ids.
#[derive(Debug, Clone, PartialEq)]
pub struct AclConfigPolicyConf {
    /// Optional upstream, unlike the rule and subject ids.
    pub id: Option<String>,
    pub rules: Vec<String>,
    pub subjects: Vec<String>,
}

/// R2652 — the five `access_control/*` keys, retained in the shape the OPERATOR
/// wrote them.
///
/// # Why the document shape is kept at all
///
/// wz's live ACL slice holds a COMPILED policy whose rules are the expansion of
/// `rules x subjects x policies`, and that expansion is LOSSY: given an expanded
/// rule there is no way back to the rule, subject and policy that produced it.
/// So a write to any one of those three keys cannot be merged into the compiled
/// form — it has to be re-expanded against the current other two, and that needs
/// them kept.
///
/// These five are one unit for a second reason, upstream's: its `init` builds a
/// policy only when rules, subjects AND policies are all present, so naming one
/// while the others are absent yields no rules — which is upstream's answer, not
/// a wz limitation to work around.
#[derive(Debug, Clone, PartialEq)]
pub struct AclConfigInputs {
    /// `access_control/enabled`. Upstream's default is FALSE and its `init`
    /// builds the rule set only when this is true, so a document carrying rules
    /// and not this key enforces nothing — measured against a real zenohd.
    pub enabled: bool,
    /// `access_control/default_permission`, `allow` or `deny`. Assigned by
    /// upstream OUTSIDE the `enabled` guard, so it is read either way.
    ///
    /// Not an `Option`: a silent document RESOLVES this key to `"deny"` on a
    /// real zenohd (measured), so holding `None` would make wz's struct answer
    /// differently from the tree for a file neither of them was given. Whether
    /// the document STATED it is `ZenohConfigIngest::named`'s question, not this
    /// field's.
    pub default_permission: String,
    pub rules: Vec<AclConfigRuleConf>,
    pub subjects: Vec<AclConfigSubjectsConf>,
    pub policies: Vec<AclConfigPolicyConf>,
}

impl Default for AclConfigInputs {
    /// Upstream's resolved defaults for a document that never names the subtree,
    /// measured off a real zenohd rather than read off its schema: `enabled`
    /// false, `default_permission` `"deny"`, and the three lists absent.
    fn default() -> Self {
        Self {
            enabled: false,
            default_permission: String::from("deny"),
            rules: Vec::new(),
            subjects: Vec::new(),
            policies: Vec::new(),
        }
    }
}

/// R2652 — why an `access_control` subtree that PARSED still cannot become a
/// policy.
///
/// ⭐ EVERY VARIANT MIRRORS AN UPSTREAM `bail!`, and none of them mirrors a
/// serde refusal. That split is the whole design: upstream deserializes the
/// subtree with plain `Vec`s and `String` ids, and every cross-entry check —
/// the ids being unique, the ids being non-blank, a policy naming ids that
/// exist — happens later, in `policy_information_point`. A real zenohd
/// therefore STARTS on a document this type refuses, whenever the ACL is
/// disabled, which is why these refusals sit at the apply rather than at the
/// parse. The one precedent this follows is the link-weight reader: a duplicate
/// destination parses and is refused where upstream refuses it, when the
/// network is built.
#[cfg(feature = "access-acl")]
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum AclCompileError {
    /// A rule or subject carries a blank id, or a policy names one.
    ///
    /// `zenoh/src/net/routing/interceptor/authorization.rs`
    /// @ `bail!("Found empty rule id in rules list")`
    BlankId,
    /// Two rules, two subjects or two policies carry one id. Upstream refuses
    /// each of the three separately and with the same reason, so one variant
    /// states the property rather than three stating the site.
    DuplicateId {
        /// The id spelled twice.
        id: String,
    },
    /// A policy names no rules, or no subjects. Upstream's `Vec<String>` lets
    /// this through the parse — see the note at `acl_policies_of`.
    EmptyPolicy {
        /// The policy's position in `policies`, which is how upstream names one
        /// (its `id` is optional).
        index: usize,
    },
    /// A policy names a rule id no rule defines.
    UnknownRule {
        /// The dangling id.
        id: String,
        /// The naming policy's position in `policies`.
        index: usize,
    },
    /// A policy names a subject id no subject defines.
    UnknownSubject {
        /// The dangling id.
        id: String,
        /// The naming policy's position in `policies`.
        index: usize,
    },
    /// A subject names a blank username, which [`wz_access_control::AclUsername`]
    /// makes unrepresentable on a rule and upstream refuses by name.
    BlankUsername {
        /// The subject entry naming it.
        subject: String,
    },
    /// R2698 — a subject names a blank certificate common name, which
    /// [`wz_access_control::AclCertCommonName`] makes unrepresentable on a rule
    /// and upstream refuses by name
    /// (`zenoh/src/net/routing/interceptor/authorization.rs` @
    /// `"Found empty cert_common_name value in subject '{}'",`).
    BlankCertCommonName {
        /// The subject entry naming it.
        subject: String,
    },
    /// A literal this module ACCEPTED at the parse that the engine's vocabulary
    /// does not know — a defect in this reader, not in the document.
    ///
    /// It cannot arise while `acl_literals_match_the_enum` passes: that test
    /// pins [`ACL_MESSAGE_LITERALS`] and [`ACL_PERMISSION_LITERALS`] against the
    /// enums on a build where both are visible. It is a variant rather than an
    /// `unwrap` so the drift surfaces as a refused document instead of a panic
    /// in a running node.
    VocabularyDrift {
        /// The literal with no variant.
        literal: String,
    },
}

/// One sentence per refusal, naming the list and the entry at fault. Read by
/// the config verdict's rows, which take the variant name off `Debug` and this
/// as the message.
#[cfg(feature = "access-acl")]
impl core::fmt::Display for AclCompileError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            AclCompileError::BlankId => {
                write!(f, "access_control names a blank rule, subject or policy id")
            }
            AclCompileError::DuplicateId { id } => write!(
                f,
                "access_control gives the id {id:?} to two entries of one list"
            ),
            AclCompileError::EmptyPolicy { index } => write!(
                f,
                "access_control/policies entry {index} names no rules or no subjects"
            ),
            AclCompileError::UnknownRule { id, index } => write!(
                f,
                "access_control/policies entry {index} names a rule {id:?} no rule defines"
            ),
            AclCompileError::UnknownSubject { id, index } => write!(
                f,
                "access_control/policies entry {index} names a subject {id:?} no subject defines"
            ),
            AclCompileError::BlankUsername { subject } => write!(
                f,
                "access_control/subjects entry {subject:?} names a blank username"
            ),
            AclCompileError::BlankCertCommonName { subject } => write!(
                f,
                "access_control/subjects entry {subject:?} names a blank certificate common name"
            ),
            AclCompileError::VocabularyDrift { literal } => write!(
                f,
                "access_control holds {literal:?}, read by the reader and unknown to the engine"
            ),
        }
    }
}

/// R2652 — compile the retained `access_control/*` inputs into the engine's
/// policy, the way upstream's `PolicyEnforcer::init` compiles the same subtree.
///
/// `Ok(None)` is `enabled: false`, which upstream answers by installing no
/// enforcer at all (`acl_interceptor_factories` builds one only inside
/// `if acl_config.enabled`). It is NOT "an empty policy": an empty policy would
/// still impose `default_permission` on every message.
///
/// # The expansion, and why it is five deep
///
/// One `AclRule` here carries ONE subject zid and ONE flow, so the document's
/// `policies x rules x subjects` join fans out across those two axes as well:
/// a policy naming two rules and a subject listing three zids, with the rules
/// leaving `flows` absent, is 2 x 3 x 2 = 12 rules. The other three subject axes
/// — interfaces, usernames, link protocols — are VECTORS on an `AclRule`, so
/// they are copied rather than expanded. Missing that asymmetry would silently
/// apply only the first zid of a list.
///
/// # `cert_common_names` — HONOURED as of R2698, and every axis now is
///
/// A document narrowing a subject by certificate common name compiles to a rule
/// narrowed the same way: the names land on
/// [`wz_access_control::AclRule`](wz_access_control::AclRule#structfield.cert_common_names)
/// and the enforcer reads the peer's name off the link subject the TLS and QUIC
/// wirings fill in. All five of upstream's subject axes are reachable from a
/// document now, which is what closes this reader's last silent narrowing.
///
/// ⚠ WHAT THIS REPLACED, kept because the shape is worth recognising elsewhere.
/// Until this round an `AclRule` had no certificate axis, and since upstream
/// reads the axes as a CONJUNCTION with an absent axis meaning wildcard,
/// dropping one WIDENS the rule. The reader's answer was asymmetric in the
/// rule's own permission: an `allow` rule naming a certificate was NOT
/// installed, and a `deny` rule was installed with the axis dropped so it denied
/// a superset. That was the right posture for an unrepresentable axis — denying
/// too much is recoverable, allowing too much is not — and it was never a
/// substitute for the axis, which is why it is gone rather than kept as a
/// fallback.
///
/// ⚠ A BLANK name is refused by the document, not silently dropped, exactly as
/// a blank username is: see [`AclCompileError::BlankCertCommonName`].
#[cfg(feature = "access-acl")]
pub fn acl_config_from_inputs(
    inputs: &AclConfigInputs,
) -> Result<Option<wz_access_control::AclConfig>, AclCompileError> {
    let compiled = acl_config_with_origins(inputs)?;
    Ok(compiled.map(|c| c.config))
}

/// Where one compiled rule came from: the document's rule, subject and policy
/// whose join produced it.
///
/// The expansion [`acl_config_from_inputs`] performs is lossy in the compiled
/// form alone, so a caller that has to name the rule that decided a verdict in
/// the operator's own words takes the origins beside the rules.
#[cfg(feature = "access-acl")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AclRuleOrigin {
    /// The `id` of the `access_control/rules` entry.
    pub rule: String,
    /// The `id` of the `access_control/subjects` entry.
    pub subject: String,
    /// The `id` of the `access_control/policies` entry, which upstream leaves
    /// optional.
    pub policy: Option<String>,
    /// The policy's position in `access_control/policies`, which is how a
    /// policy without an id is named (as [`AclCompileError::EmptyPolicy`]
    /// names one).
    pub policy_index: usize,
}

/// A compiled policy and, for each of its rules at the same position, where
/// the rule came from.
#[cfg(feature = "access-acl")]
#[derive(Debug, Clone)]
pub struct CompiledAcl {
    /// What [`acl_config_from_inputs`] returns for the same inputs.
    pub config: wz_access_control::AclConfig,
    /// `origins[i]` is the origin of `config.rules[i]`; the two have one
    /// length.
    pub origins: Vec<AclRuleOrigin>,
}

/// [`acl_config_from_inputs`] with the origin of every compiled rule.
///
/// One compile: [`acl_config_from_inputs`] is this with the origins dropped,
/// so a policy a node enforces and a policy whose verdicts are explained are
/// the same rules in the same order.
#[cfg(feature = "access-acl")]
pub fn acl_config_with_origins(
    inputs: &AclConfigInputs,
) -> Result<Option<CompiledAcl>, AclCompileError> {
    use std::collections::{HashMap, HashSet};
    use wz_access_control::{
        AclCertCommonName, AclConfig, AclFlow, AclMessage, AclRule, AclUsername, Permission,
        SubjectSelector,
    };

    // ⚠ READ OUTSIDE THE `enabled` GUARD upstream, and this order is measured:
    // `PolicyEnforcer::init` assigns `default_permission` before the
    // `if self.acl_enabled` block. Here the guard comes first because a disabled
    // ACL installs nothing for a default to belong to.
    if !inputs.enabled {
        return Ok(None);
    }
    let default_permission =
        Permission::from_upstream_str(&inputs.default_permission).ok_or_else(|| {
            AclCompileError::VocabularyDrift {
                literal: inputs.default_permission.clone(),
            }
        })?;

    let mut rules_by_id: HashMap<&str, &AclConfigRuleConf> = HashMap::new();
    for rule in &inputs.rules {
        if rule.id.trim().is_empty() {
            return Err(AclCompileError::BlankId);
        }
        if rules_by_id.insert(rule.id.as_str(), rule).is_some() {
            return Err(AclCompileError::DuplicateId {
                id: rule.id.clone(),
            });
        }
    }
    let mut subjects_by_id: HashMap<&str, &AclConfigSubjectsConf> = HashMap::new();
    for subject in &inputs.subjects {
        if subject.id.trim().is_empty() {
            return Err(AclCompileError::BlankId);
        }
        if subjects_by_id
            .insert(subject.id.as_str(), subject)
            .is_some()
        {
            return Err(AclCompileError::DuplicateId {
                id: subject.id.clone(),
            });
        }
    }

    let mut policy_ids: HashSet<&str> = HashSet::new();
    let mut out: Vec<AclRule> = Vec::new();
    let mut origins: Vec<AclRuleOrigin> = Vec::new();
    for (index, policy) in inputs.policies.iter().enumerate() {
        if let Some(id) = &policy.id {
            if !policy_ids.insert(id.as_str()) {
                return Err(AclCompileError::DuplicateId { id: id.clone() });
            }
        }
        if policy.rules.is_empty() || policy.subjects.is_empty() {
            return Err(AclCompileError::EmptyPolicy { index });
        }
        // Both id lists are resolved BEFORE any rule is built, so a policy that
        // names one good id and one dangling id contributes nothing rather than
        // half of itself. Upstream validates its subject list up front for the
        // same reason.
        let mut subjects = Vec::with_capacity(policy.subjects.len());
        for id in &policy.subjects {
            if id.trim().is_empty() {
                return Err(AclCompileError::BlankId);
            }
            let subject =
                subjects_by_id
                    .get(id.as_str())
                    .ok_or_else(|| AclCompileError::UnknownSubject {
                        id: id.clone(),
                        index,
                    })?;
            subjects.push(*subject);
        }
        let mut rules = Vec::with_capacity(policy.rules.len());
        for id in &policy.rules {
            if id.trim().is_empty() {
                return Err(AclCompileError::BlankId);
            }
            let rule =
                rules_by_id
                    .get(id.as_str())
                    .ok_or_else(|| AclCompileError::UnknownRule {
                        id: id.clone(),
                        index,
                    })?;
            rules.push(*rule);
        }

        for rule in &rules {
            let permission = Permission::from_upstream_str(&rule.permission).ok_or_else(|| {
                AclCompileError::VocabularyDrift {
                    literal: rule.permission.clone(),
                }
            })?;
            let messages = rule
                .messages
                .iter()
                .map(|m| {
                    AclMessage::from_upstream_str(m)
                        .ok_or_else(|| AclCompileError::VocabularyDrift { literal: m.clone() })
                })
                .collect::<Result<Vec<_>, _>>()?;
            // ABSENT means BOTH directions, which upstream resolves the same way
            // and warns about; an EMPTY list is refused at the parse, so the two
            // cannot be confused here.
            let flows = match &rule.flows {
                None => vec![AclFlow::Ingress, AclFlow::Egress],
                Some(list) => list
                    .iter()
                    .map(|f| {
                        AclFlow::from_upstream_str(f)
                            .ok_or_else(|| AclCompileError::VocabularyDrift { literal: f.clone() })
                    })
                    .collect::<Result<Vec<_>, _>>()?,
            };
            for subject in &subjects {
                // R2698 — the certificate axis is HONOURED now. Until this round
                // an `AclRule` had nowhere to put it, so an allow-rule naming a
                // certificate was dropped and a deny-rule was installed with the
                // axis removed; both are gone, and a rule narrowed by
                // certificate now narrows by certificate.
                let cert_common_names = match &subject.cert_common_names {
                    None => Vec::new(),
                    Some(list) => list
                        .iter()
                        .map(|c| {
                            AclCertCommonName::new(c.clone()).map_err(|_| {
                                AclCompileError::BlankCertCommonName {
                                    subject: subject.id.clone(),
                                }
                            })
                        })
                        .collect::<Result<Vec<_>, _>>()?,
                };
                let usernames = match &subject.usernames {
                    None => Vec::new(),
                    Some(list) => list
                        .iter()
                        .map(|u| {
                            AclUsername::new(u.clone()).map_err(|_| {
                                AclCompileError::BlankUsername {
                                    subject: subject.id.clone(),
                                }
                            })
                        })
                        .collect::<Result<Vec<_>, _>>()?,
                };
                let interfaces = subject.interfaces.clone().unwrap_or_default();
                let link_protocols = subject.link_protocols.clone().unwrap_or_default();
                // An ABSENT zid list is upstream's wildcard, which is ONE rule;
                // a present one is one rule per named peer, because a selector
                // holds a single zid.
                let selectors = match &subject.zids {
                    None => vec![SubjectSelector::Any],
                    Some(list) => list.iter().copied().map(SubjectSelector::Zid).collect(),
                };
                for selector in selectors {
                    for flow in &flows {
                        out.push(AclRule {
                            subject: selector,
                            key_exprs: rule.key_exprs.clone(),
                            messages: messages.clone(),
                            flow: *flow,
                            link_protocols: link_protocols.clone(),
                            interfaces: interfaces.clone(),
                            usernames: usernames.clone(),
                            cert_common_names: cert_common_names.clone(),
                            permission,
                        });
                        origins.push(AclRuleOrigin {
                            rule: rule.id.clone(),
                            subject: subject.id.clone(),
                            policy: policy.id.clone(),
                            policy_index: index,
                        });
                    }
                }
            }
        }
    }

    Ok(Some(CompiledAcl {
        config: AclConfig {
            default_permission,
            rules: out,
        },
        origins,
    }))
}

/// R2652 — the first key wz KNOWS and deliberately does not honour, skipping
/// any the caller excludes.
///
/// # Why it lives here rather than beside its caller
///
/// Its caller is a test in `config.rs` that needs a key with ONE classification
/// — known, unhonoured, and not runtime-mutable — so that a three-way refusal
/// test has a fixture per refusal. It cannot read the list from there:
/// `scripts/lib/unhonoured_kind_evidence_gate.py` drops any file whose CODE
/// names an `UNHONOURED_*` constant, on the ground that such a file gets its
/// keys FROM the list rather than citing them, and a file dropped that way stops
/// providing the citations the gate grades. This module DEFINES the lists and is
/// excluded already, so the scan is free here and destructive one file over.
///
/// # Why it is derived at all
///
/// Three tests wanted such a key and all three spelled `downsampling`. R2651
/// honoured it, which made two of them red and the third VACUOUS — it only
/// asserts that two halves agree, and they went on agreeing about a different
/// refusal. A literal here is a classification, and this tree moves that
/// partition most rounds.
/// ⚠ Gated on its CALLER's condition, not on `test` alone. The caller is a
/// `config.rs` test needing both an admin hat and this reader; a `test` gate
/// compiles this into a `zenoh-config`-only leg where nothing calls it, and this
/// crate denies dead code. Gate 2h names that leg, and found this twice in one
/// round — once for the caller, once for the callee.
#[cfg(all(test, feature = "zenoh-config", feature = "adminspace-core"))]
pub(crate) fn first_unhonoured_key_outside(exclude: &[&str]) -> &'static str {
    UNHONOURED_UPSTREAM_CONFIG_KEYS
        .iter()
        .copied()
        .find(|key| !exclude.contains(key))
        .expect(
            "the unhonoured surface is never empty -- wz models a subset of \
             zenoh's config and this list is the rest of it",
        )
}

/// An optional subject axis: ABSENT is a wildcard, an EMPTY list is refused.
///
/// Upstream says so in its own words -- "a subject property cannot be an empty
/// list" -- so the two are different documents and only one of them is valid.
#[cfg(feature = "access-acl")]
fn optional_axis_of(
    value: &Json5Value,
    path: &'static str,
    expected: &'static str,
    allowed: Option<&[&str]>,
) -> Result<Option<Vec<String>>, ConfigIngestError> {
    let list = match allowed {
        Some(set) => enum_list_of(value, path, expected, set)?,
        None => string_list_of(value, path, expected)?,
    };
    if list.is_empty() {
        return Err(ConfigIngestError::WrongType { path, expected });
    }
    Ok(Some(list))
}

/// R2652 — `access_control/rules` as a list of [`AclConfigRuleConf`].
#[cfg(feature = "access-acl")]
fn acl_rules_of(
    value: &Json5Value,
    path: &'static str,
) -> Result<Vec<AclConfigRuleConf>, ConfigIngestError> {
    const SHAPE: &str = "a list of { id, key_exprs: [..], messages: [..], \
                         permission: allow|deny, flows? }";
    let Json5Value::Array(items) = value else {
        return Err(ConfigIngestError::WrongType {
            path,
            expected: SHAPE,
        });
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let Json5Value::Object(fields) = item else {
            return Err(ConfigIngestError::WrongType {
                path,
                expected: SHAPE,
            });
        };
        let (mut id, mut permission) = (None, None);
        let mut rule = AclConfigRuleConf {
            id: String::new(),
            key_exprs: Vec::new(),
            messages: Vec::new(),
            flows: None,
            permission: String::new(),
        };
        for (key, field) in fields {
            match key.as_str() {
                "id" => id = Some(want_text(field, path, SHAPE)?),
                "key_exprs" => rule.key_exprs = string_list_of(field, path, SHAPE)?,
                "messages" => {
                    rule.messages = enum_list_of(field, path, SHAPE, ACL_MESSAGE_LITERALS)?
                }
                "flows" => {
                    rule.flows =
                        optional_axis_of(field, path, SHAPE, Some(INTERCEPTOR_FLOW_LITERALS))?
                }
                "permission" => {
                    let text = want_text(field, path, SHAPE)?;
                    if !ACL_PERMISSION_LITERALS.contains(&text.as_str()) {
                        return Err(ConfigIngestError::WrongType {
                            path,
                            expected: SHAPE,
                        });
                    }
                    permission = Some(text);
                }
                _ => {
                    return Err(ConfigIngestError::WrongType {
                        path,
                        expected: SHAPE,
                    })
                }
            }
        }
        // `id`, `key_exprs`, `messages` and `permission` are all required
        // upstream, the last three as non-empty lists or a plain enum.
        let (Some(id), Some(permission)) = (id, permission) else {
            return Err(ConfigIngestError::WrongType {
                path,
                expected: SHAPE,
            });
        };
        if rule.key_exprs.is_empty() || rule.messages.is_empty() {
            return Err(ConfigIngestError::WrongType {
                path,
                expected: SHAPE,
            });
        }
        rule.id = id;
        rule.permission = permission;
        out.push(rule);
    }
    Ok(out)
}

/// R2652 — `access_control/subjects` as a list of [`AclConfigSubjectsConf`].
#[cfg(feature = "access-acl")]
fn acl_subjects_of(
    value: &Json5Value,
    path: &'static str,
) -> Result<Vec<AclConfigSubjectsConf>, ConfigIngestError> {
    const SHAPE: &str = "a list of { id, interfaces?, cert_common_names?, \
                         usernames?, link_protocols?, zids? }";
    let Json5Value::Array(items) = value else {
        return Err(ConfigIngestError::WrongType {
            path,
            expected: SHAPE,
        });
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let Json5Value::Object(fields) = item else {
            return Err(ConfigIngestError::WrongType {
                path,
                expected: SHAPE,
            });
        };
        let mut id = None;
        let mut subj = AclConfigSubjectsConf {
            id: String::new(),
            interfaces: None,
            cert_common_names: None,
            usernames: None,
            link_protocols: None,
            zids: None,
        };
        for (key, field) in fields {
            match key.as_str() {
                "id" => id = Some(want_text(field, path, SHAPE)?),
                "interfaces" => subj.interfaces = optional_axis_of(field, path, SHAPE, None)?,
                // RECOGNISED here precisely because wz cannot carry it onto a
                // rule. Leaving it to the catch-all would refuse a document a
                // real zenohd starts on, which is stricter than the acceptance
                // boundary this reader is held to; what happens to a rule that
                // names it is decided at expansion, not by pretending the
                // document is malformed.
                "cert_common_names" => {
                    subj.cert_common_names = optional_axis_of(field, path, SHAPE, None)?
                }
                "usernames" => subj.usernames = optional_axis_of(field, path, SHAPE, None)?,
                "link_protocols" => {
                    subj.link_protocols = match optional_axis_of(field, path, SHAPE, None)? {
                        Some(names) => Some(
                            names
                                .iter()
                                .map(|n| InterceptorLink::from_upstream_str(n))
                                .collect::<Option<Vec<_>>>()
                                .ok_or(ConfigIngestError::WrongType {
                                    path,
                                    expected: SHAPE,
                                })?,
                        ),
                        None => None,
                    };
                }
                // The zid alphabet is `zenoh_hex_to_zid`'s, the one the weights
                // reader already answers to, so a document cannot spell a peer
                // one way for weights and another way for an ACL subject.
                "zids" => {
                    subj.zids = match optional_axis_of(field, path, SHAPE, None)? {
                        Some(texts) => {
                            let mut zids = Vec::with_capacity(texts.len());
                            for text in &texts {
                                let bytes = zenoh_hex_to_zid(text).ok_or_else(|| {
                                    ConfigIngestError::MalformedZid {
                                        path,
                                        value: text.clone(),
                                    }
                                })?;
                                zids.push(Zid::from_slice(&bytes));
                            }
                            Some(zids)
                        }
                        None => None,
                    };
                }
                _ => {
                    return Err(ConfigIngestError::WrongType {
                        path,
                        expected: SHAPE,
                    })
                }
            }
        }
        let Some(id) = id else {
            return Err(ConfigIngestError::WrongType {
                path,
                expected: SHAPE,
            });
        };
        subj.id = id;
        out.push(subj);
    }
    Ok(out)
}

/// R2652 — `access_control/policies` as a list of [`AclConfigPolicyConf`].
#[cfg(feature = "access-acl")]
fn acl_policies_of(
    value: &Json5Value,
    path: &'static str,
) -> Result<Vec<AclConfigPolicyConf>, ConfigIngestError> {
    const SHAPE: &str = "a list of { rules: [id..], subjects: [id..], id? }";
    let Json5Value::Array(items) = value else {
        return Err(ConfigIngestError::WrongType {
            path,
            expected: SHAPE,
        });
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let Json5Value::Object(fields) = item else {
            return Err(ConfigIngestError::WrongType {
                path,
                expected: SHAPE,
            });
        };
        let mut policy = AclConfigPolicyConf {
            id: None,
            rules: Vec::new(),
            subjects: Vec::new(),
        };
        for (key, field) in fields {
            match key.as_str() {
                "id" => policy.id = Some(want_text(field, path, SHAPE)?),
                "rules" => policy.rules = string_list_of(field, path, SHAPE)?,
                "subjects" => policy.subjects = string_list_of(field, path, SHAPE)?,
                _ => {
                    return Err(ConfigIngestError::WrongType {
                        path,
                        expected: SHAPE,
                    })
                }
            }
        }
        // ⛔ AN EMPTY `rules` OR `subjects` LIST IS NOT REFUSED HERE, and the
        // omission is deliberate: upstream types both `Vec<String>` (not
        // `NEVec`), so its deserializer ACCEPTS the document and its
        // `policy_information_point` is what refuses it — "Policy #{} is
        // malformed: empty subjects or rules list". A real zenohd therefore
        // starts on such a document whenever the ACL is disabled, and a parse
        // refusal here would be stricter than the acceptance boundary this
        // reader is held to. See [`AclCompileError::EmptyPolicy`], which is
        // where the refusal lives instead.
        out.push(policy);
    }
    Ok(out)
}

/// One JSON5 string, or `WrongType`. The access control's reader is its only caller.
#[cfg(feature = "access-acl")]
fn want_text(
    value: &Json5Value,
    path: &'static str,
    expected: &'static str,
) -> Result<String, ConfigIngestError> {
    match value {
        Json5Value::String(text) => Ok(text.clone()),
        _ => Err(ConfigIngestError::WrongType { path, expected }),
    }
}

/// R2650 — the message kinds `downsampling` and `low_pass_filter` accept.
///
/// FOUR, and they are NOT `AclMessage`'s nine. Upstream types both interceptor
/// keys' `messages` as `DataMessage` (`commons/zenoh-config/src/lib.rs`
/// @ `pub enum DataMessage`) and the ACL's as `AclMessage`, so a reader that
/// reused the wider set here would ACCEPT a document a real zenohd refuses -- looser than
/// upstream, which the fixture lane cannot catch because it only ever drives
/// documents zenohd starts on.
pub const DATA_MESSAGE_LITERALS: &[&str] = &["put", "delete", "query", "reply"];

/// R2650 — the two flow directions, upstream's `InterceptorFlow` spelling.
pub const INTERCEPTOR_FLOW_LITERALS: &[&str] = &["egress", "ingress"];

/// R2650 — one `low_pass_filter[]` entry as the OPERATOR's document spells it.
///
/// # Why this is not [`crate::interceptor::low_pass::LowPassRule`]
///
/// That type is doubly feature-gated -- its module is `routing-peer` and the
/// type is `access-quota` -- and [`ZenohNodeConfig`]'s fields are
/// feature-INDEPENDENT: the emitter and the validators carry them in every
/// build. The READ of the key is the `access-quota` capability's
/// ([`CAPABILITY_HONOURED_KEYS`]), and a build with it reads the same document
/// to the same values whatever else it was made with. The conversion happens in
/// `apply_one_key`'s arm, which already carries those gates.
///
/// The trick that lets `router_transport_weights` name a foreign type does not
/// reach here: `zenoh-config` pulls `dep:wz-routing-graph` so that one is always
/// available, but the interceptor types are behind a FEATURE of this same crate,
/// and making the config reader imply the whole peer plane would be a far larger
/// claim than reading a key.
///
/// Literals rather than enums, and it is the honest shape: this struct is an
/// ECHO OF THE DOCUMENT, which `to_json5` re-emits verbatim. They are still
/// VALIDATED at parse, against the sets above, so wz refuses exactly what
/// upstream's `deny_unknown_fields` + enum deserialization refuses.
#[derive(Debug, Clone, PartialEq)]
pub struct LowPassFilterConf {
    /// Optional operator label. Upstream carries it for diagnostics and wz has
    /// nowhere to apply it; kept so the re-emit is the document that was read.
    pub id: Option<String>,
    /// NIC names this filter narrows to. Empty = every interface, which is
    /// upstream's `None`.
    pub interfaces: Vec<String>,
    /// Link protocols this filter narrows to. Empty = every transport.
    pub link_protocols: Vec<String>,
    /// Flows this filter applies on. Empty = both, upstream's `None`.
    pub flows: Vec<String>,
    /// Message kinds filtered. Upstream types this `NEVec`, so an EMPTY list is
    /// a refusal rather than a wildcard.
    pub messages: Vec<String>,
    /// Key expressions filtered. `NEVec` upstream, so likewise non-empty.
    pub key_exprs: Vec<String>,
    /// Inclusive max size of serialized payload + attachment.
    pub size_limit: u64,
}

/// Every string in `value`, or `WrongType` naming `expected`.
fn string_list_of(
    value: &Json5Value,
    path: &'static str,
    expected: &'static str,
) -> Result<Vec<String>, ConfigIngestError> {
    let Json5Value::Array(items) = value else {
        return Err(ConfigIngestError::WrongType { path, expected });
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let Json5Value::String(text) = item else {
            return Err(ConfigIngestError::WrongType { path, expected });
        };
        out.push(text.clone());
    }
    Ok(out)
}

/// A list of key expressions, each checked as upstream's `OwnedKeyExpr` checks it: a member that
/// is not one refuses the document by the key.
#[cfg(feature = "keyexpr-includes")]
fn keyexpr_list_of(
    value: &Json5Value,
    path: &'static str,
) -> Result<Vec<String>, ConfigIngestError> {
    const EXPECTED: &str = "a list of key expressions";
    let keys = string_list_of(value, path, EXPECTED)?;
    if keys
        .iter()
        .any(|key| wz_session_core::keyexpr_canon::validate_keyexpr(key).is_err())
    {
        return Err(ConfigIngestError::WrongType {
            path,
            expected: EXPECTED,
        });
    }
    Ok(keys)
}

/// `stats/filters`: a list of `{ key: "<keyexpr>" }`, as upstream's filter type reads it
/// (`commons/zenoh-config/src/lib.rs` @ `pub struct StatsFilterConfig {`): `key` is required and
/// a key expression, and a field it does not know is not refused, the struct naming no
/// `deny_unknown_fields`. More filters than a transport counts under is refused by the key.
#[cfg(feature = "transport-stats")]
fn stats_filters_of(value: &Json5Value) -> Result<Vec<String>, ConfigIngestError> {
    const PATH: &str = "stats/filters";
    let refused = || ConfigIngestError::WrongType {
        path: PATH,
        expected: "a list of { key: \"<keyexpr>\" }",
    };
    let Json5Value::Array(items) = value else {
        return Err(refused());
    };
    let mut keys = Vec::with_capacity(items.len());
    for item in items {
        // A member that is not an object has no `key` to get.
        let Some(Json5Value::String(key)) = item.get("key") else {
            return Err(refused());
        };
        if wz_session_core::keyexpr_canon::validate_keyexpr(key).is_err() {
            return Err(refused());
        }
        keys.push(key.clone());
    }
    if keys.len() > wz_session_core::stats::StatsKeyMatch::CAPACITY {
        return Err(ConfigIngestError::OutOfRange {
            path: PATH,
            value: format!("{} filters", keys.len()),
        });
    }
    Ok(keys)
}

/// The same, refusing any member outside `allowed`.
///
/// This is where wz stays exactly as strict as upstream rather than more
/// permissive: upstream deserializes these into enums, so an unknown literal is
/// a parse error there and must be one here.
///
/// The interceptor keys' readers are its callers, each compiled with its capability.
#[cfg(any(
    feature = "access-acl",
    feature = "access-downsampling",
    feature = "access-quota",
    feature = "access-qos-overwrite"
))]
fn enum_list_of(
    value: &Json5Value,
    path: &'static str,
    expected: &'static str,
    allowed: &[&str],
) -> Result<Vec<String>, ConfigIngestError> {
    let out = string_list_of(value, path, expected)?;
    if out.iter().any(|m| !allowed.contains(&m.as_str())) {
        return Err(ConfigIngestError::WrongType { path, expected });
    }
    Ok(out)
}

/// R2650 — `low_pass_filter` as a list of [`LowPassFilterConf`].
#[cfg(feature = "access-quota")]
fn low_pass_filters_of(
    value: &Json5Value,
    path: &'static str,
) -> Result<Vec<LowPassFilterConf>, ConfigIngestError> {
    const SHAPE: &str = "a list of { messages: [put|delete|query|reply], \
                         key_exprs: [\"<keyexpr>\"], size_limit: <bytes>, \
                         id?, interfaces?, link_protocols?, flows? }";
    let Json5Value::Array(items) = value else {
        return Err(ConfigIngestError::WrongType {
            path,
            expected: SHAPE,
        });
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let Json5Value::Object(fields) = item else {
            return Err(ConfigIngestError::WrongType {
                path,
                expected: SHAPE,
            });
        };
        let mut conf = LowPassFilterConf {
            id: None,
            interfaces: Vec::new(),
            link_protocols: Vec::new(),
            flows: Vec::new(),
            messages: Vec::new(),
            key_exprs: Vec::new(),
            size_limit: 0,
        };
        let mut saw_size = false;
        for (key, field) in fields {
            match key.as_str() {
                "id" => {
                    let Json5Value::String(text) = field else {
                        return Err(ConfigIngestError::WrongType {
                            path,
                            expected: SHAPE,
                        });
                    };
                    conf.id = Some(text.clone());
                }
                "interfaces" => conf.interfaces = string_list_of(field, path, SHAPE)?,
                // Validated against the LINK vocabulary, not merely shaped: this
                // axis deserializes into an enum upstream, so an unknown protocol
                // is a parse error there and must be one here. Checking it at
                // parse also makes the `apply_one_key` arm's conversion total.
                "link_protocols" => {
                    let names = string_list_of(field, path, SHAPE)?;
                    if names.iter().any(|n| {
                        wz_session_core::link::InterceptorLink::from_upstream_str(n).is_none()
                    }) {
                        return Err(ConfigIngestError::WrongType {
                            path,
                            expected: SHAPE,
                        });
                    }
                    conf.link_protocols = names;
                }
                "flows" => {
                    conf.flows = enum_list_of(field, path, SHAPE, INTERCEPTOR_FLOW_LITERALS)?
                }
                "messages" => {
                    conf.messages = enum_list_of(field, path, SHAPE, DATA_MESSAGE_LITERALS)?
                }
                "key_exprs" => conf.key_exprs = string_list_of(field, path, SHAPE)?,
                "size_limit" => {
                    // `Number`, never `String`: a QUOTED size is a type error
                    // rather than a range error, the same judgement the weights
                    // parser records below — upstream's own commented example
                    // shows the quoted spelling and a real zenohd refuses it.
                    let Json5Value::Number(text) = field else {
                        return Err(ConfigIngestError::WrongType {
                            path,
                            expected: SHAPE,
                        });
                    };
                    let Some(n) = number_as_u64(text) else {
                        return Err(ConfigIngestError::WrongType {
                            path,
                            expected: SHAPE,
                        });
                    };
                    conf.size_limit = n;
                    saw_size = true;
                }
                // Upstream's `LowPassFilterConf` carries `deny_unknown_fields`,
                // so refusing an unknown field is upstream-CONSISTENT and not a
                // stricter boundary. The catch-all stays; what must not happen
                // is failing to know a field upstream knows.
                _ => {
                    return Err(ConfigIngestError::WrongType {
                        path,
                        expected: SHAPE,
                    })
                }
            }
        }
        // `NEVec` upstream: absent or empty is a refusal, not a wildcard.
        if conf.messages.is_empty() || conf.key_exprs.is_empty() || !saw_size {
            return Err(ConfigIngestError::WrongType {
                path,
                expected: SHAPE,
            });
        }
        out.push(conf);
    }
    Ok(out)
}

/// The message kinds a `qos/network` item may name. THREE, and not [`DATA_MESSAGE_LITERALS`]'s
/// four: upstream types the key's `messages` as `QosOverwriteMessage`, which has no `reply`.
pub const QOS_OVERWRITE_MESSAGE_LITERALS: &[&str] = &["put", "delete", "query"];

/// The priorities a `qos/network` item spells by name (`PriorityConf`): the seven application
/// bands, without `control`.
pub const QOS_PRIORITY_LITERALS: &[(&str, Priority)] = &[
    ("real_time", Priority::RealTime),
    ("interactive_high", Priority::InteractiveHigh),
    ("interactive_low", Priority::InteractiveLow),
    ("data_high", Priority::DataHigh),
    ("data", Priority::Data),
    ("data_low", Priority::DataLow),
    ("background", Priority::Background),
];

/// The congestion controls a `qos/network` item spells (`CongestionControlConf`).
pub const QOS_CONGESTION_LITERALS: &[(&str, CongestionControl)] = &[
    ("drop", CongestionControl::Drop),
    ("block", CongestionControl::Block),
    ("block_first", CongestionControl::BlockFirst),
];

/// How a `qos/network` item sets the priority (`PriorityUpdateConf`): a band by name, or a signed
/// number of bands to move by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QosNetworkPriority {
    /// `priority: "real_time"`.
    Band(Priority),
    /// `priority: 2` or `priority: -2`, within `-7..=7`.
    Shift(i8),
}

/// What a `qos/network` item sets (`QosOverwrites`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct QosNetworkOverwrite {
    /// The priority to set, or to shift by.
    pub priority: Option<QosNetworkPriority>,
    /// The congestion control to set.
    pub congestion_control: Option<CongestionControl>,
    /// The express flag to set.
    pub express: Option<bool>,
}

/// The QoS a message must carry for a `qos/network` item to select it (`QosFilter`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct QosNetworkFilter {
    /// The priority the message carries.
    pub priority: Option<Priority>,
    /// The congestion control the message carries.
    pub congestion_control: Option<CongestionControl>,
    /// The express flag the message carries.
    pub express: Option<bool>,
    /// The reliability of the frame it rides: `true` for `reliable`, `false` for `best_effort`.
    pub reliable: Option<bool>,
}

/// One `qos/network[]` entry as the OPERATOR's document spells it, with each literal already
/// checked against the vocabulary upstream deserializes it into.
///
/// An echo of the document, for the reason [`LowPassFilterConf`] is one: this struct is feature-
/// independent and the rule it becomes (`interceptor::qos_overwrite::QosOverwriteRule`) is not.
/// The compile is `interceptor::document::qos_overwrite_rules`.
///
/// A list that upstream types `NEVec` is `Some(non-empty)` or `None` here: an empty list in the
/// document is refused when it is read, so no value of this type holds one.
#[derive(Debug, Clone, PartialEq)]
pub struct QosNetworkItemConf {
    /// Optional operator label. Upstream refuses two items with one id when it builds the
    /// interceptors (`Invalid Qos Overwrite config: id '..' is repeated`); the API layer that
    /// opens a session makes that check, as it does for the other interceptor lists.
    pub id: Option<String>,
    /// The peers the item governs.
    pub zids: Option<Vec<Zid>>,
    /// The NIC names the item governs.
    pub interfaces: Option<Vec<String>>,
    /// The link protocols the item governs.
    pub link_protocols: Option<Vec<InterceptorLink>>,
    /// The message kinds the item governs; never empty.
    pub messages: Vec<String>,
    /// The key expressions the item governs, or every key.
    pub key_exprs: Option<Vec<String>>,
    /// What the item sets.
    pub overwrite: QosNetworkOverwrite,
    /// The flows the item applies on, or both.
    pub flows: Option<Vec<String>>,
    /// The QoS a message must carry to be selected.
    pub qos: Option<QosNetworkFilter>,
    /// The inclusive payload-size range selected, as `(start, end)` with either bound left out.
    pub payload_size: Option<(Option<u64>, Option<u64>)>,
}

/// How the shared-memory subsystem of the process is made (`transport/shared_memory/mode`,
/// upstream's `ShmInitMode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ShmInitMode {
    /// `lazy`: at the first buffer the process allocates or receives. Upstream's default.
    #[default]
    Lazy,
    /// `init`: when a session opens, so that the first buffer pays nothing for it.
    Init,
}

/// The spellings of [`ShmInitMode`], upstream's `#[serde(rename_all = "snake_case")]`.
pub const SHM_INIT_MODE_LITERALS: &[(&str, ShmInitMode)] =
    &[("init", ShmInitMode::Init), ("lazy", ShmInitMode::Lazy)];

/// The destinations a `qos/publication` item spells (`PublisherLocalityConf`).
pub const PUBLICATION_DESTINATION_LITERALS: &[(&str, Locality)] = &[
    ("session_local", Locality::SessionLocal),
    ("remote", Locality::Remote),
    ("any", Locality::Any),
];

/// What a `qos/publication` item sets on the publications of its keys (`PublisherQoSConfig`):
/// each field stated replaces what the publication states, and a field left `None` leaves it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PublicationQosConf {
    /// The congestion control, one of [`QOS_CONGESTION_LITERALS`].
    pub congestion_control: Option<CongestionControl>,
    /// The priority, one of [`QOS_PRIORITY_LITERALS`].
    pub priority: Option<Priority>,
    /// The express flag.
    pub express: Option<bool>,
    /// The reliability: `true` for `reliable`, `false` for `best_effort`.
    pub reliable: Option<bool>,
    /// The destinations the publication may reach, one of
    /// [`PUBLICATION_DESTINATION_LITERALS`].
    pub allowed_destination: Option<Locality>,
}

/// One `qos/publication[]` entry as the document spells it (`PublisherQoSConf`): the key
/// expressions it governs and what it sets on them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicationQosItemConf {
    /// The key expressions the item governs, each validated; possibly empty, as upstream's is a
    /// plain list.
    pub key_exprs: Vec<String>,
    /// What the item sets.
    pub config: PublicationQosConf,
}

/// The literal `value` spells in `table`, `None` for a `null` (an option upstream leaves unset),
/// and `WrongType` naming `expected` for anything else.
fn optional_literal<T: Copy>(
    value: &Json5Value,
    table: &[(&str, T)],
    path: &'static str,
    expected: &'static str,
) -> Result<Option<T>, ConfigIngestError> {
    match value {
        Json5Value::Null => Ok(None),
        Json5Value::String(text) => table
            .iter()
            .find(|(name, _)| name == text)
            .map(|(_, literal)| Some(*literal))
            .ok_or(ConfigIngestError::WrongType { path, expected }),
        _ => Err(ConfigIngestError::WrongType { path, expected }),
    }
}

/// `qos/publication` as a list of [`PublicationQosItemConf`].
///
/// Exactly as strict as upstream's deserialization and no stricter: an item needs `key_exprs`
/// and `config`, each key expression must be one, and each setting must be a value its enum
/// has; neither the item nor its `config` refuses a field it does not know, because neither
/// carries `deny_unknown_fields` upstream (`commons/zenoh-config/src/qos.rs` @
/// `pub(crate) struct PublisherQoSConf {`).
fn publication_qos_items_of(
    value: &Json5Value,
    path: &'static str,
) -> Result<Vec<PublicationQosItemConf>, ConfigIngestError> {
    const SHAPE: &str = "a list of { key_exprs: [\"<keyexpr>\"], config: { congestion_control?: \
                         drop|block|block_first, priority?: <name>, express?: bool, \
                         reliability?: best_effort|reliable, allowed_destination?: \
                         session_local|remote|any } }";
    let bad = || ConfigIngestError::WrongType {
        path,
        expected: SHAPE,
    };
    let Json5Value::Array(items) = value else {
        return Err(bad());
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let Json5Value::Object(fields) = item else {
            return Err(bad());
        };
        let mut key_exprs = None;
        let mut config = None;
        for (key, field) in fields {
            match key.as_str() {
                "key_exprs" => {
                    let list = string_list_of(field, path, SHAPE)?;
                    if list
                        .iter()
                        .any(|text| wz_session_core::keyexpr_canon::validate_keyexpr(text).is_err())
                    {
                        return Err(bad());
                    }
                    key_exprs = Some(list);
                }
                "config" => config = Some(publication_qos_conf_of(field, path, SHAPE)?),
                _ => {}
            }
        }
        let (Some(key_exprs), Some(config)) = (key_exprs, config) else {
            return Err(bad());
        };
        out.push(PublicationQosItemConf { key_exprs, config });
    }
    Ok(out)
}

/// The `config` of one `qos/publication` item.
fn publication_qos_conf_of(
    value: &Json5Value,
    path: &'static str,
    shape: &'static str,
) -> Result<PublicationQosConf, ConfigIngestError> {
    let Json5Value::Object(fields) = value else {
        return Err(ConfigIngestError::WrongType {
            path,
            expected: shape,
        });
    };
    let mut conf = PublicationQosConf::default();
    for (name, setting) in fields {
        match name.as_str() {
            "congestion_control" => {
                conf.congestion_control =
                    optional_literal(setting, QOS_CONGESTION_LITERALS, path, shape)?;
            }
            "priority" => {
                conf.priority = optional_literal(setting, QOS_PRIORITY_LITERALS, path, shape)?;
            }
            "express" => {
                conf.express = match setting {
                    Json5Value::Null => None,
                    other => Some(bool_of(other, path)?),
                };
            }
            "reliability" => {
                conf.reliable = optional_literal(
                    setting,
                    &[("best_effort", false), ("reliable", true)],
                    path,
                    shape,
                )?;
            }
            "allowed_destination" => {
                conf.allowed_destination =
                    optional_literal(setting, PUBLICATION_DESTINATION_LITERALS, path, shape)?;
            }
            _ => {}
        }
    }
    Ok(conf)
}

/// `transport/shared_memory/transport_optimization/messages`: every member one of
/// [`DATA_MESSAGE_LITERALS`], as upstream's `Vec<DataMessage>`, and an empty list allowed.
fn data_messages_of(
    value: &Json5Value,
    path: &'static str,
) -> Result<Vec<String>, ConfigIngestError> {
    const SHAPE: &str = "a list of put|delete|query|reply";
    let list = string_list_of(value, path, SHAPE)?;
    if list
        .iter()
        .any(|message| !DATA_MESSAGE_LITERALS.contains(&message.as_str()))
    {
        return Err(ConfigIngestError::WrongType {
            path,
            expected: SHAPE,
        });
    }
    Ok(list)
}

/// `"a..b"`, `"a.."`, `"..b"` or `".."`: an inclusive range of sizes whose bounds may each be
/// left out. Upstream's `ConfRange` reads it the same way, and refuses a text without `..` and a
/// bound that is not an unsigned integer.
#[cfg(feature = "access-qos-overwrite")]
fn payload_range_of(text: &str) -> Option<(Option<u64>, Option<u64>)> {
    let (start, end) = text.split_once("..")?;
    let bound = |b: &str| -> Option<Option<u64>> {
        if b.is_empty() {
            Some(None)
        } else {
            b.parse::<u64>().ok().map(Some)
        }
    };
    Some((bound(start)?, bound(end)?))
}

/// The literal `value` spells in `table`, or `None`.
#[cfg(feature = "access-qos-overwrite")]
fn literal_in<T: Copy>(value: &Json5Value, table: &[(&str, T)]) -> Option<T> {
    let Json5Value::String(text) = value else {
        return None;
    };
    table.iter().find(|(name, _)| name == text).map(|(_, v)| *v)
}

/// `qos/network` as a list of [`QosNetworkItemConf`].
#[cfg(feature = "access-qos-overwrite")]
fn qos_network_items_of(
    value: &Json5Value,
    path: &'static str,
) -> Result<Vec<QosNetworkItemConf>, ConfigIngestError> {
    const SHAPE: &str = "a list of { messages: [put|delete|query], \
                         overwrite: { priority?: <name>|<-7..7>, congestion_control?: \
                         drop|block|block_first, express?: bool }, id?, zids?, interfaces?, \
                         link_protocols?, key_exprs?, flows?, qos?: { priority?, \
                         congestion_control?, express?, reliability? }, payload_size?: \"a..b\" }";
    let bad = || ConfigIngestError::WrongType {
        path,
        expected: SHAPE,
    };
    // An optional list that upstream types `NEVec`: absent is `None`, present and empty is refused.
    let non_empty = |field: &Json5Value| -> Result<Vec<String>, ConfigIngestError> {
        let list = string_list_of(field, path, SHAPE)?;
        if list.is_empty() {
            return Err(bad());
        }
        Ok(list)
    };
    let Json5Value::Array(items) = value else {
        return Err(bad());
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let Json5Value::Object(fields) = item else {
            return Err(bad());
        };
        let mut conf = QosNetworkItemConf {
            id: None,
            zids: None,
            interfaces: None,
            link_protocols: None,
            messages: Vec::new(),
            key_exprs: None,
            overwrite: QosNetworkOverwrite::default(),
            flows: None,
            qos: None,
            payload_size: None,
        };
        let mut saw_overwrite = false;
        for (key, field) in fields {
            match key.as_str() {
                "id" => {
                    let Json5Value::String(text) = field else {
                        return Err(bad());
                    };
                    conf.id = Some(text.clone());
                }
                "zids" => {
                    let mut zids = Vec::new();
                    for text in non_empty(field)? {
                        let bytes = zenoh_hex_to_zid(&text).ok_or_else(|| {
                            ConfigIngestError::MalformedZid {
                                path,
                                value: text.clone(),
                            }
                        })?;
                        zids.push(Zid::from_slice(&bytes));
                    }
                    conf.zids = Some(zids);
                }
                "interfaces" => conf.interfaces = Some(non_empty(field)?),
                "link_protocols" => {
                    conf.link_protocols = Some(
                        non_empty(field)?
                            .iter()
                            .map(|n| InterceptorLink::from_upstream_str(n))
                            .collect::<Option<Vec<_>>>()
                            .ok_or_else(bad)?,
                    );
                }
                "messages" => {
                    let kinds = enum_list_of(field, path, SHAPE, QOS_OVERWRITE_MESSAGE_LITERALS)?;
                    if kinds.is_empty() {
                        return Err(bad());
                    }
                    conf.messages = kinds;
                }
                "key_exprs" => conf.key_exprs = Some(non_empty(field)?),
                "flows" => {
                    let flows = enum_list_of(field, path, SHAPE, INTERCEPTOR_FLOW_LITERALS)?;
                    if flows.is_empty() {
                        return Err(bad());
                    }
                    conf.flows = Some(flows);
                }
                // `QosOverwrites` and `QosFilter` carry no `deny_unknown_fields` upstream, so a
                // field they do not know is ignored there and is here; only the item itself
                // refuses one (the catch-all below).
                "overwrite" => {
                    let Json5Value::Object(set) = field else {
                        return Err(bad());
                    };
                    for (name, setting) in set {
                        match name.as_str() {
                            "priority" => {
                                conf.overwrite.priority = Some(match setting {
                                    Json5Value::String(_) => QosNetworkPriority::Band(
                                        literal_in(setting, QOS_PRIORITY_LITERALS)
                                            .ok_or_else(bad)?,
                                    ),
                                    Json5Value::Number(text) => {
                                        let by: i64 = text.parse().map_err(|_| bad())?;
                                        if !(-7..=7).contains(&by) {
                                            return Err(bad());
                                        }
                                        QosNetworkPriority::Shift(by as i8)
                                    }
                                    _ => return Err(bad()),
                                });
                            }
                            "congestion_control" => {
                                conf.overwrite.congestion_control = Some(
                                    literal_in(setting, QOS_CONGESTION_LITERALS).ok_or_else(bad)?,
                                );
                            }
                            "express" => {
                                let Json5Value::Bool(express) = setting else {
                                    return Err(bad());
                                };
                                conf.overwrite.express = Some(*express);
                            }
                            _ => {}
                        }
                    }
                    saw_overwrite = true;
                }
                "qos" => {
                    let Json5Value::Object(set) = field else {
                        return Err(bad());
                    };
                    let mut filter = QosNetworkFilter::default();
                    for (name, setting) in set {
                        match name.as_str() {
                            "priority" => {
                                filter.priority = Some(
                                    literal_in(setting, QOS_PRIORITY_LITERALS).ok_or_else(bad)?,
                                );
                            }
                            "congestion_control" => {
                                filter.congestion_control = Some(
                                    literal_in(setting, QOS_CONGESTION_LITERALS).ok_or_else(bad)?,
                                );
                            }
                            "express" => {
                                let Json5Value::Bool(express) = setting else {
                                    return Err(bad());
                                };
                                filter.express = Some(*express);
                            }
                            "reliability" => {
                                filter.reliable = Some(
                                    literal_in(
                                        setting,
                                        &[("best_effort", false), ("reliable", true)],
                                    )
                                    .ok_or_else(bad)?,
                                );
                            }
                            _ => {}
                        }
                    }
                    conf.qos = Some(filter);
                }
                "payload_size" => {
                    let Json5Value::String(text) = field else {
                        return Err(bad());
                    };
                    conf.payload_size = Some(payload_range_of(text).ok_or_else(bad)?);
                }
                // The item carries `deny_unknown_fields` upstream.
                _ => return Err(bad()),
            }
        }
        // `messages` is a required `NEVec` and `overwrite` a required member.
        if conf.messages.is_empty() || !saw_overwrite {
            return Err(bad());
        }
        out.push(conf);
    }
    Ok(out)
}

/// R2633 — `routing/router/linkstate/transport_weights`: a LIST of
/// `{ dst_zid, weight }` rows.
///
/// Every refusal here was measured against the pinned zenohd before it was
/// written, because upstream's own documented example is not loadable and the
/// stages differ (`DEFAULT_CONFIG.json5` shows `weight: "10"`, quoted, which
/// dies in the parser):
///
/// * a QUOTED weight is refused — `TransportWeight::weight` is a plain
///   `NonZeroU16` with no string coercion, and zenohd answers "error parsing
///   number";
/// * `0` is refused — "invalid value: integer `0`, expected a nonzero u16";
/// * a non-canonical `dst_zid` is refused by
///   [`zenoh_hex_to_zid`](wz_session_core::zid_hex::zenoh_hex_to_zid), which
///   carries zenoh's own alphabet;
/// * a DUPLICATE `dst_zid` is NOT refused here. It is a well-formed document to
///   the parser, and upstream refuses it one layer on, in
///   [`link_weights_from_config`](wz_routing_graph::link_weights_from_config).
///
/// A missing field, an extra field, or a non-object row is a type error: the row
/// shape is `deny_unknown_fields` upstream, so a typo inside a row must not pass
/// as a row that means something else.
fn transport_weights_of(
    value: &Json5Value,
    path: &'static str,
) -> Result<Vec<TransportWeight>, ConfigIngestError> {
    const SHAPE: &str = "a list of { dst_zid: \"<hex zid>\", weight: <1..=65535> }";
    let Json5Value::Array(items) = value else {
        return Err(ConfigIngestError::WrongType {
            path,
            expected: SHAPE,
        });
    };
    let mut rows = Vec::with_capacity(items.len());
    for item in items {
        let Json5Value::Object(fields) = item else {
            return Err(ConfigIngestError::WrongType {
                path,
                expected: SHAPE,
            });
        };
        let mut dst_zid = None;
        let mut weight = None;
        for (key, field) in fields {
            match key.as_str() {
                "dst_zid" => {
                    let Json5Value::String(text) = field else {
                        return Err(ConfigIngestError::WrongType {
                            path,
                            expected: SHAPE,
                        });
                    };
                    let bytes =
                        zenoh_hex_to_zid(text).ok_or_else(|| ConfigIngestError::MalformedZid {
                            path,
                            value: text.clone(),
                        })?;
                    dst_zid = Some(Zid::from_slice(&bytes));
                }
                "weight" => {
                    // A QUOTED weight is a type error, not a range error: it is
                    // the spelling upstream's own DEFAULT_CONFIG comment shows
                    // and a real zenohd refuses in the parser ("error parsing
                    // number"), so wz must refuse the document too.
                    let Json5Value::Number(text) = field else {
                        return Err(ConfigIngestError::WrongType {
                            path,
                            expected: SHAPE,
                        });
                    };
                    // The value must land in `NonZeroU16` exactly: `0` and
                    // anything past 65535 are what a real zenohd refuses, and a
                    // fractional weight is not an integer at all (`parse::<u16>`
                    // rejects all three).
                    let raw = text.parse::<u16>().ok().and_then(NonZeroU16::new);
                    weight = Some(raw.ok_or_else(|| ConfigIngestError::OutOfRange {
                        path,
                        value: text.clone(),
                    })?);
                }
                _ => {
                    return Err(ConfigIngestError::WrongType {
                        path,
                        expected: SHAPE,
                    })
                }
            }
        }
        match (dst_zid, weight) {
            (Some(dst_zid), Some(weight)) => rows.push(TransportWeight { dst_zid, weight }),
            _ => {
                return Err(ConfigIngestError::WrongType {
                    path,
                    expected: SHAPE,
                })
            }
        }
    }
    Ok(rows)
}

/// [`matcher_of`] for the key upstream declares
/// `ModeDependentValue<WhatAmIMatcher>`.
fn want_matcher_for_mode(
    doc: &Json5Value,
    path: &'static str,
    mode: WhatAmI,
) -> Result<ModeRead<WhatAmIMatcher>, ConfigIngestError> {
    let Some(value) = honoured(doc, path) else {
        return Ok(ModeRead::Absent);
    };
    match for_this_mode(value, mode, path)? {
        None => Ok(ModeRead::ForOtherModes),
        Some(v) => matcher_of(v, path).map(ModeRead::Value),
    }
}

/// R2141 — `scouting/multicast/autoconnect_strategy`'s value, AFTER its mode row
/// has been selected: either a bare strategy name or a
/// `{ to_router, to_peer, to_client }` table.
///
/// The two `to_`-prefixed field sets are what make the outer resolution
/// unambiguous, and this is where that pays off: `for_this_mode` refuses an
/// object whose fields are not all mode names, so the caller must try the TARGET
/// reading for exactly the objects it rejects — which is upstream's own
/// precedence (`ModeValues` first, `TargetDependentValue` as the fallback,
/// `mode_dependent.rs`). `ModeValues` carries `deny_unknown_fields` there, and
/// `for_this_mode`'s all-fields-are-mode-names check is wz's form of it.
fn strategies_of(
    value: &Json5Value,
    path: &'static str,
) -> Result<AutoConnectStrategies, ConfigIngestError> {
    match value {
        Json5Value::String(name) => AutoConnectStrategy::from_config_str(name)
            .map(AutoConnectStrategies::Unique)
            .ok_or(ConfigIngestError::WrongType {
                path,
                expected: "\"always\" or \"greater-zid\"",
            }),
        Json5Value::Object(fields) => {
            let mut to_router = None;
            let mut to_peer = None;
            let mut to_client = None;
            for (name, v) in fields {
                let slot = match name.as_str() {
                    "to_router" => &mut to_router,
                    "to_peer" => &mut to_peer,
                    "to_client" => &mut to_client,
                    _ => {
                        return Err(ConfigIngestError::WrongType {
                            path,
                            expected: "a { to_router, to_peer, to_client } table",
                        })
                    }
                };
                let Json5Value::String(spelling) = v else {
                    return Err(ConfigIngestError::WrongType {
                        path,
                        expected: "\"always\" or \"greater-zid\"",
                    });
                };
                *slot = Some(AutoConnectStrategy::from_config_str(spelling).ok_or(
                    ConfigIngestError::WrongType {
                        path,
                        expected: "\"always\" or \"greater-zid\"",
                    },
                )?);
            }
            Ok(AutoConnectStrategies::PerTarget {
                to_router,
                to_peer,
                to_client,
            })
        }
        _ => Err(ConfigIngestError::WrongType {
            path,
            expected: "\"always\" or \"greater-zid\", or a { to_router, .. } table",
        }),
    }
}

/// [`strategies_of`] under the MODE layer — the doubly-dependent key.
///
/// Order matters and is upstream's: a `{ router: .. }` object is a MODE table and
/// a `{ to_router: .. }` object is a TARGET table, and only the field names tell
/// them apart. So the mode reading is attempted first and its refusal of a
/// non-mode object is what selects the target reading; a document that is neither
/// fails inside [`strategies_of`], naming the shape it expected.
fn want_strategies_for_mode(
    doc: &Json5Value,
    path: &'static str,
    mode: WhatAmI,
) -> Result<ModeRead<AutoConnectStrategies>, ConfigIngestError> {
    let Some(value) = honoured(doc, path) else {
        return Ok(ModeRead::Absent);
    };
    match for_this_mode(value, mode, path) {
        Ok(None) => Ok(ModeRead::ForOtherModes),
        Ok(Some(v)) => strategies_of(v, path).map(ModeRead::Value),
        // Not a mode table -> read the whole value as a TARGET table. The error
        // is DISCARDED rather than propagated because it was the answer to a
        // different question; if this reading fails too, its own error stands.
        Err(_) => strategies_of(value, path).map(ModeRead::Value),
    }
}

impl ZenohNodeConfig {
    /// Read the config a stock zenoh node would have been started with.
    ///
    /// This is the inverse of [`ZenohNodeConfig::to_json5`] over
    /// [`HONOURED_CONFIG_KEYS`], and the two share that table so they cannot
    /// drift. Keys outside it are reported rather than refused — see
    /// [`ZenohConfigIngest`].
    ///
    /// An absent key takes zenoh's default rather than wz's, because that is
    /// what a partial config means to zenoh: the document says what to change,
    /// not what everything is.
    ///
    /// The library's reading, [`ConfigReading::Library`]; a daemon entry point
    /// reads through [`Self::from_json5_read_as`].
    pub fn from_json5(source: &str) -> Result<ZenohConfigIngest, ConfigIngestError> {
        Self::from_json5_read_as(source, ConfigReading::Library)
    }

    /// [`Self::from_json5`] under `reading`: the document is read over
    /// upstream's defaults with the reading's [`DaemonWrite::WhenUnset`] rows
    /// written in, and its [`DaemonWrite::OverTheFile`] rows are made on the
    /// result.
    pub fn from_json5_read_as(
        source: &str,
        reading: ConfigReading,
    ) -> Result<ZenohConfigIngest, ConfigIngestError> {
        let mut ingest = Self::read_over(source, reading)?;
        reading.write_over_the_file(&mut ingest);
        Ok(ingest)
    }

    fn read_over(
        source: &str,
        reading: ConfigReading,
    ) -> Result<ZenohConfigIngest, ConfigIngestError> {
        let mut doc = wz_session_core::json5::parse(source).map_err(ConfigIngestError::Syntax)?;
        let Json5Value::Object(members) = &mut doc else {
            return Err(ConfigIngestError::NotAnObject);
        };
        // wz's own member is no key of zenoh's: it is taken out before the boundary below, which
        // judges the document against zenoh's surface, and resolved on its own after it.
        let ext_member = take_ext_member(members);

        // The ACCEPTANCE BOUNDARY, matched to zenoh's before anything is read.
        // Checked first so a typo is reported as a typo rather than as a
        // missing value somewhere downstream. An empty section states nothing and is not a key
        // (`states_nothing_as_an_empty_section`), so it is neither judged nor reported ignored.
        let mut leaves: Vec<String> = doc
            .leaf_entries()
            .into_iter()
            .filter(|(path, value)| !states_nothing_as_an_empty_section(path, value))
            .map(|(path, _)| path)
            .collect();
        leaves.sort();
        if let Some(unknown) = leaves.iter().find(|p| !wz_accepts(p)) {
            return Err(ConfigIngestError::UnknownKey {
                path: unknown.clone(),
            });
        }

        let mut out = reading.start();
        out.policies = policies_of(&ext_member)?;
        #[cfg(feature = "shared-key-ids")]
        {
            out.key_ids = key_ids_of(&ext_member)?;
        }
        out.owned_address = owned_address_of(&ext_member)?;
        let mut named: Vec<&'static str> = Vec::new();
        // R2081 (open-debt item 500) — keys the document states for OTHER modes.
        // Neither honoured (this node got no instruction) nor ignored (wz reads
        // the key perfectly well), and until this round in neither list, so an
        // operator whose file says nothing to THIS node was told nothing about
        // that.
        let mut other_modes: Vec<&'static str> = Vec::new();

        if let Some(mode) = honoured(&doc, "mode") {
            let Json5Value::String(name) = mode else {
                return Err(ConfigIngestError::WrongType {
                    path: "mode",
                    expected: "a string",
                });
            };
            // Matched against `to_str` so the two directions cannot disagree
            // about a spelling.
            out.mode = [WhatAmI::Router, WhatAmI::Peer, WhatAmI::Client]
                .into_iter()
                .find(|w| w.to_str() == name)
                .ok_or_else(|| ConfigIngestError::UnknownMode {
                    value: name.clone(),
                })?;
            named.push("mode");
        }
        // R2075 — the mode-dependent keys are all read AFTER `mode` above, and
        // that ordering is load-bearing: the table is resolved with this node's
        // own mode, exactly as upstream's `.get(whatami)` does.
        match want_endpoints(
            &doc,
            "connect/endpoints",
            out.mode,
            EndpointElements::StringsOrGroups,
        )? {
            ModeRead::Value(v) => {
                // The limits the `zext` member resolved above bound the list.
                admit_connect_list(v.len(), &out.policies.limits.runtime)?;
                out.connect = v;
                named.push("connect/endpoints");
            }
            ModeRead::ForOtherModes => other_modes.push("connect/endpoints"),
            ModeRead::Absent => {}
        }
        // R311y849 — `connect/retry`, read next to the endpoints it paces.
        //
        // The subtree is ONE census leaf, so it is named ONCE in `named` no
        // matter how many of its three fields the file states. Any one of them
        // present means the file HAS an instruction here, and the two it did not
        // state fall back to zenoh's own resolved values -- which is what
        // upstream does with a partial block, and is why the fallbacks are read
        // off `RetryPolicy::ZENOH_DEFAULT` rather than off this struct's
        // `Default` (that one is `None`, an absence, and has no numbers to give).
        {
            let init = want_u64(&doc, "connect/retry/period_init_ms")?;
            let max = want_u64(&doc, "connect/retry/period_max_ms")?;
            let factor = want_f64(&doc, "connect/retry/period_increase_factor")?;
            if init.is_some() || max.is_some() || factor.is_some() {
                let base = crate::retry_period::RetryPolicy::ZENOH_DEFAULT;
                out.connect_retry = Some(crate::retry_period::RetryPolicy {
                    period_init_ms: init.unwrap_or(base.period_init_ms),
                    period_max_ms: max.unwrap_or(base.period_max_ms),
                    period_increase_factor: factor.unwrap_or(base.period_increase_factor),
                });
                named.push("connect/retry");
            }
        }
        // R2159 (open-debt item 229) — `connect`'s two LIFECYCLE scalars, read
        // beside the schedule they bound. Both are mode-dependent upstream and
        // both are read AFTER `mode`, on R2075's ordering rule: the table is
        // resolved with this node's own mode, exactly as `.get(whatami)` does.
        match want_i64_for_mode(&doc, "connect/timeout_ms", out.mode)? {
            ModeRead::Value(ms) => {
                out.connect_timeout_ms = Some(crate::startup_phase::PhaseBudget::from_ms(ms));
                named.push("connect/timeout_ms");
            }
            ModeRead::ForOtherModes => other_modes.push("connect/timeout_ms"),
            ModeRead::Absent => {}
        }
        match want_bool_for_mode(&doc, "connect/exit_on_failure", out.mode)? {
            ModeRead::Value(v) => {
                out.connect_exit_on_failure = Some(v);
                named.push("connect/exit_on_failure");
            }
            ModeRead::ForOtherModes => other_modes.push("connect/exit_on_failure"),
            ModeRead::Absent => {}
        }
        match want_endpoints(
            &doc,
            "listen/endpoints",
            out.mode,
            EndpointElements::Strings,
        )? {
            ModeRead::Value(v) => {
                out.listen = v;
                named.push("listen/endpoints");
            }
            ModeRead::ForOtherModes => other_modes.push("listen/endpoints"),
            ModeRead::Absent => {}
        }
        // R2159 (open-debt item 229) — `listen`'s three, the exact mirror of
        // `connect`'s above. The subtree is ONE census leaf here too, so a
        // document stating any one of its fields NAMES `listen/retry` once and
        // the other two fall back to zenoh's own resolved values.
        {
            let init = want_u64(&doc, "listen/retry/period_init_ms")?;
            let max = want_u64(&doc, "listen/retry/period_max_ms")?;
            let factor = want_f64(&doc, "listen/retry/period_increase_factor")?;
            if init.is_some() || max.is_some() || factor.is_some() {
                let base = crate::retry_period::RetryPolicy::ZENOH_DEFAULT;
                out.listen_retry = Some(crate::retry_period::RetryPolicy {
                    period_init_ms: init.unwrap_or(base.period_init_ms),
                    period_max_ms: max.unwrap_or(base.period_max_ms),
                    period_increase_factor: factor.unwrap_or(base.period_increase_factor),
                });
                named.push("listen/retry");
            }
        }
        match want_i64_for_mode(&doc, "listen/timeout_ms", out.mode)? {
            ModeRead::Value(ms) => {
                out.listen_timeout_ms = Some(crate::startup_phase::PhaseBudget::from_ms(ms));
                named.push("listen/timeout_ms");
            }
            ModeRead::ForOtherModes => other_modes.push("listen/timeout_ms"),
            ModeRead::Absent => {}
        }
        match want_bool_for_mode(&doc, "listen/exit_on_failure", out.mode)? {
            ModeRead::Value(v) => {
                out.listen_exit_on_failure = Some(v);
                named.push("listen/exit_on_failure");
            }
            ModeRead::ForOtherModes => other_modes.push("listen/exit_on_failure"),
            ModeRead::Absent => {}
        }
        // R2063 (open-debt item 214) — `routing/peer/mode`, which this demo's
        // own `--help` has been citing as a key it implements while the reader
        // did not know it. Matched against the two spellings upstream defines
        // and nothing else: an unknown value is an ERROR rather than a silent
        // fall back to `linkstate`, because a config that asks for
        // `peer-to-peer` and quietly gets link-state discovery is the failure
        // this key exists to prevent.
        if let Some(v) = honoured(&doc, "routing/peer/mode") {
            let Json5Value::String(name) = v else {
                return Err(ConfigIngestError::WrongType {
                    path: "routing/peer/mode",
                    expected: "a string",
                });
            };
            out.peer_linkstate = match name.as_str() {
                "linkstate" => true,
                "peer-to-peer" => false,
                _ => {
                    return Err(ConfigIngestError::WrongType {
                        path: "routing/peer/mode",
                        expected: "`linkstate` or `peer-to-peer`",
                    })
                }
            };
            named.push("routing/peer/mode");
        }
        if let Some(v) = want_bool(&doc, "scouting/multicast/enabled")? {
            out.multicast_scouting = v;
            named.push("scouting/multicast/enabled");
        }
        // R2567 — the usrpwd dictionary. The PATH is taken here and read later:
        // an ingest that touched the filesystem would make parsing a config
        // depend on the machine it is parsed on, and this function is used to
        // VALIDATE configs (including ones destined for another node).
        if let Some(v) = want_string(
            &doc,
            "transport/auth/usrpwd/dictionary_file",
            "a path to a user:password file",
        )? {
            out.usrpwd_dictionary_file = Some(v);
            named.push("transport/auth/usrpwd/dictionary_file");
        }
        // The usrpwd initiator credential, taken as stated. Whether the two are given together
        // is the open's to judge (this function also validates configs destined for another
        // node, and upstream's own reader decides that pairing at start-up, not here).
        if let Some(v) = want_string(&doc, "transport/auth/usrpwd/user", "a user name")? {
            out.usrpwd_user = Some(v);
            named.push("transport/auth/usrpwd/user");
        }
        if let Some(v) = want_string(&doc, "transport/auth/usrpwd/password", "a password")? {
            out.usrpwd_password = Some(SecretText::new(v));
            named.push("transport/auth/usrpwd/password");
        }
        // R2627 — the pubkey identity. Taken as text/paths and paired later, for
        // the reason the dictionary above is: the pairing reads files, and this
        // function must not. Each key is its own arm so a wrong type names the
        // key that carried it.
        if let Some(v) = want_string(
            &doc,
            "transport/auth/pubkey/public_key_pem",
            "an RSA public key as PKCS#1 PEM text",
        )? {
            out.pubkey_public_key_pem = Some(v);
            named.push("transport/auth/pubkey/public_key_pem");
        }
        if let Some(v) = want_string(
            &doc,
            "transport/auth/pubkey/private_key_pem",
            "an RSA private key as PKCS#1 PEM text",
        )? {
            out.pubkey_private_key_pem = Some(v);
            named.push("transport/auth/pubkey/private_key_pem");
        }
        if let Some(v) = want_string(
            &doc,
            "transport/auth/pubkey/public_key_file",
            "a path to an RSA public key PKCS#1 PEM file",
        )? {
            out.pubkey_public_key_file = Some(v);
            named.push("transport/auth/pubkey/public_key_file");
        }
        if let Some(v) = want_string(
            &doc,
            "transport/auth/pubkey/private_key_file",
            "a path to an RSA private key PKCS#1 PEM file",
        )? {
            out.pubkey_private_key_file = Some(v);
            named.push("transport/auth/pubkey/private_key_file");
        }
        // R311y845 — the scouting SOCKET. Upstream types `address` as a
        // `SocketAddr` and so refuses a malformed one at deserialization; the
        // parse here is what keeps that refusal, and it is worth keeping: the
        // failure mode of accepting `"224.0.0.224"` (no port) is a node that
        // starts, reports the key honoured, and joins nothing.
        if let Some(v) = want_string(&doc, "scouting/multicast/address", "an <ip>:<port> socket")? {
            if scout_multicast_socket(Some(v.as_str())).is_err() {
                return Err(ConfigIngestError::WrongType {
                    path: "scouting/multicast/address",
                    expected: "an <ip>:<port> socket",
                });
            }
            out.scout_multicast_address = Some(v);
            named.push("scouting/multicast/address");
        }
        if let Some(v) = want_string(
            &doc,
            "scouting/multicast/interface",
            "an interface name or address",
        )? {
            out.scout_multicast_interface = Some(v);
            named.push("scouting/multicast/interface");
        }
        if let Some(v) = want_u64(&doc, "scouting/multicast/ttl")? {
            out.scout_multicast_ttl =
                Some(u32::try_from(v).map_err(|_| ConfigIngestError::OutOfRange {
                    path: "scouting/multicast/ttl",
                    value: v.to_string(),
                })?);
            named.push("scouting/multicast/ttl");
        }
        // R311y846 — the ANSWERING half. Read next to the three socket keys
        // because it is the same subsystem read the other way round: those
        // three say where to look, this says whether to be findable.
        match want_bool_for_mode(&doc, "scouting/multicast/listen", out.mode)? {
            ModeRead::Value(v) => {
                out.scout_multicast_listen = Some(v);
                named.push("scouting/multicast/listen");
            }
            ModeRead::ForOtherModes => other_modes.push("scouting/multicast/listen"),
            ModeRead::Absent => {}
        }
        // R2141 (open-debt item 223) — the two autoconnect keys, read AFTER
        // `mode` for the reason every mode-dependent key is: the table is
        // resolved with this node's own role, exactly as upstream's
        // `.get(whatami)` does.
        match want_matcher_for_mode(&doc, "scouting/multicast/autoconnect", out.mode)? {
            ModeRead::Value(v) => {
                out.scout_multicast_autoconnect = Some(v);
                named.push("scouting/multicast/autoconnect");
            }
            ModeRead::ForOtherModes => other_modes.push("scouting/multicast/autoconnect"),
            ModeRead::Absent => {}
        }
        match want_strategies_for_mode(&doc, "scouting/multicast/autoconnect_strategy", out.mode)? {
            ModeRead::Value(v) => {
                out.scout_multicast_autoconnect_strategy = Some(v);
                named.push("scouting/multicast/autoconnect_strategy");
            }
            ModeRead::ForOtherModes => other_modes.push("scouting/multicast/autoconnect_strategy"),
            ModeRead::Absent => {}
        }
        // R3075 -- the gossip keys the C ABI's session acts on. `enabled` is read once and not per
        // role (upstream's `scouting.gossip.enabled` is a plain bool); the other three are mode
        // tables resolved with this node's own role, exactly as the multicast twins above.
        if let Some(v) = want_bool(&doc, "scouting/gossip/enabled")? {
            out.scout_gossip_enabled = Some(v);
            named.push("scouting/gossip/enabled");
        }
        match want_matcher_for_mode(&doc, "scouting/gossip/target", out.mode)? {
            ModeRead::Value(v) => {
                out.scout_gossip_target = Some(v);
                named.push("scouting/gossip/target");
            }
            ModeRead::ForOtherModes => other_modes.push("scouting/gossip/target"),
            ModeRead::Absent => {}
        }
        match want_matcher_for_mode(&doc, "scouting/gossip/autoconnect", out.mode)? {
            ModeRead::Value(v) => {
                out.scout_gossip_autoconnect = Some(v);
                named.push("scouting/gossip/autoconnect");
            }
            ModeRead::ForOtherModes => other_modes.push("scouting/gossip/autoconnect"),
            ModeRead::Absent => {}
        }
        match want_strategies_for_mode(&doc, "scouting/gossip/autoconnect_strategy", out.mode)? {
            ModeRead::Value(v) => {
                out.scout_gossip_autoconnect_strategy = Some(v);
                named.push("scouting/gossip/autoconnect_strategy");
            }
            ModeRead::ForOtherModes => other_modes.push("scouting/gossip/autoconnect_strategy"),
            ModeRead::Absent => {}
        }
        if let Some(v) = want_bool(&doc, "scouting/gossip/multihop")? {
            out.scout_gossip_multihop = Some(v);
            named.push("scouting/gossip/multihop");
        }
        // The name is checked here, as upstream builds a `RegionName` from the key when it reads
        // the config, so that a name no session could announce is a refusal of the document.
        if let Some(name) = want_string(&doc, "region_name", "a region name of 1 to 32 bytes")? {
            if wz_session_core::extregion::RegionName::new(&name).is_err() {
                return Err(ConfigIngestError::WrongType {
                    path: "region_name",
                    expected: "a region name of 1 to 32 bytes",
                });
            }
            out.region_name = Some(name);
            named.push("region_name");
        }
        match want_bool_for_mode(&doc, "timestamping/enabled", out.mode)? {
            ModeRead::Value(v) => {
                out.timestamping = v;
                named.push("timestamping/enabled");
            }
            ModeRead::ForOtherModes => other_modes.push("timestamping/enabled"),
            ModeRead::Absent => {}
        }
        // R2626 — the section's second key. `want_bool`, not `want_bool_for_mode`:
        // upstream reads it once rather than per-role.
        if let Some(v) = want_bool(&doc, "timestamping/drop_future_timestamp")? {
            out.drop_future_timestamp = v;
            named.push("timestamping/drop_future_timestamp");
        }
        // Item 751 — the partition, read whole by `gateway_south_of`. `honoured`
        // is right here: `null` is the preset's own spelling and so, like an
        // absent key, leaves the default standing.
        #[cfg(feature = "routing-router-hat")]
        if let Some(value) = honoured(&doc, "gateway/south") {
            out.gateway_south = gateway_south_of(value)?;
            named.push("gateway/south");
        }
        // A build without the region hats holds no partition, and reads only the
        // `auto` preset, in either of its spellings.
        #[cfg(not(feature = "routing-router-hat"))]
        refuse_unbuilt_instruction(&doc, "gateway/south", |value| match value {
            Json5Value::String(preset) => preset == "auto",
            Json5Value::Object(fields) => is_the_tagged_auto_preset(fields),
            _ => false,
        })?;
        // Any `u64`, as upstream's field takes it: a bound of 0 gives every open up at once,
        // which is what such a file asks of a zenohd too.
        if let Some(v) = want_u64(&doc, "transport/unicast/open_timeout")? {
            out.open_timeout_ms = v;
            named.push("transport/unicast/open_timeout");
        }
        if let Some(v) = want_u64(&doc, "transport/unicast/accept_timeout")? {
            out.accept_timeout_ms = v;
            named.push("transport/unicast/accept_timeout");
        }
        if let Some(v) = want_u64(&doc, "transport/unicast/accept_pending")? {
            out.accept_pending = usize::try_from(v).map_err(|_| ConfigIngestError::OutOfRange {
                path: "transport/unicast/accept_pending",
                value: v.to_string(),
            })?;
            named.push("transport/unicast/accept_pending");
        }
        if let Some(v) = want_u64(&doc, "transport/unicast/max_links")? {
            out.max_links = usize::try_from(v).map_err(|_| ConfigIngestError::OutOfRange {
                path: "transport/unicast/max_links",
                value: v.to_string(),
            })?;
            named.push("transport/unicast/max_links");
        }
        if let Some(v) = want_u64(&doc, "transport/unicast/max_sessions")? {
            out.max_sessions = usize::try_from(v).map_err(|_| ConfigIngestError::OutOfRange {
                path: "transport/unicast/max_sessions",
                value: v.to_string(),
            })?;
            named.push("transport/unicast/max_sessions");
        }
        if let Some(v) = want_bool(&doc, "transport/unicast/lowlatency")? {
            out.lowlatency = v;
            named.push("transport/unicast/lowlatency");
        }
        if let Some(v) = want_bool(&doc, "transport/unicast/qos/enabled")? {
            out.qos = v;
            named.push("transport/unicast/qos/enabled");
        }
        if let Some(v) = want_bool(&doc, "transport/unicast/compression/enabled")? {
            out.compression = v;
            named.push("transport/unicast/compression/enabled");
        }
        if let Some(v) = want_u64(&doc, "transport/link/tx/batch_size")? {
            out.batch_size = u16::try_from(v).map_err(|_| ConfigIngestError::OutOfRange {
                path: "transport/link/tx/batch_size",
                value: v.to_string(),
            })?;
            named.push("transport/link/tx/batch_size");
        }
        if let Some(v) = want_u64(&doc, "transport/link/tx/lease")? {
            out.lease_ms = v;
            named.push("transport/link/tx/lease");
        }
        // One of the four widths upstream's `Bits` deserializes, and nothing else: a width no
        // session can offer is refused at the key, as a zenohd refuses to start on it.
        const SN_RESOLUTION: &str = "transport/link/tx/sequence_number_resolution";
        const SN_RESOLUTION_EXPECTED: &str = "one of \"8bit\", \"16bit\", \"32bit\", \"64bit\"";
        if let Some(text) = want_string(&doc, SN_RESOLUTION, SN_RESOLUTION_EXPECTED)? {
            let width = crate::policy::SnResolution::from_zenoh_name(&text).ok_or(
                ConfigIngestError::WrongType {
                    path: SN_RESOLUTION,
                    expected: SN_RESOLUTION_EXPECTED,
                },
            )?;
            // The key stands in for the `sn-resolution` policy, so it is held to the policy's
            // domain: a width the build leaves out is one its sessions hold no word for
            // (`wz_session_core::sn::Sn`), and is refused here rather than run on a narrower ring.
            use wz_session_core::policy_binding::PolicyValue;
            if !<crate::policy::SnResolution as PolicyValue>::DOMAIN.contains(width) {
                return Err(ConfigIngestError::OutOfRange {
                    path: SN_RESOLUTION,
                    value: text,
                });
            }
            out.sn_resolution = width;
            named.push(SN_RESOLUTION);
        }
        if let Some(v) = want_u64(&doc, "transport/link/tx/keep_alive")? {
            out.keep_alive = u32::try_from(v).map_err(|_| ConfigIngestError::OutOfRange {
                path: "transport/link/tx/keep_alive",
                value: v.to_string(),
            })?;
            named.push("transport/link/tx/keep_alive");
        }
        // R2925 — the queue sizes, each refused outside upstream's `1..=16` at
        // its own key, as upstream's config validator refuses the section. The
        // range is the queue's own rule (`TxQueueConf::validate`), asked once the
        // section is read.
        for (path, _, byte) in TX_QUEUE_SIZE_KEYS {
            if let Some(v) = want_u64(&doc, path)? {
                out.tx_queue.sizes[byte as usize] =
                    usize::try_from(v).map_err(|_| ConfigIngestError::OutOfRange {
                        path,
                        value: v.to_string(),
                    })?;
                named.push(path);
            }
        }
        if let Some(v) = want_u64(
            &doc,
            "transport/link/tx/queue/congestion_control/drop/wait_before_drop",
        )? {
            out.tx_queue.wait_before_drop_us = v;
            named.push("transport/link/tx/queue/congestion_control/drop/wait_before_drop");
        }
        // R2926 — the cap a droppable fragment chain's deadline grows under.
        if let Some(v) = want_u64(
            &doc,
            "transport/link/tx/queue/congestion_control/drop/max_wait_before_drop_fragments",
        )? {
            out.tx_queue.max_wait_before_drop_fragments_us = v;
            named.push(
                "transport/link/tx/queue/congestion_control/drop/max_wait_before_drop_fragments",
            );
        }
        if let Some(v) = want_u64(
            &doc,
            "transport/link/tx/queue/congestion_control/block/wait_before_close",
        )? {
            out.tx_queue.wait_before_close_us = v;
            named.push("transport/link/tx/queue/congestion_control/block/wait_before_close");
        }
        if let Some(v) = want_bool(&doc, "transport/link/tx/queue/batching/enabled")? {
            out.tx_queue.batching = v;
            named.push("transport/link/tx/queue/batching/enabled");
        }
        // Milliseconds in the file, as upstream's `u64` field reads them, and microseconds in the
        // session, which is the unit its writer's bound has.
        if let Some(v) = want_u64(&doc, "transport/link/tx/queue/batching/time_limit")? {
            out.tx_queue.batching_time_limit_us =
                v.checked_mul(1_000)
                    .ok_or_else(|| ConfigIngestError::OutOfRange {
                        path: "transport/link/tx/queue/batching/time_limit",
                        value: v.to_string(),
                    })?;
            named.push("transport/link/tx/queue/batching/time_limit");
        }
        const ALLOCATION: &str = "transport/link/tx/queue/allocation/mode";
        const ALLOCATION_EXPECTED: &str = "one of \"init\", \"lazy\"";
        if let Some(text) = want_string(&doc, ALLOCATION, ALLOCATION_EXPECTED)? {
            out.tx_queue.allocation = wz_session_core::link::QueueAllocation::from_zenoh_name(
                &text,
            )
            .ok_or(ConfigIngestError::WrongType {
                path: ALLOCATION,
                expected: ALLOCATION_EXPECTED,
            })?;
            named.push(ALLOCATION);
        }
        // Held as a session of this node holds it: the window of `tx-no-progress-deadline` is the
        // node's snapshots' (`zext/policies` and `TX_NO_PROGRESS_WINDOW_US` of `zext/limits`), not
        // a key of the file, so a total wait the file states shorter than it is refused here.
        let windowed = wz_session_core::session_init_params::TxQueueConf::of_snapshot(
            &out.policies.policy,
            &out.policies.limits.session,
        );
        validate_tx_queue(&wz_session_core::session_init_params::TxQueueConf {
            no_progress_us: windowed.no_progress_us,
            ..out.tx_queue
        })?;
        // The largest message a session rejoins from fragments. Any `usize` is
        // accepted, as upstream's `usize` field accepts it; the build's
        // reassembly slot bounds what a session applies.
        if let Some(v) = want_u64(&doc, "transport/link/rx/max_message_size")? {
            out.link_rx.max_message_size =
                usize::try_from(v).map_err(|_| ConfigIngestError::OutOfRange {
                    path: "transport/link/rx/max_message_size",
                    value: v.to_string(),
                })?;
            named.push("transport/link/rx/max_message_size");
        }
        // The read storage a stream link pools, a `usize` upstream, read where the build pools
        // per link (`CAPABILITY_HONOURED_KEYS`).
        #[cfg(not(feature = "runtime-zero-copy"))]
        if let Some(v) = want_u64(&doc, "transport/link/rx/buffer_size")? {
            out.link_rx.buffer_size =
                usize::try_from(v).map_err(|_| ConfigIngestError::OutOfRange {
                    path: "transport/link/rx/buffer_size",
                    value: v.to_string(),
                })?;
            named.push("transport/link/rx/buffer_size");
        }
        #[cfg(feature = "runtime-zero-copy")]
        refuse_unbuilt_instruction(&doc, "transport/link/rx/buffer_size", |value| {
            matches!(value, Json5Value::Number(text)
                if number_as_u64(text)
                    == Some(wz_session_core::session_init_params::RX_BUFFER_SIZE as u64))
        })?;
        // R311y844 — the ten keys wz already acts on. Read in
        // HONOURED_CONFIG_KEYS order so `named` reports them the way the table
        // lists them.
        if let Some(v) = want_string(&doc, "id", "a hex zenoh id")? {
            out.id = Some(v);
            named.push("id");
        }
        if let Some(v) = want_string(&doc, "namespace", "a keyexpr")? {
            out.namespace = Some(v);
            named.push("namespace");
        }
        if let Some(v) = want_u64(&doc, "queries_default_timeout")? {
            out.queries_default_timeout_ms = Some(v);
            named.push("queries_default_timeout");
        }
        if let Some(v) = want_u64(&doc, "routing/interests/timeout")? {
            out.interests_timeout_ms = Some(v);
            named.push("routing/interests/timeout");
        }
        // R2633 — the router's configured link weights. NOT mode-dependent:
        // upstream's key sits under `routing.router`, so the ROLE is in the path
        // rather than in a `{router, peer, client}` table, and `for_this_mode`
        // would be reading a shape this key never has. A non-router node that
        // states it has stated something it will not act on, which is true of
        // every `routing/router/*` key and is upstream's own arrangement.
        if let Some(value) = honoured(&doc, "routing/router/linkstate/transport_weights") {
            let rows = transport_weights_of(value, "routing/router/linkstate/transport_weights")?;
            // An EMPTY list is a statement ("weight nothing"), and it is also
            // what an absent key resolves to on a running zenohd (measured), so
            // the two are the same instruction and both are recorded as named:
            // the file did speak here.
            out.router_transport_weights = rows;
            named.push("routing/router/linkstate/transport_weights");
        }
        // R2650 — same shape as the weights above, and for the same reason an
        // empty list counts as NAMED: a real zenohd resolves an unmentioned
        // `low_pass_filter` to `[]` (measured), so "filter nothing" and "said
        // nothing" are one instruction and the file did speak.
        //
        // Each interceptor key is read where the build has its capability
        // (`CAPABILITY_HONOURED_KEYS`); a build without it reads the key only as
        // upstream's default and refuses any other value by the key's name.
        #[cfg(feature = "access-quota")]
        if let Some(value) = honoured(&doc, "low_pass_filter") {
            out.low_pass_filter = low_pass_filters_of(value, "low_pass_filter")?;
            named.push("low_pass_filter");
        }
        #[cfg(not(feature = "access-quota"))]
        refuse_unbuilt_instruction(&doc, "low_pass_filter", is_empty_list)?;
        // R2651 — the second interceptor key, same shape as the one above and
        // the same reason an empty list counts as NAMED.
        #[cfg(feature = "access-downsampling")]
        if let Some(value) = honoured(&doc, "downsampling") {
            out.downsampling = downsampling_items_of(value, "downsampling")?;
            named.push("downsampling");
        }
        #[cfg(not(feature = "access-downsampling"))]
        refuse_unbuilt_instruction(&doc, "downsampling", is_empty_list)?;
        // `qos/network`, the third list of the interceptor keys, and an empty list is NAMED for
        // the reason its siblings' are: the schema default is the empty list, so "no rule" and
        // "said nothing" are one instruction.
        #[cfg(feature = "access-qos-overwrite")]
        if let Some(value) = honoured(&doc, "qos/network") {
            out.qos_network = qos_network_items_of(value, "qos/network")?;
            named.push("qos/network");
        }
        #[cfg(not(feature = "access-qos-overwrite"))]
        refuse_unbuilt_instruction(&doc, "qos/network", is_empty_list)?;
        // R2652 — the five `access_control/*` keys. Read INDIVIDUALLY, because
        // each is its own honoured key and a document may name any subset; they
        // become one unit only at expansion, where upstream's own `init` builds
        // nothing unless rules, subjects and policies are all present.
        #[cfg(feature = "access-acl")]
        {
            if let Some(v) = want_bool(&doc, "access_control/enabled")? {
                out.access_control.enabled = v;
                named.push("access_control/enabled");
            }
            if let Some(value) = honoured(&doc, "access_control/default_permission") {
                let text = want_text(value, "access_control/default_permission", "allow|deny")?;
                if !ACL_PERMISSION_LITERALS.contains(&text.as_str()) {
                    return Err(ConfigIngestError::WrongType {
                        path: "access_control/default_permission",
                        expected: "allow|deny",
                    });
                }
                out.access_control.default_permission = text;
                named.push("access_control/default_permission");
            }
            if let Some(value) = honoured(&doc, "access_control/rules") {
                out.access_control.rules = acl_rules_of(value, "access_control/rules")?;
                named.push("access_control/rules");
            }
            if let Some(value) = honoured(&doc, "access_control/subjects") {
                out.access_control.subjects = acl_subjects_of(value, "access_control/subjects")?;
                named.push("access_control/subjects");
            }
            if let Some(value) = honoured(&doc, "access_control/policies") {
                out.access_control.policies = acl_policies_of(value, "access_control/policies")?;
                named.push("access_control/policies");
            }
        }
        // Upstream's defaults, the ones a real zenohd's resolved configuration
        // renders: access control off, permission `deny`, and no rule, subject
        // or policy.
        #[cfg(not(feature = "access-acl"))]
        {
            refuse_unbuilt_instruction(&doc, "access_control/enabled", |value| {
                matches!(value, Json5Value::Bool(false))
            })?;
            refuse_unbuilt_instruction(
                &doc,
                "access_control/default_permission",
                |value| matches!(value, Json5Value::String(text) if text == "deny"),
            )?;
            refuse_unbuilt_instruction(&doc, "access_control/rules", is_empty_list)?;
            refuse_unbuilt_instruction(&doc, "access_control/subjects", is_empty_list)?;
            refuse_unbuilt_instruction(&doc, "access_control/policies", is_empty_list)?;
        }
        // R2788 — the `plugins` section, kept whole: each member is a plugin's
        // own document and only the plugin knows what it means, so the reader
        // checks the one shape upstream's loader checks and hands the rest on.
        if let Some(value) = honoured(&doc, "plugins") {
            let is_a_section = match value {
                Json5Value::Object(members) => members
                    .iter()
                    .all(|(_, doc)| matches!(doc, Json5Value::Object(_))),
                _ => false,
            };
            if !is_a_section {
                return Err(ConfigIngestError::WrongType {
                    path: "plugins",
                    expected: "an object whose members are objects",
                });
            }
            out.plugins = Some(value.clone());
            named.push("plugins");
        }
        // Whether a plugin named with no `__path__` is looked up by name, read where the build
        // has a plugin plane to look it up in (`CAPABILITY_HONOURED_KEYS`). A build without one
        // reads the library's `false` as stating nothing.
        #[cfg(all(
            unix,
            feature = "plugin-dynamic-loading",
            feature = "adminspace-config-hotreload"
        ))]
        if let Some(v) = want_bool(&doc, "plugins_loading/enabled")? {
            out.plugins_loading_enabled = Some(v);
            named.push("plugins_loading/enabled");
        }
        #[cfg(not(all(
            unix,
            feature = "plugin-dynamic-loading",
            feature = "adminspace-config-hotreload"
        )))]
        refuse_unbuilt_instruction(&doc, "plugins_loading/enabled", |value| {
            matches!(value, Json5Value::Bool(false))
        })?;
        // §5.23 `adminspace-core` — `metadata`, kept whole. Any JSON value is
        // legal, as upstream's `Value` field makes it; the only refusal is the
        // one upstream's own parser makes, a number literal it cannot read.
        //
        // ⚠ Read with `get`, NOT `honoured`: `null` is not "no instruction"
        // here. It is a value upstream stores and serves (`Value::Null`), and a
        // runtime write of `null` must land as one — through `honoured` it would
        // vanish and the write would be refused as naming nothing.
        if let Some(value) = doc.get("metadata") {
            if let Err(reason) = value.to_upstream_value_json_text() {
                return Err(ConfigIngestError::UnreadableNumber {
                    path: "metadata",
                    reason,
                });
            }
            out.metadata = Some(value.clone());
            named.push("metadata");
        }
        if let Some(v) = want_u64(&doc, "scouting/timeout")? {
            out.scouting_timeout_ms = Some(v);
            named.push("scouting/timeout");
        }
        if let Some(v) = want_u64(&doc, "scouting/delay")? {
            out.scouting_delay_ms = Some(v);
            named.push("scouting/delay");
        }
        if let Some(v) = want_bool(&doc, "open/return_conditions/connect_scouted")? {
            out.open_connect_scouted = Some(v);
            named.push("open/return_conditions/connect_scouted");
        }
        if let Some(v) = want_bool(&doc, "open/return_conditions/declares")? {
            out.open_declares = Some(v);
            named.push("open/return_conditions/declares");
        }
        if let Some(v) = want_bool(&doc, "transport/multicast/qos/enabled")? {
            out.multicast_qos = v;
            named.push("transport/multicast/qos/enabled");
        }
        if let Some(v) = want_u64(&doc, "transport/multicast/join_interval")? {
            out.multicast_join_interval_ms = v;
            named.push("transport/multicast/join_interval");
        }
        // Any `usize`, as upstream's field takes it, zero included: a group under a cap of none
        // admits no member, which is what such a file asks of a zenohd too.
        if let Some(v) = want_u64(&doc, "transport/multicast/max_sessions")? {
            out.multicast_max_sessions =
                usize::try_from(v).map_err(|_| ConfigIngestError::OutOfRange {
                    path: "transport/multicast/max_sessions",
                    value: v.to_string(),
                })?;
            named.push("transport/multicast/max_sessions");
        }
        if let Some(v) = want_bool(&doc, "transport/multicast/compression/enabled")? {
            out.multicast_compression = v;
            named.push("transport/multicast/compression/enabled");
        }
        if let Some(v) = want_bool(&doc, "transport/shared_memory/enabled")? {
            out.shared_memory = v;
            named.push("transport/shared_memory/enabled");
        }
        if let Some(v) = want_bool(
            &doc,
            "transport/shared_memory/transport_optimization/enabled",
        )? {
            out.shm_transport_optimization = v;
            named.push("transport/shared_memory/transport_optimization/enabled");
        }
        if let Some(v) = want_u64(
            &doc,
            "transport/shared_memory/transport_optimization/pool_size",
        )? {
            // Upstream types it `NonZeroUsize`, so its parser refuses `0`
            // before any session exists; so does this one.
            if v == 0 {
                return Err(ConfigIngestError::OutOfRange {
                    path: "transport/shared_memory/transport_optimization/pool_size",
                    value: "0".to_owned(),
                });
            }
            out.shm_pool_size = v;
            named.push("transport/shared_memory/transport_optimization/pool_size");
        }
        // The keys a session applies itself (`SESSION_HONOURED_KEYS`). Read in every build, as
        // upstream's configuration reads them whatever its build: what a build without shared
        // memory does with the three shared-memory ones is the session's to say.
        if let Some(value) = honoured(&doc, "transport/shared_memory/mode") {
            out.shm_init_mode = optional_literal(
                value,
                SHM_INIT_MODE_LITERALS,
                "transport/shared_memory/mode",
                "init|lazy",
            )?
            .unwrap_or_default();
            named.push("transport/shared_memory/mode");
        }
        if let Some(v) = want_u64(
            &doc,
            "transport/shared_memory/transport_optimization/message_size_threshold",
        )? {
            out.shm_message_size_threshold = v;
            named.push("transport/shared_memory/transport_optimization/message_size_threshold");
        }
        if let Some(value) = honoured(
            &doc,
            "transport/shared_memory/transport_optimization/messages",
        ) {
            out.shm_optimised_messages = data_messages_of(
                value,
                "transport/shared_memory/transport_optimization/messages",
            )?;
            named.push("transport/shared_memory/transport_optimization/messages");
        }
        if let Some(value) = honoured(&doc, "qos/publication") {
            out.publication_qos = publication_qos_items_of(value, "qos/publication")?;
            named.push("qos/publication");
        }
        // The certificate material of the `tls/` and `quic/` links, read where the
        // build has either link (`CAPABILITY_HONOURED_KEYS`).
        #[cfg(any(feature = "transport-link-tls", feature = "transport-link-quic"))]
        {
            if let Some(v) = want_string(&doc, "transport/link/tls/root_ca_certificate", "a path")?
            {
                out.tls_root_ca = Some(v);
                named.push("transport/link/tls/root_ca_certificate");
            }
            if let Some(v) = want_string(&doc, "transport/link/tls/listen_certificate", "a path")? {
                out.tls_listen_certificate = Some(v);
                named.push("transport/link/tls/listen_certificate");
            }
            if let Some(v) = want_string(&doc, "transport/link/tls/listen_private_key", "a path")? {
                out.tls_listen_private_key = Some(v);
                named.push("transport/link/tls/listen_private_key");
            }
            if let Some(v) = want_string(&doc, "transport/link/tls/connect_certificate", "a path")?
            {
                out.tls_connect_certificate = Some(v);
                named.push("transport/link/tls/connect_certificate");
            }
            if let Some(v) = want_string(&doc, "transport/link/tls/connect_private_key", "a path")?
            {
                out.tls_connect_private_key = Some(v);
                named.push("transport/link/tls/connect_private_key");
            }
            if let Some(v) = want_bool(&doc, "transport/link/tls/enable_mtls")? {
                out.tls_enable_mtls = Some(v);
                named.push("transport/link/tls/enable_mtls");
            }
            if let Some(v) = want_bool(&doc, "transport/link/tls/verify_name_on_connect")? {
                out.tls_verify_name_on_connect = Some(v);
                named.push("transport/link/tls/verify_name_on_connect");
            }
            if let Some(v) = want_bool(&doc, "transport/link/tls/close_link_on_expiration")? {
                out.tls_close_link_on_expiration = Some(v);
                named.push("transport/link/tls/close_link_on_expiration");
            }
        }
        // Upstream's defaults: no file named, no client certificate asked for, and the
        // dialled name verified.
        #[cfg(not(any(feature = "transport-link-tls", feature = "transport-link-quic")))]
        {
            for path in [
                "transport/link/tls/root_ca_certificate",
                "transport/link/tls/listen_certificate",
                "transport/link/tls/listen_private_key",
                "transport/link/tls/connect_certificate",
                "transport/link/tls/connect_private_key",
            ] {
                refuse_unbuilt_instruction(&doc, path, never_states_nothing)?;
            }
            refuse_unbuilt_instruction(&doc, "transport/link/tls/enable_mtls", |value| {
                matches!(value, Json5Value::Bool(false))
            })?;
            refuse_unbuilt_instruction(
                &doc,
                "transport/link/tls/verify_name_on_connect",
                |value| matches!(value, Json5Value::Bool(true)),
            )?;
            refuse_unbuilt_instruction(
                &doc,
                "transport/link/tls/close_link_on_expiration",
                |value| matches!(value, Json5Value::Bool(false)),
            )?;
        }
        // `transport/link/protocols` is `Option<Vec<String>>` upstream: absent is every protocol,
        // and a list that names none leaves none open.
        if let Some(value) = honoured(&doc, "transport/link/protocols") {
            out.link_protocols = Some(string_list_of(
                value,
                "transport/link/protocols",
                "a list of link protocol names",
            )?);
            named.push("transport/link/protocols");
        }
        // R2593 — the four per-link-kind socket buffers, each a `u32` upstream.
        {
            let buffers = &mut out.link_socket_buffers;
            // A `tls/` link's pair is read where the build has the link.
            #[cfg(not(feature = "transport-link-tls"))]
            for path in [
                "transport/link/tls/so_rcvbuf",
                "transport/link/tls/so_sndbuf",
            ] {
                refuse_unbuilt_instruction(&doc, path, never_states_nothing)?;
            }
            for (path, slot) in [
                ("transport/link/tcp/so_rcvbuf", &mut buffers.tcp_so_rcvbuf),
                ("transport/link/tcp/so_sndbuf", &mut buffers.tcp_so_sndbuf),
                #[cfg(feature = "transport-link-tls")]
                ("transport/link/tls/so_rcvbuf", &mut buffers.tls_so_rcvbuf),
                #[cfg(feature = "transport-link-tls")]
                ("transport/link/tls/so_sndbuf", &mut buffers.tls_so_sndbuf),
            ] {
                if let Some(v) = want_u64(&doc, path)? {
                    *slot = Some(u32::try_from(v).map_err(|_| ConfigIngestError::OutOfRange {
                        path,
                        value: v.to_string(),
                    })?);
                    named.push(path);
                }
            }
        }
        // The unixpipe link's FIFO mode, a `u32` upstream, read where the build has the link.
        #[cfg(all(feature = "transport-link-unixpipe", unix))]
        if let Some(v) = want_u64(&doc, "transport/link/unixpipe/file_access_mask")? {
            out.unixpipe_file_access_mask =
                Some(u32::try_from(v).map_err(|_| ConfigIngestError::OutOfRange {
                    path: "transport/link/unixpipe/file_access_mask",
                    value: v.to_string(),
                })?);
            named.push("transport/link/unixpipe/file_access_mask");
        }
        #[cfg(not(all(feature = "transport-link-unixpipe", unix)))]
        refuse_unbuilt_instruction(
            &doc,
            "transport/link/unixpipe/file_access_mask",
            never_states_nothing,
        )?;
        if let Some(value) = honoured(&doc, "plugins_loading/search_dirs") {
            out.plugin_search_dirs = Some(
                crate::plugin_search_dirs::LibSearchDirs::from_json5(value).map_err(|_| {
                    ConfigIngestError::WrongType {
                        path: "plugins_loading/search_dirs",
                        expected: crate::plugin_search_dirs::LIB_SEARCH_DIRS_SHAPE,
                    }
                })?,
            );
            named.push("plugins_loading/search_dirs");
        }
        // The aggregates a node's sessions declare under, read where the build has the inclusion
        // test that applies them (`CAPABILITY_HONOURED_KEYS`).
        #[cfg(feature = "keyexpr-includes")]
        for (path, slot) in [
            ("aggregation/subscribers", &mut out.aggregation_subscribers),
            ("aggregation/publishers", &mut out.aggregation_publishers),
        ] {
            if let Some(value) = honoured(&doc, path) {
                *slot = keyexpr_list_of(value, path)?;
                named.push(path);
            }
        }
        #[cfg(not(feature = "keyexpr-includes"))]
        for path in ["aggregation/subscribers", "aggregation/publishers"] {
            refuse_unbuilt_instruction(&doc, path, is_empty_list)?;
        }
        // The keys a node's transports count payloads under, read where the build counts them
        // (`CAPABILITY_HONOURED_KEYS`).
        #[cfg(feature = "transport-stats")]
        if let Some(value) = honoured(&doc, "stats/filters") {
            out.stats_filters = stats_filters_of(value)?;
            named.push("stats/filters");
        }
        #[cfg(not(feature = "transport-stats"))]
        refuse_unbuilt_instruction(&doc, "stats/filters", is_empty_list)?;
        // `adminspace` is a block rather than a field: an absent block is not
        // `enabled: false`, which is why the struct models it as an Option and
        // why `enabled: false` here erases the block: a library session has no
        // admin space to apply its permissions to. The ingest keeps them apart
        // for the daemon reading, which turns the admin space on over the file.
        let admin_enabled = want_bool(&doc, "adminspace/enabled")?;
        let admin_read = want_bool(&doc, "adminspace/permissions/read")?;
        let admin_write = want_bool(&doc, "adminspace/permissions/write")?;
        // Read all three unconditionally rather than only under `enabled`: a
        // document that sets a permission without the flag would otherwise be
        // neither honoured NOR reported ignored, which is the one outcome this
        // whole partition exists to make impossible.
        for (key, present) in [
            ("adminspace/enabled", admin_enabled.is_some()),
            ("adminspace/permissions/read", admin_read.is_some()),
            ("adminspace/permissions/write", admin_write.is_some()),
        ] {
            if present {
                named.push(key);
            }
        }
        let admin_described =
            admin_enabled.is_some() || admin_read.is_some() || admin_write.is_some();
        let adminspace_permissions = AdminspaceConfig {
            read: admin_read.unwrap_or(true),
            write: admin_write.unwrap_or(false),
        };
        if admin_described && admin_enabled != Some(false) {
            out.adminspace = Some(adminspace_permissions);
        }

        // A capability's key this build was made without reached here only as upstream's default,
        // and nothing applied it, so it is reported as ignored by this build.
        let mut ignored: Vec<String> = leaves
            .into_iter()
            .filter(|p| !honours_config_key(p) || !config_key_in_build(p))
            .collect();
        ignored.dedup();
        Ok(ZenohConfigIngest {
            config: out,
            named,
            ignored,
            stated_for_other_modes: other_modes,
            adminspace_permissions,
            reading,
            daemon_overrode: Vec::new(),
        })
    }
}

fn push_endpoints(endpoints: &[String], out: &mut String) {
    out.push('[');
    for (i, e) in endpoints.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        escape_into(e, out);
    }
    out.push(']');
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Item 751 — read one `gateway/south` value the way an operator writes it.
    fn south(text: &str) -> Result<SouthPartition, ConfigIngestError> {
        gateway_south_of(&wz_session_core::json5::parse(text).expect("the value is JSON5"))
    }

    /// The width `transport/link/tx/sequence_number_resolution` states is held to the build's
    /// `sn-resolution` domain as the policy is: each width the domain holds is read, and each it
    /// leaves out is refused at the key by name, so it never reaches a session.
    #[test]
    fn a_sequence_number_width_outside_the_domain_is_refused_at_the_key() {
        use crate::policy::SnResolution;
        use wz_session_core::policy_binding::PolicyValue;
        for width in SnResolution::WIDTHS {
            let doc = format!(
                r#"{{ "transport": {{ "link": {{ "tx": {{ "sequence_number_resolution": "{}" }} }} }} }}"#,
                width.zenoh_name()
            );
            let read = ZenohNodeConfig::from_json5(&doc).map(|ingest| ingest.config.sn_resolution);
            if <SnResolution as PolicyValue>::DOMAIN.contains(width) {
                assert_eq!(read, Ok(width), "{doc}");
            } else {
                assert_eq!(
                    read,
                    Err(ConfigIngestError::OutOfRange {
                        path: "transport/link/tx/sequence_number_resolution",
                        value: width.zenoh_name().into(),
                    }),
                    "{doc}"
                );
            }
        }
    }

    /// Item 751 — the preset, in each spelling the pinned zenohd starts on, and
    /// the near-misses it refuses.
    #[test]
    fn the_south_preset_is_auto_in_the_spellings_upstream_reads() {
        for text in [r#""auto""#, "null", "{ auto: null }"] {
            assert_eq!(south(text), Ok(SouthPartition::Auto), "{text}");
        }
        for text in [
            r#""Auto""#,
            "{}",
            "{ auto: {} }",
            "{ auto: [] }",
            "{ auto: null, x: 1 }",
            "7",
        ] {
            assert!(south(text).is_err(), "{text} is refused upstream");
        }
    }

    /// Item 751 — `gateway_south_json` is the inverse of `gateway_south_of`: each
    /// partition below, written and read back, is the partition that was written.
    /// The argv expansion and the config emitter both take their text from it, so
    /// a spelling the reader would not take back is a node that refuses its own
    /// flag.
    #[test]
    fn a_south_partition_is_written_in_a_spelling_the_reader_takes_back() {
        for text in [
            r#""auto""#,
            "[]",
            "[{}]",
            "[{ filters: [] }]",
            "[{ filters: [{}] }]",
            r#"[{ filters: [{ modes: [] }] }]"#,
            r#"[{ filters: [{ modes: ["router", "client"], negated: true }] }]"#,
            r#"[{ filters: [{ interfaces: ["eth0", "wlan0"] }] }]"#,
            r#"[{ filters: [{ zids: ["cc", "1234abcd"] }] }, { filters: [{ modes: ["peer"] }] }]"#,
            r#"[{ filters: [{ region_names: ["edge", "dc.1"] }] }]"#,
            r#"[{ filters: [{ modes: ["peer"], interfaces: ["lo"], zids: ["aa"], region_names: ["r"], negated: true }, { modes: ["client"] }] }]"#,
        ] {
            let want = south(text).unwrap_or_else(|e| panic!("{text}: {e}"));
            let written = gateway_south_json(&want);
            assert_eq!(south(&written).as_ref(), Ok(&want), "{text} -> {written}");
        }
    }

    /// Item 751 — a partition a file states reaches the config's field, and the
    /// emitter writes it back: the key is read, named, and not lost on a round
    /// trip. A silent file leaves the preset.
    #[cfg(feature = "routing-router-hat")]
    #[test]
    fn the_south_partition_is_read_from_a_file_and_survives_the_emitter() {
        let silent = ZenohNodeConfig::from_json5("{}").expect("an empty document reads");
        assert_eq!(silent.config.gateway_south, SouthPartition::Auto);
        assert!(!silent.named.contains(&"gateway/south"));

        let source = r#"{ gateway: { south: [{ filters: [{ modes: ["peer"] }] }] } }"#;
        let read = ZenohNodeConfig::from_json5(source).expect("the partition reads");
        assert!(read.named.contains(&"gateway/south"), "{:?}", read.named);
        assert!(read.ignored.is_empty(), "{:?}", read.ignored);
        let SouthPartition::Custom(subregions) = &read.config.gateway_south else {
            panic!(
                "a custom partition was stated: {:?}",
                read.config.gateway_south
            );
        };
        assert_eq!(subregions.len(), 1);

        let again = ZenohNodeConfig::from_json5(&read.config.to_json5()).expect("it round-trips");
        assert_eq!(again.config.gateway_south, read.config.gateway_south);
        // A document the reader refuses is refused whole, not read as the preset.
        assert!(ZenohNodeConfig::from_json5(r#"{ gateway: { south: 7 } }"#).is_err());
    }

    /// The emitter states `gateway/south` where the build reads it back: the preset only under
    /// the region hats, and a partition in every build, which a build without them refuses by
    /// the key's name rather than reading it as the preset.
    #[test]
    fn the_south_partition_is_emitted_where_the_build_reads_it() {
        let preset = ZenohNodeConfig::default().to_json5();
        let document = wz_session_core::json5::parse(&preset).expect("the emitter writes JSON5");
        assert_eq!(
            document.get("gateway").is_some(),
            cfg!(feature = "routing-router-hat"),
            "{preset}"
        );
        let read = ZenohNodeConfig::from_json5(&preset).expect("the preset reads back");
        assert!(read.ignored.is_empty(), "{:?}", read.ignored);

        let partitioned = ZenohNodeConfig {
            gateway_south: south(r#"[{ filters: [{ modes: ["peer"] }] }]"#).expect("a partition"),
            ..ZenohNodeConfig::default()
        };
        let written = partitioned.to_json5();
        assert!(written.contains("\"gateway\""), "{written}");
        let again = ZenohNodeConfig::from_json5(&written);
        #[cfg(feature = "routing-router-hat")]
        assert_eq!(
            again
                .expect("the partition reads back")
                .config
                .gateway_south,
            partitioned.gateway_south
        );
        #[cfg(not(feature = "routing-router-hat"))]
        assert!(
            matches!(
                again,
                Err(ConfigIngestError::NotInBuild {
                    path: "gateway/south",
                    ..
                })
            ),
            "{again:?}"
        );
    }

    /// `transport/multicast/compression/enabled` reaches the config's field, is named and not
    /// ignored, is a key the C ABI session honours, and survives the emitter; a silent file
    /// leaves upstream's `false`.
    #[test]
    fn multicast_compression_is_read_named_and_survives_the_emitter() {
        const KEY: &str = "transport/multicast/compression/enabled";
        let silent = ZenohNodeConfig::from_json5("{}").expect("an empty document reads");
        assert!(!silent.config.multicast_compression);
        assert!(!silent.named.contains(&KEY));

        let source = r#"{ transport: { multicast: { compression: { enabled: true } } } }"#;
        let read = ZenohNodeConfig::from_json5(source).expect("the key reads");
        assert!(read.config.multicast_compression);
        assert!(read.named.contains(&KEY), "{:?}", read.named);
        assert!(read.ignored.is_empty(), "{:?}", read.ignored);
        assert!(C_ABI_SESSION_HONOURED_KEYS.contains(&KEY));
        assert!(!UNHONOURED_UPSTREAM_CONFIG_KEYS.contains(&KEY));

        let again = ZenohNodeConfig::from_json5(&read.config.to_json5()).expect("it round-trips");
        assert!(again.config.multicast_compression);
        assert!(again.named.contains(&KEY));
        // The sibling `qos` the same table carries is not lost by writing the new key beside it.
        assert_eq!(again.config.multicast_qos, read.config.multicast_qos);
    }

    /// `transport/multicast/max_sessions` reaches the config's field, is named and not ignored,
    /// is a key the node honours, and survives the emitter; a silent file leaves upstream's 1000.
    /// Zero is a cap upstream's `usize` takes, so it is read; a value that is no count is refused
    /// by the key's name, as upstream's deserializer refuses it.
    #[test]
    fn multicast_max_sessions_is_read_named_and_survives_the_emitter() {
        const KEY: &str = "transport/multicast/max_sessions";
        let silent = ZenohNodeConfig::from_json5("{}").expect("an empty document reads");
        assert_eq!(silent.config.multicast_max_sessions, 1_000);
        assert!(!silent.named.contains(&KEY));

        let read =
            ZenohNodeConfig::from_json5(r#"{ transport: { multicast: { max_sessions: 9 } } }"#)
                .expect("the key reads");
        assert_eq!(read.config.multicast_max_sessions, 9);
        assert!(read.named.contains(&KEY), "{:?}", read.named);
        assert!(read.ignored.is_empty(), "{:?}", read.ignored);
        assert!(HONOURED_CONFIG_KEYS.contains(&KEY));
        assert!(!UNHONOURED_UPSTREAM_CONFIG_KEYS.contains(&KEY));
        assert!(!UNHONOURED_BEYOND_WZ.contains(&KEY));
        assert!(UNHONOURED_DISPOSITIONS.iter().all(|(key, ..)| *key != KEY));

        let again = ZenohNodeConfig::from_json5(&read.config.to_json5()).expect("it round-trips");
        assert_eq!(again.config.multicast_max_sessions, 9);
        assert!(again.named.contains(&KEY));

        let none =
            ZenohNodeConfig::from_json5(r#"{ transport: { multicast: { max_sessions: 0 } } }"#)
                .expect("zero is a cap");
        assert_eq!(none.config.multicast_max_sessions, 0);

        for (doc, wrong_type) in [
            (
                r#"{ transport: { multicast: { max_sessions: "9" } } }"#,
                true,
            ),
            (
                r#"{ transport: { multicast: { max_sessions: true } } }"#,
                true,
            ),
            (
                r#"{ transport: { multicast: { max_sessions: -1 } } }"#,
                false,
            ),
            (
                r#"{ transport: { multicast: { max_sessions: 1.5 } } }"#,
                false,
            ),
        ] {
            let err = ZenohNodeConfig::from_json5(doc).expect_err(doc);
            let by_name = if wrong_type {
                matches!(err, ConfigIngestError::WrongType { path: KEY, .. })
            } else {
                matches!(err, ConfigIngestError::OutOfRange { path: KEY, .. })
            };
            assert!(by_name, "{doc} -> {err:?}");
        }
    }

    /// Each key a session applies is read from a document that states another value than
    /// upstream's default, named, and not reported ignored; a silent document leaves upstream's
    /// defaults. The case list is the list, so a key added to one and not the other fails here.
    #[test]
    fn every_session_key_is_read_named_and_not_ignored() {
        let silent = ZenohNodeConfig::from_json5("{}").expect("an empty document reads");
        assert_eq!(silent.config.shm_init_mode, ShmInitMode::Lazy);
        assert_eq!(silent.config.shm_message_size_threshold, 3072);
        assert_eq!(
            silent.config.shm_optimised_messages,
            ["put", "query", "reply"]
        );
        assert!(silent.config.publication_qos.is_empty());
        for key in SESSION_HONOURED_KEYS {
            assert!(!silent.named.contains(key), "{key}");
        }

        let cases: &[(&str, &str)] = &[
            (
                "qos/publication",
                r#"{ qos: { publication: [ { key_exprs: ["a/**"], config: { priority: "data_high" } } ] } }"#,
            ),
            (
                "transport/shared_memory/mode",
                r#"{ transport: { shared_memory: { mode: "init" } } }"#,
            ),
            (
                "transport/shared_memory/transport_optimization/message_size_threshold",
                r#"{ transport: { shared_memory: { transport_optimization: { message_size_threshold: 64 } } } }"#,
            ),
            (
                "transport/shared_memory/transport_optimization/messages",
                r#"{ transport: { shared_memory: { transport_optimization: { messages: ["put"] } } } }"#,
            ),
        ];
        let covered: Vec<&str> = cases.iter().map(|(key, _)| *key).collect();
        assert_eq!(covered, SESSION_HONOURED_KEYS);
        for (key, doc) in cases {
            let read = ZenohNodeConfig::from_json5(doc).unwrap_or_else(|e| panic!("{key}: {e}"));
            assert!(read.named.contains(key), "{key}: {:?}", read.named);
            assert!(read.ignored.is_empty(), "{key}: {:?}", read.ignored);
            assert_ne!(
                read.config, silent.config,
                "{key} parsed but changed nothing"
            );
            assert!(honours_config_key(key), "{key}");
            assert!(!UNHONOURED_UPSTREAM_CONFIG_KEYS.contains(key), "{key}");
        }
    }

    /// A `qos/publication` item carries every setting upstream's has, a `null` setting is one
    /// left unset, and the shapes upstream's deserialization refuses are refused here at the key.
    #[test]
    fn a_publication_qos_item_reads_every_setting_and_refuses_what_upstream_refuses() {
        let read = ZenohNodeConfig::from_json5(
            r#"{ qos: { publication: [
                { key_exprs: ["a/**", "b/c"], config: { congestion_control: "block",
                  priority: "real_time", express: true, reliability: "best_effort",
                  allowed_destination: "remote" } },
                { key_exprs: [], config: { priority: null, express: null } }
            ] } }"#,
        )
        .expect("a list zenoh reads");
        assert_eq!(
            read.config.publication_qos,
            vec![
                PublicationQosItemConf {
                    key_exprs: vec!["a/**".to_owned(), "b/c".to_owned()],
                    config: PublicationQosConf {
                        congestion_control: Some(CongestionControl::Block),
                        priority: Some(Priority::RealTime),
                        express: Some(true),
                        reliable: Some(false),
                        allowed_destination: Some(Locality::Remote),
                    },
                },
                PublicationQosItemConf {
                    key_exprs: Vec::new(),
                    config: PublicationQosConf::default(),
                },
            ]
        );
        for bad in [
            r#"[{ key_exprs: ["a//b"], config: {} }]"#,
            r#"[{ key_exprs: "a", config: {} }]"#,
            r#"[{ config: {} }]"#,
            r#"[{ key_exprs: ["a"] }]"#,
            r#"[{ key_exprs: ["a"], config: { priority: "control" } }]"#,
            r#"[{ key_exprs: ["a"], config: { allowed_destination: "elsewhere" } }]"#,
            r#"[{ key_exprs: ["a"], config: { express: "yes" } }]"#,
        ] {
            let doc = format!("{{ qos: {{ publication: {bad} }} }}");
            assert!(
                matches!(
                    ZenohNodeConfig::from_json5(&doc),
                    Err(ConfigIngestError::WrongType { .. })
                ),
                "{bad} is refused upstream"
            );
        }
        for (doc, key) in [
            (
                r#"{ transport: { shared_memory: { mode: "eager" } } }"#,
                "mode",
            ),
            (
                r#"{ transport: { shared_memory: { transport_optimization: { messages: ["nope"] } } } }"#,
                "messages",
            ),
            (
                r#"{ transport: { shared_memory: { transport_optimization: { message_size_threshold: -1 } } } }"#,
                "message_size_threshold",
            ),
        ] {
            assert!(
                ZenohNodeConfig::from_json5(doc).is_err(),
                "{key}: {doc} is refused upstream"
            );
        }
        // CONTROL: an empty message list is upstream's plain `Vec`, and reads.
        let none = ZenohNodeConfig::from_json5(
            r#"{ transport: { shared_memory: { transport_optimization: { messages: [] } } } }"#,
        )
        .expect("an empty list reads");
        assert!(none.config.shm_optimised_messages.is_empty());
    }

    /// `open/return_conditions/declares` is read, named and written back beside its sibling
    /// `connect_scouted`, which the same block carries, and it is the C-ABI peer open that
    /// honours it. Absent it leaves `None`, which the open reads as upstream's `true`.
    #[test]
    fn open_declares_is_read_named_and_survives_the_emitter() {
        const KEY: &str = "open/return_conditions/declares";
        let silent = ZenohNodeConfig::from_json5("{}").expect("an empty document reads");
        assert_eq!(silent.config.open_declares, None);
        assert!(!silent.named.contains(&KEY));

        let source =
            r#"{ open: { return_conditions: { declares: false, connect_scouted: true } } }"#;
        let read = ZenohNodeConfig::from_json5(source).expect("the key reads");
        assert_eq!(read.config.open_declares, Some(false));
        assert_eq!(read.config.open_connect_scouted, Some(true));
        assert!(read.named.contains(&KEY), "{:?}", read.named);
        assert!(read.ignored.is_empty(), "{:?}", read.ignored);
        assert!(C_ABI_SESSION_HONOURED_KEYS.contains(&KEY));
        assert!(!UNHONOURED_UPSTREAM_CONFIG_KEYS.contains(&KEY));

        // The block carries both keys written back, and either alone.
        let again = ZenohNodeConfig::from_json5(&read.config.to_json5()).expect("it round-trips");
        assert_eq!(again.config.open_declares, Some(false));
        assert_eq!(again.config.open_connect_scouted, Some(true));
        let alone =
            ZenohNodeConfig::from_json5(r#"{ open: { return_conditions: { declares: true } } }"#)
                .expect("the key reads alone");
        let again = ZenohNodeConfig::from_json5(&alone.config.to_json5()).expect("round-trips");
        assert_eq!(again.config.open_declares, Some(true));
        assert_eq!(again.config.open_connect_scouted, None);
    }

    /// Item 751 — a list of subregions, each filter field read into the value
    /// the placement compares: roles as a matcher, zids as the wire bytes
    /// zenoh's hex names, names and interfaces as given.
    #[test]
    fn a_south_list_reads_each_field_of_each_filter() {
        let read = south(
            r#"[
                { filters: [ { modes: ["peer", "router"], negated: true } ] },
                { filters: [ { zids: ["a1b2"] }, { interfaces: ["lo"], region_names: ["east"] } ] },
                {},
                { filters: [] },
            ]"#,
        )
        .expect("a valid partition");
        assert_eq!(
            read,
            SouthPartition::Custom(vec![
                SouthSubregion {
                    filters: Some(vec![RegionFilter {
                        modes: Some(WhatAmIMatcher::empty().peer().router()),
                        negated: true,
                        ..RegionFilter::default()
                    }]),
                },
                SouthSubregion {
                    filters: Some(vec![
                        RegionFilter {
                            // `a1b2` is the id 0xa1b2, whose wire bytes are
                            // little-endian.
                            zids: Some(vec![vec![0xb2, 0xa1]]),
                            ..RegionFilter::default()
                        },
                        RegionFilter {
                            interfaces: Some(vec!["lo".to_string()]),
                            region_names: Some(vec!["east".to_string()]),
                            ..RegionFilter::default()
                        },
                    ]),
                },
                SouthSubregion { filters: None },
                SouthSubregion {
                    filters: Some(vec![]),
                },
            ])
        );
        assert_eq!(south("[]"), Ok(SouthPartition::Custom(vec![])));
    }

    /// Item 751 — serde's positional forms, which the pinned zenohd starts on:
    /// a subregion as `[filters]`, a filter as four or five fields in order.
    #[test]
    fn a_south_list_takes_the_positional_forms_serde_takes() {
        let want = SouthPartition::Custom(vec![SouthSubregion {
            filters: Some(vec![RegionFilter {
                modes: Some(WhatAmIMatcher::empty().peer()),
                ..RegionFilter::default()
            }]),
        }]);
        assert_eq!(
            south(r#"[ [ [ [["peer"], null, null, null] ] ] ]"#),
            Ok(want)
        );
        assert_eq!(
            south(r#"[ { filters: [ [["peer"], null, null, null, true] ] } ]"#)
                .map(|p| matches!(p, SouthPartition::Custom(s) if s[0].filters.as_ref().unwrap()[0].negated)),
            Ok(true)
        );
        for text in [
            "[ [] ]",
            "[ [ null, 1 ] ]",
            r#"[ { filters: [ [ ["peer"], null, null ] ] } ]"#,
            r#"[ { filters: [ [ ["peer"], null, null, null, true, 1 ] ] } ]"#,
        ] {
            assert!(south(text).is_err(), "{text} is refused upstream");
        }
    }

    /// Item 751 — every refusal the pinned zenohd was measured to make on this
    /// key, field by field.
    #[test]
    fn a_south_list_refuses_what_upstream_refuses() {
        for text in [
            "[ { foo: 1 } ]",
            "[ null ]",
            r#"[ { filters: [ { modes: "peer" } ] } ]"#,
            r#"[ { filters: [ { modes: ["Peer"] } ] } ]"#,
            "[ { filters: [ { zids: [] } ] } ]",
            r#"[ { filters: [ { zids: ["ABC"] } ] } ]"#,
            r#"[ { filters: [ { zids: ["0a"] } ] } ]"#,
            r#"[ { filters: [ { zids: ["100000000000000000000000000000000"] } ] } ]"#,
            "[ { filters: [ { interfaces: [] } ] } ]",
            "[ { filters: [ { interfaces: [1] } ] } ]",
            "[ { filters: [ { region_names: [] } ] } ]",
            r#"[ { filters: [ { region_names: [""] } ] } ]"#,
            r#"[ { filters: [ { region_names: ["aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"] } ] } ]"#,
            "[ { filters: [ { negated: null } ] } ]",
            r#"[ { filters: [ { negated: "yes" } ] } ]"#,
            "[ { filters: [ { bogus: 1 } ] } ]",
            r#"[ { filters: [ { modes: ["peer"], modes: ["router"] } ] } ]"#,
            r#"[ { filters: { modes: ["peer"] } } ]"#,
            "[ { filters: [ null ] } ]",
            "[ { filters: [], filters: [] } ]",
        ] {
            assert!(south(text).is_err(), "{text} is refused upstream");
        }
        for text in [
            "[ { filters: null } ]",
            "[ { filters: [ {} ] } ]",
            "[ { filters: [ { modes: [] } ] } ]",
            r#"[ { filters: [ { zids: ["+1"] } ] } ]"#,
            r#"[ { filters: [ { zids: ["ffffffffffffffffffffffffffffffff"] } ] } ]"#,
            r#"[ { filters: [ { interfaces: [""] } ] } ]"#,
            r#"[ { filters: [ { modes: ["peer", "peer"] } ] } ]"#,
            "[ { filters: [ { modes: null, interfaces: null, zids: null, region_names: null } ] } ]",
        ] {
            assert!(south(text).is_ok(), "{text} is accepted upstream");
        }
    }

    /// R3064 -- the clock map a document means: the role it names is replaced and the others keep
    /// zenoh's shipped values, and a document that never names the key means the shipped map WHOLE,
    /// which for a router is ON. The third case is the one a read of
    /// [`ZenohNodeConfig::timestamping`] alone gets wrong, since that field reads `false` for
    /// silence; the fourth is the per-role table form.
    #[test]
    fn the_clock_map_a_document_means_follows_the_role_it_names_and_the_shipped_default_otherwise()
    {
        use crate::node_clock::TimestampingEnabled;
        let map = |doc: &str| {
            ZenohNodeConfig::from_json5(doc)
                .expect("the document parses")
                .timestamping_enabled()
        };

        assert_eq!(
            map(r#"{ "mode": "peer", "timestamping": { "enabled": true } }"#),
            TimestampingEnabled {
                router: true,
                peer: true,
                client: false
            },
            "a peer that states true turns its OWN entry on and leaves the others shipped"
        );
        assert_eq!(
            map(r#"{ "mode": "router", "timestamping": { "enabled": false } }"#),
            TimestampingEnabled {
                router: false,
                peer: false,
                client: false
            },
            "a router that states false turns its own entry off"
        );
        assert_eq!(
            map(r#"{ "mode": "router" }"#),
            TimestampingEnabled::default(),
            "silence is the shipped map, and a router's shipped entry is ON"
        );
        assert!(
            map(r#"{ "mode": "peer", "timestamping": { "enabled": { "router": false, "peer": true } } }"#)
                .get(wz_codecs::whatami::WhatAmI::Peer),
            "the per-role table is read at the row this node plays"
        );
    }

    #[test]
    fn a_default_config_is_zenohs_own_defaults() {
        let c = ZenohNodeConfig::default();
        assert!(c.validate().is_empty(), "{:?}", c.validate());
        let json = c.to_json5();
        // The values are zenoh's, so the emit must reproduce them literally.
        assert!(json.contains("\"batch_size\": 65535"), "{json}");
        assert!(json.contains("\"lease\": 10000"), "{json}");
        assert!(json.contains("\"max_links\": 1"), "{json}");
        assert!(json.contains("\"qos\": { \"enabled\": true }"), "{json}");
        assert!(json.contains("\"mode\": \"peer\""), "{json}");
        // Omitted rather than defaulted: an absent adminspace block and an
        // emitted `enabled: false` are different instructions to zenoh.
        assert!(!json.contains("adminspace"), "{json}");
    }

    #[test]
    fn endpoints_render_as_a_json_array() {
        let c = ZenohNodeConfig::default()
            .listening_on("tcp/127.0.0.1:7447")
            .connecting_to("quic/example:7447")
            .with_multicast_scouting(false)
            .with_adminspace(true, false);
        let json = c.to_json5();
        assert!(
            json.contains("\"listen\": { \"endpoints\": [\"tcp/127.0.0.1:7447\"] }"),
            "{json}"
        );
        assert!(
            json.contains("\"connect\": { \"endpoints\": [\"quic/example:7447\"] }"),
            "{json}"
        );
        assert!(
            json.contains("\"adminspace\": { \"enabled\": true, \"permissions\": { \"read\": true, \"write\": false } }"),
            "{json}"
        );
        assert!(c.validate().is_empty(), "{:?}", c.validate());
    }

    #[test]
    fn the_validator_names_each_defect() {
        let c = ZenohNodeConfig {
            multicast_scouting: false,
            ..Default::default()
        };
        assert_eq!(c.validate(), vec![ConfigDefect::Unreachable]);

        let c = ZenohNodeConfig::default().listening_on("carrier-pigeon/aviary:1");
        assert_eq!(
            c.validate(),
            vec![ConfigDefect::UnknownProtocol {
                endpoint: String::from("carrier-pigeon/aviary:1"),
                protocol: String::from("carrier-pigeon"),
                list: EndpointList::Listen,
            }]
        );

        let c = ZenohNodeConfig::default().listening_on("tcp-no-slash");
        assert_eq!(
            c.validate(),
            vec![ConfigDefect::MalformedEndpoint {
                endpoint: String::from("tcp-no-slash"),
                list: EndpointList::Listen,
            }]
        );

        let c = ZenohNodeConfig::default()
            .listening_on("tcp/127.0.0.1:7447")
            .listening_on("tcp/127.0.0.1:7447");
        assert_eq!(
            c.validate(),
            vec![ConfigDefect::DuplicateListenEndpoint {
                endpoint: String::from("tcp/127.0.0.1:7447"),
            }]
        );

        // zenoh's own config states these two are incompatible, and the
        // measured zenohd refuses to start on the pair.
        let c = ZenohNodeConfig {
            lowlatency: true,
            ..Default::default()
        };
        assert!(
            c.qos,
            "the default carries qos, which is what makes the pair a conflict"
        );
        assert_eq!(c.validate(), vec![ConfigDefect::QosWithLowlatency]);

        let c = ZenohNodeConfig {
            batch_size: 0,
            lease_ms: 0,
            keep_alive: 0,
            accept_timeout_ms: 0,
            accept_pending: 0,
            max_links: 0,
            ..Default::default()
        };
        assert_eq!(
            c.validate(),
            vec![
                ConfigDefect::ZeroBatchSize,
                ConfigDefect::ZeroLease,
                ConfigDefect::ZeroKeepAlive,
                ConfigDefect::ZeroAcceptTimeout,
                ConfigDefect::ZeroAcceptPending,
                ConfigDefect::ZeroMaxLinks
            ]
        );
    }

    #[test]
    fn every_declared_protocol_passes_and_a_typo_of_one_does_not() {
        for proto in ZENOH_LINK_PROTOCOLS {
            let c = ZenohNodeConfig::default().listening_on(format!("{proto}/x:1"));
            assert!(
                c.validate().is_empty(),
                "{proto} was rejected: {:?}",
                c.validate()
            );
            // One character off must NOT pass — otherwise the check is a
            // prefix match dressed up as a set membership.
            let c = ZenohNodeConfig::default().listening_on(format!("{proto}x/x:1"));
            assert!(!c.validate().is_empty(), "{proto}x was accepted");
        }
    }

    // R2070 (open-debt item 487) — the two directions of this module disagree
    // about the SAME file, and each half of this test is one of them. Before
    // this round only the emit half existed, so a config naming a scheme this
    // build has no backend for passed clean and failed at bind instead.
    #[test]
    fn a_scheme_the_build_cannot_open_is_a_defect_for_a_wz_node_but_not_for_an_emit() {
        let c = ZenohNodeConfig::default().listening_on("vsock/2:7447");
        // EMIT: unchanged, and it must stay unchanged — a stock zenohd carries
        // vsock whatever this binary was built with.
        assert!(
            c.validate().is_empty(),
            "the emit verdict narrowed: {:?}",
            c.validate()
        );
        // WZ NODE: the same file, judged for a reader that can only open tcp.
        assert_eq!(
            c.validate_for_build(Some(&["tcp"])),
            vec![ConfigDefect::ProtocolNotCompiledIn {
                endpoint: String::from("vsock/2:7447"),
                protocol: String::from("vsock"),
                list: EndpointList::Listen,
            }]
        );
        // A scheme the reader DOES carry is not a defect — otherwise the check
        // would be "any endpoint at all" wearing a protocol's name.
        let c = ZenohNodeConfig::default().listening_on("tcp/127.0.0.1:7447");
        assert!(
            c.validate_for_build(Some(&["tcp"])).is_empty(),
            "{:?}",
            c.validate_for_build(Some(&["tcp"]))
        );
        // A scheme NOBODY carries stays exactly one defect. Two lines for one
        // typo would be the reader repeating itself at start-up refusal time.
        let c = ZenohNodeConfig::default().listening_on("carrier-pigeon/aviary:1");
        assert_eq!(
            c.validate_for_build(Some(&["tcp"])),
            vec![ConfigDefect::UnknownProtocol {
                endpoint: String::from("carrier-pigeon/aviary:1"),
                protocol: String::from("carrier-pigeon"),
                list: EndpointList::Listen,
            }]
        );
        // CONNECT endpoints are judged too, not just listen — the harm is
        // symmetric (a dial that cannot be made is a node alone forever).
        let c = ZenohNodeConfig::default().connecting_to("ws/example.org:7447");
        assert_eq!(
            c.validate_for_build(Some(&["tcp", "udp"])),
            vec![ConfigDefect::ProtocolNotCompiledIn {
                endpoint: String::from("ws/example.org:7447"),
                protocol: String::from("ws"),
                list: EndpointList::Connect,
            }]
        );
    }

    // R2070 (open-debt item 487) — the census is only worth anything if it
    // says what the BUILD does rather than what a list says, so the oracle
    // here is `bind_locator` itself, asked once per upstream scheme. Gated on
    // the session-open module's own predicate: without it there is nothing to
    // ask, which is exactly the case `compiled_in_link_schemes` answers with
    // an empty set.
    #[cfg(all(feature = "transport-link-tcp", feature = "transport-unicast"))]
    #[tokio::test]
    async fn the_compiled_in_scheme_census_agrees_with_what_bind_locator_does() {
        use crate::session_open::{
            bind_endpoint, COMPILED_IN_LINK_SCHEMES, NOT_COMPILED_IN_MARKER,
        };

        // One probe endpoint per scheme, each chosen so that a build which DOES
        // carry the backend leaves nothing behind: port 0 for the IP family
        // (an ephemeral bind, dropped at once), a path under `/proc` for the
        // two filesystem schemes (no directory can be made there, so no socket
        // can be left), and a device name that is not a tty for serial.
        const PROBES: &[(&str, &str)] = &[
            ("tcp", "tcp/127.0.0.1:0"),
            ("udp", "udp/127.0.0.1:0"),
            ("tls", "tls/127.0.0.1:0"),
            ("quic", "quic/127.0.0.1:0"),
            ("serial", "serial//dev/wz-no-such-tty#baudrate=9600"),
            ("unixsock-stream", "unixsock-stream//proc/wz-no-dir/x.sock"),
            ("unixpipe", "unixpipe//proc/wz-no-dir/x.pipe"),
            ("vsock", "vsock/2:0"),
            ("ws", "ws/127.0.0.1:0"),
        ];

        // The population is the UPSTREAM surface, so a scheme zenoh gains
        // arrives here as a missing probe rather than as silence.
        for proto in ZENOH_LINK_PROTOCOLS {
            assert!(
                PROBES.iter().any(|(scheme, _)| scheme == proto),
                "{proto} has no probe: a scheme entered ZENOH_LINK_PROTOCOLS \
                 without anyone deciding whether this build can open it"
            );
        }
        // And the census may not name a scheme the upstream list does not —
        // the ratchet that keeps `quic-datagram` from acquiring a scheme of
        // its own here while its link crate keeps sharing `"quic"`.
        for scheme in COMPILED_IN_LINK_SCHEMES {
            assert!(
                ZENOH_LINK_PROTOCOLS.contains(scheme),
                "{scheme} is compiled in but is not a scheme stock zenoh carries"
            );
        }

        for (scheme, endpoint) in PROBES {
            let refusal = match bind_endpoint(endpoint).await {
                Ok(listener) => {
                    drop(listener);
                    None
                }
                // Every other failure — no cert, address unavailable, no such
                // device — means the backend IS here and the address is not.
                Err(e) => {
                    let message = e.to_string();
                    message.contains(NOT_COMPILED_IN_MARKER).then_some(message)
                }
            };
            assert_eq!(
                refusal.is_none(),
                COMPILED_IN_LINK_SCHEMES.contains(scheme),
                "{scheme}: the census says compiled-in={}, but bind_endpoint({endpoint:?}) says {}",
                COMPILED_IN_LINK_SCHEMES.contains(scheme),
                if refusal.is_some() {
                    "the backend is absent"
                } else {
                    "the backend is here"
                },
            );
            // And the SECOND column of the catalogue is checked against the
            // arm's own words. Each cfg-off arm names the feature that would
            // turn it on, a literal sitting beside the `#[cfg(feature = ...)]`
            // the compiler checks — so a scheme paired with the wrong feature
            // here is caught by the refusal itself rather than by a second
            // copy of the pairing. Nothing else reads that column, which is
            // how a hint like "enable transport-link-tls" could otherwise end
            // up printed for a `ws/...` endpoint.
            if let Some(message) = refusal {
                let feature = link_scheme_feature(scheme)
                    .unwrap_or_else(|| panic!("{scheme} is refusable but has no catalogue entry"));
                assert!(
                    message.contains(feature),
                    "{scheme}: the catalogue says {feature}, but the arm refusing it says {message:?}"
                );
            }
        }
    }

    // R2070b (open-debt item 486) — the topology pass. Every defect is stated
    // as a PAIR: the case that must be reported, and the neighbouring case
    // that must NOT be, because each of these three has a legitimate shape one
    // character away from it and a false positive here tells an operator their
    // working deployment is broken.
    fn node(mode: WhatAmI, id: &str) -> ZenohNodeConfig {
        ZenohNodeConfig {
            mode,
            id: Some(String::from(id)),
            multicast_scouting: false,
            ..Default::default()
        }
    }

    // R2117 (open-debt item 498) — the FRAGMENT. Every case below is stated as
    // a pair for the reason the closed-deployment cases above are: widening a
    // listener set can only ever silence a defect, so each control is the
    // shape that must stay red.
    #[test]
    fn a_fragment_attached_to_a_declared_outside_listener_checks_out() {
        // The ordinary shape this project is measured against: wz clients
        // attached to a stock zenohd somebody else runs.
        let a = node(WhatAmI::Client, "A").connecting_to("tcp/10.0.0.9:7447");
        let b = node(WhatAmI::Client, "B").connecting_to("tcp/10.0.0.9:7447");
        let set = [a, b];

        // CONTROL — read as CLOSED, this is two defects and a third: both
        // dials dangle and nothing accepts. That is the state item 498 filed.
        let closed = validate_topology(&set);
        assert_eq!(
            closed.len(),
            3,
            "the closed reading must still refuse a fragment: {closed:?}"
        );
        assert!(closed.contains(&TopologyDefect::NoNodeAccepts {
            nodes: vec![String::from("A"), String::from("B")],
        }));

        // Declared, it is a working deployment, and the report SAYS what it
        // assumed rather than reading like a set that answers for itself.
        let verdict = validate_topology_with_external(&set, &[String::from("tcp/10.0.0.9:7447")]);
        assert!(
            verdict.defects.is_empty(),
            "a declared outside listener must answer these dials: {:?}",
            verdict.defects
        );
        assert_eq!(
            verdict.externally_answered,
            vec![
                ExternallyAnswered {
                    node: String::from("A"),
                    endpoint: String::from("tcp/10.0.0.9:7447"),
                },
                ExternallyAnswered {
                    node: String::from("B"),
                    endpoint: String::from("tcp/10.0.0.9:7447"),
                },
            ],
            "a green verdict over a fragment must name the assumption it rests on"
        );
    }

    #[test]
    fn a_declaration_that_answers_nothing_is_reported_rather_than_free() {
        // The whole reason widening is safe: it costs something. A stray
        // declaration cannot sit there quietly silencing the next typo.
        let a = node(WhatAmI::Client, "A").connecting_to("tcp/10.0.0.9:7447");
        let verdict = validate_topology_with_external(
            std::slice::from_ref(&a),
            &[
                String::from("tcp/10.0.0.9:7447"),
                String::from("tcp/10.0.0.8:7447"),
            ],
        );
        assert_eq!(
            verdict.defects,
            vec![TopologyDefect::UnusedExternalListener {
                endpoint: String::from("tcp/10.0.0.8:7447"),
            }],
            "an external declaration nothing dials must be named: {:?}",
            verdict.defects
        );

        // CONTROL — the declaration that DID answer is not reported, so the
        // check is about being unused rather than about being declared.
        let verdict = validate_topology_with_external(&[a], &[String::from("tcp/10.0.0.9:7447")]);
        assert!(verdict.defects.is_empty(), "{:?}", verdict.defects);
    }

    #[test]
    fn a_declaration_the_set_already_answers_is_named_against_the_node_that_answers_it() {
        let dialer = node(WhatAmI::Client, "A").connecting_to("tcp/10.0.0.5:7447");
        let listener = node(WhatAmI::Router, "R").listening_on("tcp/10.0.0.5:7447");
        let verdict = validate_topology_with_external(
            &[dialer, listener],
            &[String::from("tcp/10.0.0.5:7447")],
        );
        assert_eq!(
            verdict.defects,
            vec![TopologyDefect::ExternalShadowsListener {
                endpoint: String::from("tcp/10.0.0.5:7447"),
                node: String::from("R"),
            }],
            "the reader must be sent to the config that makes the declaration \
             wrong: {:?}",
            verdict.defects
        );
        // And the dial is NOT credited to the outside, because the set answers
        // it -- crediting it would send someone to a machine that has nothing
        // to do with this deployment.
        assert!(verdict.externally_answered.is_empty());
    }

    #[test]
    fn a_declaration_this_reader_cannot_parse_is_named_rather_than_dropped() {
        // Dropping it would widen nothing while the operator believes it did,
        // and the dial would come back dangling with no hint that the typo is
        // in their own argv.
        let a = node(WhatAmI::Client, "A").connecting_to("tcp/10.0.0.9:7447");
        let verdict = validate_topology_with_external(&[a], &[String::from("not-an-endpoint")]);
        assert!(
            verdict
                .defects
                .contains(&TopologyDefect::MalformedExternalListener {
                    endpoint: String::from("not-an-endpoint"),
                }),
            "an unparseable declaration must be named: {:?}",
            verdict.defects
        );
        // And the dial it failed to cover is still dangling, so the operator
        // gets both halves of what went wrong.
        assert!(verdict
            .defects
            .contains(&TopologyDefect::DanglingConnectTarget {
                node: String::from("A"),
                endpoint: String::from("tcp/10.0.0.9:7447"),
            }));
    }

    #[test]
    fn an_empty_declaration_leaves_the_closed_reading_exactly_as_it_was() {
        // The property every existing caller depends on: `validate_topology`
        // is this function with no declarations, and a set of clients with no
        // outside listener is still `NoNodeAccepts`.
        let a = node(WhatAmI::Client, "A").connecting_to("tcp/10.0.0.9:7447");
        let listener = node(WhatAmI::Router, "R").listening_on("tcp/10.0.0.5:7447");
        for set in [vec![a.clone()], vec![a, listener]] {
            assert_eq!(
                validate_topology(&set),
                validate_topology_with_external(&set, &[]).defects,
                "the closed reading must be the widened one over an empty set"
            );
        }
    }

    #[test]
    fn a_connect_target_nobody_listens_on_is_named_with_the_node_that_dials_it() {
        let dialer = node(WhatAmI::Client, "A").connecting_to("tcp/10.0.0.9:7447");
        let listener = node(WhatAmI::Router, "R").listening_on("tcp/10.0.0.5:7447");
        assert_eq!(
            validate_topology(&[dialer.clone(), listener.clone()]),
            vec![TopologyDefect::DanglingConnectTarget {
                node: String::from("A"),
                endpoint: String::from("tcp/10.0.0.9:7447"),
            }],
            "the dangling dial was not reported, or not against its dialer"
        );

        // CONTROL 1 — the same shape with the ports agreed is NOT a defect.
        let dialer = node(WhatAmI::Client, "A").connecting_to("tcp/10.0.0.5:7447");
        assert!(validate_topology(&[dialer, listener.clone()]).is_empty());

        // CONTROL 2 — a WILDCARD listen answers a dial addressed to a name it
        // could never be compared with. Ruling this a defect is the single
        // most likely way to break a real deployment, since `0.0.0.0` is what
        // a router listens on and a name is what its clients dial.
        let dialer = node(WhatAmI::Client, "A").connecting_to("tcp/router.example:7447");
        let wildcard = node(WhatAmI::Router, "R").listening_on("tcp/0.0.0.0:7447");
        assert!(
            validate_topology(&[dialer, wildcard]).is_empty(),
            "a wildcard listen was not credited with answering a named dial"
        );

        // CONTROL 3 — the PORT still decides. A wildcard on the wrong port
        // answers nothing, which is what keeps control 2 from being "anything
        // matches anything".
        let dialer = node(WhatAmI::Client, "A").connecting_to("tcp/router.example:7447");
        let wrong_port = node(WhatAmI::Router, "R").listening_on("tcp/0.0.0.0:7448");
        assert_eq!(
            validate_topology(&[dialer, wrong_port]),
            vec![TopologyDefect::DanglingConnectTarget {
                node: String::from("A"),
                endpoint: String::from("tcp/router.example:7447"),
            }]
        );

        // CONTROL 4 — the SCHEME decides too, on the same argument.
        let dialer = node(WhatAmI::Client, "A").connecting_to("udp/10.0.0.5:7447");
        assert_eq!(
            validate_topology(&[dialer, listener]),
            vec![TopologyDefect::DanglingConnectTarget {
                node: String::from("A"),
                endpoint: String::from("udp/10.0.0.5:7447"),
            }]
        );
    }

    #[test]
    fn two_nodes_claiming_one_concrete_address_collide_and_two_wildcards_do_not() {
        let a = node(WhatAmI::Peer, "A").listening_on("tcp/10.0.0.5:7447");
        let b = node(WhatAmI::Peer, "B").listening_on("tcp/10.0.0.5:7447");
        assert_eq!(
            validate_topology(&[a, b]),
            vec![TopologyDefect::ListenEndpointCollision {
                endpoint: String::from("tcp/10.0.0.5:7447"),
                nodes: vec![String::from("A"), String::from("B")],
            }],
            "the collision must name BOTH claimants, once"
        );

        // CONTROL 1 — two WILDCARD listens are two machines doing the ordinary
        // thing. This is the case that makes the check worth restricting.
        let a = node(WhatAmI::Peer, "A").listening_on("tcp/0.0.0.0:7447");
        let b = node(WhatAmI::Peer, "B").listening_on("tcp/0.0.0.0:7447");
        assert!(
            validate_topology(&[a, b]).is_empty(),
            "two wildcard binds were called a collision"
        );

        // CONTROL 2 — loopback likewise: two hosts each have their own.
        let a = node(WhatAmI::Peer, "A").listening_on("tcp/127.0.0.1:7447");
        let b = node(WhatAmI::Peer, "B").listening_on("tcp/127.0.0.1:7447");
        assert!(validate_topology(&[a, b]).is_empty());

        // CONTROL 3 — the SAME node listing an endpoint twice is already
        // `DuplicateListenEndpoint` from the per-node pass, and must not be
        // re-reported here as a collision with itself.
        let solo = node(WhatAmI::Peer, "A")
            .listening_on("tcp/10.0.0.5:7447")
            .listening_on("tcp/10.0.0.5:7447");
        assert!(
            validate_topology(std::slice::from_ref(&solo)).is_empty(),
            "a node colliding with itself is the per-node pass's finding"
        );
        assert_eq!(
            solo.validate(),
            vec![ConfigDefect::DuplicateListenEndpoint {
                endpoint: String::from("tcp/10.0.0.5:7447"),
            }],
            "and the per-node pass must still be the one that says it"
        );
    }

    #[test]
    fn a_set_of_only_clients_has_nobody_to_attach_to() {
        let a = node(WhatAmI::Client, "A").connecting_to("tcp/10.0.0.5:7447");
        let b = node(WhatAmI::Client, "B").connecting_to("tcp/10.0.0.5:7447");
        let defects = validate_topology(&[a.clone(), b.clone()]);
        assert!(
            defects.contains(&TopologyDefect::NoNodeAccepts {
                nodes: vec![String::from("A"), String::from("B")],
            }),
            "an all-client set was not called out: {defects:?}"
        );

        // CONTROL 1 — ONE router turns it into an ordinary deployment, and the
        // dangling dials go with it.
        let r = node(WhatAmI::Router, "R").listening_on("tcp/10.0.0.5:7447");
        assert!(validate_topology(&[a, b, r]).is_empty());

        // CONTROL 2 — an EMPTY set describes no deployment. Reporting it would
        // be answering a question nobody asked, and would make the defect fire
        // on every caller that has not read its files yet.
        assert!(validate_topology(&[]).is_empty());
    }

    #[test]
    fn the_topology_pass_is_silent_about_what_the_per_node_pass_already_says() {
        // A malformed endpoint, an unknown protocol, and a node with no way
        // out at all: three defects the per-node verdict names. Saying any of
        // them again here would make one typo look like two faults.
        let bad = ZenohNodeConfig {
            mode: WhatAmI::Peer,
            id: Some(String::from("A")),
            multicast_scouting: false,
            ..Default::default()
        }
        .connecting_to("tcp-no-slash")
        .connecting_to("carrier-pigeon/aviary:1");
        let per_node = bad.validate();
        assert!(
            per_node.len() >= 2,
            "the per-node pass stopped naming these: {per_node:?}"
        );
        assert!(
            validate_topology(std::slice::from_ref(&bad)).is_empty(),
            "the topology pass repeated a per-node defect"
        );
    }

    // R2070 (open-debt item 487) — the catalogue half. `LINK_SCHEME_FEATURES`
    // is prose in a const until something reads BOTH of its columns, and the
    // right reader for the second column is cargo's own manifest: a feature
    // that gets renamed (which has happened in this crate — the `zenoh-config`
    // / `zenoh-config-emit` divergence this comment used to log as open was
    // settled by R2161, open-debt item 198, onto the first spelling) would
    // otherwise leave a defect message telling an operator to enable a feature
    // that no longer exists. That rename is precisely the event this test
    // exists for, and it is the reason the manifest is read rather than
    // mirrored: this round moved a feature name and the assertion below is
    // what proves no scheme row was left pointing at the old one.
    #[test]
    fn every_scheme_names_a_cargo_feature_that_this_crate_actually_declares() {
        // The manifest is read from the SHIPPED file, not from a fixture, so
        // the assertion is about the crate rather than about a copy of it.
        const MANIFEST: &str = include_str!("../Cargo.toml");

        let mut catalogued: Vec<&str> = LINK_SCHEME_FEATURES.iter().map(|(s, _)| *s).collect();
        let mut upstream: Vec<&str> = ZENOH_LINK_PROTOCOLS.to_vec();
        catalogued.sort_unstable();
        upstream.sort_unstable();
        assert_eq!(
            catalogued, upstream,
            "the scheme catalogue and the upstream link list have diverged"
        );

        for (scheme, feature) in LINK_SCHEME_FEATURES {
            assert!(
                MANIFEST
                    .lines()
                    .any(|line| line.starts_with(&format!("{feature} ="))),
                "{scheme} names the {feature} feature, which this crate does not declare"
            );
            assert_eq!(link_scheme_feature(scheme), Some(*feature));
        }
        // A scheme wz has no backend for at all would answer `None`, and the
        // defect message would then end without a flag rather than with a
        // wrong one.
        assert_eq!(link_scheme_feature("carrier-pigeon"), None);

        // The message an operator reads must carry the flag, not merely the
        // diagnosis — that is the half the 2026-08-23 external review needed
        // and did not have.
        let named = ConfigDefect::ProtocolNotCompiledIn {
            endpoint: String::from("unixsock-stream//tmp/z.sock"),
            protocol: String::from("unixsock-stream"),
            list: EndpointList::Listen,
        }
        .to_string();
        assert!(
            named.contains("transport-link-unixsock"),
            "the defect did not name the feature: {named}"
        );
    }

    // R2070 — the census the binary actually answers with must agree with the
    // module's, which is what makes `compiled_in_link_schemes()` safe to call
    // from a caller that has no session-open module to reach into.
    #[test]
    fn the_always_compiled_accessor_answers_what_the_module_holds() {
        #[cfg(all(feature = "transport-link-tcp", feature = "transport-unicast"))]
        assert_eq!(
            crate::compiled_in_link_schemes(),
            crate::session_open::COMPILED_IN_LINK_SCHEMES
        );
        #[cfg(not(all(feature = "transport-link-tcp", feature = "transport-unicast")))]
        assert!(
            crate::compiled_in_link_schemes().is_empty(),
            "a build with no session-open module can open no scheme at all"
        );
    }

    #[test]
    fn wz_transport_parameters_carry_onto_the_emitted_node() {
        // Built by FIELD ASSIGNMENT, not a struct literal with
        // `..Default::default()`: under `routing-peer` `WzConfig` carries a
        // PRIVATE `interceptors` field, and the literal form then fails to
        // compile with E0451 — on that feature arm only, which is why Layer
        // C1bf's per-crate `--all-features` clippy is where it surfaces and
        // why clippy's `field_reassign_with_default` suggestion must be
        // declined here.
        #[allow(clippy::field_reassign_with_default)]
        let wz = {
            let mut wz = crate::config::WzConfig::default();
            wz.whatami = WhatAmI::Router;
            wz.batch_size = 4096;
            wz.lease_ms = 7000;
            wz
        };
        let z = ZenohNodeConfig::from_wz(&wz);
        assert_eq!(z.mode, WhatAmI::Router);
        assert_eq!(z.batch_size, wz.batch_size);
        assert_eq!(z.lease_ms, wz.lease_ms);
        let json = z.to_json5();
        assert!(json.contains("\"mode\": \"router\""), "{json}");
        assert!(
            json.contains(&format!("\"batch_size\": {}", wz.batch_size)),
            "{json}"
        );
        assert!(
            json.contains(&format!("\"lease\": {}", wz.lease_ms)),
            "{json}"
        );
    }

    /// The emit and the ingest are inverses over [`HONOURED_CONFIG_KEYS`].
    ///
    /// This is the property that keeps the two directions from drifting: a
    /// field added to the emitter and forgotten in the reader (or the reverse)
    /// breaks it without anyone having to remember to write a case for that
    /// field.
    #[test]
    fn emit_and_ingest_are_inverses_over_the_honoured_keys() {
        for original in [
            ZenohNodeConfig::default(),
            ZenohNodeConfig::default()
                .listening_on("tcp/127.0.0.1:7447")
                .listening_on("ws/0.0.0.0:8000")
                .connecting_to("quic/example:7447")
                .with_multicast_scouting(false)
                .with_adminspace(true, true),
            ZenohNodeConfig {
                mode: WhatAmI::Router,
                batch_size: 4096,
                lease_ms: 7000,
                sn_resolution: crate::policy::SnResolution::Bits8,
                tx_queue: wz_session_core::session_init_params::TxQueueConf {
                    batching: false,
                    allocation: wz_session_core::link::QueueAllocation::Init,
                    ..ZenohNodeConfig::default().tx_queue
                },
                max_links: 4,
                qos: false,
                lowlatency: true,
                compression: true,
                timestamping: true,
                ..ZenohNodeConfig::default()
            },
            // R311y845 — a node told to look somewhere else entirely, which is
            // the whole point of the three keys: emit it, read it back, and the
            // group has to survive the round trip.
            ZenohNodeConfig {
                scout_multicast_address: Some(String::from("224.0.0.99:7999")),
                scout_multicast_interface: Some(String::from("eth0")),
                scout_multicast_ttl: Some(4),
                ..ZenohNodeConfig::default()
            },
            ZenohNodeConfig {
                plugin_search_dirs: Some(crate::plugin_search_dirs::LibSearchDirs::default()),
                ..ZenohNodeConfig::default()
            },
        ] {
            let ingest = ZenohNodeConfig::from_json5(&original.to_json5())
                .unwrap_or_else(|e| panic!("{e} for {original:?}"));
            assert_eq!(ingest.config, original);
            // Nothing wz emits may be a key wz cannot read back.
            assert!(ingest.ignored.is_empty(), "{:?}", ingest.ignored);
        }
    }

    /// R311y845 — a scouting address that is not `<ip>:<port>` is REFUSED, not
    /// carried.
    ///
    /// Upstream types the key as a `SocketAddr` and so refuses the same
    /// documents at deserialization; keeping that refusal is what stops the
    /// worst outcome this key has, which is not a crash but a node that starts,
    /// prints `scouting/multicast/address` among its honoured keys, and is
    /// alone on the network because the value never resolved to a group.
    ///
    /// The PORT case is the one worth naming: `"224.0.0.99"` is a perfectly
    /// good address and a useless scouting socket, and it is exactly what an
    /// operator abbreviating the key would write.
    #[test]
    fn a_scouting_address_that_is_not_a_socket_is_refused_rather_than_carried() {
        for bad in [
            r#"{ "scouting": { "multicast": { "address": "224.0.0.99" } } }"#,
            r#"{ "scouting": { "multicast": { "address": "not-an-address" } } }"#,
            r#"{ "scouting": { "multicast": { "address": "" } } }"#,
            // A zenoh-pico locator, which names its group under another key of another library.
            r#"{ "scouting": { "multicast": { "address": "udp/224.0.0.99:7999" } } }"#,
        ] {
            let err = ZenohNodeConfig::from_json5(bad).unwrap_err();
            assert!(
                matches!(
                    err,
                    ConfigIngestError::WrongType {
                        path: "scouting/multicast/address",
                        ..
                    }
                ),
                "{bad} -> {err:?}"
            );
        }
        // The CONTROL: the same key with a port parses, so the refusals above
        // are attributable to the malformed value and not to the key itself
        // being unreadable.
        let ok = ZenohNodeConfig::from_json5(
            r#"{ "scouting": { "multicast": { "address": "224.0.0.99:7999" } } }"#,
        )
        .unwrap();
        assert_eq!(
            ok.config.scout_multicast_address.as_deref(),
            Some("224.0.0.99:7999")
        );
        // R3126 -- and a bracketed IPv6 socket parses as upstream's `SocketAddr` does; an
        // unbracketed one is no socket.
        let v6 = ZenohNodeConfig::from_json5(
            r#"{ "scouting": { "multicast": { "address": "[ff05::231]:7999" } } }"#,
        )
        .unwrap();
        assert_eq!(
            v6.config.scout_multicast_address.as_deref(),
            Some("[ff05::231]:7999")
        );
        assert!(ZenohNodeConfig::from_json5(
            r#"{ "scouting": { "multicast": { "address": "ff05::231:7999" } } }"#,
        )
        .is_err());
    }

    /// Every entry of [`HONOURED_CONFIG_KEYS`] is genuinely READ.
    ///
    /// The table is the SSOT for the ignored partition, so an entry the reader
    /// does not actually consult would report itself honoured while doing
    /// nothing — the exact failure the ignored list exists to prevent. Each
    /// key is driven to a value that differs from the default and the ingest
    /// is required to move.
    #[test]
    fn every_honoured_key_is_actually_read() {
        let cases: &[(&str, &str)] = &[
            ("mode", r#"{ "mode": "client" }"#),
            (
                "connect/endpoints",
                r#"{ "connect": { "endpoints": ["tcp/1.2.3.4:7447"] } }"#,
            ),
            (
                "listen/endpoints",
                r#"{ "listen": { "endpoints": ["tcp/1.2.3.4:7447"] } }"#,
            ),
            // R2567 — the usrpwd responder dictionary. Driven off a PATH that
            // need not exist: this reader takes the path and nothing else, and
            // the file is read later by `UsrPwdStore::from_dictionary_file`. A
            // fixture that required a real file would make config VALIDATION
            // depend on the machine validating it, which is the thing the
            // reader/loader split exists to avoid.
            (
                "transport/auth/usrpwd/dictionary_file",
                r#"{ "transport": { "auth": { "usrpwd": { "dictionary_file": "/etc/wz/creds" } } } }"#,
            ),
            // The usrpwd initiator credential, one fixture each: the reader takes each key
            // on its own, and a fixture naming both would let one key's arm stand for the
            // other's.
            (
                "transport/auth/usrpwd/user",
                r#"{ "transport": { "auth": { "usrpwd": { "user": "alice" } } } }"#,
            ),
            (
                "transport/auth/usrpwd/password",
                r#"{ "transport": { "auth": { "usrpwd": { "password": "s3cret" } } } }"#,
            ),
            // R2627 — the four pubkey identity keys, driven the way the
            // dictionary above is and for the same reason: the reader takes TEXT
            // and PATHS, and `keypair_from_config` pairs and decodes them later.
            // So these values are deliberately not valid PEM and name no real
            // file — a fixture needing a real key would make validating a config
            // depend on key material, and would be testing the loader here
            // rather than the reader. The loader has its own tests.
            (
                "transport/auth/pubkey/private_key_file",
                r#"{ "transport": { "auth": { "pubkey": { "private_key_file": "/etc/wz/pri.pem" } } } }"#,
            ),
            (
                "transport/auth/pubkey/private_key_pem",
                r#"{ "transport": { "auth": { "pubkey": { "private_key_pem": "PRIVATE" } } } }"#,
            ),
            (
                "transport/auth/pubkey/public_key_file",
                r#"{ "transport": { "auth": { "pubkey": { "public_key_file": "/etc/wz/pub.pem" } } } }"#,
            ),
            (
                "transport/auth/pubkey/public_key_pem",
                r#"{ "transport": { "auth": { "pubkey": { "public_key_pem": "PUBLIC" } } } }"#,
            ),
            (
                "scouting/multicast/enabled",
                r#"{ "scouting": { "multicast": { "enabled": false } } }"#,
            ),
            (
                "timestamping/enabled",
                r#"{ "timestamping": { "enabled": true } }"#,
            ),
            // R2626 — `true`, because the shipped default is `false` and this
            // gate requires the ingest to MOVE: a fixture naming the default
            // would report the key honoured while proving only that the reader
            // did not crash. Note the value is a PLAIN BOOL and not a mode
            // table — unlike its sibling above, upstream reads this one once.
            (
                "timestamping/drop_future_timestamp",
                r#"{ "timestamping": { "drop_future_timestamp": true } }"#,
            ),
            (
                "transport/unicast/max_links",
                r#"{ "transport": { "unicast": { "max_links": 7 } } }"#,
            ),
            // R2758 — 9, NOT the 1000 default, per the R2063 rule above: a
            // fixture naming the default reports the key honoured while
            // proving only that the reader did not crash. The ingest must MOVE.
            (
                "transport/unicast/max_sessions",
                r#"{ "transport": { "unicast": { "max_sessions": 9 } } }"#,
            ),
            // 2.5 s against upstream's ten.
            (
                "transport/unicast/open_timeout",
                r#"{ "transport": { "unicast": { "open_timeout": 2500 } } }"#,
            ),
            (
                "transport/unicast/lowlatency",
                r#"{ "transport": { "unicast": { "lowlatency": true } } }"#,
            ),
            (
                "transport/unicast/qos/enabled",
                r#"{ "transport": { "unicast": { "qos": { "enabled": false } } } }"#,
            ),
            (
                "transport/unicast/compression/enabled",
                r#"{ "transport": { "unicast": { "compression": { "enabled": true } } } }"#,
            ),
            (
                "transport/link/tx/batch_size",
                r#"{ "transport": { "link": { "tx": { "batch_size": 4096 } } } }"#,
            ),
            (
                "transport/link/tx/lease",
                r#"{ "transport": { "link": { "tx": { "lease": 7000 } } } }"#,
            ),
            // 16 bits against upstream's 32, so the ingest has to move.
            (
                "transport/link/tx/sequence_number_resolution",
                r#"{ "transport": { "link": { "tx": { "sequence_number_resolution": "16bit" } } } }"#,
            ),
            (
                "transport/link/tx/queue/size/control",
                r#"{ "transport": { "link": { "tx": { "queue": { "size": { "control": 3 } } } } } }"#,
            ),
            (
                "transport/link/tx/queue/size/real_time",
                r#"{ "transport": { "link": { "tx": { "queue": { "size": { "real_time": 3 } } } } } }"#,
            ),
            (
                "transport/link/tx/queue/size/interactive_high",
                r#"{ "transport": { "link": { "tx": { "queue": { "size": { "interactive_high": 3 } } } } } }"#,
            ),
            (
                "transport/link/tx/queue/size/interactive_low",
                r#"{ "transport": { "link": { "tx": { "queue": { "size": { "interactive_low": 3 } } } } } }"#,
            ),
            (
                "transport/link/tx/queue/size/data_high",
                r#"{ "transport": { "link": { "tx": { "queue": { "size": { "data_high": 3 } } } } } }"#,
            ),
            (
                "transport/link/tx/queue/size/data",
                r#"{ "transport": { "link": { "tx": { "queue": { "size": { "data": 3 } } } } } }"#,
            ),
            (
                "transport/link/tx/queue/size/data_low",
                r#"{ "transport": { "link": { "tx": { "queue": { "size": { "data_low": 3 } } } } } }"#,
            ),
            (
                "transport/link/tx/queue/size/background",
                r#"{ "transport": { "link": { "tx": { "queue": { "size": { "background": 3 } } } } } }"#,
            ),
            (
                "transport/link/tx/queue/congestion_control/drop/wait_before_drop",
                r#"{ "transport": { "link": { "tx": { "queue": { "congestion_control": { "drop": { "wait_before_drop": 2000 } } } } } } }"#,
            ),
            (
                "transport/link/tx/queue/congestion_control/drop/max_wait_before_drop_fragments",
                r#"{ "transport": { "link": { "tx": { "queue": { "congestion_control": { "drop": { "max_wait_before_drop_fragments": 40000 } } } } } } }"#,
            ),
            (
                "transport/link/tx/queue/congestion_control/block/wait_before_close",
                r#"{ "transport": { "link": { "tx": { "queue": { "congestion_control": { "block": { "wait_before_close": 6000000 } } } } } } }"#,
            ),
            // `false` against upstream's `true`.
            (
                "transport/link/tx/queue/batching/enabled",
                r#"{ "transport": { "link": { "tx": { "queue": { "batching": { "enabled": false } } } } } }"#,
            ),
            // 5 ms against upstream's 1.
            (
                "transport/link/tx/queue/batching/time_limit",
                r#"{ "transport": { "link": { "tx": { "queue": { "batching": { "time_limit": 5 } } } } } }"#,
            ),
            // `init` against upstream's `lazy`.
            (
                "transport/link/tx/queue/allocation/mode",
                r#"{ "transport": { "link": { "tx": { "queue": { "allocation": { "mode": "init" } } } } } }"#,
            ),
            (
                "transport/link/rx/max_message_size",
                r#"{ "transport": { "link": { "rx": { "max_message_size": 65536 } } } }"#,
            ),
            // Four widest batches of read storage; upstream's default is one.
            (
                "transport/link/rx/buffer_size",
                r#"{ "transport": { "link": { "rx": { "buffer_size": 262140 } } } }"#,
            ),
            (
                "adminspace/enabled",
                r#"{ "adminspace": { "enabled": true } }"#,
            ),
            (
                "adminspace/permissions/read",
                r#"{ "adminspace": { "enabled": true, "permissions": { "read": false } } }"#,
            ),
            (
                "adminspace/permissions/write",
                r#"{ "adminspace": { "enabled": true, "permissions": { "write": true } } }"#,
            ),
            // R311y844 — the ten wz already acted on and could not be told.
            ("id", r#"{ "id": "0102030405060708" }"#),
            ("namespace", r#"{ "namespace": "demo/ns" }"#),
            (
                "queries_default_timeout",
                r#"{ "queries_default_timeout": 12000 }"#,
            ),
            (
                "routing/interests/timeout",
                r#"{ "routing": { "interests": { "timeout": 9000 } } }"#,
            ),
            // R2633 — a NON-EMPTY list, for the reason the `routing/peer/mode`
            // row at the tail gives: the default is the empty list, so a fixture
            // stating `[]` would report the key honoured while proving only that
            // the reader did not crash. The weight is written UNQUOTED because
            // upstream's own commented example writes it quoted and a real
            // zenohd cannot load that (measured, R2633) — a fixture copied from
            // that comment would pin wz to a document zenoh refuses.
            (
                "routing/router/linkstate/transport_weights",
                r#"{ "routing": { "router": { "linkstate": { "transport_weights":
                     [ { "dst_zid": "1", "weight": 200 } ] } } } }"#,
            ),
            // R2650 — NON-EMPTY for the reason the weights row above gives: the
            // default here is the empty list too, so a fixture stating `[]` would
            // report the key honoured while proving only that the reader did not
            // crash. `size_limit` is UNQUOTED for that row's other reason.
            (
                "low_pass_filter",
                r#"{ "low_pass_filter": [ { "messages": ["put"],
                     "key_exprs": ["demo/**"], "size_limit": 8192 } ] }"#,
            ),
            // R2651 — NON-EMPTY for the reason the two rows above give: the
            // default is the empty list, so `[]` would report the key honoured
            // while proving only that the reader did not crash.
            (
                "downsampling",
                r#"{ "downsampling": [ { "messages": ["put"],
                     "rules": [ { "key_expr": "demo/**", "freq": 0.5 } ] } ] }"#,
            ),
            // `qos/network`, in the position `HONOURED_CONFIG_KEYS` lists it, with a rule that is
            // not the empty list so the ingest has to MOVE.
            (
                "qos/network",
                r#"{ "qos": { "network": [ { "messages": ["put"],
                     "overwrite": { "priority": "real_time" } } ] } }"#,
            ),
            // R2652 — the five `access_control/*` keys, each driven off a value
            // its own slice does not default to, and in the ALPHABETICAL order
            // `HONOURED_CONFIG_KEYS` lists them: this table's rows are compared
            // to that list as a SEQUENCE, so a row out of order reds here with
            // the whole surface printed twice.
            //
            // `allow` because the resolved default is `deny`, and `enabled` is
            // `true` because upstream's default is FALSE — both measured off a
            // real zenohd. A row stating the default would report the key
            // honoured while proving only that the reader parsed a scalar.
            (
                "access_control/default_permission",
                r#"{ "access_control": { "default_permission": "allow" } }"#,
            ),
            (
                "access_control/enabled",
                r#"{ "access_control": { "enabled": true } }"#,
            ),
            (
                "access_control/policies",
                r#"{ "access_control": { "policies": [ { "rules": ["r1"],
                     "subjects": ["s1"] } ] } }"#,
            ),
            (
                "access_control/rules",
                r#"{ "access_control": { "rules": [ { "id": "r1",
                     "key_exprs": ["demo/**"], "messages": ["put"],
                     "permission": "deny" } ] } }"#,
            ),
            (
                "access_control/subjects",
                r#"{ "access_control": { "subjects": [ { "id": "s1",
                     "usernames": ["alice"] } ] } }"#,
            ),
            ("scouting/timeout", r#"{ "scouting": { "timeout": 2500 } }"#),
            ("scouting/delay", r#"{ "scouting": { "delay": 1500 } }"#),
            (
                "open/return_conditions/connect_scouted",
                r#"{ "open": { "return_conditions": { "connect_scouted": false } } }"#,
            ),
            (
                "transport/multicast/qos/enabled",
                r#"{ "transport": { "multicast": { "qos": { "enabled": true } } } }"#,
            ),
            (
                "transport/multicast/max_sessions",
                r#"{ "transport": { "multicast": { "max_sessions": 9 } } }"#,
            ),
            (
                "transport/shared_memory/enabled",
                r#"{ "transport": { "shared_memory": { "enabled": false } } }"#,
            ),
            (
                "transport/link/tls/root_ca_certificate",
                r#"{ "transport": { "link": { "tls": { "root_ca_certificate": "/etc/ca.pem" } } } }"#,
            ),
            (
                "transport/link/tls/listen_certificate",
                r#"{ "transport": { "link": { "tls": { "listen_certificate": "/etc/srv.pem" } } } }"#,
            ),
            (
                "transport/link/tls/listen_private_key",
                r#"{ "transport": { "link": { "tls": { "listen_private_key": "/etc/srv.key" } } } }"#,
            ),
            // The mutual-TLS half of the tls block and the whitelist of link protocols, each
            // driven to a value that is not its default (`false`, `true`, absent, absent).
            (
                "transport/link/tls/connect_certificate",
                r#"{ "transport": { "link": { "tls": { "connect_certificate": "/etc/cli.pem" } } } }"#,
            ),
            (
                "transport/link/tls/connect_private_key",
                r#"{ "transport": { "link": { "tls": { "connect_private_key": "/etc/cli.key" } } } }"#,
            ),
            (
                "transport/link/tls/enable_mtls",
                r#"{ "transport": { "link": { "tls": { "enable_mtls": true } } } }"#,
            ),
            (
                "transport/link/tls/verify_name_on_connect",
                r#"{ "transport": { "link": { "tls": { "verify_name_on_connect": false } } } }"#,
            ),
            // The expiry teardown, to `true`; upstream's default is `false`.
            (
                "transport/link/tls/close_link_on_expiration",
                r#"{ "transport": { "link": { "tls": { "close_link_on_expiration": true } } } }"#,
            ),
            (
                "transport/link/protocols",
                r#"{ "transport": { "link": { "protocols": ["tls", "quic"] } } }"#,
            ),
            // R2593 — the four socket buffers, each to a size no kernel
            // defaults to.
            (
                "transport/link/tcp/so_rcvbuf",
                r#"{ "transport": { "link": { "tcp": { "so_rcvbuf": 4096 } } } }"#,
            ),
            (
                "transport/link/tcp/so_sndbuf",
                r#"{ "transport": { "link": { "tcp": { "so_sndbuf": 8192 } } } }"#,
            ),
            (
                "transport/link/tls/so_rcvbuf",
                r#"{ "transport": { "link": { "tls": { "so_rcvbuf": 4096 } } } }"#,
            ),
            (
                "transport/link/tls/so_sndbuf",
                r#"{ "transport": { "link": { "tls": { "so_sndbuf": 8192 } } } }"#,
            ),
            // The unixpipe FIFO mode, to 0o660 (decimal, upstream's spelling); absent is the
            // default.
            (
                "transport/link/unixpipe/file_access_mask",
                r#"{ "transport": { "link": { "unixpipe": { "file_access_mask": 432 } } } }"#,
            ),
            // R311y845 — WHERE the node looks. Each is driven to a value that
            // is NOT the upstream default (`224.0.0.224:7446` / `auto` / `1`),
            // so a reader that quietly kept the compiled-in group would fail
            // here instead of reporting the key honoured.
            (
                "scouting/multicast/address",
                r#"{ "scouting": { "multicast": { "address": "224.0.0.99:7999" } } }"#,
            ),
            (
                "scouting/multicast/interface",
                r#"{ "scouting": { "multicast": { "interface": "eth0" } } }"#,
            ),
            (
                "scouting/multicast/ttl",
                r#"{ "scouting": { "multicast": { "ttl": 4 } } }"#,
            ),
            // R311y846 — whether the node is FINDABLE. Driven to `false`, which
            // is the non-default (upstream's is `true`), so a reader that
            // hardcoded "always answer" fails here rather than reporting the key
            // honoured while ignoring what it said.
            (
                "scouting/multicast/listen",
                r#"{ "scouting": { "multicast": { "listen": false } } }"#,
            ),
            // R311y849 — the re-dial PACING. All three fields driven off
            // zenoh's own `1000 / 4000 / 2`, and the factor given as `1.5` so it
            // is a value `want_u64` could not have carried: a reader that read
            // the factor as an integer would fail here rather than report the
            // key honoured while rounding what the file said.
            (
                "connect/retry",
                r#"{ "connect": { "retry": { "period_init_ms": 250,
                                            "period_max_ms": 9000,
                                            "period_increase_factor": 1.5 } } }"#,
            ),
            // R2141 (open-debt item 223) — the two keys that make the multicast
            // plane DIAL. Each is driven off the default a document that says
            // nothing resolves to for THIS reader's default mode (`peer`):
            // `["router", "peer"]` and `Unique(Always)`.
            //
            // The matcher fixture is `["client"]` — a set the peer default does
            // NOT contain in either direction, so a reader that ignored the list
            // and installed the default fails here. The strategy fixture is the
            // TARGET TABLE, which is the shape that could not be represented at
            // all before this round: a reader that flattened it to one strategy
            // would parse the document and store a value that answers every
            // target alike.
            (
                "scouting/multicast/autoconnect",
                r#"{ "scouting": { "multicast": { "autoconnect": ["client"] } } }"#,
            ),
            (
                "scouting/multicast/autoconnect_strategy",
                r#"{ "scouting": { "multicast": { "autoconnect_strategy":
                     { "to_router": "always", "to_peer": "greater-zid" } } } }"#,
            ),
            // R2159 (open-debt item 229) — the connection-retry LIFECYCLE. Every
            // fixture here is a NON-default for this reader's default mode
            // (`peer`), which is what this gate requires of them and is also the
            // whole of what item 229 was: the defaults were parity already.
            //
            // `true` against a peer's `false`. A reader that hardcoded either
            // answer fails on one of the two `exit_on_failure` rows here.
            (
                "connect/exit_on_failure",
                r#"{ "connect": { "exit_on_failure": true } }"#,
            ),
            // `5000` against a peer's `-1`, and deliberately a POSITIVE number
            // rather than another negative: the three readings of this integer
            // are `< 0`, `== 0` and `> 0`, and only the third produces a
            // deadline a host can spend.
            (
                "connect/timeout_ms",
                r#"{ "connect": { "timeout_ms": 5000 } }"#,
            ),
            // `false` against every mode's `true`, so the two `exit_on_failure`
            // rows here push in OPPOSITE directions.
            (
                "listen/exit_on_failure",
                r#"{ "listen": { "exit_on_failure": false } }"#,
            ),
            // The bind pacing, driven off zenoh's `1000 / 4000 / 2` on all
            // three fields, with the factor given as `1.5` for `connect/retry`'s
            // reason: an integer-only reader would round it and still report the
            // key honoured.
            (
                "listen/retry",
                r#"{ "listen": { "retry": { "period_init_ms": 250,
                                           "period_max_ms": 9000,
                                           "period_increase_factor": 1.5 } } }"#,
            ),
            (
                "listen/timeout_ms",
                r#"{ "listen": { "timeout_ms": 1500 } }"#,
            ),
            // R2063 (open-debt item 214) — the non-default value, because this
            // gate requires the ingest to MOVE. A fixture naming the default
            // would report the key honoured while proving only that the reader
            // did not crash. R2896 (item 751): the default is now `peer-to-peer`,
            // so the `routing/peer/mode` row names `linkstate`.
            //
            // R2788 — one storage in the storage manager's document, every leaf
            // of which is one the partition calls honoured, so `ignored` stays
            // empty; a leaf it did not would fail this row by name.
            (
                "plugins",
                r#"{ "plugins": { "storage_manager": { "storages": { "demo":
                     { "key_expr": "demo/**", "volume": "memory" } } } } }"#,
            ),
            // By-name lookup on; the library's default is off.
            (
                "plugins_loading/enabled",
                r#"{ "plugins_loading": { "enabled": true } }"#,
            ),
            // §5.23 `adminspace-core` — a nested value with a number, so the
            // leaves below the key are exercised and `ignored` must stay empty.
            (
                "metadata",
                r#"{ "metadata": { "name": "strawberry", "floor": 3 } }"#,
            ),
            // Item 751 — a custom partition, because the shipped default is the
            // `auto` preset and this gate requires the ingest to MOVE. In the
            // table's order, which is `HONOURED_CONFIG_KEYS`'s.
            (
                "gateway/south",
                r#"{ "gateway": { "south": [{ "filters": [{ "modes": ["peer"] }] }] } }"#,
            ),
            (
                "plugins_loading/search_dirs",
                r#"{ "plugins_loading": { "search_dirs": ["/opt/wz/plugins"] } }"#,
            ),
            (
                "aggregation/subscribers",
                r#"{ "aggregation": { "subscribers": ["demo/**"] } }"#,
            ),
            (
                "aggregation/publishers",
                r#"{ "aggregation": { "publishers": ["demo/**"] } }"#,
            ),
            (
                "stats/filters",
                r#"{ "stats": { "filters": [{ "key": "demo/**" }] } }"#,
            ),
            // R2230 (items 579 / 582) — this row MOVED to the tail of the table
            // when the key left `HONOURED_CONFIG_KEYS` for
            // `WZ_EXTENSION_HONOURED_KEYS`. It is still driven, and driven the
            // same way: what the key MEANS to wz did not change, only whose
            // surface it is on. Dropping the row instead would have retired the
            // only proof that a honoured extension is genuinely read — which is
            // the exact failure this whole test exists to prevent, reintroduced
            // through the exemption list.
            (
                "routing/peer/mode",
                r#"{ "routing": { "peer": { "mode": "linkstate" } } }"#,
            ),
        ];
        // The case list IS the table, so a key added to one and not the other
        // fails here rather than going unmeasured. R2230 widened the table to
        // both honoured lists in ONE expression, so an extension key cannot be
        // added without a driving fixture any more than a surface key can.
        let covered: Vec<&str> = cases.iter().map(|(k, _)| *k).collect();
        let expected: Vec<&str> = HONOURED_CONFIG_KEYS
            .iter()
            .chain(WZ_EXTENSION_HONOURED_KEYS)
            .copied()
            .collect();
        assert_eq!(covered, expected);

        for (key, doc) in cases {
            // A capability's key in a build made without it: the same non-default value is an
            // instruction the build cannot carry out, refused by the key's name.
            if let Some((capability, false)) = config_key_capability(key) {
                let refused = ZenohNodeConfig::from_json5(doc).err();
                assert!(
                    matches!(
                        &refused,
                        Some(ConfigIngestError::NotInBuild { path, capability: named })
                            if path == key && *named == capability
                    ),
                    "{key} is out of this build and its fixture states an instruction: {refused:?}"
                );
                continue;
            }
            let ingest = ZenohNodeConfig::from_json5(doc).unwrap_or_else(|e| panic!("{key}: {e}"));
            assert!(
                ingest.ignored.is_empty(),
                "{key} reported ignored: {:?}",
                ingest.ignored
            );
            assert!(
                ingest.named.contains(key),
                "{key} was read but not reported as named: {:?}",
                ingest.named
            );
            assert_ne!(
                ingest.config,
                ZenohNodeConfig::default(),
                "{key} parsed but changed nothing"
            );
        }
    }

    /// The two aggregate lists are read in order, a member that is not a key
    /// expression is refused by the key, and the emitter writes what the reader
    /// takes back.
    #[cfg(feature = "keyexpr-includes")]
    #[test]
    fn the_aggregates_are_read_checked_and_survive_the_emitter() {
        let ingest = ZenohNodeConfig::from_json5(
            r#"{ aggregation: { subscribers: ["demo/a/**", "demo/**"], publishers: ["s/*/t"] } }"#,
        )
        .expect("two lists of key expressions");
        assert_eq!(
            ingest.config.aggregation_subscribers,
            ["demo/a/**", "demo/**"]
        );
        assert_eq!(ingest.config.aggregation_publishers, ["s/*/t"]);
        assert!(ingest.named.contains(&"aggregation/subscribers"));
        assert!(ingest.named.contains(&"aggregation/publishers"));
        let back = ZenohNodeConfig::from_json5(&ingest.config.to_json5()).unwrap();
        assert_eq!(back.config, ingest.config);
        assert!(back.ignored.is_empty(), "{:?}", back.ignored);

        for (path, doc) in [
            (
                "aggregation/subscribers",
                r#"{ aggregation: { subscribers: ["demo//x"] } }"#,
            ),
            (
                "aggregation/publishers",
                r#"{ aggregation: { publishers: ["a/**/*"] } }"#,
            ),
            (
                "aggregation/publishers",
                r#"{ aggregation: { publishers: "a" } }"#,
            ),
        ] {
            assert_eq!(
                ZenohNodeConfig::from_json5(doc).err(),
                Some(ConfigIngestError::WrongType {
                    path,
                    expected: "a list of key expressions",
                }),
                "{doc}"
            );
        }
    }

    /// `stats/filters` is read as upstream's filter list, its keys in order; a
    /// member with no key expression for `key` is refused, a field upstream does
    /// not know is not, and more filters than a transport counts under is refused
    /// by the key. The emitter writes what the reader takes back.
    #[cfg(feature = "transport-stats")]
    #[test]
    fn the_stats_filters_are_read_as_upstreams_list() {
        let ingest = ZenohNodeConfig::from_json5(
            r#"{ stats: { filters: [{ key: "home/**" }, { key: "garden/*", note: 1 }] } }"#,
        )
        .expect("a list of filters");
        assert_eq!(ingest.config.stats_filters, ["home/**", "garden/*"]);
        assert!(ingest.named.contains(&"stats/filters"));
        let back = ZenohNodeConfig::from_json5(&ingest.config.to_json5()).unwrap();
        assert_eq!(back.config, ingest.config);

        for bad in [
            r#"{ stats: { filters: "home/**" } }"#,
            r#"{ stats: { filters: ["home/**"] } }"#,
            r#"{ stats: { filters: [{ keys: "home/**" }] } }"#,
            r#"{ stats: { filters: [{ key: "home//x" }] } }"#,
        ] {
            assert!(
                matches!(
                    ZenohNodeConfig::from_json5(bad),
                    Err(ConfigIngestError::WrongType {
                        path: "stats/filters",
                        ..
                    })
                ),
                "{bad}"
            );
        }
        let many: Vec<String> = (0..=wz_session_core::stats::StatsKeyMatch::CAPACITY)
            .map(|i| format!("{{ key: \"k/{i}\" }}"))
            .collect();
        assert!(matches!(
            ZenohNodeConfig::from_json5(&format!(
                "{{ stats: {{ filters: [{}] }} }}",
                many.join(", ")
            )),
            Err(ConfigIngestError::OutOfRange {
                path: "stats/filters",
                ..
            })
        ));
    }

    /// `plugins_loading/search_dirs` is read in both of upstream's spellings, in
    /// order, and a member upstream's parser refuses is refused by the key.
    #[test]
    fn the_plugin_search_dirs_are_read_in_order_and_a_bad_member_is_refused() {
        use crate::plugin_search_dirs::{LibSearchDir, LibSearchDirs};
        let ingest = ZenohNodeConfig::from_json5(
            r#"{ plugins_loading: { search_dirs:
                 ["/a", { kind: "current_exe_parent" }, { kind: "path", value: "~/b" }] } }"#,
        )
        .expect("both spellings");
        assert_eq!(
            ingest.config.plugin_search_dirs,
            Some(LibSearchDirs::new(vec![
                LibSearchDir::Path(String::from("/a")),
                LibSearchDir::CurrentExeParent,
                LibSearchDir::Path(String::from("~/b")),
            ]))
        );
        assert!(ingest.named.contains(&"plugins_loading/search_dirs"));
        assert!(ingest.ignored.is_empty(), "{:?}", ingest.ignored);

        let silent = ZenohNodeConfig::from_json5("{}").unwrap();
        assert_eq!(
            silent.config.plugin_search_dirs, None,
            "silence searches the default list, and says so by naming none"
        );

        for bad in [
            r#"{ plugins_loading: { search_dirs: "/a" } }"#,
            r#"{ plugins_loading: { search_dirs: [{ kind: "elsewhere" }] } }"#,
            r#"{ plugins_loading: { search_dirs: [7] } }"#,
        ] {
            assert_eq!(
                ZenohNodeConfig::from_json5(bad).err(),
                Some(ConfigIngestError::WrongType {
                    path: "plugins_loading/search_dirs",
                    expected: crate::plugin_search_dirs::LIB_SEARCH_DIRS_SHAPE,
                }),
                "{bad}"
            );
        }
    }

    /// R2788 — the `plugins` section is read WHOLE, refused in the one shape
    /// upstream's loader refuses, and reported leaf by leaf wherever it names
    /// something no plugin of wz acts on.
    #[test]
    fn the_plugins_section_is_read_whole_and_reported_leaf_by_leaf() {
        let doc = r#"{ "plugins": {
            "rest": { "http_port": 8000 },
            "storage_manager": {
                "__required__": true,
                "backend_search_dirs": ["/lib"],
                "volumes": { "v": { "backend": "mem", "__required__": false, "root": "/x" } },
                "storages": { "s": {
                    "key_expr": "s/**", "strip_prefix": "s", "complete": true,
                    "volume": { "id": "v", "dir": "d" },
                    "garbage_collection": { "period": 5, "lifespan": 60 },
                    "replication": { "interval": 10 },
                    "typo_field": 1
                } }
            }
        } }"#;
        let ingest = ZenohNodeConfig::from_json5(doc).expect("a section of objects is read");
        assert!(ingest.named.contains(&"plugins"));
        assert_eq!(
            ingest
                .config
                .plugins
                .as_ref()
                .map(Json5Value::to_json5_text),
            Some(
                wz_session_core::json5::parse(doc)
                    .unwrap()
                    .get("plugins")
                    .unwrap()
                    .to_json5_text()
            ),
            "the section reaches the config whole, exactly as written"
        );
        assert_eq!(
            ingest.ignored,
            vec![
                "plugins/rest/http_port",
                "plugins/storage_manager/__required__",
                "plugins/storage_manager/backend_search_dirs",
                "plugins/storage_manager/storages/s/replication/interval",
                "plugins/storage_manager/storages/s/typo_field",
                "plugins/storage_manager/volumes/v/__required__",
            ],
            "exactly the leaves no plugin of wz acts on, and no other"
        );

        let empty = ZenohNodeConfig::from_json5(r#"{ "plugins": {} }"#).unwrap();
        assert_eq!(empty.config.plugins, Some(Json5Value::Object(Vec::new())));
        assert!(empty.ignored.is_empty() && empty.named.contains(&"plugins"));

        for bad in [r#"{ "plugins": 5 }"#, r#"{ "plugins": { "rest": 5 } }"#] {
            assert_eq!(
                ZenohNodeConfig::from_json5(bad),
                Err(ConfigIngestError::WrongType {
                    path: "plugins",
                    expected: "an object whose members are objects",
                }),
                "{bad}"
            );
        }
    }

    /// A resolved value is not an instruction: `qos` reads `true` out of a
    /// document that never mentioned it, so a caller that turns a config into
    /// actions has to be able to tell the two apart.
    #[test]
    fn what_the_document_said_is_distinguishable_from_what_it_defaulted_to() {
        let quiet = ZenohNodeConfig::from_json5(r#"{ "mode": "peer" }"#).unwrap();
        assert!(quiet.config.qos, "zenoh's default is on");
        assert_eq!(quiet.named, vec!["mode"]);

        let loud = ZenohNodeConfig::from_json5(
            r#"{ "mode": "peer", "transport": { "unicast": { "qos": { "enabled": true } } } }"#,
        )
        .unwrap();
        assert_eq!(loud.config, quiet.config, "the same resolved value ...");
        assert_eq!(
            loud.named,
            vec!["mode", "transport/unicast/qos/enabled"],
            "... reached two different ways"
        );

        // A null is zenoh's own spelling of "left unset", so it is not named.
        let nulled = ZenohNodeConfig::from_json5(
            r#"{ "mode": "peer", "transport": { "unicast": { "qos": { "enabled": null } } } }"#,
        )
        .unwrap();
        assert_eq!(nulled.named, vec!["mode"]);
    }

    /// An adminspace permission set without the `enabled` flag must be either
    /// honoured or reported — never silently dropped between the two.
    #[test]
    fn an_adminspace_permission_without_the_flag_is_not_lost_between_the_two_lists() {
        let ingest = ZenohNodeConfig::from_json5(
            r#"{ "adminspace": { "permissions": { "write": true } } }"#,
        )
        .unwrap();
        assert_eq!(
            ingest.config.adminspace,
            Some(AdminspaceConfig {
                read: true,
                write: true
            })
        );
        assert_eq!(ingest.named, vec!["adminspace/permissions/write"]);
        assert!(ingest.ignored.is_empty(), "{:?}", ingest.ignored);
    }

    /// A key wz does not model is APPLIED BY NOBODY and SAID OUT LOUD.
    ///
    /// The fixture states the TLS root CA, whose reader is a link's capability
    /// (`CAPABILITY_HONOURED_KEYS`), so it reads in a build with a link that holds
    /// certificate material.
    #[cfg(any(feature = "transport-link-tls", feature = "transport-link-quic"))]
    #[test]
    fn an_unmodelled_key_is_reported_rather_than_refused_or_swallowed() {
        let ingest = ZenohNodeConfig::from_json5(
            r#"{
                mode: "peer",
                transport: {
                    link: {
                        tls: { root_ca_certificate: "/etc/ca.pem" },
                        tx: { batch_size: 4096, threads: 8 },
                    },
                },
                queries_default_timeout: 10000,
                plugins: {},
            }"#,
        )
        .unwrap();
        // Refusing would make the reader useless against a real config.
        assert_eq!(ingest.config.batch_size, 4096);
        // Swallowing would let an operator believe a key took effect.
        //
        // R311y844 — the FIXTURE is unchanged and two of its four reported keys
        // left this list, which is the whole of that round: `queries_default_timeout`
        // and the TLS root CA were never keys wz could not act on, only keys
        // the reader had not been taught, so they are honoured now and the
        // document's remaining two (`plugins`, `transport/link/tx/threads`)
        // carry the property this test is about.
        //
        // R2788 — and `plugins` left it the same way: the reader carries the
        // section now, and an EMPTY one names nothing any plugin could ignore.
        // The fixture is unchanged again; `transport/link/tx/threads` still
        // carries the property on its own.
        assert_eq!(ingest.ignored, vec!["transport/link/tx/threads"]);
    }

    /// R311y849 — `connect/retry` is ONE census leaf holding THREE numbers, so
    /// a file may state any subset of them. What a partial block must not do is
    /// leave the unstated fields at zero: that is not a slower retry, it is a
    /// re-dial hot loop, and it is the value `RetryPolicy`'s hand-written
    /// `Default` exists to refuse.
    ///
    /// The three cases below are the three arms that can produce a policy, and
    /// the fourth — a block naming nothing — has to stay `None`, because that is
    /// the difference between "the file said nothing" and "the file asked for
    /// zenoh's defaults", which `to_json5` and the argv expansion both act on.
    #[test]
    fn a_partial_connect_retry_block_fills_the_rest_from_zenoh_defaults() {
        let base = crate::retry_period::RetryPolicy::ZENOH_DEFAULT;

        let only_init =
            ZenohNodeConfig::from_json5(r#"{ "connect": { "retry": { "period_init_ms": 25 } } }"#)
                .expect("a lone period_init_ms is a valid block");
        assert_eq!(
            only_init.config.connect_retry,
            Some(crate::retry_period::RetryPolicy {
                period_init_ms: 25,
                period_max_ms: base.period_max_ms,
                period_increase_factor: base.period_increase_factor,
            }),
            "an unstated ceiling must fall back to zenoh's, never to 0"
        );
        assert!(
            only_init.named.contains(&"connect/retry"),
            "any stated field means the file HAS an instruction here"
        );

        let only_factor = ZenohNodeConfig::from_json5(
            r#"{ "connect": { "retry": { "period_increase_factor": 1 } } }"#,
        )
        .expect("a lone factor is a valid block");
        assert_eq!(
            only_factor.config.connect_retry,
            Some(crate::retry_period::RetryPolicy {
                period_init_ms: base.period_init_ms,
                period_max_ms: base.period_max_ms,
                // `1` arrives as an integer token and must still read as a float.
                period_increase_factor: 1.0,
            })
        );

        // The subtree is named ONCE however many of its fields the file states —
        // the census denominator has one leaf here, not three.
        let all_three = ZenohNodeConfig::from_json5(
            r#"{ "connect": { "retry": { "period_init_ms": 1, "period_max_ms": 2,
                                        "period_increase_factor": 3 } } }"#,
        )
        .expect("a full block is valid");
        assert_eq!(
            all_three
                .named
                .iter()
                .filter(|k| **k == "connect/retry")
                .count(),
            1
        );

        // And the absence case: no `connect` block at all leaves `None`, which
        // is a different fact from zenoh's defaults even though it BEHAVES as
        // them.
        let silent = ZenohNodeConfig::from_json5(r#"{ "mode": "peer" }"#).expect("valid");
        assert_eq!(silent.config.connect_retry, None);
        assert!(!silent.named.contains(&"connect/retry"));
    }

    /// R311y849 — a typo INSIDE the honoured `connect/retry` subtree must be
    /// reported, not swallowed by the rule that lets the subtree's real fields
    /// through.
    ///
    /// The upstream behaviour this sits against was measured, not assumed: a
    /// real zenohd given `connect: { retry: { period_init_mss: 250 } }` STARTS,
    /// resolves `retry` to three nulls, and says nothing. So wz does not refuse
    /// it either -- the acceptance boundary stays upstream's -- and the whole
    /// value wz adds here is the sentence upstream never prints.
    #[test]
    fn a_typo_inside_the_retry_block_is_reported_rather_than_absorbed() {
        let ingest = ZenohNodeConfig::from_json5(
            r#"{ "connect": { "retry": { "period_init_ms": 25, "period_init_mss": 250 } } }"#,
        )
        .expect("upstream starts on this, so wz must not refuse it");
        assert_eq!(
            ingest.ignored,
            vec![String::from("connect/retry/period_init_mss")],
            "the misspelling did nothing and the operator has to be told"
        );
        assert_eq!(
            ingest
                .config
                .connect_retry
                .expect("the correctly spelled field still applies")
                .period_init_ms,
            25
        );
    }

    /// R311y849 — a factor that cannot be a number is a TYPE error here, while a
    /// factor that is a number but not a policy anyone means (below 1.0) is left
    /// to `--connect-retry`'s parser. Two boundaries, one owner each; this pins
    /// which one this layer keeps.
    #[test]
    fn a_non_finite_retry_factor_is_refused_but_a_shrinking_one_is_passed_on() {
        assert!(
            ZenohNodeConfig::from_json5(
                r#"{ "connect": { "retry": { "period_increase_factor": "fast" } } }"#
            )
            .is_err(),
            "a string is not a number"
        );
        let shrinking = ZenohNodeConfig::from_json5(
            r#"{ "connect": { "retry": { "period_increase_factor": 0.5 } } }"#,
        )
        .expect("0.5 is a number, so this layer carries it");
        assert_eq!(
            shrinking
                .config
                .connect_retry
                .expect("a policy")
                .period_increase_factor,
            0.5,
            "the refusal belongs to the flag parser, which every route goes \
             through -- deciding it twice is how the two answers drift"
        );
    }

    /// An empty section states nothing: upstream reads `transport_optimization: {}` into the
    /// section's defaults, so the document reads as a silent one, with nothing named or ignored.
    /// An empty object at a path that is no section is a key stock zenoh does not know, and is
    /// refused as one.
    #[test]
    fn an_empty_section_states_nothing_and_an_empty_unknown_key_is_refused() {
        let silent = ZenohNodeConfig::from_json5("{}").expect("an empty document reads");
        for doc in [
            r#"{ transport: { shared_memory: { transport_optimization: {} } } }"#,
            r#"{ transport: {} }"#,
            r#"{ scouting: { multicast: {} } }"#,
        ] {
            let read = ZenohNodeConfig::from_json5(doc).unwrap_or_else(|e| panic!("{doc}: {e}"));
            assert_eq!(read.config, silent.config, "{doc}");
            assert_eq!(read.named, silent.named, "{doc}");
            assert_eq!(read.ignored, silent.ignored, "{doc}");
        }
        assert_eq!(
            ZenohNodeConfig::from_json5(r#"{ transport: { not_a_section: {} } }"#).unwrap_err(),
            ConfigIngestError::UnknownKey {
                path: String::from("transport/not_a_section")
            }
        );
    }

    /// wz's ACCEPTANCE BOUNDARY is zenoh's: a key zenoh knows and wz does not
    /// honour is reported, a key NEITHER knows is refused.
    ///
    /// The second half is not symmetry for its own sake — it was measured. A
    /// real zenohd handed `transport: { link_unknown_to_wz: { .. } }` refuses
    /// to start: "unknown field `link_unknown_to_wz`, expected one of
    /// `unicast`, `multicast`, `link`, `shared_memory`, `auth`". A wz that
    /// accepted it would let a typo through on exactly the migration where the
    /// operator's old node caught it.
    #[test]
    fn a_key_stock_zenoh_refuses_is_refused_here_too() {
        for (doc, path) in [
            (
                r#"{ "transport": { "link_unknown_to_wz": { "nothing": true } } }"#,
                "transport/link_unknown_to_wz/nothing",
            ),
            // A near miss of a real key is the case that matters most.
            (r#"{ "modes": "peer" }"#, "modes"),
            (
                r#"{ "listen": { "endpoint": ["tcp/1.2.3.4:7447"] } }"#,
                "listen/endpoint",
            ),
        ] {
            assert_eq!(
                ZenohNodeConfig::from_json5(doc).unwrap_err(),
                ConfigIngestError::UnknownKey {
                    path: String::from(path)
                },
                "{doc}"
            );
        }

        // The descendant rule: an upstream key that resolves to `null` is an
        // opaque SUBTREE, and a config filling it in carries leaves below the
        // path the resolved tree shows. Refusing those would refuse valid
        // configs.
        //
        // R311y849 — `connect/retry/period_init_ms` LEFT this expectation, and
        // the departure is the round's result rather than a fixture repair: the
        // subtree is honoured now, so its fields are applied and reporting them
        // as ignored would be the false statement. The two that remain are still
        // filled-in subtrees of keys wz does not honour, which is what this
        // assertion is actually for -- a honoured subtree and an unhonoured one
        // must partition the same document differently, and this now shows both
        // in one call.
        //
        // §5.23 `adminspace-core` — `metadata/name` LEFT it too, for the same
        // reason: the value is carried whole and served back, so none of its
        // leaves is ignored. What remains is a leaf of a plugin wz does not run.
        let filled = ZenohNodeConfig::from_json5(
            r#"{ "connect": { "retry": { "period_init_ms": 1000 } },
                 "metadata": { "name": "strawberry" },
                 "plugins": { "rest": { "http_port": 8000 } } }"#,
        )
        .expect("a filled-in upstream subtree is a valid config");
        assert_eq!(filled.ignored, vec!["plugins/rest/http_port"]);
        assert_eq!(
            filled.config.metadata,
            Some(wz_session_core::json5::parse(r#"{ "name": "strawberry" }"#).unwrap()),
            "the value the document stated is the value carried"
        );
        assert_eq!(
            filled
                .config
                .connect_retry
                .expect("the honoured subtree applied")
                .period_init_ms,
            1000
        );
    }

    /// The parts of the upstream surface ([`HONOURED_SURFACE_PARTS`] and
    /// [`UNHONOURED_UPSTREAM_CONFIG_KEYS`]) are the surface, so they must be
    /// disjoint and each internally unique — a path in two would be honoured
    /// and reported at once — and their union is [`UPSTREAM_SURFACE_SIZE`].
    ///
    /// R2963 (open-debt item 843) — this used to chain the two lists by hand and
    /// was the only instrument that noticed R2957 take two keys out of both.
    #[test]
    fn the_parts_of_the_upstream_surface_do_not_overlap() {
        let mut all: Vec<&str> = upstream_surface().collect();
        let total = all.len();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), total, "a path appears in two parts");
        // Pinned as a value so a silently shrinking surface is visible here as
        // well as in the zenohd census; the literal and its history are on
        // [`UPSTREAM_SURFACE_SIZE`], where the scripts read it too.
        assert_eq!(total, UPSTREAM_SURFACE_SIZE);
        let mut unhonoured = UNHONOURED_UPSTREAM_CONFIG_KEYS.to_vec();
        unhonoured.sort_unstable();
        assert_eq!(
            unhonoured,
            UNHONOURED_UPSTREAM_CONFIG_KEYS.to_vec(),
            "the unhonoured list is compared against a sorted census, so it \
             has to be sorted itself"
        );
    }

    /// R2230 (open-debt items 579 / 582) — the wz-side half of what keeps
    /// [`WZ_EXTENSION_CONFIG_KEYS`] from being an exemption list.
    ///
    /// A list named "keys that do not count towards the surface" is the classic
    /// escape hatch: the cheapest way to make any surface gate green is to move
    /// the offending key into it. Two independent things have to hold, and this
    /// is the one that needs no zenohd, so it runs in every lane that compiles
    /// the crate rather than only in Layer Z:
    ///
    /// * the list is NON-EMPTY and disjoint from both halves of the surface, so
    ///   it can never be a second home for a key that is already counted;
    /// * every member is genuinely ACCEPTED — the drop-in claim that is the
    ///   entire reason the keys were not simply deleted. An operator's existing
    ///   file names them, and a wz that refused it would have paid the
    ///   denominator's honesty with the project's actual goal;
    /// * the honoured subset is honoured and the rest are REPORTED, which is
    ///   the partition `ignored` makes and the only signal an operator gets
    ///   that upstream retired the key under them.
    ///
    /// The other half — "upstream really does parse-and-discard these" — cannot
    /// be asserted here, because nothing in this crate knows what upstream
    /// does. `scripts/lib/upstream_carries_the_surface.py` asks the pinned
    /// binary. Splitting it this way is deliberate: a claim about zenoh is
    /// adjudicated by zenoh, and a claim about wz by wz.
    #[test]
    fn every_extension_key_is_accepted_and_says_which_kind_it_is() {
        assert!(
            !WZ_EXTENSION_CONFIG_KEYS.is_empty(),
            "an empty extension list would make every check below vacuous"
        );
        let mut sorted = WZ_EXTENSION_CONFIG_KEYS.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(
            sorted,
            WZ_EXTENSION_CONFIG_KEYS.to_vec(),
            "the extension list is sorted and unique, like both halves of the \
             surface it sits beside"
        );
        for key in WZ_EXTENSION_CONFIG_KEYS {
            assert!(
                !upstream_surface().any(|surface_key| surface_key == *key),
                "{key} is an extension AND on the upstream surface — it would \
                 be counted in the denominator it was moved out of"
            );
        }
        for key in WZ_EXTENSION_HONOURED_KEYS {
            assert!(
                WZ_EXTENSION_CONFIG_KEYS.contains(key),
                "{key} is a honoured extension that is not an extension"
            );
        }

        // Each key driven with the value shape upstream documented for it while
        // it was still a capability, because that is what an operator's file
        // carries. A nonsense shape here would prove only that wz did not crash.
        const DOCS: &[(&str, &str)] = &[
            (
                "routing/peer/linkstate/transport_weights",
                r#"{ "routing": { "peer": { "linkstate": { "transport_weights":
                     [ { "dst_zid": "1", "weight": 10 } ] } } } }"#,
            ),
            (
                "routing/peer/mode",
                // R2896 — the non-default value (`peer-to-peer` is the default).
                r#"{ "routing": { "peer": { "mode": "linkstate" } } }"#,
            ),
            (
                "routing/router/peers_failover_brokering",
                r#"{ "routing": { "router": { "peers_failover_brokering": true } } }"#,
            ),
        ];
        let covered: Vec<&str> = DOCS.iter().map(|(k, _)| *k).collect();
        assert_eq!(
            covered,
            WZ_EXTENSION_CONFIG_KEYS.to_vec(),
            "a key added to the extension list without a loading fixture would \
             be exempted from the surface AND unproven as accepted"
        );

        for (key, doc) in DOCS {
            let ingest = ZenohNodeConfig::from_json5(doc)
                .unwrap_or_else(|e| panic!("{key}: wz refused a file it used to accept: {e}"));
            if WZ_EXTENSION_HONOURED_KEYS.contains(key) {
                assert!(
                    ingest.named.contains(key),
                    "{key} is a honoured extension but was not reported named: {:?}",
                    ingest.named
                );
                assert!(
                    !ingest.ignored.iter().any(|p| p == key),
                    "{key} was applied and reported ignored at the same time"
                );
                assert_ne!(
                    ingest.config,
                    ZenohNodeConfig::default(),
                    "{key} parsed but changed nothing"
                );
            } else {
                assert!(
                    ingest.ignored.iter().any(|p| p == key),
                    "{key} is an unhonoured extension, so the operator has to be \
                     told it did nothing; ignored was {:?}",
                    ingest.ignored
                );
                assert!(
                    !ingest.named.contains(key),
                    "{key} is reported both applied and ignored"
                );
            }
        }
    }

    /// R2336 (open-debt item 15) — the wz-side half of
    /// [`UPSTREAM_INERT_CONFIG_KEYS`], written to the shape of the extension
    /// test above because it guards the same failure: a list that exempts keys
    /// from a denominator is the cheapest way to make a surface check green.
    ///
    /// What this can assert is what wz does — the list is non-empty, sorted,
    /// disjoint from every other bucket, and each member still LOADS and is
    /// REPORTED. What it cannot assert is the claim the keys were moved on,
    /// because nothing in this crate knows whether upstream reads a key;
    /// `scripts/lib/upstream_reads_the_surface.py` greps the pinned checkout
    /// for that, in both directions. A claim about zenoh is adjudicated by
    /// zenoh's source, a claim about wz by wz.
    ///
    /// R2650 — the `low_pass_filter` reader is EXACTLY as strict as upstream:
    /// not looser, which would accept a file zenohd refuses, and not stricter,
    /// which would refuse one it starts on.
    ///
    /// The REFUSALS carry the claim. An accept-only test would pass against a
    /// reader that took anything, and "as strict as upstream" is a statement
    /// about what is turned away.
    ///
    /// The first refusal is the sharp one. `declare_subscriber` is a perfectly
    /// good `AclMessage` and NOT a `DataMessage`, which is the vocabulary this
    /// key takes — so a reader that reused the ACL's nine here would accept it
    /// and diverge from zenohd on a document, in the direction the stock-config
    /// lane structurally cannot see: that lane only ever drives documents a real
    /// zenohd already starts on.
    #[cfg(feature = "access-quota")]
    #[test]
    fn the_low_pass_reader_refuses_exactly_what_upstream_refuses() {
        let ok = ZenohNodeConfig::from_json5(
            r#"{ low_pass_filter: [ { id: "f1", interfaces: ["lo"],
                 link_protocols: ["tcp"], flows: ["ingress"],
                 messages: ["put", "delete"], key_exprs: ["demo/**"],
                 size_limit: 8192 } ] }"#,
        )
        .expect("the shape a real zenohd starts on is accepted");
        assert_eq!(ok.config.low_pass_filter.len(), 1);
        let f = &ok.config.low_pass_filter[0];
        assert_eq!(f.id.as_deref(), Some("f1"));
        assert_eq!(f.messages, vec!["put", "delete"]);
        assert_eq!(f.key_exprs, vec!["demo/**"]);
        assert_eq!(f.size_limit, 8192);
        assert!(
            ok.named.contains(&"low_pass_filter"),
            "a document that states the key must report it NAMED, or the reader \
             honours it in the list and not in the report"
        );

        for (why, doc) in [
            (
                "an AclMessage kind that is not a DataMessage",
                r#"{ low_pass_filter: [ { messages: ["declare_subscriber"],
                     key_exprs: ["demo/**"], size_limit: 1 } ] }"#,
            ),
            (
                "a QUOTED size_limit, which is a type error upstream",
                r#"{ low_pass_filter: [ { messages: ["put"],
                     key_exprs: ["demo/**"], size_limit: "1" } ] }"#,
            ),
            (
                "a field upstream's deny_unknown_fields refuses",
                r#"{ low_pass_filter: [ { messages: ["put"],
                     key_exprs: ["demo/**"], size_limit: 1, nope: 1 } ] }"#,
            ),
            (
                "an EMPTY messages list, which is a NEVec upstream",
                r#"{ low_pass_filter: [ { messages: [],
                     key_exprs: ["demo/**"], size_limit: 1 } ] }"#,
            ),
            (
                "a missing size_limit, which upstream requires",
                r#"{ low_pass_filter: [ { messages: ["put"],
                     key_exprs: ["demo/**"] } ] }"#,
            ),
            (
                "a link protocol outside the vocabulary",
                r#"{ low_pass_filter: [ { messages: ["put"], key_exprs: ["x"],
                     size_limit: 1, link_protocols: ["carrier-pigeon"] } ] }"#,
            ),
            (
                "a flow outside the two directions",
                r#"{ low_pass_filter: [ { messages: ["put"], key_exprs: ["x"],
                     size_limit: 1, flows: ["sideways"] } ] }"#,
            ),
        ] {
            assert!(
                ZenohNodeConfig::from_json5(doc).is_err(),
                "the reader must refuse {why}"
            );
        }
    }

    /// `qos/network`, held to the boundary its siblings are: it reads what upstream reads and
    /// turns away what upstream turns away. The refusals are the claim; an accept-only test
    /// would pass a reader that took anything.
    ///
    /// The vocabulary is the sharp part. A `reply` is a `DataMessage` and not a
    /// `QosOverwriteMessage`, so a reader that reused the other interceptors' four kinds would
    /// accept an item a real zenohd refuses; a priority is a name or a number within `-7..=7`,
    /// and `control` is not one of the names.
    #[cfg(feature = "access-qos-overwrite")]
    #[test]
    fn the_qos_network_reader_refuses_exactly_what_upstream_refuses() {
        let ok = ZenohNodeConfig::from_json5(
            r#"{ qos: { network: [ { id: "q1", zids: ["38a4829bce9166ee"], interfaces: ["lo"],
                 link_protocols: ["tcp"], flows: ["ingress"], messages: ["put", "query"],
                 key_exprs: ["demo/**"],
                 overwrite: { priority: "real_time", congestion_control: "block", express: true },
                 qos: { priority: "data", congestion_control: "drop", express: false,
                        reliability: "best_effort" },
                 payload_size: "1..1000" },
                 { messages: ["delete"], overwrite: { priority: -3 } } ] } }"#,
        )
        .expect("the shape a real zenohd starts on is accepted");
        assert_eq!(ok.config.qos_network.len(), 2);
        let first = &ok.config.qos_network[0];
        assert_eq!(first.id.as_deref(), Some("q1"));
        assert_eq!(first.messages, vec!["put", "query"]);
        assert_eq!(first.payload_size, Some((Some(1), Some(1000))));
        assert_eq!(
            first.overwrite.priority,
            Some(QosNetworkPriority::Band(Priority::RealTime))
        );
        assert_eq!(
            first.qos.map(|f| f.reliable),
            Some(Some(false)),
            "best_effort is the unreliable frame"
        );
        assert_eq!(
            ok.config.qos_network[1].overwrite.priority,
            Some(QosNetworkPriority::Shift(-3))
        );
        assert!(
            ok.named.contains(&"qos/network"),
            "a document that states the key must report it NAMED"
        );
        let open_ended = ZenohNodeConfig::from_json5(
            r#"{ qos: { network: [ { messages: ["put"], overwrite: { express: true },
                 payload_size: "1000000.." } ] } }"#,
        )
        .expect("a range with one bound left out is accepted");
        assert_eq!(
            open_ended.config.qos_network[0].payload_size,
            Some((Some(1_000_000), None))
        );

        for (why, doc) in [
            (
                "a reply, which is a DataMessage and not a QosOverwriteMessage",
                r#"{ qos: { network: [ { messages: ["reply"], overwrite: { express: true } } ] } }"#,
            ),
            (
                "an EMPTY messages list, which is a NEVec upstream",
                r#"{ qos: { network: [ { messages: [], overwrite: { express: true } } ] } }"#,
            ),
            (
                "a missing messages list",
                r#"{ qos: { network: [ { overwrite: { express: true } } ] } }"#,
            ),
            (
                "a missing overwrite",
                r#"{ qos: { network: [ { messages: ["put"] } ] } }"#,
            ),
            (
                "a field upstream's deny_unknown_fields refuses",
                r#"{ qos: { network: [ { messages: ["put"], overwrite: {}, nope: 1 } ] } }"#,
            ),
            (
                "a flow outside the two directions",
                r#"{ qos: { network: [ { messages: ["put"], overwrite: {}, flows: ["down"] } ] } }"#,
            ),
            (
                "an EMPTY flows list",
                r#"{ qos: { network: [ { messages: ["put"], overwrite: {}, flows: [] } ] } }"#,
            ),
            (
                "an EMPTY interfaces list",
                r#"{ qos: { network: [ { messages: ["put"], overwrite: {}, interfaces: [] } ] } }"#,
            ),
            (
                "an EMPTY zids list",
                r#"{ qos: { network: [ { messages: ["put"], overwrite: {}, zids: [] } ] } }"#,
            ),
            (
                "a zid that is not hexadecimal",
                r#"{ qos: { network: [ { messages: ["put"], overwrite: {}, zids: ["zz"] } ] } }"#,
            ),
            (
                "a link protocol outside the vocabulary",
                r#"{ qos: { network: [ { messages: ["put"], overwrite: {},
                     link_protocols: ["carrier-pigeon"] } ] } }"#,
            ),
            (
                "the control priority, which is not a name",
                r#"{ qos: { network: [ { messages: ["put"],
                     overwrite: { priority: "control" } } ] } }"#,
            ),
            (
                "an increment above seven",
                r#"{ qos: { network: [ { messages: ["put"], overwrite: { priority: 8 } } ] } }"#,
            ),
            (
                "an increment below minus seven",
                r#"{ qos: { network: [ { messages: ["put"], overwrite: { priority: -8 } } ] } }"#,
            ),
            (
                "a fractional increment",
                r#"{ qos: { network: [ { messages: ["put"], overwrite: { priority: 1.5 } } ] } }"#,
            ),
            (
                "a congestion control outside the vocabulary",
                r#"{ qos: { network: [ { messages: ["put"],
                     overwrite: { congestion_control: "maybe" } } ] } }"#,
            ),
            (
                "a reliability outside the vocabulary",
                r#"{ qos: { network: [ { messages: ["put"], overwrite: {},
                     qos: { reliability: "sometimes" } } ] } }"#,
            ),
            (
                "a payload range without the two dots",
                r#"{ qos: { network: [ { messages: ["put"], overwrite: {},
                     payload_size: "10" } ] } }"#,
            ),
            (
                "a payload range bound that is not a number",
                r#"{ qos: { network: [ { messages: ["put"], overwrite: {},
                     payload_size: "a..b" } ] } }"#,
            ),
        ] {
            assert!(
                ZenohNodeConfig::from_json5(doc).is_err(),
                "the reader must refuse {why}"
            );
        }
    }

    /// R2651 — the `downsampling` reader, held to the same boundary as its
    /// sibling: not looser than upstream, not stricter.
    ///
    /// The one place it deliberately does NOT refuse is `freq`. A zero is
    /// upstream's DROP-ALL rule and a negative or non-finite rate saturates to
    /// "no throttle" there, so both are documents a real zenohd accepts;
    /// `interval_from_freq` owns those two edges and the reader must not
    /// second-guess them. Refusing either would tighten a surface that is
    /// upstream's — the mirror image of the `declare_subscriber` case below,
    /// where accepting would LOOSEN it.
    #[cfg(feature = "access-downsampling")]
    #[test]
    fn the_downsampling_reader_refuses_exactly_what_upstream_refuses() {
        let ok = ZenohNodeConfig::from_json5(
            r#"{ downsampling: [ { id: "ds1", interfaces: ["lo"],
                 link_protocols: ["tcp"], flows: ["ingress"],
                 messages: ["put", "query"],
                 rules: [ { key_expr: "demo/**", freq: 0.5 },
                          { key_expr: "demo/off", freq: 0 } ] } ] }"#,
        )
        .expect("the shape a real zenohd starts on is accepted");
        assert_eq!(ok.config.downsampling.len(), 1);
        let item = &ok.config.downsampling[0];
        assert_eq!(item.messages, vec!["put", "query"]);
        assert_eq!(item.rules.len(), 2, "both rate rules survive the parse");
        assert_eq!(item.rules[0].key_expr, "demo/**");
        assert_eq!(item.rules[0].freq, 0.5);
        assert_eq!(
            item.rules[1].freq, 0.0,
            "a zero rate is ACCEPTED — it is upstream's drop-all rule, not a \
             malformed value"
        );
        assert!(ok.named.contains(&"downsampling"));

        for (why, doc) in [
            (
                "an AclMessage kind that is not a DataMessage",
                r#"{ downsampling: [ { messages: ["declare_subscriber"],
                     rules: [ { key_expr: "x", freq: 1 } ] } ] }"#,
            ),
            (
                "a QUOTED freq, which is a type error upstream",
                r#"{ downsampling: [ { messages: ["put"],
                     rules: [ { key_expr: "x", freq: "1" } ] } ] }"#,
            ),
            (
                "an unknown field on the item",
                r#"{ downsampling: [ { messages: ["put"], nope: 1,
                     rules: [ { key_expr: "x", freq: 1 } ] } ] }"#,
            ),
            (
                "an unknown field on a RULE, which nests one level deeper",
                r#"{ downsampling: [ { messages: ["put"],
                     rules: [ { key_expr: "x", freq: 1, nope: 1 } ] } ] }"#,
            ),
            (
                "an EMPTY messages list, which is a NEVec upstream",
                r#"{ downsampling: [ { messages: [],
                     rules: [ { key_expr: "x", freq: 1 } ] } ] }"#,
            ),
            (
                "an EMPTY rules list, likewise a NEVec",
                r#"{ downsampling: [ { messages: ["put"], rules: [] } ] }"#,
            ),
            (
                "a rule with no key_expr",
                r#"{ downsampling: [ { messages: ["put"],
                     rules: [ { freq: 1 } ] } ] }"#,
            ),
            (
                "a link protocol outside the vocabulary",
                r#"{ downsampling: [ { messages: ["put"], link_protocols: ["pigeon"],
                     rules: [ { key_expr: "x", freq: 1 } ] } ] }"#,
            ),
        ] {
            assert!(
                ZenohNodeConfig::from_json5(doc).is_err(),
                "the reader must refuse {why}"
            );
        }
    }

    /// R2652 — the `access_control` PARSE boundary, which is narrower than the
    /// subtree's total refusal surface and deliberately so.
    ///
    /// ⛔ WHAT IS *NOT* HERE IS THE POINT. Upstream deserializes this subtree
    /// with plain `Vec`s and `String` ids and refuses every CROSS-ENTRY property
    /// later, when `PolicyEnforcer::init` compiles it. Both halves were measured
    /// against the pinned zenohd 1.10.0 rather than read off its types:
    ///
    /// * a policy naming a rule id no rule defines, with `enabled: true`, makes
    ///   zenohd EXIT — "Access control not enabled due to: Rule 'r2' in policy
    ///   #0 does not exist in rules list ... Exiting...";
    /// * the SAME dangling id, plus a policy carrying `rules: []` and
    ///   `subjects: []`, with `enabled: false`, starts that binary normally.
    ///
    /// So those refusals belong to [`AclCompileError`] and a parse refusal here
    /// would be stricter than the acceptance boundary this reader is held to.
    #[cfg(feature = "access-acl")]
    #[test]
    fn the_acl_reader_refuses_exactly_what_upstream_refuses() {
        let ok = ZenohNodeConfig::from_json5(
            r#"{ access_control: { enabled: true, default_permission: "allow",
                 rules: [ { id: "r1", key_exprs: ["demo/**"],
                            messages: ["put", "declare_subscriber"],
                            flows: ["ingress"], permission: "deny" } ],
                 subjects: [ { id: "s1", interfaces: ["lo"],
                               cert_common_names: ["example.org"],
                               usernames: ["alice"], link_protocols: ["tcp"],
                               zids: ["1a2b"] } ],
                 policies: [ { id: "p1", rules: ["r1"], subjects: ["s1"] } ] } }"#,
        )
        .expect("the shape a real zenohd starts on is accepted");
        let acl = &ok.config.access_control;
        assert!(acl.enabled);
        assert_eq!(acl.default_permission, "allow");
        assert_eq!(acl.rules.len(), 1);
        assert_eq!(acl.rules[0].messages, vec!["put", "declare_subscriber"]);
        assert_eq!(
            acl.rules[0].flows.as_deref(),
            Some(&[String::from("ingress")][..])
        );
        assert_eq!(acl.subjects.len(), 1);
        assert_eq!(
            acl.subjects[0].zids.as_ref().map(Vec::len),
            Some(1),
            "the zid axis is parsed into the same type the weights reader builds"
        );
        assert_eq!(
            acl.subjects[0].cert_common_names.as_deref(),
            Some(&[String::from("example.org")][..]),
            "the axis wz cannot carry onto a rule is still READ — leaving it to \
             the unknown-field catch-all would refuse a file zenohd starts on"
        );
        assert_eq!(acl.policies.len(), 1);
        for key in [
            "access_control/enabled",
            "access_control/default_permission",
            "access_control/rules",
            "access_control/subjects",
            "access_control/policies",
        ] {
            assert!(ok.named.contains(&key), "{key} is named by this document");
        }

        // An ABSENT axis is upstream's wildcard and an EMPTY one is a document
        // it refuses; both are stated here so the pair cannot collapse.
        let wild =
            ZenohNodeConfig::from_json5(r#"{ access_control: { subjects: [ { id: "s1" } ] } }"#)
                .expect("a subject narrowing nothing is a wildcard subject");
        assert!(wild.config.access_control.subjects[0].zids.is_none());
        assert_eq!(
            wild.config.access_control.default_permission, "deny",
            "a document that does not state it resolves to upstream's default"
        );

        for (why, doc) in [
            (
                "a permission outside allow|deny",
                r#"{ access_control: { rules: [ { id: "r", key_exprs: ["x"],
                     messages: ["put"], permission: "maybe" } ] } }"#,
            ),
            (
                "a message kind outside the NINE an AclMessage carries",
                r#"{ access_control: { rules: [ { id: "r", key_exprs: ["x"],
                     messages: ["pigeon"], permission: "deny" } ] } }"#,
            ),
            (
                "an EMPTY messages list, which is a NEVec upstream",
                r#"{ access_control: { rules: [ { id: "r", key_exprs: ["x"],
                     messages: [], permission: "deny" } ] } }"#,
            ),
            (
                "a rule with no permission",
                r#"{ access_control: { rules: [ { id: "r", key_exprs: ["x"],
                     messages: ["put"] } ] } }"#,
            ),
            (
                "an unknown field on a rule, which upstream denies too",
                r#"{ access_control: { rules: [ { id: "r", key_exprs: ["x"],
                     messages: ["put"], permission: "deny", nope: 1 } ] } }"#,
            ),
            (
                "an EMPTY subject axis, which upstream calls out by name",
                r#"{ access_control: { subjects: [ { id: "s", zids: [] } ] } }"#,
            ),
            (
                "a zid outside the alphabet the weights reader answers to",
                r#"{ access_control: { subjects: [ { id: "s", zids: ["0xAB"] } ] } }"#,
            ),
            (
                "a link protocol outside the vocabulary",
                r#"{ access_control: { subjects: [ { id: "s",
                     link_protocols: ["pigeon"] } ] } }"#,
            ),
            (
                "an unknown field on a subject",
                r#"{ access_control: { subjects: [ { id: "s", nope: 1 } ] } }"#,
            ),
            (
                "an unknown field on a policy",
                r#"{ access_control: { policies: [ { rules: ["r"],
                     subjects: ["s"], nope: 1 } ] } }"#,
            ),
        ] {
            assert!(
                ZenohNodeConfig::from_json5(doc).is_err(),
                "the reader must refuse {why}"
            );
        }

        // ⭐ THE CONTROL: what the parse must ACCEPT although a running zenohd
        // refuses it once the ACL is on. Both were measured against the pinned
        // binary (see this test's doc). If either of these ever starts failing,
        // the refusal moved to the wrong side and wz refuses a file zenohd
        // starts on.
        for (why, doc) in [
            (
                "a policy naming a rule id nothing defines",
                r#"{ access_control: { policies: [ { rules: ["ghost"],
                     subjects: ["s"] } ] } }"#,
            ),
            (
                "a policy naming NO rules and NO subjects",
                r#"{ access_control: { policies: [ { rules: [], subjects: [] } ] } }"#,
            ),
            (
                "two rules sharing one id",
                r#"{ access_control: { rules: [
                     { id: "r", key_exprs: ["x"], messages: ["put"], permission: "deny" },
                     { id: "r", key_exprs: ["y"], messages: ["put"], permission: "allow" } ] } }"#,
            ),
            (
                "a BLANK username, which upstream's `Username` is a bare String for",
                r#"{ access_control: { subjects: [ { id: "s", usernames: ["  "] } ] } }"#,
            ),
        ] {
            assert!(
                ZenohNodeConfig::from_json5(doc).is_ok(),
                "the reader must ACCEPT {why} — a real zenohd parses it and \
                 refuses it later, and refusing it here is stricter than the \
                 acceptance boundary"
            );
        }
    }

    /// R2652 — the COMPILE, which is the half of the `access_control` seam the
    /// parse deliberately leaves alone.
    ///
    /// The document here is one a real zenohd was measured to start on, and the
    /// assertions are about VALUES rather than shapes: the count alone would
    /// pass an expansion that dropped the second zid and duplicated the first,
    /// so every axis is read back off a named rule.
    #[cfg(feature = "access-acl")]
    #[test]
    fn the_acl_compile_expands_the_join_the_way_upstream_does() {
        let ok = ZenohNodeConfig::from_json5(
            r#"{ access_control: { enabled: true, default_permission: "allow",
                 rules: [ { id: "r1", key_exprs: ["demo/**"],
                            messages: ["put"], permission: "deny" },
                          { id: "r2", key_exprs: ["demo/one"],
                            messages: ["query"], flows: ["egress"],
                            permission: "deny" } ],
                 subjects: [ { id: "s1", interfaces: ["lo"],
                               usernames: ["alice"], link_protocols: ["tcp"],
                               zids: ["1a2b", "3c4d"] } ],
                 policies: [ { rules: ["r1", "r2"], subjects: ["s1"] } ] } }"#,
        )
        .expect("the shape a real zenohd starts on is accepted");
        let compiled = acl_config_from_inputs(&ok.config.access_control)
            .expect("a consistent subtree compiles")
            .expect("`enabled: true` installs a policy");
        assert_eq!(
            compiled.default_permission,
            wz_access_control::Permission::Allow
        );
        // r1 leaves `flows` absent, which is BOTH directions: 2 zids x 2 flows.
        // r2 names one flow: 2 zids x 1. Five-deep, and the two rules differ so
        // a fan-out that collapsed either axis cannot land on this number.
        assert_eq!(compiled.rules.len(), 6);

        let first: Vec<_> = compiled
            .rules
            .iter()
            .filter(|r| r.key_exprs == vec![String::from("demo/**")])
            .collect();
        assert_eq!(first.len(), 4, "r1 fans out over 2 zids and 2 flows");
        let zids: std::collections::HashSet<_> = first
            .iter()
            .map(|r| match r.subject {
                wz_access_control::SubjectSelector::Zid(z) => z,
                wz_access_control::SubjectSelector::Any => {
                    panic!("a subject naming zids is not a wildcard")
                }
            })
            .collect();
        assert_eq!(
            zids.len(),
            2,
            "BOTH named peers reach a rule — an expansion that kept only the \
             first zid would still produce four rules"
        );
        let flows: std::collections::HashSet<_> = first.iter().map(|r| r.flow).collect();
        assert_eq!(flows.len(), 2, "an absent `flows` is both directions");
        assert_eq!(
            first[0].usernames.len(),
            1,
            "the username axis is COPIED onto the rule, not expanded"
        );
        assert_eq!(first[0].interfaces, vec![String::from("lo")]);
        assert_eq!(
            first[0].link_protocols,
            vec![wz_session_core::link::InterceptorLink::Tcp]
        );
        assert_eq!(first[0].permission, wz_access_control::Permission::Deny);
        assert_eq!(first[0].messages, vec![wz_access_control::AclMessage::Put]);

        let second: Vec<_> = compiled
            .rules
            .iter()
            .filter(|r| r.key_exprs == vec![String::from("demo/one")])
            .collect();
        assert_eq!(
            second.len(),
            2,
            "r2 names one flow, so only the zids fan out"
        );
        assert!(second
            .iter()
            .all(|r| r.flow == wz_access_control::AclFlow::Egress));
    }

    /// Every compiled rule carries the document entries that produced it, in
    /// the rules' own order, and the compile without origins is the same rules.
    #[cfg(feature = "access-acl")]
    #[test]
    fn every_compiled_acl_rule_names_the_entries_it_came_from() {
        let ok = ZenohNodeConfig::from_json5(
            r#"{ access_control: { enabled: true, default_permission: "deny",
                 rules: [ { id: "r1", key_exprs: ["demo/**"],
                            messages: ["put"], flows: ["ingress"], permission: "allow" },
                          { id: "r2", key_exprs: ["demo/one"],
                            messages: ["query"], permission: "deny" } ],
                 subjects: [ { id: "s1", zids: ["1a2b", "3c4d"] }, { id: "s2" } ],
                 policies: [ { id: "p1", rules: ["r1"], subjects: ["s1"] },
                             { rules: ["r2"], subjects: ["s2"] } ] } }"#,
        )
        .expect("the shape a real zenohd starts on is accepted");
        let compiled = acl_config_with_origins(&ok.config.access_control)
            .expect("a consistent subtree compiles")
            .expect("`enabled: true` installs a policy");
        // r1 x s1: 2 zids x 1 flow; r2 x s2: 1 wildcard x 2 flows.
        assert_eq!(compiled.config.rules.len(), 4);
        assert_eq!(compiled.origins.len(), compiled.config.rules.len());
        let p1 = AclRuleOrigin {
            rule: String::from("r1"),
            subject: String::from("s1"),
            policy: Some(String::from("p1")),
            policy_index: 0,
        };
        let unnamed = AclRuleOrigin {
            rule: String::from("r2"),
            subject: String::from("s2"),
            policy: None,
            policy_index: 1,
        };
        assert_eq!(
            compiled.origins,
            vec![p1.clone(), p1, unnamed.clone(), unnamed]
        );
        for (rule, origin) in compiled.config.rules.iter().zip(&compiled.origins) {
            let want = if origin.rule == "r1" {
                "demo/**"
            } else {
                "demo/one"
            };
            assert_eq!(rule.key_exprs, vec![String::from(want)]);
        }

        let plain = acl_config_from_inputs(&ok.config.access_control)
            .expect("compiles")
            .expect("installs");
        assert_eq!(plain.rules.len(), compiled.config.rules.len());
        for (a, b) in plain.rules.iter().zip(&compiled.config.rules) {
            assert_eq!(
                (&a.key_exprs, a.flow, a.subject, a.permission),
                (&b.key_exprs, b.flow, b.subject, b.permission)
            );
        }
        assert!(acl_config_with_origins(&AclConfigInputs::default())
            .expect("the default compiles")
            .is_none());
    }

    /// Each compile refusal says which list it is about, in its message and
    /// in the key its finding blames.
    #[cfg(feature = "access-acl")]
    #[test]
    fn an_acl_compile_refusal_names_the_list_at_fault() {
        let unknown = AclCompileError::UnknownRule {
            id: String::from("ghost"),
            index: 2,
        };
        let text = unknown.to_string();
        assert!(text.contains("access_control/policies"), "{text}");
        assert!(text.contains("\"ghost\""), "{text}");
        assert!(text.contains('2'), "{text}");
        let blank = AclCompileError::BlankUsername {
            subject: String::from("s1"),
        };
        assert!(blank.to_string().contains("access_control/subjects"));
    }

    /// R2652 — `enabled` is the switch, and a policy with no rules is NOT the
    /// same thing as no policy: the first still imposes `default_permission` on
    /// every message.
    ///
    /// Upstream's `acl_interceptor_factories` builds an enforcer only inside
    /// `if acl_config.enabled`, and its default is FALSE — measured off a real
    /// zenohd, whose silent config renders `"enabled":false`. A reader that
    /// installed the rules anyway would enforce where a stock zenohd does not.
    #[cfg(feature = "access-acl")]
    #[test]
    fn a_disabled_acl_installs_no_policy_at_all() {
        let off = ZenohNodeConfig::from_json5(
            r#"{ access_control: { default_permission: "deny",
                 rules: [ { id: "r1", key_exprs: ["demo/**"],
                            messages: ["put"], permission: "deny" } ],
                 subjects: [ { id: "s1" } ],
                 policies: [ { rules: ["r1"], subjects: ["s1"] } ] } }"#,
        )
        .expect("a document may carry a policy without turning it on");
        assert!(
            acl_config_from_inputs(&off.config.access_control)
                .expect("a consistent subtree compiles")
                .is_none(),
            "rules written and `enabled` unstated must install NOTHING — the \
             default is false and the whole reason this key exists is the case \
             where rules are present and switched off"
        );
    }

    /// R2652 — every cross-entry refusal upstream raises in
    /// `policy_information_point`, raised HERE rather than at the parse.
    #[cfg(feature = "access-acl")]
    #[test]
    fn the_acl_compile_refuses_what_upstreams_init_refuses() {
        // Returns the REFUSAL, not the result: `AclConfig` is not `PartialEq`
        // (it holds rules, and comparing rule sets is what the expansion test
        // does axis by axis), so the comparison here is over the error alone.
        let compile = |doc: &str| {
            let ingest = ZenohNodeConfig::from_json5(doc)
                .expect("each of these documents PARSES, which is the point");
            acl_config_from_inputs(&ingest.config.access_control)
                .expect_err("this subtree must not compile")
        };
        let head = r#"{ access_control: { enabled: true,
             rules: [ { id: "r1", key_exprs: ["x"], messages: ["put"],
                        permission: "deny" } ],
             subjects: [ { id: "s1" } ], "#;
        assert_eq!(
            compile(&format!(
                r#"{head} policies: [ {{ rules: ["ghost"], subjects: ["s1"] }} ] }} }}"#
            )),
            AclCompileError::UnknownRule {
                id: String::from("ghost"),
                index: 0,
            }
        );
        assert_eq!(
            compile(&format!(
                r#"{head} policies: [ {{ rules: ["r1"], subjects: ["ghost"] }} ] }} }}"#
            )),
            AclCompileError::UnknownSubject {
                id: String::from("ghost"),
                index: 0,
            }
        );
        assert_eq!(
            compile(&format!(
                r#"{head} policies: [ {{ rules: [], subjects: [] }} ] }} }}"#
            )),
            AclCompileError::EmptyPolicy { index: 0 }
        );
        assert_eq!(
            compile(
                r#"{ access_control: { enabled: true,
                     rules: [ { id: "r1", key_exprs: ["x"], messages: ["put"],
                                permission: "deny" },
                              { id: "r1", key_exprs: ["y"], messages: ["put"],
                                permission: "allow" } ] } }"#
            ),
            AclCompileError::DuplicateId {
                id: String::from("r1")
            }
        );
        assert_eq!(
            compile(
                r#"{ access_control: { enabled: true, rules: [ { id: " ",
                     key_exprs: ["x"], messages: ["put"], permission: "deny" } ] } }"#
            ),
            AclCompileError::BlankId
        );
        assert_eq!(
            compile(
                r#"{ access_control: { enabled: true,
                     rules: [ { id: "r1", key_exprs: ["x"], messages: ["put"],
                                permission: "deny" } ],
                     subjects: [ { id: "s1", usernames: ["  "] } ],
                     policies: [ { rules: ["r1"], subjects: ["s1"] } ] } }"#
            ),
            AclCompileError::BlankUsername {
                subject: String::from("s1")
            }
        );
        // R2698 — the certificate axis gets the same answer as the username
        // axis, and it is asserted beside it so the two cannot drift: both are
        // names a document may narrow by, and upstream refuses a blank one in
        // the same loop.
        assert_eq!(
            compile(
                r#"{ access_control: { enabled: true,
                     rules: [ { id: "r1", key_exprs: ["x"], messages: ["put"],
                                permission: "deny" } ],
                     subjects: [ { id: "s1", cert_common_names: ["  "] } ],
                     policies: [ { rules: ["r1"], subjects: ["s1"] } ] } }"#
            ),
            AclCompileError::BlankCertCommonName {
                subject: String::from("s1")
            }
        );
    }

    /// R2698 — `cert_common_names` is HONOURED, and this test is the R2652 one
    /// turned around: it used to assert that an allow rule naming a certificate
    /// was DROPPED and a deny rule installed with the axis removed, because an
    /// `AclRule` had nowhere to put it.
    ///
    /// Both subjects now survive in both directions, and the names ride on the
    /// rule. The ALLOW half is the one that changed behaviour rather than just
    /// wording — it was 1 rule and is 2 — so it is the discriminator: a build
    /// that compiled the axis away would still install the deny pair and fail
    /// only here.
    #[cfg(feature = "access-acl")]
    #[test]
    fn a_certificate_narrowed_subject_compiles_to_a_rule_that_names_it() {
        let compile = |permission: &str| {
            let doc = format!(
                r#"{{ access_control: {{ enabled: true,
                     rules: [ {{ id: "r1", key_exprs: ["demo/**"],
                                messages: ["put"], flows: ["ingress"],
                                permission: "{permission}" }} ],
                     subjects: [ {{ id: "s1", cert_common_names: ["example.org"] }},
                                 {{ id: "s2", interfaces: ["lo"] }} ],
                     policies: [ {{ rules: ["r1"], subjects: ["s1", "s2"] }} ] }} }}"#
            );
            let ingest = ZenohNodeConfig::from_json5(&doc).expect("a real zenohd starts on this");
            acl_config_from_inputs(&ingest.config.access_control)
                .expect("a consistent subtree compiles")
                .expect("`enabled: true` installs a policy")
        };

        for permission in ["deny", "allow"] {
            let compiled = compile(permission);
            assert_eq!(
                compiled.rules.len(),
                2,
                "both subjects compile now, in both directions ({permission})"
            );
            let named: Vec<&str> = compiled
                .rules
                .iter()
                .flat_map(|r| r.cert_common_names.iter().map(|c| c.as_str()))
                .collect();
            assert_eq!(
                named,
                vec!["example.org"],
                "the certificate subject carries its name onto the rule, and the \
                 interface subject carries none ({permission})"
            );
        }
    }

    /// The DROP-IN half is the load, not the list. These two keys left the
    /// surface for a reason that is entirely about upstream, so an operator's
    /// file that names them must go on starting a wz node exactly as before —
    /// if the move had cost that, it would have bought a denominator with the
    /// project's actual goal.
    #[test]
    fn an_inert_key_is_accepted_and_reported_ignored() {
        assert!(
            !UPSTREAM_INERT_CONFIG_KEYS.is_empty(),
            "an empty inert list would make every check below vacuous"
        );
        let mut sorted = UPSTREAM_INERT_CONFIG_KEYS.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(
            sorted,
            UPSTREAM_INERT_CONFIG_KEYS.to_vec(),
            "the inert list is sorted and unique, like every list beside it"
        );
        for key in UPSTREAM_INERT_CONFIG_KEYS {
            assert!(
                !upstream_surface().any(|surface_key| surface_key == *key)
                    && !WZ_EXTENSION_CONFIG_KEYS.contains(key),
                "{key} is inert AND in another bucket — it would be counted in \
                 the denominator it was moved out of"
            );
        }

        // Driven with the value shape upstream's own `PubKeyConf` declares, so
        // a pass means wz took the document an operator actually writes. A
        // nonsense shape would prove only that wz did not crash.
        const DOCS: &[(&str, &str)] = &[
            (
                "transport/auth/pubkey/key_size",
                r#"{ "transport": { "auth": { "pubkey": { "key_size": 2048 } } } }"#,
            ),
            (
                "transport/auth/pubkey/known_keys_file",
                r#"{ "transport": { "auth": { "pubkey": {
                     "known_keys_file": "/etc/zenoh/known_keys" } } } }"#,
            ),
        ];
        let covered: Vec<&str> = DOCS.iter().map(|(k, _)| *k).collect();
        assert_eq!(
            covered,
            UPSTREAM_INERT_CONFIG_KEYS.to_vec(),
            "a key added to the inert list without a loading fixture would be \
             exempted from the surface AND unproven as accepted"
        );

        for (key, doc) in DOCS {
            let ingest = ZenohNodeConfig::from_json5(doc).unwrap_or_else(|e| {
                panic!("{key}: wz refused a file a real zenohd starts on: {e}")
            });
            assert!(
                ingest.ignored.iter().any(|p| p == key),
                "{key} is inert, so the operator has to be told it did \
                 nothing; ignored was {:?}",
                ingest.ignored
            );
            assert!(
                !ingest.named.contains(key),
                "{key} is reported both applied and ignored"
            );
            assert_eq!(
                ingest.config,
                ZenohNodeConfig::default(),
                "{key} is inert upstream; wz must not grow a behaviour behind \
                 a key that means nothing to the node it is replacing"
            );
        }
    }

    /// zenoh writes `null` for every key it left unset, so a null is the
    /// ABSENCE of an instruction, not an instruction to zero the field.
    #[test]
    fn a_null_at_a_honoured_key_leaves_zenohs_default_rather_than_erasing_it() {
        let ingest = ZenohNodeConfig::from_json5(
            r#"{ "mode": "peer",
                 "transport": { "link": { "tx": { "batch_size": null, "lease": null } },
                                "unicast": { "max_links": null } } }"#,
        )
        .unwrap();
        assert_eq!(ingest.config, ZenohNodeConfig::default());
        assert!(ingest.config.validate().is_empty());
        // A null is not an unmodelled key either — wz knows that key.
        assert!(ingest.ignored.is_empty(), "{:?}", ingest.ignored);
    }

    /// R2633 — what the parse must ACCEPT, which is the half a refusal list
    /// cannot state: every case here was loaded by the pinned zenohd first.
    ///
    /// The DUPLICATE row is the load-bearing one. A document naming the same
    /// destination twice is well-formed to zenoh's parser — that binary resolves
    /// it and then dies building the router network, at a different exit code
    /// from a parse error (255 against 134). This reader also judges files
    /// destined for other nodes, so refusing it here would make wz reject a
    /// document zenohd accepts; the collision is caught in
    /// [`link_weights_from_config`](wz_routing_graph::link_weights_from_config).
    #[test]
    fn the_weight_rows_a_conforming_node_loads_are_read_not_refused() {
        let ingest = ZenohNodeConfig::from_json5(
            r#"{ "routing": { "router": { "linkstate": { "transport_weights":
                 [ { "dst_zid": "1", "weight": 10 },
                   { "dst_zid": "b1b2c3d4", "weight": 65535 } ] } } } }"#,
        )
        .expect("two distinct destinations load");
        let rows = &ingest.config.router_transport_weights;
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].dst_zid, Zid::from_slice(&[0x01]));
        assert_eq!(rows[0].weight.get(), 10);
        assert_eq!(rows[1].weight.get(), 65535);
        assert!(ingest
            .named
            .contains(&"routing/router/linkstate/transport_weights"));

        // A DUPLICATE parses. The map build is where it is refused.
        let dup = ZenohNodeConfig::from_json5(
            r#"{ "routing": { "router": { "linkstate": { "transport_weights":
                 [ { "dst_zid": "1", "weight": 10 },
                   { "dst_zid": "1", "weight": 20 } ] } } } }"#,
        )
        .expect("a duplicate destination is a well-formed document");
        assert_eq!(dup.config.router_transport_weights.len(), 2);
        assert_eq!(
            wz_routing_graph::link_weights_from_config(&dup.config.router_transport_weights),
            Err(wz_routing_graph::DuplicateLinkWeight {
                dst_zid: Zid::from_slice(&[0x01])
            }),
            "the refusal is the map build's, one layer on"
        );

        // An EMPTY list is an instruction the file gave, not a silence.
        let empty = ZenohNodeConfig::from_json5(
            r#"{ "routing": { "router": { "linkstate": { "transport_weights": [] } } } }"#,
        )
        .expect("an empty list loads");
        assert!(empty.config.router_transport_weights.is_empty());
        assert!(empty
            .named
            .contains(&"routing/router/linkstate/transport_weights"));
    }

    /// `connect/endpoints` elements are upstream's `EndPoints`: a string or a
    /// `{ strategy, locators }` group. The file reader used to refuse the whole
    /// document on the first object; a group now reads as its locators, in
    /// written order, mixed with bare strings, under either strategy and inside
    /// the per-mode table form too.
    #[test]
    fn a_connect_endpoint_group_reads_as_its_locators_in_written_order() {
        let connect = |doc: &str| {
            ZenohNodeConfig::from_json5(doc)
                .expect("the document parses")
                .config
                .connect
        };
        assert_eq!(
            connect(
                r#"{ "mode": "client", "connect": { "endpoints": [
                    "tcp/a:1",
                    { strategy: "allOf", locators: ["tcp/b:1", "tcp/b:2"] },
                    { locators: ["udp/c:1"], strategy: 'oneOf', note: { x: 1 } },
                    { strategy: "allOf", locators: [] },
                    "tcp/d:1" ] } }"#
            ),
            ["tcp/a:1", "tcp/b:1", "tcp/b:2", "udp/c:1", "tcp/d:1"],
            "groups flatten in order; an empty group names nothing; an unknown member is ignored"
        );
        assert_eq!(
            connect(
                r#"{ "mode": "peer", "connect": { "endpoints": {
                    router: ["tcp/r:1"],
                    peer: [{ strategy: "allOf", locators: ["tcp/p:1", "tcp/p:2"] }] } } }"#
            ),
            ["tcp/p:1", "tcp/p:2"],
            "a group inside this mode's entry of the per-mode table"
        );
    }

    /// What upstream's `EndPoints` deserializer refuses stays refused, and is
    /// refused AT the key; `listen/endpoints` is `Vec<EndPoint>` upstream and
    /// takes no group.
    #[test]
    fn an_endpoint_group_upstream_refuses_is_refused_and_listen_takes_none() {
        for doc in [
            r#"{ "connect": { "endpoints": [{ locators: ["tcp/a:1"] }] } }"#,
            r#"{ "connect": { "endpoints": [{ strategy: "allOf" }] } }"#,
            r#"{ "connect": { "endpoints": [{ strategy: "allOf", strategy: "oneOf", locators: [] }] } }"#,
            r#"{ "connect": { "endpoints": [{ strategy: "anyOf", locators: ["tcp/a:1"] }] } }"#,
            r#"{ "connect": { "endpoints": [{ strategy: "allof", locators: [] }] } }"#,
            r#"{ "connect": { "endpoints": [{ strategy: "allOf", locators: [1] }] } }"#,
            r#"{ "connect": { "endpoints": [{ strategy: "allOf", locators: "tcp/a:1" }] } }"#,
            r#"{ "connect": { "endpoints": [{ strategy: "allOf", locators: [["tcp/a:1"]] }] } }"#,
            r#"{ "connect": { "endpoints": [["tcp/a:1"]] } }"#,
        ] {
            assert!(
                matches!(
                    ZenohNodeConfig::from_json5(doc),
                    Err(ConfigIngestError::WrongType {
                        path: "connect/endpoints",
                        ..
                    })
                ),
                "must be refused at connect/endpoints: {doc}"
            );
        }
        assert!(
            matches!(
                ZenohNodeConfig::from_json5(
                    r#"{ "listen": { "endpoints": [{ strategy: "allOf", locators: ["tcp/a:1"] }] } }"#
                ),
                Err(ConfigIngestError::WrongType {
                    path: "listen/endpoints",
                    expected: "an array of endpoint strings",
                })
            ),
            "listen takes bare endpoint strings only"
        );
    }

    /// A key wz DOES honour, carrying a value it cannot mean, is a hard error
    /// rather than a default — that one the operator has to see.
    #[test]
    fn a_honoured_key_with_an_impossible_value_is_refused_at_the_key() {
        for (doc, want) in [
            (
                r#"{ "mode": "gateway" }"#,
                ConfigIngestError::UnknownMode {
                    value: "gateway".into(),
                },
            ),
            (
                r#"{ "mode": 5 }"#,
                ConfigIngestError::WrongType {
                    path: "mode",
                    expected: "a string",
                },
            ),
            (
                r#"{ "listen": { "endpoints": "tcp/1.2.3.4:7447" } }"#,
                ConfigIngestError::WrongType {
                    path: "listen/endpoints",
                    expected: "an array of endpoint strings",
                },
            ),
            (
                r#"{ "transport": { "unicast": { "qos": { "enabled": 1 } } } }"#,
                ConfigIngestError::WrongType {
                    path: "transport/unicast/qos/enabled",
                    expected: "a boolean",
                },
            ),
            (
                // 65536 is one past a u16 — zenoh's own ceiling for the field.
                r#"{ "transport": { "link": { "tx": { "batch_size": 65536 } } } }"#,
                ConfigIngestError::OutOfRange {
                    path: "transport/link/tx/batch_size",
                    value: "65536".into(),
                },
            ),
            (
                // R2925 — upstream's `QueueSizeConf` admits `1..=16`, and
                // refuses the section otherwise; both edges.
                r#"{ "transport": { "link": { "tx": { "queue": { "size": { "data": 0 } } } } } }"#,
                ConfigIngestError::OutOfRange {
                    path: "transport/link/tx/queue/size/data",
                    value: "0".into(),
                },
            ),
            (
                r#"{ "transport": { "link": { "tx": { "queue": { "size": { "real_time": 17 } } } } } }"#,
                ConfigIngestError::OutOfRange {
                    path: "transport/link/tx/queue/size/real_time",
                    value: "17".into(),
                },
            ),
            (
                // Upstream's `Bits` deserializes four spellings; a width it has no name for, or
                // the bit count as a number, is not one of them.
                r#"{ "transport": { "link": { "tx": { "sequence_number_resolution": "128bit" } } } }"#,
                ConfigIngestError::WrongType {
                    path: "transport/link/tx/sequence_number_resolution",
                    expected: "one of \"8bit\", \"16bit\", \"32bit\", \"64bit\"",
                },
            ),
            (
                // A bound in milliseconds whose microseconds a `u64` cannot hold.
                r#"{ "transport": { "link": { "tx": { "queue": { "batching": { "time_limit": 18446744073709552 } } } } } }"#,
                ConfigIngestError::OutOfRange {
                    path: "transport/link/tx/queue/batching/time_limit",
                    value: "18446744073709552".into(),
                },
            ),
            (
                // Upstream's serde takes the two snake-case names and nothing else.
                r#"{ "transport": { "link": { "tx": { "queue": { "allocation": { "mode": "Init" } } } } } }"#,
                ConfigIngestError::WrongType {
                    path: "transport/link/tx/queue/allocation/mode",
                    expected: "one of \"init\", \"lazy\"",
                },
            ),
            (
                r#"{ "transport": { "link": { "tx": { "sequence_number_resolution": 16 } } } }"#,
                ConfigIngestError::WrongType {
                    path: "transport/link/tx/sequence_number_resolution",
                    expected: "one of \"8bit\", \"16bit\", \"32bit\", \"64bit\"",
                },
            ),
        ] {
            assert_eq!(ZenohNodeConfig::from_json5(doc).unwrap_err(), want, "{doc}");
        }
        assert!(matches!(
            ZenohNodeConfig::from_json5("[]").unwrap_err(),
            ConfigIngestError::NotAnObject
        ));
        // R2633 — the transport-weight rows, each spelling measured against the
        // pinned zenohd before it was written here (see the test below for the
        // ones that binary ACCEPTS).
        const W: &str = "routing/router/linkstate/transport_weights";
        const SHAPE: &str = "a list of { dst_zid: \"<hex zid>\", weight: <1..=65535> }";
        for (doc, want) in [
            (
                // Upstream's own DEFAULT_CONFIG example writes the weight
                // QUOTED, and a real zenohd dies in its parser on it ("error
                // parsing number"). wz must refuse the same document.
                r#"{ "routing": { "router": { "linkstate": { "transport_weights":
                     [ { "dst_zid": "1", "weight": "10" } ] } } } }"#,
                ConfigIngestError::WrongType {
                    path: W,
                    expected: SHAPE,
                },
            ),
            (
                // "invalid value: integer `0`, expected a nonzero u16".
                r#"{ "routing": { "router": { "linkstate": { "transport_weights":
                     [ { "dst_zid": "1", "weight": 0 } ] } } } }"#,
                ConfigIngestError::OutOfRange {
                    path: W,
                    value: "0".into(),
                },
            ),
            (
                r#"{ "routing": { "router": { "linkstate": { "transport_weights":
                     [ { "dst_zid": "1", "weight": 65536 } ] } } } }"#,
                ConfigIngestError::OutOfRange {
                    path: W,
                    value: "65536".into(),
                },
            ),
            (
                // "Invalid id: ABC - uppercase hexadecimal is not accepted".
                r#"{ "routing": { "router": { "linkstate": { "transport_weights":
                     [ { "dst_zid": "ABC", "weight": 10 } ] } } } }"#,
                ConfigIngestError::MalformedZid {
                    path: W,
                    value: "ABC".into(),
                },
            ),
            (
                // "Invalid id: 01 - Leading 0s are not valid".
                r#"{ "routing": { "router": { "linkstate": { "transport_weights":
                     [ { "dst_zid": "01", "weight": 10 } ] } } } }"#,
                ConfigIngestError::MalformedZid {
                    path: W,
                    value: "01".into(),
                },
            ),
            (
                // A row is `deny_unknown_fields` upstream, so a typo inside one
                // must not pass as a row that means something else.
                r#"{ "routing": { "router": { "linkstate": { "transport_weights":
                     [ { "dst_zid": "1", "weight": 10, "wieght": 20 } ] } } } }"#,
                ConfigIngestError::WrongType {
                    path: W,
                    expected: SHAPE,
                },
            ),
            (
                r#"{ "routing": { "router": { "linkstate": { "transport_weights":
                     [ { "dst_zid": "1" } ] } } } }"#,
                ConfigIngestError::WrongType {
                    path: W,
                    expected: SHAPE,
                },
            ),
            (
                // An OBJECT where the list belongs is refused EARLIER and by a
                // different name, and the measured answer is pinned rather than
                // the one this case first expected: the leaf walk descends into
                // objects, so the acceptance boundary sees
                // `…/transport_weights/dst_zid` — a path no zenoh config has —
                // and reports the typo as a typo before any value is read. That
                // ordering is this reader's stated contract, not an accident.
                r#"{ "routing": { "router": { "linkstate": { "transport_weights":
                     { "dst_zid": "1", "weight": 10 } } } } }"#,
                ConfigIngestError::UnknownKey {
                    path: "routing/router/linkstate/transport_weights/dst_zid".into(),
                },
            ),
        ] {
            assert_eq!(ZenohNodeConfig::from_json5(doc).unwrap_err(), want, "{doc}");
        }
        assert!(matches!(
            ZenohNodeConfig::from_json5("{").unwrap_err(),
            ConfigIngestError::Syntax(_)
        ));
    }

    /// An `adminspace` BLOCK is not a field: absent, present-and-off, and
    /// present-and-on are three different instructions.
    #[test]
    fn the_adminspace_block_keeps_its_three_states() {
        assert_eq!(
            ZenohNodeConfig::from_json5("{}").unwrap().config.adminspace,
            None
        );
        assert_eq!(
            ZenohNodeConfig::from_json5(r#"{ "adminspace": { "enabled": false } }"#)
                .unwrap()
                .config
                .adminspace,
            None
        );
        // zenoh's own defaults for the permissions when the block says only
        // `enabled` (DEFAULT_CONFIG.json5: read true, write false).
        assert_eq!(
            ZenohNodeConfig::from_json5(r#"{ "adminspace": { "enabled": true } }"#)
                .unwrap()
                .config
                .adminspace,
            Some(AdminspaceConfig {
                read: true,
                write: false
            })
        );
    }

    /// The permissions a document states outlive its `enabled: false` on the
    /// ingest, where a host that turns the admin space on over the file reads
    /// them, while the library reading still holds no admin space.
    #[test]
    fn the_stated_permissions_outlive_a_disabled_block_on_the_ingest() {
        let off = ZenohNodeConfig::from_json5(
            r#"{ "adminspace": { "enabled": false,
                                 "permissions": { "read": false, "write": true } } }"#,
        )
        .unwrap();
        assert_eq!(off.config.adminspace, None);
        assert_eq!(
            off.adminspace_permissions,
            AdminspaceConfig {
                read: false,
                write: true
            }
        );
        // A silent document carries zenoh's `PermissionsConf` defaults.
        let silent = ZenohNodeConfig::from_json5("{}").unwrap();
        assert_eq!(
            silent.adminspace_permissions,
            AdminspaceConfig {
                read: true,
                write: false
            }
        );
    }

    fn read_as_daemon(source: &str) -> ZenohConfigIngest {
        ZenohNodeConfig::from_json5_read_as(source, ConfigReading::Daemon)
            .unwrap_or_else(|e| panic!("{source}: {e}"))
    }

    /// The table is zenohd's writes in zenohd's order, and the library reading
    /// makes none of them.
    #[test]
    fn the_daemon_overrides_are_zenohds_in_its_order_and_the_library_makes_none() {
        assert!(ConfigReading::Library.overrides().is_empty());
        let keys: Vec<&str> = ConfigReading::Daemon
            .overrides()
            .iter()
            .map(|row| row.key)
            .collect();
        assert_eq!(
            keys,
            [
                "mode",
                "adminspace/enabled",
                "plugins_loading/enabled",
                "scouting/multicast/enabled"
            ]
        );
        for row in &DAEMON_OVERRIDES {
            assert!(honours_config_key(row.key), "{}", row.key);
            assert!(row.upstream.ends_with(".unwrap();"), "{}", row.upstream);
        }
        let over_the_file: Vec<&str> = DAEMON_OVERRIDES
            .iter()
            .filter(|row| row.overrides_the_file())
            .map(|row| row.key)
            .collect();
        assert_eq!(
            over_the_file,
            ["adminspace/enabled", "plugins_loading/enabled"]
        );
    }

    /// A document that names no `mode` is a router under the daemon reading and
    /// a peer under the library's, and the daemon's mode is in place before the
    /// mode tables resolve: a listen table with only a router row binds under the
    /// daemon reading and is stated for another mode under the library's. A
    /// stated `mode` is kept by both.
    #[test]
    fn the_daemon_reading_resolves_an_unstated_mode_to_a_router_before_the_mode_tables() {
        const TABLE: &str = r#"{ listen: { endpoints: { router: ["tcp/10.0.0.1:7447"] } } }"#;
        let daemon = read_as_daemon(TABLE);
        assert_eq!(daemon.config.mode, DAEMON_DEFAULT_MODE);
        assert_eq!(
            daemon.config.listen,
            vec![String::from("tcp/10.0.0.1:7447")]
        );
        assert!(
            daemon.named.contains(&"listen/endpoints"),
            "{:?}",
            daemon.named
        );
        assert!(!daemon.named.contains(&"mode"), "{:?}", daemon.named);
        assert!(daemon.stated_for_other_modes.is_empty());

        let library = ZenohNodeConfig::from_json5(TABLE).unwrap();
        assert_eq!(library.config.mode, LIBRARY_DEFAULT_MODE);
        assert!(library.config.listen.is_empty(), "{:?}", library.config);
        assert_eq!(library.stated_for_other_modes, vec!["listen/endpoints"]);

        for mode in [WhatAmI::Router, WhatAmI::Peer, WhatAmI::Client] {
            let doc = format!(r#"{{ mode: "{}" }}"#, mode.to_str());
            for reading in [ConfigReading::Library, ConfigReading::Daemon] {
                let ingest = ZenohNodeConfig::from_json5_read_as(&doc, reading).unwrap();
                assert_eq!(ingest.config.mode, mode, "{doc} under {reading:?}");
                assert_eq!(ingest.reading, reading);
                assert!(ingest.mode_left_unstated().is_none(), "{doc}");
                assert!(ingest.daemon_overrode.is_empty(), "{doc}");
            }
        }
    }

    /// The daemon reading hosts the admin space under the permissions the file
    /// states, over no block and over `enabled: false`; the file's `false` is
    /// recorded as overridden and its `true` is not. The library reading of the
    /// same files hosts none where the file enables none.
    #[test]
    fn the_daemon_reading_hosts_the_admin_space_whatever_the_file_says() {
        const OFF: &str = r#"{ adminspace: { enabled: false,
                                             permissions: { read: false, write: true } } }"#;
        let silent = read_as_daemon("{}");
        assert_eq!(
            silent.config.adminspace,
            Some(AdminspaceConfig {
                read: true,
                write: false
            })
        );
        assert!(silent.daemon_overrode.is_empty());

        let off = read_as_daemon(OFF);
        assert_eq!(
            off.config.adminspace,
            Some(AdminspaceConfig {
                read: false,
                write: true
            })
        );
        assert_eq!(off.daemon_overrode, vec!["adminspace/enabled"]);

        let on = read_as_daemon("{ adminspace: { enabled: true } }");
        assert!(on.config.adminspace.is_some());
        assert!(on.daemon_overrode.is_empty(), "{:?}", on.daemon_overrode);

        assert_eq!(
            ZenohNodeConfig::from_json5("{}").unwrap().config.adminspace,
            None
        );
        let library_off = ZenohNodeConfig::from_json5(OFF).unwrap();
        assert_eq!(library_off.config.adminspace, None);
        assert!(library_off.daemon_overrode.is_empty());
    }

    /// The daemon reading turns plugin lookup by name on whatever the file
    /// says, without naming the key; a stated `false` is recorded as overridden
    /// where the build reads the key, and the library reading keeps it.
    #[test]
    fn the_daemon_reading_turns_plugin_loading_on_whatever_the_file_says() {
        const KEY: &str = "plugins_loading/enabled";
        const OFF: &str = "{ plugins_loading: { enabled: false } }";
        let silent = read_as_daemon("{}");
        assert_eq!(silent.config.plugins_loading_enabled, Some(true));
        assert!(!silent.named.contains(&KEY));
        assert_eq!(
            ZenohNodeConfig::from_json5("{}")
                .unwrap()
                .config
                .plugins_loading_enabled,
            None
        );

        let off = read_as_daemon(OFF);
        assert_eq!(off.config.plugins_loading_enabled, Some(true));
        if config_key_in_build(KEY) {
            assert_eq!(off.daemon_overrode, vec![KEY]);
            assert_eq!(
                ZenohNodeConfig::from_json5(OFF)
                    .unwrap()
                    .config
                    .plugins_loading_enabled,
                Some(false)
            );
            let on = read_as_daemon("{ plugins_loading: { enabled: true } }");
            assert!(on.daemon_overrode.is_empty(), "{:?}", on.daemon_overrode);
        } else {
            // A build without the plugin plane reads `false` as stating
            // nothing, so there is no stated value to override.
            assert!(off.daemon_overrode.is_empty(), "{:?}", off.daemon_overrode);
        }
    }

    /// The daemon fills an unset multicast switch with `true`, which is the
    /// library's own reading of the silence, and keeps a stated `false`.
    #[test]
    fn the_daemon_reading_fills_an_unset_multicast_switch_and_keeps_a_stated_one() {
        const OFF: &str = "{ scouting: { multicast: { enabled: false } } }";
        for reading in [ConfigReading::Library, ConfigReading::Daemon] {
            let silent = ZenohNodeConfig::from_json5_read_as("{}", reading).unwrap();
            assert!(silent.config.multicast_scouting, "{reading:?}");
            let off = ZenohNodeConfig::from_json5_read_as(OFF, reading).unwrap();
            assert!(!off.config.multicast_scouting, "{reading:?}");
            assert!(off.daemon_overrode.is_empty(), "{reading:?}");
        }
    }

    /// The sentence for a silent `mode` names the role this ingest took, the
    /// reading that took it, and the other reading's role.
    #[test]
    fn the_unstated_mode_sentence_names_the_reading_it_was_read_under() {
        let library = ZenohNodeConfig::from_json5("{}")
            .unwrap()
            .mode_left_unstated()
            .expect("the document names no mode");
        assert_eq!(library.read_as, LIBRARY_DEFAULT_MODE);
        let said = library.to_string();
        for part in [
            format!(
                "read as `{}` (the zenoh library default)",
                LIBRARY_DEFAULT_MODE.to_str()
            ),
            format!(
                "a zenoh daemon reads the same silence as `{}`",
                DAEMON_DEFAULT_MODE.to_str()
            ),
        ] {
            assert!(said.contains(&part), "{said}");
        }

        let daemon = read_as_daemon("{}")
            .mode_left_unstated()
            .expect("the document names no mode");
        assert_eq!(daemon.read_as, DAEMON_DEFAULT_MODE);
        assert_eq!(daemon.reading, ConfigReading::Daemon);
        let said = daemon.to_string();
        for part in [
            format!(
                "read as `{}` (as a zenoh daemon reads it)",
                DAEMON_DEFAULT_MODE.to_str()
            ),
            format!(
                "a zenoh library session reads the same silence as `{}`",
                LIBRARY_DEFAULT_MODE.to_str()
            ),
        ] {
            assert!(said.contains(&part), "{said}");
        }
    }

    /// The reader takes the JSON5 an operator's file is actually written in,
    /// not the strict-JSON subset wz's own emitter happens to produce.
    #[test]
    fn a_hand_written_json5_config_reads_the_same_as_its_strict_json_twin() {
        let json5 = ZenohNodeConfig::from_json5(
            r#"
            /// The operator's own file, comments and all.
            {
              mode: 'router',           // single quotes are JSON5
              listen: { endpoints: ["tcp/0.0.0.0:7447",], },  /* trailing comma */
            }
            "#,
        )
        .unwrap();
        let strict = ZenohNodeConfig::from_json5(
            r#"{"mode": "router", "listen": {"endpoints": ["tcp/0.0.0.0:7447"]}}"#,
        )
        .unwrap();
        assert_eq!(json5, strict);
        assert_eq!(json5.config.mode, WhatAmI::Router);
        assert_eq!(json5.config.listen, vec!["tcp/0.0.0.0:7447".to_string()]);
    }

    /// R2567 — the usrpwd dictionary path is READ from config, and its absence
    /// is distinguishable from its presence.
    ///
    /// The absent case is the half worth asserting: `None` means "this node does
    /// not respond to usrpwd at all", which `UsrPwdMethod::responder` later
    /// folds differently from a dictionary that parses to zero users. If ingest
    /// collapsed absent into empty-string or empty-table, that distinction would
    /// be gone before anything could act on it — and an unconfigured node would
    /// become one that rejects every peer.
    #[test]
    fn the_usrpwd_dictionary_path_is_read_and_its_absence_is_distinguishable() {
        let with_key = ZenohNodeConfig::from_json5(
            r#"{"transport": {"auth": {"usrpwd": {"dictionary_file": "/etc/wz/creds"}}}}"#,
        )
        .unwrap();
        assert_eq!(
            with_key.config.usrpwd_dictionary_file.as_deref(),
            Some("/etc/wz/creds"),
            "the path must reach the parsed config"
        );

        let without = ZenohNodeConfig::from_json5(r#"{"mode": "peer"}"#).unwrap();
        assert_eq!(
            without.config.usrpwd_dictionary_file, None,
            "an absent key is None, not an empty path"
        );
    }

    /// The usrpwd initiator credential lands in its own fields, each on its own, and the
    /// password never appears in a print of the config.
    ///
    /// The `Debug` half is the one that matters in production: a node's config is printed in
    /// assertion output, in a host's startup log and in bug reports, and a password held as a
    /// plain string would be in all of them. The user name is not a secret and is printed.
    #[test]
    fn the_usrpwd_credential_is_read_per_key_and_the_password_is_not_printed() {
        let both = ZenohNodeConfig::from_json5(
            r#"{"transport": {"auth": {"usrpwd": {"user": "alice", "password": "hunter2-secret"}}}}"#,
        )
        .unwrap();
        assert_eq!(both.config.usrpwd_user.as_deref(), Some("alice"));
        assert_eq!(
            both.config.usrpwd_password.as_ref().map(SecretText::expose),
            Some("hunter2-secret")
        );
        let printed = format!("{:?}", both.config);
        assert!(
            !printed.contains("hunter2-secret"),
            "a print of the config showed the password: {printed}"
        );
        assert!(printed.contains("alice"), "the user name is not a secret");

        let user_only = ZenohNodeConfig::from_json5(
            r#"{"transport": {"auth": {"usrpwd": {"user": "alice"}}}}"#,
        )
        .unwrap();
        assert_eq!(user_only.config.usrpwd_user.as_deref(), Some("alice"));
        assert_eq!(
            user_only.config.usrpwd_password, None,
            "each key lands in its own field"
        );

        let neither = ZenohNodeConfig::from_json5(r#"{"mode": "peer"}"#).unwrap();
        assert_eq!(neither.config.usrpwd_user, None);
        assert_eq!(neither.config.usrpwd_password, None);
    }

    /// R2627 — each pubkey identity key lands in ITS OWN field.
    ///
    /// `every_honoured_key_is_actually_read` cannot see this: it drives one key
    /// at a time and asserts only that the config differs from the default, so an
    /// arm writing `public_key_pem` into the PRIVATE field would satisfy it. That
    /// transposition is the one that matters here — it produces a node that
    /// advertises its private key. So all four are driven at once with four
    /// DISTINCT values, and a swap of any two arms fails on the value.
    #[test]
    fn the_pubkey_identity_keys_each_land_in_their_own_field() {
        let ingest = ZenohNodeConfig::from_json5(
            r#"{ "transport": { "auth": { "pubkey": {
                   "public_key_pem": "PUB-PEM", "private_key_pem": "PRI-PEM",
                   "public_key_file": "/pub.pem", "private_key_file": "/pri.pem" } } } }"#,
        )
        .unwrap();
        assert!(ingest.ignored.is_empty(), "{:?}", ingest.ignored);
        let c = &ingest.config;
        assert_eq!(c.pubkey_public_key_pem.as_deref(), Some("PUB-PEM"));
        assert_eq!(c.pubkey_private_key_pem.as_deref(), Some("PRI-PEM"));
        assert_eq!(c.pubkey_public_key_file.as_deref(), Some("/pub.pem"));
        assert_eq!(c.pubkey_private_key_file.as_deref(), Some("/pri.pem"));

        // Absence is None on all four, not an empty string: `keypair_from_config`
        // treats an absent pair as "not configured" and a present-but-empty one
        // as a decode error, so collapsing them would turn an unconfigured node
        // into one that fails to start.
        let without = ZenohNodeConfig::from_json5(r#"{"mode": "peer"}"#).unwrap();
        assert_eq!(without.config.pubkey_public_key_pem, None);
        assert_eq!(without.config.pubkey_private_key_pem, None);
        assert_eq!(without.config.pubkey_public_key_file, None);
        assert_eq!(without.config.pubkey_private_key_file, None);
    }

    /// R2627 — the JOIN: a config document, through the reader, through
    /// `pubkey_pem_config`, through the loader, yields the key it named.
    ///
    /// The reader test above and the loader's own tests are each correct about
    /// their half, and the transposition this guards against lives in neither —
    /// it lives in the mapping between them. A real keypair is used, because the
    /// assertion is that the SAME key comes back, and only a real key can be
    /// wrong in the way a swapped mapping would make it wrong: the public and
    /// private PEMs are not interchangeable text, so a swap fails to decode.
    #[cfg(feature = "access-extauth-pubkey")]
    #[test]
    fn a_configured_pubkey_identity_loads_through_the_one_mapping() {
        use rsa::pkcs1::{EncodeRsaPrivateKey, EncodeRsaPublicKey, LineEnding};
        use rsa::{RsaPrivateKey, RsaPublicKey};

        let private =
            RsaPrivateKey::new(&mut rand::rngs::OsRng, 512).expect("512-bit test RSA key");
        let public_pem = RsaPublicKey::from(&private)
            .to_pkcs1_pem(LineEnding::LF)
            .expect("public PEM");
        let private_pem = private.to_pkcs1_pem(LineEnding::LF).expect("private PEM");

        // Built as a JSON value so the multi-line PEM is escaped correctly rather
        // than hand-quoted into a raw string.
        let doc = serde_json::json!({
            "transport": { "auth": { "pubkey": {
                "public_key_pem": public_pem,
                "private_key_pem": private_pem.as_str(),
            } } }
        })
        .to_string();

        let ingest = ZenohNodeConfig::from_json5(&doc).unwrap();
        let loaded =
            crate::extauth_pubkey_store::keypair_from_config(ingest.config.pubkey_pem_config())
                .expect("a configured, matched pair loads")
                .expect("and is reported configured");
        assert_eq!(loaded, private);
    }

    #[test]
    fn the_zero_sentinel_of_an_unpopulated_wz_config_is_not_emitted() {
        // A default `WzConfig` carries `0` for the handshake-fixed fields (it
        // has not opened anything yet). Emitting that produces a config zenoh
        // accepts and cannot run, so the sentinel takes zenoh's default.
        let wz = crate::config::WzConfig::default();
        assert_eq!(wz.batch_size, 0);
        let z = ZenohNodeConfig::from_wz(&wz);
        assert_eq!(z.batch_size, 65_535);
        assert_eq!(z.lease_ms, 10_000);
        assert!(z.validate().is_empty(), "{:?}", z.validate());
    }

    // ── R2075 (open-debt item 499) — upstream's mode-dependent spelling ──
    //
    // Each witness below states the spelling that was REFUSED and the one that
    // already worked, in the same test. The pairing matters more than usual
    // here: the failure this round removes is not a wrong value, it is a node
    // that does not start, so a reader that merely stopped erroring would look
    // fixed while resolving the wrong entry.

    /// Build `{ mode: "router", <path as nested objects>: <value> }`.
    ///
    /// From the slash path rather than hand-written per key, so the sweep below
    /// can be driven by the constant instead of by a second list that would
    /// drift from it.
    fn doc_with(path: &str, value: &str) -> String {
        let segs: Vec<&str> = path.split('/').collect();
        let mut out = String::from("{ mode: \"router\", ");
        for (i, seg) in segs.iter().enumerate() {
            out.push_str(seg);
            out.push_str(": ");
            if i + 1 < segs.len() {
                out.push_str("{ ");
            }
        }
        out.push_str(value);
        for _ in 1..segs.len() {
            out.push_str(" }");
        }
        out.push_str(" }");
        out
    }

    /// A `{ router, peer, client }` table resolves to THIS node's own entry.
    ///
    /// The same bytes handed to three nodes of different modes must yield three
    /// different answers — that is what makes this a RESOLUTION and not a parse.
    /// A reader that returned the first entry, or the whole table, would pass a
    /// test that only asked whether it stopped erroring.
    #[test]
    fn a_mode_table_resolves_to_this_nodes_own_entry() {
        const TABLE: &str = r#"{ mode: "MODE",
             listen: { endpoints: { router: ["tcp/10.0.0.1:7447"],
                                    peer:   ["tcp/10.0.0.2:7447"],
                                    client: ["tcp/10.0.0.3:7447"] } } }"#;
        for (mode, want) in [
            ("router", "tcp/10.0.0.1:7447"),
            ("peer", "tcp/10.0.0.2:7447"),
            ("client", "tcp/10.0.0.3:7447"),
        ] {
            let ingest = ZenohNodeConfig::from_json5(&TABLE.replace("MODE", mode))
                .unwrap_or_else(|e| panic!("{mode}: {e:?}"));
            assert_eq!(ingest.config.listen, vec![String::from(want)], "{mode}");
            assert!(ingest.named.contains(&"listen/endpoints"), "{mode}");
        }

        // The `Unique` spelling, beside it and unchanged.
        let plain = ZenohNodeConfig::from_json5(
            r#"{ mode: "router", listen: { endpoints: ["tcp/10.0.0.9:7447"] } }"#,
        )
        .expect("the plain spelling still reads");
        assert_eq!(plain.config.listen, vec![String::from("tcp/10.0.0.9:7447")]);
    }

    /// A table that names no entry for this node is NO INSTRUCTION, not an
    /// error — the same fallback a real zenohd takes, whose `.get(whatami)`
    /// returns `None` and leaves the key at its default.
    #[test]
    fn a_mode_table_without_this_nodes_entry_is_no_instruction() {
        let ingest = ZenohNodeConfig::from_json5(
            r#"{ mode: "client", listen: { endpoints: { router: ["tcp/10.0.0.1:7447"] } } }"#,
        )
        .expect("a table that does not mention clients is not an error");
        assert!(
            ingest.config.listen.is_empty(),
            "{:?}",
            ingest.config.listen
        );
        assert!(!ingest.named.contains(&"listen/endpoints"));
    }

    /// An object whose fields are not ALL mode names is REFUSED rather than read
    /// as a value. `rooter:` is one keystroke from `router:`, and a reader that
    /// shrugged at it would let the operator believe the setting took effect.
    ///
    /// ⛔ The MIXED table is the case that carries this test, and it was added
    /// because a mutation found the first cut vacuous: with only the all-wrong
    /// table below, weakening the check from `all` to `any` changed nothing,
    /// because no field was a mode name either way. A typo NEXT TO a valid entry
    /// is also the realistic operator mistake — the one where a config half
    /// works and the half that does not is silent.
    #[test]
    fn a_table_whose_fields_are_not_all_modes_is_refused() {
        for doc in [
            r#"{ mode: "router", listen: { endpoints: { rooter: ["tcp/10.0.0.1:7447"] } } }"#,
            r#"{ mode: "router", listen: { endpoints: { router: ["tcp/10.0.0.1:7447"],
                                                        rooter: ["tcp/10.0.0.2:7447"] } } }"#,
        ] {
            let err = match ZenohNodeConfig::from_json5(doc) {
                Ok(read) => panic!("`rooter` is not a mode, and it read anyway: {read:?}\n{doc}"),
                Err(e) => e,
            };
            assert!(
                matches!(
                    err,
                    ConfigIngestError::WrongType {
                        path: "listen/endpoints",
                        ..
                    }
                ),
                "{err:?}\n{doc}"
            );
        }
    }

    /// EVERY key upstream declares mode-dependent takes both spellings, swept
    /// from the constant rather than from a list written here.
    ///
    /// A key added to `MODE_DEPENDENT_CONFIG_KEYS` without a reader that
    /// resolves its table reds this, and so does one that is not honoured at all
    /// — the two halves of "this constant describes the reader".
    #[test]
    fn every_mode_dependent_key_takes_both_spellings() {
        assert!(
            !MODE_DEPENDENT_CONFIG_KEYS.is_empty(),
            "an empty population is green for the wrong reason"
        );
        for key in MODE_DEPENDENT_CONFIG_KEYS {
            assert!(
                honours_config_key(key),
                "{key} is declared mode-dependent and is not honoured at all"
            );
            let value = match *key {
                "connect/endpoints" | "listen/endpoints" => "[\"tcp/10.0.0.1:7447\"]",
                // R2141 — the two autoconnect keys are the first mode-dependent
                // ones whose value is neither a bool nor an endpoint list.
                "scouting/multicast/autoconnect"
                | "scouting/gossip/autoconnect"
                | "scouting/gossip/target" => "[\"router\", \"peer\"]",
                "scouting/multicast/autoconnect_strategy"
                | "scouting/gossip/autoconnect_strategy" => "\"greater-zid\"",
                // R2159 (open-debt item 229) — the two `timeout_ms` keys are
                // the first mode-dependent INTEGERS, and `-1` rather than a
                // positive: it is the one value of this key that a reader
                // reaching for `want_u64` (every other integer key in this
                // file) would refuse outright, so the sweep asks for the
                // spelling that separates the two parsers.
                "connect/timeout_ms" | "listen/timeout_ms" => "-1",
                _ => "true",
            };
            let plain = doc_with(key, value);
            ZenohNodeConfig::from_json5(&plain)
                .unwrap_or_else(|e| panic!("{key} plain spelling: {e:?}\n{plain}"));
            let table = doc_with(key, &format!("{{ router: {value} }}"));
            ZenohNodeConfig::from_json5(&table)
                .unwrap_or_else(|e| panic!("{key} table spelling: {e:?}\n{table}"));
        }

        // R2141 — `autoconnect_strategy` is the one key with a THIRD spelling:
        // its value nests a TARGET table under the mode layer, so all three of
        // `"always"`, `{ router: .. }` and `{ to_router: .. }` are documents a
        // real zenohd starts on (`ModeDependentValue<TargetDependentValue<..>>`,
        // `mode_dependent.rs`). The sweep above cannot reach the third, because
        // it is written against keys whose two layers are one.
        //
        // The pair below is what makes the ambiguity resolution testable at all:
        // both objects are `{ <name>: <strategy> }` and only the FIELD NAME says
        // which layer it belongs to.
        const STRATEGY: &str = "scouting/multicast/autoconnect_strategy";
        for (spelling, want) in [
            (
                "{ to_router: \"always\", to_peer: \"greater-zid\" }",
                AutoConnectStrategies::PerTarget {
                    to_router: Some(AutoConnectStrategy::Always),
                    to_peer: Some(AutoConnectStrategy::GreaterZid),
                    to_client: None,
                },
            ),
            (
                // A MODE table whose row for `router` is itself a TARGET table —
                // the doubly-nested shape `DEFAULT_CONFIG.json5` itself writes.
                "{ router: { to_peer: \"greater-zid\" } }",
                AutoConnectStrategies::PerTarget {
                    to_router: None,
                    to_peer: Some(AutoConnectStrategy::GreaterZid),
                    to_client: None,
                },
            ),
        ] {
            let doc = doc_with(STRATEGY, spelling);
            let ingest = ZenohNodeConfig::from_json5(&doc)
                .unwrap_or_else(|e| panic!("{STRATEGY} {spelling}: {e:?}\n{doc}"));
            assert_eq!(
                ingest.config.scout_multicast_autoconnect_strategy,
                Some(want),
                "{spelling}"
            );
        }
    }

    /// R3075 -- the four gossip keys land in their fields, the three mode tables resolved for
    /// THIS node's own mode and the plain bool read once, and a document that names none
    /// leaves every field `None` (zenoh's defaults are the session's to apply, and a stated
    /// empty set is the different instruction "nobody").
    #[test]
    fn the_gossip_keys_are_read_for_this_nodes_own_mode() {
        let doc = r#"{ mode: "peer", scouting: { gossip: {
            enabled: false,
            target: { router: ["router"], peer: [] },
            autoconnect: { router: [], peer: ["router"] },
            autoconnect_strategy: { peer: { to_router: "greater-zid" } },
        } } }"#;
        let read = ZenohNodeConfig::from_json5(doc).unwrap_or_else(|e| panic!("{e:?}\n{doc}"));
        assert_eq!(read.config.scout_gossip_enabled, Some(false));
        assert_eq!(
            read.config.scout_gossip_target,
            Some(WhatAmIMatcher::empty()),
            "a peer's row of the target table is empty, which is an instruction and not silence"
        );
        assert_eq!(
            read.config.scout_gossip_autoconnect,
            Some(WhatAmIMatcher::empty().router()),
            "the peer's row, not the router's"
        );
        assert_eq!(
            read.config.scout_gossip_autoconnect_strategy,
            Some(AutoConnectStrategies::PerTarget {
                to_router: Some(AutoConnectStrategy::GreaterZid),
                to_peer: None,
                to_client: None,
            })
        );

        let silent = ZenohNodeConfig::from_json5(r#"{ mode: "peer" }"#).expect("an empty peer");
        assert_eq!(silent.config.scout_gossip_enabled, None);
        assert_eq!(silent.config.scout_gossip_target, None);
        assert_eq!(silent.config.scout_gossip_autoconnect, None);
        assert_eq!(silent.config.scout_gossip_autoconnect_strategy, None);

        // A router's role reads the router's rows.
        let router = ZenohNodeConfig::from_json5(
            r#"{ mode: "router", scouting: { gossip: { target: { router: ["peer"], peer: [] } } } }"#,
        )
        .expect("a router");
        assert_eq!(
            router.config.scout_gossip_target,
            Some(WhatAmIMatcher::empty().peer())
        );
    }

    // ── R2078 (open-debt item 501) — the acceptance boundary, tightened ──

    /// A typo BELOW an unhonoured key is refused, and the shapes that
    /// legitimately deepen are still read.
    ///
    /// The pair is the whole trade. Tightening is only worth doing if it stops
    /// exactly what a real zenohd stops and nothing else: refusing a document
    /// upstream accepts would stop a working deployment, which is a worse
    /// failure than letting a typo through. Both halves are measured against a
    /// real zenohd by `wz_reads_a_stock_zenohd_config`'s boundary leg; these are
    /// the same claims where a unit test can hold them.
    #[test]
    fn a_typo_below_an_unhonoured_key_is_refused_and_the_deepenable_shapes_are_not() {
        for doc in [
            // Nothing in wz READS these, so before this round nothing
            // type-checked them either and the prefix rule said yes.
            r#"{ mode: "peer", access_control: { enabled: { xyz: true } } }"#,
            r#"{ mode: "peer", transport: { auth: { usrpwd: { user: { xyz: 1 } } } } }"#,
            r#"{ mode: "peer", transport: { link: { tls: { root_ca_certificat: "/x" } } } }"#,
        ] {
            let err = match ZenohNodeConfig::from_json5(doc) {
                Ok(read) => panic!("a key upstream refuses was accepted: {read:?}\n{doc}"),
                Err(e) => e,
            };
            assert!(
                matches!(err, ConfigIngestError::UnknownKey { .. }),
                "{err:?}\n{doc}"
            );
        }

        // The controls: each deepens BELOW a key the surface names, and a real
        // zenohd starts on every one of them.
        for doc in [
            r#"{ mode: "peer", plugins: { rest: { http_port: 8000 } } }"#,
            r#"{ mode: "peer", metadata: { name: "strawberry" } }"#,
            r#"{ mode: "peer", connect: { retry: { period_init_mss: 250 } } }"#,
            r#"{ mode: "peer", connect: { timeout_ms: { router: 1000, peer: 2000 } } }"#,
            r#"{ mode: "peer", scouting: { gossip: { autoconnect_strategy:
                 { peer: { to_router: "always" } } } } }"#,
        ] {
            ZenohNodeConfig::from_json5(doc)
                .unwrap_or_else(|e| panic!("a document zenohd accepts was refused: {e:?}\n{doc}"));
        }
    }

    /// Every key in the deepenable exception list is one the census surface
    /// actually names.
    ///
    /// An entry that names nothing would widen the boundary for a path upstream
    /// has no key at, which is the direction that quietly re-opens what this
    /// round closed. The list is also required NON-EMPTY: an empty one would
    /// make the boundary exact everywhere and refuse `plugins.rest.http_port`.
    #[test]
    fn every_deepenable_key_is_one_the_upstream_surface_names() {
        assert!(!DEEPENABLE_UPSTREAM_KEYS.is_empty());
        for key in DEEPENABLE_UPSTREAM_KEYS {
            assert!(
                upstream_surface().any(|surface_key| surface_key == *key),
                "{key} is an exception to the boundary and is not in the surface at all"
            );
        }
        // And every key upstream declares mode-dependent must be here: the table
        // spelling is legal on all of them, so a missing one is a refusal wz
        // would issue and zenohd would not.
        for key in MODE_DEPENDENT_CONFIG_KEYS {
            assert!(
                DEEPENABLE_UPSTREAM_KEYS.contains(key),
                "{key} takes a `{{ router, peer, client }}` table and the boundary \
                 would refuse it"
            );
        }
    }

    /// Build `{ mode: "peer", <path as nested objects>: <value> }`.
    fn nested(path: &str, value: &str) -> String {
        let segs: Vec<&str> = path.split('/').collect();
        let mut out = String::from("{ mode: \"peer\", ");
        for (i, seg) in segs.iter().enumerate() {
            out.push_str(seg);
            out.push_str(": ");
            if i + 1 < segs.len() {
                out.push_str("{ ");
            }
        }
        out.push_str(value);
        for _ in 1..segs.len() {
            out.push_str(" }");
        }
        out.push_str(" }");
        out
    }

    /// A table that names no row for this node lands in the THIRD list, and the
    /// SAME document read by the mode it does name lands in `named`.
    ///
    /// R2081 (open-debt item 500) — the pair is the point. One document, two
    /// readers, two different answers, and neither of them is `ignored`: wz reads
    /// the key perfectly well in both cases. Before this round the first case
    /// reached no list at all, so an operator whose file spoke only to other
    /// nodes was told nothing about it.
    #[test]
    fn a_table_stated_only_for_other_modes_is_reported_as_exactly_that() {
        const DOC: &str =
            r#"{ mode: "MODE", listen: { endpoints: { router: ["tcp/10.0.0.1:7447"] } } }"#;

        let theirs = ZenohNodeConfig::from_json5(&DOC.replace("MODE", "client"))
            .expect("a table that does not mention clients is readable");
        assert_eq!(theirs.stated_for_other_modes, vec!["listen/endpoints"]);
        assert!(!theirs.named.contains(&"listen/endpoints"));
        assert!(theirs.ignored.is_empty(), "{:?}", theirs.ignored);
        assert!(theirs.config.listen.is_empty());

        let mine = ZenohNodeConfig::from_json5(&DOC.replace("MODE", "router"))
            .expect("the same document, read by the mode it names");
        assert!(mine.named.contains(&"listen/endpoints"));
        assert!(
            mine.stated_for_other_modes.is_empty(),
            "{:?}",
            mine.stated_for_other_modes
        );
        assert_eq!(mine.config.listen, vec![String::from("tcp/10.0.0.1:7447")]);

        // And the control for the axis itself: a document with no table at all
        // must not put anything in the new list.
        let plain = ZenohNodeConfig::from_json5(
            r#"{ mode: "client", listen: { endpoints: ["tcp/10.0.0.9:7447"] } }"#,
        )
        .expect("the plain spelling still reads");
        assert!(plain.stated_for_other_modes.is_empty());
        assert!(plain.named.contains(&"listen/endpoints"));
    }

    /// EVERY surface key outside the deepenable list refuses a deeper shape.
    ///
    /// R2079 (open-debt item 502) — the exhaustive half, on wz's side, and it is
    /// here rather than in the zenohd lane because it needs no oracle and can
    /// therefore cover the WHOLE surface instead of a sample. A key that quietly
    /// gained prefix-acceptance would show up here as an acceptance, which is
    /// the direction that re-opens R2078.
    ///
    /// The value is `{ zzz_not_a_mode: 1 }` on purpose: it is not a mode name, so
    /// a mode-dependent key refuses it too. The claim is about the SHAPE being
    /// rejected at the boundary, not about the value being right.
    #[test]
    fn every_surface_key_outside_the_deepenable_list_refuses_a_deeper_shape() {
        let mut checked = 0usize;
        for key in upstream_surface() {
            if DEEPENABLE_UPSTREAM_KEYS.contains(&key) {
                continue;
            }
            let doc = nested(key, "{ zzz_not_a_mode: 1 }");
            let err = match ZenohNodeConfig::from_json5(&doc) {
                Ok(read) => panic!("{key}: a deeper shape was accepted: {read:?}\n{doc}"),
                Err(e) => e,
            };
            assert!(
                matches!(err, ConfigIngestError::UnknownKey { .. }),
                "{key}: refused, but not at the boundary: {err:?}\n{doc}"
            );
            checked += 1;
        }
        assert!(
            checked > 80,
            "only {checked} key(s) were checked; the surface constants moved and \
             this sweep is no longer covering them"
        );
    }

    /// A mode table's own leaves are NOT reported as keys wz does not honour.
    ///
    /// Saying `listen/endpoints/router` was ignored would contradict the
    /// resolution that just consumed it, and would send an operator looking for
    /// a flag that already exists.
    #[test]
    fn a_mode_tables_leaves_are_not_reported_as_unhonoured() {
        let ingest = ZenohNodeConfig::from_json5(
            r#"{ mode: "router", listen: { endpoints: { router: ["tcp/10.0.0.1:7447"] } } }"#,
        )
        .expect("a mode table reads");
        assert!(ingest.ignored.is_empty(), "{:?}", ingest.ignored);
    }

    /// Every unhonoured key says WHICH KIND of unhonoured it is.
    ///
    /// R2148 (open-debt item 214) — the item's output is not a smaller number,
    /// it is a split of the NAMES: while "wz cannot do this" and "the reader was
    /// never told" share one list, "what is not supported" has no answer. This
    /// test is what stops them re-merging. A key added to
    /// [`UNHONOURED_UPSTREAM_CONFIG_KEYS`] without being classed lands in
    /// neither list and reds here, so the decision cannot be skipped — which is
    /// the whole reason the two lists RESTATE the keys instead of one being
    /// derived as the other's complement. A complement would classify every
    /// future key silently, which is exactly how this item would come back.
    ///
    /// The same shape the defaults leg uses for the honoured half: four classes
    /// that must account for `HONOURED_CONFIG_KEYS` exactly.
    #[test]
    fn every_unhonoured_key_says_which_kind_of_unhonoured_it_is() {
        assert!(!UNHONOURED_BEYOND_WZ.is_empty());
        // An empty reader-gap list is the state that list is meant to reach,
        // not the undivided one: every key below must still be classed, and
        // with no reader gap left each is a beyond-wz claim its group's anchor
        // stands behind (`UNHONOURED_READER_GAP`'s doc).
        if UNHONOURED_READER_GAP.is_empty() {
            println!(
                "unhonoured reader gap is EXHAUSTED: every key wz has the capability for is \
                 read; the {} left are each claimed beyond wz",
                UNHONOURED_BEYOND_WZ.len()
            );
        }

        let both: Vec<&&str> = UNHONOURED_BEYOND_WZ
            .iter()
            .filter(|k| UNHONOURED_READER_GAP.contains(k))
            .collect();
        assert!(
            both.is_empty(),
            "classed as BOTH kinds: {both:?} — a key wz cannot act on and \
             already acts on is two different answers to one question"
        );

        let unclassed: Vec<&&str> = UNHONOURED_UPSTREAM_CONFIG_KEYS
            .iter()
            .filter(|k| !UNHONOURED_BEYOND_WZ.contains(k) && !UNHONOURED_READER_GAP.contains(k))
            .collect();
        assert!(
            unclassed.is_empty(),
            "unhonoured and unclassed: {unclassed:?}. Every unhonoured key needs \
             a decision about WHY it is unhonoured — a subsystem wz lacks \
             (UNHONOURED_BEYOND_WZ), or a capability wz has whose key the reader \
             was never told (UNHONOURED_READER_GAP). Deciding is the point; the \
             lists are where the decision is recorded."
        );

        let orphaned: Vec<&&str> = UNHONOURED_BEYOND_WZ
            .iter()
            .chain(UNHONOURED_READER_GAP)
            .filter(|k| !UNHONOURED_UPSTREAM_CONFIG_KEYS.contains(k))
            .collect();
        assert!(
            orphaned.is_empty(),
            "classed but no longer unhonoured: {orphaned:?} — a classification \
             that outlived its key. If it became honoured, drop it from the \
             class in the round that moved it."
        );

        assert_eq!(
            UNHONOURED_BEYOND_WZ.len() + UNHONOURED_READER_GAP.len(),
            UNHONOURED_UPSTREAM_CONFIG_KEYS.len(),
            "the two kinds are disjoint and total above, so their sizes must sum \
             — a mismatch here means a duplicate inside one of them"
        );

        // The breakdown, not the total: "79 classed" would read the same whether
        // the reader-gap list held 4 keys or 0, and 0 is the undivided state.
        println!(
            "unhonoured upstream keys: {} total — {} beyond wz, {} reader gap {:?}",
            UNHONOURED_UPSTREAM_CONFIG_KEYS.len(),
            UNHONOURED_BEYOND_WZ.len(),
            UNHONOURED_READER_GAP.len(),
            UNHONOURED_READER_GAP
        );
    }

    /// A citation row is legal, unique, and sits in the list its KIND claims.
    ///
    /// R2150 (open-debt item 539) — the half of the evidence rule a unit test
    /// can answer without reading the tree. The other half — that the key is
    /// actually cited somewhere, and that the anchor names something that does
    /// or does not exist in wz's code — needs a sweep over every tracked `.rs`
    /// file and lives in `scripts/lib/unhonoured_kind_evidence_gate.py`. The
    /// split is deliberate rather than tidy: a predicate written in two places
    /// is two things to get wrong (R2147 wrote one three times and two of the
    /// three were missing a guard), so the LIST SHAPE is owned here and the
    /// TREE EVIDENCE is owned there, with no overlap.
    ///
    /// `wz-has-it` is checked in BOTH directions on purpose. One direction
    /// ("a `wz-has-it` row must be a reader gap") catches a row moved out of
    /// [`UNHONOURED_READER_GAP`] with its kind left behind; the other ("a
    /// reader gap must have a `wz-has-it` row") catches a key moved IN without
    /// evidence, which is the misclassification item 539 is named for.
    #[test]
    fn every_unhonoured_citation_row_is_legal_and_matches_its_list() {
        assert!(
            !UNHONOURED_CITATION_LEDGER.is_empty(),
            "an empty ledger passes every check below — a gate whose population \
             is zero reports green about nothing"
        );

        let bad_kind: Vec<&(&str, &str, &str)> = UNHONOURED_CITATION_LEDGER
            .iter()
            .filter(|(_, kind, _)| !UNHONOURED_CITATION_KINDS.contains(kind))
            .collect();
        assert!(
            bad_kind.is_empty(),
            "kind not in UNHONOURED_CITATION_KINDS: {bad_kind:?} — the static \
             gate dispatches on this word, and a word it does not know is a row \
             it would skip"
        );

        let mut seen: Vec<&str> = UNHONOURED_CITATION_LEDGER
            .iter()
            .map(|(k, ..)| *k)
            .collect();
        let before = seen.len();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(
            before,
            seen.len(),
            "a key carries two citation rows — two answers to one question, \
             which is the shape the two-list split exists to refuse"
        );

        let not_unhonoured: Vec<&str> = UNHONOURED_CITATION_LEDGER
            .iter()
            .map(|(k, ..)| *k)
            .filter(|k| !UNHONOURED_UPSTREAM_CONFIG_KEYS.contains(k))
            .collect();
        assert!(
            not_unhonoured.is_empty(),
            "citation row for a key that is not unhonoured: {not_unhonoured:?} \
             — if it became honoured, drop its row in the round that moved it"
        );

        let misplaced: Vec<&(&str, &str, &str)> = UNHONOURED_CITATION_LEDGER
            .iter()
            .filter(|(key, kind, _)| {
                let claims_capability = *kind == "wz-has-it";
                claims_capability != UNHONOURED_READER_GAP.contains(key)
            })
            .collect();
        assert!(
            misplaced.is_empty(),
            "kind and list disagree: {misplaced:?}. `wz-has-it` means wz ALREADY \
             ACTS ON the key, which is what UNHONOURED_READER_GAP is; every \
             other kind means the citation is about something else, which is \
             UNHONOURED_BEYOND_WZ. Moving a row between the lists without \
             moving its kind is exactly the un-caught misclassification item \
             539 names."
        );

        let unevidenced: Vec<&&str> = UNHONOURED_READER_GAP
            .iter()
            .filter(|k| {
                !UNHONOURED_CITATION_LEDGER
                    .iter()
                    .any(|(key, kind, _)| key == *k && *kind == "wz-has-it")
            })
            .collect();
        assert!(
            unevidenced.is_empty(),
            "reader gap with no `wz-has-it` row: {unevidenced:?} — the list's \
             own doc says every entry is evidenced by wz's source naming the \
             key, and until this row exists that sentence is prose"
        );

        // The breakdown, per kind, and a floor on each: a kind with no rows is
        // a branch of the static gate nobody has ever run, and "19 rows" reads
        // the same whether that is true or not.
        //
        // `wz-has-it` is the one kind whose rows ARE a list: the two checks
        // above bind its rows to `UNHONOURED_READER_GAP` one for one, so it is
        // empty exactly when every reader gap has been paid, which is that
        // list's goal rather than a branch gone quiet. Its floor is that list's.
        for kind in UNHONOURED_CITATION_KINDS {
            let rows: Vec<&str> = UNHONOURED_CITATION_LEDGER
                .iter()
                .filter(|(_, k, _)| k == kind)
                .map(|(key, ..)| *key)
                .collect();
            if *kind == "wz-has-it" {
                assert_eq!(
                    rows.len(),
                    UNHONOURED_READER_GAP.len(),
                    "every `wz-has-it` row is a reader gap and every reader gap has one"
                );
            } else {
                assert!(
                    !rows.is_empty(),
                    "citation kind `{kind}` has no rows — drop the kind or find its \
                     member; an unexercised branch is not coverage"
                );
            }
            println!("citation kind {kind}: {} row(s) {rows:?}", rows.len());
        }
    }

    /// Every unhonoured key carries exactly one decision, of a legal kind, with a reason a
    /// script reads whole, and a reader gap is never excluded.
    ///
    /// Totality is what makes the table a decision record rather than notes: a key added to
    /// [`UNHONOURED_UPSTREAM_CONFIG_KEYS`] with no row is a key nobody decided about, and a row
    /// outliving its key is a decision about something wz now honours.
    #[test]
    fn every_unhonoured_key_carries_one_disposition() {
        assert!(
            !UNHONOURED_DISPOSITIONS.is_empty(),
            "an empty disposition table decides nothing and passes every check below"
        );
        let kinds = UNHONOURED_DISPOSITION_KINDS;
        for (key, kind, reason) in UNHONOURED_DISPOSITIONS {
            assert!(
                kinds.contains(kind),
                "{key}: kind `{kind}` is not one of {kinds:?}"
            );
            assert!(
                !reason.trim().is_empty(),
                "{key}: a decision with no reason is not one a reader can check"
            );
            assert!(
                !reason.contains('"') && !reason.contains('\\') && !reason.contains("//"),
                "{key}: the reason {reason:?} holds a quote, a backslash or a comment marker, \
                 and deepenable_audit.py would read the row short"
            );
            assert!(
                UNHONOURED_UPSTREAM_CONFIG_KEYS.contains(key),
                "{key}: carries a disposition and is not unhonoured -- drop the row in the \
                 round that honours the key"
            );
            assert!(
                *kind != "exclude" || !UNHONOURED_READER_GAP.contains(key),
                "{key}: a reader gap is a capability wz has, and excluding its key declines \
                 something already built"
            );
        }

        let mut decided: Vec<&str> = UNHONOURED_DISPOSITIONS
            .iter()
            .map(|(key, ..)| *key)
            .collect();
        let before = decided.len();
        decided.sort_unstable();
        decided.dedup();
        assert_eq!(
            before,
            decided.len(),
            "a key carries two dispositions -- two decisions about one key"
        );

        let undecided: Vec<&&str> = UNHONOURED_UPSTREAM_CONFIG_KEYS
            .iter()
            .filter(|k| !decided.contains(k))
            .collect();
        assert!(
            undecided.is_empty(),
            "unhonoured with no decision: {undecided:?}. Each needs a row in \
             UNHONOURED_DISPOSITIONS: build it, or exclude it and say why."
        );

        for kind in kinds {
            let rows: Vec<&str> = UNHONOURED_DISPOSITIONS
                .iter()
                .filter(|(_, k, _)| k == kind)
                .map(|(key, ..)| *key)
                .collect();
            println!(
                "unhonoured disposition {kind}: {} key(s) {rows:?}",
                rows.len()
            );
        }
    }

    /// Every key wz CANNOT act on says which subsystem it would need.
    ///
    /// R2151 (open-debt item 540) — the list-shape half of the mirror, split
    /// from the tree-evidence half the same way R2150 split the citation
    /// ledger: this test owns TOTALITY and DISJOINTNESS, and
    /// `unhonoured_kind_evidence_gate.py` owns "the anchor is absent from wz's
    /// code" and "the doc names it", which need a sweep. No predicate is
    /// written in both places.
    ///
    /// Totality is the load-bearing half. A key added to
    /// [`UNHONOURED_BEYOND_WZ`] with no group is a key whose "wz cannot do
    /// this" rests on nothing, and that is the state every one of the eleven
    /// rows R2151 moved was in.
    #[test]
    fn every_key_wz_cannot_act_on_names_the_subsystem_it_would_need() {
        assert!(
            !UNHONOURED_BEYOND_GROUPS.is_empty(),
            "an empty group table accounts for nothing and passes every check \
             below by having no rows"
        );

        let mut grouped: Vec<&str> = UNHONOURED_BEYOND_GROUPS
            .iter()
            .flat_map(|(_, _, keys)| keys.iter().copied())
            .collect();
        let before = grouped.len();
        grouped.sort_unstable();
        grouped.dedup();
        assert_eq!(
            before,
            grouped.len(),
            "a key is in two groups — two answers to 'which subsystem does this \
             need', which is the undivided state the table exists to end"
        );

        let ungrouped: Vec<&&str> = UNHONOURED_BEYOND_WZ
            .iter()
            .filter(|k| !grouped.contains(k))
            .collect();
        assert!(
            ungrouped.is_empty(),
            "beyond-wz key in no group: {ungrouped:?}. Saying wz cannot act on a \
             key is a claim about a subsystem wz does not have; name it in \
             UNHONOURED_BEYOND_GROUPS so the static gate can check it is still \
             absent."
        );

        let stale: Vec<&&str> = grouped
            .iter()
            .filter(|k| !UNHONOURED_BEYOND_WZ.contains(k))
            .collect();
        assert!(
            stale.is_empty(),
            "grouped key that is no longer beyond wz: {stale:?} — if it became \
             a reader gap or honoured, drop it from its group in the round that \
             moved it"
        );

        let mut anchors: Vec<&str> = UNHONOURED_BEYOND_GROUPS
            .iter()
            .map(|(_, anchor, _)| *anchor)
            .collect();
        let n = anchors.len();
        anchors.sort_unstable();
        anchors.dedup();
        assert_eq!(
            n,
            anchors.len(),
            "two groups share an anchor — then they are one group, and the \
             split is telling a reader something the data does not"
        );

        for (need, anchor, keys) in UNHONOURED_BEYOND_GROUPS {
            assert!(
                !keys.is_empty(),
                "group `{need}` ({anchor}) holds no key — an absence claim about \
                 nothing"
            );
            println!("beyond group {anchor}: {} key(s) — {need}", keys.len());
        }
    }

    /// Whether `path` names something strictly INSIDE `key`.
    ///
    /// The length guard is not decoration: `path == key` would index one byte
    /// past the end of `path`. `wz_accepts` spells the same predicate the
    /// same way, and the three tests below share this one rather than each
    /// restating it — a partition rule written three times is three things to
    /// get wrong, and two of the three drafts here were missing the guard.
    fn strictly_below(path: &str, key: &str) -> bool {
        path.len() > key.len() && path.starts_with(key) && path.as_bytes()[key.len()] == b'/'
    }

    /// Which side claims the leaves a document can put BELOW a surface key.
    ///
    /// R2147 (open-debt items 215 and 217) — the population is
    /// [`DEEPENABLE_UPSTREAM_KEYS`], and it is not a list of interesting cases:
    /// it is DEFINED as the keys below which a real zenohd accepts leaves this
    /// tree's census surface does not list, one zenohd run per entry. So it is
    /// exactly the set of places where the census DENOMINATOR is a function of
    /// what the operator's file fills in, which is the sentence both items are
    /// about. Deriving it rather than naming cases is the whole method here: a
    /// key that becomes deepenable joins this population by joining that list.
    ///
    /// Each member must be claimed by exactly one mechanism, and WHICH one is
    /// forced by whether wz honours the key:
    ///
    /// * MODE — the key is in [`MODE_DEPENDENT_CONFIG_KEYS`], so its deeper
    ///   leaves are the `{ router, peer, client }` table wz just resolved and
    ///   `inside_a_mode_table` keeps them out of the ignored partition;
    /// * SUBTREE — the key has entries in [`HONOURED_SUBTREE_LEAVES`], so the
    ///   named fields of a honoured block are claimed one by one;
    /// * OPAQUE — nothing claims them, so they fall into `ignored`.
    ///
    /// A HONOURED key that is OPAQUE is item 215's defect: wz would apply the
    /// block and report its own fields as "wz does not honour this" in the same
    /// breath. Nothing caught that before this test — R2141 moved three
    /// deepenable keys into the honoured half and got it right by hand, and
    /// R311y849 added [`HONOURED_SUBTREE_LEAVES`] for `connect/retry` by hand.
    /// So this is a ratchet over a population that is currently clean, not a fix
    /// for a live defect, and saying so is part of the claim.
    #[test]
    fn every_denominator_shifting_key_is_claimed_by_the_side_that_honours_it() {
        assert!(
            !DEEPENABLE_UPSTREAM_KEYS.is_empty(),
            "the population is empty, so every rule below is vacuous"
        );

        let mut mode = Vec::new();
        let mut subtree = Vec::new();
        let mut section = Vec::new();
        let mut value = Vec::new();
        let mut opaque = Vec::new();
        for key in DEEPENABLE_UPSTREAM_KEYS {
            let honoured = HONOURED_CONFIG_KEYS.contains(key);
            let claimed_by_table = MODE_DEPENDENT_CONFIG_KEYS.contains(key);
            let claimed_by_fields = HONOURED_SUBTREE_LEAVES
                .iter()
                .any(|leaf| strictly_below(leaf, key));
            // R2788 — the fourth claim: a section whose members' leaves are
            // judged by their owner's reader.
            let claimed_by_section = HONOURED_SECTIONS.contains(key);
            // §5.23 `adminspace-core` — the fifth claim: a value carried whole.
            let claimed_by_value = HONOURED_VALUES.contains(key);
            assert!(
                [
                    claimed_by_table,
                    claimed_by_fields,
                    claimed_by_section,
                    claimed_by_value
                ]
                .iter()
                .filter(|claimed| **claimed)
                .count()
                    <= 1,
                "{key} is claimed twice: a mode table, named subtree fields, a \
                 section's own reader and a value carried whole are different \
                 readings of the same leaves"
            );

            if claimed_by_table {
                mode.push(*key);
            } else if claimed_by_fields {
                subtree.push(*key);
            } else if claimed_by_section {
                section.push(*key);
            } else if claimed_by_value {
                value.push(*key);
            } else {
                opaque.push(*key);
            }

            if honoured {
                assert!(
                    claimed_by_table || claimed_by_fields || claimed_by_section || claimed_by_value,
                    "{key} is HONOURED and its deeper leaves are claimed by \
                     nothing, so a file that fills the block gets it applied and \
                     its own fields reported as unhonoured. Add the fields to \
                     HONOURED_SUBTREE_LEAVES, or the key to \
                     MODE_DEPENDENT_CONFIG_KEYS if upstream spells it \
                     `ModeDependentValue`."
                );
            } else {
                assert!(
                    !claimed_by_fields && !claimed_by_section && !claimed_by_value,
                    "{key} is NOT honoured yet has its leaves claimed — claiming \
                     leaves under a key wz does not apply hides them from the \
                     operator"
                );
            }
        }
        for key in HONOURED_VALUES {
            assert!(
                DEEPENABLE_UPSTREAM_KEYS.contains(key),
                "{key} is declared a value but is not denominator-shifting"
            );
        }
        // Every declared section is a member of the population: one that is
        // not would claim leaves below a key no zenohd lets a file deepen.
        for key in HONOURED_SECTIONS {
            assert!(
                DEEPENABLE_UPSTREAM_KEYS.contains(key),
                "{key} is declared a section but is not denominator-shifting"
            );
        }

        // The breakdown, not the total: a floor on the sum would be met by one
        // bucket growing while another emptied, and an empty bucket is a rule
        // that stopped being exercised.
        println!(
            "denominator-shifting keys: {} total — {} mode-table {mode:?}, \
             {} named-subtree {subtree:?}, {} section {section:?}, {} value \
             {value:?}, {} opaque {opaque:?}",
            DEEPENABLE_UPSTREAM_KEYS.len(),
            mode.len(),
            subtree.len(),
            section.len(),
            value.len(),
            opaque.len()
        );
        assert!(!mode.is_empty(), "the mode-table bucket emptied");
        assert!(!subtree.is_empty(), "the named-subtree bucket emptied");
        assert!(!section.is_empty(), "the section bucket emptied");
        assert!(!value.is_empty(), "the value bucket emptied");
        // R3075 -- the opaque bucket is the keys wz does NOT honour whose table upstream
        // accepts, and it was `scouting/gossip/{autoconnect,autoconnect_strategy,target}`
        // alone until the zenoh-c session read them. It is EMPTY when wz honours every key
        // upstream lets a file deepen, which is a state this population is allowed to reach
        // and not a rule that stopped being exercised, so the floor is derived: the bucket
        // is exactly the unhonoured members, and it empties only by a key being honoured.
        let unhonoured = DEEPENABLE_UPSTREAM_KEYS
            .iter()
            .filter(|key| !honours_config_key(key))
            .count();
        assert_eq!(
            opaque.len(),
            unhonoured,
            "the opaque bucket is not the set of unhonoured members"
        );
    }

    /// The census denominator is the surface of a document that fills NOTHING.
    ///
    /// R2147 (open-debt item 217) — `wz_reads_a_stock_zenohd_config`'s census
    /// leg takes its denominator from a running zenohd handed `census_config`,
    /// and that fixture's doc comment says why it fills nothing: measured, the
    /// same census run against the OPERATOR fixture reported `metadata/name`
    /// where the canonical surface has `metadata`, because that fixture fills
    /// the subtree in. Until this test the reason lived only in that prose.
    ///
    /// The checkable form of it is here, in the constants, because that is
    /// where a violation has to surface. Filling a deepenable key in the fixture
    /// swaps `metadata` for `metadata/name` in the resolved surface, so the
    /// census leg's exact set comparison against
    /// [`UNHONOURED_UPSTREAM_CONFIG_KEYS`] REDS — and the only way to make it
    /// green again is to put the deeper leaf into a surface constant, which is
    /// what this test refuses. The fixture is guarded through the constants it
    /// would have to move, which is why this needs no zenohd and runs in every
    /// lane that compiles the crate; the census leg itself is `#[ignore]`d and
    /// only hosted Layer Z reaches it.
    #[test]
    fn the_census_denominator_is_the_surface_of_a_document_that_fills_nothing() {
        let below_a_deepenable_key = |path: &str| {
            DEEPENABLE_UPSTREAM_KEYS
                .iter()
                .any(|key| strictly_below(path, key))
        };

        let mut checked = 0usize;
        for key in upstream_surface() {
            assert!(
                !below_a_deepenable_key(key),
                "{key} sits BELOW a deepenable key, so the surface it belongs to \
                 was resolved from a document that FILLED that subtree. The \
                 denominator would then be the fixture's surface rather than \
                 upstream's, and the honoured fraction would silently start \
                 counting something else."
            );
            checked += 1;
        }
        assert_eq!(
            checked, UPSTREAM_SURFACE_SIZE,
            "the sweep did not reach the whole surface"
        );

        // The other direction: the fields of a honoured subtree are claimed for
        // the `ignored` report and must NOT be in the surface, or one census
        // leaf would be counted as several and the denominator would inflate
        // without any fixture changing at all.
        assert!(!HONOURED_SUBTREE_LEAVES.is_empty());
        for leaf in HONOURED_SUBTREE_LEAVES {
            assert!(
                !upstream_surface().any(|surface_key| surface_key == *leaf),
                "{leaf} is a subtree FIELD and also a surface key — a real \
                 zenohd resolves one leaf there, so the surface must carry the \
                 subtree and not its contents"
            );
            let owner = leaf.rsplit_once('/').expect("a field has a parent").0;
            assert!(
                HONOURED_CONFIG_KEYS.contains(&owner),
                "{leaf} names fields under {owner}, which wz does not honour"
            );
            assert!(
                DEEPENABLE_UPSTREAM_KEYS.contains(&owner),
                "{leaf} names fields under {owner}, which a real zenohd does not \
                 accept a deeper shape at — measured by `deepenable_audit.py`"
            );
        }
        println!(
            "census denominator: {} surface key(s), none below any of the {} \
             denominator-shifting keys; {} honoured subtree field(s) held OUT of \
             the surface",
            checked,
            DEEPENABLE_UPSTREAM_KEYS.len(),
            HONOURED_SUBTREE_LEAVES.len()
        );
    }

    /// What the reader ACTUALLY does with a leaf below each of those keys.
    ///
    /// R2147 (open-debt items 215 and 217) — the test above is set arithmetic
    /// over four constants, and set arithmetic can agree with itself while the
    /// reader does something else. This drives every member of the same derived
    /// population through `from_json5` and asserts which partition the deeper
    /// leaf lands in, which is the thing an operator sees.
    ///
    /// No per-key value knowledge is needed, and that is deliberate — a table of
    /// values would be a copy of the reader's own type expectations:
    ///
    /// * the mode-table probe names `router` while the document says
    ///   `mode: "peer"`, so `for_this_mode` returns "no instruction for this
    ///   node" WITHOUT ever inspecting the value;
    /// * the subtree probe uses an integer, which
    ///   `a_partial_connect_retry_block_fills_the_rest_from_zenoh_defaults`
    ///   measured reads as a float too, so one literal covers both field types;
    /// * the opaque probe's value is never read by anything.
    #[test]
    fn every_denominator_shifting_key_puts_its_deeper_leaves_in_the_right_partition() {
        let (mut mode_n, mut subtree_n, mut section_n, mut value_n, mut opaque_n) =
            (0usize, 0, 0, 0, 0);

        for key in DEEPENABLE_UPSTREAM_KEYS {
            let fields: Vec<&&str> = HONOURED_SUBTREE_LEAVES
                .iter()
                .filter(|leaf| strictly_below(leaf, key))
                .collect();

            if HONOURED_VALUES.contains(key) {
                // §5.23 `adminspace-core` — a VALUE carried whole: any leaf a
                // document writes below it is served back, so the probe that an
                // opaque key must REPORT is one this key must NOT report, and it
                // names the key it sits under. The same probe as the opaque arm,
                // with the opposite verdict — which is the whole difference.
                let probe = format!("{key}/zzz_probe_leaf");
                let doc = nested(&probe, "1");
                let ingest = ZenohNodeConfig::from_json5(&doc)
                    .unwrap_or_else(|e| panic!("{probe}: refused: {e:?}\n{doc}"));
                assert!(
                    !ingest.ignored.contains(&probe) && ingest.named.contains(key),
                    "{key}: `{probe}` is part of a value wz carries and serves, so \
                     reporting it ignored would be false\n{:?}",
                    ingest.ignored
                );
                value_n += 1;
            } else if HONOURED_SECTIONS.contains(key) {
                // R2788 — a SECTION: a leaf its owner's reader honours is
                // named and not reported, and a leaf of a member nothing in wz
                // reads is reported. Both probes put an OBJECT at member depth,
                // because a section's members must be objects — a real zenohd
                // refuses a scalar there ("must be object"), and so does wz.
                let honoured = format!("{key}/storage_manager/storages/s/key_expr");
                let doc = nested(&honoured, r#""s/**""#);
                let ingest = ZenohNodeConfig::from_json5(&doc)
                    .unwrap_or_else(|e| panic!("{honoured}: refused: {e:?}\n{doc}"));
                assert!(
                    !ingest.ignored.contains(&honoured) && ingest.named.contains(key),
                    "{key}: `{honoured}` is a leaf the section's owner reads\n{:?}",
                    ingest.ignored
                );
                let stray = format!("{key}/zzz_probe_member/leaf");
                let doc = nested(&stray, "1");
                let ingest = ZenohNodeConfig::from_json5(&doc)
                    .unwrap_or_else(|e| panic!("{stray}: refused: {e:?}\n{doc}"));
                assert!(
                    ingest.ignored.contains(&stray),
                    "{key}: `{stray}` belongs to a member nothing in wz reads and \
                     was swallowed silently\n{:?}",
                    ingest.ignored
                );
                section_n += 1;
            } else if MODE_DEPENDENT_CONFIG_KEYS.contains(key) {
                let doc = nested(key, "{ router: 1 }");
                let ingest = ZenohNodeConfig::from_json5(&doc)
                    .unwrap_or_else(|e| panic!("{key}: a mode table was refused: {e:?}\n{doc}"));
                let leaf = format!("{key}/router");
                assert!(
                    !ingest.ignored.contains(&leaf),
                    "{key}: `{leaf}` was reported as a key wz does not honour, \
                     but it is a row of a mode table wz just resolved\n{:?}",
                    ingest.ignored
                );
                assert!(
                    ingest.stated_for_other_modes.contains(key),
                    "{key}: a table naming only `router` says nothing to a peer, \
                     so the operator has to be told it was stated for another \
                     mode\n{:?}",
                    ingest.stated_for_other_modes
                );
                mode_n += 1;
            } else if !fields.is_empty() {
                for field in &fields {
                    let doc = nested(field, "1");
                    let ingest = ZenohNodeConfig::from_json5(&doc).unwrap_or_else(|e| {
                        panic!("{field}: a honoured subtree field was refused: {e:?}\n{doc}")
                    });
                    assert!(
                        !ingest.ignored.iter().any(|p| p == **field),
                        "{key}: `{field}` was reported unhonoured while wz \
                         applied the block it belongs to\n{:?}",
                        ingest.ignored
                    );
                    assert!(
                        ingest.named.contains(key),
                        "{key}: a stated field must name the subtree once\n{:?}",
                        ingest.named
                    );
                }
                // And a field the list does NOT name is still reported: the
                // acceptance boundary lets it through (a real zenohd starts on
                // it) and wz's answer to that is to REPORT it, which is the one
                // thing upstream does not do for the operator.
                let stray = format!("{key}/zzz_probe_leaf");
                let doc = nested(&stray, "1");
                let ingest = ZenohNodeConfig::from_json5(&doc)
                    .unwrap_or_else(|e| panic!("{stray}: refused: {e:?}\n{doc}"));
                assert!(
                    ingest.ignored.contains(&stray),
                    "{key}: `{stray}` is not one of the block's fields and was \
                     swallowed silently\n{:?}",
                    ingest.ignored
                );
                subtree_n += 1;
            } else {
                let stray = format!("{key}/zzz_probe_leaf");
                let doc = nested(&stray, "1");
                let ingest = ZenohNodeConfig::from_json5(&doc)
                    .unwrap_or_else(|e| panic!("{stray}: refused: {e:?}\n{doc}"));
                assert!(
                    ingest.ignored.contains(&stray),
                    "{key}: an opaque subtree's contents must be REPORTED, or an \
                     operator believes a block took effect that wz never read\n{:?}",
                    ingest.ignored
                );
                assert!(
                    !ingest.named.contains(key),
                    "{key}: wz does not honour this key, so nothing under it may \
                     name it\n{:?}",
                    ingest.named
                );
                opaque_n += 1;
            }
        }

        println!(
            "deeper-leaf partitions driven: {mode_n} mode-table, {subtree_n} \
             named-subtree, {section_n} section, {value_n} value, {opaque_n} opaque"
        );
        assert_eq!(
            mode_n + subtree_n + section_n + value_n + opaque_n,
            DEEPENABLE_UPSTREAM_KEYS.len(),
            "a member of the population was driven through no probe at all"
        );
        // Per-bucket floors. A total floor would let the opaque bucket carry a
        // shrinking mode bucket, and the mode arm is the one R2141 grew.
        assert!(mode_n > 0 && subtree_n > 0 && section_n > 0 && value_n > 0);
        // R3075 -- the opaque floor is derived and not a constant: it is the unhonoured members
        // of the population, which is zero once wz honours every key upstream lets a file
        // deepen (see the partition test above for the same reading).
        assert_eq!(
            opaque_n,
            DEEPENABLE_UPSTREAM_KEYS
                .iter()
                .filter(|key| !honours_config_key(key))
                .count(),
            "the opaque probe did not run for exactly the unhonoured members"
        );
    }

    /// R2797 — the invariant `config_key_disposition`'s
    /// honoured-first order silently depends on. If a key were in both, the
    /// answer would be whichever arm ran first, and the door would report a
    /// preference as a fact.
    #[test]
    fn a_key_is_never_both_honoured_and_declared_unhonoured() {
        let unhonoured: std::collections::BTreeSet<&str> =
            UNHONOURED_UPSTREAM_CONFIG_KEYS.iter().copied().collect();
        assert!(!unhonoured.is_empty(), "an empty list agrees with anything");

        let mut checked = 0usize;
        for (list, name) in [
            (HONOURED_CONFIG_KEYS, "HONOURED_CONFIG_KEYS"),
            (HONOURED_SUBTREE_LEAVES, "HONOURED_SUBTREE_LEAVES"),
            (WZ_EXTENSION_HONOURED_KEYS, "WZ_EXTENSION_HONOURED_KEYS"),
        ] {
            assert!(!list.is_empty(), "{name} is empty and proves nothing");
            for key in list {
                assert!(
                    !unhonoured.contains(key),
                    "{key} is in {name} AND in UNHONOURED_UPSTREAM_CONFIG_KEYS; \
                     honouring a key is a MOVE between the two lists, not an addition"
                );
                // A capability's key is honoured by a build that has the capability, and said to be
                // out of the build by one that has not.
                let honoured_here = if config_key_in_build(key) {
                    ConfigKeyDisposition::Honoured
                } else {
                    ConfigKeyDisposition::NotInBuild
                };
                assert_eq!(
                    config_key_disposition(key),
                    honoured_here,
                    "{key} is in {name} and the disposition disagrees"
                );
                checked += 1;
            }
        }
        for key in UNHONOURED_UPSTREAM_CONFIG_KEYS {
            assert_eq!(
                config_key_disposition(key),
                ConfigKeyDisposition::DeclaredUnhonoured,
                "{key} is declared unhonoured and the disposition disagrees"
            );
            checked += 1;
        }
        assert!(checked > 100, "only {checked} keys carried the comparison");
    }

    /// The capability table names honoured keys, each once and each under the feature its reader
    /// is compiled under, and what this build honours is the full list less the keys of the
    /// capabilities it was made without.
    #[test]
    fn the_build_honours_the_full_list_less_its_missing_capabilities() {
        assert!(
            !CAPABILITY_HONOURED_KEYS.is_empty(),
            "an empty table proves nothing"
        );
        for (key, _, _) in CAPABILITY_HONOURED_KEYS {
            assert!(
                HONOURED_CONFIG_KEYS.contains(key),
                "{key} is a capability's key and not a honoured one"
            );
            assert_eq!(
                CAPABILITY_HONOURED_KEYS
                    .iter()
                    .filter(|(listed, _, _)| listed == key)
                    .count(),
                1,
                "{key} is listed twice"
            );
        }
        for (key, feature, built) in [
            (
                "low_pass_filter",
                "access-quota",
                cfg!(feature = "access-quota"),
            ),
            (
                "downsampling",
                "access-downsampling",
                cfg!(feature = "access-downsampling"),
            ),
            (
                "access_control/enabled",
                "access-acl",
                cfg!(feature = "access-acl"),
            ),
            (
                "access_control/rules",
                "access-acl",
                cfg!(feature = "access-acl"),
            ),
            (
                "qos/network",
                "access-qos-overwrite",
                cfg!(feature = "access-qos-overwrite"),
            ),
            (
                "transport/link/tls/root_ca_certificate",
                "transport-link-tls or transport-link-quic",
                cfg!(any(
                    feature = "transport-link-tls",
                    feature = "transport-link-quic"
                )),
            ),
            (
                "transport/link/tls/so_rcvbuf",
                "transport-link-tls",
                cfg!(feature = "transport-link-tls"),
            ),
            (
                "gateway/south",
                "routing-router-hat",
                cfg!(feature = "routing-router-hat"),
            ),
            (
                "aggregation/subscribers",
                "keyexpr-includes",
                cfg!(feature = "keyexpr-includes"),
            ),
            (
                "aggregation/publishers",
                "keyexpr-includes",
                cfg!(feature = "keyexpr-includes"),
            ),
            (
                "stats/filters",
                "transport-stats",
                cfg!(feature = "transport-stats"),
            ),
        ] {
            assert_eq!(config_key_capability(key), Some((feature, built)), "{key}");
            assert_eq!(config_key_in_build(key), built, "{key}");
        }
        // A key no capability holds is in every build.
        assert_eq!(config_key_capability("mode"), None);
        assert!(config_key_in_build("mode"));

        let in_build: Vec<&str> = honoured_config_keys_in_build().collect();
        let missing: Vec<&str> = CAPABILITY_HONOURED_KEYS
            .iter()
            .filter(|(_, _, built)| !built)
            .map(|(key, _, _)| *key)
            .collect();
        assert_eq!(in_build.len() + missing.len(), HONOURED_CONFIG_KEYS.len());
        for key in HONOURED_CONFIG_KEYS {
            assert_eq!(
                in_build.contains(key),
                !missing.contains(key),
                "{key}: in the build's list exactly when its capability is built"
            );
        }
    }

    /// Upstream's defaults of the capability keys, as a real zenohd's resolved configuration
    /// renders them, read in every build: a build with the capability names each key, and one
    /// without it applies nothing and reports the key ignored rather than refusing the document.
    #[test]
    fn the_defaults_of_the_capability_keys_read_in_every_build() {
        let ingest = ZenohNodeConfig::from_json5(
            r#"{ low_pass_filter: [], downsampling: [], qos: { network: [] },
                 access_control: { enabled: false, default_permission: "deny",
                                   rules: [], subjects: [], policies: [] },
                 transport: { link: { tls: { enable_mtls: false, verify_name_on_connect: true,
                                             close_link_on_expiration: false } } },
                 gateway: { south: "auto" },
                 aggregation: { subscribers: [], publishers: [] },
                 stats: { filters: [] } }"#,
        )
        .expect("upstream's defaults state no instruction");
        // Every capability key whose default is a value; the others default to their absence.
        let stated = [
            "aggregation/subscribers",
            "aggregation/publishers",
            "stats/filters",
            "low_pass_filter",
            "downsampling",
            "qos/network",
            "access_control/enabled",
            "access_control/default_permission",
            "access_control/rules",
            "access_control/subjects",
            "access_control/policies",
            "transport/link/tls/enable_mtls",
            "transport/link/tls/verify_name_on_connect",
            "transport/link/tls/close_link_on_expiration",
            "gateway/south",
        ];
        for key in stated {
            let built = config_key_in_build(key);
            assert!(
                config_key_capability(key).is_some(),
                "{key} is a capability's key"
            );
            assert_eq!(ingest.named.contains(&key), built, "{key} named");
            assert_eq!(
                ingest.ignored.iter().any(|leaf| leaf == key),
                !built,
                "{key} ignored"
            );
        }
    }

    /// A build without a capability refuses, by the key's name, any value of the key but
    /// upstream's default, and a build with it reads the same value.
    #[test]
    fn an_instruction_to_a_missing_capability_is_refused_by_the_key() {
        for (key, doc) in [
            (
                "low_pass_filter",
                r#"{ low_pass_filter: [ { messages: ["put"], key_exprs: ["a/**"], size_limit: 4 } ] }"#,
            ),
            (
                "downsampling",
                r#"{ downsampling: [ { messages: ["put"],
                     rules: [ { key_expr: "a/**", freq: 1.0 } ] } ] }"#,
            ),
            (
                "access_control/enabled",
                r#"{ access_control: { enabled: true } }"#,
            ),
            (
                "access_control/default_permission",
                r#"{ access_control: { default_permission: "allow" } }"#,
            ),
            (
                "qos/network",
                r#"{ qos: { network: [ { messages: ["put"], overwrite: { express: true } } ] } }"#,
            ),
            (
                "transport/link/tls/root_ca_certificate",
                r#"{ transport: { link: { tls: { root_ca_certificate: "/etc/ca.pem" } } } }"#,
            ),
            (
                "transport/link/tls/verify_name_on_connect",
                r#"{ transport: { link: { tls: { verify_name_on_connect: false } } } }"#,
            ),
            (
                "transport/link/tls/so_rcvbuf",
                r#"{ transport: { link: { tls: { so_rcvbuf: 4096 } } } }"#,
            ),
            (
                "transport/link/unixpipe/file_access_mask",
                r#"{ transport: { link: { unixpipe: { file_access_mask: 432 } } } }"#,
            ),
            (
                "transport/link/rx/buffer_size",
                r#"{ transport: { link: { rx: { buffer_size: 262140 } } } }"#,
            ),
            (
                "plugins_loading/enabled",
                r#"{ plugins_loading: { enabled: true } }"#,
            ),
            (
                "gateway/south",
                r#"{ gateway: { south: [{ filters: [{ modes: ["peer"] }] }] } }"#,
            ),
            (
                "aggregation/subscribers",
                r#"{ aggregation: { subscribers: ["a/**"] } }"#,
            ),
            (
                "aggregation/publishers",
                r#"{ aggregation: { publishers: ["a/**"] } }"#,
            ),
            (
                "stats/filters",
                r#"{ stats: { filters: [{ key: "a/**" }] } }"#,
            ),
        ] {
            let read = ZenohNodeConfig::from_json5(doc);
            match config_key_capability(key) {
                Some((capability, false)) => assert_eq!(
                    read.err(),
                    Some(ConfigIngestError::NotInBuild {
                        path: CAPABILITY_HONOURED_KEYS
                            .iter()
                            .map(|(listed, _, _)| *listed)
                            .find(|listed| listed == &key)
                            .expect("a capability's key"),
                        capability,
                    }),
                    "{key}"
                ),
                Some((_, true)) => {
                    let ingest = read.unwrap_or_else(|e| panic!("{key}: {e}"));
                    assert!(ingest.named.contains(&key), "{key}");
                }
                None => panic!("{key} is a capability's key"),
            }
        }
    }

    /// `plugins_loading/enabled` is read where a plugin host is built, absent when the file is
    /// silent (the library's `false`, not the `true` zenohd sets over its file), and written
    /// back by the emitter. A build without the host reads the library's `false` as stating
    /// nothing and refuses `true` by the key.
    #[test]
    fn plugins_loading_is_read_where_a_plugin_host_is_built() {
        let read = |doc: &str| ZenohNodeConfig::from_json5(doc);
        let on = r#"{ plugins_loading: { enabled: true } }"#;
        let off = r#"{ plugins_loading: { enabled: false } }"#;
        assert_eq!(
            read("{}").expect("silence").config.plugins_loading_enabled,
            None
        );
        match config_key_capability("plugins_loading/enabled") {
            Some((_, true)) => {
                let stated = read(on).expect("a bool");
                assert_eq!(stated.config.plugins_loading_enabled, Some(true));
                let off = read(off).expect("a bool");
                assert_eq!(off.config.plugins_loading_enabled, Some(false));
                assert!(off.named.contains(&"plugins_loading/enabled"));
                let again = read(stated.config.to_json5().as_str()).expect("it round-trips");
                assert_eq!(again.config, stated.config);
                assert!(again.ignored.is_empty(), "{:?}", again.ignored);
            }
            Some((_, false)) => {
                assert!(matches!(
                    read(on),
                    Err(ConfigIngestError::NotInBuild {
                        path: "plugins_loading/enabled",
                        ..
                    })
                ));
                let off = read(off).expect("the library's default states nothing");
                assert_eq!(off.config.plugins_loading_enabled, None);
                assert!(off
                    .ignored
                    .iter()
                    .any(|leaf| leaf == "plugins_loading/enabled"));
            }
            None => panic!("plugins_loading/enabled is a capability's key"),
        }
    }

    /// `transport/link/rx/buffer_size` reads into the session's `LinkRxConf` in a build that
    /// pools per link, upstream's default when the file is silent, and the emitter writes it
    /// back where the reader finds it. A build whose links read into the node's table reads
    /// upstream's default as stating nothing and refuses any other value by the key.
    #[test]
    fn the_rx_buffer_size_reaches_the_sessions_link_rx() {
        use wz_session_core::session_init_params::RX_BUFFER_SIZE;
        let read = |doc: &str| ZenohNodeConfig::from_json5(doc);
        let stated = r#"{ transport: { link: { rx: { buffer_size: 262140 } } } }"#;
        let silent = read("{}").expect("silence");
        assert_eq!(silent.config.link_rx.buffer_size, RX_BUFFER_SIZE);
        let default = read(r#"{ transport: { link: { rx: { buffer_size: 65535 } } } }"#)
            .expect("upstream's default states nothing a build cannot carry");
        if cfg!(feature = "runtime-zero-copy") {
            assert!(matches!(
                read(stated),
                Err(ConfigIngestError::NotInBuild {
                    path: "transport/link/rx/buffer_size",
                    ..
                })
            ));
            assert!(!default.named.contains(&"transport/link/rx/buffer_size"));
            return;
        }
        assert!(default.named.contains(&"transport/link/rx/buffer_size"));
        let ingest = read(stated).expect("a usize");
        assert_eq!(ingest.config.link_rx.buffer_size, 262_140);
        assert!(ingest.named.contains(&"transport/link/rx/buffer_size"));
        let again = read(ingest.config.to_json5().as_str()).expect("it round-trips");
        assert_eq!(again.config, ingest.config);
        assert!(again.ignored.is_empty(), "{:?}", again.ignored);
        assert!(matches!(
            read(r#"{ transport: { link: { rx: { buffer_size: "big" } } } }"#),
            Err(ConfigIngestError::WrongType {
                path: "transport/link/rx/buffer_size",
                ..
            })
        ));
    }

    /// The unixpipe FIFO mode is a `u32` upstream: read as the number it is, absent when the
    /// file is silent, and refused by the key's name past `u32` or as anything but a number.
    #[cfg(all(feature = "transport-link-unixpipe", unix))]
    #[test]
    fn the_unixpipe_file_mask_is_read_as_a_u32() {
        let read = |doc: &str| ZenohNodeConfig::from_json5(doc);
        assert_eq!(
            read(r#"{ transport: { link: { unixpipe: { file_access_mask: 432 } } } }"#)
                .expect("a u32")
                .config
                .unixpipe_file_access_mask,
            Some(432)
        );
        assert_eq!(
            read("{}")
                .expect("silence")
                .config
                .unixpipe_file_access_mask,
            None
        );
        assert_eq!(
            read(r#"{ transport: { link: { unixpipe: { file_access_mask: 4294967296 } } } }"#)
                .err(),
            Some(ConfigIngestError::OutOfRange {
                path: "transport/link/unixpipe/file_access_mask",
                value: String::from("4294967296"),
            })
        );
        assert!(matches!(
            read(r#"{ transport: { link: { unixpipe: { file_access_mask: "0o660" } } } }"#),
            Err(ConfigIngestError::WrongType {
                path: "transport/link/unixpipe/file_access_mask",
                ..
            })
        ));
        // The emitter writes the mode back where the reader finds it.
        let stated = ZenohNodeConfig {
            unixpipe_file_access_mask: Some(432),
            ..ZenohNodeConfig::default()
        };
        let again = read(stated.to_json5().as_str()).expect("it round-trips");
        assert_eq!(again.config, stated);
        assert!(again.ignored.is_empty(), "{:?}", again.ignored);
    }

    /// R2797 — why the C door cannot be an ENUMERATION.
    ///
    /// The consumer walked `wz_capi_c_config_honoured` to the end and could not
    /// classify a `plugins` leaf, because the honoured set is INFINITE: a
    /// storage's name is the operator's to choose, so every name yields another
    /// honoured path. No finite list holds it, and a list that looks complete
    /// is worse than one that says it is not — this is the witness that keeps
    /// the enumeration from being re-read as the whole answer.
    #[test]
    fn the_honoured_enumeration_cannot_be_the_whole_answer() {
        let enumerated: std::collections::BTreeSet<&str> =
            HONOURED_CONFIG_KEYS.iter().copied().collect();
        for storage in ["demo", "another", "a-third-name-nobody-listed"] {
            let path = format!("plugins/storage_manager/storages/{storage}/key_expr");
            assert_eq!(
                config_key_disposition(&path),
                ConfigKeyDisposition::Honoured,
                "{path} is honoured"
            );
            assert!(
                !enumerated.contains(path.as_str()),
                "{path} is honoured AND enumerated, which would make this witness vacuous"
            );
        }
    }

    /// R2797 — the six leaves `ignored` reports for the document in
    /// `the_plugins_section_is_read_whole_and_reported_leaf_by_leaf` are not
    /// one kind of thing, and the report cannot say so.
    ///
    /// Five are decisions this build made and wrote down; the sixth is a
    /// misspelling. An operator shown the same word for both has to guess which
    /// of their keys is a mistake, which is exactly the loss a consumer
    /// reported from the other side of the door.
    #[test]
    fn an_ignored_leaf_is_either_declared_or_a_typo_and_the_report_merges_them() {
        for declared in [
            // Another plugin entirely; wz runs one, so the answer does not
            // depend on the leaf.
            "plugins/rest/http_port",
            // Upstream's `PluginConfig`, and the plugin loader's fields.
            "plugins/storage_manager/__required__",
            "plugins/storage_manager/backend_search_dirs",
            "plugins/storage_manager/__path__",
            // Upstream's `VolumeConfig::required`.
            "plugins/storage_manager/volumes/v/__required__",
            // Upstream's `ReplicaConfig`; wz's replication is its own track.
            "plugins/storage_manager/storages/s/replication",
            "plugins/storage_manager/storages/s/replication/interval",
        ] {
            assert_eq!(
                config_key_disposition(declared),
                ConfigKeyDisposition::DeclaredUnhonoured,
                "{declared} is a decision this build wrote down"
            );
        }
        for typo in [
            // Upstream reads a storage BY NAME and drops the rest, so this is
            // not surface anywhere -- nobody has a statement about it.
            "plugins/storage_manager/storages/s/typo_field",
            "plugins/storage_manager/storagez",
            "plugins/storage_manager/storages/s/key_expr/deeper",
            "plugins/storage_manager/storages/s/garbage_collection/lifespam",
        ] {
            assert_eq!(
                config_key_disposition(typo),
                ConfigKeyDisposition::Unknown,
                "{typo} is a misspelling, and claiming it was deliberately \
                 ignored would be a confident wrong answer"
            );
        }
        // And the honoured half of the same document is unmoved by the
        // widening -- the bool this replaced still answers what it answered.
        for honoured in [
            "plugins",
            "plugins/storage_manager/volumes/v/backend",
            "plugins/storage_manager/storages/s/volume/dir",
            "plugins/storage_manager/storages/s/garbage_collection/lifespan",
        ] {
            assert!(honours_config_key(honoured), "{honoured} is honoured");
            assert_eq!(
                config_key_disposition(honoured),
                ConfigKeyDisposition::Honoured
            );
        }
    }
}

/// The `zext` member of a document: resolved into the node's snapshot of the policies, never judged
/// as a key of zenoh's, and refused whole, by name, when any of it is refused.
#[cfg(test)]
mod wz_member_tests {
    use super::*;
    use crate::policy::{SessionPolicy, SubscriberOverload, POLICIES};
    use crate::policy_document::{
        resolve, Layer, Origin, Profile, Resolved, Statement, MAX_REPORTED,
    };
    use wz_session_core::policy_binding::PolicyValue;

    /// A value of `subscriber-overload` other than the build default that the build's domain
    /// allows, by its id; the build default itself where the build allows one value.
    fn a_chosen_overload() -> &'static str {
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

    #[test]
    fn a_document_with_no_wz_member_resolves_to_the_build_defaults() {
        let unchanged = Resolved::unchanged(SessionPolicy::defaults());
        assert_eq!(ZenohNodeConfig::default().policies, unchanged);
        for document in [
            "{}",
            r#"{ mode: "peer" }"#,
            "{ zext: null }",
            "{ zext: {} }",
        ] {
            let read = ZenohNodeConfig::from_json5(document)
                .unwrap_or_else(|error| panic!("{document}: {error}"));
            assert_eq!(read.config.policies, unchanged, "{document}");
            assert!(
                read.config
                    .policies
                    .provenance
                    .iter()
                    .all(|(_, origin)| origin == Origin::BuildDefault),
                "{document}"
            );
            assert!(read.ignored.is_empty(), "{document}: {:?}", read.ignored);
        }
    }

    /// The member's statement reaches the node's snapshot with the document as its origin, and
    /// no leaf of the member is judged against zenoh's keys, named or reported ignored.
    #[test]
    fn the_wz_member_is_resolved_into_the_node_snapshot() {
        let value = a_chosen_overload();
        let document = format!(
            r#"{{ mode: "peer", zext: {{ policies: {{ "subscriber-overload": "{value}" }} }} }}"#
        );
        let read = ZenohNodeConfig::from_json5(&document).expect("the member resolves");
        let policies = read.config.policies;
        assert_eq!(policies.policy.subscriber_overload().id(), value);
        assert_eq!(
            policies.provenance.origin("subscriber-overload"),
            Some(Origin::Document)
        );
        assert_eq!(
            policies.provenance.origin("key-set"),
            Some(Origin::BuildDefault)
        );
        assert!(read.ignored.is_empty(), "{:?}", read.ignored);
        assert!(
            read.named.iter().all(|key| !key.starts_with(EXT_MEMBER)),
            "{:?}",
            read.named
        );
        // The daemon's reading reads the member the same way.
        let daemon = ZenohNodeConfig::from_json5_read_as(&document, ConfigReading::Daemon)
            .expect("the member resolves");
        assert_eq!(daemon.config.policies, policies);
    }

    /// The window a blocking message is held to is the node's snapshots' and not the build's:
    /// with `tx-no-progress-deadline` on and `TX_NO_PROGRESS_WINDOW_US` stated in the member, a
    /// total wait the file states shorter than the stated window is refused at the total wait's
    /// key, and one as long is read. A build whose domains leave either out refuses the member.
    #[test]
    fn a_total_wait_shorter_than_the_window_the_member_states_is_refused() {
        let at = |total_us: u64| {
            ZenohNodeConfig::from_json5(&format!(
                r#"{{ transport: {{ link: {{ tx: {{ queue: {{ congestion_control: {{ block: {{ wait_before_close: {total_us} }} }} }} }} }} }}, zext: {{ policies: {{ "tx-no-progress-deadline": "on" }}, limits: {{ TX_NO_PROGRESS_WINDOW_US: 2000 }} }} }}"#
            ))
        };
        let read = match at(2_000) {
            Err(ConfigIngestError::PoliciesRefused { .. }) => return,
            other => other.expect("a total wait as long as the stated window"),
        };
        assert_eq!(read.config.tx_queue.wait_before_close_us, 2_000);
        assert_eq!(
            at(1_999).map(|_| ()),
            Err(ConfigIngestError::OutOfRange {
                path: "transport/link/tx/queue/congestion_control/block/wait_before_close",
                value: String::from("1999"),
            })
        );
    }

    /// One refusal refuses the document, and the error names every refusal found: a member of
    /// `zext` this build does not read, a value the policy lacks, and a limit the build lacks.
    #[test]
    fn a_refused_wz_member_fails_the_ingest_naming_each_refusal() {
        let error = ZenohNodeConfig::from_json5(
            r#"{ mode: "peer", zext: { colour: "blue", limits: { NO_SUCH_LIMIT: 1 }, policies: { "key-set": "ajar" } } }"#,
        )
        .unwrap_err();
        let ConfigIngestError::PoliciesRefused {
            refusals,
            unreported,
        } = &error
        else {
            panic!("not the member's refusal: {error:?}");
        };
        assert_eq!(refusals.len(), 3, "{refusals:?}");
        assert_eq!(*unreported, 0);
        let text = error.to_string();
        assert!(text.starts_with("the `zext` member is refused: "), "{text}");
        for named in ["`zext/colour`", "`NO_SUCH_LIMIT`", "`key-set` = `ajar`"] {
            assert!(text.contains(named), "{named} is not named: {text}");
        }
    }

    /// Past the refusals the error holds, the rest are counted, and the count is said.
    #[test]
    fn refusals_past_those_held_are_counted() {
        let policies: String = (0..MAX_REPORTED + 2)
            .map(|n| format!(r#""unknown-{n}": "on", "#))
            .collect();
        let error =
            ZenohNodeConfig::from_json5(&format!("{{ zext: {{ policies: {{ {policies} }} }} }}"))
                .unwrap_err();
        let ConfigIngestError::PoliciesRefused {
            refusals,
            unreported,
        } = &error
        else {
            panic!("not the member's refusal: {error:?}");
        };
        assert_eq!(refusals.len(), MAX_REPORTED);
        assert_eq!(*unreported, 2);
        assert!(error.to_string().ends_with("; and 2 more"), "{error}");
    }

    /// A top-level key spelled with the member's path is no `zext` member: it stays in the
    /// document, which is judged as zenoh judges it, and zenoh has no such key.
    #[test]
    fn a_flat_key_spelled_as_a_wz_path_is_a_key_zenoh_does_not_have() {
        assert_eq!(
            ZenohNodeConfig::from_json5(r#"{ "zext/policies/key-set": "open" }"#),
            Err(ConfigIngestError::UnknownKey {
                path: String::from("zext/policies/key-set")
            })
        );
    }

    /// The member is resolved after the boundary: a key zenoh does not have beside a member that
    /// would be refused is reported as that key.
    #[test]
    fn a_key_zenoh_does_not_have_is_reported_before_the_member() {
        assert_eq!(
            ZenohNodeConfig::from_json5(r#"{ colour: "blue", zext: { colour: "blue" } }"#),
            Err(ConfigIngestError::UnknownKey {
                path: String::from("colour")
            })
        );
    }

    /// The member's `version` and `transport` are read: the version this build reads and the
    /// system's sockets open, and another version, a transport of the program's, which a node is
    /// never handed, and a transport the document has no value for fail the ingest, each named.
    /// Turned red by an ingest that drops either member, or opens on the system's sockets a
    /// document that asks for the program's transport.
    #[test]
    fn the_version_and_the_transport_of_the_member_are_read() {
        let read = ZenohNodeConfig::from_json5(
            r#"{ mode: "peer", zext: { version: 1, transport: "system" } }"#,
        )
        .unwrap_or_else(|error| panic!("{error}"));
        assert!(read.ignored.is_empty(), "{:?}", read.ignored);
        for (document, named) in [
            (r#"{ zext: { version: 2 } }"#, "`zext/version` = 2"),
            (
                r#"{ zext: { transport: "application" } }"#,
                "`zext/transport` = `application`",
            ),
            (
                r#"{ zext: { transport: "carrier-pigeon" } }"#,
                "`zext/transport` = `carrier-pigeon`",
            ),
        ] {
            let error = ZenohNodeConfig::from_json5(document).unwrap_err();
            assert!(
                matches!(error, ConfigIngestError::PoliciesRefused { .. }),
                "{document}: {error:?}"
            );
            let text = error.to_string();
            assert!(text.contains(named), "{text}");
        }
    }

    /// A document that states the member under its retired name fails the ingest whatever that
    /// member holds, `null` too, and the refusal names the member that is read; no path below the
    /// retired name is one the open reads. Turned red by a `take_ext_member` that leaves the
    /// retired name to the boundary, which would report it as a key zenoh does not have.
    #[test]
    fn the_retired_member_fails_the_ingest_naming_the_member_read() {
        for document in [
            r#"{ mode: "peer", wz: { policies: { "key-set": "open" } } }"#,
            "{ wz: {} }",
            "{ wz: null }",
            r#"{ zext: { policies: { "key-set": "open" } }, wz: {} }"#,
        ] {
            let error = ZenohNodeConfig::from_json5(document).unwrap_err();
            assert!(
                matches!(error, ConfigIngestError::PoliciesRefused { .. }),
                "{document}: {error:?}"
            );
            let text = error.to_string();
            assert!(text.starts_with("the `zext` member is refused: "), "{text}");
            assert!(text.contains("states the member `wz`"), "{text}");
            assert!(text.contains("belong in the member `zext`"), "{text}");
        }
        for path in ["wz", "wz/profile", "wz/policies", "wz/limits", "wz/key-ids"] {
            assert!(!ext_member_path_is_read(path), "{path}");
        }
    }

    /// Whether the build's domain allows every value the `standard` profile states; an image
    /// whose domain leaves one out refuses the profile.
    fn the_standard_profile_is_allowed() -> bool {
        Profile::find("standard").is_some_and(|profile| {
            profile.statements.iter().all(|statement| {
                POLICIES
                    .iter()
                    .find(|entry| entry.id() == statement.policy)
                    .is_some_and(|entry| entry.domain().contains(statement.value))
            })
        })
    }

    /// The paths of the member the open reads are keys wz honours; every other path below it is
    /// one the open refuses, and no key the admin config write takes.
    #[test]
    fn the_paths_of_the_member_the_open_reads_are_honoured_and_no_others() {
        for path in [
            "zext",
            "zext/version",
            "zext/transport",
            "zext/profile",
            "zext/policies",
            "zext/policies/key-set",
            "zext/policies/subscriber-overload",
            "zext/limits",
            "zext/limits/MAX_SUBSCRIPTIONS",
        ] {
            assert!(ext_member_path_is_read(path), "{path}");
            assert_eq!(
                config_key_disposition(path),
                ConfigKeyDisposition::Honoured,
                "{path}"
            );
            assert!(!honours_config_key(path), "{path} is no admin write");
            assert!(!wz_accepts(path), "{path} is no admin write");
        }
        for path in [
            "zext/colour",
            "zext/limits/max",
            "zext/limits/NO_SUCH_LIMIT",
            "zext/limits/MAX_TASKS",
            "zext/limits/PICO_TX_QUEUE_SIZE/4",
            "zext/limitsx",
            "zext/policies/no-such-policy",
            "zext/policies/key-set/open",
            "zext/profile/standard",
            "zext/version/1",
            "zext/transport/system",
            "zext/",
            "wzx",
            "wzx/profile",
        ] {
            assert!(!ext_member_path_is_read(path), "{path}");
            assert_eq!(
                config_key_disposition(path),
                ConfigKeyDisposition::Unknown,
                "{path}"
            );
        }
        // A limit a stage after the build may decide, of a session or of a runtime, is read where
        // its machines read it from the snapshot, and refused by name where they read the build.
        let limits = SESSION_LIMITS
            .iter()
            .map(|entry| (entry.id(), entry.read_from_snapshot()))
            .chain(
                RUNTIME_LIMITS
                    .iter()
                    .map(|entry| (entry.id(), entry.read_from_snapshot())),
            );
        for (limit, read) in limits {
            let path = format!("zext/limits/{limit}");
            assert_eq!(ext_member_path_is_read(&path), read, "{path}");
            assert_eq!(
                config_key_disposition(&path),
                if read {
                    ConfigKeyDisposition::Honoured
                } else {
                    ConfigKeyDisposition::Unknown
                },
                "{path}"
            );
        }
    }

    /// `zext/key-ids` and its two lists are read by a build with the capability and out of the
    /// build of one without it; a path below them is no key at all.
    #[test]
    fn the_key_ids_paths_are_read_by_a_build_with_the_capability_alone() {
        let with = cfg!(feature = "shared-key-ids");
        for path in [
            "zext/key-ids",
            "zext/key-ids/dictionary",
            "zext/key-ids/links",
        ] {
            assert_eq!(ext_member_path_is_read(path), with, "{path}");
            assert_eq!(
                config_key_disposition(path),
                if with {
                    ConfigKeyDisposition::Honoured
                } else {
                    ConfigKeyDisposition::NotInBuild
                },
                "{path}"
            );
            assert!(!honours_config_key(path), "{path} is no admin write");
        }
        for path in [
            "zext/key-ids/colour",
            "zext/key-ids/dictionary/0",
            "zext/key-idsx",
        ] {
            assert!(!ext_member_path_is_read(path), "{path}");
            assert_eq!(
                config_key_disposition(path),
                ConfigKeyDisposition::Unknown,
                "{path}"
            );
        }
    }

    /// `zext/owned-address` is a path of the member the open reads, its address is read into the
    /// node with its policies and written back by the export, and a text that is no IPv4 address
    /// of a node fails the ingest by name.
    #[test]
    fn the_owned_address_of_the_member_is_read_exported_and_refused_by_name() {
        assert!(ext_member_path_is_read("zext/owned-address"));
        assert_eq!(
            config_key_disposition("zext/owned-address"),
            ConfigKeyDisposition::Honoured
        );
        assert!(!honours_config_key("zext/owned-address"), "no admin write");
        assert!(!ext_member_path_is_read("zext/owned-address/0"));
        let read = ZenohNodeConfig::from_json5(
            r#"{ mode: "peer", zext: { "owned-address": "127.0.0.1" } }"#,
        )
        .expect("the member reads");
        assert_eq!(read.config.owned_address, Some([127, 0, 0, 1]));
        assert_eq!(
            read.config.policies,
            build_policies(),
            "the address states no policy"
        );
        let export = read.config.to_json5();
        let again = ZenohNodeConfig::from_json5(&export).expect("the export reads back");
        assert_eq!(again.config.owned_address, Some([127, 0, 0, 1]), "{export}");
        assert_eq!(
            ZenohNodeConfig::from_json5(r#"{ mode: "peer" }"#)
                .expect("reads")
                .config
                .owned_address,
            None,
            "a document with no member states no address"
        );
        let error =
            ZenohNodeConfig::from_json5(r#"{ zext: { "owned-address": "127.0.0" } }"#).unwrap_err();
        assert!(
            matches!(error, ConfigIngestError::PoliciesRefused { .. }),
            "{error:?}"
        );
        assert!(
            error
                .to_string()
                .contains("`zext/owned-address` = `127.0.0`"),
            "{error}"
        );
    }

    /// The document's key ids are read into the node with its policies, and the export reads
    /// back to the same key ids.
    #[cfg(feature = "shared-key-ids")]
    #[test]
    fn the_key_ids_of_the_member_are_read_and_exported_again() {
        use wz_session_core::policy::KeyWireForm;
        use wz_session_core::shared_key_ids::{KeyIds, KeyIdsAtOpen};

        let read = ZenohNodeConfig::from_json5(
            r#"{ mode: "peer", zext: { "key-ids": {
                dictionary: [ { id: 41, key: "lab/rig/alpha" }, { id: 40, key: "lab/rig" } ],
                links: [ { locator: "tcp/192.0.2.7:7447", form: "literal" } ] } } }"#,
        )
        .expect("the member reads");
        let expected = KeyIdsAtOpen {
            ids: Some(std::sync::Arc::new(
                KeyIds::new([(40, "lab/rig"), (41, "lab/rig/alpha")]).expect("valid"),
            )),
            links: vec![("tcp/192.0.2.7:7447".to_owned(), KeyWireForm::Literal)],
        };
        assert_eq!(read.config.key_ids, expected);
        assert_eq!(
            read.config.policies,
            build_policies(),
            "key ids state no policy"
        );
        let export = read.config.to_json5();
        let again = ZenohNodeConfig::from_json5(&export).expect("the export reads back");
        assert_eq!(again.config.key_ids, expected, "{export}");
        assert_eq!(
            ZenohNodeConfig::from_json5(r#"{ mode: "peer" }"#)
                .expect("reads")
                .config
                .key_ids,
            KeyIdsAtOpen::default(),
            "a document with no member holds no key ids"
        );
    }

    /// A refused part of `zext/key-ids` fails the ingest as a refused policy does, named in the
    /// same error.
    #[cfg(feature = "shared-key-ids")]
    #[test]
    fn a_refused_key_ids_member_fails_the_ingest_by_name() {
        let error = ZenohNodeConfig::from_json5(
            r#"{ zext: { "key-ids": { dictionary: [ { id: 0, key: "lab/rig" } ],
                                    links: [ { locator: "tcp/192.0.2.7:7447", form: "loud" } ] },
                       policies: { "key-set": "ajar" } } }"#,
        )
        .unwrap_err();
        let ConfigIngestError::PoliciesRefused { refusals, .. } = &error else {
            panic!("not the member's refusal: {error:?}");
        };
        assert_eq!(refusals.len(), 3, "{refusals:?}");
        let text = error.to_string();
        for named in [
            "id 0 in entry 0 of `zext/key-ids/dictionary`",
            "the key-wire form `loud` for `tcp/192.0.2.7:7447`",
            "`key-set` = `ajar`",
        ] {
            assert!(text.contains(named), "{named} is not named: {text}");
        }
    }

    /// A build without the capability refuses the member by name and opens nothing on it.
    #[cfg(not(feature = "shared-key-ids"))]
    #[test]
    fn a_key_ids_member_is_refused_by_a_build_without_the_capability() {
        let error = ZenohNodeConfig::from_json5(
            r#"{ zext: { "key-ids": { dictionary: [ { id: 40, key: "lab/rig" } ] } } }"#,
        )
        .unwrap_err();
        assert!(
            matches!(error, ConfigIngestError::PoliciesRefused { .. }),
            "{error:?}"
        );
        assert!(
            error
                .to_string()
                .contains("a build without the `shared-key-ids` capability"),
            "{error}"
        );
    }

    /// A node whose document states nothing of wz's is emitted without the member.
    #[test]
    fn the_export_of_a_node_that_states_nothing_has_no_member() {
        for document in ["{}", "{ zext: {} }", "{ zext: null }"] {
            let read = ZenohNodeConfig::from_json5(document).expect("it reads");
            let export = read.config.to_json5();
            let tree = wz_session_core::json5::parse(&export).expect("the emitter writes JSON5");
            assert_eq!(tree.get(EXT_MEMBER), None, "{document}: {export}");
        }
    }

    /// The export names the profile as a profile and writes only what the document stated over
    /// it, and the export read back is the same snapshot with the same origin of every value.
    #[test]
    fn the_export_reads_back_to_an_equal_snapshot_and_provenance() {
        let value = a_chosen_overload();
        let allowed = the_standard_profile_is_allowed();
        let profile = if allowed {
            r#"profile: "standard", "#
        } else {
            ""
        };
        let document = format!(
            r#"{{ mode: "peer", zext: {{ {profile}policies: {{ "subscriber-overload": "{value}" }} }} }}"#
        );
        let read = ZenohNodeConfig::from_json5(&document)
            .expect("the member resolves")
            .config;
        let export = read.to_json5();
        let back = ZenohNodeConfig::from_json5(&export)
            .unwrap_or_else(|error| panic!("{error}: {export}"))
            .config;
        assert_eq!(back.policies, read.policies, "{export}");

        let tree = wz_session_core::json5::parse(&export).expect("the emitter writes JSON5");
        assert_eq!(
            tree.get("zext/policies/subscriber-overload"),
            Some(&Json5Value::String(String::from(value))),
            "{export}"
        );
        if allowed {
            assert_eq!(
                tree.get("zext/profile"),
                Some(&Json5Value::String(String::from("standard"))),
                "{export}"
            );
            // The profile's values are not flattened into the document's statements.
            assert_eq!(tree.get("zext/policies/key-set"), None, "{export}");
            assert_eq!(
                back.policies.provenance.origin("key-set"),
                Some(Origin::Profile("standard"))
            );
        } else {
            assert_eq!(tree.get("zext/profile"), None, "{export}");
        }
    }

    /// A document has no layer for the open's overrides: a value one of them set is written as
    /// the document's own statement, so the value comes back and its origin is the document's.
    #[test]
    fn a_value_the_opens_overrides_set_is_exported_as_the_documents() {
        let value = a_chosen_overload();
        let stated = [Statement::new("subscriber-overload", value)];
        let node = ZenohNodeConfig {
            policies: resolve(
                SessionPolicy::defaults(),
                &[Layer {
                    origin: Origin::Api,
                    statements: crate::policy_document::Stated::Read(&stated),
                }],
            )
            .expect("a value the build allows"),
            ..ZenohNodeConfig::default()
        };
        let export = node.to_json5();
        let back = ZenohNodeConfig::from_json5(&export)
            .unwrap_or_else(|error| panic!("{error}: {export}"))
            .config;
        assert_eq!(back.policies.policy, node.policies.policy, "{export}");
        assert_eq!(
            back.policies.provenance.origin("subscriber-overload"),
            Some(Origin::Document)
        );
        assert_eq!(
            back.policies.provenance.origin("key-set"),
            Some(Origin::BuildDefault)
        );
    }

    /// The node reads each member of the corpus every door is held to as the reader of a
    /// document does for a node, which holds the limits of a runtime too: the limits it selects,
    /// from the document, with the build default for every other, or the refusals it meets, each
    /// named in the error.
    #[test]
    fn the_node_reads_each_limits_member_of_the_corpus_as_a_node_does() {
        use wz_session_core::limit_corpus::{cases, Expected};

        for case in cases() {
            let document = format!(r#"{{ mode: "peer", zext: {} }}"#, case.ext_member());
            let read = ZenohNodeConfig::from_json5(&document);
            match (&case.node, read) {
                (Expected::Selected(selected), Ok(read)) => {
                    let limits = read.config.policies.limits;
                    if let Err(why) = case.node.check_session(&limits.session) {
                        panic!("{}: {why}", case.name);
                    }
                    if let Err(why) = case.node.check_runtime(&limits.runtime) {
                        panic!("{}: {why}", case.name);
                    }
                    for (limit, _) in selected {
                        assert_eq!(
                            limits.provenance.origin(limit),
                            Some(Origin::Document),
                            "{}: {limit}",
                            case.name
                        );
                    }
                    assert!(read.ignored.is_empty(), "{}: {:?}", case.name, read.ignored);
                }
                (
                    Expected::Refused(_),
                    Err(ConfigIngestError::PoliciesRefused {
                        refusals,
                        unreported,
                    }),
                ) => {
                    assert_eq!(refusals, case.node.refusal_texts(), "{}", case.name);
                    assert_eq!(unreported, 0, "{}", case.name);
                }
                (expected, read) => {
                    panic!("{}: {read:?}, and the case expects {expected:?}", case.name)
                }
            }
        }
    }

    /// The limits a document states are exported under `zext/limits` and read back to the same
    /// snapshots and provenance; a document that states none exports no `zext/limits`.
    #[test]
    fn the_export_writes_the_limits_the_document_states() {
        use wz_session_core::limit_corpus::cases;

        for case in cases().into_iter().filter(|case| case.node.is_selected()) {
            let document = format!(r#"{{ mode: "peer", zext: {} }}"#, case.ext_member());
            let read = ZenohNodeConfig::from_json5(&document)
                .unwrap_or_else(|error| panic!("{}: {error}", case.name))
                .config;
            let export = read.to_json5();
            let back = ZenohNodeConfig::from_json5(&export)
                .unwrap_or_else(|error| panic!("{}: {error}: {export}", case.name))
                .config;
            assert_eq!(back.policies, read.policies, "{}: {export}", case.name);
            let tree = wz_session_core::json5::parse(&export).expect("the emitter writes JSON5");
            for (limit, value) in case.node.selected() {
                let path = format!("zext/limits/{limit}");
                let written = match value {
                    LimitValue::Unbounded => Json5Value::String(String::from(UNBOUNDED)),
                    LimitValue::Integer(_) => Json5Value::Number(value.to_string()),
                };
                assert_eq!(tree.get(&path), Some(&written), "{}: {export}", case.name);
            }
            if case.node.selected().is_empty() {
                assert_eq!(tree.get("zext/limits"), None, "{}: {export}", case.name);
            }
        }
    }
}
