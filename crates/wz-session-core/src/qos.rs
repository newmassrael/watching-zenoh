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
/// code for one that states its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OwnLevels {
    #[cfg(feature = "publish-statements")]
    levels: Option<QosLevels>,
}

impl OwnLevels {
    /// A write that states none, which rides by its entity's.
    pub const NONE: Self = Self {
        #[cfg(feature = "publish-statements")]
        levels: None,
    };

    /// A write that rides by `levels`, `None` for its entity's.
    #[cfg(feature = "publish-statements")]
    #[inline(always)]
    pub const fn of(levels: Option<QosLevels>) -> Self {
        Self { levels }
    }

    /// A write that rides by `levels` whatever its entity's come to be, `None` in a build whose
    /// writes state none (`publish-statements`): its caller sends the write with options.
    #[inline(always)]
    pub const fn by(levels: QosLevels) -> Option<Self> {
        #[cfg(feature = "publish-statements")]
        {
            Some(Self::of(Some(levels)))
        }
        #[cfg(not(feature = "publish-statements"))]
        {
            let _ = levels;
            None
        }
    }

    /// The levels the write states, `None` for one that rides by its entity's.
    #[inline(always)]
    pub const fn get(self) -> Option<QosLevels> {
        #[cfg(feature = "publish-statements")]
        {
            self.levels
        }
        #[cfg(not(feature = "publish-statements"))]
        {
            None
        }
    }
}

impl QosLevels {
    /// How many low bits of a word the levels take ([`Self::to_bits`]).
    pub const BITS: u32 = 9;

    /// The low bits of a word the levels take.
    pub const MASK: u32 = (1 << Self::BITS) - 1;

    /// These as bits of one word, read back by [`Self::of_bits`]: the priority's wire value (bits
    /// 0 to 2), the congestion control's two flags (3, 4), the express flag (5), whether reliable
    /// (6) and the destination (7, 8).
    pub fn to_bits(self) -> u32 {
        u32::from(self.priority.wire_byte() & 0b111)
            | u32::from(self.congestion_control.nodrop_flag()) << 3
            | u32::from(self.congestion_control.block_first_flag()) << 4
            | u32::from(self.is_express) << 5
            | u32::from(self.reliability == crate::reliability::Reliability::Reliable) << 6
            | u32::from(self.destination as u8 & 0b11) << 7
    }

    /// The levels [`Self::to_bits`] wrote in the low bits of `bits`; the bits above are not read.
    pub fn of_bits(bits: u32) -> Self {
        let bit = |at: u32| bits >> at & 1 == 1;
        Self {
            congestion_control: CongestionControl::from_flags(bit(3), bit(4)),
            // Three bits, the mask's: the cast keeps them all.
            priority: Priority::from_wire((bits & 0b111) as u8),
            is_express: bit(5),
            reliability: crate::reliability::Reliability::from_reliable_bool(bit(6)),
            destination: match bits >> 7 & 0b11 {
                1 => crate::locality::Locality::SessionLocal,
                2 => crate::locality::Locality::Remote,
                _ => crate::locality::Locality::Any,
            },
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
        let stated = OwnLevels::by(levels).map(OwnLevels::get);
        assert_eq!(
            stated,
            cfg!(feature = "publish-statements").then_some(Some(levels))
        );
        assert_eq!(OwnLevels::NONE.get(), None);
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
