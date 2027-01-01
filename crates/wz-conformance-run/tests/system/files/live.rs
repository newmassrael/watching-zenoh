// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A test case run live: its verdict and its log, what a cancel closes, and which part of the test
//! system failed. The run is a thread of its own, and the test is the implementation and the upper
//! tester it is over. Every read of the test ends with the run, which closes its sockets.

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::{mpsc, Arc};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use sce_rust_runtime::test::Trace;
use wz_conformance_lt::pixit::{GROUP_INTERFACE, GROUP_LOCATOR, IUT_LOCATORS, LT_LOCATORS};
use wz_conformance_run::{
    cases, prepare, At, Cancel, ComponentEnd, Direction, LogRecord, Outcome, Over, Pixit, Record,
    Selected, Tap, TappedLink, Verdict,
};
use wz_conformance_suite::{answer, AnswerFile, Catalogue, Statement, Suite};
use wz_host_test_support::refusing_port;
use wz_host_test_support::stall::until;

use crate::case::{batch, failed, run, run_telling, verdict, Log, BEGINS_AT, CONFORMS};

/// A listener on a port of the kernel's choice that is asked for its dials, and its address.
fn listening() -> (TcpListener, SocketAddr) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind loopback");
    listener.set_nonblocking(true).expect("a listener asked");
    let address = listener.local_addr().expect("the listener's address");
    (listener, address)
}

/// A run in a thread of its own.
struct Run(JoinHandle<(Outcome, Log)>);

impl Run {
    /// The case started, its test link dialled at `implementation` and its upper tester at `upper`.
    fn started(
        implementation: SocketAddr,
        upper: SocketAddr,
        tap: Option<Arc<dyn Tap>>,
        cancel: &Cancel,
    ) -> Self {
        let over = Over::Live { upper, tap };
        Self::over(ComponentEnd::Dials, implementation, over, cancel)
    }

    /// The case started `over` what is given, its lower tester at `end` of the test link.
    fn over(end: ComponentEnd, address: SocketAddr, over: Over<'static>, cancel: &Cancel) -> Self {
        let cancel = cancel.clone();
        Self(thread::spawn(move || run(end, address, over, &cancel)))
    }

    /// The connection the run dials `listener` for.
    fn accepted(&self, listener: &TcpListener) -> TcpStream {
        let stream = until("the dial of the run", || {
            let ended = self.0.is_finished();
            match listener.accept() {
                Ok((stream, _)) => Some(stream),
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    assert!(!ended, "the run ended and dialled nobody");
                    None
                }
                Err(error) => panic!("no dial is taken: {error}"),
            }
        });
        stream.set_nonblocking(false).expect("a stream that waits");
        stream
    }

    /// The upper tester's channel, its greeting read.
    fn greeted(&self, upper: &TcpListener) -> TcpStream {
        let mut channel = self.accepted(upper);
        let mut greeting = [0u8; 5];
        channel.read_exact(&mut greeting).expect("the greeting");
        assert_eq!(greeting, [0, 0, 0, 1, 1]);
        channel
    }

    fn ended(self) -> (Outcome, Log) {
        until("the end of the run", || self.0.is_finished());
        self.0.join().expect("the run")
    }
}

/// What `stream` carries until its end.
fn rest(mut stream: TcpStream) -> Vec<u8> {
    let mut rest = Vec::new();
    stream.read_to_end(&mut rest).expect("the stream is closed");
    rest
}

/// A live run whose upper tester is at `upper`, with no tap.
fn live(upper: SocketAddr) -> Over<'static> {
    Over::Live { upper, tap: None }
}

/// The answer of the upper tester to the greeting.
const ANSWER: [u8; 5] = [0, 0, 0, 1, 2];

/// The run over an upper tester that answers and an implementation that answers the test link with
/// `answer`, neither of which leaves before it, and the address of the upper tester.
fn answered(answer: u8) -> (Outcome, Log, SocketAddr) {
    let (upper, at_upper) = listening();
    let (implementation, at_implementation) = listening();
    let run = Run::started(at_implementation, at_upper, None, &Cancel::default());
    let mut channel = run.greeted(&upper);
    channel.write_all(&ANSWER).expect("the answer");
    let mut link = run.accepted(&implementation);
    let mut sent = [0u8; 3];
    link.read_exact(&mut sent).expect("a batch");
    assert_eq!(sent.as_slice(), batch(&[5]));
    link.write_all(&batch(&[answer])).expect("a batch");
    let (outcome, log) = run.ended();
    assert_eq!((rest(link), rest(channel)), (vec![], vec![]));
    (outcome, log, at_upper)
}

/// How many messages came in and went out in `outcome`'s record.
fn crossed(outcome: &Outcome) -> (usize, usize) {
    let (Outcome::Judged { record, .. }
    | Outcome::Cancelled { record }
    | Outcome::TestSystem { record, .. }) = outcome;
    let trace = Trace::parse(&record.text()).expect("a record's text is a trace");
    (trace.inputs.len(), trace.outputs.map_or(0, |out| out.len()))
}

/// What the clock of the test system read at the instant 0 of the run `log` is of.
fn clock_at(log: &Log) -> u64 {
    let (_, after) = log[0].0.split_once(r#""clock_at_us":""#).expect("a head");
    let (reading, _) = after.split_once('"').expect("its end");
    reading.parse().expect("microseconds")
}

#[test]
fn a_live_run_is_judged_and_its_record_replays_the_verdict_and_the_log() {
    for (answer, expected) in [(CONFORMS, Verdict::Pass), (8, Verdict::Fail)] {
        let (outcome, log, upper) = answered(answer);
        assert_eq!(verdict(&outcome), expected);
        assert_eq!(crossed(&outcome), (2, 2));
        let Outcome::Judged { record, error, .. } = &outcome else {
            panic!("judged");
        };
        assert_eq!(*error, None);

        let read = Record::parse(&record.text()).expect("the record's text");
        let (again, again_log) = run(
            ComponentEnd::Dials,
            upper,
            Over::Recorded(&read),
            &Cancel::default(),
        );
        assert_eq!(again, outcome, "the record gives the same end");
        let lines = |log: &Log| -> Vec<String> {
            let lines = log[1..].iter();
            lines.map(|(line, _)| line.clone()).collect()
        };
        assert_eq!(lines(&again_log), lines(&log));
        let head = &log[0].0;
        assert!(head.contains(&format!(r#""upper_tester":"{upper}""#)));
        assert!(
            clock_at(&log) >= BEGINS_AT,
            "the run opened its links first: {head}"
        );
        assert_eq!(clock_at(&again_log), BEGINS_AT, "a replay opens nothing");
    }
}

#[test]
fn a_message_in_the_log_names_the_link_it_crossed() {
    let (_, log, _) = answered(CONFORMS);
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

/// The implementation sent the octets the codec of the case refuses, so the case judges them, and the
/// record of the run holds them.
#[test]
fn octets_no_codec_reads_are_the_test_case_s_to_judge() {
    let (outcome, log, upper) = answered(0xff);
    let Outcome::Judged {
        verdict,
        error,
        record,
        ..
    } = &outcome
    else {
        panic!("{outcome:?}");
    };
    assert_eq!((*verdict, error), (Verdict::Fail, &None));
    let says = |text: &str| log.iter().any(|(line, _)| line.contains(text));
    assert!(says("octets that are no answer"), "{log:?}");
    let over = Over::Recorded(record);
    let (again, _) = run(ComponentEnd::Dials, upper, over, &Cancel::default());
    assert_eq!(again, outcome, "the record gives the same end");
}

#[test]
fn an_upper_tester_that_is_not_there_is_the_test_system_s_failure() {
    let nobody = refusing_port();
    let run = Run::started(nobody.addr(), nobody.addr(), None, &Cancel::default());
    let (outcome, log) = run.ended();
    let (at, why) = failed(&outcome);
    assert_eq!(*at, At::UpperTester);
    assert!(why.contains(&nobody.addr().to_string()), "{why}");
    assert_eq!(crossed(&outcome), (0, 0));
    assert_eq!(log.len(), 1, "the first record alone: {log:?}");
}

#[test]
fn a_test_link_that_cannot_be_opened_ends_the_run_as_the_test_system_s_failure() {
    let nobody = refusing_port();
    let (upper, at_upper) = listening();
    let run = Run::started(nobody.addr(), at_upper, None, &Cancel::default());
    let mut channel = run.greeted(&upper);
    channel.write_all(&ANSWER).expect("the answer");
    let (outcome, log) = run.ended();
    assert_eq!(*failed(&outcome).0, At::Link("link".to_string()));
    assert_eq!(
        crossed(&outcome),
        (1, 1),
        "the send that failed crossed nothing"
    );
    assert!(log.last().unwrap().0.contains("message-sent"), "{log:?}");
}

/// The case sends on a link the implementation never dialled: nothing left, so the run says
/// nothing of the implementation. Turned red by a send that is lost and judged as one that was
/// answered by nothing.
#[test]
fn a_send_on_a_link_nobody_dialled_is_the_test_system_s_failure() {
    let (upper, at_upper) = listening();
    let anywhere = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
    let run = Run::over(
        ComponentEnd::Accepts,
        anywhere,
        live(at_upper),
        &Cancel::default(),
    );
    let mut channel = run.greeted(&upper);
    channel.write_all(&ANSWER).expect("the answer");
    let (outcome, _) = run.ended();
    let (at, why) = failed(&outcome);
    assert_eq!(*at, At::Suite);
    assert!(
        why.contains("a send before the implementation dialled"),
        "{why}"
    );
}

#[test]
fn an_upper_tester_that_leaves_before_the_case_ends_is_the_test_system_s_failure() {
    let (_implementation, at_implementation) = listening();
    let (upper, at_upper) = listening();
    let run = Run::started(at_implementation, at_upper, None, &Cancel::default());
    drop(run.greeted(&upper));
    assert_eq!(*failed(&run.ended().0).0, At::UpperTester);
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
    let (_implementation, at_implementation) = listening();
    let tap: Arc<dyn Tap> = Arc::new(NotOf("ut"));
    let run = Run::started(at_implementation, at_upper, Some(tap), &Cancel::default());
    let _channel = run.greeted(&upper);
    let (outcome, _) = run.ended();
    let (at, why) = failed(&outcome);
    assert_eq!(*at, At::Tap("ut".to_string()));
    assert!(why.contains("full"), "{why}");
}

/// The upper tester does not leave by itself, so only the cancel ends the run's wait and its
/// channel.
#[test]
fn a_cancel_from_another_thread_ends_a_run_that_waits_and_closes_its_channel() {
    let cancel = Cancel::default();
    let (upper, at_upper) = listening();
    let (_implementation, at_implementation) = listening();
    let run = Run::started(at_implementation, at_upper, None, &cancel);
    let channel = run.greeted(&upper);
    cancel.cancel();
    let (outcome, log) = run.ended();
    assert_eq!(rest(channel), []);
    assert!(matches!(outcome, Outcome::Cancelled { .. }), "{outcome:?}");
    assert_eq!(crossed(&outcome), (0, 1));
    assert!(log.iter().any(|(line, _)| line.contains("message-sent")));
    for past in ["timer-timed-out", "test-case-ended", "verdict-set"] {
        let written = log.iter().any(|(line, _)| line.contains(past));
        assert!(!written, "{past} is of no run: {log:?}");
    }
}

/// The run is cancelled only after the line was read, and a run that had ended would be judged.
#[test]
fn a_line_of_the_log_is_handed_while_the_run_goes_on() {
    let (upper, at_upper) = listening();
    let (_implementation, at_implementation) = listening();
    let (cancel, over) = (Cancel::default(), live(at_upper));
    let (cancels, (tell, told)) = (cancel.clone(), mpsc::channel());
    let run = Run(thread::spawn(move || {
        let outcome = run_telling(
            ComponentEnd::Dials,
            at_implementation,
            over,
            &cancels,
            &mut |record| tell.send(record.json.to_string()).expect("the test reads"),
        );
        (outcome, Log::new())
    }));
    let _channel = run.greeted(&upper);
    until("the line of the greeting", || {
        let sent = told.try_iter().any(|line| line.contains("message-sent"));
        sent.then_some(())
    });
    cancel.cancel();
    assert!(matches!(run.ended().0, Outcome::Cancelled { .. }));
}

/// The upper tester answers nothing, so the run would go on.
#[test]
fn a_log_that_panics_ends_the_run_and_its_panic_reaches_the_caller() {
    let (upper, at_upper) = listening();
    let (_implementation, at_implementation) = listening();
    let over = live(at_upper);
    let run = Run(thread::spawn(move || {
        let _expected = wz_test_panics::expected();
        let log = &mut |record: LogRecord<'_>| {
            assert!(!record.json.contains("message-sent"), "a full disk");
        };
        let end = ComponentEnd::Dials;
        let cancel = Cancel::default();
        (
            run_telling(end, at_implementation, over, &cancel, log),
            Log::new(),
        )
    }));
    let channel = run.accepted(&upper);
    until("the end of the run", || run.0.is_finished());
    let panicked = run.0.join().expect_err("the panic of the log");
    let said = panicked.downcast_ref::<&str>().expect("its message");
    assert_eq!(*said, "a full disk");
    assert_eq!(rest(channel), [0, 0, 0, 1, 1], "the greeting, then the end");
}

/// The address of every test link is held by the test: a case that listened there would be refused,
/// and the first dial taken there is the one the test makes.
#[test]
fn listing_and_preparing_every_case_opens_nothing() {
    let suite = Suite::committed().unwrap();
    let pics = answer(
        &suite.pics,
        &AnswerFile::committed_wz().unwrap(),
        &Statement::defaults(&Catalogue::committed().unwrap(), "pico"),
    )
    .unwrap();
    let (listener, address) = listening();
    let link = format!("tcp/{address}");
    let group = format!("udp/224.0.0.224:{}#iface=lo", address.port());
    let pixit: Pixit = [
        (LT_LOCATORS, link.as_str()),
        (IUT_LOCATORS, link.as_str()),
        (GROUP_LOCATOR, group.as_str()),
        (GROUP_INTERFACE, "127.0.0.1"),
        ("X-TIMER-TOLERANCE-MS", "500"),
    ]
    .map(|(item, answer)| (item.to_string(), answer.to_string()))
    .into();
    let listed = cases(&pics).unwrap();
    assert!(!listed.is_empty());
    for case in listed.iter().filter(|case| case.selected == Selected::Yes) {
        let prepared = prepare(&case.id, &pics, &pixit);
        assert!(prepared.is_ok(), "{}: {prepared:?}", case.id);
    }
    let own = TcpStream::connect(address).expect("the listener listens");
    let (_, first) = until("the test's own dial", || listener.accept().ok());
    assert_eq!(first, own.local_addr().unwrap());
}

/// The first dial the upper tester takes is the one the test makes after the run.
#[test]
fn a_run_cancelled_before_it_starts_opens_nothing() {
    let cancel = Cancel::default();
    cancel.cancel();
    let (upper, at_upper) = listening();
    let (outcome, log) = Run::started(at_upper, at_upper, None, &cancel).ended();
    assert!(matches!(outcome, Outcome::Cancelled { .. }), "{outcome:?}");
    assert_eq!(log.len(), 1);
    let own = TcpStream::connect(at_upper).expect("the listener listens");
    let (_, first) = until("the test's own dial", || upper.accept().ok());
    assert_eq!(first, own.local_addr().unwrap());
}
