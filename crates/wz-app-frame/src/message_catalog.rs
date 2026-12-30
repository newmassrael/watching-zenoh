// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A MESSAGE CATALOG: one declaration of the messages a deployment's nodes exchange, read and
//! judged once, from which the other application-frame pieces are made.
//!
//! # What a catalog states
//!
//! ```text
//! {
//!   nodes: [{name: 'north', address: '0x0007A100'}, {name: 'south'}],
//!   e2e_profiles: {'demo-a': { ...an e2e_profile document... }},
//!   segment_profiles: {'split-a': { ...a segment_profile document... }},
//!   supervision: {start_delay_ms: 750},
//!   messages: [
//!     {key_expr: 'demo/pose', id: 401, publishers: ['north'], subscribers: ['south'],
//!      period_ms: 40,
//!      protection: {profile: 'demo-a', values: {ident: {group: 21, msg: 300}}},
//!      supervision: {factor: 4, awaited: true}},
//!     {key_expr: 'demo/map', id: 402, publishers: ['south'], subscribers: ['north'],
//!      replay_depth: 6, segment_profile: 'split-a'},
//!   ],
//! }
//! ```
//!
//! Each message names the nodes that publish and subscribe to it; a node's address, when stated,
//! is what the profile's derived header fields of its frames are computed from. A message with a
//! period is periodic, one without is sent on an event. `protection` names an e2e profile and
//! gives the header values (every field but the CRC, the length and the counter). `senders` binds
//! a receiver's slots to the listed publishers' sender identities. `instance_key` names the
//! payload fields that tell instances apart and the values each may take, at most
//! `INSTANCE_KEY_FIELDS` fields making at most `INSTANCES_PER_MESSAGE` instances; it is carried
//! as data.
//! `replay_depth` is how many of its last frames a publisher keeps; `supervision` the factor of
//! the reception deadline, and the catalog's `supervision.start_delay_ms` the start delay every
//! supervisor of the deployment has. `segment_profile` names the profile a sample larger than a
//! frame is cut by.
//!
//! # One set of rules, two paths
//!
//! The shape (which members each object has, which are required, the type and range of each
//! value, the refusal each rule is named by) is stated once, in `deploy/message-catalog.schema.json`.
//! This reader is held to its members and refusal words by a unit test; the generator of a
//! fixed-memory image's tables (`scripts/lib/message_catalog.py`) interprets it, and both run the
//! one corpus of refused catalogs (`catalog/refusals.json5` of this crate). The rules that depend
//! on what a profile says (the profile documents themselves, whether the header values build a
//! frame for each node, whether the profile's message cell can carry the senders) are this
//! reader's alone: the generator's tables are read back through [`Catalog::from_table`], which
//! runs every rule of this module on them, in a test the generator writes beside the tables.
//!
//! Every refusal is named ([`RefusalKind`]) and carries a JSON pointer to the place.
//!
//! # Where the rules run
//!
//! The reading, the shape and every rule that relates one part of a catalog to another are
//! `wz_app_schema::catalog_plan`'s, run once, when a catalog is handed over, in the crate built for
//! size; the types it resolves a catalog into are re-exported here at the paths they had. The rules
//! that depend on a profile are this module's: the reader asks them at the place in the reading
//! where each is reported, so a catalog is refused for the same first reason as before the split,
//! and judging a protection makes the very senders and receivers [`Catalog::sender`] and
//! [`Catalog::receiver`] make.
//!
//! # What the catalog makes
//!
//! [`Catalog::sender`], [`Catalog::receiver`] and [`Catalog::supervision_rows`] make, for one
//! message and one node, the sender, the receiving judge and the rows a reception supervisor is
//! given: the same values a program would hand those pieces by hand, read from the catalog.

use alloc::string::String;
use alloc::vec::Vec;
use core::ffi::CStr;

use wz_app_schema::catalog_plan::{read_catalog, CatalogJudge, CatalogPlan, ProtectionRefusal};
use wz_session_core::bounded::{heap_rows, heap_text_copy, push_heap_row, CapacityFull};
use wz_session_core::json5::Json5Value;
use wz_session_core::kept::Shared;
use wz_session_core::text_out::{show, PieceOut, Pieces};
use wz_session_core::try_sentence;

use crate::e2e_frame::Values;
use crate::e2e_profile::{read_json, DocError, Pointer, Profile};
use crate::e2e_receiver::{Keying, NewError, Receiver};
use crate::e2e_stream_sender::{SendError, SenderOptions, StreamSender};
use crate::message_catalog_table::{
    DocumentRow, KeyValue as KeyValueRow, Limits, MessageRow, Table,
};
use crate::segment_profile::SegmentProfile;

pub use wz_app_schema::catalog_plan::{
    Document, KeyField, KeyValue, Message, Node, Protection, Refusal, RefusalKind, Sender, Shape,
    Supervision, MAX_CATALOG_JSON_DEPTH, MAX_DEADLINE_MS, MAX_NUMBERED, MAX_START_DELAY_MS,
};

/// One row a reception supervisor is given for a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamRow {
    /// The message's period.
    pub period_ms: u32,
    /// The periods a stream may miss.
    pub factor: u16,
    /// The sending node of the stream, as the number the supervisor marks absent and present: the
    /// node's index in the catalog.
    pub sender: u32,
    /// Whether the stream can be lost before its first reception.
    pub awaited: bool,
}

/// Why a piece could not be made from a catalog entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HandleError {
    /// A message the catalog does not have.
    NoSuchMessage,
    /// A node the catalog does not have.
    NoSuchNode,
    /// The node does not publish the message.
    NotPublisher,
    /// The node does not subscribe to the message.
    NotSubscriber,
    /// The message is not protected.
    Unprotected,
    /// The message's reception is not supervised.
    NotSupervised,
    /// The profile or the values, which the catalog accepted, refused again.
    Document(DocError),
    /// The sender refused its values.
    Sender(SendError),
    /// The receiver refused its values or keying.
    Receiver(NewError),
}

impl HandleError {
    /// Whether it is the heap's refusal, which says nothing of the catalog.
    pub fn is_no_room(&self) -> bool {
        match self {
            Self::Document(why) => why.is_no_room(),
            Self::Sender(why) => why.is_no_room(),
            Self::Receiver(why) => why.is_no_room(),
            _ => false,
        }
    }

    /// The rule that refuses, in words of the program's image: no value of the call is in it, so a
    /// door tells it and takes no memory for it.
    pub fn sentence(&self) -> &'static CStr {
        match self {
            Self::NoSuchMessage => c"the catalog has no such message",
            Self::NoSuchNode => c"the catalog has no such node",
            Self::NotPublisher => c"the node does not publish the message",
            Self::NotSubscriber => c"the node does not subscribe to the message",
            Self::Unprotected => c"the message is not protected",
            Self::NotSupervised => c"the message's reception is not supervised",
            Self::Document(_) => c"the message's profile or header values are refused",
            Self::Sender(why) => why.sentence(),
            Self::Receiver(why) => why.sentence(),
        }
    }
}

impl<T> From<CapacityFull<T>> for HandleError {
    fn from(full: CapacityFull<T>) -> Self {
        Self::Document(full.into())
    }
}

wz_session_core::nested_pieces!(HandleError);

impl Pieces for HandleError {
    fn put_to(&self, out: &mut dyn PieceOut) {
        match self {
            Self::NoSuchMessage => out.put("the catalog has no such message"),
            Self::NoSuchNode => out.put("the catalog has no such node"),
            Self::NotPublisher => out.put("the node does not publish the message"),
            Self::NotSubscriber => out.put("the node does not subscribe to the message"),
            Self::Unprotected => out.put("the message is not protected"),
            Self::NotSupervised => out.put("the message's reception is not supervised"),
            Self::Document(e) => e.put_to(out),
            Self::Sender(e) => e.put_to(out),
            Self::Receiver(e) => e.put_to(out),
        }
    }
}

impl core::fmt::Display for HandleError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        show(self, f)
    }
}

/// A catalog read and judged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Catalog {
    plan: CatalogPlan,
}

/// The header values of a protected message for one node: the node's address in place of an
/// `@address` the values do not state.
#[inline(never)]
fn values_for(tree: &Json5Value, node: &Node) -> Result<Values, DocError> {
    let values = Values::from_tree(tree, &[])?;
    Ok(match (values.stated_address(), node.address) {
        (None, Some(address)) => values.address(address),
        _ => values,
    })
}

/// How a receiver of `message` keeps its streams: one per listed sender, else one.
fn keying(message: &Message) -> Result<Keying, DocError> {
    let slots = message.senders.len();
    if slots == 0 {
        return Ok(Keying::Indexed { streams: 1 });
    }
    let mut bound = heap_rows(slots)?;
    for sender in &message.senders {
        push_heap_row(&mut bound, sender.id)?;
    }
    Ok(Keying::Senders {
        slots,
        bound: Some(bound),
    })
}

/// The rules of a catalog that depend on what a profile says, which the catalog's reader asks:
/// each profile read by its reader, and a protected message's sender judged as it would be made
/// for every node that publishes it and its receiver for every node that subscribes to it.
struct Judge;

/// The header values refused for `node`, or the heap's refusal of the judging (`no_room`) or of the
/// reason.
#[inline(never)]
fn refused_for(node: &Node, error: &dyn Pieces, no_room: bool) -> ProtectionRefusal {
    if no_room {
        return ProtectionRefusal::NoRoom;
    }
    let told = try_sentence!["for `", node.name, "`: ", error];
    told.map_or(ProtectionRefusal::NoRoom, ProtectionRefusal::Values)
}

impl CatalogJudge for Judge {
    fn e2e_profile(&self, tree: &Json5Value) -> Result<(), DocError> {
        Profile::from_tree(tree).map(drop)
    }

    fn segment_profile(&self, tree: &Json5Value) -> Result<(), DocError> {
        SegmentProfile::from_tree(tree).map(drop)
    }

    fn protection(
        &self,
        profile: &Json5Value,
        message: &Message,
        nodes: &[Node],
        sender_slots: usize,
    ) -> Result<(), ProtectionRefusal> {
        let Some(protection) = &message.protection else {
            return Ok(());
        };
        // Each sender and receiver is judged as its maker would refuse it, and none is made: the
        // catalog's reader links no header writer, CRC or judge of its own.
        let profile = Profile::from_tree(profile).map_err(ProtectionRefusal::Profile)?;
        let values_of = |node: &Node| {
            values_for(&protection.values, node).map_err(|e| refused_for(node, &e, e.is_no_room()))
        };
        // A message names nodes of the catalog's own: its reader refused any other.
        for node in message
            .publishers
            .iter()
            .filter_map(|&node| nodes.get(node))
        {
            StreamSender::check(&profile, values_of(node)?, &SenderOptions::default())
                .map_err(|e| refused_for(node, &e, e.is_no_room()))?;
        }
        // A message no node subscribes to is still judged as a receiver would judge it: one with
        // no address of its own.
        let no_address = Node {
            name: String::new(),
            address: None,
        };
        let subscribers = message.subscribers.iter().filter_map(|&n| nodes.get(n));
        let unsubscribed = message.subscribers.is_empty().then_some(&no_address);
        for node in subscribers.chain(unsubscribed) {
            let values = values_of(node)?;
            let keying = keying(message).map_err(|_| ProtectionRefusal::NoRoom)?;
            match Receiver::check(&profile, &values, keying, None, sender_slots) {
                Ok(_) => {}
                Err(NewError::NoSenderInCell | NewError::BadBoundList) => {
                    return Err(ProtectionRefusal::SendersUnsupported);
                }
                Err(e) => return Err(refused_for(node, &e, e.is_no_room())),
            }
        }
        Ok(())
    }
}

impl Catalog {
    /// Read and judge a catalog from its JSON5 text.
    pub fn parse(text: &str, limits: Limits) -> Result<Self, Refusal> {
        Self::from_tree(&read_catalog(text)?, limits)
    }

    /// Judge a catalog document already read.
    pub fn from_tree(root: &Json5Value, limits: Limits) -> Result<Self, Refusal> {
        CatalogPlan::read(root, limits, &Judge).map(|plan| Self { plan })
    }

    /// Judge a generator's tables: the table turned back into a catalog document and read by
    /// every rule [`Catalog::from_tree`] runs.
    pub fn from_table(table: &Table, limits: Limits) -> Result<Self, Refusal> {
        Self::from_tree(&table_document(table)?, limits)
    }

    /// The nodes, in the catalog's order.
    pub fn nodes(&self) -> &[Node] {
        self.plan.nodes()
    }

    /// The index of the node called `name`.
    pub fn node_index(&self, name: &str) -> Option<usize> {
        self.nodes().iter().position(|n| n.name == name)
    }

    /// The e2e profiles.
    pub fn e2e_profiles(&self) -> &[Document] {
        self.plan.e2e_profiles()
    }

    /// The segment profiles.
    pub fn segment_profiles(&self) -> &[Document] {
        self.plan.segment_profiles()
    }

    /// The start delay every supervisor of the deployment has; 0 when the catalog states none.
    pub fn supervision_start_delay_ms(&self) -> u32 {
        self.plan.supervision_start_delay_ms()
    }

    /// The messages, in the catalog's order.
    pub fn messages(&self) -> &[Message] {
        self.plan.messages()
    }

    /// The index of the message put on `key_expr`.
    pub fn find_key_expr(&self, key_expr: &str) -> Option<usize> {
        self.messages().iter().position(|m| m.key_expr == key_expr)
    }

    /// The index of the message of `id`.
    pub fn find_id(&self, id: u32) -> Option<usize> {
        self.messages().iter().position(|m| m.id == id)
    }

    /// The e2e profile at `index`, read.
    pub fn e2e_profile(&self, index: usize) -> Result<Profile, DocError> {
        match self.e2e_profiles().get(index) {
            Some(document) => Profile::from_tree(&document.tree),
            None => Err(DocError::invalid("", "the catalog has no such e2e profile")),
        }
    }

    /// The segment profile at `index`, read.
    pub fn segment_profile(&self, index: usize) -> Result<SegmentProfile, DocError> {
        match self.segment_profiles().get(index) {
            Some(document) => SegmentProfile::from_tree(&document.tree),
            None => Err(DocError::invalid(
                "",
                "the catalog has no such segment profile",
            )),
        }
    }

    fn entry(&self, message: usize, node: usize) -> Result<(&Message, &Node), HandleError> {
        let message = self
            .messages()
            .get(message)
            .ok_or(HandleError::NoSuchMessage)?;
        let node = self.nodes().get(node).ok_or(HandleError::NoSuchNode)?;
        Ok((message, node))
    }

    /// The profile `message` is protected under, read: a node that both sends and receives the
    /// message makes both ends from this one reading ([`Self::sender_under`],
    /// [`Self::receiver_under`]).
    pub fn protection_profile(&self, message: usize) -> Result<Shared<Profile>, HandleError> {
        let entry = self
            .messages()
            .get(message)
            .ok_or(HandleError::NoSuchMessage)?;
        self.profile_of(entry)
    }

    /// The profile `message` is protected under, read.
    fn profile_of(&self, message: &Message) -> Result<Shared<Profile>, HandleError> {
        let protection = message
            .protection
            .as_ref()
            .ok_or(HandleError::Unprotected)?;
        let profile = self.e2e_profile(protection.profile);
        let shared = profile.and_then(|read| Ok(Shared::try_boxed(read).map_err(CapacityFull)?));
        shared.map_err(HandleError::Document)
    }

    /// The protection of `message` as `node` sends or receives it: the profile, `read` when the
    /// caller read it already, and the values.
    fn protected(
        &self,
        message: &Message,
        node: &Node,
        read: Option<&Shared<Profile>>,
    ) -> Result<(Shared<Profile>, Values), HandleError> {
        let protection = message
            .protection
            .as_ref()
            .ok_or(HandleError::Unprotected)?;
        let profile = match read {
            Some(profile) => profile.clone(),
            None => self.profile_of(message)?,
        };
        let values = values_for(&protection.values, node).map_err(HandleError::Document)?;
        Ok((profile, values))
    }

    /// The sender `node` protects `message` with, made as `options` says.
    pub fn sender(
        &self,
        message: usize,
        node: usize,
        options: SenderOptions,
    ) -> Result<StreamSender, HandleError> {
        self.make_sender(message, node, options, None)
    }

    /// [`Self::sender`] under `profile`, the message's profile as [`Self::protection_profile`]
    /// read it, which the sender shares rather than reading it again.
    pub fn sender_under(
        &self,
        profile: &Shared<Profile>,
        message: usize,
        node: usize,
        options: SenderOptions,
    ) -> Result<StreamSender, HandleError> {
        self.make_sender(message, node, options, Some(profile))
    }

    // Out of line: the two ways of asking for a sender are one body.
    #[inline(never)]
    fn make_sender(
        &self,
        message: usize,
        node: usize,
        options: SenderOptions,
        read: Option<&Shared<Profile>>,
    ) -> Result<StreamSender, HandleError> {
        let (entry, of) = self.entry(message, node)?;
        if !entry.publishers.contains(&node) {
            return Err(HandleError::NotPublisher);
        }
        let (profile, values) = self.protected(entry, of, read)?;
        StreamSender::sharing(profile, values, options).map_err(HandleError::Sender)
    }

    /// The receiving judge `node` judges `message` with: one slot per listed sender, bound to its
    /// identity, else one stream. `slot_limit` is the most sender slots the build allows.
    pub fn receiver(
        &self,
        message: usize,
        node: usize,
        slot_limit: usize,
    ) -> Result<Receiver, HandleError> {
        self.make_receiver(message, node, slot_limit, None)
    }

    /// [`Self::receiver`] under `profile`, the message's profile as
    /// [`Self::protection_profile`] read it, which the receiver shares rather than reading it
    /// again.
    pub fn receiver_under(
        &self,
        profile: &Shared<Profile>,
        message: usize,
        node: usize,
        slot_limit: usize,
    ) -> Result<Receiver, HandleError> {
        self.make_receiver(message, node, slot_limit, Some(profile))
    }

    // Out of line: the two ways of asking for a receiver are one body.
    #[inline(never)]
    fn make_receiver(
        &self,
        message: usize,
        node: usize,
        slot_limit: usize,
        read: Option<&Shared<Profile>>,
    ) -> Result<Receiver, HandleError> {
        let (entry, of) = self.entry(message, node)?;
        if !entry.subscribers.contains(&node) {
            return Err(HandleError::NotSubscriber);
        }
        let (profile, values) = self.protected(entry, of, read)?;
        let keying = keying(entry).map_err(HandleError::Document)?;
        Receiver::sharing(profile, &values, keying, None, slot_limit).map_err(HandleError::Receiver)
    }

    /// The rows a reception supervisor of `node` is given for `message`, in the order of the
    /// receiver's slots: one per listed sender, else one for the stream, whose sender is the
    /// message's first publisher.
    pub fn supervision_rows(
        &self,
        message: usize,
        node: usize,
    ) -> Result<Vec<StreamRow>, HandleError> {
        let (entry, _) = self.entry(message, node)?;
        if !entry.subscribers.contains(&node) {
            return Err(HandleError::NotSubscriber);
        }
        let (Some(supervision), Some(period_ms)) = (entry.supervision, entry.period_ms) else {
            return Err(HandleError::NotSupervised);
        };
        let row = |sender: usize| StreamRow {
            period_ms,
            factor: supervision.factor,
            // A node's index is below `MAX_NUMBERED`, which the catalog holds to 16 bits.
            sender: sender as u32,
            awaited: supervision.awaited,
        };
        let first = entry.publishers.iter().copied().take(1);
        let first = first.filter(|_| entry.senders.is_empty());
        let listed = entry.senders.iter().map(|sender| sender.node);
        let mut rows = heap_rows(entry.senders.len().max(1))?;
        for sender in first.chain(listed) {
            push_heap_row(&mut rows, row(sender))?;
        }
        Ok(rows)
    }
}

/// What a table's rows are written into, or the refusal of the heap.
type Written<T> = Result<T, CapacityFull<()>>;

fn number(value: impl Into<u64>) -> Written<Json5Value> {
    let value: u64 = value.into();
    Ok(Json5Value::Number(try_sentence![value]?))
}

fn text(value: &str) -> Written<Json5Value> {
    let copy = heap_text_copy(value).ok_or(CapacityFull(()))?;
    Ok(Json5Value::String(copy))
}

/// The value of one member more, `key`, of the object `entries` holds the members of.
fn put(entries: &mut Vec<(String, Json5Value)>, key: &str, value: Json5Value) -> Written<()> {
    let key = heap_text_copy(key).ok_or(CapacityFull(()))?;
    push_heap_row(entries, (key, value)).map_err(|_| CapacityFull(()))
}

/// The object of `members`.
fn object<const N: usize>(members: [(&str, Json5Value); N]) -> Written<Json5Value> {
    let mut entries = heap_rows(N)?;
    for (key, value) in members {
        put(&mut entries, key, value)?;
    }
    Ok(Json5Value::Object(entries))
}

/// The list of what `item` writes of each of `rows`, which it is handed with its index.
fn list<T, E: From<CapacityFull<()>>>(
    rows: &[T],
    mut item: impl FnMut(usize, &T) -> Result<Json5Value, E>,
) -> Result<Json5Value, E> {
    let mut items = heap_rows(rows.len())?;
    for (i, row) in rows.iter().enumerate() {
        push_heap_row(&mut items, item(i, row)?).map_err(|_| CapacityFull(()))?;
    }
    Ok(Json5Value::Array(items))
}

/// The document `text` of a table's row at `at`, refused by the rule `invalid`.
fn table_text(text: &str, at: &Pointer<'_>, invalid: RefusalKind) -> Result<Json5Value, Refusal> {
    read_json(text).map_err(|refused| {
        let why = DocError::from(refused);
        match why.is_no_room() {
            true => CapacityFull(()).into(),
            false => Refusal::new(invalid, at, try_sentence![why]),
        }
    })
}

/// A table's document of profiles: each read from its text.
fn table_documents(
    rows: &[DocumentRow],
    at: &Pointer<'_>,
    invalid: RefusalKind,
) -> Result<Json5Value, Refusal> {
    let mut entries = heap_rows(rows.len())?;
    for row in rows {
        let tree = table_text(row.text, &at.key(row.name), invalid)?;
        put(&mut entries, row.name, tree)?;
    }
    Ok(Json5Value::Object(entries))
}

/// The name of the node a table numbers `index` at `at`.
fn table_node(table: &Table, index: u16, at: &Pointer<'_>) -> Result<Json5Value, Refusal> {
    match table.nodes.get(usize::from(index)) {
        Some(node) => Ok(text(node.name)?),
        None => Err(Refusal::new(
            RefusalKind::UnknownNode,
            at,
            try_sentence!["the table has no node ", index],
        )),
    }
}

/// The names of the nodes a table's list numbers.
fn table_nodes(table: &Table, numbers: &[u16], at: &Pointer<'_>) -> Result<Json5Value, Refusal> {
    list(numbers, |j, &index| table_node(table, index, &at.index(j)))
}

/// A generator's table as the catalog document it was generated from, up to spelling: the
/// numbers in decimal and every member a row holds a value for.
fn table_document(table: &Table) -> Result<Json5Value, Refusal> {
    let mut root = Vec::new();
    let nodes = list(table.nodes, |_, node| -> Written<Json5Value> {
        let name = ("name", text(node.name)?);
        match node.address {
            Some(address) => object([name, ("address", number(address)?)]),
            None => object([name]),
        }
    })?;
    put(&mut root, "nodes", nodes)?;
    if !table.e2e_profiles.is_empty() {
        let profiles = table_documents(
            table.e2e_profiles,
            &Pointer::text("/e2e_profiles"),
            RefusalKind::E2eProfileInvalid,
        )?;
        put(&mut root, "e2e_profiles", profiles)?;
    }
    if !table.segment_profiles.is_empty() {
        let profiles = table_documents(
            table.segment_profiles,
            &Pointer::text("/segment_profiles"),
            RefusalKind::SegmentProfileInvalid,
        )?;
        put(&mut root, "segment_profiles", profiles)?;
    }
    if table.supervision_start_delay_ms != 0 {
        let delay = number(table.supervision_start_delay_ms)?;
        put(
            &mut root,
            "supervision",
            object([("start_delay_ms", delay)])?,
        )?;
    }
    let messages_at = Pointer::text("/messages");
    let messages = list(table.messages, |i, row| {
        table_message(table, row, &messages_at.index(i))
    })?;
    put(&mut root, "messages", messages)?;
    Ok(Json5Value::Object(root))
}

fn table_message(table: &Table, row: &MessageRow, at: &Pointer<'_>) -> Result<Json5Value, Refusal> {
    let mut entries = Vec::new();
    put(&mut entries, "key_expr", text(row.key_expr)?)?;
    put(&mut entries, "id", number(row.id)?)?;
    for (key, nodes) in [
        ("publishers", row.publishers),
        ("subscribers", row.subscribers),
    ] {
        put(&mut entries, key, table_nodes(table, nodes, &at.key(key))?)?;
    }
    if let Some(period) = row.period_ms {
        put(&mut entries, "period_ms", number(period)?)?;
    }
    if let Some(protection) = row.protection {
        let here = at.key("protection");
        let Some(profile) = table.e2e_profiles.get(usize::from(protection.profile)) else {
            return Err(Refusal::new(
                RefusalKind::UnknownE2eProfile,
                &here.key("profile"),
                try_sentence!["the table has no e2e profile ", protection.profile],
            ));
        };
        let values = table_text(
            protection.values,
            &here.key("values"),
            RefusalKind::ValuesInvalid,
        )?;
        let stated = object([("profile", text(profile.name)?), ("values", values)])?;
        put(&mut entries, "protection", stated)?;
    }
    if !row.senders.is_empty() {
        let here = at.key("senders");
        let senders = list(row.senders, |j, sender| -> Result<_, Refusal> {
            let node = table_node(table, sender.node, &here.index(j).key("node"))?;
            Ok(object([("node", node), ("id", number(sender.id)?)])?)
        })?;
        put(&mut entries, "senders", senders)?;
    }
    if !row.instance_key.is_empty() {
        let fields = list(row.instance_key, |_, field| -> Written<Json5Value> {
            let values = list(field.values, |_, value| match value {
                KeyValueRow::Number(n) => number(*n),
                KeyValueRow::Text(t) => text(t),
            })?;
            object([("field", text(field.field)?), ("values", values)])
        })?;
        put(&mut entries, "instance_key", fields)?;
    }
    if let Some(depth) = row.replay_depth {
        put(&mut entries, "replay_depth", number(depth)?)?;
    }
    if let Some(supervision) = row.supervision {
        let stated = object([
            ("factor", number(supervision.factor)?),
            ("awaited", Json5Value::Bool(supervision.awaited)),
        ])?;
        put(&mut entries, "supervision", stated)?;
    }
    if let Some(index) = row.segment_profile {
        let Some(profile) = table.segment_profiles.get(usize::from(index)) else {
            return Err(Refusal::new(
                RefusalKind::UnknownSegmentProfile,
                &at.key("segment_profile"),
                try_sentence!["the table has no segment profile ", index],
            ));
        };
        put(&mut entries, "segment_profile", text(profile.name)?)?;
    }
    Ok(Json5Value::Object(entries))
}

/// What the process's runtime lends the machines a catalog is read for, under the build's values:
/// the rows of `wz_session_core::process_limits::ProcessRows` of the same limits, as the door
/// that reads a catalog holds them, from the snapshot or through the extension interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LentRows {
    /// The messages one catalog declares (`MESSAGE_CATALOG_ENTRIES`).
    pub messages: usize,
    /// The sender slots one receiving judge keeps (`E2E_SENDER_SLOTS`).
    pub sender_slots: usize,
    /// The key fields one keyer names (`INSTANCE_KEY_FIELDS`).
    pub key_fields: usize,
    /// The instances one keyer tells apart (`INSTANCES_PER_MESSAGE`).
    pub instances: usize,
    /// The deepest replay one message states (`CATALOG_REPLAY_DEPTH_MAX`).
    pub replay_depth: usize,
}

impl LentRows {
    /// The rows `rows`, a process's, lend a catalog's machines.
    pub const fn of(rows: &wz_session_core::process_limits::ProcessRows) -> Self {
        Self {
            messages: rows.message_catalog_entries,
            sender_slots: rows.e2e_sender_slots(),
            key_fields: rows.instance_key_fields(),
            instances: rows.instances_per_message(),
            replay_depth: rows.catalog_replay_depth_max,
        }
    }
}

/// The bounds of a runtime that states nothing: what it lends at the build's values, read as
/// [`limits_lent`] reads them.
pub fn build_limits() -> Limits {
    limits_lent(LentRows::of(
        &wz_session_core::process_limits::ProcessRows::BUILD,
    ))
}

/// The bounds a catalog is read against: what the process's runtime lends (`lent`). A catalog is
/// read before any session holds its messages, so a message's replay depth is judged against the
/// process's `CATALOG_REPLAY_DEPTH_MAX`, and the replay cache made on a session judges it again
/// against that session's `REPLAY_DEPTH_MAX`.
pub fn limits_lent(lent: LentRows) -> Limits {
    Limits {
        messages: lent.messages,
        replay_depth_max: lent.replay_depth,
        sender_slots: lent.sender_slots,
        key_fields: lent.key_fields,
        instances: lent.instances,
    }
}
