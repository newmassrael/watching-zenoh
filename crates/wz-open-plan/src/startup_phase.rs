// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! zenoh's `connect.{timeout_ms,exit_on_failure}` and `listen.{timeout_ms,exit_on_failure}` as a
//! document states them: the budget a startup phase gets, and the arm of upstream's per-endpoint
//! fork the policy and its schedule select. Running a phase is an engine's
//! (`wz_runtime_tokio::startup_phase`); what the document asks of it is read here, once, for
//! every engine.

use std::time::Duration;

use wz_codecs::whatami::WhatAmI;
use wz_session_core::retry_period::RetryPolicy;
#[cfg(feature = "transport-unicast")]
use wz_session_core::session_timeouts::OPEN_TIMEOUT_MS;

/// zenoh's `{connect,listen}.timeout_ms` — the budget the WHOLE phase gets,
/// with upstream's three-way reading of one integer.
///
/// A newtype over the `i64` upstream stores rather than a three-variant enum,
/// and the field is PRIVATE, which is the whole of the design here. The three
/// readings are `< 0` (no bound), `== 0` (do not retry at all) and `> 0` (this
/// many milliseconds), so a `Bounded(0)` variant would be a fourth state that
/// means one of the other two depending on who asks — exactly the degenerate
/// value `RetryPolicy` types its periods `u64` to make unrepresentable.
/// [`Self::from_ms`] is the only way in, and it maps a zero onto
/// [`Self::NO_RETRY`] by construction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhaseBudget(i64);

impl PhaseBudget {
    /// Upstream's `-1` — the phase is never cut off. The router and peer
    /// default for `connect`.
    pub const UNBOUNDED: Self = Self(-1);

    /// Upstream's `0` — ONE attempt per endpoint, never re-tried. The client
    /// default for `connect`, and every mode's default for `listen`.
    ///
    /// Not "a budget of zero milliseconds": upstream does not arm the
    /// `tokio::time::timeout` wrap at all for this value
    /// (`orchestrator.rs:319`, `:503`), so a phase configured this way is not
    /// one that instantly elapses — it is one that never retries.
    pub const NO_RETRY: Self = Self(0);

    /// Read the key's value. Every negative collapses onto [`Self::UNBOUNDED`],
    /// which is upstream's own reading (`ms_to_duration` answers
    /// `Duration::MAX` for any `ms < 0`, not for `-1` alone).
    pub fn from_ms(ms: i64) -> Self {
        if ms < 0 {
            Self::UNBOUNDED
        } else {
            Self(ms)
        }
    }

    /// The value as the file would spell it, so a round-trip through this type
    /// is lossless for every input a document can carry.
    pub fn as_ms(self) -> i64 {
        self.0
    }

    /// Does this budget permit a SECOND attempt at all?
    ///
    /// Upstream asks it as `get_global_{connect,listener}_timeout().is_zero()`,
    /// one half of the disjunction that selects the no-retry arm
    /// (`orchestrator.rs:355`, `:525`). The other half is the SCHEDULE's, which
    /// is why [`PhasePolicy::arm`] takes one.
    pub fn permits_retry(self) -> bool {
        self.0 != 0
    }

    /// The wall-clock the phase may run for, or `None` when it runs untimed.
    ///
    /// `None` for BOTH [`Self::UNBOUNDED`] and [`Self::NO_RETRY`], and that is
    /// not a collapse of the two: neither arms upstream's timeout wrap. They
    /// differ in [`Self::permits_retry`], which is the question that separates
    /// them.
    pub fn deadline(self) -> Option<Duration> {
        (self.0 > 0).then(|| Duration::from_millis(self.0 as u64))
    }
}

/// zenoh's `{connect,listen}` failure policy: the budget, and what the HOST
/// does when the phase spends it without succeeding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhasePolicy {
    /// `{connect,listen}.timeout_ms`.
    pub budget: PhaseBudget,
    /// `{connect,listen}.exit_on_failure` — whether a failed phase ENDS the
    /// process rather than being logged and stepped over.
    pub exit_on_failure: bool,
}

/// HAND-WRITTEN, not derived, and the distinction is the one
/// [`RetryPolicy`]'s own `Default` makes: [`PhaseBudget`] has no `Default` to
/// derive from, so a value here has to be argued for.
///
/// The argument is that this type's identity element is the policy that can
/// neither cut a phase short nor end a process — an unbounded budget and no
/// exit — which is what every wz host did before this module existed. A struct
/// field nobody set therefore keeps the pre-existing behaviour rather than
/// silently acquiring a deadline. It coincides with
/// [`Self::CONNECT_MESH_DEFAULT`] because upstream's mesh column IS that
/// policy; the coincidence is not the reason.
///
/// ⚠ It is NOT [`Self::LISTEN_DEFAULT`], so a `listen_phase` left at `Default`
/// is more permissive than a real zenohd's. Every production path resolves both
/// phases explicitly against their own column, which is what
/// `wz-ap-demo`'s `resolve_phase` is for.
impl Default for PhasePolicy {
    fn default() -> Self {
        Self::CONNECT_MESH_DEFAULT
    }
}

impl PhasePolicy {
    /// `listen`'s defaults, which upstream declares `Unique` — the same answer
    /// for all three modes (`defaults.rs:53-58`).
    pub const LISTEN_DEFAULT: Self = Self {
        budget: PhaseBudget::NO_RETRY,
        exit_on_failure: true,
    };

    /// `connect`'s defaults for a node that has a listener of its own — the
    /// router and peer column (`defaults.rs:38-48`).
    pub const CONNECT_MESH_DEFAULT: Self = Self {
        budget: PhaseBudget::UNBOUNDED,
        exit_on_failure: false,
    };

    /// `connect`'s defaults for a CLIENT, which has nowhere else to be.
    pub const CONNECT_CLIENT_DEFAULT: Self = Self {
        budget: PhaseBudget::NO_RETRY,
        exit_on_failure: true,
    };

    /// `connect`'s defaults resolved for one node's mode — upstream's
    /// `ModeDependentValue::get(whatami)` over the table in the module doc.
    pub fn connect_default_for(mode: WhatAmI) -> Self {
        match mode {
            WhatAmI::Router | WhatAmI::Peer => Self::CONNECT_MESH_DEFAULT,
            WhatAmI::Client => Self::CONNECT_CLIENT_DEFAULT,
        }
    }

    /// Which of upstream's four arms this phase runs, given the schedule that
    /// paces it.
    ///
    /// The schedule is a parameter and not a field because it is a DIFFERENT
    /// config key (`{connect,listen}.retry`), read and defaulted on its own;
    /// folding it in here would give this type two owners. What the two decide
    /// together is upstream's disjunction: a phase retries only when the budget
    /// permits it AND the schedule has a wait to apply
    /// (`retry_config.timeout().is_zero() || global.is_zero()`,
    /// `orchestrator.rs:355`). A `period_init_ms` of `0` is a re-dial hot loop
    /// otherwise, which is the same reason `StaticConnectRetry::retries` spells
    /// the disjunction rather than either half.
    pub fn arm(self, schedule: RetryPolicy) -> PhaseArm {
        match (
            self.budget.permits_retry() && schedule.period_init_ms > 0,
            self.exit_on_failure,
        ) {
            (false, true) => PhaseArm::OnceThenFail,
            (false, false) => PhaseArm::OnceThenSkip,
            (true, true) => PhaseArm::RetryThenFail,
            (true, false) => PhaseArm::RetryInBackground,
        }
    }
}

/// The four ways a startup phase can treat one endpoint — upstream's own fork,
/// which both `bind_listeners_impl` and `connect_peers_multiply_links` take
/// (`orchestrator.rs:369-397`, `:520-541`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhaseArm {
    /// One attempt; a failure ENDS startup.
    OnceThenFail,
    /// One attempt; a failure is reported and the node comes up without this
    /// endpoint.
    OnceThenSkip,
    /// Re-attempt on the schedule until the budget is spent, THEN end startup.
    RetryThenFail,
    /// Re-attempt without holding startup up at all — upstream's
    /// `spawn_peer_connector` / `spawn_add_listener`.
    RetryInBackground,
}

impl PhaseArm {
    /// Does this arm re-attempt a failed endpoint?
    pub fn retries(self) -> bool {
        matches!(self, Self::RetryThenFail | Self::RetryInBackground)
    }

    /// Does a failure on this arm end the process?
    ///
    /// The question a HOST asks, and the one open-debt item 229 was filed for:
    /// until this module there was no value to ask it of, so every wz host
    /// answered it the same way forever.
    pub fn ends_startup(self) -> bool {
        matches!(self, Self::OnceThenFail | Self::RetryThenFail)
    }
}

/// How the dial half of an open treats an attempt that fails — zenoh's
/// `connect/timeout_ms` and `connect/exit_on_failure` ([`PhasePolicy`]) with the
/// `connect/retry` schedule that paces it ([`RetryPolicy`]), already resolved
/// for the role the session dials as.
///
/// The two halves are the document's, and the loop that runs them is an engine's
/// (`wz_runtime_tokio::startup_phase::drive_connect_phase_on`, or the cooperative engine's link
/// walk), the transcription of upstream's `connect_peers` fork (`zenoh/src/net/runtime/orchestrator.rs` @
/// `async fn connect_peers_single_link(&self, peers: &[EndPoints]) -> ZResult<()> {`).
/// Nothing here re-derives the arithmetic, so a C open cannot drift from the
/// router's connect phase.
#[cfg(feature = "transport-unicast")]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DialPhase {
    /// `connect/timeout_ms` + `connect/exit_on_failure`.
    pub policy: PhasePolicy,
    /// `connect/retry`.
    pub schedule: RetryPolicy,
    /// R2948 — the schedule the session RE-DIALS on after an established link
    /// is lost, or `None` for a session that ends with its link. zenoh re-dials
    /// a closed session's configured endpoints
    /// (`zenoh/src/net/runtime/orchestrator.rs` @
    /// `.peers_connector_retry(peers, runtime.whatami() == WhatAmI::Client)`),
    /// and pico does too, by default (`Z_FEATURE_AUTO_RECONNECT`), on its own
    /// constant delay; each ABI names its own.
    pub redial: Option<RetryPolicy>,
    /// R2950 — how long a PEER's open waits for the endpoints it connects in
    /// the background before returning without them, or `None` for an open
    /// that does not wait: `scouting/delay` under
    /// `open/return_conditions/connect_scouted` (`zenoh/src/net/runtime/orchestrator.rs` @
    /// `&& tokio::time::timeout(delay, self.state.start_conditions.notified())`).
    pub start_window: Option<std::time::Duration>,
    /// R3125 -- how long a ROUTER's open is held after its halves have started: `scouting/delay`,
    /// slept in full whether or not the router scouts and whatever its connects did, as upstream's
    /// `start_router` ends (`zenoh/src/net/runtime/orchestrator.rs` @
    /// `tokio::time::sleep(delay).await;`). A peer's wait is [`Self::start_window`], which ends as
    /// soon as its start conditions are met; a router has none and waits the delay out. Read only
    /// for a session that dials as a router; zero for an ABI that has no router role.
    pub router_hold: std::time::Duration,
    /// `open/return_conditions/declares` (`zenoh/src/net/protocol/gossip.rs` @
    /// `((!wait_declares) || whatami != WhatAmI::Peer)`): whether a PEER's open also waits, within
    /// its start window, for the initial declarations of the peers it connected to, which each
    /// ends with the `DeclareFinal` of the initial interest, and for the peers its gossip made it
    /// dial. Upstream's default is true. With it clear the open is met when the node it dialled
    /// is connected and has told it the topology, which is before the declarations of a remote
    /// peer have arrived, so a subscriber declared right after the open is told of what was
    /// already there.
    pub wait_declares: bool,
    /// `transport/unicast/open_timeout`: how long one open of an endpoint, its dial and its
    /// handshake, may take (`wz_runtime_tokio::session_open::open_within`).
    pub open_timeout: std::time::Duration,
}

#[cfg(feature = "transport-unicast")]
impl DialPhase {
    /// One attempt, and a failure fails the open: upstream's client column,
    /// and what every open here did before the connect keys were read.
    pub const ONCE: Self = Self {
        policy: PhasePolicy::CONNECT_CLIENT_DEFAULT,
        schedule: RetryPolicy::ZENOH_DEFAULT,
        redial: None,
        start_window: None,
        router_hold: std::time::Duration::ZERO,
        wait_declares: true,
        open_timeout: std::time::Duration::from_millis(OPEN_TIMEOUT_MS),
    };
}

/// How the bind half of an open treats an endpoint that cannot be bound -- zenoh's
/// `listen/timeout_ms` and `listen/exit_on_failure` ([`PhasePolicy`]) with the `listen/retry`
/// schedule that paces it ([`RetryPolicy`]), already resolved for the role the session plays.
///
/// R3089 -- the bind twin of `DialPhase`, and run by the runtime's own transcription of
/// upstream's `bind_listeners`
/// (`wz_runtime_tokio::startup_phase::drive_bind_phase`), so a C open cannot drift from the node's.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ListenPhase {
    /// `listen/timeout_ms` + `listen/exit_on_failure`.
    pub policy: PhasePolicy,
    /// `listen/retry`.
    pub schedule: RetryPolicy,
}

impl ListenPhase {
    /// What upstream ships for every role: one attempt per endpoint, and a failure fails the
    /// open. What every open here did before the listen keys were read.
    pub const SHIPPED: Self = Self {
        policy: PhasePolicy::LISTEN_DEFAULT,
        schedule: RetryPolicy::ZENOH_DEFAULT,
    };
}

/// One endpoint's retry schedule: the global `connect/retry` with the
/// endpoint's own `#retry_period_*` tail layered on top, as upstream resolves
/// it (`commons/zenoh-config/src/connection_retry.rs` @ `pub fn get_retry_config(`).
///
/// An endpoint that does not parse, or whose shape carries no tail, keeps the
/// global schedule: the dial itself is what reports a bad locator, and a
/// schedule is not the place to refuse one.
pub fn endpoint_schedule(global: RetryPolicy, endpoint: &str) -> RetryPolicy {
    match wz_session_core::locator::parse_any_locator(endpoint) {
        Ok(wz_session_core::locator::AnyLocator::Ip(parsed)) => {
            global.layered(parsed.retry.as_deref())
        }
        _ => global,
    }
}

/// One endpoint's failure policy: the global `connect/timeout_ms` and
/// `connect/exit_on_failure`, with the endpoint's `#exit_on_failure` tail on top
/// (`commons/zenoh-config/src/connection_retry.rs` @ `pub fn get_retry_config(`).
///
/// Only a PEER's connect reads this per endpoint; a client's single-link
/// connect never reads `exit_on_failure`, upstream's or the tail's.
pub fn endpoint_policy(global: PhasePolicy, endpoint: &str) -> PhasePolicy {
    match wz_session_core::locator::parse_any_locator(endpoint) {
        Ok(wz_session_core::locator::AnyLocator::Ip(parsed)) => PhasePolicy {
            exit_on_failure: parsed
                .retry
                .as_deref()
                .and_then(|r| r.exit_on_failure)
                .unwrap_or(global.exit_on_failure),
            ..global
        },
        _ => global,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// An endpoint's `#retry_period_*` tail is layered over the global schedule field by field,
    /// and a silent tail keeps the global one. Turned red by a tail read as a whole schedule, or
    /// by one left unread.
    #[test]
    fn an_endpoint_tail_overrides_the_global_schedule() {
        let global = RetryPolicy::ZENOH_DEFAULT;
        assert_eq!(endpoint_schedule(global, "tcp/127.0.0.1:7447"), global);
        let layered = endpoint_schedule(
            global,
            "tcp/127.0.0.1:7447#retry_period_init_ms=20;retry_period_max_ms=80",
        );
        assert_eq!(layered.period_init_ms, 20);
        assert_eq!(layered.period_max_ms, 80);
        assert_eq!(
            layered.period_increase_factor, global.period_increase_factor,
            "a field the tail is silent about keeps the global value"
        );
    }

    /// The `#` tail is the endpoint's, whatever names its host or its device: a name's, an
    /// address's, a path's. Turned red by a shape of endpoint whose tail is passed over.
    #[test]
    fn an_endpoint_of_any_shape_states_its_own_retries_and_policy() {
        let global = RetryPolicy::ZENOH_DEFAULT;
        let policy = PhasePolicy::connect_default_for(WhatAmI::Peer);
        assert!(!policy.exit_on_failure, "the tail has something to change");
        for endpoint in [
            "tcp/127.0.0.1:7447",
            "tcp/router.example:7447",
            "udp/router.example:7447",
            "serial//dev/ttyUSB0",
            "unixsock-stream//tmp/wz.sock",
            "unixpipe//tmp/wz.pipe",
            "vsock/2:7447",
        ] {
            assert_eq!(endpoint_schedule(global, endpoint), global, "{endpoint}");
            assert_eq!(endpoint_policy(policy, endpoint), policy, "{endpoint}");
            let stated = format!("{endpoint}#retry_period_init_ms=20;exit_on_failure=true");
            assert_eq!(
                endpoint_schedule(global, &stated),
                RetryPolicy {
                    period_init_ms: 20,
                    ..global
                },
                "{stated}"
            );
            assert_eq!(
                endpoint_policy(policy, &stated),
                PhasePolicy {
                    exit_on_failure: true,
                    ..policy
                },
                "{stated}"
            );
        }
    }

    /// The three readings of one integer, including the two that both answer
    /// `None` to [`PhaseBudget::deadline`] and must still be told apart.
    #[test]
    fn the_budget_reads_upstreams_three_cases() {
        assert_eq!(PhaseBudget::from_ms(-1), PhaseBudget::UNBOUNDED);
        assert_eq!(
            PhaseBudget::from_ms(-7),
            PhaseBudget::UNBOUNDED,
            "every negative is upstream's Duration::MAX arm, not -1 alone"
        );
        assert_eq!(PhaseBudget::from_ms(0), PhaseBudget::NO_RETRY);
        assert_eq!(PhaseBudget::from_ms(5000).as_ms(), 5000);

        assert!(PhaseBudget::UNBOUNDED.permits_retry());
        assert!(!PhaseBudget::NO_RETRY.permits_retry());
        assert!(PhaseBudget::from_ms(5000).permits_retry());

        assert_eq!(PhaseBudget::UNBOUNDED.deadline(), None);
        assert_eq!(
            PhaseBudget::NO_RETRY.deadline(),
            None,
            "a zero does not arm the timeout wrap; it disables the retry"
        );
        assert_eq!(
            PhaseBudget::from_ms(5000).deadline(),
            Some(Duration::from_millis(5000))
        );
    }

    /// The defaults are the MEASURED upstream table, pinned per mode. This is
    /// the assertion open-debt item 229's "the default axis is already parity"
    /// claim rests on, so it is code rather than the sentence it was.
    #[test]
    fn the_defaults_are_upstreams_mode_table() {
        for mesh in [WhatAmI::Router, WhatAmI::Peer] {
            let p = PhasePolicy::connect_default_for(mesh);
            assert_eq!(p.budget, PhaseBudget::UNBOUNDED, "{mesh:?} connect budget");
            assert!(!p.exit_on_failure, "{mesh:?} connect exit_on_failure");
        }
        let client = PhasePolicy::connect_default_for(WhatAmI::Client);
        assert_eq!(client.budget, PhaseBudget::NO_RETRY);
        assert!(client.exit_on_failure);

        // The whole struct rather than field-by-field, so `listen`'s column is
        // pinned as a VALUE. Field asserts would also read as a constant
        // expression to `clippy::assertions_on_constants`, which is how this
        // pair was written first and what Layer C1ay refused.
        assert_eq!(
            PhasePolicy::LISTEN_DEFAULT,
            PhasePolicy {
                budget: PhaseBudget::NO_RETRY,
                exit_on_failure: true,
            }
        );
    }

    /// `Default` is the policy that can neither cut a phase short nor end a
    /// process — the pre-R2159 behaviour of every wz host. Pinned as a
    /// PROPERTY and not only as an equality: a future round that repointed it
    /// at `LISTEN_DEFAULT` would satisfy "it equals one of the constants" and
    /// would give an unset field a deadline and a kill switch.
    #[test]
    fn the_default_policy_can_neither_give_up_nor_exit() {
        let d = PhasePolicy::default();
        assert_eq!(
            d.budget.deadline(),
            None,
            "a default must not bound a phase"
        );
        assert!(!d.exit_on_failure, "a default must not end a process");
        assert_eq!(d, PhasePolicy::CONNECT_MESH_DEFAULT);
    }

    /// The fork is upstream's DISJUNCTION, so a schedule with no wait forces
    /// the no-retry arm however generous the budget is.
    #[test]
    fn the_arm_needs_both_a_budget_and_a_schedule_to_retry() {
        let hot = RetryPolicy {
            period_init_ms: 0,
            period_max_ms: 0,
            period_increase_factor: 2.0,
        };
        let paced = RetryPolicy::ZENOH_DEFAULT;
        let generous = PhasePolicy {
            budget: PhaseBudget::from_ms(5000),
            exit_on_failure: true,
        };
        assert_eq!(
            generous.arm(hot),
            PhaseArm::OnceThenFail,
            "a zero period_init_ms would be a re-dial hot loop, so it is no retry at all"
        );
        assert_eq!(generous.arm(paced), PhaseArm::RetryThenFail);

        let carry_on = PhasePolicy {
            exit_on_failure: false,
            ..generous
        };
        assert_eq!(carry_on.arm(paced), PhaseArm::RetryInBackground);
        assert_eq!(carry_on.arm(hot), PhaseArm::OnceThenSkip);

        assert_eq!(
            PhasePolicy::LISTEN_DEFAULT.arm(paced),
            PhaseArm::OnceThenFail,
            "listen's shipped default binds once and a failure is fatal"
        );
        assert_eq!(
            PhasePolicy::CONNECT_MESH_DEFAULT.arm(paced),
            PhaseArm::RetryInBackground,
            "a peer's shipped default dials forever and never dies of it"
        );
    }

    /// The two predicates a host reads off the arm, over every arm — a table
    /// rather than four asserts, so a fifth arm cannot be added un-graded.
    #[test]
    fn every_arm_says_whether_it_retries_and_whether_it_is_fatal() {
        for (arm, retries, fatal) in [
            (PhaseArm::OnceThenFail, false, true),
            (PhaseArm::OnceThenSkip, false, false),
            (PhaseArm::RetryThenFail, true, true),
            (PhaseArm::RetryInBackground, true, false),
        ] {
            assert_eq!(arm.retries(), retries, "{arm:?}.retries()");
            assert_eq!(arm.ends_startup(), fatal, "{arm:?}.ends_startup()");
        }
    }
}
