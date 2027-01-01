// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `z_mutex_*` / `z_condvar_*` — pico's MULTI-THREAD sync surface.
//!
//! Like [`crate::platform`], these carry no zenoh semantics. They are here
//! because upstream's programs block on them while waiting for a zenoh event:
//! `z_get.c` arms a condvar, fires the query, and waits for the reply closure
//! to signal it. Measured against the 32 upstream examples, the ten symbols of
//! this module are the COMPLETE missing set for `z_get.c` — the canonical
//! querier program links with nothing else added.
//!
//! ## Why these operate on the caller's bytes, and why that is not a shortcut
//!
//! Every other owned type in this crate hides a `Box::into_raw` handle in the
//! value's leading pointer slot (see [`crate::abi`]). These two cannot, and the
//! reason is measured rather than stylistic: pico's `z_owned_mutex_t` is 40 B
//! and `z_owned_condvar_t` is 48 B on Linux, which are exactly
//! `sizeof(pthread_mutex_t)` and `sizeof(pthread_cond_t)`. That is not a
//! coincidence — pico's unix backend types `_z_mutex_t` AS `pthread_mutex_t`
//! (`vendor/zenoh-pico/include/zenoh-pico/system/platform/unix.h`), its Windows
//! backend types it as `SRWLOCK`, and the C program stack-allocates the struct
//! through pico's own header before wz sees it. The layout is therefore already
//! decided by the header the program compiled against, and the only
//! implementation that can be correct is the one pico itself ships for that
//! host: call the host's own primitives on those bytes (`src/system/unix/
//! system.c:132-204`, `src/system/windows/system.c:118-233`). Those calls are the
//! host layer in `crate::os`; the exports below are the null checks and the panic
//! guards around it, and the code each refusal is answered with (`crate::os::answers`).
//!
//! A handle-in-slot-0 design would *compile* and then corrupt: the C side is
//! entitled to copy the struct by value (`z_mutex_take` copies `src->_this`),
//! which is well-defined for a pthread object being moved before first use and
//! meaningless for a boxed Rust handle whose address the map keyed on.
//!
//! ## The condvar clock is load-bearing
//!
//! On a Unix `z_condvar_init` sets `CLOCK_MONOTONIC` on the condattr before
//! `pthread_cond_init`, mirroring pico (`system.c:160-166`). Skipping it leaves
//! glibc's default `CLOCK_REALTIME`, and since [`crate::platform::z_clock_now`]
//! is `CLOCK_MONOTONIC`, a deadline computed from it would be interpreted
//! against a different epoch — `z_condvar_wait_until` would return immediately
//! or hang for the wall-clock/uptime skew. The two calls only agree because
//! both name the same clock. Windows has no such choice to make: its wait takes
//! a relative timeout, which the backend derives from the counter reading.

use core::ffi::c_void;

use crate::abi::TypeFacts;
use crate::ffi::guarded;
use crate::os::{self, answers};
use crate::platform::z_clock_t;
use crate::result::{ZResult, Z_ERR_NULL, Z_OK};

// ---------------------------------------------------------------------------
// Mutex
// ---------------------------------------------------------------------------

/// pico `z_owned_mutex_t` — `{ _z_mutex_t _val }`, and `_z_mutex_t` is the host's
/// own mutex: `pthread_mutex_t` on unix (40 B measured against the vendored
/// headers on Linux) and `SRWLOCK` on Windows (one pointer).
///
/// `z_loaned_mutex_t` and `z_moved_mutex_t` are the same bytes at the same
/// address (`_val` is at offset 0 and `_this` is the whole owned struct), so
/// the loan / move / drop family below is pointer identity — pico's own macro
/// expansion is `return &obj->_val` and `return (z_moved_*_t *)(obj)`
/// (`api/olv_macros.h:102-103, 211-212`).
pub type z_owned_mutex_t = os::RawMutex;
/// Loaned mutex — see [`z_owned_mutex_t`]; identical layout at offset 0.
pub type z_loaned_mutex_t = os::RawMutex;
/// Moved mutex — see [`z_owned_mutex_t`]; identical layout at offset 0.
pub type z_moved_mutex_t = os::RawMutex;

/// The facts of an owned mutex the rule's bodies read: the host's own value, live while any byte
/// of it is set, let go of by the host's destroy. A mutex a host leaves all zero when it is
/// initialised (glibc's default one) reads as the gravestone, and holds nothing a destroy would
/// give back.
const MUTEX: TypeFacts =
    TypeFacts::of_bytes(core::mem::size_of::<z_owned_mutex_t>(), Some(destroy_mutex));

/// The release of a live mutex.
///
/// # Safety
/// `block` is an initialised, unlocked mutex.
unsafe fn destroy_mutex(block: *mut u8) -> ZResult {
    answers::of_call(os::mutex_destroy(block.cast()))
}

/// Initialise a mutex in the caller's storage (pico `z_mutex_init`).
#[no_mangle]
pub unsafe extern "C" fn z_mutex_init(m: *mut z_owned_mutex_t) -> ZResult {
    guarded(|| {
        if m.is_null() {
            return Z_ERR_NULL;
        }
        answers::of_call(os::mutex_init(m))
    })
}

/// Destroy a mutex (pico `z_mutex_drop`) and leave it null; a null mutex, the one a move leaves,
/// is no mutex and is not destroyed again.
#[no_mangle]
pub unsafe extern "C" fn z_mutex_drop(m: *mut z_moved_mutex_t) -> ZResult {
    crate::abi::owned_row!(drop z_owned_mutex_t, z_mutex_drop, facts || MUTEX);
    guarded(|| {
        if m.is_null() {
            return Z_ERR_NULL;
        }
        crate::abi::obj_retire(m.cast(), Z_OK, MUTEX)
    })
}

/// Loan a mutex immutably (pico `z_mutex_loan`) — `&obj->_val`, offset 0.
#[no_mangle]
pub unsafe extern "C" fn z_mutex_loan(m: *const z_owned_mutex_t) -> *const z_loaned_mutex_t {
    m
}

/// Loan a mutex mutably (pico `z_mutex_loan_mut`) — `&obj->_val`, offset 0.
#[no_mangle]
pub unsafe extern "C" fn z_mutex_loan_mut(m: *mut z_owned_mutex_t) -> *mut z_loaned_mutex_t {
    m
}

/// Move a mutex (pico `z_mutex_move`) — the identity cast pico's macro emits.
#[no_mangle]
pub unsafe extern "C" fn z_mutex_move(m: *mut z_owned_mutex_t) -> *mut z_moved_mutex_t {
    m
}

/// Take ownership out of a moved mutex (pico `z_mutex_take`): the struct copy, and the source
/// left null, all zero, as every owned type's move leaves it, so a drop of the source passes over
/// it and the mutex is destroyed once, by the drop of `obj`. zenoh-pico's own null-ing hook for a
/// system type is `{ (void)obj; }` and leaves the source as it was.
///
/// It returns nothing, as pico declares it (`api/olv_macros.h` @
/// `attribute void prefix##_##name##_take(`): a status here would be a value
/// pico's header gives a C caller no way to read. A NULL argument copies
/// nothing.
#[no_mangle]
pub unsafe extern "C" fn z_mutex_take(obj: *mut z_owned_mutex_t, src: *mut z_moved_mutex_t) {
    crate::abi::owned_row!(take z_owned_mutex_t, z_mutex_take, facts || MUTEX);
    crate::abi::obj_move(obj.cast(), src.cast(), MUTEX);
}

/// Lock, blocking (pico `z_mutex_lock`).
#[no_mangle]
pub unsafe extern "C" fn z_mutex_lock(m: *mut z_loaned_mutex_t) -> ZResult {
    guarded(|| {
        if m.is_null() {
            return Z_ERR_NULL;
        }
        answers::of_call(os::mutex_lock(m))
    })
}

/// Try to lock without blocking (pico `z_mutex_try_lock`): `_Z_ERR_SYSTEM_GENERIC` for a mutex
/// already held, on every host.
///
/// Exported even though no upstream example calls it. The asymmetry this crate
/// was bitten by — `z_put_options_default` absent while the get/queryable
/// siblings were present — comes from exporting only the members a witness
/// happened to exercise, so the family goes out whole.
#[no_mangle]
pub unsafe extern "C" fn z_mutex_try_lock(m: *mut z_loaned_mutex_t) -> ZResult {
    guarded(|| {
        if m.is_null() {
            return Z_ERR_NULL;
        }
        answers::of_call(os::mutex_try_lock(m))
    })
}

/// Unlock (pico `z_mutex_unlock`).
#[no_mangle]
pub unsafe extern "C" fn z_mutex_unlock(m: *mut z_loaned_mutex_t) -> ZResult {
    guarded(|| {
        if m.is_null() {
            return Z_ERR_NULL;
        }
        answers::of_call(os::mutex_unlock(m))
    })
}

// ---------------------------------------------------------------------------
// Condition variable
// ---------------------------------------------------------------------------

/// pico `z_owned_condvar_t` — `{ _z_condvar_t _val }`: `pthread_cond_t` on
/// unix (48 B measured) and `CONDITION_VARIABLE` on Windows (one pointer).
/// Loan / move share the address, as for the mutex.
pub type z_owned_condvar_t = os::RawCondvar;
/// Loaned condvar — see [`z_owned_condvar_t`].
pub type z_loaned_condvar_t = os::RawCondvar;
/// Moved condvar — see [`z_owned_condvar_t`].
pub type z_moved_condvar_t = os::RawCondvar;

/// The facts of an owned condvar the rule's bodies read, as [`MUTEX`]'s.
const CONDVAR: TypeFacts = TypeFacts::of_bytes(
    core::mem::size_of::<z_owned_condvar_t>(),
    Some(destroy_condvar),
);

/// The release of a live condvar.
///
/// # Safety
/// `block` is an initialised condvar nobody waits on.
unsafe fn destroy_condvar(block: *mut u8) -> ZResult {
    answers::of_call(os::condvar_destroy(block.cast()))
}

/// Initialise a condvar (pico `z_condvar_init`).
///
/// On a Unix the clock is set through a `pthread_condattr_t` exactly as pico does
/// (`system.c:160-166`); see this module's header for why the choice is
/// load-bearing rather than incidental.
#[no_mangle]
pub unsafe extern "C" fn z_condvar_init(cv: *mut z_owned_condvar_t) -> ZResult {
    guarded(|| {
        if cv.is_null() {
            return Z_ERR_NULL;
        }
        answers::of_call(os::condvar_init(cv))
    })
}

/// Destroy a condvar (pico `z_condvar_drop`) and leave it null, as [`z_mutex_drop`] does.
#[no_mangle]
pub unsafe extern "C" fn z_condvar_drop(cv: *mut z_moved_condvar_t) -> ZResult {
    crate::abi::owned_row!(drop z_owned_condvar_t, z_condvar_drop, facts || CONDVAR);
    guarded(|| {
        if cv.is_null() {
            return Z_ERR_NULL;
        }
        crate::abi::obj_retire(cv.cast(), Z_OK, CONDVAR)
    })
}

/// Loan a condvar immutably (pico `z_condvar_loan`).
#[no_mangle]
pub unsafe extern "C" fn z_condvar_loan(cv: *const z_owned_condvar_t) -> *const z_loaned_condvar_t {
    cv
}

/// Loan a condvar mutably (pico `z_condvar_loan_mut`).
#[no_mangle]
pub unsafe extern "C" fn z_condvar_loan_mut(cv: *mut z_owned_condvar_t) -> *mut z_loaned_condvar_t {
    cv
}

/// Move a condvar (pico `z_condvar_move`).
#[no_mangle]
pub unsafe extern "C" fn z_condvar_move(cv: *mut z_owned_condvar_t) -> *mut z_moved_condvar_t {
    cv
}

/// Take ownership out of a moved condvar (pico `z_condvar_take`): the struct copy, the source
/// left null, and no status, as [`z_mutex_take`].
#[no_mangle]
pub unsafe extern "C" fn z_condvar_take(obj: *mut z_owned_condvar_t, src: *mut z_moved_condvar_t) {
    crate::abi::owned_row!(take z_owned_condvar_t, z_condvar_take, facts || CONDVAR);
    crate::abi::obj_move(obj.cast(), src.cast(), CONDVAR);
}

/// Wake one waiter (pico `z_condvar_signal`).
#[no_mangle]
pub unsafe extern "C" fn z_condvar_signal(cv: *mut z_loaned_condvar_t) -> ZResult {
    guarded(|| {
        if cv.is_null() {
            return Z_ERR_NULL;
        }
        answers::of_call(os::condvar_signal(cv))
    })
}

/// Wait, releasing `m` (pico `z_condvar_wait`).
#[no_mangle]
pub unsafe extern "C" fn z_condvar_wait(
    cv: *mut z_loaned_condvar_t,
    m: *mut z_loaned_mutex_t,
) -> ZResult {
    guarded(|| {
        if cv.is_null() || m.is_null() {
            return Z_ERR_NULL;
        }
        answers::of_call(os::condvar_wait(cv, m))
    })
}

/// Wait until an ABSOLUTE monotonic deadline (pico `z_condvar_wait_until`).
///
/// A timeout is [`Z_ETIMEDOUT`](crate::result::Z_ETIMEDOUT) and NOT the generic system error,
/// because that distinction is the whole point of the call: pico special-cases the timeout
/// ahead of its generic system-error check (`system.c:199-203` on a Unix,
/// `system.c:223-229` on Windows), and a caller that cannot tell "deadline
/// reached" from "the system refused" has no way to decide whether to retry.
#[no_mangle]
pub unsafe extern "C" fn z_condvar_wait_until(
    cv: *mut z_loaned_condvar_t,
    m: *mut z_loaned_mutex_t,
    abstime: *const z_clock_t,
) -> ZResult {
    guarded(|| {
        if cv.is_null() || m.is_null() || abstime.is_null() {
            return Z_ERR_NULL;
        }
        answers::of_wait(os::condvar_wait_until(cv, m, &*abstime))
    })
}

// ---------------------------------------------------------------------------
// R311y559 — Task, cancellation token, and the `z_internal_*_null` trio
// ---------------------------------------------------------------------------
//
// Every export below is a symbol the real `libzenohpico.so` defines and this
// cdylib did not (`wz-integration-tests/tests/pico_abi_symbol_census.rs`).
// A pico program that starts its own worker — upstream's own `z_ping.c` shape
// — could not link at all.

/// pico `z_owned_task_t` — `{ _z_task_t _val }`: `pthread_t` on unix and a thread
/// `HANDLE` on Windows, one pointer-sized word either way. 8 B MEASURED against the
/// built library's own headers on a Unix, not inferred.
///
/// As with mutex and condvar, the loaned / moved forms are the same bytes at
/// the same address, so the family is pointer identity.
pub type z_owned_task_t = os::RawTask;
/// Loaned task — see [`z_owned_task_t`].
pub type z_loaned_task_t = os::RawTask;
/// Moved task — see [`z_owned_task_t`].
pub type z_moved_task_t = os::RawTask;

/// pico `z_task_attr_t` — `pthread_attr_t` on unix: 56 B on x86_64 glibc and Android, 64 B on
/// aarch64 glibc and on macOS, where Darwin's pthread types are a signature word plus an opaque
/// block (`__sig` and `__opaque[56]`). On Windows it is `void *` and unused. The
/// sizes are pinned in the host layer, one row per measured target, so that a target whose layout
/// is not the one a size was measured on fails the build instead of writing past the
/// caller's storage.
pub type z_task_attr_t = os::TaskAttr;

/// Start a thread running `fun(arg)` (pico `z_task_init`): `_Z_ERR_SYSTEM_TASK_FAILED` when the
/// host gives none, on every host.
///
/// A real host thread, because upstream's is: the handle a caller gets back is a
/// real `pthread_t` (or thread `HANDLE`) it may hand to `z_task_join`, and a Rust
/// `JoinHandle` cannot be one. `attr` is passed through to `pthread_create` rather
/// than ignored — a program setting a stack size on a constrained target is the
/// reason the parameter exists — and Windows, like pico there, has no use for it.
///
/// # Safety
/// `task` must be valid and writable; `attr` must be null or a valid
/// `z_task_attr_t`; `fun` must be a valid C function pointer.
#[no_mangle]
pub unsafe extern "C" fn z_task_init(
    task: *mut z_owned_task_t,
    attr: *mut z_task_attr_t,
    fun: Option<extern "C" fn(*mut c_void) -> *mut c_void>,
    arg: *mut c_void,
) -> ZResult {
    guarded(|| {
        if task.is_null() {
            return Z_ERR_NULL;
        }
        *task = os::TASK_NULL;
        let Some(entry) = fun else {
            return Z_ERR_NULL;
        };
        answers::of_start(os::task_spawn(task, attr, entry, arg))
    })
}

/// Wait for a task to finish (pico `z_task_join`).
///
/// # Safety
/// `task` must be null or a valid moved task this crate started.
#[no_mangle]
pub unsafe extern "C" fn z_task_join(task: *mut z_moved_task_t) -> ZResult {
    guarded(|| {
        if task.is_null() {
            return Z_ERR_NULL;
        }
        // A null handle is an already-joined / never-started task: nothing is left to wait for
        // (cell `z_task_join 1 gravestone`).
        if *task == os::TASK_NULL {
            return Z_OK;
        }
        let handle = *task;
        *task = os::TASK_NULL;
        answers::of_call(os::task_join(handle))
    })
}

/// The facts of an owned task the rule's bodies read: the host's thread handle, live while any
/// byte of it is set (`os::TASK_NULL` is all zero on every host), let go of by its detach.
const TASK: TypeFacts =
    TypeFacts::of_bytes(core::mem::size_of::<z_owned_task_t>(), Some(detach_task));

/// The release of a live task: its detach.
///
/// # Safety
/// `block` is a started task's handle, not joined or detached yet.
unsafe fn detach_task(block: *mut u8) -> ZResult {
    answers::of_call(os::task_detach(block.cast::<os::RawTask>().read()))
}

/// Release a task WITHOUT waiting (pico `z_task_detach`) and leave it null; a null task, the one
/// a move or a join leaves, is passed over.
///
/// # Safety
/// As [`z_task_join`].
#[no_mangle]
pub unsafe extern "C" fn z_task_detach(task: *mut z_moved_task_t) -> ZResult {
    crate::abi::owned_row!(drop z_owned_task_t, z_task_detach, facts || TASK);
    guarded(|| {
        if task.is_null() {
            return Z_ERR_NULL;
        }
        crate::abi::obj_retire(task.cast(), Z_OK, TASK)
    })
}

/// Drop a task (pico `z_task_drop`) — upstream documents this as EXACTLY
/// `z_task_detach`, so it delegates rather than repeating the body.
///
/// # Safety
/// As [`z_task_join`].
#[no_mangle]
pub unsafe extern "C" fn z_task_drop(task: *mut z_moved_task_t) -> ZResult {
    crate::abi::owned_row!(drop z_owned_task_t, z_task_drop, facts || TASK);
    z_task_detach(task)
}

/// Borrow a task (pico `z_task_loan`) — pointer identity.
///
/// # Safety
/// `task` must be null or a valid owned task.
#[no_mangle]
pub unsafe extern "C" fn z_task_loan(task: *const z_owned_task_t) -> *const z_loaned_task_t {
    task
}

/// Mutably borrow a task (pico `z_task_loan_mut`).
///
/// # Safety
/// As [`z_task_loan`].
#[no_mangle]
pub unsafe extern "C" fn z_task_loan_mut(task: *mut z_owned_task_t) -> *mut z_loaned_task_t {
    task
}

/// Move-cast a task (pico `z_task_move`).
///
/// # Safety
/// As [`z_task_loan`].
#[no_mangle]
pub unsafe extern "C" fn z_task_move(task: *mut z_owned_task_t) -> *mut z_moved_task_t {
    task
}

/// Take a task out of a moved wrapper (pico `z_task_take`), zeroing the source.
///
/// # Safety
/// Both pointers must be null or valid and writable.
#[no_mangle]
pub unsafe extern "C" fn z_task_take(dst: *mut z_owned_task_t, src: *mut z_moved_task_t) {
    crate::abi::owned_row!(take z_owned_task_t, z_task_take, facts || TASK);
    crate::abi::obj_move(dst.cast(), src.cast(), TASK);
}

/// Zero an owned task (pico `z_internal_task_null`).
///
/// # Safety
/// `task` must be null or valid and writable.
#[no_mangle]
pub unsafe extern "C" fn z_internal_task_null(task: *mut z_owned_task_t) {
    crate::abi::owned_row!(null z_owned_task_t, z_internal_task_null, facts || TASK);
    if !task.is_null() {
        *task = os::TASK_NULL;
    }
}

/// Zero an owned mutex (pico `z_internal_mutex_null`).
///
/// Zeroing rather than `pthread_mutex_init`: upstream's `_null` family marks a
/// value as ABSENT, and a caller then asks `z_mutex_init` for a live one. An
/// initialised-but-"null" mutex would leak the pthread object at every
/// subsequent `z_mutex_init` on the same storage.
///
/// # Safety
/// `m` must be null or valid and writable.
#[no_mangle]
pub unsafe extern "C" fn z_internal_mutex_null(m: *mut z_owned_mutex_t) {
    crate::abi::owned_row!(null z_owned_mutex_t, z_internal_mutex_null, facts || MUTEX);
    if !m.is_null() {
        core::ptr::write_bytes(m.cast::<u8>(), 0, core::mem::size_of::<z_owned_mutex_t>());
    }
}

/// Zero an owned condvar (pico `z_internal_condvar_null`).
///
/// # Safety
/// `cv` must be null or valid and writable.
#[no_mangle]
pub unsafe extern "C" fn z_internal_condvar_null(cv: *mut z_owned_condvar_t) {
    crate::abi::owned_row!(null z_owned_condvar_t, z_internal_condvar_null, facts || CONDVAR);
    if !cv.is_null() {
        core::ptr::write_bytes(
            cv.cast::<u8>(),
            0,
            core::mem::size_of::<z_owned_condvar_t>(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::result::{Z_ERR_SYSTEM_GENERIC, Z_ETIMEDOUT};

    // The ABI claim this module rests on, that the owned structs a C program
    // stack-allocates through pico's header are the sizes of the host's own objects,
    // is asserted in the host layer next to each backend (`os/unix.rs` against the
    // host C compiler's `sizeof`, `os/windows.rs` at compile time), because the sizes
    // are a property of the host and not of these exports.

    /// A task started through the export runs the C function with its argument, and
    /// the join returns only after it has finished: the end-to-end proof, on every
    /// host, that `z_task_init` hands the backend a handle `z_task_join` can wait on.
    #[test]
    fn a_task_runs_its_function_and_join_waits_for_it() {
        use std::sync::atomic::{AtomicBool, Ordering};
        static RAN: AtomicBool = AtomicBool::new(false);
        extern "C" fn body(arg: *mut c_void) -> *mut c_void {
            std::thread::sleep(std::time::Duration::from_millis(50));
            assert_eq!(arg as usize, 0x5eed);
            RAN.store(true, Ordering::SeqCst);
            std::ptr::null_mut()
        }
        let mut task: z_owned_task_t = os::TASK_NULL;
        // SAFETY: a live local, and a function with the right C signature.
        unsafe {
            assert_eq!(
                z_task_init(
                    &mut task,
                    std::ptr::null_mut(),
                    Some(body),
                    core::ptr::without_provenance_mut::<c_void>(0x5eed)
                ),
                Z_OK
            );
            assert!(task != os::TASK_NULL, "a started task has a handle");
            assert_eq!(z_task_join(z_task_move(&mut task)), Z_OK);
            assert!(task == os::TASK_NULL, "a joined task is zeroed");
            // Joining again is the idempotent success upstream's is.
            assert_eq!(z_task_join(z_task_move(&mut task)), Z_OK);
        }
        assert!(
            RAN.load(Ordering::SeqCst),
            "join returned before the thread ran"
        );
    }

    /// The null task is all zero bits on every host, the gravestone the rule's bodies read, so a
    /// task a move, a join or a detach leaves reads as no task to a drop. Turned red by a host
    /// whose `TASK_NULL` sets a byte.
    #[test]
    fn the_null_task_is_the_gravestone() {
        let null = os::TASK_NULL;
        // SAFETY: the bytes of a live local of the type.
        let bytes = unsafe {
            core::slice::from_raw_parts(
                (&null as *const z_owned_task_t).cast::<u8>(),
                core::mem::size_of::<z_owned_task_t>(),
            )
        };
        assert!(bytes.iter().all(|&byte| byte == 0));
    }

    /// The bytes of an owned mutex.
    fn mutex_bytes(m: &z_owned_mutex_t) -> &[u8] {
        // SAFETY: the bytes of a live value of the type.
        unsafe {
            core::slice::from_raw_parts(
                (m as *const z_owned_mutex_t).cast::<u8>(),
                core::mem::size_of::<z_owned_mutex_t>(),
            )
        }
    }

    /// A moved mutex is destroyed once: the take leaves the source all zero, whose drop passes
    /// over it, and the drop of the target destroys the mutex and leaves it null too; a null
    /// pointer is refused. Turned red by a take that leaves its source as it was (the copy alone),
    /// or a drop that destroys what its block does not hold.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the take moves the host's mutex by its bytes, as zenoh-pico's does (`include/zenoh-pico/api/olv_macros.h` @ `*obj = src->_this;`), which POSIX leaves undefined and the interpreter refuses"
    )]
    fn a_moved_mutex_is_destroyed_once() {
        // SAFETY: live locals of the type, each handed to the exports once per step.
        unsafe {
            let mut m: z_owned_mutex_t = core::mem::zeroed();
            assert_eq!(z_mutex_init(&mut m), Z_OK);
            let mut moved: z_owned_mutex_t = core::mem::zeroed();
            z_mutex_take(&mut moved, z_mutex_move(&mut m));
            assert!(mutex_bytes(&m).iter().all(|&byte| byte == 0));
            assert_eq!(z_mutex_drop(z_mutex_move(&mut m)), Z_OK);
            assert_eq!(z_mutex_lock(z_mutex_loan_mut(&mut moved)), Z_OK);
            assert_eq!(z_mutex_unlock(z_mutex_loan_mut(&mut moved)), Z_OK);
            assert_eq!(z_mutex_drop(z_mutex_move(&mut moved)), Z_OK);
            assert!(mutex_bytes(&moved).iter().all(|&byte| byte == 0));
            assert_eq!(z_mutex_drop(core::ptr::null_mut()), Z_ERR_NULL);
        }
    }

    /// A detached task is released without waiting and keeps running to its end.
    #[test]
    fn a_detached_task_keeps_running() {
        use std::sync::atomic::{AtomicBool, Ordering};
        static RAN: AtomicBool = AtomicBool::new(false);
        extern "C" fn body(_arg: *mut c_void) -> *mut c_void {
            RAN.store(true, Ordering::SeqCst);
            std::ptr::null_mut()
        }
        let mut task: z_owned_task_t = os::TASK_NULL;
        // SAFETY: a live local, and a function with the right C signature.
        unsafe {
            assert_eq!(
                z_task_init(
                    &mut task,
                    std::ptr::null_mut(),
                    Some(body),
                    std::ptr::null_mut()
                ),
                Z_OK
            );
            assert_eq!(z_task_detach(z_task_move(&mut task)), Z_OK);
            assert!(task == os::TASK_NULL, "a detached task is zeroed");
        }
        // No deadline: a thread that never ran is a hang the lane's progress limit ends, where a
        // bound of the wall clock would fail a run whose host was only slow to schedule it.
        while !RAN.load(Ordering::SeqCst) {
            std::thread::yield_now();
        }
    }

    /// loan / loan_mut / move are pointer identity in pico's macro expansion,
    /// so a round trip must return the address it was handed. A future
    /// "improvement" that boxed the value would break the C side's own
    /// `z_loan`/`z_move` `_Generic` dispatch silently; this catches it.
    #[test]
    fn mutex_loan_and_move_are_pointer_identity() {
        let mut m: z_owned_mutex_t = unsafe { std::mem::zeroed() };
        let p = &mut m as *mut z_owned_mutex_t;
        unsafe {
            assert_eq!(z_mutex_loan(p), p as *const _);
            assert_eq!(z_mutex_loan_mut(p), p);
            assert_eq!(z_mutex_move(p), p);
        }
    }

    /// A real lock/unlock cycle through the exported entry points, which is
    /// what `z_get.c` performs around its condvar wait. `try_lock` is expected
    /// to REFUSE while the mutex is held — the discriminator that separates a
    /// working mutex from one whose `lock` is a no-op returning `Z_OK`.
    #[test]
    fn mutex_lock_excludes_and_try_lock_refuses_while_held() {
        let mut m: z_owned_mutex_t = unsafe { std::mem::zeroed() };
        let p = &mut m as *mut z_owned_mutex_t;
        unsafe {
            assert_eq!(z_mutex_init(p), Z_OK);
            assert_eq!(z_mutex_lock(z_mutex_loan_mut(p)), Z_OK);
            assert_eq!(
                z_mutex_try_lock(z_mutex_loan_mut(p)),
                Z_ERR_SYSTEM_GENERIC,
                "try_lock must refuse a mutex this thread already holds"
            );
            assert_eq!(z_mutex_unlock(z_mutex_loan_mut(p)), Z_OK);
            assert_eq!(z_mutex_try_lock(z_mutex_loan_mut(p)), Z_OK);
            assert_eq!(z_mutex_unlock(z_mutex_loan_mut(p)), Z_OK);
            assert_eq!(z_mutex_drop(z_mutex_move(p)), Z_OK);
        }
    }

    /// The `z_get.c` shape end to end: a waiter blocks on the condvar under the
    /// mutex and a second thread signals it. Green proves the pair actually
    /// blocks and wakes; a `z_condvar_wait` that returned immediately would
    /// also pass, which is why the signalling thread sets the flag FIRST and
    /// the waiter loops on it — the assertion is on the flag, not on reaching
    /// the line.
    #[test]
    fn condvar_signal_wakes_a_real_waiter() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::Arc;

        struct Pair(z_owned_mutex_t, z_owned_condvar_t);
        // SAFETY: pthread objects are explicitly shareable across threads; the
        // pointer wrapper exists only because raw pointers are not `Send`. Both threads reach
        // the pair by its places alone: a `&mut` of it on each would race.
        struct Ptr(*mut Pair);
        unsafe impl Send for Ptr {}

        let mut pair = Box::new(Pair(unsafe { std::mem::zeroed() }, unsafe {
            std::mem::zeroed()
        }));
        let raw = &mut *pair as *mut Pair;
        unsafe {
            assert_eq!(z_mutex_init(core::ptr::addr_of_mut!((*raw).0)), Z_OK);
            assert_eq!(z_condvar_init(core::ptr::addr_of_mut!((*raw).1)), Z_OK);
        }

        let ready = Arc::new(AtomicBool::new(false));
        let signalled = Arc::new(AtomicBool::new(false));
        let (r2, s2) = (Arc::clone(&ready), Arc::clone(&signalled));
        let moved = Ptr(raw);
        let signaller = std::thread::spawn(move || {
            let p = moved;
            while !r2.load(Ordering::SeqCst) {
                std::thread::yield_now();
            }
            unsafe {
                assert_eq!(
                    z_mutex_lock(z_mutex_loan_mut(core::ptr::addr_of_mut!((*p.0).0))),
                    Z_OK
                );
                s2.store(true, Ordering::SeqCst);
                assert_eq!(
                    z_condvar_signal(z_condvar_loan_mut(core::ptr::addr_of_mut!((*p.0).1))),
                    Z_OK
                );
                assert_eq!(
                    z_mutex_unlock(z_mutex_loan_mut(core::ptr::addr_of_mut!((*p.0).0))),
                    Z_OK
                );
            }
        });

        unsafe {
            assert_eq!(
                z_mutex_lock(z_mutex_loan_mut(core::ptr::addr_of_mut!((*raw).0))),
                Z_OK
            );
            ready.store(true, Ordering::SeqCst);
            while !signalled.load(Ordering::SeqCst) {
                assert_eq!(
                    z_condvar_wait(
                        z_condvar_loan_mut(core::ptr::addr_of_mut!((*raw).1)),
                        z_mutex_loan_mut(core::ptr::addr_of_mut!((*raw).0))
                    ),
                    Z_OK
                );
            }
            assert_eq!(
                z_mutex_unlock(z_mutex_loan_mut(core::ptr::addr_of_mut!((*raw).0))),
                Z_OK
            );
        }
        signaller.join().expect("signalling thread");
        assert!(signalled.load(Ordering::SeqCst));

        unsafe {
            assert_eq!(
                z_condvar_drop(z_condvar_move(core::ptr::addr_of_mut!((*raw).1))),
                Z_OK
            );
            assert_eq!(
                z_mutex_drop(z_mutex_move(core::ptr::addr_of_mut!((*raw).0))),
                Z_OK
            );
        }
    }

    /// `wait_until` with a deadline already in the past must report
    /// [`Z_ETIMEDOUT`], not the generic system error and not `Z_OK`. This is
    /// also the assertion that catches a condvar initialised on the WRONG
    /// clock: `z_clock_now` is the monotonic clock, so a `CLOCK_REALTIME`
    /// condvar reads a deadline taken from it as ~55 years in the past on a
    /// typical Unix host — still a timeout, but a deadline in the FUTURE would
    /// then also time out instantly, which the second half asserts against.
    /// Written against the exports alone, so it runs on every host: a past
    /// deadline is a reading taken before a short sleep, a future one a reading
    /// advanced by `z_clock_advance_ms`.
    #[test]
    fn wait_until_times_out_and_respects_the_monotonic_clock() {
        let mut m: z_owned_mutex_t = unsafe { std::mem::zeroed() };
        let mut cv: z_owned_condvar_t = unsafe { std::mem::zeroed() };
        unsafe {
            assert_eq!(z_mutex_init(&mut m), Z_OK);
            assert_eq!(z_condvar_init(&mut cv), Z_OK);
            assert_eq!(z_mutex_lock(z_mutex_loan_mut(&mut m)), Z_OK);

            let past = crate::platform::z_clock_now();
            assert_eq!(crate::platform::z_sleep_ms(20), Z_OK);
            assert_eq!(wait_out(&mut cv, &mut m, &past), Z_ETIMEDOUT);

            // A FUTURE monotonic deadline must actually wait. Measured, because
            // "it returned Z_ETIMEDOUT" alone cannot tell a correct clock from
            // a wrong one — only the elapsed time can.
            let started = std::time::Instant::now();
            let mut soon = crate::platform::z_clock_now();
            crate::platform::z_clock_advance_ms(&mut soon, 150);
            assert_eq!(wait_out(&mut cv, &mut m, &soon), Z_ETIMEDOUT);
            assert!(
                started.elapsed() >= std::time::Duration::from_millis(100),
                "a future monotonic deadline returned in {:?}; the condvar is not \
                 on the monotonic clock",
                started.elapsed()
            );

            assert_eq!(z_mutex_unlock(z_mutex_loan_mut(&mut m)), Z_OK);
            assert_eq!(z_condvar_drop(z_condvar_move(&mut cv)), Z_OK);
            assert_eq!(z_mutex_drop(z_mutex_move(&mut m)), Z_OK);
        }
    }

    /// What a real host refuses is answered by the table's codes: a wait until a time that is none,
    /// a join of a task started detached, and a task whose stack is past the address space. Linux alone
    /// can be made to refuse each. Turned red by a backend that says a refusal is a deadline, or by
    /// an export that answers one row by another's.
    #[cfg(all(target_os = "linux", target_env = "gnu", target_pointer_width = "64"))]
    #[test]
    fn a_hosts_own_refusals_are_answered_by_the_table() {
        use crate::result::Z_ERR_SYSTEM_TASK_FAILED;
        use std::sync::mpsc;

        extern "C" fn outlives_its_join(arg: *mut c_void) -> *mut c_void {
            // SAFETY: the channel ends the test leaked for this thread.
            let ends = unsafe { Box::from_raw(arg.cast::<Ends>()) };
            ends.0.recv().expect("the test says it was answered");
            ends.1.send(()).expect("the test waits for the task");
            core::ptr::null_mut()
        }
        extern "C" fn never(_: *mut c_void) -> *mut c_void {
            core::ptr::null_mut()
        }
        type Ends = (mpsc::Receiver<()>, mpsc::Sender<()>);

        let mut m: z_owned_mutex_t = unsafe { std::mem::zeroed() };
        let mut cv: z_owned_condvar_t = unsafe { std::mem::zeroed() };
        unsafe {
            assert_eq!(z_mutex_init(&mut m), Z_OK);
            assert_eq!(z_condvar_init(&mut cv), Z_OK);
            assert_eq!(z_mutex_lock(z_mutex_loan_mut(&mut m)), Z_OK);
            let mut none = crate::platform::z_clock_now();
            none.tv_nsec = 1_000_000_000;
            assert_eq!(wait_out(&mut cv, &mut m, &none), Z_ERR_SYSTEM_GENERIC);
            assert_eq!(z_mutex_unlock(z_mutex_loan_mut(&mut m)), Z_OK);
            assert_eq!(z_condvar_drop(z_condvar_move(&mut cv)), Z_OK);
            assert_eq!(z_mutex_drop(z_mutex_move(&mut m)), Z_OK);
        }

        // A refusal no second join of the same task follows, as one of a task that joins itself needs:
        // ThreadSanitizer forgets a thread at its first join, refused or not, and stops at the next.
        let (answered, waits) = mpsc::channel();
        let (says, ended) = mpsc::channel();
        let ends: Box<Ends> = Box::new((waits, says));
        let mut task: z_owned_task_t = os::TASK_NULL;
        unsafe {
            let mut attr: z_task_attr_t = std::mem::zeroed();
            assert_eq!(libc::pthread_attr_init(&mut attr), 0);
            let detached = libc::PTHREAD_CREATE_DETACHED;
            assert_eq!(libc::pthread_attr_setdetachstate(&mut attr, detached), 0);
            let arg = Box::into_raw(ends).cast::<c_void>();
            let started = z_task_init(&mut task, &mut attr, Some(outlives_its_join), arg);
            assert_eq!(started, Z_OK);
            // The task runs until it is told, so its handle names a thread as it is refused.
            assert_eq!(z_task_join(z_task_move(&mut task)), Z_ERR_SYSTEM_GENERIC);
            answered.send(()).expect("the task waits to be told");
            assert_eq!(ended.recv(), Ok(()));
            libc::pthread_attr_destroy(&mut attr);
        }

        unsafe {
            let mut attr: z_task_attr_t = std::mem::zeroed();
            assert_eq!(libc::pthread_attr_init(&mut attr), 0);
            assert_eq!(libc::pthread_attr_setstacksize(&mut attr, 1 << 60), 0);
            let started = z_task_init(&mut task, &mut attr, Some(never), core::ptr::null_mut());
            assert_eq!(started, Z_ERR_SYSTEM_TASK_FAILED);
            libc::pthread_attr_destroy(&mut attr);
        }
    }

    /// A wait on `cv` until `deadline`, waited again over each wake that is no timeout: a timed
    /// wait may return early with no signal (a spurious wake, which POSIX allows), and no signal is
    /// sent here, so only the deadline ends it. Its answer: the first that is not `Z_OK`.
    ///
    /// # Safety
    /// `cv` and `m` are initialised, and `m` is held by the calling thread.
    unsafe fn wait_out(
        cv: &mut z_owned_condvar_t,
        m: &mut z_owned_mutex_t,
        deadline: &crate::platform::z_clock_t,
    ) -> ZResult {
        loop {
            // SAFETY: the caller's.
            let answer = unsafe {
                z_condvar_wait_until(z_condvar_loan_mut(cv), z_mutex_loan_mut(m), deadline)
            };
            if answer != Z_OK {
                return answer;
            }
        }
    }

    /// The bytes of `value`, for comparing two host objects without using a copy of one, which
    /// the host's threading library does not promise to allow.
    fn bytes_of<T>(value: &T) -> Vec<u8> {
        // SAFETY: a live reference, read as the bytes it spans.
        unsafe {
            std::slice::from_raw_parts((value as *const T).cast::<u8>(), std::mem::size_of::<T>())
                .to_vec()
        }
    }

    /// `take` moves the host object, with no status: the destination holds the source's bytes
    /// after it and the source is left all zero, whose drop passes over it; a NULL on either side
    /// copies nothing and leaves the source live. Turned red by a take that leaves its source as it
    /// was, pico's own copy.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the take moves the host's mutex and condvar by their bytes, as zenoh-pico's does (`include/zenoh-pico/api/olv_macros.h` @ `*obj = src->_this;`), which POSIX leaves undefined and the interpreter refuses"
    )]
    fn take_moves_the_host_object_and_a_null_copies_nothing() {
        unsafe {
            let mut src: z_owned_mutex_t = std::mem::zeroed();
            assert_eq!(z_mutex_init(&mut src), Z_OK);
            let mut dst: z_owned_mutex_t = std::mem::zeroed();
            core::ptr::write_bytes(&mut dst as *mut z_owned_mutex_t, 0xA5, 1);
            let before = bytes_of(&dst);
            z_mutex_take(&mut dst, std::ptr::null_mut());
            z_mutex_take(std::ptr::null_mut(), z_mutex_move(&mut src));
            assert_eq!(
                bytes_of(&dst),
                before,
                "a NULL source copied into the mutex"
            );
            let live = bytes_of(&src);
            z_mutex_take(&mut dst, z_mutex_move(&mut src));
            assert_eq!(bytes_of(&dst), live);
            assert!(bytes_of(&src).iter().all(|&byte| byte == 0));
            assert_eq!(z_mutex_drop(z_mutex_move(&mut src)), Z_OK);
            assert_eq!(z_mutex_drop(z_mutex_move(&mut dst)), Z_OK);

            let mut csrc: z_owned_condvar_t = std::mem::zeroed();
            assert_eq!(z_condvar_init(&mut csrc), Z_OK);
            let mut cdst: z_owned_condvar_t = std::mem::zeroed();
            core::ptr::write_bytes(&mut cdst as *mut z_owned_condvar_t, 0xA5, 1);
            let cbefore = bytes_of(&cdst);
            z_condvar_take(&mut cdst, std::ptr::null_mut());
            z_condvar_take(std::ptr::null_mut(), z_condvar_move(&mut csrc));
            assert_eq!(
                bytes_of(&cdst),
                cbefore,
                "a NULL source copied into the condvar"
            );
            let clive = bytes_of(&csrc);
            z_condvar_take(&mut cdst, z_condvar_move(&mut csrc));
            assert_eq!(bytes_of(&cdst), clive);
            assert!(bytes_of(&csrc).iter().all(|&byte| byte == 0));
            assert_eq!(z_condvar_drop(z_condvar_move(&mut csrc)), Z_OK);
            assert_eq!(z_condvar_drop(z_condvar_move(&mut cdst)), Z_OK);
        }
    }
}
