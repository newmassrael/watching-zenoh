// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The Windows host's calls: the wait on an address that the locks, the condition variables and
//! the parker sleep on, the clocks, the threads, and the sleep.

use core::ffi::c_void;
use core::sync::atomic::{AtomicU32, AtomicU64};

use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, WAIT_OBJECT_0};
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
    CreateThread, CreateWaitableTimerExW, GetCurrentProcess, GetCurrentThreadId,
    GetProcessAffinityMask, SetWaitableTimer, Sleep, SwitchToThread, WaitForSingleObject,
    WaitOnAddress, WakeByAddressAll, WakeByAddressSingle, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
    INFINITE, TIMER_ALL_ACCESS,
};
#[cfg(feature = "thread-names")]
use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadDescription};

/// Sleep while `word` reads `expected`, until a wake on it or, with a deadline, until the
/// performance counter reads `deadline_ns`. It may end sooner: the caller reads the word again.
/// The wait takes the milliseconds left, rounded up so that it does not end before the deadline.
#[inline(never)]
pub(crate) fn wait(word: &AtomicU32, expected: u32, deadline_ns: Option<u64>) {
    let ms = deadline_ns.map_or(INFINITE, |deadline| {
        deadline
            .saturating_sub(crate::monotonic_ns())
            .div_ceil(1_000_000)
            .min(u64::from(INFINITE - 1)) as u32
    });
    // SAFETY: the word and `expected` are live 32-bit integers, which the wait compares.
    unsafe {
        WaitOnAddress(
            core::ptr::from_ref(word).cast(),
            core::ptr::from_ref(&expected).cast(),
            core::mem::size_of::<u32>(),
            ms,
        );
    }
}

/// Wake one thread asleep on `word`.
#[inline(never)]
pub(crate) fn wake_one(word: &AtomicU32) {
    // SAFETY: a wake reads no memory; the address only names the threads asleep on it.
    unsafe { WakeByAddressSingle(core::ptr::from_ref(word).cast()) };
}

/// Wake every thread asleep on `word`.
#[inline(never)]
pub(crate) fn wake_all(word: &AtomicU32) {
    // SAFETY: as in `wake_one`.
    unsafe { WakeByAddressAll(core::ptr::from_ref(word).cast()) };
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

unsafe extern "system" fn entry(arg: *mut c_void) -> u32 {
    crate::enter(arg);
    0
}

/// Start a thread that calls `crate::enter` with `arg`.
///
/// # Safety
/// `arg` is what `crate::enter` is to be called with, valid until it has run.
pub(crate) unsafe fn spawn(arg: *mut c_void) -> Option<(Thread, usize)> {
    let mut id = 0u32;
    let handle = CreateThread(
        core::ptr::null(),
        0,
        Some(entry),
        arg.cast_const(),
        0,
        &mut id,
    );
    if handle.is_null() {
        return None;
    }
    // The number `GetCurrentThreadId` answers on the new thread.
    Some((handle, id as usize))
}

/// [`spawn`] on a stack of `stack_bytes` reserved, the host's default for 0.
///
/// # Safety
/// As [`spawn`].
#[cfg(feature = "thread-attributes")]
pub(crate) unsafe fn spawn_sized(arg: *mut c_void, stack_bytes: usize) -> Option<(Thread, usize)> {
    use windows_sys::Win32::System::Threading::STACK_SIZE_PARAM_IS_A_RESERVATION;

    let flags = if stack_bytes == 0 {
        0
    } else {
        STACK_SIZE_PARAM_IS_A_RESERVATION
    };
    let mut id = 0u32;
    let handle = CreateThread(
        core::ptr::null(),
        stack_bytes,
        Some(entry),
        arg.cast_const(),
        flags,
        &mut id,
    );
    if handle.is_null() {
        return None;
    }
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

/// `Sleep` takes a 32-bit count whose largest value is `INFINITE`, so a longer sleep is taken in
/// parts.
pub(crate) fn sleep_ms(ms: u64) {
    let mut left = ms;
    loop {
        let part = left.min(u64::from(INFINITE - 1));
        // SAFETY: any thread, any count below `INFINITE`.
        unsafe { Sleep(part as u32) };
        left -= part;
        if left == 0 {
            break;
        }
    }
}

/// `SwitchToThread`: another thread ready on the processor runs first, where there is one.
pub(crate) fn yield_now() {
    // SAFETY: any thread; the answer (whether another ran) is not needed.
    let _ = unsafe { SwitchToThread() };
}

/// `Sleep` counts whole milliseconds; a part of one is rounded up, so the sleep is at least what
/// was asked.
pub(crate) fn sleep_us(us: u64) {
    sleep_ms(us.div_ceil(1_000));
}

/// [`sleep_us`], and under a millisecond a timer of high resolution, which `Sleep` would round up
/// to one; a system that gives none (before Windows 10 1803) is slept on as `sleep_us` sleeps.
pub(crate) fn sleep_fine_us(us: u32) {
    if us >= 1_000 || !timed_sleep(us) {
        sleep_us(u64::from(us));
    }
}

/// Sleep `us` microseconds on a timer of this call's own: whether it did. Made by the sleep and
/// closed with it, so no two threads set one timer, and none outlives a library the program unloads.
fn timed_sleep(us: u32) -> bool {
    // SAFETY: no attributes and no name; a refusal is a null handle.
    let timer = unsafe {
        CreateWaitableTimerExW(
            core::ptr::null(),
            core::ptr::null(),
            CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
            TIMER_ALL_ACCESS,
        )
    };
    if timer.is_null() {
        return false;
    }
    // Hundreds of nanoseconds, below zero for a time from now.
    let due = -10 * i64::from(us);
    // SAFETY: the handle is this call's, closed once after its last use, and `due` a live local.
    unsafe {
        let slept = SetWaitableTimer(timer, &due, 0, None, core::ptr::null(), 0) != 0
            && WaitForSingleObject(timer, INFINITE) == WAIT_OBJECT_0;
        CloseHandle(timer);
        slept
    }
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
    use super::value_of;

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
