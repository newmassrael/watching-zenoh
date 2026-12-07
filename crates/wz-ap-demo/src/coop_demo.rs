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
//! (`zenoh/src/net/runtime/orchestrator.rs` @ `fn closed_session`).
//!
//! What the arguments ask that this run does not carry is refused by its flag before the session
//! opens ([`CoopRun::refused`]); each refusal is a debt of docs/design/tokio-engine-exit.md, T9.

use std::io;
use std::sync::Arc;
use std::time::{Duration, Instant};

use wz::zenoh_family::zenoh;
use zenoh::session::ZenohId;
use zenoh::{Config, Session, Wait};

use crate::advanced_lines::{self, SubscriberAsked};
#[cfg(feature = "advanced")]
use crate::args::AdvancedPublishSpec;
use crate::args::{
    DeclareEmitSpec, NodeTimestamping, PublisherSpec, PushOperation, QueryEmitSpec, QueryRoleSpec,
    QueryableReply, QueryableSpec, RemoteLogSpec, ReplyConsumerSpec, Role, TransportTuning,
};

/// The Puts or Deletes a one-shot publisher sends, as the tokio run's burst does.
const BURST_COUNT: usize = 5;
/// The wait between two of them.
const BURST_INTERVAL: Duration = Duration::from_millis(200);
/// How long a publisher or a query waits for the session to reach a node.
const REACH_TIMEOUT: Duration = Duration::from_secs(5);
/// How often the run looks at the nodes its session reaches.
const WATCH_PERIOD: Duration = Duration::from_millis(100);

/// The run-modes other than the single-session one. Each runs on the tokio engine and would take
/// `--coop-engine` and ignore it.
const OTHER_RUN_MODES: [&str; 5] = [
    "--peer",
    "--client-node",
    "--router",
    "--router-hat",
    "--storage-host",
];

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
            "--coop-engine runs the single-session run (--listen / --connect); {mode} runs on \
             the tokio engine and does not take it"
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
    pub(crate) scout_listen: bool,
    pub(crate) admin_host: bool,
}

impl CoopRun {
    /// The flags of the arguments this run does not carry, in the order the run reads them. Each is
    /// either a door of the tokio session the zenoh API has no counterpart of, or one the
    /// cooperative engine does not run yet.
    pub(crate) fn refused(&self) -> Vec<&'static str> {
        let mut refused = role_refused(&self.role);
        let mut refuse = |asked: bool, flag: &'static str| {
            if asked {
                refused.push(flag);
            }
        };
        if let Some(publisher) = &self.publisher {
            refuse(publisher.declare_id.is_some(), "--declare-id");
            refuse(publisher.batch, "--batch");
            refuse(publisher.matching_log, "--matching-log");
            refuse(publisher.matching_poll, "--matching-poll");
        }
        if let Some(query) = &self.query_role.query {
            refuse(query.attachment.is_some(), "--query-attachment");
        }
        refuse(self.query_role.liveliness_get.is_some(), "--liveliness-get");
        let declare = &self.declare;
        refuse(
            !declare.aggregation.is_empty(),
            "--aggregation-subscribers/--aggregation-publishers",
        );
        refuse(declare.token_keyexpr.is_some(), "--declare-token");
        refuse(
            !declare.liveliness_subscriber_keyexpr.is_empty(),
            "--liveliness-subscribe",
        );
        refuse(
            declare.querier_matching_log_keyexpr.is_some(),
            "--querier-matching-log",
        );
        refuse(declare.group_join.is_some(), "--group-join");
        refuse(
            self.remote_log.on_remote_subscriber,
            "--on-remote-subscriber-log",
        );
        refuse(
            self.remote_log.on_remote_queryable,
            "--on-remote-queryable-log",
        );
        refuse(
            self.remote_log.on_remote_liveliness,
            "--on-remote-liveliness-log",
        );
        refuse(
            !tuning_is_carried(&self.tuning),
            "--link-config, --stats-filters, and wz's policies and runtime limits",
        );
        refuse(self.scout_listen, "--scout-listen");
        refuse(self.admin_host, "--config-queryable");
        refused
    }
}

/// The flags of `role` the run does not carry, in the order the run reads them: shared memory
/// and the discovery of the tokio run.
fn role_refused(role: &Role) -> Vec<&'static str> {
    let mut refused = Vec::new();
    let mut refuse = |asked: bool, flag: &'static str| {
        if asked {
            refused.push(flag);
        }
    };
    match role {
        Role::Acceptor { shm, .. } => {
            refuse(*shm, "--shm");
        }
        Role::Initiator {
            shm,
            rescout,
            south_partition,
            ..
        } => {
            refuse(*shm, "--shm");
            refuse(rescout.is_some(), "--scout with --reconnect");
            refuse(
                *south_partition != wz::runtime_tokio::region_partition::SouthPartition::Auto,
                "--gateway-south",
            );
        }
    }
    refused
}

/// Whether `tuning` differs from the build's only in what the configuration carries to the
/// cooperative engine ([`tuning_members`]). What it does not carry is the socket keys of a link
/// kind (`--link-config`), the statistics filters and wz's own policies and runtime limits, with
/// what they derive.
fn tuning_is_carried(tuning: &TransportTuning) -> bool {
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
fn tuning_members(tuning: &TransportTuning) -> Vec<(&'static str, String)> {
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

impl ConnectPhase {
    fn members(&self) -> Vec<(&'static str, String)> {
        let mut members = Vec::new();
        if let Some(retry) = self.retry {
            members.push((
                "connect/retry",
                format!(
                    "{{ period_init_ms: {}, period_max_ms: {}, period_increase_factor: {:?} }}",
                    retry.period_init_ms, retry.period_max_ms, retry.period_increase_factor
                ),
            ));
        }
        if let Some(timeout) = self.timeout {
            members.push(("connect/timeout_ms", timeout.as_ms().to_string()));
        }
        members
    }
}

/// Whether `features`, as `zenoh::FEATURES` lists them, run the sessions on the cooperative
/// engine: it is on and the tokio one is not, the one form in which the zenoh crate opens on it
/// (its `build.rs`, `select_engine`).
fn runs_the_cooperative_engine(features: &str) -> bool {
    let on = |feature: &str| features.split_whitespace().any(|word| word == feature);
    on("zenoh/engine-coop") && !on("zenoh/engine-tokio")
}

/// Why a run asked of the cooperative engine is refused by this build: its zenoh crate runs the
/// tokio engine, which another feature turned on beside the cooperative one.
pub(crate) fn tokio_engine_refusal() -> Option<String> {
    (!runs_the_cooperative_engine(zenoh::FEATURES)).then(|| {
        format!(
            "this build runs the zenoh API on the tokio engine (zenoh::FEATURES ={}); \
             the cooperative run refuses it",
            zenoh::FEATURES
        )
    })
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
        members.push(("transport/unicast/qos/enabled", self.qos.to_string()));
        members.push(("transport/unicast/lowlatency", self.lowlatency.to_string()));
        members.push((
            "transport/unicast/compression/enabled",
            self.compression.to_string(),
        ));
        members
    }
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
fn locator_of(endpoint: &str) -> String {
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

/// The configuration a session of the run opens with: a peer that listens or a client that dials,
/// named `zid`, scouting for nobody, with the lease and the batch size of `tuning` where they are
/// not the build's, the timestamping the arguments stated, what a dialler asks of its transport
/// and the certificate material named.
fn config_of(
    endpoints: Endpoints<'_>,
    dial: Option<DialTransport<'_>>,
    material: LinkMaterial<'_>,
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
    members.push(("scouting/multicast/enabled", "false".to_owned()));
    members.extend(tuning_members(tuning));
    members.extend(connect.members());
    if let Some(on) = timestamping {
        members.push(("timestamping/enabled", on.to_string()));
    }
    if let Some(dial) = dial {
        members.extend(dial.members());
    }
    members.extend(material.members());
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
fn listening_lines(locators: &[String], listen: &str) -> Vec<String> {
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

/// Run the single session `run` asks, as the tokio run does on its own engine.
pub(crate) async fn run(run: CoopRun) -> io::Result<()> {
    if let Some(why) = tokio_engine_refusal() {
        return Err(io::Error::new(io::ErrorKind::Unsupported, why));
    }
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
        reply_log,
        zid,
        tuning,
        timestamping,
        connect,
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
        DialTransport::of(&role),
        LinkMaterial::of(&role)?,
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
    if let Endpoints::Listen(listen) = endpoints {
        let locators: Vec<String> = session
            .info()
            .locators()
            .wait()
            .iter()
            .map(ToString::to_string)
            .collect();
        for line in listening_lines(&locators, listen) {
            log::info!("{line}");
        }
    }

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

    let _subscriber = match &key {
        Some(filter) => Some(declare_subscriber(&session, filter)?),
        None => None,
    };
    let QueryRoleSpec {
        queryable, query, ..
    } = query_role;
    let _queryable = match queryable {
        Some(spec) => Some(declare_queryable(&session, spec)?),
        None => None,
    };
    let advanced_asked = SubscriberAsked {
        history_max: declare.advanced_history_max,
        history_max_age: declare.advanced_history_max_age,
        recovery: declare.advanced_recovery,
        recovery_heartbeat: declare.advanced_recovery_heartbeat,
        recovery_periodic_ms: declare.advanced_recovery_periodic_ms,
    };
    // Declared before anything is published, as the tokio run declares it before its session is
    // driven: the history it asks for goes out with the declaration.
    #[cfg(feature = "advanced")]
    let _advanced_subscriber = declare
        .advanced_subscriber_keyexpr
        .as_deref()
        .and_then(
            |filter| match declare_advanced_subscriber(&session, filter, &advanced_asked) {
                Ok(held) => Some(held),
                Err(e) => {
                    log::warn!(
                        "wz-ap-demo: ADVANCED SUBSCRIBER declare rejected for \
                         keyexpr='{filter}': {e}"
                    );
                    None
                }
            },
        );
    #[cfg(not(feature = "advanced"))]
    if let Some(filter) = declare.advanced_subscriber_keyexpr.as_deref() {
        log::warn!(
            "{}",
            advanced_lines::subscriber_inert(filter, &advanced_asked)
        );
    }
    let publishing = publisher.map(|spec| tokio::spawn(publish(session.clone(), spec, reconnect)));
    let asking = query.map(|spec| tokio::spawn(ask(session.clone(), spec, reply_log)));
    #[cfg(feature = "advanced")]
    let advanced_publishing = declare
        .advanced_publish
        .map(|spec| tokio::spawn(advanced_publish(session.clone(), spec)));
    #[cfg(not(feature = "advanced"))]
    let advanced_publishing: Option<tokio::task::JoinHandle<()>> = {
        if let Some(spec) = &declare.advanced_publish {
            log::warn!("{}", advanced_lines::publisher_inert(spec));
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
    // The advanced publisher goes with its task, before the session it is declared on closes.
    for task in [publishing, asking, advanced_publishing]
        .into_iter()
        .flatten()
    {
        task.abort();
    }
    #[cfg(feature = "switchboard")]
    machine.0.undeclare().map_err(io::Error::other)?;
    session.close().wait().map_err(io::Error::other)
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

/// The advanced subscriber `--advanced-subscribe` asks, by zenoh-ext over the session, with the
/// history the tokio run always asks for and the recovery trigger `asked` names, and the
/// listener of its misses; the listener is let go before the subscriber.
#[cfg(feature = "advanced")]
fn declare_advanced_subscriber(
    session: &Session,
    filter: &str,
    asked: &SubscriberAsked,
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
    let on_sample = filter.to_owned();
    let subscriber = builder
        .callback(move |sample: zenoh::sample::Sample| {
            let payload = sample.payload().to_bytes();
            log::info!(
                "{}",
                advanced_lines::sample(&on_sample, sample.key_expr(), &payload)
            );
        })
        .wait()
        .map_err(|e| e.to_string())?;
    let on_miss = filter.to_owned();
    let misses = subscriber
        .sample_miss_listener()
        .callback(move |miss: Miss| log::info!("{}", advanced_lines::miss(&on_miss, miss.nb())))
        .wait()
        .map_err(|e| e.to_string())?;
    // zenoh-ext refuses a subscriber whose heartbeat it could not subscribe, so one that stands
    // has the channel its recovery asked for.
    log::info!(
        "{}",
        advanced_lines::subscriber_declared(
            filter,
            asked,
            asked.recovery && asked.recovery_heartbeat
        )
    );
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
    let publisher = match declare_advanced_publisher(&session, &spec) {
        Ok(publisher) => publisher,
        Err(e) => {
            log::warn!(
                "wz-ap-demo: ADVANCED PUBLISHER declare rejected for keyexpr='{}': {e}",
                spec.keyexpr
            );
            return;
        }
    };
    log::info!("{}", advanced_lines::publisher_declared(&spec));
    for idx in 0..spec.count {
        let payload = advanced_lines::burst_payload(&spec, idx);
        match publisher.put(payload.as_bytes()).wait() {
            Ok(()) => log::info!("{}", advanced_lines::put(&spec, &payload)),
            Err(e) => log::warn!("wz-ap-demo: ADVANCED PUT failed: {e}"),
        }
        tokio::time::sleep(Duration::from_millis(spec.interval_ms)).await;
    }
    log::info!("{}", advanced_lines::burst_complete(&spec));
    std::future::pending::<()>().await;
    drop(publisher);
}

/// Logs the end of a get's replies when the session lets its callback go, which it does once the
/// get is answered in full or its time is up.
struct FinalLog {
    keyexpr: String,
    on: bool,
}

impl Drop for FinalLog {
    fn drop(&mut self) {
        if self.on {
            log::info!("wz-ap-demo: FINAL RECEIVED keyexpr='{}'", self.keyexpr);
        }
    }
}

/// Ask what `spec` asks once the session reaches a node, logging the replies and their end as
/// `answers` says.
async fn ask(session: Arc<Session>, spec: QueryEmitSpec, answers: ReplyConsumerSpec) {
    let QueryEmitSpec {
        keyexpr,
        parameters,
        after_ms,
        ..
    } = spec;
    if !reached(&session).await {
        log::warn!(
            "wz-ap-demo: query_task gave up waiting for the session to reach a node after {}ms",
            REACH_TIMEOUT.as_millis()
        );
        return;
    }
    if let Some(ms) = after_ms {
        tokio::time::sleep(Duration::from_millis(ms)).await;
        log::info!("wz-ap-demo: query_task hold elapsed after {ms}ms");
    }
    let selector = match &parameters {
        Some(parameters) => format!("{keyexpr}?{parameters}"),
        None => keyexpr.clone(),
    };
    let final_log = FinalLog {
        keyexpr: keyexpr.clone(),
        on: answers.on_query_final,
    };
    let replies = answers.on_query_reply;
    let asked = session
        .get(selector.as_str())
        .timeout(Duration::from_millis(u64::from(answers.query_timeout_ms)))
        .callback(move |reply: zenoh::query::Reply| {
            // The callback holds the log of the end, so the end is logged when it is let go.
            let _ = &final_log;
            if !replies {
                return;
            }
            match reply.result() {
                Ok(sample) => log::info!(
                    "wz-ap-demo: REPLY RECEIVED keyexpr='{}' body=Put payload={:?}",
                    sample.key_expr(),
                    String::from_utf8_lossy(&sample.payload().to_bytes()),
                ),
                Err(error) => log::info!(
                    "wz-ap-demo: REPLY RECEIVED body=Err payload={:?}",
                    String::from_utf8_lossy(&error.payload().to_bytes()),
                ),
            }
        })
        .wait();
    match asked {
        Ok(()) => {
            log::info!("wz-ap-demo: QUERY EMITTED keyexpr='{keyexpr}' params={parameters:?}")
        }
        Err(e) => log::warn!("wz-ap-demo: --query on keyexpr='{keyexpr}' was refused: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only a build whose features turn the cooperative engine on and the tokio one off runs on
    /// it. Turned red by a check that reads `engine-coop` alone, which would let a build whose
    /// features also turn the tokio engine on run there while it says it runs here.
    #[test]
    fn only_the_cooperative_engine_alone_is_read_as_running() {
        assert!(runs_the_cooperative_engine(" zenoh/engine-coop"));
        assert!(runs_the_cooperative_engine(
            " zenoh/transport_tcp zenoh/engine-coop"
        ));
        assert!(!runs_the_cooperative_engine(
            " zenoh/engine-tokio zenoh/engine-coop"
        ));
        assert!(!runs_the_cooperative_engine(
            " zenoh/engine-tokio zenoh/default"
        ));
        assert!(!runs_the_cooperative_engine(""));
        assert!(!runs_the_cooperative_engine(" zenoh/engine-coop-extra"));
    }

    /// The test build of `engine-coop` is one whose features run on it.
    #[test]
    fn this_build_runs_the_cooperative_engine() {
        assert!(
            runs_the_cooperative_engine(zenoh::FEATURES),
            "{}",
            zenoh::FEATURES
        );
    }

    fn words(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| (*w).to_owned()).collect()
    }

    /// The flag asks the cooperative run of a single-session command line, its absence the tokio
    /// one, and beside another run-mode it is refused by that mode's name. Turned red by a mode
    /// left out of [`OTHER_RUN_MODES`], which would run that mode on the tokio engine while the
    /// operator asked the cooperative one.
    #[test]
    fn the_flag_asks_the_cooperative_single_session_run_alone() {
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
            None,
            LinkMaterial::default(),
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
            None,
            LinkMaterial::default(),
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
            None,
            LinkMaterial::default(),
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
            None,
            LinkMaterial::default(),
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

    /// A dialler's namespace, compression and transport modes are carried, not refused, and
    /// what the run still does not carry beside them is. Turned red by a refusal of
    /// `--namespace`, `--qos`, `--lowlatency` or `--compression` left in `role_refused`, or by
    /// `--shm` dropped from it.
    #[test]
    fn a_diallers_namespace_modes_and_compression_are_carried() {
        assert!(role_refused(&dialler(Some("ns"), true, false, true)).is_empty());
        assert!(role_refused(&dialler(None, false, true, false)).is_empty());
        let mut with_shm = dialler(None, false, false, false);
        if let Role::Initiator { shm, .. } = &mut with_shm {
            *shm = true;
        }
        assert_eq!(role_refused(&with_shm), ["--shm"]);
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
            dial,
            LinkMaterial::default(),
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
            DialTransport::of(&qos),
            LinkMaterial::default(),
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
            DialTransport::of(&listener),
            LinkMaterial::default(),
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
            DialTransport::of(&asked),
            LinkMaterial::default(),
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
    /// block's listener half, and no flag of the material is refused any more. Turned red by a
    /// QUIC flag dropped, by a key written as the certificate, or by a material flag left in
    /// `role_refused`.
    #[test]
    fn a_listeners_material_is_the_blocks_listener_half() {
        let tls = listener((Some("c.pem"), Some("k.pem")), (None, None));
        assert!(role_refused(&tls).is_empty());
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
        assert!(role_refused(&dial).is_empty());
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
            None,
            material,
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
            None,
            LinkMaterial::default(),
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
            None,
            LinkMaterial::default(),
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
            None,
            LinkMaterial::default(),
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
}
