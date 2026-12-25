// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A LIVE STEP READS THE PACKETS THAT ARRIVED, and not the capture before them.
//!
//! What is counted is how far into the container the walks of a step go
//! ([`crate::container_reads`]), over the two calls a step is: the container
//! followed, and the rows after the cursor asked for. The same packets arrive
//! after a short capture and after a long one, and the count is the same.

use alloc::string::String;
use alloc::vec::Vec;

use crate::container_reads::during;
use crate::e2e_row_tests::{Link, Wire, LINKS};
use crate::fields_json::{
    fields_json_since_coordinated, fields_json_since_remembering, FieldsMemory, Since,
};
use crate::link::LINKTYPE_ETHERNET;
use crate::window_tests::Numbered;
use crate::{CaptureCursor, Dissection};

/// How many packets a step brings.
const STEP: usize = 8;

/// `count` packets of one size, each a message of its own.
fn packets(link: Link, count: usize) -> Vec<Vec<u8>> {
    let mut wire = Wire::new(link, false);
    for _ in 0..count {
        wire.put(true, None, "demo/a", b"payload");
    }
    crate::pcap::parse(&wire.file())
        .expect("the fixture's file reads")
        .packets
        .into_iter()
        .map(|p| p.data)
        .collect()
}

#[derive(Clone, Copy, Debug)]
enum Format {
    Classic,
    Pcapng,
}

/// `packets` as one file, or as two joined end to end where `joined_at` says
/// the second begins.
fn container(format: Format, packets: &[Vec<u8>], joined_at: Option<usize>) -> Vec<u8> {
    let file = |packets: &[Vec<u8>]| match format {
        Format::Classic => {
            let records: Vec<(u32, u32, &[u8])> =
                packets.iter().map(|p| (1, 0, p.as_slice())).collect();
            crate::pcap::write(LINKTYPE_ETHERNET, &records)
        }
        Format::Pcapng => {
            let blocks: Vec<(u32, u64, &[u8])> =
                packets.iter().map(|p| (0, 1, p.as_slice())).collect();
            crate::pcapng::write(&[(LINKTYPE_ETHERNET, 6)], &blocks)
        }
    };
    match joined_at {
        Some(at) if packets.len() > at => {
            let mut both = file(&packets[..at]);
            both.extend(file(&packets[at..]));
            both
        }
        _ => file(packets),
    }
}

fn since(after: usize, through: usize) -> Since {
    Since {
        after_seq: after as u64,
        through_seq: through as u64,
    }
}

fn document(d: &Dissection, capture: &[u8], since: Since, memory: &mut FieldsMemory) -> String {
    fields_json_since_remembering(d, capture, None, "", &Numbered, since, memory)
}

/// A step that brings the same packets goes over the same bytes of the
/// container after a capture four times as long, whichever format it is and
/// whether or not the step opens another section; and its document is the one a
/// reader that keeps nothing writes, the sections and the interfaces among it.
#[test]
fn a_step_goes_over_the_bytes_that_arrived_however_long_the_capture_is() {
    // Both stand at one place in a chunk of the second read, which is read from
    // its first packet.
    let lengths = [2 * 256 + 40, 8 * 256 + 40];
    for link in LINKS {
        let all = packets(link, lengths[1] + STEP);
        for format in [Format::Classic, Format::Pcapng] {
            for joined in [false, true] {
                let went_over = lengths.map(|held| {
                    let joined_at = joined.then_some(held);
                    let before = container(format, &all[..held], joined_at);
                    let after = container(format, &all[..held + STEP], joined_at);
                    let mut d = Dissection::new();
                    let mut cursor = CaptureCursor::new();
                    let mut memory = FieldsMemory::new();
                    d.follow_container(&mut cursor, &before)
                        .expect("the capture reads");
                    let _ = document(&d, &before, since(0, held), &mut memory);

                    let window = since(held, held + STEP);
                    let (step, bytes) = during(|| {
                        d.follow_container(&mut cursor, &after)
                            .expect("the capture reads");
                        document(&d, &after, window, &mut memory)
                    });
                    assert_eq!(
                        step,
                        fields_json_since_coordinated(&d, &after, None, &Numbered, window),
                        "{link:?} {format:?} joined: {joined}, after {held} packets"
                    );
                    assert_eq!(
                        step.matches("\"section_first_packet\"").count(),
                        1 + usize::from(joined),
                        "{step}"
                    );
                    assert_eq!(
                        d.described_interfaces(),
                        Dissection::from_capture(&after)
                            .expect("the capture reads")
                            .described_interfaces(),
                    );
                    assert!(bytes > 0, "the step's packets were read");
                    bytes
                });
                assert_eq!(
                    went_over[0], went_over[1],
                    "{link:?} {format:?} joined: {joined}"
                );
            }
        }
    }
}

/// A container that stops reading part way lists what it described before the
/// stop, and a later call does not go over those bytes again.
#[test]
fn a_container_that_stopped_reading_is_not_gone_over_again() {
    let all = packets(Link::Udp, 20);
    let mut capture = container(Format::Pcapng, &all, None);
    let whole_blocks = capture.len();
    // A block that claims a length no block has.
    capture.extend_from_slice(&6u32.to_le_bytes());
    capture.extend_from_slice(&13u32.to_le_bytes());
    capture.extend_from_slice(&[0; 32]);

    let mut d = Dissection::new();
    d.follow_container(&mut CaptureCursor::new(), &capture)
        .expect_err("the block is refused");
    let mut memory = FieldsMemory::new();
    let window = since(0, all.len());
    let (first, bytes) = during(|| document(&d, &capture, window, &mut memory));
    assert_eq!(bytes, whole_blocks, "every whole block, once");
    assert!(first.contains("\"capture_reread\":false"), "{first}");
    assert!(first.contains("\"section_first_packet\":0"), "{first}");

    capture.extend_from_slice(&[0; 64]);
    let (second, bytes) = during(|| document(&d, &capture, window, &mut memory));
    assert_eq!(bytes, 0, "nothing arrived that could be read");
    assert_eq!(second, first);
}
