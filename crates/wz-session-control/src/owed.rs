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
use wz_session_core::session_tables::told::{Owed, OwedAs, Telling, KEY_BESIDE};
use wz_session_core::session_tables::{
    DeclaredRow, FilterInterest, Plane, RowCallbacks, SessionTables, WireForm,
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
    /// The key expression's message handed beside it does not go in its frame: nothing was
    /// written, and the walk hands the two one at a time.
    Apart,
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

/// A change as the walk hands it: its texts borrowed from the tables.
type Told<'t> = Change<&'t str, NamedKey<'t>>;

/// The message of a key expression that goes in one frame with the change next to it. Its own
/// form and no [`Change`], so a walk holds one whole change, the one it hands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyMessage<'t> {
    /// The declaration of the key the change is made on, told ahead of it.
    Declared(ExprId, &'t str),
    /// The retraction of the key the change let go of, told behind it.
    Retracted(ExprId),
}

/// What [`write_owed`] hands each change it writes, with the tables it was read off and what it is
/// owed for, and what it answers of the face's link. Last comes the message of the key expression
/// that goes in one frame with the change where the link holds both ([`KEY_BESIDE`]).
pub type OwedSink<'s, F, P> =
    dyn FnMut(&SessionTables<F, P>, Owed, &Told<'_>, Option<&KeyMessage<'_>>) -> Wrote + 's;

impl<T, K> Change<T, K> {
    /// Whether it is a message made on a key expression, which that key's declaration goes with.
    fn goes_with_its_key(&self) -> bool {
        match self {
            Self::Entity { .. } => true,
            #[cfg(feature = "liveliness")]
            Self::Ask { .. } => true,
            #[cfg(not(feature = "group"))]
            Self::Interest(_) => true,
            #[cfg(feature = "group")]
            Self::Filter { links, .. } => links.is_some(),
            _ => false,
        }
    }
}

/// Write the face at `at`, whose link is `link`, what it is owed, in the order the tables owe it
/// and told as `telling` says, at most `budget` changes: each handed to `sink` with the tables it
/// was read off, and told to the face where the sink took it. A key expression's declaration and the
/// change next to it made on that key are handed as one where the build's links send them in one
/// frame, and so are an entity's retraction and that of the key it let go of. A thing owed that tells a link
/// nothing, or names a key the tables name no more, is told to the face with nothing written. The
/// walk ends where the sink had no room or refused, where the budget is spent, or where the face is
/// owed nothing, which the tables are told.
///
/// With `ahead`, the walk writes the declaration that row names ahead of whatever else the face is
/// owed, and nothing else: the retractions it is owed first, as an id is retracted before a
/// declaration takes it, then the key expression the row's key is named by as `telling` tells it,
/// then the row, each read where the walk reads it, so no later walk tells it again. What the face
/// was told, and a row its link is not told or that stands no more, is written nothing, and `Done`
/// leaves the face whatever else it was owed, the tables told nothing of that.
pub fn write_owed<F: RowCallbacks, P: Storage>(
    tables: &mut SessionTables<F, P>,
    at: usize,
    link: FaceLink,
    telling: Telling,
    budget: usize,
    ahead: Option<DeclaredRow>,
    sink: &mut OwedSink<'_, F, P>,
) -> WriteEnd {
    // The rows written ahead, in order: told again, an entity is named by the declaration of its
    // own key, which the one it was made on need not be.
    let mut key_first = match ahead {
        Some(row) if !tables.owes_row(at, link, row) => return WriteEnd::Done,
        Some(row) => tables.key_told_by(row, telling),
        None => None,
    };
    let mut row_then = ahead;
    // The row written ahead now, which the walk hands at its place.
    let mut next = None;
    let mut left = budget;
    let mut from = 0;
    loop {
        let read: &SessionTables<F, P> = tables;
        // The walk writes each change here, where it is made, and the sink reads it in place.
        let mut change: Option<Told<'_>> = None;
        let owed = match (
            ahead,
            read.next_owed(at, link, telling, &mut from, &mut change),
        ) {
            (None, None) => {
                tables.owes_nothing(at);
                return WriteEnd::Done;
            }
            (None, Some(owed)) => owed,
            // A retraction is handed only from the walk's start, before any row ahead.
            (Some(_), Some(owed @ Owed::Retraction(_))) => owed,
            (Some(_), Some(Owed::Declared(row))) if Some(row) == next => Owed::Declared(row),
            // Past the retractions, or past a row written ahead: the next row is read at its place.
            (Some(_), _) => {
                let Some(row) = key_first.take().or_else(|| row_then.take()) else {
                    return WriteEnd::Done;
                };
                next = Some(row);
                from = SessionTables::<F, P>::told_place(row).unwrap_or(usize::MAX);
                continue;
            }
        };
        if left == 0 {
            return WriteEnd::Spent;
        }
        // What is owed next to it and goes in its frame, and where the walk stands past both.
        let mut key = None;
        let mut past = from;
        let mut pair = None;
        if KEY_BESIDE && ahead.is_none() && telling == Telling::AsMade && left > 1 {
            match (&change, owed) {
                // The change made on the key takes the key's place, which the key takes back where
                // the two are not handed as one.
                (Some(Change::Keyexpr(id, text)), _) => {
                    let (id, text) = (*id, *text);
                    pair = read
                        .next_owed(at, link, telling, &mut past, &mut change)
                        .filter(|_| change.as_ref().is_some_and(Change::goes_with_its_key));
                    match pair {
                        Some(_) => key = Some(KeyMessage::Declared(id, text)),
                        None => change = Some(Change::Keyexpr(id, text)),
                    }
                }
                (
                    Some(Change::EntityGone { .. } | Change::InterestEnds { .. }),
                    Owed::Retraction(row),
                ) => {
                    if let Some((row, id)) = read.key_retraction_after(at, row) {
                        pair = Some(Owed::Retraction(row));
                        key = Some(KeyMessage::Retracted(id));
                    }
                }
                _ => {}
            }
        }
        // One call of the sink and one of the tables below, whether one change is handed or two: a
        // second call of either keeps its body out of this one, a frame and its copies on every
        // write.
        let wrote = loop {
            let Some(said) = change
                .as_ref()
                .filter(|said| !matches!(said, Change::Unnamed))
            else {
                break Wrote::Took;
            };
            // The key's declaration was read first, and its retraction last.
            let told = match pair {
                Some(next @ Owed::Declared(_)) => next,
                _ => owed,
            };
            let wrote = sink(read, told, said, key.as_ref());
            // Not in one frame: the first goes alone, and the walk comes to the other after it.
            if key.is_none() || wrote != Wrote::Apart {
                break wrote;
            }
            if let Some(KeyMessage::Declared(id, text)) = key.take() {
                change = Some(Change::Keyexpr(id, text));
            }
            pair = None;
        };
        match wrote {
            Wrote::Took => {
                if pair.is_some() {
                    from = past;
                }
                let mut told = owed;
                loop {
                    tables.settle_owed(at, told);
                    left = left.saturating_sub(1);
                    match pair.take() {
                        Some(next) => told = next,
                        None => break,
                    }
                }
            }
            Wrote::NoRoom => return WriteEnd::NoRoom,
            // A change handed alone is written or not.
            Wrote::Refused | Wrote::Apart => return WriteEnd::Refused,
        }
    }
}

#[cfg(test)]
mod tests;
