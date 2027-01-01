// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The run of one test case to its end, over the implementation or over a record.

use std::net::SocketAddr;
use std::panic::resume_unwind;
use std::sync::{mpsc, Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use sce_rust_runtime::test::{
    AdapterFailure, FailureClass, LogKind, ModuleParameters, Recorded, RecordingAdapter,
    RunFailure, Stop, SystemAdapter, TestCase, TestCaseEnd, TestCaseRun, TraceAdapter, Verdict,
};
use wz_conformance_lt::adapter::{AdapterControl, Environment, LiveAdapter};
use wz_conformance_lt::cancel::Cancel;
use wz_conformance_lt::clock::{instant_of, Clock, RunClock};
use wz_conformance_lt::fault::Unopened;
use wz_conformance_lt::pixit::{ComponentEnd, TestLinkPixit};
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

impl At {
    /// The part `failure` is of, in a run whose upper tester is on the system port `upper`.
    fn of(failure: &RunFailure, upper: Option<&str>) -> At {
        let port = failure.system_port.as_deref();
        let class = match failure.class {
            FailureClass::Adapter(class) => class,
            FailureClass::TraceUnfit => return At::Record,
            // The rest are of a program that runs a suite, which this is not.
            _ => return At::Suite,
        };
        match (class, port) {
            (AdapterFailure::UpperTesterUnreachable | AdapterFailure::UpperTesterLost, _) => {
                At::UpperTester
            }
            (AdapterFailure::ObservationIncomplete, Some(port)) if upper == Some(port) => {
                At::UpperTester
            }
            (
                AdapterFailure::TestLinkUnavailable | AdapterFailure::ObservationIncomplete,
                Some(port),
            ) => At::Link(port.to_string()),
            (AdapterFailure::RecorderFailed, Some(port)) => At::Tap(port.to_string()),
            _ => At::Suite,
        }
    }
}

/// Run `case` to its end `over` the implementation or a record, and hand its log to `log`, each
/// record as the run writes it. `log` is called on the calling thread, which this holds until the
/// run ends; the components run on one of their own. `cancel` is for any thread, `log` included. A
/// `log` that panics cancels the run, and its panic goes on to the caller.
///
/// The run's instant 0 is what `clock` reads as the test case starts, once its links listen and its
/// upper tester was reached: the log's first record says it, and the instants of the log and of the
/// tap count from it. A live run is timed by `clock` alone. `cancel` ends the run whatever `clock`
/// reads, and closes its links and its channel before this returns.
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
    let clock = Arc::new(RunClock::over(clock));
    let upper = match &over {
        Over::Live { upper, .. } if case.upper_tester.is_some() => Some(*upper),
        _ => None,
    };
    let first = {
        let (suite, name) = (case.suite.clone(), case.test_case.name.clone());
        move |since| head(&suite, &name, upper, since)
    };
    let ran = match over {
        _ if cancel.is_cancelled() => Err(None),
        Over::Live { upper, tap } => live(&case, upper, tap, &clock, cancel)
            .map_err(|unopened| Some(unopened.failure().into())),
        Over::Recorded(record) => replayed(&case, record).map_err(Some),
    };
    let on = case
        .upper_tester
        .as_ref()
        .map(|channel| channel.port.as_str());
    let failed = |failure: RunFailure| (At::of(&failure, on), failure.to_string());
    let none = |failure: Option<(At, String)>, record: Record| match failure {
        Some((at, why)) if !cancel.is_cancelled() => Outcome::TestSystem { at, why, record },
        _ => Outcome::Cancelled { record },
    };
    let record = |recorded: &Recorded| Record::of(&case.suite, &case.test_case.name, recorded);
    let (adapter, watch) = match ran {
        Ok(ran) => ran,
        Err(failure) => {
            log(LogRecord {
                json: &first(clock.reading()),
                octets: None,
                unsent: None,
            });
            return none(failure.map(failed), record(&Recorded::default()));
        }
    };
    let begins = Box::new(move || first(clock.begin()));
    let Driven {
        end,
        recorded,
        is_over,
    } = drive(&case, adapter, &watch, begins, log, cancel, most);
    let record = record(&recorded);
    let over = is_over.then(|| {
        (
            At::Log,
            format!("the run's log was to hold over {most} octets"),
        )
    });
    let result = match end {
        TestCaseEnd::Ended(result) => result,
        TestCaseEnd::Stopped(_) => return none(over, record),
        TestCaseEnd::Failed(run) => return none(Some(failed(run.failure)), record),
    };
    if let Some((at, why)) = over {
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

/// What is read of a run beside its result.
struct Watch<'a> {
    crossings: Crossings,
    /// The record a replay is held to.
    replays: Option<&'a Record>,
}

/// The adapter of a live run of `case`, its links listening and its upper tester dialled.
fn live<'a>(
    case: &Executable,
    upper: SocketAddr,
    tap: Option<Arc<dyn Tap>>,
    clock: &Arc<RunClock>,
    cancel: &Cancel,
) -> Result<(Box<dyn SystemAdapter>, Watch<'a>), Unopened> {
    let mut adapter = LiveAdapter::new(Environment {
        clock: Arc::clone(clock),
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
        crossings: adapter.crossings(),
        replays: None,
    };
    Ok((Box::new(adapter), watch))
}

/// The adapter that hands a run of `case` the inputs of `record`.
fn replayed<'a>(
    case: &Executable,
    record: &'a Record,
) -> Result<(Box<dyn SystemAdapter>, Watch<'a>), RunFailure> {
    let unfit = |detail: String| RunFailure {
        class: FailureClass::TraceUnfit,
        system_port: None,
        detail,
    };
    let of = (record.suite(), record.test_case());
    if of != (case.suite.as_str(), case.test_case.name.as_str()) {
        return Err(unfit(format!(
            "the record is of the test case {} of the suite {}",
            of.1, of.0
        )));
    }
    let adapter = TraceAdapter::replaying(record.trace(), case.test_case.inputs)
        .map_err(|refused| unfit(refused.to_string()))?;
    let watch = Watch {
        crossings: Crossings::default(),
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
/// the run writes them, what `begins` makes as the run starts and then `most` octets of them:
/// `log` is the caller's and need not cross threads, which what the runtime calls must.
fn drive(
    case: &Executable,
    adapter: Box<dyn SystemAdapter>,
    watch: &Watch<'_>,
    begins: Box<dyn FnOnce() -> String + Send>,
    log: &mut dyn FnMut(LogRecord<'_>),
    cancel: &Cancel,
    most: usize,
) -> Driven {
    let test_case = &case.test_case;
    let recorder = RecordingAdapter::wrapping(adapter, test_case.codecs);
    let recorded = recorder.record();
    let (to, lines) = mpsc::channel();
    let crossings = Arc::clone(&watch.crossings);
    let written = RunLog::new(test_case.configuration.clone(), crossings, to, most);
    let stop = Stop::new();
    let followed = Followed {
        inner: Box::new(recorder),
        begins: Some(begins),
        log: written.clone(),
        cancel: cancel.clone(),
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
    use sce_rust_runtime::test::{
        Codecs, ComponentContext, ComponentMachine, Configuration, TestSystemFailure, TraceRefusal,
    };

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
                description: None,
                configuration: Configuration {
                    mtc_type: "Ticks".to_string(),
                    timers_of_type: timers.into(),
                    ..Configuration::default()
                },
                machines: Arc::new(machine),
                module_parameters: Vec::new(),
                system_ports: Vec::new(),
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
    fn a_failure_is_of_the_part_its_class_and_its_port_name() {
        use AdapterFailure as Is;
        let link = || At::Link("link".to_string());
        for (class, port, expected) in [
            (Is::UpperTesterUnreachable, None, At::UpperTester),
            (Is::UpperTesterLost, Some("ut"), At::UpperTester),
            (Is::ObservationIncomplete, Some("ut"), At::UpperTester),
            (Is::ObservationIncomplete, Some("link"), link()),
            (Is::TestLinkUnavailable, Some("link"), link()),
            (Is::RecorderFailed, Some("ut"), At::Tap("ut".to_string())),
            (Is::AdapterFailed, Some("link"), At::Suite),
            (Is::AdapterFailed, None, At::Suite),
        ] {
            let stated = TestSystemFailure::new(class, "why");
            let stated = match port {
                Some(port) => stated.on(port),
                None => stated,
            };
            assert_eq!(At::of(&stated.into(), Some("ut")), expected, "{class:?}");
        }
        let unfit = |class| RunFailure {
            class,
            system_port: None,
            detail: String::new(),
        };
        assert_eq!(At::of(&unfit(FailureClass::TraceUnfit), None), At::Record);
        assert_eq!(At::of(&unfit(FailureClass::ProgramFault), None), At::Suite);
    }
}
