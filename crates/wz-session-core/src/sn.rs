// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A1a — modular sequence-number arithmetic (zenoh-pico
//! `src/transport/utils.c` mirror).
//!
//! Zenoh transport SNs live on a modular ring whose size is negotiated by
//! the 2-bit `seq_num_res` wire code (INIT/JOIN). Ordering on the ring is
//! the HALF-WINDOW precedence rule — `right` follows `left` iff the modular
//! distance is non-zero and at most half the ring (`_z_sn_precedes`,
//! utils.c:80). This is NOT a plain `<` compare: a peer that batches or
//! skips SNs stays inside the window, while a stale / duplicated datagram
//! falls outside and is dropped (the R311jq review established the same
//! rule on the TX side — frame-scoped minting keeps gaps far below
//! half-window).
//!
//! First consumer: the multicast data plane (session-fsm §2.3 RxDispatch
//! rules applied per-peer, §3.1 `Frame -> per-peer RxDispatch`). UDP
//! multicast reorders and duplicates datagrams, so every inbound Frame is
//! admitted against the announcing peer's last-seen SN before its payload
//! reaches the application registries. Pure no_std + no_alloc;
//! unconditional (like [`crate::reliability`]).

use core::sync::atomic::Ordering;

use crate::policy::SnResolution;
use crate::policy_binding::{OutsideDomain, PolicyValue};
use crate::runtime_cell::WordCell;

/// Whether the build's `sn-resolution` domain holds `bits-64`, the one width whose ring does
/// not fit 32 bits. A build that leaves it out never advertises it (it advertises at most
/// [`SN_RES_WIDEST`]), and a unicast session runs the smaller of the two advertised widths.
pub const SN_RESOLUTION_HAS_64: bool = sn_resolution_admitted(SnResolution::Bits64).is_ok();

/// Whether a session or a group may run `width`: the build's `sn-resolution` domain holds it.
/// Each engine's open asks it of every width it is handed, so a width the build holds no word for
/// ([`Sn`]) is refused to the opener before anything is wired, rather than run on another ring.
/// A `const fn`, so a width an image fixes as a constant is held to the domain by this same test
/// when the image is compiled.
pub const fn sn_resolution_admitted(
    width: SnResolution,
) -> Result<(), OutsideDomain<SnResolution>> {
    if <SnResolution as PolicyValue>::DOMAIN.contains_index(width.position()) {
        Ok(())
    } else {
        Err(OutsideDomain { value: width })
    }
}

/// The word a sequence number is held in: wide enough for the widest ring the build can
/// negotiate, so a build without `bits-64` steps its rings in 32-bit arithmetic.
pub type Sn = <SnWord<{ SN_RESOLUTION_HAS_64 }> as SnStorage>::Word;

/// The widest `seq_num_res` code ([`mask_from_res`]) the build advertises and runs: `0x03`
/// where [`Sn`] holds 64 bits, `0x02` otherwise.
pub const SN_RES_WIDEST: u8 = if SN_RESOLUTION_HAS_64 { 0x03 } else { 0x02 };

// The word is the width the domain asks for, and the widest ring the build runs leaves the word a
// bit above its half window, so a distance on the ring never wraps the word.
const _: () = assert!(
    Sn::BITS == if SN_RESOLUTION_HAS_64 { 64 } else { 32 },
    "the sequence-number word does not follow the sn-resolution domain"
);
const _: () = assert!(
    mask_from_res(SN_RES_WIDEST) <= Sn::MAX >> 1,
    "the widest ring of the build does not fit its sequence-number word"
);

/// The two words a sequence number can be held in, chosen by `WIDE`; [`Sn`] names the build's.
#[doc(hidden)]
pub struct SnWord<const WIDE: bool>;

/// What a word of [`SnWord`] is and how it meets the wire, whose sequence numbers are 64-bit
/// variable-length integers. Each impl is written for its own word, so neither converts a type
/// to itself.
#[doc(hidden)]
pub trait SnStorage {
    /// The word.
    type Word;
    /// The wire value of `sn`.
    fn to_wire(sn: Self::Word) -> u64;
    /// The word of a wire value: the value itself, or its low 32 bits.
    fn from_wire(wire: u64) -> Self::Word;
    /// `sn` as a `u32`, saturated.
    fn saturating_u32(sn: Self::Word) -> u32;
}

impl SnStorage for SnWord<true> {
    type Word = u64;

    #[inline]
    fn to_wire(sn: u64) -> u64 {
        sn
    }

    #[inline]
    fn from_wire(wire: u64) -> u64 {
        wire
    }

    #[inline]
    fn saturating_u32(sn: u64) -> u32 {
        u32::try_from(sn).unwrap_or(u32::MAX)
    }
}

impl SnStorage for SnWord<false> {
    type Word = u32;

    #[inline]
    fn to_wire(sn: u32) -> u64 {
        u64::from(sn)
    }

    #[inline]
    fn from_wire(wire: u64) -> u32 {
        let [b0, b1, b2, b3, ..] = wire.to_le_bytes();
        u32::from_le_bytes([b0, b1, b2, b3])
    }

    #[inline]
    fn saturating_u32(sn: u32) -> u32 {
        sn
    }
}

/// The wire value of a sequence number, for an encoder.
#[inline]
pub fn to_wire(sn: Sn) -> u64 {
    <SnWord<{ SN_RESOLUTION_HAS_64 }> as SnStorage>::to_wire(sn)
}

/// The sequence number a wire value carries, for a decoder: the value itself where [`Sn`] is 64
/// bits, its low 32 bits otherwise. Every ring such a build runs is at most 28 bits wide, so the
/// low bits are the same residue on it, and every comparison on a ring masks its distance first:
/// no value a peer sends is refused or panics here.
#[inline]
pub fn from_wire(wire: u64) -> Sn {
    <SnWord<{ SN_RESOLUTION_HAS_64 }> as SnStorage>::from_wire(wire)
}

/// `sn` as a `u32`, saturated at `u32::MAX`: a count of sequence numbers a `u32` reports.
#[inline]
pub fn saturating_u32(sn: Sn) -> u32 {
    <SnWord<{ SN_RESOLUTION_HAS_64 }> as SnStorage>::saturating_u32(sn)
}

// The ring arithmetic of one word, its body written once and stamped on the word's carrier
// (`SnWord`): the 64-bit carrier answers for the wire, which every observer judges a peer's ring
// on ([`wire`]), and the build's carrier answers for its sessions (the doors at the top of this
// module). Where the build's word is 64 bits the two are the one carrier, so the session's doors
// and the wire's reach the same body and the build holds one copy of it. `$widest` is the
// widest `seq_num_res` code a ring of the word can be.
macro_rules! ring_arithmetic {
    ($word:ty, $widest:expr) => {
        /// The ring mask of a `seq_num_res` code on this word ([`crate::sn::mask_from_res`]).
        pub const fn mask_from_res(seq_num_res: u8) -> $word {
            match seq_num_res {
                0x00 => 0x7F,
                0x01 => 0x3FFF,
                0x02 => 0x0FFF_FFFF,
                _ => <$word>::MAX >> 1,
            }
        }

        /// The narrowest ring holding `sn` ([`crate::sn::narrowest_mask_covering`]).
        pub const fn narrowest_mask_covering(sn: $word) -> $word {
            let mut res = 0u8;
            while res < $widest && Self::mask_from_res(res) < sn {
                res = res.saturating_add(1);
            }
            Self::mask_from_res(res)
        }

        /// Half the ring ([`crate::sn::half`]).
        pub const fn half(mask: $word) -> $word {
            mask >> 1
        }

        /// Half-window precedence ([`crate::sn::precedes`]).
        pub const fn precedes(mask: $word, left: $word, right: $word) -> bool {
            let distance = right.wrapping_sub(left) & mask;
            distance != 0 && distance <= Self::half(mask)
        }

        /// Ring-consecutive check ([`crate::sn::consecutive`]).
        pub const fn consecutive(mask: $word, left: $word, right: $word) -> bool {
            right.wrapping_sub(left) & mask == 1
        }

        /// Modular decrement ([`crate::sn::decrement`]).
        pub const fn decrement(mask: $word, sn: $word) -> $word {
            sn.wrapping_sub(1) & mask
        }

        /// Modular increment ([`crate::sn::increment`]).
        pub const fn increment(mask: $word, sn: $word) -> $word {
            sn.wrapping_add(1) & mask
        }
    };
}

impl SnWord<true> {
    ring_arithmetic!(u64, 0x03);
}

impl SnWord<false> {
    ring_arithmetic!(u32, 0x02);
}

// The doors to one carrier's arithmetic, each a call the compiler inlines: a door holds no body
// of its own, so two sets of doors to one carrier leave one copy of each body in the build.
macro_rules! ring_doors {
    ($word:ty, $carrier:ty) => {
        /// Map the 2-bit `seq_num_res` wire code to the SN ring MASK (ring size -
        /// 1). Mirrors zenoh-pico `_z_sn_max` / `_z_sn_modulo_mask` (utils.c):
        /// `0x00` -> 7-bit, `0x01` -> 14-bit, `0x02` -> 28-bit, `0x03` -> 63-bit
        /// (the usable VLE widths of 1/2/4/8-byte encodings; `U8_MAX >> 1`,
        /// `U16_MAX >> 2`, `U32_MAX >> 4`, `U64_MAX >> 1`). An out-of-range code
        /// yields the widest mask — the defensive arm zenoh-pico leaves at 0, but
        /// a zero mask would collapse the ring to one value and drop every frame;
        /// wz prefers the permissive window (the codec cannot produce a code > 3
        /// from the 2-bit field, so the arm is unreachable from the wire). On a
        /// 32-bit word the widest arm is half the word; a session on such a word
        /// never runs `0x03` ([`crate::sn::SN_RES_WIDEST`]).
        #[inline(always)]
        pub const fn mask_from_res(seq_num_res: u8) -> $word {
            <$carrier>::mask_from_res(seq_num_res)
        }

        /// The narrowest SN ring a session can negotiate that holds `sn`: the first of
        /// the masks [`mask_from_res`] answers for, in order up to the widest code of the
        /// word, that is at least `sn`. An `sn` past the widest ring is answered with the
        /// widest, which no sender of a conforming session can pass.
        #[inline(always)]
        pub const fn narrowest_mask_covering(sn: $word) -> $word {
            <$carrier>::narrowest_mask_covering(sn)
        }

        /// Half the ring (`_z_sn_half`): the largest forward distance still
        /// considered "ahead" by [`precedes`].
        #[inline(always)]
        pub const fn half(mask: $word) -> $word {
            <$carrier>::half(mask)
        }

        /// Half-window precedence (`_z_sn_precedes`): does `right` strictly follow
        /// `left` on the ring of `mask`? True iff the modular distance
        /// `(right - left) & mask` is non-zero and at most [`half`] the ring.
        /// Equality is NOT precedence (a duplicate SN is stale).
        #[inline(always)]
        pub const fn precedes(mask: $word, left: $word, right: $word) -> bool {
            <$carrier>::precedes(mask, left, right)
        }

        /// Ring-consecutive check (`_z_sn_consecutive`): is `right` exactly one
        /// step after `left` on the ring of `mask`? The modular distance form
        /// accepts a non-canonical `right` from the wire (any representative of
        /// the same residue), exactly as zenoh-pico's masked subtraction does.
        /// First consumer: the reassembly dispatcher's strict in-order
        /// continuation check (§2.5) — a plain `==` on `wrapping_add(1)` diverges
        /// from this at the ring seam (R311ka F-5).
        #[inline(always)]
        pub const fn consecutive(mask: $word, left: $word, right: $word) -> bool {
            <$carrier>::consecutive(mask, left, right)
        }

        /// Modular decrement (`_z_sn_decrement`). Used to seed a peer's last-seen
        /// SN from its JOIN-advertised `next_sn` (the next SN it WILL send): the
        /// baseline is one before, so the first data frame at exactly `next_sn`
        /// passes [`precedes`].
        #[inline(always)]
        pub const fn decrement(mask: $word, sn: $word) -> $word {
            <$carrier>::decrement(mask, sn)
        }

        /// Modular increment (`_z_sn_increment`): the TX-side step on the same
        /// ring. The multicast TX path mints with this directly
        /// ([`crate::sn::TxSn`]); the unicast chokepoint keeps a raw monotonic
        /// counter and projects each minted value onto the ring (`fetch_add & mask`
        /// — the equivalent walk, see `SessionLinkActions::next_outbound_frame_sn`),
        /// and the fragment walk (`frame_encode::fragment_body`) steps with this
        /// (R311kb).
        #[inline(always)]
        pub const fn increment(mask: $word, sn: $word) -> $word {
            <$carrier>::increment(mask, sn)
        }
    };
}

ring_doors!(Sn, SnWord<{ SN_RESOLUTION_HAS_64 }>);

/// The ring arithmetic at the width the wire carries, 64 bits whatever [`Sn`] is: what an
/// observer judges a peer's ring with, since the ring is the peer's and may be one the build's
/// own sessions never run. Where [`Sn`] is 64 bits these doors and the session's reach the
/// same body.
pub mod wire {
    use super::SnWord;

    ring_doors!(u64, SnWord<true>);
}

/// A1c — per-channel TX sequence-number mint state (zenoh-pico
/// `_z_transport_common_t._sn_tx_reliable` / `_sn_tx_best_effort` pair on
/// one ring). The multicast drive loop owns one instance: each outbound
/// data frame [`mint`](TxSn::mint)s its channel's next SN, and the
/// periodic JOIN beacon advertises the LIVE `next_*` values so receivers
/// seed their RX baselines one before the next real frame (§3.2
/// `init_rx_seq`). Fields are public — the JOIN encoder reads them
/// directly, and tests construct arbitrary ring positions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TxSn {
    /// The ring mask ([`mask_from_res`]); both channels share it.
    pub mask: Sn,
    /// Next SN the reliable channel will send.
    pub next_reliable: Sn,
    /// Next SN the best-effort channel will send.
    pub next_best_effort: Sn,
}

impl TxSn {
    /// A fresh announcer: both channels start at 0 on the ring of
    /// `mask` (zenoh-pico seeds from `Z_SN_RESOLUTION`-bounded random;
    /// wz starts at 0 — the JOIN advertisement makes any start valid).
    pub const fn new(mask: Sn) -> Self {
        Self {
            mask,
            next_reliable: 0,
            next_best_effort: 0,
        }
    }

    /// Mint the next SN for a channel: returns the current `next_*` and
    /// advances it one step on the ring.
    pub fn mint(&mut self, reliable: bool) -> Sn {
        let slot = if reliable {
            &mut self.next_reliable
        } else {
            &mut self.next_best_effort
        };
        let sn = *slot;
        *slot = increment(self.mask, sn);
        sn
    }

    /// R2929 — the transport message carrying `sn` on a channel has been
    /// written: the next one this channel will WRITE is the one after it.
    pub fn written(&mut self, reliable: bool, sn: Sn) {
        let slot = if reliable {
            &mut self.next_reliable
        } else {
            &mut self.next_best_effort
        };
        *slot = increment(self.mask, sn);
    }
}

/// How many conduits a group's send place numbers frames on: one for each priority where the build
/// carries priorities, the one conduit otherwise, which is a link's place's count too.
pub const GROUP_SN_CONDUITS: usize = if cfg!(feature = "transport-qos") {
    crate::qos::Priority::NUM
} else {
    1
};

/// How many channels a peer numbers its frames and fragments on: each reliability of each conduit
/// ([`GROUP_SN_CONDUITS`]). Each carries the fragments of one message at a time, so a peer has at
/// most this many messages under way at once.
pub const PEER_CHANNELS: usize = 2 * GROUP_SN_CONDUITS;

/// The next numbers a send place numbers its frames from (`crate::send_place::SendPlace`): the ring
/// its sender stated last, and for each conduit the place sends on (`T`, a row a conduit) the
/// counts of its two channels, best effort and reliable, each read as its position on the ring.
/// One type for a link's place, which sends on its one conduit, and a group's, which sends on each
/// conduit the group carries ([`GROUP_SN_CONDUITS`]), so where the build carries no priorities the
/// two places number their frames from the same type.
///
/// A count is held in the build's word ([`Sn`]) and steps by one, and is masked to the ring where it
/// is read: masking a count is the ring walk, across the word's own wrap too, and a ring the sender
/// states later reads the same counts. Both channels are kept apart as zenoh-pico keeps them
/// (`vendor/zenoh-pico/src/transport/common/tx.c` @ `_z_transport_tx_get_sn`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlaceSn<T: ?Sized = [[Sn; 2]]> {
    ring: Sn,
    counts: T,
}

/// The numbers of a place that sends on one conduit: a link's, and a group's where the build
/// carries no priorities.
pub type ConduitSn = PlaceSn<[[Sn; 2]; 1]>;

impl<const C: usize> PlaceSn<[[Sn; 2]; C]> {
    /// Every conduit and channel's next count `start`, read on the ring of `ring`.
    pub const fn new(start: Sn, ring: Sn) -> Self {
        Self {
            ring,
            counts: [[start; 2]; C],
        }
    }
}

impl<T: AsRef<[[Sn; 2]]> + AsMut<[[Sn; 2]]> + ?Sized> PlaceSn<T> {
    /// The row of `priority`'s conduit among `conduits` rows: the one row of a place that sends on
    /// one conduit, whatever the priority.
    #[inline(always)]
    fn row(conduits: usize, priority: crate::qos::Priority) -> usize {
        if conduits == 1 {
            0
        } else {
            usize::from(priority.wire_byte())
        }
    }

    /// The count of `(priority, reliable)`'s channel, not masked: what the next frame there takes,
    /// on whatever ring it is read.
    #[inline(always)]
    pub fn count(&self, priority: crate::qos::Priority, reliable: bool) -> Sn {
        let counts = self.counts.as_ref();
        counts
            .get(Self::row(counts.len(), priority))
            .map_or(0, |&[best_effort, reliable_count]| {
                if reliable {
                    reliable_count
                } else {
                    best_effort
                }
            })
    }

    /// How far every channel's count is on in all, wrapping: another where a frame was numbered on any
    /// of them. Compiled where its reader is, a unicast session's link.
    #[cfg(all(feature = "storage-profile", feature = "session-unicast"))]
    pub(crate) fn numbered(&self) -> Sn {
        self.counts
            .as_ref()
            .iter()
            .flatten()
            .fold(0, |sum: Sn, count| sum.wrapping_add(*count))
    }

    /// How far every channel's count is on in all from `origin`, where each began ([`Self::start_at`]).
    #[cfg(wz_counts_own_frames)]
    pub(crate) fn numbered_since(&self, origin: Sn) -> Sn {
        self.counts
            .as_ref()
            .iter()
            .flatten()
            .fold(0, |sum: Sn, count| {
                sum.wrapping_add(count.wrapping_sub(origin))
            })
    }

    /// The number the next frame of `(priority, reliable)` takes, read and not taken.
    #[inline(always)]
    pub fn next(&self, priority: crate::qos::Priority, reliable: bool) -> Sn {
        self.count(priority, reliable) & self.ring
    }

    /// Take the number the next frame of `(priority, reliable)` takes on the ring of `ring`: the
    /// one after it is the channel's next.
    #[inline(always)]
    pub fn mint_on(&mut self, priority: crate::qos::Priority, reliable: bool, ring: Sn) -> Sn {
        let counts = self.counts.as_mut();
        let row = Self::row(counts.len(), priority);
        counts
            .get_mut(row)
            .map_or(0, |[best_effort, reliable_count]| {
                let count = if reliable {
                    reliable_count
                } else {
                    best_effort
                };
                let sn = *count & ring;
                *count = count.wrapping_add(1);
                sn
            })
    }

    /// Take `sn`, read on the ring, for a frame of `(priority, reliable)`: the one after it is the
    /// channel's next, and any between the channel's next and it is left out.
    #[inline(always)]
    pub fn take(&mut self, priority: crate::qos::Priority, reliable: bool, sn: Sn) {
        let left_out = sn.wrapping_sub(self.count(priority, reliable)) & self.ring;
        let counts = self.counts.as_mut();
        let row = Self::row(counts.len(), priority);
        if let Some([best_effort, reliable_count]) = counts.get_mut(row) {
            let count = if reliable {
                reliable_count
            } else {
                best_effort
            };
            *count = count.wrapping_add(left_out).wrapping_add(1);
        }
    }

    /// Every conduit and channel's next frame numbered `sn`, read on the ring.
    pub fn start_at(&mut self, sn: Sn) {
        for row in self.counts.as_mut() {
            *row = [sn; 2];
        }
    }

    /// The next counts of `priority`'s two channels, best effort and reliable, `counts` from now on.
    #[cfg(all(feature = "session-multicast", feature = "session-unicast"))]
    pub(crate) fn go_on_from(&mut self, priority: crate::qos::Priority, counts: [Sn; 2]) {
        let rows = self.counts.as_mut();
        let row = Self::row(rows.len(), priority);
        if let Some(row) = rows.get_mut(row) {
            *row = counts;
        }
    }

    /// The bit of `(priority, reliable)`'s channel in a set of a place's channels: one of two for
    /// a place that sends on one conduit, and two a conduit, at most eight, for one that sends on
    /// each.
    #[cfg(any(test, all(feature = "transport-fragmentation", wz_data_send)))]
    #[inline(always)]
    pub fn channel(&self, priority: crate::qos::Priority, reliable: bool) -> u16 {
        let row = Self::row(self.counts.as_ref().len(), priority);
        1u16.wrapping_shl(u32::from(reliable))
            .wrapping_shl(u32::try_from(row).unwrap_or(0).wrapping_mul(2))
    }

    /// The ring the counts are read on: the one its sender stated last.
    #[inline(always)]
    pub fn ring(&self) -> Sn {
        self.ring
    }

    /// Read the counts on the ring of `ring` from now on; the counts are kept.
    #[inline(always)]
    pub fn on_ring(&mut self, ring: Sn) {
        self.ring = ring;
    }
}

/// R311ke — per-channel unicast RX SN gate state, the zenoh-pico
/// `_z_transport_peer_unicast_t._sn_rx_reliable` / `_sn_rx_best_effort`
/// pair (transport/peer.c:212-214 seeds both, unicast/rx.c:100-185 gates
/// every inbound FRAME / FRAGMENT against them per channel). The unicast
/// counterpart of the multicast `PeerSlot.rx_sn_*` fields — one peer per
/// unicast session, so the session actions hold a single instance.
///
/// `None` = unseeded: the handshake's OpenSyn/OpenAck `initial_sn` seeds
/// both channels via [`RxSn::seed`] before any legal data frame, so an
/// unseeded channel only sees a frame on a non-conforming peer — wz
/// admits-and-tracks it (permissive first-frame baseline) rather than
/// dropping, mirroring the multicast slot's JOIN-seeded tolerance.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RxSn {
    pub reliable: Option<Sn>,
    pub best_effort: Option<Sn>,
}

impl RxSn {
    /// Seed both channels one before the peer's announced `initial_sn`
    /// (zenoh-pico peer.c:212-214 `_z_sn_decrement(sn_res, initial_sn_rx)`
    /// into BOTH `_sn_rx_*`), so the first frame at exactly `initial_sn`
    /// passes [`Self::admit`].
    pub fn seed(&mut self, mask: Sn, initial_sn: Sn) {
        let baseline = decrement(mask, initial_sn);
        self.reliable = Some(baseline);
        self.best_effort = Some(baseline);
    }

    /// Admit one inbound frame SN on its channel: the half-window
    /// [`precedes`] gate against the last accepted SN; a pass stores
    /// `sn` as the new baseline (rx.c stores the accepted `msg->_sn`).
    /// `false` = stale / duplicate / reordered — the caller drops the
    /// frame without advancing the FSM (pico's silent drop).
    pub fn admit(&mut self, mask: Sn, reliable: bool, sn: Sn) -> bool {
        !matches!(self.admit_judged(mask, reliable, sn), RxAdmit::Stale)
    }

    /// [`Self::admit`] that also says whether the admitted frame jumped
    /// forward: the baseline moves exactly as `admit` moves it, and the
    /// verdict names what `admit` folds into `true` or `false`. A forward
    /// jump of `k > 1` is [`RxAdmit::Gap`] with `k - 1` frames missing; the
    /// first frame of an unseeded channel has no baseline to jump from and is
    /// [`RxAdmit::Accept`], and so is a step across the ring seam.
    pub fn admit_judged(&mut self, mask: Sn, reliable: bool, sn: Sn) -> RxAdmit {
        let slot = if reliable {
            &mut self.reliable
        } else {
            &mut self.best_effort
        };
        let (verdict, held) = judge_rx(mask, *slot, sn);
        *slot = held;
        verdict
    }
}

/// The gate's verdict on `sn` against a channel whose last admitted SN is `last`, and what the
/// channel holds after it: `sn` once admitted, `last` when stale. The one rule of [`RxSn`] and
/// of [`RxConduitWords`].
fn judge_rx(mask: Sn, last: Option<Sn>, sn: Sn) -> (RxAdmit, Option<Sn>) {
    match last {
        Some(last) if !precedes(mask, last, sn) => (RxAdmit::Stale, Some(last)),
        Some(last) => {
            // `precedes` bounds the distance to 1..=half the ring.
            let distance = sn.wrapping_sub(last) & mask;
            let verdict = if distance > 1 {
                RxAdmit::Gap {
                    missing: saturating_u32(distance.saturating_sub(1)),
                }
            } else {
                RxAdmit::Accept
            };
            (verdict, Some(sn))
        }
        None => (RxAdmit::Accept, Some(sn)),
    }
}

/// What the RX SN gate made of one inbound frame ([`RxSn::admit_judged`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RxAdmit {
    /// The frame is the next one on its channel, or the first one seen.
    Accept,
    /// The frame is admitted but `missing` frames between the last admitted
    /// one and this one never arrived (a forward jump on the ring, saturated
    /// at `u32::MAX`).
    Gap { missing: u32 },
    /// A duplicate, a backward step or a jump past half the ring: the frame
    /// is dropped and the baseline stays.
    Stale,
}

/// The number admitted last on a channel before `sn`, which its gate found `missing` numbers past
/// the next ([`RxAdmit`]), on the ring of `mask`.
// Read where a face puts a message together out of its chains: the session's receive and a group's.
#[cfg(all(
    feature = "reassembly",
    feature = "storage-profile",
    any(
        feature = "session-unicast",
        all(
            feature = "session-multicast",
            feature = "codec-join",
            feature = "codec-close"
        )
    )
))]
pub(crate) fn last_before(mask: Sn, sn: Sn, missing: u32) -> Sn {
    decrement(mask, sn.wrapping_sub(from_wire(u64::from(missing))))
}

/// What a forward jump of a link's reliable channel comes to ([`on_gap`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GapEnd {
    /// The link stays, and what the peer declared is read as before.
    Passes,
    /// The link stays, and a declaration of the peer's may be among what the jump skipped: its
    /// rows are read as missing one ([`crate::driver_loop::IterationEvent::DeclarationsMissed`]).
    MissesDeclarations,
    /// The link ends as lost.
    EndsLink,
}

/// What a forward gap on the reliable channel does under `mode` (the `reliable-gap-reconnect`
/// policy), the peer's initial declarations being `synced` or not
/// (`SessionLinkActions::peer_synced`). On a link that does not bring each message once
/// (`brings_each_once`) a jump is the host's or the network's, whose cause a new link does not
/// mend, so under the values that wait for the declarations none ends it: what it may have taken
/// of them, first ones or later changes, is held as missed instead. A pure decision: the caller has
/// already established that the frame is a reliable-channel gap.
pub const fn on_gap(
    mode: crate::policy::ReliableGapReconnect,
    synced: bool,
    brings_each_once: bool,
) -> GapEnd {
    use crate::policy::ReliableGapReconnect as Mode;
    match mode {
        Mode::Off => GapEnd::Passes,
        Mode::UntilDeclarationsSynced | Mode::UntilDeclarationsSyncedWhenBegun => {
            if !brings_each_once {
                GapEnd::MissesDeclarations
            } else if synced {
                GapEnd::Passes
            } else {
                GapEnd::EndsLink
            }
        }
        Mode::Always => GapEnd::EndsLink,
    }
}

/// Whether the build lets a session hold a `reliable-gap-reconnect` that reacts to a gap: where
/// its domain is `off` alone, no link ends for one, and none of what tells a link's session that
/// its peer's declarations are settled is in the image. A member of a group is never let go of
/// for a gap: the policy reopens a unicast link, and a group has none.
pub const GAPS_ARE_REACTED_TO: bool = {
    use crate::policy::ReliableGapReconnect as Mode;
    let domain = <Mode as crate::policy_binding::PolicyValue>::DOMAIN;
    !(domain.is_singleton() && domain.contains_index(Mode::Off as usize))
};

/// Whether the build asks a peer for the declarations the link lost (`lost-declarations-asked`,
/// `crate::reask`): a record that names its key by a number nobody said the key of shows such a loss
/// under every policy, a node of the build says a key it is asked for by its number, and a key that a
/// late frame brings is read. Without it a lost declaration stays lost, as in zenoh-pico.
pub const LOST_DECLARATIONS_ARE_ASKED: bool = cfg!(feature = "lost-declarations-asked");

/// Whether the build asks after a gap too, which no record needs to show ([`GAPS_ARE_REACTED_TO`]),
/// and closes a link for a new one where the answer names a number nobody said the key of.
pub const GAPS_ARE_ASKED_AFTER: bool = LOST_DECLARATIONS_ARE_ASKED && GAPS_ARE_REACTED_TO;

/// Whether the build reads what a link's peer says of its initial declarations: a
/// `reliable-gap-reconnect` that reacts to a gap waits for their end, and so does the `lose-link`
/// value of `declaration-sync-timeout` (`declaration-sync-lose-link`), whose time each of the
/// peer's declarations restarts and their end stops. A build that reads neither notes nothing.
pub const PEER_SYNC_IS_READ: bool =
    GAPS_ARE_REACTED_TO || cfg!(feature = "declaration-sync-lose-link");

/// R311y215 (transport-qos) — the inbound Frame/Fragment SN gates: ONE
/// [`RxSn`] per `Priority` conduit when `transport-qos` compiles (zenoh's
/// per-(priority,reliability) `TransportPriorityRx`,
/// `io/zenoh-transport/src/unicast/universal/rx.rs`), else the single R311ke
/// conduit. The RX mirror of the unicast conduits' numbers (`crate::transport_tx::ConduitTxSn`): the
/// array SHAPE is compile-time behind the feature (no runtime `is_qos` heap
/// sizing on an MCU no-alloc build), and a non-QoS session admits only
/// `conduit[Priority::DEFAULT]` (the send seam forces `priority = Data` when
/// `!is_qos()`, so no peer ever fills the others). Every conduit is seeded from
/// the one OpenSyn/OpenAck `initial_sn` — zenoh seeds each priority Rx from the
/// single announced origin (SN-safety S2/S3).
///
/// The per-(priority,reliability) split is what makes a QoS session's RX gate
/// INDEPENDENT across priorities: a `high` frame at SN=5 and a `low` frame at
/// SN=3 both admit (they gate on SEPARATE conduits), where the pre-QoS single
/// gate would drop the second as out-of-window. That independence is the
/// property the priority-select multilink (R311y216) relies on.
#[derive(Debug, Clone, PartialEq, Eq)]
// Without `transport-qos` the struct is a single `RxSn` field whose `Default`
// is trivially derivable (clippy::derivable_impls); under the feature the
// `[RxSn; NUM]` array has no generic `Default` derive, so the seed-all-conduits
// default is written by hand below.
#[cfg_attr(not(feature = "transport-qos"), derive(Default))]
pub struct RxConduits {
    #[cfg(feature = "transport-qos")]
    conduits: [RxSn; crate::qos::Priority::NUM],
    #[cfg(not(feature = "transport-qos"))]
    conduit: RxSn,
}

#[cfg(feature = "transport-qos")]
impl Default for RxConduits {
    fn default() -> Self {
        Self {
            conduits: core::array::from_fn(|_| RxSn::default()),
        }
    }
}

impl RxConduits {
    /// The `(priority)` conduit — `conduits[priority]` under `transport-qos`,
    /// the single conduit otherwise (priority ignored, no cfg-skew), as a unicast
    /// sender's conduit is chosen.
    #[inline]
    fn select_mut(&mut self, _priority: crate::qos::Priority) -> &mut RxSn {
        #[cfg(feature = "transport-qos")]
        {
            _priority.of_mut(&mut self.conduits)
        }
        #[cfg(not(feature = "transport-qos"))]
        {
            &mut self.conduit
        }
    }

    /// Seed EVERY conduit one before `initial_sn` (the OpenSyn/OpenAck origin),
    /// so the first frame at exactly `initial_sn` passes [`RxSn::admit`] on any
    /// priority (SN-safety S2/S3 — all conduits share the one announced origin).
    pub fn seed(&mut self, mask: Sn, initial_sn: Sn) {
        #[cfg(feature = "transport-qos")]
        for c in &mut self.conduits {
            c.seed(mask, initial_sn);
        }
        #[cfg(not(feature = "transport-qos"))]
        self.conduit.seed(mask, initial_sn);
    }

    /// Admit one inbound frame SN on its `(priority, reliable)` conduit — the
    /// half-window [`RxSn::admit`] against THAT conduit's last accepted SN.
    /// Under a non-QoS session `priority` is `DEFAULT` and there is one conduit,
    /// so behavior is identical to the pre-QoS single gate.
    pub fn admit(
        &mut self,
        priority: crate::qos::Priority,
        mask: Sn,
        reliable: bool,
        sn: Sn,
    ) -> bool {
        self.select_mut(priority).admit(mask, reliable, sn)
    }

    /// [`Self::admit`] with the verdict of [`RxSn::admit_judged`]: the same
    /// conduit, the same baseline move, and a forward jump named.
    pub fn admit_judged(
        &mut self,
        priority: crate::qos::Priority,
        mask: Sn,
        reliable: bool,
        sn: Sn,
    ) -> RxAdmit {
        self.select_mut(priority).admit_judged(mask, reliable, sn)
    }
}

/// The word of a channel that has admitted nothing yet ([`RxSn`]'s `None`). No sequence number
/// is kept as it: each is kept below the top bit of its word ([`rx_word`]).
const RX_NONE: u64 = u64::MAX;

/// The word a channel holding `sn` keeps. The top bit is dropped: every ring the build runs lies
/// below it ([`SN_RES_WIDEST`]) and every judgement masks its distance first, so a number a peer
/// sent past the ring is judged as it would be whole.
fn rx_word(sn: Option<Sn>) -> u64 {
    sn.map_or(RX_NONE, |sn| to_wire(sn) & (u64::MAX >> 1))
}

/// The sequence number a channel's word holds.
fn word_rx(word: u64) -> Option<Sn> {
    (word != RX_NONE).then(|| from_wire(word))
}

/// One conduit of [`RxConduitWords`]: its two channels, a word each.
struct RxSnWords<W: WordCell> {
    reliable: W,
    best_effort: W,
}

/// Whether the member of a JOIN began again with it, by which its channels go back to what it states or
/// stay past it ([`RxConduitWords::seed_join`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JoinBegins {
    /// It goes on: one that states less than was heard came behind frames it was sent ahead of.
    No,
    /// It may have, as it states what it did before: it goes on where it states the number it sent last.
    Perhaps,
    /// What was heard is of a life before.
    Anew,
}

/// Whether a JOIN that states `next` for a channel that admitted `held` last states the number its
/// member sent last, and so neither a loss nor a number back: a node may write its JOIN so while it
/// sends. 0 after 0 is a node that opened its transport anew and counts from 0 again.
fn states_last(held: Option<Sn>, next: Sn) -> bool {
    next != 0 && held == Some(next)
}

impl<W: WordCell> RxSnWords<W> {
    fn new() -> Self {
        Self {
            reliable: W::new(RX_NONE),
            best_effort: W::new(RX_NONE),
        }
    }

    /// Both channels holding `held`.
    fn hold(&self, held: Option<Sn>) {
        for channel in [&self.reliable, &self.best_effort] {
            channel.store(rx_word(held), Ordering::Release);
        }
    }

    /// Each channel one before the next number a member's JOIN states for it, on the JOIN's ring; but
    /// where the member began again, one that admitted that very number last stays past it
    /// ([`states_last`]), and where it goes on, one that is past it already.
    fn seed_pair(&self, mask: Sn, next_reliable: Sn, next_best_effort: Sn, begins: JoinBegins) {
        let seeds = [
            (&self.reliable, next_reliable),
            (&self.best_effort, next_best_effort),
        ];
        for (channel, next) in seeds {
            let held = word_rx(channel.load(Ordering::Acquire));
            let stays = match begins {
                JoinBegins::No => {
                    states_last(held, next) || judge_rx(mask, held, next).0 == RxAdmit::Stale
                }
                JoinBegins::Perhaps => states_last(held, next),
                JoinBegins::Anew => false,
            };
            if !stays {
                channel.store(rx_word(Some(decrement(mask, next))), Ordering::Release);
            }
        }
    }

    /// How many numbers of each of the two channels a member's JOIN that states these next ones passes
    /// over ([`Self::seed_pair`], of a member that did not begin anew): those past the last one admitted
    /// and before the next one. `u32::MAX` of a channel that admitted nothing, whose start is not known.
    #[cfg(wz_group_counts_loss)]
    fn passed_over(&self, mask: Sn, next: MulticastRxPair) -> [u32; 2] {
        let pairs = [
            (&self.reliable, next.reliable),
            (&self.best_effort, next.best_effort),
        ];
        pairs.map(|(channel, next)| {
            let held = word_rx(channel.load(Ordering::Acquire));
            match (held, judge_rx(mask, held, decrement(mask, next)).0) {
                (None, _) => u32::MAX,
                (_, RxAdmit::Stale) => 0,
                (_, RxAdmit::Accept) => 1,
                (_, RxAdmit::Gap { missing }) => missing.saturating_add(1),
            }
        })
    }

    fn row(&self) -> RxSn {
        RxSn {
            reliable: word_rx(self.reliable.load(Ordering::Acquire)),
            best_effort: word_rx(self.best_effort.load(Ordering::Acquire)),
        }
    }

    /// Whether the channel would admit `sn` now, read off its word and written nowhere: the gate's
    /// verdict before it is taken ([`Self::admit_judged`] takes it).
    fn admits(&self, mask: Sn, reliable: bool, sn: Sn) -> bool {
        let channel = if reliable {
            &self.reliable
        } else {
            &self.best_effort
        };
        judge_rx(mask, word_rx(channel.load(Ordering::Acquire)), sn).0 != RxAdmit::Stale
    }

    /// [`RxSn::admit_judged`] on the channel's word: the baseline moves by a compare-and-swap of
    /// the word judged, so of two judges of one channel at once one moves it and the other judges
    /// again against what it moved. A stale frame writes nothing.
    fn admit_judged(&self, mask: Sn, reliable: bool, sn: Sn) -> RxAdmit {
        let channel = if reliable {
            &self.reliable
        } else {
            &self.best_effort
        };
        let mut word = channel.load(Ordering::Acquire);
        loop {
            let (verdict, held) = judge_rx(mask, word_rx(word), sn);
            if verdict == RxAdmit::Stale {
                return verdict;
            }
            match channel.compare_exchange(word, rx_word(held), Ordering::AcqRel, Ordering::Acquire)
            {
                Ok(_) => return verdict,
                Err(now) => word = now,
            }
        }
    }
}

/// The inbound SN gates of [`RxConduits`] and the ring they judge on, a link's for its one peer
/// and a group's for each member, each a word of the runtime's (`SessionRuntime::Word`: an atomic
/// where threads hold the session, a cell where one task does) and none under a lock: every
/// inbound `Frame` and `Fragment` is judged here, with a load and a compare-and-swap of its
/// channel's word. The receives of an aggregated session's links judge one set of gates; the
/// compare-and-swap orders two that judge one channel at once.
///
/// A link's ring is the one the peer's capabilities give, set with the seed of its admitted Open,
/// so a frame reads no row of the session's facts for it; a member's is the one its JOIN states. A seed and a clear write every channel, and neither runs while a
/// frame of the same transport is judged: a link's seed is the admitted Open's, before any data
/// frame, and its clear a reopen's, once the transport is gone; a member's seed is each of its
/// JOINs', made under the hold of the group's dispatcher its frames are judged under.
pub struct RxConduitWords<W: WordCell> {
    ring: W,
    #[cfg(feature = "transport-qos")]
    conduits: [RxSnWords<W>; crate::qos::Priority::NUM],
    #[cfg(not(feature = "transport-qos"))]
    conduit: RxSnWords<W>,
}

impl<W: WordCell> RxConduitWords<W> {
    /// Gates that have admitted nothing yet, on the ring of `mask`.
    pub fn new(mask: Sn) -> Self {
        Self {
            ring: W::new(to_wire(mask)),
            #[cfg(feature = "transport-qos")]
            conduits: core::array::from_fn(|_| RxSnWords::new()),
            #[cfg(not(feature = "transport-qos"))]
            conduit: RxSnWords::new(),
        }
    }

    /// The ring the gates judge on.
    #[inline]
    pub fn ring(&self) -> Sn {
        from_wire(self.ring.load(Ordering::Acquire))
    }

    /// Judge on the ring of `mask` from now on: the peer's capabilities were written.
    #[inline]
    pub fn set_ring(&self, mask: Sn) {
        self.ring.store(to_wire(mask), Ordering::Release);
    }

    /// Whether `sn` followed `since` on the reliable channel of `priority`, both numbers it admitted
    /// or passed: `since` lies further behind the one it admitted last. Read over the whole ring, so a
    /// `since` more than half of it behind is not taken for one ahead.
    #[cfg(all(
        feature = "storage-profile",
        feature = "session-unicast",
        feature = "codec-frame"
    ))]
    pub(crate) fn follows(&self, priority: crate::qos::Priority, since: Sn, sn: Sn) -> bool {
        let Some(last) = self.select(priority).row().reliable else {
            return false;
        };
        let behind = |at: Sn| last.wrapping_sub(at) & self.ring();
        behind(sn) < behind(since)
    }

    /// The last number the reliable channel of `priority` admitted or was seeded behind.
    #[cfg(wz_keeps_unmet)]
    pub(crate) fn last(&self, priority: crate::qos::Priority) -> Option<Sn> {
        self.select(priority).row().reliable
    }

    /// The `(priority)` conduit, as [`RxConduits::select_mut`] picks it.
    #[inline]
    fn select(&self, _priority: crate::qos::Priority) -> &RxSnWords<W> {
        #[cfg(feature = "transport-qos")]
        {
            _priority.of(&self.conduits)
        }
        #[cfg(not(feature = "transport-qos"))]
        {
            &self.conduit
        }
    }

    /// Every conduit's channels holding `held`.
    fn hold(&self, held: Option<Sn>) {
        #[cfg(feature = "transport-qos")]
        for conduit in &self.conduits {
            conduit.hold(held);
        }
        #[cfg(not(feature = "transport-qos"))]
        self.conduit.hold(held);
    }

    /// Seed every conduit one before `initial_sn` on the gates' ring, as [`RxConduits::seed`].
    pub fn seed(&self, initial_sn: Sn) {
        self.hold(Some(decrement(self.ring(), initial_sn)));
    }

    /// Seed from a member's JOIN that states one pair of next numbers, its DEFAULT conduit's
    /// (zenoh-pico's `_z_conduit_sn_list_decrement`): the gates judge on the JOIN's ring from now
    /// on, each channel of the DEFAULT conduit holds one before the number the JOIN states for it,
    /// and every other conduit the ring's origin, whatever an earlier JOIN of the member seeded
    /// there (zenoh-pico re-copies the whole `_sn_rx_sns` from every JOIN).
    ///
    /// `begins` is whether the member began again with this JOIN: from one that did not no channel goes
    /// back.
    pub fn seed_join(&self, mask: Sn, next_reliable: Sn, next_best_effort: Sn, begins: JoinBegins) {
        self.set_ring(mask);
        let stated = self.select(crate::qos::Priority::DEFAULT);
        #[cfg(feature = "transport-qos")]
        for conduit in &self.conduits {
            if !core::ptr::eq(conduit, stated) {
                conduit.hold(Some(0));
            }
        }
        stated.seed_pair(mask, next_reliable, next_best_effort, begins);
    }

    /// Seed from a member's JOIN that states a pair of next numbers for every priority: each
    /// conduit one before its own pair on the JOIN's ring (zenoh's
    /// `priority_rx[i].sync(next_sns[i])`, multicast/transport.rs), not from one origin as
    /// [`Self::seed`] seeds a link's, which would refuse as stale a stream whose numbers lie far
    /// from the DEFAULT conduit's. `begins` as [`Self::seed_join`]'s.
    #[cfg(feature = "transport-qos")]
    pub fn seed_join_per_priority(
        &self,
        mask: Sn,
        pairs: &[MulticastRxPair; crate::qos::Priority::NUM],
        begins: JoinBegins,
    ) {
        self.set_ring(mask);
        for (conduit, pair) in self.conduits.iter().zip(pairs) {
            conduit.seed_pair(mask, pair.reliable, pair.best_effort, begins);
        }
    }

    /// How many numbers a JOIN that states these next ones passes over, of a member that did not begin
    /// anew and was heard at the gates of `rows`, which count by one run of numbers: of each channel those
    /// past what any of them admitted. `by_priority` where it states a pair for each priority
    /// ([`Self::seed_join_per_priority`]), else `stated` for the DEFAULT conduit alone
    /// ([`Self::seed_join`]). Asked before the JOIN seeds them.
    #[cfg(wz_group_counts_loss)]
    pub(crate) fn passed_over<'a, I: Iterator<Item = &'a Self>>(
        rows: impl Fn() -> I,
        mask: Sn,
        stated: MulticastRxPair,
        by_priority: Option<&[MulticastRxPair; crate::qos::Priority::NUM]>,
    ) -> u32
    where
        W: 'a,
    {
        let least =
            |passed: [u32; 2], more: [u32; 2]| [passed[0].min(more[0]), passed[1].min(more[1])];
        let sum = |over: u32, passed: [u32; 2]| {
            let known = passed.into_iter().filter(|passed| *passed != u32::MAX);
            known.fold(over, u32::saturating_add)
        };
        #[cfg(feature = "transport-qos")]
        if let Some(pairs) = by_priority {
            return pairs.iter().enumerate().fold(0, |over, (at, pair)| {
                let conduits = rows().filter_map(|row| row.conduits.get(at));
                let passed = conduits.map(|conduit| conduit.passed_over(mask, *pair));
                sum(over, passed.fold([u32::MAX; 2], least))
            });
        }
        #[cfg(not(feature = "transport-qos"))]
        let _ = by_priority;
        let conduits = rows().map(|row| row.select(crate::qos::Priority::DEFAULT));
        let passed = conduits.map(|conduit| conduit.passed_over(mask, stated));
        sum(0, passed.fold([u32::MAX; 2], least))
    }

    /// Whether a number of the DEFAULT conduit's reliable channel before `next`, the one a member's
    /// JOIN states it sends next, was not heard.
    pub fn lost_before(&self, next: Sn) -> bool {
        self.admits(
            crate::qos::Priority::DEFAULT,
            true,
            decrement(self.ring(), next),
        )
    }

    /// Whether a member's JOIN that states `next` for the DEFAULT conduit's reliable channel says that
    /// it numbers anew from a number heard already.
    pub fn numbers_anew(&self, next: Sn) -> bool {
        !states_last(self.last_reliable(), next)
            && !self.admits(crate::qos::Priority::DEFAULT, true, next)
    }

    /// The number the DEFAULT conduit's reliable channel stands at: the one it admitted last, or the
    /// one before its seed.
    pub fn last_reliable(&self) -> Option<Sn> {
        self.select(crate::qos::Priority::DEFAULT).row().reliable
    }

    /// Whether `sn` is the next number of the reliable channel of `priority`.
    #[cfg(feature = "session-multicast")]
    #[inline]
    pub(crate) fn is_next(&self, priority: crate::qos::Priority, sn: Sn) -> bool {
        let last = word_rx(self.select(priority).reliable.load(Ordering::Acquire));
        last.is_some_and(|last| last.wrapping_add(1) & self.ring() == sn)
    }

    /// The DEFAULT conduit's reliable channel back to standing at `last`, which it stood at before.
    #[cfg(feature = "session-multicast")]
    pub(crate) fn go_back(&self, last: Sn) {
        let stated = self.select(crate::qos::Priority::DEFAULT);
        stated
            .reliable
            .store(rx_word(Some(last)), Ordering::Release);
    }

    /// Every channel back to having admitted nothing; the ring stays.
    pub fn clear(&self) {
        self.hold(None);
    }

    /// Whether the `(priority, reliable)` channel would admit `sn` now, on the gates' ring: the
    /// verdict of [`Self::admit_judged`] read and not taken, its baseline left where it is.
    pub fn admits(&self, priority: crate::qos::Priority, reliable: bool, sn: Sn) -> bool {
        self.select(priority).admits(self.ring(), reliable, sn)
    }

    /// [`RxConduits::admit_judged`] on the gates' ring, under no lock.
    #[inline]
    pub fn admit_judged(&self, priority: crate::qos::Priority, reliable: bool, sn: Sn) -> RxAdmit {
        self.select(priority)
            .admit_judged(self.ring(), reliable, sn)
    }

    /// Whether `sn`, which the gate admitted on the `(priority, reliable)` channel `missing`
    /// numbers past the one before it, is the first number the gates admitted since they were
    /// seeded at `seed`: that channel stood at `seed` before it, and every other channel stands
    /// there still. Read after the admission, on the cold path of a gap, so the frames' path keeps
    /// no word more.
    pub fn first_since_seed(
        &self,
        seed: Sn,
        priority: crate::qos::Priority,
        reliable: bool,
        sn: Sn,
        missing: u32,
    ) -> bool {
        let distance = sn.wrapping_sub(seed) & self.ring();
        if distance < 2 || saturating_u32(distance.saturating_sub(1)) != missing {
            return false;
        }
        let moved = self.select(priority);
        let untouched = |conduit: &RxSnWords<W>| {
            let row = conduit.row();
            let here = core::ptr::eq(conduit, moved);
            ((here && reliable) || row.reliable == Some(seed))
                && ((here && !reliable) || row.best_effort == Some(seed))
        };
        #[cfg(feature = "transport-qos")]
        {
            self.conduits.iter().all(untouched)
        }
        #[cfg(not(feature = "transport-qos"))]
        {
            untouched(&self.conduit)
        }
    }

    /// The gates as a row, each channel read once: a copy, for a reader of all of them.
    pub fn row(&self) -> RxConduits {
        #[cfg(feature = "transport-qos")]
        {
            let mut row = RxConduits::default();
            for (to, from) in row.conduits.iter_mut().zip(&self.conduits) {
                *to = from.row();
            }
            row
        }
        #[cfg(not(feature = "transport-qos"))]
        {
            RxConduits {
                conduit: self.conduit.row(),
            }
        }
    }
}

/// R311y227 (transport-qos) — the multicast TX per-priority SN conduits: ONE
/// [`TxSn`] per `Priority` conduit when `transport-qos` compiles (the multicast
/// mirror of the unicast conduits' `crate::transport_tx::ConduitTxSn` and the RX
/// [`RxConduits`]), else the single 2-channel [`TxSn`] — the pico-faithful
/// multicast default (zenoh-pico multicast is ALWAYS non-qos, its JOIN sends
/// `_is_qos = false`, `src/transport/multicast/transport.c:125`). The array SHAPE
/// is compile-time behind the feature (no runtime `is_qos` heap sizing on an MCU
/// no-alloc build, which never compiles `transport-qos`); a multicast session
/// that has not negotiated is_qos mints only `conduit[Priority::DEFAULT]` — the
/// group's transmit state (`crate::transport_tx::GroupTx`) forces `priority =
/// Data` unless the group is_qos, so no non-DEFAULT frame ever rides (else a
/// non-qos / pico receiver would `bail!("Unknown priority")`,
/// zenoh `io/zenoh-transport/src/multicast/rx.rs`).
///
/// The multicast drive loop owns one instance; each outbound data frame mints
/// its `(priority, reliable)` conduit's next SN, and the periodic JOIN beacon
/// advertises the LIVE `next_*` values. A non-qos JOIN advertises the one
/// DEFAULT conduit ([`Self::advertise_default`]); a qos JOIN additionally
/// advertises all `Priority::NUM` conduits in its `ext_qos` (zenoh's
/// `Join.ext_qos`, `commons/zenoh-protocol/src/transport/join.rs`
/// @ `pub ext_qos: Option<ext::QoSType>`).
///
/// The unicast conduits' numbers are each held under its conduit's lock; the
/// multicast drive loop is a SINGLE task that owns `&mut` its conduits, so a
/// plain [`TxSn`] it holds is sufficient.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MulticastTxConduits {
    #[cfg(feature = "transport-qos")]
    conduits: [TxSn; crate::qos::Priority::NUM],
    #[cfg(not(feature = "transport-qos"))]
    conduit: TxSn,
}

impl MulticastTxConduits {
    /// A fresh announcer on the ring of `mask`: every conduit starts at 0, like
    /// [`TxSn::new`] (the JOIN advertisement makes any start valid).
    pub fn new(mask: Sn) -> Self {
        #[cfg(feature = "transport-qos")]
        {
            Self {
                conduits: core::array::from_fn(|_| TxSn::new(mask)),
            }
        }
        #[cfg(not(feature = "transport-qos"))]
        {
            Self {
                conduit: TxSn::new(mask),
            }
        }
    }

    /// The shared ring mask (every conduit is built on the same `mask`, so the
    /// DEFAULT conduit's is authoritative) — the fragment walk's masking point.
    pub fn mask(&self) -> Sn {
        self.advertise_default().mask
    }

    /// Test-only mutable handle on the DEFAULT (Data) conduit — the fragment
    /// re-frame tests pin a specific `next_reliable` ring position (to fix the
    /// VLE-width body offset) without minting to it. Not a production path (the
    /// emit only ever [`Self::mint`]s). Gated on `transport-fragmentation` — its
    /// sole consumer is the oversize-fragment re-frame test, which itself needs
    /// the fragmentation codec.
    #[cfg(test)]
    #[cfg(all(feature = "transport-fragmentation", feature = "alloc"))]
    pub(crate) fn default_conduit_mut(&mut self) -> &mut TxSn {
        self.select_mut(crate::qos::Priority::DEFAULT)
    }

    /// The `(priority)` conduit — `conduits[priority]` under `transport-qos`, the
    /// single conduit otherwise (priority ignored, no cfg-skew — mirrors
    /// [`RxConduits::select_mut`]).
    #[inline]
    fn select_mut(&mut self, _priority: crate::qos::Priority) -> &mut TxSn {
        #[cfg(feature = "transport-qos")]
        {
            _priority.of_mut(&mut self.conduits)
        }
        #[cfg(not(feature = "transport-qos"))]
        {
            &mut self.conduit
        }
    }

    /// The `(priority)` conduit, read: as [`Self::select_mut`] picks it.
    #[inline]
    fn select(&self, _priority: crate::qos::Priority) -> &TxSn {
        #[cfg(feature = "transport-qos")]
        {
            _priority.of(&self.conduits)
        }
        #[cfg(not(feature = "transport-qos"))]
        {
            &self.conduit
        }
    }

    /// The SN the next mint on the `(priority, reliable)` conduit takes, read and not taken.
    pub fn next(&self, priority: crate::qos::Priority, reliable: bool) -> Sn {
        let conduit = self.select(priority);
        if reliable {
            conduit.next_reliable
        } else {
            conduit.next_best_effort
        }
    }

    /// Mint the next SN for a `(priority, reliable)` conduit: the current `next_*`
    /// on THAT conduit, advanced one step. Under a non-qos multicast session the
    /// emit seam passes `Priority::DEFAULT` and there is one conduit, so behavior
    /// is byte-identical to the pre-QoS single [`TxSn::mint`].
    pub fn mint(&mut self, priority: crate::qos::Priority, reliable: bool) -> Sn {
        self.select_mut(priority).mint(reliable)
    }

    /// R2929 — the transport message carrying `sn` on the `(priority, reliable)`
    /// conduit has been WRITTEN ([`TxSn::written`]). A loop whose sends pass
    /// through a queue keeps a second set of conduits advanced only by this,
    /// and advertises THAT in its JOIN: a receiver re-seeds its expected SN
    /// from every JOIN (`MulticastDispatcher::meet_join`, as zenoh-pico's
    /// `_z_multicast_handle_join_inner` does), so a JOIN that advertised an SN
    /// minted but still queued would make the receiver drop that message as
    /// stale when it arrives.
    pub fn written(&mut self, priority: crate::qos::Priority, reliable: bool, sn: Sn) {
        self.select_mut(priority).written(reliable, sn);
    }

    /// The next SN the `(priority, reliable)` conduit will write is `next`, on its ring: what a
    /// sender whose numbers are kept elsewhere (a group's transmit state) tells the announcer its
    /// JOIN is encoded from.
    pub fn set_next(&mut self, priority: crate::qos::Priority, reliable: bool, next: Sn) {
        let conduit = self.select_mut(priority);
        let mask = conduit.mask;
        let slot = if reliable {
            &mut conduit.next_reliable
        } else {
            &mut conduit.next_best_effort
        };
        *slot = next & mask;
    }

    /// Take from `next` the numbers of a sender that keeps them elsewhere (a group's transmit
    /// state), asking it only of the channels the JOIN states: each priority's two where the group
    /// carries priorities (`per_priority`, which only a build with `transport-qos` can), the
    /// DEFAULT conduit's two otherwise, which is all a JOIN without the QoS extension states, as
    /// zenoh-pico's JOIN reads its transport's two numbers and no other
    /// (`vendor/zenoh-pico/src/transport/multicast/lease.c` @
    /// `next_sn._val._plain._reliable = ztm->_common._sn_tx_reliable;`).
    pub fn take_next(
        &mut self,
        per_priority: bool,
        mut next: impl FnMut(crate::qos::Priority, bool) -> Sn,
    ) {
        let mut take = |priority| {
            for reliable in [true, false] {
                self.set_next(priority, reliable, next(priority, reliable));
            }
        };
        #[cfg(feature = "transport-qos")]
        if per_priority {
            for wire in 0..crate::qos::Priority::NUM as u8 {
                take(crate::qos::Priority::from_wire(wire));
            }
            return;
        }
        #[cfg(not(feature = "transport-qos"))]
        let _ = per_priority;
        take(crate::qos::Priority::DEFAULT);
    }

    /// The DEFAULT-priority conduit as a plain [`TxSn`] snapshot — the source of
    /// the single-conduit JOIN advertisement (`Join.next_sn`, and the whole beacon
    /// on a non-qos session). Zenoh's qos JOIN sets `next_sn = PrioritySn::DEFAULT`
    /// (a dummy — the real per-priority SNs ride `ext_qos`,
    /// `io/zenoh-transport/src/multicast/link.rs:487`); wz advertises the live
    /// DEFAULT conduit here, identical on a non-qos session.
    pub fn advertise_default(&self) -> TxSn {
        #[cfg(feature = "transport-qos")]
        {
            *crate::qos::Priority::DEFAULT.of(&self.conduits)
        }
        #[cfg(not(feature = "transport-qos"))]
        {
            self.conduit
        }
    }

    /// The live `next_*` of every priority conduit, for the qos JOIN's `ext_qos`
    /// advertisement (zenoh `Box<[PrioritySn; NUM]>`). Only present under
    /// `transport-qos` (a non-qos build advertises the single conduit via
    /// [`Self::advertise_default`]).
    #[cfg(feature = "transport-qos")]
    pub fn advertise_per_priority(&self) -> [TxSn; crate::qos::Priority::NUM] {
        self.conduits
    }
}

/// The next numbers a member's JOIN states for one conduit's two channels: a qos JOIN's
/// extension states one pair for each priority, from which
/// `RxConduitWords::seed_join_per_priority` seeds the member's gates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MulticastRxPair {
    pub reliable: Sn,
    pub best_effort: Sn,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A place's numbers are taken on their channel and their conduit, read on the ring stated last,
    /// and all started at the origin: a place of one conduit whatever the priority named, a group's
    /// of every priority each conduit apart where the build carries priorities. Turned red by a
    /// channel the other's mint moves, a count read unmasked, a start that misses a conduit or a
    /// channel, or a place of one conduit that reads the priority.
    #[test]
    fn a_places_numbers_are_taken_on_their_channel_and_start_at_the_origin() {
        use crate::qos::Priority;
        let mut one = ConduitSn::new(0, 0x7F);
        one.start_at(0x7F + 6);
        assert_eq!(one.next(Priority::DEFAULT, true), 5);
        assert_eq!(one.mint_on(Priority::RealTime, true, 0x7F), 5);
        assert_eq!(one.next(Priority::Background, true), 6);
        assert_eq!(one.next(Priority::DEFAULT, false), 5, "the other channel");
        one.on_ring(0x3FFF);
        assert_eq!(
            one.next(Priority::DEFAULT, true),
            0x7F + 7,
            "the count kept, read on the new ring"
        );

        let mut every = PlaceSn::<[[Sn; 2]; GROUP_SN_CONDUITS]>::new(0, 0x7F);
        every.start_at(9);
        assert_eq!(every.mint_on(Priority::DEFAULT, false, 0x7F), 9);
        assert_eq!(every.next(Priority::DEFAULT, false), 10);
        #[cfg(feature = "transport-qos")]
        assert_eq!(
            every.next(Priority::Background, false),
            9,
            "another conduit"
        );
        assert_eq!(every.next(Priority::DEFAULT, true), 9);
        let unsized_form: &mut PlaceSn = &mut every;
        assert_eq!(unsized_form.mint_on(Priority::DEFAULT, false, 0x7F), 10);
        assert_eq!(every.count(Priority::DEFAULT, false), 11);
    }

    /// A number taken for a frame is behind the channel's next where one between was left out, on
    /// a ring that turned or not, and the count is kept past the ring. Turned red by a count that
    /// moves by one whatever was taken, by one cut to the ring, or by one that moves the other
    /// channel's.
    #[test]
    fn a_number_taken_ahead_leaves_out_the_ones_before_it() {
        use crate::qos::Priority;
        let mut one = ConduitSn::new(0, 0x7F);
        one.start_at(0x7F + 0x7F);
        one.take(Priority::DEFAULT, true, 0x7E);
        assert_eq!(one.next(Priority::DEFAULT, true), 0x7F, "the next one");
        one.take(Priority::DEFAULT, true, 0);
        assert_eq!(one.next(Priority::DEFAULT, true), 1, "one left out");
        assert_eq!(one.count(Priority::DEFAULT, true), 0x7F + 0x7F + 3);
        assert_eq!(
            one.next(Priority::DEFAULT, false),
            0x7E,
            "the other channel"
        );
    }

    /// A place of a conduit for each priority numbers each by its own row, whatever priorities the
    /// build sends on: the row is read off how many the place has. Turned red by a row that is one
    /// for every priority.
    #[test]
    fn a_place_of_every_conduit_keeps_a_count_for_each_priority() {
        use crate::qos::Priority;
        let mut every = PlaceSn::<[[Sn; 2]; Priority::NUM]>::new(0, 0x7F);
        let priorities = [
            Priority::Control,
            Priority::RealTime,
            Priority::InteractiveHigh,
            Priority::InteractiveLow,
            Priority::DataHigh,
            Priority::Data,
            Priority::DataLow,
            Priority::Background,
        ];
        for (taken, priority) in (0..).zip(priorities) {
            for _ in 0..taken {
                every.mint_on(priority, true, 0x7F);
            }
        }
        for (taken, priority) in (0..).zip(priorities) {
            assert_eq!(every.count(priority, true), taken, "{priority:?}");
            assert_eq!(every.count(priority, false), 0, "{priority:?}");
        }
    }

    /// Each channel a place sends on has a bit of its own: the two of a place of one conduit
    /// whatever the priority named, and two a conduit where it has one for each. Turned red by a
    /// bit two channels share, or by one that is no channel's.
    #[test]
    fn each_channel_of_a_place_has_a_bit_of_its_own() {
        use crate::qos::Priority;
        let one = ConduitSn::new(0, 0x7F);
        for priority in [Priority::DEFAULT, Priority::Background] {
            assert_eq!(one.channel(priority, false), 0b01);
            assert_eq!(one.channel(priority, true), 0b10);
        }
        let every = PlaceSn::<[[Sn; 2]; Priority::NUM]>::new(0, 0x7F);
        assert_eq!(every.channel(Priority::Control, false), 1);
        assert_eq!(every.channel(Priority::RealTime, false), 1 << 2);
        assert_eq!(every.channel(Priority::Data, true), 1 << 11);
        assert_eq!(every.channel(Priority::Background, true), 1 << 15);
    }

    /// A frame numbered on any channel moves what a place numbered in all by one, over the wrap of a
    /// channel's count and of the sum. Turned red by a sum that stands still, or by one that leaves a
    /// conduit or a channel of it out.
    #[cfg(all(feature = "storage-profile", feature = "session-unicast"))]
    #[test]
    fn what_a_place_numbered_moves_with_every_channel() {
        use crate::qos::Priority;
        let mut every = PlaceSn::<[[Sn; 2]; Priority::NUM]>::new(0, 0x7F);
        assert_eq!(every.numbered(), 0);
        for (numbered, priority, reliable) in [
            (1, Priority::Control, false),
            (2, Priority::RealTime, true),
            (3, Priority::Data, true),
            (4, Priority::Data, false),
            (5, Priority::Data, true),
            (6, Priority::Background, false),
        ] {
            every.mint_on(priority, reliable, 0x7F);
            assert_eq!(every.numbered(), numbered, "{priority:?}, {reliable}");
        }

        let mut one = ConduitSn::new(Sn::MAX, 0x7F);
        assert_eq!(one.numbered(), Sn::MAX - 1, "the sum wraps");
        one.mint_on(Priority::DEFAULT, false, 0x7F);
        assert_eq!(one.numbered(), Sn::MAX, "a count wraps");
        one.mint_on(Priority::DEFAULT, true, 0x7F);
        assert_eq!(one.numbered(), 0, "both wrapped");
    }

    /// A peer has as many channels as a place that sends on every conduit the build carries, and a
    /// place's ring is the one its sender stated last. Turned red by a count of channels that is not
    /// two a conduit, or by a ring that stays the one the place was made with.
    #[test]
    fn a_peer_has_a_channel_for_each_a_groups_place_sends_on() {
        use crate::qos::Priority;
        let mut every = PlaceSn::<[[Sn; 2]; GROUP_SN_CONDUITS]>::new(0, 0x7F);
        assert_eq!(every.ring(), 0x7F);
        every.on_ring(0x3FFF);
        assert_eq!(every.ring(), 0x3FFF);
        let channels = (0..Priority::NUM as u8)
            .map(Priority::from_wire)
            .flat_map(|priority| [true, false].map(|reliable| every.channel(priority, reliable)))
            .fold(0, |channels, channel| channels | channel);
        assert_eq!(channels.count_ones() as usize, PEER_CHANNELS);
    }

    /// A count steps past its word and what it takes is still its position on the ring: a 28-bit
    /// ring wraps to 0 where the count crosses 2^32, and the channel steps on from there. Turned
    /// red by a take that masks after stepping, or one that moves the other channel.
    #[test]
    fn a_count_past_32_bits_takes_its_ring_position() {
        use crate::qos::Priority;
        let mask = mask_from_res(0x02);
        let mut tx = ConduitSn::new(from_wire(u64::from(u32::MAX)), Sn::MAX);
        assert_eq!(
            to_wire(tx.mint_on(Priority::DEFAULT, true, mask)),
            0x0FFF_FFFF
        );
        assert_eq!(
            to_wire(tx.mint_on(Priority::DEFAULT, true, mask)),
            0,
            "the count crossed 2^32 at the seam"
        );
        assert_eq!(to_wire(tx.mint_on(Priority::DEFAULT, true, mask)), 1);
        assert_eq!(
            to_wire(tx.mint_on(Priority::DEFAULT, false, mask)),
            0x0FFF_FFFF,
            "the other channel did not move"
        );
    }

    /// The 2-bit wire codes map to the zenoh-pico `_z_sn_max` masks
    /// (utils.c: U8_MAX>>1 / U16_MAX>>2 / U32_MAX>>4 / U64_MAX>>1).
    #[test]
    fn mask_mapping_mirrors_pico() {
        assert_eq!(mask_from_res(0x00), 0x7F);
        assert_eq!(mask_from_res(0x01), 0x3FFF);
        assert_eq!(mask_from_res(0x02), 0x0FFF_FFFF);
        let widest = if SN_RESOLUTION_HAS_64 {
            u64::MAX >> 1
        } else {
            u64::from(u32::MAX >> 1)
        };
        assert_eq!(to_wire(mask_from_res(0x03)), widest);
    }

    /// The masks are spelled out, and both sides of each edge are checked: an
    /// SN equal to a mask fits it, one past it needs the next. Past the 28-bit
    /// ring the answer is the widest ring the build runs.
    #[test]
    fn the_narrowest_mask_covering_an_sn_is_the_first_that_holds_it() {
        let widest = mask_from_res(SN_RES_WIDEST);
        for (sn, mask) in [
            (0, 0x7F),
            (127, 0x7F),
            (128, 0x3FFF),
            (0x3FFF, 0x3FFF),
            (0x4000, 0x0FFF_FFFF),
            (1 << 20, 0x0FFF_FFFF),
            (0x0FFF_FFFF, 0x0FFF_FFFF),
            (0x1000_0000, widest),
            (Sn::MAX, widest),
        ] {
            assert_eq!(narrowest_mask_covering(sn), mask, "sn {sn}");
        }
    }

    /// A sender's numbers are asked only of the channels the JOIN states: the DEFAULT conduit's two
    /// for a group without priorities, in every build, and each priority's two for a group with
    /// them where the build carries priorities, each taken where the JOIN reads it. Turned red by a
    /// take that asks every priority of a group that states one pair, or one that leaves a
    /// priority of a group with priorities unasked.
    #[test]
    fn a_join_asks_the_sender_only_for_the_numbers_it_states() {
        use crate::qos::Priority;
        let mask = mask_from_res(0x02);
        let number = |priority: Priority, reliable: bool| {
            Sn::from(priority.wire_byte()) * 2 + Sn::from(reliable) + 10
        };
        let default_pair = [(Priority::DEFAULT, true), (Priority::DEFAULT, false)];

        let mut asked = std::vec::Vec::new();
        let mut on = MulticastTxConduits::new(mask);
        on.take_next(false, |priority, reliable| {
            asked.push((priority, reliable));
            number(priority, reliable)
        });
        assert_eq!(
            asked, default_pair,
            "one pair for a group without priorities"
        );
        let default = on.advertise_default();
        assert_eq!(
            (default.next_reliable, default.next_best_effort),
            (
                number(Priority::DEFAULT, true),
                number(Priority::DEFAULT, false)
            )
        );
        #[cfg(feature = "transport-qos")]
        for (wire, conduit) in on.advertise_per_priority().iter().enumerate() {
            if wire != usize::from(Priority::DEFAULT.wire_byte()) {
                assert_eq!(*conduit, TxSn::new(mask), "priority {wire} is left as made");
            }
        }

        asked.clear();
        let mut on = MulticastTxConduits::new(mask);
        on.take_next(true, |priority, reliable| {
            asked.push((priority, reliable));
            number(priority, reliable)
        });
        #[cfg(feature = "transport-qos")]
        {
            assert_eq!(asked.len(), 2 * Priority::NUM, "every priority's pair");
            for (wire, conduit) in on.advertise_per_priority().iter().enumerate() {
                let priority = Priority::from_wire(wire as u8);
                assert_eq!(
                    (conduit.next_reliable, conduit.next_best_effort),
                    (number(priority, true), number(priority, false)),
                    "priority {wire}"
                );
            }
        }
        #[cfg(not(feature = "transport-qos"))]
        assert_eq!(
            asked, default_pair,
            "a build without priorities states one pair"
        );
    }

    /// Forward steps within half the ring precede; equality and stale
    /// (backward) SNs do not.
    #[test]
    fn precedes_basic_ordering() {
        let mask = mask_from_res(0x00); // 7-bit ring, half = 63
        assert!(precedes(mask, 0, 1));
        assert!(precedes(mask, 0, 63), "exactly half is still ahead");
        assert!(
            !precedes(mask, 0, 64),
            "past half-window is stale/ambiguous"
        );
        assert!(!precedes(mask, 5, 5), "duplicate SN is not ahead");
        assert!(!precedes(mask, 5, 4), "backward step is stale");
    }

    /// Precedence is modular: wrap-around across the ring boundary stays
    /// within the half-window (the property a plain `<` compare breaks).
    #[test]
    fn precedes_wraps_around_ring() {
        let mask = mask_from_res(0x00); // ring size 128
        assert!(precedes(mask, 127, 0), "127 -> 0 wraps forward");
        assert!(precedes(mask, 120, 10), "distance 18 across the seam");
        assert!(
            !precedes(mask, 0, 127),
            "0 -> 127 is distance 127 = backward"
        );
    }

    /// Seeding a baseline with [`decrement`] admits the very first frame
    /// at the JOIN-advertised `next_sn` (the §3.2 `init_rx_seq` contract).
    #[test]
    fn decrement_seeds_baseline_for_next_sn() {
        let mask = mask_from_res(0x02);
        let next_sn = 42;
        let baseline = decrement(mask, next_sn);
        assert!(precedes(mask, baseline, next_sn));
        // next_sn = 0 wraps the baseline to the ring top and still admits.
        let baseline = decrement(mask, 0);
        assert_eq!(baseline, mask);
        assert!(precedes(mask, baseline, 0));
    }

    /// Consecutive is the distance-1 ring check: it holds across the seam
    /// (`mask -> 0`) and rejects duplicates, gaps, and backward steps —
    /// the `_z_sn_consecutive` contract the reassembly continuation gate
    /// mirrors.
    #[test]
    fn consecutive_holds_across_ring_seam() {
        let mask = mask_from_res(0x02);
        assert!(consecutive(mask, 5, 6));
        assert!(consecutive(mask, mask, 0), "seam step mask -> 0");
        assert!(!consecutive(mask, 5, 5), "duplicate is not consecutive");
        assert!(!consecutive(mask, 5, 7), "gap is not consecutive");
        assert!(!consecutive(mask, 6, 5), "backward step is not consecutive");
        // A non-canonical wire value of the same residue still passes
        // (the masked-subtraction form, not a canonical-form compare).
        assert!(consecutive(mask, mask, 2 * (mask + 1)));
    }

    /// Increment walks the ring and wraps at the mask (TX mint step).
    #[test]
    fn increment_wraps_at_mask() {
        let mask = mask_from_res(0x01);
        assert_eq!(increment(mask, 0), 1);
        assert_eq!(increment(mask, mask), 0);
    }

    /// R311ke — [`RxSn`] seeds both channels from `initial_sn` and gates
    /// per channel: the first frame at `initial_sn` passes, a duplicate or
    /// backward SN is rejected, and the channels track independently.
    #[test]
    fn rx_sn_seeds_and_gates_per_channel() {
        let mask = mask_from_res(0x00);
        let mut rx = RxSn::default();
        rx.seed(mask, 42);
        assert!(rx.admit(mask, true, 42), "first frame at initial_sn passes");
        assert!(!rx.admit(mask, true, 42), "duplicate SN is stale");
        assert!(!rx.admit(mask, true, 41), "backward SN is stale");
        assert!(rx.admit(mask, true, 43), "next forward SN passes");
        // The best-effort channel still sits at the seed baseline.
        assert!(
            rx.admit(mask, false, 42),
            "channels gate independently (best-effort untouched by reliable)"
        );
    }

    /// An unseeded [`RxSn`] channel admits the first frame and tracks from
    /// it (permissive baseline for a non-conforming peer that skipped the
    /// handshake seeding) — subsequent stale SNs still drop.
    #[test]
    fn rx_sn_unseeded_admits_first_then_gates() {
        let mask = mask_from_res(0x00);
        let mut rx = RxSn::default();
        assert!(
            rx.admit(mask, true, 7),
            "unseeded channel admits-and-tracks"
        );
        assert!(!rx.admit(mask, true, 7), "then gates duplicates");
        assert!(!rx.admit(mask, true, 7 + 65), "past half-window is stale");
    }

    /// A forward jump of `k` is a gap of `k - 1` missing frames and moves the
    /// baseline; equal, backward and past-half-window frames are stale and
    /// leave it where it was.
    #[test]
    fn rx_sn_judged_names_a_forward_gap() {
        let mask = mask_from_res(0x00); // half = 63
        let mut rx = RxSn::default();
        rx.seed(mask, 10);
        assert_eq!(rx.admit_judged(mask, true, 10), RxAdmit::Accept);
        assert_eq!(rx.admit_judged(mask, true, 11), RxAdmit::Accept);
        assert_eq!(
            rx.admit_judged(mask, true, 14),
            RxAdmit::Gap { missing: 2 },
            "11 -> 14 lost 12 and 13"
        );
        assert_eq!(
            rx.admit_judged(mask, true, 14),
            RxAdmit::Stale,
            "the baseline moved to the gapped frame"
        );
        assert_eq!(rx.admit_judged(mask, true, 13), RxAdmit::Stale);
        assert_eq!(rx.admit_judged(mask, true, 15), RxAdmit::Accept);
        assert_eq!(
            rx.admit_judged(mask, true, 15 + 64),
            RxAdmit::Stale,
            "past half the ring is not a jump forward"
        );
        assert_eq!(
            rx.admit_judged(mask, true, 15 + 63),
            RxAdmit::Gap { missing: 62 },
            "exactly half the ring is still ahead"
        );
    }

    /// A step across the ring seam is a consecutive frame, and a jump across
    /// it is a gap of the modular distance.
    #[test]
    fn rx_sn_judged_reads_the_ring_seam_as_distance() {
        let mask = mask_from_res(0x00); // ring of 128
        let mut rx = RxSn::default();
        rx.seed(mask, 0); // baseline = 127
        assert_eq!(rx.admit_judged(mask, true, 0), RxAdmit::Accept);

        let mut rx = RxSn::default();
        rx.seed(mask, 126);
        assert_eq!(rx.admit_judged(mask, true, 126), RxAdmit::Accept);
        assert_eq!(rx.admit_judged(mask, true, 127), RxAdmit::Accept);
        assert_eq!(rx.admit_judged(mask, true, 0), RxAdmit::Accept, "wrap");
        assert_eq!(rx.admit_judged(mask, true, 1), RxAdmit::Accept);

        let mut rx = RxSn::default();
        rx.seed(mask, 126);
        assert_eq!(rx.admit_judged(mask, true, 126), RxAdmit::Accept);
        assert_eq!(
            rx.admit_judged(mask, true, 1),
            RxAdmit::Gap { missing: 2 },
            "126 -> 1 skips 127 and 0"
        );
    }

    /// The first frame of an unseeded channel has nothing to jump from.
    #[test]
    fn rx_sn_judged_first_frame_of_an_unseeded_channel_is_no_gap() {
        let mask = mask_from_res(0x00);
        let mut rx = RxSn::default();
        assert_eq!(rx.admit_judged(mask, true, 100), RxAdmit::Accept);
        assert_eq!(rx.admit_judged(mask, true, 101), RxAdmit::Accept);
        assert_eq!(
            rx.admit_judged(mask, true, 105),
            RxAdmit::Gap { missing: 3 }
        );
    }

    /// The channels judge apart: a gap on one leaves the other's baseline
    /// alone, and the verdict itself does not depend on the channel (the
    /// caller decides which channel may react).
    #[test]
    fn rx_sn_judged_channels_are_independent() {
        let mask = mask_from_res(0x00);
        let mut rx = RxSn::default();
        rx.seed(mask, 0);
        assert_eq!(rx.admit_judged(mask, true, 0), RxAdmit::Accept);
        assert_eq!(rx.admit_judged(mask, true, 5), RxAdmit::Gap { missing: 4 });
        assert_eq!(
            rx.admit_judged(mask, false, 0),
            RxAdmit::Accept,
            "best-effort still sits at the seed"
        );
        assert_eq!(rx.admit_judged(mask, false, 3), RxAdmit::Gap { missing: 2 });
    }

    /// `admit` is `admit_judged` with the verdict folded to a bool: the same
    /// answers and the same baselines over a walk that hits every verdict.
    #[test]
    fn rx_sn_admit_is_the_judged_verdict_folded() {
        let mask = mask_from_res(0x00);
        let mut plain = RxSn::default();
        let mut judged = RxSn::default();
        plain.seed(mask, 5);
        judged.seed(mask, 5);
        let walk: [Sn; 12] = [5, 6, 9, 9, 8, 10, 74, 40, 11, 127, 0, 2];
        for sn in walk {
            let folded = !matches!(judged.admit_judged(mask, true, sn), RxAdmit::Stale);
            assert_eq!(plain.admit(mask, true, sn), folded, "sn {sn}");
            assert_eq!(plain, judged, "baselines after sn {sn}");
        }
    }

    /// The conduit wrapper judges on the conduit's own channel.
    #[test]
    fn rx_conduits_judged_reads_the_conduit_baseline() {
        use crate::qos::Priority;
        let mask = mask_from_res(0x02);
        let mut rx = RxConduits::default();
        rx.seed(mask, 1);
        assert_eq!(
            rx.admit_judged(Priority::DEFAULT, mask, true, 1),
            RxAdmit::Accept
        );
        assert_eq!(
            rx.admit_judged(Priority::DEFAULT, mask, true, 4),
            RxAdmit::Gap { missing: 2 }
        );
        assert_eq!(
            rx.admit_judged(Priority::DEFAULT, mask, true, 4),
            RxAdmit::Stale
        );
        assert_eq!(
            rx.admit_judged(Priority::DEFAULT, mask, false, 1),
            RxAdmit::Accept,
            "the best-effort channel was not moved by the reliable gap"
        );
    }

    /// The gates kept in words judge as the gates kept in a row: the same verdict for every frame
    /// of a walk that takes a first frame, steps, repeats, skips, steps back and jumps past half
    /// the ring on either channel, and then crosses the ring's seam from a seed, and the same
    /// baselines after each. A clear empties every channel and leaves the ring. Turned red by a
    /// word that keeps another baseline than the row, a stale frame that moves one, or a seed off
    /// the gates' ring.
    #[test]
    fn the_gates_in_words_judge_as_the_gates_in_a_row() {
        use crate::qos::Priority;
        let mask = mask_from_res(0x00);
        let words = RxConduitWords::<core::cell::Cell<u64>>::new(mask);
        let mut row = RxConduits::default();
        assert_eq!(words.row(), row, "nothing admitted yet");
        assert_eq!(words.ring(), mask);
        let walk: [(bool, Sn); 9] = [
            (true, 3),
            (false, 100),
            (true, 4),
            (true, 4),
            (true, 9),
            (true, 8),
            (false, 101),
            (true, 9 + 64),
            (true, 10),
        ];
        for (reliable, sn) in walk {
            assert_eq!(
                words.admit_judged(Priority::DEFAULT, reliable, sn),
                row.admit_judged(Priority::DEFAULT, mask, reliable, sn),
                "reliable {reliable}, sn {sn}"
            );
            assert_eq!(words.row(), row, "baselines after {reliable}, {sn}");
        }
        words.seed(120);
        row.seed(mask, 120);
        assert_eq!(words.row(), row, "a seed puts every channel one before it");
        for sn in [120, 127, 0, 1] {
            assert_eq!(
                words.admit_judged(Priority::DEFAULT, true, sn),
                row.admit_judged(Priority::DEFAULT, mask, true, sn),
                "sn {sn}"
            );
            assert_eq!(words.row(), row, "baselines after {sn}");
        }
        words.clear();
        assert_eq!(words.row(), RxConduits::default(), "every channel emptied");
        assert_eq!(words.ring(), mask, "and the ring left");
    }

    /// A gap is the first number admitted since the seed only while its channel stood at the seed
    /// before it and every other channel stands there still: the CONTROL is the gap right after
    /// the seed; a gap after one frame of the same channel, one after a frame of the other
    /// channel, and a distance other than the one the gate reported are not. Turned red by a read
    /// that looks at the gap's own channel alone, or at the distance alone.
    #[test]
    fn only_the_first_gap_after_the_seed_is_first_since_it() {
        use crate::qos::Priority;
        let mask = mask_from_res(0x02);
        let seeded = || {
            let words = RxConduitWords::<core::cell::Cell<u64>>::new(mask);
            words.seed(10);
            words
        };
        let seed = decrement(mask, 10);
        let words = seeded();
        assert_eq!(
            words.admit_judged(Priority::DEFAULT, true, 50),
            RxAdmit::Gap { missing: 40 }
        );
        assert!(
            words.first_since_seed(seed, Priority::DEFAULT, true, 50, 40),
            "CONTROL: the first frame after the seed"
        );
        assert!(
            !words.first_since_seed(seed, Priority::DEFAULT, true, 50, 39),
            "a distance the gate did not report"
        );
        let words = seeded();
        assert_eq!(
            words.admit_judged(Priority::DEFAULT, true, 10),
            RxAdmit::Accept
        );
        assert_eq!(
            words.admit_judged(Priority::DEFAULT, true, 50),
            RxAdmit::Gap { missing: 39 }
        );
        assert!(
            !words.first_since_seed(seed, Priority::DEFAULT, true, 50, 39),
            "a frame of the channel came before it"
        );
        let words = seeded();
        assert_eq!(
            words.admit_judged(Priority::DEFAULT, false, 10),
            RxAdmit::Accept
        );
        assert_eq!(
            words.admit_judged(Priority::DEFAULT, true, 50),
            RxAdmit::Gap { missing: 40 }
        );
        assert!(
            !words.first_since_seed(seed, Priority::DEFAULT, true, 50, 40),
            "a frame of the other channel came before it"
        );
    }

    /// The shortest gap there is, of one number, is first since the seed as a long one is, and the
    /// number right after the seed is no gap. Turned red by a bound one off.
    #[test]
    fn a_gap_of_one_number_after_the_seed_is_first_since_it() {
        use crate::qos::Priority;
        let mask = mask_from_res(0x02);
        let seed = decrement(mask, 10);
        let words = RxConduitWords::<core::cell::Cell<u64>>::new(mask);
        words.seed(10);
        assert!(!words.first_since_seed(seed, Priority::DEFAULT, true, 10, 0));
        assert_eq!(
            words.admit_judged(Priority::DEFAULT, true, 11),
            RxAdmit::Gap { missing: 1 }
        );
        assert!(words.first_since_seed(seed, Priority::DEFAULT, true, 11, 1));
    }

    /// A gap on the best effort channel is judged by the reliable one beside it as the reverse is:
    /// the CONTROL is the gap with that channel at the seed, and one after a reliable frame is not
    /// the first. Turned red by a read that takes the reliable channel as moved whichever moved.
    #[test]
    fn a_best_effort_gap_is_first_only_while_the_reliable_channel_stands() {
        use crate::qos::Priority;
        let mask = mask_from_res(0x02);
        let seed = decrement(mask, 10);
        for (reliable_first, first) in [(false, true), (true, false)] {
            let words = RxConduitWords::<core::cell::Cell<u64>>::new(mask);
            words.seed(10);
            if reliable_first {
                assert_eq!(
                    words.admit_judged(Priority::DEFAULT, true, 10),
                    RxAdmit::Accept
                );
            }
            assert_eq!(
                words.admit_judged(Priority::DEFAULT, false, 50),
                RxAdmit::Gap { missing: 40 }
            );
            assert_eq!(
                words.first_since_seed(seed, Priority::DEFAULT, false, 50, 40),
                first
            );
        }
    }

    /// A build reacts to a gap where `reliable-gap-reconnect` may be another value than `off`, and
    /// reads the end of a peer's declarations there or for `lose-link`. What a lost declaration is
    /// asked for by waits for no such policy. Turned red by a build that
    /// leaves either out, or takes it in, against what its policies allow, and by an ask that is
    /// left out where no gap is reacted to.
    #[test]
    fn a_build_reacts_to_gaps_where_its_policy_allows_a_value_that_does() {
        use crate::policy::ReliableGapReconnect as Mode;
        use crate::policy_binding::PolicyValue;
        let reacts = Mode::ALL
            .iter()
            .any(|&mode| mode != Mode::Off && Mode::DOMAIN.contains(mode));
        assert_eq!(GAPS_ARE_REACTED_TO, reacts);
        let asks = cfg!(feature = "lost-declarations-asked");
        assert_eq!(LOST_DECLARATIONS_ARE_ASKED, asks);
        assert_eq!(GAPS_ARE_ASKED_AFTER, asks && reacts);
        assert_eq!(
            PEER_SYNC_IS_READ,
            reacts || cfg!(feature = "declaration-sync-lose-link")
        );
    }

    /// The gates judge on the ring they were last set to. Turned red by gates that keep the ring
    /// they were made on.
    #[test]
    fn the_gates_judge_on_the_ring_they_were_set_to() {
        use crate::qos::Priority;
        let words = RxConduitWords::<core::cell::Cell<u64>>::new(mask_from_res(0x02));
        assert_eq!(
            words.admit_judged(Priority::DEFAULT, true, 0),
            RxAdmit::Accept
        );
        words.set_ring(mask_from_res(0x00));
        assert_eq!(words.ring(), mask_from_res(0x00));
        assert_eq!(
            words.admit_judged(Priority::DEFAULT, true, 64),
            RxAdmit::Stale,
            "past half the seven-bit ring"
        );
        words.set_ring(mask_from_res(0x02));
        assert_eq!(
            words.admit_judged(Priority::DEFAULT, true, 64),
            RxAdmit::Gap { missing: 63 },
            "within half the 28-bit ring"
        );
    }

    /// The gates' verdict read and not taken (`admits`) is the one the admission then takes, and
    /// reading it moves no baseline: a number read as admitted is admitted after, a stale one is
    /// read as stale, and the read alone leaves the channel where it was. Turned red by a read
    /// that moves the baseline, which would leave a fragment held for a buffer stale when it is
    /// read again.
    #[test]
    fn reading_the_gates_verdict_moves_no_baseline() {
        use crate::qos::Priority;
        let words = RxConduitWords::<core::cell::Cell<u64>>::new(mask_from_res(0x02));
        assert!(words.admits(Priority::DEFAULT, true, 7), "the first number");
        assert!(
            words.admits(Priority::DEFAULT, true, 7),
            "read twice, still admitted: the read moved nothing"
        );
        assert_eq!(words.row(), RxConduits::default(), "no baseline written");
        assert_eq!(
            words.admit_judged(Priority::DEFAULT, true, 7),
            RxAdmit::Accept,
            "CONTROL: the admission takes what the read read"
        );
        assert!(
            !words.admits(Priority::DEFAULT, true, 7),
            "its repeat is stale"
        );
        assert!(
            words.admits(Priority::DEFAULT, false, 7),
            "the other channel is judged apart"
        );
        assert!(
            words.admits(Priority::DEFAULT, true, 8),
            "the next one passes"
        );
    }

    /// A number a peer sent past every ring is judged in a word as it is judged whole, though the
    /// word keeps it without the top bit: taken as a first baseline, its repeat is stale. Turned
    /// red by a word that keeps such a number as a channel that has admitted nothing, which would
    /// take the repeat as a first frame.
    #[test]
    fn a_number_past_every_ring_is_judged_in_a_word_as_it_is_whole() {
        use crate::qos::Priority;
        let mask = mask_from_res(SN_RES_WIDEST);
        let words = RxConduitWords::<core::cell::Cell<u64>>::new(mask);
        let mut row = RxConduits::default();
        for sn in [Sn::MAX, Sn::MAX, 0, Sn::MAX, 5] {
            assert_eq!(
                words.admit_judged(Priority::DEFAULT, true, sn),
                row.admit_judged(Priority::DEFAULT, mask, true, sn),
                "sn {sn}"
            );
        }
        assert_eq!(words.row(), row, "the same baseline after the walk");
    }

    /// Two judges of one channel at once, each walking the same sequence numbers in order, admit
    /// each number once between them, in every schedule and every store each step may read that the
    /// model checker searches: the one that moves the baseline first takes it, and the other
    /// judges again against what it moved and finds it stale. Turned red by an admission that
    /// writes over a baseline moved since it was read.
    #[cfg(feature = "model")]
    mod schedules {
        use super::*;
        use crate::qos::Priority;
        use std::sync::atomic::AtomicUsize;
        use wz_host_sync::atomic::AtomicU64;
        use wz_host_sync::model::{check, scope};

        #[test]
        fn two_judges_of_one_channel_admit_each_number_once() {
            const LAST: Sn = 3;
            check(|| {
                let words = RxConduitWords::<AtomicU64>::new(mask_from_res(0x02));
                let admitted = [const { AtomicUsize::new(0) }; LAST as usize];
                let judge = || {
                    for (sn, admitted) in (1..=LAST).zip(&admitted) {
                        match words.admit_judged(Priority::DEFAULT, true, sn) {
                            RxAdmit::Stale => {}
                            RxAdmit::Accept => {
                                admitted.fetch_add(1, Ordering::Relaxed);
                            }
                            RxAdmit::Gap { missing } => {
                                panic!("{missing} missing before {sn}: a judge skipped one")
                            }
                        }
                    }
                };
                scope(|threads| {
                    threads.spawn(judge);
                    judge();
                });
                assert_eq!(
                    admitted.map(AtomicUsize::into_inner),
                    [1; LAST as usize],
                    "each number once"
                );
                assert_eq!(
                    words.admit_judged(Priority::DEFAULT, true, LAST),
                    RxAdmit::Stale,
                    "the baseline is the last number"
                );
                assert_eq!(
                    words.admit_judged(Priority::DEFAULT, true, LAST + 1),
                    RxAdmit::Accept
                );
            });
        }
    }

    /// Under QoS each priority judges against its own baseline: a gap on one
    /// is no gap on another.
    #[cfg(feature = "transport-qos")]
    #[test]
    fn rx_conduits_judged_per_priority() {
        use crate::qos::Priority;
        let mask = mask_from_res(0x02);
        let mut rx = RxConduits::default();
        rx.seed(mask, 1);
        assert_eq!(
            rx.admit_judged(Priority::RealTime, mask, true, 5),
            RxAdmit::Gap { missing: 4 }
        );
        assert_eq!(
            rx.admit_judged(Priority::Background, mask, true, 1),
            RxAdmit::Accept,
            "the low conduit is still at its seed"
        );
    }

    /// Every cell of the decision: `off` never reacts, `always` always does, and
    /// `until-declarations-synced` ends a link that brings each message once until the peer's
    /// initial declarations are over, and ends no other, whose jump is a declaration missed.
    #[test]
    fn a_reliable_gap_reacts_by_mode_and_peer_final() {
        use crate::policy::ReliableGapReconnect as Mode;
        use GapEnd::{EndsLink, MissesDeclarations, Passes};
        for (synced, once, until) in [
            (false, true, EndsLink),
            (true, true, Passes),
            (false, false, MissesDeclarations),
            (true, false, MissesDeclarations),
        ] {
            for (mode, end) in [
                (Mode::Off, Passes),
                (Mode::UntilDeclarationsSynced, until),
                (Mode::UntilDeclarationsSyncedWhenBegun, until),
                (Mode::Always, EndsLink),
            ] {
                assert_eq!(
                    on_gap(mode, synced, once),
                    end,
                    "{mode:?}, synced: {synced}, a link that brings each once: {once}"
                );
            }
        }
    }

    /// `TxSn::mint` returns the advertised `next_*` and advances per
    /// channel independently; a receiver seeding from the pre-mint
    /// advertisement admits the minted SN.
    #[test]
    fn tx_sn_mints_per_channel() {
        let mask = mask_from_res(0x02);
        let mut tx = TxSn::new(mask);
        let advertised = tx.next_reliable;
        assert_eq!(tx.mint(true), 0);
        assert_eq!(tx.mint(true), 1);
        assert_eq!(tx.mint(false), 0, "channels mint independently");
        assert_eq!(tx.next_reliable, 2);
        assert_eq!(tx.next_best_effort, 1);
        // RX seeding contract: baseline = decrement(advertised next) admits
        // the first minted SN.
        assert!(precedes(mask, decrement(mask, advertised), 0));
    }

    /// R311y215 — the per-priority RX conduits gate INDEPENDENTLY: a
    /// high-priority frame at SN=5 and a low-priority frame at a LOWER SN=3 both
    /// admit, because they gate on SEPARATE conduits. The pre-QoS single gate
    /// would drop the SN=3 frame as out-of-window after admitting SN=5 — this
    /// independence is the non-hollow core of the QoS transport (and the
    /// invariant the R311y216 priority-select multilink relies on).
    #[cfg(feature = "transport-qos")]
    #[test]
    fn rx_conduits_gate_independently_per_priority() {
        use crate::qos::Priority;
        let mask = mask_from_res(0x02);
        let mut rx = RxConduits::default();
        // Seed all conduits from one origin: baseline = decrement(1) = 0.
        rx.seed(mask, 1);
        // High conduit admits a forward SN=5, advancing ONLY its own baseline.
        assert!(rx.admit(Priority::RealTime, mask, true, 5));
        // Low conduit still admits the LOWER SN=3 off its own baseline (0) — a
        // shared gate would have advanced to 5 and dropped 3 as stale.
        assert!(
            rx.admit(Priority::Background, mask, true, 3),
            "the low conduit gates on its own baseline, independent of high"
        );
        // Within each conduit the half-window gate still holds.
        assert!(
            !rx.admit(Priority::RealTime, mask, true, 5),
            "high duplicate is stale"
        );
        assert!(
            !rx.admit(Priority::Background, mask, true, 3),
            "low duplicate is stale"
        );
        assert!(
            rx.admit(Priority::Background, mask, true, 4),
            "low advances on its own ring"
        );
        // reliable vs best-effort stay independent WITHIN a priority too.
        assert!(
            rx.admit(Priority::RealTime, mask, false, 2),
            "the high best-effort channel is seeded + gates apart from high reliable"
        );
    }

    /// R311y227 — the multicast TX per-priority conduits mint INDEPENDENTLY: each
    /// `(priority, reliable)` conduit is its own SN ring, the TX twin of
    /// `rx_conduits_gate_independently_per_priority`. This is the property the qos
    /// JOIN's per-priority `ext_qos` advertisement (8 distinct next-SNs) exists to
    /// carry: a `high` frame and a `low` frame drawn in the same instant get
    /// SN=0 EACH on their own conduit, not 0 and 1 off one shared ring.
    #[cfg(feature = "transport-qos")]
    #[test]
    fn mcast_tx_conduits_mint_independently_per_priority() {
        use crate::qos::Priority;
        let mask = mask_from_res(0x02);
        let mut tx = MulticastTxConduits::new(mask);
        // Each priority's reliable ring starts at 0 and advances on ITS OWN ring.
        assert_eq!(tx.mint(Priority::RealTime, true), 0);
        assert_eq!(
            tx.mint(Priority::Background, true),
            0,
            "low conduit is its own ring, not the +1 of a shared ring"
        );
        assert_eq!(
            tx.mint(Priority::RealTime, true),
            1,
            "high advances only itself"
        );
        assert_eq!(tx.mint(Priority::Background, true), 1);
        // reliable vs best-effort stay independent WITHIN a priority (TxSn's pair).
        assert_eq!(
            tx.mint(Priority::RealTime, false),
            0,
            "high best-effort is a separate channel"
        );
        // advertise_default reflects the DEFAULT (Data) conduit — untouched above,
        // so still at 0 on both channels (the non-qos JOIN's single advertisement).
        let d = tx.advertise_default();
        assert_eq!((d.next_reliable, d.next_best_effort), (0, 0));
        // Minting the DEFAULT conduit advances what advertise_default reports.
        assert_eq!(tx.mint(Priority::DEFAULT, true), 0);
        assert_eq!(tx.advertise_default().next_reliable, 1);
        // The per-priority advertisement exposes every conduit's live next SN.
        let per = tx.advertise_per_priority();
        assert_eq!(per[Priority::RealTime as usize].next_reliable, 2);
        assert_eq!(per[Priority::Background as usize].next_reliable, 2);
        assert_eq!(per[Priority::DEFAULT as usize].next_reliable, 1);
    }

    /// R311y227 — without `transport-qos` the multicast TX collapses to ONE
    /// conduit (the pico-faithful 2-channel default): every priority mints off the
    /// same ring, byte-identical to the pre-QoS single `TxSn`. Guards the cfg arm
    /// so a non-qos / MCU build never grows a per-priority ring.
    #[cfg(not(feature = "transport-qos"))]
    #[test]
    fn mcast_tx_conduits_collapse_to_one_ring_without_qos() {
        use crate::qos::Priority;
        let mask = mask_from_res(0x02);
        let mut tx = MulticastTxConduits::new(mask);
        // Priority is ignored: RealTime then Background share one reliable ring.
        assert_eq!(tx.mint(Priority::RealTime, true), 0);
        assert_eq!(
            tx.mint(Priority::Background, true),
            1,
            "one shared ring: the second mint is +1"
        );
        assert_eq!(tx.advertise_default().next_reliable, 2);
    }

    /// A group's announcer says the ring it was made on, whichever that is. Turned red by a mask that
    /// is no conduit's.
    #[test]
    fn mcast_tx_conduits_say_the_ring_they_were_made_on() {
        for mask in [0x00, 0x02].map(mask_from_res) {
            assert_eq!(MulticastTxConduits::new(mask).mask(), mask);
        }
    }

    /// A next SN set on one channel of a conduit is what that channel advertises, held to the
    /// ring, and the other channel keeps its own. Turned red by a set that writes the other
    /// channel, or one that leaves a number past the ring.
    #[test]
    fn mcast_tx_conduits_advertise_a_next_set_from_outside() {
        use crate::qos::Priority;
        let mask = mask_from_res(0x00);
        let mut tx = MulticastTxConduits::new(mask);
        tx.set_next(Priority::DEFAULT, true, mask + 5);
        let advertised = tx.advertise_default();
        assert_eq!(advertised.next_reliable, 4, "held to the ring");
        assert_eq!(
            advertised.next_best_effort, 0,
            "the other channel is its own"
        );
        assert_eq!(tx.mint(Priority::DEFAULT, true), 4);
    }

    /// Of two numbers behind the one a channel admitted last, the one nearer to it follows the other,
    /// across the seam of the ring and where the older lies more than half of it behind; none follows
    /// itself. Turned red by a half-window read of the two (`precedes`).
    #[cfg(all(
        feature = "storage-profile",
        feature = "session-unicast",
        feature = "codec-frame"
    ))]
    #[test]
    fn a_number_follows_another_as_it_lies_nearer_to_the_last_admitted() {
        use crate::qos::Priority;
        let mask = mask_from_res(0x00);
        let rx = RxConduitWords::<core::cell::Cell<u64>>::new(mask);
        assert!(!rx.follows(Priority::DEFAULT, 1, 2), "nothing admitted");
        for (last, since, sn, follows) in [
            (100, 50, 60, true),
            (100, 60, 50, false),
            (100, 50, 50, false),
            (5, 120, 127, true),
            (5, 2, 127, false),
            (100, 10, 99, true),
            (100, 101, 99, true),
        ] {
            rx.seed(last + 1);
            assert_eq!(
                rx.follows(Priority::DEFAULT, since, sn),
                follows,
                "{sn} after {since}, {last} last"
            );
        }
    }

    /// A member's gates, seeded from a qos JOIN's DISTINCT pair per priority, judge each priority
    /// on its own origin: a high-priority frame at SN=205 and a low-priority frame at a much lower
    /// SN=6 BOTH admit. Turned red by a per-priority seed that seeds every conduit from one origin,
    /// as a link's seed does, which drops the low frame as stale after the high one.
    #[cfg(feature = "transport-qos")]
    #[test]
    fn member_gates_judge_each_priority_on_its_own_origin() {
        use crate::qos::Priority;
        let mask = mask_from_res(0x02);
        let rx = RxConduitWords::<core::cell::Cell<u64>>::new(0);
        let mut pairs = [MulticastRxPair::default(); Priority::NUM];
        pairs[Priority::RealTime as usize] = MulticastRxPair {
            reliable: 200,
            best_effort: 0,
        };
        pairs[Priority::Background as usize] = MulticastRxPair {
            reliable: 5,
            best_effort: 0,
        };
        rx.seed_join_per_priority(mask, &pairs, JoinBegins::Anew);
        assert_eq!(rx.ring(), mask, "the JOIN's ring is the one judged on");
        assert_eq!(
            rx.admit_judged(Priority::RealTime, true, 205),
            RxAdmit::Gap { missing: 5 },
            "the high conduit admits its forward SN off its own baseline, 199"
        );
        assert_eq!(
            rx.admit_judged(Priority::Background, true, 6),
            RxAdmit::Gap { missing: 1 },
            "the low conduit gates on its own origin, independent of high"
        );
        assert_eq!(
            rx.admit_judged(Priority::RealTime, true, 205),
            RxAdmit::Stale
        );
        assert_eq!(
            rx.admit_judged(Priority::Background, true, 6),
            RxAdmit::Stale
        );
    }

    /// A JOIN that states one pair seeds the DEFAULT conduit's two channels, each from its own
    /// number, on the JOIN's ring. Turned red by a seed that holds both channels at one number, or
    /// keeps the ring the gates were built on.
    #[test]
    fn a_plain_join_seeds_the_default_conduits_two_channels() {
        use crate::qos::Priority;
        let mask = mask_from_res(0x02);
        let rx = RxConduitWords::<core::cell::Cell<u64>>::new(0);
        rx.seed_join(mask, 10, 20, JoinBegins::Anew);
        assert_eq!(rx.ring(), mask);
        assert_eq!(
            rx.admit_judged(Priority::DEFAULT, true, 10),
            RxAdmit::Accept
        );
        assert_eq!(
            rx.admit_judged(Priority::DEFAULT, true, 10),
            RxAdmit::Stale,
            "a duplicate is stale"
        );
        assert_eq!(
            rx.admit_judged(Priority::DEFAULT, false, 20),
            RxAdmit::Accept,
            "the best-effort channel holds its own number"
        );
    }

    /// A JOIN that states the number a channel admitted last leaves that channel past it, so the
    /// number after it is the next one, on either channel, and under JOINs that state a pair for each
    /// priority, but where its member began again; one that states 0 after 0 begins again. The CONTROLs are JOINs that state the number
    /// after and one before; one before that came behind the frame, of a member that did not begin
    /// anew, moves nothing. Turned red by a seed one before whatever a JOIN states
    /// (`RxSnWords::seed_pair`), or by the other conduits' seed made over the one stated.
    #[test]
    fn a_join_that_states_the_last_number_heard_leaves_the_channel_past_it() {
        use crate::qos::Priority;
        let mask = mask_from_res(0x02);
        for reliable in [true, false] {
            for by_priority in [false, cfg!(feature = "transport-qos")] {
                for (last, next, begins, then) in [
                    (559, 559, JoinBegins::No, RxAdmit::Accept),
                    (559, 559, JoinBegins::Perhaps, RxAdmit::Accept),
                    (559, 559, JoinBegins::Anew, RxAdmit::Gap { missing: 1 }),
                    (559, 560, JoinBegins::Perhaps, RxAdmit::Accept),
                    (559, 558, JoinBegins::Perhaps, RxAdmit::Gap { missing: 2 }),
                    (559, 558, JoinBegins::No, RxAdmit::Accept),
                    (559, 562, JoinBegins::No, RxAdmit::Stale),
                    (0, 0, JoinBegins::Perhaps, RxAdmit::Gap { missing: 1 }),
                ] {
                    let rx = RxConduitWords::<core::cell::Cell<u64>>::new(0);
                    let stated = |next, begins| {
                        let (one, other) = if reliable { (next, 7) } else { (7, next) };
                        #[cfg(feature = "transport-qos")]
                        if by_priority {
                            let pair = MulticastRxPair {
                                reliable: one,
                                best_effort: other,
                            };
                            rx.seed_join_per_priority(mask, &[pair; Priority::NUM], begins);
                            return;
                        }
                        rx.seed_join(mask, one, other, begins);
                    };
                    let case = (reliable, by_priority, last, next, begins);
                    stated(last, JoinBegins::Anew);
                    let heard = |sn| rx.admit_judged(Priority::DEFAULT, reliable, sn);
                    assert_eq!(heard(last), RxAdmit::Accept, "{case:?}");
                    stated(next, begins);
                    assert_eq!(heard(last + 1), then, "{case:?}");
                }
            }
        }
    }

    /// A member's JOIN passes over each number between the last one heard on a channel and the next one
    /// it states, of each conduit where it states each priority's: none where it states a number
    /// heard, or the one after the last, and none of a channel nothing was heard on. The seed leaves
    /// none of them to the frame behind it. Turned red by a count of one channel alone, by the number
    /// it states counted with those before it, by a JOIN that came late read as one ahead by nearly the
    /// whole ring, or by the gates of one address whose channels were heard further on at another.
    #[cfg(wz_group_counts_loss)]
    #[test]
    fn a_join_passes_over_the_numbers_it_says_and_none_it_heard() {
        use crate::qos::Priority;
        type Gates = RxConduitWords<core::cell::Cell<u64>>;
        let mask = mask_from_res(0x00);
        let pair = |reliable, best_effort| MulticastRxPair {
            reliable,
            best_effort,
        };
        for (next, over) in [
            (pair(5, 3), 0),
            (pair(4, 2), 0),
            (pair(6, 3), 1),
            (pair(8, 7), 7),
            (pair(2, 0), 0),
        ] {
            let rx = RxConduitWords::<core::cell::Cell<u64>>::new(0);
            let passed = |rx: &Gates| Gates::passed_over(|| [rx].into_iter(), mask, next, None);
            assert_eq!(passed(&rx), 0, "nothing heard");
            rx.seed_join(mask, 0, 0, JoinBegins::Anew);
            for (reliable, last) in [(true, 4), (false, 2)] {
                for sn in 0..=last {
                    let heard = rx.admit_judged(Priority::DEFAULT, reliable, sn);
                    assert_eq!(heard, RxAdmit::Accept, "CONTROL");
                }
            }
            assert_eq!(passed(&rx), over, "{next:?}");
            // One heard elsewhere too, its reliable channel one further on and the other one less.
            let other = Gates::new(0);
            other.seed_join(mask, 6, 2, JoinBegins::Anew);
            let least = Gates::passed_over(|| [&rx, &other].into_iter(), mask, next, None);
            assert_eq!(least, over.saturating_sub(1), "{next:?}, heard at two");
            rx.seed_join(mask, next.reliable, next.best_effort, JoinBegins::No);
            assert_eq!(passed(&rx), 0, "{next:?}, seeded");
        }
        #[cfg(feature = "transport-qos")]
        {
            let rx = RxConduitWords::<core::cell::Cell<u64>>::new(0);
            rx.seed_join_per_priority(mask, &[pair(1, 1); Priority::NUM], JoinBegins::Anew);
            let next = [pair(2, 1); Priority::NUM];
            let each = u32::try_from(Priority::NUM).expect("a few priorities");
            let passed = Gates::passed_over(|| [&rx].into_iter(), mask, next[0], Some(&next));
            assert_eq!(passed, each);
        }
    }

    /// A member's gates judge on the ring its JOIN states: on the 7-bit ring the step from `0x7F`
    /// to 0 is the next frame, and a frame half the ring ahead is stale. Turned red by a seed that
    /// leaves the ring the gates were built on (a ring of 0 refuses every frame).
    #[test]
    fn a_member_judges_on_the_ring_its_join_states() {
        use crate::qos::Priority;
        let mask = mask_from_res(0x00);
        let rx = RxConduitWords::<core::cell::Cell<u64>>::new(0);
        rx.seed_join(mask, 0x7F, 0, JoinBegins::Anew);
        assert_eq!(
            rx.admit_judged(Priority::DEFAULT, true, 0x7F),
            RxAdmit::Accept
        );
        assert_eq!(
            rx.admit_judged(Priority::DEFAULT, true, 0),
            RxAdmit::Accept,
            "the seam of the JOIN's ring"
        );
        assert_eq!(
            rx.admit_judged(Priority::DEFAULT, true, 0x40),
            RxAdmit::Stale
        );
    }

    /// A member that JOINs again stating one pair, after a JOIN that stated one per priority,
    /// has every other conduit back at the ring's origin. Turned red by a plain seed that leaves
    /// the other conduits as the earlier JOIN seeded them: from there a frame at SN=5 is behind
    /// by more than half the ring and stale.
    #[cfg(feature = "transport-qos")]
    #[test]
    fn a_plain_join_puts_every_other_conduit_back_at_the_origin() {
        use crate::qos::Priority;
        let mask = mask_from_res(0x02);
        let rx = RxConduitWords::<core::cell::Cell<u64>>::new(0);
        let mut pairs = [MulticastRxPair::default(); Priority::NUM];
        pairs[Priority::RealTime as usize] = MulticastRxPair {
            reliable: 0x0800_0000,
            best_effort: 0,
        };
        rx.seed_join_per_priority(mask, &pairs, JoinBegins::Anew);
        rx.seed_join(mask, 10, 20, JoinBegins::Anew);
        assert_eq!(
            rx.admit_judged(Priority::RealTime, true, 5),
            RxAdmit::Gap { missing: 4 },
            "judged from the origin"
        );
        assert_eq!(
            rx.admit_judged(Priority::Background, true, 0),
            RxAdmit::Stale,
            "a frame at the origin is not past it"
        );
    }

    /// The word follows the domain: 64 bits where `bits-64` is allowed, 32
    /// bits otherwise, and the widest ring the build runs is the one the
    /// domain allows.
    #[test]
    fn the_word_and_the_widest_ring_follow_the_sn_resolution_domain() {
        let allows_64 = <SnResolution as PolicyValue>::DOMAIN.contains(SnResolution::Bits64);
        assert_eq!(SN_RESOLUTION_HAS_64, allows_64);
        assert_eq!(Sn::BITS, if allows_64 { 64 } else { 32 });
        assert_eq!(SN_RES_WIDEST, if allows_64 { 0x03 } else { 0x02 });
    }

    /// The 28-bit ring (pico's default) steps the same at its seam in either
    /// word: `0x0FFF_FFFF -> 0` is consecutive and ahead, and its increment
    /// wraps to 0.
    #[test]
    fn the_28_bit_seam_steps_the_same_in_either_word() {
        let mask = mask_from_res(0x02);
        assert_eq!(to_wire(mask), 0x0FFF_FFFF);
        assert!(consecutive(mask, 0x0FFF_FFFF, 0));
        assert!(precedes(mask, 0x0FFF_FFFF, 0));
        assert!(
            precedes(mask, 0x0FFF_FFF0, 0x10),
            "distance 32 across the seam"
        );
        assert!(
            !precedes(mask, 0, 0x0FFF_FFFF),
            "a step back across the seam"
        );
        assert_eq!(increment(mask, 0x0FFF_FFFF), 0);
        assert_eq!(decrement(mask, 0), 0x0FFF_FFFF);
        assert!(
            precedes(mask, 0, half(mask)) && !precedes(mask, 0, half(mask) + 1),
            "the half window ends at half the ring"
        );
    }

    /// A wire value above 32 bits keeps its residue on every ring a 32-bit
    /// word runs: the ring arithmetic reads it as the value it is masked to,
    /// and a value inside 32 bits comes back as it went out.
    #[test]
    fn a_wire_value_keeps_its_residue_on_the_ring() {
        let mask = mask_from_res(0x02);
        let far = (1u64 << 32) | 5;
        assert!(consecutive(mask, from_wire(4), from_wire(far)));
        assert_eq!(from_wire(far) & mask, 5);
        assert_eq!(from_wire(u64::MAX) & mask, mask);
        for wire in [0u64, 1, 0x0FFF_FFFF, u64::from(u32::MAX)] {
            assert_eq!(to_wire(from_wire(wire)), wire, "wire {wire}");
        }
    }

    /// A width is admitted exactly when the build's domain holds it, and a refused width is named
    /// in the refusal.
    #[test]
    fn a_width_is_admitted_exactly_when_the_domain_holds_it() {
        for width in SnResolution::WIDTHS {
            let held = <SnResolution as PolicyValue>::DOMAIN.contains(width);
            assert_eq!(
                sn_resolution_admitted(width),
                if held {
                    Ok(())
                } else {
                    Err(OutsideDomain { value: width })
                },
                "{}",
                width.id()
            );
        }
        assert_eq!(sn_resolution_admitted(SnResolution::DEFAULT), Ok(()));
        const _: () = assert!(sn_resolution_admitted(SnResolution::DEFAULT).is_ok());
    }

    /// A gap count saturates at `u32::MAX` and is exact below it.
    #[test]
    fn a_count_of_sequence_numbers_saturates_at_u32_max() {
        assert_eq!(saturating_u32(7), 7);
        assert_eq!(saturating_u32(Sn::MAX), u32::MAX);
    }

    /// The wire arithmetic runs the 64-bit ring whatever the build's word: its mask is 63 bits,
    /// a step is judged on all of them and not on the low 32, and the narrower rings are the
    /// session's own.
    #[test]
    fn the_wire_arithmetic_runs_the_64_bit_ring_in_either_word() {
        let mask = wire::mask_from_res(0x03);
        assert_eq!(mask, u64::MAX >> 1);
        let far = 1u64 << 40;
        assert!(wire::consecutive(mask, far, far + 1));
        assert!(
            !wire::consecutive(mask, far, far + (1u64 << 32) + 1),
            "a step of 2^32 + 1 is not one step"
        );
        assert!(wire::precedes(mask, mask, 0), "the seam is a wrap");
        assert_eq!(wire::decrement(mask, 0), mask);
        assert_eq!(wire::narrowest_mask_covering(far), mask);
        for res in 0x00..=0x02 {
            assert_eq!(
                wire::mask_from_res(res),
                to_wire(mask_from_res(res)),
                "res {res}"
            );
        }
    }
}
