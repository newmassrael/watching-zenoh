// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A place one holder has at a time ([`ClaimCell`]) and the claim of it ([`Claim`]), which frees
//! the place when dropped. A claim is made by a take that found the place free and by nothing else,
//! so a refused take frees nothing: the place's holder is the only one that frees it.
//!
//! ```compile_fail,E0451
//! use core::marker::PhantomData;
//! use wz_own::{Claim, ClaimCell};
//!
//! static PLACE: ClaimCell<u8> = ClaimCell::new(0);
//!
//! /// The eager shape: a claim made whether or not the take found the place free.
//! fn claim(free: bool) -> Option<Claim<'static, u8>> {
//!     free.then_some(Claim { cell: &PLACE, value: PhantomData })
//! }
//! ```

use core::cell::UnsafeCell;
use core::marker::PhantomData;
use core::ops::{Deref, DerefMut};

use crate::sync::{AtomicBool, Ordering};

/// A place one holder has at a time: its value is reached only through the [`Claim`] a take
/// handed out, and the place is free again when that claim is dropped.
pub struct ClaimCell<T> {
    taken: AtomicBool,
    value: UnsafeCell<T>,
}

// SAFETY: the value is reached only through the one `Claim` a take handed out, which the flag's
// exchange makes exclusive and orders after the last holder's release: it is sent to whichever
// thread holds the claim and never shared by two.
unsafe impl<T: Send> Sync for ClaimCell<T> {}

impl<T> ClaimCell<T> {
    /// A place no one holds, holding `value`.
    #[cfg(not(all(test, loom)))]
    pub const fn new(value: T) -> Self {
        Self {
            taken: AtomicBool::new(false),
            value: UnsafeCell::new(value),
        }
    }

    /// A place no one holds, as above: loom's flag is made at run time.
    #[cfg(all(test, loom))]
    pub fn new(value: T) -> Self {
        Self {
            taken: AtomicBool::new(false),
            value: UnsafeCell::new(value),
        }
    }

    /// The place, held until the claim is dropped: `None`, and nothing changed, while another
    /// holds it.
    pub fn try_claim(&self) -> Option<Claim<'_, T>> {
        // Acquire: what the last holder wrote before it let go is read by this one.
        let taken = self.taken.swap(true, Ordering::Acquire);
        // A claim is made only of a take that found the place free: one made of a refusal and let
        // go of would free the place under the holder that has it.
        if taken {
            None
        } else {
            Some(Claim {
                cell: self,
                value: PhantomData,
            })
        }
    }
}

/// The one holder of a [`ClaimCell`]'s place: its value, until this is dropped, which frees the
/// place for the next take.
#[must_use = "a claim not kept frees its place at once"]
pub struct Claim<'a, T> {
    cell: &'a ClaimCell<T>,
    /// Sent and shared as the `&mut T` it hands out is.
    value: PhantomData<&'a mut T>,
}

impl<T> Deref for Claim<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        // SAFETY: this claim is the place's one holder until it is dropped, so nothing else
        // reaches the value.
        unsafe { &*self.cell.value.get() }
    }
}

impl<T> DerefMut for Claim<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: as for `deref`, and the claim is borrowed mutably.
        unsafe { &mut *self.cell.value.get() }
    }
}

impl<T> Drop for Claim<'_, T> {
    fn drop(&mut self) {
        // Release: what this holder wrote is read by the next.
        self.cell.taken.store(false, Ordering::Release);
    }
}

#[cfg(all(test, not(loom)))]
mod tests {
    use super::*;

    /// A take of a place another holds is refused and changes nothing: the holder keeps the place
    /// and its value, a second refusal is a refusal too, and the place is free once the holder
    /// lets go. Turned red by a refused take that makes a claim and drops it (the second take is
    /// not refused).
    #[test]
    fn a_refused_claim_leaves_the_place_with_its_holder() {
        let place = ClaimCell::new(0u32);
        let mut held = place.try_claim().expect("the place is free");
        *held = 7;
        assert!(place.try_claim().is_none(), "the place is held");
        assert!(place.try_claim().is_none(), "still held after a refusal");
        assert_eq!(*held, 7, "the holder's value is untouched");
        drop(held);
        let again = place.try_claim().expect("free once its holder let go");
        assert_eq!(*again, 7, "the value the last holder wrote");
    }

    /// A claim is the one pointer to its place. Turned red by a field added to `Claim`.
    #[test]
    fn a_claim_is_one_pointer() {
        assert_eq!(
            core::mem::size_of::<Claim<'static, [u8; 64]>>(),
            core::mem::size_of::<usize>()
        );
    }
}
