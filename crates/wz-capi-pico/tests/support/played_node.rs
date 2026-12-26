// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A node the test plays for a client of the simulated world: it takes the client's dial
//! (`Answers::Bare`, `program_streams.rs`), answers its handshake as a zenoh peer does, holds
//! declarations of its own, tells the client of those its interests ask for, answers its queries,
//! and keeps what the client said. A build that cannot listen has no second session to dial, so the
//! other end is these bytes, written and read by hand from zenoh's layouts as `program_wire.rs` is,
//! and no codec of the library's stands on both ends of the link.
//!
//! Nothing here runs by itself: the node reads and answers in [`PlayedNode::play`], which the turns
//! of [`PlayedNode::until`] and [`PlayedNode::turns_for`] make between two steps of the client.
//!
//! A network message is a header `|Z|M|N|` over its id and its fields: a key is a scope and, under
//! `N`, a suffix; an extension is a header `|Z|ENC|M|ID|` and, by `ENC`, nothing, a zint or a
//! length and its bytes. A DECLARE carries the id of the interest it answers under `0x20`.
#![allow(dead_code)]

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::ffi::{CStr, CString};
use std::sync::Arc;

use wz_capi_pico::app_transport::zext_link_t;
use wz_capi_pico::{
    z_config_loan_mut, z_keyexpr_intersects, z_owned_config_t, z_view_keyexpr_from_str,
    z_view_keyexpr_loan, z_view_keyexpr_t, zp_config_insert, Z_CONFIG_CONNECT_KEY, Z_OK,
};

use crate::streams::{Answers, Handed, Streams};
use crate::wire::{
    batches, on_a_stream, past_zid, put_zint, zint, FLAG_ACK, FLAG_SIZE, MID, MID_FRAME, MID_INIT,
    MID_KEEP_ALIVE, MID_OPEN,
};
use crate::world::{Node, World};

/// The protocol version an INIT carries.
const VERSION: u8 = 0x09;
/// The node's zid, as its INIT writes it.
pub(crate) const ZID: [u8; 4] = [0xB0, 0xB1, 0xB2, 0xB3];
/// The lease the node states. It answers each KEEP_ALIVE of the client's with one, so a wait that
/// never ends is told by what it waited for and not by a link its lease ended.
const LEASE_MS: u64 = 60_000;

/// zenoh's network message ids, the low five bits of a header.
const INTEREST: u8 = 0x19;
const RESPONSE_FINAL: u8 = 0x1A;
const RESPONSE: u8 = 0x1B;
const REQUEST: u8 = 0x1C;
const PUSH: u8 = 0x1D;
const DECLARE: u8 = 0x1E;
/// A FRAME's `R` flag: the reliable channel.
const RELIABLE: u8 = 0x20;
/// Extensions follow.
const Z: u8 = 0x80;
/// The key's suffix follows its scope, and the scope is one of the sender's.
const NAMED: u8 = 0x20;
const SENDERS: u8 = 0x40;
/// A DECLARE that answers an interest names it.
const ANSWERS_INTEREST: u8 = 0x20;
/// An INTEREST that asks for what stands and for what comes.
const CURRENT: u8 = 0x20;
const FUTURE: u8 = 0x40;
/// An INTEREST held to a key, and one whose answer is one declaration on that key, whatever matches.
const RESTRICTED: u8 = 0x10;
const AGGREGATED: u8 = 0x80;
/// A DECLARE's bodies.
const D_KEYEXPR: u8 = 0x00;
const U_KEYEXPR: u8 = 0x01;
const D_FINAL: u8 = 0x1A;
/// The bodies of a PUSH, a REQUEST and a RESPONSE.
const PUT: u8 = 0x01;
const QUERY: u8 = 0x03;
const REPLY: u8 = 0x04;
const ERR: u8 = 0x05;

/// What an entity a side declares is. Its value is the id of the DECLARE's body that declares it;
/// the next one undeclares it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Subscriber = 0x02,
    Queryable = 0x04,
    Token = 0x06,
}

impl Kind {
    /// The kind a DECLARE's body `id` declares or undeclares.
    fn of(id: u8) -> Self {
        match id & !1 {
            0x02 => Self::Subscriber,
            0x04 => Self::Queryable,
            0x06 => Self::Token,
            other => panic!("no body of a DECLARE: {other:#04x}"),
        }
    }

    /// The bit of an INTEREST's options that asks for it.
    fn asked_by(self) -> u8 {
        match self {
            Self::Subscriber => 0x02,
            Self::Queryable => 0x04,
            Self::Token => 0x08,
        }
    }
}

/// What the client said, a message each.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Said {
    /// It published `payload` on `key`.
    Put { key: String, payload: String },
    /// It declared an entity.
    Declared { kind: Kind, key: String },
    /// It undeclared one it had declared.
    Undeclared { kind: Kind, key: String },
    /// It asked a query.
    Asked { key: String },
    /// It answered the node's query `rid`.
    Replied { rid: u64, payload: String },
    /// It ended the node's query `rid`.
    Ended { rid: u64 },
}

/// An interest of the client's that stands.
struct Interest {
    id: u64,
    options: u8,
    /// The key it is held to, where it is.
    key: Option<String>,
}

/// An entity a side declared.
#[derive(Clone)]
struct Declared {
    kind: Kind,
    id: u64,
    key: String,
}

/// The node, at the other end of the one link its client dials.
pub(crate) struct PlayedNode {
    streams: Arc<Streams>,
    /// The client, by its index among the sessions of the streams.
    client: usize,
    /// The client's link, once it dialled.
    link: Cell<Option<zext_link_t>>,
    /// Whether the node went away.
    left: Cell<bool>,
    /// How many batches of the client's the node read.
    read: Cell<usize>,
    /// The sequence number of the node's next frame.
    sn: Cell<u64>,
    /// The id of the next entity the node declares.
    next_id: Cell<u64>,
    /// What the node declared, still standing.
    held: RefCell<Vec<Declared>>,
    /// The keys the client gave an id, by it.
    keys: RefCell<BTreeMap<u64, String>>,
    /// What the client declared, still standing.
    clients: RefCell<Vec<Declared>>,
    /// The client's interests in what comes.
    interests: RefCell<Vec<Interest>>,
    said: RefCell<Vec<Said>>,
}

impl PlayedNode {
    /// A node that holds each of `held`, and a client of `world` opened from `config` that dialled
    /// it, its link up.
    ///
    /// # Safety
    /// `config` is an owned config, which the open consumes.
    pub(crate) unsafe fn with_a_client(
        world: &World,
        config: &mut z_owned_config_t,
        held: &[(Kind, &str)],
    ) -> (Self, Node) {
        let streams = Streams::new();
        let node = Self {
            client: streams.next_session(),
            streams,
            link: Cell::new(None),
            left: Cell::new(false),
            read: Cell::new(0),
            sn: Cell::new(0),
            next_id: Cell::new(1),
            held: RefCell::default(),
            keys: RefCell::default(),
            clients: RefCell::default(),
            interests: RefCell::default(),
            said: RefCell::default(),
        };
        for (kind, key) in held {
            node.declare(*kind, key);
        }
        node.streams
            .answer_dials(node.client, Streams::LOCATOR, Answers::Bare);
        node.streams.record_next();
        // SAFETY: as the caller promises; the locator is a C string.
        let session = unsafe {
            assert_eq!(
                zp_config_insert(
                    z_config_loan_mut(config),
                    Z_CONFIG_CONNECT_KEY,
                    Streams::LOCATOR.as_ptr()
                ),
                Z_OK
            );
            node.streams.carry(config);
            world.open(config).expect("the client opens")
        };
        node.until(world, "the client's link to come up", || {
            world.faces_up(&session) == 1
        });
        (node, session)
    }

    /// Turn `world`, the node playing its part before each turn, until `done` holds.
    pub(crate) fn until(&self, world: &World, what: &str, done: impl Fn() -> bool) {
        world.until(what, || {
            self.play();
            done()
        });
    }

    /// Turn `world` for `ms` of the program's time, the node playing its part before each turn and
    /// after the last.
    pub(crate) fn turns_for(&self, world: &World, ms: u64) {
        let end = world.now_ms() + ms;
        while world.now_ms() < end {
            self.play();
            world.turn();
        }
        self.play();
    }

    /// What the client said so far, in order.
    pub(crate) fn said(&self) -> Vec<Said> {
        self.said.borrow().clone()
    }

    /// Whether the client said `what`.
    pub(crate) fn heard(&self, what: &Said) -> bool {
        self.said.borrow().contains(what)
    }

    /// Whether an entity of the client's of `kind` stands that matches `key`.
    pub(crate) fn is_offered(&self, kind: Kind, key: &str) -> bool {
        let clients = self.clients.borrow();
        let mut of_kind = clients.iter().filter(|entity| entity.kind == kind);
        of_kind.any(|entity| intersects(&entity.key, key))
    }

    /// Declare an entity on `key`: the client is told of it where an interest of its asks.
    pub(crate) fn declare(&self, kind: Kind, key: &str) {
        let id = self.next_id.replace(self.next_id.get() + 1);
        let entity = Declared {
            kind,
            id,
            key: key.to_owned(),
        };
        if self.is_asked_for(&entity) {
            self.say(&declaration(kind, id, key, None));
        }
        self.held.borrow_mut().push(entity);
    }

    /// Undeclare the entity of `kind` the node holds on `key`.
    pub(crate) fn undeclare(&self, kind: Kind, key: &str) {
        let entity = {
            let mut held = self.held.borrow_mut();
            let at = held.iter().position(|e| e.kind == kind && e.key == key);
            held.remove(at.expect("an entity the node holds"))
        };
        if self.is_asked_for(&entity) {
            let mut message = vec![DECLARE, kind as u8 + 1];
            put_zint(&mut message, entity.id);
            self.say(&message);
        }
    }

    /// Publish `payload` on `key`.
    pub(crate) fn publish(&self, key: &str, payload: &str) {
        let mut message = vec![PUSH | NAMED | SENDERS];
        put_key(&mut message, key);
        put_put(&mut message, payload);
        self.say(&message);
    }

    /// Ask the client the query `rid` on `key`.
    pub(crate) fn ask(&self, rid: u64, key: &str) {
        let mut message = vec![REQUEST | NAMED | SENDERS];
        put_zint(&mut message, rid);
        put_key(&mut message, key);
        message.push(QUERY);
        self.say(&message);
    }

    /// The payloads the client answered the node's query `rid` with, in order.
    pub(crate) fn replies(&self, rid: u64) -> Vec<String> {
        let said = self.said.borrow();
        let replies = said.iter().filter_map(|said| match said {
            Said::Replied { rid: of, payload } if *of == rid => Some(payload.clone()),
            _ => None,
        });
        replies.collect()
    }

    /// The node goes away: its end of the link ends with nothing said, and it takes no dial again.
    pub(crate) fn leave(&self) {
        self.streams
            .answer_dials(self.client, Streams::LOCATOR, Answers::Refused);
        self.streams.end_bare(self.link.get().expect("a link"));
        self.left.set(true);
    }

    /// Read what the client sent since the last time, and answer it, unless the node left.
    fn play(&self) {
        if self.left.get() {
            return;
        }
        let mut sent = Vec::new();
        for (link, what) in self.streams.handed() {
            let Handed::Bytes(bytes) = what else { continue };
            assert_eq!(*self.link.get().get_or_insert(link), link, "one link");
            self.link.set(Some(link));
            sent.extend(bytes);
        }
        let batches = batches(&sent);
        for batch in &batches[self.read.replace(batches.len())..] {
            let mut read = Reader { batch, at: 0 };
            while read.at < batch.len() {
                self.take(&mut read);
            }
        }
    }

    /// Take the client's next message.
    fn take(&self, read: &mut Reader<'_>) {
        let header = read.byte();
        match header & MID {
            MID_INIT => {
                let init = read.rest();
                self.send(&init_ack(init));
            }
            MID_OPEN => {
                read.rest();
                let mut ack = vec![MID_OPEN | FLAG_ACK];
                put_zint(&mut ack, LEASE_MS);
                put_zint(&mut ack, self.sn.get());
                self.send(&ack);
            }
            MID_KEEP_ALIVE => {
                read.extensions(header);
                self.send(&[MID_KEEP_ALIVE]);
            }
            MID_FRAME => {
                read.zint();
                read.extensions(header);
            }
            INTEREST => self.take_interest(header, read),
            DECLARE => self.take_declare(header, read),
            PUSH => {
                let key = self.key(header, read);
                read.extensions(header);
                let payload = read.put();
                self.note(Said::Put { key, payload });
            }
            REQUEST => {
                let rid = read.zint();
                let key = self.key(header, read);
                read.extensions(header);
                read.query();
                self.note(Said::Asked { key: key.clone() });
                self.answer(rid, &key);
            }
            RESPONSE => {
                let rid = read.zint();
                self.key(header, read);
                read.extensions(header);
                let payload = read.reply();
                self.note(Said::Replied { rid, payload });
            }
            RESPONSE_FINAL => {
                let rid = read.zint();
                read.extensions(header);
                self.note(Said::Ended { rid });
            }
            other => panic!(
                "a message the node reads not: {other:#04x} at {} of {:02x?}",
                read.at - 1,
                read.batch
            ),
        }
    }

    /// Answer the client's query `rid` on `key`: a queryable of the node's that matches answers it
    /// with `listened`, and the query ends.
    fn answer(&self, rid: u64, key: &str) {
        let answers = {
            let held = self.held.borrow();
            let mut queryables = held.iter().filter(|e| e.kind == Kind::Queryable);
            queryables.any(|queryable| intersects(&queryable.key, key))
        };
        if answers {
            let mut message = vec![RESPONSE | NAMED | SENDERS];
            put_zint(&mut message, rid);
            put_key(&mut message, key);
            message.push(REPLY);
            put_put(&mut message, "listened");
            self.say(&message);
        }
        let mut message = vec![RESPONSE_FINAL];
        put_zint(&mut message, rid);
        self.say(&message);
    }

    /// An INTEREST of the client's: it is told of what stands, under the interest's id, and that
    /// this was all, and of what comes from here on, as it asks for either. One that asks for an
    /// aggregated answer is told of one entity on its own key where any that matches stands, as
    /// zenoh answers it (`zenoh/src/net/routing/hat/broker/interests.rs` @
    /// `insert_aggregated_resource(`).
    fn take_interest(&self, header: u8, read: &mut Reader<'_>) {
        let id = read.zint();
        let mode = header & (CURRENT | FUTURE);
        if mode == 0 {
            read.extensions(header);
            self.interests.borrow_mut().retain(|of| of.id != id);
            return;
        }
        let options = read.byte();
        let key = (options & RESTRICTED != 0).then(|| self.key(options, read));
        read.extensions(header);
        let interest = Interest { id, options, key };
        if mode & CURRENT != 0 {
            let held = self.held.borrow();
            let mut asked = held.iter().filter(|entity| interest.asks_for(entity));
            if let Some(key) = interest.aggregates() {
                if let Some(entity) = asked.next() {
                    let one = self.next_id.replace(self.next_id.get() + 1);
                    self.say(&declaration(entity.kind, one, key, Some(id)));
                }
            } else {
                for entity in asked {
                    self.say(&declaration(entity.kind, entity.id, &entity.key, Some(id)));
                }
            }
            let mut last = vec![DECLARE | ANSWERS_INTEREST];
            put_zint(&mut last, id);
            last.push(D_FINAL);
            self.say(&last);
        }
        if mode & FUTURE != 0 {
            self.interests.borrow_mut().push(interest);
        }
    }

    fn take_declare(&self, header: u8, read: &mut Reader<'_>) {
        if header & ANSWERS_INTEREST != 0 {
            read.zint();
        }
        read.extensions(header);
        let body = read.byte();
        match body & MID {
            D_FINAL => read.extensions(body),
            D_KEYEXPR => {
                let id = read.zint();
                let key = self.key(body, read);
                read.extensions(body);
                self.keys.borrow_mut().insert(id, key);
            }
            U_KEYEXPR => {
                let id = read.zint();
                read.extensions(body);
                self.keys.borrow_mut().remove(&id);
            }
            of if of & 1 == 0 => {
                let (kind, id) = (Kind::of(of), read.zint());
                let key = self.key(body, read);
                read.extensions(body);
                self.clients.borrow_mut().push(Declared {
                    kind,
                    id,
                    key: key.clone(),
                });
                self.note(Said::Declared { kind, key });
            }
            of => {
                let (kind, id) = (Kind::of(of), read.zint());
                read.extensions(body);
                let gone = {
                    let mut clients = self.clients.borrow_mut();
                    let at = clients.iter().position(|e| e.kind == kind && e.id == id);
                    clients.remove(at.expect("an entity the client declared"))
                };
                self.note(Said::Undeclared {
                    kind,
                    key: gone.key,
                });
            }
        }
    }

    /// The key a message of the client's names under `flags`, whole.
    fn key(&self, flags: u8, read: &mut Reader<'_>) -> String {
        let scope = read.zint();
        let mut key = match scope {
            0 => String::new(),
            of => self.keys.borrow()[&of].clone(),
        };
        if flags & NAMED != 0 {
            key.push_str(&read.text());
        }
        key
    }

    fn note(&self, what: Said) {
        self.said.borrow_mut().push(what);
    }

    /// Whether an interest of the client's in what comes asks for `entity`, which comes or goes. No
    /// test moves what an aggregated answer stands for, so the node says so and not a wrong answer.
    fn is_asked_for(&self, entity: &Declared) -> bool {
        let interests = self.interests.borrow();
        let mut asking = interests.iter().filter(|of| of.asks_for(entity)).peekable();
        let asked = asking.peek().is_some();
        assert!(
            asking.all(|interest| interest.aggregates().is_none()),
            "an aggregated answer the node does not keep up: {:?} on {}",
            entity.kind,
            entity.key
        );
        asked
    }

    /// Send the network message `message` in a reliable frame of its own.
    fn say(&self, message: &[u8]) {
        let mut frame = vec![MID_FRAME | RELIABLE];
        put_zint(&mut frame, self.sn.replace(self.sn.get() + 1));
        frame.extend_from_slice(message);
        self.send(&frame);
    }

    fn send(&self, batch: &[u8]) {
        let link = self.link.get().expect("the client dialled");
        self.streams.send_bare(link, &on_a_stream(batch));
    }
}

impl Interest {
    fn asks_for(&self, entity: &Declared) -> bool {
        let key = self.key.as_deref();
        self.options & entity.kind.asked_by() != 0
            && key.is_none_or(|key| intersects(key, &entity.key))
    }

    /// The key it asks one answer on, where it asks for an aggregated one.
    fn aggregates(&self) -> Option<&str> {
        let key = self.key.as_deref();
        key.filter(|_| self.options & AGGREGATED != 0)
    }
}

/// A batch of the client's, read from its start on.
struct Reader<'a> {
    batch: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn byte(&mut self) -> u8 {
        self.at += 1;
        self.batch[self.at - 1]
    }

    fn zint(&mut self) -> u64 {
        zint(self.batch, &mut self.at)
    }

    /// The bytes behind a length.
    fn bytes(&mut self) -> &'a [u8] {
        let len = usize::try_from(self.zint()).expect("a length");
        self.at += len;
        &self.batch[self.at - len..self.at]
    }

    fn text(&mut self) -> String {
        String::from_utf8(self.bytes().to_vec()).expect("text")
    }

    /// The whole batch, read to its end: a message of the handshake is a batch's only one.
    fn rest(&mut self) -> &'a [u8] {
        self.at = self.batch.len();
        self.batch
    }

    /// Read past the extensions `header` announces.
    fn extensions(&mut self, header: u8) {
        let mut more = header & Z != 0;
        while more {
            let extension = self.byte();
            match extension & 0x60 {
                0x00 => {}
                0x20 => {
                    self.zint();
                }
                0x40 => {
                    self.bytes();
                }
                other => panic!("an extension's encoding: {other:#04x}"),
            }
            more = extension & Z != 0;
        }
    }

    /// The payload of a PUT.
    fn put(&mut self) -> String {
        let header = self.byte();
        assert_eq!(header & MID, PUT, "a PUT: {:02x?}", self.batch);
        if header & 0x20 != 0 {
            // A timestamp: its time and the zid of who made it.
            self.zint();
            self.bytes();
        }
        if header & 0x40 != 0 {
            self.encoding();
        }
        self.extensions(header);
        self.text()
    }

    /// Read past an encoding: its id, whose low bit tells of a schema.
    fn encoding(&mut self) {
        if self.zint() & 1 != 0 {
            self.bytes();
        }
    }

    /// Read past a QUERY: its consolidation, its parameters.
    fn query(&mut self) {
        let header = self.byte();
        assert_eq!(header & MID, QUERY, "a QUERY: {:02x?}", self.batch);
        if header & 0x20 != 0 {
            self.byte();
        }
        if header & 0x40 != 0 {
            self.bytes();
        }
        self.extensions(header);
    }

    /// The payload of a REPLY, `err` for an error's.
    fn reply(&mut self) -> String {
        let header = self.byte();
        if header & MID == ERR {
            if header & 0x40 != 0 {
                self.encoding();
            }
            self.extensions(header);
            self.bytes();
            return "err".to_owned();
        }
        assert_eq!(header & MID, REPLY, "a REPLY: {:02x?}", self.batch);
        if header & 0x20 != 0 {
            self.byte();
        }
        self.extensions(header);
        self.put()
    }
}

/// The InitAck that answers `init`: a peer that takes the sizes it states.
fn init_ack(init: &[u8]) -> Vec<u8> {
    let sized = init[0] & FLAG_SIZE;
    let len = u8::try_from(ZID.len()).expect("a zid");
    // The zid's length less one in the high nibble, whatami peer in the low bits.
    let mut ack = vec![
        MID_INIT | FLAG_ACK | sized,
        VERSION,
        ((len - 1) << 4) | 0x01,
    ];
    ack.extend_from_slice(&ZID);
    if sized != 0 {
        let at = past_zid(init);
        ack.extend_from_slice(&init[at..at + 3]);
    }
    let cookie = [0x5A];
    put_zint(&mut ack, cookie.len() as u64);
    ack.extend_from_slice(&cookie);
    ack
}

/// The DECLARE of the entity `id` of `kind` on `key`, in answer to the interest `of` where there is
/// one.
fn declaration(kind: Kind, id: u64, key: &str, of: Option<u64>) -> Vec<u8> {
    let mut message = vec![DECLARE];
    if let Some(interest) = of {
        message[0] |= ANSWERS_INTEREST;
        put_zint(&mut message, interest);
    }
    message.push(kind as u8 | NAMED | SENDERS);
    put_zint(&mut message, id);
    put_key(&mut message, key);
    message
}

/// A key in full: no scope, its length and its text.
fn put_key(message: &mut Vec<u8>, key: &str) {
    message.push(0);
    put_zint(message, key.len() as u64);
    message.extend_from_slice(key.as_bytes());
}

/// A PUT of `payload` and nothing beside it.
fn put_put(message: &mut Vec<u8>, payload: &str) {
    message.push(PUT);
    put_zint(message, payload.len() as u64);
    message.extend_from_slice(payload.as_bytes());
}

/// Whether some key is one of both.
fn intersects(one: &str, other: &str) -> bool {
    let (one, other) = (CString::new(one), CString::new(other));
    let (one, other) = (one.expect("a key"), other.expect("a key"));
    let view = |key: &CStr| {
        // SAFETY: a zeroed view is the gravestone, which the door overwrites, over a text that
        // outlives it.
        unsafe {
            let mut view: z_view_keyexpr_t = std::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
            view
        }
    };
    let (one, other) = (view(&one), view(&other));
    // SAFETY: two views of this frame.
    unsafe { z_keyexpr_intersects(z_view_keyexpr_loan(&one), z_view_keyexpr_loan(&other)) }
}
