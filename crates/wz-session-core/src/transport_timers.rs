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
//! The lease and the keep-alive follow one rule for every preset: a peer is lost a whole lease
//! after it was last heard, and a KeepAlive is owed at the end of a tick the line was silent in. Their
//! due is a word of the link (`LinkState`'s due, the column a loop's one wait reads), re-armed lazily
//! as a deferred timer is: a receipt or a frame sent only stores its stamp, which moves a deadline
//! later and writes nothing to the due; at the due the deadlines are read again, and a peer heard
//! since is held for the time left. What may bring a deadline earlier (a lease adopted, a stamp
//! changed through its door, a duty armed or lowered) re-arms the due to be read at the next step.
//! The wait a loop asks for and the check it hands the time to keep one reading.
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
/// ([`SessionLinkActions`]), whose link holds the lease's and the keep-alive's due and stamps.
pub struct TransportTimers {
    /// The handshake deadline of the state the machine is in, armed when the timers first see the
    /// state.
    handshake: HandshakeDeadlineTracker,
}

impl TransportTimers {
    /// Timers over the session's handshake bounds, with no handshake deadline armed yet.
    pub fn new(timeouts: SessionTimeouts) -> Self {
        Self {
            handshake: HandshakeDeadlineTracker::new(timeouts),
        }
    }

    /// The first instant, in the session's monotonic milliseconds, at which one of its timers
    /// falls due: the handshake deadline of the state the machine is in, the lease's, the
    /// keep-alive's and the application layer's. `None` when none is armed. A state the timers
    /// see for the first time has its handshake deadline armed from the end of the millisecond
    /// `now_ms` names.
    ///
    /// Outside a handshake the lease's and the keep-alive's are the link's due as last read, while
    /// it is held: a receipt or a write since moved them only later, which the check finds when the
    /// due comes, so a step between reads no stamp and no clock for them. A due to be read anew is
    /// read here and held for the check.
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
        // In a handshake the deadlines are read at every call, and held all the same: a driver
        // that waits on the link's word alone would find a word left to be read anew due at once,
        // at every step, until the handshake's own deadline, which no step reached then.
        let link_ms = match actions.link.held_due_ms() {
            Some(held_ms) if handshake.is_none() => held_ms,
            _ => {
                actions.link.begin_due_read();
                let due_ms = read_link_due(actions);
                actions.link.hold_due(due_ms);
                due_ms
            }
        };
        let link = (link_ms != u64::MAX).then_some(link_ms);
        earlier(earlier(handshake, link), actions.app_wake_deadline_ms())
    }

    /// Give the session the time `now_ms` and raise what has fallen due by it: the handshake
    /// deadline's timeout event, or, in a state with no handshake deadline, the lease's check
    /// ([`IterationEvent::Lease`]); then the keep-alive's check
    /// ([`IterationEvent::KeepAlive`]), which sends one when it is owed. A check runs only once
    /// its deadline has passed, so a session whose timers are not due raises nothing.
    ///
    /// Outside a handshake a step before the link's held due compares one word and reads no stamp,
    /// clock or lease; at the due the deadlines are read and judged, and the due held again is what
    /// they read, or one to be read anew at the next step where a check was judged.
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
        if let Some((deadline_ms, event)) = self.handshake.poll(engine.get_current_state(), now_ms)
        {
            if now_ms >= deadline_ms {
                crate::drive::step_session(engine, event);
            }
            actions.link.begin_due_read();
            let due_ms = check_link_deadlines(engine, actions, now_ms, true, on_event);
            actions.link.hold_due(due_ms);
            return;
        }
        if actions
            .link
            .held_due_ms()
            .is_some_and(|due_ms| now_ms < due_ms)
        {
            return;
        }
        actions.link.begin_due_read();
        let due_ms = check_link_deadlines(engine, actions, now_ms, false, on_event);
        actions.link.hold_due(due_ms);
    }
}

/// The first instant at which the lease's or the keep-alive's check can fall due, read now,
/// `u64::MAX` for neither armed.
fn read_link_due<R: SessionRuntime, T: TimeSource>(actions: &SessionLinkActions<R, T>) -> u64 {
    #[cfg(feature = "transport-keepalive")]
    let keepalive = keepalive_wake_deadline(actions);
    #[cfg(not(feature = "transport-keepalive"))]
    let keepalive: Option<u64> = None;
    earlier(lease_wake_deadline(actions), keepalive).unwrap_or(u64::MAX)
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
    // A KeepAlive owed since its link had no room is tried at each turn, not woken for: a wake at
    // once would spin on a link whose room has not come back.
    #[cfg(feature = "transport-keepalive")]
    if actions.send_owed_keep_alive() {
        on_event.event(IterationEvent::KeepAlive(
            crate::lease::KeepAliveCheckOutcome::Emitted,
        ));
    }
    // A retraction owed since its link had no room is not sent here. This step is the read's,
    // which in a runtime of face locks holds the reader's seat and the face's read slot and not
    // the lock the declaration cache is kept under (`docs/design/d6-one-lock.md` 4.3.1), so a
    // take of the cache here races every declaration made beside the read. The keep-alive's turn
    // sends it (`crate::drive::check_keepalive_deadline`), and so does the next declaration or
    // retraction.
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
