// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The rows of a connection's tables: their sizes, read back against a base that moved, and the
//! values a row refuses.

use crate::table::{
    Carried, NotRowed, RangeRow, Sent, SentRow, RANGE_ROWS, RANGE_ROW_BYTES, RECEIVE_RING_BYTES,
    SEND_RING_BYTES, SENT_ROWS, SENT_ROW_BYTES,
};

/// A packet that carried `len` stream bytes from `from`.
fn sent(number: u64, from: u64, len: u16) -> Sent {
    Sent {
        number,
        sent_at: 7,
        stream_from: from,
        stream_len: len,
        size: 1200,
        ack_eliciting: true,
        in_flight: true,
        carried: Carried::MAX_DATA.with(Carried::HANDSHAKE_DONE),
    }
}

/// The rows take the bytes section 4 of the design reckons them at. Turned red by a field added
/// to a row, or widened.
#[test]
fn a_sent_row_takes_20_bytes_and_a_range_row_8() {
    assert_eq!(core::mem::size_of::<SentRow>(), SENT_ROW_BYTES);
    assert_eq!(SENT_ROW_BYTES, 20);
    assert_eq!(core::mem::size_of::<RangeRow>(), RANGE_ROW_BYTES);
    assert_eq!(RANGE_ROW_BYTES, 8);
}

/// A build whose environment states no capacity has the declared defaults: the slot TCP link's
/// buffers for the rings. Turned red by a default that moved in the declaration and not here.
#[test]
fn the_capacities_are_the_declared_defaults_where_the_build_states_none() {
    if option_env!("WZ_LIMIT_QUIC_SENT_ROWS").is_none() {
        assert_eq!(SENT_ROWS, 16);
    }
    if option_env!("WZ_LIMIT_QUIC_RANGE_ROWS").is_none() {
        assert_eq!(RANGE_ROWS, 4);
    }
    if option_env!("WZ_LIMIT_QUIC_SEND_RING_BYTES").is_none() {
        assert_eq!(SEND_RING_BYTES, 2920);
    }
    if option_env!("WZ_LIMIT_QUIC_RECEIVE_RING_BYTES").is_none() {
        assert_eq!(RECEIVE_RING_BYTES, 3072);
    }
}

/// A sent row reads back its packet number and stream offset against bases that moved forward
/// since it was written, up to its own values, across a wrap of the low 32 bits. Turned red by a
/// row that holds its values as distances from the base it was written against.
#[test]
fn a_sent_row_reads_back_against_a_base_that_moved_up_to_it() {
    let number = (5u64 << 32) + 0xffff_fff0;
    let from = (3u64 << 32) + 0xffff_ff00;
    let row = SentRow::new(number - 100, from - 5000, &sent(number, from, 1100)).expect("a row");
    for moved in [0, 50, 100] {
        assert_eq!(row.number(number - 100 + moved), number);
    }
    for moved in [0, 4000, 5000] {
        assert_eq!(row.stream_from(from - 5000 + moved), Some(from));
    }
    assert_eq!(row.stream_len(), 1100);
    assert_eq!(row.size(), 1200);
    assert!(row.ack_eliciting());
    assert!(row.in_flight());
    assert!(row.carried().has(Carried::MAX_DATA));
    assert!(row.carried().has(Carried::HANDSHAKE_DONE));
    assert!(!row.carried().has(Carried::NEW_CONNECTION_ID));
}

/// A packet that carried no stream byte has no offset, whatever its `stream_from` said, and is
/// refused for none; its flags read back as they were set. Turned red by an empty packet whose
/// offset is read against the stream's base.
#[test]
fn a_packet_with_no_stream_byte_holds_no_offset() {
    let mut ack = sent(10, 0, 0);
    ack.ack_eliciting = false;
    ack.in_flight = false;
    ack.carried = Carried::NOTHING;
    let row = SentRow::new(10, 1 << 40, &ack).expect("an acknowledgement's row");
    assert_eq!(row.stream_from(1 << 40), None);
    assert!(!row.ack_eliciting());
    assert!(!row.in_flight());
    assert_eq!(row.carried(), Carried::NOTHING);
}

/// The age of a row is read on a clock that wrapped since it was sent. Turned red by an age that
/// subtracts without wrapping.
#[test]
fn a_rows_age_is_read_across_the_clocks_wrap() {
    let mut packet = sent(1, 0, 0);
    packet.sent_at = u32::MAX - 9;
    let row = SentRow::new(0, 0, &packet).expect("a row");
    assert_eq!(row.age(5), 15);
}

/// A sent row refuses a packet number or a stream byte behind its base or 2^32 or more ahead of
/// it, and takes one exactly 2^32 - 1 ahead. Turned red by a refusal dropped from `low`.
#[test]
fn a_sent_row_refuses_what_it_could_not_read_back() {
    let base = 1u64 << 20;
    let far = base + u64::from(u32::MAX);
    assert_eq!(
        SentRow::new(base, 0, &sent(base - 1, 0, 0)),
        Err(NotRowed::Behind)
    );
    assert_eq!(
        SentRow::new(base, 0, &sent(far + 1, 0, 0)),
        Err(NotRowed::TooFar)
    );
    let edge = SentRow::new(base, 0, &sent(far, 0, 0)).expect("the farthest number");
    assert_eq!(edge.number(base), far);
    assert_eq!(
        SentRow::new(0, base, &sent(0, base - 1, 10)),
        Err(NotRowed::Behind)
    );
    // The first byte reads back and the last does not.
    assert_eq!(
        SentRow::new(0, base, &sent(0, far - 5, 10)),
        Err(NotRowed::TooFar)
    );
    assert_eq!(
        SentRow::new(0, base, &sent(0, u64::MAX, 10)),
        Err(NotRowed::TooFar)
    );
}

/// A range row reads back its bounds against a base that moved up to its start, across a wrap of
/// the low 32 bits. Turned red by an end read back against the base and not the start.
#[test]
fn a_range_row_reads_back_against_a_base_that_moved_up_to_it() {
    let start = (9u64 << 32) + 0xffff_fffe;
    let row = RangeRow::new(start - 30, start, start + 6).expect("a range");
    for moved in [0, 29, 30] {
        assert_eq!(row.bounds(start - 30 + moved), (start, start + 6));
    }
}

/// A range row refuses an empty range, a start behind its base, and an end 2^32 or more ahead of
/// it, which would read back as the base. Turned red by an end held to no bound.
#[test]
fn a_range_row_refuses_what_it_could_not_read_back() {
    let base = 1000u64;
    assert_eq!(RangeRow::new(base, 1010, 1010), Err(NotRowed::Empty));
    assert_eq!(RangeRow::new(base, 1010, 1005), Err(NotRowed::Empty));
    assert_eq!(RangeRow::new(base, 999, 1005), Err(NotRowed::Behind));
    let wrap = base + (1u64 << 32);
    assert_eq!(RangeRow::new(base, 1001, wrap), Err(NotRowed::TooFar));
    let edge = RangeRow::new(base, 1001, wrap - 1).expect("the farthest end");
    assert_eq!(edge.bounds(base), (1001, wrap - 1));
}
