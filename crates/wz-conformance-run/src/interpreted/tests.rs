// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Each test case of the suite run in memory over a made implementation: to `pass` where it does as
//! the protocol says, and to another verdict for each thing it does otherwise.

use std::time::Duration;

use sce_rust_runtime::json;
use sce_rust_runtime::test::{
    Instant, RecordingAdapter, SystemAdapter, TestCaseResult, TestCaseRun, TestLogEvent,
};
use wz_conformance_lt::clock::instant_of;
use wz_conformance_lt::stream_link::Closed;

use crate::catalog::tests::{environment, pics};
use crate::catalog::{cases, prepare};
use crate::{At, Cancel, Clock, ComponentEnd, Outcome, Over, Pics, PicsAnswer, Record, Verdict};

use super::*;

mod member;
mod router;

use member::Member;
use router::Router;

/// What a made implementation, or its upper tester, does otherwise than the protocol says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fault {
    /// It does as the protocol says.
    None,
    /// The same, in another way the protocol has: the lease in seconds.
    LeaseInSeconds,
    /// Its InitSyn is of a peer.
    DialsAsPeer,
    /// Its InitSyn is of another version.
    OtherVersion,
    /// Its InitSyn states sizes the PICS does not.
    OtherSizes,
    /// It dials and says nothing.
    Silent,
    /// It takes an OpenSyn of another cookie than its InitAck's.
    TakesOtherCookie,
    /// It sends a message of a session on a link that has none.
    SpeaksUnopened,
    /// Its cookie is the one a test case holds for another.
    GivesHeldCookie,
    /// It declares to an Interest what the Interest does not match, too.
    DeclaresUnmatched,
    /// It answers no Interest.
    AnswersNoInterest,
    /// It sends a Push back on the face it came from.
    RoutesBack,
    /// It sends a Push on to a face that declared nothing the Push matches.
    RoutesUnmatched,
    /// It opens over an InitAck wider than its InitSyn.
    TakesWider,
    /// Its OpenSyn states a lease the PICS does not.
    OtherLease,
    /// Its OpenSyn gives back another cookie.
    OtherCookie,
    /// It refuses an optional extension it does not know.
    RefusesOptional,
    /// It steps over a mandatory extension it does not know.
    TakesMandatory,
    /// It makes no entity beside a session.
    MakesNoEntity,
    /// Its subscriber gets no sample.
    GivesNoSample,
    /// It takes a Frame of a sequence number it had.
    TakesRepeated,
    /// It takes no Frame of a smaller sequence number than the last.
    NeverBeginsAgain,
    /// It holds that sequence numbers of 8 bits begin again after 255.
    CountsEveryBit,
    /// It holds the sequence numbers of all its peer's channels for those of one.
    SharesNumbers,
    /// It rejoins the Fragments of all its peer's channels as those of one.
    SharesFragments,
    /// It rejoins what came of a message a Fragment of which is missing.
    JoinsOverGap,
    /// It ends the session over rejoined bytes that are no message.
    EndsOverUnread,
    /// It does so too, and does nothing a marker of a Fragment asks.
    IgnoresMarkers,
    /// It takes what it had of a message its peer gave up.
    TakesGivenUp,
    /// It leaves the last Fragment out of the message its Fragments carry.
    CutsFragments,
    /// It takes what the first write of a batch held for the whole batch.
    TakesFirstWrite,
    /// It gives the messages of a Frame from the last to the first.
    GivesLastFirst,
    /// It drops what it had of a message at its last Fragment.
    DropsFragments,
    /// A chunk `**` of its key expressions matches at least one chunk.
    MatchesNotNone,
    /// A chunk `**` of its key expressions ends them.
    MatchesAnyEnd,
    /// It names a key expression whole, which is as good as after a declared one.
    NamesWhole,
    /// It names a key expression after one it declared before its last.
    NamesOneOfSeveral,
    /// It names a key expression after one it did not declare.
    NamesUndeclared,
    /// It names another key expression than the user's.
    NamesOther,
    /// It confirms and sends nothing.
    SendsNothing,
    /// It sends another payload than the user's.
    SendsOther,
    /// Its puts carry no quality of service.
    StatesNoQos,
    /// Its puts carry the default priority.
    StatesOtherQos,
    /// It sends a message of its own beside a put that carries no quality of service.
    SharesBatch,
    /// It sends a message larger than its peer takes in one Frame.
    IgnoresSize,
    /// Its Fragments are larger than its peer takes.
    WidensFragments,
    /// It ends the Fragments of a message before the last of it.
    EndsFragmentsEarly,
    /// It does not hold what its peer declared.
    LosesDeclared,
    /// It indicates no query and no reply.
    GivesNothing,
    /// It answers under another id than the Request's.
    AnswersOtherId,
    /// It answers one reply twice.
    AnswersTwice,
    /// It ends a Request before it answers it.
    EndsFirst,
    /// It ends a Request twice.
    EndsTwice,
    /// It does not end a Request, or a get.
    NeverEnds,
    /// It indicates one sample, or one reply, twice.
    GivesTwice,
    /// It sends its Close before the last put it was given.
    ClosesFirst,
    /// It closes with the last put it was given not sent.
    LosesLastPut,
    /// It closes the session and sends no Close.
    ClosesUnsaid,
    /// Its Close is of another reason than generic.
    ClosesOtherReason,
    /// It sends a message after its Close.
    SpeaksClosed,
    /// It sends no KeepAlive.
    KeepsNothing,
    /// Its KeepAlive has a reserved bit set.
    KeepsReserved,
    /// It counts a KeepAlive as a Frame.
    CountsKeepAlive,
    /// It goes on with a session its peer closed.
    KeepsSession,
    /// It is done with a session its peer closed, and leaves the link.
    LeavesLink,
    /// It answers a Close with none, which it need not.
    EndsUnsaid,
    /// It names an undeclared entity by no key expression, which it need not.
    UndeclaresById,
    /// It names an undeclared entity by the key expression that names no key.
    UndeclaresEmptyKey,
    /// It undeclares another entity than its user did.
    UndeclaresOther,
    /// It undeclares an entity with the key expression of another.
    UndeclaresOtherKey,
    /// It undeclares an entity and does not say so.
    UndeclaresUnsaid,
    /// It undeclares every entity it has.
    UndeclaresAll,
    /// It gives every entity the id of its first.
    RepeatsId,
    /// It goes on with a subscriber that was undeclared.
    KeepsUndeclared,
    /// It takes no undeclaration without a key expression.
    NeedsUndeclaredKey,
    /// Its Join states no sizes, which is as good as the default ones.
    StatesNoSizes,
    /// Its Join states the next sequence numbers of its priorities, too.
    StatesPriorities,
    /// A next sequence number of its Join is past the resolution.
    PassesResolution,
    /// The next sequence number of a priority of its Join is past the resolution.
    PriorityPassesResolution,
    /// It sends a KeepAlive before its Join.
    KeepsFirst,
    /// It takes the sender of any Join as a member.
    TakesAnyMember,
    /// The upper tester could not hold what it observed.
    LosesObservations,
    /// The upper tester does not answer.
    NoUpperTester,
}

/// A client of a pico-family build that dials when it is told to, or a peer of one that listens,
/// and the upper tester beside it.
/// Its octets are written here by hand, by no codec of the suite.
struct Implementation {
    fault: Fault,
    /// The test link it sends on.
    link: &'static str,
    /// What it has sent and the lower tester has not taken, each with its instant.
    sent: Vec<(Instant, &'static str, Vec<u8>)>,
    /// The handle of the last entity it made.
    handle: u8,
    /// Whether it listens, and the lower tester opens the session.
    listens: bool,
    /// Its subscribers, queryables and tokens.
    entities: Vec<Entity>,
    /// The key expression of each subscriber it made before its peer opened the session.
    before: Vec<String>,
    /// The sequence number of the last Frame or Fragment it sent.
    numbered: u8,
    /// The largest batch its peer takes.
    peer_takes: usize,
    /// The key expression its peer declared, after its id.
    declared: Option<(u8, String)>,
    /// The id of the Request of each query it indicated, after the handle of the query.
    queries: Vec<(u8, u8)>,
    /// The sequence number of the last Frame or Fragment it took on each channel, the best-effort
    /// one and the reliable one.
    taken: [u8; 2],
    /// The bytes of the Fragments of a message that has not ended, on each channel.
    fragments: [Vec<u8>; 2],
    /// The key expression and the payload of the last put, not sent yet, of one that closes over it.
    staged: Option<(String, Vec<u8>)>,
    /// The octets the first write of the next batch holds, where it leaves as two.
    first_write: Option<usize>,
    /// Whether it took a Close of its session, or ended it for a reason of its own.
    closed: bool,
}

/// A subscriber, a queryable or a token of the made implementation.
struct Entity {
    handle: u8,
    /// The id of its declaration's kind, after which comes that of its undeclaration.
    kind: u8,
    /// The id it declared it under.
    id: u8,
    key: String,
}

const SUBSCRIBER: u8 = 0x02;
const QUERYABLE: u8 = 0x04;
const TOKEN: u8 = 0x06;
const ZID: [u8; 4] = [1, 2, 3, 4];
/// The resolutions and the batch size of the InitSyn: 32 bits each, and 2048.
const SIZES: [u8; 3] = [0x0a, 0x00, 0x08];
const COOKIE: usize = 32;
/// The cookie TP-OPEN-2 gives back for another.
const HELD_COOKIE: &[u8; COOKIE] = b"the cookie of no InitAck at all.";

impl Implementation {
    fn says(&mut self, port: &'static str, now: Instant, octets: Vec<u8>) {
        // Nothing arrives at the instant of what it answers, and no two things at one instant.
        let last = self.sent.iter().map(|(at, ..)| *at).max();
        let at = last.unwrap_or(now).max(now) + 1000;
        self.sent.push((at, port, octets));
    }

    fn puts(&mut self, now: Instant, message: &[u8]) {
        let mut batch = u16::try_from(message.len()).unwrap().to_le_bytes().to_vec();
        batch.extend_from_slice(message);
        self.says(self.link, now, batch);
    }

    /// The upper tester's message of the variant `of`, whose record is the CBOR `record`.
    fn answers(&mut self, now: Instant, of: &str, record: &[&[u8]]) {
        let mut octets = vec![0xa1, 0x00, 0xa1];
        octets.extend(text(of));
        octets.extend(record.concat());
        self.says("ut", now, octets);
    }

    fn confirms(&mut self, now: Instant, number: u8, result: u8) {
        let (of, to) = (text("result"), text("sequence_number"));
        self.answers(now, "confirm", &[&[0xa2], &of, &[result], &to, &[number]]);
    }

    fn confirms_made(&mut self, now: Instant, number: u8, handle: u8) {
        let (made, of, to) = (text("handle"), text("result"), text("sequence_number"));
        let record: [&[u8]; 7] = [&[0xa3], &made, &[handle], &of, &[0], &to, &[number]];
        self.answers(now, "confirm", &record);
    }

    /// Confirms the command `number` with an entity it makes.
    fn makes(&mut self, now: Instant, number: u8) -> bool {
        if self.fault == Fault::MakesNoEntity {
            self.confirms(now, number, 5);
            return false;
        }
        self.handle += 1;
        self.confirms_made(now, number, self.handle);
        if self.fault == Fault::LosesObservations {
            let (at, count) = (text("at_ns"), text("count"));
            let record: [&[u8]; 5] = [&[0xa2], &at, &[7], &count, &[1]];
            self.answers(now, "observations_lost", &record);
        }
        true
    }

    fn indicates(&mut self, now: Instant, of: &str, record: &[&[u8]]) {
        let (at, report, of) = (text("at_ns"), text("report"), text(of));
        let head: [&[u8]; 6] = [&[0xa2], &at, &[7], &report, &[0xa1], &of];
        let octets = [&head.concat()[..], &record.concat()].concat();
        self.answers(now, "indication", &[&octets]);
    }

    /// Sends `messages` in a Frame, or in Fragments where its peer takes no batch that large.
    fn frames(&mut self, now: Instant, messages: &[u8]) {
        let head = 2;
        if head + messages.len() <= self.peer_takes || self.fault == Fault::IgnoresSize {
            self.numbered += 1;
            return self.puts(now, &[&[0x25, self.numbered], messages].concat());
        }
        let wider = usize::from(self.fault == Fault::WidensFragments);
        let mut parts: Vec<&[u8]> = messages.chunks(self.peer_takes - head + wider).collect();
        if self.fault == Fault::EndsFragmentsEarly {
            parts.pop();
        }
        for (at, part) in parts.iter().enumerate() {
            self.numbered += 1;
            let more = if at + 1 < parts.len() { 0x40 } else { 0 };
            self.puts(now, &[&[0x26 | more, self.numbered], *part].concat());
        }
    }

    /// The flags N and M and the wire expression of `key`, which it first declares a part of.
    fn names(&mut self, now: Instant, key: &str) -> (u8, Vec<u8>) {
        let of_text = |scope: u8, text: &str| {
            let length = u8::try_from(text.len()).unwrap();
            [&[scope, length], text.as_bytes()].concat()
        };
        let declares = |id: u8, text: &str| [&[0x1e, 0x20, id][..], &of_text(0, text)].concat();
        let key = match self.fault {
            Fault::NamesOther => "a/c",
            _ => key,
        };
        let Some((before, _)) = key.split_once('/') else {
            return (0x20, of_text(0, key));
        };
        // One id for one text, whichever key expressions it named before.
        let id = before.as_bytes()[0] & 0x0f;
        let after = &key[before.len()..];
        if self.fault == Fault::NamesWhole {
            return (0x20, of_text(0, key));
        }
        self.frames(now, &declares(id, before));
        let scope = match self.fault {
            Fault::NamesUndeclared => 0x10,
            Fault::NamesOneOfSeveral => {
                self.frames(now, &declares(0x11, "other"));
                id
            }
            _ => id,
        };
        (0x60, of_text(scope, after))
    }

    /// Sends a Push of `payload` on `key`, with the extensions `extensions`.
    fn pushes(&mut self, now: Instant, key: &str, extensions: &[u8], payload: &[u8]) {
        if self.fault == Fault::SendsNothing {
            return;
        }
        let (flags, key) = self.names(now, key);
        let extended = if extensions.is_empty() { 0 } else { 0x80 };
        let mut payload = payload.to_vec();
        if self.fault == Fault::SendsOther {
            payload[0] ^= 1;
        }
        let length = u8::try_from(payload.len() & 0x7f).unwrap();
        let length = match u8::try_from(payload.len() >> 7).unwrap() {
            0 => vec![length],
            high => vec![length | 0x80, high],
        };
        let mut message = [
            &[0x1d | flags | extended],
            &key[..],
            extensions,
            &[0x01],
            &length,
            &payload,
        ]
        .concat();
        if self.fault == Fault::SharesBatch {
            let final_interest = [0x19, 1];
            message.extend(final_interest);
        }
        self.frames(now, &message);
    }

    fn answers_request(&mut self, now: Instant, request: u8, key: &str, payload: &[u8]) {
        let (flags, key) = self.names(now, key);
        let request = match self.fault {
            Fault::AnswersOtherId => request + 2,
            _ => request,
        };
        let length = u8::try_from(payload.len()).unwrap();
        let head = [0x1b | flags, request];
        let message = [&head[..], &key, &[0x04, 0x01, length], payload].concat();
        self.frames(now, &message);
        if self.fault == Fault::AnswersTwice {
            self.frames(now, &message);
        }
    }

    /// The octets of the first of the Pushes on a key written whole that `messages` holds.
    fn length_of_push(messages: &[u8]) -> usize {
        let body = 3 + usize::from(messages[2]);
        let payload = messages[body + 1];
        assert!(payload < 0x80, "a payload of a one-byte length");
        body + 2 + usize::from(payload)
    }

    /// Takes the Frame of two Pushes `messages`, whose batch must have left as two writes, the
    /// first of which ended inside the second Push.
    fn takes_two(&mut self, messages: &[u8], now: Instant) {
        // The batch's length and the Frame's header and number.
        const BEFORE: usize = 4;
        let first = self.first_write.take().expect("a batch in two writes");
        let second = Self::length_of_push(messages);
        assert_eq!(
            second + Self::length_of_push(&messages[second..]),
            messages.len()
        );
        assert!((BEFORE + second + 1..BEFORE + messages.len()).contains(&first));
        let (one, other) = messages.split_at(second);
        match self.fault {
            Fault::TakesFirstWrite => self.takes(one, now),
            Fault::GivesLastFirst => {
                self.takes(other, now);
                self.takes(one, now);
            }
            _ => {
                self.takes(one, now);
                self.takes(other, now);
            }
        }
    }

    /// The length of the payload of the Push `message`, and what the message holds of it.
    fn payload_of(message: &[u8]) -> (usize, &[u8]) {
        let body = &message[3 + usize::from(message[2])..];
        match body[1] {
            short @ 0..0x80 => (usize::from(short), &body[2..]),
            low => (
                usize::from(low & 0x7f) | (usize::from(body[2]) << 7),
                &body[3..],
            ),
        }
    }

    /// Takes the bytes `whole` that Fragments carried, where they are a message.
    fn takes_rejoined(&mut self, whole: &[u8], now: Instant) {
        const PUSH: u8 = 0x1d;
        let is_whole = |(length, payload): (usize, &[u8])| length <= payload.len();
        let reads = whole[0] & 0x1f == PUSH && is_whole(Self::payload_of(whole));
        match self.fault {
            Fault::DropsFragments => {}
            Fault::CutsFragments | Fault::JoinsOverGap | Fault::TakesGivenUp => {
                self.takes(whole, now);
            }
            _ if reads => self.takes(whole, now),
            Fault::EndsOverUnread | Fault::IgnoresMarkers => self.closed = true,
            _ => {}
        }
    }

    /// Takes the Fragment `message` of the channel `channel`, which `follows` the last one there.
    fn takes_fragment(&mut self, message: &[u8], channel: usize, follows: bool, now: Instant) {
        const MORE: u8 = 0x40;
        const EXTENDED: u8 = 0x80;
        const FIRST: u8 = 0x02;
        const DROP: u8 = 0x03;
        let (marker, bytes) = match message[0] & EXTENDED {
            0 => (None, &message[2..]),
            _ => (Some(message[2]), &message[3..]),
        };
        let channel = match self.fault {
            Fault::SharesFragments => 0,
            _ => channel,
        };
        let held = &mut self.fragments[channel];
        if !follows && !held.is_empty() && self.fault != Fault::JoinsOverGap {
            return held.clear();
        }
        match marker {
            None => {}
            Some(_) if self.fault == Fault::IgnoresMarkers => {}
            Some(FIRST) => held.clear(),
            Some(DROP) => {
                let given_up = std::mem::take(held);
                if self.fault == Fault::TakesGivenUp {
                    self.takes_rejoined(&given_up, now);
                }
                return;
            }
            Some(other) => panic!("{other} is no marker of a Fragment"),
        }
        let ends = message[0] & MORE == 0;
        if !ends || self.fault != Fault::CutsFragments {
            held.extend_from_slice(bytes);
        }
        if ends {
            let whole = std::mem::take(held);
            self.takes_rejoined(&whole, now);
        }
    }

    /// Whether the sequence number `number` comes after `last`, as it holds: both are of one byte,
    /// so what a wider resolution than 8 bits has beyond 127 is not seen here.
    fn comes_after(&self, number: u8, last: u8) -> bool {
        let further = number.wrapping_sub(last);
        match self.fault {
            Fault::TakesRepeated => true,
            Fault::NeverBeginsAgain => number > last,
            Fault::CountsEveryBit => (1..0x80).contains(&further),
            _ => (1..0x40).contains(&(further & 0x7f)),
        }
    }

    /// Indicates the sample of the Push `message` to each subscriber whose key expression matches.
    fn takes_push(&mut self, message: &[u8], now: Instant) {
        const NAMED: u8 = 0x20;
        const PUT: u8 = 0x01;
        assert!(message[0] & NAMED != 0);
        let (key, body) = message[3..].split_at(usize::from(message[2]));
        assert_eq!(body[0], PUT);
        let (length, payload) = Self::payload_of(message);
        let key = std::str::from_utf8(key).unwrap();
        let before = match (&self.declared, message[1]) {
            (_, 0) => String::new(),
            (Some((id, before)), scope) if *id == scope => before.clone(),
            _ => return,
        };
        let key = &(before + key);
        let payload = match self.fault {
            Fault::CutsFragments | Fault::JoinsOverGap | Fault::TakesGivenUp => payload,
            _ => &payload[..length],
        };
        if self.fault == Fault::GivesNoSample {
            return;
        }
        let count = u16::try_from(payload.len()).unwrap().to_be_bytes();
        let count: &[u8] = match count {
            [0, few @ 0..24] => &[0x40 | few],
            [high, low] => &[0x59, high, low],
        };
        let (keyexpr, of) = (text("keyexpr"), text("payload"));
        let (subscriber, kind) = (text("subscriber"), text("sample_kind"));
        let matching: Vec<u8> = self
            .entities
            .iter()
            .filter(|of| of.kind == SUBSCRIBER && self.matches(&of.key, key))
            .map(|of| of.handle)
            .collect();
        let key = text(key);
        for handle in matching {
            let sample: [&[u8]; 10] = [
                &[0xa4],
                &keyexpr,
                &key,
                &of,
                count,
                payload,
                &subscriber,
                &[handle],
                &kind,
                &[0],
            ];
            self.indicates(now, "SAMPLE", &sample);
            if self.fault == Fault::GivesTwice {
                self.indicates(now, "SAMPLE", &sample);
            }
        }
    }

    fn matches(&self, subscribed: &str, key: &str) -> bool {
        let Some((before, after)) = subscribed.split_once("**") else {
            return subscribed == key;
        };
        let rest = key.strip_prefix(before);
        match self.fault {
            Fault::MatchesAnyEnd => rest.is_some(),
            Fault::MatchesNotNone => rest.is_some_and(|rest| rest.ends_with(after)),
            _ => rest.is_some_and(|rest| rest.ends_with(after) || rest == &after[1..]),
        }
    }

    fn told(&mut self, octets: &[u8], now: Instant) {
        let after = |of: &str| {
            let at = octets
                .windows(of.len())
                .position(|at| at == of.as_bytes())?;
            Some(&octets[at + of.len()..])
        };
        let holds = |of: &str| after(of).is_some();
        let number = after("sequence_number").map_or(0, |rest| rest[0]);
        if self.fault == Fault::NoUpperTester {
            return;
        }
        if holds("hello") {
            let (version, name) = (text("tmp_version"), text("implementation"));
            let record: [&[u8]; 5] = [&[0xa2], &version, &[4], &name, &text("made")];
            self.answers(now, "hello_reply", &record);
        } else if holds("listen_on") {
            self.listens = true;
            self.handle = 1;
            self.confirms_made(now, number, 1);
        } else if holds("SESSION_OPEN") {
            let version = if self.fault == Fault::OtherVersion {
                8
            } else {
                9
            };
            // The role is a client's, 2, and the zenoh id of four bytes.
            let info = if self.fault == Fault::DialsAsPeer {
                0x31
            } else {
                0x32
            };
            let mut sizes = SIZES;
            if self.fault == Fault::OtherSizes {
                sizes[2] = 0x04;
            }
            if self.fault != Fault::Silent {
                self.puts(now, &[&[0x41, version, info], &ZID[..], &sizes].concat());
            }
        } else if holds("SUBSCRIBER_DECLARE") {
            let keyexpr = after("keyexpr").map(read_text).unwrap();
            self.declares(now, number, SUBSCRIBER, keyexpr);
        } else if holds("QUERYABLE_DECLARE") {
            let keyexpr = after("keyexpr").map(read_text).unwrap();
            self.declares(now, number, QUERYABLE, keyexpr);
        } else if holds("TOKEN_DECLARE") {
            let keyexpr = after("keyexpr").map(read_text).unwrap();
            self.declares(now, number, TOKEN, keyexpr);
        } else if holds("SUBSCRIBER_UNDECLARE") {
            self.undeclares(after("subscriber").unwrap()[0], now);
            self.confirms(now, number, 0);
        } else if holds("QUERYABLE_UNDECLARE") {
            self.undeclares(after("queryable").unwrap()[0], now);
            self.confirms(now, number, 0);
        } else if holds("TOKEN_UNDECLARE") {
            self.undeclares(after("token").unwrap()[0], now);
            self.confirms(now, number, 0);
        } else if holds("PUBLISHER_DECLARE") {
            if self.makes(now, number) {
                // Its Interest, current and future, in the subscribers on the key expression.
                self.frames(now, &[0x79, 1, 0x32, 0, 3, b'a', b'/', b'b']);
            }
        } else if holds("SESSION_PUT") {
            self.confirms(now, number, 0);
            let keyexpr = after("keyexpr").map(read_text).unwrap();
            let payload = after("payload").map(read_octets).unwrap();
            let staged = match self.fault {
                Fault::ClosesFirst | Fault::LosesLastPut => self.staged.replace((keyexpr, payload)),
                _ => Some((keyexpr, payload)),
            };
            if let Some((keyexpr, payload)) = staged {
                self.pushes(now, &keyexpr, &[], &payload);
            }
        } else if holds("SESSION_CLOSE") {
            if self.fault != Fault::ClosesUnsaid {
                let reason = u8::from(self.fault == Fault::ClosesOtherReason);
                self.puts(now, &[0x23, reason]);
            }
            if self.fault == Fault::SpeaksClosed {
                self.puts(now, &[0x04]);
            }
            self.confirms(now, number, 0);
            if let (Fault::ClosesFirst, Some((keyexpr, payload))) = (self.fault, self.staged.take())
            {
                self.pushes(now, &keyexpr, &[], &payload);
            }
        } else if holds("PUBLISHER_PUT") {
            self.confirms(now, number, 0);
            let payload = after("payload").map(read_octets).unwrap();
            let qos: &[u8] = match self.fault {
                Fault::StatesNoQos | Fault::SharesBatch => &[],
                Fault::StatesOtherQos => &[0x21, 0x1d],
                _ => &[0x21, 0x1a],
            };
            self.pushes(now, "a/b", qos, &payload);
        } else if holds("QUERY_REPLY") {
            self.confirms(now, number, 0);
            let request = self.request_of(after("query").unwrap()[0]);
            let keyexpr = after("keyexpr").map(read_text).unwrap();
            let payload = after("payload").map(read_octets).unwrap();
            if self.fault == Fault::EndsFirst {
                self.frames(now, &[0x1a, request]);
            }
            if self.fault != Fault::SendsNothing {
                self.answers_request(now, request, &keyexpr, &payload);
            }
        } else if holds("QUERY_END") {
            self.confirms(now, number, 0);
            let request = self.request_of(after("query").unwrap()[0]);
            let ends = match (self.fault, request) {
                (Fault::NeverEnds | Fault::EndsFirst, 5) => 0,
                (Fault::EndsTwice, 5) => 2,
                _ => 1,
            };
            for _ in 0..ends {
                self.frames(now, &[0x1a, request]);
            }
        } else if holds("GET") {
            let selector = after("selector").map(read_text).unwrap();
            if self.makes(now, number) && self.fault != Fault::SendsNothing {
                let (flags, key) = self.names(now, &selector);
                // An id of two bytes: 300.
                let head = [0x1c | flags, 0xac, 0x02];
                self.frames(now, &[&head[..], &key, &[0x03]].concat());
            }
        } else if holds("reset") {
            self.confirms(now, number, 0);
        }
    }

    /// Declares an entity of the kind `kind` on `keyexpr`, which the command `number` asked for.
    fn declares(&mut self, now: Instant, number: u8, kind: u8, keyexpr: String) {
        let made = self.makes(now, number);
        let id = match self.fault {
            Fault::RepeatsId => 1,
            _ => u8::try_from(self.entities.len()).unwrap() + 1,
        };
        if self.listens {
            self.before.push(keyexpr.clone());
        } else if made && self.fault != Fault::SendsNothing {
            let (flags, key) = self.names(now, &keyexpr);
            self.frames(now, &[&[0x1e, kind | flags, id], &key[..]].concat());
        }
        self.entities.push(Entity {
            handle: self.handle,
            kind,
            id,
            key: keyexpr,
        });
    }

    /// Undeclares the entity of the handle `handle`.
    fn undeclares(&mut self, handle: u8, now: Instant) {
        let its = |of: &Entity| of.handle == handle;
        let at = self.entities.iter().position(its).expect("an entity");
        let other = self.entities.iter().find(|of| !its(of));
        let (its_id, its_key) = (self.entities[at].id, &self.entities[at].key);
        let (id, key) = match (self.fault, other) {
            (Fault::UndeclaresOther, Some(other)) => (other.id, its_key),
            (Fault::UndeclaresOtherKey, Some(other)) => (its_id, &other.key),
            _ => (its_id, its_key),
        };
        let undoes = self.entities[at].kind + 1;
        // The wire expression extension, whose body is the flag N, no scope and the text.
        let length = u8::try_from(key.len()).unwrap() + 2;
        let keyed = [
            &[0x1e, 0x80 | undoes, id, 0x5f, length, 0x01, 0],
            key.as_bytes(),
        ]
        .concat();
        let ids: Vec<u8> = self.entities.iter().map(|of| of.id).collect();
        if self.fault != Fault::KeepsUndeclared {
            self.entities.remove(at);
        }
        match self.fault {
            Fault::UndeclaresUnsaid => {}
            Fault::UndeclaresById => self.frames(now, &[0x1e, undoes, id]),
            // The flag M, no scope and no text.
            Fault::UndeclaresEmptyKey => {
                self.frames(now, &[0x1e, 0x80 | undoes, id, 0x5f, 0x02, 0x02, 0]);
            }
            Fault::UndeclaresAll => {
                for id in ids {
                    self.frames(now, &[0x1e, undoes, id]);
                }
            }
            _ => self.frames(now, &keyed),
        }
    }

    /// Ends the link its peer closed the session of.
    fn ends_link(&mut self, now: Instant) {
        self.closed = true;
        match self.fault {
            Fault::LeavesLink => return,
            Fault::KeepsSession => {
                for _ in 0..3 {
                    self.puts(now, &[0x04]);
                }
                return;
            }
            Fault::EndsUnsaid => {}
            // A Close of the reason expired, as zenoh-pico answers one.
            _ => self.puts(now, &[0x23, 0x07]),
        }
        self.says("ac", now, Vec::new());
    }

    fn request_of(&self, query: u8) -> u8 {
        let of = self.queries.iter().find(|(handle, _)| *handle == query);
        of.expect("a query it indicated").1
    }

    /// Answers the Interest `message`, current and future, in the subscribers on `a/**`.
    fn answers_interest(&mut self, message: &[u8], now: Instant) {
        const CURRENT_AND_FUTURE: u8 = 0x79;
        const SUBSCRIBERS_ON_A_KEY: u8 = 0x32;
        assert_eq!(message[0], CURRENT_AND_FUTURE);
        assert_eq!(
            message[2..],
            [SUBSCRIBERS_ON_A_KEY, 0, 4, b'a', b'/', b'*', b'*']
        );
        if self.fault == Fault::SendsNothing {
            return;
        }
        let interest = match self.fault {
            Fault::AnswersOtherId => message[1] + 2,
            _ => message[1],
        };
        let ends = [0x3e, interest, 0x1a];
        if self.fault == Fault::EndsFirst {
            self.frames(now, &ends);
        }
        for (id, key) in (1..).zip(self.before.clone()) {
            if key.starts_with("a/") || self.fault == Fault::DeclaresUnmatched {
                let (flags, key) = self.names(now, &key);
                self.frames(
                    now,
                    &[&[0x3e, interest, 0x02 | flags, id], &key[..]].concat(),
                );
            }
        }
        if !matches!(self.fault, Fault::EndsFirst | Fault::NeverEnds) {
            self.frames(now, &ends);
        }
    }

    /// Takes a message of the establishment its peer began, or of the session after it.
    fn accepts(&mut self, message: &[u8], now: Instant) {
        const INIT_SYN: u8 = 0xc1;
        const OPEN_SYN: u8 = 0x42;
        const FRAME: u8 = 0x25;
        let cookie = match self.fault {
            Fault::GivesHeldCookie => HELD_COOKIE,
            _ => &[7; COOKIE],
        };
        match message[0] {
            INIT_SYN if self.fault == Fault::Silent => {}
            INIT_SYN => {
                assert_eq!(message[1..3], [9, 0x72], "a client's");
                let (sizes, extensions) = message[11..].split_at(SIZES.len());
                assert_eq!(sizes, SIZES);
                assert_eq!(extensions, [0x27, 1], "the patch 1");
                self.peer_takes = usize::from(u16::from_le_bytes([sizes[1], sizes[2]]));
                let ack: [&[u8]; 5] = [&[0x61, 9, 0x31], &ZID, &SIZES, &[COOKIE as u8], cookie];
                self.puts(now, &ack.concat());
            }
            OPEN_SYN => {
                assert_eq!(message[1..4], [100, 1, COOKIE as u8]);
                if message[4..] == cookie[..] || self.fault == Fault::TakesOtherCookie {
                    self.puts(now, &[0x62, 0x0a, 0x05]);
                } else if self.fault == Fault::SpeaksUnopened {
                    self.puts(now, &[0x04]);
                } else if self.fault != Fault::SendsNothing {
                    self.puts(now, &[0x23, 0x02]);
                }
            }
            FRAME => {
                assert_eq!(message[1], 1, "the initial sequence number");
                self.answers_interest(&message[2..], now);
            }
            other => panic!("{other} is not sent to a node that listens"),
        }
    }

    /// Takes one network message, which ends what holds it.
    fn takes(&mut self, message: &[u8], now: Instant) {
        const DECLARE: u8 = 0x1e;
        const REQUEST: u8 = 0x1c;
        const RESPONSE: u8 = 0x1b;
        const RESPONSE_FINAL: u8 = 0x1a;
        // The key of a Request or a Response, whose ids are of one byte and of two.
        let key = |at: usize| {
            let (length, rest) = (usize::from(message[at + 1]), &message[at + 2..]);
            let key = String::from_utf8(rest[..length].to_vec()).unwrap();
            (key, &rest[length..])
        };
        match message[0] & 0x1f {
            DECLARE if message[1] & 0x1f == 0 && self.fault != Fault::LosesDeclared => {
                self.declared = Some((message[2], key(3).0));
            }
            DECLARE => {}
            REQUEST if self.fault == Fault::GivesNothing => {}
            REQUEST => {
                self.handle += 1;
                self.queries.push((self.handle, message[1]));
                let (query, selector) = (text("query"), text("selector"));
                let (queryable, key) = (text("queryable"), text(&key(2).0));
                let handle = [self.handle];
                let record: [&[u8]; 7] =
                    [&[0xa3], &query, &handle, &selector, &key, &queryable, &[2]];
                self.indicates(now, "QUERY", &record);
            }
            RESPONSE if self.fault == Fault::GivesNothing => {}
            RESPONSE => {
                assert_eq!(message[1..3], [0xac, 0x02], "the id of its Request");
                let (key, body) = key(3);
                assert_eq!(body[..2], [0x04, 0x01]);
                let (get, keyexpr) = (text("get"), text("keyexpr"));
                let (of, is_error) = (text("payload"), text("is_error"));
                let (key, count) = (text(&key), [0x40 | body[2]]);
                let record: [&[u8]; 10] = [
                    &[0xa4],
                    &get,
                    &[2],
                    &keyexpr,
                    &key,
                    &of,
                    &count,
                    &body[3..],
                    &is_error,
                    &[0xf4],
                ];
                self.indicates(now, "REPLY", &record);
                if self.fault == Fault::GivesTwice {
                    self.indicates(now, "REPLY", &record);
                }
            }
            RESPONSE_FINAL if self.fault == Fault::NeverEnds => {}
            RESPONSE_FINAL => {
                assert_eq!(message[1..], [0xac, 0x02], "the id of its Request");
                self.indicates(now, "REPLY_END", &[&[0xa1], &text("get"), &[2]]);
            }
            _ => self.takes_push(message, now),
        }
    }

    fn receives(&mut self, message: &[u8], now: Instant) {
        if self.listens {
            return self.accepts(message, now);
        }
        const INIT_ACK: u8 = 0x21;
        const OPEN_ACK: u8 = 0x22;
        const CLOSE: u8 = 0x03;
        const KEEP_ALIVE: u8 = 0x04;
        const FRAME: u8 = 0x05;
        const FRAGMENT: u8 = 0x06;
        const RELIABLE: u8 = 0x20;
        const EXTENDED: u8 = 0x80;
        match message[0] & 0x1f {
            _ if self.closed => return,
            CLOSE if self.handle > 0 => return self.ends_link(now),
            CLOSE => return self.confirms(now, 1, 5),
            KEEP_ALIVE => {
                match self.fault {
                    Fault::RefusesOptional if message[0] & EXTENDED != 0 => {
                        self.closed = true;
                        self.puts(now, &[0x23, 0x02]);
                    }
                    // The number of the Frame that follows.
                    Fault::CountsKeepAlive => self.taken = [1; 2],
                    _ => {}
                }
                return;
            }
            _ if message[0] & 0x3f == OPEN_ACK => {
                self.handle = 1;
                // The lease is of one byte, and the first number is the one after `taken`.
                self.taken = [message[2].wrapping_sub(1) & 0x7f; 2];
                self.confirms_made(now, 1, 1);
                return match self.fault {
                    Fault::KeepsNothing => {}
                    Fault::KeepsReserved => self.puts(now, &[0x24]),
                    _ => self.puts(now, &[0x04]),
                };
            }
            of @ (FRAME | FRAGMENT) => {
                let channel = match message[0] & RELIABLE {
                    _ if self.fault == Fault::SharesNumbers => 0,
                    0 => 0,
                    _ => 1,
                };
                let last = std::mem::replace(&mut self.taken[channel], message[1]);
                if !self.comes_after(message[1], last) {
                    self.taken[channel] = last;
                } else if of == FRAGMENT {
                    let follows = message[1] == (last + 1) & 0x7f;
                    self.takes_fragment(message, channel, follows, now);
                } else if self.first_write.is_some() {
                    self.takes_two(&message[2..], now);
                } else {
                    self.takes(&message[2..], now);
                }
                return;
            }
            _ => {}
        }
        assert_eq!(message[0] & 0x3f, INIT_ACK);
        let zid = 3 + usize::from(message[2] >> 4) + 1;
        let resolution = message[zid];
        let cookie = zid + 4;
        self.peer_takes = usize::from(u16::from_le_bytes([message[zid + 1], message[zid + 2]]));
        assert_eq!(usize::from(message[cookie - 1]), COOKIE);
        let extension = message.get(cookie + COOKIE);
        let wider = resolution & 0x03 > SIZES[0] & 0x03 || resolution >> 2 > SIZES[0] >> 2;
        let mandatory = extension.is_some_and(|header| header & 0x10 != 0);
        let refuses = (wider && self.fault != Fault::TakesWider)
            || (mandatory && self.fault != Fault::TakesMandatory)
            || (extension.is_some() && self.fault == Fault::RefusesOptional);
        if refuses {
            self.puts(now, &[0x23, 0x02]);
            return self.confirms(now, 1, 5);
        }
        let mut cookie = message[cookie..cookie + COOKIE].to_vec();
        if self.fault == Fault::OtherCookie {
            cookie[0] ^= 1;
        }
        // 10000 in milliseconds, 10 in seconds, 3 in milliseconds; then the sequence number.
        let open: &[u8] = match self.fault {
            Fault::LeaseInSeconds => &[0x42, 0x0a, 0x05],
            Fault::OtherLease => &[0x02, 0x03, 0x05],
            _ => &[0x02, 0x90, 0x4e, 0x05],
        };
        self.puts(now, &[open, &[COOKIE as u8], &cookie].concat());
    }
}

/// The text of fewer than 24 bytes that begins `octets`, in CBOR.
fn read_text(octets: &[u8]) -> String {
    let text = octets[1..][..usize::from(octets[0] & 0x1f)].to_vec();
    String::from_utf8(text).unwrap()
}

/// The byte string that begins `octets`, in CBOR.
fn read_octets(octets: &[u8]) -> Vec<u8> {
    let (length, rest) = match octets[0] & 0x1f {
        few @ 0..=23 => (usize::from(few), &octets[1..]),
        25 => {
            let length = u16::from_be_bytes([octets[1], octets[2]]);
            (usize::from(length), &octets[3..])
        }
        other => panic!("{other} begins no length these commands have"),
    };
    rest[..length].to_vec()
}

/// A text of fewer than 24 bytes in CBOR.
fn text(text: &str) -> Vec<u8> {
    let mut octets = vec![0x60 | u8::try_from(text.len()).unwrap()];
    octets.extend(text.bytes());
    octets
}

impl SystemAdapter for Implementation {
    fn send(&mut self, system_port: &str, crossing: &Crossing, now: Instant) {
        let octets = match crossing {
            Crossing::Octets { octets, .. } => octets,
            Crossing::Value(message) => {
                assert_eq!(
                    system_port, "ac",
                    "a message of a codec crosses as its octets"
                );
                let split = (control::control("ac".to_string()).split_of)(message);
                self.first_write = Some(usize::from(split.expect("a split").first_octets));
                return;
            }
        };
        match system_port {
            "ut" => self.told(octets, now),
            "link" => self.receives(&octets[2..], now),
            other => panic!("{other} is no port of the case"),
        }
    }

    fn next_input(&self) -> Option<Instant> {
        self.sent.iter().map(|(at, ..)| *at).min()
    }

    fn take_inputs_due(&mut self, now: Instant) -> Vec<(String, Crossing)> {
        let mut due = Vec::new();
        self.sent.retain(|(at, port, octets)| {
            if *at <= now && *port == "ac" {
                let ended = (control::control("ac".to_string()).link_closed)(Closed::Eof);
                due.push((port.to_string(), Crossing::Value(ended)));
            } else if *at <= now {
                let type_name = if *port == "ut" {
                    "tmp_upper"
                } else {
                    "stream_batch"
                };
                let crossing = Crossing::Octets {
                    type_name: type_name.to_string(),
                    octets: octets.clone(),
                };
                due.push((port.to_string(), crossing));
            }
            *at > now
        });
        due
    }
}

/// The answers of a pico-family build, but for the role of a router, which a made one takes too.
fn answers() -> Pics {
    let mut answers = pics("pico");
    answers.insert("T-ROLE-ROUTER".to_string(), PicsAnswer::Support(true));
    answers
}

fn prepared(id: &str) -> Prepared {
    prepare(id, &answers(), &environment()).unwrap()
}

/// The run of the test case of `id`, and what crossed in it.
fn recorded(id: &str, fault: Fault) -> (TestCaseResult, Record) {
    recorded_of(&prepared(id), fault)
}

fn recorded_of(prepared: &Prepared, fault: Fault) -> (TestCaseResult, Record) {
    let case = executable(prepared).unwrap();
    let implementation = Implementation {
        fault,
        link: "link",
        sent: Vec::new(),
        handle: 0,
        listens: false,
        entities: Vec::new(),
        before: Vec::new(),
        numbered: 0,
        peer_takes: 0,
        declared: None,
        queries: Vec::new(),
        taken: [0; 2],
        fragments: [Vec::new(), Vec::new()],
        staged: None,
        first_write: None,
        closed: false,
    };
    let codecs = case.test_case.codecs;
    let adapter: Box<dyn SystemAdapter> = match prepared.entry().configuration.as_str() {
        "CF-ROUTER-TWO" => Box::new(Router::above(implementation)),
        "CF-MC-GROUP" => Box::new(Member::above(implementation)),
        _ => Box::new(implementation),
    };
    let recorder = RecordingAdapter::wrapping(adapter, codecs);
    let crossed = recorder.record();
    let result = TestCaseRun::new(
        case.test_case.configuration,
        case.test_case.machines,
        Box::new(recorder),
        Some(instant_of(case.guard)),
        case.module_parameters,
    )
    .with_codecs(codecs)
    .run();
    let record = Record::of(&case.suite, &case.test_case.name, &crossed.lock().unwrap());
    (result, record)
}

fn run(id: &str, fault: Fault) -> TestCaseResult {
    recorded(id, fault).0
}

/// The verdict of each test case over each implementation it judges.
const VERDICTS: &[(&str, &[(Fault, Verdict)])] = &[
    (
        "TP-INIT-1",
        &[
            (Fault::None, Verdict::Pass),
            (Fault::DialsAsPeer, Verdict::Fail),
            (Fault::OtherVersion, Verdict::Fail),
            (Fault::Silent, Verdict::Fail),
            (Fault::NoUpperTester, Verdict::Inconclusive),
        ],
    ),
    (
        "TP-INIT-2",
        &[
            (Fault::None, Verdict::Pass),
            (Fault::OtherSizes, Verdict::Fail),
            (Fault::Silent, Verdict::Inconclusive),
            (Fault::NoUpperTester, Verdict::Inconclusive),
        ],
    ),
    (
        "TP-INIT-3",
        &[
            (Fault::None, Verdict::Pass),
            (Fault::TakesWider, Verdict::Fail),
            (Fault::Silent, Verdict::Inconclusive),
            (Fault::NoUpperTester, Verdict::Inconclusive),
        ],
    ),
    (
        "TP-OPEN-1",
        &[
            (Fault::None, Verdict::Pass),
            (Fault::LeaseInSeconds, Verdict::Pass),
            (Fault::OtherLease, Verdict::Fail),
            (Fault::OtherCookie, Verdict::Fail),
            (Fault::Silent, Verdict::Inconclusive),
            (Fault::NoUpperTester, Verdict::Inconclusive),
        ],
    ),
    (
        "TP-OPEN-2",
        &[
            (Fault::None, Verdict::Pass),
            (Fault::SendsNothing, Verdict::Pass),
            (Fault::TakesOtherCookie, Verdict::Fail),
            (Fault::SpeaksUnopened, Verdict::Fail),
            (Fault::GivesHeldCookie, Verdict::Inconclusive),
            (Fault::Silent, Verdict::Inconclusive),
            (Fault::NoUpperTester, Verdict::Inconclusive),
        ],
    ),
    (
        "TP-EXT-1",
        &[
            (Fault::None, Verdict::Pass),
            (Fault::RefusesOptional, Verdict::Fail),
            (Fault::Silent, Verdict::Inconclusive),
            (Fault::NoUpperTester, Verdict::Inconclusive),
        ],
    ),
    (
        "TP-EXT-2",
        &[
            (Fault::None, Verdict::Pass),
            (Fault::TakesMandatory, Verdict::Fail),
            (Fault::Silent, Verdict::Inconclusive),
            (Fault::NoUpperTester, Verdict::Inconclusive),
        ],
    ),
    (
        "TP-BATCH-1",
        &[
            (Fault::None, Verdict::Pass),
            (Fault::TakesFirstWrite, Verdict::Fail),
            (Fault::GivesLastFirst, Verdict::Fail),
            (Fault::GivesTwice, Verdict::Fail),
            (Fault::GivesNoSample, Verdict::Fail),
            (Fault::MakesNoEntity, Verdict::Inconclusive),
            (Fault::LosesObservations, Verdict::Inconclusive),
            (Fault::Silent, Verdict::Inconclusive),
            (Fault::NoUpperTester, Verdict::Inconclusive),
        ],
    ),
    (
        "TP-BATCH-2",
        &[
            (Fault::None, Verdict::Pass),
            (Fault::NamesWhole, Verdict::Pass),
            (Fault::IgnoresSize, Verdict::Fail),
            (Fault::WidensFragments, Verdict::Fail),
            (Fault::EndsFragmentsEarly, Verdict::Fail),
            (Fault::SendsNothing, Verdict::Fail),
            (Fault::Silent, Verdict::Inconclusive),
            (Fault::NoUpperTester, Verdict::Inconclusive),
        ],
    ),
    (
        "TP-KA-2",
        &[
            (Fault::None, Verdict::Pass),
            (Fault::KeepsNothing, Verdict::Fail),
            (Fault::KeepsReserved, Verdict::Fail),
            (Fault::Silent, Verdict::Inconclusive),
            (Fault::NoUpperTester, Verdict::Inconclusive),
        ],
    ),
    (
        "TP-KA-3",
        &[
            (Fault::None, Verdict::Pass),
            (Fault::CountsKeepAlive, Verdict::Fail),
            (Fault::RefusesOptional, Verdict::Fail),
            (Fault::GivesNoSample, Verdict::Fail),
            (Fault::MakesNoEntity, Verdict::Inconclusive),
            (Fault::LosesObservations, Verdict::Inconclusive),
            (Fault::Silent, Verdict::Inconclusive),
            (Fault::NoUpperTester, Verdict::Inconclusive),
        ],
    ),
    (
        "TP-CLOSE-1",
        &[
            (Fault::None, Verdict::Pass),
            (Fault::ClosesUnsaid, Verdict::Fail),
            (Fault::ClosesOtherReason, Verdict::Fail),
            (Fault::SpeaksClosed, Verdict::Fail),
            (Fault::Silent, Verdict::Inconclusive),
            (Fault::NoUpperTester, Verdict::Inconclusive),
        ],
    ),
    (
        "TP-CLOSE-2",
        &[
            (Fault::None, Verdict::Pass),
            (Fault::NamesWhole, Verdict::Pass),
            (Fault::ClosesFirst, Verdict::Fail),
            (Fault::LosesLastPut, Verdict::Fail),
            (Fault::ClosesUnsaid, Verdict::Pass),
            (Fault::SendsNothing, Verdict::Fail),
            (Fault::SendsOther, Verdict::Fail),
            (Fault::GivesNoSample, Verdict::Inconclusive),
            (Fault::MakesNoEntity, Verdict::Inconclusive),
            (Fault::LosesObservations, Verdict::Inconclusive),
            (Fault::Silent, Verdict::Inconclusive),
            (Fault::NoUpperTester, Verdict::Inconclusive),
        ],
    ),
    (
        "TP-CLOSE-3",
        &[
            (Fault::None, Verdict::Pass),
            (Fault::EndsUnsaid, Verdict::Pass),
            (Fault::KeepsSession, Verdict::Fail),
            (Fault::LeavesLink, Verdict::Fail),
            (Fault::GivesNoSample, Verdict::Inconclusive),
            (Fault::MakesNoEntity, Verdict::Inconclusive),
            (Fault::LosesObservations, Verdict::Inconclusive),
            (Fault::Silent, Verdict::Inconclusive),
            (Fault::NoUpperTester, Verdict::Inconclusive),
        ],
    ),
    (
        "TP-SN-1",
        &[
            (Fault::None, Verdict::Pass),
            (Fault::TakesRepeated, Verdict::Fail),
            (Fault::GivesNoSample, Verdict::Fail),
            (Fault::MakesNoEntity, Verdict::Inconclusive),
            (Fault::LosesObservations, Verdict::Inconclusive),
            (Fault::Silent, Verdict::Inconclusive),
            (Fault::NoUpperTester, Verdict::Inconclusive),
        ],
    ),
    (
        "TP-SN-2",
        &[
            (Fault::None, Verdict::Pass),
            (Fault::NeverBeginsAgain, Verdict::Fail),
            (Fault::CountsEveryBit, Verdict::Fail),
            (Fault::GivesNoSample, Verdict::Fail),
            (Fault::MakesNoEntity, Verdict::Inconclusive),
            (Fault::LosesObservations, Verdict::Inconclusive),
            (Fault::Silent, Verdict::Inconclusive),
            (Fault::NoUpperTester, Verdict::Inconclusive),
        ],
    ),
    (
        "TP-FRAG-1",
        &[
            (Fault::None, Verdict::Pass),
            (Fault::CutsFragments, Verdict::Fail),
            (Fault::DropsFragments, Verdict::Fail),
            (Fault::GivesNoSample, Verdict::Fail),
            (Fault::MakesNoEntity, Verdict::Inconclusive),
            (Fault::LosesObservations, Verdict::Inconclusive),
            (Fault::Silent, Verdict::Inconclusive),
            (Fault::NoUpperTester, Verdict::Inconclusive),
        ],
    ),
    (
        "TP-FRAG-2",
        &[
            (Fault::None, Verdict::Pass),
            (Fault::JoinsOverGap, Verdict::Fail),
            (Fault::EndsOverUnread, Verdict::Fail),
            (Fault::GivesNoSample, Verdict::Fail),
            (Fault::MakesNoEntity, Verdict::Inconclusive),
            (Fault::LosesObservations, Verdict::Inconclusive),
            (Fault::Silent, Verdict::Inconclusive),
            (Fault::NoUpperTester, Verdict::Inconclusive),
        ],
    ),
    (
        "TP-FRAG-3",
        &[
            (Fault::None, Verdict::Pass),
            (Fault::IgnoresMarkers, Verdict::Fail),
            (Fault::TakesGivenUp, Verdict::Fail),
            (Fault::DropsFragments, Verdict::Fail),
            (Fault::GivesNoSample, Verdict::Fail),
            (Fault::MakesNoEntity, Verdict::Inconclusive),
            (Fault::LosesObservations, Verdict::Inconclusive),
            (Fault::Silent, Verdict::Inconclusive),
            (Fault::NoUpperTester, Verdict::Inconclusive),
        ],
    ),
    (
        "TP-FRAG-4",
        &[
            (Fault::None, Verdict::Pass),
            (Fault::SharesNumbers, Verdict::Fail),
            (Fault::SharesFragments, Verdict::Fail),
            (Fault::GivesTwice, Verdict::Fail),
            (Fault::DropsFragments, Verdict::Fail),
            (Fault::GivesNoSample, Verdict::Fail),
            (Fault::MakesNoEntity, Verdict::Inconclusive),
            (Fault::LosesObservations, Verdict::Inconclusive),
            (Fault::Silent, Verdict::Inconclusive),
            (Fault::NoUpperTester, Verdict::Inconclusive),
        ],
    ),
    (
        "TP-JOIN-1",
        &[
            (Fault::None, Verdict::Pass),
            (Fault::LeaseInSeconds, Verdict::Pass),
            (Fault::StatesPriorities, Verdict::Pass),
            (Fault::KeepsFirst, Verdict::Pass),
            (Fault::OtherSizes, Verdict::Fail),
            (Fault::StatesNoSizes, Verdict::Fail),
            (Fault::OtherLease, Verdict::Fail),
            (Fault::PassesResolution, Verdict::Fail),
            (Fault::PriorityPassesResolution, Verdict::Fail),
            (Fault::SendsNothing, Verdict::Fail),
            (Fault::Silent, Verdict::Inconclusive),
            (Fault::NoUpperTester, Verdict::Inconclusive),
        ],
    ),
    (
        "TP-JOIN-2",
        &[
            (Fault::None, Verdict::Pass),
            (Fault::TakesAnyMember, Verdict::Fail),
            (Fault::GivesNoSample, Verdict::Inconclusive),
            (Fault::MakesNoEntity, Verdict::Inconclusive),
            (Fault::LosesObservations, Verdict::Inconclusive),
            (Fault::Silent, Verdict::Inconclusive),
            (Fault::NoUpperTester, Verdict::Inconclusive),
        ],
    ),
    (
        "TP-PUSH-1",
        &[
            (Fault::None, Verdict::Pass),
            (Fault::NamesWhole, Verdict::Pass),
            (Fault::NamesOther, Verdict::Fail),
            (Fault::NamesUndeclared, Verdict::Fail),
            (Fault::SendsOther, Verdict::Fail),
            (Fault::SendsNothing, Verdict::Fail),
            (Fault::NamesOneOfSeveral, Verdict::Inconclusive),
            (Fault::GivesNoSample, Verdict::Inconclusive),
            (Fault::MakesNoEntity, Verdict::Inconclusive),
            (Fault::LosesObservations, Verdict::Inconclusive),
            (Fault::Silent, Verdict::Inconclusive),
            (Fault::NoUpperTester, Verdict::Inconclusive),
        ],
    ),
    (
        "TP-PUSH-2",
        &[
            (Fault::None, Verdict::Pass),
            (Fault::NamesWhole, Verdict::Pass),
            (Fault::StatesNoQos, Verdict::Fail),
            (Fault::StatesOtherQos, Verdict::Fail),
            (Fault::SendsNothing, Verdict::Fail),
            (Fault::SharesBatch, Verdict::Inconclusive),
            (Fault::GivesNoSample, Verdict::Inconclusive),
            (Fault::MakesNoEntity, Verdict::Inconclusive),
            (Fault::LosesObservations, Verdict::Inconclusive),
            (Fault::Silent, Verdict::Inconclusive),
            (Fault::NoUpperTester, Verdict::Inconclusive),
        ],
    ),
    (
        "TP-DECL-1",
        &[
            (Fault::None, Verdict::Pass),
            (Fault::NamesWhole, Verdict::Pass),
            (Fault::NamesOther, Verdict::Fail),
            (Fault::NamesUndeclared, Verdict::Fail),
            (Fault::SendsNothing, Verdict::Fail),
            (Fault::NamesOneOfSeveral, Verdict::Inconclusive),
            (Fault::MakesNoEntity, Verdict::Inconclusive),
            (Fault::Silent, Verdict::Inconclusive),
            (Fault::NoUpperTester, Verdict::Inconclusive),
        ],
    ),
    (
        "TP-DECL-2",
        &[
            (Fault::None, Verdict::Pass),
            (Fault::LosesDeclared, Verdict::Fail),
            (Fault::GivesTwice, Verdict::Fail),
            (Fault::GivesNoSample, Verdict::Fail),
            (Fault::MakesNoEntity, Verdict::Inconclusive),
            (Fault::LosesObservations, Verdict::Inconclusive),
            (Fault::Silent, Verdict::Inconclusive),
            (Fault::NoUpperTester, Verdict::Inconclusive),
        ],
    ),
    (
        "TP-DECL-3",
        &[
            (Fault::None, Verdict::Pass),
            (Fault::NamesWhole, Verdict::Pass),
            (Fault::UndeclaresById, Verdict::Pass),
            (Fault::UndeclaresEmptyKey, Verdict::Pass),
            (Fault::UndeclaresOther, Verdict::Fail),
            (Fault::UndeclaresOtherKey, Verdict::Fail),
            (Fault::UndeclaresUnsaid, Verdict::Fail),
            (Fault::UndeclaresAll, Verdict::Fail),
            (Fault::RepeatsId, Verdict::Fail),
            (Fault::NamesOther, Verdict::Inconclusive),
            (Fault::NamesOneOfSeveral, Verdict::Inconclusive),
            (Fault::SendsNothing, Verdict::Inconclusive),
            (Fault::MakesNoEntity, Verdict::Inconclusive),
            (Fault::Silent, Verdict::Inconclusive),
            (Fault::NoUpperTester, Verdict::Inconclusive),
        ],
    ),
    (
        "TP-DECL-4",
        &[
            (Fault::None, Verdict::Pass),
            (Fault::KeepsUndeclared, Verdict::Fail),
            (Fault::GivesNoSample, Verdict::Fail),
            (Fault::UndeclaresUnsaid, Verdict::Pass),
            (Fault::MakesNoEntity, Verdict::Inconclusive),
            (Fault::LosesObservations, Verdict::Inconclusive),
            (Fault::Silent, Verdict::Inconclusive),
            (Fault::NoUpperTester, Verdict::Inconclusive),
        ],
    ),
    (
        "TP-DECL-5",
        &[
            (Fault::None, Verdict::Pass),
            (Fault::NamesWhole, Verdict::Pass),
            (Fault::UndeclaresById, Verdict::Pass),
            (Fault::UndeclaresEmptyKey, Verdict::Pass),
            (Fault::UndeclaresOther, Verdict::Fail),
            (Fault::UndeclaresOtherKey, Verdict::Fail),
            (Fault::UndeclaresUnsaid, Verdict::Fail),
            (Fault::UndeclaresAll, Verdict::Fail),
            (Fault::RepeatsId, Verdict::Fail),
            (Fault::NamesOther, Verdict::Inconclusive),
            (Fault::NamesOneOfSeveral, Verdict::Inconclusive),
            (Fault::SendsNothing, Verdict::Inconclusive),
            (Fault::MakesNoEntity, Verdict::Inconclusive),
            (Fault::Silent, Verdict::Inconclusive),
            (Fault::NoUpperTester, Verdict::Inconclusive),
        ],
    ),
    (
        "TP-DECL-6",
        &[
            (Fault::None, Verdict::Pass),
            (Fault::NamesWhole, Verdict::Pass),
            (Fault::UndeclaresById, Verdict::Pass),
            (Fault::UndeclaresEmptyKey, Verdict::Pass),
            (Fault::UndeclaresOther, Verdict::Fail),
            (Fault::UndeclaresOtherKey, Verdict::Fail),
            (Fault::UndeclaresUnsaid, Verdict::Fail),
            (Fault::UndeclaresAll, Verdict::Fail),
            (Fault::RepeatsId, Verdict::Fail),
            (Fault::NamesOther, Verdict::Inconclusive),
            (Fault::NamesOneOfSeveral, Verdict::Inconclusive),
            (Fault::SendsNothing, Verdict::Inconclusive),
            (Fault::MakesNoEntity, Verdict::Inconclusive),
            (Fault::Silent, Verdict::Inconclusive),
            (Fault::NoUpperTester, Verdict::Inconclusive),
        ],
    ),
    (
        "TP-REQ-1",
        &[
            (Fault::None, Verdict::Pass),
            (Fault::NamesWhole, Verdict::Pass),
            (Fault::GivesNothing, Verdict::Fail),
            (Fault::SendsNothing, Verdict::Fail),
            (Fault::AnswersOtherId, Verdict::Fail),
            (Fault::AnswersTwice, Verdict::Fail),
            (Fault::EndsFirst, Verdict::Fail),
            (Fault::EndsTwice, Verdict::Fail),
            (Fault::NeverEnds, Verdict::Fail),
            (Fault::NamesOther, Verdict::Fail),
            (Fault::NamesOneOfSeveral, Verdict::Inconclusive),
            (Fault::MakesNoEntity, Verdict::Inconclusive),
            (Fault::LosesObservations, Verdict::Inconclusive),
            (Fault::Silent, Verdict::Inconclusive),
            (Fault::NoUpperTester, Verdict::Inconclusive),
        ],
    ),
    (
        "TP-REQ-2",
        &[
            (Fault::None, Verdict::Pass),
            (Fault::NamesWhole, Verdict::Pass),
            (Fault::SendsNothing, Verdict::Fail),
            (Fault::NamesOther, Verdict::Fail),
            (Fault::NamesUndeclared, Verdict::Fail),
            (Fault::GivesNothing, Verdict::Fail),
            (Fault::GivesTwice, Verdict::Fail),
            (Fault::NeverEnds, Verdict::Fail),
            (Fault::NamesOneOfSeveral, Verdict::Inconclusive),
            (Fault::MakesNoEntity, Verdict::Inconclusive),
            (Fault::LosesObservations, Verdict::Inconclusive),
            (Fault::Silent, Verdict::Inconclusive),
            (Fault::NoUpperTester, Verdict::Inconclusive),
        ],
    ),
    (
        "TP-INT-1",
        &[
            (Fault::None, Verdict::Pass),
            (Fault::NamesWhole, Verdict::Pass),
            (Fault::NamesOther, Verdict::Fail),
            (Fault::NamesUndeclared, Verdict::Fail),
            (Fault::DeclaresUnmatched, Verdict::Fail),
            (Fault::AnswersOtherId, Verdict::Fail),
            (Fault::EndsFirst, Verdict::Fail),
            (Fault::NeverEnds, Verdict::Fail),
            (Fault::SendsNothing, Verdict::Fail),
            (Fault::NamesOneOfSeveral, Verdict::Inconclusive),
            (Fault::MakesNoEntity, Verdict::Inconclusive),
            (Fault::Silent, Verdict::Inconclusive),
            (Fault::NoUpperTester, Verdict::Inconclusive),
        ],
    ),
    (
        "TP-KE-1",
        &[
            (Fault::None, Verdict::Pass),
            (Fault::MatchesNotNone, Verdict::Fail),
            (Fault::MatchesAnyEnd, Verdict::Fail),
            (Fault::GivesNoSample, Verdict::Fail),
            (Fault::MakesNoEntity, Verdict::Inconclusive),
            (Fault::LosesObservations, Verdict::Inconclusive),
            (Fault::Silent, Verdict::Inconclusive),
            (Fault::NoUpperTester, Verdict::Inconclusive),
        ],
    ),
    (
        "TP-ROUTE-1",
        &[
            (Fault::None, Verdict::Pass),
            (Fault::NamesWhole, Verdict::Pass),
            (Fault::RoutesBack, Verdict::Fail),
            (Fault::RoutesUnmatched, Verdict::Fail),
            (Fault::SendsNothing, Verdict::Fail),
            (Fault::SendsOther, Verdict::Fail),
            (Fault::NamesOther, Verdict::Fail),
            (Fault::NamesUndeclared, Verdict::Fail),
            (Fault::NamesOneOfSeveral, Verdict::Inconclusive),
            (Fault::AnswersNoInterest, Verdict::Inconclusive),
            (Fault::Silent, Verdict::Inconclusive),
            (Fault::NoUpperTester, Verdict::Inconclusive),
        ],
    ),
    (
        "TP-ROUTE-2",
        &[
            (Fault::None, Verdict::Pass),
            (Fault::NamesWhole, Verdict::Pass),
            (Fault::SendsNothing, Verdict::Fail),
            (Fault::SendsOther, Verdict::Fail),
            (Fault::NamesOther, Verdict::Fail),
            (Fault::NamesUndeclared, Verdict::Fail),
            (Fault::AnswersOtherId, Verdict::Fail),
            (Fault::AnswersTwice, Verdict::Fail),
            (Fault::EndsFirst, Verdict::Fail),
            (Fault::EndsTwice, Verdict::Fail),
            (Fault::NeverEnds, Verdict::Fail),
            (Fault::NamesOneOfSeveral, Verdict::Inconclusive),
            (Fault::AnswersNoInterest, Verdict::Inconclusive),
            (Fault::Silent, Verdict::Inconclusive),
            (Fault::NoUpperTester, Verdict::Inconclusive),
        ],
    ),
    (
        "TP-ROUTE-3",
        &[
            (Fault::None, Verdict::Pass),
            (Fault::NamesWhole, Verdict::Pass),
            (Fault::KeepsUndeclared, Verdict::Fail),
            (Fault::NeedsUndeclaredKey, Verdict::Fail),
            (Fault::RoutesUnmatched, Verdict::Fail),
            (Fault::SendsNothing, Verdict::Fail),
            (Fault::SendsOther, Verdict::Fail),
            (Fault::AnswersNoInterest, Verdict::Inconclusive),
            (Fault::Silent, Verdict::Inconclusive),
            (Fault::NoUpperTester, Verdict::Inconclusive),
        ],
    ),
];

#[test]
fn every_case_passes_what_conforms_and_not_what_does_not() {
    let listed = cases(&answers()).unwrap();
    let judged: Vec<&str> = VERDICTS.iter().map(|(id, _)| *id).collect();
    let listed: Vec<&str> = listed.iter().map(|case| case.id.as_str()).collect();
    assert_eq!(judged, listed, "every case of the suite is judged here");
    for (id, faults) in VERDICTS {
        assert!(
            faults.iter().any(|(_, verdict)| *verdict == Verdict::Fail),
            "{id}"
        );
        for (fault, verdict) in *faults {
            let result = run(id, *fault);
            assert_eq!(
                result.verdict, *verdict,
                "{id} {fault:?}: {:#?}",
                result.log
            );
        }
    }
}

#[test]
fn a_run_asks_the_upper_tester_to_reset_before_it_ends() {
    for (id, _) in VERDICTS {
        let result = run(id, Fault::None);
        let mut sent = result
            .records
            .iter()
            .filter_map(|record| match &record.event {
                TestLogEvent::MessageSent { value, .. } => Some(json::write(value)),
                _ => None,
            });
        let last = sent.next_back().expect("a message sent");
        assert!(last.contains("reset"), "{id}: {last}");
    }
}

/// `crate::execute` holds a send that has no link yet against the test system.
#[test]
fn a_case_sends_on_a_link_it_does_not_dial_once_something_arrived_on_it() {
    let mut sent_on = 0;
    for (id, faults) in VERDICTS {
        let prepared = prepared(id);
        let links = prepared.links().iter();
        let accepted = links.filter(|link| link.end == ComponentEnd::Accepts);
        // A component names its port as the configuration names the link's.
        let accepted: Vec<&str> = accepted.map(|link| link.name.as_str()).collect();
        for (fault, _) in *faults {
            let result = run(id, *fault);
            for link in &accepted {
                let mut heard = false;
                for record in &result.records {
                    match &record.event {
                        TestLogEvent::MessageDetected { port, .. } if port == link => heard = true,
                        TestLogEvent::MessageSent { port, .. } if port == link => {
                            assert!(heard, "{id} {fault:?}: {link}");
                            sent_on += 1;
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    assert!(sent_on > 0, "a case sends on a link it accepts");
}

#[test]
fn a_link_has_the_control_port_of_its_component() {
    let control = |id: &str| {
        let case = executable(&prepared(id)).unwrap();
        let control = case.links[0].control.as_ref();
        control.map(|control| control.port.clone())
    };
    assert_eq!(control("TP-BATCH-1").as_deref(), Some("ac"));
    assert_eq!(control("TP-SN-1"), None);
}

#[test]
fn a_control_port_that_does_not_say_its_link_is_refused() {
    const PATH: &str = "ats/configurations/tp_batch_1_configuration.scxml";
    let (_, committed) = DOCUMENTS.iter().find(|(path, _)| *path == PATH).unwrap();
    // The component has one port more, of the type `of`.
    let beside = |of: &str| {
        let port = r#"<sce:system-port id="ac" type="AcPort"/>"#;
        let map = r#"<sce:map component="mtc" port="ac" system-port="ac"/>"#;
        assert!(committed.contains(port) && committed.contains(map));
        let other = format!(r#"{port}<sce:system-port id="other" type="{of}"/>"#);
        let mapped = format!(r#"{map}<sce:map component="mtc" port="other" system-port="other"/>"#);
        let text = committed.replace(port, &other).replace(map, &mapped);
        let source = Source::parse(PATH, text.leak(), "test-configuration").unwrap();
        Setting::read(&source).unwrap().control_of("link")
    };
    for of in ["AcPort", "WirePort"] {
        let refused = beside(of).err().expect("a refusal");
        assert!(refused.contains("not one link"), "{of}: {refused}");
    }
    assert!(beside("TmpPort").unwrap().is_some());
}

/// The sizes a Join states by leaving them out are 32 bits, 32 bits and 8192.
#[test]
fn a_join_without_sizes_states_the_default_ones() {
    let mut pics = pics("pico");
    let mut verdict = |item: &str, value: &str| {
        pics.insert(item.to_string(), PicsAnswer::Value(value.to_string()));
        let prepared = prepare("TP-JOIN-1", &pics, &environment()).unwrap();
        recorded_of(&prepared, Fault::StatesNoSizes).0
    };
    for (item, value, expected) in [
        ("T-BATCH-MCAST", "8192", Verdict::Pass),
        ("T-RID-RES", "16", Verdict::Fail),
    ] {
        let result = verdict(item, value);
        assert_eq!(result.verdict, expected, "{item}: {:#?}", result.log);
    }
}

#[test]
fn an_id_of_a_request_past_the_agreed_resolution_fails() {
    let mut pics = pics("pico");
    let mut verdict = |bits: &str| {
        pics.insert("T-RID-RES".to_string(), PicsAnswer::Value(bits.to_string()));
        let prepared = prepare("TP-REQ-2", &pics, &environment()).unwrap();
        recorded_of(&prepared, Fault::None).0
    };
    // The made implementation's id is 300.
    for (bits, expected) in [("8", Verdict::Fail), ("16", Verdict::Pass)] {
        let result = verdict(bits);
        assert_eq!(result.verdict, expected, "{bits}: {:#?}", result.log);
    }
}

/// A clock that does not move, which a replay does not wait for.
struct Still;

impl Clock for Still {
    fn elapsed(&self) -> Duration {
        Duration::ZERO
    }
}

#[test]
fn the_record_of_a_run_replays_to_its_verdict() {
    let replay = |id: &str, record: &Record| {
        let mut records = 0;
        let outcome = crate::run(
            &prepared(id),
            Over::Recorded(record),
            Arc::new(Still),
            &mut |_| records += 1,
            &Cancel::default(),
        );
        (outcome, records)
    };
    for (id, faults) in VERDICTS {
        for (fault, _) in *faults {
            let (result, record) = recorded(id, *fault);
            let (outcome, records) = replay(id, &record);
            let Outcome::Judged {
                verdict,
                record: again,
                ..
            } = outcome
            else {
                panic!("{id} {fault:?}: {outcome:?}");
            };
            assert_eq!((verdict, &again), (result.verdict, &record), "{id}");
            // The head stands before the records of the run.
            assert_eq!(records, result.records.len() + 1, "{id}");
        }
    }
    let (_, other) = recorded("TP-INIT-1", Fault::None);
    let (outcome, _) = replay("TP-INIT-2", &other);
    let of_record = matches!(&outcome, Outcome::TestSystem { at: At::Record, .. });
    assert!(of_record, "{outcome:?}");
}

#[test]
fn an_executable_carries_what_its_documents_say() {
    let prepared = prepared("TP-OPEN-1");
    let case = executable(&prepared).unwrap();
    assert_eq!(case.suite, "zenoh_conformance");
    assert_eq!(case.test_case.name, prepared.test_case());
    assert_eq!(case.guard, prepared.entry().guard);
    let [link] = &case.links[..] else {
        panic!("one link");
    };
    assert_eq!(
        (link.port.as_str(), link.inbound.as_str()),
        ("link", "stream_batch")
    );
    let channel = case.upper_tester.unwrap();
    assert_eq!(
        (channel.port.as_str(), channel.inbound.as_str()),
        ("ut", "tmp_upper")
    );
    let limit = Structure::committed().unwrap().tmp.limits.message;
    assert_eq!(u64::from(channel.max_octets), limit);
    let read: Vec<&String> = prepared.parameters().keys().collect();
    let mut declared = case.test_case.module_parameters.clone();
    declared.sort();
    assert_eq!(declared.iter().collect::<Vec<_>>(), read);
}

#[test]
fn a_message_of_a_record_is_a_codec_s_octets() {
    let octets = TracePayload::Octets(vec![0, 0]);
    let read = input("link", "stream_batch", &octets);
    assert!(matches!(read, Ok(Crossing::Octets { type_name, .. }) if type_name == "stream_batch"));
    assert!(input("link", "none", &octets).is_err());
    let value = TracePayload::Value(Value::Bool(true));
    let refused = input("link", "stream_batch", &value).unwrap_err();
    assert!(
        refused.reason().contains("recorded as its octets"),
        "{refused}"
    );
    assert!(input("link", "none", &value).is_err());
    let closed = |text: &str| {
        let value = TracePayload::Value(json::parse(text).unwrap());
        input("ac", control::LINK_CLOSED, &value)
    };
    let read = closed(r#"{"how":"eof"}"#);
    let of_schema =
        matches!(&read, Ok(Crossing::Value(read)) if read.type_name() == "ac_link_closed");
    assert!(of_schema, "{read:?}");
    assert!(closed(r#"{"how":"other"}"#).is_err());
    assert!(input("ac", control::LINK_CLOSED, &octets).is_err());
    assert!(decode("none", &[]).is_none());
    assert!(decode("stream_batch", &[1]).unwrap().is_err());
    let read = decode("stream_batch", &[0, 0]).unwrap().unwrap();
    assert_eq!(encode(&read), Some(Ok(vec![0, 0])));
    assert!(codec("tmp/tmp_result.scxml").is_err());
}

#[test]
fn a_configuration_that_does_not_hold_together_is_refused() {
    let read = |body: &str| {
        let imports = r#"
            <sce:import kind="test-component" src="../components/tp_init_1_lt.scxml" as="Lt"/>
            <sce:import kind="test-port-type" src="../ports/tmp_port.scxml" as="Tmp"/>
            <sce:import kind="test-port-type" src="../ports/coord_port.scxml" as="Coord"/>"#;
        let body = format!("{imports}{body}");
        let kind = "test-configuration";
        Setting::read(&source::tests::written(
            "ats/configurations",
            kind,
            "",
            &body,
        ))
    };
    let whole = r#"<sce:mtc type="Lt"/><sce:system-port id="ut" type="Tmp"/>
                   <sce:system-port id="to" type="Coord"/>
                   <sce:map component="mtc" port="ut" system-port="ut"/>"#;
    let setting = read(whole).unwrap();
    assert_eq!(setting.configuration.mtc_type, "Lt");
    assert_eq!(setting.configuration.mappings.len(), 1);
    assert_eq!(setting.inbound("ut").as_deref(), Ok("tmp_upper"));
    assert_eq!(setting.inbound("to").as_deref(), Ok("coord_sync"));
    assert!(setting
        .inbound("none")
        .unwrap_err()
        .contains("no system port"));
    for (from, to, why) in [
        (
            "system-port=\"ut\"",
            "system-port=\"x\"",
            "x is no system port",
        ),
        ("\"mtc\"", "\"other\"", "does not create"),
        (
            "<sce:mtc type=\"Lt\"/>",
            "<sce:ptc type=\"Lt\"/>",
            "<ptc> is no part",
        ),
        ("type=\"Lt\"", "type=\"Tmp\"", "not test-component"),
    ] {
        let refused = read(&whole.replace(from, to)).unwrap_err();
        assert!(refused.contains(why), "{refused}");
    }
}
