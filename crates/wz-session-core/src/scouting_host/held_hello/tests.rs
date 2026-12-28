// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The one Hello a window holds: what it takes, how a reader is lent it, and when it is let go of.

use alloc::string::String;
use alloc::vec::Vec;

use super::super::{hello_wire, window::ScoutWindow, ScoutParams};
use super::*;

/// Stage and commit `bytes` as a survey's window does: whether it was staged.
fn take(marks: &mut HelloMarks, bytes: &[u8]) -> bool {
    let staged = marks.stage(bytes, false);
    if staged {
        marks.commit();
    }
    staged
}

/// The Hello read, with every locator a reader that takes `most` of them past the first `from` is
/// lent.
fn read<'a>(hello: HeldHello<'a>, from: usize, most: usize) -> (HelloSummary<'a>, Vec<&'a str>) {
    let mut lent = Vec::new();
    let summary = hello
        .read_each(from, &mut |locator| {
            let takes = lent.len() < most;
            if takes {
                lent.push(locator);
            }
            takes
        })
        .expect("a Hello held reads");
    (summary, lent)
}

/// A Hello is held whole and read back as it arrived: its version, role, zid and every locator in
/// wire order. Turned red by a read that drops or reorders a locator.
#[test]
fn a_hello_is_held_whole_and_read_back() {
    let locators = ["tcp/10.0.0.1:7447", "udp/10.0.0.1:7447", "tcp/[::1]:7447"];
    let wire = hello_wire(1, &[0x42, 0x01], &locators);
    let mut marks = HelloMarks::new();
    assert!(!marks.holds() && marks.hello(&wire).is_none(), "none yet");
    assert!(take(&mut marks, &wire));
    let hello = marks.hello(&wire).expect("one Hello held");
    assert_eq!(hello.bytes(), wire.as_slice());
    let (summary, lent) = read(hello, 0, usize::MAX);
    assert_eq!(summary.version, wz_codecs::wire_const::PROTOCOL_VERSION);
    assert_eq!(summary.whatami, WhatAmI::Peer);
    assert_eq!(summary.zid, [0x42, 0x01]);
    assert_eq!(summary.locators, 3);
    assert_eq!(lent, locators);
}

/// A reader is lent as many locators as it takes, however many the Hello carries, and reads on
/// from where it stopped until it was lent each one once: more than `SCOUT_HELLO_LOCATORS`, which
/// bounds no Hello. Turned red by a read bounded by the build, one that goes on past a reader that
/// takes no more, or one that begins anywhere but where it is told.
#[test]
fn a_reader_is_lent_every_locator_as_many_at_a_time_as_it_takes() {
    let advertised: Vec<String> = (0..caps::SCOUT_HELLO_LOCATORS + 4)
        .map(|k| alloc::format!("tcp/10.0.0.{k}:7447"))
        .collect();
    let refs: Vec<&str> = advertised.iter().map(String::as_str).collect();
    let wire = hello_wire(0, &[0x11], &refs);
    let mut marks = HelloMarks::new();
    assert!(take(&mut marks, &wire));
    let hello = marks.hello(&wire).expect("one Hello held");
    assert_eq!(read(hello, 0, usize::MAX).1, refs);
    let mut lent = Vec::new();
    for _ in 0..refs.len().div_ceil(3) {
        let (summary, part) = read(hello, lent.len(), 3);
        assert_eq!(summary.locators, refs.len(), "the count is the Hello's");
        assert!(!part.is_empty() && part.len() <= 3);
        lent.extend(part);
    }
    assert_eq!(lent, refs, "each once, in order");
    assert!(
        read(hello, refs.len(), 3).1.is_empty(),
        "none past the last"
    );
}

/// A lookup's row takes a locator of `MAX_LOCATOR_LEN` bytes and none longer, but where the limit
/// is past what the codec reads of a locator. Turned red by a judgement by another limit.
#[test]
fn a_locator_is_admitted_up_to_the_builds_longest() {
    assert!(admits_locator(caps::MAX_LOCATOR_LEN.min(WIRE_LOCATOR_MAX)));
    assert_eq!(
        admits_locator(caps::MAX_LOCATOR_LEN + 1),
        caps::MAX_LOCATOR_LEN >= WIRE_LOCATOR_MAX
    );
}

/// What a window does not take stages nothing: a Hello that does not decode, one naming a zero
/// zid, one whose role bits name no role, and, for a lookup, one with no locator, which a survey
/// takes. Turned red by a record that stages a Hello the window must not advance on.
#[test]
fn a_hello_the_window_does_not_take_stages_nothing() {
    let mut marks = HelloMarks::new();
    assert!(!marks.stage(&[wz_codecs::wire_const::S_MID_HELLO, 0x09], false));
    assert!(!marks.stage(&hello_wire(0, &[0, 0], &["tcp/10.0.0.1:7447"]), false));
    assert!(!marks.stage(&hello_wire(0b11, &[0x32], &["tcp/10.0.0.1:7447"]), false));
    let locatorless = hello_wire(0, &[0x33], &[]);
    assert!(!marks.stage(&locatorless, true));
    marks.commit();
    assert!(!marks.holds(), "nothing staged is nothing taken");
    assert!(marks.stage(&locatorless, false));
    assert!(!marks.holds(), "staged and not taken yet");
    marks.commit();
    let (summary, lent) = read(marks.hello(&locatorless).expect("taken"), 0, usize::MAX);
    assert_eq!((summary.zid, summary.locators), ([0x33].as_slice(), 0));
    assert!(lent.is_empty());
}

/// A Hello whose chain carries an unknown mandatory extension is taken exactly when the rule the
/// host asked for reads past it, whatever the build's preset: refused until its host asks, as
/// zenoh-pico's scout reads it, and taken once the host asks to read past. Turned red by a stage
/// that reads the chain under the build's rule rather than the host's.
#[test]
fn a_hellos_chain_is_read_by_the_hosts_rule() {
    let mut wire = hello_wire(0, &[0x0A, 0x0B], &[]);
    wire[0] |= 0x80;
    wire.push(0x15);
    let mut marks = HelloMarks::new();
    assert!(!marks.stage(&wire, false), "zenoh-pico's until asked");
    marks.read_chains_by(ScoutingExtRule::ReadPast, ChainRules::BUILD);
    assert_eq!(
        marks.stage(&wire, false),
        cfg!(feature = "scouting-ext-read-past"),
        "read past once asked, in a build that can"
    );
}

/// A Hello taken from its marks is lent with the bytes past it, the reader's to write, and the
/// marks hold none from there on, so the next datagram is read over both; the rule its chain is
/// read by stays. Turned red by marks that keep the Hello they handed over, or a split anywhere but
/// at the Hello's end.
#[test]
fn a_hello_taken_from_its_marks_leaves_them_none() {
    let wire = hello_wire(0, &[0x11], &["tcp/10.0.0.1:7447"]);
    let mut bytes = alloc::vec![0; wire.len() + 5];
    let mut marks = HelloMarks::new();
    marks.read_chains_by(ScoutingExtRule::ReadPast, ChainRules::BUILD);
    assert!(marks.take(&mut bytes).is_none(), "none to take");
    bytes[..wire.len()].copy_from_slice(&wire);
    assert!(take(&mut marks, &wire));
    let (hello, past) = marks.take(&mut bytes).expect("the Hello taken");
    past.fill(0xA5);
    assert_eq!((hello.bytes(), past.len()), (wire.as_slice(), 5));
    assert_eq!(read(hello, 0, usize::MAX).1, ["tcp/10.0.0.1:7447"]);
    assert!(!marks.holds());
    assert!(marks.take(&mut bytes).is_none(), "handed over once");
    assert_eq!(marks.chains, ScoutingExtRule::ReadPast);
}

/// Read `arriving` in turn into `record` for a window that ends at its first Hello, over a socket
/// that hands a datagram longer than its buffer on as no whole one, until the record holds one:
/// how many were handed on whole.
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
    let (marks, bytes) = record.reading();
    for datagram in arriving {
        if marks.holds() {
            break;
        }
        let Some(head) = bytes.get_mut(..datagram.len()) else {
            continue;
        };
        read += 1;
        head.copy_from_slice(datagram);
        window.datagram(marks, head);
    }
    read
}

/// A lookup's record keeps the first Hello it takes whole, and none after it is read while it
/// does. Turned red by a later Hello read over the first.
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
    let (summary, lent) = read(hello, 0, usize::MAX);
    assert_eq!(summary.zid, [0x42]);
    assert_eq!(lent, ["tcp/10.0.0.1:7447", "tcp/10.0.0.2:7447"]);
}

/// A lookup's record holds one Hello of the build's `SCOUT_HELLO_LOCATORS` locators of
/// `MAX_LOCATOR_LEN`, and the record's bytes are its storage's. Turned red by a record sized by
/// another bound than the Hello's, or bytes that are not its storage's.
#[test]
fn a_lookups_record_holds_one_hello_of_the_builds_largest() {
    assert_eq!(
        FIRST_HELLO_BYTES,
        hello_wire_bytes(caps::SCOUT_HELLO_LOCATORS, caps::MAX_LOCATOR_LEN)
    );
    assert_eq!(FirstHello::new().reading().1.len(), FIRST_HELLO_BYTES);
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
