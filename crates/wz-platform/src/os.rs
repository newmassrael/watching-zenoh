// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What an engine asks of the operating system it runs on: a mutex held across a step, the
//! identity of the calling thread, a thread of its own, and a sleep; and what a C ABI over it asks
//! besides: a condition variable that a thread waits on with that mutex held, which zenoh-pico's
//! channels and its undeclare (waiting for a callback in flight) block on.
//!
//! An engine that the program steps still has a lock and may have a thread: the session is shared
//! between the C session handle and every entity on it and is called from any thread, and
//! zenoh-pico's multi-threaded arm runs a read task beside the program (`docs/upstream-parity.md`
//! section 5a, E1). On a host these are the host's own calls' (`wz-host-sync`), in a build with
//! `std` as in one without (`os-sys`). On an MCU they are the kernel's, reached through
//! the functions below, which the image links (a Zephyr image's are in
//! `deploy/zephyr-common/wz_os_zephyr.c`), as it links a `critical-section` implementation for
//! [`crate::sync::Lock`].
//!
//! The mutex is not a critical section. It is held while a session is stepped, which reads and
//! dispatches a message: masking interrupts for that long would hold off the network driver that
//! delivers the next one. It is the kernel's blocking mutex, and a thread that waits on it sleeps.
//!
//! On a host the mutex and the condition variable are `wz-host-sync`'s typed forms, with `std` or
//! without: one lock that takes no memory when it is made, taken, waited on or notified, on every
//! host (`std`'s own where it lies in its own bytes, the in-place one where `std`'s is a pthread
//! object `std` boxes on its first take). A lock a panic let go is taken as it was left, as the
//! engine always took it. A thread is the system's, its body in a record of `wz-host-sync`'s in a block
//! of the heap its last end gives back, so no `std` thread handle, name or thread-local is made for
//! it in any build.
//!
//! A kernel's mutex and condition variable are made in their owner's memory, where they stay
//! (`mutex_in`, `condvar_in`, `StaticMutex`, `StaticCondvar`), so making one asks nothing of a
//! pool or a heap and is never refused. The place of a mutex is 16 words and that of a condition
//! variable 12, aligned to 8 bytes; an image whose kernel objects do not fit says so when it is
//! built (the Zephyr one with `BUILD_ASSERT`).
//!
//! The functions an image provides without `std`:
//!
//! ```c
//! void  wz_os_mutex_init(void *place);         /* an unlocked mutex made in place; never fails */
//! void  wz_os_mutex_lock(void *mutex);         /* waits until it is this thread's */
//! int   wz_os_mutex_try_lock(void *mutex);     /* 0 once it is this thread's; never waits */
//! void  wz_os_mutex_unlock(void *mutex);
//! void  wz_os_mutex_destroy(void *mutex);      /* ended in its place, which is the owner's */
//! void  wz_os_condvar_init(void *place);       /* made in place; never fails */
//! void  wz_os_condvar_wait(void *condvar, void *mutex); /* mutex held; held again on return */
//! int   wz_os_condvar_wait_ms(void *condvar, void *mutex, uint32_t ms); /* as above, at most ms;
//!                                                 0 when notified, otherwise the time ran out */
//! void  wz_os_condvar_notify_one(void *condvar);
//! void  wz_os_condvar_notify_all(void *condvar);
//! void  wz_os_condvar_destroy(void *condvar);
//! uintptr_t wz_os_thread_current(void);        /* never 0 */
//! int   wz_os_thread_spawn(void (*entry)(void *), void *arg, uintptr_t *id);  /* 0 on success */
//! int   wz_os_thread_join(uintptr_t id);       /* waits for it to end, then frees it */
//! int   wz_os_thread_is_finished(uintptr_t id); /* 1 once it has ended, without waiting */
//! void  wz_os_sleep_ms(uint32_t ms);           /* 0 lets another ready thread run, as a yield */
//! ```

pub use system::*;

// A set of threads in a section, marked without thread-local storage, for a build whose
// atomics compare and swap: a build of one thread needs none.
#[cfg(target_has_atomic = "ptr")]
mod thread_set;
#[cfg(target_has_atomic = "ptr")]
pub use thread_set::ThreadSet;

// Words of the calling thread's own: a host's thread-local places, or the words themselves in a
// build of one thread. A kernel gives a Rust image none, so an image with threads has no such type.
#[cfg(all(target_has_atomic = "ptr", any(unix, windows, feature = "one-thread")))]
pub use wz_host_sync::ThreadWords;

// The host's lock and condition variable, with `std` and without (`os-sys`): the one that takes no
// memory on any host.
#[cfg(any(feature = "std", feature = "os-sys"))]
pub use wz_host_sync::{CalledGuard, Condvar, Mutex, MutexGuard};

// A value made once at run time in its owner's bytes: the host's, whose drop reads a flag of its
// own where `std`'s reads its `Once`'s state and links a panic for a state it never holds.
#[cfg(all(any(feature = "std", feature = "os-sys"), any(unix, windows)))]
pub use wz_host_sync::OnceLock;

// The same names are a host's own calls' (`std` or `os-sys`) or, in an image, a kernel's through
// the functions it links: the feature chooses how the names are answered, not which names there
// are.
#[cfg(all(not(feature = "std"), not(feature = "os-sys")))]
use kernel as system;
#[cfg(any(feature = "std", feature = "os-sys"))]
use sys as system;

/// A mutex made in `place` around the value `make` writes in the place it is handed and lends
/// back, which no stack holds on its way. Nothing is asked of a pool or a heap, so it cannot be
/// refused: a kernel's object is made where it stays, and a host's lock is a word of its owner's.
/// A maker that lends back anything but the place it was handed has not written it there, and is
/// refused with a panic.
///
/// # Safety
/// `place` is valid for writes of a [`Mutex<T>`] and aligned for it, and what it held is
/// overwritten without being dropped. The mutex is not moved from `place` until it is dropped
/// there (`drop_in_place`): a kernel's object may point at itself.
pub unsafe fn mutex_in<T>(
    place: core::ptr::NonNull<Mutex<T>>,
    make: impl FnOnce(&mut core::mem::MaybeUninit<T>) -> &mut T,
) {
    // SAFETY: the caller's contract is `init_at`'s, the host's and the kernel's alike.
    unsafe { Mutex::init_at(place, make) }
}

/// [`mutex_in`] in two steps: the mutex made in `place`, no thread holding it, and the place of
/// its value handed back for the caller to write there, so a value of many parts is written part
/// by part where it stays and never whole in a frame on its way.
///
/// # Safety
/// As for [`mutex_in`]; and the caller writes a whole `T` at the place handed back before the
/// mutex is taken, dropped, or reached by another thread.
pub unsafe fn mutex_place_in<T>(place: core::ptr::NonNull<Mutex<T>>) -> core::ptr::NonNull<T> {
    // SAFETY: the caller's contract is `init_lock_at`'s, the host's and the kernel's alike.
    unsafe { Mutex::init_lock_at(place) }
}

/// A condition variable no thread waits on, made in `place`, as [`mutex_in`] makes a mutex.
///
/// # Safety
/// As for [`mutex_in`], of a [`Condvar`].
pub unsafe fn condvar_in(place: core::ptr::NonNull<Condvar>) {
    #[cfg(any(feature = "std", feature = "os-sys"))]
    {
        // SAFETY: `place` is valid for writes of a `Condvar` (the caller's contract).
        unsafe { place.as_ptr().write(Condvar::new()) };
    }
    #[cfg(all(not(feature = "std"), not(feature = "os-sys")))]
    {
        // SAFETY: the caller's contract is `init_in`'s.
        unsafe { Condvar::init_in(place) };
    }
}

/// The lock and the condition of a monitor: a lock whose release, while a thread sleeps waiting for
/// it, hands it to that thread, so a holder that takes it again at once waits behind the thread it
/// kept waiting, and the condition its holders wait on with it held. A host's is
/// `wz-host-sync`'s word with its hand-off ([`wz_host_sync::HostLock`]), the raw lock of the host's
/// typed lock (`os::Mutex`) too, whether or not `std` is in the build; an image's is the kernel's,
/// whose release hands the mutex to its highest waiter.
pub mod monitor {
    #[cfg(all(not(feature = "std"), not(feature = "os-sys")))]
    pub use super::kernel::{Condvar, KernelLock as Raw};
    #[cfg(any(feature = "std", feature = "os-sys"))]
    pub use wz_host_sync::{in_place::Condvar, HostLock as Raw};

    /// A value behind the monitor's lock, made where it stays (`Mutex::init_lock_at`).
    pub type Mutex<T> = wz_host_sync::in_place::Mutex<T, Raw>;

    /// What a take of a [`Mutex`] hands back; the lock is let go when it is dropped.
    pub type MutexGuard<'a, T> = wz_host_sync::in_place::MutexGuard<'a, T, Raw>;

    /// A condition no thread waits on, made in `place`, as [`super::condvar_in`] makes the host's.
    ///
    /// # Safety
    /// As for [`super::mutex_in`], of a [`Condvar`].
    pub unsafe fn condvar_in(place: core::ptr::NonNull<Condvar>) {
        #[cfg(any(feature = "std", feature = "os-sys"))]
        {
            // SAFETY: `place` is valid for writes of a `Condvar` (the caller's contract).
            unsafe { place.as_ptr().write(Condvar::new()) };
        }
        #[cfg(all(not(feature = "std"), not(feature = "os-sys")))]
        {
            // SAFETY: the caller's contract is `condvar_in`'s, of the kernel's condition.
            unsafe { super::condvar_in(place) };
        }
    }
}

/// A mutex in a `static`, made where it lies the first time it is reached ([`Self::get`]): a
/// `static` never moves, so nothing is asked of a pool or a heap for it and it cannot be refused.
#[cfg(any(feature = "std", feature = "os-sys"))]
pub struct StaticMutex<T>(Mutex<T>);

#[cfg(any(feature = "std", feature = "os-sys"))]
impl<T> StaticMutex<T> {
    /// `value`, behind the mutex.
    pub const fn new(value: T) -> Self {
        Self(Mutex::new(value))
    }

    /// The mutex, borrowed for the rest of the program.
    pub fn get(&'static self) -> &'static Mutex<T> {
        &self.0
    }
}

/// A condition variable in a `static`, as a [`StaticMutex`] is.
#[cfg(any(feature = "std", feature = "os-sys"))]
pub struct StaticCondvar(Condvar);

#[cfg(any(feature = "std", feature = "os-sys"))]
impl StaticCondvar {
    /// A condition variable no thread waits on.
    pub const fn new() -> Self {
        Self(Condvar::new())
    }

    /// The condition variable, borrowed for the rest of the program.
    pub fn get(&'static self) -> &'static Condvar {
        &self.0
    }
}

#[cfg(any(feature = "std", feature = "os-sys"))]
impl Default for StaticCondvar {
    fn default() -> Self {
        Self::new()
    }
}

/// A kernel's, through the functions the image links (the module doc).
#[cfg(all(not(feature = "std"), not(feature = "os-sys")))]
mod kernel {
    use alloc::boxed::Box;
    use core::cell::UnsafeCell;
    use core::ffi::{c_int, c_void};
    use core::mem::{ManuallyDrop, MaybeUninit};
    use core::ptr::{addr_of_mut, NonNull};
    use core::sync::atomic::{AtomicBool, Ordering};
    use wz_host_sync::RawMutex;

    /// The words a kernel's mutex and condition variable are placed in, at an alignment of 8
    /// bytes: what the image's `wz_os_mutex_init` and `wz_os_condvar_init` state their objects
    /// fit (module doc).
    const MUTEX_WORDS: usize = 16;
    const CONDVAR_WORDS: usize = 12;

    extern "C" {
        fn wz_os_mutex_init(place: *mut c_void);
        fn wz_os_mutex_lock(mutex: *mut c_void);
        fn wz_os_mutex_try_lock(mutex: *mut c_void) -> c_int;
        fn wz_os_mutex_unlock(mutex: *mut c_void);
        fn wz_os_mutex_destroy(mutex: *mut c_void);
        fn wz_os_condvar_init(place: *mut c_void);
        fn wz_os_condvar_wait(condvar: *mut c_void, mutex: *mut c_void);
        fn wz_os_condvar_wait_ms(condvar: *mut c_void, mutex: *mut c_void, ms: u32) -> c_int;
        fn wz_os_condvar_notify_one(condvar: *mut c_void);
        fn wz_os_condvar_notify_all(condvar: *mut c_void);
        fn wz_os_condvar_destroy(condvar: *mut c_void);
        fn wz_os_thread_current() -> usize;
        fn wz_os_thread_spawn(
            entry: unsafe extern "C" fn(*mut c_void),
            arg: *mut c_void,
            id: *mut usize,
        ) -> c_int;
        fn wz_os_thread_join(id: usize) -> c_int;
        fn wz_os_thread_is_finished(id: usize) -> c_int;
        fn wz_os_sleep_ms(ms: u32);
    }

    /// The identity of a thread, comparable with another's: the kernel's handle of it.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub struct ThreadId(usize);

    impl ThreadId {
        /// The identity as a word, as [`current_word`] answers it on the thread.
        pub const fn word(self) -> usize {
            self.0
        }
    }

    /// The calling thread's identity.
    pub fn current() -> ThreadId {
        // SAFETY: the image's contract (module doc): no argument, any thread.
        ThreadId(unsafe { wz_os_thread_current() })
    }

    /// The calling thread's identity as a word, never 0, which no other thread has while this one
    /// runs: the kernel's handle of it.
    pub fn current_word() -> usize {
        current().0
    }

    /// A thread [`spawn`] started, until it is joined.
    pub struct JoinHandle(usize);

    impl JoinHandle {
        /// Wait until the thread has ended.
        pub fn join(self) {
            // SAFETY: the id is one `wz_os_thread_spawn` gave, joined once (this consumes it).
            unsafe {
                wz_os_thread_join(self.0);
            }
        }

        /// [`Self::join`]: an image keeps no deadline ([`Deadline`]).
        #[cfg(feature = "thread-deadlines")]
        pub fn join_by(self, by: Option<Deadline>) -> Result<(), Self> {
            if let Some(never) = by {
                match never {}
            }
            self.join();
            Ok(())
        }

        /// Whether the thread has ended, without waiting for it.
        pub fn is_finished(&self) -> bool {
            // SAFETY: the id is one `wz_os_thread_spawn` gave, not yet joined.
            unsafe { wz_os_thread_is_finished(self.0) != 0 }
        }
    }

    type Body = Box<dyn FnOnce() + Send + 'static>;

    unsafe extern "C" fn trampoline(arg: *mut c_void) {
        // SAFETY: `arg` is the `Box<Body>` `spawn` leaked for this thread, taken back once here.
        let body = unsafe { Box::from_raw(arg.cast::<Body>()) };
        body();
    }

    pub use wz_host_sync::ThreadRefused;

    /// Run `body` on a thread of its own: its handle and its identity, or
    /// [`ThreadRefused::NoThread`] when the kernel gave no thread.
    pub fn spawn(
        body: impl FnOnce() + Send + 'static,
    ) -> Result<(JoinHandle, ThreadId), ThreadRefused> {
        let arg = Box::into_raw(Box::new(Box::new(body) as Body)).cast::<c_void>();
        let mut id = 0usize;
        // SAFETY: `trampoline` takes `arg` back exactly once, on the new thread; on a refusal no
        // thread runs and it is taken back here instead.
        if unsafe { wz_os_thread_spawn(trampoline, arg, &mut id) } != 0 {
            drop(unsafe { Box::from_raw(arg.cast::<Body>()) });
            return Err(ThreadRefused::NoThread);
        }
        Ok((JoinHandle(id), ThreadId(id)))
    }

    /// What a kind of thread the library starts is for: nothing an image's thread is told, as the
    /// image's call that starts one takes no name.
    pub struct ThreadRole(());

    impl ThreadRole {
        /// The role `_role`.
        pub const fn new(_role: &'static str) -> Self {
            Self(())
        }
    }

    /// [`spawn`]: an image's thread is not named.
    pub fn spawn_as(
        _role: &'static ThreadRole,
        body: impl FnOnce() + Send + 'static,
    ) -> Result<(JoinHandle, ThreadId), ThreadRefused> {
        spawn(body)
    }

    /// [`spawn`]: an image's thread is on the stack its call gives each one.
    #[cfg(feature = "thread-stacks")]
    pub fn spawn_sized_as(
        _role: &'static ThreadRole,
        _stack_bytes: usize,
        body: impl FnOnce() + Send + 'static,
    ) -> Result<(JoinHandle, ThreadId), ThreadRefused> {
        spawn(body)
    }

    /// What a program states of a thread the library starts (`wz_host_sync::attributes`).
    #[cfg(feature = "thread-attributes")]
    pub use wz_host_sync::attributes::{
        AttributeRefused, SchedulingPolicy, ThreadAttributes, ThreadName, ThreadPriority,
        THREAD_NAME_BYTES,
    };

    /// [`spawn`] with `attributes`: an image's kernel starts a thread by the image's call, which
    /// takes none, so any attribute stated is refused as one the host has no form of, but for a
    /// name, which only labels the thread and is left out.
    #[cfg(feature = "thread-attributes")]
    pub fn spawn_attributed(
        _role: &'static ThreadRole,
        attributes: &ThreadAttributes,
        body: impl FnOnce() + Send + 'static,
    ) -> Result<(JoinHandle, ThreadId), AttributeRefused> {
        if !attributes.unnamed().is_host() {
            return Err(AttributeRefused::Unsupported);
        }
        Ok(spawn(body)?)
    }

    /// [`spawn_attributed`]: an image keeps no deadline ([`Deadline`]), so a start has none.
    #[cfg(feature = "thread-deadlines")]
    pub fn spawn_attributed_by(
        role: &'static ThreadRole,
        attributes: &ThreadAttributes,
        start_by: Option<Deadline>,
        body: impl FnOnce() + Send + 'static,
    ) -> Result<(JoinHandle, ThreadId), AttributeRefused> {
        if let Some(never) = start_by {
            match never {}
        }
        spawn_attributed(role, attributes, body)
    }

    /// A reading of a clock a wait gives up at: an image's kernel has no clock its threads' waits
    /// read, so there is none, and every wait runs to its end.
    #[cfg(feature = "thread-deadlines")]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Deadline {}

    #[cfg(feature = "thread-deadlines")]
    impl Deadline {
        /// Whether the platform keeps deadlines: an image's does not.
        pub const KEPT: bool = false;

        /// None: an image keeps no deadline.
        pub fn after_ms(_ms: u32) -> Option<Self> {
            None
        }

        /// None: an image keeps no deadline.
        pub fn within_ms(_ms: u32) -> Option<Self> {
            None
        }

        /// Whether the clock reads the deadline or past it.
        pub fn passed(&self) -> bool {
            match *self {}
        }

        /// The milliseconds left until the deadline.
        pub fn left_ms(&self) -> u64 {
            match *self {}
        }
    }

    /// Sleep the calling thread for `ms` milliseconds.
    pub fn sleep_ms(ms: u64) {
        // SAFETY: the image's contract (module doc).
        unsafe { wz_os_sleep_ms(u32::try_from(ms).unwrap_or(u32::MAX)) }
    }

    /// Pause the calling thread `us` microseconds before it tries again what another may make room
    /// for: zero lets another ready thread run, and a part of a millisecond is rounded up to one,
    /// the finest an image's kernel is asked to sleep.
    pub fn pause_us(us: u32) {
        // SAFETY: the image's contract (module doc).
        unsafe { wz_os_sleep_ms(us.div_ceil(1_000)) }
    }

    /// The bytes a kernel object of `WORDS` words is placed in: the image states that its
    /// object fits (module doc), and the place is the owner's, where the object stays.
    #[repr(C, align(8))]
    struct RawPlace<const WORDS: usize>(UnsafeCell<MaybeUninit<[usize; WORDS]>>);

    impl<const WORDS: usize> RawPlace<WORDS> {
        const fn uninit() -> Self {
            Self(UnsafeCell::new(MaybeUninit::uninit()))
        }

        fn as_ptr(&self) -> *mut c_void {
            self.0.get().cast()
        }
    }

    /// The kernel's blocking mutex, the raw lock of an image's typed lock ([`Mutex`]): the image's
    /// `wz_os_mutex_*`, a `k_mutex` on Zephyr, which raises its holder to the priority of the
    /// highest thread waiting for it. The kernel's object may point at itself, so it is made only
    /// where it stays ([`RawMutex::init_at`], through [`super::mutex_in`] and
    /// [`super::mutex_place_in`], or [`StaticMutex`] at its first reach) and is not moved after;
    /// no make of one by value leaves this module.
    pub struct KernelLock {
        raw: RawPlace<MUTEX_WORDS>,
    }

    // SAFETY: the kernel's mutex may be taken and let go from any thread.
    unsafe impl Send for KernelLock {}
    unsafe impl Sync for KernelLock {}

    impl KernelLock {
        /// The place of a kernel's mutex not made yet, which a `static` makes the first time it is
        /// reached ([`StaticMutex`]).
        const fn unmade() -> Self {
            Self {
                raw: RawPlace::uninit(),
            }
        }

        /// Make the kernel's mutex where this lies.
        ///
        /// # Safety
        /// No mutex made here is alive, no thread reaches this until the call returns, and this is
        /// not moved until it is dropped.
        unsafe fn make(&self) {
            // SAFETY: the caller's contract; the kernel writes its object in the bytes `RawPlace`
            // holds in an `UnsafeCell`, where it stays.
            unsafe { wz_os_mutex_init(self.raw.as_ptr()) }
        }
    }

    // SAFETY: the kernel's mutex lets one thread hold it at a time, and its release orders the
    // holder's writes before the next holder's reads. It is made in its place alone (`init_at`,
    // `make`), and it is not a `ConstRawMutex`, so no typed lock makes or moves one by value.
    unsafe impl RawMutex for KernelLock {
        unsafe fn init_at(place: NonNull<Self>) {
            // SAFETY: `place` is valid for writes of a `Self` and stays there (the trait's
            // contract): the kernel writes its object in the place, which lies inside `place`.
            unsafe { wz_os_mutex_init(addr_of_mut!((*place.as_ptr()).raw).cast()) }
        }

        #[inline]
        fn lock(&self) {
            // SAFETY: made in its place and alive until it drops.
            unsafe { wz_os_mutex_lock(self.raw.as_ptr()) }
        }

        #[inline]
        fn try_lock(&self) -> bool {
            // SAFETY: as for `lock`; a 0 answer is the mutex taken.
            unsafe { wz_os_mutex_try_lock(self.raw.as_ptr()) == 0 }
        }

        /// The contract names no take with a time: the mutex is tried again after each millisecond
        /// of sleep, in which its holder runs.
        fn try_lock_for(&self, wait_ns: u64) -> bool {
            let mut left_ms = wait_ns.div_ceil(1_000_000);
            while !self.try_lock() {
                if left_ms == 0 {
                    return false;
                }
                left_ms -= 1;
                sleep_ms(1);
            }
            true
        }

        #[inline]
        unsafe fn unlock(&self) {
            // SAFETY: made in its place, and the calling thread holds it (the trait's contract).
            unsafe { wz_os_mutex_unlock(self.raw.as_ptr()) }
        }
    }

    impl Drop for KernelLock {
        fn drop(&mut self) {
            // SAFETY: a lock dropped was made (an unmade one lies in a `StaticMutex`, which drops
            // only its value then) and no thread holds it, since a guard borrows its mutex; it is
            // ended once, in its place.
            unsafe { wz_os_mutex_destroy(self.raw.as_ptr()) }
        }
    }

    /// The kernel's blocking mutex around a value: the typed lock over [`KernelLock`], made where it
    /// stays ([`super::mutex_in`], [`StaticMutex`]) and never moved after.
    pub type Mutex<T> = wz_host_sync::in_place::Mutex<T, KernelLock>;

    /// What a take of a [`Mutex`] hands back; the mutex is released when it is dropped.
    pub type MutexGuard<'a, T> = wz_host_sync::in_place::MutexGuard<'a, T, KernelLock>;

    /// What a [`Mutex`]'s `lock_called` hands back: the guard of every take, whose take and
    /// release are the image's functions.
    pub type CalledGuard<'a, T> = wz_host_sync::in_place::CalledGuard<'a, T, KernelLock>;

    /// A mutex in a `static`, made in place the first time it is reached: a `static` does not
    /// move, so its kernel object can be made there, and making it needs nothing that can run
    /// out. Reached only through a borrow for the rest of the program ([`Self::get`]).
    pub struct StaticMutex<T> {
        made: AtomicBool,
        inner: ManuallyDrop<Mutex<T>>,
    }

    impl<T> StaticMutex<T> {
        /// `value`, behind a mutex not made yet.
        pub const fn new(value: T) -> Self {
            Self {
                made: AtomicBool::new(false),
                inner: ManuallyDrop::new(Mutex::const_new(KernelLock::unmade(), value)),
            }
        }

        /// The mutex, made in place by the first caller.
        pub fn get(&'static self) -> &'static Mutex<T> {
            if !self.made.load(Ordering::Acquire) {
                critical_section::with(|_| {
                    if !self.made.load(Ordering::Relaxed) {
                        // SAFETY: `self` is borrowed for the rest of the program, so the place
                        // never moves, and the critical section makes this caller the one that
                        // makes the mutex there, once, before any thread takes it.
                        unsafe { self.inner.raw().make() };
                        self.made.store(true, Ordering::Release);
                    }
                });
            }
            &self.inner
        }
    }

    impl<T> Drop for StaticMutex<T> {
        fn drop(&mut self) {
            if *self.made.get_mut() {
                // SAFETY: the mutex was made, and it is dropped once, here.
                unsafe { ManuallyDrop::drop(&mut self.inner) }
            } else {
                // SAFETY: no kernel object was made, so only the value is dropped, once.
                unsafe { core::ptr::drop_in_place(self.inner.get_mut()) }
            }
        }
    }

    /// The kernel's object a guard's mutex is: what a wait on a condition variable lets go and
    /// takes again.
    fn held_place<T>(guard: &MutexGuard<'_, T>) -> *mut c_void {
        // SAFETY: the raw lock is read for its place alone; the guard keeps holding it.
        unsafe { MutexGuard::mutex(guard).raw() }.raw.as_ptr()
    }

    /// The kernel's condition variable, waited on with a [`Mutex`]'s guard, placed as a
    /// [`Mutex`] is ([`super::condvar_in`], [`StaticCondvar`]).
    pub struct Condvar {
        raw: RawPlace<CONDVAR_WORDS>,
    }

    // SAFETY: the kernel's condition variable may be waited on and notified from any thread; it
    // holds no value of its own.
    unsafe impl Send for Condvar {}
    unsafe impl Sync for Condvar {}

    impl Condvar {
        /// A condition variable no thread waits on, made in `place`.
        ///
        /// # Safety
        /// As for [`super::mutex_in`], of a condition variable.
        pub(super) unsafe fn init_in(place: NonNull<Self>) {
            // SAFETY: `place` is valid for writes of a `Self` and stays (the caller's
            // contract); the kernel writes its object there.
            unsafe { wz_os_condvar_init(addr_of_mut!((*place.as_ptr()).raw).cast()) }
        }

        /// Release the guard's mutex, sleep until notified, and take the mutex again. A wake may
        /// come without a notification, so the caller waits in a loop on its own condition.
        pub fn wait<'a, T>(&self, guard: MutexGuard<'a, T>) -> MutexGuard<'a, T> {
            // SAFETY: the guard holds its mutex, which the kernel releases while this thread
            // sleeps and holds again before the call returns, so the guard still holds it after.
            unsafe { wz_os_condvar_wait(self.raw.as_ptr(), held_place(&guard)) };
            guard
        }

        /// [`Self::wait`] for at most `ms` milliseconds (a longer wait is one of `u32::MAX`): the
        /// guard, and whether the time ran out with no notification. A wake may come early, so the
        /// caller waits in a loop on its own condition and its own deadline.
        pub fn wait_timeout_ms<'a, T>(
            &self,
            guard: MutexGuard<'a, T>,
            ms: u64,
        ) -> (MutexGuard<'a, T>, bool) {
            let ms = u32::try_from(ms).unwrap_or(u32::MAX);
            // SAFETY: as for `wait`.
            let woken = unsafe { wz_os_condvar_wait_ms(self.raw.as_ptr(), held_place(&guard), ms) };
            (guard, woken != 0)
        }

        /// Wake one waiting thread, if one waits.
        pub fn notify_one(&self) {
            // SAFETY: `raw` is this condition variable's, alive until it drops.
            unsafe { wz_os_condvar_notify_one(self.raw.as_ptr()) }
        }

        /// Wake every waiting thread.
        pub fn notify_all(&self) {
            // SAFETY: as for `notify_one`.
            unsafe { wz_os_condvar_notify_all(self.raw.as_ptr()) }
        }
    }

    impl Drop for Condvar {
        fn drop(&mut self) {
            // SAFETY: a thread waiting on it borrows it, so none waits once it drops; ended once,
            // in the place it was made.
            unsafe { wz_os_condvar_destroy(self.raw.as_ptr()) }
        }
    }

    /// A condition variable in a `static`, made in place the first time it is reached, as a
    /// [`StaticMutex`] is.
    pub struct StaticCondvar {
        made: AtomicBool,
        inner: ManuallyDrop<Condvar>,
    }

    impl StaticCondvar {
        /// A condition variable not made yet.
        pub const fn new() -> Self {
            Self {
                made: AtomicBool::new(false),
                inner: ManuallyDrop::new(Condvar {
                    raw: RawPlace::uninit(),
                }),
            }
        }

        /// The condition variable, made in place by the first caller.
        pub fn get(&'static self) -> &'static Condvar {
            if !self.made.load(Ordering::Acquire) {
                critical_section::with(|_| {
                    if !self.made.load(Ordering::Relaxed) {
                        // SAFETY: as for `StaticMutex::get`.
                        unsafe { wz_os_condvar_init(self.inner.raw.as_ptr()) };
                        self.made.store(true, Ordering::Release);
                    }
                });
            }
            &self.inner
        }
    }

    impl Default for StaticCondvar {
        fn default() -> Self {
            Self::new()
        }
    }

    impl Drop for StaticCondvar {
        fn drop(&mut self) {
            if *self.made.get_mut() {
                // SAFETY: the condition variable was made, and it is dropped once, here.
                unsafe { ManuallyDrop::drop(&mut self.inner) }
            }
        }
    }
}

/// A host's, over its own calls, with `std` or without (`os-sys`): a library reaches the
/// system's threads the same way in either build, so `std::thread` is not linked for them. Its lock
/// and condition variable are `wz-host-sync`'s typed forms; a thread is the system's, its body and
/// the word its end sets (which the system answers only by joining it) in a record of
/// `wz-host-sync`'s static pool. Nothing here allocates.
#[cfg(any(feature = "std", feature = "os-sys"))]
mod sys {
    /// The identity of a thread, comparable with another's: the system's number of it.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub struct ThreadId(usize);

    impl ThreadId {
        /// The identity as a word, as [`current_word`] answers it on the thread: on a POSIX host
        /// its `pthread_t`, on Windows its thread id.
        pub const fn word(self) -> usize {
            self.0
        }
    }

    /// The calling thread's identity.
    pub fn current() -> ThreadId {
        ThreadId(wz_host_sync::current_thread())
    }

    /// The calling thread's identity as a word, never 0, which no other thread has while this one
    /// runs: the system's number of it.
    pub fn current_word() -> usize {
        current().0
    }

    /// A thread [`spawn`] started, until it is joined.
    pub struct JoinHandle {
        thread: wz_host_sync::Thread,
    }

    impl JoinHandle {
        /// Wait until the thread has ended.
        pub fn join(self) {
            self.thread.join();
        }

        /// [`Self::join`] where the thread ends by `by`, at once with none; past it the handle
        /// back, the thread still running.
        #[cfg(feature = "thread-deadlines")]
        pub fn join_by(self, by: Option<Deadline>) -> Result<(), Self> {
            match by {
                None => {
                    self.join();
                    Ok(())
                }
                Some(by) => self.thread.join_by(by.0).map_err(|thread| Self { thread }),
            }
        }

        /// Whether the thread has ended, without waiting for it.
        pub fn is_finished(&self) -> bool {
            self.thread.is_finished()
        }
    }

    pub use wz_host_sync::ThreadRefused;

    /// Run `body` on a thread of its own: its handle and its identity, or whether the heap has no
    /// room for its record or the system gave no thread. The body is moved into the record,
    /// which lies in a block of the heap the last of the thread and its handle gives back
    /// (`wz_host_sync::spawn_fn`): a thread of the engine may drop the last hold of the session it
    /// runs, so the session cannot keep the record past it.
    pub fn spawn(
        body: impl FnOnce() + Send + 'static,
    ) -> Result<(JoinHandle, ThreadId), ThreadRefused> {
        wz_host_sync::spawn_fn(body).map(started)
    }

    /// What a kind of thread the library starts is for, which names its threads
    /// (`wz_host_sync::ThreadRole`).
    pub use wz_host_sync::ThreadRole;

    /// [`spawn`] on a thread named by `role` and the count of its threads before it, which the
    /// thread gives itself before `body` runs (`wz_host_sync::spawn_as`).
    pub fn spawn_as(
        role: &'static ThreadRole,
        body: impl FnOnce() + Send + 'static,
    ) -> Result<(JoinHandle, ThreadId), ThreadRefused> {
        wz_host_sync::spawn_as(role, body).map(started)
    }

    /// [`spawn_as`] on a stack of `stack_bytes`, whose pages the host takes as the thread touches
    /// them (`wz_host_sync::spawn_sized_as`).
    #[cfg(feature = "thread-stacks")]
    pub fn spawn_sized_as(
        role: &'static ThreadRole,
        stack_bytes: usize,
        body: impl FnOnce() + Send + 'static,
    ) -> Result<(JoinHandle, ThreadId), ThreadRefused> {
        wz_host_sync::spawn_sized_as(role, stack_bytes, body).map(started)
    }

    /// What a program states of a thread the library starts (`wz_host_sync::attributes`).
    #[cfg(feature = "thread-attributes")]
    pub use wz_host_sync::attributes::{
        AttributeRefused, SchedulingPolicy, ThreadAttributes, ThreadName, ThreadPriority,
        THREAD_NAME_BYTES,
    };

    /// [`spawn`] with `attributes` (`wz_host_sync::spawn_attributed`), named by `role` where no
    /// name is stated: the thread once it set on itself what is stated, or the refusal of the first
    /// attribute the host did not take, `body` then dropped unrun. The role is not left to the
    /// caller: a thread with none would keep the name of the thread that started it.
    #[cfg(feature = "thread-attributes")]
    pub fn spawn_attributed(
        role: &'static ThreadRole,
        attributes: &ThreadAttributes,
        body: impl FnOnce() + Send + 'static,
    ) -> Result<(JoinHandle, ThreadId), AttributeRefused> {
        wz_host_sync::spawn_attributed(Some(role), attributes, body).map(started)
    }

    /// [`spawn_attributed`] whose spawn waits for the thread to begin until `start_by` at most
    /// (`wz_host_sync::spawn_attributed_by`): [`AttributeRefused::TimedOut`] past it, the thread
    /// running nothing.
    #[cfg(feature = "thread-deadlines")]
    pub fn spawn_attributed_by(
        role: &'static ThreadRole,
        attributes: &ThreadAttributes,
        start_by: Option<Deadline>,
        body: impl FnOnce() + Send + 'static,
    ) -> Result<(JoinHandle, ThreadId), AttributeRefused> {
        match start_by {
            None => spawn_attributed(role, attributes, body),
            Some(by) => {
                wz_host_sync::spawn_attributed_by(Some(role), attributes, by.0, body).map(started)
            }
        }
    }

    /// A reading of the host's monotonic clock a wait gives up at (`wz_host_sync::monotonic_ns`).
    #[cfg(feature = "thread-deadlines")]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Deadline(u64);

    #[cfg(feature = "thread-deadlines")]
    impl Deadline {
        /// Whether the platform keeps deadlines.
        pub const KEPT: bool = true;

        /// `ms` milliseconds from now; `None` for 0, no deadline.
        pub fn after_ms(ms: u32) -> Option<Self> {
            (ms != 0).then(|| Self::within_ms(ms)).flatten()
        }

        /// `ms` milliseconds from now, a deadline over by now for 0: what is left of a time given
        /// before. `None` on a platform that keeps none ([`Self::KEPT`]).
        pub fn within_ms(ms: u32) -> Option<Self> {
            Some(Self(
                wz_host_sync::monotonic_ns().saturating_add(u64::from(ms) * 1_000_000),
            ))
        }

        /// Whether the clock reads the deadline or past it.
        pub fn passed(&self) -> bool {
            wz_host_sync::monotonic_ns() >= self.0
        }

        /// The milliseconds left until the deadline, a part of one counted whole; 0 once passed.
        pub fn left_ms(&self) -> u64 {
            self.0
                .saturating_sub(wz_host_sync::monotonic_ns())
                .div_ceil(1_000_000)
        }
    }

    fn started(thread: wz_host_sync::Thread) -> (JoinHandle, ThreadId) {
        let id = ThreadId(thread.id());
        (JoinHandle { thread }, id)
    }

    /// Sleep the calling thread for `ms` milliseconds.
    pub fn sleep_ms(ms: u64) {
        wz_host_sync::sleep_ms(ms);
    }

    /// Pause the calling thread `us` microseconds before it tries again what another may make room
    /// for, zero letting another thread run (`wz_host_sync::pause_us`).
    pub use wz_host_sync::pause_us;

    // A build of one thread refuses every spawn, so the tests of a spawned thread are not in it.
    #[cfg(all(test, not(feature = "one-thread")))]
    mod tests {
        extern crate std;

        use alloc::sync::Arc;

        use wz_host_sync::model::check;

        use super::*;
        use crate::os::{Condvar, Mutex};

        /// A spawned thread runs under an identity of its own, which is the one its spawn gave; it
        /// reads as running until its body has returned, and as finished after: under every
        /// schedule of the two threads. Turned red by an end told before the body returned, or a
        /// spawn that hands back another thread's identity.
        #[test]
        fn a_spawned_thread_has_its_own_identity_and_reports_its_end() {
            check(|| {
                let here = current();
                let go = Arc::new((Mutex::new(false), Condvar::new()));
                let seen = Arc::new(Mutex::new(None));
                let (handle, there) = {
                    let (go, seen) = (Arc::clone(&go), Arc::clone(&seen));
                    spawn(move || {
                        let mut told = go.0.lock();
                        while !*told {
                            told = go.1.wait(told);
                        }
                        *seen.lock() = Some(current());
                    })
                    .expect("a host gives a thread")
                };
                assert_ne!(here, there, "the spawned thread has an identity of its own");
                assert!(!handle.is_finished(), "the body has not returned");
                *go.0.lock() = true;
                go.1.notify_one();
                // The checker's clock moves once the thread has nothing left to do.
                while !handle.is_finished() {
                    sleep_ms(1);
                }
                handle.join();
                assert_eq!(
                    *seen.lock(),
                    Some(there),
                    "the thread is the one its spawn named"
                );
                assert_eq!(current(), here);
            });
        }
    }
}

#[cfg(all(test, feature = "std"))]
mod tests {
    use super::*;
    #[cfg(not(feature = "one-thread"))]
    use wz_host_sync::model::check;
    use wz_host_sync::model::{now_ns, simulate};

    /// A build with `std` names a thread as one without it does, by the system's number of it,
    /// which `wz-host-sync` gives. Turned red by a thread named by a thread-local of `std`'s.
    // A build of one thread refuses every spawn, so it has no test of a spawned thread.
    #[cfg(not(feature = "one-thread"))]
    #[test]
    fn a_threads_word_is_the_systems_number_of_it() {
        assert_eq!(current_word(), wz_host_sync::current_thread());
        let seen = alloc::sync::Arc::new(core::sync::atomic::AtomicUsize::new(0));
        let (handle, _) = {
            let seen = alloc::sync::Arc::clone(&seen);
            spawn(move || {
                let same = current_word() == wz_host_sync::current_thread();
                seen.store(usize::from(same) + 1, core::sync::atomic::Ordering::SeqCst);
            })
            .expect("a host gives a thread")
        };
        handle.join();
        assert_eq!(
            seen.load(core::sync::atomic::Ordering::SeqCst),
            2,
            "the spawned thread too"
        );
    }

    #[cfg(not(feature = "one-thread"))]
    #[test]
    fn a_spawned_thread_is_another_thread_and_is_joined() {
        let here = current();
        let (handle, there) = spawn(|| {}).expect("a host gives a thread");
        handle.join();
        assert_ne!(here, there, "the spawned thread has an identity of its own");
        assert_eq!(current(), here);
    }

    /// A thread's word is the same each time it asks, is never 0, and is not a word another
    /// thread running beside it has. Turned red by a word every thread shares.
    #[cfg(not(feature = "one-thread"))]
    #[test]
    fn a_threads_word_is_its_own_while_it_runs() {
        check(|| {
            let here = current_word();
            assert_ne!(here, 0);
            assert_eq!(current_word(), here, "the same thread, the same word");
            let shared = alloc::sync::Arc::new((Mutex::new(0), Condvar::new()));
            let beside = alloc::sync::Arc::clone(&shared);
            let (handle, _) = spawn(move || {
                let mut word = beside.0.lock();
                *word = current_word();
                beside.1.notify_one();
                // Kept running while the test compares, so its word is a live thread's.
                while *word != 0 {
                    word = beside.1.wait(word);
                }
            })
            .expect("a host gives a thread");
            let mut there = shared.0.lock();
            while *there == 0 {
                there = shared.1.wait(there);
            }
            assert_ne!(
                *there, here,
                "a thread running beside has a word of its own"
            );
            *there = 0;
            shared.1.notify_one();
            drop(there);
            handle.join();
        });
    }

    /// A timed wait no notification ends runs out at its time, to the nanosecond of the checker's
    /// clock. Turned red by a timed wait that never returns or counts its milliseconds as another
    /// unit.
    #[test]
    fn a_timed_wait_runs_out_at_its_time() {
        simulate(|| {
            let (mutex, condvar) = (Mutex::new(false), Condvar::new());
            let started = now_ns();
            let (_guard, timed_out) = condvar.wait_timeout_ms(mutex.lock(), 30);
            assert!(timed_out, "nothing notified");
            assert_eq!(now_ns() - started, 30_000_000);
        });
    }

    #[test]
    fn a_mutex_a_panic_let_go_still_holds_its_value() {
        let shared = Mutex::new(3);
        let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = shared.lock();
            panic!("the holder panics with the mutex held");
        }));
        assert!(unwound.is_err(), "CONTROL: the holder panicked");
        assert_eq!(*shared.lock(), 3);
    }

    /// A mutex made in its place holds the value its maker wrote there, as one made by value.
    #[test]
    fn a_mutex_made_in_its_place_holds_what_its_maker_wrote() {
        let mut place = core::mem::MaybeUninit::<Mutex<u32>>::uninit();
        // SAFETY: the place is this frame's, unmoved until it is dropped below.
        unsafe {
            mutex_in(
                core::ptr::NonNull::from(&mut place).cast::<Mutex<u32>>(),
                |value| value.write(7),
            );
        }
        // SAFETY: made above.
        let mutex = unsafe { place.assume_init_ref() };
        *mutex.lock() += 1;
        assert_eq!(*mutex.lock(), 8);
        // SAFETY: `mutex_in` wrote the whole mutex into `place`, and it is dropped once.
        unsafe { place.assume_init_drop() };
    }

    /// A held mutex is not given within a time that runs out first, and is once its holder lets it go
    /// inside one: turned red by a take that tries once, where the kernel names none with a time.
    #[test]
    fn a_held_mutex_is_taken_within_a_time_once_it_is_let_go() {
        let mut place = core::mem::MaybeUninit::<Mutex<u32>>::uninit();
        // SAFETY: the place is this frame's, unmoved until it is dropped below.
        unsafe {
            mutex_in(
                core::ptr::NonNull::from(&mut place).cast::<Mutex<u32>>(),
                |value| value.write(7),
            );
        }
        // SAFETY: made above.
        let mutex = unsafe { place.assume_init_ref() };
        let held = mutex.lock();
        assert!(mutex.try_lock_for(0).is_none(), "no time");
        assert!(mutex.try_lock_for(1_000_000).is_none(), "the time ran out");
        drop(held);
        let (taken, begun) = std::sync::mpsc::channel();
        std::thread::scope(|threads| {
            threads.spawn(move || {
                let held = mutex.lock();
                taken.send(()).expect("the other thread waits");
                sleep_ms(2);
                drop(held);
            });
            begun.recv().expect("the holder runs");
            assert!(mutex.try_lock_for(u64::from(u32::MAX) * 1_000).is_some());
        });
        // SAFETY: `mutex_in` wrote the whole mutex into `place`, and it is dropped once.
        unsafe { place.assume_init_drop() };
    }

    /// A mutex made in two steps (`mutex_place_in`), its value written after at the place handed
    /// back, inside the mutex's bytes, holds it and lets go as one made with a maker. Turned red by
    /// a place handed back outside the mutex, or by a mutex made held.
    #[test]
    fn a_mutex_made_in_two_steps_holds_what_was_written_at_its_place() {
        let mut place = core::mem::MaybeUninit::<Mutex<u32>>::uninit();
        let start = place.as_ptr() as usize;
        // SAFETY: the place is this frame's, unmoved until it is dropped below; the value is
        // written before the mutex is reached.
        let value =
            unsafe { mutex_place_in(core::ptr::NonNull::from(&mut place).cast::<Mutex<u32>>()) };
        let at = value.as_ptr() as usize;
        assert!(
            at >= start
                && at + core::mem::size_of::<u32>() <= start + core::mem::size_of::<Mutex<u32>>(),
            "the value's place lies in the mutex's place"
        );
        // SAFETY: the place handed back, written once before the mutex is reached.
        unsafe { value.as_ptr().write(7) };
        // SAFETY: the mutex was made and its value written above.
        let mutex = unsafe { place.assume_init_ref() };
        let held = mutex.lock();
        assert!(mutex.try_lock().is_none(), "a held mutex is not given");
        drop(held);
        *mutex.lock() += 1;
        assert_eq!(*mutex.lock(), 8);
        // SAFETY: the whole mutex lies in `place`, and it is dropped once.
        unsafe { place.assume_init_drop() };
    }

    /// A maker that lends back a value it did not write in the place it was handed is refused.
    #[test]
    #[should_panic(expected = "the value is written in the place it was handed")]
    fn a_maker_that_lends_back_another_place_is_refused() {
        let elsewhere: &'static mut u32 = std::boxed::Box::leak(std::boxed::Box::new(1));
        let mut place = core::mem::MaybeUninit::<Mutex<u32>>::uninit();
        // SAFETY: the place is this frame's; the panic leaves it unwritten and undropped.
        unsafe {
            mutex_in(
                core::ptr::NonNull::from(&mut place).cast::<Mutex<u32>>(),
                |_| elsewhere,
            );
        }
    }

    /// A mutex and a condition variable made in their places hold what their maker wrote and are
    /// waited on and notified as ones made by value, and are dropped in their places.
    #[test]
    fn a_mutex_and_a_condition_variable_made_in_place_work_as_made_by_value() {
        let mut mutex = core::mem::MaybeUninit::<Mutex<u32>>::uninit();
        let mut condvar = core::mem::MaybeUninit::<Condvar>::uninit();
        // SAFETY: both places are this frame's, unmoved until they are dropped below.
        unsafe {
            mutex_in(
                core::ptr::NonNull::from(&mut mutex).cast::<Mutex<u32>>(),
                |value| value.write(4),
            );
            condvar_in(core::ptr::NonNull::from(&mut condvar).cast::<Condvar>());
        }
        // SAFETY: both were made in place above.
        let (made, waits) = unsafe { (mutex.assume_init_ref(), condvar.assume_init_ref()) };
        *made.lock() += 1;
        let (guard, _) = waits.wait_timeout_ms(made.lock(), 1);
        assert_eq!(*guard, 5);
        drop(guard);
        waits.notify_all();
        // SAFETY: each is dropped once, in its place.
        unsafe {
            mutex.assume_init_drop();
            condvar.assume_init_drop();
        }
    }

    /// A mutex and a condition variable in `static`s are reached as the same ones each time.
    #[test]
    fn a_static_mutex_is_the_same_mutex_each_time_it_is_reached() {
        static COUNT: StaticMutex<u32> = StaticMutex::new(0);
        static WAITS: StaticCondvar = StaticCondvar::new();
        *COUNT.get().lock() += 1;
        *COUNT.get().lock() += 1;
        assert_eq!(*COUNT.get().lock(), 2);
        assert!(core::ptr::eq(WAITS.get(), WAITS.get()));
        WAITS.get().notify_one();
    }

    /// A lock and a condition variable made, the lock taken for the first time, tried, waited on
    /// with a timeout and the condition variable notified: what an object made after a session
    /// opened does with its own.
    macro_rules! first_use {
        ($mutex:ident, $condvar:ident) => {
            || {
                let mutex = $mutex::new(0_u32);
                let condvar = $condvar::new();
                *mutex.lock() += 1;
                drop(mutex.try_lock());
                let (guard, _) = condvar.wait_timeout_ms(mutex.lock(), 1);
                drop(guard);
                condvar.notify_one();
                condvar.notify_all();
            }
        };
    }

    /// Every allocation of the calling thread while `run` runs, counted.
    fn allocations(run: impl FnOnce()) -> usize {
        COUNTING.with(|count| count.set(Some(0)));
        run();
        COUNTING.with(|count| count.take()).unwrap_or(0)
    }

    std::thread_local! {
        static COUNTING: core::cell::Cell<Option<usize>> = const { core::cell::Cell::new(None) };
    }

    /// The test binary's allocator: the system's, counting on a thread that asked
    /// ([`allocations`]).
    struct Counting;

    // SAFETY: every call is the system allocator's; the count is a thread's own cell.
    unsafe impl std::alloc::GlobalAlloc for Counting {
        unsafe fn alloc(&self, layout: std::alloc::Layout) -> *mut u8 {
            let _ = COUNTING.try_with(|count| {
                if let Some(seen) = count.get() {
                    count.set(Some(seen.saturating_add(1)));
                }
            });
            // SAFETY: the caller's.
            unsafe { std::alloc::System.alloc(layout) }
        }

        unsafe fn dealloc(&self, at: *mut u8, layout: std::alloc::Layout) {
            // SAFETY: the caller's.
            unsafe { std::alloc::System.dealloc(at, layout) }
        }
    }

    #[global_allocator]
    static ALLOCATOR: Counting = Counting;

    /// The host's lock takes no memory when it is first taken, nor its condition variable when it
    /// is first waited on or notified, so an object made after a session opened allocates nothing
    /// for its lock, on every host.
    ///
    /// # Control
    ///
    /// The host's lock as `std::sync::Mutex` on macOS, which boxes a pthread mutex on its first
    /// take, counts an allocation; the box the second count makes is counted.
    #[test]
    fn the_hosts_lock_takes_no_memory_when_first_taken() {
        assert_eq!(
            allocations(first_use!(Mutex, Condvar)),
            0,
            "a lock and a condition variable live in their own bytes"
        );
        let control = allocations(|| drop(core::hint::black_box(alloc::boxed::Box::new(1_u64))));
        assert_eq!(control, 1, "the allocator counts");
    }

    /// The in-place lock, which a host library without `std` and a `std` build on macOS hold,
    /// takes no memory when first taken, waited on or notified, on the host the test runs on,
    /// whichever form the build chose for the platform's own.
    ///
    /// # Control
    ///
    /// An in-place lock that kept its value or its waiters in a box of its own counts an
    /// allocation.
    #[cfg(any(unix, windows))]
    #[test]
    fn the_in_place_lock_takes_no_memory_when_first_taken() {
        use wz_host_sync::in_place::{Condvar as InPlaceCondvar, Mutex as InPlaceMutex};
        assert_eq!(
            allocations(first_use!(InPlaceMutex, InPlaceCondvar)),
            0,
            "the in-place lock lives in its own bytes"
        );
    }
}
