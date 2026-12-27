// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A payload: the block its bytes lie in, the value that holds a share of one, and the writer that
//! makes one of more than one piece, each generic over the memory its blocks come from
//! ([`PayloadMemory`]), which an ABI names.
//!
//! A payload ([`ByteBuf`]) is three words, so an ABI whose owned value has that room holds it in the
//! value itself. A block ([`Block`]) has a head the payload arena's allocator writes with it
//! ([`PayloadArena`]), its holders counted there, and the bytes after it.

use core::ffi::c_void;
use core::marker::PhantomData;
use core::ptr::NonNull;
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use wz_own::ONE_THREAD_LETS_GO;
use wz_session_core::byte_cells::{CellHead, CountCell, PayloadCell};

mod reservation;
#[cfg(any(test, feature = "test-doors"))]
pub mod test_arena;

pub use reservation::{Claim, Reservation};

/// The payload arena: one good-fit allocator over a span of its own.
pub type PayloadArena = wz_heap::tlsf::Tlsf<2, 1>;

/// The memory an ABI's payload blocks come from, named by a type of no value.
///
/// # Safety
/// [`Self::take`] answers a block of this holder alone, aligned to 16, whose second word is its
/// bytes less the head and the bits of `kind`, as [`PayloadArena`] writes it, and which stands until
/// it is given back.
pub unsafe trait PayloadMemory: Sized + 'static {
    /// Whether a block may be a slot of a [`Reservation`]: an ABI that reserves none states `false`,
    /// and the drop of its blocks asks nothing.
    const SLOTS: bool;

    /// A block of at least `bytes` bytes, marked with `kind`; `None` when there is none that large.
    fn take(bytes: usize, kind: usize) -> Option<NonNull<u8>>;

    /// Give back the block at `at`, of `bytes` bytes.
    ///
    /// # Safety
    /// A block [`Self::take`] answered, of no holder now, given back once.
    unsafe fn give_back(at: NonNull<u8>, bytes: usize);
}

/// Where a kept copy lays its bytes ([`Block::laid`]).
pub trait Place<M: PayloadMemory> {
    /// The block of `room` bytes the copy lays its bytes in; `None` when the place has none.
    fn block(self, room: usize) -> Option<Block<M>>;
}

/// A block of the memory's own.
pub struct InArena;

impl<M: PayloadMemory> Place<M> for InArena {
    fn block(self, room: usize) -> Option<Block<M>> {
        Block::with_room(room, 0)
    }
}

/// The slot the claim names, which keeps itself where the slot is too short.
impl<M: PayloadMemory> Place<M> for &mut Claim<M> {
    fn block(self, room: usize) -> Option<Block<M>> {
        self.fill(room)
    }
}

/// The caller's deleter and the buffer it releases: `deleter(value, context)`
/// runs ONCE, when the last holder of the bytes it releases goes (pico's
/// `_z_delete_context_t`, run by `_z_slice_clear`).
///
/// A `None` deleter is pico's "static": the caller keeps the buffer and nothing
/// is released.
pub struct Release {
    deleter: Option<unsafe extern "C" fn(*mut c_void, *mut c_void)>,
    value: *mut c_void,
    context: *mut c_void,
}

impl Release {
    /// Release `value` through `deleter` when this drops.
    pub fn new(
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
pub struct NoRoom;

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
/// the caller's (`Alias`), and its holders share it by the count in its head,
/// as zenoh-pico's arc-slices share theirs.
#[repr(C, align(16))]
struct BlockHead {
    /// The holders of the block.
    refs: AtomicUsize,
    /// The bytes after the head, with `ALIAS` set when they hold an `Alias`: the size word of
    /// the payload arena's block (`wz_heap::tlsf`), which writes it with the holder's bits when the
    /// block is taken ([`Block::with_room`]) and marks it in its low bits (`ARENA_BITS`) when the
    /// block before it is given back, so a holder only reads it, as an atomic one.
    room: AtomicUsize,
}

/// The bytes of a block's head, after which its contents lie aligned to 16.
pub const HEAD: usize = core::mem::size_of::<BlockHead>();

/// The low bits of a block's `BlockHead::room`, the arena's own; a receive buffer's room is a
/// whole number of heads (`wz_session_core::byte_cells::CellHead`), so they are clear there.
const ARENA_BITS: usize = wz_heap::tlsf::GRANULE - 1;

// The arena's block is read as a block's: its head is one, its size word the head's second, and the
// holder's bits are among those the arena leaves to its holder.
const _: () = assert!(
    HEAD == wz_heap::tlsf::GRANULE
        && core::mem::offset_of!(BlockHead, room) == wz_heap::tlsf::SIZE_WORD_AT
        && (ALIAS | RECEIVE | TABLE | RESERVED) & (usize::MAX >> wz_heap::tlsf::HOLDER_BITS) == 0
);

/// Set in `BlockHead::room` when the block holds the record of the caller's bytes.
const ALIAS: usize = 1 << (usize::BITS - 1);

/// Set in `BlockHead::room` when the block is a chain's table (`Block::table_for`): its last
/// holder lets go of the pieces it holds.
const TABLE: usize = 1 << (usize::BITS - 3);

/// Set in `BlockHead::room` when the block is a slot of a reservation ([`Reservation`]): its last
/// holder gives it back to the reservation its last word names, never to the arena.
const RESERVED: usize = 1 << (usize::BITS - 4);

/// Set in `BlockHead::room` when the block is a receive buffer of a session's pool, laid out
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

/// One holder's share of a block: a payload's storage, or a string's or a slice's that payloads
/// made over it share, or an encoding's kept schema. The last share let go runs the caller's
/// release, for the record of an alias, and gives the block back.
#[repr(transparent)]
pub struct Block<M: PayloadMemory> {
    head: NonNull<BlockHead>,
    memory: PhantomData<fn() -> M>,
}

// SAFETY: a block's own bytes are written only while it has one holder ([`Block::write`]), an
// alias's are the caller's, which pico's contract keeps valid and unchanged until the release
// runs, and the count of its holders is atomic.
unsafe impl<M: PayloadMemory> Send for Block<M> {}
unsafe impl<M: PayloadMemory> Sync for Block<M> {}

impl<M: PayloadMemory> Block<M> {
    /// The bytes of a piece in a table: a payload of one piece.
    const PIECE: usize = core::mem::size_of::<ByteBuf<M>>();

    /// The holder the head at `head` counts already.
    fn headed(head: NonNull<BlockHead>) -> Self {
        Self {
            head,
            memory: PhantomData,
        }
    }

    /// A block with room for `room` bytes of its own after its head, marked with `kind` (`0`,
    /// `ALIAS` or `TABLE`), this its one holder; `None` when there is no such block. The
    /// mark is written with the room when the arena hands the block out, as the arena may mark the
    /// same word later. Never inlined: every block a door makes is taken here, and the pools' lock
    /// and arena inlined at each door is several times the call.
    #[inline(never)]
    pub fn with_room(room: usize, kind: usize) -> Option<Self> {
        let at = M::take(HEAD.checked_add(room)?, kind)?;
        let head = at.cast::<BlockHead>();
        // SAFETY: the block is aligned to 16, its holders' word nobody else's; its room the arena
        // wrote when it handed the block out, and may mark meanwhile, so it is left as it is.
        unsafe { core::ptr::addr_of_mut!((*head.as_ptr()).refs).write(AtomicUsize::new(1)) };
        Some(Self::headed(head))
    }

    /// One block holding the bytes of each of `parts` one after another, the start of each written
    /// to the entry of `starts` at its index: the one copy a value kept past its callback makes of
    /// what was lent to it, each part one piece or a lent chain, which then reads its parts there.
    /// The block is the slot `into` claimed where there is a claim, and taken from the arena where
    /// there is none. `None` when there is no room for all of them: no free block of the arena, or
    /// a slot too short, which the claim records and keeps; never a block of the arena in a slot's
    /// place.
    // Whether one body lays for every caller is the ABI's to say, by the kinds of value its build
    // keeps: it calls this from a body of its own.
    #[inline(always)]
    pub fn laid(
        parts: &[&ByteBuf<M>],
        starts: &mut [*const u8],
        into: impl Place<M>,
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
    pub fn lend_room<R>(len: usize, use_area: impl FnOnce(&mut [u8]) -> R) -> Option<R> {
        let block = Self::zeroed(len)?;
        // SAFETY: a new block, of one holder, whose first `len` bytes are written, lent only for
        // the call, which the block outlives.
        Some(use_area(unsafe {
            core::slice::from_raw_parts_mut(block.contents(), len)
        }))
    }

    /// A new block whose first `len` bytes are zero; `None` when there is no room for one.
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
    pub unsafe fn of_start(start: NonNull<u8>) -> Self {
        // SAFETY: the caller's: the block's head lies right before its contents.
        Self::headed(unsafe { start.sub(HEAD) }.cast::<BlockHead>())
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

    /// Whether the block is a session's receive buffer (`RECEIVE`), whose bytes its link writes
    /// and no holder here.
    fn is_receive(&self) -> bool {
        self.room_word() & RECEIVE != 0
    }

    /// Whether the block is a chain's table (`TABLE`).
    fn is_table(&self) -> bool {
        self.room_word() & TABLE != 0
    }

    /// The bytes of the block after its head.
    pub fn room(&self) -> usize {
        self.room_word() & !(ALIAS | RECEIVE | TABLE | RESERVED | ARENA_BITS)
    }

    /// Whether the block is a slot of a reservation (`RESERVED`).
    fn is_reserved(&self) -> bool {
        self.room_word() & RESERVED != 0
    }

    /// A chain's table with room for at least `pieces` pieces, holding none, this its one holder;
    /// `None` when there is no such block. Its own room is a count word, the count of its pieces, and
    /// the pieces after it.
    fn table_for(pieces: usize) -> Option<Self> {
        let block = Self::with_room(pieces.checked_mul(Self::PIECE)?.checked_add(WORD)?, TABLE)?;
        // SAFETY: a new block, of one holder, with room for the count word, aligned for it.
        unsafe { block.count_word().write(0) };
        Some(block)
    }

    /// A table's count word.
    fn count_word(&self) -> *mut usize {
        self.contents().cast::<usize>()
    }

    /// Where a table's pieces lie, after its count word.
    fn pieces_at(&self) -> *mut ByteBuf<M> {
        // SAFETY: a table's room holds the count word and the pieces after it.
        unsafe { self.contents().add(WORD).cast::<ByteBuf<M>>() }
    }

    /// How many pieces a table has room for.
    fn capacity(&self) -> usize {
        self.room().saturating_sub(WORD).wrapping_div(Self::PIECE)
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
    unsafe fn take_in(&self, at: usize, from: &mut ByteBuf<M>) -> Result<(), NoRoom> {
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
    unsafe fn share_in(&self, at: usize, pieces: &[ByteBuf<M>]) -> Result<(), NoRoom> {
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
    /// `head` is a table's whose pieces are the caller's to let go (its one holder, or its last), and
    /// `keep` is at most its count.
    #[inline(never)]
    unsafe fn let_go_past(head: NonNull<BlockHead>, keep: usize) {
        let table = core::mem::ManuallyDrop::new(Self::headed(head));
        let held = table.count_word().read();
        table.count_word().write(keep);
        core::ptr::drop_in_place(core::ptr::slice_from_raw_parts_mut(
            table.pieces_at().add(keep),
            held.wrapping_sub(keep),
        ));
    }

    /// Where the contents start.
    pub fn contents(&self) -> *mut u8 {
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
    ///
    /// # Safety
    /// The table `cell` was named by counts by an atomic, as every table a link reads payloads into
    /// does, and the read that lent the payload holds the buffer until this returns.
    // Out of line: one body for a clone and for a sample kept, neither of which a Push handed runs.
    #[inline(never)]
    pub unsafe fn share_of_cell(cell: PayloadCell<'_>, at: *const u8) -> Option<Self> {
        // SAFETY: the caller's: the table counts by the core's atomic, as `AtomicBool` does.
        let head = unsafe { cell.head::<AtomicBool>(at) }?;
        // The cell is named while the read that lent it holds a count of the buffer, so the
        // borrowed head counts one more holder and is not let go of here.
        core::mem::ManuallyDrop::new(Self::headed(head.cast())).share()
    }

    /// The receive buffer this holds a share of, as a sample that keeps the share names it.
    pub fn payload_cell(&self) -> PayloadCell<'static> {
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
    pub fn share(&self) -> Option<Self> {
        let refs = &self.head().refs;
        if ONE_THREAD_LETS_GO {
            let held = refs.load(Ordering::Relaxed);
            if held > isize::MAX as usize {
                return None;
            }
            refs.store(held.saturating_add(1), Ordering::Relaxed);
            return Some(Self::headed(self.head));
        }
        let before = refs.fetch_add(1, Ordering::Relaxed);
        if before > isize::MAX as usize {
            refs.fetch_sub(1, Ordering::Relaxed);
            return None;
        }
        Some(Self::headed(self.head))
    }

    /// Whether this is the block's one holder.
    fn is_unique(&self) -> bool {
        self.head().refs.load(Ordering::Acquire) == 1
    }
}

impl<M: PayloadMemory> Drop for Block<M> {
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
        let last = if ONE_THREAD_LETS_GO {
            let held = refs.load(Ordering::Relaxed);
            refs.store(held.wrapping_sub(1), Ordering::Relaxed);
            held == 1 && !receive
        } else if receive {
            refs.sub();
            false
        } else {
            refs.let_go()
        };
        if !last {
            return;
        }
        if M::SLOTS && self.is_reserved() {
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
            unsafe { Self::let_go_past(self.head, 0) };
        }
        // SAFETY: the block was taken with `bytes` bytes and no holder is left.
        unsafe { M::give_back(self.head.cast::<u8>(), bytes) };
    }
}

/// Behind a `z_owned_bytes_t`, in the value's own words: a payload of ONE PIECE or a CHAIN of them,
/// as zenoh-pico's `_z_bytes_t` is a vector of slices.
///
/// - One piece: `start` and the size, in the block it holds a share of, in its lender's bytes
///   ([`ByteBuf::lent`], [`ByteBuf::standing`]), or none. Every payload a door makes from the
///   caller's bytes, a received one and an empty one is this, as zenoh-pico's is one slice or none.
/// - A chain ([`MARKED`]): its block is its table (`Block::table_for`), a block of the payload
///   pools holding the count of its pieces and the pieces, each a payload of one piece holding a
///   share of its own block. A writer's append moves a payload's pieces in
///   ([`ChainWriter::append`]), so three payloads appended are three pieces a program walks with
///   `z_bytes_get_slice_iterator`, as it walks zenoh-pico's three slices, and no byte is copied to
///   join them.
///
/// The payload is three words, so the owned bytes value holds it in its own words
/// (`store_bytes`) and needs no place of its own: making, moving and letting one go
/// takes no lock.
///
/// A clone SHARES the block, a chain's table and with it its pieces ([`ByteBuf::try_clone`]), as
/// pico's `z_bytes_clone` shares the slices; a copy is asked for by name ([`ByteBuf::copied`]), and
/// a writer that writes into shared or aliased bytes copies them first. A LENT payload
/// ([`ByteBuf::lent`]) has no block to share, so its clone is a copy; one over bytes that no
/// deleter releases ([`ByteBuf::standing`]) reads on where they lie. Every one that takes a block
/// can be refused one ([`NoRoom`]).
#[repr(C)]
pub struct ByteBuf<M: PayloadMemory> {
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
    block: Option<Block<M>>,
}

/// Set in `ByteBuf::extent` of a payload whose block, or whose want of one, says more than its
/// words do. One that holds a block is a chain, the block its table; one that holds none reads bytes
/// that stand for as long as any holder reads them ([`ByteBuf::standing`]), where a lent one's stand
/// until it is let go of. A chain always holds its table, so the two never meet in one payload.
pub const MARKED: usize = 1 << (usize::BITS - 1);

/// The most bytes a payload counts beside its mark: the most any object has (`isize::MAX`). A longer
/// length is refused where one is given or counted: kept, its high bit would read as the mark.
pub const LEN_MAX: usize = !MARKED;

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

// SAFETY: a lent payload's bytes are its lender's, valid and unchanged for as long as the payload
// lives (`ByteBuf::lent`); nothing writes through `start` but the one holder of an own block
// ([`Block::write`]), so the pointer is shared between threads exactly as the lender's reference
// or the block would be. A block is `Send` and `Sync` on its own.
unsafe impl<M: PayloadMemory> Send for ByteBuf<M> {}
unsafe impl<M: PayloadMemory> Sync for ByteBuf<M> {}

/// The pieces of a payload, each a payload of one piece, as a run of bytes walks them
/// ([`ByteBuf::lend_run`]), and how many bytes they are.
struct PieceWalk<'a, M: PayloadMemory>(&'a [ByteBuf<M>], usize);

impl<M: PayloadMemory> wz_session_core::byte_run::RunWalk for PieceWalk<'_, M> {
    fn len(&self) -> usize {
        self.1
    }

    fn each(&self, mut f: wz_session_core::byte_run::WalkBytes<'_>) {
        for piece in self.0 {
            f.call(piece.one());
        }
    }
}

/// What one walk of a payload's pieces reads (`ByteBuf::read`): it passes `skip` pieces, or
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

impl<M: PayloadMemory> core::fmt::Debug for ByteBuf<M> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ByteBuf")
            .field("len", &self.size())
            .field("pieces", &self.pieces())
            .finish()
    }
}

impl<M: PayloadMemory> Default for ChainWriter<M> {
    fn default() -> Self {
        Self::new()
    }
}

impl<M: PayloadMemory> Default for ByteBuf<M> {
    fn default() -> Self {
        Self::new()
    }
}

/// Where the bytes of `block` start, dangling for an alias of none.
fn block_start<M: PayloadMemory>(block: &Block<M>) -> NonNull<u8> {
    NonNull::new(block.span().0.cast_mut()).unwrap_or(NonNull::dangling())
}

impl<M: PayloadMemory> ByteBuf<M> {
    /// Where the three words of a payload lie: its start, its size and its block, which an ABI whose
    /// owned value is the payload holds its layout to.
    pub const START_AT: usize = core::mem::offset_of!(Self, start);
    pub const EXTENT_AT: usize = core::mem::offset_of!(Self, extent);
    pub const BLOCK_AT: usize = core::mem::offset_of!(Self, block);

    /// The block word of the payload at `at`, which says whether it holds a block whatever the words
    /// before it say.
    ///
    /// # Safety
    /// `at` is the first of three words a payload was stored in, whose block word is whole.
    pub unsafe fn block_word(at: *mut Self) -> *mut Option<Block<M>> {
        // SAFETY: the caller's: the word lies in the three.
        unsafe { core::ptr::addr_of_mut!((*at).block) }
    }

    /// An empty payload, of no piece, which holds no block. It starts at no place, dangling and not
    /// null, so its first word says it is one: a door that shows a program its start shows what that
    /// type says of no bytes in the place of it.
    pub const fn new() -> Self {
        Self {
            start: NonNull::dangling(),
            extent: 0,
            block: None,
        }
    }

    /// Where a string the library made of no bytes starts: a terminator, so it is a C string though
    /// it holds no block, and one address, so a door tells it from a string over a caller's buffer.
    pub const EMPTY_TEXT: NonNull<u8> = NonNull::from_ref(&TERMINATOR).cast::<u8>();

    /// The empty payload as a string holds it, whose own start is the C string a program reads.
    pub const fn empty_text() -> Self {
        Self {
            start: Self::EMPTY_TEXT,
            extent: 0,
            block: None,
        }
    }

    /// The first `len` bytes of `block`, which this payload holds a share of.
    fn over(block: Block<M>, len: usize) -> Self {
        Self {
            start: block_start(&block),
            extent: len,
            block: Some(block),
        }
    }

    /// The `len` bytes `fill` writes in a block of their own, handed to it zero.
    pub fn filled(len: usize, fill: impl FnOnce(&mut [u8])) -> Result<Self, NoRoom> {
        let block = Block::zeroed(len).ok_or(NoRoom)?;
        // SAFETY: a new block, of one holder, whose first `len` bytes are written, lent only for
        // the call, which the block outlives.
        fill(unsafe { core::slice::from_raw_parts_mut(block.contents(), len) });
        Ok(Self::over(block, len))
    }

    /// Where the bytes of a payload of one piece start, its share of their block kept by that
    /// address alone until [`Block::of_start`] takes it over.
    pub fn into_start(self) -> NonNull<u8> {
        core::mem::ManuallyDrop::new(self).start
    }

    /// A payload holding a copy of `bytes` in a block of its own. Never inlined: every door that
    /// copies the caller's bytes into a payload, a slice or a string calls this one body.
    #[inline(never)]
    pub fn copy_of(bytes: &[u8]) -> Result<Self, NoRoom> {
        // SAFETY: the lent payload is let go before this returns, and `bytes` outlive it.
        unsafe { Self::lent(bytes) }.copy_range(0, bytes.len(), false)
    }

    /// A payload holding each of `parts` copied one after another in one block of its own: a
    /// message a sender writes in parts, a header beside a chunk lent from the caller's bytes,
    /// made one payload with no area to join them in first, and a one-shot serialization's length
    /// beside its run.
    pub fn copy_of_parts(parts: &[&[u8]]) -> Result<Self, NoRoom> {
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
    pub unsafe fn aliased(start: *const u8, len: usize, release: Release) -> Result<Self, NoRoom> {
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
    pub unsafe fn standing(start: NonNull<u8>, len: usize) -> Self {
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
    pub unsafe fn lent(bytes: &[u8]) -> Self {
        Self {
            start: NonNull::from(bytes).cast::<u8>(),
            extent: bytes.len(),
            block: None,
        }
    }

    /// The payload that takes over what an owned slice or string held. One with no block describes
    /// bytes no deleter releases, so it stands.
    pub fn taken_over(mut self) -> Self {
        if self.block.is_none() {
            self.extent |= MARKED;
        }
        self
    }

    /// Leave a payload that describes bytes no deleter releases ([`Self::standing`]) to an owned slice
    /// or string, whose view reads the extent as a length, `len`: it is marked as standing once a
    /// payload takes it over ([`Self::taken_over`]).
    #[inline(always)]
    pub fn read_as_length(&mut self, len: usize) {
        self.extent = len;
    }

    /// A lent payload ([`Self::lent`]) whose bytes lie in the receive buffer `cell` names, when one
    /// is named: its clone takes a share of that buffer ([`Self::try_clone`]) and copies no byte.
    /// The payload counts no share of its own, so it is never dropped: it is read where its marshal
    /// holds it, as every lent payload is. Its block word is the cell's, which is no head where it
    /// names a table: only a clone reads it, and one of no bytes takes no share.
    ///
    /// # Safety
    /// As [`Self::lent`]; and the bytes lie in the buffer `cell` names, which the read that lent
    /// them holds until the payload is let go, with the table the cell names in its place, which
    /// counts by an atomic ([`Block::share_of_cell`]).
    pub unsafe fn lent_in(
        bytes: &[u8],
        cell: Option<PayloadCell<'_>>,
    ) -> core::mem::ManuallyDrop<Self> {
        core::mem::ManuallyDrop::new(Self {
            start: NonNull::from(bytes).cast::<u8>(),
            extent: bytes.len(),
            block: cell.map(|cell| Block::headed(cell.word().cast::<BlockHead>())),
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
        block: Option<&Block<M>>,
        start: *const u8,
        like: &ByteBuf<M>,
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
    fn table(&self) -> Option<&Block<M>> {
        self.block.as_ref().filter(|_| self.extent & MARKED != 0)
    }

    /// Whether the payload's bytes stand for as long as any holder reads them, with no block to
    /// share ([`MARKED`]).
    pub fn stands(&self) -> bool {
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
    fn piece_bufs(&self) -> &[ByteBuf<M>] {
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
    pub fn lend_run<R>(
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
    pub fn len(&self) -> usize {
        self.size()
    }

    /// Whether the payload is of no byte.
    pub fn is_empty(&self) -> bool {
        self.size() == 0
    }

    /// How many pieces the payload is made of: none for an empty one.
    pub fn pieces(&self) -> usize {
        self.piece_bufs().len()
    }

    /// The bytes of piece `idx`, or `None` past the last: what `z_bytes_slice_iterator_next`
    /// yields.
    pub fn piece(&self, idx: usize) -> Option<&[u8]> {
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
    pub fn flat(&self) -> Option<&[u8]> {
        debug_assert!(
            self.table().is_none() || self.piece_bufs().len() > 1,
            "a payload's table holds two pieces or more"
        );
        self.table().is_none().then(|| self.one())
    }

    /// The bytes of a payload of one piece or none, for a test that reads one.
    #[cfg(any(test, feature = "test-doors"))]
    pub fn as_slice(&self) -> &[u8] {
        let flat = self.flat();
        assert!(flat.is_some(), "a payload of one piece");
        flat.unwrap_or_default()
    }

    /// Copy the payload's bytes from `at` to `out`, at most `max` of them, piece after piece, and
    /// answer how many: fewer where the payload ends first. The one copy out of a payload: a
    /// reader's, a deserializer's and a join's.
    ///
    /// # Safety
    /// `out` is valid for writes of `max` bytes and lies apart from the payload's bytes.
    #[inline(never)]
    pub unsafe fn copy_to(&self, at: usize, out: *mut u8, max: usize) -> usize {
        let mut reading = Reading::new(at, false, out, max);
        self.read(&mut reading);
        reading.copied
    }

    /// The `len` bytes at `at` in a block of their own, as a payload of one piece: as many of them
    /// as there are, and a string's NUL after them where `terminated`, which the payload does not
    /// count. The copy a constructor makes of the caller's bytes, an extraction
    /// (`z_bytes_to_slice`, `z_bytes_to_string`, each in one walk of a chain's pieces as
    /// zenoh-pico's `_z_bytes_to_buf`), a lent payload's clone and a join.
    /// A copy of no bytes is the empty payload, a string's the empty text ([`Self::empty_text`]).
    #[inline(never)]
    pub fn copy_range(&self, at: usize, len: usize, terminated: bool) -> Result<Self, NoRoom> {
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
    pub fn joined(&self, at: usize, len: usize) -> Result<Joined<'_, M>, NoRoom> {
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
    #[inline(never)]
    pub fn try_clone(&self) -> Result<Self, NoRoom> {
        let block = match &self.block {
            Some(block) => match block.by_table() {
                // No byte is to be read where it lies, so none keeps a receive buffer from its
                // link.
                None if self.extent == 0 && block.is_receive() => return self.copied(),
                None => Some(block.share().ok_or(NoRoom)?),
                Some(_) if self.extent == 0 => return self.copied(),
                // SAFETY: the caller of `lent_in`, who lent the payload with this cell, holds its
                // buffer until the payload is let go.
                Some(cell) => match unsafe { Block::share_of_cell(cell, self.start.as_ptr()) } {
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
    fn into_block(mut self) -> Result<Option<Block<M>>, NoRoom> {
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
    pub fn copied(&self) -> Result<Self, NoRoom> {
        self.copy_range(0, self.size(), false)
    }

    /// Make the payload, of `have` pieces, a chain whose table is its own, of this one holder, with
    /// room for `want` pieces, its pieces and its bytes as they were: the table it has when that is
    /// so, else a new one its pieces are moved into from a table of its own, shared into from one it
    /// shares, or, for a payload of one piece, which is moved in as the first. Refused, the payload
    /// is as it was. The one body that makes or grows a table, which a write and an append both call.
    #[inline(never)]
    fn own_table(&mut self, have: usize, want: usize) -> Result<&Block<M>, NoRoom> {
        let ready = self
            .table()
            .is_some_and(|table| table.is_unique() && table.capacity() >= want);
        if !ready {
            let size = self.size();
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
/// one yet, or an append came after it (`ChainWriter::room`).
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
pub struct ChainWriter<M: PayloadMemory> {
    chain: ByteBuf<M>,
    /// The bytes the last piece still takes, or `CLOSED`.
    room: usize,
}

impl<M: PayloadMemory> ChainWriter<M> {
    /// An empty writer (pico `_z_bytes_writer_empty`).
    pub fn new() -> Self {
        Self {
            chain: ByteBuf::new(),
            room: CLOSED,
        }
    }

    /// A writer whose bytes are `chain`'s, whose last piece the next write leaves as it is, as
    /// pico's `_z_bytes_writer_from_bytes` starts with no cache.
    #[cfg(any(test, feature = "test-doors"))]
    pub fn of(chain: ByteBuf<M>) -> Self {
        Self {
            chain,
            room: CLOSED,
        }
    }

    /// The payload written (pico `_z_bytes_writer_finish`). A table left with one piece, by an
    /// append to an empty writer or a write cut back to its first piece, is let go and the piece
    /// is the payload, so a payload with a table is a chain of two or more ([`ByteBuf::flat`]).
    pub fn finish(self) -> ByteBuf<M> {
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
    /// Refused for a block, the writer's bytes are as they were (`Self::cut_back`), where
    /// zenoh-pico's keeps what it wrote before the refusal. The one body every door that writes
    /// into a writer or a serializer ends in.
    #[inline(never)]
    pub fn write_all(&mut self, bytes: &[u8]) -> Result<(), NoRoom> {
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
    /// room of its cut (`Self::cut`).
    fn open(&mut self, left: usize) -> Result<(), NoRoom> {
        let held = self.chain.piece_bufs().len();
        let full = (self.room != CLOSED).then(|| self.last_len().saturating_add(self.room));
        let cut = Self::cut(full, left).ok_or(NoRoom)?;
        let piece = ByteBuf::over(Block::with_room(cut, 0).ok_or(NoRoom)?, 0);
        if held == 0 {
            self.chain = piece;
        } else {
            let table = self.chain.own_table(held, held.wrapping_add(1))?;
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
                    Block::<M>::let_go_past(table.head, kept);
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
    fn last(&self) -> Option<&ByteBuf<M>> {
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
    fn last_mut(&mut self) -> &mut ByteBuf<M> {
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
    pub fn append(&mut self, mut other: ByteBuf<M>) -> Result<(), NoRoom> {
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
            let table = self.chain.own_table(had, want)?;
            // SAFETY: the table is this holder's alone, with room for `want` pieces; refused, the
            // shares past the writer's own pieces are let go once.
            if unsafe { table.take_in(had, &mut other) }.is_err() {
                // SAFETY: as above.
                unsafe { Block::<M>::let_go_past(table.head, had) };
                return Err(NoRoom);
            }
            self.chain.extent = size | MARKED;
        }
        self.room = CLOSED;
        Ok(())
    }
}

/// A writer's bytes, read as its payload's, for a test that reads what it wrote.
#[cfg(any(test, feature = "test-doors"))]
impl<M: PayloadMemory> core::ops::Deref for ChainWriter<M> {
    type Target = ByteBuf<M>;

    fn deref(&self) -> &ByteBuf<M> {
        &self.chain
    }
}

/// A payload's bytes in one slice for a reader that takes them only so ([`ByteBuf::joined`]):
/// where they lie, or joined into a payload of one piece of their own.
pub enum Joined<'a, M: PayloadMemory> {
    /// The bytes where they lie, in one piece of the payload.
    Lies(&'a [u8]),
    /// The bytes copied into a block of their own.
    Copied(ByteBuf<M>),
}

impl<M: PayloadMemory> Joined<'_, M> {
    /// The bytes as a payload of one piece of their own: the one copied, or a copy of those that
    /// lie in the payload.
    pub fn into_owned(self) -> Result<ByteBuf<M>, NoRoom> {
        match self {
            Self::Lies(bytes) => ByteBuf::copy_of(bytes),
            Self::Copied(buf) => Ok(buf),
        }
    }
}

impl<M: PayloadMemory> core::ops::Deref for Joined<'_, M> {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        match self {
            Self::Lies(bytes) => bytes,
            Self::Copied(buf) => buf.one(),
        }
    }
}

/// What [`ByteBuf::EMPTY_TEXT`] names.
static TERMINATOR: u8 = 0;

impl<M: PayloadMemory> ByteBuf<M> {
    /// The payload an owned slice or string keeps of `self`: one piece over a block of its own
    /// from its start, as zenoh-pico's slice holds its own allocation, so its size is its whole
    /// extent and its view reads it as a length. A lent payload's bytes, a part of a block that
    /// holds more and a chain's are copied into a block of their own first; an empty one holds
    /// none.
    pub fn kept(self) -> Result<Self, NoRoom> {
        let len = self.size();
        Ok(match self.into_block()? {
            Some(block) => Self::over(block, len),
            None => Self::new(),
        })
    }

    /// A string of the bytes of `parts` in order, in a block of its own followed by the NUL a C
    /// caller treating `z_string_data` as a C string relies on, which the payload does not count;
    /// an empty one is the empty text ([`Self::empty_text`]).
    pub fn text_of(parts: &[&[u8]]) -> Result<Self, NoRoom> {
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

#[cfg(any(test, feature = "test-doors"))]
impl<M: PayloadMemory> Block<M> {
    /// How many hold this block.
    pub fn holders(&self) -> usize {
        self.head().refs.load(Ordering::Relaxed)
    }

    /// Count `holders` of this block, whoever holds it, and answer how many were counted: how a
    /// test reaches the count past which a share is refused.
    pub fn count_holders(&self, holders: usize) -> usize {
        self.head().refs.swap(holders, Ordering::Relaxed)
    }
}

#[cfg(any(test, feature = "test-doors"))]
impl<M: PayloadMemory> ByteBuf<M> {
    /// How many hold the block this payload holds a share of; none for a payload with no block.
    pub fn holders(&self) -> usize {
        self.block.as_ref().map_or(0, Block::holders)
    }

    /// The block the payload holds a share of.
    pub fn block(&self) -> Option<&Block<M>> {
        self.block.as_ref()
    }

    /// Where its bytes start, as the payload reaches them: past its payload too, to the terminator
    /// a string's block holds.
    pub fn start(&self) -> *const u8 {
        self.start.as_ptr().cast_const()
    }

    /// The size word, its marks among it.
    pub fn extent(&self) -> usize {
        self.extent
    }
}

#[cfg(test)]
mod tests;
