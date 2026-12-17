// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Query-side enums shared by the Request(Query) builder and the
//! application-layer query API: [`ConsolidationMode`] (Z_CONSOLIDATION_*
//! parity) and [`QueryTarget`] (Z_QUERY_TARGET_* parity).
//!
//! Both enums are pure value types with no codec / runtime
//! dependencies — `no_std + no_alloc` clean. The wire-byte helpers
//! return raw u8 ready for the codec layer's `_z_uint8_encode` /
//! `_z_zsize_encode` consumption (no fallible path because the AUTO /
//! BEST_MATCHING sentinels are intentionally NOT representable here;
//! callers wanting those cases call the plain builder so the wire
//! shape stays minimal-baseline).

use crate::policy::ConsolidationNumbering;

/// R121j-1a — explicit consolidation mode for the Query body. Mirrors
/// zenoh-pico's `z_consolidation_mode_t` enum
/// (vendor/zenoh-pico/include/zenoh-pico/api/constants.h:184-188) for
/// the three emitted modes; `AUTO` / `DEFAULT` (the encoder's "do not
/// transmit" sentinel `Z_CONSOLIDATION_MODE_DEFAULT =
/// Z_CONSOLIDATION_MODE_AUTO = -1`) is intentionally NOT representable
/// here — callers wanting that case call `build_request_query`
/// directly so the Q_C flag stays clear and the wire-byte count is
/// the minimal-shape baseline.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConsolidationMode {
    /// No consolidation; every reply is delivered in arrival order.
    /// `Z_CONSOLIDATION_MODE_NONE` / `ConsolidationMode::None`; wire byte 1
    /// (see [`Self::wire_byte`] — the API enums agree, the two upstreams'
    /// wire numbering does not).
    None,
    /// Each reply for a given keyexpr is monotonic in some local ordering
    /// (typically timestamp). `Z_CONSOLIDATION_MODE_MONOTONIC` /
    /// `ConsolidationMode::Monotonic`; wire byte 2.
    Monotonic,
    /// Only the latest reply per keyexpr survives; earlier duplicates are
    /// dropped. `Z_CONSOLIDATION_MODE_LATEST` /
    /// `ConsolidationMode::Latest`; wire byte 3.
    Latest,
}

/// Each consolidation mode a Query names, with the byte `auto-at-zero` writes for it and the byte
/// `none-at-zero` writes for it: the one table of both numberings. zenoh numbers `Auto` 0 and the
/// three modes 1 to 3 (`commons/zenoh-codec/src/zenoh/query.rs` @ `ConsolidationMode::Latest => 3,`);
/// zenoh-pico writes its API enum as it is (`vendor/zenoh-pico/src/protocol/codec/message.c` @
/// `_Z_RETURN_IF_ERR(_z_uint8_encode(wbf, msg->_consolidation));`), `NONE` 0 to `LATEST` 2
/// (`vendor/zenoh-pico/include/zenoh-pico/api/constants.h` @ `Z_CONSOLIDATION_MODE_LATEST = 2,`).
/// Neither writes the field for a mode left to the default: zenoh's `Auto` and pico's `AUTO`,
/// which pico's get resolves before it writes (`ConsolidationMode::resolve_auto_on`).
const CONSOLIDATION_BYTES: [(ConsolidationMode, u8, u8); 3] = [
    (ConsolidationMode::None, 1, 0),
    (ConsolidationMode::Monotonic, 2, 1),
    (ConsolidationMode::Latest, 3, 2),
];

impl ConsolidationNumbering {
    /// The byte a Query's consolidation field carries for `mode` in this numbering's column of
    /// the table of both numberings (`CONSOLIDATION_BYTES`).
    pub const fn byte(self, mode: ConsolidationMode) -> u8 {
        let mut rest: &[(ConsolidationMode, u8, u8)] = &CONSOLIDATION_BYTES;
        while let [(named, auto_at_zero, none_at_zero), tail @ ..] = rest {
            if *named as u8 == mode as u8 {
                return match self {
                    Self::AutoAtZero => *auto_at_zero,
                    Self::NoneAtZero => *none_at_zero,
                };
            }
            rest = tail;
        }
        // Every mode has its row: the table names each of them.
        0
    }

    /// The mode a consolidation field of `byte` names in this numbering, read off the same table
    /// as [`Self::byte`]. `None` for a byte the numbering names no mode by: zenoh's `Auto` (0)
    /// and every value past the table, which zenoh's decoder reads as `Auto`
    /// (`commons/zenoh-codec/src/zenoh/query.rs` @ `_ => ConsolidationMode::Auto,`), and in
    /// zenoh-pico's a value past `LATEST`, which its decoder keeps as a mode no consolidation
    /// branch names (`vendor/zenoh-pico/src/session/query.c` @
    /// `if ((pen_qry->_consolidation == Z_CONSOLIDATION_MODE_LATEST) ||`). The argument is the whole
    /// z64 the field carries.
    pub const fn mode_of(self, byte: u64) -> Option<ConsolidationMode> {
        let mut rest: &[(ConsolidationMode, u8, u8)] = &CONSOLIDATION_BYTES;
        while let [(named, auto_at_zero, none_at_zero), tail @ ..] = rest {
            let written = match self {
                Self::AutoAtZero => *auto_at_zero,
                Self::NoneAtZero => *none_at_zero,
            };
            if written as u64 == byte {
                return Some(*named);
            }
            rest = tail;
        }
        None
    }
}

impl ConsolidationMode {
    /// Wire byte value, in ZENOH'S numbering, `None => 1, Monotonic => 2, Latest => 3`: the
    /// `auto-at-zero` column of the one table both numberings are read from
    /// ([`ConsolidationNumbering::byte`]). `Auto` has no variant here
    /// (see [`Self::resolve_auto`]), so slot 0 is reachable only by ELIDING the field, which is
    /// what an unset Q_C flag means to both upstreams' decoders.
    ///
    /// The two upstreams number the field apart: zenoh writes `Auto` 0 and the modes 1 to 3
    /// (`commons/zenoh-codec/src/zenoh/query.rs` @ `ConsolidationMode::Latest => 3,`), and
    /// zenoh-pico writes its API enum as it is, `NONE` 0 to `LATEST` 2
    /// (`vendor/zenoh-pico/src/protocol/codec/message.c` @
    /// `_Z_RETURN_IF_ERR(_z_uint8_encode(wbf, msg->_consolidation));`). A session writes the
    /// column its `consolidation-numbering` policy states (`crate::policy::QueryForm`), each
    /// preset its original's, so each is byte-equal to it (`docs/upstream-parity.md` section 7);
    /// this is the codec's own numbering, which a builder handed no form writes.
    ///
    /// The field itself is a z64 (`commons/zenoh-codec/src/zenoh/query.rs` @
    /// `let v: u64 = match x {`), and the codecs carry it as a `u64`; every value this returns is
    /// below 0x80, so its z64 is this one byte.
    pub const fn wire_byte(self) -> u8 {
        ConsolidationNumbering::AutoAtZero.byte(self)
    }

    /// The inverse of [`wire_byte`](Self::wire_byte), mirroring zenoh's decoder
    /// (`commons/zenoh-codec/src/zenoh/query.rs:55-64`): `1 -> None`,
    /// `2 -> Monotonic`, `3 -> Latest`, and ANY other value — including `0`,
    /// which is zenoh's `Auto` — yields `None`, the "the peer named no mode"
    /// reading a decoder also infers from an absent field.
    ///
    /// Zenoh's decoder falls back to `Auto` on an unknown value rather than
    /// erroring, and this mirrors that rather than being stricter: a reader
    /// that rejected a byte the reference implementation accepts would drop
    /// sessions the reference keeps.
    pub const fn from_wire_byte(byte: u64) -> Option<Self> {
        ConsolidationNumbering::AutoAtZero.mode_of(byte)
    }

    /// The mode a consolidation byte NAMES, as a word: zenoh's
    /// `ConsolidationMode` variant for each value its decoder reads
    /// (`commons/zenoh-codec/src/zenoh/query.rs` @
    /// `0 => ConsolidationMode::Auto,`), `0 -> "Auto"`,
    /// `1 -> "None"`, `2 -> "Monotonic"`, `3 -> "Latest"`. This is the
    /// dissector's reading of the byte, and the one place its words are
    /// spelled.
    ///
    /// It differs from [`from_wire_byte`](Self::from_wire_byte) in one value,
    /// and for a reason: that function answers which mode a receiver APPLIES,
    /// where `0` and an absent field both mean that the requester named none.
    /// This one answers what the byte SAYS, and `0` says `Auto`.
    ///
    /// Any other value has no word. Zenoh's decoder falls back to `Auto` for
    /// it, but that is what the decoder does with a value it cannot read, not
    /// what the value means, so naming it `Auto` would describe a mode the
    /// sender never wrote.
    ///
    /// The argument is the whole z64 the field carries, not its first byte:
    /// upstream reads the field as a z64 (`commons/zenoh-codec/src/zenoh/query.rs`
    /// @ `let v: u64 = self.read(&mut *reader)?;`), so `0x80` is a value of two
    /// bytes with no word, not a byte `0x80` followed by another field.
    ///
    /// The numbering is zenoh's: the dissector reads a byte without knowing
    /// which preset wrote it. A stock zenoh-pico sender, and a pico-preset one,
    /// write pico's column ([`wire_byte`](Self::wire_byte)), one slot low, so
    /// their bytes read here as the mode a zenoh receiver applies to them,
    /// which is not always the mode their caller asked for.
    pub const fn wire_word(byte: u64) -> Option<&'static str> {
        match byte {
            0 => Some("Auto"),
            1 => Some("None"),
            2 => Some("Monotonic"),
            3 => Some("Latest"),
            _ => Option::None,
        }
    }

    /// Resolve the mode a get will APPLY LOCALLY from the mode its caller named
    /// (or did not) plus the selector parameters, mirroring zenoh's `get()`:
    ///
    /// ```text
    /// ConsolidationMode::Auto if parameters.time_range().is_some() => ConsolidationMode::None,
    /// ConsolidationMode::Auto => ConsolidationMode::Latest,
    /// mode => mode,
    /// ```
    ///
    /// (`zenoh/src/api/session.rs:2247-2252`, tag 1.5.0 / 49c8a53.)
    ///
    /// BOTH UPSTREAMS CARRY THE SAME RULE, which is what makes it the protocol's
    /// and not one implementation's habit: zenoh-pico resolves AUTO on the client
    /// before encoding — `_time=` in the selector yields NONE, otherwise LATEST
    /// (`vendor/zenoh-pico/src/net/primitives.c:567-573`). wz-capi-pico resolves
    /// BEFORE the wire, because pico's get always emits Q_C with the resolved
    /// byte and never elides it, and it does so through
    /// [`Self::resolve_auto_on`] with pico's reading of the time range: the rule
    /// is this one, and only the reading differs.
    ///
    /// `None` IS wz's spelling of zenoh's `Auto`. wz deliberately has no `Auto`
    /// VARIANT — this enum only names the three modes that are transmitted, and
    /// "the caller named nothing" is carried by the `Option` exactly as both
    /// upstreams carry it by an out-of-band sentinel that is never written
    /// (zenoh's header flag is set only when the mode `!= DEFAULT`,
    /// `commons/zenoh-codec/src/zenoh/query.rs:84`; pico's `has_consolidation`
    /// predicate is `!= Z_CONSOLIDATION_MODE_DEFAULT`,
    /// `vendor/zenoh-pico/src/protocol/codec/message.c:402`). So the argument
    /// here is `Option<Self>`, not a fourth variant.
    ///
    /// WHY THIS IS A SEPARATE READING FROM THE WIRE'S. zenoh resolves ONCE and
    /// feeds the resolved value to both its local cache (`session.rs:2294`) and
    /// the outbound Query body (`session.rs:2316`), so a zenoh default get puts
    /// LATEST on the wire. wz keeps eliding the ext when the caller named no
    /// mode, because the alternative is transmitting a byte that the divergence
    /// documented on [`Self::wire_byte`] makes WRONG for a zenoh peer — an
    /// elided ext reads as `Auto` on both upstreams, which is what the caller
    /// actually said. Converging the two readings is this atom's residual and
    /// it is blocked on the byte, not on this function.
    pub fn resolve_auto(requested: Option<Self>, parameters: &str) -> Self {
        Self::resolve_auto_on(
            requested,
            crate::selector_params::has_param(parameters, crate::selector_params::TIME_RANGE_PARAM),
        )
    }

    /// The rule of [`Self::resolve_auto`] with the time range already read:
    /// a named mode is kept, an unnamed one is NONE for a time-ranged query and
    /// LATEST otherwise.
    ///
    /// The two upstreams share this rule and differ only in how they RECOGNISE a
    /// time range. zenoh asks `parameters.time_range().is_some()`, a key match
    /// ([`Self::resolve_auto`] reads it so); zenoh-pico searches the selector for
    /// the substring `_time=` (`_z_strstr`, `src/net/primitives.c:568`), which
    /// also matches `xx_time=1` and misses a valueless `_time`. A surface that
    /// presents pico's API reads the range pico's way and resolves here, so the
    /// rule has one definition and only the reading is the preset's.
    pub fn resolve_auto_on(requested: Option<Self>, time_ranged: bool) -> Self {
        match requested {
            Some(mode) => mode,
            None if time_ranged => Self::None,
            None => Self::Latest,
        }
    }
}

/// R121j-1e — explicit query-target enum for cross-router Query
/// dispatch. Mirrors zenoh-pico's `z_query_target_t`
/// (vendor/zenoh-pico/include/zenoh-pico/api/constants.h:262-266) for
/// the two transmitted values. `BEST_MATCHING (0)` is intentionally
/// NOT representable here — zenoh-pico's encoder predicate
/// `ext_target = _ext_target != Z_QUERY_TARGET_BEST_MATCHING`
/// (vendor/zenoh-pico/src/protocol/definitions/network.c:27) clears
/// the ext when the value is BEST_MATCHING, so callers wanting that
/// case use plain `build_request_query` and the wire bytes carry
/// no target ext (peer infers BEST_MATCHING from absence).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum QueryTarget {
    /// `Z_QUERY_TARGET_ALL = 1` — every matching queryable
    /// receives the query and may reply.
    All,
    /// `Z_QUERY_TARGET_ALL_COMPLETE = 2` — only the queryables
    /// declared `complete = true` receive the query; useful when
    /// the client wants authoritative answers from peers that
    /// claim full coverage of the keyexpr.
    AllComplete,
}

/// The `ext_target` extension id — zenoh-pico's Request target ext
/// (`_z_request_encode`, `network.c`), iext id `0x04`. The single definition
/// shared by the `request_target` writer (`request_build.rs`) and the
/// `read_request_target`
/// reader, so the magic id lives in ONE place.
pub const TARGET_EXT_ID: u8 = 0x04;

/// The `ext_target` extension's header, which is its identity: `zextz64!(0x4,
/// true)` (`commons/zenoh-protocol/src/network/request.rs` @
/// `pub type Target = zextz64!(0x4, true);`), a z64 that is MANDATORY. A reader
/// tells the extension by this and not by [`TARGET_EXT_ID`] alone.
pub const TARGET_EXT_HEADER: u8 =
    crate::ext_header::ext_identity(TARGET_EXT_ID, true, crate::ext_header::EXT_ENC_Z64);

impl QueryTarget {
    /// Wire byte value as written by zenoh-pico's `_z_zsize_encode`
    /// invocation in the `_z_request_encode` target-ext branch
    /// (network.c:142 `_z_zsize_encode(wbf, msg->_ext_target)`).
    /// `BEST_MATCHING (0)` is not present in this enum, so the
    /// wire byte is always `1` or `2`.
    pub const fn wire_byte(self) -> u8 {
        match self {
            Self::All => 1u8,
            Self::AllComplete => 2u8,
        }
    }

    /// The inverse of [`wire_byte`](Self::wire_byte): map a decoded `ext_target`
    /// wire byte back to the enum. `1 -> All`, `2 -> AllComplete`; ANY other
    /// value — including `0 = BEST_MATCHING`, which is never transmitted (the
    /// ext is omitted) — yields `None`, the BestMatching wire default a reader
    /// infers from absence. Mirrors zenoh-pico's decode predicate (an absent /
    /// `0` target ext means BEST_MATCHING).
    pub const fn from_wire_byte(byte: u64) -> Option<Self> {
        match byte {
            1 => Some(Self::All),
            2 => Some(Self::AllComplete),
            _ => None,
        }
    }
}

// R311fs — ConsolidationMode / QueryTarget wire-byte mapping tests,
// relocated from wz-runtime-tokio::session_glue to their SSOT home
// (these enums live here). The enums + `wire_byte` are unconditionally
// compiled (no codec gate on this module), and ConsolidationMode is
// consumed by codec-response too, so the tests are `#[cfg(test)]`-only:
// the old session_glue `codec-request` gate was incidental to that
// cluster's location, not to these types' compilation domain.
#[cfg(test)]
mod tests {
    use super::*;

    /// Each numbering writes each mode in its own column and reads its own bytes back to the
    /// mode, and names no mode by a byte its column does not hold. The CONTROL is `auto-at-zero`,
    /// the enum's own byte. Turned red by a column moved, a `none-at-zero` byte read in the other
    /// numbering, or a byte outside a column read as a mode.
    #[test]
    fn each_numbering_reads_back_the_consolidation_byte_it_writes() {
        use ConsolidationNumbering::{AutoAtZero, NoneAtZero};
        for (mode, auto_at_zero, none_at_zero) in [
            (ConsolidationMode::None, 1u8, 0u8),
            (ConsolidationMode::Monotonic, 2, 1),
            (ConsolidationMode::Latest, 3, 2),
        ] {
            assert_eq!(mode.wire_byte(), auto_at_zero, "CONTROL: the enum's byte");
            assert_eq!(AutoAtZero.byte(mode), auto_at_zero);
            assert_eq!(NoneAtZero.byte(mode), none_at_zero);
            assert_eq!(AutoAtZero.mode_of(u64::from(auto_at_zero)), Some(mode));
            assert_eq!(NoneAtZero.mode_of(u64::from(none_at_zero)), Some(mode));
        }
        assert_eq!(AutoAtZero.mode_of(0), None, "zenoh's Auto");
        assert_eq!(AutoAtZero.mode_of(4), None, "past zenoh's Latest");
        assert_eq!(NoneAtZero.mode_of(3), None, "past pico's LATEST");
        assert_eq!(NoneAtZero.mode_of(0x80), None, "a z64 of two bytes");
    }

    /// R311y837 — wire byte mapping invariant for `ConsolidationMode`, on
    /// ZENOH's numbering. The three values are anchored to what a stock zenohd
    /// was MEASURED writing, not to a source file: the `Latest => 3` line is
    /// the byte
    /// `query_consolidation_wire_byte_divergence::a_real_zenohd_writes_latest_as_the_consolidation_byte_zenoh_numbers_it`
    /// relayed off a real router's wire, and the same file's pico leg is why
    /// the other numbering is NOT what this asserts.
    ///
    /// Kept as its own test rather than folded into an encoder test (the R121j-1a
    /// rationale, unchanged): a refactor that touches this method without
    /// touching the encode path would otherwise silently miswire the policy at
    /// the peer.
    #[test]
    fn consolidation_mode_wire_byte_matches_zenoh_enum_values() {
        assert_eq!(ConsolidationMode::None.wire_byte(), 1u8);
        assert_eq!(ConsolidationMode::Monotonic.wire_byte(), 2u8);
        assert_eq!(ConsolidationMode::Latest.wire_byte(), 3u8);
    }

    /// R311y837 — `from_wire_byte` is the inverse of `wire_byte` over the three
    /// transmitted modes, and maps everything else — `0` (zenoh's `Auto`) and
    /// any unknown value — to `None`, which is what an ABSENT field also means.
    ///
    /// The unknown arm is pinned deliberately: zenoh's decoder falls back to
    /// `Auto` instead of erroring, so a stricter reader here would reject a
    /// message the reference implementation accepts.
    #[test]
    fn consolidation_mode_from_wire_byte_round_trips_and_reads_auto_as_unnamed() {
        for mode in [
            ConsolidationMode::None,
            ConsolidationMode::Monotonic,
            ConsolidationMode::Latest,
        ] {
            assert_eq!(
                ConsolidationMode::from_wire_byte(mode.wire_byte() as u64),
                Some(mode)
            );
        }
        assert_eq!(ConsolidationMode::from_wire_byte(0), Option::None);
        assert_eq!(ConsolidationMode::from_wire_byte(4), Option::None);
        assert_eq!(ConsolidationMode::from_wire_byte(255), Option::None);
    }

    /// The word a byte reads as is the mode that byte encodes: each
    /// transmitted mode's own `wire_byte` reads as that mode's name, `0` reads
    /// as zenoh's `Auto`, and a value zenoh's decoder does not number reads as
    /// no word. Walked through `wire_byte` rather than through literal bytes,
    /// so the numbering stays the one [`ConsolidationMode::wire_byte`] pins.
    #[test]
    fn a_consolidation_byte_reads_as_the_word_of_the_mode_it_encodes() {
        for (mode, word) in [
            (ConsolidationMode::None, "None"),
            (ConsolidationMode::Monotonic, "Monotonic"),
            (ConsolidationMode::Latest, "Latest"),
        ] {
            assert_eq!(
                ConsolidationMode::wire_word(u64::from(mode.wire_byte())),
                Some(word)
            );
        }
        assert_eq!(ConsolidationMode::wire_word(0), Some("Auto"));
        for unknown in [4u64, 0x7F, 0x80, u64::MAX] {
            assert_eq!(ConsolidationMode::wire_word(unknown), Option::None);
        }
    }

    /// R311y836 — an explicitly named mode passes through untouched. This is
    /// zenoh's `mode => mode` arm (`session.rs:2251`) and it is what keeps the
    /// resolution from being a policy that overrides callers.
    #[test]
    fn an_explicit_mode_resolves_to_itself() {
        for mode in [
            ConsolidationMode::None,
            ConsolidationMode::Monotonic,
            ConsolidationMode::Latest,
        ] {
            assert_eq!(ConsolidationMode::resolve_auto(Some(mode), ""), mode);
            // ... and the `_time` arm must not reach an explicit mode either:
            // upstream's guard is `ConsolidationMode::Auto if ..`, so the range
            // only ever redirects the UNNAMED case.
            assert_eq!(
                ConsolidationMode::resolve_auto(Some(mode), "_time=[now(-3s)..]"),
                mode,
                "a caller who named a mode keeps it even under a `_time` range"
            );
        }
    }

    /// The default path, and the whole point: no mode named resolves to LATEST
    /// (`zenoh/src/api/session.rs:2250`).
    #[test]
    fn an_unnamed_mode_resolves_to_latest() {
        assert_eq!(
            ConsolidationMode::resolve_auto(None, ""),
            ConsolidationMode::Latest
        );
        // Other parameters must not disturb it — only `_time` is the carve-out.
        assert_eq!(
            ConsolidationMode::resolve_auto(None, "_max=5;_anyke"),
            ConsolidationMode::Latest
        );
    }

    /// The carve-out (`session.rs:2249`), including the two shapes that would
    /// slip past a naive `contains("_time")`.
    #[test]
    fn an_unnamed_mode_under_a_time_range_resolves_to_none() {
        assert_eq!(
            ConsolidationMode::resolve_auto(None, "_time=[now(-3s)..]"),
            ConsolidationMode::None
        );
        assert_eq!(
            ConsolidationMode::resolve_auto(None, "_max=5;_time=[now(-3s)..];_anyke"),
            ConsolidationMode::None
        );
        // Upstream tests `is_some()`, not "parses" — a malformed range still
        // holds the resolution at None rather than truncating the window.
        assert_eq!(
            ConsolidationMode::resolve_auto(None, "_time=nonsense"),
            ConsolidationMode::None
        );
        // A key that merely CONTAINS the token is not the token.
        assert_eq!(
            ConsolidationMode::resolve_auto(None, "_timeout=5"),
            ConsolidationMode::Latest
        );
        assert_eq!(
            ConsolidationMode::resolve_auto(None, "no_time=1"),
            ConsolidationMode::Latest
        );
    }

    /// The rule apart from the reading: a named mode is kept whatever the range
    /// says, and an unnamed one follows the range. `resolve_auto` is this rule
    /// over zenoh's reading, so the two agree on every input above.
    #[test]
    fn the_rule_keeps_a_named_mode_and_follows_the_range_for_an_unnamed_one() {
        for time_ranged in [false, true] {
            for mode in [
                ConsolidationMode::None,
                ConsolidationMode::Monotonic,
                ConsolidationMode::Latest,
            ] {
                assert_eq!(
                    ConsolidationMode::resolve_auto_on(Some(mode), time_ranged),
                    mode
                );
            }
        }
        assert_eq!(
            ConsolidationMode::resolve_auto_on(None, true),
            ConsolidationMode::None
        );
        assert_eq!(
            ConsolidationMode::resolve_auto_on(None, false),
            ConsolidationMode::Latest
        );
    }

    /// R121j-1e — wire byte mapping invariant for `QueryTarget`. The
    /// mapping mirrors zenoh-pico's `z_query_target_t` enum integer
    /// values (constants.h:263-264). BEST_MATCHING (0) is absent by
    /// design (the encoder predicate clears the ext on default).
    #[test]
    fn query_target_wire_byte_matches_zenoh_pico_enum_values() {
        assert_eq!(QueryTarget::All.wire_byte(), 1u8);
        assert_eq!(QueryTarget::AllComplete.wire_byte(), 2u8);
    }

    /// `from_wire_byte` is the inverse of `wire_byte` and maps the absent /
    /// `0 = BEST_MATCHING` (and any unknown) value to `None` — the wire default
    /// a forwarder's target dispatch (atom 4b) reads.
    #[test]
    fn query_target_from_wire_byte_round_trips_and_defaults_to_best_matching() {
        for t in [QueryTarget::All, QueryTarget::AllComplete] {
            assert_eq!(QueryTarget::from_wire_byte(t.wire_byte() as u64), Some(t));
        }
        assert_eq!(
            QueryTarget::from_wire_byte(0),
            None,
            "0 = BEST_MATCHING is never transmitted -> None (absent default)",
        );
        assert_eq!(
            QueryTarget::from_wire_byte(99),
            None,
            "an unknown target byte falls back to the BestMatching default",
        );
    }
}
