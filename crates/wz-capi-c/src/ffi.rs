// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The panic guard every exported symbol runs inside.
//!
//! A Rust panic unwinding across an `extern "C"` boundary aborts the process
//! (and, before Rust 1.71, was undefined). A C program that passed a bad
//! argument should get an error CODE, not a dead process, so every export
//! catches and maps.
//!
//! The fallback is [`Z_EINVAL`](crate::result::Z_EINVAL) rather than a dedicated
//! "we panicked" code, because zenoh-c has no such code and inventing one would
//! put a value in a C program's error handling that upstream's vocabulary does
//! not contain.

use std::panic::{catch_unwind, AssertUnwindSafe};

use crate::result::{ZResult, Z_EINVAL};

/// Write the one value a door reads to `out`, zero on every error: `Z_OK`; `Z_ENULL` for a null
/// `out`; the code that says why there is none.
///
/// # Safety
/// `out` is null or writable.
// Which doors name it is the build's features' choice.
#[allow(dead_code)]
pub(crate) unsafe fn value_into<T: Default>(out: *mut T, value: Result<T, ZResult>) -> ZResult {
    if out.is_null() {
        return crate::result::Z_ENULL;
    }
    let (value, code) = match value {
        Ok(value) => (value, crate::result::Z_OK),
        Err(code) => (T::default(), code),
    };
    // SAFETY: the caller's.
    unsafe { out.write(value) };
    code
}

/// The bytes of storage a program is told to give for what `layout` says, written to `out` as
/// [`value_into`] does.
///
/// # Safety
/// `out` is null or writable.
#[cfg(any(feature = "app-transport", feature = "time-base"))]
pub(crate) unsafe fn told_into(out: *mut usize, layout: core::alloc::Layout) -> ZResult {
    // SAFETY: the caller's.
    unsafe { value_into(out, Ok(wz_capi_port::lent::Lent::told(layout))) }
}

/// A raw C pointer the caller has asserted is safe to move across threads: a
/// handler queue's items and a task's argument, which the C side hands over for
/// another thread to use. The safety obligation stays with the C caller; this is
/// the FFI trust boundary, not a claim wz can check. A closure's context is held
/// by `CClosure`, whose type states zenoh-c's contract itself.
#[derive(Clone, Copy)]
pub(crate) struct SendPtr(pub(crate) *mut std::ffi::c_void);

// SAFETY: the zenoh-c closure ABI makes the C `context` single-owner and
// non-aliased across the call/drop lifecycle, so moving the opaque pointer onto
// the drive thread is exactly what a native zenoh-c subscriber already does.
unsafe impl Send for SendPtr {}

/// A zenoh-c closure `{ context, call, drop }` adopted from the C side, generic
/// over the plane's `call` signature.
///
/// zenoh-c's closure families (sample, query, reply, matching status, miss, the
/// group's) are the same struct modulo the callback type and share one
/// contract, which zenoh-c states on every closure constructor
/// (`zenoh_commons.h` @ `Closures are not guaranteed not to be called
/// concurrently.`): `call` may run on any thread, two calls may overlap,
/// `call` never runs once `drop` has started, and `drop` runs once, after
/// every call has ended. A C program written for zenoh-c keeps its context
/// sound under that contract, so the closure is `Send` and `Sync` here as
/// zenoh-c's own closure types are, whichever thread a plane calls it from.
///
/// The parts are private and read through [`Self::callback`] and
/// [`Self::context`]: a Rust closure that calls the C one names the whole
/// value and so captures it whole, owning the `drop(context)`, rather than
/// copying out a raw pointer that is neither `Send` nor `Sync` and leaving
/// the value to drop where the Rust closure was made.
pub(crate) struct CClosure<C> {
    context: *mut std::ffi::c_void,
    call: C,
    drop: Option<unsafe extern "C" fn(*mut std::ffi::c_void)>,
}

// SAFETY: zenoh-c's closure contract (the type's doc): the C side makes its
// context usable from any thread, and `drop` runs only from this value's own
// `Drop`, which no call can overlap because a call borrows the value.
unsafe impl<C: Send> Send for CClosure<C> {}

// SAFETY: as for `Send`: zenoh-c's closures may be called concurrently, and
// this wrapper only reads its parts.
unsafe impl<C: Sync> Sync for CClosure<C> {}

impl<C> CClosure<C> {
    /// The closure `callback` holds, taken out of its slot ([`crate::abi::take`]), the
    /// `drop(context)` this value's from here; `None` for a null slot. A gravestone is a closure
    /// that calls nothing and drops nothing, as zenoh-c takes one.
    ///
    /// # Safety
    /// `callback` null or a valid, writable moved closure.
    pub(crate) unsafe fn take<M>(callback: *mut M) -> Option<Self>
    where
        M: crate::abi::Moved,
        M::Owned: Into<Self>,
    {
        // SAFETY: the caller's contract.
        unsafe { crate::abi::take(callback) }.map(Into::into)
    }

    /// The closure of the three words of an owned one.
    pub(crate) fn new(
        context: *mut std::ffi::c_void,
        call: C,
        drop: Option<unsafe extern "C" fn(*mut std::ffi::c_void)>,
    ) -> Self {
        Self {
            context,
            call,
            drop,
        }
    }

    /// The context the C callback is handed with each call.
    pub(crate) fn context(&self) -> *mut std::ffi::c_void {
        self.context
    }
}

impl<C: Copy> CClosure<C> {
    /// The C callback, `None` for a closure made without one.
    pub(crate) fn callback(&self) -> C {
        self.call
    }

    /// The closure's three words, its function, its context and its drop, for a holder that owes
    /// the `drop(context)` from here: a sink of the port, which keeps them where it lies.
    #[cfg(any(feature = "liveliness", feature = "query"))]
    pub(crate) fn into_parts(
        self,
    ) -> (
        C,
        *mut std::ffi::c_void,
        Option<unsafe extern "C" fn(*mut std::ffi::c_void)>,
    ) {
        let owed = std::mem::ManuallyDrop::new(self);
        (owed.call, owed.context, owed.drop)
    }
}

impl<C> Drop for CClosure<C> {
    fn drop(&mut self) {
        if let Some(dropfn) = self.drop.take() {
            // SAFETY: zenoh-c's contract — drop runs once, never concurrently
            // with call. An unwind across the C boundary is UB, so guard it.
            let ctx = self.context;
            let _ = catch_unwind(AssertUnwindSafe(|| unsafe {
                dropfn(ctx);
            }));
        }
    }
}

/// Run `body`, mapping a panic onto [`Z_EINVAL`].
pub(crate) fn guarded<F>(body: F) -> ZResult
where
    F: FnOnce() -> ZResult,
{
    catch_unwind(AssertUnwindSafe(body)).unwrap_or(Z_EINVAL)
}

/// Run `body`, returning `fallback` if it panics — for exports whose return type
/// is not a status code.
pub(crate) fn guard_val<F, T>(fallback: T, body: F) -> T
where
    F: FnOnce() -> T,
{
    catch_unwind(AssertUnwindSafe(body)).unwrap_or(fallback)
}

#[cfg(test)]
mod closure_tests {
    use super::CClosure;
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static DROPPED: AtomicUsize = AtomicUsize::new(0);

    unsafe extern "C" fn count_drop(_context: *mut c_void) {
        DROPPED.fetch_add(1, Ordering::SeqCst);
    }

    type Callback = Option<unsafe extern "C" fn(*mut c_void)>;

    /// Hands back a closure that a sink of the port may hold: called from any thread.
    fn shared<F: Fn() + Send + Sync + 'static>(sink: F) -> F {
        sink
    }

    /// A Rust closure that calls a C closure through its readers takes it whole: it may be called
    /// from any thread, and the C `drop` runs once, with it, not where it was made. Turned red
    /// (as a build failure) by a reader that hands out a part a capture copies, and by a sink that
    /// leaves the C closure behind to drop at once.
    #[test]
    fn a_sink_takes_its_c_closure_whole_and_drops_it_with_itself() {
        let closure: CClosure<Callback> =
            CClosure::new(std::ptr::null_mut(), None, Some(count_drop));
        let sink = shared(move || {
            assert!(closure.callback().is_none() && closure.context().is_null());
        });
        sink();
        assert_eq!(DROPPED.load(Ordering::SeqCst), 0, "held while the sink is");
        drop(sink);
        assert_eq!(
            DROPPED.load(Ordering::SeqCst),
            1,
            "dropped once, with the sink"
        );
    }
}
