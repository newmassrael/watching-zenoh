// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! VALUES A DOCUMENT NAMES, in the order it states them, each found by its name.
//!
//! The names are one text, each ended by `END`, so a list is two allocations however many names
//! it has and one body looks a name up whatever it names.

use alloc::string::String;
use alloc::vec::Vec;

use wz_session_core::bounded::{push_heap_row, push_heap_text, CapacityFull};

/// What ends a name: a character none has, as a name is letters, digits, `_`, `-` and `.`.
const END: &str = "\0";

/// Values, each with a name no other has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Named<T> {
    names: String,
    values: Vec<T>,
}

impl<T> Named<T> {
    /// No value.
    pub(crate) const NONE: Self = Self {
        names: String::new(),
        values: Vec::new(),
    };

    /// Call `value` by the texts of `name`, one after another. `false` when an earlier value is
    /// called that already: the list is then not one to look a name up in, nor is it once the heap
    /// had no room for the value or its name.
    pub(crate) fn push(&mut self, name: &[&str], value: T) -> Result<bool, CapacityFull<()>> {
        push_heap_row(&mut self.values, value).map_err(|_| CapacityFull(()))?;
        push_name(&mut self.names, name)
    }

    /// The values, without their names.
    #[inline]
    pub fn values(&self) -> &[T] {
        &self.values
    }

    /// The value last pushed.
    pub(crate) fn last_mut(&mut self) -> Option<&mut T> {
        self.values.last_mut()
    }

    /// Where the value called `name` stands.
    pub fn position(&self, name: &str) -> Option<usize> {
        position_in(&self.names, name)
    }

    /// The value called `name`.
    pub fn get(&self, name: &str) -> Option<&T> {
        self.values.get(self.position(name)?)
    }

    /// What the value at `at` is called; empty past the last one.
    pub fn name(&self, at: usize) -> &str {
        name_at(&self.names, at)
    }

    /// Each value with its name.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &T)> {
        self.names.split_terminator(END).zip(&self.values)
    }
}

impl Named<u64> {
    /// What the first number that is `value` is called.
    pub fn called(&self, value: u64) -> Option<&str> {
        let at = self.values.iter().position(|v| *v == value)?;
        Some(self.name(at))
    }
}

/// Put the texts of `name` behind `names` as one name. `false` when that name was there.
#[inline(never)]
fn push_name(names: &mut String, name: &[&str]) -> Result<bool, CapacityFull<()>> {
    let start = names.len();
    for text in name {
        push_heap_text(names, text)?;
    }
    let (earlier, added) = names.split_at_checked(start).unwrap_or_default();
    let is_new = position_in(earlier, added).is_none();
    push_heap_text(names, END)?;
    Ok(is_new)
}

/// Where `name` stands among `names`.
#[inline(never)]
fn position_in(names: &str, name: &str) -> Option<usize> {
    names.split_terminator(END).position(|other| other == name)
}

/// The name at `at` of `names`.
#[inline(never)]
fn name_at(names: &str, at: usize) -> &str {
    names.split_terminator(END).nth(at).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::Named;

    /// A value is found by its whole name and by no part of one, and a number by its first name.
    /// Turned red by names that run into each other, or by the end of one read as an empty name.
    #[test]
    fn a_value_is_found_by_its_whole_name() {
        let mut named = Named::NONE;
        assert_eq!((named.position(""), named.get("a")), (None, None));
        assert!(matches!(named.push(&["ab"], 1), Ok(true)));
        assert!(matches!(named.push(&["ab", ".", "c"], 2), Ok(true)));
        assert!(matches!(named.push(&["b"], 1), Ok(true)));
        assert_eq!(named.values(), [1, 2, 1]);
        for (name, value) in [("ab", Some(&1)), ("ab.c", Some(&2)), ("b", Some(&1))] {
            assert_eq!(named.get(name), value, "{name}");
        }
        for name in ["", "a", "c", "ab.", "ab\0", "ab\0ab.c"] {
            assert_eq!(named.position(name), None, "{name:?}");
        }
        assert_eq!(
            (named.called(1), named.called(2)),
            (Some("ab"), Some("ab.c"))
        );
        assert_eq!(named.called(3), None);
        assert_eq!((named.name(2), named.name(3)), ("b", ""));
        let all: Vec<_> = named.iter().collect();
        assert_eq!(all, [("ab", &1), ("ab.c", &2), ("b", &1)]);
    }

    /// Turned red by a name an earlier value has taken for a new one.
    #[test]
    fn a_name_is_given_once() {
        let mut named = Named::NONE;
        assert!(matches!(named.push(&["a", ".", "b"], 1), Ok(true)));
        assert!(matches!(named.push(&["a"], 2), Ok(true)));
        assert!(matches!(named.push(&["a.b"], 3), Ok(false)));
        assert_eq!(named.name(2), "a.b");
        if let Some(last) = named.last_mut() {
            *last = 4;
        }
        assert_eq!(named.values(), [1, 2, 4]);
    }
}
