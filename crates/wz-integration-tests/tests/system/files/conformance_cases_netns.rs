// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The test cases of the zenoh conformance test suite, run over a link on wz and on upstream's
//! library of the same API, side by side: what each implementation's own answers select is run on
//! it, and its verdicts are held to the ones `conformance/suite/ats/expected` states. A test case
//! that judges when something comes is run on none: the library reads the host's clock, and one the
//! host holds back would fail for it. The made implementation of `wz_conformance_run`'s own tests
//! and the records run those.
//!
//! The test system is this file: it starts the upper tester above the library for each case and
//! stops it after, and calls `wz_conformance_run` as any test system does. Each test runs in a
//! network of its own, where the lower tester's locator is free.

use std::net::{SocketAddr, TcpListener, TcpStream};
use std::os::fd::OwnedFd;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use socket2::SockRef;
use wz_codegen_build::{data_dir, enter_network, libtest_name, NetworkRun};
use wz_conformance_run::{
    cases, prepare, run, Cancel, Carrier, Closed, Direction, Outcome, Over, Pics, Pixit, Selected,
    Tap, TappedLink, WallClock,
};
use wz_conformance_suite::expected::{self, Expected, OF_PICO, OF_ZENOH};
use wz_conformance_suite::upper::{pics_of, UpperTester, UpperTesterFile};
use wz_conformance_suite::{CitedAnswers, Suite};
use wz_integration_tests::tcp_queues::{Held, TABLE};

const NETWORK: &str = "multicast-loopback";

/// What a test case that judges a time has here for a verdict.
const NOT_TIMED: &str = "not timed";

/// The program of an upper tester while one test case runs.
struct Running(Child);

impl Running {
    /// `program` above the implementation it names itself by, and where it listens: its listening
    /// socket is its standard input.
    fn started(program: &Path, implementation: &str) -> (Self, SocketAddr) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a listener of the kernel's port");
        let address = listener.local_addr().expect("the port the kernel chose");
        let child = Command::new(program)
            .args(["-", implementation])
            .stdin(Stdio::from(OwnedFd::from(listener)))
            .spawn()
            .unwrap_or_else(|why| panic!("{} did not run: {why}", program.display()));
        (Self(child), address)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// What the kernel holds of what the lower tester wrote, each time octets cross a link or the upper
/// tester's channel. A test case that ends without the answer it waited for closes its link, so the
/// line of that Close says whether the implementation had read what it did not answer. And how the
/// implementation ended a link, which tells octets a reset threw away from octets never written.
#[derive(Default)]
struct Holdings(Mutex<(Vec<TappedLink>, Vec<String>)>);

impl Holdings {
    /// Adds what happened `at` on `link`, and what the kernel holds then.
    fn adds(&self, link: &TappedLink, at: Duration, what: &str) -> std::io::Result<()> {
        let table = std::fs::read_to_string(TABLE)?;
        let mut kept = self.0.lock().expect("the lines kept");
        let (links, lines) = &mut *kept;
        // The kernel holds nothing of a datagram for its writer.
        if link.carrier == Carrier::Tcp && !links.contains(link) {
            links.push(link.clone());
        }
        lines.push(format!("{} us: {what} on {}", at.as_micros(), link.port));
        for link in links {
            let held = Held::of(&table, link.local, link.peer);
            lines.push(format!("  {}: {held}", link.port));
        }
        Ok(())
    }
}

impl Tap for Holdings {
    fn octets(
        &self,
        link: &TappedLink,
        direction: Direction,
        at: Duration,
        octets: &[u8],
    ) -> std::io::Result<()> {
        self.adds(link, at, &format!("{} octets {direction:?}", octets.len()))
    }

    fn ended(&self, link: &TappedLink, at: Duration, how: Closed) -> std::io::Result<()> {
        self.adds(link, at, &format!("the implementation's end, {how:?},"))
    }
}

fn tester<'a>(file: &'a UpperTesterFile, id: &str) -> &'a UpperTester {
    let mut of = file.testers.iter().filter(|tester| tester.id == id);
    of.next()
        .unwrap_or_else(|| panic!("{id} is no upper tester"))
}

/// The batch size zenoh states on a tcp link of this network, whose segments its loopback device
/// decides: the most whole halves of a segment that stay below what a batch of 65535 bytes leaves
/// beside the IPv4 and TCP headers (`io/zenoh-links/zenoh-link-tcp/src/unicast.rs` @
/// `mtu = (mtu as u32).min(tgt) as BatchSize;`).
fn batch_size_of_a_link() -> u32 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a listener of the kernel's port");
    let address = listener.local_addr().expect("the port the kernel chose");
    let stream = TcpStream::connect(address).expect("the socket listens");
    let segment = SockRef::from(&stream)
        .tcp_mss()
        .expect("the link's segment size");
    let (half, most) = (segment / 2, 65535 - 40);
    (most - 1) / half * half
}

/// The answers of this environment: the locators of the two ends, how far a clock beside a busy host
/// may be off, the batch size its link makes, and
/// every other value a session of zenoh's configuration takes when nothing is configured, since no
/// upper tester configures one.
fn environment() -> Pixit {
    let cited = CitedAnswers::committed().expect("the cited answers");
    let zenoh = cited.iter().find(|(_, of)| of.implementation == "zenoh");
    let (_, zenoh) = zenoh.expect("the answers of zenoh");
    let configured = zenoh
        .answers
        .iter()
        .filter_map(|row| Some((row.pixit.clone()?, row.default.clone()?)));
    let of_the_test = [
        ("X-LT-LOCATORS", "tcp/127.0.0.1:7447"),
        ("X-IUT-LOCATORS", "tcp/127.0.0.1:7448"),
        ("X-GROUP-LOCATOR", "udp/224.0.0.224:7446#iface=lo"),
        ("X-LT-GROUP-INTERFACE", "127.0.0.1"),
        ("X-TIMER-TOLERANCE-MS", "500"),
    ]
    .map(|(item, answer)| (item.to_owned(), answer.to_owned()));
    let batch = (
        "X-IUT-BATCH-UNICAST".to_owned(),
        batch_size_of_a_link().to_string(),
    );
    configured.chain(of_the_test).chain([batch]).collect()
}

/// Whether the test case `case` judges when something comes: a component of it starts a timer for a
/// time it reckons from the parameters.
fn judges_a_time(case: &str) -> bool {
    let of_case = format!("{}_", case.to_lowercase().replace('-', "_"));
    let components = data_dir("conformance/suite/ats/components");
    let entries = std::fs::read_dir(&components).expect("the components of the suite");
    let texts = entries.filter_map(|entry| {
        let path = entry.expect("a component").path();
        let name = path.file_name()?.to_str()?;
        let is_of_case = name.starts_with(&of_case);
        is_of_case.then(|| std::fs::read_to_string(&path).expect("a component's text"))
    });
    let texts: Vec<String> = texts.collect();
    assert!(!texts.is_empty(), "{case} has no component of its name");
    texts.iter().any(|text| text.contains(" durationexpr="))
}

/// Each test case of the suite with its verdict on the library of the upper tester `id`,
/// `excluded` where the library's answers do not select it and `not timed` where the test case
/// judges a time ([`judges_a_time`]). The record of a run, and the log of one
/// that did not pass, go to the standard output.
fn verdicts(id: &str) -> Vec<(String, String)> {
    let suite = Suite::committed().expect("the suite");
    let file = UpperTesterFile::committed().expect("the suite's file of the upper testers");
    let tester = tester(&file, id);
    let fixture = tester.fixture.as_deref().expect("a tester that is written");
    let program = wz_codegen_build::ensure_fixture(fixture);
    let pics: Pics = pics_of(&suite, tester)
        .expect("answers that answer the proforma")
        .unwrap_or_else(|| panic!("the suite has no answers for {id}"));
    let environment = environment();
    let one = |case: &str| {
        let prepared = prepare(case, &pics, &environment)
            .unwrap_or_else(|why| panic!("{case} on {id} is not run: {why}"));
        let (upper_tester, upper) = Running::started(&program, &tester.implementation);
        let mut log = Vec::new();
        let holdings = Arc::new(Holdings::default());
        let tap = Some(Arc::clone(&holdings) as Arc<dyn Tap>);
        let ended = run(
            &prepared,
            Over::Live { upper, tap },
            Arc::new(WallClock::starting_now()),
            &mut |record| {
                let unsent = record.unsent.map(|why| format!(" NOT SENT: {why}"));
                log.push(format!("{}{}", record.json, unsent.unwrap_or_default()));
            },
            &Cancel::default(),
        );
        drop(upper_tester);
        let Outcome::Judged {
            verdict,
            error,
            record,
            ..
        } = ended
        else {
            panic!("{case} on {id} has no verdict: {ended:?}");
        };
        println!("RECORD {id} {case} {}", record.text());
        if verdict != wz_conformance_run::Verdict::Pass {
            println!("{case} on {id}: {} {error:?}", verdict.name());
            log.iter().for_each(|line| println!("  {line}"));
            let (_, held) = &*holdings.0.lock().expect("the lines kept");
            held.iter().for_each(|line| println!("  {line}"));
        }
        verdict.name().to_owned()
    };
    let listed = cases(&pics).expect("the cases of the suite");
    let verdict_of = |case: wz_conformance_run::CaseEntry| {
        let verdict = match case.selected {
            Selected::Yes if judges_a_time(&case.id) => NOT_TIMED.to_owned(),
            Selected::Yes => one(&case.id),
            Selected::No(_) => "excluded".to_owned(),
        };
        (case.id, verdict)
    };
    listed.into_iter().map(verdict_of).collect()
}

/// Holds the verdicts on the libraries of the upper testers `ids` to what
/// `conformance/suite/ats/expected` says of them, a line for each test case: its id and a verdict for
/// each of `ids`.
fn hold(ids: &[&str]) {
    let expected = expected::read(&data_dir("conformance/suite/ats/expected")).expect("verdicts");
    let ran: Vec<Vec<(String, String)>> = ids.iter().map(|id| verdicts(id)).collect();
    let line = |at: usize| {
        let mut line = ran[0][at].0.clone();
        for of in &ran {
            line = format!("{line} {}", of[at].1);
        }
        line
    };
    let lines: Vec<String> = (0..ran[0].len()).map(line).collect();
    let said = |(case, of): &(String, Expected)| {
        let is_timed = judges_a_time(case);
        ids.iter().fold(case.clone(), |line, id| {
            let expected = match of.libraries[*id].as_str() {
                "excluded" => "excluded",
                _ if is_timed => NOT_TIMED,
                expected => expected,
            };
            format!("{line} {expected}")
        })
    };
    let said: Vec<String> = expected.iter().map(said).collect();
    assert_eq!(lines, said, "the verdicts on {ids:?}");
}

/// zenoh-pico as its own CMake configures it, and wz's library of its API.
// wz-proves: none -- the suite judges wz's library here and the suite states each verdict; no claim of the store names it yet
#[test]
#[ignore = "links the CMake-built libzenohpico.so and wz's pico C library; run by run-ci Layer C1ut"]
fn the_test_cases_on_zenoh_pico_and_on_wz() {
    let this = libtest_name!(the_test_cases_on_zenoh_pico_and_on_wz);
    let fixtures = ["upper-tester-zenoh-pico", "upper-tester-wz-pico"];
    if enter_network(NETWORK, &this, &fixtures) == NetworkRun::RanInChild {
        return;
    }
    hold(&OF_PICO);
}

/// Upstream's crate of the Rust API and its library of zenoh-c's API, and wz's of each.
// wz-proves: none -- the suite judges wz's libraries here and the suite states each verdict; no claim of the store names it yet
#[test]
#[ignore = "links upstream's zenoh crate, the zenoh-c oracle and the wz-capi-c of its arm; run by run-ci Layer C1ut"]
fn the_test_cases_on_zenoh_and_zenoh_c_and_on_wz_s_of_each() {
    let this = libtest_name!(the_test_cases_on_zenoh_and_zenoh_c_and_on_wz_s_of_each);
    let fixtures = [
        "upper-tester-zenoh",
        "upper-tester-wz-zenoh",
        "upper-tester-zenoh-c",
        "upper-tester-wz-zenoh-c",
    ];
    if enter_network(NETWORK, &this, &fixtures) == NetworkRun::RanInChild {
        return;
    }
    hold(&OF_ZENOH);
}
