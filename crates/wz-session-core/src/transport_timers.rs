// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The unicast session's own timers, kept with the session and not with what drives it: the
//! handshake deadline of the state the machine is in, the lease the peer is held to, the keep-alive
//! this end owes, and the application layer's wake.
//!
//! A drive loop asks when the next of them falls due ([`TransportTimers::next_due_ms`]), which is
//! how long it may wait for input, and hands the session the time once that may have come
//! ([`TransportTimers::fire_due`]). The loop holds no deadline and judges none, so every driver of
//! the session (a cooperative pump, a thread of its own, an async task) keeps the same timers, in
//! the same order, and a driver is the wait and nothing else.
//!
//! The lease's and the keep-alive's deadlines are read when one of them falls due, not at every
//! step: a step whose input only moves them later (a receipt, a frame sent) reads none. What can
//! bring one earlier (a duty armed, a handshake deadline that stood and no longer does, a stamp
//! changed through its door, a lease adopted) is what the timers compare at every step, and a
//! change there has them read the deadlines again at once. The wait a loop asks for and the
//! check it hands the time to keep one reading: the loop's question answers the first instant
//! as last read, which is never later than the deadline itself.
//!
//! [`TransportTimers::next_due_ms`]: crate::transport_timers::TransportTimers::next_due_ms
//! [`TransportTimers::fire_due`]: crate::transport_timers::TransportTimers::fire_due

use wz_runtime_core::TimeSource;

#[cfg(feature = "transport-keepalive")]
use crate::drive::{judge_keepalive, keepalive_deadlines, keepalive_wake_deadline};
use crate::drive::{judge_lease, lease_deadlines, lease_wake_deadline, SessionEngine};
use crate::driver_loop::{EventSink, IterationEvent};
use crate::link::SessionRuntime;
use crate::session_actions::SessionLinkActions;
use crate::session_timeouts::{HandshakeDeadlineTracker, SessionTimeouts};

/// The timers of one unicast session, beside its machine ([`SessionEngine`]) and its actions
/// ([`SessionLinkActions`]), which hold the lease's and the keep-alive's stamps.
pub struct TransportTimers {
    /// The handshake deadline of the state the machine is in, armed when the timers first see the
    /// state.
    handshake: HandshakeDeadlineTracker,
    /// The first instant at which the lease's or the keep-alive's check can fall due, as the
    /// timers last read the link's deadlines: none runs before it while what they were read under
    /// holds. A deadline that moved later since is found when this instant comes. 0 until the
    /// first read and after a check that judged one, so the step after reads them again.
    link_due_ms: u64,
    /// What the link's deadlines were last read under; `None` before the first read.
    read_under: Option<ReadUnder>,
}

/// What the link's lease and keep-alive deadlines were read under: whether a handshake deadline
/// stood, which keeps the lease's check out, whether each duty was armed, and the link's count of
/// writes that may have brought a deadline earlier. Each is a word read with no lock, and a step
/// whose input moves a deadline only later changes none of them.
#[derive(Clone, Copy)]
struct ReadUnder {
    moved: u64,
    handshake: bool,
    lease_armed: bool,
    #[cfg(feature = "transport-keepalive")]
    keepalive_armed: bool,
}

impl ReadUnder {
    /// What `actions`' link stands under now. The count is read first: a deadline read after it
    /// sees every write it counts.
    fn of<R: SessionRuntime, T: TimeSource>(
        actions: &SessionLinkActions<R, T>,
        handshake: bool,
    ) -> Self {
        use core::sync::atomic::Ordering;
        Self {
            moved: actions.link.deadlines_moved(),
            handshake,
            lease_armed: actions.link.lease_armed.load(Ordering::SeqCst),
            #[cfg(feature = "transport-keepalive")]
            keepalive_armed: actions.link.keepalive_armed.load(Ordering::SeqCst),
        }
    }

    /// Whether deadlines read under `self` still hold under `now`.
    fn holds_under(self, now: Self) -> bool {
        #[cfg(feature = "transport-keepalive")]
        if self.keepalive_armed != now.keepalive_armed {
            return false;
        }
        self.moved == now.moved
            && self.handshake == now.handshake
            && self.lease_armed == now.lease_armed
    }
}

impl TransportTimers {
    /// Timers over the session's handshake bounds, with no handshake deadline armed yet.
    pub fn new(timeouts: SessionTimeouts) -> Self {
        Self {
            handshake: HandshakeDeadlineTracker::new(timeouts),
            link_due_ms: 0,
            read_under: None,
        }
    }

    /// The first instant, in the session's monotonic milliseconds, at which one of its timers
    /// falls due: the handshake deadline of the state the machine is in, the lease's, the
    /// keep-alive's and the application layer's. `None` when none is armed. A state the timers
    /// see for the first time has its handshake deadline armed from the end of the millisecond
    /// `now_ms` names.
    ///
    /// Outside a handshake the lease's and the keep-alive's are the first of them as the timers
    /// last read it, at a check ([`Self::fire_due`]) or at a wait that found no reading to hold,
    /// while what it was read under holds: a receipt or a write since moved them only later,
    /// which the check finds when its instant comes, so a step between reads no stamp and no
    /// clock for them. A wait that reads them anew keeps that reading for the check.
    pub fn next_due_ms<R: SessionRuntime, T: TimeSource>(
        &mut self,
        engine: &SessionEngine<R, T>,
        actions: &SessionLinkActions<R, T>,
        now_ms: u64,
    ) -> Option<u64> {
        let handshake = self
            .handshake
            .poll(engine.get_current_state(), now_ms)
            .map(|(deadline_ms, _event)| deadline_ms);
        let link_ms = match self.link_due_held(actions, handshake.is_some()) {
            Some(held_ms) => held_ms,
            None => self.read_link_due(actions, handshake.is_some()),
        };
        let link = (link_ms != u64::MAX).then_some(link_ms);
        earlier(earlier(handshake, link), actions.app_wake_deadline_ms())
    }

    /// The first instant at which the lease's or the keep-alive's check can fall due, as the
    /// timers last read it, `u64::MAX` for neither armed, while that reading holds: no handshake
    /// deadline stands, no check judged one since, and what it was read under is unchanged.
    /// `None` where they are to be read anew.
    fn link_due_held<R: SessionRuntime, T: TimeSource>(
        &self,
        actions: &SessionLinkActions<R, T>,
        handshake: bool,
    ) -> Option<u64> {
        if handshake || self.link_due_ms == 0 {
            return None;
        }
        self.read_under?
            .holds_under(ReadUnder::of(actions, false))
            .then_some(self.link_due_ms)
    }

    /// The first instant at which the lease's or the keep-alive's check can fall due, read now,
    /// `u64::MAX` for neither armed. Outside a handshake the reading is held as a check's is, so
    /// a receipt after it is found by the check at its instant and not by the next wait; under
    /// one it is not held, since the check there leaves the lease out.
    fn read_link_due<R: SessionRuntime, T: TimeSource>(
        &mut self,
        actions: &SessionLinkActions<R, T>,
        handshake: bool,
    ) -> u64 {
        // Read before the deadlines, so the reading held sees every write the count names.
        let under = (!handshake).then(|| ReadUnder::of(actions, false));
        #[cfg(feature = "transport-keepalive")]
        let keepalive = keepalive_wake_deadline(actions);
        #[cfg(not(feature = "transport-keepalive"))]
        let keepalive: Option<u64> = None;
        let due_ms = earlier(lease_wake_deadline(actions), keepalive).unwrap_or(u64::MAX);
        if let Some(under) = under {
            self.read_under = Some(under);
            self.link_due_ms = due_ms;
        }
        due_ms
    }

    /// Give the session the time `now_ms` and raise what has fallen due by it: the handshake
    /// deadline's timeout event, or, in a state with no handshake deadline, the lease's check
    /// ([`IterationEvent::Lease`]); then the keep-alive's check
    /// ([`IterationEvent::KeepAlive`]), which sends one when it is owed. A check runs only once
    /// its deadline has passed, so a session whose timers are not due raises nothing.
    ///
    /// The lease's and the keep-alive's deadlines are read again only when the first of them, as
    /// last read, has come, or when what they were read under changed (a duty armed or lowered,
    /// a handshake deadline that stood or no longer does, a write that may bring one earlier); a
    /// step before that compares words and reads no stamp, clock or lease.
    ///
    /// The application layer's wake is not raised here: a loop raises it before it reads its
    /// input (`SessionLinkActions::take_app_wake_due`), so a stream of input cannot hold it off.
    pub fn fire_due<R: SessionRuntime, T: TimeSource, F: EventSink + ?Sized>(
        &mut self,
        engine: &mut SessionEngine<R, T>,
        actions: &SessionLinkActions<R, T>,
        now_ms: u64,
        on_event: &mut F,
    ) {
        // In Established the handshake tracker disarms and the lease's deadline applies: the later
        // of the session's establishment and its last input, plus the adopted window.
        let handshake = match self.handshake.poll(engine.get_current_state(), now_ms) {
            Some((deadline_ms, event)) => {
                if now_ms >= deadline_ms {
                    engine.process_event(event);
                }
                true
            }
            None => false,
        };
        let under = ReadUnder::of(actions, handshake);
        let holds = self.read_under.is_some_and(|read| read.holds_under(under));
        if holds && now_ms < self.link_due_ms {
            return;
        }
        self.read_under = Some(under);
        self.link_due_ms = check_link_deadlines(engine, actions, now_ms, handshake, on_event);
    }
}

/// The earlier of two instants either of which may be absent: the one present when only one is,
/// none when neither is. `Option`'s own order would put an absent instant first. Two words
/// compared: a fold over an iterator of options compiles a loop of its own in each caller.
fn earlier(a: Option<u64>, b: Option<u64>) -> Option<u64> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (Some(at), None) | (None, Some(at)) => Some(at),
        (None, None) => None,
    }
}

/// Read the link's lease and keep-alive deadlines and judge each that has passed by `now_ms`,
/// each by the deadlines read here, so the stamps are read once: the first instant either can
/// fall due, `u64::MAX` when neither duty is armed, or 0 when one was judged, since a judge
/// moves what the deadlines are read from (a tick ended, the machine told). The lease's is left
/// out while a handshake deadline stands. A session whose keep-alive worker has stopped (in
/// Closing) arms no deadline and sends nothing after its Close.
fn check_link_deadlines<R: SessionRuntime, T: TimeSource, F: EventSink + ?Sized>(
    engine: &mut SessionEngine<R, T>,
    actions: &SessionLinkActions<R, T>,
    now_ms: u64,
    handshake: bool,
    on_event: &mut F,
) -> u64 {
    let mut due_ms = u64::MAX;
    let mut judged = false;
    if !handshake {
        if let Some(deadlines) = lease_deadlines(actions) {
            let wake_ms = deadlines.wake();
            if now_ms >= wake_ms {
                let outcome = judge_lease(actions, engine, now_ms, deadlines);
                on_event.event(IterationEvent::Lease(outcome));
                judged = true;
            } else {
                due_ms = wake_ms;
            }
        }
    }
    #[cfg(feature = "transport-keepalive")]
    if let Some(deadlines) = keepalive_deadlines(actions) {
        match deadlines.earliest() {
            Some(deadline_ms) if now_ms >= deadline_ms => {
                let outcome = judge_keepalive(actions, now_ms, deadlines);
                on_event.event(IterationEvent::KeepAlive(outcome));
                judged = true;
            }
            Some(deadline_ms) => due_ms = due_ms.min(deadline_ms),
            None => {}
        }
    }
    if judged {
        0
    } else {
        due_ms
    }
}

#[cfg(test)]
mod tests {
    use super::earlier;

    /// The earlier of two instants is the one present, or the least of two: the wait a loop is
    /// told is never put off by an instant that is absent, and never brought to one. The CONTROL
    /// is `Option`'s own order, which reads an absent instant as the least. Turned red by an
    /// absent instant read as the earliest, or a present one dropped.
    #[test]
    fn the_earlier_of_two_instants_is_the_present_one_or_the_least() {
        assert!(None < Some(0_u64), "CONTROL: Option orders none first");
        assert_eq!(earlier(None, None), None);
        assert_eq!(earlier(Some(5), None), Some(5));
        assert_eq!(earlier(None, Some(5)), Some(5));
        assert_eq!(earlier(Some(5), Some(3)), Some(3));
        assert_eq!(earlier(Some(3), Some(5)), Some(3));
        assert_eq!(earlier(Some(u64::MAX), Some(4)), Some(4));
        assert_eq!(earlier(Some(7), Some(7)), Some(7));
    }
}
