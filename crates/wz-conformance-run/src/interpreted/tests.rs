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

use crate::catalog::tests::{environment, pics};
use crate::catalog::{cases, prepare};
use crate::{At, Cancel, Clock, Outcome, Over, Record, Verdict};

use super::*;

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
    /// It makes no subscriber.
    RefusesSubscriber,
    /// Its subscriber gets no sample.
    GivesNoSample,
    /// It takes a Frame of a sequence number it had.
    TakesRepeated,
    /// It leaves the last Fragment out of the message its Fragments carry.
    CutsFragments,
    /// It drops what it had of a message at its last Fragment.
    DropsFragments,
    /// A chunk `**` of its key expressions matches at least one chunk.
    MatchesNotNone,
    /// A chunk `**` of its key expressions ends them.
    MatchesAnyEnd,
    /// The upper tester could not hold what it observed.
    LosesObservations,
    /// The upper tester does not answer.
    NoUpperTester,
}

/// A client of a pico-family build that dials when it is told to, and the upper tester beside it.
/// Its octets are written here by hand, by no codec of the suite.
struct Implementation {
    fault: Fault,
    /// What it has sent and the lower tester has not taken, each with its instant.
    sent: Vec<(Instant, &'static str, Vec<u8>)>,
    /// The key expression of its subscriber, whose handle is 2.
    subscribed: String,
    /// The sequence number of the last Frame or Fragment it took.
    taken: u8,
    /// The bytes of the Fragments of a message that has not ended.
    fragments: Vec<u8>,
}

const ZID: [u8; 4] = [1, 2, 3, 4];
/// The resolutions and the batch size of the InitSyn: 32 bits each, and 2048.
const SIZES: [u8; 3] = [0x0a, 0x00, 0x08];
const COOKIE: usize = 32;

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
        self.says("link", now, batch);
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

    /// Indicates the sample of the Push `message` where the subscriber's key expression matches.
    fn takes_push(&mut self, message: &[u8], now: Instant) {
        const PUSH_OF_A_NAME: u8 = 0x3d;
        const PUT: u8 = 0x01;
        assert_eq!(message[..2], [PUSH_OF_A_NAME, 0]);
        let (key, body) = message[3..].split_at(usize::from(message[2]));
        assert_eq!(body[0], PUT);
        let (length, payload) = match body[1] {
            short @ 0..0x80 => (usize::from(short), &body[2..]),
            low => (
                usize::from(low & 0x7f) | (usize::from(body[2]) << 7),
                &body[3..],
            ),
        };
        let key = std::str::from_utf8(key).unwrap();
        let payload = match self.fault {
            Fault::CutsFragments => payload,
            _ => &payload[..length],
        };
        if self.fault == Fault::GivesNoSample || !self.matches(key) {
            return;
        }
        let count = u16::try_from(payload.len()).unwrap().to_be_bytes();
        let count: &[u8] = match count {
            [0, few @ 0..24] => &[0x40 | few],
            [high, low] => &[0x59, high, low],
        };
        let (at, report) = (text("at_ns"), text("report"));
        let (keyexpr, of) = (text("keyexpr"), text("payload"));
        let (subscriber, kind) = (text("subscriber"), text("sample_kind"));
        let (sample, key) = (text("SAMPLE"), text(key));
        let sample: [&[u8]; 9] = [
            &[0xa1],
            &sample,
            &[0xa4],
            &keyexpr,
            &key,
            &of,
            count,
            payload,
            &subscriber,
        ];
        let sample = [&sample.concat(), &[2][..], &kind, &[0]].concat();
        self.answers(now, "indication", &[&[0xa2], &at, &[7], &report, &sample]);
    }

    fn matches(&self, key: &str) -> bool {
        let Some((before, after)) = self.subscribed.split_once("**") else {
            return self.subscribed == key;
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
            let record: [&[u8]; 5] = [&[0xa2], &version, &[3], &name, &text("made")];
            self.answers(now, "hello_reply", &record);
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
            if self.fault == Fault::RefusesSubscriber {
                return self.confirms(now, number, 5);
            }
            let keyexpr = after("keyexpr").unwrap();
            let keyexpr = &keyexpr[1..][..usize::from(keyexpr[0] & 0x1f)];
            self.subscribed = String::from_utf8(keyexpr.to_vec()).unwrap();
            self.confirms_made(now, number, 2);
            if self.fault == Fault::LosesObservations {
                let (at, count) = (text("at_ns"), text("count"));
                let record: [&[u8]; 5] = [&[0xa2], &at, &[7], &count, &[1]];
                self.answers(now, "observations_lost", &record);
            }
        } else if holds("reset") {
            self.confirms(now, number, 0);
        }
    }

    fn receives(&mut self, message: &[u8], now: Instant) {
        const INIT_ACK: u8 = 0x21;
        const OPEN_ACK: u8 = 0x22;
        const CLOSE: u8 = 0x03;
        const FRAME: u8 = 0x05;
        const FRAGMENT: u8 = 0x06;
        const MORE: u8 = 0x40;
        match message[0] & 0x1f {
            CLOSE => return self.confirms(now, 1, 5),
            _ if message[0] & 0x3f == OPEN_ACK => return self.confirms_made(now, 1, 1),
            FRAME | FRAGMENT if message[1] == self.taken && self.fault != Fault::TakesRepeated => {
                return;
            }
            FRAME => {
                self.taken = message[1];
                return self.takes_push(&message[2..], now);
            }
            FRAGMENT => {
                self.taken = message[1];
                let ends = message[0] & MORE == 0;
                if !ends || self.fault != Fault::CutsFragments {
                    self.fragments.extend_from_slice(&message[2..]);
                }
                if ends {
                    let whole = std::mem::take(&mut self.fragments);
                    if self.fault != Fault::DropsFragments {
                        self.takes_push(&whole, now);
                    }
                }
                return;
            }
            _ => {}
        }
        assert_eq!(message[0] & 0x3f, INIT_ACK);
        let zid = 3 + usize::from(message[2] >> 4) + 1;
        let resolution = message[zid];
        let cookie = zid + 4;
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

/// A text of fewer than 24 bytes in CBOR.
fn text(text: &str) -> Vec<u8> {
    let mut octets = vec![0x60 | u8::try_from(text.len()).unwrap()];
    octets.extend(text.bytes());
    octets
}

impl SystemAdapter for Implementation {
    fn send(&mut self, system_port: &str, crossing: &Crossing, now: Instant) {
        let Crossing::Octets { octets, .. } = crossing else {
            panic!("a message of a codec crosses as its octets");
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
            if *at <= now {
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

fn prepared(id: &str) -> Prepared {
    prepare(id, &pics("pico"), &environment()).unwrap()
}

/// The run of the test case of `id`, and what crossed in it.
fn recorded(id: &str, fault: Fault) -> (TestCaseResult, Record) {
    let case = executable(&prepared(id)).unwrap();
    let implementation = Implementation {
        fault,
        sent: Vec::new(),
        subscribed: String::new(),
        taken: 0,
        fragments: Vec::new(),
    };
    let codecs = case.test_case.codecs;
    let recorder = RecordingAdapter::wrapping(Box::new(implementation), codecs);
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
        "TP-SN-1",
        &[
            (Fault::None, Verdict::Pass),
            (Fault::TakesRepeated, Verdict::Fail),
            (Fault::GivesNoSample, Verdict::Fail),
            (Fault::RefusesSubscriber, Verdict::Inconclusive),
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
            (Fault::RefusesSubscriber, Verdict::Inconclusive),
            (Fault::LosesObservations, Verdict::Inconclusive),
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
            (Fault::RefusesSubscriber, Verdict::Inconclusive),
            (Fault::LosesObservations, Verdict::Inconclusive),
            (Fault::Silent, Verdict::Inconclusive),
            (Fault::NoUpperTester, Verdict::Inconclusive),
        ],
    ),
];

#[test]
fn every_case_passes_what_conforms_and_not_what_does_not() {
    let listed = cases(&pics("pico")).unwrap();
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
