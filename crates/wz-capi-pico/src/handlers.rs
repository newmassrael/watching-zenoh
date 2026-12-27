// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The CHANNEL substrate: `_z_rc_*` refcounting and the `_z_fifo_mt_t` /
//! `_z_ring_mt_t` multithreaded collections.
//!
//! Unlike every other module in this crate, nothing here is a `z_*` API
//! function — these are pico INTERNALS (`_z_` prefixed) that a C program never
//! calls by name. They are undefined symbols anyway, because
//! `api/handlers.h` builds the whole channel family out of `static inline`
//! code that the C compiler emits into the CALLER's object file, and that
//! inline code calls straight through to these six-plus-four out-of-line
//! entry points. Measured: they are what blocks six of the nine upstream
//! examples that do not link (`z_sub_channel`, `z_pull`, `z_get_channel`,
//! `z_queryable_channel`, `z_querier`, `z_get_liveliness`) — one mechanism
//! under the largest bundle.
//!
//! ## Who allocates what
//!
//! The C side owns the STORAGE and this crate owns the REPRESENTATION. A
//! program writes
//!
//! ```c
//! z_owned_fifo_handler_sample_t handler;
//! z_fifo_channel_sample_new(&closure, &handler, 16);
//! ```
//!
//! and the inline `z_fifo_channel_sample_new` stack-allocates a
//! `_z_fifo_mt_t` (184 B measured against the pinned headers), hands its
//! address to [`_z_fifo_mt_init`], and then COPIES the whole struct into a
//! refcounted heap cell (`_Z_REFCOUNT_DEFINE`'s `*v = *val`). So:
//!
//! - the size is fixed by pico's header and this crate must not exceed it —
//!   pinned by the `const _` block at the bottom of this module;
//! - the representation must be **relocatable by `memcpy`**, which rules out
//!   any self-pointer. A `Box` handle in slot 0 satisfies both: the pointee
//!   does not move when the handle is copied.
//!
//! Exactly ONE copy is ever live. On the success path the inline constructor
//! abandons its stack original without clearing it (only the allocation-
//! failure path clears), so the heap copy is the sole owner and the ordinary
//! `clear` path frees it once.
//!
//! ## Element ownership
//!
//! The collection stores raw `void *` elements it does not interpret: the
//! channel macro `z_malloc`s a `z_owned_sample_t` / `_reply_t` / `_query_t`,
//! `take`s the loaned value into it, and pushes the pointer. The collection
//! is responsible for releasing any element it drops or still holds at
//! `clear`, through the `z_element_free_f` the caller supplies — which is why
//! both are carried through rather than assumed.
//!
//! Element pointers are held in `AtomicPtr` places rather than as `*mut c_void`
//! so the shared state stays `Send` without an `unsafe impl` covering the
//! whole struct: the pointer's thread-safety obligation belongs to the C side
//! (a pico channel is explicitly a producer/consumer handoff across threads —
//! the read task pushes, the application thread `recv`s). The places are only
//! read and written under the channel's lock, through `get_mut`, so no atomic
//! operation is made; a place keeps the pointer whole, where an integer would
//! lose the allocation it points into.

use core::ffi::c_void;
use core::ptr::{addr_of_mut, NonNull};
use core::sync::atomic::{fence, AtomicPtr, AtomicUsize, Ordering};

use wz_platform::os::{condvar_in, mutex_in, Condvar, Mutex};

use crate::bytes::NoRoom;
use crate::prelude::*;

use crate::ffi::{guard_val, guarded};
use crate::result::{
    ZResult, Z_EINVAL, Z_ERR_GENERIC, Z_ERR_NULL, Z_ERR_OVERFLOW, Z_OK, Z_RES_CHANNEL_CLOSED,
    Z_RES_CHANNEL_NODATA,
};

// ---------------------------------------------------------------------------
// _z_rc_* — the shared strong/weak counter
// ---------------------------------------------------------------------------

/// pico's lazy overflow bound, `_Z_RC_MAX_COUNT = INT32_MAX`
/// (`src/collections/refcount.c:23`). Reproduced rather than picked, because
/// the increase functions return `_Z_ERR_OVERFLOW` at exactly this threshold
/// and a C program may branch on it.
const RC_MAX_COUNT: usize = i32::MAX as usize;

/// The counter block behind an rc'd value: pico's `_z_inner_rc_t`
/// (`refcount.c:24-27`), two atomic counters, allocated by
/// [`_z_rc_init`] and freed when the last WEAK reference goes.
///
/// The weak count starting at 1 is not an off-by-one: pico takes one weak
/// reference on behalf of the whole strong set, so the block outlives the last
/// strong drop and a live weak can still observe `strong == 0`. Dropping the
/// last strong releases that book-keeping weak, which is what actually frees
/// the block when no user weak remains.
struct RcBlock {
    strong: AtomicUsize,
    weak: AtomicUsize,
}

/// Allocate a fresh counter (pico `_z_rc_init`). `strong = weak = 1`.
#[no_mangle]
pub unsafe extern "C" fn _z_rc_init(cnt: *mut *mut c_void) -> ZResult {
    guarded(|| {
        if cnt.is_null() {
            return Z_ERR_NULL;
        }
        let block = match crate::bytes::try_box(RcBlock {
            strong: AtomicUsize::new(1),
            weak: AtomicUsize::new(1),
        }) {
            Ok(block) => block,
            Err(no_room) => return crate::bytes::no_room_code(no_room),
        };
        *cnt = Box::into_raw(block).cast::<c_void>();
        Z_OK
    })
}

/// Read the counter block behind a `void *cnt`, or `None` if null.
///
/// # Safety
/// `cnt` must be null or a pointer [`_z_rc_init`] produced and that has not
/// yet been freed by the last [`_z_rc_decrease_weak`].
unsafe fn rc_block<'a>(cnt: *mut c_void) -> Option<&'a RcBlock> {
    if cnt.is_null() {
        return None;
    }
    Some(&*cnt.cast::<RcBlock>())
}

/// Take one more strong reference (pico `_z_rc_increase_strong`).
#[no_mangle]
pub unsafe extern "C" fn _z_rc_increase_strong(cnt: *mut c_void) -> ZResult {
    guarded(|| {
        let Some(block) = rc_block(cnt) else {
            return Z_EINVAL;
        };
        if block.strong.fetch_add(1, Ordering::Relaxed) >= RC_MAX_COUNT {
            return Z_ERR_OVERFLOW;
        }
        Z_OK
    })
}

/// Take one more weak reference (pico `_z_rc_increase_weak`).
#[no_mangle]
pub unsafe extern "C" fn _z_rc_increase_weak(cnt: *mut c_void) -> ZResult {
    guarded(|| {
        let Some(block) = rc_block(cnt) else {
            return Z_EINVAL;
        };
        if block.weak.fetch_add(1, Ordering::Relaxed) >= RC_MAX_COUNT {
            return Z_ERR_OVERFLOW;
        }
        Z_OK
    })
}

/// Release one strong reference (pico `_z_rc_decrease_strong`); `true` when
/// this was the LAST one, which is the caller's signal to clear the value.
///
/// Releasing the book-keeping weak here (and only here) is what pico does, and
/// it is why this may also free the block and null `*cnt`.
#[no_mangle]
pub unsafe extern "C" fn _z_rc_decrease_strong(cnt: *mut *mut c_void) -> bool {
    guard_val(|| {
        if cnt.is_null() {
            return false;
        }
        let Some(block) = rc_block(*cnt) else {
            return false;
        };
        if block.strong.fetch_sub(1, Ordering::Release) > 1 {
            return false;
        }
        // Destroy the weak that `_z_rc_init` took on the strong set's behalf.
        _z_rc_decrease_weak(cnt);
        true
    })
}

/// Release one weak reference (pico `_z_rc_decrease_weak`); `true` when this
/// freed the counter block, in which case `*cnt` is nulled.
#[no_mangle]
pub unsafe extern "C" fn _z_rc_decrease_weak(cnt: *mut *mut c_void) -> bool {
    guard_val(|| {
        if cnt.is_null() {
            return false;
        }
        let raw = *cnt;
        let Some(block) = rc_block(raw) else {
            return false;
        };
        if block.weak.fetch_sub(1, Ordering::Release) > 1 {
            return false;
        }
        // Pair the `Release` decrements: no thread may still be reading the
        // counters once we free them.
        fence(Ordering::Acquire);
        drop(Box::from_raw(raw.cast::<RcBlock>()));
        *cnt = core::ptr::null_mut();
        true
    })
}

/// Upgrade a weak to a strong reference (pico `_z_rc_weak_upgrade`): `Z_OK`
/// only if a strong reference still exists.
#[no_mangle]
pub unsafe extern "C" fn _z_rc_weak_upgrade(cnt: *mut c_void) -> ZResult {
    guarded(|| {
        let Some(block) = rc_block(cnt) else {
            return Z_EINVAL;
        };
        let mut prev = block.strong.load(Ordering::Relaxed);
        while prev != 0 && prev < RC_MAX_COUNT {
            // Under `RC_MAX_COUNT`, so one more does not saturate.
            match block.strong.compare_exchange_weak(
                prev,
                prev.saturating_add(1),
                Ordering::Acquire,
                Ordering::Relaxed,
            ) {
                Ok(_) => return Z_OK,
                Err(actual) => prev = actual,
            }
        }
        Z_EINVAL
    })
}

/// Live strong references (pico `_z_rc_strong_count`).
#[no_mangle]
pub unsafe extern "C" fn _z_rc_strong_count(cnt: *mut c_void) -> usize {
    guard_val(|| rc_block(cnt).map_or(0, |block| block.strong.load(Ordering::Relaxed)))
}

/// Live USER weak references (pico `_z_rc_weak_count`) — the book-keeping weak
/// the strong set holds is subtracted while any strong reference remains.
#[no_mangle]
pub unsafe extern "C" fn _z_rc_weak_count(cnt: *mut c_void) -> usize {
    guard_val(|| {
        let Some(block) = rc_block(cnt) else {
            return 0;
        };
        let strong = block.strong.load(Ordering::Relaxed);
        let weak = block.weak.load(Ordering::Relaxed);
        weak.saturating_sub(usize::from(strong > 0))
    })
}

// ---------------------------------------------------------------------------
// The collections
// ---------------------------------------------------------------------------

/// pico `z_element_free_f` (`collections/element.h:31`): releases one element
/// through a pointer to the slot holding it, and nulls that slot.
pub type z_element_free_f = Option<unsafe extern "C" fn(*mut *mut c_void)>;

/// pico `z_element_move_f` (`collections/element.h:33`): moves the element at
/// `src` into `dst` and releases `src`'s own allocation.
pub type z_element_move_f = Option<unsafe extern "C" fn(*mut c_void, *mut c_void)>;

/// What a full push does: the ring evicts, and the fifo blocks in pico's
/// multi-threaded arm and drops the new element in its single-threaded one. The
/// ONLY behavioural difference between the two collections on the push side, so
/// they share one implementation with this discriminant rather than duplicating
/// the locking.
#[derive(Clone, Copy, PartialEq, Eq)]
enum FullPolicy {
    /// pico `_z_fifo_mt_push` (`Z_FEATURE_MULTI_THREAD == 1`): wait on
    /// `_cv_not_full` until a consumer pulls.
    #[cfg(feature = "multi-thread")]
    Block,
    /// pico `_z_fifo_mt_push` (`Z_FEATURE_MULTI_THREAD == 0`) →
    /// `_z_fifo_push_drop`: a single-threaded program has nobody to wait for, so
    /// the NEW element is freed and the collection keeps what it holds.
    #[cfg(not(feature = "multi-thread"))]
    DropNewest,
    /// pico `_z_ring_mt_push` → `_z_ring_push_force_drop`: evict the OLDEST
    /// element and free it, so the newest `capacity` are always retained.
    EvictOldest,
}

/// The fifo's push policy in this build's header arm.
#[cfg(feature = "multi-thread")]
const FIFO_FULL: FullPolicy = FullPolicy::Block;
#[cfg(not(feature = "multi-thread"))]
const FIFO_FULL: FullPolicy = FullPolicy::DropNewest;

/// The elements plus the closed flag, under one mutex.
struct ChannelState {
    /// Element pointers, opaque to this module; see the module doc for why
    /// their places are not plain pointers.
    items: Ring,
    closed: bool,
}

/// The element pointers a channel holds, oldest first, in places of the channel's
/// capacity taken when it is made, as pico's ring takes its places at `_z_ring_init`: a push past
/// them meets the channel's [`FullPolicy`] and never grows the places, so no push allocates.
struct Ring {
    places: Box<[AtomicPtr<c_void>]>,
    /// The place of the oldest element.
    head: usize,
    /// How many elements are held.
    len: usize,
}

impl Ring {
    /// `capacity` places, or [`NoRoom`] when the heap refuses them.
    fn with_capacity(capacity: usize) -> Result<Self, NoRoom> {
        let places = if capacity == 0 {
            Box::default()
        } else {
            let layout =
                core::alloc::Layout::array::<AtomicPtr<c_void>>(capacity).map_err(|_| NoRoom)?;
            let at = crate::object::take_zeroed(layout)
                .ok_or(NoRoom)?
                .cast::<AtomicPtr<c_void>>();
            // SAFETY: a block of `capacity` places from the global allocator, zeroed (every place
            // a null pointer), this call's alone, laid out as a boxed slice of them.
            unsafe { Box::from_raw(core::ptr::slice_from_raw_parts_mut(at.as_ptr(), capacity)) }
        };
        Ok(Self {
            places,
            head: 0,
            len: 0,
        })
    }

    fn is_empty(&self) -> bool {
        self.len == 0
    }

    fn is_full(&self) -> bool {
        self.len >= self.places.len()
    }

    /// The place `steps` after the oldest element's, round the ring.
    fn place_after_head(&self, steps: usize) -> usize {
        self.head
            .wrapping_add(steps)
            .checked_rem(self.places.len())
            .unwrap_or(0)
    }

    /// The oldest element, taken out; `None` when none is held.
    fn pop_front(&mut self) -> Option<*mut c_void> {
        if self.is_empty() {
            return None;
        }
        let elem = *self.places.get_mut(self.head)?.get_mut();
        self.head = self.place_after_head(1);
        self.len = self.len.saturating_sub(1);
        Some(elem)
    }

    /// `elem` after the newest element, or handed back when every place is held.
    fn push_back(&mut self, elem: *mut c_void) -> Result<(), *mut c_void> {
        if self.is_full() {
            return Err(elem);
        }
        let at = self.place_after_head(self.len);
        let Some(place) = self.places.get_mut(at) else {
            return Err(elem);
        };
        *place.get_mut() = elem;
        self.len = self.len.saturating_add(1);
        Ok(())
    }
}

/// The Rust-side channel a `_z_fifo_mt_t` / `_z_ring_mt_t` handle points at.
///
/// The [`FullPolicy`] is deliberately NOT stored here. Upstream makes the
/// full-behaviour a property of the FUNCTION called, not of the collection —
/// `_z_fifo_mt_push` blocks and `_z_ring_mt_push` evicts, and each reads the
/// same `_z_ring_t` underneath. Storing it would invent a second source of
/// truth that the channel macro's fixed function/collection pairing can never
/// exercise.
struct Channel {
    state: Mutex<ChannelState>,
    not_empty: Condvar,
    not_full: Condvar,
}

impl Channel {
    /// An open channel over `items`, made in `place`, where it stays: its lock and its condition
    /// variables are made there ([`mutex_in`]).
    ///
    /// # Safety
    /// `place` is valid for writes of a `Self`, aligned for it and holds none; the channel is not
    /// moved from it until it is dropped there.
    unsafe fn write_in(place: NonNull<Self>, items: Ring) {
        let at = place.as_ptr();
        // SAFETY: the caller's: each field is made once through a pointer to it, not null as it
        // is inside the place.
        unsafe {
            mutex_in(NonNull::new_unchecked(addr_of_mut!((*at).state)), |state| {
                state.write(ChannelState {
                    items,
                    closed: false,
                })
            });
            condvar_in(NonNull::new_unchecked(addr_of_mut!((*at).not_empty)));
            condvar_in(NonNull::new_unchecked(addr_of_mut!((*at).not_full)));
        }
    }

    /// A channel of `capacity` places in a box of its own, or [`NoRoom`] when the heap refuses
    /// the places or the box.
    fn boxed(capacity: usize) -> Result<Box<Self>, NoRoom> {
        let items = Ring::with_capacity(capacity)?;
        let make = |place: NonNull<Self>| {
            // SAFETY: the place is the box's, valid for one channel, holding none, never moved.
            unsafe { Self::write_in(place, items) }
        };
        // SAFETY: `make` makes the whole channel in the place it is handed.
        unsafe { crate::bytes::try_box_in(make) }
    }
}

/// pico `_z_fifo_mt_t`: `{ _z_fifo_t _fifo; bool is_closed; }` and, in the
/// multi-threaded arm, a mutex and two condvars after them
/// (`vendor/zenoh-pico/include/zenoh-pico/collections/fifo_mt.h`), as this host's
/// header lays them out (`FifoMtLayout`): on 64-bit Linux 184 B measured in the
/// multi-threaded arm, 48 B in the single-threaded one (the 40-byte ring and the
/// flag). Slot 0 is this crate's `Channel` handle; the remainder is
/// inert padding that keeps the C-side `sizeof` and the `memcpy` relocation exact.
///
/// The size is the header arm's because pico's channel macros allocate the struct
/// in the CALLER's frame and hand it to `_z_fifo_mt_init`, which zeroes it whole:
/// a 184-byte zeroing into a single-threaded program's 48-byte slot overran its
/// stack.
#[repr(C)]
pub struct _z_fifo_mt_t {
    handle: *mut c_void,
    _pad: [u8; FIFO_MT_BYTES - core::mem::size_of::<*mut c_void>()],
}

/// pico `_z_ring_mt_t`: `{ _z_ring_t _ring; bool is_closed; }` plus a mutex and a
/// condvar in the multi-threaded arm (`collections/ring_mt.h`). On 64-bit Linux 136 B
/// measured in that arm, 48 B in the single-threaded one. Same shape as [`_z_fifo_mt_t`].
#[repr(C)]
pub struct _z_ring_mt_t {
    handle: *mut c_void,
    _pad: [u8; RING_MT_BYTES - core::mem::size_of::<*mut c_void>()],
}

// The two collections as pico's header declares them, field for field, over this host's mutex and
// condvar types (`os`): their size is the size the C program allocates, on every host and word
// size, and is measured, not written down. They are layouts only and are never built, so their
// fields, named after pico's, are never read.

/// pico's `_z_ring_t` (`collections/ring.h`): the values' pointer and four `size_t` counts.
#[repr(C)]
struct RingLayout {
    _values: *mut *mut c_void,
    _counts: [usize; 4],
}

/// `_z_fifo_mt_t` in the multi-threaded arm.
#[cfg(feature = "multi-thread")]
#[repr(C)]
struct FifoMtLayout {
    _fifo: RingLayout,
    _is_closed: bool,
    _mutex: crate::os::RawMutex,
    _cv_not_full: crate::os::RawCondvar,
    _cv_not_empty: crate::os::RawCondvar,
}

/// `_z_ring_mt_t` in the multi-threaded arm.
#[cfg(feature = "multi-thread")]
#[repr(C)]
struct RingMtLayout {
    _ring: RingLayout,
    _is_closed: bool,
    _mutex: crate::os::RawMutex,
    _cv_not_empty: crate::os::RawCondvar,
}

/// `_z_fifo_mt_t` in the single-threaded arm: the ring and the flag.
#[cfg(not(feature = "multi-thread"))]
#[repr(C)]
struct FifoMtLayout {
    _fifo: RingLayout,
    _is_closed: bool,
}

/// `_z_ring_mt_t` in the single-threaded arm, which has the fifo's fields.
#[cfg(not(feature = "multi-thread"))]
type RingMtLayout = FifoMtLayout;

const FIFO_MT_BYTES: usize = core::mem::size_of::<FifoMtLayout>();
const RING_MT_BYTES: usize = core::mem::size_of::<RingMtLayout>();

/// Install a fresh channel into a C-allocated collection slot.
///
/// # Safety
/// `slot` must be a writable `size` bytes the C side allocated for the
/// collection.
#[inline(never)]
unsafe fn install(slot: *mut c_void, capacity: usize, size: usize) -> ZResult {
    if slot.is_null() {
        return Z_ERR_NULL;
    }
    // Zero the WHOLE struct first: the padding is never read by this crate but
    // it is `memcpy`d around by pico's inline code, and leaving it as
    // uninitialised stack bytes would make that copy read indeterminate values.
    core::ptr::write_bytes(slot.cast::<u8>(), 0, size);
    // A full heap leaves the slot zeroed, a collection with no channel, as a refused one is.
    let channel = match Channel::boxed(capacity) {
        Ok(channel) => channel,
        Err(no_room) => return crate::bytes::no_room_code(no_room),
    };
    slot.cast::<*mut c_void>()
        .write(Box::into_raw(channel).cast::<c_void>());
    Z_OK
}

/// Borrow the channel behind a collection pointer: `Z_ERR_NULL` for a null one, `Z_EINVAL` for a
/// collection that holds none.
///
/// # Safety
/// `slot` must be null or point at a collection [`install`] initialised and
/// whose `clear` has not run.
unsafe fn channel<'a>(slot: *mut c_void) -> Result<&'a Channel, ZResult> {
    if slot.is_null() {
        return Err(Z_ERR_NULL);
    }
    let handle = slot.cast::<*mut c_void>().read();
    if handle.is_null() {
        return Err(Z_EINVAL);
    }
    Ok(&*handle.cast::<Channel>())
}

/// Push one element, applying the collection's [`FullPolicy`].
///
/// # Safety
/// `elem` must be an element the caller transfers ownership of, and `free_f`
/// must be able to release it.
unsafe fn push(
    elem: *const c_void,
    context: *mut c_void,
    free_f: z_element_free_f,
    policy: FullPolicy,
) -> ZResult {
    if elem.is_null() || context.is_null() {
        return Z_ERR_GENERIC;
    }
    let channel = match channel(context) {
        Ok(channel) => channel,
        Err(refused) => return refused,
    };
    let mut state = channel.state.lock();
    // The element the ring evicted, released AFTER the lock is dropped: the
    // free function is C code that may re-enter this library (a
    // `z_owned_sample_t`'s drop runs this crate's own `z_sample_drop`), and
    // running it under the channel mutex is how a self-deadlock gets built.
    let mut evicted: Option<*mut c_void> = None;
    if !state.closed && state.items.is_full() {
        match policy {
            // A blocking push waits until there is room or the channel closes.
            #[cfg(feature = "multi-thread")]
            FullPolicy::Block => {
                while !state.closed && state.items.is_full() {
                    state = channel.not_full.wait(state);
                }
            }
            FullPolicy::EvictOldest => {
                evicted = state.items.pop_front();
            }
            #[cfg(not(feature = "multi-thread"))]
            FullPolicy::DropNewest => {
                // Released like an evicted element, outside the lock; nothing was
                // added, so nobody is woken.
                drop(state);
                if let Some(free) = free_f {
                    let mut raw = elem as *mut c_void;
                    free(&mut raw);
                }
                return Z_OK;
            }
        }
    }
    if state.closed {
        // A closed channel accepts nothing more. The element is the caller's to
        // release; report the closure rather than leaking it into a collection
        // that will never be pulled.
        drop(state);
        return Z_RES_CHANNEL_CLOSED;
    }
    // A ring of no places holds nothing even once its oldest is evicted: the new element is
    // released, as a fifo's that drops it is, and not kept past the ring's capacity.
    let refused = state.items.push_back(elem.cast_mut()).err();
    drop(state);
    if refused.is_none() {
        channel.not_empty.notify_one();
    }
    if let Some(free) = free_f {
        for mut raw in [evicted, refused].into_iter().flatten() {
            free(&mut raw);
        }
    }
    Z_OK
}

/// Pull one element: in pico's multi-threaded arm, blocking until one arrives or
/// the channel closes; in its single-threaded one, never blocking, and answering
/// `Z_OK` with `dst` untouched when there is nothing to pull and the channel is
/// open (`vendor/zenoh-pico/src/collections/fifo_mt.c` @ `_z_fifo_mt_pull`, the
/// `#else` arm, and `ring_mt.c` @ `_z_ring_mt_pull`, which agree).
///
/// # Safety
/// `dst` must be writable storage for one element of the collection's element
/// type, and `move_f` must be the matching mover.
unsafe fn pull(dst: *mut c_void, context: *mut c_void, move_f: z_element_move_f) -> ZResult {
    // Empty and open: nothing yet (single-threaded only), which upstream answers with
    // `_Z_RES_OK` and the destination untouched.
    take_one(dst, context, move_f, true, Z_OK)
}

/// Pull one element if one is immediately available.
///
/// # Safety
/// As [`pull`].
unsafe fn try_pull(dst: *mut c_void, context: *mut c_void, move_f: z_element_move_f) -> ZResult {
    take_one(dst, context, move_f, false, Z_RES_CHANNEL_NODATA)
}

/// The body [`pull`] and [`try_pull`] share, out of line so the four pull doors hold one copy:
/// one element taken and handed to `move_f`, after the multi-threaded arm has waited for one or
/// the close when `wait` asks; `Z_RES_CHANNEL_CLOSED` for a closed channel with nothing left, and
/// `empty` for an open one with nothing in it. An element there is no `move_f` for is refused with
/// `Z_ERR_NULL` and stays in the channel.
///
/// # Safety
/// As [`pull`].
#[inline(never)]
unsafe fn take_one(
    dst: *mut c_void,
    context: *mut c_void,
    move_f: z_element_move_f,
    wait: bool,
    empty: ZResult,
) -> ZResult {
    let channel = match channel(context) {
        Ok(channel) => channel,
        Err(refused) => return refused,
    };
    let mut state = channel.state.lock();
    #[cfg(feature = "multi-thread")]
    if wait {
        while state.items.is_empty() && !state.closed {
            state = channel.not_empty.wait(state);
        }
    }
    // The single-threaded arm never waits: pico's pull there is a try.
    #[cfg(not(feature = "multi-thread"))]
    let _ = wait;
    // An element nothing can move stays where it is.
    if move_f.is_none() && !state.items.is_empty() {
        return Z_ERR_NULL;
    }
    let popped = state.items.pop_front();
    let closed = state.closed;
    drop(state);
    let Some(elem) = popped else {
        return if closed { Z_RES_CHANNEL_CLOSED } else { empty };
    };
    channel.not_full.notify_one();
    // Outside the lock, for the same re-entrancy reason `push` releases the
    // evicted element outside it.
    if let Some(mover) = move_f {
        mover(dst, elem);
    }
    Z_OK
}

/// Mark the channel closed and wake every waiter.
///
/// # Safety
/// `slot` must be null or an initialised collection.
unsafe fn close(slot: *mut c_void) -> ZResult {
    let channel = match channel(slot) {
        Ok(channel) => channel,
        Err(refused) => return refused,
    };
    let mut state = channel.state.lock();
    state.closed = true;
    drop(state);
    channel.not_empty.notify_all();
    channel.not_full.notify_all();
    Z_OK
}

/// Release the channel and every element it still holds.
///
/// Out of line: a collection's free is its clear and then the release of the collection, so the
/// free door calls this body rather than holding a copy of it beside the clear door's.
///
/// # Safety
/// `slot` must be null or an initialised collection no other thread is using.
#[inline(never)]
unsafe fn clear(slot: *mut c_void, free_f: z_element_free_f) {
    if slot.is_null() {
        return;
    }
    let handle = slot.cast::<*mut c_void>().read();
    if handle.is_null() {
        return;
    }
    slot.cast::<*mut c_void>().write(core::ptr::null_mut());
    let mut channel = Box::from_raw(handle.cast::<Channel>());
    // The only reference there is: no lock to take. A mutex a panic left poisoned on a host still
    // holds the elements, which are ours to release. The queue is taken whole, not copied, and
    // the channel goes before the program's free runs.
    let mut drained = core::mem::replace(
        &mut channel.state.get_mut().items,
        Ring {
            places: Box::default(),
            head: 0,
            len: 0,
        },
    );
    drop(channel);
    if let Some(free) = free_f {
        while let Some(mut raw) = drained.pop_front() {
            free(&mut raw);
        }
    }
}

/// A collection of `size` bytes from the C allocator, as `z_malloc` hands a program one, with a
/// fresh channel installed; `NULL` when the allocator or the install refuses, nothing left
/// behind. The fifo's and the ring's `_new` share it, and each export of the two families is
/// a call into one body (`install`, `push`, `pull`, `try_pull`, `close`, `clear`) with
/// the collection's size or its full policy as data.
///
/// # Safety
/// `size` must be the size of the collection type the caller casts the answer to.
#[inline(never)]
unsafe fn new_collection(capacity: usize, size: usize) -> *mut c_void {
    let raw = crate::platform::z_malloc(size);
    if raw.is_null() {
        return core::ptr::null_mut();
    }
    if install(raw, capacity, size) != Z_OK {
        crate::platform::z_free(raw);
        return core::ptr::null_mut();
    }
    raw
}

// --- fifo exports ----------------------------------------------------------

/// pico `_z_fifo_mt_init`.
#[no_mangle]
pub unsafe extern "C" fn _z_fifo_mt_init(fifo: *mut _z_fifo_mt_t, capacity: usize) -> ZResult {
    guarded(|| {
        install(
            fifo.cast::<c_void>(),
            capacity,
            core::mem::size_of::<_z_fifo_mt_t>(),
        )
    })
}

/// pico `_z_fifo_mt_new`: heap-allocate and initialise, `NULL` on failure.
#[no_mangle]
pub unsafe extern "C" fn _z_fifo_mt_new(capacity: usize) -> *mut _z_fifo_mt_t {
    guard_val(|| new_collection(capacity, core::mem::size_of::<_z_fifo_mt_t>()).cast())
}

/// pico `_z_fifo_mt_close`.
#[no_mangle]
pub unsafe extern "C" fn _z_fifo_mt_close(fifo: *mut _z_fifo_mt_t) -> ZResult {
    guarded(|| close(fifo.cast::<c_void>()))
}

/// pico `_z_fifo_mt_clear`.
#[no_mangle]
pub unsafe extern "C" fn _z_fifo_mt_clear(fifo: *mut _z_fifo_mt_t, free_f: z_element_free_f) {
    guard_val(|| clear(fifo.cast::<c_void>(), free_f));
}

/// pico `_z_fifo_mt_free`.
#[no_mangle]
pub unsafe extern "C" fn _z_fifo_mt_free(fifo: *mut _z_fifo_mt_t, free_f: z_element_free_f) {
    guard_val(|| {
        clear(fifo.cast::<c_void>(), free_f);
        crate::platform::z_free(fifo.cast::<c_void>());
    });
}

/// pico `_z_fifo_mt_push`: blocks while the collection is full, or in the
/// single-threaded arm frees the new element instead.
#[no_mangle]
pub unsafe extern "C" fn _z_fifo_mt_push(
    elem: *const c_void,
    context: *mut c_void,
    free_f: z_element_free_f,
) -> ZResult {
    guarded(|| push(elem, context, free_f, FIFO_FULL))
}

/// pico `_z_fifo_mt_pull`: blocks until an element arrives or the channel
/// closes, or in the single-threaded arm returns at once.
#[no_mangle]
pub unsafe extern "C" fn _z_fifo_mt_pull(
    dst: *mut c_void,
    context: *mut c_void,
    move_f: z_element_move_f,
) -> ZResult {
    guarded(|| pull(dst, context, move_f))
}

/// pico `_z_fifo_mt_try_pull`.
#[no_mangle]
pub unsafe extern "C" fn _z_fifo_mt_try_pull(
    dst: *mut c_void,
    context: *mut c_void,
    move_f: z_element_move_f,
) -> ZResult {
    guarded(|| try_pull(dst, context, move_f))
}

// --- ring exports ----------------------------------------------------------

/// pico `_z_ring_mt_init`.
#[no_mangle]
pub unsafe extern "C" fn _z_ring_mt_init(ring: *mut _z_ring_mt_t, capacity: usize) -> ZResult {
    guarded(|| {
        install(
            ring.cast::<c_void>(),
            capacity,
            core::mem::size_of::<_z_ring_mt_t>(),
        )
    })
}

/// pico `_z_ring_mt_new`.
#[no_mangle]
pub unsafe extern "C" fn _z_ring_mt_new(capacity: usize) -> *mut _z_ring_mt_t {
    guard_val(|| new_collection(capacity, core::mem::size_of::<_z_ring_mt_t>()).cast())
}

/// pico `_z_ring_mt_close`.
#[no_mangle]
pub unsafe extern "C" fn _z_ring_mt_close(ring: *mut _z_ring_mt_t) -> ZResult {
    guarded(|| close(ring.cast::<c_void>()))
}

/// pico `_z_ring_mt_clear`.
#[no_mangle]
pub unsafe extern "C" fn _z_ring_mt_clear(ring: *mut _z_ring_mt_t, free_f: z_element_free_f) {
    guard_val(|| clear(ring.cast::<c_void>(), free_f));
}

/// pico `_z_ring_mt_free`.
#[no_mangle]
pub unsafe extern "C" fn _z_ring_mt_free(ring: *mut _z_ring_mt_t, free_f: z_element_free_f) {
    guard_val(|| {
        clear(ring.cast::<c_void>(), free_f);
        crate::platform::z_free(ring.cast::<c_void>());
    });
}

/// pico `_z_ring_mt_push`: evicts the OLDEST element when full, never blocks.
#[no_mangle]
pub unsafe extern "C" fn _z_ring_mt_push(
    elem: *const c_void,
    context: *mut c_void,
    free_f: z_element_free_f,
) -> ZResult {
    guarded(|| push(elem, context, free_f, FullPolicy::EvictOldest))
}

/// pico `_z_ring_mt_pull`.
#[no_mangle]
pub unsafe extern "C" fn _z_ring_mt_pull(
    dst: *mut c_void,
    context: *mut c_void,
    move_f: z_element_move_f,
) -> ZResult {
    guarded(|| pull(dst, context, move_f))
}

/// pico `_z_ring_mt_try_pull`.
#[no_mangle]
pub unsafe extern "C" fn _z_ring_mt_try_pull(
    dst: *mut c_void,
    context: *mut c_void,
    move_f: z_element_move_f,
) -> ZResult {
    guarded(|| try_pull(dst, context, move_f))
}

// Compile-time byte-compat guard for the two C-allocated collections, per header
// arm. A drift here is a stack smash in the caller, not a Rust error, so it is
// pinned at build time; `tests/header_arm_layout.rs` measures the same sizes with
// a real C compiler against the arm's own generated headers.
const _: () = {
    use core::mem::{align_of, size_of};
    assert!(size_of::<_z_fifo_mt_t>() == FIFO_MT_BYTES);
    assert!(align_of::<_z_fifo_mt_t>() == align_of::<FifoMtLayout>());
    assert!(size_of::<_z_ring_mt_t>() == RING_MT_BYTES);
    assert!(align_of::<_z_ring_mt_t>() == align_of::<RingMtLayout>());
};

// The figures `tests/header_arm_layout.rs` measures on the x86_64 Linux host, which the layouts
// above reproduce there. A Zephyr image's arm lays the kernel's objects out instead, whatever host
// compiles it, and the assertion above holds it to them.
#[cfg(all(
    target_os = "linux",
    target_arch = "x86_64",
    not(feature = "os-zephyr")
))]
const _: () = {
    use core::mem::size_of;
    #[cfg(feature = "multi-thread")]
    assert!(FIFO_MT_BYTES == 184 && RING_MT_BYTES == 136);
    #[cfg(not(feature = "multi-thread"))]
    assert!(FIFO_MT_BYTES == 48 && RING_MT_BYTES == 48);
    assert!(size_of::<_z_fifo_mt_t>() == FIFO_MT_BYTES);
};

#[cfg(test)]
mod tests {
    use super::*;

    /// A test element: a heap `usize` the free function releases.
    unsafe extern "C" fn free_usize(slot: *mut *mut c_void) {
        if slot.is_null() || (*slot).is_null() {
            return;
        }
        drop(Box::from_raw((*slot).cast::<usize>()));
        *slot = core::ptr::null_mut();
    }

    /// The channel macro's mover: copy the element out and release the box.
    unsafe extern "C" fn move_usize(dst: *mut c_void, src: *mut c_void) {
        let boxed = Box::from_raw(src.cast::<usize>());
        dst.cast::<usize>().write(*boxed);
    }

    fn elem(value: usize) -> *const c_void {
        Box::into_raw(Box::new(value)).cast::<c_void>()
    }

    #[test]
    fn rc_starts_at_one_strong_and_frees_on_the_last_drop() {
        let mut cnt: *mut c_void = core::ptr::null_mut();
        unsafe {
            assert_eq!(_z_rc_init(&mut cnt), Z_OK);
            assert_eq!(_z_rc_strong_count(cnt), 1);
            assert_eq!(_z_rc_weak_count(cnt), 0);
            assert_eq!(_z_rc_increase_strong(cnt), Z_OK);
            assert_eq!(_z_rc_strong_count(cnt), 2);
            assert!(!_z_rc_decrease_strong(&mut cnt));
            assert_eq!(_z_rc_strong_count(cnt), 1);
            assert!(_z_rc_decrease_strong(&mut cnt));
            assert!(cnt.is_null(), "the last strong drop frees the block");
        }
    }

    #[test]
    fn a_weak_outlives_the_last_strong() {
        let mut cnt: *mut c_void = core::ptr::null_mut();
        unsafe {
            assert_eq!(_z_rc_init(&mut cnt), Z_OK);
            assert_eq!(_z_rc_increase_weak(cnt), Z_OK);
            let mut weak = cnt;
            assert!(_z_rc_decrease_strong(&mut cnt));
            // The block survives: a weak still holds it, and it now reports
            // zero strong so an upgrade must fail.
            assert_eq!(_z_rc_strong_count(weak), 0);
            assert_ne!(_z_rc_weak_upgrade(weak), Z_OK);
            assert!(_z_rc_decrease_weak(&mut weak));
            assert!(weak.is_null());
        }
    }

    #[test]
    fn a_fifo_pulls_in_order_and_reports_closure_when_drained() {
        let mut fifo = _z_fifo_mt_t {
            handle: core::ptr::null_mut(),
            _pad: [0; FIFO_MT_BYTES - core::mem::size_of::<*mut c_void>()],
        };
        unsafe {
            assert_eq!(_z_fifo_mt_init(&mut fifo, 4), Z_OK);
            let ctx = (&mut fifo as *mut _z_fifo_mt_t).cast::<c_void>();
            for value in 1..=3usize {
                assert_eq!(_z_fifo_mt_push(elem(value), ctx, Some(free_usize)), Z_OK);
            }
            let mut out: usize = 0;
            for expected in 1..=3usize {
                assert_eq!(
                    _z_fifo_mt_pull(
                        (&mut out as *mut usize).cast::<c_void>(),
                        ctx,
                        Some(move_usize)
                    ),
                    Z_OK
                );
                assert_eq!(out, expected, "a fifo is first-in first-out");
            }
            assert_eq!(
                _z_fifo_mt_try_pull(
                    (&mut out as *mut usize).cast::<c_void>(),
                    ctx,
                    Some(move_usize)
                ),
                Z_RES_CHANNEL_NODATA
            );
            assert_eq!(_z_fifo_mt_close(ctx.cast()), Z_OK);
            assert_eq!(
                _z_fifo_mt_pull(
                    (&mut out as *mut usize).cast::<c_void>(),
                    ctx,
                    Some(move_usize)
                ),
                Z_RES_CHANNEL_CLOSED,
                "a drained CLOSED fifo reports closure instead of blocking"
            );
            _z_fifo_mt_clear(&mut fifo, Some(free_usize));
        }
    }

    #[test]
    fn a_full_ring_keeps_the_newest_and_a_full_fifo_would_block() {
        let mut ring = _z_ring_mt_t {
            handle: core::ptr::null_mut(),
            _pad: [0; RING_MT_BYTES - core::mem::size_of::<*mut c_void>()],
        };
        unsafe {
            assert_eq!(_z_ring_mt_init(&mut ring, 2), Z_OK);
            let ctx = (&mut ring as *mut _z_ring_mt_t).cast::<c_void>();
            for value in 1..=4usize {
                assert_eq!(_z_ring_mt_push(elem(value), ctx, Some(free_usize)), Z_OK);
            }
            let mut out: usize = 0;
            let dst = (&mut out as *mut usize).cast::<c_void>();
            assert_eq!(_z_ring_mt_pull(dst, ctx, Some(move_usize)), Z_OK);
            assert_eq!(out, 3, "the ring evicted 1 and 2, keeping the newest two");
            assert_eq!(_z_ring_mt_pull(dst, ctx, Some(move_usize)), Z_OK);
            assert_eq!(out, 4);
            assert_eq!(
                _z_ring_mt_try_pull(dst, ctx, Some(move_usize)),
                Z_RES_CHANNEL_NODATA
            );
            _z_ring_mt_clear(&mut ring, Some(free_usize));
        }
    }

    /// A full ring that is closed refuses a push with the closure and evicts nothing: the element
    /// it held first is still the first pulled.
    #[test]
    fn a_closed_full_ring_refuses_a_push_and_evicts_nothing() {
        let mut ring = _z_ring_mt_t {
            handle: core::ptr::null_mut(),
            _pad: [0; RING_MT_BYTES - core::mem::size_of::<*mut c_void>()],
        };
        unsafe {
            assert_eq!(_z_ring_mt_init(&mut ring, 2), Z_OK);
            let ctx = (&mut ring as *mut _z_ring_mt_t).cast::<c_void>();
            for value in 1..=2usize {
                assert_eq!(_z_ring_mt_push(elem(value), ctx, Some(free_usize)), Z_OK);
            }
            assert_eq!(_z_ring_mt_close(ctx.cast()), Z_OK);
            let refused = elem(3);
            assert_eq!(
                _z_ring_mt_push(refused, ctx, Some(free_usize)),
                Z_RES_CHANNEL_CLOSED
            );
            let mut raw = refused.cast_mut();
            free_usize(&mut raw);
            let mut out: usize = 0;
            let dst = (&mut out as *mut usize).cast::<c_void>();
            assert_eq!(_z_ring_mt_pull(dst, ctx, Some(move_usize)), Z_OK);
            assert_eq!(out, 1, "nothing was evicted for the refused push");
            _z_ring_mt_clear(&mut ring, Some(free_usize));
        }
    }

    /// The user's weak references are counted without the one the strong set holds, and a block
    /// no strong reference holds counts every weak.
    #[test]
    fn the_weak_count_leaves_out_the_strong_sets_own() {
        let mut cnt: *mut c_void = core::ptr::null_mut();
        unsafe {
            assert_eq!(_z_rc_init(&mut cnt), Z_OK);
            assert_eq!(_z_rc_weak_count(cnt), 0);
            assert_eq!(_z_rc_increase_weak(cnt), Z_OK);
            assert_eq!(_z_rc_weak_count(cnt), 1);
            let mut weak = cnt;
            assert!(_z_rc_decrease_strong(&mut cnt));
            assert_eq!(_z_rc_weak_count(weak), 1);
            assert!(_z_rc_decrease_weak(&mut weak));
        }
    }

    /// pico's single-threaded fifo: a full push frees the NEW element and keeps
    /// what is held, and a pull on an empty open fifo returns at once with `Z_OK`
    /// and the destination untouched (`_z_fifo_push_drop`, and the `#else` arm of
    /// `_z_fifo_mt_pull`). The ring's pull answers the same.
    #[cfg(not(feature = "multi-thread"))]
    #[test]
    fn a_single_threaded_fifo_drops_the_newest_and_never_blocks() {
        static FREED: std::sync::Mutex<Vec<usize>> = std::sync::Mutex::new(Vec::new());
        unsafe extern "C" fn record_free(slot: *mut *mut c_void) {
            FREED.lock().unwrap().push(*slot as usize);
            free_usize(slot);
        }
        let mut fifo = _z_fifo_mt_t {
            handle: core::ptr::null_mut(),
            _pad: [0; FIFO_MT_BYTES - core::mem::size_of::<*mut c_void>()],
        };
        unsafe {
            assert_eq!(_z_fifo_mt_init(&mut fifo, 2), Z_OK);
            let ctx = (&mut fifo as *mut _z_fifo_mt_t).cast::<c_void>();
            let third = elem(3);
            assert_eq!(_z_fifo_mt_push(elem(1), ctx, Some(record_free)), Z_OK);
            assert_eq!(_z_fifo_mt_push(elem(2), ctx, Some(record_free)), Z_OK);
            assert_eq!(
                _z_fifo_mt_push(third, ctx, Some(record_free)),
                Z_OK,
                "a full single-threaded push does not block"
            );
            assert_eq!(
                FREED.lock().unwrap().as_slice(),
                &[third as usize],
                "the element freed is the new one"
            );
            let mut out: usize = 0;
            let dst = (&mut out as *mut usize).cast::<c_void>();
            for expected in 1..=2usize {
                assert_eq!(_z_fifo_mt_pull(dst, ctx, Some(move_usize)), Z_OK);
                assert_eq!(out, expected, "the fifo kept what it held");
            }
            out = 99;
            assert_eq!(
                _z_fifo_mt_pull(dst, ctx, Some(move_usize)),
                Z_OK,
                "an empty open fifo answers at once"
            );
            assert_eq!(out, 99, "and moves nothing into the destination");
            assert_eq!(_z_fifo_mt_close(ctx.cast()), Z_OK);
            assert_eq!(
                _z_fifo_mt_pull(dst, ctx, Some(move_usize)),
                Z_RES_CHANNEL_CLOSED
            );
            _z_fifo_mt_clear(&mut fifo, Some(free_usize));
        }
        let mut ring = _z_ring_mt_t {
            handle: core::ptr::null_mut(),
            _pad: [0; RING_MT_BYTES - core::mem::size_of::<*mut c_void>()],
        };
        unsafe {
            assert_eq!(_z_ring_mt_init(&mut ring, 2), Z_OK);
            let ctx = (&mut ring as *mut _z_ring_mt_t).cast::<c_void>();
            let mut out: usize = 99;
            let dst = (&mut out as *mut usize).cast::<c_void>();
            assert_eq!(_z_ring_mt_pull(dst, ctx, Some(move_usize)), Z_OK);
            assert_eq!(
                out, 99,
                "an empty open ring answers at once, moving nothing"
            );
            _z_ring_mt_clear(&mut ring, Some(free_usize));
        }
    }

    #[cfg(feature = "multi-thread")]
    #[test]
    fn a_blocked_fifo_pull_wakes_on_a_push_from_another_thread() {
        // The property the whole channel bundle rests on: `z_*_channel_*_recv`
        // is a BLOCKING call an application thread makes while the session's
        // read task pushes. A non-blocking stand-in would pass every ordering
        // test above and still spin a real program at 100% CPU.
        let fifo = Box::into_raw(Box::new(_z_fifo_mt_t {
            handle: core::ptr::null_mut(),
            _pad: [0; FIFO_MT_BYTES - core::mem::size_of::<*mut c_void>()],
        }));
        unsafe {
            assert_eq!(_z_fifo_mt_init(fifo, 4), Z_OK);
            /// The collection's place, handed to the producer's thread whole: an address made an
            /// integer would come back a pointer to nothing.
            #[derive(Clone, Copy)]
            struct Place(*mut c_void);
            // SAFETY: the collection outlives both threads, and its channel takes its own lock.
            unsafe impl Send for Place {}
            impl Place {
                fn at(self) -> *mut c_void {
                    self.0
                }
            }
            let ctx = Place(fifo.cast::<c_void>());
            let producer = std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(50));
                assert_eq!(_z_fifo_mt_push(elem(77), ctx.at(), Some(free_usize)), Z_OK);
            });
            let mut out: usize = 0;
            let started = std::time::Instant::now();
            assert_eq!(
                _z_fifo_mt_pull(
                    (&mut out as *mut usize).cast::<c_void>(),
                    ctx.at(),
                    Some(move_usize)
                ),
                Z_OK
            );
            assert_eq!(out, 77);
            assert!(
                started.elapsed() >= std::time::Duration::from_millis(40),
                "the pull returned before the producer ran, so it did not block"
            );
            producer.join().expect("producer thread");
            _z_fifo_mt_clear(fifo, Some(free_usize));
            drop(Box::from_raw(fifo));
        }
    }

    #[test]
    fn a_new_fifo_and_a_new_ring_start_empty_and_open() {
        // SAFETY: each collection is made here, read while live and freed once.
        unsafe {
            let fifo = _z_fifo_mt_new(2);
            assert!(!fifo.is_null());
            assert_eq!(
                _z_fifo_mt_try_pull(core::ptr::null_mut(), fifo.cast(), None),
                Z_RES_CHANNEL_NODATA
            );
            _z_fifo_mt_free(fifo, None);
            let ring = _z_ring_mt_new(2);
            assert!(!ring.is_null());
            assert_eq!(
                _z_ring_mt_try_pull(core::ptr::null_mut(), ring.cast(), None),
                Z_RES_CHANNEL_NODATA
            );
            _z_ring_mt_free(ring, None);
        }
    }

    /// A NULL where a collection, a count or the move of an element is asked is refused as a NULL and
    /// takes nothing, and a collection that holds no channel is refused as an invalid one. Turned red
    /// by an element taken with nothing to move it, or by either answered with the other's code.
    #[test]
    fn a_null_is_refused_as_one_and_takes_nothing() {
        let null = core::ptr::null_mut::<c_void>();
        let mut out: usize = 0;
        let dst = (&mut out as *mut usize).cast::<c_void>();
        // SAFETY: the collections' bytes are the test's own, zeroed ones hold no channel, and each
        // that holds one is cleared once.
        unsafe {
            assert_eq!(_z_rc_init(core::ptr::null_mut()), Z_ERR_NULL);
            assert_eq!(_z_fifo_mt_init(core::ptr::null_mut(), 2), Z_ERR_NULL);
            assert_eq!(_z_ring_mt_init(core::ptr::null_mut(), 2), Z_ERR_NULL);
            assert_eq!(_z_fifo_mt_close(core::ptr::null_mut()), Z_ERR_NULL);
            assert_eq!(_z_ring_mt_close(core::ptr::null_mut()), Z_ERR_NULL);
            assert_eq!(_z_fifo_mt_pull(dst, null, Some(move_usize)), Z_ERR_NULL);
            assert_eq!(_z_ring_mt_try_pull(dst, null, Some(move_usize)), Z_ERR_NULL);

            let mut fifo = core::mem::MaybeUninit::<_z_fifo_mt_t>::zeroed();
            let ctx = fifo.as_mut_ptr().cast::<c_void>();
            assert_eq!(_z_fifo_mt_close(fifo.as_mut_ptr()), Z_EINVAL);
            assert_eq!(_z_fifo_mt_pull(dst, ctx, Some(move_usize)), Z_EINVAL);
            assert_eq!(_z_fifo_mt_init(fifo.as_mut_ptr(), 2), Z_OK);
            assert_eq!(_z_fifo_mt_push(elem(7), ctx, Some(free_usize)), Z_OK);
            assert_eq!(_z_fifo_mt_pull(dst, ctx, None), Z_ERR_NULL);
            assert_eq!(_z_fifo_mt_try_pull(dst, ctx, None), Z_ERR_NULL);
            assert_eq!(out, 0, "nothing was moved");
            assert_eq!(_z_fifo_mt_pull(dst, ctx, Some(move_usize)), Z_OK);
            assert_eq!(out, 7, "and the element was still there");
            assert_eq!(
                _z_fifo_mt_try_pull(dst, ctx, None),
                Z_RES_CHANNEL_NODATA,
                "with none in it there is nothing to move"
            );
            _z_fifo_mt_clear(fifo.as_mut_ptr(), Some(free_usize));
        }
    }

    #[test]
    fn clear_releases_every_element_still_held() {
        // The leak this catches is invisible to the ordering tests: they drain
        // what they push. A channel dropped with elements in flight (the
        // ordinary `z_drop(handler)` path) must free them.
        let mut fifo = _z_fifo_mt_t {
            handle: core::ptr::null_mut(),
            _pad: [0; FIFO_MT_BYTES - core::mem::size_of::<*mut c_void>()],
        };
        static FREED: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "C" fn counting_free(slot: *mut *mut c_void) {
            FREED.fetch_add(1, Ordering::Relaxed);
            unsafe { free_usize(slot) };
        }
        unsafe {
            assert_eq!(_z_fifo_mt_init(&mut fifo, 8), Z_OK);
            let ctx = (&mut fifo as *mut _z_fifo_mt_t).cast::<c_void>();
            for value in 1..=5usize {
                assert_eq!(_z_fifo_mt_push(elem(value), ctx, Some(counting_free)), Z_OK);
            }
            _z_fifo_mt_clear(&mut fifo, Some(counting_free));
            assert_eq!(FREED.load(Ordering::Relaxed), 5);
        }
    }
}

#[cfg(test)]
mod ring_tests {
    use super::*;

    /// How many elements [`count_free`] released.
    static RELEASED: AtomicUsize = AtomicUsize::new(0);

    /// A free function that counts and releases nothing: the elements are the test's own.
    unsafe extern "C" fn count_free(_slot: *mut *mut c_void) {
        RELEASED.fetch_add(1, Ordering::SeqCst);
    }

    /// The places of a ring are taken once: a push past them is handed back, a pull frees one,
    /// and the next push takes it round the ring, oldest first throughout. Turned red by a ring
    /// that grows past its capacity or that wraps to the wrong place.
    #[test]
    fn a_ring_holds_its_capacity_and_wraps_oldest_first() {
        let at = core::ptr::without_provenance_mut::<c_void>;
        let mut ring = Ring::with_capacity(3).expect("the test's heap");
        for bits in 1..=3 {
            assert_eq!(ring.push_back(at(bits)), Ok(()));
        }
        assert!(ring.is_full());
        assert_eq!(
            ring.push_back(at(4)),
            Err(at(4)),
            "no place past the capacity"
        );
        assert_eq!(ring.pop_front(), Some(at(1)));
        assert_eq!(
            ring.push_back(at(4)),
            Ok(()),
            "the freed place, round the ring"
        );
        let pulled: Vec<*mut c_void> = core::iter::from_fn(|| ring.pop_front()).collect();
        assert_eq!(pulled, [at(2), at(3), at(4)]);
        assert!(ring.is_empty());
    }

    /// A ring of no places holds nothing and takes no memory, and a ring whose places the heap
    /// refuses is refused. Turned red by places taken as a push needs them.
    #[test]
    fn a_ring_of_no_places_holds_nothing_and_a_refused_one_is_refused() {
        let mut none = crate::test_heap::refused(|| Ring::with_capacity(0)).expect("no memory");
        assert!(none.is_full() && none.is_empty());
        let seven = core::ptr::without_provenance_mut::<c_void>(7);
        assert_eq!(none.push_back(seven), Err(seven));
        assert_eq!(none.pop_front(), None);
        assert!(crate::test_heap::refused(|| Ring::with_capacity(4)).is_err());
    }

    /// A ring collection of no places releases what is pushed into it once, at the push, and
    /// keeps nothing. Turned red by an element kept past the ring's capacity, or leaked.
    #[test]
    fn a_ring_collection_of_no_places_releases_each_push() {
        // SAFETY: the collection's bytes are the test's own, and the element is a pointer the
        // free function never reads.
        unsafe {
            let mut ring = core::mem::MaybeUninit::<_z_ring_mt_t>::zeroed();
            assert_eq!(_z_ring_mt_init(ring.as_mut_ptr(), 0), Z_OK);
            let before = RELEASED.load(Ordering::SeqCst);
            let elem = core::ptr::NonNull::<u8>::dangling()
                .as_ptr()
                .cast::<c_void>();
            let pushed =
                _z_ring_mt_push(elem, ring.as_mut_ptr().cast::<c_void>(), Some(count_free));
            assert_eq!(pushed, Z_OK);
            assert_eq!(
                RELEASED.load(Ordering::SeqCst),
                before + 1,
                "released at the push"
            );
            _z_ring_mt_clear(ring.as_mut_ptr(), Some(count_free));
            assert_eq!(
                RELEASED.load(Ordering::SeqCst),
                before + 1,
                "nothing was kept"
            );
        }
    }
}
