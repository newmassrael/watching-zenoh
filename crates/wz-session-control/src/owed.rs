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
use wz_session_core::link_restriction::FaceLink;
use wz_session_core::named_key::NamedKey;
use wz_session_core::session_tables::told::{Owed, OwedChange};
use wz_session_core::session_tables::{RowCallbacks, SessionTables};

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
    Refused(Owed),
    /// The walk told as many changes as it was given and the face may be owed more.
    Spent,
}

/// The change `owed` is, as a link is told it: a key the tables name no more is `Unnamed`, which
/// a link refuses.
pub fn change_of(owed: OwedChange<'_>) -> Change<&str, NamedKey<'_>> {
    match owed {
        OwedChange::Keyexpr { id, key } => Change::Keyexpr(id, key),
        OwedChange::Entity {
            kind,
            id,
            key,
            complete,
            origin,
        } => {
            #[cfg(not(feature = "group"))]
            let _ = origin;
            match key {
                Some(key) => Change::Entity {
                    kind,
                    id,
                    key,
                    complete,
                    #[cfg(feature = "group")]
                    origin,
                },
                None => Change::Unnamed,
            }
        }
        #[cfg(feature = "liveliness")]
        OwedChange::Ask {
            id,
            key,
            form,
            history,
        } => Change::Ask {
            id,
            key,
            form: form.into(),
            history,
        },
        // A build that tells no liveliness subscriber has none to ask.
        #[cfg(not(feature = "liveliness"))]
        OwedChange::Ask { .. } => Change::Unnamed,
        #[cfg(not(feature = "group"))]
        OwedChange::Interest(interest) => Change::Interest(interest.into()),
        #[cfg(feature = "group")]
        OwedChange::Interest(interest) => Change::Filter {
            links: Some(interest.into()),
            groups: None,
        },
        OwedChange::KeyexprGone(id) => Change::KeyexprGone(id),
        OwedChange::EntityGone {
            kind,
            id,
            names,
            key,
        } => {
            #[cfg(not(feature = "interest-answer"))]
            let _ = key;
            Change::EntityGone {
                kind,
                id,
                names,
                #[cfg(feature = "group")]
                groups: None,
                #[cfg(feature = "interest-answer")]
                key,
            }
        }
        OwedChange::InterestEnds(id) => Change::InterestEnds {
            id: u64::from(id),
            #[cfg(feature = "group")]
            links: true,
            #[cfg(feature = "group")]
            groups: None,
        },
    }
}

/// What [`write_owed`] hands each change it writes, with the tables it was read off and what is
/// owed, and what it answers of the face's link.
pub type OwedSink<'s, F, P> =
    dyn FnMut(&SessionTables<F, P>, Owed, &Change<&str, NamedKey<'_>>) -> Wrote + 's;

/// Write the face at `at`, whose link is `link`, what it is owed, in the order the tables owe it,
/// at most `budget` changes: each handed to `sink` with the tables it was read off and what is
/// owed, and told to the face where the sink took it. A thing owed that tells a link nothing,
/// or names a key the tables name no more, is told to the face with nothing written. The walk ends where the sink had no room or refused, where the budget is
/// spent, or where the face is owed nothing, which the tables are told.
pub fn write_owed<F: RowCallbacks, P: Storage>(
    tables: &mut SessionTables<F, P>,
    at: usize,
    link: FaceLink,
    budget: usize,
    sink: &mut OwedSink<'_, F, P>,
) -> WriteEnd {
    let mut left = budget;
    loop {
        let Some(owed) = tables.next_owed(at, link) else {
            tables.owes_nothing(at);
            return WriteEnd::Done;
        };
        if left == 0 {
            return WriteEnd::Spent;
        }
        let read: &SessionTables<F, P> = tables;
        let wrote = match read.owed_change(owed).map(change_of) {
            Some(Change::Unnamed) | None => Wrote::Took,
            Some(change) => sink(read, owed, &change),
        };
        match wrote {
            Wrote::Took => {
                tables.settle_owed(at, owed);
                left = left.saturating_sub(1);
            }
            Wrote::NoRoom => return WriteEnd::NoRoom,
            Wrote::Refused => return WriteEnd::Refused(owed),
        }
    }
}

#[cfg(test)]
mod tests;
