// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A test case written by hand, which the tests of this crate run live and from a record.

use std::cell::RefCell;
use std::net::SocketAddr;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use sce_rust_runtime::json::Value;
use sce_rust_runtime::test::{
    canonical, CodecRefusal, Codecs, ComponentContext, ComponentMachine, Configuration, Crossing,
    Endpoint, Message, ModuleParameters, Queued, TestCase, TracePayload, TraceRefusal,
};
use wz_conformance_run::{
    execute, At, Cancel, Channel, Clock, ComponentEnd, Executable, LogRecord, Outcome, Over,
    TapSpan, TestLink, TestLinkPixit, Verdict,
};

/// The codec type of every message of the case.
pub const FRAME: &str = "Frame";
/// The octet the implementation answers the test link with when it conforms.
pub const CONFORMS: u8 = 7;
/// The octet the codec of the case refuses.
const NO_CODE: u8 = 0xff;

fn frame(octets: &[u8]) -> Message {
    Message::new("frame", octets.to_vec(), FRAME, |octets: &Vec<u8>| {
        Value::Array(octets.iter().map(|o| canonical::integer(*o)).collect())
    })
}

fn decode(type_name: &str, octets: &[u8]) -> Option<Result<Message, CodecRefusal>> {
    (type_name == FRAME).then(|| {
        if octets.contains(&NO_CODE) {
            Err("no code".to_string())
        } else {
            Ok(frame(octets))
        }
    })
}

fn encode(message: &Message) -> Option<Result<Vec<u8>, CodecRefusal>> {
    message.value_as::<Vec<u8>>().cloned().map(Ok)
}

fn inputs(
    system_port: &str,
    type_name: &str,
    payload: &TracePayload,
) -> Result<Crossing, TraceRefusal> {
    match payload {
        TracePayload::Octets(octets) if type_name == FRAME => Ok(Crossing::Octets {
            type_name: type_name.to_string(),
            octets: octets.clone(),
        }),
        _ => Err(TraceRefusal::not_an_input(system_port, type_name, &[])),
    }
}

/// The lower tester's component: it greets the upper tester, sends on the test link once it is
/// answered, and judges what the implementation answers there, octets its codec does not read among
/// it. Its timer runs from the start, and
/// it goes on after its time as if nothing had been.
#[derive(Default)]
struct Lower {
    context: Option<ComponentContext>,
    ended: bool,
}

impl ComponentMachine for Lower {
    fn start(&mut self, context: ComponentContext) {
        context.start_timer("patience", 1_000_000);
        context.send("ut", frame(&[1]));
        self.context = Some(context);
    }

    fn deliver_snapshot(&mut self) {
        let context = self.context.as_ref().expect("a started machine");
        if context.snapshot_present("ut") {
            context.receive("ut");
            context.send("wire", frame(&batch(&[5])));
        } else if context.with_snapshot("wire", |head| matches!(head, Some(Queued::Unreadable(_))))
        {
            context.receive_any("wire");
            context.setverdict(Verdict::Fail, "octets that are no answer");
            self.ended = true;
        } else if context.snapshot_present("wire") {
            let answer = context.receive("wire");
            let conforms = answer.value_as::<Vec<u8>>() == Some(&batch(&[CONFORMS]));
            let verdict = if conforms {
                Verdict::Pass
            } else {
                Verdict::Fail
            };
            context.setverdict(verdict, "the answer");
            self.ended = true;
        } else if context.timed_out("patience") {
            context.timeout("patience");
        }
    }

    fn terminated(&self) -> bool {
        self.ended
    }
}

/// `body` with its length before it, as a batch of the test link.
pub fn batch(body: &[u8]) -> Vec<u8> {
    let length = u16::try_from(body.len()).expect("a body a length holds");
    let mut octets = length.to_le_bytes().to_vec();
    octets.extend_from_slice(body);
    octets
}

/// The case `case` of the suite `suite`, whose lower tester takes `end` of the test link: it dials
/// the implementation at `address`, or accepts its dial there.
fn case(end: ComponentEnd, address: SocketAddr) -> Executable {
    let locator = |of: ComponentEnd| (of == end).then(|| format!("tcp/{address}"));
    let of_type = |ids: &[&str]| {
        let ids = ids.iter().map(ToString::to_string).collect();
        [("Lower".to_string(), ids)].into_iter().collect()
    };
    let map = |port: &str, system: &str| (Endpoint::new("mtc", port), system.to_string());
    Executable {
        suite: "suite".to_string(),
        test_case: TestCase {
            name: "case".to_string(),
            description: None,
            configuration: Configuration {
                mtc_type: "Lower".to_string(),
                ports_of_type: of_type(&["ut", "wire"]),
                timers_of_type: of_type(&["patience"]),
                mappings: vec![map("ut", "ut"), map("wire", "link")],
                ..Configuration::default()
            },
            machines: Arc::new(|_| Some(Box::new(Lower::default()))),
            module_parameters: Vec::new(),
            system_ports: Vec::new(),
            inputs,
            codecs: Codecs { decode, encode },
        },
        guard: Duration::from_secs(60),
        module_parameters: ModuleParameters::default(),
        upper_tester: Some(Channel {
            port: "ut".to_string(),
            inbound: FRAME.to_string(),
            max_octets: 16,
        }),
        links: vec![TestLink {
            port: "link".to_string(),
            end,
            place: TestLinkPixit {
                lt_locator: locator(ComponentEnd::Accepts),
                iut_locator: locator(ComponentEnd::Dials),
                ..TestLinkPixit::default()
            },
            inbound: FRAME.to_string(),
            control: None,
        }],
    }
}

/// What the clock of a run reads as the run begins, in microseconds.
pub const BEGINS_AT: u64 = 5_000_000;

/// A clock that moves by a microsecond each time it is read and not between: no two arrivals have
/// one instant, which a replay would hand the case at once, and no timer of the case is reached.
struct Counts(AtomicU64);

impl Clock for Counts {
    fn elapsed(&self) -> Duration {
        Duration::from_micros(self.0.fetch_add(1, Ordering::SeqCst))
    }
}

/// The log a run hands: each line, and where its message crossed.
pub type Log = Vec<(String, Option<TapSpan>)>;

/// The case run to its end `over` what is given, on a clock of its own, its lower tester at `end`
/// of the test link, whose accepting end is at `address`.
pub fn run(
    end: ComponentEnd,
    address: SocketAddr,
    over: Over<'_>,
    cancel: &Cancel,
) -> (Outcome, Log) {
    // Shared by no other thread, so a log that had to go to one would not be taken.
    let handed = Rc::new(RefCell::new(Log::new()));
    let kept = Rc::clone(&handed);
    let outcome = run_telling(end, address, over, cancel, &mut move |record| {
        kept.borrow_mut()
            .push((record.json.to_string(), record.octets));
    });
    let handed = handed.take();
    (outcome, handed)
}

/// The case run as [`run`] runs it, its log handed to `log`.
pub fn run_telling(
    end: ComponentEnd,
    address: SocketAddr,
    over: Over<'_>,
    cancel: &Cancel,
    log: &mut dyn FnMut(LogRecord<'_>),
) -> Outcome {
    let clock = Arc::new(Counts(AtomicU64::new(BEGINS_AT)));
    execute(case(end, address), over, clock, log, cancel)
}

pub fn verdict(outcome: &Outcome) -> Verdict {
    match outcome {
        Outcome::Judged { verdict, .. } => *verdict,
        other => panic!("not judged: {other:?}"),
    }
}

/// Where and why the test system failed.
pub fn failed(outcome: &Outcome) -> (&At, &str) {
    match outcome {
        Outcome::TestSystem { at, why, .. } => (at, why),
        other => panic!("no failure of the test system: {other:?}"),
    }
}
