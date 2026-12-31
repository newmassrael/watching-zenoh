// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Memory a program lends through a door of a C ABI.
//!
//! A door takes a base and a length, and [`Lent::new`] is where they become memory the library
//! may write: from there on what lies in it is carved out of a [`Lent`], which holds the bounds and
//! the alignment of every part itself, so no door adds an offset to the program's pointer. What the
//! memory must be for the door's object is [`Lent::fits`]'s to answer, and the door maps each
//! refusal to the code its header states.
//!
//! Regions two doors are lent must not overlap: that is the program's to keep, as the header says.
//!
//! Nothing here names the rest of this crate, so the doors' library (`wz-capi-pico-ext`), which
//! links no Rust crate of the core, compiles this file by its path for its own doors, and the
//! core's doors name it as `crate::lent` there and here alike. The definition stays in this
//! crate: what the core's library inlines of it is decided at the crate's edge, as before.

use core::alloc::Layout;
use core::ffi::c_void;
use core::marker::PhantomData;
use core::mem::{align_of, size_of, MaybeUninit};
use core::ptr::NonNull;

/// Memory lent for `'m`, what is left of it after the parts carved so far.
#[derive(Debug)]
pub struct Lent<'m> {
    base: NonNull<u8>,
    len: usize,
    memory: PhantomData<&'m mut [MaybeUninit<u8>]>,
}

/// Why lent memory does not hold what a door lays in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unfit {
    /// Its start is off the alignment asked.
    Misaligned,
    /// It has fewer bytes than asked.
    Short,
}

/// The bytes from `base` to the next address on `align`, a power of two.
#[inline]
fn pad(base: NonNull<u8>, align: usize) -> usize {
    (base.as_ptr() as usize).wrapping_neg() & align.wrapping_sub(1)
}

impl<'m> Lent<'m> {
    /// The `len` bytes at `base`; `None` for a null `base`.
    ///
    /// # Safety
    /// A `base` that is not null starts `len` bytes of one object of the program's, readable and
    /// writable for `'m`, which nothing but what is carved from them reaches for as long.
    #[inline]
    pub unsafe fn new(base: *mut c_void, len: usize) -> Option<Self> {
        Some(Self {
            base: NonNull::new(base.cast())?,
            len,
            memory: PhantomData,
        })
    }

    /// The library's own memory, lent as a program's is: what a door without one lays its object
    /// in.
    #[inline]
    pub fn over(memory: &'m mut [MaybeUninit<u8>]) -> Self {
        Self {
            base: NonNull::from(&mut *memory).cast(),
            len: memory.len(),
            memory: PhantomData,
        }
    }

    /// Whether the memory starts on `align`, a power of two, and has `least` bytes: the first of
    /// the two it does not.
    #[inline]
    pub fn fits(&self, align: usize, least: usize) -> Result<(), Unfit> {
        if pad(self.base, align) != 0 {
            return Err(Unfit::Misaligned);
        }
        if self.len < least {
            return Err(Unfit::Short);
        }
        Ok(())
    }

    /// The bytes a program is told to lend for what `layout` says: as many as hold it wherever they
    /// start, so whether a door takes a length never hangs on the address beside it.
    #[inline]
    pub const fn told(layout: Layout) -> usize {
        // Exact for every layout: a size rounded up to its alignment is within `isize::MAX`.
        layout
            .size()
            .saturating_add(layout.align().saturating_sub(1))
    }

    /// Where `layout` lies in the memory, its first address on the alignment; `None` for fewer bytes
    /// than [`Self::told`] says.
    #[inline]
    pub fn lay(&self, layout: Layout) -> Option<NonNull<u8>> {
        if self.len < Self::told(layout) {
            return None;
        }
        Self::on(layout.align(), self.base.as_ptr().cast())
    }

    /// The first address from `base` on that is on `align`, a power of two: where [`Self::lay`] lays
    /// what it was asked, found again from the memory's start alone. `None` for a null `base`.
    #[inline]
    pub fn on(align: usize, base: *mut c_void) -> Option<NonNull<u8>> {
        let base = NonNull::new(base.cast::<u8>())?;
        NonNull::new(base.as_ptr().wrapping_add(pad(base, align)))
    }

    /// Where `layout` lies in the `len` bytes at `base` ([`Self::lay`]); `None` for a null `base` too.
    ///
    /// # Safety
    /// As [`Self::new`]'s, for as long as what is laid there stands.
    #[inline]
    pub unsafe fn lay_in(base: *mut c_void, len: usize, layout: Layout) -> Option<NonNull<u8>> {
        // SAFETY: the caller's.
        unsafe { Self::new(base, len) }?.lay(layout)
    }

    /// The memory from its first address on `align`, a power of two, as many bytes as start there
    /// wherever the memory does: `align - 1` fewer than it has, so what a door lays in it never hangs
    /// on the address it was lent at. `None` for memory of fewer bytes than that.
    #[inline]
    pub fn aligned(self, align: usize) -> Option<Self> {
        let len = self.len.checked_sub(align.saturating_sub(1))?;
        Some(Self {
            base: Self::on(align, self.base.as_ptr().cast())?,
            len,
            memory: PhantomData,
        })
    }

    /// The memory as a span, for what keeps its own reach over it: a store that finds its parts by
    /// their place, or an object a handle's pointer is.
    #[inline]
    pub fn span(&self) -> NonNull<[u8]> {
        NonNull::slice_from_raw_parts(self.base, self.len)
    }

    /// Every byte left, as bytes.
    ///
    /// # Safety
    /// The memory's bytes are initialised, as a program's are to the library it lends them to.
    #[inline]
    pub unsafe fn into_bytes(self) -> &'m mut [u8] {
        // SAFETY: the bytes are valid and this borrow's alone (`new`, `over`), and what was carved
        // before lies outside them; they are initialised, the caller's.
        unsafe { core::slice::from_raw_parts_mut(self.base.as_ptr(), self.len) }
    }

    /// The next `bytes` bytes; `None`, with nothing taken, when fewer are left.
    #[inline]
    pub fn split(&mut self, bytes: usize) -> Option<Lent<'m>> {
        Some(Self {
            base: self.take(1, bytes)?,
            len: bytes,
            memory: PhantomData,
        })
    }

    /// The next place aligned for a `T`, for the caller to write one in; `None`, with nothing
    /// taken, when what is left does not hold one.
    #[inline]
    pub fn place<T>(&mut self) -> Option<&'m mut MaybeUninit<T>> {
        let at = self.take(align_of::<T>(), size_of::<T>())?;
        // SAFETY: `take` gives a place aligned for a `T` and its bytes, within the memory and
        // given once; a `MaybeUninit` states nothing of what they hold.
        Some(unsafe { at.cast::<MaybeUninit<T>>().as_mut() })
    }

    /// The next `count` places aligned for a `T`, each written with what `make` gives and never
    /// dropped; `None`, with nothing taken, when what is left does not hold them.
    #[inline]
    pub fn carve<T>(&mut self, count: usize, mut make: impl FnMut() -> T) -> Option<&'m mut [T]> {
        if count == 0 {
            return Some(&mut []);
        }
        let at = self
            .take(align_of::<T>(), count.checked_mul(size_of::<T>())?)?
            .cast::<MaybeUninit<T>>();
        // SAFETY: as `place`'s, for `count` of them side by side.
        let places = unsafe { core::slice::from_raw_parts_mut(at.as_ptr(), count) };
        for place in places.iter_mut() {
            place.write(make());
        }
        // SAFETY: every place holds a `T` now, and a `MaybeUninit<T>` is laid out as one.
        Some(unsafe { core::slice::from_raw_parts_mut(at.as_ptr().cast::<T>(), count) })
    }

    /// The next bytes of `layout`, for what keeps its own reach over them; `None`, with nothing
    /// taken, when what is left does not hold them.
    #[inline]
    pub fn block(&mut self, layout: Layout) -> Option<NonNull<u8>> {
        self.take(layout.align(), layout.size())
    }

    /// The next `bytes` bytes on `align`, a power of two, out of what is left.
    #[inline]
    fn take(&mut self, align: usize, bytes: usize) -> Option<NonNull<u8>> {
        let pad = pad(self.base, align);
        let taken = pad.checked_add(bytes)?;
        let left = self.len.checked_sub(taken)?;
        // SAFETY: `pad` and `taken` are at most the length, so both addresses lie in the memory or
        // one past its end.
        let at = unsafe {
            let at = self.base.add(pad);
            self.base = self.base.add(taken);
            at
        };
        self.len = left;
        Some(at)
    }
}

/// What hands lent memory back: the program's function, the memory and the context it named, called
/// once, as this is dropped. The function may be null, and the memory is then left as it is.
pub struct GiveBack {
    release: Option<GiveBackFn>,
    memory: *mut c_void,
    context: *mut c_void,
}

/// A program's function lent memory is handed back through: the memory, then its context.
pub type GiveBackFn = unsafe extern "C" fn(memory: *mut c_void, context: *mut c_void);

impl GiveBack {
    /// Hand `memory` to `release` with `context` once, as this is dropped.
    ///
    /// # Safety
    /// `release` is null or may be called once with the two, from any thread, until this is
    /// dropped.
    pub unsafe fn new(
        release: Option<GiveBackFn>,
        memory: *mut c_void,
        context: *mut c_void,
    ) -> Self {
        Self {
            release,
            memory,
            context,
        }
    }
}

// SAFETY: the function may be called from any thread (`new`); the pointers are only handed to it.
unsafe impl Send for GiveBack {}
// SAFETY: as `Send`; a shared `GiveBack` has nothing to call.
unsafe impl Sync for GiveBack {}

impl Drop for GiveBack {
    fn drop(&mut self) {
        if let Some(release) = self.release {
            // SAFETY: `new`'s.
            unsafe { release(self.memory, self.context) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Memory on a 16-byte alignment.
    #[repr(align(16))]
    struct Memory([u8; 64]);

    /// The `len` bytes of `memory` from `at` on.
    fn lent(memory: &mut Memory, at: usize, len: usize) -> Lent<'_> {
        assert!(at + len <= 64);
        // SAFETY: the bytes lie in `memory`, which is borrowed for as long.
        unsafe { Lent::new(memory.0.as_mut_ptr().add(at).cast(), len) }.expect("not null")
    }

    #[test]
    fn a_null_base_lends_nothing() {
        // SAFETY: a null base is never read.
        assert!(unsafe { Lent::new(core::ptr::null_mut(), 64) }.is_none());
    }

    /// The alignment is judged before the length, as every door's header states its refusals.
    /// Turned red by a check that takes either the other way round, or that leaves one out.
    #[test]
    fn memory_off_its_alignment_or_short_is_unfit() {
        let mut memory = Memory([0; 64]);
        assert_eq!(lent(&mut memory, 0, 32).fits(16, 32), Ok(()));
        assert_eq!(lent(&mut memory, 0, 31).fits(16, 32), Err(Unfit::Short));
        assert_eq!(
            lent(&mut memory, 8, 32).fits(16, 32),
            Err(Unfit::Misaligned)
        );
        assert_eq!(
            lent(&mut memory, 8, 31).fits(16, 32),
            Err(Unfit::Misaligned)
        );
        assert_eq!(lent(&mut memory, 3, 0).fits(1, 0), Ok(()));
    }

    /// Memory as long as `told` says holds the layout from every address, on its alignment and
    /// within it, and one byte fewer is refused from every address, an aligned one too. Turned red
    /// by a length told without what alignment may skip, by a place off the alignment, or by a
    /// refusal that hangs on the address.
    #[test]
    fn a_layout_lies_in_the_length_told_wherever_it_starts() {
        for (size, align) in [(1, 1), (3, 8), (24, 8), (17, 16), (0, 4)] {
            let layout = Layout::from_size_align(size, align).expect("a layout");
            let told = Lent::told(layout);
            for from in 0..16 {
                let mut memory = Memory([0; 64]);
                let whole = lent(&mut memory, from, told);
                let (start, len) = (whole.span().as_ptr() as *mut u8 as usize, told);
                let at = whole.lay(layout).expect("as long as told").as_ptr() as usize;
                assert_eq!(at % align, 0, "{size} on {align} from {from}");
                assert!(start <= at && at + size <= start + len);
                if told != 0 {
                    assert!(lent(&mut memory, from, told - 1).lay(layout).is_none());
                }
            }
        }
    }

    /// Memory taken from its first address on an alignment is as long from every address, lies in
    /// the memory lent, and is none where the alignment alone may skip it all. Turned red by a length
    /// that hangs on the address, or a place off the alignment.
    #[test]
    fn aligned_memory_is_as_long_wherever_it_starts() {
        for from in 0..16 {
            let mut memory = Memory([0; 64]);
            let start = lent(&mut memory, from, 40).span().cast::<u8>().as_ptr() as usize;
            let aligned = lent(&mut memory, from, 40).aligned(16).expect("40 bytes");
            let at = aligned.span().cast::<u8>().as_ptr() as usize;
            assert_eq!((at % 16, aligned.span().len()), (0, 25), "from {from}");
            assert!(start <= at && at + 25 <= start + 40, "from {from}");
            let none = lent(&mut memory, from, 15).aligned(16).expect("the skip");
            assert_eq!(none.span().len(), 0, "from {from}");
            assert!(
                lent(&mut memory, from, 14).aligned(16).is_none(),
                "from {from}"
            );
            let whole = lent(&mut memory, from, 9).aligned(1).expect("whole");
            assert_eq!(whole.span().len(), 9, "from {from}");
        }
    }

    /// Parts are carved one after the other, each on its type's alignment, within the memory and
    /// apart from each other; one that does not fit takes nothing. Turned red by a part laid off
    /// its alignment, over the one before it or past the end.
    #[test]
    fn parts_are_carved_aligned_apart_and_within_the_memory() {
        // Where each part lies is the target's: a `u64` is aligned on 4 bytes on some 32-bit
        // targets and on 8 on others, and the memory starts on 16, past both.
        let (from, end) = (1_usize, 41_usize);
        let words_at = from.next_multiple_of(align_of::<u64>());
        let words_end = words_at + 2 * size_of::<u64>();
        let place_at = words_end.next_multiple_of(align_of::<u32>());
        let bytes_at = place_at + size_of::<u32>();
        let rest = end - bytes_at;
        assert!(
            end - words_end < 3 * size_of::<u64>(),
            "CONTROL: a third word does not fit after two"
        );
        let mut memory = Memory([0xA5; 64]);
        {
            let mut lent = lent(&mut memory, from, end - from);
            let words = lent.carve(2, || 7_u64).expect("two words");
            assert!(words.as_ptr().is_aligned());
            assert!(
                lent.carve(3, || 0_u64).is_none(),
                "three words are past the end"
            );
            let place = lent.place::<u32>().expect("one word");
            place.write(9);
            assert_eq!(
                lent.span().len(),
                rest,
                "nothing taken by the refused carve"
            );
            let bytes = lent.carve(rest, || 3_u8).expect("every byte left");
            assert!(lent.split(1).is_none());
            assert_eq!(&*words, &[7, 7][..]);
            assert_eq!(bytes.len(), rest);
            assert!(bytes.iter().all(|&byte| byte == 3));
        }
        let mut expected = [0xA5; 64];
        let second_word = words_at + size_of::<u64>();
        expected[words_at..second_word].copy_from_slice(&7_u64.to_ne_bytes());
        expected[second_word..words_end].copy_from_slice(&7_u64.to_ne_bytes());
        expected[place_at..bytes_at].copy_from_slice(&9_u32.to_ne_bytes());
        expected[bytes_at..end].fill(3);
        assert_eq!(memory.0, expected);
    }

    /// A count whose bytes do not fit the address space is refused, and none takes no padding.
    /// Turned red by a size that wraps, or by a padding taken for no part.
    #[test]
    fn a_count_past_the_address_space_or_of_none_takes_nothing() {
        let mut memory = Memory([0; 64]);
        let mut lent = lent(&mut memory, 1, 15);
        assert!(lent.carve(usize::MAX / 4, || 0_u64).is_none());
        assert!(lent.split(usize::MAX).is_none());
        assert!(lent.carve(0, || 0_u64).is_some_and(|none| none.is_empty()));
        assert_eq!(lent.span().len(), 15);
        let first = lent.split(4).expect("four bytes");
        assert_eq!((first.span().len(), lent.span().len()), (4, 11));
        // SAFETY: the memory is an array of bytes.
        assert_eq!(unsafe { lent.into_bytes() }.len(), 11);
    }

    unsafe extern "C" fn count(memory: *mut c_void, context: *mut c_void) {
        // SAFETY: the tests hand two live counters.
        unsafe {
            *memory.cast::<u32>() += 1;
            *context.cast::<u32>() += 10;
        }
    }

    /// The memory is handed back once, with its context, as what holds it is dropped. Turned red
    /// by a release that does not run, or whose two arguments are exchanged.
    #[test]
    fn lent_memory_is_handed_back_once() {
        let (mut memory, mut context) = (0_u32, 0_u32);
        let (at, with) = (&raw mut memory, &raw mut context);
        // SAFETY: both outlive what hands them back.
        let back = unsafe { GiveBack::new(Some(count), at.cast(), with.cast()) };
        // SAFETY: nothing writes them until the drop below.
        assert_eq!(unsafe { (at.read(), with.read()) }, (0, 0));
        drop(back);
        // SAFETY: the drop above was the last write.
        assert_eq!(unsafe { (at.read(), with.read()) }, (1, 10));
        // SAFETY: a null function is called by nothing.
        drop(unsafe { GiveBack::new(None, at.cast(), with.cast()) });
        // SAFETY: as above.
        assert_eq!(unsafe { (at.read(), with.read()) }, (1, 10));
    }
}
