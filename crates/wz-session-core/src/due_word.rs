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
//! A table that waits on its words through a bound ([`SessionTimers`]) lends the bound with the
//! word: every write of a link that takes lowers the bound to [`DUE_READ_ANEW`], so the table's
//! wait reads the words anew, all of them once, only after one of them was written.
//!
//! What the word's value holds: none while no duty is armed ([`NO_DUE`] to a reader), to be read
//! anew at the next step, being read by the timers, or the first instant one of the link's
//! deadlines (the handshake's, the lease's, the keep-alive's) is to be judged, on the session's clock in the unit of the word's writer: a link's milliseconds, or
//! what the holder of a word of its own ([`hold_own`]) counts in.

use core::ptr::NonNull;
use core::sync::atomic::Ordering;

use crate::runtime_cell::WordCell;
use crate::session_timers::SessionTimers;

/// No duty armed: no due, as a reader of a word reads it ([`wait_due_ms`]). A row's word made
/// with this value holds no due and no lend.
pub const NO_DUE: u64 = u64::MAX;
/// The due is to be read anew at the next step: re-armed, or never read.
pub const DUE_READ_ANEW: u64 = 0;
/// The timers read the deadlines now, in a step that holds the link's read slot: the due is that
/// step's, which holds what it reads and lowers the lender's bound as it does, so a wait reads no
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

/// The lend mark of `word`, in place.
#[inline(always)]
const fn mark_of(word: u64) -> u64 {
    word & !VALUE
}

/// The mark after `word`'s.
#[inline(always)]
const fn next_mark(word: u64) -> u64 {
    mark_of(word).wrapping_add(1 << MARK_SHIFT)
}

/// When a wait over `word`, a row's lent due, is to end, on the session's clock in the word's
/// unit (a link's milliseconds): at once where the due is to be read anew (re-armed, or never
/// read), never ([`NO_DUE`]) where none is or where it is being read ([`DUE_READING`]), whose
/// reader holds the due it reads and so has the wait read the word again.
#[inline]
pub fn wait_due_ms<W: WordCell>(word: &W) -> u64 {
    wait_value(word.load(Ordering::Acquire))
}

/// [`wait_due_ms`] of a word read as `seen`, its mark left out.
#[inline(always)]
const fn wait_value(seen: u64) -> u64 {
    match seen & VALUE {
        DUE_READ_ANEW => 0,
        DUE_READING | NONE => NO_DUE,
        due => due,
    }
}

/// Take back `word`, lent to a link the row lets go of: it holds no due, and the link writes it
/// no more ([`DueWord`]'s writes hold only while the word is marked with their lend).
#[inline]
pub fn end_lend<W: WordCell>(word: &W) {
    let mut seen = word.load(Ordering::Acquire);
    while let Err(now) = word.compare_exchange(
        seen,
        next_mark(seen) | NONE,
        Ordering::AcqRel,
        Ordering::Acquire,
    ) {
        seen = now;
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

/// A word a table that outlives a link lends it for its due, and the bound the table waits on
/// its words through, where it keeps one. Made by the table, which answers for both.
pub struct DueLend<W> {
    word: NonNull<W>,
    bound: Option<NonNull<SessionTimers<W>>>,
}

impl<W> DueLend<W> {
    /// Lend `word`, and `bound`, which every write of the link that takes lowers.
    ///
    /// # Safety
    ///
    /// `word` and `bound` stay valid, where they lie, for as long as the link made with the lend
    /// lives, and `word` is written by nothing but the links it is lent to and its lender, which
    /// takes it back with [`end_lend`] as it lets the link go and lends it anew only through this.
    /// Where `W` is not `Sync`, the lender and the links reach both from one task.
    pub const unsafe fn new(word: NonNull<W>, bound: Option<NonNull<SessionTimers<W>>>) -> Self {
        Self { word, bound }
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
        /// The bound the table waits on its words through, where it keeps one.
        bound: Option<NonNull<SessionTimers<W>>>,
    },
}

// SAFETY: a lent word and its bound are reached by the link and by its lender as the word's own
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
            let mark = next_mark(seen);
            match word.compare_exchange(
                seen,
                mark | DUE_READ_ANEW,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => {
                    let lent = Self::Lent {
                        word: lend.word,
                        mark,
                        bound: lend.bound,
                    };
                    lent.lower_bound();
                    return lent;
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
            Self::Lent { word, mark, .. } => (unsafe { word.as_ref() }, *mark),
        }
    }

    /// Have the lender's wait read its words anew: the bound lowered to at once, where the lend
    /// carries one.
    #[inline(always)]
    fn lower_bound(&self) {
        if let Self::Lent {
            bound: Some(bound), ..
        } = self
        {
            // SAFETY: the lender keeps the bound valid while the link lives (`DueLend::new`).
            unsafe { bound.as_ref() }.lower(DUE_READ_ANEW);
        }
    }

    /// [`write_marked`] on this link's word, under its lend's mark. One body for every door that
    /// re-arms, reads or holds the due, which a door reaches off the per-sample path: inlined, each
    /// door carried the compare loop and the choice of word again.
    /// A write that takes lowers the lender's bound after it, so a wait that finds the bound
    /// lowered reads the write.
    #[inline(never)]
    fn write(&self, from: Option<u64>, value: u64) {
        let (word, mark) = self.parts();
        if write_marked(word, mark, from, value) {
            self.lower_bound();
        }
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
    /// Out of line for the reason [`Self::write`] is; a lowering that takes lowers the lender's
    /// bound after it, as a write does.
    #[inline(never)]
    pub fn lower(&self, due_ms: u64) {
        let (word, mark) = self.parts();
        if lower_marked(word, mark, due_ms) {
            self.lower_bound();
        }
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
/// once the lend ended. Whether the write took. Inlined into the one out-of-line write of each
/// form of the word.
#[inline(always)]
fn write_marked<W: WordCell>(word: &W, mark: u64, from: Option<u64>, value: u64) -> bool {
    let mut seen = word.load(Ordering::Acquire);
    loop {
        if mark_of(seen) != mark || from.is_some_and(|from| seen & VALUE != from) {
            return false;
        }
        match word.compare_exchange(seen, mark | value, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => return true,
            Err(now) => seen = now,
        }
    }
}

/// Bring the due `word` holds under `mark` down to `due_ms` where that is earlier: a held due later
/// than it, or none, takes it; a due to be read anew stays so; a due being read is left to be read
/// anew, as a re-arm leaves it, since the read may already have read past what brought it down.
/// Nothing once the lend ended, and nothing for an instant the word holds no due at. Whether the
/// write took. Inlined into the one out-of-line lowering of each form of the word.
#[inline(always)]
fn lower_marked<W: WordCell>(word: &W, mark: u64, due_ms: u64) -> bool {
    if due_ms >= DUE_READING {
        return false;
    }
    let mut seen = word.load(Ordering::Acquire);
    loop {
        if mark_of(seen) != mark {
            return false;
        }
        let value = match seen & VALUE {
            DUE_READ_ANEW => return false,
            DUE_READING => DUE_READ_ANEW,
            held if due_ms < held => due_ms,
            _ => return false,
        };
        match word.compare_exchange(seen, mark | value, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => return true,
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
        let link = DueWord::of(Some(unsafe { DueLend::new(NonNull::from(&row), None) }));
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
        let old = DueWord::of(Some(unsafe { DueLend::new(NonNull::from(&row), None) }));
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
        let next = DueWord::of(Some(unsafe { DueLend::new(NonNull::from(&row), None) }));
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

    /// A lend that carries its lender's bound lowers it at the lend and at every write of the link
    /// that takes, so the lender's wait reads its words anew only after one was written; a link let
    /// go of, whose writes no longer take, lowers it no more.
    ///
    /// # Control
    ///
    /// The lender walks the bound back up after each write. A write that lowered the bound
    /// whether or not it took reds the last assertion; one that lowered none reds the second.
    #[test]
    fn a_lent_words_write_lowers_the_lenders_bound() {
        let row = AtomicU64::new(NO_DUE);
        let bound = SessionTimers::<AtomicU64>::new();
        let walk = || bound.walk(|| NO_DUE);
        // SAFETY: `row` and `bound` outlive `link`, which alone writes the word while lent.
        let link = DueWord::of(Some(unsafe {
            DueLend::new(NonNull::from(&row), Some(NonNull::from(&bound)))
        }));
        assert_eq!(
            bound.next_us(),
            DUE_READ_ANEW,
            "the lend has the words read anew"
        );
        assert_eq!(walk(), NO_DUE, "CONTROL: a walk raises the bound");
        link.begin_read();
        assert_eq!(bound.next_us(), DUE_READ_ANEW, "a read begun");
        walk();
        link.hold(1_500);
        assert_eq!(bound.next_us(), DUE_READ_ANEW, "a due held");
        walk();
        link.rearm();
        assert_eq!(bound.next_us(), DUE_READ_ANEW, "a re-arm");
        walk();
        link.hold(2_000);
        assert_eq!(
            bound.next_us(),
            NO_DUE,
            "a hold after a re-arm takes nothing"
        );
        end_lend(&row);
        link.rearm();
        assert_eq!(bound.next_us(), NO_DUE, "a link let go of lowers nothing");
    }

    /// A due being read is the reading step's, which holds the face's read slot: a wait over the
    /// lender's words reads none from it, and the hold that ends the read lowers the bound, so the
    /// wait reads the due held. A wait that walks while the read lasts ends at once at most once.
    ///
    /// # Control
    ///
    /// The hold: the wait reads the due it holds. A due being read that a wait reads as due at
    /// once reds the count of the waits ended at once, each walk raising the bound to at once.
    #[test]
    fn a_wait_over_a_due_being_read_ends_at_once_at_most_once() {
        let row = AtomicU64::new(NO_DUE);
        let bound = SessionTimers::<AtomicU64>::new();
        // SAFETY: `row` and `bound` outlive `link`, which alone writes the word while lent.
        let link = DueWord::of(Some(unsafe {
            DueLend::new(NonNull::from(&row), Some(NonNull::from(&bound)))
        }));
        let wait = || {
            if bound.next_us() == DUE_READ_ANEW {
                bound.walk(|| wait_due_ms(&row))
            } else {
                bound.next_us()
            }
        };
        link.begin_read();
        link.hold(1_000);
        assert_eq!(wait(), 1_000, "CONTROL: a due held is the wait's");
        link.begin_read();
        let at_once = (0..10).filter(|_| wait() == 0).count();
        assert!(
            at_once <= 1,
            "a wait ended at once {at_once} times while the due was read"
        );
        link.hold(1_500);
        assert_eq!(
            wait(),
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
        let link = DueWord::of(Some(unsafe { DueLend::new(NonNull::from(&row), None) }));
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
        let link = DueWord::of(Some(unsafe { DueLend::new(NonNull::from(&row), None) }));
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
}
