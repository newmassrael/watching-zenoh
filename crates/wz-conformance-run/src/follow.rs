// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What follows a run as it goes: its log, a line at a time, and what stops it.

use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use sce_rust_runtime::test::{
    Configuration, Crossing, Instant, RecordSink, Stop, SystemAdapter, TestLogRecord,
};
use wz_conformance_lt::tap::Crossings;

use crate::log::{Line, Lines};

/// The log of a run on its way to whoever is handed it.
///
/// The runtime writes the record of a message before it hands the message to the system adapter,
/// and nothing between the two. So the line of a message that leaves waits for the adapter's
/// return, which is when it is known what carried it.
struct Written {
    lines: Lines,
    crossings: Crossings,
    /// The record of the message the adapter is to be handed.
    leaving: Option<TestLogRecord>,
    to: Sender<Line>,
    /// The octets the lines may hold together, and those they do. The line that would hold more is
    /// not handed, nor is one after it.
    most: usize,
    octets: usize,
}

impl Written {
    fn record(&mut self, record: &TestLogRecord) {
        self.rest();
        if self.lines.leaves(&record.event) {
            self.leaving = Some(record.clone());
        } else {
            self.hand(record);
        }
    }

    /// The adapter returned from the send of the message that leaves.
    fn sent(&mut self) {
        if let Some(record) = self.leaving.take() {
            self.hand(&record);
        }
    }

    /// Hand the line of a message the adapter was not handed, if there is one: its codec refused
    /// it, so it is no crossing and none is counted for it.
    fn rest(&mut self) {
        if let Some(record) = self.leaving.take() {
            self.give(Line::uncrossed(&record));
        }
    }

    fn hand(&mut self, record: &TestLogRecord) {
        let crossed = self.crossings.lock();
        let crossed = crossed.unwrap_or_else(PoisonError::into_inner);
        let line = self.lines.line(record, &crossed);
        drop(crossed);
        self.give(line);
    }

    fn is_over(&self) -> bool {
        self.octets > self.most
    }

    fn give(&mut self, line: Line) {
        if self.is_over() {
            return;
        }
        self.octets = self.octets.saturating_add(line.json.len());
        if self.is_over() {
            return;
        }
        // Nobody takes the lines of a run whose caller's log panicked: the run is being stopped.
        let _ = self.to.send(line);
    }
}

/// The log of a run, which its sink writes and its adapter's returns complete.
#[derive(Clone)]
pub(crate) struct RunLog(Arc<Mutex<Written>>);

impl RunLog {
    /// The log of a run of `configuration`, its messages found in `crossings`, handed `to` a
    /// receiver, of lines that hold `most` octets together.
    pub(crate) fn new(
        configuration: Configuration,
        crossings: Crossings,
        to: Sender<Line>,
        most: usize,
    ) -> Self {
        RunLog(Arc::new(Mutex::new(Written {
            lines: Lines::of(configuration),
            crossings,
            leaving: None,
            to,
            most,
            octets: 0,
        })))
    }

    fn lock(&self) -> MutexGuard<'_, Written> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What the runtime hands each record.
    pub(crate) fn sink(&self) -> RecordSink {
        let log = self.clone();
        Box::new(move |record| log.lock().record(record))
    }

    /// Whether the run wrote more than its log holds.
    fn is_over(&self) -> bool {
        self.lock().is_over()
    }

    /// The run ended: hand what still waits. Whether it wrote more than its log holds.
    pub(crate) fn end(&self) -> bool {
        self.lock().rest();
        self.is_over()
    }
}

/// A system adapter that hands a run on to another, and stops the run that is to stop, or that
/// wrote more than its log holds.
pub(crate) struct Followed {
    pub(crate) inner: Box<dyn SystemAdapter>,
    pub(crate) log: RunLog,
    /// Whether the run is to stop: it is cancelled, or its test system failed.
    pub(crate) stops: Box<dyn Fn() -> bool + Send>,
    /// Stops the run.
    pub(crate) stop: Stop,
}

impl Followed {
    /// Stop the run if it is to. The run looks for its stop each time its adapter has answered,
    /// and takes an answer given before the stop at its word. An adapter that is cancelled
    /// answers that nothing will come, so the stop is raised here, after that answer, and not by
    /// whoever cancels.
    fn look(&self) {
        if (self.stops)() || self.log.is_over() {
            self.stop.stop();
        }
    }
}

impl SystemAdapter for Followed {
    fn send(&mut self, system_port: &str, crossing: &Crossing, now: Instant) {
        self.inner.send(system_port, crossing, now);
        self.log.lock().sent();
    }

    fn next_input(&self) -> Option<Instant> {
        let next = self.inner.next_input();
        self.look();
        next
    }

    fn take_inputs_due(&mut self, now: Instant) -> Vec<(String, Crossing)> {
        let due = self.inner.take_inputs_due(now);
        self.look();
        due
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{channel, Receiver};

    use sce_rust_runtime::json::Value;
    use sce_rust_runtime::test::{Endpoint, TestLogEvent};
    use wz_conformance_lt::tap::{Crossed, Direction, TapSpan};

    use super::*;

    fn octets() -> Crossing {
        Crossing::Octets {
            type_name: "Frame".to_string(),
            octets: vec![1],
        }
    }

    /// An adapter each send of which crosses on the system port `link`.
    struct Carries(Crossings);

    impl SystemAdapter for Carries {
        fn send(&mut self, system_port: &str, _crossing: &Crossing, _now: Instant) {
            let mut crossed = self.0.lock().unwrap();
            let nth = u64::try_from(crossed.len()).unwrap();
            crossed.push(Crossed {
                port: system_port.to_string(),
                direction: Direction::ToImplementation,
                octets: Some(span(nth)),
                unsent: None,
            });
        }

        fn next_input(&self) -> Option<Instant> {
            Some(8)
        }

        fn take_inputs_due(&mut self, _now: Instant) -> Vec<(String, Crossing)> {
            vec![("link".to_string(), octets())]
        }
    }

    fn span(nth: u64) -> TapSpan {
        TapSpan {
            link: "link".to_string(),
            direction: Direction::ToImplementation,
            first: nth,
            last: nth,
        }
    }

    fn followed(stops: Arc<AtomicBool>) -> (Followed, Receiver<Line>) {
        followed_within(stops, usize::MAX)
    }

    fn followed_within(stops: Arc<AtomicBool>, most: usize) -> (Followed, Receiver<Line>) {
        let map = |port: &str, system: &str| (Endpoint::new("mtc", port), system.to_string());
        let configuration = Configuration {
            mappings: vec![map("wire", "link")],
            ..Configuration::default()
        };
        let crossings = Crossings::default();
        let (to, from) = channel();
        let followed = Followed {
            inner: Box::new(Carries(Arc::clone(&crossings))),
            log: RunLog::new(configuration, crossings, to, most),
            stops: Box::new(move || stops.load(Ordering::SeqCst)),
            stop: Stop::new(),
        };
        (followed, from)
    }

    fn sent(port: &str) -> TestLogRecord {
        TestLogRecord {
            at: 1,
            event: TestLogEvent::MessageSent {
                component: "mtc".to_string(),
                port: port.to_string(),
                message_type: "Frame".to_string(),
                value: Value::Null,
            },
        }
    }

    /// The octets of each line that came.
    fn came(from: &Receiver<Line>) -> Vec<Option<TapSpan>> {
        from.try_iter().map(|line| line.octets).collect()
    }

    #[test]
    fn the_line_of_a_message_that_leaves_waits_for_the_adapter_and_no_other_line_does() {
        let (mut followed, from) = followed(Arc::default());
        let mut sink = followed.log.sink();
        sink(&sent("between"));
        assert_eq!(came(&from), [None], "no adapter is handed it");
        sink(&sent("wire"));
        assert_eq!(came(&from), [], "the adapter has not returned");
        followed.send("link", &octets(), 1);
        assert_eq!(came(&from), [Some(span(0))]);
    }

    #[test]
    fn a_message_the_adapter_is_not_handed_has_a_line_and_no_crossing() {
        let (mut followed, from) = followed(Arc::default());
        let mut sink = followed.log.sink();
        sink(&sent("wire"));
        sink(&sent("wire"));
        assert_eq!(
            came(&from),
            [None],
            "the next record says it was not handed"
        );
        followed.send("link", &octets(), 1);
        assert_eq!(came(&from), [Some(span(0))], "it is counted as no crossing");
        sink(&sent("wire"));
        assert!(!followed.log.end());
        assert_eq!(came(&from), [None], "the end of the run says it too");
        assert!(!followed.log.end());
        assert_eq!(came(&from), []);
    }

    /// The bound is of the whole log and not of what waits: each line here is taken as it comes.
    #[test]
    fn a_run_that_writes_more_than_its_log_holds_is_stopped_at_the_next_answer() {
        let one = Line::uncrossed(&sent("between")).json.len();
        let (followed, from) = followed_within(Arc::default(), 2 * one);
        let mut sink = followed.log.sink();
        for _ in 0..2 {
            sink(&sent("between"));
            assert_eq!(came(&from), [None]);
        }
        followed.next_input();
        assert!(!followed.stop.is_stopped(), "the log is full and not over");
        for _ in 0..2 {
            sink(&sent("between"));
            assert_eq!(came(&from), [], "nothing after what the log holds");
        }
        assert!(!followed.stop.is_stopped());
        followed.next_input();
        assert!(followed.stop.is_stopped());
        assert!(followed.log.end());
    }

    #[test]
    fn a_run_that_is_to_stop_is_stopped_at_the_next_answer() {
        for asked in [
            (|followed| assert_eq!(followed.next_input(), Some(8))) as fn(&mut Followed),
            |followed| assert_eq!(followed.take_inputs_due(8).len(), 1),
        ] {
            let stops = Arc::new(AtomicBool::new(false));
            let (mut followed, _from) = followed(Arc::clone(&stops));
            asked(&mut followed);
            assert!(!followed.stop.is_stopped());
            stops.store(true, Ordering::SeqCst);
            asked(&mut followed);
            assert!(followed.stop.is_stopped());
        }
    }
}
