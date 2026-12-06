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
//! finds the place held tells a look from a send by these marks. A flag read after the put's try
//! would read the state after the try: a look that let go of the place and lowered its flag in
//! between would be met as a send still under way. So the mark is a count, odd while a look holds
//! the place, read before the try and after it: a put that reads it odd, or moved, met a look and
//! tries the place again; one that reads it even and unmoved drops behind a holder that was not
//! looking.
//!
//! A holder that took the place to look and has not begun its look yet is met as a send: the
//! count cannot be raised before the place is held, by a holder that may still wait for it.

use core::cell::Cell;
use core::sync::atomic::{fence, AtomicU32, Ordering};

/// The looks made at one face's link: a count, odd while a look holds the face's send place.
pub(super) struct PlaceLooks(AtomicU32);

/// What a publish read of a face's looks before it tried the face's send place
/// ([`PlaceLooks::seen`]).
#[derive(Clone, Copy)]
pub(super) struct LooksSeen(u32);

/// A look begun at a face's link ([`PlaceLooks::begin`]): the count it raised, which its own end
/// lowers, and no other's.
#[derive(Clone, Copy)]
struct Look(u32);

impl PlaceLooks {
    /// No look made yet.
    pub(super) const fn new() -> Self {
        Self(AtomicU32::new(0))
    }

    /// Begin a look, the caller holding the face's send place. A look whose holder let go of the
    /// place and has not ended it yet is taken over: the count moves on and stays odd, so that end
    /// finds it moved and leaves it to this look.
    fn begin(&self) -> Look {
        let mut now = self.0.load(Ordering::Relaxed);
        loop {
            let raised = if now & 1 == 1 {
                now.wrapping_add(2)
            } else {
                now.wrapping_add(1)
            };
            match self
                .0
                .compare_exchange_weak(now, raised, Ordering::AcqRel, Ordering::Relaxed)
            {
                Ok(_) => return Look(raised),
                Err(moved) => now = moved,
            }
        }
    }

    /// End `look`; nothing where a later look took it over.
    fn end(&self, look: Look) {
        let _ = self.0.compare_exchange(
            look.0,
            look.0.wrapping_add(1),
            Ordering::Release,
            Ordering::Relaxed,
        );
    }

    /// The count as a publish reads it before it tries the face's send place.
    #[inline(always)]
    pub(super) fn seen(&self) -> LooksSeen {
        LooksSeen(self.0.load(Ordering::Acquire))
    }

    /// Whether a publish that read `seen` before its try of the face's send place, and found the
    /// place held, met a look: one holds the place now, or one began or ended since.
    pub(super) fn met_since(&self, seen: LooksSeen) -> bool {
        // The try's read of the place comes before this read of the count.
        fence(Ordering::Acquire);
        let now = self.0.load(Ordering::Relaxed);
        now & 1 == 1 || now != seen.0
    }
}

/// The look of one holder of a face's send place at the face's link: ended before the holder
/// writes, or, where the look owes no write, once the holder let go of the place, as it drops.
pub(super) struct HolderLook<'a> {
    looks: &'a PlaceLooks,
    left: Cell<Option<Look>>,
}

impl<'a> HolderLook<'a> {
    /// The holder of the send place of the face whose looks are `looks`, before it looks.
    pub(super) fn new(looks: &'a PlaceLooks) -> Self {
        Self {
            looks,
            left: Cell::new(None),
        }
    }

    /// Make the look `owed`, which answers whether the holder writes: the look ended before the
    /// write it owes, and left begun where it owes none.
    pub(super) fn look(&self, owed: impl FnOnce() -> bool) -> bool {
        let look = self.looks.begin();
        if owed() {
            self.looks.end(look);
            true
        } else {
            self.left.set(Some(look));
            false
        }
    }
}

impl Drop for HolderLook<'_> {
    fn drop(&mut self) {
        if let Some(look) = self.left.take() {
            self.looks.end(look);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A put that saw the count before its try and finds it there after met no look, and drops
    /// behind the holder; a look that began meanwhile, or holds the place, is met. CONTROL first:
    /// with no look, nothing is met. Turned red by a count read after the try alone (`met_since`
    /// without `now != seen.0`), or by a look that leaves the count even (`begin`'s raise).
    #[test]
    fn a_put_meets_a_look_that_holds_the_place_or_began_since_it_looked() {
        let looks = PlaceLooks::new();
        let before = looks.seen();
        assert!(!looks.met_since(before), "CONTROL: no look was made");
        let holder = HolderLook::new(&looks);
        assert!(!holder.look(|| {
            assert!(looks.met_since(before), "a look began after the put looked");
            assert!(looks.met_since(looks.seen()), "a look holds the place");
            false
        }));
        assert!(
            looks.met_since(looks.seen()),
            "the look holds the place still"
        );
    }

    /// A look that owes nothing stays begun until its holder lets go of the place, and a put that
    /// saw it begun and finds it ended after its try met it, as it met a holder that was looking;
    /// a put that came after meets nothing. Turned red by a look ended as it found nothing owed
    /// (`HolderLook::look`'s arm that keeps it), or by an end that leaves the count where it was
    /// (`end` lowering by subtraction).
    #[test]
    fn a_look_that_owes_nothing_ends_once_its_holder_lets_go_and_is_met_across_its_end() {
        let looks = PlaceLooks::new();
        let holder = HolderLook::new(&looks);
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
        assert!(!looks.met_since(looks.seen()), "no look holds the place");
    }

    /// A look that owes a write ends before the write: a put that saw it during the write and
    /// still finds it so meets a send. CONTROL: the look itself is met. Turned red by a look that
    /// stays begun through its write.
    #[test]
    fn a_look_that_owes_a_write_ends_before_it() {
        let looks = PlaceLooks::new();
        let holder = HolderLook::new(&looks);
        assert!(holder.look(|| {
            assert!(looks.met_since(looks.seen()), "CONTROL: the look is met");
            true
        }));
        let writing = looks.seen();
        assert!(!looks.met_since(writing), "the write is a send");
        drop(holder);
        assert!(!looks.met_since(writing), "nothing was left begun");
    }

    /// A look begun while the last holder's look waits to end, its holder past the place, takes
    /// it over: the last end lowers nothing, and the count is lowered by the later look's end.
    /// CONTROL: the first look is begun. Turned red by a begin that raises an odd count by one (it
    /// would read as no look), or by an end that lowers whatever count it finds.
    #[test]
    fn a_look_that_takes_over_one_not_ended_yet_is_ended_by_its_own_holder_alone() {
        let looks = PlaceLooks::new();
        let first = HolderLook::new(&looks);
        assert!(!first.look(|| false));
        assert!(
            looks.met_since(looks.seen()),
            "CONTROL: the first look is begun"
        );
        let second = HolderLook::new(&looks);
        assert!(!second.look(|| false));
        drop(first);
        assert!(
            looks.met_since(looks.seen()),
            "the second look holds the place"
        );
        drop(second);
        assert!(!looks.met_since(looks.seen()), "both looks ended");
    }

    /// The count wraps and keeps its parity: a look begun at the top of its range is odd and its
    /// end even. Turned red by a raise that saturates.
    #[test]
    fn the_count_wraps_with_its_parity() {
        let looks = PlaceLooks(AtomicU32::new(u32::MAX - 1));
        let before = looks.seen();
        let holder = HolderLook::new(&looks);
        assert!(!holder.look(|| false));
        assert!(looks.met_since(looks.seen()), "the look at the top is odd");
        drop(holder);
        assert!(looks.met_since(before), "the count moved");
        assert!(!looks.met_since(looks.seen()), "and wrapped to even");
    }
}
