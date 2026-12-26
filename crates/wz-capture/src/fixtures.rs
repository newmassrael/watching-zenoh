// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R2517 (open-debt item 713) — THE captures a consumer of this crate can be
//! graded against, as ONE definition.
//!
//! # Why this module exists
//!
//! Item 713 is about a keyexpr id declared on one link of a session and
//! referenced on the other. Every plane in this crate now resolves that
//! correctly, and each is graded by a fixture built inside its own `#[cfg(test)]`
//! module. `wz-analyze` renders the same dissections through two listings of its
//! own, and NOTHING grades those: measured, its 66 lib tests build no capture at
//! all and its 70 binary tests drive captures heavily while never once naming a
//! second link. That is the trap in its most convincing dress — not "nobody
//! tested it" but "everybody tested it on the shape that cannot fail".
//!
//! A guard there needs this crate's capture, and a `#[cfg(test)]` fixture cannot
//! cross a crate boundary. So the capture is defined HERE, once, and both sides
//! use it.
//!
//! # What is duplicated, and what deliberately is not
//!
//! The packet plumbing below — the IPv4 checksum, the UDP frame, the INIT wire —
//! is a second spelling of helpers that live in this crate's test modules. That
//! is accepted, and the alternative was weighed: widening those modules to
//! `#[cfg(any(test, feature = "fixtures"))]` drags their TESTS into ordinary
//! builds along with the `cfg(test)`-only scaffolding they lean on, which is a
//! larger and more fragile change than re-spelling fifty lines of byte layout.
//!
//! What is NOT duplicated is the thing that matters: the CAPTURE. Which links
//! exist, which one carries the declaration, and which packet order they go out
//! in are stated once, here. Two definitions of that is how two fixtures come to
//! disagree about which link is walked first, and then one of them quietly stops
//! testing what its name says.

use alloc::string::String;
use alloc::vec::Vec;

use wz_codecs::lent::{Wireexpr, WireexprLocal, WireexprVariant};

/// The low endpoint of every link these fixtures build.
const LOW: [u8; 4] = [10, 0, 0, 1];
/// The high endpoint — the peer that answers each handshake.
const HIGH: [u8; 4] = [10, 0, 0, 2];
/// The zid the dialling side names itself with.
const ZID_A: &[u8] = &[0xA1, 0xA1, 0xA1, 0xA1];
/// The zid the answering side names itself with.
const ZID_B: &[u8] = &[0xB2, 0xB2, 0xB2, 0xB2];

/// The keyexpr id these fixtures declare on one link and reference on the other.
pub const ALIAS_ID: wz_session_core::wire_id::ExprId = 7;

/// The literal `ALIAS_ID` is bound to. A guard asserts a document names THIS.
pub const ALIAS_LITERAL: &str = "demo/temp";

/// One's-complement sum, for the IPv4 header checksum below.
fn ones_complement(parts: &[&[u8]]) -> u16 {
    let mut sum: u32 = 0;
    for part in parts {
        let (pairs, rest) = part.as_chunks::<2>();
        for pair in pairs {
            sum += u32::from(u16::from_be_bytes(*pair));
        }
        if let [last] = rest {
            sum += u32::from(u16::from_be_bytes([*last, 0]));
        }
    }
    while sum >> 16 != 0 {
        sum = (sum & 0xFFFF) + (sum >> 16);
    }
    !(sum as u16)
}

/// A UDP-over-IPv4-over-Ethernet frame carrying `payload`.
///
/// The IPv4 header checksum is real; the UDP one stays zero, which over IPv4 is
/// the sender declining to compute it (RFC 768) rather than a broken frame.
fn udp_packet(src: [u8; 4], sport: u16, dst: [u8; 4], dport: u16, payload: &[u8]) -> Vec<u8> {
    let mut udp = Vec::new();
    udp.extend_from_slice(&sport.to_be_bytes());
    udp.extend_from_slice(&dport.to_be_bytes());
    udp.extend_from_slice(&((8 + payload.len()) as u16).to_be_bytes());
    udp.extend_from_slice(&0u16.to_be_bytes());
    udp.extend_from_slice(payload);

    let mut ip = alloc::vec![0x45u8, 0];
    ip.extend_from_slice(&((20 + udp.len()) as u16).to_be_bytes());
    ip.extend_from_slice(&[0, 0, 0, 0, 64, 17, 0, 0]);
    ip.extend_from_slice(&src);
    ip.extend_from_slice(&dst);
    let checksum = ones_complement(&[&ip]);
    ip[10..12].copy_from_slice(&checksum.to_be_bytes());
    ip.extend_from_slice(&udp);

    let mut eth = alloc::vec![0u8; 12];
    eth.extend_from_slice(&[0x08, 0x00]);
    eth.extend_from_slice(&ip);
    while eth.len() < 60 {
        eth.push(0);
    }
    eth
}

/// A transport INIT naming `zid` — one half of a handshake.
fn init_wire(zid: &[u8]) -> Vec<u8> {
    let mut wire = alloc::vec![
        wz_session_core::wire_const::T_MID_INIT,
        0x09,
        (((zid.len() as u8) - 1) << 4) | 0x02,
    ];
    wire.extend_from_slice(zid);
    wire
}

/// A `Frame` carrying one network record.
fn frame_carrying(record: &[u8]) -> Vec<u8> {
    let mut w = alloc::vec![wz_session_core::wire_const::T_MID_FRAME, 0x00];
    w.extend_from_slice(record);
    w
}

/// `M=1` — the id lives in the SENDER's own space.
fn sender_space<'a>(id: wz_session_core::wire_id::ExprId, suffix: Option<&'a str>) -> Wireexpr<'a> {
    Wireexpr {
        body: WireexprVariant::WireexprLocal(WireexprLocal {
            id,
            suffix_len: suffix.map(|s| s.len() as u64).into(),
            suffix: suffix.map(|s| wz_codecs::Text::try_from(s).unwrap()).into(),
        }),
    }
}

/// A `DeclKexpr` binding `id` to `suffix` in the sender's space.
fn declare_kexpr(id: wz_session_core::wire_id::ExprId, suffix: &'static str) -> Vec<u8> {
    wz_codecs::lent::Declare {
        body: wz_codecs::lent::DeclareVariant::CodecZenohDeclKexpr(wz_codecs::lent::DeclKexpr {
            header: wz_session_core::wire_const::D_MID_KEXPR
                | wz_session_core::wire_const::FLAG_D_N,
            id: u64::from(id),
            keyexpr: sender_space(0, Some(suffix)),
            extensions: Default::default(),
        }),
        ..Default::default()
    }
    .encode_to_vec()
}

/// A `Push` under `keyexpr` carrying `payload`.
fn push<'a>(keyexpr: Wireexpr<'a>, payload: &'a [u8]) -> Vec<u8> {
    // The header's `N` flag says the key carries a suffix; the encoder refuses a suffix the
    // header does not announce.
    let named = matches!(
        &keyexpr.body,
        WireexprVariant::WireexprLocal(local) if local.suffix.is_some()
    );
    wz_codecs::lent::Push {
        header: wz_codecs::lent::Push::default().header
            | if named {
                wz_session_core::wire_const::FLAG_N_N
            } else {
                0
            },
        keyexpr,
        body: wz_codecs::lent::PushVariant::CodecZenohMsgPut(wz_codecs::lent::MsgPut {
            payload_len: Some(payload.len() as u64).into(),
            extensions_has_0x12: wz_codecs::msg_put::MsgPutExtensionsHas0x12::NotHas0x12 {
                extensions: None,
                payload: wz_codecs::Bytes::try_from(payload).unwrap(),
            },
            ..Default::default()
        }),
        ..Default::default()
    }
    .encode_to_vec()
}

/// A two-sided handshake on one link, which is what makes it a LINK: A names
/// itself, then B does. One INIT proves nothing — see `crate::node`'s docs.
fn handshake(sport: u16, dport: u16) -> Vec<(bool, u16, u16, Vec<u8>)> {
    alloc::vec![
        (true, sport, dport, init_wire(ZID_A)),
        (false, sport, dport, init_wire(ZID_B)),
    ]
}

/// Build a capture out of `(from_low, sport, dport, record, framed)` rows, and
/// the pcap FILE those packets make.
///
/// The packet ORDER is the file order and the push index is the position in it,
/// which is what makes a re-read's `packet_index` agree with the first pass's.
fn capture(rows: &[(bool, u16, u16, Vec<u8>, bool)]) -> (crate::Dissection, Vec<u8>) {
    let mut d = crate::Dissection::new();
    let mut packets: Vec<Vec<u8>> = Vec::new();
    for (i, (from_low, sport, dport, record, framed)) in rows.iter().enumerate() {
        let wire = if *framed {
            frame_carrying(record)
        } else {
            record.clone()
        };
        let packet = if *from_low {
            udp_packet(LOW, *sport, HIGH, *dport, &wire)
        } else {
            udp_packet(HIGH, *dport, LOW, *sport, &wire)
        };
        d.push_packet(crate::link::LINKTYPE_ETHERNET, i, &packet);
        packets.push(packet);
    }
    d.finish();
    let refs: Vec<(u32, u32, &[u8])> = packets.iter().map(|p| (0u32, 0u32, p.as_slice())).collect();
    let file = crate::pcap::write(crate::link::LINKTYPE_ETHERNET, &refs);
    (d, file)
}

/// ONE session over TWO links, declaring `ALIAS_ID` on the link this crate walks
/// SECOND and referencing it on the one walked FIRST.
///
/// # The two orders this pulls apart, which is the whole fixture
///
/// On the WIRE the declaration comes FIRST — it is packet 4 and the reference is
/// packet 5 — so any reader honouring "a declaration names what follows it" must
/// resolve the reference. In the WALK it comes second, because
/// `Dissection::message_lists` yields the stream lists in `flows()` order and
/// this session's second link is the second row.
///
/// The flow order is FIXED by construction: both handshakes are pushed before
/// either link carries a record, so which link is walked first is a property of
/// this fixture and not of which port number is larger.
///
/// A reader that walks list by list has, for the flow it renders first, a
/// declaration that is still in the future — and reports the reference as
/// unresolved. That is item 713, as its consumer met it.
pub fn multilink_declaring_on_the_later_link() -> (crate::Dissection, Vec<u8>) {
    let mut rows: Vec<(bool, u16, u16, Vec<u8>, bool)> = Vec::new();
    for link in [(43210u16, 7447u16), (43211u16, 7447u16)] {
        for (from_low, sport, dport, wire) in handshake(link.0, link.1) {
            rows.push((from_low, sport, dport, wire, false));
        }
    }
    rows.push((
        true,
        43211,
        7447,
        declare_kexpr(ALIAS_ID, ALIAS_LITERAL),
        true,
    ));
    rows.push((
        true,
        43210,
        7447,
        push(sender_space(ALIAS_ID, None), &[0u8; 11]),
        true,
    ));
    capture(&rows)
}

/// The same capture with the two records SWAPPED: the reference goes out first
/// and its declaration only afterwards.
///
/// This is the OTHER half of the pair, and it grades the opposite error. A
/// reader that fixes the first fixture by absorbing every declaration up front
/// passes it and fails here, because absorbing ahead of rendering is exactly the
/// retroactive naming `crate::agg` refuses: a declaration must not name a
/// reference that preceded it. Only an ANCHORED binding
/// ([`crate::agg::KeyexprSpaces::at_packet`]) passes both.
pub fn multilink_declaring_after_the_reference() -> (crate::Dissection, Vec<u8>) {
    let mut rows: Vec<(bool, u16, u16, Vec<u8>, bool)> = Vec::new();
    for link in [(43210u16, 7447u16), (43211u16, 7447u16)] {
        for (from_low, sport, dport, wire) in handshake(link.0, link.1) {
            rows.push((from_low, sport, dport, wire, false));
        }
    }
    rows.push((
        true,
        43210,
        7447,
        push(sender_space(ALIAS_ID, None), &[0u8; 11]),
        true,
    ));
    rows.push((
        true,
        43211,
        7447,
        declare_kexpr(ALIAS_ID, ALIAS_LITERAL),
        true,
    ));
    capture(&rows)
}

/// An Ethernet/IPv4/TCP frame carrying `payload` at sequence number `seq`.
///
/// The IPv4 header checksum is real and the TCP one is left zero, so a reader
/// counts these segments in its transport-checksum tallies and decodes them
/// anyway; no fixture here reads that verdict. Padded to the 60-byte minimum.
fn tcp_segment(
    src: [u8; 4],
    sport: u16,
    dst: [u8; 4],
    dport: u16,
    seq: u32,
    payload: &[u8],
) -> Vec<u8> {
    tcp_segment_flagged(src, sport, dst, dport, seq, 0x10, payload)
}

/// [`tcp_segment`] with its flags given: 0x02 a SYN, 0x12 a SYN/ACK, 0x10 an
/// ACK.
pub(crate) fn tcp_segment_flagged(
    src: [u8; 4],
    sport: u16,
    dst: [u8; 4],
    dport: u16,
    seq: u32,
    flags: u8,
    payload: &[u8],
) -> Vec<u8> {
    let mut tcp = Vec::new();
    tcp.extend_from_slice(&sport.to_be_bytes());
    tcp.extend_from_slice(&dport.to_be_bytes());
    tcp.extend_from_slice(&seq.to_be_bytes());
    tcp.extend_from_slice(&0u32.to_be_bytes());
    tcp.push(5 << 4);
    tcp.push(flags);
    tcp.extend_from_slice(&64u16.to_be_bytes());
    tcp.extend_from_slice(&0u16.to_be_bytes());
    tcp.extend_from_slice(&0u16.to_be_bytes());
    tcp.extend_from_slice(payload);

    let mut ip = alloc::vec![0x45u8, 0];
    ip.extend_from_slice(&((20 + tcp.len()) as u16).to_be_bytes());
    ip.extend_from_slice(&[0, 0, 0, 0, 64, 6, 0, 0]);
    ip.extend_from_slice(&src);
    ip.extend_from_slice(&dst);
    let checksum = ones_complement(&[&ip]);
    ip[10..12].copy_from_slice(&checksum.to_be_bytes());
    ip.extend_from_slice(&tcp);

    let mut eth = alloc::vec![0u8; 12];
    eth.extend_from_slice(&[0x08, 0x00]);
    eth.extend_from_slice(&ip);
    while eth.len() < 60 {
        eth.push(0);
    }
    eth
}

/// A capture of one TCP connection, `10.0.0.1:40000` to `10.0.0.2:7447`: its
/// three-way handshake, then each `(from_low, payload)` in order, each
/// direction's bytes numbered on from its SYN.
///
/// For the capture tests of the handshake and lookup readers, which read the
/// field document and so exist only in a `dissect` build.
#[cfg(all(test, feature = "dissect"))]
pub(crate) fn tcp_connection_capture(payloads: &[(bool, &[u8])]) -> Vec<u8> {
    const SPORT: u16 = 40_000;
    const DPORT: u16 = 7447;
    let (mut low_seq, mut high_seq) = (1_000u32, 5_000u32);
    let mut packets = alloc::vec![
        tcp_segment_flagged(LOW, SPORT, HIGH, DPORT, low_seq, 0x02, &[]),
        tcp_segment_flagged(HIGH, DPORT, LOW, SPORT, high_seq, 0x12, &[]),
    ];
    low_seq += 1;
    high_seq += 1;
    packets.push(tcp_segment(LOW, SPORT, HIGH, DPORT, low_seq, &[]));
    for (from_low, payload) in payloads {
        if *from_low {
            packets.push(tcp_segment(LOW, SPORT, HIGH, DPORT, low_seq, payload));
            low_seq += payload.len() as u32;
        } else {
            packets.push(tcp_segment(HIGH, DPORT, LOW, SPORT, high_seq, payload));
            high_seq += payload.len() as u32;
        }
    }
    pcap_of(&packets)
}

/// An Ethernet pcap of `packets`, the `i`th at 1 s and `i` microseconds.
#[cfg(all(test, feature = "dissect"))]
pub(crate) fn pcap_of(packets: &[Vec<u8>]) -> Vec<u8> {
    let refs: Vec<(u32, u32, &[u8])> = packets
        .iter()
        .enumerate()
        .map(|(i, p)| (1u32, i as u32, p.as_slice()))
        .collect();
    crate::pcap::write(crate::link::LINKTYPE_ETHERNET, &refs)
}

/// One UDP datagram in an Ethernet frame.
#[cfg(all(test, feature = "dissect"))]
pub(crate) fn udp_datagram(
    src: [u8; 4],
    sport: u16,
    dst: [u8; 4],
    dport: u16,
    payload: &[u8],
) -> Vec<u8> {
    udp_packet(src, sport, dst, dport, payload)
}

/// One message of a TCP stream: the two-byte little-endian length zenoh puts in
/// front of every transport message on a stream link, then the message.
fn stream_unit(wire: &[u8]) -> Vec<u8> {
    let mut out = (wire.len() as u16).to_le_bytes().to_vec();
    out.extend_from_slice(wire);
    out
}

/// [`chain_sequence_capture`]'s twin over a TCP STREAM link: one session that
/// carries `chains` completed fragment chains, one after the other, as the pcap
/// FILE.
///
/// A stream flow and a datagram flow are written by two different row loops, and
/// each carries its own chain fold, so a property of one is not a property of the
/// other. This is the capture that reaches the stream loop's.
pub fn stream_chain_sequence_capture(chains: usize) -> Vec<u8> {
    let record = push(sender_space(0, Some("chain/joined")), &[7u8; 8]);
    let split = record.len() / 2;
    let mut units = full_handshake()
        .into_iter()
        .map(|(from_low, wire)| (from_low, stream_unit(&wire)))
        .collect::<Vec<_>>();
    for chain in 0..chains {
        let sn = 2 * chain as u64;
        units.push((
            true,
            stream_unit(&fragment_wire(sn, true, &record[..split])),
        ));
        units.push((
            true,
            stream_unit(&fragment_wire(sn + 1, false, &record[split..])),
        ));
    }
    stream_session_capture(&units)
}

/// One TCP session that carries `messages` Pushes of `payload` bytes each, one
/// after the other, every one in as many fragments as a stream's two-byte length
/// asks for: the traffic of an application whose messages are far larger than a
/// batch. Every message completes its chain and decodes, under a chain ceiling
/// (`DissectionLimits::chain_bytes`) that admits it.
pub fn large_message_stream_capture(messages: usize, payload: usize) -> Vec<u8> {
    message_stream_capture_in_pieces(messages, &alloc::vec![7u8; payload], LARGEST_PIECE)
}

/// What one fragment of [`large_message_stream_capture`] carries, inside the
/// 65,535 bytes a unit's length can say.
pub const LARGEST_PIECE: usize = 60_000;

/// [`large_message_stream_capture`] of a payload the caller made, every fragment
/// carrying `piece` bytes of the message: two captures of as many rows can so
/// carry payloads of different sizes.
pub fn message_stream_capture_in_pieces(messages: usize, payload: &[u8], piece: usize) -> Vec<u8> {
    let record = push(sender_space(0, Some("large/message")), payload);
    let mut units: Vec<(bool, Vec<u8>)> = full_handshake()
        .into_iter()
        .map(|(from_low, wire)| (from_low, stream_unit(&wire)))
        .collect();
    let pieces = record.len().div_ceil(piece);
    for message in 0..messages {
        for (at, carried) in record.chunks(piece).enumerate() {
            let sn = (message * pieces + at) as u64;
            units.push((
                true,
                stream_unit(&fragment_wire(sn, at + 1 < pieces, carried)),
            ));
        }
    }
    stream_session_capture(&units)
}

/// The Ethernet pcap of one TCP session whose segments are `units`, each
/// `(from_low, bytes)`, a millisecond apart.
fn stream_session_capture(units: &[(bool, Vec<u8>)]) -> Vec<u8> {
    const ISN: u32 = 1000;
    const PORT: u16 = 43210;
    // Each direction's sequence number advances by what that direction sent.
    let (mut low, mut high) = (ISN, ISN);
    let packets: Vec<Vec<u8>> = units
        .iter()
        .map(|(from_low, unit)| {
            let next = if *from_low { &mut low } else { &mut high };
            let seq = *next;
            *next += unit.len() as u32;
            if *from_low {
                tcp_segment(LOW, PORT, HIGH, 7447, seq, unit)
            } else {
                tcp_segment(HIGH, 7447, LOW, PORT, seq, unit)
            }
        })
        .collect();
    let refs: Vec<(u32, u32, &[u8])> = packets
        .iter()
        .enumerate()
        .map(|(i, p)| (0u32, (i as u32) * 1_000, p.as_slice()))
        .collect();
    crate::pcap::write(crate::link::LINKTYPE_ETHERNET, &refs)
}

/// One TCP session whose one message is joined from two fragments of 40,000
/// bytes each: 80,000 bytes, past the passive observer's default chain ceiling
/// of 65,536 and well inside a raised one. The joined bytes are no message a
/// decoder reads; what the capture answers is whether the chain completes.
pub fn oversized_chain_stream_capture() -> Vec<u8> {
    let piece = alloc::vec![0x5Au8; 40_000];
    let mut units: Vec<(bool, Vec<u8>)> = full_handshake()
        .into_iter()
        .map(|(from_low, wire)| (from_low, stream_unit(&wire)))
        .collect();
    units.push((true, stream_unit(&fragment_wire(0, true, &piece))));
    units.push((true, stream_unit(&fragment_wire(1, false, &piece))));
    stream_session_capture(&units)
}

/// When the segment that fills a gap arrives, in
/// [`multilink_declaration_behind_a_gap`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GapFill {
    /// After the reference: the declaration is decoded LATER than a reference that
    /// followed it on the wire.
    AfterTheReference,
    /// Before the reference: the declaration is decoded first, as in order.
    BeforeTheReference,
    /// Never: the declaration is held until the reader gives up on the gap.
    Never,
}

/// ONE session over TWO TCP links whose declaration reaches the reader AFTER the
/// reference it names, although it was SENT before it.
///
/// # The two orders, again, and what this pulls apart
///
/// [`multilink_declaring_on_the_later_link`] separates the order a capture is
/// WALKED in from the order it was sent in. This separates the order it was sent
/// in from the order it was DECODED in, which UDP cannot: a datagram decodes the
/// moment it arrives. A TCP segment that arrives ahead of the one before it is
/// held until the gap fills, so the messages it carries are decoded LATER than
/// packets that arrived after it.
///
/// The declaration is the segment that arrives early. On the wire it is packet 4
/// and the reference on the other link is packet 5, so a reader honouring "a
/// declaration names what follows it" must resolve the reference — but the
/// declaration is not DECODED until packet 6 fills the gap, so a document taken
/// after packet 5 has to leave the reference unresolved and one taken after
/// packet 6 resolves it. That is the shape in which a row that was written once
/// reads differently later, and it is built here so a consumer can be graded on
/// it.
///
/// [`GapFill`] says when the packet that fills the gap arrives: after the
/// reference (the shape above), before it (the declaration is then decoded ahead
/// of the reference, as it is on every in-order capture, which is what a test of
/// a cursor that passes a declaration and writes the reference behind it needs),
/// or never, so the declaration stays held for as long as the reader waits and
/// only giving up on the gap (a feed being declared over) releases it.
///
/// `reference_in_a_chain` sends the reference as a completed FRAGMENT chain on
/// link 1 instead of as one `Frame`, so it reaches a reader as the row that
/// completed the chain and is read out of the JOINED buffer. That is a second
/// place a row consults the keyexpr table, and it has to be reachable to be
/// graded. Link 1 then opens with the whole four-message handshake, because a
/// chain is tracked only once an INIT-ACK has fixed the SN resolution.
///
/// # The packets, with `reference_in_a_chain == false`
///
/// 0. link 1, A to B: INIT (names A) 1. link 1, B to A: INIT (names B)
/// 2. link 2, A to B: INIT, which fixes the direction's first sequence number
///    3. link 2, B to A: INIT
/// 4. link 2, A to B: the DECLARATION, ahead of a KeepAlive that is not yet here
/// 5. link 1, A to B: the REFERENCE 6. link 2, A to B: that KeepAlive
///
/// With `reference_in_a_chain`, packets 0 and 1 are the whole handshake (four
/// packets) and the reference is two fragments. The KeepAlive is last under
/// [`GapFill::AfterTheReference`], directly after the declaration under
/// [`GapFill::BeforeTheReference`], and absent under [`GapFill::Never`].
pub fn multilink_declaration_behind_a_gap(fill: GapFill, reference_in_a_chain: bool) -> Vec<u8> {
    multilink_declaration_behind_a_gap_suffixed(fill, reference_in_a_chain, None)
}

/// [`multilink_declaration_behind_a_gap`] with a reference that writes `suffix`
/// after the id, so the cell that carries an unresolved reference's suffix is
/// one a row can be graded on: written while the declaration is held, `null`
/// once it is decoded and the key resolves with the suffix appended.
pub fn multilink_declaration_behind_a_gap_suffixed(
    fill: GapFill,
    reference_in_a_chain: bool,
    suffix: Option<&'static str>,
) -> Vec<u8> {
    multilink_declaration_behind_a_gap_carrying(fill, reference_in_a_chain, suffix, &[0u8; 11])
}

/// [`multilink_declaration_behind_a_gap_suffixed`] with a reference that
/// carries `payload`, so a payload whose reading depends on the resolved key
/// (a piece of a split message, joined and read by the key's rule) is one a row
/// can be graded on.
pub fn multilink_declaration_behind_a_gap_carrying(
    fill: GapFill,
    reference_in_a_chain: bool,
    suffix: Option<&'static str>,
    payload: &[u8],
) -> Vec<u8> {
    const ISN: u32 = 1000;
    const L1: u16 = 43210;
    const L2: u16 = 43211;
    // The next sequence number of each direction of each link, so the one
    // segment that is sent out of order is the only place a number is spelled.
    let mut next: Vec<((u16, bool), u32)> = Vec::new();
    let mut at = |port: u16, from_low: bool, len: usize| -> u32 {
        match next.iter_mut().find(|(key, _)| *key == (port, from_low)) {
            Some(slot) => {
                let seq = slot.1;
                slot.1 += len as u32;
                seq
            }
            None => {
                next.push(((port, from_low), ISN + len as u32));
                ISN
            }
        }
    };
    let segment = |port: u16, from_low: bool, seq: u32, unit: &[u8]| -> Vec<u8> {
        if from_low {
            tcp_segment(LOW, port, HIGH, 7447, seq, unit)
        } else {
            tcp_segment(HIGH, 7447, LOW, port, seq, unit)
        }
    };

    let init_a = stream_unit(&init_wire(ZID_A));
    let init_b = stream_unit(&init_wire(ZID_B));
    let keepalive = stream_unit(&[wz_session_core::wire_const::T_MID_KEEP_ALIVE]);
    let declaration = stream_unit(&frame_carrying(&declare_kexpr(ALIAS_ID, ALIAS_LITERAL)));
    let reference = push(sender_space(ALIAS_ID, suffix), payload);

    let mut packets: Vec<Vec<u8>> = Vec::new();
    // Link 1's opening. A chain needs the whole handshake; a lone frame needs
    // only the two INITs that make the link a link.
    if reference_in_a_chain {
        for (from_low, wire) in full_handshake() {
            let unit = stream_unit(&wire);
            packets.push(segment(L1, from_low, at(L1, from_low, unit.len()), &unit));
        }
    } else {
        packets.push(segment(L1, true, at(L1, true, init_a.len()), &init_a));
        packets.push(segment(L1, false, at(L1, false, init_b.len()), &init_b));
    }
    // Link 2: both INITs, then the declaration one segment AHEAD of where the
    // stream has got to.
    packets.push(segment(L2, true, at(L2, true, init_a.len()), &init_a));
    packets.push(segment(L2, false, at(L2, false, init_b.len()), &init_b));
    let gap_at = at(L2, true, keepalive.len());
    packets.push(segment(
        L2,
        true,
        gap_at + keepalive.len() as u32,
        &declaration,
    ));
    if fill == GapFill::BeforeTheReference {
        packets.push(segment(L2, true, gap_at, &keepalive));
    }
    // The reference, on link 1.
    if reference_in_a_chain {
        let split = reference.len() / 2;
        for (sn, more, piece) in [
            (0u64, true, &reference[..split]),
            (1, false, &reference[split..]),
        ] {
            let unit = stream_unit(&fragment_wire(sn, more, piece));
            packets.push(segment(L1, true, at(L1, true, unit.len()), &unit));
        }
    } else {
        let unit = stream_unit(&frame_carrying(&reference));
        packets.push(segment(L1, true, at(L1, true, unit.len()), &unit));
    }
    if fill == GapFill::AfterTheReference {
        packets.push(segment(L2, true, gap_at, &keepalive));
    }
    let refs: Vec<(u32, u32, &[u8])> = packets
        .iter()
        .enumerate()
        .map(|(i, p)| (0u32, (i as u32) * 1_000, p.as_slice()))
        .collect();
    crate::pcap::write(crate::link::LINKTYPE_ETHERNET, &refs)
}

/// ONE unicast session over UDP whose only record arrives as a
/// COMPLETED fragment chain, as the pcap FILE, with the record it carries.
///
/// For a consumer of this crate that grades a door over the joined buffer: the
/// buffer the chain is joined in must equal the record that was split, and the
/// record is handed back so the comparison needs no knowledge of the split.
///
/// The handshake is the whole four-message exchange rather than
/// `handshake`'s two Inits: the chain is read on the ring the InitAck fixed,
/// the way a consumer reads a session whose handshake the capture holds. A
/// capture with no InitAck follows a chain only on steps of plain `+1`, and
/// says so in the field document's `context.sn_mask` being `null`.
pub fn completed_chain_capture() -> (Vec<u8>, Vec<u8>) {
    let record = push(sender_space(0, Some("chain/joined")), &[7u8; 8]);
    (chain_sequence_capture(1), record)
}

/// The four-message handshake half `chain_sequence_capture` and
/// `completed_chain_capture` open with: INIT, INIT-ACK, OPEN, OPEN-ACK.
///
/// Whole messages and not `handshake`'s two INITs, because a fragment chain is
/// tracked only once an INIT-ACK has fixed the SN resolution.
fn full_handshake() -> Vec<(bool, Vec<u8>)> {
    let init = |is_ack: bool| {
        let flags = if is_ack {
            wz_codecs::wire_const::FLAG_T_INIT_A
        } else {
            0
        };
        let mut wire = alloc::vec![flags | wz_session_core::wire_const::T_MID_INIT];
        let body = wz_codecs::init_body::InitBody {
            version: 0x09,
            cbyte: 0x31,
            zid: wz_codecs::Bytes::try_from(if is_ack { ZID_B } else { ZID_A }).unwrap(),
            s: None,
            cookie_len: if is_ack {
                Some(0).into()
            } else {
                Default::default()
            },
            cookie: is_ack
                .then(|| wz_codecs::Bytes::try_from(&[] as &[u8]).unwrap())
                .into(),
        };
        wire.extend_from_slice(&body.encode_to_vec());
        wire
    };
    let open = |is_ack: bool| {
        let flags = if is_ack {
            wz_codecs::wire_const::FLAG_T_OPEN_A
        } else {
            0
        };
        let mut wire = alloc::vec![flags | wz_session_core::wire_const::T_MID_OPEN];
        wire.extend_from_slice(
            &wz_codecs::open_body::OpenBody {
                lease: 10_000,
                initial_sn: 0,
                cookie_len: if is_ack {
                    Default::default()
                } else {
                    Some(0).into()
                },
                cookie: (!is_ack)
                    .then(|| wz_codecs::Bytes::try_from(&[] as &[u8]).unwrap())
                    .into(),
            }
            .encode_to_vec(),
        );
        wire
    };
    alloc::vec![
        (true, init(false)),
        (false, init(true)),
        (true, open(false)),
        (false, open(true)),
    ]
}

/// One reliable-channel FRAGMENT with sequence number `sn`, carrying `piece`.
fn fragment_wire(sn: u64, more: bool, piece: &[u8]) -> Vec<u8> {
    let mut wire = alloc::vec![
        wz_session_core::wire_const::T_MID_FRAGMENT
            | wz_codecs::wire_const::FLAG_T_FRAGMENT_R
            | if more {
                wz_codecs::wire_const::FLAG_T_FRAGMENT_M
            } else {
                0
            }
    ];
    // The sequence number is a VLE, as the decoder reads it. Written as one raw
    // byte it was a valid VLE only below 128: past 64 chains half the fragments
    // read as other numbers, their chains never closed, and a case that says
    // every chain completes measured chains that ended open.
    put_vle(&mut wire, sn);
    wire.extend_from_slice(piece);
    wire
}

/// Append `value` as zenoh's VLE: seven bits a byte, low bits first, the top bit
/// set on every byte but the last. The fixtures' sequence numbers stay far below
/// the 2^56 where zenoh's ninth byte would carry eight bits, which is asserted.
fn put_vle(out: &mut Vec<u8>, mut value: u64) {
    assert!(
        value < 1 << 56,
        "a fixture sequence number this large is not written"
    );
    loop {
        let low = (value & 0x7F) as u8;
        value >>= 7;
        if value == 0 {
            out.push(low);
            return;
        }
        out.push(low | 0x80);
    }
}

/// ONE unicast session over UDP that carries `chains` fragment chains, one after
/// the other, each completed, as the pcap FILE.
///
/// For a consumer that grades what a chain identity does over a run of chains: a
/// single chain cannot tell an identity counted from the start of the capture
/// from one counted from the first message still held, because both are 0. Each
/// chain is two fragments (`begun`, then `reassembled`) with the next chain's
/// sequence numbers continuing the reliable channel's.
pub fn chain_sequence_capture(chains: usize) -> Vec<u8> {
    chains_after(full_handshake(), chains)
}

/// [`completed_chain_capture`] with the handshake taken off the front: a capture
/// that began after it, so the reader never sees the InitAck and does not know
/// the sequence-number ring.
///
/// The same record, split the same way across two fragments whose numbers are
/// consecutive. A reader with no ring follows a chain on steps of plain `+1`, so
/// the chain completes and the record is joined as it is behind a handshake: the
/// fixture a consumer grades a mid-session capture against, with the record handed
/// back so the comparison needs no knowledge of the split.
pub fn completed_chain_capture_after_the_handshake() -> (Vec<u8>, Vec<u8>) {
    let record = push(sender_space(0, Some("chain/joined")), &[7u8; 8]);
    (chains_after(Vec::new(), 1), record)
}

/// `rows` (the messages a capture holds before its fragments, each with whether
/// the lower endpoint sent it), then `chains` completed two-fragment chains of
/// the record [`completed_chain_capture`] carries, as the pcap file.
fn chains_after(mut rows: Vec<(bool, Vec<u8>)>, chains: usize) -> Vec<u8> {
    let record = push(sender_space(0, Some("chain/joined")), &[7u8; 8]);
    let split = record.len() / 2;
    for chain in 0..chains {
        let sn = 2 * chain as u64;
        rows.push((true, fragment_wire(sn, true, &record[..split])));
        rows.push((true, fragment_wire(sn + 1, false, &record[split..])));
    }
    let packets: Vec<Vec<u8>> = rows
        .iter()
        .map(|(from_low, wire)| {
            if *from_low {
                udp_packet(LOW, 43210, HIGH, 7447, wire)
            } else {
                udp_packet(HIGH, 7447, LOW, 43210, wire)
            }
        })
        .collect();
    let refs: Vec<(u32, u32, &[u8])> = packets.iter().map(|p| (0u32, 0u32, p.as_slice())).collect();
    crate::pcap::write(crate::link::LINKTYPE_ETHERNET, &refs)
}

/// Which transport a run of pushes rides, for [`push_run_capture`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunTransport {
    /// One UDP datagram per message: every row's anchor is a packet.
    Datagram,
    /// One TCP segment per message, each behind its two-byte length: every row's
    /// anchor is a range of the direction's byte stream.
    Stream,
}

/// ONE unicast session that carries `pushes` messages, one `Frame` each, as the
/// pcap FILE: the capture a memory gate measures a handle's cost per row on.
///
/// Every message is the same `Push` (a 16-byte payload under one literal), built
/// by the session core's own builders so a reader decodes it: a hand-laid record
/// whose header byte is not a Push's halts the batch, and a capture of halted
/// batches has rows that are not messages. The frames are reliable and carry
/// consecutive sequence numbers, so a reader that counts a sequence gap finds none.
///
/// The handshake is the whole four-message one, so the session is established
/// before the first push and the count a reader reports is the pushes plus those
/// four.
pub fn push_run_capture(pushes: usize, transport: RunTransport) -> Vec<u8> {
    push_run_capture_of("gate/row", pushes, transport, &|_| alloc::vec![0xA5u8; 16])
}

/// [`push_run_capture`] under the literal `keyexpr`, with the `i`-th push
/// carrying `payload(i)`: the capture a cost measured per decoded payload is
/// taken on, where the bytes must be a message of the schema being read.
pub fn push_run_capture_of(
    keyexpr: &str,
    pushes: usize,
    transport: RunTransport,
    payload: &dyn Fn(usize) -> Vec<u8>,
) -> Vec<u8> {
    const ISN: u32 = 1000;
    const PORT: u16 = 43210;
    let mut units = full_handshake();
    for i in 0..pushes {
        let record = wz_session_core::push_build::build_push_literal(keyexpr, &payload(i))
            .expect("a literal put builds");
        // Reliable, numbered from the OPEN's initial number: every frame is one
        // step after the one before, so the SN verdict of each is `Continuous`.
        units.push((
            true,
            wz_session_core::frame_encode::encode_frame_with_push_qos(i as u64, record, true, None),
        ));
    }
    let packets: Vec<Vec<u8>> = match transport {
        RunTransport::Datagram => units
            .iter()
            .map(|(from_low, wire)| {
                if *from_low {
                    udp_packet(LOW, PORT, HIGH, 7447, wire)
                } else {
                    udp_packet(HIGH, 7447, LOW, PORT, wire)
                }
            })
            .collect(),
        RunTransport::Stream => {
            let (mut low, mut high) = (ISN, ISN);
            units
                .iter()
                .map(|(from_low, wire)| {
                    let unit = stream_unit(wire);
                    let next = if *from_low { &mut low } else { &mut high };
                    let seq = *next;
                    *next += unit.len() as u32;
                    if *from_low {
                        tcp_segment(LOW, PORT, HIGH, 7447, seq, &unit)
                    } else {
                        tcp_segment(HIGH, 7447, LOW, PORT, seq, &unit)
                    }
                })
                .collect()
        }
    };
    let refs: Vec<(u32, u32, &[u8])> = packets
        .iter()
        .enumerate()
        .map(|(i, p)| (0u32, (i as u32) * 1_000, p.as_slice()))
        .collect();
    crate::pcap::write(crate::link::LINKTYPE_ETHERNET, &refs)
}

/// ONE long TCP session in which the dialling side declares `keyexpr` under
/// [`ALIAS_ID`] once and then publishes `pushes` messages under that id, each
/// a `Push` of `payload_len` bytes in its own reliable `Frame` and its own
/// segment, 119 us apart on a real clock: the shape of a tap on a publisher of
/// small samples at about 8,400 messages a second, which a cost per row is
/// measured on.
///
/// The declaration is the session's frame 0 and the pushes frames 1 onwards,
/// so every frame is one step after the one before.
pub fn declared_push_run_capture(
    keyexpr: &'static str,
    pushes: usize,
    payload_len: usize,
) -> Vec<u8> {
    const ISN: u32 = 1000;
    const PORT: u16 = 43210;
    const EPOCH_S: u64 = 1_700_000_000;
    const APART_US: u64 = 119;
    let mut units = full_handshake();
    let mut declare = alloc::vec![
        wz_session_core::wire_const::T_MID_FRAME | wz_codecs::wire_const::FLAG_T_FRAME_R,
        0x00,
    ];
    declare.extend_from_slice(&declare_kexpr(ALIAS_ID, keyexpr));
    units.push((true, declare));
    for i in 0..pushes {
        let payload: Vec<u8> = (0..payload_len).map(|b| (i + b) as u8).collect();
        let record = wz_session_core::push_build::build_push_aliased(ALIAS_ID, None, &payload)
            .expect("an aliased put builds");
        units.push((
            true,
            wz_session_core::frame_encode::encode_frame_with_push_qos(
                i as u64 + 1,
                record,
                true,
                None,
            ),
        ));
    }
    let (mut low, mut high) = (ISN, ISN);
    let packets: Vec<Vec<u8>> = units
        .iter()
        .map(|(from_low, wire)| {
            let unit = stream_unit(wire);
            let next = if *from_low { &mut low } else { &mut high };
            let seq = *next;
            *next = next.wrapping_add(unit.len() as u32);
            if *from_low {
                tcp_segment(LOW, PORT, HIGH, 7447, seq, &unit)
            } else {
                tcp_segment(HIGH, 7447, LOW, PORT, seq, &unit)
            }
        })
        .collect();
    let refs: Vec<(u32, u32, &[u8])> = packets
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let at = i as u64 * APART_US;
            (
                (EPOCH_S + at / 1_000_000) as u32,
                (at % 1_000_000) as u32,
                p.as_slice(),
            )
        })
        .collect();
    crate::pcap::write(crate::link::LINKTYPE_ETHERNET, &refs)
}

/// `flows` unicast TCP sessions at once, each its own client port, each with
/// the whole handshake and then `pushes` messages, the sessions taking turns a
/// message at a time: the capture a cost that follows the number of flows a
/// handle holds is measured on, where every packet is pushed while all the
/// other flows are held.
///
/// The messages are [`push_run_capture`]'s: one literal `Push` of 16 bytes, one
/// reliable `Frame` each, numbered consecutively within its session.
pub fn interleaved_flows_capture(flows: usize, pushes: usize) -> Vec<u8> {
    const ISN: u32 = 1000;
    let sessions: Vec<Vec<(bool, Vec<u8>)>> = (0..flows)
        .map(|_| {
            let mut units = full_handshake();
            for i in 0..pushes {
                let record =
                    wz_session_core::push_build::build_push_literal("gate/flows", &[0xA5u8; 16])
                        .expect("a literal put builds");
                units.push((
                    true,
                    wz_session_core::frame_encode::encode_frame_with_push_qos(
                        i as u64, record, true, None,
                    ),
                ));
            }
            units
        })
        .collect();
    let mut next: Vec<(u32, u32)> = alloc::vec![(ISN, ISN); flows];
    let mut packets = Vec::new();
    let longest = sessions.iter().map(Vec::len).max().unwrap_or(0);
    for step in 0..longest {
        for (flow, units) in sessions.iter().enumerate() {
            let Some((from_low, wire)) = units.get(step) else {
                continue;
            };
            let port = 20_000 + flow as u16;
            let unit = stream_unit(wire);
            let (low, high) = &mut next[flow];
            let seq_of = if *from_low { low } else { high };
            let seq = *seq_of;
            *seq_of += unit.len() as u32;
            packets.push(if *from_low {
                tcp_segment(LOW, port, HIGH, 7447, seq, &unit)
            } else {
                tcp_segment(HIGH, 7447, LOW, port, seq, &unit)
            });
        }
    }
    let refs: Vec<(u32, u32, &[u8])> = packets
        .iter()
        .enumerate()
        .map(|(i, p)| {
            (
                (i / 1_000) as u32,
                ((i % 1_000) as u32) * 1_000,
                p.as_slice(),
            )
        })
        .collect();
    crate::pcap::write(crate::link::LINKTYPE_ETHERNET, &refs)
}

/// ONE UDP session whose traffic keeps changing what a reader has to keep of it, as the pcap
/// FILE. Each of `rounds` rounds binds [`ALIAS_ID`] anew, to one key and then to another, and
/// publishes under it where `rekeys`; asks a query that is answered and closed where `asks`;
/// and publishes the `(key, payload)` pairs `also` names for the round: what a handle that
/// keeps so many rows is run over to see that what it keeps beside them follows the rows and
/// not the capture, each kind of traffic alone and all of it together.
pub fn turning_over_capture(
    rounds: usize,
    rekeys: bool,
    asks: bool,
    also: &dyn Fn(usize) -> Vec<(&'static str, Vec<u8>)>,
) -> Vec<u8> {
    const PORT: u16 = 43210;
    let mut units = full_handshake();
    let mut sent = [0u64; 2];
    let mut frame = |from_low: bool, record: &[u8]| {
        let sn = &mut sent[usize::from(!from_low)];
        let mut wire = alloc::vec![
            wz_session_core::wire_const::T_MID_FRAME | wz_codecs::wire_const::FLAG_T_FRAME_R
        ];
        put_vle(&mut wire, *sn);
        *sn += 1;
        wire.extend_from_slice(record);
        units.push((from_low, wire));
    };
    for round in 0..rounds {
        if rekeys {
            let key = ["turn/even", "turn/odd"][round % 2];
            frame(true, &declare_kexpr(ALIAS_ID, key));
            frame(true, &push(sender_space(ALIAS_ID, None), &[7u8; 24]));
        }
        for (key, payload) in also(round) {
            frame(true, &push(sender_space(0, Some(key)), &payload));
        }
        if !asks {
            continue;
        }
        let id = round as wz_session_core::wire_id::RequestId + 1;
        let asked = wz_codecs::lent::Request {
            header: wz_codecs::lent::Request::default().header
                | wz_session_core::wire_const::FLAG_N_N,
            rid: id,
            keyexpr: sender_space(0, Some("turn/ask")),
            ..Default::default()
        };
        frame(true, &asked.encode_to_vec());
        let answered = wz_codecs::lent::Response {
            header: wz_codecs::lent::Response::default().header
                | wz_session_core::wire_const::FLAG_N_N,
            request_id: id,
            keyexpr: sender_space(0, Some("turn/ask")),
            ..Default::default()
        };
        frame(false, &answered.encode_to_vec());
        let closed = wz_codecs::lent::ResponseFinal {
            request_id: id,
            ..Default::default()
        };
        frame(false, &closed.encode_to_vec());
    }
    let packets: Vec<Vec<u8>> = units
        .iter()
        .map(|(from_low, wire)| {
            if *from_low {
                udp_packet(LOW, PORT, HIGH, 7447, wire)
            } else {
                udp_packet(HIGH, 7447, LOW, PORT, wire)
            }
        })
        .collect();
    let refs: Vec<(u32, u32, &[u8])> = packets.iter().map(|p| (0u32, 0u32, p.as_slice())).collect();
    crate::pcap::write(crate::link::LINKTYPE_ETHERNET, &refs)
}

/// The SHAPE both fixtures above claim, asserted rather than assumed.
///
/// A fixture that stopped building two flows, or two links, or one session,
/// would keep passing every guard written over it while grading nothing — the
/// zero-population failure in its quietest form. A consumer in another crate
/// cannot see any of that, so this is the assertion it calls first.
///
/// Returns `Err` with what it found, so a caller can put it in its own message.
pub fn check_shape(d: &crate::Dissection) -> Result<(), String> {
    use alloc::format;

    // DATAGRAM flows, and the distinction is load-bearing rather than
    // incidental: these links are UDP, so they land in `datagram_flows` and
    // `flows()` — the STREAM table — is empty. The first draft of this check
    // asked `flows()` and reported 0 for a capture that holds two perfectly good
    // links, which is the shape assertion catching its own author.
    //
    // It also fixes what "the later link" means for a reader: the walk yields
    // the stream lists first and the datagram lists after, so here both links
    // are in the datagram half and the second one is the later.
    if d.datagram_flows().len() != 2 {
        return Err(format!(
            "the fixture must build TWO datagram flows, one per link; it built \
             {} (and {} stream flow(s))",
            d.datagram_flows().len(),
            d.flows().len()
        ));
    }
    let census = crate::node::nodes(d);
    if census.links().len() != 2 {
        return Err(format!(
            "both links must have handshaked, or this is one link plus noise; \
             the census found {} link(s)",
            census.links().len()
        ));
    }
    let grouping = crate::node::SessionGrouping::of(&census);
    if grouping.sessions() != 1 {
        return Err(format!(
            "the two links must be ONE session — that is what makes a \
             declaration on one of them reach the other; the grouping found {}",
            grouping.sessions()
        ));
    }
    Ok(())
}

/// R2517 — the fixtures grade THEMSELVES here, because a consumer in another
/// crate cannot see whether the bytes it was handed carry the shape their names
/// claim. A fixture nobody checks is the zero-population hazard one layer down.
#[cfg(test)]
mod tests {
    use super::*;

    /// Both captures are what their names say: two flows, two handshaked links,
    /// one session. Without this a later edit could quietly build one link and
    /// every guard written over these would keep passing while grading nothing.
    #[test]
    fn both_fixtures_carry_the_shape_they_claim() {
        for (name, (d, file)) in [
            (
                "declaring_on_the_later_link",
                multilink_declaring_on_the_later_link(),
            ),
            (
                "declaring_after_the_reference",
                multilink_declaring_after_the_reference(),
            ),
        ] {
            check_shape(&d).unwrap_or_else(|why| panic!("{name}: {why}"));
            assert!(
                !file.is_empty(),
                "{name}: the pcap bytes are what a re-reading consumer needs"
            );
        }
    }

    /// THE PROPERTY, asked of this crate's own already-fixed plane: the pair
    /// pulls the two orders apart, and it does so in OPPOSITE directions.
    ///
    /// `crate::agg` resolves in capture order since R2508, so the first fixture
    /// must resolve — if it did not, the fixture would be building the ordinary
    /// shape and a consumer guard over it would prove nothing. The second must
    /// NOT resolve, because its declaration follows the reference; a fixture
    /// that resolved both would grade "does anything resolve" rather than "is
    /// the order respected".
    #[test]
    fn the_pair_resolves_in_opposite_directions() {
        let (later, _) = multilink_declaring_on_the_later_link();
        let rows = crate::agg::aggregate(&later);
        assert!(
            rows.rows().iter().any(|r| r.keyexpr == ALIAS_LITERAL),
            "the declaration went out BEFORE this reference, on the session's \
             other link, so a capture-ordered fold names it: {:?}",
            rows.rows().iter().map(|r| &r.keyexpr).collect::<Vec<_>>()
        );

        let (after, _) = multilink_declaring_after_the_reference();
        let rows = crate::agg::aggregate(&after);
        assert!(
            !rows.rows().iter().any(|r| r.keyexpr == ALIAS_LITERAL),
            "here the declaration FOLLOWS the reference, so nothing may name \
             it — a fixture that resolved this one would let a reader pass by \
             binding from the future: {:?}",
            rows.rows().iter().map(|r| &r.keyexpr).collect::<Vec<_>>()
        );
    }
}
