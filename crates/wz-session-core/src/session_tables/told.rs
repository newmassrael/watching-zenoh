// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the peer of each face holds of the session's declarations, kept beside the rows: the
//! state a writer reads to tell a face the difference between what stands and what it was told
//! (`docs/design/kept-room-and-owed-retractions.md`).
//!
//! Each row of the key expressions, of the one table of entities and of the write filters has a
//! set of the faces its peer holds it on (`told`), one bit per place of the engine's face table,
//! kept in the row's slot past the row and tagged with the generation of the row it is of, so a row that takes a slot again starts told to no face. A face is owed a declaration where
//! its row stands, its links admit the face, and the face's bit is clear; it is owed a retraction
//! where the face's bit is set and the row stands no more. A row told to a face keeps its slot
//! (`Entry::keep`): it goes from every lookup as it goes, its callback let go of, but no row
//! takes its slot and its generation stays, so its told set names the faces its retraction is owed
//! to, and what that retraction says is kept beside the set, until every one of them took it and
//! the slot is let go of. So the retractions owed are as many as the tables' rows at most, and a
//! table whose slots wait on them refuses the next row as a full table does. The tables keep one
//! set of the faces that may be owed anything (`owes`), which a writer clears once it found a face
//! owed nothing, and one span of the places that may hold a row owed (`owed`): widened to a
//! row's place as it is declared or told again, to every place as a face is forgotten, and let go
//! of as the declarations change while no face may be owed anything. A writer's walk of the rows
//! starts each step in that span and ends at its end.
//!
//! A build that keeps none of this (`Untold`) has a state of no bytes, and every read of it finds
//! every face told nothing and owed nothing.

#[cfg(all(feature = "link-sets", target_pointer_width = "64"))]
use core::cell::Cell;
use core::marker::PhantomData;
use core::ops::Range;

use crate::bounded::ZeroEmpty;
use crate::caps;
#[cfg(any(
    feature = "declare-subscriber",
    feature = "declare-queryable",
    feature = "declare-token"
))]
use crate::declare_form::DeclaredKind;
use crate::get_legs::{clear_bit, first_bit_from, owed_bit, set_bit};
use crate::locality::Locality;
#[cfg(any(
    feature = "declare-subscriber",
    feature = "declare-queryable",
    feature = "declare-token"
))]
use crate::named_key::NamedKey;
use crate::wire_id::{EntityId, ExprId};

use core::num::NonZeroU32;

use crate::bounded::Storage;
use crate::link_restriction::{FaceLink, RowLinks};
use crate::registry_error::RegisterError;
use crate::row_callback::{ListenerKind, RowCallback};
use crate::slot_map::{Entry, Handle, RawHandle, SlotHead};

use super::{
    DeclaredRow, DeclaredTable, FilterInterest, Keyexprs, Plane, Presence, Retracting,
    RowCallbacks, SessionTableRows, SessionTables, Subscriber, SubscriberRow, Subscribers,
    WireForm, WriteFilters, WriteFiltersKept, FILTER_ROWS, SUBSCRIBER_ROWS,
};

/// The faces a row's peers hold it on: a bit for each place of the engine's face table, `WORDS`
/// words of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FaceBits<const WORDS: usize>([u64; WORDS]);

impl<const WORDS: usize> Default for FaceBits<WORDS> {
    fn default() -> Self {
        Self::NONE
    }
}

impl<const WORDS: usize> FaceBits<WORDS> {
    /// No face.
    pub const NONE: Self = Self([0; WORDS]);

    /// Every place the words name.
    pub const EVERY: Self = Self([u64::MAX; WORDS]);

    /// Whether place `at` is in the set.
    pub fn has(&self, at: usize) -> bool {
        owed_bit(at).is_some_and(|(word, bit)| self.0.get(word).is_some_and(|held| held & bit != 0))
    }

    /// Add place `at`: whether the words name it.
    pub fn set(&mut self, at: usize) -> bool {
        set_bit(&mut self.0, at) || self.has(at)
    }

    /// Take place `at` out: whether it was in the set.
    pub fn clear(&mut self, at: usize) -> bool {
        clear_bit(&mut self.0, at)
    }

    /// Whether the set names no place.
    pub fn is_empty(&self) -> bool {
        self.0.iter().all(|word| *word == 0)
    }

    /// Add every place of `other`.
    pub fn join(&mut self, other: &Self) {
        for (word, more) in self.0.iter_mut().zip(other.0) {
            *word |= more;
        }
    }

    /// The places of the set, the lowest first.
    pub fn places(self) -> impl Iterator<Item = usize> {
        let mut from = 0usize;
        core::iter::from_fn(move || {
            let at = first_bit_from(&self.0, from)?;
            from = at.checked_add(1)?;
            Some(at)
        })
    }

    /// The lowest place of the set at or after `from`.
    pub fn first_from(&self, from: usize) -> Option<usize> {
        first_bit_from(&self.0, from)
    }
}

/// The rows one operation declares, in the order its peers are told them, at most `ROWS`: told
/// straight to each face once the operation has decided, and marked owed to those whose link did
/// not take them ([`SessionTables::owe_declared`]).
#[derive(Debug)]
pub struct MadeRows<const ROWS: usize> {
    rows: [Option<DeclaredRow>; ROWS],
    /// The declaration the operation fails whole where a link refuses it.
    pub whole: Option<DeclaredRow>,
}

impl<const ROWS: usize> MadeRows<ROWS> {
    /// No row.
    pub const NONE: Self = Self {
        rows: [None; ROWS],
        whole: None,
    };

    /// Whether it holds no row.
    pub fn is_empty(&self) -> bool {
        self.row(0).is_none()
    }

    /// The `at`th row.
    pub fn row(&self, at: usize) -> Option<DeclaredRow> {
        self.rows.get(at).copied().flatten()
    }

    /// Keep `row` after the rest: whether there is room for it.
    pub fn push(&mut self, row: DeclaredRow) -> bool {
        let Some(free) = self.rows.iter_mut().find(|kept| kept.is_none()) else {
            return false;
        };
        *free = Some(row);
        true
    }

    /// Let go of the rows, each told or marked owed: what fails whole stays.
    pub fn take_rows(&mut self) {
        self.rows = [None; ROWS];
    }
}

/// The tables whose rows keep a told set beside them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToldTable {
    /// The key expression declarations.
    Keyexprs,
    /// The one table of entities.
    Entities,
    /// The write filters, told as the Interest each holds.
    Filters,
}

impl ToldTable {
    /// The table whose rows `table` names: `None` for a table no row of which is told.
    pub fn of(table: DeclaredTable) -> Option<Self> {
        match table {
            DeclaredTable::Keyexprs => Some(Self::Keyexprs),
            DeclaredTable::Interests => Some(Self::Filters),
            DeclaredTable::MatchingListeners => None,
            _ => Some(Self::Entities),
        }
    }
}

/// A retraction owed to the faces that were told its declaration, whose row went: what the entity
/// or the Interest it ends was, as its row's going read it.
#[derive(Debug)]
pub struct Debt<K> {
    /// The table of the row that went: an entity's kind, or the write filters' for an Interest.
    pub table: DeclaredTable,
    /// The id its retraction names: the entity's, or the Interest's.
    pub id: EntityId,
    /// What an entity's retraction names beside its id, read off its row as it went; `None` for an
    /// Interest's end and for an entity whose row handed none.
    pub facts: Option<Retracting<K>>,
}

/// What a retraction owed says, read off the told set of the row that went
/// ([`SessionTables::owed_retraction`]).
#[derive(Debug)]
pub struct Gone<'t, K> {
    /// The table of the row that went: an entity's kind, the key expressions', or the write
    /// filters' for an Interest.
    pub table: DeclaredTable,
    /// The id its retraction names.
    pub id: EntityId,
    /// What an entity's retraction names beside its id, as the engine named it; `None` for a key
    /// expression's, an Interest's end, and an entity it named nothing of.
    pub facts: Option<&'t Retracting<K>>,
}

/// What the tables keep of what each face's peer was told ([`FaceBits`]), and of the retractions
/// owed ([`Debt`]): of no bytes where the build keeps none ([`Untold`]), or a told set in the slot of
/// each row, past the row, with the retraction of a row that went beside it, and here what is read
/// over every row ([`ToldRows`]). Each body that reads or writes a row's told set is handed the
/// tables' slots ([`ToldSlots`], [`ToldSlotsMut`]).
///
/// # Safety
/// A state of all zero bytes tells no face anything, owes nothing and holds no debt.
pub unsafe trait ToldState<K>: ZeroEmpty + Default {
    /// The set of faces a row is told to.
    type Faces: Copy + Default + core::fmt::Debug;

    /// What the row of a token of the session's own keeps of where it stands ([`StandsNote`]).
    type Note: StandsNote<Self::Faces> + RowCallback + core::fmt::Debug + Default;

    /// What the slot of an entity keeps past its row: its told set, and its retraction once it went.
    type Entity: SlotHead;

    /// What the slot of a key expression keeps past its row: its told set. The id its retraction names,
    /// which is all it says, is the one the slot's head keeps past the row's going ([`KeyexprHead`]).
    type Keyexpr: SlotHead;

    /// What the slot of a write filter keeps past its row: its told set, and the id its retraction
    /// names, which is all it says.
    type Filter: SlotHead;

    /// Whether the build keeps anything: `false` leaves every read and write of it out.
    const KEPT: bool;

    /// The faces the row at `place` of `table`, of `generation`, is told to: none for a row of
    /// another generation, whose slot it took.
    fn told(
        &self,
        rows: &impl ToldSlots<Self::Entity, Self::Keyexpr, Self::Filter>,
        table: ToldTable,
        place: usize,
        generation: u16,
    ) -> Self::Faces;

    /// [`Self::told`] of an entity's row whose slot's part `slot` is at hand.
    fn told_in(slot: &Self::Entity, generation: u16) -> Self::Faces;

    /// Whether the face at `at` is in `faces`.
    fn has(faces: &Self::Faces, at: usize) -> bool;

    /// Whether `faces` names no face.
    fn none(faces: &Self::Faces) -> bool;

    /// The row was told to the face at `at`. Whether the row is told to a face now, as
    /// [`Self::told`] would read it.
    fn tell(
        &mut self,
        rows: &mut impl ToldSlotsMut<Self::Entity, Self::Keyexpr, Self::Filter>,
        table: ToldTable,
        place: usize,
        generation: u16,
        at: usize,
    ) -> bool;

    /// The row's retraction was told to the face at `at`. Whether the row is told to a face
    /// still, as [`Self::told`] would read it.
    fn untell(
        &mut self,
        rows: &mut impl ToldSlotsMut<Self::Entity, Self::Keyexpr, Self::Filter>,
        table: ToldTable,
        place: usize,
        generation: u16,
        at: usize,
    ) -> bool;

    /// Every face is told the row anew: no face holds it.
    fn untell_all(
        &mut self,
        rows: &mut impl ToldSlotsMut<Self::Entity, Self::Keyexpr, Self::Filter>,
        table: ToldTable,
        place: usize,
        generation: u16,
    );

    /// Whether the face at `at` may be owed anything.
    fn owes(&self, at: usize) -> bool;

    /// The lowest place at or after `from` whose face may be owed anything.
    fn next_owing(&self, from: usize) -> Option<usize>;

    /// Whether no face may be owed anything.
    fn owes_none(&self) -> bool;

    /// The face at `at` may be owed something.
    fn owe(&mut self, at: usize);

    /// The faces whose link came up ([`Self::forget`]): those a change of the declarations may be
    /// owed to.
    fn up(&self) -> Self::Faces;

    /// Each face of `faces` may be owed something. Made while no face may be owed anything, no row
    /// is owed before it: the span of the rows marked is let go of.
    fn owe_faces(&mut self, faces: &Self::Faces);

    /// The row at place `at` of the order a face is told the rows in
    /// ([`SessionTables::told_place`]) may be owed to a face: the span of the rows marked is
    /// widened to it.
    fn owe_row(&mut self, at: usize);

    /// The first place at or after `from`, in the order a face is told the rows, that may hold a
    /// row owed to a face ([`Self::owe_row`]); `None` past the last.
    fn owed_from(&self, from: usize) -> Option<usize>;

    /// The face at `at` is owed nothing.
    fn settled(&mut self, at: usize);

    /// Whether a retraction may be owed to a face: a row that went keeps its slot for one, or an
    /// entity was withdrawn ([`Self::withdrew`]). What a write of what a face is owed asks before it
    /// walks for one.
    fn retracts(&self) -> bool;

    /// A row that stands was withdrawn from the peers: its retraction may be owed to a face until
    /// no face may be owed anything.
    #[cfg(feature = "entity-change")]
    fn withdrew(&mut self);

    /// Whether the retraction of a row that stands may be owed to a face ([`Self::withdrew`]).
    #[cfg(feature = "entity-change")]
    fn withdrawn(&self) -> bool;

    /// The rows whose told set names a face: the only ones a forget of a face changes.
    fn named(&self) -> &RowPlaces;

    /// The face at `at` is told nothing of the row at `place` of `table`: the generation the told
    /// set was written for where that left it told to no face, the one case whose slot this can
    /// let go of.
    fn untell_face(
        &mut self,
        rows: &mut impl ToldSlotsMut<Self::Entity, Self::Keyexpr, Self::Filter>,
        table: ToldTable,
        place: usize,
        at: usize,
    ) -> Option<u16>;

    /// The face at `at` holds nothing from now on ([`Self::untell_face`] of each row): its link
    /// ended, or a new one came up, whose peer was told nothing, so every row may be owed to it.
    fn forget(&mut self, at: usize);

    /// The generation of the row the told set at `place` of `table` was last written for.
    fn generation(
        &self,
        rows: &impl ToldSlots<Self::Entity, Self::Keyexpr, Self::Filter>,
        table: ToldTable,
        place: usize,
    ) -> u16;

    /// The row at `place` of `table`, of `generation`, went while told to the faces of its set:
    /// `debt`, its retraction, is owed to them, after every retraction owed before it, and the
    /// slot it keeps counts under `quota`. Handed back where the row is told to no face, whose slot
    /// no face holds; a row that owes its retraction already keeps that one, and `debt` is dropped.
    fn went(
        &mut self,
        rows: &mut impl ToldSlotsMut<Self::Entity, Self::Keyexpr, Self::Filter>,
        table: ToldTable,
        place: usize,
        generation: u16,
        debt: Debt<K>,
        quota: Quota,
    ) -> Result<(), Debt<K>>;

    /// How many slots of `table` are kept past rows that went whose bound `counts` admits.
    fn kept(
        &self,
        rows: &impl ToldSlots<Self::Entity, Self::Keyexpr, Self::Filter>,
        table: ToldTable,
        counts: impl Fn(Quota) -> bool,
    ) -> usize;

    /// What the retraction owed of the row at `place` of `table`, of `generation`, which went,
    /// says.
    fn gone<'t>(
        &self,
        rows: &'t impl ToldSlots<Self::Entity, Self::Keyexpr, Self::Filter>,
        table: ToldTable,
        place: usize,
        generation: u16,
    ) -> Option<Gone<'t, K>>;

    /// What the retraction owed of the entity at `place`, of `generation`, which went, names
    /// beside its id is what `facts` says: nothing for a row of another table, or one that stands.
    fn name_gone(
        &mut self,
        rows: &mut impl ToldSlotsMut<Self::Entity, Self::Keyexpr, Self::Filter>,
        table: ToldTable,
        place: usize,
        generation: u16,
        facts: Option<Retracting<K>>,
    );

    /// The row that went first of those whose retraction the face at `at` is owed: its table,
    /// place and generation.
    fn first_gone(
        &self,
        rows: &impl ToldSlots<Self::Entity, Self::Keyexpr, Self::Filter>,
        at: usize,
    ) -> Option<(ToldTable, usize, u16)>;

    /// The key expression whose row went right after the row at `place` of `table`, where the face
    /// at `at` is owed its retraction: its place and generation.
    fn key_gone_after(
        &self,
        rows: &impl ToldSlots<Self::Entity, Self::Keyexpr, Self::Filter>,
        table: ToldTable,
        place: usize,
        at: usize,
    ) -> Option<(usize, u16)>;

    /// The row at `place` of `table`, of `generation`, owes its retraction no more, and what the
    /// retraction said is dropped where it lies: `false`, and nothing done, of a row that owes none.
    fn take_gone(
        &mut self,
        rows: &mut impl ToldSlotsMut<Self::Entity, Self::Keyexpr, Self::Filter>,
        table: ToldTable,
        place: usize,
        generation: u16,
    ) -> bool;

    /// The row is told to the faces of `faces`, and to no other. Whether that is a face, as
    /// [`Self::told`] would read it.
    fn tell_faces(
        &mut self,
        rows: &mut impl ToldSlotsMut<Self::Entity, Self::Keyexpr, Self::Filter>,
        table: ToldTable,
        place: usize,
        generation: u16,
        faces: Self::Faces,
    ) -> bool;

    /// The places of the rows whose retraction is owed, a bit a place of each table.
    fn debts(&self) -> RowPlaces;
}

/// The told parts of the slots of one session's tables, to read: each the part of a slot made, whatever
/// row it holds or held.
pub trait ToldSlots<Entity, Keyexpr, Filter> {
    /// The part of the slot at `place` of the one table of entities.
    fn entity(&self, place: usize) -> Option<&Entity>;

    /// The part of the slot at `place` of the key expressions.
    fn keyexpr(&self, place: usize) -> Option<&Keyexpr>;

    /// The id of the declaration last put in the slot at `place` of the key expressions, which stays
    /// there past its row's going, until the slot is let go of and taken again.
    fn keyexpr_id(&self, place: usize) -> Option<ExprId>;

    /// The part of the slot at `place` of the write filters.
    fn filter(&self, place: usize) -> Option<&Filter>;
}

/// The told parts of the slots of one session's tables ([`ToldSlots`]), to change.
pub trait ToldSlotsMut<Entity, Keyexpr, Filter> {
    /// [`ToldSlots::entity`], to change.
    fn entity_mut(&mut self, place: usize) -> Option<&mut Entity>;

    /// [`ToldSlots::keyexpr`], to change.
    fn keyexpr_mut(&mut self, place: usize) -> Option<&mut Keyexpr>;

    /// [`ToldSlots::filter`], to change.
    fn filter_mut(&mut self, place: usize) -> Option<&mut Filter>;
}

/// The state of a build that keeps no told sets and owes no retraction: no bytes.
pub struct Untold<K>(PhantomData<fn() -> K>);

impl<K> Default for Untold<K> {
    fn default() -> Self {
        Self(PhantomData)
    }
}

// SAFETY: of no bytes.
unsafe impl<K> ZeroEmpty for Untold<K> {}

// SAFETY: of no bytes; it tells nothing, owes nothing and holds no debt.
unsafe impl<K> ToldState<K> for Untold<K> {
    type Faces = FaceBits<0>;
    type Note = ();
    type Entity = ();
    type Keyexpr = ();
    type Filter = ();

    const KEPT: bool = false;

    fn told(&self, _: &impl ToldSlots<(), (), ()>, _: ToldTable, _: usize, _: u16) -> FaceBits<0> {
        FaceBits::NONE
    }

    fn told_in(_: &(), _: u16) -> FaceBits<0> {
        FaceBits::NONE
    }

    fn has(_: &FaceBits<0>, _: usize) -> bool {
        false
    }

    fn none(_: &FaceBits<0>) -> bool {
        true
    }

    fn tell(
        &mut self,
        _: &mut impl ToldSlotsMut<(), (), ()>,
        _: ToldTable,
        _: usize,
        _: u16,
        _: usize,
    ) -> bool {
        false
    }

    fn untell(
        &mut self,
        _: &mut impl ToldSlotsMut<(), (), ()>,
        _: ToldTable,
        _: usize,
        _: u16,
        _: usize,
    ) -> bool {
        false
    }

    fn untell_all(
        &mut self,
        _: &mut impl ToldSlotsMut<(), (), ()>,
        _: ToldTable,
        _: usize,
        _: u16,
    ) {
    }

    fn owes(&self, _: usize) -> bool {
        false
    }

    fn next_owing(&self, _: usize) -> Option<usize> {
        None
    }

    fn owes_none(&self) -> bool {
        true
    }

    fn owe(&mut self, _: usize) {}

    fn up(&self) -> FaceBits<0> {
        FaceBits::NONE
    }

    fn owe_faces(&mut self, _: &FaceBits<0>) {}

    fn owe_row(&mut self, _: usize) {}

    fn owed_from(&self, from: usize) -> Option<usize> {
        Some(from)
    }

    fn settled(&mut self, _: usize) {}

    fn retracts(&self) -> bool {
        false
    }

    #[cfg(feature = "entity-change")]
    fn withdrew(&mut self) {}

    #[cfg(feature = "entity-change")]
    fn withdrawn(&self) -> bool {
        false
    }

    fn named(&self) -> &RowPlaces {
        &RowPlaces([0; PLACE_WORDS])
    }

    fn untell_face(
        &mut self,
        _: &mut impl ToldSlotsMut<(), (), ()>,
        _: ToldTable,
        _: usize,
        _: usize,
    ) -> Option<u16> {
        None
    }

    fn forget(&mut self, _: usize) {}

    fn generation(&self, _: &impl ToldSlots<(), (), ()>, _: ToldTable, _: usize) -> u16 {
        0
    }

    fn went(
        &mut self,
        _: &mut impl ToldSlotsMut<(), (), ()>,
        _: ToldTable,
        _: usize,
        _: u16,
        debt: Debt<K>,
        _: Quota,
    ) -> Result<(), Debt<K>> {
        Err(debt)
    }

    fn kept(
        &self,
        _: &impl ToldSlots<(), (), ()>,
        _: ToldTable,
        _: impl Fn(Quota) -> bool,
    ) -> usize {
        0
    }

    fn gone<'t>(
        &self,
        _: &'t impl ToldSlots<(), (), ()>,
        _: ToldTable,
        _: usize,
        _: u16,
    ) -> Option<Gone<'t, K>> {
        None
    }

    fn name_gone(
        &mut self,
        _: &mut impl ToldSlotsMut<(), (), ()>,
        _: ToldTable,
        _: usize,
        _: u16,
        _: Option<Retracting<K>>,
    ) {
    }

    fn first_gone(
        &self,
        _: &impl ToldSlots<(), (), ()>,
        _: usize,
    ) -> Option<(ToldTable, usize, u16)> {
        None
    }

    fn key_gone_after(
        &self,
        _: &impl ToldSlots<(), (), ()>,
        _: ToldTable,
        _: usize,
        _: usize,
    ) -> Option<(usize, u16)> {
        None
    }

    fn take_gone(
        &mut self,
        _: &mut impl ToldSlotsMut<(), (), ()>,
        _: ToldTable,
        _: usize,
        _: u16,
    ) -> bool {
        false
    }

    fn tell_faces(
        &mut self,
        _: &mut impl ToldSlotsMut<(), (), ()>,
        _: ToldTable,
        _: usize,
        _: u16,
        _: FaceBits<0>,
    ) -> bool {
        false
    }

    fn debts(&self) -> RowPlaces {
        RowPlaces::default()
    }
}

/// The bound a row of the tables counts under beside its table's own rows, kept in the told set of
/// a row that went so the slot it keeps counts under the same bound until it is let go of: a kind's
/// rows are held to their kind's bound whether they stand or wait on their retractions.
// One byte whose `0` is the table's rows alone, so a told set of all zero bytes names a bound
// and one of a row that stands takes no room of its own.
#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Quota {
    /// None but the table's own rows: a key expression declaration's.
    #[default]
    Table = 0,
    /// The subscribers'.
    Subscribers,
    /// The liveliness subscribers'.
    LivelinessSubscribers,
    /// The session's own tokens'.
    Tokens,
    /// The queryables of the applications.
    Queryables,
    /// The queryables of the history caches.
    HistoryQueryables,
    /// The matching listeners'.
    MatchingListeners,
    /// The aggregates of the session's subscribers.
    #[cfg(feature = "declaration-aggregation")]
    Aggregates,
    /// The write filters of the publishers.
    Publishers,
    /// The write filters of the queriers.
    Queriers,
    /// The write filters of the matching listeners declared on a key.
    #[cfg(feature = "key-matching-listener")]
    KeyListeners,
    /// The write filters of the aggregates of the session's publishers.
    #[cfg(feature = "declaration-aggregation")]
    AggregateFilters,
}

impl Quota {
    /// Whether it is a write filter's, counted in the filters' table. The filters' bounds are
    /// stated after every entity's.
    pub(super) const fn is_filter(self) -> bool {
        self as u8 >= Self::Publishers as u8
    }
}

/// The told set of one row, of the generation of the row it was written for, and the mark of the
/// row's going: `0` while the row stands, otherwise the count its going was given, which orders
/// the retractions owed in the order the rows went, and the bound the slot it keeps counts under.
#[derive(Clone, Copy)]
pub struct Told<const WORDS: usize> {
    generation: u16,
    went: u32,
    quota: Quota,
    faces: FaceBits<WORDS>,
}

impl<const WORDS: usize> Told<WORDS> {
    const NONE: Self = Self {
        generation: 0,
        went: 0,
        quota: Quota::Table,
        faces: FaceBits::NONE,
    };

    /// Whether the row of `generation` is told to a face.
    fn holds(&self, generation: u16) -> bool {
        self.generation == generation && !self.faces.is_empty()
    }

    /// The faces the row of `generation` is told to: none for a row of another generation, whose slot
    /// it took.
    #[inline(always)]
    fn at(&self, generation: u16) -> FaceBits<WORDS> {
        if self.generation == generation {
            self.faces
        } else {
            FaceBits::NONE
        }
    }

    /// Whether the row of `generation` went while told, its retraction owed.
    fn is_gone(&self, generation: u16) -> bool {
        self.generation == generation && self.went != 0
    }

    /// The row went as the `went`th, its slot counted under `quota`: the faces it was told to.
    fn goes(&mut self, went: u32, quota: Quota) -> FaceBits<WORDS> {
        self.went = went;
        self.quota = quota;
        self.faces
    }
}

/// What the slot of an entity keeps past its row where the build keeps told sets: the row's told set,
/// and what its retraction says from its going until every face it was told to took it. A row told to a
/// face keeps its slot past its going, so the retractions owed are as many as the rows of the tables at
/// most.
pub struct ToldEntity<K, const WORDS: usize> {
    told: Told<WORDS>,
    debt: Option<Debt<K>>,
}

impl<K, const WORDS: usize> SlotHead for ToldEntity<K, WORDS> {
    fn fresh() -> Self {
        Self {
            told: Told::NONE,
            debt: None,
        }
    }
}

impl<const WORDS: usize> SlotHead for Told<WORDS> {
    fn fresh() -> Self {
        Self::NONE
    }
}

/// What the slot of a write filter keeps past its row where the build keeps told sets: the row's told
/// set, and the id its retraction names, written where the set is marked gone.
pub struct ToldFilter<const WORDS: usize> {
    told: Told<WORDS>,
    id: EntityId,
}

impl<const WORDS: usize> SlotHead for ToldFilter<WORDS> {
    fn fresh() -> Self {
        Self {
            told: Told::NONE,
            id: 0,
        }
    }
}

/// The told set of the row at `place` of `table`.
fn told_of<'r, K: 'r, const WORDS: usize>(
    rows: &'r impl ToldSlots<ToldEntity<K, WORDS>, Told<WORDS>, ToldFilter<WORDS>>,
    table: ToldTable,
    place: usize,
) -> Option<&'r Told<WORDS>> {
    match table {
        ToldTable::Entities => rows.entity(place).map(|slot| &slot.told),
        ToldTable::Keyexprs => rows.keyexpr(place),
        ToldTable::Filters => rows.filter(place).map(|slot| &slot.told),
    }
}

const KEYEXPR_PLACE_WORDS: usize = caps::MAX_DECLARED_KEYEXPRS.div_ceil(64);
const ENTITY_PLACE_WORDS: usize = SUBSCRIBER_ROWS.div_ceil(64);
const FILTER_PLACE_WORDS: usize = FILTER_ROWS.div_ceil(64);
const PLACE_WORDS: usize = KEYEXPR_PLACE_WORDS + ENTITY_PLACE_WORDS + FILTER_PLACE_WORDS;

impl ToldTable {
    /// The first word of this table's places in a [`RowPlaces`]: each table starts at a word, so
    /// a bit's place in its table is its offset from that word.
    const fn first_word(self) -> usize {
        match self {
            Self::Keyexprs => 0,
            Self::Entities => KEYEXPR_PLACE_WORDS,
            Self::Filters => KEYEXPR_PLACE_WORDS + ENTITY_PLACE_WORDS,
        }
    }

    /// How many words of a [`RowPlaces`] this table's places take.
    const fn place_words(self) -> usize {
        match self {
            Self::Keyexprs => KEYEXPR_PLACE_WORDS,
            Self::Entities => ENTITY_PLACE_WORDS,
            Self::Filters => FILTER_PLACE_WORDS,
        }
    }

    /// The table whose words hold word `word` of a [`RowPlaces`].
    const fn of_word(word: usize) -> Self {
        if word < KEYEXPR_PLACE_WORDS {
            Self::Keyexprs
        } else if word < KEYEXPR_PLACE_WORDS + ENTITY_PLACE_WORDS {
            Self::Entities
        } else {
            Self::Filters
        }
    }
}

/// A set of rows of the three tables whose rows are told, a bit a place, the tables' words one after another:
/// one walk of the words reads every table, so a walk costs the rows in the set and one loop of
/// code, whatever table they are of. It names the rows a forget of one face left told to no face
/// ([`ToldState::forget`]), the rows told to some face, and the rows whose retraction is owed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RowPlaces([u64; PLACE_WORDS]);

impl Default for RowPlaces {
    fn default() -> Self {
        Self([0; PLACE_WORDS])
    }
}

impl RowPlaces {
    /// Whether the row at `place` of `table` is in the set.
    fn has(&self, table: ToldTable, place: usize) -> bool {
        self.words(table)
            .get(place / 64)
            .is_some_and(|word| word & (1 << (place % 64)) != 0)
    }

    /// Whether the set names no row. Its words joined, not each asked for alone: the set is empty
    /// at most of the asks, which read every word either way.
    fn is_empty(&self) -> bool {
        self.0.iter().fold(0, |named, word| named | word) == 0
    }

    /// The words of `table`'s places.
    fn words(&self, table: ToldTable) -> &[u64] {
        let first = table.first_word();
        self.0
            .get(first..first.saturating_add(table.place_words()))
            .unwrap_or(&[])
    }

    /// Put place `place` of `table` in the set where `named`, take it out otherwise.
    fn mark(&mut self, table: ToldTable, place: usize, named: bool) {
        let first = table.first_word();
        let Some(bits) = self
            .0
            .get_mut(first..first.saturating_add(table.place_words()))
        else {
            return;
        };
        if named {
            set_bit(bits, place);
        } else {
            clear_bit(bits, place);
        }
    }

    /// The places of `table` in the set, the lowest first.
    fn places_of(&self, table: ToldTable) -> impl Iterator<Item = usize> + '_ {
        let bits = self.words(table);
        let mut from = 0usize;
        core::iter::from_fn(move || {
            let at = first_bit_from(bits, from)?;
            from = at.checked_add(1)?;
            Some(at)
        })
    }

    /// Each table and place of the set, the key expressions' first, then the entities', then the
    /// write filters'.
    pub fn places(&self) -> impl Iterator<Item = (ToldTable, usize)> + '_ {
        let mut from = 0usize;
        core::iter::from_fn(move || {
            let at = first_bit_from(&self.0, from)?;
            from = at.checked_add(1)?;
            let table = ToldTable::of_word(at / 64);
            Some((table, at.checked_sub(table.first_word().checked_mul(64)?)?))
        })
    }
}

/// What a build that keeps told sets reads over every row of its tables: which rows are told, which of
/// them went, and what the faces may be owed. Each row's own set lies in its slot, past the row
/// ([`ToldEntity`], [`ToldFilter`]), so a declaration's first told face writes no place its row does not
/// lie beside.
pub struct ToldRows<K, const WORDS: usize> {
    /// The places of each table whose told set names a face: a forget walks these, the rows told, and
    /// not the table's bound.
    named: RowPlaces,
    /// The places of each table whose told set is marked gone, the rows whose retraction is owed:
    /// what a face is owed first, and the slots kept for them, are read off these, the debts, and
    /// not off the table's bound.
    gone: RowPlaces,
    owes: FaceBits<WORDS>,
    /// The faces whose link came up, each as it is forgotten: the faces a change of the
    /// declarations may be owed to, so that once each is told everything none may be owed.
    up: FaceBits<WORDS>,
    /// The span of places, in the order a face is told the rows, that may hold a row owed to a
    /// face: where a write of what a face is owed starts and ends, and not every slot of the
    /// tables. A span and not a set of the places: as few bytes of code as its two bounds.
    owed: Range<usize>,
    /// The count the last row that went was given.
    went: u32,
    /// Whether an entity whose row stands was withdrawn from the peers since a face was last owed
    /// nothing with every other: what a write of what a face is owed walks the entities told for.
    #[cfg(feature = "entity-change")]
    withdrew: bool,
    kind: PhantomData<fn() -> K>,
}

impl<K, const WORDS: usize> Default for ToldRows<K, WORDS> {
    fn default() -> Self {
        Self {
            named: RowPlaces::default(),
            gone: RowPlaces::default(),
            owes: FaceBits::NONE,
            up: FaceBits::NONE,
            owed: 0..0,
            went: 0,
            #[cfg(feature = "entity-change")]
            withdrew: false,
            kind: PhantomData,
        }
    }
}

// SAFETY: at all zero bytes no row is told and none went, no face is owed, and no entity was withdrawn
// (`false`, `0`).
unsafe impl<K, const WORDS: usize> ZeroEmpty for ToldRows<K, WORDS> {}

impl<K, const WORDS: usize> ToldRows<K, WORDS> {
    /// Take the row at `place` of `table` out of `gone`, the rows whose retraction is owed, and drop
    /// what an entity's says, its slot's `debt`. The caller found the row's told set marked gone, and
    /// holds it so no more.
    // Cold: a retraction is dropped unpaid only where a slot serves another row first.
    #[cold]
    #[inline(never)]
    fn let_go_of_debt(
        gone: &mut RowPlaces,
        debt: Option<&mut Option<Debt<K>>>,
        table: ToldTable,
        place: usize,
    ) {
        gone.mark(table, place, false);
        if let Some(debt) = debt {
            *debt = None;
        }
    }

    /// The told set of the row at `place` of `table`, written for `generation` from here on: a set of
    /// another generation is of a row whose slot was let go of, and names no face.
    fn entry<'r>(
        &mut self,
        rows: &'r mut impl ToldSlotsMut<ToldEntity<K, WORDS>, Told<WORDS>, ToldFilter<WORDS>>,
        table: ToldTable,
        place: usize,
        generation: u16,
    ) -> Option<&'r mut FaceBits<WORDS>>
    where
        K: 'r,
    {
        let (told, debt) = match table {
            ToldTable::Entities => {
                let slot = rows.entity_mut(place)?;
                (&mut slot.told, Some(&mut slot.debt))
            }
            ToldTable::Keyexprs => (rows.keyexpr_mut(place)?, None),
            ToldTable::Filters => (&mut rows.filter_mut(place)?.told, None),
        };
        if told.generation != generation {
            let stale = core::mem::replace(
                told,
                Told {
                    generation,
                    ..Told::NONE
                },
            );
            if stale.went != 0 {
                Self::let_go_of_debt(&mut self.gone, debt, table, place);
            }
        }
        Some(&mut told.faces)
    }

    /// A change of the declarations ends a spell in which no face may be owed anything: every row
    /// is told to every face, so the span of the rows marked is let go of, and the mark of an
    /// entity withdrawn. Here and not as the last
    /// face is settled: once per quiet spell, as it ends, and not on every write that finds a face
    /// owed nothing.
    fn end_quiet(&mut self) {
        if self.owes.is_empty() {
            // Its start past its end, so the first row marked makes it that row's alone.
            self.owed = Range {
                start: usize::MAX,
                end: 0,
            };
            #[cfg(feature = "entity-change")]
            {
                self.withdrew = false;
            }
        }
    }
}

// SAFETY: as `ZeroEmpty`'s, the zero state tells, owes and holds nothing.
unsafe impl<K, const WORDS: usize> ToldState<K> for ToldRows<K, WORDS> {
    type Faces = FaceBits<WORDS>;
    #[cfg(all(feature = "link-sets", target_pointer_width = "64"))]
    type Note = StandsAs;
    #[cfg(not(all(feature = "link-sets", target_pointer_width = "64")))]
    type Note = ();
    type Entity = ToldEntity<K, WORDS>;
    type Keyexpr = Told<WORDS>;
    type Filter = ToldFilter<WORDS>;

    const KEPT: bool = WORDS > 0;

    fn told(
        &self,
        rows: &impl ToldSlots<ToldEntity<K, WORDS>, Told<WORDS>, ToldFilter<WORDS>>,
        table: ToldTable,
        place: usize,
        generation: u16,
    ) -> FaceBits<WORDS> {
        told_of(rows, table, place).map_or(FaceBits::NONE, |told| told.at(generation))
    }

    #[inline(always)]
    fn told_in(slot: &ToldEntity<K, WORDS>, generation: u16) -> FaceBits<WORDS> {
        slot.told.at(generation)
    }

    fn has(faces: &FaceBits<WORDS>, at: usize) -> bool {
        faces.has(at)
    }

    fn none(faces: &FaceBits<WORDS>) -> bool {
        faces.is_empty()
    }

    fn tell(
        &mut self,
        rows: &mut impl ToldSlotsMut<ToldEntity<K, WORDS>, Told<WORDS>, ToldFilter<WORDS>>,
        table: ToldTable,
        place: usize,
        generation: u16,
        at: usize,
    ) -> bool {
        let named = self
            .entry(rows, table, place, generation)
            .is_some_and(|faces| {
                faces.set(at);
                true
            });
        self.named.mark(table, place, named);
        named
    }

    fn untell(
        &mut self,
        rows: &mut impl ToldSlotsMut<ToldEntity<K, WORDS>, Told<WORDS>, ToldFilter<WORDS>>,
        table: ToldTable,
        place: usize,
        generation: u16,
        at: usize,
    ) -> bool {
        let named = self
            .entry(rows, table, place, generation)
            .is_some_and(|faces| {
                faces.clear(at);
                !faces.is_empty()
            });
        self.named.mark(table, place, named);
        named
    }

    fn untell_all(
        &mut self,
        rows: &mut impl ToldSlotsMut<ToldEntity<K, WORDS>, Told<WORDS>, ToldFilter<WORDS>>,
        table: ToldTable,
        place: usize,
        generation: u16,
    ) {
        if let Some(faces) = self.entry(rows, table, place, generation) {
            *faces = FaceBits::NONE;
        }
        self.named.mark(table, place, false);
    }

    fn owes(&self, at: usize) -> bool {
        self.owes.has(at)
    }

    fn next_owing(&self, from: usize) -> Option<usize> {
        self.owes.first_from(from)
    }

    fn owes_none(&self) -> bool {
        self.owes.is_empty()
    }

    fn owe(&mut self, at: usize) {
        self.owes.set(at);
    }

    fn up(&self) -> FaceBits<WORDS> {
        self.up
    }

    fn owe_faces(&mut self, faces: &FaceBits<WORDS>) {
        self.end_quiet();
        self.owes.join(faces);
    }

    fn owe_row(&mut self, at: usize) {
        self.owed.start = self.owed.start.min(at);
        self.owed.end = self.owed.end.max(at.saturating_add(1));
    }

    fn owed_from(&self, from: usize) -> Option<usize> {
        let from = from.max(self.owed.start);
        (from < self.owed.end).then_some(from)
    }

    fn settled(&mut self, at: usize) {
        self.owes.clear(at);
    }

    fn retracts(&self) -> bool {
        #[cfg(feature = "entity-change")]
        if self.withdrew {
            return true;
        }
        !self.gone.is_empty()
    }

    #[cfg(feature = "entity-change")]
    fn withdrew(&mut self) {
        self.withdrew = true;
    }

    #[cfg(feature = "entity-change")]
    fn withdrawn(&self) -> bool {
        self.withdrew
    }

    fn named(&self) -> &RowPlaces {
        &self.named
    }

    fn untell_face(
        &mut self,
        rows: &mut impl ToldSlotsMut<ToldEntity<K, WORDS>, Told<WORDS>, ToldFilter<WORDS>>,
        table: ToldTable,
        place: usize,
        at: usize,
    ) -> Option<u16> {
        let told = match table {
            ToldTable::Entities => &mut rows.entity_mut(place)?.told,
            ToldTable::Keyexprs => rows.keyexpr_mut(place)?,
            ToldTable::Filters => &mut rows.filter_mut(place)?.told,
        };
        if !told.faces.clear(at) || !told.faces.is_empty() {
            return None;
        }
        let generation = told.generation;
        self.named.mark(table, place, false);
        Some(generation)
    }

    fn forget(&mut self, at: usize) {
        self.owes.set(at);
        self.up.set(at);
        self.owed = 0..usize::MAX;
    }

    fn generation(
        &self,
        rows: &impl ToldSlots<ToldEntity<K, WORDS>, Told<WORDS>, ToldFilter<WORDS>>,
        table: ToldTable,
        place: usize,
    ) -> u16 {
        told_of(rows, table, place).map_or(0, |told| told.generation)
    }

    fn went(
        &mut self,
        rows: &mut impl ToldSlotsMut<ToldEntity<K, WORDS>, Told<WORDS>, ToldFilter<WORDS>>,
        table: ToldTable,
        place: usize,
        generation: u16,
        debt: Debt<K>,
        quota: Quota,
    ) -> Result<(), Debt<K>> {
        let went = after(self.went);
        // A row goes once, so one that went owes the retraction it is handed already: the faces are
        // told the one first written, and the slot that holds it stays held.
        let faces = match table {
            ToldTable::Entities => {
                let Some(slot) = rows
                    .entity_mut(place)
                    .filter(|slot| slot.told.holds(generation))
                else {
                    return Err(debt);
                };
                if slot.told.went != 0 {
                    return Ok(());
                }
                slot.debt = Some(debt);
                slot.told.goes(went, quota)
            }
            ToldTable::Keyexprs => {
                let Some(told) = rows
                    .keyexpr_mut(place)
                    .filter(|told| told.holds(generation))
                else {
                    return Err(debt);
                };
                if told.went != 0 {
                    return Ok(());
                }
                told.goes(went, quota)
            }
            ToldTable::Filters => {
                let Some(slot) = rows
                    .filter_mut(place)
                    .filter(|slot| slot.told.holds(generation))
                else {
                    return Err(debt);
                };
                if slot.told.went != 0 {
                    return Ok(());
                }
                slot.id = debt.id;
                slot.told.goes(went, quota)
            }
        };
        self.gone.mark(table, place, true);
        self.went = went;
        self.end_quiet();
        self.owes.join(&faces);
        Ok(())
    }

    fn kept(
        &self,
        rows: &impl ToldSlots<ToldEntity<K, WORDS>, Told<WORDS>, ToldFilter<WORDS>>,
        table: ToldTable,
        counts: impl Fn(Quota) -> bool,
    ) -> usize {
        self.gone
            .places_of(table)
            .filter_map(|place| told_of(rows, table, place))
            .filter(|told| told.went != 0 && counts(told.quota))
            .count()
    }

    fn gone<'t>(
        &self,
        rows: &'t impl ToldSlots<ToldEntity<K, WORDS>, Told<WORDS>, ToldFilter<WORDS>>,
        table: ToldTable,
        place: usize,
        generation: u16,
    ) -> Option<Gone<'t, K>> {
        match table {
            ToldTable::Keyexprs => {
                rows.keyexpr(place)
                    .filter(|told| told.is_gone(generation))?;
                Some(Gone {
                    table: DeclaredTable::Keyexprs,
                    id: EntityId::from(rows.keyexpr_id(place)?),
                    facts: None,
                })
            }
            ToldTable::Filters => {
                let slot = rows.filter(place)?;
                slot.told.is_gone(generation).then_some(Gone {
                    table: DeclaredTable::Interests,
                    id: slot.id,
                    facts: None,
                })
            }
            ToldTable::Entities => {
                let slot = rows.entity(place)?;
                let debt = slot
                    .debt
                    .as_ref()
                    .filter(|_| slot.told.is_gone(generation))?;
                Some(Gone {
                    table: debt.table,
                    id: debt.id,
                    facts: debt.facts.as_ref(),
                })
            }
        }
    }

    fn name_gone(
        &mut self,
        rows: &mut impl ToldSlotsMut<ToldEntity<K, WORDS>, Told<WORDS>, ToldFilter<WORDS>>,
        table: ToldTable,
        place: usize,
        generation: u16,
        facts: Option<Retracting<K>>,
    ) {
        if table != ToldTable::Entities {
            return;
        }
        if let Some(debt) = rows
            .entity_mut(place)
            .filter(|slot| slot.told.is_gone(generation))
            .and_then(|slot| slot.debt.as_mut())
        {
            debt.facts = facts;
        }
    }

    fn first_gone(
        &self,
        rows: &impl ToldSlots<ToldEntity<K, WORDS>, Told<WORDS>, ToldFilter<WORDS>>,
        at: usize,
    ) -> Option<(ToldTable, usize, u16)> {
        // The row that went first is the one whose count lies furthest behind the last given.
        let mut first: Option<(u32, ToldTable, usize, u16)> = None;
        for (table, place) in self.gone.places() {
            let Some(told) = told_of(rows, table, place) else {
                continue;
            };
            if told.went == 0 || !told.faces.has(at) {
                continue;
            }
            let behind = self.went.wrapping_sub(told.went);
            if first.is_none_or(|(most, ..)| behind > most) {
                first = Some((behind, table, place, told.generation));
            }
        }
        first.map(|(_, table, place, generation)| (table, place, generation))
    }

    fn key_gone_after(
        &self,
        rows: &impl ToldSlots<ToldEntity<K, WORDS>, Told<WORDS>, ToldFilter<WORDS>>,
        table: ToldTable,
        place: usize,
        at: usize,
    ) -> Option<(usize, u16)> {
        let went = told_of(rows, table, place)?.went;
        // The row stands: it was withdrawn, and took no key expression with it.
        if went == 0 {
            return None;
        }
        let next = after(went);
        self.gone.places_of(ToldTable::Keyexprs).find_map(|key| {
            let told = told_of(rows, ToldTable::Keyexprs, key)?;
            (told.went == next && told.faces.has(at)).then_some((key, told.generation))
        })
    }

    fn take_gone(
        &mut self,
        rows: &mut impl ToldSlotsMut<ToldEntity<K, WORDS>, Told<WORDS>, ToldFilter<WORDS>>,
        table: ToldTable,
        place: usize,
        generation: u16,
    ) -> bool {
        let (told, debt) = match table {
            ToldTable::Entities => match rows.entity_mut(place) {
                Some(slot) => (Some(&mut slot.told), Some(&mut slot.debt)),
                None => (None, None),
            },
            ToldTable::Keyexprs => (rows.keyexpr_mut(place), None),
            ToldTable::Filters => (rows.filter_mut(place).map(|slot| &mut slot.told), None),
        };
        let Some(told) = told.filter(|told| told.is_gone(generation)) else {
            return false;
        };
        told.went = 0;
        if let Some(debt) = debt {
            *debt = None;
        }
        self.gone.mark(table, place, false);
        true
    }

    fn tell_faces(
        &mut self,
        rows: &mut impl ToldSlotsMut<ToldEntity<K, WORDS>, Told<WORDS>, ToldFilter<WORDS>>,
        table: ToldTable,
        place: usize,
        generation: u16,
        faces: FaceBits<WORDS>,
    ) -> bool {
        let named = self
            .entry(rows, table, place, generation)
            .is_some_and(|told| {
                *told = faces;
                !faces.is_empty()
            });
        self.named.mark(table, place, named);
        named
    }

    fn debts(&self) -> RowPlaces {
        self.gone
    }
}

/// How a walk tells a face a declaration: as the declaration is made, or again, to a peer whose
/// link came up and was told nothing, in that link's replay. An entity is named by the
/// declaration its row announces it on as it is made, and by its own declaration when told again
/// (`EntityKey::told_by`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Telling {
    /// As the declaration is made.
    AsMade,
    /// Again, in a link's replay.
    Again,
}

/// What a face is owed next ([`SessionTables::next_owed`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owed {
    /// The retraction of the row this names, which went ([`SessionTables::owed_retraction`]).
    Retraction(DeclaredRow),
    /// The declaration this row holds.
    Declared(DeclaredRow),
}

/// Whether a writer of what a face is owed hands its sink a key expression's declaration and the
/// message of the entity made on it as one, and an entity's retraction and its key's
/// (`session_actions::KeyBeside`): a build whose links send the two in one frame.
pub const KEY_BESIDE: bool = cfg!(wz_key_beside);

/// The faces a row of the tables of `F` and `P` is told to.
pub type FacesOf<F, P> =
    <<F as RowCallbacks>::Told<<P as Storage>::Key> as ToldState<<P as Storage>::Key>>::Faces;

/// What the row of a token of the tables of `F` keeps of where it stands, whatever they keep their
/// keys in.
pub type NoteOf<F> = <<F as RowCallbacks>::Told<()> as ToldState<()>>::Note;

/// The count the row that goes after the one given `went` is given: never `0`, which marks a row
/// that stands.
fn after(went: u32) -> u32 {
    went.wrapping_add(1).max(1)
}

/// The place and the generation of the row `row` names.
fn slot_of(row: NonZeroU32) -> Option<(usize, u16)> {
    let handle = RawHandle::from_bits(row)?;
    Some((handle.place(), handle.generation()))
}

/// The places one pass of the one table of entities takes in the order of every told row
/// ([`SessionTables::next_declared`]): its places rounded up to a power of two, so a place of
/// that order splits into its pass and its slot by a shift.
const ENTITY_PASS_PLACES: usize = (ENTITY_PLACE_WORDS * 64).next_power_of_two();

/// How many passes of the one table of entities a face is told it in ([`entity_pass`]).
const ENTITY_PASSES: usize = 4;

/// Where the entities' passes start in the order of every told row: past the key expressions'.
const ENTITIES_AT: usize = KEYEXPR_PLACE_WORDS * 64;

/// Where the write filters start in the order of every told row: past the entities' passes.
const FILTERS_AT: usize = ENTITIES_AT + ENTITY_PASSES * ENTITY_PASS_PLACES;

/// The pass of the one table of entities in which a face is told a row of `table`, one kind to a
/// pass: every subscriber, then every queryable, then every token, as zenoh-pico pushes its
/// declarations to a new peer (`vendor/zenoh-pico/src/session/interest.c` @
/// `_Z_RETURN_IF_ERR(_z_interest_send_decl_queryable(zn, 0, peer, NULL));`) and answers an
/// Interest (`vendor/zenoh-pico/src/session/interest.c` @
/// `ret = _z_interest_send_decl_queryable(zn, id, NULL, restr_key_opt);`), so the kinds reach
/// the wire in that order whatever order they were declared in. A liveliness subscriber's ask
/// follows them, as the Interests the write filters hold follow every declaration. `None` for a
/// table whose rows are not the entities'.
const fn entity_pass(table: DeclaredTable) -> Option<usize> {
    match table {
        DeclaredTable::Subscribers => Some(0),
        // An aggregate's row is told as a subscriber on the aggregate.
        #[cfg(feature = "declaration-aggregation")]
        DeclaredTable::Aggregates => Some(0),
        DeclaredTable::Queryables => Some(1),
        DeclaredTable::Tokens => Some(2),
        DeclaredTable::LivelinessSubscribers => Some(3),
        DeclaredTable::Keyexprs | DeclaredTable::Interests | DeclaredTable::MatchingListeners => {
            None
        }
    }
}

/// Keep the slot of the row `entry` found, `handle` of `table`, past the row's going where `told`
/// tells it to a face, whose retraction it then holds ([`SessionTables::owe_retraction`]) until
/// every such face took it. Asked as the row goes and not as each face is told it: what a face was
/// told is in the told set alone, and a slot is kept for nothing else.
#[inline(always)]
pub(super) fn keep_if_told<J, T, H, K, S: ToldState<K>>(
    told: &S,
    table: ToldTable,
    handle: Handle<J>,
    entry: &mut Entry<'_, J, T, H>,
) {
    // A told row keeps its slot, so the place named is this row's and no earlier one's.
    if S::KEPT && told.named().has(table, handle.place()) {
        entry.keep();
    }
}

/// What a token's slot says of a token that stands ([`SessionTables::standing_token`]).
#[derive(Debug, Clone, Copy)]
pub struct StandingToken<'t, Faces, Note> {
    /// The id its declaration names it by.
    pub id: EntityId,
    /// The links it is limited to.
    pub links: RowLinks,
    /// The faces it is told to: none in a build that keeps no told sets ([`Untold`]).
    pub told: Faces,
    /// What its row keeps of where it stands ([`StandsNote`]).
    pub note: &'t Note,
}

/// Where a token stood as it was last read, kept in its row: the slots of the links told it, for as
/// long as its told set and the session's links are what they were read at. Nothing that moves
/// either writes it, so no move can leave it saying what no longer holds, and a link's coming or
/// going walks no token for it.
pub trait StandsNote<Faces> {
    /// The slots kept at the told set `told` and the links' count `links`: `None` where nothing is
    /// kept, or it was read at another of either.
    fn kept(&self, told: &Faces, links: u64) -> Option<u64>;

    /// Keep `slots`, read at the told set `told` and the links' count `links`.
    fn keep(&self, told: &Faces, links: u64, slots: u64);
}

/// Nothing is kept: every ask reads where the token stands.
impl<Faces> StandsNote<Faces> for () {
    #[inline(always)]
    fn kept(&self, _: &Faces, _: u64) -> Option<u64> {
        None
    }

    #[inline(always)]
    fn keep(&self, _: &Faces, _: u64, _: u64) {}
}

/// [`StandsNote`] of a build whose told sets are one word. In the room a row keeps for the callback
/// a token has none of, so it widens no row where a pointer is 8 bytes; where one is 4 the room is
/// too small for it and nothing is kept.
#[cfg(all(feature = "link-sets", target_pointer_width = "64"))]
#[derive(Debug)]
pub struct StandsAs {
    told: Cell<u64>,
    links: Cell<u64>,
    slots: Cell<u64>,
}

#[cfg(all(feature = "link-sets", target_pointer_width = "64"))]
impl Default for StandsAs {
    fn default() -> Self {
        Self {
            told: Cell::new(0),
            // A count that rises from zero is never this one, so what was never kept answers none.
            links: Cell::new(u64::MAX),
            slots: Cell::new(0),
        }
    }
}

// A token calls nothing.
#[cfg(all(feature = "link-sets", target_pointer_width = "64"))]
impl RowCallback for StandsAs {
    const CALLED: bool = false;
}

#[cfg(all(feature = "link-sets", target_pointer_width = "64"))]
impl<const WORDS: usize> StandsNote<FaceBits<WORDS>> for StandsAs {
    #[inline(always)]
    fn kept(&self, told: &FaceBits<WORDS>, links: u64) -> Option<u64> {
        let [told] = told.0.as_slice() else {
            return None;
        };
        // Both compared, then one branch taken.
        let stands = (self.links.get() == links) & (self.told.get() == *told);
        stands.then(|| self.slots.get())
    }

    #[inline(always)]
    fn keep(&self, told: &FaceBits<WORDS>, links: u64, slots: u64) {
        if let [told] = told.0.as_slice() {
            self.told.set(*told);
            self.links.set(links);
            self.slots.set(slots);
        }
    }
}

/// The told table, place and generation of the row `row` names: `None` for a table no row of
/// which is told.
fn told_slot(row: DeclaredRow) -> Option<(ToldTable, usize, u16)> {
    let table = ToldTable::of(row.table)?;
    let (place, generation) = slot_of(row.row)?;
    Some((table, place, generation))
}

/// What the slot of an entity of a build's tables keeps past its row ([`ToldState::Entity`]).
pub type EntityTail<F, P> =
    <<F as RowCallbacks>::Told<<P as Storage>::Key> as ToldState<<P as Storage>::Key>>::Entity;

/// What the slot of a key expression of a build's tables keeps past its row ([`ToldState::Keyexpr`]).
pub type KeyexprTail<F, P> =
    <<F as RowCallbacks>::Told<<P as Storage>::Key> as ToldState<<P as Storage>::Key>>::Keyexpr;

/// What the slot of a write filter of a build's tables keeps past its row ([`ToldState::Filter`]).
pub type FilterTail<F, P> =
    <<F as RowCallbacks>::Told<<P as Storage>::Key> as ToldState<<P as Storage>::Key>>::Filter;

/// The tables whose rows are told, borrowed apart from what is read over all of them
/// ([`SessionTables::told_parts`]).
struct ToldParts<'a, F: RowCallbacks, P: Storage> {
    keyexprs: &'a mut Keyexprs<F, P>,
    subscribers: &'a mut Subscribers<F, P>,
    write_filters: &'a mut WriteFiltersKept<F, P>,
    /// The handle the tables read their set's rows by, borrowed of them.
    rows: &'a P::Lend<SessionTableRows<F, P>>,
}

impl<F: RowCallbacks, P: Storage>
    ToldSlotsMut<EntityTail<F, P>, KeyexprTail<F, P>, FilterTail<F, P>> for ToldParts<'_, F, P>
{
    fn entity_mut(&mut self, place: usize) -> Option<&mut EntityTail<F, P>> {
        self.subscribers
            .tail_mut_in(SessionTables::<F, P>::lend_subscribers(*self.rows), place)
    }

    fn keyexpr_mut(&mut self, place: usize) -> Option<&mut KeyexprTail<F, P>> {
        self.keyexprs
            .tail_mut_in(SessionTables::<F, P>::lend_keyexprs(*self.rows), place)
    }

    fn filter_mut(&mut self, place: usize) -> Option<&mut FilterTail<F, P>> {
        <F::FilterPresence as Presence>::get_mut::<WriteFilters<F, P>>(self.write_filters)?
            .tail_mut_in(SessionTables::<F, P>::lend_write_filters(*self.rows), place)
    }
}

impl<F: RowCallbacks, P: Storage> ToldSlots<EntityTail<F, P>, KeyexprTail<F, P>, FilterTail<F, P>>
    for SessionTables<F, P>
{
    fn entity(&self, place: usize) -> Option<&EntityTail<F, P>> {
        self.subscribers.tail_in(self.subscribers_lend(), place)
    }

    fn keyexpr(&self, place: usize) -> Option<&KeyexprTail<F, P>> {
        self.keyexprs.tail_in(self.keyexprs_lend(), place)
    }

    fn keyexpr_id(&self, place: usize) -> Option<ExprId> {
        let head = self.keyexprs.slot_head_in(self.keyexprs_lend(), place)?;
        // SAFETY: the head of a slot made: its id is written only as a declaration is put in the
        // slot, through the tables' mutable borrow, and its count is an atomic word.
        Some(unsafe { head.as_ref() }.id)
    }

    fn filter(&self, place: usize) -> Option<&FilterTail<F, P>> {
        self.write_filters_table()?
            .tail_in(self.write_filters_lend(), place)
    }
}

impl<F: RowCallbacks, P: Storage> SessionTables<F, P> {
    /// What the tables keep of the rows told, and the slots of those rows, to change together.
    fn told_parts(&mut self) -> (&mut F::Told<P::Key>, ToldParts<'_, F, P>) {
        (
            &mut self.told,
            ToldParts {
                keyexprs: &mut self.keyexprs,
                subscribers: &mut self.subscribers,
                write_filters: &mut self.write_filters,
                rows: &self.rows,
            },
        )
    }

    /// Whether these tables keep what each face was told ([`ToldState::KEPT`]).
    pub const TOLD_KEPT: bool = <F::Told<P::Key> as ToldState<P::Key>>::KEPT;

    /// Whether the face at `at` may be owed anything: set as the declarations change
    /// ([`Self::owe_declared`]), cleared by a walk that finds the face owed nothing
    /// ([`Self::owes_nothing`]).
    pub fn owes_face(&self, at: usize) -> bool {
        self.told.owes(at)
    }

    /// The lowest place at or after `from` whose face may be owed anything
    /// ([`Self::owes_face`]): what a walk of only those faces steps through.
    pub fn next_owing_face(&self, from: usize) -> Option<usize> {
        self.told.next_owing(from)
    }

    /// Whether no face may be owed anything ([`Self::owes_face`]): what a send made under the
    /// session's lock asks before it walks the faces.
    pub fn owes_no_face(&self) -> bool {
        self.told.owes_none()
    }

    /// The face at `at` may be owed something: what a face whose replay still owes a turn or its
    /// end marks, so a walk of the faces [`Self::next_owing_face`] names reaches it.
    pub fn owe_face(&mut self, at: usize) {
        self.told.owe(at);
    }

    /// The faces whose link came up: those a declaration is told to as it is made.
    pub fn up_faces(&self) -> FacesOf<F, P> {
        self.told.up()
    }

    /// The declaration `row` names may be owed to the faces of `faces`, whose links did not take
    /// it as it was made, and each of them may be owed something: a write of what a face is owed
    /// starts at the first row marked and not at the first slot.
    // Out of line: every row a link did not take is marked by this one body.
    #[inline(never)]
    pub fn owe_declared(&mut self, row: DeclaredRow, faces: &FacesOf<F, P>) {
        // The faces first: a mark of the row made in a quiet spell would be let go of with it.
        self.told.owe_faces(faces);
        if let Some(at) = Self::told_place(row) {
            self.told.owe_row(at);
        }
    }

    /// The face at `at` was found owed nothing ([`Self::next_owed`]).
    pub fn owes_nothing(&mut self, at: usize) {
        self.told.settled(at);
    }

    /// The faces the row `row` names is told to.
    pub fn told_to(&self, row: DeclaredRow) -> FacesOf<F, P> {
        match told_slot(row) {
            Some((table, place, generation)) => self.told.told(self, table, place, generation),
            None => Default::default(),
        }
    }

    /// The session's own token whose word is `word` ([`Self::entity_word`]) and what its slot says of
    /// it, found by one lookup: `None` for a word of another table, and for one of a token that
    /// stands no more.
    // In its reader's own frame: a program asks where its token stands as often as it sends.
    #[inline(always)]
    pub fn standing_token(&self, word: u64) -> Option<StandingToken<'_, FacesOf<F, P>, NoteOf<F>>> {
        if word >> super::ENTITY_WORD_TABLE_SHIFT != DeclaredTable::Tokens as u64 {
            return None;
        }
        // The word holds the index of the row's place, counted from one.
        let place = usize::from(word as u16).checked_sub(1)?;
        let generation = super::word_generation(word);
        let (row, slot) =
            self.subscribers
                .standing_in(self.subscribers_lend(), place, generation)?;
        // A word is made of the table its row's kind names.
        let note = <F::LivelinessPresence as Presence>::uncalled_note(row.callback.token()?);
        Some(StandingToken {
            id: row.id,
            links: row.links,
            told: <F::Told<P::Key> as ToldState<P::Key>>::told_in(slot, generation as u16),
            note,
        })
    }

    /// The links a face is told the declaration `row` names on, `None` for a row no face is told: a
    /// write filter that asks the peers nothing (`WriteFilterRow::told_links`, which the walk of
    /// the rows a face is told asks too, [`Self::next_declared`]).
    fn told_links(&self, row: DeclaredRow) -> Option<RowLinks> {
        match row.table {
            DeclaredTable::Interests => row
                .handle::<super::kind::WriteFilter>()
                .and_then(|handle| self.kept_write_filter(handle))?
                .told_links(),
            _ => Some(self.links_of(row)),
        }
    }

    /// What the declaration `row` names tells a face whose link is `link`, in the caller's form of
    /// it and as `telling` says ([`Self::declared_as`]): what the walk of the rows a face is told
    /// ([`Self::next_declared`]) says of the row, `None` where it passes the row over. A face is
    /// held as told no row this answers `None` for, since such a row owes no retraction as it goes.
    #[inline(always)]
    pub fn told_as<'t, X: OwedAs<'t>>(
        &'t self,
        row: DeclaredRow,
        link: FaceLink,
        telling: Telling,
    ) -> Option<X> {
        self.told_links(row)
            .filter(|links| links.admits(link))
            .and_then(|_| self.declared_as(row, telling))
    }

    /// Whether a face whose link is `link` is told the declaration `row` names: its links admit the
    /// face, and an entity's takes what a peer sends.
    pub fn tells(&self, row: DeclaredRow, link: FaceLink) -> bool {
        self.told_links(row).is_some_and(|links| links.admits(link))
            && self
                .entity_row(row)
                .is_none_or(|found| found.stated.origin.get().allows_remote())
    }

    /// Whether the face at `at`, whose link is `link`, is owed the declaration of the key
    /// expression or the entity `row` names: it stands, the link is told it ([`Self::tells`]) and
    /// the face was not told it yet. Never where the tables keep nothing of what a face was told,
    /// which owe no face anything.
    pub fn owes_row(&self, at: usize, link: FaceLink, row: DeclaredRow) -> bool {
        let stands = match row.table {
            DeclaredTable::Keyexprs => super::KeyexprHandle::from_bits(row.row)
                .and_then(|handle| self.keyexpr(handle))
                .is_some(),
            _ => self.entity_row(row).is_some(),
        };
        Self::TOLD_KEPT
            && stands
            && self.tells(row, link)
            && !<<F as RowCallbacks>::Told<<P as Storage>::Key> as ToldState<P::Key>>::has(
                &self.told_to(row),
                at,
            )
    }

    /// What the face at `at`, whose link is `link`, is owed first, in the order a writer tells it:
    /// the retractions before the declarations, so an id is retracted before a declaration takes
    /// another; the retractions in the order the rows went, so an entity's goes before that of the
    /// key expression its key was named by, which its going let go of; then the declarations in
    /// the replay's order, the key expressions first, since an entity or an Interest may name one,
    /// then the entities, then the write filters' Interests. A retraction is owed where a row the
    /// face was told went; a declaration where its row stands, its links admit the face and the
    /// face was not told it. What it tells the face, in the caller's form of it ([`OwedAs`]), is
    /// written into `said`, the writer's own place for it, where it is made, as `telling` says
    /// ([`Telling`]): a change is carried through no step's return. `said` is `None` where the face
    /// is owed nothing, which returns `None`.
    ///
    /// `from` is where one write of the face reads on from: `0` before it was handed anything
    /// but retractions, moved past each declaration handed. No row goes and none is marked owed
    /// while a write tells a face what it took, so what the write passed is not owed again. Each
    /// step starts at the next place marked owed: a row a face was not told is marked from its
    /// declaration, or its face's forget, until no face may be owed anything.
    // The marks are read where the write stands: a write of a face that is owed no more, and one of
    // tables that owe no retraction, call no walk for it.
    #[inline]
    pub fn next_owed<'t, X: OwedAs<'t>>(
        &'t self,
        at: usize,
        link: FaceLink,
        telling: Telling,
        from: &mut usize,
        said: &mut Option<X>,
    ) -> Option<Owed> {
        *said = None;
        if !Self::TOLD_KEPT {
            return None;
        }
        if *from == 0 && self.told.retracts() {
            if let Some(row) = self.first_retraction(at, said) {
                return Some(Owed::Retraction(row));
            }
        }
        *from = self.told.owed_from(*from)?;
        self.next_untold(at, link, telling, from, said)
            .map(Owed::Declared)
    }

    /// The retraction the face at `at` is owed first ([`Self::next_owed`]), what it says written
    /// into `said`: of the row that went first, then of an entity withdrawn while its row stands.
    // Out of line: the walk's frame has returned before the change it found is sent.
    #[inline(never)]
    fn first_retraction<'t, X: OwedAs<'t>>(
        &'t self,
        at: usize,
        said: &mut Option<X>,
    ) -> Option<DeclaredRow> {
        if let Some((table, place, generation)) = self.told.first_gone(self, at) {
            let gone = self.told.gone(self, table, place, generation)?;
            let row = DeclaredRow {
                table: gone.table,
                row: RawHandle::at(place, generation)?.to_bits(),
            };
            *said = Self::gone_as(gone);
            return Some(row);
        }
        #[cfg(feature = "entity-change")]
        if self.told.withdrawn() {
            return self.first_withdrawn(at, said);
        }
        None
    }

    /// The retraction of the key expression that went right after `row`, the row whose retraction
    /// the face at `at` is owed first, where the face is owed it too: next in the order of
    /// [`Self::next_owed`], so both may leave in one frame: its row, and the id it was declared as.
    pub fn key_retraction_after(
        &self,
        at: usize,
        row: DeclaredRow,
    ) -> Option<(DeclaredRow, ExprId)> {
        let (table, place, _) = told_slot(row)?;
        let (key, generation) = self.told.key_gone_after(self, table, place, at)?;
        let gone = self.told.gone(self, ToldTable::Keyexprs, key, generation)?;
        let row = DeclaredRow {
            table: gone.table,
            row: RawHandle::at(key, generation)?.to_bits(),
        };
        Some((row, ExprId::try_from(gone.id).ok()?))
    }

    /// The first row at or after `from` the face at `at` is owed the declaration of
    /// ([`Self::next_owed`]), what it tells written into `said`, `from` moved past it.
    // Out of line, as `first_retraction` is.
    #[inline(never)]
    fn next_untold<'t, X: OwedAs<'t>>(
        &'t self,
        at: usize,
        link: FaceLink,
        telling: Telling,
        from: &mut usize,
        said: &mut Option<X>,
    ) -> Option<DeclaredRow> {
        type T<F, P> = <F as RowCallbacks>::Told<<P as Storage>::Key>;
        let has = |faces: &FacesOf<F, P>| <T<F, P> as ToldState<P::Key>>::has(faces, at);
        let told = |table: ToldTable, handle: RawHandle| {
            has(&self
                .told
                .told(self, table, handle.place(), handle.generation()))
        };
        self.next_declared(
            from,
            |links| links.admits(link),
            telling,
            |table, handle| !told(table, handle),
            said,
        )
    }

    /// The place of the row `row` names in the order a face is told the rows that stand
    /// ([`Self::next_declared`]): `None` for a row of a table no row of which is told.
    pub fn told_place(row: DeclaredRow) -> Option<usize> {
        let (table, place, _) = told_slot(row)?;
        let start = match table {
            ToldTable::Keyexprs => 0,
            ToldTable::Entities => entity_pass(row.table)?
                .checked_mul(ENTITY_PASS_PLACES)?
                .checked_add(ENTITIES_AT)?,
            ToldTable::Filters => FILTERS_AT,
        };
        start.checked_add(place)
    }

    /// The first row at or after place `from` that stands, whose links `reaches` and that is
    /// `wanted`, what its declaration tells written into `said`, `from` moved past it. The places
    /// are the key expressions' first, since an entity or an Interest may name one, then the
    /// entities', one kind to a pass (`entity_pass`), then the write filters': the one walk of
    /// what a peer is told of the rows that stand, a face's replay and an Interest's answer alike,
    /// whether it is told each again or the one that was declared, as `telling` says. `None` past
    /// the last, with `said` emptied.
    pub fn next_declared<'t, X: OwedAs<'t>>(
        &'t self,
        from: &mut usize,
        reaches: impl Fn(RowLinks) -> bool,
        telling: Telling,
        wanted: impl Fn(ToldTable, RawHandle) -> bool,
        said: &mut Option<X>,
    ) -> Option<DeclaredRow> {
        const ENTITIES: usize = ENTITIES_AT;
        const FILTERS: usize = FILTERS_AT;
        loop {
            *said = None;
            let row = if *from < ENTITIES {
                let Some(found) = self
                    .keyexprs
                    .next_headed_from_in(self.keyexprs_lend(), from)
                else {
                    *from = ENTITIES;
                    continue;
                };
                let (handle, row) = super::KeyexprRow::of(found);
                if !reaches(row.links()) || !wanted(ToldTable::Keyexprs, handle.erase()) {
                    continue;
                }
                DeclaredRow::of(handle)
            } else if *from < FILTERS {
                let into = from.saturating_sub(ENTITIES);
                let pass = into
                    .checked_div(ENTITY_PASS_PLACES)
                    .unwrap_or(ENTITY_PASSES);
                let mut at = into.checked_rem(ENTITY_PASS_PLACES).unwrap_or(0);
                let first = ENTITIES.saturating_add(pass.saturating_mul(ENTITY_PASS_PLACES));
                let Some((handle, row)) = self.next_entity(&mut at) else {
                    *from = first.saturating_add(ENTITY_PASS_PLACES);
                    continue;
                };
                *from = first.saturating_add(at);
                let table = DeclaredTable::of_listener(row.callback().kind());
                if entity_pass(table) != Some(pass)
                    || !reaches(row.links)
                    || !wanted(ToldTable::Entities, handle.erase())
                {
                    continue;
                }
                DeclaredRow {
                    table,
                    row: handle.to_bits(),
                }
            } else {
                let mut at = from.saturating_sub(FILTERS);
                let (handle, row) = self.kept_write_filters()?.next_from(&mut at)?;
                *from = FILTERS.saturating_add(at);
                if !row.told_links().is_some_and(&reaches)
                    || !wanted(ToldTable::Filters, handle.erase())
                {
                    continue;
                }
                DeclaredRow::of(handle)
            };
            self.say_declared(row, telling, said);
            if said.is_some() {
                return Some(row);
            }
        }
    }

    /// The key expression declaration the declaration of the entity `row` names its key by on the
    /// wire where it is told as `telling` says, read as the walk reads the entity
    /// ([`Self::next_declared`]): the one a face is to hold before it. Told again, an entity that
    /// holds a declaration of its own key is named by that one (`EntityKey::told_by`); a liveliness
    /// subscriber's Interest by the one its key is named by. `None` for a key that goes whole, for
    /// a declaration the peers were not told, and for a row that is no entity or stands no more.
    pub fn key_told_by(&self, row: DeclaredRow, telling: Telling) -> Option<DeclaredRow> {
        let found = self.entity_row(row)?;
        let declared = match found.liveliness() {
            Some(asks) => asks.key().prefix,
            None => found.key.told_by(telling),
        }?;
        self.keyexpr(declared)
            .is_some_and(|key| key.told())
            .then(|| DeclaredRow::of(declared))
    }

    /// What the declaration the row `row` names tells a peer, in the caller's form of it
    /// ([`OwedAs`]), as `telling` says: a key expression the peers are told, an entity told to them
    /// (`told_entity`), or the Interest a write filter holds. `None` for a row that stands no more,
    /// for one told to no peer, and for a kind the build declares to no peer. The one reader of a
    /// declaration: the walk of the rows that stand ([`Self::next_declared`]) and a declaration
    /// told as it is made read a row by it.
    #[inline(always)]
    pub fn declared_as<'t, X: OwedAs<'t>>(
        &'t self,
        row: DeclaredRow,
        telling: Telling,
    ) -> Option<X> {
        let mut said = None;
        self.say_declared(row, telling, &mut said);
        said
    }

    /// [`Self::declared_as`], written into `said` where it is made; `said` is left as the caller
    /// hands it, empty, where the row tells nothing.
    // Out of line: each copy inlined held the three tables' reads. Its answer is no return: the
    // walk would keep it on its stack beside the `said` it goes into.
    #[inline(never)]
    fn say_declared<'t, X: OwedAs<'t>>(
        &'t self,
        row: DeclaredRow,
        telling: Telling,
        said: &mut Option<X>,
    ) {
        match ToldTable::of(row.table) {
            Some(ToldTable::Keyexprs) => {
                let found = super::KeyexprHandle::from_bits(row.row)
                    .and_then(|handle| self.keyexpr(handle))
                    .filter(|found| found.told());
                if let Some(found) = found {
                    *said = Some(X::keyexpr(found.id(), found.key()));
                }
            }
            Some(ToldTable::Entities) => {
                let found = super::SubscriberHandle::from_bits(row.row)
                    .and_then(|handle| self.subscriber(handle));
                let Some(found) = found else {
                    return;
                };
                let kind = found.callback().kind();
                if told_entity(kind, found.stated.origin.get(), untold_entity(found)) {
                    *said = self.entity_as(DeclaredTable::of_listener(kind), found, telling);
                }
            }
            Some(ToldTable::Filters) => {
                let found = super::WriteFilterHandle::from_bits(row.row)
                    .and_then(|handle| self.kept_write_filters()?.get(handle));
                if let Some(found) = found {
                    *said = X::filter(
                        found.plane(),
                        self.filter_interest(found),
                        self.filter_group_ask(found),
                    );
                }
            }
            None => {}
        }
    }

    /// The first entity told to the face at `at` whose row stands and is told no more, a change of
    /// it having withdrawn it from the peers (`ToldChange::Withdrawn`): its retraction is owed as
    /// a gone row's is, what it says read off the row that stands and written into `said`. `None`
    /// where there is none, `said` left as it was.
    #[cfg(feature = "entity-change")]
    fn first_withdrawn<'t, X: OwedAs<'t>>(
        &'t self,
        at: usize,
        said: &mut Option<X>,
    ) -> Option<DeclaredRow> {
        let (row, gone) = self.withdrawn_from(at).next()?;
        *said = gone;
        Some(row)
    }

    /// Each entity told to the face at `at` whose row stands and is told no more, with what its
    /// retraction says ([`Self::first_withdrawn`]).
    #[cfg(feature = "entity-change")]
    fn withdrawn_from<'t, X: OwedAs<'t>>(
        &'t self,
        at: usize,
    ) -> impl Iterator<Item = (DeclaredRow, Option<X>)> + 't {
        type T<F, P> = <F as RowCallbacks>::Told<<P as Storage>::Key>;
        self.told
            .named()
            .places_of(ToldTable::Entities)
            .filter_map(move |place| {
                let generation = self.told.generation(self, ToldTable::Entities, place);
                let faces = self.told.told(self, ToldTable::Entities, place, generation);
                // A row that went is owed its retraction as such (`first_gone`).
                if !<T<F, P> as ToldState<P::Key>>::has(&faces, at)
                    || self
                        .told
                        .gone(self, ToldTable::Entities, place, generation)
                        .is_some()
                {
                    return None;
                }
                let handle = RawHandle::at(place, generation)?;
                let row = super::SubscriberHandle::from_bits(handle.to_bits())
                    .and_then(|row| self.subscriber(row))?;
                let kind = row.callback().kind();
                if told_entity(kind, row.stated.origin.get(), untold_entity(row)) {
                    return None;
                }
                let table = DeclaredTable::of_listener(kind);
                let named = DeclaredRow {
                    table,
                    row: handle.to_bits(),
                };
                Some((named, self.withdrawn_as(table, row)))
            })
    }

    /// What the retraction of the entity `row`, of `table`, which stands, tells a face.
    #[cfg(feature = "entity-change")]
    fn withdrawn_as<'t, X: OwedAs<'t>>(
        &'t self,
        table: DeclaredTable,
        row: &'t Subscriber<F, P>,
    ) -> Option<X> {
        #[cfg(any(
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "declare-token"
        ))]
        {
            let key = super::text(&row.key.key);
            let (_, names) = super::retraction_names::<P>(self.keyexprs(), &row.key);
            Some(X::entity_gone(
                declared_kind(table)?,
                row.id,
                names.map(|names| names.names(key)),
                Some(key),
            ))
        }
        #[cfg(not(any(
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "declare-token"
        )))]
        {
            let _ = (table, row);
            None
        }
    }

    /// A change withdrew an entity from the peers while its row stands (`ToldChange::Withdrawn`):
    /// each face that is up may be owed its retraction, which a write of what the face is owed
    /// finds before any declaration.
    #[cfg(feature = "entity-change")]
    pub fn owe_withdrawals(&mut self) {
        if Self::TOLD_KEPT {
            // The faces first: a mark made in a quiet spell would be let go of with it.
            let up = self.told.up();
            self.told.owe_faces(&up);
            self.told.withdrew();
        }
    }

    /// What the retraction `gone` tells a face.
    fn gone_as<'t, X: OwedAs<'t>>(gone: Gone<'t, P::Key>) -> Option<X> {
        match gone.table {
            DeclaredTable::Keyexprs => ExprId::try_from(gone.id).ok().map(X::keyexpr_gone),
            DeclaredTable::Interests | DeclaredTable::LivelinessSubscribers => {
                Some(X::interest_ends(gone.id))
            }
            #[cfg(any(
                feature = "declare-subscriber",
                feature = "declare-queryable",
                feature = "declare-token"
            ))]
            table => Some(X::entity_gone(
                declared_kind(table)?,
                gone.id,
                gone.facts.and_then(Retracting::names),
                gone.facts.map(Retracting::key),
            )),
            #[cfg(not(any(
                feature = "declare-subscriber",
                feature = "declare-queryable",
                feature = "declare-token"
            )))]
            _ => None,
        }
    }

    /// Hand `each` everything the peer of the face at `at` holds of the session, by the row it was
    /// told: the retraction of each row that went and of each entity withdrawn, which the face is
    /// owed still, then the declaration of each row that stands. What another speaker for the
    /// session goes on from on that face, which owes its peer the first and is not to tell it the
    /// second again.
    pub fn each_told_to<'t, X: OwedAs<'t>>(
        &'t self,
        at: usize,
        each: &mut dyn FnMut(DeclaredRow, X),
    ) {
        type T<F, P> = <F as RowCallbacks>::Told<<P as Storage>::Key>;
        let told = |table: ToldTable, place: usize, generation: u16| {
            <T<F, P> as ToldState<P::Key>>::has(&self.told.told(self, table, place, generation), at)
        };
        for (table, place) in self.told.debts().places() {
            let generation = self.told.generation(self, table, place);
            let Some(gone) = self
                .told
                .gone(self, table, place, generation)
                .filter(|_| told(table, place, generation))
            else {
                continue;
            };
            let Some(handle) = RawHandle::at(place, generation) else {
                continue;
            };
            let row = DeclaredRow {
                table: gone.table,
                row: handle.to_bits(),
            };
            if let Some(gone) = Self::gone_as(gone) {
                each(row, gone);
            }
        }
        #[cfg(feature = "entity-change")]
        for (row, gone) in self.withdrawn_from(at) {
            if let Some(gone) = gone {
                each(row, gone);
            }
        }
        let mut from = 0;
        let mut said = None;
        while let Some(row) = self.next_declared(
            &mut from,
            |_| true,
            Telling::AsMade,
            |table, handle| told(table, handle.place(), handle.generation()),
            &mut said,
        ) {
            if let Some(said) = said.take() {
                each(row, said);
            }
        }
    }

    /// What the declaration of the entity `row`, of `table`, tells a face.
    fn entity_as<'t, X: OwedAs<'t>>(
        &'t self,
        table: DeclaredTable,
        row: &'t Subscriber<F, P>,
        telling: Telling,
    ) -> Option<X> {
        if let Some(asks) = row.liveliness() {
            let key = asks.key();
            let form = self.wire_of(key);
            return Some(X::ask(asks.id(), key.as_str(), form, asks.history()));
        }
        #[cfg(not(any(
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "declare-token"
        )))]
        {
            let _ = (table, telling);
            None
        }
        #[cfg(any(
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "declare-token"
        ))]
        Some(X::entity(
            declared_kind(table)?,
            row.id,
            self.named(&row.key, telling),
            row.stated.complete.get(),
            row.stated.origin.get(),
        ))
    }

    /// What the retraction owed of the row `row` names, which went, says ([`Owed::Retraction`]).
    pub fn owed_retraction(&self, row: DeclaredRow) -> Option<Gone<'_, P::Key>> {
        let (table, place, generation) = told_slot(row)?;
        self.told.gone(self, table, place, generation)
    }

    /// The face at `at` took `owed` ([`Self::next_owed`]): a declaration is told to it, a
    /// retraction no more; the slot of a row that went goes once no face is owed its retraction.
    pub fn settle_owed(&mut self, at: usize, owed: Owed) {
        if !Self::TOLD_KEPT {
            return;
        }
        let (Owed::Retraction(row) | Owed::Declared(row)) = owed;
        let Some((table, place, generation)) = told_slot(row) else {
            return;
        };
        let (told, mut rows) = self.told_parts();
        match owed {
            Owed::Retraction(_) => {
                if !told.untell(&mut rows, table, place, generation, at) {
                    self.pay_debt(table, place, generation);
                }
            }
            Owed::Declared(_) => {
                told.tell(&mut rows, table, place, generation, at);
            }
        }
    }

    /// The declaration `row` names is held as told to no face, so whoever tells it next tells it
    /// to each: what a redeclaration of a row begins with. The caller tells it, or marks it owed
    /// ([`Self::owe_declared`]), before the tables are let go of.
    // Out of line: each declaring body calls it, and inlined there it costs each more than its
    // call.
    #[inline(never)]
    pub fn untell(&mut self, row: DeclaredRow) {
        if !Self::TOLD_KEPT {
            return;
        }
        if let Some((table, place, generation)) = told_slot(row) {
            let (told, mut rows) = self.told_parts();
            told.untell_all(&mut rows, table, place, generation);
            self.pay_debt(table, place, generation);
        }
    }

    /// The face at `at` holds nothing of the session's from here on: its link ended, or a new one
    /// came up, whose peer was told nothing, so it is owed every declaration that stands and no
    /// retraction.
    pub fn forget_told(&mut self, at: usize) {
        if !Self::TOLD_KEPT {
            return;
        }
        // One walk of the rows told: a slot is let go of as its row is found told to no face,
        // which reads no other row's told set.
        // A copy: each face taken out of a told set may take the row out of the rows named.
        let named = *self.told.named();
        for (table, place) in named.places() {
            let (told, mut rows) = self.told_parts();
            if let Some(generation) = told.untell_face(&mut rows, table, place, at) {
                self.pay_debt(table, place, generation);
            }
        }
        self.told.forget(at);
    }

    /// The entity `row` names went, its retraction owed to the faces it was told to: what that
    /// retraction says beside its id is what `facts` says, read off its row as it went. Dropped
    /// where the row is told to no face.
    pub fn name_retraction(&mut self, row: DeclaredRow, facts: Option<Retracting<P::Key>>) {
        if let Some((table, place, generation)) = told_slot(row) {
            let (told, mut rows) = self.told_parts();
            told.name_gone(&mut rows, table, place, generation, facts);
        }
    }

    /// The declaration `row` names is held as told to the faces of `faces` alone: what a
    /// declaration the peers are asked by later marks, so no writer tells it before then
    /// ([`Self::untell`]).
    pub fn tell_faces(&mut self, row: DeclaredRow, faces: FacesOf<F, P>) {
        if !Self::TOLD_KEPT {
            return;
        }
        if let Some((table, place, generation)) = told_slot(row) {
            let (told, mut rows) = self.told_parts();
            told.tell_faces(&mut rows, table, place, generation, faces);
        }
    }

    /// The row `row` names went: where it was told to a face, its slot, which it kept
    /// ([`keep_if_told`]), holds its retraction, under `id`, owed to those faces from here on, and
    /// counts under `quota`, the row's bound, until it is let go of. Called as the row goes, before
    /// anything else changes the tables.
    pub(super) fn owe_retraction(&mut self, row: DeclaredRow, id: EntityId, quota: Quota) {
        if !Self::TOLD_KEPT {
            return;
        }
        let Some((table, place, generation)) = told_slot(row) else {
            return;
        };
        let debt = Debt {
            table: row.table,
            id,
            facts: None,
        };
        let (told, mut rows) = self.told_parts();
        // Handed back where it was told to no face, whose slot is free already.
        let _ = told.went(&mut rows, table, place, generation, debt, quota);
    }

    /// How many slots of `table` are kept past rows that went counting under `quota`, each until
    /// every face its row was told to took the row's retraction.
    pub(super) fn kept_under(&self, table: ToldTable, quota: Quota) -> usize {
        if !Self::TOLD_KEPT {
            return 0;
        }
        self.told.kept(self, table, |counted| counted == quota)
    }

    /// Whether a row finds room in `table`, which is `full` or not: a full table whose slots
    /// are kept for retractions owed refuses it as waiting on them, one whose rows all stand as
    /// full.
    pub(super) fn table_room(&self, table: ToldTable, full: bool) -> Result<(), RegisterError> {
        if !full {
            return Ok(());
        }
        if Self::TOLD_KEPT && self.told.kept(self, table, |_| true) > 0 {
            return Err(RegisterError::RetractionsOwed);
        }
        Err(RegisterError::TableFull)
    }

    /// The row at `place` of `table`, of `generation`, is told to no face any more: where it went,
    /// its retraction is dropped and the slot that held it let go of. Nothing for a row that
    /// stands, whose slot none keeps.
    // Out of line: a forget calls it in its loop.
    #[inline(never)]
    fn pay_debt(&mut self, table: ToldTable, place: usize, generation: u16) {
        let (told, mut rows) = self.told_parts();
        if !told.take_gone(&mut rows, table, place, generation) {
            return;
        }
        if let Some(handle) = RawHandle::at(place, generation) {
            self.let_go_of_slot(table, handle);
        }
    }

    /// [`SlotMap::let_go_kept`] of `table`, where the tables keep the table.
    fn let_go_of_slot(&mut self, table: ToldTable, handle: RawHandle) {
        match table {
            ToldTable::Keyexprs => {
                let lend = self.keyexprs_lend();
                self.keyexprs.let_go_kept(lend, handle);
            }
            ToldTable::Entities => {
                let lend = self.subscribers_lend();
                self.subscribers.let_go_kept(lend, handle);
            }
            ToldTable::Filters => {
                let lend = self.write_filters_lend();
                let filters = <F::FilterPresence as Presence>::get_mut::<WriteFilters<F, P>>(
                    &mut self.write_filters,
                );
                if let Some(filters) = filters {
                    filters.let_go_kept(lend, handle);
                }
            }
        }
    }

    /// Drop every retraction owed, and let go of the slots that held them: the session's close ends
    /// what the peers hold.
    pub fn end_debts(&mut self) {
        if !Self::TOLD_KEPT {
            return;
        }
        for (table, place) in self.told.debts().places() {
            let generation = self.told.generation(self, table, place);
            // Told to no face from here on, as the row that takes the slot next is.
            let (told, mut rows) = self.told_parts();
            told.untell_all(&mut rows, table, place, generation);
            self.pay_debt(table, place, generation);
        }
    }
}

/// A control plane's form of what a face is told of what it is owed ([`SessionTables::next_owed`]),
/// made where the row is read of the parts of each kind's message, its texts borrowed from the
/// tables.
pub trait OwedAs<'t>: Sized {
    /// The key expression `key` declared as `id`.
    fn keyexpr(id: ExprId, key: &'t str) -> Self;

    /// A subscriber, a queryable or a token declared as `id`, taking the traffic of `origin`;
    /// `key` is `None` for a key the tables name no more, and `complete` whether a queryable
    /// answers for the whole of its key.
    #[cfg(any(
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token"
    ))]
    fn entity(
        kind: DeclaredKind,
        id: EntityId,
        key: Option<NamedKey<'t>>,
        complete: bool,
        origin: Locality,
    ) -> Self;

    /// A liveliness subscriber's Interest of `key`, which the wire names as `form`, with the tokens
    /// alive now when `history`.
    fn ask(id: EntityId, key: &'t str, form: WireForm<'t>, history: bool) -> Self;

    /// A write filter's asks of what it counts (`plane`): its Interest of the links (`links`),
    /// where it holds one, and its ask of the groups' members' declarations by the id and name it
    /// keeps for them (`groups`), where its reader hands it ([`SessionTables::declared_as`]).
    /// `None` for one that asks neither, which tells nothing.
    fn filter(
        plane: Plane,
        links: Option<FilterInterest<'t>>,
        groups: Option<FilterInterest<'t>>,
    ) -> Option<Self>;

    /// The key expression declaration of `id` is retracted.
    fn keyexpr_gone(id: ExprId) -> Self;

    /// An entity is retracted, with the declaration and the rest of the key its retraction names,
    /// and its key whole, where its row handed it.
    #[cfg(any(
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token"
    ))]
    fn entity_gone(
        kind: DeclaredKind,
        id: EntityId,
        names: Option<(ExprId, &'t str)>,
        key: Option<&'t str>,
    ) -> Self;

    /// The Interest of `id` ends: a write filter's or a liveliness subscriber's.
    fn interest_ends(id: EntityId) -> Self;
}

#[cfg(any(
    feature = "declare-subscriber",
    feature = "declare-queryable",
    feature = "declare-token"
))]
/// The kind an entity of the rows of `table` is told and retracted as: `None` for a table of no
/// entity a peer is told, and for a kind the build declares none of.
fn declared_kind(table: DeclaredTable) -> Option<DeclaredKind> {
    match table {
        #[cfg(feature = "declare-subscriber")]
        DeclaredTable::Subscribers => Some(DeclaredKind::Subscriber),
        #[cfg(all(feature = "declare-subscriber", feature = "declaration-aggregation"))]
        DeclaredTable::Aggregates => Some(DeclaredKind::Subscriber),
        #[cfg(feature = "declare-queryable")]
        DeclaredTable::Queryables => Some(DeclaredKind::Queryable),
        #[cfg(feature = "declare-token")]
        DeclaredTable::Tokens => Some(DeclaredKind::Token),
        _ => None,
    }
}

/// Whether an entity of `kind` taking what `origin` admits is told to the peers: a matching
/// listener never, a subscriber under an aggregate (`untold`) as the aggregate's row alone, and
/// one that takes the session's own traffic alone never, as upstream declares no such entity
/// (`vendor/zenoh-pico/src/net/primitives.c` @ `if (_z_locality_allows_remote(allowed_origin)) {`).
pub(super) fn told_entity(kind: ListenerKind, origin: Locality, untold: bool) -> bool {
    !matches!(kind, ListenerKind::Matching) && !untold && origin.allows_remote()
}

/// Whether the entity `row` is told as an aggregate's row and not as itself.
pub(super) fn untold_entity<Key, Cb>(row: &SubscriberRow<Key, Cb>) -> bool {
    #[cfg(feature = "declaration-aggregation")]
    return row.untold();
    #[cfg(not(feature = "declaration-aggregation"))]
    {
        let _ = row;
        false
    }
}

#[cfg(test)]
mod tests;
