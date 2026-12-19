// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A reservation: the slots an entity that keeps what a session delivers takes out of the payload
//! arena when it is made (`docs/size/steps/payload-arena.md`, section 3.10), so that a copy it keeps
//! later is laid in a slot of its own and never asks the arena.
//!
//! The reservation is one block of the arena, its span: a head (the slots' count, the bytes each
//! holds, and a word of free bits for each `usize::BITS` slots) and then the slots, each laid out
//! as a block: its head, its room, and past the room the span's address, which its last holder
//! reads to give it back. The entity holds one share of the span and each slot in use one more, so
//! the span goes back to the arena once the entity is gone and the last element it kept is let go.

use core::ptr::NonNull;
use core::sync::atomic::{AtomicUsize, Ordering};

use super::{Block, BlockHead, HEAD, RESERVED};

const WORD: usize = core::mem::size_of::<usize>();

/// Slots one word of free bits stands for.
const BITS: usize = usize::BITS as usize;

/// The words of the span's head before its free bits: the slots' count and the bytes each holds.
const COUNTS: usize = 2;

/// The bytes past a slot's room: the span's address, in a granule of its own, as a block's room
/// word holds whole granules.
const TAIL: usize = wz_heap::tlsf::GRANULE;

/// Where a span's parts lie, read off its head.
struct Layout {
    /// The slots.
    slots: usize,
    /// The most bytes one element laid in a slot holds.
    bytes: usize,
    /// A slot's room: `bytes` in whole granules.
    room: usize,
    /// The bytes from one slot to the next.
    stride: usize,
    /// The bytes from the span's contents to its first slot.
    first: usize,
}

impl Layout {
    /// The layout of `slots` slots of `bytes`; `None` past what an address holds. A constant
    /// function, so the slots a default asks are worked out when the library is compiled
    /// ([`Reservation::slots_within`]).
    const fn of(slots: usize, bytes: usize) -> Option<Self> {
        let Some(room) = bytes.checked_next_multiple_of(wz_heap::tlsf::GRANULE) else {
            return None;
        };
        let Some(stride) = room.checked_add(HEAD + TAIL) else {
            return None;
        };
        let Some(words) = slots.div_ceil(BITS).checked_add(COUNTS) else {
            return None;
        };
        let Some(first) = words.checked_mul(WORD) else {
            return None;
        };
        let Some(first) = first.checked_next_multiple_of(wz_heap::tlsf::GRANULE) else {
            return None;
        };
        Some(Self {
            slots,
            bytes,
            room,
            stride,
            first,
        })
    }

    /// The span's room: its head and its slots.
    const fn span_room(&self) -> Option<usize> {
        match self.slots.checked_mul(self.stride) {
            Some(slots) => slots.checked_add(self.first),
            None => None,
        }
    }

    /// The layout the head of `span` states.
    fn read(span: &Block) -> Self {
        let counts = span.contents().cast::<usize>();
        // SAFETY: the span's head was written when it was reserved and is not written since; the
        // sizes it states were laid out once, so they fit.
        unsafe {
            let (slots, bytes) = (counts.read(), counts.add(1).read());
            Self::of(slots, bytes).unwrap_unchecked()
        }
    }

    /// The free bits of `span`, one word for each `BITS` slots, a slot free where its bit is set.
    fn free<'s>(&self, span: &'s Block) -> &'s [AtomicUsize] {
        // SAFETY: the words follow the counts in the span's head, written when it was reserved,
        // and live as long as a share of the span does.
        unsafe {
            core::slice::from_raw_parts(
                span.contents().cast::<AtomicUsize>().add(COUNTS),
                self.slots.div_ceil(BITS),
            )
        }
    }

    /// The head of slot `index` of `span`.
    fn slot(&self, span: &Block, index: usize) -> NonNull<BlockHead> {
        // SAFETY: `index` is under the slots' count, so the slot lies inside the span.
        unsafe {
            NonNull::new_unchecked(
                span.contents()
                    .add(self.first.wrapping_add(index.wrapping_mul(self.stride)))
                    .cast::<BlockHead>(),
            )
        }
    }
}

/// The slots of an entity, taken out of the arena when the entity was made, one share of their
/// span: its drop gives the span back once no slot is in use.
pub(crate) struct Reservation {
    span: Block,
}

impl Reservation {
    /// `slots` slots, each holding an element of `bytes` at most, taken from the arena all or none:
    /// `None` when the arena has no free block that holds them.
    pub(crate) fn reserve(slots: usize, bytes: usize) -> Option<Self> {
        let layout = Layout::of(slots, bytes)?;
        let span = Block::with_room(layout.span_room()?, 0)?;
        let counts = span.contents().cast::<usize>();
        // SAFETY: a new block of one holder, with room for the head before the first slot; a
        // slot's own head is written when it is filled.
        unsafe {
            counts.write(slots);
            counts.add(1).write(bytes);
            let free = counts.add(COUNTS).cast::<AtomicUsize>();
            for word in 0..slots.div_ceil(BITS) {
                let past = slots.wrapping_sub(word.wrapping_mul(BITS));
                let bits = if past >= BITS {
                    usize::MAX
                } else {
                    (1usize << past).wrapping_sub(1)
                };
                free.add(word).write(AtomicUsize::new(bits));
            }
        }
        Some(Self { span })
    }

    /// The most slots of `bytes` a reservation takes from an arena whose blocks span `area` bytes
    /// while it holds none, at most `most`: what [`Self::reserve`] is answered for there, as the
    /// arena refuses a take only where no free block holds it (`wz_heap::tlsf`). 0 where not one
    /// slot fits.
    pub(crate) const fn slots_within(bytes: usize, area: usize, most: usize) -> usize {
        // A slot takes its stride and the span a few granules more, so the area over a stride is
        // the count's bound, and the walk down from it a step or two.
        let mut slots = match Layout::of(0, bytes) {
            Some(none) => match area.checked_div(none.stride) {
                Some(bound) => bound,
                None => 0,
            },
            None => 0,
        };
        if slots > most {
            slots = most;
        }
        while slots != 0 && !Self::fits(slots, bytes, area) {
            slots = slots.saturating_sub(1);
        }
        slots
    }

    /// Whether the block of `slots` slots of `bytes`, its head among it, is `area` bytes or fewer.
    const fn fits(slots: usize, bytes: usize, area: usize) -> bool {
        let Some(layout) = Layout::of(slots, bytes) else {
            return false;
        };
        match layout.span_room() {
            Some(room) => match room.checked_add(HEAD) {
                Some(block) => block <= area,
                None => false,
            },
            None => false,
        }
    }

    /// A free slot claimed for one element, holding a share of the span; `None` when every slot is
    /// in use.
    pub(crate) fn claim(&self) -> Option<Claim> {
        let layout = Layout::read(&self.span);
        for (word, bits) in layout.free(&self.span).iter().enumerate() {
            let mut free = bits.load(Ordering::Relaxed);
            while free != 0 {
                let bit = free.trailing_zeros() as usize;
                // Acquire: the slot's last holder gave it back with a release.
                match bits.compare_exchange_weak(
                    free,
                    free & !(1 << bit),
                    Ordering::Acquire,
                    Ordering::Relaxed,
                ) {
                    Ok(_) => {
                        let index = word.wrapping_mul(BITS).wrapping_add(bit);
                        let Some(span) = self.span.share() else {
                            free_slot(&self.span, &layout, index);
                            return None;
                        };
                        return Some(Claim {
                            span: Some(span),
                            index,
                            past: false,
                        });
                    }
                    Err(now) => free = now,
                }
            }
        }
        None
    }

    /// The slots not in use now.
    #[cfg(test)]
    pub(crate) fn free_slots(&self) -> usize {
        let layout = Layout::read(&self.span);
        layout
            .free(&self.span)
            .iter()
            .map(|bits| bits.load(Ordering::Relaxed).count_ones() as usize)
            .sum()
    }

    /// The bytes the reservation took from the arena: its span's head and room.
    #[cfg(test)]
    pub(crate) fn span_bytes(&self) -> usize {
        HEAD + self.span.room()
    }
}

/// A slot of a reservation claimed for one element and not yet filled: filled, the slot holds the
/// claim's share of the span; let go unfilled, the slot is free again.
pub(crate) struct Claim {
    /// The claim's share of the span; `None` once the slot is filled.
    span: Option<Block>,
    index: usize,
    /// Whether an element was refused for its bytes, past what a slot holds.
    past: bool,
}

impl Claim {
    /// The claimed slot as a block of `room` bytes, of one holder; `None`, and the claim kept, for
    /// a room past what a slot holds, or a claim filled already.
    pub(super) fn fill(&mut self, room: usize) -> Option<Block> {
        let span = self.span.as_ref()?;
        let layout = Layout::read(span);
        if room > layout.bytes {
            self.past = true;
            return None;
        }
        let head = layout.slot(span, self.index);
        // SAFETY: the claimed slot is this claim's alone; its room and the span's address past it
        // lie inside the span.
        unsafe {
            core::ptr::addr_of_mut!((*head.as_ptr()).refs).write(AtomicUsize::new(1));
            core::ptr::addr_of_mut!((*head.as_ptr()).room)
                .write(AtomicUsize::new(layout.room | RESERVED));
            head.as_ptr()
                .cast::<u8>()
                .add(HEAD.wrapping_add(layout.room))
                .cast::<NonNull<BlockHead>>()
                .write(span.head);
        }
        // The share of the span is the slot's from here on, let go when the slot is.
        core::mem::forget(self.span.take());
        Some(Block { head })
    }

    /// Whether an element was refused this claim for its bytes.
    pub(crate) fn past(&self) -> bool {
        self.past
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        if let Some(span) = self.span.take() {
            free_slot(&span, &Layout::read(&span), self.index);
        }
    }
}

/// Set the free bit of slot `index` of `span`, with a release: what its last holder wrote comes
/// before the next claim's writes.
fn free_slot(span: &Block, layout: &Layout, index: usize) {
    if let Some(bits) = layout.free(span).get(index / BITS) {
        bits.fetch_or(1 << (index % BITS), Ordering::Release);
    }
}

/// Give the slot `slot`, whose last holder has let go, back to its reservation, and let go of the
/// slot's share of the span.
///
/// # Safety
/// `slot` is a filled slot of a reservation, of no holder now, given back once.
pub(super) unsafe fn give_back(slot: &Block) {
    // SAFETY: the caller's: the span's address lies past the slot's room, written when it was
    // filled, and the slot's share of the span is held until here.
    let span = unsafe {
        Block {
            head: slot
                .head
                .as_ptr()
                .cast::<u8>()
                .add(HEAD.wrapping_add(slot.room()))
                .cast::<NonNull<BlockHead>>()
                .read(),
        }
    };
    let layout = Layout::read(&span);
    // A slot lies `first` and a whole number of strides past the span's contents.
    let past_first = (slot.head.as_ptr() as usize)
        .wrapping_sub(span.contents() as usize)
        .wrapping_sub(layout.first);
    if let Some(index) = past_first.checked_div(layout.stride) {
        free_slot(&span, &layout, index);
    }
}

#[cfg(test)]
mod tests {
    use super::super::block_tests::{arena_free_bytes, blocks_of_an_arena};
    use super::super::{ByteBuf, LayIn};
    use super::*;

    /// The bytes `slots` slots of `bytes` take from the arena, as the design states them: the
    /// span's head and its counts and free bits in whole granules, and each slot its head, its
    /// bytes in whole granules and a granule for the span's address.
    fn reserved_bytes(slots: usize, bytes: usize) -> usize {
        let granule = |n: usize| n.next_multiple_of(16);
        HEAD + granule((2 + slots.div_ceil(BITS)) * WORD) + slots * (HEAD + granule(bytes) + 16)
    }

    /// A slot of `slots` filled with `room` bytes.
    fn filled(slots: &Reservation, room: usize) -> Block {
        slots
            .claim()
            .expect("a free slot")
            .fill(room)
            .expect("room in the slot")
    }

    /// A reservation takes its slots from the arena at once, hands them out with nothing more
    /// taken, and gives its span back when the last of it, the reservation or a slot, is let go.
    /// Turned red by a slot taken from the free arena (`Claim::fill`), a span given back while a
    /// slot is in use (`give_back`), or a span bigger than the design states (`Layout::of`).
    #[test]
    fn a_reservation_takes_its_slots_at_once_and_gives_them_back_with_its_last_holder() {
        blocks_of_an_arena(crate::process_pool::built_arena_bytes(), |_| {
            let before = arena_free_bytes();
            let slots = Reservation::reserve(3, 100).expect("room for three slots");
            assert_eq!(slots.span_bytes(), reserved_bytes(3, 100));
            assert_eq!(before - arena_free_bytes(), reserved_bytes(3, 100));
            let reserved = arena_free_bytes();
            let held: Vec<Block> = (0..3).map(|_| filled(&slots, 100)).collect();
            assert!(held
                .iter()
                .all(|slot| slot.is_reserved() && slot.room() >= 100));
            assert!(slots.claim().is_none(), "every slot is in use");
            assert_eq!(arena_free_bytes(), reserved, "the slots take nothing more");
            drop(slots);
            for slot in held {
                assert_eq!(arena_free_bytes(), reserved, "a slot in use holds the span");
                drop(slot);
            }
            assert_eq!(arena_free_bytes(), before);
        });
    }

    /// A slot let go is free for the next claim, and a claim let go unfilled frees its slot too.
    /// Turned red by a slot's bit left clear at its last holder's drop, or at an unfilled claim's.
    #[test]
    fn a_slot_let_go_and_a_claim_left_unfilled_free_their_slot() {
        blocks_of_an_arena(crate::process_pool::built_arena_bytes(), |_| {
            let slots = Reservation::reserve(1, 32).expect("room");
            let first = filled(&slots, 32);
            assert!(slots.claim().is_none());
            drop(first);
            assert_eq!(slots.free_slots(), 1);
            let unfilled = slots.claim().expect("the slot let go");
            assert_eq!(slots.free_slots(), 0);
            drop(unfilled);
            assert_eq!(slots.free_slots(), 1);
            drop(filled(&slots, 1));
        });
    }

    /// A copy past a slot's bytes is refused, the claim recording it and kept, and no block of the
    /// arena is taken in the slot's place. Turned red by a fill that lays past the slot, or a
    /// `Block::laid` that turns to the arena when its claim refuses.
    #[test]
    fn bytes_past_a_slot_are_refused_with_no_block_of_the_arena_in_its_place() {
        blocks_of_an_arena(crate::process_pool::built_arena_bytes(), |_| {
            let slots = Reservation::reserve(1, 4).expect("room");
            let free = arena_free_bytes();
            // SAFETY: the bytes outlive the payloads lent over them.
            let [fits, past] =
                [&b"abcd"[..], b"abcde"].map(|bytes| unsafe { ByteBuf::lent(bytes) });
            let mut starts = [core::ptr::null::<u8>(); 1];
            let mut claim = slots.claim().expect("the slot");
            assert!(Block::laid(&[&past], &mut starts, LayIn::slot(&mut claim)).is_none());
            assert!(claim.past());
            assert_eq!(arena_free_bytes(), free, "nothing taken from the arena");
            let block =
                Block::laid(&[&fits], &mut starts, LayIn::slot(&mut claim)).expect("the slot");
            assert!(block.is_reserved());
            // SAFETY: `laid` wrote the four bytes at `starts[0]`, held by `block`.
            assert_eq!(
                unsafe { core::slice::from_raw_parts(starts[0], 4) },
                b"abcd"
            );
            assert_eq!(arena_free_bytes(), free);
            drop(claim);
            assert_eq!(slots.free_slots(), 0, "the filled slot is the block's");
            drop(block);
            assert_eq!(slots.free_slots(), 1);
        });
    }

    /// A reservation the arena cannot hold is refused and takes nothing. Turned red by a
    /// reservation taken in part, or one past the arena answered.
    #[test]
    fn a_reservation_the_arena_cannot_hold_is_refused_and_takes_nothing() {
        blocks_of_an_arena(crate::process_pool::built_arena_bytes(), |room| {
            let before = arena_free_bytes();
            assert!(Reservation::reserve(room / 32 + 1, 0).is_none());
            assert!(Reservation::reserve(2, room).is_none());
            assert!(Reservation::reserve(usize::MAX / 64, usize::MAX / 64).is_none());
            assert_eq!(arena_free_bytes(), before);
        });
    }

    /// The slots an arena of the build's shape admits while it holds none are reserved, one more
    /// is refused, and a count past `most` is cut to it. Turned red by a count past what the
    /// arena holds (`Reservation::fits`), or one short of it (the walk in `slots_within`).
    #[test]
    fn slots_within_an_arena_are_the_most_it_admits() {
        blocks_of_an_arena(crate::process_pool::built_arena_bytes(), |room| {
            let area = room + HEAD;
            for bytes in [16, 100, 4096] {
                let most = Reservation::slots_within(bytes, area, usize::MAX);
                assert!(most > 0, "the arena holds a slot of {bytes}");
                drop(Reservation::reserve(most, bytes).expect("admitted"));
                assert!(Reservation::reserve(most + 1, bytes).is_none());
                assert_eq!(Reservation::slots_within(bytes, area, 3), most.min(3));
            }
            assert_eq!(Reservation::slots_within(16, HEAD + 16, usize::MAX), 0);
            assert_eq!(Reservation::slots_within(16, 0, usize::MAX), 0);
        });
    }

    /// The area the build states for its arena is the area an arena laid over its bytes has.
    /// Turned red by an area that keeps the allocator's control among the blocks
    /// (`process_pool::area_of`).
    #[test]
    fn the_builds_arena_area_is_the_area_its_arena_lays() {
        blocks_of_an_arena(crate::process_pool::built_arena_bytes(), |room| {
            assert_eq!(room + HEAD, crate::process_pool::BUILT_ARENA_AREA);
        });
    }

    /// Slots past one word of free bits are claimed and freed by the word they lie in. Turned red
    /// by a free bit set past the slots' count, or a slot freed in the wrong word.
    #[test]
    fn slots_past_one_word_of_free_bits_are_claimed_and_freed_in_their_word() {
        blocks_of_an_arena(crate::process_pool::built_arena_bytes(), |_| {
            let count = BITS + 6;
            let slots = Reservation::reserve(count, 16).expect("room");
            assert_eq!(slots.free_slots(), count);
            let mut held: Vec<Block> = (0..count).map(|_| filled(&slots, 16)).collect();
            assert!(slots.claim().is_none(), "no slot past the count");
            drop(held.remove(BITS + 2));
            assert_eq!(slots.free_slots(), 1);
            let again = filled(&slots, 16);
            assert_eq!(slots.free_slots(), 0);
            drop(again);
            drop(held);
            assert_eq!(slots.free_slots(), count);
        });
    }
}
