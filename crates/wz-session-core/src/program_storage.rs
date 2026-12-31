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

use core::alloc::Layout;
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
    /// What the value and the count of its holds take of a storage.
    pub const LAYOUT: Layout = Layout::new::<Counted<T>>();

    /// `value`, written at `at`, and its first hold.
    ///
    /// # Safety
    ///
    /// `at` starts writable memory of [`Self::LAYOUT`], which stays where it is and is used for
    /// nothing else until the drop of the last hold returns.
    pub unsafe fn place_at(at: NonNull<u8>, value: T) -> Self {
        let at = at.cast::<Counted<T>>();
        // SAFETY: the caller's contract.
        unsafe {
            at.write(Counted {
                holds: AtomicUsize::new(1),
                value,
            });
        }
        Self { at }
    }

    /// `value`, written into `storage` at its first address aligned for it, and its first hold. A
    /// storage type too small to hold it there, however loosely the target aligns the storage, does
    /// not build: a C struct of `uint64_t` is aligned to 4 bytes on some 32-bit targets.
    ///
    /// # Safety
    ///
    /// `storage` is writable, and stays where it is and is used for nothing else until the drop of
    /// the last hold returns.
    pub unsafe fn place<S>(storage: *mut S, value: T) -> Self {
        const {
            assert!(
                size_of::<Counted<T>>() + align_of::<Counted<T>>().saturating_sub(align_of::<S>())
                    <= size_of::<S>(),
                "the program's storage does not hold the value"
            );
        }
        let bytes = storage.cast::<u8>();
        let at = bytes.wrapping_add(bytes.align_offset(align_of::<Counted<T>>()));
        // SAFETY: the caller's contract, and the assertion above: the storage, which is not null,
        // holds a `Counted<T>` from the first address aligned for one.
        unsafe { Self::place_at(NonNull::new_unchecked(at), value) }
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

    /// The value the word `raw` keeps, read where it lies.
    ///
    /// # Safety
    ///
    /// As [`Self::lent`]'s, for all of `'a`.
    pub unsafe fn value_of<'a>(raw: *const c_void) -> &'a T {
        // SAFETY: the caller's contract: the word is the address of a value placed, which stands.
        unsafe { &(*raw.cast::<Counted<T>>()).value }
    }

    /// Whether the two holds hold one value.
    pub fn ptr_eq(this: &Self, other: &Self) -> bool {
        this.at == other.at
    }

    /// The value's place, which holds nothing: a hold is taken of it again while one stands
    /// ([`Loose::hold`]).
    pub fn loose(this: &Self) -> Loose<T> {
        Loose { at: this.at }
    }

    fn counted(&self) -> &Counted<T> {
        // SAFETY: a hold stands, so the value is placed and not yet dropped.
        unsafe { self.at.as_ref() }
    }
}

/// The place of a value in the program's storage, holding nothing ([`StorageHold::loose`]): what a
/// part of the value keeps of the whole it lies in, which a hold of it would never let go of.
pub struct Loose<T> {
    at: NonNull<Counted<T>>,
}

impl<T> Clone for Loose<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Loose<T> {}

impl<T> PartialEq for Loose<T> {
    /// Whether the two name one place.
    fn eq(&self, other: &Self) -> bool {
        self.at == other.at
    }
}

impl<T> Eq for Loose<T> {}

// SAFETY: a loose place reads nothing but the count, atomically, and makes a hold only as a hold
// does, which is `Send` as the value is.
unsafe impl<T: Send + Sync> Send for Loose<T> {}
// SAFETY: as above.
unsafe impl<T: Send + Sync> Sync for Loose<T> {}

impl<T> Loose<T> {
    /// Whether a hold of the value stands: false from the last hold's drop on, the value's own drop
    /// among it.
    ///
    /// # Safety
    ///
    /// As [`Self::hold`]'s.
    pub unsafe fn is_held(self) -> bool {
        // SAFETY: the caller's contract: the count lies where it was placed.
        unsafe { &(*self.at.as_ptr()).holds }.load(Ordering::Acquire) != 0
    }

    /// A hold of the value, while one stands; `None` once the last hold went.
    ///
    /// # Safety
    ///
    /// The storage still holds the count: the program has not yet been told the last hold went
    /// (the value's own drop has not returned).
    pub unsafe fn hold(self) -> Option<StorageHold<T>> {
        // SAFETY: the caller's contract: the count lies where it was placed.
        let holds = unsafe { &(*self.at.as_ptr()).holds };
        let mut seen = holds.load(Ordering::Relaxed);
        loop {
            if seen == 0 {
                return None;
            }
            // A hold made from one that stands, as a clone is; acquired, as the hold it is made
            // beside may be one another thread let go of the value through just before.
            let more = seen.checked_add(1)?;
            match holds.compare_exchange_weak(seen, more, Ordering::Acquire, Ordering::Relaxed) {
                Ok(_) => return Some(StorageHold { at: self.at }),
                Err(now) => seen = now,
            }
        }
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
            // SAFETY: as above.
            let value = unsafe { StorageHold::<Counts>::value_of(word) };
            assert!(
                core::ptr::eq(value, &**lent),
                "the word's value is the one placed"
            );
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

    /// A loose place takes a hold while one stands, and none from the last hold's drop on: the
    /// value is dropped once, by the last hold, a hold the place took among them; two places of one
    /// value are equal, and a place of another value is not. Turned red by a place that takes a
    /// hold of a value whose last hold went, or one that answers held after it.
    #[test]
    fn a_loose_place_holds_while_a_hold_stands_and_never_after() {
        let drops = Arc::new(AtomicUsize::new(0));
        let mut storage = Storage([0; 4]);
        let mut beside = Storage([0; 4]);
        // SAFETY: each storage outlives the reads of its place below.
        let first =
            unsafe { StorageHold::place(core::ptr::addr_of_mut!(storage), Counts(drops.clone())) };
        // SAFETY: as above.
        let other =
            unsafe { StorageHold::place(core::ptr::addr_of_mut!(beside), Counts(drops.clone())) };
        let place = StorageHold::loose(&first);
        assert!(place == StorageHold::loose(&first.clone()));
        assert!(place != StorageHold::loose(&other));
        // SAFETY: the storage stands.
        let taken = unsafe { place.hold() }.expect("a hold stands");
        assert!(StorageHold::ptr_eq(&taken, &first));
        drop(first);
        // SAFETY: as above.
        assert!(unsafe { place.is_held() }, "the hold the place took stands");
        drop(taken);
        assert_eq!(
            drops.load(Ordering::SeqCst),
            1,
            "the last hold dropped the value"
        );
        // SAFETY: as above.
        assert!(!unsafe { place.is_held() });
        // SAFETY: as above.
        assert!(
            unsafe { place.hold() }.is_none(),
            "no hold after the last went"
        );
        drop(other);
        assert_eq!(drops.load(Ordering::SeqCst), 2);
    }

    /// A storage aligned less than the value, as a C struct of 64-bit words is on some 32-bit
    /// targets, holds it at its first address aligned for it. Turned red by a value placed at the
    /// storage's own address.
    #[test]
    fn a_value_lies_at_the_first_address_aligned_for_it() {
        /// Storage aligned to four bytes, with the room of the value and the four it may skip.
        #[repr(C, align(4))]
        struct Words4([u8; 28]);
        let mut words = [Words4([0; 28]), Words4([0; 28])];
        // Neighbours lie 28 bytes apart, so one of the two starts four bytes past an eight-byte
        // boundary.
        let first = core::ptr::addr_of_mut!(words).cast::<Words4>();
        let place = if first.align_offset(8) != 0 {
            first
        } else {
            first.wrapping_add(1)
        };
        let drops = Arc::new(AtomicUsize::new(0));
        // SAFETY: the storage outlives the hold, dropped below.
        let hold = unsafe { StorageHold::place(place, (0u64, Counts(drops.clone()))) };
        let at = hold.at.as_ptr() as usize;
        assert_eq!(at % align_of::<Counted<(u64, Counts)>>(), 0);
        assert!(at >= place as usize && at < place as usize + align_of::<Counted<(u64, Counts)>>());
        drop(hold);
        assert_eq!(drops.load(Ordering::SeqCst), 1);
    }
}
