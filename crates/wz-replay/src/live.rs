// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311y702 ([REDACTED-REQ]) — the LIVE sink: a real session, and real Pushes on it.
//!
//! # What R311y700 left and why it was left
//!
//! That round built the plan, the schedule, the mutations and the extraction,
//! and stopped at a `Sink` trait with only a recording implementation. The
//! reason it stopped there is good and still holds: a decision that can only be
//! observed by putting packets on a wire is a decision nobody tests, so the
//! decisions became values first. What it left behind is the half a requirement
//! that says "re-inject into a new session" is actually about — this one.
//!
//! # Why it DIALS rather than listens
//!
//! Every `wz-e2e-*` binary in this workspace is an ACCEPTOR: it binds and waits
//! for a peer. That is the right shape for a fixture whose peer is a test
//! harness, and the wrong one for a replay tool: an operator replaying captured
//! traffic points it AT a running deployment, and asking that deployment to
//! connect out to the replay tool inverts who has to be reconfigured. So this
//! dials, and the peer it dials is any zenoh peer that accepts the link.
//!
//! # Why the emission runs on a blocking thread
//!
//! [`crate::play`] is the single driver of a plan, and it is synchronous
//! because the delay belongs to the sink -- the contract [`crate::Sink`]
//! states. A synchronous wait on a runtime worker would stall the writer task
//! that has to put the previous sample on the wire, so `play` runs under
//! `spawn_blocking` while the session FSM is driven on the runtime. Duplicating
//! `play` as an async loop was the alternative and it is worse: the dry run and
//! the live run would then iterate the plan in two places, and the property
//! this crate sells is that `--dry-run` prints what a live run does.

use std::sync::Arc;

use wz::runtime_tokio::observer::ApplicationLayerObserver;
use wz::runtime_tokio::runtime_impl::TokioTime;
use wz::runtime_tokio::sample::SampleKind;
use wz::runtime_tokio::session::{PublishOptions, TokioSession};
use wz::runtime_tokio::session_glue::{
    drive_session_until_terminal, IterationEvent, SessionInitParams, SessionTimeouts, WhatAmI,
};
use wz::runtime_tokio::session_open::{
    connect_and_open_session, DialConfig, OpenedSessionParts, DEFAULT_OPEN_TICK_MS,
};
use wz::runtime_tokio::Reliability;
use wz_session_core::locator::parse_any_locator;
use wz_session_core::policy::SessionPolicy;

use crate::{play, Plan, Sink};

/// Inbound-poll bound for the drive loop, the same guard every acceptor in this
/// workspace runs with: a handshake regression fails fast instead of hanging.
const DRIVE_MAX_ITERS: usize = 10_000;

/// The zid this tool announces. Fixed rather than random for the reason every
/// mutation in this crate is seeded: a replay a reader cannot repeat is a
/// report nobody can act on, and the zid is what a capture of the replay
/// identifies the sender by.
const REPLAY_ZID: [u8; 4] = [0x77, 0x7A, 0x72, 0x70];

/// A sink that publishes onto an Established session.
///
/// Holds the session rather than the actions handle because `publish` is the
/// seam that builds a `NetworkMessage` and routes it -- reaching past it to the
/// action sender would be a second encoding of a Put.
struct LiveSink {
    session: TokioSession,
    /// Named in the error a failed emission returns, so a reader learns WHICH
    /// sample the peer refused rather than only that one was refused.
    emitted: usize,
}

impl Sink for LiveSink {
    fn emit(&mut self, delay_millis: u64, keyexpr: &str, payload: &[u8]) -> Result<(), String> {
        // The sink honours the delay, per the trait's contract. A blocking
        // sleep is correct HERE and only here: this runs under
        // `spawn_blocking`, off the runtime's workers, so the writer task
        // draining the previous sample is not held up by it.
        if delay_millis > 0 {
            std::thread::sleep(std::time::Duration::from_millis(delay_millis));
        }
        let mut opts = PublishOptions::default().with_reliability(Reliability::Reliable);
        opts.kind = SampleKind::Put;
        self.session.publish(keyexpr, payload, opts).map_err(|e| {
            format!(
                "emission {} to `{keyexpr}` was refused: {e:?}",
                self.emitted
            )
        })?;
        log::info!(
            "wz-replay: emitted {} `{keyexpr}` {} byte(s)",
            self.emitted,
            payload.len()
        );
        self.emitted += 1;
        Ok(())
    }
}

/// Why a live replay could not run.
#[derive(Debug)]
pub enum LiveError {
    /// The `--connect` value is not a locator this build can dial.
    Locator(String),
    /// The runtime could not be built.
    Runtime(String),
    /// The peer did not complete a session handshake.
    Open(String),
    /// A sample was refused. Carries the index, so the reader knows where the
    /// replay stopped rather than only how many got through.
    Emission(usize, String),
}

impl core::fmt::Display for LiveError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Locator(why) => write!(f, "--connect: {why}"),
            Self::Runtime(why) => write!(f, "could not build a runtime: {why}"),
            Self::Open(why) => write!(f, "the peer did not open a session: {why}"),
            Self::Emission(at, why) => {
                write!(f, "stopped at emission {at}: {why}")
            }
        }
    }
}

/// Dial `connect`, open a session, and play `plan` into it.
///
/// Returns how many emissions reached the wire. The count is what the caller
/// prints; a short one beside a longer plan is the signal that the peer refused
/// something, and [`LiveError::Emission`] says where.
pub fn run(connect: &str, plan: Plan) -> Result<usize, LiveError> {
    let locator = parse_any_locator(connect)
        .map_err(|e| LiveError::Locator(format!("`{connect}` is not a locator: {e:?}")))?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| LiveError::Runtime(e.to_string()))?;
    runtime.block_on(async move { play_into_session(locator, plan).await })
}

async fn play_into_session(
    locator: wz_session_core::locator::AnyLocator,
    plan: Plan,
) -> Result<usize, LiveError> {
    let clock = TokioTime::new();
    let cfg = DialConfig::default();
    // R2455 — dismantling an `OpenedSession` goes through `into_parts`.
    let OpenedSessionParts {
        mut engine,
        actions,
        inbound,
        writer_handle,
        clock: _,
    } = connect_and_open_session(
        locator,
        session_init_params(&resolve_policy()).map_err(|e| {
            LiveError::Open(format!("no OS entropy for the cookie signing key: {e}"))
        })?,
        &cfg,
        clock,
        None,
        DEFAULT_OPEN_TICK_MS,
    )
    .await
    .map_err(|e| LiveError::Open(format!("{e:?}")))?
    .into_parts();
    log::info!(
        "wz-replay: session Established; replaying {} emission(s)",
        plan.emissions.len()
    );

    let observer = Arc::new(wz::runtime_tokio::sync::PlainMutex::new(
        ApplicationLayerObserver::new(),
    ));
    let session = TokioSession::new(actions.clone(), observer, Arc::new(clock));

    // The emission runs OFF the runtime's workers; see this module's header.
    let sink_session = session.clone();
    // APPLICATION, and `spawn_blocking` rather than `spawn`: the emission is a
    // synchronous `play` over the plan, so it must not occupy a worker at all.
    // This is the one caller that spends a subsystem's `max_blocking_threads` —
    // that ceiling is per runtime, so naming the subsystem is what turns the
    // configured number into a dial. zenoh spends its own the same way
    // (`ZRuntime::Application.spawn_blocking`,
    // `io/zenoh-transport/src/common/shm/interop.rs`
    // @ `ZRuntime::Application.spawn_blocking(`).
    let emitting =
        wz::runtime_tokio::runtime_pool::WzRuntime::Application.spawn_blocking(move || {
            let mut sink = LiveSink {
                session: sink_session,
                emitted: 0,
            };
            play(&plan, &mut sink)
        });

    let mut driver = inbound;
    let actions_for_loop = actions.clone();
    let session_for_dispatch = session.clone();
    let timeouts = SessionTimeouts::from_build();
    // RACED against the drive loop rather than sequenced after it, because the
    // two are mutually necessary: the FSM has to keep running for the writer to
    // put a Push on the wire, and the loop only ends when the session does.
    // Whichever finishes first ends the steady state, which is the same shape
    // the e2e harness uses for SIGTERM.
    let played = tokio::select! {
        done = emitting => match done {
            Ok(Ok(n)) => Ok(n),
            Ok(Err((at, why))) => Err(LiveError::Emission(at, why)),
            Err(e) => Err(LiveError::Runtime(format!("the emission task failed: {e}"))),
        },
        outcome = drive_session_until_terminal(
            &mut driver,
            &actions_for_loop,
            &mut engine,
            Some(DRIVE_MAX_ITERS),
            &clock,
            &timeouts,
            |event: IterationEvent<'_, '_>| {
                session_for_dispatch.dispatch_iteration_event(event);
            },
        ) => Err(LiveError::Open(format!(
            "the session ended before the replay finished: {outcome:?}"
        ))),
    };

    // Teardown, in the order the e2e harness established: drop every action
    // sender clone so the writer observes its channel close, then await the
    // drain. A wall-clock tail window would cut a writer still making progress.
    drop(session);
    drop(actions_for_loop);
    drop(actions);
    writer_handle.drain().await;
    played
}

/// The handshake parameters this tool opens with.
///
/// The same shape every wz peer in this workspace announces. `WhatAmI::Peer`
/// rather than Client because a replay is a data source that a router treats as
/// an ordinary peer, which is what the captured publisher was.
/// R311y820 — FALLIBLE: the cookie signing key is drawn from OS entropy rather
/// than written as `vec![0xAB; 32]`, a literal this repository publishes.
///
/// `policy` is the snapshot the session's machines read and its queue is made
/// from ([`resolve_policy`]).
fn session_init_params(
    policy: &SessionPolicy,
) -> Result<SessionInitParams, wz::runtime_tokio::session_glue::EntropyUnavailable> {
    Ok(SessionInitParams {
        whatami: WhatAmI::Peer,
        zid: REPLAY_ZID.into(),
        seq_num_res: wz_session_core::policy::SnResolution::Bits32,
        req_id_res: 2,
        batch_size: 65535,
        lease_ms: 10_000,
        keep_alive: wz::runtime_tokio::session_glue::KeepAliveConf::default(),
        initial_sn: 0,
        cookie: Vec::new(),
        tx_queue: wz::runtime_tokio::session_glue::TxQueueConf::of_snapshot(
            policy,
            &wz_session_core::limits::SessionLimits::BUILD,
        ),
        link_rx: wz::runtime_tokio::session_glue::LinkRxConf::default(),
        policy: *policy,
        limits: wz_session_core::limits::SessionLimits::BUILD,
        cookie_signing_key: wz::runtime_tokio::session_glue::SigningKey::from_entropy(
            &mut wz::runtime_tokio::session_glue::OsEntropy,
        )?
        .into(),
        region: None,
        key_gate: wz_session_core::session_init_params::OutboundKeyGate::Canon,
    })
}

/// The snapshot of the replay's session. The tool opens that session from a
/// configuration of its own, so it is the session's creator, and this is where
/// it resolves the snapshot: zenoh's own values, the replay being a zenoh peer
/// on this runtime's zenoh API, until it reads a run-time document.
fn resolve_policy() -> SessionPolicy {
    SessionPolicy::of_original(wz_session_core::policy::Original::Zenoh)
}

#[cfg(test)]
mod tests {
    use super::*;
    use wz_session_core::policy::TxNoProgressDeadline;

    /// The replay's session reads the snapshot it is handed and not the build:
    /// each value of `tx-no-progress-deadline` the build's domain holds,
    /// selected and handed in, is the value the session's snapshot and its
    /// queue carry.
    #[test]
    fn the_replay_session_carries_the_snapshot_it_is_handed() {
        let mut built = 0;
        for on in [false, true] {
            let mut policy = SessionPolicy::defaults();
            if policy
                .select_tx_no_progress_deadline(TxNoProgressDeadline::from(on))
                .is_err()
            {
                // The build's domain leaves this value out: no creator can hand it.
                continue;
            }
            let params = session_init_params(&policy).expect("OS entropy");
            assert_eq!(params.policy, policy);
            assert_eq!(params.tx_queue.no_progress_us.is_some(), on, "{on}");
            built += 1;
        }
        assert!(built >= 1, "the build's domain holds at least its default");
    }
}
