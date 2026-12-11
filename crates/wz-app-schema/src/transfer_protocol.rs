// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A TRANSFER PROTOCOL: the description of how an APPLICATION moves one message larger than it will
//! put in one sample, over several samples on one key and, when it has them, over the messages
//! that open, end and abort the transfer on others.
//!
//! # What it says, and what it does not
//!
//! It says which bytes of which key mean what: the CHANNELS (a key each), the CLASSES of message a
//! channel carries and what tells one from another, and the ROLE each number of a message plays
//! (which transfer, how large, which piece). The layout of each message is a [`MessageLayout`].
//!
//! It does not say the procedure. What a sender does when it is told to come back later, when it
//! asks again, what ends a transfer: these are one machine, the same for every protocol, whose
//! steps a protocol that has no message for them passes over. So nothing here is a condition over
//! time or state, every check below is made when the description is read, and a message is read by
//! comparing at most a layout's fields.
//!
//! # The description
//!
//! ```text
//! { "name": "handover-a",
//!   "transfer": {
//!     "layouts": {
//!       "control": {"protobuf": [ {"name": "id", "number": 2},    {"name": "by", "number": 3},
//!                                 {"name": "bytes", "number": 6}, {"name": "word", "number": 7},
//!                                 {"name": "about", "number": 9}, {"name": "kind", "number": 11} ]},
//!       "chunk":   {"record": [ {"name": "id", "bytes": 4}, {"name": "at", "bytes": 3},
//!                               {"name": "bits", "bytes": 1,
//!                                "split": [{"name": "end", "lsb": 7, "width": 1}]},
//!                               {"name": "mark", "bytes": 2, "equals": "0x5AA5"} ]} },
//!     "channels": {
//!       "open":   {"layout": "control", "classes": {
//!         "offer":  {"when": {"kind": 8}, "roles": {"id": "id", "sender": "by", "target": "about",
//!                                                   "total": "bytes"}},
//!         "answer": {"when": {"kind": 9}, "roles": {"id": "id", "receiver": "by",
//!                                                   "result": "word"}} }},
//!       "pieces": {"layout": "chunk", "to": "node", "classes": {
//!         "piece":  {"roles": {"id": "id", "index": "at", "last": "bits.end"}} }} },
//!     "pieces":  {"size": "first", "order": "strict"},
//!     "id":      {"lsb": 0, "width": 24},
//!     "results": {"accepted": 20, "busy": 30, "no_room": 40},
//!     "target":  {"keys": "keys-a"},
//!     "total_max": 1048576 } }
//! ```
//!
//! * `channels` names each key a transfer uses. `to` says whom its messages are sent to: `"key"`,
//!   the default, whoever subscribes to the key, carried as any sample is; `"node"`, the one node a
//!   message is for, over the link that reaches it, refused when no link does. A reader reads both
//!   alike.
//! * `classes` names the messages of a channel ([`Class`]); `when` holds fields to values, and two
//!   classes of one channel must differ in a field both hold, so a message is never two things.
//!   `roles` gives numbers of the message their meaning ([`Role`]); the rest are left alone.
//! * A protocol has exactly one `piece` class, its layout a `record`: the chunk follows the header.
//!   With no other class it is a message cut into pieces that say everything themselves. A
//!   protocol whose messages state no `id` moves one transfer at a time.
//! * `pieces.size` is needed when a piece says its `index` and not its `offset`: the bytes of every
//!   piece but the last, a number, or `"first"`, as many as the transfer's first piece has.
//!   `pieces.order` is `"any"`, the default, or `"strict"`: a piece out of its turn ends the transfer.
//! * `id` is the run of the id's bits that counts from one transfer of a sender to its next; the
//!   others are the sender's own. The whole id by default.
//! * `results` and `reasons` call the values of those roles by name. `accepted` is the result of an
//!   answer that takes the transfer, and required with one; `busy` asks to be asked again; any
//!   other refuses.
//! * `target` says whose name the `target` role's number is: the table of keys called `keys`, which
//!   the whole message is read under once it is joined.

use alloc::string::String;
use alloc::vec::Vec;

use wz_session_core::json5::Json5Value;
use wz_session_core::sentence;

use crate::e2e_profile::read_name;
use crate::json_doc::{optional, read_json, DocError, Entries, Pointer};
use crate::layout_table::Cell;
use crate::message_layout::MessageLayout;
use crate::segment_profile::MAX_TOTAL_BYTES;

/// The key under which a definition's JSON names itself a transfer protocol.
pub const TRANSFER_KEY: &str = "transfer";

/// The most layouts, and the most channels, one protocol has.
pub const MAX_CHANNELS: usize = 8;

/// The most values one protocol names.
pub const MAX_NAMED: usize = 32;

/// The result that takes a transfer.
pub const ACCEPTED: &str = "accepted";

/// The result that asks to be asked again.
pub const BUSY: &str = "busy";

/// What a message of a transfer is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Class {
    /// The sender asks a receiver to take a transfer.
    Offer,
    /// The receiver's word on an offer.
    Answer,
    /// One piece of the message.
    Piece,
    /// The sender says it has sent every piece.
    End,
    /// The receiver's word on that.
    EndAnswer,
    /// Either side gives the transfer up.
    Abort,
    /// The other side's word on that.
    AbortAnswer,
}

impl Class {
    /// Every class, in the order a transfer meets them.
    pub const ALL: [Self; 7] = [
        Self::Offer,
        Self::Answer,
        Self::Piece,
        Self::End,
        Self::EndAnswer,
        Self::Abort,
        Self::AbortAnswer,
    ];

    /// What a description calls it.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Offer => "offer",
            Self::Answer => "answer",
            Self::Piece => "piece",
            Self::End => "end",
            Self::EndAnswer => "end_answer",
            Self::Abort => "abort",
            Self::AbortAnswer => "abort_answer",
        }
    }

    /// The class this one answers.
    pub const fn answers(self) -> Option<Self> {
        match self {
            Self::Answer => Some(Self::Offer),
            Self::EndAnswer => Some(Self::End),
            Self::AbortAnswer => Some(Self::Abort),
            Self::Offer | Self::Piece | Self::End | Self::Abort => None,
        }
    }

    /// Whether a message of the class may play `role`.
    const fn plays(self, role: Role) -> bool {
        match role {
            Role::Id | Role::Sender | Role::Receiver => true,
            Role::Target | Role::Total => matches!(self, Self::Offer | Self::Piece),
            Role::PieceBytes | Role::LeaseMs => matches!(self, Self::Offer | Self::Answer),
            Role::Result => matches!(self, Self::Answer | Self::EndAnswer | Self::AbortAnswer),
            Role::Room | Role::RetryMs => matches!(self, Self::Answer),
            Role::Moved => !matches!(self, Self::Offer | Self::Answer | Self::Piece),
            Role::Initiator | Role::Reason => matches!(self, Self::Abort | Self::AbortAnswer),
            Role::Index | Role::Offset | Role::Last | Role::ChunkBytes => {
                matches!(self, Self::Piece)
            }
        }
    }
}

/// What a number of a message means.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Role {
    /// Which transfer the message is of.
    Id,
    /// Who sends the transfer's message.
    Sender,
    /// Who receives it.
    Receiver,
    /// Which message it is, by the number a table of keys knows it by.
    Target,
    /// How many bytes it has.
    Total,
    /// How many bytes a piece should have.
    PieceBytes,
    /// How long the transfer may be silent, in milliseconds.
    LeaseMs,
    /// What the receiver says of it.
    Result,
    /// How many bytes the receiver has room for.
    Room,
    /// When to ask a busy receiver again, in milliseconds.
    RetryMs,
    /// How many bytes were moved.
    Moved,
    /// Which side gave the transfer up.
    Initiator,
    /// Why.
    Reason,
    /// Which piece this is, counted from 0.
    Index,
    /// Where the piece starts in the message, in bytes.
    Offset,
    /// Whether it is the last piece: any value but 0.
    Last,
    /// How many bytes of the message follow the header.
    ChunkBytes,
}

impl Role {
    /// Every role.
    pub const ALL: [Self; 17] = [
        Self::Id,
        Self::Sender,
        Self::Receiver,
        Self::Target,
        Self::Total,
        Self::PieceBytes,
        Self::LeaseMs,
        Self::Result,
        Self::Room,
        Self::RetryMs,
        Self::Moved,
        Self::Initiator,
        Self::Reason,
        Self::Index,
        Self::Offset,
        Self::Last,
        Self::ChunkBytes,
    ];

    /// What a description calls it.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Id => "id",
            Self::Sender => "sender",
            Self::Receiver => "receiver",
            Self::Target => "target",
            Self::Total => "total",
            Self::PieceBytes => "piece_bytes",
            Self::LeaseMs => "lease_ms",
            Self::Result => "result",
            Self::Room => "room",
            Self::RetryMs => "retry_ms",
            Self::Moved => "moved",
            Self::Initiator => "initiator",
            Self::Reason => "reason",
            Self::Index => "index",
            Self::Offset => "offset",
            Self::Last => "last",
            Self::ChunkBytes => "chunk_bytes",
        }
    }
}

/// Whom the messages of a channel are sent to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum To {
    /// Whoever subscribes to the channel's key.
    Key,
    /// The one node a message is for, over the link that reaches it.
    Node,
}

/// How many bytes every piece but a transfer's last has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PieceSize {
    /// As many as its first piece.
    First,
    /// This many.
    Bytes(u64),
}

/// One class of a channel's messages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassRow {
    class: Class,
    when: Vec<(Cell, u64)>,
    roles: [Option<Cell>; Role::ALL.len()],
}

impl ClassRow {
    /// What a message of the row is.
    #[inline]
    pub fn class(&self) -> Class {
        self.class
    }

    /// The values that make a message one of the row.
    #[inline]
    pub fn when(&self) -> &[(Cell, u64)] {
        &self.when
    }

    /// Where the number that plays `role` stands.
    #[inline]
    pub fn cell(&self, role: Role) -> Option<Cell> {
        self.roles[role as usize]
    }

    /// Whether no message is of both rows: they hold one cell to two values.
    fn excludes(&self, other: &Self) -> bool {
        self.when
            .iter()
            .any(|(cell, value)| other.when.iter().any(|(c, v)| c == cell && v != value))
    }
}

/// One key a transfer uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Channel {
    name: String,
    layout: usize,
    to: To,
    classes: Vec<ClassRow>,
}

impl Channel {
    /// What it is called.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Whom its messages are sent to.
    pub fn to(&self) -> To {
        self.to
    }

    /// The classes of message it carries.
    #[inline]
    pub fn classes(&self) -> &[ClassRow] {
        &self.classes
    }
}

/// The run of an id's bits that counts from one transfer to the next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IdCount {
    /// The lowest bit.
    pub lsb: u8,
    /// How many bits.
    pub width: u8,
}

/// The values of a role, by name.
pub type Named = Vec<(String, u64)>;

/// A validated transfer protocol.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferProtocol {
    name: String,
    layouts: Vec<(String, MessageLayout)>,
    channels: Vec<Channel>,
    piece_size: Option<PieceSize>,
    strict: bool,
    id_count: Option<IdCount>,
    results: Named,
    reasons: Named,
    target_keys: Option<String>,
    total_max: u64,
}

impl TransferProtocol {
    /// Whether `text` is a transfer protocol rather than another kind of definition: a JSON object
    /// with a [`TRANSFER_KEY`] member. Text that is not a JSON object answers `false`.
    pub fn is_transfer_protocol(text: &str) -> bool {
        matches!(
            read_json(text),
            Ok(Json5Value::Object(entries)) if entries.iter().any(|(k, _)| k == TRANSFER_KEY)
        )
    }

    /// Read and validate a transfer protocol from JSON text.
    pub fn parse(text: &str) -> Result<Self, DocError> {
        Self::from_tree(&read_json(text)?)
    }

    /// [`Self::parse`] of a document already read.
    pub fn from_tree(root: &Json5Value) -> Result<Self, DocError> {
        let doc = Pointer::text("");
        let entries = doc.object(root)?;
        doc.check_keys(entries, &["name", TRANSFER_KEY])?;
        let name = read_name(&doc.key("name"), doc.required(entries, "name")?)?;

        let path = Pointer::text("/transfer");
        let body = path.object(doc.required(entries, TRANSFER_KEY)?)?;
        path.check_keys(
            body,
            &[
                "layouts",
                "channels",
                "pieces",
                "id",
                "results",
                "reasons",
                "target",
                "total_max",
            ],
        )?;
        let layouts = read_layouts(path.required(body, "layouts")?, &path.key("layouts"))?;
        let channels = read_channels(
            path.required(body, "channels")?,
            &path.key("channels"),
            &layouts,
        )?;
        let rows = Rows(&channels);
        rows.check(&path)?;
        let (piece_size, strict) = read_pieces(body, &path, &rows)?;
        let id_count = read_id(body, &path, &rows)?;
        let results = read_named(body, "results", &path)?;
        if rows.row(Class::Answer).is_some() && value_called(&results, ACCEPTED).is_none() {
            return Err(path.refuse(
                "an offer is answered, so `results` names the value of `accepted`, the answer \
                 that takes it",
            ));
        }
        let reasons = read_named(body, "reasons", &path)?;
        let target_keys = read_target(body, &path, &rows)?;
        let max_at = path.key("total_max");
        let total_max = max_at.read_uint(path.required(body, "total_max")?)?;
        if total_max == 0 || total_max > MAX_TOTAL_BYTES {
            return Err(max_at.refuse(sentence![
                "`total_max` is 1 to ",
                MAX_TOTAL_BYTES,
                " bytes, this one is ",
                total_max
            ]));
        }
        Ok(Self {
            name,
            layouts,
            channels,
            piece_size,
            strict,
            id_count,
            results,
            reasons,
            target_keys,
            total_max,
        })
    }

    /// The protocol's name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The keys a transfer uses.
    #[inline]
    pub fn channels(&self) -> &[Channel] {
        &self.channels
    }

    /// Where the channel called `name` stands in [`Self::channels`].
    pub fn channel(&self, name: &str) -> Option<usize> {
        self.channels.iter().position(|c| c.name == name)
    }

    /// The layout of `channel`'s messages, one of this protocol's.
    #[inline]
    pub fn layout(&self, channel: &Channel) -> &MessageLayout {
        &self.layouts[channel.layout].1
    }

    /// The channel that carries the messages of `class`, and their row there.
    pub fn class(&self, class: Class) -> Option<(&Channel, &ClassRow)> {
        Rows(&self.channels).row(class)
    }

    /// How many bytes every piece but the last has, when a piece says its index; `None` when it
    /// says its offset.
    #[inline]
    pub fn piece_size(&self) -> Option<PieceSize> {
        self.piece_size
    }

    /// Whether a piece out of its turn ends its transfer.
    #[inline]
    pub fn is_strict(&self) -> bool {
        self.strict
    }

    /// The bits of an id that count; `None` when no message states one.
    pub fn id_count(&self) -> Option<IdCount> {
        self.id_count
    }

    /// The results by name.
    pub fn results(&self) -> &[(String, u64)] {
        &self.results
    }

    /// The reasons of an abort by name.
    pub fn reasons(&self) -> &[(String, u64)] {
        &self.reasons
    }

    /// The table of keys a target's number is read by.
    pub fn target_keys(&self) -> Option<&str> {
        self.target_keys.as_deref()
    }

    /// The largest message this protocol moves.
    #[inline]
    pub fn total_max(&self) -> u64 {
        self.total_max
    }
}

/// The value called `name`.
pub fn value_called(named: &[(String, u64)], name: &str) -> Option<u64> {
    named.iter().find(|(n, _)| n == name).map(|(_, v)| *v)
}

/// What `value` is called.
pub fn name_of(named: &[(String, u64)], value: u64) -> Option<&str> {
    named
        .iter()
        .find(|(_, v)| *v == value)
        .map(|(n, _)| n.as_str())
}

/// The rows of every channel.
struct Rows<'c>(&'c [Channel]);

impl<'c> Rows<'c> {
    fn all(&self) -> impl Iterator<Item = (&'c Channel, &'c ClassRow)> + use<'c> {
        self.0
            .iter()
            .flat_map(|channel| channel.classes.iter().map(move |row| (channel, row)))
    }

    fn row(&self, class: Class) -> Option<(&'c Channel, &'c ClassRow)> {
        self.all().find(|(_, row)| row.class == class)
    }

    fn states(&self, role: Role) -> bool {
        self.all().any(|(_, row)| row.cell(role).is_some())
    }

    /// The rules that look at more than one class.
    fn check(&self, path: &Pointer<'_>) -> Result<(), DocError> {
        let at = path.key("channels");
        let Some((_, piece)) = self.row(Class::Piece) else {
            return Err(at.refuse("no channel carries a `piece`: there is nothing to join"));
        };
        for (_, row) in self.all() {
            let class = row.class;
            if class
                .answers()
                .is_some_and(|asked| self.row(asked).is_none())
            {
                return Err(at.refuse(sentence![
                    "`",
                    class.word(),
                    "` answers a message no channel carries"
                ]));
            }
            if self.states(Role::Id) && row.cell(Role::Id).is_none() {
                return Err(at.refuse(sentence![
                    "`",
                    class.word(),
                    "` has no `id`, and another class has: nothing would say which transfer \
                     it is of"
                ]));
            }
            if class == Class::Answer && row.cell(Role::Result).is_none() {
                return Err(at.refuse("`answer` has no `result`: it would say nothing"));
            }
        }
        if piece.cell(Role::Index).is_some() == piece.cell(Role::Offset).is_some() {
            return Err(at.refuse(
                "`piece` states either its `index` or its `offset`: that is what places it",
            ));
        }
        if !self.states(Role::Total) && piece.cell(Role::Last).is_none() {
            return Err(at.refuse(
                "no message states the `total` and no `piece` the `last`: nothing would say \
                 when the message is whole",
            ));
        }
        Ok(())
    }
}

fn read_layouts(
    value: &Json5Value,
    path: &Pointer<'_>,
) -> Result<Vec<(String, MessageLayout)>, DocError> {
    let mut layouts = Vec::new();
    for (key, layout) in named_members(value, path, MAX_CHANNELS, "layouts")? {
        let here = path.key(key);
        let name = read_key(key, &here)?;
        layouts.push((name, MessageLayout::read(layout, &here)?));
    }
    Ok(layouts)
}

/// The members of an object whose keys are the description's own names: 1 to `most` of them.
fn named_members<'v>(
    value: &'v Json5Value,
    path: &Pointer<'_>,
    most: usize,
    what: &str,
) -> Result<&'v Entries, DocError> {
    let entries = path.object(value)?;
    path.check_distinct(entries)?;
    if entries.is_empty() || entries.len() > most {
        return Err(path.refuse(sentence![
            "a transfer protocol has 1 to ",
            most,
            " ",
            what,
            ", this one has ",
            entries.len()
        ]));
    }
    Ok(entries)
}

/// A member's key as a name of the description's own.
fn read_key(key: &str, path: &Pointer<'_>) -> Result<String, DocError> {
    read_name(path, &Json5Value::String(String::from(key)))
}

fn read_channels(
    value: &Json5Value,
    path: &Pointer<'_>,
    layouts: &[(String, MessageLayout)],
) -> Result<Vec<Channel>, DocError> {
    let mut channels: Vec<Channel> = Vec::new();
    for (key, channel) in named_members(value, path, MAX_CHANNELS, "channels")? {
        let here = path.key(key);
        let name = read_key(key, &here)?;
        let entries = here.object(channel)?;
        here.check_keys(entries, &["layout", "to", "classes"])?;
        let layout_at = here.key("layout");
        let wanted = layout_at.read_string(here.required(entries, "layout")?)?;
        let Some(layout) = layouts.iter().position(|(n, _)| n == wanted) else {
            return Err(layout_at.refuse(sentence!["no layout is called `", wanted, "`"]));
        };
        let to = read_to(entries, &here)?;
        let classes_at = here.key("classes");
        let mut classes: Vec<ClassRow> = Vec::new();
        let written = here.required(entries, "classes")?;
        for (word, class) in named_members(written, &classes_at, Class::ALL.len(), "classes")? {
            let class_at = classes_at.key(word);
            let row = read_class(word, class, &class_at, &layouts[layout].1)?;
            if Rows(&channels).row(row.class).is_some() {
                return Err(class_at.refuse("another channel carries this class"));
            }
            if let Some(other) = classes.iter().find(|other| !row.excludes(other)) {
                return Err(class_at.refuse(sentence![
                    "a message could be this and a `",
                    other.class.word(),
                    "`: the two `when`s hold no field to two values"
                ]));
            }
            classes.push(row);
        }
        channels.push(Channel {
            name,
            layout,
            to,
            classes,
        });
    }
    Ok(channels)
}

fn read_to(entries: &Entries, here: &Pointer<'_>) -> Result<To, DocError> {
    let Some(value) = optional(entries, "to") else {
        return Ok(To::Key);
    };
    let at = here.key("to");
    match at.read_string(value)? {
        "key" => Ok(To::Key),
        "node" => Ok(To::Node),
        other => Err(at.refuse(sentence![
            "`",
            other,
            "` is not whom a channel's messages go to: write \"key\" or \"node\""
        ])),
    }
}

fn read_class(
    word: &str,
    value: &Json5Value,
    path: &Pointer<'_>,
    layout: &MessageLayout,
) -> Result<ClassRow, DocError> {
    let Some(class) = Class::ALL.into_iter().find(|c| c.word() == word) else {
        return Err(path.refuse(sentence!["`", word, "` is not a class of message"]));
    };
    if class == Class::Piece && !layout.has_body() {
        return Err(path.refuse("a piece's chunk follows a header: its layout is a `record`"));
    }
    let entries = path.object(value)?;
    path.check_keys(entries, &["when", "roles"])?;
    let mut taken: Vec<Cell> = Vec::new();
    let mut when = Vec::new();
    if let Some(value) = optional(entries, "when") {
        let at = path.key("when");
        let held = at.object(value)?;
        at.check_distinct(held)?;
        for (field, wanted) in held {
            let here = at.key(field);
            let cell = claim(layout, field, &mut taken, &here)?;
            let wanted = here.read_uint(wanted)?;
            if wanted > cell.max_value() {
                return Err(here.refuse(sentence![
                    "`",
                    field,
                    "` holds at most ",
                    cell.max_value(),
                    ", never ",
                    wanted
                ]));
            }
            when.push((cell, wanted));
        }
    }
    let mut roles = [None; Role::ALL.len()];
    if let Some(value) = optional(entries, "roles") {
        let at = path.key("roles");
        let given = at.object(value)?;
        at.check_distinct(given)?;
        for (word, field) in given {
            let here = at.key(word);
            let Some(role) = Role::ALL.into_iter().find(|r| r.word() == word) else {
                return Err(here.refuse(sentence!["`", word, "` is not a role"]));
            };
            if !class.plays(role) {
                return Err(here.refuse(sentence![
                    "a message of class `",
                    class.word(),
                    "` has no `",
                    word,
                    "`"
                ]));
            }
            let field = here.read_string(field)?;
            roles[role as usize] = Some(claim(layout, field, &mut taken, &here)?);
        }
    }
    Ok(ClassRow { class, when, roles })
}

/// The cell `field` names, for the one use at `path`: not of a field that holds a fixed value, and
/// sharing no bit with a cell the class already uses.
fn claim(
    layout: &MessageLayout,
    field: &str,
    taken: &mut Vec<Cell>,
    path: &Pointer<'_>,
) -> Result<Cell, DocError> {
    let Some(cell) = layout.cell(field) else {
        return Err(path.refuse(sentence!["no field is called `", field, "`"]));
    };
    if layout.is_fixed(cell) {
        return Err(path.refuse(sentence![
            "the field `",
            field,
            "` holds a fixed value (`equals`): it says nothing of a message"
        ]));
    }
    if taken.iter().any(|other| other.overlaps(cell)) {
        return Err(path.refuse(sentence![
            "the field `",
            field,
            "` is already in use in this class: a field has one use"
        ]));
    }
    taken.push(cell);
    Ok(cell)
}

fn read_pieces(
    body: &Entries,
    path: &Pointer<'_>,
    rows: &Rows<'_>,
) -> Result<(Option<PieceSize>, bool), DocError> {
    let at = path.key("pieces");
    let entries = match optional(body, "pieces") {
        Some(value) => at.object(value)?,
        None => &[],
    };
    at.check_keys(entries, &["size", "order"])?;
    let size_at = at.key("size");
    let indexed = rows
        .row(Class::Piece)
        .is_some_and(|(_, row)| row.cell(Role::Index).is_some());
    let size = match (indexed, optional(entries, "size")) {
        (false, None) => None,
        (false, Some(_)) => {
            return Err(size_at.refuse(
                "`size` scales the `index` of a piece, and this protocol's say their `offset`",
            ))
        }
        (true, None) => {
            return Err(path.refuse(
                "a piece that says its `index` needs `pieces.size`, the bytes of the pieces \
                 before it",
            ))
        }
        (true, Some(Json5Value::String(word))) if word == "first" => Some(PieceSize::First),
        (true, Some(value)) => {
            let bytes = size_at.read_uint(value)?;
            if bytes == 0 || bytes > MAX_TOTAL_BYTES {
                return Err(size_at.refuse(sentence![
                    "`size` is \"first\" or 1 to ",
                    MAX_TOTAL_BYTES,
                    " bytes, this one is ",
                    bytes
                ]));
            }
            Some(PieceSize::Bytes(bytes))
        }
    };
    let order_at = at.key("order");
    let strict = match optional(entries, "order") {
        None => false,
        Some(value) => match order_at.read_string(value)? {
            "any" => false,
            "strict" => true,
            other => {
                return Err(order_at.refuse(sentence![
                    "`",
                    other,
                    "` is not an order of pieces: write \"any\" or \"strict\""
                ]))
            }
        },
    };
    Ok((size, strict))
}

/// The counting bits of an id: the ones stated, which every id holds, or all the narrowest has.
fn read_id(
    body: &Entries,
    path: &Pointer<'_>,
    rows: &Rows<'_>,
) -> Result<Option<IdCount>, DocError> {
    let at = path.key("id");
    let narrowest = rows
        .all()
        .filter_map(|(_, row)| row.cell(Role::Id))
        .map(|cell| cell.width)
        .min();
    match (narrowest, optional(body, "id")) {
        (None, None) => Ok(None),
        (None, Some(_)) => Err(at.refuse("no message of this protocol states an `id`")),
        (Some(width), None) => Ok(Some(IdCount { lsb: 0, width })),
        (Some(bits), Some(value)) => {
            let entries = at.object(value)?;
            at.check_keys(entries, &["lsb", "width"])?;
            let lsb = at.key("lsb").read_uint(at.required(entries, "lsb")?)?;
            let width = at.key("width").read_uint(at.required(entries, "width")?)?;
            if width == 0 || lsb >= u64::from(bits) || width > u64::from(bits) - lsb {
                return Err(at.refuse(sentence![
                    "bits ",
                    lsb,
                    " to ",
                    lsb.saturating_add(width),
                    " are not a run of an id's ",
                    bits,
                    " bits"
                ]));
            }
            Ok(Some(IdCount {
                lsb: lsb as u8,
                width: width as u8,
            }))
        }
    }
}

fn read_named(body: &Entries, key: &str, path: &Pointer<'_>) -> Result<Named, DocError> {
    let Some(value) = optional(body, key) else {
        return Ok(Vec::new());
    };
    let at = path.key(key);
    let mut named: Named = Vec::new();
    for (name, value) in named_members(value, &at, MAX_NAMED, key)? {
        let here = at.key(name);
        let word = read_key(name, &here)?;
        let value = here.read_uint(value)?;
        if let Some(other) = name_of(&named, value) {
            return Err(here.refuse(sentence!["the value ", value, " is already `", other, "`"]));
        }
        named.push((word, value));
    }
    Ok(named)
}

fn read_target(
    body: &Entries,
    path: &Pointer<'_>,
    rows: &Rows<'_>,
) -> Result<Option<String>, DocError> {
    let at = path.key("target");
    match (rows.states(Role::Target), optional(body, "target")) {
        (false, None) => Ok(None),
        (false, Some(_)) => Err(at.refuse("no message of this protocol states a `target`")),
        (true, None) => Err(path.refuse(
            "a message states a `target`, so `target` names the table of keys it is read by",
        )),
        (true, Some(value)) => {
            let entries = at.object(value)?;
            at.check_keys(entries, &["keys"])?;
            read_name(&at.key("keys"), at.required(entries, "keys")?).map(Some)
        }
    }
}
