// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Where the ids of a table lie, and the one search of a table by an id.
//!
//! A table keeps its ids in one text, so no row holds an address the loader of a shared library
//! would write. An id is then three numbers ([`IdAt`]): where it lies in that text, how long it is
//! and the place of its row. The build makes them, and [`place_of`] is the search of every table:
//! the policies, the limits, the profiles and the members a document may state.

/// One id of a table: where it lies in the text of the table's ids, how long it is, and the place
/// of its row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IdAt {
    at: u16,
    len: u8,
    place: u8,
}

impl IdAt {
    /// A row not yet placed. It is the empty id at the text's start.
    pub const NONE: Self = Self {
        at: 0,
        len: 0,
        place: 0,
    };

    /// The id of the row at `place`: the `len` bytes at `at` of the text. One past what the row
    /// counts fails to compile.
    pub const fn new(at: usize, len: usize, place: usize) -> Self {
        assert!(
            at <= u16::MAX as usize && len <= u8::MAX as usize && place <= u8::MAX as usize,
            "an id lies past what a row counts"
        );
        Self {
            at: at as u16,
            len: len as u8,
            place: place as u8,
        }
    }

    /// The bytes of the id in `text`, the text of its table's ids; `None` where that ends before
    /// it.
    pub fn of_text(self, text: &[u8]) -> Option<&[u8]> {
        let at = usize::from(self.at);
        text.get(at..at.saturating_add(usize::from(self.len)))
    }
}

/// The place of the row whose id is `id`, of the ids `ids` of `text`. Those of another length are
/// passed over by the byte of their row that holds it.
// One body for every table, rather than the walk copied into each reader.
#[inline(never)]
pub fn place_of(text: &[u8], ids: &[IdAt], id: &[u8]) -> Option<usize> {
    let held = ids.iter().find(|held| {
        let at = usize::from(held.at);
        usize::from(held.len) == id.len() && text.get(at..at.saturating_add(id.len())) == Some(id)
    })?;
    Some(usize::from(held.place))
}

/// Whether `text` starts with `id` and ends it there: with a byte no id has, or no more text.
const fn starts_with_id(text: &[u8], id: &[u8]) -> bool {
    let (mut text, mut id) = (text, id);
    loop {
        match (text, id) {
            ([], []) => return true,
            ([after, ..], []) => return *after < b' ',
            ([byte, text_rest @ ..], [want, id_rest @ ..]) if *byte == *want => {
                text = text_rest;
                id = id_rest;
            }
            _ => return false,
        }
    }
}

/// The ids of a table by their places: `ids`, in the table's order, as `text` holds them, each at
/// the start of a part of its own. The parts of the text are apart by NULs, and what a part holds
/// past its id starts with a byte under a space, as the length of a policy's value does. An id its
/// part does not start with fails to compile.
pub const fn ids_in<const N: usize>(text: &str, ids: &[&str; N]) -> [IdAt; N] {
    let mut placed = [IdAt::NONE; N];
    let mut room: &mut [IdAt] = &mut placed;
    let mut rest: &[&str] = ids;
    let mut ahead = text.as_bytes();
    let mut place = 0usize;
    while let ([slot, after @ ..], [id, tail @ ..]) = (room, rest) {
        while let [0, more @ ..] = ahead {
            ahead = more;
        }
        assert!(
            !id.is_empty() && starts_with_id(ahead, id.as_bytes()),
            "a table's text does not hold its ids in its order"
        );
        *slot = IdAt::new(text.len().saturating_sub(ahead.len()), id.len(), place);
        while let [1..=u8::MAX, more @ ..] = ahead {
            ahead = more;
        }
        place = place.saturating_add(1);
        room = after;
        rest = tail;
    }
    placed
}

/// One more than the longest id an order is made of.
const LENGTHS: usize = 48;

/// The ids of a table of `N` rows, the shorter first, and where those of each length begin: what a
/// table of many rows is searched by, as few ids are as long as the one asked for.
pub(crate) struct IdOrder<const N: usize> {
    ids: [IdAt; N],
    /// How many ids are shorter than each length: where those of it begin in `ids`.
    shorter: [u8; LENGTHS],
}

impl<const N: usize> IdOrder<N> {
    /// The order of `ids`, the ids of a table in its order, which `text` holds ([`ids_in`]). One id
    /// twice, more ids than a byte counts and an id with no length past its own in [`LENGTHS`] fail
    /// to compile.
    pub(crate) const fn of(text: &str, ids: &[&str; N]) -> Self {
        assert!(
            N <= u8::MAX as usize,
            "a table has more rows than a byte counts"
        );
        let placed = ids_in(text, ids);
        let mut order = [IdAt::NONE; N];
        let mut shorter = [0u8; LENGTHS];
        let mut free: &mut [IdAt] = &mut order;
        let mut room: &mut [u8] = &mut shorter;
        let mut len = 0usize;
        while let [slot, after @ ..] = room {
            *slot = N.saturating_sub(free.len()) as u8;
            let mut rest: &[IdAt] = &placed;
            while let [id, tail @ ..] = rest {
                assert!(
                    (id.len as usize) < LENGTHS.saturating_sub(1),
                    "an id is longer than an order has room for"
                );
                if id.len as usize == len {
                    assert!(
                        !names_any(text, tail, *id),
                        "two rows of a table bear one id"
                    );
                    if let [cell, more @ ..] = free {
                        *cell = *id;
                        free = more;
                    }
                }
                rest = tail;
            }
            len = len.saturating_add(1);
            room = after;
        }
        Self {
            ids: order,
            shorter,
        }
    }

    /// The ids that are `len` bytes long.
    #[inline]
    fn of_length(&self, len: usize) -> &[IdAt] {
        let past = self.shorter.get(len.wrapping_add(1));
        let Some((from, to)) = self.shorter.get(len).zip(past) else {
            return &[];
        };
        let run = usize::from(*from)..usize::from(*to);
        self.ids.get(run).unwrap_or_default()
    }

    /// The place of the row whose id is `id`, `text` the one the order was made of.
    #[inline]
    pub(crate) fn place(&self, text: &str, id: &[u8]) -> Option<usize> {
        place_of(text.as_bytes(), self.of_length(id.len()), id)
    }
}

/// Whether one of `others` is the id `id`, all of them in `text`.
const fn names_any(text: &str, others: &[IdAt], id: IdAt) -> bool {
    let mut rest = others;
    while let [other, tail @ ..] = rest {
        if other.len == id.len && same(cut(text, *other), cut(text, id)) {
            return true;
        }
        rest = tail;
    }
    false
}

/// The bytes of `id` in `text`.
const fn cut(text: &str, id: IdAt) -> &[u8] {
    let Some((_, from)) = text.as_bytes().split_at_checked(id.at as usize) else {
        return &[];
    };
    match from.split_at_checked(id.len as usize) {
        Some((id, _)) => id,
        None => &[],
    }
}

/// Whether `a` and `b` are the same bytes, in a constant.
const fn same(a: &[u8], b: &[u8]) -> bool {
    let (mut a, mut b) = (a, b);
    loop {
        match (a, b) {
            ([], []) => return true,
            ([x, a_rest @ ..], [y, b_rest @ ..]) if *x == *y => {
                a = a_rest;
                b = b_rest;
            }
            _ => return false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The ids of a table, each in a part that goes on past it, but for the last.
    const TEXT: &str = "bb\x03off\0a\0ccc\x02on\0ba\0c";
    const IDS: [&str; 5] = ["bb", "a", "ccc", "ba", "c"];

    /// Each id is found at its own row's place, by the ids of the table and by its order, while one
    /// that is none of them is not: a part of an id, more than it, what its part goes on with, and
    /// none at all. Turned red by a search that asks the length or the bytes alone, or by a place
    /// counted in the order of the lengths.
    #[test]
    fn an_id_is_found_by_the_order_at_its_own_place_alone() {
        const PLACED: [IdAt; 5] = ids_in(TEXT, &IDS);
        const ORDER: IdOrder<5> = IdOrder::of(TEXT, &IDS);
        for (place, id) in IDS.iter().enumerate() {
            let id = id.as_bytes();
            assert_eq!(place_of(TEXT.as_bytes(), &PLACED, id), Some(place));
            assert_eq!(ORDER.place(TEXT, id), Some(place));
        }
        for other in ["", "A", "b", "d", "ab", "bc", "ccd", "aaaa", "off", "on"] {
            let id = other.as_bytes();
            assert_eq!(place_of(TEXT.as_bytes(), &PLACED, id), None, "{other}");
            assert_eq!(ORDER.place(TEXT, id), None, "{other}");
        }
        assert_eq!(place_of(TEXT.as_bytes(), &[], b"a"), None);
        assert_eq!(place_of(b"", &PLACED, b"a"), None, "a text too short");
    }

    /// The rows of each length are found together, in the order of the table, and a length no row
    /// has, one of none and one past every id have none. Turned red by a run that begins at the
    /// rows of the length before, or takes those of the one after.
    #[test]
    fn the_rows_of_a_length_are_found_together() {
        const ORDER: IdOrder<5> =
            IdOrder::of("bb\0a\0dddd\0ba\0c\0", &["bb", "a", "dddd", "ba", "c"]);
        for (len, places) in [
            (0, &[][..]),
            (1, &[1, 4]),
            (2, &[0, 3]),
            (3, &[]),
            (4, &[2]),
            (5, &[]),
            (LENGTHS - 1, &[]),
            (LENGTHS, &[]),
            (usize::MAX, &[]),
        ] {
            let found = ORDER.of_length(len).iter().map(|id| id.place);
            assert!(found.eq(places.iter().copied()), "{len}");
        }
    }

    /// A text that begins with a NUL, as the limits' does, holds its first id past it.
    #[test]
    fn the_first_id_lies_past_the_texts_first_nul() {
        assert_eq!(
            ids_in("\0one\0two\0", &["one", "two"]),
            [IdAt::new(1, 3, 0), IdAt::new(5, 3, 1)]
        );
    }

    /// One id twice has no order.
    #[test]
    #[should_panic(expected = "two rows of a table bear one id")]
    fn one_id_twice_has_no_order() {
        IdOrder::of("a\0b\0a\0", &["a", "b", "a"]);
    }

    /// An id its part only starts with is not the table's. Turned red by a table that takes a
    /// longer id for it.
    #[test]
    #[should_panic(expected = "a table's text does not hold its ids in its order")]
    fn an_id_a_longer_one_begins_with_is_not_placed() {
        ids_in("one\0twofold\0", &["one", "two"]);
    }
}
