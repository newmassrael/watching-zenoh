// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The functions an MCU image links for the platform's `os` (its module doc), made on the test
//! process's host, for a test build with neither `std` nor `os-sys`, of this crate or of one over
//! it (`image-stand-in`, which only a dev-dependency names): the kernel arm's tests run on the host
//! linked as an image would link them, where without these the test binary has no definition of a
//! name the kernel arm calls. The locks are the host's own calls (`wz-host-sync`), as every lock
//! of a crate the cooperative pico links is, and so is the sleep; the threads are the test process's
//! `std`. The places are the kernel arm's, so each object here fits the words it states
//! (`MUTEX_WORDS`, `CONDVAR_WORDS`).

extern crate std;

use core::cell::Cell;
use core::ffi::{c_int, c_void};
use core::sync::atomic::{AtomicUsize, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use std::vec::Vec;
use wz_host_sync::{Condvar, Mutex};

/// A kernel's mutex: held or not, under a lock of the process's that is never held across a call,
/// so a thread holds it from its `wz_os_mutex_lock` to its `wz_os_mutex_unlock` as a kernel's.
struct StandInMutex {
    held: Mutex<bool>,
    freed: Condvar,
}

/// A kernel's condition variable: the count of its notifications, which a waiter reads before it
/// lets the mutex go, so a notification made after that is not lost.
struct StandInCondvar {
    notified: Mutex<u64>,
    changed: Condvar,
}

const _: () = assert!(
    core::mem::size_of::<StandInMutex>() <= 16 * core::mem::size_of::<usize>()
        && core::mem::align_of::<StandInMutex>() <= 8,
    "a stand-in mutex fits the place the kernel arm makes it in"
);
const _: () = assert!(
    core::mem::size_of::<StandInCondvar>() <= 12 * core::mem::size_of::<usize>()
        && core::mem::align_of::<StandInCondvar>() <= 8,
    "a stand-in condition variable fits the place the kernel arm makes it in"
);

/// The object made in `place`.
///
/// # Safety
/// `place` holds a `T` this module made there, not yet ended.
unsafe fn placed<'a, T>(place: *mut c_void) -> &'a T {
    // SAFETY: the caller's contract.
    unsafe { &*place.cast::<T>() }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn wz_os_mutex_init(place: *mut c_void) {
    // SAFETY: the kernel arm hands a place of its own, aligned and large enough (asserted above).
    unsafe {
        place.cast::<StandInMutex>().write(StandInMutex {
            held: Mutex::new(false),
            freed: Condvar::new(),
        });
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn wz_os_mutex_lock(mutex: *mut c_void) {
    // SAFETY: the kernel arm hands a mutex `wz_os_mutex_init` made, not yet ended.
    let mutex = unsafe { placed::<StandInMutex>(mutex) };
    let mut held = mutex.held.lock();
    while *held {
        held = mutex.freed.wait(held);
    }
    *held = true;
}

#[unsafe(no_mangle)]
unsafe extern "C" fn wz_os_mutex_try_lock(mutex: *mut c_void) -> c_int {
    // SAFETY: as for `wz_os_mutex_lock`.
    let mutex = unsafe { placed::<StandInMutex>(mutex) };
    let mut held = mutex.held.lock();
    if *held {
        return 1;
    }
    *held = true;
    0
}

#[unsafe(no_mangle)]
unsafe extern "C" fn wz_os_mutex_unlock(mutex: *mut c_void) {
    // SAFETY: as for `wz_os_mutex_lock`.
    let mutex = unsafe { placed::<StandInMutex>(mutex) };
    *mutex.held.lock() = false;
    mutex.freed.notify_one();
}

#[unsafe(no_mangle)]
unsafe extern "C" fn wz_os_mutex_destroy(mutex: *mut c_void) {
    // SAFETY: a mutex `wz_os_mutex_init` made, ended once, in its place.
    unsafe { core::ptr::drop_in_place(mutex.cast::<StandInMutex>()) }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn wz_os_condvar_init(place: *mut c_void) {
    // SAFETY: as for `wz_os_mutex_init`, of a condition variable.
    unsafe {
        place.cast::<StandInCondvar>().write(StandInCondvar {
            notified: Mutex::new(0),
            changed: Condvar::new(),
        });
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn wz_os_condvar_wait(condvar: *mut c_void, mutex: *mut c_void) {
    // SAFETY: the kernel arm hands a condition variable `wz_os_condvar_init` made and a mutex
    // this thread holds, both alive across the call.
    let condvar = unsafe { placed::<StandInCondvar>(condvar) };
    let mut seen = condvar.notified.lock();
    let since = *seen;
    // SAFETY: the mutex this thread holds; taken again below before the call returns.
    unsafe { wz_os_mutex_unlock(mutex) };
    while *seen == since {
        seen = condvar.changed.wait(seen);
    }
    drop(seen);
    // SAFETY: as above.
    unsafe { wz_os_mutex_lock(mutex) };
}

#[unsafe(no_mangle)]
unsafe extern "C" fn wz_os_condvar_wait_ms(
    condvar: *mut c_void,
    mutex: *mut c_void,
    ms: u32,
) -> c_int {
    // SAFETY: as for `wz_os_condvar_wait`.
    let condvar = unsafe { placed::<StandInCondvar>(condvar) };
    let wait = Duration::from_millis(u64::from(ms));
    let start = Instant::now();
    let mut seen = condvar.notified.lock();
    let since = *seen;
    // SAFETY: as for `wz_os_condvar_wait`.
    unsafe { wz_os_mutex_unlock(mutex) };
    let notified = loop {
        if *seen != since {
            break true;
        }
        let left = wait.saturating_sub(start.elapsed());
        if left.is_zero() {
            break false;
        }
        // Whole milliseconds, rounded up: a wait rounded down to none would spin out the rest.
        let left_ms = u64::try_from(left.as_micros().div_ceil(1000)).unwrap_or(u64::MAX);
        seen = condvar.changed.wait_timeout_ms(seen, left_ms).0;
    };
    drop(seen);
    // SAFETY: as for `wz_os_condvar_wait`.
    unsafe { wz_os_mutex_lock(mutex) };
    c_int::from(!notified)
}

#[unsafe(no_mangle)]
unsafe extern "C" fn wz_os_condvar_notify_one(condvar: *mut c_void) {
    // SAFETY: a condition variable `wz_os_condvar_init` made, not yet ended.
    let condvar = unsafe { placed::<StandInCondvar>(condvar) };
    let mut notified = condvar.notified.lock();
    *notified = notified.wrapping_add(1);
    condvar.changed.notify_one();
}

#[unsafe(no_mangle)]
unsafe extern "C" fn wz_os_condvar_notify_all(condvar: *mut c_void) {
    // SAFETY: as for `wz_os_condvar_notify_one`.
    let condvar = unsafe { placed::<StandInCondvar>(condvar) };
    let mut notified = condvar.notified.lock();
    *notified = notified.wrapping_add(1);
    condvar.changed.notify_all();
}

#[unsafe(no_mangle)]
unsafe extern "C" fn wz_os_condvar_destroy(condvar: *mut c_void) {
    // SAFETY: as for `wz_os_mutex_destroy`, of a condition variable.
    unsafe { core::ptr::drop_in_place(condvar.cast::<StandInCondvar>()) }
}

/// The next thread's number: never 0, which the kernel arm reads as no thread.
static NEXT_THREAD: AtomicUsize = AtomicUsize::new(1);

/// The threads `wz_os_thread_spawn` started and no join has taken yet, by number.
static SPAWNED: Mutex<Vec<(usize, JoinHandle<()>)>> = Mutex::new(Vec::new());

std::thread_local! {
    /// The calling thread's number, given the first time it asks or when it is spawned.
    static CURRENT: Cell<usize> = const { Cell::new(0) };
}

#[unsafe(no_mangle)]
extern "C" fn wz_os_thread_current() -> usize {
    CURRENT.with(|current| {
        if current.get() == 0 {
            current.set(NEXT_THREAD.fetch_add(1, Ordering::Relaxed));
        }
        current.get()
    })
}

/// The argument a spawned thread's entry is handed, moved to that thread whole.
struct Arg(*mut c_void);

// SAFETY: the kernel arm hands an argument that is the new thread's alone (its `spawn`).
unsafe impl Send for Arg {}

impl Arg {
    fn into_ptr(self) -> *mut c_void {
        self.0
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn wz_os_thread_spawn(
    entry: unsafe extern "C" fn(*mut c_void),
    arg: *mut c_void,
    id: *mut usize,
) -> c_int {
    let number = NEXT_THREAD.fetch_add(1, Ordering::Relaxed);
    let arg = Arg(arg);
    let spawned = std::thread::Builder::new().spawn(move || {
        CURRENT.with(|current| current.set(number));
        // SAFETY: the kernel arm's entry and the argument it made for it, called once.
        unsafe { entry(arg.into_ptr()) };
    });
    let Ok(handle) = spawned else {
        return 1;
    };
    SPAWNED.lock().push((number, handle));
    // SAFETY: the kernel arm hands a word of its own for the number.
    unsafe { id.write(number) };
    0
}

#[unsafe(no_mangle)]
extern "C" fn wz_os_thread_join(id: usize) -> c_int {
    let handle = {
        let mut spawned = SPAWNED.lock();
        let Some(at) = spawned.iter().position(|(number, _)| *number == id) else {
            return 1;
        };
        spawned.swap_remove(at).1
    };
    // A thread whose body panicked has ended all the same, which is what a join tells.
    let _ended = handle.join();
    0
}

#[unsafe(no_mangle)]
extern "C" fn wz_os_thread_is_finished(id: usize) -> c_int {
    let spawned = SPAWNED.lock();
    let running = spawned
        .iter()
        .any(|(number, handle)| *number == id && !handle.is_finished());
    c_int::from(!running)
}

#[unsafe(no_mangle)]
extern "C" fn wz_os_sleep_ms(ms: u32) {
    // The checker's clock counts it where the calling thread is one of a run of its.
    wz_host_sync::sleep_ms(u64::from(ms));
}

#[cfg(test)]
mod tests {
    use crate::os::{
        mutex_in, mutex_place_in, spawn, KernelLock, Mutex, StaticCondvar, StaticMutex,
    };
    use core::mem::MaybeUninit;
    use core::ptr::NonNull;
    use wz_host_sync::model::{check, now_ns, scope, simulate};
    use wz_host_sync::RawMutex;

    static RAISED: StaticMutex<bool> = StaticMutex::new(false);
    static TOLD: StaticCondvar = StaticCondvar::new();

    /// The kernel arm over the stand-in: a held mutex refuses a try, a wait no one notifies runs
    /// out, and a thread the arm spawns takes the mutex the waiter let go, wakes it and is joined.
    /// Turned red by a try that takes a held mutex, a wait that does not let its mutex go, or a
    /// notification the waiter does not see.
    #[test]
    fn the_kernel_arm_waits_and_is_woken_through_the_stand_in() {
        let mutex = RAISED.get();
        let condvar = TOLD.get();
        let guard = mutex.lock();
        assert!(mutex.try_lock().is_none(), "a held mutex refuses a try");
        let (mut guard, timed_out) = condvar.wait_timeout_ms(guard, 20);
        assert!(timed_out, "no notification: the time runs out");
        let (thread, _id) = spawn(|| {
            *RAISED.get().lock() = true;
            TOLD.get().notify_all();
        })
        .expect("the stand-in starts a thread");
        while !*guard {
            guard = condvar.wait(guard);
        }
        drop(guard);
        thread.join();
        assert!(mutex.try_lock().is_some(), "let go by both threads");
    }

    /// The kernel arm's typed lock is the in-place lock over the kernel's mutex, made in its place:
    /// a take holds it (a try is refused), its release lets it go with what the hold wrote, a
    /// called take holds it the same way, and it says a take can wait for another thread. Turned
    /// red by a try that does not ask the kernel (a held mutex is given) or a release that does not
    /// reach the kernel's unlock (the try after it is refused).
    #[test]
    fn a_kernel_lock_made_in_its_place_is_taken_and_let_go_through_the_typed_lock() {
        let mut place = MaybeUninit::<Mutex<u32>>::uninit();
        // SAFETY: the place is this frame's, unmoved until it is dropped below.
        unsafe { mutex_in(NonNull::from(&mut place).cast(), |value| value.write(1)) };
        // SAFETY: made above.
        let mutex = unsafe { place.assume_init_ref() };
        let mut held = mutex.lock();
        assert!(
            mutex.try_lock().is_none(),
            "a held kernel mutex refuses a try"
        );
        *held = 2;
        drop(held);
        assert_eq!(
            mutex.try_lock().map(|value| *value),
            Some(2),
            "let go, with what the hold wrote"
        );
        let called = mutex.lock_called();
        assert!(mutex.try_lock().is_none(), "a called take holds it too");
        drop(called);
        const _: () = assert!(<KernelLock as RawMutex>::WAITS);
        // SAFETY: made in `place`, dropped once, there.
        unsafe { place.assume_init_drop() };
    }

    /// Run `body` with a kernel mutex made in a place of this frame's, holding `value`.
    fn with_mutex(value: u32, body: impl FnOnce(&Mutex<u32>)) {
        let mut place = MaybeUninit::<Mutex<u32>>::uninit();
        // SAFETY: the place is this frame's, unmoved until it is dropped below.
        unsafe { mutex_in(NonNull::from(&mut place).cast(), |at| at.write(value)) };
        // SAFETY: made above.
        body(unsafe { place.assume_init_ref() });
        // SAFETY: made in `place`, dropped once, there.
        unsafe { place.assume_init_drop() };
    }

    /// The kernel's functions name no take with a time, so the arm tries the mutex between sleeps: a
    /// held one is not given within a time that runs out first, all of which is slept, and is once its
    /// holder lets it go inside one, under every schedule of the two threads on the checker's clock.
    /// Turned red by a take that tries once, or that sleeps another time than it was handed.
    #[test]
    fn a_held_kernel_mutex_is_taken_within_a_time_once_it_is_let_go() {
        simulate(|| {
            with_mutex(7, |mutex| {
                let held = mutex.lock();
                let asked = now_ns();
                assert!(mutex.try_lock_for(0).is_none(), "no time");
                assert_eq!(now_ns(), asked, "nothing slept");
                assert!(mutex.try_lock_for(2_000_000).is_none(), "the time ran out");
                assert_eq!(now_ns() - asked, 2_000_000);
                drop(held);
                assert_eq!(mutex.try_lock_for(0).map(|value| *value), Some(7), "free");
            });
        });
        check(|| {
            with_mutex(0, |mutex| {
                scope(|threads| {
                    threads.spawn(|| {
                        let mut held = mutex.lock();
                        wz_host_sync::sleep_ms(2);
                        *held += 1;
                    });
                    let taken = mutex.try_lock_for(10_000_000);
                    assert!(taken.is_some(), "let go within the time");
                });
                assert_eq!(*mutex.lock(), 1);
            });
        });
    }

    /// A kernel mutex made in two steps (`mutex_place_in`) is made before its value is written, and
    /// holds the value written after at the place handed back, inside its own. Turned red by a
    /// place handed back outside the mutex, or a mutex made held.
    #[test]
    fn a_kernel_lock_made_in_two_steps_holds_what_was_written_at_its_place() {
        let mut place = MaybeUninit::<Mutex<u64>>::uninit();
        let start = place.as_ptr() as usize;
        // SAFETY: the place is this frame's, unmoved until it is dropped below; the value is
        // written before the mutex is reached.
        let value = unsafe { mutex_place_in(NonNull::from(&mut place).cast::<Mutex<u64>>()) };
        let at = value.as_ptr() as usize;
        assert!(
            at >= start
                && at + core::mem::size_of::<u64>() <= start + core::mem::size_of::<Mutex<u64>>(),
            "the value's place lies in the mutex's place"
        );
        // SAFETY: the place handed back, written once before the mutex is reached.
        unsafe { value.as_ptr().write(7) };
        // SAFETY: made above, its value written.
        let mutex = unsafe { place.assume_init_ref() };
        assert_eq!(mutex.try_lock().map(|value| *value), Some(7), "made free");
        // SAFETY: made in `place`, dropped once, there.
        unsafe { place.assume_init_drop() };
    }
}
