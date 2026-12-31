// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The narrow request ids an answer may still come under though their query is over
//! ([`Abandoned`]).
//!
//! A query that ends by its deadline or its cancel leaves the links it was asked of owing their
//! Finals, and nothing on the wire takes the request back: what a peer sends before its Final
//! carries the request's id. An id a row's word makes names no later get for as many gets as the
//! rows and their generations tell apart; one of eight or sixteen bits
//! ([`NarrowRequests`](crate::wire_id::NarrowRequests)) would name one within a program's life, and
//! the answer to the old query would be taken for the new one's. So such an id is given to no query
//! until each link it was asked of sent its Final for it, or ended.
//!
//! What is kept is a count a link and an id, of eight bits, taken from the room the session's key
//! arena has beside its keys ([`KeyMaker::apart`]) as the first query is asked under a narrow id:
//! nothing in a session whose links all agreed on wide ids, and no page before a query of it is
//! abandoned. An id past eight bits is counted with the others of its high byte, which keeps all of
//! them back until the last of their Finals came. A session with no such room for them asks no query under
//! a narrow id. One whose keys lie in its rows, as a build with no far blocks keeps them, has nowhere
//! to count, and gives an id again once its round came.

use core::ptr::NonNull;

use crate::bounded::{KeyMaker, Storage};
use crate::get_legs::{bit_set, LegColumn};
use crate::wire_id::RequestId;

/// Whether an arena of the build may have the room the counts lie in.
#[cfg(feature = "storage-profile")]
const COUNTS: bool = crate::key_arena::KEEPS_APART;
#[cfg(not(feature = "storage-profile"))]
const COUNTS: bool = false;

/// The counts of one link's place.
type LinkCounts = [u8; 256];

/// Which of a link's counts holds the request id `id`: its own in the first 256, and one for each
/// 256 after them. 0, which no id a query is asked under has, for one past sixteen bits.
fn count_of(id: RequestId) -> usize {
    match u16::try_from(id).map(u16::to_be_bytes) {
        Ok([0, low]) => usize::from(low),
        Ok([high, _]) => usize::from(high),
        Err(_) => 0,
    }
}

/// How many queries that are over each link still owes a Final, by the narrow id each was asked
/// under. Zero bytes, and `Default`, are a session that asked no query under one.
#[derive(Default)]
pub(super) struct Abandoned {
    /// In a build that may have the room.
    room: [Room; COUNTS as usize],
}

/// Where the counts lie, `None` until they are laid: a bit for each place of a link whose counts
/// were begun, then the counts of each place. The counts of a place whose bit is clear are not
/// read, and were never written.
#[derive(Default)]
struct Room(Option<NonNull<u8>>);

// SAFETY: the room is the tables' alone, as their rows are, reached by whoever holds them.
unsafe impl Send for Room {}
// SAFETY: as for `Send`: written under an exclusive hold of the tables alone.
unsafe impl Sync for Room {}

impl Abandoned {
    /// Have room for the counts of `links` places of a link in what `keys` keep beside the keys:
    /// whether a query may be asked under a narrow id. `true` with none laid where the keys lie
    /// in no arena.
    pub(super) fn lay<P: Storage>(&mut self, keys: &P::Keys, links: usize) -> bool {
        let Some(Room(room)) = self.room.first_mut() else {
            return true;
        };
        if room.is_some() || !keys.lends_rows() {
            return true;
        }
        *room = lay_for::<P>(keys, links);
        room.is_some()
    }

    /// The query asked under `id` is over, and each link `owed` says owes it a Final still, of the
    /// first `links` places, may answer under it, but for those whose bit `unasked` sets: the
    /// request never went out there. A count at its end stays there until its link ends, as how
    /// many Finals would end it is not known then.
    #[cold]
    #[inline(never)]
    pub(super) fn count(&mut self, links: usize, id: u16, owed: &impl LegColumn, unasked: &[u64]) {
        let mut from = 0;
        while let Some(at) = owed.next_link(from).filter(|at| *at < links) {
            from = at.saturating_add(1);
            if !bit_set(unasked, at) {
                self.owes(links, id, at);
            }
        }
    }

    /// The link at place `at` may answer under `id` once the query asked under it is over.
    pub(super) fn owes(&mut self, links: usize, id: u16, at: usize) {
        let counts = self.begun(links, at, true);
        if let Some(count) = counts.and_then(|c| c.get_mut(count_of(id.into()))) {
            *count = count.saturating_add(1);
        }
    }

    /// The link at place `at` owes the query that was asked under `id` no Final more: it came, or
    /// the request never went out there. Nothing for an id that link owes none under.
    #[cold]
    #[inline(never)]
    pub(super) fn answered(&mut self, links: usize, id: RequestId, at: usize) {
        let counts = self.begun(links, at, false);
        if let Some(count) = counts.and_then(|c| c.get_mut(count_of(id))) {
            if *count < u8::MAX {
                *count = count.saturating_sub(1);
            }
        }
    }

    /// The link at place `at` ended, and answers nothing more.
    pub(super) fn link_ended(&mut self, links: usize, at: usize) {
        if let Some((begun, bit)) = self.mark(links, at) {
            // SAFETY: a byte of the marks (`Self::mark`), reached under an exclusive hold.
            unsafe { begun.write(begun.read() & !bit) };
        }
    }

    /// Whether an answer may still come under `id` to a query that is over.
    pub(super) fn holds(&self, links: usize, id: RequestId) -> bool {
        let of = count_of(id);
        (0..links).any(|at| {
            self.counts_at(links, at)
                // SAFETY: counts that were begun, read under a hold of the tables.
                .is_some_and(|counts| unsafe { counts.as_ref() }.get(of).is_some_and(|n| *n > 0))
        })
    }

    /// The counts of place `at`, those of a place that has none yet begun now where `begin` says.
    fn begun(&mut self, links: usize, at: usize, begin: bool) -> Option<&mut LinkCounts> {
        let (mark, bit) = self.mark(links, at)?;
        // SAFETY: `mark` answers for a place of the room laid for `links` places, reached under an
        // exclusive hold; its counts are written whole before they are first read.
        unsafe {
            let mut counts = self.place(links, at)?;
            if mark.read() & bit == 0 {
                if !begin {
                    return None;
                }
                counts.write([0; 256]);
                mark.write(mark.read() | bit);
            }
            Some(counts.as_mut())
        }
    }

    /// The counts of place `at` where they were begun.
    fn counts_at(&self, links: usize, at: usize) -> Option<NonNull<LinkCounts>> {
        let (mark, bit) = self.mark(links, at)?;
        // SAFETY: a byte of the marks, which were written as the room was laid.
        (unsafe { mark.read() } & bit != 0)
            .then(|| self.place(links, at))
            .flatten()
    }

    /// The byte that marks whether the counts of place `at` were begun, and its bit there: `None`
    /// for a place past `links`, or with no room laid.
    fn mark(&self, links: usize, at: usize) -> Option<(NonNull<u8>, u8)> {
        let Room(room) = self.room.first()?;
        let room = room.filter(|_| at < links)?;
        let bit = 1u8.checked_shl((at & 7) as u32)?;
        // SAFETY: a byte of the marks of a room laid for `links` places (`lay_for`).
        Some((unsafe { room.add(at >> 3) }, bit))
    }

    /// Where the counts of place `at` lie, of a room laid for `links` places: `None` as
    /// [`Self::mark`] answers it.
    fn place(&self, links: usize, at: usize) -> Option<NonNull<LinkCounts>> {
        let Room(room) = self.room.first()?;
        let room = room.filter(|_| at < links)?;
        let into = at
            .checked_mul(core::mem::size_of::<LinkCounts>())?
            .checked_add(links.div_ceil(8))?;
        // SAFETY: the counts of a place of a room laid for `links` of them (`lay_for`).
        Some(unsafe { room.add(into) }.cast())
    }
}

/// Room for the marks and the counts of `links` places in what `keys` keep beside the keys, the
/// marks clear; `None` where the arena has none to spare. It is the session's until its arena goes.
#[cold]
#[inline(never)]
fn lay_for<P: Storage>(keys: &P::Keys, links: usize) -> Option<NonNull<u8>> {
    #[cfg(feature = "storage-profile")]
    {
        let marks = links.div_ceil(8);
        let bytes = links
            .checked_mul(core::mem::size_of::<LinkCounts>())?
            .checked_add(marks)?;
        let room = keys.apart(bytes)?;
        // SAFETY: the first bytes of the room, which is this caller's alone.
        unsafe { room.write_bytes(0, marks) };
        Some(room)
    }
    #[cfg(not(feature = "storage-profile"))]
    {
        let _ = (keys, links);
        None
    }
}

#[cfg(all(test, feature = "storage-profile"))]
mod tests {
    use super::*;
    use crate::bounded::Region;
    use crate::get_legs::OwedLegs;
    use crate::key_arena::{KeyArena, LentKeys};
    use crate::limits::SessionLimits;
    use std::alloc::Layout;

    /// Links past the first byte of the marks.
    const LINKS: usize = 10;
    /// A key arena past its near blocks, which has room beside its keys.
    const ROOMY: usize = 1 << 15;

    /// A key arena of `BYTES` bytes of blocks, given back as this goes.
    struct Keys<const BYTES: usize> {
        lent: LentKeys,
        at: NonNull<KeyArena<BYTES>>,
    }

    impl<const BYTES: usize> Keys<BYTES> {
        fn new() -> Self {
            let longest = SessionLimits::defaults().max_keyexpr_bytes_held();
            // SAFETY: the layout is of a type of some bytes; the arena is zero bytes, as one not
            // yet opened is, and is reached by the space alone until it is given back.
            unsafe {
                let at = std::alloc::alloc_zeroed(Layout::new::<KeyArena<BYTES>>());
                let at = NonNull::new(at.cast()).expect("the test allocator answers");
                Self {
                    lent: LentKeys::from(KeyArena::space_at(at, BYTES, longest)),
                    at,
                }
            }
        }
    }

    impl<const BYTES: usize> Drop for Keys<BYTES> {
        fn drop(&mut self) {
            // SAFETY: allocated by `new` of this layout; the tests declare what counts in the arena
            // after it, so nothing reads it past here.
            unsafe {
                std::alloc::dealloc(self.at.as_ptr().cast(), Layout::new::<KeyArena<BYTES>>())
            };
        }
    }

    /// The counts of `links` places, laid in `keys`.
    fn laid(keys: &Keys<ROOMY>, links: usize) -> Abandoned {
        let mut abandoned = Abandoned::default();
        assert!(abandoned.lay::<Region>(&keys.lent, links), "room for them");
        abandoned
    }

    /// A Final owed by each place whose bit `links` sets.
    fn owed(links: u64) -> OwedLegs<1, 0> {
        let mut legs = OwedLegs::NONE;
        legs.owe_links(&[links]);
        legs
    }

    /// An id is held until every link its query was asked of sent its Final, one of them past the
    /// marks' first byte; a link never asked gives nothing back, and a place past the links keeps
    /// nothing. Turned red by a mark or a count read at another place's, or by a count that a Final
    /// of a link that owes none lowers.
    #[test]
    fn an_id_is_held_until_each_link_that_owes_its_final_sent_it() {
        let keys = Keys::new();
        let mut abandoned = laid(&keys, LINKS);
        assert!(!abandoned.holds(LINKS, 7), "CONTROL: none is over yet");
        abandoned.count(LINKS, 7, &owed(1 << 1 | 1 << 9 | 1 << LINKS), &[]);
        assert!(!abandoned.holds(LINKS, 8), "CONTROL: another id");
        for (at, held) in [(2, true), (1, true), (1, true), (9, false)] {
            abandoned.answered(LINKS, 7, at);
            assert_eq!(abandoned.holds(LINKS, 7), held, "the Final of place {at}");
        }
    }

    /// A link whose room the query waited for was not asked, and may answer nothing under its id,
    /// beside one that was. Turned red by a count that takes such a link for one that owes its Final.
    #[test]
    fn a_link_the_query_waited_for_the_room_of_holds_no_id_of_it() {
        let keys = Keys::new();
        let mut abandoned = laid(&keys, LINKS);
        abandoned.count(LINKS, 7, &owed(1 << 1 | 1 << 9), &[1 << 1]);
        assert!(abandoned.holds(LINKS, 7), "CONTROL: the one asked owes it");
        abandoned.answered(LINKS, 7, 9);
        assert!(!abandoned.holds(LINKS, 7), "the other was not asked");
        abandoned.count(LINKS, 8, &owed(1 << 1), &[1 << 1]);
        assert!(!abandoned.holds(LINKS, 8), "no link was asked");
    }

    /// A link that ended owes nothing more, the others what they owed; the next to stand at its
    /// place begins with no count of it. Turned red by an end that leaves the place's mark, or by
    /// counts begun again as the last link left them.
    #[test]
    fn a_links_end_lets_go_of_its_ids_and_of_no_other_links() {
        let keys = Keys::new();
        let mut abandoned = laid(&keys, LINKS);
        abandoned.count(LINKS, 7, &owed(1 << 1 | 1 << 9), &[]);
        abandoned.link_ended(LINKS, 1);
        assert!(abandoned.holds(LINKS, 7), "the other owes its Final");
        abandoned.answered(LINKS, 7, 9);
        assert!(!abandoned.holds(LINKS, 7));
        abandoned.count(LINKS, 8, &owed(1 << 1), &[]);
        assert!(abandoned.holds(LINKS, 8));
        assert!(!abandoned.holds(LINKS, 7), "of the link that ended");
    }

    /// An id past eight bits is held with the others of its high byte, and one past sixteen never. A
    /// count at its end is lowered by no Final, and goes with its link. Turned red by an id counted
    /// at another high byte's, or by a full count that a Final lowers.
    #[test]
    fn an_id_past_a_byte_is_held_by_its_high_one_and_a_full_count_until_its_link_ends() {
        let keys = Keys::new();
        let mut abandoned = laid(&keys, 1);
        abandoned.count(1, 0x0203, &owed(1), &[]);
        assert!(abandoned.holds(1, 0x02ff) && !abandoned.holds(1, 0x0303));
        assert!(!abandoned.holds(1, 0x0002_0000));
        abandoned.answered(1, 0x0203, 0);
        assert!(!abandoned.holds(1, 0x0203));
        for _ in 0..300 {
            abandoned.count(1, 7, &owed(1), &[]);
        }
        for _ in 0..300 {
            abandoned.answered(1, 7, 0);
        }
        assert!(abandoned.holds(1, 7), "how many are owed is not known");
        abandoned.link_ended(1, 0);
        assert!(!abandoned.holds(1, 7));
    }

    /// An arena with no room beside its keys lays none, which refuses the query; keys that lie in no
    /// arena ask none, and nothing is counted. Turned red by a query asked under a narrow id that
    /// nothing can hold back, or by a count written where none was laid.
    #[test]
    fn an_arena_with_no_room_refuses_and_keys_in_none_count_nothing() {
        let near = Keys::<2048>::new();
        let mut abandoned = Abandoned::default();
        assert!(!abandoned.lay::<Region>(&near.lent, LINKS));
        let mut abandoned_nowhere = Abandoned::default();
        assert!(abandoned_nowhere.lay::<Region>(&LentKeys::default(), LINKS));
        for counts in [&mut abandoned, &mut abandoned_nowhere] {
            counts.count(LINKS, 7, &owed(1 << 1), &[]);
            counts.answered(LINKS, 7, 1);
            counts.link_ended(LINKS, 1);
            assert!(!counts.holds(LINKS, 7));
        }
    }
}
