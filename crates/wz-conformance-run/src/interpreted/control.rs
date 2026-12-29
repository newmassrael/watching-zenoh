// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The messages of an adapter control port (`ac/`), as the values the lower tester's adapter reads
//! and makes.

use std::time::Duration;

use sce_rust_runtime::test::Message;
use wz_conformance_lt::adapter::Asked;
use wz_conformance_lt::stream_link::{Closed, Split};

use crate::AdapterControl;

use super::value::{message, Datum};

/// The record of what a control port gives the component: the implementation ended the link.
pub(super) const LINK_CLOSED: &str = "ac_link_closed";
/// The record of what it takes: the next message of the link leaves as two writes.
pub(super) const SPLIT_NEXT_WRITE: &str = "ac_split_next_write";
/// The record of what it takes: the next message of the link leaves in one write with those after it.
pub(super) const JOIN_NEXT_WRITE: &str = "ac_join_next_write";
/// The record of what it takes: the reading of the link is held, or the hold ends.
pub(super) const HOLD_READS: &str = "ac_hold_reads";
/// The record of what it takes: the lower tester ends the link.
pub(super) const CLOSE_LINK: &str = "ac_close_link";

/// The control port on the system port `port`.
pub(super) fn control(port: String) -> AdapterControl {
    AdapterControl {
        port,
        link_closed,
        asked_of,
    }
}

fn link_closed(how: Closed) -> Message {
    let how = match how {
        Closed::Eof => "eof",
        Closed::Reset => "reset",
    };
    let how = Datum::Variant(how.to_string());
    message(
        LINK_CLOSED,
        Datum::Record(vec![("how".to_string(), Some(how))]),
    )
}

fn asked_of(message: &Message) -> Option<Asked> {
    let value = message.value_as::<Datum>()?;
    match message.type_name() {
        SPLIT_NEXT_WRITE => split_of(value).map(Asked::Split),
        JOIN_NEXT_WRITE => match value.field("more") {
            Some(Datum::Integer(more)) => u8::try_from(*more).ok().map(Asked::Join),
            _ => None,
        },
        HOLD_READS => match value.field("step") {
            Some(Datum::Variant(step)) => Some(Asked::Hold(step == "begin")),
            _ => None,
        },
        CLOSE_LINK => match value.field("how") {
            Some(Datum::Variant(how)) if how == "eof" => Some(Asked::Close),
            _ => None,
        },
        _ => None,
    }
}

fn split_of(value: &Datum) -> Option<Split> {
    let number = |id| match value.field(id) {
        Some(Datum::Integer(number)) => Some(*number),
        _ => None,
    };
    Some(Split {
        first_octets: u16::try_from(number("first_octets")?).ok()?,
        gap: Duration::from_micros(number("gap_us")?),
    })
}

#[cfg(test)]
mod tests {
    use super::super::record_named;
    use super::super::value::Type;
    use super::*;

    #[test]
    fn a_link_s_end_is_a_value_of_its_record() {
        let of = Type::Record(record_named(LINK_CLOSED).unwrap());
        for (how, name) in [(Closed::Eof, "eof"), (Closed::Reset, "reset")] {
            let made = link_closed(how);
            assert_eq!(made.type_name(), LINK_CLOSED);
            let value = made.value_as::<Datum>().unwrap();
            assert_eq!(of.held(&value.canonical()).as_ref(), Ok(value));
            assert_eq!(
                value.field("how"),
                Some(&Datum::Variant(name.to_string())),
                "{how:?}"
            );
        }
    }

    #[test]
    fn a_split_is_read_of_its_record_and_of_no_other() {
        let of = record_named(SPLIT_NEXT_WRITE).unwrap();
        let ids: Vec<&str> = of.fields.iter().map(|field| field.id.as_str()).collect();
        assert_eq!(ids, ["first_octets", "gap_us"]);
        let split = |record: &str, first: u64| {
            let fields = [("first_octets", first), ("gap_us", 50)];
            let fields = fields.map(|(id, held)| (id.to_string(), Some(Datum::Integer(held))));
            asked_of(&message(record, Datum::Record(fields.to_vec())))
        };
        let expected = Split {
            first_octets: 7,
            gap: Duration::from_micros(50),
        };
        assert_eq!(split(SPLIT_NEXT_WRITE, 7), Some(Asked::Split(expected)));
        assert_eq!(split(SPLIT_NEXT_WRITE, 1 << 16), None);
        assert_eq!(split(LINK_CLOSED, 7), None);
        assert_eq!(split(HOLD_READS, 7), None);
        assert_eq!(asked_of(&link_closed(Closed::Eof)), None);
    }

    #[test]
    fn a_join_is_read_of_its_record() {
        let of = Type::Record(record_named(JOIN_NEXT_WRITE).unwrap());
        let join = |more| Datum::Record(vec![("more".to_string(), Some(Datum::Integer(more)))]);
        assert_eq!(of.held(&join(2).canonical()), Ok(join(2)));
        let asked = |value| asked_of(&message(JOIN_NEXT_WRITE, value));
        assert_eq!(asked(join(2)), Some(Asked::Join(2)));
        assert_eq!(asked(join(1 << 8)), None);
        assert_eq!(asked(Datum::Record(Vec::new())), None);
    }

    #[test]
    fn an_end_of_the_link_is_read_of_its_record() {
        let of = Type::Record(record_named(CLOSE_LINK).unwrap());
        let close = |how: &str| {
            let how = Datum::Variant(how.to_string());
            Datum::Record(vec![("how".to_string(), Some(how))])
        };
        assert_eq!(of.held(&close("eof").canonical()), Ok(close("eof")));
        let asked = |value| asked_of(&message(CLOSE_LINK, value));
        assert_eq!(asked(close("eof")), Some(Asked::Close));
        assert_eq!(asked(close("reset")), None);
        assert_eq!(asked(Datum::Record(Vec::new())), None);
    }

    #[test]
    fn a_hold_is_read_of_its_record() {
        let of = Type::Record(record_named(HOLD_READS).unwrap());
        for (step, held) in [("begin", true), ("end", false)] {
            let step = Datum::Variant(step.to_string());
            let value = Datum::Record(vec![("step".to_string(), Some(step))]);
            assert_eq!(of.held(&value.canonical()).as_ref(), Ok(&value));
            let asked = asked_of(&message(HOLD_READS, value));
            assert_eq!(asked, Some(Asked::Hold(held)));
        }
    }
}
