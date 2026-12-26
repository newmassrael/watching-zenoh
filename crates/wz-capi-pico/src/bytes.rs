// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! `z_bytes_*`, `z_slice_*`, `z_string_*` — the payload value types.
//!
//! `z_bytes_t` is the wire payload (`z_put` / `z_publisher_put` consume it and
//! the subscriber callback reads it back). A subscriber reads a delivered
//! payload the pico way: `z_sample_payload` → `z_bytes_to_slice` →
//! `z_slice_data` / `z_slice_len` (or `z_bytes_to_string` → `z_string_data` /
//! `z_string_len`).
//!
//! bytes holds its payload in the owned value's own words (owned == loaned layout, `loan`
//! is a cast); a slice and a string are a payload of one piece in their own words too, whose start
//! and size are the `{ start, len }` their `loan` hands out, so `z_loaned_string_t` is the same
//! borrowed shape a view string (from `z_keyexpr_as_view_string`) produces.
//!
//! The bytes a payload, a string or a slice holds lie in a block (`Block`): in a library with
//! the process pools, a block of its own bytes from their payload arena (of
//! `HELD_PAYLOAD_BYTES` bytes), so making or copying one allocates nothing
//! once the pools are reserved and is refused with `_Z_ERR_SYSTEM_OUT_OF_MEMORY` when no free
//! block of the arena holds it; in one without, the heap's.

use core::ffi::{c_char, c_void};
use core::ptr::NonNull;

use core::sync::atomic::{fence, AtomicBool, AtomicUsize, Ordering};

use wz_own::ONE_THREAD_LETS_GO;
use wz_session_core::byte_cells::{CellHead, PayloadCell};

use crate::prelude::*;

use crate::abi::{
    z_loaned_bytes_t, z_loaned_slice_t, z_loaned_string_t, z_moved_bytes_t, z_moved_slice_t,
    z_moved_string_t, z_owned_bytes_t, z_owned_slice_t, z_owned_string_t, z_view_slice_t,
    z_view_string_t,
};
use crate::ffi::{guard_val, guarded};
use crate::result::{ZResult, Z_ERR_NULL, Z_OK};

#[cfg(feature = "placed-channels")]
mod reservation;
#[cfg(feature = "placed-channels")]
pub(crate) use reservation::{Claim, Reservation};

/// Where a kept copy lays its bytes: in the slot a claim on a reservation names, or in the arena.
/// Of no size in a build with no entity that reserves, so that its copies pass nothing for it and
/// carry no branch for a slot.
pub(crate) struct LayIn<'a> {
    #[cfg(feature = "placed-channels")]
    slot: Option<&'a mut Claim>,
    #[cfg(not(feature = "placed-channels"))]
    arena: core::marker::PhantomData<&'a mut ()>,
}

impl<'a> LayIn<'a> {
    /// In a block of the arena.
    pub(crate) const ARENA: Self = Self {
        #[cfg(feature = "placed-channels")]
        slot: None,
        #[cfg(not(feature = "placed-channels"))]
        arena: core::marker::PhantomData,
    };

    /// In the slot `claim` names.
    #[cfg(feature = "placed-channels")]
    pub(crate) fn slot(claim: &'a mut Claim) -> Self {
        Self { slot: Some(claim) }
    }

    /// The block of `room` bytes the copy lays its bytes in: `None` when the arena has none free,
    /// or the slot is too short, which its claim records and keeps; never a block of the arena in
    /// a slot's place.
    fn block(self, room: usize) -> Option<Block> {
        #[cfg(feature = "placed-channels")]
        if let Some(claim) = self.slot {
            return claim.fill(room);
        }
        Block::with_room(room, 0)
    }
}

// --- payloads -------------------------------------------------------------

/// The caller's deleter and the buffer it releases: `deleter(value, context)`
/// runs ONCE, when the last holder of the bytes it releases goes (pico's
/// `_z_delete_context_t`, run by `_z_slice_clear`).
///
/// A `None` deleter is pico's "static": the caller keeps the buffer and nothing
/// is released.
pub(crate) struct Release {
    deleter: Option<unsafe extern "C" fn(*mut c_void, *mut c_void)>,
    value: *mut c_void,
    context: *mut c_void,
}

impl Release {
    /// Release `value` through `deleter` when this drops.
    pub(crate) fn new(
        deleter: Option<unsafe extern "C" fn(*mut c_void, *mut c_void)>,
        value: *mut c_void,
        context: *mut c_void,
    ) -> Self {
        Self {
            deleter,
            value,
            context,
        }
    }
}

impl Drop for Release {
    fn drop(&mut self) {
        if let Some(deleter) = self.deleter.take() {
            // SAFETY: the deleter is the caller's, handed over with the buffer
            // it releases and with the promise pico's contract makes — that it
            // may be called once, with exactly these two arguments.
            unsafe { deleter(self.value, self.context) };
        }
    }
}

/// No room for an owned value's bytes, or for its place: what a constructor or a copy of a payload,
/// a string or a slice meets when no free block of the process pools' payload arena holds it, or
/// the pool of its kind has no slot free; the call answers `_Z_ERR_SYSTEM_OUT_OF_MEMORY` and leaves its output null.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct NoRoom;

impl NoRoom {
    /// The code a door answers for it.
    pub(crate) const fn code(self) -> ZResult {
        crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY
    }
}

/// `value` in a box of its own, or [`NoRoom`] with `value` let go of when the heap refuses the
/// box: what every door that boxes an object it hands the program asks, so a full heap is answered
/// as zenoh-pico answers its failed `malloc` and never ends the program. Laid out as
/// `Box::new(value)` lays it out, so the box is dropped and freed as any other is.
pub(crate) fn try_box<T>(value: T) -> Result<Box<T>, NoRoom> {
    let write = |at: NonNull<T>| {
        // SAFETY: the place `try_box_in` hands is valid for writes of a `T` and holds none.
        unsafe { at.as_ptr().write(value) }
    };
    // SAFETY: `write` leaves `value` in the place it is handed.
    unsafe { try_box_in(write) }
}

/// The value `make` writes in a box of its own, where it stays, or [`NoRoom`] when the heap
/// refuses the box, with `make` not called: what a value holding a lock is made in, its locks
/// made there ([`wz_platform::os::mutex_in`]). Laid out as [`try_box`] lays a box out.
///
/// # Safety
/// `make` leaves a valid `T` in the place it is handed, which is valid for writes of one, aligned
/// for it and holds none.
pub(crate) unsafe fn try_box_in<T>(make: impl FnOnce(NonNull<T>)) -> Result<Box<T>, NoRoom> {
    let at = crate::object::take(core::alloc::Layout::new::<T>())
        .ok_or(NoRoom)?
        .cast::<T>();
    make(at);
    // SAFETY: `at` is a block of `T`'s layout from the global allocator (or the aligned place of
    // a value of no bytes), this call's alone, which `make` wrote whole (the caller's contract)
    // before the box owns it.
    Ok(unsafe { Box::from_raw(at.as_ptr()) })
}

/// The head of a block of payload storage, which its contents follow.
///
/// wz's payload model was an owning `Vec<u8>` with a deep-copying `Clone`, and
/// that is not what zenoh-pico's is: its constructors that take a caller's
/// buffer ALIAS it, its moves take over the allocation they are given, its
/// payload clone SHARES the storage, and the caller's deleter runs when the
/// last holder is dropped. All four are observable from C (pointer identity,
/// mutation through the alias, the deleter's timing), and
/// `pico_bytes_alias_twice_and_diff` measures each against the real library.
/// A block therefore holds one of two things, bytes of its own or the record of
/// the caller's ([`Alias`]), and its holders share it by the count in its head,
/// as zenoh-pico's arc-slices share theirs.
#[repr(C, align(16))]
struct BlockHead {
    /// The holders of the block.
    refs: AtomicUsize,
    /// The bytes after the head, with [`ALIAS`] set when they hold an [`Alias`]: the size word of
    /// the payload arena's block (`wz_heap::tlsf`), which writes it with the holder's bits when the
    /// block is taken ([`Block::with_room`]) and marks it in its low bits ([`ARENA_BITS`]) when the
    /// block before it is given back, so a holder only reads it, as an atomic one.
    room: AtomicUsize,
}

/// The bytes of a block's head, after which its contents lie aligned to 16.
pub(crate) const HEAD: usize = core::mem::size_of::<BlockHead>();

/// The low bits of a block's [`BlockHead::room`], the arena's own; a receive buffer's room is a
/// whole number of heads (`wz_session_core::byte_cells::CellHead`), so they are clear there.
const ARENA_BITS: usize = wz_heap::tlsf::GRANULE - 1;

// The arena's block is read as a block's: its head is one, its size word the head's second, and the
// holder's bits are among those the arena leaves to its holder.
const _: () = assert!(
    HEAD == wz_heap::tlsf::GRANULE
        && core::mem::offset_of!(BlockHead, room) == wz_heap::tlsf::SIZE_WORD_AT
        && (ALIAS | RECEIVE | TABLE | RESERVED) & (usize::MAX >> wz_heap::tlsf::HOLDER_BITS) == 0
);

/// Set in [`BlockHead::room`] when the block holds the record of the caller's bytes.
const ALIAS: usize = 1 << (usize::BITS - 1);

/// Set in [`BlockHead::room`] when the block is a chain's table ([`Block::table_for`]): its last
/// holder lets go of the pieces it holds.
const TABLE: usize = 1 << (usize::BITS - 3);

/// Set in [`BlockHead::room`] when the block is a slot of a reservation ([`Reservation`]): its last
/// holder gives it back to the reservation its last word names, never to the arena.
const RESERVED: usize = 1 << (usize::BITS - 4);

/// Set in [`BlockHead::room`] when the block is a receive buffer of a session's pool, laid out
/// behind the same head (`wz_session_core::byte_cells::CellHead`): a payload a link lent from it
/// holds a share of it, and its last holder gives it back to its pool, never to this one.
const RECEIVE: usize = wz_session_core::byte_cells::RECEIVE_CELL;

// A receive buffer's head is read as a block's: the two are one layout.
const _: () = assert!(
    core::mem::size_of::<BlockHead>() == wz_session_core::byte_cells::CELL_HEAD
        && core::mem::align_of::<BlockHead>() == wz_session_core::byte_cells::CELL_HEAD
        && ALIAS != RECEIVE
        && TABLE & (ALIAS | RECEIVE) == 0
        && RESERVED & (ALIAS | RECEIVE | TABLE) == 0
);

/// The CALLER'S bytes, described and not copied, with the caller's promise to
/// release them (or not to, for a static buffer) through `_release`.
struct Alias {
    start: *const u8,
    len: usize,
    _release: Release,
}

/// A block of at least `bytes` bytes aligned to 16 from the payload arena, marked with `kind`,
/// and the bytes it has; `None` when the arena has no free block that large.
fn take_block(bytes: usize, kind: usize) -> Option<(NonNull<u8>, usize)> {
    #[cfg(test)]
    match block_tests::BLOCKS.get() {
        block_tests::Blocks::Pools => {}
        block_tests::Blocks::Refused => return None,
        block_tests::Blocks::Arena => return block_tests::arena_block(bytes, kind),
    }
    crate::process_pool::take_block(bytes, kind)
}

/// Give back a block [`take_block`] handed out.
///
/// # Safety
/// `at` and `bytes` are a block [`take_block`] handed out, given back once.
unsafe fn give_back_block(at: NonNull<u8>, bytes: usize) {
    // A pool's block is found by its address; its bytes are the heap's to know.
    let _ = bytes;
    let given = crate::process_pool::give_back(at);
    #[cfg(test)]
    if !given {
        // SAFETY: a block no pool holds is one a test's own arena took.
        let in_arena = unsafe { block_tests::give_back_to_arena(at) };
        debug_assert!(in_arena, "a test's block goes back to its own arena");
        return;
    }
    debug_assert!(given, "a payload block goes back to the pool it lies in");
}

/// Lend `use_area` an area of `len` bytes, zeroed, in a block of the payload pools, given back when
/// it returns: room for a text whose length is known only once it has been counted
/// (`wz_session_core::text_out::SliceText`), which no frame of the caller's stack is sized for.
/// `NoRoom` when there is no block that large.
#[cfg(feature = "admin-space")]
pub(crate) fn lend_area<R>(len: usize, use_area: impl FnOnce(&mut [u8]) -> R) -> Result<R, NoRoom> {
    Block::lend_room(len, use_area).ok_or(NoRoom)
}

/// One holder's share of a block: a payload's storage, or a string's or a slice's that payloads
/// made over it share, or an encoding's kept schema. The last share let go runs the caller's
/// release, for the record of an alias, and gives the block back.
#[repr(transparent)]
pub(crate) struct Block {
    head: NonNull<BlockHead>,
}

// SAFETY: a block's own bytes are written only while it has one holder ([`Block::write`]), an
// alias's are the caller's, which pico's contract keeps valid and unchanged until the release
// runs, and the count of its holders is atomic.
unsafe impl Send for Block {}
unsafe impl Sync for Block {}

impl Block {
    /// A block with room for `room` bytes of its own after its head, marked with `kind` (`0`,
    /// [`ALIAS`] or [`TABLE`]), this its one holder; `None` when there is no such block. The
    /// mark is written with the room when the arena hands the block out, as the arena may mark the
    /// same word later. Never inlined: every block a door makes is taken here, and the pools' lock
    /// and arena inlined at each door is several times the call.
    #[inline(never)]
    pub(crate) fn with_room(room: usize, kind: usize) -> Option<Self> {
        let (at, _) = take_block(HEAD.checked_add(room)?, kind)?;
        let head = at.cast::<BlockHead>();
        // SAFETY: the block is aligned to 16, its holders' word nobody else's; its room the arena
        // wrote when it handed the block out, and may mark meanwhile, so it is left as it is.
        unsafe { core::ptr::addr_of_mut!((*head.as_ptr()).refs).write(AtomicUsize::new(1)) };
        Some(Self { head })
    }

    /// One block holding the bytes of each of `parts` one after another, the start of each written
    /// to the entry of `starts` at its index: the one copy a value kept past its callback makes of
    /// what was lent to it, each part one piece or a lent chain, which then reads its parts there.
    /// The block is the slot `into` claimed where there is a claim, and taken from the arena where
    /// there is none. `None` when there is no room for all of them: no free block of the arena, or
    /// a slot too short, which the claim records and keeps; never a block of the arena in a slot's
    /// place.
    // Out of line where a reply may be lent walked, which only a cache of the session's own lends:
    // a kept sample, a kept query and such a reply lay their parts through this one body.
    #[cfg_attr(feature = "advanced", inline(never))]
    pub(crate) fn laid(
        parts: &[&ByteBuf],
        starts: &mut [*const u8],
        into: LayIn<'_>,
    ) -> Option<Self> {
        let room = parts
            .iter()
            .try_fold(0usize, |sum, part| sum.checked_add(part.len()))?;
        let block = into.block(room)?;
        let mut at = 0usize;
        for (part, start) in parts.iter().zip(starts.iter_mut()) {
            let place = block.contents().wrapping_add(at);
            *start = place.cast_const();
            // SAFETY: a new block, of one holder, with room for every part after the ones before,
            // apart from the parts' bytes, and nothing else reads or writes its room meanwhile.
            let len = unsafe { part.copy_to(0, place, part.len()) };
            at = at.saturating_add(len);
        }
        Some(block)
    }

    /// One block holding each of `parts` copied one after another, and a string's NUL after them
    /// where `terminated`; `None` when there is no room for all of them.
    fn copy_of_parts(parts: &[&[u8]], terminated: bool) -> Option<Self> {
        let room = parts
            .iter()
            .try_fold(usize::from(terminated), |sum, part| {
                sum.checked_add(part.len())
            })?;
        let mut block = Self::with_room(room, 0)?;
        let mut at = 0usize;
        for part in parts {
            // SAFETY: a new block, of one holder, with room for every part after the ones before.
            unsafe { block.write(at, part) };
            at = at.saturating_add(part.len());
        }
        if terminated {
            // SAFETY: as above, the room counted the terminator after the parts.
            unsafe { block.write(at, &[0]) };
        }
        Some(block)
    }

    /// Lend `use_area` the first `len` bytes of a new block, zeroed, the block given back when it
    /// returns.
    #[cfg(feature = "admin-space")]
    fn lend_room<R>(len: usize, use_area: impl FnOnce(&mut [u8]) -> R) -> Option<R> {
        let block = Self::zeroed(len)?;
        // SAFETY: a new block, of one holder, whose first `len` bytes are written, lent only for
        // the call, which the block outlives.
        Some(use_area(unsafe {
            core::slice::from_raw_parts_mut(block.contents(), len)
        }))
    }

    /// A new block whose first `len` bytes are zero; `None` when there is no room for one.
    #[cfg(any(feature = "admin-space", feature = "connectivity"))]
    fn zeroed(len: usize) -> Option<Self> {
        let block = Self::with_room(len, 0)?;
        // SAFETY: a new block, of one holder, with room for `len` bytes of its own.
        unsafe { core::ptr::write_bytes(block.contents(), 0, len) };
        Some(block)
    }

    /// The share of the block whose own bytes start at `start`: for a value whose layout has a word
    /// for its bytes and none for their block ([`ByteBuf::into_start`]).
    ///
    /// # Safety
    /// `start` is where a block's own bytes start, of which the caller holds a share the answer
    /// takes over.
    pub(crate) unsafe fn of_start(start: NonNull<u8>) -> Self {
        Self {
            // SAFETY: the caller's: the block's head lies right before its contents.
            head: unsafe { start.sub(HEAD) }.cast::<BlockHead>(),
        }
    }

    /// A block holding the record of the caller's `len` bytes at `start`, which `release` lets
    /// go when the last holder goes; with no room for one, the release is handed back.
    ///
    /// # Safety
    /// As [`ByteBuf::aliased`].
    unsafe fn alias(start: *const u8, len: usize, release: Release) -> Result<Self, Release> {
        let Some(block) = Self::with_room(core::mem::size_of::<Alias>(), ALIAS) else {
            return Err(release);
        };
        block.contents().cast::<Alias>().write(Alias {
            start,
            len,
            _release: release,
        });
        Ok(block)
    }

    fn head(&self) -> &BlockHead {
        // SAFETY: the head lives as long as a holder does.
        unsafe { self.head.as_ref() }
    }

    /// The block's room word, flags and all.
    fn room_word(&self) -> usize {
        self.head().room.load(Ordering::Relaxed)
    }

    fn is_alias(&self) -> bool {
        self.room_word() & ALIAS != 0
    }

    /// Whether the block is a session's receive buffer ([`RECEIVE`]), whose bytes its link writes
    /// and no holder here.
    fn is_receive(&self) -> bool {
        self.room_word() & RECEIVE != 0
    }

    /// Whether the block is a chain's table ([`TABLE`]).
    fn is_table(&self) -> bool {
        self.room_word() & TABLE != 0
    }

    /// The bytes of the block after its head.
    pub(crate) fn room(&self) -> usize {
        self.room_word() & !(ALIAS | RECEIVE | TABLE | RESERVED | ARENA_BITS)
    }

    /// Whether the block is a slot of a reservation ([`RESERVED`]).
    #[cfg(feature = "placed-channels")]
    fn is_reserved(&self) -> bool {
        self.room_word() & RESERVED != 0
    }

    /// A chain's table with room for at least `pieces` pieces, holding none, this its one holder;
    /// `None` when there is no such block. Its own room is a count word, the count of its pieces, and
    /// the pieces after it.
    fn table_for(pieces: usize) -> Option<Self> {
        let block = Self::with_room(pieces.checked_mul(PIECE)?.checked_add(WORD)?, TABLE)?;
        // SAFETY: a new block, of one holder, with room for the count word, aligned for it.
        unsafe { block.count_word().write(0) };
        Some(block)
    }

    /// A table's count word.
    fn count_word(&self) -> *mut usize {
        self.contents().cast::<usize>()
    }

    /// Where a table's pieces lie, after its count word.
    fn pieces_at(&self) -> *mut ByteBuf {
        // SAFETY: a table's room holds the count word and the pieces after it.
        unsafe { self.contents().add(WORD).cast::<ByteBuf>() }
    }

    /// How many pieces a table has room for.
    fn capacity(&self) -> usize {
        self.room().saturating_sub(WORD).wrapping_div(PIECE)
    }

    /// Move the pieces of `from` into a table from its piece `at` on: a payload of one piece is its
    /// piece, those of a chain whose table no other holder reads are moved out of it, and each of a
    /// chain another holder reads is shared ([`Self::share_in`]). A table grown and an append both
    /// take their pieces here. Refused for a share, `from` is as it was and the count names those
    /// written before it.
    ///
    /// # Safety
    /// The block is a table of this one holder, whose count is `at`, with room for the pieces of
    /// `from` past it.
    unsafe fn take_in(&self, at: usize, from: &mut ByteBuf) -> Result<(), NoRoom> {
        let (to, count) = (self.pieces_at().wrapping_add(at), self.count_word());
        match from.table() {
            // SAFETY: the old table is its holder's alone, so its pieces are moved, and the count
            // it is left with keeps none of them, so letting it go lets none go; the caller's room.
            Some(old) if old.is_unique() => unsafe {
                let moved = old.count_word().read();
                core::ptr::copy_nonoverlapping(old.pieces_at(), to, moved);
                count.write(at.wrapping_add(moved));
                old.count_word().write(0);
            },
            // SAFETY: the caller's.
            Some(_) => unsafe { self.share_in(at, from.piece_bufs())? },
            None if from.size() != 0 => {
                // SAFETY: the caller's: room for the one piece.
                unsafe {
                    to.write(core::mem::take(from));
                    count.write(at.wrapping_add(1));
                }
            }
            None => {}
        }
        Ok(())
    }

    /// Write a share of each of `pieces` into a table from its piece `at` on, its count naming
    /// each once it is written. Refused for a share, the count names those written before it.
    ///
    /// # Safety
    /// The block is a table of this one holder, whose count is `at`, with room for `pieces` past
    /// it.
    unsafe fn share_in(&self, at: usize, pieces: &[ByteBuf]) -> Result<(), NoRoom> {
        let (slots, count) = (self.pieces_at(), self.count_word());
        let mut n = at;
        for piece in pieces {
            let share = piece.try_clone()?;
            // SAFETY: the caller's: room for the piece past the `n` the count names.
            unsafe {
                slots.add(n).write(share);
                n = n.wrapping_add(1);
                count.write(n);
            }
        }
        Ok(())
    }

    /// Let a table's pieces past its first `keep` go, once, its count left at `keep`. Out of
    /// line: a table's last holder, a writer cut back and an append refused all end here.
    ///
    /// # Safety
    /// The block is a table whose pieces are this holder's to let go (its one holder, or its last),
    /// and `keep` is at most its count.
    #[inline(never)]
    unsafe fn let_go_past(&self, keep: usize) {
        let held = self.count_word().read();
        self.count_word().write(keep);
        core::ptr::drop_in_place(core::ptr::slice_from_raw_parts_mut(
            self.pieces_at().add(keep),
            held.wrapping_sub(keep),
        ));
    }

    /// Where the contents start.
    pub(crate) fn contents(&self) -> *mut u8 {
        // SAFETY: the contents follow the head inside the block.
        unsafe { self.head.as_ptr().cast::<u8>().add(HEAD) }
    }

    /// Where the bytes the block holds start, and at most how many there are: its own room, or the
    /// caller's bytes its record describes. Which of them are written is its holders' to know.
    fn span(&self) -> (*const u8, usize) {
        if self.is_alias() {
            // SAFETY: an alias block holds its record from its making to its last holder.
            let alias = unsafe { &*self.contents().cast::<Alias>() };
            (alias.start, alias.len)
        } else {
            (self.contents().cast_const(), self.room())
        }
    }

    /// Write `bytes` at `at` of the block's own room.
    ///
    /// # Safety
    /// This is the block's one holder, the block holds bytes of its own, and `at + bytes.len()` is
    /// within its room.
    unsafe fn write(&mut self, at: usize, bytes: &[u8]) {
        debug_assert!(
            !self.is_alias()
                && at
                    .checked_add(bytes.len())
                    .is_some_and(|end| end <= self.room())
        );
        core::ptr::copy_nonoverlapping(bytes.as_ptr(), self.contents().add(at), bytes.len());
    }

    /// A holder of the receive buffer the payload at `at` lies in, which `cell` names, read there by
    /// a holder that keeps it rather than copy it; `None` where the buffer is not to be shared
    /// ([`PayloadCell::head`]) and as [`Self::share`] answers it: the holder copies.
    // Out of line: one body for a clone and for a sample kept, neither of which a Push handed runs.
    #[inline(never)]
    pub(crate) fn share_of_cell(cell: PayloadCell<'_>, at: *const u8) -> Option<Self> {
        // SAFETY: a table that names itself counts by the core's atomic, as `AtomicBool` does.
        let head = unsafe { cell.head::<AtomicBool>(at) }?;
        // The cell is named while the read that lent it holds a count of the buffer, so the
        // borrowed head counts one more holder and is not let go of here.
        core::mem::ManuallyDrop::new(Self { head: head.cast() }).share()
    }

    /// The receive buffer this holds a share of, as a sample that keeps the share names it.
    pub(crate) fn payload_cell(&self) -> PayloadCell<'static> {
        PayloadCell::of_head(self.head.cast::<CellHead<AtomicUsize>>())
    }

    /// The table this names a receive buffer by, where it is the word of a lent payload's cell and
    /// no head ([`ByteBuf::lent_in`]).
    fn by_table(&self) -> Option<PayloadCell<'_>> {
        // SAFETY: a head is aligned to 16, so a word with a low bit set is a lent payload's cell,
        // whose table stands while the payload is lent.
        unsafe { PayloadCell::by_table(self.head.cast::<u8>()) }
    }

    /// Another holder of the block; `None` when its holders are past half the address space, a
    /// share leaked in a loop, which `Arc` aborts the process for and a payload is refused for.
    pub(crate) fn share(&self) -> Option<Self> {
        let refs = &self.head().refs;
        if ONE_THREAD_LETS_GO {
            let held = refs.load(Ordering::Relaxed);
            if held > isize::MAX as usize {
                return None;
            }
            refs.store(held.saturating_add(1), Ordering::Relaxed);
            return Some(Self { head: self.head });
        }
        let before = refs.fetch_add(1, Ordering::Relaxed);
        if before > isize::MAX as usize {
            refs.fetch_sub(1, Ordering::Relaxed);
            return None;
        }
        Some(Self { head: self.head })
    }

    /// Whether this is the block's one holder.
    fn is_unique(&self) -> bool {
        self.head().refs.load(Ordering::Acquire) == 1
    }
}

impl Drop for Block {
    // Out of line: every holder's drop and every refused copy's unwinding lets a block go, and the
    // body inlined at each of them is several times the call.
    #[inline(never)]
    fn drop(&mut self) {
        // Read while this holder stands: a receive buffer is its pool's again once its count is 0,
        // and the claim that takes it there writes its head.
        let receive = self.is_receive();
        let refs = &self.head().refs;
        // Read and written apart where the library's calls alone, one at a time, let go of counts,
        // as the counts of a session's memory are (`wz_own::DynCount`).
        let before = if ONE_THREAD_LETS_GO {
            let held = refs.load(Ordering::Relaxed);
            refs.store(held.wrapping_sub(1), Ordering::Relaxed);
            held
        } else {
            refs.fetch_sub(1, Ordering::Release)
        };
        if before != 1 || receive {
            return;
        }
        if !ONE_THREAD_LETS_GO {
            fence(Ordering::Acquire);
        }
        #[cfg(feature = "placed-channels")]
        if self.is_reserved() {
            // SAFETY: a slot of a reservation, whose last holder this was.
            unsafe { reservation::give_back(self) };
            return;
        }
        // The room is what the block took past its head, so the sum is the bytes it took.
        let bytes = HEAD.saturating_add(self.room());
        if self.is_alias() {
            // SAFETY: the last holder lets the record go once, which runs the caller's release.
            unsafe { core::ptr::drop_in_place(self.contents().cast::<Alias>()) };
        } else if self.is_table() {
            // SAFETY: the last holder of a table lets the pieces its count word names go once.
            unsafe { self.let_go_past(0) };
        }
        // SAFETY: the block was taken with `bytes` bytes and no holder is left.
        unsafe { give_back_block(self.head.cast::<u8>(), bytes) };
    }
}

/// The `len` bytes at `start`, none when `len` is zero.
///
/// # Safety
/// `start` is null only with `len` zero, and the `len` bytes there are written and live while
/// they are read.
#[cfg(test)]
unsafe fn lent_bytes<'a>(start: *const u8, len: usize) -> &'a [u8] {
    if len == 0 {
        &[]
    } else {
        core::slice::from_raw_parts(start, len)
    }
}

/// Behind a `z_owned_bytes_t`, in the value's own words: a payload of ONE PIECE or a CHAIN of them,
/// as zenoh-pico's `_z_bytes_t` is a vector of slices.
///
/// - One piece: `start` and the size, in the block it holds a share of, in its lender's bytes
///   ([`ByteBuf::lent`], [`ByteBuf::standing`]), or none. Every payload a door makes from the
///   caller's bytes, a received one and an empty one is this, as zenoh-pico's is one slice or none.
/// - A chain ([`MARKED`]): its block is its table ([`Block::table_for`]), a block of the payload
///   pools holding the count of its pieces and the pieces, each a payload of one piece holding a
///   share of its own block. A writer's append moves a payload's pieces in
///   ([`ChainWriter::append`]), so three payloads appended are three pieces a program walks with
///   `z_bytes_get_slice_iterator`, as it walks zenoh-pico's three slices, and no byte is copied to
///   join them.
///
/// The payload is three words, so the owned bytes value holds it in its own words
/// ([`store_bytes`]) and needs no place of its own: making, moving and letting one go
/// takes no lock.
///
/// A clone SHARES the block, a chain's table and with it its pieces ([`ByteBuf::try_clone`]), as
/// pico's `z_bytes_clone` shares the slices; a copy is asked for by name ([`ByteBuf::copied`]), and
/// a writer that writes into shared or aliased bytes copies them first. A LENT payload
/// ([`ByteBuf::lent`]) has no block to share, so its clone is a copy; one over bytes that no
/// deleter releases ([`ByteBuf::standing`]) reads on where they lie. Every one that takes a block
/// can be refused one ([`NoRoom`]).
#[repr(C)]
pub(crate) struct ByteBuf {
    /// Where the bytes of a payload of one piece start: in the block it holds a share of, or in its
    /// lender's bytes ([`ByteBuf::lent`], [`ByteBuf::standing`]); dangling for none and for a
    /// chain. Read with the size and nothing else, so reading a piece has no branch on where it is
    /// held.
    start: NonNull<u8>,
    /// How many bytes the payload is, [`MARKED`] where it is a chain or holds no block and its bytes
    /// stand: shorter than the block's room for a payload made over a
    /// string, whose terminator it does not carry, and for a writer's, which grows into it.
    extent: usize,
    /// The block the payload holds a share of, let go with it: its bytes', or a chain's table; none
    /// for an empty payload and for one whose bytes are its lender's.
    block: Option<Block>,
}

/// Set in [`ByteBuf::extent`] of a payload whose block, or whose want of one, says more than its
/// words do. One that holds a block is a chain, the block its table; one that holds none reads bytes
/// that stand for as long as any holder reads them ([`ByteBuf::standing`]), where a lent one's stand
/// until it is let go of. A chain always holds its table, so the two never meet in one payload.
const MARKED: usize = 1 << (usize::BITS - 1);

/// The most bytes a payload counts beside its mark: the most any object has (`isize::MAX`). A longer
/// length is refused where one is given or counted: kept, its high bit would read as the mark.
const LEN_MAX: usize = !MARKED;

/// The bytes of two runs counted together, each at most [`LEN_MAX`]; refused past it, which the
/// pieces of a chain can come to though no object is as long, since many may read one block.
fn counted(first: usize, second: usize) -> Result<usize, NoRoom> {
    let sum = first.wrapping_add(second);
    if sum > LEN_MAX {
        return Err(NoRoom);
    }
    Ok(sum)
}

/// The bytes of a table's count word, after which its pieces lie.
const WORD: usize = core::mem::size_of::<usize>();

/// The bytes of a piece in a table: a payload of one piece.
const PIECE: usize = core::mem::size_of::<ByteBuf>();

// SAFETY: a lent payload's bytes are its lender's, valid and unchanged for as long as the payload
// lives (`ByteBuf::lent`); nothing writes through `start` but the one holder of an own block
// ([`Block::write`]), so the pointer is shared between threads exactly as the lender's reference
// or the block would be. A block is `Send` and `Sync` on its own.
unsafe impl Send for ByteBuf {}
unsafe impl Sync for ByteBuf {}

/// The pieces of a payload, each a payload of one piece, as a run of bytes walks them
/// ([`ByteBuf::lend_run`]), and how many bytes they are.
struct PieceWalk<'a>(&'a [ByteBuf], usize);

impl wz_session_core::byte_run::RunWalk for PieceWalk<'_> {
    fn len(&self) -> usize {
        self.1
    }

    fn each(&self, mut f: wz_session_core::byte_run::WalkBytes<'_>) {
        for piece in self.0 {
            f.call(piece.one());
        }
    }
}

/// What one walk of a payload's pieces reads ([`ByteBuf::read`]): it passes `skip` pieces, or
/// `skip` bytes, then copies up to `max` bytes to `out` piece after piece, or, with no `out`,
/// finds the piece it starts in (`whole`) or the `max` bytes it starts at where they lie in one
/// piece. Each reader of more than one piece is one of these, read by one body.
struct Reading {
    /// The pieces (`whole`) or the bytes still to pass before the reading starts.
    skip: usize,
    /// Whether `skip` counts pieces, and what is found is the whole piece the reading starts in.
    whole: bool,
    /// Where the bytes are copied to; null for a reading that finds them where they lie.
    out: *mut u8,
    /// The most bytes copied, or the bytes found in one piece.
    max: usize,
    /// The bytes copied so far.
    copied: usize,
    /// The bytes found where they lie, as their start and length.
    found: Option<(*const u8, usize)>,
}

impl Reading {
    fn new(skip: usize, whole: bool, out: *mut u8, max: usize) -> Self {
        Self {
            skip,
            whole,
            out,
            max,
            copied: 0,
            found: None,
        }
    }

    /// Read one piece; `false` once the reading is done. Out of line: a chain's pieces and a lent
    /// chain's slices are both read here.
    #[inline(never)]
    fn step(&mut self, bytes: &[u8]) -> bool {
        let passed = if self.whole { 1 } else { bytes.len() };
        if self.skip >= passed {
            self.skip = self.skip.wrapping_sub(passed);
            return true;
        }
        let here = if self.whole {
            bytes
        } else {
            bytes.get(self.skip..).unwrap_or_default()
        };
        self.skip = 0;
        if self.out.is_null() {
            let found = if self.whole {
                Some(here)
            } else {
                here.get(..self.max)
            };
            self.found = found.map(|run| (run.as_ptr(), run.len()));
            return false;
        }
        // `copied` never passes `max`: each run is cut to what is left of it.
        let run = here
            .get(..self.max.wrapping_sub(self.copied))
            .unwrap_or(here);
        // SAFETY: the copier's (`ByteBuf::copy_to`): `out` has room for `max` bytes, apart from
        // the payload's.
        unsafe {
            core::ptr::copy_nonoverlapping(run.as_ptr(), self.out.add(self.copied), run.len());
        }
        self.copied = self.copied.wrapping_add(run.len());
        self.copied < self.max
    }
}

impl core::fmt::Debug for ByteBuf {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ByteBuf")
            .field("len", &self.size())
            .field("pieces", &self.pieces())
            .finish()
    }
}

impl Default for ByteBuf {
    fn default() -> Self {
        Self::new()
    }
}

/// Where the bytes of `block` start, dangling for an alias of none.
fn block_start(block: &Block) -> NonNull<u8> {
    NonNull::new(block.span().0.cast_mut()).unwrap_or(NonNull::dangling())
}

impl ByteBuf {
    /// An empty payload, of no piece, which holds no block.
    pub(crate) const fn new() -> Self {
        Self {
            start: NonNull::dangling(),
            extent: 0,
            block: None,
        }
    }

    /// The first `len` bytes of `block`, which this payload holds a share of.
    fn over(block: Block, len: usize) -> Self {
        Self {
            start: block_start(&block),
            extent: len,
            block: Some(block),
        }
    }

    /// The `len` bytes `fill` writes in a block of their own, handed to it zero.
    #[cfg(feature = "connectivity")]
    pub(crate) fn filled(len: usize, fill: impl FnOnce(&mut [u8])) -> Result<Self, NoRoom> {
        let block = Block::zeroed(len).ok_or(NoRoom)?;
        // SAFETY: a new block, of one holder, whose first `len` bytes are written, lent only for
        // the call, which the block outlives.
        fill(unsafe { core::slice::from_raw_parts_mut(block.contents(), len) });
        Ok(Self::over(block, len))
    }

    /// Where the bytes of a payload of one piece start, its share of their block kept by that
    /// address alone until [`Block::of_start`] takes it over.
    #[cfg(feature = "connectivity")]
    pub(crate) fn into_start(self) -> NonNull<u8> {
        core::mem::ManuallyDrop::new(self).start
    }

    /// A payload holding a copy of `bytes` in a block of its own. Never inlined: every door that
    /// copies the caller's bytes into a payload, a slice or a string calls this one body.
    #[inline(never)]
    pub(crate) fn copy_of(bytes: &[u8]) -> Result<Self, NoRoom> {
        // SAFETY: the lent payload is let go before this returns, and `bytes` outlive it.
        unsafe { Self::lent(bytes) }.copy_range(0, bytes.len(), false)
    }

    /// A payload holding each of `parts` copied one after another in one block of its own: a
    /// message a sender writes in parts, a header beside a chunk lent from the caller's bytes,
    /// made one payload with no area to join them in first, and a one-shot serialization's length
    /// beside its run.
    pub(crate) fn copy_of_parts(parts: &[&[u8]]) -> Result<Self, NoRoom> {
        let len = parts
            .iter()
            .try_fold(0usize, |sum, part| sum.checked_add(part.len()))
            .ok_or(NoRoom)?;
        if len == 0 {
            return Ok(Self::new());
        }
        let block = Block::copy_of_parts(parts, false).ok_or(NoRoom)?;
        Ok(Self::over(block, len))
    }

    /// A payload that DESCRIBES the caller's `len` bytes at `start` and lets
    /// `release` return them when the last holder is dropped. Refused, the release runs at once,
    /// as pico's transfer of the caller's buffer is unconditional once the call is made.
    ///
    /// Never inlined, as [`Self::copy_of`]: every door that takes over the caller's buffer calls
    /// this one body.
    ///
    /// # Safety
    /// `start` must be null or dangling with `len == 0`, or point at `len` readable bytes
    /// that stay valid and unchanged until `release` has run.
    #[inline(never)]
    pub(crate) unsafe fn aliased(
        start: *const u8,
        len: usize,
        release: Release,
    ) -> Result<Self, NoRoom> {
        let block = Block::alias(start, len, release).map_err(|release| {
            drop(release);
            NoRoom
        })?;
        Ok(Self::over(block, len))
    }

    /// A payload that describes the caller's `len` bytes at `start`, which no deleter releases
    /// (pico's "static"): it takes no block of a pool, so making it cannot be refused, and neither
    /// can its clone.
    ///
    /// # Safety
    /// As [`Self::aliased`], the bytes valid and unchanged for as long as any holder reads them.
    unsafe fn standing(start: NonNull<u8>, len: usize) -> Self {
        Self {
            start,
            extent: len | MARKED,
            block: None,
        }
    }

    /// A payload that READS `bytes` where they lie and allocates nothing: a sample's payload
    /// handed to a callback, read where the session delivered it. What may outlive the bytes is
    /// given a copy: a clone, and the storage a slice or a string takes over.
    ///
    /// # Safety
    /// `bytes` stay valid and unchanged until this payload is dropped.
    pub(crate) unsafe fn lent(bytes: &[u8]) -> Self {
        Self {
            start: NonNull::from(bytes).cast::<u8>(),
            extent: bytes.len(),
            block: None,
        }
    }

    /// The payload that takes over what an owned slice or string held. One with no block describes
    /// bytes no deleter releases, so it stands.
    fn taken_over(mut self) -> Self {
        if self.block.is_none() {
            self.extent |= MARKED;
        }
        self
    }

    /// An empty string's payload: no bytes, its start at the library's terminator, which the
    /// pointer reaches whole, as a C reader of the view reads it.
    fn empty_text() -> Self {
        Self {
            start: NonNull::from(&EMPTY_C_STRING).cast::<u8>(),
            extent: 0,
            block: None,
        }
    }

    /// A lent payload ([`Self::lent`]) whose bytes lie in the receive buffer `cell` names, when one
    /// is named: its clone takes a share of that buffer ([`Self::try_clone`]) and copies no byte.
    /// The payload counts no share of its own, so it is never dropped: it is read where its marshal
    /// holds it, as every lent payload is. Its block word is the cell's, which is no head where it
    /// names a table: only a clone reads it, and one of no bytes takes no share.
    ///
    /// # Safety
    /// As [`Self::lent`]; and the bytes lie in the buffer `cell` names, which the read that lent
    /// them holds until the payload is let go, with the table the cell names in its place.
    pub(crate) unsafe fn lent_in(
        bytes: &[u8],
        cell: Option<PayloadCell<'_>>,
    ) -> core::mem::ManuallyDrop<Self> {
        core::mem::ManuallyDrop::new(Self {
            start: NonNull::from(bytes).cast::<u8>(),
            extent: bytes.len(),
            block: cell.map(|cell| Block {
                head: cell.word().cast::<BlockHead>(),
            }),
        })
    }

    /// A payload of the `like` size of bytes at `start` of `block`, holding a share of it: a part
    /// of a block that holds more than one ([`Block::laid`]), made for a `like` of one piece
    /// that holds no block. An empty one holds no block, as an empty payload does,
    /// and needs none made for it.
    ///
    /// # Safety
    /// For a `like` that is not empty, `block` is one and the bytes at `start` lie in its own room
    /// and are written.
    #[cfg(test)]
    unsafe fn part_of(
        block: Option<&Block>,
        start: *const u8,
        like: &ByteBuf,
    ) -> Result<Self, NoRoom> {
        Ok(match NonNull::new(start.cast_mut()) {
            Some(start) if like.size() != 0 => Self {
                start,
                extent: like.size(),
                block: Some(block.and_then(Block::share).ok_or(NoRoom)?),
            },
            _ => Self::new(),
        })
    }

    /// How many bytes the payload is.
    fn size(&self) -> usize {
        self.extent & !MARKED
    }

    /// Read the payload's pieces in order with `reading`, until it is done: a chain's, or the one
    /// piece; none for an empty payload. The one walk of the pieces every reader of more than one
    /// reads them by, each reader a `Reading`.
    #[inline(never)]
    fn read(&self, reading: &mut Reading) {
        for piece in self.piece_bufs() {
            if !reading.step(piece.one()) {
                return;
            }
        }
    }

    /// The table of a chain; none for a payload of one piece.
    fn table(&self) -> Option<&Block> {
        self.block.as_ref().filter(|_| self.extent & MARKED != 0)
    }

    /// Whether the payload's bytes stand for as long as any holder reads them, with no block to
    /// share ([`MARKED`]).
    fn stands(&self) -> bool {
        self.block.is_none() && self.extent & MARKED != 0
    }

    /// The bytes of a payload of one piece.
    fn one(&self) -> &[u8] {
        // SAFETY: `start` is never null, and the bytes there are the piece's, written when it was
        // made: in its block, which lives as long as this holder, or in its lender's bytes, which
        // outlive it (`Self::lent`). For none it is dangling and the size is zero.
        unsafe { core::slice::from_raw_parts(self.start.as_ptr(), self.size()) }
    }

    /// The payload's pieces, each a payload of one piece: a chain's, in its table; a payload of
    /// one piece is its own one, and an empty one has none.
    fn piece_bufs(&self) -> &[ByteBuf] {
        match self.table() {
            // SAFETY: a table holds the count of its pieces in its count word and the pieces after
            // it, written only by the one holder of a table of its own (`Self::own_table`).
            Some(table) => unsafe {
                core::slice::from_raw_parts(table.pieces_at(), table.count_word().read())
            },
            None if self.size() == 0 => &[],
            None => core::slice::from_ref(self),
        }
    }

    /// Lend `f` the payload `held` as one run read where its pieces lie, joining none of them; the
    /// empty run for none, a delete's. `f` is called in one place, so its body is built once
    /// however the payload lies.
    #[inline(always)]
    pub(crate) fn lend_run<R>(
        held: Option<&Self>,
        f: impl FnOnce(&wz_session_core::byte_run::RunRef<'_>) -> R,
    ) -> R {
        use wz_session_core::byte_run::{Rest, RunRef};
        let (walk, rest);
        let run = match held {
            None => RunRef::EMPTY,
            Some(held) => match held.flat() {
                // One piece is lent with no walker made of it.
                Some(bytes) => RunRef::of(bytes),
                None => {
                    walk = PieceWalk(held.piece_bufs(), held.size());
                    rest = Rest::walked(&walk);
                    // A put's run holds a rest in every build (`PUT_REST`).
                    RunRef::along(&[], &rest).unwrap_or(RunRef::EMPTY)
                }
            },
        };
        f(&run)
    }

    /// How many bytes the payload is, over all its pieces (pico `z_bytes_len`).
    pub(crate) fn len(&self) -> usize {
        self.size()
    }

    /// How many pieces the payload is made of: none for an empty one.
    pub(crate) fn pieces(&self) -> usize {
        self.piece_bufs().len()
    }

    /// The bytes of piece `idx`, or `None` past the last: what `z_bytes_slice_iterator_next`
    /// yields.
    pub(crate) fn piece(&self, idx: usize) -> Option<&[u8]> {
        let mut reading = Reading::new(idx, true, core::ptr::null_mut(), 0);
        self.read(&mut reading);
        // SAFETY: the bytes of one of the payload's pieces, which live as long as it: in a block it
        // holds, or in its lender's, which outlive it.
        reading
            .found
            .map(|(at, len)| unsafe { core::slice::from_raw_parts(at, len) })
    }

    /// The bytes in one slice where they lie in one piece, or in none; `None` for a chain, whose
    /// reader takes them piece by piece or joined ([`Self::joined`]): a writer hands on no table
    /// of one piece ([`ChainWriter::finish`]).
    pub(crate) fn flat(&self) -> Option<&[u8]> {
        debug_assert!(
            self.table().is_none() || self.piece_bufs().len() > 1,
            "a payload's table holds two pieces or more"
        );
        self.table().is_none().then(|| self.one())
    }

    /// The bytes of a payload of one piece or none, for a test that reads one.
    #[cfg(test)]
    pub(crate) fn as_slice(&self) -> &[u8] {
        self.flat().expect("a payload of one piece")
    }

    /// Copy the payload's bytes from `at` to `out`, at most `max` of them, piece after piece, and
    /// answer how many: fewer where the payload ends first. The one copy out of a payload: a
    /// reader's, a deserializer's and a join's.
    ///
    /// # Safety
    /// `out` is valid for writes of `max` bytes and lies apart from the payload's bytes.
    #[inline(never)]
    pub(crate) unsafe fn copy_to(&self, at: usize, out: *mut u8, max: usize) -> usize {
        let mut reading = Reading::new(at, false, out, max);
        self.read(&mut reading);
        reading.copied
    }

    /// The `len` bytes at `at` in a block of their own, as a payload of one piece: as many of them
    /// as there are, and a string's NUL after them where `terminated`, which the payload does not
    /// count. The copy a constructor makes of the caller's bytes, an extraction
    /// (`z_bytes_to_slice`, `z_bytes_to_string`, each in one walk of a chain's pieces as
    /// zenoh-pico's `_z_bytes_to_buf`), a lent payload's clone and a join.
    /// An empty string starts at a terminator of the library's, as [`Self::text_of`]'s does.
    #[inline(never)]
    fn copy_range(&self, at: usize, len: usize, terminated: bool) -> Result<Self, NoRoom> {
        if len == 0 {
            return Ok(if terminated {
                Self::empty_text()
            } else {
                Self::new()
            });
        }
        let room = len.checked_add(usize::from(terminated)).ok_or(NoRoom)?;
        let mut block = Block::with_room(room, 0).ok_or(NoRoom)?;
        let copied = match self.flat() {
            // The caller's bytes a constructor copies (`slice_from`) are read here for every
            // message an application makes, and lie in one piece: they ask for no walk.
            Some(one) => {
                let rest = one.get(at..).unwrap_or_default();
                let run = rest.get(..len).unwrap_or(rest);
                // SAFETY: a new block, of one holder, with room for `len` bytes of its own.
                unsafe { block.write(0, run) };
                run.len()
            }
            // SAFETY: as above, the room apart from this payload's bytes.
            None => unsafe { self.copy_to(at, block.contents(), len) },
        };
        if terminated {
            // SAFETY: as above, the room counted the terminator after the bytes copied.
            unsafe { block.write(copied, &[0]) };
        }
        Ok(Self::over(block, copied))
    }

    /// The `len` bytes at `at` in one slice: where they lie in one piece, else joined into a block
    /// of their own. Refused only for the join's block.
    pub(crate) fn joined(&self, at: usize, len: usize) -> Result<Joined<'_>, NoRoom> {
        if len == 0 {
            return Ok(Joined::Lies(&[]));
        }
        let mut reading = Reading::new(at, false, core::ptr::null_mut(), len);
        self.read(&mut reading);
        match reading.found {
            // SAFETY: bytes of one of the payload's pieces, which live as long as it.
            Some((start, len)) => Ok(Joined::Lies(unsafe {
                core::slice::from_raw_parts(start, len)
            })),
            None => self.copy_range(at, len, false).map(Joined::Copied),
        }
    }

    /// Another holder of the payload: one that SHARES its block, a chain's table and with it its
    /// pieces, as pico's `z_bytes_clone` shares the storage, the receive buffer of a lent payload
    /// read where a link lent it among them while its links have another ([`Self::lent_in`]), one
    /// that reads the bytes of a standing payload where they lie ([`Self::standing`]), or for any
    /// other lent payload, whose lender's bytes a clone may outlive, a copy.
    // Out of line in the builds the size cases measure (`query`): the door that clones a payload
    // and a chain's table made its own and its append each call it.
    #[cfg_attr(feature = "query", inline(never))]
    pub(crate) fn try_clone(&self) -> Result<Self, NoRoom> {
        let block = match &self.block {
            Some(block) => match block.by_table() {
                // No byte is to be read where it lies, so none keeps a receive buffer from its
                // link.
                None if self.extent == 0 && block.is_receive() => return self.copied(),
                None => Some(block.share().ok_or(NoRoom)?),
                Some(_) if self.extent == 0 => return self.copied(),
                Some(cell) => match Block::share_of_cell(cell, self.start.as_ptr()) {
                    Some(share) => Some(share),
                    None => return self.copied(),
                },
            },
            None if self.stands() => None,
            None => return self.copied(),
        };
        Ok(Self {
            start: self.start,
            extent: self.extent,
            block,
        })
    }

    /// The block, for a holder that keeps the bytes of one piece from its start: a lent payload's
    /// bytes, those of a part of a block that holds more (`Self::part_of`) and a chain's are
    /// copied into one of their own first; an empty payload has none.
    fn into_block(mut self) -> Result<Option<Block>, NoRoom> {
        if self.table().is_none()
            && self
                .block
                .as_ref()
                .is_some_and(|block| !block.is_receive() && block_start(block) == self.start)
        {
            return Ok(self.block.take());
        }
        if self.size() == 0 {
            return Ok(None);
        }
        self.copied().map(|mut copy| copy.block.take())
    }

    /// A payload with the same bytes in one piece, in a block of its own: the copy an extraction
    /// (`z_bytes_to_slice`) makes and a clone does not.
    pub(crate) fn copied(&self) -> Result<Self, NoRoom> {
        self.copy_range(0, self.size(), false)
    }

    /// Make the payload a chain whose table is its own, of this one holder, with room for `want`
    /// pieces, its pieces and its bytes as they were: the table it has when that is so, else a new
    /// one its pieces are moved into from a table of its own, shared into from one it shares, or,
    /// for a payload of one piece, which is moved in as the first. Refused, the payload is as it
    /// was. The one body that makes or grows a table, which a write and an append both call.
    #[inline(never)]
    fn own_table(&mut self, want: usize) -> Result<&Block, NoRoom> {
        let ready = self
            .table()
            .is_some_and(|table| table.is_unique() && table.capacity() >= want);
        if !ready {
            let (have, size) = (self.piece_bufs().len(), self.size());
            let table = Block::table_for(want.max(have.saturating_mul(2))).ok_or(NoRoom)?;
            // SAFETY: the new table, of this one holder, has room for every piece; its count names
            // those shared into it, so a refusal lets them go with it.
            unsafe { table.take_in(0, self)? };
            *self = Self {
                start: NonNull::dangling(),
                extent: size | MARKED,
                block: Some(table),
            };
        }
        self.block.as_ref().ok_or(NoRoom)
    }

    /// Write `bytes` at the end of a payload of one piece, in the room of its block.
    ///
    /// # Safety
    /// The payload's block is of this one holder, its bytes start it, and it has room for these
    /// bytes after them.
    unsafe fn put(&mut self, bytes: &[u8]) {
        let at = self.size();
        if let Some(block) = &mut self.block {
            // SAFETY: the caller's.
            unsafe { block.write(at, bytes) };
        }
        self.extent = self.extent.saturating_add(bytes.len());
    }
}

/// The room of a writer's last piece once it is not the writer's to fill: no byte was written into
/// one yet, or an append came after it ([`ChainWriter::room`]).
const CLOSED: usize = usize::MAX;

/// A bytes writer's or a serializer's state (pico `_z_bytes_writer_t`): the payload written so
/// far, a chain of pieces, and the room its last piece still promises, which a write fills before it
/// opens another (pico's `cache`).
///
/// Its pieces are cut where zenoh-pico cuts its slices: the first write after an empty writer or an
/// append is a piece of exactly its bytes (`_z_bytes_writer_init_cache`), and a write past the
/// last piece's room opens one of twice that piece's length (`_z_bytes_writer_ensure_cache`); the
/// block under a piece may hold more, the cut is the promise. A cut is of any length, and its
/// pieces of any number, as zenoh-pico's slices are: a write is refused only where the payload
/// arena has no free block for the next cut, never one cut shorter. No byte written into a piece
/// is copied.
///
/// The chain first: a writer lies in the words of the program's struct, whose first word, the
/// chain's start, says whether it holds one (`crate::serde::WriterState`).
#[repr(C)]
pub(crate) struct ChainWriter {
    chain: ByteBuf,
    /// The bytes the last piece still takes, or [`CLOSED`].
    room: usize,
}

impl ChainWriter {
    /// An empty writer (pico `_z_bytes_writer_empty`).
    pub(crate) fn new() -> Self {
        Self {
            chain: ByteBuf::new(),
            room: CLOSED,
        }
    }

    /// A writer whose bytes are `chain`'s, whose last piece the next write leaves as it is, as
    /// pico's `_z_bytes_writer_from_bytes` starts with no cache.
    #[cfg(test)]
    pub(crate) fn of(chain: ByteBuf) -> Self {
        Self {
            chain,
            room: CLOSED,
        }
    }

    /// The payload written (pico `_z_bytes_writer_finish`). A table left with one piece, by an
    /// append to an empty writer or a write cut back to its first piece, is let go and the piece
    /// is the payload, so a payload with a table is a chain of two or more ([`ByteBuf::flat`]).
    pub(crate) fn finish(self) -> ByteBuf {
        match (self.chain.table(), self.chain.piece_bufs()) {
            (Some(_), [one]) => one.try_clone().unwrap_or(self.chain),
            _ => self.chain,
        }
    }

    /// The length a piece opened after one whose cut promised `full` bytes is cut to, with `left`
    /// bytes still to write: zenoh-pico's cut, exactly the bytes left after a piece that is not the
    /// writer's, else twice the last. `None` past what a length counts.
    fn cut(full: Option<usize>, left: usize) -> Option<usize> {
        match full {
            None => Some(left),
            Some(full) => full.checked_mul(2),
        }
    }

    /// Write `bytes` after the writer's (pico `z_bytes_writer_write_all`): into its last piece
    /// as far as its room goes, then into a piece opened after it ([`Self::open`]), until every
    /// byte is written, as zenoh-pico's loop of `_z_bytes_writer_ensure_cache` and `memcpy` does.
    /// Refused for a block, the writer's bytes are as they were ([`Self::cut_back`]), where
    /// zenoh-pico's keeps what it wrote before the refusal. The one body every door that writes
    /// into a writer or a serializer ends in.
    #[inline(never)]
    pub(crate) fn write_all(&mut self, bytes: &[u8]) -> Result<(), NoRoom> {
        if bytes.is_empty() {
            return Ok(());
        }
        let before = self.chain.size();
        let size = counted(before, bytes.len())?;
        let (room, mut rest) = (self.room, bytes);
        while !rest.is_empty() {
            let take = self.own_room().min(rest.len());
            if take == 0 {
                if let Err(no_room) = self.open(rest.len()) {
                    self.cut_back(before, room);
                    return Err(no_room);
                }
                continue;
            }
            let Some((now, later)) = rest.split_at_checked(take) else {
                break;
            };
            // SAFETY: the last piece is the writer's own (`Self::own_room`), its block of one
            // holder and its bytes its start, with `self.room` bytes of room after its own.
            unsafe { self.last_mut().put(now) };
            self.room = self.room.wrapping_sub(take);
            rest = later;
        }
        if self.chain.table().is_some() {
            self.chain.extent = size | MARKED;
        }
        Ok(())
    }

    /// Open a piece after the writer's for `left` bytes still to write, the writer's own with the
    /// room of its cut ([`Self::cut`]).
    fn open(&mut self, left: usize) -> Result<(), NoRoom> {
        let held = self.chain.piece_bufs().len();
        let full = (self.room != CLOSED).then(|| self.last_len().saturating_add(self.room));
        let cut = Self::cut(full, left).ok_or(NoRoom)?;
        let piece = ByteBuf::over(Block::with_room(cut, 0).ok_or(NoRoom)?, 0);
        if held == 0 {
            self.chain = piece;
        } else {
            let table = self.chain.own_table(held.wrapping_add(1))?;
            // SAFETY: a table of this one writer, with room for a piece past the ones it counts.
            unsafe {
                table.pieces_at().add(held).write(piece);
                table.count_word().write(held.wrapping_add(1));
            }
        }
        self.room = cut;
        Ok(())
    }

    /// Leave the writer's bytes as the first `size` of them and its room `room`: the pieces
    /// opened past them let go and the piece they end in cut back to them.
    fn cut_back(&mut self, size: usize, room: usize) {
        if size == 0 {
            *self = Self::new();
            return;
        }
        match self.chain.table() {
            // A table another holder shares was not written.
            Some(table) if table.is_unique() => {
                let at = table.pieces_at();
                // SAFETY: the pieces the table's count names, of this one writer; those past the
                // first `size` bytes are let go once and the count no longer names them.
                unsafe {
                    let held = table.count_word().read();
                    let (mut kept, mut sum) = (0usize, 0usize);
                    while kept < held && sum < size {
                        sum = sum.saturating_add((*at.add(kept)).size());
                        kept = kept.wrapping_add(1);
                    }
                    let end = &mut *at.add(kept.saturating_sub(1));
                    end.extent = end.extent.wrapping_sub(sum.wrapping_sub(size));
                    table.let_go_past(kept);
                }
                self.chain.extent = size | MARKED;
            }
            Some(_) => {}
            None => {
                let over = self.chain.size().saturating_sub(size);
                self.chain.extent = self.chain.extent.wrapping_sub(over);
            }
        }
        self.room = room;
    }

    /// The last piece of the writer's chain: its table's, or the chain itself.
    fn last(&self) -> Option<&ByteBuf> {
        match self.chain.table() {
            Some(_) => self.chain.piece_bufs().last(),
            None => Some(&self.chain),
        }
    }

    /// The bytes of the writer's last piece; none where it has none.
    fn last_len(&self) -> usize {
        self.last().map_or(0, ByteBuf::size)
    }

    /// The room of the last piece the writer may write into: its room where that piece is the one
    /// it opened, of a block no other holder reads, whose bytes start it; none elsewhere. Out of
    /// line: each write asks it at each piece, and a widening of the last piece.
    #[inline(never)]
    fn own_room(&self) -> usize {
        let owned = self.room != CLOSED
            && self.last().is_some_and(|last| {
                last.block
                    .as_ref()
                    .is_some_and(|block| block.is_unique() && block_start(block) == last.start)
            });
        if owned {
            self.room
        } else {
            0
        }
    }

    /// The last piece of the writer's chain, which holds one: its table's, of this one writer, or
    /// the chain itself.
    fn last_mut(&mut self) -> &mut ByteBuf {
        match self.chain.table() {
            Some(table) => {
                // SAFETY: a table's count word, the count of the pieces written after it, of which
                // the writer holds at least one; the table is this writer's alone, and no other
                // reference to its last piece lives while it is written.
                unsafe {
                    let count = table.count_word().read();
                    &mut *table.pieces_at().add(count.saturating_sub(1))
                }
            }
            None => &mut self.chain,
        }
    }

    /// Append another payload's pieces after the writer's (pico `z_bytes_writer_append`, which
    /// moves the source's slices in): each piece itself, with no holder counted and no byte copied
    /// ([`Block::take_in`]), and the whole payload where the writer holds nothing yet, which takes
    /// no table. The next write opens a piece of its own, as zenoh-pico's append drops its writer's
    /// cache. Its pieces are of any number, as zenoh-pico's vector of slices is: refused only where
    /// there is no block for its table, the writer as it was and the payload let go. `other` is a
    /// payload that may outlive this call, never one its lender takes back ([`ByteBuf::lent`]).
    #[inline(never)]
    pub(crate) fn append(&mut self, mut other: ByteBuf) -> Result<(), NoRoom> {
        debug_assert!(
            other.block.is_some() || other.stands() || other.size() == 0,
            "a lent payload is copied before it is appended"
        );
        let brought = other.piece_bufs().len();
        if brought == 0 {
            return Ok(());
        }
        let had = self.chain.piece_bufs().len();
        if had == 0 {
            self.chain = other;
        } else {
            let size = counted(self.chain.size(), other.size())?;
            let want = had.checked_add(brought).ok_or(NoRoom)?;
            let table = self.chain.own_table(want)?;
            // SAFETY: the table is this holder's alone, with room for `want` pieces; refused, the
            // shares past the writer's own pieces are let go once.
            if unsafe { table.take_in(had, &mut other) }.is_err() {
                // SAFETY: as above.
                unsafe { table.let_go_past(had) };
                return Err(NoRoom);
            }
            self.chain.extent = size | MARKED;
        }
        self.room = CLOSED;
        Ok(())
    }
}

/// A writer's bytes, read as its payload's, for a test that reads what it wrote.
#[cfg(test)]
impl core::ops::Deref for ChainWriter {
    type Target = ByteBuf;

    fn deref(&self) -> &ByteBuf {
        &self.chain
    }
}

/// A payload's bytes in one slice for a reader that takes them only so ([`ByteBuf::joined`]):
/// where they lie, or joined into a payload of one piece of their own.
pub(crate) enum Joined<'a> {
    /// The bytes where they lie, in one piece of the payload.
    Lies(&'a [u8]),
    /// The bytes copied into a block of their own.
    Copied(ByteBuf),
}

impl Joined<'_> {
    /// The bytes as a payload of one piece of their own: the one copied, or a copy of those that
    /// lie in the payload.
    pub(crate) fn into_owned(self) -> Result<ByteBuf, NoRoom> {
        match self {
            Self::Lies(bytes) => ByteBuf::copy_of(bytes),
            Self::Copied(buf) => Ok(buf),
        }
    }
}

impl core::ops::Deref for Joined<'_> {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        match self {
            Self::Lies(bytes) => bytes,
            Self::Copied(buf) => buf.one(),
        }
    }
}

/// The terminator an empty owned string's view points at, so its data is a C string with no block.
static EMPTY_C_STRING: [u8; 1] = [0];

// An owned slice and an owned string are a payload of one piece in the value's own words, its start
// and its size the two words of the loaned view `z_slice_loan` and `z_string_loan` hand out
// (`z_loaned_slice_t`, `z_loaned_string_t`), its block the third, the fourth null. A slice's
// and a string's are one layout, so one store, one release and one loan serve both.
const _: () = assert!(
    core::mem::size_of::<z_owned_slice_t>() == core::mem::size_of::<z_owned_string_t>()
        && core::mem::size_of::<ByteBuf>() < core::mem::size_of::<z_owned_slice_t>()
        && core::mem::align_of::<ByteBuf>() <= core::mem::align_of::<z_owned_slice_t>()
        && core::mem::offset_of!(ByteBuf, start) == core::mem::offset_of!(z_loaned_slice_t, _start)
        && core::mem::offset_of!(ByteBuf, extent) == core::mem::offset_of!(z_loaned_slice_t, _len)
        && core::mem::size_of::<z_loaned_slice_t>() == core::mem::size_of::<z_loaned_string_t>()
        && core::mem::offset_of!(z_loaned_slice_t, _start)
            == core::mem::offset_of!(z_loaned_string_t, _start)
        && core::mem::offset_of!(z_loaned_slice_t, _len)
            == core::mem::offset_of!(z_loaned_string_t, _len)
);

impl ByteBuf {
    /// The payload an owned slice or string keeps of `self`: one piece over a block of its own
    /// from its start, as zenoh-pico's slice holds its own allocation, so its size is its whole
    /// extent and its view reads it as a length. A lent payload's bytes, a part of a block that
    /// holds more and a chain's are copied into a block of their own first; an empty one holds
    /// none.
    fn kept(self) -> Result<Self, NoRoom> {
        let len = self.size();
        Ok(match self.into_block()? {
            Some(block) => Self::over(block, len),
            None => Self::new(),
        })
    }

    /// A string of the bytes of `parts` in order, in a block of its own followed by the NUL a C
    /// caller treating `z_string_data` as a C string relies on, which the payload does not count;
    /// an empty one holds no block and starts at a terminator of the library's.
    fn text_of(parts: &[&[u8]]) -> Result<Self, NoRoom> {
        let len = parts
            .iter()
            .try_fold(0usize, |sum, part| sum.checked_add(part.len()))
            .ok_or(NoRoom)?;
        if len == 0 {
            return Ok(Self::empty_text());
        }
        let block = Block::copy_of_parts(parts, true).ok_or(NoRoom)?;
        Ok(Self::over(block, len))
    }
}

// An owned payload is its payload's three words and a fourth, the borrow tag
// (`crate::abi::HandleOwnership`), so a payload is placed, moved and let go of in the value itself.
const _: () = {
    assert!(core::mem::size_of::<ByteBuf>() == core::mem::size_of::<[usize; 3]>());
    assert!(core::mem::offset_of!(ByteBuf, start) == 0);
    assert!(core::mem::offset_of!(ByteBuf, extent) == core::mem::size_of::<usize>());
    assert!(core::mem::offset_of!(ByteBuf, block) == core::mem::size_of::<[usize; 2]>());
    assert!(core::mem::size_of::<z_owned_bytes_t>() == core::mem::size_of::<[usize; 4]>());
    assert!(core::mem::align_of::<ByteBuf>() <= core::mem::align_of::<z_owned_bytes_t>());
};

/// Take a moved payload for a door that reads it for the call, in one piece, as the session's send
/// takes one slice, its value left null: `Ok(None)` for a null one. A BORROW is read where its
/// marshal holds it, which outlives the call, so a send of a delivered sample's payload copies
/// nothing; a chain's pieces are joined into a block of their own, refused for want of room
/// (`Err`). Every arm nulls the source, so pico's consume-on-all-paths contract holds whatever
/// the call answers.
///
/// # Safety
/// `payload` must be null or a valid `z_moved_bytes_t` whose value is null, a payload a
/// constructor of this crate placed, or a BORROW of a payload that outlives what is answered.
// Out of line: every door that sends takes a payload or an attachment by it.
#[inline(never)]
pub(crate) unsafe fn take_moved_bytes(
    payload: *mut z_moved_bytes_t,
) -> Result<Option<ByteBuf>, NoRoom> {
    if payload.is_null() || (*payload)._this.handle.is_null() {
        return Ok(None);
    }
    let borrowed = crate::abi::HandleOwnership::handle_is_borrowed(&(*payload)._this);
    let mut buf =
        core::mem::ManuallyDrop::new(take_payload(core::ptr::addr_of_mut!((*payload)._this)));
    let one = match buf.flat() {
        // SAFETY: bytes the borrow's marshal holds, which outlive what is answered.
        Some(bytes) if borrowed => return Ok(Some(unsafe { ByteBuf::lent(bytes) })),
        Some(_) => return Ok(Some(core::mem::ManuallyDrop::into_inner(buf))),
        None => buf.copied(),
    };
    if !borrowed {
        // SAFETY: the caller's chain, let go of once, here: nothing reads it after its join.
        unsafe { core::mem::ManuallyDrop::drop(&mut buf) };
    }
    one.map(Some)
}

/// Take a moved payload for a door that keeps it, its pieces as they lie, its value left null: none
/// for a null one. A BORROW's is another holder of it ([`ByteBuf::try_clone`]), as its marshal lets
/// the payload go once the callback returns: refused where that has no room.
///
/// # Safety
/// As [`take_moved_bytes`], a borrow's payload live for the call.
pub(crate) unsafe fn take_moved_whole(
    payload: *mut z_moved_bytes_t,
) -> Option<Result<ByteBuf, NoRoom>> {
    if payload.is_null() || (*payload)._this.handle.is_null() {
        return None;
    }
    let borrowed = crate::abi::HandleOwnership::handle_is_borrowed(&(*payload)._this);
    let buf = take_payload(core::ptr::addr_of_mut!((*payload)._this));
    if borrowed {
        // The marshal lets go of what it holds.
        return Some(core::mem::ManuallyDrop::new(buf).try_clone());
    }
    Some(Ok(buf))
}

/// The payload the owned value at `obj` holds in its words, taken out of it and the value left
/// null. A borrow's (`crate::abi::HandleOwnership`) is a copy of its marshal's, which the caller
/// does not let go of.
///
/// # Safety
/// `obj` is valid and writable and holds a payload: its first word is not null.
pub(crate) unsafe fn take_payload(obj: *mut z_owned_bytes_t) -> ByteBuf {
    let buf = obj.cast::<ByteBuf>().read();
    *obj = z_owned_bytes_t::null_value();
    buf
}

/// Let go of the owned slice or string whose words are `block`, its family's release: the block its
/// third word holds, read there whatever its view says, which a take from a loan may have emptied.
///
/// # Safety
/// `block` is a live owned slice's or string's words, let go of once.
unsafe fn release_run(block: *mut u8) -> ZResult {
    // SAFETY: the caller's: the block word of a run's words, dropped once, here; the view before
    // it is not read, so an emptied one is no payload that is read.
    unsafe { core::ptr::drop_in_place(core::ptr::addr_of_mut!((*block.cast::<ByteBuf>()).block)) };
    Z_OK
}

crate::abi::impl_type_facts!(z_owned_slice_t, bytes release_run);
crate::abi::impl_type_facts!(z_owned_string_t, bytes release_run);

/// Let go of the payload whose block is `block`, its family's release: its share of its block,
/// unless the value is a borrow of a delivered sample's payload, whose sample lets it go. The block
/// is read and not nulled: the rule's body nulls it after.
///
/// # Safety
/// `block` is a live owned payload's block, let go of once.
#[inline(always)]
unsafe fn release_bytes(block: *mut u8) -> ZResult {
    if crate::abi::HandleOwnership::handle_is_borrowed(&*block.cast::<z_owned_bytes_t>()) {
        return Z_OK;
    }
    // SAFETY: the caller's: a payload's words lie as a run's do, its block the third.
    unsafe { release_run(block) }
}

// A payload is no handle a free function takes: its words are the payload, which a borrow's tag
// says whose it is, so its release is handed the whole block.
crate::abi::impl_owned_family!(
    z_owned_bytes_t,
    z_loaned_bytes_t,
    z_moved_bytes_t,
    block release_bytes,
    z_internal_bytes_null,
    z_internal_bytes_check,
    z_bytes_loan,
    z_bytes_loan_mut,
    z_bytes_move,
    z_bytes_take
);

/// Drop an owned payload (pico `z_bytes_drop`): its share of its block is let go, unless the value
/// is a borrow of a delivered sample's payload, whose sample lets it go, and the value is left
/// null. Idempotent on a null pointer or a null value. The rule's body is in line here: this is the
/// one door that lets a payload go, so its release is compiled into it.
#[no_mangle]
pub unsafe extern "C" fn z_bytes_drop(obj: *mut z_moved_bytes_t) {
    crate::abi::owned_row!(drop z_owned_bytes_t, z_bytes_drop);
    crate::abi::obj_drop_in_line(obj.cast(), <z_owned_bytes_t>::facts());
}

/// Adopt a loaned payload into an owned one, leaving the loaned value null (pico
/// `z_bytes_take_from_loaned`). The payload's words move, and a borrow's tag with them.
#[no_mangle]
pub unsafe extern "C" fn z_bytes_take_from_loaned(
    dst: *mut z_owned_bytes_t,
    src: *mut z_loaned_bytes_t,
) -> ZResult {
    crate::abi::take_loaned(
        dst.cast(),
        src.cast(),
        core::mem::size_of::<z_owned_bytes_t>(),
    )
}

// The slice ownership family is HAND-WRITTEN rather than emitted by
// `impl_value_ownership!`, because that macro's `loan` is a pointer
// reinterpretation of the owned struct — correct only while owned and loaned
// share a layout. slice's loaned form is a `{ start, len }` borrow pair (see
// [`crate::abi`]), so `loan` must hand back the state's cached self-view, and
// `take_from_loaned` must COPY the borrowed bytes (a borrow carries no
// transferable handle). This is the same family string writes out for the same
// reason.

/// Zero an owned slice (pico `z_internal_slice_null`).
#[no_mangle]
pub unsafe extern "C" fn z_internal_slice_null(obj: *mut z_owned_slice_t) {
    crate::abi::owned_row!(null z_owned_slice_t, z_internal_slice_null);
    crate::abi::obj_null(obj.cast(), <z_owned_slice_t>::facts());
}

/// `true` iff the owned slice holds a live handle (pico
/// `z_internal_slice_check`).
#[no_mangle]
pub unsafe extern "C" fn z_internal_slice_check(obj: *const z_owned_slice_t) -> bool {
    crate::abi::owned_row!(check z_owned_slice_t, z_internal_slice_check);
    crate::abi::obj_check(obj.cast())
}

/// Borrow an owned slice immutably (pico `z_slice_loan`). Returns the state's
/// cached `{ start, len }` self-view.
#[no_mangle]
pub unsafe extern "C" fn z_slice_loan(obj: *const z_owned_slice_t) -> *const z_loaned_slice_t {
    run_loan(obj)
}

/// Borrow an owned slice mutably (pico `z_slice_loan_mut`).
#[no_mangle]
pub unsafe extern "C" fn z_slice_loan_mut(obj: *mut z_owned_slice_t) -> *mut z_loaned_slice_t {
    run_loan(obj).cast_mut()
}

/// Move-cast an owned slice (pico `z_slice_move`).
#[no_mangle]
pub unsafe extern "C" fn z_slice_move(obj: *mut z_owned_slice_t) -> *mut z_moved_slice_t {
    obj as *mut z_moved_slice_t
}

/// Take an owned slice out of `src` into `dst` (pico `z_slice_take`).
#[no_mangle]
pub unsafe extern "C" fn z_slice_take(dst: *mut z_owned_slice_t, src: *mut z_moved_slice_t) {
    crate::abi::owned_row!(take z_owned_slice_t, z_slice_take);
    crate::abi::obj_move(dst.cast(), src.cast(), <z_owned_slice_t>::facts());
}

/// Drop an owned slice (pico `z_slice_drop`).
#[no_mangle]
pub unsafe extern "C" fn z_slice_drop(obj: *mut z_moved_slice_t) {
    crate::abi::owned_row!(drop z_owned_slice_t, z_slice_drop);
    crate::abi::obj_drop(obj.cast(), <z_owned_slice_t>::facts());
}

/// Adopt a loaned slice into an owned one, emptying the source view (pico
/// `z_slice_take_from_loaned`). Same copy-and-clear contract as
/// [`z_string_take_from_loaned`], including its caveat about being applied to
/// an owned slice's own self-view.
#[no_mangle]
pub unsafe extern "C" fn z_slice_take_from_loaned(
    dst: *mut z_owned_slice_t,
    src: *mut z_loaned_slice_t,
) -> ZResult {
    copy_run(dst, src, false, true)
}

// --- helpers to box a payload into an owned value -------------------------

/// Put the payload `made` in the words of `dst`. `Z_OK`; `_Z_ERR_SYSTEM_OUT_OF_MEMORY`, `dst` null,
/// when there was no room for its bytes.
///
/// One body out of line: every door that hands a payload, a slice or a string back stores it this
/// way, an owned slice and an owned string laid out as an owned payload is (asserted below), and
/// each copy inlined held its own placing of the payload and its own refusal.
#[inline(never)]
unsafe fn store_bytes(dst: *mut z_owned_bytes_t, made: Result<ByteBuf, NoRoom>) -> ZResult {
    match made {
        Ok(buf) => {
            // The tag word cleared, as an owned payload's is, and the payload in the words before.
            *dst = z_owned_bytes_t::null_value();
            dst.cast::<ByteBuf>().write(buf);
            Z_OK
        }
        Err(no_room) => {
            *dst = z_owned_bytes_t::null_value();
            no_room.code()
        }
    }
}

/// Refuse a call that makes an owned payload, slice or string at `dst` for a null argument it
/// needs: `Z_ERR_NULL`, and `dst` left null, so its drop is a no-op and a check reads it as
/// gone. An owned slice and an owned string lie as an owned payload does (the assertions below).
///
/// # Safety
/// `dst` is valid and writable as an owned payload, slice or string.
// Out of line: each door that refuses one ends in it, as a call rather than a copy of the value.
#[cold]
#[inline(never)]
pub(crate) unsafe fn refuse_owned(dst: *mut z_owned_bytes_t) -> ZResult {
    *dst = z_owned_bytes_t::null_value();
    Z_ERR_NULL
}

/// Refuse the bytes a door is given for an owned payload, slice or string, `dst` left null as
/// [`refuse_owned`] leaves it: `Z_ERR_NULL` where there are none at `data`, and `Z_EINVAL` for a
/// length past [`LEN_MAX`].
///
/// # Safety
/// As [`refuse_owned`]'s.
#[cold]
#[inline(never)]
unsafe fn refuse_source(dst: *mut z_owned_bytes_t, data: *const u8) -> ZResult {
    // SAFETY: the caller's.
    let refused = unsafe { refuse_owned(dst) };
    if data.is_null() {
        refused
    } else {
        crate::result::Z_EINVAL
    }
}

/// Fill `dst` with a payload holding each of `parts` one after another
/// ([`ByteBuf::copy_of_parts`]). `Z_OK`; `_Z_ERR_SYSTEM_OUT_OF_MEMORY`, `dst` null, when there
/// was no room for its bytes.
///
/// # Safety
/// `dst` is valid and writable.
#[cfg(feature = "segment-sender")]
pub(crate) unsafe fn bytes_copy_from_parts(dst: *mut z_owned_bytes_t, parts: &[&[u8]]) -> ZResult {
    store_bytes(dst, ByteBuf::copy_of_parts(parts))
}

/// Put a slice of the payload `made` in `dst`, as the payload it keeps (`ByteBuf::kept`). `Z_OK`;
/// `_Z_ERR_SYSTEM_OUT_OF_MEMORY`, `dst` null, when there was no room for its bytes.
#[inline(always)]
unsafe fn store_slice(dst: *mut z_owned_slice_t, made: Result<ByteBuf, NoRoom>) -> ZResult {
    store_bytes(dst.cast(), made.and_then(ByteBuf::kept))
}

// An owned slice and an owned string are stored by the body that stores an owned payload
// (`store_bytes`): each is as large and as aligned as an owned payload, and its fourth word, the
// payload's borrow tag, lies where the payload's does, so the null value written there first
// clears it as it clears the payload's.
const _: () = {
    use core::mem;
    assert!(mem::size_of::<z_owned_slice_t>() == mem::size_of::<z_owned_bytes_t>());
    assert!(mem::align_of::<z_owned_slice_t>() == mem::align_of::<z_owned_bytes_t>());
    assert!(mem::offset_of!(z_owned_slice_t, _pad) == mem::offset_of!(z_owned_bytes_t, _pad));
    assert!(mem::size_of::<z_owned_string_t>() == mem::size_of::<z_owned_bytes_t>());
    assert!(mem::align_of::<z_owned_string_t>() == mem::align_of::<z_owned_bytes_t>());
    assert!(mem::offset_of!(z_owned_string_t, _pad) == mem::offset_of!(z_owned_bytes_t, _pad));
};

/// Whether the owned slice or string at `obj` holds a block, read in its block word whatever its
/// view says.
///
/// # Safety
/// `obj` is a valid owned slice or string.
unsafe fn holds_block(obj: *const z_owned_slice_t) -> bool {
    // SAFETY: the caller's; the block word alone is read, never the view before it.
    unsafe { (*core::ptr::addr_of!((*obj.cast::<ByteBuf>()).block)).is_some() }
}

/// The view of the owned slice or string at `obj`: its own first two words, whatever it holds. A
/// null value lends the empty view its null words are, for a program hands a loan on unasked, as
/// zenoh-pico answers the address it is given
/// (`vendor/zenoh-pico/include/zenoh-pico/api/olv_macros.h` @
/// `const z_loaned_##name##_t *z_##name##_loan(const z_owned_##name##_t *obj) { return &obj->_val; }`).
/// A mutable loan is the same place, and a null pointer's is null.
fn run_loan(obj: *const z_owned_slice_t) -> *const z_loaned_slice_t {
    obj.cast()
}

/// The payload the owned slice or string at `obj` holds, taken out of its words and the value left
/// null; none for a null value. One whose view a take from a loan emptied gives an empty payload,
/// its block let go with the value's drop.
///
/// # Safety
/// `obj` is a valid, writable owned slice or string.
unsafe fn take_run(obj: *mut z_owned_slice_t) -> Option<ByteBuf> {
    if (*obj).handle.is_null() {
        return holds_block(obj).then(ByteBuf::new);
    }
    let run = obj.cast::<ByteBuf>().read();
    *obj = z_owned_slice_t::null_value();
    Some(run)
}

/// Copy the run a loaned slice or string at `src` shows into a run of its own at `dst`, a string's
/// `terminated`, and empty `src` once it holds the copy when `take`: the one body of
/// `z_slice_clone`, `z_string_clone` and both `take_from_loaned`, as a borrow carries no
/// handle to move. `Z_ERR_NULL` for a null `dst`, `src` or view; a refusal of room leaves `src`.
///
/// # Safety
/// `dst` is null or valid and writable; `src` is null or a live loaned view, writable when
/// `take`.
#[inline(never)]
unsafe fn copy_run(
    dst: *mut z_owned_slice_t,
    src: *mut z_loaned_slice_t,
    terminated: bool,
    take: bool,
) -> ZResult {
    let Some(view) = src.as_ref() else {
        return if dst.is_null() {
            Z_ERR_NULL
        } else {
            refuse_owned(dst.cast())
        };
    };
    // The copy is a constructor's ([`slice_from`]): a view of no bytes, one that starts nowhere
    // among them, is copied empty, as zenoh-pico copies it whatever its start
    // (`vendor/zenoh-pico/src/collections/slice.c` @
    // `assert(src->len == 0 || src->start != NULL);`), and one that counts bytes at no start is
    // refused.
    let mode = if terminated {
        SliceMode::STRING_COPY
    } else {
        SliceMode::SLICE_COPY
    };
    let rc = slice_from(
        dst.cast(),
        view._start,
        view._len,
        None,
        core::ptr::null_mut(),
        mode,
    );
    if rc == Z_OK && take {
        (*src)._start = core::ptr::null();
        (*src)._len = 0;
    }
    rc
}
/// Build an empty payload (pico `z_bytes_empty`).
#[no_mangle]
pub unsafe extern "C" fn z_bytes_empty(bytes: *mut z_owned_bytes_t) {
    if bytes.is_null() {
        return;
    }
    // A full pool leaves `bytes` null, the one answer a call with no result has.
    let _ = store_bytes(bytes, Ok(ByteBuf::new()));
}

/// Adopt a caller-allocated C string into an owned string (pico
/// `z_string_from_str`).
///
/// pico TAKES OWNERSHIP and calls `deleter(value, context)` when the string is
/// dropped, and the string DESCRIBES the caller's buffer rather than copying it:
/// `z_string_data` answers `value` itself. So does wz, since R2964 — until then
/// this copied and ran the deleter at construction, on the recorded ground that
/// the divergence was "one observable consequence". It was three (the address,
/// a change made through the caller's own pointer, the deleter's timing), and
/// `pico_bytes_alias_twice_and_diff` measures all of them against the real
/// library. A refused call runs the deleter too, as [`z_bytes_from_str`]'s does:
/// the value was the call's once it was made.
#[no_mangle]
pub unsafe extern "C" fn z_string_from_str(
    str_out: *mut z_owned_string_t,
    value: *mut core::ffi::c_char,
    deleter: Option<unsafe extern "C" fn(*mut c_void, *mut c_void)>,
    context: *mut c_void,
) -> ZResult {
    slice_from(
        str_out.cast(),
        value as *const u8,
        0,
        deleter,
        context,
        SliceMode::STRING_TAKE_STR,
    )
}

/// Put the payload `made` in `dst` (see [`store_bytes`]).
pub(crate) unsafe fn store_owned_bytes(
    dst: *mut z_owned_bytes_t,
    made: Result<ByteBuf, NoRoom>,
) -> ZResult {
    store_bytes(dst, made)
}

/// Put a slice over the payload `made` in `dst` (see [`store_slice`]).
pub(crate) unsafe fn store_owned_slice(
    dst: *mut z_owned_slice_t,
    made: Result<ByteBuf, NoRoom>,
) -> ZResult {
    store_slice(dst, made)
}

/// Put a string holding a copy of `bytes` in `dst`. `Z_OK`; `_Z_ERR_SYSTEM_OUT_OF_MEMORY`, `dst`
/// null, when there was no room for its bytes.
///
/// Out of line: a door that renders a string of a fixed length into a buffer of its own would
/// otherwise inline a copy of the string's construction specialised to that length, and hold its
/// rendering in registers only to copy it into the block byte by byte.
#[inline(never)]
pub(crate) unsafe fn store_owned_string(dst: *mut z_owned_string_t, bytes: &[u8]) -> ZResult {
    slice_from(
        dst.cast(),
        bytes.as_ptr(),
        bytes.len(),
        None,
        core::ptr::null_mut(),
        SliceMode::STRING_COPY,
    )
}

/// [`store_owned_string`] of the bytes of `parts` in order.
pub(crate) unsafe fn store_joined_string(dst: *mut z_owned_string_t, parts: &[&[u8]]) -> ZResult {
    store_string(dst, ByteBuf::text_of(parts))
}

/// Put the string `made` in `dst` ([`store_bytes`], whose words an owned string lays out as an
/// owned payload does).
#[inline(always)]
unsafe fn store_string(dst: *mut z_owned_string_t, made: Result<ByteBuf, NoRoom>) -> ZResult {
    store_bytes(dst.cast(), made)
}

/// What [`slice_from`] makes: a payload, a slice or a string that holds its bytes, or a view of a
/// slice or of a string, which shares one layout of a start and a length.
#[derive(Clone, Copy)]
enum Makes {
    Bytes,
    Slice,
    String,
    SliceView,
    StringView,
}

// The view [`slice_from`] writes for both: a slice's and a string's views are one layout.
const _: () = assert!(
    core::mem::size_of::<z_view_slice_t>() == core::mem::size_of::<z_view_string_t>()
        && core::mem::offset_of!(z_view_slice_t, _start)
            == core::mem::offset_of!(z_view_string_t, _start)
        && core::mem::offset_of!(z_view_slice_t, _len)
            == core::mem::offset_of!(z_view_string_t, _len)
);

/// When [`slice_from`] refuses a null source.
#[derive(Clone, Copy)]
enum NullSource {
    /// Unless the length is zero: a null buffer of no bytes is an empty value.
    Counted,
    /// Always.
    Refused,
}

/// Which constructor of a payload, a slice or a string [`slice_from`] runs, as a row of facts its
/// one body reads: what it makes, whether it copies its source or describes it (a view, a static
/// alias, or the caller's buffer taken with its deleter), how it reads it (counted, or up to its
/// NUL), and when a null source is refused. A value of four bytes, so a shell hands it in a
/// register.
#[derive(Clone, Copy)]
pub(crate) struct SliceMode {
    makes: Makes,
    copies: bool,
    nul: bool,
    null: NullSource,
}

impl SliceMode {
    /// A row of the table.
    const fn row(makes: Makes, copies: bool, nul: bool, null: NullSource) -> Self {
        Self {
            makes,
            copies,
            nul,
            null,
        }
    }

    /// `z_bytes_copy_from_buf`: a null buffer of some length is refused, as zenoh-pico holds a
    /// slice it copies to have bytes where it has a length
    /// (`vendor/zenoh-pico/src/collections/slice.c` @
    /// `assert(src->len == 0 || src->start != NULL);`).
    const BYTES_COPY: Self = Self::row(Makes::Bytes, true, false, NullSource::Counted);
    /// `z_bytes_copy_from_str`.
    const BYTES_COPY_STR: Self = Self::row(Makes::Bytes, true, true, NullSource::Refused);
    /// `z_bytes_from_buf`: the payload describes the source; a null buffer of some length is
    /// refused, as `z_bytes_from_static_buf` refuses it.
    const BYTES_TAKE: Self = Self::row(Makes::Bytes, false, false, NullSource::Counted);
    /// `z_bytes_from_static_str`: the payload describes the source and never frees it.
    const BYTES_STATIC_STR: Self = Self::row(Makes::Bytes, false, true, NullSource::Refused);
    /// `z_bytes_from_str`: the payload describes the source.
    const BYTES_TAKE_STR: Self = Self::row(Makes::Bytes, false, true, NullSource::Refused);
    /// `z_slice_copy_from_buf`.
    const SLICE_COPY: Self = Self::row(Makes::Slice, true, false, NullSource::Counted);
    /// `z_slice_from_buf`: the slice describes the source.
    const SLICE_TAKE: Self = Self::row(Makes::Slice, false, false, NullSource::Counted);
    /// `z_view_slice_from_buf`.
    const SLICE_VIEW: Self = Self::row(Makes::SliceView, false, false, NullSource::Refused);
    /// `z_string_copy_from_substr`.
    const STRING_COPY: Self = Self::row(Makes::String, true, false, NullSource::Counted);
    /// `z_string_copy_from_str`: a null text is refused, as zenoh-pico measures it with `strlen`
    /// (`vendor/zenoh-pico/src/collections/string.c` @
    /// `s._slice = _z_slice_copy_from_buf((uint8_t *)value, strlen(value));`).
    const STRING_COPY_STR: Self = Self::row(Makes::String, true, true, NullSource::Refused);
    /// `z_string_from_str`: the string describes the source.
    const STRING_TAKE_STR: Self = Self::row(Makes::String, false, true, NullSource::Refused);
    /// `z_view_string_from_substr`.
    const STRING_VIEW: Self = Self::row(Makes::StringView, false, false, NullSource::Refused);
    /// `z_view_string_from_str`.
    const STRING_VIEW_STR: Self = Self::row(Makes::StringView, false, true, NullSource::Refused);
}

/// Make at `out` what `mode` says of the `len` bytes at `data` (of its NUL-terminated text for
/// a `_str` mode): the one body of every constructor of a payload, a slice and a string but
/// [`bytes_from_static_buf`], each export a shell over it. What each refuses, and what it writes in `out` before it refuses, is
/// what its export answered as a body of its own, which the table test below holds.
///
/// # Safety
/// `out` is null or valid and writable as the value `mode` makes; `data` is null or points at
/// `len` readable bytes (a NUL-terminated text for a `_str` mode) that live as `mode` requires:
/// for the call alone for a copy, as long as the view or the alias for the others.
#[inline(never)]
unsafe fn slice_from(
    out: *mut c_void,
    data: *const u8,
    len: usize,
    deleter: Option<unsafe extern "C" fn(*mut c_void, *mut c_void)>,
    context: *mut c_void,
    mode: SliceMode,
) -> ZResult {
    guarded(|| {
        // A door that takes the caller's buffer took it with the call, so its deleter is owed on
        // every path, a refusal included; the other doors hand none.
        let release = Release::new(deleter, data as *mut c_void, context);
        if out.is_null() {
            return Z_ERR_NULL;
        }
        let len = if mode.nul {
            crate::abi::c_str_len(data.cast())
        } else {
            len
        };
        let refused = match mode.null {
            NullSource::Counted => data.is_null() && len != 0,
            NullSource::Refused => data.is_null(),
        };
        let makes = mode.makes;
        if matches!(makes, Makes::SliceView | Makes::StringView) {
            // A slice's view and a string's are one layout of a start and a length. A refusal is of
            // a source that is null, so the view it leaves empty starts there.
            *out.cast::<z_view_slice_t>() = z_view_slice_t {
                _start: data,
                _len: if refused { 0 } else { len },
                _pad: [0usize; 2],
            };
            return if refused { Z_ERR_NULL } else { Z_OK };
        }
        if refused || len > LEN_MAX {
            // SAFETY: the caller's: `out` is not null, so writable as the value made.
            return unsafe { refuse_source(out.cast(), data) };
        }
        // A null source left here counts no bytes, so it is read as an empty one.
        let start = NonNull::new(data.cast_mut()).unwrap_or(NonNull::dangling());
        // A payload, a slice and a string are each stored by one body (`store_bytes`); a copy
        // and an alias are already of the form a slice or a string keeps, one piece from the start
        // of a block of its own.
        let made = if mode.copies {
            // SAFETY: `len` readable bytes, the caller's, or none at a pointer that is not null.
            let bytes = unsafe { core::slice::from_raw_parts(start.as_ptr(), len) };
            // SAFETY: the lent payload is let go before this returns, and `bytes` outlive it.
            unsafe { ByteBuf::lent(bytes) }.copy_range(
                0,
                bytes.len(),
                matches!(makes, Makes::String),
            )
        } else if deleter.is_none() {
            // Bytes that no deleter releases take no block, and dropping the value does nothing.
            // SAFETY: the caller's: `out` is the place of a payload, or of a slice or a string,
            // which lies as one, and the bytes live as long as any holder reads them.
            unsafe {
                let made = bytes_from_static_buf(out.cast(), start.as_ptr(), len);
                // A slice's and a string's views read the extent as a length, so theirs is marked
                // as standing only once a payload takes it over ([`ByteBuf::taken_over`]).
                if !matches!(makes, Makes::Bytes) {
                    (*out.cast::<ByteBuf>()).extent = len;
                }
                return made;
            }
        } else {
            ByteBuf::aliased(start.as_ptr(), len, release)
        };
        store_bytes(out.cast(), made)
    })
}

/// Read the payload a loaned bytes value holds in its own words; `None` for a null pointer or a
/// null value.
pub(crate) unsafe fn bytes_ref<'a>(ptr: *const z_loaned_bytes_t) -> Option<&'a ByteBuf> {
    if ptr.is_null() || (*ptr).handle.is_null() {
        return None;
    }
    Some(&*ptr.cast::<ByteBuf>())
}

/// The payload a null bytes value reads as.
pub(crate) static NULL_PAYLOAD: ByteBuf = ByteBuf::new();

/// Read the payload a loaned bytes value holds for a door that only reads it: a null value reads
/// as the empty payload, as zenoh-pico's null payload is one of no slice
/// (`vendor/zenoh-pico/include/zenoh-pico/collections/bytes.h` @
/// `static inline _z_bytes_t _z_bytes_null(void) { return (_z_bytes_t){0}; }`), and only a
/// null pointer is refused, which zenoh-pico reads unchecked.
unsafe fn bytes_read<'a>(ptr: *const z_loaned_bytes_t) -> Option<&'a ByteBuf> {
    if ptr.is_null() {
        return None;
    }
    Some(bytes_ref(ptr).unwrap_or(&NULL_PAYLOAD))
}

// --- bytes constructors ---------------------------------------------------

/// Copy a buffer into an owned payload (pico `z_bytes_copy_from_buf`).
#[no_mangle]
pub unsafe extern "C" fn z_bytes_copy_from_buf(
    bytes: *mut z_owned_bytes_t,
    data: *const u8,
    len: usize,
) -> ZResult {
    slice_from(
        bytes.cast(),
        data,
        len,
        None,
        core::ptr::null_mut(),
        SliceMode::BYTES_COPY,
    )
}

/// Copy a C string's bytes into an owned payload (pico `z_bytes_copy_from_str`).
#[no_mangle]
pub unsafe extern "C" fn z_bytes_copy_from_str(
    bytes: *mut z_owned_bytes_t,
    value: *const c_char,
) -> ZResult {
    slice_from(
        bytes.cast(),
        value.cast(),
        0,
        None,
        core::ptr::null_mut(),
        SliceMode::BYTES_COPY_STR,
    )
}

/// [`crate::platform::z_bytes_from_buf`]'s body: the payload describes the caller's buffer and
/// owes it `deleter` on every path.
///
/// # Safety
/// As the export's.
#[inline(always)]
pub(crate) unsafe fn bytes_from_buf(
    bytes: *mut z_owned_bytes_t,
    data: *const u8,
    len: usize,
    deleter: Option<unsafe extern "C" fn(*mut c_void, *mut c_void)>,
    context: *mut c_void,
) -> ZResult {
    slice_from(
        bytes.cast(),
        data,
        len,
        deleter,
        context,
        SliceMode::BYTES_TAKE,
    )
}

/// [`crate::platform::z_bytes_from_static_buf`]'s body, and the one that makes every payload no
/// deleter releases ([`ByteBuf::standing`]): it describes the caller's buffer and never frees it. A
/// null buffer of some length is refused, as a payload that describes no bytes it counts, and one
/// of no bytes is empty.
///
/// Apart from [`slice_from`], which calls it for such a payload: a program makes one for every put
/// of bytes it keeps, and none of that body's modes, releases or refusals for want of room is this
/// payload's.
///
/// # Safety
/// `bytes` is null or valid and writable as an owned payload; `data` is null or points at `len`
/// readable bytes, valid and unchanged for as long as any holder of the payload reads them.
#[inline(never)]
pub(crate) unsafe fn bytes_from_static_buf(
    bytes: *mut z_owned_bytes_t,
    data: *const u8,
    len: usize,
) -> ZResult {
    if bytes.is_null() {
        return Z_ERR_NULL;
    }
    let (start, most) = match NonNull::new(data.cast_mut()) {
        Some(start) => (start, LEN_MAX),
        None => (NonNull::dangling(), 0),
    };
    if len > most {
        // SAFETY: the caller's: `bytes` is not null, so writable as an owned payload.
        return unsafe { refuse_source(bytes, data) };
    }
    // SAFETY: the caller's, both of the place and of the bytes. The tag word is cleared, as an owned
    // payload's is, and the payload lies in the words before it.
    unsafe {
        *bytes = z_owned_bytes_t::null_value();
        bytes.cast::<ByteBuf>().write(ByteBuf::standing(start, len));
    }
    Z_OK
}

/// Build a payload from a statically allocated C string (pico
/// `z_bytes_from_static_str`).
///
/// The payload DESCRIBES the caller's storage and never frees it, which is why
/// the name says `static`, and it takes no block, so there is no failure mode for allocation:
/// `z_bytes_get_contiguous_view` answers `value` itself, and a change made
/// through the caller's own pointer shows in the payload. wz copied here until
/// R2964, recording that as "confined to cost, not to observable behaviour" —
/// a sentence read off the source that `pico_bytes_alias_twice_and_diff`
/// falsified against the real library on the first run.
#[no_mangle]
pub unsafe extern "C" fn z_bytes_from_static_str(
    bytes: *mut z_owned_bytes_t,
    value: *const c_char,
) -> ZResult {
    slice_from(
        bytes.cast(),
        value.cast(),
        0,
        None,
        core::ptr::null_mut(),
        SliceMode::BYTES_STATIC_STR,
    )
}

// --- conversions ----------------------------------------------------------

/// Copy a payload into an owned slice (pico `z_bytes_to_slice`).
#[no_mangle]
pub unsafe extern "C" fn z_bytes_to_slice(
    bytes: *const z_loaned_bytes_t,
    dst: *mut z_owned_slice_t,
) -> ZResult {
    guarded(|| {
        if dst.is_null() {
            return Z_ERR_NULL;
        }
        match bytes_read(bytes) {
            // A COPY, as pico's is: the slice this hands back owns storage
            // of its own and outlives the payload it was read from.
            Some(buf) => store_slice(dst, buf.copied()),
            None => refuse_owned(dst.cast()),
        }
    })
}

/// Copy a payload into an owned string (pico `z_bytes_to_string`).
#[no_mangle]
pub unsafe extern "C" fn z_bytes_to_string(
    bytes: *const z_loaned_bytes_t,
    dst: *mut z_owned_string_t,
) -> ZResult {
    guarded(|| {
        if dst.is_null() {
            return Z_ERR_NULL;
        }
        match bytes_read(bytes) {
            Some(buf) => store_string(dst, buf.copy_range(0, buf.len(), true)),
            None => refuse_owned(dst.cast()),
        }
    })
}

// --- slice accessors ------------------------------------------------------

/// Pointer to a slice's bytes (pico `z_slice_data`).
#[no_mangle]
pub unsafe extern "C" fn z_slice_data(slice: *const z_loaned_slice_t) -> *const u8 {
    guard_val(|| {
        if slice.is_null() {
            return core::ptr::null();
        }
        (*slice)._start
    })
}

/// Length of a slice (pico `z_slice_len`).
#[no_mangle]
pub unsafe extern "C" fn z_slice_len(slice: *const z_loaned_slice_t) -> usize {
    guard_val(|| {
        if slice.is_null() {
            return 0;
        }
        (*slice)._len
    })
}

// --- string ownership + accessors -----------------------------------------

/// Zero an owned string (pico `z_internal_string_null`).
#[no_mangle]
pub unsafe extern "C" fn z_internal_string_null(obj: *mut z_owned_string_t) {
    crate::abi::owned_row!(null z_owned_string_t, z_internal_string_null);
    crate::abi::obj_null(obj.cast(), <z_owned_string_t>::facts());
}

/// `true` iff the owned string holds a live handle (pico
/// `z_internal_string_check`).
#[no_mangle]
pub unsafe extern "C" fn z_internal_string_check(obj: *const z_owned_string_t) -> bool {
    crate::abi::owned_row!(check z_owned_string_t, z_internal_string_check);
    crate::abi::obj_check(obj.cast())
}

/// Borrow an owned string immutably (pico `z_string_loan`). Returns the
/// state's cached `{ start, len }` self-view.
#[no_mangle]
pub unsafe extern "C" fn z_string_loan(obj: *const z_owned_string_t) -> *const z_loaned_string_t {
    run_loan(obj.cast()).cast()
}

/// Borrow an owned string mutably (pico `z_string_loan_mut`).
#[no_mangle]
pub unsafe extern "C" fn z_string_loan_mut(obj: *mut z_owned_string_t) -> *mut z_loaned_string_t {
    run_loan(obj.cast()).cast_mut().cast()
}

/// Move-cast an owned string (pico `z_string_move`).
#[no_mangle]
pub unsafe extern "C" fn z_string_move(obj: *mut z_owned_string_t) -> *mut z_moved_string_t {
    obj as *mut z_moved_string_t
}

/// Take an owned string out of `src` into `dst` (pico `z_string_take`).
#[no_mangle]
pub unsafe extern "C" fn z_string_take(dst: *mut z_owned_string_t, src: *mut z_moved_string_t) {
    crate::abi::owned_row!(take z_owned_string_t, z_string_take);
    crate::abi::obj_move(dst.cast(), src.cast(), <z_owned_string_t>::facts());
}

/// Drop an owned string (pico `z_string_drop`).
#[no_mangle]
pub unsafe extern "C" fn z_string_drop(obj: *mut z_moved_string_t) {
    crate::abi::owned_row!(drop z_owned_string_t, z_string_drop);
    crate::abi::obj_drop(obj.cast(), <z_owned_string_t>::facts());
}

/// Pointer to a string's (NUL-terminated) bytes (pico `z_string_data`).
#[no_mangle]
pub unsafe extern "C" fn z_string_data(string: *const z_loaned_string_t) -> *const c_char {
    guard_val(|| {
        if string.is_null() {
            core::ptr::null()
        } else {
            (*string)._start.cast::<c_char>()
        }
    })
}

/// Logical length of a string, excluding the NUL terminator (pico
/// `z_string_len`).
#[no_mangle]
pub unsafe extern "C" fn z_string_len(string: *const z_loaned_string_t) -> usize {
    guard_val(|| if string.is_null() { 0 } else { (*string)._len })
}

/// Adopt a loaned string into an owned one, emptying the source view (pico
/// `z_string_take_from_loaned`). The string loaned form is a borrowed
/// `{ start, len }`, so "take" copies the borrowed bytes into a fresh owned
/// run (there is no transferable handle in a borrow) and clears the source view.
///
/// Caveat: if `src` was obtained via `z_string_loan[_mut]` on an owned string,
/// it points at that owned string's cached self-view; clearing it here leaves
/// that owned string's subsequent `z_string_loan` returning an empty
/// `{ null, 0 }` view (the owned run's box is untouched and still
/// freed on drop — no leak, no double-free). Idiomatic pico "take from loaned"
/// is applied to a fresh loaned handle, not an owned string's self-view.
#[no_mangle]
pub unsafe extern "C" fn z_string_take_from_loaned(
    dst: *mut z_owned_string_t,
    src: *mut z_loaned_string_t,
) -> ZResult {
    copy_run(dst.cast(), src.cast(), true, true)
}

// --- clone ------------------------------------------------------------------

/// Clone a payload (pico `z_bytes_clone`): the clone SHARES the original's
/// storage, and the caller's deleter, if the payload came with one, waits for
/// both. Only the slice and string clones below copy, as pico's do.
#[no_mangle]
pub unsafe extern "C" fn z_bytes_clone(
    dst: *mut z_owned_bytes_t,
    src: *const z_loaned_bytes_t,
) -> ZResult {
    guarded(|| {
        if dst.is_null() {
            return Z_ERR_NULL;
        }
        match bytes_read(src) {
            Some(buf) => store_bytes(dst, buf.try_clone()),
            None => refuse_owned(dst),
        }
    })
}

// --- the view-slice family + the slice iterator ----------------------------

/// Build a view slice borrowing the caller's buffer (pico
/// `z_view_slice_from_buf`). No copy and no ownership: the caller keeps `data`
/// alive for the view's lifetime.
#[no_mangle]
pub unsafe extern "C" fn z_view_slice_from_buf(
    slice: *mut z_view_slice_t,
    data: *const u8,
    len: usize,
) -> ZResult {
    slice_from(
        slice.cast(),
        data,
        len,
        None,
        core::ptr::null_mut(),
        SliceMode::SLICE_VIEW,
    )
}

/// Empty a view slice (pico `z_view_slice_empty`).
#[no_mangle]
pub unsafe extern "C" fn z_view_slice_empty(slice: *mut z_view_slice_t) {
    if slice.is_null() {
        return;
    }
    *slice = z_view_slice_t {
        _start: core::ptr::null(),
        _len: 0,
        _pad: [0usize; 2],
    };
}

/// `true` iff the view slice is empty (pico `z_view_slice_is_empty`).
#[no_mangle]
pub unsafe extern "C" fn z_view_slice_is_empty(slice: *const z_view_slice_t) -> bool {
    guard_val(|| slice.is_null() || (*slice)._len == 0)
}

/// Borrow a view slice immutably (pico `z_view_slice_loan`). A pointer
/// reinterpretation: slots 0/1 of a view ARE the loaned `{ start, len }`.
#[no_mangle]
pub unsafe extern "C" fn z_view_slice_loan(
    slice: *const z_view_slice_t,
) -> *const z_loaned_slice_t {
    slice as *const z_loaned_slice_t
}

/// Borrow a view slice mutably (pico `z_view_slice_loan_mut`).
#[no_mangle]
pub unsafe extern "C" fn z_view_slice_loan_mut(
    slice: *mut z_view_slice_t,
) -> *mut z_loaned_slice_t {
    slice as *mut z_loaned_slice_t
}

/// pico `z_bytes_slice_iterator_t` (`api/types.h:84-87`), 16 B measured:
/// `{ const _z_bytes_t *_bytes; size_t _slice_idx; }`.
///
/// Crosses the boundary BY VALUE out of [`z_bytes_get_slice_iterator`] and is
/// stack-allocated by the C caller, so the field order and size are ABI.
#[repr(C)]
pub struct z_bytes_slice_iterator_t {
    pub(crate) _bytes: *const z_loaned_bytes_t,
    pub(crate) _slice_idx: usize,
}

/// Start iterating a payload's underlying slices (pico
/// `z_bytes_get_slice_iterator`).
///
/// The slices are the PIECES a payload is made of (see `ByteBuf`), so upstream's
/// own `z_bytes.c` walks the same three slices on wz that it walks on the real
/// zenoh-pico.
///
/// An earlier cut of this function yielded ONE slice covering the whole payload
/// and argued it was faithful, on the grounds that upstream documents "no
/// guarantee is provided on the internal slices arrangement... the only provided
/// guarantee is on the bytes order" (`api/primitives.h:774-777`). That is what
/// the header says and it was still the wrong call: the two implementations
/// printed different output for the same program, and a drop-in is judged by
/// what the program prints, not by what the header permits.
///
/// An EMPTY payload yields nothing, matching pico's empty svec.
#[no_mangle]
pub unsafe extern "C" fn z_bytes_get_slice_iterator(
    bytes: *const z_loaned_bytes_t,
) -> z_bytes_slice_iterator_t {
    z_bytes_slice_iterator_t {
        _bytes: bytes,
        _slice_idx: 0,
    }
}

/// Advance a slice iterator, filling `out` with a view of the next slice (pico
/// `z_bytes_slice_iterator_next`). `false` at the end.
#[no_mangle]
pub unsafe extern "C" fn z_bytes_slice_iterator_next(
    iter: *mut z_bytes_slice_iterator_t,
    out: *mut z_view_slice_t,
) -> bool {
    guard_val(|| {
        if iter.is_null() || out.is_null() {
            return false;
        }
        let Some(buf) = bytes_ref((*iter)._bytes) else {
            return false;
        };
        let Some(piece) = buf.piece((*iter)._slice_idx) else {
            return false;
        };
        (*iter)._slice_idx = (*iter)._slice_idx.saturating_add(1);
        *out = z_view_slice_t {
            _start: piece.as_ptr(),
            _len: piece.len(),
            _pad: [0usize; 2],
        };
        true
    })
}

/// Deep-copy a slice (pico `z_slice_clone`).
#[no_mangle]
pub unsafe extern "C" fn z_slice_clone(
    dst: *mut z_owned_slice_t,
    src: *const z_loaned_slice_t,
) -> ZResult {
    copy_run(dst, src.cast_mut(), false, false)
}

/// Deep-copy a string (pico `z_string_clone`).
#[no_mangle]
pub unsafe extern "C" fn z_string_clone(
    dst: *mut z_owned_string_t,
    src: *const z_loaned_string_t,
) -> ZResult {
    copy_run(dst.cast(), src.cast_mut().cast(), true, false)
}

// --- R311y559: the rest of the container surface ----------------------------
//
// Everything below is a symbol the REAL `libzenohpico.so` defines and this
// cdylib did not, found by `wz-integration-tests/tests/pico_abi_symbol_census.rs`.
// A drop-in is a claim about the linker before it is a claim about behaviour: a
// program naming any of these did not fail a comparison, it failed to LINK, and
// no behavioural leg in this tree could reach it. They are ordinary members of
// the families already above and reuse the same state types.

/// Total payload length in bytes (pico `z_bytes_len`).
///
/// Across ALL pieces, not the first one, as upstream's `_z_bytes_len` sums the
/// arc-slice vector: a payload a writer's appends made is a chain of them.
///
/// # Safety
/// `bytes` must be null or a live loaned payload.
#[no_mangle]
pub unsafe extern "C" fn z_bytes_len(bytes: *const z_loaned_bytes_t) -> usize {
    guard_val(|| bytes_ref(bytes).map_or(0, |buf| buf.len()))
}

/// Whether a payload carries no bytes (pico `z_bytes_is_empty`).
///
/// # Safety
/// As [`z_bytes_len`].
#[no_mangle]
pub unsafe extern "C" fn z_bytes_is_empty(bytes: *const z_loaned_bytes_t) -> bool {
    guard_val(|| z_bytes_len(bytes) == 0)
}

/// Copy a loaned slice's bytes into an owned payload (pico
/// `z_bytes_copy_from_slice`).
///
/// # Safety
/// `bytes` must be valid and writable; `slice` must be null or a live loaned
/// slice.
#[no_mangle]
pub unsafe extern "C" fn z_bytes_copy_from_slice(
    bytes: *mut z_owned_bytes_t,
    slice: *const z_loaned_slice_t,
) -> ZResult {
    guarded(|| {
        if bytes.is_null() {
            return Z_ERR_NULL;
        }
        *bytes = z_owned_bytes_t::null_value();
        if slice.is_null() {
            return Z_ERR_NULL;
        }
        z_bytes_copy_from_buf(bytes, (*slice)._start, (*slice)._len)
    })
}

/// Move an owned slice into an owned payload (pico `z_bytes_from_slice`),
/// consuming the slice.
///
/// The slice is CONSUMED on every path, success or not — upstream's ownership
/// transfer is unconditional once the call is made, so an early return that
/// skipped the drop would leak the caller's value.
///
/// # Safety
/// `bytes` must be valid and writable; `slice` must be null or a valid moved
/// slice.
#[no_mangle]
pub unsafe extern "C" fn z_bytes_from_slice(
    bytes: *mut z_owned_bytes_t,
    slice: *mut z_moved_slice_t,
) -> ZResult {
    guarded(|| {
        if bytes.is_null() {
            // Still consume, per the paragraph above.
            z_slice_drop(slice);
            return Z_ERR_NULL;
        }
        *bytes = z_owned_bytes_t::null_value();
        let rc = if slice.is_null() {
            Z_ERR_NULL
        } else {
            match take_run(&mut (*slice)._this) {
                // The payload takes over the slice's storage rather than
                // copying it (pico moves the allocation), so its address is
                // the slice's and an aliased slice's deleter waits for it.
                Some(run) => store_bytes(bytes, Ok(run.taken_over())),
                None => Z_ERR_NULL,
            }
        };
        z_slice_drop(slice);
        rc
    })
}

/// Copy a loaned string's bytes into an owned payload (pico
/// `z_bytes_copy_from_string`). The NUL terminator is NOT copied — a payload's
/// length is the string's logical length.
///
/// # Safety
/// `bytes` must be valid and writable; `s` must be null or a live loaned string.
#[no_mangle]
pub unsafe extern "C" fn z_bytes_copy_from_string(
    bytes: *mut z_owned_bytes_t,
    s: *const z_loaned_string_t,
) -> ZResult {
    // A loaned string is a loaned slice in its words.
    z_bytes_copy_from_slice(bytes, s.cast())
}

/// Move an owned string into an owned payload (pico `z_bytes_from_string`),
/// consuming the string.
///
/// # Safety
/// `bytes` must be valid and writable; `s` must be null or a valid moved string.
#[no_mangle]
pub unsafe extern "C" fn z_bytes_from_string(
    bytes: *mut z_owned_bytes_t,
    s: *mut z_moved_string_t,
) -> ZResult {
    // A moved string is a moved slice in its words, released as one (`release_run`): the
    // payload takes over its own storage, minus its terminator.
    z_bytes_from_slice(bytes, s.cast())
}

/// Adopt a caller-allocated C string into an owned payload (pico
/// `z_bytes_from_str`).
///
/// The payload DESCRIBES the caller's string, and the deleter runs when the last
/// holder of it is dropped — after a clone, once both are; see
/// [`z_string_from_str`].
///
/// The deleter is owed on EVERY path once the call is made, a failed one
/// included: pico's ownership transfer is unconditional, so it is held in a
/// `Release` before anything can return early.
///
/// # Safety
/// `bytes` must be valid and writable; `value` must be null or a live
/// NUL-terminated string the deleter can release.
#[no_mangle]
pub unsafe extern "C" fn z_bytes_from_str(
    bytes: *mut z_owned_bytes_t,
    value: *mut c_char,
    deleter: Option<unsafe extern "C" fn(*mut c_void, *mut c_void)>,
    context: *mut c_void,
) -> ZResult {
    slice_from(
        bytes.cast(),
        value as *const u8,
        0,
        deleter,
        context,
        SliceMode::BYTES_TAKE_STR,
    )
}

/// Point a view slice at the payload's bytes WITHOUT copying (pico
/// `z_bytes_get_contiguous_view`, unstable).
///
/// Fails with `Z_EINVAL` on a payload that is not contiguous, which is
/// upstream's contract and not a limitation of this implementation: the export
/// exists precisely so a caller can distinguish "I can read this in place" from
/// "I must gather it", and returning a view over a copy would answer the
/// question wrongly while looking like it worked. An empty payload's view
/// starts at null. `view` is emptied by either refusal, so a caller that
/// reads it after one reads no bytes: zenoh-pico leaves it as it was for a
/// payload of more than one slice, and reads a null payload pointer unchecked.
///
/// # Safety
/// `bytes` must be null or a live loaned payload; `view` must be valid and
/// writable, and must not outlive `bytes`.
#[cfg(feature = "unstable-api")]
#[no_mangle]
pub unsafe extern "C" fn z_bytes_get_contiguous_view(
    bytes: *const z_loaned_bytes_t,
    view: *mut z_view_slice_t,
) -> ZResult {
    guarded(|| {
        if view.is_null() {
            return Z_ERR_NULL;
        }
        z_view_slice_empty(view);
        let Some(buf) = bytes_read(bytes) else {
            return Z_ERR_NULL;
        };
        let Some(bytes) = buf.flat() else {
            return crate::result::Z_EINVAL;
        };
        // A payload of no bytes is one of no slice, whose view zenoh-pico empties to start nowhere
        // (`vendor/zenoh-pico/src/api/api.c` @ `z_view_slice_empty(view);`), where an empty
        // slice of this crate's starts at a dangling address.
        let start = if bytes.is_empty() {
            core::ptr::null()
        } else {
            bytes.as_ptr()
        };
        *view = z_view_slice_t {
            _start: start,
            _len: bytes.len(),
            _pad: [0usize; 2],
        };
        Z_OK
    })
}

// --- slice constructors ------------------------------------------------------

/// Copy a buffer into an owned slice (pico `z_slice_copy_from_buf`).
///
/// # Safety
/// `slice` must be valid and writable; `data` must be null or point at `len`
/// readable bytes.
#[no_mangle]
pub unsafe extern "C" fn z_slice_copy_from_buf(
    slice: *mut z_owned_slice_t,
    data: *const u8,
    len: usize,
) -> ZResult {
    slice_from(
        slice.cast(),
        data,
        len,
        None,
        core::ptr::null_mut(),
        SliceMode::SLICE_COPY,
    )
}

/// Adopt a caller-owned buffer into an owned slice (pico `z_slice_from_buf`).
///
/// The slice DESCRIBES the caller's buffer — `z_slice_data` answers `data`
/// itself — and the deleter runs when the last holder of it is dropped, which is
/// after the payload the slice was moved into, if any. Held in a `Release`
/// before anything can return early, so a failed call still runs it, as pico's
/// unconditional ownership transfer requires.
///
/// # Safety
/// `slice` must be valid and writable; `data` must be null or point at `len`
/// readable bytes the deleter can release.
#[no_mangle]
pub unsafe extern "C" fn z_slice_from_buf(
    slice: *mut z_owned_slice_t,
    data: *mut u8,
    len: usize,
    deleter: Option<unsafe extern "C" fn(*mut c_void, *mut c_void)>,
    context: *mut c_void,
) -> ZResult {
    slice_from(
        slice.cast(),
        data,
        len,
        deleter,
        context,
        SliceMode::SLICE_TAKE,
    )
}

/// Build an EMPTY owned slice (pico `z_slice_empty`).
///
/// Present-but-zero-length, not null — the same distinction
/// [`z_bytes_empty`] documents, and for the same reason.
///
/// # Safety
/// `slice` must be null or valid and writable.
#[no_mangle]
pub unsafe extern "C" fn z_slice_empty(slice: *mut z_owned_slice_t) {
    let _ = guarded(|| {
        if slice.is_null() {
            return Z_ERR_NULL;
        }
        store_slice(slice, Ok(ByteBuf::new()))
    });
}

/// Whether a loaned slice carries no bytes (pico `z_slice_is_empty`).
///
/// # Safety
/// `slice` must be null or a live loaned slice.
#[no_mangle]
pub unsafe extern "C" fn z_slice_is_empty(slice: *const z_loaned_slice_t) -> bool {
    guard_val(|| z_slice_len(slice) == 0)
}

// --- string constructors + accessors -----------------------------------------

/// Build an EMPTY owned string (pico `z_string_empty`).
///
/// # Safety
/// `str_out` must be null or valid and writable.
#[no_mangle]
pub unsafe extern "C" fn z_string_empty(str_out: *mut z_owned_string_t) {
    let _ = guarded(|| {
        if str_out.is_null() {
            return Z_ERR_NULL;
        }
        store_string(str_out, ByteBuf::text_of(&[]))
    });
}

/// Whether a loaned string is zero-length (pico `z_string_is_empty`).
///
/// # Safety
/// `str_in` must be null or a live loaned string.
#[no_mangle]
pub unsafe extern "C" fn z_string_is_empty(str_in: *const z_loaned_string_t) -> bool {
    guard_val(|| z_string_len(str_in) == 0)
}

/// Copy a NUL-terminated C string into an owned string (pico
/// `z_string_copy_from_str`).
///
/// # Safety
/// `str_out` must be valid and writable; `value` must be null or a valid
/// NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn z_string_copy_from_str(
    str_out: *mut z_owned_string_t,
    value: *const c_char,
) -> ZResult {
    slice_from(
        str_out.cast(),
        value.cast(),
        0,
        None,
        core::ptr::null_mut(),
        SliceMode::STRING_COPY_STR,
    )
}

/// Copy an explicitly-sized substring into an owned string (pico
/// `z_string_copy_from_substr`).
///
/// # Safety
/// `str_out` must be valid and writable; `value` must be null or point at `len`
/// readable bytes.
#[no_mangle]
pub unsafe extern "C" fn z_string_copy_from_substr(
    str_out: *mut z_owned_string_t,
    value: *const c_char,
    len: usize,
) -> ZResult {
    slice_from(
        str_out.cast(),
        value.cast(),
        len,
        None,
        core::ptr::null_mut(),
        SliceMode::STRING_COPY,
    )
}

/// Reinterpret a loaned string as a loaned slice (pico `z_string_as_slice`).
///
/// A pointer reinterpretation, not a copy: both loaned forms are the SAME
/// `{ start, len }` borrow pair (see [`crate::abi`]), which is exactly why
/// upstream can hand back a `const z_loaned_slice_t *` into the string's own
/// storage. The NUL terminator is excluded, because `_len` is the logical
/// length.
///
/// # Safety
/// `str_in` must be null or a live loaned string; the result must not outlive
/// it.
#[no_mangle]
pub unsafe extern "C" fn z_string_as_slice(
    str_in: *const z_loaned_string_t,
) -> *const z_loaned_slice_t {
    str_in as *const z_loaned_slice_t
}

// --- the view-string family ---------------------------------------------------

/// Point a view string at a NUL-terminated C string (pico
/// `z_view_string_from_str`). No copy: the caller keeps `value` alive.
///
/// # Safety
/// `str_out` must be valid and writable; `value` must be null or a valid
/// NUL-terminated string that outlives the view.
#[no_mangle]
pub unsafe extern "C" fn z_view_string_from_str(
    str_out: *mut z_view_string_t,
    value: *const c_char,
) -> ZResult {
    slice_from(
        str_out.cast(),
        value.cast(),
        0,
        None,
        core::ptr::null_mut(),
        SliceMode::STRING_VIEW_STR,
    )
}

/// Point a view string at an explicitly-sized substring (pico
/// `z_view_string_from_substr`).
///
/// # Safety
/// `str_out` must be valid and writable; `value` must be null or point at `len`
/// readable bytes that outlive the view.
#[no_mangle]
pub unsafe extern "C" fn z_view_string_from_substr(
    str_out: *mut z_view_string_t,
    value: *const c_char,
    len: usize,
) -> ZResult {
    slice_from(
        str_out.cast(),
        value.cast(),
        len,
        None,
        core::ptr::null_mut(),
        SliceMode::STRING_VIEW,
    )
}

/// Zero a view string (pico `z_view_string_empty`).
///
/// # Safety
/// `str_out` must be null or valid and writable.
#[no_mangle]
pub unsafe extern "C" fn z_view_string_empty(str_out: *mut z_view_string_t) {
    if str_out.is_null() {
        return;
    }
    *str_out = z_view_string_t {
        _start: core::ptr::null(),
        _len: 0,
        _pad: [0usize; 2],
    };
}

/// Whether a view string points at nothing (pico `z_view_string_is_empty`).
///
/// # Safety
/// `str_in` must be null or a valid view string.
#[no_mangle]
pub unsafe extern "C" fn z_view_string_is_empty(str_in: *const z_view_string_t) -> bool {
    guard_val(|| str_in.is_null() || (*str_in)._start.is_null() || (*str_in)._len == 0)
}

/// Mutably borrow a view string (pico `z_view_string_loan_mut`) — the offset-0
/// reinterpretation its immutable sibling already uses.
///
/// # Safety
/// `str_in` must be null or a valid view string.
#[no_mangle]
pub unsafe extern "C" fn z_view_string_loan_mut(
    str_in: *mut z_view_string_t,
) -> *mut z_loaned_string_t {
    str_in as *mut z_loaned_string_t
}

#[cfg(test)]
impl Block {
    /// How many hold this block.
    pub(crate) fn holders(&self) -> usize {
        self.head().refs.load(Ordering::Relaxed)
    }

    /// Count `holders` of this block, whoever holds it, and answer how many were counted: how a
    /// test reaches the count past which a share is refused.
    #[cfg(feature = "connectivity")]
    pub(crate) fn count_holders(&self, holders: usize) -> usize {
        self.head().refs.swap(holders, Ordering::Relaxed)
    }
}

#[cfg(test)]
impl ByteBuf {
    /// How many hold the block this payload holds a share of; none for a payload with no block.
    pub(crate) fn holders(&self) -> usize {
        self.block
            .as_ref()
            .map_or(0, |block| block.head().refs.load(Ordering::Relaxed))
    }
}

#[cfg(test)]
pub(crate) mod block_tests {
    use super::*;

    /// Where this thread's payload blocks come from.
    #[derive(Clone, Copy)]
    pub(super) enum Blocks {
        /// The process's pools, which every test takes from.
        Pools,
        /// None: every take is refused, as pools with none free refuse it.
        Refused,
        /// An arena of the test's own, of the process's arena's shape ([`blocks_of_an_arena`]).
        Arena,
    }

    /// An arena of a test's own and the span of the heap it lies over.
    struct OwnArena {
        arena: crate::process_pool::PayloadArena,
        span: NonNull<u8>,
        layout: std::alloc::Layout,
    }

    std::thread_local! {
        /// Where this thread's payload blocks come from ([`blocks_refused`], [`blocks_of_an_arena`]).
        pub(super) static BLOCKS: core::cell::Cell<Blocks> = const {
            core::cell::Cell::new(Blocks::Pools)
        };
        /// This thread's own arena while a test runs on it ([`blocks_of_an_arena`]).
        static ARENA: core::cell::RefCell<Option<OwnArena>> = const {
            core::cell::RefCell::new(None)
        };
    }

    /// Run `f` with this thread's payload blocks from `from`. The arena is the process's, which
    /// the other tests take from meanwhile: a test that took every block to be refused one, or most
    /// of it to write its most, would refuse theirs too.
    fn with_blocks<R>(from: Blocks, f: impl FnOnce() -> R) -> R {
        BLOCKS.set(from);
        let out = f();
        BLOCKS.set(Blocks::Pools);
        out
    }

    /// Run `f` with every payload block this thread asks for refused.
    pub(crate) fn blocks_refused<R>(f: impl FnOnce() -> R) -> R {
        with_blocks(Blocks::Refused, f)
    }

    /// Run `f` with this thread's payload blocks taken from an arena of its own over `bytes` bytes,
    /// of the process's arena's shape, handed the room of the largest block it holds: what `f`
    /// takes and is refused does not hang on what the tests beside it hold of the process's arena.
    /// Every block `f` took is given back when it returns.
    pub(crate) fn blocks_of_an_arena<R>(bytes: usize, f: impl FnOnce(usize) -> R) -> R {
        let layout = std::alloc::Layout::from_size_align(bytes, 16).expect("a span's layout");
        // SAFETY: a layout of some bytes.
        let span = NonNull::new(unsafe { std::alloc::alloc(layout) }).expect("the test's heap");
        let control = crate::process_pool::PayloadArena::control_bytes(bytes);
        let area = bytes
            .checked_sub(control)
            .expect("the bytes hold the control");
        // SAFETY: the span is this arena's alone until it is given back below, after the arena:
        // its control at its start, its blocks after it.
        let arena =
            unsafe { crate::process_pool::PayloadArena::new(span, span.add(control), area) }
                .expect("the bytes hold the control and a block");
        let room = arena.area_bytes() - HEAD;
        ARENA.set(Some(OwnArena {
            arena,
            span,
            layout,
        }));
        let out = with_blocks(Blocks::Arena, || f(room));
        let OwnArena {
            arena,
            span,
            layout,
        } = ARENA.take().expect("the arena laid above");
        assert_eq!(
            arena.free_bytes(),
            arena.area_bytes(),
            "every block given back"
        );
        // SAFETY: the span allocated above, which the arena, read for the last time just now,
        // was the one to reach.
        unsafe { std::alloc::dealloc(span.as_ptr(), layout) };
        out
    }

    /// A block of at least `bytes` bytes from this thread's own arena ([`blocks_of_an_arena`]).
    pub(super) fn arena_block(bytes: usize, kind: usize) -> Option<(NonNull<u8>, usize)> {
        ARENA.with_borrow_mut(|own| own.as_mut()?.arena.take_holding(bytes, kind))
    }

    /// Give `at` back to this thread's own arena; `false` when it lies in none.
    ///
    /// # Safety
    /// A place of the arena is a block it handed out, given back once.
    pub(super) unsafe fn give_back_to_arena(at: NonNull<u8>) -> bool {
        ARENA.with_borrow_mut(|own| match own.as_mut() {
            // SAFETY: the caller's.
            Some(own) if own.arena.holds(at) => unsafe { own.arena.give(at) }.is_some(),
            _ => false,
        })
    }

    /// The free bytes of this thread's own arena ([`blocks_of_an_arena`]); 0 with none.
    #[cfg(feature = "placed-channels")]
    pub(crate) fn arena_free_bytes() -> usize {
        ARENA.with_borrow(|own| own.as_ref().map_or(0, |own| own.arena.free_bytes()))
    }

    /// The bytes of the largest free block of this thread's own arena ([`blocks_of_an_arena`]).
    fn arena_largest_free() -> usize {
        ARENA.with_borrow_mut(|own| own.as_mut().map_or(0, |own| own.arena.largest_free()))
    }

    /// A payload that is a part of a block holding more is never written after: a writer made of it
    /// opens a piece of its own for what it writes, and the bytes of the block after the part stay
    /// as they were; it is kept as the block of a slice copied, as its bytes do not start the block,
    /// the bytes before it never read as its own. Turned red by a write into the room of a piece the
    /// writer did not open (`ChainWriter::write_all`), or by dropping the start test in
    /// `ByteBuf::into_block`.
    #[test]
    fn a_part_of_a_block_is_copied_before_it_is_written_or_kept() {
        let like = ByteBuf::copy_of(b"cd").expect("room");
        let (ab, cd) = (
            ByteBuf::copy_of(b"ab").expect("room"),
            like.try_clone().expect("room"),
        );
        let parts = [&ab, &cd];
        let mut starts = [core::ptr::null::<u8>(); 2];
        let block = Block::laid(&parts, &mut starts, LayIn::ARENA).expect("room");
        // SAFETY: `laid` wrote "cd" at `starts[1]` of `block`.
        let part = unsafe { ByteBuf::part_of(Some(&block), starts[1], &like) }.expect("a share");
        assert_eq!(part.holders(), 2);
        drop(block);
        assert_eq!(part.as_slice(), b"cd");
        let mut writer = ChainWriter::of(part);
        writer.write_all(b"ef").expect("room");
        assert_eq!(walk(writer.finish()), [b"cd".to_vec(), b"ef".to_vec()]);

        let block = Block::laid(&parts, &mut starts, LayIn::ARENA).expect("room");
        // SAFETY: as above.
        let kept = unsafe { ByteBuf::part_of(Some(&block), starts[1], &like) }.expect("a share");
        drop(block);
        let slice = kept.kept().expect("room");
        assert_eq!((slice.as_slice(), slice.holders()), (&b"cd"[..], 1));
    }

    /// Counts the releases of a caller's buffer.
    unsafe extern "C" fn count_release(_value: *mut c_void, context: *mut c_void) {
        (*context.cast::<AtomicUsize>()).fetch_add(1, Ordering::SeqCst);
    }

    /// Where a payload's bytes start, as the payload reaches them: past its payload too, to the
    /// terminator a string's block holds.
    fn start_of(buf: &ByteBuf) -> *const u8 {
        buf.start.as_ptr().cast_const()
    }

    /// An empty payload holds no block, and neither does its clone.
    #[test]
    fn an_empty_payload_holds_no_block() {
        let empty = ByteBuf::copy_of(&[]).expect("no room is asked for");
        assert!(empty.block.is_none());
        let clone = empty.try_clone().expect("no room is asked for");
        assert!(clone.block.is_none());
        assert!(clone.as_slice().is_empty());
    }

    /// A clone shares the block of the payload it was made from, which holds its bytes once, and
    /// a copy has a block of its own.
    #[test]
    fn a_clone_shares_the_block_and_a_copy_has_its_own() {
        let first = ByteBuf::copy_of(b"shared bytes").expect("room for a payload");
        let clone = first.try_clone().expect("a share takes no room");
        assert_eq!(start_of(&clone), start_of(&first), "the same block");
        let copy = first.copied().expect("room for a copy");
        assert_ne!(start_of(&copy), start_of(&first), "a block of its own");
        assert_eq!(copy.as_slice(), b"shared bytes");
        drop(first);
        assert_eq!(
            clone.as_slice(),
            b"shared bytes",
            "the block lives with its last holder"
        );
    }

    /// A lent payload's clone is a copy, which outlives the lender's bytes.
    #[test]
    fn a_lent_payloads_clone_is_a_copy() {
        let lender = b"lent".to_vec();
        // SAFETY: `lender` outlives the lent payload, dropped first.
        let lent = unsafe { ByteBuf::lent(&lender) };
        let clone = lent.try_clone().expect("room for a copy");
        assert_ne!(start_of(&clone), lender.as_ptr());
        drop(lent);
        drop(lender);
        assert_eq!(clone.as_slice(), b"lent");
    }

    /// A lent payload read where a link lent it from a session's receive buffer clones as a share
    /// of that buffer: the clone reads the bytes where they lie, copying none, the buffer stays out
    /// of its pool after its link lets it go, and the clone's drop gives it back. CONTROL: the same
    /// payload lent with no buffer named clones as a copy. While the pool has no other buffer for its
    /// links to read into, a clone copies, and one of no bytes takes no share. Turned red by a clone
    /// that copies a payload whose buffer is named (`ByteBuf::lent_in` keeping no block), by one that
    /// shares the pool's last buffer (`ByteBuf::try_clone` not copying where none is to be shared),
    /// by one that keeps a buffer for no byte, or by a drop that gives a receive buffer to the
    /// process pool instead (`Block`'s drop not reading `RECEIVE`).
    #[cfg(target_has_atomic = "8")]
    #[test]
    fn a_clone_of_a_lent_payload_shares_its_receive_buffer_and_copies_no_byte() {
        use core::sync::atomic::AtomicBool;
        use wz_session_core::bounded::{Arena, ARENA_ALIGN};

        #[derive(Clone, Copy)]
        #[repr(C, align(16))]
        struct Region([u8; ARENA_ALIGN]);

        let bytes = Arena::counted_cells_bytes(64, 2).expect("a small pool");
        let region: &'static mut [Region] =
            std::vec![Region([0; ARENA_ALIGN]); bytes.div_ceil(ARENA_ALIGN)].leak();
        // SAFETY: the region is aligned to `ARENA_ALIGN`, holds at least `bytes` bytes, and is
        // leaked, so nothing else uses it and it outlives the pool and every holder.
        let mut arena = unsafe { Arena::over(NonNull::from(region).cast::<u8>(), bytes) };
        let pool = arena
            .lend_counted_cells_of::<AtomicBool>(64, 2)
            .expect("the pool");

        let mut link = pool.claim().expect("the link's buffer");
        link.as_mut_slice()[10..17].copy_from_slice(b"payload");
        let payload = &link.as_slice()[10..17];
        let at = payload.as_ptr();
        let cell = pool.payload_cell();
        assert!(cell.is_some(), "the pool's count is atomic");

        // SAFETY: `link` holds the buffer the bytes lie in while the lent payloads live.
        let control = unsafe { ByteBuf::lent_in(payload, None) };
        let copied = control.try_clone().expect("room for a copy");
        assert_ne!(start_of(&copied), at, "CONTROL: no buffer named, a copy");

        // SAFETY: as above.
        let lent = unsafe { ByteBuf::lent_in(payload, cell) };
        let other = pool.claim().expect("the pool's other buffer");
        let last = lent.try_clone().expect("room for a copy");
        assert_ne!(start_of(&last), at, "the links have no buffer beside it");
        assert_eq!(last.as_slice(), b"payload");
        drop(other);
        let clone = lent.try_clone().expect("a share takes no room");
        assert_eq!(start_of(&clone), at, "read where the link lent it");
        assert_eq!(clone.as_slice(), b"payload");

        // SAFETY: as above.
        let none = unsafe { ByteBuf::lent_in(&payload[..0], cell) };
        let empty = none.try_clone().expect("no byte takes no room");
        assert!(empty.block.is_none() && empty.as_slice().is_empty());

        drop(link);
        assert_eq!(
            pool.in_use(),
            1,
            "the clone keeps the buffer its link let go"
        );
        assert_eq!(clone.as_slice(), b"payload", "as it lies");
        drop(clone);
        assert_eq!(
            pool.in_use(),
            0,
            "the last holder gives it back to its pool"
        );
        drop(copied);
    }

    /// The caller's release runs once, when the last holder of its alias goes, and an alias reads
    /// the caller's bytes where they lie.
    #[test]
    fn an_alias_is_released_once_by_its_last_holder() {
        let released = AtomicUsize::new(0);
        let bytes = *b"caller's";
        let release = Release::new(
            Some(count_release),
            bytes.as_ptr().cast_mut().cast::<c_void>(),
            (&released as *const AtomicUsize)
                .cast_mut()
                .cast::<c_void>(),
        );
        // SAFETY: `bytes` outlive the payload and its clone, both dropped below.
        let alias = unsafe { ByteBuf::aliased(bytes.as_ptr(), bytes.len(), release) }
            .expect("room for the record");
        assert_eq!(start_of(&alias), bytes.as_ptr(), "the caller's own bytes");
        let clone = alias.try_clone().expect("a share takes no room");
        drop(alias);
        assert_eq!(released.load(Ordering::SeqCst), 0, "a holder is left");
        drop(clone);
        assert_eq!(
            released.load(Ordering::SeqCst),
            1,
            "released once, by the last"
        );
    }

    /// A payload over bytes no deleter releases holds no block of a pool, whichever door made it,
    /// and neither does its clone, and neither counts itself: both read the caller's bytes where
    /// they lie, and a writer it is appended to holds them as a piece of its own that reads them
    /// where they lie, after the writer's bytes or alone; none of them taken is an empty payload
    /// of no block. CONTROL: the same bytes with a deleter are a block's. Turned red by a door
    /// taking a block for them, by a clone that copies them, or by a chain's readers
    /// reading the mark they stand by as a chain's.
    #[test]
    fn a_payload_no_deleter_releases_holds_no_block_of_a_pool() {
        let text = c"standing";
        let (at, len) = (text.as_ptr().cast::<u8>(), text.count_bytes());
        // SAFETY: each pointer handed over points at a live value of its type or at `text`, which
        // outlives every payload made over it, and each owned value is dropped once.
        unsafe {
            let mut buf = z_owned_bytes_t::null_value();
            let mut of_text = z_owned_bytes_t::null_value();
            let mut given = z_owned_bytes_t::null_value();
            assert_eq!(
                crate::platform::z_bytes_from_static_buf(&mut buf, at, len),
                Z_OK
            );
            assert_eq!(z_bytes_from_static_str(&mut of_text, text.as_ptr()), Z_OK);
            let null = core::ptr::null_mut();
            assert_eq!(
                crate::platform::z_bytes_from_buf(&mut given, at.cast_mut(), len, None, null),
                Z_OK
            );
            for owned in [&mut buf, &mut of_text, &mut given] {
                let payload = bytes_ref(z_bytes_loan(owned)).expect("a payload");
                assert!(payload.stands(), "no block is taken");
                assert_eq!(
                    (start_of(payload), payload.as_slice()),
                    (at, &b"standing"[..])
                );
                assert_eq!(payload.pieces(), 1);
                assert_eq!(payload.flat(), Some(&b"standing"[..]));

                let mut clone = z_owned_bytes_t::null_value();
                assert_eq!(z_bytes_clone(&mut clone, z_bytes_loan(owned)), Z_OK);
                let shared = bytes_ref(z_bytes_loan(&clone)).expect("a clone");
                assert!(shared.stands(), "and none by its clone");
                assert_eq!((start_of(shared), shared.size()), (at, len));
                z_bytes_drop(z_bytes_move(owned));
                assert_eq!(shared.as_slice(), b"standing");

                let mut writer = ChainWriter::new();
                writer.write_all(b"on").expect("room");
                let share = || shared.try_clone().expect("a share takes no room");
                writer.append(share()).expect("room for its table");
                let ends = [writer.piece(0), writer.piece(1), writer.piece(2)];
                assert_eq!(ends, [Some(&b"on"[..]), Some(&b"standing"[..]), None]);
                let mut alone = ChainWriter::new();
                alone.append(share()).expect("no table to make");
                assert_eq!(
                    (alone.pieces(), alone.piece(0)),
                    (1, Some(&b"standing"[..]))
                );
                assert_eq!(
                    alone.piece(0).map(<[u8]>::as_ptr),
                    Some(at),
                    "where they lie"
                );
                assert!(alone.stands(), "the payload itself, no block taken");
                let again = writer.try_clone().expect("a share takes no room");
                assert_eq!(again.holders(), 2, "a chain, its table a block");
                assert_eq!(shared.as_slice(), b"standing");
                z_bytes_drop(z_bytes_move(&mut clone));
            }

            let released = AtomicUsize::new(0);
            let counter = core::ptr::from_ref(&released).cast_mut().cast::<c_void>();
            assert_eq!(
                crate::platform::z_bytes_from_buf(
                    &mut given,
                    at.cast_mut(),
                    len,
                    Some(count_release),
                    counter,
                ),
                Z_OK
            );
            let payload = bytes_ref(z_bytes_loan(&given)).expect("a payload");
            assert_eq!(payload.holders(), 1, "CONTROL: a deleter's is a block's");
            z_bytes_drop(z_bytes_move(&mut given));
            assert_eq!(released.load(Ordering::SeqCst), 1);

            // A null buffer of some length is refused, not read as empty
            // (`a_null_buffer_of_some_length_is_refused_by_every_payload_constructor`).
            assert_eq!(
                crate::platform::z_bytes_from_static_buf(&mut buf, at, 0),
                Z_OK
            );
            let empty = bytes_ref(z_bytes_loan(&buf)).expect("a payload");
            assert!(
                empty.as_slice().is_empty(),
                "none of the bytes: an empty payload"
            );
            assert!(empty.block.is_none(), "and no block");
            z_bytes_drop(z_bytes_move(&mut buf));
        }
    }

    /// A writer cuts its pieces where zenoh-pico's writer cuts its slices
    /// (`vendor/zenoh-pico/src/collections/bytes.c` @ `_z_slice_t s = _z_slice_make(writer->cache->len * 2);`):
    /// the first write is a piece of exactly its bytes, the next opens one of twice the last
    /// piece's length and fills it before it opens another, an append closes the last piece, and
    /// the write after it is a piece of exactly its bytes again. A payload of two writes is no one
    /// slice, as zenoh-pico's contiguous view refuses one. A write within the last piece's room
    /// fills it where it lies, and a refused write leaves the writer as it was. Turned red by a
    /// cut that is not twice the last piece's length, a write that grows a piece it did not open,
    /// or a refused write that keeps what it wrote.
    #[test]
    fn a_writer_cuts_its_pieces_where_zenoh_pico_cuts_them() {
        let mut writer = ChainWriter::new();
        writer.write_all(b"ab").expect("room");
        assert_eq!((writer.pieces(), writer.room), (1, 0), "exactly its bytes");
        writer.write_all(b"c").expect("room");
        assert_eq!(
            (writer.pieces(), writer.room),
            (2, 3),
            "twice the last piece's length"
        );
        assert!(writer.flat().is_none(), "two writes are no one slice");
        let second = writer.piece(1).map(<[u8]>::as_ptr);
        writer.write_all(b"def").expect("room");
        assert_eq!(
            (writer.pieces(), writer.piece(1).map(<[u8]>::as_ptr)),
            (2, second),
            "a write within the room fills it where it lies"
        );
        writer.write_all(b"gh").expect("room");
        assert_eq!(writer.room, 6, "the third piece is twice the second");
        writer
            .append(ByteBuf::copy_of(b"XY").expect("room"))
            .expect("room");
        writer.write_all(b"z").expect("room");
        writer.write_all(b"12").expect("room");
        let (extent, room, before) = (writer.extent, writer.room, bytes_of(&writer));
        assert_eq!(
            blocks_refused(|| writer.write_all(b"345")),
            Err(NoRoom),
            "no block for the next cut"
        );
        assert_eq!(
            (writer.extent, writer.room, bytes_of(&writer)),
            (extent, room, before)
        );
        assert_eq!(
            walk(writer.finish()),
            [
                b"ab".to_vec(),
                b"cdef".to_vec(),
                b"gh".to_vec(),
                b"XY".to_vec(),
                b"z".to_vec(),
                b"12".to_vec()
            ]
        );
    }

    /// A write refused for a block once it has filled the last piece's room leaves the writer as
    /// it was: its length, its room, its pieces and its bytes, the bytes it wrote into that room
    /// cut back; the same write is written whole once a block is free. Turned red by a refused
    /// write that keeps the bytes it put into the last piece, or one that leaves the room it filled
    /// promised to the next write.
    #[test]
    fn a_write_refused_for_a_block_leaves_the_writer_as_it_was() {
        let mut writer = ChainWriter::new();
        writer.write_all(b"ab").expect("room");
        writer.write_all(b"c").expect("room");
        let (extent, room, pieces, before) = (
            writer.extent,
            writer.room,
            writer.pieces(),
            bytes_of(&writer),
        );
        assert_eq!(
            (pieces, room),
            (2, 3),
            "CONTROL: room left in the last piece"
        );
        assert_eq!(
            blocks_refused(|| writer.write_all(b"defgh")),
            Err(NoRoom),
            "no block to open"
        );
        assert_eq!(
            (
                writer.extent,
                writer.room,
                writer.pieces(),
                bytes_of(&writer)
            ),
            (extent, room, pieces, before)
        );
        writer.write_all(b"defgh").expect("room");
        assert_eq!(bytes_of(&writer), b"abcdefgh");
        assert_eq!(
            walk(writer.finish()),
            [b"ab".to_vec(), b"cdef".to_vec(), b"gh".to_vec()]
        );
    }

    /// A writer is bounded by the payload arena alone, as zenoh-pico's by its heap: on the build's
    /// own arena, whatever its limits make it, writes of a thousand bytes are pieces cut where
    /// zenoh-pico cuts them, each twice the last, until the next cut is one no free block holds,
    /// where the write is refused with pico's out of memory and the writer is as it was, though a
    /// free block may hold a shorter cut. The arena of the default limits holds seven pieces, past
    /// the 69,632 bytes sixteen pieces of the largest block held. Turned red by a cut clamped to a
    /// block's room, a limit of pieces, or a refusal that falls back to a shorter cut, comes while
    /// a free block holds the cut, or keeps what it wrote.
    #[test]
    fn a_writer_is_bounded_by_the_arena_alone() {
        blocks_of_an_arena(crate::process_pool::built_arena_bytes(), |room| {
            let mut writer = ChainWriter::new();
            let mut whole = Vec::new();
            let mut round = 0usize;
            let refused = loop {
                let chunk: Vec<u8> = (0..1000usize).map(|k| ((k + round) % 251) as u8).collect();
                let before = (writer.extent, writer.room, writer.pieces());
                match writer.write_all(&chunk) {
                    Ok(()) => whole.extend_from_slice(&chunk),
                    Err(no_room) => break (no_room, before),
                }
                assert!(whole.len() <= room, "no more than the arena's room");
                round += 1;
            };
            assert_eq!(refused.0, NoRoom);
            assert_eq!(NoRoom.code(), crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY);
            assert_eq!(
                (writer.extent, writer.room, writer.pieces()),
                refused.1,
                "refused as it was"
            );
            assert_eq!(bytes_of(&writer), whole);
            let pieces = writer.pieces();
            let cuts: Vec<usize> = (0..pieces).map(|k| 1000usize << k).collect();
            let mut lens: Vec<usize> = (0..pieces)
                .filter_map(|k| writer.piece(k).map(<[u8]>::len))
                .collect();
            if let Some(last) = lens.last_mut() {
                *last += writer.room;
            }
            assert_eq!(lens, cuts, "each cut twice the last");
            let cut = 1000usize << pieces;
            let block = (cut + HEAD).next_multiple_of(wz_heap::tlsf::GRANULE);
            let largest = arena_largest_free();
            assert!(
                largest < block,
                "refused only where no free block holds the cut: {largest} free, {block} asked"
            );
            if room == 137_024 - 240 - HEAD {
                assert_eq!(pieces, 7, "the default limits' arena");
                assert!(whole.len() > 69_632);
                assert!(largest >= 1024, "a free block a shorter cut would fit");
            }
        });
    }

    /// Payloads appended to a writer are pieces of their own, each the payload moved in, so clones
    /// of one appended twice are two holders of its block. Turned red by an append that copies a
    /// piece's bytes or merges it into the one before it.
    #[test]
    fn appended_payloads_are_pieces_of_their_own_and_share_their_blocks() {
        let mut writer = ChainWriter::of(ByteBuf::copy_of(b"head").expect("room"));
        let tail = ByteBuf::copy_of(b"tail").expect("room");
        for _ in 0..2 {
            let share = tail.try_clone().expect("a share takes no room");
            writer.append(share).expect("room");
        }
        assert_eq!(bytes_of(&writer), b"headtailtail");
        assert_eq!(writer.len(), 12);
        assert_eq!(writer.pieces(), 3);
        assert_eq!(writer.piece(0), Some(&b"head"[..]));
        assert_eq!(writer.piece(1), Some(&b"tail"[..]));
        assert_eq!(writer.piece(2), Some(&b"tail"[..]));
        assert_eq!(writer.piece(3), None);
        assert_eq!(writer.flat(), None, "a chain lies in no one slice");
        let shared = writer.piece(1).expect("a piece").as_ptr();
        assert_eq!(shared, start_of(&tail), "no byte copied");
        assert_eq!(tail.holders(), 3);
        assert_eq!(tail.as_slice(), b"tail");
        drop(writer);
        assert_eq!(
            tail.holders(),
            1,
            "the last holder of a table lets its pieces go"
        );
    }

    /// A payload appended to an empty writer is its first piece, with no empty one before it.
    /// Turned red by an append that keeps a piece for the writer's bytes it never had.
    #[test]
    fn an_append_to_an_empty_writer_starts_at_its_first_piece() {
        let mut writer = ChainWriter::new();
        writer
            .append(ByteBuf::copy_of(b"ab").expect("room"))
            .expect("room");
        assert_eq!(writer.pieces(), 1);
        assert_eq!(writer.piece(0), Some(&b"ab"[..]));
        assert_eq!(writer.piece(1), None);
        assert_eq!(
            writer.finish().flat(),
            Some(&b"ab"[..]),
            "one piece lies in one slice"
        );
    }

    /// A chain appended to a writer brings each of its pieces, in order, and no index past the
    /// last names one; a write after an append opens a piece of its own, as zenoh-pico's writer
    /// opens a slice once an append dropped its cache.
    #[test]
    fn a_chain_appends_each_of_its_pieces() {
        let mut writer = ChainWriter::of(ByteBuf::copy_of(b"x").expect("room"));
        writer
            .append(ByteBuf::copy_of(b"ab").expect("room"))
            .expect("room");
        let mut parts = ChainWriter::of(ByteBuf::copy_of(b"p").expect("room"));
        parts
            .append(ByteBuf::copy_of(b"q").expect("room"))
            .expect("room");
        parts.write_all(b"rs").expect("room");
        let share = parts.try_clone().expect("a share takes no room");
        writer.append(share).expect("room");
        assert_eq!(bytes_of(&writer), b"xabpqrs");
        let all: Vec<_> = (0..writer.pieces())
            .filter_map(|k| writer.piece(k))
            .collect();
        assert_eq!(all, [&b"x"[..], b"ab", b"p", b"q", b"rs"]);
        assert_eq!(writer.piece(usize::MAX), None);
        assert_eq!(
            bytes_of(&parts),
            b"pqrs",
            "a chain another holder reads is left whole"
        );
    }

    /// An append moves the payload in and counts no holder: one appended to an empty writer is the
    /// writer's as it is, a chain its table with it, with no block taken; one appended after it
    /// takes the one table both lie in; and a chain of its own gives up its pieces. A refused table
    /// leaves the writer as it was. Turned red by an append that shares a piece it was moved, or
    /// that makes a table for one piece.
    #[test]
    fn an_append_moves_the_payload_and_takes_one_table_for_two() {
        let payload = |bytes: &[u8]| ByteBuf::copy_of(bytes).expect("room");
        let (first, second) = (payload(b"ab"), payload(b"cd"));
        let at = [start_of(&first), start_of(&second)];
        let mut writer = ChainWriter::new();
        assert_eq!(
            blocks_refused(|| writer.append(first)),
            Ok(()),
            "no table for one payload"
        );
        assert!(writer.table().is_none());
        assert_eq!(
            blocks_refused(|| writer.append(second.try_clone()?)),
            Err(NoRoom)
        );
        assert_eq!((bytes_of(&writer), writer.pieces()), (b"ab".to_vec(), 1));
        writer.append(second).expect("room for the table");
        let held: Vec<_> = (writer.piece_bufs().iter())
            .map(|piece| (start_of(piece), piece.holders()))
            .collect();
        assert_eq!(held, [(at[0], 1), (at[1], 1)], "each piece itself");
        let table = writer.table().map(Block::contents);

        let mut whole = ChainWriter::new();
        assert_eq!(blocks_refused(|| whole.append(writer.finish())), Ok(()));
        assert_eq!(whole.table().map(Block::contents), table, "its table too");

        let mut after = ChainWriter::of(payload(b"x"));
        after.append(whole.finish()).expect("room for the table");
        let held: Vec<_> = (after.piece_bufs().iter())
            .map(|piece| (start_of(piece), piece.holders()))
            .collect();
        assert_eq!(
            held[1..],
            [(at[0], 1), (at[1], 1)],
            "moved out of the chain"
        );
        assert_eq!(walk(after.finish()), [&b"x"[..], b"ab", b"cd"]);
    }

    /// An empty payload appended brings no piece, not an empty one, and the writer's own bytes
    /// stay its one piece, with no table. Turned red by an append that keeps a piece for a payload
    /// of no byte.
    #[test]
    fn an_empty_payload_appended_brings_no_piece() {
        let mut writer = ChainWriter::of(ByteBuf::copy_of(b"x").expect("room"));
        writer.append(ByteBuf::new()).expect("room");
        assert!(writer.table().is_none());
        assert_eq!(writer.pieces(), 1);
        assert_eq!(writer.piece(0), Some(&b"x"[..]));
        assert_eq!(writer.piece(1), None);
    }

    /// Three payloads appended to an empty writer are read back as three slices through the slice
    /// iterator; the first write after them opens a fourth of exactly its bytes and the next opens
    /// a fifth, as zenoh-pico's writer does; a writer made of a payload writes after its bytes in a
    /// piece of its own. Turned red by a write after an append that grows the appended piece.
    #[test]
    fn a_write_after_an_append_opens_a_piece_of_its_bytes() {
        let mut writer = ChainWriter::new();
        for part in [&b"ab"[..], b"c", b"def"] {
            writer
                .append(ByteBuf::copy_of(part).expect("room"))
                .expect("room");
        }
        writer.write_all(b"gh").expect("room");
        writer.write_all(b"ij").expect("room");
        assert_eq!(
            walk(writer.finish()),
            [
                b"ab".to_vec(),
                b"c".to_vec(),
                b"def".to_vec(),
                b"gh".to_vec(),
                b"ij".to_vec()
            ]
        );
        let mut held = ChainWriter::of(ByteBuf::copy_of(b"x").expect("room"));
        held.write_all(b"y").expect("room");
        held.append(ByteBuf::copy_of(b"z").expect("room"))
            .expect("room");
        assert_eq!(
            walk(held.finish()),
            [b"x".to_vec(), b"y".to_vec(), b"z".to_vec()]
        );
    }

    /// An append or a write to a chain whose table a clone shares makes the writer a table of its
    /// own, sharing the pieces: the other holder reads the pieces it held. Turned red by a write
    /// into a table another holder reads.
    #[test]
    fn a_chain_shared_by_a_clone_is_left_to_it() {
        let mut writer = ChainWriter::of(ByteBuf::copy_of(b"ab").expect("room"));
        writer
            .append(ByteBuf::copy_of(b"cd").expect("room"))
            .expect("room");
        let held = writer.try_clone().expect("a share takes no room");
        assert_eq!(held.holders(), 2, "the table is shared");
        writer
            .append(ByteBuf::copy_of(b"ef").expect("room"))
            .expect("room");
        writer.write_all(b"gh").expect("room");
        assert_eq!((held.holders(), writer.holders()), (1, 1));
        assert_eq!(walk(held), [b"ab".to_vec(), b"cd".to_vec()]);
        assert_eq!(
            walk(writer.finish()),
            [
                b"ab".to_vec(),
                b"cd".to_vec(),
                b"ef".to_vec(),
                b"gh".to_vec()
            ]
        );
    }

    /// A writer appended forty payloads, past the sixteen pieces it was once held to, keeps each as
    /// a piece of its own, a share of its block, its table doubled as it grows rather than grown a
    /// piece at a time; a write after them opens a piece of its own and copies none of theirs. An
    /// append whose table needs a block where there is none is refused with pico's out of memory,
    /// the writer as it was. Turned red by a limit of pieces, a table grown short of twice its
    /// pieces, or a refused append that keeps a piece.
    #[test]
    fn forty_appends_are_forty_pieces_and_a_write_after_them_opens_its_own() {
        let parts: Vec<ByteBuf> = (0..40usize)
            .map(|k| ByteBuf::copy_of(&[u8::try_from(k).expect("a byte")]).expect("room"))
            .collect();
        let mut writer = ChainWriter::new();
        let (mut tables, mut table) = (0usize, None);
        for part in &parts {
            let share = part.try_clone().expect("a share takes no room");
            writer.append(share).expect("room");
            let now = writer.table().map(|t| t.contents());
            if now != table {
                tables += 1;
                table = now;
            }
        }
        assert_eq!(writer.pieces(), 40);
        assert!(
            tables <= 7,
            "a table doubled each time it grew: {tables} tables"
        );
        for (k, part) in parts.iter().enumerate() {
            assert_eq!(
                writer.piece(k).map(<[u8]>::as_ptr),
                Some(start_of(part)),
                "piece {k} shared"
            );
        }
        let (extent, room, before) = (writer.extent, writer.room, bytes_of(&writer));
        let mut many = ChainWriter::new();
        for part in &parts {
            let share = part.try_clone().expect("a share takes no room");
            many.append(share).expect("room");
        }
        let many = many.finish();
        assert_eq!(
            blocks_refused(|| writer.append(many)),
            Err(NoRoom),
            "no block for a table of eighty pieces"
        );
        assert_eq!(NoRoom.code(), crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY);
        assert_eq!(
            (
                writer.extent,
                writer.room,
                writer.pieces(),
                bytes_of(&writer)
            ),
            (extent, room, 40, before)
        );
        assert_eq!(parts[0].holders(), 2, "the refused payload let go");
        writer.write_all(b"w").expect("room");
        assert_eq!(writer.pieces(), 41);
        assert_eq!(writer.piece(40), Some(&b"w"[..]));
        for (k, part) in parts.iter().enumerate() {
            assert_eq!(
                writer.piece(k).map(<[u8]>::as_ptr),
                Some(start_of(part)),
                "piece {k} not copied"
            );
        }
    }

    /// An append of a chain another holder reads, refused for a piece it cannot copy after it has
    /// shared the pieces before it, lets those shares go and leaves the writer as it was: its length, its room, its pieces and
    /// its bytes, and the shared piece's block held by its payload alone again. Turned red by a
    /// refusal that keeps a share it wrote, or one that lets a piece of the writer's own go.
    #[test]
    fn an_append_refused_halfway_lets_its_shares_go() {
        let mut writer = ChainWriter::new();
        writer.write_all(b"ab").expect("room");
        writer.write_all(b"c").expect("room");
        writer.chain.own_table(4).expect("room");
        let (extent, room, pieces, before) = (
            writer.extent,
            writer.room,
            writer.pieces(),
            bytes_of(&writer),
        );
        let mut chain = ByteBuf::copy_of(b"de").expect("room");
        let table = chain.own_table(2).expect("room");
        // SAFETY: the chain's table, of this one holder, has room for a second piece; the lent
        // bytes are static.
        unsafe {
            table.pieces_at().add(1).write(ByteBuf::lent(b"fg"));
            table.count_word().write(2);
        }
        chain.extent = 4 | MARKED;
        let first = |chain: &ByteBuf| chain.piece_bufs().first().map_or(0, ByteBuf::holders);
        assert_eq!(
            first(&chain),
            1,
            "CONTROL: the first piece held by the chain alone"
        );
        let held = chain.try_clone().expect("a share takes no room");
        assert_eq!(
            blocks_refused(|| writer.append(chain)),
            Err(NoRoom),
            "no block for the lent piece's copy"
        );
        assert_eq!(
            (
                writer.extent,
                writer.room,
                writer.pieces(),
                bytes_of(&writer)
            ),
            (extent, room, pieces, before)
        );
        assert_eq!(first(&held), 1, "the share let go");
        drop(held);
        writer.write_all(b"d").expect("room");
        assert_eq!(walk(writer.finish()), [b"ab".to_vec(), b"cd".to_vec()]);
    }

    /// A clone of a chain shares its table, and with it its pieces, and asks the heap for nothing.
    /// Turned red by a clone that copies the table or the pieces.
    #[test]
    fn a_clone_of_a_chain_shares_its_table_and_asks_the_heap_for_nothing() {
        let mut writer = ChainWriter::of(ByteBuf::copy_of(b"x").expect("room"));
        writer
            .append(ByteBuf::copy_of(b"ab").expect("room"))
            .expect("room");
        let clone =
            crate::test_heap::refused(|| writer.try_clone()).expect("a share takes no room");
        assert_eq!(writer.holders(), 2);
        assert_eq!(clone.pieces(), 2);
        assert_eq!(clone.piece(0), Some(&b"x"[..]));
        assert_eq!(clone.piece(1), Some(&b"ab"[..]));
        assert_eq!(clone.piece(2), None);
        assert_eq!(
            clone.piece(0).map(<[u8]>::as_ptr),
            writer.piece(0).map(<[u8]>::as_ptr)
        );
    }

    /// Appends past the room of a table move its pieces into a larger one, every piece kept in
    /// order. Turned red by a growth that loses or reorders a piece, or lets one go.
    #[test]
    fn appends_keep_every_piece_as_the_table_grows() {
        let mut writer = ChainWriter::new();
        let mut whole = Vec::new();
        let parts: Vec<Vec<u8>> = (0..40usize)
            .map(|k| vec![u8::try_from(k % 251).expect("a byte"); k % 5 + 1])
            .collect();
        for part in &parts {
            writer
                .append(ByteBuf::copy_of(part).expect("room"))
                .expect("room");
            whole.extend_from_slice(part);
        }
        assert_eq!(writer.pieces(), 40);
        assert_eq!(bytes_of(&writer), whole);
        for (k, part) in parts.iter().enumerate() {
            assert_eq!(writer.piece(k), Some(&part[..]), "piece {k}");
        }
        assert_eq!(writer.piece(40), None);
    }

    /// One reading reads a chain for each reader: a piece by its index and none past the last,
    /// bytes copied from a start at a piece's end, and bytes found where they lie when one piece
    /// holds them and joined when they cross pieces. Turned red by a reading that counts a start at
    /// a piece's end in that piece, or finds bytes in a piece that holds only part of them.
    #[test]
    fn one_reading_reads_each_readers_bytes_at_the_pieces_edges() {
        let mut writer = ChainWriter::new();
        for part in [&b"ab"[..], b"cde", b"f"] {
            writer
                .append(ByteBuf::copy_of(part).expect("room"))
                .expect("room");
        }
        let chain = writer.finish();
        assert_eq!(
            (chain.piece(0), chain.piece(2), chain.piece(3)),
            (Some(&b"ab"[..]), Some(&b"f"[..]), None)
        );
        let mut out = [0u8; 4];
        // SAFETY: `out` has room for four bytes, apart from the chain's.
        let copied = unsafe { chain.copy_to(2, out.as_mut_ptr(), 4) };
        assert_eq!(
            (copied, &out[..]),
            (4, &b"cdef"[..]),
            "a start at a piece's end"
        );
        // SAFETY: a copy of no byte writes none.
        assert_eq!(unsafe { chain.copy_to(0, core::ptr::null_mut(), 0) }, 0);
        match chain.joined(2, 3).expect("room") {
            Joined::Lies(bytes) => assert_eq!(bytes, b"cde"),
            Joined::Copied(_) => panic!("cde lies in one piece"),
        }
        match chain.joined(3, 3).expect("room") {
            Joined::Copied(copy) => assert_eq!(copy.as_slice(), b"def"),
            Joined::Lies(_) => panic!("def crosses two pieces"),
        }
    }

    /// A copy out of a chain reads across its pieces from any offset, as many bytes as asked and
    /// no more than there are; a run in one piece is joined where it lies, and one across two is
    /// joined into a block of its own. Turned red by a copy that restarts a piece at its start, or
    /// a join that copies what lies in one piece.
    #[test]
    fn a_chain_is_read_across_its_pieces() {
        let mut chain = ChainWriter::of(ByteBuf::copy_of(b"abc").expect("room"));
        chain
            .append(ByteBuf::copy_of(b"defg").expect("room"))
            .expect("room");
        let mut out = [0u8; 8];
        // SAFETY: `out` holds as many bytes as each copy is given.
        let copied = unsafe { chain.copy_to(2, out.as_mut_ptr(), 4) };
        assert_eq!((copied, &out[..4]), (4, &b"cdef"[..]));
        // SAFETY: as above.
        let tail = unsafe { chain.copy_to(5, out.as_mut_ptr(), 8) };
        assert_eq!((tail, &out[..2]), (2, &b"fg"[..]), "no more than there are");
        // SAFETY: as above.
        assert_eq!(unsafe { chain.copy_to(9, out.as_mut_ptr(), 8) }, 0);
        let within = chain.joined(4, 2).expect("room");
        assert!(matches!(within, Joined::Lies(_)), "it lies in one piece");
        assert_eq!(&*within, b"ef");
        let across = chain.joined(1, 4).expect("room");
        assert!(matches!(across, Joined::Copied(_)), "it lies across two");
        assert_eq!(&*across, b"bcde");
        assert_eq!(&*chain.joined(7, 0).expect("room"), b"");
        assert_eq!(chain.copied().expect("room").as_slice(), b"abcdefg");
    }

    /// The bytes of `buf`, over its pieces.
    fn bytes_of(buf: &ByteBuf) -> Vec<u8> {
        let mut out = vec![0u8; buf.len()];
        // SAFETY: `out` holds the payload's length of bytes.
        let copied = unsafe { buf.copy_to(0, out.as_mut_ptr(), out.len()) };
        assert_eq!(copied, buf.len());
        out
    }

    /// The slices a program reads of `buf` through the slice iterator, after which the iterator
    /// stays at its end.
    fn walk(buf: ByteBuf) -> Vec<Vec<u8>> {
        let mut owned = z_owned_bytes_t::null_value();
        let mut seen = Vec::new();
        // SAFETY: a value this test owns, dropped once; each view is copied while it lives.
        unsafe {
            assert_eq!(store_bytes(&mut owned, Ok(buf)), Z_OK);
            let mut iter = z_bytes_get_slice_iterator(z_bytes_loan(&owned));
            let mut view = z_view_slice_t {
                _start: core::ptr::null(),
                _len: 0,
                _pad: [0; 2],
            };
            while z_bytes_slice_iterator_next(&mut iter, &mut view) {
                seen.push(core::slice::from_raw_parts(view._start, view._len).to_vec());
            }
            assert!(
                !z_bytes_slice_iterator_next(&mut iter, &mut view),
                "the iterator stays at its end"
            );
            z_bytes_drop(z_bytes_move(&mut owned));
        }
        seen
    }

    /// Through the exports, the slice iterator walks each piece a writer's appends left, in order,
    /// and stays at its end; a payload of one piece is walked as its one and an empty one as none.
    /// Turned red by a piece read past the count of them.
    #[test]
    fn the_slice_iterator_walks_each_piece_and_stays_at_its_end() {
        let mut writer = ChainWriter::of(ByteBuf::copy_of(b"abc").expect("room"));
        let parts: [&[u8]; 2] = [b"de", b"f"];
        for part in parts {
            writer
                .append(ByteBuf::copy_of(part).expect("room"))
                .expect("room");
        }
        assert_eq!(
            walk(writer.finish()),
            [b"abc".to_vec(), b"de".to_vec(), b"f".to_vec()]
        );
        assert_eq!(
            walk(ByteBuf::copy_of(b"whole").expect("room")),
            [b"whole".to_vec()]
        );
        assert!(walk(ByteBuf::new()).is_empty());
    }

    /// The caller's buffer a writer was handed whole is released once, when the payload the writer
    /// hands on is dropped, and not as its table is let go: a share of it is the payload's. Turned
    /// red by a writer that moves the piece out and lets it go with its table as well, or that
    /// keeps a share of it (`ChainWriter::finish`).
    #[test]
    fn a_table_of_one_piece_lets_its_piece_go_once() {
        let released = AtomicUsize::new(0);
        let bytes = *b"piece";
        let release = Release::new(
            Some(count_release),
            bytes.as_ptr().cast_mut().cast(),
            core::ptr::from_ref(&released).cast_mut().cast(),
        );
        // SAFETY: `bytes` and the count outlive every holder of the payload, dropped below.
        let given = unsafe { ByteBuf::aliased(bytes.as_ptr(), bytes.len(), release) };
        let given = given.expect("room");
        let mut writer = ChainWriter::of(given);
        writer.chain.own_table(1).expect("room");
        let made = writer.finish();
        assert_eq!(made.as_slice().as_ptr(), bytes.as_ptr(), "not copied");
        assert_eq!(released.load(Ordering::SeqCst), 0, "held by the payload");
        drop(made);
        assert_eq!(released.load(Ordering::SeqCst), 1, "let go once");
    }

    /// A writer whose table holds one piece, as a write cut back to its first piece leaves it, and
    /// one handed a payload whole, with no table, each hand on that piece and no table, not copied, and
    /// every door reads it as the piece: the slice, the text, the clone, the iterator, the
    /// contiguous view and a reader of one slice. Turned red by a writer that hands on its table
    /// (`ChainWriter::finish`), which a reader of one slice reads as a chain, or by a copy.
    #[test]
    fn a_table_of_one_piece_is_read_as_its_piece_by_every_door() {
        fn finished(writer: ChainWriter) -> ByteBuf {
            assert!(writer.chain.table().is_some(), "CONTROL: a table");
            assert_eq!(writer.pieces(), 1, "CONTROL: of one piece");
            let at = writer.piece(0).expect("one piece").as_ptr();
            let made = writer.finish();
            assert!(made.table().is_none(), "the piece and no table");
            assert_eq!(made.holders(), 1, "the table's share let go");
            assert_eq!(made.as_slice().as_ptr(), at, "not copied");
            made
        }
        let appended = || {
            let mut writer = ChainWriter::new();
            writer
                .append(ByteBuf::copy_of(b"piece").expect("room"))
                .expect("room");
            assert!(writer.chain.table().is_none(), "CONTROL: no table");
            writer.finish()
        };
        let cut_back = || {
            let mut writer = ChainWriter::new();
            writer.write_all(b"piece").expect("room");
            writer.write_all(b"more").expect("room");
            assert_eq!(writer.pieces(), 2, "CONTROL: a piece past the first");
            writer.cut_back(5, 0);
            finished(writer)
        };
        for made in [appended, cut_back] as [fn() -> ByteBuf; 2] {
            assert_eq!(walk(made()), [b"piece".to_vec()]);
            assert_eq!(made().as_slice(), b"piece");
            // SAFETY: values this test owns, each dropped once, and views read while they live.
            unsafe {
                let mut owned = z_owned_bytes_t::null_value();
                assert_eq!(store_bytes(&mut owned, Ok(made())), Z_OK);
                let loaned = z_bytes_loan(&owned);

                let mut slice: z_owned_slice_t = core::mem::zeroed();
                assert_eq!(z_bytes_to_slice(loaned, &mut slice), Z_OK);
                let lent = z_slice_loan(&slice);
                assert_eq!(
                    core::slice::from_raw_parts(z_slice_data(lent), z_slice_len(lent)),
                    b"piece"
                );
                z_slice_drop(z_slice_move(&mut slice));

                let mut text: z_owned_string_t = core::mem::zeroed();
                assert_eq!(z_bytes_to_string(loaned, &mut text), Z_OK);
                let lent = z_string_loan(&text);
                assert_eq!(
                    core::slice::from_raw_parts(
                        z_string_data(lent).cast::<u8>(),
                        z_string_len(lent)
                    ),
                    b"piece"
                );
                z_string_drop(z_string_move(&mut text));

                let mut clone = z_owned_bytes_t::null_value();
                assert_eq!(z_bytes_clone(&mut clone, loaned), Z_OK);
                assert_eq!(
                    bytes_of(bytes_ref(z_bytes_loan(&clone)).expect("a payload")),
                    b"piece"
                );
                z_bytes_drop(z_bytes_move(&mut clone));

                #[cfg(feature = "unstable-api")]
                {
                    let mut view = z_view_slice_t {
                        _start: core::ptr::null(),
                        _len: 0,
                        _pad: [0; 2],
                    };
                    assert_eq!(z_bytes_get_contiguous_view(loaned, &mut view), Z_OK);
                    assert_eq!(
                        core::slice::from_raw_parts(view._start, view._len),
                        b"piece"
                    );
                }
                z_bytes_drop(z_bytes_move(&mut owned));
            }
        }
    }

    /// The contiguous view answers a payload of one piece where it lies and an empty one with an
    /// empty view, and refuses a chain, as zenoh-pico refuses a payload of more than one slice, with
    /// the view emptied. Turned red by a view of a chain's first piece, or one the refusal left as
    /// it was.
    #[cfg(feature = "unstable-api")]
    #[test]
    fn the_contiguous_view_refuses_a_chain() {
        let mut chain = ChainWriter::of(ByteBuf::copy_of(b"ab").expect("room"));
        chain
            .append(ByteBuf::copy_of(b"cd").expect("room"))
            .expect("room");
        let mark = b"x";
        // SAFETY: values this test owns, each dropped once; the view does not outlive its payload.
        unsafe {
            for (buf, answer, len) in [
                (chain.finish(), crate::result::Z_EINVAL, 0),
                (ByteBuf::copy_of(b"one").expect("room"), Z_OK, 3),
                (ByteBuf::new(), Z_OK, 0),
            ] {
                let mut owned = z_owned_bytes_t::null_value();
                assert_eq!(store_bytes(&mut owned, Ok(buf)), Z_OK);
                let mut view = z_view_slice_t {
                    _start: mark.as_ptr(),
                    _len: 7,
                    _pad: [0; 2],
                };
                let rc = z_bytes_get_contiguous_view(z_bytes_loan(&owned), &mut view);
                assert_eq!((rc, view._len), (answer, len));
                assert_eq!(view._start.is_null(), len == 0);
                z_bytes_drop(z_bytes_move(&mut owned));
            }
        }
    }

    /// An empty payload's contiguous view starts at null, as zenoh-pico empties the view of a
    /// payload of no slice, for a payload made empty and for a null one; the CONTROL, a payload of
    /// one piece, is viewed where it lies. Turned red by the view handed the empty slice's dangling
    /// start (`bytes.as_ptr()` of no bytes).
    #[cfg(feature = "unstable-api")]
    #[test]
    fn an_empty_payloads_contiguous_view_starts_at_null() {
        let mark = b"x";
        // SAFETY: values this test owns, each dropped once; the view does not outlive its payload.
        unsafe {
            for (buf, len) in [
                (ByteBuf::copy_of(b"one").expect("room"), 3),
                (ByteBuf::new(), 0),
            ] {
                let mut owned = z_owned_bytes_t::null_value();
                assert_eq!(store_bytes(&mut owned, Ok(buf)), Z_OK);
                let mut view = z_view_slice_t {
                    _start: mark.as_ptr(),
                    _len: 7,
                    _pad: [0; 2],
                };
                assert_eq!(
                    z_bytes_get_contiguous_view(z_bytes_loan(&owned), &mut view),
                    Z_OK
                );
                assert_eq!(view._len, len);
                assert_eq!(
                    view._start.is_null(),
                    len == 0,
                    "CONTROL: one piece is viewed"
                );
                z_bytes_drop(z_bytes_move(&mut owned));
            }
            let null = z_owned_bytes_t::null_value();
            let mut view = z_view_slice_t {
                _start: mark.as_ptr(),
                _len: 7,
                _pad: [0; 2],
            };
            assert_eq!(
                z_bytes_get_contiguous_view(z_bytes_loan(&null), &mut view),
                Z_OK
            );
            assert_eq!(
                (view._start, view._len),
                (core::ptr::null(), 0),
                "a null payload"
            );
        }
    }

    /// A contiguous view refused for a payload of more than one slice is emptied: a chain is refused
    /// with `Z_EINVAL`, and the view the caller had starts nowhere. Turned red by the view emptied
    /// only for a payload it can view (`z_view_slice_empty` past `flat`).
    #[cfg(feature = "unstable-api")]
    #[test]
    fn a_contiguous_view_refused_for_a_chain_is_emptied() {
        let mark = b"x";
        let mut chain = ChainWriter::of(ByteBuf::copy_of(b"ab").expect("room"));
        chain
            .append(ByteBuf::copy_of(b"cd").expect("room"))
            .expect("room");
        // SAFETY: values this test owns, each dropped once.
        unsafe {
            let mut owned = z_owned_bytes_t::null_value();
            assert_eq!(store_bytes(&mut owned, Ok(chain.finish())), Z_OK);
            let mut view = z_view_slice_t {
                _start: mark.as_ptr(),
                _len: 7,
                _pad: [0; 2],
            };
            assert_eq!(
                z_bytes_get_contiguous_view(z_bytes_loan(&owned), &mut view),
                crate::result::Z_EINVAL
            );
            assert_eq!((view._start, view._len), (core::ptr::null(), 0), "a chain");
            z_bytes_drop(z_bytes_move(&mut owned));
        }
    }

    /// A contiguous view refused for a null payload pointer is emptied, so a caller that reads the
    /// view after the refusal reads no bytes where its view held a stale or unwritten slice; the
    /// CONTROL is the refusal itself, `Z_ERR_NULL`. Turned red by the view left as the caller had
    /// it on that refusal (no `z_view_slice_empty` before the `Z_ERR_NULL`).
    #[cfg(feature = "unstable-api")]
    #[test]
    fn a_contiguous_view_refused_for_a_null_payload_is_emptied() {
        let mark = b"x";
        let mut view = z_view_slice_t {
            _start: mark.as_ptr(),
            _len: 7,
            _pad: [5; 2],
        };
        // SAFETY: a view of this frame, and a null payload pointer, which the door refuses.
        let answer = unsafe { z_bytes_get_contiguous_view(core::ptr::null(), &mut view) };
        assert_eq!(answer, Z_ERR_NULL, "CONTROL: a null payload is refused");
        assert_eq!(
            (view._start, view._len, view._pad),
            (core::ptr::null(), 0, [0; 2]),
            "the refused view is emptied"
        );
    }

    /// A null payload, one never made or moved from, reads as an empty one to every door that only
    /// reads it, as zenoh-pico's null payload is one of no slice: its view is empty, and its slice,
    /// string and clone are made empty. A null pointer is refused by each, which zenoh-pico reads
    /// unchecked. The CONTROL is a payload of one piece, read where it lies. Turned red by a door
    /// that refuses a null value with `Z_ERR_NULL` (`bytes_read` reading it as `bytes_ref` does).
    #[test]
    fn a_null_payload_reads_as_an_empty_one() {
        // SAFETY: values this test owns, each dropped once; nothing outlives its payload.
        unsafe {
            let mut one = z_owned_bytes_t::null_value();
            assert_eq!(z_bytes_copy_from_buf(&mut one, b"one".as_ptr(), 3), Z_OK);
            let null = z_owned_bytes_t::null_value();
            for (owned, len) in [(&one, 3), (&null, 0)] {
                let loaned = z_bytes_loan(owned);
                #[cfg(feature = "unstable-api")]
                {
                    let mut view = z_view_slice_t {
                        _start: core::ptr::null(),
                        _len: 7,
                        _pad: [0; 2],
                    };
                    assert_eq!(z_bytes_get_contiguous_view(loaned, &mut view), Z_OK);
                    assert_eq!(view._len, len, "the view");
                }
                let mut slice = z_owned_slice_t::null_value();
                assert_eq!(z_bytes_to_slice(loaned, &mut slice), Z_OK);
                assert_eq!(z_slice_len(z_slice_loan(&slice)), len, "the slice");
                z_slice_drop(z_slice_move(&mut slice));
                let mut string = z_owned_string_t::null_value();
                assert_eq!(z_bytes_to_string(loaned, &mut string), Z_OK);
                assert_eq!(z_string_len(z_string_loan(&string)), len, "the string");
                z_string_drop(z_string_move(&mut string));
                let mut clone = z_owned_bytes_t::null_value();
                assert_eq!(z_bytes_clone(&mut clone, loaned), Z_OK);
                assert_eq!(z_bytes_len(z_bytes_loan(&clone)), len, "the clone");
                z_bytes_drop(z_bytes_move(&mut clone));
            }
            #[cfg(feature = "unstable-api")]
            {
                let mut view = z_view_slice_t {
                    _start: core::ptr::null(),
                    _len: 7,
                    _pad: [0; 2],
                };
                assert_eq!(
                    z_bytes_get_contiguous_view(core::ptr::null(), &mut view),
                    Z_ERR_NULL
                );
            }
            let mut slice = z_owned_slice_t::null_value();
            assert_eq!(z_bytes_to_slice(core::ptr::null(), &mut slice), Z_ERR_NULL);
            let mut string = z_owned_string_t::null_value();
            assert_eq!(
                z_bytes_to_string(core::ptr::null(), &mut string),
                Z_ERR_NULL
            );
            let mut clone = z_owned_bytes_t::null_value();
            assert_eq!(z_bytes_clone(&mut clone, core::ptr::null()), Z_ERR_NULL);
            z_bytes_drop(z_bytes_move(&mut one));
        }
    }

    /// A copy of a range holds the same bytes whether the payload is one piece or a chain the range
    /// crosses: from the range's start, as many as there are, none past the end or for no length,
    /// and a string's NUL after them, which its length leaves out. Turned red by a copy of one
    /// piece that starts at the piece and not at the range, or that takes the piece's length for
    /// the range's (`copy_range`).
    #[test]
    fn a_range_of_one_piece_and_of_a_chain_is_copied_alike() {
        let one = ByteBuf::copy_of(b"abcdef").expect("room");
        let mut writer = ChainWriter::of(ByteBuf::copy_of(b"ab").expect("room"));
        writer
            .append(ByteBuf::copy_of(b"cdef").expect("room"))
            .expect("room");
        let chain = writer.finish();
        assert_eq!((one.pieces(), chain.pieces()), (1, 2), "CONTROL");
        for (at, len, want) in [
            (0, 6, &b"abcdef"[..]),
            (1, 3, b"bcd"),
            (2, 2, b"cd"),
            (4, 9, b"ef"),
            (6, 1, b""),
            (9, 1, b""),
            (3, 0, b""),
        ] {
            for (buf, terminated) in [(&one, false), (&one, true), (&chain, false), (&chain, true)]
            {
                let made = buf.copy_range(at, len, terminated).expect("room");
                let of = (at, len, buf.pieces(), terminated);
                assert_eq!(made.as_slice(), want, "{of:?}");
                if terminated {
                    // SAFETY: the copy laid a terminator after its bytes, in its own room or the
                    // library's static, and `made` lives past the read.
                    let nul = unsafe { *made.start.as_ptr().add(want.len()) };
                    assert_eq!(nul, 0, "{of:?}");
                }
            }
        }
        assert_eq!(
            one.as_slice(),
            b"abcdef",
            "the payload copied is left as it was"
        );
    }

    /// A string made of a chain holds the chain's bytes in one piece of a block of its own and a
    /// NUL after them, and an empty payload's string is a C string of no bytes. Turned red by a
    /// string that keeps the chain's table, or whose room counts no terminator (`copy_range`
    /// writing none where `terminated`).
    #[test]
    fn a_string_of_a_chain_is_its_bytes_and_a_nul() {
        let mut chain = ChainWriter::of(ByteBuf::copy_of(b"ab").expect("room"));
        chain
            .append(ByteBuf::copy_of(b"cd").expect("room"))
            .expect("room");
        // SAFETY: values this test owns, each dropped once; the string's data is read while it
        // lives, its length and the terminator after it.
        unsafe {
            for (buf, text) in [
                (chain.finish(), &b"abcd\0"[..]),
                (ByteBuf::new(), &b"\0"[..]),
            ] {
                let mut owned = z_owned_bytes_t::null_value();
                assert_eq!(store_bytes(&mut owned, Ok(buf)), Z_OK);
                let mut string = z_owned_string_t::null_value();
                assert_eq!(z_bytes_to_string(z_bytes_loan(&owned), &mut string), Z_OK);
                let data = z_string_data(z_string_loan(&string)).cast::<u8>();
                let len = z_string_len(z_string_loan(&string));
                assert_eq!(core::slice::from_raw_parts(data, len + 1), text);
                z_string_drop(z_string_move(&mut string));
                z_bytes_drop(z_bytes_move(&mut owned));
            }
        }
    }

    /// A slice made of a chain holds its bytes joined in a block of its own, and a payload made
    /// over that slice reads them as one piece. Turned red by a slice that keeps the chain's table
    /// as its bytes.
    #[test]
    fn a_slice_of_a_chain_holds_its_bytes_joined() {
        let mut writer = ChainWriter::of(ByteBuf::copy_of(b"x").expect("room"));
        writer
            .append(ByteBuf::copy_of(b"ab").expect("room"))
            .expect("room");
        let slice = writer.finish().kept().expect("room");
        assert_eq!(slice.as_slice(), b"xab");
        assert_eq!((slice.pieces(), slice.extent), (1, 3));
    }

    /// An owned payload lies in the words of its value: a clone shares the block with no place of
    /// its own, a take and a take from a loan move the words and leave the source null, and each
    /// drop lets go of one share. Turned red by a payload placed apart from its value.
    #[test]
    fn an_owned_payload_lies_in_the_words_of_its_value() {
        // SAFETY: each pointer handed over points at a live value of its type, which outlives the
        // call, and each owned value is dropped once.
        unsafe {
            let mut owned = z_owned_bytes_t::null_value();
            assert_eq!(z_bytes_copy_from_buf(&mut owned, b"abc".as_ptr(), 3), Z_OK);
            let payload = bytes_ref(z_bytes_loan(&owned)).expect("a payload");
            assert_eq!(
                core::ptr::from_ref(payload) as usize,
                core::ptr::from_ref(&owned) as usize,
                "the payload is the value's own words"
            );
            assert!(owned._pad[2].is_null(), "an owned payload is no borrow");
            let start = start_of(payload);

            let mut clone = z_owned_bytes_t::null_value();
            let cloned =
                crate::test_heap::refused(|| z_bytes_clone(&mut clone, z_bytes_loan(&owned)));
            assert_eq!(cloned, Z_OK, "a clone takes no place");
            let shared = bytes_ref(z_bytes_loan(&clone)).expect("a clone");
            assert_eq!(start_of(shared), start);
            assert_eq!(shared.holders(), 2);

            let mut taken = z_owned_bytes_t::null_value();
            z_bytes_take(&mut taken, z_bytes_move(&mut clone));
            assert!(!z_internal_bytes_check(&clone), "the source is spent");
            let mut adopted = z_owned_bytes_t::null_value();
            assert_eq!(
                z_bytes_take_from_loaned(&mut adopted, z_bytes_loan_mut(&mut taken)),
                Z_OK
            );
            assert!(
                !z_internal_bytes_check(&taken),
                "the loaned source is spent"
            );
            let adopted_payload = bytes_ref(z_bytes_loan(&adopted)).expect("adopted");
            assert_eq!(start_of(adopted_payload), start);
            assert_eq!(adopted_payload.as_slice(), b"abc");

            z_bytes_drop(z_bytes_move(&mut adopted));
            assert!(!z_internal_bytes_check(&adopted));
            assert_eq!(
                bytes_ref(z_bytes_loan(&owned))
                    .expect("a payload")
                    .holders(),
                1,
                "the clone's share let go of"
            );
            z_bytes_drop(z_bytes_move(&mut taken));
            z_bytes_drop(z_bytes_move(&mut owned));
            assert!(!z_internal_bytes_check(&owned));
        }
    }

    /// A block whose holders are past half the address space is not shared again: the share is
    /// refused and the count left as it was, where `Arc` would abort the process.
    #[test]
    fn a_block_shared_past_any_count_is_refused() {
        let block = Block::copy_of_parts(&[b"held"], false).expect("room");
        let past = isize::MAX as usize + 1;
        block.head().refs.store(past, Ordering::Relaxed);
        assert!(block.share().is_none());
        assert_eq!(block.head().refs.load(Ordering::Relaxed), past);
        block.head().refs.store(1, Ordering::Relaxed);
        let shared = block.share().expect("a second holder");
        assert_eq!(block.head().refs.load(Ordering::Relaxed), 2);
        drop(shared);
        assert_eq!(block.head().refs.load(Ordering::Relaxed), 1);
    }

    /// A slice and a string moved into a payload through their doors share their block: the
    /// payload's bytes are where the state held them, a string's terminator left out.
    #[test]
    fn a_moved_slice_and_string_share_their_block_with_the_payload() {
        // SAFETY: each pointer handed over points at a live value of its type, which outlives
        // the call, and each owned value is dropped once.
        unsafe {
            let mut slice = z_owned_slice_t::null_value();
            assert_eq!(
                z_slice_copy_from_buf(&mut slice, b"slice".as_ptr(), 5),
                Z_OK
            );
            let start = (*z_slice_loan(&slice))._start;
            let mut bytes = z_owned_bytes_t::null_value();
            assert_eq!(
                z_bytes_from_slice(&mut bytes, z_slice_move(&mut slice)),
                Z_OK
            );
            assert!(slice.handle.is_null(), "the slice is spent");
            let payload = bytes_ref(z_bytes_loan(&bytes)).expect("a payload");
            assert_eq!(payload.as_slice(), b"slice");
            assert_eq!(start_of(payload), start);
            z_bytes_drop(z_bytes_move(&mut bytes));

            let mut string = z_owned_string_t::null_value();
            assert_eq!(z_string_copy_from_str(&mut string, c"text".as_ptr()), Z_OK);
            let start = (*z_string_loan(&string))._start;
            assert_eq!(
                z_bytes_from_string(&mut bytes, z_string_move(&mut string)),
                Z_OK
            );
            assert!(string.handle.is_null(), "the string is spent");
            let payload = bytes_ref(z_bytes_loan(&bytes)).expect("a payload");
            assert_eq!(payload.as_slice(), b"text");
            assert_eq!(start_of(payload), start);
            z_bytes_drop(z_bytes_move(&mut bytes));
        }
    }

    /// A payload copied from a loaned string holds the string's bytes in a block of its own, its
    /// terminator left out, and a null string or a null destination is refused. Turned red by a copy
    /// that counts the terminator or shares the string's block.
    #[test]
    fn a_payload_copied_from_a_string_holds_its_bytes_without_the_terminator() {
        // SAFETY: each pointer handed over points at a live value of its type, which outlives
        // the call, and each owned value is dropped once.
        unsafe {
            let mut string = z_owned_string_t::null_value();
            assert_eq!(z_string_copy_from_str(&mut string, c"text".as_ptr()), Z_OK);
            let mut bytes = z_owned_bytes_t::null_value();
            assert_eq!(
                z_bytes_copy_from_string(&mut bytes, z_string_loan(&string)),
                Z_OK
            );
            let payload = bytes_ref(z_bytes_loan(&bytes)).expect("a payload");
            assert_eq!(payload.as_slice(), b"text");
            assert_ne!(
                start_of(payload),
                (*z_string_loan(&string))._start,
                "a copy"
            );
            z_bytes_drop(z_bytes_move(&mut bytes));
            assert_eq!(
                z_bytes_copy_from_string(&mut bytes, core::ptr::null()),
                Z_ERR_NULL
            );
            assert!(bytes.handle.is_null(), "left null");
            assert_eq!(
                z_bytes_copy_from_string(core::ptr::null_mut(), z_string_loan(&string)),
                Z_ERR_NULL
            );
            z_string_drop(z_string_move(&mut string));
        }
    }

    /// A string's bytes are followed by a terminator its payload does not count, however many parts
    /// it is made of; an empty string holds no block and starts at a terminator. Turned red by
    /// `ByteBuf::text_of` or `Block::copy_of_parts` leaving the terminator out or counting it.
    #[test]
    fn a_strings_terminator_lies_past_its_payload() {
        let text = ByteBuf::text_of(&[b"te", b"", b"xt"]).expect("room");
        // SAFETY: the string's block holds its four bytes and the terminator after them.
        assert_eq!(unsafe { lent_bytes(start_of(&text), 5) }, b"text\0");
        assert_eq!((text.as_slice(), text.pieces()), (&b"text"[..], 1));
        let empty = ByteBuf::text_of(&[b"", b""]).expect("no room is asked for");
        assert!(empty.block.is_none());
        assert_eq!(empty.extent, 0);
        // SAFETY: an empty string's start is a terminator of the library's.
        assert_eq!(unsafe { *empty.start.as_ptr() }, 0);
        let slice = ByteBuf::copy_of_parts(&[b"te", b"xt"]).expect("room");
        assert_eq!(slice.as_slice(), b"text");
    }

    /// An owned slice is a payload of one piece in its own words: its loan is the value itself, a
    /// take moves the words, and a payload made of it takes its block over with no other holder.
    /// A take from its own loan empties the view while the block stays held, so the value checks
    /// as null and lends an empty view, a payload made of it is empty, and its drop lets the block
    /// go. CONTROL: a null slice makes no payload. Turned red by `run_loan`
    /// reading another place, by `take_run` sharing the block or reading an emptied view, or by
    /// `release_run` not reading the block word.
    #[test]
    fn a_slice_lies_in_the_words_of_its_value() {
        // SAFETY: each pointer handed over points at a live value of its type, which outlives the
        // call, and each owned value is dropped once.
        unsafe {
            let mut slice = z_owned_slice_t::null_value();
            assert_eq!(z_slice_copy_from_buf(&mut slice, b"abc".as_ptr(), 3), Z_OK);
            let at: *const z_owned_slice_t = &slice;
            assert_eq!(z_slice_loan(&slice), at.cast::<z_loaned_slice_t>());
            let held = &*at.cast::<ByteBuf>();
            assert_eq!((held.as_slice(), held.holders()), (&b"abc"[..], 1));
            let mut taken = z_owned_slice_t::null_value();
            z_slice_take(&mut taken, z_slice_move(&mut slice));
            assert!(!z_internal_slice_check(&slice));
            assert_eq!(z_slice_len(z_slice_loan(&slice)), 0);
            let mut bytes = z_owned_bytes_t::null_value();
            assert_eq!(
                z_bytes_from_slice(&mut bytes, z_slice_move(&mut taken)),
                Z_OK
            );
            assert!(!z_internal_slice_check(&taken));
            let payload = bytes_ref(z_bytes_loan(&bytes)).expect("a payload");
            assert_eq!((payload.as_slice(), payload.holders()), (&b"abc"[..], 1));
            z_bytes_drop(z_bytes_move(&mut bytes));

            assert_eq!(z_slice_copy_from_buf(&mut slice, b"def".as_ptr(), 3), Z_OK);
            // Read again: the moves above took the slice whole, which ended what `at` reached.
            let block = (*core::ptr::from_ref(&slice).cast::<ByteBuf>())
                .block
                .as_ref()
                .and_then(Block::share)
                .expect("a share");
            let watch = ByteBuf::over(block, 0);
            assert_eq!(watch.holders(), 2);
            let mut copy = z_owned_slice_t::null_value();
            assert_eq!(
                z_slice_take_from_loaned(&mut copy, z_slice_loan_mut(&mut slice)),
                Z_OK
            );
            assert!(!z_internal_slice_check(&slice), "the view is emptied");
            let view = z_slice_loan(&slice);
            assert_eq!((view, (*view)._len), (at.cast::<z_loaned_slice_t>(), 0));
            assert_eq!(
                watch.holders(),
                2,
                "the emptied slice still holds its block"
            );
            assert_eq!(lent_bytes((*z_slice_loan(&copy))._start, 3), b"def");
            assert_eq!(
                z_bytes_from_slice(&mut bytes, z_slice_move(&mut slice)),
                Z_OK
            );
            assert_eq!(watch.holders(), 1, "the emptied slice let its block go");
            assert_eq!(bytes_ref(z_bytes_loan(&bytes)).map(ByteBuf::len), Some(0));
            z_bytes_drop(z_bytes_move(&mut bytes));
            assert_eq!(
                z_bytes_from_slice(&mut bytes, z_slice_move(&mut slice)),
                Z_ERR_NULL
            );
            assert!(!z_internal_bytes_check(&bytes));
            z_slice_drop(z_slice_move(&mut copy));
        }
    }

    /// A string whose view a take from its own loan emptied lets its block go with its drop.
    /// Turned red by a drop that reads the view to find the block.
    #[test]
    fn an_emptied_string_lets_its_block_go_with_its_drop() {
        // SAFETY: as `a_slice_lies_in_the_words_of_its_value`.
        unsafe {
            let mut string = z_owned_string_t::null_value();
            assert_eq!(z_string_copy_from_str(&mut string, c"text".as_ptr()), Z_OK);
            let at: *const z_owned_string_t = &string;
            let block = (*at.cast::<ByteBuf>())
                .block
                .as_ref()
                .and_then(Block::share)
                .expect("a share");
            let watch = ByteBuf::over(block, 0);
            let mut copy = z_owned_string_t::null_value();
            assert_eq!(
                z_string_take_from_loaned(&mut copy, z_string_loan_mut(&mut string)),
                Z_OK
            );
            assert_eq!(watch.holders(), 2);
            z_string_drop(z_string_move(&mut string));
            assert_eq!(watch.holders(), 1);
            assert!(!z_internal_string_check(&string));
            assert_eq!(z_string_len(z_string_loan(&string)), 0);
            assert_eq!(
                lent_bytes(z_string_data(z_string_loan(&copy)).cast(), 5),
                b"text\0"
            );
            z_string_drop(z_string_move(&mut copy));
        }
    }

    /// A slice and a string are one run behind either handle: a copy of a loaned view is a run of
    /// its own, a slice's unterminated and a string's terminated; a take empties the view it
    /// copied and a clone leaves it; an empty slice dangles where an empty string points at a
    /// terminator; a mutable loan is the shared loan's place. CONTROL: a null view is refused and
    /// leaves both the view and the destination as they were. Turned red by `copy_run` clearing
    /// on a clone or not on a take, by `copy_run` terminating a slice or not a string, or by
    /// `run_loan` reading another place than the run's view.
    #[test]
    fn a_slice_and_a_string_are_one_run_behind_either_handle() {
        let text = b"run";
        // SAFETY: each view points at `text` or at a run's own bytes, which outlive the reads, and
        // each owned value is dropped once.
        unsafe {
            let src = z_loaned_slice_t {
                _start: text.as_ptr(),
                _len: 3,
            };
            let mut slice = z_owned_slice_t::null_value();
            assert_eq!(z_slice_clone(&mut slice, &src), Z_OK);
            assert_eq!(src._len, 3, "a clone leaves its source");
            // The mutable loan first: it would end a shared loan taken before it.
            let view_mut = z_slice_loan_mut(&mut slice).cast_const();
            let view = z_slice_loan(&slice);
            assert_eq!(view, view_mut);
            assert_ne!((*view)._start, text.as_ptr(), "a clone copies");
            assert_eq!(lent_bytes((*view)._start, (*view)._len), b"run");
            let run = &*(&slice as *const z_owned_slice_t).cast::<ByteBuf>();
            assert_eq!(
                (run.extent, run.pieces()),
                (3, 1),
                "a slice is one piece of its bytes"
            );

            let mut lent = z_loaned_string_t {
                _start: text.as_ptr(),
                _len: 3,
            };
            let mut string = z_owned_string_t::null_value();
            assert_eq!(z_string_take_from_loaned(&mut string, &mut lent), Z_OK);
            assert!(
                lent._start.is_null() && lent._len == 0,
                "a take empties its source"
            );
            let string_view_mut = z_string_loan_mut(&mut string).cast_const();
            let string_view = z_string_loan(&string);
            assert_eq!(string_view, string_view_mut);
            assert_eq!(lent_bytes((*string_view)._start, 4), b"run\0");
            assert_eq!((*string_view)._len, 3);

            let mut empty_src = z_loaned_slice_t {
                _start: text.as_ptr(),
                _len: 0,
            };
            let mut empty_slice = z_owned_slice_t::null_value();
            assert_eq!(
                z_slice_take_from_loaned(&mut empty_slice, &mut empty_src),
                Z_OK
            );
            let empty_view = z_slice_loan(&empty_slice);
            assert_eq!(
                ((*empty_view)._start, (*empty_view)._len),
                (NonNull::<u8>::dangling().as_ptr().cast_const(), 0)
            );
            let mut empty_string = z_owned_string_t::null_value();
            z_string_empty(&mut empty_string);
            assert_eq!(*(*z_string_loan(&empty_string))._start, 0);

            let mut null_view = z_loaned_string_t {
                _start: core::ptr::null(),
                _len: 2,
            };
            let mut untouched = z_owned_string_t::null_value();
            assert_eq!(
                z_string_take_from_loaned(&mut untouched, &mut null_view),
                Z_ERR_NULL
            );
            assert_eq!(null_view._len, 2, "a refused take leaves its source");
            assert!(untouched.handle.is_null());
            assert!(z_slice_loan(core::ptr::null()).is_null());

            z_slice_drop(z_slice_move(&mut slice));
            z_slice_drop(z_slice_move(&mut empty_slice));
            z_string_drop(z_string_move(&mut string));
            z_string_drop(z_string_move(&mut empty_string));
        }
    }

    /// A slice, a string and a payload copied through their doors take a block of their own bytes
    /// from the payload arena, past the largest stated block as well as within it, and one past the
    /// arena's room is refused with out-of-memory, its output left null. The arena is the test's
    /// own, of the build's arena's bytes and shape. Turned red by a copy bounded by the largest
    /// stated block, or a refusal that leaves its output holding a value.
    #[test]
    fn a_copy_past_the_largest_block_is_taken_and_one_past_the_arena_refused() {
        use crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY;
        let bytes = crate::process_pool::built_arena_bytes();
        // SAFETY: each pointer handed over points at a live value of its type, which outlives
        // the call, and each owned value is dropped once.
        blocks_of_an_arena(bytes, |room| unsafe {
            let past = room + 1;
            for len in [crate::process_pool::LARGEST_BLOCK - HEAD + 1, 65_536] {
                let source: Vec<u8> = (0..len).map(|k| b'a' + (k % 26) as u8).collect();
                let mut slice = z_owned_slice_t::null_value();
                assert_eq!(
                    z_slice_copy_from_buf(&mut slice, source.as_ptr(), len),
                    Z_OK
                );
                assert_eq!(lent_bytes((*z_slice_loan(&slice))._start, len), &source[..]);
                // Each copy is let go before the next: the arena holds one of the largest at a
                // time, not three.
                z_slice_drop(z_slice_move(&mut slice));
                let mut bytes = z_owned_bytes_t::null_value();
                assert_eq!(
                    z_bytes_copy_from_buf(&mut bytes, source.as_ptr(), len),
                    Z_OK
                );
                z_bytes_drop(z_bytes_move(&mut bytes));
                let text: Vec<u8> = source.iter().copied().chain([0]).collect();
                let mut string = z_owned_string_t::null_value();
                assert_eq!(
                    z_string_copy_from_str(&mut string, text.as_ptr().cast()),
                    Z_OK
                );
                assert_eq!((*z_string_loan(&string))._len, len);
                z_string_drop(z_string_move(&mut string));
            }
            let source = vec![b'p'; past];
            let mut slice = z_owned_slice_t::null_value();
            assert_eq!(
                z_slice_copy_from_buf(&mut slice, source.as_ptr(), past),
                Z_ERR_SYSTEM_OUT_OF_MEMORY
            );
            assert!(
                slice.handle.is_null(),
                "a refused copy leaves its output null"
            );
            let mut bytes = z_owned_bytes_t::null_value();
            assert_eq!(
                z_bytes_copy_from_buf(&mut bytes, source.as_ptr(), past),
                Z_ERR_SYSTEM_OUT_OF_MEMORY
            );
        })
    }

    /// With the process pools, a payload's bytes lie in their payload arena, not on the heap.
    #[test]
    fn a_payloads_bytes_lie_in_the_process_pools() {
        let payload = ByteBuf::copy_of(b"pooled bytes").expect("room in the pools");
        let Some(block) = &payload.block else {
            panic!("a payload of bytes holds a block");
        };
        assert!(crate::process_pool::lies_in_payloads(
            block.head.cast::<u8>()
        ));
    }
}

#[cfg(test)]
mod slice_from_tests {
    use super::*;

    /// Counts the runs of a deleter in the counter its context points at.
    unsafe extern "C" fn counted(_value: *mut c_void, context: *mut c_void) {
        // SAFETY: every test hands a live counter as the context.
        unsafe { (*context.cast::<AtomicUsize>()).fetch_add(1, Ordering::SeqCst) };
    }

    /// The bytes an owned payload holds.
    unsafe fn payload_of(bytes: &z_owned_bytes_t) -> &[u8] {
        bytes_ref(z_bytes_loan(bytes))
            .expect("a payload")
            .as_slice()
    }

    /// The bytes an owned slice holds.
    unsafe fn slice_of(slice: &z_owned_slice_t) -> &[u8] {
        let loaned = z_slice_loan(slice);
        core::slice::from_raw_parts(z_slice_data(loaned), z_slice_len(loaned))
    }

    /// The bytes an owned string holds, its terminator left out.
    unsafe fn string_of(string: &z_owned_string_t) -> &[u8] {
        let loaned = z_string_loan(string);
        core::slice::from_raw_parts(z_string_data(loaned).cast::<u8>(), z_string_len(loaned))
    }

    /// Every constructor of a payload, a slice and a string reads its source as its mode says: a
    /// copy holds its bytes after the source is written over, and a view, a static alias and a
    /// taken buffer describe the source itself. Turned red by a view and a copy swapped, or by
    /// `bytes_from_static_buf` making a copy.
    #[test]
    fn each_constructor_copies_or_describes_its_source_as_its_mode_says() {
        // SAFETY: each pointer handed over is null or points at a live value of its type, which
        // outlives the call and every value made over it, and each owned value is dropped once.
        unsafe {
            let mut source = *b"abc\0";
            // Every read and the write below go through this one pointer, so the write leaves the
            // aliases' reads valid.
            let at = source.as_mut_ptr().cast_const();
            let text = at.cast::<c_char>();
            let mut bytes = z_owned_bytes_t::null_value();
            let mut bytes_str = z_owned_bytes_t::null_value();
            let mut bytes_static = z_owned_bytes_t::null_value();
            let mut bytes_static_buf = z_owned_bytes_t::null_value();
            let mut slice = z_owned_slice_t::null_value();
            let mut string = z_owned_string_t::null_value();
            let mut string_str = z_owned_string_t::null_value();
            let mut view = core::mem::MaybeUninit::<z_view_slice_t>::uninit();
            let mut view_string = core::mem::MaybeUninit::<z_view_string_t>::uninit();
            let mut view_str = core::mem::MaybeUninit::<z_view_string_t>::uninit();
            assert_eq!(z_bytes_copy_from_buf(&mut bytes, at, 3), Z_OK);
            assert_eq!(z_bytes_copy_from_str(&mut bytes_str, text), Z_OK);
            assert_eq!(z_bytes_from_static_str(&mut bytes_static, text), Z_OK);
            assert_eq!(
                crate::platform::z_bytes_from_static_buf(&mut bytes_static_buf, at, 3),
                Z_OK
            );
            assert_eq!(z_slice_copy_from_buf(&mut slice, at, 3), Z_OK);
            assert_eq!(z_string_copy_from_substr(&mut string, text, 3), Z_OK);
            assert_eq!(z_string_copy_from_str(&mut string_str, text), Z_OK);
            assert_eq!(z_view_slice_from_buf(view.as_mut_ptr(), at, 3), Z_OK);
            assert_eq!(
                z_view_string_from_substr(view_string.as_mut_ptr(), text, 3),
                Z_OK
            );
            assert_eq!(z_view_string_from_str(view_str.as_mut_ptr(), text), Z_OK);
            // Written where a program would write it, through a write the compiler keeps.
            core::ptr::write_volatile(at.cast_mut(), b'x');
            assert_eq!(payload_of(&bytes), b"abc", "a copy");
            assert_eq!(payload_of(&bytes_str), b"abc", "a copy");
            assert_eq!(slice_of(&slice), b"abc", "a copy");
            assert_eq!(string_of(&string), b"abc", "a copy");
            assert_eq!(string_of(&string_str), b"abc", "a copy");
            assert_eq!(payload_of(&bytes_static), b"xbc", "a static alias");
            assert_eq!(payload_of(&bytes_static).as_ptr(), at);
            assert_eq!(payload_of(&bytes_static_buf), b"xbc", "a static alias");
            assert_eq!(payload_of(&bytes_static_buf).as_ptr(), at);
            let (view, view_string, view_str) = (
                view.assume_init(),
                view_string.assume_init(),
                view_str.assume_init(),
            );
            assert_eq!((view._start, view._len), (at, 3), "a view");
            assert_eq!((view_string._start, view_string._len), (at, 3), "a view");
            assert_eq!((view_str._start, view_str._len), (at, 3), "a view");
            for owned in [
                &mut bytes,
                &mut bytes_str,
                &mut bytes_static,
                &mut bytes_static_buf,
            ] {
                z_bytes_drop(z_bytes_move(owned));
            }
            z_slice_drop(z_slice_move(&mut slice));
            z_string_drop(z_string_move(&mut string));
            z_string_drop(z_string_move(&mut string_str));
        }
    }

    /// A payload made of parts holds each part's bytes one after another, copied, and parts of
    /// no bytes make an empty payload. Turned red by a part left out, written over another, or
    /// described rather than copied.
    #[cfg(feature = "segment-sender")]
    #[test]
    fn a_payload_of_parts_holds_a_copy_of_each_part_in_order() {
        // SAFETY: each owned payload is dropped once.
        unsafe {
            let mut head = *b"ab";
            let mut bytes = z_owned_bytes_t::null_value();
            assert_eq!(
                bytes_copy_from_parts(&mut bytes, &[&head, b"", b"cde"]),
                Z_OK
            );
            core::ptr::write_volatile(head.as_mut_ptr(), b'x');
            assert_eq!(payload_of(&bytes), b"abcde");
            let mut empty = z_owned_bytes_t::null_value();
            assert_eq!(bytes_copy_from_parts(&mut empty, &[b"", b""]), Z_OK);
            assert_eq!(payload_of(&empty), b"");
            for owned in [&mut bytes, &mut empty] {
                z_bytes_drop(z_bytes_move(owned));
            }
        }
    }

    /// A payload, a slice and a string that take the caller's buffer describe it, and run its
    /// deleter once, when the value is dropped. Turned red by a taken buffer copied, or its
    /// deleter run at the call or twice, or by `SliceMode::BYTES_TAKE` owing no deleter.
    #[test]
    fn a_taken_buffer_is_described_and_released_once_when_dropped() {
        // SAFETY: as above; each buffer outlives the value that describes it.
        unsafe {
            let runs = AtomicUsize::new(0);
            let context = core::ptr::from_ref(&runs).cast_mut().cast::<c_void>();
            let mut source = *b"abc\0";
            let at = source.as_mut_ptr();
            let mut bytes = z_owned_bytes_t::null_value();
            let mut bytes_buf = z_owned_bytes_t::null_value();
            let mut slice = z_owned_slice_t::null_value();
            let mut string = z_owned_string_t::null_value();
            assert_eq!(
                z_bytes_from_str(&mut bytes, at.cast(), Some(counted), context),
                Z_OK
            );
            assert_eq!(
                crate::platform::z_bytes_from_buf(&mut bytes_buf, at, 3, Some(counted), context),
                Z_OK
            );
            assert_eq!(
                z_slice_from_buf(&mut slice, at, 3, Some(counted), context),
                Z_OK
            );
            assert_eq!(
                z_string_from_str(&mut string, at.cast(), Some(counted), context),
                Z_OK
            );
            // Written where a program would write it, through a write the compiler keeps.
            core::ptr::write_volatile(at, b'x');
            assert_eq!(payload_of(&bytes), b"xbc");
            assert_eq!(payload_of(&bytes_buf), b"xbc");
            assert_eq!(slice_of(&slice), b"xbc");
            assert_eq!(string_of(&string), b"xbc");
            assert_eq!(runs.load(Ordering::SeqCst), 0, "none released at the call");
            z_bytes_drop(z_bytes_move(&mut bytes));
            z_bytes_drop(z_bytes_move(&mut bytes_buf));
            z_slice_drop(z_slice_move(&mut slice));
            z_string_drop(z_string_move(&mut string));
            assert_eq!(runs.load(Ordering::SeqCst), 4, "each released once");
        }
    }

    /// A slice, a string and a payload that take the caller's buffer with no deleter describe it and
    /// take no block, the slice's and the string's views reading its length alone. Turned red by a
    /// slice or a string marked as standing before a payload has it, whose extent then carries the
    /// flag its view reads as a length, or by one that takes a block of the pools.
    #[test]
    fn a_buffer_taken_with_no_deleter_takes_no_block() {
        // SAFETY: as above; the buffer outlives every value that describes it.
        unsafe {
            let source = *b"abc\0";
            let at = source.as_ptr().cast_mut();
            let mut slice = z_owned_slice_t::null_value();
            let mut string = z_owned_string_t::null_value();
            let mut bytes = z_owned_bytes_t::null_value();
            let none = core::ptr::null_mut();
            assert_eq!(z_slice_from_buf(&mut slice, at, 3, None, none), Z_OK);
            assert_eq!(z_string_from_str(&mut string, at.cast(), None, none), Z_OK);
            assert_eq!(
                crate::platform::z_bytes_from_static_buf(&mut bytes, at, 3),
                Z_OK
            );
            assert_eq!(z_slice_len(z_slice_loan(&slice)), 3);
            assert_eq!(z_slice_data(z_slice_loan(&slice)), at.cast_const());
            assert_eq!(z_string_len(z_string_loan(&string)), 3);
            assert_eq!(
                core::ffi::CStr::from_ptr(z_string_data(z_string_loan(&string))),
                c"abc",
                "the caller's text, its terminator read"
            );
            assert!(!holds_block(&slice), "a slice takes no block");
            assert!(
                !holds_block(core::ptr::from_ref(&string).cast()),
                "nor does a string"
            );
            assert_eq!(payload_of(&bytes), b"abc");
            let held = &*core::ptr::from_ref(&bytes).cast::<ByteBuf>();
            assert!(held.block.is_none(), "a payload of them stands");
            z_slice_drop(z_slice_move(&mut slice));
            z_string_drop(z_string_move(&mut string));
            z_bytes_drop(z_bytes_move(&mut bytes));
        }
    }

    /// A length no object has is refused by every door that would count it, the value left null and
    /// the buffer handed with a deleter let go of once; the longest a payload counts, the longest an
    /// object has, is kept whole, and so is its clone. Turned red by a length kept with its high bit
    /// read as the payload's mark, or by a mark that takes a length an object may have.
    #[test]
    fn a_length_past_what_a_payload_counts_is_refused() {
        use crate::platform::z_bytes_from_buf;

        unsafe extern "C" fn let_go(_data: *mut c_void, context: *mut c_void) {
            // SAFETY: the test hands its own counter.
            unsafe { *context.cast::<usize>() += 1 };
        }
        let source = *b"abc";
        let at = source.as_ptr().cast_mut();
        let none = core::ptr::null_mut();
        for len in [LEN_MAX + 1, usize::MAX - 1, usize::MAX] {
            let mut gone = 0_usize;
            let context = core::ptr::from_mut(&mut gone).cast::<c_void>();
            let mut bytes = z_owned_bytes_t::null_value();
            let mut slice = z_owned_slice_t::null_value();
            let refused = crate::result::Z_EINVAL;
            // SAFETY: each place is this frame's; no door reads a buffer it refuses the length of.
            unsafe {
                assert_eq!(
                    z_bytes_from_buf(&mut bytes, at, len, Some(let_go), context),
                    refused
                );
                assert_eq!(
                    z_slice_from_buf(&mut slice, at, len, Some(let_go), context),
                    refused
                );
                assert_eq!(*context.cast::<usize>(), 2, "each buffer let go of once");
                assert_eq!(z_bytes_from_buf(&mut bytes, at, len, None, none), refused);
                assert_eq!(z_slice_from_buf(&mut slice, at, len, None, none), refused);
                assert_eq!(z_slice_copy_from_buf(&mut slice, at, len), refused);
                assert_eq!(
                    crate::platform::z_bytes_from_static_buf(&mut bytes, at, len),
                    refused
                );
                assert!(!z_internal_bytes_check(&bytes), "no payload is made");
                assert!(!z_internal_slice_check(&slice), "nor a slice");
            }
        }
        assert_eq!(LEN_MAX, isize::MAX as usize);
        let mut bytes = z_owned_bytes_t::null_value();
        let mut clone = z_owned_bytes_t::null_value();
        // SAFETY: as above; nothing reads the bytes, whose length alone is asked.
        unsafe {
            assert_eq!(z_bytes_from_buf(&mut bytes, at, LEN_MAX, None, none), Z_OK);
            assert_eq!(z_bytes_clone(&mut clone, z_bytes_loan(&bytes)), Z_OK);
            for made in [&mut bytes, &mut clone] {
                assert_eq!(z_bytes_len(z_bytes_loan(made)), LEN_MAX);
                z_bytes_drop(z_bytes_move(made));
            }
        }
    }

    /// A chain is refused past the bytes a payload counts, the writer left as it was, though none of
    /// its pieces is: pieces that read one buffer sum past any object. The CONTROL is the append
    /// that reaches the bound. Turned red by a sum whose high bit is kept as the payload's mark,
    /// whose length is then another's.
    #[test]
    fn a_chain_past_what_a_payload_counts_is_refused() {
        let source = *b"abc";
        // SAFETY: the bytes past the array's are read by nobody: lengths alone are asked.
        let standing = |len| unsafe { ByteBuf::standing(NonNull::from(&source).cast(), len) };
        let mut writer = ChainWriter::new();
        writer.append(standing(LEN_MAX - 3)).expect("the one piece");
        writer
            .append(standing(3))
            .expect("CONTROL: the bound itself");
        assert_eq!((writer.size(), writer.pieces()), (LEN_MAX, 2));
        assert!(writer.append(standing(1)).is_err());
        assert!(writer.append(standing(LEN_MAX)).is_err());
        assert!(writer.write_all(b"a").is_err());
        assert_eq!((writer.size(), writer.pieces()), (LEN_MAX, 2));
        assert_eq!(writer.piece(1), Some(&b"abc"[..]));
    }

    /// A payload that takes over a slice or a string made with no deleter reads the caller's buffer
    /// where it lies, and so does its clone once the first is dropped: neither takes a block. A copy
    /// of such a string has bytes of its own. Turned red by the payload left unmarked, whose clone
    /// is then a copy in a block of the pools.
    #[test]
    fn a_payload_over_an_unowned_slice_or_string_stands_where_its_bytes_lie() {
        // SAFETY: as above; the buffer outlives every value that describes it, and each owned value
        // is dropped once.
        unsafe {
            let source = *b"abc\0";
            let at = source.as_ptr().cast_mut();
            let none = core::ptr::null_mut();
            for from_string in [false, true] {
                let mut bytes = z_owned_bytes_t::null_value();
                let mut clone = z_owned_bytes_t::null_value();
                if from_string {
                    let mut string = z_owned_string_t::null_value();
                    let mut copy = z_owned_string_t::null_value();
                    assert_eq!(z_string_from_str(&mut string, at.cast(), None, none), Z_OK);
                    assert_eq!(z_string_clone(&mut copy, z_string_loan(&string)), Z_OK);
                    assert_eq!(
                        z_bytes_from_string(&mut bytes, z_string_move(&mut string)),
                        Z_OK
                    );
                    assert!(!z_internal_string_check(&string), "the string is consumed");
                    assert_eq!(string_of(&copy), b"abc");
                    assert_ne!(z_string_data(z_string_loan(&copy)), at.cast_const().cast());
                    z_string_drop(z_string_move(&mut copy));
                } else {
                    let mut slice = z_owned_slice_t::null_value();
                    assert_eq!(z_slice_from_buf(&mut slice, at, 3, None, none), Z_OK);
                    assert_eq!(
                        z_bytes_from_slice(&mut bytes, z_slice_move(&mut slice)),
                        Z_OK
                    );
                    assert!(!z_internal_slice_check(&slice), "the slice is consumed");
                }
                assert_eq!(z_bytes_clone(&mut clone, z_bytes_loan(&bytes)), Z_OK);
                z_bytes_drop(z_bytes_move(&mut bytes));
                assert_eq!(
                    z_bytes_len(z_bytes_loan(&clone)),
                    3,
                    "from_string {from_string}"
                );
                assert_eq!(payload_of(&clone), b"abc");
                let held = &*core::ptr::from_ref(&clone).cast::<ByteBuf>();
                assert!(held.block.is_none(), "the clone takes no block");
                assert_eq!(
                    held.as_slice().as_ptr(),
                    at.cast_const(),
                    "read where they lie"
                );
                z_bytes_drop(z_bytes_move(&mut clone));
            }
        }
    }

    /// A slice or a string lends its own place whatever it holds: a null one, one dropped, an empty
    /// one, and one emptied by a take from its loan, with a deleter's block or without. Its length
    /// reads zero and its data may be asked for, and a program that hands the loan on unasked gets
    /// an empty value of it. Turned red by a loan that is null for a value with no view.
    #[test]
    fn a_slice_or_a_string_with_no_bytes_still_lends_its_place() {
        // SAFETY: as above; the buffer outlives every value that describes it.
        unsafe {
            let source = *b"abc\0";
            let at = source.as_ptr().cast_mut();
            let none = core::ptr::null_mut();
            let runs = AtomicUsize::new(0);
            let context = core::ptr::from_ref(&runs).cast_mut().cast::<c_void>();
            for made in ["null", "dropped", "empty", "unowned", "owned"] {
                let mut string = z_owned_string_t::null_value();
                let mut slice = z_owned_slice_t::null_value();
                let deleter = (made == "owned").then_some(counted as unsafe extern "C" fn(_, _));
                match made {
                    "null" => {}
                    "empty" => {
                        z_string_empty(&mut string);
                        z_slice_empty(&mut slice);
                    }
                    _ => {
                        let context = if made == "owned" { context } else { none };
                        assert_eq!(
                            z_string_from_str(&mut string, at.cast(), deleter, context),
                            Z_OK
                        );
                        assert_eq!(z_slice_from_buf(&mut slice, at, 3, deleter, context), Z_OK);
                    }
                }
                if made == "dropped" {
                    z_string_drop(z_string_move(&mut string));
                    z_slice_drop(z_slice_move(&mut slice));
                }
                // The second take is from the loan the first emptied.
                for _ in 0..2 {
                    let mut string_took = z_owned_string_t::null_value();
                    let mut slice_took = z_owned_slice_t::null_value();
                    assert_eq!(
                        z_string_take_from_loaned(&mut string_took, z_string_loan_mut(&mut string)),
                        Z_OK,
                        "{made}"
                    );
                    assert_eq!(
                        z_slice_take_from_loaned(&mut slice_took, z_slice_loan_mut(&mut slice)),
                        Z_OK,
                        "{made}"
                    );
                    z_string_drop(z_string_move(&mut string_took));
                    z_slice_drop(z_slice_move(&mut slice_took));

                    let string_at = core::ptr::from_ref(&string).cast();
                    assert_eq!(z_string_loan(&string), string_at, "{made}");
                    assert_eq!(z_string_len(string_at), 0, "{made}");
                    assert!(z_string_is_empty(string_at), "{made}");
                    assert!(z_string_data(string_at).is_null(), "{made}");
                    let slice_at = core::ptr::from_ref(&slice).cast();
                    assert_eq!(z_slice_loan(&slice), slice_at, "{made}");
                    assert_eq!(z_slice_len(slice_at), 0, "{made}");
                    assert!(z_slice_is_empty(slice_at), "{made}");
                    assert!(z_slice_data(slice_at).is_null(), "{made}");

                    let mut bytes = z_owned_bytes_t::null_value();
                    assert_eq!(
                        z_bytes_copy_from_string(&mut bytes, string_at),
                        Z_OK,
                        "{made}"
                    );
                    assert_eq!(z_bytes_len(z_bytes_loan(&bytes)), 0, "{made}");
                    z_bytes_drop(z_bytes_move(&mut bytes));
                }
                z_string_drop(z_string_move(&mut string));
                z_slice_drop(z_slice_move(&mut slice));
            }
            assert_eq!(runs.load(Ordering::SeqCst), 2, "each deleter ran once");
            assert!(z_string_loan(core::ptr::null()).is_null(), "no value");
        }
    }

    /// A string that takes an empty text describes the caller's text itself, so its data is still
    /// a C string, and owes its deleter once, when dropped; a slice copied from no bytes has a
    /// data pointer all the same. Turned red by the taken string's empty run losing its block (a
    /// view of no text, its deleter run at the call), or by an empty copied slice's data null.
    #[test]
    fn an_empty_taken_string_reads_the_callers_text_and_an_empty_slice_a_pointer() {
        // SAFETY: as above; the text outlives the string that describes it.
        unsafe {
            let runs = AtomicUsize::new(0);
            let context = core::ptr::from_ref(&runs).cast_mut().cast::<c_void>();
            let mut source = *b"\0";
            let at = source.as_mut_ptr();
            let mut string = z_owned_string_t::null_value();
            assert_eq!(
                z_string_from_str(&mut string, at.cast(), Some(counted), context),
                Z_OK
            );
            let loaned = z_string_loan(&string);
            assert_eq!(z_string_data(loaned).cast::<u8>(), at.cast_const());
            assert_eq!(z_string_len(loaned), 0);
            assert_eq!(runs.load(Ordering::SeqCst), 0, "none released at the call");
            z_string_drop(z_string_move(&mut string));
            assert_eq!(runs.load(Ordering::SeqCst), 1, "released once");

            let mut slice = z_owned_slice_t::null_value();
            assert_eq!(
                z_slice_copy_from_buf(&mut slice, core::ptr::null(), 0),
                Z_OK
            );
            let loaned = z_slice_loan(&slice);
            assert!(!z_slice_data(loaned).is_null());
            assert_eq!(z_slice_len(loaned), 0);
            z_slice_drop(z_slice_move(&mut slice));
        }
    }

    /// What each constructor answers for a null source and for no place to write in: a payload,
    /// a slice or a string made from a null buffer of some length is refused and one of no bytes
    /// is empty, every other null source, a string copied from a null text among them, is
    /// refused; a constructor that takes a buffer runs its deleter when refused, whatever it
    /// makes. Turned red by a refused string's deleter never run, or by one mode's rule read as
    /// another's, such as `bytes_from_static_buf` refusing a null buffer of no bytes.
    #[test]
    fn each_constructor_answers_a_null_source_as_its_export_did() {
        // SAFETY: as above.
        unsafe {
            let null = core::ptr::null::<u8>();
            let text = core::ptr::null::<c_char>();
            let mut bytes = z_owned_bytes_t::null_value();
            assert_eq!(z_bytes_copy_from_buf(&mut bytes, null, 3), Z_ERR_NULL);
            assert_eq!(z_bytes_copy_from_buf(&mut bytes, null, 0), Z_OK);
            assert_eq!(payload_of(&bytes), b"", "an empty payload");
            z_bytes_drop(z_bytes_move(&mut bytes));
            assert_eq!(z_bytes_copy_from_str(&mut bytes, text), Z_ERR_NULL);
            assert_eq!(z_bytes_from_static_str(&mut bytes, text), Z_ERR_NULL);
            assert_eq!(
                crate::platform::z_bytes_from_static_buf(&mut bytes, null, 3),
                Z_ERR_NULL
            );
            assert_eq!(
                crate::platform::z_bytes_from_static_buf(&mut bytes, null, 0),
                Z_OK
            );
            assert_eq!(payload_of(&bytes), b"", "an empty payload");
            z_bytes_drop(z_bytes_move(&mut bytes));
            let mut slice = z_owned_slice_t::null_value();
            assert_eq!(z_slice_copy_from_buf(&mut slice, null, 3), Z_ERR_NULL);
            assert!(slice.handle.is_null(), "a refused slice is left null");
            assert_eq!(z_slice_copy_from_buf(&mut slice, null, 0), Z_OK);
            z_slice_drop(z_slice_move(&mut slice));
            let mut view = core::mem::MaybeUninit::<z_view_slice_t>::uninit();
            assert_eq!(
                z_view_slice_from_buf(view.as_mut_ptr(), null, 0),
                Z_ERR_NULL
            );
            let mut string = z_owned_string_t::null_value();
            assert_eq!(z_string_copy_from_substr(&mut string, text, 3), Z_ERR_NULL);
            assert!(string.handle.is_null(), "a refused string is left null");
            assert_eq!(z_string_copy_from_str(&mut string, text), Z_ERR_NULL);
            assert!(string.handle.is_null(), "a refused string is left null");
            let mark = b"x";
            let mut view_string = z_view_string_t {
                _start: mark.as_ptr(),
                _len: 7,
                _pad: [0; 2],
            };
            assert_eq!(
                z_view_string_from_substr(&mut view_string, text, 0),
                Z_ERR_NULL
            );
            assert_eq!(view_string._len, 0, "a refused view is left empty");

            let runs = AtomicUsize::new(0);
            let context = core::ptr::from_ref(&runs).cast_mut().cast::<c_void>();
            let mut source = *b"abc\0";
            let at = source.as_mut_ptr();
            assert_eq!(
                z_string_from_str(&mut string, core::ptr::null_mut(), Some(counted), context),
                Z_ERR_NULL
            );
            assert_eq!(
                z_string_from_str(core::ptr::null_mut(), at.cast(), Some(counted), context),
                Z_ERR_NULL
            );
            assert_eq!(
                runs.load(Ordering::SeqCst),
                2,
                "a refused string releases what it took"
            );
            assert_eq!(
                z_slice_from_buf(core::ptr::null_mut(), at, 3, Some(counted), context),
                Z_ERR_NULL
            );
            assert_eq!(
                z_bytes_from_str(&mut bytes, core::ptr::null_mut(), Some(counted), context),
                Z_ERR_NULL
            );
            assert_eq!(
                crate::platform::z_bytes_from_buf(
                    core::ptr::null_mut(),
                    at,
                    3,
                    Some(counted),
                    context
                ),
                Z_ERR_NULL
            );
            assert_eq!(
                runs.load(Ordering::SeqCst),
                5,
                "a refused payload and slice release what they took"
            );
            assert_eq!(
                z_bytes_copy_from_buf(core::ptr::null_mut(), at, 3),
                Z_ERR_NULL,
                "no place to write in"
            );
        }
    }

    /// Every door that makes a payload no deleter releases leaves the same whole value over words that
    /// were set: the bytes' start, their length as a standing payload's, no block and no borrow tag;
    /// one it refuses is left null in every word, and no place to write in is an error. Turned red
    /// by `bytes_from_static_buf` keeping the tag word it finds (the payload would read as a borrow
    /// and never be let go), by its refusal leaving a word as it was, or by `slice_from` making such
    /// a payload another way.
    #[test]
    fn a_standing_payload_is_a_whole_value_whichever_door_makes_it() {
        type Words = [usize; 4];
        /// An owned payload's words as a program that never cleared them hands them over, and as
        /// `make` leaves them, beside its answer.
        fn made(make: impl FnOnce(*mut z_owned_bytes_t) -> ZResult) -> (ZResult, Words) {
            let mut words: Words = [usize::MAX; 4];
            let answer = make(core::ptr::from_mut(&mut words).cast());
            (answer, words)
        }
        let text = c"abc";
        let at = text.as_ptr().cast::<u8>();
        let none = core::ptr::null_mut();
        let whole = (Z_OK, [at as usize, 3 | MARKED, 0, 0]);
        let refused = (Z_ERR_NULL, [0; 4]);
        // SAFETY: each place is null or an owned payload's four words, aligned as they are
        // (asserted beside `ByteBuf`); the text outlives every value made over it, and a payload that
        // holds no block owes no drop.
        unsafe {
            assert_eq!(made(|out| bytes_from_static_buf(out, at, 3)), whole);
            assert_eq!(
                made(|out| z_bytes_from_static_str(out, text.as_ptr())),
                whole
            );
            assert_eq!(made(|out| bytes_from_buf(out, at, 3, None, none)), whole);
            assert_eq!(
                made(|out| z_bytes_from_str(out, text.as_ptr().cast_mut(), None, none)),
                whole
            );

            let null = core::ptr::null::<u8>();
            assert_eq!(made(|out| bytes_from_static_buf(out, null, 3)), refused);
            assert_eq!(
                made(|out| z_bytes_from_static_str(out, null.cast())),
                refused
            );
            assert_eq!(
                made(|out| bytes_from_buf(out, null, 3, None, none)),
                refused
            );
            let (answer, empty) = made(|out| bytes_from_static_buf(out, null, 0));
            assert_eq!(answer, Z_OK, "CONTROL: a null buffer of no bytes is empty");
            assert_ne!(empty[0], 0, "a payload, not a null value");
            assert_eq!(empty[1..], [MARKED, 0, 0]);

            let nowhere = core::ptr::null_mut();
            assert_eq!(bytes_from_static_buf(nowhere, at, 3), Z_ERR_NULL);
            assert_eq!(z_bytes_from_static_str(nowhere, text.as_ptr()), Z_ERR_NULL);
        }
    }

    /// A string copied from a null text is refused with `Z_ERR_NULL` and left null, as zenoh-pico
    /// measures the text with `strlen`; the CONTROL, a text of no bytes, is copied empty. Turned
    /// red by `SliceMode::STRING_COPY_STR` reading a null text as one of no length (`Z_OK`).
    #[test]
    fn a_string_copied_from_a_null_text_is_refused_and_left_null() {
        // SAFETY: values this test owns, each dropped once; the refused one is never read as live.
        unsafe {
            let mut string = z_owned_string_t::null_value();
            assert_eq!(
                z_string_copy_from_str(&mut string, c"".as_ptr()),
                Z_OK,
                "CONTROL"
            );
            assert_eq!(string_of(&string), b"");
            z_string_drop(z_string_move(&mut string));
            let mut refused = core::mem::MaybeUninit::<z_owned_string_t>::uninit();
            core::ptr::write_bytes(refused.as_mut_ptr(), 0xa5, 1);
            assert_eq!(
                z_string_copy_from_str(refused.as_mut_ptr(), core::ptr::null()),
                Z_ERR_NULL
            );
            assert!(
                (*refused.as_ptr()).handle.is_null(),
                "a refused string is left null"
            );
        }
    }

    /// Every door that makes an owned payload, slice or string and refuses a null argument it
    /// needs answers `Z_ERR_NULL` and leaves the owned value null, so its drop is a no-op: the
    /// payload constructors of a null text, the copies of a null payload pointer, and the clones of
    /// a null slice or string. Each is handed a value of garbage words, which a door that writes
    /// nothing leaves standing. Turned red by a payload refusal that leaves `out` as the caller had
    /// it (`Makes::Bytes` written nothing), or by a copy or clone answering `Z_ERR_NULL` alone.
    #[test]
    fn a_refused_owned_value_is_left_null() {
        // SAFETY: each value is garbage until a door writes it, and is never read as live.
        unsafe {
            let text = core::ptr::null::<c_char>();
            let garbage = |at: *mut z_owned_bytes_t| core::ptr::write_bytes(at, 0xa5, 1);
            let mut owned = core::mem::MaybeUninit::<z_owned_bytes_t>::uninit();
            let at = owned.as_mut_ptr();
            let refusals: [(&str, &dyn Fn() -> ZResult); 9] = [
                ("z_bytes_copy_from_str", &|| z_bytes_copy_from_str(at, text)),
                ("z_bytes_from_static_str", &|| {
                    z_bytes_from_static_str(at, text)
                }),
                ("z_bytes_from_str", &|| {
                    z_bytes_from_str(at, core::ptr::null_mut(), None, core::ptr::null_mut())
                }),
                ("z_bytes_to_slice", &|| {
                    z_bytes_to_slice(core::ptr::null(), at.cast())
                }),
                ("z_bytes_to_string", &|| {
                    z_bytes_to_string(core::ptr::null(), at.cast())
                }),
                ("z_bytes_clone", &|| z_bytes_clone(at, core::ptr::null())),
                ("z_slice_clone", &|| {
                    z_slice_clone(at.cast(), core::ptr::null())
                }),
                ("z_string_clone", &|| {
                    z_string_clone(at.cast(), core::ptr::null())
                }),
                ("z_string_copy_from_substr", &|| {
                    z_string_copy_from_substr(at.cast(), text, 3)
                }),
            ];
            for (door, refuse) in refusals {
                garbage(at);
                assert_eq!(refuse(), Z_ERR_NULL, "{door}");
                assert!((*at).handle.is_null(), "{door} leaves its owned value null");
            }
        }
    }

    /// A view of a string or of a slice refused a null source is left empty, whatever the caller had
    /// in it, a length it stated included. Turned red by a view written only once its source is
    /// judged, or by one left with the length it was asked for (`slice_from`).
    #[test]
    fn a_refused_view_is_left_empty() {
        let mark = b"x";
        // SAFETY: views this test owns, read only as the words they hold.
        unsafe {
            let text = core::ptr::null::<c_char>();
            let mut view = z_view_string_t {
                _start: mark.as_ptr(),
                _len: 7,
                _pad: [0; 2],
            };
            assert_eq!(z_view_string_from_str(&mut view, text), Z_ERR_NULL);
            assert_eq!((view._start, view._len), (core::ptr::null(), 0), "from_str");
            view._start = mark.as_ptr();
            assert_eq!(z_view_string_from_substr(&mut view, text, 3), Z_ERR_NULL);
            assert_eq!(
                (view._start, view._len),
                (core::ptr::null(), 0),
                "from_substr"
            );
            let mut slice_view = z_view_slice_t {
                _start: mark.as_ptr(),
                _len: 7,
                _pad: [0; 2],
            };
            assert_eq!(
                z_view_slice_from_buf(&mut slice_view, core::ptr::null(), 3),
                Z_ERR_NULL
            );
            assert_eq!(
                (slice_view._start, slice_view._len),
                (core::ptr::null(), 0),
                "a slice's view"
            );
        }
    }

    /// Every payload constructor of a counted buffer refuses a null buffer of some length with
    /// `Z_ERR_NULL`, its owned value left null and a taken buffer's deleter run once, as
    /// zenoh-pico holds a buffer to have bytes where it has a length; the CONTROL, a null buffer
    /// of no bytes, is an empty payload. Turned red by a payload mode that reads every null buffer
    /// as an empty one (a null source answered `Z_OK` whatever its length).
    #[test]
    fn a_null_buffer_of_some_length_is_refused_by_every_payload_constructor() {
        // SAFETY: values this test owns, each dropped once; the refused ones are never read live.
        unsafe {
            let null = core::ptr::null::<u8>();
            let runs = AtomicUsize::new(0);
            let context = core::ptr::from_ref(&runs).cast_mut().cast::<c_void>();
            let mut bytes = z_owned_bytes_t::null_value();
            let at: *mut z_owned_bytes_t = &mut bytes;
            let doors: [(&str, &dyn Fn(usize) -> ZResult); 3] = [
                ("z_bytes_copy_from_buf", &|len| {
                    z_bytes_copy_from_buf(at, null, len)
                }),
                ("z_bytes_from_static_buf", &|len| {
                    crate::platform::z_bytes_from_static_buf(at, null, len)
                }),
                ("z_bytes_from_buf", &|len| {
                    crate::platform::z_bytes_from_buf(
                        at,
                        null.cast_mut(),
                        len,
                        Some(counted),
                        context,
                    )
                }),
            ];
            for (door, make) in doors {
                assert_eq!(make(0), Z_OK, "CONTROL: {door} of no bytes");
                assert_eq!(payload_of(&*at), b"", "{door}");
                z_bytes_drop(z_bytes_move(at));
                core::ptr::write_bytes(at, 0xa5, 1);
                assert_eq!(make(3), Z_ERR_NULL, "{door}");
                assert!((*at).handle.is_null(), "{door} leaves its payload null");
            }
            assert_eq!(
                runs.load(Ordering::SeqCst),
                2,
                "the taken buffer's deleter, once a call"
            );
        }
    }

    /// A slice or a string of no bytes that starts nowhere clones as an empty one, as zenoh-pico
    /// copies a slice of no bytes whatever its start, and so does a take from it; a slice that
    /// counts bytes at no start is refused and its clone left null. The CONTROL is a clone of
    /// three bytes. Turned red by a clone that refuses any null start (`copy_run` testing
    /// `_start` alone).
    #[test]
    fn a_slice_or_string_of_no_bytes_clones_empty() {
        // SAFETY: values this test owns, each dropped once.
        unsafe {
            let mut slice = z_owned_slice_t::null_value();
            assert_eq!(z_slice_copy_from_buf(&mut slice, b"abc".as_ptr(), 3), Z_OK);
            let mut copy = z_owned_slice_t::null_value();
            assert_eq!(
                z_slice_clone(&mut copy, z_slice_loan(&slice)),
                Z_OK,
                "CONTROL"
            );
            assert_eq!(slice_of(&copy), b"abc");
            z_slice_drop(z_slice_move(&mut copy));
            z_slice_drop(z_slice_move(&mut slice));

            // A slice and a string of no bytes that start nowhere, as zenoh-pico's empty view is.
            let mut nowhere = z_view_slice_t {
                _start: core::ptr::null(),
                _len: 0,
                _pad: [0; 2],
            };
            assert_eq!(z_slice_clone(&mut copy, z_view_slice_loan(&nowhere)), Z_OK);
            assert_eq!(z_slice_len(z_slice_loan(&copy)), 0);
            z_slice_drop(z_slice_move(&mut copy));
            let text_nowhere = z_view_string_t {
                _start: core::ptr::null(),
                _len: 0,
                _pad: [0; 2],
            };
            let mut string = z_owned_string_t::null_value();
            assert_eq!(
                z_string_clone(
                    &mut string,
                    crate::keyexpr::z_view_string_loan(&text_nowhere)
                ),
                Z_OK
            );
            assert_eq!(string_of(&string), b"");
            z_string_drop(z_string_move(&mut string));
            assert_eq!(
                z_slice_take_from_loaned(&mut copy, z_view_slice_loan_mut(&mut nowhere)),
                Z_OK
            );
            assert_eq!(z_slice_len(z_slice_loan(&copy)), 0, "a take of no bytes");
            z_slice_drop(z_slice_move(&mut copy));

            let counted = z_view_slice_t {
                _start: core::ptr::null(),
                _len: 3,
                _pad: [0; 2],
            };
            core::ptr::write_bytes(&mut copy, 0xa5, 1);
            assert_eq!(
                z_slice_clone(&mut copy, z_view_slice_loan(&counted)),
                Z_ERR_NULL
            );
            assert!(copy.handle.is_null(), "a refused clone is left null");
        }
    }
}
