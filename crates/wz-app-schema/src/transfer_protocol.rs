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
//!   protocol whose messages state no `id` moves one transfer at a time of each message its
//!   messages tell apart (`target` below).
//! * `pieces.size` is needed when a piece says its `index` and not its `offset`: the bytes of every
//!   piece but the last, a number, or `"first"`, as many as the transfer's first piece has.
//!   `pieces.order` is `"any"`, the default, `"strict"`: a piece out of its turn ends the transfer,
//!   or `"arrival"`: each piece stands right after the bytes that arrived before it, so a piece
//!   says neither its `index` nor its `offset`, for a link that keeps the order of its samples.
//! * `id` is the run of the id's bits that counts from one transfer of a sender to its next; the
//!   others are the sender's own. The whole id by default.
//! * `results` and `reasons` call the values of those roles by name. A result is one of the
//!   words of [`OfferResult`]: `accepted` takes the transfer, and is required with an answer;
//!   `busy` asks to be asked again; `not_held` answers the end of a transfer whose message the
//!   receiver does not hold whole; the others refuse it, each for its own cause, and a receiver
//!   says none the protocol does not name. Of the `reasons`, the words of [`AbortReason`] are
//!   those an endpoint gives a transfer up for: `broken` a message that cannot become whole, or
//!   that the program will not take, and `lease` one that was silent, or that the program said
//!   nothing of, for longer than it may.
//! * `target` says whose name the `target` role's number is: the table of keys called `keys`, which
//!   the whole message is read under once it is joined. The `key` role says which instance of that
//!   message a transfer moves: transfers of one target under two keys are two transfers, and a
//!   protocol whose messages state no `id` tells them apart by these two where every message
//!   states them.
//! * `version` is the number the `version` role holds in every message this protocol writes, and
//!   required where a message states one. A message of another version is no message of this
//!   one's: a piece gives its transfer up (the reason `broken`), and any other, an offer too, is
//!   passed over. `gone` is the reason a transfer is given up for when
//!   no link reaches its other side any more.
//! * `total_max` is the largest message moved: [`MAX_TOTAL_BYTES`] (64 MiB) where it is
//!   left out.

use alloc::string::String;
use alloc::vec::Vec;
use core::num::NonZeroU64;

use wz_session_core::json5::Json5Value;

use crate::e2e_profile::read_name;
use crate::json_doc::{optional, read_json, DocError, Entries, Pointer, Refused};
use crate::layout_table::Cell;
use crate::message_layout::MessageLayout;
use crate::refusal;
use crate::segment_profile::MAX_TOTAL_BYTES;

pub use crate::transfer_plan::*;

/// The key under which a definition's JSON names itself a transfer protocol.
pub const TRANSFER_KEY: &str = "transfer";

/// The most layouts, and the most channels, one protocol has.
pub const MAX_CHANNELS: usize = 8;

/// The most values one protocol names.
pub const MAX_NAMED: usize = 32;

/// One class of a channel's messages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassRow {
    class: Class,
    when: Vec<(Cell, u64)>,
    roles: Roles,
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
        role_cell(&self.roles, role)
    }

    /// Where its numbers stand.
    #[inline]
    pub fn roles(&self) -> &Roles {
        &self.roles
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

/// The values of a role, by name.
pub type Named = Vec<(String, u64)>;

/// A validated transfer protocol.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferProtocol {
    name: String,
    layouts: Vec<(String, MessageLayout)>,
    channels: Vec<Channel>,
    piece_size: Option<PieceSize>,
    order: PieceOrder,
    id_count: Option<IdCount>,
    results: Named,
    reasons: Named,
    target_keys: Option<String>,
    version: Option<u64>,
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
        Self::read(root).map_err(DocError::from)
    }

    // Out of line, so the reader stays one body of this crate, which runs once and is built for
    // size, and is not made again inside a door that is built for speed.
    #[inline(never)]
    fn read(root: &Json5Value) -> Result<Self, Refused> {
        let doc = Pointer::text("");
        let entries = doc.object(root)?;
        doc.check_keys(entries, "name, transfer")?;
        let name = read_name(&doc.key("name"), doc.required(entries, "name")?)?;

        let path = Pointer::text("/transfer");
        let body = path.object(doc.required(entries, TRANSFER_KEY)?)?;
        path.check_keys(
            body,
            "layouts, channels, pieces, id, results, reasons, target, version, total_max",
        )?;
        let layouts = read_layouts(path.required(body, "layouts")?, &path.key("layouts"))?;
        let channels = read_channels(
            path.required(body, "channels")?,
            &path.key("channels"),
            &layouts,
        )?;
        let rows = Rows(&channels);
        rows.check(&path)?;
        let (piece_size, order) = read_pieces(body, &path, &rows)?;
        let id_count = read_id(body, &path, &rows)?;
        let results = read_named(body, "results", &path)?;
        read_results(&results, &path.key("results"))?;
        let accepted = OfferResult::Accepted.word();
        if rows.row(Class::Answer).is_some() && value_called(&results, accepted).is_none() {
            return Err(path.refuse(
                "an offer is answered, so `results` names the value of `accepted`, the answer \
                 that takes it",
            ));
        }
        let reasons = read_named(body, "reasons", &path)?;
        let target_keys = read_target(body, &path, &rows)?;
        let version = read_version(body, &path, &rows)?;
        let max_at = path.key("total_max");
        let total_max = match optional(body, "total_max") {
            Some(value) => max_at.read_uint(value)?,
            None => MAX_TOTAL_BYTES,
        };
        if total_max == 0 || total_max > MAX_TOTAL_BYTES {
            return Err(refusal![
                max_at,
                "`total_max` is 1 to ",
                MAX_TOTAL_BYTES,
                " bytes, this one is ",
                total_max
            ]);
        }
        Ok(Self {
            name,
            layouts,
            channels,
            piece_size,
            order,
            id_count,
            results,
            reasons,
            target_keys,
            version,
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

    /// The protocol as a node runs it.
    pub fn plan(&self) -> TransferPlan<'_> {
        let mut classes = [None; Class::ALL.len()];
        for (channel, at) in self.channels.iter().zip(0..) {
            for row in &channel.classes {
                classes[row.class as usize] = Some(ClassPlan {
                    channel: at,
                    to: channel.to,
                    layout: self.layout(channel).table(),
                    when: &row.when,
                    roles: &row.roles,
                });
            }
        }
        let results = OfferResult::ALL.map(|result| value_called(&self.results, result.word()));
        TransferPlan {
            classes,
            piece_size: self.piece_size,
            order: self.order,
            id_count: self.id_count,
            results,
            reasons: AbortReason::ALL.map(|reason| value_called(&self.reasons, reason.word())),
            version: self.version,
            total_max: self.total_max,
        }
    }

    /// How many bytes every piece but the last has, when a piece says its index; `None` when it
    /// says its offset.
    #[inline]
    pub fn piece_size(&self) -> Option<PieceSize> {
        self.piece_size
    }

    /// Where each piece stands, and what a piece out of its turn does.
    #[inline]
    pub fn order(&self) -> PieceOrder {
        self.order
    }

    /// The bits of an id that count; `None` when no message states one.
    pub fn id_count(&self) -> Option<IdCount> {
        self.id_count
    }

    /// The two halves of `id`: the number its counting bits hold, and the one the sender's own
    /// hold, `None` where the count takes every bit an id of this protocol has. `None` when no
    /// message states an id.
    pub fn id_halves(&self, id: u64) -> Option<(u64, Option<u64>)> {
        let counted = self.id_count?;
        let cells = Rows(&self.channels)
            .all()
            .filter_map(|(_, row)| row.cell(Role::Id));
        let whole = cells.map(|cell| cell.width).min() == Some(counted.width);
        Some((counted.count(id), (!whole).then(|| counted.own(id))))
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

    /// The version of the protocol its messages are written in; `None` when none states one.
    #[inline]
    pub fn version(&self) -> Option<u64> {
        self.version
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
    fn check(&self, path: &Pointer<'_>) -> Result<(), Refused> {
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
                return Err(refusal![
                    at,
                    "`",
                    class.word(),
                    "` answers a message no channel carries"
                ]);
            }
            if self.states(Role::Id) && row.cell(Role::Id).is_none() {
                return Err(refusal![
                    at,
                    "`",
                    class.word(),
                    "` has no `id`, and another class has: nothing would say which transfer \
                     it is of"
                ]);
            }
            if class == Class::Answer && row.cell(Role::Result).is_none() {
                return Err(at.refuse("`answer` has no `result`: it would say nothing"));
            }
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
) -> Result<Vec<(String, MessageLayout)>, Refused> {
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
) -> Result<&'v Entries, Refused> {
    let entries = path.object(value)?;
    path.check_distinct(entries)?;
    if entries.is_empty() || entries.len() > most {
        return Err(refusal![
            path,
            "a transfer protocol has 1 to ",
            most,
            " ",
            what,
            ", this one has ",
            entries.len()
        ]);
    }
    Ok(entries)
}

/// A member's key as a name of the description's own.
fn read_key(key: &str, path: &Pointer<'_>) -> Result<String, Refused> {
    read_name(path, &Json5Value::String(String::from(key)))
}

fn read_channels(
    value: &Json5Value,
    path: &Pointer<'_>,
    layouts: &[(String, MessageLayout)],
) -> Result<Vec<Channel>, Refused> {
    let mut channels: Vec<Channel> = Vec::new();
    for (key, channel) in named_members(value, path, MAX_CHANNELS, "channels")? {
        let here = path.key(key);
        let name = read_key(key, &here)?;
        let entries = here.object(channel)?;
        here.check_keys(entries, "layout, to, classes")?;
        let layout_at = here.key("layout");
        let wanted = layout_at.read_string(here.required(entries, "layout")?)?;
        let Some(layout) = layouts.iter().position(|(n, _)| n == wanted) else {
            return Err(refusal![layout_at, "no layout is called `", wanted, "`"]);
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
                return Err(refusal![
                    class_at,
                    "a message could be this and a `",
                    other.class.word(),
                    "`: the two `when`s hold no field to two values"
                ]);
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

fn read_to(entries: &Entries, here: &Pointer<'_>) -> Result<To, Refused> {
    let Some(value) = optional(entries, "to") else {
        return Ok(To::Key);
    };
    let at = here.key("to");
    let not = "whom a channel's messages go to: write \"key\" or \"node\"";
    Ok(match at.choose(value, "key, node", not)? {
        0 => To::Key,
        _ => To::Node,
    })
}

fn read_class(
    word: &str,
    value: &Json5Value,
    path: &Pointer<'_>,
    layout: &MessageLayout,
) -> Result<ClassRow, Refused> {
    let Some(class) = Class::ALL.into_iter().find(|c| c.word() == word) else {
        return Err(refusal![path, "`", word, "` is not a class of message"]);
    };
    if class == Class::Piece && !layout.has_body() {
        return Err(path.refuse("a piece's chunk follows a header: its layout is a `record`"));
    }
    let entries = path.object(value)?;
    path.check_keys(entries, "when, roles")?;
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
                return Err(refusal![
                    here,
                    "`",
                    field,
                    "` holds at most ",
                    cell.max_value(),
                    ", never ",
                    wanted
                ]);
            }
            when.push((cell, wanted));
        }
    }
    let mut roles: Roles = [None; Role::ALL.len()];
    if let Some(value) = optional(entries, "roles") {
        let at = path.key("roles");
        let given = at.object(value)?;
        at.check_distinct(given)?;
        for (word, field) in given {
            let here = at.key(word);
            let Some(role) = Role::ALL.into_iter().find(|r| r.word() == word) else {
                return Err(refusal![here, "`", word, "` is not a role"]);
            };
            if !class.plays(role) {
                return Err(refusal![
                    here,
                    "a message of class `",
                    class.word(),
                    "` has no `",
                    word,
                    "`"
                ]);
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
) -> Result<Cell, Refused> {
    let Some(cell) = layout.cell(field) else {
        return Err(refusal![path, "no field is called `", field, "`"]);
    };
    if layout.is_fixed(cell) {
        return Err(refusal![
            path,
            "the field `",
            field,
            "` holds a fixed value (`equals`): it says nothing of a message"
        ]);
    }
    if taken.iter().any(|other| other.overlaps(cell)) {
        return Err(refusal![
            path,
            "the field `",
            field,
            "` is already in use in this class: a field has one use"
        ]);
    }
    taken.push(cell);
    Ok(cell)
}

fn read_pieces(
    body: &Entries,
    path: &Pointer<'_>,
    rows: &Rows<'_>,
) -> Result<(Option<PieceSize>, PieceOrder), Refused> {
    let at = path.key("pieces");
    let entries = match optional(body, "pieces") {
        Some(value) => at.object(value)?,
        None => &[],
    };
    at.check_keys(entries, "size, order")?;
    let order_at = at.key("order");
    let order = match optional(entries, "order") {
        None => PieceOrder::Any,
        Some(value) => {
            let not = "an order of pieces: write \"any\", \"strict\" or \"arrival\"";
            match order_at.choose(value, "any, strict, arrival", not)? {
                0 => PieceOrder::Any,
                1 => PieceOrder::Strict,
                _ => PieceOrder::Arrival,
            }
        }
    };
    let piece = rows.row(Class::Piece).map(|(_, row)| row);
    let indexed = piece.is_some_and(|row| row.cell(Role::Index).is_some());
    let placed = indexed || piece.is_some_and(|row| row.cell(Role::Offset).is_some());
    match order {
        PieceOrder::Arrival if placed => {
            return Err(order_at.refuse(
                "a piece in `arrival` order stands after the ones before it: its `piece` \
                 states no `index` and no `offset`",
            ))
        }
        PieceOrder::Any | PieceOrder::Strict
            if indexed == piece.is_some_and(|row| row.cell(Role::Offset).is_some()) =>
        {
            return Err(path.key("channels").refuse(
                "`piece` states either its `index` or its `offset`: that is what places it",
            ))
        }
        _ => {}
    }
    let size_at = at.key("size");
    let size = match (indexed, optional(entries, "size")) {
        (false, None) => None,
        (false, Some(_)) => {
            return Err(size_at.refuse(match order {
                PieceOrder::Arrival => {
                    "`size` scales the `index` of a piece, and this protocol's stand in the \
                     order they arrive"
                }
                PieceOrder::Any | PieceOrder::Strict => {
                    "`size` scales the `index` of a piece, and this protocol's say their `offset`"
                }
            }))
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
            let Some(size) = NonZeroU64::new(bytes).filter(|size| size.get() <= MAX_TOTAL_BYTES)
            else {
                return Err(refusal![
                    size_at,
                    "`size` is \"first\" or 1 to ",
                    MAX_TOTAL_BYTES,
                    " bytes, this one is ",
                    bytes
                ]);
            };
            Some(PieceSize::Bytes(size))
        }
    };
    Ok((size, order))
}

/// The counting bits of an id: the ones stated, which every id holds, or all the narrowest has.
fn read_id(
    body: &Entries,
    path: &Pointer<'_>,
    rows: &Rows<'_>,
) -> Result<Option<IdCount>, Refused> {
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
            at.check_keys(entries, "lsb, width")?;
            let lsb = at.key("lsb").read_uint(at.required(entries, "lsb")?)?;
            let width = at.key("width").read_uint(at.required(entries, "width")?)?;
            if width == 0 || lsb >= u64::from(bits) || width > u64::from(bits) - lsb {
                return Err(refusal![
                    at,
                    "bits ",
                    lsb,
                    " to ",
                    lsb.saturating_add(width),
                    " are not a run of an id's ",
                    bits,
                    " bits"
                ]);
            }
            Ok(Some(IdCount {
                lsb: lsb as u8,
                width: width as u8,
            }))
        }
    }
}

fn read_named(body: &Entries, key: &str, path: &Pointer<'_>) -> Result<Named, Refused> {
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
            return Err(refusal![
                here,
                "the value ",
                value,
                " is already `",
                other,
                "`"
            ]);
        }
        named.push((word, value));
    }
    Ok(named)
}

/// Every word of `results` is one of [`OfferResult`]'s.
fn read_results(results: &Named, at: &Pointer<'_>) -> Result<(), Refused> {
    for (word, _) in results {
        if OfferResult::of_word(word).is_none() {
            return Err(refusal![
                at.key(word),
                "`",
                word,
                "` is not a result of an answer: write \"accepted\", \"no_room\", \"busy\", \
                 \"unsupported\", \"invalid_size\", \"invalid_parameter\" or \"not_held\""
            ]);
        }
    }
    Ok(())
}

fn read_target(
    body: &Entries,
    path: &Pointer<'_>,
    rows: &Rows<'_>,
) -> Result<Option<String>, Refused> {
    let at = path.key("target");
    match (rows.states(Role::Target), optional(body, "target")) {
        (false, None) => Ok(None),
        (false, Some(_)) => Err(at.refuse("no message of this protocol states a `target`")),
        (true, None) => Err(path.refuse(
            "a message states a `target`, so `target` names the table of keys it is read by",
        )),
        (true, Some(value)) => {
            let entries = at.object(value)?;
            at.check_keys(entries, "keys")?;
            read_name(&at.key("keys"), at.required(entries, "keys")?).map(Some)
        }
    }
}

fn read_version(
    body: &Entries,
    path: &Pointer<'_>,
    rows: &Rows<'_>,
) -> Result<Option<u64>, Refused> {
    let at = path.key("version");
    match (rows.states(Role::Version), optional(body, "version")) {
        (false, None) => Ok(None),
        (false, Some(_)) => Err(at.refuse("no message of this protocol states a `version`")),
        (true, None) => Err(path.refuse(
            "a message states a `version`, so `version` is the number this protocol's messages \
             hold there",
        )),
        (true, Some(value)) => {
            let version = at.read_uint(value)?;
            let narrowest = rows.all().filter_map(|(_, row)| row.cell(Role::Version));
            match narrowest.map(|cell| cell.max_value()).min() {
                Some(most) if version > most => Err(refusal![
                    at,
                    "a message holds a `version` of at most ",
                    most,
                    ", never ",
                    version
                ]),
                _ => Ok(Some(version)),
            }
        }
    }
}
