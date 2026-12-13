// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The unicast session's own timers, kept with the session and not with what drives it: the
//! handshake deadline of the state the machine is in, the lease the peer is held to, the keep-alive
//! this end owes, and the application layer's wake.
//!
//! A drive loop hands the session the time once something may have come ([`TransportTimers::fire_due`]),
//! the one body that reads the deadlines: it judges what came and holds the first instant the next
//! is to be judged in the link's due word. The loop asks when that is ([`due_ms`]), which is how
//! long it may wait for input, and reads the word and nothing else; a loop that holds the timers
//! reads the deadlines where the word is to be read anew before it waits
//! ([`TransportTimers::due_ms`]), so no wait is a turn spent only reading them. The loop holds no deadline and
//! judges none, so every driver of the session (a cooperative pump, a thread of its own, an async
//! task) keeps the same timers, in the same order, and a driver is the wait and nothing else.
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
//! [`TransportTimers::fire_due`]: crate::transport_timers::TransportTimers::fire_due

use wz_runtime_core::TimeSource;

#[cfg(feature = "transport-keepalive")]
use crate::drive::{judge_keepalive, keepalive_deadlines};
use crate::drive::{judge_lease, lease_deadlines, SessionEngine};
use crate::driver_loop::{EventSink, IterationEvent};
use crate::due_word::{DUE_READ_ANEW, NO_DUE};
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

    /// Give the session the time `now_ms` and raise what has fallen due by it: the handshake
    /// deadline's timeout event, or, in a state with no handshake deadline, the lease's check
    /// ([`IterationEvent::Lease`]); then the keep-alive's check
    /// ([`IterationEvent::KeepAlive`]), which sends one when it is owed. A check runs only once
    /// its deadline has passed, so a session whose timers are not due raises nothing.
    ///
    /// Outside a handshake a step before the link's held due compares one word and reads no stamp,
    /// clock or lease; at the due the deadlines are read and judged, and the due held again is what
    /// they read, or one to be read anew at the next step where a check was judged. In a handshake
    /// every step reads them, and the due held is the earlier of theirs and the handshake's
    /// deadline, which a state seen for the first time arms from the end of the millisecond
    /// `now_ms` names: what a reader of the due is told ([`due_ms`]).
    ///
    /// The application layer's wake is not raised here: a loop raises it before it reads its
    /// input (`SessionLinkActions::take_app_wake_due`), so a stream of input cannot hold it off.
    /// Its instant is held in the due with the deadlines', so a wait reads the one word.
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
            actions.link.hold_due(due_ms.min(deadline_ms));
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

impl TransportTimers {
    /// When the link `actions` holds is next due at `now_ms`, read where it lies: [`due_ms`],
    /// with the deadlines read and their earliest held first where the due is to be read anew, so
    /// that a wait begun then waits for what is due and not for a turn that only reads it. Nothing
    /// is judged here: a deadline already reached leaves the due to be read anew, at once, by the
    /// turn that judges it after the input the link holds ([`Self::fire_due`]). The handshake's
    /// deadline is armed as `fire_due` arms it, from the first instant a state is seen.
    pub fn due_ms<R: SessionRuntime, T: TimeSource>(
        &mut self,
        engine: &SessionEngine<R, T>,
        actions: &SessionLinkActions<R, T>,
        now_ms: u64,
    ) -> Option<u64> {
        if actions.link.wait_due_ms() == DUE_READ_ANEW {
            let handshake = self.handshake.poll(engine.get_current_state(), now_ms);
            actions.link.begin_due_read();
            let due = link_deadlines_ms(actions, handshake.is_some())
                .min(handshake.map_or(u64::MAX, |(deadline_ms, _)| deadline_ms));
            actions
                .link
                .hold_due(if due > now_ms { due } else { DUE_READ_ANEW });
        }
        due_ms(actions, now_ms)
    }
}

/// The first instant the link's lease (left out while a handshake deadline stands) or its
/// keep-alive falls due, or the application layer's wake: `u64::MAX` with none armed. Read and not
/// judged, so a deadline already past is named as it stands.
fn link_deadlines_ms<R: SessionRuntime, T: TimeSource>(
    actions: &SessionLinkActions<R, T>,
    handshake: bool,
) -> u64 {
    let mut due_ms = actions.app_wake_deadline_ms().unwrap_or(u64::MAX);
    if !handshake {
        if let Some(lease_ms) = crate::drive::lease_wake_deadline(actions) {
            due_ms = due_ms.min(lease_ms);
        }
    }
    #[cfg(feature = "transport-keepalive")]
    if let Some(keepalive_ms) = crate::drive::keepalive_wake_deadline(actions) {
        due_ms = due_ms.min(keepalive_ms);
    }
    due_ms
}

/// When the link `actions` holds is next due, on the session's clock in milliseconds: the due its
/// timers held at their last step ([`TransportTimers::fire_due`]), the earliest of the transport's
/// deadlines and the application layer's wake; `now_ms` where the due is to be read anew
/// (re-armed since, or never read), which the next step reads; `None` where
/// nothing is armed. It reads the link's word and writes nothing: a reader at every unit of input
/// costs one load.
#[inline]
pub fn due_ms<R: SessionRuntime, T: TimeSource>(
    actions: &SessionLinkActions<R, T>,
    now_ms: u64,
) -> Option<u64> {
    match actions.link.wait_due_ms() {
        DUE_READ_ANEW => Some(now_ms),
        NO_DUE => None,
        due_ms => Some(due_ms),
    }
}

/// Read the link's lease and keep-alive deadlines and judge each that has passed by `now_ms`,
/// each by the deadlines read here, so the stamps are read once: the first instant either can
/// fall due, `u64::MAX` when neither duty is armed, or 0 when one was judged, since a judge
/// moves what the deadlines are read from (a tick ended, the machine told). The lease's is left
/// out while a handshake deadline stands. A session whose keep-alive worker has stopped (in
/// Closing) arms no deadline and sends nothing after its Close. The application layer's wake is
/// read with them and judged by none: what it adds is its instant.
fn check_link_deadlines<R: SessionRuntime, T: TimeSource, F: EventSink + ?Sized>(
    engine: &mut SessionEngine<R, T>,
    actions: &SessionLinkActions<R, T>,
    now_ms: u64,
    handshake: bool,
    on_event: &mut F,
) -> u64 {
    // A wake past due is raised by the next turn's start (`UnicastTransport::begin_input`), which
    // a due at or before now asks for.
    let mut due_ms = actions.app_wake_deadline_ms().unwrap_or(u64::MAX);
    let mut judged = false;
    if !handshake {
        if let Some(deadlines) = lease_deadlines(actions) {
            let wake_ms = deadlines.wake();
            if now_ms >= wake_ms {
                let outcome = judge_lease(actions, engine, now_ms, deadlines);
                on_event.event(IterationEvent::Lease(outcome));
                judged = true;
            } else {
                due_ms = due_ms.min(wake_ms);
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
