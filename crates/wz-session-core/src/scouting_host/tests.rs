use super::*;

use alloc::vec;

/// The locator grammar, including the shapes that must be REJECTED rather than silently
/// defaulted: a scout onto a mis-parsed group finds nothing and looks like a network problem.
#[test]
fn the_multicast_locator_grammar_is_exact() {
    use core::net::IpAddr;
    use ScoutingLocatorRefusal::NotAGroup;

    let group = |locator| parse_multicast_locator(locator).map(|read| read.group);
    assert_eq!(
        parse_multicast_locator(MULTICAST_LOCATOR_DEFAULT),
        Ok(ScoutingLocator {
            group: (IpAddr::from([224, 0, 0, 224]), 7446),
            iface: None,
        })
    );
    for not_a_group in [
        "tcp/224.0.0.224:7446",
        "udp/224.0.0.224",
        "",
        // An unbracketed IPv6 group is not a socket address.
        "udp/ff05::231:7446",
        "udpx/224.0.0.224:7446",
        // An octet written with a leading zero is no address, as `SocketAddr`'s reader answers.
        "udp/224.0.0.010:7446",
    ] {
        assert_eq!(group(not_a_group), Err(NotAGroup), "{not_a_group}");
    }
    assert_eq!(
        group("udp/[ff05::231]:7446"),
        Ok((IpAddr::from([0xff05, 0, 0, 0, 0, 0, 0, 0x231]), 7446))
    );
    // A scope is read and left out of the group.
    assert_eq!(
        group("udp/[ff02::1%3]:7446"),
        Ok((IpAddr::from([0xff02, 0, 0, 0, 0, 0, 0, 1]), 7446))
    );
}

/// The config of a scouting locator is read with zenoh-pico's keys of a UDP link: `iface` names
/// the interface the Scout leaves by, the last one standing; `tout` and `join`, which bound and
/// join nothing a scout does, are read and kept nowhere; an empty config or metadata is none. Any
/// other key is refused by its name, as is a pair with no `=` and an `iface` that names nothing.
/// Turned red by a reader that drops `iface`, refuses `tout` or `join`, or reads past a key it
/// does not know.
#[test]
fn a_scouting_locator_reads_zenoh_picos_keys_and_names_any_other() {
    use core::net::IpAddr;
    use ScoutingLocatorRefusal::{NoInterface, NoValue, UnreadKey};

    let iface = |locator| parse_multicast_locator(locator).map(|read| read.iface);
    assert_eq!(
        parse_multicast_locator("udp/224.0.0.224:7446#iface=lo"),
        Ok(ScoutingLocator {
            group: (IpAddr::from([224, 0, 0, 224]), 7446),
            iface: Some("lo"),
        })
    );
    assert_eq!(
        iface("udp/224.0.0.224:7446#iface=eth0;iface=lo"),
        Ok(Some("lo"))
    );
    assert_eq!(
        iface("udp/224.0.0.224:7446#tout=100;iface=lo;join=224.0.0.225"),
        Ok(Some("lo"))
    );
    assert_eq!(iface("udp/224.0.0.224:7446#tout=100"), Ok(None));
    assert_eq!(iface("udp/224.0.0.224:7446#iface=lo;"), Ok(Some("lo")));
    assert_eq!(iface("udp/224.0.0.224:7446#"), Ok(None));
    assert_eq!(iface("udp/224.0.0.224:7446?#iface=lo"), Ok(Some("lo")));
    assert_eq!(iface("udp/224.0.0.224:7446#iface="), Err(NoInterface));
    assert_eq!(
        iface("udp/224.0.0.224:7446#iface=lo;iface="),
        Err(NoInterface)
    );
    assert_eq!(
        iface("udp/224.0.0.224:7446#iface=;iface=lo"),
        Ok(Some("lo"))
    );
    assert_eq!(iface("udp/224.0.0.224:7446#iface"), Err(NoValue("iface")));
    assert_eq!(
        iface("udp/224.0.0.224:7446#iface=lo;ttl=1"),
        Err(UnreadKey("ttl"))
    );
    assert_eq!(
        iface("udp/224.0.0.224:7446#ttl=1;iface=lo"),
        Err(UnreadKey("ttl"))
    );
    assert_eq!(
        iface("udp/224.0.0.224:7446?rel=1#iface=lo"),
        Err(UnreadKey("rel"))
    );
    assert_eq!(iface("udp/224.0.0.224:7446?rel"), Err(NoValue("rel")));
}

/// A refused locator is told by its cause in one word and the part of the locator it names, so a
/// log names the key to fix with no text form of the refusal. Turned red by a cause that loses the
/// key it names, or two refusals told in one word.
#[test]
fn a_refused_scouting_locator_is_told_by_its_cause_and_the_key_it_names() {
    let cause = |locator| parse_multicast_locator(locator).map_err(|refused| refused.cause());
    assert_eq!(cause("tcp/127.0.0.1:7447"), Err(("not_a_group", "")));
    assert_eq!(
        cause("udp/224.0.0.224:7446#iface="),
        Err(("no_interface", ""))
    );
    assert_eq!(
        cause("udp/224.0.0.224:7446#iface"),
        Err(("no_value", "iface"))
    );
    assert_eq!(
        cause("udp/224.0.0.224:7446#iface=lo;ttl=1"),
        Err(("unread_key", "ttl"))
    );
    assert!(cause(MULTICAST_LOCATOR_DEFAULT).is_ok());
}

fn hello(zid: u8) -> ScoutedHello {
    ScoutedHello {
        version: 0x09,
        whatami: WhatAmI::Peer,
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
        hello.zid = sce_forge_runtime::codec::Bytes::try_from(zid).unwrap();
        let mut wire = vec![wire_const::S_MID_HELLO];
        wire.extend_from_slice(&hello.encode_to_vec());
        wire
    };
    assert!(decode_scouted_hello(&hello_of(&[0, 0])).is_none());
    let named = decode_scouted_hello(&hello_of(&[0, 0x01])).expect("a Hello naming a zid");
    assert_eq!(named.zid, vec![0, 0x01]);
}

/// A scouting window does not record a Hello whose role bits name no role: it is no Hello, as for
/// zenoh's decoder. CONTROL: the same Hello of each of the three roles is recorded with it. Turned
/// red by a read that hands the bits on unjudged.
#[test]
fn a_hello_of_no_role_is_not_a_scouted_hello() {
    let of_role =
        |bits: u8| decode_scouted_hello(&hello_wire(bits, &[0x0A], &["tcp/10.0.0.1:7447"]));
    assert!(of_role(0b11).is_none());
    for role in [WhatAmI::Router, WhatAmI::Peer, WhatAmI::Client] {
        let hello = of_role(role.to_wire()).expect("CONTROL: a Hello of a role");
        assert_eq!(hello.whatami, role);
    }
}

/// A Hello datagram naming a zid, with no locator, whose chain is the one unit extension headed
/// `ext`.
fn hello_with_ext(ext: u8) -> Vec<u8> {
    let mut hello = wz_codecs::lent::Hello::new();
    hello.version = wire_const::PROTOCOL_VERSION;
    hello.set_whatami(0x01);
    hello.set_zid_len_m1(1);
    hello.zid = sce_forge_runtime::codec::Bytes::try_from(&[0x0A_u8, 0x0B][..]).unwrap();
    let mut wire = vec![wire_const::S_MID_HELLO | 0x80];
    wire.extend_from_slice(&hello.encode_to_vec());
    wire.push(ext);
    wire
}

/// The role [`read_hello`] reads of `bytes`, the view it fills let go.
fn role_read(
    bytes: &[u8],
    rule: ScoutingExtRule,
    rules: crate::ext_admit::ChainRules,
) -> Option<WhatAmI> {
    read_hello(bytes, rule, rules, &mut ScoutingHelloView::default())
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
            role_read(&plain, rule, crate::ext_admit::ChainRules::BUILD).is_some(),
            "{rule:?} refused a Hello whose extension is not mandatory"
        );
    }
    assert!(
        role_read(
            &mandatory,
            ScoutingExtRule::ReadPast,
            crate::ext_admit::ChainRules::BUILD
        )
        .is_some(),
        "the zenoh preset reads past a mandatory extension of a Hello"
    );
    assert!(
        role_read(
            &mandatory,
            ScoutingExtRule::Refuse,
            crate::ext_admit::ChainRules::BUILD
        )
        .is_none(),
        "the zenoh-pico preset refuses a Hello carrying a mandatory extension"
    );
}

/// A table laid over bytes that held others is an empty one: no Hello held or refused,
/// zenoh-pico's rules, and a Hello staged and committed is its first. Turned red by a table that
/// reads the bytes it was laid over as Hellos it holds.
#[test]
fn a_table_laid_over_used_bytes_is_an_empty_one() {
    use self::hello_table::HelloTable;
    use self::window::HelloRecord;

    let mut bytes = alloc::vec![0xA5; self::hello_table::TEST_TABLE_BYTES];
    let mut table = HelloTable::over(&mut bytes).expect("the bytes hold the marks");
    assert_eq!((table.len(), table.refused()), (0, 0));
    assert!(table.is_empty() && table.first().is_none());
    assert_eq!(table.chains(), ScoutingExtRule::Refuse);
    assert_eq!(table.chain_rules(), crate::ext_admit::ChainRules::PICO);
    assert!(table.stage(&hello_with_ext(0x05), false));
    table.commit();
    assert_eq!(table.len(), 1, "a Hello taken is the table's first");
    assert!(table.first().is_some());
}

/// The heap list's read of a Hello follows the build's preset, and a table's the rule its host
/// asked for, zenoh-pico's until it asks: a Hello carrying an unknown mandatory extension is a
/// scouted Hello exactly when the build's rule reads past it and a table's exactly when the
/// table's rule does, and one carrying an extension that is not mandatory is both under every
/// rule; a Hello a table took under its rule reads back by it. Turned red by a heap read under a
/// rule other than `ScoutingExtRule::BUILD`, or a table that stages or reads by the build's rule.
#[test]
fn a_windows_reads_of_a_hello_follow_their_rule() {
    use self::hello_table::HelloTable;
    use self::window::HelloRecord;

    let taken = ScoutingExtRule::BUILD == ScoutingExtRule::ReadPast;
    let mandatory = hello_with_ext(0x15);
    let plain = hello_with_ext(0x05);
    assert_eq!(decode_scouted_hello(&mandatory).is_some(), taken);
    assert!(decode_scouted_hello(&plain).is_some());
    let mut bytes = alloc::vec![0; self::hello_table::TEST_TABLE_BYTES];
    let mut table = HelloTable::over(&mut bytes).expect("the bytes hold the marks");
    assert_eq!(
        table.chains(),
        ScoutingExtRule::Refuse,
        "zenoh-pico's until asked"
    );
    for rule in [ScoutingExtRule::ReadPast, ScoutingExtRule::Refuse] {
        table.read_chains_by(rule, crate::ext_admit::ChainRules::BUILD);
        table.clear();
        assert_eq!(table.chains(), rule, "a cleared table keeps its rule");
        // A survey: the Hellos advertise no locator, which a lookup would not take.
        let reads_past = rule == ScoutingExtRule::ReadPast;
        assert_eq!(table.stage(&mandatory, false), reads_past, "{rule:?}");
        if reads_past {
            table.commit();
            assert!(
                table
                    .first()
                    .and_then(|hello| hello.read(&mut []))
                    .is_some(),
                "a Hello taken under its rule reads back by it"
            );
        }
        assert!(table.stage(&plain, false), "{rule:?}");
    }
}

/// A table judges each Hello's chain by the rules its host asks for, zenoh-pico's until it asks:
/// a Hello carrying an entry of the reserved encoding with the `M` bit clear is taken under
/// zenoh-pico's rules and refused under C33's, under either scouting rule, and one taken reads
/// back by the rules it was taken by. Turned red by a read or a table that judges a Hello's chain
/// by `ChainRules::BUILD` and not by the rules it is handed.
#[cfg(feature = "ext-body-rules")]
#[test]
fn a_windows_reads_of_a_hello_judge_its_chain_by_the_rules_asked() {
    use self::hello_table::HelloTable;
    use self::window::HelloRecord;
    use crate::ext_admit::ChainRules;

    let reserved = hello_with_ext(0x6F);
    let mut bytes = alloc::vec![0; self::hello_table::TEST_TABLE_BYTES];
    let mut table = HelloTable::over(&mut bytes).expect("the bytes hold the marks");
    assert_eq!(
        table.chain_rules(),
        ChainRules::PICO,
        "zenoh-pico's until asked"
    );
    for rule in [ScoutingExtRule::ReadPast, ScoutingExtRule::Refuse] {
        assert!(
            role_read(&reserved, rule, ChainRules::PICO).is_some(),
            "{rule:?}"
        );
        assert!(
            role_read(&reserved, rule, ChainRules::BODY).is_none(),
            "{rule:?}"
        );
        for (rules, taken) in [(ChainRules::PICO, true), (ChainRules::BODY, false)] {
            table.read_chains_by(rule, rules);
            table.clear();
            assert_eq!(
                table.chain_rules(),
                rules,
                "a cleared table keeps its rules"
            );
            assert_eq!(table.stage(&reserved, false), taken, "{rule:?} {rules:?}");
            if taken {
                table.commit();
                assert!(
                    table
                        .first()
                        .and_then(|hello| hello.read(&mut []))
                        .is_some(),
                    "a Hello taken under its rules reads back by them"
                );
            }
        }
    }
}

/// A heap list reads each Hello by the build's rules until its host asks, and by the rules it is
/// handed from then on: a Hello carrying an unknown mandatory extension is staged exactly when its
/// rule reads past it, and one carrying an entry of the reserved encoding exactly when its rules
/// are zenoh-pico's. Turned red by a list that stages by `ScoutingExtRule::BUILD` or
/// `ChainRules::BUILD` after its host asked for others.
#[test]
fn a_heap_lists_reads_of_a_hello_follow_the_rules_asked() {
    use self::hello_list::HelloList;
    use self::window::HelloRecord;
    use crate::ext_admit::ChainRules;

    let mandatory = hello_with_ext(0x15);
    let mut list = HelloList::new();
    assert_eq!(
        list.stage(&mandatory, false),
        ScoutingExtRule::BUILD == ScoutingExtRule::ReadPast,
        "the build's until asked"
    );
    for rule in [ScoutingExtRule::ReadPast, ScoutingExtRule::Refuse] {
        list.read_chains_by(rule, ChainRules::PICO);
        assert_eq!(
            list.stage(&mandatory, false),
            rule == ScoutingExtRule::ReadPast,
            "{rule:?}"
        );
    }
    #[cfg(feature = "ext-body-rules")]
    {
        let reserved = hello_with_ext(0x6F);
        for (rules, taken) in [(ChainRules::PICO, true), (ChainRules::BODY, false)] {
            list.read_chains_by(ScoutingExtRule::Refuse, rules);
            assert_eq!(list.stage(&reserved, false), taken, "{rules:?}");
        }
    }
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
