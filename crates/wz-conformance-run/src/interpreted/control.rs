// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The messages of an adapter control port (`ac/`), as the values the lower tester's adapter reads
//! and makes.

use std::time::Duration;

use sce_rust_runtime::test::Message;
use wz_conformance_lt::stream_link::{Closed, Split};

use crate::AdapterControl;

use super::value::{message, Datum};

/// The record of what a control port gives the component: the implementation ended the link.
pub(super) const LINK_CLOSED: &str = "ac_link_closed";
/// The record of what it takes: the next message of the link leaves as two writes.
pub(super) const SPLIT_NEXT_WRITE: &str = "ac_split_next_write";

/// The control port on the system port `port`.
pub(super) fn control(port: String) -> AdapterControl {
    AdapterControl {
        port,
        link_closed,
        split_of,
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

fn split_of(message: &Message) -> Option<Split> {
    if message.type_name() != SPLIT_NEXT_WRITE {
        return None;
    }
    let value = message.value_as::<Datum>()?;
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
            split_of(&message(record, Datum::Record(fields.to_vec())))
        };
        let expected = Split {
            first_octets: 7,
            gap: Duration::from_micros(50),
        };
        assert_eq!(split(SPLIT_NEXT_WRITE, 7), Some(expected));
        assert_eq!(split(SPLIT_NEXT_WRITE, 1 << 16), None);
        assert_eq!(split(LINK_CLOSED, 7), None);
        assert_eq!(split_of(&link_closed(Closed::Eof)), None);
    }
}
