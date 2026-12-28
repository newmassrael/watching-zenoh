// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The two STARTUP PHASES a node runs before it is up — bind, and dial — and
//! what a host does when one of them fails.
//!
//! ONE transcription of zenoh's `connect.{timeout_ms,exit_on_failure}` /
//! `listen.{timeout_ms,exit_on_failure}` (`commons/zenoh-config/src/lib.rs:453-472`,
//! defaults at `defaults.rs:35-58`), and the deliberate other half of
//! [`RetryPolicy`].
//!
//! `retry_period`'s module doc drew the line this module stands on: upstream's
//! `ConnectionRetryConf` carries FOUR fields and wz's `RetryPolicy` takes
//! three, because `exit_on_failure` "is a process-lifecycle decision belonging
//! to the host that owns the retry loop, not to the schedule". That sentence
//! named a home for the fourth field and there was none, so an operator could
//! write the key and nothing read it (open-debt item 229). This module is that
//! home, and it carries `timeout_ms` with it for the reason upstream reads them
//! together: the budget decides whether there is a give-up MOMENT at all, and
//! `exit_on_failure` decides what happens AT it. Either alone is unanswerable.
//!
//! # The shape upstream has, and why it is one shape for two phases
//!
//! `bind_listeners` and `connect_peers` are the same function with a different
//! verb (`net/runtime/orchestrator.rs:497-541` and `:318-400`): wrap the whole
//! phase in the phase's `timeout_ms`, and fork per endpoint on
//! `(does this retry, does a failure end startup)`. That fork is
//! [`PhaseArm`], and it is why
//! [`PhasePolicy`] is not two types.
//!
//! # What the DEFAULTS are, and why they are not symmetric
//!
//! Measured at the pinned checkout, not remembered:
//!
//! | key | router | peer | client |
//! |---|---|---|---|
//! | `connect/timeout_ms` | `-1` | `-1` | `0` |
//! | `connect/exit_on_failure` | `false` | `false` | `true` |
//! | `listen/timeout_ms` | `0` | `0` | `0` |
//! | `listen/exit_on_failure` | `true` | `true` | `true` |
//!
//! A node that DIALS as part of a mesh has somewhere else to be — its own
//! listener — so a refused peer is not fatal and the dial runs unbounded in the
//! background. A CLIENT has nothing else, so its dial is one attempt and its
//! failure is the end of the process. A listener that cannot bind is fatal
//! everywhere, because the address is the node's identity to everyone else.
//!
//! wz already ran the peer column of that table and could not be told any
//! other. The defaults were therefore never the debt; the NON-defaults were.

use wz_runtime_core::TimeSource;

use crate::retry_period::RetryPolicy;
use crate::runtime_impl::{timeout_on, whole_ms, TokioTime};

// The budget and the policy are the document's, read by the configuration's reader
// (`wz-open-plan`); the phase that spends them is this module's.
pub use wz_open_plan::startup_phase::{
    endpoint_policy, endpoint_schedule, PhaseArm, PhaseBudget, PhasePolicy,
};

/// Why a startup phase did not bring an endpoint up.
///
/// Carries the LAST error rather than only the count, because the diagnostic an
/// operator needs is why the final attempt failed, and `tokio::time::timeout`
/// over a whole loop would have dropped it — see [`drive_phase`].
#[derive(Debug)]
pub struct PhaseFailed<E> {
    /// The error the last COMPLETED attempt returned. `None` when the budget
    /// cut the first attempt off before it answered.
    pub last: Option<E>,
    /// How many attempts ran, completed or cut off.
    pub attempts: u32,
    /// [`PhaseArm::ends_startup`] for the arm that ran, carried so the host
    /// decides from the failure rather than re-deriving the policy.
    pub ends_startup: bool,
}

impl<E: std::fmt::Display> std::fmt::Display for PhaseFailed<E> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.last {
            Some(e) => write!(f, "{} attempt(s), last: {e}", self.attempts),
            None => write!(
                f,
                "{} attempt(s), none completed within the budget",
                self.attempts
            ),
        }
    }
}

/// Run ONE endpoint of a startup phase to its policy — upstream's
/// `add_listener` / `add_listener_retry` pair behind one call.
///
/// # Why the budget bounds each ATTEMPT rather than wrapping the loop
///
/// Upstream wraps the whole phase in `tokio::time::timeout`
/// (`orchestrator.rs:322`, `:505`), which cuts an in-flight attempt off at the
/// deadline — the behaviour a bounded budget has to have, since a dial that
/// hangs is precisely what the budget is for. It also DROPS the future, and
/// with it the error the last attempt was about to return, so upstream's own
/// give-up message names the endpoint list and no cause.
///
/// This applies the deadline to each attempt as the REMAINING budget instead.
/// The cut-off is the same wall-clock and the same drop, and the error of every
/// attempt that did complete survives to be reported. A `timeout` around the
/// loop with the error stashed in a cell would have been the other way to keep
/// it, at the price of a `!Send` future for every caller.
///
/// `attempt` is called with the 1-based attempt number so a host can log the
/// retry it is watching without counting in two places.
pub async fn drive_phase<T, E, F, Fut>(
    policy: PhasePolicy,
    schedule: RetryPolicy,
    attempt: F,
) -> Result<T, PhaseFailed<E>>
where
    F: FnMut(u32) -> Fut,
    Fut: std::future::Future<Output = Result<T, E>>,
{
    drive_phase_on(&TokioTime::new(), policy, schedule, attempt).await
}

/// [`drive_phase`] on `clock`, the clock of the session the phase opens for: its budget and the
/// waits between its attempts are of that clock, so a session timed by a time base the program
/// supplies retries on the program's time.
pub async fn drive_phase_on<C, T, E, F, Fut>(
    clock: &C,
    policy: PhasePolicy,
    schedule: RetryPolicy,
    mut attempt: F,
) -> Result<T, PhaseFailed<E>>
where
    C: TimeSource,
    F: FnMut(u32) -> Fut,
    Fut: std::future::Future<Output = Result<T, E>>,
{
    let arm = policy.arm(schedule);
    let deadline = policy
        .budget
        .deadline()
        .map(|d| clock.now_monotonic_ms().saturating_add(whole_ms(d)));
    let mut period = schedule.period();
    let mut last: Option<E> = None;
    let mut attempts: u32 = 0;
    loop {
        attempts += 1;
        // The remaining budget, or `None` for an untimed phase. A deadline
        // already in the past leaves a bound of nothing, which ends the attempt
        // after its first poll WITHOUT letting it run to completion — so a spent
        // budget cannot smuggle one more attempt through.
        let outcome = match deadline {
            Some(at) => timeout_on(
                clock,
                at.saturating_sub(clock.now_monotonic_ms()),
                attempt(attempts),
            )
            .await
            .map_err(|_| ()),
            None => Ok(attempt(attempts).await),
        };
        match outcome {
            Ok(Ok(value)) => return Ok(value),
            Ok(Err(e)) => last = Some(e),
            // The budget cut this attempt off; there is nothing left to wait for.
            Err(()) => break,
        }
        if !arm.retries() {
            break;
        }
        let wait = period.next_ms();
        match deadline {
            // Sleeping PAST the deadline would report the give-up late by
            // however long the last wait was, which is the number an operator
            // reads back as "my timeout_ms did not work".
            Some(at) if clock.now_monotonic_ms().saturating_add(wait) >= at => {
                clock
                    .sleep(at.saturating_sub(clock.now_monotonic_ms()))
                    .await;
                break;
            }
            _ => clock.sleep(wait).await,
        }
    }
    Err(PhaseFailed {
        last,
        attempts,
        ends_startup: arm.ends_startup(),
    })
}

/// What a BIND phase did with the endpoints it was given: the three things upstream's
/// `bind_listeners` does with one, kept apart so the host can act on each.
#[derive(Debug)]
pub struct BindOutcome<T, E> {
    /// Bound before the phase returned: the endpoint's place in the list, and what binding it
    /// gave.
    pub bound: Vec<(usize, T)>,
    /// Handed to the host to keep trying after the phase has returned (upstream's
    /// `spawn_add_listener`): the endpoint's place in the list and the schedule it retries on.
    /// The host binds each with [`retry_until_bound`] on its own executor.
    pub background: Vec<(usize, RetryPolicy)>,
    /// Stepped over: the endpoint's place in the list and why its one attempt failed. The node
    /// comes up without them.
    pub skipped: Vec<(usize, E)>,
}

/// Run a whole BIND phase over `endpoints` — upstream's `bind_listeners` and
/// `bind_listeners_impl` (`zenoh/src/net/runtime/orchestrator.rs` @
/// `async fn bind_listeners(&self, listeners: &[EndPoint]) -> ZResult<()> {`).
///
/// Each endpoint takes the arm its own policy and schedule select ([`PhasePolicy::arm`]), in the
/// order the list states them:
///
/// - [`PhaseArm::OnceThenFail`]: one attempt, and a failure ends the phase;
/// - [`PhaseArm::OnceThenSkip`]: one attempt, and a failure steps over the endpoint;
/// - [`PhaseArm::RetryThenFail`]: attempts on the schedule until one binds, holding the phase up;
/// - [`PhaseArm::RetryInBackground`]: no attempt here at all; the endpoint is returned in
///   [`BindOutcome::background`] for the host to bind after the phase.
///
/// A phase with a bounded budget is cut off at it, wherever it is: an endpoint still being bound
/// then ends the phase with a failure that `exit_on_failure` does not soften (upstream's
/// `tokio::time::timeout` returns `Err` whatever the policy says). And inside such a phase an
/// endpoint whose single attempt failed is stepped over EVEN when its policy says the failure is
/// fatal, because upstream drops the result of the wrapped future (`.ok()`); it is reachable only
/// by an endpoint whose own schedule has no first wait.
///
/// The budget is applied to each await as the REMAINING time, as [`drive_phase`] applies it, so
/// the endpoints bound before the cut-off are not lost to a future that was dropped.
///
/// `attempt(position, n)` is called with the endpoint's place in the list and the 1-based number
/// of the attempt.
pub async fn drive_bind_phase<T, E, F, Fut>(
    policy: PhasePolicy,
    schedule: RetryPolicy,
    endpoints: &[String],
    attempt: F,
) -> Result<BindOutcome<T, E>, PhaseFailed<E>>
where
    F: Fn(usize, u32) -> Fut,
    Fut: std::future::Future<Output = Result<T, E>>,
{
    drive_bind_phase_on(&TokioTime::new(), policy, schedule, endpoints, attempt).await
}

/// [`drive_bind_phase`] on `clock`, the clock of the session that binds: its budget and the waits
/// between the attempts of an endpoint are of that clock.
pub async fn drive_bind_phase_on<C, T, E, F, Fut>(
    clock: &C,
    policy: PhasePolicy,
    schedule: RetryPolicy,
    endpoints: &[String],
    attempt: F,
) -> Result<BindOutcome<T, E>, PhaseFailed<E>>
where
    C: TimeSource,
    F: Fn(usize, u32) -> Fut,
    Fut: std::future::Future<Output = Result<T, E>>,
{
    let mut outcome = BindOutcome {
        bound: Vec::new(),
        background: Vec::new(),
        skipped: Vec::new(),
    };
    let deadline = policy
        .budget
        .deadline()
        .map(|d| clock.now_monotonic_ms().saturating_add(whole_ms(d)));
    let swallows_a_failure = deadline.is_some();
    let mut attempts: u32 = 0;
    let mut last: Option<E> = None;
    for (position, endpoint) in endpoints.iter().enumerate() {
        let own_policy = endpoint_policy(policy, endpoint);
        let own_schedule = endpoint_schedule(schedule, endpoint);
        let arm = own_policy.arm(own_schedule);
        if arm == PhaseArm::RetryInBackground {
            outcome.background.push((position, own_schedule));
            continue;
        }
        let mut period = own_schedule.period();
        let mut n: u32 = 0;
        loop {
            n += 1;
            attempts += 1;
            let step = attempt(position, n);
            let result = match deadline {
                Some(at) => {
                    match timeout_on(clock, at.saturating_sub(clock.now_monotonic_ms()), step).await
                    {
                        Ok(result) => result,
                        Err(_) => {
                            return Err(PhaseFailed {
                                last,
                                attempts,
                                ends_startup: true,
                            })
                        }
                    }
                }
                None => step.await,
            };
            match result {
                Ok(value) => {
                    outcome.bound.push((position, value));
                    break;
                }
                Err(e) if arm.retries() => {
                    last = Some(e);
                    let wait = period.next_ms();
                    match deadline {
                        Some(at) if clock.now_monotonic_ms().saturating_add(wait) >= at => {
                            clock
                                .sleep(at.saturating_sub(clock.now_monotonic_ms()))
                                .await;
                            return Err(PhaseFailed {
                                last,
                                attempts,
                                ends_startup: true,
                            });
                        }
                        _ => clock.sleep(wait).await,
                    }
                }
                Err(e) => {
                    if arm.ends_startup() && !swallows_a_failure {
                        return Err(PhaseFailed {
                            last: Some(e),
                            attempts,
                            ends_startup: true,
                        });
                    }
                    outcome.skipped.push((position, e));
                    break;
                }
            }
        }
    }
    Ok(outcome)
}

/// Bind one endpoint without end — upstream's `add_listener_retry` (`zenoh/src/net/runtime/
/// orchestrator.rs` @ `async fn add_listener_retry(`): attempt, and on a failure wait the
/// schedule's next period and attempt again, until one succeeds.
///
/// What a host runs for each endpoint [`drive_bind_phase`] returned in
/// [`BindOutcome::background`], on an executor of its own, and drops with the session. It never
/// returns on a schedule that never succeeds, so the host's shutdown is what ends it.
///
/// `schedule` must wait between attempts ([`PhasePolicy::arm`] selects the background arm only
/// for a schedule whose first wait is not zero), or this is a hot loop.
pub async fn retry_until_bound<T, E, F, Fut>(schedule: RetryPolicy, attempt: F) -> T
where
    F: FnMut(u32) -> Fut,
    Fut: std::future::Future<Output = Result<T, E>>,
{
    retry_until_bound_on(&TokioTime::new(), schedule, attempt).await
}

/// [`retry_until_bound`] on `clock`, the clock of the session that binds: the waits between its
/// attempts are of that clock.
pub async fn retry_until_bound_on<C, T, E, F, Fut>(
    clock: &C,
    schedule: RetryPolicy,
    mut attempt: F,
) -> T
where
    C: TimeSource,
    F: FnMut(u32) -> Fut,
    Fut: std::future::Future<Output = Result<T, E>>,
{
    let mut period = schedule.period();
    let mut n: u32 = 0;
    loop {
        n += 1;
        if let Ok(value) = attempt(n).await {
            return value;
        }
        clock.sleep(period.next_ms()).await;
    }
}

/// A connect phase over SEVERAL endpoints that wants ONE session — upstream's
/// client connect, `connect_peers_single_link`
/// (`zenoh/src/net/runtime/orchestrator.rs` @
/// `async fn connect_peers_single_link(&self, peers: &[EndPoints]) -> ZResult<()> {`).
///
/// Each endpoint carries its OWN schedule, because upstream resolves retry per
/// endpoint: the global `connect/retry` with the endpoint's `#retry_period_*`
/// tail layered on top ([`RetryPolicy::layered`]). The phase then runs
/// upstream's two arms in upstream's order:
///
/// - an endpoint whose arm does not retry (the budget is `0`, or its schedule
///   has no first wait) is tried ONCE, in list order;
/// - where the session's `client-connect-holds-endpoint` policy holds (`holds`), as
///   zenoh's client connect does, the first endpoint that retries is retried ALONE, on
///   its schedule, until it opens or the budget is spent, and the endpoints after it
///   are never dialled: each endpoint of a plain list is a group of its own, and
///   upstream's `peers_connector_retry` over a group retries until the outer timeout
///   (`zenoh/src/net/runtime/orchestrator.rs` @
///   `.peers_connector_retry(peers_to_retry, false)`);
/// - otherwise the one-shot endpoints are tried first, and the endpoints that retry are
///   then raced, each on its own schedule, the first to open winning.
///
/// `budget` is `connect/timeout_ms`, and it bounds the WHOLE phase as upstream's
/// outer `tokio::time::timeout` does — the one-shot attempts included.
///
/// The first success ends the phase. Upstream's single-link loop keeps dialing
/// the other retrying endpoints after one connects, but it is the CLIENT's
/// connect, and a client holds one session: "the client mode only allows
/// connecting to a single endpoint" (`DEFAULT_CONFIG.json5`). R2950 — this was
/// described as a narrowing until it was measured against that sentence; a
/// peer, which does connect to every endpoint, does not come through here.
///
/// `attempt(endpoint, n)` is called with the endpoint and its 1-based attempt
/// number. It is `Fn`, not `FnMut`, because the retrying endpoints run
/// concurrently and each holds it.
pub async fn drive_connect_phase<'e, T, E, F, Fut>(
    budget: PhaseBudget,
    endpoints: &'e [(String, RetryPolicy)],
    holds: bool,
    attempt: F,
) -> Result<T, PhaseFailed<E>>
where
    F: Fn(&'e str, u32) -> Fut,
    Fut: std::future::Future<Output = Result<T, E>>,
{
    drive_connect_phase_on(&TokioTime::new(), budget, endpoints, holds, attempt).await
}

/// [`drive_connect_phase`] on `clock`, the clock of the session that connects: the phase's budget
/// and the waits of each racing endpoint are of that clock.
pub async fn drive_connect_phase_on<'e, C, T, E, F, Fut>(
    clock: &C,
    budget: PhaseBudget,
    endpoints: &'e [(String, RetryPolicy)],
    holds: bool,
    attempt: F,
) -> Result<T, PhaseFailed<E>>
where
    C: TimeSource,
    F: Fn(&'e str, u32) -> Fut,
    Fut: std::future::Future<Output = Result<T, E>>,
{
    let deadline = budget
        .deadline()
        .map(|d| clock.now_monotonic_ms().saturating_add(whole_ms(d)));
    let failed = |last, attempts| PhaseFailed {
        last,
        attempts,
        ends_startup: true,
    };
    // What is left of the budget at the time it is read, as a budget of its own, so no endpoint
    // retried past here can outlive the phase; `None` once it is spent.
    let left = || match deadline {
        Some(at) => {
            let rest = at.saturating_sub(clock.now_monotonic_ms());
            (rest != 0).then(|| PhaseBudget::from_ms(i64::try_from(rest).unwrap_or(i64::MAX)))
        }
        None => Some(budget),
    };
    let mut last: Option<E> = None;
    let mut attempts: u32 = 0;
    let mut retrying: Vec<(&'e str, RetryPolicy)> = Vec::new();
    for (endpoint, schedule) in endpoints {
        let arm = PhasePolicy {
            budget,
            exit_on_failure: true,
        }
        .arm(*schedule);
        if arm.retries() && holds {
            let Some(left) = left() else {
                return Err(failed(last, attempts));
            };
            let held = drive_phase_on(
                clock,
                PhasePolicy {
                    budget: left,
                    exit_on_failure: true,
                },
                *schedule,
                |n| attempt(endpoint.as_str(), n),
            )
            .await;
            return held.map_err(|f| failed(f.last.or(last), attempts.saturating_add(f.attempts)));
        }
        if arm.retries() {
            retrying.push((endpoint.as_str(), *schedule));
            continue;
        }
        attempts += 1;
        let outcome = match deadline {
            Some(at) => timeout_on(
                clock,
                at.saturating_sub(clock.now_monotonic_ms()),
                attempt(endpoint, 1),
            )
            .await
            .ok(),
            None => Some(attempt(endpoint, 1).await),
        };
        match outcome {
            Some(Ok(value)) => return Ok(value),
            Some(Err(e)) => last = Some(e),
            None => return Err(failed(last, attempts)),
        }
    }
    if retrying.is_empty() {
        return Err(failed(last, attempts));
    }
    // What is left of the budget is each racing endpoint's budget, so none of
    // them can outlive the phase.
    let Some(left) = left() else {
        return Err(failed(last, attempts));
    };
    let attempt = &attempt;
    type Leg<'a, T, E> =
        std::pin::Pin<Box<dyn std::future::Future<Output = Result<T, PhaseFailed<E>>> + 'a>>;
    let mut legs: Vec<Leg<'_, T, E>> = retrying
        .into_iter()
        .map(|(endpoint, schedule)| {
            let leg = drive_phase_on(
                clock,
                PhasePolicy {
                    budget: left,
                    exit_on_failure: true,
                },
                schedule,
                move |n| attempt(endpoint, n),
            );
            Box::pin(leg) as Leg<'_, T, E>
        })
        .collect();
    // The race: the first leg to open wins; a leg that gives up leaves the
    // others running, and the phase fails only when every leg has.
    let mut failures: Vec<PhaseFailed<E>> = Vec::new();
    let won = std::future::poll_fn(|cx| {
        let mut i = 0;
        while i < legs.len() {
            match legs[i].as_mut().poll(cx) {
                std::task::Poll::Ready(Ok(value)) => return std::task::Poll::Ready(Some(value)),
                std::task::Poll::Ready(Err(f)) => {
                    failures.push(f);
                    drop(legs.swap_remove(i));
                }
                std::task::Poll::Pending => i += 1,
            }
        }
        if legs.is_empty() {
            std::task::Poll::Ready(None)
        } else {
            std::task::Poll::Pending
        }
    })
    .await;
    if let Some(value) = won {
        return Ok(value);
    }
    for f in failures {
        attempts += f.attempts;
        if f.last.is_some() {
            last = f.last;
        }
    }
    Err(failed(last, attempts))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Inside a bounded phase an endpoint whose single attempt fails is stepped over
    /// though its policy says the failure is fatal, as upstream drops the result of the future
    /// the budget wraps. Reached by an endpoint with no first wait, which retries nowhere.
    #[tokio::test(start_paused = true)]
    async fn inside_a_bounded_phase_a_single_attempt_failure_is_not_fatal() {
        let policy = PhasePolicy {
            budget: PhaseBudget::from_ms(5000),
            exit_on_failure: true,
        };
        let out = drive_bind_phase(
            policy,
            RetryPolicy::ZENOH_DEFAULT,
            &[String::from("tcp/127.0.0.1:1#retry_period_init_ms=0")],
            |_, n| async move { Err::<(), String>(format!("taken #{n}")) },
        )
        .await
        .expect("upstream drops the failure");
        assert_eq!(out.skipped, vec![(0, String::from("taken #1"))]);
    }
}
