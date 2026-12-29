// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a C library written in Rust links in `std`'s place on a host: the global allocator, the C
//! library its calls forward to, the report a panic writes and the abort it ends in. The allocator
//! and the panic handler are defined by the library's last crate, which expands
//! [`c_library_runtime!`], not by this rlib: the pico C library (`wz-capi-pico-lib`, through the
//! ABI crate's macro of the same name) and the library of its additional doors
//! (`wz-capi-pico-ext`), which reaches the first through C alone and so cannot take these from
//! it (docs/capi-pico-additional-library.md). Each library that expands the macro has its own
//! allocator static and its own panic handler, over the host's one heap.
//!
//! On a POSIX host the heap is the process's own `malloc`, the one zenoh-pico allocates from and
//! the one `z_malloc` hands a program (`wz-capi-pico`'s `os::malloc`), so a library adds no
//! allocator of its own to the process. A block whose alignment `malloc` does not promise is taken with
//! `posix_memalign`, whose blocks `free` releases; which call a block came from is read again
//! from its layout when it is released, the rule the standard library's own allocator over the C
//! library keeps.
//!
//! On Windows the heap is the process heap (`GetProcessHeap`), taken with `HeapAlloc` as the
//! standard library's own allocator takes it there, so the library's memory is the system's and
//! no call of the C runtime. The C runtime's `malloc`, which `z_malloc` hands a program as
//! zenoh-pico's Windows backend does, allocates from the same heap. A block whose alignment
//! `HeapAlloc` does not promise is taken larger and aligned inside it, with the address
//! `HeapAlloc` gave kept in the word before the block, from which it is released.
//!
//! On either host the heap holds what the pico library reserves before a session's traffic: its process
//! pools and each session's arena, taken by the open. The host layer under the engine takes none of
//! it after the open: a lock and a condition variable are a word of their owner's, a thread the
//! library starts lies in a record of `wz-host-sync`'s static pool, a program's task is started
//! from the spawning frame, and a wait over several sockets names them from the waiting stack
//! (docs/c-abi-no-heap-pools.md, section 7).
//!
//! A panic ends the process, as a failed assertion in zenoh-pico does: a library without `std`
//! does not unwind (docs/c-abi-engine-and-memory.md, section 3), and what is left to panic is a
//! defect, since memory and the wire are refused by code. A debug build writes the place the panic
//! was raised, and the build that formats a report its message too, to standard error first, and
//! on Windows to a debugger, from a buffer on the stack. A release build writes nothing and reads
//! nothing of the panic, so no place or message of any panic is linked into its image: a person
//! reading the packaged library learns from it neither the sources nor the toolchain it was built
//! from, and a crash is located by the symbols kept apart from it. The personality routine the
//! toolchain's prebuilt `core` names on a POSIX host is answered here too, and it aborts.
//!
//! `host-std`: the library that links this crate is a host's with `std`, whose C runtime is
//! `std`'s, so the one an MSVC target links in Visual Studio's place is not loaded beside it.

#![cfg_attr(not(test), no_std)]

#[cfg(test)]
use wz_test_panics as _;

/// The C library's heap, the global allocator of a POSIX host's library.
#[cfg(unix)]
mod c_heap {
    use core::alloc::{GlobalAlloc, Layout};
    use core::ffi::c_void;

    /// The alignment every block `malloc` returns has: two words on a 64-bit host, one on a 32-bit
    /// one (glibc's `MALLOC_ALIGNMENT` is at least this).
    const MALLOC_ALIGN: usize = if cfg!(target_pointer_width = "64") {
        16
    } else {
        8
    };

    /// Whether `malloc` alone gives a block of `layout`: an alignment it promises, which a block
    /// smaller than its alignment may not get from an allocator that packs small sizes.
    fn malloc_fits(layout: &Layout) -> bool {
        layout.align() <= MALLOC_ALIGN && layout.align() <= layout.size()
    }

    /// The C library's heap.
    pub struct CHeap;

    // SAFETY: every block is the C library's, of at least the layout's size and alignment, and is
    // released by the call that matches the one that took it (`malloc_fits` reads the same answer
    // from the same layout at both ends).
    // Each method is one body out of line, the test of the layout inside it: the image allocates at
    // hundreds of sites, and a method in line was its test and its call of the C library at each,
    // where a site keeps a call, as zenoh-pico's sites keep their call of `malloc`.
    unsafe impl GlobalAlloc for CHeap {
        #[inline(never)]
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            if malloc_fits(&layout) {
                libc::malloc(layout.size()).cast()
            } else {
                aligned_alloc(&layout, false)
            }
        }

        #[inline(never)]
        unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
            if malloc_fits(&layout) {
                libc::calloc(1, layout.size()).cast()
            } else {
                aligned_alloc(&layout, true)
            }
        }

        #[inline(never)]
        unsafe fn dealloc(&self, ptr: *mut u8, _layout: Layout) {
            // `posix_memalign`'s blocks are `free`'s too, so either kind is released alike.
            libc::free(ptr.cast());
        }

        #[inline(never)]
        unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
            let new_layout = Layout::from_size_align_unchecked(new_size, layout.align());
            if malloc_fits(&layout) && malloc_fits(&new_layout) {
                return libc::realloc(ptr.cast(), new_size).cast();
            }
            moved(ptr, layout, new_layout)
        }
    }

    /// A block of `layout` from `posix_memalign`, whose alignment must be a power of two and a
    /// multiple of a word, its bytes zero when `zeroed`. Null when the C library has none.
    #[cold]
    #[inline(never)]
    unsafe fn aligned_alloc(layout: &Layout, zeroed: bool) -> *mut u8 {
        let align = layout.align().max(core::mem::size_of::<usize>());
        let mut block: *mut c_void = core::ptr::null_mut();
        if libc::posix_memalign(&mut block, align, layout.size()) != 0 {
            return core::ptr::null_mut();
        }
        let block = block.cast::<u8>();
        if zeroed {
            core::ptr::write_bytes(block, 0, layout.size());
        }
        block
    }

    /// The block `ptr` of `layout` moved to a block of `new_layout`, what it held kept up to the
    /// smaller size, and `ptr` released: a resize `realloc` cannot keep the alignment of. Null,
    /// with `ptr` kept, when the C library has no block.
    #[cold]
    #[inline(never)]
    unsafe fn moved(ptr: *mut u8, layout: Layout, new_layout: Layout) -> *mut u8 {
        let block = CHeap.alloc(new_layout);
        if !block.is_null() {
            core::ptr::copy_nonoverlapping(ptr, block, layout.size().min(new_layout.size()));
            CHeap.dealloc(ptr, layout);
        }
        block
    }
}

/// The process heap, the global allocator of the library on Windows.
#[cfg(windows)]
mod process_heap {
    use core::alloc::{GlobalAlloc, Layout};
    use core::ffi::c_void;

    use windows_sys::Win32::System::Memory::{
        GetProcessHeap, HeapAlloc, HeapFree, HeapReAlloc, HEAP_FLAGS, HEAP_NONE, HEAP_ZERO_MEMORY,
    };

    /// The alignment every block `HeapAlloc` returns has (`MEMORY_ALLOCATION_ALIGNMENT`): sixteen
    /// bytes on a 64-bit Windows, eight on a 32-bit one.
    const HEAP_ALIGN: usize = if cfg!(target_pointer_width = "64") {
        16
    } else {
        8
    };

    /// Whether `HeapAlloc` alone gives a block of `layout`. Its alignment holds for a block of any
    /// size, so the size does not enter, as it does for `malloc`.
    fn heap_fits(layout: &Layout) -> bool {
        layout.align() <= HEAP_ALIGN
    }

    /// The process heap.
    pub struct ProcessHeap;

    impl ProcessHeap {
        /// A block of `layout` with `flags` (`HEAP_ZERO_MEMORY` for a zeroed one). Null when the
        /// heap has none.
        ///
        /// # Safety
        /// `layout` has a size other than zero.
        unsafe fn take(layout: &Layout, flags: HEAP_FLAGS) -> *mut u8 {
            let heap = GetProcessHeap();
            if heap.is_null() {
                return core::ptr::null_mut();
            }
            if heap_fits(layout) {
                return HeapAlloc(heap, flags, layout.size()).cast();
            }
            Self::take_aligned(heap, layout, flags)
        }

        /// [`Self::take`] for an alignment past the heap's own, from the process heap `heap`: out
        /// of line, so a site whose layout the heap's alignment holds carries none of it.
        ///
        /// # Safety
        /// As [`Self::take`]; `heap` is the process heap.
        #[cold]
        #[inline(never)]
        unsafe fn take_aligned(
            heap: windows_sys::Win32::Foundation::HANDLE,
            layout: &Layout,
            flags: HEAP_FLAGS,
        ) -> *mut u8 {
            // Room for the block at any of the offsets its alignment allows, one word at least.
            let Some(total) = layout.size().checked_add(layout.align()) else {
                return core::ptr::null_mut();
            };
            let base = HeapAlloc(heap, flags, total).cast::<u8>();
            if base.is_null() {
                return base;
            }
            // `base` is aligned to `HEAP_ALIGN`, below the layout's alignment and at least a word,
            // so the offset is between a word and the alignment: the block ends within `total`
            // and the word before it is `base`'s own.
            let offset = layout.align() - (base as usize & (layout.align() - 1));
            let block = base.add(offset);
            block.cast::<*mut u8>().sub(1).write(base);
            block
        }

        /// The address `HeapAlloc` gave for the block of `layout` at `block`.
        ///
        /// # Safety
        /// `block` is a block `take` gave for `layout`.
        unsafe fn base_of(block: *mut u8, layout: &Layout) -> *mut c_void {
            if heap_fits(layout) {
                block.cast()
            } else {
                block.cast::<*mut u8>().sub(1).read().cast()
            }
        }
    }

    // SAFETY: every block is the process heap's, of at least the layout's size and alignment, and
    // is released from the address `HeapAlloc` gave (`heap_fits` reads the same answer from the
    // same layout at both ends).
    // Each method is one body out of line, the test of the layout inside it, as the C library's
    // heap's methods are.
    unsafe impl GlobalAlloc for ProcessHeap {
        #[inline(never)]
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            Self::take(&layout, HEAP_NONE)
        }

        #[inline(never)]
        unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
            Self::take(&layout, HEAP_ZERO_MEMORY)
        }

        #[inline(never)]
        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            HeapFree(GetProcessHeap(), HEAP_NONE, Self::base_of(ptr, &layout));
        }

        #[inline(never)]
        unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
            if heap_fits(&layout) {
                return HeapReAlloc(GetProcessHeap(), HEAP_NONE, ptr.cast::<c_void>(), new_size)
                    .cast();
            }
            moved(
                ptr,
                layout,
                Layout::from_size_align_unchecked(new_size, layout.align()),
            )
        }
    }

    /// The block `ptr` of `layout` moved to a block of `new_layout`, what it held kept up to the
    /// smaller size, and `ptr` released: a resize `HeapReAlloc` cannot keep the alignment of.
    /// Null, with `ptr` kept, when the heap has no block.
    #[cold]
    #[inline(never)]
    unsafe fn moved(ptr: *mut u8, layout: Layout, new_layout: Layout) -> *mut u8 {
        let block = ProcessHeap.alloc(new_layout);
        if !block.is_null() {
            core::ptr::copy_nonoverlapping(ptr, block, layout.size().min(new_layout.size()));
            ProcessHeap.dealloc(ptr, layout);
        }
        block
    }
}

// The C library a library calls (its heap, threads, clocks and sockets), named for the linker.
// A program with `std` has it named through `std`; the `libc` crate names none on a host outside
// `std`'s own build (on GNU/Linux only as `std`'s dependency, on any host not with its `std`
// feature, which this graph turns on). Unnamed, the library carries no DT_NEEDED for it and each
// of its calls is an unversioned reference, which the loader binds to the OLDEST version of the
// symbol: glibc's 2.2.5 compatibility `pthread_cond_*`, whose condition variable is another
// object, so `z_condvar_init` failed and a timed wait returned at once (measured on the first
// build). Named here, the link records the C library and the default version of every symbol.
// `pthread` is its own library before glibc 2.34; the linker drops a library nothing needs.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[link(name = "pthread")]
#[link(name = "c")]
extern "C" {}
// Every other POSIX host keeps its threads in its C library.
#[cfg(all(unix, not(all(target_os = "linux", target_env = "gnu"))))]
#[link(name = "c")]
extern "C" {}
// Windows names no library of Visual Studio. What the compiler's own code calls of the C runtime on
// an MSVC target (`memcpy` and its kin, the stack probe, a 32-bit build's 64-bit division, the
// DLL's entry, `_fltused`, the frame handler the prebuilt `core` names) is defined by
// `wz-msvc-runtime`, loaded below; the C runtime's heap that `z_malloc` hands a program is imported
// from the system's runtime DLL by name (`wz-capi-pico`'s `src/os/windows.rs`); and every system
// call of this crate names its DLL itself (`windows-sys`'s `raw-dylib` imports). So a library
// links without Visual Studio, and its DLL imports no C runtime DLL of Visual Studio's
// (`VCRUNTIME140.dll`) for a program's machine to carry. A build under a sanitizer is the one that
// does: there `wz-msvc-runtime` names the toolset's C runtime in its own place, the runtime the
// toolset's sanitizer runtime stands on.

// The heap a library without `std` allocates from, the global allocator of the C library's
// artifact (`c_library_runtime!`).
#[cfg(unix)]
pub use c_heap::CHeap as Heap;
#[cfg(windows)]
pub use process_heap::ProcessHeap as Heap;

/// Ends the process: where a panic of the C library ends (`c_library_runtime!`), and the
/// personality routine's answer if it were ever reached, since nothing unwinds. The prebuilt
/// `core`'s unwind tables name that routine on a POSIX host; an MSVC build's name the C runtime's
/// `__CxxFrameHandler3` instead.
#[cfg(unix)]
pub fn abort() -> ! {
    // SAFETY: ends the process; nothing returns.
    unsafe { libc::abort() }
}

/// Ends the process as the C runtime's `abort` does on Windows with no handler to call:
/// `__fastfail(FAST_FAIL_FATAL_APP_EXIT)`, which the system ends the process on at once, with the
/// code a crash report names, and which nothing in the process can intercept.
#[cfg(windows)]
pub fn abort() -> ! {
    const FAST_FAIL_FATAL_APP_EXIT: u32 = 7;
    // SAFETY: the fast-fail interrupt ends the process; nothing returns.
    unsafe {
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        core::arch::asm!("int 0x29", in("ecx") FAST_FAIL_FATAL_APP_EXIT, options(noreturn, nostack));
        #[cfg(target_arch = "aarch64")]
        core::arch::asm!("brk #0xf003", in("x0") FAST_FAIL_FATAL_APP_EXIT, options(noreturn, nostack));
    }
}

/// The most bytes a panic's report takes, its line end and the NUL after it included: what fits of
/// the panic's message and place, on the stack, since what panicked may be the heap itself.
#[cfg(any(test, debug_assertions, feature = "panic-report-formatted"))]
const PANIC_REPORT_BYTES: usize = 512;

/// What ends a report cut short at [`PANIC_REPORT_BYTES`].
#[cfg(any(test, debug_assertions, feature = "panic-report-formatted"))]
const PANIC_REPORT_CUT: &[u8] = b"...";

/// What ends every report: a line's end, and the NUL a call that reads a C string stops at.
#[cfg(any(test, debug_assertions, feature = "panic-report-formatted"))]
const PANIC_REPORT_END: &[u8] = b"\n\0";

/// A panic's report, written into a buffer of its own and never the heap: the place the panic was
/// raised and, in the build that formats it (`panic-report-formatted`), its message, as `std`'s
/// handler writes them, as far as the buffer holds them, cut at a character's start and marked when
/// cut, then a line's end and a NUL. A release build without that feature writes none
/// ([`panicked`]).
#[cfg(any(test, debug_assertions, feature = "panic-report-formatted"))]
pub(crate) struct PanicReport {
    bytes: [u8; PANIC_REPORT_BYTES],
    /// The bytes written, the end included once the report is whole.
    len: usize,
    /// Whether the text did not fit.
    cut: bool,
}

#[cfg(any(test, debug_assertions, feature = "panic-report-formatted"))]
impl PanicReport {
    /// The report of a panic raised at `place`: the place alone, a debug build's. The library is held to no
    /// panic reachable from its input, so a report only locates a defect, which the place does.
    /// No message is read, not even a literal one: a handler that reads none leaves the arguments of
    /// every panic of the image unread, so the code that would format them is not linked.
    #[cfg(any(test, all(debug_assertions, not(feature = "panic-report-formatted"))))]
    pub(crate) fn of(place: Option<&core::panic::Location<'_>>) -> Self {
        Self::at(place).ended()
    }

    /// The report of a panic raised at `place` with `message` formatted whole by `core::fmt`,
    /// its arguments written out: a debug build's (`panic-report-formatted`).
    #[cfg(feature = "panic-report-formatted")]
    pub(crate) fn formatted(
        place: Option<&core::panic::Location<'_>>,
        message: &dyn core::fmt::Display,
    ) -> Self {
        let mut report = Self::at(place);
        report.text(":\n");
        // An error is the text cut short, which `cut` marks.
        let _ = core::fmt::write(&mut report, format_args!("{message}"));
        report.ended()
    }

    /// A report begun with the place a panic was raised.
    fn at(place: Option<&core::panic::Location<'_>>) -> Self {
        let mut report = Self {
            bytes: [0; PANIC_REPORT_BYTES],
            len: 0,
            cut: false,
        };
        report.text("panicked");
        if let Some(place) = place {
            report.text(" at ");
            report.text(place.file());
            report.text(":");
            report.number(place.line());
            report.text(":");
            report.number(place.column());
        }
        report
    }

    /// The report closed: the mark of a cut where one was made, then the end.
    fn ended(mut self) -> Self {
        if self.cut {
            self.put(PANIC_REPORT_CUT);
        }
        self.put(PANIC_REPORT_END);
        self
    }

    /// Append `text` as far as the room holds it, cut at a character's start; whether it was
    /// taken whole. Out of line, as `number` is: a report calls each more than once, and a copy of
    /// either in line at each call is code the image carries for a panic it is held never to raise.
    #[inline(never)]
    fn text(&mut self, text: &str) -> bool {
        let mut take = text.len().min(self.room());
        // Ends at 0 at the latest, which is a boundary.
        while !text.is_char_boundary(take) {
            take = take.saturating_sub(1);
        }
        self.take(text.as_bytes(), take)
    }

    /// Append `value` in decimal, by its own digits rather than `core::fmt`'s integer writer,
    /// which the report would otherwise link.
    #[inline(never)]
    fn number(&mut self, value: u32) {
        // Room for the ten digits of `u32::MAX`.
        let mut digits = [0u8; 10];
        let mut start = digits.len();
        let mut rest = value;
        loop {
            start = start.saturating_sub(1);
            if let Some(digit) = digits.get_mut(start) {
                *digit = b'0'.wrapping_add((rest % 10) as u8);
            }
            rest /= 10;
            if rest == 0 {
                break;
            }
        }
        let digits = digits.get(start..).unwrap_or_default();
        self.take(digits, digits.len().min(self.room()));
    }

    /// Append the first `take` of `bytes`, marking the text cut when that is not all of them;
    /// nothing once a cut is made, so the report is a beginning of its text. Whether all were
    /// taken.
    fn take(&mut self, bytes: &[u8], take: usize) -> bool {
        if self.cut {
            return false;
        }
        self.put(bytes.get(..take).unwrap_or_default());
        self.cut = take < bytes.len();
        !self.cut
    }

    /// The bytes of the text the report still has room for, its marks kept free.
    fn room(&self) -> usize {
        PANIC_REPORT_BYTES
            .saturating_sub(PANIC_REPORT_CUT.len())
            .saturating_sub(PANIC_REPORT_END.len())
            .saturating_sub(self.len)
    }

    /// Append `bytes`, which the room kept free for them; bytes past the buffer are dropped
    /// whole rather than panic inside a panic's handler. The place is taken as `bytes`' own
    /// length past the end, so the copy's length check is one the compiler sees hold, and no
    /// panic of a length mismatch, whose message formats its lengths, is linked for the report.
    /// Out of line: every writer of the report and its close end in it.
    #[inline(never)]
    fn put(&mut self, bytes: &[u8]) {
        let place = self
            .bytes
            .get_mut(self.len..)
            .and_then(|rest| rest.get_mut(..bytes.len()));
        if let Some(at) = place {
            at.copy_from_slice(bytes);
            self.len = self.len.saturating_add(bytes.len());
        }
    }

    /// The report's line, its end included and its NUL not: what is written to a stream.
    pub(crate) fn line(&self) -> &[u8] {
        self.bytes
            .get(..self.len.saturating_sub(1))
            .unwrap_or_default()
    }

    /// The report's line as a C string, for a call that reads one. A NUL inside the message ends
    /// the string there.
    #[cfg(any(windows, test))]
    pub(crate) fn c_line(&self) -> &core::ffi::CStr {
        let written = self.bytes.get(..self.len).unwrap_or_default();
        core::ffi::CStr::from_bytes_until_nul(written).unwrap_or(c"")
    }
}

#[cfg(feature = "panic-report-formatted")]
impl core::fmt::Write for PanicReport {
    fn write_str(&mut self, text: &str) -> core::fmt::Result {
        if self.text(text) {
            Ok(())
        } else {
            Err(core::fmt::Error)
        }
    }
}

/// Where a panic's report stands: none begun, one being written, or one written. The latch of
/// the library this crate is linked into: two libraries of a process each have their own.
#[cfg(any(debug_assertions, feature = "panic-report-formatted"))]
static PANIC_REPORTED: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);

/// End the process for a panic of the C library (`c_library_runtime!`) in a release build: at
/// once, with no report. The panic's information is not read, so in the library linked as one
/// program (fat LTO) no place and no message a panic would hand the handler stays referenced, and
/// none is in the image: not the sources of the library's own crates, and not the paths of the
/// toolchain's prebuilt library, which a stable toolchain cannot map to another name. In line in
/// the handler, so the handler is the abort.
#[cfg(not(any(debug_assertions, feature = "panic-report-formatted")))]
#[inline(always)]
pub fn panicked(_info: &core::panic::PanicInfo<'_>) -> ! {
    abort()
}

/// End the process for a panic of the C library (`c_library_runtime!`) in a debug build, its
/// report written first (`end_reported`). In line in the handler, so the report's body is handed
/// the place alone: the panic's information, which holds its arguments, reaches no call, and no
/// panic of the image keeps the code that would format them. The build that formats a report
/// (`panic-report-formatted`, a release build's too) hands its message on as well.
#[cfg(any(debug_assertions, feature = "panic-report-formatted"))]
#[inline(always)]
pub fn panicked(info: &core::panic::PanicInfo<'_>) -> ! {
    #[cfg(not(feature = "panic-report-formatted"))]
    {
        reported_at(info.location())
    }
    #[cfg(feature = "panic-report-formatted")]
    {
        reported_formatted(info)
    }
}

/// The report of a panic raised at `place` written, then the process ended.
#[cfg(all(debug_assertions, not(feature = "panic-report-formatted")))]
#[cold]
#[inline(never)]
fn reported_at(place: Option<&core::panic::Location<'_>>) -> ! {
    end_reported(|| PanicReport::of(place))
}

/// The report of a panic written with its message after its place, then the process ended.
#[cfg(feature = "panic-report-formatted")]
#[cold]
#[inline(never)]
fn reported_formatted(info: &core::panic::PanicInfo<'_>) -> ! {
    end_reported(|| PanicReport::formatted(info.location(), &info.message()))
}

/// End the process for a panic, the report `report` makes written first: to the process's
/// standard error, and on Windows to a debugger as well (`OutputDebugStringA`), where a program
/// without a console still shows it. The report is made on the stack. A panic raised while a
/// report is written, on another thread or by the report's own formatting, writes none: it waits a
/// bounded while for the first to be written, then ends the process.
#[cfg(any(debug_assertions, feature = "panic-report-formatted"))]
#[inline(always)]
fn end_reported(report: impl FnOnce() -> PanicReport) -> ! {
    use core::sync::atomic::Ordering;

    const IDLE: u8 = 0;
    const WRITING: u8 = 1;
    const WRITTEN: u8 = 2;
    // A report is one write of at most `PANIC_REPORT_BYTES`; a wait past this many turns is for
    // a report that will not be written, its writer the waiter itself.
    const WAIT_TURNS: u32 = 1 << 24;

    if PANIC_REPORTED
        .compare_exchange(IDLE, WRITING, Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
    {
        let report = report();
        to_stderr(report.line());
        #[cfg(windows)]
        to_debugger(report.c_line());
        PANIC_REPORTED.store(WRITTEN, Ordering::Release);
    } else {
        let mut turns = 0;
        while PANIC_REPORTED.load(Ordering::Acquire) == WRITING && turns < WAIT_TURNS {
            core::hint::spin_loop();
            turns = turns.saturating_add(1);
        }
    }
    abort()
}

/// Write `bytes` to the process's standard error, as far as it takes them.
#[cfg(all(unix, any(debug_assertions, feature = "panic-report-formatted")))]
fn to_stderr(mut bytes: &[u8]) {
    while !bytes.is_empty() {
        // SAFETY: `bytes` is readable for its length.
        let wrote = unsafe { libc::write(libc::STDERR_FILENO, bytes.as_ptr().cast(), bytes.len()) };
        match usize::try_from(wrote) {
            Ok(wrote) if wrote > 0 => bytes = bytes.get(wrote..).unwrap_or_default(),
            _ => return,
        }
    }
}

/// Write `bytes` to the process's standard error, where it has one: a program without a console
/// has none, and is told through the debugger alone.
#[cfg(all(windows, any(debug_assertions, feature = "panic-report-formatted")))]
fn to_stderr(bytes: &[u8]) {
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::Storage::FileSystem::WriteFile;
    use windows_sys::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE};

    let Ok(len) = u32::try_from(bytes.len()) else {
        return;
    };
    // SAFETY: the handle is the process's own, checked before it is written; `bytes` is readable
    // for `len` bytes and `written` is a word of this frame.
    unsafe {
        let stderr = GetStdHandle(STD_ERROR_HANDLE);
        if stderr.is_null() || stderr == INVALID_HANDLE_VALUE {
            return;
        }
        let mut written = 0u32;
        WriteFile(
            stderr,
            bytes.as_ptr(),
            len,
            &mut written,
            core::ptr::null_mut(),
        );
    }
}

/// Hand `line` to a debugger of the process, which shows it whether or not the program has a
/// console; nothing where none is attached.
#[cfg(all(windows, any(debug_assertions, feature = "panic-report-formatted")))]
fn to_debugger(line: &core::ffi::CStr) {
    // SAFETY: `line` is a C string, read until its NUL.
    unsafe {
        windows_sys::Win32::System::Diagnostics::Debug::OutputDebugStringA(line.as_ptr().cast())
    }
}

// The C runtime of an MSVC target for a library without `std`, loaded in the build that does not
// unwind, which is the build whose last crate expands `c_library_runtime!` below: loading it here
// links it into that library through this crate, and a build with `std` (every test and Rust
// program that links this rlib, which unwind, and a host library with `std`, `host-std`) never
// loads it beside `std`'s own C runtime.
#[cfg(all(
    windows,
    target_env = "msvc",
    panic = "abort",
    not(feature = "host-std")
))]
extern crate wz_msvc_runtime;

/// Whether a notice of the loader's (`DllMain`) says the library is unloaded while its process goes
/// on: a detach of the process (reason 0) with nothing reserved, the last `FreeLibrary` of it. A
/// detach with something reserved is the process's end, whose other threads were ended wherever they
/// were, a lock of the heap's held by one of them perhaps: the system takes everything back then,
/// and the library touches nothing.
pub fn is_unload(reason: u32, reserved: *mut core::ffi::c_void) -> bool {
    const DLL_PROCESS_DETACH: u32 = 0;
    reason == DLL_PROCESS_DETACH && reserved.is_null()
}

/// What a library that keeps nothing past its calls gives back as it is unloaded
/// ([`c_library_runtime!`]).
///
/// # Safety
/// As any `at_unload` is called: the library is being unloaded. This one asks nothing of it.
pub unsafe fn keeps_nothing() {}

/// The items a program without `std` needs from its last Rust crate: the global allocator over the
/// host's heap (the one `z_malloc` hands a program on a POSIX host, the process heap on Windows),
/// a panic handler that aborts the process, as a failed assertion in zenoh-pico does, after writing
/// the panic's report in a debug build (`panicked`), and on a POSIX
/// host the personality routine the toolchain's prebuilt `core` names in its unwind tables, which
/// nothing calls because nothing unwinds, and on Linux with the GNU C
/// library the unwinder's `_Unwind_Resume` its cleanup paths name, for the same reason. Expanded
/// once in a library, by its last crate in a build that does not unwind (`wz-capi-pico-lib` through
/// `wz-capi-pico`'s macro of this name, `wz-capi-pico-ext` by this one), never in an rlib, so
/// a Rust program or test that links this crate keeps `std`'s own. The C runtime an MSVC
/// target links in Visual Studio's place (`wz-msvc-runtime`) is not named here: this crate loads it
/// in the build that expands this macro (`wz_msvc_runtime` above), so the library's last crate needs
/// no dependency of its own on it, and a build with `std` takes the C runtime from `std`.
///
/// Two libraries of one process that each expand it (the pico library's core and its additional
/// library) each have their own allocator static and their own handler; both statics are over the
/// host's one heap, and a block is still released by the library that took it, with the layout it
/// was taken with.
///
/// Defined beside the heap it names, and named through `$crate`, so the library's last crate
/// depends on this crate through whichever crate hands it the macro.
///
/// On Windows it is also the library's `DllMain`, which the entry of either C runtime calls:
/// `at_unload` names what the library gives back as a program unloads it (`FreeLibrary`), run
/// under the loader's lock, so it waits for nothing. A library that names none keeps nothing.
#[macro_export]
macro_rules! c_library_runtime {
    () => {
        $crate::c_library_runtime!(at_unload = $crate::keeps_nothing);
    };
    (at_unload = $at_unload:path) => {
        #[global_allocator]
        static HEAP: $crate::Heap = $crate::Heap;

        #[panic_handler]
        fn panic(info: &::core::panic::PanicInfo<'_>) -> ! {
            $crate::panicked(info)
        }

        // The personality routine, by the assembler on Linux: a `#[no_mangle]` item of a `cdylib`
        // is exported whatever its visibility, and this name is none of the C ABI's. Hidden, it
        // answers every object of the link (the prebuilt crates' tables name it from their own)
        // and stands in no table of the library's exports.
        // Named only by the assembly below, a use the dead-code pass need not see.
        #[cfg(target_os = "linux")]
        #[allow(dead_code)]
        extern "C" fn personality_unreached() -> ! {
            $crate::abort()
        }

        #[cfg(target_os = "linux")]
        ::core::arch::global_asm!(
            ".globl rust_eh_personality",
            ".hidden rust_eh_personality",
            ".set rust_eh_personality, {}",
            sym personality_unreached
        );

        #[cfg(all(unix, not(target_os = "linux")))]
        #[no_mangle]
        extern "C" fn rust_eh_personality() -> ! {
            $crate::abort()
        }

        // The prebuilt `core`'s and `alloc`'s cleanup paths call the unwinder's resume, which
        // left undefined makes every program of the library map `libgcc_s` for that one name
        // (docs/size/win-budget/rss.md, R4). No cleanup path is entered: an unwind reaches one only
        // through a personality routine, and the one above aborts. The name is local to the
        // library's object, so it is not exported and never stands for the unwinder of a program
        // that links the static form.
        // Named only by the assembly below, a use the dead-code pass need not see.
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        #[allow(dead_code)]
        extern "C" fn unwind_resume_unreached() -> ! {
            $crate::abort()
        }

        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        ::core::arch::global_asm!(".set _Unwind_Resume, {}", sym unwind_resume_unreached);

        // The notices of the loader (`DllMain`), by the assembler, so the library exports none of
        // it. x64 hands the reason and what the loader reserves on in the C convention's first two
        // registers; x86 pushes them again for it, and pops the notice's three words.
        // Named only by the assembly below, a use the dead-code pass need not see.
        #[cfg(all(windows, target_env = "msvc", any(target_arch = "x86", target_arch = "x86_64")))]
        #[allow(dead_code)]
        extern "C" fn told_by_the_loader(reason: u32, reserved: *mut ::core::ffi::c_void) -> i32 {
            if $crate::is_unload(reason, reserved) {
                // SAFETY: the loader tells the unload as nothing runs the library's code but this
                // call, and nothing runs it after.
                unsafe { $at_unload() };
            }
            1
        }

        #[cfg(all(windows, target_env = "msvc", target_arch = "x86_64"))]
        ::core::arch::global_asm!(
            ".text",
            ".globl DllMain",
            ".p2align 4",
            "DllMain:",
            "mov ecx, edx",
            "mov rdx, r8",
            "jmp {}",
            sym told_by_the_loader
        );

        #[cfg(all(windows, target_env = "msvc", target_arch = "x86"))]
        ::core::arch::global_asm!(
            ".text",
            ".globl _DllMain@12",
            ".p2align 4",
            "_DllMain@12:",
            "push dword ptr [esp + 12]",
            "push dword ptr [esp + 12]",
            "call {}",
            "add esp, 8",
            "ret 12",
            sym told_by_the_loader
        );
    };
}

#[cfg(test)]
mod loader_tests {
    /// The one notice a library gives back on is its unload while the process goes on. Turned red
    /// by giving back at the process's end, or at a thread's start or end.
    #[test]
    fn a_library_gives_back_as_it_is_unloaded_and_not_as_its_process_ends() {
        let mut some = 0u8;
        let reserved = core::ptr::from_mut(&mut some).cast();
        assert!(super::is_unload(0, core::ptr::null_mut()));
        assert!(!super::is_unload(0, reserved), "the process ends");
        for reason in 1..4 {
            assert!(!super::is_unload(reason, core::ptr::null_mut()), "{reason}");
        }
    }
}

// The host's allocator, held to the layouts a library asks for: on a POSIX host the C library's
// heap, on Windows the process heap.
#[cfg(test)]
mod tests {
    use core::alloc::{GlobalAlloc, Layout};

    #[cfg(unix)]
    use super::c_heap::CHeap as Heap;
    #[cfg(windows)]
    use super::process_heap::ProcessHeap as Heap;

    /// The layouts a library asks for: below, at and above the heap's own alignment (eight or
    /// sixteen), far above it (a page), and blocks smaller than their alignment.
    fn layouts() -> impl Iterator<Item = Layout> {
        [1usize, 2, 8, 16, 32, 64, 4096]
            .into_iter()
            .flat_map(|align| {
                [1usize, 7, 16, 100, 5000]
                    .into_iter()
                    .map(move |size| Layout::from_size_align(size, align).expect("a layout"))
            })
    }

    /// Every block is at least its alignment and holds its size, and is released by the call that
    /// matches the one that took it (a mismatch is a crash or a corrupted heap under the heap's own
    /// checks).
    #[test]
    fn every_block_has_its_alignment_and_holds_its_size() {
        let mut taken = 0;
        for layout in layouts() {
            // SAFETY: a layout of a non-zero size; the block is written within it and released
            // with the same layout.
            unsafe {
                let block = Heap.alloc(layout);
                assert!(!block.is_null(), "{layout:?}");
                assert_eq!(block as usize % layout.align(), 0, "{layout:?}");
                core::ptr::write_bytes(block, 0xa5, layout.size());
                assert_eq!(*block.add(layout.size() - 1), 0xa5);
                Heap.dealloc(block, layout);
            }
            taken += 1;
        }
        assert_eq!(taken, 35, "ANTI-VACUITY: every layout was taken");
    }

    #[test]
    fn a_zeroed_block_is_zero_at_every_alignment() {
        for layout in layouts() {
            // SAFETY: as above.
            unsafe {
                let block = Heap.alloc_zeroed(layout);
                assert!(!block.is_null(), "{layout:?}");
                assert_eq!(block as usize % layout.align(), 0, "{layout:?}");
                let bytes = core::slice::from_raw_parts(block, layout.size());
                assert!(bytes.iter().all(|&b| b == 0), "{layout:?}");
                Heap.dealloc(block, layout);
            }
        }
    }

    /// A block grown or shrunk keeps what it held up to the smaller size and its alignment, on the
    /// heap's own resize and on the aligned path that copies.
    #[test]
    fn a_resized_block_keeps_its_bytes_and_its_alignment() {
        for layout in layouts() {
            for new_size in [1usize, layout.size() * 3 + 1] {
                // SAFETY: as above; the resized block is released with its new layout.
                unsafe {
                    let block = Heap.alloc(layout);
                    assert!(!block.is_null());
                    for i in 0..layout.size() {
                        *block.add(i) = i as u8;
                    }
                    let grown = Heap.realloc(block, layout, new_size);
                    assert!(!grown.is_null(), "{layout:?} to {new_size}");
                    assert_eq!(
                        grown as usize % layout.align(),
                        0,
                        "{layout:?} to {new_size}"
                    );
                    for i in 0..layout.size().min(new_size) {
                        assert_eq!(*grown.add(i), i as u8, "{layout:?} to {new_size} at {i}");
                    }
                    Heap.dealloc(
                        grown,
                        Layout::from_size_align(new_size, layout.align()).expect("a layout"),
                    );
                }
            }
        }
    }

    /// A resize that crosses the line between the heap's own block and an aligned one, either way
    /// (a block smaller than its alignment grown past it, a block of an alignment past the heap's
    /// shrunk under it), keeps its bytes and its alignment and is released by the layout it ends
    /// with. Turned red by a resize that hands the heap's own resize a block it did not take, or
    /// keeps the alignment of only one side.
    #[test]
    fn a_resize_across_the_heaps_own_alignment_keeps_its_bytes() {
        for (size, align, new_size) in [(4usize, 8usize, 64usize), (64, 32, 16), (8, 4096, 9000)] {
            let layout = Layout::from_size_align(size, align).expect("a layout");
            // SAFETY: a layout of a non-zero size; each block is written within its layout and
            // released once with the layout it has then.
            unsafe {
                let block = Heap.alloc(layout);
                assert!(!block.is_null(), "{layout:?}");
                for i in 0..size {
                    *block.add(i) = (i as u8) ^ 0x5a;
                }
                let resized = Heap.realloc(block, layout, new_size);
                assert!(!resized.is_null(), "{layout:?} to {new_size}");
                assert_eq!(resized as usize % align, 0, "{layout:?} to {new_size}");
                for i in 0..size.min(new_size) {
                    assert_eq!(*resized.add(i), (i as u8) ^ 0x5a, "{layout:?} at {i}");
                }
                Heap.dealloc(
                    resized,
                    Layout::from_size_align(new_size, align).expect("a layout"),
                );
            }
        }
    }

    /// Many blocks held at once, of an alignment past the heap's own, each released from where it
    /// was taken: a block released from its aligned address rather than the heap's own would
    /// corrupt the heap, which the process's next calls into it report.
    #[test]
    fn over_aligned_blocks_held_together_are_each_released_whole() {
        let layout = Layout::from_size_align(24, 64).expect("a layout");
        let mut blocks = [core::ptr::null_mut::<u8>(); 64];
        // SAFETY: each block is written within its layout and released once with it.
        unsafe {
            for (i, slot) in blocks.iter_mut().enumerate() {
                let block = Heap.alloc(layout);
                assert!(!block.is_null());
                assert_eq!(block as usize % 64, 0);
                core::ptr::write_bytes(block, i as u8, layout.size());
                *slot = block;
            }
            for (i, &block) in blocks.iter().enumerate() {
                let bytes = core::slice::from_raw_parts(block, layout.size());
                assert!(
                    bytes.iter().all(|&b| b == i as u8),
                    "block {i} was written over"
                );
            }
            for &block in &blocks {
                Heap.dealloc(block, layout);
            }
        }
    }
}

// A panic's report, written into its buffer on the stack.
#[cfg(test)]
mod panic_report_tests {
    use core::panic::Location;

    use super::{PanicReport, PANIC_REPORT_BYTES};

    /// The place a panic raised in the caller has, as `core::panic::PanicInfo::location` gives it.
    #[track_caller]
    fn here() -> &'static Location<'static> {
        Location::caller()
    }

    /// `count` copies of `piece` as one text, written whole into a buffer of `N` bytes.
    fn repeated<const N: usize>(piece: &str, count: usize) -> ([u8; N], usize) {
        let mut text = [0u8; N];
        let mut len = 0;
        for _ in 0..count {
            text[len..len + piece.len()].copy_from_slice(piece.as_bytes());
            len += piece.len();
        }
        (text, len)
    }

    /// A report written as far as its buffer holds `message` after the line of no place.
    fn with_text(message: &str) -> PanicReport {
        let mut report = PanicReport::at(None);
        report.text(":\n");
        report.text(message);
        report.ended()
    }

    /// The report of a panic is the place it was raised, its file, line and column each whole,
    /// then a line's end, and as a C string the same line: `std`'s first line without the colon
    /// that leads to a message, since none is read. Turned red by a report that drops or reorders
    /// the place's parts, writes a number short or in the wrong base, writes anything after the
    /// place, or ends without its line end.
    #[test]
    fn a_report_carries_the_file_line_and_column() {
        let place = here();
        let report = PanicReport::of(Some(place));
        let expected = format!(
            "panicked at {}:{}:{}\n",
            place.file(),
            place.line(),
            place.column()
        );
        assert_eq!(
            core::str::from_utf8(report.line()).expect("the report is UTF-8"),
            expected
        );
        assert_eq!(
            report.c_line().to_bytes(),
            report.line(),
            "the C string is the line"
        );
    }

    /// A panic whose place is not given is reported as a panic and nothing more. Turned red by a
    /// report that writes a place it was not given or drops the line's end.
    #[test]
    fn a_report_without_a_place_says_only_that_it_panicked() {
        let report = PanicReport::of(None);
        assert_eq!(report.line(), b"panicked\n");
        assert_eq!(report.c_line().to_bytes(), b"panicked\n");
    }

    /// The digit writer writes every number of a place whole, the smallest, each change of
    /// length and the largest. Turned red by a number written without its last or first digit,
    /// or reversed.
    #[test]
    fn a_number_is_written_whole_in_decimal() {
        let mut report = PanicReport::at(None);
        report.text(":\n");
        for value in [0, 9, 10, 99, 100, 4_000_000_000, u32::MAX] {
            report.number(value);
            report.text(" ");
        }
        let report = report.ended();
        assert_eq!(
            report.line(),
            b"panicked:\n0 9 10 99 100 4000000000 4294967295 \n"
        );
    }

    /// A message longer than the buffer is cut where the buffer ends, and the cut is marked before
    /// the line's end and the NUL, which still fit: the report fills its buffer exactly. Turned red
    /// by a report that runs past its buffer, keeps less than it holds, or loses the mark or the
    /// end.
    #[test]
    fn a_report_past_its_buffer_is_cut_and_marked() {
        let (text, len) = repeated::<{ PANIC_REPORT_BYTES * 2 }>("x", PANIC_REPORT_BYTES * 2);
        let message = core::str::from_utf8(&text[..len]).expect("ASCII");
        let report = with_text(message);
        let line = report.line();
        assert_eq!(
            line.len(),
            PANIC_REPORT_BYTES - 1,
            "the buffer, its NUL aside"
        );
        let text = line
            .strip_prefix(b"panicked:\n")
            .expect("the place's line first");
        let (text, end) = text.split_at(text.len() - 4);
        assert!(
            text.iter().all(|&b| b == b'x'),
            "the message as far as it fits"
        );
        assert_eq!(end, b"...\n", "the mark of the cut, then the line's end");
        assert_eq!(report.c_line().to_bytes(), line);
    }

    /// A cut that falls inside a character is made at that character's start, so the report is
    /// text a reader of UTF-8 takes whole. The message is of two-byte characters and the room for
    /// it is odd, so the buffer's end falls inside one. Turned red by a cut made at the byte.
    #[test]
    fn a_report_is_cut_at_a_characters_start() {
        let (text, len) = repeated::<{ PANIC_REPORT_BYTES * 2 }>("\u{e9}", PANIC_REPORT_BYTES);
        let message = core::str::from_utf8(&text[..len]).expect("UTF-8");
        let report = with_text(message);
        let line = core::str::from_utf8(report.line()).expect("the report is UTF-8");
        let text = line
            .strip_prefix("panicked:\n")
            .and_then(|text| text.strip_suffix("...\n"))
            .expect("the place's line, then marked as cut");
        assert!(text.chars().all(|c| c == '\u{e9}'));
        let room = PANIC_REPORT_BYTES - 5 - "panicked:\n".len();
        assert_eq!(room % 2, 1, "the buffer's end falls inside a character");
        assert_eq!(text.len(), room / 2 * 2, "every whole character that fits");
    }

    /// The build that formats a report (`panic-report-formatted`) writes a message's arguments
    /// out, after the same place. Turned red by a formatted report that drops the arguments, the
    /// place or the message's literal parts.
    #[cfg(feature = "panic-report-formatted")]
    #[test]
    fn the_formatted_build_writes_the_messages_arguments() {
        let place = here();
        let face = 7u32;
        let link = "tcp/192.0.2.1:7447";
        let report = PanicReport::formatted(
            Some(place),
            &format_args!("a send on face {face} found its link {link} held"),
        );
        let expected = format!(
            "panicked at {}:{}:{}:\na send on face 7 found its link tcp/192.0.2.1:7447 held\n",
            place.file(),
            place.line(),
            place.column()
        );
        assert_eq!(report.line(), expected.as_bytes());
    }

    /// The formatted build cuts a message past its buffer as the literal one does: the arguments
    /// as far as they fit, cut and marked. Turned red by a formatted report that runs past its
    /// buffer or loses the mark.
    #[cfg(feature = "panic-report-formatted")]
    #[test]
    fn the_formatted_build_cuts_and_marks_a_message_past_its_buffer() {
        let (text, len) = repeated::<{ PANIC_REPORT_BYTES * 2 }>("x", PANIC_REPORT_BYTES * 2);
        let long = core::str::from_utf8(&text[..len]).expect("ASCII");
        let report = PanicReport::formatted(None, &format_args!("{long}"));
        let line = report.line();
        assert_eq!(line.len(), PANIC_REPORT_BYTES - 1);
        assert!(line.ends_with(b"x...\n"));
    }
}
