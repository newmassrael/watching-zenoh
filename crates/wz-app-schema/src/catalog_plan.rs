// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The READER of a message catalog: its document read, every rule of its shape and of the
//! references inside it judged, in the order a refusal is reported, and the catalog resolved into
//! plain data ([`CatalogPlan`]).
//!
//! The rules that depend on what a profile says (the profile documents themselves, whether the
//! header values build a frame for each node, whether the profile's message cell can carry the
//! senders) are asked of a [`CatalogJudge`] at the place in the reading where each is reported, so
//! the first refusal of a catalog does not depend on who judges the profiles. The application
//! frame's catalog (`wz_app_frame::message_catalog`) is that judge, since judging a protection
//! makes the senders and the receivers a node runs; it re-exports what this module declares at its
//! own paths.
//!
//! A reader walks the document with a [`Pointer`], so a catalog that is accepted writes no path
//! out, and a refusal writes the one it names.

use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;

use wz_session_core::bounded::{heap_box, push_heap_row, CapacityFull};
use wz_session_core::json5::Json5Value;
use wz_session_core::keyexpr_canon::validate_keyexpr;
use wz_session_core::text_out::{show, try_text_of, Piece, PieceOut, Pieces};
use wz_session_core::try_sentence;

use crate::json_doc::{
    kept_text, key_names, read_tree, uint_of, DocError, Entries, NotUint, Pointer, MAX_JSON_DEPTH,
};
use crate::message_catalog_table::Limits;

/// Deepest nesting a catalog may have: a profile document's own depth ([`MAX_JSON_DEPTH`]),
/// under the catalog and its `e2e_profiles` object.
pub const MAX_CATALOG_JSON_DEPTH: usize = MAX_JSON_DEPTH + 2;

/// The longest deadline a supervisor holds, in milliseconds: a period times its factor above this
/// is refused, as the reception supervisor refuses it.
pub const MAX_DEADLINE_MS: u64 = 2_147_483_646;

/// The longest start delay a supervisor holds, in milliseconds.
pub const MAX_START_DELAY_MS: u64 = 2_147_483_647;

/// How many nodes, or profiles of one kind, a catalog numbers: a table names each by a `u16`.
pub const MAX_NUMBERED: usize = u16::MAX as usize;

/// Why a catalog was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefusalKind {
    /// The text is not JSON5, or nests deeper than [`MAX_CATALOG_JSON_DEPTH`].
    Syntax,
    /// An object member the catalog does not have.
    UnknownField,
    /// An object member stated twice.
    DuplicateField,
    /// A required member absent.
    MissingField,
    /// A value of another type than its member's, or an unsigned integer in another spelling.
    WrongType,
    /// A number outside its member's range, or more of something than a table numbers.
    ValueOutOfRange,
    /// A name with a character a name has not, empty, or longer than 64 bytes.
    InvalidName,
    /// An empty list or text where one is required.
    Empty,
    /// A node named twice, in the nodes or in one list of a message.
    DuplicateNode,
    /// A node name no node has.
    UnknownNode,
    /// A key expression that is not a literal key.
    KeyExpr,
    /// Two messages on one key expression.
    DuplicateKeyExpr,
    /// Two messages of one id.
    DuplicateId,
    /// A period of 0.
    PeriodZero,
    /// A period times its supervision factor above [`MAX_DEADLINE_MS`].
    DeadlineOutOfRange,
    /// A supervised message that states no period.
    SupervisionWithoutPeriod,
    /// A replay depth of 0 or above the catalog's `CATALOG_REPLAY_DEPTH_MAX`.
    ReplayDepthOutOfRange,
    /// More messages than the `MESSAGE_CATALOG_ENTRIES` it is read under.
    TooManyMessages,
    /// A protection that names no e2e profile of the catalog.
    UnknownE2eProfile,
    /// A segment profile reference that names no segment profile of the catalog.
    UnknownSegmentProfile,
    /// Senders on a message that is not protected.
    SendersWithoutProtection,
    /// A sender that is not a publisher of its message.
    SenderNotPublisher,
    /// A sender node or identity stated twice for one message.
    DuplicateSender,
    /// More senders than the `E2E_SENDER_SLOTS` it is read under.
    TooManySenders,
    /// An instance key and senders on one message.
    InstanceKeyWithSenders,
    /// A field of an instance key, or a value of one field, stated twice.
    DuplicateInstanceKey,
    /// An instance key of more fields than the `INSTANCE_KEY_FIELDS` it is read under.
    TooManyKeyFields,
    /// An instance key whose lists of values make more instances than the
    /// `INSTANCES_PER_MESSAGE` it is read under.
    TooManyInstances,
    /// An e2e profile the profile reader refuses.
    E2eProfileInvalid,
    /// A segment profile the segment profile reader refuses.
    SegmentProfileInvalid,
    /// Header values the profile refuses for a node that publishes or subscribes to the message.
    ValuesInvalid,
    /// Senders under a profile whose message cell names no sender, or an identity its sender part
    /// cannot hold.
    SendersUnsupportedByProfile,
    /// The heap has no room for what the catalog says, or for why it is refused. It says nothing of
    /// the catalog, so it is none of the schema's refusals and not one of [`Self::ALL`].
    NoRoom,
}

impl RefusalKind {
    /// Every rule a catalog is refused by, in the order of the schema's `x-zext-refusals`.
    pub const ALL: [Self; 32] = [
        Self::Syntax,
        Self::UnknownField,
        Self::DuplicateField,
        Self::MissingField,
        Self::WrongType,
        Self::ValueOutOfRange,
        Self::InvalidName,
        Self::Empty,
        Self::DuplicateNode,
        Self::UnknownNode,
        Self::KeyExpr,
        Self::DuplicateKeyExpr,
        Self::DuplicateId,
        Self::PeriodZero,
        Self::DeadlineOutOfRange,
        Self::SupervisionWithoutPeriod,
        Self::ReplayDepthOutOfRange,
        Self::TooManyMessages,
        Self::UnknownE2eProfile,
        Self::UnknownSegmentProfile,
        Self::SendersWithoutProtection,
        Self::SenderNotPublisher,
        Self::DuplicateSender,
        Self::TooManySenders,
        Self::InstanceKeyWithSenders,
        Self::DuplicateInstanceKey,
        Self::TooManyKeyFields,
        Self::TooManyInstances,
        Self::E2eProfileInvalid,
        Self::SegmentProfileInvalid,
        Self::ValuesInvalid,
        Self::SendersUnsupportedByProfile,
    ];

    /// The word a machine reads, the schema's and the generator's: snake case, one per refusal.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Syntax => "syntax",
            Self::UnknownField => "unknown_field",
            Self::DuplicateField => "duplicate_field",
            Self::MissingField => "missing_field",
            Self::WrongType => "wrong_type",
            Self::ValueOutOfRange => "value_out_of_range",
            Self::InvalidName => "invalid_name",
            Self::Empty => "empty",
            Self::DuplicateNode => "duplicate_node",
            Self::UnknownNode => "unknown_node",
            Self::KeyExpr => "key_expr",
            Self::DuplicateKeyExpr => "duplicate_key_expr",
            Self::DuplicateId => "duplicate_id",
            Self::PeriodZero => "period_zero",
            Self::DeadlineOutOfRange => "deadline_out_of_range",
            Self::SupervisionWithoutPeriod => "supervision_without_period",
            Self::ReplayDepthOutOfRange => "replay_depth_out_of_range",
            Self::TooManyMessages => "too_many_messages",
            Self::UnknownE2eProfile => "unknown_e2e_profile",
            Self::UnknownSegmentProfile => "unknown_segment_profile",
            Self::SendersWithoutProtection => "senders_without_protection",
            Self::SenderNotPublisher => "sender_not_publisher",
            Self::DuplicateSender => "duplicate_sender",
            Self::TooManySenders => "too_many_senders",
            Self::InstanceKeyWithSenders => "instance_key_with_senders",
            Self::DuplicateInstanceKey => "duplicate_instance_key",
            Self::TooManyKeyFields => "too_many_key_fields",
            Self::TooManyInstances => "too_many_instances",
            Self::E2eProfileInvalid => "e2e_profile_invalid",
            Self::SegmentProfileInvalid => "segment_profile_invalid",
            Self::ValuesInvalid => "values_invalid",
            Self::SendersUnsupportedByProfile => "senders_unsupported_by_profile",
            Self::NoRoom => "no_room",
        }
    }
}

/// A refused catalog: the rule, where, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    /// The rule.
    pub kind: RefusalKind,
    /// An RFC 6901 JSON pointer to the place: empty for the document itself.
    pub path: String,
    /// The reason, as a sentence.
    pub reason: String,
}

wz_session_core::nested_pieces!(Refusal);

impl Pieces for Refusal {
    fn put_to(&self, out: &mut dyn PieceOut) {
        if self.is_no_room() {
            return out.put("no memory is left for what the catalog says");
        }
        out.put(self.kind.word());
        if !self.path.is_empty() {
            out.put(" at ");
            out.put(&self.path);
        }
        out.put(": ");
        out.put(&self.reason);
    }
}

impl core::fmt::Display for Refusal {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        show(self, f)
    }
}

impl Refusal {
    /// The heap's refusal, which takes no memory to say.
    const NO_ROOM: Self = Self {
        kind: RefusalKind::NoRoom,
        path: String::new(),
        reason: String::new(),
    };

    /// The refusal of the rule `kind` at `at`, for `reason`; the heap's where it has no room for
    /// the reason or for the place.
    pub fn new(
        kind: RefusalKind,
        at: &Pointer<'_>,
        reason: Result<String, CapacityFull<()>>,
    ) -> Self {
        match (reason, at.try_render()) {
            (Ok(reason), Ok(path)) => Self { kind, path, reason },
            _ => Self::NO_ROOM,
        }
    }

    /// Whether it is the heap's refusal, which says nothing of the catalog.
    pub fn is_no_room(&self) -> bool {
        self.kind == RefusalKind::NoRoom
    }
}

impl<T> From<CapacityFull<T>> for Refusal {
    fn from(_: CapacityFull<T>) -> Self {
        Self::NO_ROOM
    }
}

/// A refusal on its way out of the reader: one word, where [`Refusal`] is the several its place and its
/// reason take. [`CatalogPlan::read`] and [`read_catalog`] give the refusal itself. It has none
/// where the heap had no room for it, which is then the refusal ([`RefusalKind::NoRoom`]).
struct Refused(Option<Box<Refusal>>);

impl From<Refusal> for Refused {
    fn from(why: Refusal) -> Self {
        Self(heap_box(|| why).ok())
    }
}

impl From<Refused> for Refusal {
    fn from(refused: Refused) -> Self {
        refused.0.map_or(Self::NO_ROOM, |why| *why)
    }
}

impl<T> From<CapacityFull<T>> for Refused {
    fn from(_: CapacityFull<T>) -> Self {
        Self(None)
    }
}

/// The refusal of the rule `$kind` at `$at`, its reason the sentence the pieces after them make. One
/// call, whatever the sentence is made of.
macro_rules! refused {
    ($kind:expr, $at:expr, $($pieces:tt)+) => {
        wz_session_core::pieces_call!(refuse, ($kind, &$at), [] [] $($pieces)+)
    };
}

#[inline(never)]
fn refuse(kind: RefusalKind, at: &Pointer<'_>, text: &str, stated: &[Piece<'_>]) -> Refused {
    Refusal::new(kind, at, try_text_of(text, stated)).into()
}

/// A refusal for something `name` is, between what the sentence says `before` it and `after`. One
/// call of few words, as most refusals name one thing.
#[inline(never)]
fn refuse_named(
    kind: RefusalKind,
    at: &Pointer<'_>,
    before: &str,
    name: &str,
    after: &str,
) -> Refused {
    refused![kind, at, before, name, after]
}

impl From<crate::json_doc::Refused> for Refused {
    /// What the readers every document shares refuse a value for: it is of another type than its
    /// member's.
    #[inline(never)]
    fn from(refused: crate::json_doc::Refused) -> Self {
        let kind = RefusalKind::WrongType;
        match DocError::from(refused) {
            DocError::Invalid { path, reason } => Refusal { kind, path, reason }.into(),
            DocError::NoRoom => Self(None),
            syntax => refused![kind, Pointer::text(""), syntax],
        }
    }
}

/// Refuse a member twice: a repeat that resolved silently would make a typo read as a choice.
#[inline(never)]
fn check_distinct(entries: &Entries, at: &Pointer<'_>) -> Result<(), Refused> {
    for (i, (key, _)) in entries.iter().enumerate() {
        if entries.iter().take(i).any(|(earlier, _)| earlier == key) {
            let at = at.key(key);
            let kind = RefusalKind::DuplicateField;
            return Err(refuse_named(
                kind,
                &at,
                "the member `",
                key,
                "` is stated twice",
            ));
        }
    }
    Ok(())
}

/// The refusals of the two ends of a range.
#[derive(Clone, Copy)]
struct Ends {
    below: RefusalKind,
    above: RefusalKind,
}

const PLAIN: Ends = Ends {
    below: RefusalKind::ValueOutOfRange,
    above: RefusalKind::ValueOutOfRange,
};

/// An object of the catalog whose members are those of its shape, read by their keys: each is
/// refused at its own place.
// Out of line, each read: a catalog is read once, and each inlined copy carried the search of the
// members, the comparison of a key's text and the building of a refusal.
#[derive(Clone, Copy)]
struct Body<'a> {
    at: &'a Pointer<'a>,
    entries: &'a Entries,
}

impl<'a> Body<'a> {
    /// The object `value` at `at`, whose members are those of the schema's `shape`: an unknown member,
    /// a repeated one and a missing required one are refused, in that order.
    #[inline(never)]
    fn read(value: &'a Json5Value, at: &'a Pointer<'a>, shape: Shape) -> Result<Self, Refused> {
        let entries = at.object(value)?;
        let allowed = shape.members();
        for (key, _) in entries {
            if !key_names(allowed).any(|name| name == key) {
                return Err(refused![
                    RefusalKind::UnknownField,
                    at.key(key),
                    "unknown member `",
                    key,
                    "` (allowed here: ",
                    allowed,
                    ")"
                ]);
            }
        }
        check_distinct(entries, at)?;
        let body = Self { at, entries };
        for key in key_names(shape.required()) {
            if body.get(key).is_none() {
                let kind = RefusalKind::MissingField;
                return Err(refuse_named(kind, at, "the member `", key, "` is required"));
            }
        }
        Ok(body)
    }

    /// The member `key`, when there is one.
    #[inline(never)]
    fn get(&self, key: &str) -> Option<&'a Json5Value> {
        self.entries.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    /// Where the member `key` stands.
    fn key<'b>(&self, key: &'b str) -> Pointer<'b>
    where
        'a: 'b,
    {
        self.at.key(key)
    }

    /// The member `key`, which its shape requires, so [`Self::read`] has found it.
    fn present(&self, key: &str) -> &'a Json5Value {
        self.get(key).unwrap_or(&ABSENT)
    }

    /// The string the required member `key` is.
    #[inline(never)]
    fn string(&self, key: &str) -> Result<&'a str, Refused> {
        let at = self.key(key);
        Ok(at.read_string(self.present(key))?)
    }

    /// The number from `min` to `max` the member `key` is; 0 for one left out.
    #[inline(never)]
    fn bounded(&self, key: &str, min: u64, max: u64, ends: Ends) -> Result<u64, Refused> {
        let Some(value) = self.get(key) else {
            return Ok(0);
        };
        let at = self.key(key);
        let number = uint(value, &at)?;
        let (kind, says, end) = if number < min {
            (ends.below, " is below ", min)
        } else if number > max {
            (ends.above, " is above ", max)
        } else {
            return Ok(number);
        };
        Err(refused![kind, at, number, says, end])
    }

    /// The number from 1 to `max` the member `key` is, when there is one.
    fn optional(&self, key: &str, max: u32, ends: Ends) -> Result<Option<u32>, Refused> {
        // One left out is the only one that reads as 0.
        let number = self.bounded(key, 1, u64::from(max), ends)?;
        Ok(Some(number as u32).filter(|number| *number != 0))
    }
}

/// What a required member that is not there is read as, which [`Body::read`] has ruled out.
static ABSENT: Json5Value = Json5Value::Null;

/// The items of the list `value` at `at`, refused for `none` when it has none.
#[inline(never)]
fn items<'v>(
    value: &'v Json5Value,
    at: &Pointer<'_>,
    none: &str,
) -> Result<&'v [Json5Value], Refused> {
    let items = at.array(value)?;
    match items.is_empty() {
        true => Err(refused![RefusalKind::Empty, at, none]),
        false => Ok(items),
    }
}

/// Refuse more than `most` `what`, as many as the capacity `under` the catalog is read under.
#[inline(never)]
fn check_under(
    kind: RefusalKind,
    at: &Pointer<'_>,
    (count, what): (usize, &str),
    (most, under): (usize, &str),
) -> Result<(), Refused> {
    if count <= most {
        return Ok(());
    }
    Err(refused![
        kind,
        at,
        count,
        " ",
        what,
        ", and the ",
        under,
        " it is read under is ",
        most
    ])
}

/// An unsigned integer as the catalog writes one: a plain decimal number, or a string of decimal
/// or `0x` hex digits. Another spelling is [`RefusalKind::WrongType`]; digits that do not fit in
/// 64 bits are [`RefusalKind::ValueOutOfRange`].
fn uint(value: &Json5Value, at: &Pointer<'_>) -> Result<u64, Refused> {
    uint_of(value).map_err(|not| {
        let kind = match not {
            NotUint::TooLarge(_) => RefusalKind::ValueOutOfRange,
            _ => RefusalKind::WrongType,
        };
        let digits = "` is not decimal digits, nor `0x` and hex digits";
        refused![kind, at, not.reason(digits, digits)]
    })
}

#[inline(never)]
fn check_name(text: &str, at: &Pointer<'_>) -> Result<(), Refused> {
    let fits = !text.is_empty()
        && text.len() <= 64
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'));
    match fits {
        true => Ok(()),
        false => Err(refuse_named(
            RefusalKind::InvalidName,
            at,
            "`",
            text,
            "` is not a name: letters, digits, `_`, `-` and `.`, 1 to 64 bytes",
        )),
    }
}

/// A literal key: a key expression with no wildcard, which a publisher can put on.
fn check_key_expr(text: &str, at: &Pointer<'_>) -> Result<(), Refused> {
    let kind = RefusalKind::KeyExpr;
    if let Err(refusal) = validate_keyexpr(text) {
        return Err(refused![
            kind,
            at,
            "`",
            text,
            "` is not a key expression: ",
            refusal
        ]);
    }
    if text.contains(['*', '$']) {
        let why = "` is a pattern: a message is put on a literal key";
        return Err(refuse_named(kind, at, "`", text, why));
    }
    Ok(())
}

/// A catalog's text read by the workspace's JSON reader, bounded as a profile's is: a text that is
/// not JSON5, or nests deeper than [`MAX_CATALOG_JSON_DEPTH`], is [`RefusalKind::Syntax`].
pub fn read_catalog(text: &str) -> Result<Json5Value, Refusal> {
    read_tree(text, MAX_CATALOG_JSON_DEPTH).map_err(|e| match e.is_no_room() {
        true => Refusal::NO_ROOM,
        false => Refusal::new(
            RefusalKind::Syntax,
            &Pointer::text(""),
            try_sentence!["not JSON5 at byte ", e.offset, ": expected ", e.expected],
        ),
    })
}

/// An object the catalog reads, by its schema's `$defs` name. The schema's own lists of each
/// one's members are held equal to [`Self::members`] and [`Self::required`] by a unit test.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    /// The catalog document.
    Catalog,
    /// One node.
    Node,
    /// The catalog's supervision.
    CatalogSupervision,
    /// One message.
    Message,
    /// A message's protection.
    Protection,
    /// A sender a receiver binds a slot to.
    Sender,
    /// A field of a message's instance key.
    KeyField,
    /// A message's supervision.
    MessageSupervision,
}

impl Shape {
    /// Every object the catalog reads.
    pub const ALL: [Self; 8] = [
        Self::Catalog,
        Self::Node,
        Self::CatalogSupervision,
        Self::Message,
        Self::Protection,
        Self::Sender,
        Self::KeyField,
        Self::MessageSupervision,
    ];

    /// Its `$defs` name.
    pub fn name(self) -> &'static str {
        match self {
            Self::Catalog => "catalog",
            Self::Node => "node",
            Self::CatalogSupervision => "catalog_supervision",
            Self::Message => "message",
            Self::Protection => "protection",
            Self::Sender => "sender",
            Self::KeyField => "key_field",
            Self::MessageSupervision => "message_supervision",
        }
    }

    /// The members it may hold, as a key list is written ([`crate::json_doc::key_names`]).
    pub fn members(self) -> &'static str {
        match self {
            Self::Catalog => "nodes, e2e_profiles, segment_profiles, supervision, messages",
            Self::Node => "name, address",
            Self::CatalogSupervision => "start_delay_ms",
            Self::Message => {
                "key_expr, id, publishers, subscribers, period_ms, protection, senders, \
                 instance_key, replay_depth, supervision, segment_profile"
            }
            Self::Protection => "profile, values",
            Self::Sender => "node, id",
            Self::KeyField => "field, values",
            Self::MessageSupervision => "factor, awaited",
        }
    }

    /// The members it must hold, written as [`Self::members`] is.
    pub fn required(self) -> &'static str {
        match self {
            Self::Catalog => "nodes, messages",
            Self::Node => "name",
            Self::CatalogSupervision => "start_delay_ms",
            Self::Message => "key_expr, id, publishers, subscribers",
            Self::Protection => "profile, values",
            Self::Sender => "node, id",
            Self::KeyField => "field, values",
            Self::MessageSupervision => "factor",
        }
    }
}

/// One node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    /// Its name.
    pub name: String,
    /// Its address, when the catalog states one.
    pub address: Option<u64>,
}

/// A named profile document, as the catalog holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    /// The name the messages refer to it by.
    pub name: String,
    /// The document, with the spelling of its numbers as written.
    pub tree: Json5Value,
}

impl Document {
    /// The document as JSON5 text, numbers spelled as written: the text a profile reader reads
    /// as it reads [`Self::tree`].
    pub fn text(&self) -> String {
        self.tree.to_json5_text()
    }
}

/// How a message is protected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Protection {
    /// Its profile, an index into [`CatalogPlan::e2e_profiles`].
    pub profile: usize,
    /// The header values, as written.
    pub values: Json5Value,
}

/// A sender a receiver binds a slot to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sender {
    /// The sending node, an index into [`CatalogPlan::nodes`].
    pub node: usize,
    /// The sender identity its frames carry.
    pub id: u64,
}

/// One value an instance-key field may take.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyValue {
    /// An unsigned integer.
    Number(u64),
    /// A string.
    Text(String),
}

/// One field of an instance key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyField {
    /// The payload field.
    pub field: String,
    /// The values it may take.
    pub values: Vec<KeyValue>,
}

/// How the reception of a message is supervised.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Supervision {
    /// How many periods a stream may miss.
    pub factor: u16,
    /// Whether a stream can be lost before its first reception.
    pub awaited: bool,
}

/// One message, resolved: every reference an index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    /// The literal key it is put on.
    pub key_expr: String,
    /// Its id.
    pub id: u32,
    /// The nodes that publish it.
    pub publishers: Vec<usize>,
    /// The nodes that subscribe to it.
    pub subscribers: Vec<usize>,
    /// Its period; `None` for an event message.
    pub period_ms: Option<u32>,
    /// Its protection.
    pub protection: Option<Protection>,
    /// The senders its receivers bind their slots to; empty for one stream.
    pub senders: Vec<Sender>,
    /// Its instance key; empty for one instance.
    pub instance_key: Vec<KeyField>,
    /// How many of its last frames a publisher keeps.
    pub replay_depth: Option<u32>,
    /// Its supervision.
    pub supervision: Option<Supervision>,
    /// Its segment profile, an index into [`CatalogPlan::segment_profiles`].
    pub segment_profile: Option<usize>,
}

/// The rules of a catalog that depend on what a profile says, asked by [`CatalogPlan::read`] at
/// the place in the reading where each is reported. Each answer is the reason of a refusal, or that
/// the heap had no room to judge; the reader names the rule and the place.
pub trait CatalogJudge {
    /// Whether the e2e profile document `tree` is one the profile reader accepts.
    fn e2e_profile(&self, tree: &Json5Value) -> Result<(), DocError>;

    /// Whether the segment profile document `tree` is one the segment profile reader accepts.
    fn segment_profile(&self, tree: &Json5Value) -> Result<(), DocError>;

    /// Whether `message`, which is protected, can be sent and received under `profile`, its
    /// e2e profile document: its header values build a frame for every node that publishes it and
    /// give every node that subscribes to it (or, when none does, a node with no address) its
    /// expected header, and the profile's message cell can carry its senders within
    /// `sender_slots`. `nodes` are the catalog's, which the message's lists index.
    fn protection(
        &self,
        profile: &Json5Value,
        message: &Message,
        nodes: &[Node],
        sender_slots: usize,
    ) -> Result<(), ProtectionRefusal>;
}

/// Why a [`CatalogJudge`] refused a message's protection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProtectionRefusal {
    /// The profile reader refuses the profile, for this reason.
    Profile(DocError),
    /// The header values are refused for a node, for this reason.
    Values(String),
    /// The heap has no room for what judging the protection makes, or for why it is refused.
    NoRoom,
    /// The profile's message cell names no sender part, or the part cannot hold every identity.
    SendersUnsupported,
}

/// A catalog read and judged: every reference an index, every number the value it stands for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogPlan {
    nodes: Vec<Node>,
    e2e_profiles: Vec<Document>,
    segment_profiles: Vec<Document>,
    start_delay_ms: u32,
    messages: Vec<Message>,
}

/// Where the node called `wanted`, which the string at `at` is, stands among `nodes`.
#[inline(never)]
fn node_called(nodes: &[Node], wanted: &str, at: &Pointer<'_>) -> Result<usize, Refused> {
    let called = nodes.iter().position(|node| node.name == wanted);
    called.ok_or_else(|| {
        let kind = RefusalKind::UnknownNode;
        refuse_named(kind, at, "no node is named `", wanted, "`")
    })
}

/// Where the document the member `key` of `body` names stands among `documents`, refused as `none` says
/// when none is called so.
#[inline(never)]
fn document_called(
    documents: &[Document],
    body: &Body<'_>,
    key: &str,
    (kind, none): (RefusalKind, &str),
) -> Result<usize, Refused> {
    let wanted = body.string(key)?;
    let called = documents.iter().position(|d| d.name == wanted);
    called.ok_or_else(|| refuse_named(kind, &body.key(key), none, wanted, "`"))
}

/// The documents of the profile map `key` of `body`, each judged by `judge`.
///
/// A profile is judged on its tree: the catalog is read under [`MAX_CATALOG_JSON_DEPTH`], two
/// levels above a profile's own bound, so the tree is one the profile's text reader would read
/// whole, and its numbers keep the spelling they were written with.
#[inline(never)]
fn read_documents(
    body: &Body<'_>,
    key: &str,
    invalid: RefusalKind,
    judge: &dyn Fn(&Json5Value) -> Result<(), DocError>,
    out: &mut Vec<Document>,
) -> Result<(), Refused> {
    let Some(value) = body.get(key) else {
        return Ok(());
    };
    let at = body.key(key);
    let entries = at.object(value)?;
    check_distinct(entries, &at)?;
    if entries.len() > MAX_NUMBERED {
        return Err(refused![
            RefusalKind::ValueOutOfRange,
            at,
            "at most ",
            MAX_NUMBERED,
            " profiles of one kind"
        ]);
    }
    for (key, tree) in entries {
        let here = at.key(key);
        check_name(key, &here)?;
        here.object(tree)?;
        judge(tree).map_err(|why| refused_document(invalid, &here, &why))?;
        let document = Document {
            name: kept_text(key)?,
            tree: tree.try_clone()?,
        };
        push_heap_row(out, document)?;
    }
    Ok(())
}

/// The refusal by the rule `invalid` of the profile document at `at`, which its reader refused for
/// `why`.
#[inline(never)]
fn refused_document(invalid: RefusalKind, at: &Pointer<'_>, why: &DocError) -> Refused {
    match why.is_no_room() {
        true => Refused(None),
        false => refused![invalid, at, why],
    }
}

#[inline(never)]
fn read_nodes(body: &Body<'_>, out: &mut Vec<Node>) -> Result<(), Refused> {
    let at = body.key("nodes");
    let items = items(
        body.present("nodes"),
        &at,
        "a catalog has at least one node",
    )?;
    if items.len() > MAX_NUMBERED {
        return Err(refused![
            RefusalKind::ValueOutOfRange,
            at,
            "at most ",
            MAX_NUMBERED,
            " nodes"
        ]);
    }
    for (i, item) in items.iter().enumerate() {
        let here = at.index(i);
        let body = Body::read(item, &here, Shape::Node)?;
        let name = body.string("name")?;
        check_name(name, &body.key("name"))?;
        let address = body.bounded("address", 0, u64::MAX, PLAIN)?;
        if out.iter().any(|node| node.name == name) {
            return Err(refuse_named(
                RefusalKind::DuplicateNode,
                &body.key("name"),
                "a node is already named `",
                name,
                "`",
            ));
        }
        let node = Node {
            name: kept_text(name)?,
            address: body.get("address").map(|_| address),
        };
        push_heap_row(out, node)?;
    }
    Ok(())
}

/// The `nodes` the list `items` at `at` names, each once.
#[inline(never)]
fn read_node_list(
    items: &[Json5Value],
    at: &Pointer<'_>,
    nodes: &[Node],
    out: &mut Vec<usize>,
) -> Result<(), Refused> {
    // Every item is a name before any is looked up.
    for named in [false, true] {
        for (j, item) in items.iter().enumerate() {
            let here = at.index(j);
            let wanted = here.read_string(item)?;
            if !named {
                continue;
            }
            let index = node_called(nodes, wanted, &here)?;
            if out.contains(&index) {
                let kind = RefusalKind::DuplicateNode;
                return Err(refuse_named(kind, &here, "`", wanted, "` is named twice"));
            }
            push_heap_row(out, index)?;
        }
    }
    Ok(())
}

/// The senders of the message `body`, at most `slots` of them.
#[inline(never)]
fn read_senders(
    body: &Body<'_>,
    nodes: &[Node],
    slots: usize,
    out: &mut Vec<Sender>,
) -> Result<(), Refused> {
    let Some(value) = body.get("senders") else {
        return Ok(());
    };
    let at = body.key("senders");
    let items = items(value, &at, "the list names no sender")?;
    check_under(
        RefusalKind::TooManySenders,
        &at,
        (items.len(), "senders"),
        (slots, "E2E_SENDER_SLOTS"),
    )?;
    // Every item is a sender before any node is looked up.
    for named in [false, true] {
        for (j, item) in items.iter().enumerate() {
            let here = at.index(j);
            let body = Body::read(item, &here, Shape::Sender)?;
            let wanted = body.string("node")?;
            let id = body.bounded("id", 0, u64::MAX, PLAIN)?;
            if !named {
                continue;
            }
            let node = node_called(nodes, wanted, &body.key("node"))?;
            if out.iter().any(|s| s.node == node || s.id == id) {
                return Err(refused![
                    RefusalKind::DuplicateSender,
                    here,
                    "`",
                    wanted,
                    "` or the identity ",
                    id,
                    " is stated twice"
                ]);
            }
            push_heap_row(out, Sender { node, id })?;
        }
    }
    Ok(())
}

/// The instance key of the message `body`, within the `INSTANCE_KEY_FIELDS` and
/// `INSTANCES_PER_MESSAGE` the catalog is read under, as `limits` states them: the bounds a keyer of
/// the message is made under, so a catalog cannot declare an instance key its nodes would refuse to
/// key by.
#[inline(never)]
fn read_instance_key(
    body: &Body<'_>,
    limits: &Limits,
    out: &mut Vec<KeyField>,
) -> Result<(), Refused> {
    let Some(value) = body.get("instance_key") else {
        return Ok(());
    };
    let at = body.key("instance_key");
    let listed = items(value, &at, "the instance key names no field")?;
    check_under(
        RefusalKind::TooManyKeyFields,
        &at,
        (listed.len(), "fields"),
        (limits.key_fields, "INSTANCE_KEY_FIELDS"),
    )?;
    let mut instances = Some(1usize);
    for (j, item) in listed.iter().enumerate() {
        let here = at.index(j);
        let body = Body::read(item, &here, Shape::KeyField)?;
        let name = body.string("field")?;
        let field_at = body.key("field");
        if name.is_empty() {
            let why = "the field is not named";
            return Err(refused![RefusalKind::Empty, field_at, why]);
        }
        let known = out.iter().any(|f| f.field == name);
        let field = KeyField {
            field: kept_text(name)?,
            values: Vec::new(),
        };
        push_heap_row(out, field)?;
        let Some(field) = out.last_mut() else {
            continue;
        };
        let values_at = body.key("values");
        let values = items(
            body.present("values"),
            &values_at,
            "the field takes no value",
        )?;
        for (k, item) in values.iter().enumerate() {
            let value_at = values_at.index(k);
            let value = match item {
                Json5Value::String(text) => KeyValue::Text(kept_text(text)?),
                other => KeyValue::Number(uint(other, &value_at)?),
            };
            if field.values.contains(&value) {
                let why = "the value is listed twice";
                return Err(refused![RefusalKind::DuplicateInstanceKey, value_at, why]);
            }
            push_heap_row(&mut field.values, value)?;
        }
        if known {
            return Err(refuse_named(
                RefusalKind::DuplicateInstanceKey,
                &field_at,
                "the field `",
                name,
                "` is named twice",
            ));
        }
        instances = instances.and_then(|product| product.checked_mul(values.len()));
    }
    if instances.is_none_or(|product| product > limits.instances) {
        return Err(refused![
            RefusalKind::TooManyInstances,
            at,
            "the lists of values make more instances than the INSTANCES_PER_MESSAGE it is read \
             under, ",
            limits.instances
        ]);
    }
    Ok(())
}

/// The rules that relate `message`, read from `body`, to its own members and to the messages `earlier`
/// than it.
#[inline(never)]
fn check_message(
    body: &Body<'_>,
    message: &Message,
    earlier: &[Message],
    nodes: &[Node],
) -> Result<(), Refused> {
    if earlier.iter().any(|m| m.key_expr == message.key_expr) {
        return Err(refuse_named(
            RefusalKind::DuplicateKeyExpr,
            &body.key("key_expr"),
            "another message is put on `",
            &message.key_expr,
            "`",
        ));
    }
    if earlier.iter().any(|m| m.id == message.id) {
        return Err(refused![
            RefusalKind::DuplicateId,
            body.key("id"),
            "another message has the id ",
            message.id
        ]);
    }
    if let Some(supervision) = message.supervision {
        let at = body.key("supervision");
        let Some(period) = message.period_ms else {
            let why = "only a periodic message has a reception deadline";
            return Err(refused![RefusalKind::SupervisionWithoutPeriod, at, why]);
        };
        let deadline = u64::from(period) * u64::from(supervision.factor);
        if deadline > MAX_DEADLINE_MS {
            return Err(refused![
                RefusalKind::DeadlineOutOfRange,
                at.key("factor"),
                "the deadline ",
                deadline,
                " ms is above ",
                MAX_DEADLINE_MS,
                " ms"
            ]);
        }
    }
    if message.senders.is_empty() {
        return Ok(());
    }
    let at = body.key("senders");
    if message.protection.is_none() {
        let why = "a receiver tells senders apart by the protection header";
        return Err(refused![RefusalKind::SendersWithoutProtection, at, why]);
    }
    for (j, sender) in message.senders.iter().enumerate() {
        if !message.publishers.contains(&sender.node) {
            return Err(refuse_named(
                RefusalKind::SenderNotPublisher,
                &at.index(j).key("node"),
                "`",
                nodes.get(sender.node).map_or("", |node| &node.name),
                "` does not publish the message",
            ));
        }
    }
    if !message.instance_key.is_empty() {
        let why = "a message keeps its streams by sender or by instance, not both";
        let at = body.key("instance_key");
        return Err(refused![RefusalKind::InstanceKeyWithSenders, at, why]);
    }
    Ok(())
}

/// The protection `value` of the message `body`, under one of `profiles`.
fn read_protection(
    body: &Body<'_>,
    value: &Json5Value,
    profiles: &[Document],
) -> Result<Protection, Refused> {
    let at = body.key("protection");
    let body = Body::read(value, &at, Shape::Protection)?;
    // Both members are judged for their type before the profile is looked up.
    body.string("profile")?;
    let values = body.present("values");
    body.key("values").object(values)?;
    let none = (RefusalKind::UnknownE2eProfile, "no e2e profile is named `");
    Ok(Protection {
        profile: document_called(profiles, &body, "profile", none)?,
        values: values.try_clone()?,
    })
}

/// The `refusal` of the protection of the message `body`, at its place.
fn refused_protection(body: &Body<'_>, refusal: ProtectionRefusal) -> Refused {
    let at = body.key("protection");
    let at = at.key("values");
    match refusal {
        ProtectionRefusal::Profile(why) => {
            refused_document(RefusalKind::E2eProfileInvalid, &at, &why)
        }
        ProtectionRefusal::Values(reason) => {
            Refusal::new(RefusalKind::ValuesInvalid, &at, Ok(reason)).into()
        }
        ProtectionRefusal::NoRoom => Refused(None),
        ProtectionRefusal::SendersUnsupported => refused![
            RefusalKind::SendersUnsupportedByProfile,
            body.key("senders"),
            "the profile's message cell names no sender part, or the part cannot hold every \
             identity"
        ],
    }
}

impl CatalogPlan {
    /// Read and judge a catalog document, asking `judge` the rules that depend on a profile.
    pub fn read(
        root: &Json5Value,
        limits: Limits,
        judge: &dyn CatalogJudge,
    ) -> Result<Self, Refusal> {
        let mut plan = Self {
            nodes: Vec::new(),
            e2e_profiles: Vec::new(),
            segment_profiles: Vec::new(),
            start_delay_ms: 0,
            messages: Vec::new(),
        };
        match plan.read_in(root, &limits, judge) {
            Ok(()) => Ok(plan),
            Err(refused) => Err(refused.into()),
        }
    }

    /// Read `root` into this plan, which has nothing yet.
    // What is read goes where it stays as it is read: a refusal then lets go of it in one place,
    // not at every step.
    #[inline(never)]
    fn read_in(
        &mut self,
        root: &Json5Value,
        limits: &Limits,
        judge: &dyn CatalogJudge,
    ) -> Result<(), Refused> {
        let doc = Pointer::text("");
        let body = Body::read(root, &doc, Shape::Catalog)?;
        read_nodes(&body, &mut self.nodes)?;
        read_documents(
            &body,
            "e2e_profiles",
            RefusalKind::E2eProfileInvalid,
            &|tree| judge.e2e_profile(tree),
            &mut self.e2e_profiles,
        )?;
        read_documents(
            &body,
            "segment_profiles",
            RefusalKind::SegmentProfileInvalid,
            &|tree| judge.segment_profile(tree),
            &mut self.segment_profiles,
        )?;
        if let Some(value) = body.get("supervision") {
            let at = body.key("supervision");
            let body = Body::read(value, &at, Shape::CatalogSupervision)?;
            let delay = body.bounded("start_delay_ms", 0, MAX_START_DELAY_MS, PLAIN)?;
            self.start_delay_ms = delay as u32;
        }
        let at = body.key("messages");
        let items = at.array(body.present("messages"))?;
        check_under(
            RefusalKind::TooManyMessages,
            &at,
            (items.len(), "messages"),
            (limits.messages, "MESSAGE_CATALOG_ENTRIES"),
        )?;
        for (i, item) in items.iter().enumerate() {
            self.read_message(item, &at.index(i), limits, judge)?;
        }
        Ok(())
    }

    /// One message more at `at`: its shape, then the rules that relate it to the rest, then the
    /// rules `judge` answers for its protection.
    #[inline(never)]
    fn read_message(
        &mut self,
        value: &Json5Value,
        at: &Pointer<'_>,
        limits: &Limits,
        judge: &dyn CatalogJudge,
    ) -> Result<(), Refused> {
        let body = Body::read(value, at, Shape::Message)?;
        let none = Message {
            key_expr: String::new(),
            id: 0,
            publishers: Vec::new(),
            subscribers: Vec::new(),
            period_ms: None,
            protection: None,
            senders: Vec::new(),
            instance_key: Vec::new(),
            replay_depth: None,
            supervision: None,
            segment_profile: None,
        };
        push_heap_row(&mut self.messages, none)?;
        let Some((message, earlier)) = self.messages.split_last_mut() else {
            return Ok(());
        };
        let nodes = self.nodes.as_slice();
        message.key_expr = kept_text(body.string("key_expr")?)?;
        check_key_expr(&message.key_expr, &body.key("key_expr"))?;
        message.id = body.bounded("id", 0, u32::MAX.into(), PLAIN)? as u32;
        let at = body.key("publishers");
        let named = items(body.present("publishers"), &at, "the list names no node")?;
        read_node_list(named, &at, nodes, &mut message.publishers)?;
        let at = body.key("subscribers");
        let named = at.array(body.present("subscribers"))?;
        read_node_list(named, &at, nodes, &mut message.subscribers)?;
        let ends = Ends {
            below: RefusalKind::PeriodZero,
            above: RefusalKind::ValueOutOfRange,
        };
        message.period_ms = body.optional("period_ms", u32::MAX, ends)?;
        if let Some(value) = body.get("protection") {
            message.protection = Some(read_protection(&body, value, &self.e2e_profiles)?);
        }
        read_senders(&body, nodes, limits.sender_slots, &mut message.senders)?;
        read_instance_key(&body, limits, &mut message.instance_key)?;
        let deepest = u32::try_from(limits.replay_depth_max).unwrap_or(u32::MAX);
        let ends = Ends {
            below: RefusalKind::ReplayDepthOutOfRange,
            above: RefusalKind::ReplayDepthOutOfRange,
        };
        message.replay_depth = body.optional("replay_depth", deepest, ends)?;
        if let Some(value) = body.get("supervision") {
            let at = body.key("supervision");
            let body = Body::read(value, &at, Shape::MessageSupervision)?;
            let factor = body.bounded("factor", 1, u16::MAX.into(), PLAIN)? as u16;
            let awaited = match body.get("awaited") {
                Some(value) => body.key("awaited").read_bool(value)?,
                None => true,
            };
            message.supervision = Some(Supervision { factor, awaited });
        }
        if body.get("segment_profile").is_some() {
            let none = (
                RefusalKind::UnknownSegmentProfile,
                "no segment profile is named `",
            );
            let profiles = &self.segment_profiles;
            let profile = document_called(profiles, &body, "segment_profile", none)?;
            message.segment_profile = Some(profile);
        }
        check_message(&body, message, earlier, nodes)?;
        // A protection names a profile the catalog read: `read_protection` refused any other.
        let protection = message.protection.as_ref();
        let Some(profile) = protection.and_then(|p| self.e2e_profiles.get(p.profile)) else {
            return Ok(());
        };
        judge
            .protection(&profile.tree, message, nodes, limits.sender_slots)
            .map_err(|refusal| refused_protection(&body, refusal))
    }

    /// The nodes, in the catalog's order.
    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }

    /// The e2e profiles.
    pub fn e2e_profiles(&self) -> &[Document] {
        &self.e2e_profiles
    }

    /// The segment profiles.
    pub fn segment_profiles(&self) -> &[Document] {
        &self.segment_profiles
    }

    /// The start delay every supervisor of the deployment has; 0 when the catalog states none.
    pub fn supervision_start_delay_ms(&self) -> u32 {
        self.start_delay_ms
    }

    /// The messages, in the catalog's order.
    pub fn messages(&self) -> &[Message] {
        &self.messages
    }
}

#[cfg(test)]
mod tests {
    use alloc::string::String;

    use wz_session_core::json5::Json5Value;

    use super::{
        read_catalog, CatalogJudge, CatalogPlan, Message, Node, ProtectionRefusal, Refusal,
        RefusalKind,
    };
    use crate::json_doc::DocError;
    use crate::message_catalog_table::Limits;

    const LIMITS: Limits = Limits {
        messages: 4,
        replay_depth_max: 4,
        sender_slots: 2,
        key_fields: 2,
        instances: 8,
    };

    /// A judge that refuses every e2e profile with `profile` and every protection with
    /// `protection`, when they are set, and accepts everything else.
    struct Stub {
        profile: Option<&'static str>,
        protection: Option<ProtectionRefusal>,
    }

    const ACCEPTS: Stub = Stub {
        profile: None,
        protection: None,
    };

    impl CatalogJudge for Stub {
        fn e2e_profile(&self, _tree: &Json5Value) -> Result<(), DocError> {
            self.profile
                .map_or(Ok(()), |reason| Err(DocError::invalid("", reason)))
        }

        fn segment_profile(&self, _tree: &Json5Value) -> Result<(), DocError> {
            Ok(())
        }

        fn protection(
            &self,
            _profile: &Json5Value,
            _message: &Message,
            _nodes: &[Node],
            _sender_slots: usize,
        ) -> Result<(), ProtectionRefusal> {
            self.protection.clone().map_or(Ok(()), Err)
        }
    }

    fn read(text: &str, judge: &Stub) -> Result<CatalogPlan, Refusal> {
        CatalogPlan::read(&read_catalog(text).expect("JSON5"), LIMITS, judge)
    }

    const PROTECTED: &str = "{nodes: [{name: 'north'}, {name: 'south'}], e2e_profiles: {p: {}}, \
         messages: [{key_expr: 'k/one', id: 1, publishers: ['north'], subscribers: ['south'], \
         protection: {profile: 'p', values: {}}}]}";

    #[test]
    fn an_accepted_catalog_holds_every_reference_as_an_index() {
        let plan = read(PROTECTED, &ACCEPTS).expect("accepted");
        assert_eq!(plan.nodes().len(), 2);
        assert_eq!(plan.e2e_profiles()[0].name, "p");
        let message = &plan.messages()[0];
        assert_eq!(message.publishers, [0]);
        assert_eq!(message.subscribers, [1]);
        assert_eq!(message.protection.as_ref().map(|p| p.profile), Some(0));
    }

    #[test]
    fn a_profile_the_judge_refuses_is_reported_before_any_message() {
        // The message names a node no node is: the profile comes first in the reading.
        let text = "{nodes: [{name: 'north'}], e2e_profiles: {p: {}}, \
             messages: [{key_expr: 'k', id: 1, publishers: ['nobody'], subscribers: []}]}";
        let judge = Stub {
            profile: Some("the profile is wrong"),
            protection: None,
        };
        let refusal = read(text, &judge).expect_err("refused");
        assert_eq!(refusal.kind, RefusalKind::E2eProfileInvalid);
        assert_eq!(refusal.path, "/e2e_profiles/p");
        assert_eq!(refusal.reason, "the profile is wrong");
        assert_eq!(
            read(text, &ACCEPTS).expect_err("refused").kind,
            RefusalKind::UnknownNode
        );
    }

    #[test]
    fn each_protection_refusal_is_named_at_its_place() {
        let cases = [
            (
                ProtectionRefusal::Profile(DocError::invalid("", "profile")),
                RefusalKind::E2eProfileInvalid,
                "/messages/0/protection/values",
                "profile",
            ),
            (
                ProtectionRefusal::Values(String::from("values")),
                RefusalKind::ValuesInvalid,
                "/messages/0/protection/values",
                "values",
            ),
            (
                ProtectionRefusal::SendersUnsupported,
                RefusalKind::SendersUnsupportedByProfile,
                "/messages/0/senders",
                "the profile's message cell names no sender part, or the part cannot hold every \
                 identity",
            ),
            // The heap's refusal is none of the catalog's: it has no place and no reason.
            (ProtectionRefusal::NoRoom, RefusalKind::NoRoom, "", ""),
            (
                ProtectionRefusal::Profile(DocError::NoRoom),
                RefusalKind::NoRoom,
                "",
                "",
            ),
        ];
        for (answer, kind, path, reason) in cases {
            let judge = Stub {
                profile: None,
                protection: Some(answer),
            };
            let refusal = read(PROTECTED, &judge).expect_err("refused");
            assert_eq!((refusal.kind, refusal.path.as_str()), (kind, path));
            assert_eq!(refusal.reason, reason);
        }
    }

    #[test]
    fn a_protection_is_judged_after_the_rules_of_its_own_message() {
        // The second message repeats the first one's key: that is reported, and the judge, which
        // would refuse its protection, is not asked first.
        let text = "{nodes: [{name: 'north'}], e2e_profiles: {p: {}}, messages: [\
             {key_expr: 'k', id: 1, publishers: ['north'], subscribers: []}, \
             {key_expr: 'k', id: 2, publishers: ['north'], subscribers: [], \
              protection: {profile: 'p', values: {}}}]}";
        let judge = Stub {
            profile: None,
            protection: Some(ProtectionRefusal::SendersUnsupported),
        };
        let refusal = read(text, &judge).expect_err("refused");
        assert_eq!(refusal.kind, RefusalKind::DuplicateKeyExpr);
        assert_eq!(refusal.path, "/messages/1/key_expr");
    }

    /// A list is wholly of its type before any of its names is looked up, and a key's value is
    /// refused before its field is for being named twice. Turned red by a list read in one pass.
    #[test]
    fn what_a_list_is_of_is_refused_before_what_it_names() {
        let message = |members: &str| {
            alloc::format!(
                "{{nodes: [{{name: 'n'}}], messages: [{{key_expr: 'k', id: 1, \
                 subscribers: [], {members}}}]}}"
            )
        };
        let cases = [
            (
                "publishers: ['nobody', 7]",
                RefusalKind::WrongType,
                "/messages/0/publishers/1",
            ),
            (
                "publishers: ['n'], senders: [{node: 'nobody', id: 1}, {node: 'n'}]",
                RefusalKind::MissingField,
                "/messages/0/senders/1",
            ),
            (
                "publishers: ['n'], instance_key: [{field: 'f', values: [1]}, \
                 {field: 'f', values: [true]}]",
                RefusalKind::WrongType,
                "/messages/0/instance_key/1/values/0",
            ),
        ];
        for (members, kind, path) in cases {
            let refusal = read(&message(members), &ACCEPTS).expect_err(members);
            assert_eq!((refusal.kind, refusal.path.as_str()), (kind, path));
        }
    }

    /// A number a message leaves out is none, and one it states is that number. Turned red by a
    /// number left out that reads as 0.
    #[test]
    fn a_number_left_out_is_none() {
        let text = "{nodes: [{name: 'a', address: 0}, {name: 'b'}], messages: [\
             {key_expr: 'k', id: 0, publishers: ['a'], subscribers: []}, \
             {key_expr: 'l', id: 1, publishers: ['a'], subscribers: [], period_ms: 40, \
              replay_depth: 4, supervision: {factor: 2}}]}";
        let plan = read(text, &ACCEPTS).expect("accepted");
        let addresses: alloc::vec::Vec<_> = plan.nodes().iter().map(|n| n.address).collect();
        assert_eq!(addresses, [Some(0), None]);
        let [event, periodic] = plan.messages() else {
            panic!("two messages");
        };
        assert_eq!((event.period_ms, event.replay_depth), (None, None));
        assert_eq!(
            (periodic.period_ms, periodic.replay_depth),
            (Some(40), Some(4))
        );
        let supervision = periodic.supervision.expect("supervised");
        assert_eq!((supervision.factor, supervision.awaited), (2, true));
        assert!(event.supervision.is_none());
    }

    /// Two refusals no case of the reader's corpus reaches, in their words at their place.
    /// Turned red by a word of either changed.
    #[test]
    fn the_refusals_the_corpus_does_not_reach_are_said_in_these_words() {
        let unsigned = "{nodes: [{name: 'north'}], messages: [{key_expr: 'k', id: true, \
             publishers: ['north'], subscribers: []}]}";
        let refusal = read(unsigned, &ACCEPTS).expect_err("refused");
        assert_eq!(refusal.path, "/messages/0/id");
        assert_eq!(
            refusal.reason,
            alloc::format!(
                "expected an unsigned integer (a number, or a string of decimal or 0x hex \
                 digits), found {}",
                crate::json_doc::describe(&Json5Value::Bool(true))
            )
        );

        let sender = "{nodes: [{name: 'north'}], e2e_profiles: {p: {}}, messages: [{key_expr: \
             'k', id: 1, publishers: ['north'], subscribers: [], protection: {profile: 'p', \
             values: {}}, senders: [{node: 'nobody', id: 1}]}]}";
        let refusal = read(sender, &ACCEPTS).expect_err("refused");
        assert_eq!(
            (refusal.path.as_str(), refusal.reason.as_str()),
            ("/messages/0/senders/0/node", "no node is named `nobody`")
        );
    }
}
