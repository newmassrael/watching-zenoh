// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Open-debt item 900 — run every session of a `--sessions` document in this
//! one process.
//!
//! Each session is its own task on one local set: its own link, its own state
//! machine, its own application observer. They share the process's runtime and
//! its process-wide pools, as `wz_client_and_multicast_peer_sessions_in_one_process_zenohd`
//! measured they may. Nothing is routed BETWEEN them: a sample one session
//! receives is that session's, as two upstream sessions in one program do not
//! forward to each other.
//!
//! # What a session prints
//!
//! Every line starts `wz-ap-demo session <name>:` and goes to stderr whatever
//! `RUST_LOG` says, because these are the lines a harness waits on:
//!
//! * `READY <mode> <transport> ...` once the session serves: a dialling session
//!   when it is Established, a listening one when it is bound, a group one when
//!   it has joined;
//! * `peer arrived <zid>` / `peer lost <zid> (<why>)` for a group's members, and
//!   `accepted <zid>` / `accepted <zid> ended` for a listener's sessions;
//! * `link lost (<why>); re-joining in <ms>ms`, `re-join failed (<why>);
//!   retrying in <ms>ms` and `rejoined <endpoint>` while a group session rides
//!   out a lost link: a group session re-joins rather than ending;
//! * `ended (<why>)` when the session stops on its own (its peer went away), or
//!   `failed: <why>` when it never served;
//! * `closed` when the process was told to stop and this session closed.
//!
//! A session that ends does not end the others. The process exits when every
//! session has ended, or when it is signalled (SIGINT / SIGTERM), after every
//! session has closed: status 0, or 1 when any session failed.

use std::io;
use std::sync::Arc;

use tokio::sync::{watch, Semaphore};
use tokio::task::LocalSet;

use wz::runtime_core::TimeSource;
use wz::runtime_tokio::observer::ApplicationLayerObserver;
use wz::runtime_tokio::runtime_impl::TokioTime;
use wz::runtime_tokio::session::TokioSession;
use wz::runtime_tokio::session_fsm_unicast::SessionFsmUnicastMachine;
use wz::runtime_tokio::session_glue::{
    drive_session_until_terminal, CloseReason, DriverOutcome, SessionActionsBinding,
    SessionLinkActions, SessionTimeouts, WhatAmI,
};
use wz::runtime_tokio::session_open::{
    accept_and_open_session, accept_bound_on, bind_endpoint_with_config, dial_endpoint,
    initiate_and_open_session, AcceptConfig, DialConfig, DialedLink, OpenedSession,
    DEFAULT_OPEN_TICK_MS,
};
use wz::runtime_tokio::zid_hex::{zenoh_hex_to_zid, zid_to_zenoh_hex};
use wz::runtime_tokio::{LinkDriver, ShownEndpoint};

use crate::args::{
    resolve_node_zid, session_init_params_for, session_zid_of, ScoutSocketArgs, TransportTuning,
};
use crate::sessions::{Mode, SessionLink, SessionSpec, SessionsPlan};
use crate::sessions_driver::DriverEntry;
use crate::shutdown::shutdown_signal;
use wz::runtime_tokio::session_glue::SessionZid;

/// How often a session looks for questions whose deadline has passed: the
/// one-shot run modes' default `--sweep-cadence-ms`.
const SWEEP_CADENCE_MS: u64 = 100;

/// Where one session of the document says its lines, each under the session's name: the process's
/// stderr, whatever `RUST_LOG` says. A session is handed it, and hands a clone to each role and
/// callback of its own that says something.
#[derive(Clone)]
pub(crate) struct SessionLines {
    name: Arc<str>,
    to: Arc<dyn Fn(&str) + Send + Sync>,
}

impl SessionLines {
    /// The lines of session `name` on the process's stderr.
    pub(crate) fn on_stderr(name: &str) -> Self {
        Self::handed_to(name, |line| eprintln!("{line}"))
    }

    /// The lines of session `name`, each handed to `to` whole.
    pub(crate) fn handed_to(name: &str, to: impl Fn(&str) + Send + Sync + 'static) -> Self {
        SessionLines {
            name: name.into(),
            to: Arc::new(to),
        }
    }

    /// Say `what`.
    pub(crate) fn say(&self, what: &str) {
        (self.to)(&format!("wz-ap-demo session {}: {what}", self.name));
    }
}

/// How a session task finished.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SessionEnd {
    /// Told to stop, and closed.
    Closed,
    /// Stopped on its own after serving.
    Ended,
    /// Never served.
    Failed,
}

/// Run every session of `plan` until each has ended, or until the process is
/// signalled and each has closed. `Ok(true)` when no session failed.
pub(crate) async fn run_sessions(plan: SessionsPlan) -> io::Result<bool> {
    run_sessions_with(plan, run_session).await
}

/// [`run_sessions`] with each session run by `run`: this engine's `run_session`, or the
/// cooperative engine's (`crate::sessions_coop`), which print the same lines.
pub(crate) async fn run_sessions_with<F>(
    plan: SessionsPlan,
    run: impl Fn(SessionSpec, SessionZid, watch::Receiver<bool>) -> F,
) -> io::Result<bool>
where
    F: std::future::Future<Output = SessionEnd> + 'static,
{
    run_sessions_until(shutdown_signal(), plan, run).await
}

/// [`run_sessions_with`], each session told to stop once `signalled` is.
async fn run_sessions_until<F>(
    signalled: impl std::future::Future<Output = ()>,
    plan: SessionsPlan,
    run: impl Fn(SessionSpec, SessionZid, watch::Receiver<bool>) -> F,
) -> io::Result<bool>
where
    F: std::future::Future<Output = SessionEnd> + 'static,
{
    let (stop_tx, stop_rx) = watch::channel(false);
    let local = LocalSet::new();
    let ends = local
        .run_until(async move {
            let mut tasks = Vec::new();
            for spec in plan.sessions {
                let zid = session_zid(&spec)?;
                SessionLines::on_stderr(&spec.name).say(&format!(
                    "starting {} {} zid {}",
                    spec.mode.as_str(),
                    spec.link.transport(),
                    zid_to_zenoh_hex(&zid)
                ));
                tasks.push(tokio::task::spawn_local(run(spec, zid, stop_rx.clone())));
            }
            drop(stop_rx);
            let all = async {
                let mut ends = Vec::new();
                for task in tasks.iter_mut() {
                    ends.push(task.await.unwrap_or(SessionEnd::Failed));
                }
                ends
            };
            tokio::pin!(all);
            let ends = tokio::select! {
                ends = &mut all => ends,
                () = signalled => {
                    let _ = stop_tx.send(true);
                    all.await
                }
            };
            Ok::<_, io::Error>(ends)
        })
        .await?;
    eprintln!("wz-ap-demo sessions: all {} session(s) ended", ends.len());
    Ok(!ends.contains(&SessionEnd::Failed))
}

/// The session's identity: its own zid, else the document's, else a random
/// one drawn as upstream draws one when the config names no `id`.
pub(crate) fn session_zid(spec: &SessionSpec) -> io::Result<SessionZid> {
    let written = match &spec.zid {
        // The rules admitted the spelling, so this is upstream's own reading
        // of it; a refusal here would be the two disagreeing.
        Some(hex) => Some(zenoh_hex_to_zid(hex).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("session {}: zid {hex:?} did not decode", spec.name),
            )
        })?),
        None => None,
    };
    session_zid_of(&resolve_node_zid(written)?)
}

fn whatami(mode: Mode) -> WhatAmI {
    match mode {
        Mode::Client => WhatAmI::Client,
        Mode::Peer => WhatAmI::Peer,
    }
}

/// Resolves once the process has been told to stop (or the sender is gone).
pub(crate) async fn stopped(stop: &mut watch::Receiver<bool>) {
    while !*stop.borrow_and_update() {
        if stop.changed().await.is_err() {
            return;
        }
    }
}

/// What the document asks of a unicast session beside its link.
struct Asked<'a> {
    /// The traffic it generates once it serves.
    driver: &'a [DriverEntry],
    /// The scouting group it answers Scouts on, when it is to be found.
    scouting: Option<&'a ScoutSocketArgs>,
}

/// Answer Scouts as this session when its document asks for it, advertising
/// `locators`. The responder runs for the life of the process; a bind that fails is
/// the session's failure, as a first group join that fails is.
#[cfg(feature = "scouting-responder")]
async fn answer_scouts(
    lines: &SessionLines,
    whatami: WhatAmI,
    zid: &[u8],
    scouting: Option<&ScoutSocketArgs>,
    locators: Vec<String>,
) -> Result<(), String> {
    let Some(socket) = scouting else {
        return Ok(());
    };
    // A sessions document has no `zext` member: its sessions run under the demo's own snapshot.
    let policy = crate::args::resolve_policy();
    crate::runner::spawn_scouting_responder(socket, &policy, whatami, zid, locators.clone())
        .await
        .map_err(|e| e.to_string())?;
    lines.say(&format!(
        "SCOUT RESPONDER answering as {} advertising {locators:?}",
        whatami_name(whatami)
    ));
    Ok(())
}

/// Without the responder compiled in the document is refused before it gets here
/// (`BuildCapabilities::scouting_responder`), so there is nothing to answer.
#[cfg(not(feature = "scouting-responder"))]
async fn answer_scouts(
    _lines: &SessionLines,
    _whatami: WhatAmI,
    _zid: &[u8],
    _scouting: Option<&ScoutSocketArgs>,
    _locators: Vec<String>,
) -> Result<(), String> {
    Ok(())
}

async fn run_session(
    spec: SessionSpec,
    zid: SessionZid,
    stop: watch::Receiver<bool>,
) -> SessionEnd {
    let lines = SessionLines::on_stderr(&spec.name);
    let asked = Asked {
        driver: &spec.driver,
        scouting: spec.scouting.as_ref(),
    };
    let end = match &spec.link {
        SessionLink::Connect { endpoints } => {
            run_connect(&lines, whatami(spec.mode), zid, endpoints, &asked, stop).await
        }
        SessionLink::Listen {
            endpoint,
            max_sessions,
        } => {
            run_listen(
                &lines,
                whatami(spec.mode),
                zid,
                endpoint,
                *max_sessions,
                &asked,
                stop,
            )
            .await
        }
        SessionLink::Group {
            endpoint,
            join_interval_ms,
            lease_ms,
        } => {
            run_group(
                &lines,
                zid,
                endpoint,
                *join_interval_ms,
                *lease_ms,
                spec.access.as_ref(),
                stop,
            )
            .await
        }
    };
    if end == SessionEnd::Closed {
        lines.say("closed");
    }
    end
}

/// The session bundle of one unicast open. Built per attempt: it carries a
/// freshly drawn cookie key, which is not a value to reuse across links.
fn unicast_params(
    lines: &SessionLines,
    whatami: WhatAmI,
    zid: SessionZid,
) -> Result<wz::runtime_tokio::session_glue::SessionInitParams, SessionEnd> {
    session_init_params_for(whatami, zid, &TransportTuning::default()).map_err(|e| {
        lines.say(&format!("failed: {e}"));
        SessionEnd::Failed
    })
}

/// A dialling session: try each endpoint in order, hold the first that opens.
async fn run_connect(
    lines: &SessionLines,
    whatami: WhatAmI,
    zid: SessionZid,
    endpoints: &[String],
    asked: &Asked<'_>,
    mut stop: watch::Receiver<bool>,
) -> SessionEnd {
    let mut why = Vec::new();
    for endpoint in endpoints {
        let params = match unicast_params(lines, whatami, zid) {
            Ok(p) => p,
            Err(end) => return end,
        };
        let open = async {
            // A sessions document has no `zext` member: its streams keep alive as the demo's own
            // snapshot states.
            let dial = DialConfig::default()
                .with_tcp_keepalive(crate::args::resolve_policy().tcp_keepalive());
            let link = dial_endpoint(endpoint, &dial)
                .await
                .map_err(|e| e.to_string())?;
            initiate_and_open_session(link, params, TokioTime::new(), None, DEFAULT_OPEN_TICK_MS)
                .await
                .map_err(|e| format!("{e:?}"))
        };
        let opened = tokio::select! {
            opened = open => opened,
            () = stopped(&mut stop) => return SessionEnd::Closed,
        };
        match opened {
            Ok(opened) => {
                lines.say(&format!(
                    "READY {} unicast connected to {} peer {}",
                    whatami_name(whatami),
                    ShownEndpoint(endpoint),
                    opened
                        .peer_zid()
                        .map(|z| zid_to_zenoh_hex(&z))
                        .unwrap_or_else(|| "unknown".to_string())
                ));
                // A client answers Scouts as upstream's does: a Hello that names it
                // a client with no locator, started once its session is open.
                if let Err(e) =
                    answer_scouts(lines, whatami, &zid, asked.scouting, Vec::new()).await
                {
                    lines.say(&format!("failed: {e}"));
                    opened.actions.send_close_with_reason(CloseReason::Generic);
                    opened.drain_to_close().await;
                    return SessionEnd::Failed;
                }
                return match serve_unicast(lines, opened, asked.driver, stop).await {
                    None => SessionEnd::Closed,
                    Some(outcome) => {
                        lines.say(&format!("ended ({outcome:?})"));
                        SessionEnd::Ended
                    }
                };
            }
            Err(e) => why.push(format!("{}: {e}", ShownEndpoint(endpoint))),
        }
    }
    lines.say(&format!("failed: no endpoint opened ({})", why.join("; ")));
    SessionEnd::Failed
}

fn whatami_name(whatami: WhatAmI) -> &'static str {
    match whatami {
        WhatAmI::Client => "client",
        WhatAmI::Router => "router",
        _ => "peer",
    }
}

/// `Some(outcome)` when `drive` ends first, `None` when the process is told to stop.
///
/// When both are ready at once the STOP wins. A session that dials a sibling in the
/// same process sees both on a SIGTERM: the sibling closes and sends a Close on the
/// wire, so "the process is stopping" and "the peer ended" are ready together, and an
/// unbiased `select!` picks one at random (6 of 60 runs reported `ended (Terminated)`
/// where `closed` was true). The stop is the older fact and the one the process
/// asked for, the order the MCU group loop already keeps for a caller's stop, so the
/// report is `closed`.
async fn ended_or_stopped<D: std::future::Future>(
    drive: D,
    stop: &mut watch::Receiver<bool>,
) -> Option<D::Output> {
    tokio::select! {
        biased;
        () = stopped(stop) => None,
        outcome = drive => Some(outcome),
    }
}

/// Drive one Established unicast session until its peer ends it (`Some`, why)
/// or the process stops (`None`); on a stop, close it on the wire first.
///
/// `driver` is the traffic the document asked this session to generate: its
/// roles start once the session is up and end, with the session's clones dropped
/// first, when it ends (see [`crate::sessions_driver::start`]).
async fn serve_unicast(
    lines: &SessionLines,
    mut opened: OpenedSession,
    driver: &[DriverEntry],
    mut stop: watch::Receiver<bool>,
) -> Option<DriverOutcome> {
    let clock = opened.clock;
    let outcome = serve_link(
        lines,
        (&opened.actions, &mut opened.engine),
        &mut opened.inbound,
        clock,
        driver,
        &mut stop,
    )
    .await;
    opened.drain_to_close().await;
    outcome
}

/// [`serve_unicast`] over any link: the session `actions` and `engine` are of, read from
/// `inbound`. What the session still holds to send is its owner's to drain.
pub(crate) async fn serve_link<D: LinkDriver>(
    lines: &SessionLines,
    (actions, engine): (
        &Arc<SessionLinkActions>,
        &mut SessionFsmUnicastMachine<SessionActionsBinding>,
    ),
    inbound: &mut D,
    clock: TokioTime,
    driver: &[DriverEntry],
    stop: &mut watch::Receiver<bool>,
) -> Option<DriverOutcome> {
    let observer = Arc::new(wz::runtime_tokio::sync::PlainMutex::new(
        ApplicationLayerObserver::new(),
    ));
    let session = TokioSession::new(actions.clone(), observer.clone(), Arc::new(clock));
    let mut roles = crate::sessions_driver::start(lines, &session, driver);
    // A question asked with a timeout (`get`, `query`, `liveliness_get`) is
    // answered with its final when the deadline passes, but only if something
    // sweeps the pending table: the drive loop does not. The one-shot run modes
    // run this ticker beside their loop (`run_demo`'s sweep task); a session of
    // this process needs the same, or a question to a silent peer never ends.
    // It holds a clone of the session, so it ends with the roles.
    roles.push({
        let (session, actions) = (session.clone(), actions.clone());
        tokio::task::spawn_local(async move {
            loop {
                clock.sleep(SWEEP_CADENCE_MS).await;
                {
                    let mut obs = match observer.lock() {
                        Ok(guard) => guard,
                        Err(poisoned) => poisoned.into_inner(),
                    };
                    let now_ms = clock.now_monotonic_ms();
                    let _ = obs.face().replies.sweep_timed_out(now_ms);
                    let _ = obs.face().liveliness_gets.sweep_timed_out(now_ms);
                    for interest_id in obs.face().liveliness_gets.take_finalized() {
                        actions.prune_liveliness_get_interest(interest_id);
                    }
                }
                // The timed-out finals are staged by the deferred reply sinks and
                // run here, with the observer released.
                session.drain_deferred_fires();
            }
        })
    });
    let timeouts = SessionTimeouts::spec_defaults();
    let outcome = {
        let drive = drive_session_until_terminal(
            inbound,
            actions,
            engine,
            None,
            &clock,
            &timeouts,
            |event| session.dispatch_iteration_event(event),
        );
        ended_or_stopped(drive, stop).await
    };
    // The roles hold clones of the session, so they end before it is dropped.
    for role in &roles {
        role.abort();
    }
    for role in roles {
        let _ = role.await;
    }
    drop(session);
    if outcome.is_none() {
        actions.send_close_with_reason(CloseReason::Generic);
    }
    outcome
}

/// A listening session: bind one endpoint and hold up to `max_sessions`
/// accepted sessions at once.
async fn run_listen(
    lines: &SessionLines,
    whatami: WhatAmI,
    zid: SessionZid,
    endpoint: &str,
    max_sessions: usize,
    asked: &Asked<'_>,
    mut stop: watch::Receiver<bool>,
) -> SessionEnd {
    let accept =
        AcceptConfig::default().with_tcp_keepalive(crate::args::resolve_policy().tcp_keepalive());
    let mut listener = match bind_endpoint_with_config(endpoint, &accept).await {
        Ok(l) => l,
        Err(e) => {
            lines.say(&format!(
                "failed: cannot listen on {}: {e}",
                ShownEndpoint(endpoint)
            ));
            return SessionEnd::Failed;
        }
    };
    let bound = listener
        .local_addr_display()
        .unwrap_or_else(|_| endpoint.to_string());
    lines.say(&format!(
        "READY {} unicast listening on {bound}",
        whatami_name(whatami)
    ));
    // The Hello carries the address this session bound, as its own neighbours are
    // told it (`advertised_locator`); a bind-all address names nothing a scouter
    // could dial, so it advertises none.
    let locators: Vec<String> = match listener.local_addr() {
        Ok(addr) if !addr.ip().is_unspecified() => {
            vec![listener.advertised_locator(&addr.to_string())]
        }
        Ok(_) => Vec::new(),
        Err(_) => listener
            .local_addr_display()
            .ok()
            .map(|display| listener.advertised_locator(&display))
            .into_iter()
            .collect(),
    };
    if let Err(e) = answer_scouts(lines, whatami, &zid, asked.scouting, locators).await {
        lines.say(&format!("failed: {e}"));
        return SessionEnd::Failed;
    }
    let slots = Arc::new(Semaphore::new(max_sessions));
    let mut failed = false;
    let mut accepted = Vec::new();
    loop {
        let slot = tokio::select! {
            slot = slots.clone().acquire_owned() => slot,
            () = stopped(&mut stop) => break,
        };
        let Ok(slot) = slot else { break };
        let link: io::Result<DialedLink> = tokio::select! {
            link = accept_bound_on(&mut listener) => link,
            () = stopped(&mut stop) => break,
        };
        match link {
            Ok(link) => {
                let Ok(params) = unicast_params(lines, whatami, zid) else {
                    failed = true;
                    break;
                };
                let lines = lines.clone();
                let stop = stop.clone();
                let driver = asked.driver.to_vec();
                accepted.push(tokio::task::spawn_local(async move {
                    let opened = match accept_and_open_session(
                        link,
                        params,
                        TokioTime::new(),
                        None,
                        DEFAULT_OPEN_TICK_MS,
                    )
                    .await
                    {
                        Ok(opened) => opened,
                        Err(e) => {
                            lines.say(&format!("an accepted link did not open: {e:?}"));
                            drop(slot);
                            return;
                        }
                    };
                    let peer = opened
                        .peer_zid()
                        .map(|z| zid_to_zenoh_hex(&z))
                        .unwrap_or_else(|| "unknown".to_string());
                    lines.say(&format!("accepted {peer}"));
                    match serve_unicast(&lines, opened, &driver, stop).await {
                        None => lines.say(&format!("accepted {peer} closed")),
                        Some(outcome) => lines.say(&format!("accepted {peer} ended ({outcome:?})")),
                    }
                    drop(slot);
                }));
            }
            Err(e) => {
                lines.say(&format!("failed: accept on {bound}: {e}"));
                failed = true;
                break;
            }
        }
    }
    for task in accepted {
        let _ = task.await;
    }
    if failed {
        SessionEnd::Failed
    } else {
        SessionEnd::Closed
    }
}

/// The policy a group session is held to, and the interface it joined on: the link the
/// policy's `link_protocols` and `interfaces` axes read.
///
/// Read only where the group can be held to a policy (`access-acl-multicast`); a build with the
/// group and without that feature carries the value from the caller to the function that would
/// use it and no further, as the parameter it travels in says.
#[cfg(feature = "transport-multicast")]
#[cfg_attr(not(feature = "access-acl-multicast"), allow(dead_code))]
#[derive(Clone, Copy)]
struct GroupPolicy<'a> {
    access: &'a crate::sessions_access::AccessSpec,
    iface: Option<&'a str>,
}

/// A group session: join the group, then serve it for the life of the process
/// (`serve_group`), re-joining whenever the link is lost.
///
/// The FIRST join is the document's own and its failure is the session's
/// (`failed:`), as a router face reports a first bind that fails: a group that
/// never came up is a deploy error. Every later join is a re-join.
#[cfg(feature = "transport-multicast")]
async fn run_group(
    lines: &SessionLines,
    zid: SessionZid,
    endpoint: &str,
    join_interval_ms: u64,
    lease_ms: u64,
    access: Option<&crate::sessions_access::AccessSpec>,
    mut stop: watch::Receiver<bool>,
) -> SessionEnd {
    use wz::runtime_tokio::group_locator::{parse_group_locator, GroupLocator, PairRule};
    use wz::runtime_tokio::{McastGroupOptions, UdpDriver};

    // Read by the reader every engine opens a group from, so a document's group is refused or
    // joined as any other engine's is.
    let read = match parse_group_locator(endpoint, PairRule::OF_THE_BUILD) {
        Ok(GroupLocator::Udp(read)) => read,
        Ok(_) => {
            lines.say(&format!(
                "failed: {} is not a udp group endpoint",
                ShownEndpoint(endpoint)
            ));
            return SessionEnd::Failed;
        }
        Err(e) => {
            lines.say(&format!(
                "failed: {} is not a group endpoint: {e}",
                ShownEndpoint(endpoint)
            ));
            return SessionEnd::Failed;
        }
    };
    let (group, port) = (read.group().ip(), read.group().port());
    // One bind for the first join and every re-join, so a re-join installs
    // exactly the membership the first one did. Each join's session binds it
    // when it asks for its link. The link is upstream's shape: the group is read
    // on a joined socket and the session sends from a socket of its own, on an
    // ephemeral port (`io/zenoh-links/zenoh-link-udp/src/multicast.rs` @
    // `// Establish a unicast UDP socket`). The group keys a member by the
    // address its datagrams come from, so two members on one host sending from
    // the group's port would be read as one.
    // The node's snapshot: the two link policies of the group's sockets, and what the group's
    // parameters carry to its loop and its session, governing the group where the document's
    // `access.govern_multicast` asks.
    #[cfg_attr(not(feature = "access-acl-multicast"), allow(unused_mut))]
    let mut snapshot = crate::args::resolve_policy();
    #[cfg(feature = "access-acl-multicast")]
    if access.is_some_and(|access| access.govern_multicast) {
        if let Err(refused) =
            snapshot.select_govern_multicast(wz::runtime_tokio::policy::GovernMulticast::On)
        {
            lines.say(&format!("failed: govern-multicast on: {refused:?}"));
            return SessionEnd::Failed;
        }
    }
    let options = McastGroupOptions {
        keys: Some(read),
        ..McastGroupOptions::of_policy(&snapshot)
    };
    let bind = || UdpDriver::bind_multicast_link(group, port, options.as_socket_config());
    serve_group(
        endpoint,
        &group_params(zid, join_interval_ms, lease_ms, &snapshot),
        bind,
        access.map(|access| GroupPolicy {
            access,
            iface: options.as_socket_config().iface,
        }),
        &mut stop,
        |line| lines.say(line),
    )
    .await
}

/// The group profile a router's face advertises (`router_group_params`), as a
/// peer: version 0x09, 2-bit resolutions, a 2048-byte batch, no per-priority
/// offer, the queue of the node's snapshot `policy`, which the parameters also carry to the
/// group's drive loop and session. The two intervals are the document's.
#[cfg(feature = "transport-multicast")]
fn group_params(
    zid: SessionZid,
    join_interval_ms: u64,
    lease_ms: u64,
    policy: &wz::runtime_tokio::policy::SessionPolicy,
) -> wz::runtime_tokio::multicast_glue::MulticastParams {
    // A sessions document states no limits: the build's are the group's, named here.
    let limits = wz::runtime_tokio::limits::SessionLimits::BUILD;
    wz::runtime_tokio::multicast_glue::MulticastParams {
        whatami: WhatAmI::Peer,
        zid,
        lease_ms,
        join_interval_ms,
        seq_num_res: 0x02,
        req_id_res: 0x02,
        batch_size: 2_048,
        is_qos: false,
        compression: false,
        tx_queue: wz::runtime_tokio::session_glue::TxQueueConf::of_snapshot(policy, &limits),
        link_rx: Default::default(),
        // The demo's group is zenoh-pico's, as its batch is.
        // A sessions document states no cap on a group's members, as pico has none: the table's
        // rows are the bound.
        max_sessions: None,
        policy: *policy,
        limits,
    }
}

/// Install the policy a group session is held to, and tell the session which link the group
/// runs over so the policy's `link_protocols` and `interfaces` axes read the right one.
///
/// The policy is the `--acl-deny` one (`sessions_access::deny_policy`). Whether the group obeys it
/// is the session's `govern-multicast` policy, which `access.govern_multicast` states: off, the
/// policy is installed and the group is left alone, which is upstream's behaviour, and the line
/// below says so, so a document that wrote a policy and sees nothing denied is told why.
#[cfg(feature = "access-acl-multicast")]
fn hold_to_policy(
    session: &wz::runtime_tokio::session::TokioMulticastSession,
    policy: GroupPolicy<'_>,
    say: &mut impl FnMut(&str),
) {
    use wz::runtime_tokio::interceptor::{InterceptorConfig, InterceptorSink};

    session.set_group_link_subject(wz::runtime_tokio::link_interfaces::multicast_link_subject(
        policy.iface,
    ));
    session.set_interceptors(
        InterceptorConfig::default()
            .with_acl(crate::sessions_access::deny_policy(&policy.access.acl_deny)),
    );
    say(&format!(
        "access: deny {} -- {}",
        policy.access.acl_deny,
        if session.policy().govern_multicast() {
            "the group is held to it"
        } else {
            "installed, and the group is left alone (govern-multicast is off)"
        }
    ));
}

/// Join a group and serve it until the process stops, re-joining after every
/// lost link. `bind` makes each join's link, and runs when that join's session
/// asks for it. The FIRST join's failure is the session's (`failed: cannot
/// join`), as a router face reports a first bind that fails.
///
/// # Why this loops
///
/// A drive that runs once turns a `LinkLost` — a socket error, an interface
/// going down and coming back — into a session that is gone for the life of
/// the process while its siblings keep serving, and nothing re-joins the group.
/// pico re-arms the same reopen task from a multicast lease failure that its
/// unicast one arms, and a wz router face re-joins too. This session re-joins
/// on the router face's own schedule and wait (`GroupRejoin`,
/// `rejoin_group_session`), shared rather than copied, so the two cannot drift:
/// zenoh's 1000 / 4000 / x2 retry period, the wait and the re-bind both raced
/// against the stop.
///
/// Each join gets a fresh peer table, as each router-face join does: the
/// members it held were reached over the link that died. The application
/// observer and the send producer are the session's and outlive the joins.
///
/// # What it reports
///
/// Each line goes to `say` without the `wz-ap-demo session <name>:` prefix,
/// which the caller adds: `READY peer multicast joined <endpoint>` once,
/// `peer arrived` / `peer lost` per member, `link lost (<why>); re-joining in
/// <ms>ms` and `re-join failed (<why>); retrying in <ms>ms` while down,
/// `rejoined <endpoint>` when back, and `ended (<why>)` when the drive stops
/// for a reason that is neither a stop nor a lost link.
#[cfg(feature = "transport-multicast")]
async fn serve_group<D, B, Fut>(
    endpoint: &str,
    params: &wz::runtime_tokio::multicast_glue::MulticastParams,
    bind: B,
    #[cfg_attr(not(feature = "access-acl-multicast"), allow(unused_variables))] policy: Option<
        GroupPolicy<'_>,
    >,
    stop: &mut watch::Receiver<bool>,
    mut say: impl FnMut(&str),
) -> SessionEnd
where
    D: wz::runtime_tokio::multicast_glue::MulticastLinkDriver,
    B: FnMut() -> Fut,
    Fut: std::future::Future<Output = io::Result<D>>,
{
    use wz::runtime_tokio::multicast_glue::{
        drive_multicast_session_with_shutdown, group_face_dispatcher, member_keys,
        open_multicast_session, rejoin_group_session, GroupRejoin, MulticastDriveConfig,
        MulticastLink, MulticastOutcome, MulticastTxProducer,
    };
    use wz::runtime_tokio::session::TokioMulticastSession;
    use wz::runtime_tokio::session_glue::IterationEvent;

    let producer = MulticastTxProducer::new();
    let clock = Arc::new(TokioTime::new());
    // The node's snapshot the group's parameters carry, which the session's declarations read.
    let session = TokioMulticastSession::new_multicast(
        Arc::new(wz::runtime_tokio::sync::PlainMutex::new(
            ApplicationLayerObserver::new(),
        )),
        clock.clone(),
        params.policy,
        producer.clone(),
    );
    // The policy this session is held to, when the document asks for one: installed once, read
    // by the group's egress check and by the ingress gate every dispatcher below carries.
    #[cfg(feature = "access-acl-multicast")]
    if let Some(policy) = policy {
        hold_to_policy(&session, policy, &mut say);
    }
    let mut rejoin = GroupRejoin::new();
    // The keys the group's index of its members hashes under, drawn once for every join.
    let member_keys = match member_keys() {
        Ok(keys) => keys,
        Err(e) => {
            say(&format!("failed: cannot join {endpoint}: {e}"));
            return SessionEnd::Failed;
        }
    };
    // A dispatcher is built anew on every re-join, and the gate lives on the dispatcher, so
    // each one is given it here rather than the first alone. Its table is the runtime's group
    // face's, so the two hold their members to one decision.
    let new_dispatcher = || {
        #[cfg_attr(not(feature = "access-acl-multicast"), allow(unused_mut))]
        let mut dispatcher = group_face_dispatcher(params, false, member_keys.clone());
        #[cfg(feature = "access-acl-multicast")]
        session.install_ingress_gate(&mut dispatcher);
        dispatcher
    };
    let mut dispatcher = Box::new(new_dispatcher());
    let mut link = MulticastLink::new(bind);
    if let Err(e) = open_multicast_session(&mut dispatcher, &mut link).await {
        say(&format!("failed: cannot join {endpoint}: {e}"));
        return SessionEnd::Failed;
    }
    say(&format!("READY peer multicast joined {endpoint}"));
    loop {
        let outcome = drive_multicast_session_with_shutdown(
            &mut dispatcher,
            MulticastDriveConfig {
                params,
                tick_ms: 10,
                max_iters: None,
            },
            &mut link,
            clock.as_ref(),
            |event| {
                match &event {
                    IterationEvent::MulticastPeerArrived(arrived) => say(&format!(
                        "peer arrived {}",
                        zid_to_zenoh_hex(arrived.zid.as_slice())
                    )),
                    IterationEvent::MulticastPeerLost(lost) => say(&format!(
                        "peer lost {} ({:?})",
                        zid_to_zenoh_hex(lost.peer.as_slice()),
                        lost.reason
                    )),
                    _ => {}
                }
                session.dispatch_multicast_iteration_event(event);
            },
            &producer,
            stop,
        )
        .await;
        let Some(delay) = rejoin.wait_for(&outcome) else {
            return match outcome {
                MulticastOutcome::Stopped if *stop.borrow() => SessionEnd::Closed,
                outcome => {
                    say(&format!("ended ({outcome:?})"));
                    SessionEnd::Ended
                }
            };
        };
        match &outcome {
            MulticastOutcome::LinkLost(cause) => {
                say(&format!("link lost ({cause:?}); re-joining in {delay}ms"))
            }
            outcome => say(&format!("link lost ({outcome:?}); re-joining in {delay}ms")),
        }
        let rejoined = rejoin_group_session(
            &mut dispatcher,
            &new_dispatcher,
            &mut link,
            clock.as_ref(),
            &mut rejoin,
            stop,
            delay,
            |err, retry| say(&format!("re-join failed ({err}); retrying in {retry}ms")),
        )
        .await;
        if !rejoined {
            // Told to stop while the group was down: there is no link to
            // announce a departure on, and the process is closing.
            return SessionEnd::Closed;
        }
        say(&format!("rejoined {endpoint}"));
    }
}

/// The rules admitted multicast documents in every build; this build cannot
/// run one, and `SessionsPlan::build_refusals` refuses it before anything
/// starts, so this arm is reached only if those two disagree.
#[cfg(not(feature = "transport-multicast"))]
async fn run_group(
    lines: &SessionLines,
    _zid: SessionZid,
    _endpoint: &str,
    _join_interval_ms: u64,
    _lease_ms: u64,
    _access: Option<&crate::sessions_access::AccessSpec>,
    _stop: watch::Receiver<bool>,
) -> SessionEnd {
    lines.say("failed: this build has no multicast transport");
    SessionEnd::Failed
}

/// The sessions of one process, each a stand-in that ends as its name says: how one's end reaches
/// the others, and the process.
#[cfg(test)]
mod process_tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use tokio::sync::Notify;

    use super::{run_sessions_until, stopped, SessionEnd};
    use crate::sessions::read_sessions_document;

    /// What a run of the sessions `names` came to, and what happened in it, in order. A session
    /// called `fails` fails at once and any other serves until it is told to stop; the process is
    /// signalled once `before` sessions are under way or over.
    async fn run_of(names: &[&str], before: usize) -> (bool, Vec<String>) {
        let sessions: Vec<String> = names
            .iter()
            .map(|name| {
                format!(
                    r#"{{ name: "{name}", mode: "client", transport: "unicast",
                         connect: {{ endpoints: ["tcp/192.0.2.1:7447"] }} }}"#
                )
            })
            .collect();
        let plan = read_sessions_document(&format!("{{ sessions: [ {} ] }}", sessions.join(", ")))
            .expect("a document of client sessions");
        let happened = Rc::new(RefCell::new(Vec::<String>::new()));
        let more = Rc::new(Notify::new());
        let signalled = async {
            while happened.borrow().len() < before {
                more.notified().await;
            }
            happened.borrow_mut().push("signalled".to_owned());
        };
        let run = |spec: crate::sessions::SessionSpec, _zid, mut stop| {
            let (happened, more) = (happened.clone(), more.clone());
            async move {
                let does = |what: &str| {
                    happened.borrow_mut().push(format!("{} {what}", spec.name));
                    more.notify_one();
                };
                if spec.name == "fails" {
                    does("failed");
                    return SessionEnd::Failed;
                }
                does("serves");
                stopped(&mut stop).await;
                does("closed");
                SessionEnd::Closed
            }
        };
        let none_failed = run_sessions_until(signalled, plan, run)
            .await
            .expect("every zid is drawn");
        let happened = happened.borrow().clone();
        (none_failed, happened)
    }

    /// A session that fails leaves the others serving until the process is signalled, and the
    /// run says that one failed. Turned red by a failure that stops the others, or that the
    /// run's end forgets.
    #[tokio::test]
    async fn a_session_that_fails_leaves_the_others_serving() {
        let (none_failed, happened) = run_of(&["fails", "serves"], 2).await;
        assert!(!none_failed);
        assert_eq!(
            happened,
            [
                "fails failed",
                "serves serves",
                "signalled",
                "serves closed"
            ]
        );
    }

    /// A signal stops every session, and the run ends once each has closed. Turned red by a signal
    /// that ends the run before its sessions, or that does not reach one of them.
    #[tokio::test]
    async fn a_signal_stops_every_session() {
        let (none_failed, mut happened) = run_of(&["one", "two"], 2).await;
        assert!(none_failed);
        assert_eq!(happened.remove(2), "signalled");
        happened.sort();
        assert_eq!(
            happened,
            ["one closed", "one serves", "two closed", "two serves"]
        );
    }

    /// With every session over there is nothing to be signalled for: the run ends by itself.
    #[tokio::test]
    async fn a_run_whose_sessions_are_over_ends_unsignalled() {
        let (none_failed, happened) = run_of(&["fails"], usize::MAX).await;
        assert!(!none_failed);
        assert_eq!(happened, ["fails failed"]);
    }
}

/// The report of a session whose peer ended while the process was stopping.
#[cfg(test)]
mod stop_order_tests {
    use tokio::sync::watch;

    use super::ended_or_stopped;

    /// Both the stop and the end are ready: the stop wins, every time. An unbiased
    /// `select!` picks at random, which this loop would catch within a few turns.
    #[tokio::test]
    async fn a_stop_wins_over_an_end_that_is_ready_with_it() {
        let (stop_tx, mut stop) = watch::channel(false);
        stop_tx.send(true).expect("a receiver is held");
        for turn in 0..1000 {
            let ended = ended_or_stopped(std::future::ready(7_u8), &mut stop).await;
            assert_eq!(ended, None, "turn {turn} reported the end over the stop");
        }
    }

    /// Without a stop the end is what is reported, with what it carried.
    #[tokio::test]
    async fn an_end_with_no_stop_is_reported_with_its_outcome() {
        let (_stop_tx, mut stop) = watch::channel(false);
        let ended = ended_or_stopped(std::future::ready(7_u8), &mut stop).await;
        assert_eq!(ended, Some(7));
    }
}

#[cfg(all(test, feature = "transport-multicast"))]
mod group_endpoint_tests {
    use wz::runtime_tokio::group_locator::{parse_group_locator, GroupLocator, PairRule};

    /// The group endpoints a sessions document admits are read by the one group reader into
    /// the address, the port and the interface a group session joins by.
    #[test]
    fn a_documents_group_endpoint_is_read_by_the_group_reader() {
        let Ok(GroupLocator::Udp(v4)) =
            parse_group_locator("udp/224.0.0.224:7446", PairRule::OF_THE_BUILD)
        else {
            panic!("an IPv4 group endpoint");
        };
        assert_eq!(v4.group(), "224.0.0.224:7446".parse().unwrap());
        assert_eq!(v4.iface(), None);
        let Ok(GroupLocator::Udp(v6)) =
            parse_group_locator("udp/[ff02::1]:7447#iface=lo", PairRule::OF_THE_BUILD)
        else {
            panic!("an IPv6 group endpoint");
        };
        assert_eq!(v6.group(), "[ff02::1]:7447".parse().unwrap());
        assert_eq!(v6.iface(), Some("lo"));
    }
}

/// A group session over an in-memory group: the real drive loop, the real
/// re-join schedule and wait, and a link the test can cut. Time is paused, so
/// the 1000 / 2000 / 4000 ms waits are the schedule's and cost nothing. What a
/// session sends is written on another thread, which paused time does not wait
/// for, so nothing here is counted in turns or in time: a test waits for the line
/// itself, or reads what a session sent once that session has ended.
#[cfg(all(test, feature = "transport-multicast"))]
mod group_rejoin_tests {
    use std::cell::{Cell, RefCell};
    use std::future::{ready, Future, Ready};
    use std::io;
    use std::net::{Ipv4Addr, SocketAddr};
    use std::sync::Arc;

    use tokio::sync::{watch, Notify};

    use wz::runtime_tokio::zid_hex::zid_to_zenoh_hex;
    use wz::runtime_tokio::{LinkDriver, LinkEvent};
    use wz_runtime_tokio_test_support::multicast_bus::{GroupBus, GroupBusLink};

    use super::{group_params, serve_group, SessionEnd, SessionZid};

    /// The snapshot of a zenoh node, as every session of this runtime opens: these cases are
    /// about re-joining a group, which no policy changes.
    const DEFAULTS: wz::runtime_tokio::policy::SessionPolicy =
        wz::runtime_tokio::policy::SessionPolicy::of_original(
            wz::runtime_tokio::policy::Original::Zenoh,
        );

    const ENDPOINT: &str = "udp/224.0.0.224:7446";

    /// A group's queue carries the queue policies of the snapshot the node hands it, not the
    /// build's: each value of `tx-no-progress-deadline` the domain allows is selected, and the
    /// queue has its window exactly when the value is on.
    #[test]
    fn a_groups_queue_carries_the_policies_of_the_nodes_snapshot() {
        use wz::runtime_tokio::policy::TxNoProgressDeadline;
        for value in [TxNoProgressDeadline::On, TxNoProgressDeadline::Off] {
            let mut policy = DEFAULTS;
            if policy.select_tx_no_progress_deadline(value).is_err() {
                continue;
            }
            let params = group_params(SessionZid::from([0xE5]), 100, 1_000, &policy);
            assert_eq!(
                params.tx_queue.no_progress_us.is_some(),
                bool::from(value),
                "{value:?}"
            );
        }
    }

    fn addr(port: u16) -> SocketAddr {
        SocketAddr::from((Ipv4Addr::LOCALHOST, port))
    }

    /// What one session said, in order, and whether it has ended.
    #[derive(Default)]
    struct Said {
        lines: RefCell<Vec<String>>,
        ended: Cell<bool>,
        more: Notify,
    }

    impl Said {
        fn count(&self, needle: &str) -> usize {
            self.those(|line| line.contains(needle)).len()
        }

        fn those(&self, of_interest: impl Fn(&str) -> bool) -> Vec<String> {
            let lines = self.lines.borrow();
            lines.iter().filter(|l| of_interest(l)).cloned().collect()
        }

        /// Wait until `n` lines contain `needle`. A session that ended short of them says no more,
        /// which fails the test.
        async fn until(&self, needle: &str, n: usize) {
            while self.count(needle) < n {
                assert!(
                    !self.ended.get(),
                    "ended before {n} line(s) with {needle:?}: {:#?}",
                    self.lines.borrow()
                );
                self.more.notified().await;
            }
        }
    }

    /// Serve the group as `zid`, each join over the link `bind` makes, until `stop`.
    async fn serve<B, Fut>(
        zid: SessionZid,
        bind: B,
        mut stop: watch::Receiver<bool>,
        said: &Said,
    ) -> SessionEnd
    where
        B: FnMut() -> Fut,
        Fut: Future<Output = io::Result<GroupBusLink>>,
    {
        let end = serve_group(
            ENDPOINT,
            &group_params(zid, 100, 1_000, &DEFAULTS),
            bind,
            None,
            &mut stop,
            |line| {
                said.lines.borrow_mut().push(line.to_string());
                said.more.notify_one();
            },
        )
        .await;
        said.ended.set(true);
        said.more.notify_one();
        end
    }

    /// A first join over `link`, and an error for every join after it.
    fn once(
        link: GroupBusLink,
        why: &'static str,
    ) -> impl FnMut() -> Ready<io::Result<GroupBusLink>> {
        let mut link = Some(link);
        move || ready(link.take().ok_or_else(|| io::Error::other(why)))
    }

    /// Item 900 follow-up — a group session whose link is lost three times
    /// re-joins three times, on the router face's growing schedule, admits the
    /// other member again after every re-join (and is admitted again by it),
    /// and still closes at the host's stop.
    ///
    /// A drive that runs once ends at the first `LinkLost`: no `rejoined`
    /// line, and `until` fails naming what the session did say.
    #[tokio::test(start_paused = true)]
    async fn a_lost_group_link_is_rejoined_and_admits_a_member_again() {
        let bus = GroupBus::new(ENDPOINT);
        let (stop_tx, stop_rx) = watch::channel(false);
        let carrier = Arc::new(Notify::new());
        let (a_said, b_said) = (Said::default(), Said::default());
        let (zid_a, zid_b) = (
            SessionZid::from([0xA1, 0x01]),
            SessionZid::from([0xB2, 0x02]),
        );
        let (hex_a, hex_b) = (zid_to_zenoh_hex(&zid_a), zid_to_zenoh_hex(&zid_b));
        let binds = Cell::new(0u16);
        let bind_a = || {
            binds.set(binds.get() + 1);
            ready(Ok(bus.attach(addr(1_000 + binds.get()), carrier.clone())))
        };
        // B is never cut.
        let bind_b = once(
            bus.attach(addr(2_000), Arc::new(Notify::new())),
            "b never re-binds",
        );

        let script = async {
            let arrived_b = format!("peer arrived {hex_b}");
            let arrived_a = format!("peer arrived {hex_a}");
            a_said.until(&arrived_b, 1).await;
            b_said.until(&arrived_a, 1).await;
            for round in 1..=3 {
                carrier.notify_one();
                a_said.until("rejoined", round).await;
                a_said.until(&arrived_b, round + 1).await;
                b_said.until(&arrived_a, round + 1).await;
            }
            stop_tx.send(true).unwrap();
        };
        let (end_a, end_b, ()) = tokio::join!(
            serve(zid_a, bind_a, stop_rx.clone(), &a_said),
            serve(zid_b, bind_b, stop_rx, &b_said),
            script
        );

        assert_eq!(end_a, SessionEnd::Closed);
        assert_eq!(end_b, SessionEnd::Closed);
        assert_eq!(binds.get(), 4, "one first join and three re-joins");
        assert_eq!(
            a_said.those(|line| line.starts_with("link lost")),
            [
                "link lost (OsError(0)); re-joining in 1000ms",
                "link lost (OsError(0)); re-joining in 2000ms",
                "link lost (OsError(0)); re-joining in 4000ms",
            ],
            "the router face's schedule: zenoh's 1000 / 4000 / x2"
        );
        assert_eq!(a_said.count("READY peer multicast joined"), 1);
        assert_eq!(a_said.count(&format!("rejoined {ENDPOINT}")), 3);
        assert_eq!(
            b_said.count("link lost"),
            0,
            "the other member was never cut"
        );
    }

    /// A member that stops announces its departure: the member that stays
    /// reports it lost as `Closed`, the Close read off the group, and not as
    /// `LeaseExpired`, the same loss inferred from silence a lease later.
    ///
    /// A session ends once all it queued is written, so what A sent, its Close
    /// last, waits on B's link before B serves: a Close that A queued and the
    /// group never carried is not among it, and leaves B to A's lease.
    #[tokio::test(start_paused = true)]
    async fn a_member_that_stops_is_reported_closed_by_the_other() {
        let bus = GroupBus::new(ENDPOINT);
        let attach = |port| bus.attach(addr(port), Arc::new(Notify::new()));
        let (zid_a, zid_b) = (
            SessionZid::from([0xA1, 0x01]),
            SessionZid::from([0xB2, 0x02]),
        );
        let lost_a = format!("peer lost {}", zid_to_zenoh_hex(&zid_a));
        let (a_link, b_link, mut witness) = (attach(4_001), attach(4_002), attach(4_003));

        let (a_said, b_said) = (Said::default(), Said::default());
        let (stop_a_tx, stop_a_rx) = watch::channel(false);
        let a_joined = async {
            let heard = witness.poll_event().await;
            assert!(matches!(heard, LinkEvent::Rx(_)), "A's Join, {heard:?}");
            stop_a_tx.send(true).unwrap();
        };
        let (end_a, ()) = tokio::join!(
            serve(zid_a, once(a_link, "a never re-binds"), stop_a_rx, &a_said),
            a_joined
        );
        assert_eq!(end_a, SessionEnd::Closed);

        let (stop_b_tx, stop_b_rx) = watch::channel(false);
        let a_is_lost = async {
            b_said.until(&lost_a, 1).await;
            stop_b_tx.send(true).unwrap();
        };
        let (end_b, ()) = tokio::join!(
            serve(zid_b, once(b_link, "b never re-binds"), stop_b_rx, &b_said),
            a_is_lost
        );
        assert_eq!(end_b, SessionEnd::Closed);
        assert_eq!(
            b_said.those(|line| line.starts_with("peer lost")),
            [format!("{lost_a} (Closed)")],
            "B must learn of A's stop from A's Close; the session said {:#?}",
            b_said.lines.borrow()
        );
        assert_eq!(b_said.count("link lost"), 0, "B's link was never cut");
    }

    /// A stop that arrives while the group is down — every re-bind failing —
    /// closes the session at the signal, not one backoff later, and each
    /// failed re-bind was reported with its wait.
    #[tokio::test(start_paused = true)]
    async fn a_stop_while_the_group_is_down_closes_at_the_signal() {
        let bus = GroupBus::new(ENDPOINT);
        let (stop_tx, stop_rx) = watch::channel(false);
        let carrier = Arc::new(Notify::new());
        let said = Said::default();
        // The first join binds; every re-bind after the link drops fails.
        let bind = once(
            bus.attach(addr(3_000), carrier.clone()),
            "the interface is down",
        );
        let signalled_at = Cell::new(None);

        let a = async {
            let end = serve(SessionZid::from([0xC3]), bind, stop_rx, &said).await;
            (end, tokio::time::Instant::now())
        };
        let script = async {
            said.until("READY", 1).await;
            carrier.notify_one();
            said.until("re-join failed", 2).await;
            signalled_at.set(Some(tokio::time::Instant::now()));
            stop_tx.send(true).unwrap();
        };
        let ((end, ended_at), ()) = tokio::join!(a, script);

        assert_eq!(end, SessionEnd::Closed);
        assert_eq!(
            Some(ended_at),
            signalled_at.get(),
            "the stop must be taken at the signal, not after the pending wait"
        );
        assert_eq!(
            said.count("re-join failed (the interface is down); retrying in 2000ms"),
            1,
            "{:#?}",
            said.lines.borrow()
        );
        assert_eq!(said.count("rejoined"), 0);
    }

    /// The FIRST join's failure is the session's: its session asked for the
    /// link, the bind failed, nothing is served or re-joined, and the line says
    /// why.
    #[tokio::test(start_paused = true)]
    async fn a_group_whose_first_join_fails_ends_failed() {
        let (_stop_tx, stop) = watch::channel(false);
        let said = Said::default();
        let binds = Cell::new(0u16);
        let bind = || {
            binds.set(binds.get() + 1);
            ready(Err(io::Error::other("no such interface")))
        };
        let end = serve(SessionZid::from([0xD4]), bind, stop, &said).await;

        assert_eq!(end, SessionEnd::Failed);
        assert_eq!(binds.get(), 1, "a first join that fails is not retried");
        assert_eq!(
            *said.lines.borrow(),
            [format!("failed: cannot join {ENDPOINT}: no such interface")]
        );
    }
}

/// The policy a group session is held to (`access`): installed on the session, and obeyed by the
/// group only when the document says so.
#[cfg(all(test, feature = "access-acl-multicast"))]
mod group_access_tests {
    use std::sync::Arc;

    use wz::runtime_tokio::multicast_glue::MulticastTxTap;
    use wz::runtime_tokio::session::{PublishOptions, TokioMulticastSession};

    use super::*;
    use crate::sessions_access::AccessSpec;

    /// A group session over a tapped pipeline, governing its group as `govern_multicast` says, and
    /// the tap that sees what it sends.
    fn session_and_tap(govern_multicast: bool) -> (TokioMulticastSession, MulticastTxTap) {
        let mut policy = wz_runtime_tokio_test_support::fixture_policy();
        if govern_multicast {
            policy
                .select_govern_multicast(wz::runtime_tokio::policy::GovernMulticast::On)
                .expect("a build carrying access-acl-multicast admits it on");
        }
        let params = group_params(
            SessionZid::from([0xAA, 0xBB, 0xCC, 0xDD]),
            100,
            1_000,
            &policy,
        );
        let (producer, tap) = MulticastTxTap::attach(&params);
        let session = TokioMulticastSession::new_multicast(
            Arc::new(wz::runtime_tokio::sync::PlainMutex::new(
                ApplicationLayerObserver::new(),
            )),
            Arc::new(TokioTime::new()),
            params.policy,
            producer,
        );
        (session, tap)
    }

    /// Whether publishing `key` put a datagram on the group's pipeline.
    fn sent(session: &TokioMulticastSession, tap: &mut MulticastTxTap, key: &str) -> bool {
        session
            .publish(key, b"x", PublishOptions::put())
            .expect("a Put builds, and a denied one is consumed");
        tap.try_next().is_some()
    }

    fn held_to(govern_multicast: bool) -> (TokioMulticastSession, MulticastTxTap, Vec<String>) {
        let (session, tap) = session_and_tap(govern_multicast);
        let spec = AccessSpec {
            acl_deny: "admin/**".into(),
            govern_multicast,
        };
        let mut said = Vec::new();
        hold_to_policy(
            &session,
            GroupPolicy {
                access: &spec,
                iface: Some("eth0"),
            },
            &mut |line: &str| said.push(line.to_string()),
        );
        (session, tap, said)
    }

    /// `govern_multicast: true`: the denied key does not reach the group, an allowed one does,
    /// and the line says the group is held to the policy.
    #[test]
    fn a_governed_group_does_not_send_the_denied_key() {
        let (session, mut tap, said) = held_to(true);
        assert!(!sent(&session, &mut tap, "admin/secret"));
        assert!(sent(&session, &mut tap, "demo/data"));
        assert_eq!(said.len(), 1);
        assert!(said[0].contains("the group is held to it"), "{said:?}");
    }

    /// `govern_multicast: false` (the default): the policy is installed and the group is left
    /// alone, which is upstream's behaviour, and the line says so.
    #[test]
    fn an_ungoverned_group_sends_what_the_policy_would_deny() {
        let (session, mut tap, said) = held_to(false);
        assert!(sent(&session, &mut tap, "admin/secret"));
        assert_eq!(said.len(), 1);
        assert!(
            said[0].contains("the group is left alone"),
            "the line must explain why nothing is denied: {said:?}"
        );
    }
}
