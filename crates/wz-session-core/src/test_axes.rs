// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The values a writer's exhaustive test walks on each of its axes.
//!
//! The native run walks every value of every axis: it is the proof that two writers write the same
//! bytes for every combination. Under Miri the same test walks, on an axis of numbers the wire
//! writes as VLE, the values on each side of every width edge the axis holds and one value of
//! each width it holds with no edge, and on every other axis its first value: the proof there is
//! that the writers' memory accesses are sound, which one value of each width reaches as the whole
//! axis does, at a cost the interpreter can pay. Both runs read the one axis the test names, so
//! the reduced axis is always made of the full one's values.

use alloc::vec::Vec;
use wz_codecs::vle::zint_len;

/// Every value of `full` natively; under Miri the values of `full` whose VLE width (of
/// `number(value)`) differs from a neighbour's, and the first value of each width none of those
/// is of.
pub(crate) fn across_widths<T: Copy>(full: &[T], number: impl Fn(T) -> u64) -> Vec<T> {
    if !cfg!(miri) {
        return full.to_vec();
    }
    let at_an_edge = |value: u64| {
        let width = zint_len(value);
        value
            .checked_sub(1)
            .is_some_and(|below| zint_len(below) != width)
            || value
                .checked_add(1)
                .is_some_and(|above| zint_len(above) != width)
    };
    let mut walked: Vec<T> = full
        .iter()
        .copied()
        .filter(|value| at_an_edge(number(*value)))
        .collect();
    for value in full.iter().copied() {
        let width = zint_len(number(value));
        if !walked.iter().any(|held| zint_len(number(*held)) == width) {
            walked.push(value);
        }
    }
    walked
}

/// Every value of `full` natively; under Miri its first.
pub(crate) fn first_of<T: Copy>(full: &[T]) -> Vec<T> {
    if cfg!(miri) {
        full.iter().copied().take(1).collect()
    } else {
        full.to_vec()
    }
}

#[cfg(test)]
mod tests {
    use super::{across_widths, first_of};

    /// The native run walks the whole axis, whatever it holds. Turned red by a reduction that
    /// reaches the native run.
    #[cfg(not(miri))]
    #[test]
    fn the_native_run_walks_every_value() {
        let full = [0u64, 1, 127, 128, 300, 16_383, 16_384, 65_535];
        assert_eq!(across_widths(&full, |value| value), full.to_vec());
        assert_eq!(first_of(&full), full.to_vec());
    }

    /// Under Miri an axis keeps both sides of each width edge it holds and one value of each
    /// width with no edge in it, and another axis its first value. Turned red by a reduction that
    /// drops a width or keeps one side of an edge alone.
    #[cfg(miri)]
    #[test]
    fn miri_walks_each_width_edge_and_each_width() {
        let ids = [0u64, 1, 127, 128, 300, 16_383, 16_384, 65_535];
        assert_eq!(
            across_widths(&ids, |value| value),
            [127, 128, 16_383, 16_384].to_vec()
        );
        let rids = [0u64, 1, 300, u64::from(u32::MAX)];
        assert_eq!(
            across_widths(&rids, |value| value),
            [0, 300, u64::from(u32::MAX)].to_vec()
        );
        assert_eq!(first_of(&ids), [0].to_vec());
    }
}
