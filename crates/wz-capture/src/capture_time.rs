// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A CAPTURE INSTANT AS THE CAPTURE KNOWS IT: a whole number of ticks of the
//! clock that stamped the packet, which names a stretch of time and not a
//! point.
//!
//! A pcapng interface states its clock's resolution (`if_tsresol`: ten, or
//! two, to a negative power, of a second) and a classic pcap file states one in
//! its magic (microseconds or nanoseconds). A packet stamped with tick `t` was
//! read at some moment of `[t, t + 1)` ticks, and the capture does not say
//! which. The dissection keeps every instant as nanoseconds since the Unix
//! epoch, rounded down from the ticks; [`Stamp::of`] takes those nanoseconds
//! and the resolution back to the tick, exactly, for every clock whose tick is a
//! nanosecond or longer, decimal or binary. A clock finer than a nanosecond,
//! and a packet whose resolution is not known, are known to the nanosecond the
//! dissection kept: `[ns, ns + 1)` nanoseconds.
//!
//! An instant written in nanoseconds is compared with a stamp by
//! cross-multiplication in 128 bits, both sides integers over a second, so a
//! comparison loses nothing and nothing here is floating point.

/// Nanoseconds in a second.
const NANOS_PER_SECOND: u64 = 1_000_000_000;

/// THE RESOLUTION OF A CAPTURE CLOCK, as pcapng's `if_tsresol` byte spells
/// it: the low seven bits are an exponent, of ten when the high bit is clear
/// and of two when it is set, and a tick is one over that power of a second.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TsResolution(u8);

impl TsResolution {
    /// A millisecond clock: a source that states its instants in milliseconds.
    pub const MILLIS: Self = Self(3);
    /// A microsecond clock: pcapng's default and a classic pcap's
    /// `0xa1b2c3d4` magic.
    pub const MICROS: Self = Self(6);
    /// A nanosecond clock: a classic pcap's `0xa1b23c4d` magic and a source
    /// that states its instants in nanoseconds.
    pub const NANOS: Self = Self(9);

    /// The resolution an `if_tsresol` byte states.
    pub const fn from_if_tsresol(raw: u8) -> Self {
        Self(raw)
    }

    /// The `if_tsresol` byte that states this resolution.
    pub const fn if_tsresol(self) -> u8 {
        self.0
    }

    /// Ticks in a second, for a clock whose tick is a nanosecond or longer;
    /// `None` for a finer clock, whose ticks the dissection's nanoseconds do
    /// not keep, and for an exponent no `u64` holds the power of.
    pub fn ticks_per_second(self) -> Option<u64> {
        let exponent = u32::from(self.0 & 0x7F);
        let per_second = if self.0 & 0x80 != 0 {
            1u64.checked_shl(exponent)?
        } else {
            10u64.checked_pow(exponent)?
        };
        (per_second <= NANOS_PER_SECOND).then_some(per_second)
    }
}

/// THE STRETCH OF TIME ONE PACKET'S STAMP NAMES: `[tick, tick + 1)` over
/// `per_second` seconds since the Unix epoch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    tick: u64,
    per_second: u64,
}

impl Stamp {
    /// The stamp of a packet the dissection timed at `ns` nanoseconds since
    /// the Unix epoch (its ticks rounded down to a nanosecond), on a clock of
    /// `resolution`, or of a resolution no one stated.
    ///
    /// The tick is the least whole tick at or past `ns`: the ticks of a clock
    /// no finer than a nanosecond are at least a nanosecond apart, so exactly
    /// one of them rounds down to `ns`, and it is that one.
    pub fn of(ns: u64, resolution: Option<TsResolution>) -> Self {
        match resolution.and_then(TsResolution::ticks_per_second) {
            Some(per_second) => {
                let scaled = u128::from(ns) * u128::from(per_second);
                let tick = scaled.div_ceil(u128::from(NANOS_PER_SECOND));
                Self {
                    tick: u64::try_from(tick).unwrap_or(u64::MAX),
                    per_second,
                }
            }
            None => Self {
                tick: ns,
                per_second: NANOS_PER_SECOND,
            },
        }
    }

    /// The tick, counted from the Unix epoch.
    pub fn tick(&self) -> u64 {
        self.tick
    }

    /// The clock's ticks in a second.
    pub fn per_second(&self) -> u64 {
        self.per_second
    }

    /// Whether every moment of the stamp is at or after `ns` nanoseconds since
    /// the Unix epoch.
    pub fn starts_at_or_after(&self, ns: u128) -> bool {
        self.edge(self.tick) >= self.scaled(ns)
    }

    /// Whether every moment of the stamp is before `ns` nanoseconds since the
    /// Unix epoch.
    pub fn ends_at_or_before(&self, ns: u128) -> bool {
        self.edge(self.tick.saturating_add(1)) <= self.scaled(ns)
    }

    /// The tick `tick` as nanoseconds times the ticks in a second.
    fn edge(&self, tick: u64) -> u128 {
        u128::from(tick) * u128::from(NANOS_PER_SECOND)
    }

    /// `ns` nanoseconds in the same unit as [`Self::edge`]; saturating, at an
    /// instant later than any stamp.
    fn scaled(&self, ns: u128) -> u128 {
        ns.saturating_mul(u128::from(self.per_second))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-11-23T12:04:00Z in nanoseconds.
    const NOON: u64 = 1_795_435_440_000_000_000;

    #[test]
    fn a_resolution_names_its_ticks_per_second() {
        assert_eq!(TsResolution::MILLIS.ticks_per_second(), Some(1_000));
        assert_eq!(TsResolution::MICROS.ticks_per_second(), Some(1_000_000));
        assert_eq!(TsResolution::NANOS.ticks_per_second(), Some(1_000_000_000));
        assert_eq!(TsResolution::from_if_tsresol(0).ticks_per_second(), Some(1));
        assert_eq!(
            TsResolution::from_if_tsresol(0x80 | 20).ticks_per_second(),
            Some(1 << 20)
        );
        assert_eq!(
            TsResolution::from_if_tsresol(0x80 | 29).ticks_per_second(),
            Some(1 << 29)
        );
        // Finer than a nanosecond, and past any power a u64 holds.
        assert_eq!(TsResolution::from_if_tsresol(12).ticks_per_second(), None);
        assert_eq!(
            TsResolution::from_if_tsresol(0x80 | 30).ticks_per_second(),
            None
        );
        assert_eq!(TsResolution::from_if_tsresol(127).ticks_per_second(), None);
    }

    #[test]
    fn a_stamp_is_the_tick_its_nanoseconds_were_rounded_down_from() {
        let micro = Stamp::of(NOON + 250_000, Some(TsResolution::MICROS));
        assert_eq!(
            (micro.tick(), micro.per_second()),
            (NOON / 1_000 + 250, 1_000_000)
        );
        let unknown = Stamp::of(NOON + 7, None);
        assert_eq!(
            (unknown.tick(), unknown.per_second()),
            (NOON + 7, NANOS_PER_SECOND)
        );
        // A binary clock: every tick of 2^-20 s, rounded down to nanoseconds,
        // comes back as itself.
        let binary = TsResolution::from_if_tsresol(0x80 | 20);
        for tick in [0u64, 1, 2, 3, 1_048_575, 1_048_576, 1_882_521_000_000_123] {
            let ns = u64::try_from(u128::from(tick) * 1_000_000_000 / (1 << 20)).unwrap();
            assert_eq!(Stamp::of(ns, Some(binary)).tick(), tick, "{tick}");
        }
    }

    #[test]
    fn a_stamp_is_before_or_after_an_instant_only_when_all_of_it_is() {
        let at = u128::from(NOON);
        // [NOON + 1 us, NOON + 2 us)
        let micro = Stamp::of(NOON + 1_000, Some(TsResolution::MICROS));
        assert!(micro.starts_at_or_after(at + 1_000));
        assert!(!micro.starts_at_or_after(at + 1_001));
        assert!(micro.ends_at_or_before(at + 2_000));
        assert!(!micro.ends_at_or_before(at + 1_999));
        // A one-second clock straddles every instant inside its second.
        let second = Stamp::of(NOON, Some(TsResolution::from_if_tsresol(0)));
        assert!(!second.starts_at_or_after(at + 500_000_000));
        assert!(!second.ends_at_or_before(at + 500_000_000));
        assert!(second.ends_at_or_before(at + 1_000_000_000));
    }
}
