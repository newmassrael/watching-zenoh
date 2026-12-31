// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! When a reader looks for input on the chance that some came, where leaving it to the wait that
//! follows is as right and only the cost differs. A look that finds input saves a wait, one that
//! finds none was made for nothing, and which it will be is not known before it: the reader buys
//! or rents. The gate thins the looks out by doubling while they find nothing, the exponential
//! backoff of the ski-rental problem, and starts over at the first that finds some.

/// Whether a reader looks, learned from what its last looks found: one that found nothing has the
/// next occasion pass with no look, one of them, then three, seven and so on up to
/// `2^MOST - 1`, and one that found input starts over.
///
/// One number of `N` says it all: how many occasions there were since a look last found input. The
/// looks fall on those whose number, two added, is a power of two, so the occasions between them are
/// what the number has yet to grow by. Past the last doubling it goes back by one, which keeps the
/// distance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LookGate<N, const MOST: u32>(N);

impl<N, const MOST: u32> LookGate<N, MOST>
where
    N: Copy + Default + Into<u32> + TryFrom<u32>,
{
    /// The number of the last look before the gate goes back a doubling, which `N` holds.
    const LAST: u32 = {
        let last = (2 << MOST) - 2;
        assert!(last as u64 >> (8 * core::mem::size_of::<N>()) == 0);
        last
    };

    /// The number the look at [`Self::LAST`] goes back to where it finds nothing: the one behind the
    /// look before it, so the distance stays `2^MOST - 1`.
    const BACK: u32 = Self::LAST / 2;

    /// The gate at the occasion `number`, none above [`Self::LAST`].
    fn at(number: u32) -> Self {
        Self(N::try_from(number).unwrap_or_default())
    }

    /// Whether the occasion now is one to look at; one that is not is counted off.
    pub fn due(&mut self) -> bool {
        let number: u32 = self.0.into();
        let due = number.wrapping_add(2).is_power_of_two();
        if !due {
            *self = Self::at(number.wrapping_add(1));
        }
        due
    }

    /// What the look [`Self::due`] allowed `found`.
    pub fn looked(&mut self, found: bool) {
        let number: u32 = self.0.into();
        *self = match found {
            true => Self::default(),
            false if number >= Self::LAST => Self::at(Self::BACK),
            false => Self::at(number.wrapping_add(1)),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::LookGate;

    /// How many occasions pass with no look before the next one, which finds what `found` says.
    fn passed<N, const MOST: u32>(gate: &mut LookGate<N, MOST>, found: bool) -> usize
    where
        N: Copy + Default + Into<u32> + TryFrom<u32>,
    {
        let passed = (0..).take_while(|_| !gate.due()).count();
        gate.looked(found);
        passed
    }

    /// The occasions between two looks that find nothing double up to the gate's most and stay
    /// there, whatever word keeps the number, and a look that finds input starts over. Turned red
    /// by a last doubling that grows on, that starts over, or that the word does not hold.
    #[test]
    fn looks_that_find_nothing_thin_out_by_doubling_to_the_most() {
        let mut gate = LookGate::<u8, 3>::default();
        let thinned = [(); 7].map(|()| passed(&mut gate, false));
        assert_eq!(thinned, [0, 1, 3, 7, 7, 7, 7]);
        assert_eq!(passed(&mut gate, true), 7);
        assert_eq!(passed(&mut gate, false), 0, "one that found starts over");
        assert_eq!(passed(&mut gate, false), 1);
        let mut widest = LookGate::<u8, 7>::default();
        let mut wide = LookGate::<u16, 10>::default();
        for _ in 0..40 {
            passed(&mut widest, false);
            passed(&mut wide, false);
        }
        assert_eq!(passed(&mut widest, false), 127);
        assert_eq!(passed(&mut wide, false), 1023);
    }
}
