// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session opened from its plan (`open-plan`) finds over the host's sockets for its life,
//! as zenoh's runtime starts it beside the session's open (`zenoh/src/net/runtime/orchestrator.rs`
//! @ `self.start_scout(listen, autoconnect, addr, ifaces).await?;`): the faces to the nodes its
//! scouting finds where it autoconnects ([`super::autoconnect`]), and the start window its open is
//! held for ([`crate::start_window`]). A client's lookup of its node is its dial walk's (`crate::look_up`), and its answer to
//! a Scout the session's own read's (`scout-answer`), both the open's. Every ABI over this engine
//! that opens from a plan starts it the same way, so it is the engine's and not one copy an ABI.

use core::time::Duration;

use wz_capi_port::{EngineCallbacks, ScoutAsk, SessionDrive};
use wz_open_plan::open_plan::OpenPlan;
use wz_open_plan::scouting_plan::ScoutingPlan;
use wz_runtime_coop::ClockSource;
use wz_runtime_posix::group::MulticastSocket;
use wz_runtime_posix::scouting::ReadableAmong;
use wz_session_core::policy::SessionPolicy;
use wz_session_core::scouting_host::ScoutedHello;
use wz_session_core::WhatAmI;

use super::autoconnect::{AutoconnectSockets, Connecting};
use crate::start_window::StartWindow;
use crate::{CoopLinks, EngineHold, Session};

/// What of its plan a session's scouting reads once the session is open.
pub struct ScoutedPlan {
    role: WhatAmI,
    scouting: Option<ScoutingPlan>,
    window: StartWindow,
    /// How long a face to a node found is given to come up (`transport/unicast/open_timeout`).
    open_wait: Duration,
}

impl ScoutedPlan {
    /// What `plan` has its session find, and the window of its open.
    pub fn of(plan: &OpenPlan) -> Self {
        Self {
            role: plan.role,
            scouting: plan.scouting.clone(),
            window: StartWindow::of(plan),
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
    engine: &EngineHold<Session<L, C, Abi>>,
) -> Result<Scouted, NotStarted>
where
    S: MulticastSocket + ReadableAmong + 'static,
    K: ClockSource + Send + 'static,
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
    EngineHold<Session<L, C, Abi>>: Send,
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
    plan.window.hold(engine);
    Ok(Scouted {
        _connecting: connecting,
    })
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
    engine: &EngineHold<Session<L, C, Abi>>,
) -> std::io::Result<Option<Connecting>>
where
    S: MulticastSocket + ReadableAmong + 'static,
    K: ClockSource + Send + 'static,
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
    EngineHold<Session<L, C, Abi>>: Send,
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
    let admit =
        move |hello: &ScoutedHello| scouting.admits(&own, hello.zid.as_slice(), hello.whatami);
    Connecting::start::<S, K, L, C, Abi>(clock, ask, sockets, admit, open_wait, engine.clone())
        .map(Some)
}
