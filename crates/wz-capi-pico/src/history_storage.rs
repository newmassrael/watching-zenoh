// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The history doors: an advanced publisher's cache in bytes the program lends it, with a choice
//! of what a full cache does with a new sample, and a clock one session's history stamps are read
//! from (`zext.h`, `docs/design/zext-history-in-program-memory.md`).
//!
//! An advanced publisher's cache keeps whole samples (key, payload, encoding, attachment, time,
//! source, kind) and answers zenoh's cache queries with them, on its own reply QoS. By default it
//! keeps them in a queue of its own in its session's cache memory, which the caches of the session
//! share evenly, the one furthest past its share letting its oldest samples go where it is full. Lent
//! bytes are the same queue in the program's own memory, sized for the publisher's own depth: no
//! other cache takes them, and under
//! `ZEXT_HISTORY_REFUSE_NEW` a put the cache could keep only by letting a kept sample go is
//! refused before anything is sent.
//!
//! An advanced subscriber holds the samples its recovery and its history wait for as records of
//! one ring, by default in a span the library keeps for each subscriber. Lent bytes are that ring
//! and the queue of what it stages to hand on, in the program's memory, sized for the subscriber's
//! own wait, with the same choice of what a full ring does with a new sample.
//!
//! The doors that take lent bytes are the `advanced-lent-storage` capability's, off by default as
//! zenoh-pico has no such door; the clock door is `advanced`'s.
//!
//! A program lends the bytes in the `storage` bundle of the options it hands the door (rule N1 of
//! `docs/design/zext-conventions.md`); null bytes lend none, and the door is then zenoh-pico's.
//! Lent bytes are the library's from the door's call until their release runs, once, on every
//! path once the door read its options: before the door returns when it refuses, and as the
//! publisher or the subscriber is undeclared, after any answer or hand-out still reading them
//! finished.

#[cfg(feature = "advanced-lent-storage")]
use core::alloc::Layout;
use core::ffi::c_void;

use wz_node_time::program_closure::{Closure, DropFn};

#[cfg(feature = "advanced-lent-storage")]
use crate::lent::{GiveBack, Lent};
#[cfg(feature = "advanced-lent-storage")]
use wz_ext_pubsub::advanced_cache::{lent_span_bytes, Overflow};
#[cfg(feature = "advanced-lent-storage")]
use wz_ext_pubsub::advanced_subscriber::hold_back_bytes;

use crate::result::{ZResult, Z_ERR_NULL, Z_OK};
#[cfg(feature = "advanced-lent-storage")]
use crate::{ffi::size_into, result::Z_EINVAL};

/// What gives lent bytes back: called once with the bytes the program lent and its context
/// (rule C1: the context last).
#[cfg(feature = "advanced-lent-storage")]
#[allow(non_camel_case_types)]
pub type zext_history_release_fn = unsafe extern "C" fn(bytes: *mut c_void, context: *mut c_void);

/// What a full history does with a new sample.
#[cfg(feature = "advanced-lent-storage")]
#[allow(non_camel_case_types)]
pub type zext_history_overflow_t = u8;

/// A full cache lets its oldest samples go for a new one, as a cache in the session's memory does.
#[cfg(feature = "advanced-lent-storage")]
pub const ZEXT_HISTORY_EVICT_OLDEST: zext_history_overflow_t = 0;
/// A full cache refuses a new sample before it is sent (`Z_ERR_SYSTEM_OUT_OF_MEMORY`), keeping
/// every sample it holds.
#[cfg(feature = "advanced-lent-storage")]
pub const ZEXT_HISTORY_REFUSE_NEW: zext_history_overflow_t = 1;

/// The alignment a history lies on in lent bytes; no longer asked of their first.
#[cfg(feature = "advanced-lent-storage")]
pub const ZEXT_HISTORY_STORAGE_ALIGN: usize = 8;

/// The bytes a program is told to lend for a history of `span` bytes, wherever they start: `None`
/// past the address space.
#[cfg(feature = "advanced-lent-storage")]
fn told(span: Option<usize>) -> Option<usize> {
    let laid = Layout::from_size_align(span?, ZEXT_HISTORY_STORAGE_ALIGN);
    laid.ok().map(Lent::told)
}

/// Bytes a program lends a history, and how they come back: a bundle of the advanced options
/// (rule N1), with no `struct_size` of its own. Null `bytes` lends nothing.
#[cfg(feature = "advanced-lent-storage")]
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct zext_history_storage_t {
    /// The first byte, at any address; null for none.
    pub bytes: *mut c_void,
    /// How many bytes, at least `zext_history_storage_size` of one sample of no bytes.
    pub len: usize,
    /// Called once when the library reads the bytes no more; may be null.
    pub release: Option<zext_history_release_fn>,
    /// Handed to `release`.
    pub release_context: *mut c_void,
    /// `ZEXT_HISTORY_EVICT_OLDEST` or `ZEXT_HISTORY_REFUSE_NEW`.
    pub overflow: zext_history_overflow_t,
    /// Zero.
    pub reserved: [u8; 7],
}

#[cfg(feature = "advanced-lent-storage")]
impl zext_history_storage_t {
    /// No lent bytes: the history keeps its samples where zenoh-pico's doors keep them.
    pub const NONE: Self = Self {
        bytes: core::ptr::null_mut(),
        len: 0,
        release: None,
        release_context: core::ptr::null_mut(),
        overflow: ZEXT_HISTORY_EVICT_OLDEST,
        reserved: [0; 7],
    };
}

/// What `zext_declare_advanced_publisher` adds to `ze_declare_advanced_publisher`, sized by the
/// program (`crate::sized_in`).
#[cfg(feature = "advanced-lent-storage")]
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct zext_advanced_publisher_options_t {
    /// The bytes of the struct the program was compiled with.
    pub struct_size: usize,
    /// The bytes the publisher's cache keeps its samples in; none: the session's ring.
    pub storage: zext_history_storage_t,
    /// The milliseconds each link that comes up after the declaration waits at most for the
    /// cache's queryable to answer a query of the node at its far end before it carries the
    /// publisher's puts (`link-history-gate`); 0: no link is gated. A build without the gate ends
    /// the struct before it, so a program's wait there is a byte past its struct, refused as any
    /// other.
    #[cfg(feature = "link-history-gate")]
    pub link_history_ms: u32,
    /// Zero.
    #[cfg(feature = "link-history-gate")]
    pub reserved_link_history: [u8; 4],
}

/// What `zext_declare_advanced_subscriber` adds to `ze_declare_advanced_subscriber`, sized by
/// the program (`crate::sized_in`).
#[cfg(feature = "advanced-lent-storage")]
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct zext_advanced_subscriber_options_t {
    /// The bytes of the struct the program was compiled with.
    pub struct_size: usize,
    /// The bytes the subscriber holds samples back in; none: the library's span.
    pub storage: zext_history_storage_t,
    /// 1: each link that comes up after the declaration has the history of the node at its far
    /// end asked of that node alone, and its live samples are held until that history is in
    /// (`link-history-gate`); 0: no link has it asked. A build without the gate ends the struct
    /// before it, so a program's 1 there is a byte past its struct, refused as any other.
    #[cfg(feature = "link-history-gate")]
    pub link_history: u8,
    /// Zero.
    #[cfg(feature = "link-history-gate")]
    pub reserved_link_history: [u8; 7],
}

#[cfg(feature = "advanced-lent-storage")]
impl zext_advanced_publisher_options_t {
    /// No lent bytes and no link gated, in a struct of this build's size.
    pub const DEFAULT: Self = Self {
        struct_size: core::mem::size_of::<Self>(),
        storage: zext_history_storage_t::NONE,
        #[cfg(feature = "link-history-gate")]
        link_history_ms: 0,
        #[cfg(feature = "link-history-gate")]
        reserved_link_history: [0; 4],
    };
}

#[cfg(feature = "advanced-lent-storage")]
impl zext_advanced_subscriber_options_t {
    /// No lent bytes and no link gated, in a struct of this build's size.
    pub const DEFAULT: Self = Self {
        struct_size: core::mem::size_of::<Self>(),
        storage: zext_history_storage_t::NONE,
        #[cfg(feature = "link-history-gate")]
        link_history: 0,
        #[cfg(feature = "link-history-gate")]
        reserved_link_history: [0; 7],
    };
}

// The C header's layout, with no padding, on every target: a word of W bytes, 8 or 4. The
// bundle's tail is 8 bytes on both, so its size is a whole number of words on both.
#[cfg(feature = "advanced-lent-storage")]
const _: () = {
    use core::mem::{align_of, offset_of, size_of};
    const W: usize = size_of::<usize>();
    assert!(W == 8 || W == 4);
    assert!(offset_of!(zext_history_storage_t, bytes) == 0);
    assert!(offset_of!(zext_history_storage_t, len) == W);
    assert!(offset_of!(zext_history_storage_t, release) == 2 * W);
    assert!(offset_of!(zext_history_storage_t, release_context) == 3 * W);
    assert!(offset_of!(zext_history_storage_t, overflow) == 4 * W);
    assert!(offset_of!(zext_history_storage_t, reserved) == 4 * W + 1);
    assert!(size_of::<zext_history_storage_t>() == 4 * W + 8);
    assert!(align_of::<zext_history_storage_t>() == W);
    assert!(offset_of!(zext_advanced_publisher_options_t, storage) == W);
    #[cfg(feature = "link-history-gate")]
    {
        assert!(offset_of!(zext_advanced_publisher_options_t, link_history_ms) == 5 * W + 8);
        assert!(offset_of!(zext_advanced_publisher_options_t, reserved_link_history) == 5 * W + 12);
        assert!(size_of::<zext_advanced_publisher_options_t>() == 5 * W + 16);
    }
    #[cfg(not(feature = "link-history-gate"))]
    assert!(size_of::<zext_advanced_publisher_options_t>() == 5 * W + 8);
    assert!(offset_of!(zext_advanced_subscriber_options_t, storage) == W);
    #[cfg(feature = "link-history-gate")]
    {
        assert!(offset_of!(zext_advanced_subscriber_options_t, link_history) == 5 * W + 8);
        assert!(offset_of!(zext_advanced_subscriber_options_t, reserved_link_history) == 5 * W + 9);
        assert!(size_of::<zext_advanced_subscriber_options_t>() == 5 * W + 16);
    }
    #[cfg(not(feature = "link-history-gate"))]
    assert!(size_of::<zext_advanced_subscriber_options_t>() == 5 * W + 8);
};

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are no lent bytes and no link
// gated. A program built before the gate ends its struct where `link_history_ms` begins, and asks
// none.
#[cfg(feature = "advanced-lent-storage")]
crate::sized_in::sized_in!(unsafe zext_advanced_publisher_options_t, reserved: [
    storage.reserved,
    #[cfg(feature = "link-history-gate")]
    reserved_link_history,
]);

// SAFETY: as above; a zero `link_history` gates no link. A program built before the gate ends its
// struct where `link_history` begins, and asks none.
#[cfg(feature = "advanced-lent-storage")]
crate::sized_in::sized_in!(unsafe zext_advanced_subscriber_options_t, reserved: [
    storage.reserved,
    #[cfg(feature = "link-history-gate")]
    reserved_link_history,
]);

/// Bytes a program lent, read from its storage bundle and checked, from their first address on
/// [`ZEXT_HISTORY_STORAGE_ALIGN`], and what gives them all back.
#[cfg(feature = "advanced-lent-storage")]
pub(crate) struct HistoryStorage {
    pub(crate) lent: Lent<'static>,
    pub(crate) overflow: Overflow,
    pub(crate) back: GiveBack,
}

/// The bytes `storage` lends: `None` when its `bytes` is null and every other member zero, and
/// `Z_EINVAL` when one is not, with no release run, since nothing was lent. Once `bytes` is
/// not null, its release runs on every refusal here and later: `Z_EINVAL` for an overflow this
/// build does not name, or fewer bytes than `least`, what the history they are lent for takes to
/// keep one record. Either way
/// `ZEXT_ERR_UNSUPPORTED` for a reserved byte set.
///
/// # Safety
/// A non-null `storage.bytes` is writable for `len` bytes and left to the library until its
/// release runs.
// Out of line: the publisher's door and the subscriber's read their storage by this one body.
#[cfg(feature = "advanced-lent-storage")]
#[inline(never)]
pub(crate) unsafe fn take(
    storage: &zext_history_storage_t,
    least: Option<usize>,
) -> Result<Option<HistoryStorage>, ZResult> {
    let reserved_set = storage.reserved != [0; 7];
    // SAFETY: the caller's.
    let Some(lent) = (unsafe { Lent::new(storage.bytes, storage.len) }) else {
        let lends_nothing = storage.len == 0
            && storage.release.is_none()
            && storage.release_context.is_null()
            && storage.overflow == ZEXT_HISTORY_EVICT_OLDEST;
        return if reserved_set {
            Err(crate::result::ZEXT_ERR_UNSUPPORTED)
        } else if lends_nothing {
            Ok(None)
        } else {
            Err(Z_EINVAL)
        };
    };
    // SAFETY: the program that lent the bytes answers for its release being callable once, from the
    // thread that undeclares, which is any.
    let back = unsafe { GiveBack::new(storage.release, storage.bytes, storage.release_context) };
    if reserved_set {
        return Err(crate::result::ZEXT_ERR_UNSUPPORTED);
    }
    let overflow = match storage.overflow {
        ZEXT_HISTORY_EVICT_OLDEST => Overflow::EvictOldest,
        ZEXT_HISTORY_REFUSE_NEW => Overflow::RefuseNew,
        _ => return Err(Z_EINVAL),
    };
    // A history past the address space is more than any storage has.
    let need = told(least).unwrap_or(usize::MAX);
    let lent = (lent.aligned(ZEXT_HISTORY_STORAGE_ALIGN))
        .filter(|_| need <= storage.len)
        .ok_or_else(|| crate::ffi::short_storage(need, storage.len))?;
    Ok(Some(HistoryStorage {
        lent,
        overflow,
        back,
    }))
}

/// The bytes the options at `ext` lend, `storage` naming their bundle: `None` for a null
/// `ext` or one that lends none; the size rule's refusals (`crate::sized_in::read_in`), with no
/// release run; then [`take`]'s.
///
/// # Safety
/// `ext` is null or holds its `struct_size` readable bytes; lent bytes as [`take`]'s.
// A build with the gate reads both doors' options with their gate members beside the storage.
#[cfg(feature = "advanced-lent-storage")]
#[cfg(any(not(feature = "link-history-gate"), test))]
unsafe fn lent_by<T: crate::sized_in::SizedIn>(
    ext: *const T,
    storage: impl FnOnce(&T) -> zext_history_storage_t,
    least: Option<usize>,
) -> Result<Option<HistoryStorage>, ZResult> {
    if ext.is_null() {
        return Ok(None);
    }
    // SAFETY: the caller's.
    let ext = unsafe { crate::sized_in::read_in(ext) }?;
    // SAFETY: the caller's.
    unsafe { take(&storage(&ext), least) }
}

/// The defaults [`zext_advanced_publisher_options_default`] writes.
#[cfg(feature = "advanced-lent-storage")]
const ADVANCED_PUBLISHER_DEFAULTS: crate::option_defaults::Defaults = crate::option_defaults::defaults!(
    sized zext_advanced_publisher_options_t,
    &[
        crate::option_defaults::preset!(zext_advanced_publisher_options_t, storage.overflow: zext_history_overflow_t = ZEXT_HISTORY_EVICT_OLDEST),
    ]
);

/// Fill `options` with no lent bytes, no further than its `struct_size`, which is kept; nothing
/// for a null one or a `struct_size` short of the base.
///
/// # Safety
/// `options` is null or holds `struct_size` writable bytes.
#[cfg(feature = "advanced-lent-storage")]
#[no_mangle]
pub unsafe extern "C" fn zext_advanced_publisher_options_default(
    options: *mut zext_advanced_publisher_options_t,
) {
    // SAFETY: the caller's.
    unsafe { crate::option_defaults::write_defaults(options.cast(), ADVANCED_PUBLISHER_DEFAULTS) };
}

/// The defaults [`zext_advanced_subscriber_options_default`] writes.
#[cfg(feature = "advanced-lent-storage")]
const ADVANCED_SUBSCRIBER_DEFAULTS: crate::option_defaults::Defaults = crate::option_defaults::defaults!(
    sized zext_advanced_subscriber_options_t,
    &[
        crate::option_defaults::preset!(zext_advanced_subscriber_options_t, storage.overflow: zext_history_overflow_t = ZEXT_HISTORY_EVICT_OLDEST),
    ]
);

/// Fill `options` with no lent bytes, as [`zext_advanced_publisher_options_default`] does.
///
/// # Safety
/// `options` is null or holds `struct_size` writable bytes.
#[cfg(feature = "advanced-lent-storage")]
#[no_mangle]
pub unsafe extern "C" fn zext_advanced_subscriber_options_default(
    options: *mut zext_advanced_subscriber_options_t,
) {
    // SAFETY: the caller's.
    unsafe { crate::option_defaults::write_defaults(options.cast(), ADVANCED_SUBSCRIBER_DEFAULTS) };
}

/// Declare an advanced publisher as `ze_declare_advanced_publisher` does, whose cache keeps its
/// samples in the bytes `ext`'s storage lends, with its overflow, when it lends any: whole
/// samples, answered to zenoh's cache queries on the cache options' reply QoS. `options` must then
/// enable the cache; its `max_samples` bounds the samples kept as the bytes do. A null `ext`, or
/// one that lends nothing, is `ze_declare_advanced_publisher`.
///
/// Lent bytes are released once on every path after the options were read: before this returns
/// when it refuses, and during the publisher's undeclare otherwise.
///
/// `Z_OK`; every code `ze_declare_advanced_publisher` answers; `Z_EINVAL` for an `ext` whose
/// `struct_size` is short of the base, a storage with no bytes and another member set, an
/// unknown overflow, too few bytes, or
/// options that enable no cache, or a link gate asked of options that enable no cache;
/// `ZEXT_ERR_UNSUPPORTED` for a longer `ext` with a member this build lacks, a reserved byte
/// set, a gate asked of a build without `link-history-gate`, or a gate the session's
/// engine keeps none of; `Z_ERR_SYSTEM_OUT_OF_MEMORY` for a gate past the session's table of
/// gated publishers. Options the size rule refuses are not read, and their bytes not released.
///
/// With `link_history_ms` above 0, each link that comes up after the declaration carries none of
/// the publisher's puts until the cache's queryable has returned from a query that came over it,
/// or `link_history_ms` has passed since it came up; while that queryable answers such a query,
/// the link stays closed past the wait. The links that stand at the declaration are not gated,
/// and neither is a group.
///
/// # Safety
/// As `ze_declare_advanced_publisher`'s; `ext` is null or holds its `struct_size` readable
/// bytes, whose lent bytes are writable and left to the library until their release.
#[cfg(feature = "advanced-lent-storage")]
#[no_mangle]
pub unsafe extern "C" fn zext_declare_advanced_publisher(
    session: *const crate::session::z_loaned_session_t,
    publisher: *mut crate::advanced::ze_owned_advanced_publisher_t,
    keyexpr: *const crate::abi::z_loaned_keyexpr_t,
    options: *const crate::advanced::ze_advanced_publisher_options_t,
    ext: *const zext_advanced_publisher_options_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's.
        #[cfg(feature = "link-history-gate")]
        let read = unsafe { publisher_ext(ext) };
        // SAFETY: the caller's.
        #[cfg(not(feature = "link-history-gate"))]
        let read = unsafe { lent_by(ext, |ext| ext.storage, lent_span_bytes(1, 0)) };
        let read = match read {
            Ok(read) => read,
            Err(code) => {
                // SAFETY: the caller's: a non-null handle is writable, and the options are null or
                // valid, whose moved encoding the refusal consumes.
                unsafe {
                    if !publisher.is_null() {
                        *publisher = crate::advanced::ze_owned_advanced_publisher_t::null_value();
                    }
                    drop(crate::advanced::moved_publisher_encoding(options));
                }
                return code;
            }
        };
        #[cfg(feature = "link-history-gate")]
        let (storage, link_history) = read;
        #[cfg(not(feature = "link-history-gate"))]
        let storage = read;
        // SAFETY: the caller's.
        unsafe {
            crate::advanced::declare_advanced_publisher(
                session,
                publisher,
                keyexpr,
                options,
                storage,
                #[cfg(feature = "link-history-gate")]
                link_history,
            )
        }
    })
}

/// What the publisher options at `ext` ask beside zenoh-pico's: the bytes their storage lends, as
/// [`take`] takes them, and the wait of each new link's gate, `None` for none. `(None, None)`
/// for a null `ext`. After the bytes were taken, so that their release runs on it:
/// `ZEXT_ERR_UNSUPPORTED` for a reserved byte set. A build without `link-history-gate` reads the
/// storage alone, and refuses a wait as a byte past its struct (`crate::sized_in::read_in`).
///
/// # Safety
/// `ext` is null or holds its `struct_size` readable bytes; lent bytes as [`take`]'s.
#[cfg(feature = "advanced-lent-storage")]
#[cfg(feature = "link-history-gate")]
unsafe fn publisher_ext(
    ext: *const zext_advanced_publisher_options_t,
) -> Result<(Option<HistoryStorage>, Option<core::num::NonZeroU32>), ZResult> {
    if ext.is_null() {
        return Ok((None, None));
    }
    // SAFETY: the caller's.
    let ext = unsafe { crate::sized_in::read_in(ext) }?;
    // SAFETY: the caller's.
    let storage = unsafe { take(&ext.storage, lent_span_bytes(1, 0)) }?;
    if ext.reserved_link_history != [0; 4] {
        return Err(crate::result::ZEXT_ERR_UNSUPPORTED);
    }
    Ok((storage, core::num::NonZeroU32::new(ext.link_history_ms)))
}

/// The bytes of storage a history of `samples` samples (one at least) takes when each sample's
/// payload, encoding schema and attachment together take at most `sample_bytes` (the key is not
/// kept: every sample is on the publisher's key), in `out`
/// (rule E4): `Z_OK`; `Z_ERR_NULL` for a null `out`; `Z_ERR_SYSTEM_OUT_OF_MEMORY` for a size
/// past the address space, `out` then 0.
///
/// # Safety
/// `out` is null or writable.
#[cfg(feature = "advanced-lent-storage")]
#[no_mangle]
pub unsafe extern "C" fn zext_history_storage_size(
    samples: usize,
    sample_bytes: usize,
    out: *mut usize,
) -> ZResult {
    // SAFETY: the caller's.
    crate::ffi::guarded(|| unsafe {
        size_into(out, Ok(told(lent_span_bytes(samples, sample_bytes))))
    })
}

/// Declare an advanced subscriber as `ze_declare_advanced_subscriber` does, which holds the
/// samples its recovery and its history wait for in the bytes `ext`'s storage lends, when it
/// lends any, sized for this subscriber, rather than in the span the library keeps for each
/// subscriber (`ADVANCED_SUBSCRIBER_PENDING_BYTES`): the held samples and the queue of what is
/// staged to be handed on lie in them alike. A null `ext`, or one that lends nothing, is
/// `ze_declare_advanced_subscriber`.
///
/// A sample the bytes have no room for, under `ZEXT_HISTORY_EVICT_OLDEST`, gives up the oldest wait:
/// the hole that the source holding the most waits on is told to the miss listeners and what follows
/// it is delivered, in order, until there is room. A source whose history is still on its way gives up
/// its newest samples instead, but for the last. Under `ZEXT_HISTORY_REFUSE_NEW` it is not held and not
/// delivered, and what is held stays. Under either, what a sequenced source let go of or was refused is
/// asked of its publisher's cache as the wait ends, with recovery on or off and again while more goes
/// meanwhile, and the miss listeners are told of what that cache has no more alone. Under either, a timestamped source delivers what
/// its history's answers bring as they come once the bytes are full, each publisher's in order, and lets
/// its newest live samples go: those are asked for again as the wait ends, and counted lost where no
/// answer brings them back.
///
/// Lent bytes are released once on every path after the options were read: before this returns
/// when it refuses, and as the subscriber is undeclared otherwise, once no sample it held is read.
///
/// `Z_OK`; every code `ze_declare_advanced_subscriber` answers; `Z_EINVAL` for an `ext` whose
/// `struct_size` is short of the base, a storage with no bytes and another member set, an
/// unknown overflow, fewer bytes than
/// `zext_advanced_subscriber_storage_size` answers for one sample of no bytes, a `link_history`
/// other than 0 and 1, or a link gate asked of options that ask no history;
/// `ZEXT_ERR_UNSUPPORTED` for a longer `ext` with a member this build lacks, a reserved byte
/// set, or a gate asked of a build without `link-history-gate`. Options the size rule
/// refuses are not read, and their bytes not released. The closure is consumed on every path, a
/// null `subscriber`'s too.
///
/// With `link_history` 1, each link that comes up after the declaration has the history of the
/// node at its far end asked of that node alone, and the live samples that link carries are
/// DROPPED until that get ends, by its Final or its timeout: zenoh's own subscriber holds a new
/// source's live samples while its history is out and hands them on after
/// (`zenoh-ext/src/advanced_subscriber.rs` @
/// `if state.last_delivered.is_none() && states.global_pending_queries != 0 {`). A sample dropped
/// so is a hole of its source, recovered or told as any other. The links that stand at the
/// declaration are asked by the history's own get and are not gated.
///
/// # Safety
/// As `ze_declare_advanced_subscriber`'s; `ext` is null or holds its `struct_size` readable
/// bytes, whose lent bytes are writable and left to the library until their release.
#[cfg(feature = "advanced-lent-storage")]
#[no_mangle]
pub unsafe extern "C" fn zext_declare_advanced_subscriber(
    session: *const crate::session::z_loaned_session_t,
    subscriber: *mut crate::advanced::ze_owned_advanced_subscriber_t,
    keyexpr: *const crate::abi::z_loaned_keyexpr_t,
    callback: *mut crate::pubsub::z_moved_closure_sample_t,
    options: *mut crate::advanced::ze_advanced_subscriber_options_t,
    ext: *const zext_advanced_subscriber_options_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's.
        #[cfg(feature = "link-history-gate")]
        let read = unsafe { subscriber_ext(ext) };
        // SAFETY: the caller's.
        #[cfg(not(feature = "link-history-gate"))]
        let read = unsafe { lent_by(ext, |ext| ext.storage, hold_back_bytes(1, 0)) };
        let read = match read {
            Ok(read) => read,
            Err(code) => {
                // SAFETY: the caller's: a non-null handle is writable, and a non-null closure is a
                // valid moved one, which the refusal consumes.
                unsafe {
                    if !subscriber.is_null() {
                        *subscriber = crate::advanced::ze_owned_advanced_subscriber_t::null_value();
                    }
                    crate::pubsub::z_closure_sample_drop(callback);
                }
                return code;
            }
        };
        #[cfg(feature = "link-history-gate")]
        let (storage, link_history) = read;
        #[cfg(not(feature = "link-history-gate"))]
        let storage = read;
        // SAFETY: the caller's.
        unsafe {
            crate::advanced::declare_advanced_subscriber(
                session,
                subscriber,
                keyexpr,
                callback,
                options,
                storage,
                #[cfg(feature = "link-history-gate")]
                link_history,
            )
        }
    })
}

/// What the subscriber options at `ext` ask beside zenoh-pico's: the bytes their storage lends,
/// as [`take`] takes them, and whether each new link is gated on its history. `(None, false)`
/// for a null `ext`. After the bytes were taken, so that their release runs on each: `Z_EINVAL`
/// for a `link_history` other than 0 and 1; `ZEXT_ERR_UNSUPPORTED` for a reserved byte set. A
/// build without `link-history-gate` reads the storage alone, and refuses a gate as a byte past
/// its struct (`crate::sized_in::read_in`).
///
/// # Safety
/// `ext` is null or holds its `struct_size` readable bytes; lent bytes as [`take`]'s.
#[cfg(feature = "advanced-lent-storage")]
#[cfg(feature = "link-history-gate")]
unsafe fn subscriber_ext(
    ext: *const zext_advanced_subscriber_options_t,
) -> Result<(Option<HistoryStorage>, bool), ZResult> {
    if ext.is_null() {
        return Ok((None, false));
    }
    // SAFETY: the caller's.
    let ext = unsafe { crate::sized_in::read_in(ext) }?;
    // SAFETY: the caller's.
    let storage = unsafe { take(&ext.storage, hold_back_bytes(1, 0)) }?;
    let link_history = match ext.link_history {
        0 => false,
        1 => true,
        _ => return Err(Z_EINVAL),
    };
    if ext.reserved_link_history != [0; 7] {
        return Err(crate::result::ZEXT_ERR_UNSUPPORTED);
    }
    Ok((storage, link_history))
}

/// The bytes of storage an advanced subscriber's hold-back takes (`zext_declare_advanced_subscriber`)
/// to hold `samples` samples (one at least) whose key, payload, encoding schema and attachment
/// together take at most `sample_bytes` each, with the queue of what it stages to hand on, in
/// `out` (rule E4): `Z_OK`; `Z_ERR_NULL` for a null `out`; `Z_ERR_SYSTEM_OUT_OF_MEMORY` for a
/// size past the address space, `out` then 0.
///
/// # Safety
/// `out` is null or writable.
#[cfg(feature = "advanced-lent-storage")]
#[no_mangle]
pub unsafe extern "C" fn zext_advanced_subscriber_storage_size(
    samples: usize,
    sample_bytes: usize,
    out: *mut usize,
) -> ZResult {
    // SAFETY: the caller's.
    crate::ffi::guarded(|| unsafe {
        size_into(out, Ok(told(hold_back_bytes(samples, sample_bytes))))
    })
}

/// Set the clock the advanced publishers of `session` stamp their samples' times from, in place of
/// the session's node clock: every such sample, a put and a delete, of every advanced publisher of
/// the session, declared before or after. A null `read` gives the stamps back to the node clock.
/// Stamps still never go back: a clock behind the last time the session gave is stamped past it.
/// While the clock cannot say the time (`read` answers anything but `Z_OK`), a put or a delete is
/// refused with `Z_ERR_TIMESTAMP_GENERATION_FAILED` and nothing is sent. The clock is the
/// program's choice, so the `trusted-only` policy of `zext_clock_report` does not hold it back.
///
/// The library takes `read`, `drop` and `context` as one closure on every path: `drop`, if any, runs
/// once, after the last read has returned, when another clock takes its place, it is cleared or the
/// session closes, or before this returns where it sets no clock. This waits for no read, so a clock
/// may be replaced or cleared from inside its own.
///
/// `Z_OK`; `Z_ERR_NULL` for a null session.
///
/// # Safety
/// `session` is null or a live loaned session. `read` and `drop` are safe to call with `context` from
/// any thread, and `context` valid, until `drop` has run; without one, until no read runs after the
/// clock was let go of.
#[no_mangle]
pub unsafe extern "C" fn zext_session_set_history_clock(
    session: *const crate::session::z_loaned_session_t,
    read: Option<crate::last_timestamp::HistoryReadFn>,
    drop: Option<DropFn>,
    context: *mut c_void,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's contract is the closure's, set or not.
        let clock = unsafe { Closure::new(read, drop, context) };
        // SAFETY: the caller's.
        let Some(handle) = (unsafe { crate::session::session_handle(session) }) else {
            return Z_ERR_NULL;
        };
        let clock = clock.with_its_call();
        let node = crate::session::engine_ref(handle).node_clock().view();
        handle.ext.time.set_history_clock(clock, node);
        Z_OK
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "advanced-lent-storage")]
    use crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY;
    #[cfg(feature = "advanced-lent-storage")]
    use core::sync::atomic::{AtomicUsize, Ordering};

    /// How many times `count_release` ran, per test.
    #[cfg(feature = "advanced-lent-storage")]
    struct Released(AtomicUsize);

    #[cfg(feature = "advanced-lent-storage")]
    unsafe extern "C" fn count_release(_bytes: *mut c_void, context: *mut c_void) {
        // SAFETY: the tests hand a live `Released`.
        unsafe {
            (*context.cast::<Released>())
                .0
                .fetch_add(1, Ordering::SeqCst)
        };
    }

    /// A storage bundle over `words`, at `offset` bytes into them and `len` long.
    #[cfg(feature = "advanced-lent-storage")]
    fn storage(
        words: &mut [u64],
        offset: usize,
        len: usize,
        overflow: zext_history_overflow_t,
        released: &Released,
    ) -> zext_history_storage_t {
        zext_history_storage_t {
            bytes: words.as_mut_ptr().cast::<u8>().wrapping_add(offset).cast(),
            len,
            release: Some(count_release),
            release_context: core::ptr::from_ref(released).cast_mut().cast(),
            overflow,
            reserved: [0; 7],
        }
    }

    /// The least bytes a history takes, as its door answers it.
    #[cfg(feature = "advanced-lent-storage")]
    fn least() -> usize {
        let mut out = 0;
        // SAFETY: `out` is a live local.
        assert_eq!(unsafe { zext_history_storage_size(1, 0, &mut out) }, Z_OK);
        out
    }

    /// Storage the door can use is taken whole, and its release runs once, when what took it is
    /// let go of; a refused one is released before the refusal answers: an unknown overflow, a
    /// reserved byte set, fewer bytes than one record. Bytes at any address hold as many. Turned red
    /// by a refusal that leaves the program's bytes unreleased, one that releases twice, or one
    /// that hangs on where the bytes start.
    #[cfg(feature = "advanced-lent-storage")]
    #[test]
    fn storage_is_taken_or_refused_and_released_once_either_way() {
        let released = Released(AtomicUsize::new(0));
        let mut words = vec![0u64; 64];
        assert_eq!(Some(least()), told(lent_span_bytes(1, 0)));
        assert!(least() <= 512, "the bytes below hold one sample");
        let whole = storage(&mut words, 0, 512, ZEXT_HISTORY_REFUSE_NEW, &released);
        // SAFETY: the bundle and its bytes are live.
        let taken = unsafe { take(&whole, lent_span_bytes(1, 0)) }
            .expect("taken")
            .expect("lent");
        assert_eq!(
            taken.lent.span().len(),
            512 - (ZEXT_HISTORY_STORAGE_ALIGN - 1)
        );
        assert_eq!(taken.overflow, Overflow::RefuseNew);
        assert_eq!(released.0.load(Ordering::SeqCst), 0, "held while taken");
        drop(taken);
        assert_eq!(released.0.load(Ordering::SeqCst), 1);

        let mut reserved = storage(&mut words, 0, 512, 0, &released);
        reserved.reserved[6] = 1;
        let refused = [
            (storage(&mut words, 0, 512, 2, &released), Z_EINVAL),
            (reserved, crate::result::ZEXT_ERR_UNSUPPORTED),
            (storage(&mut words, 4, least() - 1, 0, &released), Z_EINVAL),
            (storage(&mut words, 0, least() - 1, 0, &released), Z_EINVAL),
        ];
        for (at, (bundle, code)) in refused.iter().enumerate() {
            // SAFETY: as above.
            assert_eq!(
                unsafe { take(bundle, lent_span_bytes(1, 0)) }.err(),
                Some(*code),
                "refusal {at}"
            );
            assert_eq!(
                released.0.load(Ordering::SeqCst),
                2 + at,
                "released at {at}"
            );
        }
        for from in 0..ZEXT_HISTORY_STORAGE_ALIGN {
            let anywhere = storage(&mut words, from, least(), 0, &released);
            let before = released.0.load(Ordering::SeqCst);
            // SAFETY: as above.
            let taken = unsafe { take(&anywhere, lent_span_bytes(1, 0)) }
                .expect("taken")
                .expect("lent");
            let start = taken.lent.span().cast::<u8>().as_ptr() as usize;
            assert!(start.is_multiple_of(ZEXT_HISTORY_STORAGE_ALIGN), "{from}");
            assert_eq!(
                Some(taken.lent.span().len()),
                lent_span_bytes(1, 0),
                "{from}"
            );
            drop(taken);
            assert_eq!(released.0.load(Ordering::SeqCst), before + 1, "{from}");
        }
    }

    /// Null bytes lend nothing: with every other member zero the history keeps zenoh-pico's
    /// place, and with one set the bundle is refused and no release runs, since nothing was lent.
    /// Turned red by a release called with null bytes, or a bundle whose members are dropped
    /// unread when its bytes are null.
    #[cfg(feature = "advanced-lent-storage")]
    #[test]
    fn null_bytes_lend_nothing_and_refuse_any_other_member_unreleased() {
        // SAFETY: a bundle of no bytes.
        assert!(matches!(
            unsafe { take(&zext_history_storage_t::NONE, lent_span_bytes(1, 0)) },
            Ok(None)
        ));
        let released = Released(AtomicUsize::new(0));
        let mut words = vec![0u64; 8];
        let mut with_release = storage(&mut words, 0, 0, 0, &released);
        with_release.bytes = core::ptr::null_mut();
        let set = [
            with_release,
            zext_history_storage_t {
                len: 64,
                ..zext_history_storage_t::NONE
            },
            zext_history_storage_t {
                overflow: ZEXT_HISTORY_REFUSE_NEW,
                ..zext_history_storage_t::NONE
            },
        ];
        for (at, bundle) in set.iter().enumerate() {
            // SAFETY: bundles of no bytes.
            assert_eq!(
                unsafe { take(bundle, lent_span_bytes(1, 0)) }.err(),
                Some(Z_EINVAL),
                "member {at}"
            );
        }
        let reserved = zext_history_storage_t {
            reserved: [0, 0, 0, 1, 0, 0, 0],
            ..zext_history_storage_t::NONE
        };
        // SAFETY: a bundle of no bytes.
        let refused = unsafe { take(&reserved, lent_span_bytes(1, 0)) }.err();
        assert_eq!(refused, Some(crate::result::ZEXT_ERR_UNSUPPORTED));
        assert_eq!(released.0.load(Ordering::SeqCst), 0);
    }

    /// The options are read by the size rule, and options the rule refuses are not taken: their
    /// release does not run, since their members are not the library's to read; one refused for a
    /// reserved byte was read, and its release runs; null options lend nothing. Turned red by a
    /// read of the options whatever their size, or a reserved byte that leaves the bytes lent.
    #[cfg(feature = "advanced-lent-storage")]
    #[test]
    fn the_options_hold_the_size_rule_and_refused_ones_are_not_released() {
        let released = Released(AtomicUsize::new(0));
        let mut words = vec![0u64; 64];
        let whole = zext_advanced_publisher_options_t {
            storage: storage(&mut words, 0, 512, ZEXT_HISTORY_EVICT_OLDEST, &released),
            ..zext_advanced_publisher_options_t::DEFAULT
        };
        let mut taken = 0;
        let mut answered = |read: Result<Option<HistoryStorage>, ZResult>| match read {
            Ok(Some(storage)) => {
                taken += 1;
                drop(storage);
                Z_OK
            }
            Ok(None) => crate::result::Z_ERR_GENERIC,
            Err(code) => code,
        };
        crate::sized_in::the_size_rule_holds::<zext_advanced_publisher_options_t>(
            &whole,
            Z_OK,
            |at| {
                // SAFETY: the rule's buffers hold their `struct_size` bytes, and `words` is live.
                #[cfg(feature = "link-history-gate")]
                let read = unsafe { publisher_ext(at) }.map(|(storage, _)| storage);
                // SAFETY: as above.
                #[cfg(not(feature = "link-history-gate"))]
                let read = unsafe { lent_by(at, |ext| ext.storage, lent_span_bytes(1, 0)) };
                answered(read)
            },
        );
        let whole = zext_advanced_subscriber_options_t {
            storage: whole.storage,
            ..zext_advanced_subscriber_options_t::DEFAULT
        };
        crate::sized_in::the_size_rule_holds::<zext_advanced_subscriber_options_t>(
            &whole,
            Z_OK,
            |at| {
                // SAFETY: as above.
                #[cfg(feature = "link-history-gate")]
                let read = unsafe { subscriber_ext(at) }.map(|(storage, _)| storage);
                // SAFETY: as above.
                #[cfg(not(feature = "link-history-gate"))]
                let read = unsafe { lent_by(at, |ext| ext.storage, lent_span_bytes(1, 0)) };
                answered(read)
            },
        );
        // Options with a reserved byte set were read, so what they lend is let go of.
        let reserved = |members: &[crate::sized_in::Reserved]| -> usize {
            members.iter().map(|member| member.len).sum()
        };
        use crate::sized_in::SizedIn;
        let refused = reserved(<zext_advanced_publisher_options_t as SizedIn>::RESERVED)
            + reserved(<zext_advanced_subscriber_options_t as SizedIn>::RESERVED);
        assert_eq!(released.0.load(Ordering::SeqCst), taken + refused);
        let none: *const zext_advanced_subscriber_options_t = core::ptr::null();
        // SAFETY: null options are the case under test.
        assert!(matches!(
            unsafe { lent_by(none, |ext| ext.storage, lent_span_bytes(1, 0)) },
            Ok(None)
        ));
    }

    /// The subscriber's options read with the gate of each link: none for null options; the gate
    /// as asked, with the storage taken whole; a `link_history` other than 0 and 1 refused with
    /// `Z_EINVAL`, and a reserved byte of the gate set with `ZEXT_ERR_UNSUPPORTED`, each after
    /// the storage was taken, so its release runs; options that end where the gate begins gate
    /// nothing. Turned red by a refusal that leaves the bytes unreleased (the gate checked before
    /// `take`), a value other than 1 read as a gate, or the gate read past a program's
    /// `struct_size`.
    #[cfg(feature = "advanced-lent-storage")]
    #[cfg(feature = "link-history-gate")]
    #[test]
    fn the_subscriber_options_read_the_link_gate_and_release_the_bytes_of_a_refused_one() {
        use crate::result::ZEXT_ERR_UNSUPPORTED;
        let released = Released(AtomicUsize::new(0));
        let mut words = vec![0u64; 64];
        let lent = storage(&mut words, 0, 512, ZEXT_HISTORY_EVICT_OLDEST, &released);
        // The gate each read answers, the storage it took let go of at once.
        let gate = |ext: &zext_advanced_subscriber_options_t| {
            // SAFETY: `ext` and the bytes it lends are live.
            unsafe { subscriber_ext(ext) }.map(|(storage, gate)| {
                drop(storage);
                gate
            })
        };
        let none: *const zext_advanced_subscriber_options_t = core::ptr::null();
        // SAFETY: null options are the case under test.
        assert!(matches!(unsafe { subscriber_ext(none) }, Ok((None, false))));
        assert_eq!(
            gate(&zext_advanced_subscriber_options_t::DEFAULT),
            Ok(false)
        );

        let gated = zext_advanced_subscriber_options_t {
            storage: lent,
            link_history: 1,
            ..zext_advanced_subscriber_options_t::DEFAULT
        };
        assert_eq!(gate(&gated), Ok(true));
        assert_eq!(released.0.load(Ordering::SeqCst), 1, "taken, then let go");

        let other = zext_advanced_subscriber_options_t {
            link_history: 2,
            ..gated
        };
        assert_eq!(gate(&other), Err(Z_EINVAL));
        assert_eq!(
            released.0.load(Ordering::SeqCst),
            2,
            "released by the refusal"
        );

        let mut reserved = zext_advanced_subscriber_options_t {
            link_history: 0,
            ..gated
        };
        reserved.reserved_link_history[3] = 1;
        assert_eq!(gate(&reserved), Err(ZEXT_ERR_UNSUPPORTED));
        assert_eq!(
            released.0.load(Ordering::SeqCst),
            3,
            "released by the refusal"
        );

        let older = zext_advanced_subscriber_options_t {
            struct_size: crate::struct_bases::zext_advanced_subscriber_options_t,
            storage: zext_history_storage_t::NONE,
            ..gated
        };
        assert_eq!(
            gate(&older),
            Ok(false),
            "a gate past the program's size is not read"
        );
    }

    /// A build without `link-history-gate` ends the subscriber's options before the gate, so a
    /// program's gate is a byte past the struct: refused with `ZEXT_ERR_UNSUPPORTED` when set, and
    /// taken as no gate when zero. Turned red by a build that keeps the gate's bytes in its struct
    /// and reads them, or by a tail check that lets a set byte through.
    #[cfg(feature = "advanced-lent-storage")]
    #[cfg(not(feature = "link-history-gate"))]
    #[test]
    fn a_build_without_the_link_gate_refuses_one_past_the_subscriber_options() {
        use crate::result::ZEXT_ERR_UNSUPPORTED;
        /// The struct of a program built with the gate.
        #[repr(C)]
        struct WithGate {
            options: zext_advanced_subscriber_options_t,
            link_history: u8,
            reserved_link_history: [u8; 7],
        }
        let program = |link_history| WithGate {
            options: zext_advanced_subscriber_options_t {
                struct_size: core::mem::size_of::<WithGate>(),
                ..zext_advanced_subscriber_options_t::DEFAULT
            },
            link_history,
            reserved_link_history: [0; 7],
        };
        let read = |ext: &WithGate| {
            let at = core::ptr::from_ref(ext).cast::<zext_advanced_subscriber_options_t>();
            // SAFETY: `at` holds its `struct_size` readable bytes and lends none.
            unsafe { lent_by(at, |ext| ext.storage, lent_span_bytes(1, 0)) }
                .map(|storage| storage.is_none())
        };
        assert_eq!(read(&program(1)), Err(ZEXT_ERR_UNSUPPORTED));
        assert_eq!(read(&program(0)), Ok(true));
    }

    /// The publisher's options read with the wait of each link's gate: none for null options and
    /// for a wait of 0; the wait as asked, with the storage taken whole; a reserved byte of the
    /// gate set refused with `ZEXT_ERR_UNSUPPORTED` after the storage was taken, so its release
    /// runs; options that end where the gate begins gate nothing. Turned red by a refusal that
    /// leaves the bytes unreleased (the reserved bytes checked before `take`), a wait of 0 read as
    /// a gate, or the wait read past a program's `struct_size`.
    #[cfg(feature = "advanced-lent-storage")]
    #[cfg(feature = "link-history-gate")]
    #[test]
    fn the_publisher_options_read_the_link_gate_and_release_the_bytes_of_a_refused_one() {
        use crate::result::ZEXT_ERR_UNSUPPORTED;
        let released = Released(AtomicUsize::new(0));
        let mut words = vec![0u64; 64];
        let lent = storage(&mut words, 0, 512, ZEXT_HISTORY_EVICT_OLDEST, &released);
        // The wait each read answers, the storage it took let go of at once.
        let gate = |ext: &zext_advanced_publisher_options_t| {
            // SAFETY: `ext` and the bytes it lends are live.
            unsafe { publisher_ext(ext) }.map(|(storage, gate)| {
                drop(storage);
                gate.map(core::num::NonZeroU32::get)
            })
        };
        let none: *const zext_advanced_publisher_options_t = core::ptr::null();
        // SAFETY: null options are the case under test.
        assert!(matches!(unsafe { publisher_ext(none) }, Ok((None, None))));
        assert_eq!(gate(&zext_advanced_publisher_options_t::DEFAULT), Ok(None));

        let gated = zext_advanced_publisher_options_t {
            storage: lent,
            link_history_ms: 1_500,
            ..zext_advanced_publisher_options_t::DEFAULT
        };
        assert_eq!(gate(&gated), Ok(Some(1_500)));
        assert_eq!(released.0.load(Ordering::SeqCst), 1, "taken, then let go");

        let mut reserved = gated;
        reserved.reserved_link_history[2] = 1;
        assert_eq!(gate(&reserved), Err(ZEXT_ERR_UNSUPPORTED));
        assert_eq!(
            released.0.load(Ordering::SeqCst),
            2,
            "released by the refusal"
        );

        let older = zext_advanced_publisher_options_t {
            struct_size: crate::struct_bases::zext_advanced_publisher_options_t,
            storage: zext_history_storage_t::NONE,
            ..gated
        };
        assert_eq!(
            gate(&older),
            Ok(None),
            "a wait past the program's size is not read"
        );
    }

    /// A build without `link-history-gate` ends the publisher's options before the gate, so a
    /// program's wait is a byte past the struct: refused with `ZEXT_ERR_UNSUPPORTED` when set, and
    /// taken as no gate when zero. Turned red by a build that keeps the gate's bytes in its struct
    /// and reads them, or by a tail check that lets a set byte through.
    #[cfg(feature = "advanced-lent-storage")]
    #[cfg(not(feature = "link-history-gate"))]
    #[test]
    fn a_build_without_the_link_gate_refuses_one_past_the_publisher_options() {
        use crate::result::ZEXT_ERR_UNSUPPORTED;
        /// The struct of a program built with the gate.
        #[repr(C)]
        struct WithGate {
            options: zext_advanced_publisher_options_t,
            link_history_ms: u32,
            reserved_link_history: [u8; 4],
        }
        let program = |link_history_ms| WithGate {
            options: zext_advanced_publisher_options_t {
                struct_size: core::mem::size_of::<WithGate>(),
                ..zext_advanced_publisher_options_t::DEFAULT
            },
            link_history_ms,
            reserved_link_history: [0; 4],
        };
        let read = |ext: &WithGate| {
            let at = core::ptr::from_ref(ext).cast::<zext_advanced_publisher_options_t>();
            // SAFETY: `at` holds its `struct_size` readable bytes and lends none.
            unsafe { lent_by(at, |ext| ext.storage, lent_span_bytes(1, 0)) }
                .map(|storage| storage.is_none())
        };
        assert_eq!(read(&program(500)), Err(ZEXT_ERR_UNSUPPORTED));
        assert_eq!(read(&program(0)), Ok(true));
    }

    /// The defaults lend nothing and are written no further than the program's size. Turned red
    /// by a default that names bytes, or one written past `struct_size`.
    #[cfg(feature = "advanced-lent-storage")]
    #[test]
    fn the_defaults_lend_nothing_and_are_written_no_further_than_their_size() {
        let same = |a: &zext_history_storage_t, b: &zext_history_storage_t| {
            a.bytes == b.bytes
                && a.len == b.len
                && a.release.is_none() == b.release.is_none()
                && a.release_context == b.release_context
                && a.overflow == b.overflow
                && a.reserved == b.reserved
        };
        crate::sized_options::the_default_writes_no_further_than_its_size(
            ADVANCED_PUBLISHER_DEFAULTS,
            &zext_advanced_publisher_options_t::DEFAULT,
            |a, b| {
                #[cfg(feature = "link-history-gate")]
                let gate = a.link_history_ms == b.link_history_ms
                    && a.reserved_link_history == b.reserved_link_history;
                #[cfg(not(feature = "link-history-gate"))]
                let gate = true;
                same(&a.storage, &b.storage) && gate
            },
            // SAFETY: the check's buffers hold their `struct_size` bytes, or are null.
            |at| unsafe { zext_advanced_publisher_options_default(at) },
        );
        crate::sized_options::the_default_writes_no_further_than_its_size(
            ADVANCED_SUBSCRIBER_DEFAULTS,
            &zext_advanced_subscriber_options_t::DEFAULT,
            |a, b| {
                #[cfg(feature = "link-history-gate")]
                let gate = a.link_history == b.link_history
                    && a.reserved_link_history == b.reserved_link_history;
                #[cfg(not(feature = "link-history-gate"))]
                let gate = true;
                same(&a.storage, &b.storage) && gate
            },
            // SAFETY: as above.
            |at| unsafe { zext_advanced_subscriber_options_default(at) },
        );
        // SAFETY: the defaults lend no bytes.
        assert!(matches!(
            unsafe {
                take(
                    &zext_advanced_publisher_options_t::DEFAULT.storage,
                    lent_span_bytes(1, 0),
                )
            },
            Ok(None)
        ));
    }

    /// The size the door answers is the cache's arena for that many samples, one at
    /// least, written to `out`; a size past the address space is refused with `out` written 0,
    /// and a null `out` is refused. Turned red by a size other than the cache's own arithmetic,
    /// a history of no sample, or an overflow answered as a size of 0 with `Z_OK`.
    #[cfg(feature = "advanced-lent-storage")]
    #[test]
    fn the_storage_sizes_are_written_out_and_an_overflow_is_refused() {
        let mut out = 7;
        // SAFETY: `out` is a live local, or null as the case under test.
        unsafe {
            assert_eq!(zext_history_storage_size(2, 14, &mut out), Z_OK);
            assert_eq!(Some(out), told(lent_span_bytes(2, 14)));
            assert_eq!(zext_history_storage_size(0, 14, &mut out), Z_OK);
            let one = told(lent_span_bytes(1, 14));
            assert_eq!(Some(out), one, "one sample at least");
            assert_eq!(
                zext_history_storage_size(usize::MAX, 1, &mut out),
                Z_ERR_SYSTEM_OUT_OF_MEMORY
            );
            assert_eq!(out, 0);
            assert_eq!(
                zext_history_storage_size(1, 0, core::ptr::null_mut()),
                Z_ERR_NULL
            );
            out = 7;
            assert_eq!(zext_advanced_subscriber_storage_size(3, 40, &mut out), Z_OK);
            assert_eq!(Some(out), told(hold_back_bytes(3, 40)));
            assert_eq!(
                zext_advanced_subscriber_storage_size(usize::MAX, 1, &mut out),
                Z_ERR_SYSTEM_OUT_OF_MEMORY
            );
            assert_eq!(out, 0);
            assert_eq!(
                zext_advanced_subscriber_storage_size(1, 0, core::ptr::null_mut()),
                Z_ERR_NULL
            );
        }
    }

    /// A null session is refused before any clock is read, and the clock handed is let go of. Turned
    /// red by a door that reads the session unchecked, or leaves the clock with its program.
    #[test]
    fn a_history_clock_for_no_session_is_refused() {
        unsafe extern "C" fn dropped(drops: *mut c_void) {
            // SAFETY: the counter below, for the call.
            unsafe { *drops.cast::<usize>() += 1 };
        }
        let mut drops = 0usize;
        // SAFETY: a null session is the case under test.
        assert_eq!(
            unsafe {
                zext_session_set_history_clock(
                    core::ptr::null(),
                    None,
                    Some(dropped),
                    core::ptr::addr_of_mut!(drops).cast(),
                )
            },
            Z_ERR_NULL
        );
        assert_eq!(drops, 1, "the clock is taken on every path");
    }

    /// A session's history clock is let go of once, as the session closes: by `z_close`, and by a drop
    /// of the session with no close before it; one set on a closed session is let go of with the
    /// session. Turned red by a close that keeps the clock, or by one that lets go of it twice.
    #[cfg(all(
        feature = "app-transport",
        feature = "peer",
        feature = "session-step",
        feature = "config-drive",
        feature = "connectivity",
        feature = "time-base",
        feature = "multi-thread"
    ))]
    #[test]
    fn a_sessions_close_lets_go_of_its_history_clock_once() {
        use crate::sim_world::{Node, World};
        use core::sync::atomic::{AtomicUsize, Ordering};

        unsafe extern "C" fn read(_: *mut u64, _: *mut u32, _: *mut c_void) -> i8 {
            1
        }
        unsafe extern "C" fn dropped(context: *mut c_void) {
            // SAFETY: a counter of the test's, which outlives the sessions.
            let drops = unsafe { &*context.cast::<AtomicUsize>() };
            drops.fetch_add(1, Ordering::SeqCst);
        }
        let set = |node: &Node, drops: &AtomicUsize| {
            // SAFETY: the node's session is live; the counter outlives it.
            let code = unsafe {
                zext_session_set_history_clock(
                    crate::z_session_loan(node.place()),
                    Some(read),
                    Some(dropped),
                    core::ptr::from_ref(drops).cast_mut().cast(),
                )
            };
            assert_eq!(code, Z_OK);
        };
        let world = World::new();
        let (closed, late, let_go) = (
            AtomicUsize::new(0),
            AtomicUsize::new(0),
            AtomicUsize::new(0),
        );

        let mut node = world.listening();
        set(&node, &closed);
        assert_eq!(closed.load(Ordering::SeqCst), 0, "CONTROL: held");
        assert_eq!(world.close(&mut node), Z_OK);
        assert_eq!(closed.load(Ordering::SeqCst), 1, "z_close");
        set(&node, &late);
        world.let_go(node);
        assert_eq!(
            (closed.load(Ordering::SeqCst), late.load(Ordering::SeqCst)),
            (1, 1),
            "the session went"
        );

        let node = world.listening();
        set(&node, &let_go);
        world.let_go(node);
        assert_eq!(
            let_go.load(Ordering::SeqCst),
            1,
            "dropped with no close before it"
        );
        world.end([]);
    }
}
