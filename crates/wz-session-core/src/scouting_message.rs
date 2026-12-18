// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Scouting-message decode SSOT — the namespace [`crate::inbound`] is NOT.
//!
//! zenoh carries two disjoint message-ID namespaces over the wire, and they
//! COLLIDE numerically: `S_MID_SCOUT` is `0x01` and so is `T_MID_INIT`;
//! `S_MID_HELLO` is `0x02` and so is `T_MID_OPEN`
//! (`wz_codecs::wire_const`). Which namespace a byte belongs to is decided by
//! the link that carried it, not by the byte — so a decoder handed the wrong
//! namespace need not fail, it MISREADS whatever its own rules do not refuse,
//! and a misread is worse than an un-read because every downstream assertion
//! still holds.
//!
//! [`parse_scouting`] is the other half of that pair: it decodes one datagram
//! in the SCOUTING namespace, exactly as [`crate::inbound::parse_inbound`]
//! decodes one in the transport namespace. Neither can be reached from the
//! other's dispatch, which is the point — the caller states which namespace it
//! observed, and stating it wrong is a caller bug rather than a silent
//! reinterpretation inside a shared `match`.
//!
//! # The envelope
//!
//! One header byte carrying `(flags << 5) | mid`, then the body, then a
//! Z-flag-gated extension chain — the same shape the transport envelope has,
//! and pico decodes it in exactly that order
//! (`_z_scouting_message_decode_na`, `src/protocol/codec/message.c:724-761`:
//! header, `switch (mid)`, then `_z_msg_ext_skip_non_mandatories` when
//! `_Z_MSG_EXT_FLAG_Z` is set). The bodies themselves carry no header of their
//! own; SCOUT reads none of the header's flag bits and HELLO reads one
//! (`FLAG_S_HELLO_L`, the locator list).

#[cfg(any(feature = "codec-scout", feature = "codec-hello"))]
use alloc::vec::Vec;

use crate::parse_error::InboundParseError;

#[cfg(any(feature = "codec-scout", feature = "codec-hello"))]
use crate::ext_chain::collect_ext_chain;
#[cfg(any(feature = "codec-scout", feature = "codec-hello"))]
use sce_forge_runtime::codec::SceCursor;
#[cfg(any(feature = "codec-scout", feature = "codec-hello"))]
use wz_codecs::ext_entry::ExtEntryOwned;
#[cfg(any(feature = "codec-scout", feature = "codec-hello"))]
use wz_codecs::wire_const;
// The decode keeps whatever the peer sent: its chain is judged where a participant asks it
// ([`ScoutingFrame::ext_admission`]).
#[cfg(any(feature = "codec-scout", feature = "codec-hello"))]
use wz_codecs::Observer;

#[cfg(feature = "codec-hello")]
use crate::transport_profile::owned::HelloOwned;
#[cfg(feature = "codec-hello")]
use wz_codecs::lent::Hello;
#[cfg(feature = "codec-scout")]
use wz_codecs::scout::ScoutOwned;
#[cfg(feature = "codec-hello")]
use wz_codecs::scouting_hello::ScoutingHelloView;
#[cfg(feature = "codec-scout")]
use wz_codecs::scouting_scout::ScoutingScoutView;

/// One decoded scouting message.
///
/// Deliberately a SEPARATE type from [`crate::inbound::InboundFrame`] rather
/// than two more variants on it. The two namespaces are disjoint upstream —
/// pico models them as `_z_scouting_message_t` and `_z_transport_message_t`,
/// decoded by different functions — and folding them into one enum would make
/// `InboundFrame::Scout` constructible from a transport dispatch, which is the
/// exact confusion this module exists to make unrepresentable.
///
/// `Debug` alone, for the same reason [`crate::inbound::InboundFrame`] carries
/// only `Debug`: the bodies are codegen'd `*Owned` mirrors whose derive set is
/// SCE's and whose tree is read-only from this workspace, and `ExtEntryOwned`
/// is not `Eq`. Tests discriminate with `matches!` rather than `==`.
#[derive(Debug)]
pub enum ScoutingFrame {
    /// A SCOUT: someone asking who is out there.
    #[cfg(feature = "codec-scout")]
    Scout {
        /// The header's Z flag — an extension chain followed the body.
        has_ext: bool,
        /// The decoded body: protocol version, the `what` interest mask, and
        /// the optional zid of the asker.
        body: ScoutOwned,
        /// The chain, decoded when `has_ext`.
        extensions: Vec<ExtEntryOwned>,
    },
    /// A HELLO: someone answering, with their zid and how to reach them.
    #[cfg(feature = "codec-hello")]
    Hello {
        /// The header's Z flag.
        has_ext: bool,
        /// The decoded body: version, whatami, zid, and — when the header's
        /// `FLAG_S_HELLO_L` was set — the locator list.
        body: HelloOwned,
        /// The chain, decoded when `has_ext`.
        extensions: Vec<ExtEntryOwned>,
    },
    /// A MID that is not in the scouting namespace.
    ///
    /// Reported rather than mapped onto the transport namespace: `0x07` here
    /// is NOT a Join, it is a scouting message this build cannot name, and
    /// saying so is the whole difference between an un-read and a misread.
    Unknown {
        /// The MID byte, masked out of the header.
        mid: u8,
    },
}

/// Decode one datagram observed on a SCOUTING link.
///
/// The caller asserts the namespace by choosing this function over
/// [`crate::inbound::parse_inbound`]. For a passive observer the sound
/// discriminator is the DESTINATION: a multicast destination carrying MID
/// `0x01` / `0x02` cannot be an Init / Open, because a multicast transport has
/// no handshake at all — pico's own multicast receive path drops both with
/// "multicast transports are not expected to handle INIT messages"
/// (`src/transport/multicast/rx.c:493-504`).
pub fn parse_scouting(bytes: &[u8]) -> Result<ScoutingFrame, InboundParseError> {
    let (frame, _) = parse_scouting_consuming(bytes)?;
    // A participant refuses a Scout or a Hello that names a zid no node has, as
    // zenoh's decoder refuses it: it reads the id's bytes and refuses the message
    // when they are not a non-zero id (`commons/zenoh-codec/src/core/zenohid.rs` @
    // `ZenohIdProto::try_from(&id[..size]).map_err(|_| DidntRead)`).
    if let Some(refused) = frame.names_no_zid() {
        return Err(InboundParseError::InvalidZid(refused));
    }
    #[cfg(feature = "codec-hello")]
    if let ScoutingFrame::Hello { body, .. } = &frame {
        crate::inbound::refuse_undefined_role(body.whatami())?;
    }
    Ok(frame)
}

/// [`parse_scouting`], and how many bytes of `bytes` the message took: the
/// header, the body and the chain. An `Unknown` MID took its header byte alone.
pub fn parse_scouting_consuming(bytes: &[u8]) -> Result<(ScoutingFrame, usize), InboundParseError> {
    let header = *bytes.first().ok_or(InboundParseError::Empty)?;
    let mid = header & 0x1F;
    match mid {
        #[cfg(feature = "codec-scout")]
        wire_const::S_MID_SCOUT => {
            // The whole message is read by its document
            // (`sources/codecs/scouting_scout.scxml`).
            let mut cursor = SceCursor::new(bytes).observing();
            let view =
                cursor.read_frame(|reader| ScoutingScoutView::read_with(reader, &mut Observer))?;
            let has_ext = view.z();
            let extensions =
                collect_ext_chain(crate::ext_view::walked(view.extensions.as_option()))?;
            let body = view.body.try_into_owned()?;
            Ok((
                ScoutingFrame::Scout {
                    has_ext,
                    body,
                    extensions,
                },
                bytes.len().saturating_sub(cursor.remaining()),
            ))
        }
        #[cfg(feature = "codec-hello")]
        wire_const::S_MID_HELLO => {
            // The whole message is read by its document
            // (`sources/codecs/scouting_hello.scxml`), which binds the header's
            // L bit to the body's locator list.
            let mut cursor = SceCursor::new(bytes).observing();
            let view =
                cursor.read_frame(|reader| ScoutingHelloView::read_with(reader, &mut Observer))?;
            let has_ext = view.z();
            let extensions =
                collect_ext_chain(crate::ext_view::walked(view.extensions.as_option()))?;
            // Held as the lent form first: its list is a node's, which refuses a
            // list past the capacity a node keeps, as the storing decode did.
            let mut lent = Hello::default();
            view.body.into_builder(&mut lent)?;
            let body = lent.try_into_owned_in::<crate::transport_profile::TransportStorage>()?;
            Ok((
                ScoutingFrame::Hello {
                    has_ext,
                    body,
                    extensions,
                },
                bytes.len().saturating_sub(cursor.remaining()),
            ))
        }
        other => Ok((ScoutingFrame::Unknown { mid: other }, 1)),
    }
}

impl ScoutingFrame {
    /// R311y630d — what a conforming PARTICIPANT must do with this frame's
    /// extension chain, the scouting twin of
    /// [`crate::inbound::InboundFrame::ext_admission`].
    ///
    /// It carries the whole reason [`crate::ext_admit::ExtCarrier`] exists.
    /// SCOUT is MID `0x01` and so is INIT, and the two have DIFFERENT
    /// extension spaces: `zenoh-protocol-1.5.0/src/scouting/{scout,hello}.rs`
    /// declare no `mod ext` at all, while `transport/init.rs` declares eight.
    /// Judging a SCOUT against INIT's table would admit an extension nothing
    /// in the scouting namespace defines — a confident wrong answer, which is
    /// exactly what `the_two_namespaces_collide_on_the_same_byte` in this
    /// module has asserted the shape of since R311y607.
    ///
    /// pico agrees that the space is empty by construction:
    /// `_z_scouting_message_decode_na` ends in
    /// `_z_msg_ext_skip_non_mandatories` (`src/protocol/codec/message.c:756`),
    /// which refuses every mandatory entry without exception.
    ///
    /// Judged by `rules`: the reading session's, or the build's for a reader with no session
    /// ([`ChainRules::BUILD`](crate::ext_admit::ChainRules::BUILD)).
    pub fn ext_admission(
        &self,
        rules: crate::ext_admit::ChainRules,
    ) -> crate::ext_admit::ExtAdmission {
        use crate::ext_admit::{judge_ext_chain, ExtAdmission, ExtCarrier};
        #[cfg(any(feature = "codec-scout", feature = "codec-hello"))]
        fn judge(
            rules: crate::ext_admit::ChainRules,
            mid: u8,
            entries: &[ExtEntryOwned],
        ) -> ExtAdmission {
            judge_ext_chain(
                rules,
                ExtCarrier::Scouting(mid),
                entries.iter().map(|e| e.header),
            )
        }
        #[cfg(not(any(feature = "codec-scout", feature = "codec-hello")))]
        let _ = rules;
        match self {
            #[cfg(feature = "codec-scout")]
            ScoutingFrame::Scout { extensions, .. } => {
                judge(rules, wire_const::S_MID_SCOUT, extensions)
            }
            #[cfg(feature = "codec-hello")]
            ScoutingFrame::Hello { extensions, .. } => {
                judge(rules, wire_const::S_MID_HELLO, extensions)
            }
            ScoutingFrame::Unknown { .. } => ExtAdmission::Unjudged,
        }
    }

    /// R311y668 (§1.2a) — what this scouting message IS, in one word, the
    /// scouting twin of [`crate::inbound::InboundFrame::kind_name`].
    ///
    /// Needed for the same reason the transport one is and by the same caller:
    /// R311y668 gave the analyzer's flow listing its datagram rows, and a
    /// scouting-only capture's content is entirely in this namespace — so
    /// without a name here the rows that finally appeared would have said only
    /// how many.
    ///
    /// The names deliberately do NOT collide with the transport namespace's,
    /// and that is the whole point of the two enums being separate: a listing
    /// showing `Scout` and one showing `Init` are showing byte `0x01` read two
    /// different ways, and a reader must be able to tell which.
    pub fn kind_name(&self) -> &'static str {
        match self {
            #[cfg(feature = "codec-scout")]
            ScoutingFrame::Scout { .. } => "Scout",
            #[cfg(feature = "codec-hello")]
            ScoutingFrame::Hello { .. } => "Hello",
            ScoutingFrame::Unknown { .. } => "Unknown",
        }
    }

    /// The number a record's `kind` carries for this message,
    /// in the ONE kind space `InboundFrame::kind_code` publishes.
    ///
    /// One space and not a second one starting at 1: a consumer switches on
    /// `kind` alone, and a Scout numbered 1 would land on its Init case. So the
    /// scouting kinds take the next numbers after the transport's (10 and 11),
    /// `Unknown` shares 255 because it is the same fact — a MID this build does
    /// not know — and `0` stays the caller's, for bytes that did not decode.
    /// The record's `origin` still says which list, but the kind does not lean
    /// on it. A transport kind added later takes 12, and `InboundFrame::kind_code`
    /// says so beside its own arms.
    ///
    /// Adjacent to [`Self::kind_name`] for the reason `InboundFrame::kind_code`
    /// sits beside its name: the arms share the variants' `#[cfg]`s, so a
    /// variant added here fails this match rather than taking a default.
    pub fn kind_code(&self) -> u8 {
        match self {
            #[cfg(feature = "codec-scout")]
            ScoutingFrame::Scout { .. } => 10,
            #[cfg(feature = "codec-hello")]
            ScoutingFrame::Hello { .. } => 11,
            ScoutingFrame::Unknown { .. } => 255,
        }
    }

    /// The protocol version this message announces: a Scout's and a Hello's
    /// body both begin with one. `None` for a MID this build does not know.
    pub fn announced_version(&self) -> Option<u8> {
        match self {
            #[cfg(feature = "codec-scout")]
            ScoutingFrame::Scout { body, .. } => Some(body.version),
            #[cfg(feature = "codec-hello")]
            ScoutingFrame::Hello { body, .. } => Some(body.version),
            ScoutingFrame::Unknown { .. } => None,
        }
    }

    /// Why the zid this message names is no zid: a Hello's, and a Scout's when
    /// it names its asker. `None` for a zid, for a Scout that names nobody and
    /// for a MID this build does not know. A participant refuses such a message
    /// ([`parse_scouting`]); an observer reads it and reports this on its row.
    pub fn names_no_zid(&self) -> Option<crate::session_zid::ZidError> {
        match self {
            #[cfg(feature = "codec-scout")]
            ScoutingFrame::Scout { body, .. } => body
                .zid
                .as_option()
                .and_then(|zid| crate::session_zid::SessionZid::new(zid.as_slice()).err()),
            #[cfg(feature = "codec-hello")]
            ScoutingFrame::Hello { body, .. } => {
                crate::session_zid::SessionZid::new(body.zid.as_slice()).err()
            }
            ScoutingFrame::Unknown { .. } => None,
        }
    }
}

/// [`parse_scouting`] as a passive OBSERVER reads a datagram: a Scout or a Hello
/// announcing a protocol version other than [`wire_const::PROTOCOL_VERSION`] is
/// [`InboundParseError::ForeignVersion`] rather than a decoded message.
///
/// A participant keeps [`parse_scouting`], which follows upstream: zenoh's
/// scouting reads a Hello without comparing its version. An observer cannot
/// borrow that leniency. A participant receives from the group it joined, while
/// an observer is handed every datagram on a port, and arbitrary bytes there
/// decode as a Hello with a zid and a role often enough to populate a census with
/// nodes nobody runs. The version byte is the one field of the body that the
/// protocol fixes, so it is what tells a Hello from bytes that merely parse as
/// one.
///
/// The bytes the message took are returned with it, as
/// [`parse_scouting_consuming`] returns them: a datagram is one scouting message,
/// and whether that message accounts for the whole datagram is the other half of
/// telling a Hello from bytes that open like one (see `VersionEvidence` in the
/// passive reader).
pub fn parse_scouting_observed(bytes: &[u8]) -> Result<(ScoutingFrame, usize), InboundParseError> {
    parse_scouting_observed_keeping(bytes).0
}

/// [`parse_scouting_observed`], and for a message it refuses as another
/// version, what the decode read of it before the refusal: which message, its
/// zid, and whether it took the whole datagram. See
/// [`crate::foreign_version`].
pub fn parse_scouting_observed_keeping(
    bytes: &[u8],
) -> (
    Result<(ScoutingFrame, usize), InboundParseError>,
    Option<crate::foreign_version::ForeignVersionMessage>,
) {
    use crate::foreign_version::{ForeignVersionMessage, VersionBearing};
    let (frame, consumed) = match parse_scouting_consuming(bytes) {
        Ok(read) => read,
        Err(e) => return (Err(e), None),
    };
    match frame.announced_version() {
        Some(version) if version != wz_codecs::wire_const::PROTOCOL_VERSION => {
            let (kind, zid) = match &frame {
                #[cfg(feature = "codec-scout")]
                ScoutingFrame::Scout { body, .. } => (
                    VersionBearing::Scout,
                    body.zid.as_option().map(|zid| zid.as_slice().to_vec()),
                ),
                #[cfg(feature = "codec-hello")]
                ScoutingFrame::Hello { body, .. } => {
                    (VersionBearing::Hello, Some(body.zid.as_slice().to_vec()))
                }
                ScoutingFrame::Unknown { .. } => {
                    return (Err(InboundParseError::ForeignVersion { version }), None)
                }
            };
            let foreign = ForeignVersionMessage {
                version,
                kind,
                zid,
                whole: consumed == bytes.len(),
            };
            (
                Err(InboundParseError::ForeignVersion { version }),
                Some(foreign),
            )
        }
        _ => (Ok((frame, consumed)), None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "codec-scout")]
    use wz_codecs::scout::Scout;

    /// The whole reason this module exists, stated as an assertion: the two
    /// namespaces disagree on what byte `0x01` means, so a decoder that reads
    /// one with the other's dispatch produces a confident wrong answer.
    #[test]
    fn the_two_namespaces_collide_on_the_same_byte() {
        assert_eq!(
            wire_const::S_MID_SCOUT,
            wire_const::T_MID_INIT,
            "SCOUT and INIT share a MID; that is why the link decides"
        );
        assert_eq!(
            wire_const::S_MID_HELLO,
            wire_const::T_MID_OPEN,
            "HELLO and OPEN share a MID"
        );
    }

    #[cfg(feature = "codec-scout")]
    fn scout_wire(flags: u8) -> alloc::vec::Vec<u8> {
        scout_wire_asking(0x03, flags)
    }

    /// [`scout_wire`] asking for the roles of `what`.
    #[cfg(feature = "codec-scout")]
    fn scout_wire_asking(what: u8, flags: u8) -> alloc::vec::Vec<u8> {
        let mut scout = Scout::new();
        scout.version = 0x09;
        scout.set_what(what);
        scout.set_i(true);
        scout.set_zid_len_m1(3);
        scout.zid = Some(
            sce_forge_runtime::codec::Bytes::try_from(&[0xAAu8, 0xBB, 0xCC, 0xDD] as &[u8])
                .unwrap(),
        )
        .into();
        let mut wire = alloc::vec![wire_const::S_MID_SCOUT | flags];
        wire.extend_from_slice(&scout.encode_to_vec());
        wire
    }

    #[cfg(feature = "codec-scout")]
    #[test]
    fn a_scout_decodes_through_the_scouting_namespace() {
        let wire = scout_wire(0);
        match parse_scouting(&wire).expect("a well-formed SCOUT must decode") {
            ScoutingFrame::Scout {
                has_ext,
                body,
                extensions,
            } => {
                assert!(!has_ext);
                assert!(extensions.is_empty());
                assert_eq!(body.version, 0x09);
                assert_eq!(body.what(), 0x03);
                assert!(body.i(), "the zid-present bit must survive the decode");
            }
            other => panic!("SCOUT decoded as {other:?}"),
        }
    }

    /// The NEGATIVE arm, and the one that would have caught the defect this
    /// module fixes: the same bytes read through the TRANSPORT namespace do
    /// not fail — they come back as a confident `Init`. A test that only
    /// asserted the positive arm would pass on a build that still misroutes.
    ///
    /// An Init's role lies where a Scout's `what` has its low two bits, so the
    /// one Scout a participant's transport read does refuse is one asking for
    /// the router and the peer together, whose bits are no role's: every other
    /// mask a Scout asks with comes back as an `Init`.
    #[cfg(all(feature = "codec-scout", feature = "codec-init-body"))]
    #[test]
    fn the_same_bytes_read_as_transport_are_a_confident_init() {
        for what in 0b001..=0b111u8 {
            let wire = scout_wire_asking(what, 0);
            assert!(
                matches!(parse_scouting(&wire), Ok(ScoutingFrame::Scout { .. })),
                "CONTROL: a Scout asking {what:#05b}"
            );
            let read = crate::inbound::parse_inbound(&wire);
            if what & 0b11 == 0b11 {
                assert_eq!(
                    read.err(),
                    Some(InboundParseError::UndefinedRole),
                    "a SCOUT asking {what:#05b} read as an Init names no role"
                );
                continue;
            }
            let misread = read.expect("this is the defect: it does not fail, it misreads");
            assert!(
                matches!(misread, crate::inbound::InboundFrame::Init { .. }),
                "a SCOUT asking {what:#05b} read in the transport namespace comes \
                 back as Init, not as an error: {misread:?}"
            );
        }
    }

    #[cfg(feature = "codec-hello")]
    #[test]
    fn a_hello_without_locators_decodes() {
        let mut hello = Hello::new();
        hello.version = 0x09;
        hello.set_whatami(0x01);
        hello.set_zid_len_m1(3);
        hello.zid = sce_forge_runtime::codec::Bytes::try_from(&[1u8, 2, 3, 4] as &[u8]).unwrap();
        let mut wire = alloc::vec![wire_const::S_MID_HELLO];
        wire.extend_from_slice(&hello.encode_to_vec());
        match parse_scouting(&wire).expect("a well-formed HELLO must decode") {
            ScoutingFrame::Hello { body, .. } => {
                assert_eq!(body.version, 0x09);
                assert_eq!(body.whatami(), 0x01);
            }
            other => panic!("HELLO decoded as {other:?}"),
        }
    }

    /// A participant refuses a Hello whose zid is zero where it reads it, as zenoh's decoder
    /// does; an observer reads the same Hello and is told why it names nobody.
    #[cfg(feature = "codec-hello")]
    #[test]
    fn a_hello_naming_a_zero_zid_is_refused_by_a_participant_and_read_by_an_observer() {
        let hello_of = |zid: &[u8]| {
            let mut hello = Hello::new();
            hello.version = wire_const::PROTOCOL_VERSION;
            hello.set_whatami(0x01);
            hello.set_zid_len_m1((zid.len() - 1) as u8);
            hello.zid = sce_forge_runtime::codec::Bytes::try_from(zid).unwrap();
            let mut wire = alloc::vec![wire_const::S_MID_HELLO];
            wire.extend_from_slice(&hello.encode_to_vec());
            wire
        };
        let zero = hello_of(&[0, 0, 0, 0]);
        assert_eq!(
            parse_scouting(&zero).err(),
            Some(InboundParseError::InvalidZid(
                crate::session_zid::ZidError::AllZero { len: 4 }
            ))
        );
        let (observed, _) = parse_scouting_observed(&zero).expect("an observer reads it");
        assert_eq!(
            observed.names_no_zid(),
            Some(crate::session_zid::ZidError::AllZero { len: 4 })
        );
        // Control: one byte that is not zero makes the same Hello a zid's.
        let named = hello_of(&[0, 0, 0, 1]);
        assert!(parse_scouting(&named).is_ok());
    }

    /// A Hello whose role bits name no role is refused by a participant, as zenoh's decoder refuses
    /// it, and read by an observer, which has a capture to read past. CONTROL: the same Hello of a
    /// role is read by both. Turned red by a participant's read that hands the bits on unjudged.
    #[cfg(feature = "codec-hello")]
    #[test]
    fn a_hello_of_no_role_is_refused_by_a_participant_and_read_by_an_observer() {
        // The role in the low two bits of the flags byte, a zid of one byte behind it.
        let wire = |role: u8| [wire_const::S_MID_HELLO, 0x09, role, 0xAA];
        assert!(
            matches!(parse_scouting(&wire(0b01)), Ok(ScoutingFrame::Hello { .. })),
            "CONTROL"
        );
        assert!(matches!(
            parse_scouting(&wire(0b11)),
            Err(InboundParseError::UndefinedRole)
        ));
        match parse_scouting_observed(&wire(0b11)) {
            Ok((ScoutingFrame::Hello { body, .. }, 4)) => assert_eq!(body.whatami(), 0b11),
            other => panic!("an observer read {other:?}"),
        }
    }

    /// An observer refuses a Hello and a Scout of another protocol version; a
    /// participant's decode of the same bytes still succeeds, as upstream's does.
    #[cfg(all(feature = "codec-scout", feature = "codec-hello"))]
    #[test]
    fn an_observer_refuses_a_foreign_version_that_a_participant_reads() {
        let mut hello = Hello::new();
        hello.version = 0x08;
        hello.set_whatami(0x01);
        hello.set_zid_len_m1(3);
        hello.zid = sce_forge_runtime::codec::Bytes::try_from(&[1u8, 2, 3, 4] as &[u8]).unwrap();
        let mut wire = alloc::vec![wire_const::S_MID_HELLO];
        wire.extend_from_slice(&hello.encode_to_vec());
        assert!(parse_scouting(&wire).is_ok());
        assert!(matches!(
            parse_scouting_observed(&wire),
            Err(InboundParseError::ForeignVersion { version: 0x08 })
        ));

        let mut scout = scout_wire(0);
        scout[1] = 0x00;
        assert!(parse_scouting(&scout).is_ok());
        assert!(matches!(
            parse_scouting_observed(&scout),
            Err(InboundParseError::ForeignVersion { version: 0x00 })
        ));
        let own = scout_wire(0);
        assert!(
            matches!(parse_scouting_observed(&own), Ok((_, n)) if n == own.len()),
            "the version this workspace reads is read, and the message is the datagram"
        );
    }

    /// R2059 (open-debt item 421) — EVERY zid width a Hello can carry, decoded
    /// off the wire and compared BYTE FOR BYTE.
    ///
    /// # The gap
    ///
    /// A zid's length rides in the top nibble of the common byte, stored minus
    /// one, so a Hello can name a zid of 1 to 16 bytes. Item 420 fixed a misread
    /// of that nibble and item 421 recorded what the fix left behind: the two
    /// scouting e2e each pin ONE width -- 16 bytes in `wz_scout_zenohd_interop`
    /// and 4 in `zenohd_scouts_wz_interop` -- so between them they walk two
    /// values out of sixteen, and only when a zenohd is present.
    ///
    /// The item is careful, and it was right to be: the short path is NOT
    /// unwalked, because the second e2e really does decode a 4-byte zid. What
    /// was missing is a DETERMINISTIC reading of the whole axis, and the test
    /// beside this one shows why the existing coverage did not amount to it --
    /// `a_hello_without_locators_decodes` builds a 4-byte zid, decodes it, and
    /// then asserts about `version` and `whatami` and never looks at `zid` at
    /// all. A decode that dropped or truncated the zid passes it.
    ///
    /// # Why the bytes and not the length
    ///
    /// Asserting the recovered LENGTH would pass on a decoder that read the
    /// right count from the wrong offset. The zid here is filled with a
    /// width-dependent pattern so that every width has a distinct body, and the
    /// comparison is against the bytes that went in.
    #[cfg(feature = "codec-hello")]
    #[test]
    fn every_zid_width_a_hello_can_carry_decodes_to_the_bytes_that_went_in() {
        let mut widths_seen = alloc::vec::Vec::new();
        for len in 1usize..=16 {
            // A distinct body per width: `len` in the top byte so a decode that
            // read the right count at the wrong offset cannot match, and an
            // ascending tail so a truncation shows up as a short vector rather
            // than as equal-prefix bytes.
            let zid: alloc::vec::Vec<u8> = (0..len).map(|i| (len as u8) << 4 | i as u8).collect();

            let mut hello = Hello::new();
            hello.version = 0x09;
            hello.set_whatami(0x01);
            hello.set_zid_len_m1((len - 1) as u8);
            hello.zid = sce_forge_runtime::codec::Bytes::try_from(zid.as_slice()).unwrap();
            let mut wire = alloc::vec![wire_const::S_MID_HELLO];
            wire.extend_from_slice(&hello.encode_to_vec());

            match parse_scouting(&wire).expect("a well-formed HELLO must decode") {
                ScoutingFrame::Hello { body, .. } => {
                    assert_eq!(
                        body.zid_len_m1(),
                        (len - 1) as u8,
                        "a {len}-byte zid must come back with nibble {}",
                        len - 1
                    );
                    assert_eq!(
                        &body.zid[..],
                        &zid[..],
                        "the {len}-byte zid decoded to different bytes than it \
                         was encoded from"
                    );
                    widths_seen.push(len);
                }
                other => panic!("a {len}-byte-zid HELLO decoded as {other:?}"),
            }
        }

        // ANTI-VACUITY: the loop above is the population, and a body that
        // stopped decoding would land in the panic arm rather than here -- but a
        // range that stopped being a range would leave this empty and agree
        // with everything.
        assert_eq!(
            widths_seen,
            (1usize..=16).collect::<alloc::vec::Vec<usize>>(),
            "the sweep did not reach every width the nibble can name"
        );
    }

    /// A JOIN's MID means nothing in this namespace, and the answer is a NAME
    /// for the gap rather than a decode of the wrong message.
    #[test]
    fn a_transport_mid_is_unknown_here_rather_than_decoded() {
        let wire = [0x07u8, 0, 0, 0];
        let decoded = parse_scouting(&wire).expect("an unknown MID is not an error");
        assert!(
            matches!(decoded, ScoutingFrame::Unknown { mid: 0x07 }),
            "a JOIN's MID must be NAMED as unknown here, not decoded: {decoded:?}"
        );
    }

    #[test]
    fn an_empty_datagram_is_rejected_rather_than_defaulted() {
        assert!(matches!(parse_scouting(&[]), Err(InboundParseError::Empty)));
    }
}

// ── R311y668 (§1.2a) — the scouting NAME, pinned the same way the transport one
//    is (`crate::inbound::kind_name_tests`). The collision is the reason it needs
//    its own pin: `S_MID_SCOUT` and `T_MID_INIT` are the same byte, so a listing
//    that printed `Init` for a scouting datagram would be a confident wrong
//    answer rather than an absent one. ──
#[cfg(test)]
mod kind_name_tests {
    use super::*;
    use alloc::vec::Vec;

    /// Every variant this build can reach, as (wire, expected name), over real
    /// `parse_scouting` decodes.
    fn reachable() -> Vec<(Vec<u8>, &'static str)> {
        let mut cases: Vec<(Vec<u8>, &'static str)> = Vec::new();

        #[cfg(feature = "codec-scout")]
        {
            let mut scout = wz_codecs::scout::Scout::new();
            scout.version = 0x09;
            scout.set_what(0x03);
            scout.set_i(true);
            scout.set_zid_len_m1(3);
            scout.zid = Some(
                sce_forge_runtime::codec::Bytes::try_from(&[0x11u8, 0x22, 0x33, 0x44] as &[u8])
                    .unwrap(),
            )
            .into();
            let mut wire = alloc::vec![wire_const::S_MID_SCOUT];
            wire.extend_from_slice(&scout.encode_to_vec());
            cases.push((wire, "Scout"));
        }

        #[cfg(feature = "codec-hello")]
        {
            let mut hello = wz_codecs::lent::Hello::new();
            hello.version = 0x09;
            hello.set_whatami(0x01);
            hello.set_zid_len_m1(3);
            hello.zid =
                sce_forge_runtime::codec::Bytes::try_from(&[0xA0u8, 0xA1, 0xA2, 0xA3] as &[u8])
                    .unwrap();
            let mut wire = alloc::vec![wire_const::S_MID_HELLO];
            wire.extend_from_slice(&hello.encode_to_vec());
            cases.push((wire, "Hello"));
        }

        // A MID in neither scouting slot. Ungated, so a build with no scouting
        // codec at all still has a case and this vector is never empty.
        cases.push((alloc::vec![0x1F], "Unknown"));
        cases
    }

    /// The set this build must reach, stated independently of the vector — the
    /// R311y634 rule, and the same guard the transport pin needed after a
    /// default-feature build made its vector a single ungated case.
    // `vec![]` cannot express this: every element is `#[cfg]`-gated, and a macro
    // literal has no place to put the attribute. The lint is reading the shape and
    // not the reason.
    #[allow(clippy::vec_init_then_push)]
    fn expected_names() -> Vec<&'static str> {
        let mut want: Vec<&'static str> = Vec::new();
        #[cfg(feature = "codec-scout")]
        want.push("Scout");
        #[cfg(feature = "codec-hello")]
        want.push("Hello");
        want.push("Unknown");
        want
    }

    #[test]
    fn the_fixture_vector_reaches_every_scouting_variant_this_build_has() {
        let got: Vec<&'static str> = reachable().into_iter().map(|(_, n)| n).collect();
        for want in expected_names() {
            assert!(
                got.contains(&want),
                "`{want}` is a variant this build compiles and no fixture \
                 reaches it, so nothing checks its name: {got:?}"
            );
        }
    }

    #[test]
    fn every_reachable_scouting_variant_is_named_by_its_own_identifier() {
        for (wire, expected) in reachable() {
            let frame = parse_scouting(&wire).expect("the fixture wire decodes");
            assert_eq!(
                frame.kind_name(),
                expected,
                "wire {wire:02X?} decoded to {frame:?}, whose name must be \
                 `{expected}`"
            );
        }
    }

    /// THE ONE THAT MATTERS HERE: no scouting name may collide with a transport
    /// name. Byte `0x01` is a SCOUT on the scouting group and an INIT on a
    /// session link, and a listing whose two namespaces shared a word would make
    /// those two events indistinguishable in the one place a reader looks.
    #[cfg(all(feature = "codec-scout", feature = "codec-init-body"))]
    #[test]
    fn no_scouting_name_collides_with_a_transport_name() {
        let scouting: Vec<&'static str> = reachable()
            .into_iter()
            .map(|(_, n)| n)
            // `Unknown` is deliberately shared: both enums have an
            // un-nameable-MID arm and it means the same thing in each.
            .filter(|n| *n != "Unknown")
            .collect();
        for name in scouting {
            let transport =
                crate::inbound::parse_inbound(&[wire_const::T_MID_INIT, 0x09, 0x01, 0xAA])
                    .expect("the init wire decodes");
            assert_ne!(
                name,
                transport.kind_name(),
                "a scouting message and a transport message must not print the \
                 same word for the same byte"
            );
        }
    }
}
