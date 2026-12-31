// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The batch compression a session's links offer (`OpenAsks::compression`): a link both ends of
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
use super::transport_mode::{
    dialler, holds, listener, tapped_exchange, two_sessions_exchange_puts,
};
use crate::{OpenError, SessionCompression};

/// The client's config, offering compression.
fn compressing() -> crate::tests::Stated {
    client_config().asking(|asks| crate::OpenAsks {
        compression: Some(SessionCompression::Lz4),
        ..asks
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

/// A session that closes ends its link with its Close, behind the header of its batch where the link
/// compresses, so its peer reads that the session ended and why and not only the stream's end. The
/// CONTROL is the same close on a link that does not compress.
#[cfg(all(
    feature = "listen",
    feature = "connectivity",
    not(feature = "tx-lend-only")
))]
#[test]
fn a_compressing_link_ends_with_the_batch_of_its_close() {
    use wz_session_core::inbound::{parse_inbound, InboundFrame};
    each_seed(|seed| {
        for compresses in [false, true] {
            let offers: fn() -> crate::tests::Stated = match compresses {
                true => compressing,
                false => client_config,
            };
            let sim = Sim::new(seed);
            let (listener, endpoint) = listener(&sim, offers());
            let at: std::net::SocketAddr = endpoint
                .strip_prefix("tcp/")
                .and_then(|at| at.parse().ok())
                .expect("the listener's address");
            sim.tap_streams_at(at);
            let client = dialler(&sim, &listener, &endpoint, offers());
            drop(client);
            sim.turns_until("the listener to hear of the end", || {
                listener.faces_up() == 0
            });
            let towards = sim.tapped().towards;
            let mut units = units(&towards).expect("each unit is behind its length");
            let last = units.pop().expect("the client wrote");
            let batch = match compresses {
                true => decompress_batch(last, usize::from(u16::MAX)).expect("its last batch"),
                false => last.to_vec(),
            };
            assert!(
                matches!(parse_inbound(&batch), Ok(InboundFrame::Close { .. })),
                "compresses {compresses}: the last unit is {batch:02x?}"
            );
        }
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

/// A close of a session whose links compress sends its peer every put it accepted: the peer reads
/// nothing until the close has waited for a while, and then hears each put once and in order, and
/// the Close behind them, whether each put left in a batch of its own or the program's window
/// gathered them. The CONTROLs are the put the full link had no room for, and what the peer heard
/// before the close. Turned red by a close that gives up on a stream that takes nothing before its
/// linger (`StreamFlow::close_turn_by` in `wz-runtime-coop`).
#[cfg(all(
    feature = "listen",
    feature = "connectivity",
    feature = "push",
    feature = "query",
    feature = "queryable",
    not(feature = "tx-lend-only")
))]
#[test]
fn a_close_sends_every_put_a_compressing_link_took() {
    use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
    use std::sync::Arc;

    use wz_capi_port::{SessionDrive, SubscriberSink, WireKey};
    use wz_runtime_coop::ClockSource;
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::qos::CongestionControl;
    use wz_session_core::session_init_params::TxQueueConf;
    use wz_session_core::sink::SampleRef;
    use wz_session_core::WhatAmI;

    const KEY: &str = "demo/close/compressed";
    const MOST: u32 = 4_096;
    const READS_AGAIN_US: u64 = 3_000_000;

    let scene = |seed, windowed: bool| {
        let sim = Sim::new(seed);
        let listener = sim.open_ip(
            compressing()
                .with(|config| crate::CoopConfig {
                    whatami: WhatAmI::Peer,
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: super::config_zid(0xa1),
                    ..asks
                })
                .listen(vec![format!("tcp/{}:0", super::sim::SESSION_HOST)]),
        );
        // How many puts the peer heard, and how many of them out of turn.
        let (heard, astray) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicUsize::new(0)));
        let (count, strays) = (Arc::clone(&heard), Arc::clone(&astray));
        listener
            .declare_entity_on_wire(
                KEY,
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        let turn = count.fetch_add(1, Ordering::SeqCst);
                        if sample.payload[..4] != turn.to_le_bytes() {
                            strays.fetch_add(1, Ordering::SeqCst);
                        }
                    }),
                ),
            )
            .expect("the listener declares");
        let turned = sim.beside(&listener);
        let endpoint = super::listened(&listener).pop().expect("one port is bound");
        let client = sim.open_ip_on(
            std::net::IpAddr::V4(std::net::Ipv4Addr::new(10, 0, 0, 3)),
            compressing()
                .with(|config| crate::CoopConfig {
                    tx_queue: TxQueueConf {
                        wait_before_close_us: 50_000,
                        expiry_keeps_session: true,
                        ..config.tx_queue
                    },
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: super::config_zid(0xc1),
                    ..asks
                })
                .dial(vec![endpoint]),
        );
        sim.turns_until("the listener to take the client", || {
            listener.faces_up() == 1 && client.faces_up() == 1
        });
        sim.turns_to_rest();
        // From here on the peer reads nothing.
        drop(turned);
        sim.bound_streams(2_000);
        let blocking = PublishOptions::put()
            .with_locality(Locality::Remote)
            .with_congestion_control(CongestionControl::Block);
        if windowed {
            assert_eq!(client.batch_all(wz_capi_port::BatchStep::Start), 1);
        }
        let mut took = 0;
        while took < MOST {
            let mut value = compressible();
            value[..4].copy_from_slice(&took.to_le_bytes());
            if client
                .publish_on_wire_all(KEY, &WireKey::literal(), &value, &blocking)
                .is_err()
            {
                break;
            }
            took += 1;
        }
        assert!(
            (2..MOST).contains(&took),
            "CONTROL seed {seed:#x}: {took} taken by a link that is full"
        );
        assert_eq!(
            heard.load(Ordering::SeqCst),
            0,
            "CONTROL seed {seed:#x}: the peer reads nothing"
        );
        let clock = sim.clock();
        let reads_at_us = clock.now_us() + READS_AGAIN_US;
        let peer = listener.clone();
        let reads = sim.beside_each_turn(move || {
            if clock.now_us() >= reads_at_us {
                let _ = SessionDrive::step_once(&*peer, 0);
            }
        });
        SessionDrive::close(&*client);
        drop(reads);
        let _turned = sim.beside(&listener);
        sim.turns_to_rest();
        assert_eq!(
            (
                heard.load(Ordering::SeqCst),
                astray.load(Ordering::SeqCst),
                listener.faces_up()
            ),
            (took, 0, 0),
            "seed {seed:#x}, windowed {windowed}: every put taken, in order, and the Close"
        );
    };
    each_seed(|seed| scene(seed, false));
    each_seed(|seed| scene(seed, true));
}
