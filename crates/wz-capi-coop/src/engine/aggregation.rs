// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The session's declarations under the aggregates of its `aggregation/subscribers` and
//! `aggregation/publishers`, as upstream's session declares them
//! (`zenoh/src/api/session.rs` @ `.aggregated_subscribers`, `.aggregated_publishers`): a subscriber
//! that hears other nodes and that an aggregate includes stands on the aggregate's one subscriber
//! declaration, and a publisher an aggregate includes on the aggregate's one Interest. The first
//! entity under an aggregate makes its declaration and the last one's going retracts it
//! (`s.origin != Locality::SessionLocal && s.remote_id == sub_state.remote_id`).
//!
//! The declaration is a row of the session's tables of its own (`ListenerKind::Aggregate` in the
//! one table of entities, a write filter of `FilterOwner::Aggregate`), so a replay tells it at its
//! own place and a face whose replay is under way is told it once, whichever entities under it
//! come and go: held on the first holder's row, it would be told at that row's place, which its
//! going moves for every face whose cursor lies past it. Its entities keep their rows, told to no
//! peer of their own. What this holds is which aggregate stands on which row, and the rows on it.

use alloc::string::String;
use alloc::vec::Vec;

use wz_open_plan::declaration_aggregation::DeclarationAggregation;
use wz_session_core::locality::Locality;
use wz_session_core::session_tables::DeclaredRow;

/// Which of a session's aggregate lists an aggregate is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Side {
    /// `aggregation/subscribers`: the aggregate stands for the subscribers it includes.
    Subscribers,
    /// `aggregation/publishers`: the aggregate is the Interest the publishers it includes ask.
    Publishers,
}

/// An aggregate whose declaration stands: its row and the rows of the entities standing on it,
/// one at least.
#[derive(Debug)]
struct Held {
    side: Side,
    key: String,
    row: DeclaredRow,
    holders: Vec<DeclaredRow>,
}

/// What a session's declarations stand on: the aggregates its plan states and those whose
/// declaration stands.
#[derive(Debug, Default)]
pub(super) struct Aggregation {
    plan: DeclarationAggregation,
    held: Vec<Held>,
    /// The rows of the subscriber aggregates whose last holder went since the node's router was
    /// last told ([`Self::take_retired`]): a router hosts an aggregate's row, not its holders.
    #[cfg(feature = "router")]
    retired: Vec<DeclaredRow>,
}

/// What an entity's going leaves of the aggregate it stood on ([`Aggregation::leave`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Left {
    /// The entity stood on no aggregate: its own retraction is told.
    Alone,
    /// Another entity still stands on the aggregate, whose declaration stays: nothing is told.
    Shared,
    /// It was the last: the aggregate's row, whose retraction is told as it goes.
    Last(DeclaredRow),
}

impl Aggregation {
    /// Declare the session's entities under `plan` from now on. Refused, `false`, while an
    /// aggregate's declaration stands, which the entities declared under the plan before hold.
    pub(super) fn set(&mut self, plan: DeclarationAggregation) -> bool {
        if !self.held.is_empty() {
            return false;
        }
        self.plan = plan;
        true
    }

    /// The aggregate a subscriber on `key` hearing what `origin` admits stands on: none for one
    /// that hears the session alone, which no peer is told of, as upstream declares none
    /// (`let declared_sub = origin != Locality::SessionLocal;`).
    pub(super) fn subscriber_aggregate(&self, origin: Locality, key: &str) -> Option<&str> {
        origin
            .allows_remote()
            .then(|| self.plan.subscriber_aggregate(key))
            .flatten()
    }

    /// The aggregate a publisher on `key` asks its Interest as.
    pub(super) fn publisher_aggregate(&self, key: &str) -> Option<&str> {
        self.plan.publisher_aggregate(key)
    }

    /// Stand `holder` on the declaration of `aggregate` of `side` where it stands: `false`
    /// where none does, which the caller makes and hands [`Self::hold`].
    pub(super) fn join(&mut self, side: Side, aggregate: &str, holder: DeclaredRow) -> bool {
        match self
            .held
            .iter_mut()
            .find(|held| held.side == side && held.key == aggregate)
        {
            Some(held) => {
                held.holders.push(holder);
                true
            }
            None => false,
        }
    }

    /// Hold `row` as the declaration of `aggregate` of `side`, just made, `holder` the first
    /// entity standing on it.
    pub(super) fn hold(
        &mut self,
        side: Side,
        aggregate: &str,
        row: DeclaredRow,
        holder: DeclaredRow,
    ) {
        self.held.push(Held {
            side,
            key: String::from(aggregate),
            row,
            holders: alloc::vec![holder],
        });
    }

    /// The entity of `row` went: what that leaves of the aggregate it stood on.
    pub(super) fn leave(&mut self, row: DeclaredRow) -> Left {
        let Some(at) = self
            .held
            .iter()
            .position(|held| held.holders.contains(&row))
        else {
            return Left::Alone;
        };
        let Some(held) = self.held.get_mut(at) else {
            return Left::Alone;
        };
        held.holders.retain(|holder| *holder != row);
        if !held.holders.is_empty() {
            return Left::Shared;
        }
        let gone = self.held.swap_remove(at);
        #[cfg(feature = "router")]
        if gone.side == Side::Subscribers {
            self.retired.push(gone.row);
        }
        Left::Last(gone.row)
    }

    /// The entities standing on the declaration of `aggregate`'s row, none for a row that is no
    /// aggregate's.
    #[cfg(feature = "router")]
    pub(super) fn holders(&self, aggregate: DeclaredRow) -> &[DeclaredRow] {
        self.held
            .iter()
            .find(|held| held.row == aggregate)
            .map_or(&[], |held| held.holders.as_slice())
    }

    /// The rows of the subscriber aggregates retired since the last call, which the router that
    /// hosts them lets go of.
    #[cfg(feature = "router")]
    pub(super) fn take_retired(&mut self) -> Vec<DeclaredRow> {
        core::mem::take(&mut self.retired)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wz_session_core::session_tables::DeclaredTable;

    fn row(table: DeclaredTable, bits: u32) -> DeclaredRow {
        DeclaredRow {
            table,
            row: core::num::NonZeroU32::new(bits).expect("a row's bits are not zero"),
        }
    }

    fn plan() -> DeclarationAggregation {
        DeclarationAggregation::new(
            alloc::vec![String::from("demo/**")],
            alloc::vec![String::from("sensor/**")],
        )
        .expect("the aggregates are key expressions")
    }

    /// A subscriber hearing other nodes stands on the first subscriber aggregate including its
    /// key, and a publisher on the first publisher aggregate; one hearing the session alone, a key
    /// no aggregate includes, and the other list's aggregate stand on none. The CONTROL is the
    /// same asks of a session whose plan states no aggregate. Turned red by
    /// `subscriber_aggregate` asking no origin, or reading the publishers' list.
    #[test]
    fn an_entity_stands_on_the_aggregate_of_its_own_list_that_includes_its_key() {
        let none = Aggregation::default();
        assert_eq!(
            none.subscriber_aggregate(Locality::Any, "demo/a"),
            None,
            "CONTROL"
        );
        assert_eq!(none.publisher_aggregate("sensor/1"), None, "CONTROL");
        let mut aggregation = Aggregation::default();
        assert!(aggregation.set(plan()));
        assert_eq!(
            aggregation.subscriber_aggregate(Locality::Any, "demo/a"),
            Some("demo/**")
        );
        assert_eq!(
            aggregation.subscriber_aggregate(Locality::Remote, "demo/a/b"),
            Some("demo/**")
        );
        assert_eq!(
            aggregation.subscriber_aggregate(Locality::SessionLocal, "demo/a"),
            None
        );
        assert_eq!(
            aggregation.subscriber_aggregate(Locality::Any, "other/a"),
            None
        );
        assert_eq!(
            aggregation.subscriber_aggregate(Locality::Any, "sensor/1"),
            None
        );
        assert_eq!(
            aggregation.publisher_aggregate("sensor/1"),
            Some("sensor/**")
        );
        assert_eq!(aggregation.publisher_aggregate("demo/a"), None);
    }

    /// The first entity under an aggregate finds no declaration to join, a later one joins it, the
    /// going of every holder but the last leaves it standing, and the last one's hands back its
    /// row; an entity that stood on none is alone. Each side keeps its own aggregates on the same
    /// key. The CONTROL is the entity standing on no aggregate. Turned red by `leave` handing the
    /// row back while a holder stands, or `join` reading the other side's declaration.
    #[test]
    fn the_last_entity_under_an_aggregate_takes_its_declaration_with_it() {
        let mut aggregation = Aggregation::default();
        assert!(aggregation.set(plan()));
        let alone = row(DeclaredTable::Subscribers, 9);
        assert_eq!(aggregation.leave(alone), Left::Alone, "CONTROL");
        let (first, second) = (
            row(DeclaredTable::Subscribers, 1),
            row(DeclaredTable::Subscribers, 2),
        );
        let declaration = row(DeclaredTable::Aggregates, 3);
        assert!(!aggregation.join(Side::Subscribers, "demo/**", first));
        aggregation.hold(Side::Subscribers, "demo/**", declaration, first);
        assert!(
            !aggregation.join(Side::Publishers, "demo/**", second),
            "another side's"
        );
        assert!(aggregation.join(Side::Subscribers, "demo/**", second));
        assert_eq!(aggregation.leave(first), Left::Shared);
        assert_eq!(aggregation.leave(second), Left::Last(declaration));
        assert_eq!(aggregation.leave(second), Left::Alone, "gone with the last");
        assert!(
            !aggregation.join(Side::Subscribers, "demo/**", first),
            "made again"
        );
    }

    /// A plan is taken while no aggregate's declaration stands and refused while one does, the
    /// one held kept. The CONTROL is the plan set on a session holding none. Turned red by `set`
    /// replacing the plan under a standing declaration.
    #[test]
    fn a_plan_is_refused_while_an_aggregate_stands() {
        let mut aggregation = Aggregation::default();
        assert!(aggregation.set(plan()), "CONTROL");
        let holder = row(DeclaredTable::Subscribers, 1);
        aggregation.hold(
            Side::Subscribers,
            "demo/**",
            row(DeclaredTable::Aggregates, 2),
            holder,
        );
        assert!(!aggregation.set(DeclarationAggregation::none()));
        assert_eq!(
            aggregation.subscriber_aggregate(Locality::Any, "demo/a"),
            Some("demo/**")
        );
        assert!(matches!(aggregation.leave(holder), Left::Last(_)));
        assert!(aggregation.set(DeclarationAggregation::none()));
        assert_eq!(
            aggregation.subscriber_aggregate(Locality::Any, "demo/a"),
            None
        );
    }

    /// A node's router reads the holders of a subscriber aggregate by the aggregate's row, and is
    /// handed the row once to let go of when its last holder goes; a publisher aggregate, which
    /// the router hosts nothing for, is never handed. The CONTROL is a holder whose going leaves
    /// the aggregate standing, which retires nothing. Turned red by `leave` retiring a shared
    /// aggregate or a publisher's, or `take_retired` handing a row twice.
    #[cfg(feature = "router")]
    #[test]
    fn a_routers_aggregate_is_read_by_its_row_and_retired_once_with_its_last_holder() {
        let mut aggregation = Aggregation::default();
        assert!(aggregation.set(plan()));
        let (first, second) = (
            row(DeclaredTable::Subscribers, 1),
            row(DeclaredTable::Subscribers, 2),
        );
        let declaration = row(DeclaredTable::Aggregates, 3);
        aggregation.hold(Side::Subscribers, "demo/**", declaration, first);
        assert!(aggregation.join(Side::Subscribers, "demo/**", second));
        assert_eq!(aggregation.holders(declaration), [first, second]);
        assert!(
            aggregation.holders(first).is_empty(),
            "a holder's row is no aggregate's"
        );
        assert_eq!(aggregation.leave(first), Left::Shared);
        assert!(aggregation.take_retired().is_empty(), "CONTROL");
        assert_eq!(aggregation.holders(declaration), [second]);
        assert_eq!(aggregation.leave(second), Left::Last(declaration));
        assert_eq!(aggregation.take_retired(), [declaration]);
        assert!(aggregation.take_retired().is_empty(), "handed once");

        let publisher = row(DeclaredTable::Interests, 4);
        let filter = row(DeclaredTable::Interests, 5);
        aggregation.hold(Side::Publishers, "sensor/**", filter, publisher);
        assert_eq!(aggregation.leave(publisher), Left::Last(filter));
        assert!(
            aggregation.take_retired().is_empty(),
            "a publisher aggregate's"
        );
    }
}
