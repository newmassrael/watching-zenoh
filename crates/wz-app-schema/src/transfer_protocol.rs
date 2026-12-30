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
//!   says none the protocol does not name. Each names a value of its own, but `not_held` may
//!   name the value of any other but `accepted`: it answers an end, which no other but
//!   `accepted` does, so the message it is in says which. Of the `reasons`, the words of [`AbortReason`] are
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

use wz_session_core::bounded::push_heap_row;
use wz_session_core::json5::Json5Value;

use crate::e2e_profile::{read_own_name, read_word};
use crate::json_doc::{kept_text, read_json, DocError, Entries, Members, Pointer, Refused};
use crate::layout_table::Cell;
use crate::message_layout::MessageLayout;
use crate::named::Named;
use crate::refusal;
use crate::segment_profile::{read_bytes, MAX_TOTAL_BYTES};

pub use crate::transfer_plan::*;

/// The key under which a definition's JSON names itself a transfer protocol.
pub const TRANSFER_KEY: &str = "transfer";

/// The most values one protocol names.
pub const MAX_NAMED: usize = 32;

/// One class of a channel's messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClassRow {
    class: Class,
    /// The channel that carries it, by its place.
    channel: usize,
    /// Where the values that make a message one of it stand in the protocol's list: from the
    /// first, and how many.
    when: (usize, usize),
    roles: Roles,
}

impl ClassRow {
    /// What a message of the row is.
    #[inline]
    pub fn class(&self) -> Class {
        self.class
    }

    /// Where the number that plays `role` stands.
    #[inline]
    pub fn cell(&self, role: Role) -> Option<Cell> {
        self.roles.cell(role)
    }

    /// Where its numbers stand.
    #[inline]
    pub fn roles(&self) -> &Roles {
        &self.roles
    }
}

/// One key a transfer uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Channel {
    layout: usize,
    to: To,
}

impl Channel {
    /// Whom its messages are sent to.
    pub fn to(&self) -> To {
        self.to
    }
}

/// The row of each class the protocol has, by [`Class`].
type Rows = [Option<ClassRow>; Class::ALL.len()];

/// A validated transfer protocol.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferProtocol {
    name: String,
    layouts: Named<MessageLayout>,
    channels: Named<Channel>,
    rows: Rows,
    /// The fields each class holds to values, one class after another.
    when: Vec<(Cell, u64)>,
    piece_size: Option<PieceSize>,
    order: PieceOrder,
    id_count: Option<IdCount>,
    results: Results,
    reasons: Named<u64>,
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
        let mut made = Self::NOTHING;
        made.read(root)?;
        Ok(made)
    }

    /// [`Self::parse`] into this protocol, which has nothing yet, where it stays.
    #[cfg(feature = "transfer-endpoint")]
    pub(crate) fn parse_in(&mut self, text: &str) -> Result<(), DocError> {
        self.read(&read_json(text)?).map_err(DocError::from)
    }

    /// A protocol nothing was read into.
    pub(crate) const NOTHING: Self = Self {
        name: String::new(),
        layouts: Named::NONE,
        channels: Named::NONE,
        rows: [None; Class::ALL.len()],
        when: Vec::new(),
        piece_size: None,
        order: PieceOrder::Any,
        id_count: None,
        results: [None; OfferResult::ALL.len()],
        reasons: Named::NONE,
        target_keys: None,
        version: None,
        total_max: MAX_TOTAL_BYTES,
    };

    /// Read `root` into this protocol, which has nothing yet.
    // Out of line, so the reader stays one body of this crate, which runs once and is built for
    // size, and is not made again inside a door that is built for speed. What is read goes where
    // it stays as it is read: a refusal then lets go of it in one place, not at every step.
    #[inline(never)]
    fn read(&mut self, root: &Json5Value) -> Result<(), Refused> {
        let doc = Pointer::text("");
        let members = doc.members(root, "name, transfer")?;
        self.name = kept_text(read_own_name(&members)?)?;

        let path = Pointer::text("/transfer");
        let body = path.members(
            members.required(TRANSFER_KEY)?,
            "layouts, channels, pieces, id, results, reasons, target, version, total_max",
        )?;
        read_layouts(&body, &mut self.layouts)?;
        self.read_channels(&body)?;
        let rows = &self.rows;
        check(rows, &path.key("channels"))?;
        (self.piece_size, self.order) = read_pieces(&body, rows)?;
        self.id_count = read_id(&body, rows)?;
        read_results(&body, &mut self.results)?;
        let accepts = self.results[OfferResult::Accepted as usize].is_some();
        if rows[Class::Answer as usize].is_some() && !accepts {
            return Err(path.refuse(
                "an offer is answered, so `results` names the value of `accepted`, the answer \
                 that takes it",
            ));
        }
        read_reasons(&body, &mut self.reasons)?;
        self.target_keys = read_target(&body, rows)?;
        self.version = read_version(&body, rows)?;
        if body.get("total_max").is_some() {
            self.total_max = read_bytes(&body, "total_max", "`total_max` is")?;
        }
        Ok(())
    }

    #[inline(never)]
    fn read_channels(&mut self, body: &Members<'_>) -> Result<(), Refused> {
        let at = body.key("channels");
        let written = body.required("channels")?;
        for (key, channel) in named_members(&at, written, MAX_CHANNELS, "channels")? {
            let here = at.key(key);
            let name = read_word(&here, key)?;
            let channel = here.members(channel, "layout, to, classes")?;
            let wanted = channel.string("layout")?;
            let Some(layout) = self.layouts.position(wanted) else {
                let at = channel.key("layout");
                return Err(at.refuse_named("no layout is called `", wanted, "`"));
            };
            let not = "whom a channel's messages go to: write \"key\" or \"node\"";
            let to = match channel.choice("to", "key, node", not)? {
                0 => To::Key,
                _ => To::Node,
            };
            let carried_by = self.channels.values().len();
            self.channels.push(&[name], Channel { layout, to })?;
            let at = channel.key("classes");
            let written = channel.required("classes")?;
            for (word, class) in named_members(&at, written, Class::ALL.len(), "classes")? {
                self.read_class(word, class, &at.key(word), (carried_by, layout))?;
            }
        }
        Ok(())
    }

    /// Read what the class `word` is, `value` at `path`, says of its messages, which the channel
    /// `of` carries in the layout beside it. No earlier channel carries one, and no message is of
    /// it and of another class of the channel.
    #[inline(never)]
    fn read_class(
        &mut self,
        word: &str,
        value: &Json5Value,
        path: &Pointer<'_>,
        of: (usize, usize),
    ) -> Result<(), Refused> {
        let Some(class) = Class::of_word(word) else {
            return Err(path.refuse_named("`", word, "` is not a class of message"));
        };
        let (channel, layout) = of;
        let layout = &self.layouts.values()[layout];
        if class == Class::Piece && !layout.has_body() {
            return Err(path.refuse("a piece's chunk follows a header: its layout is a `record`"));
        }
        let first = self.when.len();
        let mut row = ClassRow {
            class,
            channel,
            when: (first, 0),
            roles: Roles::NONE,
        };
        let stated = path.members(value, "when, roles")?;
        // `when` holds a field to a value, and `roles` gives the number a field holds a part to
        // play.
        for plays in [false, true] {
            let key = if plays { "roles" } else { "when" };
            let Some(value) = stated.get(key) else {
                continue;
            };
            let at = stated.key(key);
            for (word, value) in at.named(value)? {
                let here = at.key(word);
                let held = self.when.get(first..).unwrap_or_default();
                if plays {
                    let role = read_role(word, class, &here)?;
                    let field = here.read_string(value)?;
                    let cell = claim(layout, field, held, &row.roles, &here)?;
                    row.roles.place(role, cell);
                    continue;
                }
                let cell = claim(layout, word, held, &row.roles, &here)?;
                let wanted = here.read_uint(value)?;
                if wanted > cell.max_value() {
                    return Err(refusal![
                        here,
                        "`",
                        word,
                        "` holds at most ",
                        cell.max_value(),
                        ", never ",
                        wanted
                    ]);
                }
                push_heap_row(&mut self.when, (cell, wanted))?;
            }
        }
        row.when.1 = self.when.len() - first;
        if self.rows[class as usize].is_some() {
            return Err(path.refuse("another channel carries this class"));
        }
        let of_channel = |other: &&ClassRow| other.channel == channel;
        let mut others = self.rows.iter().flatten().filter(of_channel);
        if let Some(other) = others.find(|other| !excludes(self.when(&row), self.when(other))) {
            return Err(path.refuse_named(
                "a message could be this and a `",
                other.class.word(),
                "`: the two `when`s hold no field to two values",
            ));
        }
        self.rows[class as usize] = Some(row);
        Ok(())
    }

    /// The protocol's name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The keys a transfer uses.
    #[inline]
    pub fn channels(&self) -> &[Channel] {
        self.channels.values()
    }

    /// What the channel at `at` of [`Self::channels`] is called.
    pub fn channel_name(&self, at: usize) -> &str {
        self.channels.name(at)
    }

    /// The rows of the classes the channel at `at` of [`Self::channels`] carries.
    #[inline]
    pub fn classes(&self, at: usize) -> impl Iterator<Item = &ClassRow> {
        let rows = self.rows.iter().flatten();
        rows.filter(move |row| row.channel == at)
    }

    /// The values that make a message one of `row`, which is this protocol's.
    #[inline]
    pub fn when(&self, row: &ClassRow) -> &[(Cell, u64)] {
        let (first, count) = row.when;
        let from = self.when.get(first..).unwrap_or_default();
        from.get(..count).unwrap_or_default()
    }

    /// Where the channel called `name` stands in [`Self::channels`].
    pub fn channel(&self, name: &str) -> Option<usize> {
        self.channels.position(name)
    }

    /// The layout of `channel`'s messages, one of this protocol's.
    #[inline]
    pub fn layout(&self, channel: &Channel) -> &MessageLayout {
        &self.layouts.values()[channel.layout]
    }

    /// The row of `class`, where a channel carries its messages.
    pub fn class(&self, class: Class) -> Option<&ClassRow> {
        self.rows[class as usize].as_ref()
    }

    /// The protocol as a node runs it.
    pub fn plan(&self) -> TransferPlan<'_> {
        let mut carried = [0; MAX_CHANNELS];
        let classes = self.rows.each_ref().map(|row| {
            let row = row.as_ref()?;
            let channel = self.channels().get(row.channel)?;
            *carried.get_mut(row.channel)? |= 1 << row.class as u32;
            Some(ClassPlan {
                channel: row.channel as u8,
                to: channel.to,
                layout: self.layout(channel).table(),
                when: self.when(row),
                roles: &row.roles,
            })
        });
        TransferPlan {
            classes,
            carried,
            piece_size: self.piece_size,
            order: self.order,
            id_count: self.id_count,
            results: self.results,
            reasons: AbortReason::ALL.map(|reason| self.reasons.get(reason.word()).copied()),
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
        let narrowest = narrowest(&self.rows, Role::Id);
        let whole = narrowest.is_some_and(|cell| cell.width == counted.width);
        Some((counted.count(id), (!whole).then(|| counted.own(id))))
    }

    /// The value of each result the protocol names, by [`OfferResult`].
    pub fn results(&self) -> &Results {
        &self.results
    }

    /// The reasons of an abort by name.
    pub fn reasons(&self) -> &Named<u64> {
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

/// What the result of `value` is called.
pub fn result_called(results: &Results, value: u64) -> Option<&'static str> {
    let at = results.iter().position(|v| *v == Some(value))?;
    OfferResult::ALL.get(at).map(|result| result.word())
}

/// The cell `field` of `layout` names, for the one use at `path`: not of a field that holds a fixed
/// value, and sharing no bit with a cell the class already uses, to hold a value (`held`) or for
/// one of its `roles`.
#[inline(never)]
fn claim(
    layout: &MessageLayout,
    field: &str,
    held: &[(Cell, u64)],
    roles: &Roles,
    path: &Pointer<'_>,
) -> Result<Cell, Refused> {
    let cell = layout.cell_called(field, path)?;
    let is_held = held.iter().any(|(other, _)| other.overlaps(cell));
    let why = if layout.is_fixed(cell) {
        "` holds a fixed value (`equals`): it says nothing of a message"
    } else if is_held || roles.placed().any(|(_, other)| other.overlaps(cell)) {
        "` is already in use in this class: a field has one use"
    } else {
        return Ok(cell);
    };
    Err(path.refuse_named("the field `", field, why))
}

/// Whether no message holds both the values `one` and the values `other`: they hold one cell to
/// two values.
fn excludes(one: &[(Cell, u64)], other: &[(Cell, u64)]) -> bool {
    let differs = |(cell, value): &(Cell, u64)| other.iter().any(|(c, v)| c == cell && v != value);
    one.iter().any(differs)
}

/// The narrowest cell a message states the number that plays `role` in: every such number fits
/// it. `None` when no message states one.
#[inline(never)]
fn narrowest(rows: &Rows, role: Role) -> Option<Cell> {
    let cells = rows.iter().flatten().filter_map(|row| row.cell(role));
    cells.min_by_key(|cell| cell.width)
}

/// The rules that look at more than one class.
#[inline(never)]
fn check(rows: &Rows, at: &Pointer<'_>) -> Result<(), Refused> {
    let Some(piece) = &rows[Class::Piece as usize] else {
        return Err(at.refuse("no channel carries a `piece`: there is nothing to join"));
    };
    let states = |role| narrowest(rows, role).is_some();
    for row in rows.iter().flatten() {
        let class = row.class;
        if class
            .answers()
            .is_some_and(|asked| rows[asked as usize].is_none())
        {
            let why = "` answers a message no channel carries";
            return Err(at.refuse_named("`", class.word(), why));
        }
        if states(Role::Id) && row.cell(Role::Id).is_none() {
            let why = "` has no `id`, and another class has: nothing would say which \
                       transfer it is of";
            return Err(at.refuse_named("`", class.word(), why));
        }
        if class == Class::Answer && row.cell(Role::Result).is_none() {
            return Err(at.refuse("`answer` has no `result`: it would say nothing"));
        }
    }
    if !states(Role::Total) && piece.cell(Role::Last).is_none() {
        return Err(at.refuse(
            "no message states the `total` and no `piece` the `last`: nothing would say \
             when the message is whole",
        ));
    }
    Ok(())
}

#[inline(never)]
fn read_layouts(body: &Members<'_>, layouts: &mut Named<MessageLayout>) -> Result<(), Refused> {
    let at = body.key("layouts");
    for (key, layout) in named_members(&at, body.required("layouts")?, MAX_CHANNELS, "layouts")? {
        let here = at.key(key);
        layouts.push(&[read_word(&here, key)?], MessageLayout::EMPTY)?;
        if let Some(made) = layouts.last_mut() {
            made.read_in(layout, &here)?;
        }
    }
    Ok(())
}

/// The members of an object whose keys are the description's own names: 1 to `most` of them.
fn named_members<'v>(
    at: &Pointer<'_>,
    value: &'v Json5Value,
    most: usize,
    what: &str,
) -> Result<&'v Entries, Refused> {
    let entries = at.named(value)?;
    at.check_count(entries.len(), most, "a transfer protocol", what)?;
    Ok(entries)
}

/// The role `word` is, one a message of `class` plays.
fn read_role(word: &str, class: Class, at: &Pointer<'_>) -> Result<Role, Refused> {
    match Role::of_word(word) {
        None => Err(at.refuse_named("`", word, "` is not a role")),
        Some(role) if class.plays(role) => Ok(role),
        Some(_) => Err(refusal![
            at,
            "a message of class `",
            class.word(),
            "` has no `",
            word,
            "`"
        ]),
    }
}

#[inline(never)]
fn read_pieces(
    body: &Members<'_>,
    rows: &Rows,
) -> Result<(Option<PieceSize>, PieceOrder), Refused> {
    let at = body.key("pieces");
    let pieces = match body.get("pieces") {
        Some(value) => at.members(value, "size, order")?,
        None => Members::none(&at),
    };
    let not = "an order of pieces: write \"any\", \"strict\" or \"arrival\"";
    let order = match pieces.choice("order", "any, strict, arrival", not)? {
        0 => PieceOrder::Any,
        1 => PieceOrder::Strict,
        _ => PieceOrder::Arrival,
    };
    let arrives = order == PieceOrder::Arrival;
    let piece = &rows[Class::Piece as usize];
    let says = |role| piece.is_some_and(|row| row.cell(role).is_some());
    let (indexed, offset) = (says(Role::Index), says(Role::Offset));
    if arrives && (indexed || offset) {
        return Err(pieces.key("order").refuse(
            "a piece in `arrival` order stands after the ones before it: its `piece` states no \
             `index` and no `offset`",
        ));
    }
    if !arrives && indexed == offset {
        return Err(body
            .key("channels")
            .refuse("`piece` states either its `index` or its `offset`: that is what places it"));
    }
    let size = match pieces.get("size") {
        None if !indexed => None,
        None => {
            return Err(body.at().refuse(
                "a piece that says its `index` needs `pieces.size`, the bytes of the pieces \
                 before it",
            ))
        }
        Some(_) if !indexed => {
            let stands = match arrives {
                true => "stand in the order they arrive",
                false => "say their `offset`",
            };
            return Err(pieces.key("size").refuse_named(
                "`size` scales the `index` of a piece, and this protocol's ",
                stands,
                "",
            ));
        }
        Some(Json5Value::String(word)) if word == "first" => Some(PieceSize::First),
        Some(_) => {
            let bytes = read_bytes(&pieces, "size", "`size` is \"first\" or")?;
            NonZeroU64::new(bytes).map(PieceSize::Bytes)
        }
    };
    Ok((size, order))
}

/// The member `key` of `body`, stated only where a message states the number `what`, the one that
/// plays `role`, and the narrowest cell that number has.
fn read_of_role<'b>(
    body: &Members<'b>,
    rows: &Rows,
    key: &str,
    role: Role,
    what: &str,
) -> Result<(Option<&'b Json5Value>, Option<Cell>), Refused> {
    let (value, cell) = (body.get(key), narrowest(rows, role));
    if value.is_some() && cell.is_none() {
        let at = body.key(key);
        return Err(at.refuse_named("no message of this protocol states ", what, ""));
    }
    Ok((value, cell))
}

/// The counting bits of an id: the ones stated, which every id holds, or all the narrowest has.
fn read_id(body: &Members<'_>, rows: &Rows) -> Result<Option<IdCount>, Refused> {
    let (value, cell) = read_of_role(body, rows, "id", Role::Id, "an `id`")?;
    let Some(Cell { width: bits, .. }) = cell else {
        return Ok(None);
    };
    let Some(value) = value else {
        return Ok(Some(IdCount {
            lsb: 0,
            width: bits,
        }));
    };
    let at = body.key("id");
    let count = at.members(value, "lsb, width")?;
    let (lsb, width) = (count.uint("lsb")?, count.uint("width")?);
    let bits = u64::from(bits);
    if width == 0 || lsb >= bits || width > bits - lsb {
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

/// The values of the names `reasons` gives, its protocol's own.
#[inline(never)]
fn read_reasons(body: &Members<'_>, reasons: &mut Named<u64>) -> Result<(), Refused> {
    let Some(value) = body.get("reasons") else {
        return Ok(());
    };
    let at = body.key("reasons");
    for (name, value) in named_members(&at, value, MAX_NAMED, "reasons")? {
        let here = at.key(name);
        let word = read_word(&here, name)?;
        let value = read_value(&here, value, &|value| reasons.called(value))?;
        reasons.push(&[word], value)?;
    }
    Ok(())
}

/// The value `written` at `here`, which no earlier name has: `called` answers the one that has it.
#[inline(never)]
fn read_value<'n>(
    here: &Pointer<'_>,
    written: &Json5Value,
    called: &dyn Fn(u64) -> Option<&'n str>,
) -> Result<u64, Refused> {
    let value = here.read_uint(written)?;
    match called(value) {
        None => Ok(value),
        Some(other) => Err(refusal![
            here,
            "the value ",
            value,
            " is already `",
            other,
            "`"
        ]),
    }
}

/// The values of the words of `results`, each one of [`OfferResult`]'s.
#[inline(never)]
fn read_results(body: &Members<'_>, results: &mut Results) -> Result<(), Refused> {
    let Some(value) = body.get("results") else {
        return Ok(());
    };
    let at = body.key("results");
    for (word, value) in named_members(&at, value, MAX_NAMED, "results")? {
        let here = at.key(word);
        let Some(result) = OfferResult::of_word(word) else {
            return Err(here.refuse_named(
                "`",
                word,
                "` is not a result of an answer: write \"accepted\", \"no_room\", \"busy\", \
                 \"unsupported\", \"invalid_size\", \"invalid_parameter\" or \"not_held\"",
            ));
        };
        let called = |value| result_holding(results, result, value);
        results[result as usize] = Some(read_value(&here, value, &called)?);
    }
    Ok(())
}

/// What the result of `results` that holds `value` is called, when `result` may not hold it too:
/// `not_held` shares a value with any result but `accepted`, and no other result shares one.
fn result_holding(results: &Results, result: OfferResult, value: u64) -> Option<&'static str> {
    let shares = |other: OfferResult| {
        let pair = [result, other];
        pair.contains(&OfferResult::NotHeld) && !pair.contains(&OfferResult::Accepted)
    };
    let mut held = OfferResult::ALL.into_iter().zip(results);
    let (other, _) = held.find(|(other, held)| **held == Some(value) && !shares(*other))?;
    Some(other.word())
}

fn read_target(body: &Members<'_>, rows: &Rows) -> Result<Option<String>, Refused> {
    match read_of_role(body, rows, "target", Role::Target, "a `target`")? {
        (None, None) => Ok(None),
        (None, Some(_)) => Err(body.at().refuse(
            "a message states a `target`, so `target` names the table of keys it is read by",
        )),
        (Some(value), _) => {
            let at = body.key("target");
            let target = at.members(value, "keys")?;
            let keys = read_word(&target.key("keys"), target.string("keys")?)?;
            Ok(Some(kept_text(keys)?))
        }
    }
}

fn read_version(body: &Members<'_>, rows: &Rows) -> Result<Option<u64>, Refused> {
    let (value, cell) = read_of_role(body, rows, "version", Role::Version, "a `version`")?;
    let Some(cell) = cell else {
        return Ok(None);
    };
    if value.is_none() {
        return Err(body.at().refuse(
            "a message states a `version`, so `version` is the number this protocol's messages \
             hold there",
        ));
    }
    let (version, most) = (body.uint("version")?, cell.max_value());
    if version > most {
        return Err(refusal![
            body.key("version"),
            "a message holds a `version` of at most ",
            most,
            ", never ",
            version
        ]);
    }
    Ok(Some(version))
}
