// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The order a table's ids are found by: the places of its rows, a byte each, the shorter id first
//! and those of one length by their bytes. The build makes it of the table, and a reader halves it.

use core::cmp::Ordering;

/// Whether `id` comes before `other` in the order.
const fn comes_before(id: &[u8], other: &[u8]) -> bool {
    if id.len() != other.len() {
        return id.len() < other.len();
    }
    let (mut own, mut others) = (id, other);
    while let ([byte, own_rest @ ..], [other, others_rest @ ..]) = (own, others) {
        if *byte != *other {
            return *byte < *other;
        }
        own = own_rest;
        others = others_rest;
    }
    false
}

/// The places of `ids` in their order. Each is that of the least id past the one before it, so the
/// order holds as it is made; more ids than a byte has places for, or one id twice, fails to
/// compile.
pub(crate) const fn order_of<const N: usize>(ids: &[&[u8]; N]) -> [u8; N] {
    assert!(
        N <= 1 << u8::BITS,
        "a row's place is past what a byte holds"
    );
    let mut order = [0u8; N];
    let mut room: &mut [u8] = &mut order;
    let mut last: Option<&[u8]> = None;
    while let [slot, after @ ..] = room {
        let mut least: Option<(usize, &[u8])> = None;
        let mut at = 0usize;
        let mut rest: &[&[u8]] = ids;
        while let [id, tail @ ..] = rest {
            let is_past = match last {
                Some(last) => comes_before(last, id),
                None => true,
            };
            let is_least = match least {
                Some((_, least)) => comes_before(id, least),
                None => true,
            };
            if is_past && is_least {
                least = Some((at, id));
            }
            at = at.saturating_add(1);
            rest = tail;
        }
        assert!(least.is_some(), "two rows of a table bear one id");
        if let Some((at, id)) = least {
            // Under the count of rows, which the assertion above bounds.
            *slot = at as u8;
            last = Some(id);
        }
        room = after;
    }
    order
}

/// The place `order` holds that `row` answers `Equal` for, each step halving what is left: `row` is
/// handed a place and answers how its id lies to the one asked for, or `None` for a place its table
/// has no row at.
// Not the slice's own search, which goes on to the end past the row it has found.
#[inline]
pub(crate) fn halve(order: &[u8], row: impl Fn(usize) -> Option<Ordering>) -> Option<usize> {
    let mut rest = order;
    while let (before, [place, after @ ..]) = rest.split_at_checked(rest.len() / 2)? {
        let place = usize::from(*place);
        match row(place)? {
            Ordering::Equal => return Some(place),
            Ordering::Greater => rest = before,
            Ordering::Less => rest = after,
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The order of ids is by their length and then their bytes, and each is found by it at its own
    /// place, while one that is none of them, before all, between two or after all, is not. Turned
    /// red by an order of the bytes alone, or by a step that keeps the wrong half.
    #[test]
    fn an_id_is_found_by_the_order_at_its_own_place_alone() {
        const IDS: [&[u8]; 5] = [b"bb", b"a", b"ccc", b"ba", b"c"];
        const ORDER: [u8; 5] = order_of(&IDS);
        assert_eq!(ORDER, [1, 4, 3, 0, 2]);
        let find = |asked: &[u8]| {
            halve(&ORDER, |place| {
                let id = IDS.get(place)?;
                Some(id.len().cmp(&asked.len()).then_with(|| (*id).cmp(asked)))
            })
        };
        for (place, id) in IDS.iter().enumerate() {
            assert_eq!(find(id), Some(place));
        }
        for other in ["", "A", "b", "d", "ab", "bc", "ccd", "aaaa"] {
            assert_eq!(find(other.as_bytes()), None, "{other}");
        }
        assert_eq!(halve(&[], |_| Some(Ordering::Equal)), None);
        assert_eq!(halve(&ORDER, |_| None), None, "a place with no row");
    }

    /// One id twice has no order.
    #[test]
    #[should_panic(expected = "two rows of a table bear one id")]
    fn one_id_twice_has_no_order() {
        order_of(&[b"a".as_slice(), b"b", b"a"]);
    }
}
