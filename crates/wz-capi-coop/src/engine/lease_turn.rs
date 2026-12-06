// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The keep-alives of a session whose config sends them beside the read
//! ([`super::CoopConfig::lease_beside_read`]): a turn a thread of the ABI's runs, apart from the
//! read and from the callbacks the read calls.
//!
//! Upstream zenoh writes a link's KeepAlive from the link's transmit task, a task of its own
//! (`io/zenoh-transport/src/unicast/universal/link.rs` @ `let message: TransportMessage =
//! KeepAlive.into();`), while its receive task hands each record to the callbacks itself: a callback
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

use core::cell::Cell;

use wz_capi_port::EngineCallbacks;
use wz_runtime_coop::ClockSource;
use wz_session_core::drive::{check_keepalive_deadline, keepalive_wake_deadline};
use wz_session_core::lease::KeepAliveCheckOutcome;

use super::replay::SendTo;
use super::{CoopEngine, CoopLinks, DynSink, LinkActions};

/// What a turn of the keep-alives did ([`CoopEngine::lease_turn`]).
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

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    CoopEngine<L, C, Abi>
{
    /// Judge the keep-alive of every face that is up, beside the read: a KeepAlive on each whose
    /// tick ended silent, as the read's step would send it, through the face's send place. What a
    /// thread of the ABI's calls for a session whose config sends its keep-alives beside the read,
    /// again after [`LeaseTurn::next_in_ms`]. Refused for a session whose config leaves them to the
    /// read, and once the session is closed.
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
                for (at, wire) in core.up_wires_at() {
                    let _ = legs.own(at, &wire, &mut entry);
                }
                #[cfg(feature = "query")]
                let gets = {
                    core.sweep_gets(now_us);
                    let clock_ms = now_us / 1000;
                    let due_in_ms = core
                        .session
                        .next_get_deadline_ms()
                        .map_or(u64::MAX, |due_ms| due_ms.saturating_sub(clock_ms));
                    core.engine
                        .ledger
                        .lease_turn_by(clock_ms.saturating_add(due_in_ms.min(tick_ms)));
                    GetsSwept {
                        ended: self.ended_gets(&core.session),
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
}
