// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The rules of an extension chain's admission that zenoh-pico's reader does not have: contract
//! switch C33, the session core's `ext-body-rules`, which the zenoh-pico preset leaves off.
//!
//! [`crate::ext_admit`] is the reading zenoh-pico's reader also does, and asks these rules where
//! the fact each judges is read (`AddedRules`). A build without the switch compiles none of them
//! and admits what zenoh-pico's reader admits. A build with it refuses, as well, what zenoh 1.10.2
//! refuses of the same chains, and the bytes a body's fields leave over, which neither upstream
//! refuses.
//!
//! ## The reserved encoding
//!
//! An entry whose encoding bits are `0b11` has no body shape. zenoh 1.10.2's reader of an
//! extension it does not declare answers it with `DidntRead` before it looks at the `M` bit
//! (`commons/zenoh-codec/src/common/extension.rs` @ `let body = match self.header & iext::ENC_MASK {`),
//! and no declared extension has that encoding, so every chain reader refuses the whole message
//! whatever the `M` bit says. The chain decode reads such an entry as a unit
//! (`sources/codecs/ext_entry.scxml`, the default arm), because the analyzer must still show
//! it; the refusal is [`ExtAdmission::ReservedEncoding`], one layer up, like the mandatory one.
//! zenoh-pico reads the same entry as a body-less one and goes on
//! (`vendor/zenoh-pico/src/protocol/codec/ext.c` @ `z_result_t _z_msg_ext_unknown_body_decode(_z_msg_ext_body_t *body, uint8_t enc, _z_zbuf_t *zbf) {`,
//! its `default:` arm), refusing it only when it is mandatory, as any unknown mandatory one.
//!
//! ## The bodies zenoh's readers refuse and zenoh-pico's read
//!
//! - A timestamp stack, on a Push, a Request and a Response: flags that are not zero, a count of
//!   at most `MAX_STACK_SIZE` (255) and that many interceptions, each a flags byte and a
//!   length-prefixed run of bytes (`commons/zenoh-codec/src/network/timestamp_stack.rs` @
//!   `let ts_stack: TimestampStack = self.codec.read(&mut *reader)?;`). No reader of zenoh-pico's
//!   network messages has an arm for it, so it is read past as an extension that is not mandatory
//!   (`vendor/zenoh-pico/src/protocol/codec/network.c` @ `z_result_t _z_push_decode_ext_cb(_z_msg_ext_t *extension, void *ctx) {`).
//! - A zid that is an id, one to sixteen bytes not all zero, in a timestamp, a responder and a
//!   source info (`commons/zenoh-codec/src/core/timestamp.rs` @
//!   `let id = uhlc::ID::try_from(&id[..size]).map_err(|_| DidntRead)?;`,
//!   `commons/zenoh-codec/src/core/zenohid.rs` @
//!   `ZenohIdProto::try_from(&id[..self.length]).map_err(|_| DidntRead)`). zenoh-pico copies the
//!   bytes it reads, none and zeros included
//!   (`vendor/zenoh-pico/src/protocol/codec/message.c` @ `_z_zbuf_read_bytes(zbf, info->_source_id.zid.id, 0, zidlen);`).
//! - An undeclaration's suffix that is UTF-8 (`commons/zenoh-codec/src/network/declare.rs` @
//!   `String::from_utf8(buff).map_err(|_| DidntRead)?`), where zenoh-pico copies the bytes
//!   (`vendor/zenoh-pico/src/protocol/codec/declarations.c` @ `_z_zbuf_read_bytes(zbf, (uint8_t *)_z_string_data(&ke->_suffix), 0, len);`).
//! - A Query's value whose schema is at most 255 bytes (`commons/zenoh-codec/src/core/encoding.rs`
//!   @ `let zodec = Zenoh080Bounded::<u8>::new();`), where zenoh-pico reads a schema of any length
//!   the body holds (`vendor/zenoh-pico/src/protocol/codec.c` @ `_Z_RETURN_IF_ERR(_z_string_decode(&en->schema, zbf));`).
//!
//! ## The bytes a body's fields leave over
//!
//! The length of a timestamp's, a timestamp stack's, a responder's and a source info's body is
//! its extent: a body its fields do not fill is malformed, in both directions by one rule. Fields
//! that run past the length are refused by [`crate::ext_admit`], as zenoh-pico refuses them; the
//! bytes the fields leave in the body are refused here. zenoh 1.10.2 reads the header and the
//! length of each of these and then reads the fields from the message's reader rather than from
//! the body, so it never holds the fields to the length
//! (`commons/zenoh-codec/src/network/mod.rs` @
//! `let (_, more): (ZExtZBufHeader<{ ID }>, bool) = self.read(&mut *reader)?;`, followed by
//! `let timestamp: uhlc::Timestamp = self.codec.read(&mut *reader)?;`; the same shape in
//! `commons/zenoh-codec/src/zenoh/mod.rs` @ `let sn: u32 = self.codec.read(&mut *reader)?;`).
//! For a sender whose length agrees with its fields the two readings are one. For one whose length
//! disagrees, zenoh reads the fields across the end of the body into what follows it, or reads the
//! bytes the fields leave as the next extension or as the message's own body: a reading that
//! depends on bytes the extension does not own, so wz refuses the message. zenoh-pico reads each
//! body from a reader of its own and leaves unread what its fields do not read
//! (`vendor/zenoh-pico/src/protocol/codec/network.c` @ `_z_zbuf_t zbf = _z_slice_as_zbuf(extension->_body._zbuf._val);`).
//! The differential test `conformance/differential/tests/zenoh_ext_body_extent.rs` records both
//! answers on bodies one byte shorter and one byte longer than their fields.

use crate::ext_admit::{
    eid_bit, read_bytes, read_len, read_u8, AddedRules, BodyRule, ExtAdmission, ExtCarrier,
    JudgedBody, NetworkEnvelope,
};
use crate::ext_header::EXT_ENC_MASK;
use sce_forge_runtime::codec::SceCursor;

/// The rules of C33, the set [`crate::ext_admit`] asks in a build with `ext-body-rules`.
pub(crate) enum BodyRules {}

impl AddedRules for BodyRules {
    const SCREENED: u128 = RESERVED | eid_bit(TS_STACK_EID);

    fn header(eid: u8) -> Option<ExtAdmission> {
        ((eid & EXT_ENC_MASK) == EXT_ENC_MASK).then_some(ExtAdmission::ReservedEncoding { eid })
    }

    fn body(carrier: ExtCarrier, eid: u8, body: JudgedBody<'_>) -> Option<bool> {
        use NetworkEnvelope as N;
        match (carrier, eid) {
            (ExtCarrier::Network(N::Push | N::Request | N::Response), TS_STACK_EID) => {
                Some(ts_stack_reads(body))
            }
            _ => None,
        }
    }

    fn id(zid: &[u8]) -> bool {
        crate::session_zid::SessionZid::new(zid).is_ok()
    }

    fn suffix(suffix: &[u8]) -> bool {
        core::str::from_utf8(suffix).is_ok()
    }

    fn schema(schema: &[u8]) -> bool {
        schema.len() <= usize::from(u8::MAX)
    }

    fn rest(rule: BodyRule, left: usize) -> bool {
        !fields_fill_the_body(rule) || left == 0
    }
}

/// Every identity whose encoding bits are `0b11`, one bit each: the encoding is an identity's two
/// high bits, so these are the identities `0x60` to `0x7F`.
const RESERVED: u128 = u128::MAX << EXT_ENC_MASK;

/// `pub type TsStack = zextzbuf!(0x7, false);` on a Push, a Request and a Response.
const TS_STACK_EID: u8 =
    crate::ext_header::ext_identity(0x7, false, crate::ext_header::EXT_ENC_ZBUF);

/// Whether the fields the reader `rule` names are the whole of the extension's body, so that a
/// body they end before is malformed. An undeclaration's suffix and a Query's payload are the rest
/// of the body, which upstream also reads inside the body, and a Request's target is a ZInt with
/// no length.
const fn fields_fill_the_body(rule: BodyRule) -> bool {
    matches!(
        rule,
        BodyRule::Timestamp | BodyRule::EntityGlobalId | BodyRule::SourceInfo
    )
}

/// Whether a timestamp stack's body reads, its fields filling it. A body this build holds as
/// something other than plain bytes is not this reader's to judge, and reads.
fn ts_stack_reads(body: JudgedBody<'_>) -> bool {
    let JudgedBody::Plain(bytes) = body else {
        return true;
    };
    let mut cursor = SceCursor::new(bytes);
    read_ts_stack(&mut cursor).is_some() && cursor.remaining() == 0
}

/// A `TsStackType`: flags that are not zero, a count of at most `MAX_STACK_SIZE` and that many
/// interceptions, each a flags byte and a length-prefixed run of bytes.
fn read_ts_stack(cursor: &mut SceCursor<'_>) -> Option<()> {
    /// `commons/zenoh-protocol/src/network/timestamp_stack.rs` @
    /// `pub const MAX_STACK_SIZE: usize = 255;`.
    const MAX_STACK_SIZE: usize = 255;
    if read_u8(cursor)? == 0 {
        return None;
    }
    let count = read_len(cursor)?;
    if count > MAX_STACK_SIZE {
        return None;
    }
    for _ in 0..count {
        read_u8(cursor)?;
        let len = read_len(cursor)?;
        read_bytes(cursor, len)?;
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ext_admit::test_entries::{
        assert_the_length_is_the_extent, network_carriers, unit, zbuf, Entry,
    };
    use crate::ext_admit::{
        declared_identities, judge_ext_chain, judge_ext_entries, ChainRules, DeclarationKind,
        ZenohBody,
    };
    use crate::ext_header::{ext_eid, EXT_FLAG_M};
    use wz_codecs::wire_const;

    /// A Query's value whose schema is 256 bytes, one past the bound: its encoding id with the
    /// schema bit, the schema's length as a ZInt and the schema.
    static SCHEMA_256: [u8; 259] = {
        let mut body = [b'a'; 259];
        body[0] = 0x01;
        body[1] = 0x80;
        body[2] = 0x02;
        body
    };

    /// The same with a schema of 255 bytes, the bound.
    static SCHEMA_255: [u8; 258] = {
        let mut body = [b'a'; 258];
        body[0] = 0x01;
        body[1] = 0xFF;
        body[2] = 0x01;
        body
    };

    /// The reserved encoding is refused on every judged carrier, with the `M` bit clear as well
    /// as set, and before an unknown mandatory entry that precedes nothing: zenoh's reader fails
    /// on the encoding while it reads the body. Turned red by `BodyRules::header` answering none,
    /// or by a `RESERVED` the screen passes the entry by.
    #[test]
    fn the_reserved_encoding_is_refused_whatever_the_mandatory_bit_says() {
        let carriers = [
            ExtCarrier::Transport(wire_const::T_MID_INIT),
            ExtCarrier::Transport(wire_const::T_MID_KEEP_ALIVE),
            ExtCarrier::Transport(wire_const::T_MID_FRAME),
            ExtCarrier::Scouting(wire_const::S_MID_SCOUT),
            ExtCarrier::Network(NetworkEnvelope::Push),
            ExtCarrier::Declaration(DeclarationKind::Final),
            ExtCarrier::Zenoh(ZenohBody::Reply),
        ];
        for carrier in carriers {
            for id in 0u8..16 {
                for m in [0u8, EXT_FLAG_M] {
                    let eid = id | m | EXT_ENC_MASK;
                    for z in [0u8, crate::ext_header::EXT_FLAG_Z] {
                        let verdict = judge_ext_chain(ChainRules::Body, carrier, [eid | z]);
                        assert_eq!(
                            verdict,
                            ExtAdmission::ReservedEncoding { eid },
                            "{carrier:?} {eid:#04x}"
                        );
                        assert!(verdict.is_refusal());
                    }
                }
            }
        }
        // Behind an admissible entry it is still the one reported.
        assert_eq!(
            judge_ext_chain(
                ChainRules::Body,
                ExtCarrier::Transport(wire_const::T_MID_INIT),
                [0x81u8, 0x6F]
            ),
            ExtAdmission::ReservedEncoding { eid: 0x6F }
        );
        // The three encodings that have a body are not refused for it.
        for enc in [0x00u8, 0x20, 0x40] {
            assert_eq!(
                judge_ext_chain(
                    ChainRules::Body,
                    ExtCarrier::Transport(wire_const::T_MID_KEEP_ALIVE),
                    [0x0F | enc]
                ),
                ExtAdmission::Admissible
            );
        }
        // A carrier this build cannot name is still unjudged.
        assert_eq!(
            judge_ext_chain(ChainRules::Body, ExtCarrier::Transport(0x1F), [0x6F]),
            ExtAdmission::Unjudged
        );
    }

    /// `RESERVED` holds exactly the identities whose encoding bits are `0b11`. Turned red by a shift
    /// that is not the encoding's.
    #[test]
    fn the_reserved_identities_are_the_encoding_whose_bits_are_both_set() {
        for eid in 0u8..0x80 {
            assert_eq!(
                RESERVED & eid_bit(eid) != 0,
                eid & EXT_ENC_MASK == EXT_ENC_MASK,
                "{eid:#04x}"
            );
        }
    }

    /// The timestamp stack's rule is of a declared extension, on the three messages that declare
    /// it and on no other, and every identity a rule of this set can refuse is screened in.
    /// Turned red by a `body` arm on another carrier, or by `SCREENED` leaving the stack out.
    #[test]
    fn the_timestamp_stack_rule_is_of_its_declared_extension_and_screened() {
        use NetworkEnvelope as N;
        for carrier in network_carriers() {
            let declared = declared_identities(carrier).expect("a named carrier");
            for eid in 0u8..0x80 {
                let ruled = BodyRules::body(carrier, eid, JudgedBody::Plain(&[])).is_some();
                let stack = eid == TS_STACK_EID
                    && matches!(
                        carrier,
                        ExtCarrier::Network(N::Push | N::Request | N::Response)
                    );
                assert_eq!(ruled, stack, "{carrier:?}: {eid:#04x}");
                if ruled {
                    assert!(declared.contains(&eid), "{carrier:?}: {eid:#04x}");
                    assert!(
                        BodyRules::SCREENED & eid_bit(eid) != 0,
                        "{carrier:?}: {eid:#04x}"
                    );
                }
            }
        }
    }

    /// Each body zenoh's reader refuses and zenoh-pico's reads is refused, and the controls beside
    /// them read: a timestamp whose id is zero or has no byte, a timestamp stack whose flags are
    /// zero or whose interception is cut, a responder whose zid is zero, a suffix that is not
    /// UTF-8 and a schema of 256 bytes. Turned red by `BodyRules::id`, `suffix`, `schema` or
    /// `ts_stack_reads` admitting what it is asked.
    #[test]
    fn each_rule_refuses_what_zenoh_refuses_and_zenoh_pico_reads() {
        use DeclarationKind as K;
        use NetworkEnvelope as N;
        use ZenohBody as Z;
        let push = ExtCarrier::Network(N::Push);
        let cases: [(ExtCarrier, Entry, bool); 11] = [
            (push, zbuf(0x42, &[0x05, 0x01, 0x01]), true),
            (push, zbuf(0x42, &[0x05, 0x01, 0x00]), false),
            (push, zbuf(0x42, &[0x05, 0x00]), false),
            (push, zbuf(0x47, &[0x01, 0x01, 0x02, 0x01, 0xAA]), true),
            (push, zbuf(0x47, &[0x00, 0x00]), false),
            (push, zbuf(0x47, &[0x01, 0x01, 0x02, 0x02, 0xAA]), false),
            (
                ExtCarrier::Network(N::Response),
                zbuf(0x43, &[0x00, 0x00, 0x07]),
                false,
            ),
            (
                ExtCarrier::Declaration(K::UndeclSubscriber),
                zbuf(0x5F, &[0x01, 0x00, 0xFF]),
                false,
            ),
            (ExtCarrier::Zenoh(Z::Query), zbuf(0x43, &SCHEMA_256), false),
            (ExtCarrier::Zenoh(Z::Query), zbuf(0x43, &SCHEMA_255), true),
            (ExtCarrier::Zenoh(Z::Query), unit(0x6F), false),
        ];
        for (carrier, entry, reads) in cases {
            let eid = ext_eid(entry.header);
            let want = match (reads, eid & EXT_ENC_MASK == EXT_ENC_MASK) {
                (true, _) => ExtAdmission::Admissible,
                (false, true) => ExtAdmission::ReservedEncoding { eid },
                (false, false) => ExtAdmission::MalformedExt { eid },
            };
            assert_eq!(
                judge_ext_entries(ChainRules::Body, carrier, [entry]),
                want,
                "{carrier:?}: {eid:#04x}"
            );
        }
    }

    /// A timestamp stack's length is the extent of its flags, its count and its interceptions.
    /// Turned red by `ts_stack_reads` admitting a byte its fields leave over.
    #[test]
    fn a_timestamp_stack_body_its_fields_do_not_fill_is_refused_both_ways() {
        use NetworkEnvelope as N;
        let carriers = [N::Push, N::Request, N::Response].map(ExtCarrier::Network);
        assert_the_length_is_the_extent(
            &carriers,
            TS_STACK_EID,
            &[0x01, 0x01, 0x02, 0x01, 0xAA],
            &[0x01, 0x01, 0x02, 0x01],
            &[0x01, 0x01, 0x02, 0x01, 0xAA, 0x00],
        );
    }

    /// The fields of a timestamp, a responder and a source info fill their body; an
    /// undeclaration's suffix, a Query's payload and a Request's target do not have to. Turned red
    /// by `fields_fill_the_body` leaving one of the first three out or taking one of the others in.
    #[test]
    fn the_bodies_the_fields_must_fill_are_the_ones_with_no_rest() {
        for (rule, fills) in [
            (BodyRule::Timestamp, true),
            (BodyRule::EntityGlobalId, true),
            (BodyRule::SourceInfo, true),
            (BodyRule::WireExpr, false),
            (BodyRule::QueryValue, false),
            (BodyRule::QueryTarget, false),
        ] {
            assert_eq!(fields_fill_the_body(rule), fills, "{rule:?}");
            assert!(BodyRules::rest(rule, 0), "{rule:?}");
            assert_eq!(BodyRules::rest(rule, 1), !fills, "{rule:?}");
        }
    }
}
