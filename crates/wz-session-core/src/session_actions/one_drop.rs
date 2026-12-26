// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The one drop of a value a session keeps in several places.

/// A value whose drop is one body wherever it is kept: a session keeps a staged chain for each
/// message of the handshake, and the drop of each, its entries' bytes given back, would be laid out
/// at every one of them. A value with nothing to give back is dropped with no call.
#[repr(transparent)]
pub(super) struct OneDrop<T>(core::mem::ManuallyDrop<T>);

impl<T> OneDrop<T> {
    /// The value.
    pub(super) fn get(&self) -> &T {
        &self.0
    }
}

impl<T> Drop for OneDrop<T> {
    #[inline]
    fn drop(&mut self) {
        /// # Safety
        ///
        /// `value` is not read again.
        #[inline(never)]
        unsafe fn let_go<T>(value: &mut core::mem::ManuallyDrop<T>) {
            // SAFETY: the caller's contract.
            unsafe { core::mem::ManuallyDrop::drop(value) }
        }
        if core::mem::needs_drop::<T>() {
            // SAFETY: the drop of the value's one owner, after which nothing reads it.
            unsafe { let_go(&mut self.0) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::OneDrop;
    use core::cell::Cell;
    use core::mem::ManuallyDrop;

    struct Counted<'a>(&'a Cell<u32>);

    impl Drop for Counted<'_> {
        fn drop(&mut self) {
            self.0.set(self.0.get() + 1);
        }
    }

    /// A kept value is read where it lies and dropped once, with its keeper. Turned red by a
    /// keeper that forgets its value, or one that drops it beside the drop of its field.
    #[test]
    fn a_kept_value_is_dropped_once_with_its_keeper() {
        let drops = Cell::new(0);
        let kept = [(); 2].map(|()| OneDrop(ManuallyDrop::new(Counted(&drops))));
        assert_eq!(kept[0].get().0.get(), 0, "CONTROL: nothing dropped yet");
        drop(kept);
        assert_eq!(drops.get(), 2);
    }
}
