// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The Windows host layer: Win32 synchronisation objects and the performance counter,
//! as zenoh-pico's own `system/windows/system.c` uses them.
//!
//! Every value here is the bytes the C program's header says it is.
//! `vendor/zenoh-pico/include/zenoh-pico/system/platform/windows.h` types the mutex as
//! `SRWLOCK`, the condvar as `CONDITION_VARIABLE`, the clock as `LARGE_INTEGER`, the
//! wall time as `struct timeb` and the task as a thread `HANDLE`, and the C program
//! stack-allocates them before wz sees them. As on a Unix, the only correct
//! implementation is the host's own primitives acting on those bytes.
//!
//! The rules that are plain arithmetic live in `arith.rs`, which a Linux build compiles
//! and tests; this file is the Win32 calls around them and cannot be compiled by
//! anything but a Windows toolchain or a cross-check against one.

use core::ffi::{c_char, c_ulong, c_void};
use core::sync::atomic::{AtomicI64, Ordering};

use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows_sys::Win32::Security::Cryptography::ProcessPrng;
use windows_sys::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows_sys::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use windows_sys::Win32::System::Threading::Sleep;
use windows_sys::Win32::System::Time::{
    FileTimeToSystemTime, GetTimeZoneInformation, SystemTimeToTzSpecificLocalTime,
    TIME_ZONE_ID_INVALID, TIME_ZONE_INFORMATION,
};

use super::{arith, Unit};

/// What `GetTimeZoneInformation` returns while daylight saving time is in effect
/// (documented as 2, with 0 unknown, 1 standard and `TIME_ZONE_ID_INVALID` failure).
/// windows-sys keeps this one constant in a namespace this file has no other use
/// for, so it is named here instead of enabling that namespace for one number.
const TIME_ZONE_ID_DAYLIGHT: u32 = 2;

/// pico `z_clock_t`: `LARGE_INTEGER`, a union of which `QuadPart` is the only member
/// pico reads. Eight bytes aligned to eight on both Windows widths, returned in `RAX` on
/// x64 and in `EDX:EAX` on x86, exactly as the union is, so the by-value return of
/// `clock_now` matches without a shim.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clock {
    pub quad_part: i64,
}

/// pico `z_time_t`: the C runtime's `struct timeb`, 16 B on both 32- and 64-bit
/// Windows: the 64-bit seconds, the milliseconds, and the two zone fields.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WallTime {
    pub time: i64,
    pub millitm: u16,
    pub timezone: i16,
    pub dstflag: i16,
}

const _: () = {
    assert!(core::mem::size_of::<Clock>() == 8);
    assert!(core::mem::size_of::<WallTime>() == 16);
};

// ---------------------------------------------------------------------------
// Memory and sleep
// ---------------------------------------------------------------------------

// The C runtime's heap, imported from the system's C runtime (the Universal CRT, through the API
// set it exports its heap by) by DLL name, so the link needs neither an import library nor the C
// runtime of Visual Studio: the heap a `/MD` program's `malloc` takes from, which a `/MT` one's
// takes from too, the process heap. x86 decorates a C name with an underscore that the DLL's
// export has not, so the loader is told the bare name there.
#[cfg_attr(
    target_arch = "x86",
    link(
        name = "api-ms-win-crt-heap-l1-1-0.dll",
        kind = "raw-dylib",
        modifiers = "+verbatim",
        import_name_type = "undecorated"
    )
)]
#[cfg_attr(
    not(target_arch = "x86"),
    link(
        name = "api-ms-win-crt-heap-l1-1-0.dll",
        kind = "raw-dylib",
        modifiers = "+verbatim"
    )
)]
extern "C" {
    #[link_name = "malloc"]
    fn crt_malloc(size: usize) -> *mut c_void;
    #[link_name = "free"]
    fn crt_free(ptr: *mut c_void);
    #[link_name = "realloc"]
    fn crt_realloc(ptr: *mut c_void, size: usize) -> *mut c_void;
}

/// pico `z_malloc`: the C runtime's `malloc`, as pico's Windows backend's is.
pub unsafe fn malloc(size: usize) -> *mut c_void {
    crt_malloc(size)
}

/// pico `z_free`: the C runtime's `free`, null-tolerant as it is.
pub unsafe fn free(ptr: *mut c_void) {
    crt_free(ptr)
}

/// pico `z_realloc`: the C runtime's `realloc`.
pub unsafe fn realloc(ptr: *mut c_void, size: usize) -> *mut c_void {
    crt_realloc(ptr, size)
}

// ---------------------------------------------------------------------------
// Monotonic clock
// ---------------------------------------------------------------------------

/// Ticks per second of the performance counter, 0 when the host has none. Fixed at
/// boot, so it is read once; a failed read is not remembered and is asked again, as
/// pico asks every time.
fn frequency() -> i64 {
    static CACHE: AtomicI64 = AtomicI64::new(0);
    let cached = CACHE.load(Ordering::Relaxed);
    if cached != 0 {
        return cached;
    }
    let mut ticks_per_second = 0_i64;
    // SAFETY: a live local the call writes.
    unsafe { QueryPerformanceFrequency(&mut ticks_per_second) };
    CACHE.store(ticks_per_second, Ordering::Relaxed);
    ticks_per_second
}

/// Read the performance counter, which is what pico's `z_clock_now` reads.
pub fn clock_now() -> Clock {
    // Under the model checker a run's time is the run's own, which moves only when every thread of
    // it waits, so a deadline read here and a timed wait of the run's agree on one clock; it is
    // read in the counter's ticks, which the elapsed arithmetic divides by the counter's rate.
    #[cfg(feature = "model")]
    {
        Clock {
            quad_part: arith::ticks_of_nanos(wz_host_sync::monotonic_ns(), frequency()),
        }
    }
    #[cfg(not(feature = "model"))]
    {
        let mut ticks = 0_i64;
        // SAFETY: a live local the call writes.
        unsafe { QueryPerformanceCounter(&mut ticks) };
        Clock { quad_part: ticks }
    }
}

/// Elapsed time in `unit` between two readings, in pico's arithmetic.
pub fn clock_elapsed_between(instant: &Clock, epoch: &Clock, unit: Unit) -> c_ulong {
    arith::ticks_elapsed(instant.quad_part, epoch.quad_part, frequency(), unit)
}

/// Move a reading forward by `duration` units. A host with no counter leaves it
/// alone, as pico does.
pub fn clock_advance(clock: &mut Clock, unit: Unit, duration: c_ulong) {
    let frequency = frequency();
    if frequency == 0 {
        return;
    }
    // The counter wraps as pico's `LARGE_INTEGER` addition does on the host.
    clock.quad_part = clock
        .quad_part
        .wrapping_add(arith::ticks_advance(duration, frequency, unit));
}

// ---------------------------------------------------------------------------
// Wall clock
// ---------------------------------------------------------------------------

/// Read the wall clock as the C runtime's `ftime` does: the UTC seconds and
/// milliseconds from the system time, and the zone fields from the host's time zone.
/// pico reads only the first two; the others are filled as `ftime` documents them,
/// the minutes west of UTC for standard time and whether daylight time is in effect.
pub fn wall_now() -> WallTime {
    let mut filetime = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    // SAFETY: a live local the call writes.
    unsafe { GetSystemTimeAsFileTime(&mut filetime) };
    let ticks = (u64::from(filetime.dwHighDateTime) << 32) | u64::from(filetime.dwLowDateTime);
    let (time, millitm) = arith::unix_time_of_filetime(ticks);

    // SAFETY: a zeroed `TIME_ZONE_INFORMATION` is plain data, and the call writes it.
    let mut zone: TIME_ZONE_INFORMATION = unsafe { core::mem::zeroed() };
    // SAFETY: a live local the call writes.
    let id = unsafe { GetTimeZoneInformation(&mut zone) };
    let (timezone, dstflag) = if id == TIME_ZONE_ID_INVALID {
        // The call failed: report UTC rather than invent an offset.
        (0, 0)
    } else {
        (
            zone.Bias
                .checked_add(zone.StandardBias)
                .and_then(|bias| i16::try_from(bias).ok())
                .unwrap_or(0),
            i16::from(id == TIME_ZONE_ID_DAYLIGHT),
        )
    };
    WallTime {
        time,
        millitm,
        timezone,
        dstflag,
    }
}

/// The stamp the wall-time arithmetic runs on.
fn stamp(time: &WallTime) -> arith::Stamp {
    (time.time, time.millitm)
}

/// Elapsed time in `unit` on the wall clock since `time`, in pico's arithmetic: no
/// clamp, in the 32-bit `unsigned long` of this host.
pub fn wall_elapsed(time: &WallTime, unit: Unit) -> c_ulong {
    let now = stamp(&wall_now());
    let then = stamp(time);
    match unit {
        Unit::Micro => arith::wall_elapsed_us(now, then),
        Unit::Milli => arith::wall_elapsed_ms(now, then),
        Unit::Second => arith::wall_elapsed_s(now, then),
    }
}

/// Render `time` as LOCAL time in `buf` as `%Y-%m-%dT%H:%M:%SZ`, and say whether it
/// fit.
///
/// pico calls `localtime` and `strftime`. The C runtime's zone rules and Win32's are
/// the same host database, so this converts through `SystemTimeToTzSpecificLocalTime`
/// and writes the digits itself, which keeps the one format string pico has and drops
/// the runtime's non-reentrant `localtime`. (The trailing `Z` on a LOCAL time is
/// upstream's; reproducing it is fidelity, not endorsement.) `false` means the caller
/// must NUL-terminate.
///
/// # Safety
/// `buf` must point at `buflen` writable bytes.
pub unsafe fn wall_render_local(time: &WallTime, buf: *mut c_char, buflen: usize) -> bool {
    let Some(ticks) = arith::filetime_of_unix_secs(time.time) else {
        return false;
    };
    let filetime = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let mut utc: SYSTEMTIME = core::mem::zeroed();
    if FileTimeToSystemTime(&filetime, &mut utc) == 0 {
        return false;
    }
    let mut local: SYSTEMTIME = core::mem::zeroed();
    if SystemTimeToTzSpecificLocalTime(core::ptr::null(), &utc, &mut local) == 0 {
        return false;
    }
    let Some(text) = arith::format_iso(
        local.wYear,
        local.wMonth,
        local.wDay,
        local.wHour,
        local.wMinute,
        local.wSecond,
    ) else {
        return false;
    };
    if buflen < text.len() {
        return false;
    }
    core::ptr::copy_nonoverlapping(text.as_ptr().cast::<c_char>(), buf, text.len());
    true
}

// ---------------------------------------------------------------------------
// Randomness
// ---------------------------------------------------------------------------

/// Fill `len` bytes of `buf` with the process's random number generator, `ProcessPrng`
/// (`bcryptprimitives.dll`), which pico's `RtlGenRandom` draws from itself: the same
/// bytes, called with no layer between, and no `bcrypt.dll` loaded for them, as the
/// session's own entropy (`wz_runtime_posix::windows::WindowsEntropy`) draws them.
///
/// A failure is retried, as the Unix backend retries `EINTR`, because the export has
/// no error channel and a half-filled buffer would hand a caller predictable bytes
/// where it asked for random ones; the call is documented never to fail.
///
/// # Safety
/// `buf` must point at `len` writable bytes.
pub unsafe fn random_fill(buf: *mut c_void, len: usize) {
    while ProcessPrng(buf.cast::<u8>(), len) == 0 {
        // The rest of this thread's time slice, as a yield.
        Sleep(0);
    }
}

/// The whole file at `path`, read as zenoh-pico reads the certificate and key files its TLS
/// config keys name: Mbed TLS opens them with the C runtime's `fopen`, whose narrow path is the
/// process's ANSI code page, as `CreateFileA` reads it. `None` when the path holds a NUL, which no
/// C string carries, or the file cannot be opened or read to its end.
#[cfg(any(
    feature = "transport-link-tls",
    feature = "transport-link-quic",
    feature = "tls-mbedtls"
))]
pub(crate) fn read_file(path: &str) -> Option<alloc::vec::Vec<u8>> {
    use windows_sys::Win32::Storage::FileSystem::CreateFileA;
    if path.as_bytes().contains(&0) {
        return None;
    }
    let mut name = alloc::vec::Vec::with_capacity(path.len().saturating_add(1));
    name.extend_from_slice(path.as_bytes());
    name.push(0);
    // SAFETY: `name` is NUL-terminated and lives across the call; no security attributes and no
    // template are passed.
    let handle = unsafe {
        CreateFileA(
            name.as_ptr(),
            GENERIC_READ,
            FILE_SHARE_READ,
            core::ptr::null(),
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            core::ptr::null_mut(),
        )
    };
    read_handle(handle, usize::MAX).ok()
}

/// The whole file at the UTF-8 `path` a config is read from, at most `most` bytes. The path is
/// opened through the wide API (`CreateFileW`), as zenoh-c's `zc_config_from_file` opens it
/// through Rust's `std::fs`: a narrow open would read the bytes in the process's ANSI code page and
/// name another file, or none, for a path with a character outside ASCII.
#[cfg(feature = "config-document")]
pub(crate) fn read_config_file(
    path: &str,
    most: usize,
) -> Result<alloc::vec::Vec<u8>, super::ReadRefused> {
    use windows_sys::Win32::Storage::FileSystem::CreateFileW;
    if path.as_bytes().contains(&0) {
        return Err(super::ReadRefused::Unreadable);
    }
    let name: alloc::vec::Vec<u16> = path.encode_utf16().chain(core::iter::once(0)).collect();
    // SAFETY: `name` is NUL-terminated and lives across the call; no security attributes and no
    // template are passed.
    let handle = unsafe {
        CreateFileW(
            name.as_ptr(),
            GENERIC_READ,
            FILE_SHARE_READ,
            core::ptr::null(),
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            core::ptr::null_mut(),
        )
    };
    read_handle(handle, most)
}

/// The bytes of the file `handle` was opened on, read to its end and at most `most`, and the
/// handle closed: the read stops one byte past `most`, so a file larger than the bound is refused
/// after no more than that. An invalid handle, a failed open, is `Unreadable`.
#[cfg(any(
    feature = "transport-link-tls",
    feature = "transport-link-quic",
    feature = "tls-mbedtls",
    feature = "config-document"
))]
fn read_handle(
    handle: windows_sys::Win32::Foundation::HANDLE,
    most: usize,
) -> Result<alloc::vec::Vec<u8>, super::ReadRefused> {
    use super::ReadRefused;
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::ReadFile;
    if handle == INVALID_HANDLE_VALUE {
        return Err(ReadRefused::Unreadable);
    }
    let mut bytes = alloc::vec::Vec::new();
    let mut chunk = [0u8; 4096];
    let whole = loop {
        let room = most
            .saturating_add(1)
            .saturating_sub(bytes.len())
            .min(chunk.len());
        let mut got: u32 = 0;
        // SAFETY: `chunk` is writable for `room` bytes and more, `got` receives the count, and the
        // handle is open for synchronous reading (no `OVERLAPPED`).
        let ok = unsafe {
            ReadFile(
                handle,
                chunk.as_mut_ptr(),
                u32::try_from(room).unwrap_or(u32::MAX),
                &mut got,
                core::ptr::null_mut(),
            )
        };
        if ok == 0 {
            break Err(ReadRefused::Unreadable);
        }
        if got == 0 {
            break Ok(());
        }
        let Some(read) = usize::try_from(got).ok().and_then(|got| chunk.get(..got)) else {
            break Err(ReadRefused::Unreadable);
        };
        bytes.extend_from_slice(read);
        if bytes.len() > most {
            break Err(ReadRefused::PastBound);
        }
    };
    // SAFETY: the handle is open, and closed once.
    unsafe { CloseHandle(handle) };
    whole.map(|()| bytes)
}

#[cfg(any(
    feature = "transport-link-tls",
    feature = "transport-link-quic",
    feature = "tls-mbedtls",
    feature = "config-document"
))]
use windows_sys::Win32::{
    Foundation::GENERIC_READ,
    Storage::FileSystem::{FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, OPEN_EXISTING},
};

/// The host primitives of pico's multi-threaded arm: mutex, condvar and task. pico
/// compiles its own only under `Z_FEATURE_MULTI_THREAD == 1`
/// (`vendor/zenoh-pico/src/system/windows/system.c` @ `#if Z_FEATURE_MULTI_THREAD == 1`),
/// and so does this crate, under `multi-thread`.
#[cfg(feature = "multi-thread")]
mod threads {
    use core::ffi::c_void;
    use core::sync::atomic::{AtomicU32, Ordering};

    use windows_sys::Win32::Foundation::{
        CloseHandle, GetLastError, ERROR_TIMEOUT, HANDLE, WAIT_OBJECT_0,
    };
    use windows_sys::Win32::System::Threading::{
        AcquireSRWLockExclusive, CreateThread, InitializeConditionVariable, InitializeSRWLock,
        ReleaseSRWLockExclusive, SleepConditionVariableSRW, TryAcquireSRWLockExclusive,
        WaitForSingleObject, WaitOnAddress, WakeByAddressSingle, WakeConditionVariable,
        CONDITION_VARIABLE, INFINITE, SRWLOCK,
    };

    use super::{arith, clock_now, frequency, Clock};
    use crate::result::Z_ETIMEDOUT;
    use crate::result::{ZResult, Z_ERR_GENERIC, Z_OK};

    /// pico `_Z_ERR_SYSTEM_TASK_FAILED` (`utils/result.h:87`): what pico's Windows
    /// `_z_task_init` reports when `CreateThread` returns no handle.
    const Z_ERR_SYSTEM_TASK_FAILED: ZResult = -79;

    /// pico `_z_mutex_t`: `SRWLOCK`, one pointer. It needs no destroy and zero is its
    /// initial state.
    pub type RawMutex = SRWLOCK;
    /// pico `_z_condvar_t`: `CONDITION_VARIABLE`, one pointer.
    pub type RawCondvar = CONDITION_VARIABLE;
    /// pico `_z_task_t`: a thread `HANDLE`. pico declares it `HANDLE *` and stores the
    /// handle in the pointer-sized slot, so the owned value is pointer-sized either way.
    pub type RawTask = HANDLE;
    /// pico `z_task_attr_t`: `void *`, "not used in Windows".
    pub type TaskAttr = *mut c_void;

    /// The value of a task that was never started or has been joined or detached.
    pub const TASK_NULL: RawTask = core::ptr::null_mut();

    const _: () = {
        assert!(core::mem::size_of::<RawMutex>() == core::mem::size_of::<*mut c_void>());
        assert!(core::mem::size_of::<RawCondvar>() == core::mem::size_of::<*mut c_void>());
        assert!(core::mem::size_of::<RawTask>() == core::mem::size_of::<*mut c_void>());
        assert!(core::mem::size_of::<TaskAttr>() == core::mem::size_of::<*mut c_void>());
    };

    // ---------------------------------------------------------------------------
    // Mutex
    // ---------------------------------------------------------------------------

    /// Initialise a mutex in place (`InitializeSRWLock`).
    ///
    /// # Safety
    /// `m` must point at storage for a `RawMutex`.
    pub unsafe fn mutex_init(m: *mut RawMutex) -> ZResult {
        InitializeSRWLock(m);
        Z_OK
    }

    /// Destroy a mutex: an SRW lock has nothing to release, as in pico.
    ///
    /// # Safety
    /// `m` must point at a `RawMutex`.
    pub unsafe fn mutex_destroy(_m: *mut RawMutex) -> ZResult {
        Z_OK
    }

    /// Lock, blocking (exclusive).
    ///
    /// # Safety
    /// `m` must point at an initialised `RawMutex`.
    pub unsafe fn mutex_lock(m: *mut RawMutex) -> ZResult {
        AcquireSRWLockExclusive(m);
        Z_OK
    }

    /// Try to lock without blocking. A refusal is pico's generic error on Windows.
    ///
    /// # Safety
    /// As `mutex_lock`.
    pub unsafe fn mutex_try_lock(m: *mut RawMutex) -> ZResult {
        if TryAcquireSRWLockExclusive(m) {
            Z_OK
        } else {
            Z_ERR_GENERIC
        }
    }

    /// Unlock.
    ///
    /// # Safety
    /// As `mutex_lock`, and the caller holds the lock.
    pub unsafe fn mutex_unlock(m: *mut RawMutex) -> ZResult {
        ReleaseSRWLockExclusive(m);
        Z_OK
    }

    // ---------------------------------------------------------------------------
    // Condition variable
    // ---------------------------------------------------------------------------

    /// Initialise a condvar in place (`InitializeConditionVariable`). There is no clock
    /// to choose: the wait takes a relative timeout.
    ///
    /// # Safety
    /// `cv` must point at storage for a `RawCondvar`.
    pub unsafe fn condvar_init(cv: *mut RawCondvar) -> ZResult {
        InitializeConditionVariable(cv);
        Z_OK
    }

    /// Destroy a condvar: nothing to release, as in pico.
    ///
    /// # Safety
    /// `cv` must point at a `RawCondvar`.
    pub unsafe fn condvar_destroy(_cv: *mut RawCondvar) -> ZResult {
        Z_OK
    }

    /// Wake one waiter.
    ///
    /// # Safety
    /// `cv` must point at an initialised `RawCondvar`.
    pub unsafe fn condvar_signal(cv: *mut RawCondvar) -> ZResult {
        WakeConditionVariable(cv);
        Z_OK
    }

    /// Wait, releasing `m`. pico ignores the wait's result and so does this: the only
    /// failure `SleepConditionVariableSRW` has without a timeout is a bad argument.
    ///
    /// # Safety
    /// `cv` and `m` must be initialised, and the caller holds `m` exclusively.
    pub unsafe fn condvar_wait(cv: *mut RawCondvar, m: *mut RawMutex) -> ZResult {
        SleepConditionVariableSRW(cv, m, INFINITE, 0);
        Z_OK
    }

    /// Wait until an ABSOLUTE performance-counter deadline.
    ///
    /// `SleepConditionVariableSRW` takes a relative timeout, so the deadline becomes the
    /// milliseconds from now, as pico does (`system.c:210-232`); a timeout is
    /// `Z_ETIMEDOUT` and any other failure is pico's generic error. A host with no
    /// counter cannot make the conversion and is an error, as in pico.
    ///
    /// # Safety
    /// As `condvar_wait`.
    pub unsafe fn condvar_wait_until(
        cv: *mut RawCondvar,
        m: *mut RawMutex,
        abstime: &Clock,
    ) -> ZResult {
        let frequency = frequency();
        if frequency == 0 {
            return Z_ERR_GENERIC;
        }
        let block = arith::remaining_millis(abstime.quad_part, clock_now().quad_part, frequency);
        if SleepConditionVariableSRW(cv, m, block, 0) == 0 {
            if GetLastError() == ERROR_TIMEOUT {
                Z_ETIMEDOUT
            } else {
                Z_ERR_GENERIC
            }
        } else {
            Z_OK
        }
    }

    // ---------------------------------------------------------------------------
    // Task
    // ---------------------------------------------------------------------------

    /// What a started thread needs, handed through the one pointer `CreateThread` passes. It
    /// lies in the frame of `task_spawn`, which waits until the thread has copied it out, so a
    /// task takes no memory of the library's and the number of tasks is the system's to bound,
    /// as zenoh-pico's are.
    struct Handoff {
        fun: extern "C" fn(*mut c_void) -> *mut c_void,
        arg: *mut c_void,
        /// 1 once the thread has copied `fun` and `arg`: what `task_spawn` waits on.
        taken: AtomicU32,
    }

    /// The thread entry point, in the calling convention `CreateThread` uses. pico casts
    /// the C function to it; that is the same call on 64-bit Windows and a corrupted
    /// stack on 32-bit, where the two conventions differ, so wz enters through a function
    /// that is the right type and calls the C one itself. The C function's return value
    /// has nowhere to go (pico's thread exit code is the low half of that pointer and
    /// nothing reads it), so the exit code is 0.
    unsafe extern "system" fn thread_main(handoff: *mut c_void) -> u32 {
        let handoff = handoff.cast_const().cast::<Handoff>();
        let (fun, arg) = ((*handoff).fun, (*handoff).arg);
        let taken = core::ptr::addr_of!((*handoff).taken);
        // Once the word is set the spawning thread may return and its frame be gone: the wake
        // names the address and reads nothing at it.
        (*taken).store(1, Ordering::Release);
        WakeByAddressSingle(taken.cast::<c_void>());
        fun(arg);
        0
    }

    /// Start a thread running `fun(arg)` (`CreateThread`), and return once it has taken
    /// `fun` and `arg` from this frame. `attr` is unused on Windows, as in pico. No handle is
    /// pico's `_Z_ERR_SYSTEM_TASK_FAILED`.
    ///
    /// # Safety
    /// `task` must be valid and writable.
    pub unsafe fn task_spawn(
        task: *mut RawTask,
        _attr: *mut TaskAttr,
        fun: extern "C" fn(*mut c_void) -> *mut c_void,
        arg: *mut c_void,
    ) -> ZResult {
        let handoff = Handoff {
            fun,
            arg,
            taken: AtomicU32::new(0),
        };
        let handle = CreateThread(
            core::ptr::null(),
            0,
            Some(thread_main),
            core::ptr::addr_of!(handoff).cast::<c_void>(),
            0,
            core::ptr::null_mut(),
        );
        if handle.is_null() {
            return Z_ERR_SYSTEM_TASK_FAILED;
        }
        let untaken = 0u32;
        while handoff.taken.load(Ordering::Acquire) == 0 {
            // Returns once the word differs from `untaken` or a wake came, and may return
            // without either: the word is read again.
            WaitOnAddress(
                core::ptr::addr_of!(handoff.taken).cast::<c_void>(),
                core::ptr::addr_of!(untaken).cast::<c_void>(),
                core::mem::size_of::<u32>(),
                INFINITE,
            );
        }
        *task = handle;
        Z_OK
    }

    /// Wait for a started task to finish and release its handle. The handle is not null.
    /// pico leaves the handle for a later free; wz's join consumes the task, so it closes
    /// it here, on every path.
    ///
    /// # Safety
    /// `handle` must be a task `task_spawn` started and nothing has joined or detached.
    pub unsafe fn task_join(handle: RawTask) -> ZResult {
        let waited = WaitForSingleObject(handle, INFINITE);
        CloseHandle(handle);
        if waited == WAIT_OBJECT_0 {
            Z_OK
        } else {
            Z_ERR_GENERIC
        }
    }

    /// Release a started task WITHOUT waiting: closing the handle is what detaches a
    /// Windows thread, which keeps running. The handle is not null.
    ///
    /// # Safety
    /// As `task_join`.
    pub unsafe fn task_detach(handle: RawTask) -> ZResult {
        if CloseHandle(handle) == 0 {
            Z_ERR_GENERIC
        } else {
            Z_OK
        }
    }
}
#[cfg(feature = "multi-thread")]
pub use threads::*;

// ---------------------------------------------------------------------------
// Reading a number
// ---------------------------------------------------------------------------

// The C runtime's number reader in the C locale, which only the advanced publisher's cache reads a
// time's number with.
#[cfg(feature = "advanced")]
mod c_number {
    use core::ffi::{c_char, c_void};

    /// The C runtime's `LC_NUMERIC`.
    const LC_NUMERIC: core::ffi::c_int = 4;

    // The C runtime's locale and number reader, imported by DLL name as its heap is.
    #[cfg_attr(
        target_arch = "x86",
        link(
            name = "api-ms-win-crt-locale-l1-1-0.dll",
            kind = "raw-dylib",
            modifiers = "+verbatim",
            import_name_type = "undecorated"
        )
    )]
    #[cfg_attr(
        not(target_arch = "x86"),
        link(
            name = "api-ms-win-crt-locale-l1-1-0.dll",
            kind = "raw-dylib",
            modifiers = "+verbatim"
        )
    )]
    extern "C" {
        #[link_name = "_create_locale"]
        fn crt_create_locale(category: core::ffi::c_int, locale: *const c_char) -> *mut c_void;
        #[link_name = "_free_locale"]
        fn crt_free_locale(locale: *mut c_void);
    }

    #[cfg_attr(
        target_arch = "x86",
        link(
            name = "api-ms-win-crt-convert-l1-1-0.dll",
            kind = "raw-dylib",
            modifiers = "+verbatim",
            import_name_type = "undecorated"
        )
    )]
    #[cfg_attr(
        not(target_arch = "x86"),
        link(
            name = "api-ms-win-crt-convert-l1-1-0.dll",
            kind = "raw-dylib",
            modifiers = "+verbatim"
        )
    )]
    extern "C" {
        #[link_name = "_strtod_l"]
        fn crt_strtod_l(text: *const c_char, end: *mut *mut c_char, locale: *mut c_void) -> f64;
    }

    /// The C runtime's `strtod` in the C locale, whatever locale the program set: a radix character
    /// a program's `setlocale` chose (`,`) would cut a number short or read another. Read with
    /// `_strtod_l` over a locale made once for the process; `None` where the C locale cannot be made.
    ///
    /// # Safety
    /// `text` is a NUL-terminated string, and `end` null or a place the reader writes where it
    /// stopped.
    pub(crate) unsafe fn strtod_c(text: *const c_char, end: *mut *mut c_char) -> Option<f64> {
        let locale = c_locale()?;
        // SAFETY: the caller's, and `locale` is a locale the process keeps for its life.
        Some(unsafe { crt_strtod_l(text, end, locale) })
    }

    /// The C locale's numeric category, made once for the process and kept: `None` while the C
    /// runtime cannot make it (it has no memory).
    fn c_locale() -> Option<*mut c_void> {
        use core::sync::atomic::{AtomicPtr, Ordering};
        static C_LOCALE: AtomicPtr<c_void> = AtomicPtr::new(core::ptr::null_mut());
        let held = C_LOCALE.load(Ordering::Acquire);
        if !held.is_null() {
            return Some(held);
        }
        // SAFETY: "C" names the locale every C runtime has.
        let made = unsafe { crt_create_locale(LC_NUMERIC, c"C".as_ptr()) };
        if made.is_null() {
            return None;
        }
        match C_LOCALE.compare_exchange(
            core::ptr::null_mut(),
            made,
            Ordering::AcqRel,
            Ordering::Acquire,
        ) {
            Ok(_) => Some(made),
            Err(first) => {
                // Another thread made it first; its locale is the one kept.
                // SAFETY: `made` is this call's own locale, which nothing else holds.
                unsafe { crt_free_locale(made) };
                Some(first)
            }
        }
    }

    #[cfg(test)]
    #[cfg_attr(
        target_arch = "x86",
        link(
            name = "api-ms-win-crt-locale-l1-1-0.dll",
            kind = "raw-dylib",
            modifiers = "+verbatim",
            import_name_type = "undecorated"
        )
    )]
    #[cfg_attr(
        not(target_arch = "x86"),
        link(
            name = "api-ms-win-crt-locale-l1-1-0.dll",
            kind = "raw-dylib",
            modifiers = "+verbatim"
        )
    )]
    extern "C" {
        #[link_name = "_configthreadlocale"]
        fn crt_configthreadlocale(kind: core::ffi::c_int) -> core::ffi::c_int;
        #[link_name = "setlocale"]
        fn crt_setlocale(category: core::ffi::c_int, locale: *const c_char) -> *mut c_char;
    }

    #[cfg(test)]
    #[cfg_attr(
        target_arch = "x86",
        link(
            name = "api-ms-win-crt-convert-l1-1-0.dll",
            kind = "raw-dylib",
            modifiers = "+verbatim",
            import_name_type = "undecorated"
        )
    )]
    #[cfg_attr(
        not(target_arch = "x86"),
        link(
            name = "api-ms-win-crt-convert-l1-1-0.dll",
            kind = "raw-dylib",
            modifiers = "+verbatim"
        )
    )]
    extern "C" {
        #[link_name = "strtod"]
        fn crt_strtod(text: *const c_char, end: *mut *mut c_char) -> f64;
    }

    /// Runs `read` with this thread's numeric locale German's, whose radix is `,`, and gives back
    /// what it returned. A test of a reader that must not follow the locale a program set; a
    /// runtime that refuses the locale fails it, since a test that reads nothing judges nothing.
    #[cfg(test)]
    pub(crate) fn in_comma_locale<R>(read: impl FnOnce() -> R) -> R {
        /// `_ENABLE_PER_THREAD_LOCALE`: a `setlocale` after it sets this thread's locale alone.
        const PER_THREAD: core::ffi::c_int = 1;
        // SAFETY: plain calls of the runtime with its own constants and NUL-terminated names.
        let kept = unsafe { crt_configthreadlocale(PER_THREAD) };
        // SAFETY: as above.
        if unsafe { crt_setlocale(LC_NUMERIC, c"de-DE".as_ptr()) }.is_null() {
            // SAFETY: as above.
            unsafe { crt_configthreadlocale(kept) };
            panic!("the C runtime refused the de-DE locale, which every Windows has");
        }
        // SAFETY: a NUL-terminated literal and no end.
        let plain = unsafe { crt_strtod(c"1.5".as_ptr(), core::ptr::null_mut()) };
        let read = read();
        // SAFETY: as above; the thread goes back to the C locale and to the process's.
        unsafe {
            crt_setlocale(LC_NUMERIC, c"C".as_ptr());
            crt_configthreadlocale(kept);
        }
        assert_eq!(
            plain, 1.0,
            "the comma locale is this thread's while the reader runs"
        );
        read
    }
}
#[cfg(all(test, feature = "advanced"))]
pub(crate) use c_number::in_comma_locale;
#[cfg(feature = "advanced")]
pub(crate) use c_number::strtod_c;

#[cfg(test)]
mod tests {
    use super::*;

    /// The sizes the Rust types occupy, printed in the one line shape a C probe's
    /// output is compared with.
    ///
    /// The compile-time asserts above pin these against what pico's Windows header
    /// says they are (a pointer for the lock, the condition variable, the task
    /// handle and the attribute; eight bytes for the counter reading; sixteen for
    /// `struct timeb`), which is a claim read off that header. A C compiler on a
    /// Windows host is what can measure it, and the CI job that does prints its own
    /// line in the same shape and compares the two. This test is what makes the
    /// Rust half of that comparison come from the build and not from a literal
    /// typed into a workflow, so a type that changes size changes the line.
    #[cfg(feature = "multi-thread")]
    #[test]
    fn the_rust_types_report_their_sizes_in_the_shape_the_c_probe_does() {
        println!(
            "layout-rust: srwlock={} condvar={} large_integer={} timeb={} handle={}",
            std::mem::size_of::<RawMutex>(),
            std::mem::size_of::<RawCondvar>(),
            std::mem::size_of::<Clock>(),
            std::mem::size_of::<WallTime>(),
            std::mem::size_of::<RawTask>(),
        );
    }

    /// The wall clock reads the same instant the standard library does, which is the
    /// one thing the FILETIME-to-Unix conversion can be wrong about without any
    /// arithmetic test noticing.
    #[test]
    fn the_wall_clock_is_the_unix_time_of_now() {
        let std_secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("after 1970")
            .as_secs() as i64;
        let wall = wall_now();
        assert!(
            (wall.time - std_secs).abs() <= 2,
            "wall {} vs std {}",
            wall.time,
            std_secs
        );
        assert!(wall.millitm < 1000);
    }

    /// The WALL clock family does NOT clamp: a future timestamp wraps, as upstream's
    /// unsigned cast does.
    #[test]
    fn a_future_wall_time_wraps_rather_than_clamping() {
        let now = wall_now();
        let future = WallTime {
            time: now.time + 3_600,
            ..now
        };
        assert!(wall_elapsed(&future, Unit::Second) > c_ulong::MAX / 2);
    }

    /// The counter is monotonic and has a frequency, and an interval measured across a
    /// real sleep is at least the sleep.
    #[test]
    fn the_performance_counter_measures_a_real_interval() {
        assert!(frequency() > 0, "this host has no performance counter");
        let before = clock_now();
        std::thread::sleep(std::time::Duration::from_millis(50));
        let after = clock_now();
        assert!(after.quad_part > before.quad_part);
        assert!(clock_elapsed_between(&after, &before, Unit::Milli) >= 40);
    }

    /// A thread started through `CreateThread` runs the C function with its argument
    /// and a join waits for it, which is what the trampoline exists to guarantee.
    #[cfg(feature = "multi-thread")]
    #[test]
    fn the_trampoline_runs_the_function_and_join_waits() {
        use crate::result::Z_OK;
        use std::sync::atomic::AtomicBool;
        static RAN: AtomicBool = AtomicBool::new(false);
        extern "C" fn body(arg: *mut c_void) -> *mut c_void {
            std::thread::sleep(std::time::Duration::from_millis(50));
            assert_eq!(arg as usize, 0x5eed);
            RAN.store(true, Ordering::SeqCst);
            std::ptr::null_mut()
        }
        let mut task = TASK_NULL;
        // SAFETY: a live local, and a function with the right C signature.
        unsafe {
            assert_eq!(
                task_spawn(&mut task, std::ptr::null_mut(), body, 0x5eed as *mut c_void),
                Z_OK
            );
            assert!(!task.is_null());
            assert_eq!(task_join(task), Z_OK);
        }
        assert!(
            RAN.load(Ordering::SeqCst),
            "join returned before the thread ran"
        );
    }
}
