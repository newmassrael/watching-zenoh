// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The read-only table of a closed key set: every key an image handles, numbered, and for each key
//! the entities a message on it reaches.
//!
//! # What it is
//!
//! An image that knows its keys when it is built declares them once. The build derives, from that
//! declaration, the answers the receive path would otherwise compute from text: a [`KeyId`] for
//! every key, and for every key and every [`EntityKind`] the [`Selection`] of entities whose
//! pattern intersects it. This module is the table and the reads of it; it counts and indexes
//! only. It reads no clock, allocates nothing and owns no memory: the arrays are `static`, written
//! by `scripts/lib/wz_key_set.py`, and [`KeyCatalogue`] borrows them.
//!
//! # The rules it states once
//!
//! * Keys are sorted by their bytes and unique, and a [`KeyId`] is a key's place in that order, so
//!   [`KeyCatalogue::find_exact`] is a binary search and a key's id does not depend on the order
//!   the keys were declared in.
//! * A selection is one entity kind's entities, in entity order, with no repeat.
//! * An entity is a kind and a key, declared once. An [`EntityId`] is its row in the entity table,
//!   and the rows ascend by kind and then key, so [`KeyCatalogue::find_entity`] is a binary search.
//! * A text that is not in the table is [`None`], which is what a closed image refuses; this
//!   module does not decide what a refusal does.
//! * What a selection contains is the intersection the glob matcher answers
//!   ([`crate::keyexpr_match::keyexpr_intersects_text`]); the model test of
//!   `tests/it/files/key_catalogue_model.rs` compares every selection of a generated table with it.
//!
//! # A bad table is a build error
//!
//! [`KeyCatalogue::try_new`] is a `const fn` that checks every property above and answers with the
//! reason, so a [`KeyCatalogue`] that exists is one whose reads cannot go out of range. The generated
//! table is built by it in a `const` of the image's own crate, which stops the build on a refusal:
//! a table the generator wrote wrongly is a build error there, and this crate holds no panic for it.

use core::marker::PhantomData;
use core::num::NonZeroU32;
use core::ptr::NonNull;

/// How many [`EntityKind`]s there are: the width of a key's row of the selection table.
pub const KINDS: usize = 5;

// Every number of a table is an index of memory.
const _: () = assert!(usize::BITS >= u32::BITS);

/// Whether a table numbers `count` things, each below `u32::MAX`.
const fn numbers(count: usize) -> bool {
    count as u64 <= u32::MAX as u64
}

/// What an entity is. One byte, its index ([`Self::index`]), so a table a program lays out in C
/// is read in place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum EntityKind {
    /// Puts samples on a key.
    Publisher,
    /// Receives the samples on the keys its pattern intersects.
    Subscriber,
    /// Answers the queries on the keys its pattern intersects.
    Queryable,
    /// Asks queries on the keys its pattern intersects.
    Querier,
    /// A liveliness token.
    LivelinessToken,
}

impl EntityKind {
    /// Every kind, in index order.
    pub const ALL: [EntityKind; KINDS] = [
        EntityKind::Publisher,
        EntityKind::Subscriber,
        EntityKind::Queryable,
        EntityKind::Querier,
        EntityKind::LivelinessToken,
    ];

    /// The kind at `index` of [`Self::ALL`], `None` past the last: how a byte a program wrote is
    /// judged before it is read as a kind.
    pub const fn of_index(index: u8) -> Option<Self> {
        match index {
            0 => Some(EntityKind::Publisher),
            1 => Some(EntityKind::Subscriber),
            2 => Some(EntityKind::Queryable),
            3 => Some(EntityKind::Querier),
            4 => Some(EntityKind::LivelinessToken),
            _ => None,
        }
    }

    /// The kind's place in [`Self::ALL`], which is its column in the selection table.
    pub const fn index(self) -> usize {
        match self {
            EntityKind::Publisher => 0,
            EntityKind::Subscriber => 1,
            EntityKind::Queryable => 2,
            EntityKind::Querier => 3,
            EntityKind::LivelinessToken => 4,
        }
    }
}

/// A key of the set: its place in the sorted key table. Laid out as a `u32`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(transparent)]
pub struct KeyId(u32);

impl KeyId {
    /// The key at `index` of the table. A value no table has is refused by the table's reads, not
    /// here.
    pub const fn new(index: u32) -> Self {
        Self(index)
    }

    /// The key's place in the sorted key table.
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

/// The key of the set a message is judged by ([`KeyCatalogue::key_of_message`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageKey {
    /// The message's own key, which the set states.
    Stated(KeyId),
    /// The key the message's is made of, one the library derives of an advanced entity's own. The
    /// message is on neither that key nor any other the set numbers, so what it reaches is matched
    /// by its text.
    DerivedOf(KeyId),
}

/// An entity of the image: its row in the entity table. Laid out as a `u32`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(transparent)]
pub struct EntityId(u32);

impl EntityId {
    /// The entity at `index` of the table.
    pub const fn new(index: u32) -> Self {
        Self(index)
    }

    /// The entity's row in the entity table.
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

/// What a table numbers: a key or an entity, by its place.
pub trait Numbered: Copy {
    /// The one at `place`.
    fn at(place: u32) -> Self;
    /// Its place.
    fn place(self) -> u32;
}

impl Numbered for KeyId {
    fn at(place: u32) -> Self {
        Self(place)
    }
    fn place(self) -> u32 {
        self.0
    }
}

impl Numbered for EntityId {
    fn at(place: u32) -> Self {
        Self(place)
    }
    fn place(self) -> u32 {
        self.0
    }
}

/// A key or an entity of a table kept in RAM, or none, in the four bytes of its place, where an
/// [`Option`] of one takes eight. It keeps one past the place: no table numbers `u32::MAX`
/// ([`TableError::TooLarge`]), so one is none that no table has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Kept<Id> {
    past: Option<NonZeroU32>,
    of: PhantomData<Id>,
}

impl<Id: Numbered> Kept<Id> {
    /// None kept.
    pub const NONE: Self = Self {
        past: None,
        of: PhantomData,
    };

    /// `id`, kept.
    pub fn of(id: Option<Id>) -> Self {
        Self {
            past: id.and_then(|id| NonZeroU32::new(id.place().wrapping_add(1))),
            of: PhantomData,
        }
    }

    /// What is kept.
    pub fn get(self) -> Option<Id> {
        self.past.map(|past| Id::at(past.get().wrapping_sub(1)))
    }
}

/// One row of the entity table: what an entity is, the set of links it is declared on and the key
/// it is declared on. Laid out as C lays out a struct of a `uint32_t`, a `uint16_t` and two
/// `uint8_t`, so a table a program lays out in C is read in place once its kinds are judged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(C)]
pub struct EntityRow {
    /// The key its pattern is: the entity's pattern is that key's text.
    pub key: KeyId,
    /// The number of the set of links the entity is declared on, in the table of sets its session
    /// holds, from 1; 0 for none, which leaves the entity every link. The set is the entity's own,
    /// so two entities whose keys overlap keep sets of their own.
    pub link_set: u16,
    /// What the entity is.
    pub kind: EntityKind,
    /// Zero.
    reserved: u8,
}

impl EntityRow {
    /// A row for an entity of `kind` declared on `key`, on no set of links.
    pub const fn new(kind: EntityKind, key: KeyId) -> Self {
        Self {
            kind,
            reserved: 0,
            link_set: 0,
            key,
        }
    }

    /// The row declared on the set numbered `link_set` (0 for none).
    pub const fn on_link_set(self, link_set: u16) -> Self {
        Self { link_set, ..self }
    }
}

/// The entities one key and one kind reach: a view into the table, in entity order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Selection<'a> {
    members: &'a [EntityId],
}

impl<'a> Selection<'a> {
    /// How many entities are selected.
    pub const fn len(&self) -> usize {
        self.members.len()
    }

    /// Whether no entity is selected.
    pub const fn is_empty(&self) -> bool {
        self.members.is_empty()
    }

    /// The selected entities, in entity order.
    pub const fn as_slice(&self) -> &'a [EntityId] {
        self.members
    }

    /// The selected entities, in entity order.
    pub fn iter(&self) -> impl Iterator<Item = EntityId> + 'a {
        self.members.iter().copied()
    }

    /// Whether `entity` is selected.
    pub fn contains(&self, entity: EntityId) -> bool {
        self.members.binary_search(&entity).is_ok()
    }
}

/// Why a table is not one: the first property it breaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableError {
    /// More keys, entities or bytes of text than a `u32` numbers.
    TooLarge,
    /// A key's end is before the previous key's, or past the end of the text.
    KeyEnds,
    /// A key is empty, or does not end where a character does.
    KeyText,
    /// Two neighbouring keys are not in strictly rising byte order.
    KeyOrder,
    /// The selection offsets are not one more than the number of cells, do not start at 0, fall,
    /// or do not end at the number of members.
    Offsets,
    /// An entity's key is not a key of the table.
    EntityKey,
    /// The entities are not strictly ascending by kind and then key, which is what
    /// [`KeyCatalogue::find_entity`] searches on and what makes an entity declared once.
    EntityOrder,
    /// A selection names an entity that is not in the table, or names kinds mixed, or repeats or
    /// reorders entities.
    Members,
}

impl TableError {
    /// The reason in words, for the build error a bad table is.
    pub const fn describe(self) -> &'static str {
        match self {
            TableError::TooLarge => {
                "a key catalogue holds at most 4294967295 keys, entities and bytes of text"
            }
            TableError::KeyEnds => "a key catalogue's key ends are not rising within the text",
            TableError::KeyText => "a key catalogue's key is empty or splits a character",
            TableError::KeyOrder => "a key catalogue's keys are not strictly sorted by their bytes",
            TableError::Offsets => "a key catalogue's selection offsets do not cover its members",
            TableError::EntityKey => "a key catalogue's entity names a key that is not in it",
            TableError::EntityOrder => {
                "a key catalogue's entities are not strictly ascending by kind and key"
            }
            TableError::Members => {
                "a key catalogue's selection names an unknown, repeated, misordered or foreign entity"
            }
        }
    }
}

/// The table of a closed key set. See the module note.
///
/// The five slices are the generated arrays:
///
/// * `text` is every key's bytes joined in key order, and `ends[i]` is where key `i` ends in it
///   (it starts where key `i - 1` ends, the first at 0);
/// * `offsets` has `keys * KINDS + 1` entries, and the selection of key `k` and kind `c` is
///   `members[offsets[k * KINDS + c]..offsets[k * KINDS + c + 1]]`;
/// * `entities` is the entity table.
#[derive(Debug, Clone, Copy)]
pub struct KeyCatalogue<'a> {
    text: &'a str,
    ends: &'a [u32],
    offsets: Offsets<'a>,
    members: &'a [EntityId],
    entities: &'a [EntityRow],
    /// What answers the lookups of the table ([`Lookups`]), none for the table of no key, in which
    /// every lookup finds nothing.
    lookups: Option<&'static Lookups>,
}

/// The selection offsets of a table, held by where they start: a table of `keys` keys has
/// `keys * KINDS + 1` of them, so their number is not kept, and the table of no key holds none.
#[derive(Debug, Clone, Copy)]
struct Offsets<'a> {
    start: Option<NonNull<u32>>,
    of: PhantomData<&'a [u32]>,
}

// SAFETY: the offsets are a shared borrow of `u32`s, which is both.
unsafe impl Send for Offsets<'_> {}
// SAFETY: as above.
unsafe impl Sync for Offsets<'_> {}

/// The lookups a closed gate and a router ask of a table, by pointer. [`KeyCatalogue::try_new`]
/// alone names the searches of a table, so a program that states no key set refers to none of
/// their bodies, whatever its `key-set` policy.
#[derive(Debug)]
struct Lookups {
    find_exact: fn(&KeyCatalogue<'_>, &str) -> Option<KeyId>,
    find_entity: fn(&KeyCatalogue<'_>, EntityKind, KeyId) -> Option<EntityId>,
    key_of_message: fn(&KeyCatalogue<'_>, &str) -> Option<MessageKey>,
    is_met_by: fn(&KeyCatalogue<'_>, &str) -> bool,
}

/// The lookups of a table a program states.
const STATED: &Lookups = &Lookups {
    find_exact: |table, text| table.search_key(text),
    find_entity: |table, kind, key| table.search_entity(kind, key),
    key_of_message: |table, text| table.search_message(text),
    is_met_by: |table, declared| table.search_met(declared),
};

impl<'a> KeyCatalogue<'a> {
    /// The table over the generated arrays, or why they are not one.
    pub const fn try_new(
        text: &'a str,
        ends: &'a [u32],
        offsets: &'a [u32],
        members: &'a [EntityId],
        entities: &'a [EntityRow],
    ) -> Result<Self, TableError> {
        let mut table = Self {
            text,
            ends,
            offsets: Offsets {
                start: None,
                of: PhantomData,
            },
            members,
            entities,
            lookups: Some(STATED),
        };
        match table.check(offsets) {
            Ok(()) => {
                // SAFETY: a slice's pointer is not null. The check above took as many offsets as
                // [`Self::offsets`] reads back of the start.
                table.offsets.start =
                    Some(unsafe { NonNull::new_unchecked(offsets.as_ptr().cast_mut()) });
                Ok(table)
            }
            Err(error) => Err(error),
        }
    }

    /// The arrays the table is over, as [`Self::try_new`] takes them.
    pub const fn arrays(
        &self,
    ) -> (
        &'a str,
        &'a [u32],
        &'a [u32],
        &'a [EntityId],
        &'a [EntityRow],
    ) {
        let Self {
            text,
            ends,
            offsets: _,
            members,
            entities,
            lookups: _,
        } = *self;
        (text, ends, self.offsets(), members, entities)
    }

    /// The selection offsets, none for the table of no key.
    const fn offsets(&self) -> &'a [u32] {
        match self.offsets.start {
            // SAFETY: [`Self::try_new`] set the start of offsets it took for this number of keys,
            // borrowed for `'a`, and neither has changed since.
            Some(start) => unsafe {
                core::slice::from_raw_parts(
                    start.as_ptr(),
                    self.ends.len().saturating_mul(KINDS).saturating_add(1),
                )
            },
            None => &[],
        }
    }

    /// The table of no key, in which nothing is found. It holds no row of offsets either, which a
    /// table [`Self::try_new`] takes has and nothing reads past a key: with none the constant names
    /// no address, so a library lays it out in its read-only data.
    pub const EMPTY: KeyCatalogue<'static> = KeyCatalogue {
        text: "",
        ends: &[],
        offsets: Offsets {
            start: None,
            of: PhantomData,
        },
        members: &[],
        entities: &[],
        lookups: None,
    };

    /// How many keys the set has.
    pub const fn key_count(&self) -> usize {
        self.ends.len()
    }

    /// How many entities the image declares.
    pub const fn entity_count(&self) -> usize {
        self.entities.len()
    }

    /// The key's text. The empty text for an id that is not in the table.
    pub fn text(&self, key: KeyId) -> &'a str {
        match self.span(key.index()) {
            Some((start, end)) => self.text.get(start..end).unwrap_or(""),
            None => "",
        }
    }

    /// Whether the key is a pattern (it has a wildcard) and not one concrete key.
    pub fn is_wildcard(&self, key: KeyId) -> bool {
        crate::keyexpr_match::is_wild(self.text(key))
    }

    /// The id of the key spelled exactly `text`: `None` when `text` is not a key of the set, which
    /// is the answer a closed image refuses on. Text is compared as it lies; nothing is split.
    pub fn find_exact(&self, text: &str) -> Option<KeyId> {
        self.lookups.and_then(|by| (by.find_exact)(self, text))
    }

    /// [`Self::find_exact`] of a stated table.
    fn search_key(&self, text: &str) -> Option<KeyId> {
        let target = text.as_bytes();
        let mut low = 0usize;
        let mut high = self.ends.len();
        while low < high {
            // `low < high`: neither the difference nor the sum wraps.
            let middle = low.saturating_add(high.saturating_sub(low) / 2);
            let (start, end) = self.span(middle)?;
            let key = self.text.as_bytes().get(start..end)?;
            match key.cmp(target) {
                core::cmp::Ordering::Equal => return Some(KeyId::new(u32::try_from(middle).ok()?)),
                core::cmp::Ordering::Less => low = middle.saturating_add(1),
                core::cmp::Ordering::Greater => high = middle,
            }
        }
        None
    }

    /// The key of the set a message on `text` is judged by: `text` itself where the set states it,
    /// else the key it is made of, where the library derives such a key of an advanced entity's own
    /// ([`crate::advanced_key::base_of_derived_key`]), as it holds ids no list can state ahead.
    /// `None` for a key the set does not admit. Every reader of a peer's message on a closed key set
    /// asks this one rule.
    pub fn key_of_message(&self, text: &str) -> Option<MessageKey> {
        self.lookups.and_then(|by| (by.key_of_message)(self, text))
    }

    /// [`Self::key_of_message`] of a stated table.
    fn search_message(&self, text: &str) -> Option<MessageKey> {
        if let Some(key) = self.search_key(text) {
            return Some(MessageKey::Stated(key));
        }
        let base = crate::advanced_key::base_of_derived_key(text)?;
        self.search_key(base).map(MessageKey::DerivedOf)
    }

    /// Whether an entity a peer declares on `declared` may reach this image: `declared` is a key a
    /// message is taken on ([`Self::key_of_message`]), or a pattern that meets a key of the set, as
    /// the glob matcher answers it, or a key the library derives of one
    /// ([`crate::advanced_key::base_of_derived_pattern`]). Every reader of a peer's declaration on a
    /// closed key set asks this one rule.
    pub fn is_met_by(&self, declared: &str) -> bool {
        self.lookups
            .is_some_and(|by| (by.is_met_by)(self, declared))
    }

    /// [`Self::is_met_by`] of a stated table.
    fn search_met(&self, declared: &str) -> bool {
        use crate::keyexpr_match::keyexpr_intersects_text;
        if self.search_message(declared).is_some() {
            return true;
        }
        let part_of = crate::advanced_key::base_of_derived_pattern(declared);
        self.keys().any(|key| {
            keyexpr_intersects_text(declared, key)
                || part_of.is_some_and(|base| keyexpr_intersects_text(base, key))
        })
    }

    /// The text of every key of the set, in key order.
    fn keys(&self) -> impl Iterator<Item = &'a str> + '_ {
        let text = self.text;
        let mut start = 0usize;
        self.ends.iter().filter_map(move |&end| {
            let end = end as usize;
            text.get(core::mem::replace(&mut start, end)..end)
        })
    }

    /// The entity at `entity`, or `None` for an id that is not in the table.
    pub fn entity(&self, entity: EntityId) -> Option<EntityRow> {
        self.entities.get(entity.index()).copied()
    }

    /// The entity of `kind` declared on exactly `key`, if the image declares one: the question a
    /// local declaration asks, where [`Self::selection`] answers the one a message asks. A binary
    /// search, since entities are ascending by kind and then key.
    pub fn find_entity(&self, kind: EntityKind, key: KeyId) -> Option<EntityId> {
        self.lookups
            .and_then(|by| (by.find_entity)(self, kind, key))
    }

    /// [`Self::find_entity`] of a stated table.
    fn search_entity(&self, kind: EntityKind, key: KeyId) -> Option<EntityId> {
        let wanted = (kind.index(), key.index());
        let row = self
            .entities
            .binary_search_by(|row| (row.kind.index(), row.key.index()).cmp(&wanted))
            .ok()?;
        Some(EntityId::new(u32::try_from(row).ok()?))
    }

    /// The row of the entity of `kind` declared on the key spelled exactly `text`, if the image
    /// declares one: [`Self::find_exact`], then [`Self::find_entity`].
    pub fn declared(&self, kind: EntityKind, text: &str) -> Option<EntityRow> {
        self.entity(self.find_entity(kind, self.find_exact(text)?)?)
    }

    /// The entities of `kind` whose pattern intersects `key`, in entity order: two reads of the
    /// offsets and one slice. Empty for an id that is not in the table.
    pub fn selection(&self, key: KeyId, kind: EntityKind) -> Selection<'a> {
        let members = self
            .cell(key, kind)
            .and_then(|cell| match self.offsets().get(cell..) {
                Some(&[from, to, ..]) => self.members.get(from as usize..to as usize),
                _ => None,
            })
            .unwrap_or(&[]);
        Selection { members }
    }

    /// The selection table's cell of `key` and `kind`, for a key of the table.
    fn cell(&self, key: KeyId, kind: EntityKind) -> Option<usize> {
        if key.index() >= self.ends.len() {
            return None;
        }
        key.index().checked_mul(KINDS)?.checked_add(kind.index())
    }

    /// Where key `index` starts and ends in the text.
    fn span(&self, index: usize) -> Option<(usize, usize)> {
        let end = *self.ends.get(index)? as usize;
        let start = match index.checked_sub(1) {
            None => 0,
            Some(previous) => *self.ends.get(previous)? as usize,
        };
        Some((start, end))
    }

    /// Every property of the module note, in the order [`TableError`] lists them.
    const fn check(&self, offsets: &[u32]) -> Result<(), TableError> {
        let keys = self.ends.len();
        if !numbers(keys) || !numbers(self.entities.len()) || !numbers(self.text.len()) {
            return Err(TableError::TooLarge);
        }
        if let Err(error) = self.check_keys() {
            return Err(error);
        }
        if let Err(error) = self.check_entities() {
            return Err(error);
        }
        self.check_selections(offsets)
    }

    const fn check_keys(&self) -> Result<(), TableError> {
        let bytes = self.text.as_bytes();
        let mut ends = self.ends;
        let mut start = 0usize;
        // The key before this one; empty only before the first, since a key is never empty.
        let mut previous: &[u8] = &[];
        while let [end, rest @ ..] = ends {
            let end = *end as usize;
            if end < start || end > bytes.len() {
                return Err(TableError::KeyEnds);
            }
            if end == start {
                return Err(TableError::KeyText);
            }
            // `start < end <= bytes.len()`, checked above.
            let (head, _) = bytes.split_at(end);
            let (_, key) = head.split_at(start);
            if core::str::from_utf8(key).is_err() {
                return Err(TableError::KeyText);
            }
            if !previous.is_empty() && !bytes_less(previous, key) {
                return Err(TableError::KeyOrder);
            }
            previous = key;
            start = end;
            ends = rest;
        }
        if start != bytes.len() {
            return Err(TableError::KeyEnds);
        }
        Ok(())
    }

    const fn check_entities(&self) -> Result<(), TableError> {
        let mut rows = self.entities;
        let mut before: Option<EntityRow> = None;
        while let [this, rest @ ..] = rows {
            if this.key.index() >= self.ends.len() {
                return Err(TableError::EntityKey);
            }
            if let Some(before) = before {
                let ascending = before.kind.index() < this.kind.index()
                    || (before.kind.index() == this.kind.index()
                        && before.key.index() < this.key.index());
                if !ascending {
                    return Err(TableError::EntityOrder);
                }
            }
            before = Some(*this);
            rows = rest;
        }
        Ok(())
    }

    const fn check_selections(&self, offsets: &[u32]) -> Result<(), TableError> {
        let Some(cells) = self.ends.len().checked_mul(KINDS) else {
            return Err(TableError::Offsets);
        };
        let [first, cell_ends @ ..] = offsets else {
            return Err(TableError::Offsets);
        };
        let [.., last] = offsets else {
            return Err(TableError::Offsets);
        };
        if cell_ends.len() != cells || *first != 0 || *last as usize != self.members.len() {
            return Err(TableError::Offsets);
        }
        let mut from = 0usize;
        let mut kind = 0usize;
        let mut rest = cell_ends;
        while let [to, tail @ ..] = rest {
            let to = *to as usize;
            if to < from || to > self.members.len() {
                return Err(TableError::Offsets);
            }
            // `from <= to <= self.members.len()`, checked above.
            let (head, _) = self.members.split_at(to);
            let (_, mut selected) = head.split_at(from);
            let mut before: Option<usize> = None;
            while let [member, more @ ..] = selected {
                let member = member.index();
                if member >= self.entities.len() {
                    return Err(TableError::Members);
                }
                let (_, from_member) = self.entities.split_at(member);
                let [row, ..] = from_member else {
                    return Err(TableError::Members);
                };
                if row.kind.index() != kind {
                    return Err(TableError::Members);
                }
                if let Some(before) = before {
                    if before >= member {
                        return Err(TableError::Members);
                    }
                }
                before = Some(member);
                selected = more;
            }
            // The next cell's kind: the cells of a key run through the kinds in order.
            kind = kind.wrapping_add(1);
            if kind == KINDS {
                kind = 0;
            }
            from = to;
            rest = tail;
        }
        Ok(())
    }
}

/// Whether `a` sorts strictly before `b` by bytes, which `Ord` on slices is not in a `const`.
const fn bytes_less(a: &[u8], b: &[u8]) -> bool {
    let (mut a, mut b) = (a, b);
    while let ([x, a_rest @ ..], [y, b_rest @ ..]) = (a, b) {
        if *x != *y {
            return *x < *y;
        }
        a = a_rest;
        b = b_rest;
    }
    a.len() < b.len()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    // Three keys, "a", "a/b" and "a/*", sorted by bytes: "a" < "a/*" < "a/b" ('*' is 0x2A, 'b' is
    // 0x62). Entities: 0 a publisher on "a/b", 1 a subscriber on "a/*" and 2 a queryable on "a".
    const TEXT: &str = "aa/*a/b";
    const ENDS: [u32; 3] = [1, 4, 7];
    const ENTITIES: [EntityRow; 3] = [
        EntityRow::new(EntityKind::Publisher, KeyId::new(2)),
        EntityRow::new(EntityKind::Subscriber, KeyId::new(1)),
        EntityRow::new(EntityKind::Queryable, KeyId::new(0)),
    ];
    // A key's cells are publisher, subscriber, queryable, querier, token. What each holds:
    //   key 0 "a":   [] [] [2] [] []
    //   key 1 "a/*": [0] [1] [] [] []   (the publisher on "a/b" intersects "a/*")
    //   key 2 "a/b": [0] [1] [] [] []
    const OFFSETS: [u32; 16] = [0, 0, 0, 1, 1, 1, 2, 3, 3, 3, 3, 4, 5, 5, 5, 5];
    const MEMBERS: [EntityId; 5] = [
        EntityId::new(2),
        EntityId::new(0),
        EntityId::new(1),
        EntityId::new(0),
        EntityId::new(1),
    ];
    /// The three-key table of these tests, for the tests of what is built on a catalogue.
    pub(crate) const TABLE: KeyCatalogue<'static> =
        match KeyCatalogue::try_new(TEXT, &ENDS, &OFFSETS, &MEMBERS, &ENTITIES) {
            Ok(table) => table,
            Err(_) => panic!("the test table is a table"),
        };

    fn rebuilt(
        text: &str,
        ends: &[u32],
        offsets: &[u32],
        members: &[EntityId],
    ) -> Result<usize, TableError> {
        KeyCatalogue::try_new(text, ends, offsets, members, &ENTITIES).map(|t| t.key_count())
    }

    /// Each kind is read back from its index and nothing past the last is a kind, and a row is
    /// laid out as C lays out a `uint32_t`, a `uint16_t` and two `uint8_t`. Turned red by an index that names
    /// another kind, a byte past 4 read as one, or a row laid out by Rust's own rule.
    #[test]
    fn a_kind_is_read_off_its_index_and_a_row_is_laid_out_as_c_lays_it() {
        for kind in EntityKind::ALL {
            let index = u8::try_from(kind.index()).expect("five kinds");
            assert_eq!(EntityKind::of_index(index), Some(kind));
            assert_eq!(kind as u8, index);
        }
        assert_eq!(EntityKind::of_index(5), None);
        assert_eq!(EntityKind::of_index(u8::MAX), None);
        assert_eq!(core::mem::size_of::<EntityRow>(), 8);
        assert_eq!(core::mem::align_of::<EntityRow>(), 4);
        assert_eq!(core::mem::offset_of!(EntityRow, key), 0);
        assert_eq!(core::mem::offset_of!(EntityRow, link_set), 4);
        assert_eq!(core::mem::offset_of!(EntityRow, kind), 6);
        assert_eq!(core::mem::offset_of!(EntityRow, reserved), 7);
        assert_eq!(core::mem::size_of::<EntityId>(), 4);
        assert_eq!(core::mem::size_of::<KeyId>(), 4);
    }

    /// A kept id takes the memory of its place and is read back as it was kept, the first place among
    /// them, and none is none. Turned red by a kept id that reads the first place as none, or takes a
    /// word beside it.
    #[test]
    fn a_kept_id_is_read_back_in_the_memory_of_its_place() {
        assert_eq!(core::mem::size_of::<Kept<EntityId>>(), 4);
        assert_eq!(core::mem::size_of::<Kept<KeyId>>(), 4);
        for place in [0, 1, u32::from(u16::MAX) + 1, u32::MAX - 1] {
            let key = Some(KeyId::new(place));
            assert_eq!(Kept::of(key).get(), key);
            let entity = Some(EntityId::new(place));
            assert_eq!(Kept::of(entity).get(), entity);
        }
        assert_eq!(Kept::<KeyId>::of(None), Kept::NONE);
        assert_eq!(Kept::<KeyId>::NONE.get(), None);
    }

    /// A table of more keys and more text than sixteen bits number is one, and its last key is found,
    /// read and selected as any. Turned red by a number of a table kept in sixteen bits.
    #[test]
    fn a_table_past_sixteen_bits_is_read_to_its_last_key() {
        const KEYS: u32 = 70_000;
        let key = |index: u32| alloc::format!("k/{index:06}");
        let text: alloc::string::String = (0..KEYS).map(key).collect();
        let ends: alloc::vec::Vec<u32> = (1..=KEYS).map(|count| count * 8).collect();
        let last = KeyId::new(KEYS - 1);
        let entities = [EntityRow::new(EntityKind::Subscriber, last)];
        // The last key's cells alone hold a member, from its subscriber cell on.
        let cells = KEYS as usize * KINDS;
        let mut offsets = alloc::vec![0u32; cells + 1];
        offsets[cells - KINDS + EntityKind::Subscriber.index() + 1..].fill(1);
        let members = [EntityId::new(0)];
        let table = KeyCatalogue::try_new(&text, &ends, &offsets, &members, &entities)
            .expect("a table of 70000 keys");
        assert_eq!(table.find_exact("k/069999"), Some(last));
        assert_eq!(table.text(last), "k/069999");
        assert_eq!(
            table.selection(last, EntityKind::Subscriber).as_slice(),
            &members
        );
        assert_eq!(
            table.find_entity(EntityKind::Subscriber, last),
            Some(EntityId::new(0))
        );
        assert_eq!(table.find_exact("k/070000"), None);
    }

    /// A row is made on no set of links and keeps the number it is put on, its kind and key
    /// unchanged. Turned red by a `new` that names a set, or an `on_link_set` that drops the
    /// number or moves another field.
    #[test]
    fn a_row_names_no_set_until_it_is_put_on_one() {
        let row = EntityRow::new(EntityKind::Querier, KeyId::new(7));
        assert_eq!(row.link_set, 0);
        let on = row.on_link_set(3);
        assert_eq!(
            (on.kind, on.link_set, on.key),
            (EntityKind::Querier, 3, KeyId::new(7))
        );
        assert_eq!(on.on_link_set(0), row);
    }

    #[test]
    fn reads_what_the_arrays_say() {
        assert_eq!(TABLE.key_count(), 3);
        assert_eq!(TABLE.entity_count(), 3);
        assert_eq!(TABLE.text(KeyId::new(0)), "a");
        assert_eq!(TABLE.text(KeyId::new(1)), "a/*");
        assert_eq!(TABLE.text(KeyId::new(2)), "a/b");
        assert!(!TABLE.is_wildcard(KeyId::new(0)));
        assert!(TABLE.is_wildcard(KeyId::new(1)));
        let selected = TABLE.selection(KeyId::new(2), EntityKind::Subscriber);
        assert_eq!(selected.as_slice(), &[EntityId::new(1)]);
        assert!(selected.contains(EntityId::new(1)));
        assert!(!selected.contains(EntityId::new(0)));
        assert_eq!(
            TABLE.selection(KeyId::new(2), EntityKind::Publisher).len(),
            1
        );
        assert!(TABLE
            .selection(KeyId::new(0), EntityKind::Subscriber)
            .is_empty());
        assert_eq!(
            TABLE.entity(EntityId::new(1)),
            Some(EntityRow::new(EntityKind::Subscriber, KeyId::new(1)))
        );
    }

    #[test]
    fn find_exact_is_the_inverse_of_text() {
        for index in 0..TABLE.key_count() {
            let id = KeyId::new(index as u32);
            assert_eq!(TABLE.find_exact(TABLE.text(id)), Some(id));
        }
        assert_eq!(TABLE.find_exact("a/c"), None);
        assert_eq!(TABLE.find_exact(""), None);
        assert_eq!(TABLE.find_exact("a/"), None);
        assert_eq!(TABLE.find_exact("b"), None);
    }

    /// A declaration meets the set where it names a key of it, covers one, is covered by one that is
    /// a pattern, or is a part of an advanced entity on such a key, of either kind; one that meets
    /// none does not. Turned red by a lookup by the text alone, by one that leaves out what an
    /// advanced entity declares, or by one that answers any declaration.
    #[test]
    fn a_declaration_meets_the_set_where_it_meets_a_key_of_it() {
        for (declared, met) in [
            ("a", true),
            ("a/b", true),
            ("a/c", true),
            ("*/b", true),
            ("**", true),
            ("a/b/@adv/pub/2e/7/_", true),
            ("a/b/@adv/sub/2e/7/_", true),
            ("a/@adv/**", true),
            ("**/@adv/pub/**", true),
            ("b", false),
            ("a/b/c", false),
            ("b/**", false),
            ("", false),
            ("b/@adv/pub/2e/7/_", false),
            ("a/b/c/@adv/**", false),
            ("a/@adv/x/2e/7/_", false),
        ] {
            assert_eq!(TABLE.is_met_by(declared), met, "{declared}");
        }
        assert!(!KeyCatalogue::EMPTY.is_met_by("**"));
    }

    /// A key the library derives is judged by the key it is made of, where the set states that one,
    /// and by itself where the set states it. Turned red by a lookup by the whole text alone, by one
    /// that knows a publisher's keys and not a subscriber's, or by one that takes an `@adv` key made
    /// of a key the set does not state.
    #[test]
    fn a_derived_key_is_judged_by_the_key_it_is_made_of() {
        let of = |text| TABLE.key_of_message(text);
        assert_eq!(of("a/b"), Some(MessageKey::Stated(KeyId::new(2))));
        for derived in [
            "a/b/@adv/pub/2e/7/_",
            "a/b/@adv/sub/2e/7/_",
            "a/b/@adv/pub/**",
        ] {
            let judged = Some(MessageKey::DerivedOf(KeyId::new(2)));
            assert_eq!(of(derived), judged, "{derived}");
        }
        assert_eq!(of("a/c/@adv/pub/2e/7/_"), None, "a/* states no a/c");
        assert_eq!(of("a/b/@adv/pub"), None);
        assert_eq!(of("a/b/x"), None);
    }

    #[test]
    fn an_id_outside_the_table_reads_as_nothing() {
        let outside = KeyId::new(3);
        assert_eq!(TABLE.text(outside), "");
        assert!(TABLE.selection(outside, EntityKind::Subscriber).is_empty());
        assert_eq!(TABLE.entity(EntityId::new(3)), None);
    }

    #[test]
    fn a_table_that_breaks_a_property_is_refused_by_that_property() {
        assert_eq!(
            rebuilt("aa/*a/b", &[1, 7, 4], &OFFSETS, &MEMBERS),
            Err(TableError::KeyEnds)
        );
        // Text that no key owns, and a key that ends past the text.
        assert_eq!(
            rebuilt("aa/*a/bb", &[1, 4, 7], &OFFSETS, &MEMBERS),
            Err(TableError::KeyEnds)
        );
        assert_eq!(
            rebuilt("aa/*a/b", &[1, 4, 9], &OFFSETS, &MEMBERS),
            Err(TableError::KeyEnds)
        );
        assert_eq!(
            rebuilt("aa/*a/b", &[1, 1, 7], &OFFSETS, &MEMBERS),
            Err(TableError::KeyText)
        );
        // "a/b" before "a/*": not sorted.
        assert_eq!(
            rebuilt("aa/ba/*", &[1, 4, 7], &OFFSETS, &MEMBERS),
            Err(TableError::KeyOrder)
        );
        // The same key twice.
        assert_eq!(
            rebuilt("aaa", &[1, 2, 3], &OFFSETS, &MEMBERS),
            Err(TableError::KeyOrder)
        );
        assert_eq!(
            rebuilt(TEXT, &ENDS, &OFFSETS[..15], &MEMBERS),
            Err(TableError::Offsets)
        );
        // A member the offsets do not reach.
        assert_eq!(
            rebuilt(TEXT, &ENDS, &OFFSETS, &MEMBERS[..3]),
            Err(TableError::Offsets)
        );
        // Entity 1 is a subscriber: not a publisher's member (key 1's publisher cell).
        assert_eq!(
            rebuilt(
                TEXT,
                &ENDS,
                &OFFSETS,
                &[
                    EntityId::new(2),
                    EntityId::new(1),
                    EntityId::new(1),
                    EntityId::new(0),
                    EntityId::new(1)
                ]
            ),
            Err(TableError::Members)
        );
        // Entity 9 is not in the table.
        assert_eq!(
            rebuilt(
                TEXT,
                &ENDS,
                &OFFSETS,
                &[
                    EntityId::new(2),
                    EntityId::new(9),
                    EntityId::new(1),
                    EntityId::new(0),
                    EntityId::new(1)
                ]
            ),
            Err(TableError::Members)
        );
        assert_eq!(
            KeyCatalogue::try_new(
                TEXT,
                &ENDS,
                &OFFSETS,
                &MEMBERS,
                &[
                    EntityRow::new(EntityKind::Publisher, KeyId::new(3)),
                    ENTITIES[1],
                    ENTITIES[2]
                ]
            )
            .map(|t| t.key_count()),
            Err(TableError::EntityKey)
        );
    }

    #[test]
    fn a_selection_that_repeats_or_reorders_is_refused() {
        // Two subscribers (entities 1 and 2) give one cell two members.
        const ENTITIES_TWO: [EntityRow; 4] = [
            EntityRow::new(EntityKind::Publisher, KeyId::new(2)),
            EntityRow::new(EntityKind::Subscriber, KeyId::new(1)),
            EntityRow::new(EntityKind::Subscriber, KeyId::new(2)),
            EntityRow::new(EntityKind::Queryable, KeyId::new(0)),
        ];
        // Key 0 queryable [3]; key 1 publisher [0] and subscriber [a, b]; key 2 the same.
        let offsets: [u32; 16] = [0, 0, 0, 1, 1, 1, 2, 4, 4, 4, 4, 5, 7, 7, 7, 7];
        let keys_of = |first: u32, second: u32| {
            let members = [
                EntityId::new(3),
                EntityId::new(0),
                EntityId::new(first),
                EntityId::new(second),
                EntityId::new(0),
                EntityId::new(1),
                EntityId::new(2),
            ];
            KeyCatalogue::try_new(TEXT, &ENDS, &offsets, &members, &ENTITIES_TWO)
                .map(|table| table.key_count())
        };
        assert_eq!(keys_of(1, 2), Ok(3));
        assert_eq!(keys_of(2, 1), Err(TableError::Members));
        assert_eq!(keys_of(1, 1), Err(TableError::Members));
    }

    #[test]
    fn an_entity_is_found_by_its_kind_and_key() {
        let key = |text: &str| TABLE.find_exact(text).expect("a key of the table");
        assert_eq!(
            TABLE.find_entity(EntityKind::Publisher, key("a/b")),
            Some(EntityId::new(0))
        );
        assert_eq!(
            TABLE.find_entity(EntityKind::Subscriber, key("a/*")),
            Some(EntityId::new(1))
        );
        assert_eq!(
            TABLE.find_entity(EntityKind::Queryable, key("a")),
            Some(EntityId::new(2))
        );
        let row = TABLE
            .declared(EntityKind::Subscriber, "a/*")
            .expect("a row");
        assert_eq!((row.kind, row.key), (EntityKind::Subscriber, key("a/*")));
        assert!(TABLE.declared(EntityKind::Subscriber, "a/b").is_none());
        assert!(TABLE.declared(EntityKind::Subscriber, "a/c").is_none());
        // The key is in the set, and this role is not declared on it.
        assert_eq!(TABLE.find_entity(EntityKind::Subscriber, key("a/b")), None);
        assert_eq!(TABLE.find_entity(EntityKind::Publisher, key("a")), None);
        assert_eq!(TABLE.find_entity(EntityKind::Querier, key("a")), None);
        assert_eq!(
            TABLE.find_entity(EntityKind::Publisher, KeyId::new(9)),
            None
        );
    }

    #[test]
    fn entities_out_of_order_or_repeated_are_refused() {
        let with = |entities: &[EntityRow]| {
            KeyCatalogue::try_new(TEXT, &ENDS, &OFFSETS, &MEMBERS, entities)
                .map(|table| table.entity_count())
        };
        // A subscriber before a publisher, and the same entity twice.
        assert_eq!(
            with(&[ENTITIES[1], ENTITIES[0], ENTITIES[2]]),
            Err(TableError::EntityOrder)
        );
        assert_eq!(
            with(&[ENTITIES[0], ENTITIES[1], ENTITIES[1]]),
            Err(TableError::EntityOrder)
        );
    }

    /// The function table is paid for by the offsets' length, so a session that holds a table
    /// by value holds what five slices take and no more. Turned red by a member added to it.
    #[test]
    fn a_table_takes_no_more_than_its_arrays_did() {
        use core::mem::size_of;
        assert_eq!(size_of::<KeyCatalogue<'static>>(), 5 * size_of::<&[u8]>());
        assert_eq!(
            size_of::<Option<KeyCatalogue<'static>>>(),
            size_of::<KeyCatalogue<'static>>()
        );
    }

    #[test]
    fn an_empty_set_is_a_table() {
        let table = KeyCatalogue::try_new("", &[], &[0], &[], &[]).expect("empty table");
        assert_eq!(table.key_count(), 0);
        assert_eq!(table.find_exact("a"), None);
    }

    /// The table of no key answers each question as the empty table over a row of offsets does:
    /// nothing found, no text, no entity and no selection of any kind. Turned red by a read of a
    /// selection's offsets for a key the table does not hold, or by an address in the constant,
    /// which a library would have to relocate.
    #[test]
    fn nothing_is_found_in_the_table_of_no_key() {
        assert!(KeyCatalogue::EMPTY.lookups.is_none());
        assert!(KeyCatalogue::EMPTY.offsets.start.is_none());
        let key = KeyId::new(0);
        for table in [
            KeyCatalogue::EMPTY,
            KeyCatalogue::try_new("", &[], &[0], &[], &[]).expect("empty table"),
        ] {
            assert_eq!((table.key_count(), table.entity_count()), (0, 0));
            assert_eq!(table.text(key), "");
            assert_eq!(table.find_exact(""), None);
            assert_eq!(table.entity(EntityId::new(0)), None);
            for text in ["", "a", "**", "a/@adv/pub/2e/7/_"] {
                assert_eq!(table.key_of_message(text), None, "{text}");
                assert!(!table.is_met_by(text), "{text}");
            }
            for kind in EntityKind::ALL {
                assert_eq!(table.find_entity(kind, key), None);
                assert_eq!(table.selection(key, kind).iter().count(), 0);
            }
        }
    }
}
