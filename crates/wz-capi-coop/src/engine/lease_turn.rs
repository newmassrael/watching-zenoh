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
//! Where the session's sends are paced (`tx-paced-batching`, `CoopEngine::pace_all`), the turn
//! also writes what each face held for the batching time limit, through the same send place, and
//! owes the next turn by the soonest hold it left.
//!
//! The turn looks at each face's link before it writes (`SendTo::owed_on`): zenoh-pico's
//! keep-alive task reads whether its transport transmitted with no lock and takes the transmit
//! lock only to write (`vendor/zenoh-pico/src/transport/unicast/lease.c` @
//! `if (!ztu->_common._transmitted) {`). The link's state lies behind the face's send place here,
//! so the look holds the place, marked as no send: a droppable put that finds it tries the place
//! again, or waits for the session in the one-lock form, and only the write of a KeepAlive or of
//! what was held is a send such a put is dropped behind under pico's profile.

use core::cell::Cell;

use wz_capi_port::EngineCallbacks;
use wz_runtime_coop::ClockSource;
use wz_session_core::drive::{check_keepalive_deadline, keepalive_owed, keepalive_wake_deadline};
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
    /// How long until the next turn is owed, in microseconds: [`Self::next_in_ms`], at least one
    /// millisecond, or sooner where a face's paced sends hold a frame this turn did not write yet
    /// (`tx-paced-batching`), which a turn writes at the batching time limit.
    pub next_in_us: u64,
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
/// own message: the faces it sent on and the earliest tick it read, and the soonest a face's paced
/// sends owe the next turn.
struct OnLease {
    now_ms: Cell<u64>,
    sent: Cell<usize>,
    due_ms: Cell<u64>,
    #[cfg(feature = "tx-paced-batching")]
    paced_in_us: Cell<u64>,
}

impl OnLease {
    /// Owe the next turn by the keep-alive deadline of the link of `actions` that is still to
    /// come at `now_ms`. A deadline this turn did not end (a link whose transmission has closed)
    /// is the read's to answer, and a turn owed at it would come round at once.
    fn owe_by<C: ClockSource + 'static, D: ?Sized + DynSink>(
        &self,
        actions: &LinkActions<C, D>,
        now_ms: u64,
    ) {
        if let Some(at) = keepalive_wake_deadline(actions).filter(|&at| at > now_ms) {
            self.due_ms.set(self.due_ms.get().min(at));
        }
    }
}

impl<C: ClockSource + 'static, D: ?Sized + DynSink> SendTo<C, D> for OnLease {
    /// The look at the link before any write: a KeepAlive is owed where the tick ran out silent,
    /// and a tick the line spoke in is ended here, which writes nothing; what the paced sends held
    /// is owed once the batching time limit passed, and owes the next turn by when it will.
    fn owed_on(&self, actions: &LinkActions<C, D>) -> bool {
        #[cfg(all(test, feature = "std"))]
        beside_look();
        let now_ms = self.now_ms.get();
        let keep_alive = keepalive_owed(actions, now_ms);
        if !keep_alive {
            let _ = check_keepalive_deadline(actions, now_ms);
            self.owe_by(actions, now_ms);
        }
        #[cfg(feature = "tx-paced-batching")]
        let paced = match actions.paced_due_in() {
            Some(0) => true,
            Some(in_us) => {
                self.paced_in_us.set(self.paced_in_us.get().min(in_us));
                false
            }
            None => false,
        };
        #[cfg(not(feature = "tx-paced-batching"))]
        let paced = false;
        keep_alive || paced
    }

    #[cfg(wz_plans)]
    fn looks_first(&self) -> bool {
        true
    }

    fn send_to(&self, actions: &LinkActions<C, D>) -> bool {
        let now_ms = self.now_ms.get();
        if matches!(
            check_keepalive_deadline(actions, now_ms),
            KeepAliveCheckOutcome::Emitted
        ) {
            self.sent.set(self.sent.get().saturating_add(1));
        }
        self.owe_by(actions, now_ms);
        // What the face's paced sends held for the batching time limit leaves on this thread, as
        // upstream's transmit task writes a batch held past it.
        #[cfg(feature = "tx-paced-batching")]
        if let Some(in_us) = actions.flush_paced() {
            self.paced_in_us.set(self.paced_in_us.get().min(in_us));
        }
        true
    }
}

#[cfg(all(test, feature = "std"))]
std::thread_local! {
    /// What a test runs inside a turn's look at a face's link (`SendTo::owed_on`), on the turn's
    /// thread, the face's place held: taken by the first look.
    static BESIDE_LOOK: core::cell::RefCell<Option<std::boxed::Box<dyn FnOnce()>>> =
        const { core::cell::RefCell::new(None) };
}

/// Run `beside` inside the next look at a face's link a turn of the keep-alives makes on this
/// thread, the face's place held: what a test of a put beside the look runs.
#[cfg(all(test, feature = "std"))]
pub(crate) fn beside_next_look(beside: impl FnOnce() + 'static) {
    BESIDE_LOOK.with(|next| *next.borrow_mut() = Some(std::boxed::Box::new(beside)));
}

#[cfg(all(test, feature = "std", wz_plans))]
std::thread_local! {
    /// What a test runs once a turn holds a face's send place and before it looks at the face's
    /// link, on the turn's thread: taken by the first such hold.
    static BESIDE_HOLD: core::cell::RefCell<Option<std::boxed::Box<dyn FnOnce()>>> =
        const { core::cell::RefCell::new(None) };
}

/// Run `beside` once the next turn of the keep-alives on this thread holds a face's send place,
/// before its look at the face's link: what a test of a put in that moment runs.
#[cfg(all(test, feature = "std", wz_plans))]
pub(crate) fn beside_next_hold(beside: impl FnOnce() + 'static) {
    BESIDE_HOLD.with(|next| *next.borrow_mut() = Some(std::boxed::Box::new(beside)));
}

/// Run what a test left to run once this thread's turn holds a face's send place
/// ([`BESIDE_HOLD`]).
#[cfg(all(test, feature = "std", wz_plans))]
pub(super) fn beside_hold() {
    if let Some(beside) = BESIDE_HOLD.with(|beside| beside.borrow_mut().take()) {
        beside();
    }
}

/// Run what a test left to run inside this thread's next look ([`BESIDE_LOOK`]).
#[cfg(all(test, feature = "std"))]
fn beside_look() {
    if let Some(beside) = BESIDE_LOOK.with(|beside| beside.borrow_mut().take()) {
        beside();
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
            #[cfg(feature = "tx-paced-batching")]
            paced_in_us: Cell::new(u64::MAX),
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
                let now_ms = core.engine.session_time.ms_at(core.now_us());
                lease.now_ms.set(now_ms);
                let mut entry = None;
                for (at, wire) in core.up_wires_at() {
                    let _ = legs.own(at, &wire, &mut entry);
                }
                Ok((now_ms, tick_ms))
            })
            .ok_or(LeaseTurnRefused::Closed)?;
        let (now_ms, tick_ms) = decided?;
        let next_in_ms = match lease.due_ms.get() {
            u64::MAX => tick_ms,
            due_ms => due_ms.saturating_sub(now_ms).min(tick_ms),
        };
        let next_in_us = next_in_ms.max(1).saturating_mul(1_000);
        #[cfg(feature = "tx-paced-batching")]
        let next_in_us = next_in_us.min(lease.paced_in_us.get().max(1));
        Ok(LeaseTurn {
            sent: lease.sent.get(),
            next_in_ms,
            next_in_us,
        })
    }
}
