// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A link's row its session owns by value, for a runtime whose senders share no lock of the
//! session's (the threads of the tokio runtime): the row ([`HeldRow`]), whose resolves count their
//! holds, and the word of the generation every send resolves, which only the row's placer moves.
//!
//! The holder reaches the row through its owner, so the handle a send resolves is the word alone
//! and names no address: the row may move with its owner until the owner is at rest. A reconnect
//! replaces the link by a retire, a reclaim once no send holds the retired link, and a placement
//! ([`OwnedRow::try_replace`]); a send that resolves in between answers that its writer is gone.

use core::sync::atomic::Ordering;

use crate::row_link::{HeldRow, RowHold};
use crate::runtime_cell::WordCell;

/// A word no live link is placed at: a row's words of a live link carry its state's bits, which
/// this one does not, so it resolves to nothing ([`HeldRow::hold_word`]).
const NO_LINK: u64 = 0;

/// A link's row owned by value, the generation its sends resolve, and whether a placement runs.
pub struct OwnedRow<E, W: WordCell> {
    row: HeldRow<E, W>,
    /// The word of the generation every send resolves ([`crate::row_link::RowLink::place_word`]).
    live: W,
    /// `1` while a retire or a placement runs, so a second one is refused rather than run beside
    /// it: the row's reclaim asks that no other retire, placement or reclaim runs.
    placing: W,
}

impl<E, W: WordCell> OwnedRow<E, W> {
    /// A row holding `link`, placed at the row's first generation.
    pub fn of(link: E) -> Self {
        let row = HeldRow::empty();
        // An empty row made just now takes the link; were it to refuse, the link is let go of and
        // the row names none, which every send answers as a link whose writer went.
        let live = row.row().place_word(link).unwrap_or(NO_LINK);
        Self {
            row,
            live: W::new(live),
            placing: W::new(0),
        }
    }

    /// The link every send resolves, held until the answer is dropped; `None` once it was
    /// retired, until the next is placed.
    #[inline]
    pub fn hold(&self) -> Option<RowHold<'_, E, W>> {
        self.row.hold_word(self.live.load(Ordering::Acquire))
    }

    /// Retire the live link: every send from here on resolves to nothing, until a placement.
    /// `false`, nothing retired, when the row holds no live link or a placement runs.
    pub fn retire(&self) -> bool {
        if !self.begin() {
            return false;
        }
        let retired = self.row.row().retire();
        self.end();
        retired
    }

    /// Replace the link by `next`: the live link is retired, and once no send holds it, it is
    /// dropped and `next` placed in its row, the generation every send resolves moved to it.
    /// `Err` with `next` handed back while a send still holds the retired link, or while another
    /// placement runs: the retire stands, and the caller asks again.
    pub fn try_replace(&self, next: E) -> Result<(), E> {
        if !self.begin() {
            return Err(next);
        }
        let row = self.row.row();
        // A link retired by an earlier ask, or by `Self::retire`, is retired already.
        let _ = row.retire();
        // SAFETY: `begin` made this the row's one retirer, placer and reclaimer until `end`.
        let placed = if unsafe { self.row.reclaim() } {
            row.place_word(next)
                .map(|word| self.live.store(word, Ordering::Release))
        } else {
            Err(next)
        };
        self.end();
        placed
    }

    /// Take the row's placement for this caller alone: `false` while another has it.
    fn begin(&self) -> bool {
        self.placing
            .compare_exchange(0, 1, Ordering::Acquire, Ordering::Relaxed)
            .is_ok()
    }

    /// Let go of the placement `Self::begin` took.
    fn end(&self) {
        self.placing.store(0, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::Cell;

    /// A link that counts its drops.
    struct Counted<'a> {
        name: u32,
        drops: &'a Cell<u32>,
    }

    impl Drop for Counted<'_> {
        fn drop(&mut self) {
            self.drops.set(self.drops.get().saturating_add(1));
        }
    }

    fn counted(name: u32, drops: &Cell<u32>) -> Counted<'_> {
        Counted { name, drops }
    }

    /// The row resolves the link it was made with, wherever its owner moved it, and a replacement
    /// resolves the next link from there on, the first dropped once. Turned red by a row whose
    /// sends resolve a handle of the place it lay in when the link was placed, or by a replacement
    /// that leaves the generation the sends resolve where it was.
    #[test]
    fn a_replacement_moves_every_send_to_the_next_link() {
        let drops = Cell::new(0);
        let row: OwnedRow<Counted<'_>, Cell<u64>> = OwnedRow::of(counted(1, &drops));
        let moved = [row];
        let row = &moved[0];
        assert_eq!(row.hold().map(|link| link.name), Some(1));

        assert!(row.try_replace(counted(2, &drops)).is_ok());
        assert_eq!(drops.get(), 1, "the first link was dropped");
        assert_eq!(row.hold().map(|link| link.name), Some(2));
    }

    /// A send that holds the link keeps it through a replacement asked meanwhile: the ask is
    /// refused with the next link handed back, the held link stays whole and no send resolves it
    /// again, and the ask made once the hold went places the next. Turned red by a replacement
    /// that drops a link a send holds.
    #[test]
    fn a_replacement_waits_for_every_send_that_holds_the_link() {
        let drops = Cell::new(0);
        let row: OwnedRow<Counted<'_>, Cell<u64>> = OwnedRow::of(counted(1, &drops));
        let held = row.hold().expect("a placed link resolves");

        let back = row
            .try_replace(counted(2, &drops))
            .expect_err("a send holds the retired link");
        assert_eq!(back.name, 2, "the next link is handed back");
        assert_eq!(held.name, 1, "the held link is whole");
        assert_eq!(drops.get(), 0);
        assert!(row.hold().is_none(), "the retired link resolves no more");

        drop(held);
        assert!(row.try_replace(back).is_ok());
        assert_eq!(drops.get(), 1);
        assert_eq!(row.hold().map(|link| link.name), Some(2));
    }

    /// A retire leaves the row resolving nothing until the next placement, and a second retire
    /// retires nothing. Turned red by a retire that leaves the link resolving.
    #[test]
    fn a_retired_row_resolves_nothing_until_the_next_placement() {
        let drops = Cell::new(0);
        let row: OwnedRow<Counted<'_>, Cell<u64>> = OwnedRow::of(counted(1, &drops));
        assert!(row.retire());
        assert!(!row.retire(), "nothing live is left to retire");
        assert!(row.hold().is_none());
        assert!(row.try_replace(counted(2, &drops)).is_ok());
        assert_eq!(row.hold().map(|link| link.name), Some(2));
        assert_eq!(drops.get(), 1);
    }
}
