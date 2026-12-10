// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The interfaces a flow keeps for its packets stay within what its ceilings
//! let it hold: a flow captured on two taps, read off each in turn, keeps a
//! stretch for each packet anything it holds names, and no more, whatever
//! number of packets went by.

use crate::capture_time::TsResolution;
use crate::ip_facts::PacketInterface;
use crate::link::LINKTYPE_ETHERNET;
use crate::{Dissection, DissectionLimits};
use wz_session_core::passive::Direction;

/// Packets pushed in each case, read off the two taps in turn.
const PACKETS: usize = 200;

/// The message ceiling of a flow in the bounded cases.
const HELD: usize = 4;

/// The tap packet `packet` was read off: interface 0 for an even one, 1 for
/// an odd one.
fn tap(packet: usize) -> PacketInterface {
    PacketInterface {
        section: 0,
        id: (packet % 2) as u32,
        resolution: TsResolution::MICROS,
    }
}

fn limited(frames_per_flow: Option<usize>) -> Dissection {
    Dissection::with_limits(DissectionLimits {
        frames_per_flow,
        ..DissectionLimits::default()
    })
}

/// `PACKETS` datagrams carrying `payload` from 10.0.0.1:40001 to the zenoh
/// port, each read off its tap.
fn datagrams(d: &mut Dissection, payload: &[u8]) {
    for packet in 0..PACKETS {
        let bytes =
            crate::datagram_tests::udp_packet([10, 0, 0, 1], 40001, [10, 0, 0, 2], 7447, payload);
        d.push_packet_read_off(
            LINKTYPE_ETHERNET,
            packet,
            tap(packet),
            Some(packet as u64 * 1_000),
            &bytes,
        );
    }
}

/// A length-prefixed KeepAlive of a TCP direction.
const KEEP_ALIVE: [u8; 3] = [1, 0, wz_session_core::wire_const::T_MID_KEEP_ALIVE];

/// `PACKETS` segments of one TCP direction, a [`KEEP_ALIVE`] each, each read
/// off its tap.
fn segments(d: &mut Dissection) {
    let message = KEEP_ALIVE;
    for packet in 0..PACKETS {
        let seq = 1_000 + (packet * message.len()) as u32;
        let bytes = crate::datagram_tests::tcp_packet(seq, &message);
        d.push_packet_read_off(
            LINKTYPE_ETHERNET,
            packet,
            tap(packet),
            Some(packet as u64 * 1_000),
            &bytes,
        );
    }
}

/// A datagram flow under a message ceiling keeps the interfaces of the
/// packets its held messages came in and the one being read, and each held
/// message still names its own tap.
#[test]
fn a_datagram_flow_on_two_taps_keeps_the_interfaces_of_what_it_holds() {
    let mut d = limited(Some(HELD));
    datagrams(&mut d, &[wz_session_core::wire_const::T_MID_KEEP_ALIVE]);
    let flow = &d.datagram_flows()[0];
    let held: alloc::vec::Vec<usize> = flow
        .frames()
        .heads_from(0)
        .map(|head| head.stream_offset)
        .collect();
    assert_eq!(
        held.len(),
        HELD,
        "the ceiling must bite, or this proves nothing"
    );
    let runs = &flow.ingest.ip_facts().read_off()[0];
    assert!(
        runs.stretches() <= HELD + 1,
        "{} stretches kept for {HELD} messages held",
        runs.stretches()
    );
    for packet in held {
        assert_eq!(runs.at(packet as u64), Some(tap(packet)), "packet {packet}");
    }
}

/// THE CONTROL: with no ceiling every message is held, and so is every
/// packet's interface: the bound is what the flow holds.
#[test]
fn without_a_ceiling_a_datagram_flow_keeps_every_interface_it_holds_a_message_of() {
    let mut d = limited(None);
    datagrams(&mut d, &[wz_session_core::wire_const::T_MID_KEEP_ALIVE]);
    let flow = &d.datagram_flows()[0];
    assert_eq!(flow.frames().heads_from(0).count(), PACKETS);
    assert_eq!(flow.ingest.ip_facts().read_off()[0].stretches(), PACKETS);
}

/// A flow that holds nothing (datagrams with no payload) keeps the interface
/// of the packet being read and of the one before it, with no ceiling at all.
#[test]
fn a_flow_that_holds_nothing_keeps_no_interface_of_a_packet_gone_by() {
    let mut d = limited(None);
    datagrams(&mut d, &[]);
    let flow = &d.datagram_flows()[0];
    assert_eq!(flow.frames().heads_from(0).count(), 0);
    let runs = &flow.ingest.ip_facts().read_off()[0];
    assert!(runs.stretches() <= 2, "{} stretches", runs.stretches());
    assert_eq!(
        runs.at(PACKETS as u64 - 1),
        Some(tap(PACKETS - 1)),
        "the last packet's own"
    );
}

/// A TCP direction under a message and a byte ceiling keeps the interfaces of
/// the packets whose bytes it still holds, and each held message names its tap.
/// The byte ceiling is stated because a message ceiling alone lets go of the
/// bytes behind it only once they are many (`STREAM_RELEASE_SLACK`).
#[test]
fn a_stream_on_two_taps_keeps_the_interfaces_of_the_bytes_it_holds() {
    let mut d = Dissection::with_limits(DissectionLimits {
        frames_per_flow: Some(HELD),
        stream_bytes_per_direction: Some(HELD * KEEP_ALIVE.len()),
        ..DissectionLimits::default()
    });
    segments(&mut d);
    let flow = &d.flows()[0];
    let held: alloc::vec::Vec<usize> = flow
        .frames()
        .heads_from(0)
        .map(|head| head.stream_offset)
        .collect();
    assert_eq!(
        held.len(),
        HELD,
        "the ceiling must bite, or this proves nothing"
    );
    let runs = &flow.ingest.ip_facts().read_off()[0];
    assert!(
        runs.stretches() <= HELD + 2,
        "{} stretches kept for {HELD} messages held",
        runs.stretches()
    );
    for offset in held {
        let packet = flow
            .packet_for(Direction::A, offset)
            .expect("a held message's bytes are held");
        assert_eq!(runs.at(packet as u64), Some(tap(packet)), "packet {packet}");
    }
}

/// THE CONTROL: the same stream with no ceiling holds every byte, and every
/// packet's interface with it.
#[test]
fn without_a_ceiling_a_stream_keeps_every_interface_it_holds_bytes_of() {
    let mut d = limited(None);
    segments(&mut d);
    let flow = &d.flows()[0];
    assert_eq!(flow.frames().heads_from(0).count(), PACKETS);
    assert_eq!(flow.ingest.ip_facts().read_off()[0].stretches(), PACKETS);
}
