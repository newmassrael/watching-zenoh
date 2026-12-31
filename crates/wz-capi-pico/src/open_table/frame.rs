// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The bytes of a table: its head, its parts, and the numbers, texts and rows within one.
//!
//! A part is its number and marks in one word, the length of its body in the next, and the body, which
//! is rows; a row is its length and its fields, which the one list of the parts names ([`Part`]). Every
//! field begins at a multiple of 4 and ends padded with zeros to the next. A field a later library
//! adds to a row goes after those there, so a reader that does not know it finds bytes it did not read:
//! nothing where they are all zero, which is what a field left unsaid is written as, and otherwise
//! something it does not have.

#[cfg(feature = "open-table-tool")]
use alloc::vec::Vec;

use crate::result::{ZResult, ZEXT_ERR_UNSUPPORTED, Z_EINVAL};

/// The answer for bytes that are no table.
pub(crate) const NO_TABLE: ZResult = Z_EINVAL;

/// How the bytes after the head are laid out. It moves where a reader of the one before would misread
/// them, never for a new part or a new field, and a library reads every one up to its own.
pub(crate) const FORMAT: u32 = 1;

/// The bytes of the head this library writes, and reads of any.
pub(crate) const HEAD_BYTES: usize = 56;

/// The bytes of a conformance digest.
pub(crate) const DIGEST_BYTES: usize = 32;

/// Where the head's numbers before the digest end, which are its size in 8 bytes, the layout and the
/// table's length, and where the digest ends: behind it lie the flags and zeros.
pub(crate) const DIGEST_AT: usize = 16;
pub(crate) const FLAGS_AT: usize = DIGEST_AT + DIGEST_BYTES;

/// The table is opened by the build of its digest alone.
pub(crate) const BOUND: u32 = 1;
/// It waits for the program's transport.
pub(crate) const ASKS_TRANSPORT: u32 = 1 << 1;
/// It names values the device brings.
pub(crate) const ASKS_VALUES: u32 = 1 << 2;
/// Every flag this library knows.
const KNOWN_FLAGS: u32 = BOUND | ASKS_TRANSPORT | ASKS_VALUES;

/// The mark of a part that a library which does not know it refuses, in the half of the part's first
/// word above its number.
const NOT_PASSED_OVER: u32 = 1 << 16;

/// One field of a row, by the name a table's text gives it, and what is written there.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Field {
    /// Its name.
    #[cfg(feature = "open-table-tool")]
    pub(crate) name: &'static str,
    pub(crate) kind: Kind,
}

/// What a field is written as. One left out of a row, as a library before the field left it, reads
/// as nothing: an empty text, 0, no bytes and no rows.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Kind {
    /// A text: its length and its UTF-8 bytes.
    Text,
    /// A text the device's values stand in where it names them, written as [`Self::Text`] is: a
    /// locator, or a key's value.
    Filled,
    /// A number of 32 bits.
    Word,
    /// A number of 64 bits, its low half first.
    Long,
    /// Bytes: their count and themselves.
    Raw,
    /// Rows of fields of their own: their length in bytes and themselves.
    Rows(&'static [Field]),
}

/// The most fields of a row.
const FIELDS: usize = 8;

/// Declares the parts, each its number, what a refusal calls it, and the fields of its rows. Every
/// reader and writer of a table goes by this one list.
macro_rules! parts {
    ($($(#[doc = $doc:literal])* $part:ident = $number:literal, $says:literal,
        { $($field:ident: $kind:expr),+ };)*) => {
        /// The parts of a table, in the order it holds them, each at most once and each some rows. A
        /// part's number is its own for good: one that goes leaves its row's number here as a comment,
        /// and a new one takes the next no part ever had. A field goes after those of its row.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        #[repr(u16)]
        pub(crate) enum Part {
            $($(#[doc = $doc])* $part = $number,)*
        }

        impl Part {
            /// Every part.
            pub(crate) const ALL: &'static [Self] = &[$(Self::$part,)*];

            /// What a row of the part states, as a refusal and a table's text name it.
            pub(crate) const fn says(self) -> &'static str {
                match self {
                    $(Self::$part => $says,)*
                }
            }

            /// The fields of its rows.
            const fn fields(self) -> &'static [Field] {
                match self {
                    $(Self::$part => {
                        const ROW: &[Field] = &[$(Field {
                            #[cfg(feature = "open-table-tool")]
                            name: stringify!($field),
                            kind: $kind,
                        }),+];
                        const { assert!(ROW.len() <= FIELDS) };
                        ROW
                    })*
                }
            }
        }
    };
}

/// The members of one link's statement, a row each: `LinkMember::number` and its value.
const MEMBERS: Kind = Kind::Rows(&[
    Field {
        #[cfg(feature = "open-table-tool")]
        name: "member",
        kind: Kind::Word,
    },
    Field {
        #[cfg(feature = "open-table-tool")]
        name: "value",
        kind: Kind::Long,
    },
]);

/// The names of groups, a row each.
const NAMES: Kind = Kind::Rows(&[Field {
    #[cfg(feature = "open-table-tool")]
    name: "name",
    kind: Kind::Text,
}]);

/// Locators, a row each.
const LOCATORS: Kind = Kind::Rows(&[Field {
    #[cfg(feature = "open-table-tool")]
    name: "locator",
    kind: Kind::Filled,
}]);

parts! {
    /// The profile the session starts from.
    Profile = 1, "the profile", { id: Kind::Text };
    /// The policies stated over it.
    Policies = 2, "a policy", { id: Kind::Text, value: Kind::Text };
    /// The limits stated over it, `unbounded` 1 for one of no number.
    Limits = 3, "a limit", { id: Kind::Text, unbounded: Kind::Word, value: Kind::Long };
    /// The values of the config's keys, a key's values in the order the config reads them.
    Keys = 4, "a key's value", { key: Kind::Word, value: Kind::Filled };
    /// `zext/transport`.
    Transport = 5, "the transport of zext/transport", { id: Kind::Text };
    /// `zext/owned-address`.
    OwnedAddress = 6, "the node's own address", { address: Kind::Raw };
    /// The waits `transport/link/tx` states: 1 before a drop, 2 for the fragments of a dropped
    /// message, 3 before a close.
    Waits = 7, "a wait of transport/link/tx", { wait: Kind::Word, us: Kind::Long };
    /// `scouting/gossip` (`crate::gossip::table`).
    Gossip = 8, "a key of scouting/gossip", {
        key: Kind::Word, role: Kind::Word, value: Kind::Word,
        to_router: Kind::Word, to_peer: Kind::Word, to_client: Kind::Word
    };
    /// What the document asks its session to be protected by (`crate::protections::table`).
    Protections = 9, "a protection of the config's document", {
        what: Kind::Word, name: Kind::Text
    };
    /// The dictionary of `zext/key-ids`.
    KeyIds = 10, "a key's number", { id: Kind::Word, key: Kind::Text };
    /// The nodes stated to hold it, by the sixteen bytes of each zid.
    KeyHolders = 11, "a node that holds the keys' numbers", { zid: Kind::Raw };
    /// The key forms stated for one link.
    KeyForms = 12, "a link's own key form", { locator: Kind::Filled, form: Kind::Text };
    /// The links' statements.
    Links = 13, "a link's own settings", { locator: Kind::Filled, settings: MEMBERS };
    /// The nodes' statements, by the sixteen bytes of each zid.
    Nodes = 14, "a node's own settings", { zid: Kind::Raw, settings: MEMBERS };
    /// The paths. `tasks` is 1 for a task that reads and 2 for one that keeps alive, and a number of
    /// the dispatch task 0 where the path states none.
    Paths = 15, "a path of links", {
        name: Kind::Text, links: LOCATORS, settings: MEMBERS, tasks: Kind::Word,
        dispatch_bytes: Kind::Long, dispatch_events: Kind::Long,
        dispatch_callbacks: Kind::Long, dispatch_overload: Kind::Text
    };
    /// The groups joined beside the listen key's, `from` 1 for a program's, 2 for a row of
    /// `zext/groups` and 3 for one of the listen list; an unnamed one's `id` is empty, and a number is 0
    /// where the row leaves it to the session.
    Groups = 16, "a group beside the listen key's", {
        from: Kind::Word, id: Kind::Text, locator: Kind::Filled,
        loopback: Kind::Word, members: Kind::Word, batch_bytes: Kind::Word
    };
    /// The sets of links, numbered from 1 as they stand: the slots, a bit each, and the groups.
    LinkSets = 17, "a set of links", { slots: Kind::Long, groups: NAMES };
    /// The closed key set, one row, its arrays as `zext_key_set_t` lays them out.
    KeySet = 18, "a closed key set", {
        text: Kind::Raw, ends: Kind::Raw, offsets: Kind::Raw, members: Kind::Raw,
        entities: Kind::Raw
    };
    /// The slots nodes are given by their zids, one row, as `zext_peer_slot_row_t` lays them out.
    PeerSlots = 19, "a slot for a peer", { rows: Kind::Raw };
    /// `zext/e2e`.
    E2e = 20, "the protection of zext/e2e", { node: Kind::Text, catalog: Kind::Text };
    /// Who drives the session (`ZEXT_DRIVE_*`).
    Drive = 21, "who drives the session", { drive: Kind::Word };
    /// The share of each address of the listen key, in their order.
    ListenShares = 22, "a listen entry's own budget", {
        entry: Kind::Word, accept_pending: Kind::Word
    };
    /// The config was made of a null one, 1: a key it does not state is read as none.
    MadeOfNull = 23, "a config of no key", { made: Kind::Word };
}

impl Part {
    /// The part numbered `number`.
    fn of(number: u32) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|part| u32::from(*part as u16) == number)
    }
}

/// The refusal of a table that states what this library does not have, told in the log by name.
// Out of line and cold: a table a library opens is refused nothing.
#[cold]
#[inline(never)]
pub(crate) fn absent(what: core::fmt::Arguments<'_>) -> ZResult {
    wz_session_core::diag_error!("the open table states {what}, which this library does not have");
    ZEXT_ERR_UNSUPPORTED
}

/// [`absent`] of `part`.
#[cold]
#[inline(never)]
pub(crate) fn absent_part(part: Part) -> ZResult {
    absent(format_args!("{}", part.says()))
}

/// Bytes of a table, read from the front.
#[derive(Clone, Copy)]
struct Bytes<'t>(&'t [u8]);

impl<'t> Bytes<'t> {
    /// The next `len` bytes, past them the zeros that end the field.
    fn raw(&mut self, len: usize) -> Option<&'t [u8]> {
        let (field, left) = self.0.split_at_checked(len.checked_next_multiple_of(4)?)?;
        let (raw, end) = field.split_at_checked(len)?;
        if !all_zero(end) {
            return None;
        }
        self.0 = left;
        Some(raw)
    }

    /// The next number of 32 bits.
    fn word(&mut self) -> Option<u32> {
        self.raw(4)?.first_chunk().copied().map(u32::from_le_bytes)
    }

    /// The next bytes that say their own length.
    fn counted(&mut self) -> Option<&'t [u8]> {
        let len = usize::try_from(self.word()?).ok()?;
        self.raw(len)
    }

    /// The next field, of `kind`.
    fn cell(&mut self, kind: Kind) -> Option<Cell<'t>> {
        Some(match kind {
            Kind::Text | Kind::Filled => Cell::Text(core::str::from_utf8(self.counted()?).ok()?),
            Kind::Word => Cell::Word(self.word()?),
            Kind::Long => Cell::Long(
                self.raw(8)?
                    .first_chunk()
                    .copied()
                    .map(u64::from_le_bytes)?,
            ),
            Kind::Raw => Cell::Raw(self.counted()?),
            Kind::Rows(fields) => Cell::Rows(Rows {
                bytes: Bytes(self.counted()?),
                fields,
            }),
        })
    }
}

/// Whether every byte of `bytes` is 0.
fn all_zero(bytes: &[u8]) -> bool {
    bytes.iter().all(|byte| *byte == 0)
}

/// What a field holds.
#[derive(Clone, Copy)]
pub(crate) enum Cell<'t> {
    /// A field the row ends before.
    Unsaid,
    Text(&'t str),
    Word(u32),
    Long(u64),
    /// At a multiple of 4 from the table's front.
    Raw(&'t [u8]),
    #[cfg_attr(
        not(any(
            feature = "entity-link-table",
            feature = "link-settings",
            feature = "open-table-tool"
        )),
        expect(
            dead_code,
            reason = "no part of this build is read for a row's own rows"
        )
    )]
    Rows(Rows<'t>),
}

/// One row: a cell for each field of its part.
#[derive(Clone, Copy)]
pub(crate) struct Row<'t> {
    cells: [Cell<'t>; FIELDS],
    /// Its fields.
    fields: &'static [Field],
}

impl<'t> Row<'t> {
    /// The row `bytes` are, of `fields`, refused for a field past those that says something.
    fn of(bytes: Bytes<'t>, fields: &'static [Field]) -> Result<Self, ZResult> {
        match Self::read(bytes, fields)? {
            (row, 0) => Ok(row),
            _ => Err(absent(format_args!("a field past those it reads"))),
        }
    }

    /// The row `bytes` are, of `fields`, with how many bytes lie past those fields where any of them
    /// says something, and 0 where none does.
    fn read(mut bytes: Bytes<'t>, fields: &'static [Field]) -> Result<(Self, usize), ZResult> {
        let mut cells = [Cell::Unsaid; FIELDS];
        for (cell, field) in cells.iter_mut().zip(fields) {
            if bytes.0.is_empty() {
                break;
            }
            *cell = bytes.cell(field.kind).ok_or(NO_TABLE)?;
        }
        let past = if all_zero(bytes.0) { 0 } else { bytes.0.len() };
        Ok((Self { cells, fields }, past))
    }

    /// Each of its fields with what it holds, for a table's text.
    #[cfg(feature = "open-table-tool")]
    pub(crate) fn told(&self) -> impl Iterator<Item = (&'static Field, Cell<'t>)> + use<'t> {
        self.fields.iter().zip(self.cells)
    }

    fn cell(&self, at: usize) -> Cell<'t> {
        debug_assert!(at < self.fields.len(), "a field of the row's part");
        self.cells.get(at).copied().unwrap_or(Cell::Unsaid)
    }

    /// The text of the field at `at` of its part's.
    pub(crate) fn text(&self, at: usize) -> &'t str {
        match self.cell(at) {
            Cell::Text(text) => text,
            _ => "",
        }
    }

    /// Its number of 32 bits.
    pub(crate) fn word(&self, at: usize) -> u32 {
        match self.cell(at) {
            Cell::Word(word) => word,
            _ => 0,
        }
    }

    /// Its number of 64 bits.
    pub(crate) fn long(&self, at: usize) -> u64 {
        match self.cell(at) {
            Cell::Long(long) => long,
            _ => 0,
        }
    }

    /// Its bytes.
    pub(crate) fn raw(&self, at: usize) -> &'t [u8] {
        match self.cell(at) {
            Cell::Raw(raw) => raw,
            _ => &[],
        }
    }

    /// Its rows.
    #[cfg(any(feature = "entity-link-table", feature = "link-settings"))]
    pub(crate) fn rows(&self, at: usize) -> Rows<'t> {
        match self.cell(at) {
            Cell::Rows(rows) => rows,
            _ => Rows::NONE,
        }
    }
}

/// Rows, one after another. A row that is none ends the walk behind its refusal.
#[derive(Clone, Copy)]
pub(crate) struct Rows<'t> {
    bytes: Bytes<'t>,
    fields: &'static [Field],
}

impl<'t> Rows<'t> {
    /// No row.
    const NONE: Self = Self {
        bytes: Bytes(&[]),
        fields: &[],
    };

    /// The next row, as `read` reads its bytes.
    fn next_as<R>(
        &mut self,
        read: impl FnOnce(Bytes<'t>, &'static [Field]) -> Result<R, ZResult>,
    ) -> Option<Result<R, ZResult>> {
        if self.bytes.0.is_empty() {
            return None;
        }
        let row = match self.bytes.counted() {
            Some(row) => read(Bytes(row), self.fields),
            None => Err(NO_TABLE),
        };
        if row.is_err() {
            self.bytes = Bytes(&[]);
        }
        Some(row)
    }

    /// The next row and what [`Row::read`] says lies past its fields, for a table's text, which tells
    /// what a later library wrote and does not refuse it.
    #[cfg(feature = "open-table-tool")]
    pub(crate) fn next_told(&mut self) -> Option<Result<(Row<'t>, usize), ZResult>> {
        self.next_as(Row::read)
    }
}

impl<'t> Iterator for Rows<'t> {
    type Item = Result<Row<'t>, ZResult>;

    #[inline(never)]
    fn next(&mut self) -> Option<Self::Item> {
        self.next_as(Row::of)
    }
}

/// The digest of this library's build, as bytes.
pub(crate) const OWN_DIGEST: [u8; DIGEST_BYTES] = own_digest();

const fn own_digest() -> [u8; DIGEST_BYTES] {
    const fn digit(hex: u8) -> u8 {
        match hex {
            b'0'..=b'9' => hex.wrapping_sub(b'0'),
            _ => hex.wrapping_sub(b'a').wrapping_add(10),
        }
    }
    let mut digest = [0; DIGEST_BYTES];
    let text = crate::conformance::CONFORMANCE_DIGEST.to_bytes();
    let Some((_, mut hex)) = text.split_at_checked(b"sha256:".len()) else {
        return digest;
    };
    let mut left: &mut [u8] = &mut digest;
    while let ([high, low, hex_rest @ ..], [byte, rest @ ..]) = (hex, left) {
        *byte = (digit(*high) << 4) | digit(*low);
        hex = hex_rest;
        left = rest;
    }
    digest
}

/// A table whose head was read: what it is, and its parts.
#[derive(Clone, Copy)]
pub(crate) struct Table<'t> {
    /// How its parts are laid out.
    #[cfg(feature = "open-table-tool")]
    pub(crate) format: u32,
    /// [`BOUND`], [`ASKS_TRANSPORT`] and [`ASKS_VALUES`].
    pub(crate) flags: u32,
    /// The digest of the build that made it.
    pub(crate) digest: &'t [u8; DIGEST_BYTES],
    parts: Bytes<'t>,
}

impl<'t> Table<'t> {
    /// Whether this library reads the layout `format`.
    fn admit_layout(format: u32) -> Result<(), ZResult> {
        match format {
            0 => Err(NO_TABLE),
            1..=FORMAT => Ok(()),
            later => Err(absent(format_args!("itself in layout {later}"))),
        }
    }

    /// The table `words` are, whole: [`NO_TABLE`] for bytes that are none or that are cut, and
    /// `ZEXT_ERR_UNSUPPORTED` for one of a later layout, or whose head states what this library does
    /// not know. Which build it is bound to is the open's to ask ([`Self::admit_build`]).
    pub(crate) fn of(words: &'t [u32]) -> Result<Self, ZResult> {
        // SAFETY: words are bytes, borrowed as long.
        let bytes: &'t [u8] = unsafe {
            core::slice::from_raw_parts(words.as_ptr().cast(), core::mem::size_of_val(words))
        };
        let mut front = Bytes(bytes);
        let mut number = || front.word().ok_or(NO_TABLE);
        let (size, size_past, format) = (number()?, number()?, number()?);
        // Before anything of the layout it names is read.
        Self::admit_layout(format)?;
        let whole = number()?;
        if usize::try_from(whole).ok() != Some(bytes.len()) {
            return Err(NO_TABLE);
        }
        let (head, parts) = usize::try_from(size)
            .ok()
            .filter(|size| *size >= HEAD_BYTES && size.is_multiple_of(4))
            .and_then(|size| bytes.split_at_checked(size))
            .ok_or(NO_TABLE)?;
        let (digest, ends) = head
            .get(DIGEST_AT..)
            .and_then(|head| head.split_first_chunk())
            .ok_or(NO_TABLE)?;
        let mut ends = Bytes(ends);
        let flags = ends.word().ok_or(NO_TABLE)?;
        if flags & !KNOWN_FLAGS != 0 || size_past != 0 || !all_zero(ends.0) {
            return Err(absent(format_args!(
                "what a later library says in its head"
            )));
        }
        Ok(Self {
            #[cfg(feature = "open-table-tool")]
            format,
            flags,
            digest,
            parts: Bytes(parts),
        })
    }

    /// Whether this library opens the table: one bound to another build is refused, and one made by
    /// another is told in the log.
    pub(crate) fn admit_build(&self) -> Result<(), ZResult> {
        if *self.digest == OWN_DIGEST {
            return Ok(());
        }
        if self.flags & BOUND != 0 {
            return Err(absent(format_args!("itself to be another build's alone")));
        }
        wz_session_core::diag_info!("the open table was made by another build of the library");
        Ok(())
    }

    /// Its parts, in their order.
    pub(crate) fn parts(&self) -> Parts<'t> {
        Parts {
            bytes: self.parts,
            last: 0,
        }
    }

    /// The rows of `part`, none where the table has none.
    pub(crate) fn rows_of(&self, part: Part) -> Rows<'t> {
        self.parts()
            .find_map(|stated| match stated {
                Ok(Stated::Rows(held, rows)) if held == part => Some(rows),
                _ => None,
            })
            .unwrap_or(Rows::NONE)
    }
}

/// The parts of a table, one after another. A part that is none ends the walk behind its refusal.
pub(crate) struct Parts<'t> {
    bytes: Bytes<'t>,
    /// The number of the part before.
    last: u32,
}

impl<'t> Iterator for Parts<'t> {
    type Item = Result<Stated<'t>, ZResult>;

    // Out of line: each reader walks the parts, and each inlined carried the whole reading.
    #[inline(never)]
    fn next(&mut self) -> Option<Self::Item> {
        if self.bytes.0.is_empty() {
            return None;
        }
        let part = self
            .bytes
            .word()
            .zip(self.bytes.counted())
            .and_then(|(word, body)| {
                let number = word & 0xffff;
                // Each once, in the order of their numbers.
                (number > core::mem::replace(&mut self.last, number))
                    .then_some((number, word, body))
            });
        let Some((number, word, body)) = part else {
            self.bytes = Bytes(&[]);
            return Some(Err(NO_TABLE));
        };
        Some(Ok(match Part::of(number) {
            Some(part) => Stated::Rows(
                part,
                Rows {
                    bytes: Bytes(body),
                    fields: part.fields(),
                },
            ),
            None => Stated::Unknown {
                number,
                len: body.len(),
                refused: word & NOT_PASSED_OVER != 0,
            },
        }))
    }
}

/// One part of a table.
#[derive(Clone)]
pub(crate) enum Stated<'t> {
    /// One this library knows, and its rows.
    Rows(Part, Rows<'t>),
    /// One it does not.
    Unknown {
        /// Its number.
        number: u32,
        /// The bytes of its body.
        len: usize,
        /// Whether a library that does not know it refuses the table.
        refused: bool,
    },
}

/// A table being written. A heap with no room is asked for no more, and answered once the table is
/// done ([`Self::made`]).
#[cfg(feature = "open-table-tool")]
pub(crate) struct Out {
    bytes: Vec<u8>,
    full: bool,
    asks: u32,
    /// The fields of the rows being written.
    fields: &'static [Field],
}

/// What a writer states a field as: `Filled` a text the device's values stand in, `Joined` a text of
/// two pieces.
#[cfg(feature = "open-table-tool")]
#[derive(Clone, Copy)]
pub(crate) enum Put<'p> {
    Text(&'p str),
    Filled(&'p str),
    Joined(&'p str, &'p str),
    Word(u32),
    Long(u64),
    Raw(&'p [u8]),
    #[cfg(any(feature = "entity-link-table", feature = "link-settings"))]
    Rows(&'p dyn Fn(&mut Out)),
}

#[cfg(feature = "open-table-tool")]
impl Out {
    /// A table with room for its head.
    pub(crate) fn new() -> Self {
        let mut out = Self {
            bytes: Vec::new(),
            full: false,
            asks: 0,
            fields: &[],
        };
        out.push(&[0; HEAD_BYTES]);
        out
    }

    // Out of line, as [`Self::part`] is: a table is written of some fifty fields, each a call of it.
    #[inline(never)]
    fn push(&mut self, raw: &[u8]) {
        if self.full || self.bytes.try_reserve(raw.len()).is_err() {
            self.full = true;
            return;
        }
        self.bytes.extend_from_slice(raw);
    }

    /// What the table asks of the device besides what its texts name.
    pub(crate) fn ask(&mut self, flag: u32) {
        self.asks |= flag;
    }

    /// Whether it asks what `flag` says.
    pub(crate) fn asks(&self, flag: u32) -> bool {
        self.asks & flag != 0
    }

    fn word(&mut self, word: u32) {
        self.push(&word.to_le_bytes());
    }

    /// The bytes of one field.
    fn raw(&mut self, raw: &[u8]) {
        self.push(raw);
        while !self.bytes.len().is_multiple_of(4) && !self.full {
            self.push(&[0]);
        }
    }

    /// The length of what `write` writes, before it.
    #[inline(never)]
    fn sized(&mut self, write: &dyn Fn(&mut Self)) {
        let at = self.bytes.len();
        self.word(0);
        let from = self.bytes.len();
        write(self);
        let len = u32::try_from(self.bytes.len().saturating_sub(from));
        match (len, self.bytes.get_mut(at..from)) {
            (Ok(len), Some(place)) if !self.full => place.copy_from_slice(&len.to_le_bytes()),
            _ => self.full = true,
        }
    }

    /// Bytes that say their own length.
    fn counted(&mut self, pieces: &[&[u8]]) {
        let len = pieces
            .iter()
            .fold(0usize, |len, piece| len.saturating_add(piece.len()));
        match u32::try_from(len) {
            Ok(len) => self.word(len),
            Err(_) => self.full = true,
        }
        for piece in pieces {
            self.push(piece);
        }
        self.raw(&[]);
    }

    /// One row of the part or the field being written.
    pub(crate) fn row(&mut self, puts: &[Put<'_>]) {
        let fields = self.fields;
        debug_assert_eq!(puts.len(), fields.len(), "a value for each field");
        self.sized(&|out| {
            for (put, field) in puts.iter().zip(fields) {
                match (*put, field.kind) {
                    (Put::Text(text), Kind::Text) => out.counted(&[text.as_bytes()]),
                    (Put::Filled(text), Kind::Filled) => {
                        if super::values::names_a_value(text) {
                            out.ask(ASKS_VALUES);
                        }
                        out.counted(&[text.as_bytes()]);
                    }
                    (Put::Joined(first, then), Kind::Text) => {
                        out.counted(&[first.as_bytes(), then.as_bytes()]);
                    }
                    (Put::Word(word), Kind::Word) => out.word(word),
                    (Put::Long(long), Kind::Long) => out.push(&long.to_le_bytes()),
                    (Put::Raw(raw), Kind::Raw) => out.counted(&[raw]),
                    #[cfg(any(feature = "entity-link-table", feature = "link-settings"))]
                    (Put::Rows(write), Kind::Rows(within)) => {
                        out.fields = within;
                        out.sized(write);
                        out.fields = fields;
                    }
                    // A writer that does not go by the list: no table is made of it.
                    _ => {
                        debug_assert!(false, "{} is another kind", field.name);
                        out.full = true;
                    }
                }
            }
        });
    }

    /// `part` of the rows `write` writes, and nothing where it writes none.
    #[inline(never)]
    pub(crate) fn part(&mut self, part: Part, write: &dyn Fn(&mut Self)) {
        let at = self.bytes.len();
        self.word(u32::from(part as u16) | NOT_PASSED_OVER);
        let from = self.bytes.len().saturating_add(4);
        self.fields = part.fields();
        self.sized(write);
        if self.bytes.len() == from {
            self.bytes.truncate(at);
        }
    }

    /// The table, whole, with `flags` beside what it asks: `None` where the heap had no room for it.
    pub(crate) fn made(self, flags: u32) -> Option<Vec<u8>> {
        let Self {
            mut bytes,
            full,
            asks,
            fields: _,
        } = self;
        let whole = u32::try_from(bytes.len()).ok().filter(|_| !full)?;
        // The rest of the head is the zeros it was begun with.
        let front = [HEAD_BYTES as u32, 0, FORMAT, whole].map(u32::to_le_bytes);
        bytes
            .get_mut(..DIGEST_AT)?
            .copy_from_slice(front.as_flattened());
        bytes
            .get_mut(DIGEST_AT..FLAGS_AT)?
            .copy_from_slice(&OWN_DIGEST);
        *bytes.get_mut(FLAGS_AT..)?.first_chunk_mut()? = (flags | asks).to_le_bytes();
        Some(bytes)
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::*;
    use crate::open_table::format_1;
    use crate::open_table::tests::{bringing, bytes_of, stated, value, word, words, LEN};
    use crate::result::Z_ERR_CONFIG_INVALID_VALUE;

    /// Every length a table is cut to is refused, by the open that is told it and whether its head says the
    /// whole length or the cut one, but where the cut falls between two parts, which is a table of the parts before it. Turned red by a
    /// length read past what is there.
    #[test]
    fn a_table_cut_short_is_refused() {
        let whole = bytes_of(&format_1::TABLE);
        let mut ends = Vec::from([HEAD_BYTES]);
        while let Some(len) = ends.last().and_then(|at| whole.get(at + 4..at + 8)) {
            let len = u32::from_le_bytes(len.try_into().expect("four bytes")) as usize;
            ends.push(ends[ends.len() - 1] + 8 + len);
        }
        assert_eq!(ends.last(), Some(&whole.len()));
        let router = [value(c"router", b"192.0.2.1")];
        for cut in (0..whole.len()).step_by(4) {
            let mut bytes = whole[..cut].to_vec();
            let short = stated(&words(bytes.clone()), &bringing(&router)).err();
            assert_eq!(short, Some(NO_TABLE), "{cut}");
            if cut < HEAD_BYTES {
                continue;
            }
            bytes[4 * LEN..4 * LEN + 4].copy_from_slice(&word(cut as u32));
            let read = stated(&words(bytes), &bringing(&router)).map(drop);
            let between = ends.contains(&cut);
            match read {
                // The part that names the value is there or it is not.
                Ok(()) => assert!(between, "{cut}"),
                Err(code) if between => assert_eq!(code, Z_ERR_CONFIG_INVALID_VALUE, "{cut}"),
                Err(code) => assert_eq!(code, NO_TABLE, "{cut}"),
            }
        }
    }
}
