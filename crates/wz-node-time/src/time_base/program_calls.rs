// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A time base the program supplies, made from the calls a C ABI's door is handed: the read of
//! the program's time and the program's drop of its context. Both C ABIs make theirs here (the
//! pico ABI's `zext_time_base_new_in`, the zenoh-c ABI's `wz_capi_c_time_base_new_in`) and name only
//! their types and result codes; what a time base is and how a session runs on it are the
//! enclosing module's. The calls are the time base's program as they are, so a reading calls the
//! program's read and nothing between.

use core::ffi::c_void;
use core::ptr::NonNull;

use super::{DropCall, Program, ReadCall, TimeBase, TimeBaseHold, TimeBaseStorage};

/// The program's read of its time: nanoseconds since an epoch of its choosing.
pub type NowFn = unsafe extern "C" fn(context: *mut c_void) -> u64;

/// The program's `drop(context)`, run once when the time base is gone.
pub type DropFn = unsafe extern "C" fn(context: *mut c_void);

/// A time base over the program's `now_ns` and `drop` with `context`, lying in `storage`, and its
/// first hold; `None` while a hold of the time base `storage` holds stands, and nothing of the
/// program's is then called. Each ABI header's threading contract is the program's promise that its
/// read may be made from any thread of the library.
///
/// # Safety
/// `now_ns` must be safe to call with `context` from any thread for as long as a hold of the time
/// base remains, and `drop`, when given, once with it after the last read.
pub unsafe fn over_calls(
    storage: &'static TimeBaseStorage,
    context: *mut c_void,
    now_ns: NowFn,
    drop: Option<DropFn>,
) -> Option<TimeBaseHold> {
    let base = storage.base()?;
    // SAFETY: the caller's contract.
    Some(unsafe { reading(base, context, now_ns, drop) })
}

/// A time base over the program's calls as [`over_calls`] makes one, lying at `at`, and its first
/// hold. What `at` held before is not read, and the memory is the program's again, to free or to
/// give anew, once `drop` was called: nothing of the time base is read or written from that call on.
///
/// # Safety
/// `at` starts writable memory of [`super::TIME_BASE_LAYOUT`], which stays where it is and is used
/// for nothing else until `drop` is called, or for as long as the program runs where it is `None`;
/// the calls as [`over_calls`] states.
pub unsafe fn over_calls_at(
    at: NonNull<u8>,
    context: *mut c_void,
    now_ns: NowFn,
    drop: Option<DropFn>,
) -> TimeBaseHold {
    let at = at.cast::<TimeBase>();
    // SAFETY: the caller's contract: memory for a time base, which no hold has until the one made
    // here, and which outlives the last.
    unsafe {
        at.write(TimeBase::new());
        reading(at.as_ref(), context, now_ns, drop)
    }
}

/// The first hold of `base`, which no hold has, reading the program's calls.
///
/// # Safety
/// The calls as [`over_calls`] states.
unsafe fn reading(
    base: &'static TimeBase,
    context: *mut c_void,
    now_ns: NowFn,
    drop: Option<DropFn>,
) -> TimeBaseHold {
    let program = Program {
        context,
        // SAFETY: a call of the C ABI made through a pointer of its `-unwind` form is
        // ABI-compatible (`fn`, "ABI compatibility"); the signatures are otherwise the same.
        now_ns: unsafe { core::mem::transmute::<NowFn, ReadCall>(now_ns) },
        // SAFETY: as above.
        drop: drop.map(|drop| unsafe { core::mem::transmute::<DropFn, DropCall>(drop) }),
    };
    TimeBaseHold::over(base, program)
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

    /// The program's time and how often its drop ran.
    #[derive(Default)]
    struct Program {
        now_ns: AtomicU64,
        drops: AtomicUsize,
    }

    unsafe extern "C" fn read(context: *mut c_void) -> u64 {
        // SAFETY: the test's own context, alive for the test.
        unsafe { (*(context as *const Program)).now_ns.load(Ordering::SeqCst) }
    }

    unsafe extern "C" fn dropped(context: *mut c_void) {
        // SAFETY: as above.
        unsafe {
            (*(context as *const Program))
                .drops
                .fetch_add(1, Ordering::SeqCst)
        };
    }

    #[test]
    fn the_programs_read_is_the_time_and_its_drop_runs_once_with_the_last_hold() {
        let program = Program::default();
        program.now_ns.store(42, Ordering::SeqCst);
        let context = &program as *const Program as *mut c_void;
        static STORAGE: TimeBaseStorage = TimeBaseStorage::new();
        // SAFETY: `program` outlives every hold below.
        let hold = unsafe { over_calls(&STORAGE, context, read, Some(dropped)) }
            .expect("a storage of its own");
        assert_eq!(hold.now_ns(), 42);
        let other = hold.clone();
        drop(hold);
        assert_eq!(program.drops.load(Ordering::SeqCst), 0, "a hold remains");
        drop(other);
        assert_eq!(program.drops.load(Ordering::SeqCst), 1);
    }
}
