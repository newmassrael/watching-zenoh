// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The records of `conformance/suite/ats/records`, one of a live run of each test case on each of
//! two implementations whose answers select it, replayed with no implementation: each ends with the
//! verdict `conformance/suite/ats/expected` says of the implementation, which is the one its run
//! ended with. A directory is named by the upper tester the run was above. Where neither of the two
//! passes a test case, another implementation that does has a record of it too. Upstream zenoh, the
//! release the suite's requirements are written from, has one of every test case its answers
//! select, so what it is said to do in each is held by a run of it and not by the expectation alone.
//!
//! `wz-integration-tests` prints the record of every run it makes
//! (`tests/system/files/conformance_cases_netns.rs`), which is what a file here holds. A test case whose
//! documents send something else than they did then refuses its records, and they are made again.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use sce_rust_runtime::test::Trace;
use wz_codegen_build::data_dir;
use wz_conformance_run::{
    cases, prepare, run, At, Cancel, Clock, Outcome, Over, Pics, Pixit, Record, Selected, Verdict,
    MOST_LOG_OCTETS,
};
use wz_conformance_suite::expected;
use wz_conformance_suite::upper::{pics_of, UpperTesterFile};
use wz_conformance_suite::Suite;

/// A record: its upper tester, its test case, the verdict expected of its run and its text.
struct Kept {
    tester: String,
    case: String,
    expected: String,
    text: String,
}

/// Every record the directory holds.
fn records() -> Vec<Kept> {
    let expected = expected::read(&data_dir("conformance/suite/ats/expected")).expect("verdicts");
    let mut out = Vec::new();
    for of_tester in entries(&data_dir("conformance/suite/ats/records")) {
        let tester = name_of(&of_tester);
        for path in entries(&of_tester) {
            let file = name_of(&path);
            let case = file.strip_suffix(".json").expect("a record is JSON");
            let of_case = expected.iter().find(|(id, _)| id == case);
            let (_, of_case) = of_case.unwrap_or_else(|| panic!("{tester}: {file}"));
            out.push(Kept {
                expected: of_case.libraries[&tester].clone(),
                text: fs::read_to_string(&path).expect("a record's text"),
                case: case.to_owned(),
                tester: tester.clone(),
            });
        }
    }
    out
}

fn entries(dir: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(dir).expect("a directory of the records");
    entries
        .map(|entry| entry.expect("an entry").path())
        .collect()
}

fn name_of(path: &Path) -> String {
    let name = path.file_name().expect("a name");
    name.to_string_lossy().into_owned()
}

/// A replay waits on no clock, so this one stands still.
struct Still;

impl Clock for Still {
    fn elapsed(&self) -> Duration {
        Duration::ZERO
    }
}

/// The environment the records were made in. The batch size is what a tcp link of its loopback
/// device makes of the 65535 bytes zenoh is configured with.
fn environment() -> Pixit {
    [
        ("X-LT-LOCATORS", "tcp/127.0.0.1:7447"),
        ("X-IUT-LOCATORS", "tcp/127.0.0.1:7448"),
        ("X-GROUP-LOCATOR", "udp/224.0.0.224:7446#iface=lo"),
        ("X-LT-GROUP-INTERFACE", "127.0.0.1"),
        ("X-IUT-BATCH-UNICAST", "65480"),
        ("X-IUT-BATCH-MCAST", "8192"),
        ("X-IUT-LEASE", "10000"),
        ("X-IUT-KA-PER-LEASE", "4"),
        ("X-TIMER-TOLERANCE-MS", "500"),
    ]
    .map(|(item, answer)| (item.to_owned(), answer.to_owned()))
    .into()
}

fn answers(tester: &str) -> Pics {
    let file = UpperTesterFile::committed().expect("the suite's file of the upper testers");
    let mut of = file.testers.iter().filter(|of| of.id == tester);
    let of = of.next().expect("an upper tester of the suite");
    let suite = Suite::committed().expect("the suite");
    let pics = pics_of(&suite, of).expect("answers that answer the proforma");
    pics.expect("the library's answers")
}

fn replayed(tester: &str, case: &str, record: &Record, log: &mut Vec<String>) -> Outcome {
    let prepared = prepare(case, &answers(tester), &environment())
        .unwrap_or_else(|why| panic!("{case} on {tester} is not run: {why}"));
    let over = Over::Recorded(record);
    run(
        &prepared,
        over,
        Arc::new(Still),
        &mut |line| log.push(line.json.to_string()),
        &Cancel::default(),
    )
}

fn record_of(tester: &str, case: &str) -> String {
    let mut records = records().into_iter();
    let of = records.find(|of| of.tester == tester && of.case == case);
    of.expect("a record of the case").text
}

/// How many times over a log holds what any run here writes: another implementation, or a run on a
/// slower host, sends more than these did.
const TIMES_OVER: usize = 8;

#[test]
fn each_record_replays_to_the_verdict_of_its_run() {
    // Every record that does not is named at once: each is made again by a live run of its own.
    let mut wrong = Vec::new();
    for kept in records() {
        let (tester, case) = (&kept.tester, &kept.case);
        let record = Record::parse(&kept.text);
        let record = record.unwrap_or_else(|why| panic!("{tester} {case}: {why}"));
        let mut log = Vec::new();
        match replayed(tester, case, &record, &mut log) {
            Outcome::Judged { verdict, .. } => {
                let octets: usize = log.iter().map(String::len).sum();
                if verdict.name() != kept.expected {
                    let (verdict, log) = (verdict.name(), log.join("\n"));
                    let expected = &kept.expected;
                    wrong.push(format!(
                        "{case} on {tester} is {verdict}, not {expected}:\n{log}"
                    ));
                }
                let holds = octets * TIMES_OVER <= MOST_LOG_OCTETS;
                assert!(holds, "{case} on {tester} wrote {octets} octets");
            }
            other => wrong.push(format!("{case} on {tester} has no verdict: {other:?}")),
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A test case is added to the suite with a record of a run that passed.
#[test]
fn every_case_has_a_record_that_passes() {
    let records = records();
    let listed = cases(&answers("wz-zenoh-c")).expect("the cases of the suite");
    for case in listed {
        let mut of_case = records.iter().filter(|of| of.case == case.id);
        assert!(of_case.any(|of| of.expected == "pass"), "{}", case.id);
    }
}

/// The runs above the library of the upstream release itself: a test case with no record of one is
/// expected to end some way that no run of zenoh has been held to.
#[test]
fn every_case_upstream_zenoh_selects_has_a_record_on_it() {
    let records = records();
    let listed = cases(&answers("zenoh")).expect("the cases of the suite");
    let missing: Vec<_> = listed
        .into_iter()
        .filter(|case| matches!(case.selected, Selected::Yes))
        .filter(|case| {
            !records
                .iter()
                .any(|of| of.tester == "zenoh" && of.case == case.id)
        })
        .map(|case| case.id)
        .collect();
    assert!(missing.is_empty(), "no record of {}", missing.join(" "));
}

/// The verdict is read off what the implementation sent: without its Close, the run that passed
/// fails.
#[test]
fn a_record_less_the_message_judged_no_longer_passes() {
    let (tester, case) = ("wz-zenoh-c", "TP-INIT-3");
    let mut trace = Trace::parse(&record_of(tester, case)).expect("a trace");
    let close = trace.inputs.iter().rposition(|input| input.port == "link");
    trace
        .inputs
        .remove(close.expect("the implementation's Close"));
    let less = Record::parse(&trace.canonical_text()).expect("a record");
    let outcome = replayed(tester, case, &less, &mut Vec::new());
    let Outcome::Judged { verdict, .. } = outcome else {
        panic!("no verdict: {outcome:?}");
    };
    assert_eq!(verdict, Verdict::Fail);
}

#[test]
fn a_record_of_another_case_is_refused() {
    let record = Record::parse(&record_of("zenoh-pico", "TP-INIT-1")).expect("a record");
    let outcome = replayed("zenoh-pico", "TP-INIT-2", &record, &mut Vec::new());
    let Outcome::TestSystem { at, why, .. } = outcome else {
        panic!("a verdict: {outcome:?}");
    };
    assert_eq!(at, At::Record);
    assert!(why.contains("tp_init_1"), "{why}");
}
