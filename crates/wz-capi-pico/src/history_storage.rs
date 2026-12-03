// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The history doors: an advanced publisher's cache in bytes the program lends it, with a choice
//! of what a full cache does with a new sample, and a clock one session's history stamps are read
//! from (`zext.h`, `docs/design/zext-history-options.md`).
//!
//! An advanced publisher's cache keeps whole samples (key, payload, encoding, attachment, time,
//! source, kind) and answers zenoh's cache queries with them, on its own reply QoS. By default it
//! keeps them as records of its session's ring, which every cache of the session shares and which
//! lets the oldest record of any of them go for a new one. Lent bytes are the same records in the
//! program's own memory, sized for the publisher's own depth: no other cache takes them, and under
//! `ZEXT_HISTORY_REFUSE_NEW` a put the cache could keep only by letting a kept sample go is
//! refused before anything is sent.
//!
//! An advanced subscriber holds the samples its recovery and its history wait for as records of
//! one ring, by default in a span the library keeps for each subscriber. Lent bytes are that ring
//! and the queue of what it stages to hand on, in the program's memory, sized for the subscriber's
//! own wait, with the same choice of what a full ring does with a new sample.
//!
//! Lent bytes are the library's from the door's call until their release runs, once, on every
//! path once the door read the storage struct: before the door returns when it refuses, and as the
//! publisher or the subscriber is undeclared, after any answer or hand-out still reading them
//! finished.

use core::ffi::c_void;
use core::ptr::NonNull;

use wz_ext_pubsub::advanced_cache::{lent_span_bytes, Overflow};
use wz_ext_pubsub::advanced_subscriber::hold_back_bytes;

use crate::result::{ZResult, Z_EINVAL, Z_ERR_NULL};

/// What gives lent bytes back: called once with the context and the bytes the program lent.
#[allow(non_camel_case_types)]
pub type zext_history_release_fn = unsafe extern "C" fn(context: *mut c_void, bytes: *mut c_void);

/// What the library may read lent bytes on: their first byte's address is a multiple of this.
pub const ZEXT_HISTORY_STORAGE_ALIGN: usize = 8;

/// A full cache lets its oldest samples go for a new one, as a cache in the session's ring does.
pub const ZEXT_HISTORY_EVICT_OLDEST: u8 = 0;
/// A full cache refuses a new sample before it is sent (`Z_ERR_SYSTEM_OUT_OF_MEMORY`), keeping
/// every sample it holds.
pub const ZEXT_HISTORY_REFUSE_NEW: u8 = 1;

/// Bytes a program lends a history, and how they come back.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct zext_history_storage_t {
    /// The bytes of the struct the program was compiled with (`crate::sized_in`).
    pub struct_size: usize,
    /// The first byte, on `ZEXT_HISTORY_STORAGE_ALIGN`.
    pub bytes: *mut c_void,
    /// How many bytes, at least `zext_history_storage_size(1, 0)`.
    pub len: usize,
    /// Called once when the library reads the bytes no more; may be null.
    pub release: Option<zext_history_release_fn>,
    /// Handed to `release`.
    pub release_context: *mut c_void,
    /// `ZEXT_HISTORY_EVICT_OLDEST` or `ZEXT_HISTORY_REFUSE_NEW`.
    pub overflow: u8,
    /// Zero.
    pub reserved: [u8; core::mem::size_of::<usize>() - 1],
}

// The C header's layout, with no padding, on every target: a word of W bytes.
const _: () = {
    use core::mem::{offset_of, size_of};
    const W: usize = size_of::<usize>();
    assert!(offset_of!(zext_history_storage_t, bytes) == W);
    assert!(offset_of!(zext_history_storage_t, len) == 2 * W);
    assert!(offset_of!(zext_history_storage_t, release) == 3 * W);
    assert!(offset_of!(zext_history_storage_t, release_context) == 4 * W);
    assert!(offset_of!(zext_history_storage_t, overflow) == 5 * W);
    assert!(offset_of!(zext_history_storage_t, reserved) == 5 * W + 1);
    assert!(size_of::<zext_history_storage_t>() == 6 * W);
};

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are a valid struct: null bytes
// (which the doors refuse), no release, and the oldest let go.
unsafe impl crate::sized_in::SizedIn for zext_history_storage_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

/// The release a program's storage names, run once as this is dropped.
pub(crate) struct GiveBack {
    release: Option<zext_history_release_fn>,
    context: *mut c_void,
    bytes: *mut c_void,
}

// SAFETY: the program that lent the bytes answers for its release being callable from the thread
// that undeclares, which is any; the pointers are only handed back to it.
unsafe impl Send for GiveBack {}
// SAFETY: as `Send`; a shared `GiveBack` has nothing to call.
unsafe impl Sync for GiveBack {}

impl Drop for GiveBack {
    fn drop(&mut self) {
        if let Some(release) = self.release {
            // SAFETY: the program's contract for the storage it lent: the release is called once,
            // with the context and the bytes it named.
            unsafe { release(self.context, self.bytes) };
        }
    }
}

/// Bytes a program lent, read from its storage struct and checked, and what gives them back.
pub(crate) struct HistoryStorage {
    pub(crate) span: NonNull<[u8]>,
    pub(crate) overflow: Overflow,
    pub(crate) back: GiveBack,
}

/// The storage the program's struct at `at` lends: `Z_ERR_NULL`, `Z_EINVAL` or
/// `ZEXT_ERR_UNSUPPORTED` for a struct the size rule refuses (`crate::sized_in::read_in`), whose
/// release is not run; once the struct is read, its release runs on every refusal here and later:
/// `Z_ERR_NULL` for null bytes, `Z_EINVAL` for an overflow this build does not name, bytes off
/// their alignment, or fewer than one record takes.
///
/// # Safety
/// `at` is null or points at a storage struct of its `struct_size`; its bytes are writable for
/// `len` bytes and left to the library until their release runs.
pub(crate) unsafe fn take(at: *const zext_history_storage_t) -> Result<HistoryStorage, ZResult> {
    // SAFETY: the caller's.
    let storage = unsafe { crate::sized_in::read_in(at) }?;
    let back = GiveBack {
        release: storage.release,
        context: storage.release_context,
        bytes: storage.bytes,
    };
    let overflow = match storage.overflow {
        ZEXT_HISTORY_EVICT_OLDEST => Overflow::EvictOldest,
        ZEXT_HISTORY_REFUSE_NEW => Overflow::RefuseNew,
        _ => return Err(Z_EINVAL),
    };
    let Some(bytes) = NonNull::new(storage.bytes.cast::<u8>()) else {
        return Err(Z_ERR_NULL);
    };
    if bytes.as_ptr() as usize % ZEXT_HISTORY_STORAGE_ALIGN != 0
        || lent_span_bytes(1, 0).is_none_or(|least| storage.len < least)
    {
        return Err(Z_EINVAL);
    }
    Ok(HistoryStorage {
        span: NonNull::slice_from_raw_parts(bytes, storage.len),
        overflow,
        back,
    })
}

/// Declare an advanced publisher (as `ze_declare_advanced_publisher`) whose cache keeps its samples
/// in the bytes `storage` lends, with its overflow: whole samples, answered to zenoh's cache
/// queries on the cache options' reply QoS. `options` must enable the cache; its `max_samples`
/// bounds the samples kept as the bytes do.
///
/// The bytes are released once on every path after the struct was read: before this returns
/// when it refuses, and during the publisher's undeclare otherwise.
///
/// `Z_OK`; every code `ze_declare_advanced_publisher` answers; `Z_ERR_NULL` for null storage
/// or bytes; `Z_EINVAL` for a storage struct the size rule refuses, an unknown overflow, bytes off
/// `ZEXT_HISTORY_STORAGE_ALIGN` or fewer than `zext_history_storage_size(1, 0)`, or options
/// that enable no cache; `ZEXT_ERR_UNSUPPORTED` for a struct with a field this build lacks. A
/// struct the size rule refuses, or a null one, is not released.
///
/// # Safety
/// As `ze_declare_advanced_publisher`'s; `storage` is null or points at a storage struct of its
/// `struct_size`, whose bytes are writable and left to the library until their release.
#[no_mangle]
pub unsafe extern "C" fn zext_declare_advanced_publisher_in(
    session: *const crate::session::z_loaned_session_t,
    pub_: *mut crate::advanced::ze_owned_advanced_publisher_t,
    keyexpr: *const crate::abi::z_loaned_keyexpr_t,
    options: *const crate::advanced::ze_advanced_publisher_options_t,
    storage: *const zext_history_storage_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's.
        let storage = match unsafe { take(storage) } {
            Ok(storage) => storage,
            Err(code) => {
                if !pub_.is_null() {
                    // SAFETY: the caller's: a non-null handle is writable.
                    unsafe { *pub_ = crate::advanced::ze_owned_advanced_publisher_t::null_value() };
                }
                return code;
            }
        };
        // SAFETY: the caller's.
        unsafe {
            crate::advanced::declare_advanced_publisher(
                session,
                pub_,
                keyexpr,
                options,
                Some(storage),
            )
        }
    })
}

/// The bytes of storage a history of `samples` samples (one at least) takes when each sample's
/// key, payload, encoding schema and attachment together take at most `sample_bytes`; 0 when the
/// size does not fit the address space.
#[no_mangle]
pub extern "C" fn zext_history_storage_size(samples: usize, sample_bytes: usize) -> usize {
    crate::ffi::guard_val(|| lent_span_bytes(samples, sample_bytes).unwrap_or(0))
}

/// Declare an advanced subscriber (as `ze_declare_advanced_subscriber`) that holds the samples its
/// recovery and its history wait for in the bytes `storage` lends, sized for this subscriber,
/// rather than in the span the library keeps for each subscriber (`ADVANCED_SUBSCRIBER_PENDING_BYTES`):
/// the held samples and the queue of what is staged to be handed on lie in them alike.
///
/// A sample the bytes have no room for, under `ZEXT_HISTORY_EVICT_OLDEST`, gives up the wait: what
/// its source holds is delivered first, in order, each hole given up told to the miss listeners,
/// and then it. Under `ZEXT_HISTORY_REFUSE_NEW` it is not held and not delivered, and what is held
/// stays: a sequenced source's sample is then a hole its recovery asks for again or tells the miss
/// listeners of once given up; a timestamped source's is lost.
///
/// The bytes are released once on every path after the struct was read: before this returns when
/// it refuses, and as the subscriber is undeclared otherwise, once no sample it held is read.
///
/// `Z_OK`; every code `ze_declare_advanced_subscriber` answers; `Z_ERR_NULL` for null storage
/// or bytes; `Z_EINVAL` for a storage struct the size rule refuses, an unknown overflow, bytes off
/// `ZEXT_HISTORY_STORAGE_ALIGN` or fewer than `zext_advanced_subscriber_storage_size(1, 0)`;
/// `ZEXT_ERR_UNSUPPORTED` for a struct with a field this build lacks. A struct the size rule
/// refuses, or a null one, is not released. The closure is consumed on every path once `sub` and
/// `callback` are not null.
///
/// # Safety
/// As `ze_declare_advanced_subscriber`'s; `storage` is null or points at a storage struct of
/// its `struct_size`, whose bytes are writable and left to the library until their release.
#[no_mangle]
pub unsafe extern "C" fn zext_declare_advanced_subscriber_in(
    session: *const crate::session::z_loaned_session_t,
    sub: *mut crate::advanced::ze_owned_advanced_subscriber_t,
    keyexpr: *const crate::abi::z_loaned_keyexpr_t,
    callback: *mut crate::pubsub::z_moved_closure_sample_t,
    options: *mut crate::advanced::ze_advanced_subscriber_options_t,
    storage: *const zext_history_storage_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's.
        let storage = match unsafe { take(storage) } {
            Ok(storage) => storage,
            Err(code) => {
                if !sub.is_null() && !callback.is_null() {
                    // SAFETY: the caller's: a non-null handle is writable, and a non-null closure
                    // is a valid moved one, let go of here as the refusal consumes it.
                    unsafe {
                        *sub = crate::advanced::ze_owned_advanced_subscriber_t::null_value();
                        drop(crate::advanced::take_sample_closure(callback));
                    }
                }
                return code;
            }
        };
        // SAFETY: the caller's.
        unsafe {
            crate::advanced::declare_advanced_subscriber(
                session,
                sub,
                keyexpr,
                callback,
                options,
                Some(storage),
            )
        }
    })
}

/// The bytes of storage an advanced subscriber's hold-back takes (`zext_declare_advanced_subscriber_in`)
/// to hold `samples` samples (one at least) whose key, payload, encoding schema and attachment
/// together take at most `sample_bytes` each, with the queue of what it stages to hand on; 0 when
/// the size does not fit the address space.
#[no_mangle]
pub extern "C" fn zext_advanced_subscriber_storage_size(
    samples: usize,
    sample_bytes: usize,
) -> usize {
    crate::ffi::guard_val(|| hold_back_bytes(samples, sample_bytes).unwrap_or(0))
}

/// Set the clock the advanced publishers of `session` stamp their samples' times from, in place of
/// the session's node clock: every such sample, a put and a delete, of every advanced publisher of
/// the session, declared before or after. A null `read` gives the stamps back to the node clock.
/// Stamps still never go back: a clock behind the last time the session gave is stamped past it.
/// While the clock cannot say the time (`read` answers non-zero), a put or a delete is refused with
/// `Z_ERR_TIMESTAMP_GENERATION_FAILED` and nothing is sent. The clock is the program's choice,
/// so the `trusted-only` policy of `zext_clock_report` does not hold it back.
///
/// `Z_OK`; `Z_ERR_NULL` for a null session.
///
/// # Safety
/// `session` is null or a live loaned session. `read` is safe to call from any thread with
/// `context` for as long as it is set; once this returns with another clock or none, the library
/// starts no call of it, though one already under way may still be running.
#[no_mangle]
pub unsafe extern "C" fn zext_session_history_clock(
    session: *const crate::session::z_loaned_session_t,
    read: Option<crate::last_timestamp::HistoryReadFn>,
    context: *mut c_void,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's.
        let Some(handle) = (unsafe { crate::session::session_handle(session) }) else {
            return Z_ERR_NULL;
        };
        // SAFETY: the caller's contract for `read` and `context`.
        let clock =
            read.map(|read| unsafe { crate::last_timestamp::HistoryClock::new(read, context) });
        handle.ext.time.set_history_clock(clock);
        crate::result::Z_OK
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    use core::sync::atomic::{AtomicUsize, Ordering};

    /// How many times `count_release` ran, per test.
    struct Released(AtomicUsize);

    unsafe extern "C" fn count_release(context: *mut c_void, _bytes: *mut c_void) {
        // SAFETY: the tests hand a live `Released`.
        unsafe {
            (*context.cast::<Released>())
                .0
                .fetch_add(1, Ordering::SeqCst)
        };
    }

    /// A storage struct over `words`, at `offset` bytes into them and `len` long.
    fn storage(
        words: &mut [u64],
        offset: usize,
        len: usize,
        overflow: u8,
        released: &Released,
    ) -> zext_history_storage_t {
        zext_history_storage_t {
            reserved: [0; core::mem::size_of::<usize>() - 1],
            struct_size: core::mem::size_of::<zext_history_storage_t>(),
            bytes: words.as_mut_ptr().cast::<u8>().wrapping_add(offset).cast(),
            len,
            release: Some(count_release),
            release_context: core::ptr::from_ref(released).cast_mut().cast(),
            overflow,
        }
    }

    /// Storage the door can use is taken whole, and its release runs once, when what took it is
    /// let go of; a refused one is released before the refusal answers: an unknown overflow, null
    /// bytes, bytes off their alignment, fewer than one record. Turned red by a refusal that
    /// leaves the program's bytes unreleased, or one that releases twice.
    #[test]
    fn storage_is_taken_or_refused_and_released_once_either_way() {
        let released = Released(AtomicUsize::new(0));
        let mut words = vec![0u64; 64];
        let least = zext_history_storage_size(1, 0);
        assert_eq!(least, 32 + 88);
        let whole = storage(&mut words, 0, 512, ZEXT_HISTORY_REFUSE_NEW, &released);
        // SAFETY: the struct and its bytes are live.
        let taken = unsafe { take(&whole) }.expect("taken");
        assert_eq!(taken.span.len(), 512);
        assert_eq!(taken.overflow, Overflow::RefuseNew);
        assert_eq!(released.0.load(Ordering::SeqCst), 0, "held while taken");
        drop(taken);
        assert_eq!(released.0.load(Ordering::SeqCst), 1);

        let mut null = storage(&mut words, 0, 512, 0, &released);
        null.bytes = core::ptr::null_mut();
        let refused = [
            (storage(&mut words, 0, 512, 2, &released), Z_EINVAL),
            (null, Z_ERR_NULL),
            (storage(&mut words, 4, 256, 0, &released), Z_EINVAL),
            (storage(&mut words, 0, least - 8, 0, &released), Z_EINVAL),
        ];
        for (at, (struct_, code)) in refused.iter().enumerate() {
            // SAFETY: as above.
            assert_eq!(unsafe { take(struct_) }.err(), Some(*code), "refusal {at}");
            assert_eq!(
                released.0.load(Ordering::SeqCst),
                2 + at,
                "released at {at}"
            );
        }
    }

    /// The storage struct is read by the size rule, and a struct the rule refuses is not taken:
    /// its release does not run, since its fields are not the library's to read. Turned red by a
    /// read of the struct whatever its size.
    #[test]
    fn the_storage_struct_holds_the_size_rule_and_a_refused_one_is_not_released() {
        let released = Released(AtomicUsize::new(0));
        let mut words = vec![0u64; 64];
        let whole = storage(&mut words, 0, 512, ZEXT_HISTORY_EVICT_OLDEST, &released);
        let mut taken = 0;
        crate::sized_in::the_size_rule_holds(&whole, crate::result::Z_OK, |at| {
            // SAFETY: the rule's buffers hold their `struct_size` bytes, and `words` is live.
            match unsafe { take(at) } {
                Ok(storage) => {
                    taken += 1;
                    drop(storage);
                    crate::result::Z_OK
                }
                Err(code) => code,
            }
        });
        assert_eq!(released.0.load(Ordering::SeqCst), taken);
    }

    /// The size the door answers is a ring's state and the records, and 0 past the address space.
    /// Turned red by a size that leaves out the ring's state or the records' alignment.
    #[test]
    fn the_storage_size_is_the_rings_state_and_whole_records() {
        assert_eq!(zext_history_storage_size(2, 14), 32 + 2 * 104);
        assert_eq!(
            zext_history_storage_size(0, 14),
            32 + 104,
            "one sample at least"
        );
        assert_eq!(zext_history_storage_size(usize::MAX, 1), 0);
    }

    /// A null session is refused before any clock is read. Turned red by a door that reads the
    /// session unchecked.
    #[test]
    fn a_history_clock_for_no_session_is_refused() {
        // SAFETY: a null session is the case under test.
        assert_eq!(
            unsafe { zext_session_history_clock(core::ptr::null(), None, core::ptr::null_mut()) },
            Z_ERR_NULL
        );
    }
}
