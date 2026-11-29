// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a row's sink keeps between the plain `Put`s of one frame and the frame's end, kept by the
//! thread that offers the frame and not by the row.
//!
//! A dispatch reads one frame on one thread and offers its rows the frame's plain `Put`s one at a
//! time, then tells every row the frame ended. How a row delivers that frame, or the `Put`s it has
//! gathered of it, belongs to the frame. A row that kept it would mix the frames of two faces that
//! reach it and receive on two threads into one: the second face's ranges would be read against the
//! first face's frame. Kept by the offering thread, each thread's frame finds only its own entry,
//! and a row reached by several faces needs no lock held across a whole frame.

use std::sync::atomic::{AtomicU64, Ordering};

/// A row's name among the rows a thread offers frames to: given once when the row's sink is made
/// and never given again, so an entry a thread holds never names a row made after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct RowKey(u64);

impl RowKey {
    /// A name no row has had.
    pub(super) fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

/// What a thread holds for the rows it is offering a frame: one entry a row, from the first
/// `Put` the row is offered to the frame's end. A thread offers one frame at a time, so the list
/// holds the rows of that frame, and the row offered last is looked for first.
pub(super) struct FrameOffers<T> {
    rows: Vec<(RowKey, T)>,
}

impl<T> FrameOffers<T> {
    /// No row offered anything.
    pub(super) const fn new() -> Self {
        Self { rows: Vec::new() }
    }

    fn position(&self, row: RowKey) -> Option<usize> {
        self.rows.iter().rposition(|(key, _)| *key == row)
    }

    /// The entry of `row`, if the frame being offered on this thread made one.
    #[cfg(feature = "transport-unicast")]
    pub(super) fn get(&self, row: RowKey) -> Option<&T> {
        self.position(row).map(|index| &self.rows[index].1)
    }

    /// Make `held` the entry of `row`, over the one it had.
    #[cfg(feature = "transport-unicast")]
    pub(super) fn set(&mut self, row: RowKey, held: T) {
        match self.position(row) {
            Some(index) => self.rows[index].1 = held,
            None => self.rows.push((row, held)),
        }
    }

    /// The entry of `row`, made by `make` when the frame has none for it yet.
    pub(super) fn entry(&mut self, row: RowKey, make: impl FnOnce() -> T) -> &mut T {
        let index = match self.position(row) {
            Some(index) => index,
            None => {
                self.rows.push((row, make()));
                self.rows.len() - 1
            }
        };
        &mut self.rows[index].1
    }

    /// Take the entry of `row` out, at the end of its frame.
    pub(super) fn take(&mut self, row: RowKey) -> Option<T> {
        let index = self.position(row)?;
        Some(self.rows.swap_remove(index).1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two rows' entries are told apart, a row's entry is made once and taken once, and a row
    /// made later never finds an earlier row's entry. Red on a key that two rows can share.
    #[test]
    fn each_row_finds_only_its_own_entry() {
        let (first, second) = (RowKey::new(), RowKey::new());
        assert_ne!(first, second);
        let mut offers = FrameOffers::<u32>::new();
        *offers.entry(first, || 1) += 10;
        *offers.entry(second, || 2) += 20;
        assert_eq!(*offers.entry(first, || 99), 11, "made once");
        assert_eq!(offers.take(second), Some(22));
        assert_eq!(offers.take(second), None, "taken once");
        assert_eq!(offers.take(RowKey::new()), None);
        assert_eq!(offers.take(first), Some(11));
    }
}
