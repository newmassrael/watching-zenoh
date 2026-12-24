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

impl StartWindow {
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
            .filter(|(_, endpoint)| crate::open_plan::dialled_behind(plan, endpoint))
            .map(|(row, _)| row)
            .collect();
        Self {
            window: plan.dial.start_window.filter(|_| waits),
            behind,
            declares: plan.dial.wait_declares,
            router_hold: (plan.role == WhatAmI::Router).then_some(plan.dial.router_hold),
        }
    }

    /// Hold the open of `engine`'s session for its window.
    ///
    /// A session its open leaves to a driver of the program's is read by nobody until the open
    /// returns, so the hold steps it itself, each step waiting on the links for at most what is
    /// left of the window: the dial behind the open and its handshake go on, as they do under a
    /// read task's reads beside a hold that only looks. What a step reads it leaves in the
    /// session, whose driver's first turn reads on from there before it waits.
    pub fn hold<L, C, Abi>(&self, engine: &Session<L, C, Abi>)
    where
        L: CoopLinks + 'static,
        C: ClockSource + Clone + 'static,
        Abi: EngineCallbacks,
    {
        let (wait, until_started) = match (self.router_hold, self.window) {
            (Some(hold), _) => (hold, false),
            (None, Some(window)) => (window, true),
            (None, None) => return,
        };
        // Measured on the session's own clock, the program's on a time base: a window whose time
        // the program has not moved past has not ended, whatever the wall clock reads. A window
        // past the clock's reach has no end but the start it waits for.
        let wait_ms = u64::try_from(wait.as_millis()).unwrap_or(u64::MAX);
        let from_ms = engine.now_ms();
        while !(until_started && self.started(engine)) {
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

    /// A peer's window of `window` for the first endpoint its session dials behind its open,
    /// which a test holds an open for without a plan.
    #[cfg(all(test, feature = "std", feature = "scout-autoconnect"))]
    pub(crate) fn first_endpoint_within(window: Duration) -> Self {
        Self {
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
            window: None,
            behind: Vec::new(),
            declares,
            router_hold: None,
        }
    }

    /// How long a peer's open waits for its start conditions, and whether the declarations of the
    /// peers it reaches are among them.
    #[cfg(all(test, feature = "gossip"))]
    pub(crate) fn waits(&self) -> (Option<Duration>, bool) {
        (self.window, self.declares)
    }

    /// A router's window of `hold`, which a test holds an open for without a plan; its one reader is
    /// among the tests of a session's scouting clock.
    #[cfg(all(test, feature = "std", feature = "scout-autoconnect"))]
    pub(crate) fn router_held_for(hold: Duration) -> Self {
        Self {
            window: None,
            behind: Vec::new(),
            declares: false,
            router_hold: Some(hold),
        }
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
