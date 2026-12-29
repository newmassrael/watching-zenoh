// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Lease-deadline check outcome surfaced by the R77 `check_lease_deadline`
//! helper, plus the lease wire-unit projection SSOT (R311ku). Stage 4b
//! hoisted the helper itself into the runtime-agnostic
//! `crate::drive::check_lease_deadline` (generic over `R: SessionRuntime`,
//! reading the baseline stamps through `R::with_mutex_mut`) so the AP tokio
//! loop and the lwIP MCU sync loop share one comparator; wz-runtime-tokio
//! re-exports it. This module is no_std + no_alloc clean (the enum predates
//! the helper hoist — migrated here at R311di-7 so MCU profiles could
//! type-equality-compare lease verdicts without dragging in tokio).

/// R311kx — keepalive TX cadence divisor, zenoh-pico
/// `Z_TRANSPORT_LEASE_EXPIRE_FACTOR`, default 3
/// (`vendor/zenoh-pico/cmake/feature_config.cmake` @
/// `set(Z_TRANSPORT_LEASE_EXPIRE_FACTOR 3`): the keepalive tasks wake every
/// `lease / factor` and emit a KeepAlive when nothing was transmitted in the
/// window (`vendor/zenoh-pico/src/transport/unicast/lease.c` @
/// `return _z_fut_fn_result_wake_up_after((unsigned long)ztu->_common._lease / Z_TRANSPORT_LEASE_EXPIRE_FACTOR);`,
/// and its group's twin, `vendor/zenoh-pico/src/transport/multicast/lease.c` @
/// `return _z_fut_fn_result_wake_up_after(min_lease / Z_TRANSPORT_LEASE_EXPIRE_FACTOR);`), so a peer observes at least factor-1 liveness
/// signals inside any lease window even on an otherwise idle link.
///
/// This is the number a session keeps when it was given none
/// (`KeepAliveConf::default`, a profile with `storage-profile`), and the one
/// the router capacity model ([`crate::capacity`]) is calibrated on, which
/// compiles on every profile and so cannot read the session's value. A test
/// holds the two together. A session's own cadence is
/// `SessionLinkActions::keepalive_interval_ms`.
pub const LEASE_EXPIRE_FACTOR: u64 = 3;

/// How long, in microseconds, a message that may not be dropped may keep a link's KeepAlive
/// behind its wait for room: what the lease `lease_ms` the peer holds the link for leaves past the
/// longest a line whose keep-alives are paced by `pace`, `interval_ms` apart, is silent before one
/// is due. Under `after-last-send` that is one interval. Under `tick` it is two, of a line that
/// spoke just after its tick began, as zenoh-pico's keep-alive task wakes every
/// share of the lease and sends where nothing left since its last wake
/// (`vendor/zenoh-pico/src/transport/unicast/lease.c` @
/// `return _z_fut_fn_result_wake_up_after((unsigned long)ztu->_common._lease / Z_TRANSPORT_LEASE_EXPIRE_FACTOR);`),
/// and a message that holds the session for its wait keeps that KeepAlive behind it: the two
/// together stay inside the lease. Never less than one interval: where the pace alone uses the
/// lease up, a wait of nothing keeps the link no longer, and only fails the messages of a link
/// that has room a moment later. The one relation of the two: a link reads it of its own lease and
/// intervals
/// (`SessionLinkActions::lease_left_us`), a session's configuration of its own
/// (`KeepAliveConf::lease_left_us`).
pub const fn lease_left_us(
    lease_ms: u64,
    interval_ms: u64,
    pace: crate::policy::KeepAlivePace,
) -> u64 {
    let silent_ms = match crate::policy_binding::in_build(pace) {
        crate::policy::KeepAlivePace::Tick => interval_ms.saturating_mul(2),
        crate::policy::KeepAlivePace::AfterLastSend => interval_ms,
    };
    let left_ms = lease_ms.saturating_sub(silent_ms);
    // The larger of the two, asked as a difference: a comparison has an equal case, where either
    // answer is the same number and no test tells one operator from the other.
    let left_ms = if left_ms.checked_sub(interval_ms).is_none() {
        interval_ms
    } else {
        left_ms
    };
    left_ms.saturating_mul(1_000)
}

/// Whether a line that sends `per_lease` keepalives in a lease under `pace` is heard within that
/// lease while it is alive. Under `tick` it is silent for up to two intervals ([`lease_left_us`]),
/// which two keepalives or fewer make the whole lease of, so the peer may let go of a line that
/// lives. Under `after-last-send` it is silent for one interval, and every count keeps it, one
/// too, which zenoh's configuration admits. Judged by the count and not by a lease in
/// milliseconds: the lease divided is the smaller of the two the ends said, which no end knows
/// before its peer speaks. Every open refuses a count this answers `false` for.
pub const fn pace_keeps_lease(per_lease: u32, pace: crate::policy::KeepAlivePace) -> bool {
    match crate::policy_binding::in_build(pace) {
        crate::policy::KeepAlivePace::Tick => per_lease > 2,
        crate::policy::KeepAlivePace::AfterLastSend => true,
    }
}

/// R311ku — encode-side lease wire-unit projection, the one home for the
/// `_Z_FLAG_T_*_T` rule both transports' encoders consume (OPEN and the
/// multicast JOIN carry the same flag semantics). zenoh-pico parity: every
/// `_z_t_msg_make_*` sets T for a whole-second lease and the codec then
/// divides (definitions/transport.c:113-115 / 196-214; codec divide
/// 59-62 / 293), so the pico-default 10000ms lease rides the wire as
/// `T=1 + VLE 10`. Returns `(lease_in_seconds, wire_value)`.
pub const fn lease_to_wire(lease_ms: u64) -> (bool, u64) {
    if lease_ms.is_multiple_of(1000) {
        (true, lease_ms / 1000)
    } else {
        (false, lease_ms)
    }
}

/// R311ku — decode-side lease wire-unit projection: the wire value plus
/// the received `T` flag back to the milliseconds every wz consumer
/// speaks (zenoh-pico `_lease = _lease * 1000`, codec/transport.c:163 /
/// 314). Saturating: pico multiplies unchecked, but a hostile VLE near
/// `u64::MAX` must not panic an RX loop.
pub const fn lease_from_wire(in_seconds: bool, wire_value: u64) -> u64 {
    if in_seconds {
        wire_value.saturating_mul(1000)
    } else {
        wire_value
    }
}

/// R77 — outcome of a single lease-deadline check against
/// `SessionLinkActions`' baseline stamps.
///
/// Baseline selection (R84): the lease counts from
/// `max(established_at, last_inbound_at)` — whichever is most
/// recent. R311la — `last_inbound_at` advances on EVERY successfully
/// parsed inbound message (zenoh-pico `_received` parity,
/// unicast/rx.c:88), not just KeepAlives, so a sustained data flow
/// keeps the session alive exactly as pico's lease task does. The prior
/// R77 baseline was the inbound stamp alone, which left `NoBaseline`
/// pinned indefinitely until the first inbound — violating session-fsm
/// §2.5 ("lease counts from Established entry").
///
/// The comparison is made only while the session FSM's lease monitor runs
/// (`start_lease_monitor` on `Established` entry, `stop_lease_monitor` on
/// its exit); any other time the answer is `NotMonitored`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeaseCheckOutcome {
    /// The link's lease monitor is not running: the session has not reached
    /// `Established`, or has left it (its exit stopped the monitor), or the
    /// link was reset for a re-dial. The helper makes no decision and does
    /// NOT end the link; a caller waiting on the lease has nothing
    /// to wait for.
    NotMonitored,
    /// The monitor runs but both `established_at` and `last_inbound_at`
    /// are `None`. The helper makes no decision and does NOT end the
    /// link. Not reached through the FSM, whose
    /// `Established.onentry` stamps `established_at` (R84) before it
    /// starts the monitor.
    NoBaseline,
    /// `now.duration_since(baseline) < params.lease_ms` where
    /// `baseline = max(established_at, last_inbound_at)`.
    /// The helper performed no FSM mutation; engine state is
    /// unchanged.
    WithinLease,
    /// `now.duration_since(baseline) >= params.lease_ms` where
    /// `baseline = max(established_at, last_inbound_at)`.
    /// The helper has ended the link as the lease's timeout:
    /// `link.failing -> Closing(Expired)` where the session owes its peer
    /// a Close, `link.lost -> Closed` where not.
    Expired,
    /// The lease holds, but the no-progress watch of the peer's initial declarations ran out
    /// (`DECLARATION_SYNC_RX_NO_PROGRESS_MS`, see
    /// `SessionLinkActions::declaration_watch_deadline`): the helper has invoked
    /// `engine.process_event(SessionFsmUnicastEvent::LinkLost)`, as a gap on the reliable channel
    /// does under the same policy, so a reconnecting session opens again and redoes the sync.
    DeclarationsStalled,
}

/// R311kx — outcome of a single keepalive TX deadline check
/// (`crate::drive::check_keepalive_deadline`) at the end of the link's
/// keepalive tick. The TX twin of
/// [`LeaseCheckOutcome`]: that enum reports whether the PEER's silence
/// expired the session; this one reports whether OUR silence warranted a
/// KeepAlive emit. Ungated (like [`LeaseCheckOutcome`]) so the
/// `IterationEvent::KeepAlive` observer variant stays feature-independent;
/// the checker that produces it is `transport-keepalive`-gated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeepAliveCheckOutcome {
    /// The link's keepalive worker is not running (the session FSM starts
    /// it on `Established` entry and stops it on the exit) or the transport
    /// is mid-teardown (`transport_available == false`). The emitter is
    /// dormant — zenoh-pico's keep-alive task runs only on an open
    /// transport (spawned after `_z_open`, suspended on RECONNECTING,
    /// retired on CLOSED).
    Inactive,
    /// No emit: the tick has not run out
    /// (`SessionLinkActions::keepalive_interval_ms`), the line spoke in the
    /// tick that ended (the pico `_transmitted == true` suppression arm), or
    /// another check of the same tick ended it first.
    WithinInterval,
    /// A tick the line was silent in ended: a KeepAlive was emitted through
    /// `crate::session_actions::SessionLinkActions::send_keep_alive`,
    /// and the next tick starts at the check.
    Emitted,
}

#[cfg(test)]
mod tests {
    use super::{lease_from_wire, lease_left_us, lease_to_wire, pace_keeps_lease};

    /// A lease leaves a blocking message what its keep-alive's pace may not leave the line silent
    /// for, and one interval at least. Turned red by a pace not read, by a lease the pace fills
    /// left at nothing, and by one it fills but for a millisecond left at that. A build that holds
    /// one pace reads every pace as that one.
    #[test]
    fn a_lease_leaves_what_its_pace_is_not_silent_for_and_one_interval_at_least() {
        use crate::policy::KeepAlivePace::{AfterLastSend, Tick};
        use crate::policy_binding::PolicyValue;
        for (lease_ms, interval_ms, tick_us, after_us) in [
            (10_000, 3_333, 3_334_000, 6_667_000),
            (10_000, 2_500, 5_000_000, 7_500_000),
            (1_000, 500, 500_000, 500_000),
            (1_001, 500, 500_000, 501_000),
            (1_000, 1_000, 1_000_000, 1_000_000),
        ] {
            assert_eq!(
                [Tick, AfterLastSend].map(|pace| lease_left_us(lease_ms, interval_ms, pace)),
                [Tick, AfterLastSend].map(|pace| match pace.in_build() {
                    Tick => tick_us,
                    AfterLastSend => after_us,
                }),
                "a lease of {lease_ms} ms, a keep-alive each {interval_ms}"
            );
        }
        assert_eq!(lease_left_us(u64::MAX, 1, Tick), u64::MAX, "no wrap");
    }

    /// A tick needs three keepalives in a lease to be heard within it, and a pace after the last
    /// send one. Turned red by a count of two admitted under a tick, by one of three refused, and
    /// by the pace not read. A build that holds one pace reads every pace as that one.
    #[test]
    fn a_tick_keeps_a_lease_of_three_keepalives_or_more() {
        use crate::policy::KeepAlivePace::{AfterLastSend, Tick};
        use crate::policy_binding::PolicyValue;
        for (per_lease, under_tick) in [(0, false), (1, false), (2, false), (3, true), (4, true)] {
            for pace in [Tick, AfterLastSend] {
                assert_eq!(
                    pace_keeps_lease(per_lease, pace),
                    under_tick || pace.in_build() == AfterLastSend,
                    "{per_lease} in a lease, asked {pace:?}"
                );
            }
        }
    }

    /// pico `make_*` parity: whole-second leases ride the seconds form
    /// (the default 10000ms compacts to T=1 + 10), fractional leases the
    /// raw-ms form; the decode projection inverts both exactly.
    #[test]
    fn lease_wire_unit_round_trips() {
        assert_eq!(lease_to_wire(10_000), (true, 10));
        assert_eq!(lease_to_wire(1_500), (false, 1_500));
        assert_eq!(lease_to_wire(0), (true, 0));
        for ms in [0u64, 999, 1_000, 1_500, 10_000, 86_400_000] {
            let (t, wire) = lease_to_wire(ms);
            assert_eq!(lease_from_wire(t, wire), ms, "round trip {ms}");
        }
    }

    /// A hostile near-MAX seconds VLE saturates instead of panicking.
    #[test]
    fn lease_from_wire_saturates() {
        assert_eq!(lease_from_wire(true, u64::MAX), u64::MAX);
    }
}
