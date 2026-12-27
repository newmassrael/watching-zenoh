// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The run of a test case from a record: its verdict, its log, and the records that give none.

use std::net::{Ipv4Addr, SocketAddr};

use sce_rust_runtime::test::{Recorded, TraceMessage, TracePayload};
use wz_conformance_run::{At, Cancel, ComponentEnd, Outcome, Over, Record, Verdict};

use crate::case::{batch, failed, run, verdict, Log, BEGINS_AT, CONFORMS, FRAME};

/// A record of the test case `name` of `suite`, whose one input of the upper tester is its answer
/// and whose implementation answered with `answer`; the case sent `first_output` first.
fn recorded(suite: &str, name: &str, first_output: &[u8], answer: u8) -> Record {
    let message = |port: &str, octets: &[u8]| TraceMessage {
        at: 0,
        port: port.to_string(),
        message_type: FRAME.to_string(),
        payload: TracePayload::Octets(octets.to_vec()),
    };
    let recorded = Recorded {
        inputs: vec![message("ut", &[2]), message("link", &batch(&[answer]))],
        outputs: vec![message("ut", first_output), message("link", &batch(&[5]))],
    };
    let text = recorded.trace(suite, name).canonical_text();
    Record::parse(&text).expect("a record")
}

fn replayed(record: &Record) -> (Outcome, Log) {
    // A replay opens nothing, so the address of its link is not read.
    let nobody = SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0));
    run(
        ComponentEnd::Dials,
        nobody,
        Over::Recorded(record),
        &Cancel::default(),
    )
}

#[test]
fn a_record_of_the_run_gives_its_verdict_and_a_log_of_no_octets() {
    for (answer, expected) in [(CONFORMS, Verdict::Pass), (8, Verdict::Fail)] {
        let record = recorded("suite", "case", &[1], answer);
        let (outcome, log) = replayed(&record);
        assert_eq!(verdict(&outcome), expected);
        let Outcome::Judged { record: again, .. } = outcome else {
            panic!("judged");
        };
        assert_eq!(again, record);
        let head = &log[0].0;
        assert!(head.contains(&format!(r#""clock_at_us":"{BEGINS_AT}""#)));
        assert!(!head.contains("upper_tester"), "{head}");
        assert!(log.iter().all(|(_, octets)| octets.is_none()));
    }
}

#[test]
fn a_record_that_is_not_of_the_run_gives_no_verdict() {
    for (record, said) in [
        (
            recorded("suite", "other", &[1], CONFORMS),
            "the test case other",
        ),
        (recorded("other", "case", &[1], CONFORMS), "the suite other"),
        (
            recorded("suite", "case", &[3], CONFORMS),
            "output 0 differs",
        ),
    ] {
        let (outcome, _) = replayed(&record);
        let (at, why) = failed(&outcome);
        assert_eq!(*at, At::Record);
        assert!(why.contains(said), "{why}");
    }
    let text = recorded("suite", "case", &[1], CONFORMS).text();
    let unread = text.replacen(FRAME, "Other", 1);
    let unread = Record::parse(&unread).expect("a trace");
    assert_eq!(*failed(&replayed(&unread).0).0, At::Record);
}

/// The log is handed before the record is found to be another run's, so its verdict is not the run's.
#[test]
fn the_log_of_a_record_that_is_not_of_the_run_tells_a_verdict_the_run_has_not() {
    let (outcome, log) = replayed(&recorded("suite", "case", &[3], CONFORMS));
    assert_eq!(*failed(&outcome).0, At::Record);
    let (last, _) = log.last().expect("the log of the run");
    assert!(last.contains("\"kind\":\"test-case-ended\""), "{last}");
}

#[test]
fn a_cancelled_replay_gives_no_verdict() {
    let record = recorded("suite", "case", &[1], CONFORMS);
    let cancel = Cancel::default();
    cancel.cancel();
    let nobody = SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0));
    let (outcome, log) = run(
        ComponentEnd::Dials,
        nobody,
        Over::Recorded(&record),
        &cancel,
    );
    assert!(matches!(outcome, Outcome::Cancelled { .. }), "{outcome:?}");
    assert_eq!(log.len(), 1, "the first record alone: {log:?}");
}
