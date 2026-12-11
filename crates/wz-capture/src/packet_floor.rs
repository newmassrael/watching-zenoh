// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! THE OLDEST PACKET A RUN MAP STILL NAMES, kept beside the map so that asking
//! costs what the map's out-of-order stretches are and not what the map is.
//!
//! A run map (a TCP direction's, a recovered QUIC stream's) keeps its stretches
//! in stream order, and a stretch's packet rises with the stream except where
//! bytes were captured ahead of the bytes before them: a segment held behind a
//! gap becomes a stretch after the one that filled the gap, with a lower packet
//! number. The oldest packet the map names is therefore the front stretch's or
//! one of those, and this keeps those: every stretch noted with a packet below
//! the highest noted before it. Any other stretch's packet is at least the
//! front's, since the front was noted before it.

use alloc::collections::VecDeque;

/// The stretches of one run map that came in a packet below the highest
/// noted before them, and that highest packet.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct PacketFloor {
    /// The highest packet any stretch was noted with.
    high: u64,
    /// `(stream offset, packet)` of each stretch noted below `high`, in stream
    /// order.
    below: VecDeque<(u64, u64)>,
}

impl PacketFloor {
    /// The map appended a stretch beginning at stream offset `offset` that
    /// came in packet `packet`.
    pub(crate) fn noted(&mut self, offset: u64, packet: u64) {
        if packet < self.high {
            self.below.push_back((offset, packet));
        } else {
            self.high = packet;
        }
    }

    /// The map let go of every stretch that begins before stream offset
    /// `front`, where its first stretch now begins.
    pub(crate) fn released_before(&mut self, front: u64) {
        while self
            .below
            .front()
            .is_some_and(|(offset, _)| *offset < front)
        {
            let _ = self.below.pop_front();
        }
    }

    /// The oldest packet the map names, given the packet of its first stretch.
    pub(crate) fn oldest(&self, front_packet: u64) -> u64 {
        self.below
            .iter()
            .map(|(_, packet)| *packet)
            .fold(front_packet, u64::min)
    }

    /// Bytes the out-of-order stretches hold on the heap.
    pub(crate) fn allocated_bytes(&self) -> usize {
        wz_session_core::heap_account::vec_deque_bytes(&self.below)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Stretches in stream order from packets 4, 9, 6, 2 and 11: the oldest is
    /// the lowest of all of them, and once the stretches before it go, the
    /// lowest of the rest.
    #[test]
    fn the_oldest_packet_is_the_lowest_of_the_stretches_still_held() {
        let mut floor = PacketFloor::default();
        for (offset, packet) in [(0, 4), (10, 9), (20, 6), (30, 2), (40, 11)] {
            floor.noted(offset, packet);
        }
        assert_eq!(floor.oldest(4), 2);
        floor.released_before(20);
        assert_eq!(floor.oldest(6), 2);
        floor.released_before(40);
        assert_eq!(floor.oldest(11), 11);
        assert_eq!(floor.below.len(), 0);
    }

    /// A map whose packets rise keeps nothing beside it.
    #[test]
    fn rising_stretches_keep_nothing() {
        let mut floor = PacketFloor::default();
        for (offset, packet) in [(0, 0), (5, 0), (9, 3), (12, 7)] {
            floor.noted(offset, packet);
        }
        assert!(floor.below.is_empty());
        assert_eq!(floor.oldest(0), 0);
        assert_eq!(floor.allocated_bytes(), 0);
    }
}
