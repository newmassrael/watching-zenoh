// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! [`Lent`], a slot of one thread that names a value a frame lends it for the length of a call, so a
//! structure that outlives that frame can reach the value while it stands and never after it.
//!
//! A borrow the structure held would need the frame's lifetime in its type, and a value moved into
//! it would lie in every frame that makes it, whether or not anything is lent.

use core::cell::Cell;
use core::ptr::NonNull;

/// The slot: a name of a value while a [`Lent::lend`] stands, and nothing else.
///
/// Of one thread alone (it is neither `Send` nor `Sync`), which is what lets [`Lent::with`] hand out
/// the value it names: the one frame that can take the name back is below the caller's.
pub struct Lent<T> {
    at: Cell<Option<NonNull<T>>>,
}

impl<T> Lent<T> {
    /// A slot that names nothing.
    pub const fn none() -> Self {
        Self {
            at: Cell::new(None),
        }
    }

    /// Whether a value is named.
    pub fn is_lent(&self) -> bool {
        self.at.get().is_some()
    }

    /// Name `value` while `f` runs. What the slot named before it is named again after, however `f`
    /// ends.
    #[inline]
    pub fn lend<R>(&self, value: &T, f: impl FnOnce() -> R) -> R {
        /// Names again what the slot named, as the lending frame ends.
        struct Back<'a, T>(&'a Cell<Option<NonNull<T>>>, Option<NonNull<T>>);
        impl<T> Drop for Back<'_, T> {
            fn drop(&mut self) {
                self.0.set(self.1);
            }
        }
        let _back = Back(&self.at, self.at.replace(Some(NonNull::from(value))));
        f()
    }

    /// `f` of the value named, `None` where none is.
    #[inline]
    pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> Option<R> {
        self.at.get().map(|at| {
            // SAFETY: a name is set by a `lend` that borrows the value until it has set back what was
            // there, and it is set back before that frame ends. The slot is of one thread, so this call
            // is made from inside that `lend`'s `f`, below its frame, and returns before it. The
            // reference does not leave `f`.
            f(unsafe { at.as_ref() })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::Lent;
    use core::cell::Cell;

    /// A value is named while it is lent and by no look after, a write through the name is the
    /// lender's, and a lend made inside another gives the outer name back. Turned red by a name kept
    /// past its lend, or by an inner lend that leaves the slot naming nothing.
    #[test]
    fn a_value_is_named_for_the_length_of_its_lend() {
        let slot: Lent<Cell<u32>> = Lent::none();
        assert!(
            !slot.is_lent() && slot.with(Cell::get).is_none(),
            "CONTROL: nothing"
        );
        let outer = Cell::new(1);
        slot.lend(&outer, || {
            let inner = Cell::new(10);
            slot.lend(&inner, || {
                assert_eq!(slot.with(|at| at.replace(11)), Some(10))
            });
            assert_eq!(inner.get(), 11, "the write is the lender's");
            assert_eq!(slot.with(Cell::get), Some(1), "the outer name again");
        });
        assert!(!slot.is_lent(), "gone with its lend");
    }

    /// A lend left by a panic takes its name back as well.
    #[test]
    fn a_lend_left_by_a_panic_leaves_no_name() {
        let slot: Lent<u32> = Lent::none();
        let lent = 7;
        let left = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            slot.lend(&lent, || panic!("left"));
        }));
        assert!(left.is_err(), "CONTROL: it panicked");
        assert!(!slot.is_lent(), "gone with its lend");
    }
}
