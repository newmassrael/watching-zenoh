// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A made router its clients dial, over the made implementation that writes its messages; and a made
//! peer they dial, which routes nothing and keeps each of its links.

use super::*;

const LINKS: [&str; 4] = ["lt1", "lt2", "lt3", "lt4"];
const CONTROLS: [&str; 4] = ["ac_lt1", "ac_lt2", "ac_lt3", "ac_lt4"];
const COOKIE_GIVEN: [u8; COOKIE] = [7; COOKIE];
/// The id of the Requests it sends on, which is not the requester's.
const OWN_REQUEST: u8 = 9;
/// The target of a Request that says none.
const BEST_MATCHING: u8 = 0;
/// The kinds of declarations, each without its flags; the undeclaration's is the next number.
const SUBSCRIBER: u8 = 0x02;
const QUERYABLE: u8 = 0x04;
const TOKEN: u8 = 0x06;
/// The options of the Interests of the cases, each restricted to a key expression written whole.
const ASKS_SUBSCRIBERS: u8 = 0x32;
const ASKS_QUERYABLES: u8 = 0x34;
const ASKS_QUERYABLES_AND_TOKENS: u8 = 0x3c;
/// The queryable info: its header, the bit that says the queryable is complete, and where its distance
/// begins.
const INFO: u8 = 0x21;
const COMPLETE: u64 = 1;
const DISTANCE_AT: u32 = 8;
/// A quarter of the ten seconds its lease has.
const KEEPS_EVERY: Instant = 2_500_000;

/// What one client declared.
#[derive(Clone, Default)]
struct Face {
    /// Its client ended the establishment.
    open: bool,
    /// What it holds of the session is a peer's, and not a client's.
    is_peer: bool,
    /// The kind and the id of each declaration of another face it told this one of.
    told: Vec<(u8, u8)>,
    /// The id and the key expression of each subscriber.
    subscribed: Vec<(u8, String)>,
    /// The id and the key expression of each queryable, and the info it declared it with.
    queryables: Vec<(u8, String, u64)>,
    /// The id and the key expression of each liveliness token.
    tokens: Vec<(u8, String)>,
    /// The id, the key expression and the options of each Interest.
    asked: Vec<(u8, String, u8)>,
    /// When it sends its next KeepAlive on the link.
    keeps: Option<Instant>,
    /// The lease its client stated.
    lease: Instant,
    /// When that lease runs out where nothing more comes on the link.
    expires: Option<Instant>,
}

impl Face {
    /// The id, the key expression and the info of each declaration of `kind` its client made: 0 where
    /// it is not of a queryable, which alone has one.
    fn declared(&self, kind: u8) -> Vec<(u8, String, u64)> {
        let plain = |of: &[(u8, String)]| {
            let of = of.iter();
            of.map(|(id, key)| (*id, key.clone(), 0)).collect()
        };
        match kind {
            SUBSCRIBER => plain(&self.subscribed),
            TOKEN => plain(&self.tokens),
            _ => self.queryables.clone(),
        }
    }
}

pub(super) struct Router {
    /// Its upper tester, and what writes its messages.
    writer: Implementation,
    faces: [Face; 4],
    /// The face that sent the last Request, and its id there.
    asker: (usize, u8),
    /// How many faces have the Request to end.
    owing: usize,
    /// The face it took last.
    last: usize,
    /// The role its InitAck states: 0 a router's, 1 a peer's.
    role: u8,
}

/// Whether one key is in both sets, of key expressions with no `$*`.
fn intersect(one: &str, other: &str) -> bool {
    fn meet(one: &[&str], other: &[&str]) -> bool {
        match (one, other) {
            ([], []) => true,
            (["**", rest @ ..], _) => {
                meet(rest, other) || (!other.is_empty() && meet(one, &other[1..]))
            }
            (_, ["**", ..]) => meet(other, one),
            ([a, one @ ..], [b, other @ ..]) => {
                (a == b || *a == "*" || *b == "*") && meet(one, other)
            }
            _ => false,
        }
    }
    meet(&chunks(one), &chunks(other))
}

/// Whether every key of `part` is in `whole`, of key expressions with no `$*`.
fn includes(whole: &str, part: &str) -> bool {
    fn holds(whole: &[&str], part: &[&str]) -> bool {
        match (whole, part) {
            ([], []) => true,
            (["**", rest @ ..], _) => {
                holds(rest, part) || (!part.is_empty() && holds(whole, &part[1..]))
            }
            ([a, whole @ ..], [b, part @ ..]) => {
                (a == b || (*a == "*" && *b != "**")) && holds(whole, part)
            }
            _ => false,
        }
    }
    holds(&chunks(whole), &chunks(part))
}

fn chunks(key: &str) -> Vec<&str> {
    key.split('/').collect()
}

/// The key expression written whole at the start of `octets`, and what follows it.
fn whole(octets: &[u8]) -> (String, &[u8]) {
    assert_eq!(octets[0], 0, "a key expression after no declared one");
    let (key, rest) = octets[2..].split_at(usize::from(octets[1]));
    (String::from_utf8(key.to_vec()).unwrap(), rest)
}

/// The queryables `each`, those on one key expression as one: complete where one of them is, at the
/// smallest distance of those that are as complete as it.
fn as_one(each: Vec<(u8, String, u64)>, fault: Fault) -> Vec<(u8, String, u64)> {
    let mut ones: Vec<(u8, String, u64)> = Vec::new();
    for (id, key, info) in each {
        let Some((.., held)) = ones.iter_mut().find(|(_, of, _)| *of == key) else {
            ones.push((id, key, info));
            continue;
        };
        let nearest = (*held >> DISTANCE_AT).min(info >> DISTANCE_AT);
        *held = match (*held & COMPLETE, info & COMPLETE) {
            _ if fault == Fault::TakesNearestPartial => {
                nearest << DISTANCE_AT | (*held | info) & COMPLETE
            }
            (0, 1) => info,
            (1, 0) => *held,
            _ => (*held).min(info),
        };
    }
    ones
}

/// The integer `value` as the wire writes one of any length.
fn written(mut value: u64) -> Vec<u8> {
    let mut octets = Vec::new();
    while value > 0x7f {
        octets.push(value as u8 | 0x80);
        value >>= 7;
    }
    octets.push(value as u8);
    octets
}

impl Router {
    pub(super) fn above(writer: Implementation) -> Self {
        Router {
            writer,
            faces: Default::default(),
            asker: (0, 0),
            owing: 0,
            last: 0,
            role: 0,
        }
    }

    pub(super) fn peer_above(writer: Implementation) -> Self {
        Router {
            role: 1,
            ..Self::above(writer)
        }
    }

    /// Sends on the face `on` what keeps its link, and says when it next does.
    fn keeps(&mut self, on: usize, now: Instant) {
        self.faces[on].keeps = Some(now + KEEPS_EVERY);
        self.writer.link = LINKS[on];
        match self.writer.fault {
            Fault::KeepsNothing => {}
            Fault::KeepsOneLink if on != self.last => {}
            // The final Interest of an id nothing has.
            Fault::KeepsByFrames => self.writer.frames(now, &[0x19, 1]),
            _ => self.writer.puts(now, &[0x04]),
        }
    }

    /// Sends on the face `to` the message of `head`, the key expression `key` and `rest`.
    fn sends(&mut self, to: usize, now: Instant, head: &[u8], key: &str, rest: &[u8]) {
        self.writer.link = LINKS[to];
        let (flags, key) = self.writer.names(now, key);
        let message = [&[head[0] | flags], &head[1..], &key, rest].concat();
        self.writer.frames(now, &message);
    }

    fn ends(&mut self, to: usize, now: Instant, request: u8) {
        self.writer.link = LINKS[to];
        self.writer.frames(now, &[0x1a, request]);
    }

    /// The end of a message with a payload, as it sends it on.
    fn body(&self, body: &[u8]) -> Vec<u8> {
        let mut body = body.to_vec();
        if self.writer.fault == Fault::SendsOther {
            *body.last_mut().unwrap() ^= 1;
        }
        body
    }

    fn receives(&mut self, from: usize, message: &[u8], now: Instant) {
        const INIT_SYN: u8 = 0xc1;
        const OPEN_SYN: u8 = 0x02;
        const OPEN_SYN_IN_SECONDS: u8 = 0x42;
        const FRAME: u8 = 0x25;
        /// A Close of the link it comes on alone, which is the one link the session has.
        const CLOSE_LINK: u8 = 0x03;
        const CLOSE_SESSION: u8 = 0x23;
        self.writer.link = LINKS[from];
        let face = &mut self.faces[from];
        face.expires = face.expires.map(|_| now + face.lease);
        match message[0] {
            INIT_SYN if self.writer.fault == Fault::Silent => {}
            INIT_SYN => {
                let client: [&[u8; 8]; 4] = [b"client-1", b"client-2", b"client-3", b"client-4"];
                assert_eq!(message[1], 9);
                match message[2] {
                    0x72 => assert_eq!(message[3..11], client[from][..]),
                    0x71 => assert_eq!(message[3..11], b"a-peer-1"[..]),
                    other => panic!("{other} is the role of no lower tester here"),
                }
                self.faces[from].is_peer = message[2] == 0x71;
                self.writer.peer_takes = usize::from(u16::from_le_bytes([SIZES[1], SIZES[2]]));
                let ack: [&[u8]; 5] = [
                    &[0x61, 9, 0x30 | self.role],
                    &ZID,
                    &SIZES,
                    &[COOKIE as u8],
                    &COOKIE_GIVEN,
                ];
                self.writer.puts(now, &ack.concat());
            }
            OPEN_SYN | OPEN_SYN_IN_SECONDS => {
                let (lease, rest) = self.writer.lease_stated(message);
                assert_eq!(rest[2..], COOKIE_GIVEN);
                self.writer.puts(now, &[0x62, 0x0a, 0x05]);
                self.faces[from].open = true;
                self.faces[from].lease = lease;
                self.faces[from].expires = Some(now + lease);
                if self.role == 1 {
                    self.faces[from].keeps = Some(now + KEEPS_EVERY);
                    self.last = from;
                }
            }
            FRAME => self.routes(from, &message[2..], now),
            CLOSE_LINK | CLOSE_SESSION if self.writer.fault == Fault::KeepsSession => {}
            CLOSE_LINK | CLOSE_SESSION => {
                let gone = std::mem::take(&mut self.faces[from]);
                self.tells_later(from, &gone, now);
            }
            other => panic!("{other} is not sent to a router"),
        }
    }

    /// Takes one network message of the face `from`.
    fn routes(&mut self, from: usize, message: &[u8], now: Instant) {
        const DECLARE: u8 = 0x1e;
        const INTEREST: u8 = 0x79;
        const INTEREST_FINAL: u8 = 0x19;
        const PUSH: u8 = 0x3d;
        const REQUEST: u8 = 0x3c;
        const REQUEST_TO: u8 = REQUEST | EXTENDED;
        const RESPONSE: u8 = 0x3b;
        const RESPONSE_FINAL: u8 = 0x1a;
        let fault = self.writer.fault;
        let others = (0..LINKS.len()).filter(|to| *to != from && self.faces[*to].open);
        let others: Vec<usize> = others.collect();
        match message[0] {
            DECLARE => {
                let before = self.faces[from].clone();
                let mut next = self.takes_declaration(from, &message[1..]);
                while let [DECLARE, declaration @ ..] = next {
                    next = self.takes_declaration(from, declaration);
                }
                assert_eq!(next, [], "a Frame of declarations alone");
                self.tells_later(from, &before, now);
            }
            INTEREST if fault == Fault::AnswersNoInterest => {}
            INTEREST => {
                let (key, rest) = whole(&message[3..]);
                assert_eq!(rest, []);
                let asked = (message[1], key.clone(), message[2]);
                self.faces[from].asked.push(asked);
                let kinds: &[u8] = match message[2] {
                    ASKS_SUBSCRIBERS => &[SUBSCRIBER],
                    ASKS_QUERYABLES => &[QUERYABLE],
                    ASKS_QUERYABLES_AND_TOKENS if fault == Fault::AnswersFirstKind => &[QUERYABLE],
                    ASKS_QUERYABLES_AND_TOKENS => &[QUERYABLE, TOKEN],
                    other => panic!("{other} is no Interest's options of the cases"),
                };
                let told = match fault {
                    Fault::SendsNothing => Vec::new(),
                    Fault::EchoesOwn => (0..LINKS.len()).collect(),
                    _ => others,
                };
                for kind in kinds {
                    let each = told.iter().flat_map(|of| self.faces[*of].declared(*kind));
                    let mut each: Vec<_> = each.filter(|(_, of, _)| intersect(of, &key)).collect();
                    if *kind == QUERYABLE && fault != Fault::DeclaresEach {
                        each = as_one(each, fault);
                    }
                    for (id, of, info) in each {
                        let head = [0x3e, message[1], *kind, id];
                        self.declares(from, now, &head, &of, info);
                    }
                }
                self.writer.link = LINKS[from];
                self.writer.frames(now, &[0x3e, message[1], 0x1a]);
            }
            INTEREST_FINAL => {
                assert_eq!(message.len(), 2, "the Interest alone");
                let face = &mut self.faces[from];
                if fault != Fault::KeepsInterest {
                    face.asked.retain(|(id, ..)| *id != message[1]);
                }
                // No case has more than one Interest that brought its peer a declaration.
                if face.is_peer && ![Fault::KeepsInterest, Fault::UndeclaresToPeer].contains(&fault)
                {
                    face.told.clear();
                }
            }
            PUSH => {
                let (key, body) = whole(&message[1..]);
                let body = self.body(body);
                let matches = |to: &usize| {
                    let mut subscribed = self.faces[*to].subscribed.iter();
                    subscribed.any(|(_, of)| intersect(of, &key))
                };
                let mut to: Vec<usize> = match fault {
                    Fault::SendsNothing => Vec::new(),
                    Fault::RoutesUnmatched => others,
                    _ => others.into_iter().filter(matches).collect(),
                };
                match fault {
                    Fault::RoutesBack => to.push(from),
                    Fault::RoutesToOne => to.truncate(1),
                    Fault::RoutesTwice => to.extend(to.clone()),
                    Fault::RoutesTwiceToLast => to.extend(to.last().copied()),
                    Fault::RoutesFirstFaceAlone if from != 0 => to.clear(),
                    Fault::RoutesNoPush => to.clear(),
                    _ => {}
                }
                for to in to {
                    self.sends(to, now, &[0x1d], &key, &body);
                }
            }
            REQUEST | REQUEST_TO => {
                let (key, rest) = whole(&message[2..]);
                let target = match rest {
                    [0x34, target @ (1 | 2), 0x03] => *target,
                    [0x03] => BEST_MATCHING,
                    _ => panic!("{rest:?} is no Query of a target a case says"),
                };
                self.asker = (from, message[1]);
                let matches = |to: &usize| {
                    let mut queryables = self.faces[*to].queryables.iter();
                    queryables.any(|(_, of, info)| match target {
                        2 if fault == Fault::TakesPartial => {
                            info & COMPLETE != 0 && intersect(of, &key)
                        }
                        2 if fault == Fault::TakesIncomplete => includes(of, &key),
                        // No case has it take a queryable that is not complete for the best.
                        2 | BEST_MATCHING => info & COMPLETE != 0 && includes(of, &key),
                        _ => intersect(of, &key),
                    })
                };
                let mut to: Vec<usize> = others.into_iter().filter(matches).collect();
                match fault {
                    Fault::SendsNothing => to.clear(),
                    Fault::RoutesToOne => to.truncate(1),
                    Fault::SendsBestToAll => {}
                    _ if target == BEST_MATCHING => to.truncate(1),
                    _ => {}
                }
                self.owing = to.len();
                let last = to.last().copied().filter(|_| to.len() > 1);
                for to in to {
                    let renamed = fault == Fault::RenamesToLast && Some(to) == last;
                    let key = if renamed {
                        format!("{key}x")
                    } else {
                        key.clone()
                    };
                    self.sends(to, now, &[0x1c, OWN_REQUEST], &key, &[0x03]);
                }
                if fault == Fault::EndsFirst {
                    self.ends(from, now, message[1]);
                }
            }
            RESPONSE => {
                assert_eq!(message[1], OWN_REQUEST);
                let (key, body) = whole(&message[2..]);
                let body = self.body(body);
                let (to, request) = self.asker;
                let request = match fault {
                    Fault::AnswersOtherId => OWN_REQUEST,
                    _ => request,
                };
                if fault == Fault::RoutesNoResponse {
                    return;
                }
                for _ in 0..1 + usize::from(fault == Fault::AnswersTwice) {
                    self.sends(to, now, &[0x1b, request], &key, &body);
                }
            }
            RESPONSE_FINAL => {
                assert_eq!(message[1], OWN_REQUEST);
                self.owing -= 1;
                let times = match fault {
                    Fault::NeverEnds | Fault::EndsFirst => 0,
                    Fault::EndsAtOne => 1,
                    _ if self.owing > 0 => 0,
                    Fault::EndsTwice => 2,
                    _ => 1,
                };
                let (to, request) = self.asker;
                for _ in 0..times {
                    self.ends(to, now, request);
                }
            }
            other => panic!("{other} is no message of the cases"),
        }
    }

    /// Sends on the face `to` the declaration of `head`, whose last two bytes are its kind and its id, on
    /// `key`, with the queryable info `info` where it says anything.
    fn declares(&mut self, to: usize, now: Instant, head: &[u8], key: &str, info: u64) {
        self.writer.link = LINKS[to];
        self.faces[to]
            .told
            .push((head[head.len() - 2], head[head.len() - 1]));
        let (flags, key) = self.writer.names(now, key);
        let info = match self.writer.fault {
            _ if info == 0 => 0,
            Fault::AddsHop => info + (1 << DISTANCE_AT),
            Fault::LeavesComplete => info & !COMPLETE,
            Fault::LeavesDistance => info & COMPLETE,
            _ => info,
        };
        let mut message = [head, &key].concat();
        message[head.len() - 2] |= flags;
        if info != 0 {
            message[head.len() - 2] |= EXTENDED;
            message.push(INFO);
            message.extend(written(info));
        }
        self.writer.frames(now, &message);
    }

    /// Tells the other faces, by the Interests they sent, how what the face `from` declares differs
    /// from what it declared `before`.
    fn tells_later(&mut self, from: usize, before: &Face, now: Instant) {
        let fault = self.writer.fault;
        if [Fault::TellsNothingLater, Fault::SendsNothing].contains(&fault) {
            return;
        }
        for (kind, option) in [(SUBSCRIBER, 0x02), (QUERYABLE, 0x04), (TOKEN, 0x08)] {
            let leaves = match fault {
                Fault::UndeclaresUnsaid => true,
                Fault::LeavesQueryable => kind == QUERYABLE,
                Fault::LeavesToken => kind == TOKEN,
                _ => false,
            };
            let (before, after) = (before.declared(kind), self.faces[from].declared(kind));
            for to in (0..LINKS.len()).filter(|to| *to != from) {
                let mut asked = self.faces[to].asked.clone();
                asked.retain(|(_, _, options)| options & option != 0);
                let asks = |of: &str| asked.iter().find(|(_, key, _)| intersect(of, key));
                for (id, key, info) in after.iter().filter(|of| !before.contains(of)) {
                    match asks(key) {
                        None => {}
                        Some((interest, ..)) if fault == Fault::TellsLaterUnderId => {
                            self.declares(to, now, &[0x3e, *interest, kind, *id], key, *info);
                        }
                        Some(_) => self.declares(to, now, &[0x1e, kind, *id], key, *info),
                    }
                }
                for (id, ..) in before.iter().filter(|of| !after.contains(of)) {
                    let told = &mut self.faces[to].told;
                    let Some(at) = told.iter().position(|of| *of == (kind, *id)) else {
                        continue;
                    };
                    told.remove(at);
                    if leaves {
                        continue;
                    }
                    let id = id + u8::from(fault == Fault::UndeclaresOther);
                    self.writer.link = LINKS[to];
                    self.writer.frames(now, &[0x1e, kind + 1, id]);
                }
            }
        }
    }

    /// Ends the session of the face `from`, whose client said nothing for the lease it stated.
    fn expires(&mut self, from: usize, now: Instant) {
        if self.writer.fault == Fault::OutlivesLease {
            self.faces[from].expires = None;
            return;
        }
        self.writer.says(CONTROLS[from], now, Vec::new());
        self.loses(from, now);
    }

    /// The link of the face `from` ended with no Close, and the session it was alone in with it.
    fn loses(&mut self, from: usize, now: Instant) {
        let gone = std::mem::take(&mut self.faces[from]);
        if self.writer.fault != Fault::EndsByCloseAlone {
            self.tells_later(from, &gone, now);
        }
    }

    /// Takes the declaration of a subscriber, a token, or a queryable that has its info, of the face `from`, or the undeclaration of a subscriber. What follows it in its
    /// Frame.
    fn takes_declaration<'a>(&mut self, from: usize, declaration: &'a [u8]) -> &'a [u8] {
        const SUBSCRIBER_WHOLE: u8 = SUBSCRIBER | 0x20;
        const QUERYABLE_WHOLE: u8 = QUERYABLE | 0xa0;
        const TOKEN_WHOLE: u8 = TOKEN | 0x20;
        const UNDECLARED: u8 = 0x03;
        const UNDECLARED_WITH_KEY: u8 = 0x83;
        let (id, subscribed) = (declaration[1], &mut self.faces[from].subscribed);
        match declaration[0] {
            UNDECLARED | UNDECLARED_WITH_KEY if self.writer.fault == Fault::KeepsUndeclared => {}
            UNDECLARED if self.writer.fault == Fault::NeedsUndeclaredKey => {}
            UNDECLARED => subscribed.retain(|(of, _)| *of != id),
            UNDECLARED_WITH_KEY => {
                // The flag N, no scope and the text.
                let [0x5f, length, 0x01, 0, key @ ..] = &declaration[2..] else {
                    panic!("{declaration:?} has no wire expression written whole");
                };
                assert_eq!(usize::from(*length), key.len() + 2);
                subscribed.retain(|(of, held)| *of != id || held.as_bytes() != key);
            }
            SUBSCRIBER_WHOLE => {
                let (key, rest) = whole(&declaration[2..]);
                subscribed.push((id, key));
                return rest;
            }
            TOKEN_WHOLE => {
                let (key, rest) = whole(&declaration[2..]);
                self.faces[from].tokens.push((id, key));
                return rest;
            }
            QUERYABLE_WHOLE => {
                let (key, rest) = whole(&declaration[2..]);
                let info = rest.strip_prefix(&[INFO]);
                let (info, rest) = read_number(info.expect("a queryable's info"));
                self.faces[from].queryables.push((id, key, info));
                return rest;
            }
            other => panic!("{other} is no declaration of the cases"),
        }
        &[]
    }
}

impl SystemAdapter for Router {
    fn start(&mut self) -> Result<RunsOn, TestSystemFailure> {
        self.writer.start()
    }

    fn send(
        &mut self,
        system_port: &str,
        crossing: &Crossing,
        now: Instant,
    ) -> Result<(), TestSystemFailure> {
        let of = |ports: [&str; 4]| ports.iter().position(|port| *port == system_port);
        if let Some(from) = of(CONTROLS) {
            let Crossing::Value(message) = crossing else {
                panic!("a message of a control port crosses as its value");
            };
            let asked = (control::control(system_port.to_string()).asked_of)(message);
            assert_eq!(
                asked,
                Some(Asked::Close),
                "what a case asks of a router's link"
            );
            self.loses(from, now);
            return Ok(());
        }
        let Some(from) = of(LINKS) else {
            return self.writer.send(system_port, crossing, now);
        };
        let Crossing::Octets { octets, .. } = crossing else {
            panic!("a message of a codec crosses as its octets");
        };
        self.receives(from, &octets[2..], now);
        Ok(())
    }

    fn next_input(&mut self, until: Option<Instant>) -> Result<Option<Instant>, TestSystemFailure> {
        let faces = self.faces.iter();
        let due = faces.flat_map(|face| [face.keeps, face.expires]).flatten();
        Ok(due.chain(self.writer.next_input(until)?).min())
    }

    fn take_inputs_due(
        &mut self,
        now: Instant,
    ) -> Result<Vec<(String, Crossing)>, TestSystemFailure> {
        for on in 0..LINKS.len() {
            if self.faces[on].keeps.is_some_and(|at| at <= now) {
                self.keeps(on, now);
            }
            if self.faces[on].expires.is_some_and(|at| at <= now) {
                self.expires(on, now);
            }
        }
        self.writer.take_inputs_due(now)
    }

    fn close(self: Box<Self>) -> Result<(), TestSystemFailure> {
        Ok(())
    }
}
