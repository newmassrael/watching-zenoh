// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A JSON DOCUMENT a node is handed: read under a bound on its nesting, walked with a pointer to
//! where the reader stands, and refused with that pointer.
//!
//! The profiles of the application frame and the message catalog are documents of this kind, each
//! read once, when a node is handed it. Their readers share what this module holds: the bounded
//! reader ([`read_json`]), the place a reader stands ([`Pointer`]), written out only for a
//! refusal, the refusal ([`DocError`]) and the typed reads that refuse at that place.
//! `wz-app-frame` re-exports them at the paths they had in its `e2e_profile`.

use alloc::boxed::Box;
use alloc::string::String;

use wz_session_core::bounded::{heap_box, heap_text_copy, CapacityFull};
use wz_session_core::json5::{self, Json5Value};
use wz_session_core::json5_lex::{Json5Error, Lexer};
use wz_session_core::put_pieces;
use wz_session_core::text_out::{put_all, show, HeapText, Piece, PieceOut, Pieces};

/// Deepest nesting a profile or a values text may have. The deepest legitimate
/// profile has five levels (the document, `fields`, a field, `split`, a part);
/// a values text has three.
pub const MAX_JSON_DEPTH: usize = 8;

/// Why a document was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DocError {
    /// The text is not JSON, and this is the byte where reading stopped.
    Syntax {
        /// Offset into the text.
        offset: usize,
        /// What the reader expected there.
        expected: &'static str,
    },
    /// The text is JSON and not what was asked for.
    Invalid {
        /// An RFC 6901 JSON pointer to the place: empty for the document
        /// itself, `/fields/2/split/0/lsb` for a value inside it.
        path: String,
        /// The reason, as a sentence.
        reason: String,
    },
    /// The heap has no room for what the document says, or for why it was refused: nothing is said
    /// of the document itself.
    NoRoom,
}

impl DocError {
    pub fn invalid(path: impl Into<String>, reason: impl Into<String>) -> Self {
        Self::Invalid {
            path: path.into(),
            reason: reason.into(),
        }
    }

    /// Whether it is the heap's refusal, which says nothing of the document.
    pub const fn is_no_room(&self) -> bool {
        matches!(self, Self::NoRoom)
    }
}

wz_session_core::nested_pieces!(DocError);

impl Pieces for DocError {
    fn put_to(&self, out: &mut dyn PieceOut) {
        match self {
            Self::Syntax { offset, expected } => {
                put_pieces!(out, "not JSON at byte ", offset, ": expected ", expected)
            }
            Self::Invalid { path, reason } if path.is_empty() => out.put(reason),
            Self::Invalid { path, reason } => put_pieces!(out, path, ": ", reason),
            Self::NoRoom => out.put("no memory is left for what the document says"),
        }
    }
}

impl core::fmt::Display for DocError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        show(self, f)
    }
}

/// A refusal on its way out of a reader: one word, where [`DocError`] is the several its place and
/// its reason take. Every read of a document may refuse and every caller hands the refusal on, so
/// what each of them moves is the word; the door a document is handed to gives the refusal itself.
/// It has none where the heap had no room for it, which is then the refusal ([`DocError::NoRoom`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused(Option<Box<DocError>>);

impl Refused {
    /// The heap's refusal, which takes no memory to say.
    pub const NO_ROOM: Self = Self(None);
}

impl core::fmt::Display for Refused {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        show(self.0.as_deref().unwrap_or(&DocError::NoRoom), f)
    }
}

impl From<DocError> for Refused {
    fn from(why: DocError) -> Self {
        Self(heap_box(|| why).ok())
    }
}

impl From<Refused> for DocError {
    fn from(refused: Refused) -> Self {
        refused.0.map_or(Self::NoRoom, |why| *why)
    }
}

impl<T> From<CapacityFull<T>> for Refused {
    fn from(_: CapacityFull<T>) -> Self {
        Self::NO_ROOM
    }
}

impl<T> From<CapacityFull<T>> for DocError {
    fn from(_: CapacityFull<T>) -> Self {
        Self::NoRoom
    }
}

/// `text` as what is read keeps it.
#[inline(never)]
pub(crate) fn kept_text(text: &str) -> Result<String, Refused> {
    heap_text_copy(text).ok_or(Refused::NO_ROOM)
}

/// The refusal of what stands at a [`Pointer`], its reason the sentence the pieces after it make
/// ([`sentence!`]): `refusal![path, "no field is called `", name, "`"]`. One call, whatever the
/// sentence is made of.
///
/// [`sentence!`]: wz_session_core::sentence
#[doc(hidden)]
#[macro_export]
macro_rules! refusal {
    ($at:expr, $($pieces:tt)+) => {
        ::wz_session_core::pieces_call!(
            $crate::json_doc::Pointer::refuse_pieces,
            (&$at),
            [] [] $($pieces)+
        )
    };
}

/// The workspace's JSON reader, with its refusal in this module's terms.
///
/// The document is first walked by the lexer's bounded skip, which checks the
/// whole grammar and refuses nesting past [`MAX_JSON_DEPTH`] without recursing
/// beyond it; only then is the tree built, by a parser that has no bound of its
/// own. Both refusals carry the byte they stopped at.
#[inline(never)]
pub fn read_json(text: &str) -> Result<Json5Value, Refused> {
    let syntax = |e: Json5Error| match e.is_no_room() {
        true => Refused::NO_ROOM,
        false => Refused::from(DocError::Syntax {
            offset: e.offset,
            expected: e.expected,
        }),
    };
    read_tree(text, MAX_JSON_DEPTH).map_err(syntax)
}

/// The tree of `text`, which nests no deeper than `depth`.
#[inline(never)]
pub(crate) fn read_tree(text: &str, depth: usize) -> Result<Json5Value, Json5Error> {
    let mut lexer = Lexer::new(text);
    lexer.skip_trivia()?;
    lexer.skip_value(depth)?;
    json5::parse(text)
}

/// Where a reader stands in a document: an RFC 6901 JSON pointer that is
/// written out only when a refusal names it. A reader descends by borrowing
/// the step above, so a document that is accepted builds no path at all.
#[derive(Debug, Clone, Copy)]
pub struct Pointer<'a> {
    parent: Option<&'a Pointer<'a>>,
    step: Step<'a>,
}

#[derive(Debug, Clone, Copy)]
enum Step<'a> {
    /// A pointer already written out.
    Text(&'a str),
    /// A member of an object, by its key.
    Key(&'a str),
    /// An item of an array, by its index.
    Index(usize),
}

// The readers below are out of line: each kind of document calls them at many
// places, and every inlined copy carried the member search, the comparison of
// its text and the building of the refusal. A document is read once, when it is
// handed over, so the call costs nothing a sample pays.
impl<'a> Pointer<'a> {
    /// A pointer already written out: `""` is the document itself.
    pub const fn text(text: &'a str) -> Self {
        Self {
            parent: None,
            step: Step::Text(text),
        }
    }

    /// The member `key` of the object this points at.
    pub fn key<'b>(&'b self, key: &'b str) -> Pointer<'b> {
        Pointer {
            parent: Some(self),
            step: Step::Key(key),
        }
    }

    /// The item `index` of the array this points at.
    pub fn index(&self, index: usize) -> Pointer<'_> {
        Pointer {
            parent: Some(self),
            step: Step::Index(index),
        }
    }

    /// The pointer written out, a key's `~` and `/` escaped as RFC 6901 says.
    pub fn render(&self) -> String {
        let mut out = String::new();
        self.write_into(&mut out);
        out
    }

    /// [`Self::render`], or the refusal of the heap when it has no room for the text.
    pub fn try_render(&self) -> Result<String, CapacityFull<()>> {
        let mut out = HeapText::new();
        self.write_into(&mut out);
        out.finish()
    }

    fn write_into(&self, out: &mut dyn PieceOut) {
        if let Some(parent) = self.parent {
            parent.write_into(out);
        }
        match self.step {
            Step::Text(text) => out.put(text),
            Step::Key(key) => {
                out.put("/");
                for run in key.split_inclusive(['~', '/']) {
                    let (plain, escaped) = match run.strip_suffix('~') {
                        Some(plain) => (plain, "~0"),
                        None => match run.strip_suffix('/') {
                            Some(plain) => (plain, "~1"),
                            None => (run, ""),
                        },
                    };
                    out.put(plain);
                    out.put(escaped);
                }
            }
            Step::Index(index) => {
                out.put("/");
                index.put_to(out);
            }
        }
    }

    /// The refusal of what stands here, for `reason`.
    #[inline(never)]
    pub fn refuse(&self, reason: &str) -> Refused {
        refusal![self, reason]
    }

    /// The refusal of what stands here, for the sentence `reason` makes ([`refusal!`]).
    #[doc(hidden)]
    #[inline(never)]
    pub fn refuse_pieces(&self, text: &str, stated: &[Piece<'_>]) -> Refused {
        let (mut path, mut reason) = (HeapText::new(), HeapText::new());
        self.write_into(&mut path);
        put_all(&mut reason, text, stated);
        match (path.finish(), reason.finish()) {
            (Ok(path), Ok(reason)) => DocError::Invalid { path, reason }.into(),
            _ => Refused::NO_ROOM,
        }
    }

    /// The refusal of what stands here for something `name` is, between what a sentence says
    /// `before` it and `after`. One call of few words, as most refusals name one thing.
    #[inline(never)]
    pub fn refuse_named(&self, before: &str, name: &str, after: &str) -> Refused {
        refusal![self, before, name, after]
    }

    /// Refuse a list of `len` items where `whole` has 1 to `most` `items`.
    #[inline(never)]
    pub fn check_count(
        &self,
        len: usize,
        most: usize,
        whole: &str,
        items: &str,
    ) -> Result<(), Refused> {
        match (1..=most).contains(&len) {
            true => Ok(()),
            false => Err(refusal![
                self,
                whole,
                " has 1 to ",
                most,
                " ",
                items,
                ", this one has ",
                len
            ]),
        }
    }

    /// `value` where `what` is 1 to `most` of `unit`, and refused otherwise.
    #[inline(never)]
    pub fn check_range(
        &self,
        value: u64,
        most: u64,
        what: &str,
        unit: &str,
    ) -> Result<u64, Refused> {
        match (1..=most).contains(&value) {
            true => Ok(value),
            false => Err(refusal![
                self,
                what,
                " 1 to ",
                most,
                unit,
                ", this one is ",
                value
            ]),
        }
    }

    /// The members of the object this points at, which holds no key but those of `allowed`
    /// ([`key_names`]) and none twice.
    #[inline(never)]
    pub fn members<'b>(
        &'b self,
        value: &'b Json5Value,
        allowed: &str,
    ) -> Result<Members<'b>, Refused> {
        let entries = self.object(value)?;
        self.check_keys(entries, allowed)?;
        Ok(Members { at: self, entries })
    }

    /// The members of the object this points at, whose keys are the document's own names, none
    /// twice.
    #[inline(never)]
    pub fn named<'v>(&self, value: &'v Json5Value) -> Result<&'v Entries, Refused> {
        let entries = self.object(value)?;
        self.check_distinct(entries)?;
        Ok(entries)
    }

    /// Which of `words`, listed as a refusal lists keys ([`key_names`]), the string this points at
    /// is, by its place in the list; any other is refused for what it is `not`.
    #[inline(never)]
    pub fn choose(&self, value: &Json5Value, words: &str, not: &str) -> Result<usize, Refused> {
        let given = self.read_string(value)?;
        place_in(words, given).ok_or_else(|| refusal![self, "`", given, "` is not ", not])
    }

    /// The object this points at.
    #[inline(never)]
    pub fn object<'v>(&self, value: &'v Json5Value) -> Result<&'v Entries, Refused> {
        match value {
            Json5Value::Object(entries) => Ok(entries),
            other => Err(refusal![
                self,
                "expected an object, found ",
                describe(other)
            ]),
        }
    }

    /// The array this points at.
    #[inline(never)]
    pub fn array<'v>(&self, value: &'v Json5Value) -> Result<&'v [Json5Value], Refused> {
        match value {
            Json5Value::Array(items) => Ok(items),
            other => Err(refusal![self, "expected an array, found ", describe(other)]),
        }
    }

    /// Refuse a key outside `allowed` and a key that appears twice. `allowed` is the keys as a
    /// refusal lists them ([`key_names`]). The reader keeps every member, and resolving a repeat
    /// silently (last one wins) would make a typo in a profile read as a choice.
    #[inline(never)]
    pub fn check_keys(&self, entries: &Entries, allowed: &str) -> Result<(), Refused> {
        for (key, _) in entries {
            if !key_names(allowed).any(|name| name == key) {
                return Err(refusal![
                    self.key(key),
                    "unknown key `",
                    key,
                    "` (allowed here: ",
                    allowed,
                    ")"
                ]);
            }
        }
        self.check_distinct(entries)
    }

    /// Refuse a key that appears twice, for an object whose keys are the
    /// caller's own names rather than a fixed list.
    #[inline(never)]
    pub fn check_distinct(&self, entries: &Entries) -> Result<(), Refused> {
        for (i, (key, _)) in entries.iter().enumerate() {
            if entries[..i].iter().any(|(earlier, _)| earlier == key) {
                return Err(refusal![self.key(key), "the key `", key, "` appears twice"]);
            }
        }
        Ok(())
    }

    /// The member `key` of `entries`, which this points at, refused here when
    /// it is missing.
    #[inline(never)]
    pub fn required<'v>(&self, entries: &'v Entries, key: &str) -> Result<&'v Json5Value, Refused> {
        optional(entries, key).ok_or_else(|| refusal![self, "the key `", key, "` is required"])
    }

    /// An unsigned integer as a profile or a values document writes one: a
    /// plain decimal JSON number, or a string of decimal or `0x` hex digits.
    #[inline(never)]
    pub fn read_uint(&self, value: &Json5Value) -> Result<u64, Refused> {
        uint_of(value).map_err(|not| {
            let why = not.reason(
                "` is not hexadecimal digits after `0x`",
                "` is not an unsigned integer: write decimal digits with no sign or leading \
                 zero, or `0x` and hex digits",
            );
            refusal![self, why]
        })
    }

    /// The boolean this points at.
    #[inline(never)]
    pub fn read_bool(&self, value: &Json5Value) -> Result<bool, Refused> {
        match value {
            Json5Value::Bool(b) => Ok(*b),
            other => Err(refusal![
                self,
                "expected true or false, found ",
                describe(other)
            ]),
        }
    }

    /// The string this points at.
    #[inline(never)]
    pub fn read_string<'v>(&self, value: &'v Json5Value) -> Result<&'v str, Refused> {
        match value {
            Json5Value::String(s) => Ok(s),
            other => Err(refusal![self, "expected a string, found ", describe(other)]),
        }
    }
}

/// The members of an object, read by their keys: each is refused at its own place, and a missing one
/// at the object's. One call a member, whatever it is read as.
#[derive(Debug, Clone, Copy)]
pub struct Members<'a> {
    at: &'a Pointer<'a>,
    entries: &'a Entries,
}

impl<'a> Members<'a> {
    /// An object at `at` that is left out, and so has no member.
    pub const fn none(at: &'a Pointer<'a>) -> Self {
        Self { at, entries: &[] }
    }

    /// Where the object stands.
    pub const fn at(&self) -> &'a Pointer<'a> {
        self.at
    }

    /// The members themselves.
    pub const fn entries(&self) -> &'a Entries {
        self.entries
    }

    /// Where the member `key` stands.
    pub fn key<'b>(&self, key: &'b str) -> Pointer<'b>
    where
        'a: 'b,
    {
        self.at.key(key)
    }

    /// The member `key`, when there is one.
    pub fn get(&self, key: &str) -> Option<&'a Json5Value> {
        optional(self.entries, key)
    }

    /// The member `key`.
    pub fn required(&self, key: &str) -> Result<&'a Json5Value, Refused> {
        self.at.required(self.entries, key)
    }

    /// The number `key` is.
    #[inline(never)]
    pub fn uint(&self, key: &str) -> Result<u64, Refused> {
        self.key(key).read_uint(self.required(key)?)
    }

    /// The string `key` is.
    #[inline(never)]
    pub fn string(&self, key: &str) -> Result<&'a str, Refused> {
        self.key(key).read_string(self.required(key)?)
    }

    /// Which of `words` the member `key` is, by its place in the list
    /// ([`Pointer::choose`]): the first where it is left out.
    #[inline(never)]
    pub fn choice(&self, key: &str, words: &str, not: &str) -> Result<usize, Refused> {
        match self.get(key) {
            Some(value) => self.key(key).choose(value, words, not),
            None => Ok(0),
        }
    }
}

/// `path` with the member `key` below it, written out. A reader holds a
/// [`Pointer`] instead, which is written out only for a refusal.
pub fn child(path: &str, key: &str) -> String {
    Pointer::text(path).key(key).render()
}

/// `path` with the item `index` below it, written out.
pub fn at(path: &str, index: usize) -> String {
    Pointer::text(path).index(index).render()
}

/// The kind of `value`, as a refusal names what it found.
#[inline(never)]
pub fn describe(value: &Json5Value) -> &'static str {
    match value {
        Json5Value::Null => "null",
        Json5Value::Bool(_) => "a boolean",
        Json5Value::Number(_) => "a number",
        Json5Value::String(_) => "a string",
        Json5Value::Array(_) => "an array",
        Json5Value::Object(_) => "an object",
    }
}

pub type Entries = [(String, Json5Value)];

pub fn object<'a>(value: &'a Json5Value, path: &str) -> Result<&'a Entries, Refused> {
    Pointer::text(path).object(value)
}

pub fn array<'a>(value: &'a Json5Value, path: &str) -> Result<&'a [Json5Value], Refused> {
    Pointer::text(path).array(value)
}

/// The names of a list of keys written as a refusal lists them, `, ` between two:
/// `"name, bytes, order"`. A reader states the keys an object may hold as one such text and not
/// as a list of texts, which a shared library holds as a table of the texts' addresses that its
/// loader relocates, writing the table's page in every process.
pub fn key_names(list: &str) -> impl Iterator<Item = &str> {
    list.split(',').map(|name| name.trim_start_matches(' '))
}

/// Where `name` stands in `list` ([`key_names`]).
#[inline(never)]
pub(crate) fn place_in(list: &str, name: &str) -> Option<usize> {
    key_names(list).position(|one| one == name)
}

/// [`Pointer::check_keys`] at a pointer already written out.
pub fn check_keys(entries: &Entries, allowed: &str, path: &str) -> Result<(), Refused> {
    Pointer::text(path).check_keys(entries, allowed)
}

/// [`Pointer::check_distinct`] at a pointer already written out.
pub fn check_distinct(entries: &Entries, path: &str) -> Result<(), Refused> {
    Pointer::text(path).check_distinct(entries)
}

#[inline(never)]
pub fn optional<'a>(entries: &'a Entries, key: &str) -> Option<&'a Json5Value> {
    entries.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

pub fn required<'a>(
    entries: &'a Entries,
    key: &str,
    path: &str,
) -> Result<&'a Json5Value, Refused> {
    Pointer::text(path).required(entries, key)
}

/// Whether `text` is `0` or digits with no leading zero.
fn is_plain_decimal(text: &str) -> bool {
    !text.is_empty()
        && text.bytes().all(|b| b.is_ascii_digit())
        && (text.len() == 1 || !text.starts_with('0'))
}

/// Why a value is no unsigned integer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum NotUint<'v> {
    /// It is neither a number nor a string.
    Type(&'v Json5Value),
    /// A number not written in plain decimal digits.
    Number(&'v str),
    /// A string that starts as hexadecimal and does not go on so.
    Hex(&'v str),
    /// A string of no decimal digits.
    Digits(&'v str),
    /// It has more than 64 bits.
    TooLarge(&'v str),
}

/// Why a value is no unsigned integer, as a refusal says it ([`NotUint::reason`]): what is said
/// before what the document has, that, and what is said after it.
pub(crate) struct NotUintReason<'v>(&'v str, &'v str, &'v str);

wz_session_core::nested_pieces!(NotUintReason<'_>);

impl Pieces for NotUintReason<'_> {
    fn put_to(&self, out: &mut dyn PieceOut) {
        put_pieces!(out, self.0, self.1, self.2);
    }
}

impl<'v> NotUint<'v> {
    /// The reason, what a string is not said as the document says it: `hex` of one that starts so,
    /// and `digits` of another.
    #[inline(never)]
    pub(crate) fn reason(&self, hex: &'v str, digits: &'v str) -> NotUintReason<'v> {
        let (text, why) = match *self {
            Self::Type(found) => {
                let wanted = "expected an unsigned integer (a number, or a string of decimal or \
                              0x hex digits), found ";
                return NotUintReason(wanted, describe(found), "");
            }
            Self::Number(text) => (
                text,
                "` is not a plain unsigned decimal number: write hexadecimal as a string such as \
                 \"0x1f\"",
            ),
            Self::Hex(text) => (text, hex),
            Self::Digits(text) => (text, digits),
            Self::TooLarge(text) => (text, "` does not fit in 64 bits"),
        };
        NotUintReason("`", text, why)
    }
}

/// The unsigned integer `value` is: a plain decimal number, or a string of decimal or `0x` hex
/// digits.
#[inline(never)]
pub(crate) fn uint_of(value: &Json5Value) -> Result<u64, NotUint<'_>> {
    let (text, not) = match value {
        Json5Value::Number(text) => (text, NotUint::Number(text)),
        Json5Value::String(text) => (text, NotUint::Digits(text)),
        other => return Err(NotUint::Type(other)),
    };
    let hex = match value {
        Json5Value::String(text) => text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")),
        _ => None,
    };
    let read = match hex {
        Some(hex) if hex.is_empty() || !hex.bytes().all(|b| b.is_ascii_hexdigit()) => {
            return Err(NotUint::Hex(text))
        }
        Some(hex) => u64::from_str_radix(hex, 16),
        None if is_plain_decimal(text) => text.parse(),
        None => return Err(not),
    };
    read.map_err(|_| NotUint::TooLarge(text))
}

/// [`Pointer::read_uint`] at a pointer already written out.
pub fn read_uint(value: &Json5Value, path: &str) -> Result<u64, Refused> {
    Pointer::text(path).read_uint(value)
}

pub fn read_bool(value: &Json5Value, path: &str) -> Result<bool, Refused> {
    Pointer::text(path).read_bool(value)
}

pub fn read_string<'a>(value: &'a Json5Value, path: &str) -> Result<&'a str, Refused> {
    Pointer::text(path).read_string(value)
}
#[cfg(test)]
mod tests {
    use alloc::string::String;
    use alloc::vec::Vec;

    use wz_session_core::json5::Json5Value;

    use super::{at, check_keys, child, key_names, DocError, Members, Pointer, Refused};

    /// A key the list names is taken and another is refused with the list as written; a name is
    /// matched whole, not as the start of a longer one. Turned red by a list split at other than
    /// its commas, a name matched by its prefix, or a refusal that lists the keys otherwise.
    #[test]
    fn a_key_list_is_one_text_matched_name_by_name() {
        assert_eq!(
            key_names("name, bytes, order").collect::<Vec<_>>(),
            ["name", "bytes", "order"]
        );
        assert_eq!(key_names("keys").collect::<Vec<_>>(), ["keys"]);
        let entries = [(String::from("bytes"), Json5Value::Null)];
        assert_eq!(check_keys(&entries, "name, bytes", ""), Ok(()));
        assert_eq!(
            check_keys(&entries, "name, byte", "/f"),
            Err(Refused::from(DocError::Invalid {
                path: String::from("/f/bytes"),
                reason: String::from("unknown key `bytes` (allowed here: name, byte)"),
            }))
        );
    }

    /// A heap with no room is a refusal of its own: it takes no memory to say, says nothing of the
    /// document, and a refusal the document earned is never taken for it.
    #[test]
    fn a_heap_with_no_room_is_a_refusal_of_its_own() {
        let full = DocError::from(Refused::NO_ROOM);
        assert_eq!((&full, full.is_no_room()), (&DocError::NoRoom, true));
        assert_eq!(
            alloc::format!("{}", Refused::NO_ROOM),
            alloc::format!("{full}")
        );
        let earned = DocError::invalid("/f", "expected an object");
        assert!(!earned.is_no_room());
        assert_eq!(DocError::from(Refused::from(earned.clone())), earned);
    }

    /// A member is read at its own place, one left out refused at the object's or, where a word is
    /// chosen, read as the first; a count and a number past their bounds name the bound. Turned red
    /// by a place or a sentence of another shape, or a bound taken for its neighbour.
    #[test]
    fn a_member_is_read_and_refused_at_its_own_place() {
        let refused = |path: &str, reason: &str| DocError::Invalid {
            path: String::from(path),
            reason: String::from(reason),
        };
        let here = Pointer::text("/o");
        let value = Json5Value::Object(Vec::from([
            (String::from("n"), Json5Value::Number(String::from("7"))),
            (String::from("w"), Json5Value::String(String::from("b"))),
        ]));
        let o = here.members(&value, "n, w, z").expect("an object");
        assert_eq!((o.uint("n"), o.string("w")), (Ok(7), Ok("b")));
        assert_eq!(o.choice("w", "a, b", "a letter"), Ok(1));
        assert_eq!(o.choice("z", "a, b", "a letter"), Ok(0));
        assert_eq!(
            o.uint("w").map_err(DocError::from),
            Err(refused(
                "/o/w",
                "`b` is not an unsigned integer: write decimal digits with no sign or leading \
                 zero, or `0x` and hex digits"
            ))
        );
        assert_eq!(
            o.string("z").map_err(DocError::from),
            Err(refused("/o", "the key `z` is required"))
        );
        let none = Members::none(&here);
        assert_eq!((none.get("n"), none.choice("w", "a, b", "")), (None, Ok(0)));
        assert_eq!(
            here.members(&value, "n")
                .map(|_| ())
                .map_err(DocError::from),
            Err(refused("/o/w", "unknown key `w` (allowed here: n)"))
        );
        let named = here.refuse_named("a ", "b", " c");
        assert_eq!(DocError::from(named), refused("/o", "a b c"));

        let count = |len| {
            here.check_count(len, 2, "a box", "lids")
                .map_err(DocError::from)
        };
        assert_eq!((count(1), count(2)), (Ok(()), Ok(())));
        let wrong = "a box has 1 to 2 lids, this one has 3";
        assert_eq!(count(3), Err(refused("/o", wrong)));
        assert!(count(0).is_err());
        let range = |value| {
            here.check_range(value, 9, "a lid is", " bytes wide")
                .map_err(DocError::from)
        };
        assert_eq!((range(1), range(9)), (Ok(1), Ok(9)));
        let wrong = "a lid is 1 to 9 bytes wide, this one is 10";
        assert_eq!(range(10), Err(refused("/o", wrong)));
        assert!(range(0).is_err());
    }

    /// A word is its place in the list, matched whole; another word, and what is no string, is
    /// refused where it stands. Turned red by a word matched by its prefix, or a refusal that
    /// leaves out the word given or what it is not.
    #[test]
    fn a_word_of_a_list_is_its_place_in_it() {
        let here = Pointer::text("/order");
        let chosen = |word: &str| {
            let value = Json5Value::String(String::from(word));
            here.choose(&value, "big, little", "a byte order")
                .map_err(DocError::from)
        };
        assert_eq!((chosen("big"), chosen("little")), (Ok(0), Ok(1)));
        let refused = |reason: &str| DocError::Invalid {
            path: String::from("/order"),
            reason: String::from(reason),
        };
        assert_eq!(chosen("lit"), Err(refused("`lit` is not a byte order")));
        assert_eq!(chosen(""), Err(refused("`` is not a byte order")));
        assert_eq!(
            here.choose(&Json5Value::Null, "big, little", "a byte order"),
            Err(Refused::from(refused("expected a string, found null")))
        );
    }

    #[test]
    fn a_pointer_is_written_out_as_the_eager_path_was() {
        let fields = Pointer::text("/fields");
        let here = fields.index(2);
        let split = here.key("split");
        let part = split.index(0);
        assert_eq!(part.key("lsb").render(), "/fields/2/split/0/lsb");
        assert_eq!(
            part.key("lsb").render(),
            child(&at(&child(&at("/fields", 2), "split"), 0), "lsb")
        );

        let doc = Pointer::text("");
        assert_eq!(doc.render(), "");
        assert_eq!(doc.key("name").render(), "/name");
        // RFC 6901: `~` is written `~0` and `/` is written `~1`, in that order.
        assert_eq!(doc.key("a~/b").render(), "/a~0~1b");
        assert_eq!(doc.key("a~/b").render(), child("", "a~/b"));
        assert_eq!(doc.key("").render(), "/");
        assert_eq!(doc.index(10).render(), "/10");

        let refused = doc.key("x").index(1).refuse("why");
        assert_eq!(
            DocError::from(refused),
            DocError::Invalid {
                path: String::from("/x/1"),
                reason: String::from("why"),
            }
        );
    }
}
