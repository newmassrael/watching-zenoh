// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A TCP connection read off two capture interfaces, through the whole
//! dissection: the copies are folded and counted, and nothing else counts
//! them ([`crate::tcp::SegmentCopies`]).
//!
//! The capture is one connection with no retransmission, written into a pcapng
//! once per interface, the two readings of each segment one after the other.
//! Read as one stream, every second reading of a data segment would be a
//! retransmission and the second reading of its SYN a retried SYN.

use alloc::vec::Vec;

use crate::link::LINKTYPE_ETHERNET;
use crate::pcapng::{write_with_options, ByteOrder, PacketSpec};
use crate::Dissection;

const OPENER: [u8; 4] = [10, 0, 0, 1];
const ACCEPTOR: [u8; 4] = [10, 0, 0, 2];
const OPENER_PORT: u16 = 40_000;
const ACCEPTOR_PORT: u16 = 7447;

/// One segment of the connection.
#[derive(Clone, Copy)]
struct Wire {
    from_opener: bool,
    seq: u32,
    ack: u32,
    flags: u8,
    payload: &'static [u8],
}

/// The connection: the handshake, a data segment each way and the
/// acknowledgement of each. Seven segments, four of them the opener's; its
/// opener sends `hello` and its acceptor `world!`.
const CONNECTION: [Wire; 7] = [
    Wire {
        from_opener: true,
        seq: 1000,
        ack: 0,
        flags: 0x02,
        payload: b"",
    },
    Wire {
        from_opener: false,
        seq: 5000,
        ack: 1001,
        flags: 0x12,
        payload: b"",
    },
    Wire {
        from_opener: true,
        seq: 1001,
        ack: 5001,
        flags: 0x10,
        payload: b"",
    },
    Wire {
        from_opener: true,
        seq: 1001,
        ack: 5001,
        flags: 0x18,
        payload: b"hello",
    },
    Wire {
        from_opener: false,
        seq: 5001,
        ack: 1006,
        flags: 0x10,
        payload: b"",
    },
    Wire {
        from_opener: false,
        seq: 5001,
        ack: 1006,
        flags: 0x18,
        payload: b"world!",
    },
    Wire {
        from_opener: true,
        seq: 1006,
        ack: 5007,
        flags: 0x10,
        payload: b"",
    },
];

/// The SYN and the opener's data segment, in [`CONNECTION`].
const SYN: usize = 0;
const HELLO: usize = 3;

/// An Ethernet/IPv4/TCP frame of `w`.
fn frame(w: &Wire) -> Vec<u8> {
    let (src, sport, dst, dport) = if w.from_opener {
        (OPENER, OPENER_PORT, ACCEPTOR, ACCEPTOR_PORT)
    } else {
        (ACCEPTOR, ACCEPTOR_PORT, OPENER, OPENER_PORT)
    };
    let mut tcp = Vec::new();
    tcp.extend_from_slice(&sport.to_be_bytes());
    tcp.extend_from_slice(&dport.to_be_bytes());
    tcp.extend_from_slice(&w.seq.to_be_bytes());
    tcp.extend_from_slice(&w.ack.to_be_bytes());
    tcp.push(5 << 4);
    tcp.push(w.flags);
    tcp.extend_from_slice(&502u16.to_be_bytes());
    tcp.extend_from_slice(&[0, 0, 0, 0]);
    tcp.extend_from_slice(w.payload);
    let mut ip = alloc::vec![0x45u8, 0];
    ip.extend_from_slice(&((20 + tcp.len()) as u16).to_be_bytes());
    ip.extend_from_slice(&[0, 0, 0, 0, 64, 6, 0, 0]);
    ip.extend_from_slice(&src);
    ip.extend_from_slice(&dst);
    let sum = ip
        .as_chunks::<2>()
        .0
        .iter()
        .map(|word| u32::from(u16::from_be_bytes(*word)))
        .sum::<u32>();
    let folded = (sum & 0xffff) + (sum >> 16);
    let checksum = !(((folded & 0xffff) + (folded >> 16)) as u16);
    ip[10..12].copy_from_slice(&checksum.to_be_bytes());
    ip.extend_from_slice(&tcp);
    let mut eth = alloc::vec![0u8; 12];
    eth.extend_from_slice(&[0x08, 0x00]);
    eth.extend_from_slice(&ip);
    eth
}

/// A pcapng of `interfaces` Ethernet interfaces holding `readings`, each a
/// segment of [`CONNECTION`] and the interface it was read off, in order, a
/// millisecond apart.
fn capture(interfaces: usize, readings: &[(usize, u32)]) -> Vec<u8> {
    let frames: Vec<Vec<u8>> = readings
        .iter()
        .map(|(segment, _)| frame(&CONNECTION[*segment]))
        .collect();
    let packets: Vec<PacketSpec<'_>> = readings
        .iter()
        .zip(&frames)
        .enumerate()
        .map(|(k, ((_, interface), data))| PacketSpec {
            interface: *interface,
            ticks: 1_000_000 + 1_000 * k as u64,
            data: data.as_slice(),
            options: &[],
        })
        .collect();
    let declared = alloc::vec![(LINKTYPE_ETHERNET, 6u8); interfaces];
    write_with_options(ByteOrder::Little, &declared, &packets)
}

/// Every segment of [`CONNECTION`] read off interface 0, then off interface
/// 1, segment by segment; and before each of `again`'s next segment, that
/// segment read again off interface 0 and then off interface 1.
fn on_two(again: &[usize]) -> Vec<(usize, u32)> {
    let mut readings = Vec::new();
    for segment in 0..CONNECTION.len() {
        readings.extend([(segment, 0), (segment, 1)]);
        if again.contains(&segment) {
            readings.extend([(segment, 0), (segment, 1)]);
        }
    }
    readings
}

/// What a dissection of one of these captures says about the connection, the
/// opener's direction first.
#[derive(Debug, PartialEq, Eq)]
struct Read {
    health_retransmits: usize,
    syns: u32,
    /// The assemblers' retransmissions, per direction.
    resent: [usize; 2],
    /// The connection facts' retransmissions of every kind, per direction.
    retransmits: [u64; 2],
    folded: [u64; 2],
    /// Each direction's stream length.
    bytes: [usize; 2],
}

fn read(capture: &[u8]) -> Read {
    let d = Dissection::from_capture(capture).expect("the capture reads");
    assert_eq!(
        d.flows().len(),
        1,
        "one connection, whatever it was read off"
    );
    let flow = &d.flows()[0];
    let facts = flow.ingest.tcp_facts();
    assert_eq!(facts.attempts().len(), 1);
    let attempt = &facts.attempts()[0];
    let order = if attempt.opener_is_a { [0, 1] } else { [1, 0] };
    let streams = [&flow.low_to_high, &flow.high_to_low];
    let halves = facts.halves();
    Read {
        health_retransmits: d.health().retransmits,
        syns: attempt.syns,
        resent: order.map(|i| streams[i].retransmits()),
        retransmits: order.map(|i| halves[i].retransmits.iter().sum()),
        folded: order.map(|i| halves[i].folded_copies),
        bytes: order.map(|i| streams[i].len()),
    }
}

/// The control: the connection read off one interface counts nothing.
#[test]
fn a_connection_read_off_one_interface_counts_no_retransmission() {
    let once: Vec<(usize, u32)> = (0..CONNECTION.len()).map(|k| (k, 0)).collect();
    assert_eq!(
        read(&capture(1, &once)),
        Read {
            health_retransmits: 0,
            syns: 1,
            resent: [0, 0],
            retransmits: [0, 0],
            folded: [0, 0],
            bytes: [5, 6],
        }
    );
}

/// The same connection read off two interfaces reads as the control does,
/// with every second reading counted as a folded copy.
#[test]
fn a_connection_read_off_two_interfaces_folds_its_copies() {
    assert_eq!(
        read(&capture(2, &on_two(&[]))),
        Read {
            health_retransmits: 0,
            syns: 1,
            resent: [0, 0],
            retransmits: [0, 0],
            folded: [4, 3],
            bytes: [5, 6],
        }
    );
}

/// A SYN and a data segment read again off the interface that read them
/// first are a retried SYN and a retransmission, and their own readings off
/// the second interface fold.
#[test]
fn a_segment_read_again_off_the_same_interface_is_a_retransmission() {
    assert_eq!(
        read(&capture(2, &on_two(&[SYN, HELLO]))),
        Read {
            health_retransmits: 1,
            syns: 2,
            resent: [1, 0],
            retransmits: [1, 0],
            folded: [6, 3],
            bytes: [5, 6],
        }
    );
}

/// The field document says how many copies each direction folded, and how
/// many segments it gave up remembering while a copy could still come.
#[cfg(feature = "dissect")]
#[test]
fn the_field_document_counts_the_folded_copies() {
    let field_document = |capture: &[u8]| {
        let d = Dissection::from_capture(capture).expect("the capture reads");
        crate::fields_json::fields_json(&d, capture, None, None)
    };
    let once: Vec<(usize, u32)> = (0..CONNECTION.len()).map(|k| (k, 0)).collect();
    let doc = field_document(&capture(1, &once));
    assert_eq!(doc.matches("\"folded_copies\":0").count(), 2, "{doc}");
    assert_eq!(doc.matches("\"copies_given_up\":0").count(), 2, "{doc}");
    let doc = field_document(&capture(2, &on_two(&[])));
    assert_eq!(doc.matches("\"copies_given_up\":0").count(), 2, "{doc}");
    for key in ["\"folded_copies\":4", "\"folded_copies\":3", "\"syns\":1"] {
        assert_eq!(doc.matches(key).count(), 1, "{key}: {doc}");
    }
    let unresent = concat!(
        "\"retransmits\":{\"timeout\":0,\"fast\":0,\"spurious\":0,\"probe\":0,",
        "\"events\":[],",
        "\"dsacked\":{\"timeout\":0,\"fast\":0,\"spurious\":0,\"probe\":0}}"
    );
    assert_eq!(doc.matches(unresent).count(), 2, "{doc}");
}
