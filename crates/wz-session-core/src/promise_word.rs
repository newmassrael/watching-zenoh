// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The count of the room a link's promises hold, and who owns it.
//!
//! A sender a link promised room to (`BoxedLinkDriver::try_reserve_rooms_for`)
//! holds that room until its permit drops, and the drop may come on any thread, with nothing of
//! the link held, after the link was let go of: a publish to several faces holds each face's
//! promise while it asks the next, with no face's place held in between, and the read may let a
//! face's link go meanwhile. So the count cannot lie in the link. It lies in a word the holder of
//! the link's row owns ([`PromiseWord`]), which outlives every link placed in the row and every
//! permit promised through them, and which the row lends to each link as it is placed
//! ([`PromiseLend`], [`BoxedLinkDriver::lend_promises`](crate::link::BoxedLinkDriver::lend_promises)).
//! A permit names the word, not the link, and takes no memory of its own.
//!
//! A link placed in a row after another finds the promises still held on the last one counted in
//! the word, and answers its room past them until their permits drop: what a row's links promise
//! is never less than what is held, so no room is promised twice.
//!
//! A link whose holder lends it no word (one no row holds) has nothing to count in, and its
//! promise holds nothing: the trivial permit.

use core::ptr::NonNull;
use core::sync::atomic::{AtomicPtr, AtomicUsize, Ordering};

use crate::link::RoomPermit;

/// The number a word made next is told apart by (its `generation`); `0` is no word's.
#[cfg(debug_assertions)]
static GENERATIONS: AtomicUsize = AtomicUsize::new(1);

/// How many frames of room the promises made through the links of one row hold: owned by the
/// row, which outlives every link placed in it and every permit of their promises, and lent to
/// each link as it is placed ([`PromiseLend`]).
#[derive(Debug)]
pub struct PromiseWord {
    /// The frames promised and not yet given back.
    frames: AtomicUsize,
    /// The word this is, told apart from one made after it in the same place, and `0` once it is
    /// let go of: a permit checks, as it drops, that the word it counts in is still the one it was
    /// promised through.
    #[cfg(debug_assertions)]
    generation: AtomicUsize,
}

impl PromiseWord {
    /// A word that holds no promise.
    pub fn new() -> Self {
        Self {
            frames: AtomicUsize::new(0),
            #[cfg(debug_assertions)]
            generation: AtomicUsize::new(GENERATIONS.fetch_add(1, Ordering::Relaxed)),
        }
    }

    /// How many frames of room the promises counted here hold now.
    pub fn promised(&self) -> usize {
        self.frames.load(Ordering::Acquire)
    }
}

impl Default for PromiseWord {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(debug_assertions)]
impl Drop for PromiseWord {
    fn drop(&mut self) {
        self.generation.store(0, Ordering::Relaxed);
    }
}

/// A row's word as it is lent to a link ([`PromiseSeat::lend`]).
#[derive(Debug, Clone, Copy)]
pub struct PromiseLend(NonNull<PromiseWord>);

// SAFETY: the word is atomics alone, reached through shared references on any thread, and lives
// as long as every holder of a lend of it (`PromiseLend::new`'s contract).
unsafe impl Send for PromiseLend {}
// SAFETY: as `Send`.
unsafe impl Sync for PromiseLend {}

impl PromiseLend {
    /// The lend of `word` to the links its row holds.
    ///
    /// # Safety
    /// `word` stays where it lies, and is not dropped, for as long as a link it is lent to, or a
    /// permit promised through such a link, lives: the row that owns it outlives every link placed
    /// in it and every permit of their promises.
    pub unsafe fn new(word: &PromiseWord) -> Self {
        Self(NonNull::from(word))
    }
}

/// Where a link counts the room it promised: the word its holder lent it, none before.
#[derive(Debug)]
pub struct PromiseSeat(AtomicPtr<PromiseWord>);

impl PromiseSeat {
    /// A seat no word was lent to yet.
    pub const fn empty() -> Self {
        Self(AtomicPtr::new(core::ptr::null_mut()))
    }

    /// Count this link's promises in the word `lend` names from now on.
    pub fn lend(&self, lend: PromiseLend) {
        self.0.store(lend.0.as_ptr(), Ordering::Release);
    }

    /// The word lent, if one was.
    fn word(&self) -> Option<&PromiseWord> {
        // SAFETY: a pointer stored here is a lend's, whose word outlives the link and every
        // permit promised through it (`PromiseLend::new`).
        unsafe { self.0.load(Ordering::Acquire).as_ref() }
    }

    /// How many frames of room the promises counted in the word lent hold now, the promises of
    /// every link its row held among them; none where no word is lent.
    pub fn promised(&self) -> usize {
        self.word().map_or(0, PromiseWord::promised)
    }

    /// Promise `frames` frames of room, counted in the word lent until the permit drops. A seat no
    /// word was lent to holds nothing: its permit is the trivial one.
    pub fn promise(&self, frames: usize) -> RoomPermit {
        let Some(word) = self.word() else {
            return RoomPermit::trivial();
        };
        word.frames.fetch_add(frames, Ordering::Acquire);
        RoomPermit::counted(Counted {
            word: NonNull::from(word),
            frames,
            #[cfg(debug_assertions)]
            generation: word.generation.load(Ordering::Relaxed),
        })
    }
}

impl Default for PromiseSeat {
    fn default() -> Self {
        Self::empty()
    }
}

/// The room a promise holds in its row's word, given back as it drops.
pub(crate) struct Counted {
    word: NonNull<PromiseWord>,
    frames: usize,
    /// The word's number when the promise was made (the word's `generation`).
    #[cfg(debug_assertions)]
    generation: usize,
}

// SAFETY: the word is atomics alone, which any thread may give the room back to, and outlives the
// permit (`PromiseLend::new`'s contract).
unsafe impl Send for Counted {}

impl Drop for Counted {
    fn drop(&mut self) {
        // SAFETY: the word outlives every permit promised through it (`PromiseLend::new`).
        let word = unsafe { self.word.as_ref() };
        #[cfg(debug_assertions)]
        assert_eq!(
            word.generation.load(Ordering::Relaxed),
            self.generation,
            "a permit of room outlived the word of the row it was promised through"
        );
        word.frames.fetch_sub(self.frames, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A link's promise counts in its row's word, the promises of every link lent the word
    /// together, until each permit drops; the permit says it holds room. Turned red by a count
    /// kept by each link apart, or a permit whose drop gives nothing back.
    #[test]
    fn a_promise_counts_in_its_rows_word_until_its_permit_drops() {
        let word = PromiseWord::new();
        let (first, second) = (PromiseSeat::empty(), PromiseSeat::empty());
        // SAFETY: the word outlives both seats and every permit, all of this test's frame.
        let lend = unsafe { PromiseLend::new(&word) };
        first.lend(lend);
        second.lend(lend);
        let two = first.promise(2);
        assert!(two.is_held(), "the permit holds room");
        let one = second.promise(1);
        assert_eq!(word.promised(), 3, "both links count in the row's word");
        assert_eq!(first.promised(), 3, "each link reads the row's whole count");
        drop(two);
        assert_eq!(
            second.promised(),
            1,
            "the first permit gave its two frames back"
        );
        drop(one);
        assert_eq!(word.promised(), 0, "every frame is back");
    }

    /// A link no row lent a word to promises nothing it holds: its permit is the trivial one and
    /// counts nowhere. Turned red by a seat that counts with no word lent.
    #[test]
    fn a_link_lent_no_word_promises_nothing_it_holds() {
        let seat = PromiseSeat::empty();
        let permit = seat.promise(3);
        assert!(!permit.is_held(), "the trivial permit");
        assert_eq!(seat.promised(), 0);
    }

    /// A permit is `Send`, so a publish may ask on one thread and send on another.
    #[test]
    fn a_counted_permit_is_send() {
        fn send<T: Send>(_: &T) {}
        let word = PromiseWord::new();
        let seat = PromiseSeat::empty();
        // SAFETY: the word outlives the seat and the permit.
        seat.lend(unsafe { PromiseLend::new(&word) });
        let permit = seat.promise(1);
        send(&permit);
    }

    /// A debug build catches a permit that outlives the word it was promised through, the break of
    /// `PromiseLend::new`'s contract a row that let its word go before a publish ended would make.
    /// Turned red by a permit whose drop checks nothing.
    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "outlived the word")]
    fn a_permit_that_outlives_its_word_is_caught() {
        let mut word = core::mem::ManuallyDrop::new(PromiseWord::new());
        let seat = PromiseSeat::empty();
        // SAFETY: the word's place lives to the end of the test; its drop below leaves its atomics
        // where they lie, which the permit's drop reads.
        seat.lend(unsafe { PromiseLend::new(&word) });
        let permit = seat.promise(1);
        // SAFETY: dropped once, and its place outlives every read of it.
        unsafe { core::mem::ManuallyDrop::drop(&mut word) };
        drop(permit);
    }
}
