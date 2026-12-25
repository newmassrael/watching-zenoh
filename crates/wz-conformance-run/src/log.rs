// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The verdict log of a run, a record at a time.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::time::Duration;

use sce_rust_runtime::json::{self, Value};
use sce_rust_runtime::test::{
    canonical, Configuration, Instant, TestLogEvent, TestLogRecord, TEST_LOG_SCHEMA,
};
use wz_conformance_lt::clock::instant_of;
use wz_conformance_lt::tap::{Crossed, Direction, TapSpan};

/// One record of a run's log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogRecord<'a> {
    /// The record, one line of JSON: the run's first, then the records of an
    /// `sce-test-log.v1` as that log holds them.
    pub json: &'a str,
    /// Where on its link the message the record is of crossed. None for a record of no message,
    /// for a message no link carried (one between two components, or a value of an adapter
    /// control port), for a send that was not carried, and in a replay.
    pub octets: Option<TapSpan>,
    /// Of a `message-sent`, why the message was not carried: the test case sent it, and nothing of
    /// it reached the implementation. None for every other record, and in a replay.
    pub unsent: Option<String>,
}

/// The canonical text of `value`.
fn line(value: &Value) -> String {
    // A message's value is canonical by the rule of whoever made its type. A log is still
    // written when one is not.
    json::write_canonical(value).unwrap_or_else(|_| json::write(value))
}

/// The first record of the log of a run of `test_case` of `suite`: the upper tester's address, if
/// the run is given one, and the reading `since` of the caller's clock at the run's instant 0.
pub(crate) fn head(
    suite: &str,
    test_case: &str,
    upper_tester: Option<SocketAddr>,
    since: Duration,
) -> String {
    let text = |name: &str, text: &str| (name.to_string(), canonical::text(text));
    let mut members = vec![
        text("schema", TEST_LOG_SCHEMA),
        text("suite", suite),
        text("test_case", test_case),
        (
            "clock_at_us".to_string(),
            canonical::integer(instant_of(since)),
        ),
    ];
    if let Some(address) = upper_tester {
        members.push(text("upper_tester", &address.to_string()));
    }
    line(&Value::Object(members))
}

/// One line of a log, its message's octets, and why a send of it was not carried
/// ([`LogRecord`]).
pub(crate) type Line = (String, Option<TapSpan>, Option<String>);

/// The lines of `records` up to the instant `until`, if the run was stopped at one, each with
/// where its message crossed or why it did not.
///
/// A record names the port of a component, and what crossed (`crossed`) names a system port; the
/// mappings of `configuration` join them. The messages of one system port cross in one order,
/// which is the order of the records of them, so the n-th record of a direction is the n-th
/// crossing. A message received is one detected before, in the order of the port's queue.
pub(crate) fn lines(
    records: &[TestLogRecord],
    until: Option<Instant>,
    configuration: &Configuration,
    crossed: &[Crossed],
) -> Vec<Line> {
    let mut counts: BTreeMap<(&str, &'static str), usize> = BTreeMap::new();
    let mut crossing_of = |event: &TestLogEvent| {
        let (component, port, direction) = match event {
            TestLogEvent::MessageSent {
                component, port, ..
            } => (component, port, Direction::ToImplementation),
            TestLogEvent::MessageDetected {
                component, port, ..
            }
            | TestLogEvent::MessageReceived {
                component, port, ..
            } => (component, port, Direction::FromImplementation),
            _ => return None,
        };
        let (_, system_port) = configuration
            .mappings
            .iter()
            .find(|(endpoint, _)| (&endpoint.component, &endpoint.port) == (component, port))?;
        let count = counts.entry((system_port, event.kind())).or_default();
        let nth = *count;
        *count += 1;
        crossed
            .iter()
            .filter(|crossed| (&crossed.port, crossed.direction) == (system_port, direction))
            .nth(nth)
    };
    records
        .iter()
        .take_while(|record| until.is_none_or(|until| record.at <= until))
        .map(|record| {
            let crossed = crossing_of(&record.event);
            (
                line(&record.to_value()),
                crossed.and_then(|crossed| crossed.octets.clone()),
                crossed.and_then(|crossed| crossed.unsent.as_ref().map(ToString::to_string)),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;

    use sce_rust_runtime::test::{Endpoint, Verdict};
    use wz_conformance_lt::fault::{Fault, Unsent};

    use super::*;

    const TO: Direction = Direction::ToImplementation;
    const FROM: Direction = Direction::FromImplementation;

    #[test]
    fn the_first_record_names_the_run_and_the_address_used() {
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, 7));
        assert_eq!(
            head("s", "c", Some(address), Duration::from_micros(1500)),
            r#"{"clock_at_us":"1500","schema":"sce-test-log.v1","suite":"s","test_case":"c","upper_tester":"127.0.0.1:7"}"#
        );
        assert!(!head("s", "c", None, Duration::ZERO).contains("upper_tester"));
    }

    fn configuration() -> Configuration {
        let map = |port: &str, system: &str| (Endpoint::new("mtc", port), system.to_string());
        Configuration {
            mappings: vec![map("wire", "link"), map("ut", "ut")],
            ..Configuration::default()
        }
    }

    fn message(kind: &str, port: &str) -> TestLogEvent {
        let (component, port) = ("mtc".to_string(), port.to_string());
        let (message_type, value) = ("Frame".to_string(), Value::Null);
        match kind {
            "sent" => TestLogEvent::MessageSent {
                component,
                port,
                message_type,
                value,
            },
            "detected" => TestLogEvent::MessageDetected {
                component,
                port,
                message_type,
                value,
            },
            _ => TestLogEvent::MessageReceived {
                component,
                port,
                message_type,
                value,
            },
        }
    }

    fn span(link: &str, direction: Direction, first: u64, last: u64) -> Option<TapSpan> {
        Some(TapSpan {
            link: link.to_string(),
            direction,
            first,
            last,
        })
    }

    fn crossing(port: &str, direction: Direction, octets: Option<TapSpan>) -> Crossed {
        Crossed {
            port: port.to_string(),
            direction,
            octets,
            unsent: None,
        }
    }

    /// A send on `port` that was not carried.
    fn uncarried(port: &str) -> Crossed {
        Crossed {
            unsent: Some(Fault::Unsent {
                port: port.to_string(),
                why: Unsent::AfterClose,
            }),
            ..crossing(port, TO, None)
        }
    }

    #[test]
    fn a_record_of_a_message_says_where_on_its_link_it_crossed() {
        let crossed = [
            crossing("link", FROM, span("link", FROM, 0, 1)),
            crossing("ut", TO, span("ut", TO, 0, 0)),
            crossing("link", FROM, span("link", FROM, 2, 2)),
            uncarried("link"),
            crossing("link", TO, span("link", TO, 0, 1)),
        ];
        let events = [
            message("detected", "wire"),
            message("detected", "wire"),
            message("sent", "ut"),
            message("received", "wire"),
            message("sent", "wire"),
            message("sent", "wire"),
            message("received", "wire"),
            message("sent", "between"),
            message("sent", "wire"),
            TestLogEvent::TestCaseStarted,
        ];
        let records = events.map(|event| TestLogRecord { at: 1, event });
        let lines = lines(&records, None, &configuration(), &crossed);
        let unsent = lines.iter().map(|(_, _, unsent)| unsent.as_deref());
        let refused = "system port link: a send after the implementation ended the link";
        assert_eq!(
            unsent.collect::<Vec<_>>(),
            [
                None,
                None,
                None,
                None,
                Some(refused),
                None,
                None,
                None,
                None,
                None
            ],
            "the one send that was not carried says so"
        );
        let spans: Vec<Option<TapSpan>> = lines.into_iter().map(|(_, span, _)| span).collect();
        assert_eq!(
            spans,
            [
                span("link", FROM, 0, 1),
                span("link", FROM, 2, 2),
                span("ut", TO, 0, 0),
                span("link", FROM, 0, 1),
                None,
                span("link", TO, 0, 1),
                span("link", FROM, 2, 2),
                None,
                None,
                None,
            ],
            "a send that was not carried, one on an unmapped port and one past what crossed \
             have none"
        );
    }

    #[test]
    fn the_log_of_a_stopped_run_ends_at_the_instant_it_was_stopped() {
        let records = [0, 5, 6].map(|at| TestLogRecord {
            at,
            event: TestLogEvent::TestCaseEnded {
                verdict: Verdict::Pass,
            },
        });
        let kept = |until| lines(&records, until, &configuration(), &[]);
        assert_eq!(kept(None).len(), 3);
        let stopped = kept(Some(5));
        assert_eq!(stopped.len(), 2);
        assert_eq!(
            stopped[1].0,
            r#"{"at":"5","kind":"test-case-ended","verdict":"pass"}"#
        );
    }
}
