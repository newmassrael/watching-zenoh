// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a link's handshake settled that a send chooses a link by: the class it was declared for
//! and the priorities it carries (`TxRoute::select_link`).
//!
//! A send of an aggregated session runs under the locks of the link it was made on and asks every
//! link of the set, so no lock covers the reads of one link's class: each is a word of the
//! runtime's, read with a load.

use core::sync::atomic::Ordering;

use crate::reliability::Reliability;
use crate::runtime_cell::WordCell;
#[cfg(feature = "transport-qos")]
use crate::session_actions::LinkPriorityRange;

/// The word of a value nothing settled.
const NONE: u64 = 0;
const BEST_EFFORT: u64 = 1;
const RELIABLE: u64 = 2;

/// The bit of a band's word that says there is one: past the two ends' bytes.
#[cfg(feature = "transport-qos")]
const HAS_BAND: u64 = 1 << 16;
/// Where a band's end lies in its word: past its start's byte.
#[cfg(feature = "transport-qos")]
const END_SHIFT: u32 = 8;

/// A link's class and band as two words, each written whole by the handshake that settles it.
pub struct LinkClass<W: WordCell> {
    reliability: W,
    #[cfg(feature = "transport-qos")]
    band: W,
}

impl<W: WordCell> Default for LinkClass<W> {
    fn default() -> Self {
        Self {
            reliability: W::new(NONE),
            #[cfg(feature = "transport-qos")]
            band: W::new(NONE),
        }
    }
}

impl<W: WordCell> LinkClass<W> {
    /// The class the link was declared for, `None` where its handshake settled none.
    pub fn reliability(&self) -> Option<Reliability> {
        match self.reliability.load(Ordering::Acquire) {
            BEST_EFFORT => Some(Reliability::BestEffort),
            RELIABLE => Some(Reliability::Reliable),
            _ => None,
        }
    }

    /// Write the class the link is declared for.
    pub fn set_reliability(&self, declared: Option<Reliability>) {
        let word = match declared {
            None => NONE,
            Some(Reliability::BestEffort) => BEST_EFFORT,
            Some(Reliability::Reliable) => RELIABLE,
        };
        self.reliability.store(word, Ordering::Release);
    }

    /// The priorities the link carries, `None` where its handshake settled none.
    #[cfg(feature = "transport-qos")]
    pub fn band(&self) -> Option<LinkPriorityRange> {
        let word = self.band.load(Ordering::Acquire);
        if word & HAS_BAND == 0 {
            return None;
        }
        let [start, end, ..] = word.to_le_bytes();
        Some(LinkPriorityRange::new(
            crate::qos::Priority::from_wire(start),
            crate::qos::Priority::from_wire(end),
        ))
    }

    /// Write the priorities the link carries.
    #[cfg(feature = "transport-qos")]
    pub fn set_band(&self, band: Option<LinkPriorityRange>) {
        let word = band.map_or(NONE, |band| {
            HAS_BAND
                | u64::from(band.start().wire_byte())
                | u64::from(band.end().wire_byte()) << END_SHIFT
        });
        self.band.store(word, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::Cell;

    /// A link's class reads back as it was written, `None` included, and before any write there
    /// is none. Turned red by a word that reads one class as the other, or a `None` that keeps
    /// the class before it.
    #[test]
    fn a_links_class_reads_back_as_it_was_settled() {
        let class = LinkClass::<Cell<u64>>::default();
        assert_eq!(class.reliability(), None);
        for declared in [
            Some(Reliability::BestEffort),
            Some(Reliability::Reliable),
            None,
        ] {
            class.set_reliability(declared);
            assert_eq!(class.reliability(), declared);
        }
    }

    /// Every band reads back as it was written, the band of the most urgent priority alone, whose
    /// two ends are zero, among them, and the class beside it stands. Turned red by a band read
    /// off its ends with no bit of its own.
    #[cfg(feature = "transport-qos")]
    #[test]
    fn a_links_band_reads_back_as_it_was_settled() {
        use crate::qos::Priority;
        let class = LinkClass::<Cell<u64>>::default();
        class.set_reliability(Some(Reliability::Reliable));
        assert_eq!(class.band(), None);
        for start in 0..8 {
            for end in start..8 {
                let band =
                    LinkPriorityRange::new(Priority::from_wire(start), Priority::from_wire(end));
                class.set_band(Some(band));
                assert_eq!(class.band(), Some(band));
            }
        }
        class.set_band(None);
        assert_eq!(class.band(), None);
        assert_eq!(class.reliability(), Some(Reliability::Reliable));
    }
}
