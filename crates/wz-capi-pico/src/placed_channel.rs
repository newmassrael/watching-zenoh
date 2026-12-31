// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext_channel_*`: channels for samples, queries and replies laid out over memory the program
//! hands over, refusing what a full one cannot hold, with a receive that waits until a deadline
//! (`docs/design/zext-channels-in-program-memory.md`).
//!
//! A door wz has and zenoh-pico does not, so each is `zext_*`, declared in `zext.h`, behind the
//! `placed-channels` capability. zenoh-pico's own channels (`crate::handlers`) take their handler
//! cell, their counter block, their places and a cell per element from the heap; these take none:
//! the channel's state and its places lie in the program's storage, each place the handle of an
//! element kept by the copy `z_*_take_from_loaned` makes, which the cooperative engine takes from
//! its object pools. A place holds the handle alone: the rest of an owned element (a sample's
//! payload view) is read off what the handle names, so a receive lays the owned element out again
//! in the program's `z_owned_sample_t` and its siblings, and a place is one word on every target.
//!
//! # Who holds the storage
//!
//! The program's handle and the callback `new_in` writes each hold the storage until they are dropped,
//! under the channel's own lock, so no counter needs memory of its own. The one dropped last ends
//! the lock and the condition variable in place and then clears `held`, the last word the library
//! writes there: once `zext_channel_storage_held` answers false, the storage is the program's again.
//! A drop gives up its hold under the lock and touches nothing after unless it was the last, so the
//! last one never ends a lock another drop is still inside.

use core::alloc::Layout;
use core::ffi::c_void;
use core::mem::{align_of, offset_of, size_of, MaybeUninit};
use core::ptr::{self, addr_of_mut, NonNull};
use core::sync::atomic::{AtomicBool, Ordering};

use crate::lent::Lent;
use wz_platform::os::{condvar_in, mutex_in, Condvar, Mutex};

use crate::abi::{closure_make, element_copy_in, obj_drop, obj_null, KeepCopy, TypeFacts};
use crate::ffi::{guard_val, guarded};
use crate::result::{
    ZResult, Z_EINVAL, Z_ERR_NULL, Z_ERR_SYSTEM_OUT_OF_MEMORY, Z_OK, Z_RES_CHANNEL_CLOSED,
    Z_RES_CHANNEL_NODATA,
};
use crate::sized::{Out, SizedOut};
use crate::sized_in::{read_in, SizedIn};

/// What a channel with every place held does with the next element.
pub type zext_channel_full_t = u8;

/// The newest element is refused and the held ones kept: a fifo that never waits.
pub const ZEXT_CHANNEL_FULL_REFUSE: zext_channel_full_t = 0;

/// The oldest held element is dropped for the newest: a ring.
pub const ZEXT_CHANNEL_FULL_DROP_OLDEST: zext_channel_full_t = 1;

/// The capacity `zext_channel_options_default` writes: [`default_capacity`] of the default
/// element in an arena whose memory is taken whole.
const DEFAULT_CAPACITY: usize =
    default_capacity(DEFAULT_ELEMENT_BYTES, crate::process_pool::LEAST_ARENA_AREA);

/// The capacity of the default options for elements of `element` bytes where the payload arena's
/// blocks span `area` bytes: half the places whose reservation the arena admits at a channel's
/// `new_in` while it holds nothing else, rounded down. The other half is the program's: the
/// payloads, strings and slices it owns take their blocks from the same arena, so a channel the
/// program did not size leaves them room for as much again, and a channel of the default options
/// is made in every profile, the smallest among them. At least one, the least a channel holds: an
/// arena of no slot refuses it at `new_in`, as it refuses every channel.
const fn default_capacity(element: usize, area: usize) -> usize {
    match crate::bytes::Reservation::slots_within(element, area, usize::MAX) / 2 {
        0 => 1,
        slots => slots,
    }
}

/// The bytes of an element a channel whose options leave `element_bytes` 0 reserves for each: the
/// room of the arena's largest block, the largest message a session delivers and its key.
const DEFAULT_ELEMENT_BYTES: usize = crate::process_pool::LARGEST_BLOCK - crate::bytes::HEAD;

/// The alignment a channel lies on in the program's storage, which may start anywhere
/// ([`Lent::told`]).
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
    /// The payload bytes held at once; 0, no bound in bytes.
    pub max_bytes: usize,
    /// The most bytes one element's copy holds (its key, its payload, its attachment, its encoding's
    /// schema and its source's id), each of `capacity` slots of the channel's reservation holding
    /// one; 0, the largest element a session delivers.
    pub element_bytes: usize,
}

// The C header's layout, with no padding, on every target: a word of W bytes, 8 or 4.
const _: () = {
    use core::mem::{offset_of, size_of};
    const W: usize = size_of::<usize>();
    assert!(W == 8 || W == 4);
    assert!(offset_of!(zext_channel_options_t, capacity) == W);
    assert!(offset_of!(zext_channel_options_t, full) == 2 * W);
    assert!(offset_of!(zext_channel_options_t, reserved) == 2 * W + 1);
    assert!(offset_of!(zext_channel_options_t, max_bytes) == 2 * W + 8);
    assert!(offset_of!(zext_channel_options_t, element_bytes) == 3 * W + 8);
    assert!(size_of::<zext_channel_options_t>() == 4 * W + 8);
};

// SAFETY: `#[repr(C)]`, `struct_size` first, and all zero bytes a value (a capacity of 0, which a door
// refuses, the refusing policy, no bound in bytes and the largest element).
unsafe impl SizedIn for zext_channel_options_t {
    const BASE: usize = offset_of!(zext_channel_options_t, max_bytes);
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
    /// Elements refused for want of a free place, a free slot or room under `max_bytes`, or for a
    /// copy past `element_bytes`.
    pub refused: u64,
    /// Held elements dropped for a newer one.
    pub dropped: u64,
    /// Elements lost because their copy found no room.
    pub not_kept: u64,
    /// Whether the callback has been dropped.
    pub closed: bool,
    /// Zero.
    pub reserved: [u8; 7],
    /// Payload bytes held now.
    pub held_bytes: usize,
    /// The most payload bytes held at once.
    pub most_held_bytes: usize,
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
    assert!(offset_of!(zext_channel_counts_t, held_bytes) == 4 * W + 40);
    assert!(offset_of!(zext_channel_counts_t, most_held_bytes) == 5 * W + 40);
    assert!(size_of::<zext_channel_counts_t>() == 6 * W + 40);
};

// SAFETY: `#[repr(C)]` and `struct_size` first.
unsafe impl SizedOut for zext_channel_counts_t {
    const BASE: usize = offset_of!(zext_channel_counts_t, held_bytes);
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

    /// Lay out at `dst`, a nulled owned element of this kind, the owned element of the kept one
    /// `handle` names, as the copy that kept it wrote it.
    ///
    /// # Safety
    /// `dst` is a nulled owned element of this kind; `handle` a live kept element's, which `dst`
    /// owns from then on.
    unsafe fn lay(self, dst: *mut u8, handle: *mut c_void) {
        // SAFETY: the caller's.
        unsafe {
            match self {
                Self::Sample => crate::pubsub::lay_kept_sample(dst, handle),
                // A query's and a reply's owned cell is the handle alone.
                #[cfg(any(feature = "queryable", feature = "query"))]
                _ => dst.cast::<*mut c_void>().write(handle),
            }
        }
    }

    /// What the owned element's shared bodies read of its type.
    fn facts(self) -> TypeFacts {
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
            Self::Sample => <crate::pubsub::z_owned_sample_t>::KEEP_COPY,
            #[cfg(feature = "queryable")]
            Self::Query => <crate::query::z_owned_query_t>::KEEP_COPY,
            #[cfg(feature = "query")]
            Self::Reply => <crate::get::z_owned_reply_t>::KEEP_COPY,
        }
    }

    /// The payload bytes of a lent element: a sample's, a query's (an absent one is empty), a
    /// reply's sample's or its error's.
    ///
    /// # Safety
    /// `element` is an element of this kind, lent for the call.
    unsafe fn payload_bytes(self, element: *const c_void) -> usize {
        // SAFETY: the caller's.
        unsafe {
            let payload = match self {
                Self::Sample => crate::pubsub::z_sample_payload(element.cast()),
                #[cfg(feature = "queryable")]
                Self::Query => crate::query::z_query_payload(element.cast()),
                #[cfg(feature = "query")]
                Self::Reply => {
                    let reply = element.cast();
                    if crate::get::z_reply_is_ok(reply) {
                        crate::pubsub::z_sample_payload(crate::get::z_reply_ok(reply))
                    } else {
                        crate::get::z_reply_err_payload(crate::get::z_reply_err(reply))
                    }
                }
            };
            crate::bytes::z_bytes_len(payload)
        }
    }

    /// The payload bytes of the owned element at `owned`.
    ///
    /// # Safety
    /// `owned` is an owned element of this kind.
    unsafe fn held_bytes(self, owned: *const u8) -> usize {
        // SAFETY: the caller's; the loan is the element the owned one keeps.
        unsafe {
            let lent: *const c_void = match self {
                Self::Sample => crate::pubsub::z_sample_loan(owned.cast()).cast(),
                #[cfg(feature = "queryable")]
                Self::Query => crate::query::z_query_loan(owned.cast()).cast(),
                #[cfg(feature = "query")]
                Self::Reply => crate::get::z_reply_loan(owned.cast()).cast(),
            };
            self.payload_bytes(lent)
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

/// The bytes of one place: the handle of the element it holds.
const PLACE: usize = size_of::<*mut c_void>();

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
    /// The payload bytes of the elements held.
    held_bytes: usize,
    most_held_bytes: usize,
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
        held_bytes: 0,
        most_held_bytes: 0,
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
    /// The payload bytes held at once; 0, no bound.
    max_bytes: usize,
    /// The slots every element the channel keeps is laid in, one share of them; ended by
    /// [`release`].
    slots: crate::bytes::Reservation,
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

    /// Whether an element of `bytes` payload bytes is past the bound with nothing held.
    fn past_bound(&self, bytes: usize) -> bool {
        self.max_bytes != 0 && bytes > self.max_bytes
    }

    /// Whether an element of `bytes` payload bytes goes in beside what `state` holds: a free
    /// place, and room under the bound.
    fn fits(&self, state: &State, bytes: usize) -> bool {
        state.len < self.capacity
            && (self.max_bytes == 0
                || state
                    .held_bytes
                    .checked_add(bytes)
                    .is_some_and(|held| held <= self.max_bytes))
    }
}

/// The place `index` in the storage at `base`, which holds an element's handle.
///
/// # Safety
/// `base` is a channel's storage, of the bytes its shape takes, and `index` is under its capacity.
unsafe fn slot(base: *mut c_void, index: usize) -> *mut *mut c_void {
    // SAFETY: the caller's; the place lies inside the storage, whose bytes `shape` checked.
    unsafe {
        base.cast::<u8>()
            .add(SLOTS_AT.wrapping_add(index.wrapping_mul(PLACE)))
            .cast()
    }
}

/// The element held at place `index` moved out, laid out as an owned element of `kind` at `out`,
/// and its payload bytes; the place is free after.
///
/// Out of line: the receive, the eviction of a full ring and every door over them share it.
///
/// # Safety
/// As [`slot`], the place holding an element of `kind`; `out` is a writable owned element of
/// `kind`, nulled before.
#[inline(never)]
unsafe fn move_out(base: *mut c_void, index: usize, out: *mut u8, kind: Kind) -> usize {
    // SAFETY: the caller's.
    unsafe {
        let handle = slot(base, index).replace(ptr::null_mut());
        kind.lay(out, handle);
        kind.held_bytes(out)
    }
}

/// The capacity, the policy and the bytes the options give a channel of `kind`.
struct Shape {
    capacity: usize,
    full: Full,
    max_bytes: usize,
    /// The bytes each slot of the reservation holds.
    element_bytes: usize,
    /// What the channel takes of its storage.
    layout: Layout,
}

/// The shape `options` states: the options' refusals (`crate::sized_in`),
/// `ZEXT_ERR_UNSUPPORTED` for a reserved byte set, `Z_EINVAL` for a capacity of 0 or a policy this library does not have, `_Z_ERR_SYSTEM_OUT_OF_MEMORY` for bytes past
/// what an object may take.
///
/// # Safety
/// `options` is null or a sized options struct the program wrote.
unsafe fn shape(options: *const zext_channel_options_t) -> Result<Shape, ZResult> {
    // SAFETY: the caller's.
    let options = unsafe { read_in(options)? };
    if options.reserved != [0; 7] {
        return Err(crate::result::ZEXT_ERR_UNSUPPORTED);
    }
    let full = Full::of_tag(options.full).ok_or(Z_EINVAL)?;
    if options.capacity == 0 {
        return Err(Z_EINVAL);
    }
    let layout = options
        .capacity
        .checked_mul(PLACE)
        .and_then(|places| places.checked_add(SLOTS_AT))
        .and_then(|bytes| Layout::from_size_align(bytes, STORAGE_ALIGN).ok())
        .ok_or(Z_ERR_SYSTEM_OUT_OF_MEMORY)?;
    let element_bytes = match options.element_bytes {
        0 => DEFAULT_ELEMENT_BYTES,
        bytes => bytes,
    };
    Ok(Shape {
        capacity: options.capacity,
        full,
        max_bytes: options.max_bytes,
        element_bytes,
        layout,
    })
}

/// The body of every `zext_channel_*_storage_size` door; a place is one handle of any kind, so
/// every kind answers the same bytes.
///
/// # Safety
/// As [`shape`]; `out` is null or writable.
#[inline(never)]
unsafe fn storage_size(options: *const zext_channel_options_t, out: *mut usize) -> ZResult {
    if out.is_null() {
        return Z_ERR_NULL;
    }
    // SAFETY: the caller's.
    unsafe {
        out.write(0);
        match shape(options) {
            Ok(shape) => {
                out.write(Lent::told(shape.layout));
                Z_OK
            }
            Err(code) => code,
        }
    }
}

/// The body of every `zext_channel_*_new_in` door: the channel's reservation taken from the arena,
/// `capacity` slots of `element_bytes` (`crate::bytes::Reservation`), the channel laid out over
/// the storage, the callback written as a closure of the kind that puts into it, and the handle.
/// `Z_EINVAL` for storage short of the channel, `_Z_ERR_SYSTEM_OUT_OF_MEMORY` when the arena has no
/// room for the reservation. A refusal takes
/// nothing, writes nothing at `storage` and leaves the callback and the handle null.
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
        if callback.is_null() || channel.is_null() {
            return Z_ERR_NULL;
        }
        let Some(lent) = Lent::new(storage, len) else {
            return Z_ERR_NULL;
        };
        let shape = match shape(options) {
            Ok(shape) => shape,
            Err(code) => return code,
        };
        let Some(storage) = lent.lay(shape.layout) else {
            return crate::ffi::short_storage(Lent::told(shape.layout), len);
        };
        let Some(slots) = crate::bytes::Reservation::reserve(shape.capacity, shape.element_bytes)
        else {
            return Z_ERR_SYSTEM_OUT_OF_MEMORY;
        };
        let at = storage.cast::<Placed>().as_ptr();
        let storage = storage.cast::<c_void>().as_ptr();
        addr_of_mut!((*at).held).write(AtomicBool::new(true));
        addr_of_mut!((*at).kind).write(kind.tag());
        addr_of_mut!((*at).full).write(shape.full.tag());
        addr_of_mut!((*at).capacity).write(shape.capacity);
        addr_of_mut!((*at).max_bytes).write(shape.max_bytes);
        addr_of_mut!((*at).slots).write(slots);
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

/// The callback's call: keep a copy of the lent element, laid in a slot of the channel's
/// reservation, in the next free place.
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
    // SAFETY: the element is the caller's, of the channel's kind.
    let bytes = unsafe { kind.payload_bytes(element) };
    {
        let mut state = placed.state.lock();
        if !state.taking || state.closed {
            return;
        }
        if placed.past_bound(bytes) || (full == Full::Refuse && !placed.fits(&state, bytes)) {
            state.refused = state.refused.saturating_add(1);
            return;
        }
    }
    // A slot for the copy: every slot is in use while the elements queued and the ones the program
    // holds fill them, and a ring drops its oldest, one at a time, until one is free.
    let mut claim = loop {
        if let Some(claim) = placed.slots.claim() {
            break claim;
        }
        let mut evicted = Spare::new();
        {
            let mut state = placed.state.lock();
            if !state.taking || state.closed {
                return;
            }
            if full == Full::Refuse || state.len == 0 {
                state.refused = state.refused.saturating_add(1);
                return;
            }
            // SAFETY: the head is a held place of the storage, and the spare, nulled, takes the
            // one element it holds.
            unsafe { evict_oldest(base, placed, &mut state, evicted.at(), kind) };
        }
        // SAFETY: the evicted element was moved out of its place here and is held by nothing else;
        // its drop gives its slot back.
        unsafe { obj_drop(evicted.at(), kind.facts()) };
    };
    // The copy is made with the lock let go: a receive is not held up by it.
    let mut copy = Spare::new();
    // SAFETY: the spare holds an element of any kind, aligned for it; `element` is the caller's.
    let copied =
        unsafe { element_copy_in(copy.at(), element, kind.facts(), kind.keep(), &mut claim) };
    if copied != Z_OK {
        let mut state = placed.state.lock();
        if claim.past() {
            state.refused = state.refused.saturating_add(1);
        } else {
            state.not_kept = state.not_kept.saturating_add(1);
        }
        return;
    }
    // A copy that took no slot (one more owner of an element kept already) gives the claim back.
    drop(claim);
    // A ring drops its oldest, one at a time with the lock let go for each drop, until the newest
    // fits: under a byte bound one newcomer may take the room of several.
    loop {
        let mut evicted = Spare::new();
        let step = {
            let mut state = placed.state.lock();
            if !state.taking || state.closed {
                Step::Lost
            } else if placed.fits(&state, bytes) {
                let tail = placed.place_after(state.head, state.len);
                // SAFETY: the tail is a free place of the storage; it takes the copy's handle, the
                // one owner of the copy from then on.
                unsafe { slot(base, tail).write(copy.at().cast::<*mut c_void>().read()) };
                state.len = state.len.saturating_add(1);
                state.taken = state.taken.saturating_add(1);
                state.most_held = state.most_held.max(state.len);
                state.held_bytes = state.held_bytes.saturating_add(bytes);
                state.most_held_bytes = state.most_held_bytes.max(state.held_bytes);
                Step::Kept
            } else if full == Full::Refuse || state.len == 0 {
                state.refused = state.refused.saturating_add(1);
                Step::Lost
            } else {
                // SAFETY: the head is a held place of the storage, and the spare, nulled, takes the
                // one element it holds.
                unsafe { evict_oldest(base, placed, &mut state, evicted.at(), kind) };
                Step::Evicted
            }
        };
        // Past the lock: the callback still holds the storage, so the channel stands for the wake.
        match step {
            Step::Kept => {
                placed.not_empty.notify_one();
                return;
            }
            Step::Lost => {
                // SAFETY: the copy was made here and went into no place.
                unsafe { obj_drop(copy.at(), kind.facts()) };
                return;
            }
            // SAFETY: the evicted element was moved out of its place here and is held by nothing
            // else.
            Step::Evicted => unsafe { obj_drop(evicted.at(), kind.facts()) },
        }
    }
}

/// Move the oldest held element out into `out` and count it dropped for a newer one.
///
/// # Safety
/// `state` is the guarded state of the channel at `base`, holding at least one element; `out` is
/// a writable owned element of `kind`.
unsafe fn evict_oldest(
    base: *mut c_void,
    placed: &Placed,
    state: &mut State,
    out: *mut u8,
    kind: Kind,
) {
    // SAFETY: the caller's.
    unsafe {
        obj_null(out, kind.facts());
        let bytes = move_out(base, state.head, out, kind);
        state.held_bytes = state.held_bytes.saturating_sub(bytes);
    }
    state.head = placed.place_after(state.head, 1);
    state.len = state.len.saturating_sub(1);
    state.dropped = state.dropped.saturating_add(1);
}

/// What one turn of a put under the channel's lock did with the copy.
enum Step {
    /// The copy went into a place.
    Kept,
    /// The copy went into none: the channel no longer takes, or refused it.
    Lost,
    /// The oldest was moved out for it, and the put turns again.
    Evicted,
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

/// The release of a live channel handle, given its block, which the rule's one drop body runs.
///
/// # Safety
/// `block` is a live owned handle the program drops.
unsafe fn release_handle(block: *mut u8) -> ZResult {
    // SAFETY: the caller's; the handle is the block's one word.
    unsafe { handle_drop(block.cast()) };
    Z_OK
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
        state.held_bytes = 0;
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
    for step in 0..len {
        let mut held = Spare::new();
        // SAFETY: the caller's; the spare takes the place's handle alone, all a drop reads of an
        // owned element before it lets go of what the handle names, once.
        unsafe {
            let handle = slot(base, placed.place_after(head, step)).replace(ptr::null_mut());
            held.at().cast::<*mut c_void>().write(handle);
            obj_drop(held.at(), kind.facts());
        }
    }
}

/// Give the storage back: what is still held is dropped, the channel's share of its reservation is
/// let go (its span goes back to the arena once the elements the program holds are dropped), the
/// lock and the condition variable end in place, and `held` is cleared, after which the library
/// touches nothing there.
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
                    state.held_bytes = 0;
                    held
                };
                drop_held(base, placed, head, len, kind);
            }
        }
        ptr::drop_in_place(addr_of_mut!((*at).slots));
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
        // SAFETY: the head is a held place; `out` is the caller's, nulled before.
        let bytes = unsafe { move_out(base, state.head, out, kind) };
        state.held_bytes = state.held_bytes.saturating_sub(bytes);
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
                held_bytes: state.held_bytes,
                most_held_bytes: state.most_held_bytes,
            }
        };
        target.put(&value);
        Z_OK
    }
}

/// The defaults [`zext_channel_options_default`] writes.
const CHANNEL_DEFAULTS: crate::option_defaults::Defaults = crate::option_defaults::defaults!(
    sized zext_channel_options_t,
    &[
        crate::option_defaults::preset!(zext_channel_options_t, capacity: usize = DEFAULT_CAPACITY),
        crate::option_defaults::preset!(zext_channel_options_t, full: zext_channel_full_t = ZEXT_CHANNEL_FULL_REFUSE),
    ]
);

/// The defaults of a channel's options: the places of the largest blocks the build's arena admits
/// (`DEFAULT_CAPACITY`), refusing when full, no bound in bytes.
///
/// # Safety
/// `options` is null or a sized options struct the program wrote (`crate::sized_options`).
#[no_mangle]
pub unsafe extern "C" fn zext_channel_options_default(options: *mut zext_channel_options_t) {
    // SAFETY: the caller's.
    guard_val(|| unsafe {
        crate::option_defaults::write_defaults(options.cast(), CHANNEL_DEFAULTS)
    });
}

/// Whether a channel placed in `storage` is still held by its handle or its callback; false for a
/// null `storage`. Meaningful only for storage a channel was placed in.
///
/// # Safety
/// `storage` is null or storage a channel was placed in.
#[no_mangle]
pub unsafe extern "C" fn zext_channel_storage_held(storage: *const c_void) -> bool {
    guard_val(|| {
        let placed = Lent::on(STORAGE_ALIGN, storage.cast_mut());
        // SAFETY: the caller's: `held` is the first byte of a placed channel, which `new_in` laid
        // at this address of the storage.
        placed.is_some_and(|at| unsafe { at.cast::<AtomicBool>().as_ref() }.load(Ordering::Acquire))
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
            guarded(|| unsafe { storage_size(options, out) })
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

        crate::abi::impl_type_facts!($Owned, block release_handle);

        /// Drop the handle: the elements held are dropped and the callback keeps nothing after.
        /// Idempotent.
        ///
        /// # Safety
        /// `channel` is null or a moved channel.
        #[no_mangle]
        pub unsafe extern "C" fn $drop(channel: *mut $Moved) {
            crate::abi::owned_row!(drop $Owned, $drop);
            // SAFETY: the caller's.
            unsafe { crate::abi::obj_drop(channel.cast(), <$Owned>::facts()) };
        }

        /// Write the null state.
        ///
        /// # Safety
        /// `channel` is null or writable.
        #[no_mangle]
        pub unsafe extern "C" fn $null(channel: *mut $Owned) {
            $crate::abi::owned_row!(null $Owned, $null);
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
            $crate::abi::owned_row!(check $Owned, $check);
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

    /// The bytes of an element the tests' channels reserve: more than any element here holds, and
    /// few enough that the channels of the tests running beside each other fit the arena together.
    const TEST_ELEMENT_BYTES: usize = 256;

    fn options(capacity: usize, full: zext_channel_full_t) -> zext_channel_options_t {
        sized(capacity, full, TEST_ELEMENT_BYTES)
    }

    fn sized(
        capacity: usize,
        full: zext_channel_full_t,
        element_bytes: usize,
    ) -> zext_channel_options_t {
        zext_channel_options_t {
            reserved: [0; 7],
            struct_size: size_of::<zext_channel_options_t>(),
            capacity,
            full,
            max_bytes: 0,
            element_bytes,
        }
    }

    /// The bytes `slots` slots of `bytes` take from the arena, as the design states them: the
    /// span's head and its counts and free bits in whole granules, and each slot its head, its
    /// bytes in whole granules and a granule for the span's address.
    fn reserved_bytes(slots: usize, bytes: usize) -> usize {
        let granule = |n: usize| n.next_multiple_of(16);
        let word = size_of::<usize>();
        crate::bytes::HEAD
            + granule((2 + slots.div_ceil(usize::BITS as usize)) * word)
            + slots * (crate::bytes::HEAD + granule(bytes) + 16)
    }

    fn bounded(
        capacity: usize,
        full: zext_channel_full_t,
        max_bytes: usize,
    ) -> zext_channel_options_t {
        zext_channel_options_t {
            max_bytes,
            ..options(capacity, full)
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
        let defaults = sized(DEFAULT_CAPACITY, ZEXT_CHANNEL_FULL_REFUSE, 0);
        crate::sized_options::the_default_writes_no_further_than_its_size(
            CHANNEL_DEFAULTS,
            &defaults,
            |a, b| {
                a.struct_size == b.struct_size
                    && a.capacity == b.capacity
                    && a.full == b.full
                    && a.max_bytes == b.max_bytes
                    && a.element_bytes == b.element_bytes
            },
            // SAFETY: the helper hands a sized struct of its own, or null.
            |at| unsafe { zext_channel_options_default(at) },
        );
    }

    /// The default capacity is half the places the arena admits, rounded down, and one where it
    /// admits fewer than two. Turned red by a default that takes every place, or none
    /// (`default_capacity`).
    #[test]
    fn the_default_capacity_is_half_the_arenas_places() {
        // Four elements' bytes hold three slots, each a head and a granule past its element.
        let element = DEFAULT_ELEMENT_BYTES;
        let three = 4 * element;
        assert_eq!(default_capacity(element, three), 1, "half of three");
        assert_eq!(
            default_capacity(element, 2 * three),
            3,
            "half of six or seven"
        );
        assert_eq!(default_capacity(element, 0), 1);
        assert_eq!(default_capacity(element, element), 1);
        let admitted = crate::bytes::Reservation::slots_within(
            element,
            crate::process_pool::LEAST_ARENA_AREA,
            usize::MAX,
        );
        assert_eq!(DEFAULT_CAPACITY, (admitted / 2).max(1));
    }

    /// The area the build states for its arena is the area an arena laid over its bytes has.
    /// Turned red by an area that keeps the allocator's control among the blocks
    /// (`process_pool::area_of`).
    #[test]
    fn the_builds_arena_area_is_the_area_its_arena_lays() {
        use crate::bytes::block_tests::blocks_of_an_arena;

        blocks_of_an_arena(crate::process_pool::least_arena_bytes(), |room| {
            assert_eq!(
                room + crate::bytes::HEAD,
                crate::process_pool::LEAST_ARENA_AREA
            );
        });
    }

    /// The default capacity of each named profile, from the arena bytes and the default element
    /// its file states (`configs/profiles/`): half of 31 places of 4,352 bytes at the limits'
    /// defaults, and the profiles of 300,000-byte messages half of 20 places of 300,256. Turned red by a default that is not half the places
    /// (`default_capacity`), or an arena laid other than `process_pool::area_of` lays it.
    #[test]
    fn each_named_profile_has_its_default_capacity() {
        let area = crate::process_pool::area_of;
        let places = |element, bytes| {
            crate::bytes::Reservation::slots_within(element, area(bytes), usize::MAX)
        };
        assert_eq!(places(4352, 137_024), 31);
        assert_eq!(places(300_256, 6_055_104), 20);
        assert_eq!(
            default_capacity(4352, area(137_024)),
            15,
            "the limits' defaults"
        );
        assert_eq!(
            default_capacity(300_256, area(6_055_104)),
            10,
            "host-peer-all"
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

    /// The storage size is the state and one owned element a place, wherever the storage starts, and
    /// a shape no channel has is refused with 0 written. Turned red by a size that leaves out the
    /// state or what its alignment may skip, or a capacity of 0 or an unknown policy taken.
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
                SLOTS_AT + 4 * size_of::<*mut c_void>() + (STORAGE_ALIGN - 1)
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
            let cases: [(*mut c_void, usize, ZResult); 2] = [
                (base, need - 1, Z_EINVAL),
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

    /// A channel lies in as many bytes as the size call says wherever they start, held there until
    /// its handle and its callback are dropped, and in one fewer from nowhere, nothing written of
    /// the storage. Turned red by a storage refused for its address, or by a hold looked for
    /// anywhere but where the channel lies.
    #[test]
    fn a_channel_lies_in_the_storage_it_was_told_wherever_it_starts() {
        use crate::short_storage::lies_in_what_it_was_told;

        unsafe extern "C" fn of_two(out: *mut usize) -> ZResult {
            // SAFETY: the caller's.
            unsafe { zext_channel_sample_storage_size(&options(2, ZEXT_CHANNEL_FULL_REFUSE), out) }
        }
        let mut placed = 0;
        let lay = |at: *mut c_void, len: usize| {
            // SAFETY: every pointer is a live local or the storage, writable for `len` bytes, which
            // outlives the channel.
            unsafe {
                let mut callback: crate::pubsub::z_owned_closure_sample_t = core::mem::zeroed();
                let mut handle = null_sample_handle();
                let shape = options(2, ZEXT_CHANNEL_FULL_REFUSE);
                let code = zext_channel_sample_new_in(&mut callback, &mut handle, at, len, &shape);
                if code == Z_OK {
                    placed += 1;
                    assert!(zext_channel_storage_held(at));
                    zext_channel_sample_drop(zext_channel_sample_move(&mut handle));
                    assert!(zext_channel_storage_held(at), "the callback holds it");
                    crate::pubsub::z_closure_sample_drop(crate::pubsub::z_closure_sample_move(
                        &mut callback,
                    ));
                    assert!(!zext_channel_storage_held(at));
                }
                code
            }
        };
        // SAFETY: `lay` dropped both holders of the channel it placed.
        unsafe { lies_in_what_it_was_told(of_two, lay) };
        assert_ne!(placed, 0, "CONTROL: a channel was placed");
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
        let held = wz_session_core::sink::SampleRef::new(
            "demo/placed",
            b"sample",
            wz_session_core::sample::SampleKind::Put,
            wz_session_core::reliability::Reliability::Reliable,
        );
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
            deliver(&held);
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

    /// A sample channel bounds the payload bytes of the samples it holds: the second sample of
    /// a bound one sample fills is refused. Turned red by a sample's bytes read as none
    /// (`Kind::payload_bytes`).
    #[test]
    fn a_sample_channel_bounds_the_payload_bytes_it_holds() {
        let held = wz_session_core::sink::SampleRef::new(
            "demo/placed",
            b"sample",
            wz_session_core::sample::SampleKind::Put,
            wz_session_core::reliability::Reliability::Reliable,
        );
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
                    &bounded(4, ZEXT_CHANNEL_FULL_REFUSE, 6)
                ),
                Z_OK
            );
            let mut deliver = crate::pubsub::make_subscriber_callback(std::sync::Arc::new(
                crate::pubsub::CClosure::uncounted(callback.context, callback.call, None),
            ));
            deliver(&held);
            deliver(&held);
            let mut counts: zext_channel_counts_t = core::mem::zeroed();
            counts.struct_size = size_of::<zext_channel_counts_t>();
            assert_eq!(
                zext_channel_sample_get_counts(zext_channel_sample_loan(&handle), &mut counts),
                Z_OK
            );
            assert_eq!((counts.taken, counts.refused, counts.held), (1, 1, 1));
            assert_eq!((counts.held_bytes, counts.most_held_bytes), (6, 6));
            zext_channel_sample_drop(zext_channel_sample_move(&mut handle));
            crate::pubsub::z_closure_sample_drop(crate::pubsub::z_closure_sample_move(
                &mut callback,
            ));
        }
    }

    /// What a lent sample's tap sees and where it hands the sample on: the channel's callback.
    struct Tap {
        context: *mut c_void,
        call: crate::pubsub::z_closure_sample_callback_t,
        lent: core::cell::Cell<*const u8>,
    }

    /// The address of a lent sample's payload bytes.
    ///
    /// # Safety
    /// `sample` is a sample lent for the call.
    unsafe fn payload_at(sample: *const crate::pubsub::z_loaned_sample_t) -> *const u8 {
        // SAFETY: the caller's.
        unsafe { crate::bytes::bytes_ref(crate::pubsub::z_sample_payload(sample)) }
            .map_or(ptr::null(), |bytes| bytes.as_slice().as_ptr())
    }

    /// Record where the lent sample's payload lies, then hand it to the channel's callback.
    ///
    /// # Safety
    /// `context` is a live [`Tap`]; `sample` is lent for the call.
    unsafe extern "C" fn tap(
        sample: *const crate::pubsub::z_loaned_sample_t,
        context: *mut c_void,
    ) {
        // SAFETY: the caller's.
        unsafe {
            let tap = &*context.cast::<Tap>();
            tap.lent.set(payload_at(sample));
            if let Some(call) = tap.call {
                call(sample, tap.context);
            }
        }
    }

    /// Between the sample its callback is lent and the program's worker, a channel copies the
    /// payload once, at the put, and a receive copies none: the held payload lies elsewhere than
    /// the lent one, and the received one where the place held it. Turned red by a receive that
    /// copies the payload again, or a put that keeps a view of the bytes it was lent.
    #[test]
    fn a_sample_channel_copies_the_payload_once_between_the_wire_and_the_worker() {
        let held = wz_session_core::sink::SampleRef::new(
            "demo/placed",
            b"sample",
            wz_session_core::sample::SampleKind::Put,
            wz_session_core::reliability::Reliability::Reliable,
        );
        let mut storage = Storage::boxed();
        let base = storage.at();
        // SAFETY: every pointer is a live local or the boxed storage, which outlives the channel;
        // the tap outlives the delivery it is handed to.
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
            let mut seen = Tap {
                context: callback.context,
                call: callback.call,
                lent: core::cell::Cell::new(ptr::null()),
            };
            let mut deliver = crate::pubsub::make_subscriber_callback(std::sync::Arc::new(
                crate::pubsub::CClosure::uncounted(
                    ptr::from_mut(&mut seen).cast(),
                    Some(tap),
                    None,
                ),
            ));
            deliver(&held);
            let lent = seen.lent.get();
            assert!(!lent.is_null(), "CONTROL: the tap saw the lent sample");
            let placed = &*base.cast::<Placed>();
            let in_place = {
                let state = placed.state.lock();
                assert_eq!(state.len, 1, "CONTROL: the sample is held");
                // A view of the place's element, laid out as a receive lays it, never dropped: the
                // place still owns it.
                let mut view: crate::pubsub::z_owned_sample_t = core::mem::zeroed();
                crate::pubsub::lay_kept_sample(
                    ptr::from_mut(&mut view).cast(),
                    slot(base, state.head).read(),
                );
                payload_at(crate::pubsub::z_sample_loan(&view))
            };
            let mut out: crate::pubsub::z_owned_sample_t = core::mem::zeroed();
            assert_eq!(
                zext_channel_sample_try_recv(zext_channel_sample_loan(&handle), &mut out),
                Z_OK
            );
            let received = payload_at(crate::pubsub::z_sample_loan(&out));
            let copies = usize::from(in_place != lent) + usize::from(received != in_place);
            assert_eq!(
                copies, 1,
                "copies of the payload from the callback to the worker"
            );
            assert_ne!(in_place, lent, "the one copy is the put's");
            let payload = crate::bytes::bytes_ref(crate::pubsub::z_sample_payload(
                crate::pubsub::z_sample_loan(&out),
            ))
            .expect("a payload")
            .as_slice()
            .to_vec();
            assert_eq!(payload, b"sample");
            crate::pubsub::z_sample_drop(crate::pubsub::z_sample_move(&mut out));
            zext_channel_sample_drop(zext_channel_sample_move(&mut handle));
            crate::pubsub::z_closure_sample_drop(crate::pubsub::z_closure_sample_move(
                &mut callback,
            ));
        }
    }

    /// Options a program sized before `max_bytes` are read with no bound in bytes, and counts
    /// written into a struct sized before the byte counts stop at them. Turned red by a base of
    /// either struct that takes in the byte members.
    #[test]
    fn a_program_sized_before_the_byte_members_reads_and_is_read_as_before() {
        assert_eq!(
            <zext_channel_options_t as SizedIn>::BASE,
            offset_of!(zext_channel_options_t, max_bytes)
        );
        assert_eq!(
            <zext_channel_counts_t as SizedOut>::BASE,
            offset_of!(zext_channel_counts_t, held_bytes)
        );
        let held = wz_session_core::sink::SampleRef::new(
            "demo/placed",
            b"sample",
            wz_session_core::sample::SampleKind::Put,
            wz_session_core::reliability::Reliability::Reliable,
        );
        let mut storage = Storage::boxed();
        // A bound of one byte the program's size leaves out.
        let mut shape = bounded(1, ZEXT_CHANNEL_FULL_REFUSE, 1);
        shape.struct_size = offset_of!(zext_channel_options_t, max_bytes);
        // SAFETY: every pointer is a live local or the boxed storage, which outlives the channel;
        // the counts struct is this build's, read by its declared size alone.
        unsafe {
            let mut callback: crate::pubsub::z_owned_closure_sample_t = core::mem::zeroed();
            let mut handle = null_sample_handle();
            assert_eq!(
                zext_channel_sample_new_in(&mut callback, &mut handle, storage.at(), 4096, &shape),
                Z_OK
            );
            let mut deliver = crate::pubsub::make_subscriber_callback(std::sync::Arc::new(
                crate::pubsub::CClosure::uncounted(callback.context, callback.call, None),
            ));
            deliver(&held);
            let mut counts: zext_channel_counts_t = core::mem::zeroed();
            counts.struct_size = offset_of!(zext_channel_counts_t, held_bytes);
            counts.held_bytes = usize::MAX;
            assert_eq!(
                zext_channel_sample_get_counts(zext_channel_sample_loan(&handle), &mut counts),
                Z_OK
            );
            assert_eq!(
                counts.struct_size,
                offset_of!(zext_channel_counts_t, held_bytes)
            );
            assert_eq!((counts.capacity, counts.taken, counts.refused), (1, 1, 0));
            assert_eq!(
                counts.held_bytes,
                usize::MAX,
                "nothing written past its size"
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
        use wz_session_core::reply_sink::{ReplyKind, ReplyRef};

        /// A reply channel placed in its own storage, with the callback the session would hold.
        struct Channel {
            /// The storage, held by its place: a box moved into the value would end the
            /// pointer the channel was placed at.
            storage: *mut Storage,
            callback: z_owned_closure_reply_t,
            handle: zext_owned_channel_reply_t,
        }

        impl Channel {
            fn new(capacity: usize, full: zext_channel_full_t) -> Self {
                Self::bounded(capacity, full, 0)
            }

            fn bounded(capacity: usize, full: zext_channel_full_t, max_bytes: usize) -> Self {
                Self::of(&bounded(capacity, full, max_bytes)).expect("a channel")
            }

            /// A channel of `options`, or the code its `new_in` answered, the storage then left
            /// as it was.
            fn of(options: &zext_channel_options_t) -> Result<Self, ZResult> {
                let storage = Box::into_raw(Storage::boxed());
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
                        storage.cast(),
                        4096,
                        options,
                    )
                };
                if placed != Z_OK {
                    // SAFETY: the storage boxed above, read and let go of once.
                    let storage = unsafe { Box::from_raw(storage) };
                    assert!(
                        storage.0.iter().all(|byte| *byte == 0xA5),
                        "a refused new_in writes nothing at the storage"
                    );
                    assert!(callback.call.is_none() && handle.channel.is_null());
                    return Err(placed);
                }
                Ok(Self {
                    storage,
                    callback,
                    handle,
                })
            }

            /// What the session does with a reply: lend it to the callback.
            fn put(&self, payload: &[u8]) {
                self.put_as(ReplyKind::Put, payload);
            }

            /// Lend the callback a reply of `kind`.
            fn put_as(&self, kind: ReplyKind, payload: &[u8]) {
                put_through_as(self.callback.context, self.callback.call, kind, payload);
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

            /// The oldest reply, moved out and kept by the caller, which holds its slot until it
            /// drops it ([`drop_reply`]).
            fn recv_held(&self) -> z_owned_reply_t {
                // SAFETY: the handle is live and the out a local.
                unsafe {
                    let mut out: z_owned_reply_t = core::mem::zeroed();
                    let answer = zext_channel_reply_try_recv(
                        zext_channel_reply_loan(&self.handle),
                        &mut out,
                    );
                    assert_eq!(answer, Z_OK);
                    out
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
                unsafe { zext_channel_storage_held(self.storage.cast()) }
            }
        }

        impl Drop for Channel {
            fn drop(&mut self) {
                self.drop_handle();
                self.drop_callback();
                assert!(!self.held(), "the storage is the program's again");
                // SAFETY: the storage boxed at the make, let go of once, by its last reader.
                drop(unsafe { Box::from_raw(self.storage) });
            }
        }

        /// Lend a reply of `kind` to the callback of context and call, as the session's get does.
        fn put_through_as(
            context: *mut c_void,
            call: crate::get::z_closure_reply_callback_t,
            kind: ReplyKind,
            payload: &[u8],
        ) {
            let closure = CReplyClosure::uncounted(context, call, None);
            wz_session_core::callbacks::GetCallback::hand(
                &reply_callback(closure, None),
                &ReplyRef::new(1, "demo/placed", kind, payload),
                true,
            );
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

        /// A channel bounded in bytes refuses the reply whose payload would take what it holds past
        /// the bound, keeps what it holds, and takes one again once a receive gave bytes back,
        /// up to the bound exactly. Turned red by a fit that reads the places alone
        /// (`Placed::fits`), or a receive that leaves its bytes counted (`take_held`).
        #[test]
        fn a_byte_bound_refuses_the_reply_that_would_pass_it() {
            let channel = Channel::bounded(8, ZEXT_CHANNEL_FULL_REFUSE, 10);
            for payload in [b"aaaa", b"bbbb", b"cccc"] {
                channel.put(payload);
            }
            let counts = channel.counts();
            assert_eq!((counts.taken, counts.refused, counts.held), (2, 1, 2));
            assert_eq!((counts.held_bytes, counts.most_held_bytes), (8, 8));
            assert_eq!(channel.try_recv(), (Z_OK, Some(b"aaaa".to_vec())));
            assert_eq!(
                channel.counts().held_bytes,
                4,
                "a receive gives its bytes back"
            );
            channel.put(b"dddddd");
            let counts = channel.counts();
            assert_eq!((counts.taken, counts.refused), (3, 1));
            assert_eq!((counts.held_bytes, counts.most_held_bytes), (10, 10));
            assert_eq!(channel.try_recv(), (Z_OK, Some(b"bbbb".to_vec())));
            assert_eq!(channel.try_recv(), (Z_OK, Some(b"dddddd".to_vec())));
            assert_eq!(channel.counts().held_bytes, 0);
        }

        /// A ring bounded in bytes drops its oldest, as many as it takes, until the newest fits
        /// under the bound. Turned red by a put that drops one and then refuses or overruns
        /// (`Step::Evicted` not turned again), or a drop that leaves its bytes counted.
        #[test]
        fn a_byte_bounded_ring_drops_the_oldest_until_the_newest_fits() {
            let channel = Channel::bounded(8, ZEXT_CHANNEL_FULL_DROP_OLDEST, 10);
            for payload in [b"111", b"222", b"333"] {
                channel.put(payload);
            }
            assert_eq!(channel.counts().held_bytes, 9, "CONTROL: three held");
            channel.put(b"4444444");
            let counts = channel.counts();
            assert_eq!(
                (counts.taken, counts.dropped, counts.refused, counts.held),
                (4, 2, 0, 2)
            );
            assert_eq!((counts.held_bytes, counts.most_held_bytes), (10, 10));
            assert_eq!(channel.try_recv(), (Z_OK, Some(b"333".to_vec())));
            assert_eq!(channel.try_recv(), (Z_OK, Some(b"4444444".to_vec())));
            assert_eq!(channel.try_recv(), (Z_RES_CHANNEL_NODATA, None));
        }

        /// A reply larger than the bound alone is refused and counted, even by a ring, which
        /// keeps what it holds. Turned red by a put that drops the held for one that never fits
        /// (`Placed::past_bound` unread).
        #[test]
        fn a_reply_past_the_byte_bound_is_refused_and_the_held_kept() {
            let channel = Channel::bounded(4, ZEXT_CHANNEL_FULL_DROP_OLDEST, 4);
            channel.put(b"12");
            channel.put(b"12345");
            let counts = channel.counts();
            assert_eq!(
                (counts.taken, counts.refused, counts.dropped, counts.held),
                (1, 1, 0, 1)
            );
            assert_eq!(counts.held_bytes, 2);
            assert_eq!(channel.try_recv(), (Z_OK, Some(b"12".to_vec())));
        }

        /// An error reply is held by the bytes of its error's payload, bounded and given back as
        /// a data reply's are. Turned red by a reply read by its sample alone, which an error
        /// reply has none of (`Kind::payload_bytes`, the error arm).
        #[test]
        fn an_error_reply_is_bounded_by_its_error_payload() {
            let channel = Channel::bounded(4, ZEXT_CHANNEL_FULL_REFUSE, 5);
            channel.put_as(ReplyKind::Err, b"err");
            channel.put_as(ReplyKind::Err, b"oops");
            let counts = channel.counts();
            assert_eq!((counts.taken, counts.refused, counts.held), (1, 1, 1));
            assert_eq!((counts.held_bytes, counts.most_held_bytes), (3, 3));
            assert_eq!(
                channel.try_recv(),
                (Z_OK, None),
                "an error reply has no sample"
            );
            assert_eq!(channel.counts().held_bytes, 0);
        }

        /// A channel with no bound in bytes, `max_bytes` 0, takes any payload a place holds and
        /// counts its bytes. Turned red by 0 read as a bound of no bytes.
        #[test]
        fn a_channel_with_no_byte_bound_takes_any_bytes() {
            let channel = Channel::new(3, ZEXT_CHANNEL_FULL_REFUSE);
            let large = [0x5A; 100];
            for _ in 0..3 {
                channel.put(&large);
            }
            let counts = channel.counts();
            assert_eq!((counts.taken, counts.refused, counts.held), (3, 0, 3));
            assert_eq!((counts.held_bytes, counts.most_held_bytes), (300, 300));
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
                (*channel.storage.cast::<super::super::Placed>())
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

        /// A reply held by the program, let go.
        fn drop_reply(mut reply: z_owned_reply_t) {
            // SAFETY: an owned reply a receive moved out, dropped once.
            unsafe { z_reply_drop(z_reply_move(&mut reply)) };
        }

        /// Run `f` with this thread's blocks from an arena of its own of the build's shape, handed
        /// its free bytes before `f` runs: what the channels in `f` reserve and the arena's free
        /// bytes `f` reads do not hang on the tests beside it. Every block, a reservation's span
        /// among them, is given back by the time it returns.
        fn in_own_arena(f: impl FnOnce(usize)) {
            crate::bytes::block_tests::blocks_of_an_arena(
                crate::process_pool::least_arena_bytes(),
                |_| f(crate::bytes::block_tests::arena_free_bytes()),
            );
        }

        /// A reply whose copy is past the channel's element bytes leaves the channel as it was
        /// and is counted refused, taking nothing of the arena. Turned red by a copy past its slot
        /// laid in the arena, or a refusal counted as no room for the copy (`put`).
        #[test]
        fn a_reply_past_the_element_bytes_is_refused_and_counted() {
            in_own_arena(|_| {
                let channel = Channel::of(&sized(2, ZEXT_CHANNEL_FULL_REFUSE, 64)).expect("room");
                let free = crate::bytes::block_tests::arena_free_bytes();
                channel.put(&[0x5A; 100]);
                assert_eq!(crate::bytes::block_tests::arena_free_bytes(), free);
                let counts = channel.counts();
                assert_eq!(
                    (counts.refused, counts.not_kept, counts.taken, counts.held),
                    (1, 0, 0, 0)
                );
                assert_eq!(channel.try_recv(), (Z_RES_CHANNEL_NODATA, None));
                channel.put(b"fits");
                assert_eq!(channel.try_recv(), (Z_OK, Some(b"fits".to_vec())));
            });
        }

        /// A channel takes its slots from the arena at its `new_in`, `capacity` of
        /// `element_bytes` and the default where it is 0, and gives them back at its drop. Turned
        /// red by a reservation of other bytes, one left to the puts, or one kept past the drop.
        #[test]
        fn a_channel_reserves_its_slots_at_new_in_and_gives_them_back_at_its_drop() {
            for (bytes, reserved) in [(100, 100), (0, DEFAULT_ELEMENT_BYTES)] {
                in_own_arena(|before| {
                    let free = crate::bytes::block_tests::arena_free_bytes;
                    let channel =
                        Channel::of(&sized(2, ZEXT_CHANNEL_FULL_REFUSE, bytes)).expect("room");
                    assert_eq!(before - free(), reserved_bytes(2, reserved));
                    drop(channel);
                    assert_eq!(free(), before, "the span is given back");
                });
            }
        }

        /// A channel of the default options is made in an arena of the build's shape, and beside
        /// it the program still owns a payload of the largest message a session delivers and a
        /// small one. Turned red by a default past the build's arena, which refused every channel
        /// of the default options, or one that takes the program's half (`default_capacity`).
        #[test]
        fn a_channel_of_the_default_options_leaves_the_owned_payloads_their_share() {
            in_own_arena(|before| {
                let channel = Channel::of(&sized(DEFAULT_CAPACITY, ZEXT_CHANNEL_FULL_REFUSE, 0))
                    .expect("the default admitted");
                let owned = [DEFAULT_ELEMENT_BYTES, 48].map(|bytes| {
                    crate::bytes::ByteBuf::copy_of(&vec![0x5A; bytes])
                        .expect("an owned payload beside the channel")
                });
                drop(owned);
                drop(channel);
                assert_eq!(crate::bytes::block_tests::arena_free_bytes(), before);
            });
        }

        /// A channel whose slots the arena cannot hold is refused at its `new_in` with
        /// `_Z_ERR_SYSTEM_OUT_OF_MEMORY`, taking nothing and writing nothing at the storage. Turned
        /// red by a channel made that would refuse its elements later, or a reservation taken in
        /// part.
        #[test]
        fn a_channel_the_arena_cannot_hold_is_refused_at_new_in() {
            in_own_arena(|before| {
                let slot = reserved_bytes(2, DEFAULT_ELEMENT_BYTES)
                    - reserved_bytes(1, DEFAULT_ELEMENT_BYTES);
                let capacity = before / slot + 1;
                let refused = Channel::of(&sized(capacity, ZEXT_CHANNEL_FULL_REFUSE, 0));
                assert_eq!(refused.err(), Some(Z_ERR_SYSTEM_OUT_OF_MEMORY));
                assert_eq!(crate::bytes::block_tests::arena_free_bytes(), before);
            });
        }

        /// A full channel refuses or drops by its options with the arena untouched, whether it is
        /// full of what it queues or of what the program holds: an element the program received
        /// keeps its slot until it is dropped. Turned red by a put that takes a block of the arena
        /// when the slots are in use, or a slot freed when its element is received rather than
        /// dropped.
        #[test]
        fn a_full_channel_refuses_or_drops_by_its_options_with_the_arena_untouched() {
            in_own_arena(|_| {
                let free = crate::bytes::block_tests::arena_free_bytes;
                let refusing = Channel::of(&sized(2, ZEXT_CHANNEL_FULL_REFUSE, 64)).expect("room");
                let reserved = free();
                refusing.put(b"1");
                refusing.put(b"2");
                let held = refusing.recv_held();
                refusing.put(b"3");
                assert_eq!(free(), reserved, "the arena untouched");
                let counts = refusing.counts();
                assert_eq!((counts.taken, counts.refused, counts.held), (2, 1, 1));
                drop_reply(held);
                refusing.put(b"4");
                assert_eq!(refusing.try_recv(), (Z_OK, Some(b"2".to_vec())));
                assert_eq!(refusing.try_recv(), (Z_OK, Some(b"4".to_vec())));

                let ring = Channel::of(&sized(2, ZEXT_CHANNEL_FULL_DROP_OLDEST, 64)).expect("room");
                let reserved = free();
                ring.put(b"1");
                ring.put(b"2");
                let held = ring.recv_held();
                ring.put(b"3");
                assert_eq!(free(), reserved, "the arena untouched");
                let counts = ring.counts();
                assert_eq!((counts.taken, counts.dropped, counts.held), (3, 1, 1));
                assert_eq!(ring.try_recv(), (Z_OK, Some(b"3".to_vec())));
                drop_reply(held);
            });
        }

        /// A channel dropped while the program holds what it received keeps its span out of the
        /// arena until the last of them is dropped, and gives it back then. Turned red by a span
        /// given back at the channel's drop under the elements that lie in it, or never.
        #[test]
        fn the_span_goes_back_when_the_last_element_is_dropped_after_the_channel() {
            in_own_arena(|before| {
                let free = crate::bytes::block_tests::arena_free_bytes;
                let channel = Channel::of(&sized(2, ZEXT_CHANNEL_FULL_REFUSE, 64)).expect("room");
                channel.put(b"1");
                channel.put(b"2");
                let (first, second) = (channel.recv_held(), channel.recv_held());
                drop(channel);
                assert!(free() < before, "the elements held keep the span");
                drop_reply(first);
                assert!(free() < before, "one element held keeps the span");
                drop_reply(second);
                assert_eq!(free(), before, "the span is given back");
            });
        }

        /// The deadline a reading of the monotonic clock `ms` ahead.
        #[cfg(all(feature = "multi-thread", feature = "model"))]
        fn deadline_in(ms: core::ffi::c_ulong) -> crate::platform::z_clock_t {
            // SAFETY: a live local.
            unsafe {
                let mut at = crate::platform::z_clock_now();
                crate::platform::z_clock_advance_ms(&mut at, ms);
                at
            }
        }

        /// The answer of a receive that waits until `deadline` (none: no bound), its payload and
        /// how long it took on the clock of the model's run.
        #[cfg(all(feature = "multi-thread", feature = "model"))]
        fn recv(channel: &Channel, deadline: Option<crate::platform::z_clock_t>) -> Received {
            let started = wz_host_sync::monotonic_ns();
            // SAFETY: the handle is live; the out and the deadline are locals.
            unsafe {
                let mut out: z_owned_reply_t = core::mem::zeroed();
                let answer = zext_channel_reply_recv(
                    zext_channel_reply_loan(&channel.handle),
                    &mut out,
                    deadline.as_ref().map_or(ptr::null(), ptr::from_ref),
                );
                Received {
                    answer,
                    payload: take_payload(&mut out),
                    took_ns: wz_host_sync::monotonic_ns() - started,
                }
            }
        }

        /// What a waiting receive answered, and after how long.
        #[cfg(all(feature = "multi-thread", feature = "model"))]
        struct Received {
            answer: ZResult,
            payload: Option<Vec<u8>>,
            took_ns: u64,
        }

        /// A millisecond of the model's clock.
        #[cfg(all(feature = "multi-thread", feature = "model"))]
        const MS: u64 = 1_000_000;

        /// A receive on an empty channel answers no data at its deadline and not before; one with
        /// a reply held takes it even past its deadline. On the model's clock, which moves only to
        /// the next deadline, the wait is the deadline's to the millisecond it is rounded up to.
        /// Turned red by a receive that answers at once, or that waits past its deadline.
        #[cfg(all(feature = "multi-thread", feature = "model"))]
        #[test]
        fn a_receive_waits_until_its_deadline() {
            wz_host_sync::model::check(|| {
                let channel = Channel::new(2, ZEXT_CHANNEL_FULL_REFUSE);
                let waited = recv(&channel, Some(deadline_in(60)));
                assert_eq!(
                    (waited.answer, waited.payload),
                    (Z_RES_CHANNEL_NODATA, None)
                );
                assert!(
                    (60 * MS..=61 * MS).contains(&waited.took_ns),
                    "answered after {} ns, not at its deadline",
                    waited.took_ns
                );
                channel.put(b"held");
                let held = recv(&channel, Some(deadline_in(0)));
                assert_eq!((held.answer, held.payload), (Z_OK, Some(b"held".to_vec())));
            });
        }

        /// A waiting receive takes the reply another thread puts while it waits, in every schedule
        /// of the two within the model checker's bound, and at the put rather than at its deadline.
        /// Turned red by a put that does not wake the waiter.
        #[cfg(all(feature = "multi-thread", feature = "model"))]
        #[test]
        fn a_waiting_receive_takes_what_another_thread_puts() {
            wz_host_sync::model::check(|| {
                let channel = Channel::new(2, ZEXT_CHANNEL_FULL_REFUSE);
                let (context, call) = (channel.callback.context as usize, channel.callback.call);
                let putter = wz_host_sync::spawn_fn(move || {
                    wz_host_sync::sleep_ms(50);
                    put_through_as(context as *mut c_void, call, ReplyKind::Put, b"late");
                })
                .expect("a thread of the model");
                let waited = recv(&channel, Some(deadline_in(10_000)));
                putter.join();
                assert_eq!(
                    (waited.answer, waited.payload),
                    (Z_OK, Some(b"late".to_vec()))
                );
                assert!(
                    (50 * MS..=51 * MS).contains(&waited.took_ns),
                    "took {} ns",
                    waited.took_ns
                );
            });
        }

        /// A receive with no deadline wakes at the close and answers it, in every schedule of the
        /// waiter and the closing thread within the model checker's bound. Turned red by a close
        /// that wakes no waiter.
        #[cfg(all(feature = "multi-thread", feature = "model"))]
        #[test]
        fn a_receive_with_no_deadline_wakes_at_the_close() {
            wz_host_sync::model::check(|| {
                let mut channel = Channel::new(2, ZEXT_CHANNEL_FULL_REFUSE);
                // The closure is a raw pointer and two calls; it crosses to the closing thread as
                // its parts and is dropped there once, the test's copy left null.
                // SAFETY: an all-zero closure is the null one.
                let callback =
                    core::mem::replace(&mut channel.callback, unsafe { core::mem::zeroed() });
                let (context, call, on_drop) =
                    (callback.context as usize, callback.call, callback.drop);
                let closer = wz_host_sync::spawn_fn(move || {
                    wz_host_sync::sleep_ms(50);
                    let mut callback = z_owned_closure_reply_t {
                        context: context as *mut c_void,
                        call,
                        drop: on_drop,
                    };
                    // SAFETY: the closure new_in wrote, dropped once, here.
                    unsafe { z_closure_reply_drop(z_closure_reply_move(&mut callback)) };
                })
                .expect("a thread of the model");
                let waited = recv(&channel, None);
                closer.join();
                assert_eq!(
                    (waited.answer, waited.payload),
                    (Z_RES_CHANNEL_CLOSED, None)
                );
            });
        }
    }
}
