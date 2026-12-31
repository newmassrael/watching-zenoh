// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Bytes with nothing readable after them: what a test hands a function that reads memory of its
//! caller's no further than its caller said.

use std::alloc::Layout;

#[cfg(not(all(unix, not(miri))))]
use block as memory;
#[cfg(all(unix, not(miri)))]
use pages as memory;

/// Bytes at an address of a stated alignment that end where a page does, the page after it given no
/// access, so a read past them ends the process where it is made. A length that is no multiple of the
/// alignment leaves fewer bytes than one alignment between the two. Where the host is asked for no
/// pages (under an interpreter, which reports such a read itself, and off unix) they are a block of
/// exactly their length.
pub struct PageEnd {
    base: *mut u8,
    offset: usize,
    layout: Layout,
}

#[cfg(all(unix, not(miri)))]
mod pages {
    use super::Layout;

    /// The page a read past the bytes meets, in bytes.
    pub fn page() -> usize {
        // SAFETY: a constant of the host, asked for by its name.
        usize::try_from(unsafe { libc::sysconf(libc::_SC_PAGESIZE) }).expect("a page has a size")
    }

    fn held(layout: Layout) -> usize {
        layout.pad_to_align().size().next_multiple_of(page())
    }

    /// Writable pages with one of no access after them, and where in them the bytes begin.
    pub fn taken(layout: Layout) -> (*mut u8, usize) {
        let (held, page) = (held(layout), page());
        assert!(layout.align() <= page, "a page is aligned to {page} alone");
        // SAFETY: new pages of the caller's own, the last of them given no access.
        let base = unsafe {
            let base = libc::mmap(
                std::ptr::null_mut(),
                held + page,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
                -1,
                0,
            );
            assert_ne!(base, libc::MAP_FAILED, "the host gives {held} bytes");
            let after = base.cast::<u8>().add(held);
            assert_eq!(libc::mprotect(after.cast(), page, libc::PROT_NONE), 0);
            base.cast::<u8>()
        };
        (base, held - layout.pad_to_align().size())
    }

    /// # Safety
    /// `base` is of [`taken`] of this layout, given back once and named by nothing after.
    pub unsafe fn given_back(base: *mut u8, layout: Layout) {
        // SAFETY: the caller's: the pages mapped for this layout.
        let gone = unsafe { libc::munmap(base.cast(), held(layout) + page()) };
        assert_eq!(gone, 0, "the pages are the caller's");
    }
}

#[cfg(not(all(unix, not(miri))))]
mod block {
    use super::Layout;

    /// A block of the layout, in which the bytes begin at once.
    pub fn taken(layout: Layout) -> (*mut u8, usize) {
        // SAFETY: `PageEnd::of` makes no layout of no bytes.
        let base = unsafe { std::alloc::alloc_zeroed(layout) };
        assert!(!base.is_null(), "the heap gives {} bytes", layout.size());
        (base, 0)
    }

    /// # Safety
    /// `base` is of [`taken`] of this layout, given back once and named by nothing after.
    pub unsafe fn given_back(base: *mut u8, layout: Layout) {
        // SAFETY: the caller's.
        unsafe { std::alloc::dealloc(base, layout) }
    }
}

impl PageEnd {
    /// A copy of `bytes`, of which there is at least one, at a multiple of `align`.
    pub fn of(bytes: &[u8], align: usize) -> Self {
        assert!(!bytes.is_empty(), "no byte ends where a page does");
        let layout = Layout::from_size_align(bytes.len(), align).expect("a power of two");
        let (base, offset) = memory::taken(layout);
        let end = Self {
            base,
            offset,
            layout,
        };
        // SAFETY: as many writable bytes of this value's own, taken just now.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), end.at(), bytes.len()) };
        end
    }

    /// Where the bytes lie, writable, for as long as this value lives.
    pub fn at(&self) -> *mut u8 {
        self.base.wrapping_add(self.offset)
    }
}

impl Drop for PageEnd {
    fn drop(&mut self) {
        // SAFETY: taken for this layout by `of`, and nothing may name it past this value.
        unsafe { memory::given_back(self.base, self.layout) }
    }
}

#[cfg(test)]
mod tests {
    use super::PageEnd;

    /// The bytes are there to be read, at the alignment asked for and with less than one alignment
    /// after them in their page, of a length within a page, of one whole and of one past it. Turned
    /// red by bytes laid at a page's start, past which more may be read.
    #[test]
    fn the_bytes_end_where_their_page_does() {
        const ALIGN: usize = 8;
        for len in [1, 23, 24, 4096, 4097, 65_536] {
            let bytes: Vec<u8> = (0..len).map(|at: usize| at.to_le_bytes()[0]).collect();
            let end = PageEnd::of(&bytes, ALIGN);
            assert_eq!(end.at() as usize % ALIGN, 0, "{len} bytes");
            // SAFETY: as many bytes of `end`'s, which lives.
            let read = unsafe { std::slice::from_raw_parts(end.at(), len) };
            assert_eq!(read, bytes, "{len} bytes");
            #[cfg(all(unix, not(miri)))]
            assert_eq!(
                (end.at() as usize + len).next_multiple_of(ALIGN) % super::memory::page(),
                0,
                "{len} bytes"
            );
        }
    }
}
