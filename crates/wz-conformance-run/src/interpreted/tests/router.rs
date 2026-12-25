// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A made router two clients dial, over the made implementation that writes its messages.

use super::*;

const LINKS: [&str; 2] = ["lt1", "lt2"];
const COOKIE_GIVEN: [u8; COOKIE] = [7; COOKIE];
/// The id of the Requests it sends on, which is not the requester's.
const OWN_REQUEST: u8 = 9;

/// What one client declared, and the id of the Request it waits on.
#[derive(Default)]
struct Face {
    subscribed: Option<String>,
    queryable: Option<String>,
    request: u8,
}

pub(super) struct Router {
    /// Its upper tester, and what writes its messages.
    writer: Implementation,
    faces: [Face; 2],
}

/// Whether `key` is below the `x` of a declared `x/*`.
fn below(declared: &Option<String>, key: &str) -> bool {
    let declared = declared.as_deref().and_then(|of| of.strip_suffix('*'));
    declared.is_some_and(|before| key.starts_with(before))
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
                let client: [&[u8; 8]; 2] = [b"client-1", b"client-2"];
                assert_eq!(message[1..3], [9, 0x72], "a client's");
                assert_eq!(message[3..11], client[from][..]);
                self.writer.peer_takes = usize::from(u16::from_le_bytes([SIZES[1], SIZES[2]]));
                let ack: [&[u8]; 5] = [
                    &[0x61, 9, 0x30],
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
                let matches = below(&self.faces[to].subscribed, &key);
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
                if below(&self.faces[to].queryable, &key) && fault != Fault::SendsNothing {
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

    /// Takes the declaration of a subscriber, or of a complete queryable, of the face `from`.
    fn takes_declaration(&mut self, from: usize, declaration: &[u8]) {
        const SUBSCRIBER: u8 = 0x22;
        const QUERYABLE: u8 = 0xa4;
        let (key, rest) = whole(&declaration[2..]);
        match declaration[0] {
            SUBSCRIBER => self.faces[from].subscribed = Some(key),
            QUERYABLE => {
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
        self.writer.next_input()
    }

    fn take_inputs_due(&mut self, now: Instant) -> Vec<(String, Crossing)> {
        self.writer.take_inputs_due(now)
    }
}
