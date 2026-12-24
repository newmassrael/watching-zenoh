// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The batch compression a session's links offer (`CoopConfig::compression`): a link both ends of
//! which offered it writes each batch after its handshake behind a header of one byte, its payload
//! lz4-compressed where that is shorter, and inflates each batch it reads, as upstream's handshake
//! settles it (`io/zenoh-transport/src/unicast/establishment/ext/compression.rs` @
//! `pub(crate) struct CompressionFsm<'a> {`) and its batch
//! wraps it (`io/zenoh-transport/src/common/batch.rs` @
//! `lz4_flex::block::compress_into(payload, b)`); a link whose ends did not both offer it
//! runs bare. A build that sends only from the slots its links lend refuses it at the open.
//!
//! The links are the world's streams (`tests::sim`), read where the listener is bound.

#[cfg(all(
    feature = "listen",
    feature = "connectivity",
    not(feature = "tx-lend-only")
))]
use wz_session_core::compression::decompress_batch;

use super::client_config;
use super::sim::{each_seed, Sim};
#[cfg(all(
    feature = "listen",
    feature = "connectivity",
    not(feature = "tx-lend-only")
))]
use super::transport_mode::{holds, tapped_exchange, two_sessions_exchange_puts};
use crate::{CoopConfig, OpenError, SessionCompression};

/// The client's config, offering compression.
fn compressing() -> crate::tests::Stated {
    client_config().with(|config| CoopConfig {
        compression: Some(SessionCompression::Lz4),
        ..config
    })
}

/// A build that sends from the heap where it must admits a session that offers compression: an
/// open of a config that names nothing to dial is refused for that alone. Turned red by an
/// admission that refuses compression in a build that carries it.
#[cfg(not(feature = "tx-lend-only"))]
#[test]
fn a_build_with_compression_admits_a_session_that_offers_it() {
    each_seed(|seed| {
        assert_eq!(
            Sim::new(seed).refusal_of(compressing()),
            Some(OpenError::NoEndpoint)
        );
    });
}

/// A build that sends only from the slots its links lend refuses a session that offers
/// compression, whose compressed copy of each batch it could not build, and admits one that does
/// not. Turned red by an open that lets compression through beside `tx-lend-only`.
#[cfg(feature = "tx-lend-only")]
#[test]
fn a_lend_only_build_refuses_a_session_that_offers_compression() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        assert_eq!(
            sim.refusal_of(compressing()),
            Some(OpenError::CompressionLendOnly)
        );
        assert_eq!(
            sim.refusal_of(client_config()),
            Some(OpenError::NoEndpoint),
            "CONTROL"
        );
    });
}

/// The units of one direction of a stream, each behind its length of two bytes, little-endian,
/// read to the stream's end. `None` when the bytes do not read so.
#[cfg(all(
    feature = "listen",
    feature = "connectivity",
    not(feature = "tx-lend-only")
))]
fn units(stream: &[u8]) -> Option<Vec<&[u8]>> {
    let mut rest = stream;
    let mut units = Vec::new();
    while !rest.is_empty() {
        let (head, tail) = rest.split_at_checked(2)?;
        let len = usize::from(u16::from_le_bytes([head[0], head[1]]));
        let (unit, tail) = tail.split_at_checked(len)?;
        units.push(unit);
        rest = tail;
    }
    Some(units)
}

/// A payload lz4 makes shorter, of fewer bytes than a batch of the world's sessions holds.
#[cfg(all(
    feature = "listen",
    feature = "connectivity",
    not(feature = "tx-lend-only")
))]
fn compressible() -> Vec<u8> {
    b"a batch compresses this, ".repeat(24)
}

/// Each end's Init names what it offers in ascending order of the extensions' ids, as upstream's
/// encoder writes them (`commons/zenoh-codec/src/transport/init.rs` @ `// Extensions`): the
/// compression offer, staged at the open, ahead of the patch level the session is made with. Turned
/// red by a chain written in the order its entries were staged.
#[cfg(all(
    feature = "listen",
    feature = "connectivity",
    not(feature = "tx-lend-only")
))]
#[test]
fn an_inits_offers_stand_in_ascending_order_of_their_ids() {
    use wz_session_core::inbound::{parse_inbound, InboundFrame};
    each_seed(|seed| {
        let tap = tapped_exchange(compressing, b"x", seed);
        for (named, stream) in [("InitSyn", &tap.towards), ("InitAck", &tap.from)] {
            let units = units(stream).expect("each unit is behind its length");
            let Ok(InboundFrame::Init {
                is_ack, extensions, ..
            }) = parse_inbound(units[0])
            else {
                panic!("the first unit is no {named}");
            };
            assert_eq!(is_ack, named == "InitAck");
            let ids: Vec<u8> = extensions.iter().map(|ext| ext.ext_id()).collect();
            assert!(
                ids.contains(&0x06) && ids.contains(&0x07),
                "CONTROL: the {named} carries the compression offer and the patch level: {ids:?}"
            );
            assert!(
                ids.is_sorted_by(|one, next| one < next),
                "the {named}'s ids ascend: {ids:?}"
            );
        }
    });
}

/// On a link both ends of which offered compression, every unit each end writes after the two of
/// its handshake is a batch behind its header: each inflates, the client's put among them, and the
/// put's bytes are on the stream only compressed. The CONTROL is the same exchange between ends
/// that offer none, whose stream carries the put's bytes as they are. Turned red by a transport
/// that does not stage the session's offer on a link's actions, whose ends write their batches
/// bare.
#[cfg(all(
    feature = "listen",
    feature = "connectivity",
    not(feature = "tx-lend-only")
))]
#[test]
fn a_compressing_link_writes_each_batch_after_its_handshake_behind_its_header() {
    let payload = compressible();
    each_seed(|seed| {
        let tap = tapped_exchange(compressing, &payload, seed);
        let inflated = |stream: &[u8], end: &str| -> Vec<Vec<u8>> {
            units(stream).expect("each unit is behind its length")[2..]
                .iter()
                .map(|unit| {
                    decompress_batch(unit, usize::from(u16::MAX))
                        .unwrap_or_else(|| panic!("each batch {end} wrote inflates"))
                })
                .collect()
        };
        let towards = inflated(&tap.towards, "the client");
        assert!(
            towards.iter().any(|batch| holds(batch, &payload)),
            "the client's put is in a batch it wrote"
        );
        assert!(
            units(&tap.towards).expect("read above")[2..]
                .iter()
                .all(|unit| !holds(unit, &payload[..64])),
            "the put's bytes are on the stream only compressed"
        );
        let from = inflated(&tap.from, "the listener");
        assert!(
            from.iter().any(|batch| holds(batch, b"reply")),
            "the listener's put is in a batch it wrote"
        );
        let bare = tapped_exchange(client_config, &payload, seed);
        assert!(
            units(&bare.towards)
                .expect("each unit is behind its length")
                .iter()
                .any(|unit| holds(unit, &payload)),
            "CONTROL: a link that does not compress carries the put's bytes as they are"
        );
    });
}

/// Two sessions that both offer compression exchange puts over their link both ways, a put of
/// many bytes among them. Turned red by an end that reads a compressed batch as a bare one.
#[cfg(all(
    feature = "listen",
    feature = "connectivity",
    not(feature = "tx-lend-only")
))]
#[test]
fn two_sessions_that_offer_compression_exchange_puts_over_it() {
    two_sessions_exchange_puts(compressing, compressing, false);
}

/// A link whose ends offered compression at one end only runs bare, and the puts go on. Turned red
/// by an end that compresses when only its own session offered it.
#[cfg(all(
    feature = "listen",
    feature = "connectivity",
    not(feature = "tx-lend-only")
))]
#[test]
fn a_link_compresses_only_when_both_ends_offer_it() {
    two_sessions_exchange_puts(compressing, client_config, false);
    two_sessions_exchange_puts(client_config, compressing, false);
}
