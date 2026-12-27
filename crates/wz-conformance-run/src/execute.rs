// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The run of one test case to its end, over the implementation or over a record.

use std::net::SocketAddr;
use std::panic::resume_unwind;
use std::sync::{mpsc, Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use sce_rust_runtime::test::{
    LogKind, ModuleParameters, Recorded, RecordingAdapter, Stop, SystemAdapter, TestCase,
    TestCaseEnd, TestCaseRun, TraceAdapter, Verdict,
};
use wz_conformance_lt::adapter::{AdapterControl, Environment, LiveAdapter};
use wz_conformance_lt::cancel::Cancel;
use wz_conformance_lt::clock::{instant_of, Clock};
use wz_conformance_lt::fault::{Ended, Fault, Faults, Opening, Unopened, Unsent};
use wz_conformance_lt::pixit::{ComponentEnd, TestLinkPixit};
use wz_conformance_lt::stream_link::WriteRefused;
use wz_conformance_lt::tap::{Crossings, Tap};

use crate::catalog::Prepared;
use crate::follow::{Followed, RunLog};
use crate::interpreted::executable;
use crate::log::{head, LogRecord, MOST_LOG_OCTETS};
use crate::record::Record;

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
///
/// It is exhaustive on purpose: a caller matches every way a run ends, so a way added or two
/// made one would fail its build and not fall to a wildcard.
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
    /// The test link of this name could not be opened or read, or it brought more than a run is
    /// handed of a link, which is what a log holds ([`MOST_LOG_OCTETS`]).
    Link(String),
    /// The tap refused octets of the link or channel of this name.
    Tap(String),
    /// The run was to write more than a log holds ([`MOST_LOG_OCTETS`]).
    Log,
    /// The test case asked for what the test system does not carry.
    Suite,
    /// The record is none of this test case, or the test case no longer sends what it holds.
    Record,
}

/// Run `case` to its end `over` the implementation or a record, and hand its log to `log`, each
/// record as the run writes it. `log` is called on the calling thread, which this holds until the
/// run ends; the components run on one of their own. `cancel` is for any thread, `log` included. A
/// `log` that panics cancels the run, and its panic goes on to the caller.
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
    execute_within(case, over, clock, log, cancel, MOST_LOG_OCTETS)
}

/// [`execute`], with a log whose lines hold `most` octets together.
fn execute_within(
    case: Executable,
    over: Over<'_>,
    clock: Arc<dyn Clock>,
    log: &mut dyn FnMut(LogRecord<'_>),
    cancel: &Cancel,
    most: usize,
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
        unsent: None,
    });
    let ran = match over {
        _ if cancel.is_cancelled() => Err(None),
        Over::Live { upper, tap } => {
            let clock = Arc::new(FromZero { clock, since });
            live(&case, upper, tap, clock, cancel).map_err(|unopened| Some(blamed(unopened)))
        }
        Over::Recorded(record) => replayed(&case, record).map_err(|why| Some((At::Record, why))),
    };
    let none = |failure: Option<(At, String)>, record: Record| match failure {
        Some((at, why)) if !cancel.is_cancelled() => Outcome::TestSystem { at, why, record },
        _ => Outcome::Cancelled { record },
    };
    let record = |recorded: &Recorded| Record::of(&case.suite, &case.test_case.name, recorded);
    let (adapter, watch) = match ran {
        Ok(ran) => ran,
        Err(failure) => return none(failure, record(&Recorded::default())),
    };
    let Driven {
        end,
        recorded,
        is_over,
    } = drive(&case, adapter, &watch, log, cancel, most);
    let record = record(&recorded);
    let failure = |stopped: bool| {
        let over = || {
            (
                At::Log,
                format!("the run's log was to hold over {most} octets"),
            )
        };
        watch.failure(stopped).or_else(|| is_over.then(over))
    };
    let result = match end {
        TestCaseEnd::Ended(result) => result,
        TestCaseEnd::Stopped(_) => return none(failure(true), record),
    };
    if let Some((at, why)) = failure(false) {
        return Outcome::TestSystem { at, why, record };
    }
    if let Some(why) = watch.replays.and_then(|held| held.parted(&recorded)) {
        return Outcome::TestSystem {
            at: At::Record,
            why,
            record,
        };
    }
    let errors = result.log.iter();
    Outcome::Judged {
        verdict: result.verdict,
        ended_at: Duration::from_micros(result.ended_at.unsigned_abs()),
        error: errors
            .filter(|line| line.kind == LogKind::Error)
            .map(|line| line.detail.clone())
            .next(),
        record,
    }
}

/// Run the test case `prepared` is of to its end, as [`execute`] does.
pub fn run(
    prepared: &Prepared,
    over: Over<'_>,
    clock: Arc<dyn Clock>,
    log: &mut dyn FnMut(LogRecord<'_>),
    cancel: &Cancel,
) -> Outcome {
    match executable(prepared) {
        Ok(case) => execute(case, over, clock, log, cancel),
        Err(why) => Outcome::TestSystem {
            at: At::Suite,
            why,
            record: Record::of("", &prepared.test_case(), &Recorded::default()),
        },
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
        // What the channel brought and the run was not handed may be what the test case then waited
        // for, so its verdict tells nothing, stopped or not.
        Fault::Ended {
            port,
            how: Ended::Overlong { .. } | Ended::Overrun { .. },
        } if is_upper(port) => Some(At::UpperTester),
        Fault::Ended { port, .. } if is_upper(port) => stopped.then_some(At::UpperTester),
        Fault::Ended { port, how } => match how {
            Ended::Closed(_) => None,
            Ended::Overlong { .. } => Some(At::Suite),
            Ended::Overrun { .. } | Ended::Unread(_) => Some(At::Link(port.clone())),
        },
        Fault::Unsent { port, why } => match why {
            // A test case sends on a link the implementation dials once something has arrived on
            // it, so it is the test system that had no link for the send.
            Unsent::BeforeDial if !is_upper(port) => Some(At::Suite),
            Unsent::NotHeld
            | Unsent::Value(_)
            | Unsent::Octets(_)
            | Unsent::Unknown(_)
            | Unsent::GroupHeld
            | Unsent::AfterOwnEnd
            | Unsent::GroupEnded
            | Unsent::Joining
            | Unsent::JoinOfOne
            | Unsent::GroupJoined
            | Unsent::Refused(
                WriteRefused::FirstWriteEmpty
                | WriteRefused::SecondWriteEmpty { .. }
                | WriteRefused::Overlong { .. }
                | WriteRefused::Datagram,
            ) => Some(At::Suite),
            // Nobody but the host is asked for a datagram to a group.
            Unsent::Refused(WriteRefused::Ungrouped(_)) => Some(At::Link(port.clone())),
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
        // The log has each message the run takes, so of what is past its bound the run would write
        // no line.
        most: MOST_LOG_OCTETS,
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

/// Cancels a run when the log of its caller panics, or the panic would wait for the run's own end.
struct CancelledByPanic<'a>(&'a Cancel);

impl Drop for CancelledByPanic<'_> {
    fn drop(&mut self) {
        if thread::panicking() {
            self.0.cancel();
        }
    }
}

/// What is left of a run that was driven to its end.
struct Driven {
    end: TestCaseEnd,
    recorded: Recorded,
    /// Whether it wrote more than its log holds.
    is_over: bool,
}

/// Run `case` over `adapter` on a thread of its own, and hand `log` its records on this one as
/// the run writes them, `most` octets of them: `log` is the caller's and need not cross threads, which what the runtime
/// calls must.
fn drive(
    case: &Executable,
    adapter: Box<dyn SystemAdapter>,
    watch: &Watch<'_>,
    log: &mut dyn FnMut(LogRecord<'_>),
    cancel: &Cancel,
    most: usize,
) -> Driven {
    let test_case = &case.test_case;
    let recorder = RecordingAdapter::wrapping(adapter, test_case.codecs);
    let recorded = recorder.record();
    let (faults, upper) = (Arc::clone(&watch.faults), watch.upper.clone());
    let (to, lines) = mpsc::channel();
    let crossings = Arc::clone(&watch.crossings);
    let written = RunLog::new(test_case.configuration.clone(), crossings, to, most);
    let stop = Stop::new();
    let cancelled = cancel.clone();
    let followed = Followed {
        inner: Box::new(recorder),
        log: written.clone(),
        stops: Box::new(move || {
            cancelled.is_cancelled() || failure(&faults, upper.as_deref(), true).is_some()
        }),
        stop: stop.clone(),
    };
    let run = TestCaseRun::new(
        test_case.configuration.clone(),
        Arc::clone(&test_case.machines),
        Box::new(followed),
        Some(instant_of(case.guard)),
        case.module_parameters.clone(),
    )
    .with_codecs(test_case.codecs)
    .with_record_sink(written.sink());
    let (end, is_over) = thread::scope(|scope| {
        let _cancels = CancelledByPanic(cancel);
        let running = scope.spawn(move || {
            let end = run.run_unless_stopped(&stop);
            (end, written.end())
        });
        // The lines end as the run drops what writes them.
        for line in lines {
            log(LogRecord {
                json: &line.json,
                octets: line.octets,
                unsent: line.unsent,
            });
        }
        running
            .join()
            .unwrap_or_else(|panicked| resume_unwind(panicked))
    });
    Driven {
        end,
        recorded: held(&recorded),
        is_over,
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
    use std::io;

    use sce_rust_runtime::test::{
        Codecs, ComponentContext, ComponentMachine, Configuration, TraceRefusal,
    };
    use wz_conformance_lt::fault::HostError;
    use wz_conformance_lt::stream_link::Closed;

    use super::*;

    /// A component that starts its timer again each time it runs out, `left` times, and then
    /// judges.
    struct Ticks {
        context: Option<ComponentContext>,
        left: u32,
        ended: bool,
    }

    impl ComponentMachine for Ticks {
        fn start(&mut self, context: ComponentContext) {
            context.start_timer("tick", 1);
            self.context = Some(context);
        }

        fn deliver_snapshot(&mut self) {
            let context = self.context.as_ref().expect("a started machine");
            if !context.timed_out("tick") {
                return;
            }
            context.timeout("tick");
            if self.left == 0 {
                context.setverdict(Verdict::Pass, "it ticked");
                self.ended = true;
            } else {
                self.left -= 1;
                context.start_timer("tick", 1);
            }
        }

        fn terminated(&self) -> bool {
            self.ended
        }
    }

    /// How long the case ticks, each a microsecond after the last, before its guard ends it.
    const TICKS_FOR: Duration = Duration::from_millis(10);

    /// A clock a replay does not wait on.
    struct Still;

    impl Clock for Still {
        fn elapsed(&self) -> Duration {
            Duration::ZERO
        }
    }

    /// The replay of a case that ticks `times`, whose log holds `most` octets: its end, and the
    /// lines after the first.
    fn ticked(times: u32, most: usize) -> (Outcome, Vec<String>) {
        let machine = move |_: &str| {
            let ticks = Ticks {
                context: None,
                left: times,
                ended: false,
            };
            Some(Box::new(ticks) as Box<dyn ComponentMachine>)
        };
        let timers = [("Ticks".to_string(), vec!["tick".to_string()])];
        let case = Executable {
            suite: "suite".to_string(),
            test_case: TestCase {
                name: "case".to_string(),
                configuration: Configuration {
                    mtc_type: "Ticks".to_string(),
                    timers_of_type: timers.into(),
                    ..Configuration::default()
                },
                machines: Arc::new(machine),
                module_parameters: Vec::new(),
                inputs: |port, of, _| Err(TraceRefusal::not_an_input(port, of, &[])),
                codecs: Codecs {
                    decode: |_, _| None,
                    encode: |_| None,
                },
            },
            guard: TICKS_FOR,
            module_parameters: ModuleParameters::default(),
            upper_tester: None,
            links: Vec::new(),
        };
        let record = Record::of("suite", "case", &Recorded::default());
        let (over, clock) = (Over::Recorded(&record), Arc::new(Still));
        let mut lines = Vec::new();
        let mut log = |record: LogRecord<'_>| lines.push(record.json.to_string());
        let outcome = execute_within(case, over, clock, &mut log, &Cancel::default(), most);
        lines.remove(0);
        (outcome, lines)
    }

    fn octets_of(lines: &[String]) -> usize {
        lines.iter().map(String::len).sum()
    }

    /// The last line of the log is written once the case has ended, so a run that is over by that
    /// line alone was not stopped. It has no verdict either: its log does not say it.
    #[test]
    fn a_run_is_judged_when_its_log_holds_what_it_wrote_and_not_with_an_octet_less() {
        let (outcome, whole) = ticked(3, usize::MAX);
        assert!(matches!(outcome, Outcome::Judged { .. }), "{outcome:?}");
        assert!(whole.len() > 3, "{whole:?}");
        let most = octets_of(&whole);
        let (outcome, lines) = ticked(3, most);
        let Outcome::Judged { verdict, .. } = outcome else {
            panic!("{outcome:?}");
        };
        assert_eq!(verdict, Verdict::Pass);
        assert_eq!(lines, whole);
        let (outcome, lines) = ticked(3, most - 1);
        let Outcome::TestSystem { at, why, .. } = outcome else {
            panic!("{outcome:?}");
        };
        assert_eq!(at, At::Log);
        assert!(why.contains(&(most - 1).to_string()), "{why}");
        assert_eq!(lines, whole[..whole.len() - 1]);
    }

    /// Without the bound the case ticks until its guard, which its verdict `error` says.
    #[test]
    fn a_run_that_writes_without_end_ends_at_what_its_log_holds() {
        let (_, few) = ticked(3, usize::MAX);
        let most = 2 * octets_of(&few);
        let (outcome, lines) = ticked(u32::MAX, most);
        assert!(
            matches!(&outcome, Outcome::TestSystem { at: At::Log, .. }),
            "{outcome:?}"
        );
        assert!(octets_of(&lines) <= most);
        assert!(lines.len() > few.len());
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
        let host = || HostError::from(io::Error::from(io::ErrorKind::BrokenPipe));
        let refused = || Unsent::Refused(WriteRefused::Io(host()));
        let closed = || Ended::Closed(Closed::Reset);
        for (fault, stopped, expected) in [
            (on("link", refused()), true, None),
            (on("link", Unsent::BeforeDial), true, Some(At::Suite)),
            (on("ut", Unsent::BeforeDial), false, Some(At::UpperTester)),
            (on("link", Unsent::AfterClose), true, None),
            (ended("link", closed()), true, None),
            (on("ut", refused()), false, Some(At::UpperTester)),
            (on("ut", Unsent::AfterClose), false, Some(At::UpperTester)),
            (ended("ut", closed()), true, Some(At::UpperTester)),
            (ended("ut", closed()), false, None),
            (on("ac", Unsent::Unknown("X".into())), true, Some(At::Suite)),
            (on("ac", Unsent::GroupHeld), true, Some(At::Suite)),
            (on("ac", Unsent::GroupEnded), true, Some(At::Suite)),
            (on("link", Unsent::Joining), true, Some(At::Suite)),
            (on("ac", Unsent::JoinOfOne), true, Some(At::Suite)),
            (on("link", Unsent::GroupJoined), true, Some(At::Suite)),
            (on("link", Unsent::AfterOwnEnd), true, Some(At::Suite)),
            (on("x", Unsent::NotHeld), true, Some(At::Suite)),
            (
                ended("link", Ended::Unread(host())),
                true,
                Some(At::Link("link".into())),
            ),
            (
                ended("link", Ended::Overrun { most: 1 }),
                true,
                Some(At::Link("link".into())),
            ),
            (
                ended("ut", Ended::Overrun { most: 1 }),
                false,
                Some(At::UpperTester),
            ),
            (
                ended("link", Ended::Overrun { most: 1 }),
                false,
                Some(At::Link("link".into())),
            ),
            (
                ended("ut", Ended::Overlong { length: 1 }),
                false,
                Some(At::UpperTester),
            ),
            (ended("ut", Ended::Unread(host())), false, None),
            (
                on("link", Unsent::Refused(WriteRefused::Ungrouped(host()))),
                true,
                Some(At::Link("link".into())),
            ),
            (
                on("link", Unsent::Refused(WriteRefused::Datagram)),
                true,
                Some(At::Suite),
            ),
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
