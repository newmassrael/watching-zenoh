// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311il — host-owned handshake deadline config + comparator for the
//! engine-free unicast session FSM.
//!
//! The engine-free [`crate::session_fsm_unicast`] FSM is codegen'd
//! `--no-std` (`type Hal = NoOpHal`), so a W3C SCXML `<send delay>` would
//! be a dead element (NoOpHal's clock never advances). The FSM therefore
//! arms no self-timer; it owns the timeout TRANSITIONS only
//! (`link.open_timeout`, `init_ack.timeout`, `open_ack.timeout`,
//! `accepting.inactivity_timeout`, `closing.timeout`) and the host drive
//! loop owns the CLOCK, raising each event when its deadline elapses.
//! Mirrors the scouting drive loop's deadline measurement and the
//! reassembly dispatcher's deadline-sweep split: value = spec,
//! transition = statechart, clock = runtime.
//!
//! This module is the runtime-agnostic half — the spec-sourced deadline
//! VALUES ([`SessionTimeouts`]) plus the pure state -> deadline mapping
//! ([`handshake_deadline_for`]) — so the MCU drive loop reuses it exactly
//! as the AP `drive_session_until_terminal` does (the sibling of
//! [`crate::lease::LeaseCheckOutcome`] for the Established lease deadline).
//! The clock source + the `select!` race live in the runtime-specific
//! drive loop.

use crate::session_fsm_unicast::{SessionFsmUnicastEvent, SessionFsmUnicastState};

/// Host-owned handshake deadline values (docs/session-fsm.md §2.5).
///
/// NOT wire-encoded — unlike `crate::session_init_params::SessionInitParams::lease`
/// (the Established lease, which travels VLE-encoded in the OPEN body),
/// these are local timing config the host drive loop consults to raise
/// the FSM's handshake-timeout transitions. Carried host-side so SSOT is
/// preserved: the value is spec-sourced, the transition lives in the
/// statechart, and the clock lives in the runtime.
#[derive(Debug, Clone, Copy)]
pub struct SessionTimeouts {
    /// `LinkOpening` -> `link.open_timeout` window (§2.5: 5s).
    pub link_open_ms: u64,
    /// `Opening` whole-handshake: how long the initiator's handshake, its InitSyn to the peer's
    /// OpenAck, may take. A single bound armed once on entry to `Opening` and NOT reset when the
    /// InitAck moves it on; when it passes, the host raises the timeout event of the child it is
    /// in (`init_ack.timeout` in `SentInitSyn`, `open_ack.timeout` in `GotInitAck`). Neither
    /// upstream has a shorter window for one step: zenoh holds the whole open to
    /// `transport/unicast/open_timeout` (`io/zenoh-transport/src/unicast/manager.rs` @
    /// `tokio::time::timeout(self.config.unicast.open_timeout, async {`), and zenoh-pico both of
    /// its receives to one deadline (`vendor/zenoh-pico/src/transport/unicast/transport.c` @
    /// `z_clock_advance_ms(&recv_deadline, Z_TRANSPORT_CONNECT_TIMEOUT);`). [`OPEN_TIMEOUT_MS`]
    /// unless the host states the bound its node is configured with, and `u64::MAX`, no bound of
    /// the machine's, where the life of the link's face holds it
    /// ([`crate::link_life::LinkPhase::Handshaking`]).
    pub opening_ms: u64,
    /// How long the peer of an accepted link may leave each word of its handshake unsaid ->
    /// `accepting.inactivity_timeout` (§2.5: 1s, zenoh-pico's `Z_TRANSPORT_ACCEPT_TIMEOUT`): its
    /// InitSyn from the acceptor's first turn on the link, its OpenSyn from the InitAck. Counted
    /// anew at the InitAck, so an acceptor whose thread came late, and answered late, does not
    /// judge its peer by the time it spent itself; an accept that goes nowhere holds its place for
    /// twice this at most, as nothing else arms it again. zenoh and zenoh-pico count one time over
    /// both, zenoh-pico reading the link once more after its time passed. A host that stands for
    /// zenoh states its own: `transport/unicast/accept_timeout`, ten seconds.
    pub accepting_inactivity_ms: u64,
    /// `Closing` -> `closing.timeout` window (§2.5: 100ms).
    pub closing_ms: u64,
    /// The bounds of the handshake's two exchanges within its whole bound (`link-times`).
    #[cfg(feature = "link-times")]
    pub phases: PhaseBounds,
}

/// How long each exchange of a handshake may take, in either role, within the bound of the whole
/// handshake, which still ends it where it comes first: each counted from the instant the
/// exchange began. Neither upstream bounds an exchange apart ([`SessionTimeouts::opening_ms`]),
/// so `None`, the default, leaves it to the whole handshake's bound.
#[cfg(feature = "link-times")]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PhaseBounds {
    /// The Init exchange, in milliseconds: an initiator's from its InitSyn to the InitAck, an
    /// acceptor's from the link taken to the InitSyn.
    pub init_ms: Option<u64>,
    /// The Open exchange, in milliseconds: an initiator's from its OpenSyn to the OpenAck, an
    /// acceptor's from its InitAck to the OpenSyn.
    pub open_ms: Option<u64>,
}

#[cfg(feature = "link-times")]
impl PhaseBounds {
    /// The bound of the exchange a session in `state` waits in.
    const fn of(&self, state: SessionFsmUnicastState) -> Option<u64> {
        use SessionFsmUnicastState as S;
        match state {
            S::SentInitSyn => self.init_ms,
            S::GotInitAck => self.open_ms,
            #[cfg(feature = "session-unicast-accept")]
            S::AwaitingInitSyn => self.init_ms,
            #[cfg(feature = "session-unicast-accept")]
            S::SentInitAck => self.open_ms,
            _ => None,
        }
    }
}

/// How long an initiator's handshake may take when its host states no bound, in milliseconds:
/// ten seconds, the default both upstreams give it, zenoh's `transport/unicast/open_timeout`
/// (`commons/zenoh-config/src/defaults.rs` @ `open_timeout: 10_000,`) and zenoh-pico's
/// `Z_TRANSPORT_CONNECT_TIMEOUT` (`vendor/zenoh-pico/cmake/feature_config.cmake` @
/// `set(Z_TRANSPORT_CONNECT_TIMEOUT 10000`). A build with no configuration, an MCU image, still
/// needs a bound so that a peer that never answers does not hold the link forever.
pub const OPEN_TIMEOUT_MS: u64 = 10_000;

impl SessionTimeouts {
    /// The reference values: link.open 5s, the initiator's whole handshake [`OPEN_TIMEOUT_MS`],
    /// accepting.inactivity 1s, closing 100ms (docs/session-fsm.md §2.5).
    ///
    /// A named constructor rather than a `Default` impl so a caller
    /// cannot zero-fill the deadlines silently (mirrors
    /// `crate::session_init_params::SessionInitParams`'s deliberate
    /// no-`Default` policy — a zero deadline would fire every timeout
    /// immediately). Production callers source per-deploy overrides from
    /// `deploy.yaml`; this is the spec baseline.
    pub const fn spec_defaults() -> Self {
        Self {
            link_open_ms: 5_000,
            opening_ms: OPEN_TIMEOUT_MS,
            accepting_inactivity_ms: 1_000,
            closing_ms: 100,
            #[cfg(feature = "link-times")]
            phases: PhaseBounds {
                init_ms: None,
                open_ms: None,
            },
        }
    }

    /// The values an engine hands its drive loop when its host states none of its own: the
    /// reference values. The handshake's bound is a node's configuration and not a build limit,
    /// so a host that has one states it with [`Self::with_open_timeout`].
    pub const fn from_build() -> Self {
        Self::spec_defaults()
    }

    /// These deadlines with the initiator's whole handshake held to `open_timeout`, the bound a
    /// node states for one open of an endpoint (`transport/unicast/open_timeout`). A bound
    /// beyond `u64::MAX` milliseconds is held to `u64::MAX`, which the tracker's saturating
    /// arithmetic reads as never.
    pub const fn with_open_timeout(self, open_timeout: core::time::Duration) -> Self {
        let ms = open_timeout.as_millis();
        Self {
            opening_ms: if ms > u64::MAX as u128 {
                u64::MAX
            } else {
                ms as u64
            },
            ..self
        }
    }
}

/// One armed handshake deadline: the state whose entry arms it (the
/// re-arm key), the spec-sourced window, and the event the host raises
/// when it elapses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HandshakeDeadline {
    /// The state keyed for re-arm. The initiator's handshake is one bound keyed to
    /// its parent: the two `Opening` children (`SentInitSyn` / `GotInitAck`) map
    /// to `Opening`, so the bound is armed once on entry and is NOT reset as the
    /// children advance. The other keys (`LinkOpening`, the two `Accepting`
    /// children, `Closing`) re-arm on entry to that exact state, so a stale deadline that elapses after the
    /// phase advanced is keyed to a state that is no longer current and is
    /// discarded by the drive loop's key comparison (R311fa staleness rule).
    pub arming_key: SessionFsmUnicastState,
    /// The spec-sourced window in milliseconds (from [`SessionTimeouts`]).
    pub deadline_ms: u64,
    /// The timeout event the host raises once `deadline_ms` has elapsed
    /// since the deadline was armed.
    pub event: SessionFsmUnicastEvent,
}

/// Map the current leaf state to its host-owned handshake deadline, or
/// `None` for states that carry no host handshake deadline:
///   - `Init` — pre-handshake idle, no deadline.
///   - `Opening` / `Accepting` — compound parents; the current leaf is
///     always one of their atomic children, so these never appear as the
///     `get_current_state()` value, but they are matched for
///     exhaustiveness.
///   - `Established` — its lease deadline is owned by the separate,
///     keepalive-resetting [`crate::lease`] path, not the fixed
///     handshake sweep.
///   - `Closed` — the final state; nothing left to time out.
pub fn handshake_deadline_for(
    state: SessionFsmUnicastState,
    timeouts: &SessionTimeouts,
) -> Option<HandshakeDeadline> {
    use SessionFsmUnicastEvent as E;
    use SessionFsmUnicastState as S;
    let (arming_key, deadline_ms, event) = match state {
        S::LinkOpening => (S::LinkOpening, timeouts.link_open_ms, E::LinkOpenTimeout),
        // One bound over both children, keyed to the parent so the InitAck does not re-arm it;
        // the event is the one the current child handles, so it is never stale.
        S::SentInitSyn => (S::Opening, timeouts.opening_ms, E::InitAckTimeout),
        S::GotInitAck => (S::Opening, timeouts.opening_ms, E::OpenAckTimeout),
        // The accepting role's states and its deadline event exist in a build with
        // `session-unicast-accept` only (the session machine states that gate).
        #[cfg(feature = "session-unicast-accept")]
        S::AwaitingInitSyn | S::SentInitAck => (
            state,
            timeouts.accepting_inactivity_ms,
            E::AcceptingInactivityTimeout,
        ),
        S::Closing => (S::Closing, timeouts.closing_ms, E::ClosingTimeout),
        #[cfg(feature = "session-unicast-accept")]
        S::Accepting => return None,
        S::Init | S::Opening | S::Established | S::Closed => return None,
    };
    Some(HandshakeDeadline {
        arming_key,
        deadline_ms,
        event,
    })
}

/// Stateful host-side tracker for the currently-armed handshake deadline.
///
/// Wraps the [`SessionTimeouts`] config plus the arming-state key and the
/// monotonic instant the deadline was armed. A session drive loop calls
/// [`HandshakeDeadlineTracker::poll`] once per iteration to get the
/// in-flight deadline without re-deriving the arming-key staleness logic
/// inline — both session drive loops (the handshake-open loop in
/// `session_open` and the steady-state loop in `session_glue`) share this,
/// so the §2.5 deadline ownership has a single implementation:
///   - per-phase deadlines (LinkOpening / the two `Accepting` children /
///     Closing) re-arm on entry to their arming state;
///   - the `Opening` children share the parent `Opening` key, so the
///     initiator's whole-handshake bound is armed once and not reset as they
///     advance;
///   - a state with no host handshake deadline disarms the tracker.
pub struct HandshakeDeadlineTracker {
    timeouts: SessionTimeouts,
    armed: Option<(SessionFsmUnicastState, u64)>,
    /// The exchange under way that has a bound of its own ([`PhaseBounds`]), and when it is
    /// given up.
    #[cfg(feature = "link-times")]
    phase: Option<(SessionFsmUnicastState, u64)>,
}

impl HandshakeDeadlineTracker {
    /// Construct a disarmed tracker over the spec-sourced `timeouts`.
    pub fn new(timeouts: SessionTimeouts) -> Self {
        Self {
            timeouts,
            armed: None,
            #[cfg(feature = "link-times")]
            phase: None,
        }
    }

    /// [`Self::poll`] for the link `actions` holds, whose `Closing` waits for the peer to read the
    /// Close it was sent: a link closed with none (`establishment-failure = fin`) has nothing to
    /// wait for and its `Closing` is due at `now_ms`, as zenoh-pico closes the socket of a failed
    /// handshake at once.
    // Gated as the bundle it reads is.
    #[cfg(feature = "storage-profile")]
    pub fn poll_link<R: crate::link::SessionRuntime, T: wz_runtime_core::TimeSource>(
        &mut self,
        state: SessionFsmUnicastState,
        now_ms: u64,
        actions: &crate::session_actions::SessionLinkActions<R, T>,
    ) -> Option<(u64, SessionFsmUnicastEvent)> {
        // An InitSyn that came again and was answered again is a peer that asks anew: it has the
        // window for its OpenSyn from that answer, as from the first.
        #[cfg(feature = "session-unicast-accept")]
        if state == SessionFsmUnicastState::SentInitAck && actions.take_init_repeated() {
            self.armed = None;
        }
        let (deadline_ms, event) = self.poll(state, now_ms)?;
        let unheld =
            state == SessionFsmUnicastState::Closing && actions.ends_establishment_silently();
        Some((if unheld { now_ms } else { deadline_ms }, event))
    }

    /// Return the in-flight handshake deadline for `state` as an absolute
    /// monotonic-ms instant plus the event to raise when it elapses, or
    /// `None` if `state` carries no host handshake deadline (Init / the
    /// compound parents / Established / Closed — see
    /// [`handshake_deadline_for`]).
    ///
    /// `now_ms` is the runtime monotonic clock reading; it is consumed
    /// only when (re-)arming — i.e. when the arming-state key changes — so
    /// the per-phase deadlines measure from entry to their state and the
    /// `Opening` bound keeps its original armed-at instant across the child
    /// transitions. A state with no deadline disarms the tracker so
    /// a later re-entry re-arms from its own entry instant.
    ///
    /// A bound is counted from the end of the millisecond `now_ms` names, so the deadline never
    /// falls before its window has passed since the state was entered, and falls at most a
    /// millisecond after.
    pub fn poll(
        &mut self,
        state: SessionFsmUnicastState,
        now_ms: u64,
    ) -> Option<(u64, SessionFsmUnicastEvent)> {
        match handshake_deadline_for(state, &self.timeouts) {
            Some(hd) => {
                let armed_at = match self.armed {
                    Some((key, at)) if key == hd.arming_key => at,
                    _ => {
                        // A reading names the millisecond that has begun, and the state may have
                        // been entered anywhere in it: counted from the reading itself, the
                        // bound falls up to a millisecond before its window has passed, which
                        // the deadlines compared against later readings cannot make up.
                        let from = crate::dues::reading_end(now_ms);
                        self.armed = Some((hd.arming_key, from));
                        from
                    }
                };
                let deadline_ms = armed_at.saturating_add(hd.deadline_ms);
                #[cfg(feature = "link-times")]
                let deadline_ms = self.within_phase(state, now_ms, deadline_ms);
                Some((deadline_ms, hd.event))
            }
            None => {
                self.armed = None;
                #[cfg(feature = "link-times")]
                {
                    self.phase = None;
                }
                None
            }
        }
    }

    /// `deadline_ms`, the whole handshake's, or the deadline of the exchange `state` waits in
    /// where that has a bound of its own and comes first: armed as the whole's is, at the first
    /// reading that finds the session in the exchange. An exchange given up at its bound gives its
    /// link up there, as the whole handshake's bound does: its close waits for no answer of a peer
    /// that answered nothing.
    #[cfg(feature = "link-times")]
    fn within_phase(
        &mut self,
        state: SessionFsmUnicastState,
        now_ms: u64,
        deadline_ms: u64,
    ) -> u64 {
        let Some(bound_ms) = self.timeouts.phases.of(state) else {
            self.phase = self
                .phase
                .filter(|&(_, at_ms)| state == SessionFsmUnicastState::Closing && at_ms <= now_ms);
            return self.phase.map_or(deadline_ms, |(_, at_ms)| at_ms);
        };
        let phase_ms = match self.phase {
            Some((of, at_ms)) if of == state => at_ms,
            _ => {
                let at_ms = crate::dues::deadline_after(now_ms, bound_ms);
                self.phase = Some((state, at_ms));
                at_ms
            }
        };
        deadline_ms.min(phase_ms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session_fsm_unicast::{SessionFsmUnicastEvent as E, SessionFsmUnicastState as S};

    #[test]
    fn spec_defaults_match_section_2_5() {
        let t = SessionTimeouts::spec_defaults();
        assert_eq!(t.link_open_ms, 5_000);
        assert_eq!(t.opening_ms, 10_000);
        assert_eq!(t.accepting_inactivity_ms, 1_000);
        assert_eq!(t.closing_ms, 100);
    }

    /// With no bound stated, an initiator's handshake gets the ten seconds both upstreams give it,
    /// and no window of its own shorter than that.
    #[test]
    fn a_handshake_with_no_stated_bound_gets_upstreams_ten_seconds() {
        assert_eq!(OPEN_TIMEOUT_MS, 10_000);
        assert_eq!(SessionTimeouts::from_build().opening_ms, OPEN_TIMEOUT_MS);
        let t = SessionTimeouts::from_build();
        for state in [S::SentInitSyn, S::GotInitAck] {
            let hd = handshake_deadline_for(state, &t).expect("an opening deadline");
            assert_eq!(hd.deadline_ms, OPEN_TIMEOUT_MS);
        }
    }

    /// `with_open_timeout` states the initiator's whole handshake and nothing else, and a bound
    /// too long for the field is held to never rather than wrapped to a short one.
    #[test]
    fn with_open_timeout_states_the_opening_bound_and_keeps_the_rest() {
        let spec = SessionTimeouts::spec_defaults();
        let stated = spec.with_open_timeout(core::time::Duration::from_millis(3_000));
        assert_eq!(stated.opening_ms, 3_000);
        assert_eq!(stated.link_open_ms, spec.link_open_ms);
        assert_eq!(stated.accepting_inactivity_ms, spec.accepting_inactivity_ms);
        assert_eq!(stated.closing_ms, spec.closing_ms);
        let longest = spec.with_open_timeout(core::time::Duration::MAX);
        assert_eq!(longest.opening_ms, u64::MAX);
    }

    #[test]
    fn per_phase_states_map_to_their_own_arming_key() {
        let t = SessionTimeouts::spec_defaults();
        for (state, key, ms, ev) in [
            (S::LinkOpening, S::LinkOpening, 5_000, E::LinkOpenTimeout),
            (S::Closing, S::Closing, 100, E::ClosingTimeout),
        ] {
            let hd = handshake_deadline_for(state, &t).expect("per-phase deadline");
            assert_eq!(hd.arming_key, key);
            assert_eq!(hd.deadline_ms, ms);
            assert_eq!(hd.event, ev);
        }
    }

    /// The initiator's two handshake children share one bound keyed to `Opening`, each raising
    /// the event the statechart handles in it.
    #[test]
    fn opening_children_share_the_parent_arming_key() {
        let t =
            SessionTimeouts::spec_defaults().with_open_timeout(core::time::Duration::from_secs(3));
        for (child, ev) in [
            (S::SentInitSyn, E::InitAckTimeout),
            (S::GotInitAck, E::OpenAckTimeout),
        ] {
            let hd = handshake_deadline_for(child, &t).expect("opening deadline");
            assert_eq!(hd.arming_key, S::Opening);
            assert_eq!(hd.deadline_ms, 3_000);
            assert_eq!(hd.event, ev);
        }
    }

    /// The InitAck does not re-arm the bound: an OpenAck that is late is late against the
    /// instant the InitSyn went out, as upstream's one timer measures it.
    #[test]
    fn tracker_opening_children_keep_one_stamp() {
        let t =
            SessionTimeouts::spec_defaults().with_open_timeout(core::time::Duration::from_secs(3));
        let mut tr = HandshakeDeadlineTracker::new(t);
        assert_eq!(
            tr.poll(S::SentInitSyn, 1_000),
            Some((4_001, E::InitAckTimeout))
        );
        assert_eq!(
            tr.poll(S::GotInitAck, 2_500),
            Some((4_001, E::OpenAckTimeout))
        );
    }

    #[cfg(feature = "session-unicast-accept")]
    #[test]
    fn accepting_children_arm_the_same_window_each_at_its_entry() {
        let t = SessionTimeouts::spec_defaults();
        for child in [S::AwaitingInitSyn, S::SentInitAck] {
            let hd = handshake_deadline_for(child, &t).expect("accept deadline");
            assert_eq!(hd.arming_key, child);
            assert_eq!(hd.deadline_ms, 1_000);
            assert_eq!(hd.event, E::AcceptingInactivityTimeout);
        }
    }

    #[test]
    fn no_handshake_deadline_states_return_none() {
        let t = SessionTimeouts::spec_defaults();
        for state in [S::Init, S::Opening, S::Established, S::Closed] {
            assert!(handshake_deadline_for(state, &t).is_none());
        }
        // The compound accepting parent is never the current leaf, and has no deadline of its own.
        #[cfg(feature = "session-unicast-accept")]
        assert!(handshake_deadline_for(S::Accepting, &t).is_none());
    }

    #[test]
    fn tracker_per_phase_rearms_on_key_change() {
        let mut tr = HandshakeDeadlineTracker::new(SessionTimeouts::spec_defaults());
        // LinkOpening entered in the millisecond 1000 -> from its end, 1001 + 5000.
        assert_eq!(
            tr.poll(S::LinkOpening, 1_000),
            Some((6_001, E::LinkOpenTimeout))
        );
        // Re-poll same state at a later now does NOT re-arm (stamp kept).
        assert_eq!(
            tr.poll(S::LinkOpening, 4_999),
            Some((6_001, E::LinkOpenTimeout))
        );
        // Advancing to SentInitSyn re-arms from the new now (2001 + 10000).
        assert_eq!(
            tr.poll(S::SentInitSyn, 2_000),
            Some((12_001, E::InitAckTimeout))
        );
    }

    /// The peer of an accepted link has the window for its OpenSyn from the InitAck, however late
    /// the turn that sent it came, past the InitSyn's deadline included; and no later turn in
    /// either wait moves its deadline, so the two windows are all an accept can hold its place for.
    /// Turned red by a window counted once over both, or one armed again at a later turn.
    #[cfg(feature = "session-unicast-accept")]
    #[test]
    fn tracker_gives_the_peer_of_an_accepted_link_the_window_for_each_word() {
        for answered in [1_500, 2_001, 9_000] {
            let mut tr = HandshakeDeadlineTracker::new(SessionTimeouts::spec_defaults());
            for now in [1_000, 1_400] {
                assert_eq!(
                    tr.poll(S::AwaitingInitSyn, now),
                    Some((2_001, E::AcceptingInactivityTimeout))
                );
            }
            for now in [answered, answered + 700] {
                assert_eq!(
                    tr.poll(S::SentInitAck, now),
                    Some((answered + 1_001, E::AcceptingInactivityTimeout)),
                    "answered at {answered}"
                );
            }
        }
    }

    #[test]
    fn tracker_disarms_on_no_deadline_state_then_rearms_fresh() {
        let mut tr = HandshakeDeadlineTracker::new(SessionTimeouts::spec_defaults());
        assert_eq!(tr.poll(S::Closing, 1_000), Some((1_101, E::ClosingTimeout)));
        // Established has no host handshake deadline -> disarm.
        assert_eq!(tr.poll(S::Established, 2_000), None);
        // Re-entering a handshake state re-arms from the new now, not the
        // pre-disarm stamp.
        assert_eq!(tr.poll(S::Closing, 5_000), Some((5_101, E::ClosingTimeout)));
    }

    /// Each exchange of a handshake has its own bound where one is stated, counted from the
    /// exchange's start, and the whole handshake's bound where none is or where the whole's comes
    /// first; the whole's is not counted anew by either. The close that follows an exchange given
    /// up waits for nothing, and any other close its window. Turned red by an exchange's bound
    /// counted from the handshake's start, one outliving its exchange, or one that puts the
    /// whole's off.
    #[cfg(feature = "link-times")]
    #[test]
    fn each_exchange_ends_at_its_own_bound_within_the_whole_handshakes() {
        let timeouts = |init_ms, open_ms| SessionTimeouts {
            phases: PhaseBounds { init_ms, open_ms },
            ..SessionTimeouts::spec_defaults().with_open_timeout(core::time::Duration::from_secs(3))
        };
        for (init_ms, open_ms, deadlines) in [
            (Some(400), Some(500), [1_401, 2_701]),
            (Some(400), None, [1_401, 4_001]),
            (None, Some(500), [4_001, 2_701]),
            (Some(400), Some(2_500), [1_401, 4_001]),
            (None, None, [4_001, 4_001]),
        ] {
            let mut tracker = HandshakeDeadlineTracker::new(timeouts(init_ms, open_ms));
            let [init_at, open_at] = deadlines;
            for now_ms in [1_000, 1_300] {
                assert_eq!(
                    tracker.poll(S::SentInitSyn, now_ms),
                    Some((init_at, E::InitAckTimeout))
                );
            }
            for now_ms in [2_200, 2_600] {
                assert_eq!(
                    tracker.poll(S::GotInitAck, now_ms),
                    Some((open_at, E::OpenAckTimeout))
                );
            }
            let closed_at = if open_at == 4_001 { 4_102 } else { open_at };
            for now_ms in [open_at, open_at + 1] {
                assert_eq!(
                    tracker.poll(S::Closing, now_ms),
                    Some((closed_at, E::ClosingTimeout))
                );
            }
            assert_eq!(tracker.poll(S::Established, open_at + 2), None);
            assert_eq!(
                tracker.poll(S::Closing, open_at + 3),
                Some((open_at + 104, E::ClosingTimeout)),
                "a close of the link once up has its window"
            );
        }
    }

    /// An acceptor's exchanges are bounded as an initiator's are: the InitSyn it waits for by the
    /// Init's bound, the OpenSyn by the Open's. Turned red by a bound read in one role alone.
    #[cfg(all(feature = "link-times", feature = "session-unicast-accept"))]
    #[test]
    fn an_acceptors_exchanges_end_at_their_own_bounds() {
        let mut tracker = HandshakeDeadlineTracker::new(SessionTimeouts {
            phases: PhaseBounds {
                init_ms: Some(200),
                open_ms: Some(300),
            },
            ..SessionTimeouts::spec_defaults()
        });
        assert_eq!(
            tracker.poll(S::AwaitingInitSyn, 1_000),
            Some((1_201, E::AcceptingInactivityTimeout))
        );
        assert_eq!(
            tracker.poll(S::SentInitAck, 1_100),
            Some((1_401, E::AcceptingInactivityTimeout))
        );
        assert_eq!(
            tracker.poll(S::SentInitAck, 1_350),
            Some((1_401, E::AcceptingInactivityTimeout))
        );
    }

    /// A state entered anywhere in the millisecond a reading names has a deadline its whole
    /// window after the latest instant of that millisecond: the first reading at which the
    /// deadline has come is one at which the window has passed whenever in the millisecond the
    /// state was entered. Turned red by a tracker that counts the bound from the reading itself,
    /// whose deadline comes up to a millisecond before the window has passed.
    #[test]
    fn a_handshake_deadline_never_comes_before_its_window_has_passed() {
        let t = SessionTimeouts::spec_defaults();
        let entered_ms = 7_000;
        // In microseconds: the latest instant the reading `entered_ms` can stand for.
        let latest_entry_us = entered_ms * 1_000 + 999;
        for state in [S::LinkOpening, S::SentInitSyn, S::Closing] {
            let mut tr = HandshakeDeadlineTracker::new(t);
            let window_ms = handshake_deadline_for(state, &t)
                .expect("a handshake deadline")
                .deadline_ms;
            let (deadline_ms, _) = tr.poll(state, entered_ms).expect("armed");
            // The earliest instant a reading of `deadline_ms` can be made at is its start.
            assert!(
                deadline_ms * 1_000 >= latest_entry_us + window_ms * 1_000,
                "{state:?}: the deadline {deadline_ms} comes before {window_ms} ms have passed \
                 since an entry late in the millisecond {entered_ms}"
            );
            assert_eq!(
                deadline_ms,
                entered_ms + window_ms + 1,
                "{state:?}: and no more than a millisecond after the window"
            );
        }
    }
}
