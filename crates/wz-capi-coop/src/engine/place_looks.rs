// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The looks the thread that sends a session's keep-alives makes at a face's link with the face's
//! send place held, as a droppable publish that finds the place held reads them
//! (`CoopEngine::behind_held_place`).
//!
//! zenoh-pico's keep-alive task reads whether its transport transmitted with no lock and takes the
//! transmit lock only to write (`vendor/zenoh-pico/src/transport/unicast/lease.c` @
//! `if (!ztu->_common._transmitted) {`), so a put beside that look finds no lock taken. Here the
//! link's state lies behind the face's send place, so the look holds the place, and a put that
//! finds the place held tells a look from a send by these marks. The look is marked from before
//! its holder takes the place to its holder's let go of it, so the place is never held for a look
//! unmarked. A flag read after the put's try would read the state after the try, and a look that
//! ended in between would be met as a send; so the mark is a count of the looks under way and of
//! their moves, read before the try and after it: a put that finds a look under way, or the count
//! moved, met a look and tries the place again; one that finds neither drops behind a holder that
//! was not looking.
//!
//! What the mark costs: a put that finds the place held by a send while a look waits for the place
//! tries again until that send lets go, where pico's put would be dropped behind it, and is sent
//! if it takes the place before the look. A send holds the place for one write, which asks its
//! link for room once and waits for none, so the tries last that write at most.

use core::cell::Cell;
use core::sync::atomic::{fence, AtomicU32, Ordering};

/// What one look adds to the count: one look more under way, and a move.
const BEGUN: u32 = MOVE + 1;
/// What one look's end adds to the count: one look fewer under way, and a move.
const ENDED: u32 = MOVE - 1;
/// The part of the count that moves with each begin and each end.
const MOVE: u32 = 1 << 8;
/// The part of the count that holds the looks under way: far more than the threads that turn one
/// session's keep-alives.
const UNDER_WAY: u32 = MOVE - 1;

/// The looks made at one face's link: how many are under way, in the count's low byte, and how
/// often one began or ended, above it.
pub(super) struct PlaceLooks(AtomicU32);

/// What a publish read of a face's looks before it tried the face's send place
/// ([`PlaceLooks::seen`]).
#[derive(Clone, Copy)]
pub(super) struct LooksSeen(u32);

impl PlaceLooks {
    /// No look made yet.
    pub(super) const fn new() -> Self {
        Self(AtomicU32::new(0))
    }

    /// Begin a look, before the caller takes the face's send place to make it.
    fn begin(&self) {
        let before = self.0.fetch_add(BEGUN, Ordering::Relaxed);
        debug_assert!(
            before & UNDER_WAY < UNDER_WAY,
            "a face's looks under way fit the count"
        );
        // Before the take of the place: a publish whose try finds the place taken reads the look.
        fence(Ordering::Release);
    }

    /// End a look begun ([`Self::begin`]).
    fn end(&self) {
        self.0.fetch_add(ENDED, Ordering::Release);
    }

    /// The count as a publish reads it before it tries the face's send place.
    #[inline(always)]
    pub(super) fn seen(&self) -> LooksSeen {
        LooksSeen(self.0.load(Ordering::Acquire))
    }

    /// Whether a publish that read `seen` before its try of the face's send place, and found the
    /// place held, met a look: one is under way now, or one began or ended since.
    pub(super) fn met_since(&self, seen: LooksSeen) -> bool {
        // The try's read of the place comes before this read of the count.
        fence(Ordering::Acquire);
        let now = self.0.load(Ordering::Relaxed);
        now & UNDER_WAY != 0 || now != seen.0
    }
}

/// The look of one holder of a face's send place at the face's link, begun before the holder
/// takes the place, so the place is never held for the look unmarked: ended before the holder
/// writes, or, where the look owes no write, once the holder let go of the place, as it drops.
pub(super) struct HolderLook<'a> {
    looks: &'a PlaceLooks,
    begun: Cell<bool>,
}

impl<'a> HolderLook<'a> {
    /// The holder of the send place of the face whose looks are `looks`, before it takes the
    /// place: a look begun where `looks_first`, the holder's message looking at the link before
    /// it writes (`SendTo::looks_first`), and none otherwise.
    pub(super) fn new(looks: &'a PlaceLooks, looks_first: bool) -> Self {
        if looks_first {
            looks.begin();
        }
        Self {
            looks,
            begun: Cell::new(looks_first),
        }
    }

    /// Whether the look is under way.
    #[cfg(all(test, feature = "std"))]
    pub(super) fn begun(&self) -> bool {
        self.begun.get()
    }

    /// Make the look `owed`, which answers whether the holder writes: the look ended before the
    /// write it owes, and left under way where it owes none.
    pub(super) fn look(&self, owed: impl FnOnce() -> bool) -> bool {
        let owes = owed();
        if owes {
            self.end();
        }
        owes
    }

    /// End the look, where it is under way.
    fn end(&self) {
        if self.begun.replace(false) {
            self.looks.end();
        }
    }
}

impl Drop for HolderLook<'_> {
    fn drop(&mut self) {
        self.end();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A look is marked from before its holder takes the place: a put that saw the count before
    /// the look began and finds the place held meets it, and so does one that saw it under way.
    /// CONTROL first: with no look, nothing is met. Turned red by a count read after the try alone
    /// (`met_since` without `now != seen.0`), or by a holder that begins its look only as it
    /// looks (`HolderLook::new` beginning nothing).
    #[test]
    fn a_put_meets_a_look_from_before_its_holder_takes_the_place() {
        let looks = PlaceLooks::new();
        let before = looks.seen();
        assert!(!looks.met_since(before), "CONTROL: no look was made");
        let holder = HolderLook::new(&looks, true);
        assert!(
            looks.met_since(before),
            "the look began after the put looked"
        );
        assert!(looks.met_since(looks.seen()), "the look is under way");
        assert!(!holder.look(|| false), "the look owes nothing");
        assert!(
            looks.met_since(looks.seen()),
            "the place is held for the look still"
        );
    }

    /// A look that owes nothing stays under way until its holder lets go of the place, and a put
    /// that saw it under way and finds it ended after its try met it; a put that came after meets
    /// nothing. Turned red by a look ended as it found nothing owed (`HolderLook::look`), or by
    /// an end that leaves the count where it was.
    #[test]
    fn a_look_that_owes_nothing_ends_once_its_holder_lets_go_and_is_met_across_its_end() {
        let looks = PlaceLooks::new();
        let holder = HolderLook::new(&looks, true);
        assert!(!holder.look(|| false), "CONTROL: the look owes no write");
        let during = looks.seen();
        assert!(
            looks.met_since(during),
            "the place is still held for the look"
        );
        drop(holder);
        assert!(
            looks.met_since(during),
            "the look ended after the put looked"
        );
        assert!(!looks.met_since(looks.seen()), "no look is under way");
    }

    /// A look that owes a write ends before the write: a put that saw the count during the write
    /// and still finds it so meets a send. CONTROL: the look itself is met. Turned red by a look
    /// that stays under way through its write.
    #[test]
    fn a_look_that_owes_a_write_ends_before_it() {
        let looks = PlaceLooks::new();
        let holder = HolderLook::new(&looks, true);
        assert!(holder.look(|| {
            assert!(looks.met_since(looks.seen()), "CONTROL: the look is met");
            true
        }));
        let writing = looks.seen();
        assert!(!looks.met_since(writing), "the write is a send");
        drop(holder);
        assert!(!looks.met_since(writing), "nothing was left under way");
    }

    /// A holder whose message writes without looking marks nothing: a put that finds the place
    /// held by it meets a send. CONTROL: one that looks first is met. Turned red by a mark made for
    /// every holder of the place.
    #[test]
    fn a_holder_that_does_not_look_first_marks_nothing() {
        let looks = PlaceLooks::new();
        drop(HolderLook::new(&looks, true));
        let before = looks.seen();
        let holder = HolderLook::new(&looks, false);
        assert!(holder.look(|| true));
        assert!(!looks.met_since(before), "a send that did not look");
        drop(holder);
        let looking = HolderLook::new(&looks, true);
        assert!(looks.met_since(before), "CONTROL: a look is met");
        drop(looking);
    }

    /// Two looks under way at once, each holder waiting for or holding the place, keep the count
    /// marked until both end, whichever ends first. CONTROL: the first look is under way. Turned
    /// red by a count that marks one look at most (an end that clears every look).
    #[test]
    fn two_looks_under_way_keep_the_mark_until_both_end() {
        let looks = PlaceLooks::new();
        let first = HolderLook::new(&looks, true);
        assert!(
            looks.met_since(looks.seen()),
            "CONTROL: the first look is under way"
        );
        let second = HolderLook::new(&looks, true);
        drop(first);
        assert!(
            looks.met_since(looks.seen()),
            "the second look is under way"
        );
        drop(second);
        assert!(!looks.met_since(looks.seen()), "both looks ended");
    }

    /// The count wraps and keeps the looks under way apart from its moves. Turned red by a begin
    /// or an end that saturates.
    #[test]
    fn the_count_wraps_apart_from_the_looks_under_way() {
        let looks = PlaceLooks(AtomicU32::new(u32::MAX - UNDER_WAY));
        let before = looks.seen();
        let holder = HolderLook::new(&looks, true);
        assert!(
            looks.met_since(looks.seen()),
            "the look at the top is under way"
        );
        drop(holder);
        assert!(looks.met_since(before), "the count moved");
        assert!(
            !looks.met_since(looks.seen()),
            "and wrapped with no look under way"
        );
    }
}
