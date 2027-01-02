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
use wz_session_core::locality::Locality;
use wz_session_core::named_key::NamedKey;
use wz_session_core::session_tables::told::{
    KeyBeside, Owed, OwedAs, Telling, ToldFace, KEY_BESIDE,
};
use wz_session_core::session_tables::{
    DeclaredRow, FilterInterest, Plane, RowCallbacks, SessionTables, WireForm,
};
use wz_session_core::wire_id::{EntityId, ExprId};

use crate::change::Change;

/// What a face's sink did with a change it was handed ([`OwedWalk`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wrote {
    /// Its link took it: the face holds it now.
    Took,
    /// The face holds it now with nothing written: its link is told nothing of it, or by other
    /// means.
    Untold,
    /// Its link had no room for it: it stays owed, and the walk ends.
    NoRoom,
    /// Its link refused it: it stays owed, and the walk ends, the face's to answer.
    Refused,
    /// The face is told nothing of it until its peer declares what the key expression it declares
    /// names: it stays untold, and the walk goes on past it.
    Held,
    /// The key expression's message handed beside it does not go in its frame: nothing was
    /// written, and the walk hands the two one at a time.
    Apart,
}

/// Where a walk of a face's debts ended ([`OwedWalk`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteEnd {
    /// The face is owed nothing.
    Done,
    /// Its link had no room for the next change.
    NoRoom,
    /// Its link refused the next change, which is owed still: the caller's to answer.
    Refused,
    /// The walk wrote as many changes as it was given and the face may be owed more.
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
        wire: Option<(ExprId, &'t str)>,
        complete: bool,
    ) -> Self {
        #[cfg(not(any(
            feature = "group",
            feature = "interest-answer",
            feature = "key-wire-forms"
        )))]
        let _ = key;
        #[cfg(not(feature = "group"))]
        let _ = (wire, complete);
        Self::EntityGone {
            kind,
            id,
            names,
            // A row a group was told takes what a peer sends.
            #[cfg(feature = "group")]
            groups: key
                .zip(wire)
                .map(|(key, (mapping, suffix))| crate::change::GroupGone {
                    origin: Locality::Remote,
                    key,
                    wire: crate::change::Wire { mapping, suffix },
                    complete,
                }),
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
            groups: false,
        }
    }
}

/// A change as the walk hands it: its texts borrowed from the tables.
pub type Told<'t> = Change<&'t str, NamedKey<'t>>;

impl<T, K> Change<T, K> {
    /// Whether it is a message made on a key expression, which that key's declaration goes with in
    /// one frame where the build's links send the two in one ([`KEY_BESIDE`]).
    pub fn goes_with_its_key(&self) -> bool {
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

/// A walk of what the face at a place is owed, in the order the tables owe it: the next change is
/// asked of it (`Self::next`), the caller hands it to the face's link, and what the link did with it
/// is said back (`Self::wrote`), which tells the face what its link took. So the link is written with
/// nothing of the walk under it.
///
/// It gives at most its budget of changes written on the link, those the face holds with nothing
/// written beside them ([`Wrote::Untold`]), as those it waits for its peer to be told
/// ([`Wrote::Held`]). An entity's retraction and that of the key it let go of are given as one where
/// the build's links send them in one frame ([`KEY_BESIDE`]). A thing owed that tells a link nothing,
/// or names a key the tables name no more, is told to the face with nothing written. The walk ends where the link had no room or refused, where the budget is spent, or where
/// the face is owed nothing, which the tables are told.
///
/// The declaration of an entity standing in the place of one that went is given before that one's
/// retraction ([`SessionTables::replacement_owed`]).
///
/// Made with `ahead` ([`Self::ahead`]), it gives the declaration that row names ahead of whatever else
/// the face is owed, and nothing else: the retractions it is owed first, as an id is retracted before a
/// declaration takes it, then the key expression the row's key is named by as `telling` tells it,
/// then the row, each read where the walk reads it, so no later walk tells it again. What the face
/// was told, and a row its link is not told or that stands no more, is given to no link, and `Done`
/// leaves the face whatever else it was owed, the tables told nothing of that.
#[derive(Debug)]
pub struct OwedWalk {
    at: usize,
    face: ToldFace,
    telling: Telling,
    /// How many changes more it may write.
    left: usize,
    /// The place in the tables' order it reads on from.
    from: usize,
    /// What it gave last, and the place it read that from.
    owed: Option<Owed>,
    read_from: usize,
    /// The retraction given beside it.
    pair: Option<Owed>,
    /// Whether the link holds no two in one frame: the change given last is given again alone.
    alone: bool,
    /// Whether the change given last is a declaration given ahead of a retraction
    /// ([`SessionTables::replacement_owed`]).
    replacing: bool,
    /// Whether the face held such a declaration back, so the retractions go on without it.
    held_replacement: bool,
    ahead: Option<RowAhead>,
}

/// The rows a walk made with `ahead` gives, in order: told again, an entity is named by the
/// declaration of its own key, which the one it was made on need not be.
#[derive(Debug)]
struct RowAhead {
    key: Option<DeclaredRow>,
    row: Option<DeclaredRow>,
    /// The one given at its place next.
    next: Option<DeclaredRow>,
}

impl OwedWalk {
    /// The walk of all that `face`, the face at `at`, is owed, told as `telling` says: at
    /// most `budget` changes written.
    pub fn new(at: usize, face: ToldFace, telling: Telling, budget: usize) -> Self {
        Self {
            at,
            face,
            telling,
            left: budget,
            from: 0,
            owed: None,
            read_from: 0,
            pair: None,
            alone: false,
            replacing: false,
            held_replacement: false,
            ahead: None,
        }
    }

    /// The walk of the declaration `row` names and what goes before it, ahead of whatever else the
    /// face is owed. `None` where the face is not owed it.
    pub fn ahead<F: RowCallbacks, P: Storage>(
        tables: &SessionTables<F, P>,
        at: usize,
        face: ToldFace,
        telling: Telling,
        row: DeclaredRow,
    ) -> Option<Self> {
        if !tables.owes_row(at, face, row) {
            return None;
        }
        let mut walk = Self::new(at, face, telling, usize::MAX);
        walk.ahead = Some(RowAhead {
            key: tables.key_told_by(row, telling),
            row: Some(row),
            next: None,
        });
        Some(walk)
    }

    /// The next token the face is owed past the place `from`, which it moves past that token: the row
    /// of a walk ahead of whatever else the face is owed ([`Self::ahead`]). `None` where it is owed
    /// none.
    // Out of line, for the stack: what the token tells is read and let go of here, and made again by
    // the walk.
    #[inline(never)]
    pub fn next_token<F: RowCallbacks, P: Storage>(
        tables: &SessionTables<F, P>,
        at: usize,
        face: ToldFace,
        telling: Telling,
        from: &mut usize,
    ) -> Option<DeclaredRow> {
        let mut said: Option<Told<'_>> = None;
        tables.next_untold_token(at, face, telling, from, &mut said)
    }

    /// The next change the face is owed, written in `change`, and what it is owed for, the key
    /// expression's message that goes in its frame written in `key`. `change` is left `None` for a
    /// thing owed that tells a link nothing. `Err` where the walk ended, which [`Self::ends`] is to tell the tables.
    // Out of line, for the stack: its frame has returned before the link is written.
    #[inline(never)]
    pub fn next<'t, F: RowCallbacks, P: Storage>(
        &mut self,
        tables: &'t SessionTables<F, P>,
        key: &mut Option<KeyBeside<'t>>,
        change: &mut Option<Told<'t>>,
    ) -> Result<Owed, WriteEnd> {
        *key = None;
        let owed = loop {
            self.read_from = self.from;
            let owed = tables.next_owed(self.at, self.face, self.telling, &mut self.from, change);
            self.replacing = false;
            // A declaration standing in the gone row's place goes before its retraction.
            if let (Some(Owed::Retraction(row)), false) = (owed, self.held_replacement) {
                if let Some(first) =
                    tables.replacement_owed(row, self.at, self.face, self.telling, change)
                {
                    self.replacing = true;
                    break first;
                }
            }
            match (&mut self.ahead, owed) {
                (None, None) => return Err(WriteEnd::Done),
                (None, Some(owed)) => break owed,
                // A retraction is given only from the walk's start, before any row ahead.
                (Some(_), Some(owed @ Owed::Retraction(_))) => break owed,
                (Some(ahead), Some(Owed::Declared(row))) if Some(row) == ahead.next => {
                    break Owed::Declared(row)
                }
                // Past the retractions, or past a row given ahead: the next is read at its place.
                (Some(ahead), _) => {
                    let Some(row) = ahead.key.take().or_else(|| ahead.row.take()) else {
                        return Err(WriteEnd::Done);
                    };
                    ahead.next = Some(row);
                    self.from = SessionTables::<F, P>::told_place(row).unwrap_or(usize::MAX);
                    *change = None;
                }
            }
        };
        if self.left == 0 {
            return Err(WriteEnd::Spent);
        }
        self.owed = Some(owed);
        self.pair = None;
        let alone = core::mem::take(&mut self.alone);
        if KEY_BESIDE
            && !alone
            && self.ahead.is_none()
            && self.telling == Telling::AsMade
            && self.left > 1
        {
            if let (
                Some(Change::EntityGone { .. } | Change::InterestEnds { .. }),
                Owed::Retraction(row),
            ) = (&*change, owed)
            {
                if let Some((row, id)) = tables.key_retraction_after(self.at, row) {
                    *key = KeyBeside::retracted(id);
                    self.pair = key.map(|_| Owed::Retraction(row));
                }
            }
        }
        Ok(owed)
    }

    /// What the face's link did with the change given last: the face told it, and what was given
    /// beside it, where the link took it. Where the walk ends, the end; `None` where it goes on.
    pub fn wrote<F: RowCallbacks, P: Storage>(
        &mut self,
        tables: &mut SessionTables<F, P>,
        wrote: Wrote,
    ) -> Option<WriteEnd> {
        let mut told = self.owed.take();
        let mut pair = self.pair.take();
        match wrote {
            Wrote::Took | Wrote::Untold => {
                let spent = usize::from(wrote == Wrote::Took);
                while let Some(owed) = told {
                    tables.settle_owed(self.at, owed);
                    self.left = self.left.saturating_sub(spent);
                    told = pair.take();
                }
                None
            }
            Wrote::Held => {
                self.held_replacement |= self.replacing;
                None
            }
            // Not in one frame: the first is given again alone, and the walk comes to the other after it.
            Wrote::Apart if pair.is_some() => {
                self.alone = true;
                self.from = self.read_from;
                None
            }
            Wrote::NoRoom => Some(WriteEnd::NoRoom),
            // A change given alone is written or not.
            Wrote::Refused | Wrote::Apart => Some(WriteEnd::Refused),
        }
    }

    /// Tell the tables the walk ended with `end`, which it answered ([`Self::next`]): a face owed
    /// nothing more is marked so.
    pub fn ends<F: RowCallbacks, P: Storage>(
        &self,
        tables: &mut SessionTables<F, P>,
        end: WriteEnd,
    ) -> WriteEnd {
        if end == WriteEnd::Done && self.ahead.is_none() {
            tables.owes_nothing(self.at);
        }
        end
    }
}

#[cfg(test)]
mod tests;
