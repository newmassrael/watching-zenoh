// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The session's image: the one block an open takes ([`take`], [`take_with_arena`]), holding at
//! its start the count its holders keep it by, then the session's state, zero in every byte as
//! taken (`ZeroEmpty`), then the place its engine is written in; where the build fixes the
//! session's shape, the arena of what the open sizes at run time follows on a span's alignment,
//! and after it the rows of what the build sizes beside the state (the application's half's, whose
//! bytes are a constant of its callback set) and the blocks of the session's keys. An open writes
//! none of those, so what it writes lies together at the block's start. A size the build knows lies in the image's own layout; the
//! arena's plan holds only what the open's config sizes.
//!
//! One body reserves every image (`reserve_block`) and one gives it back (`give`), over a size
//! and an alignment, so each shape of image adds a typed shell and no copy of either: the pattern
//! of `alloc::raw_vec`'s non-generic `finish_grow`. The block goes back once, after its last
//! holder: the state's owner ([`ImageState`]), the arena ([`ImageTail`]) and the engine (its
//! `SharedClaim`, then its `Shared`) each hold a count, so none of them needs to be let go of
//! in an order the others know.

use core::alloc::Layout;
use core::mem::MaybeUninit;
use core::ptr::{addr_of_mut, NonNull};

#[cfg(wz_rows_late)]
use wz_capi_port::PlacesLate;
#[cfg(all(wz_rows_late, any(wz_links_lent, wz_replies_by_link)))]
use wz_heap::late_commit::SharedRef;
#[cfg(wz_rows_late)]
use wz_heap::late_commit::{
    commit_span, CommitDoor, LateBlock, LateRef, LateRows, OpenCommit, SharedRows, PAGE,
};
use wz_own::RetiresFirst;
use wz_runtime_coop::kept::{Kept, KeptHold, SharedClaim, SharedPlace};
use wz_session_core::bounded::Arena;
use wz_session_core::bounded::{ZeroEmpty, ARENA_ALIGN};
#[cfg(wz_rows_late)]
use wz_session_core::{cache_arena::CacheLate, held_place::TableLate};

#[cfg(wz_rows_late)]
use crate::arena::PlacesWait;
use crate::arena::{AnyMemory, ArenaRefused};
use crate::open_ahead::AheadRef;

/// The count an image is kept by and what its last holder gives back: the block's first bytes, the
/// count first, so a pointer to the count is a pointer to the block.
#[repr(C)]
struct ImageKept {
    kept: Kept,
    layout: Layout,
    memory: AnyMemory,
    /// The accounts of the block's pages where its memory commits them in parts; none for a block
    /// committed whole.
    #[cfg(wz_rows_late)]
    late: Option<LateParts>,
}

/// The pages of a block that wait: those of the rows its owner walks, those of the slots of the
/// arena its peers' pools take, those of its links' receive buffers, and those of its links' stores of
/// unsent replies, the ABI's tables of places and the memory of the session's caches, each part by an
/// account of its own.
#[cfg(wz_rows_late)]
struct LateParts {
    rows: LateBlock,
    pools: LateBlock,
    /// How far the column of slots that lie down from its end is committed, and how far the one
    /// whose slots lie up from its start, by the account beside them.
    column: LateRows,
    apart: LateRows,
    /// How far the links' receive buffers are committed, which the threads that read links claim with
    /// no lock of the session's.
    receive: SharedRows,
    places: LateBlock,
    /// How far the places' stores of unsent replies are committed, which any thread that lays a put
    /// commits more of: a count of its own, in no account beside it, as the receive buffers' is.
    #[cfg(wz_replies_by_link)]
    replies: SharedRows,
    /// How far the ABI's tables of places and the caches' memory are committed, by the account
    /// beside them.
    placed: PlacesLate,
}

/// What an open leaves waiting of the block it takes: the rows after its arena, which their owner
/// walks, and the slots, the receive buffers, the stores of unsent replies, the ABI's tables of places
/// and the caches' memory of the arena its plan names, if any wait.
#[cfg(wz_rows_late)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct TailWaits {
    /// The slots that lie up from the span's place, under those of `pools`.
    pub(crate) apart: Option<WaitingSlots>,
    /// The slots that lie down from the span's place.
    pub(crate) pools: Option<WaitingSlots>,
    /// The links' receive buffers, up from the span's place, past the slots of both.
    pub(crate) receive: Option<WaitingSlots>,
    /// The links' stores of unsent replies, past those buffers.
    #[cfg(wz_replies_by_link)]
    pub(crate) replies: Option<WaitingSlots>,
    /// The ABI's tables of places and the caches' memory, past those stores.
    pub(crate) places: PlacesWait,
}

/// The memory of a session's caches: `bytes` of an arena from `at` bytes into it, past everything else
/// of it that waits, the first `kept` committed as the block is taken.
#[cfg(wz_rows_late)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CacheSpan {
    pub(crate) at: usize,
    pub(crate) bytes: usize,
    pub(crate) kept: usize,
}

/// Slots of an arena whose lowest byte is `at` bytes into it, `stride` bytes each and `room` of them,
/// the first `kept` lent committed as the block is taken. `at` is the lowest byte whichever end the
/// slots are lent from, so every reader of where the runs lie reads one thing.
#[cfg(wz_rows_late)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WaitingSlots {
    pub(crate) at: usize,
    pub(crate) stride: usize,
    pub(crate) room: usize,
    pub(crate) kept: usize,
}

#[cfg(wz_rows_late)]
impl WaitingSlots {
    /// The byte past the last slot, where slots lent from the last down start.
    pub(crate) const fn end(&self) -> usize {
        self.at
            .saturating_add(self.stride.saturating_mul(self.room))
    }

    /// The first byte of `run`, past every byte there is where none waits, so the least of several
    /// is the first of those that do.
    // Not of the runs themselves in an array: a walk of them copies it whole.
    fn first(run: Option<Self>) -> usize {
        run.map_or(usize::MAX, |run| run.at)
    }
}

/// [`TailWaits`] of an arena of so many bytes: where the rows its owner commits itself start.
#[cfg(wz_rows_late)]
#[derive(Clone, Copy, PartialEq, Eq)]
struct BlockWaits {
    rows_at: usize,
    tail: TailWaits,
}

#[cfg(wz_rows_late)]
impl BlockWaits {
    /// Those of an arena of `bytes`; none where nothing waits.
    fn of(waits: Option<TailWaits>, bytes: usize) -> Option<Self> {
        waits.map(|tail| Self {
            rows_at: bytes,
            tail,
        })
    }

    /// Commit the block at `base`, whose arena starts `at` bytes into it, up to its rows but for
    /// the slots, the receive buffers, the stores of unsent replies, the tables of places and the
    /// caches' memory that wait, through `door`, and write the accounts of what does in the block's head, zero until then: `false` when
    /// the memory has no page to give.
    ///
    /// # Safety
    /// `base` is a block the memory of `door` reserved whole and committed nothing of, as long as its
    /// head's kept part, the arena and the rows in it, reached by nothing else during the call and
    /// standing for as long as what its accounts name is held.
    unsafe fn commit(self, door: CommitDoor, base: NonNull<u8>, at: usize) -> bool {
        let rows_at = at.saturating_add(self.rows_at);
        #[cfg(wz_replies_by_link)]
        let replies = self.tail.replies;
        #[cfg(not(wz_replies_by_link))]
        let replies = None::<WaitingSlots>;
        // Where the first of the links' stores and the ABI's places that wait starts, past every slot.
        let places = self.tail.places;
        let first = WaitingSlots::first(replies)
            .min(WaitingSlots::first(places.subscribers))
            .min(WaitingSlots::first(places.publishers))
            .min(places.cache.map_or(usize::MAX, |cache| cache.at));
        // The rows lie past them all, so none that waits leaves the walk to those.
        let places_at = at.saturating_add(first).min(rows_at);
        // The pages under the lowest slot, which the head's is one of.
        let lowest = WaitingSlots::first(self.tail.apart)
            .min(WaitingSlots::first(self.tail.pools))
            .min(WaitingSlots::first(self.tail.receive));
        let under = at
            .saturating_add(lowest)
            .checked_next_multiple_of(PAGE)
            .map_or(places_at, |under| under.min(places_at));
        // SAFETY: the caller's: the bytes lie in the block, the slots under its rows.
        unsafe {
            if !commit_span(door, base, 0, under) {
                return false;
            }
            let late = addr_of_mut!((*base.cast::<ImageKept>().as_ptr()).late);
            late.write(Some(LateParts {
                rows: LateBlock::new(door),
                pools: LateBlock::new(door),
                column: LateRows::WHOLE,
                apart: LateRows::WHOLE,
                receive: SharedRows::whole(door),
                places: LateBlock::new(door),
                #[cfg(wz_replies_by_link)]
                replies: SharedRows::whole(door),
                placed: PlacesLate::WHOLE,
            }));
            // Written just now, and reached past here through the accounts' shared names and this
            // one write of each column.
            let Some(parts) = &mut *late else {
                return false;
            };
            let account = LateRef::new(NonNull::from(&parts.pools));
            let mut walk = OpenCommit::new(base, under, account);
            if let Some(slots) = self.tail.apart {
                let start = at.saturating_add(slots.at);
                let Some(column) = walk.column(start, slots.stride, slots.room, slots.kept) else {
                    return false;
                };
                parts.apart = column;
            }
            if let Some(slots) = self.tail.pools {
                let end = at.saturating_add(slots.end());
                // The pools' slots lie beside one another, a pool a table, so they share the column's count.
                let Some(column) = walk.column_shared(end, slots.stride, slots.room, slots.kept)
                else {
                    return false;
                };
                parts.column = column;
            }
            if let Some(buffers) = self.tail.receive {
                let start = at.saturating_add(buffers.at);
                let Some(column) =
                    walk.column_of_many(start, buffers.stride, buffers.room, buffers.kept)
                else {
                    return false;
                };
                parts.receive = column;
            }
            if !walk.finish(places_at) {
                return false;
            }
            let account = LateRef::new(NonNull::from(&parts.places));
            let mut walk = OpenCommit::new(base, places_at, account);
            #[cfg(wz_replies_by_link)]
            if let Some(stores) = replies {
                let start = at.saturating_add(stores.at);
                let Some(late) =
                    walk.column_of_many(start, stores.stride, stores.room, stores.kept)
                else {
                    return false;
                };
                parts.replies = late;
            }
            if let Some(slots) = places.subscribers {
                let start = at.saturating_add(slots.at);
                let Some(late) = walk.column(start, slots.stride, slots.room, slots.kept) else {
                    return false;
                };
                parts.placed.subscribers = TableLate::of(late);
            }
            if let Some(slots) = places.publishers {
                let end = at.saturating_add(slots.end());
                let Some(late) = walk.column_down(end, slots.stride, slots.room, slots.kept) else {
                    return false;
                };
                parts.placed.publishers = TableLate::of(late);
            }
            if let Some(cache) = places.cache {
                let start = at.saturating_add(cache.at);
                let Some(cached) = walk.column(start, 1, cache.bytes, cache.kept) else {
                    return false;
                };
                parts.placed.cache = CacheLate::of(cached);
            }
            walk.finish(rows_at)
        }
    }
}

/// The head of a session's image: its count, the state `S` and the place of the engine `E`.
/// The count is written by the take; the state is zero, its empty value; the engine's place holds
/// nothing until the open claims and writes it, and the head's own drop, which never runs, would
/// drop nothing of it.
#[repr(C)]
pub(crate) struct ImageHead<S, E> {
    kept: MaybeUninit<ImageKept>,
    state: S,
    engine: SharedPlace<E>,
}

/// How far into its block an image's state `S` lies: past the count, on the state's alignment.
#[cfg(wz_rows_apart)]
pub(crate) const fn state_from<S>() -> usize {
    core::mem::offset_of!(ImageHead<S, ()>, state)
}

/// The last holder of an image let go: the block goes back to the memory that reserved it.
///
/// # Safety
/// `kept` is the count `reserve_block` wrote at the start of a block, with no holder left: every
/// value that lay in the block was dropped first.
unsafe fn give(kept: NonNull<Kept>) {
    let held = kept.cast::<ImageKept>().as_ptr();
    // SAFETY: the caller's: the count's place is read whole before the memory that holds it goes,
    // and the block is given back once, here, with the layout it was reserved for.
    unsafe {
        let (layout, memory) = ((*held).layout, (*held).memory);
        memory.release(kept.cast::<u8>(), layout);
    }
}

/// What an open asks its memory for: a block of a head's layout and, with a tail, an arena after it
/// on a span's alignment.
struct BlockAsk {
    layout: Layout,
    /// How far into the block the arena starts: the head's end where there is none.
    at: usize,
    /// The bytes the open names where the memory has none to give.
    bytes: usize,
}

impl BlockAsk {
    #[inline(always)]
    fn of(head: Layout, tail: Option<usize>) -> Result<Self, ArenaRefused> {
        let Some(bytes) = tail else {
            return Ok(Self {
                layout: head,
                at: head.size(),
                bytes: head.size(),
            });
        };
        // At least one span, so the arena is never of no bytes.
        let (layout, at) = Layout::from_size_align(bytes.max(ARENA_ALIGN), ARENA_ALIGN)
            .and_then(|tail| head.extend(tail))
            .map_err(|_| ArenaRefused::TooLarge)?;
        Ok(Self {
            layout,
            at,
            bytes: at.saturating_add(bytes),
        })
    }
}

/// Wait for the sessions whose links are still read to their peers' ends, which hold their blocks
/// until then: whether any let one go.
#[inline(always)]
fn others_let_go() -> bool {
    #[cfg(wz_reads_out_beside)]
    {
        wz_runtime_coop::reading_out::wait_for_all()
    }
    #[cfg(not(wz_reads_out_beside))]
    {
        false
    }
}

/// The block `ask` asks of `memory`, reserved: its head zero, but for the count of one holder written
/// at its start, which is the caller's to hand on. A memory that gives its blocks zero
/// ([`ArenaMemory::reserves_zeroed`](crate::arena::ArenaMemory::reserves_zeroed)) has nothing but the count written, so its pages are written
/// only by what the session uses. Refused, having taken nothing, when the memory has none to give,
/// naming the bytes it was asked for. Out of line and generic over nothing: every image is reserved
/// by this one body.
///
/// With `waits`, a memory that commits its pages in parts is asked for what lies before the rows,
/// but for the slots, the ABI's places and the caches' memory it names: the rows wait for their
/// owner's walk (`ImageState::late`), the slots for the tables that take them
/// (`ImageState::pools_late`), and the places for the entities they are lent to and the caches'
/// memory for the samples that reach it (`ImageState::places_late`).
#[inline(never)]
fn reserve_block(
    ask: &BlockAsk,
    #[cfg(wz_rows_late)] waits: Option<BlockWaits>,
    memory: AnyMemory,
) -> Result<NonNull<ImageKept>, ArenaRefused> {
    let refused = ArenaRefused::NoMemory { bytes: ask.bytes };
    // The head holds the count, so the layout is never of no bytes, which the memory's contract
    // asks.
    let mut asked_again = false;
    let reserved = loop {
        #[cfg(not(wz_rows_late))]
        let reserved = memory.reserve(ask.layout);
        #[cfg(wz_rows_late)]
        let reserved = match waits {
            Some(_) => memory.reserve_late(ask.layout),
            None => memory.reserve(ask.layout).map(|base| (base, None)),
        };
        if reserved.is_some() || asked_again || !others_let_go() {
            break reserved;
        }
        asked_again = true;
    };
    #[cfg(not(wz_rows_late))]
    let base = reserved.ok_or(refused)?;
    #[cfg(wz_rows_late)]
    let (base, door) = reserved.ok_or(refused)?;
    #[cfg(wz_rows_late)]
    if let (Some(door), Some(waits)) = (door, waits) {
        debug_assert!(
            memory.reserves_zeroed(),
            "a memory that commits its pages in parts gives them zero"
        );
        // SAFETY: the door is the memory's that gave the block, which is on a page and holds the
        // layout, the rows at its end; a refusal gives it back once, nothing written in it that is
        // dropped.
        unsafe {
            if !waits.commit(door, base, ask.at) {
                memory.release(base, ask.layout);
                return Err(refused);
            }
        }
    }
    // SAFETY: the memory gave the layout to this call alone, which holds the head's bytes at its
    // start, before the arena, aligned for the head and so for the count, which lies first in it.
    unsafe {
        if !memory.reserves_zeroed() {
            base.as_ptr().write_bytes(0, ask.at);
        }
        let kept = base.cast::<ImageKept>();
        let head = kept.as_ptr();
        addr_of_mut!((*head).kept).write(Kept::new(give));
        addr_of_mut!((*head).layout).write(ask.layout);
        addr_of_mut!((*head).memory).write(memory);
        // The accounts of a block committed in parts were written by its commit, above.
        #[cfg(wz_rows_late)]
        if door.is_none() {
            addr_of_mut!((*head).late).write(None);
        }
        Ok(kept)
    }
}

/// A session's block taken before the open knows what it asks (`Session::take_ahead`), its head zero
/// but for its count and what the open wrote at the places of its engine: a hold of the block's
/// count, of which an image taken in it ([`take_block`]) takes another, so what was written there
/// outlives an open refused after, and the last of the two to let go gives the block back.
#[cfg(wz_open_ahead)]
pub(crate) struct AheadBlock {
    hold: KeptHold,
    #[cfg(wz_rows_late)]
    waits: Option<BlockWaits>,
}

#[cfg(wz_open_ahead)]
impl AheadBlock {
    /// The block [`take_with_arena`] would take of `memory` by the same arguments; `None` where the
    /// memory takes none ahead ([`ArenaMemory::takes_ahead`](crate::arena::ArenaMemory::takes_ahead)) or has none to give.
    pub(crate) fn take<S: ZeroEmpty, E: RetiresFirst>(
        rows: usize,
        bytes: usize,
        #[cfg(wz_rows_late)] waits: Option<TailWaits>,
        memory: AnyMemory,
    ) -> Option<Self> {
        if !memory.takes_ahead() {
            return None;
        }
        let ask = BlockAsk::of(
            Layout::new::<ImageHead<S, E>>(),
            Some(bytes.checked_add(rows)?),
        )
        .ok()?;
        #[cfg(wz_rows_late)]
        let waits = BlockWaits::of(waits, bytes);
        let kept = reserve_block(
            &ask,
            #[cfg(wz_rows_late)]
            waits,
            memory,
        )
        .ok()?;
        Some(Self {
            // SAFETY: the count of one holder is this call's to hand on, and its last holder gives
            // the block back to a memory that is `Sync` (`ArenaMemory`).
            hold: unsafe { KeptHold::of(kept.cast()) },
            #[cfg(wz_rows_late)]
            waits,
        })
    }

    /// Whether the block is the one of `ask`, committed but for what `waits` names.
    fn is_of(&self, ask: &BlockAsk, #[cfg(wz_rows_late)] waits: Option<BlockWaits>) -> bool {
        // SAFETY: the count is the first of the block's `ImageKept` ([`reserve_block`]), written
        // whole before this hold was made and never after, and the block stands while it is held.
        let layout = unsafe { self.hold.kept().cast::<ImageKept>().as_ref() }.layout;
        #[cfg(wz_rows_late)]
        if self.waits != waits {
            return false;
        }
        layout == ask.layout
    }

    /// The byte `at` bytes into the block.
    ///
    /// # Safety
    /// The block is longer than `at`.
    #[cfg(wz_links_lent)]
    pub(crate) unsafe fn byte_at(&self, at: usize) -> NonNull<u8> {
        // SAFETY: the caller's.
        unsafe { self.hold.kept().cast::<u8>().add(at) }
    }

    /// Where the engine of an image of `S` and `E` taken in this block is written
    /// ([`Taken::engine`]).
    pub(crate) fn engine_at<S: ZeroEmpty, E: RetiresFirst>(&self) -> NonNull<E> {
        let head = self.hold.kept().cast::<ImageHead<S, E>>();
        // SAFETY: the block was reserved for a head of these types ([`Self::take`]'s), aligned for
        // it, so the engine's place lies inside it and is not null.
        unsafe {
            SharedPlace::value_in(NonNull::new_unchecked(addr_of_mut!(
                (*head.as_ptr()).engine
            )))
        }
    }
}

/// A block of `head`'s layout and, with `tail` bytes, an arena after it on a span's alignment,
/// reserved from `memory`, with one count of it that is the caller's to hand on, and where its arena
/// starts ([`reserve_block`]). Refused, having taken nothing, when the block is past the address
/// space too.
///
/// With `ahead`, a block taken before the config was read, of the size its count of the config came
/// to, that block is the image's, whatever the open wrote at the places of its engine standing. An
/// image that asks another all the same was counted wrong, not refused by `memory`: it takes its own.
#[inline(always)]
fn take_block(
    head: Layout,
    tail: Option<usize>,
    #[cfg(wz_rows_late)] waits: Option<BlockWaits>,
    ahead: Option<AheadRef<'_>>,
    memory: AnyMemory,
) -> Result<(NonNull<u8>, usize), ArenaRefused> {
    let ask = BlockAsk::of(head, tail)?;
    #[cfg(not(wz_open_ahead))]
    let _ = ahead;
    #[cfg(wz_open_ahead)]
    if let Some(AheadRef(block)) = ahead {
        if block.is_of(
            &ask,
            #[cfg(wz_rows_late)]
            waits,
        ) {
            return Ok((block.hold.clone().into_raw().cast(), ask.at));
        }
        #[cfg(not(test))]
        debug_assert!(
            false,
            "a session asks another block than its config was counted to"
        );
    }
    let kept = reserve_block(
        &ask,
        #[cfg(wz_rows_late)]
        waits,
        memory,
    )?;
    Ok((kept.cast(), ask.at))
}

/// A session's image as its open takes it: the owner of its state and the claim of its engine's
/// place, each holding a count of the block.
pub(crate) struct Taken<S: ZeroEmpty, E> {
    pub(crate) state: ImageState<S>,
    pub(crate) engine: SharedClaim<E>,
}

/// What `take_with_arena` answers: the image as it was taken, where its rows start, and the arena
/// before them.
type TakenWithArena<S, E> = (Taken<S, E>, NonNull<u8>, ImageTail);

/// The image of the state `S` and the engine `E` taken from `memory`, its state and its engine's
/// value zero, with no arena past them. Refused, having taken nothing, when the memory has no room
/// for it.
#[cfg(test)]
pub(crate) fn take<S: ZeroEmpty, E: RetiresFirst>(
    memory: AnyMemory,
) -> Result<Taken<S, E>, ArenaRefused> {
    let (base, _) = take_block(
        Layout::new::<ImageHead<S, E>>(),
        None,
        #[cfg(wz_rows_late)]
        None,
        None,
        memory,
    )?;
    // SAFETY: the block holds an `ImageHead<S, E>` at its start, its count written, its state
    // zero, its engine's place free and zero (`reserve_block` zeroes the whole head), and nothing else
    // reaches it; the claim writes its head alone, not its value.
    Ok(unsafe { taken(base.cast()) })
}

/// Where the state and the engine lie in an image of `S` and `E`, in bytes from the block's first
/// byte, and the image's bytes: read off an image taken of the allocator and given back, so the
/// engine's place is the one its claim names. What a measurement of the image's parts starts from
/// (`engine::image_layout`).
#[cfg(all(test, feature = "std"))]
pub(crate) fn parts_of<S: ZeroEmpty, E: RetiresFirst>() -> (usize, usize, usize) {
    let Taken { state, engine } =
        take::<S, E>(AnyMemory::of(&crate::arena::AllocatorMemory)).expect("the allocator answers");
    let block = state.as_ptr().as_ptr() as usize - core::mem::offset_of!(ImageHead<S, E>, state);
    (
        state.as_ptr().as_ptr() as usize - block,
        engine.value().as_ptr() as usize - block,
        core::mem::size_of::<ImageHead<S, E>>(),
    )
}

/// The image of the state `S` and the engine `E`, an arena of `bytes` after its head and `rows`
/// bytes of rows after that, taken from `memory` as one block: the one block of a session whose
/// shape the build fixes, and where its rows start. The rows are the bytes the build sizes beside
/// the state and the keys' blocks, as the memory gave them, zero or not: their owner writes
/// each row before it reads it. The open writes none, so they lie past everything it does write.
/// `bytes`, a plan's sum, are whole spans. Refused as [`take`] is, the bytes named being the whole
/// block's.
///
/// With `waits`, a memory that commits its pages in parts leaves the rows' to the owner, who walks
/// them before it writes one (`ImageState::late`), and those of the arena's slots it names to the
/// tables that take them (`ImageState::pools_late`). With `ahead`, the image lies in that block where
/// it is the one asked here ([`take_block`]).
#[inline(always)]
pub(crate) fn take_with_arena<S: ZeroEmpty, E: RetiresFirst>(
    rows: usize,
    bytes: usize,
    #[cfg(wz_rows_late)] waits: Option<TailWaits>,
    ahead: Option<AheadRef<'_>>,
    memory: AnyMemory,
) -> Result<TakenWithArena<S, E>, ArenaRefused> {
    debug_assert!(
        rows == 0 || bytes.is_multiple_of(ARENA_ALIGN),
        "the rows start on a span"
    );
    let (base, tail) = take_tail(
        Layout::new::<ImageHead<S, E>>(),
        bytes,
        rows,
        #[cfg(wz_rows_late)]
        BlockWaits::of(waits, bytes),
        ahead,
        memory,
    )?;
    // SAFETY: the rows start past the arena's `bytes`, inside the block that holds both.
    let rows = unsafe { NonNull::new_unchecked(tail.at.as_ptr().add(bytes)) };
    // SAFETY: as `take`'s.
    Ok((unsafe { taken(base.cast()) }, rows, tail))
}

/// How far into the block of an image of `S` and `E` its arena starts ([`take_with_arena`]).
#[cfg(any(feature = "host-pages", all(test, feature = "std")))]
pub(crate) const fn arena_at<S, E>() -> usize {
    match Arena::span(core::mem::size_of::<ImageHead<S, E>>()) {
        Some(at) => at,
        // No layout is as long as the address space, whose block no memory gives.
        None => 0,
    }
}

/// The layout of the block [`take_with_arena`] takes for an image of `S` and `E` with `rows` bytes
/// of rows after an arena of `bytes`, laid as `take_block` lays it: what a memory that lays its
/// blocks out when the build is compiled (`crate::arena::StaticBlocks`) sizes a block by. `None`
/// past the address space.
pub(crate) const fn block_layout<S, E>(rows: usize, bytes: usize) -> Option<Layout> {
    let head = Layout::new::<ImageHead<S, E>>();
    let Some(at) = Arena::span(head.size()) else {
        return None;
    };
    let Some(bytes) = rows.checked_add(bytes) else {
        return None;
    };
    // At least one span, as `take_block` asks.
    let tail = if bytes > ARENA_ALIGN {
        bytes
    } else {
        ARENA_ALIGN
    };
    let Some(size) = at.checked_add(tail) else {
        return None;
    };
    let align = if head.align() > ARENA_ALIGN {
        head.align()
    } else {
        ARENA_ALIGN
    };
    match Layout::from_size_align(size, align) {
        Ok(layout) => Some(layout),
        Err(_) => None,
    }
}

/// A block of `head`'s layout, an arena of `bytes` after it and `rows` bytes past that
/// ([`take_block`]), and the arena with a count of the block of its own. Out of line, as
/// `reserve_block` is.
#[inline(never)]
fn take_tail(
    head: Layout,
    bytes: usize,
    rows: usize,
    #[cfg(wz_rows_late)] waits: Option<BlockWaits>,
    ahead: Option<AheadRef<'_>>,
    memory: AnyMemory,
) -> Result<(NonNull<u8>, ImageTail), ArenaRefused> {
    let (base, at) = take_block(
        head,
        Some(bytes.checked_add(rows).ok_or(ArenaRefused::TooLarge)?),
        #[cfg(wz_rows_late)]
        waits,
        ahead,
        memory,
    )?;
    // SAFETY: the count is live (the head's, held until the state's owner lets go), so this one is
    // taken for the arena; its last holder gives the block back to a memory that is `Sync`
    // (`ArenaMemory`), which any thread may.
    let hold = unsafe { KeptHold::another_of(base.cast()) };
    // SAFETY: the arena starts `at` bytes into the block, inside it (`Layout::extend`).
    let at = unsafe { NonNull::new_unchecked(base.as_ptr().add(at)) };
    Ok((
        base,
        ImageTail {
            at,
            bytes,
            zeroed: memory.reserves_zeroed(),
            hold,
        },
    ))
}

/// The owner of the state and the claim of the engine's place of the image at `head`.
///
/// # Safety
/// `head` is the head of a block [`take_block`] reserved for it, its count of one holder this
/// call's to hand on, its state zero and its engine's place free, and nothing else reaches the two.
unsafe fn taken<S: ZeroEmpty, E: RetiresFirst>(head: NonNull<ImageHead<S, E>>) -> Taken<S, E> {
    // SAFETY: the caller's: the count of one holder is this call's to hand on, and its last holder
    // gives the block back to a memory that is `Sync` (`ArenaMemory`).
    let hold = unsafe { KeptHold::of(head.cast()) };
    // SAFETY: the caller's: both places lie inside the head, so neither is null; the engine's is
    // claimed once, here, and takes a count of its own; its last holder retires the engine's
    // children before the engine goes (`SharedClaim::in_place_retiring_first`).
    unsafe {
        let at = head.as_ptr();
        let engine = SharedClaim::in_place_retiring_first(
            NonNull::new_unchecked(addr_of_mut!((*at).engine)),
            &hold,
        );
        Taken {
            state: ImageState {
                at: NonNull::new_unchecked(addr_of_mut!((*at).state)),
                _hold: hold,
            },
            engine,
        }
    }
}

/// The session's state in its image, owned here: dropped in place when this is, before the count
/// it holds is given back. It holds the pointer and never a reference to the whole `S`: what
/// lies in it is reached by fields projected from [`Self::as_ptr`].
pub(crate) struct ImageState<S: ZeroEmpty> {
    at: NonNull<S>,
    /// Held for its drop alone, after the state's.
    _hold: KeptHold,
}

impl<S: ZeroEmpty> ImageState<S> {
    /// Where the state lies, aligned and of all zero bytes until its owner writes it.
    pub(crate) fn as_ptr(&self) -> NonNull<S> {
        self.at
    }

    /// The bytes of the block the image was taken as, as the memory was asked for them: the layout
    /// it goes back with.
    #[cfg(any(feature = "memory-rows", wz_rows_late))]
    pub(crate) fn block_bytes(&self) -> usize {
        // SAFETY: the hold's count is the first field of the `ImageKept` `reserve_block` wrote at the
        // start of the block, which stands while this hold does and writes its layout no more.
        unsafe {
            (*self._hold.kept().cast::<ImageKept>().as_ptr())
                .layout
                .size()
        }
    }

    /// Whether the memory the block came from gives each link over a program's transport past the
    /// first its queue apart from it ([`ArenaMemory::link_queues`](crate::arena::ArenaMemory::link_queues)).
    #[cfg(all(feature = "memory-rows", wz_queues_parted))]
    pub(crate) fn queues_apart(&self) -> bool {
        // SAFETY: as `Self::block_bytes`'s: the hold's count is the first field of the block's head,
        // which names its memory for as long as the block is held.
        let memory = unsafe { (*self._hold.kept().cast::<ImageKept>().as_ptr()).memory };
        memory.link_queues().is_some()
    }

    /// Whether the program uses the block again as its last holder lets go
    /// ([`ArenaMemory::goes_back_at_the_drop`](crate::arena::ArenaMemory::goes_back_at_the_drop)).
    #[cfg(wz_reads_out_beside)]
    pub(crate) fn goes_back_at_the_drop(&self) -> bool {
        // SAFETY: as `Self::block_bytes`'s: the hold's count is the first field of the block's head,
        // which names its memory for as long as the block is held.
        let memory = unsafe { (*self._hold.kept().cast::<ImageKept>().as_ptr()).memory };
        memory.goes_back_at_the_drop()
    }

    /// What the block says of its pages that wait: `None` for a block committed whole.
    #[cfg(wz_rows_late)]
    fn parts(&self) -> Option<&LateParts> {
        let kept = self._hold.kept().cast::<ImageKept>();
        // SAFETY: as `Self::block_bytes`'s: the block's head is written once, and what it says of its
        // pages is reached through shared names alone from here on, for as long as the block is
        // held.
        unsafe { &*core::ptr::addr_of!((*kept.as_ptr()).late) }.as_ref()
    }

    /// The first byte of the block and the account of its rows, for an owner that asked to commit
    /// them itself (`take_with_arena`): `None` for a block committed whole. The account stands
    /// while the block does.
    #[cfg(wz_rows_late)]
    pub(crate) fn late(&self) -> Option<(NonNull<u8>, LateRef)> {
        let parts = self.parts()?;
        // SAFETY: the account lies in the block's head, as above.
        let rows = unsafe { LateRef::new(NonNull::from(&parts.rows)) };
        Some((self._hold.kept().cast(), rows))
    }

    /// How far the slots of the arena its taker left waiting are committed, those of its `pools`
    /// and those of its `apart` ([`TailWaits`]), for the tables that take them while the block
    /// stands: `None` where none of them waits.
    #[cfg(all(wz_rows_late, wz_peer_pools))]
    pub(crate) fn pools_late(&self) -> Option<(LateRows, LateRows)> {
        self.parts()
            .filter(|parts| parts.pools.waiting() > 0)
            .map(|parts| (parts.column, parts.apart))
    }

    /// How far the links' receive buffers are committed, for the pool laid over them while the block
    /// stands: `None` where none of them waits.
    #[cfg(all(wz_rows_late, wz_links_lent))]
    pub(crate) fn receive_late(&self) -> Option<SharedRef> {
        self.parts()
            .filter(|parts| parts.receive.waiting() > 0)
            // SAFETY: the count lies in the block's head, as `Self::late`'s account does, and is reached
            // through shared names alone from here on.
            .map(|parts| unsafe { SharedRef::new(NonNull::from(&parts.receive)) })
    }

    /// How far the places' stores of unsent replies are committed, for the engine while the block stands:
    /// `None` where none of them waits.
    #[cfg(all(wz_rows_late, wz_replies_by_link))]
    pub(crate) fn replies_late(&self) -> Option<SharedRef> {
        self.parts()
            .filter(|parts| parts.replies.waiting() > 0)
            // SAFETY: as `Self::receive_late`'s.
            .map(|parts| unsafe { SharedRef::new(NonNull::from(&parts.replies)) })
    }

    /// How far the ABI's tables of places and the memory of the session's caches are committed, for
    /// the one value of them while the block stands.
    #[cfg(wz_rows_late)]
    pub(crate) fn places_late(&self) -> PlacesLate {
        self.parts().map_or(PlacesLate::WHOLE, |parts| parts.placed)
    }

    /// The bytes of the block that wait, not committed yet.
    #[cfg(all(feature = "memory-rows", wz_rows_late))]
    pub(crate) fn waiting(&self) -> usize {
        self.parts().map_or(0, |parts| {
            // Every field is named, so a part that keeps a count of its own is not left out.
            let LateParts {
                rows,
                pools,
                column: _,
                apart: _,
                receive,
                places,
                #[cfg(wz_replies_by_link)]
                replies,
                placed: _,
            } = parts;
            let own = receive.waiting();
            #[cfg(wz_replies_by_link)]
            let own = own.saturating_add(replies.waiting());
            [rows, pools, places]
                .into_iter()
                .fold(own, |sum, part| part.waiting().saturating_add(sum))
        })
    }

    /// Whether `at` is a byte of the image the state lies in, whose engine is an `E`.
    #[cfg(all(test, feature = "std"))]
    pub(crate) fn image_holds<E>(&self, at: *const u8) -> bool {
        let start = self.at.as_ptr() as usize - core::mem::offset_of!(ImageHead<S, E>, state);
        (start..start + core::mem::size_of::<ImageHead<S, E>>()).contains(&(at as usize))
    }
}

// SAFETY: the owner holds the `S` at its pointer, which nothing else reaches, as a `Box` holds its
// value, and a count of the block (`KeptHold`).
unsafe impl<S: ZeroEmpty + Send> Send for ImageState<S> {}
// SAFETY: a shared owner hands out nothing but its pointer, as above.
unsafe impl<S: ZeroEmpty + Sync> Sync for ImageState<S> {}

impl<S: ZeroEmpty> Drop for ImageState<S> {
    fn drop(&mut self) {
        // SAFETY: the state is an `S` (zero bytes are one, and every write since kept one),
        // dropped once, here, in place; the block stands until the hold, a field dropped after
        // this body, gives its count back.
        unsafe { core::ptr::drop_in_place(self.at.as_ptr()) }
    }
}

/// The arena after a session's image ([`take_with_arena`]): where it starts, its bytes, whether
/// the memory gave them zero, and the count of the block it holds.
pub(crate) struct ImageTail {
    at: NonNull<u8>,
    bytes: usize,
    zeroed: bool,
    hold: KeptHold,
}

impl ImageTail {
    /// Where the arena starts.
    #[cfg(test)]
    pub(crate) fn at(&self) -> NonNull<u8> {
        self.at
    }

    /// The arena over the tail's bytes, every one zero (`Arena::over_zeroed`): as the memory gave
    /// them where it gave them zero, written zero here, once and whole, where it did not, so every
    /// table the plan laid out in it is empty in its zeros and its open writes none of them.
    pub(crate) fn into_arena(self) -> (Arena, KeptHold) {
        let Self {
            at,
            bytes,
            zeroed,
            hold,
        } = self;
        // SAFETY: the tail is `bytes` bytes of the block at `at`, aligned to `ARENA_ALIGN`, used
        // by nothing else and standing while the count handed back with the arena is held; where
        // the memory did not give them zero they are written zero first.
        let arena = unsafe {
            if !zeroed {
                at.as_ptr().write_bytes(0, bytes);
            }
            Arena::over_zeroed(at, bytes)
        };
        (arena, hold)
    }
}

/// An engine of no children, which its last holder retires nothing of: what a test of the image
/// alone, or of an arena after it, places in the engine's place.
#[cfg(test)]
pub(crate) struct NoChildren;

#[cfg(test)]
impl RetiresFirst for NoChildren {
    fn retire_children(&self) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::sync::atomic::{AtomicUsize, Ordering};
    use wz_session_core::bounded::Arena;

    use crate::arena::{AllocatorMemory, ArenaMemory};

    /// The image and the arena of [`take_with_arena`], every page the memory's to commit.
    fn rowed<S: ZeroEmpty, E: RetiresFirst>(
        rows: usize,
        bytes: usize,
        memory: AnyMemory,
    ) -> Result<TakenWithArena<S, E>, ArenaRefused> {
        take_with_arena(
            rows,
            bytes,
            #[cfg(wz_rows_late)]
            None,
            None,
            memory,
        )
    }

    /// The byte [`Marking`] writes over what it reserves.
    const MARK: u8 = 0x5a;

    /// The allocator, its blocks written over with [`MARK`], said zero or not as `zeroed` says,
    /// and counted as they come and go, the bytes of the last kept.
    struct Marking {
        zeroed: bool,
        reserves: AtomicUsize,
        releases: AtomicUsize,
        last: AtomicUsize,
    }

    impl Marking {
        const fn new(zeroed: bool) -> Self {
            Self {
                zeroed,
                reserves: AtomicUsize::new(0),
                releases: AtomicUsize::new(0),
                last: AtomicUsize::new(0),
            }
        }

        /// The blocks reserved and the blocks given back.
        fn counts(&self) -> (usize, usize) {
            (
                self.reserves.load(Ordering::SeqCst),
                self.releases.load(Ordering::SeqCst),
            )
        }
    }

    impl ArenaMemory for Marking {
        fn reserve(&self, layout: Layout) -> Option<NonNull<u8>> {
            self.reserves.fetch_add(1, Ordering::SeqCst);
            self.last.store(layout.size(), Ordering::SeqCst);
            let base = AllocatorMemory.reserve(layout)?;
            // SAFETY: the allocator gave `layout.size()` bytes at `base` to this call alone.
            unsafe { base.as_ptr().write_bytes(MARK, layout.size()) };
            Some(base)
        }

        fn reserves_zeroed(&self) -> bool {
            self.zeroed
        }

        /// As a memory of pages, which gives its blocks zero, does.
        #[cfg(feature = "host-pages")]
        fn takes_ahead(&self) -> bool {
            self.zeroed
        }

        unsafe fn release(&self, base: NonNull<u8>, layout: Layout) {
            assert_eq!(
                layout.size(),
                self.last.load(Ordering::SeqCst),
                "given back whole"
            );
            self.releases.fetch_add(1, Ordering::SeqCst);
            // SAFETY: the caller's contract, handed on to the allocator that reserved it.
            unsafe { AllocatorMemory.release(base, layout) }
        }
    }

    /// A memory with none to give.
    struct NoMemory;

    impl ArenaMemory for NoMemory {
        fn reserve(&self, _: Layout) -> Option<NonNull<u8>> {
            None
        }

        unsafe fn release(&self, _: NonNull<u8>, _: Layout) {
            unreachable!("nothing was reserved");
        }
    }

    /// A state of an odd length, so what follows it starts past a pad.
    type State = [u8; 41];
    /// An engine as wide as a word, of no children.
    type Engine = Word;

    /// A word.
    struct Word(u64);

    impl RetiresFirst for Word {
        fn retire_children(&self) {}
    }

    /// A block committed in parts leaves waiting the whole pages of the peers' slots, of the links' stores
    /// of unsent replies, of the ABI's tables of places and of the caches' memory past what each is kept,
    /// the slots' counted apart from the rest's, and commits every other page of it, whichever way the
    /// slots lie. Turned red by a walk
    /// that commits the caches' memory, the stores, a table or a run of slots whole, that leaves a page beside one
    /// out, or that counts the places' with the slots.
    #[cfg(wz_rows_late)]
    #[test]
    fn a_block_leaves_the_slots_the_places_and_the_caches_memory_waiting() {
        const PAGES: usize = 66;
        const AT: usize = 512;
        #[repr(align(4096))]
        struct Pages([u8; PAGES * PAGE]);
        std::thread_local! {
            static COMMITTED: core::cell::RefCell<alloc::vec::Vec<(usize, usize)>> =
                const { core::cell::RefCell::new(alloc::vec::Vec::new()) };
        }
        unsafe fn door(at: NonNull<u8>, bytes: usize) -> bool {
            COMMITTED.with_borrow_mut(|commits| commits.push((at.as_ptr() as usize, bytes)));
            true
        }
        assert!(core::mem::size_of::<ImageKept>() <= AT);
        let up = WaitingSlots {
            at: PAGE,
            stride: 64,
            room: 3 * PAGE / 64,
            kept: 4,
        };
        let down = WaitingSlots {
            at: 5 * PAGE,
            stride: 64,
            room: 5 * PAGE / 64,
            kept: 4,
        };
        // From 512 bytes into page 13, the arena's own start: the first two end in it.
        let buffers = WaitingSlots {
            at: 13 * PAGE,
            stride: 512,
            room: 5 * PAGE / 512,
            kept: 2,
        };
        // One whole page, between the buffers' last and the tables' first.
        #[cfg(wz_replies_by_link)]
        let stores = WaitingSlots {
            at: 18 * PAGE + 64,
            stride: 64,
            room: (2 * PAGE - 64) / 64,
            kept: 0,
        };
        // Up from page 20, and to page 30, from which the second is lent down: the page they part on and
        // the one the caches' memory starts in, which the open commits.
        let table = |page: usize| WaitingSlots {
            at: page * PAGE + 48,
            stride: 64,
            room: 5 * PAGE / 64,
            kept: 0,
        };
        let cache = CacheSpan {
            at: 30 * PAGE + 48,
            bytes: 30 * PAGE,
            kept: 400,
        };
        // A session counts none of a kind its config names none of, so each run stands with and without
        // every other.
        let ahead = [
            (None, None, None),
            (None, Some(down), None),
            (Some(up), None, None),
            (Some(up), Some(down), None),
            (None, None, Some(buffers)),
            (Some(up), Some(down), Some(buffers)),
        ];
        let placed = [
            (true, true, true),
            (true, true, false),
            (true, false, true),
            (false, true, true),
            (true, false, false),
            (false, true, false),
            (false, false, true),
            (false, false, false),
        ];
        for ((apart, pools, receive), (subscribers, publishers, cached)) in ahead
            .into_iter()
            .flat_map(|ahead| placed.map(|placed| (ahead, placed)))
        {
            #[cfg(wz_replies_by_link)]
            let replies = receive.is_some().then_some(stores);
            #[cfg(wz_replies_by_link)]
            let of_stores = if replies.is_some() { 19..20 } else { 0..0 };
            #[cfg(not(wz_replies_by_link))]
            let of_stores = 0..0;
            let mut block = alloc::boxed::Box::new(Pages([0; PAGES * PAGE]));
            let base = NonNull::from(&mut block.0).cast::<u8>();
            let waits = BlockWaits {
                rows_at: 65 * PAGE,
                tail: TailWaits {
                    apart,
                    pools,
                    receive,
                    #[cfg(wz_replies_by_link)]
                    replies,
                    places: PlacesWait {
                        publishers: publishers.then_some(table(25)),
                        subscribers: subscribers.then_some(table(20)),
                        cache: cached.then_some(cache),
                    },
                },
            };
            // SAFETY: the block is this test's, zero, on a page, as long as the head and the arena, and
            // outlives what is read of its accounts.
            let parts = unsafe {
                assert!(waits.commit(door, base, AT));
                (*base.cast::<ImageKept>().as_ptr()).late.as_ref()
            }
            .expect("the accounts are written");
            let commits = COMMITTED.take();
            let waiting: alloc::vec::Vec<usize> = (0..PAGES)
                .filter(|page| {
                    let at = base.as_ptr() as usize + page * PAGE;
                    !commits
                        .iter()
                        .any(|&(from, bytes)| from <= at && at < from + bytes)
                })
                .collect();
            let of_apart = if apart.is_some() { 2..4 } else { 0..0 };
            let of_slots = if pools.is_some() { 6..10 } else { 0..0 };
            let of_buffers = if receive.is_some() { 14..18 } else { 0..0 };
            assert_eq!(parts.receive.waiting(), of_buffers.len() * PAGE);
            assert_eq!(parts.apart.waiting(), of_apart.len() * PAGE);
            assert_eq!(parts.column.waiting(), of_slots.len() * PAGE);
            assert_eq!(
                parts.pools.waiting(),
                (of_apart.len() + of_slots.len()) * PAGE
            );
            #[cfg(wz_replies_by_link)]
            assert_eq!(parts.replies.waiting(), of_stores.len() * PAGE);
            let of_subscribers = if subscribers { 21..25 } else { 0..0 };
            let of_publishers = if publishers { 26..30 } else { 0..0 };
            let of_cache = if cached { 31..60 } else { 0..0 };
            let tables = of_subscribers.len() + of_publishers.len();
            assert_eq!(parts.places.waiting(), (tables + of_cache.len()) * PAGE);
            let of_places = of_subscribers.chain(of_publishers).chain(of_cache);
            assert!(waiting.into_iter().eq(of_apart
                .chain(of_slots)
                .chain(of_buffers)
                .chain(of_stores)
                .chain(of_places)));
        }
    }

    /// The bytes of the state `state` owns, read while it stands.
    fn state_bytes(state: &ImageState<State>) -> State {
        // SAFETY: the state is 41 bytes, any of which is a byte, read while its owner stands.
        unsafe { *state.as_ptr().as_ptr() }
    }

    /// The image and the arena of [`take_with_arena`] of 64 bytes of rows and `bytes` of arena,
    /// handed `ahead`.
    #[cfg(wz_open_ahead)]
    fn over_ahead(
        bytes: usize,
        #[cfg(wz_rows_late)] waits: Option<TailWaits>,
        ahead: &AheadBlock,
        memory: AnyMemory,
    ) -> Result<TakenWithArena<State, Engine>, ArenaRefused> {
        take_with_arena(
            64,
            bytes,
            #[cfg(wz_rows_late)]
            waits,
            Some(AheadRef(ahead)),
            memory,
        )
    }

    /// The block [`over_ahead`] of the same arguments takes, taken ahead.
    #[cfg(wz_open_ahead)]
    fn ahead_of(bytes: usize, memory: AnyMemory) -> Option<AheadBlock> {
        AheadBlock::take::<State, Engine>(
            64,
            bytes,
            #[cfg(wz_rows_late)]
            None,
            memory,
        )
    }

    /// An image whose size is that of the block taken ahead lies in it, what was written at its
    /// engine's place standing there, and the block goes back once, when the image's holders and the
    /// one that took it have let go, in that order: what an open refused after its image was taken
    /// still drops in it. Turned red by an image that asks its memory again, by one that writes over
    /// the engine's place, or by a block taken ahead that holds no count of the image in it.
    #[cfg(wz_open_ahead)]
    #[test]
    fn an_image_lies_in_the_block_taken_ahead_of_its_size() {
        static PAGES: Marking = Marking::new(true);
        let ahead = ahead_of(256, AnyMemory::of(&PAGES)).expect("a memory of pages gives one");
        assert_eq!(PAGES.counts(), (1, 0));
        let engine_at = ahead.engine_at::<State, Engine>();
        // SAFETY: the engine's place lies in the block, aligned for it, this test's alone.
        unsafe { engine_at.write(Word(0x0123_4567_89ab_cdef)) };
        let read_ahead = || {
            // SAFETY: written above, in a block that stands while `ahead` holds it.
            unsafe { engine_at.as_ref() }.0
        };
        let (Taken { state, engine }, rows, tail) = over_ahead(
            256,
            #[cfg(wz_rows_late)]
            None,
            &ahead,
            AnyMemory::of(&PAGES),
        )
        .expect("the block taken ahead is its own");
        assert_eq!(PAGES.counts(), (1, 0), "no other block was asked for");
        assert_eq!(engine.value(), engine_at);
        assert_eq!(read_ahead(), 0x0123_4567_89ab_cdef);
        let _ = rows;
        drop((state, engine, tail));
        assert_eq!(PAGES.counts(), (1, 0), "held by the one that took it");
        assert_eq!(read_ahead(), 0x0123_4567_89ab_cdef);
        drop(ahead);
        assert_eq!(PAGES.counts(), (1, 1), "given back once");
    }

    /// An image that outlives the holder of the block taken ahead keeps it. Turned red by a drop that
    /// gives back a block an image lies in.
    #[cfg(wz_open_ahead)]
    #[test]
    fn an_image_keeps_the_block_its_open_took_ahead() {
        static PAGES: Marking = Marking::new(true);
        let ahead = ahead_of(256, AnyMemory::of(&PAGES)).expect("a memory of pages gives one");
        let image = over_ahead(
            256,
            #[cfg(wz_rows_late)]
            None,
            &ahead,
            AnyMemory::of(&PAGES),
        )
        .expect("the block taken ahead is its own");
        drop(ahead);
        assert_eq!(PAGES.counts(), (1, 0));
        drop(image);
        assert_eq!(PAGES.counts(), (1, 1));
    }

    /// An image of another size, or one whose rows are committed another way, takes a block of its own,
    /// each going back once, and is refused for want of memory only by a memory that has none. Turned
    /// red by an image laid in a block of another size, or in one whose rows were committed as another
    /// open asked, or by one that is refused for it.
    #[cfg(wz_open_ahead)]
    #[test]
    fn an_image_of_another_ask_takes_a_block_of_its_own() {
        static AHEAD: Marking = Marking::new(true);
        static OWN: Marking = Marking::new(true);
        let own = |bytes, #[cfg(wz_rows_late)] waits: Option<TailWaits>| {
            let (first, before) = (AHEAD.counts(), OWN.counts());
            let ahead = ahead_of(256, AnyMemory::of(&AHEAD)).expect("a memory of pages gives one");
            let taken = |memory| {
                over_ahead(
                    bytes,
                    #[cfg(wz_rows_late)]
                    waits,
                    &ahead,
                    memory,
                )
            };
            let image = taken(AnyMemory::of(&OWN)).expect("the memory has room for its own");
            assert_eq!(OWN.counts(), (before.0 + 1, before.1));
            drop(image);
            assert_eq!(OWN.counts(), (before.0 + 1, before.1 + 1));
            let refused = taken(AnyMemory::of(&NoMemory));
            assert!(matches!(refused, Err(ArenaRefused::NoMemory { .. })));
            drop(refused);
            assert_eq!(AHEAD.counts(), (first.0 + 1, first.1), "held to the end");
            drop(ahead);
            assert_eq!(AHEAD.counts(), (first.0 + 1, first.1 + 1));
        };
        own(
            512,
            #[cfg(wz_rows_late)]
            None,
        );
        #[cfg(wz_rows_late)]
        own(256, Some(TailWaits::default()));
    }

    /// A memory that is no pages' is asked for nothing ahead, nor is one that has none to give an
    /// open's refusal. Turned red by a block taken of a memory asked once for each session.
    #[cfg(wz_open_ahead)]
    #[test]
    fn a_memory_asked_once_is_asked_for_nothing_ahead() {
        static PLAIN: Marking = Marking::new(false);
        assert!(ahead_of(256, AnyMemory::of(&PLAIN)).is_none());
        assert_eq!(PLAIN.counts(), (0, 0));
        assert!(ahead_of(256, AnyMemory::of(&NoMemory)).is_none());
    }

    /// An image is one block of its memory, its state zero where the memory gives blocks that are
    /// not, and the block goes back once, whole, after both its state's owner and its engine's
    /// claim let go. Turned red by a take that leaves the state as the memory wrote it, by a state's
    /// owner that holds no count of its own (the block goes back while the claim holds it), or by a
    /// claim that takes none.
    #[test]
    fn an_image_is_one_block_its_state_zero_given_back_after_its_last_holder() {
        static PLAIN: Marking = Marking::new(false);
        let Taken { state, engine } =
            take::<State, Engine>(AnyMemory::of(&PLAIN)).expect("the memory answers");
        assert_eq!(PLAIN.counts(), (1, 0), "one block");
        assert_eq!(state_bytes(&state), [0; 41], "the state is zero");
        drop(state);
        assert_eq!(PLAIN.counts(), (1, 0), "the engine's claim keeps the block");
        drop(engine);
        assert_eq!(
            PLAIN.counts(),
            (1, 1),
            "the last holder gives it back, once"
        );
    }

    /// A memory that gives its blocks zero has its image's state written by none of the take, so
    /// a page of it the session never uses is never written. The CONTROL is the memory not said
    /// zero, whose state reads zero though the memory marked it. Turned red by a take that zeroes
    /// the state of a memory said zero.
    #[test]
    fn an_image_of_zeroed_memory_leaves_its_state_as_the_memory_gave_it() {
        static SAID_ZERO: Marking = Marking::new(true);
        static PLAIN: Marking = Marking::new(false);
        let said_zero =
            take::<State, Engine>(AnyMemory::of(&SAID_ZERO)).expect("the memory answers");
        assert_eq!(
            state_bytes(&said_zero.state),
            [MARK; 41],
            "the take wrote the state"
        );
        let plain = take::<State, Engine>(AnyMemory::of(&PLAIN)).expect("the memory answers");
        assert_eq!(state_bytes(&plain.state), [0; 41], "CONTROL: written zero");
        drop((said_zero, plain));
        assert_eq!(SAID_ZERO.counts(), (1, 1));
        assert_eq!(PLAIN.counts(), (1, 1));
    }

    /// The engine's value in an image of a memory that marks its blocks is zero, as the state is,
    /// the claim having written its head alone. Turned red by a take that zeroes the state alone,
    /// or a claim that writes over its value's place.
    #[test]
    fn an_images_engine_value_is_zero_where_its_claim_lies() {
        static PLAIN: Marking = Marking::new(false);
        let Taken { state, engine } =
            take::<State, Engine>(AnyMemory::of(&PLAIN)).expect("the memory answers");
        // SAFETY: the engine's place is a `Word`, any bytes of which are one, inside the block the
        // claim holds.
        let value = unsafe { engine.value().as_ptr().read() }.0;
        assert_eq!(value, 0, "the engine's value is zero");
        drop((state, engine));
        assert_eq!(PLAIN.counts(), (1, 1));
    }

    /// Counts its drops, and notes at its retirement its value and how many drops there were;
    /// of some bytes, so it lies inside its place and not at its end.
    struct Noted(u64);

    static NOTED: AtomicUsize = AtomicUsize::new(0);
    /// The value a retirement read, and the drops counted then, one past each.
    static RETIRED: [AtomicUsize; 2] = [AtomicUsize::new(0), AtomicUsize::new(0)];

    impl RetiresFirst for Noted {
        fn retire_children(&self) {
            RETIRED[0].store(self.0 as usize + 1, Ordering::SeqCst);
            RETIRED[1].store(NOTED.load(Ordering::SeqCst) + 1, Ordering::SeqCst);
        }
    }

    impl Drop for Noted {
        fn drop(&mut self) {
            NOTED.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// An engine written where its image claimed its place lies there, and its last holder
    /// retires its children with the engine whole, then drops it there and then gives the block
    /// back, after the state's owner, which let go first. Turned red by an engine's place outside
    /// the block, by an engine whose last holder gives the block back before it drops the engine
    /// (the drop count would be read after the release), and by a claim taken with
    /// `SharedClaim::in_place` in `taken`, which retires nothing.
    #[test]
    fn an_engine_written_in_its_image_keeps_the_block_until_its_last_holder() {
        static PLAIN: Marking = Marking::new(false);
        let Taken { state, engine } =
            take::<State, Noted>(AnyMemory::of(&PLAIN)).expect("the memory answers");
        let start = state.as_ptr().as_ptr() as usize;
        let at = engine.value().as_ptr() as usize;
        let size = PLAIN.last.load(Ordering::SeqCst);
        let block = start - core::mem::offset_of!(ImageHead<State, Noted>, state);
        assert!(
            (block..block + size).contains(&at),
            "the engine lies in the image"
        );
        // SAFETY: the claim's value is written whole, once.
        let shared = unsafe {
            engine.value().as_ptr().write(Noted(7));
            engine.written()
        };
        drop(state);
        assert_eq!(PLAIN.counts(), (1, 0), "the engine keeps the block");
        let before = NOTED.load(Ordering::SeqCst);
        drop(shared);
        assert_eq!(
            RETIRED.each_ref().map(|at| at.load(Ordering::SeqCst)),
            [8, before + 1],
            "retired whole, before its drop"
        );
        assert_eq!(
            NOTED.load(Ordering::SeqCst),
            before + 1,
            "dropped where it lay"
        );
        assert_eq!(PLAIN.counts(), (1, 1), "then the block goes back");
    }

    /// An image a memory has no room for is refused with the bytes it asked for, the whole
    /// block's (the image's, the arena after it and its rows after that, each on a span's
    /// alignment, where there are some), and one past the address space as too large, having taken
    /// nothing. Turned red by a refusal that names the arena's bytes alone, the head's alone, or
    /// leaves the rows out.
    #[test]
    fn an_image_the_memory_refuses_names_the_whole_blocks_bytes() {
        let head = core::mem::size_of::<ImageHead<State, Engine>>();
        assert_eq!(
            take::<State, Engine>(AnyMemory::of(&NoMemory)).err(),
            Some(ArenaRefused::NoMemory { bytes: head })
        );
        let span = Arena::span(head).expect("a head within the address space");
        assert_eq!(
            rowed::<State, Engine>(0, 100, AnyMemory::of(&NoMemory)).err(),
            Some(ArenaRefused::NoMemory { bytes: span + 100 })
        );
        assert_eq!(
            rowed::<State, Engine>(40, 96, AnyMemory::of(&NoMemory)).err(),
            Some(ArenaRefused::NoMemory {
                bytes: span + 96 + 40
            })
        );
        assert_eq!(
            rowed::<State, Engine>(0, usize::MAX, AnyMemory::of(&NoMemory)).err(),
            Some(ArenaRefused::TooLarge)
        );
        assert_eq!(
            rowed::<State, Engine>(usize::MAX, 96, AnyMemory::of(&NoMemory)).err(),
            Some(ArenaRefused::TooLarge)
        );
    }

    /// The bytes of the tail from `at`, `bytes` long, read while its block stands.
    fn tail_bytes(at: NonNull<u8>, bytes: usize) -> &'static [u8] {
        // SAFETY: the caller reads them while the block stands and nothing writes them.
        unsafe { core::slice::from_raw_parts(at.as_ptr(), bytes) }
    }

    /// The arena of a session whose shape the build fixes and then the rows the build sizes follow
    /// its image's head in the one block, each on a span's alignment, written by none of the take,
    /// and the arena keeps the block while it is held: the block goes back, whole, after the
    /// state's owner, the engine's claim and the arena have all let go. Turned red by rows or an
    /// arena reserved apart, by a tail that starts off a span or inside the head, by rows inside
    /// the arena, by a take that writes the arena or the rows, by an arena over the rows' bytes, or
    /// by one that holds no count.
    #[test]
    fn an_arena_follows_its_image_in_one_block_and_keeps_it() {
        static PLAIN: Marking = Marking::new(false);
        let (Taken { state, engine }, rows, tail) =
            rowed::<State, Engine>(40, 256, AnyMemory::of(&PLAIN)).expect("the memory answers");
        assert_eq!(PLAIN.counts(), (1, 0), "one block");
        let head = core::mem::size_of::<ImageHead<State, Engine>>();
        let span = Arena::span(head).expect("a head within the address space");
        assert_eq!(
            PLAIN.last.load(Ordering::SeqCst),
            span + 256 + 40,
            "image, arena, then its rows"
        );
        let block = state.as_ptr().as_ptr() as usize
            - core::mem::offset_of!(ImageHead<State, Engine>, state);
        assert_eq!(
            tail.at().as_ptr() as usize,
            block + span,
            "the arena after the head"
        );
        assert_eq!(
            rows.as_ptr() as usize,
            block + span + 256,
            "the rows after the arena"
        );
        assert_eq!(tail.at().as_ptr() as usize % ARENA_ALIGN, 0, "on a span");
        assert!(
            tail_bytes(tail.at(), 256 + 40)
                .iter()
                .all(|byte| *byte == MARK),
            "the take wrote the arena"
        );
        assert_eq!(state_bytes(&state), [0; 41], "the state is zero");
        let (arena, hold) = tail.into_arena();
        assert_eq!(arena.bytes(), 256);
        assert!(
            tail_bytes(rows, 40).iter().all(|byte| *byte == MARK),
            "the arena is zeroed alone"
        );
        drop((state, engine, arena));
        assert_eq!(PLAIN.counts(), (1, 0), "the arena keeps the block");
        drop(hold);
        assert_eq!(PLAIN.counts(), (1, 1), "given back once, whole");
    }

    /// The block a build sizes for an image (`block_layout`) is the block its take asks the memory
    /// for, whatever its rows and arena, an arena of fewer bytes than a span among them. Turned red
    /// by a size that leaves out the rows or the head's padding, or the span an arena takes at
    /// least.
    #[test]
    fn the_block_a_build_sizes_for_an_image_is_the_block_its_take_asks() {
        static PLAIN: Marking = Marking::new(false);
        for (rows, bytes) in [(0, 0), (0, 1), (40, 256), (3, 4096), (48, 32)] {
            let taken = rowed::<State, Engine>(rows, bytes, AnyMemory::of(&PLAIN))
                .expect("the memory answers");
            let asked = PLAIN.last.load(Ordering::SeqCst);
            drop(taken);
            assert_eq!(
                block_layout::<State, Engine>(rows, bytes).map(|layout| layout.size()),
                Some(asked),
                "{rows} bytes of rows and an arena of {bytes}"
            );
        }
        assert_eq!(block_layout::<State, Engine>(0, usize::MAX), None);
    }

    /// An arena after an image of a memory said zero lends its tables' cells as the memory gave
    /// them, writing a table's record alone, and the image's state is not written either. Turned
    /// red by an arena that zeroes memory said zero as it is taken (`ImageTail::into_arena`), or
    /// whose tables are written as they are made.
    #[test]
    fn an_arena_of_zeroed_memory_is_written_by_none_of_its_take_or_its_lend() {
        static SAID_ZERO: Marking = Marking::new(true);
        let (taken, rows, tail) = rowed::<State, Engine>(40, 4096, AnyMemory::of(&SAID_ZERO))
            .expect("the memory answers");
        assert_eq!(
            state_bytes(&taken.state),
            [MARK; 41],
            "the take wrote the state"
        );
        assert!(
            tail_bytes(rows, 40).iter().all(|byte| *byte == MARK),
            "the take wrote the rows"
        );
        let at = tail.at();
        let (arena, hold) = tail.into_arena();
        // SAFETY: the one table made lies at the arena's start, inside its 4096 bytes.
        let laid = unsafe { wz_session_core::bounded::Laid::over(&arena, 1024) };
        let cells = laid.byte_cells(wz_session_core::bounded::CellsAt::START, 1008, 3);
        assert_eq!(cells.capacity(), 3, "the table was made");
        let record = wz_session_core::byte_cells::LentByteCells::RECORD_BYTES;
        assert!(
            tail_bytes(at, 4096)[record..]
                .iter()
                .all(|byte| *byte == MARK),
            "the lend wrote the table's cells"
        );
        drop((taken, arena, hold));
        assert_eq!(SAID_ZERO.counts(), (1, 1));
    }

    /// An arena after an image of a memory not said zero is written zero, whole, as it is taken,
    /// so a table its plan laid out is empty in those zeros: made by its shape alone, every cell
    /// free and none past its count. CONTROL: the take left the arena as the memory wrote it.
    /// Turned red by an arena over the tail as the memory gave it (`ImageTail::into_arena`),
    /// whose table's links are the memory's marks, so its cells are not free.
    #[test]
    fn an_arena_of_memory_not_said_zero_is_zeroed_whole_as_it_is_taken() {
        static NOT_ZERO: Marking = Marking::new(false);
        let (taken, _rows, tail) =
            rowed::<State, Engine>(40, 4096, AnyMemory::of(&NOT_ZERO)).expect("the memory answers");
        let at = tail.at();
        assert!(
            tail_bytes(at, 4096).iter().all(|byte| *byte == MARK),
            "CONTROL: the take wrote the arena"
        );
        let (arena, hold) = tail.into_arena();
        assert!(
            tail_bytes(at, 4096).iter().all(|byte| *byte == 0),
            "the arena is zero"
        );
        // SAFETY: the one table made lies at the arena's start, inside its 4096 bytes.
        let laid = unsafe { wz_session_core::bounded::Laid::over(&arena, 1024) };
        let cells = laid.byte_cells(wz_session_core::bounded::CellsAt::START, 1008, 3);
        assert_eq!((cells.capacity(), cells.in_use()), (3, 0));
        let held = [cells.claim(), cells.claim(), cells.claim()];
        assert!(held.iter().all(Option::is_some), "every cell is free");
        assert!(cells.claim().is_none(), "none past the count");
        drop(held);
        drop((taken, arena, hold));
        assert_eq!(NOT_ZERO.counts(), (1, 1));
    }
}
