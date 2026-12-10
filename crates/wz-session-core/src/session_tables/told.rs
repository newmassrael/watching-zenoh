// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the peer of each face holds of the session's declarations, kept beside the rows: the
//! state a writer reads to tell a face the difference between what stands and what it was told
//! (`docs/design/kept-room-and-owed-retractions.md`).
//!
//! Each row of the key expressions, of the one table of entities and of the write filters has a
//! set of the faces its peer holds it on (`told`), one bit per place of the engine's face table,
//! kept in a column of its table beside the rows and tagged with the generation of the row it is
//! of, so a row that takes a slot again starts told to no face. A face is owed a declaration where
//! its row stands, its links admit the face, and the face's bit is clear; it is owed a retraction
//! where the face's bit is set and the row stands no more. A row goes from its table at once, its
//! callback let go of and its slot free for the next, so what its retraction says is kept as a
//! debt in a bounded store of its own, with the faces still told, in the order the rows went. A
//! debt the store has no room for is not kept: the faces it was owed to are handed to the engine
//! ([`SessionTables::take_lost`]), which ends their links, so each comes up again told nothing.
//! The tables keep one set of the faces that may be owed anything (`owes`), which a writer clears
//! once it found a face owed nothing.
//!
//! A build that keeps none of this (`Untold`) has a state of no bytes, and every read of it finds
//! every face told nothing and owed nothing.

use core::marker::PhantomData;
use core::mem::MaybeUninit;

use crate::bounded::ZeroEmpty;
use crate::caps;
#[cfg(any(
    feature = "declare-subscriber",
    feature = "declare-queryable",
    feature = "declare-token"
))]
use crate::declare_form::{DeclaredKind, GroupDeclaration};
use crate::get_legs::{clear_bit, first_bit_from, owed_bit, set_bit};
#[cfg(any(
    feature = "declare-subscriber",
    feature = "declare-queryable",
    feature = "declare-token"
))]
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
use crate::link_restriction::FaceLink;
use crate::row_callback::ListenerKind;
use crate::slot_map::RawHandle;

use super::{
    DeclaredRow, DeclaredTable, FilterInterest, KeyexprHandle, KeyexprStage, Retracting,
    RowCallbacks, SessionTables, SubscriberRow, WireForm, FILTER_ROWS, SUBSCRIBER_ROWS,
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

/// What the tables keep of what each face's peer was told ([`FaceBits`]), and of the retractions
/// owed ([`Debt`]): of no bytes where the build keeps none ([`Untold`]), or a column of a told set
/// per row of each table and a bounded store of debts ([`ToldRows`]).
///
/// # Safety
/// A state of all zero bytes tells no face anything, owes nothing and holds no debt.
pub unsafe trait ToldState<K>: ZeroEmpty + Default {
    /// The set of faces a row is told to.
    type Faces: Copy + Default + core::fmt::Debug;

    /// Whether the build keeps anything: `false` leaves every read and write of it out.
    const KEPT: bool;

    /// The faces the row at `place` of `table`, of `generation`, is told to: none for a row of
    /// another generation, whose slot it took.
    fn told(&self, table: ToldTable, place: usize, generation: u16) -> Self::Faces;

    /// Whether the face at `at` is in `faces`.
    fn has(faces: &Self::Faces, at: usize) -> bool;

    /// Whether `faces` names no face.
    fn none(faces: &Self::Faces) -> bool;

    /// The row was told to the face at `at`.
    fn tell(&mut self, table: ToldTable, place: usize, generation: u16, at: usize);

    /// The row's retraction was told to the face at `at`: whether no face is told it any more.
    fn untell(&mut self, table: ToldTable, place: usize, generation: u16, at: usize) -> bool;

    /// Every face is told the row anew: no face holds it.
    fn untell_all(&mut self, table: ToldTable, place: usize, generation: u16);

    /// The faces the row is told to, taken out of its column as the row goes.
    fn take(&mut self, table: ToldTable, place: usize, generation: u16) -> Self::Faces;

    /// Whether the face at `at` may be owed anything.
    fn owes(&self, at: usize) -> bool;

    /// Every face may be owed something.
    fn owe_every(&mut self);

    /// The face at `at` is owed nothing.
    fn settled(&mut self, at: usize);

    /// The face at `at` holds nothing from now on: its link ended, or a new one came up, whose
    /// peer was told nothing. Debts no face is told any more stay for [`Self::take_paid`].
    fn forget(&mut self, at: usize);

    /// How many debts are held.
    fn debts(&self) -> usize;

    /// The debt at `index`, the oldest first, with the faces still owed it.
    fn debt(&self, index: usize) -> Option<(&Debt<K>, Self::Faces)>;

    /// Hold `debt`, owed to `faces`: handed back where the store is full.
    fn record(&mut self, debt: Debt<K>, faces: Self::Faces) -> Result<(), Debt<K>>;

    /// The face at `at` was told the debt at `index`.
    fn paid(&mut self, index: usize, at: usize);

    /// Take out the oldest debt no face is owed any more, for the caller to drop where the tables
    /// are held.
    fn take_paid(&mut self) -> Option<Debt<K>>;

    /// Take out the oldest debt, whoever is owed it: what the session's close drops.
    fn take_any(&mut self) -> Option<Debt<K>>;

    /// The faces of `faces` were owed a retraction the store had no room for.
    fn lose(&mut self, faces: Self::Faces);

    /// The faces owed a retraction the store had no room for, since the last take.
    fn take_lost(&mut self) -> Self::Faces;

    /// The row is told to the faces of `faces`, and to no other.
    fn tell_faces(&mut self, table: ToldTable, place: usize, generation: u16, faces: Self::Faces);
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

    const KEPT: bool = false;

    fn told(&self, _: ToldTable, _: usize, _: u16) -> FaceBits<0> {
        FaceBits::NONE
    }

    fn has(_: &FaceBits<0>, _: usize) -> bool {
        false
    }

    fn none(_: &FaceBits<0>) -> bool {
        true
    }

    fn tell(&mut self, _: ToldTable, _: usize, _: u16, _: usize) {}

    fn untell(&mut self, _: ToldTable, _: usize, _: u16, _: usize) -> bool {
        true
    }

    fn untell_all(&mut self, _: ToldTable, _: usize, _: u16) {}

    fn take(&mut self, _: ToldTable, _: usize, _: u16) -> FaceBits<0> {
        FaceBits::NONE
    }

    fn owes(&self, _: usize) -> bool {
        false
    }

    fn owe_every(&mut self) {}

    fn settled(&mut self, _: usize) {}

    fn forget(&mut self, _: usize) {}

    fn debts(&self) -> usize {
        0
    }

    fn debt(&self, _: usize) -> Option<(&Debt<K>, FaceBits<0>)> {
        None
    }

    fn record(&mut self, debt: Debt<K>, _: FaceBits<0>) -> Result<(), Debt<K>> {
        Err(debt)
    }

    fn paid(&mut self, _: usize, _: usize) {}

    fn take_paid(&mut self) -> Option<Debt<K>> {
        None
    }

    fn take_any(&mut self) -> Option<Debt<K>> {
        None
    }

    fn lose(&mut self, _: FaceBits<0>) {}

    fn take_lost(&mut self) -> FaceBits<0> {
        FaceBits::NONE
    }

    fn tell_faces(&mut self, _: ToldTable, _: usize, _: u16, _: FaceBits<0>) {}
}

/// The told set of one row, of the generation of the row it was written for.
#[derive(Clone, Copy)]
struct Told<const WORDS: usize> {
    generation: u16,
    faces: FaceBits<WORDS>,
}

impl<const WORDS: usize> Told<WORDS> {
    const NONE: Self = Self {
        generation: 0,
        faces: FaceBits::NONE,
    };
}

/// A debt held, with the faces still owed it.
struct Held<K, const WORDS: usize> {
    debt: Debt<K>,
    faces: FaceBits<WORDS>,
}

/// The told sets of a build that keeps them: a column per table, at the build's bound of its rows,
/// a set of `WORDS` words per row, and a store of at most `DEBTS` debts.
pub struct ToldRows<K, const WORDS: usize, const DEBTS: usize> {
    keyexprs: [Told<WORDS>; caps::MAX_DECLARED_KEYEXPRS],
    entities: [Told<WORDS>; SUBSCRIBER_ROWS],
    filters: [Told<WORDS>; FILTER_ROWS],
    owes: FaceBits<WORDS>,
    /// The faces owed a retraction the store had no room for.
    lost: FaceBits<WORDS>,
    /// The debts, the oldest first; the first `held` are written.
    debts: [MaybeUninit<Held<K, WORDS>>; DEBTS],
    held: usize,
}

impl<K, const WORDS: usize, const DEBTS: usize> Default for ToldRows<K, WORDS, DEBTS> {
    fn default() -> Self {
        Self {
            keyexprs: [Told::NONE; caps::MAX_DECLARED_KEYEXPRS],
            entities: [Told::NONE; SUBSCRIBER_ROWS],
            filters: [Told::NONE; FILTER_ROWS],
            owes: FaceBits::NONE,
            lost: FaceBits::NONE,
            debts: [const { MaybeUninit::uninit() }; DEBTS],
            held: 0,
        }
    }
}

// SAFETY: at all zero bytes every told set is of generation 0 and names no face, no face is owed,
// and no debt is held, the debts' rows being `MaybeUninit`.
unsafe impl<K, const WORDS: usize, const DEBTS: usize> ZeroEmpty for ToldRows<K, WORDS, DEBTS> {}

impl<K, const WORDS: usize, const DEBTS: usize> Drop for ToldRows<K, WORDS, DEBTS> {
    fn drop(&mut self) {
        while self.take_any().is_some() {}
    }
}

impl<K, const WORDS: usize, const DEBTS: usize> ToldRows<K, WORDS, DEBTS> {
    /// The column of `table`.
    fn column(&self, table: ToldTable) -> &[Told<WORDS>] {
        match table {
            ToldTable::Keyexprs => &self.keyexprs,
            ToldTable::Entities => &self.entities,
            ToldTable::Filters => &self.filters,
        }
    }

    /// The column of `table`, to change.
    fn column_mut(&mut self, table: ToldTable) -> &mut [Told<WORDS>] {
        match table {
            ToldTable::Keyexprs => &mut self.keyexprs,
            ToldTable::Entities => &mut self.entities,
            ToldTable::Filters => &mut self.filters,
        }
    }

    /// The told set of the row at `place`, written for `generation` from here on: a set of
    /// another generation is of a row that went, and names no face.
    fn entry(
        &mut self,
        table: ToldTable,
        place: usize,
        generation: u16,
    ) -> Option<&mut FaceBits<WORDS>> {
        let told = self.column_mut(table).get_mut(place)?;
        if told.generation != generation {
            *told = Told {
                generation,
                faces: FaceBits::NONE,
            };
        }
        Some(&mut told.faces)
    }

    /// The debt held at `index`.
    fn held_at(&self, index: usize) -> Option<&Held<K, WORDS>> {
        let held = self.debts.get(index).filter(|_| index < self.held)?;
        // SAFETY: every debt before `held` was written by `record` and is moved, never copied.
        Some(unsafe { held.assume_init_ref() })
    }

    /// Take the debt at `index` out, the later ones moved down over it.
    fn remove(&mut self, index: usize) -> Option<Debt<K>> {
        if index >= self.held {
            return None;
        }
        let place = self.debts.get_mut(index)?;
        // SAFETY: a debt before `held` is written; it is read out once, and its place written over
        // by the move below, or left past `held`.
        let taken = unsafe { place.assume_init_read() };
        let last = self.held.saturating_sub(1);
        if let Some(rest) = self.debts.get_mut(index..=last) {
            rest.rotate_left(1);
        }
        self.held = last;
        Some(taken.debt)
    }
}

// SAFETY: as `ZeroEmpty`'s, the zero state tells, owes and holds nothing.
unsafe impl<K, const WORDS: usize, const DEBTS: usize> ToldState<K> for ToldRows<K, WORDS, DEBTS> {
    type Faces = FaceBits<WORDS>;

    const KEPT: bool = WORDS > 0;

    fn told(&self, table: ToldTable, place: usize, generation: u16) -> FaceBits<WORDS> {
        self.column(table)
            .get(place)
            .filter(|told| told.generation == generation)
            .map_or(FaceBits::NONE, |told| told.faces)
    }

    fn has(faces: &FaceBits<WORDS>, at: usize) -> bool {
        faces.has(at)
    }

    fn none(faces: &FaceBits<WORDS>) -> bool {
        faces.is_empty()
    }

    fn tell(&mut self, table: ToldTable, place: usize, generation: u16, at: usize) {
        if let Some(faces) = self.entry(table, place, generation) {
            faces.set(at);
        }
    }

    fn untell(&mut self, table: ToldTable, place: usize, generation: u16, at: usize) -> bool {
        self.entry(table, place, generation).is_none_or(|faces| {
            faces.clear(at);
            faces.is_empty()
        })
    }

    fn untell_all(&mut self, table: ToldTable, place: usize, generation: u16) {
        if let Some(faces) = self.entry(table, place, generation) {
            *faces = FaceBits::NONE;
        }
    }

    fn take(&mut self, table: ToldTable, place: usize, generation: u16) -> FaceBits<WORDS> {
        let told = self.told(table, place, generation);
        self.untell_all(table, place, generation);
        told
    }

    fn owes(&self, at: usize) -> bool {
        self.owes.has(at)
    }

    fn owe_every(&mut self) {
        self.owes = FaceBits::EVERY;
    }

    fn settled(&mut self, at: usize) {
        self.owes.clear(at);
    }

    fn forget(&mut self, at: usize) {
        for told in self
            .keyexprs
            .iter_mut()
            .chain(self.entities.iter_mut())
            .chain(self.filters.iter_mut())
        {
            told.faces.clear(at);
        }
        let held = self.held;
        for place in self.debts.iter_mut().take(held) {
            // SAFETY: the first `held` debts are written.
            unsafe { place.assume_init_mut() }.faces.clear(at);
        }
        self.owes.set(at);
    }

    fn debts(&self) -> usize {
        self.held
    }

    fn debt(&self, index: usize) -> Option<(&Debt<K>, FaceBits<WORDS>)> {
        self.held_at(index).map(|held| (&held.debt, held.faces))
    }

    fn record(&mut self, debt: Debt<K>, faces: FaceBits<WORDS>) -> Result<(), Debt<K>> {
        let Some(place) = self.debts.get_mut(self.held) else {
            return Err(debt);
        };
        place.write(Held { debt, faces });
        self.held = self.held.saturating_add(1);
        self.owes.join(&faces);
        Ok(())
    }

    fn paid(&mut self, index: usize, at: usize) {
        if index < self.held {
            if let Some(place) = self.debts.get_mut(index) {
                // SAFETY: a debt before `held` is written.
                unsafe { place.assume_init_mut() }.faces.clear(at);
            }
        }
    }

    fn take_paid(&mut self) -> Option<Debt<K>> {
        let index = (0..self.held).find(|&index| {
            self.held_at(index)
                .is_some_and(|held| held.faces.is_empty())
        })?;
        self.remove(index)
    }

    fn take_any(&mut self) -> Option<Debt<K>> {
        self.remove(0)
    }

    fn lose(&mut self, faces: FaceBits<WORDS>) {
        self.lost.join(&faces);
    }

    fn take_lost(&mut self) -> FaceBits<WORDS> {
        core::mem::take(&mut self.lost)
    }

    fn tell_faces(
        &mut self,
        table: ToldTable,
        place: usize,
        generation: u16,
        faces: FaceBits<WORDS>,
    ) {
        if let Some(told) = self.entry(table, place, generation) {
            *told = faces;
        }
    }
}

/// What a face is owed next ([`SessionTables::next_owed`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owed {
    /// The retraction held as the debt at this index ([`SessionTables::owed_debt`]).
    Debt(usize),
    /// The declaration this row holds.
    Declared(DeclaredRow),
}

/// The faces a row of the tables of `F` and `P` is told to.
pub type FacesOf<F, P> =
    <<F as RowCallbacks>::Told<<P as Storage>::Key> as ToldState<<P as Storage>::Key>>::Faces;

/// The place and the generation of the row `row` names.
fn slot_of(row: NonZeroU32) -> Option<(usize, u16)> {
    let handle = RawHandle::from_bits(row)?;
    Some((handle.place(), handle.generation()))
}

impl<F: RowCallbacks, P: Storage> SessionTables<F, P> {
    /// Whether these tables keep what each face was told ([`ToldState::KEPT`]).
    pub const TOLD_KEPT: bool = <F::Told<P::Key> as ToldState<P::Key>>::KEPT;

    /// Whether the face at `at` may be owed anything: set as the declarations change
    /// ([`Self::owe_every`]), cleared by a walk that finds the face owed nothing
    /// ([`Self::owes_nothing`]).
    pub fn owes_face(&self, at: usize) -> bool {
        self.told.owes(at)
    }

    /// Every face may be owed something: what a change of the declarations marks.
    pub fn owe_every(&mut self) {
        self.told.owe_every();
    }

    /// The face at `at` was found owed nothing ([`Self::next_owed`]).
    pub fn owes_nothing(&mut self, at: usize) {
        self.told.settled(at);
    }

    /// The faces the row `row` names is told to.
    pub fn told_to(&self, row: DeclaredRow) -> FacesOf<F, P> {
        match (ToldTable::of(row.table), slot_of(row.row)) {
            (Some(table), Some((place, generation))) => self.told.told(table, place, generation),
            _ => Default::default(),
        }
    }

    /// What the face at `at`, whose link is `link`, is owed first, in the order a writer tells it:
    /// the retractions before the declarations, so an id is retracted before a declaration takes
    /// another; the retractions in the order the rows went, so an entity's goes before that of the
    /// key expression its key was named by, which its going let go of; then the declarations in the
    /// replay's order, the key expressions first, since
    /// an entity or an Interest may name one, then the entities, then the write filters' Interests.
    /// A declaration is owed where its row stands, its links admit the face and the face was not
    /// told it; `None` where the face is owed nothing.
    pub fn next_owed(&self, at: usize, link: FaceLink) -> Option<Owed> {
        type T<F, P> = <F as RowCallbacks>::Told<<P as Storage>::Key>;
        let has = |faces: &FacesOf<F, P>| <T<F, P> as ToldState<P::Key>>::has(faces, at);
        if !Self::TOLD_KEPT {
            return None;
        }
        if let Some(index) = (0..self.told.debts())
            .find(|&index| self.told.debt(index).is_some_and(|(_, faces)| has(&faces)))
        {
            return Some(Owed::Debt(index));
        }
        let told = |table: ToldTable, handle: RawHandle| {
            has(&self.told.told(table, handle.place(), handle.generation()))
        };
        if let Some((handle, _)) = self.keyexpr_rows().find(|(handle, row)| {
            matches!(row.stage, KeyexprStage::OnWire | KeyexprStage::Retired)
                && row.links().admits(link)
                && !told(ToldTable::Keyexprs, handle.erase())
        }) {
            return Some(Owed::Declared(DeclaredRow::of(handle)));
        }
        if let Some((handle, row)) = self.entity_rows().find(|(handle, row)| {
            told_entity(row.callback().kind(), untold_entity(row))
                && row.links.admits(link)
                && !told(ToldTable::Entities, handle.erase())
        }) {
            return Some(Owed::Declared(DeclaredRow {
                table: DeclaredTable::of_listener(row.callback().kind()),
                row: handle.to_bits(),
            }));
        }
        let filters = self.kept_write_filters()?;
        filters
            .iter()
            .find(|(handle, row)| {
                row.interest().is_some()
                    && row.links().admits(link)
                    && !told(ToldTable::Filters, handle.erase())
            })
            .map(|(handle, _)| Owed::Declared(DeclaredRow::of(handle)))
    }

    /// The debt at `index` ([`Owed::Debt`]).
    pub fn owed_debt(&self, index: usize) -> Option<&Debt<P::Key>> {
        self.told.debt(index).map(|(debt, _)| debt)
    }

    /// The face at `at` took `owed` ([`Self::next_owed`]): a declaration is told to it, a
    /// retraction no more; a debt or a key expression's row no face is owed any more goes.
    pub fn settle_owed(&mut self, at: usize, owed: Owed) {
        match owed {
            Owed::Debt(index) => self.told.paid(index, at),
            Owed::Declared(row) => {
                if let (Some(table), Some((place, generation))) =
                    (ToldTable::of(row.table), slot_of(row.row))
                {
                    self.told.tell(table, place, generation, at);
                }
            }
        }
        self.drop_paid();
    }

    /// Every face is to be told the declaration `row` names again, as a face whose peer holds
    /// none of it: what a redeclaration of a row marks.
    pub fn tell_again(&mut self, row: DeclaredRow) {
        if let (Some(table), Some((place, generation))) =
            (ToldTable::of(row.table), slot_of(row.row))
        {
            self.told.untell_all(table, place, generation);
            self.told.owe_every();
        }
    }

    /// The face at `at` holds nothing of the session's from here on: its link ended, or a new one
    /// came up, whose peer was told nothing, so it is owed every declaration that stands and no
    /// retraction.
    pub fn forget_told(&mut self, at: usize) {
        if !Self::TOLD_KEPT {
            return;
        }
        self.told.forget(at);
        self.drop_paid();
    }

    /// The row `row` names went from its table, its retraction saying what `id` and `facts`
    /// say: owed to the faces the row was told to, as a debt, and owed to none where it was told to
    /// none. Called as the row goes, before any row takes its slot. Where the store of debts is full
    /// the debt is not kept, and the faces it was owed to are lost ([`Self::take_lost`]).
    pub fn owe_retraction(
        &mut self,
        row: DeclaredRow,
        id: EntityId,
        facts: Option<Retracting<P::Key>>,
    ) {
        let (Some(table), Some((place, generation))) = (ToldTable::of(row.table), slot_of(row.row))
        else {
            return;
        };
        let faces = self.told.take(table, place, generation);
        if <F::Told<P::Key> as ToldState<P::Key>>::none(&faces) {
            return;
        }
        let debt = Debt {
            table: row.table,
            id,
            facts,
        };
        if self.told.record(debt, faces).is_err() {
            self.told.lose(faces);
        }
    }

    /// The key expression declaration `gone` went ([`Self::let_go_of_keyexpr`]): its retraction
    /// is owed to the faces it was told to ([`Self::owe_retraction`]).
    pub fn owe_keyexpr_retraction(&mut self, gone: &super::KeyexprGone) {
        self.owe_retraction(DeclaredRow::of(gone.handle), EntityId::from(gone.id), None);
    }

    /// The faces owed a retraction the store of debts had no room for, since the last take: their
    /// links are to end, so each comes up again told nothing and is owed what stands.
    pub fn take_lost(&mut self) -> FacesOf<F, P> {
        self.told.take_lost()
    }

    /// The declaration `row` names is held as told to the faces of `faces` alone: what a
    /// declaration the peers are asked by later marks, so no writer tells it before then
    /// ([`Self::tell_again`]).
    pub fn tell_faces(&mut self, row: DeclaredRow, faces: FacesOf<F, P>) {
        if let (Some(table), Some((place, generation))) =
            (ToldTable::of(row.table), slot_of(row.row))
        {
            self.told.tell_faces(table, place, generation, faces);
        }
    }

    /// The face at `at` holds every liveliness subscriber's ask: what a link whose peer is asked
    /// nothing of them as it comes up is held to hold, as the session's dialect says
    /// (`WireDialect::asks_each_new_link`), so no writer asks it what it was never to be asked.
    pub fn tell_asks(&mut self, at: usize) {
        if !Self::TOLD_KEPT {
            return;
        }
        type T<F, P> = <F as RowCallbacks>::Told<<P as Storage>::Key>;
        loop {
            let untold = self.entity_rows().find(|(handle, row)| {
                let handle = handle.erase();
                row.callback().kind() == ListenerKind::Tokens
                    && !<T<F, P> as ToldState<P::Key>>::has(
                        &self
                            .told
                            .told(ToldTable::Entities, handle.place(), handle.generation()),
                        at,
                    )
            });
            let Some((handle, _)) = untold else {
                return;
            };
            let handle = handle.erase();
            self.told
                .tell(ToldTable::Entities, handle.place(), handle.generation(), at);
        }
    }

    /// Drop the debts no face is owed any more, where the tables are held.
    fn drop_paid(&mut self) {
        while self.told.take_paid().is_some() {}
    }

    /// Drop every debt, whoever is owed it: the session's close ends what the peers hold.
    pub fn end_debts(&mut self) {
        while self.told.take_any().is_some() {}
    }
}

/// What a face is told of what it is owed ([`SessionTables::owed_change`]), its texts borrowed
/// from the tables: the parts of each kind's message, which the control plane makes its change of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OwedChange<'t> {
    /// A key expression declared as this id.
    Keyexpr {
        /// The id.
        id: ExprId,
        /// The key.
        key: &'t str,
    },
    /// A subscriber, a queryable or a token; `key` is `None` for a key the tables name no more.
    #[cfg(any(
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token"
    ))]
    Entity {
        /// Its kind.
        kind: DeclaredKind,
        /// Its id.
        id: EntityId,
        /// Its key, with the form the wire names it by.
        key: Option<NamedKey<'t>>,
        /// Whether a queryable answers for the whole of its key.
        complete: bool,
        /// The traffic it takes.
        origin: Locality,
    },
    /// A liveliness subscriber's Interest.
    Ask {
        /// Its id.
        id: EntityId,
        /// Its key.
        key: &'t str,
        /// The form the wire names the key by.
        form: WireForm<'t>,
        /// Whether it asks for the tokens alive now.
        history: bool,
    },
    /// A write filter's Interest.
    Interest(FilterInterest<'t>),
    /// The key expression declaration of this id is retracted.
    KeyexprGone(ExprId),
    /// An entity is retracted, with the declaration and the rest of the key its retraction names,
    /// and its key whole.
    #[cfg(any(
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token"
    ))]
    EntityGone {
        /// Its kind.
        kind: DeclaredKind,
        /// Its id.
        id: EntityId,
        /// The declaration and the rest of the key its retraction names.
        names: Option<(ExprId, &'t str)>,
        /// Its key whole, where its row handed it.
        key: Option<&'t str>,
    },
    /// The Interest of this id ends: a write filter's or a liveliness subscriber's.
    InterestEnds(EntityId),
}

impl<F: RowCallbacks, P: Storage> SessionTables<F, P> {
    /// What `owed` tells a face ([`Self::next_owed`]): `None` for a row that stands no more, or of a
    /// kind the build declares to no peer, which the face takes as told.
    pub fn owed_change(&self, owed: Owed) -> Option<OwedChange<'_>> {
        match owed {
            Owed::Debt(index) => {
                let debt = self.owed_debt(index)?;
                if debt.table == DeclaredTable::Keyexprs {
                    return ExprId::try_from(debt.id).ok().map(OwedChange::KeyexprGone);
                }
                if matches!(
                    debt.table,
                    DeclaredTable::Interests | DeclaredTable::LivelinessSubscribers
                ) {
                    return Some(OwedChange::InterestEnds(debt.id));
                }
                Self::entity_gone(debt)
            }
            Owed::Declared(row) => self.declared_change(row),
        }
    }

    /// What the declaration `row` names tells a face.
    fn declared_change(&self, row: DeclaredRow) -> Option<OwedChange<'_>> {
        match row.table {
            DeclaredTable::Keyexprs => {
                let row = self.keyexpr(KeyexprHandle::from_bits(row.row)?)?;
                Some(OwedChange::Keyexpr {
                    id: row.id(),
                    key: row.key(),
                })
            }
            DeclaredTable::Interests => self
                .kept_write_filter(row.handle()?)?
                .interest()
                .map(OwedChange::Interest),
            DeclaredTable::LivelinessSubscribers => {
                let found = self
                    .subscriber(super::SubscriberHandle::from_bits(row.row)?)?
                    .liveliness()?;
                Some(OwedChange::Ask {
                    id: found.id(),
                    key: found.key().as_str(),
                    form: self.wire_of(found.key()),
                    history: found.history(),
                })
            }
            _ => self.entity_change(row),
        }
    }

    /// What the retraction `debt` of an entity tells a face.
    fn entity_gone(debt: &Debt<P::Key>) -> Option<OwedChange<'_>> {
        #[cfg(any(
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "declare-token"
        ))]
        return Some(OwedChange::EntityGone {
            kind: declared_kind(debt.table)?,
            id: debt.id,
            names: debt.facts.as_ref().and_then(Retracting::names),
            key: debt.facts.as_ref().map(Retracting::key),
        });
        #[cfg(not(any(
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "declare-token"
        )))]
        {
            let _ = debt;
            None
        }
    }

    /// What the entity `row` names tells a face.
    fn entity_change(&self, row: DeclaredRow) -> Option<OwedChange<'_>> {
        #[cfg(not(any(
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "declare-token"
        )))]
        {
            let _ = row;
            None
        }
        #[cfg(any(
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "declare-token"
        ))]
        {
            let found = self.declaration_of(row)?;
            let (kind, complete) = match found.what {
                GroupDeclaration::Subscriber => (declared_kind(DeclaredTable::Subscribers)?, false),
                GroupDeclaration::Queryable { complete } => {
                    (declared_kind(DeclaredTable::Queryables)?, complete)
                }
                GroupDeclaration::Token => (declared_kind(DeclaredTable::Tokens)?, false),
            };
            Some(OwedChange::Entity {
                kind,
                id: found.id,
                key: self.named(found.key),
                complete,
                origin: found.origin,
            })
        }
    }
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

/// Whether an entity of `kind` is told to the peers: a matching listener never, and a subscriber
/// under an aggregate (`untold`) as the aggregate's row alone.
fn told_entity(kind: ListenerKind, untold: bool) -> bool {
    !matches!(kind, ListenerKind::Matching) && !untold
}

/// Whether the entity `row` is told as an aggregate's row and not as itself.
fn untold_entity<Key, Cb>(row: &SubscriberRow<Key, Cb>) -> bool {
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
