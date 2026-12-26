// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The word a link's lease and keep-alive due lies in (`LinkState`'s due), and who owns it.
//!
//! The due is one word a row of its driver's table of links reads for its one wait, written by the
//! link's timers as they read the deadlines ([`DueWord::begin_read`], [`DueWord::hold`]) and by
//! every door that may bring one earlier ([`DueWord::rearm`]). The table outlives each link it
//! holds, so the table owns the word and lends it to the link at the link's making ([`DueLend`],
//! handed to the making of the link's halves, `HalvesMaking::lend_due`): the wait reads the
//! table's words with nothing of a link held. A driver with no such table lends nothing, and the
//! link keeps a word of its own. A link whose form is lent no word at all (a slot's, made in
//! place) keeps it as [`OwnDue`], the plain word, with no room for a lend.
//!
//! The lend ends with the link: the row takes its word back as it lets the link go ([`end_lend`]),
//! and a link reaches the word only while the lend it was made with is the word's. Each lend is
//! marked in the word's high bits: a lend marks the word anew, and so does its end, and every
//! write of a link is a compare of the whole word that holds only while the mark is its own lend's.
//! A link let go of, whatever still holds it, writes nothing to its row's word from then on, so the
//! word has one writer at a time with no exception.
//!
//! What the word's value holds: none while no duty is armed ([`NO_DUE`] to a reader), to be read
//! anew at the next step, being read by the timers, or the first instant one of the link's
//! deadlines (the handshake's, the lease's, the keep-alive's) is to be judged, on the session's clock in the unit of the word's writer: a link's milliseconds, or
//! what the holder of a word of its own ([`hold_own`]) counts in.

use core::ptr::NonNull;
use core::sync::atomic::Ordering;

use crate::runtime_cell::WordCell;

/// No duty armed: no due, as a reader of a word reads it ([`wait_due_ms`]). A row's word made
/// with this value holds no due and no lend.
pub const NO_DUE: u64 = u64::MAX;
/// The due is to be read anew at the next step: re-armed, or never read.
pub const DUE_READ_ANEW: u64 = 0;
/// The timers read the deadlines now, in a step that holds the link's read slot: the due is that
/// step's, which holds what it reads, so a wait reads no
/// due from the word meanwhile ([`wait_due_ms`]) rather than end at once again and again.
pub const DUE_READING: u64 = VALUE - 1;

/// Where a word's lend mark starts: the bits below it hold the value.
const MARK_SHIFT: u32 = 48;
/// The mark of a word no table lends: its holder's alone, so every write of the holder's holds.
const OWN_MARK: u64 = 0;
/// The bits of a word's value: milliseconds for 8,900 years and more, microseconds for nine.
const VALUE: u64 = (1 << MARK_SHIFT) - 1;
/// The value of a word with no due.
const NONE: u64 = VALUE;
/// The bit of a table's word that is clear while the word is lent to a link.
const LENT_BIT: u64 = 1 << MARK_SHIFT;

/// The lend mark of `word`, in place.
#[inline(always)]
const fn mark_of(word: u64) -> u64 {
    word & !VALUE
}

/// The mark of `word` lent to no link: that of the lend it ends, or its own where none stands, so a
/// row that lets go of no link leaves its word as the next lend expects it.
#[inline(always)]
const fn ended_mark(word: u64) -> u64 {
    mark_of(word) | LENT_BIT
}

/// The mark of the lend after every one `word` was marked with, one never ended among them.
#[inline(always)]
const fn next_lend(word: u64) -> u64 {
    ended_mark(word).wrapping_add(LENT_BIT)
}

/// When a wait over `word`, a row's lent due, is to end, on the session's clock in the word's
/// unit (a link's milliseconds): at once where the due is to be read anew (re-armed, or never
/// read), never ([`NO_DUE`]) where none is or where it is being read ([`DUE_READING`]), whose
/// reader holds the due it reads and so has the wait read the word again.
#[inline]
pub fn wait_due_ms<W: WordCell>(word: &W) -> u64 {
    wait_value(word.load(Ordering::Acquire))
}

/// Whether the due `word` holds came by `now`, on the clock and in the unit of the word's writer and
/// below every value that is no due: the instant a wait over the word ends at ([`wait_due_ms`]),
/// read with no value of the word told apart, since one to be read anew is the least of them and
/// none, or one being read, is past any reading of a clock.
#[inline(always)]
pub fn is_due<W: WordCell>(word: &W, now: u64) -> bool {
    now >= word.load(Ordering::Acquire) & VALUE
}

/// The least of the dues of several words in milliseconds, gathered by one load and one comparison
/// each: a word to be read anew is the least of them, as a wait over it ends at once, and one with
/// no due, or one being read, is past any instant a clock reads ([`Self::due_us`]).
#[derive(Clone, Copy, Debug)]
pub struct LeastDue(u64);

impl LeastDue {
    /// The least due of no word.
    pub const NONE: Self = Self(NONE);

    /// The least of this and the due `word` holds.
    #[inline(always)]
    #[must_use]
    pub fn and<W: WordCell>(self, word: &W) -> Self {
        Self(self.0.min(word.load(Ordering::Acquire) & VALUE))
    }

    /// The instant, in microseconds on the clock whose reading `epoch_us` the words count from, at
    /// which the least of them or `own`, a word its holder keeps in microseconds ([`hold_own`]), is
    /// due: `epoch_us` or before any reading after it for a word to be read anew, and nine years
    /// past it for none.
    #[inline(always)]
    pub fn due_us<W: WordCell>(self, own: &W, epoch_us: u64) -> u64 {
        // No product of a value of the word's bits runs over.
        const { assert!(VALUE <= u64::MAX / 1000) };
        let own_us = own.load(Ordering::Acquire) & VALUE;
        epoch_us.saturating_add(self.0.wrapping_mul(1000).min(own_us))
    }
}

/// [`wait_due_ms`] of a word read as `seen`, its mark left out.
#[inline(always)]
const fn wait_value(seen: u64) -> u64 {
    // One to be read anew is the least value and reads as it lies; one being read and none are the
    // two greatest.
    const {
        assert!(DUE_READ_ANEW == 0 && DUE_READING + 1 == NONE && NONE == VALUE);
    }
    let due = seen & VALUE;
    if due >= DUE_READING {
        NO_DUE
    } else {
        due
    }
}

/// Take back `word`, lent to a link the row lets go of: it holds no due, and the link writes it
/// no more ([`DueWord`]'s writes hold only while the word is marked with their lend).
#[inline]
pub fn end_lend<W: WordCell>(word: &W) {
    let mut seen = word.load(Ordering::Acquire);
    while let Err(now) = word.compare_exchange(
        seen,
        ended_mark(seen) | NONE,
        Ordering::AcqRel,
        Ordering::Acquire,
    ) {
        seen = now;
    }
}

/// Have the due of the link `word` is lent to read anew at its next step, for its lender, from any
/// thread: once what the step is to find is written, as [`DueWord::rearm`]. Nothing where `word` is
/// lent to no link, whose step alone reads it anew.
#[inline]
pub fn rearm_lent<W: WordCell>(word: &W) {
    // A word is made as one lent to no link.
    const { assert!(NO_DUE & LENT_BIT != 0 && OWN_MARK & LENT_BIT == 0) };
    let mut seen = word.load(Ordering::Acquire);
    while seen & LENT_BIT == 0 {
        match word.compare_exchange(
            seen,
            mark_of(seen) | DUE_READ_ANEW,
            Ordering::AcqRel,
            Ordering::Acquire,
        ) {
            Ok(_) => return,
            Err(now) => seen = now,
        }
    }
}

/// Hold `due` in `word`, a word its holder alone writes and lends to no link (a session's own
/// due), in the one form a lent word holds a link's due and read as one is ([`wait_due_ms`]),
/// in the unit the holder counts in, which no link's write mixes with:
/// [`DUE_READ_ANEW`] to be looked at at once, [`NO_DUE`] or any instant past the word's for none.
#[inline]
pub fn hold_own<W: WordCell>(word: &W, due: u64) {
    word.store(due.min(NONE), Ordering::Release);
}

/// A word a table that outlives a link lends it for its due. Made by the table, which answers
/// for it.
pub struct DueLend<W> {
    word: NonNull<W>,
}

impl<W> DueLend<W> {
    /// Lend `word`.
    ///
    /// # Safety
    ///
    /// `word` stays valid, where it lies, for as long as the link made with the lend lives, and
    /// is written by nothing but the links it is lent to and its lender, which takes it back with
    /// [`end_lend`] as it lets the link go and lends it anew only through this. Where `W` is not
    /// `Sync`, the lender and the links reach it from one task.
    pub const unsafe fn new(word: NonNull<W>) -> Self {
        Self { word }
    }
}

/// The word a link's due lies in: its own, or one a table lends it ([`DueLend`]), with the mark
/// of the lend.
pub enum DueWord<W> {
    /// The link's own word.
    Own(W),
    /// A word of the table that holds the link, while it is marked with `mark`.
    Lent {
        /// The word.
        word: NonNull<W>,
        /// The lend's mark, in place.
        mark: u64,
    },
}

// SAFETY: a lent word is reached by the link and by its lender as the word's own
// type allows (`DueLend::new`: from one task where `W` is not `Sync`), so the handle is sent as
// the word is.
unsafe impl<W: Send> Send for DueWord<W> {}
// SAFETY: as `Send`: a shared link shares the word, which `W: Sync` allows.
unsafe impl<W: Sync> Sync for DueWord<W> {}

impl<W: WordCell> DueWord<W> {
    /// The link's word: `lend`'s, marked with a lend of its own and to be read anew, where its
    /// driver lends one, else a word of its own.
    pub fn of(lend: Option<DueLend<W>>) -> Self {
        let Some(lend) = lend else {
            return Self::Own(W::new(DUE_READ_ANEW));
        };
        // SAFETY: the lender keeps the word valid while the link lives (`DueLend::new`).
        let word = unsafe { lend.word.as_ref() };
        let mut seen = word.load(Ordering::Acquire);
        loop {
            let mark = next_lend(seen);
            match word.compare_exchange(
                seen,
                mark | DUE_READ_ANEW,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => {
                    return Self::Lent {
                        word: lend.word,
                        mark,
                    }
                }
                Err(now) => seen = now,
            }
        }
    }

    /// The word and the mark this link's writes hold under.
    #[inline(always)]
    fn parts(&self) -> (&W, u64) {
        match self {
            Self::Own(word) => (word, OWN_MARK),
            // SAFETY: the lender keeps the word valid while the link lives (`DueLend::new`).
            Self::Lent { word, mark } => (unsafe { word.as_ref() }, *mark),
        }
    }

    /// [`write_marked`] on this link's word, under its lend's mark. One body for every door that
    /// re-arms, reads or holds the due, which a door reaches off the per-sample path: inlined, each
    /// door carried the compare loop and the choice of word again.
    #[inline(never)]
    fn write(&self, from: Option<u64>, value: u64) {
        let (word, mark) = self.parts();
        write_marked(word, mark, from, value);
    }

    /// Have the due read anew at the next step.
    #[inline]
    pub fn rearm(&self) {
        self.write(None, DUE_READ_ANEW);
    }

    /// Mark the due as being read, before the deadlines are: a re-arm written while they are read
    /// takes the mark away, so [`Self::hold`] leaves the due to be read anew.
    #[inline]
    pub fn begin_read(&self) {
        self.write(None, DUE_READING);
    }

    /// Hold `due_ms` as the due, read since [`Self::begin_read`], unless a re-arm came in between;
    /// `u64::MAX` (or any instant past the word's) is no due.
    #[inline]
    pub fn hold(&self, due_ms: u64) {
        self.write(Some(DUE_READING), due_ms.min(NONE));
    }

    /// Hold `due_ms` as the due whatever the word held, a re-arm since the last reading included:
    /// for a session that writes its word from one place at a time and reads `due_ms` of every
    /// deadline it keeps, what a re-arm of its own moved among them. [`DUE_READ_ANEW`] has the
    /// due read anew; `u64::MAX` (or any instant past the word's) is no due.
    #[inline]
    pub fn state(&self, due_ms: u64) {
        self.write(None, due_ms.min(NONE));
    }

    /// Bring the due down to `due_ms` where that is earlier than the due held: a due to be read
    /// anew stays so, and a due being read is left to be read anew, as a re-arm leaves it.
    /// Out of line for the reason `Self::write` is.
    #[inline(never)]
    pub fn lower(&self, due_ms: u64) {
        let (word, mark) = self.parts();
        lower_marked(word, mark, due_ms);
    }

    /// The due as the timers last held it (`u64::MAX`: no duty armed), `None` where it is to be
    /// read anew: re-armed, being read, or no longer this link's.
    #[inline]
    pub fn held(&self) -> Option<u64> {
        let (word, mark) = self.parts();
        held_marked(word, mark)
    }

    /// When a wait over the link's due is to end, as a wait over a lent row's word reads it
    /// ([`wait_due_ms`]): never ([`NO_DUE`]) once the word is no longer this link's, whose
    /// lend ended with its pump.
    #[inline]
    pub fn wait_due_ms(&self) -> u64 {
        let (word, mark) = self.parts();
        wait_marked(word, mark)
    }
}

/// A link's due in a word of its own, where the link's form is lent none (a slot's): what
/// [`DueWord::Own`] holds, read and written as it is, in the word alone.
pub struct OwnDue<W>(W);

impl<W: WordCell> Default for OwnDue<W> {
    /// A word whose due is to be read anew, as [`DueWord::of`] makes a link's own.
    fn default() -> Self {
        Self(W::new(DUE_READ_ANEW))
    }
}

impl<W: WordCell> OwnDue<W> {
    /// [`write_marked`] on the word, one body for every door, as [`DueWord`]'s.
    #[inline(never)]
    fn write(&self, from: Option<u64>, value: u64) {
        write_marked(&self.0, OWN_MARK, from, value);
    }

    /// [`DueWord::rearm`].
    #[inline]
    pub fn rearm(&self) {
        self.write(None, DUE_READ_ANEW);
    }

    /// [`DueWord::begin_read`].
    #[inline]
    pub fn begin_read(&self) {
        self.write(None, DUE_READING);
    }

    /// [`DueWord::hold`].
    #[inline]
    pub fn hold(&self, due_ms: u64) {
        self.write(Some(DUE_READING), due_ms.min(NONE));
    }

    /// [`DueWord::lower`].
    #[inline(never)]
    pub fn lower(&self, due_ms: u64) {
        lower_marked(&self.0, OWN_MARK, due_ms);
    }

    /// [`DueWord::held`].
    #[inline]
    pub fn held(&self) -> Option<u64> {
        held_marked(&self.0, OWN_MARK)
    }

    /// [`DueWord::wait_due_ms`].
    #[inline]
    pub fn wait_due_ms(&self) -> u64 {
        wait_marked(&self.0, OWN_MARK)
    }
}

/// Write `value` where `word` holds `from` (any value, `None`) and is marked with `mark`: nothing
/// once the lend ended. Inlined into the one out-of-line write of each form of the word.
#[inline(always)]
fn write_marked<W: WordCell>(word: &W, mark: u64, from: Option<u64>, value: u64) {
    let mut seen = word.load(Ordering::Acquire);
    while mark_of(seen) == mark && from.is_none_or(|from| seen & VALUE == from) {
        match word.compare_exchange(seen, mark | value, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => return,
            Err(now) => seen = now,
        }
    }
}

/// Bring the due `word` holds under `mark` down to `due_ms` where that is earlier: a held due later
/// than it, or none, takes it; a due to be read anew stays so; a due being read is left to be read
/// anew, as a re-arm leaves it, since the read may already have read past what brought it down.
/// Nothing once the lend ended, and nothing for an instant the word holds no due at. Inlined into
/// the one out-of-line lowering of each form of the word.
#[inline(always)]
fn lower_marked<W: WordCell>(word: &W, mark: u64, due_ms: u64) {
    if due_ms >= DUE_READING {
        return;
    }
    let mut seen = word.load(Ordering::Acquire);
    while mark_of(seen) == mark {
        let value = match seen & VALUE {
            DUE_READ_ANEW => return,
            DUE_READING => DUE_READ_ANEW,
            held if due_ms < held => due_ms,
            _ => return,
        };
        match word.compare_exchange(seen, mark | value, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => return,
            Err(now) => seen = now,
        }
    }
}

/// [`wait_due_ms`] of `word` under `mark`: never ([`NO_DUE`]) where the word is no longer the
/// mark's.
#[inline]
fn wait_marked<W: WordCell>(word: &W, mark: u64) -> u64 {
    let seen = word.load(Ordering::Acquire);
    if mark_of(seen) != mark {
        return NO_DUE;
    }
    wait_value(seen)
}

/// The due `word` holds under `mark` as the timers last held it (`u64::MAX`: no duty armed),
/// `None` where it is to be read anew or is no longer the mark's.
#[inline]
fn held_marked<W: WordCell>(word: &W, mark: u64) -> Option<u64> {
    let seen = word.load(Ordering::Acquire);
    if mark_of(seen) != mark {
        return None;
    }
    match seen & VALUE {
        DUE_READ_ANEW | DUE_READING => None,
        NONE => Some(u64::MAX),
        due => Some(due),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::sync::atomic::AtomicU64;

    /// A link made with a lent word keeps its due in the lender's word: the lend sets it to be read
    /// anew, the link's re-arm, read and hold land there, and the lender's wait reads them, at once
    /// while the due is to be read. A link with no lend keeps a word of its own.
    ///
    /// # Control
    ///
    /// The word of a link that keeps its own is not the lender's: the lender's holds no due.
    #[test]
    fn a_lent_due_word_is_the_lenders() {
        let row = AtomicU64::new(NO_DUE);
        assert_eq!(wait_due_ms(&row), NO_DUE, "a row made with no due");
        // SAFETY: `row` outlives `link`, which alone writes it while lent.
        let link = DueWord::of(Some(unsafe { DueLend::new(NonNull::from(&row)) }));
        assert_eq!(wait_due_ms(&row), 0, "lent to be read anew");
        assert_eq!(link.held(), None);
        link.begin_read();
        assert_eq!(
            wait_due_ms(&row),
            NO_DUE,
            "a due being read is its reader's, not the wait's"
        );
        link.hold(1_500);
        assert_eq!(wait_due_ms(&row), 1_500, "the link's due is the lender's");
        assert_eq!(link.held(), Some(1_500));
        link.rearm();
        link.hold(2_000);
        assert_eq!(link.held(), None, "a hold after a re-arm is not taken");
        link.begin_read();
        link.hold(u64::MAX);
        assert_eq!(link.held(), Some(u64::MAX), "no duty armed");
        assert_eq!(wait_due_ms(&row), NO_DUE);

        let own: DueWord<AtomicU64> = DueWord::of(None);
        own.begin_read();
        own.hold(700);
        assert_eq!(own.held(), Some(700));
        assert_eq!(
            wait_due_ms(&row),
            NO_DUE,
            "CONTROL: a link with its own word leaves the lender's"
        );
    }

    /// The lend ends with the link: once the row takes its word back, the link let go of, though
    /// still held, writes nothing there, and a link the word is lent to next is not written by it.
    ///
    /// # Control
    ///
    /// The link writes the word while its lend stands. Writes that hold whatever the word's mark
    /// (a store, or a compare of the value alone) red the assertions after `end_lend`.
    #[test]
    fn a_link_let_go_writes_its_rows_word_no_more() {
        let row = AtomicU64::new(NO_DUE);
        // SAFETY: `row` outlives both links; each writes it only while its lend stands.
        let old = DueWord::of(Some(unsafe { DueLend::new(NonNull::from(&row)) }));
        old.begin_read();
        old.hold(900);
        assert_eq!(wait_due_ms(&row), 900, "CONTROL: the lend stands");
        end_lend(&row);
        assert_eq!(wait_due_ms(&row), NO_DUE, "the row took its word back");
        old.rearm();
        old.begin_read();
        old.hold(100);
        assert_eq!(wait_due_ms(&row), NO_DUE, "a link let go of writes nothing");
        assert_eq!(old.held(), None, "nor reads a due of its own there");

        // SAFETY: as above.
        let next = DueWord::of(Some(unsafe { DueLend::new(NonNull::from(&row)) }));
        next.begin_read();
        next.hold(5_000);
        old.rearm();
        assert_eq!(
            wait_due_ms(&row),
            5_000,
            "the next link's due is not the old link's to move"
        );
        assert_eq!(next.held(), Some(5_000));
    }

    /// A due being read is the reading step's, which holds the face's read slot: a wait over the
    /// lender's words reads none from it, so a wait read while the read lasts never ends at once,
    /// and the hold that ends the read is what the next wait reads.
    ///
    /// # Control
    ///
    /// The hold: the wait reads the due it holds. A due being read that a wait reads as due at
    /// once reds the count of the waits ended at once.
    #[test]
    fn a_wait_over_a_due_being_read_never_ends_at_once() {
        let row = AtomicU64::new(NO_DUE);
        // SAFETY: `row` outlives `link`, which alone writes the word while lent.
        let link = DueWord::of(Some(unsafe { DueLend::new(NonNull::from(&row)) }));
        link.begin_read();
        link.hold(1_000);
        assert_eq!(
            wait_due_ms(&row),
            1_000,
            "CONTROL: a due held is the wait's"
        );
        link.begin_read();
        let at_once = (0..10).filter(|_| wait_due_ms(&row) == 0).count();
        assert_eq!(
            at_once, 0,
            "a wait ended at once {at_once} times while the due was read"
        );
        link.hold(1_500);
        assert_eq!(
            wait_due_ms(&row),
            1_500,
            "the hold ends the read, and the wait reads it"
        );
    }

    /// A link whose form is lent no word keeps its due as a link's own word does, in the word
    /// alone: to be read anew from its making, held only after a read begun, and a hold after a
    /// re-arm not taken.
    ///
    /// # Control
    ///
    /// A [`DueWord`] of its own reads the same at each step.
    #[test]
    fn an_own_due_is_the_plain_word_and_reads_as_a_links_own() {
        use core::cell::Cell;
        assert_eq!(
            core::mem::size_of::<OwnDue<Cell<u64>>>(),
            core::mem::size_of::<u64>(),
            "the word and no tag"
        );
        let own: OwnDue<Cell<u64>> = OwnDue::default();
        let control: DueWord<Cell<u64>> = DueWord::of(None);
        assert_eq!(
            (own.held(), control.held()),
            (None, None),
            "to be read anew"
        );
        own.hold(400);
        control.hold(400);
        assert_eq!(
            (own.held(), control.held()),
            (None, None),
            "a hold with no read begun is not taken"
        );
        own.begin_read();
        control.begin_read();
        own.hold(1_500);
        control.hold(1_500);
        assert_eq!((own.held(), control.held()), (Some(1_500), Some(1_500)));
        own.rearm();
        control.rearm();
        own.hold(2_000);
        control.hold(2_000);
        assert_eq!(
            (own.held(), control.held()),
            (None, None),
            "a hold after a re-arm is not taken"
        );
        own.begin_read();
        own.hold(u64::MAX);
        assert_eq!(own.held(), Some(u64::MAX), "no duty armed");
    }

    /// A word its holder owns outright holds a due in the form a lent word does: its wait reads
    /// it at once while it is to be read anew, at the due held, and never where none is or the due
    /// is past what the word holds.
    ///
    /// # Control
    ///
    /// A due within the word reads as itself. A `hold_own` that stored past the word's bits reds
    /// the last assertion, which would read the bits under them as a due.
    #[test]
    fn an_owned_due_word_reads_as_a_lent_one() {
        let word = AtomicU64::new(NO_DUE);
        hold_own(&word, 1_500);
        assert_eq!(wait_due_ms(&word), 1_500, "CONTROL: the due held");
        hold_own(&word, DUE_READ_ANEW);
        assert_eq!(wait_due_ms(&word), 0, "to be looked at at once");
        hold_own(&word, NO_DUE);
        assert_eq!(wait_due_ms(&word), NO_DUE, "no due");
        hold_own(&word, VALUE + 5);
        assert_eq!(wait_due_ms(&word), NO_DUE, "past the word's bits is none");
    }

    /// A word is due by a clock's reading exactly where a wait over it ends by that reading, under
    /// any lend's mark: at once to be read anew, at the due held and past it, and never with none or
    /// one being read. CONTROL: an instant before the due held is not due. Turned red by a compare
    /// that keeps the mark's bits, or one that takes the due's own instant as not yet come.
    #[test]
    fn a_word_is_due_as_a_wait_over_it_ends() {
        let row = AtomicU64::new(NO_DUE);
        assert!(!is_due(&row, 1 << 40), "a word made holding no due");
        // SAFETY: `row` outlives `link`, which alone writes it while lent.
        let link = DueWord::of(Some(unsafe { DueLend::new(NonNull::from(&row)) }));
        assert!(is_due(&row, 0), "never read");
        link.begin_read();
        assert!(!is_due(&row, 1 << 40), "being read");
        link.hold(1_500);
        for (now, due) in [(0, false), (1_499, false), (1_500, true), (1 << 40, true)] {
            assert_eq!(is_due(&row, now), due, "at {now}");
            assert_eq!(
                now >= wait_due_ms(&row),
                due,
                "CONTROL: the wait's end at {now}"
            );
        }
        end_lend(&row);
        assert!(!is_due(&row, 1 << 40), "a word let go of holds none");
    }

    /// A lowering brings a held due down to an earlier instant and no further: a later instant
    /// leaves it, no due held takes the instant, a due to be read anew stays so, a due being read
    /// is left to be read anew so the read's hold does not write over it, and a word whose lend
    /// ended takes nothing; a word of its own follows the same rule. CONTROL: the hold that
    /// follows a read with no lowering between takes. Turned red by a lowering that raises a due,
    /// writes over a due to be read anew, leaves a read's hold to write over it, or writes a word
    /// no longer its link's.
    #[test]
    fn a_lowering_brings_the_due_down_and_never_up() {
        let row = AtomicU64::new(NO_DUE);
        // SAFETY: `row` outlives `link`, which alone writes it while lent.
        let link = DueWord::of(Some(unsafe { DueLend::new(NonNull::from(&row)) }));
        link.begin_read();
        link.hold(1_500);
        assert_eq!(wait_due_ms(&row), 1_500, "CONTROL: a read's hold takes");
        link.lower(900);
        assert_eq!(wait_due_ms(&row), 900, "brought down");
        link.lower(1_200);
        assert_eq!(wait_due_ms(&row), 900, "never brought up");
        link.begin_read();
        link.hold(u64::MAX);
        link.lower(700);
        assert_eq!(wait_due_ms(&row), 700, "no due held takes the instant");
        link.rearm();
        link.lower(300);
        assert_eq!(wait_due_ms(&row), 0, "a due to be read anew stays so");
        link.begin_read();
        link.lower(300);
        link.hold(2_000);
        assert_eq!(
            wait_due_ms(&row),
            0,
            "a lowering during a read leaves the due to be read anew"
        );
        link.lower(u64::MAX);
        assert_eq!(wait_due_ms(&row), 0, "an instant past the word's is no due");
        end_lend(&row);
        link.lower(100);
        assert_eq!(wait_due_ms(&row), NO_DUE, "a lend ended takes nothing");

        let own: OwnDue<AtomicU64> = OwnDue::default();
        own.begin_read();
        own.hold(1_500);
        own.lower(900);
        own.lower(1_200);
        assert_eq!(own.wait_due_ms(), 900, "a word of its own: down, never up");
        own.begin_read();
        own.lower(300);
        own.hold(2_000);
        assert_eq!(
            own.held(),
            None,
            "and read anew after a lowering during a read"
        );
    }

    /// A due stated is the due held whatever the word held before: earlier or later, over a due
    /// to be read anew and one being read, and one past the word's bits is none. CONTROL: a hold
    /// with no read before it writes nothing over the due to be read anew. Turned red by a
    /// statement that keeps the earlier due, one that waits for a read, or one that writes a word
    /// no longer its link's.
    #[test]
    fn a_due_stated_is_held_whatever_the_word_held() {
        let row = AtomicU64::new(NO_DUE);
        // SAFETY: `row` outlives `link`, which alone writes it while lent.
        let link = DueWord::of(Some(unsafe { DueLend::new(NonNull::from(&row)) }));
        link.hold(900);
        assert_eq!(link.held(), None, "CONTROL: a hold with no read before it");
        link.state(900);
        assert_eq!(link.held(), Some(900), "over a due to be read anew");
        link.state(1_500);
        assert_eq!(link.held(), Some(1_500), "a later one");
        link.begin_read();
        link.state(700);
        assert_eq!(wait_due_ms(&row), 700, "over a due being read");
        link.state(u64::MAX);
        assert_eq!(wait_due_ms(&row), NO_DUE, "past the word's bits is none");
        link.state(DUE_READ_ANEW);
        assert_eq!(link.held(), None, "to be read anew");
        end_lend(&row);
        link.state(100);
        assert_eq!(wait_due_ms(&row), NO_DUE, "a lend ended takes nothing");
    }

    /// A lender has the due of the link its word is lent to read anew, one being read among them, and
    /// leaves the word of no link alone: before the first lend and after a lend's end. CONTROL: a
    /// hold with nothing said between takes. Turned red by a re-arm of a word no link holds, which
    /// no step reads anew, by one a read under way holds over, and by a mark that says of a word
    /// whose lend was ended twice, or lent again with no end, that no link holds it.
    #[test]
    fn a_lender_has_the_due_of_a_lent_word_alone_read_anew() {
        let row = AtomicU64::new(NO_DUE);
        for lend in 1..=3 {
            rearm_lent(&row);
            assert_eq!(wait_due_ms(&row), NO_DUE, "no link before lend {lend}");
            // SAFETY: `row` outlives `link`, which alone writes it while lent.
            let link = DueWord::of(Some(unsafe { DueLend::new(NonNull::from(&row)) }));
            link.begin_read();
            link.hold(900);
            assert_eq!(wait_due_ms(&row), 900, "CONTROL: lend {lend} holds");
            rearm_lent(&row);
            assert_eq!(wait_due_ms(&row), DUE_READ_ANEW, "lend {lend}");
            link.begin_read();
            rearm_lent(&row);
            link.hold(900);
            assert_eq!(link.held(), None, "a read under way in lend {lend}");
            // As a row does before it places its next link, whether or not it held one.
            end_lend(&row);
            end_lend(&row);
        }
        rearm_lent(&row);
        assert_eq!(wait_due_ms(&row), NO_DUE, "no link after the last");
        for unended in ["the first", "one placed over it"] {
            // SAFETY: `row` outlives `link`, and the link of the lend before it writes no more.
            let link = DueWord::of(Some(unsafe { DueLend::new(NonNull::from(&row)) }));
            link.begin_read();
            link.hold(900);
            assert_eq!(wait_due_ms(&row), 900, "CONTROL: {unended} holds");
            rearm_lent(&row);
            assert_eq!(wait_due_ms(&row), DUE_READ_ANEW, "{unended}");
        }
    }

    /// The least due of several words is the one a wait over each of them ends at first, whatever
    /// marks they carry, on the epoch their milliseconds count from: at the epoch where one is to
    /// be read anew, past every reading of a clock where none holds a due, one being read among
    /// them; and the word a holder keeps in microseconds is compared with them in its own unit.
    /// CONTROL: the words' own readings are the ones compared. Turned red by a mark left in
    /// a value (`LeastDue::and` without `VALUE`), by a none that reads as due, and by one word of
    /// the two units read in the other's.
    #[test]
    fn the_least_due_of_several_words_is_the_first_a_wait_ends_at() {
        const EPOCH_US: u64 = 7_000;
        let rows = [AtomicU64::new(NO_DUE), AtomicU64::new(NO_DUE)];
        let own = AtomicU64::new(NO_DUE);
        let least = || {
            rows.iter()
                .fold(LeastDue::NONE, |least, row| least.and(row))
                .due_us(&own, EPOCH_US)
        };
        // Eight years, a year short of what a word of microseconds holds.
        let past_every_clock = 8 * 365 * 24 * 3_600 * 1_000_000;
        assert!(least() > past_every_clock, "words with no due");
        // SAFETY: `rows` outlive the links, each of which alone writes its word while lent.
        let links = rows
            .each_ref()
            .map(|row| DueWord::of(Some(unsafe { DueLend::new(NonNull::from(row)) })));
        assert_eq!(least(), EPOCH_US, "words to be read anew are due at once");
        links[0].state(900);
        assert_eq!(least(), EPOCH_US, "and one of them is enough");
        links[1].state(400);
        assert_eq!(
            rows.each_ref().map(wait_due_ms),
            [900, 400],
            "CONTROL: what a wait over each reads"
        );
        assert_eq!(least(), EPOCH_US + 400_000);
        hold_own(&own, 399_999);
        assert_eq!(least(), EPOCH_US + 399_999, "the holder's own is first");
        hold_own(&own, DUE_READ_ANEW);
        assert_eq!(least(), EPOCH_US, "and is looked at at once");
        hold_own(&own, 400_001);
        assert_eq!(least(), EPOCH_US + 400_000, "a link's is first");
        hold_own(&own, NO_DUE);
        links[1].begin_read();
        assert_eq!(least(), EPOCH_US + 900_000, "one being read holds none");
        links[0].begin_read();
        assert!(least() > past_every_clock, "none held but those being read");
    }
}
