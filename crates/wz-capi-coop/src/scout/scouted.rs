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
use crate::start_window::{ConnectTimedOut, StartWindow};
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

/// Why the start of what a session finds, and the hold of its open, fail that open.
#[derive(Debug)]
pub enum NotStarted {
    /// The system refused the thread the session connects on, as zenoh's open fails on a scouting
    /// socket it cannot bind.
    Thread(std::io::Error),
    /// The connect phase did not end in its time.
    ConnectTimedOut,
}

impl core::fmt::Display for NotStarted {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Thread(refused) => refused.fmt(f),
            Self::ConnectTimedOut => f.write_str("the connect phase timed out"),
        }
    }
}

/// Start what `plan` states for the session `engine` holds, under `policy`, its Scouts asked on
/// the host's sockets `S` and timed by the session's own clock, and hold the open for its window:
/// the one start of a session's scouting, so it reads the time the session reads (the host's for
/// a session on no time base) and its copy of the clock lies in a thread that holds the session.
/// Answers the thread the session connects on, none where it autoconnects to nobody: the
/// session's, which an ABI keeps beside the session's drive and drops before it.
pub fn start_on_session_clock<S, L, C, Abi>(
    plan: ScoutedPlan,
    policy: &SessionPolicy,
    engine: &EngineHold<Session<L, C, Abi>>,
) -> Result<Option<Connecting>, NotStarted>
where
    S: MulticastSocket + ReadableAmong + 'static,
    L: CoopLinks + 'static,
    C: ClockSource + Clone + Send + 'static,
    Abi: EngineCallbacks,
    EngineHold<Session<L, C, Abi>>: Send,
{
    let connecting = match plan.scouting {
        Some(scouting) => connecting::<S, C, L, C, Abi>(
            engine.clock_copy(),
            scouting,
            plan.role,
            policy,
            plan.open_wait,
            engine,
        )
        .map_err(NotStarted::Thread)?,
        None => None,
    };
    match plan.window.hold(engine) {
        Ok(()) => Ok(connecting),
        Err(ConnectTimedOut) => Err(NotStarted::ConnectTimedOut),
    }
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
