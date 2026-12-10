// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The `time` term at the resolution of the clock that stamped a row's
//! packet ([`crate::filter`], "`time` compares at the capture's own
//! resolution"): two packets inside one millisecond are told apart by a
//! literal written to the microsecond or the nanosecond, and a packet whose
//! clock ticks more coarsely than the literal is undecided where its tick
//! straddles the literal's bound.

use crate::capture_time::TsResolution;
use crate::filter::{Content, Filter, Record, RecordView, RowFacts, Truth};
use crate::ip_facts::PacketInterface;
use crate::link::FlowKey;
use wz_session_core::passive::Direction;

/// 2026-11-23T03:04:00Z, in milliseconds since the Unix epoch.
const BASE_MS: u64 = 1_795_403_040_000;

/// `BASE_MS` in nanoseconds.
const BASE_NS: u64 = BASE_MS * 1_000_000;

/// `selector` over a record observed at `ns`, whose row's packet was
/// stamped by a clock of `resolution` (no row where it is `None`).
fn judged(selector: &str, ns: u64, resolution: Option<TsResolution>) -> Truth {
    let flow = FlowKey::serial_line();
    let messages = ["KeepAlive"];
    let row = resolution.map(|resolution| {
        RowFacts::of(&messages, Some(0), None, 0, &flow, Direction::A, None).with_interface(Some(
            PacketInterface {
                section: 0,
                id: 0,
                resolution,
            },
        ))
    });
    let view = RecordView {
        direction: Direction::A,
        keyexpr: None,
        kind: Record::None,
        payload_bytes: None,
        value: Content::Whole(b""),
        observed_at_ns: Some(ns),
        elapsed_ms: Some(0),
        unit_offset: Some(0),
        source_delay_ms: None,
        outcome: None,
        zid: None,
        receiver_zid: None,
        tree: None,
        row,
        e2e: None,
    };
    Filter::parse(selector)
        .unwrap_or_else(|e| panic!("{selector}: {e}"))
        .matches(&view)
}

#[track_caller]
fn assert_judged(ns: u64, resolution: Option<TsResolution>, cases: &[(&str, Truth)]) {
    for &(selector, want) in cases {
        assert_eq!(
            judged(selector, ns, resolution),
            want,
            "{selector} at {ns} ns, {resolution:?}"
        );
    }
}

/// Two packets of a microsecond clock 500 us apart inside one millisecond:
/// a literal to the microsecond tells them apart, a literal to the
/// millisecond holds both.
#[test]
fn a_microsecond_literal_tells_apart_two_packets_of_one_millisecond() {
    let micros = Some(TsResolution::MICROS);
    let early = BASE_NS + 250_000;
    let late = BASE_NS + 750_000;
    for (selector, at_early, at_late) in [
        ("time < 2026-11-23T03:04:00.000500Z", Truth::Yes, Truth::No),
        ("time >= 2026-11-23T03:04:00.000500Z", Truth::No, Truth::Yes),
        ("time == 2026-11-23T03:04:00.000250Z", Truth::Yes, Truth::No),
        ("time != 2026-11-23T03:04:00.000250Z", Truth::No, Truth::Yes),
        ("time <= 2026-11-23T03:04:00.000250Z", Truth::Yes, Truth::No),
        ("time > 2026-11-23T03:04:00.000250Z", Truth::No, Truth::Yes),
        ("time == 2026-11-23T03:04:00Z", Truth::Yes, Truth::Yes),
        ("time > 2026-11-23T03:04:00Z", Truth::No, Truth::No),
        ("time < 03:04:00.000500Z", Truth::Yes, Truth::No),
        ("time == 03:04:00.000750", Truth::No, Truth::Yes),
    ] {
        assert_judged(early, micros, &[(selector, at_early)]);
        assert_judged(late, micros, &[(selector, at_late)]);
    }
}

/// The same of a nanosecond clock, 100 ns apart.
#[test]
fn a_nanosecond_literal_tells_apart_two_packets_of_one_microsecond() {
    let nanos = Some(TsResolution::NANOS);
    let early = BASE_NS + 100;
    let late = BASE_NS + 200;
    for (selector, at_early, at_late) in [
        (
            "time < 2026-11-23T03:04:00.000000150Z",
            Truth::Yes,
            Truth::No,
        ),
        (
            "time == 2026-11-23T03:04:00.000000200Z",
            Truth::No,
            Truth::Yes,
        ),
        (
            "time == 2026-11-23T03:04:00.000000Z",
            Truth::Yes,
            Truth::Yes,
        ),
        ("time > 03:04:00.000000100Z", Truth::No, Truth::Yes),
    ] {
        assert_judged(early, nanos, &[(selector, at_early)]);
        assert_judged(late, nanos, &[(selector, at_late)]);
    }
    // Where the plane holds no clock for the row, the nanosecond decides.
    assert_judged(
        early,
        None,
        &[("time < 2026-11-23T03:04:00.000000150Z", Truth::Yes)],
    );
}

/// A clock coarser than the literal: the packet happened somewhere in its
/// tick, so a bound inside the tick leaves it undecided, and a bound outside
/// decides it.
#[test]
fn a_coarse_clock_is_undecided_where_its_tick_straddles_the_bound() {
    let millis = Some(TsResolution::MILLIS);
    assert_judged(
        BASE_NS,
        millis,
        &[
            ("time < 2026-11-23T03:04:00.000250Z", Truth::Unknown),
            ("time == 2026-11-23T03:04:00.000250Z", Truth::Unknown),
            ("time != 2026-11-23T03:04:00.000250Z", Truth::Unknown),
            ("time < 2026-11-23T03:04:00.001Z", Truth::Yes),
            ("time >= 2026-11-23T03:04:00Z", Truth::Yes),
            ("time == 2026-11-23T03:04:00Z", Truth::Yes),
            ("time > 2026-11-23T03:04:00.000Z", Truth::No),
        ],
    );
    let seconds = TsResolution::from_if_tsresol(0);
    assert_eq!(seconds.ticks_per_second(), Some(1));
    assert_judged(
        BASE_NS,
        Some(seconds),
        &[
            ("time == 2026-11-23T03:04:00.500Z", Truth::Unknown),
            ("time < 2026-11-23T03:04:01Z", Truth::Yes),
            ("time >= 2026-11-23T03:04:00Z", Truth::Yes),
            ("time > 2026-11-23T03:04:00.998Z", Truth::Unknown),
        ],
    );
}

/// A tenth place of a second names an instant no packet is kept to, and is
/// refused rather than rounded.
#[test]
fn a_literal_finer_than_the_nanosecond_is_refused() {
    for selector in [
        "time < 2026-11-23T03:04:00.0000000001Z",
        "time < 03:04:00.0000000001",
    ] {
        assert!(Filter::parse(selector).is_err(), "{selector}");
    }
    assert!(Filter::parse("time < 2026-11-23T03:04:00.000000001Z").is_ok());
}

#[cfg(all(feature = "dissect", feature = "network-codecs"))]
mod documents {
    use alloc::string::String;
    use alloc::vec::Vec;

    use super::BASE_MS;
    use crate::filter::Filter;
    use wz_session_core::json5::{self, Json5Value};

    const LOW: [u8; 4] = [10, 0, 0, 1];
    const HIGH: [u8; 4] = [10, 0, 0, 2];

    fn keep_alive() -> Vec<u8> {
        let wire = [wz_session_core::wire_const::T_MID_KEEP_ALIVE];
        crate::datagram_tests::udp_packet(LOW, 40001, HIGH, 7447, &wire)
    }

    /// The words of every row of `capture`'s field document under
    /// `selector`, in the document's order.
    fn words(capture: &[u8], selector: &str) -> Vec<String> {
        fn walk(value: &Json5Value, out: &mut Vec<String>) {
            match value {
                Json5Value::Object(entries) => {
                    if let Some(Json5Value::String(word)) = value.get("selected") {
                        out.push(word.clone());
                    }
                    for (_, v) in entries {
                        walk(v, out);
                    }
                }
                Json5Value::Array(items) => items.iter().for_each(|i| walk(i, out)),
                _ => {}
            }
        }
        let d = crate::Dissection::from_capture(capture).expect("the capture reads");
        let filter = Filter::parse(selector).unwrap_or_else(|e| panic!("{selector}: {e}"));
        let doc = crate::fields_json::fields_json_where(&d, capture, None, None, &filter);
        let mut out = Vec::new();
        walk(&json5::parse(&doc).expect("the document is JSON"), &mut out);
        out
    }

    /// A pcapng interface of `if_tsresol` `tsresol` and two packets of it,
    /// `ticks` of that clock since the epoch.
    fn pcapng(tsresol: u8, ticks: [u64; 2]) -> Vec<u8> {
        let packet = keep_alive();
        crate::pcapng::write(
            &[(crate::link::LINKTYPE_ETHERNET, tsresol)],
            &[
                (0, ticks[0], packet.as_slice()),
                (0, ticks[1], packet.as_slice()),
            ],
        )
    }

    #[test]
    fn a_microsecond_pcapng_is_selected_to_the_microsecond() {
        let base = BASE_MS * 1_000;
        let file = pcapng(6, [base + 250, base + 750]);
        assert_eq!(
            words(&file, "time < 2026-11-23T03:04:00.000500Z"),
            ["yes", "no"]
        );
        assert_eq!(
            words(&file, "time == 2026-11-23T03:04:00.000750Z"),
            ["no", "yes"]
        );
        assert_eq!(words(&file, "time == 2026-11-23T03:04:00Z"), ["yes", "yes"]);
    }

    #[test]
    fn a_nanosecond_pcapng_is_selected_to_the_nanosecond() {
        let base = BASE_MS * 1_000_000;
        let file = pcapng(9, [base + 100, base + 200]);
        assert_eq!(
            words(&file, "time < 2026-11-23T03:04:00.000000150Z"),
            ["yes", "no"]
        );
        assert_eq!(
            words(&file, "time >= 2026-11-23T03:04:00.000000200Z"),
            ["no", "yes"]
        );
    }

    #[test]
    fn a_nanosecond_pcap_is_selected_to_the_nanosecond() {
        let packet = keep_alive();
        let seconds = u32::try_from(BASE_MS / 1_000).expect("a u32 of seconds");
        let file = crate::pcap::write_as(
            false,
            crate::pcap::TimestampUnit::Nanoseconds,
            crate::link::LINKTYPE_ETHERNET,
            &[
                (seconds, 100, packet.as_slice()),
                (seconds, 200, packet.as_slice()),
            ],
        );
        assert_eq!(
            words(&file, "time < 2026-11-23T03:04:00.000000150Z"),
            ["yes", "no"]
        );
        // The microsecond file of the same instants holds both in one tick.
        let micro = crate::pcap::write(
            crate::link::LINKTYPE_ETHERNET,
            &[
                (seconds, 0, packet.as_slice()),
                (seconds, 0, packet.as_slice()),
            ],
        );
        assert_eq!(
            words(&micro, "time < 2026-11-23T03:04:00.000000150Z"),
            ["undecided", "undecided"]
        );
    }

    /// A millisecond pcapng's tick straddles a microsecond bound.
    #[test]
    fn a_millisecond_pcapng_is_undecided_inside_its_tick() {
        let file = pcapng(3, [BASE_MS, BASE_MS + 1]);
        assert_eq!(
            words(&file, "time < 2026-11-23T03:04:00.000250Z"),
            ["undecided", "no"]
        );
        assert_eq!(
            words(&file, "time < 2026-11-23T03:04:00.001Z"),
            ["yes", "no"]
        );
    }
}
