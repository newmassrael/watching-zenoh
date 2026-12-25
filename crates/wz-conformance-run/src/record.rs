// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The record of a run: what crossed the system adapter, which a later run replays.

use sce_rust_runtime::test::{Recorded, Trace, TraceMessage};

/// What crossed the system adapter in one run of one test case: each message with its instant,
/// its system port, and its octets or value. Its text is SCE's `sce-test-trace.v1`.
///
/// A record of a run that ended before its verdict holds what crossed until then, and a replay of
/// it is no replay of a verdict.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record(Trace);

impl Record {
    /// The record of the text a record gave ([`Self::text`]).
    ///
    /// Refused: a text that is no trace in its one canonical form, or one that states no outputs.
    pub fn parse(text: &str) -> Result<Record, String> {
        let trace = Trace::parse(text).map_err(|refused| refused.to_string())?;
        if trace.outputs.is_none() {
            return Err("the record states no outputs, so a replay is held to nothing".to_string());
        }
        Ok(Record(trace))
    }

    /// The record's text, one line of canonical JSON.
    pub fn text(&self) -> String {
        self.0.canonical_text()
    }

    /// The suite the record is of.
    pub fn suite(&self) -> &str {
        &self.0.suite
    }

    /// The test case the record is of, as the suite names it.
    pub fn test_case(&self) -> &str {
        &self.0.test_case
    }

    /// The record of a run of `test_case` of `suite` that saw `recorded` cross.
    pub(crate) fn of(suite: &str, test_case: &str, recorded: &Recorded) -> Record {
        Record(recorded.trace(suite, test_case))
    }

    pub(crate) fn trace(&self) -> &Trace {
        &self.0
    }

    /// Where the outputs of a replay part from the record's, in words; none when they are the
    /// same messages on the same ports in the same order.
    ///
    /// Their instants are not held: a record is of a live run, whose inputs came when they came.
    pub(crate) fn parted(&self, replayed: &Recorded) -> Option<String> {
        let held = self.0.outputs.as_deref().unwrap_or_default();
        let sent = &replayed.outputs;
        let same = |a: &TraceMessage, b: &TraceMessage| {
            (&a.port, &a.message_type, &a.payload) == (&b.port, &b.message_type, &b.payload)
        };
        let named = |message: Option<&TraceMessage>| {
            message.map_or_else(
                || "nothing".to_string(),
                |message| format!("{} on {}", message.message_type, message.port),
            )
        };
        let longer = held.len().max(sent.len());
        let index = (0..longer).find(|index| match (held.get(*index), sent.get(*index)) {
            (Some(held), Some(sent)) => !same(held, sent),
            _ => true,
        })?;
        Some(format!(
            "output {index} differs: the replay sent {}, and the record holds {}",
            named(sent.get(index)),
            named(held.get(index))
        ))
    }
}

#[cfg(test)]
mod tests {
    use sce_rust_runtime::test::TracePayload;

    use super::*;

    fn message(port: &str, octets: &[u8]) -> TraceMessage {
        TraceMessage {
            at: 5,
            port: port.to_string(),
            message_type: "Frame".to_string(),
            payload: TracePayload::Octets(octets.to_vec()),
        }
    }

    fn recorded(outputs: &[TraceMessage]) -> Recorded {
        Recorded {
            inputs: vec![message("link", &[9])],
            outputs: outputs.to_vec(),
        }
    }

    #[test]
    fn a_record_is_read_back_from_its_text() {
        let record = Record::of("suite", "case", &recorded(&[message("ut", &[1, 2])]));
        let text = record.text();
        assert_eq!(Record::parse(&text), Ok(record.clone()));
        assert_eq!((record.suite(), record.test_case()), ("suite", "case"));
        assert!(!text.contains('\n'));
        assert!(Record::parse("{}").is_err());
    }

    #[test]
    fn a_record_with_no_outputs_stated_is_refused() {
        let mut trace = Record::of("suite", "case", &recorded(&[])).0;
        trace.outputs = None;
        let refused = Record::parse(&trace.canonical_text()).unwrap_err();
        assert!(refused.contains("states no outputs"), "{refused}");
    }

    #[test]
    fn a_replay_parts_from_its_record_at_the_first_other_output() {
        let [one, two] = [message("ut", &[1]), message("link", &[2])];
        let record = Record::of("s", "c", &recorded(&[one.clone(), two.clone()]));
        let mut later = one.clone();
        later.at = 900;
        assert_eq!(record.parted(&recorded(&[later, two.clone()])), None);
        for (outputs, index, named) in [
            (vec![one.clone()], 1, "sent nothing"),
            (
                vec![one.clone(), two.clone(), one.clone()],
                2,
                "holds nothing",
            ),
            (vec![one.clone(), message("link", &[3])], 1, "Frame on link"),
            (vec![message("link", &[1]), two], 0, "Frame on ut"),
        ] {
            let parted = record.parted(&recorded(&outputs)).expect("it parts");
            assert!(parted.starts_with(&format!("output {index} ")), "{parted}");
            assert!(parted.contains(named), "{parted}");
        }
    }
}
