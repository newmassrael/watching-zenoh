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
#[cfg(not(all(feature = "model", feature = "os-host")))]
use core::sync::atomic::AtomicUsize as RcCount;
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicUsize, Ordering};
#[cfg(all(feature = "model", feature = "os-host"))]
use wz_host_sync::atomic::AtomicUsize as RcCount;

use wz_platform::os::{condvar_in, mutex_in, Condvar, Mutex};
#[cfg(feature = "multi-thread")]
use wz_platform::sync::Lock;
use wz_session_core::diag::Doublings;

use crate::abi::TakeFacts;
use crate::bytes::NoRoom;
use crate::prelude::*;

use crate::ffi::{guard_val, guarded};
use crate::result::{
    ZResult, Z_EINVAL, Z_ERR_GENERIC, Z_ERR_NULL, Z_ERR_OVERFLOW, Z_ERR_SYSTEM_OUT_OF_MEMORY, Z_OK,
    Z_RES_CHANNEL_CLOSED, Z_RES_CHANNEL_NODATA,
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
    strong: RcCount,
    weak: RcCount,
}

/// Allocate a fresh counter (pico `_z_rc_init`). `strong = weak = 1`.
#[no_mangle]
pub unsafe extern "C" fn _z_rc_init(cnt: *mut *mut c_void) -> ZResult {
    guarded(|| {
        if cnt.is_null() {
            return Z_ERR_NULL;
        }
        let block = match crate::bytes::try_box(RcBlock {
            strong: RcCount::new(1),
            weak: RcCount::new(1),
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
///
/// The caller clears the value at `true`, so what every other holder did with it before its
/// release happens before this returns, whether or not a weak keeps the block. The order is the
/// decrement's own, not a fence's after it, which ThreadSanitizer does not read; the lock a build with
/// threads takes beside it is for the channels.
///
/// A channel left with one holder is closed here, in a build with threads.
///
/// # Safety
/// `cnt` is null or the second word of a counted reference as pico's header lays every one out
/// (`{ _val, _cnt }`, `_Z_REFCOUNT_DEFINE_STRUCTS`), whose value stands while it is counted.
#[no_mangle]
pub unsafe extern "C" fn _z_rc_decrease_strong(cnt: *mut *mut c_void) -> bool {
    guard_val(|| {
        if cnt.is_null() {
            return false;
        }
        let Some(block) = rc_block(*cnt) else {
            return false;
        };
        #[cfg(feature = "multi-thread")]
        let before = leave_channel(cnt, block);
        #[cfg(not(feature = "multi-thread"))]
        let before = block.strong.fetch_sub(1, Ordering::AcqRel);
        if before > 1 {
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
        // The last one frees the counters, which no other holder may still be reading.
        if block.weak.fetch_sub(1, Ordering::AcqRel) > 1 {
            return false;
        }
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
    /// the NEW element is freed and the collection keeps what it holds. A reply dropped so is
    /// told of behind the last one held ([`ChannelState::lost`]), and every element dropped so is
    /// counted for the program's log ([`ChannelState::dropped`]).
    #[cfg(not(feature = "multi-thread"))]
    DropNewest,
    /// pico `_z_ring_mt_push` → `_z_ring_push_force_drop`: evict the OLDEST
    /// element and free it, so the newest `capacity` are always retained. Counted for the
    /// program's log ([`ChannelState::dropped`]).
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
    /// The element that says replies were lost here for want of memory, or of a place in a fifo that
    /// waits for none ([`FIFO_FULL`]), null while none was: the
    /// block of a lost one, made the error reply of [`crate::get::say_lost_in`], and pulled after
    /// the last element of the closed channel ([`Self::next`]).
    #[cfg(feature = "query")]
    lost: AtomicPtr<c_void>,
    /// How many elements this channel dropped for want of a place, each doubling of which the
    /// program's log is told: a push answers its caller nothing of it.
    dropped: Doublings,
}

impl ChannelState {
    /// The next element a pull is handed, taken out: the oldest held, and behind the last of a
    /// closed channel the word of what it lost, once.
    fn next(&mut self) -> Option<*mut c_void> {
        let held = self.items.pop_front();
        #[cfg(feature = "query")]
        if held.is_none() && self.closed {
            let said = core::mem::replace(self.lost.get_mut(), core::ptr::null_mut());
            return (!said.is_null()).then_some(said);
        }
        held
    }

    /// Whether [`Self::next`] has nothing to hand.
    fn has_none(&mut self) -> bool {
        #[cfg(feature = "query")]
        if self.closed && !self.lost.get_mut().is_null() {
            return false;
        }
        self.items.is_empty()
    }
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
    /// The channel made before this one, of those that stand. Read and written under
    /// [`CHANNELS`]'s lock alone.
    #[cfg(feature = "multi-thread")]
    older: AtomicPtr<Channel>,
}

/// The newest of the channels that stand, each naming the one before it: what tells a counted
/// reference to a channel from one to anything else, as pico counts them all with one function.
#[cfg(feature = "multi-thread")]
static CHANNELS: Lock<AtomicPtr<Channel>> = Lock::new(AtomicPtr::new(core::ptr::null_mut()));

/// Let go of one strong reference of `block`, whose place in the reference is `cnt`, and answer how
/// many there were. A channel left with one holder is closed: a push that waits for a place in it
/// would wait for a pull no one is left to make, and the undeclare that waits for that push with
/// it. pico leaves both waiting. The holder left may be the program's handler, whose channel its
/// callback has closed already.
///
/// The channel cannot go meanwhile: its last holder takes it off [`CHANNELS`] before it frees it.
///
/// # Safety
/// As [`_z_rc_decrease_strong`]'s, and `block` is `*cnt`'s.
#[cfg(feature = "multi-thread")]
unsafe fn leave_channel(cnt: *mut *mut c_void, block: &RcBlock) -> usize {
    let (before, closed) = CHANNELS.with(|newest| {
        // With no channel, or as the last holder, nothing is read of the value.
        let mut at = if block.strong.load(Ordering::Relaxed) > 1 {
            *newest.get_mut()
        } else {
            core::ptr::null_mut()
        };
        if !at.is_null() {
            // SAFETY: the caller's: the word before the counter names the value, which this
            // reference still holds. A channel's value starts with the channel's handle.
            let value = unsafe { cnt.sub(1).read() }.cast::<*mut Channel>();
            let named = if value.is_null() {
                core::ptr::null_mut()
            } else {
                // SAFETY: as above.
                unsafe { value.read() }
            };
            while !at.is_null() && !core::ptr::eq(at, named) {
                // SAFETY: a channel on the list stands while the list's lock is held.
                at = unsafe { &(*at).older }.load(Ordering::Relaxed);
            }
        }
        let before = block.strong.fetch_sub(1, Ordering::AcqRel);
        let closed = before == 2 && !at.is_null();
        if closed {
            // SAFETY: as above.
            unsafe { &*at }.shut();
        }
        (before, closed)
    });
    if closed {
        crate::process_pool::HELD_ROOM.tell();
    }
    before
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
                    #[cfg(feature = "query")]
                    lost: AtomicPtr::new(core::ptr::null_mut()),
                    dropped: Doublings::new(),
                })
            });
            condvar_in(NonNull::new_unchecked(addr_of_mut!((*at).not_empty)));
            condvar_in(NonNull::new_unchecked(addr_of_mut!((*at).not_full)));
            #[cfg(feature = "multi-thread")]
            addr_of_mut!((*at).older).write(AtomicPtr::new(core::ptr::null_mut()));
        }
    }

    /// Take no more elements, and wake every push and pull that waits.
    fn shut(&self) {
        self.state.lock().closed = true;
        self.not_empty.notify_all();
        self.not_full.notify_all();
    }

    /// Put the channel at `at` on [`CHANNELS`].
    ///
    /// # Safety
    /// `at` is a boxed channel's, not on the list, and stands until [`Self::unlist`] has taken it
    /// off.
    #[cfg(feature = "multi-thread")]
    unsafe fn list(at: *mut Self) {
        CHANNELS.with(|newest| {
            let older = core::mem::replace(newest.get_mut(), at);
            // SAFETY: the caller's.
            unsafe { &(*at).older }.store(older, Ordering::Relaxed);
        });
    }

    /// Take the channel at `at` off [`CHANNELS`].
    ///
    /// # Safety
    /// `at` is a channel on the list.
    #[cfg(feature = "multi-thread")]
    unsafe fn unlist(at: *mut Self) {
        CHANNELS.with(|newest| {
            // SAFETY: every channel on the list stands, the caller's among them.
            let older = unsafe { &(*at).older }.load(Ordering::Relaxed);
            let first = newest.get_mut();
            if core::ptr::eq(*first, at) {
                *first = older;
                return;
            }
            let mut newer = *first;
            while !newer.is_null() {
                // SAFETY: as above.
                let next = unsafe { &(*newer).older };
                let named = next.load(Ordering::Relaxed);
                if core::ptr::eq(named, at) {
                    next.store(older, Ordering::Relaxed);
                    return;
                }
                newer = named;
            }
        });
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
    let channel = Box::into_raw(channel);
    #[cfg(feature = "multi-thread")]
    Channel::list(channel);
    slot.cast::<*mut c_void>().write(channel.cast::<c_void>());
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

/// The elements zenoh-pico's channels hold, each by the number it leaves in one whose take was
/// refused ([`RefusedTake`]), in the bits an address of a cell has none in.
#[derive(Clone, Copy)]
#[repr(usize)]
pub(crate) enum ChannelElement {
    /// An element of a test, which names its facts itself in its third word.
    #[cfg(test)]
    Tests = 0,
    Sample = 1,
    #[cfg(feature = "queryable")]
    Query = 2,
    #[cfg(feature = "query")]
    Reply = 3,
}

/// The bits of the number a [`ChannelElement`] is.
const CHANNEL_ELEMENT: usize = 3;
const _: () = assert!(align_of::<crate::abi::Cell<()>>() > CHANNEL_ELEMENT);

/// The bytes the block of an element a channel holds has at least, whose cell is `cell` bytes: its
/// handle and the word behind that.
pub(crate) const fn channel_element_bytes(cell: usize) -> usize {
    let least = size_of::<[*mut u8; 2]>();
    if cell > least {
        cell
    } else {
        least
    }
}

// On a target of any width that word is one no reader of the element gives another meaning: padding
// in a query and a reply, whose cells are the handle alone, and in a sample one of the key words this
// crate leaves alone, before the payload a program reads.
const _: () = {
    use core::mem::offset_of;
    const WORD: usize = size_of::<*mut u8>();
    #[cfg(feature = "queryable")]
    assert!(offset_of!(crate::query::z_owned_query_t, _pad) == WORD);
    #[cfg(feature = "queryable")]
    assert!(size_of::<crate::query::z_owned_query_t>() >= channel_element_bytes(0));
    #[cfg(feature = "query")]
    assert!(offset_of!(crate::get::z_owned_reply_t, _pad) == WORD);
    #[cfg(feature = "query")]
    assert!(size_of::<crate::get::z_owned_reply_t>() >= channel_element_bytes(0));
    assert!(offset_of!(crate::pubsub::SampleCell, shape) == WORD);
    assert!(offset_of!(crate::pubsub::SampleShape, payload) >= WORD);
};

/// A take of a lent element refused for want of memory or room (`crate::abi::element_take_into`),
/// kept for the channel the empty element is handed to next: zenoh-pico's channel macro takes the
/// element and pushes it without reading what the take answered
/// (`vendor/zenoh-pico/include/zenoh-pico/api/handlers.h` @ `elem_take_f(internal_elem, elem);`),
/// and what lent the element outlives both calls. It lies in the empty element itself, behind its
/// null handle, where nothing else reads one: so it goes where the element goes, ends with it, and
/// there are as many as there are such elements, on whatever threads.
pub(crate) struct RefusedTake {
    dst: *mut u8,
    src: *mut u8,
    facts: &'static TakeFacts,
}

/// Whether a take was ever refused so, for a push to read one word in a process that never ran
/// short: whoever pushes the element refused it on its own thread before.
static EVER_REFUSED: AtomicBool = AtomicBool::new(false);

impl RefusedTake {
    /// Leave in the empty element at `dst` that its take out of `src` was refused.
    ///
    /// # Safety
    /// `dst` is a null block of the element `of`, `facts` those of its take, and `src` the cell it
    /// was to be taken out of.
    #[cold]
    #[inline(never)]
    pub(crate) unsafe fn leave_in(
        dst: *mut u8,
        src: *mut u8,
        of: ChannelElement,
        facts: &'static TakeFacts,
    ) {
        let words = dst.cast::<*mut u8>();
        // SAFETY: the caller's: the block of such an element has a word behind its handle
        // ([`channel_element_bytes`]), and a test's has a third.
        unsafe {
            words.add(1).write(src.map_addr(|at| at | of as usize));
            #[cfg(test)]
            if matches!(of, ChannelElement::Tests) {
                let facts = core::ptr::from_ref(facts).cast_mut();
                words.add(2).write(facts.cast());
            }
        }
        #[cfg(not(test))]
        let _ = facts;
        EVER_REFUSED.store(true, Ordering::Relaxed);
    }

    /// The refused take the element at `elem` was left empty by; `None` for one that holds something,
    /// and for the empty element an empty loan was taken as.
    ///
    /// # Safety
    /// `elem` is an element of one of zenoh-pico's channels ([`ChannelElement`]) whose take by this
    /// thread is the last thing done to it, or one that opens with a word that is not null.
    unsafe fn of(elem: *mut u8) -> Option<Self> {
        let words = elem.cast::<*mut u8>();
        // SAFETY: the caller's.
        let left = unsafe {
            if !words.read().is_null() {
                return None;
            }
            words.add(1).read()
        };
        if left.is_null() {
            return None;
        }
        let facts: &'static TakeFacts = match left.addr() & CHANNEL_ELEMENT {
            1 => &crate::pubsub::z_owned_sample_t::TAKE,
            #[cfg(feature = "queryable")]
            2 => &crate::query::z_owned_query_t::TAKE,
            #[cfg(feature = "query")]
            3 => &crate::get::z_owned_reply_t::TAKE,
            // SAFETY: a test's element, which `leave_in` left the facts in.
            #[cfg(test)]
            0 => unsafe { &*words.add(2).read().cast::<TakeFacts>() },
            _ => return None,
        };
        Some(Self {
            dst: elem,
            src: left.map_addr(|at| at & !CHANNEL_ELEMENT),
            facts,
        })
    }

    /// Whether the element is a reply.
    fn is_reply(&self) -> bool {
        #[cfg(feature = "query")]
        return matches!(self.facts.channel, Some(ChannelElement::Reply));
        #[cfg(not(feature = "query"))]
        false
    }

    /// The take made again.
    ///
    /// # Safety
    /// The push of the element is under way, so the element and what lends it both stand.
    unsafe fn again(&self) -> ZResult {
        // SAFETY: the caller's, and the arguments are those the take was made with.
        unsafe { crate::abi::element_take_into(self.dst, self.src, self.facts) }
    }
}

/// How a push ends the take of an element it was handed empty.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Settled {
    /// The element holds what it was to hold, for which the channel gave up so many it held.
    Taken(usize),
    /// The channel closed first.
    Closed,
    /// The take was refused for good, as the code says, and the channel is so many elements short,
    /// this one among them.
    Lost(usize, ZResult),
}

/// End the take of the element at `elem` where it was refused, as [`push`] is asked to put the
/// element into `channel`: a channel with no memory for a new element is one with no place for it.
/// `None` where the element is one to push; else what the push answers, the element released.
///
/// # Safety
/// As [`push`]'s.
#[cold]
#[inline(never)]
unsafe fn settle_refused_take(
    channel: &Channel,
    elem: *mut c_void,
    free_f: z_element_free_f,
    policy: FullPolicy,
) -> Option<ZResult> {
    // SAFETY: the caller's.
    let refused = unsafe { RefusedTake::of(elem.cast()) }?;
    // SAFETY: the caller's.
    let settled = unsafe {
        match policy {
            #[cfg(feature = "multi-thread")]
            FullPolicy::Block => wait_for_memory(channel, &refused),
            FullPolicy::EvictOldest => evict_for_memory(channel, &refused, free_f),
            // Nobody to wait for, as with no place for it.
            #[cfg(not(feature = "multi-thread"))]
            FullPolicy::DropNewest => match refused.again() {
                Z_OK => Settled::Taken(0),
                code => Settled::Lost(1, code),
            },
        }
    };
    let (gone, code) = match settled {
        Settled::Taken(gone) => {
            tell_lost(gone);
            return None;
        }
        Settled::Closed => {
            if let Some(free) = free_f {
                let mut raw = elem;
                // SAFETY: the caller's: the element is this call's to release.
                unsafe { free(&mut raw) };
            }
            return Some(Z_RES_CHANNEL_CLOSED);
        }
        Settled::Lost(gone, code) => (gone, code),
    };
    tell_lost(gone);
    // SAFETY: the caller's: the element is this call's to release.
    unsafe { lose(channel, refused.is_reply(), elem, free_f) };
    Some(code)
}

/// Let go of `elem`, which `channel` lost for want of memory or of a place: a program that pulls
/// would else take the replies it was handed for all there were. The block of a lost reply stays behind as the word
/// of it ([`ChannelState::lost`]), so that the word needs no memory where there was none, and
/// takes the place of the one before it, which is freed.
///
/// # Safety
/// `elem` is this call's to release with `free_f`, and an owned reply where `reply` says so.
unsafe fn lose(channel: &Channel, reply: bool, elem: *mut c_void, free_f: z_element_free_f) {
    let mut gone = elem;
    #[cfg(feature = "query")]
    if wz_session_core::session_tables::MAY_TELL_CUT && reply {
        // SAFETY: the caller's: an owned reply, let go of here.
        unsafe { crate::get::say_lost_in(gone) };
        gone = core::mem::replace(channel.state.lock().lost.get_mut(), gone);
    }
    #[cfg(not(feature = "query"))]
    let _ = (channel, reply);
    if let Some(free) = free_f.filter(|_| !gone.is_null()) {
        // SAFETY: the caller's; freed with no lock held.
        unsafe { free(&mut gone) };
    }
}

/// The most a push waits, in milliseconds, with nothing given back and nothing left in its channel:
/// zenoh-pico's own lease, past which the peers of a session whose thread waits here count it gone.
#[cfg(feature = "multi-thread")]
const MEMORY_PATIENCE_MS: u64 = if cfg!(test) { 20 } else { 10_000 };

/// Make `refused` again as the program gives back what it holds. While the channel holds an element
/// this is a full fifo's wait: the program takes the elements out and drops them, which makes the
/// room. A channel with none left is no reason the memory is held, so a program that holds all there
/// is elsewhere and drops none of it is given up on ([`MEMORY_PATIENCE_MS`]), and one that holds
/// nothing at once, as no drop would make room.
///
/// # Safety
/// As [`RefusedTake::again`]'s.
#[cfg(feature = "multi-thread")]
unsafe fn wait_for_memory(channel: &Channel, refused: &RefusedTake) -> Settled {
    let room = crate::process_pool::HELD_ROOM.wait();
    loop {
        let (seen, settled) = room.ask(|| {
            if channel.state.lock().closed {
                return Some(Settled::Closed);
            }
            let may_come = crate::process_pool::room_may_come();
            // SAFETY: the caller's.
            match unsafe { refused.again() } {
                Z_OK => Some(Settled::Taken(0)),
                Z_ERR_SYSTEM_OUT_OF_MEMORY if may_come => None,
                code => Some(Settled::Lost(1, code)),
            }
        });
        if let Some(settled) = settled {
            return settled;
        }
        let told = room.past(seen, MEMORY_PATIENCE_MS);
        if !told && channel.state.lock().items.is_empty() {
            return Settled::Lost(1, Z_ERR_SYSTEM_OUT_OF_MEMORY);
        }
    }
}

/// Make `refused` again as the ring lets go of its elements, the oldest first, until it has the
/// memory or the ring holds none.
///
/// # Safety
/// As [`RefusedTake::again`]'s and [`push`]'s.
unsafe fn evict_for_memory(
    channel: &Channel,
    refused: &RefusedTake,
    free_f: z_element_free_f,
) -> Settled {
    let mut gone: usize = 0;
    loop {
        // SAFETY: the caller's.
        let code = unsafe { refused.again() };
        if code == Z_OK {
            return Settled::Taken(gone);
        }
        gone = gone.saturating_add(1);
        let oldest = match free_f {
            Some(_) if code == Z_ERR_SYSTEM_OUT_OF_MEMORY => {
                let mut state = channel.state.lock();
                if state.closed {
                    return Settled::Closed;
                }
                state.items.pop_front()
            }
            _ => None,
        };
        let Some(raw) = oldest else {
            return Settled::Lost(gone, code);
        };
        // SAFETY: the caller's: an element of the ring, taken out of it.
        unsafe { lose(channel, refused.is_reply(), raw, free_f) };
    }
}

/// Let go of `elem`, which the full fifo `channel` has no place for. zenoh-pico's channel macro
/// answers its caller nothing of a push, and the program is told of a reply as of one lost for want
/// of memory ([`lose`]). What the element is, its handle says, by the pool it lies in. The drop of a
/// query is the end of its answer, which its asker hears then.
///
/// # Safety
/// As [`push`]'s, the element this call's to release.
#[cfg(not(feature = "multi-thread"))]
#[cold]
#[inline(never)]
unsafe fn drop_newest(channel: &Channel, elem: *mut c_void, free_f: z_element_free_f) {
    #[cfg(feature = "query")]
    let reply = {
        // SAFETY: the caller's: an element opens with its handle.
        let handle = unsafe { elem.cast::<*mut u8>().read() };
        NonNull::new(handle).is_some_and(|at| {
            crate::process_pool::holds_one_of(crate::object_slot::Kind::Reply, at)
        })
    };
    #[cfg(not(feature = "query"))]
    let reply = false;
    // SAFETY: the caller's.
    unsafe { lose(channel, reply, elem, free_f) };
}

/// Tell the program's log that a full channel of `places` has dropped `dropped` elements by now, as
/// `policy` drops them.
#[cold]
#[inline(never)]
fn tell_dropped(policy: FullPolicy, places: usize, dropped: u32) {
    // A ring's program chose to keep the newest alone, so its drops are no warning: they would take
    // the places of the log's records of what went wrong.
    if policy == FullPolicy::EvictOldest {
        wz_session_core::diag_info!(
            "a ring of {places} is full and drops its oldest element (dropped so far: {dropped}): the \
             program receives slower than they come"
        );
    } else {
        wz_session_core::diag_warn!(
            "a fifo of {places} is full and drops its newest element (dropped so far: {dropped}): the \
             program receives slower than they come"
        );
    }
}

/// Tell the program's log of `gone` more elements its channels lost for want of memory: the first,
/// and each time their count doubles.
fn tell_lost(gone: usize) {
    static LOST: AtomicUsize = AtomicUsize::new(0);
    if gone == 0 {
        return;
    }
    let before = LOST.fetch_add(gone, Ordering::Relaxed);
    let lost = before.wrapping_add(gone);
    if before.leading_zeros() != lost.leading_zeros() {
        wz_session_core::diag_warn!(
            "{lost} elements of the program's channels are lost: there is no memory for more of \
             what a program holds at once (HELD_SAMPLES, HELD_REPLIES, HELD_QUERIES, \
             HELD_PAYLOAD_BYTES)"
        );
    }
}

/// Push one element, applying the collection's [`FullPolicy`]. A closed channel frees the element
/// it does not take: pico's channel macro hands the element over whatever the push answers
/// (`api/handlers.h` @ `"%s failed: %i", #collection_push_f, ret`), so one left to it leaks.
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
    if EVER_REFUSED.load(Ordering::Relaxed) {
        if let Some(settled) = settle_refused_take(channel, elem.cast_mut(), free_f, policy) {
            return settled;
        }
    }
    let mut state = channel.state.lock();
    // The element the ring evicted.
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
            // Left to the ring below, which hands it back for want of a place.
            #[cfg(not(feature = "multi-thread"))]
            FullPolicy::DropNewest => {}
        }
    }
    let closed = state.closed;
    // A ring of no places holds nothing even once its oldest is evicted: the new element is
    // released, as a fifo's that drops it is, and not kept past the ring's capacity.
    let refused = if closed {
        Some(elem.cast_mut())
    } else {
        state.items.push_back(elem.cast_mut()).err()
    };
    let dropped = if !closed && (evicted.is_some() || refused.is_some()) {
        state.dropped.count()
    } else {
        None
    };
    let places = state.items.places.len();
    drop(state);
    if let Some(dropped) = dropped {
        tell_dropped(policy, places, dropped);
    }
    if refused.is_none() {
        channel.not_empty.notify_one();
    }
    #[cfg(not(feature = "multi-thread"))]
    if let Some(elem) = refused.filter(|_| !closed && policy == FullPolicy::DropNewest) {
        drop_newest(channel, elem, free_f);
        return Z_OK;
    }
    // Released with the lock let go: the free function is C code that may re-enter this library (a
    // `z_owned_sample_t`'s drop runs this crate's own `z_sample_drop`), and running it under the
    // channel mutex is how a self-deadlock gets built.
    if let Some(free) = free_f {
        for mut raw in [evicted, refused].into_iter().flatten() {
            free(&mut raw);
        }
    }
    if closed {
        Z_RES_CHANNEL_CLOSED
    } else {
        Z_OK
    }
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
    if move_f.is_none() && !state.has_none() {
        return Z_ERR_NULL;
    }
    let popped = state.next();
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
    channel.shut();
    // A push that waits for memory waits on no condition of the channel's.
    #[cfg(feature = "multi-thread")]
    crate::process_pool::HELD_ROOM.tell();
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
    #[cfg(feature = "multi-thread")]
    Channel::unlist(handle.cast::<Channel>());
    let mut channel = Box::from_raw(handle.cast::<Channel>());
    // The only reference there is: no lock to take. A mutex a panic left poisoned on a host still
    // holds the elements, which are ours to release. The state is taken whole, its queue not
    // copied, and the channel goes before the program's free runs.
    let mut drained = core::mem::replace(
        channel.state.get_mut(),
        ChannelState {
            items: Ring {
                places: Box::default(),
                head: 0,
                len: 0,
            },
            closed: true,
            #[cfg(feature = "query")]
            lost: AtomicPtr::new(core::ptr::null_mut()),
            dropped: Doublings::new(),
        },
    );
    drop(channel);
    // With the word of what it lost, which a closed channel hands last.
    drained.closed = true;
    if let Some(free) = free_f {
        while let Some(mut raw) = drained.next() {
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

    /// The last strong release reads what every holder wrote before its own, in every schedule of
    /// two holders within the model checker's bound, with a weak that keeps the block: its caller
    /// clears the value then (pico `_rc_drop`). Turned red by a strong release that neither orders
    /// nor is made under [`CHANNELS`]'s lock: a fence left to the weak's is the last weak's alone.
    #[cfg(all(feature = "model", feature = "os-host", feature = "multi-thread"))]
    #[test]
    fn the_last_strong_release_reads_what_the_other_holder_wrote() {
        use std::sync::Arc;
        use wz_host_sync::atomic::AtomicU32;

        let runs = wz_host_sync::model::check_with(wz_host_sync::model::Search::default(), || {
            let mut cnt: *mut c_void = core::ptr::null_mut();
            // SAFETY: a local counter, one strong for each thread and a weak that outlives both.
            unsafe {
                assert_eq!(_z_rc_init(&mut cnt), Z_OK);
                assert_eq!(_z_rc_increase_strong(cnt), Z_OK);
                assert_eq!(_z_rc_increase_weak(cnt), Z_OK);
            }
            let value = Arc::new((AtomicU32::new(0), AtomicU32::new(0)));
            let release = |mut held: *mut c_void, own: &AtomicU32, other: &AtomicU32| {
                own.store(1, Ordering::Relaxed);
                // SAFETY: the holder's own strong, let go of once.
                if unsafe { _z_rc_decrease_strong(&mut held) } {
                    assert_eq!(
                        other.load(Ordering::Relaxed),
                        1,
                        "the last holder missed what the other wrote"
                    );
                }
            };
            let (theirs, at) = (Arc::clone(&value), cnt as usize);
            let thread = wz_host_sync::spawn_fn(move || {
                release(at as *mut c_void, &theirs.1, &theirs.0);
            })
            .expect("a thread of the model");
            release(cnt, &value.0, &value.1);
            thread.join();
            // SAFETY: the weak taken above, the one hold of the block left.
            unsafe { assert!(_z_rc_decrease_weak(&mut cnt), "the weak was the last") };
        });
        assert!(runs > 1, "one schedule is no search: {runs}");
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
            assert_eq!(
                _z_ring_mt_push(elem(3), ctx, Some(free_usize)),
                Z_RES_CHANNEL_CLOSED
            );
            let mut out: usize = 0;
            let dst = (&mut out as *mut usize).cast::<c_void>();
            assert_eq!(_z_ring_mt_pull(dst, ctx, Some(move_usize)), Z_OK);
            assert_eq!(out, 1, "nothing was evicted for the refused push");
            _z_ring_mt_clear(&mut ring, Some(free_usize));
        }
    }

    /// A closed collection frees the element it refuses, once and at the push, and still holds
    /// what it held. Turned red by an element left to the caller, which pico's channel macro never
    /// frees.
    #[test]
    fn a_closed_collection_frees_the_element_it_refuses() {
        static FREED: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "C" fn counts(slot: *mut *mut c_void) {
            FREED.fetch_add(1, Ordering::Relaxed);
            free_usize(slot);
        }
        // SAFETY: two collections of this frame, and elements the functions above release.
        unsafe {
            let mut fifo = core::mem::MaybeUninit::<_z_fifo_mt_t>::uninit();
            assert_eq!(_z_fifo_mt_init(fifo.as_mut_ptr(), 2), Z_OK);
            let at = fifo.as_mut_ptr().cast::<c_void>();
            assert_eq!(_z_fifo_mt_push(elem(1), at, Some(counts)), Z_OK);
            assert_eq!(_z_fifo_mt_close(fifo.as_mut_ptr()), Z_OK);
            let refused = _z_fifo_mt_push(elem(2), at, Some(counts));
            assert_eq!(refused, Z_RES_CHANNEL_CLOSED);
            assert_eq!(FREED.load(Ordering::Relaxed), 1, "the refused one alone");
            _z_fifo_mt_clear(fifo.as_mut_ptr(), Some(counts));
            assert_eq!(FREED.load(Ordering::Relaxed), 2, "and the held one");

            let mut ring = core::mem::MaybeUninit::<_z_ring_mt_t>::uninit();
            assert_eq!(_z_ring_mt_init(ring.as_mut_ptr(), 2), Z_OK);
            assert_eq!(_z_ring_mt_close(ring.as_mut_ptr()), Z_OK);
            let at = ring.as_mut_ptr().cast::<c_void>();
            let refused = _z_ring_mt_push(elem(3), at, Some(counts));
            assert_eq!(refused, Z_RES_CHANNEL_CLOSED);
            assert_eq!(FREED.load(Ordering::Relaxed), 3);
            _z_ring_mt_clear(ring.as_mut_ptr(), Some(counts));
            assert_eq!(FREED.load(Ordering::Relaxed), 3, "nothing was kept");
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
        static FREED: AtomicUsize = AtomicUsize::new(0);
        static LAST: AtomicPtr<c_void> = AtomicPtr::new(core::ptr::null_mut());
        unsafe extern "C" fn record_free(slot: *mut *mut c_void) {
            FREED.fetch_add(1, Ordering::Relaxed);
            LAST.store(*slot, Ordering::Relaxed);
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
            assert_eq!(FREED.load(Ordering::Relaxed), 1);
            assert_eq!(
                LAST.load(Ordering::Relaxed),
                third.cast_mut(),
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

    /// One holder's counted reference to a fifo of `usize` elements, laid out as
    /// `_Z_REFCOUNT_DEFINE` lays out the handler's and the callback's.
    #[cfg(feature = "multi-thread")]
    #[repr(C)]
    struct Holder {
        value: *mut _z_fifo_mt_t,
        count: *mut c_void,
    }

    // SAFETY: the fifo's calls take its own lock, and the counters are atomic.
    #[cfg(feature = "multi-thread")]
    unsafe impl Send for Holder {}

    #[cfg(feature = "multi-thread")]
    impl Holder {
        /// The handler and the callback of a new fifo, as `z_fifo_channel_sample_new` makes them.
        fn pair(capacity: usize) -> (Self, Self) {
            let mut value = Box::new(core::mem::MaybeUninit::<_z_fifo_mt_t>::uninit());
            let mut count = core::ptr::null_mut();
            // SAFETY: the fifo's place is the box's, and the counter this frame's.
            unsafe {
                assert_eq!(_z_fifo_mt_init(value.as_mut_ptr(), capacity), Z_OK);
                assert_eq!(_z_rc_init(&mut count), Z_OK);
                assert_eq!(_z_rc_increase_strong(count), Z_OK);
            }
            let value = Box::into_raw(value).cast::<_z_fifo_mt_t>();
            (Self { value, count }, Self { value, count })
        }

        /// Push `value`, as the channel's callback does once it has read that the handler stands.
        fn push(&self, value: usize) -> ZResult {
            // SAFETY: the fifo stands while this holder does.
            unsafe { _z_fifo_mt_push(elem(value), self.value.cast(), Some(free_usize)) }
        }

        fn is_closed(&self) -> bool {
            // SAFETY: as above.
            let channel = unsafe { channel(self.value.cast()) };
            channel.is_ok_and(|channel| channel.state.lock().closed)
        }

        /// Let go of the reference, and of the fifo with the last one.
        fn leave(mut self) {
            let at = core::ptr::from_mut(&mut self);
            // SAFETY: the count is this reference's, let go of once; the last holder frees what
            // `pair` made.
            unsafe {
                if _z_rc_decrease_strong(addr_of_mut!((*at).count)) {
                    _z_fifo_mt_clear(self.value, Some(free_usize));
                    drop(Box::from_raw(
                        self.value.cast::<core::mem::MaybeUninit<_z_fifo_mt_t>>(),
                    ));
                }
            }
        }
    }

    /// A push into a full fifo ends with the closure once the handler that would pull from it is
    /// let go of, whichever of the two comes first. Turned red by a handler's end that tells the
    /// channel nothing.
    #[cfg(feature = "multi-thread")]
    #[test]
    fn a_push_into_a_full_fifo_ends_once_its_handler_is_let_go() {
        let (handler, callback) = Holder::pair(1);
        assert_eq!(callback.push(1), Z_OK);
        let pushing = std::thread::spawn(move || (callback.push(2), callback));
        // SAFETY: the callback's reference holds the fifo until it leaves below.
        let fifo = unsafe { channel(handler.value.cast()) }.expect("the fifo's channel");
        handler.leave();
        assert!(fifo.state.lock().closed, "nobody is left to pull");
        let (pushed, callback) = pushing.join().expect("the callback's thread");
        assert_eq!(pushed, Z_RES_CHANNEL_CLOSED);
        callback.leave();
    }

    /// The same in every schedule of the two threads within the model checker's bound, from the
    /// callback's first push to its end, where a push no one wakes is a deadlock.
    #[cfg(all(feature = "multi-thread", feature = "model"))]
    #[test]
    fn a_callback_at_a_full_fifo_ends_beside_its_handlers_end_in_every_schedule() {
        wz_host_sync::model::check(|| {
            let (handler, callback) = Holder::pair(1);
            let pushing = wz_host_sync::spawn_fn(move || {
                let pushed = [callback.push(1), callback.push(2)];
                assert_eq!(pushed[1], Z_RES_CHANNEL_CLOSED, "after {}", pushed[0]);
                callback.leave();
            })
            .expect("a thread of the model");
            handler.leave();
            pushing.join();
        });
    }

    /// The end of one of two holders closes the channel they held and no other: not one made
    /// before it or after it, and none for a count of something that is no channel; nor does the
    /// end of one of three. Turned red by a list that names the wrong channel, or that loses the
    /// others as one is taken off it.
    #[cfg(feature = "multi-thread")]
    #[test]
    fn the_end_of_a_holder_closes_its_own_channel_alone() {
        let made: [(Holder, Holder); 4] = core::array::from_fn(|_| Holder::pair(1));
        let [first, second, third, fourth] = made;
        // SAFETY: the count is of this frame's, and names a cell no channel is in.
        unsafe {
            let mut cell = 7usize;
            let mut other = Holder {
                value: core::ptr::from_mut(&mut cell).cast(),
                count: core::ptr::null_mut(),
            };
            let at = core::ptr::from_mut(&mut other);
            assert_eq!(_z_rc_init(addr_of_mut!((*at).count)), Z_OK);
            assert_eq!(_z_rc_increase_strong(other.count), Z_OK);
            assert!(!_z_rc_decrease_strong(addr_of_mut!((*at).count)));
            assert!(_z_rc_decrease_strong(addr_of_mut!((*at).count)));
        }
        // SAFETY: a third holder of the second channel.
        assert_eq!(unsafe { _z_rc_increase_strong(second.1.count) }, Z_OK);
        let more = Holder { ..second.1 };
        let open = |holders: [&Holder; 4]| holders.map(|holder| !holder.is_closed());
        let callbacks = [&first.1, &second.1, &third.1, &fourth.1];
        assert_eq!(open(callbacks), [true; 4]);
        more.leave();
        assert_eq!(open(callbacks), [true; 4], "two holders are left");
        third.0.leave();
        assert_eq!(open(callbacks), [true, true, false, true]);
        third.1.leave();
        second.0.leave();
        assert!(second.1.is_closed(), "found past one taken off");
        assert!(!first.1.is_closed() && !fourth.1.is_closed());
        fourth.0.leave();
        fourth.1.leave();
        first.0.leave();
        assert!(first.1.is_closed(), "found past the newest taken off");
        first.1.leave();
        second.1.leave();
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
        // SAFETY: the collection's bytes are the test's own, and so is the element, which its free
        // function leaves.
        unsafe {
            let mut ring = core::mem::MaybeUninit::<_z_ring_mt_t>::zeroed();
            assert_eq!(_z_ring_mt_init(ring.as_mut_ptr(), 0), Z_OK);
            let before = RELEASED.load(Ordering::SeqCst);
            let handle: usize = 7;
            let elem = core::ptr::from_ref(&handle).cast::<c_void>();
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

/// A channel handed an element whose take was refused (`crate::abi::element_take_into`): what it
/// holds, frees and answers. Each keep below refuses as a full pool does, and names the call that
/// has room by what the test counts, so no pool of the process is filled for it.
#[cfg(test)]
mod refused_take_tests {
    use super::*;
    use crate::abi::{element_take_into, Holding, KeepCopy};
    use crate::bytes::LayIn;
    use crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY;

    /// An owned element as a program's channel allocates one: its handle first.
    type Element = [usize; 8];

    unsafe fn lends(_: *const c_void) -> Holding {
        Holding::Lends
    }

    /// The keep of an element there is room for: its handle is the lent cell's.
    unsafe fn keeps(dst: *mut u8, src: *const c_void, _: LayIn<'_>) -> ZResult {
        dst.cast::<usize>().write(src.cast::<usize>().read());
        Z_OK
    }

    unsafe fn refuses(_: *mut u8, _: *const c_void, _: LayIn<'_>) -> ZResult {
        Z_ERR_SYSTEM_OUT_OF_MEMORY
    }

    /// The channel macro's free of an element: its box.
    unsafe extern "C" fn release(slot: *mut *mut c_void) {
        drop(Box::from_raw((*slot).cast::<Element>()));
        *slot = core::ptr::null_mut();
    }

    /// The channel macro's mover: the element copied out and its box released.
    unsafe extern "C" fn moves(dst: *mut c_void, src: *mut c_void) {
        dst.cast::<Element>()
            .write(*Box::from_raw(src.cast::<Element>()));
    }

    /// The facts of the take of an [`Element`] whose copy `keep` makes.
    const fn by(keep: KeepCopy) -> TakeFacts {
        TakeFacts {
            size: size_of::<Element>(),
            cell: size_of::<usize>(),
            holding: lends,
            keep,
            channel: Some(ChannelElement::Tests),
        }
    }
    const KEEPS: TakeFacts = by(keeps);
    const REFUSES: TakeFacts = by(refuses);

    /// What the channel macro's send does with the lent element `handle` names: an owned one
    /// allocated, the lent one taken into it as `facts` says, and it pushed, whatever the take
    /// answered.
    unsafe fn send(
        handle: usize,
        facts: &'static TakeFacts,
        push: unsafe extern "C" fn(*const c_void, *mut c_void, z_element_free_f) -> ZResult,
        context: *mut c_void,
        free: z_element_free_f,
    ) -> ZResult {
        let mut lent = handle;
        let elem = taken(&mut lent, facts);
        push(elem.cast_const().cast(), context, free)
    }

    /// The first half of [`send`]: the owned element `lent` was taken into, whatever the take answered.
    unsafe fn taken(lent: &mut usize, facts: &'static TakeFacts) -> *mut Element {
        let elem = Box::into_raw(Box::new([usize::MAX; 8]));
        let _ = element_take_into(elem.cast(), core::ptr::from_mut(lent).cast(), facts);
        elem
    }

    /// The handle of the next element `try_pull` hands out, or what it answers with none.
    unsafe fn next(
        try_pull: unsafe extern "C" fn(*mut c_void, *mut c_void, z_element_move_f) -> ZResult,
        context: *mut c_void,
    ) -> Result<usize, ZResult> {
        let mut out: Element = [0; 8];
        match try_pull(core::ptr::from_mut(&mut out).cast(), context, Some(moves)) {
            Z_OK => Ok(out[0]),
            code => Err(code),
        }
    }

    /// A ring with no memory for a new element lets go of its oldest ones until there is, and keeps
    /// the newest. Turned red by a push that keeps the empty element, or that loses the new one.
    #[test]
    fn a_ring_out_of_memory_gives_up_its_oldest_for_the_newest() {
        static FREED: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "C" fn counts(slot: *mut *mut c_void) {
            FREED.fetch_add(1, Ordering::Relaxed);
            release(slot);
        }
        unsafe fn keeps_past_two(dst: *mut u8, src: *const c_void, into: LayIn<'_>) -> ZResult {
            if FREED.load(Ordering::Relaxed) < 2 {
                return Z_ERR_SYSTEM_OUT_OF_MEMORY;
            }
            keeps(dst, src, into)
        }
        let mut ring = core::mem::MaybeUninit::<_z_ring_mt_t>::uninit();
        // SAFETY: a ring of this frame, and elements of the kinds the functions above take.
        unsafe {
            assert_eq!(_z_ring_mt_init(ring.as_mut_ptr(), 4), Z_OK);
            let at = ring.as_mut_ptr().cast::<c_void>();
            for handle in 1..=3 {
                let sent = send(handle, &KEEPS, _z_ring_mt_push, at, Some(counts));
                assert_eq!(sent, Z_OK);
            }
            let sent = send(
                4,
                &const { by(keeps_past_two) },
                _z_ring_mt_push,
                at,
                Some(counts),
            );
            assert_eq!(sent, Z_OK);
            assert_eq!(FREED.load(Ordering::Relaxed), 2, "the two oldest went");
            assert_eq!(next(_z_ring_mt_try_pull, at), Ok(3));
            assert_eq!(next(_z_ring_mt_try_pull, at), Ok(4));
            assert_eq!(next(_z_ring_mt_try_pull, at), Err(Z_RES_CHANNEL_NODATA));
            _z_ring_mt_clear(ring.as_mut_ptr(), Some(counts));
        }
    }

    /// A channel no memory comes for frees the element it was handed once, holds nothing for it
    /// and answers the refusal. Turned red by a push that keeps the empty element.
    #[test]
    fn a_channel_never_holds_an_element_whose_take_was_refused() {
        static FREED: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "C" fn counts(slot: *mut *mut c_void) {
            FREED.fetch_add(1, Ordering::Relaxed);
            release(slot);
        }
        let mut ring = core::mem::MaybeUninit::<_z_ring_mt_t>::uninit();
        let mut fifo = core::mem::MaybeUninit::<_z_fifo_mt_t>::uninit();
        // SAFETY: collections of this frame, and elements of the kinds the functions above take.
        unsafe {
            assert_eq!(_z_ring_mt_init(ring.as_mut_ptr(), 4), Z_OK);
            assert_eq!(_z_fifo_mt_init(fifo.as_mut_ptr(), 4), Z_OK);
            let at = ring.as_mut_ptr().cast::<c_void>();
            let sent = send(1, &REFUSES, _z_ring_mt_push, at, Some(counts));
            assert_eq!(sent, Z_ERR_SYSTEM_OUT_OF_MEMORY);
            assert_eq!(FREED.load(Ordering::Relaxed), 1);
            assert_eq!(next(_z_ring_mt_try_pull, at), Err(Z_RES_CHANNEL_NODATA));
            let at = fifo.as_mut_ptr().cast::<c_void>();
            let sent = send(1, &REFUSES, _z_fifo_mt_push, at, Some(counts));
            assert_eq!(sent, Z_ERR_SYSTEM_OUT_OF_MEMORY);
            assert_eq!(FREED.load(Ordering::Relaxed), 2);
            assert_eq!(next(_z_fifo_mt_try_pull, at), Err(Z_RES_CHANNEL_NODATA));
            assert_eq!(send(2, &KEEPS, _z_fifo_mt_push, at, Some(counts)), Z_OK);
            assert_eq!(next(_z_fifo_mt_try_pull, at), Ok(2), "the next one is held");
            _z_ring_mt_clear(ring.as_mut_ptr(), Some(counts));
            _z_fifo_mt_clear(fifo.as_mut_ptr(), Some(counts));
        }
    }

    /// The channel macro's free of a reply, counted by `FREED`: its drop, and its block.
    #[cfg(feature = "query")]
    macro_rules! frees_replies {
        ($freed:ident, $free:ident) => {
            static $freed: AtomicUsize = AtomicUsize::new(0);
            unsafe extern "C" fn $free(slot: *mut *mut c_void) {
                $freed.fetch_add(1, Ordering::Relaxed);
                let reply = (*slot).cast::<crate::get::z_owned_reply_t>();
                crate::get::z_reply_drop(crate::get::z_reply_move(reply));
                drop(Box::from_raw(reply));
                *slot = core::ptr::null_mut();
            }
        };
    }

    /// The channel macro's mover of a reply: the reply copied out and its block released.
    #[cfg(feature = "query")]
    unsafe extern "C" fn moves_reply(dst: *mut c_void, src: *mut c_void) {
        dst.cast::<crate::get::z_owned_reply_t>()
            .write(*Box::from_raw(src.cast()));
    }

    /// A reply pushed as the channel macro pushes one: held where `held` names a kept one, else one
    /// whose take there is no memory for, however often it is made again.
    #[cfg(feature = "query")]
    unsafe fn send_reply(
        held: Option<crate::get::z_owned_reply_t>,
        push: unsafe extern "C" fn(*const c_void, *mut c_void, z_element_free_f) -> ZResult,
        context: *mut c_void,
        free: z_element_free_f,
    ) -> ZResult {
        const OUT_OF_MEMORY: TakeFacts = TakeFacts {
            size: size_of::<crate::get::z_owned_reply_t>(),
            cell: size_of::<usize>(),
            holding: lends,
            keep: refuses,
            channel: Some(ChannelElement::Reply),
        };
        const FACTS: &TakeFacts = &OUT_OF_MEMORY;
        let mut lent: usize = 7;
        let refused = held.is_none();
        let elem = Box::into_raw(Box::new(held.unwrap_or_else(|| core::mem::zeroed())));
        if refused {
            // As a test's element, which names its facts itself: the reply's own have room.
            let from = core::ptr::from_mut(&mut lent).cast();
            RefusedTake::leave_in(elem.cast(), from, ChannelElement::Tests, FACTS);
        }
        push(elem.cast_const().cast(), context, free)
    }

    /// The payload of the error reply `reply` is, dropped once read; `None`
    /// for a reply that is no error.
    #[cfg(feature = "query")]
    unsafe fn error_of(mut reply: crate::get::z_owned_reply_t) -> Option<Vec<u8>> {
        use crate::get::{z_reply_drop, z_reply_err, z_reply_is_ok, z_reply_loan, z_reply_move};
        let loaned = z_reply_loan(&reply);
        let text = (!z_reply_is_ok(loaned)).then(|| {
            let payload = crate::lent_reply::z_reply_err_payload(z_reply_err(loaned));
            crate::bytes::bytes_ref(payload)
                .expect("a payload")
                .as_slice()
                .to_vec()
        });
        z_reply_drop(z_reply_move(&mut reply));
        text
    }

    /// A channel with no memory for a reply says so once, however many it lost: by the session's
    /// own error reply, after every reply it held and before it answers closed, and not while more
    /// may come. A ring's oldest, given up for memory, is a reply lost as well. Every element is
    /// freed or pulled once. Turned red by a lost reply freed with no word (`lose`), a word before
    /// the close or before a held reply, or a second one (`ChannelState::next`).
    #[cfg(feature = "query")]
    #[test]
    fn a_channel_that_lost_replies_says_so_once_behind_the_last_it_held() {
        type Push = unsafe extern "C" fn(*const c_void, *mut c_void, z_element_free_f) -> ZResult;
        type Pull = unsafe extern "C" fn(*mut c_void, *mut c_void, z_element_move_f) -> ZResult;
        frees_replies!(FREED, counts);
        /// Two pushes that find no memory and one of a reply, `before` them where the channel gives
        /// it up for theirs, then every pull.
        unsafe fn reads(
            at: *mut c_void,
            push: Push,
            pull: Pull,
            shut: impl Fn() -> ZResult,
            before: bool,
        ) {
            let pulled = || {
                let mut out: crate::get::z_owned_reply_t = core::mem::zeroed();
                match pull(core::ptr::from_mut(&mut out).cast(), at, Some(moves_reply)) {
                    Z_OK => Ok(error_of(out)),
                    code => Err(code),
                }
            };
            let freed = FREED.load(Ordering::Relaxed);
            let holds = || {
                let held = Some(crate::get::kept_for_test());
                assert_eq!(send_reply(held, push, at, Some(counts)), Z_OK);
            };
            if before {
                holds();
            }
            for _ in 0..2 {
                let sent = send_reply(None, push, at, Some(counts));
                assert_eq!(sent, Z_ERR_SYSTEM_OUT_OF_MEMORY);
            }
            if !before {
                holds();
                assert_eq!(pulled(), Ok(None), "the reply the channel held");
            }
            assert_eq!(pulled(), Err(Z_RES_CHANNEL_NODATA), "more may come");
            assert_eq!(shut(), Z_OK);
            assert_eq!(pulled(), Ok(Some(b"Reply lost".to_vec())));
            for _ in 0..2 {
                assert_eq!(pulled(), Err(Z_RES_CHANNEL_CLOSED), "once");
            }
            let pulls = 1 + usize::from(!before);
            assert_eq!(FREED.load(Ordering::Relaxed) - freed, 3 - pulls);
        }
        let mut fifo = core::mem::MaybeUninit::<_z_fifo_mt_t>::uninit();
        let mut ring = core::mem::MaybeUninit::<_z_ring_mt_t>::uninit();
        // SAFETY: collections of this frame, and replies pushed and pulled as the macro does.
        unsafe {
            assert_eq!(_z_fifo_mt_init(fifo.as_mut_ptr(), 4), Z_OK);
            let at = fifo.as_mut_ptr().cast::<c_void>();
            let shut = || _z_fifo_mt_close(at.cast());
            reads(at, _z_fifo_mt_push, _z_fifo_mt_try_pull, shut, false);
            _z_fifo_mt_clear(fifo.as_mut_ptr(), Some(counts));
            assert_eq!(_z_ring_mt_init(ring.as_mut_ptr(), 4), Z_OK);
            let at = ring.as_mut_ptr().cast::<c_void>();
            let shut = || _z_ring_mt_close(at.cast());
            reads(at, _z_ring_mt_push, _z_ring_mt_try_pull, shut, true);
            _z_ring_mt_clear(ring.as_mut_ptr(), Some(counts));
        }
    }

    /// Three hundred replies into a fifo of four nobody receives from: a single-threaded program is
    /// handed the four and then the word that replies were lost, once and before the fifo answers
    /// closed, as one is whose memory ran short. A fifo that had a place for each says nothing, nor
    /// does a full ring, which keeps the newest. Every reply is freed or pulled once. Turned red by a
    /// push into a full fifo that frees the reply untold (`drop_newest`).
    #[cfg(all(feature = "query", not(feature = "multi-thread")))]
    #[test]
    fn a_single_threaded_fifo_too_short_for_its_replies_says_some_were_lost() {
        use crate::get::{reply_callback, z_loaned_reply_t, z_owned_reply_t, CReplyClosure};
        use wz_session_core::reply_sink::{ReplyKind, ReplyRef};
        type Push = unsafe extern "C" fn(*const c_void, *mut c_void, z_element_free_f) -> ZResult;
        type Pull = unsafe extern "C" fn(*mut c_void, *mut c_void, z_element_move_f) -> ZResult;
        frees_replies!(FREED, counts);
        /// What zenoh-pico's channel macro does with a reply lent to it (`_z_*_send`).
        unsafe fn sends(reply: *mut z_loaned_reply_t, at: *mut c_void, push: Push) {
            let elem = Box::into_raw(Box::new(core::mem::zeroed::<z_owned_reply_t>()));
            assert_eq!(crate::get::z_reply_take_from_loaned(elem, reply), Z_OK);
            assert_eq!(push(elem.cast_const().cast(), at, Some(counts)), Z_OK);
        }
        unsafe extern "C" fn into_fifo(reply: *mut z_loaned_reply_t, at: *mut c_void) {
            sends(reply, at, _z_fifo_mt_push);
        }
        unsafe extern "C" fn into_ring(reply: *mut z_loaned_reply_t, at: *mut c_void) {
            sends(reply, at, _z_ring_mt_push);
        }
        /// `sent` replies lent to `call` as a session lends them, then every pull to the close:
        /// how many were values, and the errors behind them.
        unsafe fn reads(
            at: *mut c_void,
            call: crate::get::z_closure_reply_callback_t,
            sent: usize,
            pull: Pull,
            shut: impl Fn() -> ZResult,
        ) -> (usize, Vec<Vec<u8>>) {
            for _ in 0..sent {
                wz_session_core::callbacks::GetCallback::hand(
                    &reply_callback(CReplyClosure::uncounted(at, call, None), None),
                    &ReplyRef::new(1, "demo/fifo", ReplyKind::Put, b"v"),
                    true,
                );
            }
            assert_eq!(shut(), Z_OK);
            let (mut values, mut errors) = (0, Vec::new());
            loop {
                let mut out: z_owned_reply_t = core::mem::zeroed();
                match pull(core::ptr::from_mut(&mut out).cast(), at, Some(moves_reply)) {
                    Z_OK => match error_of(out) {
                        None if errors.is_empty() => values += 1,
                        None => panic!("a reply behind the word that some were lost"),
                        Some(error) => errors.push(error),
                    },
                    code => {
                        assert_eq!(code, Z_RES_CHANNEL_CLOSED);
                        return (values, errors);
                    }
                }
            }
        }
        // SAFETY: collections of this frame, and replies pushed and pulled as the macro does.
        unsafe {
            for (capacity, sent, handed, lost) in [(4, 300, 4, 1), (8, 6, 6, 0), (4, 4, 4, 0)] {
                let before = FREED.load(Ordering::Relaxed);
                let mut fifo = core::mem::MaybeUninit::<_z_fifo_mt_t>::uninit();
                assert_eq!(_z_fifo_mt_init(fifo.as_mut_ptr(), capacity), Z_OK);
                let at = fifo.as_mut_ptr().cast::<c_void>();
                let shut = || _z_fifo_mt_close(at.cast());
                let (values, errors) = reads(at, Some(into_fifo), sent, _z_fifo_mt_pull, shut);
                assert_eq!(values, handed);
                assert_eq!(errors, vec![b"Reply lost".to_vec(); lost]);
                _z_fifo_mt_clear(fifo.as_mut_ptr(), Some(counts));
                let freed = FREED.load(Ordering::Relaxed) - before;
                assert_eq!(
                    freed,
                    sent - handed - lost,
                    "the word is a lost one's own block"
                );
            }
            let mut ring = core::mem::MaybeUninit::<_z_ring_mt_t>::uninit();
            assert_eq!(_z_ring_mt_init(ring.as_mut_ptr(), 4), Z_OK);
            let at = ring.as_mut_ptr().cast::<c_void>();
            let shut = || _z_ring_mt_close(at.cast());
            let (values, errors) = reads(at, Some(into_ring), 300, _z_ring_mt_pull, shut);
            assert_eq!((values, errors.len()), (4, 0));
            _z_ring_mt_clear(ring.as_mut_ptr(), Some(counts));
        }
    }

    /// A program that drops its channel without a pull is told nothing and is left nothing: each
    /// element it was handed is freed once, the lost ones among them, closed or not, and a channel
    /// that lost none answers closed at once. Turned red by a clear that leaves the word of a loss
    /// behind (`clear`), or by a word where nothing was lost.
    #[cfg(feature = "query")]
    #[test]
    fn a_channel_dropped_unread_frees_what_it_lost_and_one_that_lost_none_says_nothing() {
        frees_replies!(FREED, counts);
        // SAFETY: as above.
        unsafe {
            for closes in [false, true] {
                let mut fifo = core::mem::MaybeUninit::<_z_fifo_mt_t>::uninit();
                assert_eq!(_z_fifo_mt_init(fifo.as_mut_ptr(), 4), Z_OK);
                let at = fifo.as_mut_ptr().cast::<c_void>();
                let before = FREED.load(Ordering::Relaxed);
                for _ in 0..2 {
                    let sent = send_reply(None, _z_fifo_mt_push, at, Some(counts));
                    assert_eq!(sent, Z_ERR_SYSTEM_OUT_OF_MEMORY);
                }
                let held = Some(crate::get::kept_for_test());
                assert_eq!(send_reply(held, _z_fifo_mt_push, at, Some(counts)), Z_OK);
                if closes {
                    assert_eq!(_z_fifo_mt_close(at.cast()), Z_OK);
                }
                _z_fifo_mt_clear(fifo.as_mut_ptr(), Some(counts));
                assert_eq!(FREED.load(Ordering::Relaxed) - before, 3);
            }
            let mut fifo = core::mem::MaybeUninit::<_z_fifo_mt_t>::uninit();
            assert_eq!(_z_fifo_mt_init(fifo.as_mut_ptr(), 4), Z_OK);
            let at = fifo.as_mut_ptr().cast::<c_void>();
            assert_eq!(_z_fifo_mt_close(at.cast()), Z_OK);
            assert_eq!(next(_z_fifo_mt_try_pull, at), Err(Z_RES_CHANNEL_CLOSED));
            _z_fifo_mt_clear(fifo.as_mut_ptr(), Some(counts));
        }
    }

    /// A fifo with no memory for a new element waits for a give-back and takes it then, though none
    /// of its places was full. Turned red by a push that keeps the empty element or gives up at
    /// once, and by a wait that misses what was told between its take and its sleep.
    #[cfg(feature = "multi-thread")]
    #[test]
    fn a_fifo_out_of_memory_takes_the_element_once_something_is_given_back() {
        /// What the program holds: a value of the test's own frame.
        static HELD: std::sync::atomic::AtomicPtr<crate::abi::z_owned_bytes_t> =
            std::sync::atomic::AtomicPtr::new(core::ptr::null_mut());
        static ASKED: AtomicUsize = AtomicUsize::new(0);
        /// Refuses twice, the drop of what the program holds falling between the second refusal and
        /// the wait that follows it.
        unsafe fn keeps_at_the_third(dst: *mut u8, src: *const c_void, into: LayIn<'_>) -> ZResult {
            if ASKED.fetch_add(1, Ordering::Relaxed) == 2 {
                return keeps(dst, src, into);
            }
            if ASKED.load(Ordering::Relaxed) == 2 {
                let held = HELD.load(Ordering::Relaxed);
                crate::bytes::z_bytes_drop(crate::bytes::z_bytes_move(held));
                // The drop of another thread of the program tells of its room.
                crate::process_pool::HELD_ROOM.tell();
            }
            Z_ERR_SYSTEM_OUT_OF_MEMORY
        }
        let mut fifo = core::mem::MaybeUninit::<_z_fifo_mt_t>::uninit();
        // SAFETY: a fifo of this frame, and elements of the kinds the functions above take.
        unsafe {
            let mut held = core::mem::zeroed();
            let made = crate::bytes::z_bytes_copy_from_buf(&mut held, [7; 64].as_ptr(), 64);
            assert_eq!(made, Z_OK);
            HELD.store(&raw mut held, Ordering::Relaxed);
            assert_eq!(_z_fifo_mt_init(fifo.as_mut_ptr(), 4), Z_OK);
            let at = fifo.as_mut_ptr().cast::<c_void>();
            let sent = send(
                5,
                &const { by(keeps_at_the_third) },
                _z_fifo_mt_push,
                at,
                Some(release),
            );
            assert_eq!(sent, Z_OK);
            assert_eq!(next(_z_fifo_mt_try_pull, at), Ok(5));
            _z_fifo_mt_clear(fifo.as_mut_ptr(), Some(release));
        }
    }

    /// A fifo that still holds an element the program has not taken out waits for memory past the
    /// time an empty one is given, as a full one waits. Turned red by a push that gives up by the
    /// clock alone, and by one that keeps the empty element.
    #[cfg(feature = "multi-thread")]
    #[test]
    fn a_fifo_that_holds_an_element_waits_for_memory_without_a_limit() {
        static ASKED: AtomicUsize = AtomicUsize::new(0);
        unsafe fn keeps_at_the_fifth(dst: *mut u8, src: *const c_void, into: LayIn<'_>) -> ZResult {
            if ASKED.fetch_add(1, Ordering::Relaxed) < 4 {
                return Z_ERR_SYSTEM_OUT_OF_MEMORY;
            }
            keeps(dst, src, into)
        }
        let mut fifo = core::mem::MaybeUninit::<_z_fifo_mt_t>::uninit();
        // SAFETY: a fifo of this frame, and elements of the kinds the functions above take.
        unsafe {
            let mut held = core::mem::zeroed();
            let made = crate::bytes::z_bytes_copy_from_buf(&mut held, [7; 64].as_ptr(), 64);
            assert_eq!(made, Z_OK, "something is held, so the push waits");
            assert_eq!(_z_fifo_mt_init(fifo.as_mut_ptr(), 4), Z_OK);
            let at = fifo.as_mut_ptr().cast::<c_void>();
            assert_eq!(send(1, &KEEPS, _z_fifo_mt_push, at, Some(release)), Z_OK);
            let sent = send(
                2,
                &const { by(keeps_at_the_fifth) },
                _z_fifo_mt_push,
                at,
                Some(release),
            );
            assert_eq!(sent, Z_OK);
            assert_eq!(next(_z_fifo_mt_try_pull, at), Ok(1));
            assert_eq!(next(_z_fifo_mt_try_pull, at), Ok(2));
            _z_fifo_mt_clear(fifo.as_mut_ptr(), Some(release));
            crate::bytes::z_bytes_drop(crate::bytes::z_bytes_move(&mut held));
        }
    }

    /// A fifo closed while its push waits for memory ends the push with the closure, frees the
    /// element and holds nothing of it. Turned red by a wait that does not read the closure, or by
    /// the element left to the caller.
    #[cfg(feature = "multi-thread")]
    #[test]
    fn a_fifo_closed_while_a_push_waits_for_memory_ends_it() {
        static FIFO: std::sync::atomic::AtomicPtr<c_void> =
            std::sync::atomic::AtomicPtr::new(core::ptr::null_mut());
        static ASKED: AtomicUsize = AtomicUsize::new(0);
        static FREED: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "C" fn counts(slot: *mut *mut c_void) {
            FREED.fetch_add(1, Ordering::Relaxed);
            release(slot);
        }
        /// Refuses each time, the fifo closed by the second one.
        unsafe fn closes(_: *mut u8, _: *const c_void, _: LayIn<'_>) -> ZResult {
            if ASKED.fetch_add(1, Ordering::Relaxed) == 1 {
                _z_fifo_mt_close(FIFO.load(Ordering::Relaxed).cast());
            }
            Z_ERR_SYSTEM_OUT_OF_MEMORY
        }
        let mut fifo = core::mem::MaybeUninit::<_z_fifo_mt_t>::uninit();
        // SAFETY: a fifo of this frame, and elements of the kinds the functions above take.
        unsafe {
            let mut held = core::mem::zeroed();
            let made = crate::bytes::z_bytes_copy_from_buf(&mut held, [7; 64].as_ptr(), 64);
            assert_eq!(made, Z_OK, "something is held, so the push waits");
            assert_eq!(_z_fifo_mt_init(fifo.as_mut_ptr(), 4), Z_OK);
            let at = fifo.as_mut_ptr().cast::<c_void>();
            FIFO.store(at, Ordering::Relaxed);
            let sent = send(5, &const { by(closes) }, _z_fifo_mt_push, at, Some(counts));
            assert_eq!(sent, Z_RES_CHANNEL_CLOSED);
            assert_eq!(ASKED.load(Ordering::Relaxed), 2, "closed as it was asked");
            assert_eq!(FREED.load(Ordering::Relaxed), 1, "the element is freed");
            assert_eq!(next(_z_fifo_mt_try_pull, at), Err(Z_RES_CHANNEL_CLOSED));
            _z_fifo_mt_clear(fifo.as_mut_ptr(), Some(release));
            crate::bytes::z_bytes_drop(crate::bytes::z_bytes_move(&mut held));
        }
    }

    /// However many threads are between a refused take and its push at once, each push knows its
    /// element for an empty one: it frees it, holds nothing for it and answers the refusal. The takes
    /// are made one after the other here, as those of as many threads fall together, each pushed on its
    /// own ring. Turned red by a refused take that is remembered in a place a later one takes over.
    #[test]
    fn every_refused_take_is_known_to_its_push_however_many_there_are() {
        static FREED: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "C" fn counts(slot: *mut *mut c_void) {
            FREED.fetch_add(1, Ordering::Relaxed);
            release(slot);
        }
        let mut ring = core::mem::MaybeUninit::<_z_ring_mt_t>::uninit();
        // SAFETY: a ring of this frame, and elements of the kinds the functions above take.
        unsafe {
            assert_eq!(_z_ring_mt_init(ring.as_mut_ptr(), 1), Z_OK);
            let at = ring.as_mut_ptr().cast::<c_void>();
            let mut lent = [7usize; 100];
            let taken = lent.each_mut().map(|lent| taken(lent, &REFUSES));
            for elem in taken {
                let sent = _z_ring_mt_push(elem.cast_const().cast(), at, Some(counts));
                assert_eq!(sent, Z_ERR_SYSTEM_OUT_OF_MEMORY);
                assert_eq!(next(_z_ring_mt_try_pull, at), Err(Z_RES_CHANNEL_NODATA));
            }
            assert_eq!(FREED.load(Ordering::Relaxed), 100, "each once");
            _z_ring_mt_clear(ring.as_mut_ptr(), Some(counts));
        }
    }

    /// Each element of zenoh-pico's channels says its own refused take, in the word behind its null
    /// handle and in no other of its block, wherever the block is copied to, and an empty one that
    /// was not refused says none. To the program it is an empty element all the while: its check is
    /// false and its drop lets go of nothing, and one made null again says no refusal. Turned red by
    /// a number two of them leave, one read as another's, or a mark in the handle's own word.
    #[test]
    fn each_channel_element_says_its_own_refused_take() {
        macro_rules! check {
            ($of:ident, $Owned:path, $null:path, $check:path, $mv:path, $drop:path) => {{
                let mut lent: usize = 7;
                let from = core::ptr::from_mut(&mut lent).cast::<u8>();
                let mut block = [0usize; 32];
                let at = block.as_mut_ptr().cast::<u8>();
                // SAFETY: blocks of this frame, zeroed and longer than the element.
                unsafe {
                    assert!(RefusedTake::of(at).is_none(), "an empty element");
                    RefusedTake::leave_in(at, from, ChannelElement::$of, &<$Owned>::TAKE);
                    let mut copied = block;
                    for at in [at, copied.as_mut_ptr().cast::<u8>()] {
                        let refused = RefusedTake::of(at).expect("a refused take");
                        assert_eq!(refused.src, from);
                        assert_eq!(refused.dst, at);
                        assert_eq!(refused.facts.size, size_of::<$Owned>());
                    }
                    assert_eq!(block[0], 0);
                    assert!(block[2..].iter().all(|word| *word == 0));

                    let owned = &mut *at.cast::<$Owned>();
                    assert!(!$check(owned), "an empty element to the program");
                    $drop($mv(owned));
                    assert!(!$check(owned), "still one once dropped");
                    let owned = &mut *copied.as_mut_ptr().cast::<$Owned>();
                    $null(owned);
                    assert!(RefusedTake::of(core::ptr::from_mut(owned).cast()).is_none());
                }
                assert_eq!(lent, 7, "what lent it is as it was");
            }};
        }
        check!(
            Sample,
            crate::pubsub::z_owned_sample_t,
            crate::pubsub::z_internal_sample_null,
            crate::pubsub::z_internal_sample_check,
            crate::pubsub::z_sample_move,
            crate::pubsub::z_sample_drop
        );
        #[cfg(feature = "queryable")]
        check!(
            Query,
            crate::query::z_owned_query_t,
            crate::query::z_internal_query_null,
            crate::query::z_internal_query_check,
            crate::query::z_query_move,
            crate::query::z_query_drop
        );
        #[cfg(feature = "query")]
        check!(
            Reply,
            crate::get::z_owned_reply_t,
            crate::get::z_internal_reply_null,
            crate::get::z_internal_reply_check,
            crate::get::z_reply_move,
            crate::get::z_reply_drop
        );
    }

    /// A refused element copied to another place and pushed from there is known as it is where it
    /// was made. Turned red by a refusal kept by the address the take wrote it at.
    #[test]
    fn a_refused_element_pushed_from_another_place_is_known() {
        let mut ring = core::mem::MaybeUninit::<_z_ring_mt_t>::uninit();
        // SAFETY: a ring of this frame, and elements of the kinds the functions above take.
        unsafe {
            assert_eq!(_z_ring_mt_init(ring.as_mut_ptr(), 2), Z_OK);
            let at = ring.as_mut_ptr().cast::<c_void>();
            let mut lent: usize = 7;
            let made = Box::from_raw(taken(&mut lent, &REFUSES));
            let moved = Box::into_raw(Box::new(*made));
            drop(made);
            let sent = _z_ring_mt_push(moved.cast_const().cast(), at, Some(release));
            assert_eq!(sent, Z_ERR_SYSTEM_OUT_OF_MEMORY);
            assert_eq!(next(_z_ring_mt_try_pull, at), Err(Z_RES_CHANNEL_NODATA));
            _z_ring_mt_clear(ring.as_mut_ptr(), Some(release));
        }
    }

    /// A program's own refused take, whose element it never pushes, is no push's: an element made
    /// in its place since is pushed as it is. Turned red by a push that makes that take again.
    #[test]
    fn an_element_made_where_a_refused_one_was_is_pushed_as_it_is() {
        let mut ring = core::mem::MaybeUninit::<_z_ring_mt_t>::uninit();
        // SAFETY: a ring of this frame, and one element, written again where it lies.
        unsafe {
            assert_eq!(_z_ring_mt_init(ring.as_mut_ptr(), 2), Z_OK);
            let at = ring.as_mut_ptr().cast::<c_void>();
            let elem = Box::into_raw(Box::new([0usize; 8]));
            let mut lent: usize = 9;
            let from = core::ptr::from_mut(&mut lent).cast();
            let code = element_take_into(elem.cast(), from, &REFUSES);
            assert_eq!(code, Z_ERR_SYSTEM_OUT_OF_MEMORY);
            assert_eq!((*elem)[0], 0, "a refused take leaves the element empty");
            *elem = [3; 8];
            let sent = _z_ring_mt_push(elem.cast_const().cast(), at, Some(release));
            assert_eq!(sent, Z_OK);
            assert_eq!(next(_z_ring_mt_try_pull, at), Ok(3));
            _z_ring_mt_clear(ring.as_mut_ptr(), Some(release));
        }
    }
}

/// The queries a program of one thread keeps in a fifo of zenoh-pico's, asked by a second session of
/// the simulated world.
#[cfg(all(
    test,
    feature = "app-transport",
    feature = "peer",
    feature = "session-step",
    feature = "config-drive",
    feature = "connectivity",
    feature = "time-base",
    feature = "query",
    feature = "queryable",
    not(feature = "multi-thread")
))]
mod one_thread_query_tests {
    use super::*;

    use crate::get::{
        z_closure_reply, z_closure_reply_move, z_get, z_get_options_default, z_get_options_t,
        z_loaned_reply_t, z_owned_closure_reply_t, z_query_consolidation_none, z_reply_is_ok,
    };
    use crate::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
    use crate::query::{
        z_closure_query, z_closure_query_move, z_declare_queryable, z_loaned_query_t,
        z_owned_closure_query_t, z_owned_query_t, z_owned_queryable_t, z_query_drop, z_query_move,
        z_query_take_from_loaned, z_queryable_options_default, z_queryable_options_t,
        z_undeclare_queryable,
    };
    use crate::sim_world::World;
    use crate::z_view_keyexpr_t;

    /// The channel macro's free of a query: its drop, and its block.
    unsafe extern "C" fn free_query(slot: *mut *mut c_void) {
        let query = (*slot).cast::<z_owned_query_t>();
        z_query_drop(z_query_move(query));
        drop(Box::from_raw(query));
        *slot = core::ptr::null_mut();
    }

    /// The channel macro's mover of a query: the query copied out and its block released.
    unsafe extern "C" fn moves_query(dst: *mut c_void, src: *mut c_void) {
        dst.cast::<z_owned_query_t>()
            .write(*Box::from_raw(src.cast()));
    }

    /// What zenoh-pico's channel macro does with a query lent to it (`_z_*_send`).
    unsafe extern "C" fn sends(query: *const z_loaned_query_t, fifo: *mut c_void) {
        let elem = Box::into_raw(Box::new(core::mem::zeroed::<z_owned_query_t>()));
        assert_eq!(z_query_take_from_loaned(elem, query.cast_mut()), Z_OK);
        let pushed = _z_fifo_mt_push(elem.cast_const().cast(), fifo, Some(free_query));
        assert_eq!(pushed, Z_OK);
    }

    /// What a get was handed: its values, its errors, and whether it ended.
    #[derive(Default)]
    struct Asked {
        values: AtomicUsize,
        errors: AtomicUsize,
        ended: AtomicBool,
    }

    unsafe extern "C" fn heard(reply: *mut z_loaned_reply_t, asked: *mut c_void) {
        let asked = &*asked.cast::<Asked>();
        let count = if z_reply_is_ok(reply) {
            &asked.values
        } else {
            &asked.errors
        };
        count.fetch_add(1, Ordering::Relaxed);
    }

    unsafe extern "C" fn ended(asked: *mut c_void) {
        (*asked.cast::<Asked>())
            .ended
            .store(true, Ordering::Relaxed);
    }

    /// Three gets of a queryable whose program keeps the queries in a fifo of one place and receives
    /// none: the two the full fifo dropped end at once, answered by nobody and long before their
    /// deadline, and the one it holds stands until the program receives its query and lets it go.
    /// Turned red by a push into a full fifo that keeps the query it has no place for
    /// (`drop_newest`), whose asker would wait out its deadline.
    #[test]
    fn a_query_a_full_fifo_drops_ends_its_asker_at_once() {
        let asked: [Asked; 3] = Default::default();
        let mut fifo = core::mem::MaybeUninit::<_z_fifo_mt_t>::uninit();
        // SAFETY: every pointer is to a live value of this frame, and the fifo and `asked` outlive
        // both sessions, whose callbacks reach them.
        unsafe {
            assert_eq!(_z_fifo_mt_init(fifo.as_mut_ptr(), 1), Z_OK);
            let at = fifo.as_mut_ptr().cast::<c_void>();
            let world = World::new();
            let mut listener = world.listening();
            let mut key: z_view_keyexpr_t = core::mem::zeroed();
            assert_eq!(
                z_view_keyexpr_from_str(&mut key, c"demo/fifo".as_ptr()),
                Z_OK
            );
            let mut closure: z_owned_closure_query_t = core::mem::zeroed();
            assert_eq!(z_closure_query(&mut closure, Some(sends), None, at), Z_OK);
            let mut options: z_queryable_options_t = core::mem::zeroed();
            z_queryable_options_default(&mut options);
            let mut queryable: z_owned_queryable_t = core::mem::zeroed();
            let declared = z_declare_queryable(
                crate::z_session_loan(&*listener),
                &mut queryable,
                z_view_keyexpr_loan(&key),
                z_closure_query_move(&mut closure),
                &options,
            );
            assert_eq!(declared, Z_OK);
            let mut dialler = world.dialling();
            world.turns_to_rest();

            for asked in &asked {
                let context = core::ptr::from_ref(asked).cast_mut().cast::<c_void>();
                let mut reply: z_owned_closure_reply_t = core::mem::zeroed();
                let made = z_closure_reply(&mut reply, Some(heard), Some(ended), context);
                assert_eq!(made, Z_OK);
                let mut get: z_get_options_t = core::mem::zeroed();
                z_get_options_default(&mut get);
                get.consolidation = z_query_consolidation_none();
                get.timeout_ms = 120_000;
                let code = z_get(
                    crate::z_session_loan(&*dialler),
                    z_view_keyexpr_loan(&key),
                    c"".as_ptr(),
                    z_closure_reply_move(&mut reply),
                    &mut get,
                );
                assert_eq!(code, Z_OK);
            }
            let is_over = |at: usize| asked[at].ended.load(Ordering::Relaxed);
            assert!(
                world.turn_until(|| is_over(1) && is_over(2)),
                "the drop of a query is the end of its answer"
            );
            world.turns_to_rest();
            assert!(!is_over(0), "the fifo holds the first query");

            let mut held: z_owned_query_t = core::mem::zeroed();
            let mut pull = || {
                let out = core::ptr::from_mut(&mut held).cast();
                _z_fifo_mt_try_pull(out, at, Some(moves_query))
            };
            assert_eq!(pull(), Z_OK);
            assert_eq!(pull(), Z_RES_CHANNEL_NODATA, "one was held");
            z_query_drop(z_query_move(&mut held));
            assert!(world.turn_until(|| is_over(0)));
            for asked in &asked {
                assert_eq!(asked.values.load(Ordering::Relaxed), 0);
                assert_eq!(asked.errors.load(Ordering::Relaxed), 0);
            }

            let undeclared = z_undeclare_queryable(crate::query::z_queryable_move(&mut queryable));
            assert_eq!(undeclared, Z_OK);
            for session in [&mut listener, &mut dialler] {
                assert_eq!(world.close(session), Z_OK);
            }
            world.end([listener, dialler]);
            _z_fifo_mt_clear(fifo.as_mut_ptr(), Some(free_query));
        }
    }
}
