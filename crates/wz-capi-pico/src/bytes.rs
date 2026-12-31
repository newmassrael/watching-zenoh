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

use crate::prelude::*;

use crate::abi::{
    z_loaned_bytes_t, z_loaned_slice_t, z_loaned_string_t, z_moved_bytes_t, z_moved_slice_t,
    z_moved_string_t, z_owned_bytes_t, z_owned_slice_t, z_owned_string_t, z_view_slice_t,
    z_view_string_t,
};
use crate::ffi::{guard_val, guarded};
use crate::result::{ZResult, Z_ERR_NULL, Z_OK};

#[cfg(any(test, feature = "placed-channels"))]
pub(crate) use wz_capi_port::payload::HEAD;
use wz_capi_port::payload::{InArena, PayloadMemory, Place, LEN_MAX};
pub(crate) use wz_capi_port::payload::{NoRoom, Release};

/// The memory this library's payload blocks come from: the process pools' payload arena.
pub(crate) enum Pools {}

// SAFETY: the pools hand out blocks of the arena's own allocator, whose region stands while any of
// them is out; a test's are of an arena of the same shape.
unsafe impl PayloadMemory for Pools {
    const SLOTS: bool = cfg!(feature = "placed-channels");

    #[inline]
    fn take(bytes: usize, kind: usize) -> Option<NonNull<u8>> {
        #[cfg(test)]
        if let Some(answer) = wz_capi_port::payload::test_arena::taken(bytes, kind) {
            return answer;
        }
        crate::process_pool::take_block(bytes, kind).map(|(at, _)| at)
    }

    #[inline]
    unsafe fn give_back(at: NonNull<u8>, _: usize) {
        // A pool's block is found by its address.
        let given = crate::process_pool::give_back(at);
        #[cfg(test)]
        if !given {
            // SAFETY: a block no pool holds is one a test's own arena took.
            let in_arena = unsafe { wz_capi_port::payload::test_arena::given_back(at) };
            debug_assert!(in_arena, "a test's block goes back to its own arena");
            return;
        }
        debug_assert!(given, "a payload block goes back to the pool it lies in");
    }
}

/// A holder's share of a block of the pools, behind the owned values this library hands out.
pub(crate) type Block = wz_capi_port::payload::Block<Pools>;
pub(crate) type ByteBuf = wz_capi_port::payload::ByteBuf<Pools>;
pub(crate) type ChainWriter = wz_capi_port::payload::ChainWriter<Pools>;
#[cfg(feature = "placed-channels")]
pub(crate) type Claim = wz_capi_port::payload::Claim<Pools>;
#[cfg(feature = "placed-channels")]
pub(crate) type Reservation = wz_capi_port::payload::Reservation<Pools>;

/// The code a door answers for a refusal of the payload pools or of the heap.
pub(crate) const fn no_room_code(_: NoRoom) -> ZResult {
    crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY
}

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
}

impl Place<Pools> for LayIn<'_> {
    /// `None` when the arena has none free, or the slot is too short, which its claim records and
    /// keeps; never a block of the arena in a slot's place.
    #[inline]
    fn block(self, room: usize) -> Option<Block> {
        #[cfg(feature = "placed-channels")]
        if let Some(claim) = self.slot {
            return claim.block(room);
        }
        InArena.block(room)
    }
}

/// The parts of a value kept past its callback, laid in one block ([`Block::laid`]).
// Out of line where a reply may be lent walked, which only a cache of the session's own lends:
// a kept sample, a kept query and such a reply lay their parts through this one body.
#[cfg_attr(feature = "advanced", inline(never))]
pub(crate) fn lay_parts(
    parts: &[&ByteBuf],
    starts: &mut [*const u8],
    into: LayIn<'_>,
) -> Option<Block> {
    Block::laid(parts, starts, into)
}

// --- payloads -------------------------------------------------------------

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

/// Lend `use_area` an area of `len` bytes, zeroed, in a block of the payload pools, given back when
/// it returns: room for a text whose length is known only once it has been counted
/// (`wz_session_core::text_out::SliceText`), which no frame of the caller's stack is sized for.
/// `NoRoom` when there is no block that large.
#[cfg(feature = "admin-space")]
pub(crate) fn lend_area<R>(len: usize, use_area: impl FnOnce(&mut [u8]) -> R) -> Result<R, NoRoom> {
    Block::lend_room(len, use_area).ok_or(NoRoom)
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

// An owned slice and an owned string are a payload of one piece in the value's own words, its start
// and its size the two words of the loaned view `z_slice_loan` and `z_string_loan` hand out
// (`z_loaned_slice_t`, `z_loaned_string_t`), its block the third, the fourth null. A slice's
// and a string's are one layout, so one store, one release and one loan serve both.
const _: () = assert!(
    core::mem::size_of::<z_owned_slice_t>() == core::mem::size_of::<z_owned_string_t>()
        && core::mem::size_of::<ByteBuf>() < core::mem::size_of::<z_owned_slice_t>()
        && core::mem::align_of::<ByteBuf>() <= core::mem::align_of::<z_owned_slice_t>()
        && ByteBuf::START_AT == core::mem::offset_of!(z_loaned_slice_t, _start)
        && ByteBuf::EXTENT_AT == core::mem::offset_of!(z_loaned_slice_t, _len)
        && core::mem::size_of::<z_loaned_slice_t>() == core::mem::size_of::<z_loaned_string_t>()
        && core::mem::offset_of!(z_loaned_slice_t, _start)
            == core::mem::offset_of!(z_loaned_string_t, _start)
        && core::mem::offset_of!(z_loaned_slice_t, _len)
            == core::mem::offset_of!(z_loaned_string_t, _len)
);

// An owned payload is its payload's three words and a fourth, the borrow tag
// (`crate::abi::HandleOwnership`), so a payload is placed, moved and let go of in the value itself.
const _: () = {
    assert!(core::mem::size_of::<ByteBuf>() == core::mem::size_of::<[usize; 3]>());
    assert!(ByteBuf::START_AT == 0);
    assert!(ByteBuf::EXTENT_AT == core::mem::size_of::<usize>());
    assert!(ByteBuf::BLOCK_AT == core::mem::size_of::<[usize; 2]>());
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
    unsafe { core::ptr::drop_in_place(ByteBuf::block_word(block.cast::<ByteBuf>())) };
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
    // A slice of no bytes starts nowhere, so its mark says it is one ([`empty_slice`]).
    !obj.is_null() && ((*obj).handle.addr() | (*obj)._pad[EMPTY_MARK_AT].addr()) != 0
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
            crate::bytes::no_room_code(no_room)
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

/// Which word past an owned slice's start says that the slice is one of no bytes: a payload's borrow
/// tag, which no slice has.
const EMPTY_MARK_AT: usize = 2;

/// Make at `dst` the slice the library holds no bytes in. It starts at null, as zenoh-pico's does
/// (`vendor/zenoh-pico/include/zenoh-pico/collections/slice.h` @
/// `static inline _z_slice_t _z_slice_null(void) { return (_z_slice_t){0}; }`), which a program may ask
/// for an empty value by and `z_slice_data` reads as it lies, and a mark of its own, which
/// `z_internal_slice_check` reads, says it is no null value. `deleter` and `context` are what a
/// program handed with a null buffer: the slice owes them as one of some bytes does, in the block a
/// payload over that buffer keeps them in. `Z_OK`; `_Z_ERR_SYSTEM_OUT_OF_MEMORY`, `dst` null, when
/// there was no such block.
///
/// # Safety
/// `dst` is valid and writable.
#[cold]
#[inline(never)]
unsafe fn empty_slice(
    dst: *mut z_owned_slice_t,
    deleter: Option<unsafe extern "C" fn(*mut c_void, *mut c_void)>,
    context: *mut c_void,
) -> ZResult {
    let none = core::ptr::null();
    let stored = slice_from(dst.cast(), none, 0, deleter, context, SliceMode::BYTES_TAKE);
    if stored == Z_OK {
        (*dst).handle = core::ptr::null_mut();
        (*dst)._pad[0] = core::ptr::null_mut();
        (*dst)._pad[EMPTY_MARK_AT] = core::ptr::without_provenance_mut(1);
    }
    stored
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
    // An empty slice's mark lies past every word of the payload a slice holds.
    assert!(mem::offset_of!(z_owned_slice_t, _pad) == mem::size_of::<*mut c_void>());
    assert!(mem::size_of::<ByteBuf>() <= mem::size_of::<[*mut c_void; 1 + EMPTY_MARK_AT]>());
    assert!(mem::size_of::<z_owned_string_t>() == mem::size_of::<z_owned_bytes_t>());
    assert!(mem::align_of::<z_owned_string_t>() == mem::align_of::<z_owned_bytes_t>());
    assert!(mem::offset_of!(z_owned_string_t, _pad) == mem::offset_of!(z_owned_bytes_t, _pad));
};

/// Whether the owned slice or string at `obj` holds a block, read in its block word whatever its
/// view says.
///
/// # Safety
/// `obj` is a valid owned slice or string.
#[cfg(test)]
unsafe fn holds_block(obj: *const z_owned_slice_t) -> bool {
    // SAFETY: the caller's; the block word alone is read, never the view before it.
    unsafe { (*ByteBuf::block_word(obj.cast_mut().cast::<ByteBuf>())).is_some() }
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
/// null; an empty one for a null value, as zenoh-pico reads a null slice as one of no bytes, and for
/// one whose view a take from a loan emptied, its block let go with the value's drop.
///
/// # Safety
/// `obj` is a valid, writable owned slice or string.
unsafe fn take_run(obj: *mut z_owned_slice_t) -> ByteBuf {
    if (*obj).handle.is_null() {
        return ByteBuf::new();
    }
    let run = obj.cast::<ByteBuf>().read();
    *obj = z_owned_slice_t::null_value();
    run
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
    guarded(|| {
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
            if !terminated {
                // A slice's writable loan is of an owned slice or a view, each of four words: what it is
                // of is no value any more, a slice of no bytes among them.
                (*src.cast::<z_owned_slice_t>())._pad[EMPTY_MARK_AT] = core::ptr::null_mut();
            }
        }
        rc
    })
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
    slice_door(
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

/// [`slice_from`] as the whole answer of a door.
///
/// # Safety
/// As [`slice_from`]'s.
unsafe fn slice_door(
    out: *mut c_void,
    data: *const u8,
    len: usize,
    deleter: Option<unsafe extern "C" fn(*mut c_void, *mut c_void)>,
    context: *mut c_void,
    mode: SliceMode,
) -> ZResult {
    guarded(|| slice_from(out, data, len, deleter, context, mode))
}

/// Put in `dst` a slice, or a `text` a string's terminator ends, of the `len` bytes of `from` at
/// `at`: a copy in a block of its own, as zenoh-pico's is. `Z_OK`; `_Z_ERR_SYSTEM_OUT_OF_MEMORY`,
/// `dst` null, when there was no room for its bytes.
pub(crate) unsafe fn store_copied(
    dst: *mut z_owned_slice_t,
    from: &ByteBuf,
    at: usize,
    len: usize,
    text: bool,
) -> ZResult {
    if len == 0 && !text {
        return empty_slice(dst, None, core::ptr::null_mut());
    }
    store_bytes(dst.cast(), from.copy_range(at, len, text))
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

/// Which constructor of a payload, a slice or a string [`slice_from`] runs, as a row of facts its
/// one body reads: what it makes, whether it copies its source or describes it (a view, a static
/// alias, or the caller's buffer taken with its deleter), and how it reads it (counted, or up to its
/// NUL). Which null source is refused follows from the last: a null text always, as zenoh-pico
/// measures it with `strlen`, and a null buffer unless it counts no bytes, which is an empty value
/// (`vendor/zenoh-pico/include/zenoh-pico/collections/slice.h` @
/// `static inline _z_slice_t _z_slice_alias_buf(const uint8_t *p, size_t len) {`). A value of three
/// bytes, so a shell hands it in a register.
#[derive(Clone, Copy)]
pub(crate) struct SliceMode {
    makes: Makes,
    copies: bool,
    nul: bool,
}

impl SliceMode {
    /// A row of the table.
    const fn row(makes: Makes, copies: bool, nul: bool) -> Self {
        Self { makes, copies, nul }
    }

    /// `z_bytes_copy_from_buf`: a null buffer of some length is refused, as zenoh-pico holds a
    /// slice it copies to have bytes where it has a length
    /// (`vendor/zenoh-pico/src/collections/slice.c` @
    /// `assert(src->len == 0 || src->start != NULL);`).
    const BYTES_COPY: Self = Self::row(Makes::Bytes, true, false);
    /// `z_bytes_copy_from_str`.
    const BYTES_COPY_STR: Self = Self::row(Makes::Bytes, true, true);
    /// `z_bytes_from_buf`: the payload describes the source; a null buffer of some length is
    /// refused, as `z_bytes_from_static_buf` refuses it.
    const BYTES_TAKE: Self = Self::row(Makes::Bytes, false, false);
    /// `z_bytes_from_static_str`: the payload describes the source and never frees it.
    const BYTES_STATIC_STR: Self = Self::row(Makes::Bytes, false, true);
    /// `z_bytes_from_str`: the payload describes the source.
    const BYTES_TAKE_STR: Self = Self::row(Makes::Bytes, false, true);
    /// `z_slice_copy_from_buf`.
    const SLICE_COPY: Self = Self::row(Makes::Slice, true, false);
    /// `z_slice_from_buf`: the slice describes the source.
    const SLICE_TAKE: Self = Self::row(Makes::Slice, false, false);
    /// `z_view_slice_from_buf`.
    const SLICE_VIEW: Self = Self::row(Makes::SliceView, false, false);
    /// `z_string_copy_from_substr`.
    const STRING_COPY: Self = Self::row(Makes::String, true, false);
    /// `z_string_copy_from_str`: a null text is refused, as zenoh-pico measures it with `strlen`
    /// (`vendor/zenoh-pico/src/collections/string.c` @
    /// `s._slice = _z_slice_copy_from_buf((uint8_t *)value, strlen(value));`).
    const STRING_COPY_STR: Self = Self::row(Makes::String, true, true);
    /// `z_string_from_str`: the string describes the source.
    const STRING_TAKE_STR: Self = Self::row(Makes::String, false, true);
    /// `z_view_string_from_substr`.
    const STRING_VIEW: Self = Self::row(Makes::StringView, false, false);
    /// `z_view_string_from_str`.
    const STRING_VIEW_STR: Self = Self::row(Makes::StringView, false, true);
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
    guard_val(|| {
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
        let refused = data.is_null() && (mode.nul || len != 0);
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
        // No bytes, and more than any object has, are found by one test of the length's sign, so a
        // value of some bytes asks nothing more for them.
        if refused || len as isize <= 0 {
            if refused || len != 0 {
                // SAFETY: the caller's: `out` is not null, so writable as the value made.
                return unsafe { refuse_source(out.cast(), data) };
            }
            // One over the program's own buffer starts where the program said.
            if matches!(makes, Makes::Slice) && (mode.copies || data.is_null()) {
                // SAFETY: as above.
                // Handed on, to be owed by the slice.
                core::mem::forget(release);
                return unsafe { empty_slice(out.cast(), deleter, context) };
            }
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
                    (*out.cast::<ByteBuf>()).read_as_length(len);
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
pub(crate) unsafe fn bytes_read<'a>(ptr: *const z_loaned_bytes_t) -> Option<&'a ByteBuf> {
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
    slice_door(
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
    slice_door(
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
    slice_door(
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
            Some(buf) => store_copied(dst, buf, 0, buf.len(), false),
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

/// Pointer to a slice's bytes (pico `z_slice_data`), null for one the library made of none, as
/// zenoh-pico's is.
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

/// Pointer to a string's (NUL-terminated) bytes (pico `z_string_data`). A string the library made of
/// no bytes is an empty C string, which a program reads to its end, where zenoh-pico's starts nowhere
/// (cell `z_string_data 1 live-empty`).
#[no_mangle]
pub unsafe extern "C" fn z_string_data(string: *const z_loaned_string_t) -> *const c_char {
    guard_val(|| {
        if string.is_null() {
            return core::ptr::null();
        }
        (*string)._start.cast()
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
    slice_door(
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

/// `true` iff the view slice views no bytes (pico `z_view_slice_is_empty`), as `z_slice_is_empty`
/// answers of the slice it lends. zenoh-pico asks this view for its start alone, so there one of no
/// bytes over a buffer is not empty (cell `z_view_slice_from_buf 3 zero`).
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
/// `z_bytes_slice_iterator_next`). `false` at the end, `out` left as it was; a null iterator is
/// refused with `out` left empty.
#[no_mangle]
pub unsafe extern "C" fn z_bytes_slice_iterator_next(
    iter: *mut z_bytes_slice_iterator_t,
    out: *mut z_view_slice_t,
) -> bool {
    guard_val(|| {
        if iter.is_null() {
            z_view_slice_empty(out);
            return false;
        }
        if out.is_null() {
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
        slice_from(
            bytes.cast(),
            (*slice)._start,
            (*slice)._len,
            None,
            core::ptr::null_mut(),
            SliceMode::BYTES_COPY,
        )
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
            // The payload takes over the slice's storage rather than
            // copying it (pico moves the allocation), so its address is
            // the slice's and an aliased slice's deleter waits for it.
            store_bytes(bytes, Ok(take_run(&mut (*slice)._this).taken_over()))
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
    slice_door(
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
    slice_door(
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
    slice_door(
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
    let _ = crate::ffi::catch(|| {
        if slice.is_null() {
            return Z_ERR_NULL;
        }
        empty_slice(slice, None, core::ptr::null_mut())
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
    let _ = crate::ffi::catch(|| {
        if str_out.is_null() {
            return Z_ERR_NULL;
        }
        store_string(str_out, Ok(ByteBuf::empty_text()))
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
    slice_door(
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
    slice_door(
        str_out.cast(),
        value.cast(),
        len,
        None,
        core::ptr::null_mut(),
        SliceMode::STRING_COPY,
    )
}

/// The slice of no bytes a string the library made of none is read as.
static NO_BYTES: [usize; 2] = [0; 2];

const _: () = {
    use core::mem;
    assert!(mem::size_of_val(&NO_BYTES) == mem::size_of::<z_loaned_slice_t>());
    assert!(mem::align_of::<usize>() == mem::align_of::<z_loaned_slice_t>());
};

/// Reinterpret a loaned string as a loaned slice (pico `z_string_as_slice`).
///
/// A string the library made of no bytes starts at a terminator where a slice of none starts nowhere,
/// so it is read as a slice of the library's own. Of any other the answer is a pointer reinterpretation, not a copy: both loaned forms are the SAME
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
    match str_in.as_ref() {
        Some(text) if text._start == ByteBuf::EMPTY_TEXT.as_ptr().cast_const() => {
            core::ptr::from_ref(&NO_BYTES).cast()
        }
        _ => str_in.cast(),
    }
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
    slice_door(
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
    slice_door(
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
pub(crate) mod block_tests {
    #[cfg(feature = "placed-channels")]
    pub(crate) use wz_capi_port::payload::test_arena::arena_free_bytes;
    pub(crate) use wz_capi_port::payload::test_arena::{blocks_of_an_arena, blocks_refused};

    use super::*;
    use core::sync::atomic::{AtomicUsize, Ordering};

    /// Counts the releases of a caller's buffer.
    unsafe extern "C" fn count_release(_value: *mut c_void, context: *mut c_void) {
        (*context.cast::<AtomicUsize>()).fetch_add(1, Ordering::SeqCst);
    }

    /// Where a payload's bytes start, as the payload reaches them: past its payload too, to the
    /// terminator a string's block holds.
    fn start_of(buf: &ByteBuf) -> *const u8 {
        buf.start()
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
                assert_eq!((start_of(shared), shared.len()), (at, len));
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
            assert!(empty.block().is_none(), "and no block");
            z_bytes_drop(z_bytes_move(&mut buf));
        }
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

    /// What a writer handed one payload whole hands on is read as that piece by every door: the
    /// slice, the text, the clone, the iterator, the contiguous view and a reader of one slice.
    /// Turned red by a writer that hands on a table of one piece (`ChainWriter::finish`), which a
    /// reader of one slice reads as a chain.
    #[test]
    fn a_table_of_one_piece_is_read_as_its_piece_by_every_door() {
        let made = || {
            let mut writer = ChainWriter::new();
            writer
                .append(ByteBuf::copy_of(b"piece").expect("room"))
                .expect("room");
            writer.finish()
        };
        {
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
                .block()
                .and_then(Block::share)
                .expect("a share");
            let watch = block;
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
                Z_OK,
                "a slice moved from is one of no bytes"
            );
            assert!(z_internal_bytes_check(&bytes));
            assert_eq!(z_bytes_len(z_bytes_loan(&bytes)), 0);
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
                .block()
                .and_then(Block::share)
                .expect("a share");
            let watch = block;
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
                (run.extent(), run.pieces()),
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

            let mut empty_src = z_view_slice_t {
                _start: text.as_ptr(),
                _len: 0,
                _pad: [0; 2],
            };
            let mut empty_slice = z_owned_slice_t::null_value();
            assert_eq!(
                z_slice_take_from_loaned(&mut empty_slice, z_view_slice_loan_mut(&mut empty_src)),
                Z_OK
            );
            let empty_view = z_slice_loan(&empty_slice);
            assert_eq!(
                ((*empty_view)._start, (*empty_view)._len),
                (core::ptr::null(), 0)
            );
            let mut empty_string = z_owned_string_t::null_value();
            z_string_empty(&mut empty_string);
            assert_eq!(*z_string_data(z_string_loan(&empty_string)), 0);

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
        let bytes = crate::process_pool::least_arena_bytes();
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
        let Some(block) = payload.block() else {
            panic!("a payload of bytes holds a block");
        };
        assert!(crate::process_pool::lies_in_payloads(
            NonNull::new(block.contents()).expect("a block's place")
        ));
    }
}

#[cfg(test)]
mod slice_from_tests {
    use super::*;
    use core::sync::atomic::{AtomicUsize, Ordering};
    use wz_capi_port::payload::MARKED;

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
        crate::abi::view_bytes(z_slice_data(loaned), z_slice_len(loaned)).unwrap_or_default()
    }

    /// The bytes an owned string holds, its terminator left out.
    unsafe fn string_of(string: &z_owned_string_t) -> &[u8] {
        let loaned = z_string_loan(string);
        crate::abi::view_bytes(z_string_data(loaned).cast::<u8>(), z_string_len(loaned))
            .unwrap_or_default()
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
            assert!(held.block().is_none(), "a payload of them stands");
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
                assert!(held.block().is_none(), "the clone takes no block");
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
    /// a C string, and owes its deleter once, when dropped; a string the library made of no bytes is
    /// a C string too, and a slice it made of none starts nowhere, as zenoh-pico's does, and is a
    /// value all the same. Turned red by the taken string's empty run losing its block (a view of no
    /// text, its deleter run at the call), by a made string that starts nowhere, or by the string's
    /// terminator shown for its slice (`z_string_as_slice`).
    #[test]
    fn an_empty_string_reads_as_a_c_string_and_an_empty_slice_starts_nowhere() {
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
            assert!(z_slice_data(loaned).is_null());
            assert_eq!(z_slice_len(loaned), 0);
            assert!(z_internal_slice_check(&slice));
            z_slice_drop(z_slice_move(&mut slice));

            let mut copied = z_owned_string_t::null_value();
            let empty = z_owned_bytes_t::null_value();
            z_string_empty(&mut string);
            assert_eq!(z_string_copy_from_str(&mut copied, c"".as_ptr()), Z_OK);
            let mut read = z_owned_string_t::null_value();
            assert_eq!(z_bytes_to_string(z_bytes_loan(&empty), &mut read), Z_OK);
            for made in [&mut string, &mut copied, &mut read] {
                let loaned = z_string_loan(made);
                assert_eq!(*z_string_data(loaned), 0, "a C string of no bytes");
                assert!(z_slice_data(z_string_as_slice(loaned)).is_null());
                assert!(z_internal_string_check(made));
                z_string_drop(z_string_move(made));
            }
        }
    }

    /// A slice of no bytes is a value until it is let go of, moved or taken over, and none after: the
    /// mark that says so goes with its words. The CONTROL is a slice of three bytes. Turned red by a
    /// check that reads the start alone, by a drop that leaves a slice with no start as it is, or by
    /// a take that leaves its source's mark (`copy_run`).
    #[test]
    fn an_empty_slice_is_a_value_until_it_is_let_go_of() {
        // SAFETY: values of this frame's own, each let go of once.
        unsafe {
            for bytes in [&b"abc"[..], b""] {
                let make = || {
                    let mut slice = z_owned_slice_t::null_value();
                    let (at, len) = (bytes.as_ptr(), bytes.len());
                    assert_eq!(z_slice_copy_from_buf(&mut slice, at, len), Z_OK);
                    assert!(z_internal_slice_check(&slice), "{bytes:?}");
                    slice
                };
                let mut slice = make();
                z_slice_drop(z_slice_move(&mut slice));
                assert!(!z_internal_slice_check(&slice), "dropped, {bytes:?}");

                let mut slice = make();
                let mut taken = z_owned_slice_t::null_value();
                z_slice_take(&mut taken, z_slice_move(&mut slice));
                assert!(!z_internal_slice_check(&slice), "moved from, {bytes:?}");
                assert!(z_internal_slice_check(&taken), "moved into, {bytes:?}");

                let mut slice = make();
                let mut copied = z_owned_slice_t::null_value();
                let lent = z_slice_loan_mut(&mut slice);
                assert_eq!(z_slice_take_from_loaned(&mut copied, lent), Z_OK);
                assert!(!z_internal_slice_check(&slice), "emptied, {bytes:?}");
                assert!(z_internal_slice_check(&copied), "copied, {bytes:?}");
                z_slice_drop(z_slice_move(&mut slice));
                z_slice_drop(z_slice_move(&mut copied));

                let mut payload = z_owned_bytes_t::null_value();
                assert_eq!(
                    z_bytes_from_slice(&mut payload, z_slice_move(&mut taken)),
                    Z_OK
                );
                assert!(!z_internal_slice_check(&taken), "taken over, {bytes:?}");
                assert_eq!(payload_of(&payload), bytes);
                let mut read = z_owned_slice_t::null_value();
                assert_eq!(z_bytes_to_slice(z_bytes_loan(&payload), &mut read), Z_OK);
                assert!(z_internal_slice_check(&read), "read, {bytes:?}");
                assert_eq!(
                    z_slice_data(z_slice_loan(&read)).is_null(),
                    bytes.is_empty()
                );
                z_slice_drop(z_slice_move(&mut read));
                z_bytes_drop(z_bytes_move(&mut payload));
            }
            assert!(!z_internal_slice_check(core::ptr::null()));

            // One that takes from its own loan is emptied by it last.
            let mut own = z_owned_slice_t::null_value();
            let at = core::ptr::from_mut(&mut own);
            assert_eq!(z_slice_take_from_loaned(at, z_slice_loan_mut(at)), Z_OK);
            assert!(!z_internal_slice_check(at));
        }
    }

    /// A slice handed a null buffer of no bytes keeps the deleter it was handed with until it is
    /// dropped, and starts nowhere; the CONTROL, a buffer of the program's own of no bytes, starts
    /// where the program said. Turned red by the deleter run at the call (`empty_slice` given none).
    #[test]
    fn a_slice_of_a_null_buffer_keeps_its_deleter() {
        let runs = AtomicUsize::new(0);
        let context = core::ptr::from_ref(&runs).cast_mut().cast::<c_void>();
        let mut own = *b"x";
        let own = own.as_mut_ptr();
        // SAFETY: a value of this frame's own, whose buffer and context outlive it.
        unsafe {
            for (made, at) in [core::ptr::null_mut(), own].into_iter().enumerate() {
                let mut slice = z_owned_slice_t::null_value();
                assert_eq!(
                    z_slice_from_buf(&mut slice, at, 0, Some(counted), context),
                    Z_OK
                );
                assert_eq!(runs.load(Ordering::SeqCst), made, "none run at the call");
                assert!(z_internal_slice_check(&slice));
                let loaned = z_slice_loan(&slice);
                assert_eq!(z_slice_data(loaned), at.cast_const());
                assert_eq!(z_slice_len(loaned), 0);
                z_slice_drop(z_slice_move(&mut slice));
                assert_eq!(runs.load(Ordering::SeqCst), made + 1, "run once");
            }
        }
    }

    /// A view of no bytes is empty though it was made over a buffer, as the slice it lends is; an
    /// iterator that is no iterator leaves the view it was handed empty. Turned red by a view asked
    /// for its start alone, or by the refused view left as it was.
    #[test]
    fn a_view_of_no_bytes_is_empty() {
        // SAFETY: each view is this frame's own.
        unsafe {
            let mut view: z_view_slice_t = core::mem::zeroed();
            assert!(z_view_slice_is_empty(&view));
            assert_eq!(z_view_slice_from_buf(&mut view, b"abc".as_ptr(), 0), Z_OK);
            assert!(z_view_slice_is_empty(&view));
            assert!(z_slice_is_empty(z_view_slice_loan(&view)));
            assert_eq!(z_view_slice_from_buf(&mut view, b"abc".as_ptr(), 3), Z_OK);
            assert!(!z_view_slice_is_empty(&view));
            assert!(!z_bytes_slice_iterator_next(
                core::ptr::null_mut(),
                &mut view
            ));
            assert!(z_view_slice_is_empty(&view));
            assert!(!z_bytes_slice_iterator_next(
                core::ptr::null_mut(),
                core::ptr::null_mut()
            ));
        }
    }

    /// What each constructor answers for a null source and for no place to write in: a payload,
    /// a slice, a string or a view of either made from a null buffer of some length is refused and
    /// one of no bytes is empty, and a null text, whose length is what it is read for, is refused; a
    /// constructor that takes a buffer runs its deleter when refused, whatever it makes. Turned red
    /// by a refused string's deleter never run, by `bytes_from_static_buf` refusing a null buffer of
    /// no bytes, or by a view refusing one (`slice_from`), which zenoh-pico makes empty.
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
            let mark = b"x";
            let mut view = z_view_slice_t {
                _start: mark.as_ptr(),
                _len: 7,
                _pad: [0; 2],
            };
            assert_eq!(z_view_slice_from_buf(&mut view, null, 0), Z_OK);
            assert_eq!((view._start, view._len), (null, 0), "an empty view");
            assert!(z_slice_is_empty(z_view_slice_loan(&view)));
            assert_eq!(z_view_slice_from_buf(&mut view, null, 3), Z_ERR_NULL);
            let mut string = z_owned_string_t::null_value();
            assert_eq!(z_string_copy_from_substr(&mut string, text, 3), Z_ERR_NULL);
            assert!(string.handle.is_null(), "a refused string is left null");
            assert_eq!(z_string_copy_from_str(&mut string, text), Z_ERR_NULL);
            assert!(string.handle.is_null(), "a refused string is left null");
            assert_eq!(z_string_copy_from_substr(&mut string, text, 0), Z_OK);
            assert_eq!(string_of(&string), b"", "an empty string");
            z_string_drop(z_string_move(&mut string));
            let mut view_string = z_view_string_t {
                _start: mark.as_ptr(),
                _len: 7,
                _pad: [0; 2],
            };
            assert_eq!(z_view_string_from_substr(&mut view_string, text, 0), Z_OK);
            assert_eq!(
                (view_string._start, view_string._len),
                (null, 0),
                "an empty view"
            );
            assert!(z_string_is_empty(crate::keyexpr::z_view_string_loan(
                &view_string
            )));
            assert_eq!(
                z_view_string_from_substr(&mut view_string, text, 3),
                Z_ERR_NULL
            );
            assert_eq!(z_view_string_from_str(&mut view_string, text), Z_ERR_NULL);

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
