// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Where a session keeps the table of functions a behaviour's door states: empty until the door
//! states it, and from then on the table's address. A shared body that finds it empty has nothing of
//! that behaviour to do, and only the door names the table, so a program that never calls the door
//! links none of what the table holds. No lock of its own: the door states the table before it
//! leaves any work of the behaviour where another thread finds it.

use crate::atomic::{AtomicPtr, Ordering};

/// One behaviour's table of functions, once stated.
pub(super) struct Stated<T: 'static>(AtomicPtr<T>);

impl<T: 'static> Stated<T> {
    /// Nothing stated.
    pub(super) fn none() -> Self {
        Self(AtomicPtr::new(core::ptr::null_mut()))
    }

    /// State `table`. Stating it again changes nothing.
    pub(super) fn state(&self, table: &'static T) {
        self.0
            .store(core::ptr::from_ref(table).cast_mut(), Ordering::Release);
    }

    /// The table stated, if one was. A thread that sees it sees all that was written before it was
    /// stated.
    #[inline(always)]
    pub(super) fn get(&self) -> Option<&'static T> {
        // SAFETY: the word holds null or an address taken of a `&'static T` in `Self::state`, which
        // is never written through and outlives every reader.
        unsafe { self.0.load(Ordering::Acquire).as_ref() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static TABLE: u32 = 7;

    /// Turned red by a word that starts at a table, or by a read that gives another address than the
    /// one stated.
    #[test]
    fn a_table_is_found_only_once_it_is_stated() {
        let stated = Stated::<u32>::none();
        assert!(stated.get().is_none());
        stated.state(&TABLE);
        stated.state(&TABLE);
        assert!(stated
            .get()
            .is_some_and(|table| core::ptr::eq(table, &TABLE)));
    }
}
