// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The system's fresh pages: a block mapped for its caller alone, every byte of it zero as the
//! system hands it, and resident a page at a time as each is first written. An anonymous private
//! `mmap` on a POSIX host, `VirtualAlloc` reserved and committed on Windows (the whole block
//! charged to the commit limit at once, the working set grown by the pages touched); given back
//! with `munmap` and `VirtualFree`, which return its pages to the system at once.
//! [`resident_bytes`] reads how much of a block is resident, on Linux, Android and Windows.
//!
//! What a block whose untouched bytes must read zero is reserved from: the allocator's zeroed
//! block is written whole when the allocator hands it from memory given back to it before (glibc's
//! `calloc` of a heap chunk, which its rising mapping threshold makes of a block it mapped fresh
//! the first time), so a block only partly used would be written, and resident, whole.

use core::ptr::NonNull;

use crate::sys;

/// The alignment a block starts on at least: 4 KiB, the smallest page of every host this crate is
/// built for. A POSIX mapping starts on a page and a Windows one on the allocation granularity
/// (64 KiB).
pub const ALIGN: usize = 4096;

/// A block of `bytes` bytes of fresh pages, aligned to [`ALIGN`], every byte zero and no page
/// resident until it is written; `None` for no bytes, or when the system has none to map.
pub fn reserve(bytes: usize) -> Option<NonNull<u8>> {
    // No bytes are refused by the system's own call on every host, so they are not asked about
    // here again: POSIX's `mmap` fails with `EINVAL` for a length of zero (since its 2008 issue),
    // and `VirtualAlloc` fails for a size of zero.
    sys::map_pages(bytes)
}

/// The bytes at the end of a block [`reserve_kept`] gives that are the host's: the note it finds
/// the block by as it gives it back. None where the system gives a process's pages back itself.
#[cfg(windows)]
pub const KEPT_NOTE: usize = crate::host::KEPT_NOTE;
/// The bytes at the end of a block [`reserve_kept`] gives that are the host's: none here, where
/// the system gives a process's pages back as it ends.
#[cfg(not(windows))]
pub const KEPT_NOTE: usize = 0;

/// [`reserve`] of a block kept for the process's life, but for its last [`KEPT_NOTE`] bytes, the
/// host's. On Windows it is given back as the image that reserved it is unloaded
/// (`image::let_go_of_kept_pages`): a program may load a library as often as it likes, and
/// what the library keeps is not kept past it. `bytes` is a multiple of a word and holds the note;
/// `None` too where it is not.
#[inline]
pub fn reserve_kept(bytes: usize) -> Option<NonNull<u8>> {
    #[cfg(windows)]
    {
        if bytes < KEPT_NOTE || !bytes.is_multiple_of(align_of::<usize>()) {
            return None;
        }
        let base = reserve(bytes)?;
        // SAFETY: the block reserved above, whose end is the note's; the caller of a kept block
        // has no call that gives it back.
        unsafe { crate::host::image::keep(base, bytes) };
        Some(base)
    }
    #[cfg(not(windows))]
    reserve(bytes)
}

/// The addresses of a block of `bytes` bytes, aligned to [`ALIGN`], none of its pages committed:
/// each part of it is memory once [`commit`] answers for it, every byte zero. `None` as
/// [`reserve`] answers it. Given back whole by [`release`], whatever was committed.
///
/// On Windows the block takes nothing of the system's commit limit until it is committed. A POSIX
/// host has no such charge of a private mapping to put off: the block is mapped as [`reserve`]
/// maps it, and [`commit`] has nothing to ask.
pub fn reserve_addresses(bytes: usize) -> Option<NonNull<u8>> {
    sys::map_addresses(bytes)
}

/// Commit the pages the `bytes` at `at` lie in, of a block [`reserve_addresses`] gave: `true`,
/// and they are memory from here on, zero where nothing was written; `false`, with nothing
/// changed, when the system has none to give. Pages committed before stay as they are.
///
/// # Safety
/// The bytes lie in a block [`reserve_addresses`] gave, not given back.
pub unsafe fn commit(at: NonNull<u8>, bytes: usize) -> bool {
    // SAFETY: the caller's contract.
    unsafe { sys::commit_pages(at, bytes) }
}

/// The bytes of the host's page: what a block is made resident by, one at a time.
pub fn page_bytes() -> usize {
    sys::page_bytes()
}

/// The bytes of the block of `bytes` at `base` that are resident now, in whole pages, as the
/// system states it: `mincore` on Linux and Android, the working set (`QueryWorkingSetEx`) on
/// Windows. A page of a block [`reserve`] gave is resident once it is written, so this is what
/// the block's owner wrote of it. `None` where the system does not say, on another host, or
/// when `base` is not the start of a page of a mapping of this process.
pub fn resident_bytes(base: NonNull<u8>, bytes: usize) -> Option<usize> {
    sys::resident_bytes(base, bytes)
}

/// Give back the block at `base`: its pages return to the system, and its bytes are no longer
/// this process's.
///
/// # Safety
/// `base` is what [`reserve`] gave for `bytes`, it is given back once, and nothing uses it
/// after.
pub unsafe fn release(base: NonNull<u8>, bytes: usize) {
    // SAFETY: the caller's contract.
    unsafe { sys::unmap_pages(base, bytes) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A block of a few pages and a byte starts on [`ALIGN`], reads zero in every byte, holds
    /// what is written in it, and is given back. Turned red by a block the system hands not zero
    /// or off a page, or by a release of fewer bytes than were mapped (a later block would then
    /// meet pages written here).
    #[test]
    fn a_block_is_on_a_page_zero_and_written_as_any_memory() {
        let bytes = 3 * ALIGN + 1;
        let base = reserve(bytes).expect("the system has the pages");
        assert_eq!(
            base.as_ptr() as usize % ALIGN,
            0,
            "the block starts on a page"
        );
        // SAFETY: the block is `bytes` bytes at `base`, this test's alone until it is given back.
        let block = unsafe { core::slice::from_raw_parts_mut(base.as_ptr(), bytes) };
        assert!(block.iter().all(|byte| *byte == 0), "the block is zero");
        block.fill(0xa5);
        assert!(
            block.iter().all(|byte| *byte == 0xa5),
            "the block holds what is written"
        );
        // SAFETY: given back once, and `block` is not used after.
        unsafe { release(base, bytes) };
    }

    /// In a build whose pages fault until they are committed, a write to one no one committed ends the
    /// process that makes it, and one to a page committed by any byte of it stands. The lane of that
    /// build runs this first, so a build that lost its switch is red, not green over nothing. Turned
    /// red by a block mapped open, or by a commit of the bytes asked and not of their pages.
    #[cfg(all(unix, wz_commit_faults))]
    #[test]
    fn a_page_no_one_committed_ends_who_writes_it() {
        let page = page_bytes();
        let base = reserve_addresses(4 * page).expect("the system has the addresses");
        let write = |at: usize| {
            // SAFETY: the child writes one byte of the block, or faults, and ends there with no code
            // of the test's run; the parent waits for it alone.
            unsafe {
                let child = libc::fork();
                assert!(child >= 0, "a child");
                if child == 0 {
                    libc::signal(libc::SIGSEGV, libc::SIG_DFL);
                    libc::signal(libc::SIGBUS, libc::SIG_DFL);
                    base.as_ptr().add(at).write_volatile(1);
                    libc::_exit(0);
                }
                let mut ended = 0;
                assert_eq!(libc::waitpid(child, &mut ended, 0), child);
                libc::WIFEXITED(ended) && libc::WEXITSTATUS(ended) == 0
            }
        };
        // SAFETY: two bytes of the block, the last of its second page and the first of its third.
        assert!(unsafe { commit(base.add(2 * page - 1), 2) });
        let written = [0, page, 2 * page, 3 * page].map(write);
        assert_eq!(written, [false, true, true, false]);
        // SAFETY: given back once.
        unsafe { release(base, 4 * page) };
    }

    /// A block kept is zero up to the host's note at its end, and holds what is written there
    /// while a block kept after it is linked. Turned red by a note laid over the owner's bytes.
    #[test]
    fn a_kept_blocks_bytes_are_its_owners_up_to_the_note() {
        let bytes = ALIGN;
        let first = reserve_kept(bytes).expect("the system has the page");
        let owned = bytes - KEPT_NOTE;
        // SAFETY: the bytes before the note are this test's alone, for the process's life.
        let block = unsafe { core::slice::from_raw_parts_mut(first.as_ptr(), owned) };
        assert!(block.iter().all(|byte| *byte == 0), "zero up to the note");
        block.fill(0xa5);
        let second = reserve_kept(bytes).expect("the system has the page");
        assert_ne!(first, second);
        assert!(block.iter().all(|byte| *byte == 0xa5));
    }

    /// A block reserved by its addresses is memory part by part as each is committed: each reads zero
    /// and holds what is written in it, a part committed again keeps what it holds, and the whole
    /// goes back at once. On Windows the part not committed is reserved alone, as the system states
    /// it. Turned red by a commit of other pages than those asked, by one that writes over what they
    /// hold, or by a reservation that commits the block.
    #[test]
    fn a_block_of_addresses_is_memory_where_it_is_committed() {
        const PAGES: usize = 64;
        let bytes = PAGES * ALIGN;
        let base = reserve_addresses(bytes).expect("the system has the addresses");
        assert_eq!(base.as_ptr() as usize % ALIGN, 0);
        let part = |first: usize, pages: usize| {
            // SAFETY: the pages lie in the block, which is this test's alone.
            unsafe {
                let at = base.add(first * ALIGN);
                assert!(commit(at, pages * ALIGN), "the system has the pages");
                core::slice::from_raw_parts_mut(at.as_ptr(), pages * ALIGN)
            }
        };
        let last = part(PAGES - 2, 2);
        assert!(last.iter().all(|byte| *byte == 0));
        last.fill(0xa5);
        #[cfg(windows)]
        {
            use windows_sys::Win32::System::Memory::{
                VirtualQuery, MEMORY_BASIC_INFORMATION, MEM_COMMIT, MEM_RESERVE,
            };
            let state = |page: usize| {
                // SAFETY: the call writes the record it is handed, a live local any bytes of which
                // are one, for an address it does not read.
                unsafe {
                    let mut info: MEMORY_BASIC_INFORMATION = core::mem::zeroed();
                    let at = base.as_ptr().add(page * ALIGN).cast();
                    let told = VirtualQuery(at, &mut info, core::mem::size_of_val(&info)) != 0;
                    assert!(told, "the system states the page");
                    info.State
                }
            };
            assert_eq!(state(0), MEM_RESERVE);
            assert_eq!(state(PAGES - 3), MEM_RESERVE);
            assert_eq!(state(PAGES - 1), MEM_COMMIT, "CONTROL: the part committed");
        }
        let first = part(0, 3);
        assert!(first.iter().all(|byte| *byte == 0));
        assert!(
            part(PAGES - 2, 2).iter().all(|byte| *byte == 0xa5),
            "committed again, the part keeps what it holds"
        );
        // SAFETY: given back once, and nothing reads it after.
        unsafe { release(base, bytes) };
    }

    /// No block is mapped for no bytes, which the system's own call refuses. Turned red by a
    /// system that maps a block of nothing, which `reserve` would then hand out.
    #[test]
    fn no_block_is_reserved_for_no_bytes() {
        assert_eq!(reserve(0), None);
    }

    /// No page of a block is resident before it is written, and a page written is, read through
    /// [`resident_bytes`] on each host that states it: the system makes a fresh page resident at
    /// its first write, on Linux as on Windows, whose reservation commits the block and maps no
    /// page of it. The block is smaller than a huge page, so no page is made resident beside the
    /// one written. The CONTROL is the page written, which is then resident. Turned red by a
    /// reservation that writes its block (the allocator's zeroed block of a reused chunk) or maps
    /// it populated, or by a reading of residency that counts pages not written.
    #[cfg(any(target_os = "linux", target_os = "android", windows))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "residency is the host's page table (`mincore`), which the interpreter has not"
    )]
    fn a_page_of_a_block_is_resident_only_once_written() {
        const PAGES: usize = 64;
        let page = page_bytes();
        let bytes = PAGES * page;
        let base = reserve(bytes).expect("the system has the pages");
        assert_eq!(
            resident_bytes(base, bytes),
            Some(0),
            "a page no one wrote is resident"
        );
        let written = PAGES / 2;
        // SAFETY: a byte inside the block, which is this test's alone.
        unsafe { base.as_ptr().add(written * page).write_volatile(1) };
        assert_eq!(
            resident_bytes(base, bytes),
            Some(page),
            "CONTROL: the written page alone is resident"
        );
        // SAFETY: given back once, and nothing reads it after.
        unsafe { release(base, bytes) };
    }

    /// A reading of more pages than one call of the system reads at once counts every page
    /// written, the last among them. Turned red by a reading that stops after its first batch.
    #[cfg(any(target_os = "linux", target_os = "android", windows))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "residency is the host's page table (`mincore`), which the interpreter has not"
    )]
    fn a_reading_past_one_batch_counts_the_last_page_written() {
        const PAGES: usize = 1000;
        let page = page_bytes();
        let bytes = PAGES * page;
        let base = reserve(bytes).expect("the system has the pages");
        // SAFETY: bytes inside the block, which is this test's alone.
        unsafe {
            base.as_ptr().write_volatile(1);
            base.as_ptr().add((PAGES - 1) * page).write_volatile(1);
        }
        assert_eq!(resident_bytes(base, bytes), Some(2 * page));
        // SAFETY: given back once, and nothing reads it after.
        unsafe { release(base, bytes) };
    }
    /// A block several huge pages long, written at one byte in its middle, is resident by that one
    /// page, whatever the system's transparent huge page setting: the mapping is advised to take
    /// none (`MADV_NOHUGEPAGE`). The CONTROL is the same block written nowhere, which holds no
    /// page. Turned red by a mapping left to the system's setting where it is `always`, whose
    /// write makes a whole huge page resident.
    #[cfg(any(target_os = "linux", target_os = "android"))]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "residency is the host's page table (`mincore`), which the interpreter has not"
    )]
    fn a_block_past_a_huge_page_written_once_holds_one_page() {
        const BYTES: usize = 8 << 20;
        let page = page_bytes();
        let base = reserve(BYTES).expect("the system has the pages");
        assert_eq!(
            resident_bytes(base, BYTES),
            Some(0),
            "CONTROL: nothing written"
        );
        // SAFETY: a byte inside the block, which is this test's alone.
        unsafe { base.as_ptr().add(BYTES / 2).write_volatile(1) };
        assert_eq!(resident_bytes(base, BYTES), Some(page));
        // SAFETY: given back once, and nothing reads it after.
        unsafe { release(base, BYTES) };
    }

    /// The mapping a block lies in is marked to take no huge page (`nh` among its `VmFlags` in
    /// `/proc/self/smaps`), so the reading above holds under any setting and not only under this
    /// host's. Turned red by a mapping made without the advice.
    #[cfg(target_os = "linux")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the interpreter reads no host file, and maps a block unadvised"
    )]
    fn a_blocks_mapping_is_marked_to_take_no_huge_page() {
        const BYTES: usize = 4 << 20;
        let base = reserve(BYTES).expect("the system has the pages");
        let start = base.as_ptr() as usize;
        let smaps = std::fs::read_to_string("/proc/self/smaps").expect("the system lists them");
        let mut inside = false;
        let mut flags = None;
        for line in smaps.lines() {
            if let Some((from, to)) = line
                .split_whitespace()
                .next()
                .and_then(|range| range.split_once('-'))
                .and_then(|(from, to)| {
                    Some((
                        usize::from_str_radix(from, 16).ok()?,
                        usize::from_str_radix(to, 16).ok()?,
                    ))
                })
            {
                inside = from <= start && start < to;
            } else if inside {
                if let Some(rest) = line.strip_prefix("VmFlags:") {
                    flags = Some(rest.split_whitespace().any(|flag| flag == "nh"));
                }
            }
        }
        // SAFETY: given back once, and nothing reads it after.
        unsafe { release(base, BYTES) };
        assert_eq!(flags, Some(true), "the block's mapping says nh");
    }

    /// Where the system maps transparent huge pages `always`, a block several huge pages long
    /// written at one byte is resident by that one page, as the advice keeps it (`map_pages`). The
    /// CONTROL is the same mapping made without the advice, as `map_pages` made it before, written
    /// at the same byte: resident by the whole huge page around it. On a host whose setting is not
    /// `always`, or that gives the control no huge page, nothing is shown, and the test says so
    /// in the run's log by its name rather than passing as if it had. Turned red by a reservation
    /// left to the system's setting.
    #[cfg(target_os = "linux")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the interpreter reads no host file, nor the host's page table"
    )]
    fn the_advice_keeps_a_block_to_its_page_where_huge_pages_are_always_mapped() {
        use std::io::Write as _;
        const BYTES: usize = 8 << 20;
        // Written past the harness's capture, which shows a passing test's own lines only when
        // asked: a run that showed nothing must say so in every log.
        let not_shown = |why: &str| {
            let _ = writeln!(
                std::io::stderr(),
                "pages::tests::the_advice_keeps_a_block_to_its_page_where_huge_pages_are_always_mapped: \
                 NOT SHOWN on this host: {why}"
            );
        };
        let setting = std::fs::read_to_string("/sys/kernel/mm/transparent_hugepage/enabled");
        let chosen = setting.as_deref().ok().and_then(|line| {
            line.split_whitespace()
                .find_map(|word| word.strip_prefix('[')?.strip_suffix(']'))
        });
        if chosen != Some("always") {
            not_shown(&std::format!(
                "the transparent huge page setting is {}, not `always`",
                chosen.unwrap_or("not stated")
            ));
            return;
        }
        let page = page_bytes();
        // SAFETY: an anonymous mapping names no file and no address, so it overlays nothing.
        let bare = unsafe {
            libc::mmap(
                core::ptr::null_mut(),
                BYTES,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
                -1,
                0,
            )
        };
        assert_ne!(bare, libc::MAP_FAILED, "the system has the pages");
        let bare = NonNull::new(bare.cast::<u8>()).expect("a mapping is not at zero");
        // SAFETY: a byte inside the control's mapping, which is this test's alone.
        unsafe { bare.as_ptr().add(BYTES / 2).write_volatile(1) };
        let unadvised = resident_bytes(bare, BYTES);
        // SAFETY: the whole mapping made above, unmapped once and not read after.
        unsafe { libc::munmap(bare.as_ptr().cast(), BYTES) };
        match unadvised {
            Some(bytes) if bytes > page => {}
            Some(bytes) if bytes == page => {
                not_shown("the system gave the unadvised control no huge page (none was free)");
                return;
            }
            other => panic!("CONTROL: the written page is resident, read {other:?}"),
        }
        let base = reserve(BYTES).expect("the system has the pages");
        // SAFETY: a byte inside the block, which is this test's alone.
        unsafe { base.as_ptr().add(BYTES / 2).write_volatile(1) };
        let advised = resident_bytes(base, BYTES);
        // SAFETY: given back once, and nothing reads it after.
        unsafe { release(base, BYTES) };
        assert_eq!(
            advised,
            Some(page),
            "the advised block is resident by its written page, the control by {unadvised:?}"
        );
    }
}
