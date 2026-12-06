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
}
