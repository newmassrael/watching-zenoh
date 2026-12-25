// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The run of one test case to its end, over the implementation or over a record.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use sce_rust_runtime::test::{
    LogKind, ModuleParameters, Recorded, RecordingAdapter, SystemAdapter, TestCase, TestCaseResult,
    TestCaseRun, TraceAdapter, Verdict,
};
use wz_conformance_lt::adapter::{AdapterControl, Environment, LiveAdapter};
use wz_conformance_lt::cancel::Cancel;
use wz_conformance_lt::clock::{instant_of, Clock};
use wz_conformance_lt::fault::{Ended, Fault, Faults, Opening, Unopened, Unsent};
use wz_conformance_lt::pixit::{ComponentEnd, TestLinkPixit};
use wz_conformance_lt::stream_link::WriteRefused;
use wz_conformance_lt::tap::{Crossings, Tap};

use crate::log::{head, lines, LogRecord};
use crate::record::Record;
use crate::watch::{Seen, Watched};

/// How long a live run waits for an input, on the host's clock, before it reads the caller's
/// clock again.
const TICK: Duration = Duration::from_millis(5);

/// How long a dial of a live run may take, on the caller's clock.
const DIAL_WITHIN: Duration = Duration::from_secs(10);

/// A test case as it is executed: the machines its generated unit makes, and what the test
/// system carries for it.
pub struct Executable {
    /// The suite's name, in the log and in a record.
    pub suite: String,
    /// The test case.
    pub test_case: TestCase,
    /// The most time it runs, on the run's clock.
    pub guard: Duration,
    /// The module parameters its components read, each with its value.
    pub module_parameters: ModuleParameters,
    /// The channel to the upper tester, if the case has one.
    pub upper_tester: Option<Channel>,
    /// The test links.
    pub links: Vec<TestLink>,
}

/// The channel of the test management protocol.
pub struct Channel {
    /// Its system port.
    pub port: String,
    /// The codec type of what the upper tester sends.
    pub inbound: String,
    /// The most octets of one message.
    pub max_octets: u32,
}

/// A test link of the lower tester.
pub struct TestLink {
    /// Its system port, by which a tap and the log name it.
    pub port: String,
    /// The end the lower tester takes.
    pub end: ComponentEnd,
    /// Where the test environment places it.
    pub place: TestLinkPixit,
    /// The codec type of what the implementation sends.
    pub inbound: String,
    /// Its adapter control port, if the configuration maps one.
    pub control: Option<AdapterControl>,
}

/// What a test case runs over.
pub enum Over<'a> {
    /// The implementation, over its test links, and the upper tester that listens at `upper`.
    Live {
        /// The upper tester's address. A case with no upper tester does not read it.
        upper: SocketAddr,
        /// What is told of the octets of every link and of the upper tester's channel.
        tap: Option<Arc<dyn Tap>>,
    },
    /// The record of an earlier run: nothing is opened, and the clock is not waited on.
    Recorded(&'a Record),
}

/// How the run of a test case ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The test case ran to its verdict.
    Judged {
        /// The verdict.
        verdict: Verdict,
        /// The run's instant at its end.
        ended_at: Duration,
        /// For the verdict `error`, what went wrong: a codec that refused a message, the guard,
        /// or an error of the test case itself.
        error: Option<String>,
        /// What crossed.
        record: Record,
    },
    /// The run was cancelled, and there is no verdict.
    Cancelled {
        /// What crossed until then.
        record: Record,
    },
    /// The test system failed, and there is no verdict.
    TestSystem {
        /// Where.
        at: At,
        /// Why.
        why: String,
        /// What crossed until then.
        record: Record,
    },
}

/// The part of the test system that failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum At {
    /// The upper tester was not reached, or its channel ended before the test case did.
    UpperTester,
    /// The test link of this name could not be opened.
    Link(String),
    /// The tap refused octets of the link or channel of this name.
    Tap(String),
    /// The test case asked for what the test system does not carry.
    Suite,
    /// The record is none of this test case, or the test case no longer sends what it holds.
    Record,
}

/// Run `case` to its end `over` the implementation or a record, and hand its log to `log`, a
/// record at a time, on the calling thread.
///
/// The run's instant 0 is what `clock` reads when this is called: the instants of the log and of
/// the tap count from it. A live run is timed by `clock` alone. `cancel` ends the run whatever
/// `clock` reads, and closes its links and its channel before this returns.
pub fn execute(
    case: Executable,
    over: Over<'_>,
    clock: Arc<dyn Clock>,
    log: &mut dyn FnMut(LogRecord<'_>),
    cancel: &Cancel,
) -> Outcome {
    let since = clock.elapsed();
    let upper = match &over {
        Over::Live { upper, .. } if case.upper_tester.is_some() => Some(*upper),
        _ => None,
    };
    let first = head(&case.suite, &case.test_case.name, upper, since);
    log(LogRecord {
        json: &first,
        octets: None,
    });
    let ran = match over {
        _ if cancel.is_cancelled() => Err(None),
        Over::Live { upper, tap } => {
            let clock = Arc::new(FromZero { clock, since });
            live(&case, upper, tap, clock, cancel).map_err(|unopened| Some(blamed(unopened)))
        }
        Over::Recorded(record) => replayed(&case, record).map_err(|why| Some((At::Record, why))),
    };
    let (adapter, watch) = match ran {
        Ok(ran) => ran,
        Err(failure) => {
            let record = Record::of(&case.suite, &case.test_case.name, &Recorded::default());
            return match failure {
                Some((at, why)) if !cancel.is_cancelled() => {
                    Outcome::TestSystem { at, why, record }
                }
                _ => Outcome::Cancelled { record },
            };
        }
    };
    let ran = run(&case, adapter, &watch, cancel);

    let crossed = watch
        .crossings
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let until = ran.seen.stopped_at();
    let configuration = &case.test_case.configuration;
    for (json, octets) in lines(&ran.result.records, until, configuration, &crossed) {
        log(LogRecord {
            json: &json,
            octets,
        });
    }

    let record = Record::of(&case.suite, &case.test_case.name, &ran.recorded);
    if ran.cancelled {
        return Outcome::Cancelled { record };
    }
    if let Some((at, why)) = watch.failure(until.is_some()) {
        return Outcome::TestSystem { at, why, record };
    }
    if let Some(why) = watch.replays.and_then(|held| held.parted(&ran.recorded)) {
        return Outcome::TestSystem {
            at: At::Record,
            why,
            record,
        };
    }
    let errors = ran.result.log.iter();
    Outcome::Judged {
        verdict: ran.result.verdict,
        ended_at: Duration::from_micros(ran.result.ended_at.unsigned_abs()),
        error: errors
            .filter(|line| line.kind == LogKind::Error)
            .map(|line| line.detail.clone())
            .next(),
        record,
    }
}

/// The caller's clock, read from the run's instant 0.
struct FromZero {
    clock: Arc<dyn Clock>,
    since: Duration,
}

impl Clock for FromZero {
    fn elapsed(&self) -> Duration {
        self.clock.elapsed().saturating_sub(self.since)
    }
}

/// What is read of a run beside its result.
struct Watch<'a> {
    /// The adapter's faults; none ever in a replay.
    faults: Faults,
    crossings: Crossings,
    /// The upper tester's system port.
    upper: Option<String>,
    /// The record a replay is held to.
    replays: Option<&'a Record>,
}

impl Watch<'_> {
    /// The failure of the test system, if there is one. `stopped` says the run did not reach its
    /// end: an upper tester that leaves as the test case ends has done its part.
    fn failure(&self, stopped: bool) -> Option<(At, String)> {
        failure(&self.faults, self.upper.as_deref(), stopped)
    }
}

/// The first of `faults` that is the test system's failure.
fn failure(faults: &Faults, upper: Option<&str>, stopped: bool) -> Option<(At, String)> {
    let faults = faults.lock().unwrap_or_else(PoisonError::into_inner);
    faults.iter().find_map(|fault| {
        let at = blame(fault, upper, stopped)?;
        Some((at, fault.to_string()))
    })
}

/// The part of the test system `fault` is a failure of; none for what the implementation did to
/// the test link, which the test case judges.
fn blame(fault: &Fault, upper: Option<&str>, stopped: bool) -> Option<At> {
    let is_upper = |port: &str| upper == Some(port);
    match fault {
        Fault::Unopened(unopened) => Some(opening(&unopened.what)),
        Fault::Untapped { port, .. } => Some(At::Tap(port.clone())),
        Fault::Ended { port, .. } if is_upper(port) => stopped.then_some(At::UpperTester),
        Fault::Ended { how, .. } => match how {
            Ended::Closed(_) => None,
            Ended::Overlong { .. } => Some(At::Suite),
        },
        Fault::Unsent { port, why } => match why {
            Unsent::NotHeld
            | Unsent::Value(_)
            | Unsent::Octets(_)
            | Unsent::Unknown(_)
            | Unsent::Refused(
                WriteRefused::FirstWriteEmpty
                | WriteRefused::SecondWriteEmpty { .. }
                | WriteRefused::Overlong { .. },
            ) => Some(At::Suite),
            Unsent::BeforeDial
            | Unsent::AfterClose
            | Unsent::AfterFailure
            | Unsent::Refused(WriteRefused::Cancelled | WriteRefused::Io(_)) => {
                is_upper(port).then_some(At::UpperTester)
            }
        },
    }
}

fn opening(what: &Opening) -> At {
    match what {
        Opening::UpperTester => At::UpperTester,
        Opening::Link(port) => At::Link(port.clone()),
    }
}

fn blamed(unopened: Unopened) -> (At, String) {
    (opening(&unopened.what), unopened.to_string())
}

/// The adapter of a live run of `case`, its links listening and its upper tester dialled.
fn live<'a>(
    case: &Executable,
    upper: SocketAddr,
    tap: Option<Arc<dyn Tap>>,
    clock: Arc<dyn Clock>,
    cancel: &Cancel,
) -> Result<(Box<dyn SystemAdapter>, Watch<'a>), Unopened> {
    let mut adapter = LiveAdapter::new(Environment {
        clock,
        tap,
        cancel: cancel.clone(),
        tick: TICK,
        dial_within: DIAL_WITHIN,
    });
    // The links listen before the upper tester can have the implementation dial them.
    for link in &case.links {
        adapter.pixit_link(
            link.port.as_str(),
            link.end,
            &link.place,
            link.inbound.as_str(),
            link.control.clone(),
        )?;
    }
    if let Some(channel) = &case.upper_tester {
        adapter.dial_tmp(
            channel.port.as_str(),
            upper,
            channel.inbound.as_str(),
            channel.max_octets,
        )?;
    }
    let watch = Watch {
        faults: adapter.faults(),
        crossings: adapter.crossings(),
        upper: case
            .upper_tester
            .as_ref()
            .map(|channel| channel.port.clone()),
        replays: None,
    };
    Ok((Box::new(adapter), watch))
}

/// The adapter that hands a run of `case` the inputs of `record`.
fn replayed<'a>(
    case: &Executable,
    record: &'a Record,
) -> Result<(Box<dyn SystemAdapter>, Watch<'a>), String> {
    let of = (record.suite(), record.test_case());
    if of != (case.suite.as_str(), case.test_case.name.as_str()) {
        return Err(format!(
            "the record is of the test case {} of the suite {}",
            of.1, of.0
        ));
    }
    let adapter = TraceAdapter::replaying(record.trace(), case.test_case.inputs)
        .map_err(|refused| refused.to_string())?;
    let watch = Watch {
        faults: Faults::default(),
        crossings: Crossings::default(),
        upper: None,
        replays: Some(record),
    };
    Ok((Box::new(adapter), watch))
}

/// A run that ended.
struct Ran {
    result: TestCaseResult,
    seen: Seen,
    recorded: Recorded,
    /// Whether the cancel came before the run had ended.
    cancelled: bool,
}

fn run(
    case: &Executable,
    adapter: Box<dyn SystemAdapter>,
    watch: &Watch<'_>,
    cancel: &Cancel,
) -> Ran {
    let test_case = &case.test_case;
    let recorder = RecordingAdapter::wrapping(adapter, test_case.codecs);
    let recorded = recorder.record();
    let (faults, upper) = (Arc::clone(&watch.faults), watch.upper.clone());
    let watched = Watched::over(
        Box::new(recorder),
        cancel.clone(),
        Box::new(move || failure(&faults, upper.as_deref(), true).is_some()),
    );
    let seen = watched.seen();
    let result = TestCaseRun::new(
        test_case.configuration.clone(),
        Arc::clone(&test_case.machines),
        Box::new(watched),
        Some(instant_of(case.guard)),
        case.module_parameters.clone(),
    )
    .with_codecs(test_case.codecs)
    .run();
    let cancelled = cancel.is_cancelled();
    Ran {
        result,
        seen: held(&seen),
        recorded: held(&recorded),
        cancelled,
    }
}

fn held<T: Clone>(shared: &Mutex<T>) -> T {
    shared
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

#[cfg(test)]
mod tests {
    use std::io::{self, Read, Write};
    use std::net::{Ipv4Addr, TcpListener, TcpStream};
    use std::thread::{self, JoinHandle};

    use sce_rust_runtime::json::Value;
    use sce_rust_runtime::test::{
        canonical, CodecRefusal, Codecs, ComponentContext, ComponentMachine, Configuration,
        Crossing, Endpoint, Message, TracePayload, TraceRefusal,
    };
    use socket2::{Domain, Socket, Type};
    use wz_conformance_lt::clock::WallClock;
    use wz_conformance_lt::fault::HostError;
    use wz_conformance_lt::stream_link::Closed;
    use wz_conformance_lt::tap::{Direction, TapSpan, TappedLink};

    use super::*;

    const FRAME: &str = "Frame";
    /// The octet the implementation answers the test link with when it conforms.
    const CONFORMS: u8 = 7;
    /// The octet the codec of these tests refuses.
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

    /// The lower tester's component of these tests: it greets the upper tester, sends on the
    /// test link once it is answered, and judges what the implementation answers there. Its
    /// timer runs from the start, and it goes on after its time as if nothing had been.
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

    fn batch(body: &[u8]) -> Vec<u8> {
        let mut octets = u16::try_from(body.len()).unwrap().to_le_bytes().to_vec();
        octets.extend_from_slice(body);
        octets
    }

    /// The case of [`Lower`], whose test link is dialled at `implementation`.
    fn case(implementation: SocketAddr) -> Executable {
        let of_type = |ids: &[&str]| {
            let ids = ids.iter().map(ToString::to_string).collect();
            [("Lower".to_string(), ids)].into_iter().collect()
        };
        let map = |port: &str, system: &str| (Endpoint::new("mtc", port), system.to_string());
        Executable {
            suite: "suite".to_string(),
            test_case: TestCase {
                name: "case".to_string(),
                configuration: Configuration {
                    mtc_type: "Lower".to_string(),
                    ports_of_type: of_type(&["ut", "wire"]),
                    timers_of_type: of_type(&["patience"]),
                    mappings: vec![map("ut", "ut"), map("wire", "link")],
                    ..Configuration::default()
                },
                machines: Arc::new(|_| Some(Box::new(Lower::default()))),
                module_parameters: Vec::new(),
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
                end: ComponentEnd::Dials,
                place: TestLinkPixit {
                    iut_locator: Some(format!("tcp/{implementation}")),
                    ..TestLinkPixit::default()
                },
                inbound: FRAME.to_string(),
                control: None,
            }],
        }
    }

    fn listening() -> (TcpListener, SocketAddr) {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind loopback");
        let address = listener.local_addr().expect("the listener's address");
        (listener, address)
    }

    /// An address that refuses a dial for as long as the socket lives.
    fn refusing() -> (Socket, SocketAddr) {
        let socket = Socket::new(Domain::IPV4, Type::STREAM, None).expect("a socket");
        socket
            .bind(&SocketAddr::from((Ipv4Addr::LOCALHOST, 0)).into())
            .expect("bind loopback");
        let address = socket.local_addr().unwrap().as_socket().unwrap();
        (socket, address)
    }

    /// Take the greeting of the upper tester's channel.
    fn greeted(upper: &TcpListener) -> TcpStream {
        let (mut channel, _) = upper.accept().expect("the lower tester dials");
        let mut greeting = [0u8; 5];
        channel.read_exact(&mut greeting).expect("the greeting");
        assert_eq!(greeting, [0, 0, 0, 1, 1]);
        channel
    }

    /// An upper tester that answers, and an implementation that answers the test link with
    /// `answer`. Both stay until the lower tester leaves.
    fn answering(answer: u8) -> (SocketAddr, SocketAddr, JoinHandle<()>) {
        let (upper, at_upper) = listening();
        let (implementation, at_implementation) = listening();
        let world = thread::spawn(move || {
            let mut channel = greeted(&upper);
            channel.write_all(&[0, 0, 0, 1, 2]).expect("the answer");
            let (mut link, _) = implementation.accept().expect("the test link");
            let mut sent = [0u8; 3];
            link.read_exact(&mut sent).expect("a batch");
            assert_eq!(sent.as_slice(), batch(&[5]));
            link.write_all(&batch(&[answer])).expect("a batch");
            let mut rest = Vec::new();
            let _ = link.read_to_end(&mut rest);
            let _ = channel.read_to_end(&mut rest);
            assert_eq!(rest, []);
        });
        (at_upper, at_implementation, world)
    }

    /// The log a run hands: each line, and where its message crossed.
    type Log = Vec<(String, Option<TapSpan>)>;

    fn executed(case: Executable, over: Over<'_>, cancel: &Cancel) -> (Outcome, Log) {
        timed(case, over, Arc::new(WallClock::starting_now()), cancel)
    }

    fn timed(
        case: Executable,
        over: Over<'_>,
        clock: Arc<dyn Clock>,
        cancel: &Cancel,
    ) -> (Outcome, Log) {
        let mut handed = Log::new();
        let mut log = |record: LogRecord<'_>| {
            handed.push((record.json.to_string(), record.octets));
        };
        let outcome = execute(case, over, clock, &mut log, cancel);
        (outcome, handed)
    }

    fn over(upper: SocketAddr) -> Over<'static> {
        Over::Live { upper, tap: None }
    }

    fn verdict(outcome: &Outcome) -> Verdict {
        match outcome {
            Outcome::Judged { verdict, .. } => *verdict,
            other => panic!("not judged: {other:?}"),
        }
    }

    fn failed(outcome: &Outcome) -> (&At, &str, &Record) {
        match outcome {
            Outcome::TestSystem { at, why, record } => (at, why, record),
            other => panic!("no failure of the test system: {other:?}"),
        }
    }

    fn crossed_of(record: &Record) -> (usize, usize) {
        let trace = record.trace();
        (
            trace.inputs.len(),
            trace.outputs.as_ref().map_or(0, Vec::len),
        )
    }

    #[test]
    fn a_live_run_is_judged_and_its_record_replays_the_verdict_and_the_log() {
        for (answer, expected) in [(CONFORMS, Verdict::Pass), (8, Verdict::Fail)] {
            let (upper, implementation, world) = answering(answer);
            let cancel = Cancel::default();
            let (outcome, log) = executed(case(implementation), over(upper), &cancel);
            world.join().expect("the implementation");
            assert_eq!(verdict(&outcome), expected);
            let Outcome::Judged { record, error, .. } = &outcome else {
                panic!("judged");
            };
            assert_eq!(*error, None);
            assert_eq!(crossed_of(record), (2, 2));

            let read = Record::parse(&record.text()).expect("the record's text");
            let (replayed, replayed_log) =
                executed(case(implementation), Over::Recorded(&read), &cancel);
            assert_eq!(replayed, outcome, "the record gives the same end");
            let lines = |log: &Log| -> Vec<String> {
                log[1..].iter().map(|(line, _)| line.clone()).collect()
            };
            assert_eq!(lines(&replayed_log), lines(&log));
            assert!(replayed_log.iter().all(|(_, octets)| octets.is_none()));
            assert!(log[0].0.contains(&format!(r#""upper_tester":"{upper}""#)));
            assert!(!replayed_log[0].0.contains("upper_tester"));
        }
    }

    #[test]
    fn a_message_in_the_log_names_the_link_it_crossed() {
        let (upper, implementation, world) = answering(CONFORMS);
        let (_, log) = executed(case(implementation), over(upper), &Cancel::default());
        world.join().expect("the implementation");
        let named: Vec<(&str, Direction, u64)> = log
            .iter()
            .filter_map(|(_, octets)| octets.as_ref())
            .map(|octets| (octets.link.as_str(), octets.direction, octets.first))
            .collect();
        let (to, from) = (Direction::ToImplementation, Direction::FromImplementation);
        assert_eq!(
            named,
            [
                ("ut", to, 0),
                ("ut", from, 0),
                ("ut", from, 0),
                ("link", to, 0),
                ("link", from, 0),
                ("link", from, 0),
            ],
            "each message received is one detected"
        );
        let kinds = |kind: &str| {
            let kind = format!(r#""kind":"{kind}""#);
            log.iter().filter(|(line, _)| line.contains(&kind)).count()
        };
        assert_eq!(kinds("message-detected"), 2);
        assert_eq!(kinds("test-case-ended"), 1);
    }

    #[test]
    fn a_message_its_codec_refuses_is_judged_an_error() {
        let (upper, implementation, world) = answering(NO_CODE);
        let (outcome, _) = executed(case(implementation), over(upper), &Cancel::default());
        world.join().expect("the implementation");
        let Outcome::Judged { verdict, error, .. } = outcome else {
            panic!("{outcome:?}");
        };
        assert_eq!(verdict, Verdict::Error);
        assert!(error.expect("a cause").contains("no code"));
    }

    #[test]
    fn an_upper_tester_that_is_not_there_is_the_test_system_s_failure() {
        let (_socket, nobody) = refusing();
        let (outcome, log) = executed(case(nobody), over(nobody), &Cancel::default());
        let (at, why, record) = failed(&outcome);
        assert_eq!(*at, At::UpperTester);
        assert!(why.contains(&nobody.to_string()), "{why}");
        assert_eq!(crossed_of(record), (0, 0));
        assert_eq!(log.len(), 1, "the first record alone: {log:?}");
    }

    /// The clock stands still, so the run ends by the failure and not by its guard.
    #[test]
    fn a_test_link_that_cannot_be_opened_ends_the_run_as_the_test_system_s_failure() {
        let (_socket, nobody) = refusing();
        let (upper, at_upper) = listening();
        let world = thread::spawn(move || {
            let mut channel = greeted(&upper);
            channel.write_all(&[0, 0, 0, 1, 2]).expect("the answer");
            let _ = channel.read_to_end(&mut Vec::new());
        });
        let still = Arc::new(Still(Duration::from_secs(5)));
        let (outcome, log) = timed(case(nobody), over(at_upper), still, &Cancel::default());
        world.join().expect("the upper tester");
        let (at, _, record) = failed(&outcome);
        assert_eq!(*at, At::Link("link".to_string()));
        assert_eq!(crossed_of(record), (1, 2));
        assert!(log[0].0.contains(r#""clock_at_us":"5000000""#));
        assert!(log.last().unwrap().0.contains("message-sent"), "{log:?}");
    }

    #[test]
    fn an_upper_tester_that_leaves_before_the_case_ends_is_the_test_system_s_failure() {
        let (_implementation, at_implementation) = listening();
        let (upper, at_upper) = listening();
        let world = thread::spawn(move || drop(greeted(&upper)));
        let still = Arc::new(Still(Duration::ZERO));
        let (outcome, _) = timed(
            case(at_implementation),
            over(at_upper),
            still,
            &Cancel::default(),
        );
        world.join().expect("the upper tester");
        assert_eq!(*failed(&outcome).0, At::UpperTester);
    }

    /// A clock that stands still.
    struct Still(Duration);

    impl Clock for Still {
        fn elapsed(&self) -> Duration {
            self.0
        }
    }

    /// A tap that keeps nothing of one link.
    struct NotOf(&'static str);

    impl Tap for NotOf {
        fn octets(
            &self,
            link: &TappedLink,
            _direction: Direction,
            _at: Duration,
            _octets: &[u8],
        ) -> io::Result<()> {
            if link.port == self.0 {
                Err(io::Error::new(io::ErrorKind::StorageFull, "full"))
            } else {
                Ok(())
            }
        }
    }

    #[test]
    fn a_tap_that_refuses_octets_is_the_test_system_s_failure() {
        let (upper, at_upper) = listening();
        let world = thread::spawn(move || {
            let mut channel = greeted(&upper);
            let _ = channel.read_to_end(&mut Vec::new());
        });
        let over = Over::Live {
            upper: at_upper,
            tap: Some(Arc::new(NotOf("ut"))),
        };
        let (_implementation, at_implementation) = listening();
        let still = Arc::new(Still(Duration::ZERO));
        let (outcome, _) = timed(case(at_implementation), over, still, &Cancel::default());
        world.join().expect("the upper tester");
        let (at, why, _) = failed(&outcome);
        assert_eq!(*at, At::Tap("ut".to_string()));
        assert!(why.contains("full"), "{why}");
    }

    /// The clock stands still, so neither the component's timer nor the guard is ever reached:
    /// only the cancel ends the wait. The upper tester does not leave by itself, so only the
    /// cancel ends its channel.
    #[test]
    fn a_cancel_from_another_thread_ends_a_run_that_waits_and_closes_its_channel() {
        let cancel = Cancel::default();
        let (upper, at_upper) = listening();
        let from_world = cancel.clone();
        let world = thread::spawn(move || {
            let mut channel = greeted(&upper);
            from_world.cancel();
            let mut rest = Vec::new();
            channel
                .read_to_end(&mut rest)
                .expect("the channel is closed");
            assert_eq!(rest, []);
        });
        let (_implementation, at_implementation) = listening();
        let still = Arc::new(Still(Duration::ZERO));
        let (outcome, log) = timed(case(at_implementation), over(at_upper), still, &cancel);
        world.join().expect("the upper tester");
        let Outcome::Cancelled { record } = &outcome else {
            panic!("{outcome:?}");
        };
        assert_eq!(crossed_of(record), (0, 1));
        assert!(log.iter().any(|(line, _)| line.contains("message-sent")));
        for past in ["timer-timed-out", "test-case-ended", "verdict-set"] {
            let written = log.iter().any(|(line, _)| line.contains(past));
            assert!(!written, "{past} is of no run: {log:?}");
        }
    }

    #[test]
    fn a_run_cancelled_before_it_starts_opens_nothing() {
        let cancel = Cancel::default();
        cancel.cancel();
        let (upper, at_upper) = listening();
        let (outcome, log) = executed(case(at_upper), over(at_upper), &cancel);
        assert!(matches!(outcome, Outcome::Cancelled { .. }), "{outcome:?}");
        assert_eq!(log.len(), 1);
        upper.set_nonblocking(true).unwrap();
        let dialled = upper.accept();
        assert_eq!(
            dialled.expect_err("nobody dialled").kind(),
            io::ErrorKind::WouldBlock
        );
    }

    /// A record of the case, whose one input is the upper tester's answer.
    fn recorded(suite: &str, name: &str, first_output: &[u8]) -> Record {
        let message = |port: &str, octets: &[u8]| sce_rust_runtime::test::TraceMessage {
            at: 0,
            port: port.to_string(),
            message_type: FRAME.to_string(),
            payload: TracePayload::Octets(octets.to_vec()),
        };
        let recorded = Recorded {
            inputs: vec![message("ut", &[2]), message("link", &batch(&[CONFORMS]))],
            outputs: vec![message("ut", first_output), message("link", &batch(&[5]))],
        };
        Record::of(suite, name, &recorded)
    }

    #[test]
    fn a_record_that_is_not_of_the_run_gives_no_verdict() {
        // A replay opens nothing, so the addresses of its links are not read.
        let nobody = SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0));
        let replay = |record: &Record| {
            let cancel = Cancel::default();
            executed(case(nobody), Over::Recorded(record), &cancel).0
        };
        assert_eq!(
            verdict(&replay(&recorded("suite", "case", &[1]))),
            Verdict::Pass
        );
        for (record, said) in [
            (recorded("suite", "other", &[1]), "the test case other"),
            (recorded("other", "case", &[1]), "the suite other"),
            (recorded("suite", "case", &[3]), "output 0 differs"),
        ] {
            let outcome = replay(&record);
            let (at, why, _) = failed(&outcome);
            assert_eq!(*at, At::Record);
            assert!(why.contains(said), "{why}");
        }
        let mut unread = recorded("suite", "case", &[1]).trace().clone();
        unread.inputs[0].message_type = "Other".to_string();
        let unread = Record::parse(&unread.canonical_text()).expect("a trace");
        assert_eq!(*failed(&replay(&unread)).0, At::Record);
    }

    #[test]
    fn what_the_implementation_does_to_the_test_link_is_no_failure_of_the_test_system() {
        let on = |port: &str, why: Unsent| Fault::Unsent {
            port: port.to_string(),
            why,
        };
        let ended = |port: &str, how: Ended| Fault::Ended {
            port: port.to_string(),
            how,
        };
        let refused = || {
            let error = io::Error::from(io::ErrorKind::BrokenPipe);
            Unsent::Refused(WriteRefused::Io(HostError::from(error)))
        };
        let closed = Ended::Closed(Closed::Reset);
        for (fault, stopped, expected) in [
            (on("link", refused()), true, None),
            (on("link", Unsent::BeforeDial), true, None),
            (on("link", Unsent::AfterClose), true, None),
            (ended("link", closed), true, None),
            (on("ut", refused()), false, Some(At::UpperTester)),
            (on("ut", Unsent::AfterClose), false, Some(At::UpperTester)),
            (ended("ut", closed), true, Some(At::UpperTester)),
            (ended("ut", closed), false, None),
            (on("ac", Unsent::Unknown("X".into())), true, Some(At::Suite)),
            (on("x", Unsent::NotHeld), true, Some(At::Suite)),
            (
                on("link", Unsent::Refused(WriteRefused::FirstWriteEmpty)),
                true,
                Some(At::Suite),
            ),
        ] {
            assert_eq!(blame(&fault, Some("ut"), stopped), expected, "{fault:?}");
        }
    }
}
