// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The byte record: what it keeps, what it refuses and counts, and how a reader lends it.

use alloc::string::String;
use alloc::vec::Vec;

use super::super::{hello_wire, window::ScoutWindow, ScoutParams};
use super::*;

/// The zid's first byte of each Hello, in the order `hellos` yields them.
fn zids<'a>(hellos: impl Iterator<Item = TableHello<'a>>) -> Vec<u8> {
    hellos
        .map(|hello| hello.read(&mut []).expect("a recorded Hello reads").zid[0])
        .collect()
}

/// Stage and commit `bytes` as a survey window does: whether it was staged.
fn take(table: &mut HelloTable, bytes: &[u8]) -> bool {
    let staged = table.stage(bytes, false);
    if staged {
        table.commit();
    }
    staged
}

/// The bytes `table` lends the next datagram: past the Hellos it keeps, where a window reads it.
fn room(table: &mut HelloTable<'_>) -> usize {
    let (record, bytes) = table.reading();
    bytes.len().saturating_sub(record.read_from())
}

/// A Hello is kept whole and read back as it arrived: its version, role, zid and every locator in
/// wire order, none skipped. Turned red by a read that drops or reorders a locator.
#[test]
fn a_hello_is_kept_whole_and_read_back() {
    let mut bytes = alloc::vec![0; TEST_TABLE_BYTES];
    let mut table = HelloTable::over(&mut bytes).expect("the bytes hold the marks");
    let wire = hello_wire(
        1,
        &[0x42, 0x01],
        &["tcp/10.0.0.1:7447", "udp/10.0.0.1:7447", "tcp/[::1]:7447"],
    );
    assert!(take(&mut table, &wire));
    let hello = table.first().expect("one Hello recorded");
    assert_eq!(hello.bytes(), wire.as_slice());
    let mut views = [""; caps::SCOUT_HELLO_LOCATORS];
    let summary = hello.read(&mut views).expect("it reads");
    assert_eq!(summary.version, wz_codecs::wire_const::PROTOCOL_VERSION);
    assert_eq!(summary.whatami, WhatAmI::Peer);
    assert_eq!(summary.zid, [0x42, 0x01]);
    assert_eq!((summary.kept, summary.skipped), (3, 0));
    assert_eq!(
        views[..3],
        ["tcp/10.0.0.1:7447", "udp/10.0.0.1:7447", "tcp/[::1]:7447"]
    );
}

/// The table keeps every locator a Hello advertised, more than a reader lends; a reader lends as
/// many as its views hold and counts the rest. Turned red by a record that drops the locators past
/// `SCOUT_HELLO_LOCATORS`, or a read that writes past its views.
#[test]
fn a_reader_lends_as_many_locators_as_its_views_and_counts_the_rest() {
    let advertised: Vec<String> = (0..=caps::SCOUT_HELLO_LOCATORS)
        .map(|k| alloc::format!("tcp/10.0.0.{k}:7447"))
        .collect();
    let refs: Vec<&str> = advertised.iter().map(String::as_str).collect();
    let mut bytes = alloc::vec![0; TEST_TABLE_BYTES];
    let mut table = HelloTable::over(&mut bytes).expect("the bytes hold the marks");
    assert!(take(&mut table, &hello_wire(0, &[0x11], &refs)));
    let hello = table.first().expect("recorded whole");
    let mut views = [""; caps::SCOUT_HELLO_LOCATORS];
    let summary = hello.read(&mut views).expect("it reads");
    assert_eq!(
        (summary.kept, summary.skipped),
        (caps::SCOUT_HELLO_LOCATORS, 1)
    );
    assert_eq!(views.as_slice(), &refs[..caps::SCOUT_HELLO_LOCATORS]);
    let mut one = [""];
    let summary = hello.read(&mut one).expect("it reads");
    assert_eq!(
        (summary.kept, summary.skipped),
        (1, caps::SCOUT_HELLO_LOCATORS)
    );
    assert_eq!(one, [refs[0]]);
}

/// A locator of exactly `MAX_LOCATOR_LEN` bytes is lent and one a byte longer is skipped, never
/// cut short, and counted; where the limit is past what the codec reads of a locator, the longest
/// it reads is lent and a Hello with a longer one is not taken. Turned red by a read that lends a
/// locator the runtime limits refuse, or a codec that reads a longer one than the read allows for.
#[test]
fn a_locator_longer_than_the_limit_is_skipped_never_cut() {
    let most = caps::MAX_LOCATOR_LEN.min(WIRE_LOCATOR_MAX);
    let exact = "e".repeat(most);
    let long = "l".repeat(most + 1);
    let both = hello_wire(0, &[0x11], &[&long, &exact]);
    let mut bytes = alloc::vec![0; MARKS_BYTES + both.len()];
    let mut table = HelloTable::over(&mut bytes).expect("the bytes hold the marks");
    let read = most < WIRE_LOCATOR_MAX;
    assert_eq!(take(&mut table, &both), read, "the codec reads the longer");
    if !read {
        assert!(take(&mut table, &hello_wire(0, &[0x11], &[&exact])));
    }
    let mut views = [""; caps::SCOUT_HELLO_LOCATORS];
    let summary = table
        .first()
        .and_then(|hello| hello.read(&mut views))
        .expect("it reads");
    assert_eq!((summary.kept, summary.skipped), (1, usize::from(read)));
    assert_eq!(views[0], exact);
}

/// The table records `MAX_SCOUT_HELLOS` Hellos and counts the next, and delivers them last
/// responder first. Turned red by a table that grows past its count.
#[test]
fn a_hello_past_the_count_is_refused_and_counted() {
    let mut bytes = alloc::vec![0; TEST_TABLE_BYTES];
    let mut table = HelloTable::over(&mut bytes).expect("the bytes hold the marks");
    for zid in 1..=caps::MAX_SCOUT_HELLOS {
        let zid = u8::try_from(zid).expect("a few Hellos");
        assert!(take(
            &mut table,
            &hello_wire(0, &[zid], &["tcp/10.0.0.1:7447"])
        ));
    }
    assert!(
        take(&mut table, &hello_wire(0, &[0xEE], &["tcp/10.0.0.1:7447"])),
        "still a Hello"
    );
    assert_eq!((table.len(), table.refused()), (caps::MAX_SCOUT_HELLOS, 1));
    let mut seen = Vec::new();
    let delivered = table.deliver_in_upstream_order(|hello| {
        seen.push(hello.read(&mut []).expect("it reads").zid[0]);
    });
    assert_eq!(delivered, caps::MAX_SCOUT_HELLOS);
    let expected: Vec<u8> = (1..=caps::MAX_SCOUT_HELLOS)
        .rev()
        .map(|zid| u8::try_from(zid).expect("a few Hellos"))
        .collect();
    assert_eq!(seen, expected);
}

/// The one edge a byte record moves: Hellos larger than a row fill the arena before its count, the
/// one that does not fit is counted, and a smaller one that still fits after it is recorded. A
/// row is the build's: its Hellos hold as many locators as a row's bytes hold whatever the build's
/// `MAX_LOCATOR_LEN`. Turned red by a table that writes past its arena, or stops recording at the
/// first refusal.
#[test]
fn a_hello_past_the_bytes_is_refused_and_counted() {
    let row = FIRST_HELLO_BYTES;
    // Each locator's length fits the one byte the wire writes it in, and the Hello holds one past
    // the locators with their lengths a row holds.
    let tail = "x".repeat(100);
    let per_locator = alloc::format!("tcp/192.168.100.000:7447/{tail}").len() + 1;
    let locators: Vec<String> = (0..=row / per_locator)
        .map(|k| alloc::format!("tcp/192.168.100.{k:03}:7447/{tail}"))
        .collect();
    let refs: Vec<&str> = locators.iter().map(String::as_str).collect();
    let large = |zid: u8| hello_wire(0, &[zid], &refs);
    let size = large(1).len();
    assert!(size > row, "CONTROL: a Hello larger than a row");
    let arena = TEST_TABLE_BYTES - MARKS_BYTES;
    let fit = arena / size;
    assert!(
        fit < caps::MAX_SCOUT_HELLOS,
        "CONTROL: the bytes bind before the count"
    );
    let mut bytes = alloc::vec![0; TEST_TABLE_BYTES];
    let mut table = HelloTable::over(&mut bytes).expect("the bytes hold the marks");
    // Zids from 1: the all-zero zid names no node and is not taken.
    for zid in 1..=fit + 1 {
        assert!(take(
            &mut table,
            &large(u8::try_from(zid).expect("a few Hellos"))
        ));
    }
    assert_eq!((table.len(), table.refused()), (fit, 1));
    let small = hello_wire(0, &[0xEE], &["tcp/10.0.0.1:7447"]);
    if fit * size + small.len() <= arena {
        assert!(take(&mut table, &small));
        assert_eq!((table.len(), table.refused()), (fit + 1, 1));
    }
    assert_eq!(zids(table.iter()).first(), Some(&1));
}

/// What a window does not take stages nothing: a Hello that does not decode, one naming a zero
/// zid, one whose role bits name no role, and, for a lookup, one with no locator, which a survey
/// takes. Turned red by a record that stages a Hello the window must not advance on.
#[test]
fn a_hello_the_window_does_not_take_stages_nothing() {
    let mut bytes = alloc::vec![0; TEST_TABLE_BYTES];
    let mut table = HelloTable::over(&mut bytes).expect("the bytes hold the marks");
    assert!(!table.stage(&[wz_codecs::wire_const::S_MID_HELLO, 0x09], false));
    assert!(!table.stage(&hello_wire(0, &[0, 0], &["tcp/10.0.0.1:7447"]), false));
    assert!(!table.stage(&hello_wire(0b11, &[0x32], &["tcp/10.0.0.1:7447"]), false));
    let locatorless = hello_wire(0, &[0x33], &[]);
    assert!(!table.stage(&locatorless, true));
    assert!(table.stage(&locatorless, false));
    table.commit();
    assert_eq!(zids(table.iter()), [0x33]);
}

/// A Hello whose chain carries an unknown mandatory extension is recorded exactly when the table's
/// rule reads past it, whatever the build's preset: refused until its host asks, as zenoh-pico's
/// scout reads it, and taken once the host asks to read past. Turned red by a stage that reads the
/// chain under the build's rule rather than the table's.
#[test]
fn a_hellos_chain_is_read_by_the_tables_rule() {
    let mut wire = hello_wire(0, &[0x0A, 0x0B], &[]);
    wire[0] |= 0x80;
    wire.push(0x15);
    let mut bytes = alloc::vec![0; TEST_TABLE_BYTES];
    let mut table = HelloTable::over(&mut bytes).expect("the bytes hold the marks");
    assert!(!table.stage(&wire, false), "zenoh-pico's until asked");
    table.read_chains_by(ScoutingExtRule::ReadPast, ChainRules::BUILD);
    assert_eq!(
        table.stage(&wire, false),
        cfg!(feature = "scouting-ext-read-past"),
        "read past once asked, in a build that can"
    );
}

/// A cleared table holds nothing and refuses nothing, its room is all its bytes again, and a
/// commit with nothing staged is counted. Turned red by a clear that keeps a count or the end of
/// the Hellos it held.
#[test]
fn a_cleared_table_holds_nothing() {
    let mut bytes = alloc::vec![0; TEST_TABLE_BYTES];
    let mut table = HelloTable::over(&mut bytes).expect("the bytes hold the marks");
    assert!(take(
        &mut table,
        &hello_wire(0, &[0x11], &["tcp/10.0.0.1:7447"])
    ));
    table.commit();
    assert_eq!((table.len(), table.refused()), (1, 1));
    table.clear();
    assert!(table.is_empty() && table.refused() == 0 && table.first().is_none());
    assert_eq!(
        room(&mut table),
        TEST_TABLE_BYTES - MARKS_BYTES,
        "the room is all the bytes after the marks"
    );
}

/// A table's marks lie in the head of the bytes it is lent: bytes too short for them hold no table,
/// and bytes that hold the marks alone hold a table with no room, which counts the Hello it is
/// handed. Turned red by a table that lays its marks anywhere but the head, or takes fewer bytes
/// for them than `MARKS_BYTES`.
#[test]
fn a_tables_marks_take_the_head_of_its_bytes() {
    let mut short = alloc::vec![0; MARKS_BYTES - 1];
    assert!(HelloTable::over(&mut short).is_none());
    let mut marks_alone = alloc::vec![0; MARKS_BYTES];
    let mut table = HelloTable::over(&mut marks_alone).expect("the bytes hold the marks");
    assert_eq!(room(&mut table), 0, "no room after the marks");
    assert!(take(
        &mut table,
        &hello_wire(0, &[0x11], &["tcp/10.0.0.1:7447"])
    ));
    assert_eq!((table.len(), table.refused()), (0, 1));
}

/// A table records its Hellos in at most `MOST_RECORD_BYTES` after its marks, where it keeps each
/// end in 16 bits, and leaves the bytes past them alone. Turned red by a room that reaches past
/// them, where an end would no longer fit its mark.
#[test]
fn a_table_records_in_no_more_than_its_most_bytes() {
    let mut bytes = alloc::vec![0; MARKS_BYTES + MOST_RECORD_BYTES + 100];
    let mut table = HelloTable::over(&mut bytes).expect("the bytes hold the marks");
    assert_eq!(room(&mut table), MOST_RECORD_BYTES);
}

/// The count of Hellos refused is no 16-bit mark: nothing bounds how many a window is handed. And
/// a cleared table keeps how its host asked it to read a Hello's chain. Turned red by a count that
/// wraps or stops at 16 bits, or a clear that drops the table's rules.
#[test]
fn a_tables_refusals_are_counted_past_16_bits_and_its_rules_outlive_a_clear() {
    let mut bytes = alloc::vec![0; TEST_TABLE_BYTES];
    let mut table = HelloTable::over(&mut bytes).expect("the bytes hold the marks");
    table.read_chains_by(ScoutingExtRule::ReadPast, ChainRules::BUILD);
    for _ in 0..=0x1_0000 {
        table.commit();
    }
    assert_eq!(table.refused(), 0x1_0001);
    table.clear();
    assert_eq!(table.refused(), 0);
    assert_eq!(table.chains(), ScoutingExtRule::ReadPast);
}

/// Hellos of different lengths are handed over last first, each read from its own bytes, and a
/// table with none, new or cleared, hands over none. Turned red by a delivery that reads a Hello
/// between another's bounds, or one that walks the entries of an earlier window.
#[test]
fn hellos_of_different_lengths_are_delivered_last_first_each_whole() {
    let mut bytes = alloc::vec![0; TEST_TABLE_BYTES];
    let mut table = HelloTable::over(&mut bytes).expect("the bytes hold the marks");
    assert_eq!(
        table.deliver_in_upstream_order(|_| panic!("a new table holds none")),
        0
    );
    let hellos: [(u8, &[&str]); 3] = [
        (0x11, &["tcp/10.0.0.1:7447"]),
        (0x22, &["tcp/10.0.0.2:7447", "udp/10.0.0.2:7447"]),
        (0x33, &[]),
    ];
    for (zid, locators) in hellos {
        assert!(take(&mut table, &hello_wire(0, &[zid], locators)));
    }
    let mut seen: Vec<(u8, Vec<String>)> = Vec::new();
    let delivered = table.deliver_in_upstream_order(|hello| {
        let mut views = [""; caps::SCOUT_HELLO_LOCATORS];
        let summary = hello.read(&mut views).expect("a recorded Hello reads");
        let locators = views[..summary.kept]
            .iter()
            .map(|view| String::from(*view))
            .collect();
        seen.push((summary.zid[0], locators));
    });
    assert_eq!(delivered, 3);
    let expected: Vec<(u8, Vec<String>)> = hellos
        .iter()
        .rev()
        .map(|(zid, locators)| {
            (
                *zid,
                locators.iter().map(|text| String::from(*text)).collect(),
            )
        })
        .collect();
    assert_eq!(seen, expected);
    table.clear();
    assert_eq!(
        table.deliver_in_upstream_order(|_| panic!("a cleared table holds none")),
        0
    );
}

/// A survey window, its Scout sent at the start of its budget.
fn survey() -> ScoutWindow {
    let mut window = ScoutWindow::new(ScoutParams {
        what: 0b011,
        zid: None,
        timeout_ms: 1_000,
        exit_on_first: false,
    });
    let _ = window.open();
    window.sent(0, true);
    window
}

/// Read `wire` into the room `table` lends, as a window's socket does, whole or cut short at the
/// end of the room, and hand what was read to `window`: whether the table kept it.
fn read_in_place(table: &mut HelloTable<'_>, window: &mut ScoutWindow, wire: &[u8]) -> bool {
    let held = table.len();
    let (mut record, bytes) = table.reading();
    let room = bytes.get_mut(record.read_from()..).unwrap_or_default();
    if let Some(head) = room.get_mut(..wire.len()) {
        head.copy_from_slice(wire);
        window.datagram(&mut record, head);
    } else {
        let cut = room.len();
        room.copy_from_slice(&wire[..cut]);
        window.cut(&mut record, room);
    }
    table.len() > held
}

/// A Hello read into the room a table lends is kept where it was read, and the next room follows
/// it, so the Hello after it is read past it and both read back whole in arrival order. Turned red
/// by a room that starts anywhere but after the Hellos kept, or a commit in place that keeps
/// nothing.
#[test]
fn a_hello_read_in_place_is_kept_where_it_was_read() {
    let mut bytes = alloc::vec![0; TEST_TABLE_BYTES];
    let mut table = HelloTable::over(&mut bytes).expect("the bytes hold the marks");
    let mut window = survey();
    let first = hello_wire(0, &[0x11], &["tcp/10.0.0.1:7447"]);
    let second = hello_wire(0, &[0x22], &["tcp/10.0.0.2:7447", "udp/10.0.0.2:7447"]);
    assert!(read_in_place(&mut table, &mut window, &first));
    assert_eq!(
        room(&mut table),
        TEST_TABLE_BYTES - MARKS_BYTES - first.len(),
        "the next room follows the first"
    );
    assert!(read_in_place(&mut table, &mut window, &second));
    assert_eq!(zids(table.iter()), [0x11, 0x22]);
    assert_eq!(table.first().map(TableHello::bytes), Some(first.as_slice()));
    assert_eq!(table.refused(), 0);
}

/// A Hello read in place into a table whose rows are all taken is taken by the window, counted,
/// and not kept, so the room it was read into is the next read's. Turned red by a table that keeps
/// a Hello past its count, or a room that moves past one it refused.
#[test]
fn a_hello_read_in_place_past_the_count_is_counted_and_not_kept() {
    let mut bytes = alloc::vec![0; TEST_TABLE_BYTES];
    let mut table = HelloTable::over(&mut bytes).expect("the bytes hold the marks");
    for zid in 1..=caps::MAX_SCOUT_HELLOS {
        let zid = u8::try_from(zid).expect("a few Hellos");
        assert!(take(
            &mut table,
            &hello_wire(0, &[zid], &["tcp/10.0.0.1:7447"])
        ));
    }
    let before = room(&mut table);
    let mut window = survey();
    let past = hello_wire(0, &[0xEE], &["tcp/10.0.0.1:7447"]);
    assert!(!read_in_place(&mut table, &mut window, &past));
    assert_eq!((table.len(), table.refused()), (caps::MAX_SCOUT_HELLOS, 1));
    assert_eq!(room(&mut table), before, "the room is the next read's");
}

/// A datagram longer than the room a table has left is read cut short: one whose header names a
/// Hello is counted as a Hello the table had no room for, one that names another message is not,
/// and neither is kept. Turned red by a cut Hello left uncounted, a cut Scout counted, or a cut
/// datagram recorded.
#[test]
fn a_datagram_cut_short_is_counted_only_when_it_names_a_hello() {
    let first = hello_wire(0, &[0x11], &["tcp/10.0.0.1:7447"]);
    let mut bytes = alloc::vec![0; MARKS_BYTES + first.len() + 4];
    let mut table = HelloTable::over(&mut bytes).expect("the bytes hold the marks");
    let mut window = survey();
    assert!(read_in_place(&mut table, &mut window, &first));
    let longer = hello_wire(0, &[0x22], &["tcp/10.0.0.2:7447"]);
    assert!(!read_in_place(&mut table, &mut window, &longer));
    assert_eq!((table.len(), table.refused()), (1, 1));
    let scout = [wz_codecs::wire_const::S_MID_SCOUT; 16];
    assert!(!read_in_place(&mut table, &mut window, &scout));
    assert_eq!(
        (table.len(), table.refused()),
        (1, 1),
        "a Scout is no Hello"
    );
    assert_eq!(zids(table.iter()), [0x11]);
}

/// Read `arriving` in turn into `record` for a window that ends at its first Hello, over a socket
/// that hands a datagram longer than its buffer to nobody: how many were handed on.
fn read_first(record: &mut FirstHello, arriving: &[&[u8]]) -> usize {
    let mut window = ScoutWindow::new(ScoutParams {
        what: 0b011,
        zid: None,
        timeout_ms: 1_000,
        exit_on_first: true,
    });
    let _ = window.open();
    window.sent(0, true);
    let mut read = 0;
    let mut table = record.table();
    let (mut mark, bytes) = table.reading();
    let room = bytes.get_mut(mark.read_from()..).unwrap_or_default();
    for datagram in arriving {
        let Some(head) = room.get_mut(..datagram.len()) else {
            continue;
        };
        read += 1;
        head.copy_from_slice(datagram);
        window.datagram(&mut mark, head);
        if window.resolved() {
            break;
        }
    }
    read
}

/// A lookup's record keeps the first Hello it takes whole, reading none after it, and a cleared
/// record keeps none and takes the next. Turned red by a later Hello read over the first, or a
/// clear that keeps it.
#[test]
fn a_lookups_record_keeps_the_first_hello_and_passes_over_the_rest() {
    let mut record = FirstHello::new();
    assert!(record.hello().is_none(), "none before a window took one");
    let first = hello_wire(1, &[0x42], &["tcp/10.0.0.1:7447", "tcp/10.0.0.2:7447"]);
    let later = hello_wire(1, &[0x43], &["tcp/10.0.0.3:7447", "tcp/10.0.0.4:7447"]);
    assert_eq!(
        read_first(&mut record, &[&first, &later]),
        1,
        "the later is not read"
    );
    assert_eq!(
        read_first(&mut record, &[&later]),
        0,
        "nor by a later round"
    );
    let hello = record.hello().expect("the first is kept");
    assert_eq!(hello.bytes(), first.as_slice());
    let mut views = [""; 2];
    let summary = hello.read(&mut views).expect("it reads");
    assert_eq!(summary.zid, [0x42]);
    assert_eq!(views, ["tcp/10.0.0.1:7447", "tcp/10.0.0.2:7447"]);
    record.clear();
    assert!(record.hello().is_none());
    assert_eq!(read_first(&mut record, &[&later]), 1);
    assert_eq!(
        record
            .hello()
            .and_then(|h| h.read(&mut []))
            .map(|s| s.zid[0]),
        Some(0x43)
    );
}

/// A lookup's record holds one Hello of the build's `SCOUT_HELLO_LOCATORS` locators of
/// `MAX_LOCATOR_LEN`, the largest a table's row is sized for, and the record's bytes are its
/// storage's. Turned red by a record sized by another bound than the Hello's, or bytes that are
/// not its storage's.
#[test]
fn a_lookups_record_holds_one_hello_of_the_builds_largest() {
    assert_eq!(
        FIRST_HELLO_BYTES,
        hello_wire_bytes(caps::SCOUT_HELLO_LOCATORS, caps::MAX_LOCATOR_LEN)
    );
    assert_eq!(
        core::mem::size_of_val(&FirstHello::new().bytes),
        FIRST_HELLO_BYTES
    );
}

/// A lookup's record does not advance its window on a Hello it cannot use or keep: one with no
/// locator, one naming a zero zid, one whose role bits name no role, and one longer than its bytes,
/// so the window waits for one it can keep; the CONTROL, a Hello that fits, is taken. Turned red by
/// a record that keeps any of them.
#[test]
fn a_lookups_record_waits_past_a_hello_it_cannot_keep() {
    let mut record = FirstHello::new();
    // Each locator's length fits the one byte the wire writes it in, and the Hello holds one past
    // the locators with their lengths the record's bytes hold, whatever the build's bounds.
    let long = String::from("tcp/") + &"a".repeat(100) + ":7447";
    let many = alloc::vec![long.as_str(); FIRST_HELLO_BYTES / (long.len() + 1) + 1];
    let too_long = hello_wire(0, &[0x34], &many);
    assert!(too_long.len() > FIRST_HELLO_BYTES);
    let unusable = [
        hello_wire(0, &[0x33], &[]),
        hello_wire(0, &[0, 0], &["tcp/10.0.0.1:7447"]),
        hello_wire(0b11, &[0x32], &["tcp/10.0.0.1:7447"]),
        too_long,
    ];
    let unusable: Vec<&[u8]> = unusable.iter().map(|wire| &wire[..]).collect();
    assert_eq!(read_first(&mut record, &unusable), 3, "the long one is not");
    assert!(record.hello().is_none());
    let fits = hello_wire(0, &[0x35], &["tcp/10.0.0.1:7447"]);
    assert_eq!(read_first(&mut record, &[&fits]), 1);
    assert!(record.hello().is_some(), "CONTROL");
}
