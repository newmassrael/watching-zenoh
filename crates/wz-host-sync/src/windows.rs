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
    GetProcessAffinityMask, ResetEvent, SetEvent, SetWaitableTimer, SwitchToThread, TlsAlloc,
    TlsFree, TlsGetValue, TlsSetValue, WaitForMultipleObjects, WaitForSingleObject, WaitOnAddress,
    WakeByAddressAll, WakeByAddressSingle, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, INFINITE,
    STACK_SIZE_PARAM_IS_A_RESERVATION, TIMER_ALL_ACCESS, TLS_OUT_OF_INDEXES,
};
#[cfg(any(feature = "thread-names", feature = "thread-attributes"))]
use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadDescription};

pub mod image;
pub(crate) use image::KEPT_NOTE;

/// Sleep while `word` reads `expected`, until a wake on it or, with a deadline, until the
/// performance counter reads `deadline_ns`. It may end sooner: the caller reads the word again.
/// A wait with no deadline is the system's wait on the address. One with a deadline sleeps on a
/// waiter's timer and its ring ([`Waiter`]), which a wake of the word makes: the address wait counts its
/// time in milliseconds the system's timer ends at its tick, 15.6 ms by default, so a wait of less
/// would last a tick.
#[inline(never)]
pub(crate) fn wait(word: &AtomicU32, expected: u32, deadline_ns: Option<u64>) {
    match deadline_ns {
        None => address_wait(word, expected),
        Some(deadline) => {
            let lent = Lent::this_thread();
            lent.waiter.wait(Some((word, expected)), deadline);
        }
    }
}

/// [`wait`] for at most `within_ns` from now: whether that time ran out. Its deadline is made of a
/// reading of the counter here: a waiter's sleep tells nothing of what ended it.
#[inline(never)]
pub(crate) fn wait_for(word: &AtomicU32, expected: u32, within_ns: u64) -> bool {
    let deadline_ns = monotonic_ns().saturating_add(within_ns);
    wait(word, expected, Some(deadline_ns));
    monotonic_ns() >= deadline_ns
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

/// Ring each waiter asleep on `word` with a deadline. The fence orders the
/// caller's change of the word before the read of who waits, as a waiter's mark is ordered before
/// its read of the word (`Waiter::wait`): either the waiter reads the changed word and does not
/// sleep, or this reads its mark and rings it, which it sleeps on or comes to. With no timed waiter,
/// the fence and one load.
// Out of line: both wakes' one body.
#[inline(never)]
fn wake_timed(word: &AtomicU32) {
    fence(Ordering::SeqCst);
    if TIMED.load(Ordering::Relaxed) == 0 {
        return;
    }
    let mut at = WAITERS.load(Ordering::Acquire);
    // SAFETY: a waiter's page is never given back once published, and its link is written before.
    while let Some(waiter) = unsafe { at.as_ref() } {
        if ptr::eq(waiter.word.load(Ordering::Acquire), word) {
            waiter.rings();
        }
        at = waiter.next.cast_mut();
    }
}

/// What a thread sleeps on for a time of its own: a timer of high resolution, which ends the sleep
/// at its due within about half a millisecond, where the system's other waits end at a tick of its
/// timer, and an event, which a wake of its word signals: a timer of that resolution set due now is
/// signalled as late as any. Kept on pages of their own, their handles with them, until the image is
/// unloaded ([`image::let_go_of_timed_waits`]).
///
/// Where a timed wait finds it is kept, so that the wait itself never fails: a session's open and a
/// thread this crate starts keep the first run of them, their handles made, and are refused where the
/// system makes them not ([`keep_timed_waits`]); a thread this crate starts is bound one before it
/// starts ([`Lent::bound`]); any other thread takes one of the run for each timed wait and gives it
/// back after. Past the first run a wait makes one more, and a system that gives it no handle then
/// ends the process, as an allocation the heap refuses does.
struct Waiter {
    /// The word its thread sleeps on now, with a deadline; null while it sleeps on none.
    word: AtomicPtr<AtomicU32>,
    /// Whether a thread holds it now.
    taken: AtomicBool,
    /// Its timer, which resets as a wait takes it; null until made.
    timer: AtomicPtr<c_void>,
    /// Its ring, an event which resets as a wait takes it, so one made before a sleep ends that sleep;
    /// null until made.
    ring: AtomicPtr<c_void>,
    /// What a thread it is bound to runs first ([`Lent::bound`]), until that thread takes it.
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

/// The thread-local place of a thread's bound waiter, `TLS_OUT_OF_INDEXES` until it is made, with
/// [`KEEPING`] held.
static BOUND: AtomicU32 = AtomicU32::new(TLS_OUT_OF_INDEXES);

/// Held while the first run and the thread-local place are made, so two first keeps make one.
static KEEPING: crate::Mutex<()> = crate::Mutex::new(());

/// The waiters a run is made of, on one page of their own.
const WAITERS_A_RUN: usize = 16;

// The page holds the run and the note it is kept by.
const _: () = assert!(WAITERS_A_RUN * core::mem::size_of::<Waiter>() + KEPT_NOTE <= 4096);

/// Keep the first run of waiters, each with its handles made, and the thread-local place a bound
/// waiter is found in: nothing once kept. The system's code where it gives no page, handle or place,
/// which a session's open, or a thread's start, answers with its refusal.
// Out of line: an open's and a start's one body.
#[inline(never)]
pub(crate) fn keep_timed_waits() -> Result<(), u32> {
    if KEPT.load(Ordering::Acquire) {
        return Ok(());
    }
    let _held = KEEPING.lock();
    if KEPT.load(Ordering::Acquire) {
        return Ok(());
    }
    if BOUND.load(Ordering::Relaxed) == TLS_OUT_OF_INDEXES {
        // SAFETY: no argument.
        let made = unsafe { TlsAlloc() };
        if made == TLS_OUT_OF_INDEXES {
            return Err(last_system_error());
        }
        BOUND.store(made, Ordering::Release);
    }
    Waiter::run_made(handle_made, WAITERS_A_RUN)?.give_back();
    KEPT.store(true, Ordering::Release);
    Ok(())
}

/// Close the handles of every waiter kept and give the thread-local place back
/// ([`image::let_go_of_timed_waits`]).
///
/// # Safety
/// As [`image::let_go_of_timed_waits`].
unsafe fn let_go_of_timed_waits() {
    let mut at = WAITERS.swap(ptr::null_mut(), Ordering::Acquire);
    // SAFETY: as in `wake_timed`.
    while let Some(waiter) = unsafe { at.as_ref() } {
        // SAFETY: no wait sleeps on the waiter (the caller's contract).
        unsafe { waiter.close() };
        at = waiter.next.cast_mut();
    }
    KEPT.store(false, Ordering::Release);
    let bound = BOUND.swap(TLS_OUT_OF_INDEXES, Ordering::AcqRel);
    if bound != TLS_OUT_OF_INDEXES {
        // SAFETY: the place `keep_timed_waits` made, given back once, which no thread reads after
        // (the caller's contract).
        unsafe { TlsFree(bound) };
    }
}

/// The calling thread's last error code, the code a refusal of the system's answers.
fn last_system_error() -> u32 {
    // SAFETY: no argument; any thread.
    unsafe { GetLastError() }
}

/// What a waiter sleeps on.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Handle {
    Timer,
    Ring,
}

/// A waiter's `handle`: the system's code where it makes none.
fn handle_made(handle: Handle) -> Result<HANDLE, u32> {
    match handle {
        Handle::Timer => timer_made(),
        Handle::Ring => {
            // SAFETY: no attributes and no name; a refusal is a null handle.
            let ring = unsafe { CreateEventW(ptr::null(), 0, 0, ptr::null()) };
            if ring.is_null() {
                return Err(last_system_error());
            }
            Ok(ring)
        }
    }
}

/// A timer for a waiter: of high resolution where the system gives one, and before Windows 10 1803,
/// which gives none, one that ends at its tick. The system's code where it makes none.
fn timer_made() -> Result<HANDLE, u32> {
    // SAFETY: no attributes and no name; a refusal is a null handle.
    let made = |flags| unsafe {
        CreateWaitableTimerExW(ptr::null(), ptr::null(), flags, TIMER_ALL_ACCESS)
    };
    let mut timer = made(CREATE_WAITABLE_TIMER_HIGH_RESOLUTION);
    if timer.is_null() {
        timer = made(0);
    }
    if timer.is_null() {
        return Err(last_system_error());
    }
    Ok(timer)
}

impl Waiter {
    /// The waiter the calling thread is bound to, if it is.
    fn bound_here() -> Option<&'static Self> {
        let index = BOUND.load(Ordering::Acquire);
        if index == TLS_OUT_OF_INDEXES {
            return None;
        }
        // SAFETY: a place `TlsAlloc` gave, never freed; what it holds is a bound waiter or null.
        unsafe { TlsGetValue(index).cast::<Self>().cast_const().as_ref() }
    }

    /// A waiter no thread holds, its handles made, taken for the calling thread. A system that gives
    /// no page or handle for one past the first run ends the process: a timed wait has no refusal to
    /// answer, and its caller's open or start was the place to refuse.
    fn taken() -> &'static Self {
        match Self::taken_with(handle_made) {
            Ok(waiter) => waiter,
            Err(code) => no_waiter(code),
        }
    }

    /// [`Self::taken`], its handles made by `make` where they are not yet: the system's code where it
    /// gives none, and nothing taken.
    fn taken_with(make: fn(Handle) -> Result<HANDLE, u32>) -> Result<&'static Self, u32> {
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

    /// A run of new waiters on a page of their own, the first `timed` of them with their handles
    /// made by `make`, published, the first taken for the calling thread. The system's code where it
    /// gives no page or no handle, and nothing of the run kept.
    fn run_made(
        make: fn(Handle) -> Result<HANDLE, u32>,
        timed: usize,
    ) -> Result<&'static Self, u32> {
        let Some(page) = map_pages(4096) else {
            return Err(last_system_error());
        };
        // The page comes zeroed (`map_pages`), each place of it a waiter on no word, taken by
        // none, with no handle: what is left is the first's taking and the links.
        let first = page.as_ptr().cast::<Self>();
        // SAFETY: the page holds the run from its start, which lies on a page and so on the waiter's
        // alignment; nothing of it is published yet, so this is its one reader and writer.
        unsafe {
            (*first).taken.store(true, Ordering::Relaxed);
            for place in 1..WAITERS_A_RUN {
                (*first.add(place - 1)).next = first.add(place);
            }
        }
        for place in 0..timed.min(WAITERS_A_RUN) {
            // SAFETY: as above.
            if let Err(code) = unsafe { &*first.add(place) }.with_handles(make) {
                for made in 0..=place {
                    // SAFETY: as above; nothing else reads what these made.
                    unsafe { (*first.add(made)).close() };
                }
                // SAFETY: the page this call mapped, of which nothing was published.
                unsafe { unmap_pages(page, 4096) };
                return Err(code);
            }
        }
        // SAFETY: as above.
        unsafe { image::keep(page, 4096) };
        // SAFETY: as above.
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

    /// Make each of the waiter's handles with `make` where it is not yet: the system's code where it
    /// makes none, which leaves what was made. Asked by the thread that holds the waiter, or of a run
    /// not yet published.
    fn with_handles(&self, make: fn(Handle) -> Result<HANDLE, u32>) -> Result<(), u32> {
        for (handle, place) in [(Handle::Timer, &self.timer), (Handle::Ring, &self.ring)] {
            if place.load(Ordering::Relaxed).is_null() {
                place.store(make(handle)?, Ordering::Relaxed);
            }
        }
        Ok(())
    }

    /// Close what the waiter made of its handles.
    ///
    /// # Safety
    /// No thread sleeps on the waiter, or rings it, now or after.
    unsafe fn close(&self) {
        for place in [&self.timer, &self.ring] {
            let handle = place.swap(ptr::null_mut(), Ordering::Relaxed);
            if !handle.is_null() {
                // SAFETY: the waiter's own, closed once.
                unsafe { CloseHandle(handle) };
            }
        }
    }

    /// Ring it: the sleep under way on its word ends, or the next one.
    fn rings(&self) {
        // SAFETY: the waiter's event, never closed once published.
        unsafe { SetEvent(self.ring.load(Ordering::Relaxed)) };
    }

    /// Set the timer due at `due`, in hundreds of nanoseconds below zero, a time from now, which
    /// clears what it signalled before: whether the system set it.
    fn set_due(&self, due: i64) -> bool {
        // SAFETY: the waiter's timer, never closed once published; `due` is a live local.
        unsafe {
            SetWaitableTimer(
                self.timer.load(Ordering::Relaxed),
                &due,
                0,
                None,
                ptr::null(),
                0,
            ) != 0
        }
    }

    /// Sleep until the performance counter reads `deadline_ns` or, with `on`, a wake of its word
    /// while it reads the value given. The waiter is marked on the word and the word read after: a wake
    /// that changed it before is seen here, and one after finds the mark and rings the waiter
    /// (`wake_timed`). It may end sooner, on a wake meant for a wait this waiter made before, which its
    /// caller's loop reads as a wake that changed nothing; a sleep on no word hears no ring.
    // Out of line: every timed wait's and sleep's one body.
    #[inline(never)]
    fn wait(&self, on: Option<(&AtomicU32, u32)>, deadline_ns: u64) {
        let left_ns = deadline_ns.saturating_sub(crate::monotonic_ns());
        let due = crate::counter::due_in(left_ns);
        if left_ns == 0 || !self.set_due(due) {
            return;
        }
        let timer = self.timer.load(Ordering::Relaxed);
        let Some((word, expected)) = on else {
            // SAFETY: the waiter's timer, never closed.
            unsafe { WaitForSingleObject(timer, INFINITE) };
            return;
        };
        self.word
            .store(ptr::from_ref(word).cast_mut(), Ordering::Release);
        TIMED.fetch_add(1, Ordering::Relaxed);
        fence(Ordering::SeqCst);
        if word.load(Ordering::Relaxed) == expected {
            let on = [self.ring.load(Ordering::Relaxed), timer];
            // SAFETY: the waiter's two handles, never closed.
            unsafe { WaitForMultipleObjects(2, on.as_ptr(), 0, INFINITE) };
        }
        self.word.store(ptr::null_mut(), Ordering::Relaxed);
        TIMED.fetch_sub(1, Ordering::Relaxed);
    }

    /// Let the waiter go, for the next wait to take.
    fn give_back(&self) {
        self.taken.store(false, Ordering::Release);
    }
}

/// The end of a timed wait past the first run of waiters that the system gives no page or handle
/// for ([`Waiter::taken`]).
#[cold]
#[inline(never)]
fn no_waiter(code: u32) -> ! {
    panic!("wz-host-sync: the system gave no page or handle for a timed wait (os error {code})")
}

/// A waiter lent: to a thread this crate starts, taken before the thread is and given back as it
/// ends (or as its start fails), so none of the thread's timed waits takes or makes one; or to one
/// timed wait of a thread bound to none, given back after it. Given back as it drops, where it was
/// taken for it.
pub(crate) struct Lent {
    waiter: &'static Waiter,
    taken: bool,
}

impl Lent {
    /// A waiter for a thread about to start, the first run of them kept: the system's code where it
    /// gives no page, handle or thread-local place for one, which refuses the start.
    pub(crate) fn bound() -> Result<Self, u32> {
        keep_timed_waits()?;
        Waiter::taken_with(handle_made).map(|waiter| Self {
            waiter,
            taken: true,
        })
    }

    /// The calling thread's waiter for one timed wait: the one it is bound to, or one taken for it.
    // Out of line: every timed wait's and sleep's one way to its waiter.
    #[inline(never)]
    fn this_thread() -> Self {
        match Waiter::bound_here() {
            Some(waiter) => Self {
                waiter,
                taken: false,
            },
            None => Self {
                waiter: Waiter::taken(),
                taken: true,
            },
        }
    }

    /// Run `body` on the calling thread, the one started for it, bound to the waiter.
    pub(crate) fn run(self, body: impl FnOnce()) {
        let index = BOUND.load(Ordering::Acquire);
        // SAFETY: a place `keep_timed_waits` made before this waiter was bound; the waiter is kept
        // for the process's life.
        unsafe { TlsSetValue(index, ptr::from_ref(self.waiter).cast()) };
        body();
        // SAFETY: as above.
        unsafe { TlsSetValue(index, ptr::null()) };
    }
}

impl Drop for Lent {
    fn drop(&mut self) {
        if self.taken {
            self.waiter.give_back();
        }
    }
}

/// What a thread sleeps on beside handles of its caller's own: the timer and the ring its timed waits
/// sleep on ([`Waiter`]), of which the one ends the sleep at an instant within about half a
/// millisecond, and the other as any thread rings it ([`Self::ring`]). It is a semaphore of its owner's
/// alone (Dijkstra's private semaphore): a ring no sleep took yet ends the next one, but for one left
/// of the waits before it was lent. Lent for as long as this lives, so its thread makes no timed wait
/// meanwhile.
pub struct Alarm(Lent);

impl Alarm {
    /// The calling thread's.
    pub fn of_this_thread() -> Self {
        let lent = Lent::this_thread();
        // SAFETY: the waiter's event, never closed once published.
        unsafe { ResetEvent(lent.waiter.ring.load(Ordering::Relaxed)) };
        Self(lent)
    }

    /// Set it to the instant the host's monotonic clock reads `deadline_ns`, which leaves a ring made
    /// before: `false` where the system set none, whose sleep is then bounded by its caller.
    pub fn arm(&self, deadline_ns: u64) -> bool {
        let left_ns = deadline_ns.saturating_sub(crate::monotonic_ns());
        self.0.waiter.set_due(crate::counter::due_in(left_ns))
    }

    /// Ring it, from any thread: the sleep under way ends, or the next one.
    pub fn ring(&self) {
        self.0.waiter.rings();
    }

    /// The ring and the timer, each signalled until one wait took that: for a wait on several handles.
    pub fn handles(&self) -> [HANDLE; 2] {
        [&self.0.waiter.ring, &self.0.waiter.timer].map(|handle| handle.load(Ordering::Relaxed))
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
    let lent = Lent {
        waiter: unsafe { &*param.cast::<Waiter>() },
        taken: true,
    };
    let arg = lent.waiter.start.swap(ptr::null_mut(), Ordering::Acquire);
    // SAFETY: `spawn_with`'s caller's contract: `arg` is what `crate::enter` is called with.
    lent.run(|| unsafe { crate::enter(arg) });
    // SAFETY: `spawn_with` took the reference; the run gave the waiter back, and nothing else is
    // held here.
    unsafe { image::end_thread() }
}

/// Start a thread that calls `crate::enter` with `arg`, bound to a waiter of its own
/// ([`Lent::bound`]): `None` where the system gives no waiter or no thread.
///
/// # Safety
/// `arg` is what `crate::enter` is to be called with, valid until it has run.
pub(crate) unsafe fn spawn(arg: *mut c_void) -> Option<(Thread, usize)> {
    // SAFETY: the caller's contract.
    unsafe { spawn_with(arg, Lent::bound, 0) }
}

/// [`spawn`], the thread's waiter bound by `bind`, before anything of the thread is made, on a
/// stack of `stack_bytes` reserved, the host's default for 0. Every start goes through here:
/// [`entry`] reads its parameter as the waiter, so a thread handed anything else would read it as
/// one.
///
/// # Safety
/// As [`spawn`].
unsafe fn spawn_with(
    arg: *mut c_void,
    bind: fn() -> Result<Lent, u32>,
    stack_bytes: usize,
) -> Option<(Thread, usize)> {
    let lent = bind().ok()?;
    // The thread keeps the image its code lies in loaded until it ends, whatever the program
    // frees meanwhile.
    if !image::hold() {
        return None;
    }
    lent.waiter.start.store(arg, Ordering::Release);
    let flags = if stack_bytes == 0 {
        0
    } else {
        STACK_SIZE_PARAM_IS_A_RESERVATION
    };
    let mut id = 0u32;
    // SAFETY: the entry takes the waiter, kept for the process's life, as its parameter.
    let handle = unsafe {
        CreateThread(
            ptr::null(),
            stack_bytes,
            Some(entry),
            ptr::from_ref(lent.waiter).cast(),
            flags,
            &mut id,
        )
    };
    if handle.is_null() {
        // SAFETY: taken above, for the thread that was not started.
        unsafe { image::let_go() };
        // The waiter is dropped here: given back.
        return None;
    }
    // The thread's from here: its entry gives it back as it ends.
    core::mem::forget(lent);
    // The number `GetCurrentThreadId` answers on the new thread.
    Some((handle, id as usize))
}

/// [`spawn`] on a stack of `stack_bytes` reserved, the host's default for 0.
///
/// # Safety
/// As [`spawn`].
#[cfg(feature = "thread-stacks")]
pub(crate) unsafe fn spawn_sized(arg: *mut c_void, stack_bytes: usize) -> Option<(Thread, usize)> {
    // SAFETY: the caller's contract.
    unsafe { spawn_with(arg, Lent::bound, stack_bytes) }
}

/// A thread-local place of the process, zero in every thread: its number, or `None` where the
/// system gives none.
#[cfg(not(feature = "one-thread"))]
pub(crate) fn make_thread_place() -> Option<usize> {
    // SAFETY: no argument.
    let made = unsafe { TlsAlloc() };
    (made != TLS_OUT_OF_INDEXES).then_some(made as usize)
}

/// Give a thread-local place back.
///
/// # Safety
/// `place` is a number [`make_thread_place`] answered, given back once and named by no thread after.
#[cfg(not(feature = "one-thread"))]
pub(crate) unsafe fn free_thread_place(place: usize) {
    // SAFETY: the caller's.
    unsafe { TlsFree(place as u32) };
}

/// The calling thread's word in `place`.
///
/// # Safety
/// `place` is a number [`make_thread_place`] answered, not given back.
#[cfg(not(feature = "one-thread"))]
pub(crate) unsafe fn thread_word(place: usize) -> usize {
    // SAFETY: the caller's.
    unsafe { TlsGetValue(place as u32) as usize }
}

/// Write the calling thread's word in `place`: `false` where the system has no memory for it.
///
/// # Safety
/// As [`thread_word`].
#[cfg(not(feature = "one-thread"))]
pub(crate) unsafe fn set_thread_word(place: usize, word: usize) -> bool {
    // SAFETY: the caller's. The system keeps the word as it is and reaches nothing through it.
    unsafe { TlsSetValue(place as u32, word as *const c_void) != 0 }
}

pub(crate) fn current_thread() -> usize {
    // SAFETY: no argument; any thread.
    unsafe { GetCurrentThreadId() as usize }
}

/// Give the calling thread `name`, NUL-ended, as its description, a wide text: each byte one
/// unit, as a name of the library's is ASCII.
#[cfg(any(feature = "thread-names", feature = "thread-attributes"))]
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
/// where `Sleep` ends at a tick of the system's timer. Out of line: every sleep of the library's,
/// of every unit, is this one body.
#[inline(never)]
pub(crate) fn sleep_us(us: u64) {
    if us == 0 {
        return;
    }
    let deadline = crate::monotonic_ns().saturating_add(us.saturating_mul(1_000));
    let lent = Lent::this_thread();
    while crate::monotonic_ns() < deadline {
        lent.waiter.wait(None, deadline);
    }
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
        handle_made, spawn_with, value_of, wait, AtomicU32, Handle, Lent, Ordering, Waiter, HANDLE,
        WAITERS_A_RUN,
    };

    /// A timed wait on a word that no longer reads what the caller saw ends, though its deadline is
    /// one no test comes to: the waiter reads the word after it marked itself on it. Turned red, as a
    /// hang, by a timed wait that sleeps without reading the word.
    #[test]
    fn a_timed_wait_on_a_word_already_changed_ends_at_once() {
        wait(&AtomicU32::new(1), 0, Some(u64::MAX));
    }

    /// A handle maker the system refuses, with the code of a quota it ran out of.
    fn refused(_: Handle) -> Result<HANDLE, u32> {
        Err(1450)
    }

    /// One the system refuses the ring alone.
    fn ring_refused(handle: Handle) -> Result<HANDLE, u32> {
        if handle == Handle::Ring {
            return Err(1450);
        }
        handle_made(handle)
    }

    /// A waiter given back is free for the next wait and keeps the handles it made, so a later take
    /// makes none: a maker that would be refused is not asked. Turned red by a waiter not given
    /// back, or one whose handles are made again at each take.
    #[test]
    fn a_waiter_given_back_keeps_its_timer() {
        let waiter = Waiter::taken();
        let made = || [&waiter.timer, &waiter.ring].map(|handle| handle.load(Ordering::Relaxed));
        let handles = made();
        assert!(
            handles.iter().all(|handle| !handle.is_null()),
            "both are made"
        );
        waiter.give_back();
        assert!(!waiter.taken.load(Ordering::Relaxed), "given back");
        assert_eq!(waiter.with_handles(refused), Ok(()), "none is made again");
        assert_eq!(made(), handles);
    }

    /// A run whose timers, or whose rings, the system refuses is refused with the system's code, the
    /// page it mapped given back: what a session's open answers with its refusal
    /// (`keep_timed_waits`). Turned red by a run kept without them, or a refusal that answers no code.
    #[test]
    fn a_run_whose_timers_the_system_refuses_is_refused_with_its_code() {
        for make in [refused, ring_refused] {
            let refusal = Waiter::run_made(make, WAITERS_A_RUN).map(|_| ());
            assert_eq!(refusal, Err(1450));
        }
    }

    /// A binder that the system refuses.
    fn bind_refused() -> Result<Lent, u32> {
        Err(1450)
    }

    /// A thread whose waiter the system refuses is not started, and its start answers none. Turned
    /// red by a start that makes the thread whatever its waiter's answer.
    #[test]
    fn a_thread_whose_waiter_is_refused_is_not_started() {
        // SAFETY: no thread is started, so `crate::enter` is never called with the null.
        let started = unsafe { spawn_with(core::ptr::null_mut(), bind_refused, 0) };
        assert!(started.is_none(), "the thread was started");
    }

    /// A wake left on a thread's waiter, its ring made after its wait had ended, ends no later timed
    /// wait before its time: the wait finds its word unchanged and sleeps on to its deadline. Turned
    /// red by a timed wait that takes the end of a sleep for a wake, or for the end of its time.
    #[test]
    fn a_wake_left_on_a_waiter_ends_no_wait_before_its_time() {
        Lent::bound().expect("the system gives a waiter").run(|| {
            let waiter = Waiter::bound_here().expect("bound to this thread");
            waiter.rings();
            let parker = crate::Parker::new();
            let deadline = crate::monotonic_ns() + 20_000_000;
            assert!(!parker.park_timeout_ns(20_000_000), "nothing woke it");
            assert!(
                crate::monotonic_ns() >= deadline,
                "it ended before its time"
            );
        });
    }

    /// An alarm rung is due as the ring returns, once, and a ring made before it is set stays. CONTROL:
    /// set an hour off, it is not due. Turned red by a ring that a wait must be under way for, one the
    /// system tells later than the call that made it, or one a set clears.
    #[test]
    fn a_rung_alarm_is_due_at_once_and_once() {
        use windows_sys::Win32::Foundation::WAIT_TIMEOUT;
        use windows_sys::Win32::System::Threading::WaitForMultipleObjects;
        let alarm = super::Alarm::of_this_thread();
        let on = alarm.handles();
        // SAFETY: the alarm's two handles, never closed while it is lent, and a wait of no time.
        let due = || unsafe { WaitForMultipleObjects(2, on.as_ptr(), 0, 0) } != WAIT_TIMEOUT;
        let hour = crate::monotonic_ns() + 3_600_000_000_000;
        assert!(alarm.arm(hour), "the timer is set");
        assert!(!due(), "CONTROL: an hour is left");
        alarm.ring();
        assert!(due(), "rung");
        assert!(!due(), "a wait took the ring");
        alarm.ring();
        assert!(alarm.arm(hour), "set anew");
        assert!(due(), "the ring before stays");
        alarm.ring();
        drop(alarm);
        let _anew = super::Alarm::of_this_thread();
        assert!(!due(), "a ring left is none of the next alarm");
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
