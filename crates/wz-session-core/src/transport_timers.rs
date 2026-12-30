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

#[cfg(feature = "reader-never-waits")]
use crate::drive::end_as_expired;
#[cfg(feature = "transport-keepalive")]
use crate::drive::{judge_keepalive, keepalive_deadlines};
use crate::drive::{judge_lease, lease_deadlines, SessionEngine};
use crate::driver_loop::{EventSink, IterationEvent};
use crate::due_word::{DUE_READ_ANEW, NO_DUE};
#[cfg(feature = "reader-never-waits")]
use crate::link::BoxedLinkDriver;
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
        self.read_due(
            engine,
            actions,
            now_ms,
            Some(&mut crate::face_read::walk::Around(on_event)),
        );
    }

    /// When the link `actions` holds is next due at `now_ms`, read where it lies: [`due_ms`],
    /// with the deadlines read and their earliest held first where the due is to be read anew, so
    /// that a wait begun then waits for what is due and not for a turn that only reads it. Nothing
    /// is judged here: a deadline already reached leaves the due to be read anew, at once, by the
    /// turn that judges it after the input the link holds ([`Self::fire_due`]). The handshake's
    /// deadline is armed as `fire_due` arms it, from the first instant a state is seen.
    pub fn due_ms<R: SessionRuntime, T: TimeSource>(
        &mut self,
        engine: &mut SessionEngine<R, T>,
        actions: &SessionLinkActions<R, T>,
        now_ms: u64,
    ) -> Option<u64> {
        if actions.link.wait_due_ms() == DUE_READ_ANEW {
            self.read_due(engine, actions, now_ms, None);
        }
        due_ms(actions, now_ms)
    }

    /// The one read of the link's deadlines, the turn's and a waiter's: the handshake's deadline
    /// armed, the deadlines read and their earliest held in the link's due. With `judge` what has
    /// fallen due is judged and raised to it ([`Self::fire_due`]); with none a deadline reached
    /// leaves the due to be read anew, for the turn to judge after the input the link holds
    /// ([`Self::due_ms`]). Outside a handshake a turn before the held due reads nothing. A request
    /// from outside the link's loop that stands (`SessionLinkActions::out_of_band_owed`) is due at
    /// once, so it leaves the due to be read anew until the loop's service takes it; so does a
    /// waiter's read of a link that ended under its session (`SessionLinkActions::link_end_owed`).
    // Over no sink's type, so the turn and every waiter of every driver share one body. A hint and
    // not `inline(never)`: forced out of line, it moved the inlining of the record walk beside it.
    #[inline]
    fn read_due<R: SessionRuntime, T: TimeSource>(
        &mut self,
        engine: &mut SessionEngine<R, T>,
        actions: &SessionLinkActions<R, T>,
        now_ms: u64,
        mut judge: Option<&mut dyn EventSink>,
    ) {
        let judging = judge.is_some();
        // In Established the handshake tracker disarms and the lease's deadline applies: the later
        // of the session's establishment and its last input, plus the adopted window.
        // The end of the clock stands for none.
        let mut handshake_ms = u64::MAX;
        if let Some((deadline_ms, event)) =
            self.handshake
                .poll_link(engine.get_current_state(), now_ms, actions)
        {
            if now_ms >= deadline_ms {
                if let Some(sink) = &mut judge {
                    crate::drive::step_session(engine, event, &mut **sink);
                }
            }
            handshake_ms = deadline_ms;
        } else if judging
            && !actions.firsts_wait()
            && actions
                .link
                .held_due_ms()
                .is_some_and(|due_ms| now_ms < due_ms)
        {
            return;
        }
        actions.link.begin_due_read();
        #[cfg(all(
            feature = "link-admission",
            feature = "session-unicast-accept",
            target_has_atomic = "ptr"
        ))]
        if judging {
            actions.leave_books_told();
        }
        let handshake = handshake_ms != u64::MAX;
        let due_ms =
            check_link_deadlines(engine, actions, now_ms, handshake, judge).min(handshake_ms);
        // Asked after the reading began: a request staged before it re-armed the due the reading
        // took, and one staged since takes the reading's mark away. A link that ended under its
        // session is the next step's to read, not a wait's: the step that judges here read it.
        let due_ms = if actions.out_of_band_owed() || (!judging && actions.link_end_owed()) {
            DUE_READ_ANEW
        } else {
            due_ms
        };
        actions.link.hold_due(if judging || due_ms > now_ms {
            due_ms
        } else {
            DUE_READ_ANEW
        });
    }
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

/// When an established link whose session bounds how long its peer may take nothing
/// (`LINK_TX_NO_PROGRESS_MS`) is to be asked next how long it has: at `now_ms` or before where the
/// peer took nothing for the whole bound. `None` where the session bounds nothing, with the link
/// asked nothing. A link found taking bytes, or owing none, is asked again a whole bound on, and the
/// time of one that then takes nothing counts from that question: it is ended no sooner than the
/// bound and at most as long again after it.
#[cfg(feature = "reader-never-waits")]
fn next_look_ms<R: SessionRuntime, T: TimeSource>(
    actions: &SessionLinkActions<R, T>,
    now_ms: u64,
) -> Option<u64> {
    let bound_ms = actions.params.limits.link_tx_no_progress_ms();
    // A link the lease's judge just ended is asked nothing.
    if bound_ms == 0 || !actions.link.lease_armed() {
        return None;
    }
    let bound_ms = u64::try_from(bound_ms).unwrap_or(u64::MAX);
    let nothing_ms = actions
        .link
        .tx
        .hold()
        .map_or(0, |link| u64::from(link.takes_nothing_ms(now_ms)));
    Some(now_ms.saturating_add(bound_ms.saturating_sub(nothing_ms)))
}

/// Read the link's lease and keep-alive deadlines and, given `judge`, judge each that has passed
/// by `now_ms`, each by the deadlines read here, so the stamps are read once: the first instant
/// either can fall due, `u64::MAX` when neither duty is armed, or 0 when one has passed, since a
/// judge moves what the deadlines are read from (a tick ended, the machine told) and one not
/// judged here is the next turn's to judge. A link whose session bounds how long its peer takes
/// nothing is judged by that as by its lease, and ended alike. The lease's is left
/// out while a handshake deadline stands. A session whose keep-alive worker has stopped (in
/// Closing) arms no deadline and sends nothing after its Close. The application layer's wake is
/// read with them and judged by none: what it adds is its instant.
fn check_link_deadlines<R: SessionRuntime, T: TimeSource>(
    engine: &mut SessionEngine<R, T>,
    actions: &SessionLinkActions<R, T>,
    now_ms: u64,
    handshake: bool,
    mut judge: Option<&mut dyn EventSink>,
) -> u64 {
    // A wake past due is raised by the next turn's start (`UnicastTransport::begin_input`), which
    // a due at or before now asks for.
    let mut due_ms = actions.app_wake_deadline_ms().unwrap_or(u64::MAX);
    let mut reached = false;
    if !handshake {
        if let Some(deadlines) = lease_deadlines(actions) {
            let wake_ms = deadlines.wake();
            if now_ms >= wake_ms {
                if let Some(sink) = &mut judge {
                    let outcome = judge_lease(actions, engine, now_ms, deadlines, &mut **sink);
                    sink.event(IterationEvent::Lease(outcome));
                }
                reached = true;
            } else {
                due_ms = due_ms.min(wake_ms);
            }
        }
        #[cfg(feature = "reader-never-waits")]
        if let Some(look_ms) = next_look_ms(actions, now_ms) {
            if now_ms >= look_ms {
                if let Some(sink) = &mut judge {
                    let outcome = end_as_expired(actions, engine, &mut **sink);
                    sink.event(IterationEvent::Lease(outcome));
                }
                reached = true;
            } else {
                due_ms = due_ms.min(look_ms);
            }
        }
    }
    // What the tick this turn ended came to, told once its KeepAlive was tried.
    #[cfg(feature = "transport-keepalive")]
    let mut ended = None;
    // A link told its end, or whose writer is gone, speaks no more and keeps no tick: one read here
    // would be due at every step until the link's input ends it.
    #[cfg(feature = "transport-keepalive")]
    let speaks = cfg!(not(feature = "session-unicast-accept"))
        || actions.link.tx.transport_available.is_open();
    #[cfg(feature = "transport-keepalive")]
    if let Some(deadlines) = speaks.then(|| keepalive_deadlines(actions)).flatten() {
        match deadlines.earliest() {
            Some(deadline_ms) if now_ms >= deadline_ms => {
                if let Some(sink) = &mut judge {
                    ended = Some(judge_keepalive(actions, now_ms, deadlines, &mut **sink));
                }
                reached = true;
            }
            Some(deadline_ms) => due_ms = due_ms.min(deadline_ms),
            None => {}
        }
    }
    // A link that paces its fragments writes what it keeps at its due, which the turn tells it,
    // and the next due it keeps is read after that write. A send of another thread moves what the
    // due is read from, so it is read under what the host's sends are made under. A reading
    // without a judge holds none of that, and leaves the due to the turn, at once.
    #[cfg(feature = "fragment-pacing")]
    if actions.link_keeps_paced() {
        if let Some(sink) = &mut judge {
            let mut kept_ms = None;
            sink.sends(
                true,
                crate::thin_call::Step::new(&mut || {
                    let due = actions.link_pace_due_ms();
                    if due.is_some_and(|pace_ms| now_ms >= pace_ms) {
                        actions.pace_link();
                    }
                    kept_ms = actions.link_pace_due_ms();
                }),
            );
            match kept_ms {
                Some(pace_ms) if now_ms >= pace_ms => reached = true,
                Some(pace_ms) => due_ms = due_ms.min(pace_ms),
                None => {}
            }
        } else {
            reached = true;
        }
    }
    // A block-first message that waits at the link is offered it at each turn, as an owed KeepAlive
    // is, and at once where another send's hold kept the turn out. Judged or not, the end of its
    // wait is due.
    #[cfg(wz_first_waits)]
    if actions.link.firsts_wait() {
        let offered = judge.as_mut().is_none_or(|sink| {
            sink.sends(
                false,
                crate::thin_call::Step::new(&mut || actions.send_waiting_firsts()),
            )
        });
        let until_ms = actions.link.firsts_until_ms();
        if !offered {
            due_ms = due_ms.min(now_ms);
        } else if now_ms >= until_ms {
            reached = true;
        } else {
            due_ms = due_ms.min(until_ms);
        }
    }
    // The KeepAlive the tick owes is sent here, and one owed since its link had no room is tried at
    // each turn, not woken for: a wake at
    // once would spin on a link whose room has not come back. So is one that another send's hold
    // kept out where that send makes it due as it lets go (`EventSink::sends`). Elsewhere it is due
    // at once: the take that refused it waited its turn in the lock's line first, so the
    // next one waits likewise, and a turn that only tried would miss every gap between two sends. A
    // reading without a judge leaves such a one to the turn at once, as it leaves a deadline
    // reached: read by the deadlines alone it is due a tick on. One the link has no room for it
    // leaves out as the turn does: read as due, it had every step made at once while the link stood
    // full.
    #[cfg(feature = "transport-keepalive")]
    if let Some(sink) = judge {
        match actions.send_owed_keep_alive(sink) {
            Some(Ok(())) => ended = Some(crate::lease::KeepAliveCheckOutcome::Emitted),
            Some(Err(crate::send_wire_error::SendWireError::HeldConduit)) => {
                due_ms = due_ms.min(now_ms);
            }
            _ => {}
        }
        if let Some(outcome) = ended {
            sink.event(IterationEvent::KeepAlive(outcome));
        }
    } else if actions.keep_alive_kept_out() {
        reached = true;
    }
    // A retraction owed since its link had no room is not sent here. This step is the read's,
    // which in a runtime of face locks holds the reader's seat and the face's read slot and not
    // the lock the declaration cache is kept under (`docs/design/one-lock.md` 4.3.1), so a
    // take of the cache here races every declaration made beside the read. The keep-alive's turn
    // sends it (`crate::drive::check_keepalive_deadline`), and so does the next declaration or
    // retraction.
    if reached {
        0
    } else {
        due_ms
    }
}
