// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Where in a capture a key id is declared or read.
//!
//! An id is declared, used, declared anew and used again, and which key a
//! reference names is which declaration stands before it. The packet does not say
//! that by itself: one packet holds several messages and one message several
//! records, and a declaration may alias the very id it declares.

use crate::list_moves::ListMoves;
use crate::OrderKey;

/// A place among the declarations of a capture: a row, by its place in capture
/// order, and how many of the records it carries stand before.
///
/// A record reads what the records before it declared, so record `k` reads at
/// `records == k` and what it declares stands from `k + 1` on: later records of its
/// batch see it, and its own key is read against what stood before.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct KeyPlace {
    packet: usize,
    list: u32,
    produced: u64,
    records: u32,
}

/// The end of the first packet: where a reader that never says where it is
/// stands, and what it declares is read there too.
impl Default for KeyPlace {
    fn default() -> Self {
        Self::after_packet(0)
    }
}

impl KeyPlace {
    /// After everything packet `packet` carried.
    pub(crate) fn after_packet(packet: usize) -> Self {
        Self {
            packet,
            list: u32::MAX,
            produced: u64::MAX,
            records: u32::MAX,
        }
    }

    /// Before the first record of the row at `row`.
    pub(crate) fn before_row((packet, list, produced): OrderKey) -> Self {
        Self {
            packet,
            list: u32::try_from(list).unwrap_or(u32::MAX),
            produced,
            records: 0,
        }
    }

    /// After every record of the row at `row`.
    pub(crate) fn after_row(row: OrderKey) -> Self {
        Self {
            records: u32::MAX,
            ..Self::before_row(row)
        }
    }

    /// Where record `record` of this place's row reads. A place that names no row
    /// has no records to tell apart, and stays.
    pub(crate) fn at_record(self, record: usize) -> Self {
        if self.produced == u64::MAX {
            return self;
        }
        Self {
            records: u32::try_from(record).unwrap_or(u32::MAX),
            ..self
        }
    }

    /// Where what the record that reads here declares stands from.
    pub(crate) fn after_record(self) -> Self {
        Self {
            records: self.records.saturating_add(1),
            ..self
        }
    }

    /// The packet.
    pub(crate) fn packet(self) -> usize {
        self.packet
    }

    /// This place, its list named as `moves` says it stands now.
    pub(crate) fn relisted(self, moves: &ListMoves) -> Self {
        // No list stands at the place of one that names no row.
        let list = match self.list {
            u32::MAX => u32::MAX,
            list => u32::try_from(moves.list(list as usize)).unwrap_or(u32::MAX),
        };
        Self { list, ..self }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_reads_what_stands_before_it_and_not_what_it_declares() {
        let row = KeyPlace::before_row((3, 1, 7));
        let [first, second] = [0, 1].map(|record| row.at_record(record));
        assert_eq!(first, row);
        assert!(first < first.after_record());
        assert!(first.after_record() <= second);
        assert!(second.after_record() <= KeyPlace::after_row((3, 1, 7)));
    }

    #[test]
    fn rows_stand_in_capture_order_and_a_packet_ends_after_them_all() {
        let after = |row| KeyPlace::after_row(row);
        assert!(after((3, 1, 7)) < KeyPlace::before_row((3, 1, 8)));
        assert!(after((3, 1, 8)) < KeyPlace::before_row((3, 2, 0)));
        assert!(after((3, 2, 0)) < KeyPlace::after_packet(3));
        assert!(KeyPlace::after_packet(3) < KeyPlace::before_row((4, 0, 0)));
    }

    #[test]
    fn what_is_declared_where_no_row_is_named_is_read_there() {
        let at = KeyPlace::default();
        assert_eq!(at.at_record(4), at);
        assert_eq!(at.after_record(), at);
    }
}
