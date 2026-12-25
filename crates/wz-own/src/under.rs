// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A child's reference to the value it lies under ([`Under`]), which counts nothing: what a child
//! placed in its parent's places reads the parent by, where a count would make a cycle the parent's
//! last holder never reaches. The parent's last holder retires every such child before the parent's
//! value goes, so no `Under` outlives what it names (invariant I12 of docs/design/own-kernel.md):
//! a parent says how by [`RetiresFirst`], which its last holder runs while the value stands whole.

use core::ops::Deref;
use core::ptr::NonNull;

/// A child's reference to its parent, one pointer that counts nothing: read as `&T`, valid for as
/// long as the child that holds it, since the parent retires the child before it goes.
pub struct Under<T> {
    parent: NonNull<T>,
}

impl<T> Under<T> {
    /// The reference a child the parent at `parent` places is made with.
    ///
    /// # Safety
    /// `parent` is a live `T`, read through shared references alone while this or a copy of it
    /// stands, and every holder of this or a copy is retired (dropped, and nothing of it run again)
    /// before the parent's value is dropped or moved: the parent's last holder retires its children
    /// first.
    pub const unsafe fn of(parent: NonNull<T>) -> Self {
        Self { parent }
    }

    /// The parent's place.
    pub const fn as_ptr(&self) -> NonNull<T> {
        self.parent
    }
}

impl<T> Clone for Under<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Under<T> {}

impl<T> Deref for Under<T> {
    type Target = T;

    fn deref(&self) -> &T {
        // SAFETY: the parent stands while its child does, and is read shared (`Under::of`).
        unsafe { self.parent.as_ref() }
    }
}

/// A parent whose children read it through [`Under`]: its last holder runs
/// [`Self::retire_children`] at no holder left, through a shared reference to the value, before the
/// value is dropped. A child's reads then end while the parent stands whole and no one holds a
/// unique reference to it, which a retiring walk run inside the parent's own drop, through its
/// `&mut self`, would not give: a child's read through its `Under` there is a read past a unique
/// reference the drop holds. With no holder left, no reach takes one meanwhile.
pub trait RetiresFirst {
    /// Retire every child that holds an [`Under`] of this value: drop it, and run nothing of it
    /// again. Nothing it runs takes a count of this value: a reach is refused at no holder, and a
    /// take by the count's pointer would hold a value about to go.
    fn retire_children(&self);

    /// Whether the value stands on past its last holder, asked once its children are retired: what
    /// it still has under way ends it then, dropping it as its last holder would have, and nothing
    /// takes a count of it meanwhile. The provided form ends with its last holder.
    fn stands_on(&self) -> bool {
        false
    }
}

// SAFETY: an `Under` hands out `&T` alone, so it is sent and shared where `&T` is: where `T` is
// `Sync`.
unsafe impl<T: Sync> Send for Under<T> {}
// SAFETY: as `Send`.
unsafe impl<T: Sync> Sync for Under<T> {}

#[cfg(all(test, not(loom)))]
mod tests {
    use super::*;
    use crate::{DynCount, Owed};

    /// What a parent's last holder runs in this test: nothing.
    unsafe fn nothing(_count: NonNull<DynCount>) {}

    /// A child's reference reads its parent and takes no count of it: the parent's count is its
    /// holders' alone, with or without children. Turned red by an `Under` that takes a count (the
    /// count reads 2) or reads another place.
    #[test]
    fn a_child_reads_its_parent_and_counts_nothing() {
        let parent = DynCount::new(nothing);
        let at = NonNull::from(&parent);
        // SAFETY: the parent's count of one holder, made just above, handed over once.
        let holder = unsafe { Owed::<DynCount>::from_raw(at) };
        // SAFETY: the child is dropped below, before the parent.
        let child = unsafe { Under::of(at) };
        let copy = child;
        assert_eq!(copy.holders(), 1, "no count taken by the child");
        assert_eq!(child.as_ptr(), at);
        assert_eq!(
            core::mem::size_of::<Under<DynCount>>(),
            core::mem::size_of::<usize>()
        );
        drop(holder);
        assert_eq!(parent.holders(), 0);
    }
}
