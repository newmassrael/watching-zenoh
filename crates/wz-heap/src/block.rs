// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A value in a block of its own, taken through [`crate::take_block`] and given back through
//! [`crate::give_block`] when it is dropped ([`Block`]): what a `Box` is for the global
//! allocator, for the one body every block is taken through, so a heap with no room hands the
//! value back rather than ending the process.

use core::alloc::Layout;
use core::fmt;
use core::marker::PhantomData;
use core::mem::MaybeUninit;
use core::ops::{Deref, DerefMut};
use core::ptr::NonNull;

use crate::{give_block, take_block};

/// A `T` in a block of its own, or none for a value of no bytes, given back when the block is
/// dropped.
pub struct Block<T: ?Sized> {
    at: NonNull<T>,
    _owns: PhantomData<T>,
}

// SAFETY: the block owns its value, which nothing else reaches, as a `Box` owns its own.
unsafe impl<T: ?Sized + Send> Send for Block<T> {}
// SAFETY: as `Send`: a shared block hands out shared references to its value only.
unsafe impl<T: ?Sized + Sync> Sync for Block<T> {}

impl<T> Block<T> {
    /// `value` in a block of its own, or `value` handed back where no block is given.
    pub fn try_new(value: T) -> Result<Self, T> {
        let Some(at) = Self::take(false) else {
            return Err(value);
        };
        // SAFETY: the place is a `T`'s, aligned and not read before this write.
        unsafe { at.as_ptr().write(value) };
        Ok(Self {
            at,
            _owns: PhantomData,
        })
    }

    /// The value `write` writes in a block of its own, where it stays: how one too long for the frame
    /// of its maker is made. `None`, `write` not run, where no block is given. `write` answers the
    /// value it wrote, as [`MaybeUninit::write`] does; a block whose own value it did not answer is
    /// given back, what was written there not dropped.
    // In line: what `write` holds is written from the maker's frame, and not copied to one of its own.
    #[inline(always)]
    pub fn try_written(
        write: impl for<'a> FnOnce(&'a mut MaybeUninit<T>) -> &'a mut T,
    ) -> Option<Self> {
        // The address of a value of no bytes says nothing of whether one was made.
        const { assert!(size_of::<T>() != 0) };
        let mut room = Block {
            at: Block::<MaybeUninit<T>>::take(false)?,
            _owns: PhantomData,
        };
        let written: *const T = write(&mut room);
        if !core::ptr::eq(written, room.as_ptr()) {
            return None;
        }
        Some(Self {
            // A whole `T`: a `&mut T` at the block's own address, answered out of the one borrow of
            // the block, is of the value there, and no safe code makes one of a `T` not written.
            at: Block::into_raw(room).cast(),
            _owns: PhantomData,
        })
    }

    /// A `T` of all zero bytes in a block of its own; `None` where no block is given.
    ///
    /// # Safety
    /// All zero bytes are a `T`.
    pub unsafe fn try_zeroed() -> Option<Self> {
        Some(Self {
            at: Self::take(true)?,
            _owns: PhantomData,
        })
    }

    /// The place of a `T`: a block of its layout, zero where `zeroed` says, or a dangling place
    /// for a `T` of no bytes, which takes none.
    fn take(zeroed: bool) -> Option<NonNull<T>> {
        let layout = Layout::new::<T>();
        if layout.size() == 0 {
            return Some(NonNull::dangling());
        }
        take_block(layout, zeroed).map(NonNull::cast)
    }
}

impl<T> Block<[T]> {
    /// A slice of no values, which takes no block.
    pub fn empty() -> Self {
        Self {
            at: NonNull::slice_from_raw_parts(NonNull::dangling(), 0),
            _owns: PhantomData,
        }
    }

    /// `count` values made by `make` from their index, in one block; `None` where no block is
    /// given or the count is past the address space, `make` then never run. A `make` that
    /// panics leaves the block and the values made before it taken.
    pub fn try_from_fn(count: usize, mut make: impl FnMut(usize) -> T) -> Option<Self> {
        let layout = Layout::array::<T>(count).ok()?;
        let first = if layout.size() == 0 {
            NonNull::<T>::dangling()
        } else {
            take_block(layout, false)?.cast::<T>()
        };
        for index in 0..count {
            // SAFETY: `index` is below `count`, so the place is one of the block's rows, or a
            // value of no bytes, written once here.
            unsafe { first.as_ptr().add(index).write(make(index)) };
        }
        Some(Self {
            at: NonNull::slice_from_raw_parts(first, count),
            _owns: PhantomData,
        })
    }
}

impl<T: ?Sized> Block<T> {
    /// The place of the value, which the block no longer owns: `Self::from_raw` makes a block of
    /// it again, as of a pointer to an unsized view of the value made from it.
    pub fn into_raw(this: Self) -> NonNull<T> {
        let at = this.at;
        core::mem::forget(this);
        at
    }

    /// The block whose place [`Self::into_raw`] answered.
    ///
    /// # Safety
    /// `at` is what `into_raw` answered for a block, or an unsized view of it, owned by nothing.
    pub unsafe fn from_raw(at: NonNull<T>) -> Self {
        Self {
            at,
            _owns: PhantomData,
        }
    }

    /// The value, kept for the rest of the process: its block is never given back.
    pub fn leak<'a>(this: Self) -> &'a mut T {
        // SAFETY: the block owned its value and is given up here, so nothing else reaches it.
        unsafe { &mut *Self::into_raw(this).as_ptr() }
    }
}

impl<T: ?Sized> Drop for Block<T> {
    fn drop(&mut self) {
        // SAFETY: the block owns a value it wrote.
        let layout = Layout::for_value(unsafe { self.at.as_ref() });
        // SAFETY: as above; the value is dropped once, here.
        unsafe { self.at.as_ptr().drop_in_place() };
        if layout.size() != 0 {
            // SAFETY: `take_block` gave the block for this layout, the value's, and it is given
            // back once.
            unsafe { give_block(self.at.cast::<u8>(), layout) };
        }
    }
}

impl<T: ?Sized> Deref for Block<T> {
    type Target = T;

    fn deref(&self) -> &T {
        // SAFETY: the block owns a value it wrote.
        unsafe { self.at.as_ref() }
    }
}

impl<T: ?Sized> DerefMut for Block<T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: as `deref`, reached through the block's one owner.
        unsafe { self.at.as_mut() }
    }
}

impl<T: ?Sized + fmt::Debug> fmt::Debug for Block<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        (**self).fmt(f)
    }
}

#[cfg(all(test, feature = "heap"))]
mod tests {
    use super::*;
    use core::cell::Cell;
    use std::rc::Rc;

    /// A value that counts its drops.
    struct Counted(Rc<Cell<usize>>);

    impl Drop for Counted {
        fn drop(&mut self) {
            self.0.set(self.0.get() + 1);
        }
    }

    trait Named {
        fn name(&self) -> u32;
    }

    impl Named for Counted {
        fn name(&self) -> u32 {
            7
        }
    }

    /// A value written in its block stays there and is dropped once with it. Turned red by a block of
    /// another place than the one written.
    #[test]
    fn a_value_written_in_its_block_is_the_blocks() {
        let drops = Rc::new(Cell::new(0));
        let mut at = core::ptr::null();
        let made = Block::try_written(|room| {
            let written = room.write(Counted(drops.clone()));
            at = core::ptr::from_ref(written);
            written
        })
        .expect("CONTROL: the heap has room");
        assert!(core::ptr::eq(at, &*made));
        assert_eq!(drops.get(), 0, "CONTROL: it lives");
        drop(made);
        assert_eq!(drops.get(), 1);
    }

    /// A block whose writer answers a value that lies elsewhere is no block of a value: it is given back
    /// and the other value is left alone. Turned red by a block handed out on the writer's word.
    #[test]
    fn a_block_its_writer_answered_another_value_for_is_given_back() {
        let drops = Rc::new(Cell::new(0));
        let other = std::boxed::Box::into_raw(std::boxed::Box::new(Counted(drops.clone())));
        // SAFETY: the box's value, which nothing else reaches until the box is made of it again.
        let made = Block::try_written(|_| unsafe { &mut *other });
        assert!(made.is_none());
        assert_eq!(drops.get(), 0, "the other value stands");
        // SAFETY: the pointer the box was made into, made one again once.
        drop(unsafe { std::boxed::Box::from_raw(other) });
        assert_eq!(drops.get(), 1);
    }

    /// A value, a zeroed value, a slice of values and an unsized view of a value are each dropped
    /// once with their block, and the block is given back by the value's layout. Turned red by a
    /// drop that gives the block back before its value is dropped, or by one that skips the value.
    #[test]
    fn a_block_drops_its_value_once_and_gives_its_block_back() {
        let drops = Rc::new(Cell::new(0));
        let Ok(one) = Block::try_new(Counted(drops.clone())) else {
            panic!("CONTROL: the heap has room");
        };
        assert_eq!(one.0.get(), 0, "the value is reached through the block");
        drop(one);
        assert_eq!(drops.get(), 1, "dropped once with its block");
        let many = Block::try_from_fn(3, |_| Counted(drops.clone())).expect("the heap has room");
        assert_eq!(many.len(), 3);
        drop(many);
        assert_eq!(drops.get(), 4, "every value of the slice dropped");
        let Ok(named) = Block::try_new(Counted(drops.clone())) else {
            panic!("the heap has room");
        };
        let viewed = Block::into_raw(named);
        let viewed: NonNull<dyn Named> = viewed;
        // SAFETY: the place `into_raw` answered, viewed as the trait, owned by nothing else.
        let view = unsafe { Block::from_raw(viewed) };
        assert_eq!(view.name(), 7);
        drop(view);
        assert_eq!(drops.get(), 5, "the unsized view drops the value");
        // SAFETY: all zero bytes are a `u64`.
        let zero = unsafe { Block::<u64>::try_zeroed() }.expect("the heap has room");
        assert_eq!(*zero, 0);
        assert_eq!(Block::<[Counted]>::empty().len(), 0, "an empty slice");
        let none = Block::<[u64]>::try_from_fn(usize::MAX, |_| 0);
        assert!(none.is_none(), "a count past the address space is no block");
        assert!(
            Block::try_new(()).is_ok(),
            "a value of no bytes takes no block and is still made"
        );
    }
}
