// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Open-debt item 900 — `--sessions <file>`: the document that starts SEVERAL
//! local sessions in one demo process (a client session towards a router and a
//! peer session in a multicast group, for one).
//!
//! # The document
//!
//! A JSON5 object holding the `sessions:` list of a deploy machine
//! (`scripts/lib/deploy_sessions.py` documents every key) plus the machine's
//! default `zid`:
//!
//! ```text
//! {
//!   zid: "a1b2c3d4",                       // optional; every session inherits it
//!   sessions: [
//!     { name: "to_router", mode: "client", transport: "unicast",
//!       connect: { endpoints: ["tcp/192.0.2.10:7447"] } },
//!     { name: "group", mode: "peer", transport: "multicast",
//!       group: { endpoint: "udp/224.0.0.224:7446#iface=eth0",
//!                join_interval_ms: 2500, lease_ms: 10000 } },
//!   ],
//! }
//! ```
//!
//! A unicast session may also carry `driver` ([`crate::sessions_driver`], the
//! traffic it generates) and `scouting` ([`crate::sessions_scouting`], the
//! Scouts it answers). Neither is a deploy key: both are taken out before the
//! shared rules read the document and judged on their own.
//!
//! # One rule set
//!
//! The rules are `deploy_sessions.py`'s, read in its AP column (an AP session's
//! link is its own endpoint, so `link` is optional and one session holds one
//! endpoint; per-session `limits` and `buffer_pools` are refused, because the AP
//! runtime has nothing per session to apply them to). This module MIRRORS them
//! rather than calling Python, and the two are held together by one case file,
//! `scripts/lib/deploy_sessions_ap_cases.json`: the validator's `--selftest` and
//! this module's `parity_tests` judge the same documents against the same refused key paths,
//! so a rule either side loses or gains reds one of them.
//!
//! What the validator cannot know is what THIS build can run: a multicast
//! session needs the `transport-multicast` feature, an `#iface=` tail needs
//! `locator-iface`, and an endpoint's scheme needs its link compiled in.
//! [`SessionsPlan::build_refusals`] answers that, after the rules, with the same
//! dotted key paths.

use std::collections::BTreeSet;
use std::fmt;
use std::net::IpAddr;

use wz::runtime_tokio::json5::{self, number_as_u64, Json5Value};

/// The keys a session may carry, `deploy_sessions.py`'s `SESSION_KEYS`.
const SESSION_KEYS: &[&str] = &[
    "name",
    "mode",
    "transport",
    "link",
    "zid",
    "connect",
    "listen",
    "accept",
    "group",
    "limits",
    "buffer_pools",
    "heap_budget_bytes",
];
const UNICAST_ONLY: &[&str] = &["connect", "listen", "accept"];
const MULTICAST_ONLY: &[&str] = &["group"];
const GROUP_KEYS: &[&str] = &["endpoint", "join_interval_ms", "lease_ms"];
/// The keys of the document itself. Everything else a deploy machine carries
/// (`platform`, `links`, `limits`, pools) describes hardware this process does
/// not have, so it is refused rather than read and ignored.
const DOCUMENT_KEYS: &[&str] = &["zid", "sessions"];

/// A group's JOIN interval when the document names none: upstream's
/// (`commons/zenoh-config/src/defaults.rs` @ `join_interval: Some(2500),`).
pub(crate) const DEFAULT_JOIN_INTERVAL_MS: u64 = 2_500;
/// A group's lease when the document names none: upstream's link lease, which
/// its multicast manager reads (`commons/zenoh-config/src/defaults.rs` @
/// `lease: 10_000,`).
pub(crate) const DEFAULT_GROUP_LEASE_MS: u64 = 10_000;

/// One refused key: its dotted path from the top of the document, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Refusal {
    pub(crate) path: String,
    pub(crate) why: String,
}

impl Refusal {
    pub(crate) fn new(path: impl Into<String>, why: impl Into<String>) -> Self {
        Refusal {
            path: path.into(),
            why: why.into(),
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.path, self.why)
    }
}

/// The role a session announces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    Client,
    Peer,
}

impl Mode {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Mode::Client => "client",
            Mode::Peer => "peer",
        }
    }
}

/// The one link a session holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SessionLink {
    /// A unicast session that dials: the endpoints are tried in order and the
    /// first that opens is the session's link, as an upstream client connects.
    Connect { endpoints: Vec<String> },
    /// A unicast session that listens on one endpoint and holds up to
    /// `max_sessions` accepted sessions at once (`accept.max_sessions`, 1 when
    /// absent).
    Listen {
        endpoint: String,
        max_sessions: usize,
    },
    /// A multicast session joined to one group.
    Group {
        endpoint: String,
        join_interval_ms: u64,
        lease_ms: u64,
    },
}

impl SessionLink {
    pub(crate) fn transport(&self) -> &'static str {
        match self {
            SessionLink::Connect { .. } | SessionLink::Listen { .. } => "unicast",
            SessionLink::Group { .. } => "multicast",
        }
    }
}

/// One session the document starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SessionSpec {
    /// The session's position in the list, which every key path names.
    pub(crate) index: usize,
    pub(crate) name: String,
    pub(crate) mode: Mode,
    /// The session's own zid, else the document's, as written (zenoh's
    /// printed form). `None`: the session draws a random one at start.
    pub(crate) zid: Option<String>,
    pub(crate) link: SessionLink,
    /// The traffic this session generates once it serves (see
    /// [`crate::sessions_driver`]); empty for a session that only holds its link.
    pub(crate) driver: Vec<crate::sessions_driver::DriverEntry>,
    /// The scouting group this session answers Scouts on (see
    /// [`crate::sessions_scouting`]); `None` for a session that is not to be found.
    pub(crate) scouting: Option<crate::args::ScoutSocketArgs>,
    /// The policy a multicast session is held to (see [`crate::sessions_access`]); `None`
    /// for a session that asks for none.
    pub(crate) access: Option<crate::sessions_access::AccessSpec>,
}

/// Every session of a document that passed the rules, in start order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SessionsPlan {
    pub(crate) sessions: Vec<SessionSpec>,
}

/// What this build of the demo can run, which the rules cannot know.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BuildCapabilities {
    /// A multicast session (`transport-multicast`).
    pub(crate) multicast: bool,
    /// An `#iface=` tail on a group endpoint (`locator-iface`).
    pub(crate) iface: bool,
    /// A session that answers Scouts (`scouting-responder`).
    pub(crate) scouting_responder: bool,
    /// A multicast session held to a policy (`access-acl-multicast`).
    pub(crate) access_multicast: bool,
    /// The driver roles this build plays (see [`crate::sessions_driver::roles`]).
    pub(crate) driver_roles: Vec<&'static str>,
    /// The unicast link schemes compiled in.
    pub(crate) schemes: Vec<&'static str>,
    /// Whether the sessions run on the zenoh API over the cooperative engine (`--coop-engine`),
    /// which refuses what it does not carry (see `coop_refusals`).
    pub(crate) coop_engine: bool,
}

impl BuildCapabilities {
    pub(crate) fn of_this_build() -> Self {
        BuildCapabilities {
            multicast: cfg!(feature = "transport-multicast"),
            iface: cfg!(feature = "locator-iface"),
            scouting_responder: cfg!(feature = "scouting-responder"),
            access_multicast: cfg!(feature = "access-acl-multicast"),
            driver_roles: crate::sessions_driver::available_words(),
            schemes: wz::runtime_tokio::compiled_in_link_schemes().to_vec(),
            coop_engine: false,
        }
    }

    /// What this build runs on the engine the command line chose: `coop_engine` is true only in
    /// a build with `engine-coop`, the document flag refusing it in any other
    /// (`DocumentArgs`).
    pub(crate) fn of_this_build_on(coop_engine: bool) -> Self {
        #[cfg(feature = "engine-coop")]
        if coop_engine {
            return Self::of_this_build().on_the_cooperative_engine();
        }
        #[cfg(not(feature = "engine-coop"))]
        let _ = coop_engine;
        Self::of_this_build()
    }

    /// The same build on the cooperative engine: the roles it plays there, and the links the
    /// zenoh crate carries ([`coop_schemes`]).
    #[cfg(feature = "engine-coop")]
    fn on_the_cooperative_engine(self) -> Self {
        BuildCapabilities {
            driver_roles: crate::sessions_driver::coop_words(),
            schemes: coop_schemes(wz::zenoh_family::zenoh::FEATURES),
            coop_engine: true,
            ..self
        }
    }
}

/// The unicast link schemes the cooperative engine's host links carry, read off the zenoh crate's
/// `FEATURES` (`wz-zenoh`'s `api::session::coop_engine`, `mod links`): tcp always, and each other
/// where the crate carries its link and the host has the sockets it is made of.
#[cfg(feature = "engine-coop")]
fn coop_schemes(features: &str) -> Vec<&'static str> {
    let carries = |feature: &str| {
        features
            .split_whitespace()
            .any(|word| word.strip_prefix("zenoh/") == Some(feature))
    };
    let mut schemes = vec!["tcp"];
    for (feature, scheme, host) in [
        ("transport_udp", "udp", true),
        ("transport_tls", "tls", true),
        ("transport_quic", "quic", true),
        ("transport_ws", "ws", true),
        ("transport_serial", "serial", true),
        (
            "transport_unixpipe",
            "unixpipe",
            cfg!(any(
                target_os = "linux",
                target_os = "android",
                target_os = "macos"
            )),
        ),
        (
            "transport_unixsock-stream",
            "unixsock-stream",
            cfg!(not(windows)),
        ),
        ("transport_vsock", "vsock", cfg!(target_os = "linux")),
    ] {
        if host && carries(feature) {
            schemes.push(scheme);
        }
    }
    schemes
}

/// What `session` asks that the cooperative engine does not carry, by key path. Each is a row
/// of the sessions table of docs/design/tokio-engine-exit.md, T9, until the engine carries it.
fn coop_refusals(path: &str, session: &SessionSpec, out: &mut Vec<Refusal>) {
    const ON_COOP: &str = "on the cooperative engine (--coop-engine)";
    if session.access.is_some() {
        out.push(Refusal::new(
            format!("{path}.access"),
            format!("holding a multicast group to a policy is not carried {ON_COOP}"),
        ));
    }
    if let SessionLink::Group { .. } = session.link {
        out.push(Refusal::new(
            format!("{path}.transport"),
            format!("a multicast session is not carried {ON_COOP}"),
        ));
    }
}

/// The one argument a document flag takes beside its file: the engine its sessions run on is,
/// like the document, the whole process's.
const COOP_ENGINE: &str = "--coop-engine";

/// A document flag's command line: the file, and whether its sessions run on the zenoh API over
/// the cooperative engine (`--coop-engine`, a build with `engine-coop` whose zenoh crate runs
/// that engine).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DocumentArgs {
    pub(crate) path: String,
    pub(crate) coop_engine: bool,
}

/// The `--sessions <file>` command line, or `None` when the flag is absent.
///
/// The document describes the WHOLE process, so the flag takes nothing beside
/// it but the engine: every other flag configures the one node a single-session run mode
/// starts, and none of them says which of several sessions it would mean.
/// Refusing the combination, rather than applying a flag to every session or to
/// none, is what keeps each existing flag meaning exactly what it meant.
pub(crate) fn sessions_flag(argv: &[String]) -> Option<Result<DocumentArgs, String>> {
    document_flag(argv, "--sessions")
}

/// The `--check-sessions <file>` command line, or `None` when the flag is absent.
///
/// The same document and the same rules as `--sessions`, judged and not started:
/// it takes a file and nothing beside it but the engine, for the reason [`sessions_flag`] gives.
pub(crate) fn check_sessions_flag(argv: &[String]) -> Option<Result<DocumentArgs, String>> {
    document_flag(argv, "--check-sessions")
}

/// The `--device-requires <file>` command line, or `None` when the flag is absent.
///
/// The same document judged as `--check-sessions` judges it, answered with what a
/// `--sessions` run of it asks of the operating system: it takes a file and
/// nothing beside it but the engine, for the reason [`sessions_flag`] gives.
pub(crate) fn device_requires_flag(argv: &[String]) -> Option<Result<DocumentArgs, String>> {
    document_flag(argv, "--device-requires")
}

/// A flag that names the one sessions document and stands alone but for the engine.
fn document_flag(argv: &[String], flag: &str) -> Option<Result<DocumentArgs, String>> {
    let coop_engine = argv.iter().any(|a| a == COOP_ENGINE);
    let argv: Vec<&String> = argv.iter().filter(|a| *a != COOP_ENGINE).collect();
    let at = argv.iter().position(|a| *a == flag)?;
    Some(match (argv.len(), argv.get(at + 1)) {
        (2, Some(path)) if at == 0 && !path.starts_with("--") => {
            match engine_refusal(coop_engine) {
                Some(why) => Err(why),
                None => Ok(DocumentArgs {
                    path: (*path).clone(),
                    coop_engine,
                }),
            }
        }
        (_, None) => Err(format!("{flag} needs a file")),
        (_, Some(path)) if path.starts_with("--") => Err(format!("{flag} needs a file")),
        _ => {
            let others: Vec<&str> = argv
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != at && *i != at + 1)
                .map(|(_, a)| a.as_str())
                .collect();
            Err(format!(
                "{flag} describes every session of this process and takes no other \
                 argument but {COOP_ENGINE} (also given: {})",
                others.join(" ")
            ))
        }
    })
}

/// Why this build cannot run a document on the cooperative engine when it is asked to: one
/// without `engine-coop` refuses the flag as the flag table does, and one whose zenoh crate runs
/// the tokio engine (another feature turned it on beside the cooperative one) refuses to say it
/// runs one engine while it runs the other.
fn engine_refusal(coop_engine: bool) -> Option<String> {
    if !coop_engine {
        return None;
    }
    if let Err(why) = crate::flags::check_argv(&[COOP_ENGINE.to_string()]) {
        return Some(why);
    }
    #[cfg(feature = "engine-coop")]
    if let Some(why) = crate::coop_demo::tokio_engine_refusal() {
        return Some(why);
    }
    None
}

/// A sessions document judged for this build: the rules, then what this build
/// cannot run. Every refusal is returned, by key path. Nothing is opened.
pub(crate) fn judge_sessions_document(
    text: &str,
    caps: &BuildCapabilities,
) -> Result<SessionsPlan, Vec<Refusal>> {
    let plan = read_sessions_document(text)?;
    let refusals = plan.build_refusals(caps);
    if refusals.is_empty() {
        Ok(plan)
    } else {
        Err(refusals)
    }
}

/// Read a `--sessions` document: its syntax, its own keys, then the shared
/// rules. Every refusal is returned, not the first, as the validator reports.
pub(crate) fn read_sessions_document(text: &str) -> Result<SessionsPlan, Vec<Refusal>> {
    let doc = json5::parse(text).map_err(|e| {
        vec![Refusal::new(
            "document",
            format!("not a JSON5 document: {e}"),
        )]
    })?;
    let Json5Value::Object(entries) = &doc else {
        return Err(vec![Refusal::new(
            "document",
            "must be an object with a `sessions` list",
        )]);
    };
    let mut refusals = Vec::new();
    for key in key_set(entries) {
        if !DOCUMENT_KEYS.contains(&key) {
            refusals.push(Refusal::new(
                key,
                "unknown key; the document holds `zid` and `sessions`",
            ));
        }
    }
    if field(entries, "sessions").is_none() {
        refusals.push(Refusal::new(
            "sessions",
            "required, a list of the sessions to start",
        ));
    }
    // The shared rules are the validator's, which has neither `driver` nor
    // `scouting`: they read the document with both taken out, and each is judged
    // on its own.
    refusals.extend(rule_refusals(&crate::sessions_driver::without_local_keys(
        &doc,
    )));
    refusals.extend(crate::sessions_driver::driver_refusals(&doc));
    refusals.extend(crate::sessions_scouting::scouting_refusals(&doc));
    refusals.extend(crate::sessions_access::access_refusals(&doc));
    if refusals.is_empty() {
        Ok(plan_of(&doc))
    } else {
        Err(refusals)
    }
}

impl SessionsPlan {
    /// What `caps` cannot run, by key path. Empty when the build runs it all.
    pub(crate) fn build_refusals(&self, caps: &BuildCapabilities) -> Vec<Refusal> {
        let mut out = Vec::new();
        for s in &self.sessions {
            let path = format!("sessions[{}]", s.index);
            if caps.coop_engine {
                coop_refusals(&path, s, &mut out);
            } else if s.scouting.is_some() && !caps.scouting_responder {
                out.push(Refusal::new(
                    format!("{path}.scouting.multicast.listen"),
                    "answering Scouts needs the `scouting-responder` build feature (build: \
                     cargo build -p wz-ap-demo --features scouting-responder)",
                ));
            }
            if s.access.is_some() && !caps.access_multicast && !caps.coop_engine {
                out.push(Refusal::new(
                    format!("{path}.access"),
                    "holding a multicast group to a policy needs the `access-acl-multicast` \
                     build feature (build: cargo build -p wz-ap-demo --features \
                     access-acl-multicast)",
                ));
            }
            for (j, entry) in s.driver.iter().enumerate() {
                if caps.driver_roles.contains(&entry.word) {
                    continue;
                }
                let role = crate::sessions_driver::find(entry.word);
                let why = match role.and_then(|r| r.feature) {
                    _ if caps.coop_engine && role.is_some_and(|r| r.available) => format!(
                        "the `{}` role is not carried on the cooperative engine \
                         (--coop-engine): it reaches past what the two engines share",
                        entry.word
                    ),
                    Some(feature) => format!(
                        "the `{}` role needs the `{feature}` build feature (build: cargo \
                         build -p wz-ap-demo --features {feature})",
                        entry.word
                    ),
                    None => format!("the `{}` role is not played by this version", entry.word),
                };
                out.push(Refusal::new(format!("{path}.driver[{j}].role"), why));
            }
            match &s.link {
                // The cooperative engine's refusal of the group stands for both of these.
                SessionLink::Group { .. } if caps.coop_engine => {}
                SessionLink::Group { endpoint, .. } => {
                    if !caps.multicast {
                        out.push(Refusal::new(
                            format!("{path}.transport"),
                            "a multicast session needs the `transport-multicast` build \
                             feature (build: cargo build -p wz-ap-demo --features \
                             transport-multicast)",
                        ));
                    }
                    if endpoint.contains('#') && !caps.iface {
                        out.push(Refusal::new(
                            format!("{path}.group.endpoint"),
                            "an `#iface=` tail needs the `locator-iface` build feature; \
                             without it the group would join on the default interface",
                        ));
                    }
                }
                SessionLink::Connect { endpoints } => {
                    for (i, ep) in endpoints.iter().enumerate() {
                        if let Some(why) = unicast_endpoint_problem(ep, caps) {
                            out.push(Refusal::new(format!("{path}.connect.endpoints[{i}]"), why));
                        }
                    }
                }
                SessionLink::Listen { endpoint, .. } => {
                    if let Some(why) = unicast_endpoint_problem(endpoint, caps) {
                        out.push(Refusal::new(format!("{path}.listen.endpoints[0]"), why));
                    }
                }
            }
        }
        out
    }
}

/// Why this build cannot open a unicast `endpoint`, or `None`.
fn unicast_endpoint_problem(endpoint: &str, caps: &BuildCapabilities) -> Option<String> {
    let scheme = endpoint.split('/').next().unwrap_or_default();
    if matches!(scheme, "tls" | "quic") {
        return Some(format!(
            "a `{scheme}/` endpoint needs certificate material, which a sessions \
             document does not carry"
        ));
    }
    if !caps.schemes.contains(&scheme) {
        return Some(format!(
            "`{scheme}` is not a link this build carries (it has: {})",
            caps.schemes.join(", ")
        ));
    }
    if endpoint.contains('#') {
        return Some(
            "a `#` tail on a unicast endpoint is not read by this dial; leave it out".to_string(),
        );
    }
    None
}

// ---------------------------------------------------------------------------
// The rules: `deploy_sessions.validate_machine` for a machine whose platform
// class is `ap` and which has no `links` table. Kept in the validator's order so
// the two read side by side.
// ---------------------------------------------------------------------------

/// Every rule refusal for a document; [] when it passes.
pub(crate) fn rule_refusals(doc: &Json5Value) -> Vec<Refusal> {
    let mut errors = Vec::new();
    let Json5Value::Object(machine) = doc else {
        return errors;
    };
    if let Some(zid) = field(machine, "zid") {
        if let Some(why) = zid_problem(zid) {
            errors.push(Refusal::new("zid", why));
        }
    }
    let Some(sessions) = field(machine, "sessions") else {
        return errors;
    };
    let sessions = match sessions {
        Json5Value::Array(items) if !items.is_empty() => items,
        _ => {
            errors.push(Refusal::new("sessions", "must be a non-empty list"));
            return errors;
        }
    };
    let machine_zid: Option<&str> = field(machine, "zid")
        .filter(|z| zid_problem(z).is_none())
        .and_then(as_str);

    let mut names: Vec<(String, usize)> = Vec::new();
    let mut zid_owner: Vec<((String, &'static str), String)> = Vec::new();
    let mut endpoint_owner: Vec<(String, String)> = Vec::new();

    for (i, s) in sessions.iter().enumerate() {
        let path = format!("sessions[{i}]");
        let Json5Value::Object(s) = s else {
            errors.push(Refusal::new(path, "must be a mapping"));
            continue;
        };
        for key in key_set(s) {
            if !SESSION_KEYS.contains(&key) {
                errors.push(Refusal::new(format!("{path}.{key}"), "unknown key"));
            }
        }
        if has(s, "heap_budget_bytes") {
            errors.push(Refusal::new(
                format!("{path}.heap_budget_bytes"),
                "reserved and not implemented -- the heap profiles have no per-session \
                 heap budget; a session's budget is its static `buffer_pools`",
            ));
        }

        let mut label = path.clone();
        match field(s, "name").and_then(as_str) {
            Some(name) if name_ok(name) => {
                if let Some((_, first)) = names.iter().find(|(n, _)| n == name) {
                    errors.push(Refusal::new(
                        format!("{path}.name"),
                        format!("`{name}` is already the name of sessions[{first}]"),
                    ));
                } else {
                    names.push((name.to_string(), i));
                    label = format!("{path} (`{name}`)");
                }
            }
            _ => errors.push(Refusal::new(
                format!("{path}.name"),
                "required, `[a-z][a-z0-9_]*`",
            )),
        }

        let mode = field(s, "mode").and_then(as_str);
        if !matches!(mode, Some("client" | "peer")) {
            errors.push(Refusal::new(
                format!("{path}.mode"),
                "required, one of client, peer",
            ));
        }
        let transport: Option<&'static str> = match field(s, "transport").and_then(as_str) {
            Some("unicast") => Some("unicast"),
            Some("multicast") => Some("multicast"),
            _ => {
                errors.push(Refusal::new(
                    format!("{path}.transport"),
                    "required, one of unicast, multicast",
                ));
                None
            }
        };

        // AP: `link` is optional, and this document has no `links` table, so
        // a link that is named names nothing.
        if has(s, "link") {
            errors.push(Refusal::new(
                format!("{path}.link"),
                "required, a key of links; an AP session's link is its own endpoint \
                 and this document has no links table",
            ));
        }

        let mut own_zid = field(s, "zid");
        if let Some(z) = own_zid {
            if let Some(why) = zid_problem(z) {
                errors.push(Refusal::new(format!("{path}.zid"), why));
                own_zid = None;
            }
        }
        let zid = own_zid.and_then(as_str).or(machine_zid);
        if let (Some(zid), Some(transport)) = (zid, transport) {
            let key = (zid.to_string(), transport);
            if let Some((_, owner)) = zid_owner.iter().find(|(k, _)| *k == key) {
                errors.push(Refusal::new(
                    format!("{path}.zid"),
                    format!(
                        "{label} and {owner} are both {transport} sessions with zid {zid}; \
                         sessions of one transport need distinct ids (only a unicast and a \
                         multicast session may share one)"
                    ),
                ));
            } else {
                zid_owner.push((key, label.clone()));
            }
        }

        let mut claim = |errors: &mut Vec<Refusal>, at: String, endpoint: &Json5Value| {
            let Some(endpoint) = as_str(endpoint) else {
                return;
            };
            let locator = endpoint.split('#').next().unwrap_or_default();
            if let Some((_, owner)) = endpoint_owner.iter().find(|(l, _)| l == locator) {
                errors.push(Refusal::new(
                    at,
                    format!("`{locator}` is already the link of {owner}; one session per link"),
                ));
            } else {
                endpoint_owner.push((locator.to_string(), label.clone()));
            }
        };

        match transport {
            Some("unicast") => {
                for key in MULTICAST_ONLY {
                    if has(s, key) {
                        errors.push(Refusal::new(
                            format!("{path}.{key}"),
                            format!("a unicast session has no `{key}`"),
                        ));
                    }
                }
                for key in ["connect", "listen"] {
                    if let Some(block) = field(s, key) {
                        endpoints(&mut errors, &format!("{path}.{key}"), block);
                    }
                }
                if !has(s, "connect") && !has(s, "listen") {
                    errors.push(Refusal::new(
                        format!("{path}.connect"),
                        "a unicast session needs `connect.endpoints` or `listen.endpoints`",
                    ));
                }
                if has(s, "connect") && has(s, "listen") {
                    errors.push(Refusal::new(
                        format!("{path}.listen"),
                        "an AP session holds one link, so it dials or it listens; declare \
                         a second session for the other",
                    ));
                } else if let Some(Json5Value::Object(listen)) = field(s, "listen") {
                    if let Some(Json5Value::Array(eps)) = field(listen, "endpoints") {
                        if eps.len() > 1 {
                            errors.push(Refusal::new(
                                format!("{path}.listen.endpoints"),
                                "an AP session listens on one endpoint (one link per session)",
                            ));
                        } else if let Some(first) = eps.first() {
                            claim(&mut errors, format!("{path}.listen.endpoints[0]"), first);
                        }
                    }
                }
                if let Some(acc) = field(s, "accept") {
                    if !has(s, "listen") {
                        errors.push(Refusal::new(
                            format!("{path}.accept"),
                            "only a session that listens accepts",
                        ));
                    }
                    match acc {
                        Json5Value::Object(acc) => {
                            for key in key_set(acc) {
                                if key != "max_sessions" {
                                    errors.push(Refusal::new(
                                        format!("{path}.accept.{key}"),
                                        "unknown key",
                                    ));
                                }
                            }
                            if field(acc, "max_sessions").and_then(positive_int).is_none() {
                                errors.push(Refusal::new(
                                    format!("{path}.accept.max_sessions"),
                                    "a positive integer",
                                ));
                            }
                        }
                        _ => {
                            errors.push(Refusal::new(format!("{path}.accept"), "must be a mapping"))
                        }
                    }
                }
            }
            Some("multicast") => {
                for key in UNICAST_ONLY {
                    if has(s, key) {
                        errors.push(Refusal::new(
                            format!("{path}.{key}"),
                            format!("a multicast session has no `{key}`"),
                        ));
                    }
                }
                if mode == Some("client") {
                    errors.push(Refusal::new(
                        format!("{path}.mode"),
                        "a multicast session is a `peer`",
                    ));
                }
                match field(s, "group") {
                    Some(Json5Value::Object(group)) => {
                        for key in key_set(group) {
                            if !GROUP_KEYS.contains(&key) {
                                errors.push(Refusal::new(
                                    format!("{path}.group.{key}"),
                                    "unknown key",
                                ));
                            }
                        }
                        let endpoint = field(group, "endpoint");
                        if let Some(why) = group_endpoint_problem(endpoint) {
                            errors.push(Refusal::new(format!("{path}.group.endpoint"), why));
                        } else if let Some(endpoint) = endpoint {
                            claim(&mut errors, format!("{path}.group.endpoint"), endpoint);
                        }
                        for key in ["join_interval_ms", "lease_ms"] {
                            if let Some(v) = field(group, key) {
                                if positive_int(v).is_none() {
                                    errors.push(Refusal::new(
                                        format!("{path}.group.{key}"),
                                        "a positive integer",
                                    ));
                                }
                            }
                        }
                    }
                    _ => errors.push(Refusal::new(
                        format!("{path}.group"),
                        "required for a multicast session",
                    )),
                }
            }
            _ => {}
        }

        // AP: nothing per session to apply a limit or a pool to.
        if has(s, "limits") {
            errors.push(Refusal::new(
                format!("{path}.limits"),
                "the AP runtime has no per-session table bound to apply a limit to",
            ));
        }
        if has(s, "buffer_pools") {
            errors.push(Refusal::new(
                format!("{path}.buffer_pools"),
                "an AP session has no pools of its own; its link buffers are the \
                 process's shared link-RX arena",
            ));
        }
    }
    errors
}

/// `_endpoints`: a `{ endpoints: [<locator>, ...] }` block.
fn endpoints(errors: &mut Vec<Refusal>, path: &str, block: &Json5Value) {
    let Json5Value::Object(block) = block else {
        errors.push(Refusal::new(
            path,
            "must be a mapping with an `endpoints` list",
        ));
        return;
    };
    for key in key_set(block) {
        if key != "endpoints" {
            errors.push(Refusal::new(format!("{path}.{key}"), "unknown key"));
        }
    }
    let eps = match field(block, "endpoints") {
        Some(Json5Value::Array(eps)) if !eps.is_empty() => eps,
        _ => {
            errors.push(Refusal::new(
                format!("{path}.endpoints"),
                "must be a non-empty list of locators",
            ));
            return;
        }
    };
    for (i, ep) in eps.iter().enumerate() {
        let ok = as_str(ep).is_some_and(|ep| ep.contains('/') && !ep.starts_with('/'));
        if !ok {
            errors.push(Refusal::new(
                format!("{path}.endpoints[{i}]"),
                "not a locator (`<proto>/<address>`)",
            ));
        }
    }
}

/// `zid_problem`: why a value is not a zenoh id upstream would parse.
fn zid_problem(value: &Json5Value) -> Option<&'static str> {
    let Some(value) = as_str(value) else {
        return Some("must be a string of lowercase hex digits");
    };
    if value.is_empty() {
        return Some("must not be empty");
    }
    if value.chars().any(char::is_uppercase) {
        return Some("uppercase hexadecimal is not accepted, use lowercase");
    }
    if !value
        .chars()
        .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
    {
        return Some("must be lowercase hex digits only");
    }
    if value.starts_with('0') {
        return Some("leading 0s are not valid");
    }
    if value.len() > 32 {
        return Some("is longer than 16 bytes (32 hex digits)");
    }
    None
}

/// `group_endpoint_problem` for an AP: why a value is not an admissible group
/// endpoint.
fn group_endpoint_problem(value: Option<&Json5Value>) -> Option<String> {
    let Some(text) = value.and_then(as_str) else {
        return Some("must be a locator string".to_string());
    };
    let (locator, meta) = match text.split_once('#') {
        Some((l, m)) => (l, Some(m)),
        None => (text, None),
    };
    let Some(addr) = locator.strip_prefix("udp/") else {
        return Some("a group endpoint is `udp/<group>:<port>`".to_string());
    };
    let Some((host, port)) = addr.rsplit_once(':') else {
        return Some("needs a port between 1 and 65535".to_string());
    };
    let port_ok = !port.is_empty()
        && port.chars().all(|c| c.is_ascii_digit())
        && port.parse::<u32>().is_ok_and(|p| (1..65536).contains(&p));
    if !port_ok {
        return Some("needs a port between 1 and 65535".to_string());
    }
    let host = host
        .strip_prefix('[')
        .and_then(|h| h.strip_suffix(']'))
        .unwrap_or(host);
    let Ok(ip) = host.parse::<IpAddr>() else {
        return Some(format!("`{host}` is not an IP address"));
    };
    if !ip.is_multicast() {
        return Some(format!("`{host}` is not a multicast group address"));
    }
    let meta = meta?;
    for pair in meta.split(';') {
        let (key, value) = match pair.split_once('=') {
            Some((k, v)) => (k, Some(v)),
            None => (pair, None),
        };
        if key != "iface" {
            return Some(format!(
                "`#{pair}`: only the `#iface=` tail is admitted on a group endpoint"
            ));
        }
        match value {
            None | Some("") => {
                return Some(
                    "`#iface=` needs a value; leave the tail out for the default interface"
                        .to_string(),
                )
            }
            Some("auto") => {
                return Some(
                    "`auto` is not a word on a locator; leave the tail out for the default \
                     interface"
                        .to_string(),
                )
            }
            Some(_) => {}
        }
    }
    None
}

/// The plan of a document [`rule_refusals`] passed. Every lookup below is one
/// the rules already proved present and well-formed.
fn plan_of(doc: &Json5Value) -> SessionsPlan {
    let Json5Value::Object(machine) = doc else {
        unreachable!("the rules passed an object");
    };
    let machine_zid = field(machine, "zid").and_then(as_str);
    let Some(Json5Value::Array(items)) = field(machine, "sessions") else {
        unreachable!("the rules passed a sessions list");
    };
    let sessions = items
        .iter()
        .enumerate()
        .map(|(index, s)| {
            let Json5Value::Object(s) = s else {
                unreachable!("the rules passed every session as a mapping");
            };
            let text = |key: &str| field(s, key).and_then(as_str).unwrap_or_default();
            let mode = if text("mode") == "client" {
                Mode::Client
            } else {
                Mode::Peer
            };
            let zid = field(s, "zid")
                .and_then(as_str)
                .or(machine_zid)
                .map(str::to_string);
            let first_endpoint = |block: &str| -> Vec<String> {
                match field(s, block).and_then(|b| match b {
                    Json5Value::Object(b) => field(b, "endpoints"),
                    _ => None,
                }) {
                    Some(Json5Value::Array(eps)) => {
                        eps.iter().filter_map(as_str).map(str::to_string).collect()
                    }
                    _ => Vec::new(),
                }
            };
            let link = if text("transport") == "multicast" {
                let Some(Json5Value::Object(group)) = field(s, "group") else {
                    unreachable!("the rules passed a group block");
                };
                let ms = |key: &str, default: u64| {
                    field(group, key).and_then(positive_int).unwrap_or(default)
                };
                SessionLink::Group {
                    endpoint: field(group, "endpoint")
                        .and_then(as_str)
                        .unwrap_or_default()
                        .to_string(),
                    join_interval_ms: ms("join_interval_ms", DEFAULT_JOIN_INTERVAL_MS),
                    lease_ms: ms("lease_ms", DEFAULT_GROUP_LEASE_MS),
                }
            } else if has(s, "listen") {
                let max_sessions = match field(s, "accept") {
                    Some(Json5Value::Object(acc)) => field(acc, "max_sessions")
                        .and_then(positive_int)
                        .and_then(|n| usize::try_from(n).ok())
                        .unwrap_or(1),
                    _ => 1,
                };
                SessionLink::Listen {
                    endpoint: first_endpoint("listen").remove(0),
                    max_sessions,
                }
            } else {
                SessionLink::Connect {
                    endpoints: first_endpoint("connect"),
                }
            };
            SessionSpec {
                index,
                name: text("name").to_string(),
                mode,
                zid,
                link,
                driver: crate::sessions_driver::roles_of(s),
                scouting: crate::sessions_scouting::scouting_of(s),
                access: crate::sessions_access::access_of(s),
            }
        })
        .collect();
    SessionsPlan { sessions }
}

// ---------------------------------------------------------------------------
// Small readers over a JSON5 object. A duplicate key resolves last-wins, as the
// validator's `json`/`yaml` loads do.
// ---------------------------------------------------------------------------

pub(crate) fn field<'a>(entries: &'a [(String, Json5Value)], key: &str) -> Option<&'a Json5Value> {
    entries.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v)
}

pub(crate) fn has(entries: &[(String, Json5Value)], key: &str) -> bool {
    entries.iter().any(|(k, _)| k == key)
}

pub(crate) fn key_set(entries: &[(String, Json5Value)]) -> BTreeSet<&str> {
    entries.iter().map(|(k, _)| k.as_str()).collect()
}

pub(crate) fn as_str(value: &Json5Value) -> Option<&str> {
    match value {
        Json5Value::String(s) => Some(s),
        _ => None,
    }
}

/// `_positive_int`: an integer above zero (never a bool or a string).
pub(crate) fn positive_int(value: &Json5Value) -> Option<u64> {
    match value {
        Json5Value::Number(text) => number_as_u64(text).filter(|n| *n > 0),
        _ => None,
    }
}

/// `NAME_RE`: `^[a-z][a-z0-9_]*$`.
fn name_ok(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// The shared case file judges this reader against `deploy_sessions.py`.
#[cfg(test)]
mod parity_tests {
    use super::*;

    const CASES: &str = include_str!("../../../scripts/lib/deploy_sessions_ap_cases.json");

    fn paths(refusals: &[Refusal]) -> BTreeSet<String> {
        refusals.iter().map(|r| r.path.clone()).collect()
    }

    /// Every case refuses exactly the key paths the validator refuses: a missing
    /// path is a rule this reader lost, an extra one a rule the validator does
    /// not have.
    #[test]
    fn every_shared_case_refuses_the_paths_the_validator_refuses() {
        let doc = json5::parse(CASES).expect("the case file parses");
        let Some(Json5Value::Array(cases)) = doc.get("cases") else {
            panic!("the case file has a `cases` list");
        };
        // Anti-vacuity, as the validator's own: a file that lost its cases
        // would agree with everything.
        assert!(cases.len() >= 20, "only {} case(s)", cases.len());
        let mut failures = Vec::new();
        for case in cases {
            let label = case.get("label").and_then(as_str).expect("a label");
            let document = case.get("document").expect("a document");
            let Some(Json5Value::Array(want)) = case.get("refuses") else {
                panic!("{label}: a `refuses` list");
            };
            let want: BTreeSet<String> = want
                .iter()
                .map(|p| as_str(p).expect("a path").to_string())
                .collect();
            let got = paths(&rule_refusals(document));
            if got != want {
                failures.push(format!("{label}: got {got:?}, want {want:?}"));
            }
        }
        assert!(failures.is_empty(), "{failures:#?}");
    }
}

#[cfg(test)]
mod reader_tests {
    use super::*;

    const TWO: &str = r#"{
        zid: "a1b2c3d4",
        sessions: [
            { name: "to_router", mode: "client", transport: "unicast",
              connect: { endpoints: ["tcp/127.0.0.1:7447", "tcp/127.0.0.1:7448"] } },
            { name: "group", mode: "peer", transport: "multicast", zid: "b1",
              group: { endpoint: "udp/224.0.0.224:7446#iface=lo" } },
            { name: "inbound", mode: "peer", transport: "unicast", zid: "c1",
              listen: { endpoints: ["tcp/127.0.0.1:0"] }, accept: { max_sessions: 3 } },
        ],
    }"#;

    /// The plan carries each session's link, its zid (own, else the
    /// document's) and upstream's group defaults where the document is silent.
    #[test]
    fn a_document_reads_into_one_spec_per_session() {
        let plan = read_sessions_document(TWO).expect("the document passes");
        assert_eq!(
            plan.sessions,
            vec![
                SessionSpec {
                    index: 0,
                    name: "to_router".into(),
                    mode: Mode::Client,
                    zid: Some("a1b2c3d4".into()),
                    link: SessionLink::Connect {
                        endpoints: vec!["tcp/127.0.0.1:7447".into(), "tcp/127.0.0.1:7448".into()],
                    },
                    driver: Vec::new(),
                    scouting: None,
                    access: None,
                },
                SessionSpec {
                    index: 1,
                    name: "group".into(),
                    mode: Mode::Peer,
                    zid: Some("b1".into()),
                    link: SessionLink::Group {
                        endpoint: "udp/224.0.0.224:7446#iface=lo".into(),
                        join_interval_ms: DEFAULT_JOIN_INTERVAL_MS,
                        lease_ms: DEFAULT_GROUP_LEASE_MS,
                    },
                    driver: Vec::new(),
                    scouting: None,
                    access: None,
                },
                SessionSpec {
                    index: 2,
                    name: "inbound".into(),
                    mode: Mode::Peer,
                    zid: Some("c1".into()),
                    link: SessionLink::Listen {
                        endpoint: "tcp/127.0.0.1:0".into(),
                        max_sessions: 3,
                    },
                    driver: Vec::new(),
                    scouting: None,
                    access: None,
                },
            ]
        );
    }

    /// No zid anywhere is no zid: the session draws one when it starts.
    #[test]
    fn a_session_with_no_zid_anywhere_draws_one() {
        let plan = read_sessions_document(
            r#"{ sessions: [ { name: "a", mode: "client", transport: "unicast",
                 connect: { endpoints: ["tcp/127.0.0.1:7447"] } } ] }"#,
        )
        .expect("passes");
        assert_eq!(plan.sessions[0].zid, None);
    }

    fn refused(text: &str) -> Vec<String> {
        read_sessions_document(text)
            .expect_err("refused")
            .iter()
            .map(ToString::to_string)
            .collect()
    }

    /// The document's own refusals, which the validator does not judge: its
    /// syntax, its shape, a key a machine has and this process does not, and a
    /// missing list.
    #[test]
    fn the_document_itself_is_refused_by_key() {
        assert!(refused("{ sessions: [ ")[0].starts_with("document: not a JSON5 document"));
        assert!(refused("[]")[0].starts_with("document: must be an object"));
        let r = refused(r#"{ zid: "a1" }"#);
        assert_eq!(r.len(), 1, "{r:?}");
        assert!(r[0].starts_with("sessions: required"), "{r:?}");
        let r = refused(
            r#"{ links: {}, sessions: [ { name: "a", mode: "client", transport: "unicast",
                 connect: { endpoints: ["tcp/127.0.0.1:7447"] } } ] }"#,
        );
        assert_eq!(r.len(), 1, "{r:?}");
        assert!(r[0].starts_with("links: unknown key"), "{r:?}");
    }

    /// A refusal prints as the dotted path, then why.
    #[test]
    fn a_refusal_names_the_key_as_a_dotted_path() {
        let r = refused(
            r#"{ sessions: [ { name: "g", mode: "peer", transport: "multicast",
                 group: { endpoint: "udp/224.0.0.224:7446#iface=auto" } } ] }"#,
        );
        assert_eq!(
            r,
            vec![
                "sessions[0].group.endpoint: `auto` is not a word on a locator; leave the \
                 tail out for the default interface"
                    .to_string()
            ]
        );
    }

    fn argv(args: &[&str]) -> Vec<String> {
        args.iter().map(ToString::to_string).collect()
    }

    /// The flag stands alone: absent is `None`, alone is the path, and with
    /// anything beside it, or without a file, it is refused naming why.
    #[test]
    fn the_flag_takes_one_file_and_nothing_else() {
        assert_eq!(
            sessions_flag(&argv(&["--connect", "tcp/127.0.0.1:7447"])),
            None
        );
        assert_eq!(
            sessions_flag(&argv(&["--sessions", "two.json5"])),
            Some(Ok(DocumentArgs {
                path: "two.json5".to_string(),
                coop_engine: false
            }))
        );
        for bad in [
            &["--sessions"][..],
            &["--sessions", "--connect"][..],
            &["--sessions", "two.json5", "--connect", "tcp/127.0.0.1:7447"][..],
            &["--zid", "a1", "--sessions", "two.json5"][..],
        ] {
            let err = sessions_flag(&argv(bad))
                .expect("present")
                .expect_err("refused");
            assert!(err.starts_with("--sessions "), "{bad:?} -> {err}");
        }
        let err = sessions_flag(&argv(&["--sessions", "two.json5", "--zid", "a1"]))
            .expect("present")
            .expect_err("refused");
        assert!(err.ends_with("(also given: --zid a1)"), "{err}");
    }

    fn caps(multicast: bool, iface: bool) -> BuildCapabilities {
        BuildCapabilities {
            multicast,
            iface,
            scouting_responder: true,
            access_multicast: true,
            driver_roles: crate::sessions_driver::all_words(),
            schemes: vec!["tcp", "udp", "tls"],
            coop_engine: false,
        }
    }

    /// A driver role this build does not play is refused at its own key, saying
    /// which feature it needs, or that no build plays it yet.
    #[test]
    fn a_build_refuses_a_driver_role_it_does_not_play() {
        let plan = read_sessions_document(
            r#"{ sessions: [ { name: "a", mode: "client", transport: "unicast",
                connect: { endpoints: ["tcp/127.0.0.1:7447"] },
                driver: [ { role: "put", key: "d/u", payload: "x" },
                          { role: "delete", key: "d/u" } ] } ] }"#,
        )
        .expect("passes the rules");
        let mut only_put = caps(true, true);
        only_put.driver_roles = vec!["put"];
        let refused: Vec<String> = plan
            .build_refusals(&only_put)
            .into_iter()
            .map(|r| r.to_string())
            .collect();
        assert_eq!(
            refused,
            vec!["sessions[0].driver[1].role: the `delete` role is not played by this version"]
        );
        assert!(plan.build_refusals(&caps(true, true)).is_empty());
    }

    /// What a build cannot run is refused at the key that asks for it.
    #[test]
    fn a_build_refuses_what_it_cannot_run_by_key() {
        let plan = read_sessions_document(TWO).expect("passes");
        assert!(plan.build_refusals(&caps(true, true)).is_empty());
        let paths: Vec<String> = plan
            .build_refusals(&caps(false, false))
            .into_iter()
            .map(|r| r.path)
            .collect();
        assert_eq!(
            paths,
            vec!["sessions[1].transport", "sessions[1].group.endpoint"]
        );

        let plan = read_sessions_document(
            r#"{ sessions: [
                { name: "a", mode: "client", transport: "unicast",
                  connect: { endpoints: ["tls/127.0.0.1:7447", "ws/127.0.0.1:7448",
                                         "tcp/127.0.0.1:7449#iface=lo", "tcp/127.0.0.1:7450"] } },
                { name: "b", mode: "peer", transport: "unicast", zid: "b2",
                  listen: { endpoints: ["quic/127.0.0.1:7451"] } } ] }"#,
        )
        .expect("passes the rules");
        let paths: Vec<String> = plan
            .build_refusals(&caps(true, true))
            .into_iter()
            .map(|r| r.path)
            .collect();
        assert_eq!(
            paths,
            vec![
                "sessions[0].connect.endpoints[0]",
                "sessions[0].connect.endpoints[1]",
                "sessions[0].connect.endpoints[2]",
                "sessions[1].listen.endpoints[0]",
            ]
        );
    }

    /// Each document flag finds only its own name, takes one file, and stands
    /// alone; neither is mistaken for the other.
    #[test]
    fn the_two_document_flags_read_only_their_own_name() {
        assert_eq!(
            sessions_flag(&argv(&["--sessions", "a.json5"])),
            Some(Ok(DocumentArgs {
                path: "a.json5".to_string(),
                coop_engine: false
            }))
        );
        assert_eq!(
            check_sessions_flag(&argv(&["--check-sessions", "a.json5"])),
            Some(Ok(DocumentArgs {
                path: "a.json5".to_string(),
                coop_engine: false
            }))
        );
        assert_eq!(sessions_flag(&argv(&["--check-sessions", "a.json5"])), None);
        assert_eq!(check_sessions_flag(&argv(&["--sessions", "a.json5"])), None);
        assert_eq!(check_sessions_flag(&argv(&["--key", "demo/**"])), None);
    }

    /// A missing file, a flag where the file should be, and any other argument
    /// are refused, each naming the flag that was given.
    #[test]
    fn a_document_flag_without_a_file_or_with_company_is_refused_by_name() {
        assert_eq!(
            check_sessions_flag(&argv(&["--check-sessions"])),
            Some(Err("--check-sessions needs a file".to_string()))
        );
        assert_eq!(
            check_sessions_flag(&argv(&["--check-sessions", "--key"])),
            Some(Err("--check-sessions needs a file".to_string()))
        );
        let Some(Err(message)) =
            check_sessions_flag(&argv(&["--check-sessions", "a.json5", "--key", "k"]))
        else {
            panic!("a flag with company must be refused");
        };
        assert!(
            message.starts_with("--check-sessions ") && message.contains("(also given: --key k)"),
            "{message}"
        );
    }

    /// The judgement `--sessions` and `--check-sessions` share: accepted
    /// documents come back as the plan, refused ones with every refusal, and a
    /// build that cannot run a session refuses it by key path.
    #[test]
    fn the_shared_judgement_returns_the_plan_or_every_refusal() {
        let everything = caps(true, true);
        let plan = judge_sessions_document(TWO, &everything).expect("this build runs it all");
        assert_eq!(plan.sessions.len(), 3);
        let refusals = judge_sessions_document(TWO, &caps(false, true))
            .expect_err("a build without multicast refuses the group session");
        assert!(
            refusals
                .iter()
                .any(|r| r.to_string().starts_with("sessions[1]")),
            "{refusals:?}"
        );
        assert!(judge_sessions_document("not json5 {", &everything).is_err());
    }

    /// The sessions the tests below run on the cooperative engine: a client with a role the
    /// engine is given and one it is not, a listener on port 0 that answers Scouts,
    /// a listener on a named port, and a group held to a policy.
    const ON_COOP: &str = r#"{
        sessions: [
            { name: "a", mode: "client", transport: "unicast",
              connect: { endpoints: ["tcp/127.0.0.1:7447"] },
              driver: [ { role: "subscribe", key: "d/**" },
                        { role: "pull", key: "d/p", period_ms: 10 } ] },
            { name: "b", mode: "peer", transport: "unicast",
              listen: { endpoints: ["tcp/127.0.0.1:0"] },
              scouting: { multicast: { listen: true } } },
            { name: "c", mode: "peer", transport: "unicast",
              listen: { endpoints: ["tcp/127.0.0.1:7447"] } },
            { name: "d", mode: "peer", transport: "multicast",
              group: { endpoint: "udp/224.0.0.224:7446" },
              access: { acl_deny: "admin/**" } },
        ],
    }"#;

    fn coop_caps() -> BuildCapabilities {
        BuildCapabilities {
            coop_engine: true,
            driver_roles: vec!["publish", "put", "delete", "subscribe", "get", "answer"],
            schemes: vec!["tcp"],
            ..caps(true, true)
        }
    }

    /// On the cooperative engine a document is refused, by key path, for each thing that engine
    /// does not carry and for nothing else: a role it is not given, a group and its policy, each
    /// once and in the engine's words. Turned red by a refusal missing, one said twice (the tokio
    /// build's feature sentence beside the engine's), or a carried role, a named port, port 0 or
    /// answering Scouts refused: the engine lists the port the host chose and answers on the
    /// group its session names.
    #[test]
    fn the_cooperative_engine_refuses_what_it_does_not_carry_by_key_path() {
        let plan = read_sessions_document(ON_COOP).expect("passes the rules");
        let got: Vec<String> = plan
            .build_refusals(&coop_caps())
            .iter()
            .map(|r| r.to_string())
            .collect();
        let paths: Vec<&str> = got
            .iter()
            .map(|r| r.split(':').next().unwrap_or_default())
            .collect();
        assert_eq!(
            paths,
            vec![
                "sessions[0].driver[1].role",
                "sessions[3].access",
                "sessions[3].transport",
            ],
            "{got:#?}"
        );
        assert!(
            got.iter()
                .all(|r| r.contains("cooperative engine (--coop-engine)")),
            "{got:#?}"
        );
        assert!(plan.build_refusals(&caps(true, true)).is_empty());
    }

    /// The engine word is the one argument a document flag takes beside its file, in any place,
    /// and it is refused as the flag table refuses it in a build that cannot run it. Turned red by
    /// the word counted among the arguments the flag refuses, or taken by a build without
    /// `engine-coop`.
    #[test]
    fn a_document_flag_takes_the_engine_word_beside_its_file() {
        for given in [
            &["--sessions", "a.json5", "--coop-engine"][..],
            &["--coop-engine", "--sessions", "a.json5"][..],
        ] {
            let read = sessions_flag(&argv(given)).expect("present");
            #[cfg(feature = "engine-coop")]
            match crate::coop_demo::tokio_engine_refusal() {
                None => assert_eq!(
                    read,
                    Ok(DocumentArgs {
                        path: "a.json5".to_string(),
                        coop_engine: true
                    })
                ),
                Some(why) => assert_eq!(read, Err(why)),
            }
            #[cfg(not(feature = "engine-coop"))]
            assert!(
                read.as_ref()
                    .is_err_and(|why| why.contains("requires the `engine-coop` feature")),
                "{read:?}"
            );
        }
        let err = check_sessions_flag(&argv(&[
            "--check-sessions",
            "a.json5",
            "--coop-engine",
            "--zid",
            "a1",
        ]))
        .expect("present")
        .expect_err("refused");
        assert!(err.ends_with("(also given: --zid a1)"), "{err}");
    }

    /// The cooperative engine's links are tcp, and each other where the zenoh crate carries it
    /// and the host has its sockets. Turned red by a scheme granted that its host links do not
    /// open, or one the crate carries left out.
    #[cfg(feature = "engine-coop")]
    #[test]
    fn the_cooperative_schemes_follow_the_zenoh_features() {
        assert_eq!(coop_schemes(" zenoh/engine-coop"), vec!["tcp"]);
        assert_eq!(
            coop_schemes(" zenoh/transport_udp zenoh/engine-coop"),
            vec!["tcp", "udp"]
        );
        assert_eq!(
            coop_schemes(" zenoh/transport_quic zenoh/transport_tls zenoh/engine-coop"),
            vec!["tcp", "tls", "quic"]
        );
        let families = coop_schemes(
            " zenoh/transport_unixsock-stream zenoh/transport_vsock zenoh/engine-coop",
        );
        assert_eq!(
            families.contains(&"unixsock-stream"),
            cfg!(not(windows)),
            "{families:?}"
        );
        assert_eq!(
            families.contains(&"vsock"),
            cfg!(target_os = "linux"),
            "{families:?}"
        );
        assert_eq!(
            coop_schemes(" zenoh/transport_serial zenoh/transport_ws zenoh/engine-coop"),
            vec!["tcp", "ws", "serial"]
        );
        let pipes = coop_schemes(" zenoh/transport_unixpipe zenoh/engine-coop");
        assert_eq!(
            pipes.contains(&"unixpipe"),
            cfg!(any(
                target_os = "linux",
                target_os = "android",
                target_os = "macos"
            )),
            "{pipes:?}"
        );
        assert!(!coop_schemes(" zenoh/transport_udpx").contains(&"udp"));
    }

    /// The schemes this build's zenoh crate carries are the ones it was built with. Turned red by
    /// a demo key that no longer reaches the zenoh crate's link, or a word of `FEATURES` the
    /// crate does not write for it.
    #[cfg(feature = "engine-coop")]
    #[test]
    fn the_cooperative_schemes_of_this_build_are_its_links() {
        let schemes = coop_schemes(wz::zenoh_family::zenoh::FEATURES);
        assert_eq!(
            schemes.contains(&"tls"),
            cfg!(feature = "tls"),
            "{schemes:?}"
        );
        assert_eq!(
            schemes.contains(&"quic"),
            cfg!(feature = "quic"),
            "{schemes:?}"
        );
        assert_eq!(
            schemes.contains(&"unixsock-stream"),
            cfg!(all(feature = "unixsock", not(windows))),
            "{schemes:?}"
        );
        assert_eq!(
            schemes.contains(&"vsock"),
            cfg!(all(feature = "vsock", target_os = "linux")),
            "{schemes:?}"
        );
        assert_eq!(schemes.contains(&"ws"), cfg!(feature = "ws"), "{schemes:?}");
        assert_eq!(
            schemes.contains(&"serial"),
            cfg!(feature = "transport-link-serial"),
            "{schemes:?}"
        );
        assert_eq!(
            schemes.contains(&"unixpipe"),
            cfg!(all(
                feature = "transport-link-unixpipe",
                any(
                    target_os = "linux",
                    target_os = "android",
                    target_os = "macos"
                )
            )),
            "{schemes:?}"
        );
    }
}
