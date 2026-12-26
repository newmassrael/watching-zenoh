// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The `iface` and `iface.all` terms: the capture interface a row's packet
//! was read off, by the name the capture's interface descriptions give it
//! ([`crate::filter`], "`iface` reads the interface a row's packet was
//! captured on"), and the `first_byte` of a field document's row, which names
//! that interface beside the packet.

use alloc::string::String;
use alloc::vec::Vec;

use crate::capture_time::TsResolution;
use crate::filter::{
    Content, Filter, InterfaceNames, MovingFacts, Record, RecordView, RowFacts, Truth,
};
use crate::ip_facts::PacketInterface;
use crate::link::FlowKey;
use crate::pcapng::InterfaceDescription;
use wz_session_core::passive::Direction;

/// The names of `(section, id, name)` descriptions.
fn names(described: &[(usize, u32, Option<&str>)]) -> InterfaceNames {
    InterfaceNames::of(&described_as(described))
}

fn described_as(described: &[(usize, u32, Option<&str>)]) -> Vec<InterfaceDescription> {
    described
        .iter()
        .map(|&(section, id, name)| InterfaceDescription {
            section,
            id,
            link_type: crate::link::LINKTYPE_ETHERNET,
            name: name.map(String::from),
            ts_resol: 6,
            ts_offset: 0,
            comments: Vec::new(),
        })
        .collect()
}

/// Interface `id` of section `section`, as a packet read off it names it.
fn on(section: u32, id: u32) -> PacketInterface {
    PacketInterface {
        section,
        id,
        resolution: TsResolution::MICROS,
    }
}

fn view(row: Option<RowFacts<'_>>) -> RecordView<'_> {
    RecordView {
        direction: Direction::A,
        keyexpr: None,
        kind: Record::None,
        payload_bytes: None,
        value: Content::Whole(b""),
        observed_at_ns: None,
        elapsed_ms: None,
        unit_offset: Some(0),
        source_delay_ms: None,
        outcome: None,
        zid: None,
        receiver_zid: None,
        tree: None,
        row,
        e2e: None,
    }
}

/// `selector` read against `names`, over a row whose packet was read off
/// `interface`.
fn judged(selector: &str, names: &InterfaceNames, interface: Option<PacketInterface>) -> Truth {
    let flow = FlowKey::serial_line();
    let messages = ["KeepAlive"];
    let facts = RowFacts::of(&messages, Some(0), None, 0, &flow, Direction::A, None)
        .with_interface(interface);
    Filter::parse(selector)
        .unwrap_or_else(|e| panic!("{selector}: {e}"))
        .interfaces_named_by(names)
        .matches(&view(Some(facts)))
}

#[track_caller]
fn assert_judged(names: &InterfaceNames, interface: PacketInterface, cases: &[(&str, Truth)]) {
    for &(selector, want) in cases {
        assert_eq!(
            judged(selector, names, Some(interface)),
            want,
            "{selector} over {interface:?}"
        );
    }
}

/// Each operator over a row read off one named interface; `iface.all` reads
/// the same one interface.
#[test]
fn each_operator_reads_the_name_of_the_rows_interface() {
    let names = names(&[(0, 0, Some("eth0")), (0, 1, Some("wlan0"))]);
    assert_judged(
        &names,
        on(0, 0),
        &[
            ("iface == eth0", Truth::Yes),
            ("iface == wlan0", Truth::No),
            ("iface == lo", Truth::No),
            ("iface != eth0", Truth::No),
            ("iface != wlan0", Truth::Yes),
            ("iface in {wlan0, eth0}", Truth::Yes),
            ("iface in {wlan0, lo}", Truth::No),
            ("iface not in {wlan0, lo}", Truth::Yes),
            ("iface not in {eth0}", Truth::No),
            ("iface.all == eth0", Truth::Yes),
            ("iface.all == wlan0", Truth::No),
            ("iface.all != eth0", Truth::No),
            ("iface.all != wlan0", Truth::Yes),
            ("not iface == eth0", Truth::No),
        ],
    );
    assert_judged(
        &names,
        on(0, 1),
        &[
            ("iface == eth0", Truth::No),
            ("iface == wlan0", Truth::Yes),
            ("iface.all == wlan0", Truth::Yes),
        ],
    );
}

/// `iface.all` takes `==` and `!=` only: a list of names asked of every
/// interface has no one reading, so it is refused at the parse.
#[test]
fn iface_all_refuses_a_list_and_iface_takes_one() {
    for selector in ["iface.all in {eth0}", "iface.all not in {eth0, eth1}"] {
        assert!(Filter::parse(selector).is_err(), "{selector}");
    }
    for selector in [
        "iface == eth0",
        "iface != eth0",
        "iface in {eth0, eth1}",
        "iface not in {eth0}",
        "iface.all == eth0",
        "iface.all != eth0",
        "iface == \"en 0\"",
    ] {
        assert!(Filter::parse(selector).is_ok(), "{selector}");
    }
}

/// Ids restart in each pcapng section: the same id in two sections is two
/// interfaces, each named by its own section's description.
#[test]
fn the_same_id_in_two_sections_is_two_interfaces() {
    let names = names(&[(0, 0, Some("eth0")), (1, 0, Some("eth1"))]);
    assert_eq!(names.name_of(0, 0), Some("eth0"));
    assert_eq!(names.name_of(1, 0), Some("eth1"));
    assert_eq!(names.name_of(2, 0), None);
    assert_judged(
        &names,
        on(0, 0),
        &[("iface == eth0", Truth::Yes), ("iface == eth1", Truth::No)],
    );
    assert_judged(
        &names,
        on(1, 0),
        &[("iface == eth0", Truth::No), ("iface == eth1", Truth::Yes)],
    );
}

/// An interface described with no name, one described twice with two names,
/// and one no description numbers: the interface could be the one asked or
/// not, so the row is undecided.
#[test]
fn an_interface_the_capture_cannot_name_is_undecided() {
    let names = names(&[
        (0, 0, Some("eth0")),
        (0, 1, None),
        (0, 2, Some("eth2")),
        (0, 2, Some("eth3")),
        (0, 3, Some("eth3")),
        (0, 3, None),
    ]);
    for id in [1, 2, 3, 4] {
        assert_eq!(names.name_of(0, id), None, "{id}");
        assert_judged(
            &names,
            on(0, id),
            &[
                ("iface == eth0", Truth::Unknown),
                ("iface != eth0", Truth::Unknown),
                ("iface in {eth0, lo}", Truth::Unknown),
                ("iface.all == eth0", Truth::Unknown),
                ("iface.all != eth3", Truth::Unknown),
            ],
        );
    }
    // The control: the named interface beside them decides.
    assert_judged(&names, on(0, 0), &[("iface == eth0", Truth::Yes)]);
}

/// Where nothing names the interfaces (a capture with no interface
/// descriptions, a classic pcap), a plane that holds no interface for the
/// packet, a row with no facts, and a selector not read against the capture,
/// every `iface` term is undecided and never `no`.
#[test]
fn an_iface_term_without_names_or_an_interface_is_undecided() {
    let none = InterfaceNames::default();
    let named = names(&[(0, 0, Some("eth0"))]);
    for selector in ["iface == eth0", "iface != eth0", "iface.all == eth0"] {
        assert_eq!(
            judged(selector, &none, Some(on(0, 0))),
            Truth::Unknown,
            "{selector}: no names"
        );
        assert_eq!(
            judged(selector, &named, None),
            Truth::Unknown,
            "{selector}: no interface held"
        );
        let filter = Filter::parse(selector).expect("compiles");
        assert!(
            filter.reads_row() && filter.reads_interfaces(),
            "{selector}"
        );
        assert_eq!(
            filter.matches(&view(None)),
            Truth::Unknown,
            "{selector}: no row"
        );
        // Not read against a capture: the name means no interface yet.
        let flow = FlowKey::serial_line();
        let messages = ["KeepAlive"];
        let facts = RowFacts::of(&messages, Some(0), None, 0, &flow, Direction::A, None)
            .with_interface(Some(on(0, 0)));
        assert_eq!(
            filter.matches(&view(Some(facts))),
            Truth::Unknown,
            "{selector}: unread"
        );
    }
}

/// The names are read once per capture; a filter read again against other
/// names judges by the new ones.
#[test]
fn a_filter_read_again_judges_by_the_names_it_was_read_against_last() {
    let first = names(&[(0, 0, Some("eth0"))]);
    let later = names(&[(0, 0, Some("eth1"))]);
    let flow = FlowKey::serial_line();
    let messages = ["KeepAlive"];
    let facts = RowFacts::of(&messages, Some(0), None, 0, &flow, Direction::A, None)
        .with_interface(Some(on(0, 0)));
    let filter = Filter::parse("iface == eth0").expect("compiles");
    let read = filter.interfaces_named_by(&first);
    assert_eq!(read.matches(&view(Some(facts))), Truth::Yes);
    assert_eq!(
        read.interfaces_named_by(&later).matches(&view(Some(facts))),
        Truth::No
    );
}

/// The interface a packet was read off is fixed when the packet is read, so
/// an `iface` term reads no fact that moves after a row was judged.
#[test]
fn an_iface_term_reads_no_moving_fact() {
    let moving = |selector: &str| Filter::parse(selector).expect("compiles").moving_facts();
    assert_eq!(moving("iface == eth0"), MovingFacts::default());
    assert_eq!(
        moving("iface.all != eth0 and zenoh == yes"),
        MovingFacts {
            word: true,
            place: false
        }
    );
    // A `flow` term compares the place of a list until a document's numbers are
    // read for it, and a reading of it, or of a `row` term, is another selector
    // when what it picks moved.
    let places = MovingFacts {
        word: false,
        place: true,
    };
    let flow = Filter::parse("flow == 3 and link == udp").expect("compiles");
    assert_eq!(flow.moving_facts(), places);
    let read = flow.numbered_by(4, &|list| Some(list as u64));
    assert_eq!(read.moving_facts(), MovingFacts::default());
    assert_eq!(moving("row == 3"), MovingFacts::default());
    assert_eq!(moving("link == udp"), MovingFacts::default());
    assert!(Filter::parse("iface == eth0")
        .expect("compiles")
        .reads_interfaces());
    assert!(!Filter::parse("link == udp")
        .expect("compiles")
        .reads_interfaces());
}

#[cfg(all(feature = "dissect", feature = "network-codecs"))]
mod documents {
    use alloc::collections::BTreeMap;
    use alloc::string::{String, ToString};
    use alloc::vec::Vec;

    use crate::filter::{Filter, MovingFacts};
    use crate::selector_term::soundness::{self, Doors};
    use crate::selector_term::{term_json, Verb};
    use wz_session_core::json5::{self, Json5Value};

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

    fn section_header() -> Vec<u8> {
        let mut body = 0x1A2B_3C4Du32.to_le_bytes().to_vec();
        body.extend_from_slice(&[1, 0, 0, 0]);
        body.extend_from_slice(&u64::MAX.to_le_bytes());
        block(0x0A0D_0D0A, &body)
    }

    /// An Ethernet interface, named `name` where it is `Some`.
    fn interface(name: Option<&str>) -> Vec<u8> {
        let mut body = alloc::vec![1u8, 0, 0, 0, 0, 0, 0, 0];
        if let Some(name) = name {
            body.extend(option(2, name.as_bytes()));
            body.extend(option(0, &[]));
        }
        block(1, &body)
    }

    const LOW: [u8; 4] = [10, 0, 0, 1];
    const HIGH: [u8; 4] = [10, 0, 0, 2];
    const ZENOH_PORT: u16 = 7447;

    /// A KeepAlive of the flow from `LOW:port` to `HIGH:7447`, sent by the
    /// lower end (direction `a`) or the higher (`b`), read off `interface`.
    fn keep_alive(port: u16, from_low: bool, interface: u32, at: u32) -> Vec<u8> {
        let wire = [wz_session_core::wire_const::T_MID_KEEP_ALIVE];
        let packet = if from_low {
            crate::datagram_tests::udp_packet(LOW, port, HIGH, ZENOH_PORT, &wire)
        } else {
            crate::datagram_tests::udp_packet(HIGH, ZENOH_PORT, LOW, port, &wire)
        };
        let mut body = interface.to_le_bytes().to_vec();
        body.extend_from_slice(&0u32.to_le_bytes());
        body.extend_from_slice(&at.to_le_bytes());
        body.extend_from_slice(&(packet.len() as u32).to_le_bytes());
        body.extend_from_slice(&(packet.len() as u32).to_le_bytes());
        body.extend_from_slice(&packet);
        while !body.len().is_multiple_of(4) {
            body.push(0);
        }
        block(6, &body)
    }

    /// Each flow by the lower end's port.
    const BOTH_ON_ETH0: u16 = 40001;
    const UNNAMED: u16 = 40002;
    const SECOND_SECTION: u16 = 40003;
    const TWO_INTERFACES: u16 = 40004;

    /// Two sections. The first describes `eth0`, `wlan0`, an interface with
    /// no name, `eth3` and `eth4`, as ids 0 to 4; the second `eth0` again
    /// and `eth1` as ids 0 and 1, so id 1 names `wlan0` in the first section
    /// and `eth1` in the second. One direction is read off `eth0` and then
    /// `eth3`, a packet each. And the end of the first section, where a
    /// capture read in two windows is cut.
    fn capture() -> (Vec<u8>, usize) {
        let mut file = section_header();
        for name in [
            Some("eth0"),
            Some("wlan0"),
            None,
            Some("eth3"),
            Some("eth4"),
        ] {
            file.extend(interface(name));
        }
        let mut at = 0u32;
        let mut packet = |file: &mut Vec<u8>, port, from_low, interface| {
            at += 1;
            file.extend(keep_alive(port, from_low, interface, at));
        };
        packet(&mut file, BOTH_ON_ETH0, true, 0);
        packet(&mut file, BOTH_ON_ETH0, false, 0);
        packet(&mut file, UNNAMED, true, 2);
        packet(&mut file, TWO_INTERFACES, true, 0);
        packet(&mut file, TWO_INTERFACES, true, 3);
        let first = file.len();
        file.extend(section_header());
        file.extend(interface(Some("eth0")));
        file.extend(interface(Some("eth1")));
        packet(&mut file, SECOND_SECTION, true, 1);
        (file, first)
    }

    /// The `(section, interface_id)` of the packet each packet of `capture`
    /// was read off, in capture order.
    const READ_OFF: [(u64, u64); 6] = [(0, 0), (0, 0), (0, 2), (0, 0), (0, 3), (1, 1)];

    /// The field document of `capture` under `selector`.
    fn document(d: &crate::Dissection, capture: &[u8], selector: &str) -> String {
        let filter = Filter::parse(selector).unwrap_or_else(|e| panic!("{selector}: {e}"));
        crate::fields_json::fields_json_where(d, capture, None, None, &filter)
    }

    /// The words of every row of a field document, in the document's order,
    /// by the lower end's port of its flow and the row's direction.
    fn words(doc: &str) -> BTreeMap<(u64, String), Vec<String>> {
        fn walk(
            value: &Json5Value,
            port: Option<u64>,
            out: &mut BTreeMap<(u64, String), Vec<String>>,
        ) {
            match value {
                Json5Value::Object(entries) => {
                    if let (Some(port), Some(Json5Value::String(word))) =
                        (port, value.get("selected"))
                    {
                        let direction = match value.get("direction") {
                            Some(Json5Value::String(d)) => d.clone(),
                            _ => String::new(),
                        };
                        out.entry((port, direction)).or_default().push(word.clone());
                    }
                    let port = match (value.get("flow"), value.get("messages")) {
                        (Some(flow), Some(_)) => {
                            match flow.get("low").and_then(|l| l.get("port")) {
                                Some(Json5Value::Number(n)) => n.parse().ok(),
                                _ => port,
                            }
                        }
                        _ => port,
                    };
                    for (_, v) in entries {
                        walk(v, port, out);
                    }
                }
                Json5Value::Array(items) => items.iter().for_each(|i| walk(i, port, out)),
                _ => {}
            }
        }
        let parsed = json5::parse(doc).expect("the document is JSON");
        let mut out = BTreeMap::new();
        walk(&parsed, None, &mut out);
        out
    }

    /// Every flow and direction named in `want` has its rows read, in order,
    /// the words `want` gives it, and every flow of the capture is named.
    #[track_caller]
    fn assert_words(
        d: &crate::Dissection,
        capture: &[u8],
        selector: &str,
        want: &[(u16, &str, &[&str])],
    ) {
        let got = words(&document(d, capture, selector));
        assert_eq!(got.len(), want.len(), "{selector}: {got:?}");
        for &(port, direction, words) in want {
            let rows = got
                .get(&(u64::from(port), direction.to_string()))
                .unwrap_or_else(|| panic!("{selector}: no row of {port} {direction}: {got:?}"));
            assert_eq!(rows, words, "{selector}: {port} {direction}");
        }
    }

    /// `(packet, section, interface_id)` of every row's `first_byte` that
    /// places one, in the document's order.
    fn first_bytes(doc: &str) -> Vec<(u64, Option<u64>, Option<u64>)> {
        fn number(value: Option<&Json5Value>) -> Option<u64> {
            match value {
                Some(Json5Value::Number(n)) => n.parse().ok(),
                _ => None,
            }
        }
        fn walk(value: &Json5Value, out: &mut Vec<(u64, Option<u64>, Option<u64>)>) {
            match value {
                Json5Value::Object(entries) => {
                    if let Some(at) = value.get("first_byte") {
                        if let Some(packet) = number(at.get("packet")) {
                            out.push((
                                packet,
                                number(at.get("section")),
                                number(at.get("interface_id")),
                            ));
                        }
                    }
                    for (_, v) in entries {
                        walk(v, out);
                    }
                }
                Json5Value::Array(items) => items.iter().for_each(|i| walk(i, out)),
                _ => {}
            }
        }
        let parsed = json5::parse(doc).expect("the document is JSON");
        let mut out = Vec::new();
        walk(&parsed, &mut out);
        out
    }

    #[test]
    fn the_capture_names_its_interfaces_by_section() {
        let (file, _) = capture();
        let d = crate::Dissection::from_capture(&file).expect("the capture reads");
        let got: Vec<(usize, u32, Option<&str>)> = d
            .described_interfaces()
            .iter()
            .map(|i| (i.section, i.id, i.name.as_deref()))
            .collect();
        assert_eq!(
            got,
            alloc::vec![
                (0, 0, Some("eth0")),
                (0, 1, Some("wlan0")),
                (0, 2, None),
                (0, 3, Some("eth3")),
                (0, 4, Some("eth4")),
                (1, 0, Some("eth0")),
                (1, 1, Some("eth1")),
            ]
        );
    }

    /// Each row's `first_byte` names the interface ITS packet was read off,
    /// by section and id, and not the flow's: the direction read off `eth0`
    /// and then `eth3` names each, and the packet of the second section names
    /// that section.
    #[test]
    fn each_rows_first_byte_names_the_interface_its_packet_was_read_off() {
        let (file, _) = capture();
        let d = crate::Dissection::from_capture(&file).expect("the capture reads");
        let mut got = first_bytes(&document(&d, &file, ""));
        got.sort_unstable();
        got.dedup();
        let want: Vec<(u64, Option<u64>, Option<u64>)> = READ_OFF
            .iter()
            .enumerate()
            .map(|(packet, &(section, id))| (packet as u64, Some(section), Some(id)))
            .collect();
        assert_eq!(got, want);
    }

    /// The field document's rows, each judged by the interface its packet was
    /// read off: every operator, the direction read off two interfaces a row
    /// at a time, the second section's own id, and the interface the capture
    /// cannot name.
    #[test]
    fn the_field_document_judges_each_row_by_its_packets_interface() {
        let (file, _) = capture();
        let d = crate::Dissection::from_capture(&file).expect("the capture reads");
        let u = "undecided";
        let rows = |eth0: &'static str,
                    unnamed: &'static str,
                    second: &'static str,
                    two: [&'static str; 2]| {
            alloc::vec![
                (BOTH_ON_ETH0, "a", alloc::vec![eth0]),
                (BOTH_ON_ETH0, "b", alloc::vec![eth0]),
                (UNNAMED, "a", alloc::vec![unnamed]),
                (SECOND_SECTION, "a", alloc::vec![second]),
                (TWO_INTERFACES, "a", two.to_vec()),
            ]
        };
        for (selector, want) in [
            ("iface == eth0", rows("yes", u, "no", ["yes", "no"])),
            ("iface != eth0", rows("no", u, "yes", ["no", "yes"])),
            ("iface == eth3", rows("no", u, "no", ["no", "yes"])),
            ("iface == wlan0", rows("no", u, "no", ["no", "no"])),
            ("iface == eth1", rows("no", u, "yes", ["no", "no"])),
            ("iface in {wlan0, eth3}", rows("no", u, "no", ["no", "yes"])),
            (
                "iface not in {wlan0, eth3}",
                rows("yes", u, "yes", ["yes", "no"]),
            ),
            ("iface.all == eth0", rows("yes", u, "no", ["yes", "no"])),
            ("iface.all != eth0", rows("no", u, "yes", ["no", "yes"])),
            // The control: a term that reads no interface decides every row.
            ("link == udp", rows("yes", "yes", "yes", ["yes", "yes"])),
        ] {
            let want: Vec<(u16, &str, &[&str])> = want
                .iter()
                .map(|(port, direction, words)| (*port, *direction, words.as_slice()))
                .collect();
            assert_words(&d, &file, selector, &want);
        }
    }

    /// A classic pcap describes no interface by name: every row is undecided,
    /// and each row's `first_byte` names the file's one interface.
    #[test]
    fn a_classic_capture_leaves_every_iface_term_undecided() {
        let packets: Vec<Vec<u8>> = [true, false]
            .iter()
            .map(|&from_low| {
                let wire = [wz_session_core::wire_const::T_MID_KEEP_ALIVE];
                if from_low {
                    crate::datagram_tests::udp_packet(LOW, BOTH_ON_ETH0, HIGH, ZENOH_PORT, &wire)
                } else {
                    crate::datagram_tests::udp_packet(HIGH, ZENOH_PORT, LOW, BOTH_ON_ETH0, &wire)
                }
            })
            .collect();
        let file = crate::pcap::write(
            crate::link::LINKTYPE_ETHERNET,
            &[(0, 0, packets[0].as_slice()), (0, 1, packets[1].as_slice())],
        );
        let d = crate::Dissection::from_capture(&file).expect("the capture reads");
        for (selector, word) in [
            ("iface == eth0", "undecided"),
            ("iface != eth0", "undecided"),
            ("iface.all == eth0", "undecided"),
            ("link == udp", "yes"),
        ] {
            assert_words(
                &d,
                &file,
                selector,
                &[
                    (BOTH_ON_ETH0, "a", core::slice::from_ref(&word)),
                    (BOTH_ON_ETH0, "b", core::slice::from_ref(&word)),
                ],
            );
        }
        let mut got = first_bytes(&document(&d, &file, ""));
        got.sort_unstable();
        got.dedup();
        assert_eq!(
            got,
            alloc::vec![(0, Some(0), Some(0)), (1, Some(0), Some(0))]
        );
    }

    /// A capture followed in two windows names its interfaces as the whole
    /// file does, the second section numbered after the first; a fold kept
    /// between the windows that reads the interfaces goes on, since a packet's
    /// interface was named before the packet was read and keeps its name.
    #[test]
    fn a_followed_capture_names_its_interfaces_and_an_iface_fold_goes_on() {
        let (file, first) = capture();
        let whole = crate::Dissection::from_capture(&file).expect("the capture reads");
        let mut cursor = crate::CaptureCursor::new();
        let mut d = crate::Dissection::new();
        d.follow_container(&mut cursor, &file[..first])
            .expect("the first window follows");
        let early = crate::node::session_grouping(&d);
        assert_eq!(d.described_interfaces().len(), 5);
        d.follow_container(&mut cursor, &file)
            .expect("the second window follows");
        assert_eq!(d.described_interfaces(), whole.described_interfaces());
        let later = crate::node::session_grouping(&d);
        let iface = Filter::parse("iface == eth1")
            .expect("compiles")
            .moving_facts();
        assert_eq!(iface, MovingFacts::default());
        let stood = crate::list_moves::ListMoves::default();
        assert!(early.continues_as(&later, stood, iface).is_some());
        assert_eq!(
            first_bytes(&document(&d, &file, "")),
            first_bytes(&document(&whole, &file, ""))
        );
    }

    /// The library's renderer and sentence, as the oracle's doors; `lie`
    /// renders an `iface` sentence's document under its negation, a library
    /// whose `iface` reads the wrong word.
    struct Library<'a> {
        d: &'a crate::Dissection,
        capture: &'a [u8],
        lie: bool,
        asked: Vec<String>,
    }

    impl Doors for Library<'_> {
        fn document(&mut self, selector: &str) -> Option<String> {
            self.asked.push(selector.to_string());
            let selector = if self.lie && selector.starts_with("iface") {
                alloc::format!("not ({selector})")
            } else {
                selector.to_string()
            };
            let filter = Filter::parse(&selector).ok()?;
            Some(crate::fields_json::fields_json_where(
                self.d,
                self.capture,
                None,
                None,
                &filter,
            ))
        }

        fn term(&mut self, node: &str, verb: Verb) -> String {
            term_json(node, verb, "")
        }
    }

    /// I1 over the capture: the oracle asks `iface` and `iface.all` of the
    /// first names the document states, finds the words the interface of each
    /// row's `first_byte` gives, and catches a library that reads another
    /// word.
    #[test]
    fn the_soundness_oracle_holds_the_iface_words_to_the_rows_interfaces() {
        let (file, _) = capture();
        let d = crate::Dissection::from_capture(&file).expect("the capture reads");
        let mut doors = Library {
            d: &d,
            capture: &file,
            lie: false,
            asked: Vec::new(),
        };
        let held = soundness::hold(&mut doors, &d);
        assert!(held.holds(), "{held}");
        for sentence in [
            "iface == eth0",
            "iface.all == eth0",
            "iface == wlan0",
            "iface.all == wlan0",
            "iface == eth3",
            "iface == eth4",
            "iface.all == eth4",
        ] {
            assert!(
                doors.asked.iter().any(|s| s == sentence),
                "{sentence} was not asked: {:?}",
                doors.asked
            );
        }
        assert!(
            !doors.asked.iter().any(|s| s == "iface == eth1"),
            "only the first {} names are asked",
            soundness::IFACE_NAMES_HELD
        );
        let mut lying = Library {
            d: &d,
            capture: &file,
            lie: true,
            asked: Vec::new(),
        };
        let caught = soundness::hold(&mut lying, &d);
        assert!(!caught.holds(), "{caught}");
        assert!(
            caught
                .document
                .classes
                .keys()
                .any(|class| class.starts_with("I1 ")),
            "{caught}"
        );
    }
}
