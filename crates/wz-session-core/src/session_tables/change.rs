// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A standing entity's facts changed in place: a subscriber's or a queryable's origin, and a
//! queryable's completeness (`entity-change`).
//!
//! zenoh-pico reads both at the declaration and keeps them; zenoh 1.10.2 changes neither of a live
//! entity. A peer takes a declaration of an id it holds as the same entity with new facts (zenoh's
//! peer replaces a queryable's info under its id: `zenoh/src/net/routing/hat/peer/queries.rs` @
//! `.and_modify(|(_, old_info)| *old_info = *info)`), and declares no entity that takes the
//! session's own traffic alone (`vendor/zenoh-pico/src/net/primitives.c` @
//! `if (_z_locality_allows_remote(allowed_origin)) {`). So a change keeps the entity's id, its row
//! and its callback, and what the peers are owed of it is what a declaration and an undeclaration
//! of those facts would have told them: the declaration again where it is told from here on and a
//! peer holds other facts of it or none, its retraction where it was told and is told no more.

use crate::bounded::Storage;
use crate::link_restriction::RowLinks;
use crate::locality::Locality;
use crate::row_callback::ListenerKind;
use crate::wire_id::EntityId;

use super::told::{told_entity, untold_entity};
use super::{retraction_names, DeclaredRow, Retracting, RowCallbacks, SessionTables};

/// A change of the facts of a standing entity ([`SessionTables::change_entity`]): each fact
/// `None` keeps the row's own. Made by its builders from [`Self::NONE`], since the facts it holds
/// are the build's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EntityChange {
    /// The origins of what a subscriber hears or of the queries a queryable answers.
    origin: Option<Locality>,
    /// Whether a queryable answers for its whole key; no other kind has it.
    complete: Option<bool>,
    /// Whether a subscriber is told to no peer, an aggregate's row told for it
    /// (`EntityAsk::untold`): what its caller decided of the aggregates for the origin it changes
    /// to. No other kind has it.
    #[cfg(feature = "declaration-aggregation")]
    untold: Option<bool>,
}

impl EntityChange {
    /// A change of no fact.
    pub const NONE: Self = Self {
        origin: None,
        complete: None,
        #[cfg(feature = "declaration-aggregation")]
        untold: None,
    };

    /// This change, of the origin to `origin` where it is `Some`.
    pub const fn with_origin(self, origin: Option<Locality>) -> Self {
        Self { origin, ..self }
    }

    /// This change, of a queryable's completeness to `complete` where it is `Some`.
    pub const fn with_complete(self, complete: Option<bool>) -> Self {
        Self { complete, ..self }
    }

    /// This change, of whether a subscriber is told to no peer to `untold` where it is `Some`.
    #[cfg(feature = "declaration-aggregation")]
    pub const fn with_untold(self, untold: Option<bool>) -> Self {
        Self { untold, ..self }
    }
}

/// What a peer told of an entity is owed for a change of it ([`EntityChanged::told`]).
#[derive(Debug)]
pub enum ToldChange<Key> {
    /// Nothing: no fact a peer is told of it moved.
    Same,
    /// Its declaration again, under its id: it is told from here on, and was not, or was told with
    /// another completeness.
    Again,
    /// Its retraction, named by these facts, read off its row before the change: it was told and is
    /// told no more, while its row stands.
    Withdrawn(Retracting<Key>),
}

/// A change of a standing entity, made ([`SessionTables::change_entity`]).
#[derive(Debug)]
pub struct EntityChanged<Key> {
    /// Its entity id, which the change keeps.
    pub id: EntityId,
    /// Its kind.
    pub kind: ListenerKind,
    /// The links it is told through.
    pub links: RowLinks,
    /// What a peer told of it is owed.
    pub told: ToldChange<Key>,
}

/// Why [`SessionTables::change_entity`] changed nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeRefused {
    /// No entity of the kind the row's table names stands at the row.
    Undeclared,
    /// The entity's kind has no such fact: a completeness of anything but a queryable, whether it
    /// is told of anything but a subscriber, and any fact of a token, a liveliness subscriber, a
    /// matching listener or an aggregate's own row.
    NotOfKind,
}

impl<F: RowCallbacks, P: Storage> SessionTables<F, P> {
    /// Change the facts `change` states of the subscriber or queryable `row` names, in place: its
    /// id, its key, its links and its callback stay. A sample or a query matched from here on, by
    /// the tables' holder or by a reader of the published rows, reads the new facts; the answers
    /// cached off the rows are of the epoch before (`subscriber_epoch`), which moves, and the
    /// verdicts of the write filters its key meets are owed. What a peer told of it is owed comes back ([`ToldChange`]), for the caller to tell as
    /// its form of telling says: a retraction it names is one of the session's keys, let go of
    /// where the tables are held. Refused, nothing changed, for a row where no subscriber or
    /// queryable stands and for a fact its kind does not have ([`ChangeRefused`]).
    pub fn change_entity(
        &mut self,
        row: DeclaredRow,
        change: EntityChange,
    ) -> Result<EntityChanged<P::Key>, ChangeRefused> {
        let found = self.entity_row(row).ok_or(ChangeRefused::Undeclared)?;
        let kind = found.callback.kind();
        if !matches!(kind, ListenerKind::Samples | ListenerKind::Queries)
            || (change.complete.is_some() && kind != ListenerKind::Queries)
        {
            return Err(ChangeRefused::NotOfKind);
        }
        #[cfg(feature = "declaration-aggregation")]
        if change.untold.is_some() && kind != ListenerKind::Samples {
            return Err(ChangeRefused::NotOfKind);
        }
        let (origin, complete) = (found.origin.get(), found.complete.get());
        let untold = untold_entity(found);
        let now_origin = change.origin.unwrap_or(origin);
        let now_complete = change.complete.unwrap_or(complete);
        #[cfg(feature = "declaration-aggregation")]
        let now_untold = change.untold.unwrap_or(untold);
        #[cfg(not(feature = "declaration-aggregation"))]
        let now_untold = untold;
        let was_told = told_entity(kind, origin, untold);
        let is_told = told_entity(kind, now_origin, now_untold);
        let told = if was_told && !is_told {
            // Read before the facts move: a group reads the origin it was told by.
            let (wire, names) = retraction_names::<P>(self.keyexprs(), &found.key);
            ToldChange::Withdrawn(Retracting {
                kind,
                origin,
                wire,
                names,
                key: found.key.key.clone(),
            })
        } else if is_told && (!was_told || now_complete != complete) {
            ToldChange::Again
        } else {
            ToldChange::Same
        };
        found.origin.set(now_origin);
        found.complete.set(now_complete);
        #[cfg(feature = "declaration-aggregation")]
        found.untold.set(now_untold);
        let (id, links) = (found.id, found.links);
        self.verdicts_owing()
            .meeting(kind, super::text(&found.key.key));
        if kind == ListenerKind::Samples {
            self.subscriber_epoch = self.subscriber_epoch.wrapping_add(1);
        }
        Ok(EntityChanged {
            id,
            kind,
            links,
            told,
        })
    }
}
