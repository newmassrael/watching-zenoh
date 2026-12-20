// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! A value whose place is the program's: written into storage the program gives, shared by holds
//! counted beside it, and let go of where it lies when the last hold goes. Neither its place nor its
//! holds take memory of the library's, however many the program makes. The program keeps the
//! storage where it is, and uses it for nothing else, until the value's own drop has told it the
//! last hold went (the drop of a program's calls is that word); from that drop on, the storage is
//! its own again: the value is moved out of it before it is dropped.
//!
//! A door's handle keeps a hold in its one word ([`StorageHold::into_raw`]), so a handle moved as
//! the bytes it is (zenoh-pico's `z_move` and `z_take`) moves the address alone, and the value
//! stays where the program put it.

use core::ffi::c_void;
use core::mem::{align_of, size_of, ManuallyDrop};
use core::ops::Deref;
use core::ptr::NonNull;

use crate::atomic::{fence, AtomicUsize, Ordering};

/// The value and the count of its holds, as they lie in the program's storage.
#[repr(C)]
struct Counted<T> {
    holds: AtomicUsize,
    value: T,
}

/// A hold of a value in the program's storage. A clone is another hold of the same value; the value
/// is dropped where it lies when the last hold is.
pub struct StorageHold<T> {
    at: NonNull<Counted<T>>,
}

// SAFETY: a hold shares the value with the holds of other threads and the last of them, on whichever
// thread, drops it, as `Arc<T>` does.
unsafe impl<T: Send + Sync> Send for StorageHold<T> {}
// SAFETY: as above.
unsafe impl<T: Send + Sync> Sync for StorageHold<T> {}

impl<T> StorageHold<T> {
    /// `value`, written into `storage`, and its first hold. A storage type too small or too
    /// loosely aligned for it does not build.
    ///
    /// # Safety
    ///
    /// `storage` is writable, and stays where it is and is used for nothing else until the drop of
    /// the last hold returns.
    pub unsafe fn place<S>(storage: *mut S, value: T) -> Self {
        const {
            assert!(
                size_of::<Counted<T>>() <= size_of::<S>()
                    && align_of::<Counted<T>>() <= align_of::<S>(),
                "the program's storage does not hold the value"
            );
        }
        let at = storage.cast::<Counted<T>>();
        // SAFETY: the caller's contract, and the assertion above: the storage holds a `Counted<T>`.
        unsafe {
            at.write(Counted {
                holds: AtomicUsize::new(1),
                value,
            });
        }
        Self {
            // SAFETY: a storage written to is not null.
            at: unsafe { NonNull::new_unchecked(at) },
        }
    }

    /// The hold as one word, which a door's handle keeps in place of the hold until
    /// [`Self::from_raw`] takes it back.
    pub fn into_raw(self) -> *mut c_void {
        ManuallyDrop::new(self).at.as_ptr().cast()
    }

    /// The hold [`Self::into_raw`] put in `raw`, taken back.
    ///
    /// # Safety
    ///
    /// `raw` is a word [`Self::into_raw`] of this `T` made, taken back once.
    pub unsafe fn from_raw(raw: *mut c_void) -> Self {
        Self {
            // SAFETY: the caller's contract: the word is the address of a value placed.
            at: unsafe { NonNull::new_unchecked(raw.cast()) },
        }
    }

    /// The hold the word `raw` keeps, lent: it stays in the word, so the loan lets go of nothing.
    ///
    /// # Safety
    ///
    /// `raw` is a word [`Self::into_raw`] of this `T` made and not yet taken back, and stays so
    /// for as long as the loan is used.
    pub unsafe fn lent(raw: *mut c_void) -> ManuallyDrop<Self> {
        // SAFETY: the caller's contract; the loan is never dropped as a hold.
        ManuallyDrop::new(unsafe { Self::from_raw(raw) })
    }

    fn counted(&self) -> &Counted<T> {
        // SAFETY: a hold stands, so the value is placed and not yet dropped.
        unsafe { self.at.as_ref() }
    }
}

impl<T> Deref for StorageHold<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.counted().value
    }
}

impl<T> Clone for StorageHold<T> {
    fn clone(&self) -> Self {
        // A new hold is made from one that stands, which keeps the value: no order is needed.
        self.counted().holds.fetch_add(1, Ordering::Relaxed);
        Self { at: self.at }
    }
}

impl<T> Drop for StorageHold<T> {
    fn drop(&mut self) {
        if self.counted().holds.fetch_sub(1, Ordering::Release) != 1 {
            return;
        }
        // Every use of the value through another hold happened before that hold's release, which
        // the acquire orders before the drop.
        fence(Ordering::Acquire);
        // SAFETY: the last hold: no other reaches the value, which is moved out once. It is dropped
        // out of the storage, so a drop of the program's that takes its storage back, or frees it,
        // frees nothing this drop still reads.
        drop(unsafe { core::ptr::read(&raw const (*self.at.as_ptr()).value) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    /// Storage of a program's: four words.
    #[repr(C)]
    struct Storage([u64; 4]);

    /// A value that counts its drops.
    struct Counts(Arc<AtomicUsize>);

    impl Drop for Counts {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// The value lies in the program's storage, every hold reads it there, and it is dropped once,
    /// with the last hold, whichever that is: a hold kept as a word, a loan of it, or a clone.
    /// Turned red by a drop at a hold that is not the last, or by a loan that lets go of its hold.
    #[test]
    fn a_value_in_the_programs_storage_goes_with_its_last_hold() {
        let drops = Arc::new(AtomicUsize::new(0));
        let mut storage = Storage([0; 4]);
        let place = core::ptr::addr_of_mut!(storage);
        // SAFETY: the storage outlives every hold, all dropped below.
        let first = unsafe { StorageHold::place(place, Counts(drops.clone())) };
        assert_eq!(
            first.at.as_ptr().cast::<Storage>(),
            place,
            "the value lies in the storage"
        );
        let word = first.clone().into_raw();
        {
            // SAFETY: the word stands until it is taken back below.
            let lent = unsafe { StorageHold::<Counts>::lent(word) };
            assert!(Arc::ptr_eq(&lent.0, &drops), "the loan reads the value");
        }
        let other = first.clone();
        drop(first);
        drop(other);
        assert_eq!(drops.load(Ordering::SeqCst), 0, "the word's hold remains");
        // SAFETY: the word was made above and is taken back once.
        drop(unsafe { StorageHold::<Counts>::from_raw(word) });
        assert_eq!(
            drops.load(Ordering::SeqCst),
            1,
            "the last hold dropped the value once"
        );
    }
}
