// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session opened from its plan (`open-plan`) finds over the host's sockets for its life,
//! as zenoh's runtime starts it beside the session's open (`zenoh/src/net/runtime/orchestrator.rs`
//! @ `self.start_scout(listen, autoconnect, addr, ifaces).await?;`): the faces to the nodes its
//! scouting finds where it autoconnects ([`super::autoconnect`]), and the start window its open is
//! held for. A client's lookup of its node is its dial walk's (`crate::look_up`), and its answer to
//! a Scout the session's own read's (`scout-answer`), both the open's. Every ABI over this engine
//! that opens from a plan starts it the same way, so it is the engine's and not one copy an ABI.

use core::time::Duration;
use std::time::Instant;

use wz_capi_port::{EngineCallbacks, ScoutAsk, SessionDrive};
use wz_open_plan::open_plan::OpenPlan;
use wz_open_plan::scouting_plan::ScoutingPlan;
use wz_open_plan::startup_phase::{endpoint_policy, endpoint_schedule, PhaseArm};
use wz_runtime_coop::ClockSource;
use wz_runtime_posix::group::MulticastSocket;
use wz_runtime_posix::scouting::ReadableAmong;
use wz_session_core::policy::SessionPolicy;
use wz_session_core::scouting_host::ScoutedHello;
use wz_session_core::WhatAmI;

use super::autoconnect::{AutoconnectSockets, Connecting};
use crate::{CoopEngine, CoopLinks, EngineHold};

/// How often an open in its start window looks whether what it waits for has been reached.
const WINDOW_LOOK: Duration = Duration::from_millis(10);

/// What of its plan a session's scouting reads once the session is open.
pub struct ScoutedPlan {
    role: WhatAmI,
    scouting: Option<ScoutingPlan>,
    /// How long a peer's open waits for its start conditions, where it waits.
    window: Option<Duration>,
    /// The rows of the endpoints the peer connects behind its open, each of which its start
    /// conditions wait for.
    behind: Vec<usize>,
    /// How long a router's open is held, whatever it found.
    router_hold: Option<Duration>,
    /// How long a face to a node found is given to come up (`transport/unicast/open_timeout`).
    open_wait: Duration,
}

impl ScoutedPlan {
    /// A peer that scouts or states endpoints to dial waits up to `scouting/delay` for its
    /// start conditions, unless `open/return_conditions/connect_scouted` is off, as zenoh's
    /// does (`zenoh/src/net/runtime/orchestrator.rs` @
    /// `&& tokio::time::timeout(delay, self.state.start_conditions.notified())`): a node
    /// reached, and each endpoint it connects in the background
    /// (`self.spawn_peer_connector(endpoint.clone()).await`) among those reached. A router's
    /// open is held `scouting/delay` in full, as zenoh's `start_router` ends
    /// (`tokio::time::sleep(delay).await;`).
    pub fn of(plan: &OpenPlan) -> Self {
        let waits =
            plan.role == WhatAmI::Peer && (plan.scouting.is_some() || !plan.connect.is_empty());
        let behind = plan
            .connect
            .iter()
            .enumerate()
            .filter(|(_, endpoint)| {
                let policy = endpoint_policy(plan.dial.policy, endpoint);
                let schedule = endpoint_schedule(plan.dial.schedule, endpoint);
                policy.arm(schedule) == PhaseArm::RetryInBackground
            })
            .map(|(row, _)| row)
            .collect();
        Self {
            role: plan.role,
            scouting: plan.scouting.clone(),
            window: plan.dial.start_window.filter(|_| waits),
            behind,
            router_hold: (plan.role == WhatAmI::Router).then_some(plan.dial.router_hold),
            open_wait: plan.dial.open_timeout,
        }
    }
}

/// The thread a session connects on, holding the session's engine until it is dropped or the
/// session is closed: what an ABI keeps beside the session's drive, dropped before it.
pub struct Scouted {
    _connecting: Option<Connecting>,
}

/// Why what a session finds did not start, which fails its open: the system refused the thread it
/// runs on, as zenoh's open fails on a scouting socket it cannot bind.
#[derive(Debug)]
pub struct NotStarted(pub std::io::Error);

impl core::fmt::Display for NotStarted {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        self.0.fmt(f)
    }
}

/// Start what `plan` states for the session `engine` holds, under `policy`, its Scouts asked on
/// the host's sockets `S` and timed by `clock`, and hold the open for its window.
pub fn start<S, K, L, C, Abi>(
    clock: K,
    plan: ScoutedPlan,
    policy: &SessionPolicy,
    engine: &EngineHold<CoopEngine<L, C, Abi>>,
) -> Result<Scouted, NotStarted>
where
    S: MulticastSocket + ReadableAmong + 'static,
    K: ClockSource + Send + 'static,
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
    EngineHold<CoopEngine<L, C, Abi>>: Send,
{
    let connecting = match plan.scouting {
        Some(scouting) => connecting::<S, K, L, C, Abi>(
            clock,
            scouting,
            plan.role,
            policy,
            plan.open_wait,
            engine,
        )
        .map_err(NotStarted)?,
        None => None,
    };
    match (plan.router_hold, plan.window) {
        (Some(hold), _) => std::thread::sleep(hold),
        (None, Some(window)) => {
            // A window past the clock's reach has no end but the start it waits for.
            let deadline = Instant::now().checked_add(window);
            while !started(&plan.behind, engine)
                && deadline.is_none_or(|deadline| Instant::now() < deadline)
            {
                std::thread::sleep(WINDOW_LOOK);
            }
        }
        (None, None) => {}
    }
    Ok(Scouted {
        _connecting: connecting,
    })
}

/// Whether the start conditions of a peer's open are met: zenoh's are told only as a node's
/// face comes up, a connector of an endpoint behind the open ending with it
/// (`zenoh/src/net/runtime/orchestrator.rs` @
/// `if peer_connectors.iter().all(|pc| pc.terminated) {`), so a node is reached and every
/// endpoint `behind` is among those reached.
fn started<L, C, Abi>(behind: &[usize], engine: &CoopEngine<L, C, Abi>) -> bool
where
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
{
    engine.faces_up() > 0 && behind.iter().all(|row| engine.endpoint_up(*row))
}

/// The faces to the nodes the scouting finds that its autoconnect admits, for a node that
/// looks for anyone: a client's scouting looks only for the first node to open to (its
/// lookup).
fn connecting<S, K, L, C, Abi>(
    clock: K,
    scouting: ScoutingPlan,
    role: WhatAmI,
    policy: &SessionPolicy,
    open_wait: Duration,
    engine: &EngineHold<CoopEngine<L, C, Abi>>,
) -> std::io::Result<Option<Connecting>>
where
    S: MulticastSocket + ReadableAmong + 'static,
    K: ClockSource + Send + 'static,
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
    EngineHold<CoopEngine<L, C, Abi>>: Send,
{
    if role == WhatAmI::Client || !scouting.scouts() {
        return Ok(None);
    }
    // Each Scout names no asker, as zenoh's autoconnect's do.
    let ask = ScoutAsk::under(
        (scouting.group, scouting.port),
        scouting.what(),
        None,
        u64::MAX,
        policy,
    );
    let sockets = AutoconnectSockets {
        interface: scouting.interface.clone(),
        ttl: scouting.ttl,
        loopback: policy.multicast_loopback(),
    };
    let own = SessionDrive::zid(&**engine);
    let admit = move |hello: &ScoutedHello| {
        hello
            .whatami
            .is_some_and(|whatami| scouting.admits(&own, hello.zid.as_slice(), whatami))
    };
    Connecting::start::<S, K, L, C, Abi>(clock, ask, sockets, admit, open_wait, engine.clone())
        .map(Some)
}
