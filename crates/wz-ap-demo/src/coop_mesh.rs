// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The mesh run-modes (`--peer <listen>`, `--client-node <listen>`) on the zenoh API over the
//! cooperative engine, which `--coop-engine` asks in place of the tokio one (`runner::run_peer`)
//! in a build with `engine-coop`.
//!
//! One session is the node: a peer, or a client that binds its listen endpoints before it dials
//! its router, as upstream's `start_client` does (`zenoh/src/net/runtime/orchestrator.rs` @
//! `async fn start_client(&self) -> ZResult<()> {`). It listens on every endpoint of its list and
//! dials every `--connect` endpoint; the engine routes between its faces as upstream's peer does.
//! Its application is the tokio mesh's: `--publish` puts a marker on its key each tick,
//! `--subscribe` declares a subscriber whose samples it counts, and `--unsubscribe-after-data`
//! retracts that subscriber once a sample came. `--session-lifecycle` hosts the node's lifecycle
//! queries through that API ([`wz::ext::session_lifecycle`]). The lines are the tokio mesh's where the zenoh API
//! answers the same question; what only the tokio forwarder counts (link-states, graph edges, the
//! peers a publisher learned) has no line here.
//!
//! What a flag of the tokio mesh asks is a key of the document this run writes
//! ([`asked_members`]); what it does not carry is refused by its flag before the session opens
//! ([`CoopMesh::refused`]).

use std::io;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use wz::zenoh_family::zenoh;
use zenoh::qos::Priority;
use zenoh::sample::SampleKind;
use zenoh::{Config, Session, Wait};

use crate::args::{parse_pair, NodeTimestamping, SessionAdminSpec, TransportTuning};
#[cfg(feature = "zenoh-config")]
use crate::coop_demo::south_member;
use crate::coop_demo::{
    admin_members, aggregation_members, declared_then_listening, json_list, json_text, locator_of,
    log_line, mode_members, retry_json, scout_socket_members, tuning_is_carried, tuning_members,
    ConnectPhase, TUNING_NOT_CARRIED,
};

/// The cadence of the mesh's application, the tokio mesh's: a publishing node puts each tick, and
/// every node reads what its subscriber was handed.
const APP_TICK: Duration = Duration::from_millis(250);

/// The payload a publishing node puts, the tokio mesh's marker.
const MESH_DATA: &str = "wz-mesh-data";

/// What `main` reads of the arguments for every run mode before it knows which one runs, and a mesh
/// node writes in its document.
pub(crate) struct NodeAsks<'a> {
    /// `--aggregation-subscribers` and `--aggregation-publishers`.
    pub(crate) aggregation: &'a wz::runtime_tokio::declaration_aggregation::DeclarationAggregation,
    /// `--gateway-south`; a build without the reader of the flag refuses it.
    #[cfg(feature = "zenoh-config")]
    pub(crate) south: &'a wz::runtime_tokio::region_partition::SouthPartition,
    /// `--metadata`.
    pub(crate) metadata: Option<&'a wz::runtime_tokio::json5::Json5Value>,
    /// `--connect-exit-on-failure`.
    pub(crate) connect_exit: Option<bool>,
    /// `--listen-timeout`, `--listen-exit-on-failure` and `--listen-retry`.
    pub(crate) listen_timeout: Option<wz::runtime_tokio::startup_phase::PhaseBudget>,
    pub(crate) listen_exit: Option<bool>,
    pub(crate) listen_retry: Option<wz::runtime_tokio::retry_period::RetryPolicy>,
}

/// The members of the configuration that state what `args` and `node` ask of a mesh node beside its
/// role, its endpoints and its tuning, each under the key the `--config` expansion reads the flag
/// from. What the tokio mesh does on a flag alone and upstream does by default (QoS, shared memory,
/// the dials gossip and scouting name) is stated either way, so a flag means one thing on both
/// engines. A key of a kind the build has no part for is refused as the node opens, by that key.
pub(crate) fn asked_members(
    args: &[String],
    node: &NodeAsks<'_>,
) -> Result<Vec<(&'static str, String)>, String> {
    let asked = |flag: &str| args.iter().any(|arg| arg == flag);
    let (qos, lowlatency) = (asked("--qos"), asked("--lowlatency"));
    crate::runner::exclusive_modes(qos, lowlatency)?;
    let mut members: Vec<(&'static str, String)> =
        mode_members(qos, lowlatency, asked("--compression")).into();
    members.push((
        "transport/shared_memory/enabled",
        asked("--shm").to_string(),
    ));
    for (flag, key) in [
        ("--max-links", "transport/unicast/max_links"),
        ("--max-sessions", "transport/unicast/max_sessions"),
        ("--accept-pending", "transport/unicast/accept_pending"),
        ("--accept-timeout-ms", "transport/unicast/accept_timeout"),
    ] {
        if let Some(count) = count_of(args, flag)? {
            if count == 0 {
                return Err(format!("{flag} 0: a node that admits none holds no mesh"));
            }
            members.push((key, count.to_string()));
        }
    }
    for (flag, key) in [
        ("--interest-timeout", "routing/interests/timeout"),
        ("--scouting-delay", "scouting/delay"),
    ] {
        if let Some(ms) = count_of(args, flag)? {
            members.push((key, ms.to_string()));
        }
    }
    for (flag, key) in [
        (
            "--connect-scouted",
            "open/return_conditions/connect_scouted",
        ),
        (
            "--drop-future-timestamp",
            "timestamping/drop_future_timestamp",
        ),
    ] {
        match parse_pair(args, flag) {
            None => {}
            Some(on) if on == "true" || on == "false" => members.push((key, on)),
            Some(other) => return Err(format!("{flag} expects true or false, got '{other}'")),
        }
    }
    members.extend(gossip_members(args)?);
    members.extend(scouting_members(args)?);
    members.extend(traffic_members(args)?);
    members.extend(phase_members(node));
    members.extend(aggregation_members(node.aggregation));
    #[cfg(feature = "zenoh-config")]
    if *node.south != wz::runtime_tokio::region_partition::SouthPartition::Auto {
        members.push(south_member(node.south));
    }
    // One admin space answers the reads and takes the writes, so either flag hosts it and the
    // permits say which of the two it does.
    if asked("--config-queryable") || asked("--config-writable") {
        members.extend(admin_members(Some(&SessionAdminSpec {
            read: !asked("--no-admin-read"),
            write: asked("--config-write-permit"),
            metadata: node.metadata.cloned(),
        })));
    }
    Ok(members)
}

/// The count `flag` names, `None` where it is not given; one that is no count is refused.
fn count_of(args: &[String], flag: &str) -> Result<Option<u64>, String> {
    parse_pair(args, flag)
        .map(|text| {
            text.trim()
                .parse()
                .map_err(|e| format!("{flag} '{text}' is not a count: {e}"))
        })
        .transpose()
}

/// The dials the node makes of what gossip names (`--autoconnect`): every role, as upstream's peer
/// and client do, or none without the flag.
fn gossip_members(args: &[String]) -> Result<Vec<(&'static str, String)>, String> {
    let strategy = parse_pair(args, "--autoconnect-strategy");
    if !args.iter().any(|arg| arg == "--autoconnect") {
        return match strategy {
            None => Ok(vec![("scouting/gossip/autoconnect", json_list(&[]))]),
            Some(strategy) => Err(format!(
                "--autoconnect-strategy {strategy} requires --autoconnect"
            )),
        };
    }
    let mut members = vec![(
        "scouting/gossip/autoconnect",
        json_list(&["router", "peer", "client"]),
    )];
    if let Some(strategy) = strategy {
        members.push((
            "scouting/gossip/autoconnect_strategy",
            strategy_json(&strategy),
        ));
    }
    Ok(members)
}

/// The scouting of the group: whether the node answers its Scouts (`--scout-listen`), the roles it
/// dials of those it hears (`--scout-autoconnect`), and the socket of both. With neither the group
/// is not joined, and a flag that qualifies one of them is refused.
fn scouting_members(args: &[String]) -> Result<Vec<(&'static str, String)>, String> {
    let socket = crate::args::parse_scout_socket(args)?;
    let answers = args.iter().any(|arg| arg == "--scout-listen");
    let dials = parse_pair(args, "--scout-autoconnect");
    let strategy = parse_pair(args, "--scout-autoconnect-strategy");
    if strategy.is_some() && dials.is_none() {
        return Err(String::from(
            "--scout-autoconnect-strategy requires --scout-autoconnect",
        ));
    }
    if !answers && dials.is_none() {
        if socket != crate::args::ScoutSocketArgs::default() {
            return Err(String::from(
                "--scout-addr / --scout-iface / --scout-ttl require --scout-listen or \
                 --scout-autoconnect",
            ));
        }
        return Ok(vec![("scouting/multicast/enabled", "false".to_owned())]);
    }
    let roles: Vec<&str> = match dials.as_deref() {
        None | Some("none") => Vec::new(),
        Some(roles) => roles.split(',').collect(),
    };
    let mut members = vec![
        ("scouting/multicast/enabled", "true".to_owned()),
        ("scouting/multicast/listen", answers.to_string()),
        ("scouting/multicast/autoconnect", json_list(&roles)),
    ];
    if let Some(strategy) = strategy {
        members.push((
            "scouting/multicast/autoconnect_strategy",
            strategy_json(&strategy),
        ));
    }
    members.extend(scout_socket_members(&socket));
    Ok(members)
}

/// The value of an `autoconnect_strategy` key `spec` writes on the command line: one strategy for
/// every role, or `to_router=always,to_peer=greater-zid`. What a role or a strategy may be called is
/// the configuration's to refuse.
fn strategy_json(spec: &str) -> String {
    if !spec.contains('=') {
        return json_text(spec);
    }
    let of_roles: Vec<String> = spec
        .split(',')
        .map(|part| {
            let (role, strategy) = part.split_once('=').unwrap_or((part, ""));
            format!("{}: {}", json_text(role), json_text(strategy))
        })
        .collect();
    format!("{{ {} }}", of_roles.join(", "))
}

/// The rate `--downsample` alone means, in messages a second.
const DOWNSAMPLE_HZ: &str = "2";

/// The rules on what the node routes: `--acl-deny`, `--downsample` with what narrows it, and
/// `--max-payload`, each on every kind of message its key names.
fn traffic_members(args: &[String]) -> Result<Vec<(&'static str, String)>, String> {
    let mut members = Vec::new();
    if let Some(key) = parse_pair(args, "--acl-deny") {
        members.push(("access_control", crate::sessions_coop::denying(&key)));
    }
    const KINDS: &str = r#"messages: ["put", "delete", "query", "reply"]"#;
    match parse_pair(args, "--downsample") {
        Some(key) => {
            let hz =
                parse_pair(args, "--downsample-freq").unwrap_or_else(|| DOWNSAMPLE_HZ.to_owned());
            hz.parse::<f64>()
                .map_err(|e| format!("--downsample-freq '{hz}' is not a frequency: {e}"))?;
            let narrowed: String = [
                ("link_protocols", "--downsample-link-protocol"),
                ("interfaces", "--downsample-interface"),
            ]
            .into_iter()
            .filter_map(|(member, flag)| {
                let name = parse_pair(args, flag)?;
                Some(format!("{member}: {}, ", json_list(&[&name])))
            })
            .collect();
            members.push((
                "downsampling",
                format!(
                    "[{{ {narrowed}{KINDS}, rules: [{{ key_expr: {}, freq: {hz} }}] }}]",
                    json_text(&key)
                ),
            ));
        }
        None => {
            for flag in [
                "--downsample-freq",
                "--downsample-link-protocol",
                "--downsample-interface",
            ] {
                if parse_pair(args, flag).is_some() {
                    return Err(format!("{flag} requires --downsample"));
                }
            }
        }
    }
    if let Some(bytes) = count_of(args, "--max-payload")? {
        members.push((
            "low_pass_filter",
            format!(r#"[{{ {KINDS}, key_exprs: ["**"], size_limit: {bytes} }}]"#),
        ));
    }
    Ok(members)
}

/// What the arguments state of the dial phase beside [`ConnectPhase`], and of the bind phase.
fn phase_members(node: &NodeAsks<'_>) -> Vec<(&'static str, String)> {
    [
        (
            "connect/exit_on_failure",
            node.connect_exit.map(|on| on.to_string()),
        ),
        (
            "listen/timeout_ms",
            node.listen_timeout.map(|budget| budget.as_ms().to_string()),
        ),
        (
            "listen/exit_on_failure",
            node.listen_exit.map(|on| on.to_string()),
        ),
        ("listen/retry", node.listen_retry.map(retry_json)),
    ]
    .into_iter()
    .filter_map(|(key, value)| Some((key, value?)))
    .collect()
}

/// The lifecycle queries the arguments ask the node to host (`--session-lifecycle`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct MeshLifecycle {
    /// `--node-declaration`: the file whose `commander` rows grant the verbs; `None` grants none.
    #[cfg(feature = "session-close-ingress")]
    pub(crate) declaration: Option<String>,
    /// `--tls-key`: the key of the node's TLS identity, which the node verifies a sealed command
    /// with where its zid is that key's.
    #[cfg(feature = "session-close-ingress")]
    pub(crate) node_key: Option<String>,
}

impl MeshLifecycle {
    /// What `args` ask: `None` without `--session-lifecycle`, and a `--node-declaration` with no
    /// queries to grant is refused.
    pub(crate) fn from_args(args: &[String]) -> Result<Option<Self>, &'static str> {
        let declaration = parse_pair(args, "--node-declaration");
        if !args.iter().any(|arg| arg == "--session-lifecycle") {
            return match declaration {
                None => Ok(None),
                Some(_) => Err("--node-declaration requires --session-lifecycle"),
            };
        }
        Ok(Some(Self {
            #[cfg(feature = "session-close-ingress")]
            declaration,
            #[cfg(feature = "session-close-ingress")]
            node_key: parse_pair(args, "--tls-key"),
        }))
    }

    /// The policy the queries are hosted under, read before the node opens; the error names the
    /// file. A key that cannot be read is told and leaves a node that refuses every sealed command.
    #[cfg(feature = "session-close-ingress")]
    fn policy(&self) -> io::Result<wz::ext::session_lifecycle::LifecyclePolicy> {
        use wz::ext::session_lifecycle::LifecyclePolicy;
        let refused = |path: &str, why: String| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("--node-declaration {path}: {why}"),
            )
        };
        let mut policy = match &self.declaration {
            None => LifecyclePolicy::default(),
            Some(path) => std::fs::read_to_string(path)
                .map_err(|e| refused(path, e.to_string()))
                .and_then(|text| {
                    LifecyclePolicy::from_declaration(&text)
                        .map_err(|e| refused(path, e.to_string()))
                })?,
        };
        if let Some(path) = &self.node_key {
            let read = std::fs::read(path)
                .map_err(|e| e.to_string())
                .and_then(|pem| policy.set_node_key_pem(&pem).map_err(|e| e.to_string()));
            if let Err(e) = read {
                log::warn!("wz-ap-demo peer: the node's key {path}: {e}");
            }
        }
        Ok(policy)
    }
}

/// Host the lifecycle queries on `session` under `policy`, and say to whom their verbs are granted
/// and where each is asked.
#[cfg(feature = "session-close-ingress")]
fn host_lifecycle(
    session: &Session,
    policy: wz::ext::session_lifecycle::LifecyclePolicy,
) -> io::Result<Vec<String>> {
    let mut lines = vec![match policy.grant_count() {
        0 => String::from(
            "wz-ap-demo peer: session lifecycle verbs refused to every commander until a \
             --node-declaration names one",
        ),
        n => format!(
            "wz-ap-demo peer: session lifecycle verbs granted by {n} commander row(s) of the \
             --node-declaration, to the zid a secure link or a sealed command proves"
        ),
    }];
    let hosted = session
        .host_session_lifecycle(policy)
        .map_err(io::Error::other)?;
    if let Some(why) = hosted.unsealed() {
        lines.push(format!(
            "wz-ap-demo peer: {why}; every sealed command is refused"
        ));
    }
    lines.extend(
        hosted
            .key_exprs()
            .iter()
            .map(|key| format!("wz-ap-demo peer: session lifecycle query at {key}")),
    );
    Ok(lines)
}

/// The faces of the node as its lines number them, in the order they came up from zero, by the zid
/// of the peer: a zid has one transport at a time.
#[derive(Debug, Default)]
struct FaceNumbers {
    next: u64,
    up: Vec<(String, u64, String)>,
}

impl FaceNumbers {
    /// The line of the face of `zid`, whose peer stated the role `whatami` and is reached at
    /// `address`, coming up.
    fn came_up(&mut self, zid: &str, whatami: &str, address: &str) -> String {
        let face = self.next;
        self.next += 1;
        self.up.push((zid.to_owned(), face, address.to_owned()));
        format!(
            "wz-ap-demo peer: face {face} UP (peer {address}, zid {zid}) whatami Some({whatami})"
        )
    }

    /// The line of the face of `zid` going down; none for a zid that has no face up.
    fn went_down(&mut self, zid: &str) -> Option<String> {
        let at = self.up.iter().position(|(up, _, _)| up == zid)?;
        let (_, face, address) = self.up.remove(at);
        Some(format!(
            "wz-ap-demo peer: face {face} DOWN (peer {address})"
        ))
    }
}

/// What the mesh run was asked, as `main` read it from the arguments.
pub(crate) struct CoopMesh {
    /// The endpoints the node listens on (`--peer` or `--client-node`).
    pub(crate) listen: Vec<String>,
    /// The endpoints the node dials (`--connect`).
    pub(crate) connect: Vec<String>,
    /// Whether the node is a client (`--client-node`) rather than a peer (`--peer`).
    pub(crate) as_client: bool,
    /// `--zid`: the node's id; `None` leaves the engine's draw, as a zenoh node's is.
    pub(crate) zid: Option<Vec<u8>>,
    /// `--peer-mode linkstate`: wz's link-state peer extension, which the cooperative engine does
    /// not have yet (`debt-coop-engine-has-no-linkstate-peer-mode`).
    pub(crate) linkstate: bool,
    /// What the node publishes and subscribes to.
    pub(crate) app: MeshAppAsks,
    /// `--batch-size`, `--lease-ms` and the rest of the transport's tuning.
    pub(crate) tuning: TransportTuning,
    /// `--timestamping`.
    pub(crate) timestamping: NodeTimestamping,
    /// `--connect-retry` and `--connect-timeout`.
    pub(crate) connect_phase: ConnectPhase,
    /// The certificate material of its links, as members of the configuration
    /// ([`crate::coop_demo::mesh_material`]).
    pub(crate) material: Vec<(&'static str, String)>,
    /// `--session-lifecycle`: the lifecycle queries the node hosts.
    pub(crate) lifecycle: Option<MeshLifecycle>,
    /// What the rest of the arguments ask, as members of the configuration ([`asked_members`]).
    pub(crate) asked: Vec<(&'static str, String)>,
}

impl CoopMesh {
    /// The name of the mode the arguments asked, for the lines that refuse it.
    fn mode_flag(&self) -> &'static str {
        if self.as_client {
            "--client-node"
        } else {
            "--peer"
        }
    }

    /// Why the arguments ask what this run does not carry, one line each; empty when it carries
    /// all of it.
    pub(crate) fn refused(&self) -> Vec<String> {
        let mut refused: Vec<String> = Vec::new();
        if self.linkstate {
            refused.push(String::from(
                "--peer-mode linkstate (the cooperative engine has no link-state mode of a peer \
                 yet: debt-coop-engine-has-no-linkstate-peer-mode)",
            ));
        }
        if self.lifecycle.is_some() {
            if self.as_client {
                refused.push(String::from("--session-lifecycle on a --client-node"));
            }
            if !cfg!(feature = "session-close-ingress") {
                refused.push(String::from(
                    "--session-lifecycle in a build without the `session-close-ingress` feature",
                ));
            }
        }
        if !tuning_is_carried(&self.tuning) {
            refused.push(String::from(TUNING_NOT_CARRIED));
        }
        if self.listen.is_empty() {
            refused.push(format!(
                "{} with no endpoint to listen on",
                self.mode_flag()
            ));
        }
        // Upstream's client with nothing to dial and no scouting does not start
        // (`zenoh/src/net/runtime/orchestrator.rs` @
        // `bail!("No peer specified and multicast scouting deactivated!")`), and this run scouts
        // for nobody.
        if self.as_client && self.connect.is_empty() {
            refused.push(String::from(
                "--client-node with no --connect (a client dials its router)",
            ));
        }
        refused
    }

    /// The configuration the node opens with: its role, the endpoints it listens on and dials, its id
    /// where `--zid` names one, the tuning, the connect phase and the timestamping where the
    /// arguments state them, and what the rest of them ask.
    pub(crate) fn config(&self) -> io::Result<Config> {
        let invalid = |message: String| io::Error::new(io::ErrorKind::InvalidInput, message);
        let listen: Vec<String> = self.listen.iter().map(|e| locator_of(e)).collect();
        let listen: Vec<&str> = listen.iter().map(String::as_str).collect();
        let connect: Vec<String> = self.connect.iter().map(|e| locator_of(e)).collect();
        let connect: Vec<&str> = connect.iter().map(String::as_str).collect();
        let mode = if self.as_client { "client" } else { "peer" };
        let mut members: Vec<(&str, String)> = vec![
            ("mode", json_text(mode)),
            ("listen/endpoints", json_list(&listen)),
            ("connect/endpoints", json_list(&connect)),
        ];
        if let Some(zid) = &self.zid {
            let id = zenoh::session::ZenohId::try_from(zid.as_slice())
                .map_err(|e| invalid(format!("--zid is no node id: {e}")))?;
            members.push(("id", json_text(&id.to_string())));
        }
        members.extend(tuning_members(&self.tuning));
        members.extend(self.connect_phase.members());
        members.extend(self.material.iter().cloned());
        members.extend(self.asked.iter().cloned());
        if let Some(on) = self.timestamping.stated() {
            members.push(("timestamping/enabled", on.to_string()));
        }
        let mut config = Config::default();
        for (key, value) in members {
            config
                .insert_json5(key, &value)
                .map_err(|e| invalid(format!("{key} = {value}: {e}")))?;
        }
        Ok(config)
    }
}

/// The line the tokio mesh names where the node is reached and what it dials: the address of the
/// first locator its ports got, or of the first endpoint as written when it lists none.
pub(crate) fn listening_line(
    locators: &[String],
    listen: &[String],
    dialing: usize,
    publishing: bool,
    subscribing: bool,
) -> String {
    let first = locators
        .first()
        .cloned()
        .or_else(|| listen.first().map(|e| locator_of(e)))
        .unwrap_or_default();
    // A locator's metadata and configuration are no part of where it is reached.
    let reached = first.split(['?', '#']).next().unwrap_or(&first);
    let address = reached
        .split_once('/')
        .map_or(reached, |(_, address)| address);
    let doing = match (publishing, subscribing) {
        (true, true) => " (publishing + subscribing)",
        (true, false) => " (publishing)",
        (false, true) => " (subscribing)",
        (false, false) => "",
    };
    format!(
        "wz-ap-demo peer: listening on {address}; dialing {dialing} configured peer(s) on the \
         cooperative engine{doing}"
    )
}

/// Whether a publishing node's key has a subscriber, as the publisher last read it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Interest {
    /// No subscriber was read yet.
    Unseen,
    /// A subscriber was read.
    Learned,
    /// The subscriber read before is gone.
    Withdrawn,
}

/// What the mesh's ticks told so far, and what a tick tells next from what it read off the
/// session ([`Self::step`]): the decisions of [`MeshApp::tick`] apart from the session, so they
/// are a function of the readings.
#[derive(Debug)]
struct MeshTell {
    interest: Interest,
    told_received: usize,
}

impl MeshTell {
    /// Nothing told yet.
    const fn new() -> Self {
        Self {
            interest: Interest::Unseen,
            told_received: 0,
        }
    }

    /// The lines a tick tells from what it read, and whether it retracts the subscriber now.
    /// `matching` is the publisher's reading of its subscribers, `None` on a node that publishes
    /// nothing: the first subscriber read is told, and the loss of the subscribers once read. The
    /// samples the subscriber was handed are told where their count rose. The subscriber is
    /// retracted once a sample came where `retract_after_data` asks it (`--unsubscribe-after-data`
    /// and a subscriber still declared).
    fn step(
        &mut self,
        matching: Option<bool>,
        received: usize,
        retract_after_data: bool,
    ) -> (Vec<String>, bool) {
        let mut lines = Vec::new();
        match (self.interest, matching) {
            (Interest::Unseen, Some(true)) => {
                self.interest = Interest::Learned;
                lines.push(String::from(
                    "wz-ap-demo peer: publisher learned subscriber interest (a matching \
                     subscriber)",
                ));
            }
            (Interest::Learned, Some(false)) => {
                self.interest = Interest::Withdrawn;
                lines.push(String::from(
                    "wz-ap-demo peer: publisher subscriber interest withdrawn",
                ));
            }
            _ => {}
        }
        if received > self.told_received {
            self.told_received = received;
            lines.push(format!(
                "wz-ap-demo peer: received mesh data ({received} push(es))"
            ));
        }
        (lines, retract_after_data && received > 0)
    }
}

/// The band a publishing node's marker is put in, the words of the tokio mesh's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MeshBand {
    /// `--express-high`: the highest priority an application has, sent ahead of a batch.
    ExpressHigh,
    /// `--low`: the lowest priority.
    Low,
}

impl MeshBand {
    /// The band `args` name; the two together are the higher one, which is told.
    fn from_args(args: &[String]) -> Option<Self> {
        let asked = |flag: &str| args.iter().any(|arg| arg == flag);
        match (asked("--express-high"), asked("--low")) {
            (true, low) => {
                if low {
                    log::warn!(
                        "wz-ap-demo peer: --express-high and --low are mutually exclusive; using \
                         --express-high"
                    );
                }
                Some(MeshBand::ExpressHigh)
            }
            (false, true) => Some(MeshBand::Low),
            (false, false) => None,
        }
    }

    fn priority_express(self) -> (Priority, bool) {
        match self {
            MeshBand::ExpressHigh => (Priority::RealTime, true),
            MeshBand::Low => (Priority::Background, false),
        }
    }
}

/// What the mesh's application is asked.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct MeshAppAsks {
    /// `--publish`: the key the node puts its marker on each tick.
    pub(crate) publish: Option<String>,
    /// `--express-high` or `--low`: the band of that marker.
    pub(crate) band: Option<MeshBand>,
    /// `--put-key` and `--put-payload`: what the node puts besides, each tick.
    pub(crate) put: Option<(String, String)>,
    /// `--del-key`: the key the node deletes each tick.
    pub(crate) delete: Option<String>,
    /// `--subscribe`: the key the node declares a subscriber on.
    pub(crate) subscribe: Option<String>,
    /// `--unsubscribe-after-data`: retract the subscriber once a sample came.
    pub(crate) unsubscribe_after_data: bool,
}

impl MeshAppAsks {
    /// What `args` ask; a `--put-key` or a `--put-payload` without the other is refused.
    pub(crate) fn from_args(args: &[String]) -> Result<Self, &'static str> {
        let put = match (
            parse_pair(args, "--put-key"),
            parse_pair(args, "--put-payload"),
        ) {
            (Some(key), Some(payload)) => Some((key, payload)),
            (None, None) => None,
            _ => return Err("--put-key and --put-payload state one put; give both"),
        };
        Ok(Self {
            publish: parse_pair(args, "--publish"),
            band: MeshBand::from_args(args),
            put,
            delete: parse_pair(args, "--del-key"),
            subscribe: parse_pair(args, "--subscribe"),
            unsubscribe_after_data: args.iter().any(|arg| arg == "--unsubscribe-after-data"),
        })
    }
}

/// The mesh's application on one session: what it puts, the subscriber whose samples it counts,
/// and what each tick tells ([`MeshTell`]).
pub(crate) struct MeshApp {
    session: Session,
    asks: MeshAppAsks,
    publisher: Option<zenoh::pubsub::Publisher<'static>>,
    subscriber: Option<zenoh::pubsub::Subscriber<()>>,
    received: Arc<AtomicUsize>,
    tell: MeshTell,
}

impl MeshApp {
    /// Declare on `session` the publisher and the subscriber the mesh asks; the lines of what was
    /// declared come back beside it.
    pub(crate) fn declare(session: &Session, asks: MeshAppAsks) -> io::Result<(Self, Vec<String>)> {
        let mut lines = Vec::new();
        let publisher = asks
            .publish
            .as_ref()
            .map(|key| {
                let mut declaring = session.declare_publisher(key.clone());
                if let Some(band) = asks.band {
                    let (priority, express) = band.priority_express();
                    declaring = declaring.priority(priority).express(express);
                    lines.push(format!(
                        "wz-ap-demo peer: originating {band:?} Put (priority {priority:?}, \
                         express {express})"
                    ));
                }
                declaring.wait().map_err(io::Error::other)
            })
            .transpose()?;
        let received = Arc::new(AtomicUsize::new(0));
        let subscriber = asks
            .subscribe
            .as_ref()
            .map(|key| {
                let counted = received.clone();
                session
                    .declare_subscriber(key.clone())
                    .callback(move |_sample: zenoh::sample::Sample| {
                        counted.fetch_add(1, Ordering::Relaxed);
                    })
                    .wait()
                    .map_err(io::Error::other)
            })
            .transpose()?;
        if let Some(key) = &asks.subscribe {
            lines.push(format!("wz-ap-demo peer: declared subscriber {key}"));
        }
        let app = MeshApp {
            session: session.clone(),
            asks,
            publisher,
            subscriber,
            received,
            tell: MeshTell::new(),
        };
        Ok((app, lines))
    }

    /// The samples the subscriber was handed so far.
    pub(crate) fn received(&self) -> usize {
        self.received.load(Ordering::Relaxed)
    }

    /// One tick of the application: the marker, the put and the delete it is asked, then what [`MeshTell::step`] tells of the
    /// publisher's reading of its subscribers and of the samples counted, and the subscriber
    /// retracted where it decides so. The lines of what changed come back.
    pub(crate) fn tick(&mut self) -> Vec<String> {
        let mut lines = Vec::new();
        let matching = self.publisher.as_ref().map(|publisher| {
            if let Err(e) = publisher.put(MESH_DATA).wait() {
                lines.push(format!(
                    "wz-ap-demo peer: the put on {} was refused: {e}",
                    publisher.key_expr()
                ));
            }
            publisher
                .matching_status()
                .wait()
                .is_ok_and(|status| status.matching())
        });
        if let Some((key, payload)) = &self.asks.put {
            if let Err(e) = self.session.put(key.as_str(), payload.as_str()).wait() {
                lines.push(format!(
                    "wz-ap-demo peer: the put on {key} was refused: {e}"
                ));
            }
        }
        if let Some(key) = &self.asks.delete {
            if let Err(e) = self.session.delete(key.as_str()).wait() {
                lines.push(format!(
                    "wz-ap-demo peer: the delete of {key} was refused: {e}"
                ));
            }
        }
        let retract_after_data = self.asks.unsubscribe_after_data && self.subscriber.is_some();
        let (told, retract) = self
            .tell
            .step(matching, self.received(), retract_after_data);
        lines.extend(told);
        if let Some(subscriber) = retract.then(|| self.subscriber.take()).flatten() {
            let key = self.asks.subscribe.as_deref().unwrap_or_default();
            match subscriber.undeclare().wait() {
                Ok(()) => lines.push(format!("wz-ap-demo peer: undeclared subscriber {key}")),
                Err(e) => lines.push(format!(
                    "wz-ap-demo peer: the subscriber {key} could not be undeclared: {e}"
                )),
            }
        }
        lines
    }
}

/// The lines of `events`, in their order. A face that came up is told at the address of a link its
/// peer has now; a face that already went down again has none.
fn face_lines(
    session: &Session,
    faces: &mut FaceNumbers,
    events: impl Iterator<Item = zenoh::session::TransportEvent>,
) -> Vec<String> {
    events
        .filter_map(|event| {
            let transport = event.transport();
            let zid = transport.zid().to_string();
            match event.kind() {
                SampleKind::Put => {
                    let address = session
                        .info()
                        .links()
                        .wait()
                        .find(|link| link.zid() == transport.zid())
                        .map_or_else(
                            || String::from("?"),
                            |link| link.dst().address().as_str().to_owned(),
                        );
                    let whatami = format!("{:?}", transport.whatami());
                    Some(faces.came_up(&zid, &whatami, &address))
                }
                SampleKind::Delete => faces.went_down(&zid),
            }
        })
        .collect()
}

/// The lines that tell where a node whose configuration is `config` serves its admin space, and
/// under which permits, in the tokio mesh's words; none where it hosts none.
fn admin_lines(config: &Config, zid: &str) -> Vec<String> {
    let read = |key: &str| config.get_json(key).unwrap_or_default();
    if read("adminspace/enabled") != "true" {
        return Vec::new();
    }
    let root = format!("@/{zid}/{}", read("mode").trim_matches('"'));
    vec![
        format!(
            "wz-ap-demo peer: adminspace read permit = {}",
            read("adminspace/permissions/read")
        ),
        format!("wz-ap-demo peer: adminspace config GET at {root}/config"),
        format!(
            "wz-ap-demo peer: adminspace write permit = {}",
            read("adminspace/permissions/write")
        ),
        format!("wz-ap-demo peer: adminspace config WRITE at {root}/config/**"),
    ]
}

/// Run the mesh node `mesh` asks until the shutdown signal, as the tokio mesh does on its own
/// engine.
pub(crate) async fn run(mesh: CoopMesh) -> io::Result<()> {
    let refused = mesh.refused();
    if !refused.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            format!("the cooperative mesh does not carry {}", refused.join(", ")),
        ));
    }
    #[cfg(feature = "session-close-ingress")]
    let lifecycle = mesh
        .lifecycle
        .as_ref()
        .map(MeshLifecycle::policy)
        .transpose()?;
    let config = mesh.config()?;
    let session = zenoh::open(config.clone())
        .wait()
        .map_err(io::Error::other)?;
    log::info!("wz-ap-demo peer: zid {}", session.zid());
    // The events are told from the ticks: the listener's callback runs on the engine's turn.
    let (told, face_events) = std::sync::mpsc::channel();
    let _faces = session
        .info()
        .transport_events_listener()
        .history(true)
        .callback(move |event| {
            // The receiver lives as long as the run, which ends with the listener.
            let _ = told.send(event);
        })
        .wait()
        .map_err(io::Error::other)?;
    let mut faces = FaceNumbers::default();
    let (listen, dials) = (mesh.listen, mesh.connect.len());
    let (publishes, subscribes) = (mesh.app.publish.is_some(), mesh.app.subscribe.is_some());
    let mut app = declared_then_listening(
        &session,
        || {
            let (app, declared) = MeshApp::declare(&session, mesh.app)?;
            for line in declared {
                log::info!("{line}");
            }
            #[cfg(feature = "session-close-ingress")]
            if let Some(policy) = lifecycle {
                for line in host_lifecycle(&session, policy)? {
                    log::info!("{line}");
                }
            }
            Ok(app)
        },
        |locators| {
            let mut lines = vec![listening_line(
                locators, &listen, dials, publishes, subscribes,
            )];
            lines.extend(admin_lines(&config, &session.zid().to_string()));
            lines
        },
        log_line,
    )?;
    let shutdown = crate::shutdown::shutdown_signal();
    tokio::pin!(shutdown);
    let mut tick = tokio::time::interval(APP_TICK);
    loop {
        tokio::select! {
            biased;
            () = &mut shutdown => break,
            _ = tick.tick() => {
                for line in face_lines(&session, &mut faces, face_events.try_iter()) {
                    log::info!("{line}");
                }
                for line in app.tick() {
                    log::info!("{line}");
                }
            }
        }
    }
    log::info!(
        "wz-ap-demo peer: shutdown; {} data push(es) received",
        app.received()
    );
    drop(app);
    session.close().wait().map_err(io::Error::other)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| (*w).to_owned()).collect()
    }

    fn read(config: &Config, key: &str) -> String {
        config
            .get_json(key)
            .unwrap_or_else(|e| panic!("{key}: {e}"))
    }

    fn mesh(listen: &[&str], connect: &[&str], as_client: bool) -> CoopMesh {
        CoopMesh {
            listen: words(listen),
            connect: words(connect),
            as_client,
            zid: None,
            linkstate: false,
            app: MeshAppAsks::default(),
            tuning: TransportTuning::default(),
            timestamping: NodeTimestamping::default(),
            connect_phase: ConnectPhase::default(),
            material: Vec::new(),
            lifecycle: None,
            asked: asked(&[]).expect("nothing asked"),
        }
    }

    /// The members `args` state on a node whose phases, aggregates, partition and metadata are
    /// unstated.
    fn asked(args: &[&str]) -> Result<Vec<(&'static str, String)>, String> {
        asked_members(
            &words(args),
            &NodeAsks {
                aggregation: &Default::default(),
                #[cfg(feature = "zenoh-config")]
                south: &wz::runtime_tokio::region_partition::SouthPartition::Auto,
                metadata: None,
                connect_exit: None,
                listen_timeout: None,
                listen_exit: None,
                listen_retry: None,
            },
        )
    }

    /// The configuration of a peer whose arguments are `args`.
    fn configured(args: &[&str]) -> Config {
        let mut node = mesh(&["127.0.0.1:0"], &[], false);
        node.asked = asked(args).unwrap_or_else(|e| panic!("{args:?}: {e}"));
        node.config().unwrap_or_else(|e| panic!("{args:?}: {e}"))
    }

    /// A peer listens on every endpoint of its list and dials every `--connect` endpoint, a
    /// scheme-less address read as tcp, scouting for nobody; with the build's tuning and nothing
    /// stated it writes nothing more. Turned red by an endpoint dropped or written to the
    /// other list, or a role other than the peer's.
    #[test]
    fn a_peer_listens_on_its_list_and_dials_its_peers() {
        let peer = mesh(
            &["127.0.0.1:7447", "udp/127.0.0.1:7448"],
            &["tcp/127.0.0.1:7449", "127.0.0.1:7450"],
            false,
        );
        assert!(peer.refused().is_empty(), "{:?}", peer.refused());
        let config = peer.config().expect("configures");
        assert_eq!(read(&config, "mode"), r#""peer""#);
        assert_eq!(
            read(&config, "listen/endpoints"),
            r#"["tcp/127.0.0.1:7447","udp/127.0.0.1:7448"]"#
        );
        assert_eq!(
            read(&config, "connect/endpoints"),
            r#"["tcp/127.0.0.1:7449","tcp/127.0.0.1:7450"]"#
        );
        assert_eq!(read(&config, "scouting/multicast/enabled"), "false");
        let default = Config::default();
        for key in [
            "transport/link/tx/lease",
            "transport/link/tx/batch_size",
            "connect/retry",
            "timestamping/enabled",
        ] {
            assert_eq!(read(&config, key), read(&default, key), "{key}");
        }
    }

    /// A client node is a client that listens as well as it dials its router. Turned red by the
    /// client's role written as a peer's, or its listen endpoints dropped.
    #[test]
    fn a_client_node_is_a_client_that_listens_and_dials_its_router() {
        let node = mesh(&["127.0.0.1:7451"], &["127.0.0.1:7447"], true);
        assert!(node.refused().is_empty(), "{:?}", node.refused());
        let config = node.config().expect("configures");
        assert_eq!(read(&config, "mode"), r#""client""#);
        assert_eq!(
            read(&config, "listen/endpoints"),
            r#"["tcp/127.0.0.1:7451"]"#
        );
        assert_eq!(
            read(&config, "connect/endpoints"),
            r#"["tcp/127.0.0.1:7447"]"#
        );
    }

    /// A stated id, connect phase and timestamping reach their keys. Turned red by any of them
    /// left unwritten, which opens the node under upstream's defaults while the operator stated
    /// others.
    #[test]
    fn a_stated_id_connect_phase_and_timestamping_are_written() {
        let mut node = mesh(&["127.0.0.1:7447"], &[], false);
        node.zid = Some(vec![0xa1, 0x02]);
        node.connect_phase = ConnectPhase {
            retry: Some(wz::runtime_tokio::retry_period::RetryPolicy {
                period_init_ms: 100,
                period_max_ms: 800,
                period_increase_factor: 2.0,
            }),
            timeout: Some(wz::runtime_tokio::startup_phase::PhaseBudget::from_ms(1500)),
        };
        node.timestamping = NodeTimestamping::from_argv(&words(&["--timestamping", "true"]))
            .expect("a stated timestamping");
        let config = node.config().expect("configures");
        let id = zenoh::session::ZenohId::try_from([0xa1, 0x02].as_slice()).expect("an id");
        assert_eq!(read(&config, "id"), json_text(&id.to_string()));
        assert_eq!(read(&config, "connect/timeout_ms"), "1500");
        let mut stated = Config::default();
        stated
            .insert_json5(
                "connect/retry",
                "{ period_init_ms: 100, period_max_ms: 800, period_increase_factor: 2.0 }",
            )
            .expect("a retry schedule");
        assert_eq!(
            read(&config, "connect/retry"),
            read(&stated, "connect/retry")
        );
        assert_eq!(read(&config, "timestamping/enabled"), "true");
    }

    /// An id that is no zenoh id is refused before anything opens.
    #[test]
    fn a_zid_that_is_no_zenoh_id_is_refused() {
        let mut node = mesh(&["127.0.0.1:7447"], &[], false);
        node.zid = Some(Vec::new());
        assert!(node.config().is_err());
    }

    /// Each flag of the tokio mesh reaches the key of the document that states it, as the value
    /// upstream's document writes there, and the key holds another value without the flag (the
    /// CONTROL). Turned red by a flag read and dropped, or written under another key or as another
    /// value: the node would run without what its operator asked, and say nothing.
    #[test]
    fn a_flag_of_the_tokio_mesh_reaches_its_key() {
        let stated: &[(&[&str], &str, &str)] = &[
            (&["--qos"], "transport/unicast/qos/enabled", "true"),
            (&["--lowlatency"], "transport/unicast/lowlatency", "true"),
            (
                &["--compression"],
                "transport/unicast/compression/enabled",
                "true",
            ),
            (&["--shm"], "transport/shared_memory/enabled", "true"),
            (&["--max-links", "2"], "transport/unicast/max_links", "2"),
            (
                &["--max-sessions", "3"],
                "transport/unicast/max_sessions",
                "3",
            ),
            (
                &["--accept-pending", "7"],
                "transport/unicast/accept_pending",
                "7",
            ),
            (
                &["--accept-timeout-ms", "1234"],
                "transport/unicast/accept_timeout",
                "1234",
            ),
            (
                &["--interest-timeout", "4321"],
                "routing/interests/timeout",
                "4321",
            ),
            (&["--scouting-delay", "77"], "scouting/delay", "77"),
            (
                &["--connect-scouted", "false"],
                "open/return_conditions/connect_scouted",
                "false",
            ),
            (
                &["--drop-future-timestamp", "true"],
                "timestamping/drop_future_timestamp",
                "true",
            ),
            (
                &["--autoconnect"],
                "scouting/gossip/autoconnect",
                r#"["router", "peer", "client"]"#,
            ),
            (
                &["--autoconnect", "--autoconnect-strategy", "greater-zid"],
                "scouting/gossip/autoconnect_strategy",
                r#""greater-zid""#,
            ),
            (&["--scout-listen"], "scouting/multicast/enabled", "true"),
            (
                &["--scout-autoconnect", "router,peer"],
                "scouting/multicast/autoconnect",
                r#"["router", "peer"]"#,
            ),
            (
                &[
                    "--scout-autoconnect",
                    "peer",
                    "--scout-autoconnect-strategy",
                    "to_router=always,to_peer=greater-zid",
                ],
                "scouting/multicast/autoconnect_strategy",
                r#"{ to_router: "always", to_peer: "greater-zid" }"#,
            ),
            (
                &["--scout-listen", "--scout-addr", "224.0.0.225:7447"],
                "scouting/multicast/address",
                r#""224.0.0.225:7447""#,
            ),
            (
                &["--scout-listen", "--scout-iface", "lo"],
                "scouting/multicast/interface",
                r#""lo""#,
            ),
            (
                &["--scout-listen", "--scout-ttl", "4"],
                "scouting/multicast/ttl",
                "4",
            ),
            (
                &["--downsample", "a/**"],
                "downsampling",
                r#"[{ messages: ["put", "delete", "query", "reply"],
                      rules: [{ key_expr: "a/**", freq: 2 }] }]"#,
            ),
            (
                &[
                    "--downsample",
                    "a/**",
                    "--downsample-freq",
                    "0.5",
                    "--downsample-link-protocol",
                    "tcp",
                    "--downsample-interface",
                    "lo",
                ],
                "downsampling",
                r#"[{ messages: ["put", "delete", "query", "reply"], link_protocols: ["tcp"],
                      interfaces: ["lo"], rules: [{ key_expr: "a/**", freq: 0.5 }] }]"#,
            ),
            (
                &["--max-payload", "8"],
                "low_pass_filter",
                r#"[{ messages: ["put", "delete", "query", "reply"], key_exprs: ["**"],
                      size_limit: 8 }]"#,
            ),
            (&["--config-queryable"], "adminspace/enabled", "true"),
            (&["--config-writable"], "adminspace/enabled", "true"),
            (
                &["--config-queryable", "--no-admin-read"],
                "adminspace/permissions/read",
                "false",
            ),
            (
                &["--config-writable", "--config-write-permit"],
                "adminspace/permissions/write",
                "true",
            ),
        ];
        let unasked = configured(&[]);
        for (args, key, value) in stated {
            let mut document = Config::default();
            document.insert_json5(key, value).expect("a stated key");
            let written = read(&configured(args), key);
            assert_eq!(written, read(&document, key), "{args:?}");
            assert_ne!(written, read(&unasked, key), "CONTROL: {key}");
        }
        assert!(read(&configured(&["--acl-deny", "a/**"]), "access_control").contains("a/**"));
    }

    /// What upstream does unasked and the tokio mesh on a flag alone is stated off: the node offers
    /// no QoS and no shared memory, joins no scouting group and dials nobody gossip names. Turned
    /// red by any left to the default, which opens links the arguments did not ask for.
    #[test]
    fn what_no_flag_asks_is_stated_off() {
        let unasked = configured(&[]);
        for (key, value) in [
            ("transport/unicast/qos/enabled", "false"),
            ("transport/shared_memory/enabled", "false"),
            ("scouting/multicast/enabled", "false"),
            ("scouting/gossip/autoconnect", "[]"),
            ("adminspace/enabled", "false"),
        ] {
            assert_eq!(read(&unasked, key), value, "{key}");
        }
        let answers = configured(&["--scout-listen"]);
        assert_eq!(read(&answers, "scouting/multicast/listen"), "true");
        assert_eq!(read(&answers, "scouting/multicast/autoconnect"), "[]");
        let dials = configured(&["--scout-autoconnect", "none"]);
        assert_eq!(read(&dials, "scouting/multicast/listen"), "false");
        assert_eq!(read(&dials, "scouting/multicast/autoconnect"), "[]");
    }

    /// The phases, the aggregates and the metadata `main` read reach their keys, and the metadata
    /// only on a node that hosts an admin space. Turned red by one left unwritten.
    #[test]
    fn what_main_read_of_the_arguments_reaches_its_key() {
        let aggregation = crate::args::declaration_aggregation_flags(&words(&[
            "--aggregation-subscribers",
            r#"["a/**"]"#,
        ]))
        .expect("a list of keys");
        let metadata = crate::args::metadata_flag(&words(&["--metadata", r#"{ name: "n" }"#]))
            .expect("a JSON5 value");
        let mut node = mesh(&["127.0.0.1:0"], &[], false);
        node.asked = asked_members(
            &words(&["--config-queryable"]),
            &NodeAsks {
                aggregation: &aggregation,
                #[cfg(feature = "zenoh-config")]
                south: &wz::runtime_tokio::region_partition::SouthPartition::Auto,
                metadata: metadata.as_ref(),
                connect_exit: Some(true),
                listen_timeout: Some(wz::runtime_tokio::startup_phase::PhaseBudget::from_ms(900)),
                listen_exit: Some(false),
                listen_retry: Some(wz::runtime_tokio::retry_period::RetryPolicy {
                    period_init_ms: 10,
                    period_max_ms: 40,
                    period_increase_factor: 2.0,
                }),
            },
        )
        .expect("members");
        let config = node.config().expect("configures");
        for (key, value) in [
            ("aggregation/subscribers", r#"["a/**"]"#),
            ("metadata", r#"{ name: "n" }"#),
            ("connect/exit_on_failure", "true"),
            ("listen/timeout_ms", "900"),
            ("listen/exit_on_failure", "false"),
            (
                "listen/retry",
                "{ period_init_ms: 10, period_max_ms: 40, period_increase_factor: 2.0 }",
            ),
        ] {
            let mut document = Config::default();
            document.insert_json5(key, value).expect("a stated key");
            assert_eq!(read(&config, key), read(&document, key), "{key}");
        }
    }

    /// A node that hosts its admin space tells the keys it serves and the permits it serves them
    /// under, and one that hosts none tells nothing (the CONTROL). Turned red by a key under another
    /// role or a permit told as the other's.
    #[test]
    fn a_hosted_admin_space_is_told_with_its_permits() {
        assert!(admin_lines(&configured(&[]), "a1").is_empty());
        assert_eq!(
            admin_lines(
                &configured(&[
                    "--config-queryable",
                    "--config-write-permit",
                    "--no-admin-read"
                ]),
                "a1"
            ),
            [
                "wz-ap-demo peer: adminspace read permit = false",
                "wz-ap-demo peer: adminspace config GET at @/a1/peer/config",
                "wz-ap-demo peer: adminspace write permit = true",
                "wz-ap-demo peer: adminspace config WRITE at @/a1/peer/config/**",
            ]
        );
    }

    /// A flag that qualifies one that is not there, two that exclude each other, and a value that
    /// is none are refused by the flag. Turned red by one read as asking nothing.
    #[test]
    fn a_flag_that_states_nothing_is_refused_by_name() {
        for (args, named) in [
            (&["--qos", "--lowlatency"][..], "--lowlatency"),
            (&["--max-links", "0"], "--max-links"),
            (&["--max-sessions", "many"], "--max-sessions"),
            (&["--connect-scouted", "maybe"], "--connect-scouted"),
            (
                &["--autoconnect-strategy", "always"],
                "--autoconnect-strategy",
            ),
            (
                &["--scout-autoconnect-strategy", "always"],
                "--scout-autoconnect-strategy",
            ),
            (&["--scout-ttl", "3"], "--scout-ttl"),
            (&["--downsample-freq", "3"], "--downsample-freq"),
            (
                &["--downsample", "a", "--downsample-freq", "often"],
                "--downsample-freq",
            ),
            (&["--max-payload", "big"], "--max-payload"),
        ] {
            let refused = asked(args).expect_err("refused");
            assert!(refused.contains(named), "{args:?}: {refused}");
        }
    }

    /// The application is read of its flags: its band, a put of its own key and a delete, and half
    /// of a put is refused. Turned red by a flag dropped or the two bands resolved to the lower.
    #[test]
    fn the_application_is_read_of_its_flags() {
        let read = |args: &[&str]| MeshAppAsks::from_args(&words(args));
        assert_eq!(read(&[]), Ok(MeshAppAsks::default()));
        assert_eq!(
            read(&[
                "--publish",
                "a",
                "--low",
                "--express-high",
                "--put-key",
                "b",
                "--put-payload",
                "v",
                "--del-key",
                "c",
                "--subscribe",
                "d",
                "--unsubscribe-after-data",
            ]),
            Ok(MeshAppAsks {
                publish: Some("a".to_owned()),
                band: Some(MeshBand::ExpressHigh),
                put: Some(("b".to_owned(), "v".to_owned())),
                delete: Some("c".to_owned()),
                subscribe: Some("d".to_owned()),
                unsubscribe_after_data: true,
            })
        );
        assert_eq!(
            read(&["--low"]).map(|asks| asks.band),
            Ok(Some(MeshBand::Low))
        );
        for half in [["--put-key", "b"], ["--put-payload", "v"]] {
            assert!(read(&half).is_err(), "{half:?}");
        }
    }

    /// The material and the lifecycle queries the arguments ask reach the configuration and the run;
    /// a declaration with no queries to grant and `--tls-mtls` with no root are refused by name.
    /// Turned red by a member under another key, or by either refused pair read as asking nothing.
    #[test]
    fn the_material_and_the_lifecycle_queries_are_read_of_the_arguments() {
        let args = words(&[
            "--tls-cert",
            "me.pem",
            "--tls-key",
            "me.key",
            "--tls-mtls",
            "--tls-ca",
            "clients.pem",
            "--tls-connect-cert",
            "dial.pem",
        ]);
        let mut node = mesh(&["tls/127.0.0.1:7447"], &[], false);
        node.material = crate::coop_demo::mesh_material(&args).expect("one of each");
        let config = node.config().expect("configures");
        for (key, value) in [
            ("listen_certificate", r#""me.pem""#),
            ("listen_private_key", r#""me.key""#),
            ("root_ca_certificate", r#""clients.pem""#),
            ("connect_certificate", r#""dial.pem""#),
            ("enable_mtls", "true"),
        ] {
            assert_eq!(
                read(&config, &format!("transport/link/tls/{key}")),
                value,
                "{key}"
            );
        }
        let rootless = crate::coop_demo::mesh_material(&words(&["--tls-mtls"]))
            .expect_err("no root to verify against")
            .to_string();
        assert!(rootless.contains("--tls-ca"), "{rootless}");

        assert_eq!(MeshLifecycle::from_args(&args), Ok(None));
        assert_eq!(
            MeshLifecycle::from_args(&words(&["--node-declaration", "node.toml"])),
            Err("--node-declaration requires --session-lifecycle")
        );
        let asked = MeshLifecycle::from_args(&words(&["--session-lifecycle"])).expect("asked");
        assert_eq!(asked, Some(MeshLifecycle::default()));
        node.lifecycle = asked;
        assert_eq!(
            node.refused().is_empty(),
            cfg!(feature = "session-close-ingress")
        );
        let mut client = mesh(&["127.0.0.1:0"], &["127.0.0.1:7447"], true);
        client.lifecycle = Some(MeshLifecycle::default());
        assert_eq!(
            client.refused()[0],
            "--session-lifecycle on a --client-node"
        );
    }

    /// A declaration that cannot be read is refused by its file before the node opens, and a node
    /// key that cannot be read is not. Turned red by an unreadable declaration read as one that
    /// grants nothing.
    #[cfg(feature = "session-close-ingress")]
    #[test]
    fn an_unreadable_declaration_is_refused_by_its_file() {
        let absent = MeshLifecycle {
            declaration: Some("no-such-dir/node.toml".to_owned()),
            node_key: None,
        };
        let refused = absent.policy().expect_err("no such file").to_string();
        assert!(
            refused.starts_with("--node-declaration no-such-dir/node.toml: "),
            "{refused}"
        );
        let keyless = MeshLifecycle {
            declaration: None,
            node_key: Some("no-such-dir/node.key".to_owned()),
        };
        assert_eq!(keyless.policy().expect("hosted").grant_count(), 0);
    }

    /// The faces are numbered from zero in the order they came up, a face goes down under the
    /// number and the address it came up with, and a zid with no face up goes down with no line.
    /// Turned red by a number given twice, or by the wrong face taken down.
    #[test]
    fn a_face_goes_down_under_the_number_it_came_up_with() {
        let mut faces = FaceNumbers::default();
        assert_eq!(
            faces.came_up("a1", "Client", "127.0.0.1:1"),
            "wz-ap-demo peer: face 0 UP (peer 127.0.0.1:1, zid a1) whatami Some(Client)"
        );
        assert!(faces
            .came_up("b2", "Peer", "127.0.0.1:2")
            .starts_with("wz-ap-demo peer: face 1 UP "));
        assert_eq!(
            faces.went_down("a1").as_deref(),
            Some("wz-ap-demo peer: face 0 DOWN (peer 127.0.0.1:1)")
        );
        assert_eq!(faces.went_down("a1"), None);
        assert!(faces
            .came_up("a1", "Client", "127.0.0.1:3")
            .contains(" face 2 UP "));
        assert_eq!(
            faces.went_down("a1").as_deref(),
            Some("wz-ap-demo peer: face 2 DOWN (peer 127.0.0.1:3)"),
            "with the face of b2, up before it, still up"
        );
        assert_eq!(
            faces.went_down("b2").as_deref(),
            Some("wz-ap-demo peer: face 1 DOWN (peer 127.0.0.1:2)")
        );
    }

    /// The link-state extension, a tuning the configuration does not carry, a mode with nothing to
    /// listen on and a client node with nothing to dial are each refused by name.
    #[test]
    fn what_the_cooperative_mesh_cannot_open_is_refused_by_name() {
        let mut linkstate = mesh(&["127.0.0.1:0"], &[], false);
        linkstate.linkstate = true;
        assert!(linkstate.refused()[0].starts_with("--peer-mode linkstate"));
        let mut tuned = mesh(&["127.0.0.1:0"], &[], false);
        tuned.tuning.lease_ms += 1_000;
        assert!(tuned.refused().is_empty(), "a lease is carried");
        tuned.tuning.tx_queue.expiry_keeps_session = !tuned.tuning.tx_queue.expiry_keeps_session;
        assert_eq!(tuned.refused(), vec![TUNING_NOT_CARRIED.to_owned()]);
        let deaf = mesh(&[], &["127.0.0.1:7447"], false);
        assert_eq!(deaf.refused(), vec!["--peer with no endpoint to listen on"]);
        let lone = mesh(&["127.0.0.1:0"], &[], true);
        assert_eq!(
            lone.refused(),
            vec!["--client-node with no --connect (a client dials its router)"]
        );
    }

    /// The listening line names the address of the first locator the node's ports got, the
    /// endpoint as written where none was listed, as the tokio mesh names it, which the legs read
    /// the port from. Turned red by the transport left in the address or a locator's metadata
    /// kept.
    #[test]
    fn the_listening_line_names_where_the_node_is_reached() {
        let line = listening_line(
            &words(&["tcp/127.0.0.1:41000?iface=lo", "tcp/10.0.0.1:41000"]),
            &words(&["127.0.0.1:0"]),
            2,
            true,
            false,
        );
        assert_eq!(
            line,
            "wz-ap-demo peer: listening on 127.0.0.1:41000; dialing 2 configured peer(s) on the \
             cooperative engine (publishing)"
        );
        assert!(
            listening_line(&[], &words(&["127.0.0.1:7447"]), 0, false, true)
                .starts_with("wz-ap-demo peer: listening on 127.0.0.1:7447; dialing 0 ")
        );
    }

    /// A publishing node tells the first subscriber it reads and the loss of the subscribers once
    /// read, each once, and a node that publishes nothing tells neither. Turned red by an edge told
    /// at every tick, a withdrawal told before anything was learned, or a reading of no publisher
    /// told as one.
    #[test]
    fn the_publishers_reading_is_told_at_its_edges() {
        let learned =
            "wz-ap-demo peer: publisher learned subscriber interest (a matching subscriber)";
        let withdrawn = "wz-ap-demo peer: publisher subscriber interest withdrawn";
        let mut tell = MeshTell::new();
        let told: Vec<Vec<String>> = [false, true, true, false, false, true]
            .into_iter()
            .map(|matching| tell.step(Some(matching), 0, false).0)
            .collect();
        let none: Vec<String> = Vec::new();
        assert_eq!(
            told,
            vec![
                none.clone(),
                vec![learned.to_owned()],
                none.clone(),
                vec![withdrawn.to_owned()],
                none.clone(),
                none.clone(),
            ],
            "nothing before a subscriber, each edge once, nothing after the withdrawal"
        );
        let mut silent = MeshTell::new();
        for _ in 0..3 {
            assert_eq!(silent.step(None, 0, false), (none.clone(), false));
        }
    }

    /// The samples counted are told where the count rose, with the count, after the publisher's
    /// line of the same tick. Turned red by a count told at every tick or not at all, or a tick's
    /// lines in another order.
    #[test]
    fn the_samples_are_told_where_their_count_rose() {
        let mut tell = MeshTell::new();
        assert!(tell.step(None, 0, false).0.is_empty(), "CONTROL: no sample");
        assert_eq!(
            tell.step(Some(true), 2, false).0,
            vec![
                "wz-ap-demo peer: publisher learned subscriber interest (a matching subscriber)"
                    .to_owned(),
                "wz-ap-demo peer: received mesh data (2 push(es))".to_owned(),
            ]
        );
        assert!(tell.step(Some(true), 2, false).0.is_empty(), "no rise");
        assert_eq!(
            tell.step(Some(true), 3, false).0,
            vec!["wz-ap-demo peer: received mesh data (3 push(es))".to_owned()]
        );
    }

    /// The subscriber is retracted once a sample came and the mesh asks it, never before a sample
    /// and never where it is not asked (no `--unsubscribe-after-data`, or retracted already).
    /// Turned red by a retraction before data or one that ignores what the tick was asked.
    #[test]
    fn the_subscriber_is_retracted_once_a_sample_came_where_asked() {
        let mut tell = MeshTell::new();
        assert!(!tell.step(None, 0, true).1, "no sample yet");
        assert!(tell.step(None, 1, true).1, "a sample came");
        assert!(!tell.step(None, 2, false).1, "not asked");
        let mut unasked = MeshTell::new();
        assert!(!unasked.step(None, 5, false).1, "CONTROL: never asked");
    }
}
