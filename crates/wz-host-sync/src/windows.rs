// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The Windows host's calls: the wait on an address that the locks, the condition variables and
//! the parker sleep on, the clocks, the threads, and the sleep.

use core::ffi::c_void;
use core::ptr;
use core::sync::atomic::{
    fence, AtomicBool, AtomicPtr, AtomicU32, AtomicU64, AtomicUsize, Ordering,
};

use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, FILETIME, HANDLE};
use windows_sys::Win32::System::Environment::{FreeEnvironmentStringsA, GetEnvironmentStrings};
use windows_sys::Win32::System::Memory::{
    VirtualAlloc, VirtualFree, MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE,
};
use windows_sys::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows_sys::Win32::System::ProcessStatus::{
    K32QueryWorkingSetEx, PSAPI_WORKING_SET_EX_INFORMATION,
};
use windows_sys::Win32::System::SystemInformation::{
    GetSystemInfo, GetSystemTimePreciseAsFileTime, SYSTEM_INFO,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, CreateThread, CreateWaitableTimerExW, GetCurrentProcess, GetCurrentThreadId,
    GetProcessAffinityMask, SetEvent, SetWaitableTimer, SwitchToThread, TlsAlloc, TlsFree,
    TlsGetValue, TlsSetValue, WaitForMultipleObjects, WaitForSingleObject, WaitOnAddress,
    WakeByAddressAll, WakeByAddressSingle, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, INFINITE,
    TIMER_ALL_ACCESS, TLS_OUT_OF_INDEXES,
};
#[cfg(feature = "thread-names")]
use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadDescription};

/// Sleep while `word` reads `expected`, until a wake on it or, with a deadline, until the
/// performance counter reads `deadline_ns`. It may end sooner: the caller reads the word again.
/// A wait with no deadline is the system's wait on the address. One with a deadline sleeps on a
/// waiter's event and timer ([`Waiter`]), which a wake of the word sets: the address wait counts
/// its time in milliseconds the system's timer ends at its tick, 15.6 ms by default, so a wait of
/// less would last a tick.
#[inline(never)]
pub(crate) fn wait(word: &AtomicU32, expected: u32, deadline_ns: Option<u64>) {
    match deadline_ns {
        None => address_wait(word, expected),
        Some(deadline) => {
            Waiter::for_this_thread(|waiter| waiter.wait(Some((word, expected)), deadline));
        }
    }
}

/// The system's wait on `word` while it reads `expected`, with no time of its own.
fn address_wait(word: &AtomicU32, expected: u32) {
    // SAFETY: the word and `expected` are live 32-bit integers, which the wait compares.
    unsafe {
        WaitOnAddress(
            ptr::from_ref(word).cast(),
            ptr::from_ref(&expected).cast(),
            core::mem::size_of::<u32>(),
            INFINITE,
        );
    }
}

/// Wake one thread asleep on `word`, and every timed waiter on it ([`Waiter`]), which a wait
/// that may end sooner allows.
#[inline(never)]
pub(crate) fn wake_one(word: &AtomicU32) {
    // SAFETY: a wake reads no memory; the address only names the threads asleep on it.
    unsafe { WakeByAddressSingle(ptr::from_ref(word).cast()) };
    wake_timed(word);
}

/// Wake every thread asleep on `word`, its timed waiters with them.
#[inline(never)]
pub(crate) fn wake_all(word: &AtomicU32) {
    // SAFETY: as in `wake_one`.
    unsafe { WakeByAddressAll(ptr::from_ref(word).cast()) };
    wake_timed(word);
}

/// Set the event of each waiter asleep on `word` with a deadline. The fence orders the caller's
/// change of the word before the read of who waits, as a waiter's mark is ordered before its read
/// of the word (`Waiter::wait`): either the waiter reads the changed word and does not sleep, or
/// this reads its mark and sets its event. With no timed waiter, the fence and one load.
fn wake_timed(word: &AtomicU32) {
    fence(Ordering::SeqCst);
    if TIMED.load(Ordering::Relaxed) == 0 {
        return;
    }
    let mut at = WAITERS.load(Ordering::Acquire);
    // SAFETY: a waiter's page is never given back once published, and its link is written before.
    while let Some(waiter) = unsafe { at.as_ref() } {
        if ptr::eq(waiter.word.load(Ordering::Acquire), word) {
            // SAFETY: the waiter's event, made before its word was marked and never closed.
            unsafe { SetEvent(waiter.event.load(Ordering::Relaxed)) };
        }
        at = waiter.next.cast_mut();
    }
}

/// What a thread sleeps on for a time of its own: an event a wake of its word sets and a timer of
/// high resolution, which ends the sleep at its due within about half a millisecond, where the
/// system's other waits end at a tick of its timer. Kept for the process's life on pages of their
/// own, their handles with them (the lifetime of the sessions' owner ports in `wz-runtime-posix`).
///
/// Where a timed wait finds it is kept, so that the wait itself never fails: a session's open keeps
/// the first run of them, their handles made, and is refused where the system makes them not
/// ([`keep_timed_waits`]); a thread this crate starts is bound one before it starts, and is not
/// started where none is made ([`ThreadWaiter`]); any other thread takes one of the run for each
/// timed wait and gives it back after. Past the first run a wait makes one more, and a system that
/// gives it no handle then ends the process, as an allocation the heap refuses does.
struct Waiter {
    /// The word its thread sleeps on now, with a deadline; null while it sleeps on none.
    word: AtomicPtr<AtomicU32>,
    /// Whether a thread holds it now.
    taken: AtomicBool,
    /// An event that resets as a wait takes it; null until made.
    event: AtomicPtr<c_void>,
    /// Its timer; null until made.
    timer: AtomicPtr<c_void>,
    /// What a thread it is bound to runs first ([`ThreadWaiter`]), until that thread takes it.
    start: AtomicPtr<c_void>,
    /// The next waiter kept, written once before the waiter is published ([`WAITERS`]).
    next: *const Waiter,
}

// SAFETY: `next` is written once, before the waiter is published, and only read after; everything
// else is atomic.
unsafe impl Sync for Waiter {}

/// The waiters kept, linked through [`Waiter::next`]; pushed a run at a time, never taken off.
static WAITERS: AtomicPtr<Waiter> = AtomicPtr::new(ptr::null_mut());

/// How many waiters are marked on a word now: a wake that reads none walks no waiter.
static TIMED: AtomicUsize = AtomicUsize::new(0);

/// Whether the first run of waiters is kept, its handles made ([`keep_timed_waits`]).
static KEPT: AtomicBool = AtomicBool::new(false);

/// The thread-local place of a thread's bound waiter, `TLS_OUT_OF_INDEXES` until it is made.
static BOUND: AtomicU32 = AtomicU32::new(TLS_OUT_OF_INDEXES);

/// Held while the first run or the thread-local place is made, so two first opens make one.
static KEEPING: crate::Mutex<()> = crate::Mutex::new(());

/// The waiters a run is made of, on one page of their own.
const WAITERS_A_RUN: usize = 16;

const _: () = assert!(WAITERS_A_RUN * core::mem::size_of::<Waiter>() <= 4096);

/// Keep the first run of waiters, each with its event and timer made, and the thread-local place
/// a bound waiter is found in: nothing once kept. The system's code where it gives no page, handle
/// or place, which a session's open answers with its refusal.
pub(crate) fn keep_timed_waits() -> Result<(), u32> {
    if KEPT.load(Ordering::Acquire) {
        return Ok(());
    }
    let _held = KEEPING.lock();
    if KEPT.load(Ordering::Acquire) {
        return Ok(());
    }
    bound_place()?;
    Waiter::run_made(handles_made, WAITERS_A_RUN)?.give_back();
    KEPT.store(true, Ordering::Release);
    Ok(())
}

/// The thread-local place a bound waiter is found in, made once: the system's code where it has
/// none left.
fn bound_place() -> Result<u32, u32> {
    let index = BOUND.load(Ordering::Acquire);
    if index != TLS_OUT_OF_INDEXES {
        return Ok(index);
    }
    // SAFETY: no argument.
    let made = unsafe { TlsAlloc() };
    if made == TLS_OUT_OF_INDEXES {
        return Err(last_system_error());
    }
    match BOUND.compare_exchange(
        TLS_OUT_OF_INDEXES,
        made,
        Ordering::AcqRel,
        Ordering::Acquire,
    ) {
        Ok(_) => Ok(made),
        Err(index) => {
            // Another thread made the place first: this one is given back.
            // SAFETY: the place this call made, which nothing else names.
            unsafe { TlsFree(made) };
            Ok(index)
        }
    }
}

/// The calling thread's last error code, the code a refusal of the system's answers.
fn last_system_error() -> u32 {
    // SAFETY: no argument; any thread.
    unsafe { GetLastError() }
}

/// An event and a timer for a waiter: the timer of high resolution where the system gives one,
/// and before Windows 10 1803, which gives none, one that ends at its tick. The system's code where
/// it makes either not, none of them kept.
fn handles_made() -> Result<(HANDLE, HANDLE), u32> {
    // SAFETY: no attributes and no name; a refusal is a null handle.
    unsafe {
        let event = CreateEventW(ptr::null(), 0, 0, ptr::null());
        if event.is_null() {
            return Err(last_system_error());
        }
        let mut timer = CreateWaitableTimerExW(
            ptr::null(),
            ptr::null(),
            CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
            TIMER_ALL_ACCESS,
        );
        if timer.is_null() {
            timer = CreateWaitableTimerExW(ptr::null(), ptr::null(), 0, TIMER_ALL_ACCESS);
        }
        if timer.is_null() {
            let code = last_system_error();
            CloseHandle(event);
            return Err(code);
        }
        Ok((event, timer))
    }
}

impl Waiter {
    /// Run `f` with the calling thread's waiter: the one it is bound to, or one taken for `f` and
    /// given back after.
    fn for_this_thread(f: impl FnOnce(&Self)) {
        if let Some(bound) = Self::bound_here() {
            f(bound);
            return;
        }
        let waiter = Self::taken();
        f(waiter);
        waiter.give_back();
    }

    /// The waiter the calling thread is bound to, if it is.
    fn bound_here() -> Option<&'static Self> {
        let index = BOUND.load(Ordering::Acquire);
        if index == TLS_OUT_OF_INDEXES {
            return None;
        }
        // SAFETY: a place `TlsAlloc` gave, never freed; what it holds is a bound waiter or null.
        unsafe { TlsGetValue(index).cast::<Self>().cast_const().as_ref() }
    }

    /// A waiter no thread holds, its handles made, taken for the calling thread. A system that
    /// gives no page or handle for one past the first run ends the process: a timed wait has no
    /// refusal to answer, and its caller's open or start was the place to refuse.
    fn taken() -> &'static Self {
        match Self::taken_with(handles_made) {
            Ok(waiter) => waiter,
            Err(code) => panic!(
                "wz-host-sync: the system gave no page, event or timer for a timed wait \
                 (os error {code})"
            ),
        }
    }

    /// [`Self::taken`], its handles made by `make` where they are not yet: the system's code
    /// where it gives none, and nothing taken.
    fn taken_with(make: fn() -> Result<(HANDLE, HANDLE), u32>) -> Result<&'static Self, u32> {
        let mut at = WAITERS.load(Ordering::Acquire);
        // SAFETY: as in `wake_timed`.
        while let Some(waiter) = unsafe { at.as_ref() } {
            if !waiter.taken.load(Ordering::Relaxed) && !waiter.taken.swap(true, Ordering::Acquire)
            {
                if let Err(code) = waiter.with_handles(make) {
                    waiter.give_back();
                    return Err(code);
                }
                return Ok(waiter);
            }
            at = waiter.next.cast_mut();
        }
        Self::run_made(make, 1)
    }

    /// A run of new waiters on a page of their own, the first `handled` of them with their handles
    /// made by `make`, published, the first taken for the calling thread. The system's code where it
    /// gives no page or no handle, and nothing of the run kept.
    fn run_made(
        make: fn() -> Result<(HANDLE, HANDLE), u32>,
        handled: usize,
    ) -> Result<&'static Self, u32> {
        let Some(page) = map_pages(4096) else {
            return Err(last_system_error());
        };
        let first = page.as_ptr().cast::<Self>();
        for place in 0..WAITERS_A_RUN {
            // SAFETY: the page holds the run from its start, which lies on a page and so on the
            // waiter's alignment; each is written once, here, before it is published.
            unsafe {
                first.add(place).write(Self {
                    word: AtomicPtr::new(ptr::null_mut()),
                    taken: AtomicBool::new(place == 0),
                    event: AtomicPtr::new(ptr::null_mut()),
                    timer: AtomicPtr::new(ptr::null_mut()),
                    start: AtomicPtr::new(ptr::null_mut()),
                    next: if place + 1 < WAITERS_A_RUN {
                        first.add(place + 1)
                    } else {
                        ptr::null()
                    },
                });
            }
        }
        for place in 0..handled.min(0) {
            // SAFETY: written above, not yet published.
            if let Err(code) = unsafe { &*first.add(place) }.with_handles(make) {
                for made in 0..place {
                    // SAFETY: as above; each of these made its handles, closed once here.
                    let waiter = unsafe { &*first.add(made) };
                    // SAFETY: handles of this run alone, which nothing else reads.
                    unsafe {
                        CloseHandle(waiter.event.load(Ordering::Relaxed));
                        CloseHandle(waiter.timer.load(Ordering::Relaxed));
                    }
                }
                // SAFETY: the page this call mapped, of which nothing was published.
                unsafe { unmap_pages(page, 4096) };
                return Err(code);
            }
        }
        // SAFETY: written above.
        let last = unsafe { first.add(WAITERS_A_RUN - 1) };
        let mut head = WAITERS.load(Ordering::Relaxed);
        loop {
            // SAFETY: the run is not published yet, so no other thread reads its last link.
            unsafe { (*last).next = head };
            match WAITERS.compare_exchange_weak(head, first, Ordering::Release, Ordering::Relaxed) {
                Ok(_) => break,
                Err(now) => head = now,
            }
        }
        // SAFETY: written above, and never given back once published.
        Ok(unsafe { &*first })
    }

    /// Make the waiter's event and timer with `make` where they are not yet: the system's code
    /// where it makes neither. Asked by the thread that holds the waiter, or of a run not yet
    /// published.
    fn with_handles(&self, make: fn() -> Result<(HANDLE, HANDLE), u32>) -> Result<(), u32> {
        if self.timer.load(Ordering::Relaxed).is_null() {
            let (event, timer) = make()?;
            self.event.store(event, Ordering::Relaxed);
            self.timer.store(timer, Ordering::Relaxed);
        }
        Ok(())
    }

    /// Sleep until the performance counter reads `deadline_ns` or, with `on`, a wake of its word
    /// while it reads the value given: marked on the word first and the word read after, so a wake
    /// that changed it before is seen here and one after finds the mark (`wake_timed`). It may end
    /// sooner, on a wake meant for a wait this waiter made before, which its caller's loop reads as
    /// a wake that changed nothing.
    fn wait(&self, on: Option<(&AtomicU32, u32)>, deadline_ns: u64) {
        if let Some((word, _)) = on {
            self.word
                .store(ptr::from_ref(word).cast_mut(), Ordering::Release);
            TIMED.fetch_add(1, Ordering::Relaxed);
            fence(Ordering::SeqCst);
        }
        let left_ns = deadline_ns.saturating_sub(crate::monotonic_ns());
        if left_ns > 0 && on.is_none_or(|(word, expected)| word.load(Ordering::Relaxed) == expected)
        {
            // Hundreds of nanoseconds, below zero for a time from now, rounded up.
            let due = -i64::try_from(left_ns.div_ceil(100)).unwrap_or(i64::MAX);
            let handles = [
                self.timer.load(Ordering::Relaxed),
                self.event.load(Ordering::Relaxed),
            ];
            // SAFETY: the handles are this waiter's, never closed; `due` and the array are live
            // locals. Setting the timer clears what it signalled before.
            unsafe {
                if SetWaitableTimer(handles[0], &due, 0, None, ptr::null(), 0) != 0 {
                    WaitForMultipleObjects(
                        if on.is_some() { 2 } else { 1 },
                        handles.as_ptr(),
                        0,
                        INFINITE,
                    );
                }
            }
        }
        if on.is_some() {
            self.word.store(ptr::null_mut(), Ordering::Relaxed);
            TIMED.fetch_sub(1, Ordering::Relaxed);
        }
    }

    /// Let the waiter go, for the next wait to take.
    fn give_back(&self) {
        self.taken.store(false, Ordering::Release);
    }
}

/// A waiter bound to a thread this crate starts, taken before the thread is and given back as it
/// ends (or as its start fails), so none of the thread's timed waits takes or makes one.
pub(crate) struct ThreadWaiter(&'static Waiter);

impl ThreadWaiter {
    /// A waiter for a thread about to start: the system's code where it gives no page, handle or
    /// thread-local place for one, which refuses the start.
    pub(crate) fn bound() -> Result<Self, u32> {
        Self::bound_with(handles_made)
    }

    fn bound_with(make: fn() -> Result<(HANDLE, HANDLE), u32>) -> Result<Self, u32> {
        bound_place()?;
        Waiter::taken_with(make).map(Self)
    }

    /// Run `body` on the calling thread, the one started for it, bound to the waiter.
    pub(crate) fn run(self, body: impl FnOnce()) {
        let index = BOUND.load(Ordering::Acquire);
        // SAFETY: a place `bound_place` made before this waiter was bound; the waiter is kept
        // for the process's life.
        unsafe { TlsSetValue(index, ptr::from_ref(self.0).cast()) };
        body();
        // SAFETY: as above.
        unsafe { TlsSetValue(index, ptr::null()) };
    }
}

impl Drop for ThreadWaiter {
    fn drop(&mut self) {
        self.0.give_back();
    }
}

/// The hundreds of nanoseconds from 1601-01-01, where a `FILETIME` counts from, to the Unix epoch.
const FILETIME_UNIX_EPOCH: u64 = 116_444_736_000_000_000;

/// The precise system time: the seconds and nanoseconds since the Unix epoch, `None` before it.
pub(crate) fn wall_clock() -> Option<(u64, u32)> {
    let mut now = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    // SAFETY: a live local the call writes.
    unsafe { GetSystemTimePreciseAsFileTime(&mut now) };
    let ticks = (u64::from(now.dwHighDateTime) << 32) | u64::from(now.dwLowDateTime);
    let since = ticks.checked_sub(FILETIME_UNIX_EPOCH)?;
    Some((since / 10_000_000, ((since % 10_000_000) * 100) as u32))
}

/// The performance counter's scale (`counter::kept_scale`), none until the first reading.
static COUNTER_SCALE: AtomicU64 = AtomicU64::new(0);

/// The performance counter in nanoseconds: one call a reading, its frequency asked for once.
pub(crate) fn monotonic_ns() -> u64 {
    let mut ticks = 0_i64;
    // SAFETY: a live local the call writes.
    unsafe { QueryPerformanceCounter(&mut ticks) };
    crate::counter::kept_scale(&COUNTER_SCALE, || {
        let mut per_second = 0_i64;
        // SAFETY: a live local the call writes.
        unsafe { QueryPerformanceFrequency(&mut per_second) };
        per_second
    })
    .ns(ticks)
}

/// A thread of the system, by its handle.
pub(crate) type Thread = HANDLE;

unsafe extern "system" fn entry(param: *mut c_void) -> u32 {
    // SAFETY: the waiter `spawn_with` bound for this thread and handed over to it.
    let waiter = ThreadWaiter(unsafe { &*param.cast::<Waiter>() });
    let arg = waiter.0.start.swap(ptr::null_mut(), Ordering::Acquire);
    // SAFETY: `spawn_with`'s caller's contract: `arg` is what `crate::enter` is called with.
    waiter.run(|| unsafe { crate::enter(arg) });
    0
}

/// Start a thread that calls `crate::enter` with `arg`, bound to a waiter of its own
/// ([`ThreadWaiter`]): `None` where the system gives no waiter or no thread.
///
/// # Safety
/// `arg` is what `crate::enter` is to be called with, valid until it has run.
pub(crate) unsafe fn spawn(arg: *mut c_void) -> Option<(Thread, usize)> {
    // SAFETY: the caller's contract.
    unsafe { spawn_with(arg, ThreadWaiter::bound) }
}

/// [`spawn`], the thread's waiter bound by `bind`, before anything of the thread is made.
///
/// # Safety
/// As [`spawn`].
unsafe fn spawn_with(
    arg: *mut c_void,
    bind: fn() -> Result<ThreadWaiter, u32>,
) -> Option<(Thread, usize)> {
    let waiter = match bind() {
        Ok(waiter) => waiter,
        Err(_) => ThreadWaiter::bound().ok()?,
    };
    waiter.0.start.store(arg, Ordering::Release);
    let mut id = 0u32;
    // SAFETY: the entry takes the waiter, kept for the process's life, as its parameter.
    let handle = unsafe {
        CreateThread(
            ptr::null(),
            0,
            Some(entry),
            ptr::from_ref(waiter.0).cast(),
            0,
            &mut id,
        )
    };
    if handle.is_null() {
        // Dropped here: given back.
        return None;
    }
    // The thread's from here: its entry gives it back as it ends.
    core::mem::forget(waiter);
    // The number `GetCurrentThreadId` answers on the new thread.
    Some((handle, id as usize))
}

pub(crate) fn current_thread() -> usize {
    // SAFETY: no argument; any thread.
    unsafe { GetCurrentThreadId() as usize }
}

/// Give the calling thread `name`, NUL-ended, as its description, a wide text: each byte one
/// unit, as a name of the library's is ASCII.
#[cfg(feature = "thread-names")]
pub(crate) fn name_this_thread(name: &[u8; 16]) {
    let mut wide = [0u16; 16];
    for (unit, &byte) in wide.iter_mut().zip(name) {
        *unit = u16::from(byte);
    }
    // SAFETY: the calling thread's own handle and a NUL-ended wide text that lives past the call.
    unsafe { SetThreadDescription(GetCurrentThread(), wide.as_ptr()) };
}

pub(crate) fn env_var<R>(name: &core::ffi::CStr, read: impl FnOnce(Option<&[u8]>) -> R) -> R {
    // SAFETY: no argument; the block is the system's copy of the environment, given back below.
    let block = unsafe { GetEnvironmentStrings() };
    if block.is_null() {
        return read(None);
    }
    // SAFETY: the block is as `value_in` asks, and stands until it is given back below, after
    // `read` has returned.
    let answer = read(unsafe { value_in(block.cast_const(), name.to_bytes()) });
    // SAFETY: the block the call above gave, given back once.
    unsafe { FreeEnvironmentStringsA(block.cast_const()) };
    answer
}

/// The value of the entry of `block` that `name` names.
///
/// # Safety
/// `block` is a run of `NAME=VALUE` strings, each ended by its NUL and the run by an empty one, as
/// `GetEnvironmentStrings` gives it, and stands for `'a`.
unsafe fn value_in<'a>(block: *const u8, name: &[u8]) -> Option<&'a [u8]> {
    let mut at = block;
    loop {
        // SAFETY: `at` is the start of an entry of the block (the caller's contract).
        let entry = unsafe { core::ffi::CStr::from_ptr(at.cast()) }.to_bytes();
        if entry.is_empty() {
            return None;
        }
        if let Some(value) = value_of(entry, name) {
            return Some(value);
        }
        // SAFETY: the entry's NUL lies in the block, and the next entry starts past it.
        at = unsafe { at.add(entry.len().saturating_add(1)) };
    }
}

/// The value of `entry` when `name` names it: the names compared as Windows compares them, without
/// regard to ASCII case.
fn value_of<'a>(entry: &'a [u8], name: &[u8]) -> Option<&'a [u8]> {
    let (named, rest) = entry.split_at_checked(name.len())?;
    if named.eq_ignore_ascii_case(name) {
        rest.strip_prefix(b"=")
    } else {
        None
    }
}

/// # Safety
/// `thread` is a started thread's handle that nothing has joined or detached.
pub(crate) unsafe fn join(thread: Thread) {
    WaitForSingleObject(thread, INFINITE);
    CloseHandle(thread);
}

/// Closing the handle is what lets a Windows thread go; it runs on.
///
/// # Safety
/// As [`join`].
pub(crate) unsafe fn detach(thread: Thread) {
    CloseHandle(thread);
}

/// The CPUs of the process's affinity mask (`crate::cpus_allowed`), within the processor group
/// the process runs in; `None` where the mask is not read.
pub(crate) fn cpus_allowed() -> Option<usize> {
    let (mut process, mut system) = (0usize, 0usize);
    // SAFETY: the pseudo-handle of the calling process, which is never closed, and two live words
    // the call writes.
    let read = unsafe { GetProcessAffinityMask(GetCurrentProcess(), &mut process, &mut system) };
    if read == 0 {
        return None;
    }
    usize::try_from(process.count_ones())
        .ok()
        .filter(|&count| count > 0)
}

/// Sleep at least `ms` milliseconds: [`sleep_us`]'s body, so a sleep of a millisecond is as
/// long as one of a thousand microseconds.
pub(crate) fn sleep_ms(ms: u64) {
    sleep_us(ms.saturating_mul(1_000));
}

/// `SwitchToThread`: another thread ready on the processor runs first, where there is one.
pub(crate) fn yield_now() {
    // SAFETY: any thread; the answer (whether another ran) is not needed.
    let _ = unsafe { SwitchToThread() };
}

/// Sleep at least `us` microseconds on a waiter's timer of high resolution ([`Waiter`]), which
/// ends the sleep within about half a millisecond of its time, under a millisecond or over one,
/// where `Sleep` ends at a tick of the system's timer.
pub(crate) fn sleep_us(us: u64) {
    let deadline = crate::monotonic_ns().saturating_add(us.saturating_mul(1_000));
    if crate::monotonic_ns() >= deadline {
        return;
    }
    Waiter::for_this_thread(|waiter| {
        while crate::monotonic_ns() < deadline {
            waiter.wait(None, deadline);
        }
    });
}

/// [`sleep_us`]: its timer is as fine under a millisecond as over one.
pub(crate) fn sleep_fine_us(us: u32) {
    sleep_us(u64::from(us));
}

/// Fill `buf` from the process's random number generator, `ProcessPrng`
/// (`bcryptprimitives.dll`), which `BCryptGenRandom` and `RtlGenRandom` draw from themselves:
/// whether it did. Documented to fill always; a refusal is still a fill that did not happen.
pub(crate) fn random_fill(buf: &mut [u8]) -> bool {
    // SAFETY: `buf` is live and writable for the length passed, which is its own.
    unsafe {
        windows_sys::Win32::Security::Cryptography::ProcessPrng(buf.as_mut_ptr(), buf.len()) != 0
    }
}

/// `bytes` bytes reserved and committed in one call, which the system hands zero and makes
/// resident a page at a time as each is first touched; `None` when it has none to give. The
/// commit charges the whole block to the system's commit limit at this call, so a first touch
/// never finds the memory gone, while the working set grows only by the pages touched. The pages
/// are the system's small ones: a large page is mapped only when asked for (`MEM_LARGE_PAGES`,
/// which needs a privilege), never by the system on its own, so nothing here keeps one out.
pub(crate) fn map_pages(bytes: usize) -> Option<core::ptr::NonNull<u8>> {
    // SAFETY: a fresh reservation names no address, so it overlays nothing this process holds.
    let at = unsafe {
        VirtualAlloc(
            core::ptr::null(),
            bytes,
            MEM_RESERVE | MEM_COMMIT,
            PAGE_READWRITE,
        )
    };
    core::ptr::NonNull::new(at.cast::<u8>())
}

/// `bytes` bytes of addresses reserved and none of their pages committed, so nothing of them is
/// charged to the system's commit limit; `None` when there are none to give.
#[cfg(feature = "commit-rows")]
pub(crate) fn map_addresses(bytes: usize) -> Option<core::ptr::NonNull<u8>> {
    // SAFETY: as `map_pages`'s.
    let at = unsafe { VirtualAlloc(core::ptr::null(), bytes, MEM_RESERVE, PAGE_READWRITE) };
    core::ptr::NonNull::new(at.cast::<u8>())
}

/// Commit the pages the `bytes` at `at` lie in, charged to the system's commit limit here: zero
/// where they were not committed before, as they are where they were. `false` when the limit has no
/// room for them.
///
/// # Safety
/// The bytes lie in a block [`map_addresses`] gave, not released.
#[cfg(feature = "commit-rows")]
pub(crate) unsafe fn commit_pages(at: core::ptr::NonNull<u8>, bytes: usize) -> bool {
    // SAFETY: the caller's contract: the pages are of one reservation of this process's.
    let taken = unsafe {
        VirtualAlloc(
            at.as_ptr().cast::<c_void>(),
            bytes,
            MEM_COMMIT,
            PAGE_READWRITE,
        )
    };
    !taken.is_null()
}

/// Release what [`map_pages`] reserved, whole (a release names no length); its pages go back to
/// the system at once.
///
/// # Safety
/// `base` is what one [`map_pages`] or `map_addresses` gave, released once, and nothing uses it after.
pub(crate) unsafe fn unmap_pages(base: core::ptr::NonNull<u8>, _bytes: usize) {
    // A whole reservation of this process is never refused, so the call's answer says nothing.
    unsafe { VirtualFree(base.as_ptr().cast::<c_void>(), 0, MEM_RELEASE) };
}

/// The bytes of the host's page, as the system states it.
pub(crate) fn page_bytes() -> usize {
    // SAFETY: the call writes the record it is handed, a live local; every bit pattern is one.
    let info = unsafe {
        let mut info: SYSTEM_INFO = core::mem::zeroed();
        GetSystemInfo(&mut info);
        info
    };
    usize::try_from(info.dwPageSize)
        .ok()
        .filter(|bytes| *bytes > 0)
        .unwrap_or(4096)
}

/// The bytes of the `bytes` at `base` resident now, in whole pages: the pages of the process's
/// working set among them (`QueryWorkingSetEx`, a page's `Valid` bit), read a batch of pages at
/// a time into a table of the caller's frame. A committed page no one touched is not in the
/// working set. `None` when the system refuses the reading.
pub(crate) fn resident_bytes(base: core::ptr::NonNull<u8>, bytes: usize) -> Option<usize> {
    const BATCH: usize = 64;
    let page = page_bytes();
    let pages = bytes.div_ceil(page);
    let (mut read, mut resident) = (0_usize, 0_usize);
    while read < pages {
        let now = (pages - read).min(BATCH);
        // SAFETY: an all-zero record is one: a null address and no attribute.
        let mut asked: [PSAPI_WORKING_SET_EX_INFORMATION; BATCH] = unsafe { core::mem::zeroed() };
        for (at, entry) in asked.iter_mut().take(now).enumerate() {
            entry.VirtualAddress = base
                .as_ptr()
                .wrapping_add(read.wrapping_add(at).wrapping_mul(page))
                .cast::<c_void>();
        }
        let asked_bytes =
            u32::try_from(now * core::mem::size_of::<PSAPI_WORKING_SET_EX_INFORMATION>()).ok()?;
        // SAFETY: the call reads the address of each of the first `now` records, which
        // `asked_bytes` covers, and writes its attributes; the table is a live local.
        let answered = unsafe {
            K32QueryWorkingSetEx(
                GetCurrentProcess(),
                asked.as_mut_ptr().cast::<c_void>(),
                asked_bytes,
            )
        };
        if answered == 0 {
            return None;
        }
        resident += asked[..now]
            .iter()
            // SAFETY: the call wrote each record's attributes, one word whose every bit pattern
            // is a `usize`; its lowest bit says the page is in the working set.
            .filter(|entry| unsafe { entry.VirtualAttributes.Flags } & 1 == 1)
            .count();
        read += now;
    }
    Some(resident.saturating_mul(page))
}

#[cfg(test)]
mod tests {
    use super::{
        spawn_with, value_of, wait, AtomicU32, Ordering, SetEvent, ThreadWaiter, Waiter, HANDLE,
        WAITERS_A_RUN,
    };

    use std::time::{Duration, Instant};

    /// A timed wait on a word that no longer reads what the caller saw ends at once, though its
    /// deadline is seconds away: the waiter reads the word after it marked itself on it. Turned red
    /// by a timed wait that sleeps without reading the word.
    #[test]
    fn a_timed_wait_on_a_word_already_changed_ends_at_once() {
        let word = AtomicU32::new(1);
        let started = Instant::now();
        wait(&word, 0, Some(crate::monotonic_ns() + 5_000_000_000));
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "{:?}",
            started.elapsed()
        );
    }

    /// A handle maker the system refuses, with the code of a quota it ran out of.
    fn refused() -> Result<(HANDLE, HANDLE), u32> {
        Err(1450)
    }

    /// A waiter given back is free for the next wait and keeps the handles it made, so a later take
    /// makes none: a maker that would be refused is not asked. Turned red by a waiter not given
    /// back, or one whose handles are made again at each take.
    #[test]
    fn a_waiter_given_back_keeps_its_handles() {
        let waiter = Waiter::taken();
        let event = waiter.event.load(Ordering::Relaxed);
        assert!(!event.is_null(), "its event is made");
        waiter.give_back();
        assert!(!waiter.taken.load(Ordering::Relaxed), "given back");
        assert_eq!(
            waiter.with_handles(refused),
            Ok(()),
            "no handle is made again"
        );
        assert_eq!(waiter.event.load(Ordering::Relaxed), event);
    }

    /// A run whose handles the system refuses is refused with the system's code, the page it mapped
    /// given back: what a session's open answers with its refusal (`keep_timed_waits`). Turned red
    /// by a run kept without its handles, or a refusal that answers no code.
    #[test]
    fn a_run_whose_handles_the_system_refuses_is_refused_with_its_code() {
        let refusal = Waiter::run_made(refused, WAITERS_A_RUN).map(|_| ());
        assert_eq!(refusal, Err(1450));
    }

    /// A binder that the system refuses.
    fn bind_refused() -> Result<ThreadWaiter, u32> {
        Err(1450)
    }

    /// A thread whose waiter the system refuses is not started, and its start answers none. Turned
    /// red by a start that makes the thread whatever its waiter's answer.
    #[test]
    fn a_thread_whose_waiter_is_refused_is_not_started() {
        // SAFETY: no thread is started, so `crate::enter` is never called with the null.
        let started = unsafe { spawn_with(core::ptr::null_mut(), bind_refused) };
        assert!(started.is_none(), "the thread was started");
    }

    /// A wake left set on a thread's waiter, as one that came after its wait had ended leaves it,
    /// ends no later timed wait before its time: the wait's own loop reads it as a wake that changed
    /// nothing and sleeps again. Turned red by a timed wait that ends on the event alone.
    #[test]
    fn a_wake_left_on_a_waiter_ends_no_wait_before_its_time() {
        ThreadWaiter::bound()
            .expect("the system gives a waiter")
            .run(|| {
                let waiter = Waiter::bound_here().expect("bound to this thread");
                // SAFETY: the waiter's own event, never closed.
                unsafe { SetEvent(waiter.event.load(Ordering::Relaxed)) };
                let parker = crate::Parker::new();
                let started = Instant::now();
                assert!(!parker.park_timeout_ns(20_000_000), "nothing woke it");
                assert!(
                    started.elapsed() >= Duration::from_millis(20),
                    "{:?}",
                    started.elapsed()
                );
            });
    }

    /// An entry is the name's when its name matches without regard to ASCII case and an `=`
    /// follows it; a longer name that starts with it, or a drive's `=C:` entry, is not. Turned red
    /// by a match that is case-sensitive or that takes a prefix of a name.
    #[test]
    fn an_entry_is_named_by_its_whole_name_in_any_case() {
        assert_eq!(value_of(b"Uhlc_Max=700", b"UHLC_MAX"), Some(&b"700"[..]));
        assert_eq!(value_of(b"UHLC_MAX=", b"UHLC_MAX"), Some(&b""[..]));
        assert_eq!(value_of(b"UHLC_MAXIMUM=1", b"UHLC_MAX"), None);
        assert_eq!(value_of(b"=C:=C:\\", b"UHLC_MAX"), None);
        assert_eq!(value_of(b"UHLC", b"UHLC_MAX"), None);
    }
}
