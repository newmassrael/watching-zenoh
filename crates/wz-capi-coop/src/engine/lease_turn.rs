// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The keep-alives of a session whose config sends them beside the read
//! ([`super::CoopConfig::lease_beside_read`]): a turn a thread of the ABI's runs, apart from the
//! read and from the callbacks the read calls.
//!
//! Upstream zenoh writes a link's KeepAlive from the link's transmit task, a task of its own
//! (`io/zenoh-transport/src/unicast/universal/link.rs` @
//! `let message: TransportMessage = KeepAlive.into();`), while its receive task hands each record
//! to the callbacks itself: a callback
//! that blocks stops the receive and leaves the keep-alives going, so the peers keep the session.
//! zenoh-pico runs its read, its lease and its keep-alive on one executor, so a callback that
//! blocks stops all three; a session that leaves this setting off keeps that contract.
//!
//! The turn takes nothing the read holds: it judges each face's keep-alive through the face's send
//! place, under the session's lock, as a publish from another thread does, and a callback holds
//! neither of those while it runs. The judge is the read's own (`check_keepalive_deadline`), whose
//! tick ends once whichever of the two reaches it first, so a keep-alive is sent once for a silent
//! tick, and none for a tick the line spoke in. The peers' lease is judged by the read alone: what a
//! peer sent while a callback blocked waits in the link until the read reads it.
//!
//! The turn ends the gets whose deadline passed as well, as upstream's query is timed out by a task
//! of its own on a runtime apart from the receive's (`zenoh/src/api/session.rs` @
//! `.spawn_with_rt(zenoh_runtime::ZRuntime::Net, {`): a get asked while every read is inside a
//! callback that waits still ends at its deadline. It takes the session's lock alone, as the read's
//! service does, and no reader's seat or face; a get asked since the turn that falls due before the
//! next wakes it (`Ledger::watch_lease`).
//!
//! The thread that makes the turns is also the writer of the windows the session's senders pace
//! ([`Session::pace_batches`]): a link of this engine has no writer of its own, so a sender
//! that finds its link written within the quiet floor, or past it with nothing heard since and the
//! batching time limit not passed, leaves its message in the open batch, and the thread writes
//! that batch at the limit where no later sender has, as
//! upstream's transmit task writes the batches its producers stage
//! (`io/zenoh-transport/src/common/pipeline.rs` @ `if let Ok(mut g) = self.current.try_lock() {`).

use core::cell::Cell;

use alloc::sync::Arc;

use wz_capi_port::EngineCallbacks;
use wz_runtime_coop::ClockSource;
use wz_session_core::drive::{check_keepalive_deadline, keepalive_wake_deadline};
use wz_session_core::lease::KeepAliveCheckOutcome;

use super::replay::SendTo;
use super::{CoopLinks, DynSink, FaceWires, LinkActions, Session, Timing};

/// What a turn of the keep-alives did ([`Session::lease_turn`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LeaseTurn {
    /// How many faces the turn sent a KeepAlive on: those whose tick ended silent.
    pub sent: usize,
    /// How long until the next tick of any face that is up ends, in milliseconds: when the next turn
    /// is owed. With no face up, one tick of the session's own lease, so a link that comes up
    /// meanwhile is reached by the turn before its first tick ends.
    pub next_in_ms: u64,
}

/// What a turn found of the session's gets: whether it ended one, which it hands out once the
/// session's lock is let go of, and how long until the earliest deadline left.
struct GetsSwept {
    ended: bool,
    due_in_ms: u64,
}

/// Why a turn of the keep-alives was not made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeaseTurnRefused {
    /// The session's config leaves its keep-alives to the read
    /// ([`super::CoopConfig::lease_beside_read`] is `None`): a turn beside it would send what the
    /// session's contract does not.
    InRead,
    /// The session is closed.
    Closed,
}

/// The judge of each face's keep-alive at one reading of the session's clock, as the operation's
/// own message: the faces it sent on and the earliest tick it read.
struct OnLease {
    now_ms: Cell<u64>,
    sent: Cell<usize>,
    due_ms: Cell<u64>,
}

impl<C: ClockSource + 'static, D: ?Sized + DynSink> SendTo<C, D> for OnLease {
    fn send_to(&self, actions: &LinkActions<C, D>) -> bool {
        let now_ms = self.now_ms.get();
        if matches!(
            check_keepalive_deadline(actions, now_ms),
            KeepAliveCheckOutcome::Emitted
        ) {
            self.sent.set(self.sent.get().saturating_add(1));
        }
        // A deadline this turn did not end (a link whose transmission has closed) is the read's to
        // answer, and a turn owed at it would come round at once.
        if let Some(at) = keepalive_wake_deadline(actions).filter(|&at| at > now_ms) {
            self.due_ms.set(self.due_ms.get().min(at));
        }
        true
    }
}

/// What a turn of the windows the session's senders pace does at each face it reaches
/// ([`Session::pace_batches`]).
#[derive(Clone, Copy)]
enum PacedStep<'w> {
    /// Pace the face's window, the thread's wake given to it.
    Pace(&'w Arc<dyn Fn() + Send + Sync>),
    /// Write what a sender left in it.
    Flush,
    /// Close it, writing what it holds.
    End,
}

/// A turn of the paced windows, as the operation's own message: the step and the faces whose
/// window held something owed.
struct OnPaced<'w> {
    step: PacedStep<'w>,
    flushed: Cell<usize>,
}

impl<C: ClockSource + 'static, D: ?Sized + DynSink> SendTo<C, D> for OnPaced<'_> {
    fn send_to(&self, actions: &LinkActions<C, D>) -> bool {
        match self.step {
            PacedStep::Pace(wake) => actions.pace_link_window(Arc::clone(wake)),
            PacedStep::Flush => {
                if actions.flush_paced() {
                    self.flushed.set(self.flushed.get().saturating_add(1));
                }
            }
            PacedStep::End => actions.end_paced_window(),
        }
        true
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// Judge the keep-alive of every link that is established, beside the read, each link of a
    /// face its own: a KeepAlive on each whose tick ended silent, as the read's step would send it,
    /// through the link's send place. What a thread of the ABI's calls for a session whose config
    /// sends its keep-alives beside the read, again after [`LeaseTurn::next_in_ms`]. Refused for a
    /// session whose config leaves them to the read, and once the session is closed.
    pub fn lease_turn(&self) -> Result<LeaseTurn, LeaseTurnRefused> {
        let lease = OnLease {
            now_ms: Cell::new(0),
            sent: Cell::new(0),
            due_ms: Cell::new(u64::MAX),
        };
        let decided = self
            .planned_with(Some(&lease), |core, legs| {
                let config = &core.engine.config;
                if config.lease_beside_read.is_none() {
                    return Err(LeaseTurnRefused::InRead);
                }
                let tick_ms = config
                    .keep_alive
                    .interval_ms(config.lease_ms, config.lease_ms);
                let now_us = core.now_us();
                let now_ms = core.engine.session_time.ms_at(now_us);
                lease.now_ms.set(now_ms);
                let mut entry = None;
                for (at, wire) in core.established_wires_at() {
                    let _ = legs.own(at, &wire, &mut entry);
                }
                #[cfg(feature = "query")]
                let gets = {
                    core.time_out_gets(now_us);
                    let clock_ms = now_us / 1000;
                    // The first whole millisecond at or past the earliest deadline.
                    let due_in_ms = core.next_get_deadline().map_or(u64::MAX, |due_us| {
                        due_us.div_ceil(1000).saturating_sub(clock_ms)
                    });
                    core.engine
                        .ledger
                        .lease_turn_by(clock_ms.saturating_add(due_in_ms.min(tick_ms)));
                    GetsSwept {
                        ended: self.ended_gets(core),
                        due_in_ms,
                    }
                };
                #[cfg(not(feature = "query"))]
                let gets = GetsSwept {
                    ended: false,
                    due_in_ms: u64::MAX,
                };
                Ok((now_ms, tick_ms, gets))
            })
            .ok_or(LeaseTurnRefused::Closed)?;
        let (now_ms, tick_ms, gets) = decided?;
        self.end_gets(gets.ended);
        let next_in_ms = match lease.due_ms.get() {
            u64::MAX => tick_ms,
            due_ms => due_ms.saturating_sub(now_ms).min(tick_ms),
        }
        .min(gets.due_in_ms);
        Ok(LeaseTurn {
            sent: lease.sent.get(),
            next_in_ms,
        })
    }

    /// Have `lease` woken whenever a get is asked that falls due before the next turn of the
    /// keep-alives beside the read: what the thread that runs the turns waits on between them.
    pub fn watch_lease(&self, lease: core::task::Waker) {
        #[cfg(feature = "query")]
        if let Some(mut held) = self.live() {
            held.0.engine.ledger.watch_lease(lease);
        }
        #[cfg(not(feature = "query"))]
        let _ = lease;
    }

    /// Have the session's own senders write each link's window, `wake` called when one leaves a
    /// batch in it that no write carries yet: the window of every face that is up, and of each
    /// that comes up after (`direct`'s `DirectIo::bring_up`). A message then joins the open
    /// batch unless its link is past the quiet floor and heard something since its last write or
    /// is past the batching time limit, and is written by the next send that is, a batch that
    /// fills, or [`Self::batch_turn`], which the woken thread owes within the limit; a lone
    /// message and the turn of a conversation leave at once. Upstream's transmit pipeline batches
    /// so, its writer the task that also sends the keep-alives, as the thread that turns these is.
    ///
    /// Answers the batching time limit in microseconds, or `None` for a session whose queue does
    /// not batch (`TxQueueConf::batching`), whose windows are left as they are. Refused as
    /// [`Self::lease_turn`] is: a session whose keep-alives the read sends has no thread beside
    /// it to write what a sender leaves.
    pub fn pace_batches(
        &self,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<Option<u64>, LeaseTurnRefused> {
        let paced = OnPaced {
            step: PacedStep::Pace(&wake),
            flushed: Cell::new(0),
        };
        self.planned_with(Some(&paced), |core, legs| {
            let config = &core.engine.config;
            if config.lease_beside_read.is_none() {
                return Err(LeaseTurnRefused::InRead);
            }
            if !config.tx_queue.batching {
                return Ok(None);
            }
            let limit_us = config.tx_queue.batching_time_limit_us;
            core.engine.paced_wake = Some(Arc::clone(&wake));
            let mut entry = None;
            for (at, wire) in core.up_wires_at() {
                let _ = legs.own(at, &wire, &mut entry);
            }
            Ok(Some(limit_us))
        })
        .ok_or(LeaseTurnRefused::Closed)?
    }

    /// Write what the senders left in the windows they pace ([`Self::pace_batches`]), on each face
    /// that is up, through its send place: how many held something owed. What the thread their
    /// wake woke calls at the batching time limit. Refused once the session is closed.
    pub fn batch_turn(&self) -> Result<usize, LeaseTurnRefused> {
        self.paced_turn(PacedStep::Flush)
    }

    /// Close the windows the senders pace, writing what each holds: each message is written as it
    /// is sent from then on, by its sender. What the thread that paced them calls as it ends.
    /// Refused once the session is closed.
    pub fn end_paced_batches(&self) -> Result<(), LeaseTurnRefused> {
        self.paced_turn(PacedStep::End).map(|_| ())
    }

    /// A turn of `step` over the faces that are up, the wake no link that comes up is given any
    /// more where it ends the windows.
    fn paced_turn(&self, step: PacedStep<'_>) -> Result<usize, LeaseTurnRefused> {
        let paced = OnPaced {
            step,
            flushed: Cell::new(0),
        };
        self.planned_with(Some(&paced), |core, legs| {
            if matches!(step, PacedStep::End) {
                core.engine.paced_wake = None;
            }
            let mut entry = None;
            for (at, wire) in core.up_wires_at() {
                let _ = legs.own(at, &wire, &mut entry);
            }
        })
        .ok_or(LeaseTurnRefused::Closed)?;
        Ok(paced.flushed.get())
    }
}
