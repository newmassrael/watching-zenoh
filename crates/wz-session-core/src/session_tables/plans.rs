// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The delivery plan of each key a peer declared, where the build keeps plans (`rx-key-plans`):
//! which rows of the one table of entities a message on the key reaches, compiled by the control
//! plane and read, never worked out, where the message arrives, as a forwarding element's RIB compiles its FIB (RFC
//! 3746, the ForCES framework): no message pays for a match while nothing moves
//! (`docs/design/one-message-paths.md`, Receive).
//!
//! A plan holds the rows whose patterns meet its key, which is all a key decides: what a row decides
//! alone (whom it hears from, through which faces, what it is handed) is read off each row a plan
//! names, and the key gate is asked of each message, so one plan answers every message on its key
//! from any face. It lies in the row of the peer's alias of the key ([`KeyPlan`]), which it comes
//! and goes with: a key two peers declare has a plan in each alias's row, each compiled on its
//! own. A declaration and an undeclaration write no plan: each moves the tables' count of moves,
//! and a plan compiled under another count is compiled again as it is next read, so a move costs
//! one compile for each key read after it. A key no alias names, a token and a query walk the rows,
//! each row's pattern matched against the key, and compile no plan; so does every message of a
//! build that keeps no plan. The count comes to its end once in `u32::MAX` moves: the holder of the
//! faces then forgets the plan of every alias of every face and the count starts again
//! (`SessionTables::turn_plans`).

use core::cell::Cell;

use crate::match_set::PlaceSet;

/// The places of the one table of entities a plan reaches: a bit for every place the table has at
/// the build's bound, so a plan of a table held to that bound names every row its key reaches,
/// whatever place the row took.
pub type PlannedRows = PlaceSet<{ super::SUBSCRIBER_ROWS.div_ceil(64) }>;

/// The delivery plan of a key a peer declared, in the row of its alias: the rows whose patterns
/// meet the key and the count of moves of the rows they were compiled under, `0` before the first
/// compile, which is current only while no row was ever written, when the plan names none, as one
/// compiled would. Written through a shared reference, by the one thread that holds the session's
/// tables, as the delivery that finds the key in the alias table reads it.
#[derive(Debug)]
pub struct KeyPlan {
    rows: Cell<PlannedRows>,
    at: Cell<u32>,
}

impl Default for KeyPlan {
    fn default() -> Self {
        Self {
            rows: Cell::new(PlannedRows::EMPTY),
            at: Cell::new(0),
        }
    }
}

impl KeyPlan {
    /// What the plan names under the count of moves `epoch`: the rows it holds where they were
    /// compiled under that count ([`current`]), else the rows `compile` compiles now, which it
    /// holds from here on.
    pub(super) fn read(&self, epoch: u32, compile: impl FnOnce() -> PlannedRows) -> PlanRead {
        if !current(self.at.get(), epoch) {
            self.rows.set(compile());
            self.at.set(epoch);
        }
        PlanRead::new(self.rows.get(), epoch)
    }

    /// Forget what the plan names: it is compiled again at its next read. Its count is set to `0`,
    /// which the tables' count is never again once a row was written, and which their turn
    /// (`SessionTables::turn_plans`) does not hand out.
    pub fn forget(&self) {
        self.at.set(0);
    }
}

/// What a delivery read off a key's plan: the rows it named and the count of moves it was read
/// under, carried with the message across the pins of its walk while the tables are let go between
/// them, and compiled again at a pin where the rows moved since.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlanRead {
    pub(super) rows: PlannedRows,
    pub(super) at: u32,
}

/// A [`PlanRead`] as a delivery carries it: the read itself where the build keeps plans
/// (`rx-key-plans`), and a value that cannot be, of no size, where it keeps none, so an
/// `Option<Planned>` a delivery carries takes no byte and every arm that reads a plan is left out
/// of the build ([`super::Presence::Record`]).
pub type Planned = <crate::bounded::KeyPlans as super::Presence>::Record<PlanRead>;

impl PlanRead {
    /// `rows`, read under the count of moves `at`.
    pub(super) const fn new(rows: PlannedRows, at: u32) -> Self {
        Self { rows, at }
    }
}

/// Whether rows compiled under the count of moves `at` are current under the count `epoch`: the
/// same count, short of the last one. At `u32::MAX` no plan is current, each message's rows
/// compiled for it, until the holder of the faces forgets every plan and the count starts again at
/// 1 (`SessionTables::turn_plans`).
pub(super) const fn current(at: u32, epoch: u32) -> bool {
    at == epoch && epoch != u32::MAX
}

// How many plans were compiled on this thread: a test reads the difference.
#[cfg(test)]
std::thread_local! {
    pub(crate) static COMPILES: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
    // How many times a walk of the one table of entities asked it for its next row on this thread.
    pub(crate) static WALKED: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::mem::size_of;

    /// A plan is its rows and the count they were compiled under, and nothing beside: what every
    /// alias's row of a policy that keeps plans carries. Turned red by a field added to a plan.
    #[test]
    fn a_plan_is_its_rows_and_its_count() {
        assert_eq!(
            size_of::<KeyPlan>(),
            (size_of::<PlannedRows>() + size_of::<u32>())
                .div_ceil(core::mem::align_of::<KeyPlan>())
                * core::mem::align_of::<KeyPlan>()
        );
        assert_eq!(
            size_of::<PlannedRows>(),
            super::super::SUBSCRIBER_ROWS.div_ceil(64) * 8,
            "a plan's rows are a word of bits for each 64 places of the table of entities"
        );
    }

    /// A plan is compiled where its count is not the tables', and read as it stands where it is;
    /// at the last count none is current, so each read compiles. A plan never compiled is current
    /// under the count of no move, naming no row. Turned red by a read that compiles a current
    /// plan, keeps a stale one, or takes a plan as current at the last count.
    #[test]
    fn a_plan_is_compiled_where_its_count_is_not_the_tables() {
        let mut one = PlannedRows::EMPTY;
        assert!(one.insert(1));
        let plan = KeyPlan::default();
        let compiles = Cell::new(0);
        let compile = || {
            compiles.set(compiles.get() + 1);
            one
        };
        assert_eq!(plan.read(0, compile), PlanRead::new(PlannedRows::EMPTY, 0));
        assert_eq!(compiles.get(), 0, "no row was ever written");
        assert_eq!(plan.read(3, compile), PlanRead::new(one, 3));
        assert_eq!(plan.read(3, compile), PlanRead::new(one, 3));
        assert_eq!(compiles.get(), 1, "compiled once under its count");
        assert!(current(3, 3) && !current(2, 3));
        assert_eq!(plan.read(u32::MAX, compile).rows, one);
        assert_eq!(plan.read(u32::MAX, compile).rows, one);
        assert_eq!(compiles.get(), 3, "the last count compiles each read");
        assert!(!current(u32::MAX, u32::MAX));
        // Forgotten, it is compiled at its next read under any count a turn hands out.
        assert_eq!(plan.read(1, compile).rows, one);
        let before = compiles.get();
        assert_eq!(plan.read(1, compile).rows, one);
        assert_eq!(compiles.get(), before, "current under its count");
        plan.forget();
        assert_eq!(plan.read(1, compile).rows, one);
        assert_eq!(
            compiles.get(),
            before + 1,
            "a plan forgotten is compiled again"
        );
    }
}
