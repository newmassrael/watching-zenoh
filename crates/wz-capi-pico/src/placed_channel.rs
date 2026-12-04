// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext_channel_*`: channels for samples, queries and replies laid out over memory the program
//! hands over, refusing what a full one cannot hold, with a receive that waits until a deadline
//! (`docs/design/zext-channels-in-program-memory.md`).
//!
//! A door wz has and zenoh-pico does not, so each is `zext_*`, declared in `zext.h`, behind the
//! `placed-channels` capability. zenoh-pico's own channels (`crate::handlers`) take their handler
//! cell, their counter block, their places and a cell per element from the heap; these take none:
//! the channel's state and its places lie in the program's storage, each place an owned element
//! (`z_owned_sample_t` and its siblings) kept by the copy `z_*_take_from_loaned` makes, which the
//! cooperative engine takes from its object pools.
//!
//! # Who holds the storage
//!
//! The program's handle and the callback `new_in` writes each hold the storage until they are dropped,
//! under the channel's own lock, so no counter needs memory of its own. The one dropped last ends
//! the lock and the condition variable in place and then clears `held`, the last word the library
//! writes there: once `zext_channel_storage_held` answers false, the storage is the program's again.
//! A drop gives up its hold under the lock and touches nothing after unless it was the last, so the
//! last one never ends a lock another drop is still inside.

use core::ffi::c_void;
use core::mem::{align_of, offset_of, size_of, MaybeUninit};
use core::ptr::{self, addr_of_mut, NonNull};
use core::sync::atomic::{AtomicBool, Ordering};

use wz_platform::os::{condvar_in, mutex_in, Condvar, Mutex};

use crate::abi::{
    closure_make, element_copy_into, obj_drop, obj_null, take_block, KeepCopy, TypeFacts,
};
use crate::ffi::{guard_val, guarded};
use crate::result::{
    ZResult, Z_EINVAL, Z_ERR_NULL, Z_ERR_SYSTEM_OUT_OF_MEMORY, Z_OK, Z_RES_CHANNEL_CLOSED,
    Z_RES_CHANNEL_NODATA,
};
use crate::sized::{Out, SizedOut};
use crate::sized_in::{read_in, SizedIn};
use crate::sized_options::write_default;

/// What a channel with every place held does with the next element.
pub type zext_channel_full_t = u8;

/// The newest element is refused and the held ones kept: a fifo that never waits.
pub const ZEXT_CHANNEL_FULL_REFUSE: zext_channel_full_t = 0;

/// The oldest held element is dropped for the newest: a ring.
pub const ZEXT_CHANNEL_FULL_DROP_OLDEST: zext_channel_full_t = 1;

/// The capacity `zext_channel_options_default` writes: zenoh's own default for its channels
/// (`zenoh/src/api/session.rs` @ `API_DATA_RECEPTION_CHANNEL_SIZE: usize = 256;` at 1.10.2).
const DEFAULT_CAPACITY: usize = 256;

/// The alignment the program's storage is held to, as the object pools' region is
/// (`zext_object_pool_place`).
const STORAGE_ALIGN: usize = 16;

/// The shape of a channel: how many elements it holds and what it does when they are held.
/// `struct_size` is the program's `sizeof` of it (`crate::sized_in`).
#[repr(C)]
pub struct zext_channel_options_t {
    pub struct_size: usize,
    /// Elements held at once; at least 1.
    pub capacity: usize,
    /// `ZEXT_CHANNEL_FULL_REFUSE` or `ZEXT_CHANNEL_FULL_DROP_OLDEST`.
    pub full: zext_channel_full_t,
    /// Zero; a tail of one width on every target (rule S1).
    pub reserved: [u8; 7],
}

// The C header's layout, with no padding, on every target: a word of W bytes, 8 or 4.
const _: () = {
    use core::mem::{offset_of, size_of};
    const W: usize = size_of::<usize>();
    assert!(W == 8 || W == 4);
    assert!(offset_of!(zext_channel_options_t, capacity) == W);
    assert!(offset_of!(zext_channel_options_t, full) == 2 * W);
    assert!(offset_of!(zext_channel_options_t, reserved) == 2 * W + 1);
    assert!(size_of::<zext_channel_options_t>() == 2 * W + 8);
};

// SAFETY: `#[repr(C)]`, `struct_size` first, and all zero bytes a value (a capacity of 0, which a door
// refuses, and the refusing policy).
unsafe impl SizedIn for zext_channel_options_t {
    const BASE: usize = size_of::<Self>();
}

/// What a channel has done, written by `zext_channel_*_get_counts` (`crate::sized`).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct zext_channel_counts_t {
    pub struct_size: usize,
    pub capacity: usize,
    /// Elements held now.
    pub held: usize,
    /// The most held at once.
    pub most_held: usize,
    /// Elements the callback put in.
    pub taken: u64,
    /// Elements refused for want of a free place.
    pub refused: u64,
    /// Held elements dropped for a newer one.
    pub dropped: u64,
    /// Elements lost because their copy found no room.
    pub not_kept: u64,
    /// Whether the callback has been dropped.
    pub closed: bool,
    /// Zero.
    pub reserved: [u8; 7],
}

// The C header's layout, with no padding, on every target: a word of W bytes.
const _: () = {
    use core::mem::{offset_of, size_of};
    const W: usize = size_of::<usize>();
    assert!(offset_of!(zext_channel_counts_t, capacity) == W);
    assert!(offset_of!(zext_channel_counts_t, most_held) == 3 * W);
    assert!(offset_of!(zext_channel_counts_t, taken) == 4 * W);
    assert!(offset_of!(zext_channel_counts_t, not_kept) == 4 * W + 24);
    assert!(offset_of!(zext_channel_counts_t, closed) == 4 * W + 32);
    assert!(offset_of!(zext_channel_counts_t, reserved) == 4 * W + 33);
    assert!(size_of::<zext_channel_counts_t>() == 4 * W + 40);
};

// SAFETY: `#[repr(C)]` and `struct_size` first.
unsafe impl SizedOut for zext_channel_counts_t {
    const BASE: usize = size_of::<Self>();
}

/// The kind of element a channel holds, as its doors and its stored state name it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Sample,
    #[cfg(feature = "queryable")]
    Query,
    #[cfg(feature = "query")]
    Reply,
}

impl Kind {
    /// The byte the channel's state keeps the kind as.
    const fn tag(self) -> u8 {
        match self {
            Self::Sample => 0,
            #[cfg(feature = "queryable")]
            Self::Query => 1,
            #[cfg(feature = "query")]
            Self::Reply => 2,
        }
    }

    /// The kind a stored byte names; `None` for one no kind of this build has.
    fn of_tag(tag: u8) -> Option<Self> {
        match tag {
            0 => Some(Self::Sample),
            #[cfg(feature = "queryable")]
            1 => Some(Self::Query),
            #[cfg(feature = "query")]
            2 => Some(Self::Reply),
            _ => None,
        }
    }

    /// The bytes of one owned element, the size of one place.
    fn size(self) -> usize {
        match self {
            Self::Sample => size_of::<crate::pubsub::z_owned_sample_t>(),
            #[cfg(feature = "queryable")]
            Self::Query => size_of::<crate::query::z_owned_query_t>(),
            #[cfg(feature = "query")]
            Self::Reply => size_of::<crate::get::z_owned_reply_t>(),
        }
    }

    /// What the owned element's shared bodies read of its type.
    fn facts(self) -> &'static TypeFacts {
        match self {
            Self::Sample => <crate::pubsub::z_owned_sample_t>::facts(),
            #[cfg(feature = "queryable")]
            Self::Query => <crate::query::z_owned_query_t>::facts(),
            #[cfg(feature = "query")]
            Self::Reply => <crate::get::z_owned_reply_t>::facts(),
        }
    }

    /// The copy `z_*_take_from_loaned` keeps of a lent element.
    fn keep(self) -> KeepCopy {
        match self {
            Self::Sample => <crate::pubsub::z_owned_sample_t>::keep_copy,
            #[cfg(feature = "queryable")]
            Self::Query => <crate::query::z_owned_query_t>::keep_copy,
            #[cfg(feature = "query")]
            Self::Reply => <crate::get::z_owned_reply_t>::keep_copy,
        }
    }
}

/// What a full channel does, as the options name it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Full {
    Refuse,
    DropOldest,
}

impl Full {
    /// The policy a byte names; `None` for one this library does not have.
    fn of_tag(tag: zext_channel_full_t) -> Option<Self> {
        match tag {
            ZEXT_CHANNEL_FULL_REFUSE => Some(Self::Refuse),
            ZEXT_CHANNEL_FULL_DROP_OLDEST => Some(Self::DropOldest),
            _ => None,
        }
    }

    const fn tag(self) -> zext_channel_full_t {
        match self {
            Self::Refuse => ZEXT_CHANNEL_FULL_REFUSE,
            Self::DropOldest => ZEXT_CHANNEL_FULL_DROP_OLDEST,
        }
    }
}

/// The larger of `a` and `b`, in a constant.
const fn larger(a: usize, b: usize) -> usize {
    if a > b {
        a
    } else {
        b
    }
}

#[cfg(feature = "queryable")]
const QUERY_BYTES: usize = size_of::<crate::query::z_owned_query_t>();
#[cfg(not(feature = "queryable"))]
const QUERY_BYTES: usize = 0;
#[cfg(feature = "query")]
const REPLY_BYTES: usize = size_of::<crate::get::z_owned_reply_t>();
#[cfg(not(feature = "query"))]
const REPLY_BYTES: usize = 0;

/// The bytes of the largest owned element of the build.
const ELEMENT_BYTES: usize = larger(
    size_of::<crate::pubsub::z_owned_sample_t>(),
    larger(QUERY_BYTES, REPLY_BYTES),
);

/// One owned element of any kind, held on the stack of a put on its way into a place or out of
/// one, so the copy is made and an evicted element dropped with the channel's lock let go.
#[repr(C, align(16))]
struct Spare(MaybeUninit<[u8; ELEMENT_BYTES]>);

impl Spare {
    fn new() -> Self {
        Self(MaybeUninit::uninit())
    }

    fn at(&mut self) -> *mut u8 {
        self.0.as_mut_ptr().cast()
    }
}

/// The holders of a channel's storage, as bits of [`State::holders`].
const HANDLE: u8 = 1;
const CALLBACK: u8 = 2;

/// What the channel's lock guards.
struct State {
    /// The place of the oldest element.
    head: usize,
    /// Elements held.
    len: usize,
    /// The handle still takes elements: false once it is dropped.
    taking: bool,
    /// The callback has been dropped.
    closed: bool,
    /// Which of [`HANDLE`] and [`CALLBACK`] still hold the storage.
    holders: u8,
    most_held: usize,
    taken: u64,
    refused: u64,
    dropped: u64,
    not_kept: u64,
}

impl State {
    const OPEN: Self = Self {
        head: 0,
        len: 0,
        taking: true,
        closed: false,
        holders: HANDLE | CALLBACK,
        most_held: 0,
        taken: 0,
        refused: 0,
        dropped: 0,
        not_kept: 0,
    };
}

/// The channel's state at the start of the program's storage; its places follow at [`SLOTS_AT`].
#[repr(C)]
struct Placed {
    /// Whether the handle or the callback still holds the storage: the last word the library writes
    /// there ([`release`]), read by `zext_channel_storage_held`.
    held: AtomicBool,
    /// [`Kind::tag`].
    kind: u8,
    /// [`Full::tag`].
    full: u8,
    capacity: usize,
    state: Mutex<State>,
    not_empty: Condvar,
}

/// Where the places start in the storage.
const SLOTS_AT: usize = size_of::<Placed>().next_multiple_of(STORAGE_ALIGN);

const _: () = {
    assert!(offset_of!(Placed, held) == 0);
    assert!(align_of::<Placed>() <= STORAGE_ALIGN);
    assert!(align_of::<crate::pubsub::z_owned_sample_t>() <= STORAGE_ALIGN);
    #[cfg(feature = "queryable")]
    assert!(align_of::<crate::query::z_owned_query_t>() <= STORAGE_ALIGN);
    #[cfg(feature = "query")]
    assert!(align_of::<crate::get::z_owned_reply_t>() <= STORAGE_ALIGN);
};

impl Placed {
    /// The place `steps` after `from`, round the ring.
    fn place_after(&self, from: usize, steps: usize) -> usize {
        from.wrapping_add(steps)
            .checked_rem(self.capacity)
            .unwrap_or(0)
    }
}

/// The place `index` of `size` bytes in the storage at `base`.
///
/// # Safety
/// `base` is a channel's storage, of the bytes its shape takes, and `index` is under its capacity.
unsafe fn slot(base: *mut c_void, index: usize, size: usize) -> *mut u8 {
    // SAFETY: the caller's; the place lies inside the storage, whose bytes `shape` checked.
    unsafe {
        base.cast::<u8>()
            .add(SLOTS_AT.wrapping_add(index.wrapping_mul(size)))
    }
}

/// The capacity, the policy and the bytes the options give a channel of `kind`.
struct Shape {
    capacity: usize,
    full: Full,
    bytes: usize,
}

/// The shape `options` states: the options' refusals (`crate::sized_in`),
/// `ZEXT_ERR_UNSUPPORTED` for a reserved byte set, `Z_EINVAL` for a capacity of 0 or a policy this library does not have, `_Z_ERR_SYSTEM_OUT_OF_MEMORY` for bytes past
/// what an object may take.
///
/// # Safety
/// `options` is null or a sized options struct the program wrote.
unsafe fn shape(options: *const zext_channel_options_t, kind: Kind) -> Result<Shape, ZResult> {
    // SAFETY: the caller's.
    let options = unsafe { read_in(options)? };
    if options.reserved != [0; 7] {
        return Err(crate::result::ZEXT_ERR_UNSUPPORTED);
    }
    let full = Full::of_tag(options.full).ok_or(Z_EINVAL)?;
    if options.capacity == 0 {
        return Err(Z_EINVAL);
    }
    let bytes = options
        .capacity
        .checked_mul(kind.size())
        .and_then(|places| places.checked_add(SLOTS_AT))
        .filter(|bytes| isize::try_from(*bytes).is_ok())
        .ok_or(Z_ERR_SYSTEM_OUT_OF_MEMORY)?;
    Ok(Shape {
        capacity: options.capacity,
        full,
        bytes,
    })
}

/// The body of every `zext_channel_*_storage_size` door.
///
/// # Safety
/// As [`shape`]; `out` is null or writable.
#[inline(never)]
unsafe fn storage_size(
    options: *const zext_channel_options_t,
    out: *mut usize,
    kind: Kind,
) -> ZResult {
    if out.is_null() {
        return Z_ERR_NULL;
    }
    // SAFETY: the caller's.
    unsafe {
        out.write(0);
        match shape(options, kind) {
            Ok(shape) => {
                out.write(shape.bytes);
                Z_OK
            }
            Err(code) => code,
        }
    }
}

/// The body of every `zext_channel_*_new_in` door: the channel laid out over the storage, the
/// callback written as a closure of the kind that puts into it, and the handle. A refusal writes
/// nothing at `storage` and leaves the callback and the handle null.
///
/// # Safety
/// `storage` is null or `len` writable bytes the program hands over; `callback` is null or a
/// writable owned closure of the kind; `channel` is null or a writable handle.
#[inline(never)]
unsafe fn new_in(
    storage: *mut c_void,
    len: usize,
    options: *const zext_channel_options_t,
    callback: *mut u8,
    channel: *mut *mut c_void,
    kind: Kind,
) -> ZResult {
    // SAFETY: the caller's, for each pointer that is not null.
    unsafe {
        if !callback.is_null() {
            closure_make(callback, ptr::null(), None, ptr::null_mut());
        }
        if !channel.is_null() {
            channel.write(ptr::null_mut());
        }
        if storage.is_null() || callback.is_null() || channel.is_null() {
            return Z_ERR_NULL;
        }
        let shape = match shape(options, kind) {
            Ok(shape) => shape,
            Err(code) => return code,
        };
        if storage.cast::<u8>().align_offset(STORAGE_ALIGN) != 0 {
            return Z_EINVAL;
        }
        if len < shape.bytes {
            return Z_ERR_SYSTEM_OUT_OF_MEMORY;
        }
        let at = storage.cast::<Placed>();
        addr_of_mut!((*at).held).write(AtomicBool::new(true));
        addr_of_mut!((*at).kind).write(kind.tag());
        addr_of_mut!((*at).full).write(shape.full.tag());
        addr_of_mut!((*at).capacity).write(shape.capacity);
        mutex_in(NonNull::new_unchecked(addr_of_mut!((*at).state)), |state| {
            state.write(State::OPEN)
        });
        condvar_in(NonNull::new_unchecked(addr_of_mut!((*at).not_empty)));
        let call: unsafe extern "C" fn(*const c_void, *mut c_void) = put_element;
        closure_make(
            callback,
            call as *const c_void,
            Some(callback_dropped),
            storage,
        );
        channel.write(storage);
        Z_OK
    }
}

/// The callback's call: keep a copy of the lent element in the next free place.
///
/// # Safety
/// `context` is the storage of a channel its callback still holds; `element` is null or an
/// element of the channel's kind, lent for the call.
unsafe extern "C" fn put_element(element: *const c_void, context: *mut c_void) {
    // SAFETY: the caller's.
    guard_val(|| unsafe { put(element, context) });
}

/// The body of [`put_element`].
///
/// # Safety
/// As [`put_element`].
#[inline(never)]
unsafe fn put(element: *const c_void, base: *mut c_void) {
    if element.is_null() || base.is_null() {
        return;
    }
    // SAFETY: the callback holds the storage for as long as it is called (the library lets go of a
    // callback after its last call has returned), so the channel stands throughout.
    let placed = unsafe { &*base.cast::<Placed>() };
    let (Some(kind), Some(full)) = (Kind::of_tag(placed.kind), Full::of_tag(placed.full)) else {
        return;
    };
    {
        let mut state = placed.state.lock();
        if !state.taking || state.closed {
            return;
        }
        if full == Full::Refuse && state.len >= placed.capacity {
            state.refused = state.refused.saturating_add(1);
            return;
        }
    }
    // The copy is made with the lock let go: a receive is not held up by it.
    let mut copy = Spare::new();
    // SAFETY: the spare holds an element of any kind, aligned for it; `element` is the caller's.
    if unsafe { element_copy_into(copy.at(), element, kind.facts(), kind.keep()) } != Z_OK {
        let mut state = placed.state.lock();
        state.not_kept = state.not_kept.saturating_add(1);
        return;
    }
    let size = kind.size();
    let mut evicted = Spare::new();
    let mut has_evicted = false;
    let kept = {
        let mut state = placed.state.lock();
        if !state.taking || state.closed {
            false
        } else if state.len >= placed.capacity && full == Full::Refuse {
            state.refused = state.refused.saturating_add(1);
            false
        } else {
            if state.len >= placed.capacity {
                // SAFETY: the head is a held place of the storage, and the spare holds one element.
                unsafe { take_block(evicted.at(), slot(base, state.head, size), size) };
                state.head = placed.place_after(state.head, 1);
                state.len = state.len.saturating_sub(1);
                state.dropped = state.dropped.saturating_add(1);
                has_evicted = true;
            }
            let tail = placed.place_after(state.head, state.len);
            // SAFETY: the tail is a free place of the storage; the copy moves into it whole.
            unsafe { take_block(slot(base, tail, size), copy.at(), size) };
            state.len = state.len.saturating_add(1);
            state.taken = state.taken.saturating_add(1);
            state.most_held = state.most_held.max(state.len);
            true
        }
    };
    // Past the lock: the callback still holds the storage, so the channel stands for the wake.
    if kept {
        placed.not_empty.notify_one();
    } else {
        // SAFETY: the copy was made here and went into no place.
        unsafe { obj_drop(copy.at(), kind.facts()) };
    }
    if has_evicted {
        // SAFETY: the evicted element was moved out of its place here and is held by nothing else.
        unsafe { obj_drop(evicted.at(), kind.facts()) };
    }
}

/// The callback's drop: the channel is closed, and the callback lets go of the storage.
///
/// # Safety
/// `context` is the storage of a channel whose callback this is, dropped once.
unsafe extern "C" fn callback_dropped(context: *mut c_void) {
    if context.is_null() {
        return;
    }
    // SAFETY: the callback holds the storage until this call lets go of it.
    let last = unsafe {
        let placed = &*context.cast::<Placed>();
        let mut state = placed.state.lock();
        state.closed = true;
        state.holders &= !CALLBACK;
        // Under the lock: past it the handle may be dropped and end the condition variable.
        placed.not_empty.notify_all();
        state.holders == 0
    };
    if last {
        // SAFETY: neither holder is left, and this call gave up the last hold.
        unsafe { release(context) };
    }
}

/// The handle's drop: the elements held are dropped, the callback keeps nothing after, and the
/// handle lets go of the storage.
///
/// # Safety
/// `handle` is null or an owned handle the program drops.
#[inline(never)]
unsafe fn handle_drop(handle: *mut *mut c_void) {
    if handle.is_null() {
        return;
    }
    // SAFETY: the caller's.
    let base = unsafe { handle.replace(ptr::null_mut()) };
    if base.is_null() {
        return;
    }
    // SAFETY: the handle holds the storage until the end of this call.
    let placed = unsafe { &*base.cast::<Placed>() };
    let Some(kind) = Kind::of_tag(placed.kind) else {
        return;
    };
    let (head, len) = {
        let mut state = placed.state.lock();
        state.taking = false;
        let held = (state.head, state.len);
        state.len = 0;
        held
    };
    // With `taking` false the callback writes no place, so these are this call's alone.
    // SAFETY: the places were held, and the handle still holds the storage.
    unsafe { drop_held(base, placed, head, len, kind) };
    let last = {
        let mut state = placed.state.lock();
        state.holders &= !HANDLE;
        state.holders == 0
    };
    if last {
        // SAFETY: neither holder is left, and this call gave up the last hold.
        unsafe { release(base) };
    }
}

/// Drop the `len` elements held from place `head` on.
///
/// # Safety
/// Those places hold elements of `kind` that nothing else reaches.
unsafe fn drop_held(base: *mut c_void, placed: &Placed, head: usize, len: usize, kind: Kind) {
    let size = kind.size();
    for step in 0..len {
        // SAFETY: the caller's.
        unsafe {
            obj_drop(
                slot(base, placed.place_after(head, step), size),
                kind.facts(),
            )
        };
    }
}

/// Give the storage back: what is still held is dropped, the lock and the condition variable end in
/// place, and `held` is cleared, after which the library touches nothing there.
///
/// # Safety
/// `base` is a channel's storage that neither holder holds any more, released once.
unsafe fn release(base: *mut c_void) {
    let at = base.cast::<Placed>();
    // SAFETY: the caller's: nothing else reaches the channel now.
    unsafe {
        {
            let placed = &*at;
            if let Some(kind) = Kind::of_tag(placed.kind) {
                let (head, len) = {
                    let mut state = placed.state.lock();
                    let held = (state.head, state.len);
                    state.len = 0;
                    held
                };
                drop_held(base, placed, head, len, kind);
            }
        }
        ptr::drop_in_place(addr_of_mut!((*at).state));
        ptr::drop_in_place(addr_of_mut!((*at).not_empty));
        (*at).held.store(false, Ordering::Release);
    }
}

/// The channel a handle holds, checked against the door's kind: `Z_ERR_NULL` for a null handle
/// or one in its null state, `Z_EINVAL` for a channel of another kind.
///
/// # Safety
/// `handle` is null or a handle of a channel it holds.
unsafe fn held_channel<'a>(
    handle: *const *mut c_void,
    kind: Kind,
) -> Result<(&'a Placed, *mut c_void), ZResult> {
    if handle.is_null() {
        return Err(Z_ERR_NULL);
    }
    // SAFETY: the caller's.
    let base = unsafe { handle.read() };
    if base.is_null() {
        return Err(Z_ERR_NULL);
    }
    // SAFETY: the handle holds the storage.
    let placed = unsafe { &*base.cast::<Placed>() };
    if placed.kind != kind.tag() {
        return Err(Z_EINVAL);
    }
    Ok((placed, base))
}

/// The oldest element moved into `out`, or the close: `None` while the channel is open and holds
/// none.
///
/// # Safety
/// `out` is a writable owned element of `kind`; the guard is the channel's at `base`.
unsafe fn take_held(
    placed: &Placed,
    base: *mut c_void,
    state: &mut State,
    out: *mut u8,
    kind: Kind,
) -> Option<ZResult> {
    if state.len > 0 {
        let size = kind.size();
        // SAFETY: the head is a held place; `out` is the caller's, nulled before.
        unsafe { take_block(out, slot(base, state.head, size), size) };
        state.head = placed.place_after(state.head, 1);
        state.len = state.len.saturating_sub(1);
        return Some(Z_OK);
    }
    if state.closed {
        return Some(Z_RES_CHANNEL_CLOSED);
    }
    None
}

/// The body of every `zext_channel_*_try_recv` door.
///
/// # Safety
/// `handle` as [`held_channel`]; `out` is null or a writable owned element of `kind`.
#[inline(never)]
unsafe fn receive_now(handle: *const *mut c_void, out: *mut u8, kind: Kind) -> ZResult {
    if out.is_null() {
        return Z_ERR_NULL;
    }
    // SAFETY: the caller's.
    unsafe {
        obj_null(out, kind.facts());
        let (placed, base) = match held_channel(handle, kind) {
            Ok(held) => held,
            Err(code) => return code,
        };
        let mut state = placed.state.lock();
        take_held(placed, base, &mut state, out, kind).unwrap_or(Z_RES_CHANNEL_NODATA)
    }
}

/// The milliseconds to wait for `deadline` of the monotonic clock, rounded up; 0 once it has
/// passed, to the microsecond.
#[cfg(feature = "multi-thread")]
fn left_ms(deadline: &crate::platform::z_clock_t) -> u64 {
    let now = crate::os::clock_now();
    // `c_ulong` is 32 bits on Windows and 64 elsewhere: a widening on one host, none on another.
    #[allow(clippy::useless_conversion)]
    let micros = u64::from(crate::os::clock_elapsed_between(
        deadline,
        &now,
        crate::os::Unit::Micro,
    ));
    micros.div_ceil(1_000)
}

/// The body of every `zext_channel_*_recv` door: [`receive_now`], waiting for an element or the
/// close until `deadline`, or with no bound for a null one.
///
/// # Safety
/// As [`receive_now`]; `deadline` is null or a reading of the monotonic clock.
#[cfg(feature = "multi-thread")]
#[inline(never)]
unsafe fn receive_until(
    handle: *const *mut c_void,
    out: *mut u8,
    deadline: *const crate::platform::z_clock_t,
    kind: Kind,
) -> ZResult {
    if out.is_null() {
        return Z_ERR_NULL;
    }
    // SAFETY: the caller's.
    unsafe {
        obj_null(out, kind.facts());
        let deadline = deadline.as_ref().copied();
        let (placed, base) = match held_channel(handle, kind) {
            Ok(held) => held,
            Err(code) => return code,
        };
        let mut state = placed.state.lock();
        loop {
            if let Some(answer) = take_held(placed, base, &mut state, out, kind) {
                return answer;
            }
            match deadline {
                None => state = placed.not_empty.wait(state),
                Some(deadline) => {
                    let left = left_ms(&deadline);
                    if left == 0 {
                        return Z_RES_CHANNEL_NODATA;
                    }
                    state = placed.not_empty.wait_timeout_ms(state, left).0;
                }
            }
        }
    }
}

/// The body of every `zext_channel_*_get_counts` door.
///
/// # Safety
/// `handle` as [`held_channel`]; `out` is null or a sized counts struct the program wrote.
#[inline(never)]
unsafe fn get_counts(
    handle: *const *mut c_void,
    out: *mut zext_channel_counts_t,
    kind: Kind,
) -> ZResult {
    // SAFETY: the caller's.
    unsafe {
        let (placed, _) = match held_channel(handle, kind) {
            Ok(held) => held,
            Err(code) => return code,
        };
        let target = match Out::of(out) {
            Ok(target) => target,
            Err(code) => return code,
        };
        let value = {
            let state = placed.state.lock();
            zext_channel_counts_t {
                reserved: [0; 7],
                struct_size: 0,
                capacity: placed.capacity,
                held: state.len,
                most_held: state.most_held,
                taken: state.taken,
                refused: state.refused,
                dropped: state.dropped,
                not_kept: state.not_kept,
                closed: state.closed,
            }
        };
        target.put(&value);
        Z_OK
    }
}

/// The defaults of a channel's options: 256 places, refusing when full.
///
/// # Safety
/// `options` is null or a sized options struct the program wrote (`crate::sized_options`).
#[no_mangle]
pub unsafe extern "C" fn zext_channel_options_default(options: *mut zext_channel_options_t) {
    // SAFETY: the caller's.
    guard_val(|| unsafe {
        write_default(
            options,
            &zext_channel_options_t {
                reserved: [0; 7],
                struct_size: size_of::<zext_channel_options_t>(),
                capacity: DEFAULT_CAPACITY,
                full: ZEXT_CHANNEL_FULL_REFUSE,
            },
        );
    });
}

/// Whether a channel placed in `storage` is still held by its handle or its callback; false for a
/// null `storage`. Meaningful only for storage a channel was placed in.
///
/// # Safety
/// `storage` is null or storage a channel was placed in.
#[no_mangle]
pub unsafe extern "C" fn zext_channel_storage_held(storage: *const c_void) -> bool {
    // SAFETY: the caller's: `held` is the first byte of a placed channel.
    guard_val(|| {
        !storage.is_null() && unsafe { &*storage.cast::<AtomicBool>() }.load(Ordering::Acquire)
    })
}

/// The doors of the channels of one element kind.
macro_rules! channel_doors {
    (
        kind: $kind:expr,
        element: $Element:ty,
        closure: $Closure:ty,
        owned: $Owned:ident,
        loaned: $Loaned:ident,
        moved: $Moved:ident,
        storage_size: $storage_size:ident,
        new_in: $new_in:ident,
        try_recv: $try_recv:ident,
        recv: $recv:ident,
        get_counts: $get_counts:ident,
        loan: $loan:ident,
        mv: $mv:ident,
        drop: $drop:ident,
        null: $null:ident,
        check: $check:ident $(,)?
    ) => {
        /// The program's handle of a channel: the storage it was placed in, null in its null state.
        #[repr(C)]
        pub struct $Owned {
            pub(crate) channel: *mut c_void,
        }

        /// A channel lent to a receive.
        #[repr(C)]
        pub struct $Loaned {
            pub(crate) channel: *mut c_void,
        }

        /// A channel moved to its drop.
        #[repr(C)]
        pub struct $Moved {
            pub(crate) _this: $Owned,
        }

        /// The bytes a channel of these options takes, in `out`.
        ///
        /// # Safety
        /// As the body's.
        #[no_mangle]
        pub unsafe extern "C" fn $storage_size(
            options: *const zext_channel_options_t,
            out: *mut usize,
        ) -> ZResult {
            // SAFETY: the caller's.
            guarded(|| unsafe { storage_size(options, out, $kind) })
        }

        /// A channel laid out over `storage`, its callback and its handle written: the closure
        /// first, as zenoh-pico's channels take it (rule L6).
        ///
        /// # Safety
        /// As the body's.
        #[no_mangle]
        pub unsafe extern "C" fn $new_in(
            callback: *mut $Closure,
            channel: *mut $Owned,
            storage: *mut c_void,
            len: usize,
            options: *const zext_channel_options_t,
        ) -> ZResult {
            // SAFETY: the caller's.
            guarded(|| unsafe {
                new_in(
                    storage,
                    len,
                    options,
                    callback.cast(),
                    channel.cast(),
                    $kind,
                )
            })
        }

        /// The oldest element held, without waiting.
        ///
        /// # Safety
        /// As the body's.
        #[no_mangle]
        pub unsafe extern "C" fn $try_recv(channel: *const $Loaned, out: *mut $Element) -> ZResult {
            // SAFETY: the caller's.
            guarded(|| unsafe { receive_now(channel.cast(), out.cast(), $kind) })
        }

        /// The oldest element held, waiting for one or the close until `deadline`.
        ///
        /// # Safety
        /// As the body's.
        #[cfg(feature = "multi-thread")]
        #[no_mangle]
        pub unsafe extern "C" fn $recv(
            channel: *const $Loaned,
            out: *mut $Element,
            deadline: *const crate::platform::z_clock_t,
        ) -> ZResult {
            // SAFETY: the caller's.
            guarded(|| unsafe { receive_until(channel.cast(), out.cast(), deadline, $kind) })
        }

        /// What the channel has done, written into `out`.
        ///
        /// # Safety
        /// As the body's.
        #[no_mangle]
        pub unsafe extern "C" fn $get_counts(
            channel: *const $Loaned,
            out: *mut zext_channel_counts_t,
        ) -> ZResult {
            // SAFETY: the caller's.
            guarded(|| unsafe { get_counts(channel.cast(), out, $kind) })
        }

        /// The loan of a channel: a cast.
        ///
        /// # Safety
        /// `channel` is null or an owned channel.
        #[no_mangle]
        pub unsafe extern "C" fn $loan(channel: *const $Owned) -> *const $Loaned {
            channel.cast()
        }

        /// The moved form of a channel, for its drop: a cast.
        ///
        /// # Safety
        /// `channel` is null or an owned channel.
        #[no_mangle]
        pub unsafe extern "C" fn $mv(channel: *mut $Owned) -> *mut $Moved {
            channel.cast()
        }

        /// Drop the handle: the elements held are dropped and the callback keeps nothing after.
        /// Idempotent.
        ///
        /// # Safety
        /// `channel` is null or a moved channel.
        #[no_mangle]
        pub unsafe extern "C" fn $drop(channel: *mut $Moved) {
            // SAFETY: the caller's.
            guard_val(|| unsafe { handle_drop(channel.cast()) });
        }

        /// Write the null state.
        ///
        /// # Safety
        /// `channel` is null or writable.
        #[no_mangle]
        pub unsafe extern "C" fn $null(channel: *mut $Owned) {
            if !channel.is_null() {
                // SAFETY: the caller's.
                unsafe { (*channel).channel = ptr::null_mut() };
            }
        }

        /// Whether the handle holds a channel.
        ///
        /// # Safety
        /// `channel` is null or an owned channel.
        #[no_mangle]
        pub unsafe extern "C" fn $check(channel: *const $Owned) -> bool {
            // SAFETY: the caller's.
            !channel.is_null() && !unsafe { (*channel).channel }.is_null()
        }
    };
}

channel_doors! {
    kind: Kind::Sample,
    element: crate::pubsub::z_owned_sample_t,
    closure: crate::pubsub::z_owned_closure_sample_t,
    owned: zext_owned_channel_sample_t,
    loaned: zext_loaned_channel_sample_t,
    moved: zext_moved_channel_sample_t,
    storage_size: zext_channel_sample_storage_size,
    new_in: zext_channel_sample_new_in,
    try_recv: zext_channel_sample_try_recv,
    recv: zext_channel_sample_recv,
    get_counts: zext_channel_sample_get_counts,
    loan: zext_channel_sample_loan,
    mv: zext_channel_sample_move,
    drop: zext_channel_sample_drop,
    null: zext_internal_channel_sample_null,
    check: zext_internal_channel_sample_check,
}

#[cfg(feature = "queryable")]
channel_doors! {
    kind: Kind::Query,
    element: crate::query::z_owned_query_t,
    closure: crate::query::z_owned_closure_query_t,
    owned: zext_owned_channel_query_t,
    loaned: zext_loaned_channel_query_t,
    moved: zext_moved_channel_query_t,
    storage_size: zext_channel_query_storage_size,
    new_in: zext_channel_query_new_in,
    try_recv: zext_channel_query_try_recv,
    recv: zext_channel_query_recv,
    get_counts: zext_channel_query_get_counts,
    loan: zext_channel_query_loan,
    mv: zext_channel_query_move,
    drop: zext_channel_query_drop,
    null: zext_internal_channel_query_null,
    check: zext_internal_channel_query_check,
}

#[cfg(feature = "query")]
channel_doors! {
    kind: Kind::Reply,
    element: crate::get::z_owned_reply_t,
    closure: crate::get::z_owned_closure_reply_t,
    owned: zext_owned_channel_reply_t,
    loaned: zext_loaned_channel_reply_t,
    moved: zext_moved_channel_reply_t,
    storage_size: zext_channel_reply_storage_size,
    new_in: zext_channel_reply_new_in,
    try_recv: zext_channel_reply_try_recv,
    recv: zext_channel_reply_recv,
    get_counts: zext_channel_reply_get_counts,
    loan: zext_channel_reply_loan,
    mv: zext_channel_reply_move,
    drop: zext_channel_reply_drop,
    null: zext_internal_channel_reply_null,
    check: zext_internal_channel_reply_check,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Storage a program hands over, aligned as the doors ask.
    #[repr(C, align(16))]
    struct Storage([u8; 4096]);

    impl Storage {
        fn boxed() -> Box<Self> {
            Box::new(Self([0xA5; 4096]))
        }

        fn at(&mut self) -> *mut c_void {
            self.0.as_mut_ptr().cast()
        }
    }

    fn options(capacity: usize, full: zext_channel_full_t) -> zext_channel_options_t {
        zext_channel_options_t {
            reserved: [0; 7],
            struct_size: size_of::<zext_channel_options_t>(),
            capacity,
            full,
        }
    }

    fn null_sample_handle() -> zext_owned_channel_sample_t {
        zext_owned_channel_sample_t {
            channel: ptr::null_mut(),
        }
    }

    /// The defaults are written no further than the program's size. Turned red by a default
    /// written whole whatever the size, or by another capacity or policy.
    #[test]
    fn the_options_default_writes_no_further_than_its_size() {
        let defaults = options(DEFAULT_CAPACITY, ZEXT_CHANNEL_FULL_REFUSE);
        crate::sized_options::the_default_writes_no_further_than_its_size(
            &defaults,
            |a, b| a.struct_size == b.struct_size && a.capacity == b.capacity && a.full == b.full,
            // SAFETY: the helper hands a sized struct of its own, or null.
            |at| unsafe { zext_channel_options_default(at) },
        );
    }

    /// A reserved byte set is refused as a member this library does not have, 0 written. Turned red
    /// by a shape that leaves `reserved` unread.
    #[test]
    fn a_reserved_byte_set_is_refused() {
        let mut set = options(4, ZEXT_CHANNEL_FULL_REFUSE);
        set.reserved[6] = 1;
        let mut bytes = usize::MAX;
        // SAFETY: each pointer is a live local.
        let code = unsafe { zext_channel_sample_storage_size(&set, &mut bytes) };
        assert_eq!(code, crate::result::ZEXT_ERR_UNSUPPORTED);
        assert_eq!(bytes, 0, "nothing is answered for a refused shape");
    }

    /// The storage size is the state and one owned element a place, and a shape no channel has is
    /// refused with 0 written. Turned red by a size that leaves out the state, or a capacity of 0
    /// or an unknown policy taken.
    #[test]
    fn the_storage_size_holds_the_state_and_each_place_and_refuses_a_bad_shape() {
        let mut bytes = usize::MAX;
        // SAFETY: each pointer is a live local.
        unsafe {
            assert_eq!(
                zext_channel_sample_storage_size(&options(4, ZEXT_CHANNEL_FULL_REFUSE), &mut bytes),
                Z_OK
            );
            assert_eq!(
                bytes,
                SLOTS_AT + 4 * size_of::<crate::pubsub::z_owned_sample_t>()
            );
            for refused in [options(0, ZEXT_CHANNEL_FULL_REFUSE), options(4, 7)] {
                bytes = usize::MAX;
                assert_eq!(
                    zext_channel_sample_storage_size(&refused, &mut bytes),
                    Z_EINVAL
                );
                assert_eq!(bytes, 0, "nothing is answered for a refused shape");
            }
            assert_eq!(
                zext_channel_sample_storage_size(
                    &options(usize::MAX, ZEXT_CHANNEL_FULL_REFUSE),
                    &mut bytes
                ),
                Z_ERR_SYSTEM_OUT_OF_MEMORY
            );
            assert_eq!(
                zext_channel_sample_storage_size(&options(4, 0), ptr::null_mut()),
                Z_ERR_NULL
            );
            assert_eq!(
                zext_channel_sample_storage_size(ptr::null(), &mut bytes),
                Z_ERR_NULL
            );
        }
        crate::sized_in::the_size_rule_holds(
            &options(2, ZEXT_CHANNEL_FULL_DROP_OLDEST),
            Z_OK,
            |at| {
                let mut bytes = 0;
                // SAFETY: the helper hands a sized struct of its own.
                unsafe { zext_channel_sample_storage_size(at, &mut bytes) }
            },
        );
    }

    /// A `new_in` refused for its storage, its length or a null argument writes nothing at the
    /// storage and leaves the callback and the handle null. Turned red by a check made after the
    /// state is written, or outputs left as they were.
    #[test]
    fn a_refused_new_in_writes_nothing_and_leaves_its_outputs_null() {
        let mut storage = Storage::boxed();
        let base = storage.at();
        let mut need = 0;
        let shape = options(2, ZEXT_CHANNEL_FULL_REFUSE);
        // SAFETY: every pointer is a live local or the boxed storage.
        unsafe {
            assert_eq!(zext_channel_sample_storage_size(&shape, &mut need), Z_OK);
            let cases: [(*mut c_void, usize, ZResult); 3] = [
                (base.cast::<u8>().add(1).cast(), need, Z_EINVAL),
                (base, need - 1, Z_ERR_SYSTEM_OUT_OF_MEMORY),
                (ptr::null_mut(), need, Z_ERR_NULL),
            ];
            for (at, len, answer) in cases {
                let mut callback: crate::pubsub::z_owned_closure_sample_t = core::mem::zeroed();
                callback.context = base;
                let mut handle = zext_owned_channel_sample_t { channel: base };
                assert_eq!(
                    zext_channel_sample_new_in(&mut callback, &mut handle, at, len, &shape),
                    answer
                );
                assert!(callback.call.is_none() && callback.context.is_null());
                assert!(!zext_internal_channel_sample_check(&handle));
            }
            let mut callback: crate::pubsub::z_owned_closure_sample_t = core::mem::zeroed();
            assert_eq!(
                zext_channel_sample_new_in(&mut callback, ptr::null_mut(), base, need, &shape),
                Z_ERR_NULL
            );
            assert!(callback.call.is_none());
        }
        assert!(
            storage.0.iter().all(|byte| *byte == 0xA5),
            "a refused new_in writes nothing at the storage"
        );
    }

    /// A `new_in` refused for its options, a `full` this library does not have or a capacity of 0,
    /// writes nothing at the storage and leaves the callback and the handle null, as one refused
    /// for its storage does: the storage is never the library's, and no answer of whether
    /// it is held is written there. Turned red by options read after the state is written.
    #[test]
    fn a_place_refused_for_its_options_writes_nothing() {
        let mut storage = Storage::boxed();
        let base = storage.at();
        let len = storage.0.len();
        for shape in [
            options(11, ZEXT_CHANNEL_FULL_DROP_OLDEST + 1),
            options(0, ZEXT_CHANNEL_FULL_REFUSE),
        ] {
            // SAFETY: every pointer is a live local or the boxed storage, writable for `len`.
            unsafe {
                let mut callback: crate::pubsub::z_owned_closure_sample_t = core::mem::zeroed();
                callback.context = base;
                let mut handle = zext_owned_channel_sample_t { channel: base };
                assert_eq!(
                    zext_channel_sample_new_in(&mut callback, &mut handle, base, len, &shape),
                    Z_EINVAL
                );
                assert!(callback.call.is_none() && callback.context.is_null());
                assert!(!zext_internal_channel_sample_check(&handle));
            }
        }
        assert!(
            storage.0.iter().all(|byte| *byte == 0xA5),
            "a new_in refused for its options writes nothing at the storage"
        );
    }

    /// A placed channel's handle and callback each hold the storage, and it is the program's once
    /// both are dropped, whichever goes first. Turned red by a release on the first drop, or none.
    #[test]
    fn the_storage_is_held_until_the_handle_and_the_callback_are_both_dropped() {
        for handle_first in [true, false] {
            let mut storage = Storage::boxed();
            let base = storage.at();
            // SAFETY: every pointer is a live local or the boxed storage, which outlives the
            // channel.
            unsafe {
                let mut callback: crate::pubsub::z_owned_closure_sample_t = core::mem::zeroed();
                let mut handle = null_sample_handle();
                assert_eq!(
                    zext_channel_sample_new_in(
                        &mut callback,
                        &mut handle,
                        base,
                        4096,
                        &options(2, ZEXT_CHANNEL_FULL_REFUSE)
                    ),
                    Z_OK
                );
                assert!(zext_internal_channel_sample_check(&handle));
                assert!(crate::pubsub::z_internal_closure_sample_check(&callback));
                assert!(zext_channel_storage_held(base));
                if handle_first {
                    zext_channel_sample_drop(zext_channel_sample_move(&mut handle));
                    assert!(!zext_internal_channel_sample_check(&handle));
                    assert!(zext_channel_storage_held(base), "the callback holds it");
                    crate::pubsub::z_closure_sample_drop(crate::pubsub::z_closure_sample_move(
                        &mut callback,
                    ));
                } else {
                    crate::pubsub::z_closure_sample_drop(crate::pubsub::z_closure_sample_move(
                        &mut callback,
                    ));
                    assert!(zext_channel_storage_held(base), "the handle holds it");
                    let mut counts: zext_channel_counts_t = core::mem::zeroed();
                    counts.struct_size = size_of::<zext_channel_counts_t>();
                    assert_eq!(
                        zext_channel_sample_get_counts(
                            zext_channel_sample_loan(&handle),
                            &mut counts
                        ),
                        Z_OK
                    );
                    assert!(counts.closed, "the callback's drop closes the channel");
                    zext_channel_sample_drop(zext_channel_sample_move(&mut handle));
                }
                assert!(!zext_channel_storage_held(base));
                // A second drop and a drop of the null state do nothing.
                zext_channel_sample_drop(zext_channel_sample_move(&mut handle));
            }
            // SAFETY: null is an argument the door answers.
            assert!(!unsafe { zext_channel_storage_held(ptr::null()) });
        }
    }

    /// A handle in its null state, a null one and a null destination are refused, the counts
    /// under the size rule. Turned red by a door that reads through a null handle.
    #[test]
    fn a_null_handle_or_destination_is_refused() {
        // SAFETY: every pointer is a live local or null.
        unsafe {
            let mut handle = null_sample_handle();
            zext_internal_channel_sample_null(&mut handle);
            assert!(!zext_internal_channel_sample_check(&handle));
            assert!(!zext_internal_channel_sample_check(ptr::null()));
            let mut out: crate::pubsub::z_owned_sample_t = core::mem::zeroed();
            assert_eq!(
                zext_channel_sample_try_recv(zext_channel_sample_loan(&handle), &mut out),
                Z_ERR_NULL
            );
            assert_eq!(
                zext_channel_sample_try_recv(ptr::null(), &mut out),
                Z_ERR_NULL
            );
            let mut counts: zext_channel_counts_t = core::mem::zeroed();
            counts.struct_size = size_of::<zext_channel_counts_t>();
            assert_eq!(
                zext_channel_sample_get_counts(zext_channel_sample_loan(&handle), &mut counts),
                Z_ERR_NULL
            );
            let mut storage = Storage::boxed();
            let mut callback: crate::pubsub::z_owned_closure_sample_t = core::mem::zeroed();
            assert_eq!(
                zext_channel_sample_new_in(
                    &mut callback,
                    &mut handle,
                    storage.at(),
                    4096,
                    &options(1, ZEXT_CHANNEL_FULL_REFUSE)
                ),
                Z_OK
            );
            assert_eq!(
                zext_channel_sample_try_recv(zext_channel_sample_loan(&handle), ptr::null_mut()),
                Z_ERR_NULL
            );
            let loaned = zext_channel_sample_loan(&handle);
            crate::sized::a_short_struct_is_refused_untouched::<zext_channel_counts_t, _>(
                |at| zext_channel_sample_get_counts(loaned, at),
                Z_EINVAL,
            );
            zext_channel_sample_drop(zext_channel_sample_move(&mut handle));
            crate::pubsub::z_closure_sample_drop(crate::pubsub::z_closure_sample_move(
                &mut callback,
            ));
        }
    }

    /// A sample handed to a sample channel's callback is received whole. Turned red by a kind
    /// whose copy or size is another kind's.
    #[test]
    fn a_sample_put_by_the_callback_is_received() {
        struct Held;
        impl wz_session_core::sink::SampleView for Held {
            fn keyexpr(&self) -> &str {
                "demo/placed"
            }
            fn payload(&self) -> &[u8] {
                b"sample"
            }
            fn kind(&self) -> wz_session_core::sample::SampleKind {
                wz_session_core::sample::SampleKind::Put
            }
            fn reliability(&self) -> wz_session_core::reliability::Reliability {
                wz_session_core::reliability::Reliability::Reliable
            }
            fn attachment(&self) -> Option<&[u8]> {
                None
            }
        }
        let mut storage = Storage::boxed();
        // SAFETY: every pointer is a live local or the boxed storage, which outlives the channel.
        unsafe {
            let mut callback: crate::pubsub::z_owned_closure_sample_t = core::mem::zeroed();
            let mut handle = null_sample_handle();
            assert_eq!(
                zext_channel_sample_new_in(
                    &mut callback,
                    &mut handle,
                    storage.at(),
                    4096,
                    &options(2, ZEXT_CHANNEL_FULL_REFUSE)
                ),
                Z_OK
            );
            let mut deliver = crate::pubsub::make_subscriber_callback(std::sync::Arc::new(
                crate::pubsub::CClosure::uncounted(callback.context, callback.call, None),
            ));
            deliver(&Held);
            let mut out: crate::pubsub::z_owned_sample_t = core::mem::zeroed();
            assert_eq!(
                zext_channel_sample_try_recv(zext_channel_sample_loan(&handle), &mut out),
                Z_OK
            );
            let payload = crate::bytes::bytes_ref(crate::pubsub::z_sample_payload(
                crate::pubsub::z_sample_loan(&out),
            ))
            .expect("a payload")
            .as_slice()
            .to_vec();
            assert_eq!(payload, b"sample");
            crate::pubsub::z_sample_drop(crate::pubsub::z_sample_move(&mut out));
            assert_eq!(
                zext_channel_sample_try_recv(zext_channel_sample_loan(&handle), &mut out),
                Z_RES_CHANNEL_NODATA
            );
            zext_channel_sample_drop(zext_channel_sample_move(&mut handle));
            crate::pubsub::z_closure_sample_drop(crate::pubsub::z_closure_sample_move(
                &mut callback,
            ));
        }
    }

    #[cfg(feature = "query")]
    mod replies {
        use super::*;
        use crate::get::{
            reply_callback, z_closure_reply_drop, z_closure_reply_move, z_owned_closure_reply_t,
            z_owned_reply_t, z_reply_drop, z_reply_loan, z_reply_move, z_reply_ok, CReplyClosure,
        };
        use wz_session_core::reply_sink::{ReplyKind, ReplyView};

        /// A Put reply whose payload is the test's.
        struct Reply<'a> {
            payload: &'a [u8],
        }

        impl ReplyView for Reply<'_> {
            fn rid(&self) -> wz_session_core::wire_id::RequestId {
                1
            }
            fn keyexpr(&self) -> &str {
                "demo/placed"
            }
            fn kind(&self) -> ReplyKind {
                ReplyKind::Put
            }
            fn payload(&self) -> &[u8] {
                self.payload
            }
            fn err_encoding(&self) -> Option<(u32, Option<&[u8]>)> {
                None
            }
            fn timestamp_parts(&self) -> Option<wz_session_core::reply_stage::TimestampParts<'_>> {
                None
            }
        }

        /// A reply channel placed in its own storage, with the callback the session would hold.
        struct Channel {
            storage: Box<Storage>,
            callback: z_owned_closure_reply_t,
            handle: zext_owned_channel_reply_t,
        }

        impl Channel {
            fn new(capacity: usize, full: zext_channel_full_t) -> Self {
                let mut storage = Storage::boxed();
                // SAFETY: an all-zero closure is the null one.
                let mut callback: z_owned_closure_reply_t = unsafe { core::mem::zeroed() };
                let mut handle = zext_owned_channel_reply_t {
                    channel: ptr::null_mut(),
                };
                // SAFETY: every pointer is a live local or the boxed storage, which the value
                // keeps.
                let placed = unsafe {
                    zext_channel_reply_new_in(
                        &mut callback,
                        &mut handle,
                        storage.at(),
                        4096,
                        &options(capacity, full),
                    )
                };
                assert_eq!(placed, Z_OK);
                Self {
                    storage,
                    callback,
                    handle,
                }
            }

            /// What the session does with a reply: lend it to the callback.
            fn put(&self, payload: &[u8]) {
                put_through(self.callback.context as usize, self.callback.call, payload);
            }

            fn counts(&self) -> zext_channel_counts_t {
                // SAFETY: an all-zero counts struct is a value; the handle is live.
                unsafe {
                    let mut counts: zext_channel_counts_t = core::mem::zeroed();
                    counts.struct_size = size_of::<zext_channel_counts_t>();
                    assert_eq!(
                        zext_channel_reply_get_counts(
                            zext_channel_reply_loan(&self.handle),
                            &mut counts
                        ),
                        Z_OK
                    );
                    counts
                }
            }

            /// The answer of a receive that does not wait, and the payload it took.
            fn try_recv(&self) -> (ZResult, Option<Vec<u8>>) {
                // SAFETY: the handle is live and the out a local.
                unsafe {
                    let mut out: z_owned_reply_t = core::mem::zeroed();
                    let answer = zext_channel_reply_try_recv(
                        zext_channel_reply_loan(&self.handle),
                        &mut out,
                    );
                    (answer, take_payload(&mut out))
                }
            }

            fn drop_callback(&mut self) {
                // SAFETY: the closure is the one new_in wrote.
                unsafe { z_closure_reply_drop(z_closure_reply_move(&mut self.callback)) };
            }

            fn drop_handle(&mut self) {
                // SAFETY: the handle is the one new_in wrote.
                unsafe { zext_channel_reply_drop(zext_channel_reply_move(&mut self.handle)) };
            }

            fn held(&mut self) -> bool {
                // SAFETY: the storage a channel was placed in.
                unsafe { zext_channel_storage_held(self.storage.at()) }
            }
        }

        impl Drop for Channel {
            fn drop(&mut self) {
                self.drop_handle();
                self.drop_callback();
                assert!(!self.held(), "the storage is the program's again");
            }
        }

        /// Lend a reply to the callback of context and call, as the session's get does.
        fn put_through(
            context: usize,
            call: crate::get::z_closure_reply_callback_t,
            payload: &[u8],
        ) {
            let closure = CReplyClosure::uncounted(context as *mut c_void, call, None);
            reply_callback(closure, None).call(&Reply { payload });
        }

        /// The payload of a received reply, which is dropped; `None` for the null one.
        ///
        /// # Safety
        /// `out` is an owned reply.
        unsafe fn take_payload(out: &mut z_owned_reply_t) -> Option<Vec<u8>> {
            // SAFETY: the caller's.
            unsafe {
                if !crate::get::z_internal_reply_check(out) {
                    return None;
                }
                let payload = crate::bytes::bytes_ref(crate::pubsub::z_sample_payload(z_reply_ok(
                    z_reply_loan(out),
                )))
                .map(|bytes| bytes.as_slice().to_vec());
                z_reply_drop(z_reply_move(out));
                payload
            }
        }

        /// Replies are received in the order the callback put them, and an empty channel answers
        /// no data. Turned red by a receive that takes the newest, or one that loses a reply.
        #[test]
        fn replies_are_received_in_the_order_the_callback_put_them() {
            let channel = Channel::new(4, ZEXT_CHANNEL_FULL_REFUSE);
            for payload in [b"1", b"2", b"3"] {
                channel.put(payload);
            }
            for expected in [b"1", b"2", b"3"] {
                assert_eq!(channel.try_recv(), (Z_OK, Some(expected.to_vec())));
            }
            assert_eq!(channel.try_recv(), (Z_RES_CHANNEL_NODATA, None));
            let counts = channel.counts();
            assert_eq!((counts.taken, counts.held, counts.most_held), (3, 0, 3));
            assert_eq!(counts.capacity, 4);
            assert!(!counts.closed);
        }

        /// A full refusing channel refuses the newest and keeps what it holds. Turned red by a
        /// put that evicts, waits, or refuses unseen.
        #[test]
        fn a_full_refusing_channel_refuses_the_newest_and_counts_it() {
            let channel = Channel::new(2, ZEXT_CHANNEL_FULL_REFUSE);
            for payload in [b"1", b"2", b"3"] {
                channel.put(payload);
            }
            let counts = channel.counts();
            assert_eq!((counts.taken, counts.refused, counts.held), (2, 1, 2));
            assert_eq!(channel.try_recv(), (Z_OK, Some(b"1".to_vec())));
            assert_eq!(channel.try_recv(), (Z_OK, Some(b"2".to_vec())));
            assert_eq!(channel.try_recv(), (Z_RES_CHANNEL_NODATA, None));
        }

        /// A full ring drops its oldest for the newest. Turned red by a ring that refuses the
        /// newest, or drops unseen.
        #[test]
        fn a_full_ring_drops_the_oldest_and_counts_it() {
            let channel = Channel::new(2, ZEXT_CHANNEL_FULL_DROP_OLDEST);
            for payload in [b"1", b"2", b"3"] {
                channel.put(payload);
            }
            let counts = channel.counts();
            assert_eq!((counts.taken, counts.dropped, counts.held), (3, 1, 2));
            assert_eq!(channel.try_recv(), (Z_OK, Some(b"2".to_vec())));
            assert_eq!(channel.try_recv(), (Z_OK, Some(b"3".to_vec())));
        }

        /// After the callback's drop a receive takes what is held and then answers that the
        /// channel is closed. Turned red by a close that drops what is held, or answers no data.
        #[test]
        fn a_closed_channel_hands_what_it_holds_then_answers_disconnected() {
            let mut channel = Channel::new(2, ZEXT_CHANNEL_FULL_REFUSE);
            channel.put(b"kept");
            channel.drop_callback();
            assert!(channel.counts().closed);
            assert!(channel.held(), "the handle still holds the storage");
            assert_eq!(channel.try_recv(), (Z_OK, Some(b"kept".to_vec())));
            assert_eq!(channel.try_recv(), (Z_RES_CHANNEL_CLOSED, None));
        }

        /// A handle dropped first drops what is held, and the callback keeps nothing after: the
        /// storage stays held until the callback goes. Turned red by a callback that writes a
        /// place after the handle is gone, or a release before the callback's drop.
        #[test]
        fn a_handle_dropped_first_leaves_a_callback_that_keeps_nothing() {
            let mut channel = Channel::new(2, ZEXT_CHANNEL_FULL_REFUSE);
            channel.put(b"1");
            channel.drop_handle();
            assert!(channel.held(), "the callback still holds the storage");
            channel.put(b"2");
            // SAFETY: the storage a channel was placed in, still held by its callback.
            let len = unsafe {
                (*channel.storage.at().cast::<super::super::Placed>())
                    .state
                    .lock()
                    .len
            };
            assert_eq!(len, 0, "nothing is kept once the handle is gone");
            channel.drop_callback();
            assert!(!channel.held());
        }

        /// A reply handle passed to a door of another kind is refused. Turned red by a door that
        /// reads the channel as its own kind.
        #[test]
        fn a_channel_of_another_kind_is_refused() {
            let channel = Channel::new(1, ZEXT_CHANNEL_FULL_REFUSE);
            // SAFETY: the handle is live; the cast is the misuse under test.
            unsafe {
                let mut out: crate::pubsub::z_owned_sample_t = core::mem::zeroed();
                assert_eq!(
                    zext_channel_sample_try_recv(
                        zext_channel_reply_loan(&channel.handle).cast(),
                        &mut out
                    ),
                    Z_EINVAL
                );
            }
        }

        /// A reply whose copy finds no room leaves the channel as it was and is counted. Turned
        /// red by a refused copy put in a place, or lost unseen.
        #[cfg(wz_process_pools)]
        #[test]
        fn a_reply_with_no_room_for_its_copy_is_counted() {
            let channel = Channel::new(2, ZEXT_CHANNEL_FULL_REFUSE);
            let large = vec![0x5A; crate::process_pool::LARGEST_BLOCK];
            channel.put(&large);
            let counts = channel.counts();
            assert_eq!((counts.not_kept, counts.taken, counts.held), (1, 0, 0));
            assert_eq!(channel.try_recv(), (Z_RES_CHANNEL_NODATA, None));
        }

        /// The deadline a reading of the monotonic clock `ms` ahead.
        #[cfg(feature = "multi-thread")]
        fn deadline_in(ms: core::ffi::c_ulong) -> crate::platform::z_clock_t {
            // SAFETY: a live local.
            unsafe {
                let mut at = crate::platform::z_clock_now();
                crate::platform::z_clock_advance_ms(&mut at, ms);
                at
            }
        }

        /// The answer of a receive that waits until `deadline` (none: no bound), its payload and
        /// how long it took.
        #[cfg(feature = "multi-thread")]
        fn recv(
            channel: &Channel,
            deadline: Option<crate::platform::z_clock_t>,
        ) -> (ZResult, Option<Vec<u8>>, std::time::Duration) {
            let started = std::time::Instant::now();
            // SAFETY: the handle is live; the out and the deadline are locals.
            unsafe {
                let mut out: z_owned_reply_t = core::mem::zeroed();
                let answer = zext_channel_reply_recv(
                    zext_channel_reply_loan(&channel.handle),
                    &mut out,
                    deadline.as_ref().map_or(ptr::null(), ptr::from_ref),
                );
                (answer, take_payload(&mut out), started.elapsed())
            }
        }

        /// A receive on an empty channel answers no data at its deadline and not before; one with
        /// a reply held takes it even past its deadline. Turned red by a receive that answers at
        /// once, or that waits past its deadline.
        #[cfg(feature = "multi-thread")]
        #[test]
        fn a_receive_waits_until_its_deadline() {
            let channel = Channel::new(2, ZEXT_CHANNEL_FULL_REFUSE);
            let (answer, payload, took) = recv(&channel, Some(deadline_in(60)));
            assert_eq!((answer, payload), (Z_RES_CHANNEL_NODATA, None));
            assert!(
                took >= std::time::Duration::from_millis(59),
                "answered after {took:?}, before its deadline"
            );
            assert!(took < std::time::Duration::from_secs(5), "{took:?}");
            channel.put(b"held");
            let passed = deadline_in(0);
            let (answer, payload, _) = recv(&channel, Some(passed));
            assert_eq!((answer, payload), (Z_OK, Some(b"held".to_vec())));
        }

        /// A waiting receive takes the reply another thread puts while it waits. Turned red by a
        /// put that does not wake the waiter.
        #[cfg(feature = "multi-thread")]
        #[test]
        fn a_waiting_receive_takes_what_another_thread_puts() {
            let channel = Channel::new(2, ZEXT_CHANNEL_FULL_REFUSE);
            let (context, call) = (channel.callback.context as usize, channel.callback.call);
            let putter = std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(50));
                put_through(context, call, b"late");
            });
            let (answer, payload, took) = recv(&channel, Some(deadline_in(10_000)));
            putter.join().expect("the putting thread");
            assert_eq!((answer, payload), (Z_OK, Some(b"late".to_vec())));
            assert!(took >= std::time::Duration::from_millis(40), "{took:?}");
            assert!(took < std::time::Duration::from_secs(10), "{took:?}");
        }

        /// A receive with no deadline wakes at the close and answers it. Turned red by a close
        /// that wakes no waiter.
        #[cfg(feature = "multi-thread")]
        #[test]
        fn a_receive_with_no_deadline_wakes_at_the_close() {
            let mut channel = Channel::new(2, ZEXT_CHANNEL_FULL_REFUSE);
            // The closure is a raw pointer and two calls; it crosses to the closing thread as
            // its parts and is dropped there once, the test's copy left null.
            // SAFETY: an all-zero closure is the null one.
            let callback =
                core::mem::replace(&mut channel.callback, unsafe { core::mem::zeroed() });
            let (context, call, on_drop) =
                (callback.context as usize, callback.call, callback.drop);
            let closer = std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(50));
                let mut callback = z_owned_closure_reply_t {
                    context: context as *mut c_void,
                    call,
                    drop: on_drop,
                };
                // SAFETY: the closure new_in wrote, dropped once, here.
                unsafe { z_closure_reply_drop(z_closure_reply_move(&mut callback)) };
            });
            let (answer, payload, _) = recv(&channel, None);
            closer.join().expect("the closing thread");
            assert_eq!((answer, payload), (Z_RES_CHANNEL_CLOSED, None));
        }
    }
}
