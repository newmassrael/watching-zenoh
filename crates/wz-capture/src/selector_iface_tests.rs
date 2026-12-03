// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The `iface` and `iface.all` terms: the capture interfaces a row's
//! direction was read off, by the names the capture's interface descriptions
//! give them ([`crate::filter`], "`iface` reads the interfaces a row's
//! direction was captured on").

use alloc::string::String;
use alloc::vec::Vec;

use crate::filter::{
    Content, DirectionInterfaces, Filter, InterfaceNames, MovingFacts, Record, RecordView,
    RowFacts, Truth,
};
use crate::link::FlowKey;
use crate::pcapng::InterfaceName;
use wz_session_core::passive::Direction;

/// The names of `(section, id, name)` descriptions.
fn names(described: &[(usize, u32, Option<&str>)]) -> InterfaceNames {
    InterfaceNames::of(&described_as(described))
}

fn described_as(described: &[(usize, u32, Option<&str>)]) -> Vec<InterfaceName> {
    described
        .iter()
        .map(|&(section, id, name)| InterfaceName {
            section,
            id,
            name: name.map(String::from),
        })
        .collect()
}

/// A direction read off `held`, and off more besides when `more`.
fn seen(held: &[u32], more: bool) -> DirectionInterfaces {
    DirectionInterfaces::of(&crate::ip_facts::Ids {
        held: held.to_vec(),
        more,
    })
}

fn view(row: Option<RowFacts<'_>>) -> RecordView<'_> {
    RecordView {
        direction: Direction::A,
        keyexpr: None,
        kind: Record::None,
        payload_bytes: None,
        value: Content::Whole(b""),
        observed_at_ms: None,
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

/// `selector` read against `names`, over a row whose direction was read off
/// `interfaces`.
fn judged(
    selector: &str,
    names: &InterfaceNames,
    interfaces: Option<DirectionInterfaces>,
) -> Truth {
    let flow = FlowKey::serial_line();
    let messages = ["KeepAlive"];
    let facts = RowFacts::of(&messages, Some(0), None, 0, &flow, Direction::A, None)
        .with_interfaces(interfaces);
    Filter::parse(selector)
        .unwrap_or_else(|e| panic!("{selector}: {e}"))
        .interfaces_named_by(names)
        .matches(&view(Some(facts)))
}

#[track_caller]
fn assert_judged(names: &InterfaceNames, interfaces: DirectionInterfaces, cases: &[(&str, Truth)]) {
    for &(selector, want) in cases {
        assert_eq!(
            judged(selector, names, Some(interfaces)),
            want,
            "{selector} over {:?}",
            interfaces.ids()
        );
    }
}

/// Each operator over a direction read off one named interface.
#[test]
fn each_operator_reads_the_name_of_the_rows_interface() {
    let names = names(&[(0, 0, Some("eth0")), (0, 1, Some("wlan0"))]);
    assert_judged(
        &names,
        seen(&[0], false),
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

/// A direction read off two interfaces: `iface` asks whether ANY has the
/// name and `iface.all` whether EVERY one has; `!=` is the negation of each.
#[test]
fn several_interfaces_are_read_as_any_and_as_every() {
    let names = names(&[
        (0, 0, Some("eth0")),
        (0, 1, Some("wlan0")),
        (0, 2, Some("eth0")),
    ]);
    assert_judged(
        &names,
        seen(&[0, 1], false),
        &[
            ("iface == eth0", Truth::Yes),
            ("iface == wlan0", Truth::Yes),
            ("iface == lo", Truth::No),
            ("iface != eth0", Truth::No),
            ("iface in {lo, wlan0}", Truth::Yes),
            ("iface.all == eth0", Truth::No),
            ("iface.all == wlan0", Truth::No),
            ("iface.all != eth0", Truth::Yes),
        ],
    );
    // Two ids of one name: every interface has it.
    assert_judged(
        &names,
        seen(&[0, 2], false),
        &[
            ("iface.all == eth0", Truth::Yes),
            ("iface.all != eth0", Truth::No),
            ("iface == wlan0", Truth::No),
        ],
    );
}

/// An interface description that states no name: the interface could be the
/// one asked or not, so the row is undecided where that changes the answer,
/// and decided by the interfaces that are named where it does not.
#[test]
fn an_interface_described_with_no_name_is_undecided() {
    let names = names(&[(0, 0, Some("eth0")), (0, 1, None)]);
    assert_eq!(names.name_of(1), None);
    assert_judged(
        &names,
        seen(&[1], false),
        &[
            ("iface == eth0", Truth::Unknown),
            ("iface != eth0", Truth::Unknown),
            ("iface in {eth0, lo}", Truth::Unknown),
            ("iface.all == eth0", Truth::Unknown),
            ("iface.all != eth0", Truth::Unknown),
        ],
    );
    assert_judged(
        &names,
        seen(&[0, 1], false),
        &[
            ("iface == eth0", Truth::Yes),
            ("iface != eth0", Truth::No),
            ("iface == lo", Truth::Unknown),
            ("iface.all == eth0", Truth::Unknown),
            ("iface.all == lo", Truth::No),
        ],
    );
}

/// A direction read off more interfaces than a flow holds: the one left out
/// could be any, so only an interface held decides.
#[test]
fn a_direction_read_off_more_interfaces_than_held_is_undecided() {
    let named: Vec<(usize, u32, Option<&str>)> = (0..5).map(|id| (0, id, Some("eth0"))).collect();
    let names = names(&named);
    let held = [0, 1, 2, 3];
    assert_eq!(held.len(), crate::ip_facts::IDS_HELD);
    let more = seen(&held, true);
    assert!(more.more());
    assert_judged(
        &names,
        more,
        &[
            ("iface == eth0", Truth::Yes),
            ("iface == lo", Truth::Unknown),
            ("iface != lo", Truth::Unknown),
            ("iface.all == eth0", Truth::Unknown),
            ("iface.all == lo", Truth::No),
        ],
    );
    // The control: the same interfaces and no more decide every term.
    assert_judged(
        &names,
        seen(&held, false),
        &[
            ("iface == lo", Truth::No),
            ("iface != lo", Truth::Yes),
            ("iface.all == eth0", Truth::Yes),
        ],
    );
    // A direction handed more ids than it holds keeps the first and says so.
    let five = seen(&[0, 1, 2, 3, 4], false);
    assert_eq!(five.ids(), &held);
    assert!(five.more());
}

/// One id two sections name differently: a flow keeps the id and not the
/// section, so the capture cannot say which interface it was.
#[test]
fn an_id_two_sections_name_differently_is_undecided() {
    let disagree = names(&[(0, 0, Some("eth0")), (1, 0, Some("eth1"))]);
    assert_eq!(disagree.name_of(0), None);
    assert_judged(
        &disagree,
        seen(&[0], false),
        &[
            ("iface == eth0", Truth::Unknown),
            ("iface == eth1", Truth::Unknown),
            ("iface == lo", Truth::Unknown),
            ("iface.all == eth0", Truth::Unknown),
        ],
    );
    // The control: two sections that agree name the id.
    let agree = names(&[(0, 0, Some("eth0")), (1, 0, Some("eth0"))]);
    assert_eq!(agree.name_of(0), Some("eth0"));
    assert_judged(
        &agree,
        seen(&[0], false),
        &[("iface == eth0", Truth::Yes), ("iface == eth1", Truth::No)],
    );
    // One section naming an id and another numbering it with no name.
    let half = names(&[(0, 0, Some("eth0")), (1, 0, None)]);
    assert_eq!(half.name_of(0), None);
}

/// Where nothing names the interfaces (a capture with no interface
/// descriptions, a classic pcap), a plane handed no interfaces, a row with no
/// facts, and a selector not read against the capture, every `iface` term is
/// undecided and never `no`.
#[test]
fn an_iface_term_without_names_or_interfaces_is_undecided() {
    let none = InterfaceNames::default();
    for selector in ["iface == eth0", "iface != eth0", "iface.all == eth0"] {
        assert_eq!(
            judged(selector, &none, Some(seen(&[0], false))),
            Truth::Unknown,
            "{selector}: no names"
        );
        assert_eq!(
            judged(selector, &none, Some(seen(&[], false))),
            Truth::Unknown,
            "{selector}: no interface"
        );
        let named = names(&[(0, 0, Some("eth0"))]);
        assert_eq!(
            judged(selector, &named, None),
            Truth::Unknown,
            "{selector}: no interfaces handed"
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
        // Not read against a capture: the name means no ids yet.
        let flow = FlowKey::serial_line();
        let messages = ["KeepAlive"];
        let facts = RowFacts::of(&messages, Some(0), None, 0, &flow, Direction::A, None)
            .with_interfaces(Some(seen(&[0], false)));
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
    let later = names(&[(0, 0, Some("eth0")), (1, 0, Some("eth1"))]);
    let flow = FlowKey::serial_line();
    let messages = ["KeepAlive"];
    let facts = RowFacts::of(&messages, Some(0), None, 0, &flow, Direction::A, None)
        .with_interfaces(Some(seen(&[0], false)));
    let filter = Filter::parse("iface == eth0").expect("compiles");
    let read = filter.interfaces_named_by(&first);
    assert_eq!(read.matches(&view(Some(facts))), Truth::Yes);
    assert_eq!(
        read.interfaces_named_by(&later).matches(&view(Some(facts))),
        Truth::Unknown
    );
}

/// The facts an `iface` term reads move after a row was judged, and only a
/// selector that reads them says so.
#[test]
fn only_an_iface_term_reads_the_moving_interfaces() {
    let moving = |selector: &str| Filter::parse(selector).expect("compiles").moving_facts();
    assert_eq!(
        moving("iface == eth0"),
        MovingFacts {
            word: false,
            interfaces: true
        }
    );
    assert_eq!(
        moving("iface.all != eth0 and zenoh == yes"),
        MovingFacts {
            word: true,
            interfaces: true
        }
    );
    assert_eq!(moving("link == udp"), MovingFacts::default());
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
    const SECTIONS_DISAGREE: u16 = 40003;
    const TWO_INTERFACES: u16 = 40004;
    const MORE_THAN_HELD: u16 = 40005;

    /// Two sections. The first describes `eth0`, `wlan0`, an interface with
    /// no name, and `eth3` to `eth6`, as ids 0 to 6; the second `eth0` again
    /// and `eth1` as ids 0 and 1, so id 1 is named twice, differently. And the
    /// end of the first section, where a capture read in two windows is cut.
    fn capture() -> (Vec<u8>, usize) {
        let mut file = section_header();
        for name in [
            Some("eth0"),
            Some("wlan0"),
            None,
            Some("eth3"),
            Some("eth4"),
            Some("eth5"),
            Some("eth6"),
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
        for interface in [3, 4, 5, 6, 0] {
            packet(&mut file, MORE_THAN_HELD, true, interface);
        }
        let first = file.len();
        file.extend(section_header());
        file.extend(interface(Some("eth0")));
        file.extend(interface(Some("eth1")));
        packet(&mut file, SECTIONS_DISAGREE, true, 1);
        (file, first)
    }

    /// The field document of `capture` under `selector`.
    fn document(d: &crate::Dissection, capture: &[u8], selector: &str) -> String {
        let filter = Filter::parse(selector).unwrap_or_else(|e| panic!("{selector}: {e}"));
        crate::fields_json::fields_json_where(d, capture, None, None, &filter)
    }

    /// The words of every row of a field document, by the lower end's port of
    /// its flow and the row's direction.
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

    /// Every row of each flow and direction named in `want` reads its word,
    /// and every flow of the capture is named.
    #[track_caller]
    fn assert_words(
        d: &crate::Dissection,
        capture: &[u8],
        selector: &str,
        want: &[(u16, &str, &str)],
    ) {
        let got = words(&document(d, capture, selector));
        assert_eq!(got.len(), want.len(), "{selector}: {got:?}");
        for &(port, direction, word) in want {
            let rows = got
                .get(&(u64::from(port), direction.to_string()))
                .unwrap_or_else(|| panic!("{selector}: no row of {port} {direction}: {got:?}"));
            assert!(
                !rows.is_empty() && rows.iter().all(|w| w == word),
                "{selector}: {port} {direction} reads {rows:?}, not {word}"
            );
        }
    }

    #[test]
    fn the_capture_names_its_interfaces_by_section() {
        let (file, _) = capture();
        let d = crate::Dissection::from_capture(&file).expect("the capture reads");
        let got: Vec<(usize, u32, Option<&str>)> = d
            .interface_names()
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
                (0, 5, Some("eth5")),
                (0, 6, Some("eth6")),
                (1, 0, Some("eth0")),
                (1, 1, Some("eth1")),
            ]
        );
    }

    /// The field document's rows, each judged by the interfaces of its
    /// direction: every operator, both readings of several interfaces, and the
    /// three interfaces the capture cannot name (no name, two names, one left
    /// out of a full list).
    #[test]
    fn the_field_document_judges_each_row_by_its_directions_interfaces() {
        let (file, _) = capture();
        let d = crate::Dissection::from_capture(&file).expect("the capture reads");
        let rows = |eth0: &'static str,
                    unnamed: &'static str,
                    disagree: &'static str,
                    two: &'static str,
                    more: &'static str| {
            alloc::vec![
                (BOTH_ON_ETH0, "a", eth0),
                (BOTH_ON_ETH0, "b", eth0),
                (UNNAMED, "a", unnamed),
                (SECTIONS_DISAGREE, "a", disagree),
                (TWO_INTERFACES, "a", two),
                (MORE_THAN_HELD, "a", more),
            ]
        };
        let u = "undecided";
        for (selector, want) in [
            ("iface == eth0", rows("yes", u, u, "yes", u)),
            ("iface != eth0", rows("no", u, u, "no", u)),
            ("iface == eth3", rows("no", u, u, "yes", "yes")),
            ("iface == wlan0", rows("no", u, u, "no", u)),
            ("iface == eth1", rows("no", u, u, "no", u)),
            ("iface in {wlan0, eth3}", rows("no", u, u, "yes", "yes")),
            ("iface not in {wlan0, eth3}", rows("yes", u, u, "no", "no")),
            ("iface.all == eth0", rows("yes", u, u, "no", "no")),
            ("iface.all != eth0", rows("no", u, u, "yes", "yes")),
            // The control: a term that reads no interface decides every row.
            ("link == udp", rows("yes", "yes", "yes", "yes", "yes")),
        ] {
            assert_words(&d, &file, selector, &want);
        }
    }

    /// A classic pcap describes no interface by name: every row is undecided.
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
                &[(BOTH_ON_ETH0, "a", word), (BOTH_ON_ETH0, "b", word)],
            );
        }
    }

    /// A capture followed in two windows names its interfaces as the whole
    /// file does, the second section numbered after the first; and a fold kept
    /// between the windows that reads the interfaces begins again, since a
    /// later section named an id the first had named otherwise.
    #[test]
    fn a_followed_capture_names_its_interfaces_and_moves_an_iface_fold() {
        let (file, first) = capture();
        let whole = crate::Dissection::from_capture(&file).expect("the capture reads");
        let mut cursor = crate::CaptureCursor::new();
        let mut d = crate::Dissection::new();
        d.follow_container(&mut cursor, &file[..first])
            .expect("the first window follows");
        let early = crate::node::session_grouping(&d);
        assert_eq!(d.interface_names().len(), 7);
        d.follow_container(&mut cursor, &file)
            .expect("the second window follows");
        assert_eq!(d.interface_names(), whole.interface_names());
        let later = crate::node::session_grouping(&d);
        let iface = MovingFacts {
            word: false,
            interfaces: true,
        };
        assert!(!early.continues_as(&later, iface), "id 1 was named again");
        assert!(early.continues_as(&later, MovingFacts::default()));
        assert!(early.continues_as(&early, iface));
    }

    /// A fold that reads the interfaces begins again when a direction it
    /// judged is read off one more interface, and not when it is read off the
    /// same one again.
    #[test]
    fn one_more_interface_on_a_direction_moves_an_iface_fold() {
        let mut head = section_header();
        head.extend(interface(Some("eth0")));
        head.extend(interface(Some("eth1")));
        head.extend(keep_alive(BOTH_ON_ETH0, true, 0, 1));
        for (next, moves) in [(1u32, true), (0, false)] {
            let mut file = head.clone();
            file.extend(keep_alive(BOTH_ON_ETH0, true, next, 2));
            let mut cursor = crate::CaptureCursor::new();
            let mut d = crate::Dissection::new();
            d.follow_container(&mut cursor, &head)
                .expect("the first window follows");
            let early = crate::node::session_grouping(&d);
            d.follow_container(&mut cursor, &file)
                .expect("the second window follows");
            let later = crate::node::session_grouping(&d);
            let iface = MovingFacts {
                word: false,
                interfaces: true,
            };
            assert_eq!(
                !early.continues_as(&later, iface),
                moves,
                "interface {next}"
            );
        }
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
    /// first names the document states, finds the words the document's
    /// interfaces give, and catches a library that reads another word.
    #[test]
    fn the_soundness_oracle_holds_the_iface_words_to_the_documents_interfaces() {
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
            !doors.asked.iter().any(|s| s == "iface == eth5"),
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
