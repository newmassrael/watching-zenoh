// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What letting go of a capture's oldest containers costs, and what it leaves.
//!
//! The messages of a container that is gone were read when they arrived. Letting go
//! of them reads again only what the rows after them are read by, the keys they
//! declared: the cost is held here by how often the container is asked for its
//! bytes, which a message read again does once. A ceiling that takes messages as new
//! ones arrive is held to the same.

use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicUsize, Ordering};

use crate::datagram_tests::{frame_carrying, push, sender_space, tcp_packet, udp_packet};
use crate::exchange::tests::declare_kexpr;
use crate::link::LINKTYPE_ETHERNET;
use crate::selection_since_tests::framed;
use crate::{CaptureCursor, Dissection, DissectionLimits, LentCapture};

/// A container that counts how often it is asked for its bytes.
#[derive(Debug)]
struct Counted {
    bytes: Vec<u8>,
    asked: AtomicUsize,
}

impl LentCapture for Counted {
    fn bytes(&self) -> &[u8] {
        self.asked.fetch_add(1, Ordering::Relaxed);
        &self.bytes
    }
}

/// What carries the messages.
#[derive(Debug, Clone, Copy)]
enum Link {
    Datagrams,
    Stream,
}

const LINKS: [Link; 2] = [Link::Datagrams, Link::Stream];

/// A capture of `messages` on `link`, one to a packet, read out of containers
/// that count and hold `each` packets.
fn read(link: Link, messages: &[Vec<u8>], each: usize) -> (Dissection, Vec<Arc<Counted>>) {
    let (d, containers) = read_within(DissectionLimits::default(), link, messages, each);
    let held: usize = d.message_lists().map(|(_, list)| list.len()).sum();
    assert_eq!(held, messages.len(), "{link:?}: a message to a packet");
    (d, containers)
}

/// [`read`] into a dissection held to `limits`.
fn read_within(
    limits: DissectionLimits,
    link: Link,
    messages: &[Vec<u8>],
    each: usize,
) -> (Dissection, Vec<Arc<Counted>>) {
    let mut seq = 1_000;
    let packets: Vec<Vec<u8>> = messages
        .iter()
        .map(|message| match link {
            Link::Datagrams => udp_packet([10, 0, 0, 1], 43210, [10, 0, 0, 2], 7447, message),
            Link::Stream => {
                let unit = framed(message);
                let at = seq;
                seq += unit.len() as u32;
                tcp_packet(at, &unit)
            }
        })
        .collect();
    let packets: Vec<(u32, u32, &[u8])> = packets
        .iter()
        .zip(0..)
        .map(|(packet, micros)| (1, micros, packet.as_slice()))
        .collect();
    let mut d = Dissection::with_limits(limits);
    let mut cursor = CaptureCursor::new();
    let mut containers = Vec::new();
    for held in packets.chunks(each) {
        if !containers.is_empty() {
            cursor = cursor.next_container(d.next_packet_index());
        }
        let container = Arc::new(Counted {
            bytes: crate::pcap::write(LINKTYPE_ETHERNET, held),
            asked: AtomicUsize::new(0),
        });
        let read = d
            .follow_lent(&mut cursor, container.clone())
            .expect("a capture");
        assert_eq!(read, held.len(), "{link:?}");
        containers.push(container);
    }
    (d, containers)
}

/// `count` messages, every `declaring`-th of which declares a key and the others
/// of which publish under one.
fn messages(count: usize, declaring: usize) -> Vec<Vec<u8>> {
    let message = |k: usize| match k % declaring {
        0 => declare_kexpr(7 + (k % 5) as u64, &format!("demo/{k}")),
        _ => push(sender_space(7, None), &[k as u8; 40]),
    };
    (0..count).map(|k| frame_carrying(&message(k))).collect()
}

/// The keys the rows that are gone declared, as a reader that had not reached them
/// is told.
fn declared(d: &Dissection) -> String {
    let logs = d.taken_ids().map(|taken| taken.declarations_from(0));
    format!("{:?}", logs.collect::<Vec<_>>())
}

#[test]
fn letting_go_reads_the_messages_that_declared_and_no_other() {
    for link in LINKS {
        for (count, declaring) in [(60, 1_000), (600, 1_000), (600, 10), (600, 1)] {
            let (mut d, containers) = read(link, &messages(count, declaring), count);
            let container = &containers[0];
            let before = container.asked.load(Ordering::Relaxed);
            let went = d.release_containers(1, count - 1);
            let asked = container.asked.load(Ordering::Relaxed) - before;
            assert_eq!(went.messages, count as u64 - 1, "{link:?}");
            let said = (0..count - 1).filter(|k| k % declaring == 0).count();
            assert_eq!(
                asked, said,
                "{link:?}: {count} messages, one in {declaring}"
            );
        }
    }
}

/// Letting go of the containers one at a time leaves what letting go of all of them
/// at once does: the messages, what was counted of them, and the keys declared.
#[test]
fn letting_go_step_by_step_leaves_what_one_call_leaves() {
    const EACH: usize = 7;
    let sent = messages(12 * EACH, 4);
    for link in LINKS {
        for last in 1..12 {
            let (mut at_once, _) = read(link, &sent, EACH);
            at_once.release_containers(last, last * EACH);
            let (mut in_steps, _) = read(link, &sent, EACH);
            for below in 1..=last {
                let went = in_steps.release_containers(below, below * EACH);
                assert_eq!(went.messages, EACH as u64, "{link:?}: step {below}");
            }
            let what = format!("{link:?}: up to {last}");
            assert_eq!(
                in_steps.containers_released(),
                at_once.containers_released(),
                "{what}"
            );
            assert_eq!(declared(&in_steps), declared(&at_once), "{what}");
            assert_eq!(
                in_steps.drops(),
                crate::DissectionDrops::default(),
                "{what}"
            );
            let rows = |d: &Dissection| -> Vec<String> {
                let lists = d.message_lists().map(|(_, list)| list);
                let rows = lists.flat_map(|list| {
                    let rows = list.iter().map(|row| format!("{:?}", *row));
                    rows.collect::<Vec<_>>()
                });
                rows.collect()
            };
            let held = rows(&at_once);
            assert_eq!(held.len(), sent.len() - last * EACH, "{what}");
            assert_eq!(rows(&in_steps), held, "{what}");
        }
    }
}

/// A ceiling that takes the oldest message as each new one arrives reads again the
/// messages that declared, a packet of several once, and counts what it took by kind.
#[test]
fn a_ceiling_reads_the_messages_that_declared_and_no_other() {
    let total = DissectionLimits {
        frames_total: Some(1),
        ..DissectionLimits::default()
    };
    let per_flow = DissectionLimits {
        frames_per_flow: Some(1),
        ..DissectionLimits::default()
    };
    let several: Vec<Vec<u8>> = messages(180, 1)
        .chunks(3)
        .map(|three| three.concat())
        .collect();
    for link in LINKS {
        for (name, sent, rows, read_again) in [
            ("publications", messages(600, 1_000), 600, 1),
            ("one in ten", messages(600, 10), 600, 60),
            ("three declarations to a packet", several.clone(), 180, 60),
        ] {
            let (_, whole) = read_within(DissectionLimits::default(), link, &sent, sent.len());
            let to_read = whole[0].asked.load(Ordering::Relaxed);
            for limits in [total, per_flow] {
                let (d, containers) = read_within(limits, link, &sent, sent.len());
                let what = format!("{link:?}: {name}");
                let held: usize = d.message_lists().map(|(_, list)| list.len()).sum();
                assert_eq!(held, 1, "{what}");
                assert_eq!(d.drops().frames, rows - 1, "{what}");
                let census = d.dropped_frame_census();
                assert_eq!(
                    (census.frame(), census.total()),
                    (rows - 1, rows - 1),
                    "{what}"
                );
                let asked = containers[0].asked.load(Ordering::Relaxed) - to_read;
                assert_eq!(asked, read_again, "{what}");
            }
        }
    }
}
