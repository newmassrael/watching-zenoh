// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A face's link held by value in the face's own row, and the handle every other holder keeps on
//! it instead of a pointer that counts.
//!
//! The row ([`RowLink`]) is the link's one owner: the link is written into it when it is placed and
//! dropped by the row alone. A holder that reaches the link from elsewhere (the read's pump, a
//! send's wire) keeps a [`LinkRef`]: the row and the generation the row was at when the link was
//! placed, the discipline of `crate::slot_map::Handle`. The generation moves when the link
//! is retired, so a handle kept past its link resolves to nothing, and nothing is counted. A
//! retired link's bytes stay in the row until a holder that excludes every resolve drops them
//! ([`RowLink::drop_retired`]): a resolve made under one hold before the retire may still be
//! reading them under that hold.
//!
//! The generation and the place's state are one word of the face's lock kind (a `WordCell`: an
//! atomic where the faces are reached from several threads, a cell where one thread reaches them),
//! written only by a holder of the row.

use core::cell::UnsafeCell;
use core::mem::MaybeUninit;
use core::ptr::NonNull;
use core::sync::atomic::{fence, Ordering};

use crate::runtime_cell::WordCell;

/// The bits of a row's word that say what its place holds; the rest is the generation.
const STATE: u64 = 0b11;
/// The place holds no link.
const EMPTY: u64 = 0b00;
/// The place holds the link of the word's generation.
const LIVE: u64 = 0b01;
/// The place holds a retired link, owed a drop.
const OWED: u64 = 0b10;
/// A placement is writing the link: no handle names this word, and no other placement may start.
const WRITING: u64 = 0b11;
/// One generation, past the state's bits.
const STEP: u64 = 0b100;

/// The word of the next generation, in `state`.
#[inline(always)]
const fn next_generation(word: u64, state: u64) -> u64 {
    (word & !STATE).wrapping_add(STEP) | state
}

/// A face's link place: the link's bytes and the word holding the generation it was placed at and
/// whether it is empty, live or owed a drop. A place owed a drop refuses the next link until it is
/// paid ([`Self::drop_retired`]).
pub struct RowLink<E, W: WordCell> {
    word: W,
    link: UnsafeCell<MaybeUninit<E>>,
}

// SAFETY: a link is reached from another thread only by a shared borrow handed by a resolve
// (`E: Sync`), and written or dropped on whichever thread holds the row (`E: Send`); the word is
// read and written on several threads only where it is an atomic (`W: Sync`).
unsafe impl<E: Send + Sync, W: WordCell + Sync> Sync for RowLink<E, W> {}

impl<E, W: WordCell> RowLink<E, W> {
    /// A place that holds no link, at the first generation.
    pub fn empty() -> Self {
        Self {
            word: W::new(EMPTY),
            link: UnsafeCell::new(MaybeUninit::uninit()),
        }
    }

    /// Whether the place holds a link not retired.
    pub fn is_live(&self) -> bool {
        self.word.load(Ordering::Acquire) & STATE == LIVE
    }

    /// Whether the place holds a retired link that no holder has dropped yet.
    pub fn is_owed(&self) -> bool {
        self.word.load(Ordering::Acquire) & STATE == OWED
    }

    /// Write `link` into the place at a new generation and answer its handle; `Err` with the link
    /// handed back, nothing written, when the place holds one, live or owed a drop.
    pub fn place(&self, link: E) -> Result<LinkRef<E, W>, E> {
        let word = self.word.load(Ordering::Acquire);
        if word & STATE != EMPTY {
            return Err(link);
        }
        let writing = next_generation(word, WRITING);
        if self
            .word
            .compare_exchange(word, writing, Ordering::Acquire, Ordering::Acquire)
            .is_err()
        {
            return Err(link);
        }
        // SAFETY: the exchange above took the place from empty to writing, which no other
        // placement, retire or resolve takes as theirs, and an empty place holds no bytes to
        // overwrite.
        unsafe { self.link.get().cast::<E>().write(link) };
        let live = (writing & !STATE) | LIVE;
        self.word.store(live, Ordering::Release);
        Ok(LinkRef {
            row: NonNull::from(self),
            word: live,
        })
    }

    /// Write `link` into the place at a new generation, as [`Self::place`] does, and answer the
    /// generation's word in place of a handle: what a holder that reaches the row through its owner
    /// keeps, since a word names no address and the row may move after the placement
    /// ([`HeldRow::hold_word`]). `Err` with the link handed back as `Self::place` refuses it.
    pub fn place_word(&self, link: E) -> Result<u64, E> {
        self.place(link).map(|handle| handle.word)
    }

    /// Retire the live link: the generation moves, so every handle on it resolves to nothing
    /// from here on, and its bytes stay, owed a drop. `false`, nothing moved, when the place
    /// holds no live link.
    pub fn retire(&self) -> bool {
        let word = self.word.load(Ordering::Acquire);
        if word & STATE != LIVE {
            return false;
        }
        self.word
            .compare_exchange(
                word,
                next_generation(word, OWED),
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_ok()
    }

    /// Drop the retired link the place is owed, and leave it empty: `true` when one was dropped,
    /// `false` when the place owed none (a live link is not dropped here: it is retired first).
    ///
    /// # Safety
    ///
    /// No borrow a resolve of this place handed out is alive, and none is made while this runs:
    /// the caller holds every hold the row's link is resolved under (the face's slot and its send
    /// place).
    pub unsafe fn drop_retired(&self) -> bool {
        let word = self.word.load(Ordering::Acquire);
        if word & STATE != OWED {
            return false;
        }
        // The word goes empty before the bytes are dropped: a drop that reaches the row again
        // finds nothing owed.
        self.word.store((word & !STATE) | EMPTY, Ordering::Release);
        // SAFETY: an owed place holds the bytes of the link retired, written by `Self::place`
        // and dropped by nothing since; the caller excludes every borrow of them.
        core::ptr::drop_in_place(self.link.get().cast::<E>());
        true
    }

    /// The link `handle` names, while the place holds it live; `None` for a handle taken from
    /// another row or at a generation the row has left.
    #[inline]
    pub fn resolve(&self, handle: &LinkRef<E, W>) -> Option<&E> {
        if !core::ptr::eq(handle.row.as_ptr(), self) {
            return None;
        }
        self.resolve_word(handle.word)
    }

    /// The link of the generation `word` names, while the place holds it live.
    #[inline(always)]
    fn resolve_word(&self, word: u64) -> Option<&E> {
        if self.word.load(Ordering::Acquire) != word {
            return None;
        }
        // SAFETY: the word is the live one a placement stored after it wrote the bytes, so they
        // are written; they are dropped only by `Self::drop_retired`, whose caller excludes this
        // borrow, or by the row's own drop, which no borrow of the row outlives.
        Some(unsafe { &*self.link.get().cast::<E>() })
    }
}

impl<E, W: WordCell> Drop for RowLink<E, W> {
    fn drop(&mut self) {
        let state = self.word.load(Ordering::Acquire) & STATE;
        if state == LIVE || state == OWED {
            // SAFETY: a live or owed place holds the bytes a placement wrote and nothing dropped,
            // and the row's drop excludes every borrow of them.
            unsafe { core::ptr::drop_in_place(self.link.get().cast::<E>()) };
        }
    }
}

/// A holder's handle on a face's link: the row it lies in and the generation it was placed at.
/// It counts nothing and keeps nothing alive; it resolves to the link while the row holds that
/// generation live.
pub struct LinkRef<E, W: WordCell> {
    row: NonNull<RowLink<E, W>>,
    word: u64,
}

impl<E, W: WordCell> Clone for LinkRef<E, W> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<E, W: WordCell> Copy for LinkRef<E, W> {}

impl<E, W: WordCell> PartialEq for LinkRef<E, W> {
    fn eq(&self, other: &Self) -> bool {
        self.row == other.row && self.word == other.word
    }
}

impl<E, W: WordCell> Eq for LinkRef<E, W> {}

impl<E, W: WordCell> core::fmt::Debug for LinkRef<E, W> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("LinkRef")
            .field("row", &self.row)
            .field("word", &self.word)
            .finish()
    }
}

// SAFETY: a handle reaches the row only by a resolve, which hands out a shared borrow of the link
// (`E: Sync`) after a read of the row's word (`W: Sync`), as a shared borrow of the row does.
unsafe impl<E: Send + Sync, W: WordCell + Sync> Send for LinkRef<E, W> {}
// SAFETY: as for `Send`.
unsafe impl<E: Send + Sync, W: WordCell + Sync> Sync for LinkRef<E, W> {}

impl<E, W: WordCell> LinkRef<E, W> {
    /// Whether the handle was taken from `row`.
    pub fn of(&self, row: &RowLink<E, W>) -> bool {
        core::ptr::eq(self.row.as_ptr(), row)
    }

    /// The link the handle names, while its row holds it live; `None` once the row left the
    /// generation the handle was taken at.
    ///
    /// # Safety
    ///
    /// The row the handle was taken from still lies where it lay when the link was placed.
    #[inline]
    pub unsafe fn resolve(&self) -> Option<&E> {
        self.row.as_ref().resolve_word(self.word)
    }
}

/// A row's link reached by holders that share no lock of the row's (the senders of a session the
/// runtime's threads drive): the link's place and the count of the holds its resolves have out.
/// The count is the place's send hold: every resolve takes it before it reads the place's word and
/// keeps it while it uses the link ([`Self::hold`]), and the drop of a retired link takes it whole,
/// once no resolve has it out ([`Self::reclaim`]). A resolve never waits on it, so a send that
/// resolves again from inside another (a flush its link runs on the sender's thread) holds it twice
/// and waits for nothing.
pub struct HeldRow<E, W: WordCell> {
    row: RowLink<E, W>,
    holds: W,
}

impl<E, W: WordCell> HeldRow<E, W> {
    /// A place that holds no link, and no hold out on it.
    pub fn empty() -> Self {
        Self {
            row: RowLink::empty(),
            holds: W::new(0),
        }
    }

    /// The row's link place: where a link is placed and retired.
    pub fn row(&self) -> &RowLink<E, W> {
        &self.row
    }

    /// The link `handle` names, held until the answer is dropped; `None`, no hold kept, for a
    /// handle of another row or of a generation the row has left.
    pub fn hold(&self, handle: &LinkRef<E, W>) -> Option<RowHold<'_, E, W>> {
        self.holds.fetch_add(1, Ordering::Relaxed);
        // The hold is counted before the word is read, and a reclaim reads the count after the
        // retire wrote the word: of the two reads at least one sees the other's write, so either
        // this resolve finds the link retired or the reclaim finds the hold.
        fence(Ordering::SeqCst);
        match self.row.resolve(handle) {
            Some(link) => Some(RowHold {
                holds: &self.holds,
                link,
            }),
            None => {
                self.holds.fetch_sub(1, Ordering::Release);
                None
            }
        }
    }

    /// The link of the generation `word` names ([`RowLink::place_word`]), held until the answer is
    /// dropped, under the count [`Self::hold`] takes; `None`, no hold kept, once the row has left
    /// that generation. The word is resolved against this row, wherever it lies now.
    pub fn hold_word(&self, word: u64) -> Option<RowHold<'_, E, W>> {
        // Only a live word names written bytes: a word of an empty or a retired place would
        // otherwise match the row's while it lies in that state.
        if word & STATE != LIVE {
            return None;
        }
        self.holds.fetch_add(1, Ordering::Relaxed);
        // As in `Self::hold`: the hold is counted before the word is read.
        fence(Ordering::SeqCst);
        match self.row.resolve_word(word) {
            Some(link) => Some(RowHold {
                holds: &self.holds,
                link,
            }),
            None => {
                self.holds.fetch_sub(1, Ordering::Release);
                None
            }
        }
    }

    /// Drop the retired link the place owes, once no resolve holds it: `true` when the place owes
    /// none from here on (paid now, or owing nothing), `false` while a hold is out, which the
    /// caller asks again once the holds it waits for were let go of.
    ///
    /// # Safety
    ///
    /// The caller is the row's one placer: no other reclaim, placement or retire of this row runs
    /// while this does.
    pub unsafe fn reclaim(&self) -> bool {
        if !self.row.is_owed() {
            return true;
        }
        // The retire's word was written before the count is read (see `Self::hold`).
        fence(Ordering::SeqCst);
        if self.holds.load(Ordering::Acquire) != 0 {
            return false;
        }
        // SAFETY: no hold is out, and a resolve that takes one from here on reads the retired
        // word and lends nothing; the caller is the only one to drop or place.
        unsafe { self.row.drop_retired() }
    }
}

/// A resolve's hold of a [`HeldRow`]: the link, lent while the hold is kept, and the hold let go
/// of when this is dropped.
pub struct RowHold<'a, E, W: WordCell> {
    holds: &'a W,
    link: &'a E,
}

impl<E, W: WordCell> core::ops::Deref for RowHold<'_, E, W> {
    type Target = E;

    #[inline]
    fn deref(&self) -> &E {
        self.link
    }
}

impl<E, W: WordCell> Drop for RowHold<'_, E, W> {
    fn drop(&mut self) {
        self.holds.fetch_sub(1, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::Cell;
    #[cfg(target_has_atomic = "64")]
    use core::sync::atomic::AtomicU64;

    /// A link that counts its drops.
    #[derive(Debug)]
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

    /// A placed link is resolved by its handle; once it is retired the same handle resolves to
    /// nothing, and so does a handle of the next link's row taken before it.
    #[test]
    fn a_stale_handle_resolves_to_nothing() {
        let drops = Cell::new(0);
        let row: RowLink<Counted<'_>, Cell<u64>> = RowLink::empty();
        let first = row
            .place(counted(1, &drops))
            .expect("an empty row takes a link");
        assert_eq!(row.resolve(&first).map(|link| link.name), Some(1));
        // SAFETY: the row lies where it lay for the whole test.
        assert_eq!(unsafe { first.resolve() }.map(|link| link.name), Some(1));

        assert!(row.retire());
        assert!(row.resolve(&first).is_none());
        // SAFETY: as above.
        assert!(unsafe { first.resolve() }.is_none());
        assert!(
            !row.retire(),
            "a place holding no live link retires nothing"
        );

        // SAFETY: no borrow of the row's link is alive.
        assert!(unsafe { row.drop_retired() });
        let second = row
            .place(counted(2, &drops))
            .expect("a paid row takes the next");
        assert!(
            row.resolve(&first).is_none(),
            "the old generation names nothing"
        );
        assert_eq!(row.resolve(&second).map(|link| link.name), Some(2));
        assert_ne!(first, second);

        let other: RowLink<Counted<'_>, Cell<u64>> = RowLink::empty();
        assert!(other.resolve(&second).is_none(), "a handle of another row");
        assert!(second.of(&row) && !second.of(&other));
    }

    /// A retired link is dropped once, by `drop_retired`, and not by the retire; a second
    /// `drop_retired` and the row's own drop drop nothing more.
    #[test]
    fn a_retired_link_is_dropped_once_by_drop_retired() {
        let drops = Cell::new(0);
        {
            let row: RowLink<Counted<'_>, Cell<u64>> = RowLink::empty();
            // SAFETY: no link was placed, so no borrow of one is alive.
            assert!(
                !unsafe { row.drop_retired() },
                "an empty place owes nothing"
            );
            let link = row
                .place(counted(1, &drops))
                .expect("an empty row takes a link");
            // SAFETY: as above; the place holds a live link, which is not dropped here.
            assert!(!unsafe { row.drop_retired() });
            assert_eq!(drops.get(), 0);
            assert!(row.is_live());

            assert!(row.retire());
            assert!(row.is_owed() && !row.is_live());
            assert_eq!(drops.get(), 0, "the retire leaves the bytes");

            // SAFETY: no borrow of the row's link is alive.
            assert!(unsafe { row.drop_retired() });
            assert_eq!(drops.get(), 1);
            assert!(!row.is_owed() && !row.is_live());
            // SAFETY: as above.
            assert!(!unsafe { row.drop_retired() });
            assert!(row.resolve(&link).is_none());
        }
        assert_eq!(drops.get(), 1, "the row's drop finds nothing to drop");
    }

    /// A place owed a drop refuses the next link and hands it back unplaced; the row's own drop
    /// drops the owed link and a live one alike.
    #[test]
    fn a_place_owed_a_drop_refuses_the_next() {
        let drops = Cell::new(0);
        {
            let row: RowLink<Counted<'_>, Cell<u64>> = RowLink::empty();
            let _first = row
                .place(counted(1, &drops))
                .expect("an empty row takes a link");
            let refused = row
                .place(counted(2, &drops))
                .expect_err("a live place refuses the next");
            assert_eq!(refused.name, 2);
            drop(refused);
            assert_eq!(drops.get(), 1);

            assert!(row.retire());
            let refused = row
                .place(counted(3, &drops))
                .expect_err("an owed place refuses the next");
            assert_eq!(refused.name, 3);
            drop(refused);
            assert_eq!(drops.get(), 2);
            assert!(row.is_owed(), "the refusal leaves the owed link in place");
        }
        assert_eq!(drops.get(), 3, "the row's drop drops the owed link");

        let live_drops = Cell::new(0);
        {
            let row: RowLink<Counted<'_>, Cell<u64>> = RowLink::empty();
            let _live = row
                .place(counted(4, &live_drops))
                .expect("an empty row takes a link");
        }
        assert_eq!(live_drops.get(), 1, "the row's drop drops a live link");
    }

    /// The word of the faces reached from several threads keeps the same rule.
    #[cfg(target_has_atomic = "64")]
    #[test]
    fn a_row_of_an_atomic_word_keeps_the_same_generations() {
        let drops = Cell::new(0);
        let row: RowLink<Counted<'_>, AtomicU64> = RowLink::empty();
        let first = row
            .place(counted(1, &drops))
            .expect("an empty row takes a link");
        assert!(row.retire());
        assert!(row.resolve(&first).is_none());
        // SAFETY: no borrow of the row's link is alive.
        assert!(unsafe { row.drop_retired() });
        let second = row
            .place(counted(2, &drops))
            .expect("a paid row takes the next");
        assert_eq!(row.resolve(&second).map(|link| link.name), Some(2));
        assert_eq!(drops.get(), 1);
    }

    /// A resolve's hold keeps a retired link's bytes until it is let go of: a reclaim made while
    /// a hold is out drops nothing and says so, a resolve made after the retire keeps no hold, and
    /// the reclaim made once the last hold went drops the link, once. Turned red by a reclaim that
    /// drops under a hold, by a hold its drop does not let go of, or by a stale resolve that keeps
    /// one.
    #[test]
    fn a_reclaim_waits_for_every_hold_a_resolve_took() {
        let drops = Cell::new(0);
        let row: HeldRow<Counted<'_>, Cell<u64>> = HeldRow::empty();
        let handle = row
            .row()
            .place(counted(1, &drops))
            .expect("an empty row takes a link");
        let sender = row.hold(&handle).expect("a live link resolves");
        let nested = row
            .hold(&handle)
            .expect("a hold taken inside another waits for nothing");

        assert!(row.row().retire());
        assert!(
            row.hold(&handle).is_none(),
            "a resolve after the retire lends nothing"
        );
        // SAFETY: this test is the row's one placer.
        assert!(!unsafe { row.reclaim() }, "two holds are out");
        assert_eq!(sender.name, 1, "the held link is whole");
        assert_eq!(drops.get(), 0);

        drop(nested);
        // SAFETY: as above.
        assert!(!unsafe { row.reclaim() }, "one hold is out");
        assert_eq!(drops.get(), 0);

        drop(sender);
        // SAFETY: as above.
        assert!(unsafe { row.reclaim() }, "no hold is out");
        assert_eq!(drops.get(), 1);
        // SAFETY: as above.
        assert!(unsafe { row.reclaim() }, "a paid place owes nothing");
        assert_eq!(drops.get(), 1);

        let next = row
            .row()
            .place(counted(2, &drops))
            .expect("a paid row takes the next");
        assert!(
            row.hold(&handle).is_none(),
            "the old generation names nothing"
        );
        assert_eq!(row.hold(&next).map(|link| link.name), Some(2));
    }

    /// A word kept from a placement resolves while its generation is live and to nothing once the
    /// link is retired, keeping no hold either way, and the next placement's word is another.
    /// Turned red by a stale word that resolves, or by a refused resolve that keeps its hold (the
    /// reclaim would then find one out).
    #[test]
    fn a_stale_word_resolves_to_nothing() {
        let drops = Cell::new(0);
        let row: HeldRow<Counted<'_>, Cell<u64>> = HeldRow::empty();
        let first = row
            .row()
            .place_word(counted(1, &drops))
            .expect("an empty row takes a link");
        assert_eq!(row.hold_word(first).map(|link| link.name), Some(1));

        assert!(row.row().retire());
        assert!(row.hold_word(first).is_none(), "a retired generation");
        // SAFETY: this test is the row's one placer.
        assert!(unsafe { row.reclaim() }, "the refused resolve kept no hold");
        assert_eq!(drops.get(), 1);

        let second = row
            .row()
            .place_word(counted(2, &drops))
            .expect("a paid row takes the next");
        assert_ne!(first, second);
        assert!(
            row.hold_word(first).is_none(),
            "the old generation names nothing"
        );
        assert_eq!(row.hold_word(second).map(|link| link.name), Some(2));
        let refused = row
            .row()
            .place_word(counted(3, &drops))
            .expect_err("a live place refuses the next");
        assert_eq!(refused.name, 3);
    }

    /// A word that names no live link resolves to nothing, whatever state the row's word is in:
    /// the empty row's own word, and the word of a link retired and not yet reclaimed. Turned red by
    /// a word resolved by its equality with the row's alone, which lends the bytes of an empty
    /// place.
    #[test]
    fn a_word_of_no_live_link_resolves_to_nothing() {
        let drops = Cell::new(0);
        let row: HeldRow<Counted<'_>, Cell<u64>> = HeldRow::empty();
        assert!(row.hold_word(EMPTY).is_none(), "the empty row's own word");
        let live = row
            .row()
            .place_word(counted(1, &drops))
            .expect("an empty row takes a link");
        assert!(row.row().retire());
        let owed = next_generation(live, OWED);
        assert!(row.hold_word(owed).is_none(), "the retired row's own word");
        // SAFETY: this test is the row's one placer.
        assert!(unsafe { row.reclaim() }, "no hold was kept");
        assert!(
            row.hold_word(next_generation(live, EMPTY)).is_none(),
            "the paid row's own word"
        );
    }

    /// A word names a generation and no address: the row moved after its link was placed still
    /// resolves the word to that link, and holds it until the answer is dropped. Turned red by a
    /// word resolved against the place the row lay in when the link was placed.
    #[test]
    fn a_word_survives_the_row_being_moved_before_the_hold() {
        let drops = Cell::new(0);
        let row: HeldRow<Counted<'_>, Cell<u64>> = HeldRow::empty();
        let word = row
            .row()
            .place_word(counted(1, &drops))
            .expect("an empty row takes a link");
        let moved = [row];
        let held = moved[0]
            .hold_word(word)
            .expect("the moved row holds the word's link");
        assert_eq!(held.name, 1);
        assert!(moved[0].row().retire());
        // SAFETY: this test is the row's one placer.
        assert!(!unsafe { moved[0].reclaim() }, "the hold is out");
        drop(held);
        // SAFETY: as above.
        assert!(unsafe { moved[0].reclaim() });
        assert_eq!(drops.get(), 1);
    }
}
