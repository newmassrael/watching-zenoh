// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The window the open of a peer or a router made from its plan (`open-plan`) is held for, as
//! zenoh's runtime holds it (`zenoh/src/net/runtime/orchestrator.rs` @ `self.state.start_conditions.notified()`).
//! It is the role's and not its scouting's: a peer that only dials waits for what it dials behind its
//! open, and a router waits whatever it does.

use core::time::Duration;

use wz_capi_port::{EngineCallbacks, StepRefused};
use wz_open_plan::open_plan::OpenPlan;
use wz_runtime_coop::ClockSource;
use wz_session_core::WhatAmI;

use crate::{CoopLinks, Session};

/// How often an open in its start window looks whether what it waits for has been reached, where
/// another thread reads the session meanwhile.
const WINDOW_LOOK: Duration = Duration::from_millis(10);

/// What a session's open waits for once its read runs, read off its plan.
pub struct StartWindow {
    /// The rows of the endpoints the open tries once beside those it connects behind it, each of
    /// which it waits for whatever its window: that it was reached, refused or given up.
    once: Vec<usize>,
    /// The longest those tries take on the session's clock, one after another.
    tries: Duration,
    /// How long the whole connect phase has (`connect/timeout_ms`), where the plan bounds it.
    phase: Option<Duration>,
    /// How long a peer's open waits for its start conditions, where it waits.
    window: Option<Duration>,
    /// The rows of the endpoints the peer connects behind its open, each of which its start
    /// conditions wait for.
    behind: Vec<usize>,
    /// Whether a peer's open waits for the initial declarations of the peers it connected to too
    /// (`open/return_conditions/declares`).
    declares: bool,
    /// How long a router's open is held, whatever it found.
    router_hold: Option<Duration>,
}

/// An open whose connect phase did not end in the time its plan gives it (`connect/timeout_ms`),
/// which zenoh's open fails on whatever `connect/exit_on_failure` says
/// (`zenoh/src/net/runtime/orchestrator.rs` @ `Unable to connect to any of {:?}. Timeout!`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConnectTimedOut;

impl StartWindow {
    /// A peer that scouts or states endpoints to dial waits up to `scouting/delay` for its
    /// start conditions, unless `open/return_conditions/connect_scouted` is off, as zenoh's
    /// does (`zenoh/src/net/runtime/orchestrator.rs` @
    /// `&& tokio::time::timeout(delay, self.state.start_conditions.notified())`): a node
    /// reached, and each endpoint it connects in the background
    /// (`self.spawn_peer_connector(endpoint.clone()).await`) among those reached. A router's
    /// open is held `scouting/delay` in full, as zenoh's `start_router` ends
    /// (`tokio::time::sleep(delay).await;`).
    ///
    /// Before that, the open waits for the one try of each endpoint that is not dialled again, as
    /// zenoh's makes it itself (`if let Err(e) = self.peer_connector(endpoint).await {`). An open
    /// the engine waits in itself (`crate::open_plan::dials_behind`) has waited for them there.
    pub fn of(plan: &OpenPlan) -> Self {
        let waits =
            plan.role == WhatAmI::Peer && (plan.scouting.is_some() || !plan.connect.is_empty());
        let mut once = Vec::new();
        let mut behind = Vec::new();
        for (row, endpoint) in plan.connect.iter().enumerate() {
            if crate::open_plan::dialled_behind(plan, endpoint) {
                behind.push(row);
            } else {
                once.push(row);
            }
        }
        if !crate::open_plan::dials_behind(plan) {
            once.clear();
        }
        let dials = u32::try_from(once.len()).unwrap_or(u32::MAX);
        Self {
            tries: plan.dial.open_timeout.saturating_mul(dials),
            phase: plan.dial.policy.budget.deadline(),
            once,
            window: plan.dial.start_window.filter(|_| waits),
            behind,
            declares: plan.dial.wait_declares,
            router_hold: (plan.role == WhatAmI::Router).then_some(plan.dial.router_hold),
        }
    }

    /// Hold the open of `engine`'s session for its window. An open whose connect phase is over
    /// with an endpoint it tries once still under way is refused, and holds no window after.
    ///
    /// A session its open leaves to a driver of the program's is read by nobody until the open
    /// returns, so the hold steps it itself, each step waiting on the links for at most what is
    /// left of the window: the dial behind the open and its handshake go on, as they do under a
    /// read task's reads beside a hold that only looks. What a step reads it leaves in the
    /// session, whose driver's first turn reads on from there before it waits.
    pub fn hold<L, C, Abi>(&self, engine: &Session<L, C, Abi>) -> Result<(), ConnectTimedOut>
    where
        L: CoopLinks + 'static,
        C: ClockSource + Clone + 'static,
        Abi: EngineCallbacks,
    {
        let tried = || self.once.iter().all(|row| engine.endpoint_tried(*row));
        let phase = self.phase.filter(|phase| *phase < self.tries);
        turn_until(engine, phase.unwrap_or(self.tries), tried);
        if phase.is_some() && !tried() {
            return Err(ConnectTimedOut);
        }
        let (wait, until_started) = match (self.router_hold, self.window) {
            (Some(hold), _) => (hold, false),
            (None, Some(window)) => (window, true),
            (None, None) => return Ok(()),
        };
        turn_until(engine, wait, || until_started && self.started(engine));
        Ok(())
    }

    /// The hold of an open that tries the endpoints in the rows `once` beside others behind it,
    /// each bounded by `tries` in all, with no window after: what a test holds an open for without
    /// a plan.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn tried_once(once: Vec<usize>, tries: Duration) -> Self {
        Self {
            once,
            tries,
            phase: None,
            window: None,
            behind: Vec::new(),
            declares: false,
            router_hold: None,
        }
    }

    /// The rows the open tries once and waits for, and those it connects behind it.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn rows(&self) -> (&[usize], &[usize]) {
        (&self.once, &self.behind)
    }

    /// The longest the open waits for the endpoints it tries once.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn tries(&self) -> Duration {
        self.tries
    }

    /// A peer's window of `window` for the first endpoint its session dials behind its open,
    /// which a test holds an open for without a plan.
    #[cfg(all(test, feature = "std", feature = "scout-autoconnect"))]
    pub(crate) fn first_endpoint_within(window: Duration) -> Self {
        Self {
            once: Vec::new(),
            tries: Duration::ZERO,
            phase: None,
            window: Some(window),
            behind: Vec::from([0]),
            declares: false,
            router_hold: None,
        }
    }

    /// A peer's window of no endpoint behind its open, its start conditions the declarations of the
    /// peers it reached where `declares` says so, which a test asks them of without a plan.
    #[cfg(all(test, feature = "gossip", feature = "liveliness"))]
    pub(crate) fn of_a_peer(declares: bool) -> Self {
        Self {
            once: Vec::new(),
            tries: Duration::ZERO,
            phase: None,
            window: None,
            behind: Vec::new(),
            declares,
            router_hold: None,
        }
    }

    /// The same open, which connects the endpoints in `rows` behind it.
    #[cfg(all(test, feature = "gossip", feature = "liveliness"))]
    pub(crate) fn connecting(self, rows: &[usize]) -> Self {
        Self {
            behind: rows.to_vec(),
            ..self
        }
    }

    /// How long a peer's open waits for its start conditions, and whether the declarations of the
    /// peers it reaches are among them.
    #[cfg(all(test, feature = "gossip"))]
    pub(crate) fn waits(&self) -> (Option<Duration>, bool) {
        (self.window, self.declares)
    }

    /// Whether the start conditions of a peer's open are met: zenoh's are told only as a node's
    /// face comes up, a connector of an endpoint behind the open ending with it
    /// (`zenoh/src/net/runtime/orchestrator.rs` @
    /// `if peer_connectors.iter().all(|pc| pc.terminated) {`), so a node is reached and every
    /// endpoint `behind` is among those reached. A node its gossip named is a connector too until
    /// its face is up or given up (`zenoh/src/net/protocol/gossip.rs` @
    /// `runtime.start_conditions().add_peer_connector_zid(zid);`). Each node reached told the session
    /// what it waits for of it (`Session::connectors_told`), so a subscriber declared after the open
    /// is told nothing that stood before it.
    pub(crate) fn started<L, C, Abi>(&self, engine: &Session<L, C, Abi>) -> bool
    where
        L: CoopLinks + 'static,
        C: ClockSource + Clone + 'static,
        Abi: EngineCallbacks,
    {
        #[cfg(feature = "gossip")]
        if engine.dials_the_told() {
            return false;
        }
        engine.faces_up() > 0
            && self.behind.iter().all(|row| engine.endpoint_up(*row))
            && engine.connectors_told(self.declares)
    }
}

/// Turn `engine`'s session until `done`, for at most `wait`.
///
/// Measured on the session's own clock, the program's on a time base: a wait whose time the program
/// has not moved past has not ended, whatever the wall clock reads. One past the clock's reach has
/// no end but `done`.
fn turn_until<L, C, Abi>(engine: &Session<L, C, Abi>, wait: Duration, done: impl Fn() -> bool)
where
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
{
    let wait_ms = u64::try_from(wait.as_millis()).unwrap_or(u64::MAX);
    let from_ms = engine.now_ms();
    while !done() {
        let left_ms = wait_ms.saturating_sub(engine.now_ms().saturating_sub(from_ms));
        if left_ms == 0 {
            return;
        }
        match engine.step_once(u32::try_from(left_ms).unwrap_or(u32::MAX)) {
            Ok(()) => {}
            Err(StepRefused::Closed) => return,
            Err(_) => wz_host_sync::sleep(WINDOW_LOOK),
        }
    }
}
