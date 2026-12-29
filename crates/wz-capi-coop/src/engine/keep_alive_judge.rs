// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The judge of each link's keep-alive at one reading of the session's clock, made apart from the
//! read: what a turn of the session's keep-alives beside its read (`lease_turn`) and a path's
//! lease task (`path_tasks`) send through each link's send place. The judge is the read's own
//! (`check_keepalive_deadline`), whose tick ends once whichever of the two reaches it first, so a
//! keep-alive is sent once for a silent tick, and none for a tick the line spoke in.

use core::cell::Cell;

use wz_runtime_coop::ClockSource;
use wz_session_core::drive::{check_keepalive_deadline, keepalive_wake_deadline};
use wz_session_core::lease::KeepAliveCheckOutcome;

use super::replay::SendTo;
#[cfg(all(
    feature = "time-base",
    any(wz_path_tasks, all(feature = "paced-window", feature = "std"))
))]
use super::{CoopLinks, EngineCallbacks, Session};
use super::{DynSink, LinkActions};

/// The judge of one turn, as the operation's own message: the instant it judges at, the links it
/// sent on and the earliest tick it read.
pub(super) struct OnLease {
    now_ms: Cell<u64>,
    sent: Cell<usize>,
    due_ms: Cell<u64>,
}

impl OnLease {
    /// A judge that has judged no link yet.
    pub(super) const fn new() -> Self {
        Self {
            now_ms: Cell::new(0),
            sent: Cell::new(0),
            due_ms: Cell::new(u64::MAX),
        }
    }

    /// Judge at `now_ms` on the session's clock: what the turn read under the session's lock
    /// before it chose the links.
    pub(super) fn judge_at(&self, now_ms: u64) {
        self.now_ms.set(now_ms);
    }

    /// How many links the turn sent a KeepAlive on: those whose tick ended silent.
    #[cfg(any(test, feature = "paced-window"))]
    pub(super) fn sent(&self) -> usize {
        self.sent.get()
    }

    /// The own sends of the session's groups are due next at `due_ms`, as the turn left them.
    #[cfg(all(
        wz_group_beside,
        any(feature = "paced-window", feature = "lease-beside-read")
    ))]
    pub(super) fn groups_due(&self, due_ms: u64) {
        self.due_ms.set(self.due_ms.get().min(due_ms));
    }

    /// The reading the turn judges at.
    #[cfg(all(
        wz_group_beside,
        any(feature = "paced-window", feature = "lease-beside-read")
    ))]
    pub(super) fn now_ms(&self) -> u64 {
        self.now_ms.get()
    }

    /// How long until the next tick of a link the turn reached ends, at most `tick_ms`: when the
    /// next turn is owed. With no link reached, `tick_ms`, so a link that comes up meanwhile is
    /// reached before its first tick of that length ends.
    pub(super) fn next_in_ms(&self, tick_ms: u64) -> u64 {
        match self.due_ms.get() {
            u64::MAX => tick_ms,
            due_ms => due_ms.saturating_sub(self.now_ms.get()).min(tick_ms),
        }
    }
}

#[cfg(all(
    feature = "time-base",
    any(wz_path_tasks, all(feature = "paced-window", feature = "std"))
))]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// The time base the session's clock reads, a hold of it, and a copy of that clock, for a
    /// session on one its program supplies: what a thread that makes these turns waits on between
    /// them, as no wait of the host's comes to an instant of it. `None` for a session on the
    /// host's clock, and once the session is closed.
    pub(super) fn program_time(&self) -> Option<(wz_node_time::time_base::TimeBaseHold, C)> {
        let held = self.live()?;
        let time_base = held.0.holds.time.as_ref()?.hold().clone();
        Some((time_base, held.0.engine.clock.clone()))
    }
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
