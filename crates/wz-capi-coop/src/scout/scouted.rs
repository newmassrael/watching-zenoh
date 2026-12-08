// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session opened from its plan (`open-plan`) finds over the host's sockets for its life,
//! as zenoh's runtime starts it beside the session's open (`zenoh/src/net/runtime/orchestrator.rs`
//! @ `self.start_scout(listen, autoconnect, addr, ifaces).await?;`): the faces to the nodes its
//! scouting finds where it autoconnects ([`super::autoconnect`]), a client's face to the node it
//! looks up ([`super::lookup`]), and the start window its open is held for. Its answer to a Scout is the session's own read's (`scout-answer`), which the open
//! binds. Every ABI over this engine that opens from a plan starts it the same way, so it is the
//! engine's and not one copy an ABI.

use core::time::Duration;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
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

use super::autoconnect::{connect, AutoconnectSockets, Connecting, EngineDials};
use super::lookup::{self, NoneFound};
use super::{survey_until, AskSockets, DATAGRAM_BYTES, STOP_LOOK_MS};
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
    /// The lookup of the node a client opens to, where it states none to dial.
    lookup: Option<Lookup>,
}

/// A client's lookup of its node: the scouting it looks with, and whether it looks again once it
/// has lost the node it found (the `lookup-after-loss` policy).
struct Lookup {
    scouting: ScoutingPlan,
    again: bool,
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
            lookup: lookup::lookup_of(plan).map(|scouting| Lookup {
                scouting: scouting.clone(),
                again: plan.session_policy.lookup_after_loss(),
            }),
        }
    }
}

/// The thread a session connects on, holding the session's engine until it is dropped or the
/// session is closed: what an ABI keeps beside the session's drive, dropped before it.
pub struct Scouted {
    _connecting: Option<Connecting>,
    _looking: Option<Looking>,
}

/// Why what a session finds did not start, which fails its open.
#[derive(Debug)]
pub enum NotStarted {
    /// The system refused the thread it runs on, as zenoh's open fails on a scouting socket it
    /// cannot bind.
    Thread(std::io::Error),
    /// A client's lookup opened to no node within `scouting/timeout`.
    NoneFound(NoneFound),
}

impl core::fmt::Display for NotStarted {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Thread(error) => error.fmt(f),
            Self::NoneFound(none) => none.fmt(f),
        }
    }
}

/// Start what `plan` states for the session `engine` holds, under `policy`, its Scouts asked on
/// the host's sockets `S` and timed by `clock`, and hold the open for its window: a client's
/// lookup ends before this returns, with a face to the node it found.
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
    // A client looks its node up and autoconnects to none, so the clock goes to one of the two.
    let (connecting, looking) = match (plan.lookup, plan.scouting) {
        (Some(lookup), _) => (
            None,
            look_up::<S, K, L, C, Abi>(clock, lookup, policy, plan.open_wait, engine)?,
        ),
        (None, Some(scouting)) => (
            connecting::<S, K, L, C, Abi>(
                clock,
                scouting,
                plan.role,
                policy,
                plan.open_wait,
                engine,
            )
            .map_err(NotStarted::Thread)?,
            None,
        ),
        (None, None) => (None, None),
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
        _looking: looking,
    })
}

/// A client's lookup for the session `engine` holds: the first node that answers within
/// `scouting/timeout` and that a face comes up to, each of its locators dialled for its zid and
/// given `open_wait`, as zenoh's `connect_first` connects (`if self.connect(&hello.zid, &hello.locators).await {`);
/// none fails the open. Where the lookup looks again after a loss, the thread that does is
/// returned.
fn look_up<S, K, L, C, Abi>(
    clock: K,
    lookup: Lookup,
    policy: &SessionPolicy,
    open_wait: Duration,
    engine: &EngineHold<CoopEngine<L, C, Abi>>,
) -> Result<Option<Looking>, NotStarted>
where
    S: MulticastSocket + ReadableAmong + 'static,
    K: ClockSource + Send + 'static,
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
    EngineHold<CoopEngine<L, C, Abi>>: Send,
{
    let budget_ms = lookup::budget_ms(&lookup.scouting);
    let deadline_us = clock
        .now_us()
        .saturating_add(budget_ms.saturating_mul(1_000));
    {
        let dials = EngineDials {
            engine: &**engine,
            clock: &clock,
        };
        // A dial under way is given up with the lookup's time, as upstream's lookup ends at
        // its timeout whatever it is doing.
        let over = || clock.now_us() >= deadline_us || SessionDrive::is_closed(&**engine);
        lookup::first::<S, K, ()>(
            &clock,
            lookup::ask_of(&lookup.scouting, policy, budget_ms),
            lookup::sockets_of(&lookup.scouting, policy),
            |hello, _| connect(&dials, hello, open_wait, &over).then_some(()),
        )
        .map_err(NotStarted::NoneFound)?;
    }
    if !lookup.again {
        return Ok(None);
    }
    let sockets = AutoconnectSockets {
        interface: lookup.scouting.interface.clone(),
        ttl: lookup.scouting.ttl,
        loopback: policy.multicast_loopback(),
    };
    let ask = lookup::ask_of(&lookup.scouting, policy, u64::MAX);
    Looking::start::<S, K, L, C, Abi>(clock, ask, sockets, open_wait, engine.clone())
        .map(Some)
        .map_err(NotStarted::Thread)
}

/// A client's lookup again, on a thread of its own for the session's life: once the session holds
/// no face that is up, it scouts as its open did, with no budget, until a face comes up to a node
/// that answers, and waits for the next loss. Neither zenoh nor zenoh-pico looks again: under the
/// `lookup-after-loss` policy alone.
struct Looking {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Looking {
    /// Look again for the session `engine` holds as `ask` says, its Scouts leaving by
    /// `sockets`, each face given `open_wait`, until this value is dropped or the session
    /// closes. An error is the system's refusal of a thread.
    fn start<S, K, L, C, Abi>(
        clock: K,
        ask: ScoutAsk,
        sockets: AutoconnectSockets,
        open_wait: Duration,
        engine: EngineHold<CoopEngine<L, C, Abi>>,
    ) -> std::io::Result<Self>
    where
        S: MulticastSocket + ReadableAmong + 'static,
        K: ClockSource + Send + 'static,
        L: CoopLinks + 'static,
        C: ClockSource + Clone + 'static,
        Abi: EngineCallbacks,
        EngineHold<CoopEngine<L, C, Abi>>: Send,
    {
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let caller = wz_platform::caller_span::CallerSpan::current();
        let thread = std::thread::Builder::new()
            .name(String::from("wz-scout-lookup"))
            .spawn(move || {
                caller.in_scope(|| {
                    let mut buffer = vec![0u8; DATAGRAM_BYTES];
                    let stop_now =
                        || stopped.load(Ordering::Acquire) || SessionDrive::is_closed(&*engine);
                    loop {
                        while engine.faces_up() > 0 && !stop_now() {
                            std::thread::sleep(Duration::from_millis(u64::from(STOP_LOOK_MS)));
                        }
                        if stop_now() {
                            return;
                        }
                        let dials = EngineDials {
                            engine: &*engine,
                            clock: &clock,
                        };
                        survey_until::<S, K>(
                            &clock,
                            ask,
                            AskSockets {
                                interface: sockets.interface.as_deref(),
                                ttl: sockets.ttl,
                                loopback: sockets.loopback,
                            },
                            &mut buffer,
                            |hello| {
                                lookup::opened_to(hello, &mut |hello, _| {
                                    connect(&dials, hello, open_wait, &stop_now).then_some(())
                                })
                                .is_none()
                            },
                            &stop_now,
                        );
                    }
                })
            })?;
        Ok(Self {
            stop,
            thread: Some(thread),
        })
    }
}

impl Drop for Looking {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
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
