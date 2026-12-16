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
    DeclaredRow, FilterInterest, RowCallbacks, SessionTables, WireForm,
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

    fn interest(interest: FilterInterest<'t>) -> Self {
        #[cfg(not(feature = "group"))]
        return Self::Interest(interest.into());
        #[cfg(feature = "group")]
        Self::Filter {
            links: Some(interest.into()),
            groups: None,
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

/// The key expression declaration the declaration `row` names its key by, a link's to be told
/// before it: `None` for a key named whole, and for a row that stands no more.
pub fn key_row_of<F: RowCallbacks, P: Storage>(
    tables: &SessionTables<F, P>,
    row: DeclaredRow,
) -> Option<DeclaredRow> {
    match tables.declared_as::<Change<&str, NamedKey<'_>>>(row)? {
        Change::Entity { key, .. } => tables.keyexpr_by_id(key.wire().id()).map(DeclaredRow::of),
        _ => None,
    }
}

/// Write the face at `at`, whose link is `link`, the declaration `row` names ahead of whatever
/// else it is owed ([`write_owed`]): the retractions it is owed first, as an id is retracted before a
/// declaration takes it, then the key expression the row's key is named by, then the row, each
/// handed to `sink` once and told to the face where the sink took it, so no later walk tells it
/// again. What the face was told, and a row its link is not told or that stands no more, is written
/// nothing. `Done` leaves the face whatever else it was owed, the tables told nothing of that.
pub fn write_ahead<F: RowCallbacks, P: Storage>(
    tables: &mut SessionTables<F, P>,
    at: usize,
    link: FaceLink,
    telling: Telling,
    row: DeclaredRow,
    sink: &mut OwedSink<'_, F, P>,
) -> WriteEnd {
    if !tables.owes_row(at, link, row) {
        return WriteEnd::Done;
    }
    let key = key_row_of(tables, row);
    let mut rows = [key, Some(row)].into_iter().flatten();
    let mut retracts = true;
    loop {
        let read: &SessionTables<F, P> = tables;
        let mut change = None;
        let retraction = if retracts {
            read.next_owed(at, link, telling, &mut 0, &mut change)
                .filter(|owed| matches!(owed, Owed::Retraction(_)))
        } else {
            None
        };
        let owed = match retraction {
            Some(owed) => owed,
            None => {
                retracts = false;
                let Some(next) = rows.next() else {
                    return WriteEnd::Done;
                };
                let place = SessionTables::<F, P>::told_place(next);
                let Some(mut from) = place.filter(|_| read.owes_row(at, link, next)) else {
                    continue;
                };
                let found = read.next_declared(&mut from, link, telling, |_, _| true, &mut change);
                if found != Some(next) {
                    continue;
                }
                Owed::Declared(next)
            }
        };
        let wrote = match &change {
            Some(Change::Unnamed) | None => Wrote::Took,
            Some(change) => sink(read, owed, change),
        };
        match wrote {
            Wrote::Took => tables.settle_owed(at, owed),
            Wrote::NoRoom => return WriteEnd::NoRoom,
            Wrote::Refused => return WriteEnd::Refused,
        }
    }
}

#[cfg(test)]
mod tests;
