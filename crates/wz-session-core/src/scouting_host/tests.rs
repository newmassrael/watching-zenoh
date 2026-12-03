use super::*;

use alloc::vec;

/// The locator grammar, including the two shapes that must be REJECTED rather than silently
/// defaulted — a scout onto a mis-parsed group finds nothing and looks like a network problem.
#[test]
fn the_multicast_locator_grammar_is_exact() {
    use core::net::IpAddr;

    assert_eq!(
        parse_multicast_locator(MULTICAST_LOCATOR_DEFAULT),
        Some((IpAddr::from([224, 0, 0, 224]), 7446))
    );
    assert!(parse_multicast_locator("tcp/224.0.0.224:7446").is_none());
    assert!(parse_multicast_locator("udp/224.0.0.224").is_none());
    assert!(parse_multicast_locator("").is_none());
    // An IPv6 group is bracketed, and an unbracketed one is not a socket address.
    assert_eq!(
        parse_multicast_locator("udp/[ff05::231]:7446"),
        Some((IpAddr::from([0xff05, 0, 0, 0, 0, 0, 0, 0x231]), 7446))
    );
    assert!(parse_multicast_locator("udp/ff05::231:7446").is_none());
    // A scope is read and left out of the group, a config part refuses the locator, and an octet
    // written with a leading zero is no address, as `SocketAddr`'s own reader answers each.
    assert_eq!(
        parse_multicast_locator("udp/[ff02::1%3]:7446"),
        Some((IpAddr::from([0xff02, 0, 0, 0, 0, 0, 0, 1]), 7446))
    );
    assert!(parse_multicast_locator("udp/224.0.0.224:7446#iface=lo").is_none());
    // An empty tail, metadata and a scheme that only opens with `udp` refuse it too.
    assert!(parse_multicast_locator("udp/224.0.0.224:7446#").is_none());
    assert!(parse_multicast_locator("udp/224.0.0.224:7446?rel=1").is_none());
    assert!(parse_multicast_locator("udpx/224.0.0.224:7446").is_none());
    assert!(parse_multicast_locator("udp/224.0.0.010:7446").is_none());
}

fn hello(zid: u8) -> ScoutedHello {
    ScoutedHello {
        version: 0x09,
        whatami: None,
        zid: [zid].into(),
        locators: Vec::new(),
    }
}

/// Both C ABIs' `z_scout` hand their closure the LAST responder first, because upstream's
/// accumulator is built by PREPENDING and `_z_scout` drains from the head.
///
/// The window records in arrival order, so this seam is the only place the two orders meet. Three
/// peers, not two: a two-element reversal is also a swap, a rotation, and a sort — three tells
/// them apart.
#[test]
fn the_closure_sees_the_last_responder_first() {
    let recorded = [hello(0xA1), hello(0xB2), hello(0xC3)];
    let mut seen = Vec::new();
    let n = deliver_in_upstream_order(&recorded, |h| seen.push(h.zid[0]));
    assert_eq!(n, 3, "every recorded peer is delivered");
    assert_eq!(
        seen,
        vec![0xC3, 0xB2, 0xA1],
        "reverse arrival order — upstream's slist is newest-first"
    );
}

/// The empty window delivers nothing and says so, which is the count both C ABIs' `z_scout` use
/// to decide between upstream's "Did not find any zenoh process." and "Dropping scout results."
/// lines.
#[test]
fn an_empty_window_delivers_nothing() {
    let mut seen = 0usize;
    assert_eq!(deliver_in_upstream_order(&[], |_| seen += 1), 0);
    assert_eq!(seen, 0);
}

/// A scouting window does not record a Hello whose zid is zero: it is no Hello, as for zenoh's
/// decoder. The same Hello naming a zid is recorded with it.
#[test]
fn a_hello_naming_a_zero_zid_is_not_a_scouted_hello() {
    let hello_of = |zid: &[u8]| {
        let mut hello = wz_codecs::lent::Hello::new();
        hello.version = wire_const::PROTOCOL_VERSION;
        hello.set_whatami(0x01);
        hello.set_zid_len_m1((zid.len() - 1) as u8);
        hello.zid = wz_codecs::Bounded::new(zid).unwrap();
        let mut wire = vec![wire_const::S_MID_HELLO];
        wire.extend_from_slice(&hello.encode_to_vec());
        wire
    };
    assert!(decode_scouted_hello(&hello_of(&[0, 0])).is_none());
    let named = decode_scouted_hello(&hello_of(&[0, 0x01])).expect("a Hello naming a zid");
    assert_eq!(named.zid, vec![0, 0x01]);
}

/// A Hello datagram naming a zid, with no locator, whose chain is the one unit extension headed
/// `ext`.
fn hello_with_ext(ext: u8) -> Vec<u8> {
    let mut hello = wz_codecs::lent::Hello::new();
    hello.version = wire_const::PROTOCOL_VERSION;
    hello.set_whatami(0x01);
    hello.set_zid_len_m1(1);
    hello.zid = wz_codecs::Bounded::new(&[0x0A_u8, 0x0B][..]).unwrap();
    let mut wire = vec![wire_const::S_MID_HELLO | 0x80];
    wire.extend_from_slice(&hello.encode_to_vec());
    wire.push(ext);
    wire
}

/// A Hello whose chain carries an unknown extension, under each preset's rule: one not marked
/// mandatory (`0x05`) is taken under both, and a mandatory one (`0x15`) is read past under the
/// zenoh preset's rule and refuses the Hello under the zenoh-pico preset's, as each upstream's
/// reader does. Turned red by a read that ignores its rule, or one that refuses an entry that is
/// not mandatory.
#[test]
fn a_hellos_unknown_mandatory_extension_is_the_presets_to_refuse() {
    let plain = hello_with_ext(0x05);
    let mandatory = hello_with_ext(0x15);
    for rule in [ScoutingExtRule::ReadPast, ScoutingExtRule::Refuse] {
        assert!(
            read_hello(&plain, rule).is_some(),
            "{rule:?} refused a Hello whose extension is not mandatory"
        );
    }
    assert!(
        read_hello(&mandatory, ScoutingExtRule::ReadPast).is_some(),
        "the zenoh preset reads past a mandatory extension of a Hello"
    );
    assert!(
        read_hello(&mandatory, ScoutingExtRule::Refuse).is_none(),
        "the zenoh-pico preset refuses a Hello carrying a mandatory extension"
    );
}

/// The heap list's read of a Hello follows the build's preset, and a row's the rule it is handed:
/// a Hello carrying an unknown mandatory extension is a scouted Hello exactly when the build's rule
/// reads past it and a row exactly when the row's rule does, and one carrying an extension that is
/// not mandatory is both under every rule. Turned red by a heap read under a rule other than
/// `ScoutingExtRule::BUILD`, or a row read under a rule other than its own.
#[test]
fn a_windows_reads_of_a_hello_follow_their_rule() {
    let locator_len = RuntimeLimits::BUILD.max_locator_len_held();
    let taken = ScoutingExtRule::BUILD == ScoutingExtRule::ReadPast;
    let mandatory = hello_with_ext(0x15);
    assert_eq!(decode_scouted_hello(&mandatory).is_some(), taken);
    let plain = hello_with_ext(0x05);
    assert!(decode_scouted_hello(&plain).is_some());
    for rule in [ScoutingExtRule::ReadPast, ScoutingExtRule::Refuse] {
        let mut row = HelloRow::EMPTY;
        assert_eq!(
            row.decode_into(&mandatory, locator_len, rule),
            rule == ScoutingExtRule::ReadPast,
            "{rule:?}"
        );
        assert!(row.decode_into(&plain, locator_len, rule), "{rule:?}");
    }
}

/// A table reads each Hello's chain by the rule its window was asked for, and by zenoh-pico's until
/// one is: a Hello carrying an unknown mandatory extension is staged under `ReadPast` and not
/// under `Refuse`, and a cleared table keeps the rule. Turned red by a table that stages by the
/// build's rule (`HelloTable::stage`).
#[test]
fn a_table_reads_a_hellos_chain_by_its_windows_rule() {
    let mandatory = hello_with_ext(0x15);
    let mut table = alloc::boxed::Box::new(HelloTable::new());
    assert_eq!(
        table.chains,
        ScoutingExtRule::Refuse,
        "zenoh-pico's until asked"
    );
    assert!(!table.stage(&mandatory, false));
    for rule in [ScoutingExtRule::ReadPast, ScoutingExtRule::Refuse] {
        table.chains = rule;
        table.clear();
        assert_eq!(
            table.stage(&mandatory, false),
            rule == ScoutingExtRule::ReadPast,
            "{rule:?}"
        );
    }
}

/// A row keeps a Hello's locators up to its bounds and counts the rest: one of exactly
/// `MAX_LOCATOR_LEN` bytes is kept, a longer one skipped, never cut short, and one past
/// `SCOUT_HELLO_LOCATORS` skipped; what is kept reads back in wire order. Turned red by a row that
/// cuts a locator short or keeps one past its text.
#[test]
fn a_row_keeps_locators_up_to_its_bounds_and_counts_the_rest() {
    let exact = "e".repeat(caps::MAX_LOCATOR_LEN);
    let long = "l".repeat(caps::MAX_LOCATOR_LEN + 1);
    let mut scouted = hello(0x42);
    scouted.locators.push(exact.clone());
    scouted.locators.push(long);
    for k in 0..caps::SCOUT_HELLO_LOCATORS {
        scouted.locators.push(alloc::format!("tcp/10.0.0.{k}:7447"));
    }
    let row = HelloRow::of(&scouted);
    assert_eq!(HelloFacts::locator_count(&row), caps::SCOUT_HELLO_LOCATORS);
    assert_eq!(row.skipped_locators(), 2);
    assert_eq!(row.advertised_locators(), scouted.locators.len());
    assert_eq!(HelloFacts::locator(&row, 0), Some(exact.as_str()));
    let kept: Vec<&str> = row.locators().collect();
    let expected: Vec<&str> = core::iter::once(exact.as_str())
        .chain(scouted.locators[2..].iter().map(String::as_str))
        .take(caps::SCOUT_HELLO_LOCATORS)
        .collect();
    assert_eq!(kept, expected);
    // The views read the same locators in the same order, as many as the out room holds.
    let mut views = [""; caps::SCOUT_HELLO_LOCATORS];
    let written = row.locator_views(&mut views);
    assert_eq!(views.get(..written), Some(expected.as_slice()));
    let mut one = [""];
    assert_eq!(row.locator_views(&mut one), 1);
    assert_eq!(one, [exact.as_str()]);
    assert_eq!(row.zid, scouted.zid);
}

/// A table records `MAX_SCOUT_HELLOS` Hellos and refuses one more, which it counts, and its rows are
/// delivered last responder first, lent, as a host's list is. Turned red by a table that grows
/// past its rows.
#[test]
fn a_table_holds_its_rows_and_refuses_one_more() {
    let mut table = alloc::boxed::Box::new(HelloTable::new());
    for zid in 1..=caps::MAX_SCOUT_HELLOS {
        assert!(table.push(&HelloRow::of(&hello(zid as u8))), "row {zid}");
    }
    assert!(!table.push(&HelloRow::of(&hello(0xEE))));
    assert_eq!(table.len(), caps::MAX_SCOUT_HELLOS);
    assert_eq!(table.refused(), 1);
    assert_eq!(table.first().map(|row| row.zid[0]), Some(1));
    let mut seen = Vec::new();
    let delivered = deliver_rows_in_upstream_order(&table, |row| seen.push(row.zid[0]));
    assert_eq!(delivered, caps::MAX_SCOUT_HELLOS);
    let expected: Vec<u8> = (1..=caps::MAX_SCOUT_HELLOS)
        .rev()
        .map(|zid| zid as u8)
        .collect();
    assert_eq!(seen, expected);
}

/// A table records as many Hellos as its count of rows says, one fewer than the rows, and refuses
/// the next, whatever the build's count is: the code over the rows reads the count the table keeps.
/// Turned red by a table that reads the build's `MAX_SCOUT_HELLOS` in place of its count
/// (`record_staged`, `push`), or whose walk of the recorded rows passes what it records.
#[test]
fn a_table_records_as_many_hellos_as_its_count_of_rows() {
    let mut table = alloc::boxed::Box::new(HelloTable::new());
    table.room = 2;
    assert!(
        table.push(&HelloRow::of(&hello(1))),
        "the one row it records"
    );
    assert!(
        !table.push(&HelloRow::of(&hello(2))),
        "the next is refused below the build's rows"
    );
    assert_eq!(
        (table.len(), table.refused()),
        (1, 1),
        "one recorded, one counted"
    );
    assert_eq!(
        table.iter().map(|row| row.zid[0]).collect::<Vec<_>>(),
        [1],
        "the walk reads the rows recorded"
    );
}

/// A table held to a shorter `MAX_LOCATOR_LEN` than the build's keeps a locator of that length
/// and skips, counting it, one a byte longer; a cleared table keeps the bound its creator stated.
/// Turned red by a row that reads the build's length in place of the table's.
#[test]
fn a_table_keeps_locators_to_the_length_its_runtime_limits_state() {
    let mut limits = RuntimeLimits::defaults();
    if limits
        .select_max_locator_len(crate::limit_binding::Quota::at_most(18))
        .is_err()
    {
        // A build that fixes `MAX_LOCATOR_LEN` states no other value to hold the table to.
        return;
    }
    let mut table = alloc::boxed::Box::new(HelloTable::new());
    table.limit_to(limits.max_locator_len_held());
    table.clear();
    let fits = "tcp/10.0.0.1:74470";
    let long = "tcp/10.0.0.1:744700";
    assert_eq!((fits.len(), long.len()), (18, 19));
    let locator_len = table.locator_len;
    let row = table
        .staged()
        .expect("the table keeps a row past those it records");
    row.reset(0x09, None, [0x42u8].into());
    row.keep(fits, locator_len);
    row.keep(long, locator_len);
    assert_eq!(row.locators().collect::<Vec<_>>(), [fits]);
    assert_eq!(row.skipped_locators(), 1);
}

/// A Hello decoded into a row in place, with no heap, is the row of the Hello the host's decoder
/// makes, and a Hello naming a zero zid is no row, as it is no scouted Hello.
#[test]
fn a_row_decoded_with_no_heap_is_the_scouted_hellos_row() {
    let hello_of = |zid: &[u8]| {
        let mut hello = wz_codecs::lent::Hello::new();
        hello.version = wire_const::PROTOCOL_VERSION;
        hello.set_whatami(0x01);
        hello.set_zid_len_m1((zid.len() - 1) as u8);
        hello.zid = wz_codecs::Bounded::new(zid).unwrap();
        let mut wire = vec![wire_const::S_MID_HELLO];
        wire.extend_from_slice(&hello.encode_to_vec());
        wire
    };
    let locator_len = RuntimeLimits::BUILD.max_locator_len_held();
    let mut row = HelloRow::EMPTY;
    let chains = ScoutingExtRule::BUILD;
    assert!(!row.decode_into(&hello_of(&[0, 0]), locator_len, chains));
    let wire = hello_of(&[0, 0x01]);
    let scouted = decode_scouted_hello(&wire).expect("a Hello naming a zid");
    assert!(row.decode_into(&wire, locator_len, chains));
    assert_eq!(row, HelloRow::of(&scouted));
    let mut table = alloc::boxed::Box::new(HelloTable::new());
    assert!(table.push(&row));
    table.clear();
    assert!(
        table.is_empty() && table.refused() == 0,
        "a cleared table holds nothing"
    );
}

/// A table made in place is the one `HelloTable::new` makes, whatever its memory held: a host that
/// keeps it in a static of no initial value makes it there for each window. Turned red by a row's
/// role or zid, or the locator quota, left as the memory held them.
#[test]
fn a_table_made_in_place_is_the_new_one() {
    let mut place = alloc::boxed::Box::<HelloTable>::new_uninit();
    // SAFETY: the box's own memory, written as bytes, which a `MaybeUninit` holds as they are.
    unsafe {
        place
            .as_mut_ptr()
            .cast::<u8>()
            .write_bytes(0xA5, core::mem::size_of::<HelloTable>());
    }
    let made = HelloTable::init_in(&mut place);
    let new = alloc::boxed::Box::new(HelloTable::new());
    assert_eq!(alloc::format!("{made:?}"), alloc::format!("{new:?}"));
}

/// Without the verdicts a window keeps one count of what it did not take, read as the total.
/// Turned red by a count that loses a datagram.
#[cfg(not(feature = "scout-rx-verdicts"))]
#[test]
fn without_verdicts_a_window_counts_what_it_did_not_take_in_one_count() {
    let mut counts = IgnoredCounts::default();
    counts.count_one();
    counts.count_one();
    assert_eq!(counts.total(), 2);
}

/// A datagram a window read for no verdict (its `scout-rx-verdicts` policy off) is counted in one
/// count beside the verdicts, and the total holds both. Turned red by a total that leaves the
/// unread count out.
#[cfg(feature = "scout-rx-verdicts")]
#[test]
fn a_datagram_read_for_no_verdict_is_counted_in_the_total() {
    let mut counts = IgnoredCounts::default();
    counts.count_one();
    counts.count(&ScoutRxIgnored::SelfEcho);
    assert_eq!(counts.self_echo, 1);
    assert_eq!(counts.total(), 2);
}

/// With the verdicts each datagram not taken is counted under its own, and the total is their sum.
/// Turned red by a verdict counted under another, or left out of the total.
#[cfg(feature = "scout-rx-verdicts")]
#[test]
fn with_verdicts_each_datagram_is_counted_under_its_own() {
    let mut counts = IgnoredCounts::default();
    for why in [
        ScoutRxIgnored::Undecodable,
        ScoutRxIgnored::SelfEcho,
        ScoutRxIgnored::ForeignScout,
        ScoutRxIgnored::UnknownMid { mid: 0x1E },
        ScoutRxIgnored::LocatorlessHello,
        ScoutRxIgnored::SelfEcho,
    ] {
        counts.count(&why);
    }
    assert_eq!(
        (
            counts.undecodable,
            counts.self_echo,
            counts.foreign_scout,
            counts.unknown_mid,
            counts.locatorless_hello
        ),
        (1, 2, 1, 1, 1)
    );
    assert_eq!(counts.total(), 6);
}
