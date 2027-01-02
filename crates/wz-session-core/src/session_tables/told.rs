// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the peer of each face holds of the session's declarations, kept beside the rows: the
//! state a writer reads to tell a face the difference between what stands and what it was told
//! (`docs/design/kept-room-and-owed-retractions.md`).
//!
//! Each row of the key expressions, of the one table of entities and of the write filters keeps the
//! set of the faces its peer holds it on ([`RowTold`]), one bit per place of the engine's face
//! table, in bytes its other fields leave between them. A face is owed a declaration where its row
//! stands, its links admit the face, and the face's bit is clear; it is owed a retraction where the
//! face's bit is set and the row stands no more. A row told to a face stays in its slot as it goes
//! (`owe_if_told`): it leaves every lookup, its callback let go of, but a pin holds it retired, so
//! its set names the faces its retraction is owed to and what that retraction says is read off the
//! row itself, until every one of them took it and the pin is given back. So the retractions owed
//! are as many as the tables' rows at most, they take no room of their own, and a table whose slots
//! wait on them refuses the next row as a full table does. The tables keep one
//! set of the faces that may be owed anything (`owes`), which a writer clears once it found a face
//! owed nothing, and one span of the places that may hold a row owed (`owed`): widened to a
//! row's place as it is declared or told again, to every place as a face is forgotten, and let go
//! of as the declarations change while no face may be owed anything. A writer's walk of the rows
//! starts each step in that span and ends at its end.
//!
//! A build that keeps none of this (`Untold`) has a state of no bytes, and every read of it finds
//! every face told nothing and owed nothing; without the feature `told-rows`, which every build that
//! keeps it names, a row has no byte for it either.

use core::cell::Cell;
#[cfg(feature = "told-rows")]
use core::ops::Range;
#[cfg(feature = "told-rows")]
use core::ptr::NonNull;

use crate::bounded::ZeroEmpty;
use crate::caps;
use crate::declare_form::DeclaredKind;
use crate::get_legs::{first_bit_from, owed_bit, write_bit};
use crate::locality::Locality;
use crate::named_key::KeyShape;
use crate::named_key::NamedKey;
use crate::wire_id::{EntityId, ExprId};

use crate::bounded::Storage;
use crate::link_restriction::{FaceLink, RowLinks};
use crate::registry_error::RegisterError;
use crate::row_callback::{ListenerKind, RowCallback};
#[cfg(feature = "shared-key-ids")]
use crate::shared_key_ids::KeysTold;
use crate::slot_map::{Entry, Handle, RawHandle};

use super::{
    DeclaredRow, DeclaredTable, FilterInterest, OfMatch, Plane, Presence, RowCallbacks,
    SessionTables, Subscriber, WireForm, WriteFilters, FILTER_ROWS, SUBSCRIBER_ROWS,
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
        write_bit(&mut self.0, at, true) || self.has(at)
    }

    /// Take place `at` out: whether it was in the set.
    pub fn clear(&mut self, at: usize) -> bool {
        write_bit(&mut self.0, at, false)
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

/// The faces a row is told to, as its own facts say: the links it is told on, and whether every
/// node holds it already.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToldOn {
    links: RowLinks,
    /// Of a key expression's declaration, whether the dictionary every node holds names the key
    /// under the id it is declared by; `None` for any other declaration.
    #[cfg(feature = "shared-key-ids")]
    of_key: Option<bool>,
}

impl From<RowLinks> for ToldOn {
    fn from(links: RowLinks) -> Self {
        Self {
            links,
            #[cfg(feature = "shared-key-ids")]
            of_key: None,
        }
    }
}

impl ToldOn {
    /// The same, of a key expression's declaration, `in_dictionary` whether every node holds it
    /// under the id it is declared by.
    #[cfg(feature = "shared-key-ids")]
    pub(super) const fn of_key(self, in_dictionary: bool) -> Self {
        Self {
            of_key: Some(in_dictionary),
            ..self
        }
    }

    /// The links it is told on.
    pub const fn links(self) -> RowLinks {
        self.links
    }

    /// Whether every node holds it already, so a face may be told nothing of it whatever its link.
    pub const fn held_by_all(self) -> bool {
        #[cfg(feature = "shared-key-ids")]
        {
            matches!(self.of_key, Some(true))
        }
        #[cfg(not(feature = "shared-key-ids"))]
        {
            false
        }
    }
}

/// A face as a row is asked whether it is told to it ([`Self::hears`]): the one answer for a
/// declaration, its retraction and what the face is owed, so a face told nothing of a row is owed
/// nothing of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToldFace {
    link: FaceLink,
    /// Which of the session's keys its peer is told (`SessionLinkActions::keys_told`).
    #[cfg(feature = "shared-key-ids")]
    keys: KeysTold,
}

impl ToldFace {
    /// The face of the link `link`, which names keys by what its peer is told.
    pub const fn of(link: FaceLink) -> Self {
        Self {
            link,
            #[cfg(feature = "shared-key-ids")]
            keys: KeysTold::Every,
        }
    }

    /// The same face, its peer told the keys `keys` says.
    #[cfg(feature = "shared-key-ids")]
    pub const fn told(self, keys: KeysTold) -> Self {
        Self { keys, ..self }
    }

    /// Whether the face is told a row told on `on`: its links admit the face, and the face's peer
    /// does not hold it already and reads it.
    #[inline(always)]
    pub const fn hears(self, on: ToldOn) -> bool {
        #[cfg(feature = "shared-key-ids")]
        if let Some(in_dictionary) = on.of_key {
            if !self.keys.tells(in_dictionary) {
                return false;
            }
        }
        on.links.admits(self.link)
    }
}

/// The most faces a row keeps a place for in its told set: every place of the face table of an engine
/// that holds faces besides its dial (`wz_many_faces`), those of its groups among them, and the
/// places one word names where it holds none.
pub const ROW_FACES: usize = {
    let groups = if cfg!(feature = "told-group-faces") {
        caps::MAX_TASKS
    } else {
        1
    };
    if cfg!(wz_many_faces) {
        1 + caps::MAX_FACES + groups
    } else {
        u16::BITS as usize
    }
};

/// The bit of place `at` in the byte of a set of the faces that holds it: a shift of a byte counts the
/// places of one, the rest of `at` past them having named the byte.
const fn place_bit(at: usize) -> u8 {
    1u8.wrapping_shl(at as u32)
}

/// A set of the places of the engine's face table, a bit for each, handed on by value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FaceMarks([u8; ROW_FACES.div_ceil(u8::BITS as usize)]);

impl FaceMarks {
    /// No face.
    pub const NONE: Self = Self([0; ROW_FACES.div_ceil(u8::BITS as usize)]);

    /// Whether the set holds the face at `at`.
    pub fn has(&self, at: usize) -> bool {
        self.0
            .get(at / 8)
            .is_some_and(|byte| byte & place_bit(at) != 0)
    }

    /// This set with the face at `at` in it where `held`, and without it otherwise. A place past the
    /// set's is in none.
    pub(super) fn marked(mut self, at: usize, held: bool) -> Self {
        if let Some(byte) = self.0.get_mut(at / 8) {
            *byte = if held {
                *byte | place_bit(at)
            } else {
                *byte & !place_bit(at)
            };
        }
        self
    }

    /// The faces of either set.
    #[cfg(all(feature = "declaration-aggregation", feature = "keyexpr-includes"))]
    pub(super) fn joined(mut self, other: Self) -> Self {
        for (byte, more) in self.0.iter_mut().zip(other.0) {
            *byte |= more;
        }
        self
    }
}

/// What says that a face's peer told all it holds of what a write filter counts
/// ([`SessionTables::told_all`]): until then what the peer did not declare is not known to be absent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToldAll {
    /// The end of the peer's answer to the Interest the filter is told by, heard over the faces named,
    /// or of its initial declarations.
    Answered(FaceMarks),
    /// The end of the peer's initial declarations: the filter asks it nothing.
    Initial,
}

/// The bytes a row counts its going in, before those of its faces.
const GOING_BYTES: usize = u32::BITS.div_ceil(u8::BITS) as usize;

/// The bytes of a [`RowTold`]: none in a build that keeps no told set (`told-rows`).
const ROW_BYTES: usize = if cfg!(feature = "told-rows") {
    GOING_BYTES + ROW_FACES.div_ceil(u8::BITS as usize)
} else {
    0
};

/// What a row of the tables keeps of its telling, in single bytes, which lie between a row's other
/// fields where a word would widen it: its going, and the faces its peers hold it on, a bit for each
/// place of the engine's face table. Of no byte in a build that keeps no told set.
///
/// The going is `0` while the row stands, and else the count it was given as it went, which orders
/// the retractions owed in the order the rows went.
///
/// Written through the shared row: the tables' borrow orders every access, and a holder of a key
/// expression's slot by its address reads none of it.
#[derive(Debug)]
pub struct RowTold([Cell<u8>; ROW_BYTES]);

impl Default for RowTold {
    fn default() -> Self {
        Self([const { Cell::new(0) }; ROW_BYTES])
    }
}

impl RowTold {
    /// The bits of the going that count it.
    const WENT: u32 = u32::MAX >> 1;

    /// The bit of the going of a row the session's close keeps for its key.
    #[cfg(feature = "carries-zenoh-session-rules")]
    const KEPT: u32 = !Self::WENT;

    /// The bytes of its faces.
    fn faces(&self) -> &[Cell<u8>] {
        self.0.get(GOING_BYTES..).unwrap_or(&[])
    }

    /// The byte and the bit of place `at`.
    fn bit(&self, at: usize) -> Option<(&Cell<u8>, u8)> {
        let byte = self.faces().get(at / 8)?;
        Some((byte, place_bit(at)))
    }

    /// Whether the face at `at` was told the row.
    pub(super) fn has(&self, at: usize) -> bool {
        self.bit(at)
            .is_some_and(|(byte, bit)| byte.get() & bit != 0)
    }

    /// The face at `at` was told the row, where `told`, or its retraction.
    pub(super) fn mark(&self, at: usize, told: bool) {
        if let Some((byte, bit)) = self.bit(at) {
            byte.set(if told {
                byte.get() | bit
            } else {
                byte.get() & !bit
            });
        }
    }

    /// Whether no face was told the row.
    pub(super) fn none(&self) -> bool {
        self.faces().iter().all(|byte| byte.get() == 0)
    }

    /// What a write of its faces left.
    fn left(&self) -> Left {
        if !self.none() {
            Left::Told
        } else if self.went() == 0 {
            Left::Untold
        } else {
            Left::Paid
        }
    }

    /// The bytes of its going.
    fn going_bytes(&self) -> Option<&[Cell<u8>; GOING_BYTES]> {
        self.0.first_chunk()
    }

    /// Its going's word.
    fn going(&self) -> u32 {
        self.going_bytes().map_or(0, |bytes| {
            u32::from_le_bytes(bytes.each_ref().map(Cell::get))
        })
    }

    /// Write its going's word.
    #[cfg(any(feature = "carries-zenoh-session-rules", feature = "told-rows"))]
    fn set_going(&self, going: u32) {
        for (byte, value) in self
            .going_bytes()
            .into_iter()
            .flatten()
            .zip(going.to_le_bytes())
        {
            byte.set(value);
        }
    }

    /// The count its going was given while a face is owed its retraction, and `0` otherwise.
    pub(super) fn went(&self) -> u32 {
        self.going() & Self::WENT
    }

    /// The row went as the `went`th, or, with `0`, owes its retraction no more.
    #[cfg(feature = "told-rows")]
    fn goes(&self, went: u32) {
        self.set_going((self.going() & !Self::WENT) | went);
    }

    /// The session's close keeps the row for its key, or keeps it no more.
    #[cfg(feature = "carries-zenoh-session-rules")]
    pub(super) fn keep_closed(&self, kept: bool) {
        self.set_going(self.went() | if kept { Self::KEPT } else { 0 });
    }

    /// Whether the session's close keeps the row for its key: every closed row, in a build where no
    /// retraction keeps one.
    #[cfg(feature = "carries-zenoh-session-rules")]
    pub(super) fn kept_closed(&self) -> bool {
        ROW_BYTES == 0 || self.going() & Self::KEPT != 0
    }
}

/// What a write of a row's faces left ([`RowTold::left`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Left {
    /// A face is told the row, or owed its retraction.
    Told,
    /// No face is told the row, which owes no retraction.
    Untold,
    /// The row went, and no face is owed its retraction any more.
    Paid,
}

/// What one operation makes its peers owed, in the order they are told it, at most `ROWS`: the
/// rows it declares and the retractions of the rows it let go of, told straight to each face once
/// the operation has decided, and marked owed to those whose link did not take them
/// ([`SessionTables::owe`]).
#[derive(Debug)]
pub struct MadeRows<const ROWS: usize> {
    rows: [Option<Owed>; ROWS],
    /// The change whose refusal by a link is the operation's answer: the declaration it fails whole,
    /// or the retraction of the row it undeclares.
    pub whole: Option<Owed>,
    /// Whether a peer declared what meets the key of the write filter the operation declares
    /// ([`SessionTables::peers_meet`]).
    pub met: OfMatch,
    /// Whether the write filter's key is one no face lacks once these rows are told
    /// ([`Made::in_part`](super::own_key::Made::in_part) says one may), so its Interest names it by its
    /// id with no row asked.
    pub named: OfMatch,
    /// What the rows it declares are told as, where its declaration answered it, while they stand:
    /// a row it says nothing of is read ([`SessionTables::say_owed`]).
    pub says: Option<MadeSays>,
}

impl<const ROWS: usize> MadeRows<ROWS> {
    /// No row.
    pub const NONE: Self = Self {
        rows: [None; ROWS],
        whole: None,
        met: OfMatch::new(false),
        named: OfMatch::new(false),
        says: None,
    };

    /// What `owed` says and on which links, `key` the key of the operation's declaration: `None`
    /// for a retraction, and for a declaration it holds nothing of ([`MadeSays::said`]).
    #[inline(always)]
    pub fn said<'t, X: OwedAs<'t>>(&self, owed: Owed, key: &'t str) -> Option<(ToldOn, X)> {
        match owed {
            Owed::Declared(row) => self.says.as_ref()?.said(row, key),
            Owed::Retraction(_) => None,
        }
    }

    /// Whether it holds no row.
    pub fn is_empty(&self) -> bool {
        self.row(0).is_none()
    }

    /// The `at`th row, declared or gone.
    pub fn row(&self, at: usize) -> Option<Owed> {
        self.rows.get(at).copied().flatten()
    }

    /// Keep `row` after the rest: whether there is room for it.
    pub fn push(&mut self, row: Owed) -> bool {
        let Some(free) = self.rows.iter_mut().find(|kept| kept.is_none()) else {
            return false;
        };
        *free = Some(row);
        true
    }

    /// Let go of the rows, each told or marked owed: the one whose refusal is the answer stays.
    pub fn take_rows(&mut self) {
        self.rows = [None; ROWS];
    }
}

/// What the rows one declaration made or found are told as ([`SessionTables::declare`]), kept
/// apart from the tables: what their one reader ([`SessionTables::declared_as`]) says of them told as
/// they are made ([`Telling::AsMade`]) and the links it says it on ([`SessionTables::told_on`]), for as
/// long as they stand, so whoever tells them looks for no row again. It holds no text: the key it
/// speaks of is the declaration's own, which its caller hands ([`Self::said`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MadeSays {
    /// The links each of its rows is told on.
    links: RowLinks,
    key: Option<KeySays>,
    entity: Option<EntitySays>,
}

/// The key expression declaration a declaration made or found told, as [`MadeSays`] speaks of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct KeySays {
    row: super::KeyexprHandle,
    id: ExprId,
    /// How many bytes of the declaration's key it covers.
    covers: usize,
    #[cfg(feature = "shared-key-ids")]
    in_dictionary: bool,
}

/// The entity a declaration made, as [`MadeSays`] speaks of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct EntitySays {
    pub(super) row: DeclaredRow,
    pub(super) id: EntityId,
    /// How its announcement names its key.
    pub(super) named: KeyShape,
    /// The facts of its row it is told with.
    pub(super) facts: ToldFacts,
}

/// What an entity's announcement says of it beside its key, read off its ask before its row takes
/// it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ToldFacts {
    pub(super) origin: Locality,
    pub(super) complete: bool,
    pub(super) history: bool,
}

impl MadeSays {
    /// What a declaration told on `links` says: nothing of any row yet.
    pub(super) fn on(links: RowLinks) -> Self {
        Self {
            links,
            key: None,
            entity: None,
        }
    }

    /// What the key expression `declared`, `covers` bytes long, says told on `links`, the links it
    /// was declared on: of a declaration the peers are told.
    pub fn of_keyexpr(declared: &super::KeyexprDeclared, covers: usize, links: RowLinks) -> Self {
        let mut says = Self::on(links);
        says.tells_key(declared, covers);
        says
    }

    /// `declared`, which covers the first `covers` bytes of the declaration's key, is told.
    pub(super) fn tells_key(&mut self, declared: &super::KeyexprDeclared, covers: usize) {
        self.key = Some(KeySays {
            row: declared.handle,
            id: declared.id,
            covers,
            #[cfg(feature = "shared-key-ids")]
            in_dictionary: declared.in_dictionary,
        });
    }

    /// `entity` is told.
    pub(super) fn tells_entity(&mut self, entity: EntitySays) {
        self.entity = Some(entity);
    }

    /// What the declaration `row` names says and on which links, in the caller's form of it, `key`
    /// the key its declaration was made on; `None` for a row this says nothing of, which its reader
    /// reads ([`SessionTables::declared_as`]).
    #[inline(always)]
    pub fn said<'t, X: OwedAs<'t>>(&self, row: DeclaredRow, key: &'t str) -> Option<(ToldOn, X)> {
        if let Some(entity) = self.entity.as_ref().filter(|entity| entity.row == row) {
            return Some((self.links.into(), entity.said(key)?));
        }
        let own = self.key.as_ref()?;
        if row.table != DeclaredTable::Keyexprs || row.row != own.row.to_bits() {
            return None;
        }
        let on = ToldOn::from(self.links);
        #[cfg(feature = "shared-key-ids")]
        let on = on.of_key(own.in_dictionary);
        Some((on, X::keyexpr(own.id, key.get(..own.covers)?)))
    }

    /// Write what [`Self::said`] says of the declaration `row` names into `said`, where `face`
    /// is told it: whether this speaks of the row, `said` left as the caller hands it, empty, where
    /// the face is not told it or this says nothing of the row.
    // Out of line: read inside a walk of an operation's rows, its facts are loaded ahead of the walk,
    // which an operation that retracts pays and reads none of.
    #[inline(never)]
    pub fn say_to<'t, X: OwedAs<'t>>(
        &self,
        row: DeclaredRow,
        key: &'t str,
        face: ToldFace,
        said: &mut Option<X>,
    ) -> bool {
        let Some((on, change)) = self.said(row, key) else {
            return false;
        };
        if face.hears(on) {
            *said = Some(change);
        }
        true
    }
}

impl EntitySays {
    /// What it tells a face, its key being `key`: as [`SessionTables::entity_as`] says a row's.
    #[inline(always)]
    fn said<'t, X: OwedAs<'t>>(&self, key: &'t str) -> Option<X> {
        let named = self.named.name(key)?;
        if self.row.table == DeclaredTable::LivelinessSubscribers {
            let wire = named.wire();
            let form = WireForm {
                mapping: wire.id(),
                suffix: wire.suffix().unwrap_or_default(),
            };
            return Some(X::ask(self.id, key, form, self.facts.history));
        }
        Some(X::entity(
            declared_kind(self.row.table)?,
            self.id,
            Some(named),
            self.facts.complete,
            self.facts.origin,
        ))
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

/// What a retraction owed says, read off the row that went, which its slot holds until every face it was
/// told to took it ([`SessionTables::owed_retraction`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gone<'t> {
    /// The table of the row that went: an entity's kind, the key expressions', or the write
    /// filters' for an Interest.
    pub table: DeclaredTable,
    /// The id its retraction names.
    pub id: EntityId,
    /// The declaration and the rest of the key an entity's key was named by as its row went; `None`
    /// for a key expression's and an Interest's end.
    pub wire: Option<(ExprId, &'t str)>,
    /// Whether an entity's retraction names its key beside its id.
    pub by_key: bool,
    /// An entity's key, whole.
    pub key: Option<&'t str>,
    /// Whether a queryable answered for the whole of its key.
    pub complete: bool,
}

impl<'t> Gone<'t> {
    /// The declaration and the rest of the key an entity's retraction names beside its id; `None`
    /// for one retracted by its id alone, a key expression's and an Interest's end.
    pub fn names(&self) -> Option<(ExprId, &'t str)> {
        self.wire.filter(|_| self.by_key)
    }
}

/// What the tables keep over every row of what each face's peer was told ([`FaceBits`]) and of the
/// retractions owed: of no bytes where the build keeps none ([`Untold`]), and else which rows are
/// told, which of them went, and what the faces may be owed (`ToldRows`). Each row's own set lies
/// in the row ([`RowTold`]).
///
/// # Safety
/// A state of all zero bytes tells no face anything and owes nothing.
pub unsafe trait ToldState: ZeroEmpty + Default {
    /// The set of faces a row is told to.
    type Faces: Copy + Default + core::fmt::Debug;

    /// The kind an entity's row keeps past its callback ([`Listener::Closed`]): of no value where no
    /// row outlives it.
    ///
    /// [`Listener::Closed`]: crate::row_callback::Listener::Closed
    type Outlived: crate::row_callback::OutlivedKind;

    /// What the row of a token of the session's own keeps of where it stands ([`StandsNote`]).
    type Note: StandsNote<Self::Faces> + RowCallback + core::fmt::Debug + Default;

    /// Whether the build keeps anything: `false` leaves every read and write of it out.
    const KEPT: bool;

    /// The faces `row` is told to.
    fn told(row: &RowTold) -> Self::Faces;

    /// `row` is told to the faces of `faces`, and to no other.
    fn tell(row: &RowTold, faces: &Self::Faces);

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

    /// Whether a retraction may be owed to a face: a row that went is held in its slot for one, or an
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

    /// The rows whose told set names a face, those that went among them: the only ones a forget of a
    /// face changes.
    fn named(&self) -> &RowPlaces;

    /// Whether the told set of the row at `place` of `table` names a face, as its last write left it.
    fn name(&mut self, table: ToldTable, place: usize, named: bool);

    /// The face at `at` holds nothing from now on: its link ended, or a new one came up, whose peer
    /// was told nothing, so every row may be owed to it.
    fn forget(&mut self, at: usize);

    /// `row`, at `place` of `table`, went while told to the faces of its set: its retraction is
    /// theirs, after that of every row that went before it. No face is marked ([`Self::owe_faces`]):
    /// the operation that let go of the row tells them, or marks those it does not tell.
    fn went(&mut self, table: ToldTable, place: usize, row: &RowTold);

    /// The rows whose retraction is owed.
    fn gone(&self) -> &RowPlaces;

    /// `row`, at `place` of `table`, owes its retraction no more: `false`, and nothing done, of a row
    /// that owes none.
    fn paid(&mut self, table: ToldTable, place: usize, row: &RowTold) -> bool;

    /// How many rows went since `row`, which owes its retraction.
    fn behind(&self, row: &RowTold) -> u32;
}

/// The state of a build that keeps no told sets and owes no retraction: no bytes.
#[derive(Default)]
pub struct Untold;

// SAFETY: of no bytes.
unsafe impl ZeroEmpty for Untold {}

// SAFETY: of no bytes; it tells nothing and owes nothing.
unsafe impl ToldState for Untold {
    type Faces = FaceBits<0>;
    type Note = ();

    // The session's close keeps a row for its key whatever a build tells.
    #[cfg(feature = "carries-zenoh-session-rules")]
    type Outlived = crate::row_callback::ListenerKind;
    #[cfg(not(feature = "carries-zenoh-session-rules"))]
    type Outlived = core::convert::Infallible;

    const KEPT: bool = false;

    fn told(_: &RowTold) -> FaceBits<0> {
        FaceBits::NONE
    }

    fn tell(_: &RowTold, _: &FaceBits<0>) {}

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

    fn name(&mut self, _: ToldTable, _: usize, _: bool) {}

    fn forget(&mut self, _: usize) {}

    fn went(&mut self, _: ToldTable, _: usize, _: &RowTold) {}

    fn gone(&self) -> &RowPlaces {
        &RowPlaces([0; PLACE_WORDS])
    }

    fn paid(&mut self, _: ToldTable, _: usize, _: &RowTold) -> bool {
        false
    }

    fn behind(&self, _: &RowTold) -> u32 {
        0
    }
}

/// The bound a row that stands counts under beside its table's own rows, read off the row. One that went
/// and waits on its retraction counts under none.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quota {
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
/// code, whatever table they are of. It names the rows told to some face, and the rows whose
/// retraction is owed.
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
    #[cfg(feature = "told-rows")]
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
    #[cfg(feature = "told-rows")]
    fn mark(&mut self, table: ToldTable, place: usize, named: bool) {
        let first = table.first_word();
        let Some(bits) = self
            .0
            .get_mut(first..first.saturating_add(table.place_words()))
        else {
            return;
        };
        write_bit(bits, place, named);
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
        core::iter::from_fn(move || self.next_from(&mut from))
    }

    /// The first table and place of the set from `from` on, which is moved past it: a walk whose
    /// body takes places out of the set asks it anew for each, and keeps no copy of it.
    fn next_from(&self, from: &mut usize) -> Option<(ToldTable, usize)> {
        let at = first_bit_from(&self.0, *from)?;
        *from = at.checked_add(1)?;
        let table = ToldTable::of_word(at / 64);
        Some((table, at.checked_sub(table.first_word().checked_mul(64)?)?))
    }
}

/// The sets of rows a build that keeps told sets reads over every row of its tables: as long as the
/// tables' bounds, and none but their first words written until a table holds more rows than a word
/// has bits.
#[cfg(feature = "told-rows")]
#[derive(Default)]
pub struct RowSets {
    /// The places of each table whose told set names a face: a forget walks these, the rows told, and
    /// not the table's bound.
    named: RowPlaces,
    /// The places of each table whose row went and owes its retraction: what a face is owed first, and
    /// the slots held for them, are read off these, the debts, and not off the table's bound.
    gone: RowPlaces,
}

#[cfg(feature = "told-rows")]
impl RowSets {
    /// The sets of no row.
    const NONE: Self = Self {
        named: RowPlaces([0; PLACE_WORDS]),
        gone: RowPlaces([0; PLACE_WORDS]),
    };
}

// SAFETY: at all zero bytes neither set names a row.
#[cfg(feature = "told-rows")]
unsafe impl ZeroEmpty for RowSets {}

/// Where a [`ToldRows`] keeps its [`RowSets`]: in itself, or where its engine laid them out.
#[cfg(feature = "told-rows")]
pub trait HoldsRowSets: ZeroEmpty + Default {
    /// The sets.
    fn sets(&self) -> &RowSets;

    /// The sets, to write: `None` where the engine has laid none out yet, before any row is told.
    fn sets_mut(&mut self) -> Option<&mut RowSets>;
}

#[cfg(feature = "told-rows")]
impl HoldsRowSets for RowSets {
    fn sets(&self) -> &RowSets {
        self
    }

    fn sets_mut(&mut self) -> Option<&mut RowSets> {
        Some(self)
    }
}

/// The sets of a state whose engine lays them out apart from it ([`SessionTables::keep_row_sets_at`]),
/// so that their words no row wrote part none of the fields an open writes.
#[cfg(feature = "told-rows")]
#[derive(Default)]
pub struct RowSetsApart(Option<NonNull<RowSets>>);

// SAFETY: at all zero bytes no sets are laid out, the null pointer being `None`.
#[cfg(feature = "told-rows")]
unsafe impl ZeroEmpty for RowSetsApart {}

// SAFETY: the handle reaches its sets alone (`SessionTables::keep_row_sets_at`), as a `Box` does, and
// they are words.
#[cfg(feature = "told-rows")]
unsafe impl Send for RowSetsApart {}
// SAFETY: as `Send`: a shared handle hands out shared references alone.
#[cfg(feature = "told-rows")]
unsafe impl Sync for RowSetsApart {}

#[cfg(feature = "told-rows")]
impl HoldsRowSets for RowSetsApart {
    fn sets(&self) -> &RowSets {
        match self.0 {
            // SAFETY: the sets stand for as long as the tables and are reached through this handle
            // alone (`SessionTables::keep_row_sets_at`).
            Some(at) => unsafe { at.as_ref() },
            None => &RowSets::NONE,
        }
    }

    fn sets_mut(&mut self) -> Option<&mut RowSets> {
        // SAFETY: as `sets`; the handle is borrowed alone.
        self.0.map(|mut at| unsafe { at.as_mut() })
    }
}

#[cfg(feature = "told-rows")]
impl<F, P: Storage, const WORDS: usize> SessionTables<F, P>
where
    F: RowCallbacks<Told = ToldRows<WORDS, RowSetsApart>>,
{
    /// Keep the sets of the rows told and gone at `at` from here on.
    ///
    /// # Safety
    /// `at` points at a `RowSets` of all zero bytes, aligned, that nothing but these tables reaches
    /// and that neither moves nor is given back while they stand. No row was told before.
    pub unsafe fn keep_row_sets_at(&mut self, at: NonNull<RowSets>) {
        self.told.rows = RowSetsApart(Some(at));
    }
}

/// What a build that keeps told sets reads over every row of its tables: which rows are told, which of
/// them went (`Sets`, in the state or apart from it), and what the faces may be owed. Each row's own
/// set lies in the row ([`RowTold`]), so a declaration's first told face writes no place its row does
/// not lie in.
#[cfg(feature = "told-rows")]
#[derive(Default)]
pub struct ToldRows<const WORDS: usize, Sets = RowSets> {
    rows: Sets,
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
}

// SAFETY: at all zero bytes no row is told and none went, no face is owed, and no entity was withdrawn
// (`false`, `0`).
#[cfg(feature = "told-rows")]
unsafe impl<const WORDS: usize, Sets: ZeroEmpty> ZeroEmpty for ToldRows<WORDS, Sets> {}

#[cfg(feature = "told-rows")]
impl<const WORDS: usize, Sets> ToldRows<WORDS, Sets> {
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

// SAFETY: as `ZeroEmpty`'s, the zero state tells and owes nothing.
#[cfg(feature = "told-rows")]
unsafe impl<const WORDS: usize, Sets: HoldsRowSets> ToldState for ToldRows<WORDS, Sets> {
    type Faces = FaceBits<WORDS>;
    type Outlived = crate::row_callback::ListenerKind;
    #[cfg(all(feature = "link-sets", target_pointer_width = "64"))]
    type Note = StandsAs;
    #[cfg(not(all(feature = "link-sets", target_pointer_width = "64")))]
    type Note = ();

    const KEPT: bool = WORDS > 0;

    fn told(row: &RowTold) -> FaceBits<WORDS> {
        let mut faces = FaceBits::NONE;
        for (word, bytes) in faces.0.iter_mut().zip(row.faces().chunks(FACE_WORD_BYTES)) {
            let mut read = [0; FACE_WORD_BYTES];
            for (to, from) in read.iter_mut().zip(bytes) {
                *to = from.get();
            }
            *word = u64::from_le_bytes(read);
        }
        faces
    }

    fn tell(row: &RowTold, faces: &FaceBits<WORDS>) {
        let words = faces.0.iter().copied().chain(core::iter::repeat(0));
        for (bytes, word) in row.faces().chunks(FACE_WORD_BYTES).zip(words) {
            for (to, from) in bytes.iter().zip(word.to_le_bytes()) {
                to.set(from);
            }
        }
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
        !self.gone().is_empty()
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
        &self.rows.sets().named
    }

    fn name(&mut self, table: ToldTable, place: usize, named: bool) {
        if let Some(sets) = self.rows.sets_mut() {
            sets.named.mark(table, place, named);
        }
    }

    fn forget(&mut self, at: usize) {
        self.owes.set(at);
        self.up.set(at);
        self.owed = 0..usize::MAX;
    }

    fn went(&mut self, table: ToldTable, place: usize, row: &RowTold) {
        self.went = after(self.went);
        row.goes(self.went);
        if let Some(sets) = self.rows.sets_mut() {
            sets.gone.mark(table, place, true);
        }
    }

    fn gone(&self) -> &RowPlaces {
        &self.rows.sets().gone
    }

    fn paid(&mut self, table: ToldTable, place: usize, row: &RowTold) -> bool {
        if row.went() == 0 {
            return false;
        }
        row.goes(0);
        if let Some(sets) = self.rows.sets_mut() {
            sets.gone.mark(table, place, false);
        }
        true
    }

    fn behind(&self, row: &RowTold) -> u32 {
        self.went.wrapping_sub(row.went()) & RowTold::WENT
    }
}

/// The bytes of a [`RowTold`] a word of a [`FaceBits`] holds.
#[cfg(feature = "told-rows")]
const FACE_WORD_BYTES: usize = core::mem::size_of::<u64>();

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
/// ([`KeyBeside`]): a build whose links send the two in one frame.
pub const KEY_BESIDE: bool = cfg!(wz_key_beside);

/// The message of a key expression the session declared, sent in one frame with that of the entity
/// made on it: its declaration ahead of the message that names the key by it, its retraction behind
/// the one that let go of it, as each goes where the two are sent apart. It is an id and a text and
/// no change of the tables' whole, so a walk that holds it holds one whole change, the one it hands,
/// and the send takes it as the walk made it. A build whose senders do more for each message than
/// write it makes none ([`KEY_BESIDE`]), and sends each apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyBeside<'k> {
    /// The declaration of `key` under `id`, which answers no interest.
    #[cfg(wz_key_beside)]
    Declared {
        /// The id it is declared under.
        id: core::num::NonZero<ExprId>,
        /// The key expression.
        key: &'k str,
    },
    /// The retraction of the declaration under `id`.
    #[cfg(wz_key_beside)]
    Retracted {
        /// The id it was declared under.
        id: ExprId,
    },
    /// Never made.
    #[cfg(not(wz_key_beside))]
    Apart(core::convert::Infallible, core::marker::PhantomData<&'k ()>),
}

impl<'k> KeyBeside<'k> {
    /// The declaration of `key` under `id`: `None` where the build sends it apart, or for `0`,
    /// which names no declaration.
    #[inline(always)]
    pub fn declared(id: ExprId, key: &'k str) -> Option<Self> {
        #[cfg(wz_key_beside)]
        {
            let id = core::num::NonZero::new(id)?;
            Some(Self::Declared { id, key })
        }
        #[cfg(not(wz_key_beside))]
        {
            let _ = (id, key);
            None
        }
    }

    /// The retraction of the declaration under `id`: `None` where the build sends it apart.
    #[inline(always)]
    pub fn retracted(id: ExprId) -> Option<Self> {
        #[cfg(wz_key_beside)]
        {
            Some(Self::Retracted { id })
        }
        #[cfg(not(wz_key_beside))]
        {
            let _ = id;
            None
        }
    }

    /// Whether it goes ahead of the message it is sent with: the declaration does.
    #[inline(always)]
    pub fn goes_ahead(self) -> bool {
        match self {
            #[cfg(wz_key_beside)]
            Self::Declared { .. } => true,
            #[cfg(wz_key_beside)]
            Self::Retracted { .. } => false,
            #[cfg(not(wz_key_beside))]
            Self::Apart(never, _) => match never {},
        }
    }

    /// The bytes its text takes.
    #[inline(always)]
    pub fn text_len(self) -> usize {
        match self {
            #[cfg(wz_key_beside)]
            Self::Declared { key, .. } => key.len(),
            #[cfg(wz_key_beside)]
            Self::Retracted { .. } => 0,
            #[cfg(not(wz_key_beside))]
            Self::Apart(never, _) => match never {},
        }
    }

    /// The message as its writer takes it.
    #[cfg(wz_key_beside)]
    #[inline(always)]
    pub(crate) fn declaration(self) -> crate::lent_control::LentDeclaration<'k> {
        use crate::lent_control::LentDeclaration;
        match self {
            Self::Declared { id, key } => LentDeclaration::Keyexpr {
                mapping_id: id,
                suffix: key,
            },
            Self::Retracted { id } => LentDeclaration::UndeclareKeyexpr { mapping_id: id },
        }
    }
}

/// The faces a row of the tables of `F` and `P` is told to.
pub type FacesOf<F> = <<F as RowCallbacks>::Told as ToldState>::Faces;

/// What the row of a token of the tables of `F` keeps of where it stands.
pub type NoteOf<F> = <<F as RowCallbacks>::Told as ToldState>::Note;

/// The count the row that goes after the one given `went` is given: never `0`, which marks a row
/// that stands.
fn after(went: u32) -> u32 {
    (went.wrapping_add(1) & RowTold::WENT).max(1)
}

/// The places one pass of the one table of entities takes in the order of every told row
/// ([`SessionTables::next_declared`]): its places rounded up to a power of two, so a place of
/// that order splits into its pass and its slot by a shift.
const ENTITY_PASS_PLACES: usize = (ENTITY_PLACE_WORDS * 64).next_power_of_two();

/// Where the write filters' places start in the order of every told row: past the key expressions'.
const FILTERS_AT: usize = KEYEXPR_PLACE_WORDS * 64;

/// Where the entities' passes start in the order of every told row: past the write filters'.
const ENTITIES_AT: usize = FILTERS_AT + FILTER_PLACE_WORDS * 64;

/// The pass of the key expressions, the first ([`told_pass`]).
const KEYEXPRS_PASS: usize = 0;

/// The pass of the write filters, the second ([`told_pass`]).
const FILTERS_PASS: usize = 1;

/// The pass of the liveliness subscribers, the first of the four of the one table of entities
/// ([`told_pass`]).
const ENTITIES_PASS: usize = 2;

/// The pass of the tokens, the last ([`told_pass`]).
const TOKENS_PASS: usize = 5;

/// The first place of `pass` in the order of every told row.
const fn pass_starts(pass: usize) -> usize {
    match pass.checked_sub(ENTITIES_PASS) {
        None if pass == KEYEXPRS_PASS => 0,
        None => FILTERS_AT,
        Some(before) => ENTITIES_AT.saturating_add(before.saturating_mul(ENTITY_PASS_PLACES)),
    }
}

/// The pass of the walk of every told row in which a face is told a row of `table`: the key
/// expressions, which every other may name, then what the session asks its peer, then what it
/// offers it. The asks are the write filters' Interests and the liveliness subscribers', and the
/// offers every subscriber, then every queryable, then every token: the order zenoh tells a new
/// face in (`zenoh/src/net/routing/hat/client/mod.rs` @
/// `self.repropagate_interests(ctx.reborrow(), &other_hats);`). The asks go first since a peer sends
/// to a subscriber as soon as it reads it: one that asked for the peer's tokens before it hears of
/// a publisher that came again before what that publisher puts. A group is told the asks last
/// ([`ToldPasses::OFFERS`]). `None` for a table no row of which is told.
const fn told_pass(table: DeclaredTable) -> Option<usize> {
    match table {
        DeclaredTable::Keyexprs => Some(KEYEXPRS_PASS),
        DeclaredTable::Interests => Some(FILTERS_PASS),
        DeclaredTable::LivelinessSubscribers => Some(ENTITIES_PASS),
        DeclaredTable::Subscribers => Some(3),
        // An aggregate's row is told as a subscriber on the aggregate.
        #[cfg(feature = "declaration-aggregation")]
        DeclaredTable::Aggregates => Some(3),
        DeclaredTable::Queryables => Some(4),
        DeclaredTable::Tokens => Some(TOKENS_PASS),
        DeclaredTable::MatchingListeners => None,
    }
}

/// The tables a walk of what a peer is told reads ([`SessionTables::next_declared`]): it goes past
/// the places of every other without reading a row there. A table's place in the order is its own
/// whichever are read, so a walk that stopped goes on from its place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToldPasses(u8);

impl ToldPasses {
    /// No table.
    pub const NONE: Self = Self(0);

    /// Every table: what a face that came up is told.
    pub const EVERY: Self = Self((1 << (TOKENS_PASS + 1)) - 1);

    /// What the session offers its peers, with the key expressions it names: every table but those
    /// of its asks ([`Self::TOKEN_ASKS`], [`Self::FILTER_ASKS`]).
    pub const OFFERS: Self = Self(Self::EVERY.0 & !(Self::TOKEN_ASKS.0 | Self::FILTER_ASKS.0));

    /// The liveliness subscribers, each an ask for the peers' tokens.
    pub const TOKEN_ASKS: Self = Self(1 << ENTITIES_PASS);

    /// The write filters, each an ask for the peers' subscribers or queryables.
    pub const FILTER_ASKS: Self = Self(1 << FILTERS_PASS);

    /// These, and `table` where `read`. An aggregate is read with the subscribers, as it is told
    /// among them.
    #[must_use]
    pub const fn with(self, table: DeclaredTable, read: bool) -> Self {
        match told_pass(table) {
            Some(pass) if read => Self(self.0 | 1 << pass),
            _ => self,
        }
    }

    /// Whether `pass` is read.
    // Every table is asked first, so a walk of all of them folds to one that asks nothing.
    #[inline(always)]
    fn reads(self, pass: usize) -> bool {
        self == Self::EVERY || self.0 >> pass & 1 != 0
    }
}

/// Whether the row at `place` of `table` was told to a face, which is owed its retraction as it goes.
#[inline(always)]
pub(super) fn owes_going<S: ToldState>(told: &S, table: ToldTable, place: usize) -> bool {
    // A told row holds its slot until every face it was told to took its retraction, so the place
    // named is this row's and no earlier one's.
    S::KEPT && told.named().has(table, place)
}

/// The row at `place` of `table`, whose told set is `row`, goes held for its retraction, which is owed
/// from here on to each face it was told to ([`ToldState::went`]).
#[inline(always)]
pub(super) fn goes_owing<S: ToldState>(
    told: &mut S,
    table: ToldTable,
    place: usize,
    row: &RowTold,
) {
    told.went(table, place, row);
}

/// Hold the row `entry` found, `handle` of `table`, whose told set is `row`'s, in its slot past its going
/// where `told` tells it to a face: its retraction is owed to each of them from here on, and is read
/// off the row until each took it ([`SessionTables::owed_retraction`]). Asked as the row goes, right
/// before it leaves the lookups, and not as each face is told it. No call of such a row runs, so its
/// pins are never at their end here.
#[inline(always)]
pub(super) fn owe_if_told<J, T, H, S: ToldState>(
    told: &mut S,
    table: ToldTable,
    handle: Handle<J>,
    entry: &mut Entry<'_, J, T, H>,
    row: impl Fn(&T) -> &RowTold,
) {
    if owes_going(told, table, handle.place()) && entry.pin() {
        if let Some(found) = entry.get() {
            goes_owing(told, table, handle.place(), row(found));
        }
    }
}

/// What a token's row says of a token that stands ([`SessionTables::standing_token`]).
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

/// The told table and the handle of the row `row` names: `None` for a table no row of which is told.
fn told_slot(row: DeclaredRow) -> Option<(ToldTable, RawHandle)> {
    Some((ToldTable::of(row.table)?, RawHandle::from_bits(row.row)?))
}

impl<F: RowCallbacks, P: Storage> SessionTables<F, P> {
    /// Whether these tables keep what each face was told ([`ToldState::KEPT`]).
    pub const TOLD_KEPT: bool = <F::Told as ToldState>::KEPT;

    /// What the row `handle` names of `table` keeps of its telling, while the row stands or owes its
    /// retraction: `None` for a row that went owing none, whose slot only a call of it holds.
    // Out of line: each reader and writer of a row's told set inlined the lookups of three tables.
    #[inline(never)]
    fn told_row(&self, table: ToldTable, handle: RawHandle) -> Option<&RowTold> {
        fn of<'t, K: 't, T: 't, L: crate::slot_map::RowLayout, H: 't>(
            rows: crate::slot_map::SlotsRef<'t, K, T, L, H>,
            handle: RawHandle,
            told: impl Fn(&'t T) -> &'t RowTold,
        ) -> Option<&'t RowTold> {
            let handle = Handle::from_bits(handle.to_bits())?;
            match rows.get(handle) {
                Some(row) => Some(told(row)),
                None => rows.retired(handle).map(told).filter(|row| row.went() != 0),
            }
        }
        match table {
            ToldTable::Keyexprs => of(self.keyexprs(), handle, |row| &row.faces),
            ToldTable::Entities => of(self.subscribers(), handle, |row| &row.told),
            ToldTable::Filters => of(self.kept_write_filters()?, handle, |row| &row.told),
        }
    }

    /// The row the slot at `place` of `table` holds, whether it stands or went: its handle and what it
    /// keeps of its telling.
    #[inline(never)]
    fn told_at(&self, table: ToldTable, place: usize) -> Option<(RawHandle, &RowTold)> {
        match table {
            ToldTable::Keyexprs => {
                let (handle, row, _) = self.keyexprs().held_at(place)?;
                Some((handle.erase(), &row.faces))
            }
            ToldTable::Entities => {
                let (handle, row, _) = self.subscribers().held_at(place)?;
                Some((handle.erase(), &row.told))
            }
            ToldTable::Filters => {
                let (handle, row, _) = self.kept_write_filters()?.held_at(place)?;
                Some((handle.erase(), &row.told))
            }
        }
    }

    /// The row the slot at `place` of `table` holds, which went owing its retraction, and what the
    /// retraction says.
    fn gone_at(&self, table: ToldTable, place: usize) -> Option<(DeclaredRow, Gone<'_>)> {
        let (row, gone) = match table {
            ToldTable::Keyexprs => {
                let (handle, row, head) = self.keyexprs().held_at(place)?;
                // SAFETY: the head of a row held in its slot, by the table borrowed here: its id is
                // written as the row is put.
                let id = unsafe { head.as_ref() }.id();
                let gone = Gone {
                    table: DeclaredTable::Keyexprs,
                    id: EntityId::from(id),
                    wire: None,
                    by_key: false,
                    key: None,
                    complete: false,
                };
                (row.faces.went() != 0).then_some((handle.to_bits(), gone))
            }
            ToldTable::Entities => {
                let (handle, row, _) = self.subscribers().held_at(place)?;
                let gone = Gone {
                    table: DeclaredTable::of_listener(row.callback.kind()),
                    id: row.id,
                    wire: Some(row.key.went_named()),
                    by_key: row.key.retraction() != super::Retraction::ById,
                    key: Some(super::text(&row.key.key)),
                    complete: row.stated.complete.get(),
                };
                (row.told.went() != 0).then_some((handle.to_bits(), gone))
            }
            ToldTable::Filters => {
                let (handle, row, _) = self.kept_write_filters()?.held_at(place)?;
                let gone = Gone {
                    table: DeclaredTable::Interests,
                    id: row.named.spent().unwrap_or(0),
                    wire: None,
                    by_key: false,
                    key: None,
                    complete: false,
                };
                (row.told.went() != 0).then_some((handle.to_bits(), gone))
            }
        }?;
        let named = DeclaredRow {
            table: gone.table,
            row,
        };
        Some((named, gone))
    }

    /// Whether the face at `at` may be owed anything: set as the declarations change
    /// ([`Self::owe`]), cleared by a walk that finds the face owed nothing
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
    pub fn up_faces(&self) -> FacesOf<F> {
        self.told.up()
    }

    /// `owed` may be owed to the faces of `faces`, whose links did not take it as the operation
    /// that made it told it, and each of them may be owed something: a write of what a face is owed
    /// starts at the first declaration marked and not at the first slot, and finds the retractions
    /// by the rows that went.
    // Out of line: every row a link did not take is marked by this one body.
    #[inline(never)]
    pub fn owe(&mut self, owed: Owed, faces: &FacesOf<F>) {
        // The faces first: a mark of the row made in a quiet spell would be let go of with it.
        self.told.owe_faces(faces);
        let Owed::Declared(row) = owed else {
            return;
        };
        if let Some(at) = Self::told_place(row) {
            self.told.owe_row(at);
        }
    }

    /// The id the key expression `row` was declared by, which went, where the face at `at` was told
    /// it: what goes in one frame behind the retraction of the entity that let go of it.
    // Out of line, as `Self::say_owed` is.
    #[inline(never)]
    pub fn key_gone(&self, at: usize, row: DeclaredRow) -> Option<ExprId> {
        self.owed_retraction(row)
            .filter(|gone| gone.table == DeclaredTable::Keyexprs && self.is_told(row, at))
            .and_then(|gone| ExprId::try_from(gone.id).ok())
    }

    /// Whether `row` went while a face was told it, which has not taken its retraction yet. Whoever
    /// let go of the row tells it to each such face, or marks them ([`Self::owe`]), before the
    /// tables are let go of.
    pub fn owes_retraction(&self, row: DeclaredRow) -> bool {
        Self::TOLD_KEPT
            && told_slot(row)
                .is_some_and(|(table, handle)| self.told.gone().has(table, handle.place()))
    }

    /// The face at `at` was found owed nothing ([`Self::next_owed`]).
    pub fn owes_nothing(&mut self, at: usize) {
        self.told.settled(at);
    }

    /// Whether the face at `at` was told the row `row` names.
    pub fn is_told(&self, row: DeclaredRow, at: usize) -> bool {
        told_slot(row)
            .and_then(|(table, handle)| self.told_row(table, handle))
            .is_some_and(|told| told.has(at))
    }

    /// Whether `face`, the face at `at`, has not taken `owed` yet: a declaration it is told and was
    /// not told, or the retraction of a row that went, which it was told.
    pub fn untaken(&self, at: usize, face: ToldFace, owed: Owed) -> bool {
        match owed {
            Owed::Declared(row) => self.tells(row, face) && !self.is_told(row, at),
            Owed::Retraction(row) => self.owed_retraction(row).is_some() && self.is_told(row, at),
        }
    }

    /// The faces the row `row` names is told to.
    pub fn told_to(&self, row: DeclaredRow) -> FacesOf<F> {
        told_slot(row)
            .and_then(|(table, handle)| self.told_row(table, handle))
            .map_or_else(Default::default, F::Told::told)
    }

    /// The session's own token whose word is `word` ([`Self::entity_word`]) and what its row says of
    /// it, found by one lookup: `None` for a word of another table, and for one of a token that
    /// stands no more.
    // In its reader's own frame: a program asks where its token stands as often as it sends.
    #[inline(always)]
    pub fn standing_token(&self, word: u64) -> Option<StandingToken<'_, FacesOf<F>, NoteOf<F>>> {
        if word >> super::ENTITY_WORD_TABLE_SHIFT != DeclaredTable::Tokens as u64 {
            return None;
        }
        // The word holds the index of the row's place, counted from one.
        let place = usize::from(word as u16).checked_sub(1)?;
        let generation = super::word_generation(word);
        let row = self
            .subscribers
            .standing_in(self.subscribers_lend(), place, generation)?;
        // A word is made of the table its row's kind names.
        let note = <F::LivelinessPresence as Presence>::uncalled_note(row.callback.token()?);
        Some(StandingToken {
            id: row.id,
            links: row.links,
            told: F::Told::told(&row.told),
            note,
        })
    }

    /// The faces that are told the declaration `row` names, `None` for a row no face is told: a
    /// write filter that asks the peers nothing (`WriteFilterRow::told_links`, which the walk of
    /// the rows a face is told asks too, [`Self::next_declared`]).
    pub fn told_on(&self, row: DeclaredRow) -> Option<ToldOn> {
        match row.table {
            DeclaredTable::Interests => row
                .handle::<super::kind::WriteFilter>()
                .and_then(|handle| self.kept_write_filter(handle))?
                .told_links()
                .map(ToldOn::from),
            DeclaredTable::Keyexprs => Some(
                super::KeyexprHandle::from_bits(row.row)
                    .and_then(|handle| self.keyexpr(handle))
                    .map_or_else(|| RowLinks::ANY.into(), |row| row.told_on()),
            ),
            _ => Some(self.links_of(row).into()),
        }
    }

    /// Write what `owed` tells `face`, the face at `at`, into `said`, in the caller's form of it
    /// and as `telling` says, where it is made: a declaration as [`Self::declared_as`] says it, where
    /// its row is told to the face, and the retraction of a row that went where the face was told
    /// that row, as the walk of what a face is owed says each ([`Self::next_owed`]). `said` is left as the
    /// caller hands it, empty, where it tells the face nothing. A face is held as told no row this
    /// says nothing of, since such a row owes no retraction as it goes.
    // Out of line: what a row is read through has left the stack before its change is sent.
    #[inline(never)]
    pub fn say_owed<'t, X: OwedAs<'t>>(
        &'t self,
        at: usize,
        owed: Owed,
        face: ToldFace,
        telling: Telling,
        said: &mut Option<X>,
    ) {
        match owed {
            Owed::Declared(row) => {
                if self.told_on(row).is_some_and(|on| face.hears(on)) {
                    self.say_declared(row, telling, said);
                }
            }
            Owed::Retraction(row) => {
                let gone = self.owed_retraction(row);
                if let Some(gone) = gone.filter(|_| self.is_told(row, at)) {
                    Self::say_gone(gone, said);
                }
            }
        }
    }

    /// Whether `face` is told the declaration `row` names: the row is told to it
    /// ([`ToldFace::hears`]), and an entity's takes what a peer sends.
    pub fn tells(&self, row: DeclaredRow, face: ToldFace) -> bool {
        self.told_on(row).is_some_and(|on| face.hears(on))
            && self
                .entity_row(row)
                .is_none_or(|found| found.stated.origin.get().allows_remote())
    }

    /// Whether `face`, the face at `at`, is owed the declaration of the key expression or the
    /// entity `row` names: it stands, the face is told it ([`Self::tells`]) and was not told it yet. Never where the tables keep nothing of what a face was told,
    /// which owe no face anything.
    pub fn owes_row(&self, at: usize, face: ToldFace, row: DeclaredRow) -> bool {
        let stands = match row.table {
            DeclaredTable::Keyexprs => super::KeyexprHandle::from_bits(row.row)
                .and_then(|handle| self.keyexpr(handle))
                .is_some(),
            _ => self.entity_row(row).is_some(),
        };
        Self::TOLD_KEPT && stands && self.tells(row, face) && !self.is_told(row, at)
    }

    /// What `face`, the face at `at`, is owed first, in the order a writer tells it:
    /// the retractions before the declarations, so an id is retracted before a declaration takes
    /// another; the retractions in the order the rows went, so an entity's goes before that of the
    /// key expression its key was named by, which its going let go of; then the declarations in
    /// the replay's order, the key expressions first, since an entity or an Interest may name one,
    /// then the write filters' Interests, then the entities. A retraction is owed where a row the
    /// face was told went; a declaration where its row stands, is told to the face
    /// ([`ToldFace::hears`]) and the face was not told it. What it tells the face, in the caller's form of it ([`OwedAs`]), is
    /// written into `said`, the writer's own place for it, where it is made, as `telling` says
    /// ([`Telling`]): a change is carried through no step's return. `said` is `None` where the face
    /// is owed nothing, which returns `None`. A walk puts one declaration ahead of a retraction
    /// this answers first, that of an entity standing in the gone one's place
    /// ([`Self::replacement_owed`]).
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
        face: ToldFace,
        telling: Telling,
        from: &mut usize,
        said: &mut Option<X>,
    ) -> Option<Owed> {
        *said = None;
        if !Self::TOLD_KEPT {
            return None;
        }
        if *from == 0 {
            if let Some(row) = self.next_retraction(at, said) {
                return Some(Owed::Retraction(row));
            }
        }
        *from = self.told.owed_from(*from)?;
        self.next_untold(at, face, telling, from, said)
            .map(Owed::Declared)
    }

    /// The first token at or after place `from` of that order `face`, the face at `at`, is owed the
    /// declaration of, what it tells written into `said`, `from` moved past it: what a writer tells
    /// a new link ahead of what it tells at a pace. `None` where it is owed none.
    pub fn next_untold_token<'t, X: OwedAs<'t>>(
        &'t self,
        at: usize,
        face: ToldFace,
        telling: Telling,
        from: &mut usize,
        said: &mut Option<X>,
    ) -> Option<DeclaredRow> {
        *said = None;
        if !Self::TOLD_KEPT {
            return None;
        }
        // The tokens are told last, so what is owed from their first place on is a token.
        *from = self.told.owed_from((*from).max(pass_starts(TOKENS_PASS)))?;
        self.next_untold(at, face, telling, from, said)
    }

    /// Whether any face may be owed a retraction ([`Self::next_retraction`]): one word's read.
    #[inline]
    pub fn owes_retractions(&self) -> bool {
        Self::TOLD_KEPT && self.told.retracts()
    }

    /// The retraction the face at `at` is owed first, and no declaration ([`Self::next_owed`]): what
    /// it says written into `said`, left as the caller hands it where the face is owed none.
    #[inline]
    pub fn next_retraction<'t, X: OwedAs<'t>>(
        &'t self,
        at: usize,
        said: &mut Option<X>,
    ) -> Option<DeclaredRow> {
        if !self.owes_retractions() {
            return None;
        }
        self.first_retraction(at, said)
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
        // The row that went first is the one the most rows went after.
        let first = self
            .told
            .gone()
            .places()
            .filter_map(|(table, place)| {
                let (_, told) = self.told_at(table, place)?;
                told.has(at).then(|| (self.told.behind(told), table, place))
            })
            .max_by_key(|(behind, ..)| *behind);
        if let Some((_, table, place)) = first {
            let (row, gone) = self.gone_at(table, place)?;
            Self::say_gone(gone, said);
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
        let (table, handle) = told_slot(row)?;
        let went = self.told_row(table, handle)?.went();
        // The row stands: it was withdrawn, and took no key expression with it.
        if went == 0 {
            return None;
        }
        let next = after(went);
        let key = self
            .told
            .gone()
            .places_of(ToldTable::Keyexprs)
            .find(|key| {
                self.told_at(ToldTable::Keyexprs, *key)
                    .is_some_and(|(_, told)| told.went() == next && told.has(at))
            })?;
        let (row, gone) = self.gone_at(ToldTable::Keyexprs, key)?;
        Some((row, ExprId::try_from(gone.id).ok()?))
    }

    /// What the face at `at` is told ahead of the retraction of `gone`, which it is owed first: a
    /// declaration it has not taken of a subscriber or a queryable, whichever `gone` is, that
    /// stands on a key meeting `gone`'s, its key expression's before it, written into `said`. A
    /// peer told the retraction alone holds none for as long as the declaration is on its way, and
    /// its write filter drops what it puts meanwhile. A peer with no room for both misses the one
    /// told ahead, and a table that misses a declaration holds nothing back. A token is no such
    /// case: one the peer's table misses is told to no one, so its retraction goes first. `None`
    /// where there is none to tell ahead, `said` left as the caller hands it.
    // Out of line: the walk's frame has returned before the change it found is sent.
    #[inline(never)]
    pub fn replacement_owed<'t, X: OwedAs<'t>>(
        &'t self,
        gone: DeclaredRow,
        at: usize,
        face: ToldFace,
        telling: Telling,
        said: &mut Option<X>,
    ) -> Option<Owed> {
        if !Self::TOLD_KEPT {
            return None;
        }
        let pass = told_pass(gone.table).filter(|_| {
            !matches!(
                gone.table,
                DeclaredTable::Keyexprs
                    | DeclaredTable::Interests
                    | DeclaredTable::LivelinessSubscribers
                    | DeclaredTable::Tokens
            )
        })?;
        // No row is owed where the span of the rows marked ends before these.
        let mut from = self.told.owed_from(pass_starts(pass))?;
        let key = self.owed_retraction(gone)?.key?;
        let mut declared = None;
        let found = self.next_declared(
            &mut from,
            ToldPasses::NONE.with(gone.table, true),
            |on| face.hears(on),
            telling,
            |table, handle| {
                table == ToldTable::Entities
                    && !self.holds(table, handle, at)
                    && super::SubscriberHandle::from_bits(handle.to_bits())
                        .and_then(|row| self.subscriber(row))
                        .is_some_and(|row| {
                            crate::keyexpr_match::keyexpr_intersects(super::text(&row.key.key), key)
                        })
            },
            &mut declared,
        )?;
        let Some(keyexpr) = self
            .key_told_by(found, telling)
            .filter(|keyexpr| !self.is_told(*keyexpr, at) && self.tells(*keyexpr, face))
        else {
            *said = declared;
            return Some(Owed::Declared(found));
        };
        // An id minted again, its count gone round, is retracted before the new key takes it.
        let id = super::KeyexprHandle::from_bits(keyexpr.row)
            .and_then(|handle| self.keyexpr(handle))?
            .id();
        let taken = self
            .told
            .gone()
            .places_of(ToldTable::Keyexprs)
            .any(|place| {
                self.told_at(ToldTable::Keyexprs, place)
                    .is_some_and(|(_, told)| told.has(at))
                    && self
                        .gone_at(ToldTable::Keyexprs, place)
                        .is_some_and(|(_, gone)| gone.id == EntityId::from(id))
            });
        if taken {
            return None;
        }
        let mut declared = None;
        self.say_declared(keyexpr, telling, &mut declared);
        *said = Some(declared?);
        Some(Owed::Declared(keyexpr))
    }

    /// The first row at or after `from` the face at `at` is owed the declaration of
    /// ([`Self::next_owed`]), what it tells written into `said`, `from` moved past it.
    // Out of line, as `first_retraction` is.
    #[inline(never)]
    fn next_untold<'t, X: OwedAs<'t>>(
        &'t self,
        at: usize,
        face: ToldFace,
        telling: Telling,
        from: &mut usize,
        said: &mut Option<X>,
    ) -> Option<DeclaredRow> {
        self.next_declared(
            from,
            ToldPasses::EVERY,
            |on| face.hears(on),
            telling,
            |table, handle| !self.holds(table, handle, at),
            said,
        )
    }

    /// Whether the face at `at` was told the row `handle` names of `table`, as a walk of the rows that
    /// stand asks it ([`Self::next_declared`]).
    pub fn holds(&self, table: ToldTable, handle: RawHandle, at: usize) -> bool {
        self.told_row(table, handle)
            .is_some_and(|told| told.has(at))
    }

    /// The place of the row `row` names in the order a face is told the rows that stand
    /// ([`Self::next_declared`]): `None` for a row of a table no row of which is told.
    pub fn told_place(row: DeclaredRow) -> Option<usize> {
        let (_, handle) = told_slot(row)?;
        pass_starts(told_pass(row.table)?).checked_add(handle.place())
    }

    /// The first row of the tables `read` at or after place `from` that stands, that `reaches`
    /// those it is told to and is `wanted`, what its declaration tells written into `said`, `from`
    /// moved past it. The places
    /// are the key expressions' first, since an entity or an Interest may name one, then the write
    /// filters', then the entities', one kind to a pass (`told_pass`): the one walk of
    /// what a peer is told of the rows that stand, a face's replay and an Interest's answer alike,
    /// whether it is told each again or the one that was declared, as `telling` says. `None` past
    /// the last, with `said` emptied.
    pub fn next_declared<'t, X: OwedAs<'t>>(
        &'t self,
        from: &mut usize,
        read: ToldPasses,
        reaches: impl Fn(ToldOn) -> bool,
        telling: Telling,
        wanted: impl Fn(ToldTable, RawHandle) -> bool,
        said: &mut Option<X>,
    ) -> Option<DeclaredRow> {
        loop {
            *said = None;
            let row = if *from < FILTERS_AT {
                if !read.reads(KEYEXPRS_PASS) {
                    *from = FILTERS_AT;
                    continue;
                }
                let Some(found) = self
                    .keyexprs
                    .next_headed_from_in(self.keyexprs_lend(), from)
                else {
                    *from = FILTERS_AT;
                    continue;
                };
                let (handle, row) = super::KeyexprRow::of(found);
                if !reaches(row.told_on()) || !wanted(ToldTable::Keyexprs, handle.erase()) {
                    continue;
                }
                DeclaredRow::of(handle)
            } else if *from < ENTITIES_AT {
                let mut at = from.saturating_sub(FILTERS_AT);
                let filters = match read.reads(FILTERS_PASS) {
                    true => self.kept_write_filters(),
                    false => None,
                };
                let Some((handle, row)) = filters.and_then(|rows| rows.next_from(&mut at)) else {
                    *from = ENTITIES_AT;
                    continue;
                };
                *from = FILTERS_AT.saturating_add(at);
                if !row.told_links().is_some_and(|links| reaches(links.into()))
                    || !wanted(ToldTable::Filters, handle.erase())
                {
                    continue;
                }
                DeclaredRow::of(handle)
            } else {
                let into = from.saturating_sub(ENTITIES_AT);
                let before = into.checked_div(ENTITY_PASS_PLACES).unwrap_or(TOKENS_PASS);
                let first = ENTITIES_AT.saturating_add(before.saturating_mul(ENTITY_PASS_PLACES));
                let pass = before.saturating_add(ENTITIES_PASS);
                if pass > TOKENS_PASS {
                    return None;
                }
                if !read.reads(pass) {
                    *from = first.saturating_add(ENTITY_PASS_PLACES);
                    continue;
                }
                let mut at = into.checked_rem(ENTITY_PASS_PLACES).unwrap_or(0);
                let Some((handle, row)) = self.next_entity(&mut at) else {
                    *from = first.saturating_add(ENTITY_PASS_PLACES);
                    continue;
                };
                *from = first.saturating_add(at);
                let table = DeclaredTable::of_listener(row.callback().kind());
                if told_pass(table) != Some(pass)
                    || !reaches(row.links.into())
                    || !wanted(ToldTable::Entities, handle.erase())
                {
                    continue;
                }
                DeclaredRow {
                    table,
                    row: handle.to_bits(),
                }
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
            .is_some_and(|key| key.told() && !key.by_match())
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
                if told_entity(kind, found.stated.origin.get(), found.stated.is_untold()) {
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
        self.told
            .named()
            .places_of(ToldTable::Entities)
            .filter_map(move |place| {
                let (handle, told) = self.told_at(ToldTable::Entities, place)?;
                // A row that went is owed its retraction as such (`first_retraction`).
                if !told.has(at) || told.went() != 0 {
                    return None;
                }
                let row = super::SubscriberHandle::from_bits(handle.to_bits())
                    .and_then(|row| self.subscriber(row))?;
                let kind = row.callback().kind();
                if told_entity(kind, row.stated.origin.get(), row.stated.is_untold()) {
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
        let key = super::text(&row.key.key);
        let (wire, names) = super::retraction_names::<P>(self.keyexprs(), &row.key);
        Some(X::entity_gone(
            declared_kind(table)?,
            row.id,
            names.map(|names| names.names(key)),
            Some(key),
            Some(names.unwrap_or(wire).names(key)),
            row.stated.complete.get(),
        ))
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

    /// Write what the retraction `gone` tells a face into `said`, where it is made; `said` is left as
    /// the caller hands it, empty, for one no peer is told.
    fn say_gone<'t, X: OwedAs<'t>>(gone: Gone<'t>, said: &mut Option<X>) {
        match gone.table {
            DeclaredTable::Keyexprs => {
                if let Ok(id) = ExprId::try_from(gone.id) {
                    *said = Some(X::keyexpr_gone(id));
                }
            }
            DeclaredTable::Interests | DeclaredTable::LivelinessSubscribers => {
                *said = Some(X::interest_ends(gone.id));
            }
            table => {
                if let Some(kind) = declared_kind(table) {
                    *said = Some(X::entity_gone(
                        kind,
                        gone.id,
                        gone.names(),
                        gone.key,
                        gone.wire,
                        gone.complete,
                    ));
                }
            }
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
        for (table, place) in self.told.gone().places() {
            let owed = self
                .told_at(table, place)
                .is_some_and(|(_, told)| told.has(at));
            let Some((row, gone)) = self.gone_at(table, place).filter(|_| owed) else {
                continue;
            };
            let mut said = None;
            Self::say_gone(gone, &mut said);
            if let Some(gone) = said {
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
            ToldPasses::EVERY,
            |_| true,
            Telling::AsMade,
            |table, handle| {
                self.told_row(table, handle)
                    .is_some_and(|told| told.has(at))
            },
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
        Some(X::entity(
            declared_kind(table)?,
            row.id,
            self.named(&row.key, telling),
            row.stated.complete.get(),
            row.stated.origin.get(),
        ))
    }

    /// What the retraction owed of the row `row` names, which went, says ([`Owed::Retraction`]).
    pub fn owed_retraction(&self, row: DeclaredRow) -> Option<Gone<'_>> {
        let (table, handle) = told_slot(row)?;
        self.gone_at(table, handle.place())
            .filter(|(gone, _)| gone.row == row.row)
            .map(|(_, gone)| gone)
    }

    /// The face at `at` took `owed` ([`Self::next_owed`]): a declaration is told to it, a
    /// retraction no more; the slot of a row that went goes once no face is owed its retraction.
    pub fn settle_owed(&mut self, at: usize, owed: Owed) {
        let (Owed::Retraction(row) | Owed::Declared(row)) = owed;
        let Some((table, handle)) = told_slot(row).filter(|_| Self::TOLD_KEPT) else {
            return;
        };
        if let Some(told) = self.told_row(table, handle) {
            told.mark(at, matches!(owed, Owed::Declared(_)));
            let left = told.left();
            self.told_moved(table, handle, left);
        }
    }

    /// The face at `at` was not told the declaration `row` names after all, which it is held as told
    /// ([`Self::settle_owed`]) and whose link had no room for it: it owes no retraction to that face.
    // Out of line: reached by a refusal alone.
    #[cold]
    #[inline(never)]
    pub fn unsettle(&mut self, at: usize, row: DeclaredRow) {
        let Some((table, handle)) = told_slot(row).filter(|_| Self::TOLD_KEPT) else {
            return;
        };
        if let Some(told) = self.told_row(table, handle) {
            told.mark(at, false);
            let left = told.left();
            self.told_moved(table, handle, left);
        }
    }

    /// The told set of the row `handle` names of `table` was written, and left as `left` says, which
    /// its writer reads off the row it wrote: a row that went and is told to no face any more owes its
    /// retraction to none, so its slot is let go of.
    fn told_moved(&mut self, table: ToldTable, handle: RawHandle, left: Left) {
        self.told.name(table, handle.place(), left == Left::Told);
        if left == Left::Paid {
            self.pay_debt(table, handle);
        }
    }

    /// The declaration `row` names is held as told to no face, so whoever tells it next tells it
    /// to each: what a redeclaration of a row begins with. The caller tells it, or marks it owed
    /// ([`Self::owe`]), before the tables are let go of.
    pub fn untell(&mut self, row: DeclaredRow) {
        self.tell_faces(row, Default::default());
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
        // The set is asked anew for each row: a face taken out of a told set may take the row out of
        // the rows named.
        let mut from = 0usize;
        while let Some((table, place)) = self.told.named().next_from(&mut from) {
            let held = self
                .told_at(table, place)
                .filter(|(_, told)| told.has(at))
                .map(|(handle, told)| {
                    told.mark(at, false);
                    (handle, told.left())
                });
            if let Some((handle, left)) = held {
                self.told_moved(table, handle, left);
            }
        }
        self.told.forget(at);
    }

    /// The declaration `row` names is held as told to the faces of `faces` alone: what a
    /// declaration the peers are asked by later marks, so no writer tells it before then
    /// ([`Self::untell`]).
    // Out of line: each declaring body calls it, and inlined there it costs each more than its
    // call.
    #[inline(never)]
    pub fn tell_faces(&mut self, row: DeclaredRow, faces: FacesOf<F>) {
        let Some((table, handle)) = told_slot(row).filter(|_| Self::TOLD_KEPT) else {
            return;
        };
        if let Some(told) = self.told_row(table, handle) {
            F::Told::tell(told, &faces);
            let left = told.left();
            self.told_moved(table, handle, left);
        }
    }

    /// Whether a row finds room in `table`, which is `full` or not: a full table whose slots
    /// are held for retractions owed refuses it as waiting on them, one whose rows all stand as
    /// full.
    pub(super) fn table_room(&self, table: ToldTable, full: bool) -> Result<(), RegisterError> {
        if !full {
            return Ok(());
        }
        if Self::TOLD_KEPT && self.told.gone().places_of(table).next().is_some() {
            return Err(RegisterError::RetractionsOwed);
        }
        Err(RegisterError::TableFull)
    }

    /// Whether what holds the row `row` names in its slot is the retraction it owes alone: it went, no
    /// call of it runs, and nothing else keeps it.
    pub(super) fn held_by_debt(&self, row: DeclaredRow) -> bool {
        if !Self::TOLD_KEPT {
            return false;
        }
        let Some((table, handle)) = told_slot(row) else {
            return false;
        };
        if self
            .told_row(table, handle)
            .is_none_or(|told| told.went() == 0)
        {
            return false;
        }
        match table {
            ToldTable::Keyexprs => {
                Handle::from_bits(row.row)
                    .and_then(|handle| self.keyexprs().retired_head(handle))
                    // SAFETY: the head of a row the table borrowed here holds in its slot: its count is an
                    // atomic word.
                    .is_some_and(|head| unsafe { head.as_ref() }.holds() == 0)
            }
            // Its callback is taken as it goes, or by the last of its calls.
            #[cfg(feature = "told-rows")]
            ToldTable::Entities => self
                .subscribers()
                .held_at(handle.place())
                .is_some_and(|(_, row, _)| row.callback.closed() && !row.closed_for_its_key()),
            #[cfg(not(feature = "told-rows"))]
            ToldTable::Entities => false,
            ToldTable::Filters => true,
        }
    }

    /// The row `handle` names of `table` is told to no face any more: where it went, its retraction is
    /// owed no more and the pin that held it for that given back, the row dropped with its last. Nothing
    /// for a row that stands.
    fn pay_debt(&mut self, table: ToldTable, handle: RawHandle) {
        // The told set of a row, borrowed apart from what is read over all of them.
        let paid = match table {
            ToldTable::Keyexprs => {
                let lend = self.keyexprs_lend();
                self.keyexprs
                    .lend_ref(lend)
                    .held_at(handle.place())
                    .is_some_and(|(_, row, _)| self.told.paid(table, handle.place(), &row.faces))
            }
            ToldTable::Entities => {
                let lend = self.subscribers_lend();
                self.subscribers
                    .lend_ref(lend)
                    .held_at(handle.place())
                    .is_some_and(|(_, row, _)| self.told.paid(table, handle.place(), &row.told))
            }
            ToldTable::Filters => {
                let lend = self.write_filters_lend();
                <F::FilterPresence as Presence>::get::<WriteFilters<P>>(&self.write_filters)
                    .and_then(|filters| filters.lend_ref(lend).held_at(handle.place()))
                    .is_some_and(|(_, row, _)| self.told.paid(table, handle.place(), &row.told))
            }
        };
        if !paid {
            return;
        }
        let bits = handle.to_bits();
        // An entity's callback was taken as it went, or by the last of its calls, so what is dropped
        // here, under the session's lock, is the row's key alone.
        match table {
            ToldTable::Keyexprs => {
                let _ = Handle::from_bits(bits).map(|row| self.keyexprs_mut().release(row));
            }
            ToldTable::Entities => {
                let _ = Handle::from_bits(bits).map(|row| self.subscribers_mut().release(row));
            }
            ToldTable::Filters => {
                let _ = Handle::from_bits(bits)
                    .and_then(|row| Some(self.kept_write_filters_mut()?.release(row)));
            }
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
    /// its key whole, where its row handed it, and the declaration and the rest of the key it is
    /// named by to a peer whose retractions always name one, as a group's do; `complete` whether a
    /// queryable answered for the whole of its key.
    fn entity_gone(
        kind: DeclaredKind,
        id: EntityId,
        names: Option<(ExprId, &'t str)>,
        key: Option<&'t str>,
        wire: Option<(ExprId, &'t str)>,
        complete: bool,
    ) -> Self;

    /// The Interest of `id` ends: a write filter's or a liveliness subscriber's.
    fn interest_ends(id: EntityId) -> Self;
}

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

#[cfg(all(test, feature = "told-rows"))]
mod tests;
