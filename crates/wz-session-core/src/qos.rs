// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311ec — QoS packed-byte value types (`Priority` +
//! `CongestionControl`) lifted from `wz-runtime-tokio::session_glue`.
//!
//! These are the two enum components of the zenoh-pico qos packed byte
//! (`_z_n_qos_create` at network.h:84-89) that were not yet migrated —
//! the third, [`crate::reliability::Reliability`], already lives here.
//! Both are pure value types (no_std + no_alloc, `const` wire helpers),
//! so they belong on the runtime-agnostic side: an MCU profile builds a
//! `Request(Query)` with the same typed QoS API as the tokio AP profile.
//! The first DP3 leaf extracted out of `session_glue.rs` toward the
//! runtime-agnostic Session/actions split; `session_glue.rs` keeps a
//! `pub use` re-export so the `crate::session_glue::{Priority,
//! CongestionControl}` callsites (RequestQueryBuilder + tests) resolve
//! unchanged.

/// R121j-1h — mirror of zenoh-pico's `z_priority_t` enum at
/// `vendor/zenoh-pico/include/zenoh-pico/api/constants.h:241-251`.
/// 8 priorities, 0..=7, with `Data` as the default. The wire byte
/// occupies the qos packed byte's low 3 bits per
/// `_z_n_qos_create` at network.h:84-89.
/// `PartialOrd`/`Ord` follow declaration order = the wire values 0..=7
/// (Control smallest .. Background largest), so `PriorityRange` containment
/// (`start <= p <= end`) is a wire-order compare — the same derive zenoh
/// puts on `Priority` (`commons/zenoh-protocol/src/core/mod.rs`). R311y215.
#[derive(Clone, Copy, Debug, Eq, PartialEq, PartialOrd, Ord)]
pub enum Priority {
    /// `_Z_PRIORITY_CONTROL = 0`. Reserved for internal control
    /// messages in zenoh-pico (the leading-underscore name signals
    /// "implementation detail" upstream); application traffic should
    /// pick one of the public priorities below.
    Control = 0,
    /// `Z_PRIORITY_REAL_TIME = 1`. Highest application priority.
    RealTime = 1,
    /// `Z_PRIORITY_INTERACTIVE_HIGH = 2`.
    InteractiveHigh = 2,
    /// `Z_PRIORITY_INTERACTIVE_LOW = 3`.
    InteractiveLow = 3,
    /// `Z_PRIORITY_DATA_HIGH = 4`.
    DataHigh = 4,
    /// `Z_PRIORITY_DATA = 5` — `Z_PRIORITY_DEFAULT` per the same
    /// constants.h. Pick this when no other priority justifies an
    /// explicit override.
    Data = 5,
    /// `Z_PRIORITY_DATA_LOW = 6`.
    DataLow = 6,
    /// `Z_PRIORITY_BACKGROUND = 7`. Lowest priority.
    Background = 7,
}

impl Priority {
    /// Wire byte value as written into the qos packed byte's low 3
    /// bits. Mirrors the enum literal values verbatim per
    /// `_z_n_qos_create` at network.h:87.
    pub const fn wire_byte(self) -> u8 {
        self as u8
    }

    /// The number of priority levels (zenoh `Priority::NUM`): 8, `Control`
    /// (0) through `Background` (7). The per-(priority,reliability) SN
    /// conduit array is sized by this when `transport-qos` compiles.
    pub const NUM: usize = 8;

    /// The default priority when a message carries no explicit QoS (zenoh
    /// `Priority::DEFAULT` = `Data`, `network/mod.rs`). A Frame at DEFAULT
    /// omits the `ext_qos` transport extension entirely (wire-identical to
    /// a pre-QoS Frame).
    pub const DEFAULT: Priority = Priority::Data;

    /// This priority's entry of an array of one per priority: every priority names one of the
    /// eight, so none is out of range.
    pub fn of<T>(self, per_priority: &[T; Self::NUM]) -> &T {
        let [control, real_time, interactive_high, interactive_low, data_high, data, data_low, background] =
            per_priority;
        match self {
            Priority::Control => control,
            Priority::RealTime => real_time,
            Priority::InteractiveHigh => interactive_high,
            Priority::InteractiveLow => interactive_low,
            Priority::DataHigh => data_high,
            Priority::Data => data,
            Priority::DataLow => data_low,
            Priority::Background => background,
        }
    }

    /// [`Self::of`], to write.
    pub fn of_mut<T>(self, per_priority: &mut [T; Self::NUM]) -> &mut T {
        let [control, real_time, interactive_high, interactive_low, data_high, data, data_low, background] =
            per_priority;
        match self {
            Priority::Control => control,
            Priority::RealTime => real_time,
            Priority::InteractiveHigh => interactive_high,
            Priority::InteractiveLow => interactive_low,
            Priority::DataHigh => data_high,
            Priority::Data => data,
            Priority::DataLow => data_low,
            Priority::Background => background,
        }
    }

    /// The band's NAME, as the upstream constant spells it.
    ///
    /// R311y898 — added for the dissect surface's `qos` reading, and put HERE
    /// rather than in the walker because a second `match` over these eight
    /// variants is a second place for the vocabulary to drift from the enum.
    /// A reader of a capture is told `DataHigh`, not `priority 4`, and the
    /// eight strings are the enum's own variant names so a renamed variant
    /// moves both at once.
    pub const fn name(self) -> &'static str {
        match self {
            Priority::Control => "Control",
            Priority::RealTime => "RealTime",
            Priority::InteractiveHigh => "InteractiveHigh",
            Priority::InteractiveLow => "InteractiveLow",
            Priority::DataHigh => "DataHigh",
            Priority::Data => "Data",
            Priority::DataLow => "DataLow",
            Priority::Background => "Background",
        }
    }

    /// The band as upstream DISPLAYS it — kebab-case, the spelling a metrics
    /// consumer reads in a `priority="…"` label.
    ///
    /// Distinct from [`Self::name`] on purpose: `name` is the constant's
    /// identifier (what a capture reader is told), this is upstream's
    /// `impl Display for Priority`
    /// (`commons/zenoh-protocol/src/core/mod.rs` @ `Priority::RealTime => "real-time",`),
    /// which is what the pin's stats registry writes through its `PriorityLabel`
    /// wrapper. The two vocabularies differ in every multi-word variant, so one
    /// cannot be derived from the other without a second table anyway.
    pub const fn display_str(self) -> &'static str {
        match self {
            Priority::Control => "control",
            Priority::RealTime => "real-time",
            Priority::InteractiveHigh => "interactive-high",
            Priority::InteractiveLow => "interactive-low",
            Priority::DataHigh => "data-high",
            Priority::Data => "data",
            Priority::DataLow => "data-low",
            Priority::Background => "background",
        }
    }

    /// Inverse of [`Self::wire_byte`]: map a wire byte to its `Priority`.
    /// The 3-bit priority field cannot encode a value > 7, so the
    /// out-of-range arm is unreachable from a conforming wire; it clamps to
    /// [`Self::DEFAULT`] rather than panicking (the permissive-decode arm,
    /// same spirit as `sn::mask_from_res`'s defensive default).
    pub const fn from_wire(byte: u8) -> Priority {
        match byte {
            0 => Priority::Control,
            1 => Priority::RealTime,
            2 => Priority::InteractiveHigh,
            3 => Priority::InteractiveLow,
            4 => Priority::DataHigh,
            5 => Priority::Data,
            6 => Priority::DataLow,
            7 => Priority::Background,
            _ => Priority::DEFAULT,
        }
    }
}

/// R121j-1h — mirror of zenoh-pico's `z_congestion_control_t` enum
/// at `vendor/zenoh-pico/include/zenoh-pico/api/constants.h:216-218`.
/// The wire mapping inverts the enum's integer value: `Block = 1`
/// in zenoh-pico's enum lifts into the `nodrop = 1` bit (bit 3) of
/// the qos packed byte per `_z_n_qos_create` at network.h:86-87.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CongestionControl {
    /// `Z_CONGESTION_CONTROL_DROP = 0` (also `Z_CONGESTION_CONTROL_DEFAULT`).
    /// Messages may be dropped on congestion; nodrop bit cleared.
    Drop,
    /// `Z_CONGESTION_CONTROL_BLOCK = 1`. Producer blocks on
    /// congestion rather than dropping; nodrop bit set.
    Block,
    /// R2946 (open-debt item 403) — zenoh's third strategy, which zenoh-pico
    /// does not have: block for the FIRST message sent this way while it is in
    /// flight, and drop the ones that find it still in flight
    /// (`commons/zenoh-protocol/src/core/mod.rs` @ `BlockFirst = 2,`). It has
    /// its own wire encoding — the `F` flag (bit 5) with `nodrop` clear
    /// (`commons/zenoh-protocol/src/network/mod.rs` @
    /// `CongestionControl::BlockFirst => inner |= Self::F_FLAG,`) — so a
    /// two-variant enum could neither send it nor say what it had received.
    BlockFirst,
}

impl CongestionControl {
    /// The congestion control a query is asked with when its asker states none: `Block` in zenoh
    /// and in zenoh-pico, so on a link with no room the query, and the Final that ends it, which is
    /// sent at the query's QoS, wait and are not dropped. zenoh's get and querier start from
    /// `QoSType::REQUEST` (`zenoh/src/api/session.rs` @
    /// `let qos: QoS = request::ext::QoSType::REQUEST.into();`), whose congestion is
    /// `DEFAULT_REQUEST` (`commons/zenoh-protocol/src/core/mod.rs` @
    /// `pub const DEFAULT_REQUEST: Self = Self::Block;`). zenoh-pico's `z_get_options_default` and
    /// `z_querier_options_default` write its request default (`vendor/zenoh-pico/src/api/api.c` @
    /// `options->congestion_control = z_internal_congestion_control_default_request();`), which
    /// is BLOCK (`vendor/zenoh-pico/include/zenoh-pico/api/constants.h` @
    /// `static inline z_congestion_control_t z_internal_congestion_control_default_request(void) {`).
    pub const DEFAULT_REQUEST: Self = Self::Block;

    /// The `nodrop` flag (qos byte bit 3, upstream's `D_FLAG`): set for
    /// `Block` alone.
    pub const fn nodrop_flag(self) -> bool {
        matches!(self, Self::Block)
    }

    /// The block-first flag (qos byte bit 5, upstream's `F_FLAG`): set for
    /// `BlockFirst` alone, with `nodrop` clear.
    pub const fn block_first_flag(self) -> bool {
        matches!(self, Self::BlockFirst)
    }

    /// Decode the two congestion flags the way upstream's
    /// `get_congestion_control` does: `nodrop` wins whatever the block-first
    /// flag says, the block-first flag alone is `BlockFirst`, neither is `Drop`
    /// (`commons/zenoh-protocol/src/network/mod.rs` @
    /// `(false, true) => CongestionControl::BlockFirst,`).
    pub const fn from_flags(nodrop: bool, block_first: bool) -> Self {
        match (nodrop, block_first) {
            (true, _) => Self::Block,
            (false, true) => Self::BlockFirst,
            (false, false) => Self::Drop,
        }
    }

    /// Upstream's variant name, for a reader that renders the field
    /// (`crate::dissect`'s QoS walker).
    pub const fn name(self) -> &'static str {
        match self {
            Self::Drop => "Drop",
            Self::Block => "Block",
            Self::BlockFirst => "BlockFirst",
        }
    }
}

/// The priorities a link serves, as upstream's link reports them (`zenoh/src/api/info.rs` @
/// `let priorities = if is_qos {`): on a transport that negotiated QoS (`is_qos`), the band its
/// handshake settled (`band`), and every priority from [`Priority::Control`] to
/// [`Priority::Background`] where it settled none; none on a transport that negotiated no QoS.
/// Each priority is its number on the wire, the highest first.
pub fn reported_priorities(is_qos: bool, band: Option<(u8, u8)>) -> Option<(u8, u8)> {
    is_qos.then(|| {
        band.unwrap_or((
            Priority::Control.wire_byte(),
            Priority::Background.wire_byte(),
        ))
    })
}

/// The QoS and the destination a declared entity sends every write with: what its declaration
/// states in the fields every options struct of the C ABIs shares, as zenoh-pico's publisher
/// keeps them (`vendor/zenoh-pico/include/zenoh-pico/net/publish.h` @ `_congestion_control`).
/// Kept as the low [`Self::BITS`] bits of the facts word of the entity's write filter's row
/// (`crate::session_tables::FilterFacts::word`), the one place they are kept: the row reads its
/// plain way off them (`QosLevels::plain_params`) and the entity's door lays them over a write
/// (`QosLevels::apply`), both where the build keeps a publish's options (`alloc`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QosLevels {
    /// What a write does on a link with no room.
    pub congestion_control: CongestionControl,
    /// The priority it rides.
    pub priority: Priority,
    /// Whether it drains the open batch after it is sent.
    pub is_express: bool,
    /// The channel it rides.
    pub reliability: crate::reliability::Reliability,
    /// Where it may go.
    pub destination: crate::locality::Locality,
}

/// The levels one write states of its own, over those its entity sends every write with, or none.
/// A build whose writes state nothing beside their entity (`publish-statements` off) holds none:
/// the type is empty there and [`Self::get`] a constant, so what sends an entity's writes keeps no
/// code for one that states its own. Kept as the word an entity's levels are
/// ([`QosLevels::to_bits`]), so a write that states one of them lays it over its entity's word and
/// no level is read out of either on the way to the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OwnLevels {
    /// The levels' bits with [`Self::STATED`] above them; zero for none.
    #[cfg(feature = "publish-statements")]
    word: u32,
}

impl OwnLevels {
    /// A write that states none, which rides by its entity's.
    pub const NONE: Self = Self {
        #[cfg(feature = "publish-statements")]
        word: 0,
    };

    /// Set in the word of a write that states levels.
    #[cfg(feature = "publish-statements")]
    const STATED: u32 = 1 << QosLevels::BITS;

    /// A write that rides by `levels`, `None` for its entity's.
    #[cfg(feature = "publish-statements")]
    #[inline(always)]
    pub fn of(levels: Option<QosLevels>) -> Self {
        levels.map_or(Self::NONE, |levels| Self::of_bits(levels.to_bits()))
    }

    /// A write that rides by the levels the low bits of `bits` hold ([`QosLevels::to_bits`]).
    #[cfg(feature = "publish-statements")]
    #[inline(always)]
    pub const fn of_bits(bits: u32) -> Self {
        Self {
            word: bits & QosLevels::MASK | Self::STATED,
        }
    }

    /// A write that rides by the levels of `bits` whatever its entity's come to be, `None` in a
    /// build whose writes state none (`publish-statements`): its caller sends the write with options.
    #[inline(always)]
    pub const fn by(bits: u32) -> Option<Self> {
        #[cfg(feature = "publish-statements")]
        {
            Some(Self::of_bits(bits))
        }
        #[cfg(not(feature = "publish-statements"))]
        {
            let _ = bits;
            None
        }
    }

    /// The bits of the levels the write states, `None` for one that rides by its entity's.
    #[inline(always)]
    pub const fn bits(self) -> Option<u32> {
        #[cfg(feature = "publish-statements")]
        {
            if self.word == 0 {
                None
            } else {
                Some(self.word & QosLevels::MASK)
            }
        }
        #[cfg(not(feature = "publish-statements"))]
        {
            None
        }
    }

    /// The levels the write states, `None` for one that rides by its entity's.
    #[inline(always)]
    pub fn get(self) -> Option<QosLevels> {
        self.bits().map(QosLevels::of_bits)
    }
}

/// Levels some of which are stated, as the bits those lie in and their values: what a write or a
/// change of an entity's settings lays over the entity's own word, in one step whichever it states.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StatedLevels {
    /// The bits of a word of levels that the stated ones lie in.
    says: u32,
    /// Their values there, zero elsewhere.
    bits: u32,
}

impl StatedLevels {
    /// None stated.
    pub const NONE: Self = Self { says: 0, bits: 0 };

    /// These and the levels of `of` that lie in the bits `says`.
    const fn and(self, says: u32, of: u32) -> Self {
        Self {
            says: self.says | says,
            bits: self.bits & !says | of & says,
        }
    }

    /// These and what a write does on a link with no room.
    pub fn with_congestion(self, congestion: CongestionControl) -> Self {
        self.and(
            QosLevels::CONGESTION,
            QosLevels::congestion_bits(congestion),
        )
    }

    /// These and the priority.
    pub const fn with_priority(self, priority: Priority) -> Self {
        self.and(QosLevels::PRIORITY, priority.wire_byte() as u32)
    }

    /// These and whether a write drains the open batch.
    pub const fn with_express(self, express: bool) -> Self {
        self.and(
            QosLevels::EXPRESS,
            if express { QosLevels::EXPRESS } else { 0 },
        )
    }

    /// These and the channel.
    pub fn with_reliability(self, reliability: crate::reliability::Reliability) -> Self {
        let reliable = reliability == crate::reliability::Reliability::Reliable;
        self.and(
            QosLevels::RELIABLE,
            if reliable { QosLevels::RELIABLE } else { 0 },
        )
    }

    /// Whether any is stated.
    #[inline(always)]
    pub const fn any(self) -> bool {
        self.says != 0
    }

    /// The word `bits` with the stated levels laid over it, the others as they were.
    #[inline(always)]
    pub const fn over(self, bits: u32) -> u32 {
        bits & !self.says | self.bits
    }

    /// The channel, where it is stated.
    pub const fn reliable(self) -> Option<bool> {
        if self.says & QosLevels::RELIABLE == 0 {
            None
        } else {
            Some(self.bits & QosLevels::RELIABLE != 0)
        }
    }

    /// Whether a level of the QoS byte is stated.
    pub const fn says_qos(self) -> bool {
        self.says & QosLevels::BYTE != 0
    }
}

impl QosLevels {
    /// How many low bits of a word the levels take ([`Self::to_bits`]).
    pub const BITS: u32 = 9;

    /// The low bits of a word the levels take.
    pub const MASK: u32 = (1 << Self::BITS) - 1;

    /// The bits of the QoS byte, which lies in the word as it goes on the wire
    /// ([`QosLevel::from_parts`](crate::sample::QosLevel::from_parts)).
    pub const BYTE: u32 = Self::PRIORITY | Self::CONGESTION | Self::EXPRESS;
    const PRIORITY: u32 = 0b111;
    /// The no-drop flag and the block-first flag.
    const CONGESTION: u32 = Self::NO_DROP | Self::BLOCK_FIRST;
    const NO_DROP: u32 = 1 << 3;
    const EXPRESS: u32 = 1 << 4;
    const BLOCK_FIRST: u32 = 1 << 5;
    /// Whether the levels are reliable.
    pub const RELIABLE: u32 = 1 << 6;

    const fn congestion_bits(congestion: CongestionControl) -> u32 {
        match congestion {
            CongestionControl::Drop => 0,
            CongestionControl::Block => Self::NO_DROP,
            CongestionControl::BlockFirst => Self::BLOCK_FIRST,
        }
    }

    /// These as bits of one word, read back by [`Self::of_bits`]: the QoS byte as it goes on the
    /// wire (bits 0 to 5, the priority, the no-drop flag, the express flag and the block-first
    /// flag), whether reliable (6) and the destination (7, 8).
    pub fn to_bits(self) -> u32 {
        u32::from(self.priority.wire_byte()) & Self::PRIORITY
            | Self::congestion_bits(self.congestion_control)
            | if self.is_express { Self::EXPRESS } else { 0 }
            | if self.reliability == crate::reliability::Reliability::Reliable {
                Self::RELIABLE
            } else {
                0
            }
            | Self::destination_bits(self.destination)
    }

    fn destination_bits(destination: crate::locality::Locality) -> u32 {
        u32::from(destination as u8 & 0b11) << 7
    }

    /// Where a write of the levels `bits` hold may go.
    #[inline(always)]
    pub(crate) fn destination_in(bits: u32) -> crate::locality::Locality {
        match bits >> 7 & 0b11 {
            1 => crate::locality::Locality::SessionLocal,
            2 => crate::locality::Locality::Remote,
            _ => crate::locality::Locality::Any,
        }
    }

    /// The levels [`Self::to_bits`] wrote in the low bits of `bits`; the bits above are not read.
    pub fn of_bits(bits: u32) -> Self {
        let set = |bit: u32| bits & bit != 0;
        Self {
            congestion_control: CongestionControl::from_flags(
                set(Self::NO_DROP),
                set(Self::BLOCK_FIRST),
            ),
            // Three bits, the mask's: the cast keeps them all.
            priority: Priority::from_wire((bits & Self::PRIORITY) as u8),
            is_express: set(Self::EXPRESS),
            reliability: crate::reliability::Reliability::from_reliable_bool(set(Self::RELIABLE)),
            destination: Self::destination_in(bits),
        }
    }

    /// These, of an entity addressed to one node: its writes reach none of the session's own
    /// subscribers, so its destination is `Remote`. `None` for an entity declared for the
    /// session's own subscribers alone, which no node is.
    pub fn addressed(self) -> Option<Self> {
        (self.destination != crate::locality::Locality::SessionLocal).then_some(Self {
            destination: crate::locality::Locality::Remote,
            ..self
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A transport of no QoS reports no priorities whatever band it holds, one of QoS the band it
    /// settled, and every priority where it settled none. Turned red by a band reported without
    /// QoS, or by a QoS transport of no band read as none.
    #[test]
    fn a_link_reports_its_band_only_on_a_transport_of_qos() {
        assert_eq!(reported_priorities(false, None), None);
        assert_eq!(reported_priorities(false, Some((6, 7))), None);
        assert_eq!(reported_priorities(true, Some((6, 7))), Some((6, 7)));
        assert_eq!(reported_priorities(true, None), Some((0, 7)));
    }

    /// A write is told to ride by levels of its own where the build's writes state any, and its
    /// caller is told it cannot be where they state none. Turned red by a build that drops the
    /// levels and says it holds them.
    #[test]
    fn a_write_rides_by_levels_only_where_a_build_states_them() {
        let levels = QosLevels {
            priority: Priority::RealTime,
            congestion_control: CongestionControl::Block,
            is_express: true,
            reliability: crate::reliability::Reliability::BestEffort,
            destination: crate::locality::Locality::Remote,
        };
        let stated = OwnLevels::by(levels.to_bits()).map(OwnLevels::get);
        assert_eq!(
            stated,
            cfg!(feature = "publish-statements").then_some(Some(levels))
        );
        assert_eq!(OwnLevels::NONE.get(), None);
    }

    /// Levels stated over a word are the stated ones with the word's others, for every word of
    /// levels and each member alone, and none stated leaves the word. Turned red by a member laid
    /// in bits another reads, or one stated whose value there before is kept.
    #[test]
    fn stated_levels_are_laid_over_a_word_member_by_member() {
        use crate::reliability::Reliability;
        for word in 0..=QosLevels::MASK {
            let own = QosLevels::of_bits(word);
            // Written by the levels alone: no word holds both congestion flags.
            let word = own.to_bits();
            assert_eq!(QosLevels::of_bits(word), own, "{own:?}");
            assert_eq!(StatedLevels::NONE.over(word), word);
            let laid = |stated: StatedLevels| {
                assert!(stated.any());
                QosLevels::of_bits(stated.over(word))
            };
            for congestion_control in [
                CongestionControl::Drop,
                CongestionControl::Block,
                CongestionControl::BlockFirst,
            ] {
                let stated = StatedLevels::NONE.with_congestion(congestion_control);
                let of_it = QosLevels {
                    congestion_control,
                    ..own
                };
                assert_eq!(laid(stated), of_it);
            }
            for priority in (0..8).map(Priority::from_wire) {
                let stated = StatedLevels::NONE.with_priority(priority);
                assert_eq!(laid(stated), QosLevels { priority, ..own });
            }
            for is_express in [false, true] {
                let stated = StatedLevels::NONE.with_express(is_express);
                assert_eq!(laid(stated), QosLevels { is_express, ..own });
            }
            for reliability in [Reliability::BestEffort, Reliability::Reliable] {
                let stated = StatedLevels::NONE.with_reliability(reliability);
                assert_eq!(laid(stated), QosLevels { reliability, ..own });
            }
        }
    }

    /// R121j-1h — Priority::wire_byte and CongestionControl::wire_bit
    /// match the zenoh-pico enum literal values verbatim. Decouples
    /// the typed-wrapper test from RequestQueryBuilder so a future
    /// re-use of Priority / CongestionControl (e.g. in a Push-side
    /// QoS setter) inherits the same invariant.
    #[test]
    fn priority_and_congestion_wire_values_match_zenoh_pico_constants() {
        assert_eq!(Priority::Control.wire_byte(), 0);
        assert_eq!(Priority::RealTime.wire_byte(), 1);
        assert_eq!(Priority::InteractiveHigh.wire_byte(), 2);
        assert_eq!(Priority::InteractiveLow.wire_byte(), 3);
        assert_eq!(Priority::DataHigh.wire_byte(), 4);
        assert_eq!(Priority::Data.wire_byte(), 5);
        assert_eq!(Priority::DataLow.wire_byte(), 6);
        assert_eq!(Priority::Background.wire_byte(), 7);

        assert!(!CongestionControl::Drop.nodrop_flag());
        assert!(CongestionControl::Block.nodrop_flag());
        assert!(!CongestionControl::BlockFirst.nodrop_flag());
        assert!(CongestionControl::BlockFirst.block_first_flag());
        assert!(!CongestionControl::Block.block_first_flag());
        assert!(!CongestionControl::Drop.block_first_flag());
    }

    /// R2946 — every variant round-trips through its two flags, and the
    /// fourth flag pair (both set) decodes as upstream decodes it: `Block`.
    #[test]
    fn congestion_flags_round_trip_and_nodrop_wins() {
        for cc in [
            CongestionControl::Drop,
            CongestionControl::Block,
            CongestionControl::BlockFirst,
        ] {
            assert_eq!(
                CongestionControl::from_flags(cc.nodrop_flag(), cc.block_first_flag()),
                cc
            );
        }
        assert_eq!(
            CongestionControl::from_flags(true, true),
            CongestionControl::Block
        );
    }
}
