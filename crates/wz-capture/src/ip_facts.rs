// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! WHAT THE IP HEADERS AND THE FRAMES OF ONE FLOW SAID, direction by
//! direction: the facts beside the transport that tell a middlebox's packet
//! from the peer's, one interface's or VLAN's traffic from another's, and a
//! capture's own artefacts from the network's.
//!
//! * The TTL (or hop limit) of every packet, as its range, and of every TCP
//!   segment that carried RST apart: a reset whose TTL is not the peer's was
//!   sent by something between the two.
//! * The VLAN ids and the capture interfaces the direction's packets were read
//!   off, a few of each.
//! * Each packet's IP and transport checksum verdict, counted: per flow and per
//!   direction, which the capture-wide counts cannot place.
//! * How many datagrams arrived as IP fragments and were reassembled, and how
//!   many packets stated an IP length over 1500 bytes, the Ethernet MTU: a
//!   capture taken on the sending host before segmentation offload cut them.
//!
//! Counted at ingest, as the other per-flow facts are, so a retention ceiling
//! does not move them.

use alloc::collections::VecDeque;
use alloc::vec::Vec;

use crate::capture_time::TsResolution;
use crate::link::{Checksums, IpFacts, TransportChecksum};

/// How many distinct VLAN ids, and how many interfaces, one direction keeps.
pub const IDS_HELD: usize = 4;

/// The Ethernet MTU a stated IP length is compared with.
pub const ETHERNET_MTU: u32 = 1500;

/// The smallest and the largest of the values seen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Range {
    /// The smallest.
    pub min: u8,
    /// The largest.
    pub max: u8,
}

impl Range {
    fn widen(range: &mut Option<Range>, value: u8) {
        *range = Some(match *range {
            Some(r) => Range {
                min: r.min.min(value),
                max: r.max.max(value),
            },
            None => Range {
                min: value,
                max: value,
            },
        });
    }
}

/// Distinct ids in order of first sight, up to [`IDS_HELD`], and whether more
/// were seen.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ids {
    /// The ids held.
    pub held: Vec<u32>,
    /// A further id was seen and not held.
    pub more: bool,
}

impl Ids {
    fn observe(&mut self, id: u32) {
        if self.held.contains(&id) {
            return;
        }
        if self.held.len() < IDS_HELD {
            self.held.push(id);
        } else {
            self.more = true;
        }
    }
}

/// What one direction of a flow's packets said.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HalfFacts {
    /// Packets counted.
    pub packets: u64,
    /// The TTL range over the packets that had an IP header read whole.
    pub ttl: Option<Range>,
    /// The TTL range over the TCP segments that carried RST.
    pub rst_ttl: Option<Range>,
    /// The VLAN ids of the outermost tags.
    pub vlans: Ids,
    /// The capture interfaces.
    pub interfaces: Ids,
    /// IP header checksums: verified, failed, absent (IPv6 has none).
    pub ip_checksum: [u64; 3],
    /// Transport checksums: verified, failed, absent, left to an offload.
    pub transport_checksum: [u64; 4],
    /// Datagrams reassembled from IP fragments.
    pub reassembled: u64,
    /// Packets whose IP header stated a length over [`ETHERNET_MTU`].
    pub over_mtu: u64,
}

impl HalfFacts {
    fn observe(&mut self, ip: &IpFacts, checksums: &Checksums, rst: bool) {
        self.packets += 1;
        if let Some(ttl) = ip.ttl {
            Range::widen(&mut self.ttl, ttl);
            if rst {
                Range::widen(&mut self.rst_ttl, ttl);
            }
        }
        if let Some(vlan) = ip.vlan {
            self.vlans.observe(u32::from(vlan));
        }
        if let Some(interface) = ip.interface {
            self.interfaces.observe(interface.id);
        }
        self.ip_checksum[match checksums.ip {
            Some(true) => 0,
            Some(false) => 1,
            None => 2,
        }] += 1;
        self.transport_checksum[match checksums.transport {
            Some(TransportChecksum::Valid) => 0,
            Some(TransportChecksum::Invalid) => 1,
            None => 2,
            Some(TransportChecksum::Partial) => 3,
        }] += 1;
        if ip.reassembled {
            self.reassembled += 1;
        }
        if ip.stated_len.is_some_and(|len| len > ETHERNET_MTU) {
            self.over_mtu += 1;
        }
    }
}

/// THE INTERFACE ONE PACKET WAS READ OFF, as the capture names it: the
/// section and the id within it (ids restart in each pcapng section), and the
/// resolution of the clock that stamped the packet there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PacketInterface {
    /// The section, counted from 0 as [`crate::CapturedFrame::section`] counts.
    pub section: u32,
    /// The interface id within the section.
    pub id: u32,
    /// The resolution of the interface's clock.
    pub resolution: TsResolution,
}

/// THE INTERFACE EACH PACKET OF ONE DIRECTION WAS READ OFF, by packet number:
/// the packet each stretch of packets read off one interface begins at, a
/// stretch ending where the next begins. A direction read off one interface
/// holds one entry however long it runs, and one read off two in turn holds an
/// entry for each turn.
///
/// Asked only about packets the direction was read off: a number between two
/// of them, which belongs to another flow or another direction, reads as the
/// stretch before it, and is never asked.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InterfaceRuns {
    /// `(first packet, interface)` of each stretch, in packet order.
    runs: VecDeque<(u64, PacketInterface)>,
}

impl InterfaceRuns {
    /// The packet `packet` was read off `interface`. A packet earlier than
    /// one already noted (a caller that numbers packets out of order) splits
    /// the stretch it falls in, so the packets after it keep their interface.
    fn note(&mut self, packet: u64, interface: PacketInterface) {
        let at = self.runs.partition_point(|(from, _)| *from <= packet);
        let before = at.checked_sub(1).map(|i| self.runs[i]);
        match before {
            Some((_, held)) if held == interface => {}
            Some((from, held)) => {
                let after = packet.saturating_add(1);
                if self.runs.get(at).is_some_and(|(next, _)| *next > after) {
                    self.runs.insert(at, (after, held));
                }
                if from == packet {
                    self.runs[at - 1].1 = interface;
                } else {
                    self.runs.insert(at, (packet, interface));
                }
            }
            None => self.runs.insert(at, (packet, interface)),
        }
    }

    /// The interface the packet `packet` was read off, or `None` for a packet
    /// before every stretch held (never noted, or let go of).
    pub fn at(&self, packet: u64) -> Option<PacketInterface> {
        let at = self.runs.partition_point(|(from, _)| *from <= packet);
        Some(self.runs.get(at.checked_sub(1)?)?.1)
    }

    /// Let go of the stretches that end before packet `packet`, keeping the
    /// one it is in.
    fn release_before(&mut self, packet: u64) {
        while self.runs.get(1).is_some_and(|(from, _)| *from <= packet) {
            let _ = self.runs.pop_front();
        }
    }

    /// Bytes the stretches hold on the heap.
    fn allocated_bytes(&self) -> usize {
        wz_session_core::heap_account::vec_deque_bytes(&self.runs)
    }

    /// How many stretches are held.
    #[cfg(test)]
    pub(crate) fn stretches(&self) -> usize {
        self.runs.len()
    }
}

/// Both directions of a flow, `A` then `B`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FlowFacts {
    halves: [HalfFacts; 2],
    /// The interface each packet of each direction was read off, `A` then
    /// `B`: what a row's `first_byte` names and a selector's `iface` term
    /// reads, by the packet the row's first byte came in.
    read_off: [InterfaceRuns; 2],
}

impl FlowFacts {
    /// One packet of the flow, the packet numbered `packet`, travelling
    /// `a_to_b` or not.
    pub fn observe(
        &mut self,
        a_to_b: bool,
        packet: u64,
        ip: &IpFacts,
        checksums: &Checksums,
        rst: bool,
    ) {
        let direction = usize::from(!a_to_b);
        self.halves[direction].observe(ip, checksums, rst);
        if let Some(interface) = ip.interface {
            self.read_off[direction].note(packet, interface);
        }
    }

    /// Direction `A`'s facts, then `B`'s.
    pub fn halves(&self) -> &[HalfFacts; 2] {
        &self.halves
    }

    /// The interface each packet of direction `A`, then `B`, was read off.
    pub fn read_off(&self) -> &[InterfaceRuns; 2] {
        &self.read_off
    }

    /// Let go of what is kept of the interfaces of the packets numbered below
    /// `packet`, as a release of the flow's packets lets go of the rest.
    pub(crate) fn release_before(&mut self, packet: u64) {
        for runs in &mut self.read_off {
            runs.release_before(packet);
        }
    }

    /// Bytes the facts hold on the heap that grow with the packets: the
    /// stretches of interfaces.
    pub(crate) fn allocated_bytes(&self) -> usize {
        self.read_off
            .iter()
            .map(InterfaceRuns::allocated_bytes)
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::datagram_tests::{fill_ipv4_checksum, fill_tcp_checksum};
    use crate::link::LINKTYPE_ETHERNET;

    const LOW: [u8; 4] = [10, 0, 0, 1];
    const HIGH: [u8; 4] = [10, 0, 0, 2];

    fn facts(ttl: u8, vlan: Option<u16>, interface: u32, len: u32) -> IpFacts {
        IpFacts {
            ttl: Some(ttl),
            stated_len: Some(len),
            vlan,
            interface: Some(on(0, interface)),
            reassembled: false,
        }
    }

    /// Interface `id` of section `section`, on a microsecond clock.
    fn on(section: u32, id: u32) -> PacketInterface {
        PacketInterface {
            section,
            id,
            resolution: TsResolution::MICROS,
        }
    }

    fn checks(ip: Option<bool>, transport: Option<TransportChecksum>) -> Checksums {
        Checksums {
            ip,
            transport,
            tunnel: None,
        }
    }

    #[test]
    fn a_direction_keeps_its_ranges_ids_verdicts_and_counts() {
        let mut f = FlowFacts::default();
        let ok = checks(Some(true), Some(TransportChecksum::Valid));
        f.observe(true, 0, &facts(64, Some(10), 0, 100), &ok, false);
        f.observe(true, 1, &facts(63, Some(10), 1, 9000), &ok, false);
        f.observe(
            true,
            2,
            &facts(250, None, 0, 40),
            &checks(Some(false), Some(TransportChecksum::Partial)),
            true,
        );
        f.observe(false, 3, &IpFacts::default(), &checks(None, None), false);
        let [a, b] = f.halves();
        assert_eq!(a.packets, 3);
        assert_eq!(a.ttl, Some(Range { min: 63, max: 250 }));
        assert_eq!(
            a.rst_ttl,
            Some(Range { min: 250, max: 250 }),
            "the reset alone"
        );
        assert_eq!(a.vlans.held, alloc::vec![10]);
        assert_eq!(a.interfaces.held, alloc::vec![0, 1]);
        assert_eq!(a.ip_checksum, [2, 1, 0]);
        assert_eq!(a.transport_checksum, [2, 0, 0, 1]);
        assert_eq!(a.over_mtu, 1);
        assert_eq!(b.packets, 1);
        assert_eq!(b.ttl, None, "no IP header, no TTL");
        assert_eq!(b.ip_checksum, [0, 0, 1]);
    }

    #[test]
    fn the_ids_held_are_bounded_and_say_so() {
        let mut f = FlowFacts::default();
        let none = checks(None, None);
        for vlan in 0..(IDS_HELD as u16 + 2) {
            f.observe(
                true,
                u64::from(vlan),
                &facts(1, Some(vlan), 0, 1),
                &none,
                false,
            );
        }
        assert_eq!(f.halves()[0].vlans.held.len(), IDS_HELD);
        assert!(f.halves()[0].vlans.more);
        assert!(!f.halves()[0].interfaces.more);
    }

    /// Each packet is read back off the interface it was observed on, by its
    /// own number and in its own direction, a section apart from another
    /// section's interface of the same id.
    #[test]
    fn each_packet_keeps_the_interface_it_was_read_off() {
        let mut f = FlowFacts::default();
        let none = checks(None, None);
        let read = |section, id| IpFacts {
            interface: Some(on(section, id)),
            ..IpFacts::default()
        };
        // Direction A alternates eth0 and eth1 of section 0; direction B is
        // read off id 0 of section 1.
        for (packet, a_to_b, section, id) in [
            (0, true, 0, 0),
            (1, true, 0, 1),
            (2, false, 1, 0),
            (3, true, 0, 0),
            (4, true, 0, 0),
            (5, true, 0, 1),
        ] {
            f.observe(a_to_b, packet, &read(section, id), &none, false);
        }
        let [a, b] = f.read_off();
        let ids: Vec<Option<(u32, u32)>> = [0, 1, 3, 4, 5]
            .into_iter()
            .map(|p| a.at(p).map(|i| (i.section, i.id)))
            .collect();
        assert_eq!(
            ids,
            alloc::vec![
                Some((0, 0)),
                Some((0, 1)),
                Some((0, 0)),
                Some((0, 0)),
                Some((0, 1))
            ]
        );
        assert_eq!(a.runs.len(), 4, "a stretch for each turn: {a:?}");
        assert_eq!(b.at(2), Some(on(1, 0)));
        assert_eq!(b.at(1), None, "before the direction's first packet");
        // A packet read without an interface adds none.
        f.observe(true, 6, &IpFacts::default(), &none, false);
        assert_eq!(f.read_off()[0].runs.len(), 4);
    }

    /// A packet numbered before one already noted takes its own interface and
    /// leaves the packets after it theirs, and a release keeps the stretch the
    /// first kept packet is in.
    #[test]
    fn a_packet_out_of_order_splits_its_stretch_and_a_release_keeps_the_live_one() {
        let mut runs = InterfaceRuns::default();
        runs.note(10, on(0, 0));
        runs.note(20, on(0, 1));
        runs.note(14, on(0, 1));
        assert_eq!(runs.at(12), Some(on(0, 0)));
        assert_eq!(runs.at(14), Some(on(0, 1)));
        assert_eq!(runs.at(15), Some(on(0, 0)), "the stretch it split goes on");
        assert_eq!(runs.at(20), Some(on(0, 1)));
        runs.note(9, on(1, 0));
        assert_eq!(runs.at(9), Some(on(1, 0)));
        assert_eq!(runs.at(10), Some(on(0, 0)));
        runs.release_before(15);
        assert_eq!(runs.at(14), None, "let go of");
        assert_eq!(runs.at(15), Some(on(0, 0)));
        assert_eq!(runs.at(20), Some(on(0, 1)));
        assert_eq!(runs.runs.len(), 2);
    }

    /// One option: code, length, value padded to four.
    fn option(code: u16, value: &[u8]) -> Vec<u8> {
        let mut o = code.to_le_bytes().to_vec();
        o.extend_from_slice(&(value.len() as u16).to_le_bytes());
        o.extend_from_slice(value);
        while !o.len().is_multiple_of(4) {
            o.push(0);
        }
        o
    }

    /// One block of `kind` around `body`.
    fn block(kind: u32, body: &[u8]) -> Vec<u8> {
        let total = (12 + body.len()) as u32;
        let mut b = kind.to_le_bytes().to_vec();
        b.extend_from_slice(&total.to_le_bytes());
        b.extend_from_slice(body);
        b.extend_from_slice(&total.to_le_bytes());
        b
    }

    #[test]
    fn an_idb_names_its_interface_and_its_clock_and_a_section_restarts_the_ids() {
        let shb = {
            let mut body = 0x1A2B_3C4Du32.to_le_bytes().to_vec();
            body.extend_from_slice(&[1, 0, 0, 0]);
            body.extend_from_slice(&u64::MAX.to_le_bytes());
            block(0x0A0D_0D0A, &body)
        };
        let idb = |name: Option<&str>, offset: Option<i64>| {
            let mut body = alloc::vec![1u8, 0, 0, 0, 0, 0, 0, 0];
            if let Some(name) = name {
                body.extend(option(2, name.as_bytes()));
            }
            body.extend(option(9, &[9]));
            if let Some(offset) = offset {
                body.extend(option(14, &offset.to_le_bytes()));
            }
            body.extend(option(0, &[]));
            block(1, &body)
        };
        let mut file = shb.clone();
        file.extend(idb(Some("eth0"), Some(-3)));
        file.extend(idb(None, None));
        file.extend(shb);
        file.extend(idb(Some("wlan1"), None));
        let got = crate::pcapng::interface_descriptions(&file);
        let named =
            |section, id, name: Option<&str>, ts_offset| crate::pcapng::InterfaceDescription {
                section,
                id,
                link_type: 1,
                name: name.map(alloc::string::String::from),
                ts_resol: 9,
                ts_offset,
                comments: alloc::vec::Vec::new(),
            };
        assert_eq!(
            got,
            alloc::vec![
                named(0, 0, Some("eth0"), -3),
                named(0, 1, None, 0),
                named(1, 0, Some("wlan1"), 0),
            ]
        );
        assert!(crate::pcapng::interface_descriptions(b"not a capture").is_empty());
    }

    /// Ethernet, an optional 802.1Q tag, and IPv4 of `ttl` around a TCP
    /// segment with `flags` from `src` to `dst`.
    fn tcp(src: [u8; 4], dst: [u8; 4], ttl: u8, vlan: Option<u16>, flags: u8) -> Vec<u8> {
        let (sport, dport) = if src == LOW {
            (43210u16, 7447u16)
        } else {
            (7447, 43210)
        };
        let mut seg = Vec::new();
        seg.extend_from_slice(&sport.to_be_bytes());
        seg.extend_from_slice(&dport.to_be_bytes());
        seg.extend_from_slice(&1000u32.to_be_bytes());
        seg.extend_from_slice(&0u32.to_be_bytes());
        seg.extend_from_slice(&[5 << 4, flags, 0, 64, 0, 0, 0, 0]);
        fill_tcp_checksum(src, dst, &mut seg);
        let mut ip = alloc::vec![0x45u8, 0];
        ip.extend_from_slice(&((20 + seg.len()) as u16).to_be_bytes());
        ip.extend_from_slice(&[0, 0, 0x40, 0, ttl, 6, 0, 0]);
        ip.extend_from_slice(&src);
        ip.extend_from_slice(&dst);
        fill_ipv4_checksum(&mut ip);
        ip.extend_from_slice(&seg);
        let mut eth = alloc::vec![0u8; 12];
        if let Some(vlan) = vlan {
            eth.extend_from_slice(&[0x81, 0x00]);
            eth.extend_from_slice(&vlan.to_be_bytes());
        }
        eth.extend_from_slice(&[0x08, 0x00]);
        eth.extend_from_slice(&ip);
        while eth.len() < 60 {
            eth.push(0);
        }
        eth
    }

    /// END TO END: a pcapng of two interfaces. The opener's SYN goes out on
    /// interface 0 tagged VLAN 10 at TTL 64; a RST comes back on interface 1 at
    /// TTL 250, which is not the TTL the peer's other packet carried (128). The
    /// flow says each direction's TTL range, its reset's apart, its VLAN and
    /// interface, and the document names the two interfaces.
    #[test]
    fn a_capture_puts_each_directions_header_facts_on_its_flow() {
        let packets = [
            tcp(LOW, HIGH, 64, Some(10), 0x02),
            tcp(HIGH, LOW, 128, None, 0x12),
            tcp(HIGH, LOW, 250, None, 0x04),
        ];
        let file = crate::pcapng::write(
            &[(LINKTYPE_ETHERNET, 6), (LINKTYPE_ETHERNET, 6)],
            &[
                (0, 1, packets[0].as_slice()),
                (1, 2, packets[1].as_slice()),
                (1, 3, packets[2].as_slice()),
            ],
        );
        let d = crate::Dissection::from_capture(&file).expect("the capture reads");
        assert_eq!(d.flows().len(), 1);
        let [a, b] = d.flows()[0].ingest.ip_facts().halves();
        assert_eq!(a.ttl, Some(Range { min: 64, max: 64 }));
        assert_eq!(a.vlans.held, alloc::vec![10]);
        assert_eq!(a.interfaces.held, alloc::vec![0]);
        assert_eq!(a.rst_ttl, None);
        assert_eq!(b.ttl, Some(Range { min: 128, max: 250 }));
        assert_eq!(b.rst_ttl, Some(Range { min: 250, max: 250 }));
        assert_eq!(b.interfaces.held, alloc::vec![1]);
        assert_eq!(b.transport_checksum[0], 2, "both verify");
        // The same segments reach the connection's analysis.
        let tcp = d.flows()[0].ingest.tcp_facts();
        assert_eq!(tcp.attempts().len(), 1);
        assert_eq!(
            tcp.attempts()[0].answer,
            crate::tcp_facts::SynAnswer::SynAck
        );

        #[cfg(feature = "dissect")]
        {
            let doc = crate::fields_json::fields_json(&d, &file, None, None);
            assert!(
                doc.contains(
                    "\"rst_ttl\":{\"min\":250,\"max\":250},\"vlan_ids\":[],\
                     \"interface_ids\":[1]"
                ),
                "{doc}"
            );
            assert!(
                doc.contains(
                    "\"capture_interfaces\":[{\"section\":0,\"id\":0,\"link_type\":1,\
                     \"name\":null,\"ts_resolution\":6,\"ts_offset_s\":0,\"comments\":[],\
                     \"section_first_packet\":0},\
                     {\"section\":0,\"id\":1,\"link_type\":1,\"name\":null,\
                     \"ts_resolution\":6,\"ts_offset_s\":0,\"comments\":[],\
                     \"section_first_packet\":0}]"
                ),
                "{doc}"
            );
        }
    }

    /// Each list says its own overflow: direction `a` is tagged with one VLAN
    /// more than a flow holds and read off one interface, direction `b` is
    /// untagged and read off one interface more than a flow holds. A fifth
    /// VLAN moves `vlan_ids_more` and not
    /// `interface_ids_more`, a fifth interface the other way round, so a
    /// reader of the interfaces is not told a VLAN was left out.
    #[test]
    fn a_fifth_vlan_and_a_fifth_interface_each_say_their_own_list_overflowed() {
        let held = IDS_HELD as u16 + 1;
        let mut packets = Vec::new();
        for vlan in 0..held {
            packets.push((0u32, tcp(LOW, HIGH, 64, Some(10 + vlan), 0x10)));
        }
        for interface in 0..u32::from(held) {
            packets.push((interface, tcp(HIGH, LOW, 64, None, 0x10)));
        }
        let interfaces = alloc::vec![(LINKTYPE_ETHERNET, 6); usize::from(held)];
        let records: Vec<(u32, u64, &[u8])> = packets
            .iter()
            .zip(1u64..)
            .map(|((interface, bytes), at)| (*interface, at, bytes.as_slice()))
            .collect();
        let file = crate::pcapng::write(&interfaces, &records);
        let d = crate::Dissection::from_capture(&file).expect("the capture reads");
        assert_eq!(d.flows().len(), 1);
        let [a, b] = d.flows()[0].ingest.ip_facts().halves();
        assert!(a.vlans.more && !a.interfaces.more, "a: {a:?}");
        assert!(!b.vlans.more && b.interfaces.more, "b: {b:?}");

        #[cfg(feature = "dissect")]
        {
            let doc = crate::fields_json::fields_json(&d, &file, None, None);
            assert!(
                doc.contains(
                    "\"interface_ids\":[0],\"vlan_ids_more\":true,\
                     \"interface_ids_more\":false"
                ),
                "{doc}"
            );
            assert!(
                doc.contains(
                    "\"vlan_ids\":[],\"interface_ids\":[0,1,2,3],\
                     \"vlan_ids_more\":false,\"interface_ids_more\":true"
                ),
                "{doc}"
            );
        }
    }
}
