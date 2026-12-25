// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The records of `conformance/suite/ats/records`, one of a live run of each test case on each of
//! two implementations whose answers select it, replayed with no implementation: each ends with the
//! verdict its run ended with. A directory is named by the upper tester the run was above.
//!
//! `wz-integration-tests` prints the record of every run it makes
//! (`tests/system/files/conformance_cases_netns.rs`), which is what a file here holds. A test case whose
//! documents send something else than they did then refuses its records, and they are made again.

use std::sync::Arc;
use std::time::Duration;

use sce_rust_runtime::test::Trace;
use wz_conformance_run::{
    cases, prepare, run, At, Cancel, Clock, Outcome, Over, Pics, Pixit, Record, Verdict,
};
use wz_conformance_suite::upper::{pics_of, UpperTesterFile};
use wz_conformance_suite::Suite;

macro_rules! records {
    ($($tester:literal: $($case:literal $verdict:ident),+;)+) => {
        &[$($((
            $tester,
            $case,
            Verdict::$verdict,
            include_str!(concat!(
                "../../../../../conformance/suite/ats/records/", $tester, "/", $case, ".json"
            )),
        ),)+)+]
    };
}

/// Each record: its upper tester, its test case, the verdict of its run and its text.
const RECORDS: &[(&str, &str, Verdict, &str)] = records![
    "zenoh-pico":
        "TP-JOIN-1" Pass, "TP-JOIN-2" Pass,
        "TP-KA-2" Pass, "TP-KA-3" Pass, "TP-CLOSE-3" Pass, "TP-DECL-3" Pass, "TP-DECL-4" Pass, "TP-DECL-5" Pass, "TP-DECL-6" Pass,
        "TP-CLOSE-1" Fail, "TP-CLOSE-2" Pass,
        "TP-OPEN-2" Fail, "TP-INT-1" Fail, "TP-BATCH-1" Pass,
        "TP-SN-2" Pass, "TP-FRAG-2" Fail, "TP-FRAG-3" Pass, "TP-FRAG-4" Pass,
        "TP-INIT-1" Pass, "TP-INIT-2" Pass, "TP-INIT-3" Fail, "TP-OPEN-1" Pass, "TP-EXT-1" Pass,
        "TP-EXT-2" Pass, "TP-BATCH-2" Pass, "TP-SN-1" Pass, "TP-FRAG-1" Pass, "TP-PUSH-1" Pass,
        "TP-PUSH-2" Pass, "TP-DECL-1" Pass, "TP-DECL-2" Pass, "TP-REQ-1" Pass, "TP-REQ-2" Pass,
        "TP-KE-1" Pass;
    "wz-zenoh-c":
        "TP-JOIN-1" Pass, "TP-JOIN-2" Pass,
        "TP-KA-2" Pass, "TP-KA-3" Pass, "TP-CLOSE-3" Pass, "TP-DECL-3" Pass, "TP-DECL-4" Pass, "TP-DECL-5" Pass, "TP-DECL-6" Pass, "TP-ROUTE-3" Pass,
        "TP-CLOSE-1" Pass, "TP-CLOSE-2" Pass,
        "TP-OPEN-2" Pass, "TP-INT-1" Pass, "TP-ROUTE-1" Pass, "TP-ROUTE-2" Pass,
        "TP-BATCH-1" Pass,
        "TP-SN-2" Pass, "TP-FRAG-2" Pass, "TP-FRAG-3" Pass, "TP-FRAG-4" Pass,
        "TP-INIT-1" Pass, "TP-INIT-2" Pass, "TP-INIT-3" Pass, "TP-OPEN-1" Pass, "TP-EXT-1" Pass,
        "TP-EXT-2" Pass, "TP-BATCH-2" Pass, "TP-SN-1" Pass, "TP-FRAG-1" Pass, "TP-PUSH-1" Pass,
        "TP-PUSH-2" Pass, "TP-DECL-1" Pass, "TP-DECL-2" Pass, "TP-REQ-1" Pass, "TP-REQ-2" Pass,
        "TP-KE-1" Pass;
];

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

fn replayed(tester: &str, case: &str, record: &Record) -> Outcome {
    let prepared = prepare(case, &answers(tester), &environment())
        .unwrap_or_else(|why| panic!("{case} on {tester} is not run: {why}"));
    let over = Over::Recorded(record);
    run(
        &prepared,
        over,
        Arc::new(Still),
        &mut |_| {},
        &Cancel::default(),
    )
}

fn record_of(tester: &str, case: &str) -> &'static str {
    let mut of = RECORDS.iter().filter(|of| (of.0, of.1) == (tester, case));
    of.next().expect("a record of the case").3
}

#[test]
fn each_record_replays_to_the_verdict_of_its_run() {
    for (tester, case, expected, text) in RECORDS {
        let record = Record::parse(text).unwrap_or_else(|why| panic!("{tester} {case}: {why}"));
        match replayed(tester, case, &record) {
            Outcome::Judged { verdict, .. } => {
                assert_eq!(verdict, *expected, "{case} on {tester}");
            }
            other => panic!("{case} on {tester} has no verdict: {other:?}"),
        }
    }
}

/// A test case added to the suite is added here with a record of a run that passed.
#[test]
fn every_case_has_a_record_that_passes() {
    let listed = cases(&answers("wz-zenoh-c")).expect("the cases of the suite");
    for case in listed {
        let passes = |of: &&(&str, &str, Verdict, &str)| of.1 == case.id && of.2 == Verdict::Pass;
        assert!(RECORDS.iter().any(|of| passes(&of)), "{}", case.id);
    }
}

/// The verdict is read off what the implementation sent: without its Close, the run that passed
/// fails.
#[test]
fn a_record_less_the_message_judged_no_longer_passes() {
    let (tester, case) = ("wz-zenoh-c", "TP-INIT-3");
    let mut trace = Trace::parse(record_of(tester, case)).expect("a trace");
    let close = trace.inputs.iter().rposition(|input| input.port == "link");
    trace
        .inputs
        .remove(close.expect("the implementation's Close"));
    let less = Record::parse(&trace.canonical_text()).expect("a record");
    let outcome = replayed(tester, case, &less);
    let Outcome::Judged { verdict, .. } = outcome else {
        panic!("no verdict: {outcome:?}");
    };
    assert_eq!(verdict, Verdict::Fail);
}

#[test]
fn a_record_of_another_case_is_refused() {
    let record = Record::parse(record_of("zenoh-pico", "TP-INIT-1")).expect("a record");
    let outcome = replayed("zenoh-pico", "TP-INIT-2", &record);
    let Outcome::TestSystem { at, why, .. } = outcome else {
        panic!("a verdict: {outcome:?}");
    };
    assert_eq!(at, At::Record);
    assert!(why.contains("tp_init_1"), "{why}");
}
