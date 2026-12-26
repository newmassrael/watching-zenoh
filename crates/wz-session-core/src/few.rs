// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A list of a few values, which takes nothing of the heap while it holds no more than the count its
//! type names.
//!
//! What is made and dropped within one call and is of a few entries nearly always (the regions a
//! declaration moves, the faces a session holds as it becomes a node) is held so: the entries past
//! the first `N` are kept in a `Vec`, so a longer list is no error and only costs what a `Vec` does.

use alloc::vec::Vec;

/// Values in the order they were pushed, the first `N` of them in the list itself.
pub struct Few<T, const N: usize> {
    first: [Option<T>; N],
    /// The entries of `first` a value was ever put in: one [`Self::retain`] let go of stays empty,
    /// so that a value pushed after it comes after every one pushed before.
    used: usize,
    rest: Vec<T>,
}

impl<T, const N: usize> Default for Few<T, N> {
    fn default() -> Self {
        Self {
            first: [const { None }; N],
            used: 0,
            rest: Vec::new(),
        }
    }
}

impl<T, const N: usize> Few<T, N> {
    /// Put `value` after the last.
    pub fn push(&mut self, value: T) {
        match self.first.get_mut(self.used) {
            Some(entry) => {
                *entry = Some(value);
                self.used = self.used.saturating_add(1);
            }
            None => self.rest.push(value),
        }
    }

    /// The values, in the order they were pushed.
    pub fn iter(&self) -> impl Iterator<Item = &T> + '_ {
        self.first.iter().flatten().chain(self.rest.iter())
    }

    /// Let go of each value `keep` does not answer for, asked in the order they were pushed.
    pub fn retain(&mut self, mut keep: impl FnMut(&T) -> bool) {
        for entry in &mut self.first {
            if entry.as_ref().is_some_and(|value| !keep(value)) {
                *entry = None;
            }
        }
        self.rest.retain(keep);
    }
}

impl<T, const N: usize> FromIterator<T> for Few<T, N> {
    fn from_iter<I: IntoIterator<Item = T>>(values: I) -> Self {
        let mut few = Self::default();
        for value in values {
            few.push(value);
        }
        few
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The values keep their order in the list itself and past it, and the heap is asked for past
    /// it alone. Turned red by a value pushed before one that is held, and by a list that grows
    /// before its own room is spent.
    #[test]
    fn values_keep_their_order_in_the_list_and_past_it() {
        let mut few: Few<usize, 4> = Few::default();
        assert_eq!(few.iter().count(), 0);
        for n in 0..12 {
            few.push(n);
            assert!(few.iter().copied().eq(0..=n), "after {n}");
            assert_eq!(few.rest.capacity() == 0, n < 4, "the heap after {n}");
        }
        let collected: Few<usize, 4> = (0..5).collect();
        assert!(collected.iter().copied().eq(0..5));
    }

    /// What is let go of leaves the order of the others and of what is pushed after it. Turned red
    /// by a freed entry given to a later value, or by a part of the list `retain` does not ask of.
    #[test]
    fn what_is_let_go_of_leaves_the_order_of_the_others() {
        let mut few: Few<usize, 4> = (0..6).collect();
        few.retain(|n| n % 2 == 1);
        assert!(few.iter().copied().eq([1, 3, 5]));
        few.push(7);
        assert!(few.iter().copied().eq([1, 3, 5, 7]));
    }
}
