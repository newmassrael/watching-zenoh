// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The tables the doors that hand out a `'static` C string answer from.
//!
//! The names are Rust string literals with no NUL after them, so a door that hands one to C needs a
//! copy that has one. The table holds every copy in place, in arrays sized from the `const` lists
//! the names come from, so a door answers without allocating and has no way to fail: a name is
//! read with checked indices and a missing one is NULL, the end of the walk a caller already reads.

use std::ffi::c_char;

/// How many names `lists` hold together.
pub(crate) const fn names_in(lists: &[&[&str]]) -> usize {
    let mut count = 0;
    let mut list = 0;
    while list < lists.len() {
        count += lists[list].len();
        list += 1;
    }
    count
}

/// How many bytes the names of `lists` take with a NUL after each.
pub(crate) const fn nul_terminated_len(lists: &[&[&str]]) -> usize {
    let mut bytes = 0;
    let mut list = 0;
    while list < lists.len() {
        let mut name = 0;
        while name < lists[list].len() {
            bytes += lists[list][name].len() + 1;
            name += 1;
        }
        list += 1;
    }
    bytes
}

/// Whether no name of `lists` holds a NUL, which would end its C string early. Held by a `const`
/// assertion beside each table, so a list that broke it does not compile.
pub(crate) const fn holds_no_nul(lists: &[&[&str]]) -> bool {
    let mut list = 0;
    while list < lists.len() {
        let mut name = 0;
        while name < lists[list].len() {
            let bytes = lists[list][name].as_bytes();
            let mut at = 0;
            while at < bytes.len() {
                if bytes[at] == 0 {
                    return false;
                }
                at += 1;
            }
            name += 1;
        }
        list += 1;
    }
    true
}

/// Up to `COUNT` names in `BYTES` bytes, each followed by a NUL.
pub(crate) struct NulNames<const BYTES: usize, const COUNT: usize> {
    bytes: [u8; BYTES],
    /// Where each held name starts in `bytes`.
    starts: [usize; COUNT],
    held: usize,
}

impl<const BYTES: usize, const COUNT: usize> NulNames<BYTES, COUNT> {
    /// `names` in order, as many as the table has room for. A table is sized from the `const`
    /// list its names are drawn from, so it holds all of them; a name past its room is not held,
    /// and the door's walk ends before it rather than at a wrong name.
    pub(crate) fn of<'a>(names: impl IntoIterator<Item = &'a str>) -> Self {
        let mut table = Self {
            bytes: [0; BYTES],
            starts: [0; COUNT],
            held: 0,
        };
        let mut at = 0usize;
        for name in names {
            let Some(after) = at
                .checked_add(name.len())
                .and_then(|nul| nul.checked_add(1))
            else {
                break;
            };
            let (Some(start), Some(room)) = (
                table.starts.get_mut(table.held),
                table.bytes.get_mut(at..after),
            ) else {
                break;
            };
            *start = at;
            // The last byte of the room is not written: it keeps the NUL the table was made with.
            for (slot, byte) in room.iter_mut().zip(name.as_bytes()) {
                *slot = *byte;
            }
            table.held += 1;
            at = after;
        }
        table
    }

    /// The C string of name `index`, or NULL past the last name held.
    pub(crate) fn get(&self, index: usize) -> *const c_char {
        if index >= self.held {
            return std::ptr::null();
        }
        self.starts
            .get(index)
            .and_then(|&start| self.bytes.get(start..))
            .map_or(std::ptr::null(), |name| name.as_ptr().cast())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CStr;

    const LISTS: &[&[&str]] = &[&["tcp", "udp"], &[], &["unixsock-stream"]];

    fn name<const B: usize, const C: usize>(table: &NulNames<B, C>, index: usize) -> Option<&str> {
        let ptr = table.get(index);
        // SAFETY: a non-null answer points into the table, at a name followed by a NUL.
        (!ptr.is_null()).then(|| {
            unsafe { CStr::from_ptr(ptr) }
                .to_str()
                .unwrap_or("<not UTF-8>")
        })
    }

    #[test]
    fn the_sizes_of_the_lists_count_each_name_with_its_nul() {
        assert_eq!(names_in(LISTS), 3);
        assert_eq!(nul_terminated_len(LISTS), 4 + 4 + 16);
        assert_eq!(names_in(&[]), 0);
        assert_eq!(nul_terminated_len(&[]), 0);
    }

    #[test]
    fn a_name_that_holds_a_nul_is_found() {
        assert!(holds_no_nul(LISTS));
        assert!(!holds_no_nul(&[&["tcp"], &["u\0dp"]]));
    }

    #[test]
    fn a_table_hands_each_name_in_order_and_null_past_the_last() {
        let table = NulNames::<{ nul_terminated_len(LISTS) }, { names_in(LISTS) }>::of(
            LISTS.iter().flat_map(|list| list.iter().copied()),
        );
        assert_eq!(name(&table, 0), Some("tcp"));
        assert_eq!(name(&table, 1), Some("udp"));
        assert_eq!(name(&table, 2), Some("unixsock-stream"));
        assert_eq!(name(&table, 3), None);
        assert_eq!(name(&table, usize::MAX), None);
    }

    #[test]
    fn a_table_short_of_room_holds_the_names_before_the_one_that_does_not_fit() {
        // Room in bytes for "tcp\0udp\0" only: the long third name does not fit, nor one after it.
        let by_bytes = NulNames::<8, 4>::of(["tcp", "udp", "unixsock-stream", "ws"]);
        assert_eq!(name(&by_bytes, 1), Some("udp"));
        assert_eq!(name(&by_bytes, 2), None);
        assert_eq!(name(&by_bytes, 3), None);
        // Room in bytes, but for one name only.
        let by_count = NulNames::<64, 1>::of(["tcp", "udp"]);
        assert_eq!(name(&by_count, 0), Some("tcp"));
        assert_eq!(name(&by_count, 1), None);
        let empty = NulNames::<0, 0>::of(["tcp"]);
        assert_eq!(name(&empty, 0), None);
    }
}
