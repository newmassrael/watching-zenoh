// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The verdict log of a run, a record at a time.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::time::Duration;

use sce_rust_runtime::json::{self, Value};
use sce_rust_runtime::test::{
    canonical, Configuration, TestLogEvent, TestLogRecord, TEST_LOG_SCHEMA,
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

/// The most octets the lines of one run's log hold together, its first line aside.
///
/// What a run keeps grows with its log: the lines its caller has not taken yet, the runtime's own
/// log and the record. It is also the most the run is handed of one link, which bounds what
/// arrived and the run has not taken yet. An implementation that sends without end would have them take the memory of
/// the test system. The bound is of what a run writes and not of what waits for the caller, so a
/// caller that takes its lines slowly changes no outcome.
pub const MOST_LOG_OCTETS: usize = 64 * 1024 * 1024;

/// One line of a log, made: what a [`LogRecord`] lends.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Line {
    pub(crate) json: String,
    pub(crate) octets: Option<TapSpan>,
    pub(crate) unsent: Option<String>,
}

impl Line {
    /// The line of a record whose message is of no crossing.
    pub(crate) fn uncrossed(record: &TestLogRecord) -> Self {
        Self::of(record, None)
    }

    fn of(record: &TestLogRecord, crossed: Option<&Crossed>) -> Self {
        Line {
            json: line(&record.to_value()),
            octets: crossed.and_then(|crossed| crossed.octets.clone()),
            unsent: crossed.and_then(|crossed| crossed.unsent.as_ref().map(ToString::to_string)),
        }
    }
}

/// Finds where the message of each record of a run crossed.
///
/// A record names the port of a component, and what crossed names a system port; the mappings of
/// the configuration join them. The messages of one system port cross in one order, which is the
/// order of the records of them, so the n-th record of a direction is the n-th crossing. A message
/// received is one detected before, in the order of the port's queue.
pub(crate) struct Lines {
    configuration: Configuration,
    /// How many records of each kind there were of a message of each system port.
    counts: BTreeMap<(String, &'static str), usize>,
}

impl Lines {
    pub(crate) fn of(configuration: Configuration) -> Self {
        Lines {
            configuration,
            counts: BTreeMap::new(),
        }
    }

    /// Whether `event` is of a message the run hands its system adapter.
    pub(crate) fn leaves(&self, event: &TestLogEvent) -> bool {
        let of = self.crosses(event);
        of.is_some_and(|(_, direction)| direction == Direction::ToImplementation)
    }

    /// The system port the message of `event` crosses at, and its direction.
    fn crosses(&self, event: &TestLogEvent) -> Option<(&str, Direction)> {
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
        let mut mappings = self.configuration.mappings.iter();
        let (_, system_port) = mappings
            .find(|(endpoint, _)| (&endpoint.component, &endpoint.port) == (component, port))?;
        Some((system_port, direction))
    }

    /// The line of `record`, the next one of the run, with `crossed` what crossed until now.
    pub(crate) fn line(&mut self, record: &TestLogRecord, crossed: &[Crossed]) -> Line {
        let Some((port, direction)) = self.crosses(&record.event) else {
            return Line::uncrossed(record);
        };
        let port = port.to_string();
        let mut of_port = crossed
            .iter()
            .filter(|crossed| (crossed.port.as_str(), crossed.direction) == (&port, direction));
        let count = self.counts.entry((port.clone(), record.event.kind()));
        let count = count.or_default();
        let nth = *count;
        *count += 1;
        Line::of(record, of_port.nth(nth))
    }
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;

    use sce_rust_runtime::test::{Endpoint, MessageContent};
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
        let content = MessageContent::Value(Value::Null);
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
                content,
            },
            _ => TestLogEvent::MessageReceived {
                component,
                port,
                message_type,
                content,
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
        let mut lines = Lines::of(configuration());
        let lines: Vec<Line> = records
            .iter()
            .map(|record| lines.line(record, &crossed))
            .collect();
        let unsent = lines.iter().map(|line| line.unsent.as_deref());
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
        let spans: Vec<Option<TapSpan>> = lines.into_iter().map(|line| line.octets).collect();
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
}
