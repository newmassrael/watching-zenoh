// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A made router two clients dial, over the made implementation that writes its messages; and a made
//! peer they dial, which routes nothing and keeps each of its links.

use super::*;

const LINKS: [&str; 4] = ["lt1", "lt2", "lt3", "lt4"];
const COOKIE_GIVEN: [u8; COOKIE] = [7; COOKIE];
/// The id of the Requests it sends on, which is not the requester's.
const OWN_REQUEST: u8 = 9;
/// A quarter of the ten seconds its lease has.
const KEEPS_EVERY: Instant = 2_500_000;

/// What one client declared, and the id of the Request it waits on.
#[derive(Default)]
struct Face {
    /// The id and the key expression of each subscriber.
    subscribed: Vec<(u8, String)>,
    queryable: Option<String>,
    request: u8,
    /// When it sends its next KeepAlive on the link.
    keeps: Option<Instant>,
}

pub(super) struct Router {
    /// Its upper tester, and what writes its messages.
    writer: Implementation,
    faces: [Face; 4],
    /// The face it took last.
    last: usize,
    /// The role its InitAck states: 0 a router's, 1 a peer's.
    role: u8,
}

/// Whether `key` is below the `x` of a declared `x/*`.
fn below(declared: &str, key: &str) -> bool {
    let before = declared.strip_suffix('*');
    before.is_some_and(|before| key.starts_with(before))
}

/// The key expression written whole at the start of `octets`, and what follows it.
fn whole(octets: &[u8]) -> (String, &[u8]) {
    assert_eq!(octets[0], 0, "a key expression after no declared one");
    let (key, rest) = octets[2..].split_at(usize::from(octets[1]));
    (String::from_utf8(key.to_vec()).unwrap(), rest)
}

impl Router {
    pub(super) fn above(writer: Implementation) -> Self {
        Router {
            writer,
            faces: Default::default(),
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
        const OPEN_SYN: u8 = 0x42;
        const FRAME: u8 = 0x25;
        self.writer.link = LINKS[from];
        match message[0] {
            INIT_SYN if self.writer.fault == Fault::Silent => {}
            INIT_SYN => {
                let client: [&[u8; 8]; 4] = [b"client-1", b"client-2", b"client-3", b"client-4"];
                assert_eq!(message[1..3], [9, 0x72], "a client's");
                assert_eq!(message[3..11], client[from][..]);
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
            OPEN_SYN => {
                assert_eq!(message[4..], COOKIE_GIVEN);
                self.writer.puts(now, &[0x62, 0x0a, 0x05]);
                if self.role == 1 {
                    self.faces[from].keeps = Some(now + KEEPS_EVERY);
                    self.last = from;
                }
            }
            FRAME => self.routes(from, &message[2..], now),
            other => panic!("{other} is not sent to a router"),
        }
    }

    /// Takes one network message of the face `from`.
    fn routes(&mut self, from: usize, message: &[u8], now: Instant) {
        const DECLARE: u8 = 0x1e;
        const INTEREST: u8 = 0x79;
        const PUSH: u8 = 0x3d;
        const REQUEST: u8 = 0xbc;
        const RESPONSE: u8 = 0x3b;
        const RESPONSE_FINAL: u8 = 0x1a;
        let (fault, to) = (self.writer.fault, 1 - from);
        match message[0] {
            DECLARE => self.takes_declaration(from, &message[1..]),
            INTEREST if fault == Fault::AnswersNoInterest => {}
            INTEREST => self.writer.frames(now, &[0x3e, message[1], 0x1a]),
            PUSH => {
                let (key, body) = whole(&message[1..]);
                let body = self.body(body);
                let mut subscribed = self.faces[to].subscribed.iter();
                let matches = subscribed.any(|(_, of)| below(of, &key));
                if fault != Fault::SendsNothing && (matches || fault == Fault::RoutesUnmatched) {
                    self.sends(to, now, &[0x1d], &key, &body);
                }
                if fault == Fault::RoutesBack {
                    self.sends(from, now, &[0x1d], &key, &body);
                }
            }
            REQUEST => {
                let (key, rest) = whole(&message[2..]);
                assert_eq!(rest, [0x34, 1, 0x03], "a Query to all");
                self.faces[from].request = message[1];
                let queryable = self.faces[to].queryable.as_deref();
                let matches = queryable.is_some_and(|of| below(of, &key));
                if matches && fault != Fault::SendsNothing {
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
                let request = match fault {
                    Fault::AnswersOtherId => OWN_REQUEST,
                    _ => self.faces[to].request,
                };
                for _ in 0..1 + usize::from(fault == Fault::AnswersTwice) {
                    self.sends(to, now, &[0x1b, request], &key, &body);
                }
            }
            RESPONSE_FINAL => {
                assert_eq!(message[1], OWN_REQUEST);
                let times = match fault {
                    Fault::NeverEnds | Fault::EndsFirst => 0,
                    Fault::EndsTwice => 2,
                    _ => 1,
                };
                for _ in 0..times {
                    self.ends(to, now, self.faces[to].request);
                }
            }
            other => panic!("{other} is no message of the cases"),
        }
    }

    /// Takes the declaration of a subscriber, or of a complete queryable, of the face `from`, or the
    /// undeclaration of a subscriber.
    fn takes_declaration(&mut self, from: usize, declaration: &[u8]) {
        const SUBSCRIBER: u8 = 0x22;
        const QUERYABLE: u8 = 0xa4;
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
            SUBSCRIBER => {
                let (key, rest) = whole(&declaration[2..]);
                assert_eq!(rest, []);
                subscribed.push((id, key));
            }
            QUERYABLE => {
                let (key, rest) = whole(&declaration[2..]);
                assert_eq!(rest, [0x21, 1], "complete");
                self.faces[from].queryable = Some(key);
            }
            other => panic!("{other} is no declaration of the cases"),
        }
    }
}

impl SystemAdapter for Router {
    fn send(&mut self, system_port: &str, crossing: &Crossing, now: Instant) {
        let Some(from) = LINKS.iter().position(|link| *link == system_port) else {
            return self.writer.send(system_port, crossing, now);
        };
        let Crossing::Octets { octets, .. } = crossing else {
            panic!("a message of a codec crosses as its octets");
        };
        self.receives(from, &octets[2..], now);
    }

    fn next_input(&self) -> Option<Instant> {
        let keeps = self.faces.iter().filter_map(|face| face.keeps);
        keeps.chain(self.writer.next_input()).min()
    }

    fn take_inputs_due(&mut self, now: Instant) -> Vec<(String, Crossing)> {
        for on in 0..LINKS.len() {
            if self.faces[on].keeps.is_some_and(|at| at <= now) {
                self.keeps(on, now);
            }
        }
        self.writer.take_inputs_due(now)
    }
}
