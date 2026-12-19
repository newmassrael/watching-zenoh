// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A4b (session-reconnect) — the re-dial + re-handshake supervisor.
//!
//! zenoh-pico `Z_FEATURE_AUTO_RECONNECT` parity, runtime side. pico's shape
//! (`src/net/session.c` `_z_client_reopen_task_fn` + the
//! `_zp_unicast_failed_result` trigger in `src/transport/unicast/lease.c`):
//! when the transport dies under an established client session, the session
//! struct survives, a reopen task re-runs `_z_open` against the retained
//! config — retrying every 1s on transient failures, giving up on permanent
//! ones — and on success replays the declaration cache before resuming the
//! suspended transport tasks.
//!
//! The wz mirror maps each half onto the existing seams:
//!
//! - the surviving `_z_session_t` = the [`SessionLinkActions`] bundle (and
//!   every `Session` / handle clone over it), whose link lies in a row it owns,
//!   so the supervisor places the re-dialed link there ([`place_next_link`] =
//!   pico replacing `_z_session_t._tp` under the transport mutex);
//! - the reopen task = [`ReconnectingSession::drive`]'s reconnect loop:
//!   `reset_for_reopen` (pico's fresh `_z_transport_t`) → re-dial the
//!   retained [`ReconnectLocator`] → placement → the same `initiator_open`
//!   bring-up the first open used (fresh engine over the same actions) →
//!   [`SessionLinkActions::replay_declarations`] (pico's declaration-cache
//!   walk) → resume the steady-state loop;
//! - the suspended-sibling-tasks resume = re-entering
//!   [`drive_session_until_terminal`] with the fresh engine + inbound (wz
//!   runs one drive loop where pico runs read/lease/keepalive tasks).
//!
//! Local close is the caller's signal, not an inference: pico's reopen task
//! exits when `z_close` emptied the session config; the wz supervisor checks
//! the caller's `stop` flag at each loop boundary (set it, then close the
//! session — e.g. `send_close_with_reason` — so the drive loop terminates
//! and observes the flag).

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use wz_runtime_core::TimeSource;
use wz_session_core::driver_loop::IterationEvent;
use wz_session_core::reconnect::ReplayDeclarationsError;
// R311pw — the retained re-dial target is a [`ReconnectLocator`] (the
// reconnectable subset: numeric `Ip` | DNS `Named`, both IP-family
// connection-oriented). pico's `Z_FEATURE_AUTO_RECONNECT` is a client
// TCP/UDP/TLS/WS re-open path (R311oe — TLS/WS ride TCP, so they are `Ip` /
// `Named` arms too); serial is a point-to-point tty with no reopen-task model
// and is excluded at the `ReconnectLocator` narrowing boundary, not here. The
// retained locator widens back to `AnyLocator` (`.into()`) at each
// `dial_locator` call site — a `Named` arm re-resolves the host on EVERY
// attempt (DNS failover), where the prior IP-only `ParsedLocator` could not
// reconnect a hostname `--connect` at all (the R311ps dial/reconnect
// asymmetry this closes).
// R311pw — re-export the reconnectable-locator type (and its narrowing
// rejection) so a caller gets `open_session_with_reconnect` and its parameter
// type from one path; the supervisor module is where the reconnect API lives.
pub use wz_session_core::reconnect::{NotReconnectable, ReconnectLocator};
use wz_session_core::session_init_params::SessionInitParams;
use wz_session_core::session_timeouts::SessionTimeouts;

use crate::retry_period::{RetryPeriod, RetryPolicy};
use crate::runtime_impl::TokioTime;
use crate::session::TokioSession;
use crate::session_glue::{
    drive_session_until_terminal, new_session_actions, place_next_link, BoxedLinkDriver,
    DriverOutcome, SessionLinkActions,
};
use crate::session_open::{
    dial_locator, initiator_open, open_within_on, plan_endpoint, wire_dialed_link_with_rx,
    DialConfig, OpenError, OpenedSession,
};
use crate::writer_queue::WriterHandle;

/// Reconnect retry policy. The defaults are the pico literals:
/// `_z_client_reopen_task_fn` re-arms itself with
/// `_z_fut_fn_result_wake_up_after(1000)` on a transient failure and never
/// counts attempts (the session retries until closed or a permanent error).
#[derive(Debug, Clone, Copy)]
pub struct ReconnectPolicy {
    /// Delay before the FIRST retry after a link loss, milliseconds — zenoh's
    /// `period_init_ms`. Kept under its original name: with the default
    /// [`Self::period_increase_factor`] of `1.0` it is still the constant delay
    /// it always was, so no existing caller changes meaning.
    pub retry_delay_ms: u64,
    /// R311y526 — ceiling the growing delay is clamped to, milliseconds;
    /// `0` = no ceiling. zenoh's `period_max_ms`, including its `> 0` guard
    /// (`commons/zenoh-config/src/connection_retry.rs:100-103`).
    pub period_max_ms: u64,
    /// R311y526 — the multiplier applied AFTER each retry — zenoh's
    /// `period_increase_factor`. `1.0` (the default) reproduces the fixed delay
    /// exactly, which is pico's behaviour and therefore what this atom's parity
    /// target prescribes; a deploy that wants zenoh's exponential shape sets it
    /// above `1.0`. Superset, not mirror: the knob exists, the default does not
    /// change.
    pub period_increase_factor: f64,
    /// Attempt cap per link loss; `None` = unbounded (pico default).
    pub max_attempts: Option<u32>,
}

impl Default for ReconnectPolicy {
    fn default() -> Self {
        Self {
            retry_delay_ms: 1000,
            period_max_ms: 0,
            period_increase_factor: 1.0,
            max_attempts: None,
        }
    }
}

impl ReconnectPolicy {
    /// R311y786 — the per-loss growth state, as zenoh's
    /// `ConnectionRetryConf::period` (`connection_retry.rs:67-69`).
    ///
    /// The arithmetic itself moved to [`RetryPolicy`] so this crate carries ONE
    /// copy of it: until R311y786 the router peer auto-reconnect
    /// (`accept_loop`) had no growth at all while this side did, and a second
    /// transcription there would have been the shape that lets the two drift.
    /// What stays HERE is the DEFAULT — a constant delay, because this atom's
    /// parity target is pico, not zenoh.
    ///
    /// R2158 (open-debt item 230) made this `pub`. A supervisor's own cadence is
    /// a thing its host legitimately asks for — wz-ap-demo now ANNOUNCES the
    /// schedule a `--reconnect` run will re-dial on, and the alternative was for
    /// the host to rebuild a `RetryPolicy` out of these three fields itself,
    /// which is a second transcription of exactly the mapping this method
    /// exists to be the only copy of.
    pub fn period(&self) -> RetryPeriod {
        RetryPolicy {
            period_init_ms: self.retry_delay_ms,
            period_max_ms: self.period_max_ms,
            period_increase_factor: self.period_increase_factor,
        }
        .period()
    }
}

/// Why a reconnect could not restore the session.
#[derive(Debug)]
pub enum ReconnectError {
    /// The reopen attempt failed with a permanent [`OpenError`] (or the
    /// attempt cap elapsed on a transient one).
    Open(OpenError),
    /// The post-handshake declaration replay rejected — an invariant
    /// breach (see [`ReplayDeclarationsError`]); the supervisor does not
    /// retry it because identical inputs would reject identically.
    Replay(ReplayDeclarationsError),
}

/// R2376 (open-debt item 15, `session-reconnect`) — where ONE reopen attempt
/// gets its candidate locators.
///
/// pico does not re-dial a resolved address. `_z_client_reopen_task_fn`
/// re-enters `_z_open` against the RETAINED CONFIG
/// (`vendor/zenoh-pico/src/net/session.c`), so what survives a link loss is the
/// PLAN, not the address the plan last resolved to. That distinction is the
/// whole of this trait, and it is exactly where the two shipped implementations
/// part:
///
/// * [`ConfiguredEndpoint`] — the `--connect` case. pico's `len > 0` branch
///   opens `locators[0]` and does NOT fail over, so this yields exactly one
///   candidate and a reconnect keeps re-dialing it. Behaviour-preserving: it is
///   what the supervisor did unconditionally before this round.
/// * [`ScoutedGroup`](crate::reconnect_scout::ScoutedGroup) — the case with no
///   configured endpoint. pico's `else` branch RE-SCOUTS
///   (`_z_locators_by_scout`, which takes the FIRST Hello and copies ALL of its
///   locators) and then loops those until one opens.
///
/// Injected rather than an enum, and the reason is not taste: the scouting
/// implementation needs the `scouting-active` feature and a bound multicast
/// socket, so a cfg-gated variant would put the supervisor's own shape behind a
/// feature flag. A caller with a third plan (a config-driven source, a test
/// double) supplies its own without this file changing.
pub trait ReconnectTargets: Send + Sync {
    /// The candidates for ONE reopen attempt, most-preferred first.
    ///
    /// An EMPTY result is pico's `_Z_ERR_SCOUT_NO_RESULTS`: a real, RETRYABLE
    /// outcome (nobody answered this window), not a broken plan. The supervisor
    /// maps it to [`OpenError::NoTargets`], which its transient set admits, so
    /// the next attempt asks again after the backoff — which is what makes a
    /// scouted reconnect converge rather than give up on one silent window.
    fn candidates<'a>(&'a self)
        -> Pin<Box<dyn Future<Output = Vec<ReconnectLocator>> + Send + 'a>>;

    /// How this source names itself in the supervisor's log line. The operator
    /// question it answers is "what is my client actually trying to reach",
    /// which a bare address cannot answer once the address is re-derived.
    fn describe(&self) -> String;
}

/// The `--connect` plan: ONE configured endpoint, re-dialed every attempt.
///
/// The singleton is pico parity, not an oversight: `_z_open`'s config branch
/// opens `locators[0]` and returns its error rather than trying the rest, so a
/// configured client that cannot reach its endpoint retries THAT endpoint. The
/// failover lives on the scout branch alone — see [`ReconnectTargets`].
pub struct ConfiguredEndpoint {
    locator: ReconnectLocator,
}

impl ConfiguredEndpoint {
    /// Retain `locator` as the sole reopen candidate.
    pub fn new(locator: ReconnectLocator) -> Self {
        Self { locator }
    }
}

impl ReconnectTargets for ConfiguredEndpoint {
    fn candidates<'a>(
        &'a self,
    ) -> Pin<Box<dyn Future<Output = Vec<ReconnectLocator>> + Send + 'a>> {
        // A `Named` arm still re-resolves DNS inside `dial_locator` on every
        // attempt (R311pw), so "one candidate" is not "one address".
        Box::pin(async move { vec![self.locator.clone()] })
    }

    fn describe(&self) -> String {
        format!("configured endpoint {:?}", self.locator)
    }
}

/// How [`ReconnectingSession::drive`] ended.
#[derive(Debug)]
pub enum ReconnectDriveOutcome {
    /// The caller's `stop` flag was observed at a loop boundary after the
    /// current connection terminated — the local-close path (pico: reopen
    /// task exits on emptied session config).
    Stopped,
    /// Reconnection was abandoned: a permanent open error, an exhausted
    /// attempt cap, or a replay invariant breach. `attempts` counts the
    /// reopen tries for the final link loss. F6 — the supervisor
    /// survives (`drive` borrows): data sends over the surviving bundle
    /// reject typed (`TransportUnavailable`, the F2 gate) rather than
    /// silently vanish, and calling [`ReconnectingSession::drive`]
    /// again resumes the reopen loop at the caller's pace.
    GaveUp { attempts: u32, last: ReconnectError },
    /// The per-connection `max_iters` test guard elapsed inside the
    /// steady-state loop (production passes `None`).
    IterationLimit,
}

/// A unicast Initiator session whose link is supervised for reconnect: the
/// actions bundle sends by the link placed in its row, and [`Self::drive`]
/// re-dials, places the new link, re-handshakes and replays declarations
/// whenever the steady-state loop terminates without the caller's stop signal.
pub struct ReconnectingSession {
    actions: Arc<SessionLinkActions>,
    /// R2376 — the retained reopen PLAN, not a retained address. Defaults to
    /// [`ConfiguredEndpoint`] over the locator the session was opened with, so
    /// every pre-existing caller keeps its exact behaviour; a caller that has
    /// no configured endpoint (`--scout`) replaces it via
    /// [`ReconnectingSession::set_targets`].
    targets: Arc<dyn ReconnectTargets>,
    /// R311oe — the dial config RETAINED across reconnects (taken by value at
    /// open). A `tls/...` re-dial needs the same client config + server name
    /// the first dial used; cert-free transports hold a default here. Struct
    /// always carries it (only `DialConfig`'s tls field is cfg-gated), so the
    /// reconnect supervisor is signature-stable across the tls toggle.
    dial_config: DialConfig,
    /// The session's `transport/link/rx` block, RETAINED for the reason the
    /// dial config is: every link a reconnect wires reads as the first did.
    link_rx: wz_session_core::session_init_params::LinkRxConf,
    policy: ReconnectPolicy,
    open_max_iters: Option<usize>,
    tick_interval_ms: u64,
    opened: OpenedSession,
    reconnects: u32,
    /// R311y521 — the session whose liveliness registry must be flushed when
    /// the link dies, if the caller opted in via
    /// [`ReconnectingSession::set_liveliness_flush`].
    ///
    /// `Option`, and set by a builder rather than a constructor parameter, on
    /// purpose: `open_session_with_reconnect` and its string-taking sibling are
    /// pinned public entry points, and a session with no liveliness subscriber
    /// has nothing to flush. Widening beside them keeps every existing caller
    /// compiling unchanged.
    liveliness_session: Option<TokioSession>,
    /// How the declaration cache is replayed after a reopen: `None` is upstream's one call, and
    /// `Some` is the paced replay of the `declaration-sync-pacing` policy
    /// ([`ReplayPacing::of_snapshot`] sets it from the snapshots the session was opened with).
    replay_pacing: Option<ReplayPacing>,
}

/// The pace of a paced declaration replay (`declaration-sync-pacing`), shared with the
/// slot node and so defined in `wz-session-core`. The supervisor holds it as an `Option`, so a
/// test, or a caller that wants it on regardless of the session's snapshot, can state it
/// ([`ReconnectingSession::set_replay_pacing`]); the snapshot states it through
/// [`ReplayPacing::of_snapshot`].
pub use wz_session_core::replay_pacing::{RefusalStep, ReplayPacing};

/// What a declaration replay that did not complete leaves of the connection it ran on, paced or
/// not.
#[derive(Debug)]
enum ReplayEnd {
    /// The transport did not take a declaration: the link is going down. The connection is taken
    /// as lost, and the session opens again and replays from the start, as zenoh-pico's reopen
    /// task clears a transport it could not send a declaration over and runs again
    /// (`vendor/zenoh-pico/src/net/session.c` @ `_z_transport_clear(&s->_tp);`, then
    /// `return _z_fut_fn_result_continue();`).
    ConnectionLost,
    /// A builder rejected a declaration it accepted when it was made: an invariant breach, which
    /// identical inputs would repeat on every connection, so the supervisor gives up on it.
    Breach(ReplayDeclarationsError),
}

impl ReplayEnd {
    /// What `error`, the replay's failure, leaves of the connection.
    fn of(error: ReplayDeclarationsError) -> Self {
        if error.is_transport_refusal() {
            Self::ConnectionLost
        } else {
            Self::Breach(error)
        }
    }
}

/// R311py — the handles [`ReconnectingSession::into_teardown`] hands back: the
/// surviving [`SessionLinkActions`] bundle (the last sink clone — the writer
/// task's sender lives behind it) and the writer-task join handle of the last
/// established connection. A named struct rather than a bare tuple so a caller
/// that only needs one field (e.g. discards `actions` because it already holds
/// its own clone) reads self-documenting at the destructure.
pub struct ReconnectTeardown {
    pub actions: Arc<SessionLinkActions>,
    pub writer_handle: WriterHandle,
}

impl ReconnectingSession {
    /// R311y521 — opt in to the pico link-loss liveliness flush: when the
    /// supervised link dies, every remote token this observer learned is
    /// flushed and each matching subscriber gets a `Delete`.
    ///
    /// Opt-IN rather than automatic because the supervisor cannot reach the
    /// observer on its own — the observer is the caller's, built alongside the
    /// `Session` over the same actions bundle. A caller that skips this keeps
    /// the pre-R311y521 behaviour, which is why the production path
    /// (`wz-ap-demo`) calls it.
    /// A SETTER, not a consuming builder, because the session is typically
    /// built AFTER the supervisor: the link is opened first and the `Session`
    /// is constructed over the resulting actions bundle (that is the order
    /// `wz-ap-demo` has). A `mut self` builder would force the caller to unbox
    /// and rebuild.
    ///
    /// Takes the SESSION, not the observer, and R311y522 is why: flushing the
    /// registry only STAGES the Deletes on the session's deferred-fire queue
    /// (R311lg), and delivering them needs
    /// [`TokioSession::drain_deferred_fires`], which lives on the session. The
    /// observer alone cannot deliver anything.
    pub fn set_liveliness_flush(&mut self, session: TokioSession) {
        self.liveliness_session = Some(session);
    }

    /// State how the declaration cache is replayed after a reopen, overriding the session's
    /// snapshot ([`ReplayPacing::of_snapshot`]): `None` is upstream's one call, `Some` the paced
    /// replay. A setter for the reason [`Self::set_liveliness_flush`] is one, and for a test that
    /// must name the value it is about.
    pub fn set_replay_pacing(&mut self, pacing: Option<ReplayPacing>) {
        self.replay_pacing = pacing;
    }

    /// How the declaration cache is replayed after a reopen: see [`Self::set_replay_pacing`].
    pub fn replay_pacing(&self) -> Option<ReplayPacing> {
        self.replay_pacing
    }

    /// [`drive_session_until_terminal`] over the current connection, with the turns of a paced
    /// replay sent between its work, until the connection ends. The turns and the drive run in
    /// this one task, so the drive is never starved by a wait and the replay is not run from a
    /// task nobody can return its error from: a turn that fails ends the drive with that error.
    ///
    /// A turn the transport refused (`ReplayDeclarationsError::is_transport_refusal`, the link
    /// going down) is answered as the pace says ([`ReplayPacing::after_refusal`]): tried again
    /// from the declaration it refused after the pace's retry wait, or, when the pace gives it up,
    /// returned as the error. [`Self::drive`] takes that error as the end of the connection and
    /// opens again, the replay beginning from the start for a peer that holds nothing
    /// ([`ReplayEnd`]). A turn a builder rejected is returned at once, and `drive` gives up on it.
    async fn drive_with_paced_replay<F>(
        &mut self,
        pacing: ReplayPacing,
        timeouts: &SessionTimeouts,
        max_iters_per_connection: Option<usize>,
        on_event: &mut F,
    ) -> Result<DriverOutcome, ReplayDeclarationsError>
    where
        F: FnMut(IterationEvent<'_, '_>),
    {
        let clock = self.opened.clock;
        let actions = self.actions.clone();
        let driven = drive_session_until_terminal(
            &mut self.opened.inbound,
            &self.actions,
            &mut self.opened.engine,
            max_iters_per_connection,
            &clock,
            timeouts,
            on_event,
        );
        tokio::pin!(driven);
        let paced = async {
            // When the replay last sent a declaration, for the no-progress bound of its retries.
            let mut last_progress_ms = clock.now_monotonic_ms();
            loop {
                let turn = match actions.replay_turn(pacing.burst()) {
                    Ok(turn) => turn,
                    // A turn the transport did not take now is tried again from the declaration
                    // it refused, after the retry wait, while the pace says to.
                    Err(refused) if refused.is_transport_refusal() => {
                        match pacing.after_refusal(last_progress_ms, clock.now_monotonic_ms()) {
                            RefusalStep::RetryIn(wait_ms) => {
                                clock.sleep(wait_ms).await;
                                continue;
                            }
                            RefusalStep::EndsLink => return Err(refused),
                        }
                    }
                    Err(rejected) => return Err(rejected),
                };
                if turn.emitted > 0 {
                    last_progress_ms = clock.now_monotonic_ms();
                }
                if turn.finished {
                    return Ok::<(), ReplayDeclarationsError>(());
                }
                clock.sleep(pacing.interval_ms()).await;
            }
        };
        tokio::pin!(paced);
        tokio::select! {
            outcome = &mut driven => return Ok(outcome),
            sent = &mut paced => sent?,
        }
        // Every turn is sent; what is left is the connection itself.
        Ok(driven.await)
    }

    /// The shared actions bundle — the surviving half across reconnects.
    /// Callers build their `Session` / handles over this exactly as with a
    /// plain [`crate::session_open::connect_and_open_session`] result.
    pub fn actions(&self) -> &Arc<SessionLinkActions> {
        &self.actions
    }

    /// Number of successful reconnects performed by [`Self::drive`] so far
    /// (0 until the first link loss is survived).
    pub fn reconnects(&self) -> u32 {
        self.reconnects
    }

    /// R311pw — consume the supervisor into the graceful-teardown handles a
    /// caller needs after [`Self::drive`] returns: the surviving
    /// [`SessionLinkActions`] bundle and the writer-task join handle of the
    /// LAST ESTABLISHED connection. The caller feeds these into its existing
    /// teardown sequence (drop liveliness tokens → enqueue `Close` → drop the
    /// last actions clone → drain the writer), identical to the one-shot
    /// [`connect_and_open_session`] path — the supervisor adds no teardown
    /// shape of its own, it just unwraps what it encapsulated. (R311py — returns
    /// a named [`ReconnectTeardown`] rather than a bare tuple so the call site
    /// reads self-documenting.)
    ///
    /// Dropping the supervisor here releases the dead connection's engine +
    /// inbound half; the returned `actions` still holds the last link placed (the writer task's
    /// `mpsc` sender lives behind it), so the caller's `drop(actions)` remains
    /// "the last sender by construction" and the writer drains to exit exactly
    /// as the non-supervised path's teardown does.
    ///
    /// CONTRACT on a [`GaveUp`](ReconnectDriveOutcome::GaveUp) outcome (R311py,
    /// review finding): `writer_handle` is the writer of the last connection
    /// that reached Established — NOT the half-open link a failed reopen left
    /// placed in the session's row. That is correct, not a mismatch: a reopen that
    /// dialed but failed the handshake never reached Established, so it carries
    /// no session and has no graceful `Close` to drain — its orphaned writer
    /// task exits when the final `actions` drop releases the swapped-in sink.
    /// The teardown's writer-drain on a `GaveUp` is therefore a degenerate
    /// (immediately-returning) drain over the prior, already-closed link, which
    /// is the correct behaviour for an abandoned session with no live peer.
    ///
    /// [`connect_and_open_session`]: crate::session_open::connect_and_open_session
    pub fn into_teardown(self) -> ReconnectTeardown {
        // Destructure so the engine + inbound half drop here; keep
        // the surviving actions bundle + the last-established writer-task handle.
        let ReconnectingSession {
            actions, opened, ..
        } = self;
        // R2455 — through `into_parts` because an `OpenedSession` no longer
        // yields one field at a time (its `Drop` impl is what makes the whole
        // session the closure-capture unit). The engine + inbound half still
        // drop HERE, at the end of this statement, exactly as the field move
        // dropped them.
        ReconnectTeardown {
            actions,
            writer_handle: opened.into_parts().writer_handle,
        }
    }

    /// R2376 — replace the reopen PLAN.
    ///
    /// A SETTER for the same reason [`set_liveliness_flush`](Self::set_liveliness_flush)
    /// is one: `open_session_with_reconnect` and its string-taking sibling are
    /// pinned public entry points that take the locator of the FIRST open, and
    /// the plan for later opens is a different question. `--scout` is exactly
    /// the caller that answers it differently — it resolved one address to open
    /// with, and must RE-SCOUT rather than re-dial that address once the link
    /// dies (pico `_z_open`'s else branch).
    pub fn set_targets(&mut self, targets: Arc<dyn ReconnectTargets>) {
        self.targets = targets;
    }

    /// One reopen attempt: ask the retained PLAN for candidates, dial them in
    /// order until one comes up, place the fresh outbound in the session's
    /// row ([`place_next_link`]; dropping the dead link closes the old writer
    /// channel, so the orphaned writer task exits on its own — there is no tail
    /// worth draining to a dead link), build a fresh engine over the SAME actions
    /// bundle, and re-run the shared open handshake loop. The wz body of pico's
    /// `_z_open` re-run inside `_z_client_reopen_task_fn`.
    ///
    /// The CANDIDATE LOOP is pico's, and so is its asymmetry: the config branch
    /// yields one candidate and therefore cannot fail over, while the scout
    /// branch yields the responding Hello's whole locator list and loops it
    /// "until we successfully open one" (`net/session.c`). Both shapes fall out
    /// of one loop here because the difference lives in the plan, not the
    /// supervisor.
    ///
    /// The LAST candidate's error is what surfaces. That is the informative
    /// one for the singleton plan (it is the only one), and for the scouted
    /// plan every candidate came from the same Hello, so a caller reading
    /// "connection refused" learns that the peer that answered is not
    /// accepting — which is the actionable fact.
    async fn open_attempt(&self, clock: TokioTime) -> Result<OpenedSession, OpenError> {
        let candidates = self.targets.candidates().await;
        // pico's `_Z_ERR_SCOUT_NO_RESULTS`: nobody answered this window. A
        // TRANSIENT condition, so the caller's backoff applies and the next
        // attempt asks the plan again.
        let mut last = OpenError::NoTargets;
        for locator in candidates {
            // R311oe — re-dial with the RETAINED DialConfig, not a fresh
            // default: a TLS session's reconnect needs the same client config +
            // server name the first dial used, so the supervisor stored it at
            // open (pico retains the session config in its reopen task).
            // Cert-free transports (tcp/udp) hold a default config here, so
            // this stays behaviour-preserving for them. One candidate's dial and handshake
            // are one open, bounded by `transport/unicast/open_timeout` as upstream's
            // `open_transport_unicast` is.
            let attempt = open_within_on(&clock, self.dial_config.open_timeout, async {
                let dialed = dial_locator(locator.into(), &self.dial_config)
                    .await
                    .map_err(OpenError::Dial)?;
                // The snapshot the session was opened with, so every link a reconnect wires
                // reads as the first did.
                let (inbound, outbound, writer_handle) = wire_dialed_link_with_rx(
                    dialed,
                    self.link_rx,
                    &self.actions.params.policy,
                    &self.actions.params.limits,
                );
                // A reconnected link is an IP one ([`ReconnectLocator`]), whose ends the readers of
                // a session's links always hold, so none is refused for its ends here.
                // A reconnect is a placement: the session sends by the new link and reads its
                // facts from here on, copied once, as the first link's were where the bundle was
                // made.
                place_link_when_free(&self.actions, outbound, clock).await;
                // R311ju — engine build + Initiator activation + open loop live
                // once in `initiator_open` (shared with the first open), so the
                // protocol-critical activation order cannot drift between the dial
                // path and the reopen path.
                initiator_open(
                    inbound,
                    self.actions.clone(),
                    writer_handle,
                    clock,
                    self.open_max_iters,
                    self.tick_interval_ms,
                    self.dial_config.handshake_timeouts(),
                )
                .await
            })
            .await;
            match attempt {
                Ok(opened) => return Ok(opened),
                // A candidate that DIALED but did not reach Established is
                // spent for this attempt exactly as a refused dial is: pico's
                // open loop breaks only on success, so the next locator in the
                // Hello gets its turn either way.
                Err(err) => last = err,
            }
        }
        Err(last)
    }

    /// Drive the session until the caller stops it or reconnection is
    /// abandoned. Runs [`drive_session_until_terminal`] over the current
    /// connection; on a terminal without `stop`, enters the reopen loop
    /// (pico `_z_client_reopen_task_fn`): per attempt —
    /// [`SessionLinkActions::reset_for_reopen`], re-dial + re-handshake
    /// (`Self::open_attempt`), then
    /// [`SessionLinkActions::replay_declarations`] — sleeping
    /// `policy.retry_delay_ms` between transient failures
    /// (`Self::open_error_is_transient`) and giving up on permanent
    /// ones.
    ///
    /// `stop` is checked at loop boundaries only: to close locally, set it
    /// and then terminate the connection (e.g.
    /// `SessionLinkActions::send_close_with_reason` + peer/link teardown)
    /// so the steady loop returns. Mirrors pico, where `z_close` empties
    /// the session config and the reopen task observes that at its next
    /// wake-up.
    ///
    /// F6 — borrows rather than consumes: after `drive` returns the
    /// caller still holds the supervisor, so the
    /// [`reconnects`](Self::reconnects) count and the
    /// [`actions`](Self::actions) bundle stay observable past
    /// termination, and a [`GaveUp`](ReconnectDriveOutcome::GaveUp)
    /// outcome can be RESUMED by calling `drive` again (the dead
    /// connection's engine is already terminal, so the next call drops
    /// straight into the reopen loop — caller-paced retry beyond the
    /// policy cap). While abandoned, every data send over the bundle
    /// rejects typed (`SendWireError::TransportUnavailable`, the F2
    /// gate) — handles built over the session are inert, not silently
    /// lossy.
    pub async fn drive<F>(
        &mut self,
        timeouts: &SessionTimeouts,
        stop: &AtomicBool,
        max_iters_per_connection: Option<usize>,
        mut on_event: F,
    ) -> ReconnectDriveOutcome
    where
        F: FnMut(IterationEvent<'_, '_>),
    {
        // Set when the replay over a connection just opened found its transport gone: that
        // connection is lost before it was driven, so the next pass goes straight to the reopen.
        let mut replay_lost_connection = false;
        loop {
            let clock = self.opened.clock;
            let outcome = if core::mem::take(&mut replay_lost_connection) {
                DriverOutcome::Terminated
            } else {
                match self.replay_pacing {
                    // A paced replay is owed: serve the session while its turns are sent, so the
                    // waits between turns do not stop the keepalives or the reading.
                    Some(pacing) if self.actions.paced_replay_running() => {
                        match self
                            .drive_with_paced_replay(
                                pacing,
                                timeouts,
                                max_iters_per_connection,
                                &mut on_event,
                            )
                            .await
                        {
                            Ok(outcome) => outcome,
                            Err(err) => match ReplayEnd::of(err) {
                                ReplayEnd::ConnectionLost => DriverOutcome::Terminated,
                                // The same breach as an unpaced replay's reject, found later:
                                // the builders accepted these arguments once and now refuse them.
                                ReplayEnd::Breach(err) => {
                                    return ReconnectDriveOutcome::GaveUp {
                                        attempts: 0,
                                        last: ReconnectError::Replay(err),
                                    };
                                }
                            },
                        }
                    }
                    _ => {
                        drive_session_until_terminal(
                            &mut self.opened.inbound,
                            &self.actions,
                            &mut self.opened.engine,
                            max_iters_per_connection,
                            &clock,
                            timeouts,
                            &mut on_event,
                        )
                        .await
                    }
                }
            };
            match outcome {
                DriverOutcome::IterationLimit => return ReconnectDriveOutcome::IterationLimit,
                // This drive builds no part of its loop on the heap and never answers
                // `Refused`; were it to, the session ended unrun and is reopened as one
                // whose link was lost.
                DriverOutcome::Terminated | DriverOutcome::Refused => {
                    // R311y525 — the flush runs BEFORE the stop check, and the
                    // ordering is the faithful one: pico fires
                    // `_z_liveliness_subscription_undeclare_all` from TRANSPORT
                    // FAILURE (`unicast/lease.c:74-78`), not from the decision
                    // to reopen. A link that died took its peer's tokens with
                    // it whether or not this supervisor is about to stop, so a
                    // caller that stops during a loss must still be told.
                    if let Some(session) = &self.liveliness_session {
                        // R311y799 — the DECLARATION plane goes with the link
                        // too, and until this round it did not. The observer
                        // survives a reconnect by design, so a peer's
                        // subscribers and queryables stayed in `declared`,
                        // held every matching verdict `true`, and were never
                        // overwritten because the peer re-declares with fresh
                        // ids after the re-handshake. pico purges both planes
                        // from one connection-dropped sweep
                        // (`net/filtering.c:217-220`). Flushed BEFORE the
                        // liveliness one so the single `drain_deferred_fires`
                        // below delivers both planes' staged fires.
                        // R2690 (§5.23) — the admin introspection cache is
                        // refreshed from the SAME guard that empties the tables.
                        // This is the second of the two sites that move them, and
                        // the one a dispatch-only refresh could not cover: on a
                        // dead link there may be no further iteration event ever,
                        // so without this a local admin GET would go on reporting
                        // a departed peer's subscriptions indefinitely.
                        // The session's lock is never poisoned, so there is no recovery arm
                        // to write: a holder that panicked left the registry as it was.
                        let declarations = session.observer().with(|o| {
                            let dropped = o.flush_declarations_on_link_loss();
                            #[cfg(all(
                                feature = "adminspace-introspection-handlers",
                                feature = "adminspace-core"
                            ))]
                            session.refresh_admin_declarations(o);
                            dropped
                        });
                        if declarations > 0 {
                            log::info!(
                                "wz reconnect: link lost; dropped {declarations} remote \
                                 declaration(s) and re-evaluated matching"
                            );
                        }
                        // R2694 (§5.23) — the TOKEN plane needs the same refresh
                        // the declaration plane got above, and it cannot borrow
                        // that one: this flush takes its OWN lock, AFTER the
                        // refresh there has already run, so a cache rebuilt by
                        // the earlier guard still holds the tokens this one is
                        // about to drop. Refreshing inside this guard is what
                        // stops a departed peer's tokens outliving it in the
                        // admin answer — the identical failure the comment above
                        // describes for its own plane.
                        // A panicking sink cannot poison the lock, so the whole registry is
                        // flushed rather than leaked, as every other shutdown path in this
                        // crate does.
                        let staged = session.observer().with(|o| {
                            let staged = o.flush_liveliness_on_link_loss();
                            #[cfg(all(
                                feature = "adminspace-introspection-handlers",
                                feature = "adminspace-core"
                            ))]
                            session.refresh_admin_declarations(o);
                            staged
                        });
                        // R311y522 — a flush only STAGES on the deferred-fire
                        // queue; the drive loop is what normally drains it,
                        // and it has just returned. Without this the Deletes
                        // reach the application late (only if some other
                        // periodic sweeper happens to exist) or never.
                        //
                        // R311y799 — the drain is now conditioned on EITHER
                        // plane, not on the liveliness count alone. The
                        // declaration flush stages matching-listener fires
                        // through the same queue, so keying the drain on
                        // `staged` would have swallowed every one of them on a
                        // session with no remote tokens — which is most
                        // sessions.
                        if staged > 0 || declarations > 0 {
                            session.drain_deferred_fires();
                        }
                        if staged > 0 {
                            log::info!(
                                "wz reconnect: link lost; delivered {staged} remote \
                                 liveliness token(s) as Delete"
                            );
                        }
                    }
                    if stop.load(Ordering::Acquire) {
                        return ReconnectDriveOutcome::Stopped;
                    }
                    // The dead connection (`self.opened`) is replaced on
                    // reopen success: its outbound sink is swapped out
                    // inside `open_attempt` (the orphaned writer task exits
                    // on channel close), and the stale inbound half +
                    // engine drop at the reassignment below.
                    let mut attempts: u32 = 0;
                    // Per-loss, not per-session: a later outage starts from the
                    // initial period again (zenoh builds its state the same way).
                    let mut backoff = self.policy.period();
                    self.opened = loop {
                        if stop.load(Ordering::Acquire) {
                            return ReconnectDriveOutcome::Stopped;
                        }
                        attempts += 1;
                        // R311y521 — the link is gone, so every remote
                        // liveliness token it announced is gone with it and no
                        // UndeclToken can ever arrive for one (the link that
                        // would carry it is what died). Tell the subscribers
                        // BEFORE the reset, mirroring pico's ordering: the
                        // flush rides transport failure
                        // (`_zp_unicast_failed_result`), ahead of any reopen.
                        self.actions.reset_for_reopen(self.actions.kernel_peer());
                        match self.open_attempt(clock).await {
                            Ok(reopened) => break reopened,
                            Err(err) if Self::open_error_is_transient(&err) => {
                                let capped =
                                    self.policy.max_attempts.is_some_and(|max| attempts >= max);
                                if capped {
                                    return ReconnectDriveOutcome::GaveUp {
                                        attempts,
                                        last: ReconnectError::Open(err),
                                    };
                                }
                                clock.sleep(backoff.next_ms()).await;
                            }
                            Err(err) => {
                                return ReconnectDriveOutcome::GaveUp {
                                    attempts,
                                    last: ReconnectError::Open(err),
                                };
                            }
                        }
                    };
                    // pico parity: the reopen task replays the declaration
                    // cache right after `_z_open` succeeds. A replay the
                    // transport refused loses the connection and opens again,
                    // as pico's reopen task does; a builder's reject is an
                    // invariant breach, not a retryable condition ([`ReplayEnd`]).
                    //
                    // Under the `declaration-sync-pacing` policy the replay only BEGINS here: its
                    // turns are sent from the steady-state loop below, between the session's own
                    // work, and a declaration made meanwhile is replayed in its turn.
                    match self.replay_pacing {
                        None => {
                            if let Err(err) = self.actions.replay_declarations() {
                                match ReplayEnd::of(err) {
                                    // Not a reconnect survived: the next pass opens again.
                                    ReplayEnd::ConnectionLost => {
                                        replay_lost_connection = true;
                                        continue;
                                    }
                                    ReplayEnd::Breach(err) => {
                                        return ReconnectDriveOutcome::GaveUp {
                                            attempts,
                                            last: ReconnectError::Replay(err),
                                        };
                                    }
                                }
                            }
                        }
                        Some(_) => self.actions.begin_paced_replay(),
                    }
                    self.reconnects += 1;
                }
            }
        }
    }

    /// pico's transient set (`_z_client_reopen_task_fn` retries on
    /// `_Z_ERR_TRANSPORT_OPEN_FAILED` / `_Z_ERR_SCOUT_NO_RESULTS` /
    /// `_Z_ERR_TRANSPORT_TX_FAILED` / `_Z_ERR_TRANSPORT_RX_FAILED`,
    /// gives up on anything else). wz mapping: a dial failure, a link
    /// lost mid-handshake, a handshake timeout, and a pre-Established
    /// terminal (peer closed during the handshake) are all conditions a
    /// later attempt can outlive; a bad locator cannot succeed and the
    /// iteration-limit test guard must surface, so both give up.
    fn open_error_is_transient(err: &OpenError) -> bool {
        matches!(
            err,
            OpenError::Dial(_)
                | OpenError::LinkLost(_)
                | OpenError::HandshakeTimeout
                // An open that ran out of `transport/unicast/open_timeout` is a later attempt's
                // to try again, as a timed-out handshake is.
                | OpenError::OpenTimeout(_)
                | OpenError::Terminal
                // R2376 — pico lists `_Z_ERR_SCOUT_NO_RESULTS` in exactly this
                // set (`_z_client_reopen_task_fn`'s retry arm). A window in
                // which nobody answered is the ordinary case for a client
                // whose peer is still restarting, so treating it as permanent
                // would abandon the session at the first quiet second.
                | OpenError::NoTargets
        )
    }
}

/// [`place_next_link`] asked again until no send holds the link it retires: a send holds it for
/// one write or one wait for room, and a send that resolves meanwhile answers that its writer went.
async fn place_link_when_free(
    actions: &Arc<SessionLinkActions>,
    next: Arc<dyn BoxedLinkDriver + Send + Sync>,
    clock: TokioTime,
) {
    let mut next = next;
    while let Err(back) = place_next_link(actions, next) {
        next = back;
        clock.sleep(1).await;
    }
}

/// Dial `locator` and bring up a unicast Initiator session whose link is
/// reconnect-supervised: a later [`ReconnectingSession::drive`] places the
/// re-dialed link in the bundle's row, without touching the bundle (or any
/// `Session` / handle clone over it).
///
/// `locator` is a [`ReconnectLocator`] — the reconnectable subset (numeric
/// `Ip` | DNS `Named`). A caller with an [`AnyLocator`] from the parse seam
/// narrows it via [`ReconnectLocator::try_from`] (a `serial/...` endpoint is
/// rejected there: no reopen-task model). R311pw — a `Named` host is
/// RE-RESOLVED on every re-dial, so a hostname `--connect` reconnects and
/// follows the host's current address; the prior `ParsedLocator` parameter
/// admitted only numeric endpoints (the R311ps dial/reconnect asymmetry).
///
/// [`AnyLocator`]: wz_session_core::locator::AnyLocator
///
/// `dial_config` is RETAINED for the supervisor's lifetime (taken by value,
/// unlike the one-shot opens that borrow it): every reconnect re-dials with
/// the SAME config, so a `tls/...` session keeps the client config + server
/// name it first used (pico retains the session config in its reopen task).
/// Cert-free transports (tcp/udp) pass [`DialConfig::default`] (R311oe).
///
/// The INITIAL open does not retry — pico parity: `z_open` is the user's
/// call and surfaces its own error; `Z_FEATURE_AUTO_RECONNECT` only guards
/// an established session's transport death (`_zp_unicast_failed_result`
/// fires from the live read/lease tasks, never from `z_open` itself).
pub async fn open_session_with_reconnect(
    locator: ReconnectLocator,
    params: SessionInitParams,
    dial_config: DialConfig,
    clock: TokioTime,
    policy: ReconnectPolicy,
    max_iters: Option<usize>,
    tick_interval_ms: u64,
) -> Result<ReconnectingSession, OpenError> {
    // R311oe — the dial config is RETAINED (moved into the supervisor below)
    // so every reconnect re-dials with it; borrow it for the initial dial.
    // R311pw — `locator` is the reconnectable subset (numeric `Ip` | DNS
    // `Named`); clone it for the initial dial (it widens to `AnyLocator` via
    // `.into()`) and move the original into the supervisor for the re-dials.
    // The dial and the handshake are one open, bounded by `transport/unicast/open_timeout`.
    let link_rx = params.link_rx;
    // The replay pace is the session's `declaration-sync-pacing` and its pace limits, from the
    // snapshots its creator handed it in `params`.
    let replay_pacing = ReplayPacing::of_snapshot(&params.policy, &params.limits);
    let opened = open_within_on(&clock, dial_config.open_timeout, async {
        let dialed = dial_locator(locator.clone().into(), &dial_config)
            .await
            .map_err(OpenError::Dial)?;
        let (inbound, outbound, writer_handle) =
            wire_dialed_link_with_rx(dialed, link_rx, &params.policy, &params.limits);
        let actions = new_session_actions(outbound, params, clock)?;
        // R311ju — first open routes through the same shared `initiator_open`
        // body every reopen attempt uses (engine build + activation + open loop).
        initiator_open(
            inbound,
            actions,
            writer_handle,
            clock,
            max_iters,
            tick_interval_ms,
            dial_config.handshake_timeouts(),
        )
        .await
    })
    .await?;
    Ok(ReconnectingSession {
        actions: opened.actions.clone(),
        // R2376 — the default plan is the endpoint this open was given, which
        // is what the supervisor re-dialed unconditionally before this round.
        // `--scout` overrides it with `set_targets`.
        targets: Arc::new(ConfiguredEndpoint::new(locator)),
        dial_config,
        link_rx,
        policy,
        open_max_iters: max_iters,
        tick_interval_ms,
        opened,
        reconnects: 0,
        liveliness_session: None,
        replay_pacing,
    })
}

/// R311py — open a reconnect-supervised session from a `--connect`-style
/// STRING. The reconnect-path sibling of [`dial_endpoint`] (string → dialed
/// link) and [`accept_endpoint`] (string → accepted link): the single library
/// home of "turn a `--connect` string into a [`ReconnectingSession`]". It
/// reuses the SHARED `plan_endpoint` classifier (scheme-less `tcp/`
/// convenience included) so the dial / accept / reconnect paths parse a connect
/// string by ONE set of rules, then narrows the parsed [`AnyLocator`] to the
/// reconnectable subset via [`ReconnectLocator::try_from`] — a `serial/...`
/// endpoint is rejected as [`OpenError::NotReconnectable`] (typed, not a string;
/// pico `Z_FEATURE_AUTO_RECONNECT` is IP-family only), a malformed string as
/// [`OpenError::BadLocator`].
///
/// A consumer (e.g. wz-ap-demo's `--reconnect` Initiator) calls THIS rather than
/// hand-assembling `plan_endpoint` + `try_from` + [`open_session_with_reconnect`]
/// — the orchestration is library-owned, symmetric with the dial/accept seams,
/// so `plan_endpoint` need not be public.
///
/// [`dial_endpoint`]: crate::session_open::dial_endpoint
/// [`accept_endpoint`]: crate::session_open::accept_endpoint
/// [`AnyLocator`]: wz_session_core::locator::AnyLocator
pub async fn reconnect_endpoint(
    connect: &str,
    params: SessionInitParams,
    dial_config: DialConfig,
    clock: TokioTime,
    policy: ReconnectPolicy,
    max_iters: Option<usize>,
    tick_interval_ms: u64,
) -> Result<ReconnectingSession, OpenError> {
    let locator =
        ReconnectLocator::try_from(plan_endpoint(connect).map_err(OpenError::BadLocator)?)
            .map_err(OpenError::NotReconnectable)?;
    open_session_with_reconnect(
        locator,
        params,
        dial_config,
        clock,
        policy,
        max_iters,
        tick_interval_ms,
    )
    .await
}

#[cfg(test)]
mod replay_end_tests {
    use super::*;
    use wz_session_core::send_declare_error::SendDeclareError;
    use wz_session_core::send_wire_error::SendWireError;

    /// A replay the transport refused, paced or not, loses the connection and the session opens
    /// again, as zenoh-pico's reopen task does; one a builder rejected is a breach the supervisor
    /// gives up on, as identical inputs would reject on every connection.
    #[test]
    fn a_replay_the_transport_refused_opens_again_and_a_rejected_one_gives_up() {
        assert!(matches!(
            ReplayEnd::of(ReplayDeclarationsError::Declare(
                SendDeclareError::TransportUnavailable
            )),
            ReplayEnd::ConnectionLost
        ));
        assert!(matches!(
            ReplayEnd::of(ReplayDeclarationsError::Interest(
                SendWireError::TransportUnavailable
            )),
            ReplayEnd::ConnectionLost
        ));
        assert!(matches!(
            ReplayEnd::of(ReplayDeclarationsError::Declare(
                SendDeclareError::MissingKeyexpr
            )),
            ReplayEnd::Breach(ReplayDeclarationsError::Declare(
                SendDeclareError::MissingKeyexpr
            ))
        ));
        assert!(matches!(
            ReplayEnd::of(ReplayDeclarationsError::FeatureDisabled),
            ReplayEnd::Breach(ReplayDeclarationsError::FeatureDisabled)
        ));
    }
}

#[cfg(test)]
mod backoff_tests {
    use super::*;

    /// The DEFAULT is pico's constant delay, and this pins it: an atom whose
    /// parity target is `Z_FEATURE_AUTO_RECONNECT` must not silently acquire
    /// zenoh's exponential shape just because the knobs now exist — and R311y786
    /// gave the ROUTER substrate exactly that shape by default, off the SAME
    /// schedule, which is the round this pin defends against.
    #[test]
    fn the_default_policy_is_a_constant_delay() {
        let mut b = ReconnectPolicy::default().period();
        let seen: Vec<u64> = (0..5).map(|_| b.next_ms()).collect();
        assert_eq!(seen, vec![1000, 1000, 1000, 1000, 1000]);
        assert!(
            !RetryPolicy {
                period_init_ms: ReconnectPolicy::default().retry_delay_ms,
                period_max_ms: ReconnectPolicy::default().period_max_ms,
                period_increase_factor: ReconnectPolicy::default().period_increase_factor,
            }
            .grows(),
            "the client default must not be a growing schedule"
        );
    }

    /// R311y786 — the DELEGATION, not the arithmetic (that is pinned in
    /// [`crate::retry_period`]): all THREE `ReconnectPolicy` fields must reach
    /// the shared schedule in the right slots. Deliberately distinct values —
    /// with `init == max` or a factor of `2.0` and a ceiling that is a power of
    /// two, a field swap still produces a plausible-looking sequence.
    #[test]
    fn the_policy_fields_reach_the_shared_schedule_unswapped() {
        let policy = ReconnectPolicy {
            retry_delay_ms: 70,
            period_max_ms: 500,
            period_increase_factor: 3.0,
            max_attempts: None,
        };
        let mut b = policy.period();
        assert_eq!(
            (0..4).map(|_| b.next_ms()).collect::<Vec<_>>(),
            // 70 -> 210 -> 630 clamped to 500 -> 500. A swap of init/max would
            // start at 500; a factor read from either period would not be 3x.
            vec![70, 210, 500, 500],
        );
    }
}
