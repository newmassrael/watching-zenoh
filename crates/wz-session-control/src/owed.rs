// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The one writer of what a face is owed of the session's declarations: the difference between
//! what the tables hold and what the face's peer was told (`SessionTables::next_owed`), each thing
//! owed made into one [`Change`] and handed to the face's sink, the face told it only where the sink
//! took it (`docs/design/kept-room-and-owed-retractions.md`).
//!
//! It reads what is, not a log of what happened: a declaration and its retraction made while a
//! face had no room cost that face nothing, and a face whose link comes up again is written
//! everything that stands from a told set emptied (`SessionTables::forget_told`).

use wz_session_core::bounded::Storage;
use wz_session_core::declare_form::DeclaredKind;
use wz_session_core::link_restriction::FaceLink;
use wz_session_core::locality::Locality;
use wz_session_core::named_key::NamedKey;
use wz_session_core::session_tables::told::{Owed, OwedAs, Telling};
use wz_session_core::session_tables::{
    FilterInterest, Plane, RowCallbacks, SessionTables, WireForm,
};
use wz_session_core::wire_id::{EntityId, ExprId};

use crate::change::Change;

/// What a face's sink did with a change it was handed ([`write_owed`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wrote {
    /// Its link took it, or the face is told it by other means: the face holds it now.
    Took,
    /// Its link had no room for it: it stays owed, and the walk ends.
    NoRoom,
    /// Its link refused it: it stays owed, and the walk ends, the face's to answer.
    Refused,
}

/// Where a walk of a face's debts ended ([`write_owed`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteEnd {
    /// The face is owed nothing.
    Done,
    /// Its link had no room for the next change.
    NoRoom,
    /// Its link refused the next change, which is owed still: the caller's to answer.
    Refused,
    /// The walk told as many changes as it was given and the face may be owed more.
    Spent,
}

/// A change as a link is told it, made of what the tables say a face is owed: a key the tables
/// name no more is `Unnamed`, which a link refuses.
impl<'t> OwedAs<'t> for Change<&'t str, NamedKey<'t>> {
    fn keyexpr(id: ExprId, key: &'t str) -> Self {
        Self::Keyexpr(id, key)
    }

    fn entity(
        kind: DeclaredKind,
        id: EntityId,
        key: Option<NamedKey<'t>>,
        complete: bool,
        origin: Locality,
    ) -> Self {
        #[cfg(not(feature = "group"))]
        let _ = origin;
        match key {
            Some(key) => Self::Entity {
                kind,
                id,
                key,
                complete,
                #[cfg(feature = "group")]
                origin,
            },
            None => Self::Unnamed,
        }
    }

    #[cfg(feature = "liveliness")]
    fn ask(id: EntityId, key: &'t str, form: WireForm<'t>, history: bool) -> Self {
        Self::Ask {
            id,
            key,
            form: form.into(),
            history,
        }
    }

    // A build that tells no liveliness subscriber has none to ask.
    #[cfg(not(feature = "liveliness"))]
    fn ask(_: EntityId, _: &'t str, _: WireForm<'t>, _: bool) -> Self {
        Self::Unnamed
    }

    fn filter(
        plane: Plane,
        links: Option<FilterInterest<'t>>,
        groups: Option<FilterInterest<'t>>,
    ) -> Option<Self> {
        #[cfg(not(feature = "group"))]
        {
            let _ = (plane, groups);
            links.map(|interest| Self::Interest(interest.into()))
        }
        // The groups are asked by the filter's spent id, on its key, named as its Interest names it.
        #[cfg(feature = "group")]
        {
            let groups = groups.map(|ask| crate::change::FilterAsk {
                id: u64::from(ask.id),
                plane,
                keyexpr: ask.key,
                names: (ask.mapping_id, ask.suffix),
            });
            (links.is_some() || groups.is_some()).then(|| Self::Filter {
                links: links.map(Into::into),
                groups,
            })
        }
    }

    fn keyexpr_gone(id: ExprId) -> Self {
        Self::KeyexprGone(id)
    }

    fn entity_gone(
        kind: DeclaredKind,
        id: EntityId,
        names: Option<(ExprId, &'t str)>,
        key: Option<&'t str>,
    ) -> Self {
        #[cfg(not(any(feature = "interest-answer", feature = "key-wire-forms")))]
        let _ = key;
        Self::EntityGone {
            kind,
            id,
            names,
            #[cfg(feature = "group")]
            groups: None,
            #[cfg(feature = "interest-answer")]
            key,
            #[cfg(feature = "key-wire-forms")]
            whole: key,
        }
    }

    fn interest_ends(id: EntityId) -> Self {
        Self::InterestEnds {
            id: u64::from(id),
            #[cfg(feature = "group")]
            links: true,
            #[cfg(feature = "group")]
            groups: None,
        }
    }
}

/// What [`write_owed`] hands each change it writes, with the tables it was read off and what it is
/// owed for, and what it answers of the face's link.
pub type OwedSink<'s, F, P> =
    dyn FnMut(&SessionTables<F, P>, Owed, &Change<&str, NamedKey<'_>>) -> Wrote + 's;

/// Write the face at `at`, whose link is `link`, what it is owed, in the order the tables owe it
/// and told as `telling` says, at most `budget` changes: each handed to `sink` with the tables it was read off, and told to
/// the face where the sink took it. A thing owed that tells a link nothing,
/// or names a key the tables name no more, is told to the face with nothing written. The walk ends where the sink had no room or refused, where the budget is
/// spent, or where the face is owed nothing, which the tables are told.
pub fn write_owed<F: RowCallbacks, P: Storage>(
    tables: &mut SessionTables<F, P>,
    at: usize,
    link: FaceLink,
    telling: Telling,
    budget: usize,
    sink: &mut OwedSink<'_, F, P>,
) -> WriteEnd {
    let mut left = budget;
    let mut from = 0;
    loop {
        let read: &SessionTables<F, P> = tables;
        // The walk writes each change here, where it is made, and the sink reads it in place.
        let mut change = None;
        let Some(owed) = read.next_owed(at, link, telling, &mut from, &mut change) else {
            tables.owes_nothing(at);
            return WriteEnd::Done;
        };
        if left == 0 {
            return WriteEnd::Spent;
        }
        let wrote = match &change {
            Some(Change::Unnamed) | None => Wrote::Took,
            Some(change) => sink(read, owed, change),
        };
        match wrote {
            Wrote::Took => {
                tables.settle_owed(at, owed);
                left = left.saturating_sub(1);
            }
            Wrote::NoRoom => return WriteEnd::NoRoom,
            Wrote::Refused => return WriteEnd::Refused,
        }
    }
}

#[cfg(test)]
mod tests;
