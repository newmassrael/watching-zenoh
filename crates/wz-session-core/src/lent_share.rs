// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! How several divide a store of a fixed size: each has a floor of its own, and what lies past the
//! floors is lent, so that whoever asks first takes no whole store. The rule is the Dynamic Threshold of
//! Choudhury and Hahne (IEEE/ACM Transactions on Networking 6(2), 1998), which keeps no floor; the floor
//! is ours, and without it one that comes late finds none.

/// How much of what is free one of several that share it may take: no more than this many times what
/// stays free. A power of two from an eighth to eight, or nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Borrows {
    /// So many parts one may take,
    takes: u8,
    /// for so many that stay.
    leaves: u8,
}

impl Borrows {
    /// Nothing: each has its floor alone.
    pub const NONE: Self = Self {
        takes: 0,
        leaves: 1,
    };

    /// Two to the `power`, `None` for one outside -3 to 3.
    pub const fn times(power: i8) -> Option<Self> {
        let (takes, leaves) = match power {
            -3 => (1, 8),
            -2 => (1, 4),
            -1 => (1, 2),
            0 => (1, 1),
            1 => (2, 1),
            2 => (4, 1),
            3 => (8, 1),
            _ => return None,
        };
        Some(Self { takes, leaves })
    }
}

/// The most one may hold of a store of which it holds a `floor` of its own and `free` is lent to nobody,
/// what it borrowed itself counted as free: its floor, and so much of the rest that this is `borrows`
/// times what then stays free. So whoever asks first takes no whole store, and one more always finds
/// some.
pub const fn share(floor: u32, borrows: Borrows, free: u32) -> u32 {
    let takes = borrows.takes as u64;
    let parts = takes.saturating_add(borrows.leaves as u64);
    match (free as u64).saturating_mul(takes).checked_div(parts) {
        // A part of what is free, so it fits.
        Some(taken) => floor.saturating_add(taken as u32),
        None => floor,
    }
}

/// What is lent past the floors, whose sum is set apart from it.
#[derive(Clone, Copy, Debug)]
pub struct Pool {
    size: u32,
    lent: u32,
    borrows: Borrows,
}

impl Pool {
    /// `size` to lend, none of it lent.
    pub const fn new(size: u32, borrows: Borrows) -> Self {
        Self {
            size,
            lent: 0,
            borrows,
        }
    }

    /// What is lent to nobody.
    pub const fn free(&self) -> u32 {
        self.size.saturating_sub(self.lent)
    }

    /// The most one may hold that has `borrowed` so much past its `floor` ([`share`]).
    pub const fn most(&self, floor: u32, borrowed: u32) -> u32 {
        share(floor, self.borrows, self.free().saturating_add(borrowed))
    }

    /// What one of them borrows is now `now`, and was `before`.
    pub(crate) fn moves(&mut self, before: u32, now: u32) {
        self.lent = self.lent.saturating_sub(before).saturating_add(now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What one may borrow leaves of the store as much as `Borrows` says, for each value
    /// of it, and nothing but the floor for none.
    #[test]
    fn a_share_is_so_many_times_what_it_leaves() {
        assert_eq!(share(4, Borrows::NONE, 900), 4);
        for (power, taken) in [(-3, 100), (-1, 300), (0, 450), (1, 600), (3, 800)] {
            let borrows = Borrows::times(power).expect("in its range");
            assert_eq!(share(4, borrows, 900), 4 + taken, "2^{power}");
        }
        assert_eq!(Borrows::times(4), None);
        assert_eq!(Borrows::times(-4), None);
        let most = Borrows::times(3).expect("in its range");
        assert_eq!(share(u32::MAX, most, u32::MAX), u32::MAX);
    }
}
