// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The one link of a session that dials its endpoints and takes no face beside the one it dials,
//! as a value with no I/O ([`UnicastLink`]): where the link stands, what an input at a time comes
//! to, and what the link's owner does about it ([`Effects`]).
//!
//! The life itself is the [`unicast_link`](crate::unicast_link) machine; this value holds the
//! numbers the machine does not read (the endpoint dialled, the deadlines, the end of a wait) and
//! raises the one event each input comes to. The owner holds the I/O: it dials the endpoint an
//! effect names, begins the handshake, pumps the established link, and reports what came of each
//! as the next input, with the time it read after doing it.
//!
//! | where | input | what follows |
//! |---|---|---|
//! | `Idle` | `Open` | dial the first endpoint; none: the session ends |
//! | `Dialing` | `DialPending` | the dial is given up `open_timeout_ms` from now |
//! | `Dialing` | `DialMade` | begin the handshake, given up `open_timeout_ms` from now |
//! | `Dialing` | `HandshakeBegun` | `Handshaking` |
//! | `Dialing` | `DialRefused`, `HandshakeRefused(Endpoint)`, or the deadline | dial the next endpoint; none left: back off or end |
//! | `Dialing` | `HandshakeRefused(Task)` | no endpoint is dialled further: back off or end |
//! | `Dialing` | `HandshakeRefused(Fatal)` | the session ends |
//! | `Handshaking` | `Established` | `Up` |
//! | `Handshaking` | `Ended`, or the deadline | end the handshake; dial the next endpoint; none left: back off or end |
//! | `Up` | `Ended` | lose the link; once its departure is told, dial the first endpoint, or end |
//! | `Up` | `HeldElsewhere` | the dial role's: lose the link; once its departure is told, stand by (`Held`); else as `Ended` (`link-dial-walk` with `session-unicast-accept` only) |
//! | `Departing` | `DepartureTold` | dial the first endpoint, or stand by after a link held elsewhere (`face-departures` only) |
//! | `Backoff` | its end | dial the first endpoint |
//! | `Idle` | `Taken` | a link accepted on a port: its handshake runs, given up where its session's machine ends the link |
//! | `Handshaking` | `HeldElsewhere` | end the handshake; stand by (`Held`) |
//! | `Held` | `NodeFree` | dial the first endpoint, as after a link lost |
//! | `Held` | `NodeUnreached` | dial the next endpoint; none left: back off or end |
//! | any but `Closed` | `Close` | let go of the dial or the link; `Closed` |
//!
//! "Back off or end": the session dials every endpoint again `redial_ms` after the dials ended,
//! counted from the time of the input that ended them, once its link has been up and when it has
//! a `redial_ms`. Before that it dials them again while its open's retry lasts
//! ([`LinkTimes::open_retry`]), paced by its rule ([`RetryPace`], [`PaceRule`]), and past it ends, or,
//! for a link the session goes on without ([`UnicastLink::rest_when_unreached`]), rests. An established link that ends is dialled
//! again from the first endpoint once the face's departure is told to the session's watchers of
//! its faces (`Departing`): the face keeps its one place across its links, which holds one
//! departure untold at most, so the arrival of the next link is never held beside the departure
//! of the last (`FaceIo::departure`). An owner that holds no departure answers at once, and a
//! build without `face-departures` holds none: its lost link is dialled again at once, and the
//! machine, the phase and the input have no departure in it. The cooperative engine keeps one
//! such link for each face it holds, and carries out its effects with the face's I/O through the
//! one look of its session's state ([`SessionState::look`], [`FaceIo`]).
//!
//! A face taken beside the dial role's ([`LinkRole::Taken`]), and one attached to an endpoint
//! named apart from the session's ([`LinkRole::Attached`]), is dialled once at most and goes with
//! its link: where the dial role's face would dial on, back off, stand by or end the session, its
//! link is closed and the owner takes the face out ([`Effects::removes`]).
//! A face added beside it to one of the session's own endpoints ([`LinkRole::Added`]) goes so
//! too, once its open's retry is over; where the session dials a lost endpoint again it stays
//! from the time its node was first reached, and does over its one endpoint what the dial role's
//! face does over them all ([`UnicastLink::stays_beside`]).
//!
//! A handshake that completed is established even when its link ended after: a look at the link
//! asks its establishment before its end ([`UnicastLink::read_link`]), so it reads `Established`
//! before `Ended` when both hold.
//!
//! [`UnicastLink`]: crate::link_life::UnicastLink
//! [`UnicastLink::read_link`]: crate::link_life::UnicastLink::read_link
//! [`Effects`]: crate::link_life::Effects
//! [`Effects::removes`]: crate::link_life::Effects::removes
//! [`LinkRole::Taken`]: crate::link_life::LinkRole::Taken
//! [`LinkRole::Attached`]: crate::link_life::LinkRole::Attached
//! [`LinkRole::Added`]: crate::link_life::LinkRole::Added
//! [`LinkTimes::open_retry`]: crate::link_life::LinkTimes::open_retry
//! [`RetryPace`]: crate::link_life::RetryPace
//! [`PaceRule`]: crate::link_life::PaceRule
//! [`UnicastLink::rest_when_unreached`]: crate::link_life::UnicastLink::rest_when_unreached
//! [`UnicastLink::stays_beside`]: crate::link_life::UnicastLink::stays_beside

use core::mem::MaybeUninit;
use core::num::NonZeroU64;
use core::ptr::addr_of_mut;

use sce_rust_runtime::helpers::session_id::SessionId;

use crate::duty_outbox::{Duties, DutyOutbox};
#[cfg(feature = "call-cause")]
use crate::endpoint_tries::Came;
use crate::face_table::FaceUp;
#[cfg(feature = "link-settings")]
use crate::link_settings::LifeTimes;
#[cfg(feature = "link-times")]
use crate::link_settings::{LinkSettings, RetryStated};
use crate::session_state::{SessionParts, SessionState};
use crate::session_zid::SessionZid;
#[cfg(feature = "call-cause")]
use crate::transport_refusal::HandshakeTold;
use crate::transport_refusal::{EndpointAt, Refusal, TransportRefusal};
use crate::unicast_link::{
    UnicastLinkActions, UnicastLinkEvent, UnicastLinkMachine, UnicastLinkPolicy, UnicastLinkState,
};

/// The id the link's machine is built under (SCE ADR 0045: the host gives a machine its id). A
/// constant, so the generated constructor never refuses it.
const UNICAST_LINK_SESSION_ID: SessionId = sce_rust_runtime::session_id!("unicast-link");

/// The host binding of the machine: each action body records its duty.
#[derive(Default)]
struct LinkBinding {
    duties: DutyOutbox,
}

impl LinkBinding {
    const DIAL: u8 = 1 << 0;
    const BEGIN_HANDSHAKE: u8 = 1 << 1;
    const BRING_UP: u8 = 1 << 2;
    const END_HANDSHAKE: u8 = 1 << 3;
    const LOSE: u8 = 1 << 4;
    const BACKOFF: u8 = 1 << 5;
    const END_SESSION: u8 = 1 << 6;
    const LET_GO: u8 = 1 << 7;
}

impl UnicastLinkActions for LinkBinding {
    const REALIZATION: ::sce_rust_runtime::ActionRealization =
        ::sce_rust_runtime::ActionRealization::Performs;

    fn arm_backoff(&mut self) {
        self.duties.record(Self::BACKOFF);
    }

    fn begin_handshake(&mut self) {
        self.duties.record(Self::BEGIN_HANDSHAKE);
    }

    fn bring_up(&mut self) {
        self.duties.record(Self::BRING_UP);
    }

    fn dial_endpoint(&mut self) {
        self.duties.record(Self::DIAL);
    }

    fn end_handshake(&mut self) {
        self.duties.record(Self::END_HANDSHAKE);
    }

    fn end_session(&mut self) {
        self.duties.record(Self::END_SESSION);
    }

    fn let_go(&mut self) {
        self.duties.record(Self::LET_GO);
    }

    fn lose_link(&mut self) {
        self.duties.record(Self::LOSE);
    }
}

/// The times a link's life is counted in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkTimes {
    /// How long a dial, and the handshake that follows it, may take, in milliseconds.
    pub open_timeout_ms: u64,
    /// Whether the two share that time or each have it.
    pub open_counts: OpenCounts,
    /// How long the session waits to dial its endpoints again once none answered, in
    /// milliseconds; `None` for a session that dials none again. Never zero, so the wait and
    /// its absence share one word: a schedule that states no wait is dialled again at the
    /// smallest one, as the config's reading resolves it.
    pub redial_ms: Option<NonZeroU64>,
    /// How often a dial under way is asked whether it was answered, in milliseconds.
    pub dial_look_ms: u64,
    /// How long the link dials its endpoints again, from its open, while none has answered yet.
    pub open_retry: OpenRetry,
    /// How the waits between the open's tries grow, and, with `retry-schedule`, the waits
    /// between the rounds of a session that dials again, from `redial_ms`, where `reconnect`
    /// grows them.
    pub pace: PaceRule,
    /// How a session that dials again after its established link was lost paces those dials.
    pub reconnect: Reconnect,
    /// Whether the open's retry dials the endpoint that did not answer again, alone, until the
    /// retry is over, rather than the next one: zenoh's client connect, which retries one endpoint
    /// until its timeout and fails the open then (`zenoh/src/net/runtime/orchestrator.rs` @
    /// `.peers_connector_retry(peers_to_retry, false)`). Read only for the dial role's face before
    /// its link was ever up, in a build that carries it (`carries-connect-holds-endpoint`).
    pub holds_retried_endpoint: bool,
}

/// What the time an open of an endpoint is given counts from: its dial, the handshake having what
/// that left of it, or each of the two from its own beginning, so that a connection slow to come
/// leaves the handshake no less. The first counts the time the open's retry has from the open for
/// every dial; the second gives each endpoint of the first round the whole of it
/// ([`OpenRetry::For`]). Only a build with `link-times` tells them apart, and holds which; in
/// another each has the whole time and this is empty.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpenCounts {
    #[cfg(feature = "link-times")]
    from_dial: bool,
}

impl OpenCounts {
    /// Each of the two has the whole time, as zenoh-pico's handshake has.
    pub const APART: Self = Self {
        #[cfg(feature = "link-times")]
        from_dial: false,
    };

    /// As the open of `dialect`'s original counts it (`WireDialect::open_counts_from_the_dial`).
    pub const fn of(dialect: crate::wire_dialect::WireDialect) -> Self {
        #[cfg(not(feature = "link-times"))]
        let _ = dialect;
        Self {
            #[cfg(feature = "link-times")]
            from_dial: dialect.open_counts_from_the_dial(),
        }
    }

    const fn is_from_dial(self) -> bool {
        #[cfg(feature = "link-times")]
        let from_dial = self.from_dial;
        #[cfg(not(feature = "link-times"))]
        let from_dial = false;
        from_dial
    }
}

/// How a session that dials its endpoints again after its established link was lost paces those
/// dials: its `reconnect` and `peer-close-is-final` policies and its
/// `reconnect-attempt-timeout-ms`, as its open resolves them ([`Self::of`]). The wait between
/// the rounds of dials is [`LinkTimes::redial_ms`].
///
/// What only another value than as-mode or a peer's Close taken as final reads is held only in a
/// build that carries that code (`carries-reconnect-pace`, `carries-peer-close-final`): a build
/// without it, whose domains hold as-mode and `off` alone, holds none of it, and its link lives
/// lay out and step as they did before the policies were read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reconnect {
    /// How long after the loss the first dial goes out, in milliseconds; `0` dials at once.
    #[cfg(feature = "carries-reconnect-pace")]
    pub first_ms: u64,
    /// Whether the waits between the rounds grow from `redial_ms` by the pace rule, as zenoh's
    /// connect schedule grows them; read in a build with `retry-schedule`, the only one that
    /// holds a schedule to grow by.
    #[cfg(feature = "carries-reconnect-pace")]
    pub grows: bool,
    /// Whether an endpoint whose peer ended the link with a Close is dialled again.
    #[cfg(feature = "carries-peer-close-final")]
    pub after_peer_close: bool,
    /// How long each dial after a loss, and its handshake, may take, in milliseconds; `0`
    /// gives it the open's: its timeout, and no more than the connect timeout stated
    /// ([`OpenRetry::For`]). In no byte where the build fixes the limit.
    pub attempt_timeout: crate::limits::ReconnectAttemptTimeoutMsHeld,
}

#[cfg(feature = "session-close-ingress")]
impl LinkTimes {
    /// How long a node the session holds by its zid (`docs/session-lifecycle-intent.md`, D5) waits
    /// to be dialled again once `rounds` dials since it was last up ended before this one, in
    /// milliseconds: the wait the session dials its own endpoints again at, each next one grown by
    /// its pace, and that pace's first where the session dials none again. Never zero.
    pub fn held_node_wait_ms(&self, rounds: u32) -> u64 {
        let (first_ms, after) = self.pace.waits_ms();
        let mut wait_ms = self.redial_ms.map_or(first_ms, NonZeroU64::get);
        // Past 64 none of a factor above one still grows (`PaceRule::wait_after`).
        for _ in 0..rounds.min(64) {
            wait_ms = wait_ms.max(after(wait_ms));
        }
        wait_ms.max(1)
    }
}

/// Whether a peer's Close may end the dials of its endpoint in this build: `peer-close-is-final`
/// holds `on` in its domain. Where it does not, an owner tells a life no peer's Close
/// ([`UnicastLink::closed_by_peer`]) and reads none off its links.
pub const PEER_CLOSE_MAY_BE_FINAL: bool =
    <crate::policy::PeerCloseIsFinal as crate::policy_binding::PolicyValue>::DOMAIN
        .contains_index(crate::policy::PeerCloseIsFinal::On as usize);

impl Reconnect {
    /// The first dial at once and each round after it at one wait, an endpoint dialled again
    /// after any end, each dial given the build's attempt timeout: as-mode's client, and the pace
    /// of every build that carries no other.
    pub const AT_ONCE: Self = Self {
        #[cfg(feature = "carries-reconnect-pace")]
        first_ms: 0,
        #[cfg(feature = "carries-reconnect-pace")]
        grows: false,
        #[cfg(feature = "carries-peer-close-final")]
        after_peer_close: true,
        attempt_timeout: crate::limits::ReconnectAttemptTimeoutMsHeld::build_default(),
    };

    /// zenoh's: the first dial at once, the rounds after it grown by the connect schedule, an
    /// endpoint dialled again after any end, each dial given the open's timeout. The tests'
    /// pace of it; the open reads its own from the policy (`Self::of`).
    // Under the conditions of the two tests that read it: the growing redial and `Self::of`'s.
    #[cfg(all(
        test,
        feature = "carries-reconnect-pace",
        any(feature = "retry-schedule", feature = "carries-peer-close-final")
    ))]
    const IMMEDIATE_BACKOFF: Self = Self {
        grows: true,
        ..Self::AT_ONCE
    };

    /// The wait between the rounds and the pace of the dials of a session under `policy` and
    /// `limits` that dials a lost endpoint again, a client's where `client`; `None` for one
    /// that dials none again. `lease_ms` reads the lease the session states in its handshake,
    /// which `after-peer-lease` waits out, and is read only where the build carries that pace: its peer ends the old link once it has heard nothing for
    /// that lease (`io/zenoh-transport/src/unicast/establishment/accept.rs` @
    /// `osyn_out.other_lease,`), or for its own where that is shorter
    /// (`vendor/zenoh-pico/src/transport/unicast/transport.c` @
    /// `param->_lease = (tmsg._body._open._lease < Z_TRANSPORT_LEASE) ? tmsg._body._open._lease : Z_TRANSPORT_LEASE;`).
    /// `schedule_ms` is the first wait of the connect schedule `immediate-backoff` grows from,
    /// where the open holds one; without it every round waits `reconnect-interval-ms`.
    pub fn of(
        policy: &crate::policy::SessionPolicy,
        limits: &crate::limits::SessionLimits,
        client: bool,
        lease_ms: impl FnOnce() -> u64,
        schedule_ms: Option<NonZeroU64>,
    ) -> Option<(NonZeroU64, Self)> {
        use crate::policy::Reconnect as Policy;
        let interval =
            NonZeroU64::new(limits.reconnect_interval_ms() as u64).unwrap_or(NonZeroU64::MIN);
        // Set field by field: a build that carries neither has no field `AT_ONCE` leaves.
        let mut at_once = Self::AT_ONCE;
        at_once.attempt_timeout = limits.reconnect_attempt_timeout_ms_held();
        #[cfg(feature = "carries-peer-close-final")]
        {
            at_once.after_peer_close = !policy.peer_close_is_final();
        }
        // A build without the pacing past a mode's reads neither: its domain holds as-mode alone.
        #[cfg(not(feature = "carries-reconnect-pace"))]
        let _ = (lease_ms, schedule_ms);
        match policy.reconnect() {
            Policy::None => None,
            Policy::AsMode if !client => None,
            #[cfg(feature = "carries-reconnect-pace")]
            Policy::FixedInterval => Some((
                interval,
                Self {
                    first_ms: interval.get(),
                    ..at_once
                },
            )),
            #[cfg(feature = "carries-reconnect-pace")]
            Policy::AfterPeerLease => Some((
                interval,
                Self {
                    first_ms: lease_ms(),
                    ..at_once
                },
            )),
            #[cfg(feature = "carries-reconnect-pace")]
            Policy::ImmediateBackoff => Some(match schedule_ms {
                Some(first) => (
                    first,
                    Self {
                        grows: true,
                        ..at_once
                    },
                ),
                None => (interval, at_once),
            }),
            // As-mode's client and at-once-then-interval; where the build carries no other pace,
            // every value its domain could hold, which is as-mode alone.
            _ => Some((interval, at_once)),
        }
    }
}

/// How the waits between the tries of a retry grow ([`RetryPace`]): the first, the factor each
/// next is the last one grown by, and the longest.
///
/// With `retry-schedule` it is a schedule a configuration states, zenoh's `connect/retry` and
/// `listen/retry` (`commons/zenoh-config/src/connection_retry.rs` @
/// `self.delay = (self.delay as f64 * self.conf.period_increase_factor) as i64;`), grown by the
/// arithmetic of [`crate::retry_period`]; and the waits between the rounds of a session that dials
/// its endpoints again grow by it too, from `redial_ms` until a link is up again, as zenoh's
/// re-dial of a lost peer does. Without it it is zenoh-pico's shape and holds nothing
/// ([`Self::PICO`]), and a session dials again at one wait.
#[cfg(feature = "retry-schedule")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PaceRule {
    /// The first wait, in milliseconds.
    first_ms: u64,
    /// The longest wait, in milliseconds; `0` for none, as upstream reads it.
    most_ms: u64,
    /// The bits of the `f64` each next wait is the last one multiplied by.
    factor_bits: u64,
    /// Whether the end of the time the tries have ends them, with no try made there
    /// ([`RetryPace::tries_at`]).
    ends_at_bound: bool,
}

/// How the waits between the tries of a retry grow: zenoh-pico's shape, each next twice the last,
/// its own ([`Self::PICO`]) or, under `link-times`, between the first and the longest an endpoint
/// states. Without `link-times` its own is the only one, so the rule holds nothing.
#[cfg(not(feature = "retry-schedule"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PaceRule {
    /// The first wait, in milliseconds.
    #[cfg(feature = "link-times")]
    first_ms: u64,
    /// The longest wait, in milliseconds.
    #[cfg(feature = "link-times")]
    most_ms: u64,
}

/// A wait of a pace, in milliseconds: zenoh-pico's fit in 16 bits, a stated schedule's and an
/// endpoint's need not.
#[cfg(any(feature = "retry-schedule", feature = "link-times"))]
type WaitMs = u64;
#[cfg(not(any(feature = "retry-schedule", feature = "link-times")))]
type WaitMs = u16;

/// `ms` in microseconds, saturating.
// Out of line: the making of a link's life converts each of its times, and a copy of the saturating
// product is larger than the call.
#[inline(never)]
const fn us_of_ms(ms: u64) -> u64 {
    ms.saturating_mul(1000)
}

/// A pace's wait in microseconds: the widening is the narrow form's alone, since the wide one
/// already counts in the clock's width.
#[cfg(any(feature = "retry-schedule", feature = "link-times"))]
fn wait_us_of(wait_ms: WaitMs) -> u64 {
    us_of_ms(wait_ms)
}
// No product of the narrow form saturates.
#[cfg(not(any(feature = "retry-schedule", feature = "link-times")))]
fn wait_us_of(wait_ms: WaitMs) -> u64 {
    u64::from(wait_ms) * 1000
}

/// The shortest wait before a round of dials comes again, in microseconds: the smallest the engine
/// counts. After a loss a first wait of 0, upstream's dial again at once, waits it, as a session's
/// re-dial of no first wait does: a dial refused at once would otherwise be dialled again in the
/// same turn.
#[cfg(feature = "link-times")]
const LEAST_WAIT_US: u64 = 1000;

impl PaceRule {
    /// zenoh-pico's: [`RetryPace::FIRST_MS`] first, each next twice the last, up to
    /// [`RetryPace::MOST_MS`] (`vendor/zenoh-pico/include/zenoh-pico/utils/sleep.h` @
    /// `static inline void _z_backoff_advance(uint32_t *sleep_ms) {`).
    #[cfg(feature = "retry-schedule")]
    pub const PICO: Self = Self {
        first_ms: RetryPace::FIRST_MS as u64,
        most_ms: RetryPace::MOST_MS as u64,
        factor_bits: 2.0f64.to_bits(),
        ends_at_bound: false,
    };
    /// zenoh-pico's: [`RetryPace::FIRST_MS`] first, each next twice the last, up to
    /// [`RetryPace::MOST_MS`].
    #[cfg(not(feature = "retry-schedule"))]
    pub const PICO: Self = Self {
        #[cfg(feature = "link-times")]
        first_ms: RetryPace::FIRST_MS as u64,
        #[cfg(feature = "link-times")]
        most_ms: RetryPace::MOST_MS as u64,
    };

    /// The rule the tries of an endpoint stated `stated` are paced by, where its session's is this
    /// one: each wait the statement names ([`LinkSettings::retry_stated`]) over the session's.
    ///
    /// [`LinkSettings::retry_stated`]: crate::link_settings::LinkSettings::retry_stated
    #[cfg(feature = "link-times")]
    pub fn of_endpoint(self, stated: &LinkSettings) -> Self {
        self.over(stated.retry_stated())
    }

    /// This rule with each wait `stated` names in place of its own, as upstream lays an endpoint's
    /// over its session's. Without a schedule a longest below the first holds every wait at the
    /// first, as no wait is grown below it; a schedule reads a longest of 0 as none, as upstream.
    #[cfg(feature = "link-times")]
    fn over(self, stated: RetryStated) -> Self {
        let first_ms = stated.first_ms.unwrap_or(self.first_ms);
        let most_ms = stated.most_ms.unwrap_or(self.most_ms);
        Self {
            first_ms,
            #[cfg(feature = "retry-schedule")]
            most_ms,
            #[cfg(not(feature = "retry-schedule"))]
            most_ms: most_ms.max(first_ms),
            #[cfg(feature = "retry-schedule")]
            factor_bits: stated.factor_bits.unwrap_or(self.factor_bits),
            #[cfg(feature = "retry-schedule")]
            ends_at_bound: self.ends_at_bound,
        }
    }

    /// The wait after `rounds` waits, each the rule's next after the last, from the first. The
    /// walk ends once a wait no longer moves, and after 64, past which none of a factor above one
    /// still does.
    #[cfg(feature = "link-times")]
    fn wait_after(self, rounds: u32) -> WaitMs {
        let mut wait_ms = self.first_ms;
        for _ in 0..rounds.min(64) {
            let next_ms = self.after(wait_ms);
            if next_ms == wait_ms {
                break;
            }
            wait_ms = next_ms;
        }
        wait_ms
    }

    /// The wait, in microseconds, after a round of dials that ended with `rounds` rounds before
    /// it, of an endpoint whose stated waits this rule paces ([`Self::of_endpoint`]), no shorter
    /// than `LEAST_WAIT_US`.
    #[cfg(feature = "link-times")]
    pub fn round_wait_us(self, rounds: u32) -> u64 {
        wait_us_of(self.wait_after(rounds)).max(LEAST_WAIT_US)
    }

    /// The rule of the schedule `policy` states, whose tries the end of their time ends, as zenoh
    /// bounds the whole of a retry, its waits with it
    /// (`zenoh/src/net/runtime/orchestrator.rs` @
    /// `let res = tokio::time::timeout(timeout, async {`).
    #[cfg(feature = "retry-schedule")]
    pub fn of(policy: crate::retry_period::RetryPolicy) -> Self {
        Self {
            first_ms: policy.period_init_ms,
            most_ms: policy.period_max_ms,
            factor_bits: policy.period_increase_factor.to_bits(),
            ends_at_bound: true,
        }
    }

    /// Whether the end of the time the tries have ends them: never of zenoh-pico's rule, whose
    /// last wait is cut to that end and followed by one more try.
    #[cfg(feature = "retry-schedule")]
    const fn ends_at_bound(self) -> bool {
        self.ends_at_bound
    }
    #[cfg(not(feature = "retry-schedule"))]
    const fn ends_at_bound(self) -> bool {
        false
    }

    /// Whether an endpoint this rule paces is tried once while its link was never up: a first
    /// wait of none, as zenoh's connect and listen try such an endpoint
    /// (`zenoh/src/net/runtime/orchestrator.rs` @
    /// `if retry_config.timeout().is_zero() || self.get_global_connect_timeout().is_zero() {`).
    /// Never of zenoh-pico's rule, whose first wait is stated by no one.
    pub const fn tries_once(self) -> bool {
        self.first_ms() == 0
    }

    /// The first wait.
    #[cfg(any(feature = "retry-schedule", feature = "link-times"))]
    const fn first_ms(self) -> WaitMs {
        self.first_ms
    }
    #[cfg(not(any(feature = "retry-schedule", feature = "link-times")))]
    const fn first_ms(self) -> WaitMs {
        RetryPace::FIRST_MS
    }

    /// The first wait and the wait after `wait_ms`, each in milliseconds of the clock's width.
    #[cfg(all(
        feature = "session-close-ingress",
        any(feature = "retry-schedule", feature = "link-times")
    ))]
    fn waits_ms(self) -> (u64, impl Fn(u64) -> u64) {
        (self.first_ms, move |wait_ms| self.after(wait_ms))
    }
    #[cfg(all(
        feature = "session-close-ingress",
        not(any(feature = "retry-schedule", feature = "link-times"))
    ))]
    fn waits_ms(self) -> (u64, impl Fn(u64) -> u64) {
        let most_ms = u64::from(RetryPace::MOST_MS);
        (u64::from(RetryPace::FIRST_MS), move |wait_ms: u64| {
            wait_ms.saturating_mul(2).min(most_ms)
        })
    }

    /// The wait after `wait_ms`.
    #[cfg(feature = "retry-schedule")]
    fn after(self, wait_ms: WaitMs) -> WaitMs {
        crate::retry_period::grown_within(wait_ms, self.factor_bits, self.most_ms)
    }
    #[cfg(all(feature = "link-times", not(feature = "retry-schedule")))]
    fn after(self, wait_ms: WaitMs) -> WaitMs {
        wait_ms.saturating_mul(2).min(self.most_ms)
    }
    #[cfg(not(any(feature = "retry-schedule", feature = "link-times")))]
    fn after(self, wait_ms: WaitMs) -> WaitMs {
        wait_ms.saturating_mul(2).min(RetryPace::MOST_MS)
    }
}

/// How long a link whose endpoints none answered yet dials them again, counted from its open:
/// zenoh-pico's connect timeout (`vendor/zenoh-pico/include/zenoh-pico/config.h.in` @
/// `#define Z_CONFIG_CONNECT_TIMEOUT_KEY 0x57`), `0` for once and `-1` without end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenRetry {
    /// Each endpoint is dialled once.
    Once,
    /// Again until this many milliseconds after the open: no round of dials but the first begins
    /// past them. In zenoh's dialect they bound every dial, as zenoh bounds its whole connect
    /// ([`OpenCounts`]); in zenoh-pico's each endpoint of the first round has as many from its own
    /// dial, so one that answers nothing takes none of the next one's time, and an open of `n`
    /// endpoints ends within `n` times them; and each of a later round of a session that goes on
    /// without its endpoints, and each dialled after a loss, has as many again.
    For {
        /// The bound, in milliseconds.
        ms: u64,
    },
    /// Again without end.
    Endless,
    /// Again without end, behind an open that waits for none of them, as zenoh connects a peer's
    /// endpoints that may fail (`zenoh/src/net/runtime/orchestrator.rs` @
    /// `self.spawn_peer_connector(endpoint.clone()).await`).
    #[cfg(feature = "link-times")]
    Behind,
}

/// How an open whose endpoints state how long it waits for its first link goes about it
/// ([`OpenRetry::first_open`]).
#[cfg(feature = "link-times")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FirstOpen {
    /// How long the endpoints are dialled again while none has answered.
    pub retry: OpenRetry,
    /// Whether the open waits for that first link at all.
    pub waits: bool,
}

impl OpenRetry {
    /// How the open of a session whose own retry is this one goes about its first link, `stated`
    /// what each endpoint it dials states of its wait for one
    /// ([`LinkSettings::first_open_ms`]): the longest of them, an endpoint that states none
    /// waiting the session's. An open whose every endpoint states 0 waits for none, and dials on
    /// without end behind it, and so does one of [`Self::Behind`] none of whose endpoints states a
    /// wait.
    ///
    /// [`LinkSettings::first_open_ms`]: crate::link_settings::LinkSettings::first_open_ms
    #[cfg(feature = "link-times")]
    pub fn first_open(self, stated: impl Iterator<Item = Option<u64>>) -> FirstOpen {
        let session_ms = self.ms();
        let (mut longest, mut waits) = (None, false);
        for wait_ms in stated {
            waits |= wait_ms.map_or(self != Self::Behind, |ms| ms != 0);
            longest = longest.max(Some(wait_ms.unwrap_or(session_ms)));
        }
        match longest {
            Some(_) if !waits => FirstOpen {
                retry: Self::Endless,
                waits,
            },
            longest => FirstOpen {
                retry: Self::of_ms(longest.unwrap_or(session_ms)),
                waits: true,
            },
        }
    }

    /// The bound in milliseconds: `0` for once, `u64::MAX` for no end.
    #[cfg(feature = "link-times")]
    const fn ms(self) -> u64 {
        match self {
            Self::Once => 0,
            Self::For { ms } => ms,
            Self::Endless | Self::Behind => u64::MAX,
        }
    }

    /// The retry of the bound `ms`, as [`Self::ms`] counts it.
    #[cfg(feature = "link-times")]
    const fn of_ms(ms: u64) -> Self {
        match ms {
            0 => Self::Once,
            u64::MAX => Self::Endless,
            ms => Self::For { ms },
        }
    }

    /// How long the tries have, in microseconds: `u64::MAX` for no end, that of one try too, whose
    /// one time is the attempt's own.
    const fn us(self) -> u64 {
        match self {
            Self::For { ms } => ms.saturating_mul(1000),
            Self::Once | Self::Endless => u64::MAX,
            #[cfg(feature = "link-times")]
            Self::Behind => u64::MAX,
        }
    }
}

/// The waits between the tries of a retry ([`OpenRetry`]) as its rule grows them ([`PaceRule`]):
/// none once the bound has passed, and the last cut to what is left of it, as zenoh-pico paces
/// them (`vendor/zenoh-pico/include/zenoh-pico/utils/sleep.h` @
/// `static inline bool _z_backoff_sleep(z_clock_t *start, int32_t timeout_ms, uint32_t *sleep_ms) {`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryPace {
    /// When the time the tries have is over, in microseconds; `u64::MAX` for no end, that of a
    /// retry of one try among them.
    until_us: u64,
    /// Whether no try follows, whatever is left of that time.
    over: bool,
    /// The next wait, in milliseconds.
    wait_ms: WaitMs,
    /// The waits given so far, one after each try that failed: what the log tells of a retry at
    /// its first failure and at each doubling. Only a build whose log is told holds it.
    #[cfg(feature = "log")]
    waits: u32,
    /// How the waits grow.
    rule: PaceRule,
}

impl RetryPace {
    /// The first wait (`vendor/zenoh-pico/include/zenoh-pico/utils/sleep.h` @
    /// `#define _Z_SLEEP_BACKOFF_MIN_MS 100`).
    pub const FIRST_MS: u16 = 100;
    /// The longest wait (`vendor/zenoh-pico/include/zenoh-pico/utils/sleep.h` @
    /// `#define _Z_SLEEP_BACKOFF_MAX_MS 1000`).
    pub const MOST_MS: u16 = 1000;

    /// The pace of `retry` under `rule`, counted from `start_us`.
    pub const fn from(retry: OpenRetry, rule: PaceRule, start_us: u64) -> Self {
        Self {
            until_us: start_us.saturating_add(retry.us()),
            over: matches!(retry, OpenRetry::Once),
            wait_ms: rule.first_ms(),
            #[cfg(feature = "log")]
            waits: 0,
            rule,
        }
    }

    /// How many waits the pace gave so far ([`Self::next_wait_us`]), one after each try that
    /// failed; `0` always in a build without the `log` feature, which counts none.
    pub const fn waits(&self) -> u32 {
        #[cfg(feature = "log")]
        {
            self.waits
        }
        #[cfg(not(feature = "log"))]
        {
            0
        }
    }

    /// The wait before the next try at `now_us`, in microseconds, the pace moved on to the one
    /// after; `None` once the bound has passed, and at once of a retry of one try.
    pub fn next_wait_us(&mut self, now_us: u64) -> Option<u64> {
        self.next_wait_as(now_us, self.until_us, |wait_us| wait_us)
    }

    /// [`Self::next_wait_us`], `of` the rule's wait taken for it, in microseconds, and `end_us` for
    /// the bound: what a wait an endpoint states in place of the rule's is paced by, and a retry
    /// that goes on past its own time.
    fn next_wait_as(
        &mut self,
        now_us: u64,
        end_us: u64,
        of: impl FnOnce(u64) -> u64,
    ) -> Option<u64> {
        if self.over {
            return None;
        }
        let wait_us = of(wait_us_of(self.wait_ms));
        let wait_us = if end_us == u64::MAX {
            wait_us
        } else {
            let left = end_us.checked_sub(now_us).filter(|left| *left > 0)?;
            wait_us.min(left)
        };
        self.wait_ms = self.rule.after(self.wait_ms);
        #[cfg(feature = "log")]
        {
            self.waits = self.waits.saturating_add(1);
        }
        Some(wait_us)
    }

    /// End the tries: no wait follows ([`Self::next_wait_us`]), and the time a try under way has
    /// is as it was.
    pub fn end(&mut self) {
        self.over = true;
    }

    /// Whether the wait that is over at `now_us` is followed by a try: not where the time the tries
    /// have ended with it and the rule makes none at its end. The wait before was cut to that end
    /// ([`Self::next_wait_us`]), so a retry without another try still lasts the whole of its time.
    pub const fn tries_at(&self, now_us: u64) -> bool {
        !(self.rule.ends_at_bound() && self.is_past(now_us))
    }

    /// Whether the time the tries have is over at `now_us`.
    const fn is_past(&self, now_us: u64) -> bool {
        now_us >= self.until_us
    }
}

/// Which face of the session the link is: the one that dials the session's endpoints, kept for
/// as long as the session is, or one taken or added beside it, which goes with its link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkRole {
    /// The dial role's face.
    Dial,
    /// A face taken beside the dial role's: a link accepted on a port.
    Taken,
    /// A face beside the dial role's that dials an endpoint named apart from the session's own
    /// (an endpoint attached, a node its gossip names), once.
    Attached,
    /// A face the session dials beside the dial role's to its own endpoint in `row`, dialled
    /// again while its open's retry lasts ([`LinkTimes::open_retry`]), and after a loss where the
    /// session dials a lost endpoint again ([`LinkTimes::redial_ms`]).
    Added {
        /// The endpoint's row of the session's endpoints.
        row: u16,
    },
}

/// Whether this build may carry a session that dials the endpoints of its added faces again: one
/// that paces its redials past its mode's (as-mode has a client alone dial again, which adds no
/// face) and takes a face beside its dial role's.
const ADDED_DIALS_AGAIN: bool = cfg!(all(
    feature = "carries-reconnect-pace",
    feature = "session-unicast-accept"
));

impl LinkRole {
    /// Whether the face is one beside the dial role's, which the owner takes out where the dial
    /// role's would rest.
    const fn is_beside(self) -> bool {
        !matches!(self, Self::Dial)
    }

    /// The endpoint the face's walk starts at.
    fn first_row(self) -> usize {
        match self {
            Self::Added { row } => usize::from(row),
            Self::Dial | Self::Taken | Self::Attached => 0,
        }
    }
}

/// Why the handshake a made dial asked for could not begin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// For the endpoint's own reason: the next endpoint is dialled.
    Endpoint,
    /// For a reason the next endpoint would meet the same (no task for the link): no endpoint is
    /// dialled further.
    Task,
    /// For a reason the session cannot go on past (no entropy for the handshake's cookie key).
    Fatal,
}

/// What the link's owner reports to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkInput {
    /// The session opens, or a taken face's endpoint is attached.
    Open,
    /// A taken face holds a link accepted on a port, whose handshake runs.
    Taken,
    /// The dial the link asked for is under way.
    DialPending,
    /// The dial made a link.
    DialMade,
    /// The dial was refused.
    DialRefused,
    /// The handshake the link asked for is under way.
    HandshakeBegun,
    /// The handshake the link asked for could not begin.
    HandshakeRefused(Refused),
    /// The handshake completed.
    Established,
    /// The link's pump ended: a lease that ran out, a Close from the peer, a read that failed.
    Ended,
    /// The handshake ended because the node it reached is held by another face.
    HeldElsewhere,
    /// No other face holds the node the dial role stands by for, a node a link reached: its
    /// endpoints are dialled from the first.
    NodeFree,
    /// No other face holds the node the dial role stands by for, and no link reached it: the
    /// handshake the stand-by began at was cut, and the link stood by for went without coming up.
    /// The walk goes on past the endpoint of that handshake, as it does where a handshake ended.
    NodeUnreached,
    /// The departure of the dial role's lost link is told, or its owner held none: the face's
    /// place may hold the arrival of the next link.
    #[cfg(feature = "face-departures")]
    DepartureTold,
    /// The session closes.
    Close,
    /// Only the time moved.
    Tick,
}

/// Where the link stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkPhase {
    /// Not opened yet.
    Idle,
    /// Endpoint `row` is being dialled.
    Dialing {
        /// The endpoint's row.
        row: usize,
    },
    /// The handshake of the link endpoint `row` made runs, given up at `deadline_us`.
    Handshaking {
        /// The endpoint's row.
        row: usize,
        /// When the handshake is given up.
        deadline_us: u64,
    },
    /// Established.
    Up,
    /// Waiting to dial every endpoint again at `until_us`.
    Backoff {
        /// When the endpoints are dialled again.
        until_us: u64,
    },
    /// The dial role standing by while another face holds the node its link reached.
    Held,
    /// The dial role's link was lost: the session dials again once its departure is told.
    #[cfg(feature = "face-departures")]
    Departing,
    /// Closed, ended, or, for a taken face, gone.
    Closed,
}

/// What a look at a face's link reads for its life ([`UnicastLink::read_link`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkRead {
    /// The input the link's I/O comes to: [`LinkInput::Established`], [`LinkInput::Ended`] or
    /// [`LinkInput::Tick`].
    pub input: LinkInput,
    /// Whether the handshake under way is over, its link ended or its deadline passed: where the
    /// dial role's face asks whether another face holds the node its link reached.
    pub over: bool,
}

impl LinkRead {
    /// What a look reads of a link that brings nothing: only the time moved.
    pub const NOTHING: Self = Self {
        input: LinkInput::Tick,
        over: false,
    };
}

/// What the owner does after an input, in this order: let go of what a close leaves
/// ([`Self::let_go`]), let go of a dial given up ([`Self::gives_up_dial`]), end the handshake
/// ([`Self::end_handshake`]), lose the established link ([`Self::lose`]), bring the link up
/// ([`Self::bring_up`]), begin the handshake ([`Self::begin_handshake`]), dial
/// ([`Self::dial`]); and it ends the session ([`Self::ends_session`]) or waits
/// ([`Self::backs_off`]). Each names the endpoint it is about, so the owner keeps no copy of
/// where the link stood to carry it out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Effects {
    duties: Duties,
    /// The endpoint dialled next, read after the input moved the link.
    row: usize,
    /// The endpoint the input found the link at: the one whose dial or handshake it ended.
    from: usize,
    gone: bool,
    /// The life rests: the session goes on without it ([`UnicastLink::rest_when_unreached`]).
    rests: bool,
    gave_up_dial: bool,
    /// The dial role's link was lost and waits for its departure to be told.
    #[cfg(feature = "face-departures")]
    departs: bool,
}

impl Effects {
    /// Let go of the dial under way or of the link: the session closes.
    pub fn let_go(self) -> bool {
        self.duties.has(LinkBinding::LET_GO)
    }

    /// End the task of a handshake that is over: the row of the endpoint its link was dialled
    /// to; row 0 for a link the face did not dial to one of the session's endpoints, which names
    /// none.
    pub fn end_handshake(self) -> Option<usize> {
        self.duties
            .has(LinkBinding::END_HANDSHAKE)
            .then_some(self.from)
    }

    /// The dial under way was not answered by its deadline: let go of it, its endpoint refused
    /// for want of an answer in time, named by the row of the endpoint it was dialled to (the
    /// life has walked past it by then). Only a dial the network has not answered is given up
    /// so; one answered (made or refused) was taken with its answer, and a close lets go of
    /// everything ([`Self::let_go`]).
    pub fn gives_up_dial(self) -> Option<usize> {
        self.gave_up_dial.then_some(self.from)
    }

    /// The established link ended: what its peer declared goes with it.
    pub fn lose(self) -> bool {
        self.duties.has(LinkBinding::LOSE)
    }

    /// The handshake completed: the link carries the session.
    pub fn bring_up(self) -> bool {
        self.duties.has(LinkBinding::BRING_UP)
    }

    /// The dial made a link: begin its handshake, and report [`LinkInput::HandshakeBegun`] or
    /// [`LinkInput::HandshakeRefused`].
    pub fn begin_handshake(self) -> bool {
        self.duties.has(LinkBinding::BEGIN_HANDSHAKE)
    }

    /// Dial the endpoint of this row, and report what the dial came to.
    pub fn dial(self) -> Option<usize> {
        self.duties.has(LinkBinding::DIAL).then_some(self.row)
    }

    /// No endpoint answered: wait to dial them all again ([`UnicastLink::wake_at`]).
    pub fn backs_off(self) -> bool {
        self.duties.has(LinkBinding::BACKOFF)
    }

    /// The link is gone and none is dialled again: the session ends.
    pub fn ends_session(self) -> bool {
        self.duties.has(LinkBinding::END_SESSION)
    }

    /// A taken face's link is gone: the face goes, with its tables.
    pub fn removes(self) -> bool {
        self.gone
    }

    /// No endpoint answered a link the session goes on without: it rests, and no session ends
    /// ([`UnicastLink::rest_when_unreached`]).
    pub fn rests(self) -> bool {
        self.rests
    }

    /// The dial role's link was lost and is dialled again once its departure is told: ask the
    /// owner whether it is ([`FaceIo::departure`]), and report what it answers.
    #[cfg(feature = "face-departures")]
    pub fn departs(self) -> bool {
        self.departs
    }

    /// Nothing to do.
    pub fn is_empty(self) -> bool {
        self.duties.is_empty() && !self.gone && !self.rests && !self.gave_up_dial
    }
}

/// Where a dial of `Dialing` stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DialStage {
    /// Asked for, not reported yet.
    Owed,
    /// Under way, given up at the link's deadline.
    Pending,
    /// Made a link whose handshake was asked for, not reported yet.
    Made,
}

/// [`LinkTimes`] on the scale the life counts in, converted once where the link is built: every
/// deadline is an addition to a time in microseconds, with no product taken at each input.
#[derive(Debug, Clone, Copy)]
struct TimesUs {
    open_us: u64,
    counts: OpenCounts,
    /// A wait `LinkTimes` holds never zero, kept here with its tag: a niche in the link's life
    /// would move where the face row lays the life out, and every reader of the row pays for it.
    redial_us: Option<u64>,
    /// The first wait of a session that dials again, from which its waits grow.
    #[cfg(feature = "retry-schedule")]
    redial_ms: Option<u64>,
    dial_look_us: u64,
    retry: OpenRetry,
    pace: PaceRule,
    /// The wait before the first dial after a loss (`Reconnect::first_ms`).
    #[cfg(feature = "carries-reconnect-pace")]
    first_us: u64,
    /// What a dial after a loss and its handshake are given, in milliseconds as the limit holds
    /// it; `0` for `open_us`.
    attempt: crate::limits::ReconnectAttemptTimeoutMsHeld,
    #[cfg(all(feature = "retry-schedule", feature = "carries-reconnect-pace"))]
    grows: bool,
    #[cfg(feature = "carries-peer-close-final")]
    after_peer_close: bool,
    #[cfg(feature = "carries-connect-holds-endpoint")]
    holds: bool,
}

impl TimesUs {
    /// `times` in microseconds, each saturating as the deadline it is added to does.
    fn of(times: LinkTimes) -> Self {
        Self {
            open_us: us_of_ms(times.open_timeout_ms),
            counts: times.open_counts,
            redial_us: times.redial_ms.map(|ms| us_of_ms(ms.get())),
            #[cfg(feature = "retry-schedule")]
            redial_ms: times.redial_ms.map(NonZeroU64::get),
            dial_look_us: us_of_ms(times.dial_look_ms),
            retry: times.open_retry,
            pace: times.pace,
            #[cfg(feature = "carries-reconnect-pace")]
            first_us: us_of_ms(times.reconnect.first_ms),
            attempt: times.reconnect.attempt_timeout,
            #[cfg(all(feature = "retry-schedule", feature = "carries-reconnect-pace"))]
            grows: times.reconnect.grows,
            #[cfg(feature = "carries-peer-close-final")]
            after_peer_close: times.reconnect.after_peer_close,
            #[cfg(feature = "carries-connect-holds-endpoint")]
            holds: times.holds_retried_endpoint,
        }
    }

    /// Whether the waits between a session's rounds grow ([`Reconnect::grows`]): never where the
    /// build carries no pace past a mode's, whose as-mode waits the same each round.
    #[cfg(feature = "retry-schedule")]
    fn grows(&self) -> bool {
        #[cfg(feature = "carries-reconnect-pace")]
        let grows = self.grows;
        #[cfg(not(feature = "carries-reconnect-pace"))]
        let grows = false;
        grows
    }
}

/// How long the first link to an endpoint whose messages may be lost untold waits for the answers of
/// its handshake before the endpoint is dialled again ([`UnicastLink::ask_in_turns`]), and what each
/// link after it waits twice the last one's: the pace zenoh dials a node again at
/// (`commons/zenoh-config/src/defaults.rs` @
/// `period_init_ms: Some(ModeDependentValue::Unique(1000)),`, doubled by its
/// `period_increase_factor`). Longer than a round trip of any network the two ends reach each other
/// over, and short of the ten seconds zenoh and zenoh-pico wait on one lost message.
const FIRST_ASK_US: u64 = 1_000_000;

/// How often the wait of [`FIRST_ASK_US`] doubles before it grows no more: past an hour.
const ASK_GROWTH: u8 = 12;

/// How often an endpoint was dialled anew for an answer that was lost ([`UnicastLink::dial_anew`]),
/// and whether it is to be once more: all in the time its first dial was given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Anew(u8);

impl Anew {
    const NONE: Self = Self(0);
    /// The bit of a dial that is to be made as the handshake under way ends.
    const OWED: u8 = 0x80;
    /// The bit of one owed that waits for the end of the turn under way ([`UnicastLink::ask_in_turns`]),
    /// and is no further one of these.
    const IN_TURN: u8 = 0x40;
    /// The wait before the second dial anew; the first is made at once.
    const FIRST_WAIT_US: u64 = 100_000;

    const fn is_owed(self) -> bool {
        self.0 & Self::OWED != 0
    }

    /// Whether the dial under way is one of these.
    const fn is_made(self) -> bool {
        self.0 != 0 && !self.is_owed()
    }

    const fn owed(self, in_turn: bool) -> Self {
        Self(self.0 | Self::OWED | if in_turn { Self::IN_TURN } else { 0 })
    }

    const fn waits_for_turn(self) -> bool {
        self.0 & Self::IN_TURN != 0
    }

    /// How many were made.
    const fn count(self) -> u8 {
        self.0 & !(Self::OWED | Self::IN_TURN)
    }

    /// These, the next of which is not made at once: of a node whose Close came last.
    const fn past_first(self) -> Self {
        if self.0 == 0 {
            Self(1)
        } else {
            self
        }
    }

    /// The one owed made. Counted no further than the wait grows.
    const fn made(self) -> Self {
        let made = self.count();
        Self(if made < 5 && !self.waits_for_turn() {
            made.wrapping_add(1)
        } else {
            made
        })
    }

    /// How long the endpoint is left alone before the next: each wait twice the last, up to the turn
    /// of a link whose answers may be lost ([`FIRST_ASK_US`]), so that a node whose every answer is
    /// lost is dialled no more often than one that answers nothing, to the end of the time.
    fn wait_us(self) -> u64 {
        match self.count() {
            0 => 0,
            made => (Self::FIRST_WAIT_US << made.wrapping_sub(1)).min(FIRST_ASK_US),
        }
    }
}

/// The numbers the machine does not read.
#[derive(Debug, Clone, Copy)]
struct LinkData {
    times: TimesUs,
    role: LinkRole,
    /// The endpoints the session dials, rows `0..endpoints`.
    endpoints: usize,
    /// The endpoint dialled, or whose link's handshake runs.
    row: usize,
    stage: DialStage,
    /// When the dial under way, and the handshake after it, are given up.
    deadline_us: u64,
    /// When a wait to dial again is over; while a dial whose time its handshake shares is under
    /// way ([`OpenCounts`]), when that whole time is, `deadline_us` being the address's share, and
    /// so while a link asked in turns runs its handshake (`asks`).
    until_us: u64,
    /// How many addresses its host has past the one the dial is under way to, which share what is
    /// left of its time ([`UnicastLink::dial_addresses`]).
    #[cfg(feature = "link-times")]
    addresses_left: u8,
    /// Whether the link has been up: only then does the session dial again after its dials all
    /// failed at `redial_ms`; before, it does while its open's retry lasts (`pace`).
    has_been_up: bool,
    /// What of the time the open's retry has bounds the dials.
    bound: DialBound,
    /// The pace of the open's retry, counted from its open.
    pace: RetryPace,
    /// The wait the next round of a session that dials again waits, grown from the first since
    /// its link was last up; `None` for the first.
    #[cfg(feature = "retry-schedule")]
    redial_next_ms: Option<u64>,
    /// Whether the session goes on without the link when no endpoint answered its open
    /// ([`UnicastLink::rest_when_unreached`]).
    rests_unreached: bool,
    /// Whether the open waits for no link, and what its retry's time ends then
    /// ([`UnicastLink::dial_behind`]).
    behind: Behind,
    /// How the endpoint dialled is dialled anew ([`UnicastLink::dial_anew`]).
    anew: Anew,
    /// How many links the endpoint dialled was asked over, each in its turn of the time its first
    /// dial was given ([`UnicastLink::ask_in_turns`]): 0 of a link that waits for its answers all
    /// of that time. While one runs its handshake, `until_us` holds when that whole time is over and
    /// `deadline_us` when the turn is.
    asks: u8,
    /// Whether the session goes on without the link once it was up and is lost with no endpoint
    /// to dial again ([`UnicastLink::rest_when_lost`]).
    rests_lost: bool,
    /// Whether the endpoint of the link that is lost, or is to be, is dialled again for the time
    /// `pace` has, whatever the session does after a loss ([`UnicastLink::reopen`]). No room, and
    /// none of what reads it, in a build whose sessions close no link for a gap.
    reopens: [bool; crate::sn::GAPS_ARE_REACTED_TO as usize],
    /// The bound the dial owed now and the handshake after it are given from the dial's report,
    /// where its endpoint states one apart from the open's timeout ([`UnicastLink::bound_dial`]).
    #[cfg(feature = "link-settings")]
    dial_open_us: Option<u64>,
    /// The waits between its tries the endpoint dialled, or whose link is up, states
    /// ([`UnicastLink::bound_dial`]).
    #[cfg(feature = "link-times")]
    dial_retry: Option<PaceRule>,
    /// The bound of a dial after a loss the endpoint dialled states, in microseconds, over the
    /// session's attempt timeout ([`UnicastLink::bound_dial`]).
    #[cfg(feature = "link-times")]
    dial_attempt_us: Option<u64>,
    /// What the endpoints of the round under way state of the wait after it.
    #[cfg(feature = "link-times")]
    round: RoundWait,
    /// How many rounds ended since the open or since the link was last lost.
    #[cfg(feature = "link-times")]
    rounds: u32,
    /// Whether the departure the life waits for is of a link cut while another face holds its
    /// node, which stands by once it is told rather than dial (`UnicastLink::held_up`).
    #[cfg(all(
        feature = "face-departures",
        feature = "link-dial-walk",
        feature = "session-unicast-accept"
    ))]
    held_after_departure: bool,
    /// Whether the departure the life waits for is of a link whose first dial waits
    /// (`UnicastLink::lost`), which backs off once it is told for the wait `until_us` holds.
    #[cfg(all(feature = "face-departures", feature = "carries-reconnect-pace"))]
    waits_after_departure: bool,
    /// Whether the peer ended the link that is up with a Close ([`UnicastLink::closed_by_peer`]).
    #[cfg(feature = "carries-peer-close-final")]
    peer_closed: bool,
    /// Whether the wait under way is the hold's, past which the endpoint held is dialled again
    /// rather than the first (`UnicastLink::hold`).
    #[cfg(feature = "carries-connect-holds-endpoint")]
    held: bool,
    /// The node the link last reached ([`UnicastLink::reached_node`]), kept after the link is lost.
    #[cfg(feature = "session-close-ingress")]
    reached: Option<crate::locator_directory::DirectoryZid>,
    /// Whether the session was told to hold the link no more ([`UnicastLink::withdraw`]).
    #[cfg(feature = "session-close-ingress")]
    withdrawn: bool,
    /// The node an added face stands by for, and whether a link reached it
    /// ([`UnicastLink::stand_by`]).
    #[cfg(all(feature = "carries-reconnect-pace", feature = "session-unicast-accept"))]
    stood_by: Option<(SessionZid, bool)>,
}

/// What of the time an open's retry has ([`OpenRetry::For`]) bounds a dial and its handshake
/// (`LinkData::dial_end`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DialBound {
    /// The whole of it, counted from each endpoint's dial: the first round, whose every endpoint is
    /// dialled whatever those before it took. In zenoh's dialect as [`Self::Left`].
    Each,
    /// What is left of it since the open: a round after the first; and the whole of it for each
    /// endpoint again where the tries go on past it (`LinkData::outlasts_open`).
    Left,
    /// None of what is left of it, once the link was up, a dial after a loss having the whole again
    /// (`LinkData::has_its_time_again`), and none of it of the endpoints of a node looked up
    /// ([`UnicastLink::walk_over`]), which are dialled once it is found, however long that took.
    Unbound,
    /// None of it, of a face whose retry only paces its tries ([`UnicastLink::own_dial_time`]) and
    /// ends where it is over, the session going on without the face or not.
    Own,
}

/// How the open's retry goes on where the open waits for no link ([`UnicastLink::dial_behind`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Behind {
    /// The open waits for the link.
    No,
    /// Past each refusal, within the time the retry has.
    InTime,
    /// Past that time too, once each endpoint had its dial.
    On,
}

/// What a face the session adds beside the one its open dialled first is given of that open's retry
/// ([`UnicastLink::open_left`], [`UnicastLink::open_within`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpenLeft {
    retry: OpenRetry,
    until_us: u64,
    over: bool,
    behind: Behind,
}

/// What the endpoints dialled in a round state of the wait before the next
/// ([`LinkSettings::retry`]): the round comes again once the first of them is due, an endpoint
/// that states nothing being due at the session's own wait. One tried once
/// ([`PaceRule::tries_once`]) states no wait before the link is up, so it brings no round nearer.
///
/// [`LinkSettings::retry`]: crate::link_settings::LinkSettings::retry
#[cfg(feature = "link-times")]
#[derive(Debug, Clone, Copy)]
struct RoundWait {
    /// The shortest wait an endpoint states, in microseconds, `u64::MAX` while none does.
    least_us: u64,
    /// Whether an endpoint states none.
    unstated: bool,
}

/// A round of endpoints that state nothing of the wait before the next.
#[cfg(not(feature = "link-times"))]
#[derive(Debug, Clone, Copy)]
struct RoundWait;

impl RoundWait {
    /// A round whose endpoints are yet to be left ([`LinkData::leave_row`]).
    #[cfg(feature = "link-times")]
    const NEW: Self = Self {
        least_us: u64::MAX,
        unstated: false,
    };

    /// The wait after a round that left an endpoint at least, in microseconds, where the session's
    /// own is `session_us`.
    #[cfg(feature = "link-times")]
    fn over(self, session_us: u64) -> u64 {
        let least_us = self.least_us.max(LEAST_WAIT_US);
        if self.none_waits() {
            session_us.max(LEAST_WAIT_US)
        } else if self.unstated {
            least_us.min(session_us)
        } else {
            least_us
        }
    }

    #[cfg(not(feature = "link-times"))]
    const fn over(self, session_us: u64) -> u64 {
        session_us
    }

    /// Whether no endpoint left waits for another try: each was tried its one time
    /// ([`PaceRule::tries_once`]).
    #[cfg(feature = "link-times")]
    const fn none_waits(self) -> bool {
        !self.unstated && self.least_us == u64::MAX
    }
}

impl LinkData {
    /// Whether the session was told to hold the link no more ([`UnicastLink::withdraw`]).
    #[cfg(feature = "session-close-ingress")]
    fn is_withdrawn(&self) -> bool {
        self.withdrawn
    }

    /// A build without the lifecycle verbs is never told so.
    #[cfg(not(feature = "session-close-ingress"))]
    #[inline(always)]
    fn is_withdrawn(&self) -> bool {
        false
    }

    /// The endpoint dialled is left for the next: what it states of the round's wait is taken.
    #[cfg(feature = "link-times")]
    fn leave_row(&mut self) {
        let once = self.tries_row_once();
        match self.dial_retry.take() {
            _ if once => {}
            Some(pace) => {
                // Held below the mark of no wait stated (`RoundWait::none_waits`).
                let wait_us = wait_us_of(pace.wait_after(self.rounds)).min(u64::MAX - 1);
                self.round.least_us = self.round.least_us.min(wait_us);
            }
            None => self.round.unstated = true,
        }
    }

    /// Whether the endpoint dialled is tried once, by what it states over the session's pace: while
    /// the link was never up, since zenoh dials the endpoints of a session that closed again
    /// whatever their first period (`zenoh/src/net/runtime/orchestrator.rs` @
    /// `.peers_connector_retry(peers, runtime.whatami() == WhatAmI::Client)`).
    #[cfg(feature = "link-times")]
    fn tries_row_once(&self) -> bool {
        !self.has_been_up && self.dial_retry.unwrap_or(self.times.pace).tries_once()
    }

    /// The round of dials ended with no link: what its endpoints state of the wait after it.
    #[cfg(feature = "link-times")]
    fn end_round(&mut self) -> RoundWait {
        self.end_first_round();
        self.rounds = self.rounds.saturating_add(1);
        core::mem::replace(&mut self.round, RoundWait::NEW)
    }

    #[cfg(not(feature = "link-times"))]
    fn end_round(&mut self) -> RoundWait {
        self.end_first_round();
        RoundWait
    }

    /// Each endpoint had its dial of the first round: those after have what is left of the open's
    /// time.
    fn end_first_round(&mut self) {
        if self.bound == DialBound::Each {
            self.bound = DialBound::Left;
        }
    }

    /// The rounds are counted from the first again, the link that was up being lost.
    #[cfg(feature = "link-times")]
    fn restart_rounds(&mut self) {
        self.round = RoundWait::NEW;
        self.rounds = 0;
    }

    /// Whether the walk holds on the endpoint it dials: the dial role's face, before its link was
    /// ever up, of a session whose open retries and holds (`LinkTimes::holds_retried_endpoint`).
    #[cfg(feature = "carries-connect-holds-endpoint")]
    fn holds_row(&self) -> bool {
        self.times.holds
            && !self.has_been_up
            && self.role == LinkRole::Dial
            && self.times.retry != OpenRetry::Once
    }

    /// Whether the tries go on past the time the open's retry has: those of an endpoint the session
    /// goes on without, once each had its dial. The open answered without them then
    /// ([`UnicastLink::open_settled`]), or before them ([`Behind::On`]), so nobody waits for the
    /// end of that time. A session told meanwhile that it does not go on without them has it again
    /// ([`UnicastLink::end_when_unreached`]).
    fn outlasts_open(&self) -> bool {
        (self.rests_unreached || self.behind == Behind::On)
            && matches!(self.bound, DialBound::Left | DialBound::Unbound)
    }

    /// When the time the open's retry has since the open is over; never where the tries outlast it.
    fn open_end(&self) -> u64 {
        if self.outlasts_open() {
            u64::MAX
        } else {
            self.pace.until_us
        }
    }

    /// Whether the session dials its endpoints again once they all failed.
    fn redials(&self) -> bool {
        self.has_been_up && self.times.redial_us.is_some()
    }

    /// Whether the face is one added to an endpoint of a session that dials a lost endpoint
    /// again.
    fn stays_beside(&self) -> bool {
        ADDED_DIALS_AGAIN
            && matches!(self.role, LinkRole::Added { .. })
            && self.times.redial_us.is_some()
    }

    /// Whether the face stays for the next link to its node once it reached it, rather than go
    /// with its link.
    fn stays(&self) -> bool {
        !self.role.is_beside() || self.stays_beside()
    }

    /// [`Self::reopens`], `false` in a build that never sets it.
    #[inline(always)]
    fn is_reopened(&self) -> bool {
        self.reopens.first().is_some_and(|reopens| *reopens)
    }

    /// The endpoint a face that stays dials once its link was lost, or the node it stood by for is
    /// free: that of the link itself where it is opened again ([`UnicastLink::reopen`]).
    fn row_again(&self) -> usize {
        if self.is_reopened() {
            self.row
        } else if ADDED_DIALS_AGAIN {
            self.role.first_row()
        } else {
            0
        }
    }

    /// The dial under way is given up whole at `deadline_us`: keep that, and give the address it
    /// is under way to its share of the time from `now_us` to then. Nothing where the handshake has
    /// a time of its own, each address having the whole.
    fn share_time(&mut self, now_us: u64) {
        #[cfg(feature = "link-times")]
        if self.times.counts.is_from_dial() {
            self.until_us = self.deadline_us;
            let shares = u64::from(self.addresses_left).saturating_add(1);
            let left_us = self.until_us.saturating_sub(now_us);
            self.deadline_us = now_us.saturating_add(left_us.div_ceil(shares));
        }
        #[cfg(not(feature = "link-times"))]
        let _ = now_us;
    }

    /// What bounds the dials now, the first round of zenoh's dialect being bounded as each round
    /// after it: zenoh bounds its whole connect (`zenoh/src/net/runtime/orchestrator.rs` @
    /// `let res = tokio::time::timeout(timeout, async {`).
    fn dial_bound(&self) -> DialBound {
        if self.bound == DialBound::Each && self.times.counts.is_from_dial() {
            DialBound::Left
        } else {
            self.bound
        }
    }

    /// Whether each endpoint dialled past the open has the time its retry has once more: one of a
    /// session that goes on without it, and one dialled after a loss, for which nothing states another
    /// time. Not in zenoh's dialect, whose dials past its connect have its transport's own timeout
    /// (`zenoh/src/net/runtime/orchestrator.rs` @ `.open_transport_unicast(peer.clone())`).
    fn has_its_time_again(&self) -> bool {
        #[cfg(feature = "link-settings")]
        let own = self.dial_open_us.is_some();
        #[cfg(not(feature = "link-settings"))]
        let own = false;
        let again = match self.bound {
            DialBound::Left => self.outlasts_open(),
            DialBound::Unbound => self.has_been_up && !own && self.stated_attempt_us() == 0,
            DialBound::Each | DialBound::Own => false,
        };
        again && !self.times.counts.is_from_dial()
    }

    /// When the time the open's retry gives an endpoint dialled at `now_us` is over, for its dial and
    /// the handshake after it: zenoh-pico's dialect gives each endpoint of the first round the whole
    /// of it, since zenoh-pico states that it tries the locators until that time expires and tries
    /// each at least once (`vendor/zenoh-pico/docs/config.rst` @
    /// `Zenoh-Pico tries them until one succeeds or the configured timeout expires.`). A session
    /// that goes on past that time gives it to each endpoint of a later round too, and after a loss,
    /// so one that answers nothing holds the next as long as it did in the first.
    fn dial_end(&self, now_us: u64) -> u64 {
        match self.dial_bound() {
            DialBound::Each => now_us.saturating_add(self.times.retry.us()),
            _ if self.has_its_time_again() => now_us.saturating_add(self.times.retry.us()),
            DialBound::Left => self.open_end(),
            DialBound::Unbound | DialBound::Own => u64::MAX,
        }
    }

    /// When a deadline set at `now_us` of the endpoint dialled passes: never later than `until_us`,
    /// when the time its open's retry gives it is over (`Self::dial_end`).
    // Out of line: each report of a dial inlined it whole.
    #[inline(never)]
    fn deadline_from(&self, now_us: u64) -> u64 {
        let session_us = if self.has_been_up {
            self.attempt_us()
        } else {
            self.times.open_us
        };
        #[cfg(feature = "link-settings")]
        let open_us = self.dial_open_us.unwrap_or(session_us);
        #[cfg(not(feature = "link-settings"))]
        let open_us = session_us;
        let deadline_us = now_us.saturating_add(open_us);
        // The time of the endpoint's first dial, which its deadline still holds.
        let deadline_us = if self.anew.is_made() || self.asks != 0 {
            deadline_us.min(self.deadline_us)
        } else {
            deadline_us
        };
        deadline_us.min(self.until_us)
    }

    /// When the time the endpoint's first dial was given is over, while a handshake runs: past the turn
    /// of a link asked in turns ([`UnicastLink::ask_in_turns`]).
    fn whole_us(&self) -> u64 {
        if self.asks != 0 {
            self.until_us
        } else {
            self.deadline_us
        }
    }

    /// The time stated of a dial after a loss, the endpoint's own over the session's; `0` where
    /// neither states one.
    fn stated_attempt_us(&self) -> u64 {
        let attempt_us = us_of_ms(self.times.attempt.get() as u64);
        #[cfg(feature = "link-times")]
        let attempt_us = self.dial_attempt_us.unwrap_or(attempt_us);
        attempt_us
    }

    /// What a dial after a loss is given: the time stated of it, or the open's timeout.
    fn attempt_us(&self) -> u64 {
        match self.stated_attempt_us() {
            0 => self.times.open_us,
            attempt_us => attempt_us,
        }
    }

    /// The wait of the next round of a session that dials again, whose first is `first_us`, the
    /// round after it to wait that one grown by the rule. A rule of no first wait grows none, as
    /// zenoh's never does whatever the factor (`commons/zenoh-config/src/connection_retry.rs` @
    /// `if self.conf.period_init_ms == 0 {`).
    #[cfg(feature = "retry-schedule")]
    fn redial_wait_us(&mut self, first_us: u64) -> u64 {
        if !self.times.grows() || self.times.pace.tries_once() {
            return first_us;
        }
        let wait_us = self.redial_next_ms.map_or(first_us, us_of_ms);
        let wait_ms = self.redial_next_ms.or(self.times.redial_ms).unwrap_or(0);
        self.redial_next_ms = Some(self.times.pace.after(wait_ms));
        wait_us
    }

    /// The wait of the next round of a session that dials again: always the first.
    #[cfg(not(feature = "retry-schedule"))]
    fn redial_wait_us(&mut self, first_us: u64) -> u64 {
        first_us
    }
}

/// How a walk over the endpoints goes on, by where the link stands: the events that dial the next
/// endpoint, back off and end the session from there.
struct WalkEvents {
    next: UnicastLinkEvent,
    exhausted: UnicastLinkEvent,
    ended: UnicastLinkEvent,
    gone: UnicastLinkEvent,
}

const FROM_DIALING: WalkEvents = WalkEvents {
    next: UnicastLinkEvent::DialNext,
    exhausted: UnicastLinkEvent::DialExhausted,
    ended: UnicastLinkEvent::DialEnded,
    gone: UnicastLinkEvent::DialGone,
};

const FROM_HANDSHAKING: WalkEvents = WalkEvents {
    next: UnicastLinkEvent::HandshakeNext,
    exhausted: UnicastLinkEvent::HandshakeExhausted,
    ended: UnicastLinkEvent::HandshakeEnded,
    gone: UnicastLinkEvent::HandshakeGone,
};

// A stand-by holds no dial and no handshake, its own ended on the way in: past the last endpoint
// it leaves by the events a dial that failed leaves by, which end none.
const FROM_HELD: WalkEvents = WalkEvents {
    next: UnicastLinkEvent::HeldOver,
    exhausted: UnicastLinkEvent::DialExhausted,
    ended: UnicastLinkEvent::DialEnded,
    gone: UnicastLinkEvent::DialGone,
};

/// The one link of a session that holds one face, with its life's machine.
pub struct UnicastLink {
    engine: UnicastLinkMachine<LinkBinding>,
    data: LinkData,
}

impl UnicastLink {
    /// Build the link of a face of `role` of a session that dials `endpoints` endpoints under
    /// `times` in `slot`, where its owner keeps it, `Idle`, and lend it. Built in place: the machine's engine is
    /// the largest part, and a value moved into its place would be a slot of each frame it passed
    /// through. Nothing of it needs dropping: the machine holds no resource. Out of line: a face's
    /// life is built once a face, and a caller that holds the turn of the faces carries a call,
    /// not the machine's first state written in its body.
    #[inline(never)]
    pub fn init_in(
        slot: &mut MaybeUninit<Self>,
        times: LinkTimes,
        role: LinkRole,
        endpoints: usize,
    ) -> &mut Self {
        let at = slot.as_mut_ptr();
        // SAFETY: `at` points at storage for one link that holds no value. The numbers are
        // written to their field, and the machine is built in its field by `new_in_place`, which
        // writes every field of the engine; with both of its two fields written the link is
        // whole, and it is lent as such for as long as `slot` is.
        let link = unsafe {
            addr_of_mut!((*at).data).write(LinkData {
                times: TimesUs::of(times),
                role,
                endpoints,
                row: 0,
                stage: DialStage::Owed,
                deadline_us: 0,
                until_us: 0,
                #[cfg(feature = "link-times")]
                addresses_left: 0,
                has_been_up: false,
                bound: DialBound::Each,
                // What bounds the open's own from without, until its open: nothing.
                pace: RetryPace::from(OpenRetry::Endless, times.pace, 0),
                #[cfg(feature = "retry-schedule")]
                redial_next_ms: None,
                rests_unreached: false,
                behind: Behind::No,
                anew: Anew::NONE,
                asks: 0,
                rests_lost: false,
                reopens: [false; _],
                #[cfg(feature = "link-settings")]
                dial_open_us: None,
                #[cfg(feature = "link-times")]
                dial_retry: None,
                #[cfg(feature = "link-times")]
                dial_attempt_us: None,
                #[cfg(feature = "link-times")]
                round: RoundWait::NEW,
                #[cfg(feature = "link-times")]
                rounds: 0,
                #[cfg(all(
                    feature = "face-departures",
                    feature = "link-dial-walk",
                    feature = "session-unicast-accept"
                ))]
                held_after_departure: false,
                #[cfg(all(feature = "face-departures", feature = "carries-reconnect-pace"))]
                waits_after_departure: false,
                #[cfg(feature = "carries-peer-close-final")]
                peer_closed: false,
                #[cfg(feature = "carries-connect-holds-endpoint")]
                held: false,
                #[cfg(feature = "session-close-ingress")]
                reached: None,
                #[cfg(feature = "session-close-ingress")]
                withdrawn: false,
                #[cfg(all(
                    feature = "carries-reconnect-pace",
                    feature = "session-unicast-accept"
                ))]
                stood_by: None,
            });
            let engine = &mut *addr_of_mut!((*at).engine)
                .cast::<MaybeUninit<UnicastLinkMachine<LinkBinding>>>();
            UnicastLinkMachine::new_in_place(
                engine,
                UnicastLinkPolicy::new_with_checked_session_id(
                    UNICAST_LINK_SESSION_ID,
                    LinkBinding::default(),
                ),
            );
            &mut *at
        };
        // W3C SCXML 3.3: enter the initial `Idle` leaf, which asks for nothing.
        link.engine
            .initialize()
            .unwrap_or_else(|never| match never {});
        link
    }

    /// [`Self::init_in`] for an owner that keeps the link as a field of a value it moves into
    /// its place (a face's record), built in a slot of this frame and moved out whole.
    pub fn new(times: LinkTimes, role: LinkRole, endpoints: usize) -> Self {
        let mut slot = MaybeUninit::uninit();
        Self::init_in(&mut slot, times, role, endpoints);
        // SAFETY: `init_in` wrote both fields of the link in `slot`. The machine holds no
        // address of itself (its engine is built in place for the stack alone), so the link it
        // makes is whole wherever it is moved.
        unsafe { slot.assume_init() }
    }

    /// Which face of the session the link is.
    pub fn role(&self) -> LinkRole {
        self.data.role
    }

    /// Dial the endpoints again for as long as `retry` says while none has answered, in place of
    /// the retry the link was made with. Asked before the open.
    #[cfg(feature = "link-times")]
    pub fn open_for(&mut self, retry: OpenRetry) {
        self.data.times.retry = retry;
    }

    /// Have the session go on without this link when no endpoint answers its open: its life rests
    /// ([`Effects::rests`]) where it would end the session, its endpoints tried once each, and
    /// dials them again without end where its retry is bounded in time, which the open no longer
    /// waits for once each had its dial. What a session that listens and is not told to fail on its
    /// connect endpoints asks of its dial role's face, as zenoh-pico's peer whose listener opened
    /// goes on without the connect locators it did not reach
    /// (`vendor/zenoh-pico/src/transport/manager.c` @
    /// `return _Z_RES_OK;  // Let the background task handle retries until success or timeout`).
    /// Asked before the open.
    pub fn rest_when_unreached(&mut self) {
        self.data.rests_unreached = true;
    }

    /// Whether the session goes on without this link where no endpoint answers its open
    /// ([`Self::rest_when_unreached`]).
    pub fn rests_when_unreached(&self) -> bool {
        self.data.rests_unreached
    }

    /// Have each try of the open's retry that is refused, whatever for, be followed by the next at
    /// the retry's pace ([`Self::end_retry`] ends nothing): what an open that returns without its
    /// links asks. No caller is left for the refusal to answer, and an answer that reads as refused
    /// need not be the node's own fault: over a carrier that lost its OpenAck, a node sends its next
    /// message where that answer should come. The time a bounded retry has is the one the open that
    /// waits reads, each endpoint's first dial given the whole of it; past it the retry goes on
    /// without end where the session `goes_on` without the link, and ends the session where it does
    /// not. An endpoint tried once stays so. Asked before the open.
    pub fn dial_behind(&mut self, goes_on: bool) {
        self.data.behind = if goes_on { Behind::On } else { Behind::InTime };
    }

    /// Whether the open's retry goes on past a refusal ([`Self::dial_behind`]).
    pub fn dials_behind(&self) -> bool {
        self.data.behind != Behind::No
    }

    /// Have the session end with this link again where no endpoint answers its open, as a link
    /// not told to rest ([`Self::rest_when_unreached`]) does: what a session asks once the ports
    /// that let it go on without this link are gone. Whether the link still stands to carry the
    /// session: up, dialling, or waiting to dial again; `false` for one that already rested,
    /// which dials nothing more.
    pub fn end_when_unreached(&mut self) -> bool {
        self.data.rests_unreached = false;
        !matches!(self.engine.get_current_state(), UnicastLinkState::Closed)
    }

    /// Have the session go on without this link once it was up and is lost where it dials no
    /// endpoint again: its life rests ([`Effects::rests`]) where it would end the session. What a
    /// client that looked its node up asks where it does not look again after a loss, as zenoh's
    /// client stays open without the node it scouted (`zenoh/src/net/runtime/orchestrator.rs` @
    /// `pub(super) fn closed_session(session: &RuntimeSession) {`). Asked before the open.
    pub fn rest_when_lost(&mut self) {
        self.data.rests_lost = true;
    }

    /// Whether a link closed here is dialled again: one of the session's own endpoints, whether the
    /// session dials a lost link again ([`LinkTimes::redial_ms`]) or opens this one again for the
    /// ask ([`Self::reopen`]).
    pub fn is_dialled_again(&self) -> bool {
        self.data.endpoints > 0
            && matches!(self.data.role, LinkRole::Dial | LinkRole::Added { .. })
            && self.engine.get_current_state() == UnicastLinkState::Up
    }

    /// The session closes this link, which is up, to open another to the same node in its place: its
    /// endpoint is dialled again as the link ends, at once and then at the pace of the open's retry
    /// for `for_us` from `now_us`, though the session dials no lost link again. Past that time the
    /// session goes on, or ends, as it would have at the loss. Nothing for a link the session did not
    /// dial, whose peer dials it, and for one the session dials again whatever ended it.
    pub fn reopen(&mut self, now_us: u64, for_us: u64) {
        if crate::sn::GAPS_ARE_REACTED_TO && !self.data.redials() && self.is_dialled_again() {
            self.data.reopens = [true; _];
            self.data.pace = RetryPace::from(
                OpenRetry::For {
                    ms: for_us.div_ceil(1000),
                },
                self.data.times.pace,
                now_us,
            );
        }
    }

    /// Have the open's retry pace this link's tries alone, and give each dial the open's timeout
    /// whatever is left of the retry: what a group's face asks, whose join the program's stack
    /// answers in its own time, as zenoh-pico's open of a group waits on its socket's join. Asked
    /// before the open.
    pub fn own_dial_time(&mut self) {
        self.data.bound = DialBound::Own;
    }

    /// The peer ended the link that is up with a Close: where the session's `peer-close-is-final`
    /// holds, its endpoint is dialled no more once the end is told (`Reconnect::after_peer_close`).
    /// Told by the owner before the end, as it reads both off the link.
    pub fn closed_by_peer(&mut self) {
        #[cfg(feature = "carries-peer-close-final")]
        {
            self.data.peer_closed = true;
        }
    }

    /// The link came up to the node `node`, which a lifecycle verb names it by from then on, after
    /// the link is lost too ([`Self::withdraw`]).
    #[cfg(feature = "session-close-ingress")]
    pub fn reached_node(&mut self, node: crate::locator_directory::DirectoryZid) {
        self.data.reached = Some(node);
    }

    /// The node the link reaches, or last reached; `None` for one that was never up.
    #[cfg(feature = "session-close-ingress")]
    pub fn last_node(&self) -> Option<&crate::locator_directory::DirectoryZid> {
        self.data.reached.as_ref()
    }

    /// Whether the link is of a face added to one of the session's endpoints
    /// ([`LinkRole::Added`]) that stays once its node was reached, as the session dials a lost
    /// endpoint again: it stands by while another face holds its node and dials its endpoint once
    /// none does, as zenoh dials again each configured endpoint of a session that closed, and that
    /// one alone (`zenoh/src/net/runtime/orchestrator.rs` @
    /// `peers.retain(|p| endpoints.contains(p));`). Never in a build that paces no redial past its
    /// mode's: zenoh-pico's peer dials no lost peer again
    /// (`vendor/zenoh-pico/src/transport/unicast/rx.c` @
    /// `// Peer will be dropped thanks to the error`).
    #[inline(always)]
    pub fn stays_beside(&self) -> bool {
        self.data.stays_beside()
    }

    /// The face stands by for `node`, which another face holds, a link having reached it where
    /// `reached`: what the owner reads its stand-by from ([`Self::stood_by`]). Nothing for a face
    /// that does not stay ([`Self::stays_beside`]), and the dial role's is its owner's to keep.
    pub fn stand_by(&mut self, node: SessionZid, reached: bool) {
        #[cfg(all(feature = "carries-reconnect-pace", feature = "session-unicast-accept"))]
        if self.data.stays_beside() {
            self.data.stood_by = Some((node, reached));
        }
        #[cfg(not(all(feature = "carries-reconnect-pace", feature = "session-unicast-accept")))]
        let _ = (node, reached);
    }

    /// The node the face last stood by for, and whether a link reached it ([`Self::stand_by`]).
    pub fn stood_by(&self) -> Option<(SessionZid, bool)> {
        #[cfg(all(feature = "carries-reconnect-pace", feature = "session-unicast-accept"))]
        {
            self.data.stood_by
        }
        #[cfg(not(all(feature = "carries-reconnect-pace", feature = "session-unicast-accept")))]
        {
            None
        }
    }

    /// Hold the link no more, as a lifecycle `close` takes its node out of what the session holds
    /// (`docs/session-lifecycle-intent.md`, D6): its endpoints are dialled no further, and a dial,
    /// a handshake or a wait under way is let go of at the next look. A link that is up stands until
    /// it is ended, and is dialled no more after. The session goes on without it, whatever it would
    /// have come to unasked: the life of a face that stays rests ([`Effects::rests`]), and any other
    /// face goes.
    #[cfg(feature = "session-close-ingress")]
    pub fn withdraw(&mut self) {
        self.data.withdrawn = true;
    }

    /// Where the link stands, as the state a reader is shown of the machine that works to hold a
    /// peer: `Idle` for one the session holds no more.
    #[cfg(feature = "session-close-ingress")]
    pub fn connection_state(&self) -> crate::peer_connection::PeerConnectionState {
        use crate::peer_connection::PeerConnectionState as State;
        if self.data.withdrawn {
            return State::Idle;
        }
        match self.phase() {
            LinkPhase::Idle | LinkPhase::Closed => State::Idle,
            LinkPhase::Dialing { .. } | LinkPhase::Handshaking { .. } => State::Connecting,
            // A link that stands by does so for another face's session with its node.
            LinkPhase::Up | LinkPhase::Held => State::Established,
            LinkPhase::Backoff { .. } => State::Backoff,
            #[cfg(feature = "face-departures")]
            LinkPhase::Departing => State::Backoff,
        }
    }

    /// The event a link the session holds no more ([`Self::withdraw`]) comes to at a look, by where
    /// it stands: what is under way let go of. `None` for one still held, for one that is up, whose
    /// end `Self::lost` judges, and for a dial whose report the owner makes now, whose walk ends
    /// there (`Self::walk`). `gave_up` as for `Self::dialing`.
    #[cfg(feature = "session-close-ingress")]
    fn let_go_withdrawn(
        &mut self,
        input: LinkInput,
        gave_up: &mut bool,
    ) -> Option<UnicastLinkEvent> {
        if !self.data.withdrawn {
            return None;
        }
        // The machine leaves a wait, and a departure, by a dial alone: that dial is not made, and
        // the walk ends where one refused does.
        let past_dial = |link: &mut Self, event| {
            link.engine.process_event(event);
            let _ = link.engine.policy().actions().duties.take();
            Some(FROM_DIALING.gone)
        };
        match self.engine.get_current_state() {
            UnicastLinkState::Dialing
                if self.data.stage == DialStage::Pending
                    && !matches!(input, LinkInput::DialMade | LinkInput::DialRefused) =>
            {
                *gave_up = true;
                Some(FROM_DIALING.gone)
            }
            UnicastLinkState::Handshaking => Some(FROM_HANDSHAKING.gone),
            UnicastLinkState::Held => Some(FROM_HELD.gone),
            UnicastLinkState::Backoff => past_dial(self, UnicastLinkEvent::BackoffOver),
            #[cfg(feature = "face-departures")]
            UnicastLinkState::Departing if matches!(input, LinkInput::DepartureTold) => {
                past_dial(self, UnicastLinkEvent::DepartureTold)
            }
            _ => None,
        }
    }

    /// Have the walk go over the first `rows` of the session's endpoints from its next step on:
    /// what a dial role whose endpoints a lookup writes asks each time the lookup wrote them, so
    /// the walk dials where the node it found answered and no row past those. The row dialled now
    /// keeps its place, and its dial under way, which was the lookup, is owed a report again: the
    /// dial the owner begins there in the lookup's place is given the open's timeout from its
    /// report, not what is left of the lookup's.
    pub fn walk_over(&mut self, rows: usize) {
        self.data.endpoints = rows;
        self.data.bound = DialBound::Unbound;
        // The lookup is no host's address, and the dial begun in its place tells its own.
        #[cfg(feature = "link-times")]
        {
            self.data.addresses_left = 0;
        }
        if self.dial_under_way() {
            self.data.stage = DialStage::Owed;
        }
    }

    /// Have the dial under way given up at `deadline_us` rather than the open's timeout from its
    /// report: a dial that is a lookup runs for the lookup's budget, as zenoh-pico's open scouts
    /// for its scouting timeout before it opens (`vendor/zenoh-pico/src/net/session.c` @
    /// `_z_hello_slist_t *hellos = _z_scout_inner(what, *zid, &mcast_locator, timeout, true);`).
    /// Nothing for a link with no dial under way.
    pub fn hold_dial_until(&mut self, deadline_us: u64) {
        if self.dial_under_way() {
            self.data.deadline_us = deadline_us;
            self.data.share_time(0);
        }
    }

    /// When the dial under way is given up, for the owner of a dial that has another address to
    /// pass to by then; `None` for a link with no dial under way.
    pub fn dial_deadline(&self) -> Option<u64> {
        self.dial_under_way().then_some(self.data.deadline_us)
    }

    /// The host of the dial just begun, or passed to its next address, has `left` addresses past
    /// that one. Where the open's time counts from the dial, the addresses share it: each is given
    /// an even part of what is left as it is begun, and the last all of it, so an address that
    /// answers nothing neither keeps the dial from the next nor lengthens the open, which zenoh
    /// bounds whole (`io/zenoh-transport/src/unicast/manager.rs` @
    /// `tokio::time::timeout(self.config.unicast.open_timeout, async {`).
    #[cfg(feature = "link-times")]
    pub fn dial_addresses(&mut self, left: usize) {
        self.data.addresses_left = u8::try_from(left).unwrap_or(u8::MAX);
    }

    /// The dial under way passed at `now_us` to another address of the host it dials, which is
    /// given its share of what is left of the open's time ([`Self::dial_addresses`]), or, where
    /// the handshake has a time of its own, the open's timeout again, as the first was. Nothing
    /// for a link with no dial under way.
    pub fn dial_passed(&mut self, now_us: u64) {
        if self.dial_under_way() {
            if self.data.times.counts.is_from_dial() {
                self.data.deadline_us = self.data.until_us;
            } else {
                self.data.deadline_us = self.data.deadline_from(now_us);
            }
            self.data.share_time(now_us);
        }
    }

    /// Give the dial owed now, and the handshake after it, the bound `times` names from the dial's
    /// report in place of the open's timeout, or the open's timeout where it names none: the bound
    /// the endpoint dialled states apart from the session's (`link-settings`), as zenoh holds the
    /// whole open of a link to the one bound its transport states
    /// (`io/zenoh-transport/src/unicast/manager.rs` @
    /// `tokio::time::timeout(self.config.unicast.open_timeout, async {`). Nothing for a link that
    /// owes no report of a dial; each dial the walk asks for starts from the open's timeout again.
    /// The waits `times` names are read once the endpoint is left with no link
    /// (`LinkData::leave_row`).
    ///
    /// Whether the dial is not to be made, the endpoint having been given its one try
    /// (`PaceRule::tries_once`) in a round before: its owner reports it refused, and the walk goes
    /// on.
    #[cfg(feature = "link-settings")]
    pub fn bound_dial(&mut self, times: LifeTimes) -> bool {
        if self.data.stage == DialStage::Owed {
            self.data.dial_open_us = times.handshake_ms.map(us_of_ms);
            #[cfg(feature = "link-times")]
            {
                self.data.dial_retry = times
                    .retry
                    .states()
                    .then(|| self.data.times.pace.over(times.retry));
                self.data.dial_attempt_us = times.attempt_ms.map(us_of_ms);
            }
        }
        #[cfg(feature = "link-times")]
        let spent = self.data.rounds > 0 && self.data.tries_row_once();
        #[cfg(not(feature = "link-times"))]
        let spent = false;
        spent
    }

    /// How many of the session's endpoints the walk that came to the link that is up, or to the
    /// node another face holds, dialled: those before the one it settled on, or every one where a
    /// round had ended before.
    #[cfg(feature = "link-times")]
    pub fn rows_walked(&self) -> usize {
        if self.data.rounds > 0 {
            self.data.endpoints
        } else {
            self.data.row
        }
    }

    /// Whether a dial is under way: asked for, reported pending, and not answered yet.
    fn dial_under_way(&self) -> bool {
        self.data.stage == DialStage::Pending
            && matches!(self.engine.get_current_state(), UnicastLinkState::Dialing)
    }

    /// Whether an open that waits for this link waits no more: its link up, or standing by while
    /// another face holds its node; and for a link the session goes on without
    /// ([`Self::rest_when_unreached`]), past its open's first walk, resting or waiting to dial
    /// again, as zenoh-pico's peer open returns once each connect locator was tried and leaves the
    /// rest to its background task.
    pub fn open_settled(&self) -> bool {
        match self.engine.get_current_state() {
            UnicastLinkState::Up | UnicastLinkState::Held => true,
            UnicastLinkState::Backoff | UnicastLinkState::Closed => {
                self.data.rests_unreached && !self.data.has_been_up
            }
            _ => false,
        }
    }

    /// Whether an open that waits for a link past its first walk, whatever the session goes on
    /// without, waits for this one still: one that was never up, opened or waiting for its next
    /// try. Not while its dial is under way, where what answers it is not the open's to bring.
    pub fn opens(&self) -> bool {
        !self.data.has_been_up
            && match self.engine.get_current_state() {
                UnicastLinkState::Idle
                | UnicastLinkState::Handshaking
                | UnicastLinkState::Backoff => true,
                UnicastLinkState::Dialing => self.data.stage != DialStage::Pending,
                _ => false,
            }
    }

    /// Whether the link is one of the session's own endpoints that it dials, or is to dial again, and
    /// that never came up. Not one lost since, one given up, nor one the session dials for a node named
    /// apart from its endpoints or accepted on a port.
    pub fn is_ahead(&self) -> bool {
        matches!(self.data.role, LinkRole::Dial | LinkRole::Added { .. })
            && !self.data.has_been_up
            && matches!(
                self.engine.get_current_state(),
                UnicastLinkState::Dialing
                    | UnicastLinkState::Handshaking
                    | UnicastLinkState::Backoff
            )
    }

    /// What the faces the session adds once this one is up are given of its open's retry
    /// ([`Self::open_within`]), as zenoh-pico gives the peers it adds what its first walk left
    /// (`vendor/zenoh-pico/src/net/session.c` @
    /// `pending_peers._timeout_ms = remaining_timeout_ms;`).
    pub fn open_left(&self) -> OpenLeft {
        OpenLeft {
            retry: self.data.times.retry,
            until_us: self.data.pace.until_us,
            over: self.data.pace.over,
            behind: self.data.behind,
        }
    }

    /// Have the link's open be part of the one another link's `left` is of: its retry over when
    /// that one's is, whatever its first dial, which has the whole time any endpoint has, takes past
    /// it. `goes_on` where the session's open does not fail for this endpoint: once it had that dial
    /// it is dialled again without end, as one the session goes on without is
    /// ([`Self::rest_when_unreached`]), and stays tried once where the retry is of one try. Asked
    /// before the open.
    pub fn open_within(&mut self, left: OpenLeft, goes_on: bool) {
        self.data.times.retry = left.retry;
        self.data.pace.until_us = left.until_us;
        self.data.pace.over = left.over;
        self.data.behind = match left.behind {
            Behind::On if !goes_on => Behind::InTime,
            behind => behind,
        };
        self.data.rests_unreached = goes_on && !left.over;
    }

    /// End the open's retry, where a dial was refused for a reason no retry answers
    /// ([`Refusal::retries`]): the walk under way dials the endpoints left of it once each and
    /// waits out no retry past the last, as zenoh-pico's open tries no locator again once one met
    /// such an error and answers with it
    /// (`vendor/zenoh-pico/src/net/session.c` @ `last_non_retryable_ret = ret;`). Told
    /// by the engine that kept the refusal, before the refused dial is told; a link that was up
    /// redials as it does after any walk, which no retry of the open paces. Whether it ended it: a
    /// link of an open that waits for none keeps its retry ([`Self::dial_behind`]).
    pub fn end_retry(&mut self) -> bool {
        if self.dials_behind() {
            return false;
        }
        self.data.pace.end();
        true
    }

    /// Dial the endpoint whose handshake runs anew as that handshake ends, within the time its first
    /// dial was given: what an open that waits for the link asks where the node would answer its next
    /// dial otherwise (`HandshakeLoss::answers_anew`): its OpenAck was lost, or it held a session with
    /// this end's address, which the Close of the handshake ended. At once the first time, and after
    /// a wait that grows each time after ([`Anew::wait_us`]), as often as that time holds. But a node
    /// whose link went with a Close of this try alone (`closed`) is dialled when the turn under way is over
    /// ([`Self::ask_in_turns`]), as one that answered nothing is, while a turn comes after it, and in the
    /// last after a wait each time, the first among them: it may close the next as well. Told by the
    /// engine that kept the refusal, before the end is told. Whether it does at `now_us`: of a link that
    /// was never up, and not of one no open waits for, which its retry dials again
    /// ([`Self::dial_behind`]).
    ///
    /// By a link of its own, and not by the OpenSyn sent again on the one it has: a node that opened
    /// passes over an OpenSyn (`io/zenoh-transport/src/unicast/universal/rx.rs` @
    /// `"Transport: {}. Message handling`), so no OpenAck would come of it.
    pub fn dial_anew(&mut self, now_us: u64, closed: bool) -> bool {
        let whole_us = self.data.whole_us();
        let in_turn = closed && self.data.deadline_us < whole_us;
        let anew = if closed && !in_turn {
            self.data.anew.past_first()
        } else {
            self.data.anew
        };
        let dials = !self.dials_behind()
            && (in_turn || now_us.saturating_add(anew.wait_us()) < whole_us)
            && !self.data.has_been_up
            && matches!(self.data.role, LinkRole::Dial | LinkRole::Added { .. })
            && self.engine.get_current_state() == UnicastLinkState::Handshaking;
        if dials {
            self.data.anew = anew.owed(in_turn);
        }
        dials
    }

    /// The link the last dial made, whose handshake begins at `now_us`, is over a network that may
    /// lose what either end sends with nothing told to either: where its answers have not all come
    /// within its turn ([`FIRST_ASK_US`]), the endpoint is dialled again, over and over within the
    /// time its first dial was given. Told once the dial is reported made and before
    /// [`LinkInput::HandshakeBegun`]; nothing for a link that was taken.
    ///
    /// Asked over a link of its own, and not by the same message sent again on the one it has: a node
    /// that took the first and whose answer was lost, or is on its way yet, waits for the next
    /// message of the handshake there and ends the link on any other
    /// (`io/zenoh-transport/src/unicast/establishment/accept.rs` @
    /// `"Received invalid message instead of an OpenSyn on {}: {:?}",`), so a message sent twice
    /// would end a handshake that lost none.
    pub fn ask_in_turns(&mut self, now_us: u64) {
        if self.data.stage == DialStage::Made
            && self.engine.get_current_state() == UnicastLinkState::Dialing
        {
            let turn_us = FIRST_ASK_US << self.data.asks.min(ASK_GROWTH);
            self.data.asks = self.data.asks.saturating_add(1);
            self.data.until_us = self.data.deadline_us;
            self.data.deadline_us = now_us.saturating_add(turn_us).min(self.data.until_us);
        }
    }

    /// The row of the endpoint the link dials, or whose link's handshake runs: what names the
    /// endpoint of a dial under way or of the link it made, so the owner keeps no copy of it
    /// beside the dial. Row 0 for a taken face, which dials none of the session's endpoints.
    /// Read while the link is `Dialing` or `Handshaking`; elsewhere it is the last row walked.
    pub fn endpoint_row(&self) -> usize {
        self.data.row
    }

    /// Whether the link runs the handshake of a link taken off a port: what a census of the
    /// session's faces counts ([`LifeCensus`]), as the session takes no more links off its ports
    /// past as many handshakes of them as it admits. A handshake the session dialled holds no
    /// port, as zenoh-pico's accept task stops only for the link it took
    /// (`vendor/zenoh-pico/src/transport/unicast/accept.c` @
    /// `ret = _z_unicast_handshake_listen(&param, ztu->_common._link,`) while its open dials its
    /// peers on the open's own thread (`vendor/zenoh-pico/src/transport/manager.c` @
    /// `ret = _z_unicast_open_peer(&tp_param, zt->_transport._unicast._common._link, session_id, _Z_PEER_OP_OPEN,`):
    /// two nodes that dial each other at once would otherwise each hold the other's InitSyn
    /// unread until the dial's deadline.
    fn counts_as_handshake(&self) -> bool {
        self.data.role == LinkRole::Taken
            && matches!(
                self.engine.get_current_state(),
                UnicastLinkState::Handshaking
            )
    }

    /// Where the link stands.
    pub fn phase(&self) -> LinkPhase {
        let data = &self.data;
        match self.engine.get_current_state() {
            UnicastLinkState::Idle => LinkPhase::Idle,
            UnicastLinkState::Dialing => LinkPhase::Dialing { row: data.row },
            UnicastLinkState::Handshaking => LinkPhase::Handshaking {
                row: data.row,
                deadline_us: data.deadline_us,
            },
            UnicastLinkState::Up => LinkPhase::Up,
            UnicastLinkState::Backoff => LinkPhase::Backoff {
                until_us: data.until_us,
            },
            UnicastLinkState::Held => LinkPhase::Held,
            #[cfg(feature = "face-departures")]
            UnicastLinkState::Departing => LinkPhase::Departing,
            UnicastLinkState::Closed => LinkPhase::Closed,
        }
    }

    /// The endpoint row of the dial the link asked for and its owner has not answered yet: one the
    /// owner left unbegun, told nothing of it, to begin at a later look. `None` where no dial is
    /// owed an answer.
    pub fn owed_dial(&self) -> Option<usize> {
        (matches!(self.engine.get_current_state(), UnicastLinkState::Dialing)
            && self.data.stage == DialStage::Owed)
            .then_some(self.data.row)
    }

    /// Whether the link is owed the input that opens it: idle, and the link of a face added to one
    /// of the session's endpoints ([`LinkRole::Added`]), or the dial role's while the session's
    /// open runs (`opens`). A taken face's is taken, and an attached face's opened by its dial,
    /// neither so.
    pub fn owes_open(&self, opens: bool) -> bool {
        matches!(self.engine.get_current_state(), UnicastLinkState::Idle)
            && match self.data.role {
                LinkRole::Added { .. } => true,
                LinkRole::Dial => opens,
                LinkRole::Taken | LinkRole::Attached => false,
            }
    }

    /// When the owner is next to look at the link though it brings no input, `now_us` being
    /// the time now: at once while a dial or a handshake it asked for is owed a report, at the
    /// next look of a dial under way or its deadline when that is sooner, at a handshake's
    /// deadline, at the end of a wait, and at the next look of a departure not told yet, asked as
    /// often as a dial under way. `None` for a link that is up, idle, standing by or closed,
    /// which only an input moves on.
    pub fn wake_at(&self, now_us: u64) -> Option<u64> {
        let data = &self.data;
        #[cfg(feature = "session-close-ingress")]
        if data.withdrawn
            && matches!(
                self.engine.get_current_state(),
                UnicastLinkState::Dialing
                    | UnicastLinkState::Handshaking
                    | UnicastLinkState::Backoff
                    | UnicastLinkState::Held
            )
        {
            return Some(now_us);
        }
        match self.engine.get_current_state() {
            UnicastLinkState::Dialing => match data.stage {
                DialStage::Owed | DialStage::Made => Some(now_us),
                DialStage::Pending => Some(
                    now_us
                        .saturating_add(data.times.dial_look_us)
                        .min(data.deadline_us),
                ),
            },
            UnicastLinkState::Handshaking => Some(data.deadline_us),
            UnicastLinkState::Backoff => Some(data.until_us),
            // A departure is told by a hand-out of another thread or after this step, neither of
            // which looks at the life, so the life asks after it.
            #[cfg(feature = "face-departures")]
            UnicastLinkState::Departing => Some(now_us.saturating_add(data.times.dial_look_us)),
            UnicastLinkState::Idle
            | UnicastLinkState::Up
            | UnicastLinkState::Held
            | UnicastLinkState::Closed => None,
        }
    }

    /// Whether the link comes up once its handshake completes ([`LinkInput::Established`]): it is in
    /// that handshake, and is not one the session holds no more, which a look lets go of.
    pub fn awaits_handshake(&self) -> bool {
        #[cfg(feature = "session-close-ingress")]
        if self.data.withdrawn {
            return false;
        }
        matches!(
            self.engine.get_current_state(),
            UnicastLinkState::Handshaking
        )
    }

    /// What a look at the link its owner holds reads for the life at `now_us`, given the link's
    /// two facts of its I/O: `established`, asked of a link in its handshake alone and before
    /// its end, so a handshake that completed reads established even when its link ended after;
    /// and `ended` (its pump ended or was asked to), asked of every link. A handshake is over
    /// once its link ended or its deadline passed. The one reading of a link every owner makes,
    /// so no owner reads the life's phase to make its input; inlined into each, so a look of an
    /// up link reads the machine's state and the end alone.
    #[inline]
    pub fn read_link(
        &self,
        now_us: u64,
        established: impl FnOnce() -> bool,
        ended: impl FnOnce() -> bool,
    ) -> LinkRead {
        let handshake = matches!(
            self.engine.get_current_state(),
            UnicastLinkState::Handshaking
        );
        if handshake && established() {
            return LinkRead {
                input: LinkInput::Established,
                over: false,
            };
        }
        let ended = ended();
        LinkRead {
            input: if ended {
                LinkInput::Ended
            } else {
                LinkInput::Tick
            },
            over: handshake && (ended || now_us >= self.data.deadline_us),
        }
    }

    /// What a look at a face whose link is not held reads for the life: while the life waits for
    /// the departure of its lost link to be told (`Departing`), [`LinkInput::DepartureTold`]
    /// once `owes` (whether the face's place holds that departure untold) says it is told, and
    /// [`LinkInput::Tick`] otherwise; `owes` is asked of that life alone.
    #[cfg(feature = "face-departures")]
    #[inline]
    pub fn read_departure(&self, owes: impl FnOnce() -> bool) -> LinkInput {
        if matches!(self.engine.get_current_state(), UnicastLinkState::Departing) && !owes() {
            LinkInput::DepartureTold
        } else {
            LinkInput::Tick
        }
    }

    /// What `input`, reported at `now_us`, comes to: the link moves on, and the owner is told
    /// what to do. An input the link has no use for where it stands moves nothing.
    // Never inlined: an engine tells its lives through one call that reads each life's standing
    // on either side of this body (`FaceLife::input`), and this body inlined there makes a larger
    // image than one shared copy and a call.
    #[inline(never)]
    pub fn input(&mut self, input: LinkInput, now_us: u64) -> Effects {
        // Read before the input moves the link: the endpoint whose dial or handshake it ends.
        let from = self.data.row;
        let mut gave_up_dial = false;
        // A close is raised as every other input is, so the machine's event is pushed and its turn
        // run from the one call below.
        #[cfg(feature = "session-close-ingress")]
        let withdrawn = match input {
            LinkInput::Close => None,
            _ => self.let_go_withdrawn(input, &mut gave_up_dial),
        };
        #[cfg(not(feature = "session-close-ingress"))]
        let withdrawn = None;
        let event = if matches!(input, LinkInput::Close) {
            Some(UnicastLinkEvent::LinkClose)
        } else if withdrawn.is_some() {
            withdrawn
        } else {
            match self.engine.get_current_state() {
                UnicastLinkState::Idle => match input {
                    LinkInput::Open => self.walk_from_idle(now_us),
                    LinkInput::Taken => {
                        self.data.row = 0;
                        // The session's machine bounds an accepted handshake, from its first
                        // turn on (`SessionTimeouts::accepting_inactivity_ms`): counted here from
                        // when the link was taken, a read that came late would be told as a
                        // peer that said nothing.
                        self.data.deadline_us = u64::MAX;
                        Some(UnicastLinkEvent::LinkTaken)
                    }
                    _ => None,
                },
                UnicastLinkState::Dialing => self.dialing(input, now_us, &mut gave_up_dial),
                UnicastLinkState::Handshaking => match input {
                    LinkInput::Established => {
                        self.data.has_been_up = true;
                        self.data.bound = DialBound::Unbound;
                        self.data.reopens = [false; _];
                        #[cfg(feature = "carries-peer-close-final")]
                        {
                            self.data.peer_closed = false;
                        }
                        // An outage's waits grow from the first again once a link is up.
                        #[cfg(feature = "retry-schedule")]
                        {
                            self.data.redial_next_ms = None;
                        }
                        Some(UnicastLinkEvent::HandshakeDone)
                    }
                    LinkInput::Ended if self.data.anew.is_owed() => {
                        let dials_at = if self.data.anew.waits_for_turn() {
                            self.data.deadline_us
                        } else {
                            now_us.saturating_add(self.data.anew.wait_us())
                        };
                        self.data.deadline_us = self.data.whole_us();
                        Some(if dials_at <= now_us {
                            self.dial_again()
                        } else {
                            // Past the wait the machine leaves `Backoff` by the dial.
                            self.data.until_us = dials_at;
                            FROM_HANDSHAKING.exhausted
                        })
                    }
                    LinkInput::Ended => Some(self.walk_on(now_us, &FROM_HANDSHAKING)),
                    LinkInput::HeldElsewhere => Some(if self.data.stays() {
                        UnicastLinkEvent::HandshakeHeld
                    } else {
                        UnicastLinkEvent::HandshakeGone
                    }),
                    _ if now_us >= self.data.deadline_us => {
                        Some(if now_us < self.data.whole_us() {
                            self.data.deadline_us = self.data.whole_us();
                            self.dial_again()
                        } else {
                            self.walk_on(now_us, &FROM_HANDSHAKING)
                        })
                    }
                    _ => None,
                },
                UnicastLinkState::Up => match input {
                    LinkInput::Ended => Some(self.lost(
                        #[cfg(all(
                            feature = "carries-reconnect-pace",
                            not(feature = "face-departures")
                        ))]
                        now_us,
                    )),
                    // Only a session that takes faces beside the dial role's has another face
                    // to hold the dial role's node.
                    #[cfg(all(feature = "link-dial-walk", feature = "session-unicast-accept"))]
                    LinkInput::HeldElsewhere => Some(self.held_up(
                        #[cfg(all(
                            feature = "carries-reconnect-pace",
                            not(feature = "face-departures")
                        ))]
                        now_us,
                    )),
                    _ => None,
                },
                UnicastLinkState::Backoff
                    if self.data.anew.is_owed() && now_us >= self.data.until_us =>
                {
                    self.dial_again();
                    Some(UnicastLinkEvent::BackoffOver)
                }
                UnicastLinkState::Backoff if now_us >= self.data.until_us => {
                    // The hold's wait over, the endpoint held is dialled again.
                    #[cfg(feature = "carries-connect-holds-endpoint")]
                    let held = core::mem::take(&mut self.data.held);
                    #[cfg(not(feature = "carries-connect-holds-endpoint"))]
                    let held = false;
                    let row = if held || self.data.is_reopened() {
                        self.data.row
                    } else {
                        self.data.role.first_row()
                    };
                    self.dial_row(row);
                    #[cfg(feature = "retry-schedule")]
                    if !self.data.has_been_up
                        && !self.data.outlasts_open()
                        && !self.data.pace.tries_at(now_us)
                    {
                        // The machine leaves a wait by a dial alone: that dial is not made, and
                        // the walk ends where one refused past the retry's time does.
                        self.engine.process_event(UnicastLinkEvent::BackoffOver);
                        let _ = self.engine.policy().actions().duties.take();
                        Some(self.walk(usize::MAX, now_us, &FROM_DIALING))
                    } else {
                        Some(UnicastLinkEvent::BackoffOver)
                    }
                    #[cfg(not(feature = "retry-schedule"))]
                    Some(UnicastLinkEvent::BackoffOver)
                }
                UnicastLinkState::Held => match input {
                    LinkInput::NodeFree => {
                        // The session the link was dialled for stood and ended, on whichever
                        // link: its endpoint is dialled as a lost one is, past the open's retry.
                        #[cfg(feature = "carries-reconnect-pace")]
                        if self.data.times.redial_us.is_some() {
                            self.data.has_been_up = true;
                            self.data.bound = DialBound::Unbound;
                        }
                        self.dial_row(self.data.row_again());
                        Some(UnicastLinkEvent::HeldOver)
                    }
                    // Dialled from the first endpoint at once, a node that cuts each handshake
                    // would be dialled as often as it cuts, at no pace and past the open's retry.
                    LinkInput::NodeUnreached => Some(self.walk_on(now_us, &FROM_HELD)),
                    _ => None,
                },
                #[cfg(feature = "face-departures")]
                UnicastLinkState::Departing => match input {
                    #[cfg(all(feature = "link-dial-walk", feature = "session-unicast-accept"))]
                    LinkInput::DepartureTold
                        if core::mem::take(&mut self.data.held_after_departure) =>
                    {
                        Some(UnicastLinkEvent::DepartureHeld)
                    }
                    // The wait of a session that waits before its first dial after a loss is
                    // counted from the departure, so the next arrival still comes after it.
                    #[cfg(feature = "carries-reconnect-pace")]
                    LinkInput::DepartureTold
                        if core::mem::take(&mut self.data.waits_after_departure) =>
                    {
                        self.data.until_us = now_us.saturating_add(self.data.until_us);
                        Some(UnicastLinkEvent::DepartureWaits)
                    }
                    LinkInput::DepartureTold => {
                        self.dial_row(self.data.row_again());
                        Some(UnicastLinkEvent::DepartureTold)
                    }
                    _ => None,
                },
                UnicastLinkState::Backoff | UnicastLinkState::Closed => None,
            }
        };
        match event {
            Some(event) => self.drive(event, from, gave_up_dial),
            None => Effects::default(),
        }
    }

    /// What `input` comes to while an endpoint is being dialled; `gave_up` is set when the dial
    /// under way is given up at its deadline, unanswered.
    fn dialing(
        &mut self,
        input: LinkInput,
        now_us: u64,
        gave_up: &mut bool,
    ) -> Option<UnicastLinkEvent> {
        let stage = self.data.stage;
        match input {
            LinkInput::DialPending | LinkInput::DialMade
                if stage == DialStage::Owed
                    || matches!(input, LinkInput::DialMade) && stage == DialStage::Pending =>
            {
                if stage == DialStage::Owed {
                    self.data.until_us = self.data.dial_end(now_us);
                }
                // Of a dial answered at once the two are one instant.
                self.data.deadline_us =
                    if stage == DialStage::Pending && self.data.times.counts.is_from_dial() {
                        self.data.until_us
                    } else {
                        self.data.deadline_from(now_us)
                    };
                if matches!(input, LinkInput::DialMade) {
                    self.data.stage = DialStage::Made;
                    Some(UnicastLinkEvent::DialMade)
                } else {
                    self.data.share_time(now_us);
                    self.data.stage = DialStage::Pending;
                    None
                }
            }
            LinkInput::HandshakeBegun if stage == DialStage::Made => {
                Some(UnicastLinkEvent::HandshakeBegun)
            }
            LinkInput::DialRefused if stage != DialStage::Made => {
                Some(self.walk_on(now_us, &FROM_DIALING))
            }
            LinkInput::HandshakeRefused(why) if stage == DialStage::Made => Some(match why {
                Refused::Endpoint => self.walk_on(now_us, &FROM_DIALING),
                Refused::Task => self.walk(self.data.endpoints, now_us, &FROM_DIALING),
                Refused::Fatal => UnicastLinkEvent::DialEnded,
            }),
            _ if stage == DialStage::Pending && now_us >= self.data.deadline_us => {
                *gave_up = true;
                Some(self.walk_on(now_us, &FROM_DIALING))
            }
            _ => None,
        }
    }

    /// The event the session's open at `now_us` comes to: the first endpoint dialled, its retry
    /// counted from then, or the session ended when it has none.
    fn walk_from_idle(&mut self, now_us: u64) -> Option<UnicastLinkEvent> {
        if self.data.endpoints == 0 {
            return Some(UnicastLinkEvent::DialEnded);
        }
        let mut pace = RetryPace::from(self.data.times.retry, self.data.times.pace, now_us);
        // A face beside the first has the end of that one's (`Self::open_within`).
        pace.until_us = pace.until_us.min(self.data.pace.until_us);
        pace.over |= self.data.pace.over;
        self.data.pace = pace;
        self.dial_row(self.data.role.first_row());
        Some(UnicastLinkEvent::LinkOpen)
    }

    /// The event that takes the walk over the endpoints on to `row` at `now_us`, by `from`:
    /// that endpoint dialled while there is one, and, past the first round
    /// (`LinkData::dial_bound`), while the open's retry has time; past the last, before the link was ever up, a wait of the open's retry while it lasts; then a wait counted
    /// from `now_us` when the session dials again, and its end otherwise, or the life's rest where
    /// the session goes on without it. A taken face walks nowhere: it goes; an added one goes once
    /// its retry is over, and waits as the session's own does where it stays.
    // Out of line: `Self::walk_on` and a dial refused for its task each inlined the walk whole.
    #[inline(never)]
    fn walk(&mut self, row: usize, now_us: u64, from: &WalkEvents) -> UnicastLinkEvent {
        let role = self.data.role;
        if self.data.is_withdrawn() || matches!(role, LinkRole::Taken | LinkRole::Attached) {
            return from.gone;
        }
        // The walk on past the endpoint dialled, not a walk sent past the last: alone held, and
        // alone the end of a round in which each endpoint had its dial.
        #[cfg(any(feature = "carries-connect-holds-endpoint", feature = "link-times"))]
        let next = row == self.data.row.saturating_add(1);
        #[cfg(feature = "carries-connect-holds-endpoint")]
        let held = self.data.holds_row() && next;
        #[cfg(feature = "link-times")]
        self.data.leave_row();
        #[cfg(feature = "carries-connect-holds-endpoint")]
        if held {
            if let Some(event) = self.hold(now_us, from) {
                return event;
            }
        }
        if self.data.is_reopened() {
            return self.reopen_again(now_us, from);
        }
        // Past what is left of the open's time, an endpoint left has none.
        let spent = self.data.dial_bound() == DialBound::Left && now_us >= self.data.open_end();
        let row = if spent { usize::MAX } else { row };
        if row < self.walk_end() {
            self.dial_row(row);
            return from.next;
        }
        let round = self.data.end_round();
        if !self.data.has_been_up {
            #[cfg(feature = "link-times")]
            if next && round.none_waits() {
                self.data.pace.end();
            }
            let end_us = self.data.open_end();
            let wait_us = self
                .data
                .pace
                .next_wait_as(now_us, end_us, |wait_us| round.over(wait_us));
            if let Some(wait_us) = wait_us {
                self.data.until_us = now_us.saturating_add(wait_us);
                return from.exhausted;
            }
            if self.data.rests_unreached && !role.is_beside() {
                return from.gone;
            }
        }
        if role.is_beside() && !(self.data.has_been_up && self.data.stays_beside()) {
            return from.gone;
        }
        match self.data.times.redial_us {
            Some(us) if self.data.redials() => {
                let wait_us = round.over(self.data.redial_wait_us(us));
                self.data.until_us = now_us.saturating_add(wait_us);
                from.exhausted
            }
            _ => from.ended,
        }
    }

    /// The event a link opened again ([`Self::reopen`]) whose endpoint did not answer at `now_us`
    /// comes to, by `from`: a wait of the time it has, past which that endpoint is dialled again; once
    /// that time is over, what the loss of the link comes to where nothing is dialled again
    /// ([`Self::lost`]).
    #[cold]
    fn reopen_again(&mut self, now_us: u64, from: &WalkEvents) -> UnicastLinkEvent {
        if let Some(wait_us) = self.data.pace.next_wait_us(now_us) {
            self.data.until_us = now_us.saturating_add(wait_us);
            return from.exhausted;
        }
        self.data.reopens = [false; _];
        if self.data.rests_lost || self.data.role.is_beside() {
            from.gone
        } else {
            from.ended
        }
    }

    /// The event the hold of the endpoint that did not answer at `now_us` comes to, by `from`: a
    /// wait of the open's retry, past which that endpoint is dialled again; the session's end, or
    /// the life's rest where the session goes on without it, once the retry is over, as zenoh's
    /// client connect fails at its timeout with no endpoint after the held one dialled
    /// (`zenoh/src/net/runtime/orchestrator.rs` @ `.peers_connector_retry(peers_to_retry, false)`);
    /// `None` for an endpoint tried once, and the walk goes on.
    #[cfg(feature = "carries-connect-holds-endpoint")]
    fn hold(&mut self, now_us: u64, from: &WalkEvents) -> Option<UnicastLinkEvent> {
        #[cfg(feature = "link-times")]
        if self.data.round.none_waits() {
            return None;
        }
        let round = self.data.end_round();
        let end_us = self.data.open_end();
        match self
            .data
            .pace
            .next_wait_as(now_us, end_us, |wait_us| round.over(wait_us))
        {
            Some(wait_us) => {
                self.data.until_us = now_us.saturating_add(wait_us);
                self.data.held = true;
                Some(from.exhausted)
            }
            None if self.data.rests_unreached => Some(from.gone),
            None => Some(from.ended),
        }
    }

    /// The row past the last endpoint the walk dials: the session's last, or, for a face added to
    /// one of them, the one past its own.
    fn walk_end(&self) -> usize {
        match self.data.role {
            LinkRole::Added { row } => usize::from(row).saturating_add(1).min(self.data.endpoints),
            LinkRole::Dial | LinkRole::Taken | LinkRole::Attached => self.data.endpoints,
        }
    }

    /// The event that takes the walk on past the endpoint dialled now ([`Self::walk`]). Out of
    /// line: six arms of [`Self::input`] walk on, and each would otherwise read the row and
    /// count it on itself.
    #[inline(never)]
    fn walk_on(&mut self, now_us: u64, from: &WalkEvents) -> UnicastLinkEvent {
        // Only a row below `endpoints`, itself a `usize`, is dialled, so the next one never
        // saturates; a saturated row would still lie past the last endpoint.
        self.walk(self.data.row.saturating_add(1), now_us, from)
    }

    /// The event an established link that ended at `now_us` comes to: dialled again from the
    /// first endpoint once its departure is told, or at once in a build that holds no departure,
    /// or, where the session waits before its first dial after a loss, a wait of it, counted from
    /// the departure where one is held; the session's end where it dials none again, or none
    /// again after its peer's Close; for a face beside the dial role's, the face gone where it
    /// does not stay or its session would have ended.
    fn lost(
        &mut self,
        #[cfg(all(feature = "carries-reconnect-pace", not(feature = "face-departures")))]
        now_us: u64,
    ) -> UnicastLinkEvent {
        if self.data.is_withdrawn() || !(self.data.stays() || self.data.is_reopened()) {
            return UnicastLinkEvent::LinkGone;
        }
        #[cfg(feature = "link-times")]
        self.data.restart_rounds();
        if self.data.is_reopened() {
            #[cfg(not(feature = "face-departures"))]
            self.dial_row(self.data.row_again());
            return UnicastLinkEvent::LinkLost;
        }
        #[cfg(feature = "carries-peer-close-final")]
        let final_close = self.data.peer_closed && !self.data.times.after_peer_close;
        #[cfg(not(feature = "carries-peer-close-final"))]
        let final_close = false;
        if final_close || !(self.data.redials() && self.data.endpoints > 0) {
            // The rest of the dial role's face, its link let go of, or an added face gone: no
            // session ended.
            if self.data.rests_lost || (ADDED_DIALS_AGAIN && self.data.role.is_beside()) {
                return UnicastLinkEvent::LinkGone;
            }
            return UnicastLinkEvent::LinkEnded;
        }
        #[cfg(feature = "carries-reconnect-pace")]
        if self.data.times.first_us != 0 {
            let first_us = self.data.times.first_us;
            // Held as a wait until the departure is told, then counted from there.
            #[cfg(feature = "face-departures")]
            {
                self.data.waits_after_departure = true;
                self.data.until_us = first_us;
            }
            #[cfg(not(feature = "face-departures"))]
            {
                self.data.until_us = now_us.saturating_add(first_us);
            }
            return UnicastLinkEvent::LinkWaits;
        }
        // Without held departures `link.lost` enters `Dialing`, which dials the row readied here.
        #[cfg(not(feature = "face-departures"))]
        self.dial_row(self.data.row_again());
        UnicastLinkEvent::LinkLost
    }

    /// The event the established link of a face that stays, cut at `now_us` while another face holds
    /// its node, comes to: a stand-by for the node (`Held`), once the link's departure is told where
    /// departures are held, as for a handshake that reached it. The session with the node stands,
    /// and the face dials for that session, so it dials the node again only once no face
    /// holds it, as zenoh's runtime dials only the endpoints of a session that closed
    /// (`zenoh/src/net/runtime/orchestrator.rs` @ `pub(super) fn closed_session(`). Any other
    /// face's link, and one of a session that dials nothing again, is lost as any link
    /// that ends (`Self::lost`). A build that takes no face beside the dial role's
    /// (`session-unicast-accept` off) is never told it: no other face holds a node there, and
    /// the machine has no `link.held`.
    #[cfg(all(feature = "link-dial-walk", feature = "session-unicast-accept"))]
    fn held_up(
        &mut self,
        #[cfg(all(feature = "carries-reconnect-pace", not(feature = "face-departures")))]
        now_us: u64,
    ) -> UnicastLinkEvent {
        if self.data.stays()
            && !self.data.is_withdrawn()
            && self.data.redials()
            && self.data.endpoints > 0
        {
            #[cfg(feature = "link-times")]
            self.data.restart_rounds();
            #[cfg(feature = "face-departures")]
            {
                self.data.held_after_departure = true;
            }
            return UnicastLinkEvent::LinkHeld;
        }
        self.lost(
            #[cfg(all(feature = "carries-reconnect-pace", not(feature = "face-departures")))]
            now_us,
        )
    }

    /// Ready the dial of `row`, which the event raised next asks for.
    fn dial_row(&mut self, row: usize) {
        self.data.row = row;
        self.data.stage = DialStage::Owed;
        self.data.anew = Anew::NONE;
        self.data.asks = 0;
        #[cfg(feature = "link-settings")]
        {
            self.data.dial_open_us = None;
            #[cfg(feature = "link-times")]
            {
                self.data.dial_retry = None;
                self.data.dial_attempt_us = None;
            }
        }
    }

    /// Ready the dial of the endpoint whose handshake ended once more, within the time its first dial
    /// was given, which `deadline_us` holds: the event that asks for it as the handshake ends.
    fn dial_again(&mut self) -> UnicastLinkEvent {
        let (asks, anew) = (self.data.asks, self.data.anew);
        self.dial_row(self.data.row);
        self.data.anew = if anew.is_owed() { anew.made() } else { anew };
        self.data.asks = asks;
        FROM_HANDSHAKING.next
    }

    /// Raise `event`, the input's at endpoint `from`, and take the duties it ran; the wake is
    /// the caller's to read. Called from one place (`Self::input`): the machine's event push and
    /// turn are in this image once.
    fn drive(&mut self, event: UnicastLinkEvent, from: usize, gave_up_dial: bool) -> Effects {
        self.engine.process_event(event);
        // A gone event of the dial role's is its rest (`Self::walk`): its face stays.
        let gone = matches!(
            event,
            UnicastLinkEvent::DialGone
                | UnicastLinkEvent::HandshakeGone
                | UnicastLinkEvent::LinkGone
        );
        let goes = self.data.role.is_beside();
        // A link up held elsewhere departs as a lost one does, where the machine holds the hold.
        #[cfg(all(
            feature = "face-departures",
            feature = "link-dial-walk",
            feature = "session-unicast-accept"
        ))]
        let held = event == UnicastLinkEvent::LinkHeld;
        #[cfg(all(
            feature = "face-departures",
            not(all(feature = "link-dial-walk", feature = "session-unicast-accept"))
        ))]
        let held = false;
        // A link lost under a wait before its first redial departs first too.
        #[cfg(all(feature = "face-departures", feature = "carries-reconnect-pace"))]
        let waits = event == UnicastLinkEvent::LinkWaits;
        #[cfg(all(feature = "face-departures", not(feature = "carries-reconnect-pace")))]
        let waits = false;
        Effects {
            duties: self.engine.policy().actions().duties.take(),
            row: self.data.row,
            from,
            gave_up_dial,
            gone: gone && goes,
            rests: gone && !goes,
            #[cfg(feature = "face-departures")]
            departs: event == UnicastLinkEvent::LinkLost || held || waits,
        }
    }
}

/// How many lives of a session's faces taken off its ports run a handshake: what the session
/// takes no more links off them past (its `accept_pending`). Kept by the one move of a face's life
/// ([`FaceLife::input`]), so a read of it walks no face.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LifeCensus {
    handshakes: u16,
}

// No handshake counted, `Self::NONE`.
crate::zero_empty!(LifeCensus { handshakes });

impl LifeCensus {
    /// The census of a session none of whose faces runs a handshake.
    pub const NONE: Self = Self { handshakes: 0 };

    /// How many of the faces counted run a handshake.
    pub fn handshakes(&self) -> usize {
        usize::from(self.handshakes)
    }

    /// Count the move of a life that ran a handshake where `was`, and runs one where `is`.
    fn moved(&mut self, was: bool, is: bool) {
        // A count out of step with the lives is found by the read that holds it to them.
        self.handshakes = self
            .handshakes
            .wrapping_add(u16::from(is))
            .wrapping_sub(u16::from(was));
    }
}

/// A face's life as the session's table of faces holds it: read as the life it is
/// ([`UnicastLink`]), and moved only with the census of the lives of the session's faces beside
/// it ([`Self::input`]), so no move leaves the census behind. What it is set to beside its
/// moves ([`Self::rest_when_lost`] and the like) moves none.
#[repr(transparent)]
pub struct FaceLife(UnicastLink);

/// A face's life made of `life` as it stands, with no census beside it: what a test of a table of
/// faces gives a face.
#[cfg(feature = "test-doors")]
impl From<UnicastLink> for FaceLife {
    fn from(life: UnicastLink) -> Self {
        Self(life)
    }
}

#[cfg(feature = "test-doors")]
impl FaceLife {
    /// The life, to move with no census: what a test of a table of faces moves a face's life by.
    pub fn unicast_mut(&mut self) -> &mut UnicastLink {
        &mut self.0
    }
}

impl core::ops::Deref for FaceLife {
    type Target = UnicastLink;

    #[inline(always)]
    fn deref(&self) -> &UnicastLink {
        &self.0
    }
}

impl FaceLife {
    /// Tell the life `input`, reported at `now_us` ([`UnicastLink::input`]), its move counted
    /// in `census`, the census of the lives of the session's faces.
    pub fn input(&mut self, input: LinkInput, now_us: u64, census: &mut LifeCensus) -> Effects {
        let was = self.0.counts_as_handshake();
        let effects = self.0.input(input, now_us);
        census.moved(was, self.0.counts_as_handshake());
        effects
    }

    /// [`UnicastLink::open_for`].
    #[cfg(feature = "link-times")]
    pub fn open_for(&mut self, retry: OpenRetry) {
        self.0.open_for(retry);
    }

    /// [`UnicastLink::rest_when_unreached`].
    pub fn rest_when_unreached(&mut self) {
        self.0.rest_when_unreached();
    }

    /// [`UnicastLink::dial_behind`].
    pub fn dial_behind(&mut self, goes_on: bool) {
        self.0.dial_behind(goes_on);
    }

    /// [`UnicastLink::open_within`].
    pub fn open_within(&mut self, left: OpenLeft, goes_on: bool) {
        self.0.open_within(left, goes_on);
    }

    /// [`UnicastLink::end_when_unreached`].
    pub fn end_when_unreached(&mut self) -> bool {
        self.0.end_when_unreached()
    }

    /// [`UnicastLink::rest_when_lost`].
    pub fn rest_when_lost(&mut self) {
        self.0.rest_when_lost();
    }

    /// [`UnicastLink::reopen`].
    pub fn reopen(&mut self, now_us: u64, for_us: u64) {
        self.0.reopen(now_us, for_us);
    }

    /// [`UnicastLink::own_dial_time`].
    pub fn own_dial_time(&mut self) {
        self.0.own_dial_time();
    }

    /// [`UnicastLink::closed_by_peer`].
    pub fn closed_by_peer(&mut self) {
        self.0.closed_by_peer();
    }

    /// [`UnicastLink::reached_node`].
    #[cfg(feature = "session-close-ingress")]
    pub fn reached_node(&mut self, node: crate::locator_directory::DirectoryZid) {
        self.0.reached_node(node);
    }

    /// [`UnicastLink::stand_by`].
    pub fn stand_by(&mut self, node: SessionZid, reached: bool) {
        self.0.stand_by(node, reached);
    }

    /// [`UnicastLink::withdraw`].
    #[cfg(feature = "session-close-ingress")]
    pub fn withdraw(&mut self) {
        self.0.withdraw();
    }

    /// [`UnicastLink::walk_over`].
    pub fn walk_over(&mut self, rows: usize) {
        self.0.walk_over(rows);
    }

    /// [`UnicastLink::hold_dial_until`].
    pub fn hold_dial_until(&mut self, deadline_us: u64) {
        self.0.hold_dial_until(deadline_us);
    }

    /// [`UnicastLink::dial_deadline`].
    pub fn dial_deadline(&self) -> Option<u64> {
        self.0.dial_deadline()
    }

    /// [`UnicastLink::dial_addresses`].
    #[cfg(feature = "link-times")]
    pub fn dial_addresses(&mut self, left: usize) {
        self.0.dial_addresses(left);
    }

    /// [`UnicastLink::dial_passed`].
    pub fn dial_passed(&mut self, now_us: u64) {
        self.0.dial_passed(now_us);
    }

    /// [`UnicastLink::dial_anew`].
    pub fn dial_anew(&mut self, now_us: u64, closed: bool) -> bool {
        self.0.dial_anew(now_us, closed)
    }

    /// [`UnicastLink::ask_in_turns`].
    pub fn ask_in_turns(&mut self, now_us: u64) {
        self.0.ask_in_turns(now_us);
    }

    /// [`UnicastLink::end_retry`].
    pub fn end_retry(&mut self) -> bool {
        self.0.end_retry()
    }

    /// [`UnicastLink::bound_dial`].
    #[cfg(feature = "link-settings")]
    pub fn bound_dial(&mut self, times: LifeTimes) -> bool {
        self.0.bound_dial(times)
    }
}

/// The life asked for no link further: the session ends ([`Effects::ends_session`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionEnded;

/// A look at a face's life ended the session ([`SessionEnded`]): why the last endpoint the life
/// tried came to no link, the refusal the face's place kept ([`FaceUp::refusal`]), handed out
/// once; none where the place kept none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionEndedBy(pub Option<TransportRefusal>);

/// Where the lives of a session's faces lie: each in the place of the session's table of faces
/// its face holds ([`SessionParts::Faces`]), what [`SessionState::look`] reads and tells. Named
/// by the engine's parts, as the table is the engine's own type.
pub trait FaceLives: SessionParts {
    /// Tell the life of the face at place `at` of `faces` `input`, reported at `now_us`, its move
    /// counted in what `engine` keeps of the lives of the faces (`FaceLife::input`): what the
    /// life answers; `None` where no face holds the place.
    fn tell(
        faces: &mut Self::Faces,
        engine: &mut Self::Engine,
        at: usize,
        input: LinkInput,
        now_us: u64,
    ) -> Option<Effects>;

    /// Give the life of the face at place `at` of `faces` the `times` the endpoint of its dial
    /// states (`FaceLife::bound_dial`): a bound and not a move, so no count moves with it.
    /// Whether the dial is not to be made; no where no face holds the place.
    #[cfg(feature = "link-settings")]
    fn bound_dial(faces: &mut Self::Faces, at: usize, times: LifeTimes) -> bool;

    /// What the life of the face at place `at` of `faces` left of its link; `None` where no face
    /// holds the place.
    fn up_mut(faces: &mut Self::Faces, at: usize) -> Option<&mut FaceUp>;

    /// Note in what `engine` keeps of the session's endpoints what the try of the one in `row` of
    /// the endpoints the life of the face at place `at` of `faces` dials came to
    /// (`crate::endpoint_tries`). A face whose link
    /// is to none of the session's own, one taken off a port or handed over, notes nothing.
    #[cfg(feature = "call-cause")]
    fn note_try(faces: &Self::Faces, engine: &mut Self::Engine, at: usize, row: usize, came: Came);
}

/// What an engine does when the life of one of its session's faces loses its established link
/// ([`Effects::lose`]): asked by a look ([`SessionState::look`]) whatever its input, a close
/// ([`LinkInput::Close`]) among them, so a face is lost by one body whatever ended its link.
pub trait LoseIo<P: SessionParts> {
    /// Lose the established link of the face at `at`; `ends_session` when no link follows it
    /// ([`Effects::lose`]), which the look keeps as the session's refusal.
    fn lose(&mut self, state: &mut SessionState<P>, at: usize, ends_session: bool);
}

/// What an engine does when a close asks the life of one of its session's faces to let go of the
/// dial under way or of its link ([`Effects::let_go`]): asked by a look told
/// [`LinkInput::Close`] alone, after the loss of an established link.
pub trait LetGoIo<P: SessionParts> {
    /// Let go of the dial under way or of the link of the face at `at`.
    fn let_go(&mut self, state: &mut SessionState<P>, at: usize);
}

/// What an engine does for a look at one of its session's faces ([`SessionState::look`]): the
/// I/O of each effect the face's life asks for (its dial, its handshake, the link it brought up
/// or lost, the let-go a close asks for), each handed the session's state
/// the look holds and the face's place. The state is lent to each call whole, the face's life
/// and the engine's part ([`SessionParts::Engine`], its links and its clock) among it, so an
/// engine reaches the face's row as the look does.
pub trait FaceIo<P: SessionParts>: LoseIo<P> + LetGoIo<P> {
    /// Whether the session holds faces taken beside the dial role's, which go with their link
    /// ([`Effects::removes`]): a constant, so an engine that holds none compiles no removal.
    const TAKES_FACES: bool;

    /// The time now, in microseconds, by the clock of `state`'s engine.
    fn now_us(&mut self, state: &SessionState<P>) -> u64;

    /// Let go of the dial under way of the face at `at` to endpoint `row`, given up at its
    /// deadline ([`Effects::gives_up_dial`]): the endpoint the dial under way named, which the look
    /// keeps refused for want of an answer in time; `None` where no dial was under way.
    fn give_up_dial(
        &mut self,
        state: &mut SessionState<P>,
        at: usize,
        row: usize,
    ) -> Option<EndpointAt>;

    /// End the handshake of the link of the face at `at`, dialled to endpoint `row` where its face
    /// dials the session's ([`Effects::end_handshake`]): the endpoint the link was to and why it
    /// ended, read off the link before the link goes, which the look keeps as the endpoint's
    /// refusal; `None` for a link taken off a port, which reached none, and whose end the engine
    /// tells itself.
    fn end_handshake(
        &mut self,
        state: &mut SessionState<P>,
        at: usize,
        row: usize,
    ) -> Option<(EndpointAt, Refusal)>;

    /// What the link of the face at `at` was told of the end of its handshake, read before
    /// [`Self::end_handshake`] lets go of the link.
    #[cfg(feature = "call-cause")]
    fn handshake_told(&mut self, state: &SessionState<P>, at: usize) -> HandshakeTold;

    /// Bring the link of the face at `at` up, its handshake told completed at `now_us`
    /// ([`Effects::bring_up`]).
    fn bring_up(&mut self, state: &mut SessionState<P>, at: usize, now_us: u64);

    /// Take the face at `at` out, its link gone ([`Effects::removes`]). Asked only where
    /// [`Self::TAKES_FACES`] holds.
    fn take_out(&mut self, state: &mut SessionState<P>, at: usize);

    /// Begin the handshake of the link the last dial of the face at `at` made
    /// ([`Effects::begin_handshake`]): [`LinkInput::HandshakeBegun`] or
    /// [`LinkInput::HandshakeRefused`].
    fn begin_handshake(&mut self, state: &mut SessionState<P>, at: usize) -> LinkInput;

    /// Dial the endpoint of `row` for the face at `at` ([`Effects::dial`]): what the dial came to
    /// at once.
    fn dial(&mut self, state: &mut SessionState<P>, at: usize, row: usize) -> LinkInput;

    /// What endpoint `row`, dialled for the face at `at`, states of its dial apart from the
    /// session's (`link-settings`, [`UnicastLink::bound_dial`]). The provided form states
    /// nothing.
    #[cfg(feature = "link-settings")]
    fn life_times(&mut self, state: &SessionState<P>, at: usize, row: usize) -> LifeTimes {
        let _ = (state, at, row);
        LifeTimes::default()
    }

    /// Whether the departure of the lost link of the face at `at` is told
    /// ([`Effects::departs`]): [`LinkInput::DepartureTold`] once the face's place holds it untold
    /// no more, or when it was held for no watcher, and [`LinkInput::Tick`] while it is held,
    /// after which a look at the face reads it ([`UnicastLink::read_departure`]). Told at once by an
    /// engine that holds no departure.
    #[cfg(feature = "face-departures")]
    fn departure(&mut self, state: &mut SessionState<P>, at: usize) -> LinkInput {
        let _ = (state, at);
        LinkInput::DepartureTold
    }
}

impl<P: FaceLives> SessionState<P> {
    /// A look at the life of the face at `at`: `input`, what the face brings at `now_us`, told
    /// to its life, and the effects carried out with the engine's I/O `io` (`Self::carry`).
    /// When the life is next to be looked at is read off it after ([`UnicastLink::wake_at`]).
    /// [`SessionEndedBy`] the refusal the face's place kept once the life ends the session.
    /// Under the session's lock, which the state is held under, the engine's part among it, which
    /// `io` reaches through the state each of its calls is lent.
    // Never inlined: each of an engine's looks (its open's first, its read's) runs this one body,
    // which carries every effect.
    #[inline(never)]
    pub fn look<I: FaceIo<P>>(
        &mut self,
        at: usize,
        input: LinkInput,
        now_us: u64,
        io: &mut I,
    ) -> Result<(), SessionEndedBy> {
        let carried = self.carry(at, input, now_us, io);
        carried.map_err(|SessionEnded| self.ended_by(at))
    }

    /// Tell the life of the face at `at` `input`, reported at `now_us`, carry out what it
    /// answers with the engine's I/O `io`, in the order [`Effects`] names, and tell the life what
    /// the dial or the handshake it asked for came to as its next input, at the time read after
    /// that I/O, until it asks for no more, or a taken face went. [`SessionEnded`] once the life ends the session. The life is read again off the state
    /// before each input, as the I/O may take its face out, and told each at the one call below
    /// (`FaceLives::tell`); what an endpoint came to is kept in the face's place. A close is
    /// carried as any input: an established link lost, what its peer declared going with it, then
    /// the dial under way or the link let go of; it reads no time and asks no dial, no handshake
    /// and no wait.
    // Always inlined: the look is its one caller.
    #[inline(always)]
    fn carry<I: FaceIo<P>>(
        &mut self,
        at: usize,
        input: LinkInput,
        now_us: u64,
        io: &mut I,
    ) -> Result<(), SessionEnded> {
        let (mut input, mut now_us) = (input, now_us);
        loop {
            let Some(effects) = P::tell(&mut self.faces, &mut self.engine, at, input, now_us)
            else {
                return Ok(());
            };
            if let Some(row) = effects.gives_up_dial() {
                if let Some(endpoint) = io.give_up_dial(self, at, row) {
                    self.keep(at, endpoint, Refusal::NoAnswerInTime);
                }
            }
            #[cfg(feature = "call-cause")]
            let told = effects
                .end_handshake()
                .map(|_| io.handshake_told(self, at))
                .unwrap_or_default();
            // Why the handshake ended is read off its link before the link goes, with the endpoint
            // the link was to.
            if let Some((endpoint, why)) = effects
                .end_handshake()
                .and_then(|row| io.end_handshake(self, at, row))
            {
                #[cfg(not(feature = "call-cause"))]
                self.keep(at, endpoint, why);
                #[cfg(feature = "call-cause")]
                if let Some(up) = P::up_mut(&mut self.faces, at) {
                    up.keep_ended(endpoint, why, why.handshake_cause(told));
                }
            }
            if effects.lose() {
                io.lose(self, at, effects.ends_session());
                if effects.ends_session() {
                    self.keep(at, EndpointAt::Unnamed, Refusal::LinkLost);
                }
            }
            if effects.let_go() {
                io.let_go(self, at);
            }
            if effects.bring_up() {
                io.bring_up(self, at, now_us);
                #[cfg(feature = "call-cause")]
                self.note_try(at, effects.from, Came::Up);
            }
            // The failure the place keeps, of the input or of these effects, is of the endpoint the
            // life named before it walked on.
            #[cfg(feature = "call-cause")]
            self.count_failure(at, effects.from);
            if effects.ends_session() {
                return Err(SessionEnded);
            }
            // A life at rest asks for nothing more, and its face stays where it is.
            if effects.rests() {
                return Ok(());
            }
            if I::TAKES_FACES && effects.removes() {
                io.take_out(self, at);
                return Ok(());
            }
            // A loss asks neither a dial nor a handshake: what the engine holds is looked at, no
            // I/O, told at the time of the loss.
            #[cfg(feature = "face-departures")]
            if effects.departs() {
                input = io.departure(self, at);
                continue;
            }
            input = if effects.begin_handshake() {
                io.begin_handshake(self, at)
            } else if let Some(row) = effects.dial() {
                #[cfg(feature = "link-settings")]
                let spent = {
                    let times = io.life_times(self, at, row);
                    P::bound_dial(&mut self.faces, at, times)
                };
                #[cfg(not(feature = "link-settings"))]
                let spent = false;
                if spent {
                    LinkInput::DialRefused
                } else {
                    let input = io.dial(self, at, row);
                    // One the engine did not begin keeps no refusal, and is no try.
                    #[cfg(feature = "call-cause")]
                    if input != LinkInput::DialRefused || self.failure_uncounted(at) {
                        self.note_try(at, row, Came::Tried);
                    }
                    input
                }
            } else {
                // A wait to dial again is the life's: its wake brings the engine's next look.
                return Ok(());
            };
            // A host may take a while to refuse a dial, and a wait to dial again counted from
            // before the dial would be over by then, so that each look would dial again at once.
            now_us = io.now_us(self);
        }
    }

    /// Keep why `endpoint` came to no link, `why`, in the place of the face at `at`.
    // Out of line: the look keeps a refusal at three of its moves, each once a link.
    #[cold]
    #[inline(never)]
    fn keep(&mut self, at: usize, endpoint: EndpointAt, why: Refusal) {
        if let Some(up) = P::up_mut(&mut self.faces, at) {
            up.keep(endpoint, why);
        }
    }

    /// Whether the place of the face at `at` keeps a failure its endpoint's record does not count.
    #[cfg(feature = "call-cause")]
    fn failure_uncounted(&mut self, at: usize) -> bool {
        P::up_mut(&mut self.faces, at).is_some_and(|up| up.uncounted != 0)
    }

    /// Count the failure the place of the face at `at` keeps, of the endpoint in `row`, in that
    /// endpoint's record, once.
    #[cfg(feature = "call-cause")]
    fn count_failure(&mut self, at: usize, row: usize) {
        let word =
            P::up_mut(&mut self.faces, at).map_or(0, |up| core::mem::take(&mut up.uncounted));
        if let Some(why) = crate::link::LinkCause::from_bits(word) {
            self.note_try(at, row, Came::Failed(why));
        }
    }

    /// Note what the try of the endpoint in `row` by the life of the face at `at` came to.
    #[cfg(feature = "call-cause")]
    fn note_try(&mut self, at: usize, row: usize, came: Came) {
        P::note_try(&self.faces, &mut self.engine, at, row, came);
    }

    /// The end of the session the life of the face at `at` asked for, with the refusal the face's
    /// place kept, handed out once.
    fn ended_by(&mut self, at: usize) -> SessionEndedBy {
        SessionEndedBy(P::up_mut(&mut self.faces, at).and_then(|up| up.refusal.take()))
    }
}

#[cfg(test)]
mod state_look_tests {
    use super::*;
    use crate::built_tables::Built;
    use crate::session_state::{LocalRequests, MatchingRead};
    use crate::session_tables::{Absent, RowCallbacks, SessionTables};
    use alloc::boxed::Box;
    use alloc::vec::Vec;

    const TIMES: LinkTimes = LinkTimes {
        open_timeout_ms: 1000,
        open_counts: OpenCounts::APART,
        redial_ms: NonZeroU64::new(5000),
        dial_look_ms: 1,
        open_retry: OpenRetry::Once,
        pace: PaceRule::PICO,
        reconnect: Reconnect::AT_ONCE,
        holds_retried_endpoint: false,
    };

    /// Rows that hold no callback, of no optional kind.
    enum NoCallbacks {}

    impl RowCallbacks for NoCallbacks {
        type Subscriber = ();
        type Queryable = ();
        type LivelinessSubscriber = ();
        type Matching = ();
        type Reply = ();
        type Latch = crate::row_callback::NoCalls;
        type QueryablePresence = Absent;
        type LivelinessPresence = Absent;
        type FilterPresence = Absent;
        type GetPresence = Absent;
        type Told = crate::session_tables::told::Untold;
        type GetLegs = crate::get_legs::OwedLegs<0, 0>;
        type Published<Row> = crate::session_tables::Unpublished;
    }

    type Tables = SessionTables<NoCallbacks, Built>;

    /// The faces of a test's session: one life a place, each where the test leaks it, with what
    /// the life left of its link; none of them reached once the test marks the faces gone.
    struct Lives(Vec<(&'static mut UnicastLink, FaceUp)>, bool);

    impl Lives {
        /// The life of the face at place `at`; `None` where no face holds the place.
        fn life_mut(&mut self, at: usize) -> Option<&mut UnicastLink> {
            let gone = self.1;
            self.0
                .get_mut(at)
                .filter(|_| !gone)
                .map(|(life, _)| &mut **life)
        }
    }

    impl FaceLives for Parts {
        fn tell(
            faces: &mut Lives,
            _: &mut Noted,
            at: usize,
            input: LinkInput,
            now_us: u64,
        ) -> Option<Effects> {
            faces.life_mut(at).map(|life| life.input(input, now_us))
        }

        #[cfg(feature = "link-settings")]
        fn bound_dial(faces: &mut Lives, at: usize, times: LifeTimes) -> bool {
            faces
                .life_mut(at)
                .is_some_and(|life| life.bound_dial(times))
        }

        fn up_mut(faces: &mut Lives, at: usize) -> Option<&mut FaceUp> {
            let gone = faces.1;
            faces.0.get_mut(at).filter(|_| !gone).map(|(_, up)| up)
        }

        #[cfg(feature = "call-cause")]
        fn note_try(_: &Lives, noted: &mut Noted, at: usize, row: usize, came: Came) {
            noted.push((at, row, came));
        }
    }

    /// What the looks of a test's session noted of its endpoints: the face's place, the endpoint's
    /// row and what its try came to.
    #[cfg(feature = "call-cause")]
    type Noted = Vec<(usize, usize, Came)>;
    #[cfg(not(feature = "call-cause"))]
    type Noted = ();

    /// The parts of a session whose faces are `Lives` and that keeps no other part.
    enum Parts {}

    impl SessionParts for Parts {
        type Engine = Noted;
        type Faces = Lives;
        type App = Tables;
        type Departed = ();
        type Callbacks = NoCallbacks;
        type Storage = Built;
        type Keys = ();
        type Watchers = ();
        type DeclWatches = ();
        type Delivery = ();
        type Entities = ();
        type Queryables = ();
        type LocalRequests = LocalRequests;
        type Holds = ();

        fn tables(app: &Tables) -> &Tables {
            app
        }

        fn tables_mut(app: &mut Tables) -> &mut Tables {
            app
        }
    }

    /// A state whose table of faces holds `faces` dial roles' lives, each of `endpoints`.
    fn state(faces: usize, endpoints: usize) -> SessionState<Parts> {
        state_of(faces, TIMES, LinkRole::Dial, endpoints)
    }

    /// A state whose table of faces holds `faces` lives in `role`, each of `endpoints` and
    /// timed by `times`.
    fn state_of(
        faces: usize,
        times: LinkTimes,
        role: LinkRole,
        endpoints: usize,
    ) -> SessionState<Parts> {
        let lives = (0..faces)
            .map(|_| {
                let life = UnicastLink::init_in(
                    Box::leak(Box::new(MaybeUninit::uninit())),
                    times,
                    role,
                    endpoints,
                );
                (life, FaceUp::default())
            })
            .collect();
        SessionState {
            engine: Noted::default(),
            faces: Lives(lives, false),
            app: *crate::built_tables::of_build::<NoCallbacks>(),
            departed: (),
            watchers: (),
            decl_watches: (),
            delivery: (),
            entities: (),
            keys: (),
            local_requests: LocalRequests::default(),
            matching: MatchingRead::default(),
            replay_pacing: None,
            plane: (),
            holds: (),
        }
    }

    /// One I/O call the look made: what, at which place, with which endpoint, and the phase the
    /// face's life stood in, read off the state lent to the call.
    #[derive(Debug, PartialEq, Eq)]
    struct Call {
        what: &'static str,
        at: usize,
        row: usize,
        phase: Option<LinkPhase>,
    }

    /// An engine whose dials are answered at once, or refused where it `refuses` them, keeping
    /// the endpoint's refusal in the face's place as an engine's dial does, and whose handshakes
    /// begin.
    #[derive(Default)]
    struct Io {
        calls: Vec<Call>,
        refuses: bool,
        /// Whether the link whose handshake ends was taken off a port, and so names no endpoint.
        taken: bool,
    }

    impl Io {
        fn note(
            &mut self,
            state: &mut SessionState<Parts>,
            what: &'static str,
            at: usize,
            row: usize,
        ) {
            let phase = state.faces.life_mut(at).map(|life| life.phase());
            self.calls.push(Call {
                what,
                at,
                row,
                phase,
            });
        }
    }

    impl FaceIo<Parts> for Io {
        const TAKES_FACES: bool = false;

        fn now_us(&mut self, _state: &SessionState<Parts>) -> u64 {
            0
        }

        fn give_up_dial(
            &mut self,
            state: &mut SessionState<Parts>,
            at: usize,
            row: usize,
        ) -> Option<EndpointAt> {
            self.note(state, "give_up_dial", at, row);
            Some(EndpointAt::Dial(row))
        }

        fn end_handshake(
            &mut self,
            state: &mut SessionState<Parts>,
            at: usize,
            row: usize,
        ) -> Option<(EndpointAt, Refusal)> {
            self.note(state, "end_handshake", at, row);
            (!self.taken).then_some((
                EndpointAt::Dial(row),
                Refusal::HandshakeEnded(crate::transport_refusal::HandshakeLoss::LinkLost),
            ))
        }

        #[cfg(feature = "call-cause")]
        fn handshake_told(&mut self, _state: &SessionState<Parts>, _at: usize) -> HandshakeTold {
            HandshakeTold {
                end: RESET,
                peer_close: None,
            }
        }

        fn bring_up(&mut self, state: &mut SessionState<Parts>, at: usize, _now_us: u64) {
            self.note(state, "bring_up", at, 0);
        }

        fn take_out(&mut self, state: &mut SessionState<Parts>, at: usize) {
            self.note(state, "take_out", at, 0);
        }

        fn begin_handshake(&mut self, state: &mut SessionState<Parts>, at: usize) -> LinkInput {
            self.note(state, "begin_handshake", at, 0);
            LinkInput::HandshakeBegun
        }

        fn dial(&mut self, state: &mut SessionState<Parts>, at: usize, row: usize) -> LinkInput {
            self.note(state, "dial", at, row);
            if !self.refuses {
                return LinkInput::DialMade;
            }
            if let Some(up) = Parts::up_mut(&mut state.faces, at) {
                up.keep(
                    EndpointAt::Dial(row),
                    Refusal::Link(crate::transport_refusal::LinkOpenError::Refused),
                );
            }
            LinkInput::DialRefused
        }
    }

    impl LoseIo<Parts> for Io {
        fn lose(&mut self, state: &mut SessionState<Parts>, at: usize, _ends_session: bool) {
            self.note(state, "lose", at, 0);
        }
    }

    impl LetGoIo<Parts> for Io {
        fn let_go(&mut self, state: &mut SessionState<Parts>, at: usize) {
            self.note(state, "let_go", at, 0);
        }
    }

    /// The end of a handshake is kept as the refusal of the endpoint its engine names, and the end of
    /// one the engine names no endpoint of is kept as none's: a link taken off a port was dialled
    /// to nothing. Turned red by a look that names an endpoint of its own (`SessionState::carry`).
    #[test]
    fn a_handshakes_end_is_kept_of_the_endpoint_its_engine_names_alone() {
        for (role, input, taken) in [
            (LinkRole::Taken, LinkInput::Taken, true),
            (LinkRole::Attached, LinkInput::Open, false),
        ] {
            let mut state = state_of(1, TIMES, role, 1);
            let mut io = Io {
                taken,
                ..Io::default()
            };
            assert!(state.look(0, input, 0, &mut io).is_ok());
            assert!(state.look(0, LinkInput::Ended, 0, &mut io).is_ok());
            assert!(
                io.calls.iter().any(|call| call.what == "end_handshake"),
                "{role:?}: {:?}",
                io.calls
            );
            assert_eq!(
                Parts::up_mut(&mut state.faces, 0).map(|up| up.refusal.is_none()),
                Some(taken),
                "{role:?}"
            );
        }
    }

    /// A look whose life ends the session hands out the refusal of the last endpoint the life
    /// tried, which the face's place kept, and the place keeps it no more. CONTROL: the first
    /// endpoint's refusal was kept before the last one's took its place. Turned red by an end
    /// that hands out no refusal, the first endpoint's, or one the place still holds after.
    #[test]
    fn a_look_that_ends_the_session_hands_out_the_last_endpoints_refusal_once() {
        let mut state = state(1, 2);
        let mut io = Io {
            refuses: true,
            ..Io::default()
        };
        let why = Refusal::Link(crate::transport_refusal::LinkOpenError::Refused);
        let ended = state.look(0, LinkInput::Open, 0, &mut io);
        assert_eq!(
            io.calls.iter().map(|call| call.row).collect::<Vec<_>>(),
            [0, 1],
            "CONTROL: both endpoints were dialled, the first refusal kept before the last"
        );
        assert_eq!(
            ended,
            Err(SessionEndedBy(Some(TransportRefusal::unreachable(
                EndpointAt::Dial(1),
                why
            )))),
            "the session ends with the last endpoint's refusal"
        );
        assert_eq!(
            Parts::up_mut(&mut state.faces, 0).map(|up| up.refusal.is_none()),
            Some(true),
            "the refusal is handed out once"
        );
    }

    /// Why a test's link went in its handshake, as its session was told it.
    #[cfg(feature = "call-cause")]
    const RESET: crate::link::LinkCause =
        crate::link::LinkCause::new(crate::link::LinkCauseKind::Reset, 104);

    /// Each try of an endpoint is noted once by its own row: a dial refused with the refusal's
    /// cause before the next endpoint is tried, a dial given up unanswered as a timeout, a link lost
    /// in its handshake with what the link was told, and a link that came up as up. Turned red by a
    /// cause noted at the row the life walked on to, one noted twice, or a handshake's end noted, or
    /// kept for the session's end (`FaceUp::keep_ended`), by its own word where its link was told more.
    #[cfg(feature = "call-cause")]
    #[test]
    fn each_try_of_an_endpoint_is_noted_with_its_cause_at_its_own_row() {
        use crate::link::{LinkCause, LinkCauseKind};
        let failed = |row, why| (0, row, Came::Failed(why));
        let mut refused = state(1, 2);
        let mut io = Io {
            refuses: true,
            ..Io::default()
        };
        let _ = refused.look(0, LinkInput::Open, 0, &mut io);
        let why = LinkCause::new(LinkCauseKind::Refused, 0);
        assert_eq!(
            refused.engine,
            [
                (0, 0, Came::Tried),
                failed(0, why),
                (0, 1, Came::Tried),
                failed(1, why)
            ]
        );
        let mut lost = state(1, 1);
        let mut io = Io::default();
        assert_eq!(lost.look(0, LinkInput::Open, 0, &mut io), Ok(()));
        let kept = match lost.look(0, LinkInput::Ended, 0, &mut io) {
            Err(SessionEndedBy(kept)) => kept,
            Ok(()) => Parts::up_mut(&mut lost.faces, 0).and_then(|up| up.refusal.take()),
        };
        assert_eq!(lost.engine, [(0, 0, Came::Tried), failed(0, RESET)]);
        assert_eq!(
            kept.map(|why| why.link_cause()),
            Some(RESET),
            "what the session ends with tells the same"
        );
        let mut up = state(1, 1);
        assert_eq!(up.look(0, LinkInput::Open, 0, &mut io), Ok(()));
        assert_eq!(up.look(0, LinkInput::Established, 0, &mut io), Ok(()));
        assert_eq!(up.engine, [(0, 0, Came::Tried), (0, 0, Came::Up)]);
    }

    /// An open looked at through the state dials the face's first endpoint and begins the
    /// handshake of the link the dial made, each through the engine's I/O at the face's own
    /// place, with the state lent to it whole: the I/O reads the face's life off it, in the phase
    /// the life stands in at that effect. The face at the other place is not looked at. CONTROL:
    /// the face looked at stood idle before the look. Turned red by a look that hands the I/O
    /// another place than the one looked at, or that holds the life borrowed across the I/O (the
    /// I/O then could not read it off the state).
    #[test]
    fn a_look_through_the_state_carries_the_faces_effects_at_its_place() {
        let mut state = state(2, 2);
        assert_eq!(
            state.faces.life_mut(1).map(|life| life.phase()),
            Some(LinkPhase::Idle),
            "CONTROL: the face stands idle"
        );
        let mut io = Io::default();
        let wake = state.look(1, LinkInput::Open, 0, &mut io);
        assert!(wake.is_ok(), "the open does not end the session");
        assert_eq!(
            io.calls,
            [
                Call {
                    what: "dial",
                    at: 1,
                    row: 0,
                    phase: Some(LinkPhase::Dialing { row: 0 }),
                },
                Call {
                    what: "begin_handshake",
                    at: 1,
                    row: 0,
                    phase: Some(LinkPhase::Dialing { row: 0 }),
                },
            ],
            "the dial of the first endpoint, then the handshake of its link"
        );
        assert!(
            matches!(
                state.faces.life_mut(1).map(|life| life.phase()),
                Some(LinkPhase::Handshaking { row: 0, .. })
            ),
            "the handshake of the first endpoint's link runs"
        );
        assert_eq!(
            state.faces.life_mut(0).map(|life| life.phase()),
            Some(LinkPhase::Idle),
            "the other face is not looked at"
        );
    }

    /// Effects the engine read off the life itself are carried through the state at the face's
    /// place as a look carries them: the dial its open asks for, then the handshake of the link
    /// the dial made. CONTROL: the open's effects name the first endpoint's dial. Turned red by a
    /// carry that hands the I/O another place, or that tells the life nothing after the dial.
    #[test]
    fn effects_carried_through_the_state_reach_the_io_at_the_faces_place() {
        let mut control = state(2, 2);
        let effects = control
            .faces
            .life_mut(0)
            .map(|life| life.input(LinkInput::Open, 0))
            .expect("the face holds a life");
        assert_eq!(
            effects.dial(),
            Some(0),
            "CONTROL: the open dials the first endpoint"
        );
        let mut state = state(2, 2);
        let mut io = Io::default();
        assert!(state.carry(0, LinkInput::Open, 0, &mut io).is_ok());
        assert_eq!(
            io.calls
                .iter()
                .map(|call| (call.what, call.at))
                .collect::<Vec<_>>(),
            [("dial", 0), ("begin_handshake", 0)]
        );
    }

    /// A look at a place no face holds tells nothing and makes no I/O: no time of its own.
    /// Turned red by a look that answers a place with no life as the session's end, or that asks
    /// the I/O anything for it.
    #[test]
    fn a_look_at_a_place_no_face_holds_makes_no_io() {
        let mut state = state(1, 1);
        let mut io = Io::default();
        assert_eq!(state.look(3, LinkInput::Open, 0, &mut io), Ok(()));
        assert!(io.calls.is_empty());
    }

    /// The clock is the test's: every input carries the time it is reported at, in microseconds.
    const MS: u64 = 1000;

    /// What a recording engine was asked, in the order it was asked.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Asked {
        GiveUpDial(usize),
        EndHandshake(usize),
        Lose(bool),
        LetGo,
        BringUp(u64),
        TakeOut,
        Begin,
        Dial(usize),
        #[cfg(feature = "face-departures")]
        Departure,
        Now(u64),
    }

    /// How far the recording engine's clock moves at each read, in microseconds.
    const STEP_US: u64 = 10;

    /// An engine whose I/O answers as the test says and records each ask: a dial of a row in
    /// `refuses` is refused, of a row in `pends` under way, of any other made, and the session's
    /// faces are gone after a dial where `goes_at_dial`; a handshake begins; the clock moves on
    /// `STEP_US` at each read; a lost link's departure is held untold while `held`. `TAKES` is
    /// whether the engine holds taken faces.
    #[derive(Default)]
    struct Recording<const TAKES: bool> {
        asked: Vec<Asked>,
        refuses: &'static [usize],
        pends: &'static [usize],
        clock_us: u64,
        goes_at_dial: bool,
        #[cfg(feature = "face-departures")]
        held: bool,
        /// The rows whose endpoints state a bound of their own, with it, in milliseconds.
        #[cfg(feature = "link-settings")]
        bounds: &'static [(usize, u64)],
    }

    impl<const TAKES: bool> Recording<TAKES> {
        /// Tell the life of the face at the first place of `state` `input` at the engine's clock,
        /// and carry out what it answers: when the life is next to be looked at, read off it at
        /// the engine's clock, `None` where no face holds the place any more.
        fn give(
            &mut self,
            state: &mut SessionState<Parts>,
            input: LinkInput,
        ) -> Result<Option<u64>, SessionEndedBy> {
            let now_us = self.clock_us;
            state.look(0, input, now_us, self)?;
            let clock_us = self.clock_us;
            Ok(state
                .faces
                .life_mut(0)
                .and_then(|life| life.wake_at(clock_us)))
        }
    }

    impl<const TAKES: bool> FaceIo<Parts> for Recording<TAKES> {
        const TAKES_FACES: bool = TAKES;

        fn now_us(&mut self, _state: &SessionState<Parts>) -> u64 {
            self.clock_us += STEP_US;
            self.asked.push(Asked::Now(self.clock_us));
            self.clock_us
        }

        fn give_up_dial(
            &mut self,
            _state: &mut SessionState<Parts>,
            _at: usize,
            row: usize,
        ) -> Option<EndpointAt> {
            self.asked.push(Asked::GiveUpDial(row));
            None
        }

        fn end_handshake(
            &mut self,
            _state: &mut SessionState<Parts>,
            _at: usize,
            row: usize,
        ) -> Option<(EndpointAt, Refusal)> {
            self.asked.push(Asked::EndHandshake(row));
            Some((
                EndpointAt::Dial(row),
                Refusal::HandshakeEnded(crate::transport_refusal::HandshakeLoss::LinkLost),
            ))
        }

        #[cfg(feature = "call-cause")]
        fn handshake_told(&mut self, _state: &SessionState<Parts>, _at: usize) -> HandshakeTold {
            HandshakeTold::default()
        }

        fn bring_up(&mut self, _state: &mut SessionState<Parts>, _at: usize, now_us: u64) {
            self.asked.push(Asked::BringUp(now_us));
        }

        fn take_out(&mut self, _state: &mut SessionState<Parts>, _at: usize) {
            self.asked.push(Asked::TakeOut);
        }

        fn begin_handshake(&mut self, _state: &mut SessionState<Parts>, _at: usize) -> LinkInput {
            self.asked.push(Asked::Begin);
            LinkInput::HandshakeBegun
        }

        fn dial(&mut self, state: &mut SessionState<Parts>, _at: usize, row: usize) -> LinkInput {
            self.asked.push(Asked::Dial(row));
            if self.goes_at_dial {
                state.faces.1 = true;
            }
            if self.refuses.contains(&row) {
                LinkInput::DialRefused
            } else if self.pends.contains(&row) {
                LinkInput::DialPending
            } else {
                LinkInput::DialMade
            }
        }

        #[cfg(feature = "link-settings")]
        fn life_times(
            &mut self,
            _state: &SessionState<Parts>,
            _at: usize,
            row: usize,
        ) -> LifeTimes {
            LifeTimes {
                handshake_ms: self
                    .bounds
                    .iter()
                    .find(|(bounded, _)| *bounded == row)
                    .map(|(_, ms)| *ms),
                #[cfg(feature = "link-times")]
                retry: RetryStated::default(),
                #[cfg(feature = "link-times")]
                attempt_ms: None,
            }
        }

        #[cfg(feature = "face-departures")]
        fn departure(&mut self, state: &mut SessionState<Parts>, at: usize) -> LinkInput {
            self.asked.push(Asked::Departure);
            let held = self.held;
            state
                .faces
                .life_mut(at)
                .map_or(LinkInput::DepartureTold, |life| {
                    life.read_departure(|| held)
                })
        }
    }

    impl<const TAKES: bool> LoseIo<Parts> for Recording<TAKES> {
        fn lose(&mut self, _state: &mut SessionState<Parts>, _at: usize, ends_session: bool) {
            self.asked.push(Asked::Lose(ends_session));
        }
    }

    impl<const TAKES: bool> LetGoIo<Parts> for Recording<TAKES> {
        fn let_go(&mut self, _state: &mut SessionState<Parts>, _at: usize) {
            self.asked.push(Asked::LetGo);
        }
    }

    /// The phase of the life of the face at the first place of `state`.
    fn phase(state: &mut SessionState<Parts>) -> Option<LinkPhase> {
        state.faces.life_mut(0).map(|life| life.phase())
    }

    /// A look at a face whose engine holds no life tells nothing and asks no I/O: the face has no
    /// time of its own. Turned red by a look that carries effects of a life it could not reach.
    #[test]
    fn a_look_at_a_face_with_no_life_asks_nothing() {
        let mut state = state(1, 1);
        state.faces.1 = true;
        let mut io = Recording::<false>::default();
        assert_eq!(io.give(&mut state, LinkInput::Open), Ok(None));
        assert!(io.asked.is_empty(), "no I/O: {:?}", io.asked);
        state.faces.1 = false;
        assert_eq!(
            phase(&mut state),
            Some(LinkPhase::Idle),
            "the life was told nothing"
        );
    }

    /// The look feeds what each I/O came to back to the life as its next input, at the time
    /// read after that I/O: a refused dial walks on to the next endpoint, a made one begins its
    /// handshake, and the handshake's deadline is counted from the clock read after the dial
    /// that made its link. Turned red by an input told at the time of the first input (the
    /// carrying's `now_us` not read again), or an answer not fed back.
    #[test]
    fn the_carrier_feeds_each_answer_back_at_the_time_read_after_its_io() {
        let mut state = state(1, 2);
        let mut io = Recording::<false> {
            refuses: &[0],
            ..Recording::default()
        };
        assert_eq!(
            io.give(&mut state, LinkInput::Open),
            Ok(Some(20 + 1000 * MS)),
            "the handshake's deadline, the life's next look"
        );
        assert_eq!(
            io.asked,
            [
                Asked::Dial(0),
                Asked::Now(10),
                Asked::Dial(1),
                Asked::Now(20),
                Asked::Begin,
                Asked::Now(30),
            ]
        );
        assert_eq!(
            phase(&mut state),
            Some(LinkPhase::Handshaking {
                row: 1,
                deadline_us: 20 + 1000 * MS,
            })
        );
    }

    /// A dial whose endpoint states a bound of its own is given that bound from its report, its
    /// handshake held to it, and the next endpoint, which states none, the open's timeout again.
    /// Turned red by a look that asks the engine no bound before the dial's report
    /// (`SessionState::carry`), or one that keeps a row's bound for the next.
    #[cfg(feature = "link-settings")]
    #[test]
    fn a_dial_is_given_the_bound_its_endpoint_states() {
        let mut state = state(1, 2);
        let mut io = Recording::<false> {
            bounds: &[(0, 3)],
            ..Recording::default()
        };
        assert_eq!(
            io.give(&mut state, LinkInput::Open),
            Ok(Some(10 + 3 * MS)),
            "the endpoint's bound, from the made dial's report"
        );
        assert_eq!(
            phase(&mut state),
            Some(LinkPhase::Handshaking {
                row: 0,
                deadline_us: 10 + 3 * MS,
            })
        );
        io.asked.clear();
        io.clock_us = 10 + 3 * MS;
        assert_eq!(
            io.give(&mut state, LinkInput::Tick),
            Ok(Some(20 + 3 * MS + 1000 * MS)),
            "the next endpoint's dial, given the open's timeout"
        );
        assert_eq!(
            io.asked,
            [
                Asked::EndHandshake(0),
                Asked::Dial(1),
                Asked::Now(20 + 3 * MS),
                Asked::Begin,
                Asked::Now(30 + 3 * MS),
            ]
        );
    }

    /// A handshake over ends its task, named by the endpoint it ran over, before the next
    /// endpoint is dialled; a dial under way is given up at its deadline before the next one;
    /// the session's end stops the carrying with `SessionEndedBy`. Turned red by an end carried
    /// after the dial, or an `Err` lost.
    #[test]
    fn the_carrier_ends_what_is_over_before_it_dials_and_stops_at_the_sessions_end() {
        let mut state = state(1, 3);
        let mut io = Recording::<false> {
            pends: &[1],
            refuses: &[2],
            ..Recording::default()
        };
        assert_eq!(
            io.give(&mut state, LinkInput::Open),
            Ok(Some(10 + 1000 * MS))
        );
        io.asked.clear();
        io.clock_us = 40;
        assert_eq!(
            io.give(&mut state, LinkInput::Ended),
            Ok(Some(50 + MS)),
            "the next look of the dial under way, from the time read after it"
        );
        assert_eq!(
            io.asked,
            [Asked::EndHandshake(0), Asked::Dial(1), Asked::Now(50)]
        );
        io.asked.clear();
        let deadline = 50 + 1000 * MS;
        io.clock_us = deadline;
        assert!(matches!(
            io.give(&mut state, LinkInput::Tick),
            Err(SessionEndedBy(_))
        ));
        assert_eq!(
            io.asked,
            [
                Asked::GiveUpDial(1),
                Asked::Dial(2),
                Asked::Now(deadline + 10)
            ]
        );
        assert_eq!(phase(&mut state), Some(LinkPhase::Closed));
    }

    /// A close carries what the life asks of it and nothing more: an established link lost with
    /// no end of the session asked, then let go of; a dial under way let go of alone; nothing for
    /// a closed life or a place no face holds. Turned red by a close whose loss is not carried
    /// (`SessionState::carry` not reading `Effects::lose`), or carried after the let-go.
    #[test]
    fn the_close_of_a_face_loses_an_established_link_before_it_lets_go() {
        let mut up = state(1, 1);
        let mut io = Recording::<false>::default();
        io.give(&mut up, LinkInput::Open).unwrap();
        io.give(&mut up, LinkInput::Established).unwrap();
        assert!(
            matches!(phase(&mut up), Some(LinkPhase::Up)),
            "CONTROL: the link is up"
        );
        io.asked.clear();
        assert_eq!(io.give(&mut up, LinkInput::Close), Ok(None));
        assert_eq!(io.asked, [Asked::Lose(false), Asked::LetGo]);
        assert_eq!(phase(&mut up), Some(LinkPhase::Closed));
        io.asked.clear();
        let _ = io.give(&mut up, LinkInput::Close);
        assert!(
            io.asked.is_empty(),
            "a closed life asks nothing: {:?}",
            io.asked
        );
        assert_eq!(up.look(3, LinkInput::Close, 0, &mut io), Ok(()));
        assert!(io.asked.is_empty(), "no face at the place: {:?}", io.asked);

        let mut dialing = state(1, 1);
        let mut io = Recording::<false> {
            pends: &[0],
            ..Default::default()
        };
        io.give(&mut dialing, LinkInput::Open).unwrap();
        assert!(
            matches!(phase(&mut dialing), Some(LinkPhase::Dialing { .. })),
            "CONTROL: a dial is under way"
        );
        io.asked.clear();
        assert_eq!(io.give(&mut dialing, LinkInput::Close), Ok(None));
        assert_eq!(io.asked, [Asked::LetGo]);
    }

    /// A completed handshake brings the link up at the time its input was told, and an
    /// established link lost is lost before the first endpoint is dialled again, or is lost as
    /// the session's end where the session dials none again. Turned red by a loss that does not
    /// say whether the session ends, or a bring-up told the clock read after an I/O.
    #[test]
    fn the_carrier_brings_up_at_the_inputs_time_and_loses_before_it_dials_again() {
        for redial_ms in [NonZeroU64::new(5000), None] {
            let mut state = state_of(1, LinkTimes { redial_ms, ..TIMES }, LinkRole::Dial, 1);
            let mut io = Recording::<false>::default();
            assert_eq!(
                io.give(&mut state, LinkInput::Open),
                Ok(Some(10 + 1000 * MS))
            );
            io.asked.clear();
            io.clock_us = 77;
            assert_eq!(
                io.give(&mut state, LinkInput::Established),
                Ok(None),
                "a link that is up moves on input alone"
            );
            assert_eq!(io.asked, [Asked::BringUp(77)]);
            io.asked.clear();
            let lost = io.give(&mut state, LinkInput::Ended);
            if redial_ms.is_some() {
                assert_eq!(lost, Ok(Some(87 + 1000 * MS)));
                assert_eq!(io.asked[0], Asked::Lose(false));
                #[cfg(feature = "face-departures")]
                assert_eq!(io.asked[1..3], [Asked::Departure, Asked::Dial(0)]);
                #[cfg(not(feature = "face-departures"))]
                assert_eq!(io.asked[1], Asked::Dial(0));
            } else {
                assert_eq!(
                    lost,
                    Err(SessionEndedBy(Some(TransportRefusal::unreachable(
                        EndpointAt::Unnamed,
                        Refusal::LinkLost
                    ))))
                );
                assert_eq!(io.asked, [Asked::Lose(true)]);
            }
        }
    }

    /// The look asks after a lost link's departure once the link is lost, and goes on to the
    /// dial at once when the departure is told; while it is held the carrying stops with the
    /// life's next look, and a look that reads it told dials. Turned red by a departure asked
    /// before the loss, or a carrier that dials while the departure is held.
    #[cfg(feature = "face-departures")]
    #[test]
    fn the_carrier_asks_after_a_lost_links_departure_and_waits_while_it_is_held() {
        let mut state = state(1, 1);
        let mut io = Recording::<false>::default();
        assert_eq!(
            io.give(&mut state, LinkInput::Open),
            Ok(Some(10 + 1000 * MS))
        );
        io.clock_us = 20;
        assert_eq!(io.give(&mut state, LinkInput::Established), Ok(None));
        io.asked.clear();
        io.held = true;
        assert_eq!(
            io.give(&mut state, LinkInput::Ended),
            Ok(Some(20 + MS)),
            "the next look of the departure"
        );
        assert_eq!(io.asked, [Asked::Lose(false), Asked::Departure]);
        assert_eq!(phase(&mut state), Some(LinkPhase::Departing));
        io.asked.clear();
        io.held = false;
        let told = state
            .faces
            .life_mut(0)
            .map(|life| life.read_departure(|| false))
            .expect("the face holds a life");
        assert_eq!(told, LinkInput::DepartureTold);
        assert_eq!(io.give(&mut state, told), Ok(Some(30 + 1000 * MS)));
        assert_eq!(
            io.asked,
            [Asked::Dial(0), Asked::Now(30), Asked::Begin, Asked::Now(40)]
        );
    }

    /// A taken face whose link goes is taken out by an engine that holds taken faces, and nothing
    /// is dialled for it; the carrying stops once the face is gone from the state. Turned red by
    /// a removal asked of an engine whose `TAKES_FACES` is false, or an input told to a life the
    /// state no longer holds.
    #[test]
    fn the_carrier_takes_a_gone_face_out_only_where_faces_are_taken_and_stops_at_a_gone_face() {
        let mut taken = state_of(1, TIMES, LinkRole::Taken, 1);
        let mut io = Recording::<true>::default();
        assert_eq!(io.give(&mut taken, LinkInput::Taken), Ok(Some(u64::MAX)));
        assert_eq!(io.give(&mut taken, LinkInput::Ended), Ok(None));
        assert_eq!(io.asked, [Asked::EndHandshake(0), Asked::TakeOut]);

        let mut taken = state_of(1, TIMES, LinkRole::Taken, 1);
        let mut io = Recording::<false>::default();
        assert_eq!(io.give(&mut taken, LinkInput::Taken), Ok(Some(u64::MAX)));
        assert_eq!(io.give(&mut taken, LinkInput::Ended), Ok(None));
        assert_eq!(io.asked, [Asked::EndHandshake(0)]);

        // The face goes while its dial is made, after the look told the life the open: a face
        // gone before the look is told nothing (`a_look_at_a_face_with_no_life_asks_nothing`).
        let mut dialled = state(1, 1);
        let mut io = Recording::<false> {
            goes_at_dial: true,
            ..Recording::default()
        };
        assert_eq!(io.give(&mut dialled, LinkInput::Open), Ok(None));
        assert_eq!(io.asked, [Asked::Dial(0), Asked::Now(10)]);
        dialled.faces.1 = false;
        assert_eq!(
            phase(&mut dialled),
            Some(LinkPhase::Dialing { row: 0 }),
            "the made dial was told to no life"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "link-times")]
    use crate::link_settings::LinkRetry;
    use alloc::format;
    use alloc::vec::Vec;

    /// The census an open leaves as its zeroed image holds it is the census of no handshake. Turned
    /// red by a census whose empty value is not all zero bytes.
    #[test]
    fn a_zeroed_census_counts_no_handshake() {
        // SAFETY: the census is `ZeroEmpty`: all zero bytes are a valid value of it.
        let zeroed: LifeCensus = unsafe { core::mem::zeroed() };
        assert_eq!(zeroed, LifeCensus::NONE);
        assert_eq!(zeroed.handshakes(), 0);
    }

    /// The clock is the test's: every input carries the time it is reported at, in microseconds.
    const MS: u64 = 1000;
    const TIMES: LinkTimes = LinkTimes {
        open_timeout_ms: 1000,
        open_counts: OpenCounts::APART,
        redial_ms: NonZeroU64::new(5000),
        dial_look_ms: 1,
        open_retry: OpenRetry::Once,
        pace: PaceRule::PICO,
        reconnect: Reconnect::AT_ONCE,
        holds_retried_endpoint: false,
    };

    fn made(
        slot: &mut MaybeUninit<UnicastLink>,
        times: LinkTimes,
        endpoints: usize,
    ) -> &mut UnicastLink {
        UnicastLink::init_in(slot, times, LinkRole::Dial, endpoints)
    }

    /// Open, the first endpoint answered at once, its handshake completed: the link is up at
    /// `now_us`, through endpoint 0.
    fn bring_up(link: &mut UnicastLink, now_us: u64) {
        assert_eq!(link.input(LinkInput::Open, now_us).dial(), Some(0));
        assert!(link.input(LinkInput::DialMade, now_us).begin_handshake());
        assert!(link.input(LinkInput::HandshakeBegun, now_us).is_empty());
        assert!(link.input(LinkInput::Established, now_us).bring_up());
        assert_eq!(link.phase(), LinkPhase::Up);
    }

    /// An open dials the first endpoint; a dial under way is looked at each `dial_look_ms` and
    /// given up `open_timeout_ms` after it began; the handshake of the link it made is given
    /// `open_timeout_ms` from the link, and a completed handshake brings the link up. Turned red
    /// by a handshake that keeps the dial's deadline (`LinkInput::DialMade` in `dialing`).
    #[test]
    fn an_open_dials_the_first_endpoint_and_its_handshake_is_timed_from_the_link() {
        let mut slot = MaybeUninit::uninit();
        let link = made(&mut slot, TIMES, 2);
        assert_eq!(link.phase(), LinkPhase::Idle);
        assert_eq!(link.wake_at(0), None);
        let open = link.input(LinkInput::Open, 0);
        assert_eq!(open.dial(), Some(0));
        assert!(!open.begin_handshake());
        assert!(!open.ends_session());
        assert!(!open.backs_off());
        assert_eq!(link.phase(), LinkPhase::Dialing { row: 0 });
        assert_eq!(
            link.wake_at(0),
            Some(0),
            "a dial asked for is owed a report at once"
        );
        assert!(link.input(LinkInput::DialPending, 10).is_empty());
        assert_eq!(link.wake_at(10), Some(10 + MS), "the next look");
        assert_eq!(
            link.wake_at(999_500),
            Some(10 + 1000 * MS),
            "the deadline when it is sooner than the next look"
        );
        assert!(link.input(LinkInput::DialMade, 500 * MS).begin_handshake());
        assert_eq!(
            link.wake_at(500 * MS),
            Some(500 * MS),
            "owed a report at once"
        );
        assert!(link.input(LinkInput::HandshakeBegun, 500 * MS).is_empty());
        assert_eq!(
            link.phase(),
            LinkPhase::Handshaking {
                row: 0,
                deadline_us: 1500 * MS,
            }
        );
        assert_eq!(link.wake_at(600 * MS), Some(1500 * MS));
        assert!(link.input(LinkInput::Established, 600 * MS).bring_up());
        assert_eq!(link.phase(), LinkPhase::Up);
        assert_eq!(
            link.wake_at(600 * MS),
            None,
            "a link that is up moves on input alone"
        );
    }

    /// A link closed for another in its place is dialled again by a session that dials no lost link
    /// again: its own endpoint, at once and at the retry's pace, until the time it was given is over,
    /// when the session goes on, or ends, as at a loss; one that came up again is lost as before.
    /// CONTROL: a loss unasked dials nothing. Turned red by a walk that goes on to another endpoint
    /// (`UnicastLink::reopen_again`), and by a mark that outlives the link it opened. In a build
    /// whose sessions close no link for a gap it is lost as any other: turned red there by a mark
    /// that build still holds (`LinkData::reopens`).
    #[test]
    fn a_link_closed_for_another_is_dialled_again_for_a_time() {
        let none = LinkTimes {
            redial_ms: None,
            ..TIMES
        };
        for (rests, comes_up) in [(true, false), (false, false), (true, true)] {
            let what = format!("rests {rests}, comes up {comes_up}");
            let mut slot = MaybeUninit::uninit();
            let link = made(&mut slot, none, 2);
            // Up through its second endpoint.
            assert_eq!(link.input(LinkInput::Open, 0).dial(), Some(0));
            assert_eq!(link.input(LinkInput::DialRefused, 0).dial(), Some(1));
            assert!(link.input(LinkInput::DialMade, 0).begin_handshake());
            assert!(link.input(LinkInput::HandshakeBegun, 0).is_empty());
            assert!(link.input(LinkInput::Established, 0).bring_up());
            if rests {
                link.rest_when_lost();
            }
            link.reopen(10 * MS, 1_000 * MS);
            let mut now = 10 * MS;
            let dial = link.input(LinkInput::Ended, now);
            if !crate::sn::GAPS_ARE_REACTED_TO {
                assert_eq!(dial.dial(), None, "{what}");
                assert_eq!(dial.rests(), rests, "{what}");
                assert_eq!(dial.ends_session(), !rests, "{what}");
                continue;
            }
            #[cfg(feature = "face-departures")]
            let dial = {
                assert!(dial.departs(), "{what}");
                link.input(LinkInput::DepartureTold, now)
            };
            assert_eq!(dial.dial(), Some(1), "{what}");
            if comes_up {
                assert!(link.input(LinkInput::DialMade, now).begin_handshake());
                assert!(link.input(LinkInput::HandshakeBegun, now).is_empty());
                assert!(link.input(LinkInput::Established, now).bring_up());
                let lost = link.input(LinkInput::Ended, now);
                assert_eq!(lost.dial(), None, "CONTROL: {what}");
                assert!(lost.rests() && !lost.ends_session(), "CONTROL: {what}");
                continue;
            }
            let mut dials = 1;
            let over = loop {
                let refused = link.input(LinkInput::DialRefused, now);
                if !refused.backs_off() {
                    break refused;
                }
                now = link.wake_at(now).expect("a wait");
                assert_eq!(link.input(LinkInput::Tick, now).dial(), Some(1), "{what}");
                dials += 1;
            };
            assert_eq!((now, dials > 2), (1_010 * MS, true), "{what}");
            assert_eq!(over.rests(), rests, "{what}");
            assert_eq!(over.ends_session(), !rests, "{what}");
        }
    }

    /// Times too long for the microsecond scale saturate where the link is built, as each
    /// deadline counted from them did: a dial under way is looked at only at its deadline, which
    /// never comes, and so does its handshake's. The CONTROL is the conversion of times that fit.
    /// Turned red by a conversion that wraps (`TimesUs::of`), or a deadline counted in
    /// milliseconds.
    #[test]
    fn times_too_long_for_microseconds_saturate_where_the_link_is_built() {
        let fits = TimesUs::of(TIMES);
        assert_eq!(
            (fits.open_us, fits.redial_us, fits.dial_look_us),
            (1000 * MS, Some(5000 * MS), MS),
            "CONTROL: times that fit are counted in microseconds"
        );
        let endless = LinkTimes {
            open_timeout_ms: u64::MAX,
            open_counts: OpenCounts::APART,
            redial_ms: Some(NonZeroU64::MAX),
            dial_look_ms: u64::MAX,
            open_retry: OpenRetry::Endless,
            pace: PaceRule::PICO,
            reconnect: Reconnect::AT_ONCE,
            holds_retried_endpoint: false,
        };
        let us = TimesUs::of(endless);
        assert_eq!(
            (us.open_us, us.redial_us, us.dial_look_us),
            (u64::MAX, Some(u64::MAX), u64::MAX)
        );
        let mut slot = MaybeUninit::uninit();
        let link = made(&mut slot, endless, 1);
        assert_eq!(link.input(LinkInput::Open, 0).dial(), Some(0));
        assert!(link.input(LinkInput::DialPending, 10).is_empty());
        assert_eq!(
            link.wake_at(10),
            Some(u64::MAX),
            "the look and the deadline saturate"
        );
        assert!(link.input(LinkInput::DialMade, 20).begin_handshake());
        assert!(link.input(LinkInput::HandshakeBegun, 30).is_empty());
        assert_eq!(
            link.phase(),
            LinkPhase::Handshaking {
                row: 0,
                deadline_us: u64::MAX,
            }
        );
    }

    /// A dial that passes to another address of its host is given `open_timeout_ms` for it, and
    /// is given up at that later deadline and not the first; a link that holds no dial under way
    /// names no deadline and is told nothing. Turned red by a pass that leaves the deadline as it
    /// was (`UnicastLink::dial_passed`).
    #[test]
    fn a_dial_passed_to_another_address_is_timed_again() {
        let mut slot = MaybeUninit::uninit();
        let link = made(&mut slot, TIMES, 1);
        link.input(LinkInput::Open, 0);
        assert_eq!(link.dial_deadline(), None, "asked for, not under way yet");
        link.input(LinkInput::DialPending, 0);
        assert_eq!(link.dial_deadline(), Some(1000 * MS));
        link.dial_passed(1000 * MS);
        assert_eq!(link.dial_deadline(), Some(2000 * MS));
        assert!(link.input(LinkInput::Tick, 1999 * MS).is_empty());
        let late = link.input(LinkInput::Tick, 2000 * MS);
        assert_eq!(late.gives_up_dial(), Some(0));
        assert!(late.ends_session());
        link.dial_passed(2000 * MS);
        assert_eq!(link.dial_deadline(), None, "no dial is under way");
    }

    /// The addresses of a host share the one time of an open that counts from its dial: of 1200 ms
    /// the first of three has 400, the next half of what is left when the first is refused at 100,
    /// the last all of it, and the handshake what the dials left. The CONTROL is a session whose
    /// handshake has its own time, each address given the whole. Turned red by an address given the
    /// whole, by a share of the whole rather than of what is left, or by a handshake given its
    /// address's share alone (`LinkData::share_time`).
    #[cfg(feature = "link-times")]
    #[test]
    fn the_addresses_of_a_host_share_the_opens_time() {
        use crate::wire_dialect::WireDialect;

        for (dialect, passes, over_ms) in [
            (WireDialect::Zenoh, [400, 650, 1200], 1200),
            (WireDialect::Pico, [1200, 1300, 1850], 1900),
        ] {
            let mut slot = MaybeUninit::uninit();
            let times = LinkTimes {
                open_timeout_ms: 1200,
                open_counts: OpenCounts::of(dialect),
                ..TIMES
            };
            let link = made(&mut slot, times, 1);
            let given = |link: &UnicastLink| link.dial_deadline().map(|at| at / MS);
            link.input(LinkInput::Open, 0);
            link.dial_addresses(2);
            link.input(LinkInput::DialPending, 0);
            assert_eq!(given(link), Some(passes[0]), "{dialect:?}");
            link.dial_addresses(1);
            link.dial_passed(100 * MS);
            assert_eq!(given(link), Some(passes[1]), "{dialect:?}");
            link.dial_addresses(0);
            link.dial_passed(650 * MS);
            assert_eq!(given(link), Some(passes[2]), "{dialect:?}");
            link.input(LinkInput::DialMade, 700 * MS);
            link.input(LinkInput::HandshakeBegun, 700 * MS);
            assert!(link.input(LinkInput::Tick, over_ms * MS - 1).is_empty());
            let over = link.input(LinkInput::Tick, over_ms * MS);
            assert_eq!(over.end_handshake(), Some(0), "{dialect:?}");
        }
    }

    /// Where the open's time counts from the dial, the handshake has what the dial left of it, and is
    /// given up at its end: a dial that took 600 ms of 1000 leaves 400. The CONTROL is a session
    /// whose times count from the link. Turned red by a handshake timed from its link whatever the
    /// times say (`LinkInput::DialMade` in `dialing`).
    #[cfg(feature = "link-times")]
    #[test]
    fn a_handshake_has_what_its_dial_left_where_the_open_counts_from_the_dial() {
        use crate::wire_dialect::WireDialect;

        for (dialect, over_ms) in [(WireDialect::Zenoh, 1000), (WireDialect::Pico, 1600)] {
            let mut slot = MaybeUninit::uninit();
            let times = LinkTimes {
                open_counts: OpenCounts::of(dialect),
                ..TIMES
            };
            let link = made(&mut slot, times, 2);
            link.input(LinkInput::Open, 0);
            link.input(LinkInput::DialPending, 0);
            assert!(link.input(LinkInput::DialMade, 600 * MS).begin_handshake());
            assert!(link.input(LinkInput::HandshakeBegun, 600 * MS).is_empty());
            assert!(link.input(LinkInput::Tick, over_ms * MS - 1).is_empty());
            let over = link.input(LinkInput::Tick, over_ms * MS);
            assert_eq!(over.end_handshake(), Some(0), "{dialect:?}");
            assert_eq!(over.dial(), Some(1), "{dialect:?}");
        }
    }

    /// A dial answered at once gives its handshake `open_timeout_ms` from the time the answer
    /// was read, as the engine reads the deadline after the dial.
    #[test]
    fn a_dial_answered_at_once_counts_its_handshake_from_the_answer() {
        let mut slot = MaybeUninit::uninit();
        let link = made(&mut slot, TIMES, 1);
        link.input(LinkInput::Open, 0);
        link.input(LinkInput::DialMade, 200);
        link.input(LinkInput::HandshakeBegun, 300);
        assert_eq!(
            link.phase(),
            LinkPhase::Handshaking {
                row: 0,
                deadline_us: 200 + 1000 * MS,
            }
        );
    }

    /// A handshake is given up at its deadline and not before, or when its link ends first: its
    /// task is ended and the next endpoint dialled. Turned red by a deadline compared with `>`.
    #[test]
    fn a_handshake_is_given_up_at_its_deadline_or_its_end_for_the_next_endpoint() {
        for ended in [false, true] {
            let mut slot = MaybeUninit::uninit();
            let link = made(&mut slot, TIMES, 2);
            link.input(LinkInput::Open, 0);
            link.input(LinkInput::DialMade, 0);
            link.input(LinkInput::HandshakeBegun, 0);
            let deadline = 1000 * MS;
            if ended {
                let over = link.input(LinkInput::Ended, 5);
                assert_eq!(over.end_handshake(), Some(0));
                assert_eq!(over.dial(), Some(1));
            } else {
                assert!(link.input(LinkInput::Tick, deadline - 1).is_empty());
                let over = link.input(LinkInput::Tick, deadline);
                assert_eq!(over.end_handshake(), Some(0));
                assert_eq!(over.dial(), Some(1));
                assert!(!over.lose());
                assert!(!over.ends_session());
            }
            assert_eq!(link.phase(), LinkPhase::Dialing { row: 1 });
        }
    }

    /// A dial under way that is not answered by its deadline is given up for the next endpoint;
    /// one refused is given up at once.
    #[test]
    fn an_unanswered_dial_is_given_up_at_its_deadline_and_a_refused_one_at_once() {
        let mut slot = MaybeUninit::uninit();
        let link = made(&mut slot, TIMES, 3);
        link.input(LinkInput::Open, 0);
        link.input(LinkInput::DialPending, 0);
        assert!(link.input(LinkInput::Tick, 1000 * MS - 1).is_empty());
        assert_eq!(link.input(LinkInput::Tick, 1000 * MS).dial(), Some(1));
        assert_eq!(
            link.input(LinkInput::DialRefused, 1000 * MS).dial(),
            Some(2)
        );
        assert_eq!(link.phase(), LinkPhase::Dialing { row: 2 });
    }

    /// An open that no endpoint answers ends the session, whatever its `redial_ms`: a session
    /// dials again only a link it had. Turned red by a backoff before the link was ever up
    /// (`LinkData::redials` without `has_been_up`).
    #[test]
    fn an_open_no_endpoint_answers_ends_the_session() {
        let mut slot = MaybeUninit::uninit();
        let link = made(&mut slot, TIMES, 2);
        link.input(LinkInput::Open, 0);
        assert_eq!(link.input(LinkInput::DialRefused, 1).dial(), Some(1));
        let last = link.input(LinkInput::DialRefused, 2);
        assert!(last.ends_session());
        assert!(!last.backs_off());
        assert_eq!(last.dial(), None);
        assert_eq!(link.phase(), LinkPhase::Closed);
        assert!(
            link.input(LinkInput::Open, 3).is_empty(),
            "a closed link stays so"
        );
    }

    /// A session with no endpoint to dial is ended at its open.
    #[test]
    fn a_session_with_no_endpoint_ends_at_its_open() {
        let mut slot = MaybeUninit::uninit();
        let link = made(&mut slot, TIMES, 0);
        let open = link.input(LinkInput::Open, 0);
        assert!(open.ends_session());
        assert_eq!(open.dial(), None);
        assert_eq!(link.phase(), LinkPhase::Closed);
    }

    /// The order a lease that ran out sets off: the lost link is lost first and the first
    /// endpoint dialled again once its departure is told; once every endpoint is refused the
    /// session waits `redial_ms` counted from the input that ended the dials, not from the loss,
    /// and dials the first endpoint again at the end of the wait and not before. Turned red by a
    /// wait counted from the loss (`walk`'s `now_us`), or a loss that waits before it dials.
    #[test]
    fn a_lease_that_runs_out_loses_the_link_dials_at_once_then_backs_off_from_the_last_dial() {
        let mut slot = MaybeUninit::uninit();
        let link = made(&mut slot, TIMES, 2);
        bring_up(link, 0);
        let lease_out = 50_000 * MS;
        let lost = link.input(LinkInput::Ended, lease_out);
        assert!(lost.lose());
        assert!(!lost.ends_session());
        assert!(!lost.backs_off());
        assert_eq!(redial_of(link, lost, lease_out).dial(), Some(0));
        // A refused dial may block for seconds before it answers.
        let first = lease_out + 3000 * MS;
        assert_eq!(link.input(LinkInput::DialRefused, first).dial(), Some(1));
        let last = first + 500 * MS;
        let off = link.input(LinkInput::DialRefused, last);
        assert!(off.backs_off());
        assert!(!off.ends_session());
        let until = last + 5000 * MS;
        assert_eq!(link.phase(), LinkPhase::Backoff { until_us: until });
        assert_eq!(link.wake_at(last), Some(until));
        assert!(link.input(LinkInput::Tick, until - 1).is_empty());
        let again = link.input(LinkInput::Tick, until);
        assert_eq!(again.dial(), Some(0));
        assert_eq!(link.phase(), LinkPhase::Dialing { row: 0 });
    }

    /// A session that dials none again ends when its established link ends, after the link is
    /// lost.
    #[test]
    fn a_lost_link_ends_a_session_that_dials_none_again() {
        let mut slot = MaybeUninit::uninit();
        let times = LinkTimes {
            redial_ms: None,
            ..TIMES
        };
        let link = made(&mut slot, times, 2);
        bring_up(link, 0);
        let lost = link.input(LinkInput::Ended, 9);
        assert!(lost.lose());
        assert!(lost.ends_session());
        assert_eq!(lost.dial(), None);
        assert_eq!(link.phase(), LinkPhase::Closed);
    }

    /// A link told to rest once lost goes on without its node where it dials none again: the
    /// lost link is let go of and its life rests, no session ended and nothing dialled, where the
    /// CONTROL, a link not told so, ends the session. Turned red by `lost` ending the session past
    /// `rests_lost`, or resting a link not told to.
    #[test]
    fn a_link_told_to_rest_once_lost_goes_on_without_it() {
        let times = LinkTimes {
            redial_ms: None,
            ..TIMES
        };
        for rests in [false, true] {
            let mut slot = MaybeUninit::uninit();
            let link = made(&mut slot, times, 1);
            if rests {
                link.rest_when_lost();
            }
            bring_up(link, 0);
            let lost = link.input(LinkInput::Ended, 9);
            assert!(lost.lose(), "rests {rests}");
            assert_eq!(lost.ends_session(), !rests, "rests {rests}");
            assert_eq!(lost.rests(), rests);
            assert!(!lost.removes(), "the dial role's face stays");
            assert_eq!(lost.dial(), None);
            assert_eq!(link.phase(), LinkPhase::Closed);
        }
    }

    /// A walk told to go over more rows dials each of them before it ends, and one left at its
    /// first count (the CONTROL) ends past it: what a dial role whose endpoints a lookup writes
    /// reads. Turned red by `walk` reading the count the link was built with.
    #[test]
    fn a_walk_goes_over_the_rows_it_was_last_told() {
        let times = LinkTimes {
            redial_ms: None,
            ..TIMES
        };
        let mut slot = MaybeUninit::uninit();
        let control = made(&mut slot, times, 1);
        assert_eq!(control.input(LinkInput::Open, 0).dial(), Some(0));
        assert!(
            control.input(LinkInput::DialRefused, 1).ends_session(),
            "CONTROL: one row"
        );
        let mut slot = MaybeUninit::uninit();
        let link = made(&mut slot, times, 1);
        assert_eq!(link.input(LinkInput::Open, 0).dial(), Some(0));
        link.walk_over(3);
        assert_eq!(link.input(LinkInput::DialRefused, 1).dial(), Some(1));
        assert_eq!(link.input(LinkInput::DialRefused, 2).dial(), Some(2));
        let past = link.input(LinkInput::DialRefused, 3);
        assert_eq!(past.dial(), None);
        assert!(past.ends_session(), "past the third row");
    }

    /// A dial under way held to a later deadline is given up there and not at the open's
    /// timeout, and once the walk is told its rows the dial begun in its place is given the open's
    /// timeout from its own report. Turned red by `hold_dial_until` moving nothing, or by
    /// `walk_over` leaving the dial's stage as it was.
    #[test]
    fn a_dial_held_to_a_lookups_budget_is_given_up_there_and_its_successor_has_its_own() {
        let times = LinkTimes {
            redial_ms: None,
            ..TIMES
        };
        let mut slot = MaybeUninit::uninit();
        let control = made(&mut slot, times, 1);
        control.input(LinkInput::Open, 0);
        assert!(control.input(LinkInput::DialPending, 0).is_empty());
        assert_eq!(
            control.input(LinkInput::Tick, 1000 * MS).gives_up_dial(),
            Some(0),
            "CONTROL: given up at the open's timeout"
        );
        let mut slot = MaybeUninit::uninit();
        let link = made(&mut slot, times, 1);
        link.input(LinkInput::Open, 0);
        assert!(link.input(LinkInput::DialPending, 0).is_empty());
        link.hold_dial_until(3000 * MS);
        assert_eq!(link.wake_at(2999 * MS), Some(2999 * MS + MS));
        assert!(link.input(LinkInput::Tick, 2000 * MS).is_empty());
        link.walk_over(2);
        assert_eq!(link.wake_at(2000 * MS), Some(2000 * MS), "owed a report");
        assert!(link.input(LinkInput::DialPending, 2000 * MS).is_empty());
        assert!(
            link.input(LinkInput::Tick, 2999 * MS).is_empty(),
            "the dial in the lookup's place is not held to the lookup's budget"
        );
        assert_eq!(
            link.input(LinkInput::Tick, 3000 * MS).gives_up_dial(),
            Some(0),
            "the open's timeout from its report"
        );
        let mut slot = MaybeUninit::uninit();
        let idle = made(&mut slot, times, 1);
        idle.hold_dial_until(1);
        assert_eq!(idle.wake_at(0), None, "no dial under way, nothing held");
    }

    /// A handshake over at the last endpoint ends its task and backs off once the link has been
    /// up, or ends the session when the session dials none again.
    #[test]
    fn a_handshake_over_at_the_last_endpoint_backs_off_or_ends() {
        for redial_ms in [NonZeroU64::new(5000), None] {
            let mut slot = MaybeUninit::uninit();
            let link = made(&mut slot, LinkTimes { redial_ms, ..TIMES }, 1);
            bring_up(link, 0);
            let lost = link.input(LinkInput::Ended, 10);
            if redial_ms.is_none() {
                assert!(lost.ends_session());
                continue;
            }
            assert_eq!(redial_of(link, lost, 10).dial(), Some(0));
            link.input(LinkInput::DialMade, 20);
            link.input(LinkInput::HandshakeBegun, 20);
            let over = link.input(LinkInput::Ended, 30);
            assert_eq!(over.end_handshake(), Some(0));
            assert!(over.backs_off());
            assert_eq!(
                link.phase(),
                LinkPhase::Backoff {
                    until_us: 30 + 5000 * MS,
                }
            );
        }
    }

    /// A handshake that cannot begin for its endpoint's reason goes on to the next endpoint; one
    /// that cannot for a reason every endpoint would meet dials none further; one that cannot for
    /// want of entropy ends the session even where it would dial again.
    #[test]
    fn a_handshake_that_cannot_begin_goes_on_stops_the_walk_or_ends() {
        let mut slot = MaybeUninit::uninit();
        let link = made(&mut slot, TIMES, 3);
        link.input(LinkInput::Open, 0);
        link.input(LinkInput::DialMade, 0);
        let next = link.input(LinkInput::HandshakeRefused(Refused::Endpoint), 1);
        assert_eq!(next.dial(), Some(1));
        assert_eq!(
            next.end_handshake(),
            None,
            "no handshake began, so none is ended"
        );
        link.input(LinkInput::DialMade, 2);
        let task = link.input(LinkInput::HandshakeRefused(Refused::Task), 3);
        assert!(
            task.ends_session(),
            "before the link was up, no wait follows"
        );
        assert_eq!(task.dial(), None);

        let mut slot = MaybeUninit::uninit();
        let link = made(&mut slot, TIMES, 3);
        bring_up(link, 0);
        let lost = link.input(LinkInput::Ended, 1);
        redial_of(link, lost, 1);
        link.input(LinkInput::DialMade, 2);
        assert!(link
            .input(LinkInput::HandshakeRefused(Refused::Task), 3)
            .backs_off());

        let mut slot = MaybeUninit::uninit();
        let link = made(&mut slot, TIMES, 3);
        bring_up(link, 0);
        let lost = link.input(LinkInput::Ended, 1);
        redial_of(link, lost, 1);
        link.input(LinkInput::DialMade, 2);
        let fatal = link.input(LinkInput::HandshakeRefused(Refused::Fatal), 3);
        assert!(fatal.ends_session());
        assert_eq!(link.phase(), LinkPhase::Closed);
    }

    /// A handshake read completed and ended at one look is established first, and lost at the
    /// next input.
    #[test]
    fn an_established_handshake_whose_link_ended_comes_up_then_is_lost() {
        let mut slot = MaybeUninit::uninit();
        let link = made(&mut slot, TIMES, 1);
        link.input(LinkInput::Open, 0);
        link.input(LinkInput::DialMade, 0);
        link.input(LinkInput::HandshakeBegun, 0);
        assert!(link.input(LinkInput::Established, 5).bring_up());
        let lost = link.input(LinkInput::Ended, 5);
        assert!(lost.lose());
        assert_eq!(redial_of(link, lost, 5).dial(), Some(0));
    }

    /// A look at a link in its handshake reads it established before its end, so a handshake
    /// that completed is established even when its link ended after; ended, or at its deadline,
    /// the handshake is over. Turned red by an end read before the establishment, or a handshake
    /// read over that neither ended nor passed its deadline (`UnicastLink::read_link`).
    #[test]
    fn a_look_at_a_handshake_reads_it_established_before_its_end_and_over_at_its_deadline() {
        let mut slot = MaybeUninit::uninit();
        let link = made(&mut slot, TIMES, 1);
        link.input(LinkInput::Open, 0);
        link.input(LinkInput::DialMade, 0);
        link.input(LinkInput::HandshakeBegun, 0);
        let LinkPhase::Handshaking { deadline_us, .. } = link.phase() else {
            panic!("the handshake runs: {:?}", link.phase());
        };
        let read = |now_us: u64, established: bool, ended: bool| {
            link.read_link(now_us, || established, || ended)
        };
        assert_eq!(
            read(10, true, true),
            LinkRead {
                input: LinkInput::Established,
                over: false,
            },
            "completed, then ended: established first"
        );
        assert_eq!(
            read(10, false, true),
            LinkRead {
                input: LinkInput::Ended,
                over: true,
            }
        );
        assert_eq!(read(10, false, false), LinkRead::NOTHING);
        assert_eq!(
            read(deadline_us, false, false),
            LinkRead {
                input: LinkInput::Tick,
                over: true,
            },
            "over at its deadline"
        );
    }

    /// A look asks a link's establishment only while its handshake runs: an idle link and one
    /// that is up are read by their end alone, and never over. Turned red by an establishment
    /// asked at every look, which would cost each look of an up link a read of its session, or
    /// an end read as a handshake over outside one.
    #[test]
    fn a_look_asks_a_links_establishment_only_in_its_handshake() {
        let mut slot = MaybeUninit::uninit();
        let link = made(&mut slot, TIMES, 1);
        let asked = core::cell::Cell::new(0_u32);
        let established = || {
            asked.set(asked.get() + 1);
            true
        };
        assert_eq!(link.read_link(0, established, || false), LinkRead::NOTHING);
        bring_up(link, 0);
        assert_eq!(link.read_link(5, established, || false), LinkRead::NOTHING);
        assert_eq!(
            link.read_link(5, established, || true),
            LinkRead {
                input: LinkInput::Ended,
                over: false,
            },
            "an up link whose pump ended"
        );
        assert_eq!(asked.get(), 0, "no look outside a handshake asked");
    }

    /// A close lets go of the dial under way or of the link, and of nothing in a wait; an
    /// established link it ends is lost first, as any ended link is, with no end of the session
    /// asked; a closed link moves no more.
    #[test]
    fn a_close_lets_go_of_a_dial_or_a_link_and_closes() {
        let mut slot = MaybeUninit::uninit();
        let dialing = made(&mut slot, TIMES, 1);
        dialing.input(LinkInput::Open, 0);
        assert!(dialing.input(LinkInput::Close, 1).let_go());
        assert_eq!(dialing.phase(), LinkPhase::Closed);
        assert!(dialing.input(LinkInput::Close, 2).is_empty());

        let mut slot = MaybeUninit::uninit();
        let up = made(&mut slot, TIMES, 1);
        bring_up(up, 0);
        let close = up.input(LinkInput::Close, 1);
        assert!(close.let_go());
        assert!(close.lose(), "the close ends the established link");
        assert!(!close.ends_session());
        assert_eq!(up.phase(), LinkPhase::Closed);
        assert!(up.input(LinkInput::Ended, 2).is_empty());

        let mut slot = MaybeUninit::uninit();
        let waiting = made(&mut slot, TIMES, 1);
        bring_up(waiting, 0);
        let lost = waiting.input(LinkInput::Ended, 1);
        redial_of(waiting, lost, 1);
        waiting.input(LinkInput::DialRefused, 2);
        assert!(matches!(waiting.phase(), LinkPhase::Backoff { .. }));
        assert!(waiting.input(LinkInput::Close, 3).is_empty());
        assert_eq!(waiting.phase(), LinkPhase::Closed);
    }

    /// A face taken beside the dial role's, from a link accepted on a port.
    fn taken(slot: &mut MaybeUninit<UnicastLink>, endpoints: usize) -> &mut UnicastLink {
        UnicastLink::init_in(slot, TIMES, LinkRole::Taken, endpoints)
    }

    /// An accepted link runs its handshake until the link ends, whatever the time: a look made late
    /// says nothing of the peer, whose silence the session's machine judges. Its end takes the face
    /// out, ending no session and dialling nothing. Turned red by a life that gives an accepted
    /// handshake up by a time of its own, or a taken face that walks the endpoints (`walk` without
    /// its role).
    #[test]
    fn an_accepted_link_runs_until_its_link_ends_then_its_face_goes() {
        let mut slot = MaybeUninit::uninit();
        let link = taken(&mut slot, 2);
        assert!(link.input(LinkInput::Taken, 100).is_empty());
        assert_eq!(
            link.phase(),
            LinkPhase::Handshaking {
                row: 0,
                deadline_us: u64::MAX,
            }
        );
        let late = 1_000_000 * MS;
        assert!(link.input(LinkInput::HandshakeBegun, late).is_empty());
        assert!(link.input(LinkInput::Tick, late + 1).is_empty());
        let over = link.input(LinkInput::Ended, late + 2);
        assert_eq!(over.end_handshake(), Some(0));
        assert!(over.removes());
        assert!(!over.ends_session());
        assert_eq!(over.dial(), None);
        assert_eq!(link.phase(), LinkPhase::Closed);
    }

    /// A taken face's established link that ends takes the face with it, whatever the session's
    /// `redial_ms`; the dial role's lost link is never `removes`.
    #[test]
    fn a_taken_faces_lost_link_takes_the_face_and_dials_nothing() {
        let mut slot = MaybeUninit::uninit();
        let link = taken(&mut slot, 2);
        link.input(LinkInput::Taken, 0);
        assert!(link.input(LinkInput::Established, 1).bring_up());
        let lost = link.input(LinkInput::Ended, 2);
        assert!(lost.lose());
        assert!(lost.removes());
        assert!(!lost.ends_session());
        assert_eq!(lost.dial(), None);

        let mut slot = MaybeUninit::uninit();
        let dial = made(&mut slot, TIMES, 2);
        bring_up(dial, 0);
        assert!(!dial.input(LinkInput::Ended, 1).removes());
    }

    /// An attached endpoint is dialled once: a refusal takes its face out and ends no session.
    #[test]
    fn an_attached_face_is_dialled_once() {
        let mut slot = MaybeUninit::uninit();
        let link = taken(&mut slot, 1);
        assert_eq!(link.input(LinkInput::Open, 0).dial(), Some(0));
        let refused = link.input(LinkInput::DialRefused, 1);
        assert!(refused.removes());
        assert!(!refused.ends_session());
        assert_eq!(refused.dial(), None);
        assert_eq!(link.phase(), LinkPhase::Closed);
    }

    /// A taken face whose times carry a retry is still dialled once: an attached endpoint names
    /// none of the session's rows to dial again. Turned red by a retry that reaches the taken
    /// role (`walk` without its role first).
    #[test]
    fn a_taken_face_is_dialled_once_whatever_its_retry() {
        let mut slot = MaybeUninit::uninit();
        let times = LinkTimes {
            open_retry: OpenRetry::Endless,
            ..TIMES
        };
        let link = UnicastLink::init_in(&mut slot, times, LinkRole::Taken, 1);
        assert_eq!(link.input(LinkInput::Open, 0).dial(), Some(0));
        let refused = link.input(LinkInput::DialRefused, 1);
        assert!(refused.removes());
        assert!(!refused.backs_off());
    }

    /// The pace of a retry: 100 ms, then each wait twice the last up to 1000 ms, the last cut to
    /// what is left of the bound and none once it passed; a bound of `0` gives none, and no
    /// bound never ends. Turned red by a pace that starts elsewhere, grows past 1000 ms, or
    /// waits past the bound.
    #[test]
    fn a_retry_is_paced_as_pico_paces_it() {
        let mut endless = RetryPace::from(OpenRetry::Endless, PaceRule::PICO, 0);
        let waits: Vec<_> = (0..7)
            .map(|_| endless.next_wait_us(u64::MAX - 1).map(|us| us / MS))
            .collect();
        assert_eq!(
            waits,
            [100, 200, 400, 800, 1000, 1000, 1000].map(Some).to_vec()
        );
        let mut once = RetryPace::from(OpenRetry::Once, PaceRule::PICO, 50);
        assert_eq!(once.next_wait_us(50), None);
        let mut bounded = RetryPace::from(OpenRetry::For { ms: 250 }, PaceRule::PICO, 0);
        assert_eq!(bounded.next_wait_us(0), Some(100 * MS));
        assert_eq!(
            bounded.next_wait_us(100 * MS),
            Some(150 * MS),
            "cut to the bound"
        );
        assert_eq!(bounded.next_wait_us(250 * MS), None);
        bounded.end();
        assert_eq!(bounded.next_wait_us(0), None, "its tries ended");
    }

    /// A schedule a configuration states paces a retry by its own first wait, factor and longest
    /// wait, and zenoh-pico's rule stated as one paces as zenoh-pico does. Turned red by a pace
    /// that ignores the stated first wait, factor or ceiling.
    #[cfg(feature = "retry-schedule")]
    #[test]
    fn a_stated_schedule_paces_a_retry_by_its_own_waits() {
        let waits = |rule: PaceRule| {
            let mut pace = RetryPace::from(OpenRetry::Endless, rule, 0);
            (0..5)
                .map(|_| pace.next_wait_us(u64::MAX - 1).map(|us| us / MS))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            waits(PaceRule::of(
                crate::retry_period::RetryPolicy::ZENOH_DEFAULT
            )),
            [1000, 2000, 4000, 4000, 4000].map(Some).to_vec()
        );
        assert_eq!(
            waits(PaceRule::of(crate::retry_period::RetryPolicy {
                period_init_ms: 300,
                period_max_ms: 0,
                period_increase_factor: 1.5,
            })),
            [300, 450, 675, 1012, 1518].map(Some).to_vec(),
            "no ceiling, a factor that is not a power of two"
        );
        assert_eq!(
            waits(PaceRule::PICO),
            [100, 200, 400, 800, 1000].map(Some).to_vec()
        );
    }

    /// The end of the time a stated schedule's retry has ends its tries: a wait it cuts, and one
    /// over at that very instant, is followed by no dial, and the life ends as one whose last dial
    /// was refused does, the session ending with it, resting where it goes on without the link, or
    /// the face added going. A dial before the end is made, and its link may come up. The CONTROL
    /// is zenoh-pico's rule, whose cut wait is followed by one more dial. Turned red by a wait that
    /// always dials (`RetryPace::tries_at`), or by a life that ends before its time is over.
    #[cfg(feature = "retry-schedule")]
    #[test]
    fn a_stated_schedules_retry_dials_nothing_at_the_end_of_its_time() {
        let every = |period_init_ms| {
            PaceRule::of(crate::retry_period::RetryPolicy {
                period_init_ms,
                period_max_ms: 0,
                period_increase_factor: 1.0,
            })
        };
        let bounded = |pace| LinkTimes {
            open_retry: OpenRetry::For { ms: 250 },
            pace,
            ..TIMES
        };
        // The instants, in milliseconds, of the dials after the first, and the one past which
        // nothing is waited for.
        let dialled = |link: &mut UnicastLink| {
            link.input(LinkInput::Open, 0);
            let mut again = Vec::new();
            let mut off = link.input(LinkInput::DialRefused, 0);
            let mut now = 0;
            while off.backs_off() {
                let LinkPhase::Backoff { until_us } = link.phase() else {
                    panic!("backed off, and not waiting: {:?}", link.phase());
                };
                assert!(link.input(LinkInput::Tick, until_us - 1).is_empty());
                now = until_us;
                off = link.input(LinkInput::Tick, now);
                if off.dial().is_some() {
                    again.push(now / MS);
                    off = link.input(LinkInput::DialRefused, now);
                }
            }
            (again, now / MS, off)
        };
        for (pace, dials) in [
            (every(100), &[100, 200][..]),
            (every(125), &[125]),
            (every(250), &[]),
            (every(86_400_000), &[]),
            (PaceRule::PICO, &[100, 250]),
        ] {
            let mut slot = MaybeUninit::uninit();
            let (again, over_ms, end) = dialled(made(&mut slot, bounded(pace), 1));
            assert_eq!(again, dials, "{pace:?}");
            assert_eq!(over_ms, 250, "{pace:?}: its whole time is waited out");
            assert!(end.ends_session() && end.dial().is_none(), "{pace:?}");
        }

        let mut slot = MaybeUninit::uninit();
        let resting = made(&mut slot, bounded(every(250)), 1);
        resting.rest_when_unreached();
        resting.input(LinkInput::Open, 0);
        assert!(resting.input(LinkInput::DialRefused, 0).backs_off());
        for at_ms in [250, 500] {
            let again = resting.input(LinkInput::Tick, at_ms * MS);
            assert_eq!(again.dial(), Some(0), "the session goes on without it");
            assert!(resting
                .input(LinkInput::DialRefused, at_ms * MS)
                .backs_off());
        }

        let mut slot = MaybeUninit::uninit();
        let added = UnicastLink::init_in(
            &mut slot,
            bounded(every(250)),
            LinkRole::Added { row: 0 },
            1,
        );
        let (_, over_ms, end) = dialled(added);
        assert!(end.removes() && !end.ends_session());
        assert_eq!(over_ms, 250);

        #[cfg(feature = "carries-connect-holds-endpoint")]
        {
            let mut slot = MaybeUninit::uninit();
            let times = LinkTimes {
                holds_retried_endpoint: true,
                ..bounded(every(200))
            };
            let (again, over_ms, end) = dialled(made(&mut slot, times, 2));
            assert_eq!(again, [200], "an endpoint held");
            assert_eq!(over_ms, 250);
            assert!(end.ends_session());
        }

        let mut slot = MaybeUninit::uninit();
        let answered = made(&mut slot, bounded(every(249)), 1);
        answered.input(LinkInput::Open, 0);
        answered.input(LinkInput::DialRefused, 0);
        assert_eq!(answered.input(LinkInput::Tick, 249 * MS).dial(), Some(0));
        answered.input(LinkInput::DialMade, 249 * MS);
        answered.input(LinkInput::HandshakeBegun, 249 * MS);
        assert!(answered.input(LinkInput::Established, 249 * MS).bring_up());
    }

    /// With a stated schedule a session that dials again waits `redial_ms` after the first
    /// round that fails, each next round the last wait grown by the rule up to its longest, and
    /// `redial_ms` again once a link was up, as zenoh's re-dial of a lost peer builds its period
    /// on each outage. Turned red by a round that does not grow, grows past the ceiling, or keeps
    /// its growth past a link that came up.
    #[cfg(all(feature = "retry-schedule", feature = "carries-reconnect-pace"))]
    #[test]
    fn a_session_that_dials_again_waits_longer_each_round_until_a_link_is_up() {
        let mut slot = MaybeUninit::uninit();
        let times = LinkTimes {
            redial_ms: NonZeroU64::new(1000),
            pace: PaceRule::of(crate::retry_period::RetryPolicy::ZENOH_DEFAULT),
            reconnect: Reconnect::IMMEDIATE_BACKOFF,
            ..TIMES
        };
        let link = made(&mut slot, times, 1);
        bring_up(link, 0);
        let lost = link.input(LinkInput::Ended, 10);
        assert_eq!(redial_of(link, lost, 10).dial(), Some(0));
        let mut now = 20;
        for wait_ms in [1000, 2000, 4000, 4000] {
            assert!(link.input(LinkInput::DialRefused, now).backs_off());
            let until = now + wait_ms * MS;
            assert_eq!(link.phase(), LinkPhase::Backoff { until_us: until });
            assert_eq!(link.input(LinkInput::Tick, until).dial(), Some(0));
            now = until;
        }
        link.input(LinkInput::DialMade, now);
        link.input(LinkInput::HandshakeBegun, now);
        link.input(LinkInput::Established, now);
        let lost = link.input(LinkInput::Ended, now + 1);
        assert_eq!(redial_of(link, lost, now + 1).dial(), Some(0));
        assert!(link.input(LinkInput::DialRefused, now + 2).backs_off());
        assert_eq!(
            link.phase(),
            LinkPhase::Backoff {
                until_us: now + 2 + 1000 * MS
            },
            "a new outage waits the first period again"
        );
    }

    /// Without a stated schedule, or a pace that grows it, a session that dials again waits
    /// `redial_ms` each round.
    #[cfg(not(all(feature = "retry-schedule", feature = "carries-reconnect-pace")))]
    #[test]
    fn a_session_that_dials_again_waits_the_same_each_round() {
        let mut slot = MaybeUninit::uninit();
        let link = made(&mut slot, TIMES, 1);
        bring_up(link, 0);
        let lost = link.input(LinkInput::Ended, 10);
        assert_eq!(redial_of(link, lost, 10).dial(), Some(0));
        let mut now = 20;
        for _ in 0..3 {
            assert!(link.input(LinkInput::DialRefused, now).backs_off());
            let until = now + 5000 * MS;
            assert_eq!(link.phase(), LinkPhase::Backoff { until_us: until });
            assert_eq!(link.input(LinkInput::Tick, until).dial(), Some(0));
            now = until;
        }
    }

    /// A session whose reconnect waits before its first dial after a loss (fixed-interval,
    /// after-peer-lease) lets its link go at the loss and dials nothing until the wait is over,
    /// counted from the loss, or, where departures are held, from the departure's telling, so
    /// the next arrival still comes after it; then it dials the first endpoint, and each round
    /// after waits `redial_ms`. CONTROL: at a first wait of 0 the same loss dials at once. Turned
    /// red by a wait not armed (`UnicastLink::lost` raising `link.lost`), armed from another
    /// time, or a dial before it is over.
    #[cfg(feature = "carries-reconnect-pace")]
    #[test]
    fn a_session_that_waits_before_its_first_redial_dials_once_the_wait_is_over() {
        const FIRST_MS: u64 = 300;
        let waiting = LinkTimes {
            reconnect: Reconnect {
                first_ms: FIRST_MS,
                ..Reconnect::AT_ONCE
            },
            ..TIMES
        };
        let mut slot = MaybeUninit::uninit();
        let link = made(&mut slot, waiting, 2);
        bring_up(link, 0);
        let lost = link.input(LinkInput::Ended, 10 * MS);
        assert!(lost.lose(), "the link is let go of at the loss");
        assert_eq!(lost.dial(), None, "nothing is dialled at the loss");
        #[cfg(feature = "face-departures")]
        let armed_at = {
            assert!(lost.departs(), "the lost link departs first");
            let told = link.input(LinkInput::DepartureTold, 20 * MS);
            assert_eq!(
                told.dial(),
                None,
                "nothing is dialled at the departure either"
            );
            20 * MS
        };
        #[cfg(not(feature = "face-departures"))]
        let armed_at = 10 * MS;
        let until = armed_at + FIRST_MS * MS;
        assert_eq!(link.phase(), LinkPhase::Backoff { until_us: until });
        assert_eq!(link.input(LinkInput::Tick, until - 1).dial(), None);
        assert_eq!(link.input(LinkInput::Tick, until).dial(), Some(0));
        assert!(link.input(LinkInput::DialRefused, until).dial() == Some(1));
        assert!(link.input(LinkInput::DialRefused, until + 1).backs_off());
        assert_eq!(
            link.phase(),
            LinkPhase::Backoff {
                until_us: until + 1 + 5000 * MS
            },
            "a round after the first waits the redial"
        );
        let mut slot = MaybeUninit::uninit();
        let at_once = made(&mut slot, TIMES, 2);
        bring_up(at_once, 0);
        let lost = at_once.input(LinkInput::Ended, 10 * MS);
        assert_eq!(
            redial_of(at_once, lost, 10 * MS).dial(),
            Some(0),
            "CONTROL: a first wait of 0 dials at once"
        );
    }

    /// A client's open that holds the endpoint it retries dials that endpoint again, alone, at
    /// the pace of its retry, and ends once the retry is over without dialling the one after it,
    /// as zenoh's client connect retries one endpoint until its timeout
    /// (`zenoh/src/net/runtime/orchestrator.rs` @ `.peers_connector_retry(peers_to_retry, false)`);
    /// a dial again that answers brings the link up through it. The CONTROL is the same open
    /// without the hold, which dials the second endpoint at once, and the hold under an open with
    /// no retry, which dials each endpoint once. Turned red by a hold that walks on
    /// (`UnicastLink::walk`), or one that outlives the retry (`UnicastLink::hold`).
    #[cfg(feature = "carries-connect-holds-endpoint")]
    #[test]
    fn a_held_open_dials_its_endpoint_again_until_its_retry_is_over() {
        let times = LinkTimes {
            open_retry: OpenRetry::For { ms: 250 },
            holds_retried_endpoint: true,
            ..TIMES
        };
        let mut slot = MaybeUninit::uninit();
        let link = made(&mut slot, times, 2);
        assert_eq!(link.input(LinkInput::Open, 0).dial(), Some(0));
        let off = link.input(LinkInput::DialRefused, 1);
        assert!(off.backs_off());
        assert_eq!(
            off.dial(),
            None,
            "the endpoint after the held one is not dialled"
        );
        assert_eq!(
            link.phase(),
            LinkPhase::Backoff {
                until_us: 1 + 100 * MS
            }
        );
        assert!(!link.open_settled(), "an open waits through the hold");
        assert_eq!(link.input(LinkInput::Tick, 1 + 100 * MS).dial(), Some(0));
        link.input(LinkInput::DialRefused, 2 + 100 * MS);
        assert_eq!(
            link.phase(),
            LinkPhase::Backoff { until_us: 250 * MS },
            "the second wait is cut to the bound"
        );
        assert_eq!(link.input(LinkInput::Tick, 250 * MS).dial(), Some(0));
        let last = link.input(LinkInput::DialRefused, 250 * MS + 1);
        assert_eq!(last.dial(), None);
        assert!(last.ends_session(), "the retry is over: the open fails");
        assert_eq!(link.phase(), LinkPhase::Closed);

        let mut slot = MaybeUninit::uninit();
        let link = made(&mut slot, times, 2);
        link.input(LinkInput::Open, 0);
        link.input(LinkInput::DialRefused, 1);
        assert_eq!(link.input(LinkInput::Tick, 1 + 100 * MS).dial(), Some(0));
        assert!(link
            .input(LinkInput::DialMade, 2 + 100 * MS)
            .begin_handshake());
        assert!(link
            .input(LinkInput::HandshakeBegun, 2 + 100 * MS)
            .is_empty());
        assert!(link.input(LinkInput::Established, 3 + 100 * MS).bring_up());
        assert_eq!(link.endpoint_row(), 0, "up through the endpoint held");

        let mut slot = MaybeUninit::uninit();
        let control = made(
            &mut slot,
            LinkTimes {
                holds_retried_endpoint: false,
                ..times
            },
            2,
        );
        control.input(LinkInput::Open, 0);
        assert_eq!(
            control.input(LinkInput::DialRefused, 1).dial(),
            Some(1),
            "CONTROL: without the hold the walk goes on"
        );
        let mut slot = MaybeUninit::uninit();
        let once = made(
            &mut slot,
            LinkTimes {
                open_retry: OpenRetry::Once,
                ..times
            },
            2,
        );
        once.input(LinkInput::Open, 0);
        assert_eq!(
            once.input(LinkInput::DialRefused, 1).dial(),
            Some(1),
            "CONTROL: an open with no retry dials each endpoint once"
        );
    }

    /// Under the hold an endpoint whose retry states no first wait is dialled once and the walk
    /// goes on past it, as zenoh's connect tries once an endpoint whose retry has no first period;
    /// the next endpoint is held, and once the hold's wait is over it is that endpoint that is
    /// dialled again, not the first. Turned red by a hold that waits on an endpoint stating no
    /// wait (`RoundWait::none_waits`), or a wait past which the walk starts again at the
    /// first endpoint (`LinkData::held`).
    #[cfg(all(
        feature = "carries-connect-holds-endpoint",
        feature = "link-settings",
        feature = "link-times"
    ))]
    #[test]
    fn a_held_open_walks_past_an_endpoint_that_states_no_wait_and_holds_the_next() {
        let times = LinkTimes {
            open_retry: OpenRetry::Endless,
            holds_retried_endpoint: true,
            ..TIMES
        };
        let mut slot = MaybeUninit::uninit();
        let link = made(&mut slot, times, 2);
        assert_eq!(link.input(LinkInput::Open, 0).dial(), Some(0));
        link.bound_dial(LifeTimes {
            retry: crate::link_settings::RetryStated {
                first_ms: Some(0),
                most_ms: Some(0),
                factor_bits: None,
            },
            ..LifeTimes::default()
        });
        assert_eq!(
            link.input(LinkInput::DialRefused, 1).dial(),
            Some(1),
            "an endpoint that states no wait is dialled once"
        );
        let off = link.input(LinkInput::DialRefused, 2);
        assert!(off.backs_off());
        assert_eq!(
            link.phase(),
            LinkPhase::Backoff {
                until_us: 2 + 100 * MS
            },
            "the first wait of the retry, for the endpoint held"
        );
        assert_eq!(
            link.input(LinkInput::Tick, 2 + 100 * MS).dial(),
            Some(1),
            "the endpoint held, not the first"
        );
    }

    /// A link its peer ended with a Close is dialled again unless the session takes the peer's
    /// Close as final, where the session ends as one that dials nothing again does; a link that
    /// ended otherwise is dialled again either way. Turned red by `peer-close-is-final` left
    /// unread (`UnicastLink::lost`), or read for an end the peer's Close did not make.
    #[cfg(feature = "carries-peer-close-final")]
    #[test]
    fn a_peers_close_ends_the_redial_only_where_the_session_takes_it_as_final() {
        let final_close = LinkTimes {
            reconnect: Reconnect {
                after_peer_close: false,
                ..Reconnect::AT_ONCE
            },
            ..TIMES
        };
        for (times, closed, redials) in [
            (TIMES, true, true),
            (final_close, true, false),
            (final_close, false, true),
        ] {
            let mut slot = MaybeUninit::uninit();
            let link = made(&mut slot, times, 1);
            bring_up(link, 0);
            if closed {
                link.closed_by_peer();
            }
            let lost = link.input(LinkInput::Ended, 10);
            let final_close = !times.reconnect.after_peer_close;
            assert_eq!(
                lost.ends_session(),
                !redials,
                "final {final_close}, closed {closed}"
            );
            if redials {
                assert_eq!(
                    redial_of(link, lost, 10).dial(),
                    Some(0),
                    "final {final_close}, closed {closed}"
                );
            }
        }
    }

    /// The mark of a peer's Close is the link's that was up: a link up again after it is dialled
    /// again at its own end. Turned red by a mark kept past `LinkInput::Established`.
    #[cfg(feature = "carries-peer-close-final")]
    #[test]
    fn a_peers_close_is_forgotten_once_a_link_is_up_again() {
        let final_close = LinkTimes {
            reconnect: Reconnect {
                after_peer_close: false,
                ..Reconnect::AT_ONCE
            },
            ..TIMES
        };
        let mut slot = MaybeUninit::uninit();
        let link = made(&mut slot, final_close, 1);
        bring_up(link, 0);
        let lost = link.input(LinkInput::Ended, 10);
        assert_eq!(redial_of(link, lost, 10).dial(), Some(0));
        link.closed_by_peer();
        link.input(LinkInput::DialMade, 20);
        link.input(LinkInput::HandshakeBegun, 20);
        assert!(link.input(LinkInput::Established, 20).bring_up());
        let lost = link.input(LinkInput::Ended, 30);
        assert!(
            !lost.ends_session(),
            "the new link's end is no Close of the peer's"
        );
    }

    /// In a build that carries no peer's Close as final, a Close the owner tells changes nothing:
    /// the endpoint is dialled again as after any end, and the build holds no `on` to select.
    /// Turned red by `UnicastLink::closed_by_peer` read where the domain cannot hold `on`.
    #[cfg(not(feature = "carries-peer-close-final"))]
    #[test]
    fn a_build_without_the_final_close_dials_again_after_a_peers_close() {
        const { assert!(!PEER_CLOSE_MAY_BE_FINAL) };
        let mut policy = crate::policy::SessionPolicy::defaults();
        assert!(
            policy
                .select_peer_close_is_final(crate::policy::PeerCloseIsFinal::On)
                .is_err(),
            "on is outside the domain"
        );
        let mut slot = MaybeUninit::uninit();
        let link = made(&mut slot, TIMES, 1);
        bring_up(link, 0);
        link.closed_by_peer();
        let lost = link.input(LinkInput::Ended, 10);
        assert!(!lost.ends_session(), "the Close is a loss like any other");
        assert_eq!(redial_of(link, lost, 10).dial(), Some(0));
    }

    /// The session's attempt timeout the attempt tests state, and the milliseconds a dial after a
    /// loss is then given: 200 where the build's domain holds it; where the build keeps its own
    /// value alone (a library whose limits are lent at the open, as zenoh-pico's), that value,
    /// whose 0 gives such a dial the open's timeout, as zenoh-pico's reopen runs its whole open.
    fn stated_attempt_timeout() -> (crate::limits::ReconnectAttemptTimeoutMsHeld, u64) {
        use crate::limit_binding::LimitSpec;
        use crate::limits::{ReconnectAttemptTimeoutMs, ReconnectAttemptTimeoutMsHeld};
        if ReconnectAttemptTimeoutMs::DOMAIN.is_singleton() {
            let build = ReconnectAttemptTimeoutMs::DEFAULT as u64;
            if build != 200 {
                assert!(
                    ReconnectAttemptTimeoutMsHeld::select(200).is_err(),
                    "a build that keeps its own value refuses every other"
                );
            }
            let given = if build == 0 {
                TIMES.open_timeout_ms
            } else {
                build
            };
            return (ReconnectAttemptTimeoutMsHeld::build_default(), given);
        }
        let held = ReconnectAttemptTimeoutMsHeld::select(200)
            .expect("a domain of more than one value holds 200");
        (held, 200)
    }

    /// A dial after a loss is given the session's attempt timeout where it states one, its
    /// handshake too, where the open's dials are given the open's timeout; a build that keeps an
    /// attempt timeout of 0 gives it the open's timeout. Turned red by `LinkData::deadline_from`
    /// leaving the attempt timeout unread, reading it for the open, or reading a 0 as a deadline.
    #[test]
    fn a_dial_after_a_loss_is_given_the_attempt_timeout() {
        let (attempt_timeout, given_ms) = stated_attempt_timeout();
        let mut reconnect = Reconnect::AT_ONCE;
        reconnect.attempt_timeout = attempt_timeout;
        let times = LinkTimes { reconnect, ..TIMES };
        let mut slot = MaybeUninit::uninit();
        let link = made(&mut slot, times, 1);
        assert_eq!(link.input(LinkInput::Open, 0).dial(), Some(0));
        assert!(link.input(LinkInput::DialPending, 0).is_empty());
        assert_eq!(
            link.wake_at(999_500),
            Some(1000 * MS),
            "CONTROL: the open's dial is given the open's timeout"
        );
        link.input(LinkInput::DialMade, 1);
        link.input(LinkInput::HandshakeBegun, 1);
        link.input(LinkInput::Established, 1);
        let lost = link.input(LinkInput::Ended, 10 * MS);
        assert_eq!(redial_of(link, lost, 10 * MS).dial(), Some(0));
        assert!(link.input(LinkInput::DialPending, 10 * MS).is_empty());
        assert_eq!(
            link.wake_at(10 * MS + given_ms * MS - 500),
            Some(10 * MS + given_ms * MS),
            "the dial after the loss is given the attempt timeout"
        );
    }

    /// A dial after a loss of an endpoint that states its own bound of such a dial is given that
    /// bound over the session's attempt timeout, while its first dial is given the open's timeout
    /// all the same. Turned red by `LinkData::deadline_from` reading the session's timeout over the
    /// endpoint's, or the endpoint's for the open.
    #[cfg(feature = "link-times")]
    #[test]
    fn a_dial_after_a_loss_is_given_its_endpoints_own_attempt_bound() {
        let mut reconnect = Reconnect::AT_ONCE;
        reconnect.attempt_timeout = stated_attempt_timeout().0;
        let times = LinkTimes { reconnect, ..TIMES };
        let own = LifeTimes {
            attempt_ms: Some(50),
            ..LifeTimes::default()
        };
        let mut slot = MaybeUninit::uninit();
        let link = made(&mut slot, times, 1);
        assert_eq!(link.input(LinkInput::Open, 0).dial(), Some(0));
        link.bound_dial(own);
        assert!(link.input(LinkInput::DialPending, 0).is_empty());
        assert_eq!(
            link.wake_at(999_500),
            Some(1000 * MS),
            "the open's dial is given the open's timeout"
        );
        link.input(LinkInput::DialMade, 1);
        link.input(LinkInput::HandshakeBegun, 1);
        link.input(LinkInput::Established, 1);
        let lost = link.input(LinkInput::Ended, 10 * MS);
        assert_eq!(redial_of(link, lost, 10 * MS).dial(), Some(0));
        link.bound_dial(own);
        assert!(link.input(LinkInput::DialPending, 10 * MS).is_empty());
        assert_eq!(
            link.wake_at(10 * MS + 49_500),
            Some(10 * MS + 50 * MS),
            "the endpoint's bound, not the session's"
        );
    }

    /// Under a stated schedule a session whose reconnect does not grow its waits waits
    /// `redial_ms` each round, as zenoh-pico's reopen does, where one that grows them grows them
    /// (`a_session_that_dials_again_waits_longer_each_round_until_a_link_is_up`); a build that
    /// carries no other pace than a mode's never grows them. Turned red by
    /// `LinkData::redial_wait_us` leaving `Reconnect::grows` unread.
    #[cfg(feature = "retry-schedule")]
    #[test]
    fn a_reconnect_that_does_not_grow_waits_the_same_each_round_under_a_schedule() {
        let mut slot = MaybeUninit::uninit();
        let times = LinkTimes {
            redial_ms: NonZeroU64::new(1000),
            pace: PaceRule::of(crate::retry_period::RetryPolicy::ZENOH_DEFAULT),
            reconnect: Reconnect::AT_ONCE,
            ..TIMES
        };
        let link = made(&mut slot, times, 1);
        bring_up(link, 0);
        let lost = link.input(LinkInput::Ended, 10);
        assert_eq!(redial_of(link, lost, 10).dial(), Some(0));
        let mut now = 20;
        for _ in 0..3 {
            assert!(link.input(LinkInput::DialRefused, now).backs_off());
            let until = now + 1000 * MS;
            assert_eq!(link.phase(), LinkPhase::Backoff { until_us: until });
            assert_eq!(link.input(LinkInput::Tick, until).dial(), Some(0));
            now = until;
        }
    }

    /// Each reconnect value comes to its wait between rounds and its pace: as-mode a client's
    /// at-once-then-interval and a peer's none, every other value alike for either mode, and
    /// immediate-backoff from the schedule's first wait where the open holds one; the Close
    /// policy and the attempt timeout read off the session's. Turned red by a value read as
    /// another, the mode read past as-mode, or a limit left unread (`Reconnect::of`).
    #[cfg(all(
        feature = "carries-reconnect-pace",
        feature = "carries-peer-close-final"
    ))]
    #[test]
    fn reconnect_of_reads_each_value_and_limit() {
        use crate::policy::Reconnect as Value;
        let limits = crate::limits::SessionLimits::defaults();
        let interval = NonZeroU64::new(limits.reconnect_interval_ms() as u64).expect("not zero");
        let schedule = NonZeroU64::new(250);
        let of = |value: Value, client: bool, schedule: Option<NonZeroU64>| {
            let mut policy = crate::policy::SessionPolicy::defaults();
            policy
                .select_reconnect(value)
                .expect("a test build's domain holds every value");
            Reconnect::of(&policy, &limits, client, || 4000, schedule)
        };
        let at_once = Reconnect::AT_ONCE;
        assert_eq!(of(Value::AsMode, true, schedule), Some((interval, at_once)));
        assert_eq!(of(Value::AsMode, false, schedule), None);
        for client in [true, false] {
            assert_eq!(of(Value::None, client, schedule), None);
            assert_eq!(
                of(Value::AtOnceThenInterval, client, schedule),
                Some((interval, at_once))
            );
            assert_eq!(
                of(Value::FixedInterval, client, schedule),
                Some((
                    interval,
                    Reconnect {
                        first_ms: interval.get(),
                        ..at_once
                    }
                ))
            );
            assert_eq!(
                of(Value::AfterPeerLease, client, schedule),
                Some((
                    interval,
                    Reconnect {
                        first_ms: 4000,
                        ..at_once
                    }
                ))
            );
            assert_eq!(
                of(Value::ImmediateBackoff, client, schedule),
                Some((
                    NonZeroU64::new(250).expect("not zero"),
                    Reconnect::IMMEDIATE_BACKOFF
                ))
            );
            assert_eq!(
                of(Value::ImmediateBackoff, client, None),
                Some((interval, at_once)),
                "no schedule to grow by: every round the interval"
            );
        }
        let mut policy = crate::policy::SessionPolicy::defaults();
        policy
            .select_peer_close_is_final(crate::policy::PeerCloseIsFinal::On)
            .expect("a test build's domain holds on");
        let mut stated = limits;
        stated
            .select_reconnect_attempt_timeout_ms(700)
            .expect("inside the domain");
        stated
            .select_reconnect_interval_ms(1500)
            .expect("inside the domain");
        assert_eq!(
            Reconnect::of(&policy, &stated, true, || 4000, None),
            Some((
                NonZeroU64::new(1500).expect("not zero"),
                Reconnect {
                    after_peer_close: false,
                    attempt_timeout: stated.reconnect_attempt_timeout_ms_held(),
                    ..at_once
                }
            ))
        );
        assert_eq!(stated.reconnect_attempt_timeout_ms(), 700);
    }

    /// A build that carries no pace past a mode's holds as-mode alone and none of the other
    /// values' numbers: a client dials again at once and every interval, a peer not at all, and
    /// no other value is selected, and the session's lease is never read. Turned red by a value
    /// other than as-mode let into the domain (`Domain::from_stated_carried`), a field of another
    /// value laid out in `Reconnect`, or the lease read where no value waits it out.
    #[cfg(not(feature = "carries-reconnect-pace"))]
    #[test]
    fn a_build_without_the_pace_holds_as_mode_alone() {
        use crate::policy::Reconnect as Value;
        let limits = crate::limits::SessionLimits::defaults();
        let mut policy = crate::policy::SessionPolicy::defaults();
        for value in [
            Value::None,
            Value::AtOnceThenInterval,
            Value::FixedInterval,
            Value::AfterPeerLease,
            Value::ImmediateBackoff,
        ] {
            assert!(
                policy.select_reconnect(value).is_err(),
                "{value:?} is outside the domain"
            );
        }
        let interval = NonZeroU64::new(limits.reconnect_interval_ms() as u64).expect("not zero");
        let lease_unread = || -> u64 { panic!("the lease is read where no value waits it out") };
        let of =
            |client| Reconnect::of(&policy, &limits, client, lease_unread, NonZeroU64::new(250));
        assert_eq!(of(true), Some((interval, Reconnect::AT_ONCE)));
        assert_eq!(of(false), None);
        #[cfg(not(feature = "carries-peer-close-final"))]
        assert_eq!(
            core::mem::size_of::<Reconnect>(),
            core::mem::size_of::<crate::limits::ReconnectAttemptTimeoutMsHeld>(),
            "nothing but the attempt timeout is held"
        );
    }

    /// Before its link was ever up the dial role dials its endpoints again while its open's
    /// retry lasts, at the pace's waits from the input that ended each walk, from the first
    /// endpoint; past the bound the session ends. Turned red by a retry that does not wait, waits
    /// past the bound, or ends the session while the bound lasts.
    #[test]
    fn an_open_no_endpoint_answers_dials_again_while_its_retry_lasts() {
        let mut slot = MaybeUninit::uninit();
        let times = LinkTimes {
            open_retry: OpenRetry::For { ms: 250 },
            ..TIMES
        };
        let link = made(&mut slot, times, 2);
        assert_eq!(link.input(LinkInput::Open, 0).dial(), Some(0));
        assert_eq!(link.input(LinkInput::DialRefused, 1).dial(), Some(1));
        let off = link.input(LinkInput::DialRefused, 2);
        assert!(off.backs_off());
        assert!(!off.ends_session());
        assert_eq!(
            link.phase(),
            LinkPhase::Backoff {
                until_us: 2 + 100 * MS
            }
        );
        assert!(!link.open_settled(), "an open waits through the retry");
        assert!(link.input(LinkInput::Tick, 2 + 100 * MS - 1).is_empty());
        assert_eq!(link.input(LinkInput::Tick, 2 + 100 * MS).dial(), Some(0));
        link.input(LinkInput::DialRefused, 2 + 100 * MS);
        link.input(LinkInput::DialRefused, 4 + 100 * MS);
        assert_eq!(
            link.phase(),
            LinkPhase::Backoff { until_us: 250 * MS },
            "the second wait is cut to the bound"
        );
        assert_eq!(link.input(LinkInput::Tick, 250 * MS).dial(), Some(0));
        let last = link.input(LinkInput::DialRefused, 250 * MS);
        assert!(last.ends_session(), "the endpoint after it has no time");
        assert_eq!(link.phase(), LinkPhase::Closed);
    }

    /// The life of a face added beside one of `times` opened at 0, whose open fails for no
    /// endpoint where `goes_on`.
    fn added_beside(
        slot: &mut MaybeUninit<UnicastLink>,
        times: LinkTimes,
        goes_on: bool,
    ) -> &mut UnicastLink {
        let mut first = MaybeUninit::uninit();
        let first = made(&mut first, times, 1);
        first.input(LinkInput::Open, 0);
        let left = first.open_left();
        let added = UnicastLink::init_in(slot, TIMES, LinkRole::Added { row: 0 }, 1);
        added.open_within(left, goes_on);
        added
    }

    /// The time an open's retry has is the longest an endpoint that answers nothing takes of it: each
    /// endpoint of the first round is given up when it is over from its own dial, its dial and its
    /// handshake together and one asked in turns too, the endpoint after it is dialled whatever that
    /// left, and one refused at once takes none of it, so an open of `n` endpoints ends within `n`
    /// times it. A retry ended for a refusal leaves that time, and an open timeout shorter than it is
    /// the endpoint's still. A round after the first has what is left since the open: an endpoint
    /// silent there ends the open at the time, the endpoint after it not dialled. Turned red by a
    /// first round bounded as those after it (`LinkData::end_first_round`), by a handshake given the
    /// time anew (`LinkData::deadline_from`), or by a time that bounds no dial.
    #[test]
    fn an_endpoint_that_answers_nothing_takes_the_opens_time_and_no_more() {
        let bounded = LinkTimes {
            open_retry: OpenRetry::For { ms: 250 },
            ..TIMES
        };
        #[derive(Clone, Copy, Debug, PartialEq)]
        enum Silent {
            Dial,
            Handshake,
            Turns,
        }
        // The dial begun at `from_us` is given up at `over_us`, one made 100 ms after its beginning.
        let silent = |link: &mut UnicastLink, how: Silent, from_us: u64, over_us: u64| {
            link.input(LinkInput::DialPending, from_us);
            if how != Silent::Dial {
                link.input(LinkInput::DialMade, from_us + 100 * MS);
                if how == Silent::Turns {
                    link.ask_in_turns(from_us + 100 * MS);
                }
                link.input(LinkInput::HandshakeBegun, from_us + 100 * MS);
            }
            assert_eq!(link.wake_at(over_us - 1), Some(over_us));
            assert!(link.input(LinkInput::Tick, over_us - 1).is_empty());
            link.input(LinkInput::Tick, over_us)
        };
        for (how, ended) in [
            (Silent::Dial, false),
            (Silent::Handshake, false),
            (Silent::Turns, false),
            (Silent::Dial, true),
        ] {
            let told = format!("{how:?}, ended {ended}");
            for endpoints in 1..=3 {
                let mut slot = MaybeUninit::uninit();
                let link = made(&mut slot, bounded, endpoints);
                link.input(LinkInput::Open, 0);
                if ended {
                    link.end_retry();
                }
                let mut now_us = 0;
                for row in 1..=endpoints {
                    let next = silent(link, how, now_us, now_us + 250 * MS);
                    now_us += 250 * MS;
                    let after = (row < endpoints).then_some(row);
                    assert_eq!(next.dial(), after, "row {row} of {endpoints}: {told}");
                    assert_eq!(next.ends_session(), after.is_none(), "{told}");
                }
            }
        }

        let mut slot = MaybeUninit::uninit();
        let refused = made(&mut slot, bounded, 3);
        refused.input(LinkInput::Open, 0);
        refused.input(LinkInput::DialRefused, MS);
        assert_eq!(silent(refused, Silent::Dial, MS, 251 * MS).dial(), Some(2));
        let last = refused.input(LinkInput::DialRefused, 252 * MS);
        assert!(last.ends_session(), "no round past the time");

        let mut slot = MaybeUninit::uninit();
        let short = LinkTimes {
            open_timeout_ms: 50,
            ..bounded
        };
        let short = made(&mut slot, short, 1);
        short.input(LinkInput::Open, 0);
        assert!(silent(short, Silent::Dial, 0, 50 * MS).backs_off());
        assert_eq!(short.input(LinkInput::Tick, 150 * MS).dial(), Some(0));
        assert!(silent(short, Silent::Dial, 150 * MS, 200 * MS).backs_off());

        let mut slot = MaybeUninit::uninit();
        let second = made(&mut slot, bounded, 2);
        second.input(LinkInput::Open, 0);
        second.input(LinkInput::DialRefused, 0);
        assert!(second.input(LinkInput::DialRefused, 0).backs_off());
        assert_eq!(second.input(LinkInput::Tick, 100 * MS).dial(), Some(0));
        let over = silent(second, Silent::Dial, 100 * MS, 250 * MS);
        assert_eq!(over.dial(), None, "a round after the first");
        assert!(over.ends_session());
    }

    /// A face added beside the one an open dialled first has the time any endpoint has for its first
    /// dial, though the open's own was over before, and no dial past the open's time after it: what
    /// it takes of that open is its end and not its time from the face's beginning. One an open does
    /// not fail for is dialled again without end once it had that dial, and tried once of an open
    /// that tries each endpoint once. Turned red by a face given what was left as its whole time, by
    /// one that counts the time from its own open (`UnicastLink::open_within`), or by one that ends
    /// with it whatever the open asks.
    #[test]
    fn a_face_added_beside_has_a_first_dial_and_the_opens_end() {
        let of = |open_retry| LinkTimes {
            open_retry,
            ..TIMES
        };
        let bounded = of(OpenRetry::For { ms: 250 });
        for goes_on in [false, true] {
            let mut slot = MaybeUninit::uninit();
            let added = added_beside(&mut slot, bounded, goes_on);
            assert_eq!(added.input(LinkInput::Open, 250 * MS).dial(), Some(0));
            added.input(LinkInput::DialPending, 250 * MS);
            assert_eq!(added.dial_deadline(), Some(500 * MS));
            let over = added.input(LinkInput::Tick, 500 * MS);
            assert_eq!(over.removes(), !goes_on);
            assert_eq!(over.backs_off(), goes_on);

            let mut slot = MaybeUninit::uninit();
            let added = added_beside(&mut slot, bounded, goes_on);
            added.input(LinkInput::Open, 200 * MS);
            assert!(added.input(LinkInput::DialRefused, 200 * MS).backs_off());
            let again_us = if goes_on { 300 * MS } else { 250 * MS };
            assert_eq!(added.input(LinkInput::Tick, again_us).dial(), Some(0));
            let over = added.input(LinkInput::DialRefused, again_us);
            assert_eq!(over.removes(), !goes_on, "past the open's time");
            assert_eq!(over.backs_off(), goes_on);
        }
        let mut slot = MaybeUninit::uninit();
        let once = added_beside(&mut slot, of(OpenRetry::Once), true);
        once.input(LinkInput::Open, 0);
        assert!(once.input(LinkInput::DialRefused, 0).removes());
    }

    /// An endpoint the session goes on without is dialled again past the time its open's retry has,
    /// once each endpoint had its dial within that time: the open answered then, and waits no more.
    /// Such a dial has that time again, or the open's own timeout where the retry states none. Told
    /// meanwhile that the session does not go on without it, it ends the session at the end of its
    /// try. The CONTROL is a face whose retry only paces its tries, which rests at its end. Turned
    /// red by a retry that ends with the time (`LinkData::outlasts_open`), by a round without it
    /// (`LinkData::dial_end`), or by a time that is gone for good.
    #[test]
    fn an_endpoint_the_session_goes_on_without_is_dialled_past_the_opens_time() {
        let bounded = LinkTimes {
            open_retry: OpenRetry::For { ms: 250 },
            ..TIMES
        };
        for ends in [false, true] {
            let mut slot = MaybeUninit::uninit();
            let link = made(&mut slot, bounded, 2);
            link.rest_when_unreached();
            link.input(LinkInput::Open, 0);
            link.input(LinkInput::DialPending, 0);
            assert_eq!(link.dial_deadline(), Some(250 * MS));
            assert_eq!(link.input(LinkInput::Tick, 250 * MS).dial(), Some(1));
            link.input(LinkInput::DialPending, 250 * MS);
            assert!(!link.open_settled(), "an endpoint had no dial yet");
            assert!(link.input(LinkInput::Tick, 500 * MS).backs_off());
            assert!(link.open_settled());
            assert_eq!(link.input(LinkInput::Tick, 600 * MS).dial(), Some(0));
            link.input(LinkInput::DialPending, 600 * MS);
            assert_eq!(link.dial_deadline(), Some(850 * MS));
            if ends {
                assert!(link.end_when_unreached());
                assert!(link.input(LinkInput::Tick, 850 * MS).ends_session());
                continue;
            }
            assert_eq!(link.input(LinkInput::Tick, 850 * MS).dial(), Some(1));
            assert!(link.input(LinkInput::DialRefused, 850 * MS).backs_off());
        }

        let mut slot = MaybeUninit::uninit();
        let unstated = LinkTimes {
            open_retry: OpenRetry::Endless,
            ..TIMES
        };
        let link = made(&mut slot, unstated, 1);
        link.rest_when_unreached();
        link.input(LinkInput::Open, 0);
        assert!(link.input(LinkInput::DialRefused, 0).backs_off());
        assert_eq!(link.input(LinkInput::Tick, 100 * MS).dial(), Some(0));
        link.input(LinkInput::DialPending, 100 * MS);
        assert_eq!(link.dial_deadline(), Some(1100 * MS), "no time stated");

        let mut slot = MaybeUninit::uninit();
        let own = made(&mut slot, bounded, 1);
        own.rest_when_unreached();
        own.own_dial_time();
        own.input(LinkInput::Open, 0);
        assert!(own.input(LinkInput::DialRefused, 0).backs_off());
        own.input(LinkInput::Tick, 250 * MS);
        assert!(own.input(LinkInput::DialRefused, 250 * MS).rests());
    }

    /// In zenoh's dialect the time an open's retry has is its dials' too, as zenoh bounds its whole
    /// connect: a dial, or a handshake, still under way when it is over is given up there, the
    /// endpoints after it are not dialled and the session ends, though the open's timeout runs on,
    /// and a retry ended for a refusal leaves that time. The CONTROLs are the open tried once and
    /// the one without end, whose dial has the whole of the open's timeout and passes to the next.
    /// Turned red by a deadline that reads the open's timeout alone (`LinkData::deadline_from`), a
    /// walk that dials past the time (`walk`), or an end of the retry that ends its time
    /// (`RetryPace::end`).
    #[test]
    fn the_time_an_opens_retry_has_is_its_dials_too() {
        let of = |open_retry| LinkTimes {
            open_retry,
            open_counts: OpenCounts::of(crate::wire_dialect::WireDialect::Zenoh),
            ..TIMES
        };
        #[cfg(feature = "link-times")]
        the_time_bounds_each_dial(&of);

        for open_retry in [OpenRetry::Once, OpenRetry::Endless] {
            let mut slot = MaybeUninit::uninit();
            let link = made(&mut slot, of(open_retry), 2);
            link.input(LinkInput::Open, 7);
            link.input(LinkInput::DialPending, 7);
            assert_eq!(link.dial_deadline(), Some(7 + 1000 * MS), "{open_retry:?}");
            let on = link.input(LinkInput::Tick, 7 + 1000 * MS);
            assert_eq!(on.gives_up_dial(), Some(0), "CONTROL: {open_retry:?}");
            assert_eq!(on.dial(), Some(1), "CONTROL: {open_retry:?}");
        }
    }

    /// The bounded opens of `the_time_an_opens_retry_has_is_its_dials_too`, under the times `of`
    /// gives a retry.
    #[cfg(feature = "link-times")]
    fn the_time_bounds_each_dial(of: &impl Fn(OpenRetry) -> LinkTimes) {
        let bounded = of(OpenRetry::For { ms: 250 });
        let ends = |link: &mut UnicastLink, at_us: u64| {
            assert_eq!(link.wake_at(at_us - 1), Some(at_us));
            assert!(link.input(LinkInput::Tick, at_us - 1).is_empty());
            let over = link.input(LinkInput::Tick, at_us);
            assert_eq!(over.dial(), None, "no endpoint after it");
            assert!(over.ends_session());
            over
        };

        let mut slot = MaybeUninit::uninit();
        let link = made(&mut slot, bounded, 2);
        link.input(LinkInput::Open, 0);
        link.input(LinkInput::DialPending, 0);
        assert_eq!(ends(link, 250 * MS).gives_up_dial(), Some(0));

        let mut slot = MaybeUninit::uninit();
        let link = made(&mut slot, bounded, 2);
        link.input(LinkInput::Open, 0);
        link.input(LinkInput::DialMade, 10 * MS);
        link.input(LinkInput::HandshakeBegun, 10 * MS);
        ends(link, 250 * MS);

        let mut slot = MaybeUninit::uninit();
        let link = made(&mut slot, bounded, 2);
        link.input(LinkInput::Open, 0);
        link.end_retry();
        assert_eq!(link.input(LinkInput::DialRefused, 0).dial(), Some(1));
        link.input(LinkInput::DialPending, 0);
        assert_eq!(ends(link, 250 * MS).gives_up_dial(), Some(1));

        // A face added once that time is over (`UnicastLink::open_within`) has none of it.
        let mut first = MaybeUninit::uninit();
        let first = made(&mut first, bounded, 1);
        first.input(LinkInput::Open, 0);
        let mut slot = MaybeUninit::uninit();
        let added = UnicastLink::init_in(&mut slot, bounded, LinkRole::Added { row: 0 }, 1);
        added.open_within(first.open_left(), false);
        added.input(LinkInput::Open, 250 * MS);
        added.input(LinkInput::DialPending, 250 * MS);
        assert!(added.input(LinkInput::Tick, 250 * MS).removes());
    }

    /// The time an open's retry has bounds no dial once the link was up, nor one of a node the
    /// session looked up, nor one of a face with a dial time of its own, each of which has the
    /// open's timeout from its report. The CONTROL is the dial of an open in zenoh's dialect, given
    /// up where that time is over, or where it is over from that dial in a build that does not tell
    /// the dialects' times apart. Turned red by a time read whatever the link was (`LinkData::bound`
    /// left as it was built), or a lookup that leaves its endpoints as the session's.
    #[test]
    fn a_redial_and_a_dial_of_a_node_looked_up_have_their_own_time() {
        let times = LinkTimes {
            open_retry: OpenRetry::For { ms: 250 },
            open_counts: OpenCounts::of(crate::wire_dialect::WireDialect::Zenoh),
            ..TIMES
        };
        let deadline = |link: &mut UnicastLink, at_us: u64| {
            assert!(link.input(LinkInput::DialPending, at_us).is_empty());
            link.dial_deadline()
        };
        let mut slot = MaybeUninit::uninit();
        let control = made(&mut slot, times, 1);
        control.input(LinkInput::Open, 0);
        let cut_ms = if cfg!(feature = "link-times") {
            250
        } else {
            450
        };
        assert_eq!(deadline(control, 200 * MS), Some(cut_ms * MS), "CONTROL");

        let mut slot = MaybeUninit::uninit();
        let found = made(&mut slot, times, 1);
        found.input(LinkInput::Open, 0);
        found.walk_over(1);
        assert_eq!(deadline(found, 300 * MS), Some(1300 * MS));
        assert_eq!(
            found.input(LinkInput::DialRefused, 301 * MS).dial(),
            None,
            "its one endpoint"
        );

        let mut slot = MaybeUninit::uninit();
        let found = made(&mut slot, times, 1);
        found.input(LinkInput::Open, 0);
        found.walk_over(2);
        assert_eq!(
            found.input(LinkInput::DialRefused, 300 * MS).dial(),
            Some(1),
            "each endpoint of the node found"
        );

        let mut slot = MaybeUninit::uninit();
        let lost = made(&mut slot, times, 1);
        bring_up(lost, 0);
        lost.input(LinkInput::Ended, 300 * MS);
        #[cfg(feature = "face-departures")]
        lost.input(LinkInput::DepartureTold, 300 * MS);
        // A build that does not tell the dialects' times apart has the time again from the dial.
        let again_ms = if cfg!(feature = "link-times") {
            1300
        } else {
            550
        };
        assert_eq!(deadline(lost, 300 * MS), Some(again_ms * MS));

        let mut slot = MaybeUninit::uninit();
        let own = made(&mut slot, times, 1);
        own.own_dial_time();
        own.input(LinkInput::Open, 0);
        assert_eq!(deadline(own, 200 * MS), Some(1200 * MS));
        let over = own.input(LinkInput::Tick, 1200 * MS);
        assert!(over.ends_session(), "no try past the time of the retry");
    }

    /// A dial after a loss, and its handshake, have together the connect timeout the session states, as
    /// its endpoint's first had; one that states none, or that its endpoints are tried once, gives the
    /// dial the open's timeout. The attempt timeout a session or an endpoint states of such a dial
    /// stands over it, and so does the endpoint's own of its handshake. Turned red by a time that is
    /// the open's alone (`LinkData::dial_end`), or that shortens one stated of the dial.
    #[test]
    fn a_dial_after_a_loss_has_the_connect_timeout_stated() {
        use crate::limits::ReconnectAttemptTimeoutMsHeld as Attempt;
        const LOST_US: u64 = 300 * MS;
        fn redialled(
            slot: &mut MaybeUninit<UnicastLink>,
            open_retry: OpenRetry,
            attempt_timeout: Attempt,
        ) -> &mut UnicastLink {
            let mut reconnect = Reconnect::AT_ONCE;
            reconnect.attempt_timeout = attempt_timeout;
            let times = LinkTimes {
                open_retry,
                reconnect,
                ..TIMES
            };
            let link = made(slot, times, 1);
            bring_up(link, 0);
            let lost = link.input(LinkInput::Ended, LOST_US);
            assert_eq!(redial_of(link, lost, LOST_US).dial(), Some(0));
            link
        }
        let stated = OpenRetry::For { ms: 150 };
        let unstated = Attempt::build_default();
        // What the build's own attempt timeout leaves to the time of the open.
        let of_open = |ms| match unstated.get() {
            0 => ms,
            build => build as u64,
        };
        let (attempt, given_ms) = stated_attempt_timeout();
        let given_ms = if attempt.get() == 0 { 150 } else { given_ms };
        for (open_retry, attempt, ms) in [
            (stated, unstated, of_open(150)),
            (OpenRetry::Endless, unstated, of_open(1000)),
            (OpenRetry::Once, unstated, of_open(1000)),
            (stated, attempt, given_ms),
        ] {
            let mut slot = MaybeUninit::uninit();
            let link = redialled(&mut slot, open_retry, attempt);
            assert!(link.input(LinkInput::DialPending, LOST_US).is_empty());
            let due_us = LOST_US + ms * MS;
            assert_eq!(link.dial_deadline(), Some(due_us), "{open_retry:?}, {ms}");
            if attempt.get() == 0 && open_retry == stated {
                link.input(LinkInput::DialMade, LOST_US + 100 * MS);
                link.input(LinkInput::HandshakeBegun, LOST_US + 100 * MS);
                assert_eq!(link.wake_at(due_us - 1), Some(due_us), "its handshake");
            }
        }

        #[cfg(feature = "link-times")]
        for own in [
            LifeTimes {
                attempt_ms: Some(400),
                ..LifeTimes::default()
            },
            LifeTimes {
                handshake_ms: Some(400),
                ..LifeTimes::default()
            },
        ] {
            let mut slot = MaybeUninit::uninit();
            let link = redialled(&mut slot, stated, unstated);
            link.bound_dial(own);
            link.input(LinkInput::DialPending, LOST_US);
            assert_eq!(link.dial_deadline(), Some(LOST_US + 400 * MS), "{own:?}");
        }
    }

    /// A link of an open that waits for none keeps its retry through a refusal no retry answers: the
    /// next try comes at the retry's own first wait and not at once, a retry bounded in time goes on
    /// past that time as one without end does where the session goes on without the link and ends the
    /// session at it where it does not, and one of a single try has no other. The CONTROL is the link
    /// of an open that waits, which the same refusal ends. Turned red by a retry ended whatever the
    /// open does (`UnicastLink::end_retry`), by a dial made again with no wait, or by a time kept, or
    /// lost, whatever the session does without the link (`UnicastLink::dial_behind`).
    #[test]
    fn a_link_no_open_waits_for_is_dialled_again_past_a_refusal() {
        for (open_retry, behind) in [
            (OpenRetry::Endless, None),
            (OpenRetry::Endless, Some(false)),
            (OpenRetry::Endless, Some(true)),
            (OpenRetry::For { ms: 250 }, Some(false)),
            (OpenRetry::For { ms: 250 }, Some(true)),
            (OpenRetry::Once, Some(false)),
            (OpenRetry::Once, Some(true)),
        ] {
            let told = format!("{open_retry:?}, behind {behind:?}");
            let mut slot = MaybeUninit::uninit();
            let link = made(
                &mut slot,
                LinkTimes {
                    open_retry,
                    ..TIMES
                },
                1,
            );
            if let Some(goes_on) = behind {
                link.dial_behind(goes_on);
            }
            assert_eq!(link.dials_behind(), behind.is_some());
            link.input(LinkInput::Open, 0);
            link.input(LinkInput::DialMade, 0);
            link.input(LinkInput::HandshakeBegun, 0);
            assert_eq!(link.end_retry(), behind.is_none(), "{told}");
            let refused = link.input(LinkInput::Ended, MS);
            if behind.is_none() || open_retry == OpenRetry::Once {
                assert!(refused.ends_session(), "{told}");
                continue;
            }
            assert!(refused.dial().is_none(), "dialled again at once: {told}");
            let LinkPhase::Backoff { until_us } = link.phase() else {
                panic!("no wait before the next try: {told}");
            };
            assert!(until_us > MS, "{told}");
            assert_eq!(
                link.input(LinkInput::Tick, until_us).dial(),
                Some(0),
                "{told}"
            );
            link.input(LinkInput::DialPending, until_us);
            let mut off = link.input(LinkInput::Tick, until_us + 1000 * MS);
            if matches!((open_retry, behind), (OpenRetry::For { .. }, Some(false))) {
                assert!(off.ends_session(), "at the end of the retry's time: {told}");
                continue;
            }
            for _ in 0..3 {
                assert!(off.backs_off(), "past the retry's time: {told}");
                let LinkPhase::Backoff { until_us } = link.phase() else {
                    panic!("no wait before the next try: {told}");
                };
                let again = link.input(LinkInput::Tick, until_us);
                assert_eq!(again.dial(), Some(0), "{told}");
                off = link.input(LinkInput::DialRefused, until_us + MS);
            }
            assert_eq!(link.open_left().retry, open_retry, "{told}");
        }
    }

    /// A link that may lose its handshake untold is given a turn of the time its endpoint's first dial
    /// was given, and the endpoint is dialled again as each is over: a second, then two, then four, and
    /// the last what is left, past which the walk goes on to the endpoint after it, whose turns are a
    /// second's from their first. A link that is not asked in turns is given all of that time at once,
    /// one that ends within its turn is walked past as any is, and one whose OpenAck was lost is dialled
    /// anew in the time of the first and asked on in turns. CONTROL: the turn under way is no
    /// shorter than it was a microsecond before its end. Turned red by a turn that ends the walk of the
    /// endpoint (`UnicastLink::dial_again`), by turns that do not grow or outlast the first dial's time,
    /// and by a second endpoint that goes on with the first one's.
    #[test]
    fn an_endpoint_whose_link_may_lose_its_answers_is_dialled_again_in_turns() {
        const OPEN_MS: u64 = 10_000;
        let times = LinkTimes {
            open_timeout_ms: OPEN_MS,
            ..TIMES
        };
        let begun = |link: &mut UnicastLink, at_ms: u64| {
            link.input(LinkInput::DialMade, at_ms * MS);
            link.ask_in_turns(at_ms * MS);
            link.input(LinkInput::HandshakeBegun, at_ms * MS);
        };
        let mut slot = MaybeUninit::uninit();
        let link = made(&mut slot, times, 2);
        link.ask_in_turns(0);
        assert_eq!(link.input(LinkInput::Open, 0).dial(), Some(0));
        for (row, from_ms) in [(0, 0), (1, OPEN_MS)] {
            for (at_ms, until_ms) in [(0, 1_000), (1_000, 3_000), (3_000, 7_000), (7_000, OPEN_MS)]
            {
                begun(link, from_ms + at_ms);
                let over_us = (from_ms + until_ms) * MS;
                assert_eq!(link.wake_at(0), Some(over_us), "endpoint {row}");
                assert!(link.input(LinkInput::Tick, over_us - 1).is_empty());
                let over = link.input(LinkInput::Tick, over_us);
                if until_ms < OPEN_MS {
                    assert_eq!(over.dial(), Some(row), "at {until_ms} ms");
                } else if row == 0 {
                    assert_eq!(over.dial(), Some(1), "the endpoint after it");
                } else {
                    assert!(over.ends_session());
                }
            }
        }

        let mut slot = MaybeUninit::uninit();
        let waits = made(&mut slot, times, 1);
        waits.input(LinkInput::Open, 0);
        waits.input(LinkInput::DialMade, 0);
        waits.input(LinkInput::HandshakeBegun, 0);
        waits.ask_in_turns(0);
        assert_eq!(waits.wake_at(0), Some(OPEN_MS * MS), "not asked in turns");

        let mut slot = MaybeUninit::uninit();
        let ended = made(&mut slot, times, 2);
        ended.input(LinkInput::Open, 0);
        begun(ended, 0);
        assert_eq!(
            ended.input(LinkInput::Ended, 500 * MS).dial(),
            Some(1),
            "ended within its turn"
        );

        let mut slot = MaybeUninit::uninit();
        let refused = made(&mut slot, times, 1);
        refused.input(LinkInput::Open, 0);
        begun(refused, 0);
        assert!(refused.dial_anew(500 * MS, false));
        assert_eq!(
            refused.input(LinkInput::Ended, 500 * MS).dial(),
            Some(0),
            "its OpenAck lost"
        );
        begun(refused, 500);
        assert_eq!(refused.wake_at(0), Some(2_500 * MS), "the second turn");
        assert!(refused.dial_anew(600 * MS, false));
        assert_eq!(refused.input(LinkInput::Ended, 600 * MS).dial(), None);
        assert_eq!(refused.wake_at(0), Some(700 * MS), "left alone first");
        assert_eq!(refused.input(LinkInput::Tick, 700 * MS).dial(), Some(0));
        begun(refused, 700);
        assert_eq!(refused.wake_at(0), Some(4_700 * MS), "the third turn");
        assert_eq!(refused.input(LinkInput::Tick, 4_700 * MS).dial(), Some(0));
        begun(refused, 4_700);
        assert_eq!(
            refused.wake_at(0),
            Some(OPEN_MS * MS),
            "in the first's time"
        );
    }

    /// An endpoint whose node refused a message is dialled again when the turn under way is over, each
    /// turn twice the last one's, and in the last turn after waits that double from the first one of an
    /// endpoint whose answer was lost, none of them at once, to the end of the first dial's time; a link
    /// that is not asked in turns goes by those waits alone.
    #[test]
    fn an_endpoint_that_refused_a_message_is_dialled_again_as_its_turn_ends() {
        const OPEN_MS: u64 = 4_000;
        let times = LinkTimes {
            open_timeout_ms: OPEN_MS,
            ..TIMES
        };
        let mut slot = MaybeUninit::uninit();
        let link = made(&mut slot, times, 1);
        link.input(LinkInput::Open, 0);
        for (at_ms, until_ms) in [(0, 1_000), (1_000, 3_000)] {
            link.input(LinkInput::DialMade, at_ms * MS);
            link.ask_in_turns(at_ms * MS);
            link.input(LinkInput::HandshakeBegun, at_ms * MS);
            let ends_at = (at_ms + 10) * MS;
            assert!(link.dial_anew(ends_at, true), "at {at_ms} ms");
            assert_eq!(link.input(LinkInput::Ended, ends_at).dial(), None);
            assert_eq!(link.wake_at(ends_at), Some(until_ms * MS));
            assert_eq!(
                link.input(LinkInput::Tick, until_ms * MS).dial(),
                Some(0),
                "at {until_ms} ms"
            );
        }
        for (at_ms, wait_ms) in [(3_000, 100), (3_100, 200), (3_300, 400)] {
            link.input(LinkInput::DialMade, at_ms * MS);
            link.ask_in_turns(at_ms * MS);
            link.input(LinkInput::HandshakeBegun, at_ms * MS);
            assert_eq!(link.wake_at(at_ms * MS), Some(OPEN_MS * MS), "the last");
            assert!(link.dial_anew(at_ms * MS, true), "at {at_ms} ms");
            let dials_at = (at_ms + wait_ms) * MS;
            assert_eq!(link.input(LinkInput::Ended, at_ms * MS).dial(), None);
            assert_eq!(link.wake_at(at_ms * MS), Some(dials_at), "at {at_ms} ms");
            assert_eq!(link.input(LinkInput::Tick, dials_at).dial(), Some(0));
        }

        let mut slot = MaybeUninit::uninit();
        let whole = made(&mut slot, times, 1);
        whole.input(LinkInput::Open, 0);
        whole.input(LinkInput::DialMade, 0);
        whole.input(LinkInput::HandshakeBegun, 0);
        assert!(whole.dial_anew(MS, true));
        assert_eq!(whole.input(LinkInput::Ended, MS).dial(), None);
        assert_eq!(whole.wake_at(MS), Some(101 * MS));
    }

    /// An endpoint whose OpenAck was lost is dialled anew at once, whatever the open's retry, and again
    /// after a wait that doubles for each OpenAck lost since, all within the time its first dial was
    /// given: given up where no wait fits in that time, or where it ends under a handshake. The
    /// endpoint after it has a time and waits of its own. A link no open waits for, one up before and
    /// a handshake past its time are dialled so never. Turned red by a dial anew given a time of its
    /// own (`LinkData::deadline_from`) and by waits that do not grow (`Anew::wait_us`).
    #[test]
    fn an_endpoint_whose_open_acks_are_lost_is_dialled_anew_in_its_time() {
        let mut slot = MaybeUninit::uninit();
        let link = made(&mut slot, TIMES, 2);
        assert!(!link.dial_anew(0, false), "no handshake runs");
        link.input(LinkInput::Open, 0);
        for row in 0..2u64 {
            let from = row * 1000 * MS;
            link.input(LinkInput::DialMade, from);
            link.input(LinkInput::HandshakeBegun, from);
            assert!(!link.dial_anew(from + 1000 * MS, false), "past its time");
            // When each OpenAck is told lost, and the wait before the dial after it.
            for (at_ms, wait_ms) in [(50, 0), (100, 100), (250, 200), (500, 400)] {
                let (at, dials_at) = (from + at_ms * MS, from + (at_ms + wait_ms) * MS);
                assert!(
                    link.dial_anew(at, false),
                    "endpoint {row}, lost at {at_ms} ms"
                );
                let mut dialled = link.input(LinkInput::Ended, at).dial();
                if wait_ms != 0 {
                    assert_eq!(dialled, None, "endpoint {row}, lost at {at_ms} ms");
                    assert_eq!(link.wake_at(at), Some(dials_at), "lost at {at_ms} ms");
                    assert!(link.input(LinkInput::Tick, dials_at - 1).is_empty());
                    dialled = link.input(LinkInput::Tick, dials_at).dial();
                }
                assert_eq!(dialled, Some(row as usize), "the same endpoint");
                link.input(LinkInput::DialPending, dials_at);
                link.input(LinkInput::DialMade, dials_at);
                link.input(LinkInput::HandshakeBegun, dials_at);
                assert_eq!(
                    link.wake_at(dials_at),
                    Some(from + 1000 * MS),
                    "in the time of the first"
                );
            }
            assert!(
                !link.dial_anew(from + 950 * MS, false),
                "no wait fits any more"
            );
            let over = link.input(LinkInput::Tick, from + 1000 * MS);
            if row == 0 {
                assert_eq!(over.dial(), Some(1), "the endpoint after it");
            } else {
                assert!(over.ends_session());
            }
        }
        let mut slot = MaybeUninit::uninit();
        let behind = made(&mut slot, TIMES, 1);
        behind.dial_behind(true);
        behind.input(LinkInput::Open, 0);
        behind.input(LinkInput::DialMade, 0);
        behind.input(LinkInput::HandshakeBegun, 0);
        assert!(!behind.dial_anew(MS, false), "its retry dials it");
        let mut slot = MaybeUninit::uninit();
        let up = made(&mut slot, TIMES, 1);
        bring_up(up, 0);
        up.input(LinkInput::Ended, MS);
        #[cfg(feature = "face-departures")]
        up.input(LinkInput::DepartureTold, MS);
        up.input(LinkInput::DialMade, MS);
        up.input(LinkInput::HandshakeBegun, MS);
        assert!(
            matches!(up.phase(), LinkPhase::Handshaking { .. }),
            "CONTROL: dialled again after its loss"
        );
        assert!(!up.dial_anew(2 * MS, false), "a link that was up");
    }

    /// A link is ahead from its first dial until it is up or given up, through the waits of its retry,
    /// and never again: not while a lost one is dialled again. One accepted on a port and one of a node
    /// named apart from the session's endpoints never are. Turned red by a link read ahead by its phase
    /// alone (`has_been_up` left out of `UnicastLink::is_ahead`), or by any role read as the dial's.
    #[test]
    fn a_link_is_ahead_until_it_was_up_or_given_up() {
        let times = LinkTimes {
            open_retry: OpenRetry::For { ms: 100 },
            ..TIMES
        };
        let mut slot = MaybeUninit::uninit();
        let link = made(&mut slot, times, 1);
        assert!(!link.is_ahead(), "not opened");
        link.input(LinkInput::Open, 0);
        assert!(link.is_ahead(), "its first dial");
        assert!(link.input(LinkInput::DialRefused, 1).backs_off());
        assert!(link.is_ahead(), "tried again");
        link.input(LinkInput::Tick, 100 * MS);
        link.input(LinkInput::DialRefused, 100 * MS);
        assert_eq!(link.phase(), LinkPhase::Closed);
        assert!(!link.is_ahead(), "given up");

        let mut slot = MaybeUninit::uninit();
        let link = made(&mut slot, TIMES, 1);
        bring_up(link, 0);
        assert!(!link.is_ahead(), "up");
        link.input(LinkInput::Ended, 1);
        #[cfg(feature = "face-departures")]
        link.input(LinkInput::DepartureTold, 1);
        assert!(
            matches!(link.phase(), LinkPhase::Dialing { .. }),
            "CONTROL: {:?}",
            link.phase()
        );
        assert!(!link.is_ahead(), "lost, and dialled again");

        for (role, input, ahead) in [
            (LinkRole::Added { row: 0 }, LinkInput::Open, true),
            (LinkRole::Attached, LinkInput::Open, false),
            (LinkRole::Taken, LinkInput::Taken, false),
        ] {
            let mut slot = MaybeUninit::uninit();
            let link = UnicastLink::init_in(&mut slot, times, role, 1);
            link.input(input, 0);
            assert!(
                matches!(
                    link.phase(),
                    LinkPhase::Dialing { .. } | LinkPhase::Handshaking { .. }
                ),
                "CONTROL: {role:?}: {:?}",
                link.phase()
            );
            assert_eq!(link.is_ahead(), ahead, "{role:?}");
        }
    }

    /// A link the session goes on without rests where no endpoint answered its open: no session
    /// ends, and an open waits for it no more, through the retry's waits too; the same link not
    /// told so ends the session, and an open waits through its waits. Turned red by a rest that
    /// ends the session, takes the face out, or holds an open.
    #[test]
    fn a_link_the_session_goes_on_without_rests_where_no_endpoint_answered() {
        for retry in [OpenRetry::Once, OpenRetry::For { ms: 100 }] {
            let times = LinkTimes {
                open_retry: retry,
                ..TIMES
            };
            let mut slot = MaybeUninit::uninit();
            let link = made(&mut slot, times, 1);
            link.rest_when_unreached();
            link.input(LinkInput::Open, 0);
            assert!(!link.open_settled(), "{retry:?}: the first walk runs");
            let end = link.input(LinkInput::DialRefused, 1);
            if retry != OpenRetry::Once {
                assert!(end.backs_off());
                assert!(link.open_settled(), "the open does not wait for the retry");
            } else {
                assert!(end.rests());
                assert!(!end.ends_session());
                assert!(!end.removes());
                assert_eq!(link.phase(), LinkPhase::Closed);
                assert!(link.open_settled());
            }

            let mut slot = MaybeUninit::uninit();
            let control = made(&mut slot, times, 1);
            control.input(LinkInput::Open, 0);
            let end = control.input(LinkInput::DialRefused, 1);
            assert!(!end.rests(), "CONTROL: {retry:?}");
            assert!(!control.open_settled());
        }
    }

    /// A link told to rest and then to end the session where it is unreached ends the session at
    /// the end of its walk, and still stands while it walks; one that rested already stands no
    /// more. The CONTROL is the link told to rest alone, which rests. Turned red by a link that
    /// keeps resting once told to end, or one that answers it stands once it rested.
    #[test]
    fn a_link_told_to_end_where_unreached_after_a_rest_ends_the_session() {
        let times = LinkTimes {
            open_retry: OpenRetry::For { ms: 100 },
            ..TIMES
        };
        let mut slot = MaybeUninit::uninit();
        let link = made(&mut slot, times, 1);
        link.rest_when_unreached();
        link.input(LinkInput::Open, 0);
        assert!(link.input(LinkInput::DialRefused, 1).backs_off());
        assert!(
            link.end_when_unreached(),
            "a link waiting to dial again stands"
        );
        assert_eq!(link.input(LinkInput::Tick, 101 * MS).dial(), Some(0));
        let end = link.input(LinkInput::DialRefused, 101 * MS);
        assert!(
            end.ends_session(),
            "told to end, the walk's end ends the session"
        );
        assert!(!end.rests());

        let mut slot = MaybeUninit::uninit();
        let rested = made(
            &mut slot,
            LinkTimes {
                open_retry: OpenRetry::Once,
                ..TIMES
            },
            1,
        );
        rested.rest_when_unreached();
        rested.input(LinkInput::Open, 0);
        assert!(
            rested.input(LinkInput::DialRefused, 1).rests(),
            "CONTROL: a link told to rest alone rests"
        );
        assert!(
            !rested.end_when_unreached(),
            "a link that rested stands no more"
        );
    }

    /// A face added beside the dial role's of a session that dials no lost endpoint again dials its
    /// one endpoint of the session's, again while its retry lasts and from that endpoint, and goes
    /// once it is over; its lost link and a node held elsewhere take it out as well. Turned red by an added face that walks the session's
    /// other endpoints, dials again from the first, or ends the session.
    #[test]
    fn an_added_face_dials_its_endpoint_while_its_retry_lasts_then_goes() {
        let times = LinkTimes {
            open_retry: OpenRetry::For { ms: 150 },
            redial_ms: None,
            ..TIMES
        };
        let mut slot = MaybeUninit::uninit();
        let added = UnicastLink::init_in(&mut slot, times, LinkRole::Added { row: 2 }, 3);
        assert_eq!(added.input(LinkInput::Open, 0).dial(), Some(2));
        let off = added.input(LinkInput::DialRefused, 1);
        assert!(off.backs_off());
        assert!(!off.removes());
        assert_eq!(added.input(LinkInput::Tick, 1 + 100 * MS).dial(), Some(2));
        let gone = added.input(LinkInput::DialRefused, 150 * MS);
        assert!(gone.removes());
        assert!(!gone.ends_session());
        assert!(!gone.rests());

        let mut slot = MaybeUninit::uninit();
        let up = UnicastLink::init_in(&mut slot, times, LinkRole::Added { row: 1 }, 2);
        assert_eq!(up.input(LinkInput::Open, 0).dial(), Some(1));
        up.input(LinkInput::DialMade, 0);
        up.input(LinkInput::HandshakeBegun, 0);
        assert!(up.input(LinkInput::Established, 1).bring_up());
        let lost = up.input(LinkInput::Ended, 2);
        assert!(lost.lose());
        assert!(lost.removes());

        let mut slot = MaybeUninit::uninit();
        let first = UnicastLink::init_in(&mut slot, times, LinkRole::Added { row: 0 }, 3);
        assert_eq!(first.input(LinkInput::Open, 0).dial(), Some(0));
        let off = first.input(LinkInput::DialRefused, 1);
        assert_eq!(
            off.dial(),
            None,
            "the endpoints past its own are not its to dial"
        );
        assert!(off.backs_off());

        let mut slot = MaybeUninit::uninit();
        let held = UnicastLink::init_in(&mut slot, times, LinkRole::Added { row: 0 }, 1);
        held.input(LinkInput::Open, 0);
        held.input(LinkInput::DialMade, 0);
        held.input(LinkInput::HandshakeBegun, 0);
        assert!(held.input(LinkInput::HeldElsewhere, 1).removes());
    }

    /// The added face of a session that dials a lost endpoint again stays once its node was reached:
    /// its lost link, and one cut at a node another face holds, are dialled again at its own
    /// endpoint, at the session's wait and past the open's retry. One whose node was never
    /// reached goes once that retry is over, and one told to hold the link no more, or whose
    /// peer's Close is final, goes with its link and ends no session. Turned red by an added face
    /// that goes at a loss or at a held node (`LinkData::stays`), that dials the session's first
    /// endpoint again (`LinkData::row_again`), or that rests or ends the session where it goes.
    #[cfg(all(feature = "carries-reconnect-pace", feature = "session-unicast-accept"))]
    #[test]
    fn an_added_face_of_a_session_that_redials_dials_its_own_endpoint_again() {
        let times = LinkTimes {
            open_retry: OpenRetry::For { ms: 150 },
            ..TIMES
        };
        let handshaking = |link: &mut UnicastLink| {
            assert_eq!(link.input(LinkInput::Open, 0).dial(), Some(1));
            link.input(LinkInput::DialMade, 0);
            link.input(LinkInput::HandshakeBegun, 0);
        };
        let added = |slot| UnicastLink::init_in(slot, times, LinkRole::Added { row: 1 }, 3);

        let mut slot = MaybeUninit::uninit();
        let up = added(&mut slot);
        handshaking(up);
        assert!(up.input(LinkInput::Established, 1).bring_up());
        let lost = up.input(LinkInput::Ended, 200 * MS);
        assert!(lost.lose());
        assert!(!lost.removes() && !lost.rests() && !lost.ends_session());
        #[cfg(feature = "face-departures")]
        let lost = up.input(LinkInput::DepartureTold, 200 * MS);
        assert_eq!(lost.dial(), Some(1), "its own endpoint, at once");
        let off = up.input(LinkInput::DialRefused, 201 * MS);
        assert!(off.backs_off() && !off.removes());
        let until_us = 5201 * MS;
        assert_eq!(up.phase(), LinkPhase::Backoff { until_us });
        assert_eq!(up.input(LinkInput::Tick, until_us).dial(), Some(1));

        let mut slot = MaybeUninit::uninit();
        let cut_up = added(&mut slot);
        handshaking(cut_up);
        cut_up.input(LinkInput::Established, 1);
        assert!(!cut_up.input(LinkInput::HeldElsewhere, 2).removes());
        #[cfg(feature = "face-departures")]
        cut_up.input(LinkInput::DepartureTold, 3);
        assert_eq!(cut_up.phase(), LinkPhase::Held);

        let node = SessionZid::new(&[7]).expect("a zid");
        let mut slot = MaybeUninit::uninit();
        let held = added(&mut slot);
        handshaking(held);
        assert!(!held.input(LinkInput::HeldElsewhere, 1).removes());
        assert_eq!(held.phase(), LinkPhase::Held);
        assert_eq!(held.stood_by(), None);
        held.stand_by(node, true);
        assert_eq!(held.stood_by(), Some((node, true)));
        assert_eq!(
            held.input(LinkInput::NodeFree, 200 * MS).dial(),
            Some(1),
            "the session it stood by for ended"
        );
        assert!(
            held.input(LinkInput::DialRefused, 201 * MS).backs_off(),
            "past the open's retry, as after a loss"
        );

        let mut slot = MaybeUninit::uninit();
        let unreached = added(&mut slot);
        handshaking(unreached);
        unreached.input(LinkInput::HeldElsewhere, 1);
        assert!(unreached.input(LinkInput::NodeUnreached, 2).backs_off());
        assert_eq!(unreached.input(LinkInput::Tick, 102 * MS).dial(), Some(1));
        let gone = unreached.input(LinkInput::DialRefused, 150 * MS);
        assert!(gone.removes(), "its node was never reached");
        assert!(!gone.rests() && !gone.ends_session());

        #[cfg(feature = "session-close-ingress")]
        {
            let mut slot = MaybeUninit::uninit();
            let withdrawn = added(&mut slot);
            handshaking(withdrawn);
            withdrawn.input(LinkInput::Established, 1);
            withdrawn.withdraw();
            let gone = withdrawn.input(LinkInput::Ended, 2);
            assert!(gone.lose() && gone.removes() && !gone.rests());
        }
        #[cfg(feature = "carries-peer-close-final")]
        {
            let mut final_close = times;
            final_close.reconnect.after_peer_close = false;
            let mut slot = MaybeUninit::uninit();
            let closed =
                UnicastLink::init_in(&mut slot, final_close, LinkRole::Added { row: 1 }, 3);
            handshaking(closed);
            closed.input(LinkInput::Established, 1);
            closed.closed_by_peer();
            let gone = closed.input(LinkInput::Ended, 2);
            assert!(gone.lose() && gone.removes() && !gone.ends_session());
        }
    }

    /// The dial role's face dials the endpoint of a node it stood by for past its open's retry once
    /// that node is free: the session the endpoint was dialled for stood and ended, and a
    /// session that dials a lost endpoint again waits for it as after any loss. CONTROL: one that
    /// dials none again ends once that dial is refused. Turned red by a freed node dialled within
    /// the open's retry alone (`LinkInput::NodeFree` of `UnicastLink::input`).
    #[cfg(feature = "carries-reconnect-pace")]
    #[test]
    fn the_endpoint_of_a_freed_node_is_dialled_again_past_the_opens_retry() {
        for redial_ms in [TIMES.redial_ms, None] {
            let mut slot = MaybeUninit::uninit();
            let link = made(&mut slot, LinkTimes { redial_ms, ..TIMES }, 1);
            stand_by(link, false, 0);
            assert_eq!(link.input(LinkInput::NodeFree, 7).dial(), Some(0));
            let refused = link.input(LinkInput::DialRefused, 8);
            assert_eq!(refused.backs_off(), redial_ms.is_some());
            assert_eq!(refused.ends_session(), redial_ms.is_none());
        }
    }

    /// A link comes up by its handshake while that handshake runs and at no other phase, and one
    /// withdrawn in it does not, as the next look lets go of it. Turned red by a link asked by
    /// its phase alone (`UnicastLink::awaits_handshake`), which would bring a withdrawn one up.
    #[test]
    fn a_link_awaits_its_handshake_while_it_runs_and_the_session_holds_it() {
        let mut slot = MaybeUninit::uninit();
        let link = made(&mut slot, TIMES, 1);
        assert!(!link.awaits_handshake(), "at rest");
        link.input(LinkInput::Open, 0);
        assert!(!link.awaits_handshake(), "dialling");
        link.input(LinkInput::DialMade, 0);
        link.input(LinkInput::HandshakeBegun, 0);
        assert!(link.awaits_handshake());
        link.input(LinkInput::Established, 1);
        assert_eq!(link.phase(), LinkPhase::Up);
        assert!(!link.awaits_handshake(), "up");
        #[cfg(feature = "session-close-ingress")]
        {
            let mut slot = MaybeUninit::uninit();
            let link = made(&mut slot, TIMES, 1);
            for input in [
                LinkInput::Open,
                LinkInput::DialMade,
                LinkInput::HandshakeBegun,
            ] {
                link.input(input, 0);
            }
            link.withdraw();
            assert!(!link.awaits_handshake(), "withdrawn");
        }
    }

    /// A link withdrawn while it is up stands until it is ended and is dialled no more after: its
    /// face rests, the session going on, where the same link not withdrawn dials again. Turned red
    /// by a loss that dials a withdrawn link again, or that ends the session.
    #[cfg(feature = "session-close-ingress")]
    #[test]
    fn a_withdrawn_link_stands_until_it_ends_and_is_dialled_no_more() {
        use crate::peer_connection::PeerConnectionState as State;
        for withdrawn in [true, false] {
            let mut slot = MaybeUninit::uninit();
            let link = made(&mut slot, TIMES, 1);
            bring_up(link, 0);
            link.reached_node([7; 16]);
            assert_eq!(link.connection_state(), State::Established);
            if withdrawn {
                link.withdraw();
                assert!(link.input(LinkInput::Tick, 1).is_empty(), "it stands");
                assert_eq!(link.phase(), LinkPhase::Up);
                assert_eq!(link.connection_state(), State::Idle);
            }
            let end = link.input(LinkInput::Ended, 2);
            assert!(end.lose());
            assert_eq!(end.rests(), withdrawn);
            assert!(!end.ends_session());
            assert_eq!(link.phase() == LinkPhase::Closed, withdrawn);
            assert_eq!(link.last_node(), Some(&[7; 16]), "named after its loss");
        }
    }

    /// A link withdrawn while it waits to dial again, while a dial of it is unanswered or while
    /// its handshake runs is let go of at the next look, which is due at once: no endpoint is
    /// dialled again and the session goes on. A face beside the dial role's goes instead. Turned
    /// red by a wait left to run (`UnicastLink::wake_at`), or a dial made past it.
    #[cfg(feature = "session-close-ingress")]
    #[test]
    fn a_withdrawn_link_lets_go_of_what_is_under_way() {
        #[derive(Clone, Copy, Debug, PartialEq)]
        enum At {
            Wait,
            Dial,
            Handshake,
        }
        for role in [LinkRole::Dial, LinkRole::Attached] {
            for at in [At::Wait, At::Dial, At::Handshake] {
                if at == At::Wait && role == LinkRole::Attached {
                    continue;
                }
                let times = LinkTimes {
                    open_retry: OpenRetry::Endless,
                    ..TIMES
                };
                let mut slot = MaybeUninit::uninit();
                let link = UnicastLink::init_in(&mut slot, times, role, 2);
                link.input(LinkInput::Open, 0);
                match at {
                    At::Wait => {
                        link.input(LinkInput::DialRefused, 0);
                        assert!(link.input(LinkInput::DialRefused, 0).backs_off());
                    }
                    At::Dial => {
                        link.input(LinkInput::DialPending, 0);
                    }
                    At::Handshake => {
                        link.input(LinkInput::DialMade, 0);
                        link.input(LinkInput::HandshakeBegun, 0);
                    }
                }
                link.withdraw();
                assert_eq!(link.wake_at(1), Some(1), "{role:?} {at:?}");
                let end = link.input(LinkInput::Tick, 1);
                assert_eq!(end.dial(), None, "{role:?} {at:?}");
                assert!(!end.ends_session());
                assert_eq!(end.rests(), role == LinkRole::Dial);
                assert_eq!(end.removes(), role == LinkRole::Attached);
                assert_eq!(end.gives_up_dial().is_some(), at == At::Dial);
                assert_eq!(end.end_handshake().is_some(), at == At::Handshake);
                assert_eq!(link.phase(), LinkPhase::Closed);
                assert_eq!(link.wake_at(2), None);
            }
        }
    }

    /// A node held by its zid waits the session's own wait before its next dial, each wait after it
    /// no shorter, and never none. Turned red by a wait that shrinks or a first wait of none.
    #[cfg(feature = "session-close-ingress")]
    #[test]
    fn a_held_node_waits_the_sessions_wait_and_no_less_after() {
        let first = TIMES.redial_ms.expect("the times dial again").get();
        assert_eq!(TIMES.held_node_wait_ms(0), first);
        let once = LinkTimes {
            redial_ms: None,
            ..TIMES
        };
        for times in [TIMES, once] {
            let mut last = 1;
            for rounds in 0..70 {
                let wait = times.held_node_wait_ms(rounds);
                assert!(wait >= last, "{rounds}: {wait} after {last}");
                last = wait;
            }
        }
    }

    /// The dial role's handshake that reached a node another face holds ends and stands by; the
    /// time moves nothing then, and the first endpoint is dialled once the node is free. A taken
    /// face in the same place goes instead.
    #[test]
    fn a_dial_role_stands_by_for_a_held_node_and_dials_once_it_is_free() {
        let mut slot = MaybeUninit::uninit();
        let link = made(&mut slot, TIMES, 2);
        link.input(LinkInput::Open, 0);
        link.input(LinkInput::DialMade, 0);
        link.input(LinkInput::HandshakeBegun, 0);
        let held = link.input(LinkInput::HeldElsewhere, 5);
        assert_eq!(held.end_handshake(), Some(0));
        assert_eq!(held.dial(), None);
        assert!(!held.removes());
        assert_eq!(link.phase(), LinkPhase::Held);
        assert_eq!(link.wake_at(5), None);
        assert!(link.input(LinkInput::Tick, 1_000_000 * MS).is_empty());
        assert_eq!(link.input(LinkInput::NodeFree, 6).dial(), Some(0));
        assert_eq!(link.phase(), LinkPhase::Dialing { row: 0 });

        let mut slot = MaybeUninit::uninit();
        let other = taken(&mut slot, 1);
        other.input(LinkInput::Taken, 0);
        let gone = other.input(LinkInput::HeldElsewhere, 1);
        assert_eq!(gone.end_handshake(), Some(0));
        assert!(gone.removes());
    }

    /// The dial role's link up that ended while another face holds its node stands by for the
    /// node, its link lost and nothing dialled, and dials the first endpoint once the node is free:
    /// the session with the node stood all along. Where departures are held it stands by once the
    /// lost link's departure is told, and a loss after that is dialled again as any loss is. A
    /// taken face's link held so goes with it, and the dial role of a session that dials nothing
    /// again ends it as a loss does. CONTROL: the same link up ended with no other face holding the
    /// node is dialled again. Turned red by a link up held elsewhere read as lost
    /// (`UnicastLink::held_up`), or by `link.held` of `sources/session/unicast_link.scxml`
    /// leading anywhere but `Held`.
    #[cfg(all(feature = "link-dial-walk", feature = "session-unicast-accept"))]
    #[test]
    fn a_dial_roles_link_up_cut_at_a_held_node_stands_by_for_it() {
        let mut slot = MaybeUninit::uninit();
        let link = made(&mut slot, TIMES, 2);
        bring_up(link, 0);
        let held = link.input(LinkInput::HeldElsewhere, 10);
        assert!(held.lose(), "the link that ended is lost");
        assert_eq!(held.dial(), None);
        assert!(!held.ends_session() && !held.removes());
        #[cfg(feature = "face-departures")]
        {
            assert!(held.departs());
            assert_eq!(link.phase(), LinkPhase::Departing);
            let told = link.input(LinkInput::DepartureTold, 11);
            assert_eq!(told.dial(), None, "told, it stands by");
            assert!(!told.departs());
        }
        assert_eq!(link.phase(), LinkPhase::Held);
        assert!(link.input(LinkInput::Tick, 1_000_000 * MS).is_empty());
        assert_eq!(link.input(LinkInput::NodeFree, 12).dial(), Some(0));
        assert!(link.input(LinkInput::DialMade, 12).begin_handshake());
        link.input(LinkInput::HandshakeBegun, 12);
        assert!(link.input(LinkInput::Established, 12).bring_up());
        let lost = link.input(LinkInput::Ended, 13);
        assert_eq!(
            redial_of(link, lost, 13).dial(),
            Some(0),
            "CONTROL: a loss after the stand-by is dialled again"
        );

        let mut slot = MaybeUninit::uninit();
        let other = taken(&mut slot, 1);
        other.input(LinkInput::Taken, 0);
        assert!(other.input(LinkInput::Established, 1).bring_up());
        let gone = other.input(LinkInput::HeldElsewhere, 2);
        assert!(
            gone.lose() && gone.removes(),
            "a taken face goes with its link"
        );

        let mut slot = MaybeUninit::uninit();
        let once = made(
            &mut slot,
            LinkTimes {
                redial_ms: None,
                ..TIMES
            },
            2,
        );
        bring_up(once, 0);
        assert!(
            once.input(LinkInput::HeldElsewhere, 1).ends_session(),
            "a session that dials nothing again ends as at a loss"
        );
    }

    /// Stand `link`, the dial role's over two endpoints, by: its handshake at the last endpoint
    /// when `last`, the first refused, else at the first, ended for a node held elsewhere.
    fn stand_by(link: &mut UnicastLink, last: bool, now_us: u64) {
        if !matches!(link.phase(), LinkPhase::Dialing { .. }) {
            link.input(LinkInput::Open, now_us);
        }
        if last {
            link.input(LinkInput::DialRefused, now_us);
        }
        link.input(LinkInput::DialMade, now_us);
        link.input(LinkInput::HandshakeBegun, now_us);
        let held = link.input(LinkInput::HeldElsewhere, now_us);
        assert_eq!(held.end_handshake(), Some(usize::from(last)));
        assert_eq!(link.phase(), LinkPhase::Held);
    }

    /// A stand-by that reached no node goes on by the walk, from the endpoint its handshake was
    /// cut at: the next endpoint is dialled, and past the last the open's retry answers as it
    /// does where a handshake ended, with its pace's wait while it lasts and the session's end
    /// once it is over, its bound counted through the stand-by. It ends no handshake: the
    /// stand-by ended its own. CONTROL: a free node is dialled from the first endpoint at once,
    /// whatever the retry. Turned red by a stand-by that answers an unreached node as a free one
    /// (`dial_row(0)`), or by a `Held` of `sources/session/unicast_link.scxml` that leaves only
    /// by `held.over`.
    #[test]
    fn a_stand_by_that_reached_no_node_walks_on_by_the_opens_retry() {
        let mut slot = MaybeUninit::uninit();
        let link = made(&mut slot, TIMES, 2);
        stand_by(link, false, 0);
        let on = link.input(LinkInput::NodeUnreached, 7);
        assert_eq!(on.dial(), Some(1), "the endpoint after the one cut");
        assert_eq!(on.end_handshake(), None);
        assert_eq!(link.phase(), LinkPhase::Dialing { row: 1 });

        let mut slot = MaybeUninit::uninit();
        let once = made(&mut slot, TIMES, 2);
        stand_by(once, true, 0);
        let end = once.input(LinkInput::NodeUnreached, 7);
        assert!(end.ends_session(), "an open tried once ends");
        assert_eq!(end.dial(), None);
        assert_eq!(end.end_handshake(), None);
        assert!(!end.rests() && !end.removes() && !end.backs_off());
        assert_eq!(once.phase(), LinkPhase::Closed);

        let mut slot = MaybeUninit::uninit();
        let control = made(&mut slot, TIMES, 2);
        stand_by(control, true, 0);
        assert_eq!(
            control.input(LinkInput::NodeFree, 7).dial(),
            Some(0),
            "CONTROL: a free node is dialled at once"
        );

        let times = LinkTimes {
            open_retry: OpenRetry::For { ms: 250 },
            ..TIMES
        };
        let mut slot = MaybeUninit::uninit();
        let paced = made(&mut slot, times, 2);
        stand_by(paced, true, 0);
        let off = paced.input(LinkInput::NodeUnreached, 7);
        assert!(off.backs_off());
        assert!(!off.ends_session());
        assert_eq!(off.dial(), None, "no endpoint before the pace's wait");
        assert_eq!(off.end_handshake(), None);
        let until = 7 + 100 * MS;
        assert_eq!(paced.phase(), LinkPhase::Backoff { until_us: until });
        assert_eq!(paced.wake_at(7), Some(until));
        assert!(
            !paced.open_settled(),
            "an open waits through the retry again"
        );
        assert!(paced.input(LinkInput::Tick, until - 1).is_empty());
        assert_eq!(paced.input(LinkInput::Tick, until).dial(), Some(0));
        stand_by(paced, true, until);
        let end = paced.input(LinkInput::NodeUnreached, 250 * MS);
        assert!(end.ends_session(), "the bound passed while it stood by");
        assert_eq!(end.dial(), None);
        assert_eq!(paced.phase(), LinkPhase::Closed);
    }

    /// Past the last endpoint, a stand-by that reached no node leaves as the walk does for the
    /// link it is: one the session goes on without rests, ending no session and keeping its face;
    /// one that has been up waits `redial_ms` from when the node was read, and dials the first
    /// endpoint then. Turned red by a stand-by that ends the session whatever its link is, or
    /// that dials at once.
    #[test]
    fn a_stand_by_that_reached_no_node_rests_or_waits_to_dial_again_as_its_link_does() {
        let mut slot = MaybeUninit::uninit();
        let resting = made(&mut slot, TIMES, 2);
        resting.rest_when_unreached();
        stand_by(resting, true, 0);
        let rest = resting.input(LinkInput::NodeUnreached, 7);
        assert!(rest.rests());
        assert!(!rest.ends_session());
        assert!(!rest.removes());
        assert_eq!(rest.dial(), None);
        assert_eq!(resting.phase(), LinkPhase::Closed);

        let mut slot = MaybeUninit::uninit();
        let again = made(&mut slot, TIMES, 2);
        bring_up(again, 0);
        let lost = again.input(LinkInput::Ended, 1);
        assert_eq!(redial_of(again, lost, 1).dial(), Some(0));
        stand_by(again, true, 2);
        let off = again.input(LinkInput::NodeUnreached, 7);
        assert!(off.backs_off());
        assert!(!off.ends_session());
        assert_eq!(off.dial(), None);
        let until = 7 + 5000 * MS;
        assert_eq!(again.phase(), LinkPhase::Backoff { until_us: until });
        assert!(again.input(LinkInput::Tick, until - 1).is_empty());
        assert_eq!(again.input(LinkInput::Tick, until).dial(), Some(0));
    }

    /// The end of a handshake names the endpoint its link was dialled to, read before the walk
    /// moved on, and not the endpoint dialled next: the owner names the refusal by it and keeps
    /// no copy of where the link stood. Turned red by a row read after the walk
    /// (`Effects::end_handshake` answering `self.row`, or `from` read after the input).
    #[test]
    fn the_end_of_a_handshake_names_the_endpoint_it_was_dialled_to_not_the_next() {
        let mut slot = MaybeUninit::uninit();
        let link = made(&mut slot, TIMES, 3);
        link.input(LinkInput::Open, 0);
        let refused = link.input(LinkInput::DialRefused, 1);
        assert_eq!(refused.dial(), Some(1));
        assert_eq!(
            refused.end_handshake(),
            None,
            "a refused dial began no handshake"
        );
        assert!(link.input(LinkInput::DialMade, 2).begin_handshake());
        link.input(LinkInput::HandshakeBegun, 2);
        let over = link.input(LinkInput::Ended, 3);
        assert_eq!(
            over.end_handshake(),
            Some(1),
            "the endpoint the handshake ran over"
        );
        assert_eq!(over.dial(), Some(2), "the endpoint dialled next");
        link.input(LinkInput::DialMade, 4);
        link.input(LinkInput::HandshakeBegun, 4);
        let last = link.input(LinkInput::Ended, 5);
        assert_eq!(last.end_handshake(), Some(2));
        assert_eq!(last.dial(), None);
        assert!(last.ends_session(), "a link never up dials none again");
    }

    /// A dial given a bound of its own is given up there, and the next endpoint's dial, which the
    /// walk asks for afresh, at the open's timeout. Turned red by `deadline_from` reading no bound,
    /// or `dial_row` leaving a row's bound to the next.
    #[cfg(feature = "link-settings")]
    #[test]
    fn a_bounded_dial_is_given_up_at_its_bound_and_the_next_at_the_opens() {
        let mut slot = MaybeUninit::uninit();
        let link = made(&mut slot, TIMES, 2);
        link.input(LinkInput::Open, 0);
        link.bound_dial(LifeTimes {
            handshake_ms: Some(3),
            #[cfg(feature = "link-times")]
            retry: Default::default(),
            #[cfg(feature = "link-times")]
            attempt_ms: None,
        });
        assert!(link.input(LinkInput::DialPending, 0).is_empty());
        assert!(link.input(LinkInput::Tick, 3 * MS - 1).is_empty());
        let late = link.input(LinkInput::Tick, 3 * MS);
        assert_eq!(late.gives_up_dial(), Some(0), "at the endpoint's bound");
        assert_eq!(late.dial(), Some(1));
        assert!(link.input(LinkInput::DialPending, 3 * MS).is_empty());
        assert!(
            link.input(LinkInput::Tick, 3 * MS + 1000 * MS - 1)
                .is_empty(),
            "the next endpoint's dial is not held to the bound"
        );
        assert_eq!(
            link.input(LinkInput::Tick, 3 * MS + 1000 * MS)
                .gives_up_dial(),
            Some(1),
            "the open's timeout"
        );
    }

    /// Refuse the dial the link owes at `now_us`, its endpoint stating `retry`: when the wait the
    /// refusal came to is over, `None` where the walk dials on.
    #[cfg(feature = "link-times")]
    fn refused_at(link: &mut UnicastLink, retry: Option<LinkRetry>, now_us: u64) -> Option<u64> {
        link.bound_dial(LinkSettings::default().with_retry(retry).life_times());
        let refused = link.input(LinkInput::DialRefused, now_us);
        refused.backs_off().then(|| link.wake_at(now_us)).flatten()
    }

    /// The waits between the tries of an endpoint that states them are its own, at the open and
    /// once the session dials again, counted from the first again once a link was up; with no
    /// statement they are the session's, the CONTROL. Turned red by a wait read off the session's
    /// pace alone, or rounds that count on past a link.
    #[cfg(feature = "link-times")]
    #[test]
    fn an_endpoints_own_waits_pace_its_tries_at_the_open_and_after_a_loss() {
        let retry = Some(LinkRetry {
            first_ms: 30,
            most_ms: 50,
        });
        let times = LinkTimes {
            open_retry: OpenRetry::Endless,
            redial_ms: NonZeroU64::new(700),
            ..TIMES
        };
        let first = u64::from(RetryPace::FIRST_MS);
        for (stated, open, again) in [
            (retry, [30, 50], [30, 50]),
            (None, [first, 2 * first], [700, 700]),
        ] {
            let mut slot = MaybeUninit::uninit();
            let link = made(&mut slot, times, 1);
            link.input(LinkInput::Open, 0);
            assert_eq!(
                refused_at(link, stated, 0),
                Some(open[0] * MS),
                "{stated:?}"
            );
            let second = open[0] * MS;
            assert_eq!(link.input(LinkInput::Tick, second).dial(), Some(0));
            assert_eq!(
                refused_at(link, stated, second),
                Some(second + open[1] * MS),
                "{stated:?}"
            );
            let up = second + open[1] * MS;
            link.input(LinkInput::Tick, up);
            link.input(LinkInput::DialMade, up);
            link.input(LinkInput::HandshakeBegun, up);
            link.input(LinkInput::Established, up);
            link.input(LinkInput::Ended, up);
            #[cfg(feature = "face-departures")]
            link.input(LinkInput::DepartureTold, up);
            assert_eq!(refused_at(link, stated, up), Some(up + again[0] * MS));
            let next = up + again[0] * MS;
            link.input(LinkInput::Tick, next);
            #[cfg(not(feature = "retry-schedule"))]
            assert_eq!(refused_at(link, stated, next), Some(next + again[1] * MS));
            #[cfg(feature = "retry-schedule")]
            if stated.is_some() {
                assert_eq!(refused_at(link, stated, next), Some(next + again[1] * MS));
            }
        }
    }

    /// The statement of an endpoint whose config states a first wait of 0.
    #[cfg(feature = "link-times")]
    fn no_first_wait() -> LifeTimes {
        let mut stated = LinkSettings::default();
        stated.read_endpoint_config("tcp/192.0.2.7:7447#retry_period_init_ms=0");
        stated.life_times()
    }

    /// An endpoint whose config states a first wait of 0 is dialled once until its link is up,
    /// whatever the open's retry, and dialled again after a loss at the smallest wait the engine
    /// counts, 1 ms, round after round. Turned red by an open that waits for it, or by a wait of 0
    /// after the loss, which dials an endpoint that refuses at once again in the same turn without
    /// end.
    #[cfg(feature = "link-times")]
    #[test]
    fn an_endpoint_that_states_no_first_wait_is_dialled_once_until_its_link_was_up() {
        let times = LinkTimes {
            open_retry: OpenRetry::Endless,
            ..TIMES
        };
        let mut slot = MaybeUninit::uninit();
        let link = made(&mut slot, times, 1);
        link.input(LinkInput::Open, 0);
        assert!(!link.bound_dial(no_first_wait()), "its one dial is made");
        assert!(link.input(LinkInput::DialRefused, 0).ends_session());

        let mut slot = MaybeUninit::uninit();
        let link = made(&mut slot, times, 1);
        bring_up(link, 0);
        link.input(LinkInput::Ended, 0);
        #[cfg(feature = "face-departures")]
        link.input(LinkInput::DepartureTold, 0);
        for round in 0..3 {
            assert!(!link.bound_dial(no_first_wait()), "dialled after a loss");
            let now_us = round * MS;
            assert!(link.input(LinkInput::DialRefused, now_us).backs_off());
            assert_eq!(link.wake_at(now_us), Some(now_us + MS), "round {round}");
            assert_eq!(
                link.input(LinkInput::Tick, now_us + MS).dial(),
                Some(0),
                "round {round}"
            );
        }
    }

    /// An endpoint that states no first wait is passed over in each round after the one that dialled
    /// it, whichever row it is, and the round comes again at the other's waits, the session's.
    /// Turned red by a dial asked for again (`UnicastLink::bound_dial` answering no), or by a round
    /// that ends the walk, or comes sooner, for an endpoint dialled no more
    /// (`LinkData::leave_row`).
    #[cfg(feature = "link-times")]
    #[test]
    fn a_round_passes_over_an_endpoint_that_had_its_one_dial() {
        let times = LinkTimes {
            open_retry: OpenRetry::Endless,
            ..TIMES
        };
        for once in [0, 1] {
            let mut slot = MaybeUninit::uninit();
            let link = made(&mut slot, times, 2);
            let mut asked = link.input(LinkInput::Open, 0);
            let mut now_us = 0;
            for (round, wait_ms) in [100, 200, 400].into_iter().enumerate() {
                for row in 0..2 {
                    assert_eq!(asked.dial(), Some(row), "round {round}");
                    let stated = if row == once {
                        no_first_wait()
                    } else {
                        LifeTimes::default()
                    };
                    assert_eq!(
                        link.bound_dial(stated),
                        row == once && round > 0,
                        "row {row} of round {round}"
                    );
                    asked = link.input(LinkInput::DialRefused, now_us);
                }
                assert!(asked.backs_off(), "round {round}");
                now_us += wait_ms * MS;
                assert_eq!(link.wake_at(0), Some(now_us), "round {round}");
                asked = link.input(LinkInput::Tick, now_us);
            }
        }
    }

    /// How many endpoints the walk dialled before it settled is kept while the link is up: those
    /// before the one it settled on, and every one once a round had ended. Turned red by rounds
    /// counted from the first again as the link comes up (`LinkData::restart_rounds`).
    #[cfg(feature = "link-times")]
    #[test]
    fn a_link_that_is_up_says_how_many_endpoints_its_walk_dialled() {
        let times = LinkTimes {
            open_retry: OpenRetry::Endless,
            ..TIMES
        };
        for (refusals, walked) in [(0, 0), (1, 1), (3, 3), (4, 3)] {
            let mut slot = MaybeUninit::uninit();
            let link = made(&mut slot, times, 3);
            link.input(LinkInput::Open, 0);
            for _ in 0..refusals {
                if link.input(LinkInput::DialRefused, 0).backs_off() {
                    link.input(LinkInput::Tick, 100 * MS);
                }
            }
            link.input(LinkInput::DialMade, 100 * MS);
            link.input(LinkInput::HandshakeBegun, 100 * MS);
            assert!(link.input(LinkInput::Established, 100 * MS).bring_up());
            assert_eq!(link.rows_walked(), walked, "{refusals} refused");
        }
    }

    /// The rounds after a loss of a session whose rule has no first wait stay at its first re-dial
    /// wait whatever its factor. The CONTROL grows. Turned red by a rule that grows the raised wait
    /// (`LinkData::redial_wait_us`).
    #[cfg(all(feature = "retry-schedule", feature = "carries-reconnect-pace"))]
    #[test]
    fn a_redial_rule_of_no_first_wait_never_grows() {
        for (first_ms, waits_ms) in [(0, [1, 1, 1]), (1, [1, 2, 4])] {
            let mut slot = MaybeUninit::uninit();
            let link = made(
                &mut slot,
                LinkTimes {
                    redial_ms: NonZeroU64::new(1),
                    pace: PaceRule {
                        first_ms,
                        most_ms: 4000,
                        ..PaceRule::PICO
                    },
                    reconnect: Reconnect {
                        grows: true,
                        ..Reconnect::AT_ONCE
                    },
                    ..TIMES
                },
                1,
            );
            bring_up(link, 0);
            link.input(LinkInput::Ended, 0);
            #[cfg(feature = "face-departures")]
            link.input(LinkInput::DepartureTold, 0);
            let mut now_us = 0;
            for wait_ms in waits_ms {
                assert!(link.input(LinkInput::DialRefused, now_us).backs_off());
                now_us += wait_ms * MS;
                assert_eq!(link.wake_at(0), Some(now_us), "first {first_ms}");
                assert_eq!(link.input(LinkInput::Tick, now_us).dial(), Some(0));
            }
        }
    }

    /// A round over several endpoints comes again at the shortest wait one of them states, an
    /// endpoint that states none being due at the session's, and the open's bound still cuts the
    /// last wait. Turned red by the wait of the last endpoint dialled, by the session's wait left
    /// out where an endpoint states none, or by a stated wait past the bound.
    #[cfg(feature = "link-times")]
    #[test]
    fn a_round_comes_again_at_the_shortest_wait_of_its_endpoints() {
        let waits = |first_ms| {
            Some(LinkRetry {
                first_ms,
                most_ms: first_ms,
            })
        };
        let session = u64::from(RetryPace::FIRST_MS);
        for (stated, wait_ms) in [
            ([waits(40), waits(60)], 40),
            ([waits(60), waits(40)], 40),
            ([waits(5_000), waits(6_000)], 4_000),
            ([waits(5_000), None], session),
            ([None, waits(40)], 40),
            ([None, None], session),
        ] {
            let mut slot = MaybeUninit::uninit();
            let link = made(
                &mut slot,
                LinkTimes {
                    open_retry: OpenRetry::For { ms: 4_000 },
                    ..TIMES
                },
                2,
            );
            link.input(LinkInput::Open, 0);
            assert_eq!(refused_at(link, stated[0], 0), None, "the next is dialled");
            assert_eq!(
                refused_at(link, stated[1], 0),
                Some(wait_ms * MS),
                "{stated:?}"
            );
        }
    }

    /// An open waits for its first link as long as the longest its endpoints state, the session's
    /// own wait standing for an endpoint that states none, and for none where each states 0.
    /// A session that dials behind its open waits for none unless an endpoint states a wait.
    /// Turned red by the shortest or the last wait taken, by an endpoint that states none left
    /// out, by a 0 beside another endpoint's wait read as no wait at all, or by
    /// `OpenRetry::Behind` read as a session's own endless wait.
    #[cfg(feature = "link-times")]
    #[test]
    fn an_open_waits_the_longest_its_endpoints_state_and_for_none_where_all_state_zero() {
        let waits = |retry| FirstOpen { retry, waits: true };
        let of = |ms| OpenRetry::For { ms };
        let behind = FirstOpen {
            retry: OpenRetry::Endless,
            waits: false,
        };
        for (session, stated, first) in [
            (OpenRetry::Once, [None, None], waits(OpenRetry::Once)),
            (of(70), [None, None], waits(of(70))),
            (OpenRetry::Once, [Some(0), Some(0)], behind),
            (OpenRetry::Endless, [Some(0), Some(0)], behind),
            (OpenRetry::Once, [Some(90), Some(40)], waits(of(90))),
            (OpenRetry::Endless, [Some(40), Some(90)], waits(of(90))),
            (OpenRetry::Once, [Some(0), Some(90)], waits(of(90))),
            (OpenRetry::Once, [Some(0), None], waits(OpenRetry::Once)),
            (OpenRetry::Once, [None, Some(90)], waits(of(90))),
            (of(120), [None, Some(90)], waits(of(120))),
            (of(70), [Some(90), None], waits(of(90))),
            (
                OpenRetry::Endless,
                [None, Some(90)],
                waits(OpenRetry::Endless),
            ),
            (OpenRetry::Behind, [None, None], behind),
            (OpenRetry::Behind, [Some(0), None], behind),
            (
                OpenRetry::Behind,
                [None, Some(90)],
                waits(OpenRetry::Endless),
            ),
        ] {
            assert_eq!(
                session.first_open(stated.into_iter()),
                first,
                "{session:?} {stated:?}"
            );
        }
    }

    /// A port's tries wait as its endpoint states, each in place of the session's own and within the
    /// same bound, and as the session's where it states none. Turned red by a wait that does not
    /// grow, by one past the longest, or by one past the bound.
    #[cfg(feature = "link-times")]
    #[test]
    fn an_endpoints_waits_stand_in_for_the_paces_within_its_bound() {
        let stated = |most_ms| {
            LinkSettings::default().with_retry(Some(LinkRetry {
                first_ms: 30,
                most_ms,
            }))
        };
        let rule = PaceRule::PICO.of_endpoint(&stated(50));
        let mut pace = RetryPace::from(OpenRetry::For { ms: 100 }, rule, 0);
        assert_eq!(pace.next_wait_us(0), Some(30 * MS));
        assert_eq!(pace.next_wait_us(30 * MS), Some(50 * MS));
        assert_eq!(
            pace.next_wait_us(80 * MS),
            Some(20 * MS),
            "what is left of the bound"
        );
        assert_eq!(pace.next_wait_us(100 * MS), None);
        let held = PaceRule::PICO.of_endpoint(&stated(0));
        let mut pace = RetryPace::from(OpenRetry::Endless, held, 0);
        assert_eq!([0; 3].map(|_| pace.next_wait_us(0)), [Some(30 * MS); 3]);
        let own = PaceRule::PICO.of_endpoint(&LinkSettings::default());
        assert_eq!(own, PaceRule::PICO, "CONTROL: the session's");
    }

    /// An endpoint that states one of its waits and not the others is paced by that one over the
    /// session's others, as upstream lays an endpoint's `#retry_period_*` over its session's;
    /// the walk of the waits after some rounds grows from the first by the rule and holds at the
    /// longest. Turned red by a statement of one wait read as a statement of all, or a walk that
    /// grows past the longest.
    #[cfg(feature = "link-times")]
    #[test]
    fn an_endpoint_that_states_one_wait_keeps_the_sessions_others() {
        let session = PaceRule::PICO;
        let first = session.first_ms;
        let longest = |most_ms| RetryStated {
            most_ms: Some(most_ms),
            ..RetryStated::default()
        };
        let most = session.over(longest(4 * first));
        assert_eq!(most.first_ms, first, "the session's first");
        assert_eq!(
            [0, 1, 2, 3, 70, u32::MAX].map(|rounds| most.wait_after(rounds)),
            [first, 2 * first, 4 * first, 4 * first, 4 * first, 4 * first]
        );
        let init = session.over(RetryStated {
            first_ms: Some(7),
            ..RetryStated::default()
        });
        assert_eq!((init.first_ms, init.most_ms), (7, session.most_ms));
        assert_eq!(session.over(RetryStated::default()), session, "CONTROL");
    }

    /// Only a dial the network has not answered by its deadline is given up: one made, one
    /// refused, one still within its deadline and one let go of by a close are not, and the
    /// last endpoint's dial given up is given up as the session ends. Turned red by a give-up
    /// read off the effects that walk on (a dial, a wait or an end) rather than the deadline's
    /// arm of `dialing`.
    #[test]
    fn only_an_unanswered_dial_at_its_deadline_is_given_up() {
        let deadline = 1000 * MS;
        let mut slot = MaybeUninit::uninit();
        let link = made(&mut slot, TIMES, 3);
        assert_eq!(link.input(LinkInput::Open, 0).gives_up_dial(), None);
        assert!(link.input(LinkInput::DialPending, 0).is_empty());
        let early = link.input(LinkInput::Tick, deadline - 1);
        assert!(early.is_empty());
        assert_eq!(early.gives_up_dial(), None);
        let late = link.input(LinkInput::Tick, deadline);
        assert_eq!(late.gives_up_dial(), Some(0), "named by the row it dialled");
        assert_eq!(late.dial(), Some(1));
        assert!(!late.is_empty());
        link.input(LinkInput::DialPending, deadline);
        let refused = link.input(LinkInput::DialRefused, deadline + 10);
        assert_eq!(
            refused.gives_up_dial(),
            None,
            "a refusal is the dial's answer"
        );
        assert_eq!(refused.dial(), Some(2));
        link.input(LinkInput::DialPending, deadline + 10);
        let made_link = link.input(LinkInput::DialMade, deadline + 20);
        assert_eq!(
            made_link.gives_up_dial(),
            None,
            "a made link is the dial's answer"
        );
        assert!(made_link.begin_handshake());

        let mut slot = MaybeUninit::uninit();
        let lone = made(&mut slot, TIMES, 1);
        lone.input(LinkInput::Open, 0);
        lone.input(LinkInput::DialPending, 0);
        let ended = lone.input(LinkInput::Tick, deadline);
        assert_eq!(ended.gives_up_dial(), Some(0));
        assert!(ended.ends_session());
        assert_eq!(ended.dial(), None);

        let mut slot = MaybeUninit::uninit();
        let closing = made(&mut slot, TIMES, 1);
        closing.input(LinkInput::Open, 0);
        closing.input(LinkInput::DialPending, 0);
        let close = closing.input(LinkInput::Close, deadline);
        assert!(close.let_go());
        assert_eq!(
            close.gives_up_dial(),
            None,
            "a close lets go of the dial itself"
        );
    }

    /// The row that names a dial under way and its link's handshake is the life's: the row each
    /// dial asked for, kept while the handshake of its link runs, and 0 for a taken face. Turned
    /// red by a row read off anything but the walk's (`LinkData::row`).
    #[test]
    fn the_endpoint_row_names_the_dial_under_way_and_its_handshake() {
        let mut slot = MaybeUninit::uninit();
        let link = made(&mut slot, TIMES, 3);
        link.input(LinkInput::Open, 0);
        assert_eq!(link.endpoint_row(), 0);
        link.input(LinkInput::DialRefused, 0);
        assert_eq!(link.endpoint_row(), 1, "the next endpoint dialled");
        link.input(LinkInput::DialMade, 0);
        link.input(LinkInput::HandshakeBegun, 0);
        assert!(matches!(
            link.phase(),
            LinkPhase::Handshaking { row: 1, .. }
        ));
        assert_eq!(link.endpoint_row(), 1, "kept while its handshake runs");

        let mut slot = MaybeUninit::uninit();
        let taken = UnicastLink::init_in(&mut slot, TIMES, LinkRole::Taken, 3);
        taken.input(LinkInput::Taken, 0);
        assert_eq!(taken.endpoint_row(), 0);
    }

    /// What asks the dial again of a link lost at `now_us` with `lost`: where departures are held,
    /// the departure told after the loss, which itself asked no dial; where none is, the loss.
    fn redial_of(link: &mut UnicastLink, lost: Effects, now_us: u64) -> Effects {
        #[cfg(feature = "face-departures")]
        {
            assert!(lost.departs());
            assert_eq!(lost.dial(), None, "not before its departure is told");
            link.input(LinkInput::DepartureTold, now_us)
        }
        #[cfg(not(feature = "face-departures"))]
        {
            let _ = (link, now_us);
            lost
        }
    }

    /// Without held departures a lost link is dialled again at the loss from the first endpoint,
    /// whichever endpoint its last link was dialled to, and the carrier asks the owner nothing
    /// between the loss and the dial. Turned red by the ungated `link.lost` transition of
    /// `sources/session/unicast_link.scxml` leading anywhere but `Dialing`, or by `Self::lost`
    /// not readying row 0 (the dial would name row 1, the endpoint of the lost link).
    #[cfg(not(feature = "face-departures"))]
    #[test]
    fn a_lost_link_is_dialled_again_at_once_where_no_departure_is_held() {
        let mut slot = MaybeUninit::uninit();
        let link = made(&mut slot, TIMES, 2);
        link.input(LinkInput::Open, 0);
        link.input(LinkInput::DialRefused, 0);
        link.input(LinkInput::DialMade, 0);
        link.input(LinkInput::HandshakeBegun, 0);
        link.input(LinkInput::Established, 0);
        assert_eq!(link.phase(), LinkPhase::Up, "up over the second endpoint");
        assert_eq!(link.endpoint_row(), 1);
        let lost = link.input(LinkInput::Ended, 10);
        assert!(lost.lose());
        assert_eq!(lost.dial(), Some(0));
        assert_eq!(link.phase(), LinkPhase::Dialing { row: 0 });
        assert_eq!(link.wake_at(10), Some(10), "the dial is owed at once");
    }

    /// Tell `link` `input` at `now_us`: when it is next to be looked at once the input moved it.
    fn told(link: &mut UnicastLink, input: LinkInput, now_us: u64) -> Option<u64> {
        let _ = link.input(input, now_us);
        link.wake_at(now_us)
    }

    /// A face added to an endpoint of the session owes its open until it is told it, whether the
    /// session's open runs or not; the dial role's owes it only while that open runs, as a session
    /// that starts alone leaves its life idle; a taken face's never does. Turned red by an arm of
    /// `UnicastLink::owes_open` that answers another role's, or by one that reads an opened link.
    #[test]
    fn an_idle_life_owes_its_open_by_its_role() {
        for (role, running, over) in [
            (LinkRole::Added { row: 1 }, true, true),
            (LinkRole::Dial, true, false),
            (LinkRole::Taken, false, false),
            (LinkRole::Attached, false, false),
        ] {
            let mut slot = MaybeUninit::uninit();
            let link = UnicastLink::init_in(&mut slot, TIMES, role, 2);
            assert_eq!(link.owes_open(true), running, "{role:?}");
            assert_eq!(link.owes_open(false), over, "{role:?}");
            link.input(LinkInput::Open, 0);
            assert!(!link.owes_open(true), "{role:?}, opened");
        }
    }

    /// An open waits for a link from its idle state on, through a dial made, its handshake and a
    /// wait for the next try, and not while the dial is under way, whose answer is another's to
    /// bring; a link that was up is waited for no more, lost or not, nor is one whose life closed.
    /// Turned red by a state left out of `UnicastLink::opens`, or one that reads a link lost as
    /// never up.
    #[test]
    fn an_open_waits_for_a_link_never_up_and_not_for_a_dial_under_way() {
        let mut slot = MaybeUninit::uninit();
        let link = made(&mut slot, TIMES, 1);
        assert!(link.opens(), "idle");
        link.input(LinkInput::Open, 0);
        assert!(link.opens(), "its dial owed");
        link.input(LinkInput::DialPending, 0);
        assert!(!link.opens(), "its dial under way");
        link.input(LinkInput::DialMade, 0);
        assert!(link.opens(), "its dial made");
        link.input(LinkInput::HandshakeBegun, 0);
        assert!(link.opens(), "its handshake under way");
        link.input(LinkInput::Established, 0);
        assert!(!link.opens(), "up");
        link.input(LinkInput::Ended, 0);
        assert!(!link.opens(), "lost once up");
        link.input(LinkInput::Close, 0);
        assert!(!link.opens(), "closed");
    }

    /// The life says when it is next to be looked at after every input, whether the input raised an
    /// event or not: a dial owed a report, under way, made, a handshake, an established link, a
    /// wait and a closed link. Turned red by a state left out of `UnicastLink::wake_at`, or one
    /// that names another time.
    #[test]
    fn the_life_names_its_next_look_after_every_input() {
        let mut slot = MaybeUninit::uninit();
        let link = made(&mut slot, TIMES, 1);
        assert_eq!(told(link, LinkInput::Tick, 0), None, "idle");
        assert_eq!(told(link, LinkInput::Open, 0), Some(0), "owed a report");
        assert_eq!(told(link, LinkInput::DialPending, 0), Some(MS), "the look");
        assert_eq!(
            told(link, LinkInput::Tick, 5),
            Some(5 + MS),
            "no event: the next look from now"
        );
        assert_eq!(
            told(link, LinkInput::DialMade, 10),
            Some(10),
            "owed a report"
        );
        assert_eq!(
            told(link, LinkInput::HandshakeBegun, 10),
            Some(10 + 1000 * MS),
            "the open's timeout from the link"
        );
        assert_eq!(told(link, LinkInput::Established, 20), None, "up");
        #[cfg(feature = "face-departures")]
        {
            assert_eq!(
                told(link, LinkInput::Ended, 30),
                Some(30 + MS),
                "the next look of its departure"
            );
            assert_eq!(
                told(link, LinkInput::DepartureTold, 30),
                Some(30),
                "dialled again"
            );
        }
        #[cfg(not(feature = "face-departures"))]
        assert_eq!(
            told(link, LinkInput::Ended, 30),
            Some(30),
            "dialled again at the loss"
        );
        assert_eq!(
            told(link, LinkInput::DialRefused, 40),
            Some(40 + 5000 * MS),
            "the end of the wait"
        );
        assert_eq!(told(link, LinkInput::Close, 50), None, "closed");
    }

    /// The dial role's lost link is not dialled again until its departure is told: the loss
    /// leaves the life departing, which reads no other input, is looked at as often as a dial
    /// under way, and dials the first endpoint at `DepartureTold`; a close there lets go of
    /// nothing. A look reads the departure told only of a departing life whose place owes it no
    /// more. Turned red by a loss that dials at once (`link.lost` to `Dialing`), or a look that
    /// reads a departure told while its place still holds it.
    #[cfg(feature = "face-departures")]
    #[test]
    fn a_lost_link_dials_again_only_once_its_departure_is_told() {
        let mut slot = MaybeUninit::uninit();
        let link = made(&mut slot, TIMES, 2);
        assert_eq!(link.read_departure(|| false), LinkInput::Tick, "idle");
        bring_up(link, 0);
        assert_eq!(link.read_departure(|| false), LinkInput::Tick, "up");
        let lost = link.input(LinkInput::Ended, 10);
        assert!(lost.lose() && lost.departs());
        assert_eq!(lost.dial(), None);
        assert_eq!(link.phase(), LinkPhase::Departing);
        assert_eq!(link.wake_at(10), Some(10 + MS), "asked after as a dial is");
        for input in [
            LinkInput::Tick,
            LinkInput::DialRefused,
            LinkInput::NodeFree,
            LinkInput::Ended,
        ] {
            assert!(!link.input(input, 11).departs(), "{input:?}");
            assert_eq!(link.phase(), LinkPhase::Departing, "{input:?}");
        }
        assert_eq!(link.read_departure(|| true), LinkInput::Tick, "still held");
        assert_eq!(
            link.read_departure(|| false),
            LinkInput::DepartureTold,
            "told"
        );
        let told = link.input(LinkInput::DepartureTold, 12);
        assert_eq!(told.dial(), Some(0));
        assert_eq!(link.phase(), LinkPhase::Dialing { row: 0 });

        let mut slot = MaybeUninit::uninit();
        let link = made(&mut slot, TIMES, 2);
        bring_up(link, 0);
        link.input(LinkInput::Ended, 1);
        let close = link.input(LinkInput::Close, 2);
        assert!(!close.let_go(), "the lost link was let go of on the way in");
        assert_eq!(link.phase(), LinkPhase::Closed);
    }

    /// The census counts the life of a link taken off a port from the input that begins its
    /// handshake to the one that ends it, and no handshake the session dialled: not the dial
    /// role's, an added face's or an attached one's, which hold no port. CONTROL: each dialled life
    /// does run a handshake. Turned red by a move the census misses (`FaceLife::input`), or by a
    /// dialled handshake counted (`UnicastLink::counts_as_handshake`).
    #[test]
    fn a_census_counts_each_handshake_of_a_link_taken_off_a_port_while_it_runs() {
        let mut census = LifeCensus::NONE;
        let face = |role| FaceLife(UnicastLink::new(TIMES, role, 1));
        let handshaking = |life: &FaceLife| matches!(life.phase(), LinkPhase::Handshaking { .. });
        let dialled = [
            LinkInput::Open,
            LinkInput::DialMade,
            LinkInput::HandshakeBegun,
        ];

        let mut taken = face(LinkRole::Taken);
        let _ = taken.input(LinkInput::Taken, 0, &mut census);
        assert!(
            handshaking(&taken),
            "CONTROL: a taken link runs its handshake"
        );
        assert_eq!(
            census.handshakes(),
            1,
            "a taken link's handshake is counted"
        );

        let mut dial = face(LinkRole::Dial);
        for input in dialled {
            let _ = dial.input(input, 0, &mut census);
        }
        assert!(
            handshaking(&dial),
            "CONTROL: the dial role's life runs its handshake"
        );
        assert_eq!(
            census.handshakes(),
            1,
            "the dial role's handshake is not counted"
        );

        let mut added = face(LinkRole::Added { row: 0 });
        let mut attached = face(LinkRole::Attached);
        for input in dialled {
            let _ = added.input(input, 0, &mut census);
            let _ = attached.input(input, 0, &mut census);
        }
        assert!(
            handshaking(&added) && handshaking(&attached),
            "CONTROL: an added and an attached face run their handshakes"
        );
        assert_eq!(
            census.handshakes(),
            1,
            "neither dialled handshake is counted"
        );

        let mut second = face(LinkRole::Taken);
        let _ = second.input(LinkInput::Taken, 0, &mut census);
        assert_eq!(
            census.handshakes(),
            2,
            "a second taken link's handshake is counted"
        );
        let _ = taken.input(LinkInput::Established, 0, &mut census);
        assert!(!handshaking(&taken), "CONTROL: the taken link is up");
        assert_eq!(
            census.handshakes(),
            1,
            "a handshake that ended up is not counted"
        );
        let _ = second.input(LinkInput::Close, 0, &mut census);
        assert!(
            !handshaking(&second),
            "CONTROL: the second taken link is closed"
        );
        assert_eq!(
            census.handshakes(),
            0,
            "a handshake its link's close ended is not counted"
        );
        let _ = added.input(LinkInput::Close, 0, &mut census);
        let _ = attached.input(LinkInput::Close, 0, &mut census);
        assert_eq!(
            census.handshakes(),
            0,
            "a dialled handshake's close moves nothing it never counted"
        );
    }

    /// An open whose retry was ended, as the engine ends it for a dial refused for a reason no
    /// retry answers, dials each endpoint left of its walk once and ends past the last, however
    /// long its retry would have lasted, as zenoh-pico's open tries no locator again after such
    /// an error (`vendor/zenoh-pico/src/net/session.c` @ `last_non_retryable_ret = ret;`). The
    /// CONTROL refuses the same dials with the retry left whole, and waits to dial again. Turned
    /// red by `end_retry` leaving the retry, or by a walk it cuts short of the endpoints left.
    #[test]
    fn an_open_whose_retry_ended_dials_each_endpoint_left_once_and_ends() {
        let times = LinkTimes {
            open_retry: OpenRetry::Endless,
            ..TIMES
        };
        let mut slot = MaybeUninit::uninit();
        let link = made(&mut slot, times, 2);
        assert_eq!(link.input(LinkInput::Open, 0).dial(), Some(0));
        link.end_retry();
        assert!(link.open_left().over);
        assert_eq!(
            link.input(LinkInput::DialRefused, 1).dial(),
            Some(1),
            "the endpoint left is dialled"
        );
        let last = link.input(LinkInput::DialRefused, 2);
        assert!(last.ends_session() && !last.backs_off());
        assert_eq!(link.phase(), LinkPhase::Closed);

        let mut slot = MaybeUninit::uninit();
        let control = made(&mut slot, times, 2);
        control.input(LinkInput::Open, 0);
        assert!(!control.open_left().over, "CONTROL");
        assert_eq!(control.input(LinkInput::DialRefused, 1).dial(), Some(1));
        assert!(control.input(LinkInput::DialRefused, 2).backs_off());
    }

    /// Once the link was up, a retry ended changes no walk: the endpoints are dialled in turn and
    /// the session dials again from the first after its wait, as after any walk that failed, the
    /// open's retry being the open's alone. Turned red by a session ended, or a walk cut short,
    /// after the link was up.
    #[test]
    fn a_retry_ended_after_the_link_was_up_leaves_the_redial() {
        let mut slot = MaybeUninit::uninit();
        let link = made(&mut slot, TIMES, 2);
        assert_eq!(link.input(LinkInput::Open, 0).dial(), Some(0));
        assert!(link.input(LinkInput::DialMade, 1).begin_handshake());
        link.input(LinkInput::HandshakeBegun, 1);
        assert!(link.input(LinkInput::Established, 2).bring_up());
        let lost = link.input(LinkInput::Ended, 10);
        assert_eq!(redial_of(link, lost, 10).dial(), Some(0));
        link.end_retry();
        assert_eq!(link.input(LinkInput::DialRefused, 11).dial(), Some(1));
        let failed = link.input(LinkInput::DialRefused, 12);
        assert!(failed.backs_off() && !failed.ends_session());
        let until = 12 + 5000 * MS;
        assert_eq!(link.phase(), LinkPhase::Backoff { until_us: until });
        assert_eq!(link.input(LinkInput::Tick, until).dial(), Some(0));
    }
}
