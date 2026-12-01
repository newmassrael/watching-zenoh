// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the library links in `std`'s place on a host (`os-host`): the global allocator, the C
//! library the platform exports forward to, and the abort a panic ends in. The allocator and the
//! panic handler are defined by the C library's artifact (`c_library_runtime!`), not by this rlib.
//!
//! On a POSIX host the heap is the process's own `malloc`, the one zenoh-pico allocates from and
//! the one `z_malloc` hands a program (`os::malloc`), so the library adds no allocator of its own
//! to the process. A block whose alignment `malloc` does not promise is taken with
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
//! On either host the heap holds what the library reserves before a session's traffic: its process
//! pools and each session's arena, taken by the open. The host layer under the engine takes none of
//! it after the open: a lock and a condition variable are a word of their owner's, a thread the
//! library starts lies in a record of `wz-host-sync`'s static pool, a program's task is started
//! from the spawning frame, and a wait over several sockets names them from the waiting stack
//! (docs/c-abi-no-heap-pools.md, section 7).
//!
//! A panic ends the process, as a failed assertion in zenoh-pico does: a library without `std`
//! does not unwind (docs/c-abi-engine-and-memory.md, section 3), and what is left to panic is a
//! defect, since memory and the wire are refused by code. So the personality routine the
//! toolchain's prebuilt `core` names on a POSIX host is answered here too, and it aborts.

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

// The C library the library calls (its heap, threads, clocks and sockets), named for the linker.
// A program with `std` has it named through `std`; the `libc` crate names none on a host outside
// `std`'s own build (on GNU/Linux only as `std`'s dependency, on any host not with its `std`
// feature, which this graph turns on). Unnamed, the library carries no DT_NEEDED for it and each
// of its calls is an unversioned reference, which the loader binds to the OLDEST version of the
// symbol: glibc's 2.2.5 compatibility `pthread_cond_*`, whose condition variable is another
// object, so `z_condvar_init` failed and a timed wait returned at once (measured on the first
// build). Named here, the link records the C library and the default version of every symbol.
// `pthread` is its own library before glibc 2.34; the linker drops a library nothing needs.
#[cfg(all(feature = "os-host", target_os = "linux", target_env = "gnu"))]
#[link(name = "pthread")]
#[link(name = "c")]
extern "C" {}
// Every other POSIX host keeps its threads in its C library.
#[cfg(all(
    feature = "os-host",
    unix,
    not(all(target_os = "linux", target_env = "gnu"))
))]
#[link(name = "c")]
extern "C" {}
// Windows names no library of Visual Studio. What the compiler's own code calls of the C runtime on
// an MSVC target (`memcpy` and its kin, the stack probe, a 32-bit build's 64-bit division, the
// DLL's entry, `_fltused`, the frame handler the prebuilt `core` names) is defined by the C
// library's artifact (`wz-msvc-runtime`, linked by `wz-capi-pico-lib`); the C runtime's heap that
// `z_malloc` hands a program is imported from the system's runtime DLL by name
// (`src/os/windows.rs`); and every system call of this crate and its dependencies names its DLL
// itself (`windows-sys`'s `raw-dylib` imports). So the library links without Visual Studio, and
// its DLL imports no C runtime DLL of Visual Studio's (`VCRUNTIME140.dll`) for a program's machine
// to carry.

// The heap a library without `std` allocates from, the global allocator of the C library's
// artifact (`c_library_runtime!`).
#[cfg(all(feature = "os-host", unix))]
pub use c_heap::CHeap as Heap;
#[cfg(all(feature = "os-host", windows))]
pub use process_heap::ProcessHeap as Heap;

/// Ends the process: where a panic of the C library ends (`c_library_runtime!`), and the
/// personality routine's answer if it were ever reached, since nothing unwinds. The prebuilt
/// `core`'s unwind tables name that routine on a POSIX host; an MSVC build's name the C runtime's
/// `__CxxFrameHandler3` instead.
#[cfg(all(feature = "os-host", unix))]
pub fn abort() -> ! {
    // SAFETY: ends the process; nothing returns.
    unsafe { libc::abort() }
}

/// Ends the process as the C runtime's `abort` does on Windows with no handler to call:
/// `__fastfail(FAST_FAIL_FATAL_APP_EXIT)`, which the system ends the process on at once, with the
/// code a crash report names, and which nothing in the process can intercept.
#[cfg(all(feature = "os-host", windows))]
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

// The C runtime of an MSVC target for the library without `std`, loaded in the build that does not
// unwind, which is the build whose last crate expands `c_library_runtime!` below: loading it here
// links it into that library through this crate, and a build with `std` (every test and Rust
// program of this rlib, which unwind) never loads it beside `std`'s own C runtime.
#[cfg(all(windows, target_env = "msvc", panic = "abort", feature = "os-host"))]
extern crate wz_msvc_runtime;

/// The items a program without `std` needs from its last Rust crate: the global allocator over the
/// host's heap (the one `z_malloc` hands a program on a POSIX host, the process heap on Windows),
/// a panic handler that aborts the process, as a failed assertion in zenoh-pico does, and on a POSIX
/// host the personality routine the toolchain's prebuilt `core` names in its unwind tables, which
/// nothing calls because nothing unwinds, and on Linux with the GNU C
/// library the unwinder's `_Unwind_Resume` its cleanup paths name, for the same reason. Expanded
/// once, by the C library's artifact `wz-capi-pico-lib` in a build that does not unwind, never in this rlib, so
/// a Rust program or test that links this crate keeps `std`'s own. The C runtime an MSVC
/// target links in Visual Studio's place (`wz-msvc-runtime`) is not named here: this crate loads it
/// in the build that expands this macro (`wz_msvc_runtime` above), so the library's last crate needs
/// no dependency of its own on it, and a build with `std` takes the C runtime from `std`.
///
/// Empty in a build without `os-host`: the tokio engine's library links `std`, which defines every
/// one of these (a second panic handler or C runtime beside its own is refused at the link), and a
/// Zephyr image's C seams and board define them.
///
/// Defined beside the heap it names: the allocator's entry points the compiler makes from the
/// `#[global_allocator]` static are code of this file, so what each allocation site keeps of them
/// is the host's heap's, not the C ABI's.
#[cfg(feature = "os-host")]
#[macro_export]
macro_rules! c_library_runtime {
    () => {
        #[global_allocator]
        static HEAP: $crate::c_runtime::Heap = $crate::c_runtime::Heap;

        #[panic_handler]
        fn panic(_: &::core::panic::PanicInfo<'_>) -> ! {
            $crate::c_runtime::abort()
        }

        #[cfg(unix)]
        #[no_mangle]
        extern "C" fn rust_eh_personality() -> ! {
            $crate::c_runtime::abort()
        }

        // The prebuilt `core`'s and `alloc`'s cleanup paths call the unwinder's resume, which
        // left undefined makes every program of the library map `libgcc_s` for that one name
        // (docs/win-budget/rss.md, R4). No cleanup path is entered: an unwind reaches one only
        // through a personality routine, and the one above aborts. The name is local to the
        // library's object, so it is not exported and never stands for the unwinder of a program
        // that links the static form.
        // Named only by the assembly below, a use the dead-code pass need not see.
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        #[allow(dead_code)]
        extern "C" fn unwind_resume_unreached() -> ! {
            $crate::c_runtime::abort()
        }

        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        ::core::arch::global_asm!(".set _Unwind_Resume, {}", sym unwind_resume_unreached);
    };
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
