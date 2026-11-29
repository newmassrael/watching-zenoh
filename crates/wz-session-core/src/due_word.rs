// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The word a link's lease and keep-alive due lies in (`LinkState`'s due), and who owns it.
//!
//! The due is one word a row of its driver's table of links reads for its one wait, written by the
//! link's timers as they read the deadlines (`hold_due`) and by every door that may bring one
//! earlier (`rearm`). The table outlives each link it holds, so the table owns the word and lends
//! it to the link at the link's making ([`DueLend`], handed to the making of the link's halves,
//! `HalvesMaking::lend_due`): the wait reads the table's words with nothing of a link held, and a
//! link let go of leaves its row's word behind, which the row sets to [`NO_DUE`]. A driver with no
//! such table lends nothing, and the link keeps a word of its own ([`DueWord::own`]).
//!
//! What the word holds: [`NO_DUE`] while no duty is armed, [`DUE_READ_ANEW`] while the deadlines
//! are to be read at the next step, [`DUE_READING`] while the timers read them, and otherwise the
//! first instant, in milliseconds on the session's clock, either deadline is to be judged.

use core::ptr::NonNull;
use core::sync::atomic::Ordering;

use crate::runtime_cell::WordCell;

/// No duty armed: no due.
pub const NO_DUE: u64 = u64::MAX;
/// The due is to be read anew at the next step: re-armed, or never read.
pub const DUE_READ_ANEW: u64 = 0;
/// The timers read the deadlines now. A deadline that came to this instant is read anew at each
/// step, which costs a read and misses nothing.
pub const DUE_READING: u64 = u64::MAX - 1;

/// When a wait over `word`, a row's lent due, is to end, in milliseconds on the session's
/// clock: at once where the due is to be read (re-armed, or being read), never for [`NO_DUE`].
#[inline]
pub fn wait_due_ms<W: WordCell>(word: &W) -> u64 {
    match word.load(Ordering::Acquire) {
        DUE_READ_ANEW | DUE_READING => 0,
        due => due,
    }
}

/// A word a table that outlives a link lends it for its due. Made by the table, which answers
/// for the word.
pub struct DueLend<W> {
    word: NonNull<W>,
}

impl<W> DueLend<W> {
    /// Lend `word`.
    ///
    /// # Safety
    ///
    /// `word` stays valid, where it lies, for as long as the link made with the lend lives, and
    /// is written by nothing but that link while it lives; the lender reads it (its wait) and
    /// writes it only once the link is let go of. Where `W` is not `Sync`, the lender and the
    /// link reach it from one task.
    pub const unsafe fn new(word: NonNull<W>) -> Self {
        Self { word }
    }
}

/// The word a link's due lies in: its own, or one a table lends it ([`DueLend`]).
pub enum DueWord<W> {
    /// The link's own word.
    Own(W),
    /// A word of the table that holds the link.
    Lent(NonNull<W>),
}

// SAFETY: a lent word is reached by the link and by its lender as the word's own type allows
// (`DueLend::new`: from one task where `W` is not `Sync`), so the handle is sent as the word is.
unsafe impl<W: Send> Send for DueWord<W> {}
// SAFETY: as `Send`: a shared link shares the word, which `W: Sync` allows.
unsafe impl<W: Sync> Sync for DueWord<W> {}

impl<W: WordCell> DueWord<W> {
    /// The link's word: `lend`'s, set to be read anew, where its driver lends one, else a word of
    /// its own.
    pub fn of(lend: Option<DueLend<W>>) -> Self {
        match lend {
            Some(lend) => {
                // SAFETY: the lender keeps the word valid while the link lives (`DueLend::new`).
                unsafe { lend.word.as_ref() }.store(DUE_READ_ANEW, Ordering::Release);
                Self::Lent(lend.word)
            }
            None => Self::own(),
        }
    }

    /// A word of the link's own, to be read anew.
    pub fn own() -> Self {
        Self::Own(W::new(DUE_READ_ANEW))
    }

    /// The word.
    #[inline]
    pub fn word(&self) -> &W {
        match self {
            Self::Own(word) => word,
            // SAFETY: the lender keeps the word valid while the link lives (`DueLend::new`).
            Self::Lent(word) => unsafe { word.as_ref() },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::sync::atomic::AtomicU64;

    /// A link made with a lent word keeps its due in the lender's word: the lend sets it to be read
    /// anew, the link's writes land there, and the lender's wait reads them, at once while the due
    /// is to be read. A link with no lend keeps a word of its own.
    ///
    /// # Control
    ///
    /// The word of a link that keeps its own is not the lender's: the lender's stays `NO_DUE`.
    #[test]
    fn a_lent_due_word_is_the_lenders() {
        let row = AtomicU64::new(NO_DUE);
        // SAFETY: `row` outlives `link` and only `link` writes it while it lives.
        let link = DueWord::of(Some(unsafe { DueLend::new(NonNull::from(&row)) }));
        assert_eq!(
            row.load(Ordering::Relaxed),
            DUE_READ_ANEW,
            "lent to be read anew"
        );
        assert_eq!(
            wait_due_ms(&row),
            0,
            "a due to be read ends the wait at once"
        );
        link.word().store(DUE_READING, Ordering::Release);
        assert_eq!(wait_due_ms(&row), 0, "and so does one being read");
        link.word().store(1_500, Ordering::Release);
        assert_eq!(wait_due_ms(&row), 1_500, "the link's due is the lender's");
        drop(link);
        row.store(NO_DUE, Ordering::Relaxed);
        assert_eq!(wait_due_ms(&row), NO_DUE);

        let own: DueWord<AtomicU64> = DueWord::of(None);
        own.word().store(700, Ordering::Release);
        assert_eq!(wait_due_ms(own.word()), 700);
        assert_eq!(
            row.load(Ordering::Relaxed),
            NO_DUE,
            "CONTROL: a link with its own word leaves the lender's"
        );
    }
}
