// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The transport messages of the handshake as this crate writes and reads them
//! (`handshake_encode`, `inbound`), held to the documents that state each whole
//! message (`sources/codecs/transport_{init,open,close,keep_alive}.scxml`).
//!
//! Two directions, for every message:
//!
//! - what an encoder here writes, the document's view reads whole and writes
//!   back byte for byte, and it reads the same header flags, body and chain
//!   the decoder here reads out of the same bytes;
//! - a frame laid out as upstream lays it out (`commons/zenoh-codec/src/transport/init.rs`
//!   @ `impl<W> WCodec<&InitSyn, &mut W> for Zenoh080`, and the `open.rs`,
//!   `close.rs` and `keepalive.rs` beside it) is what an encoder here writes
//!   for the same values, and the decoder here and the view read it alike.
//!
//! Both readers read a chain to the entry whose `Z` flag is clear, whatever its
//! length; the last test holds that.
//!
//! The transport OAM, which no node here writes, is held in the second
//! direction alone (`transport_oam.scxml`, `commons/zenoh-codec/src/transport/oam.rs`
//! @ `impl<W> WCodec<&Oam, &mut W> for Zenoh080`), with the one refusal the
//! document leaves to its reader: the reserved body encoding.

use alloc::vec;
use alloc::vec::Vec;

use sce_forge_runtime::codec::{CodecError, SceCursor};
use wz_codecs::transport_close::TransportCloseView;
use wz_codecs::transport_init::TransportInitView;
use wz_codecs::transport_keep_alive::TransportKeepAliveView;
use wz_codecs::transport_oam::{TransportOamView, TransportOamViewVariant};
use wz_codecs::transport_open::TransportOpenView;
use wz_codecs::whatami::WhatAmI;
use wz_codecs::wire_const;

use crate::ext_chain::ChainHeaders;
use crate::handshake_encode::{
    encode_close, encode_init, encode_keep_alive, encode_open, HANDSHAKE_CHAIN_MAX,
    STAGED_CHAIN_MAX,
};
use crate::inbound::{parse_inbound, InboundFrame};
use crate::parse_error::InboundParseError;
use crate::session_init_params::{cookie_bytes, SessionInitParams};
use crate::transport_profile::{ExtEntryOwned, ExtEntryOwnedVariant};

/// The InitAck of `wz-codecs`' `transport_messages` test: a router with zid
/// `AA BB`, resolution byte `0x0A`, batch size 2048, cookie `01 02 03`, and the
/// QoS unit and the patch level 1 in its chain.
const UPSTREAM_INIT_ACK: [u8; 15] = [
    0xE1, 0x09, 0x10, 0xAA, 0xBB, 0x0A, 0x00, 0x08, 0x03, 0x01, 0x02, 0x03, 0x81, 0x27, 0x01,
];

/// The OpenSyn of the same test: lease 10 s, initial SN 0x1234, cookie `C0 FF EE`.
const UPSTREAM_OPEN_SYN: [u8; 8] = [0x42, 0x0A, 0xB4, 0x24, 0x03, 0xC0, 0xFF, 0xEE];

/// The OpenAck of the same test: lease 1500 ms, initial SN 0, the patch level 1.
const UPSTREAM_OPEN_ACK: [u8; 6] = [0xA2, 0xDC, 0x0B, 0x00, 0x27, 0x01];

/// A link-only Close with reason 0 and an entry of id 0x9 no Close declares.
const UPSTREAM_CLOSE_WITH_EXT: [u8; 6] = [0x83, 0x00, 0x49, 0x02, 0xDE, 0xAD];

/// A KeepAlive with one unit entry of id 0x5 and the mandatory bit set.
const UPSTREAM_KEEP_ALIVE_WITH_EXT: [u8; 2] = [0x84, 0x15];

/// Transport OAMs: id 42 with no body; id 2 with the z64 body 9 and the QoS
/// extension (a mandatory z64 of id 1, value 7) between the id and the body;
/// the two-byte id 129 with the ZBuf body `DE AD BE`.
const UPSTREAM_OAMS: [&[u8]; 3] = [
    &[0x00, 0x2A],
    &[0xA0, 0x02, 0x31, 0x07, 0x09],
    &[0x40, 0x81, 0x01, 0x03, 0xDE, 0xAD, 0xBE],
];

fn init_params(whatami: WhatAmI, zid: &[u8], lease_ms: u64) -> SessionInitParams {
    SessionInitParams {
        whatami,
        zid: crate::session_zid::SessionZid::new(zid).expect("a 1 to 16 byte zid, not all zero"),
        // 0x0A on the wire: `seq_num_res | req_id_res << 2`.
        seq_num_res: crate::policy::SnResolution::Bits32,
        req_id_res: 2,
        batch_size: 2048,
        lease_ms,
        keep_alive: crate::session_init_params::KeepAliveConf::default(),
        initial_sn: 0x1234,
        cookie: cookie_bytes([0x01, 0x02, 0x03]),
        tx_queue: crate::session_init_params::TxQueueConf::of_snapshot(
            &crate::policy::SessionPolicy::defaults(),
            &crate::limits::SessionLimits::BUILD,
        ),
        link_rx: crate::session_init_params::LinkRxConf::default(),
        cookie_signing_key: crate::signing_key::SigningKey::new(vec![0xAB; 32])
            .expect("32-byte test key")
            .into(),
        policy: crate::policy::SessionPolicy::defaults(),
        limits: crate::limits::SessionLimits::BUILD,
        region: None,
        key_gate: crate::session_init_params::OutboundKeyGate::Canon,
    }
}

fn unit(header: u8) -> ExtEntryOwned {
    ExtEntryOwned {
        header,
        body: ExtEntryOwnedVariant::CodecZenohExtUnit(wz_codecs::ext_unit::ExtUnit {}),
    }
}

/// The chains every encoder is driven with, by boundary value on the longest a
/// session of this build stages (`STAGED_CHAIN_MAX`): none, one entry, one under
/// the longest, the longest, and one past it. Each is a prefix of the patch level
/// (a z64) followed by units of ascending id, so every chain of two or more
/// entries carries both encodings, sets the continuation flag on all but its last
/// entry, and names no id twice up to the longest, which the decoder of a build
/// that keeps one entry per extension it reads takes whole.
fn chains() -> [Vec<ExtEntryOwned>; 5] {
    let past: Vec<ExtEntryOwned> = core::iter::once(crate::extpatch::encode_patch_ext_at(1))
        .chain((0x01..=0x06u8).cycle().map(unit))
        .take(STAGED_CHAIN_MAX + 1)
        .collect();
    [
        0,
        1,
        STAGED_CHAIN_MAX - 1,
        STAGED_CHAIN_MAX,
        STAGED_CHAIN_MAX + 1,
    ]
    .map(|len| past[..len].to_vec())
}

/// Whether the build writes a chain of `len` entries, as the encoders state it
/// (`HANDSHAKE_CHAIN_MAX`): past it each refuses the chain with
/// `CapacityExceeded`, and there is no frame to read.
fn admitted(len: usize) -> bool {
    HANDSHAKE_CHAIN_MAX.is_none_or(|max| len <= max)
}

/// The headers of the entries a view's chain yields, none when its header's Z
/// flag is clear.
macro_rules! view_chain_headers {
    ($view:expr) => {
        $view
            .extensions
            .as_option()
            .map(|list| list.inner().iter())
            .into_iter()
            .flatten()
            .map(|entry| entry.header)
            .collect::<Vec<u8>>()
    };
}

/// Decodes `frame` with `$decode`, asserts every byte was consumed, and
/// returns the value.
macro_rules! read_whole {
    ($decode:expr, $frame:expr) => {{
        let frame: &[u8] = $frame;
        let mut cursor = SceCursor::new(frame);
        let value = $decode(&mut cursor).expect("the document reads the frame");
        assert_eq!(cursor.remaining(), 0, "the document read the frame whole");
        value
    }};
}

/// The decoder here read the chain of a message of `mid` as the view did: every
/// entry's header where the decoder keeps the whole chain, and the admission
/// rule's verdict in every build, which on `session-slot` is all the decoder
/// keeps of an entry it does not read.
fn assert_chain_read_alike<C: ChainHeaders + ?Sized>(mid: u8, chain: &C, view_headers: &[u8]) {
    use crate::ext_admit::{judge_ext_chain, ExtCarrier};
    assert_eq!(
        judge_ext_chain(
            crate::ext_admit::ChainRules::BUILD,
            ExtCarrier::Transport(mid),
            chain.chain_headers()
        ),
        judge_ext_chain(
            crate::ext_admit::ChainRules::BUILD,
            ExtCarrier::Transport(mid),
            view_headers.iter().copied()
        ),
        "the two readers judge the chain alike"
    );
    #[cfg(not(feature = "session-slot"))]
    assert_eq!(chain.chain_headers().collect::<Vec<u8>>(), view_headers);
}

/// The decoder here and the view of `transport_init` read `wire` alike, and
/// the view writes it back unchanged.
fn assert_init_read_alike(wire: &[u8]) {
    let view = read_whole!(TransportInitView::decode, wire);
    assert_eq!(view.encode_to_vec(), wire, "the view writes the frame back");
    match parse_inbound(wire) {
        Ok(InboundFrame::Init {
            is_ack,
            has_ext,
            body,
            extensions,
        }) => {
            assert_eq!(is_ack, view.header & wire_const::FLAG_T_INIT_A != 0);
            assert_eq!(has_ext, view.extensions.is_some());
            assert_eq!(body.encode_to_vec(), view.body.encode_to_vec());
            assert_chain_read_alike(
                wire_const::T_MID_INIT,
                &extensions,
                &view_chain_headers!(view),
            );
        }
        Ok(_) => panic!("the decoder here read another message"),
        Err(refused) => panic!("the decoder here refused the frame: {refused:?}"),
    }
}

/// [`assert_init_read_alike`] for `transport_open`. The decoder here hands the
/// lease over in milliseconds, so the view's wire value is projected the same
/// way before the two are compared.
fn assert_open_read_alike(wire: &[u8]) {
    let view = read_whole!(TransportOpenView::decode, wire);
    assert_eq!(view.encode_to_vec(), wire, "the view writes the frame back");
    match parse_inbound(wire) {
        Ok(InboundFrame::Open {
            is_ack,
            has_ext,
            body,
            extensions,
        }) => {
            assert_eq!(is_ack, view.header & wire_const::FLAG_T_OPEN_A != 0);
            assert_eq!(has_ext, view.extensions.is_some());
            assert_eq!(
                body.lease,
                crate::lease::lease_from_wire(
                    view.header & wire_const::FLAG_T_OPEN_T != 0,
                    view.body.lease
                )
            );
            assert_eq!(body.initial_sn, view.body.initial_sn);
            assert_eq!(
                body.cookie
                    .as_option()
                    .map(|c| c.as_bytes().into_inner().as_slice()),
                view.body
                    .cookie
                    .as_option()
                    .map(|c| c.as_bytes().into_inner().as_slice())
            );
            assert_chain_read_alike(
                wire_const::T_MID_OPEN,
                &extensions,
                &view_chain_headers!(view),
            );
        }
        Ok(_) => panic!("the decoder here read another message"),
        Err(refused) => panic!("the decoder here refused the frame: {refused:?}"),
    }
}

/// [`assert_init_read_alike`] for `transport_close`.
fn assert_close_read_alike(wire: &[u8]) {
    let view = read_whole!(TransportCloseView::decode, wire);
    assert_eq!(view.encode_to_vec(), wire, "the view writes the frame back");
    match parse_inbound(wire) {
        Ok(InboundFrame::Close {
            reason,
            session,
            has_ext,
            extensions,
        }) => {
            assert_eq!(reason, view.body.reason);
            assert_eq!(session, view.header & wire_const::FLAG_T_CLOSE_S != 0);
            assert_eq!(has_ext, view.extensions.is_some());
            assert_chain_read_alike(
                wire_const::T_MID_CLOSE,
                &extensions,
                &view_chain_headers!(view),
            );
        }
        Ok(_) => panic!("the decoder here read another message"),
        Err(refused) => panic!("the decoder here refused the frame: {refused:?}"),
    }
}

/// [`assert_init_read_alike`] for `transport_keep_alive`.
fn assert_keep_alive_read_alike(wire: &[u8]) {
    let view = read_whole!(TransportKeepAliveView::decode, wire);
    assert_eq!(view.encode_to_vec(), wire, "the view writes the frame back");
    match parse_inbound(wire) {
        Ok(InboundFrame::KeepAlive {
            has_ext,
            extensions,
        }) => {
            assert_eq!(has_ext, view.extensions.is_some());
            assert_chain_read_alike(
                wire_const::T_MID_KEEP_ALIVE,
                &extensions,
                &view_chain_headers!(view),
            );
        }
        Ok(_) => panic!("the decoder here read another message"),
        Err(refused) => panic!("the decoder here refused the frame: {refused:?}"),
    }
}

/// [`assert_init_read_alike`] for `transport_oam`: the id the decoder here
/// projects onto upstream's 16 bits, the encoding, the body by that encoding,
/// and the chain read between the id and the body.
fn assert_oam_read_alike(wire: &[u8]) {
    let view = read_whole!(TransportOamView::decode, wire);
    assert_eq!(view.encode_to_vec(), wire, "the view writes the frame back");
    let (view_value, view_body) = match &view.body {
        TransportOamViewVariant::CodecZenohExtUnit(_) => (0, Vec::new()),
        TransportOamViewVariant::CodecZenohExtZint(body) => (body.value, Vec::new()),
        TransportOamViewVariant::CodecZenohExtZbuf(body) => (0, body.value.into_inner().to_vec()),
        TransportOamViewVariant::Default { .. } => panic!("the reserved encoding is refused"),
    };
    match parse_inbound(wire) {
        Ok(InboundFrame::Oam {
            id,
            encoding,
            value,
            body,
            has_ext,
            extensions,
        }) => {
            assert_eq!(id, wire_const::oam_id_from_wire(view.id));
            assert_eq!(encoding, view.enc());
            assert_eq!((value, body), (view_value, view_body));
            assert_eq!(has_ext, view.extensions.is_some());
            assert_eq!(
                extensions.iter().map(|e| e.header).collect::<Vec<u8>>(),
                view_chain_headers!(view)
            );
        }
        Ok(_) => panic!("the decoder here read another message"),
        Err(refused) => panic!("the decoder here refused the frame: {refused:?}"),
    }
}

#[test]
fn every_upstream_oam_is_read_alike_here_and_by_the_document() {
    for wire in UPSTREAM_OAMS {
        assert_oam_read_alike(wire);
    }
}

/// The reserved body encoding reaches the document's default arm, which reads
/// no body, and is refused here as upstream refuses it
/// (`commons/zenoh-codec/src/transport/oam.rs` @ `_ => return Err(DidntRead),`).
#[test]
fn an_oam_of_the_reserved_encoding_is_refused_here_and_read_by_the_view() {
    let wire = [0x60, 0x01];
    let view = read_whole!(TransportOamView::decode, &wire);
    assert_eq!(view.enc(), 3);
    assert!(matches!(view.body, TransportOamViewVariant::Default { .. }));
    assert!(matches!(
        parse_inbound(&wire),
        Err(InboundParseError::ReservedEncoding)
    ));
}

/// An OAM cut inside its id, its chain or its body is refused by both readers.
#[test]
fn an_oam_cut_short_is_refused_by_both_readers() {
    for wire in UPSTREAM_OAMS {
        for cut in 1..wire.len() {
            let short = &wire[..cut];
            assert!(
                TransportOamView::decode(&mut SceCursor::new(short)).is_err(),
                "the view refuses {cut} of {} bytes",
                wire.len()
            );
            assert!(
                parse_inbound(short).is_err(),
                "the decoder here refuses {cut} of {} bytes",
                wire.len()
            );
        }
    }
}

#[test]
fn every_init_written_here_is_the_init_the_document_reads() {
    for whatami in [WhatAmI::Router, WhatAmI::Peer, WhatAmI::Client] {
        for zid in [&[0x01][..], &[0xAA, 0xBB][..], &[0x5C; 16][..]] {
            let params = init_params(whatami, zid, 10_000);
            for chain in chains() {
                for is_ack in [false, true] {
                    for cookie in [None, Some(&[0x77u8; 9][..])] {
                        let written = encode_init(&params, is_ack, &chain, cookie);
                        if !admitted(chain.len()) {
                            assert_eq!(written, Err(CodecError::CapacityExceeded));
                            continue;
                        }
                        assert_init_read_alike(&written.expect("encodes"));
                    }
                }
            }
        }
    }
}

/// Upstream's frame carries two entries, the QoS offer and the patch level: a
/// build whose session stages the patch level alone (no QoS) and bounds the
/// chain (`HANDSHAKE_CHAIN_MAX`) refuses to write it, and reads it as every
/// build does.
#[test]
fn the_init_written_here_for_upstreams_values_is_upstreams_frame() {
    let params = init_params(WhatAmI::Router, &[0xAA, 0xBB], 10_000);
    let chain = [unit(0x01), crate::extpatch::encode_patch_ext_at(1)];
    let written = encode_init(&params, true, &chain, None);
    if admitted(chain.len()) {
        assert_eq!(written.expect("encodes"), UPSTREAM_INIT_ACK);
    } else {
        assert_eq!(written, Err(CodecError::CapacityExceeded));
    }
    assert_init_read_alike(&UPSTREAM_INIT_ACK);
}

#[test]
fn every_open_written_here_is_the_open_the_document_reads() {
    // A whole-second lease rides the wire in seconds with T set; another in
    // milliseconds with T clear.
    for lease_ms in [10_000, 1_500] {
        let params = init_params(WhatAmI::Peer, &[0x01, 0x02], lease_ms);
        for chain in chains() {
            for is_ack in [false, true] {
                for cookie in [None, Some(&[0x77u8; 9][..])] {
                    let written = encode_open(&params, is_ack, cookie, &chain);
                    if !admitted(chain.len()) {
                        assert_eq!(written, Err(CodecError::CapacityExceeded));
                        continue;
                    }
                    assert_open_read_alike(&written.expect("encodes"));
                }
            }
        }
    }
}

#[test]
fn the_opens_written_here_for_upstreams_values_are_upstreams_frames() {
    let syn = encode_open(
        &init_params(WhatAmI::Peer, &[0x01], 10_000),
        false,
        Some(&[0xC0, 0xFF, 0xEE][..]),
        &[],
    )
    .expect("encodes");
    assert_eq!(syn, UPSTREAM_OPEN_SYN);
    assert_open_read_alike(&UPSTREAM_OPEN_SYN);

    let mut ack_params = init_params(WhatAmI::Peer, &[0x01], 1_500);
    ack_params.initial_sn = 0;
    let ack = encode_open(
        &ack_params,
        true,
        None,
        &[crate::extpatch::encode_patch_ext_at(1)],
    )
    .expect("encodes");
    assert_eq!(ack, UPSTREAM_OPEN_ACK);
    assert_open_read_alike(&UPSTREAM_OPEN_ACK);
}

#[test]
fn every_close_written_here_is_the_close_the_document_reads() {
    for reason in [0x00, 0x05, 0x07, 0xFF] {
        for session in [false, true] {
            let wire = encode_close(reason, session);
            assert_eq!(
                wire,
                [wire_const::T_MID_CLOSE | (u8::from(session) << 5), reason]
            );
            assert_close_read_alike(&wire);
        }
    }
    assert_close_read_alike(&UPSTREAM_CLOSE_WITH_EXT);
}

#[test]
fn the_multicast_close_written_into_a_slice_is_the_close_the_document_reads() {
    let mut slot = [0u8; 4];
    let used = crate::handshake_encode::encode_multicast_close_into_slice(&mut slot)
        .expect("two bytes fit");
    assert_eq!(
        &slot[..used],
        crate::handshake_encode::encode_multicast_close()
    );
    assert_close_read_alike(&slot[..used]);
}

/// A Close written into a slice is the heap form's two bytes for every reason and scope, and a
/// slice short of them is refused. Turned red by a slice form that drops the S flag, or writes
/// past a slice too short.
#[test]
fn a_close_written_into_a_slice_is_the_close_written_on_the_heap() {
    for reason in [0x00, 0x05, 0xFF] {
        for session in [false, true] {
            let mut slot = [0u8; 4];
            let used = crate::handshake_encode::encode_close_into_slice(&mut slot, reason, session)
                .expect("two bytes fit");
            assert_eq!(&slot[..used], encode_close(reason, session));
            assert_close_read_alike(&slot[..used]);
        }
    }
    let mut short = [0u8; 1];
    assert!(crate::handshake_encode::encode_close_into_slice(&mut short, 0x05, true).is_err());
}

#[test]
fn the_keep_alive_written_here_is_the_keep_alive_the_document_reads() {
    assert_keep_alive_read_alike(&encode_keep_alive());
    assert_keep_alive_read_alike(&UPSTREAM_KEEP_ALIVE_WITH_EXT);
}

/// A frame cut inside its body or its chain is refused by both readers: an
/// InitAck with the longest chain a session of this build stages.
#[test]
fn a_frame_cut_short_is_refused_by_both_readers() {
    let [.., longest, _] = chains();
    let init = encode_init(
        &init_params(WhatAmI::Peer, &[0x01, 0x02], 10_000),
        true,
        &longest,
        None,
    )
    .expect("encodes");
    for cut in 1..init.len() {
        let short = &init[..cut];
        assert!(
            TransportInitView::decode(&mut SceCursor::new(short)).is_err(),
            "the view refuses {cut} of {} bytes",
            init.len()
        );
        assert!(
            parse_inbound(short).is_err(),
            "the decoder here refuses {cut} of {} bytes",
            init.len()
        );
    }
}

/// A terminated chain is read to its end by the decoder here and by the view,
/// whatever its length, as zenoh reads it
/// (`commons/zenoh-codec/src/transport/keepalive.rs` @
/// `extension::skip_all(reader, "Unknown KeepAlive ext")?;`, a loop with no
/// count in `commons/zenoh-codec/src/common/extension.rs` @ `while has_ext {`);
/// an unterminated one is refused by both.
#[test]
fn a_chain_of_any_length_is_read_here_as_the_view_reads_it() {
    // Entries of id 0xC, which no build reads, so a build that keeps only the
    // entries it reads holds none of them; `last` is the final entry's header.
    let keep_alive_with = |entries: usize, last: u8| {
        let mut wire = vec![wire_const::T_MID_KEEP_ALIVE | 0x80];
        wire.resize(entries, 0x8C);
        wire.push(last);
        wire
    };

    for entries in [1, 8, 9, 40] {
        let wire = keep_alive_with(entries, 0x0C);
        assert_keep_alive_read_alike(&wire);
        let view = read_whole!(TransportKeepAliveView::decode, &wire);
        assert_eq!(view_chain_headers!(view).len(), entries);
    }

    let unterminated = keep_alive_with(9, 0x8C);
    assert!(TransportKeepAliveView::decode(&mut SceCursor::new(&unterminated)).is_err());
    assert!(parse_inbound(&unterminated).is_err());
}

/// An entry the admission rule refuses is found wherever it lies in a chain,
/// however many entries no build reads come before it: a KeepAlive declares no
/// mandatory extension, so a mandatory entry ninth in its chain refuses it on
/// every build, the one that keeps only what it reads included.
#[test]
fn a_refused_entry_past_eight_others_is_judged() {
    use crate::ext_admit::ExtAdmission;
    // Eight entries of id 0xC, then the same id with the mandatory bit set.
    let mut wire = vec![wire_const::T_MID_KEEP_ALIVE | 0x80];
    wire.resize(9, 0x8C);
    wire.push(0x1C);
    assert_keep_alive_read_alike(&wire);
    let frame = parse_inbound(&wire).expect("the chain is read");
    assert_eq!(
        frame.ext_admission(crate::ext_admit::ChainRules::BUILD),
        ExtAdmission::UnknownMandatory { eid: 0x1C }
    );

    // CONTROL: without the mandatory bit the same chain is admissible.
    *wire.last_mut().expect("a chain") = 0x0C;
    let frame = parse_inbound(&wire).expect("the chain is read");
    assert_eq!(
        frame.ext_admission(crate::ext_admit::ChainRules::BUILD),
        ExtAdmission::Admissible
    );
}

/// A chain that carries the patch level, or the remote bound, twice (two entries
/// of id 0x7) is read by its last entry, as upstream's decoders read it: each arm
/// assigns the entry it meets (`commons/zenoh-codec/src/transport/init.rs` @
/// `ext_patch = p;`, `commons/zenoh-codec/src/transport/open.rs` @
/// `ext_remote_bound = Some(q);`), and neither refuses the repetition. Every
/// build reads it so, the one that keeps the whole chain and the one that keeps
/// one entry per identity. A last bound that is invalid refuses, as upstream's
/// receive arm refuses the one value its decoder left.
#[test]
fn a_repeated_patch_level_or_remote_bound_is_read_by_its_last_entry() {
    #[cfg(feature = "codec-init-body")]
    {
        let patch = crate::extpatch::encode_patch_ext_at(1).header;
        for (first, last) in [(1u8, 2u8), (2, 1)] {
            // The InitAck above, its chain two patch levels.
            let mut wire = UPSTREAM_INIT_ACK[..12].to_vec();
            wire.extend_from_slice(&[patch | wire_const::FLAG_T_Z, first, patch, last]);
            assert_init_read_alike(&wire);
            let Ok(InboundFrame::Init { extensions, .. }) = parse_inbound(&wire) else {
                panic!("the decoder here reads an InitAck with two patch levels");
            };
            assert_eq!(crate::extpatch::peer_patch(&extensions), last);
        }
    }
    #[cfg(feature = "codec-open-body")]
    {
        use crate::extbound::{Bound, InvalidBound, REMOTE_BOUND_EXT_HEADER as BOUND};
        for (first, last, read) in [
            (2u8, 1u8, Ok(Some(Bound::South))),
            (1, 2, Err(InvalidBound(2))),
        ] {
            // The OpenAck above, its chain two remote bounds.
            let mut wire = UPSTREAM_OPEN_ACK[..4].to_vec();
            wire.extend_from_slice(&[BOUND | wire_const::FLAG_T_Z, first, BOUND, last]);
            assert_open_read_alike(&wire);
            let Ok(InboundFrame::Open { extensions, .. }) = parse_inbound(&wire) else {
                panic!("the decoder here reads an OpenAck with two remote bounds");
            };
            assert_eq!(crate::extbound::peer_remote_bound(&extensions), read);
        }
    }
}

/// A build that keeps only the entries of the extensions it reads holds one place
/// per identity its keeper keeps (`RECEIVED_EXT_KINDS`): a chain of every such
/// identity once fills its places exactly, and the same chain twice over holds
/// the same identities, each by the entry of the second copy, and is refused for
/// nothing. The identities are the keeper's own (`reads_received_ext`), read
/// over every identity a header can carry.
#[cfg(all(feature = "session-slot", feature = "codec-keep-alive"))]
#[test]
fn a_slot_build_holds_the_last_entry_of_each_identity_it_reads_in_one_place() {
    use crate::ext_chain::{reads_received_ext, RECEIVED_EXT_KINDS};
    use crate::ext_header::{ext_eid, EXT_ENC_MASK, EXT_ENC_UNIT, EXT_ENC_Z64, EXT_FLAG_Z};
    use crate::ext_view::ExtEntryView;

    let kept: Vec<u8> = (0..EXT_FLAG_Z)
        .filter(|&identity| reads_received_ext(identity))
        .collect();
    assert_eq!(kept.len(), RECEIVED_EXT_KINDS);

    // One entry of `identity`, whose body says `copy` where its encoding has one.
    let entry = |identity: u8, copy: u8| -> Vec<u8> {
        match identity & EXT_ENC_MASK {
            EXT_ENC_UNIT => vec![identity],
            EXT_ENC_Z64 => vec![identity, copy],
            _ => vec![identity, 0x01, copy],
        }
    };
    for copies in [&[1u8][..], &[1, 2][..]] {
        let entries: Vec<Vec<u8>> = copies
            .iter()
            .flat_map(|&copy| kept.iter().map(move |&identity| entry(identity, copy)))
            .collect();
        let mut wire = vec![wire_const::T_MID_KEEP_ALIVE | wire_const::FLAG_T_Z];
        let last = entries.len() - 1;
        for (at, mut bytes) in entries.into_iter().enumerate() {
            if at < last {
                bytes[0] |= EXT_FLAG_Z;
            }
            wire.extend(bytes);
        }
        assert_keep_alive_read_alike(&wire);
        let Ok(InboundFrame::KeepAlive { extensions, .. }) = parse_inbound(&wire) else {
            panic!("the decoder here reads the chain");
        };
        let held: Vec<u8> = extensions.iter().map(|held| ext_eid(held.header)).collect();
        assert_eq!(
            held, kept,
            "one place per identity, in the order of its last entry"
        );
        let copy = *copies.last().expect("a copy");
        for held in extensions.iter() {
            match held.header & EXT_ENC_MASK {
                EXT_ENC_UNIT => {}
                EXT_ENC_Z64 => assert_eq!(held.zint(), Some(u64::from(copy))),
                _ => assert_eq!(held.plain_zbuf(), Some(&[copy][..])),
            }
        }
    }
}
