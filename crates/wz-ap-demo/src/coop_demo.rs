// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The single-session run (`--connect` / `--listen`) on the zenoh API over the cooperative engine,
//! which `--coop-engine` asks in place of the tokio one (`runner::run_demo`) in a build with
//! `engine-coop`.
//!
//! It opens one session from the arguments, declares on it what they ask (a subscriber, a queryable,
//! the application machine's subscribers, zenoh-ext's advanced subscriber and publisher with the
//! `advanced` feature), publishes and queries through it, and runs until the
//! shutdown signal or, for a run that does not reconnect, until the session has lost the node it
//! reached. A run that reconnects keeps its session open across the loss: the engine dials its
//! endpoints again, as upstream's client does when its session closes
//! (`zenoh/src/net/runtime/orchestrator.rs` @ `fn closed_session`), and a client that looked its
//! node up looks again ([`Lookup`]).
//!
//! What the arguments ask that this run does not carry is refused by its flag before the session
//! opens ([`CoopRun::refused`]); each refusal is a debt of docs/design/tokio-engine-exit.md, T9.

use std::any::Any;
use std::io;
use std::sync::Arc;
use std::time::{Duration, Instant};

use wz::ext::declaration_watch::{DeclarationEvent, DeclarationKind, DeclarationWatch};
use wz::runtime_tokio::declaration_aggregation::DeclarationAggregation;
#[cfg(feature = "zenoh-config")]
use wz::runtime_tokio::region_partition::SouthPartition;
use wz::zenoh_family::zenoh;
use zenoh::internal::runtime::ZRuntime;
use zenoh::session::ZenohId;
use zenoh::{Config, Session, Wait};

use crate::advanced_lines::{self, SubscriberAsked};
#[cfg(feature = "advanced")]
use crate::args::AdvancedPublishSpec;
#[cfg(feature = "group")]
use crate::args::GroupJoinSpec;
use crate::args::{
    DeclareEmitSpec, LivelinessGetSpec, NodeTimestamping, PublisherSpec, PushOperation,
    QueryEmitSpec, QueryRoleSpec, QueryableReply, QueryableSpec, RemoteLogSpec, ReplyConsumerSpec,
    Role, ScoutSocketArgs, SessionAdminSpec, TransportTuning,
};

/// The Puts or Deletes a one-shot publisher sends, as the tokio run's burst does.
const BURST_COUNT: usize = 5;
/// The wait between two of them.
const BURST_INTERVAL: Duration = Duration::from_millis(200);
/// How long a publisher or a query waits for the session to reach a node.
const REACH_TIMEOUT: Duration = Duration::from_secs(5);
/// How often the run looks at the nodes its session reaches.
const WATCH_PERIOD: Duration = Duration::from_millis(100);

/// The run-modes other than the single-session one, the mesh (`crate::coop_mesh`) and the storage
/// host (`crate::coop_storage_host`). Each runs on the tokio engine and would take `--coop-engine`
/// and ignore it.
const OTHER_RUN_MODES: [&str; 2] = ["--router", "--router-hat"];

/// Whether the arguments ask the single-session run on the cooperative engine; a run-mode that
/// does not carry it, named beside the flag, is refused by name.
pub(crate) fn coop_engine_flag(args: &[String]) -> Result<bool, String> {
    if !args.iter().any(|a| a == "--coop-engine") {
        return Ok(false);
    }
    match OTHER_RUN_MODES
        .iter()
        .find(|mode| args.iter().any(|a| a == *mode))
    {
        Some(mode) => Err(format!(
            "--coop-engine runs the single-session run (--listen / --connect), the mesh (--peer, \
             --client-node) and the storage host (--storage-host); {mode} runs on the tokio \
             engine and does not take it"
        )),
        None => Ok(true),
    }
}

/// What the single-session run was asked, as `main` read it from the arguments.
pub(crate) struct CoopRun {
    pub(crate) role: Role,
    pub(crate) key: Option<String>,
    pub(crate) publisher: Option<PublisherSpec>,
    pub(crate) query_role: QueryRoleSpec,
    pub(crate) declare: DeclareEmitSpec,
    pub(crate) remote_log: RemoteLogSpec,
    pub(crate) reply_log: ReplyConsumerSpec,
    pub(crate) zid: Vec<u8>,
    pub(crate) tuning: TransportTuning,
    pub(crate) timestamping: NodeTimestamping,
    pub(crate) connect: ConnectPhase,
    /// The socket a client that answers Scouts (`--scout-listen`) answers on; `None` for one
    /// that answers none.
    pub(crate) scout_listen: Option<ScoutSocketArgs>,
    /// The node a client looks up (`--scout`); `None` for a run that states its endpoints.
    pub(crate) lookup: Option<Lookup>,
    pub(crate) admin: Option<SessionAdminSpec>,
}

/// A client's lookup (`--scout`): its session states no endpoint and scouts for its node, as
/// upstream's client does when it states none (`zenoh/src/net/runtime/orchestrator.rs` @
/// `if listen || peers.is_empty() {`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Lookup {
    /// The group, the interface and the hop limit its Scouts leave by (`--scout-addr`,
    /// `--scout-iface`, `--scout-ttl`).
    pub(crate) socket: ScoutSocketArgs,
    /// How long the open looks before it fails (`--scout-timeout-ms`), `scouting/timeout`.
    pub(crate) timeout_ms: u64,
    /// Whether the session looks again once it lost its node (`--reconnect`): wz's
    /// `lookup-after-loss` policy, where upstream's client does not.
    pub(crate) again: bool,
}

impl CoopRun {
    /// The flags of the arguments this run does not carry, in the order the run reads them. Each is
    /// either a door of the tokio session the zenoh API has no counterpart of, or one the
    /// cooperative engine does not run yet.
    pub(crate) fn refused(&self) -> Vec<&'static str> {
        let mut refused = self
            .publisher
            .as_ref()
            .map(publisher_refused)
            .unwrap_or_default();
        if !tuning_is_carried(&self.tuning) {
            refused.push(TUNING_NOT_CARRIED);
        }
        refused
    }
}

/// The flags of `publisher` the run does not carry: the id of a declaration and a batch of puts,
/// doors of the tokio session that the zenoh API has no counterpart of.
fn publisher_refused(publisher: &PublisherSpec) -> Vec<&'static str> {
    let mut refused = Vec::new();
    if publisher.declare_id.is_some() {
        refused.push("--declare-id");
    }
    if publisher.batch {
        refused.push("--batch");
    }
    refused
}

/// The tuning the configuration does not carry to the cooperative engine ([`tuning_is_carried`]).
pub(crate) const TUNING_NOT_CARRIED: &str =
    "--link-config, --stats-filters, and wz's policies and runtime limits";

/// Whether `tuning` differs from the build's only in what the configuration carries to the
/// cooperative engine ([`tuning_members`]). What it does not carry is the socket keys of a link
/// kind (`--link-config`), the statistics filters and wz's own policies and runtime limits, with
/// what they derive.
pub(crate) fn tuning_is_carried(tuning: &TransportTuning) -> bool {
    let build = TransportTuning::default();
    let mut rest = tuning.clone();
    rest.batch_size = build.batch_size;
    rest.lease_ms = build.lease_ms;
    rest.sn_resolution = build.sn_resolution;
    rest.open_timeout = build.open_timeout;
    rest.link_rx.buffer_size = build.link_rx.buffer_size;
    rest.link_rx.max_message_size = build.link_rx.max_message_size;
    let queue = &mut rest.tx_queue;
    queue.sizes = build.tx_queue.sizes;
    queue.wait_before_drop_us = build.tx_queue.wait_before_drop_us;
    queue.max_wait_before_drop_fragments_us = build.tx_queue.max_wait_before_drop_fragments_us;
    queue.wait_before_close_us = build.tx_queue.wait_before_close_us;
    queue.batching = build.tx_queue.batching;
    queue.batching_time_limit_us = build.tx_queue.batching_time_limit_us;
    queue.allocation = build.tx_queue.allocation;
    rest == build
}

/// Upstream's `transport/link/tx/queue/size` leaves, each at the `Priority` wire byte whose queue it
/// sizes. The reader's table (`zenoh_config::TX_QUEUE_SIZE_KEYS`) is built only with the demo's
/// `zenoh-config`, so the run names the leaves itself; the configuration refuses a leaf it does not
/// know, and a test holds the order to the reader's where both are built.
const QUEUE_SIZE_KEYS: [&str; 8] = [
    "transport/link/tx/queue/size/control",
    "transport/link/tx/queue/size/real_time",
    "transport/link/tx/queue/size/interactive_high",
    "transport/link/tx/queue/size/interactive_low",
    "transport/link/tx/queue/size/data_high",
    "transport/link/tx/queue/size/data",
    "transport/link/tx/queue/size/data_low",
    "transport/link/tx/queue/size/background",
];

/// The members of the configuration that state `tuning` where it is not the build's, under the
/// keys the `--config` expansion reads each flag from (`args::expand_stock_zenoh_config`): the
/// lease, the batch size, the sequence numbers' width, the open's bound, what a link reads and
/// the queues it sends from.
pub(crate) fn tuning_members(tuning: &TransportTuning) -> Vec<(&'static str, String)> {
    let build = TransportTuning::default();
    let mut members = Vec::new();
    let mut state = |differs: bool, key: &'static str, value: String| {
        if differs {
            members.push((key, value));
        }
    };
    state(
        tuning.lease_ms != build.lease_ms,
        "transport/link/tx/lease",
        tuning.lease_ms.to_string(),
    );
    state(
        tuning.batch_size != build.batch_size,
        "transport/link/tx/batch_size",
        tuning.batch_size.to_string(),
    );
    state(
        tuning.sn_resolution != build.sn_resolution,
        "transport/link/tx/sequence_number_resolution",
        json_text(tuning.sn_resolution.zenoh_name()),
    );
    state(
        tuning.open_timeout != build.open_timeout,
        "transport/unicast/open_timeout",
        tuning.open_timeout.as_millis().to_string(),
    );
    let (rx, build_rx) = (&tuning.link_rx, &build.link_rx);
    state(
        rx.max_message_size != build_rx.max_message_size,
        "transport/link/rx/max_message_size",
        rx.max_message_size.to_string(),
    );
    state(
        rx.buffer_size != build_rx.buffer_size,
        "transport/link/rx/buffer_size",
        rx.buffer_size.to_string(),
    );
    let (queue, build_queue) = (&tuning.tx_queue, &build.tx_queue);
    for (byte, key) in QUEUE_SIZE_KEYS.into_iter().enumerate() {
        state(
            queue.sizes[byte] != build_queue.sizes[byte],
            key,
            queue.sizes[byte].to_string(),
        );
    }
    state(
        queue.wait_before_drop_us != build_queue.wait_before_drop_us,
        "transport/link/tx/queue/congestion_control/drop/wait_before_drop",
        queue.wait_before_drop_us.to_string(),
    );
    state(
        queue.max_wait_before_drop_fragments_us != build_queue.max_wait_before_drop_fragments_us,
        "transport/link/tx/queue/congestion_control/drop/max_wait_before_drop_fragments",
        queue.max_wait_before_drop_fragments_us.to_string(),
    );
    state(
        queue.wait_before_close_us != build_queue.wait_before_close_us,
        "transport/link/tx/queue/congestion_control/block/wait_before_close",
        queue.wait_before_close_us.to_string(),
    );
    state(
        queue.batching != build_queue.batching,
        "transport/link/tx/queue/batching/enabled",
        queue.batching.to_string(),
    );
    // The document's bound is in milliseconds; one the flag gave in microseconds is rounded up,
    // as the expansion rounds it, so the bound is never shortened.
    state(
        queue.batching_time_limit_us != build_queue.batching_time_limit_us,
        "transport/link/tx/queue/batching/time_limit",
        queue.batching_time_limit_us.div_ceil(1_000).to_string(),
    );
    state(
        queue.allocation != build_queue.allocation,
        "transport/link/tx/queue/allocation/mode",
        json_text(queue.allocation.zenoh_name()),
    );
    members
}

/// The dial phase the arguments state: the schedule a refused dial is retried on
/// (`--connect-retry`, `connect/retry`) and the budget of the whole phase
/// (`--connect-timeout`, `connect/timeout_ms`). Unstated, each keeps upstream's for the role.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct ConnectPhase {
    pub(crate) retry: Option<wz::runtime_tokio::retry_period::RetryPolicy>,
    pub(crate) timeout: Option<wz::runtime_tokio::startup_phase::PhaseBudget>,
}

/// The value of a `retry` key that states the schedule `retry`.
pub(crate) fn retry_json(retry: wz::runtime_tokio::retry_period::RetryPolicy) -> String {
    format!(
        "{{ period_init_ms: {}, period_max_ms: {}, period_increase_factor: {:?} }}",
        retry.period_init_ms, retry.period_max_ms, retry.period_increase_factor
    )
}

impl ConnectPhase {
    pub(crate) fn members(&self) -> Vec<(&'static str, String)> {
        let mut members = Vec::new();
        if let Some(retry) = self.retry {
            members.push(("connect/retry", retry_json(retry)));
        }
        if let Some(timeout) = self.timeout {
            members.push(("connect/timeout_ms", timeout.as_ms().to_string()));
        }
        members
    }
}

/// The endpoints a session of the run opens with: the one it listens on, or those it dials.
#[derive(Debug, Clone, Copy)]
enum Endpoints<'a> {
    Listen(&'a str),
    Connect(&'a [String]),
}

/// What a dialling run asks of its session beside its endpoints: the routing namespace, and the
/// transport modes and the compression its handshake offers. A listening run states none of
/// them, so its configuration keeps upstream's, which answers what the dialler offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DialTransport<'a> {
    namespace: Option<&'a str>,
    qos: bool,
    lowlatency: bool,
    compression: bool,
}

impl<'a> DialTransport<'a> {
    /// What `role` asks, `None` for a listening one.
    fn of(role: &'a Role) -> Option<Self> {
        match role {
            Role::Acceptor { .. } => None,
            Role::Initiator {
                namespace,
                qos,
                lowlatency,
                compression,
                ..
            } => Some(DialTransport {
                namespace: namespace.as_deref(),
                qos: *qos,
                lowlatency: *lowlatency,
                compression: *compression,
            }),
        }
    }

    /// The members of the configuration that state it. QoS is stated either way: upstream's
    /// default offers it, where the tokio run offers it on `--qos` alone, and the flag is to mean
    /// one thing on both engines. The two modes asked together never reach here: the arguments
    /// are refused first (`runner::exclusive_modes`).
    fn members(&self) -> Vec<(&'static str, String)> {
        let mut members = Vec::new();
        if let Some(namespace) = self.namespace {
            members.push(("namespace", json_text(namespace)));
        }
        members.extend(mode_members(self.qos, self.lowlatency, self.compression));
        members
    }
}

/// The members that state the transport modes and the compression a handshake offers.
pub(crate) fn mode_members(
    qos: bool,
    lowlatency: bool,
    compression: bool,
) -> [(&'static str, String); 3] {
    [
        ("transport/unicast/qos/enabled", qos.to_string()),
        ("transport/unicast/lowlatency", lowlatency.to_string()),
        (
            "transport/unicast/compression/enabled",
            compression.to_string(),
        ),
    ]
}

/// The certificate material the arguments name, as upstream's one `transport/link/tls` block
/// holds it for every link that speaks TLS, the `quic/` link among them
/// (`io/zenoh-link-commons/src/quic/utils.rs` @ `let c = config.transport().link().tls();`). It is
/// the inverse of the `--config` expansion, which hands each key to the flag of each link kind
/// (`args::expand_stock_zenoh_config`). A dialler verifies the host of the endpoint it dials, as
/// upstream's `verify_name_on_connect` defaults to, where the tokio run verifies the name
/// `localhost`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct LinkMaterial<'a> {
    root_ca_certificate: Option<&'a str>,
    listen_certificate: Option<&'a str>,
    listen_private_key: Option<&'a str>,
    connect_certificate: Option<&'a str>,
    connect_private_key: Option<&'a str>,
}

impl<'a> LinkMaterial<'a> {
    /// What `role` names. A TLS flag and its QUIC twin that name two files are refused: the one
    /// block holds one of each, so one of them would be dropped.
    fn of(role: &'a Role) -> io::Result<Self> {
        match role {
            Role::Acceptor {
                tls_cert,
                tls_key,
                quic_cert,
                quic_key,
                ..
            } => Ok(LinkMaterial {
                listen_certificate: one_of(
                    ("--tls-cert", tls_cert.as_deref()),
                    ("--quic-cert", quic_cert.as_deref()),
                )?,
                listen_private_key: one_of(
                    ("--tls-key", tls_key.as_deref()),
                    ("--quic-key", quic_key.as_deref()),
                )?,
                ..LinkMaterial::default()
            }),
            Role::Initiator {
                tls_ca,
                tls_connect,
                quic_ca,
                ..
            } => {
                #[cfg(feature = "tls")]
                let connect_private_key = tls_connect.key.as_deref();
                #[cfg(not(feature = "tls"))]
                let connect_private_key = None;
                Ok(LinkMaterial {
                    root_ca_certificate: one_of(
                        ("--tls-ca", tls_ca.as_deref()),
                        ("--quic-ca", quic_ca.as_deref()),
                    )?,
                    connect_certificate: tls_connect.cert.as_deref(),
                    connect_private_key,
                    ..LinkMaterial::default()
                })
            }
        }
    }

    /// The members of the configuration that state it; none for material the arguments did not
    /// name, which keeps upstream's.
    fn members(&self) -> Vec<(&'static str, String)> {
        [
            (
                "transport/link/tls/root_ca_certificate",
                self.root_ca_certificate,
            ),
            (
                "transport/link/tls/listen_certificate",
                self.listen_certificate,
            ),
            (
                "transport/link/tls/listen_private_key",
                self.listen_private_key,
            ),
            (
                "transport/link/tls/connect_certificate",
                self.connect_certificate,
            ),
            (
                "transport/link/tls/connect_private_key",
                self.connect_private_key,
            ),
        ]
        .into_iter()
        .filter_map(|(key, path)| path.map(|path| (key, json_text(path))))
        .collect()
    }
}

/// The certificate material the arguments of a mesh node name, as the members of the one block
/// ([`LinkMaterial`]): a node listens and dials, so it holds both halves, and `--tls-mtls` asks the
/// clients of its listeners for a certificate, verified against `--tls-ca` (upstream's
/// `enable_mtls` with `root_ca_certificate`). Refused where a flag and its QUIC twin name two files,
/// and for `--tls-mtls` with no root to verify against.
pub(crate) fn mesh_material(args: &[String]) -> io::Result<Vec<(&'static str, String)>> {
    let named = |flag: &str| crate::args::parse_pair(args, flag);
    let (tls_ca, quic_ca) = (named("--tls-ca"), named("--quic-ca"));
    let (tls_cert, quic_cert) = (named("--tls-cert"), named("--quic-cert"));
    let (tls_key, quic_key) = (named("--tls-key"), named("--quic-key"));
    let (cert, key) = (named("--tls-connect-cert"), named("--tls-connect-key"));
    let material = LinkMaterial {
        root_ca_certificate: one_of(
            ("--tls-ca", tls_ca.as_deref()),
            ("--quic-ca", quic_ca.as_deref()),
        )?,
        listen_certificate: one_of(
            ("--tls-cert", tls_cert.as_deref()),
            ("--quic-cert", quic_cert.as_deref()),
        )?,
        listen_private_key: one_of(
            ("--tls-key", tls_key.as_deref()),
            ("--quic-key", quic_key.as_deref()),
        )?,
        connect_certificate: cert.as_deref(),
        connect_private_key: key.as_deref(),
    };
    let mut members = material.members();
    if args.iter().any(|arg| arg == "--tls-mtls") {
        if material.root_ca_certificate.is_none() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "--tls-mtls requires --tls-ca, the root a client's certificate is verified against",
            ));
        }
        members.push(("transport/link/tls/enable_mtls", "true".to_owned()));
    }
    Ok(members)
}

/// The file a TLS flag and its QUIC twin name together: either one, or both naming the same file.
fn one_of<'a>(
    tls: (&'static str, Option<&'a str>),
    quic: (&'static str, Option<&'a str>),
) -> io::Result<Option<&'a str>> {
    match (tls.1, quic.1) {
        (Some(a), Some(b)) if a != b => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "{} and {} name two files; the cooperative run's configuration holds one \
                 (transport/link/tls)",
                tls.0, quic.0
            ),
        )),
        (Some(a), _) => Ok(Some(a)),
        (None, b) => Ok(b),
    }
}

/// `endpoint` as the locator the configuration names: the demo's scheme-less `HOST:PORT` is a
/// tcp endpoint, as its tokio run reads it; any other is kept.
pub(crate) fn locator_of(endpoint: &str) -> String {
    if endpoint.contains('/') {
        endpoint.to_owned()
    } else {
        format!("tcp/{endpoint}")
    }
}

/// `text` as a JSON5 string.
pub(crate) fn json_text(text: &str) -> String {
    let mut quoted = String::with_capacity(text.len() + 2);
    quoted.push('"');
    for c in text.chars() {
        match c {
            '"' => quoted.push_str("\\\""),
            '\\' => quoted.push_str("\\\\"),
            c if u32::from(c) < 0x20 => quoted.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => quoted.push(c),
        }
    }
    quoted.push('"');
    quoted
}

pub(crate) fn json_list(texts: &[&str]) -> String {
    let items: Vec<String> = texts.iter().map(|text| json_text(text)).collect();
    format!("[{}]", items.join(", "))
}

/// What a run's role asks of its session beside its endpoints: what a dialler asks of its
/// transport, the certificate material named, whether the session offers shared memory, the
/// socket it answers Scouts on and the node it looks up, how a dialler keeps its south apart, and
/// the aggregates its entities are declared under.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct RoleAsks<'a> {
    dial: Option<DialTransport<'a>>,
    material: LinkMaterial<'a>,
    shared_memory: bool,
    answers: Option<&'a ScoutSocketArgs>,
    lookup: Option<&'a Lookup>,
    /// The partition `--gateway-south` stated. A build without `zenoh-config` has no reader of
    /// it and refuses the flag.
    #[cfg(feature = "zenoh-config")]
    south: Option<&'a SouthPartition>,
    aggregation: Option<&'a DeclarationAggregation>,
}

impl<'a> RoleAsks<'a> {
    /// What `role` asks, answering Scouts on `answers` and looking its node up as `lookup`
    /// says; refused where its certificate material is ([`LinkMaterial::of`]).
    fn of(
        role: &'a Role,
        answers: Option<&'a ScoutSocketArgs>,
        lookup: Option<&'a Lookup>,
    ) -> io::Result<Self> {
        let (Role::Acceptor { shm, .. } | Role::Initiator { shm, .. }) = role;
        Ok(RoleAsks {
            dial: DialTransport::of(role),
            material: LinkMaterial::of(role)?,
            shared_memory: *shm,
            answers,
            lookup,
            #[cfg(feature = "zenoh-config")]
            south: south_of(role),
            aggregation: None,
        })
    }

    /// The members of the configuration that state it. Shared memory is stated either way, for
    /// a listener as for a dialler: upstream's default offers and answers it, where the tokio run
    /// does so on `--shm` alone, and the flag is to mean one thing on both engines.
    fn members(&self) -> Vec<(&'static str, String)> {
        let mut members = self.dial.map(|dial| dial.members()).unwrap_or_default();
        members.extend(self.material.members());
        members.push((
            "transport/shared_memory/enabled",
            self.shared_memory.to_string(),
        ));
        members.extend(scouting_members(self.answers, self.lookup));
        #[cfg(feature = "zenoh-config")]
        if let Some(south) = self.south {
            members.push(south_member(south));
        }
        if let Some(aggregation) = self.aggregation {
            members.extend(aggregation_members(aggregation));
        }
        members
    }
}

/// The member that states `south`: the `gateway` block, which upstream's configuration reads
/// whole, having no key below it.
#[cfg(feature = "zenoh-config")]
pub(crate) fn south_member(south: &SouthPartition) -> (&'static str, String) {
    let south = wz::runtime_tokio::zenoh_config::gateway_south_json(south);
    ("gateway", format!("{{ south: {south} }}"))
}

/// The partition of a dialler that states one; the preset `auto`, the key's default, is stated by
/// nobody.
#[cfg(feature = "zenoh-config")]
fn south_of(role: &Role) -> Option<&SouthPartition> {
    match role {
        Role::Initiator {
            south_partition, ..
        } if *south_partition != SouthPartition::Auto => Some(south_partition),
        _ => None,
    }
}

/// The members of the configuration that state `aggregation`: the list of each side that names a
/// key.
pub(crate) fn aggregation_members(
    aggregation: &DeclarationAggregation,
) -> Vec<(&'static str, String)> {
    [
        ("aggregation/subscribers", aggregation.subscribers()),
        ("aggregation/publishers", aggregation.publishers()),
    ]
    .into_iter()
    .filter(|(_, keys)| !keys.is_empty())
    .map(|(member, keys)| {
        let keys: Vec<&str> = keys.iter().map(String::as_str).collect();
        (member, json_list(&keys))
    })
    .collect()
}

/// The scouting a session of the run states. It looks for nobody but where `lookup` says, being
/// told where to dial or listen, and answers no Scout but where `answers` names the socket it
/// answers on: a client's `--scout-listen`, which upstream's client answers on as its
/// `start_client` binds its group (`zenoh/src/net/runtime/orchestrator.rs` @
/// `if listen || peers.is_empty() {`), on the group, the interface and the hop limit the flags
/// name and upstream's defaults where they name none. The flags name one socket for both.
fn scouting_members(
    answers: Option<&ScoutSocketArgs>,
    lookup: Option<&Lookup>,
) -> Vec<(&'static str, String)> {
    let Some(socket) = answers.or(lookup.map(|lookup| &lookup.socket)) else {
        return vec![("scouting/multicast/enabled", "false".to_owned())];
    };
    let mut members = vec![
        ("scouting/multicast/enabled", "true".to_owned()),
        ("scouting/multicast/listen", answers.is_some().to_string()),
    ];
    if let Some(lookup) = lookup {
        members.push(("scouting/timeout", lookup.timeout_ms.to_string()));
        if lookup.again {
            members.push(("zext/policies/lookup-after-loss", json_text("on")));
        }
    }
    members.extend(scout_socket_members(socket));
    members
}

/// The members that state the group, the interface and the hop limit `socket` names.
pub(crate) fn scout_socket_members(socket: &ScoutSocketArgs) -> Vec<(&'static str, String)> {
    let mut members = Vec::new();
    if let Some(address) = socket.address {
        members.push((
            "scouting/multicast/address",
            json_text(&address.to_string()),
        ));
    }
    if let Some(interface) = &socket.interface {
        members.push(("scouting/multicast/interface", json_text(interface)));
    }
    if let Some(ttl) = socket.ttl {
        members.push(("scouting/multicast/ttl", ttl.to_string()));
    }
    members
}

/// The members of the configuration that state the admin space `admin` hosts: enabled, under the
/// permits the flags state, serving the metadata, as upstream's `adminspace` block and `metadata`
/// hold them. A run that hosts none states nothing and keeps upstream's, which enables none.
pub(crate) fn admin_members(admin: Option<&SessionAdminSpec>) -> Vec<(&'static str, String)> {
    let Some(admin) = admin else {
        return Vec::new();
    };
    let mut members = vec![
        ("adminspace/enabled", "true".to_owned()),
        ("adminspace/permissions/read", admin.read.to_string()),
        ("adminspace/permissions/write", admin.write.to_string()),
    ];
    if let Some(metadata) = &admin.metadata {
        members.push(("metadata", metadata.to_json5_text()));
    }
    members
}

/// The configuration a session of the run opens with: a peer that listens or a client that dials,
/// named `zid`, with the lease and the batch size of `tuning` where they are
/// not the build's, the timestamping the arguments stated, what its role asks (`asks`) and the
/// admin space it hosts.
fn config_of(
    endpoints: Endpoints<'_>,
    asks: RoleAsks<'_>,
    admin: Option<&SessionAdminSpec>,
    connect: ConnectPhase,
    zid: &[u8],
    tuning: &TransportTuning,
    timestamping: Option<bool>,
) -> io::Result<Config> {
    let id = ZenohId::try_from(zid).map_err(|e| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("--zid is no node id: {e}"),
        )
    })?;
    let mut members: Vec<(&str, String)> = vec![("id", json_text(&id.to_string()))];
    match endpoints {
        Endpoints::Listen(listen) => {
            members.push(("mode", json_text("peer")));
            members.push(("listen/endpoints", json_list(&[&locator_of(listen)])));
            members.push(("connect/endpoints", json_list(&[])));
        }
        Endpoints::Connect(connect) => {
            let connect: Vec<String> = connect.iter().map(|e| locator_of(e)).collect();
            let connect: Vec<&str> = connect.iter().map(String::as_str).collect();
            members.push(("mode", json_text("client")));
            members.push(("connect/endpoints", json_list(&connect)));
            members.push(("listen/endpoints", json_list(&[])));
        }
    }
    members.extend(tuning_members(tuning));
    members.extend(connect.members());
    if let Some(on) = timestamping {
        members.push(("timestamping/enabled", on.to_string()));
    }
    members.extend(asks.members());
    members.extend(admin_members(admin));
    let mut config = Config::default();
    for (key, value) in members {
        config.insert_json5(key, &value).map_err(|e| {
            io::Error::new(io::ErrorKind::InvalidInput, format!("{key} = {value}: {e}"))
        })?;
    }
    Ok(config)
}

/// Whether `session` holds a transport to some node, whatever the node is: the tokio run's
/// session is Established once its handshake is done, and a client that dialled a listening
/// peer is a node as much as a router is.
fn reaches_a_node(session: &Session) -> bool {
    session.info().transports().wait().next().is_some()
}

/// The lines a listening session names where it is reached, the tokio run's
/// (`wz accept: listening on <address> (<transport>)`): one for each locator its ports got,
/// a port named 0 being the one the host chose, or the endpoint as written when it lists none,
/// as a port bound to every address does on a host whose only addresses are loopback ones.
pub(crate) fn listening_lines(locators: &[String], listen: &str) -> Vec<String> {
    let named = if locators.is_empty() {
        vec![locator_of(listen)]
    } else {
        locators.to_vec()
    };
    named
        .iter()
        .map(|locator| {
            // A locator's metadata and configuration are no part of where it is reached.
            let reached = locator.split(['?', '#']).next().unwrap_or(locator);
            match reached.split_once('/') {
                Some((transport, address)) => {
                    format!("wz accept: listening on {address} ({transport})")
                }
                None => format!("wz accept: listening on {reached}"),
            }
        })
        .collect()
}

/// Wait until `session` reaches a node, or [`REACH_TIMEOUT`] passes.
async fn reached(session: &Session) -> bool {
    let deadline = Instant::now() + REACH_TIMEOUT;
    while !reaches_a_node(session) {
        if Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    true
}

/// The locators `session`'s ports got.
pub(crate) fn locators_of(session: &Session) -> Vec<String> {
    let locators = session.info().locators().wait();
    locators.iter().map(ToString::to_string).collect()
}

/// Run `declare`, then hand `say` the `lines` that name where `session` listens. The open takes dials
/// already, and who waits for those lines dials and asks at once: said any earlier, a message of
/// theirs could reach the session before what it is meant for.
pub(crate) fn declared_then_listening<T>(
    session: &Session,
    declare: impl FnOnce() -> io::Result<T>,
    lines: impl FnOnce(&[String]) -> Vec<String>,
    say: impl Fn(&str),
) -> io::Result<T> {
    let declared = declare()?;
    for line in lines(&locators_of(session)) {
        say(&line);
    }
    Ok(declared)
}

/// What the run declares before it says where it listens.
struct Standing {
    /// The entities, held until the run ends.
    _held: Vec<Box<dyn Any + Send>>,
    /// The tasks that act on them, ended with the run.
    tasks: Vec<tokio::task::JoinHandle<()>>,
}

/// Declare on `session` the entities the arguments ask for; what the run publishes and asks starts
/// after them.
fn declare_entities(
    session: &Arc<Session>,
    key: Option<&str>,
    queryable: Option<QueryableSpec>,
    declare: &DeclareEmitSpec,
    publisher: Option<&PublisherSpec>,
    remote_log: &RemoteLogSpec,
) -> io::Result<Standing> {
    // The observers before the session's own entities, as the tokio run installs its own before it
    // declares anything.
    let mut held: Vec<Box<dyn Any + Send>> =
        vec![Box::new(declare_observers(session, remote_log)?)];
    let mut tasks = Vec::new();
    if let Some(filter) = key {
        held.push(Box::new(declare_subscriber(session, filter)?));
    }
    if let Some(spec) = queryable {
        held.push(Box::new(declare_queryable(session, spec)?));
    }
    if let Some(keyexpr) = declare.token_keyexpr.as_deref() {
        held.push(Box::new(declare_token(session, keyexpr)));
    }
    let mut late_trigger = None;
    if let Some(filter) = &declare.liveliness_subscriber_on_sample {
        if !declare.liveliness_subscriber_keyexpr.is_empty() {
            let (trigger, triggered) = tokio::sync::oneshot::channel();
            tasks.push(ZRuntime::Application.spawn(late_liveliness(
                session.clone(),
                filter.clone(),
                triggered,
            )));
            late_trigger = Some(LateTrigger::new(filter.clone(), trigger));
        }
    }
    for (slot, filter) in declare.liveliness_subscriber_keyexpr.iter().enumerate() {
        held.push(Box::new(declare_liveliness_subscriber(
            session,
            filter,
            declare.liveliness_subscriber_history,
            slot.to_string(),
            // The first subscriber alone arms the late one: the flag names one more subscriber.
            late_trigger.take(),
        )?));
    }
    if let Some(spec) = publisher.filter(|spec| spec.matching_log || spec.matching_poll) {
        let matching = declare_matching_publisher(session, &spec.keyexpr, spec.matching_log)?;
        if spec.matching_poll {
            let watched = matching.0.clone();
            tasks.push(ZRuntime::Application.spawn(poll_matching(session.clone(), watched)));
        }
        held.push(Box::new(matching));
    }
    if let Some(keyexpr) = declare.querier_matching_log_keyexpr.as_deref() {
        held.push(Box::new(declare_matching_querier(
            session,
            keyexpr,
            &PLAIN_QUERIER,
        )?));
        if declare.querier_matching_all_complete {
            held.push(Box::new(declare_matching_querier(
                session,
                keyexpr,
                &ALL_COMPLETE_QUERIER,
            )?));
        }
    }
    if let Some(filter) = declare.advanced_subscriber_keyexpr.as_deref() {
        let asked = SubscriberAsked {
            history_max: declare.advanced_history_max,
            history_max_age: declare.advanced_history_max_age,
            recovery: declare.advanced_recovery,
            recovery_heartbeat: declare.advanced_recovery_heartbeat,
            recovery_periodic_ms: declare.advanced_recovery_periodic_ms,
        };
        // Declared before anything is published, as the tokio run declares it before its session
        // is driven: the history it asks for goes out with the declaration.
        #[cfg(feature = "advanced")]
        match declare_advanced_subscriber(session, filter, &asked, log_line) {
            Ok(advanced) => held.push(Box::new(advanced)),
            Err(e) => log::warn!(
                "wz-ap-demo: ADVANCED SUBSCRIBER declare rejected for keyexpr='{filter}': {e}"
            ),
        }
        #[cfg(not(feature = "advanced"))]
        log::warn!("{}", advanced_lines::subscriber_inert(filter, &asked));
    }
    Ok(Standing { _held: held, tasks })
}

/// Run the single session `run` asks, as the tokio run does on its own engine.
pub(crate) async fn run(run: CoopRun) -> io::Result<()> {
    let refused = run.refused();
    if !refused.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            format!("the cooperative run does not carry {}", refused.join(", ")),
        ));
    }
    let CoopRun {
        role,
        key,
        publisher,
        query_role,
        declare,
        remote_log,
        reply_log,
        zid,
        tuning,
        timestamping,
        connect,
        admin,
        scout_listen,
        lookup,
        ..
    } = run;
    let (endpoints, reconnect) = match &role {
        Role::Acceptor { listen, .. } => (Endpoints::Listen(listen), false),
        Role::Initiator {
            connect, reconnect, ..
        } => (Endpoints::Connect(connect), *reconnect),
    };
    let config = config_of(
        endpoints,
        RoleAsks {
            aggregation: Some(&declare.aggregation),
            ..RoleAsks::of(&role, scout_listen.as_ref(), lookup.as_ref())?
        },
        admin.as_ref(),
        connect,
        &zid,
        &tuning,
        timestamping.stated(),
    )?;
    let session = Arc::new(zenoh::open(config).wait().map_err(io::Error::other)?);
    log::info!(
        "wz-ap-demo: OPENED SESSION zid={} on the cooperative engine ({endpoints:?})",
        session.zid()
    );

    #[cfg(feature = "switchboard")]
    let machine = {
        let engine = Arc::new(std::sync::Mutex::new(wz_ap_demo_app::new_engine()));
        let attached =
            wz_ap_demo_app::session::attach(&session, engine.clone()).map_err(io::Error::other)?;
        log::info!(
            "wz-ap-demo: switchboard attached ({} pattern(s) from wz-ap-demo-app's sidecar); \
             app machine = sensor_monitor",
            attached.subscribed().len()
        );
        (attached, engine)
    };

    let QueryRoleSpec {
        queryable,
        query,
        liveliness_get: liveliness_get_spec,
        ..
    } = query_role;
    let standing = declared_then_listening(
        &session,
        || {
            declare_entities(
                &session,
                key.as_deref(),
                queryable,
                &declare,
                publisher.as_ref(),
                &remote_log,
            )
        },
        |locators| match endpoints {
            Endpoints::Listen(listen) => listening_lines(locators, listen),
            Endpoints::Connect(_) => Vec::new(),
        },
        log_line,
    )?;

    let publishing = publisher
        .map(|spec| ZRuntime::Application.spawn(publish(session.clone(), spec, reconnect)));
    let asking =
        query.map(|spec| ZRuntime::Application.spawn(ask(session.clone(), spec, reply_log)));
    let asking_liveliness = liveliness_get_spec
        .map(|spec| ZRuntime::Application.spawn(liveliness_get(session.clone(), spec)));
    #[cfg(feature = "advanced")]
    let advanced_publishing = declare
        .advanced_publish
        .map(|spec| ZRuntime::Application.spawn(advanced_publish(session.clone(), spec)));
    #[cfg(not(feature = "advanced"))]
    let advanced_publishing: Option<tokio::task::JoinHandle<()>> = {
        if let Some(spec) = &declare.advanced_publish {
            log::warn!("{}", advanced_lines::publisher_inert(spec));
        }
        None
    };
    #[cfg(feature = "group")]
    let group_joining = declare
        .group_join
        .map(|spec| ZRuntime::Application.spawn(join_group(session.clone(), spec)));
    #[cfg(not(feature = "group"))]
    let group_joining: Option<tokio::task::JoinHandle<()>> = {
        if let Some(spec) = &declare.group_join {
            log::warn!("{}", crate::group_join::inert(spec));
        }
        None
    };

    let shutdown = crate::shutdown::shutdown_signal();
    tokio::pin!(shutdown);
    let mut watch = tokio::time::interval(WATCH_PERIOD);
    let mut was_reached = false;
    #[cfg(feature = "switchboard")]
    let mut fired_before = 0usize;
    loop {
        tokio::select! {
            biased;
            () = &mut shutdown => {
                log::info!("wz-ap-demo: shutdown signal; closing the session");
                break;
            }
            _ = watch.tick() => {
                #[cfg(feature = "switchboard")]
                {
                    let fired = machine.0.fired();
                    if fired > fired_before {
                        let state = machine
                            .1
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .get_current_state();
                        log::info!(
                            "wz-ap-demo: APP SWITCHBOARD FIRED fired={} app_state={state:?}",
                            fired - fired_before
                        );
                        fired_before = fired;
                    }
                }
                let reaches = reaches_a_node(&session);
                if reaches && !was_reached {
                    log::info!("wz-ap-demo: the session reached a node");
                } else if !reaches && was_reached {
                    if !reconnect {
                        log::info!(
                            "wz-ap-demo: the session lost the node it reached; ending the run"
                        );
                        break;
                    }
                    log::info!("wz-ap-demo: the session lost the node it reached; dialling again");
                }
                was_reached = reaches;
            }
        }
    }
    // The advanced publisher and the group's member go with their tasks, before the session they are
    // declared on closes.
    for task in [
        publishing,
        asking,
        asking_liveliness,
        advanced_publishing,
        group_joining,
    ]
    .into_iter()
    .flatten()
    .chain(standing.tasks)
    {
        task.abort();
    }
    #[cfg(feature = "switchboard")]
    machine.0.undeclare().map_err(io::Error::other)?;
    session.close().wait().map_err(io::Error::other)
}

/// The watches the `--on-remote-*-log` flags ask of wz's declaration watch, which upstream's API
/// has no counterpart of, each logging what it is told ([`observed_line`]).
fn declare_observers(
    session: &Session,
    asked: &RemoteLogSpec,
) -> io::Result<Vec<DeclarationWatch<()>>> {
    [
        (asked.on_remote_subscriber, DeclarationKind::Subscriber),
        (asked.on_remote_queryable, DeclarationKind::Queryable),
        (asked.on_remote_liveliness, DeclarationKind::Token),
    ]
    .into_iter()
    .filter(|(on, _)| *on)
    .map(|(_, kind)| {
        session
            .declare_declaration_watch(kind)
            .callback(move |event| {
                if let Some(line) = observed_line(kind, &event) {
                    log::info!("{line}");
                }
            })
            .wait()
            .map_err(io::Error::other)
    })
    .collect()
}

/// The line the run logs for `event` of a watch of `kind`: a declaration and a retraction in the
/// tokio run's words (`runner::install_observer_callbacks`), with the id the peer declared under,
/// and a loss of events, which only a watch is told, in the same form. A peer's end of its initial
/// declarations is no line, as the tokio run logs none.
fn observed_line(kind: DeclarationKind, event: &DeclarationEvent) -> Option<String> {
    let noun = match kind {
        DeclarationKind::Subscriber => "SUBSCRIBER",
        DeclarationKind::Queryable => "QUERYABLE",
        DeclarationKind::Token => "TOKEN",
    };
    match event {
        DeclarationEvent::Declared { id, key_expr, .. } => Some(format!(
            "wz-ap-demo: REMOTE {noun} DECLARED id={id} keyexpr='{key_expr}'"
        )),
        DeclarationEvent::Undeclared { id, .. } => {
            Some(format!("wz-ap-demo: REMOTE {noun} UNDECLARED id={id}"))
        }
        DeclarationEvent::Lost { count } => Some(format!(
            "wz-ap-demo: REMOTE {noun} EVENTS LOST count={count}"
        )),
        _ => None,
    }
}

fn declare_subscriber(
    session: &Session,
    filter: &str,
) -> io::Result<zenoh::pubsub::Subscriber<()>> {
    let filter_for_callback = filter.to_owned();
    let subscriber = session
        .declare_subscriber(filter.to_owned())
        .callback(move |sample: zenoh::sample::Sample| {
            let kind = match sample.kind() {
                zenoh::sample::SampleKind::Put => "Put",
                zenoh::sample::SampleKind::Delete => "Del",
            };
            log::info!(
                "wz-ap-demo: SUBSCRIBER FIRED filter='{filter_for_callback}' keyexpr='{}' \
                 kind={kind} payload_len={}",
                sample.key_expr(),
                sample.payload().len(),
            );
        })
        .wait()
        .map_err(io::Error::other)?;
    log::info!("wz-ap-demo: DECLARED ROUTED SUBSCRIBER keyexpr='{filter}'");
    Ok(subscriber)
}

fn declare_queryable(
    session: &Session,
    spec: QueryableSpec,
) -> io::Result<zenoh::query::Queryable<()>> {
    let QueryableSpec {
        keyexpr: pattern,
        reply,
        complete,
    } = spec;
    let pattern_for_callback = pattern.clone();
    let queryable = session
        .declare_queryable(pattern.clone())
        .complete(complete)
        .callback(move |query: zenoh::query::Query| {
            let arm = match &reply {
                QueryableReply::Ok { text, keyexprs } if keyexprs.is_empty() => {
                    if let Err(e) = query.reply(query.key_expr().clone(), text.as_str()).wait() {
                        log::info!(
                            "wz-ap-demo: QUERYABLE REPLY REFUSED keyexpr='{}': {e}",
                            query.key_expr()
                        );
                    }
                    format!("reply='{text}'")
                }
                QueryableReply::Ok { text, keyexprs } => {
                    for key in keyexprs {
                        match query.reply(key.as_str(), text.as_str()).wait() {
                            Ok(()) => {
                                log::info!("wz-ap-demo: QUERYABLE REPLY ADMITTED keyexpr='{key}'")
                            }
                            Err(e) => log::info!(
                                "wz-ap-demo: QUERYABLE REPLY REFUSED keyexpr='{key}': {e}"
                            ),
                        }
                    }
                    format!("reply='{text}' under {} key(s)", keyexprs.len())
                }
                QueryableReply::Err(text) => {
                    if let Err(e) = query.reply_err(text.as_str()).wait() {
                        log::info!("wz-ap-demo: QUERYABLE REPLY-ERR REFUSED: {e}");
                    }
                    format!("reply-err='{text}'")
                }
            };
            log::info!(
                "wz-ap-demo: QUERYABLE FIRED pattern='{pattern_for_callback}' keyexpr='{}' {arm}",
                query.key_expr(),
            );
        })
        .wait()
        .map_err(io::Error::other)?;
    log::info!("wz-ap-demo: DECLARED ROUTED QUERYABLE keyexpr='{pattern}'");
    Ok(queryable)
}

/// The token `--declare-token` asks, held until the run ends.
fn declare_token(session: &Session, keyexpr: &str) -> Option<zenoh::liveliness::LivelinessToken> {
    match session
        .liveliness()
        .declare_token(keyexpr.to_owned())
        .wait()
    {
        Ok(token) => {
            log::info!("wz-ap-demo: DECLARED TOKEN keyexpr='{keyexpr}'");
            Some(token)
        }
        Err(e) => {
            log::warn!("wz-ap-demo: TOKEN DECLARE rejected for keyexpr='{keyexpr}': {e}");
            None
        }
    }
}

/// The one-shot trigger of the late liveliness subscriber (`--liveliness-subscribe-on-sample`):
/// the first Put the first subscriber takes, which shows the session already knows a token.
struct LateTrigger {
    filter: String,
    trigger: std::sync::Mutex<Option<tokio::sync::oneshot::Sender<String>>>,
}

impl LateTrigger {
    fn new(filter: String, trigger: tokio::sync::oneshot::Sender<String>) -> Self {
        LateTrigger {
            filter,
            trigger: std::sync::Mutex::new(Some(trigger)),
        }
    }

    /// Hands the key of the Put to the late subscriber's task, once.
    fn fire(&self, seen: String) {
        let taken = self
            .trigger
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some(trigger) = taken {
            log::debug!(
                "wz-ap-demo: a PUT on '{seen}' arms the late liveliness subscriber on '{}'",
                self.filter
            );
            let _ = trigger.send(seen);
        }
    }
}

/// A liveliness subscriber of `--liveliness-subscribe`, its samples logged under `slot`, its
/// first Put firing `late` where it carries one. The line names no token id: the zenoh API gives
/// a sample none.
fn declare_liveliness_subscriber(
    session: &Session,
    filter: &str,
    history: bool,
    slot: String,
    late: Option<LateTrigger>,
) -> io::Result<zenoh::pubsub::Subscriber<()>> {
    let filter_for_callback = filter.to_owned();
    session
        .liveliness()
        .declare_subscriber(filter.to_owned())
        .history(history)
        .callback(move |sample: zenoh::sample::Sample| {
            let put = sample.kind() == zenoh::sample::SampleKind::Put;
            log::info!(
                "wz-ap-demo: LIVELINESS SAMPLE {} filter='{filter_for_callback}' keyexpr='{}' \
                 slot={slot}",
                if put { "PUT" } else { "DELETE" },
                sample.key_expr(),
            );
            if let (true, Some(late)) = (put, &late) {
                late.fire(sample.key_expr().to_string());
            }
        })
        .wait()
        .map_err(io::Error::other)
}

/// Declare the late liveliness subscriber on `filter`, with history, once `triggered` says a Put
/// reached the first one, and hold it until the run ends. It is declared from this task rather
/// than from the callback that saw the Put, which the session runs.
async fn late_liveliness(
    session: Arc<Session>,
    filter: String,
    triggered: tokio::sync::oneshot::Receiver<String>,
) {
    let Ok(seen) = triggered.await else {
        return;
    };
    match declare_liveliness_subscriber(&session, &filter, true, "late".to_owned(), None) {
        Ok(subscriber) => {
            log::info!(
                "wz-ap-demo: LATE LIVELINESS SUBSCRIBER declared on '{filter}' (triggered by a \
                 PUT on '{seen}')"
            );
            std::future::pending::<()>().await;
            drop(subscriber);
        }
        Err(e) => log::warn!(
            "wz-ap-demo: late liveliness subscriber declare rejected for keyexpr='{filter}': {e}"
        ),
    }
}

/// The publisher `--matching-log` or `--matching-poll` watches on the publisher's key, and the
/// listener of its matching where `listener` asks for one: the poll alone declares none, so a
/// listener's own interest cannot answer it.
fn declare_matching_publisher(
    session: &Session,
    keyexpr: &str,
    listener: bool,
) -> io::Result<(
    Arc<zenoh::pubsub::Publisher<'static>>,
    Option<zenoh::matching::MatchingListener<()>>,
)> {
    let publisher = session
        .declare_publisher(keyexpr.to_owned())
        .wait()
        .map_err(io::Error::other)?;
    if !listener {
        return Ok((Arc::new(publisher), None));
    }
    let keyexpr_for_log = keyexpr.to_owned();
    let listened = publisher
        .matching_listener()
        .callback(move |status: zenoh::matching::MatchingStatus| {
            log::info!(
                "wz-ap-demo: MATCHING STATUS keyexpr='{keyexpr_for_log}' matching={}",
                status.matching()
            );
        })
        .wait();
    let listener = match listened {
        Ok(listener) => {
            log::info!("wz-ap-demo: DECLARED MATCHING LISTENER keyexpr='{keyexpr}'");
            Some(listener)
        }
        Err(e) => {
            log::warn!(
                "wz-ap-demo: MATCHING LISTENER declare rejected for keyexpr='{keyexpr}': {e}"
            );
            None
        }
    };
    Ok((Arc::new(publisher), listener))
}

/// Read the matching of `publisher` each [`crate::tasks::MATCHING_POLL_INTERVAL_MS`] once the
/// session reaches a node, logging each reading that differs from the one before.
async fn poll_matching(session: Arc<Session>, publisher: Arc<zenoh::pubsub::Publisher<'static>>) {
    let keyexpr = publisher.key_expr().to_string();
    if !reached(&session).await {
        log::warn!(
            "wz-ap-demo: matching_poll_task gave up waiting for the session to reach a node \
             after {}ms; it has nothing to poll against",
            REACH_TIMEOUT.as_millis()
        );
        return;
    }
    log::info!("wz-ap-demo: POLLING MATCHING STATUS keyexpr='{keyexpr}' session-matching=on");
    let mut last = None;
    loop {
        match publisher.matching_status().wait() {
            Ok(status) if last != Some(status.matching()) => {
                log::info!(
                    "wz-ap-demo: MATCHING POLL keyexpr='{keyexpr}' matching={}",
                    status.matching()
                );
                last = Some(status.matching());
            }
            Ok(_) => {}
            Err(e) => {
                log::warn!("wz-ap-demo: MATCHING POLL keyexpr='{keyexpr}' refused: {e}");
                return;
            }
        }
        tokio::time::sleep(Duration::from_millis(
            crate::tasks::MATCHING_POLL_INTERVAL_MS,
        ))
        .await;
    }
}

/// One querier `--querier-matching-log` watches: its target and the words of its lines, which
/// neither contain nor are contained in the other querier's or the publisher's.
struct WatchedQuerier {
    target: zenoh::query::QueryTarget,
    status: &'static str,
    declared: &'static str,
    rejected: &'static str,
}

/// The querier of `--querier-matching-log`, of the default target.
const PLAIN_QUERIER: WatchedQuerier = WatchedQuerier {
    target: zenoh::query::QueryTarget::BestMatching,
    status: "QUERIER MATCHING STATUS",
    declared: "DECLARED QUERIER MATCHING LISTENER",
    rejected: "QUERIER MATCHING LISTENER declare rejected for",
};

/// The twin `--querier-matching-all-complete` adds on the same key, differing only in its target:
/// only a complete queryable whose key includes this one matches it.
const ALL_COMPLETE_QUERIER: WatchedQuerier = WatchedQuerier {
    target: zenoh::query::QueryTarget::AllComplete,
    status: "QUERIER ALLCOMPLETE MATCHING STATUS",
    declared: "DECLARED QUERIER ALLCOMPLETE MATCHING LISTENER",
    rejected: "QUERIER ALLCOMPLETE MATCHING LISTENER declare rejected for",
};

/// A querier on `keyexpr` as `watched` says, and the listener of its matching, both held until
/// the run ends.
fn declare_matching_querier(
    session: &Session,
    keyexpr: &str,
    watched: &WatchedQuerier,
) -> io::Result<(
    zenoh::query::Querier<'static>,
    Option<zenoh::matching::MatchingListener<()>>,
)> {
    let querier = session
        .declare_querier(keyexpr.to_owned())
        .target(watched.target)
        .wait()
        .map_err(io::Error::other)?;
    let keyexpr_for_log = keyexpr.to_owned();
    let status_words = watched.status;
    let listened = querier
        .matching_listener()
        .callback(move |status: zenoh::matching::MatchingStatus| {
            log::info!(
                "wz-ap-demo: {status_words} keyexpr='{keyexpr_for_log}' matching={}",
                status.matching()
            );
        })
        .wait();
    let listener = match listened {
        Ok(listener) => {
            log::info!("wz-ap-demo: {} keyexpr='{keyexpr}'", watched.declared);
            Some(listener)
        }
        Err(e) => {
            log::warn!("wz-ap-demo: {} keyexpr='{keyexpr}': {e}", watched.rejected);
            None
        }
    };
    Ok((querier, listener))
}

/// Ask the liveliness tokens `spec` names once the session reaches a node, after the hold it
/// asks, logging each token that answers and the end of the answers. The lines name no interest
/// id: the zenoh API gives a get none.
async fn liveliness_get(session: Arc<Session>, spec: LivelinessGetSpec) {
    let LivelinessGetSpec { keyexpr, after_ms } = spec;
    if !reached(&session).await {
        log::warn!(
            "wz-ap-demo: liveliness_get_task gave up waiting for the session to reach a node \
             after {}ms",
            REACH_TIMEOUT.as_millis()
        );
        return;
    }
    if let Some(ms) = after_ms {
        log::info!(
            "wz-ap-demo: liveliness_get_task holding the get {ms}ms after Established \
             (--liveliness-get-after-ms), leaving the peer time to declare"
        );
        tokio::time::sleep(Duration::from_millis(ms)).await;
        log::info!("wz-ap-demo: liveliness_get_task hold elapsed after {ms}ms");
    }
    let final_log = FinalLog(Some("wz-ap-demo: LIVELINESS GET FINAL".to_owned()));
    let filter = keyexpr.clone();
    let asked = session
        .liveliness()
        .get(keyexpr.clone())
        .callback(move |reply: zenoh::query::Reply| {
            // The callback holds the log of the end, so the end is logged when it is let go.
            let _ = &final_log;
            if let Ok(sample) = reply.result() {
                log::info!(
                    "wz-ap-demo: LIVELINESS GET REPLY filter='{filter}' keyexpr='{}'",
                    sample.key_expr()
                );
            }
        })
        .wait();
    match asked {
        Ok(()) => log::info!("wz-ap-demo: LIVELINESS GET EMITTED keyexpr='{keyexpr}'"),
        Err(e) => log::warn!("wz-ap-demo: liveliness_get failed: {e}"),
    }
}

/// Publish what `spec` asks once the session reaches a node: a burst of [`BURST_COUNT`], or, for a
/// run that reconnects, one each [`BURST_INTERVAL`] until the run ends.
async fn publish(session: Arc<Session>, spec: PublisherSpec, long_lived: bool) {
    let PublisherSpec {
        keyexpr,
        operation,
        publish_after_ms,
        ..
    } = spec;
    if !reached(&session).await {
        log::warn!(
            "wz-ap-demo: publisher_task gave up waiting for the session to reach a node after {}ms",
            REACH_TIMEOUT.as_millis()
        );
        return;
    }
    if let Some(ms) = publish_after_ms {
        log::info!("wz-ap-demo: publisher_task holding the burst {ms}ms (--publish-after-ms)");
        tokio::time::sleep(Duration::from_millis(ms)).await;
    }
    let mut idx = 0usize;
    while long_lived || idx < BURST_COUNT {
        let (kind, emitted) = match &operation {
            PushOperation::Put { value } => {
                ("PUT", session.put(keyexpr.as_str(), value.as_str()).wait())
            }
            PushOperation::Delete => ("DEL", session.delete(keyexpr.as_str()).wait()),
        };
        match emitted {
            Ok(()) => log::info!(
                "wz-ap-demo: PUBLISHER EMITTED kind={kind} mode=literal keyexpr='{keyexpr}' \
                 idx={idx}"
            ),
            Err(e) => {
                log::warn!("wz-ap-demo: PUBLISHER {kind} on keyexpr='{keyexpr}' refused: {e}")
            }
        }
        idx += 1;
        tokio::time::sleep(BURST_INTERVAL).await;
    }
}

/// Join the group of `spec` once the session reaches a node, and hold the membership until the run
/// ends ([`crate::group_join`]).
#[cfg(feature = "group")]
async fn join_group(session: Arc<Session>, spec: GroupJoinSpec) {
    if !reached(&session).await {
        log::warn!(
            "wz-ap-demo: group_join gave up waiting for the session to reach a node after {}ms",
            REACH_TIMEOUT.as_millis()
        );
        return;
    }
    crate::group_join::group_join(session.as_ref(), &spec, crate::group_join::logged).await;
}

/// The advanced subscriber `--advanced-subscribe` asks, by zenoh-ext over the session, with the
/// history the tokio run always asks for and the recovery trigger `asked` names, and the
/// listener of its misses; the listener is let go before the subscriber. Its lines go to `say`.
#[cfg(feature = "advanced")]
fn declare_advanced_subscriber(
    session: &Session,
    filter: &str,
    asked: &SubscriberAsked,
    say: impl Fn(&str) + Clone + Send + Sync + 'static,
) -> Result<
    (
        wz::zenoh_family::zenoh_ext::SampleMissListener<()>,
        wz::zenoh_family::zenoh_ext::AdvancedSubscriber<()>,
    ),
    String,
> {
    use wz::zenoh_family::zenoh_ext::{AdvancedSubscriberBuilderExt, Miss};
    let mut builder = session
        .declare_subscriber(filter.to_owned())
        .advanced()
        .history(coop_history(asked));
    if let Some(recovery) = coop_recovery(asked) {
        builder = builder.recovery(recovery);
    }
    let (on_sample, says) = (filter.to_owned(), say.clone());
    let subscriber = builder
        .callback(move |sample: zenoh::sample::Sample| {
            let payload = sample.payload().to_bytes();
            says(&advanced_lines::sample(
                &on_sample,
                sample.key_expr(),
                &payload,
            ));
        })
        .wait()
        .map_err(|e| e.to_string())?;
    let (on_miss, says) = (filter.to_owned(), say.clone());
    let misses = subscriber
        .sample_miss_listener()
        .callback(move |miss: Miss| says(&advanced_lines::miss(&on_miss, miss.nb())))
        .wait()
        .map_err(|e| e.to_string())?;
    // zenoh-ext refuses a subscriber whose heartbeat it could not subscribe, so one that stands
    // has the channel its recovery asked for.
    say(&advanced_lines::subscriber_declared(
        filter,
        asked,
        asked.recovery && asked.recovery_heartbeat,
    ));
    Ok((misses, subscriber))
}

/// The history the tokio run asks for: always, bounded by what `asked` names.
#[cfg(feature = "advanced")]
fn coop_history(asked: &SubscriberAsked) -> wz::zenoh_family::zenoh_ext::HistoryConfig {
    let mut history = wz::zenoh_family::zenoh_ext::HistoryConfig::default();
    if let Some(max) = asked.history_max {
        history = history.max_samples(max);
    }
    if let Some(age) = asked.history_max_age {
        history = history.max_age(age);
    }
    history
}

/// The recovery `asked` arms, its trigger the one it names: the gap a sample shows, a
/// publisher's beacon, or a period.
#[cfg(feature = "advanced")]
fn coop_recovery(asked: &SubscriberAsked) -> Option<wz::zenoh_family::zenoh_ext::RecoveryConfig> {
    use wz::zenoh_family::zenoh_ext::RecoveryConfig;
    if !asked.recovery {
        return None;
    }
    Some(if asked.recovery_heartbeat {
        RecoveryConfig::<false>::default().heartbeat()
    } else if let Some(ms) = asked.recovery_periodic_ms {
        RecoveryConfig::<false>::default().periodic_queries(Duration::from_millis(ms))
    } else {
        RecoveryConfig::<true>::default()
    })
}

/// The advanced publisher `spec` asks, as the tokio run declares it: its cache `--cache-max`
/// deep or the default one, its samples numbered, with the beacon when one is asked for, and the
/// token that lets a subscriber find it.
#[cfg(feature = "advanced")]
fn declare_advanced_publisher(
    session: &Session,
    spec: &AdvancedPublishSpec,
) -> Result<wz::zenoh_family::zenoh_ext::AdvancedPublisher<'static>, String> {
    use wz::zenoh_family::zenoh_ext::{
        AdvancedPublisherBuilderExt, CacheConfig, MissDetectionConfig,
    };
    let cache = match spec.cache_max {
        Some(max) => CacheConfig::default().max_samples(max),
        None => CacheConfig::default(),
    };
    let detection = match spec.heartbeat_ms {
        Some(ms) => MissDetectionConfig::default().heartbeat(Duration::from_millis(ms)),
        None => MissDetectionConfig::default(),
    };
    session
        .declare_publisher(spec.keyexpr.clone())
        .cache(cache)
        .sample_miss_detection(detection)
        .publisher_detection()
        .wait()
        .map_err(|e| e.to_string())
}

/// A line of the run's log.
pub(crate) fn log_line(line: &str) {
    log::info!("{line}");
}

/// Declare the advanced publisher of `spec` once the session reaches a node, put its burst into
/// the cache, and hold it until the run ends: the cache is what a subscriber that joins after the
/// burst asks.
#[cfg(feature = "advanced")]
async fn advanced_publish(session: Arc<Session>, spec: AdvancedPublishSpec) {
    if !reached(&session).await {
        log::warn!(
            "wz-ap-demo: advanced_publisher_task gave up waiting for the session to reach a node \
             after {}ms",
            REACH_TIMEOUT.as_millis()
        );
        return;
    }
    let publisher = match publish_burst(&session, &spec, log_line).await {
        Ok(publisher) => publisher,
        Err(e) => {
            log::warn!(
                "wz-ap-demo: ADVANCED PUBLISHER declare rejected for keyexpr='{}': {e}",
                spec.keyexpr
            );
            return;
        }
    };
    std::future::pending::<()>().await;
    drop(publisher);
}

/// The advanced publisher of `spec`, once its burst is in its cache. Its lines go to `say`.
#[cfg(feature = "advanced")]
async fn publish_burst(
    session: &Session,
    spec: &AdvancedPublishSpec,
    say: impl Fn(&str),
) -> Result<wz::zenoh_family::zenoh_ext::AdvancedPublisher<'static>, String> {
    let publisher = declare_advanced_publisher(session, spec)?;
    say(&advanced_lines::publisher_declared(spec));
    for idx in 0..spec.count {
        let payload = advanced_lines::burst_payload(spec, idx);
        match publisher.put(payload.as_bytes()).wait() {
            Ok(()) => say(&advanced_lines::put(spec, &payload)),
            Err(e) => log::warn!("wz-ap-demo: ADVANCED PUT failed: {e}"),
        }
        tokio::time::sleep(Duration::from_millis(spec.interval_ms)).await;
    }
    say(&advanced_lines::burst_complete(spec));
    Ok(publisher)
}

/// Logs the end of a get's replies, its line where it has one, when the session lets the get's
/// callback go, which it does once the get is answered in full or its time is up.
struct FinalLog(Option<String>);

impl Drop for FinalLog {
    fn drop(&mut self) {
        if let Some(line) = &self.0 {
            log::info!("{line}");
        }
    }
}

/// The attachment of `--query-attachment`, its pairs in the key-value sequence the tokio run's
/// query carries (`attachment::serialize_kv_attachment`). A build without `query-attachment` has
/// no encoder of it and says so, as the tokio run does, and the query carries none.
#[cfg(feature = "query-attachment")]
fn query_attachment(pairs: Option<&[(String, String)]>) -> Option<Vec<u8>> {
    let borrowed: Vec<(&[u8], &[u8])> = pairs?
        .iter()
        .map(|(k, v)| (k.as_bytes(), v.as_bytes()))
        .collect();
    Some(wz::runtime_tokio::attachment::serialize_kv_attachment(
        &borrowed,
    ))
}

#[cfg(not(feature = "query-attachment"))]
fn query_attachment(pairs: Option<&[(String, String)]>) -> Option<Vec<u8>> {
    if let Some(pairs) = pairs {
        log::warn!(
            "wz-ap-demo: --query-attachment={pairs:?} is INERT (built without the \
             `query-attachment` feature); the Query carries no attachment ext"
        );
    }
    None
}

/// Ask what `spec` asks once the session reaches a node, logging the replies and their end as
/// `answers` says.
async fn ask(session: Arc<Session>, spec: QueryEmitSpec, answers: ReplyConsumerSpec) {
    if !reached(&session).await {
        log::warn!(
            "wz-ap-demo: query_task gave up waiting for the session to reach a node after {}ms",
            REACH_TIMEOUT.as_millis()
        );
        return;
    }
    if let Some(ms) = spec.after_ms {
        tokio::time::sleep(Duration::from_millis(ms)).await;
        log::info!("wz-ap-demo: query_task hold elapsed after {ms}ms");
    }
    emit_query(&session, spec, &answers, log_line);
}

/// Emit the get of `spec`. A line for each reply goes to `say` where `answers` asks for them.
fn emit_query(
    session: &Session,
    spec: QueryEmitSpec,
    answers: &ReplyConsumerSpec,
    say: impl Fn(&str) + Send + Sync + 'static,
) {
    let QueryEmitSpec {
        keyexpr,
        parameters,
        attachment,
        after_ms: _,
    } = spec;
    let selector = match &parameters {
        Some(parameters) => format!("{keyexpr}?{parameters}"),
        None => keyexpr.clone(),
    };
    let final_log = FinalLog(
        answers
            .on_query_final
            .then(|| format!("wz-ap-demo: FINAL RECEIVED keyexpr='{keyexpr}'")),
    );
    let replies = answers.on_query_reply;
    let attachment_pairs = attachment.as_ref().map_or(0, Vec::len);
    let get = session
        .get(selector.as_str())
        .attachment(query_attachment(attachment.as_deref()));
    // 0 is the session's own timeout here, and to the zenoh API it is a get already out of time.
    let get = match answers.query_timeout_ms {
        0 => get,
        ms => get.timeout(Duration::from_millis(u64::from(ms))),
    };
    let asked = get
        .callback(move |reply: zenoh::query::Reply| {
            // The callback holds the log of the end, so the end is logged when it is let go.
            let _ = &final_log;
            if !replies {
                return;
            }
            match reply.result() {
                Ok(sample) => say(&format!(
                    "wz-ap-demo: REPLY RECEIVED keyexpr='{}' body=Put payload={:?}",
                    sample.key_expr(),
                    String::from_utf8_lossy(&sample.payload().to_bytes()),
                )),
                Err(error) => say(&format!(
                    "wz-ap-demo: REPLY RECEIVED body=Err payload={:?}",
                    String::from_utf8_lossy(&error.payload().to_bytes()),
                )),
            }
        })
        .wait();
    match asked {
        Ok(()) => {
            log::info!(
                "wz-ap-demo: QUERY EMITTED keyexpr='{keyexpr}' params={parameters:?} \
                 attachment_pairs={attachment_pairs}"
            )
        }
        Err(e) => log::warn!("wz-ap-demo: --query on keyexpr='{keyexpr}' was refused: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A watch's events are logged in the tokio run's words, the id the peer declared under in
    /// both lines of one entity, and a loss in a line of its own; a sync is no line. Turned red by
    /// a line whose noun or shape differs from the tokio run's, which the legs read either run by.
    #[test]
    fn a_watch_logs_its_events_in_the_tokio_runs_words() {
        let declared = DeclarationEvent::Declared {
            id: 7,
            key_expr: "demo/sub".to_owned(),
            peer: None,
            initial: false,
        };
        assert_eq!(
            observed_line(DeclarationKind::Subscriber, &declared).as_deref(),
            Some("wz-ap-demo: REMOTE SUBSCRIBER DECLARED id=7 keyexpr='demo/sub'")
        );
        assert_eq!(
            observed_line(DeclarationKind::Queryable, &declared).as_deref(),
            Some("wz-ap-demo: REMOTE QUERYABLE DECLARED id=7 keyexpr='demo/sub'")
        );
        let undeclared = DeclarationEvent::Undeclared {
            id: 7,
            key_expr: None,
            peer: None,
        };
        assert_eq!(
            observed_line(DeclarationKind::Token, &undeclared).as_deref(),
            Some("wz-ap-demo: REMOTE TOKEN UNDECLARED id=7")
        );
        assert_eq!(
            observed_line(DeclarationKind::Token, &DeclarationEvent::Lost { count: 3 }).as_deref(),
            Some("wz-ap-demo: REMOTE TOKEN EVENTS LOST count=3")
        );
        assert_eq!(
            observed_line(
                DeclarationKind::Subscriber,
                &DeclarationEvent::Synced { peer: None }
            ),
            None
        );
    }

    fn words(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| (*w).to_owned()).collect()
    }

    /// The flag asks the cooperative engine of a single-session command line and of a mesh one
    /// (`--peer`, `--client-node`), its absence the tokio one, and beside a router run-mode it is
    /// refused by that mode's name. Turned red by a router mode left out of [`OTHER_RUN_MODES`],
    /// which would run it on the tokio engine while the operator asked the cooperative one, or by
    /// a mesh mode left in it, which refuses a run the cooperative engine carries.
    #[test]
    fn the_flag_asks_the_cooperative_engine_of_the_single_run_and_the_mesh() {
        assert_eq!(
            coop_engine_flag(&words(&["--connect", "tcp/127.0.0.1:7447"])),
            Ok(false)
        );
        assert_eq!(
            coop_engine_flag(&words(&["--coop-engine", "--listen", "127.0.0.1:7447"])),
            Ok(true)
        );
        for mode in OTHER_RUN_MODES {
            let refused = coop_engine_flag(&words(&["--coop-engine", mode, "127.0.0.1:7447"]))
                .expect_err("refused beside another run-mode");
            assert!(refused.contains(mode), "{refused}");
        }
        assert_eq!(
            coop_engine_flag(&words(&[
                "--coop-engine",
                "--storage-host",
                "127.0.0.1:7447"
            ])),
            Ok(true),
            "the storage host runs on the cooperative engine"
        );
        for mesh in ["--peer", "--client-node"] {
            assert_eq!(
                coop_engine_flag(&words(&["--coop-engine", mesh, "127.0.0.1:7447"])),
                Ok(true),
                "{mesh} runs on the cooperative engine"
            );
        }
        assert_eq!(
            coop_engine_flag(&words(&["--peer", "127.0.0.1:7447"])),
            Ok(false),
            "without the flag, the other run-modes are not this module's to judge"
        );
    }

    /// The demo's scheme-less `HOST:PORT` is a tcp endpoint and a locator is kept. Turned red by
    /// a bare address passed through, which upstream's configuration refuses as no locator.
    #[test]
    fn a_scheme_less_address_is_a_tcp_locator() {
        assert_eq!(locator_of("127.0.0.1:7447"), "tcp/127.0.0.1:7447");
        assert_eq!(locator_of("[::1]:7447"), "tcp/[::1]:7447");
        assert_eq!(locator_of("udp/127.0.0.1:7447"), "udp/127.0.0.1:7447");
    }

    /// A quote, a backslash and a control character are escaped, the rest kept.
    #[test]
    fn a_text_is_written_as_a_json5_string() {
        assert_eq!(json_text("tcp/[::1]:7447"), r#""tcp/[::1]:7447""#);
        assert_eq!(json_text("a\"b\\c"), r#""a\"b\\c""#);
        let control = json_text("\n");
        assert!(
            !control.contains('\n') && control.ends_with("000a\""),
            "{control}"
        );
        assert_eq!(json_list(&["a", "b"]), r#"["a", "b"]"#);
        assert_eq!(json_list(&[]), "[]");
    }

    fn read(config: &Config, key: &str) -> String {
        config
            .get_json(key)
            .unwrap_or_else(|e| panic!("{key}: {e}"))
    }

    /// An acceptor is a peer listening on its endpoint and dialling none, a dialler a client of
    /// its endpoints, each named by the node id and scouting for nobody; the build's lease and
    /// batch size and an unstated timestamping write nothing. Turned red by a role mapped to the
    /// other mode, an endpoint written to the other list, or a member written where the arguments
    /// stated nothing.
    #[test]
    fn the_configuration_carries_the_role_its_endpoints_and_the_node_id() {
        let zid = [0x01, 0x02, 0x03, 0x04];
        let tuning = TransportTuning::default();
        let listen = config_of(
            Endpoints::Listen("tcp/127.0.0.1:7447"),
            RoleAsks::default(),
            None,
            ConnectPhase::default(),
            &zid,
            &tuning,
            None,
        )
        .expect("configures");
        assert_eq!(read(&listen, "mode"), r#""peer""#);
        assert_eq!(
            read(&listen, "listen/endpoints"),
            r#"["tcp/127.0.0.1:7447"]"#
        );
        assert_eq!(read(&listen, "connect/endpoints"), "[]");
        assert_eq!(read(&listen, "scouting/multicast/enabled"), "false");
        let id = ZenohId::try_from(&zid[..]).expect("an id").to_string();
        assert_eq!(read(&listen, "id"), json_text(&id));
        let default = Config::default();
        for key in [
            "transport/link/tx/lease",
            "transport/link/tx/batch_size",
            "timestamping/enabled",
        ] {
            assert_eq!(read(&listen, key), read(&default, key), "{key}");
        }

        let connect = ["10.0.0.1:7447".to_owned(), "tcp/10.0.0.2:7447".to_owned()];
        let dial = config_of(
            Endpoints::Connect(&connect),
            RoleAsks::default(),
            None,
            ConnectPhase::default(),
            &zid,
            &tuning,
            None,
        )
        .expect("configures");
        assert_eq!(read(&dial, "mode"), r#""client""#);
        assert_eq!(
            read(&dial, "connect/endpoints"),
            r#"["tcp/10.0.0.1:7447","tcp/10.0.0.2:7447"]"#
        );
        assert_eq!(read(&dial, "listen/endpoints"), "[]");
    }

    /// A lease, a batch size and a timestamping the arguments stated reach the configuration,
    /// and a tuning that differs in those two alone is one this run carries. Turned red by one of
    /// them left out or written under another key.
    #[test]
    fn a_stated_lease_batch_size_and_timestamping_are_written() {
        let tuning = TransportTuning {
            lease_ms: 3_000,
            batch_size: 2_048,
            ..TransportTuning::default()
        };
        let config = config_of(
            Endpoints::Listen("tcp/127.0.0.1:7447"),
            RoleAsks::default(),
            None,
            ConnectPhase::default(),
            &[0x0a],
            &tuning,
            Some(true),
        )
        .expect("configures");
        assert_eq!(read(&config, "transport/link/tx/lease"), "3000");
        assert_eq!(read(&config, "transport/link/tx/batch_size"), "2048");
        assert_eq!(read(&config, "timestamping/enabled"), "true");
        assert!(tuning_is_carried(&tuning));
    }

    /// A listener names each locator its ports got as the tokio run names its address, without
    /// a locator's metadata, and the endpoint as written when it lists none. Turned red by the
    /// endpoint printed while locators are listed, which would name port 0 where one was chosen.
    #[test]
    fn a_listener_names_where_it_is_reached_as_the_tokio_run_does() {
        let got = [
            "tcp/127.0.0.1:41234".to_owned(),
            "udp/192.0.2.7:41235?iface=lo".to_owned(),
        ];
        assert_eq!(
            listening_lines(&got, "127.0.0.1:0"),
            [
                "wz accept: listening on 127.0.0.1:41234 (tcp)",
                "wz accept: listening on 192.0.2.7:41235 (udp)",
            ]
        );
        assert_eq!(
            listening_lines(&[], "0.0.0.0:7447"),
            ["wz accept: listening on 0.0.0.0:7447 (tcp)"]
        );
    }

    /// A node id that is no zenoh id is refused, not replaced.
    #[test]
    fn a_node_id_that_is_no_zenoh_id_is_refused() {
        let tuning = TransportTuning::default();
        let Err(refused) = config_of(
            Endpoints::Listen("tcp/127.0.0.1:7447"),
            RoleAsks::default(),
            None,
            ConnectPhase::default(),
            &[0u8; 17],
            &tuning,
            None,
        ) else {
            panic!("a 17-byte id is refused");
        };
        assert!(refused.to_string().contains("--zid"), "{refused}");
    }

    /// A dialler that asks a namespace, compression, and either transport mode.
    fn dialler(namespace: Option<&str>, qos: bool, lowlatency: bool, compression: bool) -> Role {
        Role::Initiator {
            connect: vec!["tcp/127.0.0.1:7447".to_owned()],
            reconnect: false,
            tls_ca: None,
            tls_connect: crate::args::TlsConnectIdentity::default(),
            quic_ca: None,
            namespace: namespace.map(str::to_owned),
            qos,
            lowlatency,
            compression,
            shm: false,
            rescout: None,
            south_partition: wz::runtime_tokio::region_partition::SouthPartition::Auto,
        }
    }

    /// The partition a dialler states reaches `gateway/south` as the reader of the key reads it
    /// back, and one that states none keeps upstream's block. Turned red by the flag not read
    /// into `RoleAsks`, or written under another key.
    #[cfg(feature = "zenoh-config")]
    #[test]
    fn a_diallers_partition_reaches_the_configuration() {
        let connect = ["tcp/127.0.0.1:7447".to_owned()];
        let south = |role: &Role| {
            let config = config_of(
                Endpoints::Connect(&connect),
                RoleAsks::of(role, None, None).expect("asks"),
                None,
                ConnectPhase::default(),
                &[0x12],
                &TransportTuning::default(),
                None,
            )
            .expect("configures");
            let gateway = wz::runtime_tokio::json5::parse(&read(&config, "gateway"));
            let gateway = gateway.expect("a JSON value");
            wz::runtime_tokio::zenoh_config::gateway_south_of(gateway.get("south").expect("a key"))
                .expect("a partition")
        };
        assert_eq!(
            south(&dialler(None, false, false, false)),
            SouthPartition::Auto
        );

        let kept =
            wz::runtime_tokio::json5::parse(r#"[{ filters: [{ region_names: ["cell"] }] }]"#);
        let kept = wz::runtime_tokio::zenoh_config::gateway_south_of(&kept.expect("JSON5"))
            .expect("a partition");
        let mut parted = dialler(None, false, false, false);
        if let Role::Initiator {
            south_partition, ..
        } = &mut parted
        {
            south_partition.clone_from(&kept);
        }
        assert_eq!(south(&parted), kept);
    }

    /// The aggregates of each side reach the list of that side, and a side that names none keeps
    /// upstream's. Turned red by a side dropped, or written under the other's key.
    #[test]
    fn the_aggregates_of_each_side_reach_its_own_list() {
        let lists = |subscribers: &[&str], publishers: &[&str]| {
            let texts = |keys: &[&str]| keys.iter().map(|k| (*k).to_owned()).collect();
            let aggregation = DeclarationAggregation::new(texts(subscribers), texts(publishers))
                .expect("key expressions");
            let config = config_of(
                Endpoints::Listen("tcp/127.0.0.1:7447"),
                RoleAsks {
                    aggregation: Some(&aggregation),
                    ..RoleAsks::default()
                },
                None,
                ConnectPhase::default(),
                &[0x13],
                &TransportTuning::default(),
                None,
            )
            .expect("configures");
            [
                read(&config, "aggregation/subscribers"),
                read(&config, "aggregation/publishers"),
            ]
        };
        assert_eq!(lists(&["demo/a/**"], &[]), [r#"["demo/a/**"]"#, "[]"]);
        assert_eq!(
            lists(&[], &["demo/b/**", "demo/c"]),
            ["[]", r#"["demo/b/**","demo/c"]"#]
        );
    }

    /// A listener that answers what its dialler offers, `shm` its `--shm`.
    fn listener_with(shm: bool) -> Role {
        Role::Acceptor {
            listen: "tcp/127.0.0.1:7447".to_owned(),
            tls_cert: None,
            tls_key: None,
            quic_cert: None,
            quic_key: None,
            shm,
        }
    }

    /// `--shm` is carried on either role and states
    /// `transport/shared_memory/enabled`; without it the key is stated off, as the tokio run
    /// neither offers nor answers shared memory then, where upstream's default would. Turned red
    /// by the flag not read into `RoleAsks`, or by the key left to upstream's default when the
    /// flag is not given.
    #[test]
    fn shared_memory_is_carried_on_either_role_and_stated_either_way() {
        let mut dialling = dialler(None, false, false, false);
        if let Role::Initiator { shm, .. } = &mut dialling {
            *shm = true;
        }
        let connect = ["tcp/127.0.0.1:7447".to_owned()];
        for (role, endpoints) in [
            (listener_with(true), Endpoints::Listen("tcp/127.0.0.1:7447")),
            (dialling, Endpoints::Connect(&connect)),
        ] {
            let asks = RoleAsks::of(&role, None, None).expect("asks");
            assert!(asks.shared_memory);
            let config = config_of(
                endpoints,
                asks,
                None,
                ConnectPhase::default(),
                &[0x10],
                &TransportTuning::default(),
                None,
            )
            .expect("configures");
            assert_eq!(read(&config, "transport/shared_memory/enabled"), "true");
        }

        for role in [listener_with(false), dialler(None, false, false, false)] {
            let asks = RoleAsks::of(&role, None, None).expect("asks");
            assert!(!asks.shared_memory);
            let config = config_of(
                Endpoints::Connect(&connect),
                asks,
                None,
                ConnectPhase::default(),
                &[0x11],
                &TransportTuning::default(),
                None,
            )
            .expect("configures");
            assert_eq!(read(&config, "transport/shared_memory/enabled"), "false");
        }
    }

    /// The admin space a run hosts (`--config-queryable`) is enabled in its configuration under
    /// the permits the flags state, with the metadata it serves; a run that hosts none keeps
    /// upstream's block. Turned red by a permit written under another key or dropped, by the
    /// metadata not written, or by an admin space stated for a run that hosts none.
    #[test]
    fn the_admin_space_a_run_hosts_is_stated_in_its_configuration() {
        let metadata = wz::runtime_tokio::json5::parse("{ name: 'node-a' }").expect("JSON5");
        let spec = SessionAdminSpec {
            read: false,
            write: true,
            metadata: Some(metadata),
        };
        let connect = ["tcp/127.0.0.1:7447".to_owned()];
        let hosting = |admin: Option<&SessionAdminSpec>| {
            config_of(
                Endpoints::Connect(&connect),
                RoleAsks::default(),
                admin,
                ConnectPhase::default(),
                &[0x12],
                &TransportTuning::default(),
                None,
            )
            .expect("configures")
        };
        let config = hosting(Some(&spec));
        assert_eq!(read(&config, "adminspace/enabled"), "true");
        assert_eq!(read(&config, "adminspace/permissions/read"), "false");
        assert_eq!(read(&config, "adminspace/permissions/write"), "true");
        assert_eq!(read(&config, "metadata"), r#"{"name":"node-a"}"#);

        let unhosted = hosting(None);
        let default = Config::default();
        for key in [
            "adminspace/enabled",
            "adminspace/permissions/read",
            "adminspace/permissions/write",
            "metadata",
        ] {
            assert_eq!(read(&unhosted, key), read(&default, key), "{key}");
        }
    }

    /// A client that answers Scouts states multicast scouting on and answered, on the group, the
    /// interface and the hop limit its flags name, and none of them where it names none; a run
    /// that answers none states scouting off. Turned red by `--scout-listen` refused again, by
    /// the answering socket not read into `RoleAsks`, or by a flag written under another key.
    #[test]
    fn a_client_that_answers_scouts_states_the_socket_it_answers_on() {
        let role = dialler(None, false, false, false);
        let zid = [0x01, 0x02, 0x03, 0x04];
        let tuning = TransportTuning::default();
        let configured = |answers: Option<&ScoutSocketArgs>| {
            config_of(
                Endpoints::Connect(&["tcp/127.0.0.1:7447".to_owned()]),
                RoleAsks::of(&role, answers, None).expect("asks"),
                None,
                ConnectPhase::default(),
                &zid,
                &tuning,
                None,
            )
            .expect("configures")
        };
        let named = ScoutSocketArgs {
            address: Some("239.255.0.7:7999".parse().expect("an address")),
            interface: Some("lo".to_owned()),
            ttl: Some(3),
        };
        let config = configured(Some(&named));
        assert_eq!(read(&config, "scouting/multicast/enabled"), "true");
        assert_eq!(read(&config, "scouting/multicast/listen"), "true");
        assert_eq!(
            read(&config, "scouting/multicast/address"),
            r#""239.255.0.7:7999""#
        );
        assert_eq!(read(&config, "scouting/multicast/interface"), r#""lo""#);
        assert_eq!(read(&config, "scouting/multicast/ttl"), "3");

        let unnamed = configured(Some(&ScoutSocketArgs::default()));
        assert_eq!(read(&unnamed, "scouting/multicast/enabled"), "true");
        let default = Config::default();
        for key in [
            "scouting/multicast/address",
            "scouting/multicast/interface",
            "scouting/multicast/ttl",
        ] {
            assert_eq!(read(&unnamed, key), read(&default, key), "{key}");
        }

        let silent = configured(None);
        assert_eq!(read(&silent, "scouting/multicast/enabled"), "false");
    }

    /// A client that looks its node up (`--scout`) states no endpoint and scouting on, without
    /// answering Scouts, on the socket its flags name, for the time `--scout-timeout-ms` names;
    /// with `--reconnect` it states wz's `lookup-after-loss` on, and without it states nothing of
    /// it, keeping upstream's client, which does not look again. Turned red by a lookup's scouting
    /// left off, its timeout or its socket not written, or the policy stated without
    /// `--reconnect`.
    #[test]
    fn a_client_that_looks_its_node_up_states_its_scouting() {
        let role = dialler(None, false, false, false);
        let zid = [0x01, 0x02, 0x03, 0x04];
        let tuning = TransportTuning::default();
        let lookup = |again: bool| Lookup {
            socket: ScoutSocketArgs {
                address: Some("239.255.0.9:7998".parse().expect("an address")),
                interface: Some("lo".to_owned()),
                ttl: None,
            },
            timeout_ms: 1_500,
            again,
        };
        let configured = |lookup: &Lookup| {
            config_of(
                Endpoints::Connect(&[]),
                RoleAsks::of(&role, None, Some(lookup)).expect("asks"),
                None,
                ConnectPhase::default(),
                &zid,
                &tuning,
                None,
            )
            .expect("configures")
        };
        let once = configured(&lookup(false));
        assert_eq!(read(&once, "mode"), r#""client""#);
        assert_eq!(read(&once, "connect/endpoints"), "[]");
        assert_eq!(read(&once, "scouting/multicast/enabled"), "true");
        assert_eq!(read(&once, "scouting/multicast/listen"), "false");
        assert_eq!(
            read(&once, "scouting/multicast/address"),
            r#""239.255.0.9:7998""#
        );
        assert_eq!(read(&once, "scouting/multicast/interface"), r#""lo""#);
        assert_eq!(read(&once, "scouting/timeout"), "1500");
        assert!(
            once.get_json("zext/policies/lookup-after-loss").is_err(),
            "upstream's client does not look again"
        );

        let again = configured(&lookup(true));
        assert_eq!(read(&again, "zext/policies/lookup-after-loss"), r#""on""#);
    }

    /// A build with the demo's `session-extshm` carries the zenoh crate's shared memory, so the
    /// cooperative run's `--shm` offers what it states. Turned red by the key that leaves out the
    /// facade's `zenoh-shared-memory`.
    #[test]
    fn a_shared_memory_build_carries_the_zenoh_crates() {
        let on = zenoh::FEATURES
            .split_whitespace()
            .any(|word| word == "zenoh/shared-memory");
        assert_eq!(on, cfg!(feature = "session-extshm"), "{}", zenoh::FEATURES);
    }

    /// A dialler's configuration states its namespace, its compression and both transport modes,
    /// QoS off where `--qos` was not given, as the tokio run offers none then; a listener's states
    /// none of them and keeps upstream's. Turned red by QoS left to upstream's default for a
    /// dialler, by a flag written under another key, or by a listener given a dialler's members.
    #[test]
    fn a_diallers_transport_is_written_and_a_listener_keeps_upstreams() {
        let zid = [0x0b];
        let tuning = TransportTuning::default();
        let connect = ["tcp/127.0.0.1:7447".to_owned()];
        let asked = dialler(Some("site/a"), false, true, true);
        let dial = DialTransport::of(&asked);
        assert_eq!(
            dial,
            Some(DialTransport {
                namespace: Some("site/a"),
                qos: false,
                lowlatency: true,
                compression: true,
            })
        );
        let config = config_of(
            Endpoints::Connect(&connect),
            RoleAsks {
                dial,
                ..RoleAsks::default()
            },
            None,
            ConnectPhase::default(),
            &zid,
            &tuning,
            None,
        )
        .expect("configures");
        assert_eq!(read(&config, "namespace"), r#""site/a""#);
        assert_eq!(read(&config, "transport/unicast/qos/enabled"), "false");
        assert_eq!(read(&config, "transport/unicast/lowlatency"), "true");
        assert_eq!(
            read(&config, "transport/unicast/compression/enabled"),
            "true"
        );

        let qos = dialler(None, true, false, false);
        let config = config_of(
            Endpoints::Connect(&connect),
            RoleAsks {
                dial: DialTransport::of(&qos),
                ..RoleAsks::default()
            },
            None,
            ConnectPhase::default(),
            &zid,
            &tuning,
            None,
        )
        .expect("configures");
        assert_eq!(read(&config, "transport/unicast/qos/enabled"), "true");
        assert_eq!(read(&config, "transport/unicast/lowlatency"), "false");
        assert_eq!(
            read(&config, "transport/unicast/compression/enabled"),
            "false"
        );
        assert_eq!(
            read(&config, "namespace"),
            read(&Config::default(), "namespace")
        );

        let listener = Role::Acceptor {
            listen: "tcp/127.0.0.1:7447".to_owned(),
            tls_cert: None,
            tls_key: None,
            quic_cert: None,
            quic_key: None,
            shm: false,
        };
        assert_eq!(DialTransport::of(&listener), None);
        let config = config_of(
            Endpoints::Listen("tcp/127.0.0.1:7447"),
            RoleAsks {
                dial: DialTransport::of(&listener),
                ..RoleAsks::default()
            },
            None,
            ConnectPhase::default(),
            &zid,
            &tuning,
            None,
        )
        .expect("configures");
        let default = Config::default();
        for key in [
            "namespace",
            "transport/unicast/qos/enabled",
            "transport/unicast/lowlatency",
            "transport/unicast/compression/enabled",
        ] {
            assert_eq!(read(&config, key), read(&default, key), "{key}");
        }
    }

    /// A namespace that is no key expression without wildcards is refused by the configuration,
    /// as `--zid` is, not dropped. Turned red by a namespace written past a refusal.
    #[test]
    fn a_namespace_that_is_no_key_is_refused() {
        let asked = dialler(Some("a/*"), false, false, false);
        let connect = ["tcp/127.0.0.1:7447".to_owned()];
        let Err(refused) = config_of(
            Endpoints::Connect(&connect),
            RoleAsks {
                dial: DialTransport::of(&asked),
                ..RoleAsks::default()
            },
            None,
            ConnectPhase::default(),
            &[0x0c],
            &TransportTuning::default(),
            None,
        ) else {
            panic!("a wildcard namespace is refused");
        };
        assert!(refused.to_string().contains("namespace"), "{refused}");
    }

    fn listener(tls: (Option<&str>, Option<&str>), quic: (Option<&str>, Option<&str>)) -> Role {
        Role::Acceptor {
            listen: "tls/127.0.0.1:7447".to_owned(),
            tls_cert: tls.0.map(str::to_owned),
            tls_key: tls.1.map(str::to_owned),
            quic_cert: quic.0.map(str::to_owned),
            quic_key: quic.1.map(str::to_owned),
            shm: false,
        }
    }

    /// A listener's certificate and key, named by its TLS flags or by its QUIC ones, are the
    /// block's listener half. Turned red by a QUIC flag dropped, or by a key written as the
    /// certificate.
    #[test]
    fn a_listeners_material_is_the_blocks_listener_half() {
        let tls = listener((Some("c.pem"), Some("k.pem")), (None, None));
        let material = LinkMaterial::of(&tls).expect("one of each");
        assert_eq!(material.listen_certificate, Some("c.pem"));
        assert_eq!(material.listen_private_key, Some("k.pem"));
        assert_eq!(material.root_ca_certificate, None);
        assert_eq!(material.connect_certificate, None);

        let quic = listener((None, None), (Some("qc.pem"), Some("qk.pem")));
        let material = LinkMaterial::of(&quic).expect("one of each");
        assert_eq!(material.listen_certificate, Some("qc.pem"));
        assert_eq!(material.listen_private_key, Some("qk.pem"));

        let same = listener((Some("c.pem"), None), (Some("c.pem"), None));
        assert_eq!(
            LinkMaterial::of(&same)
                .expect("one file")
                .listen_certificate,
            Some("c.pem")
        );
    }

    /// A TLS flag and its QUIC twin that name two files are refused by both names, since the
    /// one block would hold one of them. Turned red by either file taken silently.
    #[test]
    fn two_files_for_one_key_of_the_block_are_refused() {
        let two = listener((Some("a.pem"), None), (Some("b.pem"), None));
        let refused = LinkMaterial::of(&two).expect_err("two certificates");
        assert_eq!(refused.kind(), io::ErrorKind::InvalidInput);
        let text = refused.to_string();
        assert!(
            text.contains("--tls-cert") && text.contains("--quic-cert"),
            "{text}"
        );

        let mut dial = dialler(None, false, false, false);
        if let Role::Initiator {
            tls_ca, quic_ca, ..
        } = &mut dial
        {
            *tls_ca = Some("a.pem".to_owned());
            *quic_ca = Some("b.pem".to_owned());
        }
        let text = LinkMaterial::of(&dial).expect_err("two roots").to_string();
        assert!(
            text.contains("--tls-ca") && text.contains("--quic-ca"),
            "{text}"
        );
    }

    /// A dialler's root and its own certificate reach the block under upstream's keys, and a
    /// material nobody named keeps upstream's. Turned red by a member written under another key,
    /// or by an unnamed one written at all.
    #[test]
    fn a_diallers_material_reaches_the_block() {
        let mut dial = dialler(None, false, false, false);
        if let Role::Initiator {
            quic_ca,
            tls_connect,
            ..
        } = &mut dial
        {
            *quic_ca = Some("root.pem".to_owned());
            tls_connect.cert = Some("me.pem".to_owned());
            #[cfg(feature = "tls")]
            {
                tls_connect.key = Some("me.key".to_owned());
            }
        }
        let material = LinkMaterial::of(&dial).expect("one of each");
        assert_eq!(material.root_ca_certificate, Some("root.pem"));
        assert_eq!(material.connect_certificate, Some("me.pem"));
        #[cfg(feature = "tls")]
        assert_eq!(material.connect_private_key, Some("me.key"));
        #[cfg(not(feature = "tls"))]
        assert_eq!(material.connect_private_key, None);

        let connect = ["tls/127.0.0.1:7447".to_owned()];
        let config = config_of(
            Endpoints::Connect(&connect),
            RoleAsks {
                material,
                ..RoleAsks::default()
            },
            None,
            ConnectPhase::default(),
            &[0x0d],
            &TransportTuning::default(),
            None,
        )
        .expect("configures");
        assert_eq!(
            read(&config, "transport/link/tls/root_ca_certificate"),
            r#""root.pem""#
        );
        assert_eq!(
            read(&config, "transport/link/tls/connect_certificate"),
            r#""me.pem""#
        );
        let default = Config::default();
        for key in [
            "transport/link/tls/listen_certificate",
            "transport/link/tls/listen_private_key",
        ] {
            assert_eq!(read(&config, key), read(&default, key), "{key}");
        }
    }

    /// A build with the demo's `tls` or `quic` carries the zenoh crate's link of the scheme, so
    /// the cooperative run can open the endpoint whose material it writes. Turned red by the key
    /// that leaves out the facade's `zenoh-transport-tls` or `zenoh-transport-quic`.
    #[test]
    fn a_tls_or_quic_build_carries_the_zenoh_crates_link() {
        let on = |feature: &str| {
            zenoh::FEATURES
                .split_whitespace()
                .any(|word| word == feature)
        };
        assert_eq!(
            on("zenoh/transport_tls"),
            cfg!(feature = "tls"),
            "{}",
            zenoh::FEATURES
        );
        assert_eq!(
            on("zenoh/transport_quic"),
            cfg!(feature = "quic"),
            "{}",
            zenoh::FEATURES
        );
    }

    /// The tuning the configuration carries is written under the keys the `--config` expansion
    /// reads, each where it is not the build's, and a tuning that differs in those alone is one
    /// the run carries. Turned red by a key misspelt, by a value written in the flag's unit where
    /// the document's differs, or by a carried member left out of `tuning_is_carried`.
    #[test]
    fn the_carried_tuning_is_written_where_it_is_not_the_builds() {
        let build = TransportTuning::default();
        assert!(tuning_members(&build).is_empty());
        let mut tuning = build.clone();
        tuning.sn_resolution = wz::runtime_tokio::policy::SnResolution::Bits16;
        tuning.open_timeout = build.open_timeout + Duration::from_millis(1_500);
        tuning.link_rx.max_message_size = build.link_rx.max_message_size / 2;
        tuning.link_rx.buffer_size = build.link_rx.buffer_size * 2;
        tuning.tx_queue.sizes[0] = build.tx_queue.sizes[0] + 1;
        tuning.tx_queue.wait_before_drop_us = build.tx_queue.wait_before_drop_us + 7;
        tuning.tx_queue.wait_before_close_us = build.tx_queue.wait_before_close_us + 9;
        tuning.tx_queue.batching = !build.tx_queue.batching;
        tuning.tx_queue.batching_time_limit_us = 2_500;
        assert!(tuning_is_carried(&tuning));

        let config = config_of(
            Endpoints::Listen("tcp/127.0.0.1:7447"),
            RoleAsks::default(),
            None,
            ConnectPhase::default(),
            &[0x0e],
            &tuning,
            None,
        )
        .expect("configures");
        assert_eq!(
            read(&config, "transport/link/tx/sequence_number_resolution"),
            r#""16bit""#
        );
        assert_eq!(
            read(&config, "transport/unicast/open_timeout"),
            tuning.open_timeout.as_millis().to_string()
        );
        assert_eq!(
            read(&config, "transport/link/rx/max_message_size"),
            tuning.link_rx.max_message_size.to_string()
        );
        assert_eq!(
            read(&config, "transport/link/rx/buffer_size"),
            tuning.link_rx.buffer_size.to_string()
        );
        assert_eq!(
            read(&config, "transport/link/tx/queue/size/control"),
            tuning.tx_queue.sizes[0].to_string()
        );
        assert_eq!(
            read(
                &config,
                "transport/link/tx/queue/congestion_control/drop/wait_before_drop"
            ),
            tuning.tx_queue.wait_before_drop_us.to_string()
        );
        assert_eq!(
            read(
                &config,
                "transport/link/tx/queue/congestion_control/block/wait_before_close"
            ),
            tuning.tx_queue.wait_before_close_us.to_string()
        );
        assert_eq!(
            read(&config, "transport/link/tx/queue/batching/enabled"),
            tuning.tx_queue.batching.to_string()
        );
        assert_eq!(
            read(&config, "transport/link/tx/queue/batching/time_limit"),
            "3"
        );
    }

    /// A tuning that differs in what the configuration does not carry is refused. Turned red by a
    /// `tuning_is_carried` that compares the carried members alone.
    #[test]
    fn a_tuning_the_configuration_does_not_carry_is_refused() {
        let build = TransportTuning::default();
        let mut tuning = build.clone();
        tuning.tx_queue.expiry_keeps_session = !build.tx_queue.expiry_keeps_session;
        assert!(!tuning_is_carried(&tuning));
    }

    /// A stated retry schedule and connect budget reach `connect/`, and unstated ones keep
    /// upstream's. Turned red by either written under another key or with another value.
    #[test]
    fn a_stated_connect_phase_reaches_the_configuration() {
        let connect = ConnectPhase {
            retry: Some(wz::runtime_tokio::retry_period::RetryPolicy {
                period_init_ms: 500,
                period_max_ms: 4_000,
                period_increase_factor: 1.5,
            }),
            timeout: Some(wz::runtime_tokio::startup_phase::PhaseBudget::from_ms(
                2_500,
            )),
        };
        let endpoints = ["tcp/127.0.0.1:7447".to_owned()];
        let config = config_of(
            Endpoints::Connect(&endpoints),
            RoleAsks::default(),
            None,
            connect,
            &[0x0f],
            &TransportTuning::default(),
            None,
        )
        .expect("configures");
        assert_eq!(read(&config, "connect/timeout_ms"), "2500");
        let mut stated = Config::default();
        stated
            .insert_json5(
                "connect/retry",
                "{ period_init_ms: 500, period_max_ms: 4000, period_increase_factor: 1.5 }",
            )
            .expect("a retry schedule");
        assert_eq!(
            read(&config, "connect/retry"),
            read(&stated, "connect/retry")
        );
        assert_ne!(
            read(&config, "connect/retry"),
            read(&Config::default(), "connect/retry")
        );

        let unstated = config_of(
            Endpoints::Connect(&endpoints),
            RoleAsks::default(),
            None,
            ConnectPhase::default(),
            &[0x0f],
            &TransportTuning::default(),
            None,
        )
        .expect("configures");
        let default = Config::default();
        for key in ["connect/timeout_ms", "connect/retry"] {
            assert_eq!(read(&unstated, key), read(&default, key), "{key}");
        }
    }

    /// The run's queue leaves are the reader's, at the same wire bytes. Turned red by a leaf
    /// renamed or two leaves swapped in either table.
    #[cfg(feature = "zenoh-config")]
    #[test]
    fn the_queue_leaves_are_the_readers() {
        for (key, _, byte) in wz::runtime_tokio::zenoh_config::TX_QUEUE_SIZE_KEYS {
            assert_eq!(QUEUE_SIZE_KEYS[usize::from(byte)], key);
        }
    }

    /// Every queue leaf is one the configuration knows. Turned red by a leaf it refuses.
    #[test]
    fn every_queue_leaf_is_a_key_of_the_configuration() {
        let config = Config::default();
        for key in QUEUE_SIZE_KEYS {
            config
                .get_json(key)
                .unwrap_or_else(|e| panic!("{key}: {e}"));
        }
    }

    fn publisher(declare_id: Option<u16>, batch: bool, matching: bool) -> PublisherSpec {
        PublisherSpec {
            keyexpr: "demo/entities".to_owned(),
            operation: PushOperation::Delete,
            declare_id,
            publish_after_ms: None,
            batch,
            matching_log: matching,
            matching_poll: matching,
        }
    }

    /// Of the publisher's flags the run refuses the id of a declaration and a batch, which the
    /// zenoh API has no counterpart of, and carries the matching it watches. Turned red by a
    /// matching flag refused again, or by either tokio door let through.
    #[test]
    fn a_publisher_refuses_only_the_tokio_sessions_doors() {
        assert!(publisher_refused(&publisher(None, false, true)).is_empty());
        assert_eq!(
            publisher_refused(&publisher(Some(7), true, true)),
            ["--declare-id", "--batch"]
        );
    }

    /// The late subscriber's trigger hands over the key of the first Put and of no other. Turned
    /// red by a trigger that fires on a later Put in place of the first.
    #[test]
    fn the_late_trigger_fires_once_with_the_first_put() {
        let (trigger, mut triggered) = tokio::sync::oneshot::channel();
        let late = LateTrigger::new("demo/late/**".to_owned(), trigger);
        late.fire("demo/token/a".to_owned());
        late.fire("demo/token/b".to_owned());
        assert_eq!(triggered.try_recv().as_deref(), Ok("demo/token/a"));
    }

    /// The attachment is the key-value sequence the tokio run's query carries, and no attachment is
    /// none. Turned red by a second encoder that drifts from it.
    #[cfg(feature = "query-attachment")]
    #[test]
    fn the_query_attachment_is_the_tokio_runs_sequence() {
        let pairs = [
            ("k".to_owned(), "v".to_owned()),
            ("x".to_owned(), String::new()),
        ];
        assert_eq!(
            query_attachment(Some(&pairs)),
            Some(wz::runtime_tokio::attachment::serialize_kv_attachment(&[
                (b"k", b"v"),
                (b"x", b""),
            ]))
        );
        assert_eq!(query_attachment(None), None);
    }

    /// A build without `query-attachment` has no encoder of the sequence, so the query carries
    /// none. Turned red by an attachment written without it.
    #[cfg(not(feature = "query-attachment"))]
    #[test]
    fn a_build_without_the_attachment_plane_attaches_nothing() {
        let pairs = [("k".to_owned(), "v".to_owned())];
        assert_eq!(query_attachment(Some(&pairs)), None);
    }

    /// What two sessions of a run do once they reached each other, asked in a simulated world: no
    /// socket and no clock of the host's.
    mod met {
        use super::*;
        use std::cell::RefCell;
        use wz_runtime_tokio_test_support::seeds::each_seed;
        use zenoh::test_support::{Node, World};

        /// A listening peer of the run and a client that dialled it, each opened from the
        /// configuration the run makes, once they reached each other.
        fn listener_and_dialler(world: &Arc<World>) -> [Node; 2] {
            let locator = World::locator(0);
            let connect = [locator.clone()];
            [
                (Endpoints::Listen(&locator), 0x31),
                (Endpoints::Connect(&connect), 0x32),
            ]
            .map(|(endpoints, zid)| opened(world, endpoints, zid))
        }

        /// The run's session at `endpoints`, once `world` has nothing left to do.
        fn opened(world: &Arc<World>, endpoints: Endpoints<'_>, zid: u8) -> Node {
            let config = config_of(
                endpoints,
                RoleAsks::default(),
                None,
                ConnectPhase::default(),
                &[zid],
                &TransportTuning::default(),
                None,
            )
            .expect("configures");
            let node = world.open(config).expect("opens");
            world.turns_to_rest();
            node
        }

        /// A listener is at a node once a client dialled it, which is what its burst waits for.
        #[test]
        fn a_listener_reaches_a_node_once_it_is_dialled() {
            each_seed(|seed| {
                let world = World::seeded(seed);
                let locator = World::locator(0);
                let listener = opened(&world, Endpoints::Listen(&locator), 0x31);
                assert!(!reaches_a_node(&listener), "it stands alone");
                let connect = [locator.clone()];
                let _dialler = opened(&world, Endpoints::Connect(&connect), 0x32);
                assert!(reaches_a_node(&listener));
            });
        }

        /// A publisher puts five samples into a cache three deep, and a client that opens after
        /// the burst and asks for three samples of history prints exactly the three the cache
        /// kept, the newest last: nothing but the cache can have delivered them. Turned red by a
        /// `--cache-max` or a `--history-max` that does not reach zenoh-ext, or a subscriber that
        /// asks no history.
        #[cfg(feature = "advanced")]
        #[test]
        fn a_late_advanced_subscriber_is_given_the_cached_history() {
            use std::sync::Mutex;

            let spec = AdvancedPublishSpec {
                keyexpr: "demo/adv/one".to_owned(),
                value: "hi".to_owned(),
                count: 5,
                cache_max: Some(3),
                interval_ms: 20,
                heartbeat_ms: None,
            };
            let asked = SubscriberAsked {
                history_max: Some(3),
                history_max_age: None,
                recovery: false,
                recovery_heartbeat: false,
                recovery_periodic_ms: None,
            };
            // The time between the puts of a burst is this runtime's, and stands still.
            let burst_time = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .start_paused(true)
                .build()
                .expect("a runtime of this thread");
            each_seed(|seed| {
                let world = World::seeded(seed);
                let [listener, _dialler] = listener_and_dialler(&world);
                let said = RefCell::new(Vec::new());
                let _publisher = burst_time
                    .block_on(publish_burst(&listener, &spec, |line| {
                        said.borrow_mut().push(line.to_owned());
                    }))
                    .expect("declares");
                world.turns_to_rest();
                let put = |idx| {
                    format!(
                        "wz-ap-demo: ADVANCED PUT keyexpr='demo/adv/one' payload='[   {idx}] hi'"
                    )
                };
                let mut expected = vec![
                    "wz-ap-demo: DECLARED ADVANCED PUBLISHER keyexpr='demo/adv/one' \
                     cache_max=Some(3) count=5 heartbeat_ms=None"
                        .to_owned(),
                ];
                expected.extend((0..5).map(put));
                expected.push(
                    "wz-ap-demo: ADVANCED BURST COMPLETE keyexpr='demo/adv/one' count=5; cache \
                     now serving"
                        .to_owned(),
                );
                assert_eq!(*said.borrow(), expected);

                let connect = [World::locator(0)];
                let late = opened(&world, Endpoints::Connect(&connect), 0x33);
                let heard = Arc::new(Mutex::new(Vec::new()));
                let hears = Arc::clone(&heard);
                let _held =
                    declare_advanced_subscriber(&late, "demo/adv/one", &asked, move |line| {
                        hears
                            .lock()
                            .expect("no line was half said")
                            .push(line.to_owned());
                    })
                    .expect("declares");
                world.turns_to_rest();
                let sample = |idx| {
                    format!(
                        "wz-ap-demo: ADVANCED SAMPLE filter='demo/adv/one' \
                         keyexpr='demo/adv/one' payload='[   {idx}] hi'"
                    )
                };
                let mut expected = vec![
                    "wz-ap-demo: DECLARED ADVANCED SUBSCRIBER keyexpr='demo/adv/one' \
                     history_max=Some(3) history_max_age=None recovery=false \
                     recovery_heartbeat=false recovery_periodic_ms=None \
                     heartbeat_channel_live=false"
                        .to_owned(),
                ];
                expected.extend((2..5).map(sample));
                assert_eq!(*heard.lock().expect("no line was half said"), expected);
            });
        }

        /// A run that joined a group prints the join with the view of its one member, and the view
        /// a member that joins after it makes, its leader the greater of the two ids; one whose
        /// group is no plain key prints the refusal and joins none. Turned red by a join on
        /// another key, a change that is not printed, or a leader that is not the view's.
        #[cfg(feature = "group")]
        #[test]
        fn a_member_that_joins_is_in_the_view_the_run_prints() {
            let asks = |group: &str, member_id: &str| GroupJoinSpec {
                group: group.to_owned(),
                member_id: member_id.to_owned(),
                lease_secs: None,
            };
            let time = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .start_paused(true)
                .build()
                .expect("a runtime of this thread");
            each_seed(|seed| {
                let world = World::seeded(seed);
                let [listener, dialler] = listener_and_dialler(&world);
                let [first, second, refused] = [(); 3].map(|()| RefCell::new(Vec::new()));
                let says = |said: &RefCell<Vec<String>>, line: &str| {
                    said.borrow_mut().push(line.to_owned());
                };
                time.block_on(async {
                    let (first_ask, second_ask) = (asks("demo/g", "a"), asks("demo/g", "b"));
                    let turned = async {
                        while first.borrow().len() < 2 || second.borrow().is_empty() {
                            world.turns_to_rest();
                            tokio::task::yield_now().await;
                        }
                    };
                    let joins_after = async {
                        while first.borrow().is_empty() {
                            tokio::task::yield_now().await;
                        }
                        crate::group_join::group_join(&*dialler, &second_ask, |_, line| {
                            says(&second, line);
                        })
                        .await;
                    };
                    tokio::select! {
                        () = crate::group_join::group_join(&*listener, &first_ask, |_, line| {
                            says(&first, line);
                        }) => panic!("the first membership ended"),
                        () = joins_after => panic!("the second membership ended"),
                        () = turned => {}
                    }
                    crate::group_join::group_join(
                        &*listener,
                        &asks("demo/*", "a"),
                        |level, line| {
                            assert_eq!(level, log::Level::Warn);
                            says(&refused, line);
                        },
                    )
                    .await;
                });
                assert_eq!(
                    *first.borrow(),
                    [
                        "wz-ap-demo: JOINED GROUP group='demo/g' member_id='a' \
                         lease_secs=None view_size=1",
                        "wz-ap-demo: GROUP VIEW event=Join mid='b' size=2 leader='b' \
                         members=[a,b]",
                    ]
                );
                assert_eq!(
                    second.borrow()[0],
                    "wz-ap-demo: JOINED GROUP group='demo/g' member_id='b' lease_secs=None \
                     view_size=1"
                );
                let refused = refused.borrow();
                assert_eq!(refused.len(), 1);
                assert!(
                    refused[0].starts_with(
                        "wz-ap-demo: GROUP JOIN rejected group='demo/*' member_id='a': "
                    ),
                    "{}",
                    refused[0]
                );
            });
        }

        /// The queryable that answers `hi` to any key under `demo/`.
        fn answers_hi() -> QueryableSpec {
            QueryableSpec {
                keyexpr: "demo/**".to_owned(),
                reply: QueryableReply::Ok {
                    text: "hi".to_owned(),
                    keyexprs: Vec::new(),
                },
                complete: false,
            }
        }

        /// The lines of the replies `dialler`'s get of `demo/test` is given by the time `world` has
        /// nothing left to do.
        fn asked_by(world: &Arc<World>, dialler: &Node, query_timeout_ms: u32) -> Vec<String> {
            use std::sync::Mutex;

            let heard = Arc::new(Mutex::new(Vec::new()));
            let hears = Arc::clone(&heard);
            let asked = QueryEmitSpec {
                keyexpr: "demo/test".to_owned(),
                parameters: None,
                attachment: None,
                after_ms: None,
            };
            let answers = ReplyConsumerSpec {
                on_query_reply: true,
                on_query_final: false,
                query_timeout_ms,
                sweep_cadence_ms: 100,
            };
            emit_query(dialler, asked, &answers, move |line| {
                hears
                    .lock()
                    .expect("no line was half said")
                    .push(line.to_owned());
            });
            world.turns_to_rest();
            let heard = heard.lock().expect("no line was half said").clone();
            heard
        }

        /// A get asked without `--query-timeout-ms` waits the session's own timeout: its queryable
        /// holds the query while the world rests, which is longer than a get of 500 ms waits, and
        /// the answer given then still reaches the get. Turned red by the absent flag's 0 handed to
        /// the session as the get's timeout. The CONTROL is the get of 500 ms, which ends unanswered.
        #[test]
        fn a_get_without_a_stated_timeout_waits_for_its_answer() {
            use std::sync::Mutex;

            let answer = "wz-ap-demo: REPLY RECEIVED keyexpr='demo/test' body=Put payload=\"hi\"";
            let ended = "wz-ap-demo: REPLY RECEIVED body=Err payload=\"Timeout\"";
            for (query_timeout_ms, told) in [(0, answer), (2_000, answer), (500, ended)] {
                each_seed(|seed| {
                    let world = World::seeded(seed);
                    let [listener, dialler] = listener_and_dialler(&world);
                    let held = Arc::new(Mutex::new(None));
                    let holds = Arc::clone(&held);
                    let _queryable = listener
                        .declare_queryable("demo/**")
                        .callback(move |query| {
                            *holds.lock().expect("one query") = Some(query);
                        })
                        .wait()
                        .expect("declares");
                    world.turns_to_rest();
                    let heard = Arc::new(Mutex::new(Vec::new()));
                    let hears = Arc::clone(&heard);
                    let asked = QueryEmitSpec {
                        keyexpr: "demo/test".to_owned(),
                        parameters: None,
                        attachment: None,
                        after_ms: None,
                    };
                    let answers = ReplyConsumerSpec {
                        on_query_reply: true,
                        on_query_final: false,
                        query_timeout_ms,
                        sweep_cadence_ms: 100,
                    };
                    emit_query(&dialler, asked, &answers, move |line| {
                        hears
                            .lock()
                            .expect("no line was half said")
                            .push(line.to_owned());
                    });
                    world.turns_to_rest();
                    let query: zenoh::query::Query = held
                        .lock()
                        .expect("one query")
                        .take()
                        .expect("the query reached its queryable");
                    query
                        .reply(query.key_expr().clone(), "hi")
                        .wait()
                        .expect("replies");
                    drop(query);
                    world.turns_to_rest();
                    let heard = heard.lock().expect("no line was half said");
                    assert_eq!(*heard, [told], "{query_timeout_ms} ms");
                });
            }
        }

        /// A client that dials and asks as soon as a listener says where it listens is answered by
        /// the queryable the listener declares. Turned red by the line said before the
        /// declarations.
        #[test]
        fn who_asks_as_a_listener_says_where_it_listens_is_answered() {
            each_seed(|seed| {
                let world = World::seeded(seed);
                let locator = World::locator(0);
                let listener = opened(&world, Endpoints::Listen(&locator), 0x31);
                let heard = RefCell::new(Vec::new());
                let _queryable = declared_then_listening(
                    &listener,
                    || declare_queryable(&listener, answers_hi()),
                    |locators| listening_lines(locators, &locator),
                    |line| {
                        assert!(line.starts_with("wz accept: listening on "), "{line}");
                        let connect = [locator.clone()];
                        let dialler = opened(&world, Endpoints::Connect(&connect), 0x32);
                        heard.borrow_mut().push(asked_by(&world, &dialler, 0));
                    },
                )
                .expect("declares");
                let put = "wz-ap-demo: REPLY RECEIVED keyexpr='demo/test' body=Put payload=\"hi\"";
                assert_eq!(heard.into_inner(), [[put]]);
            });
        }

        /// A token the dialler declares reaches the listener's liveliness subscriber as a Put,
        /// which arms the late subscriber with the token's key. Turned red by a token or a
        /// subscriber declared on another key, or a subscriber whose Put does not reach its
        /// trigger.
        #[test]
        fn a_declared_token_reaches_a_liveliness_subscriber_and_arms_the_late_one() {
            each_seed(|seed| {
                let world = World::seeded(seed);
                let [listener, dialler] = listener_and_dialler(&world);
                let (trigger, mut triggered) = tokio::sync::oneshot::channel();
                let _subscriber = declare_liveliness_subscriber(
                    &listener,
                    "demo/token/**",
                    false,
                    "0".to_owned(),
                    Some(LateTrigger::new("demo/late/**".to_owned(), trigger)),
                )
                .expect("declares");
                let _token = declare_token(&dialler, "demo/token/a").expect("declares");
                world.turns_to_rest();
                assert_eq!(triggered.try_recv().as_deref(), Ok("demo/token/a"));
            });
        }

        /// The publisher the matching flags watch reads a subscriber of the other session as
        /// matching, and the queriers they watch are declared with their listeners. Turned red
        /// by the publisher declared on another key, or a listener the session refuses.
        #[test]
        fn the_watched_publisher_and_queriers_are_declared_and_read() {
            each_seed(|seed| {
                let world = World::seeded(seed);
                let [listener, dialler] = listener_and_dialler(&world);
                let _subscriber =
                    declare_subscriber(&listener, "demo/matching/**").expect("declares");
                let (watched, listening) =
                    declare_matching_publisher(&dialler, "demo/matching/a", true)
                        .expect("declares");
                assert!(listening.is_some());
                world.turns_to_rest();
                let status = watched.matching_status().wait().expect("reads");
                assert!(status.matching());
                for watched in [&PLAIN_QUERIER, &ALL_COMPLETE_QUERIER] {
                    let (_querier, listening) =
                        declare_matching_querier(&dialler, "demo/matching/a", watched)
                            .expect("declares");
                    assert!(listening.is_some(), "{}", watched.status);
                }
            });
        }
    }
}
