// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The gate a publisher keeps on each unicast link it sends on (`publisher-link-gate`), so that a
//! peer that comes up hears the publisher's history before its live samples: the publisher names a
//! queryable of its own session, whose callback answers a peer's query for that history.
//!
//! Each incarnation of a link (a link that comes back is a new one) starts with the gate closed.
//! The gate opens at the first of two events and stays open until the incarnation ends:
//!
//! - the publisher's queryable has answered a query that came over the link: its callback
//!   returned;
//! - the link's first declarations are over both ways and the session's wait has passed since
//!   ([`GateDue`]), and no callback of the queryable for a query of that link is running.
//!
//! While it is closed a put of the publisher is not sent on the link, and is sent on every other;
//! nothing waits. A queryable undeclared before its publisher opens no gate by an answer from then
//! on, only by the wait. A group has no gate. These are pure values: the clock is an argument, so
//! every verdict is a function of the events and the times it is given.

use core::num::NonZeroU32;

/// When the gates of one incarnation of a link may open by time: unset until the link's first
/// declarations are over both ways, then that time and the session's wait. One for the link,
/// read by the gate of every publisher that sends on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GateDue {
    at_us: Option<u64>,
}

impl GateDue {
    /// A link whose first declarations are not over: no gate opens by time.
    pub const UNSET: Self = Self { at_us: None };

    /// The link's first declarations are over both ways at `now_us`, so its gates may open
    /// `wait_ms` later. The first time stated stands: the declarations are over once.
    pub fn settle(&mut self, now_us: u64, wait_ms: NonZeroU32) {
        if self.at_us.is_none() {
            let wait_us = u64::from(wait_ms.get()).saturating_mul(1_000);
            self.at_us = Some(now_us.saturating_add(wait_us));
        }
    }

    /// Whether the wait has passed at `now_us`.
    pub const fn reached(self, now_us: u64) -> bool {
        match self.at_us {
            Some(at) => now_us >= at,
            None => false,
        }
    }
}

/// One publisher's gate on one incarnation of a link.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LinkGate {
    /// Set by the first event that opens the gate, and kept until the incarnation ends, so every
    /// put after it reads the same verdict.
    opened: bool,
    /// The callbacks of the publisher's queryable running now for queries of the link: two
    /// queries of one link may overlap.
    running: u16,
    /// The publisher's queryable is undeclared: an answer opens no gate from then on.
    orphaned: bool,
}

impl LinkGate {
    /// The gate of a link that just came up.
    pub const CLOSED: Self = Self {
        opened: false,
        running: 0,
        orphaned: false,
    };

    /// The gate of the next incarnation of the link: closed, with what it knows of its
    /// queryable kept.
    pub const fn renewed(self) -> Self {
        Self {
            orphaned: self.orphaned,
            ..Self::CLOSED
        }
    }

    /// A callback of the publisher's queryable began at `now_us` for a query that came over the
    /// link, whose wait is `due`. A gate that reads open as it begins is opened for good first:
    /// a callback that begins after the gate opened closes nothing.
    pub fn query_began(&mut self, due: GateDue, now_us: u64) {
        if self.is_open(due, now_us) {
            self.opened = true;
        }
        self.running = self.running.saturating_add(1);
    }

    /// That callback returned: the gate opens, unless the queryable was undeclared first.
    pub fn query_returned(&mut self) {
        self.running = self.running.saturating_sub(1);
        if !self.orphaned {
            self.opened = true;
        }
    }

    /// The publisher's queryable was undeclared: from here the gate opens by the wait alone. A
    /// callback of it still running answers for no history any more, so none is waited for.
    pub fn queryable_gone(&mut self) {
        self.orphaned = true;
        self.running = 0;
    }

    /// Whether the publisher's queryable was undeclared while it gated the link.
    pub const fn orphaned(self) -> bool {
        self.orphaned
    }

    /// Whether a put may go on the link at `now_us`, the link's wait being `due`: once opened,
    /// and while no callback of the queryable runs for the link once the wait has passed. A
    /// value of the events alone, read by every send of one put alike; the one event that could
    /// close an open gate, a callback that begins, opens it for good first
    /// ([`Self::query_began`]).
    pub const fn is_open(self, due: GateDue, now_us: u64) -> bool {
        self.opened || (self.running == 0 && due.reached(now_us))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WAIT: NonZeroU32 = match NonZeroU32::new(50) {
        Some(wait) => wait,
        None => panic!("a wait"),
    };

    /// A due settled at 1 ms with a 50 ms wait.
    fn settled() -> GateDue {
        let mut due = GateDue::UNSET;
        due.settle(1_000, WAIT);
        due
    }

    /// A gate is closed until the link's declarations are over and the wait has passed: closed
    /// with no due at any time, closed a microsecond before the wait, open at it, and open from
    /// then on. Turned red by `GateDue::reached` read with `>`, or a due unset taken as passed.
    #[test]
    fn a_gate_opens_once_the_wait_past_the_first_declarations_has_passed() {
        let gate = LinkGate::CLOSED;
        assert!(
            !gate.is_open(GateDue::UNSET, u64::MAX),
            "no due, never by time"
        );
        let due = settled();
        assert!(!gate.is_open(due, 50_999));
        assert!(gate.is_open(due, 51_000));
        assert!(gate.is_open(due, 51_001));
    }

    /// The first settling stands: a second, later one moves no due. Turned red by
    /// `GateDue::settle` that settles again.
    #[test]
    fn the_first_declarations_are_over_once() {
        let mut due = settled();
        due.settle(40_000, WAIT);
        assert!(due.reached(51_000));
    }

    /// An answer opens the gate before the wait: the callback's return, not its start, and the
    /// gate stays open after. Turned red by `LinkGate::query_returned` that opens nothing, or
    /// `query_began` that opens.
    #[test]
    fn the_queryables_answer_opens_the_gate_before_the_wait() {
        let mut gate = LinkGate::CLOSED;
        gate.query_began(GateDue::UNSET, 0);
        assert!(
            !gate.is_open(GateDue::UNSET, 0),
            "not while the callback runs"
        );
        gate.query_returned();
        assert!(gate.is_open(GateDue::UNSET, 0));
    }

    /// The wait passing while a callback of the link runs opens nothing, two overlapping
    /// callbacks counted apart; once none runs the passed wait opens it, and it stays open (the
    /// latch) whatever begins after. The gate's queryable is gone, so no return opens it on its
    /// own. Turned red by a count kept as one bit, or by `query_began` that does not open for good
    /// a gate that reads open as it begins.
    #[test]
    fn the_wait_opens_no_gate_while_a_callback_of_the_link_runs() {
        let due = settled();
        let mut gate = LinkGate::CLOSED;
        gate.queryable_gone();
        gate.query_began(due, 10_000);
        gate.query_began(due, 20_000);
        assert!(!gate.is_open(due, 60_000), "two run");
        gate.query_returned();
        assert!(!gate.is_open(due, 60_000), "one of the two still runs");
        gate.query_returned();
        assert!(gate.is_open(due, 60_000));
        gate.query_began(due, 60_000);
        assert!(gate.is_open(due, 60_000), "open until the incarnation ends");
        assert!(
            gate.is_open(due, 0),
            "opened for good, not read off the time"
        );
    }

    /// A queryable undeclared while a callback of it runs for the link leaves that callback
    /// waited for no more: the passed wait opens the gate at once, and the wait still holds
    /// before it passes. Turned red by `LinkGate::queryable_gone` that keeps the count.
    #[test]
    fn a_queryable_gone_while_its_callback_runs_holds_the_wait_back_no_more() {
        let due = settled();
        let mut gate = LinkGate::CLOSED;
        gate.query_began(due, 10_000);
        assert!(!gate.is_open(due, 60_000), "CONTROL: a callback runs");
        gate.queryable_gone();
        assert!(gate.is_open(due, 60_000));
        assert!(!gate.is_open(due, 50_999), "the wait still holds");
    }

    /// A queryable undeclared first opens no gate by its answers from then on, only by the wait,
    /// and the next incarnation of the link knows it too. Turned red by `query_returned` that
    /// opens an orphaned gate, or `LinkGate::renewed` that forgets the queryable is gone.
    #[test]
    fn a_gate_whose_queryable_is_gone_opens_by_the_wait_alone() {
        let due = settled();
        let mut gate = LinkGate::CLOSED;
        gate.queryable_gone();
        assert!(gate.orphaned());
        gate.query_began(due, 1_000);
        gate.query_returned();
        assert!(!gate.is_open(due, 50_999), "no answer opens it");
        assert!(gate.is_open(due, 51_000));
        let mut next = gate.renewed();
        assert!(next.orphaned(), "the next link knows the queryable is gone");
        next.query_began(GateDue::UNSET, 0);
        next.query_returned();
        assert!(
            !next.is_open(GateDue::UNSET, u64::MAX),
            "the next link closes, and stays so"
        );
    }

    /// A new incarnation of the link closes the gate that was open. Turned red by
    /// `LinkGate::renewed` that keeps `opened`.
    #[test]
    fn a_link_that_comes_back_starts_closed() {
        let mut gate = LinkGate::CLOSED;
        gate.query_began(GateDue::UNSET, 0);
        gate.query_returned();
        assert!(gate.is_open(GateDue::UNSET, 0));
        let next = gate.renewed();
        assert!(!next.is_open(GateDue::UNSET, 0));
    }
}
