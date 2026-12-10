// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Payload bytes.
//!
//! `z_bytes_from_static_str` is the one upstream's `z_put.c` calls, and its
//! contract is that the string is `'static` so nothing needs copying. wz copies
//! anyway: the payload has to reach a bounded wire codec on another thread, and
//! a borrow whose lifetime is asserted by the CALLER is not something this side
//! can verify. Copying is the safe direction — a caller who honours the static
//! contract loses only an allocation.

use std::ffi::{c_char, c_int, c_void, CStr};

use crate::abi::{z_loaned_bytes_t, z_moved_bytes_t, z_owned_bytes_t, z_owned_string_t, Handle};
use crate::ffi::guarded;
#[cfg(feature = "serialize-quota")]
use crate::result::Z_EIO;
use crate::result::{ZResult, Z_EINVAL, Z_ENULL, Z_EPARSE, Z_OK};
use crate::string::owned_string_from;
use wz_session_core::bounded::heap_copy;
use wz_session_core::serde_format::{Quota, QuotaExceeded, Sink};

/// The owned payload behind a bytes handle.
///
/// ## `bounds` exists because upstream's payload is a LIST of slices
///
/// zenoh's `ZBytes` is a sequence of buffers, not one contiguous run, and
/// `z_bytes_get_slice_iterator` walks that sequence — so a payload built by
/// three `z_bytes_writer_append` calls yields THREE slices upstream, and
/// `z_bytes.c` prints one line per slice. Collapsing them to one is observable
/// in that program's stdout even though `z_bytes_len` and `z_bytes_to_string`
/// agree either way.
///
/// wz keeps the payload CONTIGUOUS (every wire path wants one run of bytes) and
/// records the slice boundaries as END offsets alongside it. `bounds` is empty
/// exactly when the payload is, matching upstream's zero-slice empty value;
/// otherwise its last element is `payload.len()`.
pub(crate) struct BytesState {
    pub(crate) payload: Payload,
    pub(crate) bounds: Bounds,
    /// The bytes of an owned payload, made shareable the first time something clones it
    /// ([`Self::share`]) and kept, so the second clone and every later one is a reference
    /// count. A payload is immutable once built, which is what makes the cache a copy that can
    /// never go stale; `Self::reset`, the one thing that replaces a payload, drops it.
    share: wz_host_sync::OnceLock<std::sync::Arc<Vec<u8>>>,
    /// The `z_loaned_shm_t` this payload answers `z_bytes_as_loaned_shm` with, made the
    /// first time it is asked and kept for as long as the payload lives, because
    /// the loan is a pointer the caller holds (R3052). `None` inside is a payload
    /// that is not a chunk of shared memory.
    #[cfg(all(
        feature = "zenoh-c-shared-memory",
        not(feature = "zenoh-c-no-unstable-api")
    ))]
    pub(crate) shm_loan: wz_host_sync::OnceLock<Option<crate::shm::ReceivedShm>>,
}

/// The bytes of a payload: a buffer of its own, or the bytes a session delivered
/// where it received them (R3052).
///
/// The second is what a sample from the wire is: a range of the frame it arrived in,
/// or of the chunk of shared memory a peer sent, shared by reference count the way
/// upstream's `ZBytes` shares its slices. A sample the C side keeps is then a second
/// reference to that storage and not a copy of it, and a payload that is a chunk of
/// shared memory can SAY so ([`Payload::shared_memory`]), which a copy cannot.
/// Every read goes through [`core::ops::Deref`] to `[u8]`, whichever it is.
pub(crate) enum Payload {
    Owned(Vec<u8>),
    /// Bytes the session lends a subscriber's callback where it holds them, read in place for
    /// the length of the call and let go before it returns ([`LentBytes`]). A holder that keeps
    /// the payload past the call copies it then ([`Payload::kept`]).
    Lent(LentBytes),
    /// Bytes shared by reference count: what [`BytesState::share`] hands a clone, so that
    /// cloning a payload (which `z_bytes_clone` is for, and a put consumes) is a reference
    /// and not a copy, as upstream's `ZBytes` clone is. Immutable, like every payload once
    /// built; the last holder frees it.
    Counted(std::sync::Arc<Vec<u8>>),
    /// What a session received, which only the doors on the tokio engine hand out yet.
    Shared(wz_session_core::link::RxBytes),
    /// A buffer the CALLER owns, left where they put it: the payload `z_bytes_from_buf` and
    /// `z_bytes_from_str` build. The caller's deleter runs when the last holder lets go of
    /// it, not when the payload is made, which is what zenoh-c does and what a program that
    /// counts its deleter's calls (`z_api_payload_test`) reads.
    External(std::sync::Arc<ExternalBuf>),
    /// A chunk of a provider of THIS process, kept as the chunk (R3059): the payload a
    /// program builds from a buffer with `z_bytes_from_shm`. It reads as its bytes like
    /// any other, and a put of it sends the chunk's descriptor to a peer that negotiated
    /// shared memory and the bytes to one that did not, which a copy cannot do.
    #[cfg(all(
        feature = "zenoh-c-shared-memory",
        not(feature = "zenoh-c-no-unstable-api")
    ))]
    Issued(std::sync::Arc<wz_shm_host::shm_buffer::IssuedBuffer>),
}

/// A buffer a C program handed over with its deleter (`z_bytes_from_buf`, `z_bytes_from_str`).
///
/// The bytes stay where the caller put them and are read in place; the deleter is called once,
/// with the buffer and the context, when the last [`Payload::External`] that names this lets
/// go. The caller promises the buffer stays readable until then, which is upstream's contract
/// for these two constructors and is why they take a deleter at all.
pub(crate) struct ExternalBuf {
    data: *const u8,
    len: usize,
    deleter: Option<unsafe extern "C" fn(*mut c_void, *mut c_void)>,
    context: *mut c_void,
}

// SAFETY: the buffer is read-only here and its owner promised it stays valid until the deleter
// has run; the deleter and its context are the owner's, and zenoh-c calls them from whichever
// thread drops the last holder, so a program that hands over a deleter already accepts that.
unsafe impl Send for ExternalBuf {}
// SAFETY: as above; nothing here mutates the buffer.
unsafe impl Sync for ExternalBuf {}

impl ExternalBuf {
    /// `len` bytes at `data`, to be freed by `deleter(data, context)` when the last holder
    /// lets go.
    ///
    /// # Safety
    /// `data` must point at `len` readable bytes that stay readable until the deleter has
    /// run; `deleter` must be null or a valid function that owns `data` from then on.
    pub(crate) unsafe fn new(
        data: *const u8,
        len: usize,
        deleter: Option<unsafe extern "C" fn(*mut c_void, *mut c_void)>,
        context: *mut c_void,
    ) -> Self {
        Self {
            data,
            len,
            deleter,
            context,
        }
    }

    fn as_slice(&self) -> &[u8] {
        if self.len == 0 {
            return &[];
        }
        // SAFETY: `new`'s contract — `len` readable bytes at `data`, kept until the deleter ran.
        unsafe { std::slice::from_raw_parts(self.data, self.len) }
    }
}

/// Bytes lent for the length of one callback: their address and their length, which the lender
/// keeps readable until the call returns and the marshal that holds this lets it go
/// (`crate::sample::MarshalCache`). Not `Clone`: a copy of the pointer would outlive the call.
pub(crate) struct LentBytes {
    at: *const u8,
    len: usize,
}

// SAFETY: the bytes are only read, and only inside the call they are lent for, on the thread the
// call runs on or under the lock the marshal is kept behind.
unsafe impl Send for LentBytes {}
// SAFETY: as above: read-only bytes, read only while they are lent.
unsafe impl Sync for LentBytes {}

impl LentBytes {
    /// `bytes`, lent.
    ///
    /// # Safety
    /// `bytes` must stay readable for as long as this value, or a payload holding it, is read:
    /// the lender lets the holder go before the borrow ends.
    pub(crate) unsafe fn of(bytes: &[u8]) -> Self {
        Self {
            at: bytes.as_ptr(),
            len: bytes.len(),
        }
    }

    /// The lent bytes.
    pub(crate) fn as_slice(&self) -> &[u8] {
        // SAFETY: `of`'s contract: the bytes are readable while this value is.
        unsafe { std::slice::from_raw_parts(self.at, self.len) }
    }
}

/// A lent payload is copied, never its pointer: the copy may outlive the call.
impl Clone for Payload {
    fn clone(&self) -> Self {
        match self {
            Payload::Owned(bytes) => Payload::Owned(bytes.clone()),
            Payload::Lent(bytes) => Payload::Owned(bytes.as_slice().to_vec()),
            Payload::Counted(bytes) => Payload::Counted(bytes.clone()),
            Payload::Shared(bytes) => Payload::Shared(bytes.clone()),
            Payload::External(buf) => Payload::External(buf.clone()),
            #[cfg(all(
                feature = "zenoh-c-shared-memory",
                not(feature = "zenoh-c-no-unstable-api")
            ))]
            Payload::Issued(chunk) => Payload::Issued(chunk.clone()),
        }
    }
}

impl Drop for ExternalBuf {
    fn drop(&mut self) {
        if let Some(free) = self.deleter {
            // SAFETY: upstream's contract — the deleter owns `data` from here, and an unwind
            // across the C boundary is UB, so it is caught.
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
                free(self.data as *mut c_void, self.context);
            }));
        }
    }
}

impl core::ops::Deref for Payload {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        match self {
            Payload::Owned(bytes) => bytes,
            Payload::Lent(bytes) => bytes.as_slice(),
            Payload::Counted(bytes) => bytes,
            Payload::Shared(bytes) => bytes.as_slice(),
            Payload::External(buf) => buf.as_slice(),
            #[cfg(all(
                feature = "zenoh-c-shared-memory",
                not(feature = "zenoh-c-no-unstable-api")
            ))]
            Payload::Issued(chunk) => chunk.bytes(),
        }
    }
}

impl From<Vec<u8>> for Payload {
    fn from(bytes: Vec<u8>) -> Self {
        Payload::Owned(bytes)
    }
}

impl Payload {
    /// This payload for a holder that keeps it past the call it was handed to: bytes of its
    /// own, or lent, copied with their room asked of the heap, and `None` when the heap has
    /// none; a payload shared by reference, referenced again.
    pub(crate) fn kept(&self) -> Option<Payload> {
        match self {
            Payload::Owned(bytes) => heap_copy(bytes).map(Payload::Owned),
            Payload::Lent(bytes) => heap_copy(bytes.as_slice()).map(Payload::Owned),
            other => Some(other.clone()),
        }
    }

    /// The bytes as an owned `Vec`: moved out when owned, copied when shared.
    pub(crate) fn into_vec(self) -> Vec<u8> {
        match self {
            Payload::Owned(bytes) => bytes,
            // Moved out when this is the last holder, copied when others hold it too.
            Payload::Counted(bytes) => {
                std::sync::Arc::try_unwrap(bytes).unwrap_or_else(|shared| (*shared).clone())
            }
            Payload::Shared(bytes) => bytes.into_vec(),
            Payload::Lent(bytes) => bytes.as_slice().to_vec(),
            // Copied out; the buffer's deleter runs when this value (the last holder) drops.
            Payload::External(buf) => buf.as_slice().to_vec(),
            #[cfg(all(
                feature = "zenoh-c-shared-memory",
                not(feature = "zenoh-c-no-unstable-api")
            ))]
            Payload::Issued(chunk) => chunk.bytes().to_vec(),
        }
    }
}

/// The END offsets of a payload's slices ([`BytesState::bounds`]), with the one-slice
/// payload, which is nearly every payload, held in place: a list kept on the heap for a
/// single number was an allocation and a release for every payload that was built, cloned
/// or received.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum Bounds {
    /// No slice: the empty payload.
    #[default]
    Empty,
    /// One slice, ending at the number.
    One([usize; 1]),
    /// Several slices, in order.
    Many(Vec<usize>),
}

impl Bounds {
    /// The end offsets, in order.
    pub(crate) fn as_slice(&self) -> &[usize] {
        match self {
            Bounds::Empty => &[],
            Bounds::One(end) => end,
            Bounds::Many(ends) => ends,
        }
    }

    /// Forget every boundary. A list that grew past one slice keeps its storage.
    fn clear(&mut self) {
        match self {
            Bounds::Many(ends) => ends.clear(),
            other => *other = Bounds::Empty,
        }
    }

    /// Make the boundaries the one slice that ends at `end`, as [`Self::clear`] then
    /// `Self::push` leave them, in one step: the payload of nearly every message, whose
    /// bounds were already one slice's, is a store of one number.
    #[inline]
    fn set_single(&mut self, end: usize) {
        match self {
            Bounds::One(slot) => slot[0] = end,
            Bounds::Many(ends) => {
                ends.clear();
                ends.push(end);
            }
            Bounds::Empty => *self = Bounds::One([end]),
        }
    }

    /// Append the end of the next slice.
    fn push(&mut self, end: usize) {
        match self {
            Bounds::Empty => *self = Bounds::One([end]),
            Bounds::One([first]) => *self = Bounds::Many(vec![*first, end]),
            Bounds::Many(ends) => ends.push(end),
        }
    }
}

impl From<Vec<usize>> for Bounds {
    fn from(ends: Vec<usize>) -> Self {
        match ends.as_slice() {
            [] => Bounds::Empty,
            [end] => Bounds::One([*end]),
            _ => Bounds::Many(ends),
        }
    }
}

impl BytesState {
    /// A payload that is ONE slice — every constructor except the writer's.
    pub(crate) fn whole(payload: Vec<u8>) -> Self {
        Self::of(Payload::Owned(payload))
    }

    /// A payload as it arrived: ONE slice, whatever holds it, unless what holds it is a list of
    /// slices kept apart (R3124), whose boundaries are those slices'.
    pub(crate) fn of(payload: Payload) -> Self {
        let mut bounds = Bounds::Empty;
        Self::fill_bounds(&payload, &mut bounds);
        Self::with_bounds(payload, bounds)
    }

    /// Replace the payload of a state that is kept from one sample to the next, in place:
    /// the state [`Self::of`] would build, reusing the boundary list's storage, so a
    /// subscriber's callback that takes a sample per message allocates none per message.
    pub(crate) fn reset(&mut self, payload: Payload) {
        Self::fill_bounds(&payload, &mut self.bounds);
        self.install(payload);
    }

    /// [`Self::reset`] for a payload the caller knows is ONE run of `len` bytes: its boundary
    /// is that number, with no walk of the payload to find it.
    pub(crate) fn reset_single(&mut self, payload: Payload, len: usize) {
        if len == 0 {
            self.bounds.clear();
        } else {
            self.bounds.set_single(len);
        }
        self.install(payload);
    }

    /// Hold `payload`, and let go of what was made for the one before it.
    fn install(&mut self, payload: Payload) {
        self.payload = payload;
        if self.share.get().is_some() {
            self.share = wz_host_sync::OnceLock::new();
        }
        // The loan of shared memory made for the previous payload is not this one's.
        #[cfg(all(
            feature = "zenoh-c-shared-memory",
            not(feature = "zenoh-c-no-unstable-api")
        ))]
        {
            if self.shm_loan.get().is_some() {
                self.shm_loan = wz_host_sync::OnceLock::new();
            }
        }
    }

    /// Let go of the payload of a state that is kept from one sample to the next, so the frame
    /// it shares goes back to its pool when the callback returns and not when the next sample
    /// arrives: [`Self::reset`] to the empty payload, without working out the boundaries of a
    /// payload that is known to be empty. A copy made for sharing, or a loan of shared memory,
    /// is let go too, as `reset` lets it go.
    pub(crate) fn release(&mut self) {
        self.payload = Payload::Owned(Vec::new());
        self.bounds.clear();
        if self.share.get().is_some() {
            self.share = wz_host_sync::OnceLock::new();
        }
        #[cfg(all(
            feature = "zenoh-c-shared-memory",
            not(feature = "zenoh-c-no-unstable-api")
        ))]
        {
            if self.shm_loan.get().is_some() {
                self.shm_loan = wz_host_sync::OnceLock::new();
            }
        }
    }

    /// This payload's bytes as a payload that SHARES them with it: a reference count, where
    /// copying an owned payload (the clone of a payload that is then consumed by a put, in a
    /// loop) was an allocation, the bytes, and their release. The first call makes the
    /// shareable copy and keeps it; a payload that is already counted is just referenced.
    /// `None` for a payload held some other way (received, or a chunk of shared memory),
    /// which the caller copies as it always did.
    pub(crate) fn share(&self) -> Option<Payload> {
        match &self.payload {
            Payload::Owned(bytes) => Some(Payload::Counted(
                self.share
                    .get_or_init(|| std::sync::Arc::new(bytes.clone()))
                    .clone(),
            )),
            Payload::Counted(bytes) => Some(Payload::Counted(bytes.clone())),
            _ => None,
        }
    }

    /// The slice boundaries of `payload`, written into `bounds` (emptied first): one per
    /// slice kept apart, none for an empty payload, one whole otherwise.
    fn fill_bounds(payload: &Payload, bounds: &mut Bounds) {
        match payload {
            Payload::Shared(bytes) => match bytes.single_run_len() {
                // One run, as nearly every payload is: its one boundary, with no iterator
                // built and walked for it (an empty run has none).
                Some(0) => bounds.clear(),
                Some(len) => bounds.set_single(len),
                None => {
                    bounds.clear();
                    let mut end = 0usize;
                    for slice in bytes.slices() {
                        end += slice.len();
                        bounds.push(end);
                    }
                }
            },
            _ if payload.is_empty() => bounds.clear(),
            _ => bounds.set_single(payload.len()),
        }
    }

    /// A payload with its slice boundaries named.
    pub(crate) fn from_parts(payload: Payload, bounds: Vec<usize>) -> Self {
        Self::with_bounds(payload, Bounds::from(bounds))
    }

    fn with_bounds(payload: Payload, bounds: Bounds) -> Self {
        Self {
            payload,
            bounds,
            share: wz_host_sync::OnceLock::new(),
            #[cfg(all(
                feature = "zenoh-c-shared-memory",
                not(feature = "zenoh-c-no-unstable-api")
            ))]
            shm_loan: wz_host_sync::OnceLock::new(),
        }
    }

    /// The `index`-th slice, or `None` past the end.
    ///
    /// R3124 -- of a payload that arrived as several slices kept apart it is the slice itself,
    /// the page it lies in, as upstream's `z_bytes_slice_iterator` walks the slices of a
    /// `ZBytes`; reading the payload as one run is what joins them.
    pub(crate) fn slice(&self, index: usize) -> Option<&[u8]> {
        // Only a received payload arrives as slices kept apart.
        if let Payload::Shared(bytes) = &self.payload {
            if bytes.slice_count() > 1 {
                return bytes.slices().nth(index);
            }
        }
        let ends = self.bounds.as_slice();
        let end = *ends.get(index)?;
        let start = if index == 0 { 0 } else { ends[index - 1] };
        self.payload.get(start..end)
    }
}

/// Read the bytes behind a LOANED handle.
///
/// Every loaned bytes in this crate — the one `z_sample_payload` hands out and
/// the one `z_sample_attachment` does — points at a [`BytesState`], so there is
/// one meaning for the handle slot and this one reader serves all of them.
///
/// # Safety
/// `this_` must be null, or a valid loaned bytes whose handle slot holds a live
/// `BytesState` pointer.
pub(crate) unsafe fn bytes_slice<'a>(this_: *const z_loaned_bytes_t) -> Option<&'a [u8]> {
    if this_.is_null() {
        return None;
    }
    // SAFETY: the caller's contract.
    let handle = unsafe { (*this_).handle };
    if handle.is_null() {
        return None;
    }
    // SAFETY: as above — a live `BytesState`, either leaked by this crate or
    // borrowed from a `SampleMarshal` that outlives the callback.
    Some(&unsafe { &*(handle as *const BytesState) }.payload)
}

/// The [`BytesState`] behind a LOANED handle, for a caller that needs more of it
/// than its bytes (R3052: whether the payload is a chunk of shared memory; and the
/// clone, which shares an owned payload's bytes instead of copying them).
///
/// # Safety
/// `this_` must be null, or a valid loaned bytes whose handle slot holds a live
/// `BytesState` pointer.
pub(crate) unsafe fn bytes_state<'a>(this_: *const z_loaned_bytes_t) -> Option<&'a BytesState> {
    if this_.is_null() {
        return None;
    }
    // SAFETY: the caller's contract.
    let handle = unsafe { (*this_).handle };
    if handle.is_null() {
        return None;
    }
    // SAFETY: as `bytes_slice`.
    Some(unsafe { &*(handle as *const BytesState) })
}

thread_local! {
    /// The box a consumer of a payload (a put, a drop) emptied last on this thread, kept for
    /// the next payload this thread builds. A program that builds a payload and puts it in a
    /// loop (`z_bytes_clone` or `z_bytes_copy_from_buf`, then a put that consumes it)
    /// otherwise asks the allocator for a box and gives it back once per message, which was
    /// a tenth of the instructions of the whole put. One box is the whole of that loop, and
    /// a slot costs a swap where a list of them cost a borrow, a length check and a push.
    static SPARE_STATE: core::cell::Cell<Option<Box<BytesState>>> =
        const { core::cell::Cell::new(None) };
}

impl BytesState {
    /// This state behind a handle: in the box this thread emptied last if there is one, in a
    /// new one if there is not.
    ///
    /// A box from the slot already holds an empty share and no loan, and a state built by
    /// [`Self::of`] or [`Self::whole`] holds the same, so only the two fields that describe
    /// the payload are written.
    pub(crate) fn into_handle(self) -> Handle {
        debug_assert!(
            self.share.get().is_none(),
            "a state is boxed before anything clones it"
        );
        let spare = SPARE_STATE.try_with(core::cell::Cell::take).ok().flatten();
        let raw = match spare {
            Some(mut boxed) => {
                boxed.payload = self.payload;
                boxed.bounds = self.bounds;
                Box::into_raw(boxed)
            }
            None => Box::into_raw(Box::new(self)),
        };
        raw as Handle
    }

    /// The payload of a state its consumer reclaimed, the box kept for this thread's next
    /// payload. Nothing else the box holds outlives the payload it described: the cached
    /// share is a reference to the very bytes taken here, and a loan of shared memory is the
    /// previous payload's. A box already waiting in the slot is freed for this one.
    fn recycle(mut state: Box<Self>) -> Payload {
        let payload = core::mem::replace(&mut state.payload, Payload::Owned(Vec::new()));
        state.bounds = Bounds::Empty;
        state.share = wz_host_sync::OnceLock::new();
        #[cfg(all(
            feature = "zenoh-c-shared-memory",
            not(feature = "zenoh-c-no-unstable-api")
        ))]
        {
            state.shm_loan = wz_host_sync::OnceLock::new();
        }
        let _ = SPARE_STATE.try_with(move |slot| drop(slot.replace(Some(state))));
        payload
    }
}

/// Take the payload out of a MOVED bytes, leaving a gravestone.
///
/// `z_put` consumes its payload, so this both reads and invalidates — a
/// defensive later `z_bytes_drop` on the same value is then a safe no-op.
///
/// # Safety
/// `moved` must be null or a valid moved bytes whose handle is live.
pub(crate) unsafe fn take_payload(moved: *mut z_moved_bytes_t) -> Option<Vec<u8>> {
    if moved.is_null() {
        return None;
    }
    // SAFETY: the caller's contract.
    let handle = unsafe { (*moved)._this.handle };
    if handle.is_null() {
        return None;
    }
    // SAFETY: a live `Box<BytesState>` this crate leaked; reclaimed here.
    let state = unsafe { Box::from_raw(handle as *mut BytesState) };
    unsafe { (*moved)._this = z_owned_bytes_t::null_value() };
    Some(BytesState::recycle(state).into_vec())
}

/// A payload on its way out: the bytes to send, or a chunk of shared memory whose
/// descriptor a peer that negotiated it is sent instead (R3059).
///
/// The two put entry points take one, and so does `z_query_reply` since R3062, because those
/// are the sends with a path that can carry a descriptor; every other consumer of a payload
/// calls [`take_payload`] and gets the bytes whatever the payload was built from.
pub(crate) enum Outbound {
    /// The bytes, as the payload holds them (owned, counted or received): a put reads them
    /// through `Deref`, so none of those is copied to be sent.
    Bytes(Payload),
    #[cfg(all(
        feature = "zenoh-c-shared-memory",
        not(feature = "zenoh-c-no-unstable-api")
    ))]
    Chunk(std::sync::Arc<wz_shm_host::shm_buffer::IssuedBuffer>),
}

impl Outbound {
    /// The bytes this payload holds, whichever way it is held: what a path that cannot
    /// carry a descriptor sends, and what the descriptor stands in for on one that can.
    #[cfg(any(test, feature = "queryable"))]
    pub(crate) fn bytes(&self) -> &[u8] {
        match self {
            Outbound::Bytes(bytes) => bytes,
            #[cfg(all(
                feature = "zenoh-c-shared-memory",
                not(feature = "zenoh-c-no-unstable-api")
            ))]
            Outbound::Chunk(chunk) => chunk.bytes(),
        }
    }
}

/// Take the payload out of a MOVED bytes for a put, leaving a gravestone, keeping a chunk
/// of shared memory a chunk.
///
/// # Safety
/// `moved` must be null or a valid moved bytes whose handle is live.
pub(crate) unsafe fn take_outbound(moved: *mut z_moved_bytes_t) -> Option<Outbound> {
    if moved.is_null() {
        return None;
    }
    // SAFETY: the caller's contract.
    let handle = unsafe { (*moved)._this.handle };
    if handle.is_null() {
        return None;
    }
    // SAFETY: a live `Box<BytesState>` this crate leaked; reclaimed here.
    let state = unsafe { Box::from_raw(handle as *mut BytesState) };
    unsafe { (*moved)._this = z_owned_bytes_t::null_value() };
    match BytesState::recycle(state) {
        #[cfg(all(
            feature = "zenoh-c-shared-memory",
            not(feature = "zenoh-c-no-unstable-api")
        ))]
        Payload::Issued(chunk) => Some(Outbound::Chunk(chunk)),
        // The payload as it is held: a counted one stays counted, so a put of a clone does
        // not copy what the clone exists to avoid copying.
        other => Some(Outbound::Bytes(other)),
    }
}

/// The buffer of shared memory a query's value is sent from, when it is one: the chunk the
/// value is (R3059), or the session's copy of a large value of plain bytes
/// (`crate::get::with_promoted_value`). `z_get` and `z_querier_get` carry it as a descriptor to
/// a peer that negotiated shared memory. `None` whenever the value is sent as bytes, and on a
/// build without that axis there is no buffer to be, so the type is uninhabited and the arm
/// that would use it cannot exist.
#[cfg(all(
    feature = "query",
    feature = "zenoh-c-shared-memory",
    not(feature = "zenoh-c-no-unstable-api")
))]
pub(crate) type ValueChunk = Option<wz_session_core::extshm::ShmSendHandle>;
/// See the shared-memory spelling: there is no chunk on this arm.
#[cfg(all(
    feature = "query",
    not(all(
        feature = "zenoh-c-shared-memory",
        not(feature = "zenoh-c-no-unstable-api")
    ))
))]
pub(crate) type ValueChunk = Option<std::convert::Infallible>;

/// Take the VALUE of a query out of a MOVED bytes, leaving a gravestone: the bytes to
/// carry, or the chunk they are. At most one of the two is `Some`; both are `None` for an
/// absent value.
///
/// The sibling of [`take_outbound`] for the query side, which splits its answer in two
/// because a query's bytes live in its options and its chunk goes beside them.
///
/// # Safety
/// `moved` must be null or a valid moved bytes whose handle is live.
#[cfg(feature = "query")]
pub(crate) unsafe fn take_query_value(
    moved: *mut z_moved_bytes_t,
) -> (Option<Vec<u8>>, ValueChunk) {
    // SAFETY: the caller's contract.
    match unsafe { take_outbound(moved) } {
        None => (None, None),
        Some(Outbound::Bytes(bytes)) => (Some(bytes.into_vec()), None),
        #[cfg(all(
            feature = "zenoh-c-shared-memory",
            not(feature = "zenoh-c-no-unstable-api")
        ))]
        Some(Outbound::Chunk(chunk)) => (None, Some(chunk.send_handle())),
    }
}

/// How the wire names a key: by the declaration `mapping` where the key was declared, literally
/// otherwise.
pub(crate) fn wire_key(mapping: Option<wz_session_core::wire_id::ExprId>) -> wz_capi_port::WireKey {
    mapping.map_or_else(
        wz_capi_port::WireKey::literal,
        wz_capi_port::WireKey::aliased_whole,
    )
}

/// Publish `payload` on `keyexpr` over every face: under the declared id when the key was
/// declared (`mapping`), literally otherwise, and as the chunk's descriptor where the
/// payload is a chunk and a face negotiated shared memory.
///
/// The one place the put entry points decide how a payload goes out, so a declared key
/// and a payload in shared memory are both honoured wherever they meet. The port carries it.
///
/// R3069 -- the payload is CONSUMED, because the put is: `z_put` takes its payload by move
/// and a chunk becomes the handle the port hands on to the local leg without a second reference,
/// so a subscriber's callback, which runs inside this call, finds the buffer's one holder in the
/// sample and not a second beside the put's own.
pub(crate) fn publish_outbound(
    engine: &crate::session::Engine,
    keyexpr: &str,
    mapping: Option<wz_session_core::wire_id::ExprId>,
    payload: Outbound,
    opts: &wz_session_core::publish_options::PublishOptions,
) -> Result<usize, wz_capi_port::FanoutError> {
    // The cooperative engine's session is stamped here, the tokio engine's session stamps its own.
    #[cfg(feature = "os-host")]
    let opts = &*crate::session::own_publication(engine, opts);
    match payload {
        Outbound::Bytes(bytes) => {
            engine.publish_on_wire_all(keyexpr, &wire_key(mapping), &bytes, opts)
        }
        #[cfg(all(
            feature = "zenoh-c-shared-memory",
            not(feature = "zenoh-c-no-unstable-api")
        ))]
        Outbound::Chunk(chunk) => wz_capi_port::SessionApi::publish_shm_on_wire_all(
            engine,
            keyexpr,
            &wire_key(mapping),
            wz_shm_host::shm_buffer::IssuedBuffer::into_send_handle(chunk),
            opts,
        ),
    }
}

/// Publish a Del on `keyexpr` over every face through the port, under the declared id when the
/// key was declared (`mapping`), as a put is ([`publish_outbound`]).
pub(crate) fn delete_outbound(
    engine: &crate::session::Engine,
    keyexpr: &str,
    mapping: Option<wz_session_core::wire_id::ExprId>,
    opts: &wz_session_core::publish_options::PublishOptions,
) -> Result<usize, wz_capi_port::FanoutError> {
    #[cfg(feature = "os-host")]
    let opts = &*crate::session::own_publication(engine, opts);
    engine.publish_on_wire_all(keyexpr, &wire_key(mapping), &[], opts)
}

/// Build a payload from a NUL-terminated string (zenoh-c
/// `z_bytes_from_static_str`).
///
/// # Safety
/// `this_` must be valid and writable; `str_` must be NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn z_bytes_from_static_str(
    this_: *mut z_owned_bytes_t,
    str_: *const c_char,
) -> ZResult {
    guarded(|| {
        if this_.is_null() || str_.is_null() {
            return Z_ENULL;
        }
        unsafe { *this_ = z_owned_bytes_t::null_value() };
        // SAFETY: the caller's contract.
        let Ok(text) = (unsafe { CStr::from_ptr(str_) }).to_str() else {
            return Z_EPARSE;
        };
        let handle = BytesState::whole(text.as_bytes().to_vec()).into_handle();
        unsafe { *this_ = z_owned_bytes_t::from_handle(handle) };
        Z_OK
    })
}

/// Build a payload by COPYING a NUL-terminated string (zenoh-c
/// `z_bytes_copy_from_str`).
///
/// The sibling of [`z_bytes_from_static_str`], and here the two are the same
/// implementation because wz copies either way — see the module note for why the
/// static contract cannot be honoured on this side.
///
/// # Safety
/// `this_` must be valid and writable; `str_` must be NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn z_bytes_copy_from_str(
    this_: *mut z_owned_bytes_t,
    str_: *const c_char,
) -> ZResult {
    // SAFETY: the caller's contract, delegated.
    unsafe { z_bytes_from_static_str(this_, str_) }
}

/// Build a payload by TAKING OWNERSHIP of a caller buffer (zenoh-c
/// `z_bytes_from_buf`).
///
/// The payload IS the caller's buffer, read in place, and the caller's `deleter` runs when the
/// last holder of the payload lets go of it (the payload dropped, or a put that consumed it
/// finished): zenoh-c's contract, which a program that counts its deleter's calls reads
/// (`z_api_payload_test`: none before the drop, one after). Ownership transfer is still
/// unconditional: on a path that builds no payload over the buffer (a null out-param, a null
/// buffer) the deleter runs at once, so the caller's buffer is never leaked. The sibling
/// `wz-capi-pico` copies and runs its deleter at once; its own contract differs.
///
/// # Safety
/// `this_` must be valid and writable; `data` must be null or point at `len`
/// readable bytes that stay readable until the deleter has run; `deleter` must be null or a
/// valid C function pointer, and owns `data` after this call.
#[no_mangle]
pub unsafe extern "C" fn z_bytes_from_buf(
    this_: *mut z_owned_bytes_t,
    data: *mut u8,
    len: usize,
    deleter: Option<unsafe extern "C" fn(*mut c_void, *mut c_void)>,
    context: *mut c_void,
) -> ZResult {
    // Kept apart from the payload's own handling of the deleter: the one path that builds the
    // payload hands the deleter to it, every other path releases the buffer here.
    let mut deleter_owned_by_payload = false;
    let rc = guarded(|| {
        if this_.is_null() {
            return Z_ENULL;
        }
        unsafe { *this_ = z_owned_bytes_t::null_value() };
        // A null buffer with a non-zero length is the caller's error; a null
        // buffer with length 0 is the legitimate empty payload.
        if data.is_null() {
            if len != 0 {
                return Z_ENULL;
            }
            unsafe { install_payload(this_, Vec::new()) };
            return Z_OK;
        }
        // SAFETY: the caller's contract — `len` readable bytes at `data`, kept until the
        // deleter has run, which the payload now does.
        let buf = unsafe { ExternalBuf::new(data as *const u8, len, deleter, context) };
        deleter_owned_by_payload = true;
        unsafe { install_external(this_, buf) };
        Z_OK
    });
    if !deleter_owned_by_payload {
        // SAFETY: the caller's contract — the deleter owns `data`.
        unsafe { release_unused(data as *mut c_void, deleter, context) };
    }
    rc
}

/// Deep-copy a payload (zenoh-c `z_bytes_clone`).
///
/// # Safety
/// `dst` must be valid and writable; `this_` must be null or a valid loaned
/// bytes.
#[no_mangle]
pub unsafe extern "C" fn z_bytes_clone(dst: *mut z_owned_bytes_t, this_: *const z_loaned_bytes_t) {
    let _ = guarded(|| {
        if dst.is_null() {
            return Z_ENULL;
        }
        unsafe { *dst = z_owned_bytes_t::null_value() };
        // SAFETY: the caller's contract.
        let Some(source) = (unsafe { bytes_state(this_) }) else {
            // Upstream returns void here, so a null source leaves the gravestone
            // already written above rather than reporting anything.
            return Z_ENULL;
        };
        // An owned payload is cloned by reference (upstream's `ZBytes` clone is one): the
        // bytes are copied once, into the share the source keeps, and every clone after
        // that is a count. A payload held another way is copied as one slice, as before.
        // A heap with no room for the copy leaves the gravestone.
        let state = match source.share() {
            Some(shared) => BytesState::of(shared),
            None => match heap_copy(&source.payload) {
                Some(copy) => BytesState::whole(copy),
                None => return Z_EINVAL,
            },
        };
        let handle = state.into_handle();
        unsafe { *dst = z_owned_bytes_t::from_handle(handle) };
        Z_OK
    });
}

/// Borrow a payload (zenoh-c `z_bytes_loan`).
///
/// # Safety
/// `this_` must be null or a valid owned bytes.
#[no_mangle]
pub unsafe extern "C" fn z_bytes_loan(this_: *const z_owned_bytes_t) -> *const z_loaned_bytes_t {
    this_ as *const z_loaned_bytes_t
}

/// Mutably borrow a payload (zenoh-c `z_bytes_loan_mut`).
///
/// # Safety
/// `this_` must be null or a valid owned bytes.
#[no_mangle]
pub unsafe extern "C" fn z_bytes_loan_mut(this_: *mut z_owned_bytes_t) -> *mut z_loaned_bytes_t {
    this_ as *mut z_loaned_bytes_t
}

/// The payload's length in bytes (zenoh-c `z_bytes_len`).
///
/// # Safety
/// `this_` must be null or a valid loaned bytes.
#[no_mangle]
pub unsafe extern "C" fn z_bytes_len(this_: *const z_loaned_bytes_t) -> usize {
    crate::ffi::guard_val(0, || {
        // SAFETY: the caller's contract.
        unsafe { bytes_slice(this_) }.map_or(0, <[u8]>::len)
    })
}

/// `true` iff the owned bytes holds a live payload (zenoh-c
/// `z_internal_bytes_check`).
///
/// # Safety
/// `this_` must be null or a valid owned bytes.
#[no_mangle]
pub unsafe extern "C" fn z_internal_bytes_check(this_: *const z_owned_bytes_t) -> bool {
    crate::ffi::guard_val(false, || {
        // SAFETY: the caller's contract.
        !this_.is_null() && !unsafe { (*this_).handle }.is_null()
    })
}

/// Zero an owned bytes (zenoh-c `z_internal_bytes_null`).
///
/// # Safety
/// `this_` must be null or a valid, writable owned bytes.
#[no_mangle]
pub unsafe extern "C" fn z_internal_bytes_null(this_: *mut z_owned_bytes_t) {
    if !this_.is_null() {
        // SAFETY: the caller's contract.
        unsafe { *this_ = z_owned_bytes_t::null_value() };
    }
}

/// Construct the empty payload (zenoh-c `z_bytes_empty`).
///
/// # Safety
/// `this_` must be null or valid and writable.
#[no_mangle]
pub unsafe extern "C" fn z_bytes_empty(this_: *mut z_owned_bytes_t) {
    if this_.is_null() {
        return;
    }
    let handle = BytesState::whole(Vec::new()).into_handle();
    // SAFETY: the caller's contract.
    unsafe { *this_ = z_owned_bytes_t::from_handle(handle) };
}

/// Copy the payload into an owned string (zenoh-c `z_bytes_to_string`).
///
/// The bytes ARE validated as UTF-8 (R3061): a payload that is not text is refused with
/// `Z_EINVAL` and `dst` left as the gravestone, which is what the real library does
/// (`z_bytes_to_string` @ `Err(e) => {` writes `CStringOwned::gravestone()` and returns
/// `result::Z_EINVAL`). Until R3061 this function copied any bytes and said so was
/// deliberate, on the ground that upstream "prints a byte run with `%.*s`" and refusing
/// would make wz refuse a sample zenoh-c delivers. That premise was never measured, and the
/// measurement (one C program on both libraries, bytes `a 0xff 0xfe b`) is the opposite:
/// the real library answers `-1`, wz answered `0` with the four bytes. A program that
/// branches on the code, as upstream's examples do, took the success arm on wz for a
/// payload the real library calls an error. A program that wants the raw run reads it with
/// [`z_bytes_to_slice`], which takes any bytes on both.
///
/// An embedded NUL is valid UTF-8 and is copied, as on the real library; the string carries
/// bytes and a length.
///
/// # Safety
/// `this_` must be null or a valid loaned bytes; `dst` must be valid and
/// writable.
#[no_mangle]
pub unsafe extern "C" fn z_bytes_to_string(
    this_: *const z_loaned_bytes_t,
    dst: *mut z_owned_string_t,
) -> ZResult {
    guarded(|| {
        if dst.is_null() {
            return Z_ENULL;
        }
        // Initialised before any fallible work, so a caller that ignores the code
        // sees an empty string rather than a stale stack value.
        unsafe { *dst = z_owned_string_t::null_value() };
        // SAFETY: the caller's contract.
        let Some(bytes) = (unsafe { bytes_slice(this_) }) else {
            return Z_ENULL;
        };
        if std::str::from_utf8(bytes).is_err() {
            return Z_EINVAL;
        }
        unsafe { *dst = owned_string_from(bytes) };
        Z_OK
    })
}

/// Free a payload and reset it to its gravestone state (zenoh-c
/// `z_bytes_drop`).
///
/// # Safety
/// `this_` must be null or a valid moved bytes.
#[no_mangle]
pub unsafe extern "C" fn z_bytes_drop(this_: *mut z_moved_bytes_t) {
    // SAFETY: the caller's contract, delegated — `take_payload` nulls the slot,
    // so a double drop is a no-op.
    let _ = unsafe { take_payload(this_) };
}

// --- R311y539: the reader / writer / slice-iterator plane -------------------

/// Build a payload by COPYING a caller buffer (zenoh-c `z_bytes_copy_from_buf`).
///
/// The COPYING sibling of [`z_bytes_from_buf`]: no deleter, because the caller
/// keeps its buffer.
///
/// # Safety
/// `this_` must be valid and writable; `data` must be null or point at `len`
/// readable bytes.
#[no_mangle]
pub unsafe extern "C" fn z_bytes_copy_from_buf(
    this_: *mut z_owned_bytes_t,
    data: *const u8,
    len: usize,
) -> ZResult {
    guarded(|| {
        if this_.is_null() {
            return Z_ENULL;
        }
        unsafe { *this_ = z_owned_bytes_t::null_value() };
        let payload = if data.is_null() {
            if len != 0 {
                return Z_ENULL;
            }
            Vec::new()
        } else {
            // SAFETY: the caller's contract — `len` readable bytes at `data`.
            unsafe { std::slice::from_raw_parts(data, len) }.to_vec()
        };
        let handle = BytesState::whole(payload).into_handle();
        unsafe { *this_ = z_owned_bytes_t::from_handle(handle) };
        Z_OK
    })
}

// --- R311y568: the six remaining constructors + the emptiness predicate ------
//
// Every one is a symbol the real `libzenohc.so` defines and this cdylib did not,
// so a C program naming any of them failed at LINK time. They fall into three
// shapes and the file already has one of each: a COPY from a borrowed thing, a
// TAKE of a moved owned thing, and the static-buffer variant whose contract wz
// cannot honour and therefore copies (see the module note).

/// Install `payload` into `this_`, gravestoning it first.
///
/// The tail every constructor in this section shares. It exists because the
/// three-line `Box::into_raw` / `from_handle` sequence was already written out
/// five times in this file, and six more copies is where one of them ends up
/// missing the gravestone — which a caller who ignores the return code reads as
/// a live payload sitting on a stale stack value.
///
/// # Safety
/// `this_` must be non-null, valid and writable.
unsafe fn install_payload(this_: *mut z_owned_bytes_t, payload: Vec<u8>) {
    let handle = BytesState::whole(payload).into_handle();
    // SAFETY: the caller's contract.
    unsafe { *this_ = z_owned_bytes_t::from_handle(handle) };
}

/// [`install_payload`] for a payload that is the caller's own buffer, kept where it is.
///
/// # Safety
/// `this_` must be non-null, valid and writable.
unsafe fn install_external(this_: *mut z_owned_bytes_t, buf: ExternalBuf) {
    let handle = BytesState::of(Payload::External(std::sync::Arc::new(buf))).into_handle();
    // SAFETY: the caller's contract.
    unsafe { *this_ = z_owned_bytes_t::from_handle(handle) };
}

/// Hand a buffer back to the deleter its owner gave, on a path that built no payload over it.
///
/// # Safety
/// `deleter` must be null or a valid C function pointer that owns `data`.
unsafe fn release_unused(
    data: *mut c_void,
    deleter: Option<unsafe extern "C" fn(*mut c_void, *mut c_void)>,
    context: *mut c_void,
) {
    if let Some(free) = deleter {
        // SAFETY: upstream's contract — the deleter owns `data` from here, and an unwind across
        // the C boundary is UB, so it is caught.
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
            free(data, context);
        }));
    }
}

/// Build a payload by COPYING a loaned SLICE (zenoh-c
/// `z_bytes_copy_from_slice`).
///
/// # Safety
/// `this_` must be valid and writable; `slice` must be null or a valid loaned
/// slice.
#[no_mangle]
pub unsafe extern "C" fn z_bytes_copy_from_slice(
    this_: *mut z_owned_bytes_t,
    slice: *const crate::abi::z_loaned_slice_t,
) {
    let _ = guarded(|| {
        if this_.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        unsafe { *this_ = z_owned_bytes_t::null_value() };
        // A null slice yields the EMPTY payload rather than a gravestone:
        // upstream's signature returns `void`, so a caller has no way to learn
        // that construction failed and would go on to loan a dead value.
        // SAFETY: the caller's contract.
        let bytes = unsafe { crate::slice::loaned_slice_bytes(slice) }.unwrap_or(&[]);
        // SAFETY: `this_` is non-null and writable.
        unsafe { install_payload(this_, bytes.to_vec()) };
        Z_OK
    });
}

/// Build a payload by COPYING a loaned STRING (zenoh-c
/// `z_bytes_copy_from_string`).
///
/// # Safety
/// `this_` must be valid and writable; `str_` must be null or a valid loaned
/// string.
#[no_mangle]
pub unsafe extern "C" fn z_bytes_copy_from_string(
    this_: *mut z_owned_bytes_t,
    str_: *const crate::abi::z_loaned_string_t,
) {
    let _ = guarded(|| {
        if this_.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        unsafe { *this_ = z_owned_bytes_t::null_value() };
        // The string's own `len` EXCLUDES wz's trailing NUL (see
        // `crate::string`), so the payload is the text and not the terminator —
        // which is what upstream's `z_bytes_copy_from_string` puts on the wire.
        // SAFETY: the caller's contract.
        let bytes = unsafe { crate::string::loaned_string_bytes(str_) }.unwrap_or(&[]);
        // SAFETY: `this_` is non-null and writable.
        unsafe { install_payload(this_, bytes.to_vec()) };
        Z_OK
    });
}

/// Build a payload by CONSUMING an owned slice (zenoh-c `z_bytes_from_slice`).
///
/// # Safety
/// `this_` must be valid and writable; `slice` must be null or a valid moved
/// slice, which is consumed.
#[no_mangle]
pub unsafe extern "C" fn z_bytes_from_slice(
    this_: *mut z_owned_bytes_t,
    slice: *mut crate::abi::z_moved_slice_t,
) {
    let _ = guarded(|| {
        // The move is UNCONDITIONAL and happens first, so an early return still
        // consumes what upstream would have consumed — the same discipline
        // `z_bytes_from_buf` states for its deleter.
        // SAFETY: the caller's contract.
        let taken = unsafe { crate::slice::take_moved_slice(slice) };
        if this_.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        unsafe { *this_ = z_owned_bytes_t::null_value() };
        // SAFETY: `this_` is non-null and writable.
        unsafe { install_payload(this_, taken.unwrap_or_default()) };
        Z_OK
    });
}

/// Build a payload by CONSUMING an owned string (zenoh-c
/// `z_bytes_from_string`).
///
/// # Safety
/// `this_` must be valid and writable; `s` must be null or a valid moved string,
/// which is consumed.
#[no_mangle]
pub unsafe extern "C" fn z_bytes_from_string(
    this_: *mut z_owned_bytes_t,
    s: *mut crate::abi::z_moved_string_t,
) {
    let _ = guarded(|| {
        // Unconditional, for the reason given in `z_bytes_from_slice`.
        // SAFETY: the caller's contract.
        let taken = unsafe { crate::string::take_moved_string(s) };
        if this_.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        unsafe { *this_ = z_owned_bytes_t::null_value() };
        // SAFETY: `this_` is non-null and writable.
        unsafe { install_payload(this_, taken.unwrap_or_default()) };
        Z_OK
    });
}

/// Build a payload over a caller buffer with STATIC lifetime (zenoh-c
/// `z_bytes_from_static_buf`).
///
/// wz COPIES, exactly as [`z_bytes_from_static_str`] does and for the same
/// reason the module note gives: the wz payload path owns its bytes, so a
/// zero-copy borrow of the caller's buffer is not representable. The divergence
/// is a copy the caller does not pay for upstream and is unobservable through the
/// ABI — upstream's contract only PERMITS the borrow, it does not let the caller
/// detect one.
///
/// # Safety
/// `this_` must be valid and writable; `data` must be null or point at `len`
/// readable bytes that live for the program's duration.
#[no_mangle]
pub unsafe extern "C" fn z_bytes_from_static_buf(
    this_: *mut z_owned_bytes_t,
    data: *mut u8,
    len: usize,
) -> ZResult {
    // SAFETY: the caller's contract, delegated — a `'static` buffer is a valid
    // readable one, and the copying twin makes no further demand of it.
    unsafe { z_bytes_copy_from_buf(this_, data as *const u8, len) }
}

/// Build a payload by TAKING OWNERSHIP of a caller STRING (zenoh-c
/// `z_bytes_from_str`).
///
/// The string sibling of [`z_bytes_from_buf`], with the same discipline: the payload is the
/// caller's text, read in place, and the caller's `deleter` runs when the last holder of the
/// payload lets go of it; on a path that builds no payload it runs at once, so the buffer is
/// never leaked.
///
/// # Safety
/// `this_` must be valid and writable; `str_` must be null or NUL-terminated and stay
/// readable until the deleter has run; `deleter` must be null or a valid C function pointer,
/// and owns `str_` after this call.
#[no_mangle]
pub unsafe extern "C" fn z_bytes_from_str(
    this_: *mut z_owned_bytes_t,
    str_: *mut c_char,
    deleter: Option<unsafe extern "C" fn(*mut c_void, *mut c_void)>,
    context: *mut c_void,
) -> ZResult {
    let mut deleter_owned_by_payload = false;
    let rc = guarded(|| {
        if this_.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        unsafe { *this_ = z_owned_bytes_t::null_value() };
        if str_.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract — NUL-terminated, kept until the deleter has run.
        let len = unsafe { CStr::from_ptr(str_) }.to_bytes().len();
        // SAFETY: as above; the payload now owns the deleter.
        let buf = unsafe { ExternalBuf::new(str_ as *const u8, len, deleter, context) };
        deleter_owned_by_payload = true;
        // SAFETY: `this_` is non-null and writable.
        unsafe { install_external(this_, buf) };
        Z_OK
    });
    if !deleter_owned_by_payload {
        // SAFETY: the caller's contract — the deleter owns `str_`.
        unsafe { release_unused(str_ as *mut c_void, deleter, context) };
    }
    rc
}

/// `true` iff the payload carries no bytes (zenoh-c `z_bytes_is_empty`).
///
/// A gravestone reads as EMPTY, which is upstream's answer for a null loan and
/// the same convention [`crate::slice::z_slice_is_empty`] follows.
///
/// # Safety
/// `this_` must be null or a valid loaned bytes.
#[no_mangle]
pub unsafe extern "C" fn z_bytes_is_empty(this_: *const z_loaned_bytes_t) -> bool {
    crate::ffi::guard_val(true, || {
        // SAFETY: the caller's contract, delegated.
        unsafe { bytes_slice(this_) }.is_none_or(<[u8]>::is_empty)
    })
}

/// Borrow the payload as a contiguous VIEW slice, without copying (zenoh-c
/// `z_bytes_get_contiguous_view`).
///
/// ## A payload of several slices is refused, as upstream refuses it
///
/// Upstream fails (`Z_EINVAL`) when the `ZBytes` is a sequence of several buffers, because
/// there is no single run to point at, and `z_api_payload_test` holds a writer-built payload of
/// ten one-byte appends to that. wz keeps the bytes in one run but records the slice
/// boundaries ([`BytesState`]), and the boundaries are what "fragmented" means here: more than
/// one of them is the payload upstream would not give a view of. A caller that wants the
/// pieces asks [`z_bytes_get_slice_iterator`].
///
/// UNSTABLE-gated, as upstream gates it.
///
/// # Safety
/// `this_` must be null or a valid loaned bytes that outlives every use of the
/// view; `view` must be null or valid and writable.
#[cfg(not(feature = "zenoh-c-no-unstable-api"))]
#[no_mangle]
pub unsafe extern "C" fn z_bytes_get_contiguous_view(
    this_: *const z_loaned_bytes_t,
    view: *mut crate::abi::z_view_slice_t,
) -> ZResult {
    guarded(|| {
        if view.is_null() {
            return Z_ENULL;
        }
        // Gravestoned before any fallible work, so a caller that ignores the
        // code loans an empty view rather than a stale stack value.
        // SAFETY: the caller's contract.
        unsafe { *view = crate::abi::z_view_slice_t::null_value() };
        // SAFETY: the caller's contract, delegated.
        let Some(state) = (unsafe { bytes_state(this_) }) else {
            return Z_ENULL;
        };
        if state.bounds.as_slice().len() > 1 {
            return crate::result::Z_EINVAL;
        }
        let bytes: &[u8] = &state.payload;
        // A BORROW of the payload this crate owns — the caller's own
        // `z_owned_bytes_t` is what keeps it alive, which is upstream's contract
        // for this view too.
        // SAFETY: as above.
        unsafe { *view = crate::slice::view_slice_over(bytes) };
        Z_OK
    })
}

/// Copy the payload into an owned SLICE (zenoh-c `z_bytes_to_slice`) — the
/// bytes-shaped twin of [`z_bytes_to_string`].
///
/// # Safety
/// `this_` must be null or a valid loaned bytes; `dst` must be valid and
/// writable.
#[no_mangle]
pub unsafe extern "C" fn z_bytes_to_slice(
    this_: *const z_loaned_bytes_t,
    dst: *mut crate::abi::z_owned_slice_t,
) -> ZResult {
    guarded(|| {
        if dst.is_null() {
            return Z_ENULL;
        }
        // Initialised before any fallible work, so a caller that ignores the
        // code sees an empty slice rather than a stale stack value.
        unsafe { *dst = crate::abi::z_owned_slice_t::null_value() };
        // SAFETY: the caller's contract.
        let Some(bytes) = (unsafe { bytes_slice(this_) }) else {
            return Z_ENULL;
        };
        unsafe { *dst = crate::slice::owned_slice_from(bytes) };
        Z_OK
    })
}

/// A cursor over a payload (zenoh-c `z_bytes_reader_t`, 24 bytes).
///
/// Returned BY VALUE into a C stack slot and never dropped — upstream exports no
/// `z_bytes_reader_drop` — so this must own nothing. It BORROWS the payload it
/// was built from, and the C program's own `z_owned_bytes_t` is what keeps that
/// alive. Only the SIZE is ABI; C never inspects the fields, it only takes the
/// address.
#[repr(C)]
pub struct z_bytes_reader_t {
    pub(crate) ptr: *const u8,
    pub(crate) len: usize,
    pub(crate) pos: usize,
}

const _: () = {
    assert!(std::mem::size_of::<z_bytes_reader_t>() == 24);
    assert!(std::mem::align_of::<z_bytes_reader_t>() == 8);
};

/// Build a reader over a payload (zenoh-c `z_bytes_get_reader`).
///
/// # Safety
/// `data` must be null or a valid loaned bytes that outlives every use of the
/// returned reader.
#[no_mangle]
pub unsafe extern "C" fn z_bytes_get_reader(data: *const z_loaned_bytes_t) -> z_bytes_reader_t {
    // SAFETY: the caller's contract, delegated.
    let bytes = unsafe { bytes_slice(data) }.unwrap_or(&[]);
    z_bytes_reader_t {
        ptr: bytes.as_ptr(),
        len: bytes.len(),
        pos: 0,
    }
}

/// Read up to `len` bytes out of a reader, returning how many were copied
/// (zenoh-c `z_bytes_reader_read`).
///
/// # Safety
/// `this_` must be null or a valid reader whose payload is still alive; `dst`
/// must be null or writable for `len` bytes.
#[no_mangle]
pub unsafe extern "C" fn z_bytes_reader_read(
    this_: *mut z_bytes_reader_t,
    dst: *mut u8,
    len: usize,
) -> usize {
    crate::ffi::guard_val(0, || {
        if this_.is_null() || dst.is_null() || len == 0 {
            return 0;
        }
        // SAFETY: the caller's contract.
        let reader = unsafe { &mut *this_ };
        if reader.ptr.is_null() || reader.pos >= reader.len {
            return 0;
        }
        let n = len.min(reader.len - reader.pos);
        // SAFETY: `n` bytes remain in the borrowed payload and `dst` is writable
        // for `len >= n`.
        unsafe { std::ptr::copy_nonoverlapping(reader.ptr.add(reader.pos), dst, n) };
        reader.pos += n;
        n
    })
}

/// How many bytes the reader has NOT yet handed out (zenoh-c
/// `z_bytes_reader_remaining`).
///
/// # Safety
/// `this_` must be null or a valid reader whose payload is still alive.
#[no_mangle]
pub unsafe extern "C" fn z_bytes_reader_remaining(this_: *const z_bytes_reader_t) -> usize {
    crate::ffi::guard_val(0, || {
        if this_.is_null() {
            return 0;
        }
        // SAFETY: the caller's contract.
        let reader = unsafe { &*this_ };
        reader.len.saturating_sub(reader.pos)
    })
}

/// The reader's current offset (zenoh-c `z_bytes_reader_tell`).
///
/// `int64_t` upstream, and a payload past `i64::MAX` cannot exist in an address
/// space, so the conversion is total in practice; it saturates rather than
/// wrapping so the failure would be a stuck cursor rather than a negative one.
///
/// # Safety
/// `this_` must be null or a valid reader.
#[no_mangle]
pub unsafe extern "C" fn z_bytes_reader_tell(this_: *const z_bytes_reader_t) -> i64 {
    crate::ffi::guard_val(0, || {
        if this_.is_null() {
            return 0;
        }
        // SAFETY: the caller's contract.
        i64::try_from(unsafe { &*this_ }.pos).unwrap_or(i64::MAX)
    })
}

/// Move the reader's cursor (zenoh-c `z_bytes_reader_seek`).
///
/// `origin` follows C's `fseek`: `SEEK_SET` (0) from the start, `SEEK_CUR` (1)
/// from the current position, `SEEK_END` (2) from the end. Seeking OUT of the
/// payload is refused with `Z_EINVAL` and leaves the cursor untouched, which is
/// upstream's behaviour — a reader left past its end would make
/// [`z_bytes_reader_remaining`] and [`z_bytes_reader_read`] disagree about
/// whether anything is left.
///
/// # Safety
/// `this_` must be null or a valid reader.
#[no_mangle]
pub unsafe extern "C" fn z_bytes_reader_seek(
    this_: *mut z_bytes_reader_t,
    offset: i64,
    origin: c_int,
) -> ZResult {
    /// C `SEEK_SET`.
    const SEEK_SET: c_int = 0;
    /// C `SEEK_CUR`.
    const SEEK_CUR: c_int = 1;
    /// C `SEEK_END`.
    const SEEK_END: c_int = 2;
    guarded(|| {
        if this_.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        let reader = unsafe { &mut *this_ };
        // The arithmetic runs in `i64` precisely so an out-of-range seek is
        // DETECTED rather than wrapping into a plausible `usize`.
        let base = match origin {
            SEEK_SET => 0i64,
            SEEK_CUR => i64::try_from(reader.pos).unwrap_or(i64::MAX),
            SEEK_END => i64::try_from(reader.len).unwrap_or(i64::MAX),
            _ => return Z_EINVAL,
        };
        let Some(target) = base.checked_add(offset) else {
            return Z_EINVAL;
        };
        let Ok(target) = usize::try_from(target) else {
            return Z_EINVAL;
        };
        if target > reader.len {
            return Z_EINVAL;
        }
        reader.pos = target;
        Z_OK
    })
}

/// A cursor over a payload's SLICES (zenoh-c `z_bytes_slice_iterator_t`, 24
/// bytes). Borrowing and never dropped, like [`z_bytes_reader_t`].
#[repr(C)]
pub struct z_bytes_slice_iterator_t {
    pub(crate) state: *const c_void,
    pub(crate) index: usize,
    pub(crate) _reserved: usize,
}

const _: () = {
    assert!(std::mem::size_of::<z_bytes_slice_iterator_t>() == 24);
    assert!(std::mem::align_of::<z_bytes_slice_iterator_t>() == 8);
};

/// Build a slice iterator over a payload (zenoh-c
/// `z_bytes_get_slice_iterator`).
///
/// # Safety
/// `this_` must be null or a valid loaned bytes that outlives the iterator.
#[no_mangle]
pub unsafe extern "C" fn z_bytes_get_slice_iterator(
    this_: *const z_loaned_bytes_t,
) -> z_bytes_slice_iterator_t {
    let state = if this_.is_null() {
        std::ptr::null()
    } else {
        // SAFETY: the caller's contract.
        unsafe { (*this_).handle as *const c_void }
    };
    z_bytes_slice_iterator_t {
        state,
        index: 0,
        _reserved: 0,
    }
}

/// Advance a slice iterator, writing the next slice into `slice` and returning
/// whether there was one (zenoh-c `z_bytes_slice_iterator_next`).
///
/// The slice written is a VIEW borrowing the payload, so it must not outlive it
/// — upstream's own `z_bytes.c` reads it and drops it within the loop body.
///
/// # Safety
/// `this_` must be null or a valid iterator whose payload is still alive;
/// `slice` must be null or valid and writable.
#[no_mangle]
pub unsafe extern "C" fn z_bytes_slice_iterator_next(
    this_: *mut z_bytes_slice_iterator_t,
    slice: *mut crate::abi::z_view_slice_t,
) -> bool {
    crate::ffi::guard_val(false, || {
        if this_.is_null() || slice.is_null() {
            return false;
        }
        // SAFETY: the caller's contract.
        let it = unsafe { &mut *this_ };
        if it.state.is_null() {
            return false;
        }
        // SAFETY: a live `BytesState` the iterator borrows from its payload.
        let state = unsafe { &*(it.state as *const BytesState) };
        let Some(bytes) = state.slice(it.index) else {
            return false;
        };
        it.index += 1;
        // SAFETY: the caller's contract — `slice` is writable.
        unsafe { *slice = crate::slice::view_slice_over(bytes) };
        true
    })
}

/// Behind a `z_owned_bytes_writer_t` / `ze_owned_serializer_t`: the accumulating
/// buffer and the slice boundaries it will hand the finished payload.
///
/// One type for both, and that is an ABI fact rather than a convenience:
/// upstream's serializer wraps a writer at offset 0, so a program is free to
/// hand one to the other's functions. Two handle representations would corrupt
/// memory the first time it did.
pub(crate) struct WriterState {
    /// Bytes written so far.
    pub(crate) buf: Vec<u8>,
    /// End offsets of the slices SEALED by `z_bytes_writer_append`. Bytes past
    /// the last one are the still-open run `write_all` extends.
    pub(crate) sealed: Vec<usize>,
}

impl WriterState {
    pub(crate) fn new_empty() -> Self {
        Self {
            buf: Vec::new(),
            sealed: Vec::new(),
        }
    }

    /// Seal the currently open run, if any — what `append` does before adding
    /// the appended payload's own slices.
    fn seal(&mut self) {
        let open_from = self.sealed.last().copied().unwrap_or(0);
        if self.buf.len() > open_from {
            self.sealed.push(self.buf.len());
        }
    }

    /// The finished payload: any still-open run becomes a final slice.
    pub(crate) fn finish(mut self) -> BytesState {
        self.seal();
        BytesState::from_parts(Payload::Owned(self.buf), self.sealed)
    }
}

/// The buffer as storage of the format's rules: it grows, so it takes every write.
impl Sink for WriterState {
    type Refusal = core::convert::Infallible;

    fn put(&mut self, bytes: &[u8]) -> Result<(), Self::Refusal> {
        self.buf.extend_from_slice(bytes);
        Ok(())
    }

    fn reserve(&mut self, n: usize) {
        self.buf.reserve(n);
    }
}

/// What a writer's handle holds: its buffer under the quota it was made with. A serializer is
/// made under the process's quota of serialized bytes (`SERIALIZE_QUOTA_BYTES`), which every
/// write through it is held to, the writer's doors among them, and a plain writer under none.
pub(crate) type HeldWriter = Quota<WriterState>;

/// The code a write the writer refused answers: zenoh-c's writer answers a write it could not make
/// with `Z_EIO` (zenoh-c 1.10.2 `src/zbytes.rs`, `z_bytes_writer_write_all`:
/// `Err(_) => Z_EIO,`), and a write past the quota is one it cannot make. The buffer refuses
/// nothing, so a build whose serializers keep no quota has no refusal to answer.
pub(crate) fn refusal_code(refused: QuotaExceeded<core::convert::Infallible>) -> ZResult {
    match refused {
        #[cfg(feature = "serialize-quota")]
        QuotaExceeded::Past { .. } => Z_EIO,
        QuotaExceeded::Inner(never) => match never {},
    }
}

/// Read the [`HeldWriter`] behind a loaned writer / serializer.
///
/// # Safety
/// `handle` must be null or a live `Box::into_raw::<HeldWriter>` pointer.
pub(crate) unsafe fn writer_state<'a>(handle: Handle) -> Option<&'a mut HeldWriter> {
    if handle.is_null() {
        return None;
    }
    // SAFETY: the caller's contract. The C closure contract makes a writer
    // single-owner: it is reached only through the one `z_owned_bytes_writer_t`
    // the caller stack-allocated.
    Some(unsafe { &mut *(handle as *mut HeldWriter) })
}

/// Construct an empty writer (zenoh-c `z_bytes_writer_empty`).
///
/// # Safety
/// `this_` must be null or valid and writable.
#[no_mangle]
pub unsafe extern "C" fn z_bytes_writer_empty(
    this_: *mut crate::abi::z_owned_bytes_writer_t,
) -> ZResult {
    guarded(|| {
        if this_.is_null() {
            return Z_ENULL;
        }
        let handle = Box::into_raw(Box::new(Quota::unbounded(WriterState::new_empty()))) as Handle;
        // SAFETY: the caller's contract.
        unsafe { *this_ = crate::abi::z_owned_bytes_writer_t::from_handle(handle) };
        Z_OK
    })
}

/// Borrow a writer mutably (zenoh-c `z_bytes_writer_loan_mut`).
///
/// # Safety
/// `this_` must be null or a valid owned writer.
#[no_mangle]
pub unsafe extern "C" fn z_bytes_writer_loan_mut(
    this_: *mut crate::abi::z_owned_bytes_writer_t,
) -> *mut crate::abi::z_loaned_bytes_writer_t {
    this_ as *mut crate::abi::z_loaned_bytes_writer_t
}

/// Borrow a writer (zenoh-c `z_bytes_writer_loan`).
///
/// # Safety
/// `this_` must be null or a valid owned writer.
#[no_mangle]
pub unsafe extern "C" fn z_bytes_writer_loan(
    this_: *const crate::abi::z_owned_bytes_writer_t,
) -> *const crate::abi::z_loaned_bytes_writer_t {
    this_ as *const crate::abi::z_loaned_bytes_writer_t
}

/// Append raw bytes to the writer's OPEN run (zenoh-c
/// `z_bytes_writer_write_all`).
///
/// Two consecutive `write_all` calls produce ONE slice, which is upstream's
/// behaviour and what `z_bytes.c`'s reader section depends on: it writes 3 bytes
/// then 2 and reads all 5 back in a single `z_bytes_reader_read`.
///
/// # Safety
/// `this_` must be null or a valid loaned writer; `src` must be null or point at
/// `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn z_bytes_writer_write_all(
    this_: *mut crate::abi::z_loaned_bytes_writer_t,
    src: *const u8,
    len: usize,
) -> ZResult {
    guarded(|| {
        if this_.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        let handle = unsafe { (*this_).handle };
        let Some(state) = (unsafe { writer_state(handle) }) else {
            return Z_ENULL;
        };
        if len == 0 {
            return Z_OK;
        }
        if src.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract — `len` readable bytes at `src`.
        match state.put(unsafe { std::slice::from_raw_parts(src, len) }) {
            Ok(()) => Z_OK,
            Err(past) => refusal_code(past),
        }
    })
}

/// Append a whole payload as its own SLICE (zenoh-c `z_bytes_writer_append`),
/// consuming it.
///
/// The slice boundary is the point of this call as distinct from
/// [`z_bytes_writer_write_all`] — `z_bytes.c` appends three payloads and then
/// iterates the result expecting three slices back.
///
/// # Safety
/// `this_` must be null or a valid loaned writer; `bytes` must be null or a
/// valid moved bytes, which is consumed.
#[no_mangle]
pub unsafe extern "C" fn z_bytes_writer_append(
    this_: *mut crate::abi::z_loaned_bytes_writer_t,
    bytes: *mut z_moved_bytes_t,
) -> ZResult {
    guarded(|| {
        // Consume the moved payload FIRST and on every path, matching upstream's
        // unconditional ownership transfer: a path that skipped it would leak
        // the caller's payload.
        // SAFETY: the caller's contract.
        let taken = unsafe { take_payload_state(bytes) };
        if this_.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        let handle = unsafe { (*this_).handle };
        let Some(state) = (unsafe { writer_state(handle) }) else {
            return Z_ENULL;
        };
        let Some(incoming) = taken else {
            return Z_ENULL;
        };
        let appended = state.take_with(incoming.payload.len(), |state| {
            state.seal();
            let base = state.buf.len();
            state.buf.extend_from_slice(&incoming.payload);
            // The appended payload's OWN slice arrangement is preserved, so
            // appending a three-slice payload adds three slices rather than one.
            for end in incoming.bounds.as_slice() {
                state.sealed.push(base + end);
            }
            Ok(())
        });
        match appended {
            Ok(()) => Z_OK,
            Err(past) => refusal_code(past),
        }
    })
}

/// Take the whole [`BytesState`] out of a MOVED bytes, leaving a gravestone.
///
/// The slice-aware sibling of [`take_payload`], which discards the boundaries
/// because its callers (`z_put`) want one contiguous run.
///
/// # Safety
/// `moved` must be null or a valid moved bytes.
pub(crate) unsafe fn take_payload_state(moved: *mut z_moved_bytes_t) -> Option<BytesState> {
    if moved.is_null() {
        return None;
    }
    // SAFETY: the caller's contract.
    let handle = unsafe { (*moved)._this.handle };
    if handle.is_null() {
        return None;
    }
    // SAFETY: a live `Box<BytesState>` this crate leaked; reclaimed here.
    let state = unsafe { Box::from_raw(handle as *mut BytesState) };
    unsafe { (*moved)._this = z_owned_bytes_t::null_value() };
    Some(*state)
}

/// Finish a writer into a payload (zenoh-c `z_bytes_writer_finish`), consuming
/// the writer.
///
/// # Safety
/// `this_` must be null or a valid moved writer; `bytes` must be null or valid
/// and writable.
#[no_mangle]
pub unsafe extern "C" fn z_bytes_writer_finish(
    this_: *mut crate::abi::z_moved_bytes_writer_t,
    bytes: *mut z_owned_bytes_t,
) {
    let _ = guarded(|| {
        if !bytes.is_null() {
            // SAFETY: the caller's contract.
            unsafe { *bytes = z_owned_bytes_t::null_value() };
        }
        // SAFETY: the caller's contract, delegated — the slot is nulled, so a
        // later `z_bytes_writer_drop` is a no-op.
        let Some(state) = (unsafe { take_writer(this_) }) else {
            return Z_ENULL;
        };
        if bytes.is_null() {
            return Z_ENULL;
        }
        let handle = Box::into_raw(Box::new(state.into_inner().finish())) as Handle;
        // SAFETY: the caller's contract.
        unsafe { *bytes = z_owned_bytes_t::from_handle(handle) };
        Z_OK
    });
}

/// Reclaim the [`HeldWriter`] behind a moved writer, nulling the slot.
///
/// # Safety
/// `moved` must be null or a valid moved writer.
pub(crate) unsafe fn take_writer(
    moved: *mut crate::abi::z_moved_bytes_writer_t,
) -> Option<HeldWriter> {
    if moved.is_null() {
        return None;
    }
    // SAFETY: the caller's contract.
    let handle = unsafe { (*moved)._this.handle };
    if handle.is_null() {
        return None;
    }
    // SAFETY: a live `Box<HeldWriter>` this crate leaked.
    let state = unsafe { Box::from_raw(handle as *mut HeldWriter) };
    unsafe { (*moved)._this = crate::abi::z_owned_bytes_writer_t::null_value() };
    Some(*state)
}

/// Free a writer (zenoh-c `z_bytes_writer_drop`).
///
/// # Safety
/// `this_` must be null or a valid moved writer.
#[no_mangle]
pub unsafe extern "C" fn z_bytes_writer_drop(this_: *mut crate::abi::z_moved_bytes_writer_t) {
    // SAFETY: the caller's contract, delegated — `take_writer` nulls the slot.
    let _ = unsafe { take_writer(this_) };
}

/// `true` iff the owned writer holds a live state (zenoh-c
/// `z_internal_bytes_writer_check`).
///
/// # Safety
/// `this_` must be null or a valid owned writer.
#[no_mangle]
pub unsafe extern "C" fn z_internal_bytes_writer_check(
    this_: *const crate::abi::z_owned_bytes_writer_t,
) -> bool {
    crate::ffi::guard_val(false, || {
        // SAFETY: the caller's contract.
        !this_.is_null() && !unsafe { (*this_).handle }.is_null()
    })
}

/// Zero an owned writer (zenoh-c `z_internal_bytes_writer_null`).
///
/// # Safety
/// `this_` must be null or a valid, writable owned writer.
#[no_mangle]
pub unsafe extern "C" fn z_internal_bytes_writer_null(
    this_: *mut crate::abi::z_owned_bytes_writer_t,
) {
    if !this_.is_null() {
        // SAFETY: the caller's contract.
        unsafe { *this_ = crate::abi::z_owned_bytes_writer_t::null_value() };
    }
}

/// R3124 -- a payload that arrived as several slices kept apart is several slices to the C
/// iterator, each the page it lies in, as upstream's `z_bytes_slice_iterator` walks a `ZBytes`
/// built from a `ZBuf`. Only the tokio engine reads into storage a payload shares
/// (`wz-session-core`'s `rx-shared-bytes`, which its runtime turns on); the cooperative engine
/// hands a payload up owned, so it keeps no slices apart to iterate.
#[cfg(all(test, feature = "engine-tokio"))]
mod received_slices_tests {
    use super::*;
    use std::sync::Arc;
    use wz_session_core::link::{RxBytes, RxStorage};

    struct Page(Vec<u8>);

    impl RxStorage for Page {
        fn as_slice(&self) -> &[u8] {
            &self.0
        }
    }

    fn page(bytes: &[u8]) -> (Arc<dyn RxStorage>, RxBytes) {
        let storage: Arc<dyn RxStorage> = Arc::new(Page(bytes.to_vec()));
        let whole = RxBytes::shared(storage.clone(), 0..bytes.len()).expect("the whole page");
        (storage, whole)
    }

    #[test]
    fn a_payload_of_two_received_slices_iterates_as_two_pages() {
        let (first, a) = page(b"abc");
        let (second, b) = page(b"de");
        let state = BytesState::of(Payload::Shared(RxBytes::sliced(vec![a, b])));

        assert_eq!(
            state.bounds.as_slice(),
            [3, 5],
            "two slices, ending where each ends"
        );
        assert_eq!(
            state.slice(0).expect("a first slice").as_ptr(),
            first.as_slice().as_ptr(),
            "the first slice IS its page"
        );
        assert_eq!(
            state.slice(1).expect("a second slice").as_ptr(),
            second.as_slice().as_ptr(),
            "and so is the second"
        );
        assert!(state.slice(2).is_none(), "there are two");
        assert_eq!(&*state.payload, b"abcde", "read as one run, the two joined");
    }

    #[test]
    fn a_payload_of_one_received_slice_is_one_slice() {
        let (storage, one) = page(b"abc");
        let state = BytesState::of(Payload::Shared(one));
        assert_eq!(state.bounds.as_slice(), [3]);
        assert_eq!(
            state.slice(0).expect("the slice").as_ptr(),
            storage.as_slice().as_ptr()
        );
        assert!(state.slice(1).is_none());
    }

    /// Releasing a kept state is what resetting it to the empty payload is: nothing left of the
    /// payload or its boundaries, a copy made for sharing let go, and the frame the payload
    /// shared no longer held by it, whichever shape the payload had.
    #[test]
    fn releasing_a_kept_state_leaves_what_resetting_to_empty_leaves() {
        let (first, a) = page(b"abc");
        let (_second, b) = page(b"de");
        let shapes: [Payload; 3] = [
            Payload::Shared(RxBytes::sliced(vec![a, b])),
            Payload::Shared(page(b"fghi").1),
            Payload::Owned(b"owned".to_vec()),
        ];
        let mut released = BytesState::of(Payload::Owned(Vec::new()));
        let mut reset = BytesState::of(Payload::Owned(Vec::new()));
        for shape in shapes {
            released.reset(shape.clone());
            reset.reset(shape);
            // A copy for sharing, made while the callback runs, as `z_bytes_clone` makes one.
            let _ = released.share();
            released.release();
            reset.reset(Payload::Owned(Vec::new()));
            assert_eq!(released.bounds, reset.bounds);
            assert_eq!(released.bounds.as_slice(), [] as [usize; 0]);
            assert!(released.payload.is_empty());
            assert!(
                released.share.get().is_none(),
                "a copy for sharing is let go"
            );
        }
        assert_eq!(
            std::sync::Arc::strong_count(&first),
            1,
            "the frame goes back when the state lets go"
        );
    }

    /// A payload known to be one run resets a kept state to what a reset that finds the run
    /// itself gives, for a run of any length and an empty one, from every state before.
    #[test]
    fn resetting_a_known_single_run_equals_resetting_and_finding_it() {
        let mut known = BytesState::of(Payload::Owned(Vec::new()));
        let mut found = BytesState::of(Payload::Owned(Vec::new()));
        let two = || {
            let (_, a) = page(b"abc");
            let (_, b) = page(b"de");
            Payload::Shared(RxBytes::sliced(vec![a, b]))
        };
        let one = |text: &[u8]| Payload::Shared(page(text).1);
        let steps: [(Payload, Option<usize>); 6] = [
            (one(b"fghi"), Some(4)),
            (one(b""), Some(0)),
            (two(), None),
            (one(b"x"), Some(1)),
            (one(&[7u8; 300]), Some(300)),
            (one(b"yz"), Some(2)),
        ];
        for (payload, single) in steps {
            match single {
                Some(len) => known.reset_single(payload.clone(), len),
                None => known.reset(payload.clone()),
            }
            found.reset(payload);
            assert_eq!(known.bounds, found.bounds);
            assert_eq!(known.payload.len(), found.payload.len());
            assert!(known.share.get().is_none());
        }
    }

    #[test]
    fn refilling_bounds_leaves_exactly_the_new_payloads_boundaries() {
        let (_, a) = page(b"abc");
        let (_, b) = page(b"de");
        let two = Payload::Shared(RxBytes::sliced(vec![a, b]));
        let (_, c) = page(b"fghi");
        let one = Payload::Shared(c);
        let empty = Payload::Shared(RxBytes::sliced(Vec::new()));

        // Every order of the three, from every state the boundaries can be in.
        let mut bounds = Bounds::Empty;
        for payload in [&two, &one, &empty, &one, &two, &empty, &two, &one, &one] {
            BytesState::fill_bounds(payload, &mut bounds);
            let mut expected = Vec::new();
            let mut end = 0;
            if let Payload::Shared(bytes) = payload {
                for slice in bytes.slices() {
                    end += slice.len();
                    expected.push(end);
                }
            }
            assert_eq!(bounds.as_slice(), expected.as_slice());
        }
    }
}

#[cfg(test)]
mod writer_tests {
    use super::*;

    /// The three-append payload iterates as THREE slices, and the two-write one
    /// as ONE. That pair is the whole reason [`BytesState::bounds`] exists: a
    /// collapsed arrangement passes every length and string check and still
    /// makes upstream's `z_bytes.c` print one line where it prints three.
    #[test]
    fn appends_are_separate_slices_and_consecutive_writes_are_one() {
        // SAFETY: every pointer below is a live local this test owns.
        unsafe {
            let mut writer = crate::abi::z_owned_bytes_writer_t::null_value();
            assert_eq!(z_bytes_writer_empty(&mut writer), Z_OK);
            let w = z_bytes_writer_loan_mut(&mut writer);
            let src = [0u8, 1, 2, 3, 4];
            assert_eq!(z_bytes_writer_write_all(w, src.as_ptr(), 3), Z_OK);
            assert_eq!(z_bytes_writer_write_all(w, src.as_ptr().add(3), 2), Z_OK);

            let mut b1 = z_owned_bytes_t::null_value();
            assert_eq!(z_bytes_from_static_str(&mut b1, c"abc".as_ptr()), Z_OK);
            let mut moved_b1 = z_moved_bytes_t { _this: b1 };
            assert_eq!(z_bytes_writer_append(w, &mut moved_b1), Z_OK);

            let mut payload = z_owned_bytes_t::null_value();
            let mut moved_w = crate::abi::z_moved_bytes_writer_t { _this: writer };
            z_bytes_writer_finish(&mut moved_w, &mut payload);
            let loaned = z_bytes_loan(&payload);
            assert_eq!(z_bytes_len(loaned), 8);

            let mut it = z_bytes_get_slice_iterator(loaned);
            let mut seen: Vec<Vec<u8>> = Vec::new();
            let mut view = crate::abi::z_view_slice_t::null_value();
            while z_bytes_slice_iterator_next(&mut it, &mut view) {
                let l = crate::slice::z_view_slice_loan(&view);
                seen.push(
                    std::slice::from_raw_parts(
                        crate::slice::z_slice_data(l),
                        crate::slice::z_slice_len(l),
                    )
                    .to_vec(),
                );
            }
            assert_eq!(
                seen,
                vec![vec![0u8, 1, 2, 3, 4], b"abc".to_vec()],
                "two consecutive write_all calls are ONE slice and an append is its own"
            );

            // The reader reads across the slice boundary, as `z_bytes.c` does.
            let mut reader = z_bytes_get_reader(loaned);
            let mut out = [0u8; 8];
            assert_eq!(z_bytes_reader_read(&mut reader, out.as_mut_ptr(), 8), 8);
            assert_eq!(&out, b"\x00\x01\x02\x03\x04abc");
            assert_eq!(
                z_bytes_reader_read(&mut reader, out.as_mut_ptr(), 8),
                0,
                "a drained reader reports 0, it does not re-read"
            );

            let mut moved_p = z_moved_bytes_t { _this: payload };
            z_bytes_drop(&mut moved_p);
        }
    }

    /// R3061 -- `z_bytes_to_string` is a text conversion: bytes that are not UTF-8 are
    /// refused with `Z_EINVAL` and the destination is left as the gravestone, and an
    /// embedded NUL is text. The measured answers of the real library, one C program on both
    /// (`zenoh_c_bytes_to_string_twice_and_diff`); the slice conversion beside it is the
    /// control that the refusal is the string's and not the payload's.
    #[test]
    fn capi_c_to_string_refuses_bytes_that_are_not_utf8() {
        let convert = |data: &[u8]| {
            // SAFETY: live locals; the payload and the string are dropped before return.
            unsafe {
                let mut payload = z_owned_bytes_t::null_value();
                assert_eq!(
                    z_bytes_copy_from_buf(&mut payload, data.as_ptr(), data.len()),
                    Z_OK
                );
                let mut text = z_owned_string_t::null_value();
                let rc = z_bytes_to_string(z_bytes_loan(&payload), &mut text);
                let len = if rc == Z_OK {
                    crate::string::z_string_len(crate::string::z_string_loan(&text))
                } else {
                    assert!(
                        text.ptr.is_null() && text.len == 0,
                        "a refused conversion leaves the gravestone"
                    );
                    0
                };
                if rc == Z_OK {
                    let mut moved_text = crate::abi::z_moved_string_t { _this: text };
                    crate::string::z_string_drop(&mut moved_text);
                }
                let mut slice = crate::abi::z_owned_slice_t::null_value();
                let slice_rc = z_bytes_to_slice(z_bytes_loan(&payload), &mut slice);
                let mut moved_slice = crate::abi::z_moved_slice_t { _this: slice };
                crate::slice::z_slice_drop(&mut moved_slice);
                let mut moved = z_moved_bytes_t { _this: payload };
                z_bytes_drop(&mut moved);
                (rc, len, slice_rc)
            }
        };
        assert_eq!(convert(b"abc"), (Z_OK, 3, Z_OK));
        assert_eq!(
            convert(&[b'a', 0xff, 0xfe, b'b']),
            (Z_EINVAL, 0, Z_OK),
            "invalid UTF-8 is not a string, and it is still bytes"
        );
        assert_eq!(
            convert(&[b'a', 0, b'b']),
            (Z_OK, 3, Z_OK),
            "an embedded NUL is valid UTF-8 and is copied"
        );
    }

    /// An EMPTY payload has zero slices, matching upstream's empty `ZBytes` —
    /// not one slice of length zero, which would make the iterator yield an
    /// element that upstream does not.
    #[test]
    fn an_empty_payload_iterates_zero_times() {
        // SAFETY: live locals.
        unsafe {
            let mut payload = z_owned_bytes_t::null_value();
            z_bytes_empty(&mut payload);
            let mut it = z_bytes_get_slice_iterator(z_bytes_loan(&payload));
            let mut view = crate::abi::z_view_slice_t::null_value();
            assert!(!z_bytes_slice_iterator_next(&mut it, &mut view));
            let mut moved = z_moved_bytes_t { _this: payload };
            z_bytes_drop(&mut moved);
        }
    }
}

#[cfg(test)]
mod spare_state_tests {
    use super::*;

    /// A box a put emptied is the next payload's box on that thread, and the payload in it
    /// carries nothing of the one before: not its bytes, not its slice ends, not the share a
    /// clone of it made, which would be a reference that keeps the old bytes alive for as
    /// long as the box waits.
    #[test]
    fn a_box_a_put_emptied_carries_nothing_into_the_next_payload() {
        // SAFETY: every pointer below is a live local this test owns.
        unsafe {
            let mut first = z_owned_bytes_t::null_value();
            assert_eq!(
                z_bytes_copy_from_buf(&mut first, b"first".as_ptr(), 5),
                Z_OK
            );
            // A clone makes its SOURCE keep a share of the bytes; consuming the source gives
            // that box back with the share still in it, which is the thing to be cleared.
            let mut clone = z_owned_bytes_t::null_value();
            z_bytes_clone(&mut clone, z_bytes_loan(&first));
            assert!(
                bytes_state(z_bytes_loan(&first))
                    .expect("the source")
                    .share
                    .get()
                    .is_some(),
                "the clone left a share in its source"
            );
            let emptied = first.handle;
            let mut moved = z_moved_bytes_t { _this: first };
            let outbound = take_outbound(&mut moved).expect("the source's payload");
            assert_eq!(outbound.bytes(), b"first");
            drop(outbound);

            // The box waits in the slot holding nothing of it.
            SPARE_STATE.with(|slot| {
                let spare = slot.take().expect("the emptied box is kept");
                assert!(spare.share.get().is_none(), "a kept box holds no share");
                assert!(spare.bounds.as_slice().is_empty(), "nor slice ends");
                assert!(spare.payload.is_empty(), "nor bytes");
                slot.set(Some(spare));
            });

            // The next payload built on this thread is in that very box.
            let mut second = z_owned_bytes_t::null_value();
            assert_eq!(z_bytes_copy_from_buf(&mut second, b"2nd".as_ptr(), 3), Z_OK);
            assert_eq!(second.handle, emptied, "the emptied box is reused");
            let state = bytes_state(z_bytes_loan(&second)).expect("a live payload");
            assert_eq!(&*state.payload, b"2nd");
            assert_eq!(state.bounds.as_slice(), [3], "its own slice end");
            assert!(state.share.get().is_none(), "no share carried over");

            // A clone of it reads as it, not as the payload that used the box before.
            let mut again = z_owned_bytes_t::null_value();
            z_bytes_clone(&mut again, z_bytes_loan(&second));
            let mut moved_again = z_moved_bytes_t { _this: again };
            let outbound = take_outbound(&mut moved_again).expect("the second clone");
            assert_eq!(outbound.bytes(), b"2nd");
            drop(outbound);

            let mut moved_clone = z_moved_bytes_t { _this: clone };
            z_bytes_drop(&mut moved_clone);
            let mut moved_second = z_moved_bytes_t { _this: second };
            z_bytes_drop(&mut moved_second);
        }
    }

    /// A thread that consumes more payloads than it builds keeps ONE box, the last it
    /// emptied, and frees the others: the slot is not a list that grows.
    #[test]
    fn the_slot_keeps_the_last_box_a_consumer_emptied() {
        // SAFETY: every pointer below is a live local this test owns.
        unsafe {
            let mut held = Vec::new();
            for _ in 0..8 {
                let mut payload = z_owned_bytes_t::null_value();
                assert_eq!(z_bytes_copy_from_buf(&mut payload, b"x".as_ptr(), 1), Z_OK);
                held.push(payload);
            }
            let last = held.last().expect("a payload").handle;
            for payload in held {
                let mut moved = z_moved_bytes_t { _this: payload };
                z_bytes_drop(&mut moved);
            }
            let kept = SPARE_STATE.with(|slot| {
                let boxed = slot.take();
                let address = boxed
                    .as_deref()
                    .map(|state| state as *const BytesState as usize);
                slot.set(boxed);
                address
            });
            assert_eq!(
                kept,
                Some(last as usize),
                "the last one emptied is the one kept"
            );
        }
    }
}

/// A put of a chunk of shared memory goes through the port whatever names its key, and the chunk
/// is the handle the port sends, not a second holder beside it. Over the tokio engine's session;
/// the cooperative engine's own put of a buffer is its crate's (`tests::local`).
#[cfg(all(
    test,
    feature = "engine-tokio",
    feature = "zenoh-c-shared-memory",
    not(feature = "zenoh-c-no-unstable-api"),
    target_os = "linux"
))]
mod outbound_chunk_tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use wz_capi_core::faces::SharedSession;
    use wz_capi_port::{EntityOrder, SubscriberSink, WireKey};
    use wz_runtime_tokio::runtime_impl::TokioTime;
    use wz_session_core::link_restriction::LinkRestriction;
    use wz_session_core::locality::Locality;
    use wz_session_core::policy::SessionPolicy;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::sink::SampleRef;
    use wz_shm_host::shm_buffer::IssuedBuffer;

    /// The key every put of the test is on.
    const KEY: &str = "wz/outbound/chunk";

    /// A chunk of its own segment, written.
    fn chunk() -> Arc<IssuedBuffer> {
        let mut chunk = IssuedBuffer::alloc(5).expect("a POSIX segment");
        chunk.write(b"chunk");
        Arc::new(chunk)
    }

    /// A put of a chunk the program gave up, on the key as it is and on a declaration of it,
    /// hands the session's own subscriber the chunk as its one holder; a put of a chunk the
    /// program still holds elsewhere does not. Turned red by a put that sends a clone of the
    /// chunk's `Arc` (`IssuedBuffer::send_handle`) and keeps the original until the port returns,
    /// where the callback runs inside the put, as zenoh-c's does.
    #[test]
    fn a_put_of_a_chunk_hands_the_sessions_subscriber_its_one_holder() {
        let shared = Arc::new(
            SharedSession::new(
                TokioTime::new(),
                [0x5b; 16].into(),
                SessionPolicy::of_original(crate::session::STANDS_IN_FOR),
            )
            .expect("test host entropy"),
        );
        let alone: Arc<Mutex<Vec<bool>>> = Arc::default();
        let log = Arc::clone(&alone);
        shared
            .as_engine()
            .declare_entity_on_link_set(
                KEY,
                WireKey::literal(),
                LinkRestriction::Any,
                None,
                EntityOrder::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        let unique = sample
                            .payload_shared
                            .and_then(|bytes| bytes.shm_chunk().map(|view| view.is_unique()))
                            .unwrap_or(false);
                        log.lock().expect("test mutex").push(unique);
                    }),
                ),
            )
            .expect("an open session with ids left declares");
        let declared = shared
            .declare_keyexpr(KEY.to_owned())
            .expect("an id is free");
        let put = |mapping, payload| {
            publish_outbound(
                shared.engine_ref(),
                KEY,
                mapping,
                Outbound::Chunk(payload),
                &PublishOptions::put(),
            )
            .expect("the put is taken");
            // Run whatever the put staged; a session that runs the fire inside the put has none.
            shared.drain_local_plane();
        };

        put(None, chunk());
        put(Some(declared), chunk());
        let kept = chunk();
        put(None, Arc::clone(&kept));

        assert_eq!(
            *alone.lock().expect("test mutex"),
            vec![true, true, false],
            "one holder on the key and on its declaration; not while the program holds another"
        );
        drop(kept);
    }
}
